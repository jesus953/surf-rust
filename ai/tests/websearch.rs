//! Búsqueda web con la herramienta de cada proveedor, contra el servidor falso local (claves falsas; nada
//! sale de 127.0.0.1): forma de la petición y lectura de búsquedas, fuentes y citas.

mod common;

use std::time::{Duration, Instant};

use common::{an, oa, MockServer, Reply};
use surf_ai::types::Message;
use surf_ai::web::WebSource;
use surf_ai::{AiErrorKind, ChatClient, ChatRequest, ClientOptions, ProviderConfig, StreamEvent};

fn quick() -> ChatClient {
    ChatClient::new(ClientOptions { connect_timeout: Duration::from_secs(2), idle_timeout: Duration::from_secs(5), max_retries: 0, ..ClientOptions::default() })
}

struct Got {
    text: String,
    queries: Vec<String>,
    sources: Vec<WebSource>,
    error: Option<AiErrorKind>,
}

fn run(client: &ChatClient, cfg: ProviderConfig, req: ChatRequest) -> Got {
    let mut h = client.stream(cfg, req);
    let mut g = Got { text: String::new(), queries: Vec::new(), sources: Vec::new(), error: None };
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        match h.recv_timeout(Duration::from_millis(100)) {
            Some(StreamEvent::Delta(t)) => g.text.push_str(&t),
            Some(StreamEvent::WebSearch(q)) => g.queries.push(q),
            Some(StreamEvent::WebSource(s)) => g.sources.push(s),
            Some(StreamEvent::Done(_)) => return g,
            Some(StreamEvent::Error(e)) => {
                g.error = Some(e.kind);
                return g;
            }
            _ => {}
        }
    }
    panic!("sin final");
}

fn req(model: &str) -> ChatRequest {
    ChatRequest::new(model, vec![Message::system("sys"), Message::user("¿Qué tiempo hace hoy en Madrid?")]).with_web_search(true)
}

