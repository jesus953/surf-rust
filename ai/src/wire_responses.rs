//! Responses API de OpenAI, solo para la búsqueda web (la herramienta `web_search` no existe en Chat
//! Completions salvo en los modelos «-search»). Stream SSE: `response.output_text.delta`,
//! `response.output_text.annotation.added` (`url_citation`), `response.output_item.done` con el
//! `web_search_call` (consulta y fuentes), `response.completed` / `response.incomplete` / `response.failed`.

use serde_json::{json, Map, Value};

use crate::error::{self, AiError, AiErrorKind};
use crate::models::{self, Provider};
use crate::sse::SseEvent;
use crate::types::{ChatRequest, ContentPart, ProviderConfig, Role, StopReason, Usage};
use crate::web::WebCiter;
use crate::wire::WireEvent;

/// `…/v1/responses` (con la misma tolerancia que Chat Completions con la URL base).
pub(crate) fn endpoint(cfg: &ProviderConfig) -> String {
    let Some(base) = cfg.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()) else {
        return "https://api.openai.com/v1/responses".to_string();
    };
    let base = base.trim_end_matches('/');
    let base = base.strip_suffix("/chat/completions").unwrap_or(base);
    if base.ends_with("/responses") {
        return base.to_string();
    }
    if base.ends_with("/v1") {
        format!("{base}/responses")
    } else {
        format!("{base}/v1/responses")
    }
}

pub(crate) fn build_body(req: &ChatRequest) -> Value {
    let mut input = Vec::with_capacity(req.messages.len());
    for m in &req.messages {
        let assistant = m.role == Role::Assistant;
        let parts: Vec<Value> = m
            .content
            .iter()
            .filter_map(|p| match p {
                ContentPart::Text(t) if t.is_empty() => None,
                ContentPart::Text(t) => Some(json!({"type": if assistant { "output_text" } else { "input_text" }, "text": t})),
                ContentPart::Image(_) if assistant => None,
                ContentPart::Image(img) => Some(json!({"type": "input_image", "image_url": img.to_url()})),
            })
            .collect();
        if parts.is_empty() {
            continue;
        }
        let role = match m.role {
            Role::System => "system",
            Role::Assistant => "assistant",
            _ => "user",
        };
        input.push(json!({"role": role, "content": parts}));
    }
    let mut body = Map::new();
    body.insert("model".into(), Value::String(req.model.clone()));
    body.insert("input".into(), Value::Array(input));
    body.insert("stream".into(), Value::Bool(true));
    body.insert("tools".into(), json!([{"type": "web_search"}]));
    // Las fuentes consultadas (no solo las citadas) vienen con la llamada de búsqueda.
    body.insert("include".into(), json!(["web_search_call.action.sources"]));
    if let Some(n) = req.max_output_tokens {
        body.insert("max_output_tokens".into(), json!(n));
    }
    let caps = models::reasoning_caps(Provider::OpenAi, &req.model);
    if let Some(e) = req.effort.and_then(|e| caps.clamp(e)) {
        body.insert("reasoning".into(), json!({"effort": e.as_str()}));
    }
    if let Some(t) = req.temperature.filter(|_| caps.sampling) {
        body.insert("temperature".into(), json!(t));
    }
    Value::Object(body)
}

pub(crate) struct ResponsesStream {
    key: String,
    web: WebCiter,
    reasoning_started: bool,
}

impl ResponsesStream {
    pub fn new(cfg: &ProviderConfig) -> Self {
        Self { key: cfg.api_key.expose().to_string(), web: WebCiter::default(), reasoning_started: false }
    }

