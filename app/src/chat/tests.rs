//! Pruebas de la pieza de IA contra un servidor falso en 127.0.0.1 (nunca un proveedor real; claves `sk-test-…`).
//! Cubren: petición con el prompt de notas de Surf y el contexto; respuesta en streaming → bloque `<generation>` en la
//! nota guardada; citas guardadas con `surf-store`; «Parar» corta la conexión; errores 401/429/contexto largo con su
//! aviso y la nota intacta; nada se escribe si la petición no llega a empezar.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use surf_ai::context::ContextDoc;
use surf_ai::prompts::PromptId;
use surf_ai::time::UtcTime;
use surf_ai::{AiErrorKind, ChatClient, ClientOptions, ProviderConfig};
use surf_store::Store;

use super::job::{self, Ask, Job, Update};
use super::mock::{oa, MockServer, Reply};
use super::{config, render};
use crate::secret::Secret;
use crate::settings::model::{ModelSetting, Settings};

/// Ajustes con un modelo propio que apunta al servidor falso.
fn settings_for(url: &str) -> Settings {
    let mut s = Settings::default();
    s.settings.model_settings.push(ModelSetting {
        id: "mock".into(),
        label: "Falso".into(),
        provider_url: format!("{url}/v1"),
        custom_model_name: "falso-1".into(),
        custom_key: Secret::new("sk-test-FAKE-chat"),
        ..Default::default()
    });
    s.settings.selected_model = "mock".into();
    s
}

fn cfg_for(url: &str) -> (surf_ai::keys::EffectiveModel, ProviderConfig) {
    let m = config::chat_model(&settings_for(url)).expect("modelo");
    let c = m.provider_config().expect("config");
    (m, c)
}

fn ask(show_prompt: bool) -> Ask {
    Ask { note: "nota-1".into(), note_title: "Mi nota".into(), note_text: "Texto de la nota PRUEBA-NOTA".into(), query: "¿Qué dice la página?".into(), show_prompt, auto_scroll: show_prompt, images: Vec::new(), web_search: false }
}

fn page_doc() -> ContextDoc {
    ContextDoc { resource_id: "r-pagina".into(), kind: "Article".into(), title: Some("Página".into()), source_url: Some("https://example.com/p".into()), content: "Contenido de la página PRUEBA-PAGINA".into(), ..Default::default() }
}

fn no_retry() -> ChatClient {
    ChatClient::new(ClientOptions { max_retries: 0, ..Default::default() })
}

/// Hasta que termine (o 10 s). `now` adelantado para que el repintado por tiempo no retenga nada.
fn run(job: &mut Job) -> Vec<Update> {
    let mut out = Vec::new();
    let end = Instant::now() + Duration::from_secs(10);
    while job.running() && Instant::now() < end {
        out.extend(job.poll(Instant::now() + Duration::from_secs(1)));
        std::thread::sleep(Duration::from_millis(5));
    }
    out
}

