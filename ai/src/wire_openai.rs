//! Chat Completions de OpenAI (y Google en modo compatible, y servidores locales compatibles).

use serde_json::{json, Map, Value};

use crate::error::{self, AiError, AiErrorKind};
use crate::models::{self, Provider};
use crate::sse::SseEvent;
use crate::types::{ChatRequest, ContentPart, ProviderConfig, ResponseFormat, Role, StopReason, Usage};
use crate::wire::{ThinkSplitter, WireEvent};

/// URL del endpoint. Con `skip_append_suffix` se usa tal cual (como `skip_append_open_ai_suffix` de
/// Surf); si no: termina en `/chat/completions` → tal cual; termina en `/vN` → `+ /chat/completions`;
/// si no → `+ /v1/chat/completions` (la regla de `80-browse-for-me.js`, que acepta las tres formas).
pub(crate) fn endpoint(cfg: &ProviderConfig) -> Result<String, AiError> {
    let Some(base) = cfg.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()) else {
        return cfg
            .provider
            .default_endpoint()
            .map(str::to_string)
            .ok_or_else(|| AiError::new(AiErrorKind::Config, "falta la URL del servidor del modelo").with_provider(cfg.provider));
    };
    if cfg.skip_append_suffix {
        return Ok(base.to_string());
    }
    let base = base.trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        return Ok(base.to_string());
    }
    let last = base.rsplit('/').next().unwrap_or("");
    let versioned = last.len() >= 2 && last.starts_with('v') && last[1..].chars().all(|c| c.is_ascii_digit())
        || last.starts_with("v1beta");
    Ok(if versioned { format!("{base}/chat/completions") } else { format!("{base}/v1/chat/completions") })
}

fn role(r: Role) -> &'static str {
    r.as_str()
}

pub(crate) fn build_body(cfg: &ProviderConfig, req: &ChatRequest) -> Value {
    let mut messages = Vec::with_capacity(req.messages.len());
    for m in &req.messages {
        let only_text = m.content.iter().all(|p| matches!(p, ContentPart::Text(_)));
        let content = if only_text {
            Value::String(m.text_content())
        } else {
            Value::Array(
                m.content
                    .iter()
                    .map(|p| match p {
                        ContentPart::Text(t) => json!({"type": "text", "text": t}),
                        ContentPart::Image(img) => json!({"type": "image_url", "image_url": {"url": img.to_url()}}),
                    })
                    .collect(),
            )
        };
        messages.push(json!({"role": role(m.role), "content": content}));
    }
    let mut body = Map::new();
    body.insert("model".into(), Value::String(req.model.clone()));
    body.insert("messages".into(), Value::Array(messages));
    body.insert("stream".into(), Value::Bool(true));
    if cfg.include_usage {
        body.insert("stream_options".into(), json!({"include_usage": true}));
    }
    let caps = models::reasoning_caps(cfg.provider, &req.model);
    if let Some(n) = req.max_output_tokens {
        // OpenAI: `max_tokens` está obsoleto y los modelos que razonan lo rechazan.
        let field = if cfg.provider == Provider::OpenAi { "max_completion_tokens" } else { "max_tokens" };
        body.insert(field.into(), json!(n));
    }
    if let Some(t) = req.temperature {
        if caps.sampling {
            body.insert("temperature".into(), json!(t));
        }
    }
    if let Some(e) = req.effort.and_then(|e| caps.clamp(e)) {
        body.insert("reasoning_effort".into(), Value::String(e.as_str().into()));
    }
    match &req.response_format {
        Some(ResponseFormat::JsonObject) => {
            body.insert("response_format".into(), json!({"type": "json_object"}));
        }
        Some(ResponseFormat::JsonSchema { name, schema, strict }) => {
            body.insert(
                "response_format".into(),
                json!({"type": "json_schema", "json_schema": {"name": name, "schema": schema, "strict": strict}}),
            );
        }
        None => {}
    }
    if req.web_search {
        // Parámetro de búsqueda de Chat Completions (modelos de búsqueda de OpenAI, OpenRouter…). Un servidor
        // que no lo conozca lo ignora o responde 400.
        body.insert("web_search_options".into(), json!({}));
    }
    Value::Object(body)
}

