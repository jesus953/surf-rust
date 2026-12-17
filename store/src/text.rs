//! Texto: troceado del contenido como lo hace el backend de Surf y extracción de texto plano de HTML.

use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

/// Tamaño máximo (en bytes) de cada trozo de `resource_text_content`, como en Surf.
pub const CHUNK_MAX_SIZE: usize = 2000;
/// Frases que se repiten entre un trozo y el siguiente, como en Surf.
pub const CHUNK_OVERLAP_SENTENCES: usize = 1;

/// Normaliza un trozo igual que `ContentChunker::normalize` del backend: Unicode NFC, sin caracteres de
/// control (saltos de línea incluidos) y con las entidades HTML decodificadas.
pub fn normalize_chunk(content: &str) -> String {
    let sanitized: String = content.nfc().filter(|ch| !ch.is_control()).collect();
    html_escape::decode_html_entities(&sanitized).to_string()
}

/// Trocea un texto en frases (UAX #29) agrupadas hasta `max_chunk_size` bytes, repitiendo las últimas
/// `overlap_sentences` frases en el trozo siguiente. Réplica de `ContentChunker::chunk` del backend de Surf.
/// Un texto vacío no produce ningún trozo; una sola frase más larga que el máximo queda en un trozo propio.
pub fn chunk_text(content: &str, max_chunk_size: usize, overlap_sentences: usize) -> Vec<String> {
    let sentences: Vec<&str> = content.unicode_sentences().collect();
    let mut chunks: Vec<String> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut current_length = 0usize;

    for (i, &sentence) in sentences.iter().enumerate() {
        if current_length + sentence.len() > max_chunk_size && !current.is_empty() {
            chunks.push(normalize_chunk(&current.join(" ")));
            let overlap_start = current.len().saturating_sub(overlap_sentences);
            current = current[overlap_start..].to_vec();
            current_length = current.iter().map(|s| s.len() + 1).sum();
        }
        current.push(sentence);
        current_length += sentence.len() + 1;
        if i == sentences.len() - 1 {
            chunks.push(normalize_chunk(&current.join(" ")));
        }
    }
    chunks
}

/// Trocea con los parámetros de Surf (2000 bytes, 1 frase de solape).
pub fn chunk_like_surf(content: &str) -> Vec<String> {
    chunk_text(content, CHUNK_MAX_SIZE, CHUNK_OVERLAP_SENTENCES)
}

/// Texto plano de un HTML de nota: quita las etiquetas, separa los bloques con saltos de línea, decodifica las
/// entidades y compacta los espacios. Pensado para resúmenes y vistas previas, no para guardarlo en la base de datos.
pub fn html_to_text(html: &str) -> String {
    const BLOCKS: &[&str] = &[
        "p", "div", "br", "li", "ul", "ol", "h1", "h2", "h3", "h4", "h5", "h6", "tr", "table",
        "blockquote", "pre", "hr", "section", "article", "output", "generation",
    ];
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after = &rest[lt + 1..];
        // Comentarios.
        if let Some(body) = after.strip_prefix("!--") {
            match body.find("-->") {
                Some(end) => {
                    rest = &body[end + 3..];
                    continue;
                }
                None => {
                    rest = "";
                    break;
                }
            }
        }
        let Some(gt) = after.find('>') else {
            // «<» suelto: se queda como texto.
            out.push('<');
            rest = after;
            continue;
        };
        let tag = &after[..gt];
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        rest = &after[gt + 1..];
        if name == "script" || name == "style" {
            if !tag.starts_with('/') {
                let close = format!("</{name}");
                let lower = rest.to_ascii_lowercase();
                match lower.find(&close) {
                    Some(pos) => {
                        let tail = &rest[pos..];
                        rest = match tail.find('>') {
                            Some(e) => &tail[e + 1..],
                            None => "",
                        };
                    }
                    None => rest = "",
                }
            }
            continue;
        }
        if BLOCKS.contains(&name.as_str()) {
            out.push('\n');
        } else if name == "td" || name == "th" {
            out.push(' ');
        }
    }
    out.push_str(rest);
    let decoded = html_escape::decode_html_entities(&out);

    // Compacta: espacios seguidos → uno; líneas en blanco fuera.
    let mut result = String::with_capacity(decoded.len());
    for line in decoded.lines() {
        let mut compact = String::new();
        for word in line.split_whitespace() {
            if !compact.is_empty() {
                compact.push(' ');
            }
            compact.push_str(word);
        }
        if !compact.is_empty() {
            if !result.is_empty() {
                result.push('\n');
            }
            result.push_str(&compact);
        }
    }
    result
}

/// `true` si el HTML de una nota está vacío para Surf (nada o solo `<p></p>`).
pub fn note_html_is_empty(html: &str) -> bool {
    let t = html.trim();
    t.is_empty() || t == "<p></p>"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trocea() {
        assert!(chunk_like_surf("").is_empty());
        let one = chunk_like_surf("<p>Hola mundo.</p>");
        assert_eq!(one, vec!["<p>Hola mundo.</p>".to_string()]);
        let long = "Una frase corta. ".repeat(400);
        let chunks = chunk_like_surf(&long);
        assert!(chunks.len() > 2);
        assert!(chunks.iter().all(|c| c.len() <= CHUNK_MAX_SIZE + 40));
        // Solape de una frase.
        assert!(chunks[1].starts_with("Una frase corta."));
        assert_eq!(normalize_chunk("a\nb &amp; c"), "ab & c");
    }

    #[test]
    fn texto_plano() {
        let html = "<h1>Título</h1><p>Uno &amp; <strong>dos</strong></p><ul><li>a</li><li>b</li></ul><script>x<y</script><p></p>";
        assert_eq!(html_to_text(html), "Título\nUno & dos\na\nb");
        assert!(note_html_is_empty(" <p></p> "));
        assert!(!note_html_is_empty("<p>x</p>"));
        assert_eq!(html_to_text("2 < 3"), "2 < 3");
    }
}
