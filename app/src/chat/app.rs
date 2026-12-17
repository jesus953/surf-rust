//! Enganche del chat con `App`: preguntas desde la nota (`notes_ask`), el texto de las pestañas como contexto, el
//! stream escrito en el bloque `<generation>` del editor, el guardado del turno, los avisos de error, «Parar», clic en
//! una cita y los «Usar en el chat» / «Preguntar al contexto» de Mis cosas y del escritorio.
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use eframe::egui;
use surf_ai::extract::{page_script, parse_page_result, ExtractOptions};
use surf_ai::time::UtcTime;

use super::context::{self, Item};
use super::job::{self, Ask, Job, Update};
use super::{config, render, Gathering, Running};
use crate::i18n::tr;
use crate::notes::editor::{js_str, Slot};
use crate::notes::AskRequest;
use crate::App;

/// Espera máxima por el texto de las páginas (Surf espera a la extracción; aquí, si una página no contesta, se pregunta
/// sin ella).
const GATHER_TIMEOUT: Duration = Duration::from_secs(4);

impl App {
    /// GANCHO de las notas (`notes_ask`): una pregunta hecha en una nota.
    pub(crate) fn chat_ask(&mut self, req: AskRequest) {
        let query = req.query.trim().to_owned();
        if query.is_empty() {
            return;
        }
        self.chat.stats.asked += 1;
        if self.chat.busy(&req.note) {
            self.kit.toasts.info(tr("Ya se está generando una respuesta en esta nota"));
            return;
        }
        // Sin modelo utilizable no se escribe nada en la nota (Surf avisaba al fallar la petición).
        let model = match config::chat_model(&self.settings) {
            Ok(m) => m,
            Err(e) => return self.chat_error(&e),
        };
        let cfg = match model.provider_config() {
            Ok(c) => c,
            Err(e) => return self.chat_error(&e),
        };
        // Búsqueda web (globo): con la herramienta del proveedor; si el modelo no la tiene, no se pregunta.
        let web_search = (std::mem::take(&mut self.chat.force_web) || self.chat.web_search) && self.settings.settings.experimental_chat_web_search;
        if web_search {
            if let Err(msg) = super::web::availability(&model) {
                self.kit.toasts.error(format!("{msg}. {}", tr("Apaga el globo o elige otro modelo en Ajustes → IA.")));
                return;
            }
        }
        // Capturas del contexto: solo a modelos con visión.
        let images: Vec<surf_ai::ImageData> = self.chat.items.iter().filter_map(|i| match i {
            Item::Screenshot { id } => self.chat.shots.iter().find(|s| s.id == *id).map(|s| s.image_data()),
            _ => None,
        }).collect();
        if !images.is_empty() && !model.vision {
            self.kit.toasts.info(format!("{} {}", model.label, tr("no admite imágenes: la captura no se envía.")));
        }
        // `always_include_screenshot_in_chat`: captura de la página activa si no hay ya una en el contexto.
        let shot_wait = if self.settings.settings.always_include_screenshot_in_chat && model.vision && images.is_empty() { self.chat_shot_auto() } else { None };
        let note_html = self.notes.host(req.slot).filter(|h| h.note.as_deref() == Some(req.note.as_str())).map(|h| h.known_html.clone());
        let note_html = note_html.or_else(|| self.notes.data.as_ref().and_then(|d| d.read(&req.note))).unwrap_or_default();
        let note_title = self.notes.data.as_ref().and_then(|d| d.get(&req.note)).map(|n| n.title).unwrap_or_default();
        let ask = Ask {
            note: req.note.clone(),
            note_title,
            note_text: surf_store::text::html_to_text(&note_html),
            query,
            // Campo de chat y barra de comandos: la pregunta se ve en el bloque y la nota baja hasta él (Surf: `Mr`).
            // Desde el propio texto de la nota (Intro/Ctrl+Intro): sin pregunta a la vista (Surf: `ft`).
            show_prompt: req.from_input,
            auto_scroll: req.from_input,
            images,
            web_search,
        };
        let gen_id = surf_store::Store::new_id();
        // Contexto: lo de la fila (la pestaña activa por defecto) + la propia nota (va en `job::build`).
        let mut docs = Vec::new();
        let mut waits = Vec::new();
        let items = self.chat.items.clone();
        for it in &items {
            match it {
                Item::ActiveTab => {
                    if !self.desk.visible() {
                        if let Some(i) = self.tabs.get(self.active).map(|_| self.active) {
                            self.chat_extract_tab(i, &req.note, &mut docs, &mut waits);
                        }
                    }
                }
                Item::Tab { id, .. } => {
                    if let Some(i) = self.tab_index(*id) {
                        self.chat_extract_tab(i, &req.note, &mut docs, &mut waits);
                    }
                }
                Item::Resource { id, .. } => {
                    if let Some(d) = self.chat.store().and_then(|s| context::resource_doc(s, id)) {
                        docs.push(d);
                    }
                }
                Item::Space { id, .. } => docs.extend(self.chat.store().map(|s| context::list_docs(s, Some(id))).unwrap_or_default()),
                Item::Everything => docs.extend(self.chat.store().map(|s| context::list_docs(s, None)).unwrap_or_default()),
                Item::Screenshot { .. } => {}
            }
        }
        // La nota recibe el bloque ya (Surf: `createAIGeneration` antes de la petición), con «Analysing your context…».
        let loading = render::pick(&render::LOADING_INITIAL);
        let begun = self.chat_editor_start(req.slot, &ask, &gen_id, loading);
        self.mark(&format!(
            "chat: pregunta ({} caracteres, {} documentos, {} páginas por leer, {} capturas{}, búsqueda web: {web_search}, bloque en el editor: {begun})",
            ask.query.chars().count(),
            docs.len(),
            waits.len(),
            ask.images.len(),
            if shot_wait.is_some() { " + automática" } else { "" }
        ));
        self.chat.gathering.push(Gathering { gen_id, ask, slot: req.slot, model, cfg, docs, waits, deadline: Instant::now() + GATHER_TIMEOUT, begun, shot_wait });
    }

