//! El formato de respuesta de Surf: `<sources>…</sources>` (lo manda el backend antes del texto),
//! `<answer>…</answer>` y `<citation>id</citation>` / `<citation type="image"></citation>` dentro.
//!
//! - [`AnswerStream`]: se alimenta con los trozos del stream y da en todo momento el texto listo para
//!   pintar (sin `<answer>`, sin etiquetas a medio llegar) y sus segmentos con las citas resueltas.
//! - [`sources_to_store_json`]: las fuentes en el JSON que guarda `ai_session_messages.sources`
//!   (`[{id, uid, resource_id, metadata{timestamp, url, page}}]`).
//! - [`parse_directives`]: `:::surflet{…}` y `:::websearch{…}` del chat de notas.

use serde_json::{json, Value};

/// Una fuente citable (un documento o fragmento de contexto).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SourceRef {
    /// El número que usa el modelo en `<citation>`.
    pub id: String,
    /// Fragmento (`resource_text_content.id`) o, si no hay, el recurso.
    pub uid: String,
    pub resource_id: String,
    /// Texto del fragmento (no se guarda en la base de datos; Surf lo usa para resaltar).
    pub content: Option<String>,
    /// Segundo del vídeo.
    pub timestamp: Option<f64>,
    pub url: Option<String>,
    pub page: Option<u32>,
}

/// JSON para `ai_session_messages.sources` (mismo orden de claves que el backend).
pub fn sources_to_store_json(sources: &[SourceRef]) -> Value {
    Value::Array(
        sources
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "uid": s.uid,
                    "resource_id": s.resource_id,
                    "metadata": {
                        "timestamp": s.timestamp,
                        "url": s.url,
                        "page": s.page,
                    }
                })
            })
            .collect(),
    )
}

