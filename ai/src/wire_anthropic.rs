//! Messages API de Anthropic (`anthropic-version: 2026-10-21`).
//!
//! Lo mismo que hacía el proxy del parche (`30-ai-proxy.js`): `system` aparte, mensajes del mismo rol
//! fusionados, nunca empieza por el asistente ni acaba en él (los modelos actuales rechazan el
//! «prefill»), imágenes base64 o URL, salida JSON por instrucción de sistema, y el respaldo en servidor
//! ante un rechazo (`fallbacks: "default"`) en los modelos que lo tienen. Además: resumen del
//! razonamiento (`thinking.display: "summarized"`) y esfuerzo (`output_config.effort`).

use serde_json::{json, Map, Value};

use crate::error::{self, AiError, AiErrorKind};
use crate::models::{self, Provider};
use crate::sse::SseEvent;
use crate::types::{ChatRequest, ContentPart, ImageData, ProviderConfig, ResponseFormat, Role, StopReason, Usage};
use crate::wire::WireEvent;

pub(crate) const API_VERSION: &str = "2026-10-21";
/// `max_tokens` si la petición no lo fija (el mismo valor que usaba el proxy; siempre va en stream).
pub(crate) const DEFAULT_MAX_TOKENS: u32 = 32_000;
pub(crate) const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Nota que añadía el proxy cuando Claude declina responder.
pub const REFUSAL_NOTE: &str = "\n\n_(Claude ha declinado responder a esta solicitud.)_";
const IMAGE_TYPES: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];

pub(crate) fn endpoint(cfg: &ProviderConfig) -> String {
    match cfg.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        None => "https://api.anthropic.com/v1/messages".to_string(),
        Some(b) if cfg.skip_append_suffix || b.trim_end_matches('/').ends_with("/v1/messages") => b.trim_end_matches('/').to_string(),
        Some(b) => {
            let b = b.trim_end_matches('/');
            if b.ends_with("/v1") {
                format!("{b}/messages")
            } else {
                format!("{b}/v1/messages")
            }
        }
    }
}

/// ¿Se pide el respaldo ante rechazos para esta petición?
pub(crate) fn uses_fallback(req: &ChatRequest, enabled: bool) -> bool {
    enabled && models::anthropic_refusal_fallback(&req.model)
}

pub(crate) fn headers(cfg: &ProviderConfig, fallback: bool) -> Vec<(&'static str, String)> {
    let mut h = vec![
        ("Content-Type", "application/json".to_string()),
        ("Accept", "text/event-stream".to_string()),
        ("anthropic-version", API_VERSION.to_string()),
    ];
    if !cfg.api_key.is_empty() {
        h.push(("x-api-key", cfg.api_key.expose().to_string()));
    }
    if fallback {
        h.push(("anthropic-beta", FALLBACK_BETA.to_string()));
    }
    h
}

fn image_block(img: &ImageData) -> Option<Value> {
    match img {
        ImageData::Base64 { media_type, data } => {
            let mt = media_type.to_ascii_lowercase();
            IMAGE_TYPES
                .contains(&mt.as_str())
                .then(|| json!({"type": "image", "source": {"type": "base64", "media_type": mt, "data": data}}))
        }
        ImageData::Url(u) => Some(json!({"type": "image", "source": {"type": "url", "url": u}})),
    }
}

