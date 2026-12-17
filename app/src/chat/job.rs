//! Una pregunta a la IA, sin interfaz: construir la petición como Surf (prompt de notas + contexto + historial),
//! seguir el stream y traducirlo a cambios del bloque `<generation>` de la nota, y guardar la conversación con
//! `surf-store`. Lo usa `chat/app.rs`; las pruebas lo manejan contra un servidor falso.
use std::time::{Duration, Instant};

use surf_ai::citations::{sources_to_store_json, AnswerStream, SourceRef};
use surf_ai::context::{self, ContextDoc, PackOptions};
use surf_ai::keys::EffectiveModel;
use surf_ai::prompts::{self, ChatKind};
use surf_ai::time::UtcTime;
use surf_ai::{AiError, AiErrorKind, ChatClient, ChatRequest, Message, ProviderConfig, StreamEvent, StreamHandle};
use surf_store::{ChatSource, NewChatMessage, Store};

use super::render;

/// Cada cuánto se reescribe la respuesta en la nota mientras llega (Surf: 15 ms con `Iy`; aquí algo más, la
/// conversión pasa por el puente del editor).
pub const PUSH_EVERY: Duration = Duration::from_millis(60);

/// La pregunta y lo que hay que saber de la nota.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub note: String,
    pub note_title: String,
    /// Texto actual de la nota (va como contexto: en Surf, `noteResourceId`).
    pub note_text: String,
    pub query: String,
    /// La pregunta se ve en el bloque (`<prompt>`): campo de chat y sugerencias. Desde la propia nota, no.
    pub show_prompt: bool,
    pub auto_scroll: bool,
    /// Capturas para mandar como imágenes (solo si el modelo tiene visión; ver `build`).
    pub images: Vec<surf_ai::ImageData>,
    /// Búsqueda web con la herramienta del proveedor (globo).
    pub web_search: bool,
}

/// Petición lista para mandar.
pub struct Prepared {
    pub request: ChatRequest,
    pub sources: Vec<SourceRef>,
    /// Se quedó contexto fuera por no caber.
    pub truncated: bool,
    /// Imágenes que se quitaron porque el modelo no tiene visión.
    pub dropped_images: usize,
}

/// Mensajes de Surf para una pregunta en una nota: prompt `note_chat` (+ fecha), historial de esta conversación,
/// documentos de contexto (la nota primero, luego lo elegido en la fila de contexto) y la pregunta.
pub fn build(model: &EffectiveModel, ask: &Ask, docs: &[ContextDoc], history: &[Message], now: UtcTime) -> Prepared {
    let budget = model.context_budget();
    let mut all: Vec<ContextDoc> = Vec::with_capacity(docs.len() + 1);
    if !ask.note_text.trim().is_empty() {
        all.push(ContextDoc {
            resource_id: ask.note.clone(),
            kind: "Note".into(),
            title: (!ask.note_title.is_empty()).then(|| ask.note_title.clone()),
            content: ask.note_text.clone(),
            ..Default::default()
        });
    }
    all.extend(docs.iter().cloned());
    let mut hist = history.to_vec();
    context::fit_history(&mut hist, budget / 4);
    let used: u32 = hist.iter().map(context::message_tokens).sum();
    let packed = context::pack(&all, &PackOptions { budget_tokens: (budget * 3 / 4).saturating_sub(used).max(1_000), query: ask.query.clone(), ..Default::default() });
    let ctx = (!packed.messages.is_empty()).then_some(&packed);
    // Las capturas van como imágenes tras la pregunta (una por mensaje, como Surf), solo a modelos con visión.
    let images: &[surf_ai::ImageData] = if model.vision { &ask.images } else { &[] };
    let mut msgs = prompts::chat_messages(ChatKind::Note, &hist, ctx, &ask.query, images, now);
    if ask.web_search {
        // El prompt de notas pide `:::websearch`; con la herramienta del proveedor, que busque él.
        msgs.insert(1, Message::system(super::web::SYSTEM_NOTE));
    }
    let dropped_images = if model.vision { 0 } else { ask.images.len() };
    Prepared { request: ChatRequest::new(model.api_model_id(), msgs).with_web_search(ask.web_search), sources: packed.sources.clone(), truncated: packed.truncated, dropped_images }
}