/// Lee el JSON guardado en `sources` (acepta `""`).
pub fn sources_from_store_json(text: &str) -> Vec<SourceRef> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    items
        .iter()
        .map(|v| {
            let s = |k: &str| v.get(k).and_then(|x| x.as_str().map(str::to_string).or_else(|| x.as_i64().map(|n| n.to_string())));
            let md = v.get("metadata");
            SourceRef {
                id: s("id").unwrap_or_default(),
                uid: s("uid").unwrap_or_default(),
                resource_id: s("resource_id").unwrap_or_default(),
                content: None,
                timestamp: md.and_then(|m| m.get("timestamp")).and_then(Value::as_f64),
                url: md.and_then(|m| m.get("url")).and_then(Value::as_str).map(str::to_string),
                page: md.and_then(|m| m.get("page")).and_then(Value::as_u64).map(|p| p as u32),
            }
        })
        .collect()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn xml_unescape(s: &str) -> String {
    let s = if let Some(inner) = s.trim().strip_prefix("<![CDATA[").and_then(|x| x.strip_suffix("]]>")) {
        return inner.to_string();
    } else {
        s
    };
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail.find(';').filter(|e| *e <= 10);
        let decoded = end.and_then(|e| {
            let ent = &tail[1..e];
            let c = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
                _ => None,
            };
            c.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &tail[e + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Texto de la primera `<tag>…</tag>` dentro de `s`.
fn tag_text(s: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let a = s.find(&open)? + open.len();
    let b = s[a..].find(&close)? + a;
    Some(xml_unescape(&s[a..b]))
}

/// Lee un bloque `<sources>` del backend (como `dpe` en el renderer: `id`, `uid`, `resource_id`,
/// `content`, `timestamp`, `url`, `page`, estén donde estén dentro de cada `<source>`).
pub fn parse_sources_block(block: &str) -> Vec<SourceRef> {
    let mut out = Vec::new();
    let mut rest = block;
    while let Some(a) = rest.find("<source>") {
        let after = &rest[a + "<source>".len()..];
        let Some(b) = after.find("</source>") else { break };
        let s = &after[..b];
        out.push(SourceRef {
            id: tag_text(s, "id").unwrap_or_default().trim().to_string(),
            uid: tag_text(s, "uid").unwrap_or_default(),
            resource_id: tag_text(s, "resource_id").unwrap_or_default(),
            content: tag_text(s, "content"),
            timestamp: tag_text(s, "timestamp").and_then(|t| t.trim().parse().ok()),
            url: tag_text(s, "url").filter(|u| !u.is_empty()),
            page: tag_text(s, "page").and_then(|t| t.trim().parse().ok()),
        });
        rest = &after[b + "</source>".len()..];
    }
    out
}

/// El bloque `<sources>` en el formato del backend (para guardar o reenviar una respuesta completa).
pub fn sources_block(sources: &[SourceRef]) -> String {
    let mut out = String::from("<sources>");
    for s in sources {
        out.push_str("<source>");
        out.push_str(&format!("<id>{}</id><uid>{}</uid><resource_id>{}</resource_id>", xml_escape(&s.id), xml_escape(&s.uid), xml_escape(&s.resource_id)));
        if let Some(c) = &s.content {
            out.push_str(&format!("<content>{}</content>", xml_escape(c)));
        }
        out.push_str("<metadata>");
        if let Some(t) = s.timestamp {
            out.push_str(&format!("<timestamp>{t}</timestamp>"));
        }
        if let Some(u) = &s.url {
            out.push_str(&format!("<url>{}</url>", xml_escape(u)));
        }
        if let Some(p) = s.page {
            out.push_str(&format!("<page>{p}</page>"));
        }
        out.push_str("</metadata></source>");
    }
    out.push_str("</sources>");
    out
}

/// Tipo de cita.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CitationKind {
    Text,
    Image,
}

/// Trozo del texto de la respuesta.
#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    /// Markdown.
    Text(String),
    /// `<citation>id</citation>`; `source` = índice en las fuentes si el id existe.
    Citation { id: String, kind: CitationKind, source: Option<usize> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Esperando un posible `<sources>` al principio.
    Sources,
    Answer,
}

/// Lector incremental de una respuesta.
#[derive(Debug, Clone)]
pub struct AnswerStream {
    phase: Phase,
    head: String,
    raw: String,
    sources: Vec<SourceRef>,
}

impl Default for AnswerStream {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl AnswerStream {
    /// Con las fuentes ya conocidas (las del empaquetado de contexto). Si el flujo trae además un
    /// `<sources>` al principio, este manda.
    pub fn new(sources: Vec<SourceRef>) -> Self {
        Self { phase: Phase::Sources, head: String::new(), raw: String::new(), sources }
    }

    /// Añade un trozo. Devuelve `true` si cambiaron las fuentes.
    pub fn push(&mut self, chunk: &str) -> bool {
        if self.phase == Phase::Answer {
            self.raw.push_str(chunk);
            return false;
        }
        self.head.push_str(chunk);
        let t = self.head.trim_start();
        if t.is_empty() {
            return false;
        }
        if t.starts_with("<sources>") || t.starts_with("<sources/>") {
            if let Some(end) = t.find("</sources>") {
                let block = t[..end + "</sources>".len()].to_string();
                let rest = t[end + "</sources>".len()..].to_string();
                self.sources = parse_sources_block(&block);
                self.phase = Phase::Answer;
                self.head.clear();
                self.raw.push_str(rest.trim_start());
                return true;
            }
            if let Some(rest) = t.strip_prefix("<sources/>") {
                let rest = rest.trim_start().to_string();
                self.sources.clear();
                self.phase = Phase::Answer;
                self.head.clear();
                self.raw.push_str(&rest);
                return true;
            }
            return false;
        }
        if "<sources>".starts_with(t) {
            return false; // todavía puede serlo
        }
        self.phase = Phase::Answer;
        self.raw = std::mem::take(&mut self.head);
        false
    }

    /// Fin del flujo: lo retenido pasa a ser respuesta.
    pub fn finish(&mut self) {
        if self.phase == Phase::Sources {
            self.phase = Phase::Answer;
            self.raw = std::mem::take(&mut self.head);
        }
    }

    pub fn sources(&self) -> &[SourceRef] {
        &self.sources
    }

    /// Añade una fuente que llega con el stream (búsqueda web: `wN`). Si el id ya existe, no hace nada.
    pub fn add_source(&mut self, s: SourceRef) {
        if !self.sources.iter().any(|x| x.id == s.id) {
            self.sources.push(s);
        }
    }

    /// Texto tal cual llegó (sin el bloque de fuentes): es lo que guarda Surf en `content`.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// Texto para pintar: sin `<answer>`/`</answer>`, `<br>` → salto, y sin la etiqueta que esté a
    /// medio llegar al final (con las citas aún dentro; ver [`segments`](Self::segments)).
    pub fn display_text(&self) -> String {
        display_text(&self.raw)
    }

    /// Texto y citas, con las citas enlazadas a sus fuentes.
    pub fn segments(&self) -> Vec<Segment> {
        segments(&self.display_text(), &self.sources)
    }

    /// Ids citados (sin repetir, en orden de aparición).
    pub fn cited_ids(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for s in self.segments() {
            if let Segment::Citation { id, kind: CitationKind::Text, .. } = s {
                if !id.is_empty() && !out.contains(&id) {
                    out.push(id);
                }
            }
        }
        out
    }

    /// Fuentes en JSON para guardar con el mensaje.
    pub fn store_sources_json(&self) -> Value {
        sources_to_store_json(&self.sources)
    }
}

/// Ver [`AnswerStream::display_text`].
pub fn display_text(raw: &str) -> String {
    let mut t = raw.replace("<answer>", "").replace("</answer>", "").replace("<br>", "\n").replace("<br/>", "\n");
    // Etiqueta incompleta al final («<cit», «</answ»…): se retiene.
    if let Some(i) = t.rfind('<') {
        let tail = &t[i..];
        if !tail.contains('>') && tail.len() < 40 {
            let name: String = tail[1..].trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            let looks = ["answer", "citation", "br", "sources"].iter().any(|k| k.starts_with(&name) || name.starts_with(k));
            if looks {
                t.truncate(i);
            }
        }
    }
    // Cita abierta sin cerrar al final: también se retiene.
    if let Some(i) = t.rfind("<citation") {
        if !t[i..].contains("</citation>") {
            t.truncate(i);
        }
    }
    t.trim_start().to_string()
}

/// Separa el texto en trozos de Markdown y citas.
pub fn segments(text: &str, sources: &[SourceRef]) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(a) = rest.find("<citation") {
        let after = &rest[a..];
        let Some(gt) = after.find('>') else { break };
        let open = &after[..=gt];
        let body_start = gt + 1;
        let Some(close) = after[body_start..].find("</citation>") else { break };
        let inner = after[body_start..body_start + close].trim().to_string();
        if a > 0 {
            push_text(&mut out, &rest[..a]);
        }
        let kind = if open.contains("type=\"image\"") || open.contains("type='image'") { CitationKind::Image } else { CitationKind::Text };
        // «[1]» o «1, 2» por si el modelo no obedece del todo: se toma el primer número.
        let id = inner.trim_matches(|c| c == '[' || c == ']' || c == '(' || c == ')').split([',', ' ']).next().unwrap_or("").to_string();
        let source = sources.iter().position(|s| s.id == id && !id.is_empty());
        out.push(Segment::Citation { id, kind, source });
        rest = &after[body_start + close + "</citation>".len()..];
    }
    if !rest.is_empty() {
        push_text(&mut out, rest);
    }
    out
}

fn push_text(out: &mut Vec<Segment>, t: &str) {
    if let Some(Segment::Text(prev)) = out.last_mut() {
        prev.push_str(t);
    } else {
        out.push(Segment::Text(t.to_string()));
    }
}

/// Directiva del chat de notas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Directive {
    /// `:::surflet{name="…" prompt="…" resourceId="…"}`
    Surflet { name: String, prompt: String, resource_id: Option<String> },
    /// `:::websearch{query="…"}`
    WebSearch { query: String },
}

/// Busca directivas `:::nombre{attr="valor" …}` en el texto.
pub fn parse_directives(text: &str) -> Vec<Directive> {
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim();
        let Some(rest) = l.strip_prefix(":::") else { continue };
        let Some(brace) = rest.find('{') else { continue };
        let name = &rest[..brace];
        let Some(end) = rest.rfind('}') else { continue };
        let attrs = parse_attrs(&rest[brace + 1..end]);
        let get = |k: &str| attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
        match name {
            "surflet" => {
                if let (Some(n), Some(p)) = (get("name"), get("prompt")) {
                    out.push(Directive::Surflet { name: n, prompt: p, resource_id: get("resourceId").filter(|r| !r.is_empty()) });
                }
            }
            "websearch" => {
                if let Some(q) = get("query").filter(|q| !q.trim().is_empty()) {
                    out.push(Directive::WebSearch { query: q });
                }
            }
            _ => {}
        }
    }
    out
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i] as char).is_whitespace() {
            i += 1;
        }
        let ks = i;
        while i < b.len() && b[i] != b'=' && !(b[i] as char).is_whitespace() {
            i += 1;
        }
        let key = s[ks..i].to_string();
        if i >= b.len() || b[i] != b'=' {
            i += 1;
            continue;
        }
        i += 1;
        if i >= b.len() {
            break;
        }
        let q = b[i];
        if q == b'"' || q == b'\'' {
            i += 1;
            let vs = i;
            while i < b.len() && b[i] != q {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            let v = s.get(vs..i.min(b.len())).unwrap_or("").replace("\\\"", "\"");
            out.push((key, xml_unescape(&v)));
            i += 1;
        } else {
            let vs = i;
            while i < b.len() && !(b[i] as char).is_whitespace() {
                i += 1;
            }
            out.push((key, s[vs..i].to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(id: &str) -> SourceRef {
        SourceRef { id: id.into(), uid: format!("u{id}"), resource_id: format!("r{id}"), url: Some("https://x".into()), ..SourceRef::default() }
    }

    #[test]
    fn incremental_with_surf_sources_block() {
        let full = format!(
            "{}<answer>Hace calor <citation>1</citation> y humedad <citation type=\"image\"></citation>.</answer>",
            sources_block(&[src("1"), SourceRef { content: Some("a & b".into()), timestamp: Some(12.5), page: Some(3), ..src("2") }])
        );
        let mut a = AnswerStream::default();
        let mut sources_changed = false;
        let mut snapshots = Vec::new();
        for ch in full.as_bytes().chunks(7) {
            sources_changed |= a.push(std::str::from_utf8(ch).expect("ascii"));
            snapshots.push(a.display_text());
        }
        a.finish();
        assert!(sources_changed);
        assert_eq!(a.sources().len(), 2);
        assert_eq!(a.sources()[1].content.as_deref(), Some("a & b"));
        assert_eq!((a.sources()[1].timestamp, a.sources()[1].page), (Some(12.5), Some(3)));
        // Nunca se enseña una etiqueta a medias.
        for s in &snapshots {
            assert!(!s.contains("<ans") && !s.ends_with('<') && !s.contains("<sources"), "{s}");
            let opens = s.matches("<citation").count();
            assert_eq!(opens, s.matches("</citation>").count(), "{s}");
        }
        assert!(a.raw().starts_with("<answer>"));
        let segs = a.segments();
        assert_eq!(segs[0], Segment::Text("Hace calor ".into()));
        assert_eq!(segs[1], Segment::Citation { id: "1".into(), kind: CitationKind::Text, source: Some(0) });
        assert!(matches!(segs[3], Segment::Citation { kind: CitationKind::Image, .. }));
        assert_eq!(a.cited_ids(), vec!["1".to_string()]);
    }

    #[test]
    fn plain_model_stream_with_known_sources() {
        let mut a = AnswerStream::new(vec![src("1"), src("2")]);
        a.push("  <answ");
        assert_eq!(a.display_text(), "");
        a.push("er>Dato <citation>2</citation></answer>");
        a.finish();
        assert_eq!(a.display_text(), "Dato <citation>2</citation>");
        assert_eq!(a.cited_ids(), vec!["2".to_string()]);
        let j = a.store_sources_json();
        assert_eq!(j[0]["metadata"]["timestamp"], Value::Null);
        assert_eq!(
            j[1].to_string(),
            r#"{"id":"2","metadata":{"page":null,"timestamp":null,"url":"https://x"},"resource_id":"r2","uid":"u2"}"#
        );
        let back = sources_from_store_json(&j.to_string());
        assert_eq!(back[1].uid, "u2");
        assert!(sources_from_store_json("").is_empty());
    }

    #[test]
    fn directives() {
        let d = parse_directives("<answer>\n:::surflet{name=\"Tic Tac Toe\" prompt=\"Create a game with \\\"X\\\" and O\"}\n</answer>");
        assert_eq!(d, vec![Directive::Surflet { name: "Tic Tac Toe".into(), prompt: "Create a game with \"X\" and O".into(), resource_id: None }]);
        let d = parse_directives(":::websearch{query=\"últimas noticias\"}");
        assert_eq!(d, vec![Directive::WebSearch { query: "últimas noticias".into() }]);
    }
}