pub(crate) fn headers(cfg: &ProviderConfig) -> Vec<(&'static str, String)> {
    let mut h = vec![("Content-Type", "application/json".to_string()), ("Accept", "text/event-stream".to_string())];
    if !cfg.api_key.is_empty() {
        h.push(("Authorization", format!("Bearer {}", cfg.api_key.expose())));
    }
    h
}

/// Estado del stream.
pub(crate) struct OpenAiStream {
    provider: Provider,
    key: String,
    think: ThinkSplitter,
    reasoning_started: bool,
    /// Con búsqueda web: enlaces de cita → `<citation>wN</citation>` y anotaciones → fuentes.
    web: Option<crate::web::WebCiter>,
}

impl OpenAiStream {
    pub fn new(cfg: &ProviderConfig, web_search: bool) -> Self {
        Self {
            provider: cfg.provider,
            key: cfg.api_key.expose().to_string(),
            think: ThinkSplitter::default(),
            reasoning_started: false,
            web: web_search.then(crate::web::WebCiter::default),
        }
    }

    /// Pasa los eventos por el conversor de citas si hay búsqueda web.
    fn cite(&mut self, events: Vec<WireEvent>) -> Vec<WireEvent> {
        match &mut self.web {
            Some(w) => {
                let mut out = Vec::new();
                w.filter(events, &mut out);
                out
            }
            None => events,
        }
    }

    pub fn on_event(&mut self, ev: &SseEvent) -> Vec<WireEvent> {
        let mut out = Vec::new();
        let data = ev.data.trim();
        if data.is_empty() {
            return out;
        }
        if data == "[DONE]" {
            self.think.finish(&mut out);
            out.push(WireEvent::Done);
            return self.cite(out);
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            out.push(WireEvent::Error(AiError::new(AiErrorKind::Protocol, "evento no es JSON").with_provider(self.provider)));
            return out;
        };
        self.on_value(&v, false, &mut out);
        self.cite(out)
    }

    /// Respuesta completa sin stream (algunos servidores ignoran `stream: true`).
    pub fn on_body(&mut self, body: &str) -> Vec<WireEvent> {
        let mut out = Vec::new();
        match serde_json::from_str::<Value>(body) {
            Ok(v) => {
                self.on_value(&v, true, &mut out);
                self.think.finish(&mut out);
                out.push(WireEvent::Done);
                out = self.cite(out);
            }
            Err(_) => out.push(WireEvent::Error(AiError::new(AiErrorKind::Protocol, "respuesta no es JSON").with_provider(self.provider))),
        }
        out
    }

