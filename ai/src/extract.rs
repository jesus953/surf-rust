//! Texto de las páginas para el chat: el JavaScript que el host inyecta en WebView2 y la
//! transcripción de YouTube.
//!
//! - [`page_script`]: devuelve el código para `ExecuteScript`. El resultado (JSON) se lee con
//!   [`parse_page_result`] y se convierte en documento de contexto con [`PageExtract::to_context_doc`].
//!   Forma del resultado: ver [`PageExtract`] (las claves de `data` son las de Surf: `content_plain`,
//!   `excerpt`, `site_name`…). Incluye Mozilla Readability 0.6.0 (Apache-2.0), la misma biblioteca que
//!   usa Surf.
//! - [`youtube`]: transcripciones como el parche 32 (cliente IOS/ANDROID → subtítulos `srv1`) y, para
//!   los vídeos con «no eres un bot», la variante dentro de la pestaña.

use serde::Deserialize;
use serde_json::Value;

use crate::context::ContextDoc;
use crate::error::{AiError, AiErrorKind};

const PAGE_TEMPLATE: &str = include_str!("../assets/extract/page-extract.js");
const READABILITY: &str = include_str!("../assets/extract/readability.js");
const READERABLE: &str = include_str!("../assets/extract/readability-readerable.js");
/// Pistas de subtítulos del vídeo abierto (síncrono). Resultado: [`youtube::PageTracks`].
pub const YOUTUBE_TRACKS_JS: &str = include_str!("../assets/extract/youtube-tracks.js");
const YOUTUBE_POST_TEMPLATE: &str = include_str!("../assets/extract/youtube-transcript-post.js");

/// Opciones del script de extracción.
#[derive(Debug, Clone, Copy)]
pub struct ExtractOptions {
    /// Incluir `content_html` (más grande; Surf lo guarda en el recurso).
    pub include_html: bool,
    /// Máximo de caracteres de `content_plain` (0 = sin límite).
    pub max_chars: usize,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self { include_html: false, max_chars: 400_000 }
    }
}

/// Código para `ExecuteScript`: una expresión que devuelve el objeto descrito en [`PageExtract`].
pub fn page_script(opts: &ExtractOptions) -> String {
    let readability = format!("{READABILITY}\n{READERABLE}\n");
    let o = serde_json::json!({"includeHtml": opts.include_html, "maxChars": opts.max_chars});
    PAGE_TEMPLATE
        .replacen("/*__SURF_READABILITY__*/", &readability, 1)
        .replacen("/*__SURF_OPTS__*/ { includeHtml: false, maxChars: 400000 }", &o.to_string(), 1)
}

/// Qué se reconoció.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageKind {
    /// Readability encontró un artículo (`ARTICLE` en Surf).
    Article,
    /// Página normal: el texto visible (`LINK`).
    Link,
    /// Vídeo de YouTube (la transcripción va aparte).
    Youtube,
}

/// `data`: el recurso tal como lo arma Surf.
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default)]
pub struct ResourceData {
    pub title: Option<String>,
    pub url: Option<String>,
    pub date_published: Option<String>,
    pub date_updated: Option<String>,
    pub site_name: Option<String>,
    pub site_icon: Option<String>,
    pub author: Option<String>,
    pub excerpt: Option<String>,
    pub content_plain: String,
    pub content_html: Option<String>,
    pub word_count: Option<u64>,
    pub lang: Option<String>,
    pub direction: Option<String>,
    pub images: Vec<String>,
}

/// Metadatos de `<meta>` (`extractMetadataFromDocument`).
#[derive(Debug, Clone, PartialEq, Deserialize, Default)]
#[serde(default)]
pub struct PageMetadata {
    pub title: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    pub icon: Option<String>,
    pub language: Option<String>,
    pub author: Option<String>,
    pub date_published: Option<String>,
    pub date_modified: Option<String>,
    pub provider: Option<String>,
    #[serde(rename = "type")]
    pub og_type: Option<String>,
    pub keywords: Vec<String>,
}

/// Datos del vídeo si la página es de YouTube.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct YoutubeInfo {
    pub video_id: String,
    pub title: Option<String>,
    pub channel: Option<String>,
    pub length_seconds: Option<f64>,
    pub description: Option<String>,
}

