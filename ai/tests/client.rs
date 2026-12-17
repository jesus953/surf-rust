//! Cliente contra un servidor falso local. Ninguna llamada sale de 127.0.0.1; claves falsas.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{an, oa, MockServer, Reply};
use surf_ai::citations::AnswerStream;
use surf_ai::context::{pack, ContextDoc, PackOptions};
use surf_ai::prompts::{chat_messages, ChatKind};
use surf_ai::time::UtcTime;
use surf_ai::types::{ImageData, Message};
use surf_ai::{AiErrorKind, ChatClient, ChatRequest, ClientOptions, Effort, ProviderConfig, StopReason, StreamEvent};

const OPENAI_KEY: &str = "sk-test-FAKE-openai-0123456789abcdef";
const ANTHROPIC_KEY: &str = "sk-ant-test-FAKE-0123456789abcdef";

fn quick() -> ChatClient {
    ChatClient::new(ClientOptions { connect_timeout: Duration::from_secs(2), idle_timeout: Duration::from_secs(5), max_retries: 0, ..ClientOptions::default() })
}

fn collect(mut h: surf_ai::client::StreamHandle) -> Vec<StreamEvent> {
    let mut out = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(ev) = h.recv_timeout(Duration::from_millis(100)) {
            let last = matches!(ev, StreamEvent::Done(_) | StreamEvent::Error(_));
            out.push(ev);
            if last {
                return out;
            }
        }
    }
    panic!("sin evento final: {out:?}");
}

fn text_of(events: &[StreamEvent]) -> String {
    events.iter().filter_map(|e| if let StreamEvent::Delta(t) = e { Some(t.as_str()) } else { None }).collect()
}

