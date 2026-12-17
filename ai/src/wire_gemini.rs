//! API propia de Gemini (`generateContent`), solo para la búsqueda web: el modo compatible con OpenAI no
//! tiene la herramienta `google_search`. Sin stream: las citas (`groundingSupports`) señalan posiciones
//! en bytes del texto completo, así que se espera a la respuesta entera y se insertan las marcas
//! `<citation>wN</citation>` al final de cada trozo citado.

use serde_json::{json, Map, Value};

use crate::error::{self, AiError, AiErrorKind};
use crate::models::Provider;
use crate::types::{ChatRequest, ContentPart, ImageData, ProviderConfig, Role, StopReason, Usage};
use crate::web::WebCiter;
use crate::wire::WireEvent;

const BASE: &str = "https://generativelanguage.googleapis.com";

/// `…/v1beta/models/{modelo}:generateContent`. Con URL base propia (pruebas, pasarelas) se toma su
/// origen; si ya trae `/v1beta`, hasta ahí.
pub(crate) fn endpoint(cfg: &ProviderConfig, model: &str) -> String {
    let base = cfg.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(BASE);
    let base = base.trim_end_matches('/');
    let root = match base.find("/v1beta") {
        Some(i) => &base[..i],
        None => base.strip_suffix("/openai").unwrap_or(base),
    };
    format!("{root}/v1beta/models/{}:generateContent", model.trim_start_matches("models/"))
}

pub(crate) fn headers(cfg: &ProviderConfig) -> Vec<(&'static str, String)> {
    let mut h = vec![("Content-Type", "application/json".to_string()), ("Accept", "application/json".to_string())];
    if !cfg.api_key.is_empty() {
        h.push(("x-goog-api-key", cfg.api_key.expose().to_string()));
    }
    h
}

pub(crate) fn build_body(req: &ChatRequest) -> Value {
    let mut system: Vec<String> = Vec::new();
    let mut contents: Vec<(Role, Vec<Value>)> = Vec::new();
    for m in &req.messages {
        if m.role == Role::System {
            let t = m.text_content();
            if !t.is_empty() {
                system.push(t);
            }
            continue;
        }
        let parts: Vec<Value> = m
            .content
            .iter()
            .filter_map(|p| match p {
                ContentPart::Text(t) if t.is_empty() => None,
                ContentPart::Text(t) => Some(json!({"text": t})),
                ContentPart::Image(ImageData::Base64 { media_type, data }) => Some(json!({"inlineData": {"mimeType": media_type, "data": data}})),
                // Una URL suelta no la acepta `inlineData`: se describe como texto.
                ContentPart::Image(ImageData::Url(u)) => Some(json!({"text": format!("[imagen: {u}]")})),
            })
            .collect();
        if parts.is_empty() {
            continue;
        }
        let role = if m.role == Role::Assistant { Role::Assistant } else { Role::User };
        match contents.last_mut() {
            Some((r, p)) if *r == role => p.extend(parts),
            _ => contents.push((role, parts)),
        }
    }
    let mut body = Map::new();
    if !system.is_empty() {
        body.insert("systemInstruction".into(), json!({"parts": [{"text": system.join("\n\n")}]}));
    }
    body.insert(
        "contents".into(),
        Value::Array(contents.into_iter().map(|(r, p)| json!({"role": if r == Role::Assistant { "model" } else { "user" }, "parts": p})).collect()),
    );
    body.insert("tools".into(), json!([{"google_search": {}}]));
    if let Some(n) = req.max_output_tokens {
        body.insert("generationConfig".into(), json!({"maxOutputTokens": n}));
    }
    Value::Object(body)
}

pub(crate) struct GeminiResponse {
    key: String,
}

impl GeminiResponse {
    pub fn new(cfg: &ProviderConfig) -> Self {
        Self { key: cfg.api_key.expose().to_string() }
    }

