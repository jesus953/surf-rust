//! Búsqueda web con la herramienta propia de cada proveedor (sin buscadores de terceros ni claves aparte).
//!
//! Surf 0.5.18 hacía la búsqueda él mismo: el modelo escribía `:::websearch{query="…"}`, el editor abría
//! DuckDuckGo en una vista oculta, leía los enlaces de la página de resultados y volvía a preguntar con
//! esos enlaces como documentos de contexto. Aquí no se raspa ningún buscador: con
//! [`ChatRequest::web_search`](crate::ChatRequest) la petición lleva la herramienta del proveedor
//! (Anthropic `web_search`, OpenAI Responses `web_search`, Google `google_search`; servidores
//! compatibles: `web_search_options` de Chat Completions) y lo que el proveedor devuelve se traduce a lo de
//! siempre: cada fuente es un [`WebSource`] con id `wN` y el texto lleva `<citation>wN</citation>` donde el
//! proveedor citó, así que las citas se pintan y se guardan como las de Surf.

use crate::models::Provider;
use crate::wire::WireEvent;

/// Fuente web (resultado de búsqueda o página citada).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WebSource {
    /// `w1`, `w2`… (en el orden en que llegan; una URL repetida conserva su id).
    pub id: String,
    pub url: String,
    pub title: String,
}

/// ¿Cómo hace este modelo la búsqueda web?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// Herramienta propia del proveedor.
    Native,
    /// Servidor compatible con OpenAI: se pide con `web_search_options`; depende del servidor.
    Compatible,
    /// El modelo no la tiene.
    Unsupported,
}

/// Lo que admite cada modelo (por proveedor e id de la API).
pub fn support(provider: Provider, model: &str) -> Support {
    let m = model.to_ascii_lowercase();
    match provider {
        Provider::Anthropic => {
            // Claude 3 (no 3.5/3.7) no tiene la herramienta.
            let (major, minor) = claude_version(&m);
            if major == 3 && minor == 0 {
                Support::Unsupported
            } else {
                Support::Native
            }
        }
        Provider::OpenAi => {
            const NO: [&str; 6] = ["gpt-4.1-nano", "o3-mini", "o1-mini", "o1-preview", "gpt-3.5", "gpt-4-"];
            if NO.iter().any(|n| m.contains(n)) {
                Support::Unsupported
            } else {
                Support::Native
            }
        }
        Provider::Google => {
            if m.contains("gemini-1.") {
                Support::Unsupported
            } else {
                Support::Native
            }
        }
        Provider::Custom => Support::Compatible,
    }
}

/// (mayor, menor) de un id de Claude: `claude-opus-4-6` → (4, 6), `claude-3-7-sonnet-…` → (3, 7),
/// `claude-opus-4-20250514` → (4, 0). Sin versión → (0, 0).
fn claude_version(id: &str) -> (u32, u32) {
    let nums: Vec<u32> = id.split('-').filter(|t| !t.is_empty() && t.len() <= 2 && t.chars().all(|c| c.is_ascii_digit())).filter_map(|t| t.parse().ok()).collect();
    (nums.first().copied().unwrap_or(0), nums.get(1).copied().unwrap_or(0))
}

/// Tipo de la herramienta de Anthropic: la de filtrado dinámico desde Claude 4.6; la básica antes.
pub(crate) fn anthropic_tool_type(model: &str) -> &'static str {
    let (major, minor) = claude_version(&model.to_ascii_lowercase());
    if major >= 5 || (major == 4 && minor >= 6) {
        "web_search_20260318"
    } else {
        "web_search_20250305"
    }
}

/// Registro de fuentes y conversión de citas a `<citation>wN</citation>`.
#[derive(Debug, Default)]
pub(crate) struct WebCiter {
    sources: Vec<WebSource>,
    /// Texto retenido que puede ser el principio de un enlace `([título](url))`.
    pending: String,
}

/// Resultado de mirar el principio de un trozo de texto.
enum Link {
    /// `([título](url))` completo: longitud en bytes, título y URL.
    Full(usize, String, String),
    /// Puede serlo si llega más texto.
    Partial,
    No,
}

const MAX_LABEL: usize = 300;
const MAX_URL: usize = 2048;