/// Lo que la interfaz tiene que hacer con el bloque de la nota.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    /// Llega el primer texto: estado `generating` y el indicador pasa a «Writing…».
    Generating { loading_text: &'static str },
    /// Cambia el texto del indicador (búsqueda web en curso).
    Loading(String),
    /// Contenido nuevo de `<output>`.
    Html(String),
    /// Terminó bien (o se paró con texto): HTML final, respuesta tal cual y fuentes para guardar.
    Completed { html: String, raw: String, sources: Vec<SourceRef>, stopped: bool },
    /// Se paró antes de que llegara nada: se quita la respuesta, sin aviso.
    Stopped,
    /// Error: se avisa al usuario y se quita la respuesta a medias.
    Failed(AiError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Initializing,
    Generating,
    Finished,
}

/// Una respuesta en curso.
pub struct Job {
    pub gen_id: String,
    pub ask: Ask,
    handle: Option<StreamHandle>,
    answer: AnswerStream,
    pub phase: Phase,
    last_html: String,
    last_push: Option<Instant>,
    dirty: bool,
    stop_requested: bool,
    /// El servidor llegó a contestar (para los recuentos de las pruebas).
    pub started: bool,
    /// Búsquedas web hechas por el proveedor y sus fuentes (van delante de la respuesta, como el nodo de Surf).
    pub web_queries: Vec<String>,
    pub web_sources: Vec<surf_ai::web::WebSource>,
}

impl Job {
    /// Lanza el stream (en su hilo). `notify` se llama con cada evento (repintar la interfaz).
    pub fn start(gen_id: String, ask: Ask, cfg: ProviderConfig, prepared: Prepared, notify: impl Fn() + Send + Sync + 'static) -> Job {
        Self::start_with(&ChatClient::default(), gen_id, ask, cfg, prepared, notify)
    }

    /// Igual, con un cliente concreto (las pruebas lo usan sin reintentos).
    pub fn start_with(client: &ChatClient, gen_id: String, ask: Ask, cfg: ProviderConfig, prepared: Prepared, notify: impl Fn() + Send + Sync + 'static) -> Job {
        let handle = client.stream_with_notify(cfg, prepared.request, notify);
        Job { gen_id, ask, handle: Some(handle), answer: AnswerStream::new(prepared.sources), phase: Phase::Initializing, last_html: String::new(), last_push: None, dirty: false, stop_requested: false, started: false, web_queries: Vec::new(), web_sources: Vec::new() }
    }

    pub fn running(&self) -> bool {
        self.phase != Phase::Finished
    }

    /// Botón «Parar»: cierra la conexión de verdad (el hilo del cliente corta el socket).
    pub fn stop(&mut self) {
        if self.running() {
            self.stop_requested = true;
            if let Some(h) = &self.handle {
                h.cancel();
            }
        }
    }

    /// Recoge lo que haya llegado (no bloquea). Llamar en cada fotograma.
    pub fn poll(&mut self, now: Instant) -> Vec<Update> {
        let mut out = Vec::new();
        if self.phase == Phase::Finished {
            return out;
        }
        let events = self.handle.as_mut().map(|h| h.drain()).unwrap_or_default();
        for ev in events {
            match ev {
                StreamEvent::Started => self.started = true,
                StreamEvent::Delta(t) => {
                    self.started = true;
                    self.answer.push(&t);
                    if self.phase == Phase::Initializing && !self.answer.display_text().trim().is_empty() {
                        self.phase = Phase::Generating;
                        out.push(Update::Generating { loading_text: render::pick(&render::LOADING_WRITING) });
                    }
                    self.dirty = true;
                }
                StreamEvent::Reasoning(_) | StreamEvent::Thinking => self.started = true,
                StreamEvent::WebSearch(q) => {
                    self.started = true;
                    if self.phase == Phase::Initializing {
                        out.push(Update::Loading(super::web::searching_text(&q)));
                    }
                    if !self.web_queries.contains(&q) {
                        self.web_queries.push(q);
                    }
                    self.dirty = true;
                }
                StreamEvent::WebSource(w) => {
                    // Fuente citable como las de Surf: `id` = `wN`, con su URL en los metadatos.
                    self.answer.add_source(SourceRef { id: w.id.clone(), uid: w.id.clone(), url: Some(w.url.clone()), content: (!w.title.is_empty()).then(|| w.title.clone()), ..Default::default() });
                    self.web_sources.push(w);
                    self.dirty = true;
                }
                StreamEvent::Done(_) => {
                    self.answer.finish();
                    out.push(self.finish(false));
                    return out;
                }
                StreamEvent::Error(e) => {
                    self.answer.finish();
                    let text = !self.answer.display_text().trim().is_empty();
                    let upd = if self.stop_requested || e.is_cancelled() {
                        if text {
                            self.finish(true)
                        } else {
                            Update::Stopped
                        }
                    } else {
                        Update::Failed(e)
                    };
                    self.phase = Phase::Finished;
                    self.handle = None;
                    out.push(upd);
                    return out;
                }
            }
        }
        if self.dirty && self.last_push.is_none_or(|t| now.duration_since(t) >= PUSH_EVERY) {
            self.dirty = false;
            self.last_push = Some(now);
            let html = self.html(&self.answer.display_text());
            if html != self.last_html {
                self.last_html = html.clone();
                out.push(Update::Html(html));
            }
        }
        out
    }

    fn finish(&mut self, stopped: bool) -> Update {
        self.phase = Phase::Finished;
        self.handle = None;
        let text = self.answer.display_text();
        if text.trim().is_empty() {
            // Surf: «No output found» → error.
            return Update::Failed(AiError::new(AiErrorKind::Protocol, "respuesta vacía"));
        }
        Update::Completed { html: self.html(&text), raw: self.answer.raw().to_owned(), sources: self.answer.sources().to_vec(), stopped }
    }

    /// HTML de `<output>`: la búsqueda web (si hubo) y la respuesta con sus citas.
    fn html(&self, text: &str) -> String {
        let mut h = super::web::block_html(&self.web_queries, &self.web_sources);
        let body = if text.trim().is_empty() { String::new() } else { render::answer_html(text, self.answer.sources()) };
        h.push_str(&body);
        h
    }
}

/// Qué hacer cuando una respuesta termina (bien, parada o con error).
#[derive(Debug, Clone, PartialEq)]
pub struct End {
    /// Llamada al editor si el bloque sigue en él.
    pub editor_js: String,
    /// Bloque final para el fichero de la nota si el editor ya no la muestra (`""` = quitar el bloque).
    pub block: String,
    /// Turno a guardar en la conversación: (respuesta tal cual, fuentes).
    pub persist: Option<(String, Vec<SourceRef>)>,
    /// Aviso de error para el usuario.
    pub error: Option<AiError>,
    pub stopped: bool,
}

/// Plan del final. Bien → el HTML final y `completed`, y se guarda el turno. Error o parada sin texto → como Surf
/// (`D0` + `failed`): fuera la respuesta a medias y el indicador; si la pregunta no se ve en el bloque, no queda nada
/// que enseñar y se quita el bloque entero. Nada se guarda en la conversación.
pub fn plan_end(update: &Update, ask: &Ask, gen_id: &str) -> Option<End> {
    let js = crate::notes::editor::js_str;
    let g = js(gen_id);
    let prompt = ask.show_prompt.then_some(ask.query.as_str());
    match update {
        Update::Completed { html, raw, sources, stopped } => Some(End {
            editor_js: format!("window.surfEditor.generationUpdate({g}, {{html:{}}}); window.surfEditor.generationEnd({g}, 'completed');", js(html)),
            block: render::generation_html(gen_id, prompt, "completed", Some(html)),
            persist: Some((raw.clone(), sources.clone())),
            error: None,
            stopped: *stopped,
        }),
        Update::Stopped | Update::Failed(_) => Some(End {
            editor_js: if ask.show_prompt { format!("window.surfEditor.generationEnd({g}, 'failed');") } else { format!("window.surfEditor.generationRemove({g});") },
            block: if ask.show_prompt { render::generation_html(gen_id, prompt, "failed", None) } else { String::new() },
            persist: None,
            error: match update {
                Update::Failed(e) => Some(e.clone()),
                _ => None,
            },
            stopped: matches!(update, Update::Stopped),
        }),
        _ => None,
    }
}

/// Aviso para el usuario. Los de Surf (`v0.error(...)` tras `createChatCompletion`), en español; los que Surf no
/// distinguía usan el mensaje del crate `ai`, más concreto (falta la clave, clave mala, contexto demasiado largo…).
pub fn error_message(e: &AiError) -> String {
    use crate::i18n::tr;
    match e.kind {
        AiErrorKind::RateLimited => tr("Demasiadas peticiones, vuelve a intentarlo más tarde").to_owned(),
        AiErrorKind::ContentFiltered => tr("Lo sentimos, tu consulta no ha pasado nuestra política de contenido. Prueba con otra consulta.").to_owned(),
        AiErrorKind::Protocol => tr("Algo ha fallado al generar la respuesta de la IA. Vuelve a intentarlo.").to_owned(),
        _ => e.user_message(),
    }
}

/// Fuentes del crate `ai` → filas `ChatSource` del store (mismo JSON que guarda Surf).
pub fn store_sources(sources: &[SourceRef]) -> Vec<ChatSource> {
    serde_json::from_value(sources_to_store_json(sources)).unwrap_or_default()
}

/// Guarda el turno (pregunta + respuesta con citas) en la conversación de la nota. Si aún no hay conversación en esta
/// sesión de la app, crea una y la enlaza a la nota (`linkedChat`), como hace Surf al abrir el chat de una nota.
/// Devuelve el id de la conversación.
pub fn persist(store: &Store, note: &str, session: Option<&str>, query: &str, raw_answer: &str, sources: &[SourceRef]) -> Result<String, String> {
    let existing = session.filter(|s| store.get_chat_session(s).ok().flatten().is_some()).map(str::to_owned);
    let id = match existing {
        Some(s) => s,
        None => {
            let s = store.create_chat_session("", "").map_err(|e| e.to_string())?;
            if store.get_note(note).ok().flatten().is_some() {
                store.link_chat_to_note(note, &s.id).map_err(|e| e.to_string())?;
            }
            s.id
        }
    };
    store.append_chat_message(&id, &NewChatMessage::user(query)).map_err(|e| e.to_string())?;
    store.append_chat_message(&id, &NewChatMessage::assistant(raw_answer, store_sources(sources))).map_err(|e| e.to_string())?;
    Ok(id)
}

/// Historial de una conversación para la siguiente pregunta (sin los mensajes de contexto viejos: el contexto se manda
/// otra vez fresco).
pub fn history(store: &Store, session: &str) -> Vec<Message> {
    store
        .chat_messages(session, false)
        .unwrap_or_default()
        .iter()
        .filter_map(|m| Message::from_stored(&m.role, &m.content, &m.msg_type, m.truncatable, m.is_context))
        .collect()
}
