//! Documentos de contexto → mensajes, dentro de un presupuesto de tokens.
//!
//! Formato de Surf (visto en `ai_session_messages` del perfil): cada documento es un mensaje `user`
//! con `truncatable` e `is_context`, cuyo texto es un JSON con estas claves en este orden:
//! `{"id","content","type","title","author","source_url","page","description","created_at"}`.
//! `id` es `"1"`, `"2"`…, el número que el modelo pone en `<citation>`. `type` es el tipo de recurso
//! (`Link`, `Article`, `Note`…). `created_at` usa el `Display` de chrono (`… UTC`).
//!
//! El backend de Surf recupera por embeddings los fragmentos (`limit` 30) y manda cada uno como
//! documento. Aquí no hay embeddings: si todo cabe va entero; si no, se trocea y se eligen los trozos
//! más afines a la pregunta (BM25 sencillo), repartidos entre todos los documentos.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::citations::SourceRef;
use crate::prompts::ordered_json;
use crate::types::{ContentPart, Message};

/// Un documento (o un fragmento ya hecho) que se quiere dar al modelo.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ContextDoc {
    /// Recurso de Surf (`resources.id`).
    pub resource_id: String,
    /// Fila de `resource_text_content` si el texto viene de ahí; si no, se usa `resource_id`.
    pub uid: Option<String>,
    /// Tipo para el modelo: `Link`, `Article`, `Note`, `YouTube`, `PDF`…
    pub kind: String,
    pub title: Option<String>,
    pub author: Option<String>,
    pub source_url: Option<String>,
    /// Página (PDF).
    pub page: Option<u32>,
    pub description: Option<String>,
    /// Fecha ya formateada (`2026-12-15 10:20:30.123 UTC`).
    pub created_at: Option<String>,
    /// Segundo del vídeo donde empieza el fragmento (transcripciones).
    pub timestamp: Option<f64>,
    pub content: String,
}

/// Tipo de recurso a partir del `resource_type` MIME de Surf.
pub fn kind_for_resource_type(resource_type: &str) -> &'static str {
    let t = resource_type.to_ascii_lowercase();
    if t.contains("space.note") || t.ends_with("note") {
        "Note"
    } else if t.contains("article") {
        "Article"
    } else if t.contains("link") {
        "Link"
    } else if t.contains("youtube") || t.contains("video") {
        "YouTube"
    } else if t.contains("pdf") {
        "PDF"
    } else if t.starts_with("image/") {
        "Image"
    } else if t.contains("post") {
        "Post"
    } else if t.contains("chat-message") || t.contains("chat-thread") {
        "ChatMessage"
    } else if t.contains("document") {
        "Document"
    } else {
        "File"
    }
}

/// Opciones del empaquetado.
#[derive(Debug, Clone)]
pub struct PackOptions {
    /// Tokens disponibles para los documentos.
    pub budget_tokens: u32,
    /// Máximo de documentos/fragmentos (Surf: `limit` 30).
    pub limit: usize,
    /// Tamaño de fragmento en caracteres al trocear.
    pub chunk_chars: usize,
    /// Pregunta del usuario, para elegir fragmentos.
    pub query: String,
}

impl Default for PackOptions {
    fn default() -> Self {
        Self { budget_tokens: 24_000, limit: 30, chunk_chars: 2_000, query: String::new() }
    }
}

/// Resultado: mensajes de contexto y la lista de fuentes con sus `id`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PackedContext {
    pub messages: Vec<Message>,
    pub sources: Vec<SourceRef>,
    pub used_tokens: u32,
    /// Se recortó o se dejó fuera algo.
    pub truncated: bool,
    /// Documentos de entrada que no llegaron con ningún fragmento.
    pub dropped_docs: usize,
}

/// Estimación de tokens sin tokenizador: ~4 caracteres ASCII por token y 1 por carácter no ASCII
/// (pesimista con el español, justa con chino/japonés). Siempre por exceso.
pub fn estimate_tokens(text: &str) -> u32 {
    let mut ascii = 0u64;
    let mut other = 0u64;
    for c in text.chars() {
        if c.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
    }
    (ascii.div_ceil(4) + other).min(u32::MAX as u64) as u32
}