fn link_at(s: &str) -> Link {
    let b = s.as_bytes();
    let need = |i: usize, c: u8| -> Option<bool> { b.get(i).map(|x| *x == c) };
    match need(0, b'(') {
        None => return Link::Partial,
        Some(false) => return Link::No,
        _ => {}
    }
    match need(1, b'[') {
        None => return Link::Partial,
        Some(false) => return Link::No,
        _ => {}
    }
    let Some(close) = s[2..].find(']') else {
        return if s.len() - 2 > MAX_LABEL || s[2..].contains('\n') { Link::No } else { Link::Partial };
    };
    let label = &s[2..2 + close];
    if label.len() > MAX_LABEL || label.contains('\n') || label.contains('[') {
        return Link::No;
    }
    let mut i = 2 + close + 1;
    match need(i, b'(') {
        None => return Link::Partial,
        Some(false) => return Link::No,
        _ => {}
    }
    i += 1;
    let rest = &s[i..];
    let end = rest.find(')');
    let url = match end {
        Some(e) => &rest[..e],
        None => rest,
    };
    if url.len() > MAX_URL || url.chars().any(char::is_whitespace) {
        return Link::No;
    }
    let ok_prefix = |u: &str| {
        let head: String = u.chars().take(8).collect();
        u.starts_with("http://") || u.starts_with("https://") || "https://".starts_with(&head) || "http://".starts_with(&head)
    };
    if !ok_prefix(url) {
        return Link::No;
    }
    let Some(e) = end else { return Link::Partial };
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.len() < 10 {
        return Link::No;
    }
    let after = i + e + 1;
    match need(after, b')') {
        None => Link::Partial,
        Some(false) => Link::No,
        Some(true) => Link::Full(after + 1, label.to_string(), url.to_string()),
    }
}

/// `x.com/…` y `https://x.com/…` son la misma fuente; también sin `?utm_source=openai`.
fn same_url(a: &str, b: &str) -> bool {
    let norm = |u: &str| {
        let u = u.trim_end_matches('/');
        let u = u.strip_suffix("?utm_source=openai").or_else(|| u.strip_suffix("&utm_source=openai")).unwrap_or(u);
        u.trim_end_matches('/').to_string()
    };
    norm(a) == norm(b)
}

impl WebCiter {
    /// Da de alta una fuente (o la reconoce). Devuelve su id y, si es nueva, el evento para avisar.
    pub fn register(&mut self, url: &str, title: &str) -> (String, Option<WireEvent>) {
        let url = url.trim();
        if let Some(s) = self.sources.iter_mut().find(|s| same_url(&s.url, url)) {
            if s.title.is_empty() && !title.trim().is_empty() {
                s.title = title.trim().to_string();
            }
            return (s.id.clone(), None);
        }
        let src = WebSource { id: format!("w{}", self.sources.len() + 1), url: url.to_string(), title: title.trim().to_string() };
        self.sources.push(src.clone());
        (src.id.clone(), Some(WireEvent::WebSource(src)))
    }

    /// Marca de cita para una URL (la registra si hace falta).
    pub fn cite(&mut self, url: &str, title: &str, out: &mut Vec<WireEvent>) -> String {
        let (id, ev) = self.register(url, title);
        out.extend(ev);
        format!("<citation>{id}</citation>")
    }

    /// Pasa los eventos de un trozo: el texto con enlaces de cita `([título](url))` (OpenAI y servidores
    /// compatibles citan así) sale con `<citation>wN</citation>` en su lugar.
    pub fn filter(&mut self, events: Vec<WireEvent>, out: &mut Vec<WireEvent>) {
        for ev in events {
            match ev {
                WireEvent::Text(t) => self.push_text(&t, out),
                other => {
                    // Antes de cerrar, lo retenido sale tal cual.
                    if matches!(other, WireEvent::Done | WireEvent::Stop(_)) {
                        self.flush(out);
                    }
                    out.push(other)
                }
            }
        }
    }