    /// Texto de una pestaña: nota → su texto; página → el script de extracción de `surf-ai` (Readability).
    fn chat_extract_tab(&mut self, i: usize, asking_note: &str, docs: &mut Vec<surf_ai::context::ContextDoc>, waits: &mut Vec<(std::sync::mpsc::Receiver<String>, String, String, String)>) {
        let (url, title) = (self.tabs[i].url.clone(), self.tabs[i].label().to_owned());
        if let Some(note) = crate::notes::note_of_url(&url) {
            if note != asking_note {
                if let Some(d) = self.chat.store().and_then(|s| context::resource_doc(s, note)) {
                    docs.push(d);
                }
            }
            return;
        }
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        // Si la página está guardada en Mis cosas, sus citas apuntan al recurso (Surf crea uno silencioso).
        let rid = self.chat.store().and_then(|s| s.find_by_url(&url).ok()).and_then(|v| v.into_iter().next()).map(|r| r.id).unwrap_or_default();
        let Some(w) = self.tabs[i].web.as_ref() else {
            // Pestaña sin cargar (perezosa): solo título y dirección.
            docs.push(surf_ai::context::ContextDoc { resource_id: rid, kind: "Link".into(), title: Some(title.clone()), source_url: Some(url.clone()), content: format!("{title}\n{url}"), ..Default::default() });
            return;
        };
        let (tx, rx) = channel::<String>();
        let js = page_script(&ExtractOptions { include_html: false, max_chars: 200_000 });
        let repaint = self.chat.repaint.clone();
        let ok = w
            .view
            .evaluate_script_with_callback(&js, move |res| {
                let _ = tx.send(res);
                if let Some(c) = &repaint {
                    c.request_repaint();
                }
            })
            .is_ok();
        if ok {
            waits.push((rx, rid, url, title));
        }
    }

    /// Crea el bloque en el editor si muestra la nota. Devuelve si se pudo.
    fn chat_editor_start(&mut self, slot: Slot, ask: &Ask, gen_id: &str, loading: &str) -> bool {
        let Some(h) = self.notes.host(slot).filter(|h| h.ready && h.note.as_deref() == Some(ask.note.as_str())) else { return false };
        let opts = serde_json::json!({"id": gen_id, "prompt": ask.query, "showPrompt": ask.show_prompt, "loadingText": loading, "autoScroll": ask.auto_scroll});
        h.eval(&format!("window.surfEditor.generationStart({opts});"));
        true
    }