/// Tokens de un mensaje (imágenes ~1 600, lo que cuesta una captura grande).
pub fn message_tokens(m: &Message) -> u32 {
    let mut t = 4;
    for p in &m.content {
        t += match p {
            ContentPart::Text(s) => estimate_tokens(s),
            ContentPart::Image(_) => 1_600,
        };
    }
    t
}

fn opt(v: &Option<String>) -> Value {
    v.as_ref().map_or(Value::Null, |s| Value::String(s.clone()))
}

/// JSON del documento tal como lo manda Surf.
pub fn context_json(id: &str, doc: &ContextDoc, content: &str) -> String {
    ordered_json(&[
        ("id", Value::from(id)),
        ("content", Value::from(content)),
        ("type", Value::from(doc.kind.as_str())),
        ("title", opt(&doc.title)),
        ("author", opt(&doc.author)),
        ("source_url", opt(&doc.source_url)),
        ("page", doc.page.map_or(Value::Null, Value::from)),
        ("description", opt(&doc.description)),
        ("created_at", opt(&doc.created_at)),
    ])
}

/// Trocea por párrafos (y por frases si un párrafo no cabe) en piezas de hasta `max_chars`.
pub fn chunk_text(text: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(200);
    let mut chunks = Vec::new();
    let mut cur = String::new();
    let mut cur_len = 0usize;
    let push_piece = |piece: &str, cur: &mut String, cur_len: &mut usize, chunks: &mut Vec<String>| {
        let n = piece.chars().count();
        if *cur_len > 0 && *cur_len + n + 1 > max_chars {
            chunks.push(std::mem::take(cur).trim().to_string());
            *cur_len = 0;
        }
        if *cur_len > 0 {
            cur.push('\n');
            *cur_len += 1;
        }
        cur.push_str(piece);
        *cur_len += n;
    };
    for para in text.split('\n').map(str::trim_end).filter(|p| !p.trim().is_empty()) {
        if para.chars().count() <= max_chars {
            push_piece(para, &mut cur, &mut cur_len, &mut chunks);
            continue;
        }
        // Párrafo enorme: por frases y, si hace falta, a cuchillo.
        let mut sentence = String::new();
        for ch in para.chars() {
            sentence.push(ch);
            let len = sentence.chars().count();
            if (matches!(ch, '.' | '!' | '?' | '。') && len > 40) || len >= max_chars {
                push_piece(sentence.trim(), &mut cur, &mut cur_len, &mut chunks);
                sentence.clear();
            }
        }
        if !sentence.trim().is_empty() {
            push_piece(sentence.trim(), &mut cur, &mut cur_len, &mut chunks);
        }
    }
    if !cur.trim().is_empty() {
        chunks.push(cur.trim().to_string());
    }
    chunks
}

fn terms(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 2)
        .map(|w| w.to_lowercase())
        .collect()
}