    fn push_text(&mut self, t: &str, out: &mut Vec<WireEvent>) {
        self.pending.push_str(t);
        let mut text = String::new();
        loop {
            let Some(i) = self.pending.find('(') else {
                // Los espacios del final esperan: puede venir un enlace de cita detrás.
                let all = std::mem::take(&mut self.pending);
                let keep = all.trim_end_matches(' ').len();
                text.push_str(&all[..keep]);
                self.pending = all[keep..].to_string();
                break;
            };
            text.push_str(&self.pending[..i]);
            self.pending.drain(..i);
            match link_at(&self.pending) {
                Link::Full(n, label, url) => {
                    self.pending.drain(..n);
                    let marker = self.cite(&url, &label, out);
                    // Sin espacio pegado a la cita: «texto. ([x](u))» → «texto.<citation>…»
                    while text.ends_with(' ') {
                        text.pop();
                    }
                    text.push_str(&marker);
                }
                Link::Partial => {
                    // Los espacios de antes esperan con el enlace (si lo es, se quitan).
                    let keep = text.trim_end_matches(' ').len();
                    let sp = text[keep..].to_string();
                    text.truncate(keep);
                    self.pending.insert_str(0, &sp);
                    break;
                }
                Link::No => {
                    text.push('(');
                    self.pending.drain(..1);
                }
            }
        }
        if !text.is_empty() {
            out.push(WireEvent::Text(text));
        }
    }

    /// Fin: lo retenido sale como texto.
    pub fn flush(&mut self, out: &mut Vec<WireEvent>) {
        if !self.pending.is_empty() {
            out.push(WireEvent::Text(std::mem::take(&mut self.pending)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(chunks: &[&str]) -> (String, Vec<WebSource>) {
        let mut c = WebCiter::default();
        let mut out = Vec::new();
        for ch in chunks {
            c.filter(vec![WireEvent::Text((*ch).to_string())], &mut out);
        }
        c.filter(vec![WireEvent::Done], &mut out);
        let mut text = String::new();
        let mut srcs = Vec::new();
        for e in out {
            match e {
                WireEvent::Text(t) => text.push_str(&t),
                WireEvent::WebSource(s) => srcs.push(s),
                _ => {}
            }
        }
        (text, srcs)
    }

    #[test]
    fn inline_links_become_citations() {
        let (t, s) = run(&["Llueve en Madrid. ([aemet", ".es](https://www.aemet.es/x?utm_source=openai)) Y (a veces) sol ", "([b.com](https://b.com/))."]);
        assert_eq!(t, "Llueve en Madrid.<citation>w1</citation> Y (a veces) sol<citation>w2</citation>.");
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].url, "https://www.aemet.es/x?utm_source=openai");
        assert_eq!(s[0].title, "aemet.es");
        // Paréntesis normales, enlaces sin doble paréntesis y texto a medias al final quedan igual.
        assert_eq!(run(&["(nota) [a](https://a.com) (", "["]).0, "(nota) [a](https://a.com) ([");
        assert_eq!(run(&["([x](ftp://y))"]).0, "([x](ftp://y))");
    }

    #[test]
    fn same_url_keeps_its_id() {
        let mut c = WebCiter::default();
        let (a, ev) = c.register("https://a.com/p", "A");
        assert!(ev.is_some());
        let (b, ev) = c.register("https://a.com/p?utm_source=openai", "");
        assert_eq!((a.as_str(), b.as_str()), ("w1", "w1"));
        assert!(ev.is_none());
    }

    #[test]
    fn support_per_provider() {
        assert_eq!(support(Provider::Anthropic, "claude-opus-5-5"), Support::Native);
        assert_eq!(support(Provider::Anthropic, "claude-3-haiku-20240307"), Support::Unsupported);
        assert_eq!(support(Provider::Anthropic, "claude-3-7-sonnet-20250219"), Support::Native);
        assert_eq!(anthropic_tool_type("claude-3-7-sonnet-20250219"), "web_search_20250305");
        assert_eq!(anthropic_tool_type("claude-sonnet-4-5-20250929"), "web_search_20250305");
        assert_eq!(anthropic_tool_type("claude-opus-4-6"), "web_search_20260318");
        assert_eq!(anthropic_tool_type("claude-fable-5-2"), "web_search_20260318");
        assert_eq!(support(Provider::OpenAi, "gpt-5.4-nano"), Support::Native);
        assert_eq!(support(Provider::OpenAi, "o3-mini"), Support::Unsupported);
        assert_eq!(support(Provider::Google, "gemini-2.0-flash"), Support::Native);
        assert_eq!(support(Provider::Custom, "llama"), Support::Compatible);
    }
}