/// Resultado de [`page_script`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PageExtract {
    pub version: u32,
    pub kind: PageKind,
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub lang: Option<String>,
    /// Texto seleccionado en ese momento.
    #[serde(default)]
    pub selection: String,
    #[serde(default)]
    pub readerable: bool,
    /// `content_plain` se cortó en `max_chars`.
    #[serde(default)]
    pub truncated: bool,
    pub data: ResourceData,
    #[serde(default)]
    pub metadata: PageMetadata,
    #[serde(default)]
    pub youtube: Option<YoutubeInfo>,
}

/// Lee el resultado de `ExecuteScript` (acepta el objeto o un JSON doblemente codificado).
pub fn parse_page_result(json: &str) -> Result<PageExtract, AiError> {
    let bad = |e: String| AiError::new(AiErrorKind::Protocol, format!("extracción de página: {e}"));
    let mut v: Value = serde_json::from_str(json).map_err(|e| bad(e.to_string()))?;
    if let Value::String(inner) = &v {
        v = serde_json::from_str(inner).map_err(|e| bad(e.to_string()))?;
    }
    if v.is_null() {
        return Err(bad("la página no devolvió nada".into()));
    }
    serde_json::from_value(v).map_err(|e| bad(e.to_string()))
}

impl PageExtract {
    /// Documento de contexto como lo daría Surf (`Article` o `Link`).
    pub fn to_context_doc(&self, resource_id: &str, created_at: Option<String>) -> ContextDoc {
        let kind = match self.kind {
            PageKind::Article => "Article",
            PageKind::Link => "Link",
            PageKind::Youtube => "YouTube",
        };
        ContextDoc {
            resource_id: resource_id.to_string(),
            uid: None,
            kind: kind.to_string(),
            title: self.data.title.clone().or_else(|| Some(self.title.clone()).filter(|t| !t.is_empty())),
            author: self.data.author.clone(),
            source_url: Some(self.data.url.clone().unwrap_or_else(|| self.url.clone())),
            page: None,
            description: self.data.excerpt.clone(),
            created_at,
            timestamp: None,
            content: self.data.content_plain.clone(),
        }
    }
}

pub mod youtube {
    //! Transcripciones de YouTube como el parche 32: se pregunta al reproductor como cliente IOS y,
    //! si no, ANDROID; se elige la pista (manual en el idioma preferido → manual → automática) y se
    //! descarga en el formato antiguo `srv1` (`<transcript><text start dur>`), el que leía Surf.

    use std::time::Duration;

    use serde::Deserialize;
    use serde_json::{json, Value};

    use super::YOUTUBE_POST_TEMPLATE;
    use crate::context::ContextDoc;
    use crate::error::{AiError, AiErrorKind};
    use crate::http::{self, CancelToken, Request, Timeouts, Url};

    const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

    /// Id del vídeo de una URL (`watch?v=`, `youtu.be/`, `/shorts/`, `/embed/`, `/live/`).
    pub fn video_id(url: &str) -> Option<String> {
        let u = Url::parse(url).ok()?;
        let host = u.host.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("music.");
        let (path, query) = u.path.split_once('?').unwrap_or((u.path.as_str(), ""));
        let valid = |id: &str| (id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| id.to_string());
        if host == "youtu.be" {
            return valid(path.trim_start_matches('/').split('/').next()?);
        }
        if host != "youtube.com" && host != "youtube-nocookie.com" {
            return None;
        }
        if path == "/watch" {
            return query.split('&').find_map(|kv| kv.strip_prefix("v=")).and_then(valid);
        }
        for prefix in ["/shorts/", "/embed/", "/live/", "/v/"] {
            if let Some(rest) = path.strip_prefix(prefix) {
                return valid(rest.split('/').next()?);
            }
        }
        None
    }

    /// Pista de subtítulos.
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct CaptionTrack {
        pub base_url: String,
        #[serde(default)]
        pub language_code: String,
        /// `asr` = automática.
        #[serde(default)]
        pub kind: Option<String>,
        #[serde(default)]
        pub name: Option<String>,
    }