    fn on_value(&mut self, v: &Value, whole: bool, out: &mut Vec<WireEvent>) {
        if v.get("error").is_some_and(|e| !e.is_null()) {
            out.push(WireEvent::Error(error::from_stream_error(self.provider, v, &self.key)));
            return;
        }
        if let Some(m) = v.get("model").and_then(Value::as_str) {
            out.push(WireEvent::Model(m.to_string()));
        }
        if let Some(choice) = v.get("choices").and_then(Value::as_array).and_then(|c| c.first()) {
            let delta = if whole { choice.get("message") } else { choice.get("delta") };
            if let Some(d) = delta {
                for key in ["reasoning_content", "reasoning"] {
                    if let Some(r) = d.get(key).and_then(Value::as_str).filter(|r| !r.is_empty()) {
                        if !self.reasoning_started {
                            self.reasoning_started = true;
                            out.push(WireEvent::Thinking);
                        }
                        out.push(WireEvent::Reasoning(r.to_string()));
                        break;
                    }
                }
                if let Some(t) = d.get("content").and_then(Value::as_str).filter(|t| !t.is_empty()) {
                    self.think.push(t, out);
                }
                if let (Some(w), Some(list)) = (self.web.as_mut(), d.get("annotations").and_then(Value::as_array)) {
                    for a in list {
                        let c = a.get("url_citation").unwrap_or(a);
                        if let Some(u) = c.get("url").and_then(Value::as_str).filter(|u| !u.is_empty()) {
                            let (_, ev) = w.register(u, c.get("title").and_then(Value::as_str).unwrap_or(""));
                            out.extend(ev);
                        }
                    }
                }
                if let Some(r) = d.get("refusal").and_then(Value::as_str).filter(|r| !r.is_empty()) {
                    self.think.push(r, out);
                }
            }
            if let Some(f) = choice.get("finish_reason").and_then(Value::as_str) {
                out.push(WireEvent::Stop(match f {
                    "stop" => StopReason::EndTurn,
                    "length" => StopReason::MaxTokens,
                    "content_filter" => StopReason::Refusal,
                    "tool_calls" | "function_call" => StopReason::ToolUse,
                    _ => StopReason::Unknown,
                }));
            }
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            let n = |p: &[&str]| {
                let mut cur = u;
                for k in p {
                    match cur.get(*k) {
                        Some(x) => cur = x,
                        None => return 0,
                    }
                }
                cur.as_u64().unwrap_or(0)
            };
            out.push(WireEvent::Usage(Usage {
                input_tokens: n(&["prompt_tokens"]),
                output_tokens: n(&["completion_tokens"]),
                cached_input_tokens: n(&["prompt_tokens_details", "cached_tokens"]),
                reasoning_tokens: n(&["completion_tokens_details", "reasoning_tokens"]),
                reported: true,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Effort, ImageData, Message};

    #[test]
    fn endpoint_rules() {
        let mut c = ProviderConfig::custom("http://127.0.0.1:8080", "");
        assert_eq!(endpoint(&c).expect("url"), "http://127.0.0.1:8080/v1/chat/completions");
        c.base_url = Some("http://h/v1/".into());
        assert_eq!(endpoint(&c).expect("url"), "http://h/v1/chat/completions");
        c.base_url = Some("http://h/api/chat/completions".into());
        assert_eq!(endpoint(&c).expect("url"), "http://h/api/chat/completions");
        c.base_url = Some("http://h/raw".into());
        c.skip_append_suffix = true;
        assert_eq!(endpoint(&c).expect("url"), "http://h/raw");
        assert_eq!(endpoint(&ProviderConfig::openai("k")).expect("url"), "https://api.openai.com/v1/chat/completions");
        c.base_url = None;
        assert_eq!(endpoint(&c).map_err(|e| e.kind), Err(AiErrorKind::Config));
    }

    #[test]
    fn body_for_reasoning_models() {
        let cfg = ProviderConfig::openai("sk-test-x");
        let mut req = ChatRequest::new(
            "gpt-5.4-nano",
            vec![Message::system("s"), Message::user("hola"), Message::image(ImageData::from_bytes("image/png", b"\x89PNG"))],
        );
        req.max_output_tokens = Some(100);
        req.temperature = Some(0.2);
        req.effort = Some(Effort::Low);
        let b = build_body(&cfg, &req);
        assert_eq!(b["max_completion_tokens"], 100);
        assert!(b.get("max_tokens").is_none() && b.get("temperature").is_none());
        assert_eq!(b["reasoning_effort"], "low");
        assert_eq!(b["messages"][1]["content"], "hola");
        assert_eq!(b["messages"][2]["content"][0]["type"], "image_url");
        assert!(b["messages"][2]["content"][0]["image_url"]["url"].as_str().is_some_and(|u| u.starts_with("data:image/png;base64,")));
        assert_eq!(b["stream_options"]["include_usage"], true);
        // GPT-4.1: max_completion_tokens también, temperatura sí, sin esfuerzo.
        req.model = "gpt-4.1".into();
        let b = build_body(&cfg, &req);
        assert_eq!(b["temperature"], json!(0.2f32));
        assert!(b.get("reasoning_effort").is_none());
        // Servidor propio: `max_tokens` y sin stream_options.
        let b = build_body(&ProviderConfig::custom("http://x", ""), &req);
        assert_eq!(b["max_tokens"], 100);
        assert!(b.get("stream_options").is_none());
    }
}