    fn chat_editor_call(&mut self, slot: Slot, note: &str, js: &str) -> bool {
        match self.notes.host(slot).filter(|h| h.ready && h.note.as_deref() == Some(note)) {
            Some(h) => {
                h.eval(js);
                true
            }
            None => false,
        }
    }

    fn chat_error(&mut self, e: &surf_ai::AiError) {
        let msg = job::error_message(e);
        self.chat.stats.last_error = Some(format!("{:?}", e.kind));
        self.mark(&format!("chat: error {:?} (HTTP {:?})", e.kind, e.status));
        self.kit.toasts.error(msg);
    }

    /// En cada fotograma: catálogo para Ajustes, contexto reunido → petición, y lo que llega del stream → nota.
    pub(crate) fn chat_frame(&mut self, ctx: &egui::Context) {
        if self.chat.repaint.is_none() {
            self.chat.repaint = Some(ctx.clone());
        }
        if !self.chat.catalogue_sent {
            self.chat.catalogue_sent = true;
            self.setwin.set_models(config::settings_catalogue());
        }
        self.chat_poll_gathering(ctx);
        self.chat_poll_running();
        // Seguimientos: el modelo pidió una búsqueda con `:::websearch` (Surf la hacía y volvía a preguntar).
        for (note, slot, query) in std::mem::take(&mut self.chat.followups) {
            self.chat.stats.followups += 1;
            self.chat.force_web = true;
            self.chat_ask(AskRequest { note, slot, query, selection: false, first_line: false, from_input: false });
            self.chat.force_web = false;
        }
    }

    /// Flotantes del chat sobre la página (después de que se vacíen los huecos del fotograma): herramienta de captura,
    /// editor de prompts y su confirmación de borrado.
    pub(crate) fn chat_show(&mut self, ctx: &egui::Context, full: egui::Rect, web: egui::Rect) {
        self.chat_shot_show(ctx, full, web);
        self.chat_prompts_frame(ctx, full);
    }