    impl CaptionTrack {
        pub fn is_auto(&self) -> bool {
            self.kind.as_deref() == Some("asr")
        }
    }

    /// Resultado de `YOUTUBE_TRACKS_JS`.
    #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
    pub struct PageTracks {
        pub video_id: String,
        pub tracks: Vec<CaptionTrack>,
    }

    /// Pistas de la respuesta de `youtubei/v1/player`.
    pub fn tracks_from_player(player: &Value) -> Vec<CaptionTrack> {
        let list = player
            .pointer("/captions/playerCaptionsTracklistRenderer/captionTracks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        list.iter()
            .filter_map(|t| {
                let base_url = t.get("baseUrl")?.as_str()?.to_string();
                let name = t
                    .pointer("/name/simpleText")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        t.pointer("/name/runs").and_then(Value::as_array).map(|r| r.iter().filter_map(|x| x.get("text")?.as_str()).collect())
                    });
                Some(CaptionTrack {
                    base_url,
                    language_code: t.get("languageCode").and_then(Value::as_str).unwrap_or("").to_string(),
                    kind: t.get("kind").and_then(Value::as_str).map(str::to_string),
                    name,
                })
            })
            .collect()
    }

    /// Elige la pista: manual en el primer idioma preferido que haya → primera manual → automática.
    pub fn pick_track<'a>(tracks: &'a [CaptionTrack], preferred_langs: &[String]) -> Option<&'a CaptionTrack> {
        let manual: Vec<&CaptionTrack> = tracks.iter().filter(|t| !t.is_auto()).collect();
        for lang in preferred_langs {
            if let Some(t) = manual.iter().find(|t| t.language_code.starts_with(lang.as_str())) {
                return Some(t);
            }
        }
        manual.first().copied().or_else(|| tracks.iter().find(|t| t.is_auto())).or_else(|| tracks.first())
    }

    /// URL de la pista en formato `srv1`.
    pub fn srv1_url(base_url: &str) -> String {
        let mut parts: Vec<&str> = base_url.split('&').filter(|p| !p.starts_with("fmt=")).collect();
        parts.push("fmt=srv1");
        parts.join("&")
    }

    /// Una línea de la transcripción.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Segment {
        pub start: f64,
        pub duration: f64,
        pub text: String,
    }

    /// Transcripción completa.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Transcript {
        pub video_id: String,
        pub language_code: String,
        pub auto_generated: bool,
        pub segments: Vec<Segment>,
    }

    fn unescape(s: &str) -> String {
        // Las entidades pueden venir dobles (`&amp;#39;`).
        let mut out = s.to_string();
        for _ in 0..2 {
            out = out
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace("&apos;", "'")
                .replace("&nbsp;", " ")
                .replace("&amp;", "&");
        }
        out
    }

    fn attr(tag: &str, name: &str) -> Option<f64> {
        let key = format!("{name}=\"");
        let a = tag.find(&key)? + key.len();
        let b = tag[a..].find('"')? + a;
        tag[a..b].parse().ok()
    }

    /// Lee el XML `srv1`.
    pub fn parse_srv1(xml: &str) -> Vec<Segment> {
        let mut out = Vec::new();
        let mut rest = xml;
        while let Some(a) = rest.find("<text") {
            let after = &rest[a..];
            let Some(gt) = after.find('>') else { break };
            let tag = &after[..gt];
            if tag.ends_with('/') {
                rest = &after[gt + 1..];
                continue;
            }
            let Some(end) = after[gt + 1..].find("</text>") else { break };
            let raw = &after[gt + 1..gt + 1 + end];
            // Quita etiquetas internas (<font>…) tras desescapar.
            let text = unescape(raw);
            let mut clean = String::new();
            let mut in_tag = false;
            for c in text.chars() {
                match c {
                    '<' => in_tag = true,
                    '>' if in_tag => in_tag = false,
                    _ if !in_tag => clean.push(if c == '\n' { ' ' } else { c }),
                    _ => {}
                }
            }
            let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
            if !clean.is_empty() {
                out.push(Segment { start: attr(tag, "start").unwrap_or(0.0), duration: attr(tag, "dur").unwrap_or(0.0), text: clean });
            }
            rest = &after[gt + 1 + end + "</text>".len()..];
        }
        out
    }

    fn clock(secs: f64) -> String {
        let s = secs.max(0.0) as u64;
        if s >= 3600 {
            format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
        } else {
            format!("{}:{:02}", s / 60, s % 60)
        }
    }

    impl Transcript {
        /// Texto corrido.
        pub fn to_text(&self) -> String {
            self.segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ")
        }

        /// Texto con marcas de tiempo `[m:ss]` cada ~`every_secs`.
        pub fn to_text_with_times(&self, every_secs: f64) -> String {
            let mut out = String::new();
            let mut next = 0.0;
            for s in &self.segments {
                if s.start >= next {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&format!("[{}] ", clock(s.start)));
                    next = s.start + every_secs.max(1.0);
                } else {
                    out.push(' ');
                }
                out.push_str(&s.text);
            }
            out
        }

        /// Fragmentos de ~`chunk_secs` segundos como documentos de contexto, cada uno con su
        /// `timestamp` (las citas de Surf a vídeos llevan el segundo).
        pub fn to_context_docs(&self, resource_id: &str, title: Option<&str>, url: &str, chunk_secs: f64) -> Vec<ContextDoc> {
            let mut out = Vec::new();
            let mut cur = String::new();
            let mut start = None;
            let flush = |cur: &mut String, start: &mut Option<f64>, out: &mut Vec<ContextDoc>| {
                if let Some(s) = start.take() {
                    out.push(ContextDoc {
                        resource_id: resource_id.to_string(),
                        uid: Some(format!("{resource_id}@{}", s as u64)),
                        kind: "YouTube".into(),
                        title: title.map(str::to_string),
                        source_url: Some(url.to_string()),
                        timestamp: Some(s),
                        content: std::mem::take(cur),
                        ..ContextDoc::default()
                    });
                }
            };
            for seg in &self.segments {
                if let Some(s) = start {
                    if seg.start - s >= chunk_secs {
                        flush(&mut cur, &mut start, &mut out);
                    }
                }
                if start.is_none() {
                    start = Some(seg.start);
                } else {
                    cur.push(' ');
                }
                cur.push_str(&seg.text);
            }
            flush(&mut cur, &mut start, &mut out);
            out
        }
    }

    /// Opciones de [`fetch_transcript`].
    #[derive(Debug, Clone)]
    pub struct YoutubeOptions {
        /// `https://www.youtube.com` (las pruebas usan un servidor local).
        pub base_url: String,
        pub preferred_langs: Vec<String>,
        /// `hl`/`gl` del cliente.
        pub hl: String,
        pub gl: String,
        pub timeout: Duration,
    }

    impl Default for YoutubeOptions {
        fn default() -> Self {
            Self {
                base_url: "https://www.youtube.com".into(),
                preferred_langs: vec!["es".into()],
                hl: "es".into(),
                gl: "ES".into(),
                timeout: Duration::from_secs(20),
            }
        }
    }

    fn clients() -> [Value; 2] {
        [
            json!({"clientName": "IOS", "clientVersion": "20.10.4", "deviceMake": "Apple", "deviceModel": "iPhone16,2", "osName": "iPhone", "osVersion": "18.3.2"}),
            json!({"clientName": "ANDROID", "clientVersion": "20.10.38", "androidSdkVersion": 30}),
        ]
    }

    fn request(method: &str, url: &str, body: &[u8], opts: &YoutubeOptions, cancel: &CancelToken) -> Result<(u16, String), AiError> {
        let u = Url::parse(url)?;
        let mut headers = vec![("User-Agent", UA.to_string())];
        if method == "POST" {
            headers.push(("Content-Type", "application/json".to_string()));
        }
        let mut r = http::send(&Request { method, url: &u, headers, body }, Timeouts { connect: opts.timeout, idle: opts.timeout }, cancel)?;
        let raw = r.read_all(8 * 1024 * 1024)?;
        Ok((r.status, String::from_utf8_lossy(&raw).into_owned()))
    }

    /// Pide la transcripción (bloqueante). Error `BadRequest` si el vídeo no tiene
    /// subtítulos accesibles (incluido el caso «no eres un bot»: usa entonces
    /// [`transcript_post_script`] en la pestaña del vídeo).
    pub fn fetch_transcript(video_id: &str, opts: &YoutubeOptions, cancel: &CancelToken) -> Result<Transcript, AiError> {
        let base = opts.base_url.trim_end_matches('/');
        let player_url = format!("{base}/youtubei/v1/player?prettyPrint=false");
        let mut last = AiError::new(AiErrorKind::BadRequest, "el vídeo no tiene subtítulos accesibles");
        for client in clients() {
            let mut c = client.clone();
            if let Some(o) = c.as_object_mut() {
                o.insert("hl".into(), Value::from(opts.hl.clone()));
                o.insert("gl".into(), Value::from(opts.gl.clone()));
            }
            let body = json!({"context": {"client": c}, "videoId": video_id}).to_string();
            let (status, text) = match request("POST", &player_url, body.as_bytes(), opts, cancel) {
                Ok(r) => r,
                Err(e) if e.is_cancelled() => return Err(e),
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            if status != 200 {
                last = AiError::new(AiErrorKind::Server, format!("player {status}"));
                continue;
            }
            let Ok(player) = serde_json::from_str::<Value>(&text) else { continue };
            let tracks = tracks_from_player(&player);
            let Some(track) = pick_track(&tracks, &opts.preferred_langs) else {
                let st = player.pointer("/playabilityStatus/status").and_then(Value::as_str).unwrap_or("?");
                last = AiError::new(AiErrorKind::BadRequest, format!("sin subtítulos ({st})"));
                continue;
            };
            let (st, xml) = match request("GET", &srv1_url(&track.base_url), b"", opts, cancel) {
                Ok(r) => r,
                Err(e) if e.is_cancelled() => return Err(e),
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            let segments = parse_srv1(&xml);
            if st == 200 && !segments.is_empty() {
                return Ok(Transcript {
                    video_id: video_id.to_string(),
                    language_code: track.language_code.clone(),
                    auto_generated: track.is_auto(),
                    segments,
                });
            }
        }
        Err(last)
    }

    /// Script asíncrono para la pestaña del vídeo: pide la transcripción con la sesión del usuario y
    /// la manda con `chrome.webview.postMessage` (ver [`parse_post_message`]).
    pub fn transcript_post_script(request_id: u64, preferred_langs: &[String]) -> String {
        YOUTUBE_POST_TEMPLATE
            .replacen("/*__SURF_REQUEST__*/ 0", &request_id.to_string(), 1)
            .replacen("/*__SURF_LANGS__*/ [\"es\"]", &Value::from(preferred_langs.to_vec()).to_string(), 1)
    }

    /// Mensaje de [`transcript_post_script`]. `None` si el mensaje no es suyo.
    pub fn parse_post_message(json: &str) -> Option<(u64, Result<Transcript, AiError>)> {
        let v: Value = serde_json::from_str(json).ok()?;
        let v = match v {
            Value::String(s) => serde_json::from_str(&s).ok()?,
            v => v,
        };
        if v.get("surf").and_then(Value::as_str) != Some("yt-transcript") {
            return None;
        }
        let id = v.get("request").and_then(Value::as_u64)?;
        if v.get("ok").and_then(Value::as_bool) != Some(true) {
            let e = v.get("error").and_then(Value::as_str).unwrap_or("error");
            return Some((id, Err(AiError::new(AiErrorKind::BadRequest, e.to_string()))));
        }
        let segments = parse_srv1(v.get("xml").and_then(Value::as_str).unwrap_or(""));
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Some((
            id,
            Ok(Transcript {
                video_id: s("video_id"),
                language_code: s("language_code"),
                auto_generated: v.get("kind").and_then(Value::as_str) == Some("asr"),
                segments,
            }),
        ))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn ids() {
            for u in [
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=10",
                "https://youtu.be/dQw4w9WgXcQ?si=x",
                "https://m.youtube.com/shorts/dQw4w9WgXcQ",
                "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
            ] {
                assert_eq!(video_id(u).as_deref(), Some("dQw4w9WgXcQ"), "{u}");
            }
            assert_eq!(video_id("https://example.com/watch?v=dQw4w9WgXcQ"), None);
            assert_eq!(video_id("https://www.youtube.com/watch?v=short"), None);
        }

        #[test]
        fn srv1_and_tracks() {
            let xml = r#"<?xml version="1.0" encoding="utf-8" ?><transcript><text start="0.5" dur="2.1">Hola &amp;amp; adi&amp;#39;os</text><text start="3" dur="1">línea
dos</text><text start="4" dur="1"/></transcript>"#;
            let s = parse_srv1(xml);
            assert_eq!(s.len(), 2);
            assert_eq!(s[0], Segment { start: 0.5, duration: 2.1, text: "Hola & adi'os".into() });
            assert_eq!(s[1].text, "línea dos");
            let t = Transcript { video_id: "v".into(), language_code: "es".into(), auto_generated: false, segments: s };
            assert_eq!(t.to_text_with_times(30.0), "[0:00] Hola & adi'os línea dos");
            let docs = t.to_context_docs("r", Some("Vídeo"), "https://youtu.be/v", 2.0);
            assert_eq!(docs.len(), 2);
            assert_eq!(docs[1].timestamp, Some(3.0));
            let tracks = vec![
                CaptionTrack { base_url: "a".into(), language_code: "en".into(), kind: Some("asr".into()), name: None },
                CaptionTrack { base_url: "b".into(), language_code: "en".into(), kind: None, name: None },
                CaptionTrack { base_url: "c".into(), language_code: "es-419".into(), kind: None, name: None },
            ];
            assert_eq!(pick_track(&tracks, &["es".into()]).map(|t| t.base_url.as_str()), Some("c"));
            assert_eq!(pick_track(&tracks, &["de".into()]).map(|t| t.base_url.as_str()), Some("b"));
            assert_eq!(srv1_url("https://y/api/timedtext?v=1&fmt=json3&lang=es"), "https://y/api/timedtext?v=1&lang=es&fmt=srv1");
            let script = transcript_post_script(7, &["es".into(), "en".into()]);
            assert!(script.contains("var REQUEST = 7;") && script.contains(r#"var LANGS = ["es","en"];"#));
            let msg = r#"{"surf":"yt-transcript","request":7,"ok":true,"video_id":"v","language_code":"es","kind":null,"xml":"<transcript><text start=\"1\" dur=\"1\">a</text></transcript>"}"#;
            let (id, t) = parse_post_message(msg).expect("mensaje");
            assert_eq!((id, t.map(|t| t.segments.len()).ok()), (7, Some(1)));
            assert!(parse_post_message(r#"{"other":1}"#).is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_is_assembled() {
        let s = page_script(&ExtractOptions { include_html: true, max_chars: 1000 });
        assert!(s.contains("function Readability(doc, options)"));
        assert!(s.contains("function isProbablyReaderable("));
        assert!(s.contains(r#"var OPTS = {"includeHtml":true,"maxChars":1000};"#), "opciones");
        assert!(!s.contains("__SURF_READABILITY__") && !s.contains("__SURF_OPTS__"));
    }

    #[test]
    fn parses_result() {
        let obj = r#"{"version":1,"kind":"article","url":"https://e.com/a","title":"T","lang":"es","selection":"","readerable":true,"truncated":false,
            "data":{"title":"Artículo","url":"https://e.com/a","content_plain":"Texto","excerpt":"Resumen","images":[],"stats":{"views":null}},
            "metadata":{"title":"T","keywords":["x"],"type":"article"},"youtube":null}"#;
        let p = parse_page_result(obj).expect("objeto");
        assert_eq!(p.kind, PageKind::Article);
        assert_eq!(p.metadata.og_type.as_deref(), Some("article"));
        let doubled = serde_json::to_string(obj).expect("json");
        assert_eq!(parse_page_result(&doubled).expect("doble"), p);
        let d = p.to_context_doc("res1", None);
        assert_eq!((d.kind.as_str(), d.title.as_deref(), d.description.as_deref()), ("Article", Some("Artículo"), Some("Resumen")));
        assert!(parse_page_result("null").is_err());
    }
}