fn sse(parts: &[&str]) -> Reply {
    let mut ev: Vec<String> = parts.iter().map(|p| oa(&serde_json::json!({"choices":[{"index":0,"delta":{"content":p},"finish_reason":null}]}).to_string())).collect();
    ev.push(oa(r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#));
    ev.push("data: [DONE]\n\n".to_string());
    Reply::sse(&ev)
}

/// Perfil temporal con una nota.
struct TempProfile {
    dir: PathBuf,
    store: Option<Store>,
}

impl TempProfile {
    fn new(tag: &str) -> (TempProfile, String) {
        let dir = std::env::temp_dir().join(format!("surf-chat-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open_or_create(&dir).expect("perfil");
        let n = store.create_note(Some("Mi nota"), None).expect("nota");
        store.write_note(&n.id, "<p data-uuid=\"a\">Pregunta</p><p data-uuid=\"b\"></p>").expect("guardar");
        (TempProfile { dir, store: Some(store) }, n.id)
    }
    fn store(&self) -> &Store {
        self.store.as_ref().expect("store")
    }
}

impl Drop for TempProfile {
    fn drop(&mut self) {
        self.store = None;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn request_uses_surf_note_prompt_and_context() {
    let server = MockServer::start(|_, _| sse(&["<answer>ok</answer>"]));
    let (model, cfg) = cfg_for(&server.url());
    let a = ask(true);
    let prepared = job::build(&model, &a, &[page_doc()], &[], UtcTime::now());
    let mut job = Job::start_with(&no_retry(), "g1".into(), a.clone(), cfg, prepared, || {});
    run(&mut job);
    let rec = server.recorded();
    assert_eq!(rec.len(), 1);
    assert!(rec[0].path.ends_with("/v1/chat/completions"), "{}", rec[0].path);
    assert_eq!(rec[0].header("authorization").as_deref(), Some("Bearer sk-test-FAKE-chat"));
    let body = rec[0].json();
    assert_eq!(body["model"], "falso-1");
    assert_eq!(body["stream"], true);
    let msgs = body["messages"].as_array().expect("mensajes");
    // Sistema = prompt `note_chat` de Surf (+ fecha).
    assert_eq!(msgs[0]["role"], "system");
    let sys = msgs[0]["content"].as_str().unwrap_or("");
    let first_line = PromptId::NoteChat.text().lines().next().unwrap_or("");
    assert!(!first_line.is_empty() && sys.starts_with(first_line), "prompt de sistema");
    // Contexto: la nota (tipo Note) y la página, cada una en su mensaje; la pregunta al final.
    let all = serde_json::to_string(msgs).unwrap();
    assert!(all.contains("PRUEBA-NOTA") && all.contains("\\\"type\\\":\\\"Note\\\""), "la nota va como contexto");
    assert!(all.contains("PRUEBA-PAGINA") && all.contains("https://example.com/p"), "la página va como contexto");
    let last = msgs.last().unwrap();
    assert_eq!(last["role"], "user");
    assert_eq!(last["content"], "¿Qué dice la página?");
}

#[test]
fn streamed_answer_lands_in_the_note_with_citations() {
    let server = MockServer::start(|_, _| sse(&["<answer>Hola ", "**mundo** <citation>1</cit", "ation> y más.", "\n\n- uno\n- dos</answer>"]));
    let (model, cfg) = cfg_for(&server.url());
    let a = ask(false);
    let prepared = job::build(&model, &a, &[page_doc()], &[], UtcTime::now());
    assert!(!prepared.sources.is_empty());
    let mut job = Job::start_with(&no_retry(), "gen-1".into(), a.clone(), cfg, prepared, || {});
    let ups = run(&mut job);
    assert!(matches!(ups.first(), Some(Update::Generating { .. })), "primero pasa a «generating»: {ups:?}");
    assert!(ups.iter().any(|u| matches!(u, Update::Html(_))), "llega contenido mientras se escribe");
    // Nunca se enseña una etiqueta a medias.
    for u in &ups {
        if let Update::Html(h) = u {
            assert!(!h.contains("&lt;cit") && !h.contains("<answer"), "{h}");
        }
    }
    let end = ups.last().cloned().expect("final");
    let Update::Completed { html, raw, sources, stopped } = &end else { panic!("{end:?}") };
    assert!(!stopped);
    assert!(html.contains("<strong>mundo</strong> <citation data-id=\"1\" data-info=\""), "{html}");
    assert!(html.contains("<li>uno</li>"), "{html}");
    assert!(raw.starts_with("<answer>"));
    assert!(sources.iter().any(|s| s.id == "1"), "la cita 1 tiene fuente");

    // Plan del final: bloque completo y turno a guardar.
    let plan = job::plan_end(&end, &a, "gen-1").expect("plan");
    assert!(plan.error.is_none());
    assert!(plan.editor_js.contains("generationEnd(\"gen-1\", 'completed')"), "{}", plan.editor_js);

    // Se escribe en la nota (camino del fichero, el que se usa si el editor ya no la muestra) y se guarda.
    let (tp, note) = TempProfile::new("stream");
    let st = tp.store();
    let old = st.read_note(&note).unwrap();
    let new = render::apply_final(&old, "gen-1", &plan.block).expect("cambia");
    assert!(st.write_note(&note, &new).unwrap());
    let saved = st.read_note(&note).unwrap();
    assert!(saved.starts_with("<p data-uuid=\"a\">Pregunta</p><generation data-id=\"gen-1\" data-status=\"completed\"><output data-id=\"gen-1\"><p>Hola <strong>mundo</strong>"), "{saved}");
    assert!(saved.ends_with("</generation><p data-uuid=\"b\"></p>"));
    assert!(st.note_text(&note).unwrap().contains("mundo"), "el texto de la nota se reindexa");

    // Citas y conversación con `surf-store`.
    let (raw, sources) = plan.persist.clone().expect("se guarda");
    let session = job::persist(st, &note, None, &a.query, &raw, &sources).expect("guardar turno");
    let msgs = st.chat_messages(&session, true).unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!((msgs[0].role.as_str(), msgs[0].content.as_str()), ("user", "¿Qué dice la página?"));
    assert_eq!(msgs[1].role, "assistant");
    assert!(msgs[1].content.starts_with("<answer>"));
    assert!(!msgs[1].sources.is_empty() && msgs[1].sources.iter().all(|s| ["nota-1", "r-pagina"].contains(&s.resource_id.as_str())), "citas guardadas");
    assert!(msgs[1].sources.iter().any(|s| s.id == "1"));
    assert!(st.get_note(&note).unwrap().unwrap().linked_chats.contains(&session), "la conversación queda enlazada a la nota");
    // Segunda pregunta: misma conversación; el historial vuelve en la siguiente petición.
    let again = job::persist(st, &note, Some(&session), "otra", "<answer>x</answer>", &[]).unwrap();
    assert_eq!(again, session);
    assert_eq!(job::history(st, &session).len(), 4);
    drop(server);
}

#[test]
fn stop_really_closes_the_connection() {
    // Manda un trozo y se queda colgado (un modelo que sigue escribiendo).
    let server = MockServer::start(|_, _| {
        let mut r = Reply::sse(&[oa(r#"{"choices":[{"index":0,"delta":{"content":"<answer>Empiezo a"},"finish_reason":null}]}"#)]);
        r.hang = true;
        r
    });
    let (model, cfg) = cfg_for(&server.url());
    let a = ask(true);
    let prepared = job::build(&model, &a, &[], &[], UtcTime::now());
    let mut job = Job::start_with(&no_retry(), "g".into(), a.clone(), cfg, prepared, || {});
    let t = Instant::now();
    let mut seen = false;
    while !seen && t.elapsed() < Duration::from_secs(5) {
        seen = job.poll(Instant::now() + Duration::from_secs(1)).iter().any(|u| matches!(u, Update::Html(_)));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(seen, "llegó el primer trozo");
    job.stop();
    let ups = run(&mut job);
    let end = ups.last().cloned().expect("final");
    let Update::Completed { stopped, html, .. } = &end else { panic!("{end:?}") };
    assert!(*stopped && html.contains("Empiezo a"), "lo recibido se queda");
    // El servidor ve cerrarse la conexión.
    let t = Instant::now();
    while server.disconnected.lock().unwrap().is_none() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(server.disconnected.lock().unwrap().is_some(), "la conexión se cerró de verdad");
}

#[test]
fn stop_before_any_text_leaves_nothing() {
    let server = MockServer::start(|_, _| {
        let mut r = Reply::sse::<&str>(&[]);
        r.hang = true;
        r
    });
    let (model, cfg) = cfg_for(&server.url());
    let a = ask(false);
    let prepared = job::build(&model, &a, &[], &[], UtcTime::now());
    let mut job = Job::start_with(&no_retry(), "g".into(), a.clone(), cfg, prepared, || {});
    std::thread::sleep(Duration::from_millis(150));
    job.stop();
    let ups = run(&mut job);
    assert_eq!(ups.last(), Some(&Update::Stopped));
    let plan = job::plan_end(&Update::Stopped, &a, "g").unwrap();
    assert!(plan.persist.is_none() && plan.error.is_none());
    assert_eq!(plan.block, "", "sin pregunta a la vista no queda bloque");
    assert!(plan.editor_js.contains("generationRemove"));
}

/// Un error HTTP del servidor falso → aviso concreto, nada guardado y la nota como estaba (o, con la pregunta a la
/// vista, el bloque `failed` sin respuesta, como Surf).
fn error_case(status: u16, body: &'static str, want: AiErrorKind, msg_part: &str) {
    let server = MockServer::start(move |_, _| Reply::json(status, body));
    let (model, cfg) = cfg_for(&server.url());
    for show in [false, true] {
        let a = ask(show);
        let prepared = job::build(&model, &a, &[], &[], UtcTime::now());
        let mut job = Job::start_with(&no_retry(), "gx".into(), a.clone(), cfg.clone(), prepared, || {});
        let ups = run(&mut job);
        let end = ups.last().cloned().expect("final");
        let Update::Failed(e) = &end else { panic!("{end:?}") };
        assert_eq!(e.kind, want, "HTTP {status}");
        let text = job::error_message(e);
        assert!(text.contains(msg_part), "«{text}» debería decir «{msg_part}»");
        assert!(!text.contains("sk-test"), "el aviso no enseña la clave");
        let plan = job::plan_end(&end, &a, "gx").unwrap();
        assert!(plan.persist.is_none());
        let (tp, note) = TempProfile::new(&format!("err{status}{show}"));
        let st = tp.store();
        let old = st.read_note(&note).unwrap();
        // El editor ya había guardado el bloque a medias (con el indicador).
        let half = render::patch_note(&old, "gx", "<generation data-id=\"gx\" data-status=\"initializing\"><output data-id=\"gx\"></output><loading data-text=\"Analysing your context…\"></loading></generation>");
        let fixed = render::apply_final(&half, "gx", &plan.block).expect("se arregla");
        if show {
            assert!(fixed.contains("<generation data-id=\"gx\" data-status=\"failed\"><prompt data-id=\"gx\">¿Qué dice la página?</prompt></generation>"), "{fixed}");
            assert!(!fixed.contains("<loading") && !fixed.contains("<output"));
        } else {
            assert_eq!(fixed, old, "sin pregunta a la vista, la nota vuelve a estar como antes");
        }
        // Si el bloque nunca llegó al fichero, no se escribe nada.
        assert_eq!(render::apply_final(&old, "gx", if show { &plan.block } else { "" }).is_none(), !show);
        assert_eq!(st.list_chat_sessions(None).unwrap().len(), 0, "no se guarda ninguna conversación");
    }
}

#[test]
fn bad_key_401() {
    error_case(401, r#"{"error":{"message":"Incorrect API key provided","type":"invalid_request_error","code":"invalid_api_key"}}"#, AiErrorKind::BadKey, "clave");
}

#[test]
fn rate_limited_429() {
    error_case(429, r#"{"error":{"message":"Rate limit reached","type":"requests","code":"rate_limit_exceeded"}}"#, AiErrorKind::RateLimited, "Demasiadas peticiones");
}

#[test]
fn context_too_long() {
    error_case(400, r#"{"error":{"message":"This model's maximum context length is 128000 tokens","type":"invalid_request_error","code":"context_length_exceeded"}}"#, AiErrorKind::ContextTooLong, "demasiado largo");
}

#[test]
fn request_that_never_starts_writes_nothing() {
    // Sin clave: no hay modelo → la app avisa y no toca la nota (`chat_ask` vuelve antes de crear el bloque).
    let mut s = Settings::default();
    s.settings.selected_model = "claude-sonnet-5-5".into();
    let e = config::chat_model(&s).map(|_| ()).unwrap_err();
    assert_eq!(e.kind, AiErrorKind::MissingKey);
    assert!(job::error_message(&e).contains("Ajustes"));
    // Servidor que no existe: error de red sin haber empezado.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (model, cfg) = cfg_for(&format!("http://127.0.0.1:{port}"));
    let a = ask(false);
    let prepared = job::build(&model, &a, &[], &[], UtcTime::now());
    let mut job = Job::start_with(&no_retry(), "gn".into(), a.clone(), cfg, prepared, || {});
    let ups = run(&mut job);
    let end = ups.last().cloned().expect("final");
    assert!(matches!(&end, Update::Failed(e) if e.kind == AiErrorKind::Network), "{end:?}");
    assert!(!job.started);
    let plan = job::plan_end(&end, &a, "gn").unwrap();
    assert!(plan.persist.is_none());
    let (tp, note) = TempProfile::new("never");
    let st = tp.store();
    let old = st.read_note(&note).unwrap();
    assert!(render::apply_final(&old, "gn", &plan.block).is_none(), "la nota no se escribe");
    assert_eq!(st.list_chat_sessions(None).unwrap().len(), 0);
}

#[test]
fn empty_answer_is_an_error_like_surf() {
    let server = MockServer::start(|_, _| sse(&["<answer></answer>"]));
    let (model, cfg) = cfg_for(&server.url());
    let a = ask(false);
    let prepared = job::build(&model, &a, &[], &[], UtcTime::now());
    let mut job = Job::start_with(&no_retry(), "ge".into(), a, cfg, prepared, || {});
    let ups = run(&mut job);
    assert!(matches!(ups.last(), Some(Update::Failed(_))));
}

// ------------------------------------------------------------------ extras: capturas (visión) y búsqueda web

/// Una captura real preparada como las de la herramienta (JPEG reducido).
fn shot_image() -> surf_ai::ImageData {
    let img = image::RgbaImage::from_fn(2400, 1600, |x, y| image::Rgba([(x % 200) as u8, (y % 200) as u8, 90, 255]));
    let (jpeg, w, h) = super::shot::prepare(&img, None).expect("jpeg");
    assert!(w <= super::shot::MAX_SIDE && h <= super::shot::MAX_SIDE);
    surf_ai::ImageData::from_bytes("image/jpeg", &jpeg)
}

#[test]
fn screenshot_goes_only_to_vision_models_as_image_after_the_question() {
    let server = MockServer::start(|_, _| sse(&["<answer>Veo un degradado.</answer>"]));
    let mut a = ask(true);
    a.images = vec![shot_image()];
    // Modelo con visión: la imagen va tras la pregunta, como data URL JPEG.
    let mut s = settings_for(&server.url());
    s.settings.model_settings[0].vision = true;
    let m = config::chat_model(&s).expect("modelo");
    let p = job::build(&m, &a, &[], &[], UtcTime::now());
    assert_eq!(p.dropped_images, 0);
    let mut j = Job::start_with(&no_retry(), "gv".into(), a.clone(), m.provider_config().expect("cfg"), p, || {});
    run(&mut j);
    let body = server.recorded()[0].json();
    let msgs = body["messages"].as_array().expect("mensajes").clone();
    let last = msgs.last().expect("último");
    assert_eq!(last["role"], "user");
    let url = last["content"][0]["image_url"]["url"].as_str().unwrap_or("");
    assert!(url.starts_with("data:image/jpeg;base64,"), "imagen JPEG");
    assert!(url.len() < 1_500_000, "reducida antes de mandarla ({} bytes)", url.len());
    assert_eq!(msgs[msgs.len() - 2]["content"], "¿Qué dice la página?");
    // Modelo sin visión: no sale ninguna imagen y se cuenta como quitada (la interfaz avisa).
    s.settings.model_settings[0].vision = false;
    let m = config::chat_model(&s).expect("modelo");
    let p = job::build(&m, &a, &[], &[], UtcTime::now());
    assert_eq!(p.dropped_images, 1);
    assert!(p.request.messages.iter().all(|m| m.content.iter().all(|c| matches!(c, surf_ai::ContentPart::Text(_)))), "sin imágenes");
    let mut j = Job::start_with(&no_retry(), "gn".into(), a, m.provider_config().expect("cfg"), p, || {});
    run(&mut j);
    assert!(!String::from_utf8_lossy(&server.recorded()[1].body).contains("data:image/"));
}

#[test]
fn web_search_answer_shows_results_and_cites_like_surf() {
    let events = vec![
        oa(r#"{"choices":[{"index":0,"delta":{"content":"<answer>Hoy hace sol ([aemet.es](https://www.aemet.es/madrid))."},"finish_reason":null}]}"#),
        oa(r#"{"choices":[{"index":0,"delta":{"annotations":[{"type":"url_citation","url_citation":{"url":"https://b.example/t","title":"Otra fuente"}}]},"finish_reason":null}]}"#),
        oa(r#"{"choices":[{"index":0,"delta":{"content":" Según la nota, nada más.</answer>"},"finish_reason":"stop"}]}"#),
        "data: [DONE]\n\n".to_string(),
    ];
    let server = MockServer::start(move |_, _| Reply::sse(&events));
    let (model, cfg) = cfg_for(&server.url());
    let mut a = ask(true);
    a.web_search = true;
    assert_eq!(super::web::availability(&model), Ok(surf_ai::web::Support::Compatible));
    let p = job::build(&model, &a, &[page_doc()], &[], UtcTime::now());
    assert!(p.request.web_search);
    let mut j = Job::start_with(&no_retry(), "gw".into(), a.clone(), cfg, p, || {});
    let ups = run(&mut j);
    let body = server.recorded()[0].json();
    assert!(body["web_search_options"].is_object(), "petición con búsqueda web");
    let sys: Vec<&str> = body["messages"].as_array().expect("m").iter().filter(|m| m["role"] == "system").filter_map(|m| m["content"].as_str()).collect();
    assert!(sys.iter().any(|t| t.contains("built-in web search tool")), "aviso de herramienta para el modelo");
    let Some(Update::Completed { html, raw, sources, .. }) = ups.iter().find(|u| matches!(u, Update::Completed { .. })).cloned() else { panic!("sin final: {ups:?}") };
    // Resultados delante (Surf: «Found N results») y cita normal de Surf con la URL de la fuente.
    assert!(html.contains("<summary>2 resultados encontrados</summary>"), "{html}");
    assert!(html.contains("<citation data-id=\"w1\""), "{html}");
    assert!(html.contains("aemet.es"));
    assert!(raw.contains("<citation>w1</citation>"));
    let w1 = sources.iter().find(|s| s.id == "w1").expect("fuente w1");
    assert_eq!(w1.url.as_deref(), Some("https://www.aemet.es/madrid"));
    // Se guarda como las citas de Surf (url en metadata).
    let (prof, note) = TempProfile::new("web");
    job::persist(prof.store(), &note, None, &a.query, &raw, &sources).expect("guardar");
    let sess = prof.store().list_chat_sessions(None).unwrap_or_default();
    let msgs = sess.first().map(|s| prof.store().chat_messages(&s.id, false).unwrap_or_default()).unwrap_or_default();
    let srcs = msgs.last().map(|m| serde_json::to_string(&m.sources).unwrap_or_default()).unwrap_or_default();
    assert!(srcs.contains("https://www.aemet.es/madrid"), "{srcs}");
}

#[test]
fn web_search_directive_followup_and_unsupported_model() {
    // `:::websearch` en la respuesta: la consulta de seguimiento lleva la búsqueda y la pregunta original.
    let raw = "<answer>Necesito buscar.\n\n:::websearch{query=\"precio luz hoy\"}</answer>";
    let q = surf_ai::citations::parse_directives(raw).into_iter().find_map(|d| match d {
        surf_ai::citations::Directive::WebSearch { query } => Some(query),
        _ => None,
    });
    assert_eq!(q.as_deref(), Some("precio luz hoy"));
    let f = super::web::followup_query("precio luz hoy", "¿Cuánto cuesta la luz?");
    assert!(f.contains("precio luz hoy") && f.ends_with("¿Cuánto cuesta la luz?"));
    // Un modelo sin búsqueda web: motivo claro para el usuario.
    let mut s = Settings::default();
    s.settings.selected_model = "o3-mini".into();
    s.provider_keys.insert("open-ai".into(), Secret::new("sk-test-FAKE-x"));
    let m = config::chat_model(&s).expect("modelo");
    let err = super::web::availability(&m).expect_err("sin búsqueda web");
    assert!(err.contains("búsqueda web"));
}