    pub fn on_event(&mut self, ev: &SseEvent) -> Vec<WireEvent> {
        let mut raw = Vec::new();
        let data = ev.data.trim();
        if data.is_empty() || data == "[DONE]" {
            return raw;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            raw.push(WireEvent::Error(AiError::new(AiErrorKind::Protocol, "evento no es JSON").with_provider(Provider::OpenAi)));
            return raw;
        };
        let ty = v.get("type").and_then(Value::as_str).or(ev.event.as_deref()).unwrap_or("");
        let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        match ty {
            "response.created" => {
                if let Some(m) = v.get("response").and_then(|r| r.get("model")).and_then(Value::as_str) {
                    raw.push(WireEvent::Model(m.to_string()));
                }
            }
            "response.output_text.delta" => {
                let t = s(&v, "delta");
                if !t.is_empty() {
                    raw.push(WireEvent::Text(t));
                }
            }
            "response.reasoning_summary_text.delta" => {
                if !self.reasoning_started {
                    self.reasoning_started = true;
                    raw.push(WireEvent::Thinking);
                }
                let t = s(&v, "delta");
                if !t.is_empty() {
                    raw.push(WireEvent::Reasoning(t));
                }
            }
            "response.output_text.annotation.added" => {
                if let Some(a) = v.get("annotation").filter(|a| a.get("type").and_then(Value::as_str) == Some("url_citation")) {
                    let url = s(a, "url");
                    if !url.is_empty() {
                        let (_, e) = self.web.register(&url, &s(a, "title"));
                        raw.extend(e);
                    }
                }
            }
            "response.output_item.done" => {
                let item = v.get("item").cloned().unwrap_or(Value::Null);
                if item.get("type").and_then(Value::as_str) == Some("web_search_call") {
                    let action = item.get("action").cloned().unwrap_or(Value::Null);
                    let q = s(&action, "query");
                    if !q.trim().is_empty() {
                        raw.push(WireEvent::WebSearch(q));
                    }
                    for src in action.get("sources").and_then(Value::as_array).into_iter().flatten() {
                        let url = s(src, "url");
                        if !url.is_empty() {
                            let (_, e) = self.web.register(&url, &s(src, "title"));
                            raw.extend(e);
                        }
                    }
                }
            }
            "response.completed" | "response.incomplete" => {
                let r = v.get("response").cloned().unwrap_or(Value::Null);
                if let Some(u) = r.get("usage") {
                    let n = |p: &[&str]| p.iter().try_fold(u, |cur, k| cur.get(*k)).and_then(Value::as_u64).unwrap_or(0);
                    raw.push(WireEvent::Usage(Usage {
                        input_tokens: n(&["input_tokens"]),
                        output_tokens: n(&["output_tokens"]),
                        cached_input_tokens: n(&["input_tokens_details", "cached_tokens"]),
                        reasoning_tokens: n(&["output_tokens_details", "reasoning_tokens"]),
                        reported: true,
                    }));
                }
                let reason = if ty == "response.completed" {
                    StopReason::EndTurn
                } else {
                    match r.get("incomplete_details").and_then(|d| d.get("reason")).and_then(Value::as_str) {
                        Some("content_filter") => StopReason::Refusal,
                        _ => StopReason::MaxTokens,
                    }
                };
                raw.push(WireEvent::Stop(reason));
                raw.push(WireEvent::Done);
            }
            "response.failed" => {
                let r = v.get("response").cloned().unwrap_or(Value::Null);
                raw.push(WireEvent::Error(error::from_stream_error(Provider::OpenAi, &r, &self.key)));
            }
            "error" => raw.push(WireEvent::Error(error::from_stream_error(Provider::OpenAi, &json!({"error": v}), &self.key))),
            _ => {}
        }
        let mut out = Vec::new();
        self.web.filter(raw, &mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ImageData, Message};

    #[test]
    fn body_and_endpoint() {
        let req = ChatRequest::new(
            "gpt-5.4-nano",
            vec![Message::system("s"), Message::assistant("antes"), Message::user("hola"), Message::image(ImageData::from_bytes("image/jpeg", b"x"))],
        )
        .with_web_search(true);
        let b = build_body(&req);
        assert_eq!(b["tools"][0]["type"], "web_search");
        assert_eq!(b["input"][0]["role"], "system");
        assert_eq!(b["input"][1]["content"][0]["type"], "output_text");
        assert_eq!(b["input"][2]["content"][0]["type"], "input_text");
        assert!(b["input"][3]["content"][0]["image_url"].as_str().is_some_and(|u| u.starts_with("data:image/jpeg;base64,")));
        assert_eq!(endpoint(&ProviderConfig::openai("k")), "https://api.openai.com/v1/responses");
        assert_eq!(endpoint(&ProviderConfig::openai("k").with_base_url("http://127.0.0.1:9")), "http://127.0.0.1:9/v1/responses");
    }
}