pub(crate) fn build_body(req: &ChatRequest, fallback: bool) -> Value {
    let mut system: Vec<String> = Vec::new();
    let mut messages: Vec<(Role, Vec<Value>)> = Vec::new();
    for m in &req.messages {
        if m.role == Role::System {
            let t = m.text_content();
            if !t.is_empty() {
                system.push(t);
            }
            continue;
        }
        let mut blocks = Vec::new();
        for p in &m.content {
            match p {
                ContentPart::Text(t) if !t.is_empty() => blocks.push(json!({"type": "text", "text": t})),
                ContentPart::Text(_) => {}
                ContentPart::Image(img) => blocks.extend(image_block(img)),
            }
        }
        if blocks.is_empty() {
            continue;
        }
        match messages.last_mut() {
            Some((r, b)) if *r == m.role => b.extend(blocks),
            _ => messages.push((m.role, blocks)),
        }
    }
    if messages.first().is_none_or(|(r, _)| *r != Role::User) {
        messages.insert(0, (Role::User, vec![json!({"type": "text", "text": "Hola."})]));
    }
    if messages.last().is_some_and(|(r, _)| *r == Role::Assistant) {
        messages.push((Role::User, vec![json!({"type": "text", "text": "Continúa."})]));
    }

    let caps = models::reasoning_caps(Provider::Anthropic, &req.model);
    let mut output_config = Map::new();
    match &req.response_format {
        Some(ResponseFormat::JsonSchema { schema, strict: true, .. }) => {
            output_config.insert("format".into(), json!({"type": "json_schema", "schema": schema}));
        }
        Some(ResponseFormat::JsonSchema { schema, .. }) => {
            system.push(format!("Responde únicamente con un objeto JSON válido, sin texto adicional.\n{schema}"));
        }
        Some(ResponseFormat::JsonObject) => {
            system.push("Responde únicamente con un objeto JSON válido, sin texto adicional.".to_string());
        }
        None => {}
    }
    if let Some(e) = req.effort.and_then(|e| caps.clamp(e)) {
        output_config.insert("effort".into(), Value::String(e.as_str().into()));
    }

    let max_out = models::find(&req.model).and_then(|m| m.max_output_tokens);
    let mut max_tokens = req.max_output_tokens.unwrap_or(DEFAULT_MAX_TOKENS);
    if let Some(cap) = max_out {
        max_tokens = max_tokens.min(cap);
    }

    let mut body = Map::new();
    body.insert("model".into(), Value::String(req.model.clone()));
    body.insert("max_tokens".into(), json!(max_tokens.max(1)));
    body.insert("stream".into(), Value::Bool(true));
    if !system.is_empty() {
        body.insert("system".into(), Value::String(system.join("\n\n")));
    }
    body.insert(
        "messages".into(),
        Value::Array(
            messages.into_iter().map(|(r, b)| json!({"role": if r == Role::Assistant { "assistant" } else { "user" }, "content": b})).collect(),
        ),
    );
    if req.show_reasoning && caps.adaptive_thinking {
        body.insert("thinking".into(), json!({"type": "adaptive", "display": "summarized"}));
    }
    if !output_config.is_empty() {
        body.insert("output_config".into(), Value::Object(output_config));
    }
    if fallback {
        body.insert("fallbacks".into(), Value::String("default".into()));
    }
    if req.web_search {
        // Herramienta de servidor: Anthropic busca y cita; no hay bucle de herramientas en el cliente.
        body.insert("tools".into(), json!([{"type": crate::web::anthropic_tool_type(&req.model), "name": "web_search", "max_uses": 5}]));
    }
    // Sin `temperature`: la versión 2026-10-21 de la API rechaza los parámetros de muestreo.
    Value::Object(body)
}

pub(crate) struct AnthropicStream {
    key: String,
    refused: bool,
    /// Bloques abiertos (por `index`) que importan a la búsqueda web.
    blocks: std::collections::HashMap<u64, Block>,
    web: crate::web::WebCiter,
}

/// Bloque abierto: la consulta de `web_search` llega a trozos; las citas de un texto, antes de cerrarlo.
enum Block {
    Search(String),
    Text(Vec<(String, String)>),
}

impl AnthropicStream {
    pub fn new(cfg: &ProviderConfig) -> Self {
        Self { key: cfg.api_key.expose().to_string(), refused: false, blocks: Default::default(), web: Default::default() }
    }