#[test]
fn openai_stream_text_usage_and_request_shape() {
    let server = MockServer::start(|_, _| {
        Reply::sse(&[
            oa(r#"{"id":"c1","object":"chat.completion.chunk","model":"gpt-5.4-nano-2026","choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}]}"#),
            oa(r#"{"choices":[{"index":0,"delta":{"content":"<answer>Hola"},"finish_reason":null}]}"#),
            oa(r#"{"choices":[{"index":0,"delta":{"content":", ¿qué tal?</answer>"},"finish_reason":null}]}"#),
            oa(r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#),
            oa(r#"{"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":30,"prompt_tokens_details":{"cached_tokens":64},"completion_tokens_details":{"reasoning_tokens":12}}}"#),
            "data: [DONE]\n\n".to_string(),
        ])
    });
    let cfg = ProviderConfig::openai(OPENAI_KEY).with_base_url(server.url());
    let mut req = ChatRequest::new("gpt-5.4-nano", vec![Message::system("sys"), Message::user("hola")]);
    req.max_output_tokens = Some(500);
    req.effort = Some(Effort::Low);
    req.temperature = Some(0.5);
    let notified = Arc::new(AtomicUsize::new(0));
    let n2 = notified.clone();
    let events = collect(quick().stream_with_notify(cfg, req, move || {
        n2.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(events.first(), Some(&StreamEvent::Started));
    assert_eq!(text_of(&events), "<answer>Hola, ¿qué tal?</answer>");
    let Some(StreamEvent::Done(done)) = events.last() else { panic!("{events:?}") };
    assert_eq!(done.stop_reason, StopReason::EndTurn);
    assert_eq!(done.model, "gpt-5.4-nano-2026");
    assert_eq!((done.usage.input_tokens, done.usage.output_tokens, done.usage.cached_input_tokens, done.usage.reasoning_tokens), (120, 30, 64, 12));
    assert!(notified.load(Ordering::SeqCst) >= events.len());

    let rec = &server.recorded()[0];
    assert_eq!((rec.method.as_str(), rec.path.as_str()), ("POST", "/v1/chat/completions"));
    assert_eq!(rec.header("authorization").as_deref(), Some(format!("Bearer {OPENAI_KEY}").as_str()));
    let b = rec.json();
    assert_eq!(b["model"], "gpt-5.4-nano");
    assert_eq!(b["stream"], true);
    assert_eq!(b["max_completion_tokens"], 500);
    assert_eq!(b["reasoning_effort"], "low");
    assert!(b.get("temperature").is_none(), "los modelos que razonan rechazan temperature");
    assert_eq!(b["messages"][0]["role"], "system");
}

#[test]
fn anthropic_stream_with_reasoning_and_refusal_fallback_header() {
    let server = MockServer::start(|_, _| {
        Reply::sse(&[
            an("message_start", r#"{"type":"message_start","message":{"id":"msg_1","model":"claude-opus-5-5","usage":{"input_tokens":50,"cache_read_input_tokens":10,"output_tokens":1}}}"#),
            an("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#),
            an("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Pienso en "}}"#),
            an("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"la respuesta."}}"#),
            an("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"abc"}}"#),
            an("content_block_stop", r#"{"type":"content_block_stop","index":0}"#),
            an("ping", r#"{"type":"ping"}"#),
            an("content_block_start", r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#),
            an("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Respuesta "}}"#),
            an("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"final"}}"#),
            an("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":42}}"#),
            an("message_stop", r#"{"type":"message_stop"}"#),
        ])
    });
    let cfg = ProviderConfig::anthropic(ANTHROPIC_KEY).with_base_url(server.url());
    let mut req = ChatRequest::new(
        "claude-opus-5-5",
        vec![Message::system("sys"), Message::user("¿Qué ves?"), Message::image(ImageData::from_bytes("image/png", b"\x89PNG\r\n"))],
    );
    req.show_reasoning = true;
    req.effort = Some(Effort::High);
    let events = collect(quick().stream(cfg, req));
    assert!(events.contains(&StreamEvent::Thinking));
    assert_eq!(text_of(&events), "Respuesta final");
    let Some(StreamEvent::Done(done)) = events.last() else { panic!("{events:?}") };
    assert_eq!(done.reasoning, "Pienso en la respuesta.");
    assert_eq!((done.usage.input_tokens, done.usage.cached_input_tokens, done.usage.output_tokens), (60, 10, 42));
    assert_eq!(done.stop_reason, StopReason::EndTurn);

    let rec = &server.recorded()[0];
    assert_eq!(rec.path, "/v1/messages");
    assert_eq!(rec.header("x-api-key").as_deref(), Some(ANTHROPIC_KEY));
    assert_eq!(rec.header("anthropic-version").as_deref(), Some("2026-10-21"));
    assert_eq!(rec.header("anthropic-beta").as_deref(), Some("server-side-fallback-2026-07-01"));
    assert!(rec.header("authorization").is_none());
    let b = rec.json();
    assert_eq!(b["system"], "sys");
    assert_eq!(b["fallbacks"], "default");
    assert_eq!(b["output_config"]["effort"], "high");
    assert_eq!(b["thinking"]["type"], "adaptive");
    assert_eq!(b["messages"][0]["content"][1]["type"], "image");
    assert_eq!(b["messages"][0]["content"][1]["source"]["media_type"], "image/png");
}

#[test]
fn anthropic_refusal_appends_patch_note() {
    let server = MockServer::start(|_, _| {
        Reply::sse(&[
            an("message_start", r#"{"type":"message_start","message":{"model":"claude-sonnet-5-5","usage":{"input_tokens":5}}}"#),
            an("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"refusal"},"usage":{"output_tokens":0}}"#),
            an("message_stop", r#"{"type":"message_stop"}"#),
        ])
    });
    let cfg = ProviderConfig::anthropic(ANTHROPIC_KEY).with_base_url(server.url());
    let done = quick().complete(&cfg, &ChatRequest::new("claude-sonnet-5-5", vec![Message::user("x")])).expect("completa");
    assert_eq!(done.stop_reason, StopReason::Refusal);
    assert!(done.text.contains("Claude ha declinado responder"));
}

#[test]
fn custom_server_reasoning_think_tags_and_no_auth() {
    let server = MockServer::start(|_, _| {
        Reply::sse(&[
            oa(r#"{"choices":[{"delta":{"reasoning_content":"razono"}}]}"#),
            oa(r#"{"choices":[{"delta":{"content":"<think>más</think>\n\nTexto"}}]}"#),
            oa(r#"{"choices":[{"delta":{},"finish_reason":"length"}]}"#),
        ])
    });
    let cfg = ProviderConfig::custom(format!("{}/v1", server.url()), "");
    let mut req = ChatRequest::new("llama3", vec![Message::user("hola")]);
    req.max_output_tokens = Some(64);
    req.temperature = Some(0.7);
    let events = collect(quick().stream(cfg, req));
    let Some(StreamEvent::Done(done)) = events.last() else { panic!("{events:?}") };
    assert_eq!(done.text, "Texto");
    assert_eq!(done.reasoning, "razonomás");
    assert_eq!(done.stop_reason, StopReason::MaxTokens);
    assert!(!done.usage.reported);
    let rec = &server.recorded()[0];
    assert_eq!(rec.path, "/v1/chat/completions");
    assert!(rec.header("authorization").is_none());
    let b = rec.json();
    assert_eq!((b["max_tokens"].as_u64(), b["temperature"].as_f64().map(|t| (t * 10.0).round())), (Some(64), Some(7.0)));
    assert!(b.get("stream_options").is_none());
}

#[test]
fn server_that_ignores_stream_returns_json() {
    let server = MockServer::start(|_, _| {
        Reply::json(200, r#"{"model":"local","choices":[{"message":{"role":"assistant","content":"Entero"},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":1}}"#)
    });
    let cfg = ProviderConfig::custom(server.url(), "sk-test-FAKE-local-000000");
    let done = quick().complete(&cfg, &ChatRequest::new("local", vec![Message::user("x")])).expect("completa");
    assert_eq!((done.text.as_str(), done.usage.output_tokens), ("Entero", 1));
    assert!(server.recorded()[0].header("authorization").is_some());
}

#[test]
fn http_errors_map_to_user_kinds_without_leaking_keys() {
    let cases: Vec<(u16, String, AiErrorKind)> = vec![
        (401, format!(r#"{{"error":{{"message":"Incorrect API key provided: {OPENAI_KEY}","type":"invalid_request_error","code":"invalid_api_key"}}}}"#), AiErrorKind::BadKey),
        (429, r#"{"error":{"message":"You exceeded your current quota","type":"insufficient_quota","code":"insufficient_quota"}}"#.into(), AiErrorKind::QuotaExceeded),
        (429, r#"{"error":{"message":"Rate limit reached","type":"requests","code":"rate_limit_exceeded"}}"#.into(), AiErrorKind::RateLimited),
        (400, r#"{"error":{"message":"This model's maximum context length is 128000 tokens.","code":"context_length_exceeded"}}"#.into(), AiErrorKind::ContextTooLong),
        (404, r#"{"error":{"message":"The model `gpt-9` does not exist","code":"model_not_found"}}"#.into(), AiErrorKind::ModelNotFound),
        (500, "Internal error".into(), AiErrorKind::Server),
    ];
    for (status, body, kind) in cases {
        let b = body.clone();
        let server = MockServer::start(move |_, _| Reply::json(status, &b).header("retry-after", "3"));
        let cfg = ProviderConfig::openai(OPENAI_KEY).with_base_url(server.url());
        let err = quick().complete(&cfg, &ChatRequest::new("gpt-9", vec![Message::user("x")])).expect_err("error");
        assert_eq!(err.kind, kind, "{status} {body}");
        assert_eq!(err.status, Some(status));
        let shown = format!("{err} {err:?} {}", err.user_message());
        assert!(!shown.contains("FAKE"), "la clave aparece: {shown}");
        if kind == AiErrorKind::RateLimited {
            assert_eq!(err.retry_after, Some(Duration::from_secs(3)));
            assert!(err.user_message().contains("3 s"));
        }
    }
}

#[test]
fn retries_rate_limit_then_succeeds() {
    let server = MockServer::start(|_, n| {
        if n == 0 {
            Reply::json(529, r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#).header("retry-after", "0")
        } else {
            Reply::sse(&[
                an("message_start", r#"{"type":"message_start","message":{"model":"claude-haiku-5-5","usage":{"input_tokens":1}}}"#),
                an("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"ok"}}"#),
                an("message_stop", r#"{"type":"message_stop"}"#),
            ])
        }
    });
    let client = ChatClient::new(ClientOptions { max_retries: 2, ..ClientOptions::default() });
    let cfg = ProviderConfig::anthropic(ANTHROPIC_KEY).with_base_url(server.url());
    let done = client.complete(&cfg, &ChatRequest::new("claude-haiku-5-5", vec![Message::user("x")])).expect("reintento");
    assert_eq!(done.text, "ok");
    assert_eq!(server.recorded().len(), 2);
    // Haiku no lleva el respaldo ante rechazos.
    assert!(server.recorded()[1].header("anthropic-beta").is_none());
}

#[test]
fn error_inside_the_stream() {
    let server = MockServer::start(|_, _| {
        Reply::sse(&[
            an("message_start", r#"{"type":"message_start","message":{"model":"claude-opus-5-5","usage":{"input_tokens":1}}}"#),
            an("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"medio"}}"#),
            an("error", r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#),
        ])
    });
    let cfg = ProviderConfig::anthropic(ANTHROPIC_KEY).with_base_url(server.url());
    let events = collect(quick().stream(cfg, ChatRequest::new("claude-opus-5-5", vec![Message::user("x")])));
    assert_eq!(text_of(&events), "medio");
    let Some(StreamEvent::Error(e)) = events.last() else { panic!("{events:?}") };
    assert_eq!(e.kind, AiErrorKind::Overloaded);
}

#[test]
fn cut_connection_is_a_network_error() {
    let server = MockServer::start(|_, _| {
        let mut r = Reply::sse(&[oa(r#"{"choices":[{"delta":{"content":"a medias"}}]}"#)]);
        r.abort = true;
        r
    });
    let cfg = ProviderConfig::openai(OPENAI_KEY).with_base_url(server.url());
    let events = collect(quick().stream(cfg, ChatRequest::new("gpt-4.1", vec![Message::user("x")])));
    let Some(StreamEvent::Error(e)) = events.last() else { panic!("{events:?}") };
    assert_eq!(e.kind, AiErrorKind::Network, "{e:?}");
}

#[test]
fn cancel_closes_the_connection() {
    let server = MockServer::start(|_, _| {
        let mut r = Reply::sse(&[oa(r#"{"choices":[{"delta":{"content":"primero"}}]}"#)]);
        r.hang = true;
        r
    });
    let cfg = ProviderConfig::openai(OPENAI_KEY).with_base_url(server.url());
    let mut h = quick().stream(cfg, ChatRequest::new("gpt-4.1", vec![Message::user("x")]));
    // Espera al primer trozo.
    let start = Instant::now();
    loop {
        match h.recv_timeout(Duration::from_millis(100)) {
            Some(StreamEvent::Delta(t)) => {
                assert_eq!(t, "primero");
                break;
            }
            Some(_) => {}
            None => assert!(start.elapsed() < Duration::from_secs(5), "no llegó el primer trozo"),
        }
    }
    let t0 = Instant::now();
    h.cancel();
    let last = loop {
        match h.recv_timeout(Duration::from_secs(3)) {
            Some(ev @ (StreamEvent::Error(_) | StreamEvent::Done(_))) => break ev,
            Some(_) => {}
            None => panic!("la cancelación no terminó el stream"),
        }
    };
    assert!(matches!(&last, StreamEvent::Error(e) if e.kind == AiErrorKind::Cancelled), "{last:?}");
    assert!(t0.elapsed() < Duration::from_secs(1), "tardó {:?}", t0.elapsed());
    // El servidor ve el socket cerrado.
    let deadline = Instant::now() + Duration::from_secs(3);
    while server.disconnected.lock().expect("lock").is_none() {
        assert!(Instant::now() < deadline, "el servidor no vio el cierre");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn dropping_the_handle_cancels() {
    let server = MockServer::start(|_, _| {
        let mut r = Reply::sse(&[oa(r#"{"choices":[{"delta":{"content":"x"}}]}"#)]);
        r.hang = true;
        r
    });
    let cfg = ProviderConfig::openai(OPENAI_KEY).with_base_url(server.url());
    let mut h = quick().stream(cfg, ChatRequest::new("gpt-4.1", vec![Message::user("x")]));
    while !matches!(h.recv_timeout(Duration::from_secs(5)), Some(StreamEvent::Delta(_))) {}
    drop(h);
    let deadline = Instant::now() + Duration::from_secs(3);
    while server.disconnected.lock().expect("lock").is_none() {
        assert!(Instant::now() < deadline, "soltar el handle no cerró la conexión");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn unreachable_server_and_missing_key() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        l.local_addr().expect("addr").port()
    };
    let cfg = ProviderConfig::custom(format!("http://127.0.0.1:{port}"), "");
    let e = quick().complete(&cfg, &ChatRequest::new("m", vec![Message::user("x")])).expect_err("sin servidor");
    assert_eq!(e.kind, AiErrorKind::Network);
    assert!(e.user_message().contains("No se ha podido conectar"));
    let e = quick().complete(&ProviderConfig::openai(""), &ChatRequest::new("gpt-4.1", vec![Message::user("x")])).expect_err("sin clave");
    assert_eq!(e.kind, AiErrorKind::MissingKey);
    assert_eq!(e.user_message(), "Falta la clave de API de OpenAI. Añádela en Ajustes → IA.");
}

/// De punta a punta: documentos → contexto de Surf → chat → respuesta con citas → JSON para guardar.
#[test]
fn context_chat_end_to_end_with_citations() {
    let server = MockServer::start(|_, _| {
        Reply::sse(&[
            oa(r#"{"choices":[{"delta":{"content":"<answer>La paella lleva arroz <cita"}}]}"#),
            oa(r#"{"choices":[{"delta":{"content":"tion>2</citation> y se cocina en paellera <citation>1</citation>.</answer>"}}]}"#),
            oa(r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#),
            "data: [DONE]\n\n".to_string(),
        ])
    });
    let docs = vec![
        ContextDoc { resource_id: "res-a".into(), kind: "Article".into(), title: Some("Paellera".into()), source_url: Some("https://a.example".into()), content: "Se cocina en paellera.".into(), ..ContextDoc::default() },
        ContextDoc { resource_id: "res-b".into(), uid: Some("chunk-9".into()), kind: "Link".into(), source_url: Some("https://b.example".into()), content: "Ingredientes: arroz.".into(), ..ContextDoc::default() },
    ];
    let packed = pack(&docs, &PackOptions { query: "¿Qué lleva la paella?".into(), ..PackOptions::default() });
    let msgs = chat_messages(ChatKind::Context, &[], Some(&packed), "¿Qué lleva la paella?", &[], UtcTime::from_unix(1_797_330_030, 0));
    assert!(msgs[0].text_content().ends_with("The current date and time in UTC is: 2026-12-15 10:20:30 UTC"));
    assert_eq!(msgs.len(), 4);

    let cfg = ProviderConfig::openai(OPENAI_KEY).with_base_url(server.url());
    let mut h = quick().stream(cfg, ChatRequest::new("gpt-4.1", msgs));
    let mut answer = AnswerStream::new(packed.sources.clone());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(Instant::now() < deadline);
        for ev in h.drain() {
            match ev {
                StreamEvent::Delta(t) => {
                    answer.push(&t);
                    let shown = answer.display_text();
                    assert!(!shown.contains("<cita") || shown.contains("</citation>"), "{shown}");
                }
                StreamEvent::Done(_) => {
                    answer.finish();
                    assert_eq!(answer.cited_ids(), vec!["2".to_string(), "1".to_string()]);
                    let j = answer.store_sources_json();
                    assert_eq!(j[1]["uid"], "chunk-9");
                    assert_eq!(j[0]["metadata"]["url"], "https://a.example");
                    assert!(answer.raw().starts_with("<answer>"));
                    // El modelo recibió los documentos en el formato de Surf.
                    let body = server.recorded()[0].json();
                    let ctx = body["messages"][1]["content"].as_str().expect("texto").to_string();
                    assert!(ctx.starts_with(r#"{"id":"1","content":"Se cocina en paellera.","type":"Article""#), "{ctx}");
                    return;
                }
                StreamEvent::Error(e) => panic!("{e:?}"),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn https_against_a_non_tls_server_fails_cleanly() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = l.local_addr().expect("addr").port();
    std::thread::spawn(move || {
        if let Ok((mut s, _)) = l.accept() {
            use std::io::Write;
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\nno soy TLS");
        }
    });
    let cfg = ProviderConfig::openai(OPENAI_KEY).with_base_url(format!("https://127.0.0.1:{port}"));
    let e = quick().complete(&cfg, &ChatRequest::new("gpt-4.1", vec![Message::user("x")])).expect_err("TLS");
    assert_eq!(e.kind, AiErrorKind::Network, "{e:?}");
    assert!(!format!("{e:?}").contains("FAKE"));
}