    fn chat_poll_gathering(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let mut i = 0;
        while i < self.chat.gathering.len() {
            let g = &mut self.chat.gathering[i];
            // Recoge las extracciones que hayan llegado.
            let mut k = 0;
            while k < g.waits.len() {
                match g.waits[k].0.try_recv() {
                    Ok(json) => {
                        let (_, rid, url, title) = g.waits.remove(k);
                        match parse_page_result(&json) {
                            Ok(p) => g.docs.push(p.to_context_doc(&rid, None)),
                            Err(_) => g.docs.push(surf_ai::context::ContextDoc { resource_id: rid, kind: "Link".into(), title: Some(title.clone()), source_url: Some(url.clone()), content: format!("{title}\n{url}"), ..Default::default() }),
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => k += 1,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        g.waits.remove(k);
                    }
                }
            }
            if let Some(rx) = &g.shot_wait {
                match rx.try_recv() {
                    Ok(res) => {
                        g.shot_wait = None;
                        let img = res.ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| i.to_rgba8());
                        if let Some(Ok((jpeg, _, _))) = img.map(|i| super::shot::prepare(&i, None)) {
                            g.ask.images.push(surf_ai::ImageData::from_bytes("image/jpeg", &jpeg));
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(_) => g.shot_wait = None,
                }
            }
            if (!g.waits.is_empty() || g.shot_wait.is_some()) && now < g.deadline {
                ctx.request_repaint_after(Duration::from_millis(100));
                i += 1;
                continue;
            }
            let g = self.chat.gathering.remove(i);
            let session = self.chat.sessions.get(&g.ask.note).cloned();
            let history = match (session, self.chat.store()) {
                (Some(s), Some(store)) => job::history(store, &s),
                _ => Vec::new(),
            };
            let prepared = job::build(&g.model, &g.ask, &g.docs, &history, UtcTime::now());
            if prepared.truncated {
                self.mark("chat: parte del contexto no cabe y se ha recortado");
            }
            if g.ask.images.len() > prepared.dropped_images {
                self.chat.stats.images_sent += 1;
            }
            if g.ask.web_search {
                self.chat.stats.web_requests += 1;
            }
            let repaint = ctx.clone();
            let job = Job::start(g.gen_id, g.ask, g.cfg, prepared, move || repaint.request_repaint());
            self.chat.stats.started += 1;
            self.chat.running.push(Running { job, slot: g.slot, attached: true, begun: g.begun });
        }
    }

    fn chat_poll_running(&mut self) {
        let now = Instant::now();
        let mut i = 0;
        while i < self.chat.running.len() {
            let (slot, note, gen) = {
                let r = &self.chat.running[i];
                (r.slot, r.job.ask.note.clone(), r.job.gen_id.clone())
            };
            // ¿Sigue el editor mostrando la nota? Si no, se suelta (el final irá al fichero).
            let shows = self.notes.host(slot).is_some_and(|h| h.ready && h.note.as_deref() == Some(note.as_str()));
            if !self.chat.running[i].begun {
                if shows && self.chat.running[i].attached {
                    let ask = self.chat.running[i].job.ask.clone();
                    let begun = self.chat_editor_start(slot, &ask, &gen, render::pick(&render::LOADING_INITIAL));
                    self.chat.running[i].begun = begun;
                }
            } else if !shows {
                self.chat.running[i].attached = false;
            }
            let updates = self.chat.running[i].job.poll(now);
            let attached = self.chat.running[i].attached && self.chat.running[i].begun;
            let mut finished = false;
            for u in updates {
                match u {
                    Update::Generating { loading_text } => {
                        if attached {
                            let js = format!("window.surfEditor.generationUpdate({}, {{status:'generating', loadingText:{}}});", js_str(&gen), js_str(loading_text));
                            self.chat_editor_call(slot, &note, &js);
                        }
                    }
                    Update::Loading(text) => {
                        if attached {
                            let js = format!("window.surfEditor.generationUpdate({}, {{loadingText:{}}});", js_str(&gen), js_str(&text));
                            self.chat_editor_call(slot, &note, &js);
                        }
                    }
                    Update::Html(html) => {
                        if attached {
                            let js = format!("window.surfEditor.generationUpdate({}, {{html:{}}});", js_str(&gen), js_str(&html));
                            self.chat_editor_call(slot, &note, &js);
                        }
                    }
                    end => {
                        let Some(plan) = job::plan_end(&end, &self.chat.running[i].job.ask, &gen) else { continue };
                        finished = true;
                        let query = self.chat.running[i].job.ask.query.clone();
                        if attached {
                            self.chat_editor_call(slot, &note, &plan.editor_js);
                        } else {
                            self.chat_patch_note(&note, &gen, &plan.block);
                        }
                        if let Some((raw, sources)) = &plan.persist {
                            self.chat_persist(&note, &query, raw, sources);
                            let job = &self.chat.running[i].job;
                            self.chat.stats.web_searches += job.web_queries.len() as u64;
                            self.chat.stats.web_sources += job.web_sources.len() as u64;
                            // El modelo pidió buscar (`:::websearch`): como Surf, se busca y se vuelve a preguntar.
                            if !job.ask.web_search && self.settings.settings.experimental_chat_web_search {
                                let search = surf_ai::citations::parse_directives(raw).into_iter().find_map(|d| match d {
                                    surf_ai::citations::Directive::WebSearch { query } => Some(query),
                                    _ => None,
                                });
                                let ok = config::chat_model(&self.settings).ok().is_some_and(|m| super::web::availability(&m).is_ok());
                                if let (Some(q), true) = (search, ok) {
                                    self.chat.followups.push((note.clone(), slot, super::web::followup_query(&q, &query)));
                                }
                            }
                        }
                        match (&plan.error, plan.stopped, plan.persist.is_some()) {
                            (Some(e), _, _) => {
                                self.chat.stats.failed += 1;
                                self.chat_error(e);
                            }
                            (None, true, _) => self.chat.stats.stopped += 1,
                            (None, false, true) => self.chat.stats.completed += 1,
                            _ => {}
                        }
                    }
                }
            }
            if finished {
                self.chat.running.remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// La respuesta terminó con el editor en otra nota: el bloque final se escribe en el fichero de la nota (con la
    /// copia de seguridad de las notas) y se refresca cualquier editor que la muestre.
    fn chat_patch_note(&mut self, note: &str, gen: &str, block: &str) {
        let Some(d) = self.notes.data.as_mut() else { return };
        let Some(old) = d.read(note) else { return };
        let Some(new) = render::apply_final(&old, gen, block) else { return };
        match d.save(note, &new) {
            Ok(_) => {
                self.chat.stats.patched_files += 1;
                for slot in [Slot::Side, Slot::Full] {
                    if let Some(h) = self.notes.host(slot) {
                        if h.note.as_deref() == Some(note) && !h.focused {
                            h.refresh(&new);
                        }
                    }
                }
            }
            Err(e) => self.mark(&format!("chat: no se pudo escribir la respuesta en la nota: {e}")),
        }
    }

    fn chat_persist(&mut self, note: &str, query: &str, raw: &str, sources: &[surf_ai::citations::SourceRef]) {
        let session = self.chat.sessions.get(note).cloned();
        let Some(store) = self.chat.store() else { return };
        match job::persist(store, note, session.as_deref(), query, raw, sources) {
            Ok(id) => {
                self.chat.sessions.insert(note.to_owned(), id);
                self.chat.stats.persisted += 1;
                self.stuff.changed();
            }
            Err(e) => self.mark(&format!("chat: no se pudo guardar la conversación: {e}")),
        }
    }

    /// «Parar»: corta la conexión. Lo que ya llegó se queda en la nota.
    pub(crate) fn chat_stop(&mut self, note: &str) {
        if let Some(r) = self.chat.running.iter_mut().find(|r| r.job.ask.note == note && r.job.running()) {
            r.job.stop();
        }
        if let Some(i) = self.chat.gathering.iter().position(|g| g.ask.note == note) {
            let g = self.chat.gathering.remove(i);
            if let Some(plan) = job::plan_end(&Update::Stopped, &g.ask, &g.gen_id) {
                self.chat_editor_call(g.slot, note, &plan.editor_js);
            }
            self.chat.stats.stopped += 1;
        }
    }

    /// Clic en una cita de la nota (Surf `ot`): una nota se abre como pestaña; lo demás, su página (`addPageTab`).
    pub(crate) fn chat_citation_click(&mut self, data: &serde_json::Value) {
        let info = data.get("info").unwrap_or(data);
        let source = info.get("source");
        let rid = source.and_then(|s| s.get("resource_id")).and_then(|v| v.as_str()).unwrap_or("").to_owned();
        let mut url = source.and_then(|s| s.get("metadata")).and_then(|m| m.get("url")).and_then(|v| v.as_str()).unwrap_or("").to_owned();
        if !rid.is_empty() {
            if self.notes.data.as_ref().is_some_and(|d| d.get(&rid).is_some()) {
                self.notes_open_tab(&rid, true);
                return;
            }
            if url.is_empty() {
                url = self.chat.store().and_then(|s| s.get_resource(&rid).ok().flatten()).map(|r| r.source_uri).unwrap_or_default();
            }
        }
        if url.starts_with("http://") || url.starts_with("https://") {
            self.new_tab(&url, true);
        } else {
            self.kit.toasts.info(tr("Esta cita no tiene una página que abrir"));
        }
    }

    /// «Usar en el chat» (Mis cosas, escritorio): los recursos pasan a la fila de contexto y se abre el chat.
    pub(crate) fn chat_use_resources(&mut self, ids: &[String]) {
        for id in ids {
            let title = self.chat.store().and_then(|s| s.get_resource(id).ok().flatten()).map(|r| r.name).unwrap_or_default();
            context::add(&mut self.chat.items, Item::Resource { id: id.clone(), title });
        }
        self.chat_open_with_context();
    }

    /// «Preguntar al contexto» (Mis cosas): el contexto entero (o todo, desde la biblioteca) como contexto del chat.
    pub(crate) fn chat_use_space(&mut self, space: Option<&str>) {
        let item = match space {
            Some(id) => {
                let name = self.chat.store().and_then(|s| s.get_space(id).ok().flatten()).map(|s| s.name().to_owned()).unwrap_or_default();
                Item::Space { id: id.to_owned(), name }
            }
            None => Item::Everything,
        };
        self.chat.items.retain(|i| *i != Item::ActiveTab);
        context::add(&mut self.chat.items, item);
        self.chat_open_with_context();
    }

    fn chat_open_with_context(&mut self) {
        self.chat.row_open = true;
        if !self.notes.open {
            self.notes_open(false);
        }
        self.mark(&format!("chat: contexto con {} elementos", self.chat.items.len()));
    }

    /// Barra de comandos, «Preguntar» (Ctrl+Intro): se pregunta en la nota del panel, como desde el campo de chat.
    pub(crate) fn chat_ask_text(&mut self, text: &str) {
        self.notes_open(false);
        let Some(note) = self.notes.active.clone() else {
            self.kit.toasts.error(tr("No se ha podido abrir el bloc de notas"));
            return;
        };
        self.chat_ask(AskRequest { note, slot: Slot::Side, query: text.to_owned(), selection: false, first_line: false, from_input: true });
    }

    /// Órdenes de prueba `{"notes":["chat…", arg]}`: `chatask` (pregunta en la nota del panel como desde el campo de
    /// chat), `chatstop`, `chatdump` (recuentos en JSON al fichero `arg`; sin textos).
    pub(crate) fn chat_test(&mut self, verb: &str, arg: &str) {
        match verb {
            "chatask" => {
                if let Some(note) = self.notes.active.clone() {
                    self.chat_ask(AskRequest { note, slot: Slot::Side, query: arg.to_owned(), selection: false, first_line: false, from_input: true });
                }
            }
            "chatstop" => {
                if let Some(note) = self.notes.active.clone() {
                    self.chat_stop(&note);
                }
            }
            // Extras: `chatweb` on/off (globo), `chatshot` (herramienta de área), `chatprompt` «nombre|texto» (crea uno),
            // `chatprompts` (abre el desplegable en el campo del panel), `chatrun` N (ejecuta el prompt N).
            "chatweb" => self.chat.web_search = arg != "off",
            "chatshot" => self.chat_shot_start(),
            "chatprompt" => {
                let (name, text) = arg.split_once('|').unwrap_or((arg, arg));
                let r = self.chat.store().map(|s| super::prompts::create(s, name, text, super::prompts::DEFAULT_EMOJI));
                self.mark(&format!("chat: prompt de prueba creado: {}", r.is_some_and(|r| r.is_ok())));
            }
            "chatprompts" => {
                let anchor = self.notes.side_body.map(|b| egui::Rect::from_min_size(egui::pos2(b.right() - 101.7, b.bottom() - 93.7), egui::vec2(35.0, 35.0)));
                self.chat_prompts_click(Slot::Side, anchor.unwrap_or(egui::Rect::from_min_size(egui::pos2(900.0, 900.0), egui::vec2(35.0, 35.0))));
            }
            "chatrun" => self.chat_prompts_action("chat.prompt-run", arg.parse().unwrap_or(0)),
            "chatdump" => {
                let v = serde_json::json!({
                    "web_search": self.chat.web_search,
                    "shots": self.chat.shots.iter().map(|s| [s.w, s.h, s.jpeg.len() as u32]).collect::<Vec<_>>(),
                    "picker": self.chat.picker.is_some(),
                    "picker_bar": self.chat.picker.as_ref().is_some_and(|p| p.bar),
                    "picker_ready": self.chat.picker.as_ref().is_some_and(|p| p.ready()),
                    "picker_sel": self.chat.picker.as_ref().and_then(|p| p.selection()).map(|r| [r.left(), r.top(), r.width(), r.height()]),
                    "bar": self.bar.is_some(),
                    "prompts": self.chat.prompts.items.len(),
                    "prompt_editor": self.chat.prompts.editor.is_some(),
                    "stats": self.chat.stats,
                    "gathering": self.chat.gathering.len(),
                    "running": self.chat.running.len(),
                    "items": self.chat.items.len(),
                    "row_open": self.chat.row_open,
                    "sessions": self.chat.sessions.len(),
                });
                let _ = std::fs::write(arg, serde_json::to_vec_pretty(&v).unwrap_or_default());
            }
            _ => self.mark(&format!("chat: orden de prueba desconocida «{verb}»")),
        }
    }
}