    pub fn on_event(&mut self, ev: &SseEvent) -> Vec<WireEvent> {
        let mut out = Vec::new();
        let Ok(v) = serde_json::from_str::<Value>(&ev.data) else {
            if ev.event.as_deref() == Some("ping") {
                return out;
            }
            out.push(WireEvent::Error(AiError::new(AiErrorKind::Protocol, "evento no es JSON").with_provider(Provider::Anthropic)));
            return out;
        };
        let ty = v.get("type").and_then(Value::as_str).or(ev.event.as_deref()).unwrap_or("");
        let n = |u: &Value, k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
        let index = v.get("index").and_then(Value::as_u64).unwrap_or(0);
        match ty {
            "message_start" => {
                if let Some(msg) = v.get("message") {
                    if let Some(m) = msg.get("model").and_then(Value::as_str) {
                        out.push(WireEvent::Model(m.to_string()));
                    }
                    if let Some(u) = msg.get("usage") {
                        out.push(WireEvent::Usage(Usage {
                            input_tokens: n(u, "input_tokens") + n(u, "cache_read_input_tokens") + n(u, "cache_creation_input_tokens"),
                            output_tokens: n(u, "output_tokens"),
                            cached_input_tokens: n(u, "cache_read_input_tokens"),
                            reasoning_tokens: 0,
                            reported: true,
                        }));
                    }
                }
            }
            "content_block_start" => {
                let block = v.get("content_block");
                match block.and_then(|b| b.get("type")).and_then(Value::as_str) {
                    Some("thinking") | Some("redacted_thinking") => out.push(WireEvent::Thinking),
                    Some("server_tool_use") if block.and_then(|b| b.get("name")).and_then(Value::as_str) == Some("web_search") => {
                        let q = block.and_then(|b| b.get("input")).and_then(|i| i.get("query")).and_then(Value::as_str).unwrap_or("");
                        self.blocks.insert(index, Block::Search(if q.is_empty() { String::new() } else { json!({"query": q}).to_string() }));
                    }
                    Some("web_search_tool_result") => {
                        // Lista de resultados (o un objeto de error: no hay nada que enseñar).
                        if let Some(list) = block.and_then(|b| b.get("content")).and_then(Value::as_array) {
                            for r in list {
                                let url = r.get("url").and_then(Value::as_str).unwrap_or("");
                                if !url.is_empty() {
                                    let (_, ev) = self.web.register(url, r.get("title").and_then(Value::as_str).unwrap_or(""));
                                    out.extend(ev);
                                }
                            }
                        }
                    }
                    Some("text") => {
                        self.blocks.insert(index, Block::Text(Vec::new()));
                        if let Some(t) = block.and_then(|b| b.get("text")).and_then(Value::as_str).filter(|t| !t.is_empty()) {
                            out.push(WireEvent::Text(t.to_string()));
                        }
                    }
                    _ => {} // fallback, tool_use…: nada que enseñar
                }
            }
            "content_block_delta" => {
                let d = v.get("delta");
                match d.and_then(|d| d.get("type")).and_then(Value::as_str) {
                    Some("text_delta") => {
                        if let Some(t) = d.and_then(|d| d.get("text")).and_then(Value::as_str).filter(|t| !t.is_empty()) {
                            out.push(WireEvent::Text(t.to_string()));
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(t) = d.and_then(|d| d.get("thinking")).and_then(Value::as_str).filter(|t| !t.is_empty()) {
                            out.push(WireEvent::Reasoning(t.to_string()));
                        }
                    }
                    Some("input_json_delta") => {
                        if let (Some(Block::Search(j)), Some(p)) = (self.blocks.get_mut(&index), d.and_then(|d| d.get("partial_json")).and_then(Value::as_str)) {
                            j.push_str(p);
                        }
                    }
                    Some("citations_delta") => {
                        let c = d.and_then(|d| d.get("citation"));
                        let url = c.and_then(|c| c.get("url")).and_then(Value::as_str).unwrap_or("");
                        if let (Some(Block::Text(cites)), false) = (self.blocks.get_mut(&index), url.is_empty()) {
                            let title = c.and_then(|c| c.get("title")).and_then(Value::as_str).unwrap_or("");
                            if !cites.iter().any(|(u, _)| u == url) {
                                cites.push((url.to_string(), title.to_string()));
                            }
                        }
                    }
                    _ => {} // signature_delta
                }
            }
            "content_block_stop" => match self.blocks.remove(&index) {
                Some(Block::Search(j)) => {
                    let q = serde_json::from_str::<Value>(&j).ok().and_then(|v| v.get("query").and_then(Value::as_str).map(str::to_string));
                    if let Some(q) = q.filter(|q| !q.trim().is_empty()) {
                        out.push(WireEvent::WebSearch(q));
                    }
                }
                Some(Block::Text(cites)) if !cites.is_empty() => {
                    // Las citas de un bloque van tras su texto, como las de Surf.
                    let mut marks = String::new();
                    for (u, t) in cites {
                        marks.push_str(&self.web.cite(&u, &t, &mut out));
                    }
                    out.push(WireEvent::Text(marks));
                }
                _ => {}
            },
            "message_delta" => {
                if let Some(r) = v.get("delta").and_then(|d| d.get("stop_reason")).and_then(Value::as_str) {
                    let reason = match r {
                        "end_turn" | "stop_sequence" | "pause_turn" => StopReason::EndTurn,
                        "max_tokens" | "model_context_window_exceeded" => StopReason::MaxTokens,
                        "refusal" => StopReason::Refusal,
                        "tool_use" => StopReason::ToolUse,
                        _ => StopReason::Unknown,
                    };
                    if reason == StopReason::Refusal && !self.refused {
                        self.refused = true;
                        out.push(WireEvent::Text(REFUSAL_NOTE.to_string()));
                    }
                    out.push(WireEvent::Stop(reason));
                }
                if let Some(u) = v.get("usage") {
                    // El recuento final de salida (acumulado).
                    out.push(WireEvent::Usage(Usage { output_tokens: n(u, "output_tokens"), reported: true, ..Usage::default() }));
                }
            }
            "message_stop" => out.push(WireEvent::Done),
            "error" => out.push(WireEvent::Error(error::from_stream_error(Provider::Anthropic, &v, &self.key))),
            _ => {} // ping y eventos nuevos
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Effort, Message};

    #[test]
    fn body_shape() {
        let mut req = ChatRequest::new(
            "claude-opus-5-5",
            vec![
                Message::system("sys"),
                Message::assistant("previo"),
                Message::context("{\"id\":\"1\"}"),
                Message::user("pregunta"),
                Message::image(ImageData::from_bytes("image/bmp", b"x")),
                Message::image(ImageData::from_bytes("image/png", b"x")),
            ],
        );
        req.effort = Some(Effort::Minimal);
        req.show_reasoning = true;
        req.temperature = Some(0.3);
        req.response_format = Some(ResponseFormat::JsonObject);
        let b = build_body(&req, uses_fallback(&req, true));
        assert_eq!(b["messages"][0]["role"], "user");
        assert_eq!(b["messages"][0]["content"][0]["text"], "Hola.");
        assert_eq!(b["messages"][1]["role"], "assistant");
        // context + pregunta + png fusionados; el BMP se descarta.
        let last = &b["messages"][2]["content"];
        assert_eq!(last.as_array().map(Vec::len), Some(3));
        assert_eq!(last[2]["source"]["media_type"], "image/png");
        assert_eq!(b["output_config"]["effort"], "low");
        assert_eq!(b["thinking"]["display"], "summarized");
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["max_tokens"], 32_000);
        assert!(b.get("temperature").is_none());
        assert!(b["system"].as_str().is_some_and(|s| s.starts_with("sys\n\nResponde únicamente")));
        // Haiku 5.5: sin respaldo.
        req.model = "claude-haiku-5-5".into();
        assert!(!uses_fallback(&req, true));
    }

    #[test]
    fn endpoints() {
        let mut c = ProviderConfig::anthropic("k");
        assert_eq!(endpoint(&c), "https://api.anthropic.com/v1/messages");
        c.base_url = Some("http://127.0.0.1:5/".into());
        assert_eq!(endpoint(&c), "http://127.0.0.1:5/v1/messages");
        c.base_url = Some("http://127.0.0.1:5/v1".into());
        assert_eq!(endpoint(&c), "http://127.0.0.1:5/v1/messages");
    }
}