/// Corta `text` para que quepa en `tokens` (por carácter, sin partir UTF-8).
fn cut_to_tokens(text: &str, tokens: u32) -> String {
    if estimate_tokens(text) <= tokens {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0u32;
    let mut ascii_run = 0u32;
    for c in text.chars() {
        let cost = if c.is_ascii() {
            ascii_run += 1;
            if ascii_run % 4 == 1 {
                1
            } else {
                0
            }
        } else {
            1
        };
        if used + cost > tokens {
            break;
        }
        used += cost;
        out.push(c);
    }
    out.push('…');
    out
}

struct Piece {
    doc: usize,
    order: usize,
    text: String,
    score: f64,
}

/// Empaqueta los documentos. Ver la documentación del módulo.
pub fn pack(docs: &[ContextDoc], opts: &PackOptions) -> PackedContext {
    let overhead = |d: &ContextDoc| estimate_tokens(&context_json("99", d, "")) + 4;
    let total: u64 = docs.iter().map(|d| (overhead(d) + estimate_tokens(&d.content)) as u64).sum();

    let mut pieces: Vec<Piece> = Vec::new();
    if total <= opts.budget_tokens as u64 && docs.len() <= opts.limit {
        for (i, d) in docs.iter().enumerate() {
            pieces.push(Piece { doc: i, order: 0, text: d.content.clone(), score: 0.0 });
        }
    } else {
        for (i, d) in docs.iter().enumerate() {
            for (j, c) in chunk_text(&d.content, opts.chunk_chars).into_iter().enumerate() {
                pieces.push(Piece { doc: i, order: j, text: c, score: 0.0 });
            }
            if d.content.trim().is_empty() {
                pieces.push(Piece { doc: i, order: 0, text: String::new(), score: 0.0 });
            }
        }
        score_pieces(&mut pieces, &opts.query);
    }

    // Orden de elección: puntuación (desc), y en empate, primero el principio de cada documento
    // repartiendo entre documentos (ronda).
    let mut idx: Vec<usize> = (0..pieces.len()).collect();
    idx.sort_by(|&a, &b| {
        let (pa, pb) = (&pieces[a], &pieces[b]);
        pb.score.partial_cmp(&pa.score).unwrap_or(std::cmp::Ordering::Equal).then(pa.order.cmp(&pb.order)).then(pa.doc.cmp(&pb.doc))
    });

    let mut chosen: Vec<(usize, String)> = Vec::new();
    let mut used = 0u32;
    let mut truncated = false;
    for i in idx {
        if chosen.len() >= opts.limit {
            truncated = true;
            break;
        }
        let p = &pieces[i];
        let cost = overhead(&docs[p.doc]) + estimate_tokens(&p.text);
        if used + cost <= opts.budget_tokens {
            used += cost;
            chosen.push((i, p.text.clone()));
        } else {
            truncated = true;
            let room = opts.budget_tokens.saturating_sub(used + overhead(&docs[p.doc]));
            // Un trozo parcial solo si merece la pena.
            if room >= 200 {
                let t = cut_to_tokens(&p.text, room.saturating_sub(1));
                used += overhead(&docs[p.doc]) + estimate_tokens(&t);
                chosen.push((i, t));
            }
        }
    }
    // Se presentan en el orden natural: documento, y dentro, fragmento.
    chosen.sort_by_key(|(i, _)| (pieces[*i].doc, pieces[*i].order));

    let mut out = PackedContext { used_tokens: used, truncated, ..PackedContext::default() };
    let mut seen_docs = HashSet::new();
    for (n, (i, text)) in chosen.into_iter().enumerate() {
        let d = &docs[pieces[i].doc];
        seen_docs.insert(pieces[i].doc);
        let id = (n + 1).to_string();
        out.messages.push(Message::context(context_json(&id, d, &text)));
        out.sources.push(SourceRef {
            id,
            uid: d.uid.clone().unwrap_or_else(|| d.resource_id.clone()),
            resource_id: d.resource_id.clone(),
            content: Some(text),
            timestamp: d.timestamp,
            url: d.source_url.clone(),
            page: d.page,
        });
    }
    out.dropped_docs = docs.len() - seen_docs.len();
    out
}

fn score_pieces(pieces: &mut [Piece], query: &str) {
    let q: Vec<String> = {
        let mut seen = HashSet::new();
        terms(query).into_iter().filter(|t| seen.insert(t.clone())).collect()
    };
    if q.is_empty() || pieces.is_empty() {
        return;
    }
    let docs_terms: Vec<Vec<String>> = pieces.iter().map(|p| terms(&p.text)).collect();
    let n = pieces.len() as f64;
    let avg = docs_terms.iter().map(|t| t.len()).sum::<usize>() as f64 / n;
    let mut df: HashMap<&str, usize> = HashMap::new();
    for t in &docs_terms {
        let set: HashSet<&str> = t.iter().map(String::as_str).collect();
        for w in set {
            *df.entry(w).or_default() += 1;
        }
    }
    let (k1, b) = (1.2, 0.75);
    for (p, t) in pieces.iter_mut().zip(&docs_terms) {
        let len = t.len() as f64;
        let mut tf: HashMap<&str, usize> = HashMap::new();
        for w in t {
            *tf.entry(w.as_str()).or_default() += 1;
        }
        let mut s = 0.0;
        for w in &q {
            let f = *tf.get(w.as_str()).unwrap_or(&0) as f64;
            if f == 0.0 {
                continue;
            }
            let d = *df.get(w.as_str()).unwrap_or(&0) as f64;
            let idf = ((n - d + 0.5) / (d + 0.5) + 1.0).ln();
            s += idf * f * (k1 + 1.0) / (f + k1 * (1.0 - b + b * len / avg.max(1.0)));
        }
        p.score = s;
    }
}

/// Recorta el historial para que todo quepa: quita primero los mensajes de contexto antiguos
/// (`truncatable`), después los turnos más viejos. Nunca quita los mensajes de sistema ni el último.
pub fn fit_history(messages: &mut Vec<Message>, budget_tokens: u32) -> bool {
    let total = |ms: &Vec<Message>| ms.iter().map(message_tokens).sum::<u32>();
    let mut changed = false;
    while total(messages) > budget_tokens {
        let last = messages.len().saturating_sub(1);
        let victim = messages
            .iter()
            .enumerate()
            .find(|(i, m)| *i < last && m.truncatable)
            .map(|(i, _)| i)
            .or_else(|| messages.iter().enumerate().find(|(i, m)| *i < last && m.role != crate::types::Role::System).map(|(i, _)| i));
        match victim {
            Some(i) => {
                messages.remove(i);
                changed = true;
            }
            None => break,
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(id: &str, content: &str) -> ContextDoc {
        ContextDoc {
            resource_id: id.into(),
            kind: "Article".into(),
            title: Some(format!("Título {id}")),
            source_url: Some(format!("https://example.com/{id}")),
            created_at: Some("2026-12-15 10:20:30.123456789 UTC".into()),
            content: content.into(),
            ..ContextDoc::default()
        }
    }

    #[test]
    fn json_matches_surf_order() {
        let j = context_json("1", &doc("r1", "hola"), "hola");
        assert_eq!(
            j,
            r#"{"id":"1","content":"hola","type":"Article","title":"Título r1","author":null,"source_url":"https://example.com/r1","page":null,"description":null,"created_at":"2026-12-15 10:20:30.123456789 UTC"}"#
        );
    }

    #[test]
    fn whole_docs_when_they_fit() {
        let p = pack(&[doc("a", "uno"), doc("b", "dos")], &PackOptions::default());
        assert_eq!(p.messages.len(), 2);
        assert!(!p.truncated);
        assert!(p.messages.iter().all(|m| m.is_context && m.truncatable));
        assert_eq!(p.sources[1].id, "2");
        assert_eq!(p.sources[1].resource_id, "b");
    }

    #[test]
    fn picks_relevant_chunks_under_budget() {
        let filler = "Lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor. ".repeat(30);
        let needle = "La receta de la paella valenciana lleva arroz, pollo, conejo y garrofó.";
        let big = format!("{filler}\n{filler}\n{needle}\n{filler}");
        let opts = PackOptions { budget_tokens: 900, chunk_chars: 1_000, query: "¿Qué lleva la paella valenciana?".into(), ..PackOptions::default() };
        let p = pack(&[doc("a", &big), doc("b", &filler)], &opts);
        assert!(p.truncated);
        assert!(p.used_tokens <= 900, "{}", p.used_tokens);
        assert!(p.messages.iter().any(|m| m.text_content().contains("garrofó")));
        assert_eq!(p.sources.iter().map(|s| s.id.clone()).collect::<Vec<_>>(), (1..=p.sources.len()).map(|i| i.to_string()).collect::<Vec<_>>());
    }

    #[test]
    fn chunking_and_tokens() {
        let c = chunk_text(&"palabra ".repeat(1000), 500);
        assert!(c.len() >= 8 && c.iter().all(|x| x.chars().count() <= 500));
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("ñ"), 1);
        let mut h = vec![Message::system("s"), Message::context("x".repeat(4000)), Message::user("a".repeat(400)), Message::user("última")];
        assert!(fit_history(&mut h, 200));
        assert_eq!(h.len(), 3);
        assert!(h.iter().all(|m| !m.is_context));
        assert_eq!(kind_for_resource_type("application/vnd.space.link"), "Link");
        assert_eq!(kind_for_resource_type("application/vnd.space.document.space-note"), "Note");
    }
}