#[test]
fn anthropic_web_search_tool_results_and_citations() {
    let events = vec![
        an("message_start", r#"{"type":"message_start","message":{"model":"claude-opus-5-5","usage":{"input_tokens":10,"output_tokens":1}}}"#),
        an("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#),
        an("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Voy a buscarlo."}}"#),
        an("content_block_stop", r#"{"type":"content_block_stop","index":0}"#),
        an("content_block_start", r#"{"type":"content_block_start","index":1,"content_block":{"type":"server_tool_use","id":"srvtoolu_1","name":"web_search","input":{}}}"#),
        an("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"query\": \"tiempo "}}"#),
        an("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"Madrid hoy\"}"}}"#),
        an("content_block_stop", r#"{"type":"content_block_stop","index":1}"#),
        an("content_block_start", r#"{"type":"content_block_start","index":2,"content_block":{"type":"web_search_tool_result","tool_use_id":"srvtoolu_1","content":[{"type":"web_search_result","url":"https://www.aemet.es/madrid","title":"AEMET Madrid","encrypted_content":"x","page_age":null},{"type":"web_search_result","url":"https://example.com/tiempo","title":"Ejemplo","encrypted_content":"y"}]}}"#),
        an("content_block_stop", r#"{"type":"content_block_stop","index":2}"#),
        an("content_block_start", r#"{"type":"content_block_start","index":3,"content_block":{"type":"text","text":"","citations":[]}}"#),
        an("content_block_delta", r#"{"type":"content_block_delta","index":3,"delta":{"type":"citations_delta","citation":{"type":"web_search_result_location","url":"https://www.aemet.es/madrid","title":"AEMET Madrid","encrypted_index":"z","cited_text":"Soleado"}}}"#),
        an("content_block_delta", r#"{"type":"content_block_delta","index":3,"delta":{"type":"text_delta","text":"Hoy está soleado."}}"#),
        an("content_block_stop", r#"{"type":"content_block_stop","index":3}"#),
        an("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":20}}"#),
        an("message_stop", r#"{"type":"message_stop"}"#),
    ];
    let srv = MockServer::start(move |_, _| Reply::sse(&events));
    let cfg = ProviderConfig::anthropic("sk-ant-test-FAKE-web").with_base_url(srv.url());
    let g = run(&quick(), cfg, req("claude-opus-5-5"));
    assert_eq!(g.error, None);
    assert_eq!(g.text, "Voy a buscarlo.Hoy está soleado.<citation>w1</citation>");
    assert_eq!(g.queries, vec!["tiempo Madrid hoy".to_string()]);
    assert_eq!(g.sources.iter().map(|s| (s.id.as_str(), s.title.as_str())).collect::<Vec<_>>(), vec![("w1", "AEMET Madrid"), ("w2", "Ejemplo")]);
    let r = &srv.recorded()[0];
    assert_eq!(r.path, "/v1/messages");
    let b = r.json();
    assert_eq!(b["tools"][0]["type"], "web_search_20260318");
    assert_eq!(b["tools"][0]["name"], "web_search");
    assert!(b["tools"][0]["max_uses"].as_u64().is_some());
}

#[test]
fn openai_uses_responses_api_with_web_search_tool() {
    let events = vec![
        oa(r#"{"type":"response.created","response":{"model":"gpt-5.4-nano"}}"#),
        oa(r#"{"type":"response.output_item.done","item":{"type":"web_search_call","status":"completed","action":{"type":"search","query":"tiempo Madrid","sources":[{"type":"url","url":"https://www.aemet.es/madrid"},{"type":"url","url":"https://b.example/x"}]}}}"#),
        oa(r#"{"type":"response.output_text.delta","delta":"Soleado y 20 °C. ([aemet"}"#),
        oa(r#"{"type":"response.output_text.delta","delta":".es](https://www.aemet.es/madrid?utm_source=openai))"}"#),
        oa(r#"{"type":"response.output_text.annotation.added","annotation":{"type":"url_citation","url":"https://www.aemet.es/madrid?utm_source=openai","title":"AEMET","start_index":17,"end_index":60}}"#),
        oa(r#"{"type":"response.completed","response":{"usage":{"input_tokens":30,"output_tokens":12}}}"#),
    ];
    let srv = MockServer::start(move |_, _| Reply::sse(&events));
    let cfg = ProviderConfig::openai("sk-test-FAKE-web").with_base_url(srv.url());
    let g = run(&quick(), cfg, req("gpt-5.4-nano"));
    assert_eq!(g.error, None);
    assert_eq!(g.text, "Soleado y 20 °C.<citation>w1</citation>");
    assert_eq!(g.queries, vec!["tiempo Madrid".to_string()]);
    assert_eq!(g.sources.len(), 2);
    let r = &srv.recorded()[0];
    assert_eq!(r.path, "/v1/responses");
    assert_eq!(r.header("Authorization").as_deref(), Some("Bearer sk-test-FAKE-web"));
    let b = r.json();
    assert_eq!(b["tools"][0]["type"], "web_search");
    assert_eq!(b["input"][1]["content"][0]["type"], "input_text");
    assert_eq!(b["stream"], true);
}

#[test]
fn google_uses_generate_content_with_google_search() {
    let body = r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"Hace sol en Madrid."}]},"finishReason":"STOP",
        "groundingMetadata":{"webSearchQueries":["tiempo Madrid"],"groundingChunks":[{"web":{"uri":"https://vertexaisearch.example/r1","title":"aemet.es"}}],
        "groundingSupports":[{"segment":{"startIndex":0,"endIndex":19,"text":"Hace sol en Madrid."},"groundingChunkIndices":[0]}]}}],
        "usageMetadata":{"promptTokenCount":9,"candidatesTokenCount":5},"modelVersion":"gemini-2.0-flash"}"#;
    let srv = MockServer::start(move |_, _| Reply::json(200, body));
    let cfg = ProviderConfig::google("FAKE-google-key").with_base_url(format!("{}/v1beta/openai/", srv.url()));
    let g = run(&quick(), cfg, req("gemini-2.0-flash"));
    assert_eq!(g.error, None);
    assert_eq!(g.text, "Hace sol en Madrid.<citation>w1</citation>");
    assert_eq!(g.queries, vec!["tiempo Madrid".to_string()]);
    assert_eq!(g.sources[0].title, "aemet.es");
    let r = &srv.recorded()[0];
    assert_eq!(r.path, "/v1beta/models/gemini-2.0-flash:generateContent");
    assert_eq!(r.header("x-goog-api-key").as_deref(), Some("FAKE-google-key"));
    assert!(r.header("Authorization").is_none());
    let b = r.json();
    assert!(b["tools"][0].get("google_search").is_some());
    assert_eq!(b["systemInstruction"]["parts"][0]["text"], "sys");
}

#[test]
fn compatible_server_gets_web_search_options_and_annotations() {
    let events = vec![
        oa(r#"{"choices":[{"delta":{"content":"Soleado ([aemet.es](https://www.aemet.es/m))."}}]}"#),
        oa(r#"{"choices":[{"delta":{"annotations":[{"type":"url_citation","url_citation":{"url":"https://otra.example/","title":"Otra"}}]},"finish_reason":"stop"}]}"#),
        oa("[DONE]"),
    ];
    let srv = MockServer::start(move |_, _| Reply::sse(&events));
    let cfg = ProviderConfig::custom(srv.url(), "");
    let g = run(&quick(), cfg, req("falso-1"));
    assert_eq!(g.error, None);
    assert_eq!(g.text, "Soleado<citation>w1</citation>.");
    assert_eq!(g.sources.iter().map(|s| s.url.as_str()).collect::<Vec<_>>(), vec!["https://www.aemet.es/m", "https://otra.example/"]);
    let r = &srv.recorded()[0];
    assert_eq!(r.path, "/v1/chat/completions");
    assert!(r.json()["web_search_options"].is_object());
}

#[test]
fn without_web_search_nothing_changes_and_unsupported_models_fail_early() {
    let events = vec![oa(r#"{"choices":[{"delta":{"content":"([x](https://x.example))"},"finish_reason":"stop"}]}"#), oa("[DONE]")];
    let srv = MockServer::start(move |_, _| Reply::sse(&events));
    let mut r = req("falso-1");
    r.web_search = false;
    let g = run(&quick(), ProviderConfig::custom(srv.url(), ""), r);
    assert_eq!(g.text, "([x](https://x.example))");
    assert!(srv.recorded()[0].json().get("web_search_options").is_none());
    // o3-mini no tiene la herramienta: error antes de llamar a nadie.
    let g = run(&quick(), ProviderConfig::openai("sk-test-FAKE").with_base_url("http://127.0.0.1:9"), req("o3-mini"));
    assert_eq!(g.error, Some(AiErrorKind::BadRequest));
}