    pub fn on_body(&mut self, body: &str) -> Vec<WireEvent> {
        let mut out = Vec::new();
        let Ok(v) = serde_json::from_str::<Value>(body) else {
            out.push(WireEvent::Error(AiError::new(AiErrorKind::Protocol, "respuesta no es JSON").with_provider(Provider::Google)));
            return out;
        };
        if v.get("error").is_some_and(|e| !e.is_null()) {
            out.push(WireEvent::Error(error::from_stream_error(Provider::Google, &v, &self.key)));
            return out;
        }
        if let Some(m) = v.get("modelVersion").and_then(Value::as_str) {
            out.push(WireEvent::Model(m.to_string()));
        }
        let cand = v.get("candidates").and_then(Value::as_array).and_then(|c| c.first()).cloned().unwrap_or(Value::Null);
        let mut text = String::new();
        let mut thought = String::new();
        for p in cand.get("content").and_then(|c| c.get("parts")).and_then(Value::as_array).into_iter().flatten() {
            let t = p.get("text").and_then(Value::as_str).unwrap_or("");
            if p.get("thought").and_then(Value::as_bool) == Some(true) {
                thought.push_str(t);
            } else {
                text.push_str(t);
            }
        }
        if !thought.is_empty() {
            out.push(WireEvent::Thinking);
            out.push(WireEvent::Reasoning(thought));
        }
        let gm = cand.get("groundingMetadata").cloned().unwrap_or(Value::Null);
        for q in gm.get("webSearchQueries").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if !q.trim().is_empty() {
                out.push(WireEvent::WebSearch(q.to_string()));
            }
        }
        let mut web = WebCiter::default();
        let mut ids: Vec<Option<String>> = Vec::new();
        for c in gm.get("groundingChunks").and_then(Value::as_array).into_iter().flatten() {
            let w = c.get("web");
            let url = w.and_then(|w| w.get("uri")).and_then(Value::as_str).unwrap_or("");
            if url.is_empty() {
                ids.push(None);
                continue;
            }
            let (id, ev) = web.register(url, w.and_then(|w| w.get("title")).and_then(Value::as_str).unwrap_or(""));
            out.extend(ev);
            ids.push(Some(id));
        }
        // Marcas al final de cada trozo citado (de atrás adelante para no mover las posiciones).
        let mut marks: Vec<(usize, String)> = Vec::new();
        for s in gm.get("groundingSupports").and_then(Value::as_array).into_iter().flatten() {
            let end = s.get("segment").and_then(|g| g.get("endIndex")).and_then(Value::as_u64).unwrap_or(0) as usize;
            let mut m = String::new();
            for i in s.get("groundingChunkIndices").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64) {
                if let Some(Some(id)) = ids.get(i as usize) {
                    let tag = format!("<citation>{id}</citation>");
                    if !m.contains(&tag) {
                        m.push_str(&tag);
                    }
                }
            }
            if !m.is_empty() && end > 0 {
                marks.push((end.min(text.len()), m));
            }
        }
        marks.sort_by(|a, b| b.0.cmp(&a.0));
        for (mut at, m) in marks {
            while at < text.len() && !text.is_char_boundary(at) {
                at += 1;
            }
            text.insert_str(at, &m);
        }
        if !text.is_empty() {
            out.push(WireEvent::Text(text));
        }
        if let Some(u) = v.get("usageMetadata") {
            let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
            out.push(WireEvent::Usage(Usage {
                input_tokens: n("promptTokenCount"),
                output_tokens: n("candidatesTokenCount") + n("thoughtsTokenCount"),
                cached_input_tokens: n("cachedContentTokenCount"),
                reasoning_tokens: n("thoughtsTokenCount"),
                reported: true,
            }));
        }
        out.push(WireEvent::Stop(match cand.get("finishReason").and_then(Value::as_str) {
            Some("STOP") => StopReason::EndTurn,
            Some("MAX_TOKENS") => StopReason::MaxTokens,
            Some("SAFETY") | Some("PROHIBITED_CONTENT") | Some("BLOCKLIST") | Some("RECITATION") => StopReason::Refusal,
            _ => StopReason::Unknown,
        }));
        out.push(WireEvent::Done);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Message;

    #[test]
    fn body_endpoint_and_grounding() {
        let req = ChatRequest::new("gemini-2.0-flash", vec![Message::system("s"), Message::user("a"), Message::context("b"), Message::assistant("c"), Message::user("d")]);
        let b = build_body(&req);
        assert_eq!(b["systemInstruction"]["parts"][0]["text"], "s");
        assert_eq!(b["contents"][0]["parts"].as_array().map(Vec::len), Some(2));
        assert_eq!(b["contents"][1]["role"], "model");
        assert!(b["tools"][0].get("google_search").is_some());
        assert_eq!(endpoint(&ProviderConfig::google("k"), "gemini-2.0-flash"), "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:generateContent");
        let c = ProviderConfig::google("k").with_base_url("https://generativelanguage.googleapis.com/v1beta/openai/");
        assert_eq!(endpoint(&c, "m"), "https://generativelanguage.googleapis.com/v1beta/models/m:generateContent");

        let body = r#"{"candidates":[{"content":{"parts":[{"text":"Hace sol. Mañana lluvia."}]},"finishReason":"STOP",
            "groundingMetadata":{"webSearchQueries":["tiempo madrid"],"groundingChunks":[{"web":{"uri":"https://v.example/1","title":"aemet.es"}},{"web":{"uri":"https://v.example/2","title":"eltiempo.es"}}],
            "groundingSupports":[{"segment":{"startIndex":0,"endIndex":9,"text":"Hace sol."},"groundingChunkIndices":[0]},{"segment":{"startIndex":10,"endIndex":25},"groundingChunkIndices":[0,1]}]}}],
            "usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":7}}"#;
        let ev = GeminiResponse { key: String::new() }.on_body(body);
        let text: String = ev.iter().filter_map(|e| if let WireEvent::Text(t) = e { Some(t.as_str()) } else { None }).collect();
        assert_eq!(text, "Hace sol.<citation>w1</citation> Mañana lluvia.<citation>w1</citation><citation>w2</citation>");
        assert!(ev.contains(&WireEvent::WebSearch("tiempo madrid".into())));
        assert_eq!(ev.iter().filter(|e| matches!(e, WireEvent::WebSource(_))).count(), 2);
        assert!(ev.contains(&WireEvent::Done));
    }
}
