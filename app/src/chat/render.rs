//! Respuesta de la IA → HTML de la nota, como `Fwe` del bundle de Surf (`index-61d50517.js`): las citas
//! `<citation>N</citation>` pasan a `<citation data-id data-info>` con `data-info = encodeURIComponent(JSON{id, source,
//! renderID})`, y el resto (Markdown) a HTML. Aquí el HTML que escriba el modelo NO pasa: se escapa (en Surf lo filtraba
//! el esquema del editor; además el editor lo vuelve a filtrar).
//!
//! También: los textos del indicador de carga de Surf, el bloque `<generation>` final y el parcheo del fichero de la nota
//! cuando la respuesta termina con el editor mirando otra nota.
use pulldown_cmark::{html, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};
use serde_json::{json, Value};
use surf_ai::citations::{parse_directives, segments, CitationKind, Directive, Segment, SourceRef};

/// Indicador mientras se prepara la respuesta (`bT`, `Bwe`).
pub const LOADING_INITIAL: [&str; 11] = [
    "Analysing your context…",
    "Getting to the essence…",
    "Surfing the data…",
    "Unpacking details…",
    "Summoning the goodies…",
    "Charging the knowledge battery…",
    "Gathering bits of brilliance…",
    "Preparing the magic…",
    "Crafting the wisdom…",
    "Cooking up the insights…",
    "Brewing the brilliance…",
];
/// Indicador cuando ya llega texto (`mT`, `Uwe`).
pub const LOADING_WRITING: [&str; 9] =
    ["Writing…", "Composing…", "Gathering thoughts…", "Crafting the words…", "Weaving the wisdom…", "Spinning the story…", "Painting the picture…", "Sculpting the text…", "Inking the ideas…"];

/// Uno al azar (Surf: `Math.random()`), sin dependencias: con la hora.
pub fn pick(list: &[&'static str]) -> &'static str {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as usize).unwrap_or(0);
    crate::i18n::en(list[(n / 1000) % list.len()])
}

/// `encodeURIComponent` de JavaScript.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        let keep = b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b);
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) fn attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(crate) fn text_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// La fuente como la ve el editor de Surf tras `gpe`: con `render_id` y `all_chunk_ids`. Sin `content` (no se guarda
/// el texto del fragmento dentro de la nota).
pub fn source_json(s: &SourceRef, index: usize) -> Value {
    json!({
        "id": s.id,
        "uid": s.uid,
        "resource_id": s.resource_id,
        "metadata": { "timestamp": s.timestamp, "url": s.url, "page": s.page },
        "render_id": (index + 1).to_string(),
        "all_chunk_ids": [s.id],
    })
}

/// `<citation>` de la nota para la cita `id` (`mpe`: `{id, source, renderID}`).
pub fn citation_html(id: &str, sources: &[SourceRef]) -> String {
    let found = sources.iter().position(|s| s.id == id);
    let (source, render) = match found {
        Some(i) => (source_json(&sources[i], i), (i + 1).to_string()),
        None => (Value::Null, String::new()),
    };
    let mut info = serde_json::Map::new();
    info.insert("id".into(), Value::from(id));
    if !source.is_null() {
        info.insert("source".into(), source);
    }
    info.insert("renderID".into(), Value::from(render.clone()));
    let enc = encode_uri_component(&Value::Object(info).to_string());
    // Fuentes web (`wN`, búsqueda del proveedor): se ve su número, como las demás.
    let shown = if id.starts_with('w') && !render.is_empty() { render.as_str() } else { id };
    format!("<citation data-id=\"{}\" data-info=\"{}\">{}</citation>", attr(id), enc, text_escape(shown))
}

// Marcas de uso privado: sustituyen a las citas y directivas mientras pasa el Markdown.
const MARK_OPEN: char = '\u{F8F0}';
const MARK_CLOSE: char = '\u{F8F1}';

/// Texto ya limpio de la respuesta (`AnswerStream::display_text`) → HTML para `<output>`.
pub fn answer_html(display_text: &str, sources: &[SourceRef]) -> String {
    let mut pieces: Vec<String> = Vec::new();
    let mut md = String::with_capacity(display_text.len());
    for seg in segments(display_text, sources) {
        match seg {
            Segment::Text(t) => md.push_str(&t.replace([MARK_OPEN, MARK_CLOSE], "")),
            // Las citas de imagen de Surf no tienen número: se omiten.
            Segment::Citation { kind: CitationKind::Image, .. } => {}
            Segment::Citation { id, .. } if id.is_empty() => {}
            Segment::Citation { id, .. } => {
                md.push(MARK_OPEN);
                md.push_str(&pieces.len().to_string());
                md.push(MARK_CLOSE);
                pieces.push(citation_html(&id, sources));
            }
        }
    }
    // Directivas del chat de notas (`:::surflet{…}`, `:::websearch{…}`) → nodos de Surf en su propia línea.
    let mut lines = Vec::new();
    for line in md.lines() {
        let t = line.trim();
        if t.starts_with(":::") {
            if let Some(d) = parse_directives(t).into_iter().next() {
                let html = match d {
                    Directive::Surflet { name, prompt, resource_id } => {
                        let rid = resource_id.map(|r| format!(" data-resource-id=\"{}\"", attr(&r))).unwrap_or_default();
                        format!("<surflet{rid} data-prompt=\"{}\" data-done=\"false\" data-name=\"{}\"></surflet>", attr(&prompt), attr(&name))
                    }
                    Directive::WebSearch { query } => format!("<websearch data-query=\"{}\"></websearch>", attr(&query)),
                };
                lines.push(String::new());
                lines.push(format!("{MARK_OPEN}{}{MARK_CLOSE}", pieces.len()));
                lines.push(String::new());
                pieces.push(html);
                continue;
            }
        }
        lines.push(line.to_owned());
    }
    let md = lines.join("\n");

    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    // El HTML que escriba el modelo se enseña como texto.
    let events = no_remote_images(Parser::new_ext(&md, opts)).into_iter().map(|ev| match ev {
        Event::Html(h) | Event::InlineHtml(h) => Event::Text(h),
        Event::InlineMath(m) | Event::DisplayMath(m) => Event::Text(CowStr::from(format!("${m}$"))),
        other => other,
    });
    let mut out = String::new();
    html::push_html(&mut out, events);
    // Las marcas solas en un párrafo (directivas) sustituyen al párrafo entero.
    let mut res = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(a) = rest.find(MARK_OPEN) {
        let Some(b) = rest[a..].find(MARK_CLOSE).map(|b| a + b) else { break };
        let idx: usize = rest[a + MARK_OPEN.len_utf8()..b].parse().unwrap_or(usize::MAX);
        let piece = pieces.get(idx).map(String::as_str).unwrap_or("");
        let before = &rest[..a];
        let after = &rest[b + MARK_CLOSE.len_utf8()..];
        let block = !piece.starts_with("<citation");
        if block && before.ends_with("<p>") && after.starts_with("</p>") {
            res.push_str(&before[..before.len() - 3]);
            res.push_str(piece);
            rest = &after[4..];
        } else {
            res.push_str(before);
            res.push_str(piece);
            rest = after;
        }
    }
    res.push_str(rest);
    res.trim_end().to_owned()
}

/// Bloque `<generation>` terminado, tal como lo guarda el editor (sin `data-uuid`: el editor los pone al editar).
pub fn generation_html(gen_id: &str, prompt: Option<&str>, status: &str, output_html: Option<&str>) -> String {
    let id = attr(gen_id);
    let mut s = format!("<generation data-id=\"{id}\" data-status=\"{}\">", attr(status));
    if let Some(p) = prompt.filter(|p| !p.is_empty()) {
        s.push_str(&format!("<prompt data-id=\"{id}\">{}</prompt>", text_escape(p)));
    }
    if let Some(o) = output_html {
        s.push_str(&format!("<output data-id=\"{id}\">{o}</output>"));
    }
    s.push_str("</generation>");
    s
}

/// Sustituye en el HTML de una nota el bloque `<generation data-id="gen_id">` (lo dejó a medias el editor al cambiar de
/// nota) por `replacement`. Si no está, lo añade al final, delante del párrafo vacío de cola. Nunca toca nada más.
pub fn patch_note(html: &str, gen_id: &str, replacement: &str) -> String {
    let needle = format!("<generation data-id=\"{}\"", attr(gen_id));
    if let Some(a) = html.find(&needle) {
        if let Some(e) = html[a..].find("</generation>") {
            let end = a + e + "</generation>".len();
            return format!("{}{}{}", &html[..a], replacement, &html[end..]);
        }
    }
    // Párrafo vacío final (`<p></p>` o `<p data-uuid="…"></p>`).
    if html.ends_with("</p>") {
        if let Some(a) = html.rfind("<p") {
            let tail = &html[a..];
            let empty = tail == "<p></p>" || (tail.starts_with("<p ") && tail.find('>').is_some_and(|g| &tail[g + 1..] == "</p>"));
            if empty {
                return format!("{}{}{}", &html[..a], replacement, tail);
            }
        }
    }
    format!("{html}{replacement}<p></p>")
}

/// Nuevo HTML de la nota con el bloque final, o `None` si no hay que escribir nada (quitar un bloque que nunca llegó a
/// guardarse, o ningún cambio).
pub fn apply_final(old: &str, gen_id: &str, block: &str) -> Option<String> {
    let needle = format!("<generation data-id=\"{}\"", attr(gen_id));
    if block.is_empty() && !old.contains(&needle) {
        return None;
    }
    let new = patch_note(old, gen_id, block);
    (new != old).then_some(new)
}

/// Las imágenes de fuera que ponga el modelo se quedan en un enlace: cargarlas solas dejaría que un texto malicioso
/// (una página resumida, por ejemplo) sacara datos de la conversación en la dirección de una imagen.
fn no_remote_images<'a>(events: impl Iterator<Item = Event<'a>>) -> Vec<Event<'a>> {
    let mut out = Vec::new();
    let mut links = 0usize;
    // Por cada imagen abierta: `None` = se deja; `Some((enlace, dirección, posición))` = convertida.
    let mut open: Vec<Option<(bool, CowStr<'a>, usize)>> = Vec::new();
    for ev in events {
        match ev {
            Event::Start(Tag::Image { dest_url, title, .. }) if !local_image(&dest_url) => {
                // Dentro de otro enlace solo queda su texto (no puede haber un enlace dentro de otro).
                let link = links == 0;
                if link {
                    out.push(Event::Start(Tag::Link { link_type: LinkType::Inline, dest_url: dest_url.clone(), title, id: "".into() }));
                }
                open.push(Some((link, dest_url, out.len())));
            }
            Event::Start(Tag::Image { .. }) => {
                open.push(None);
                out.push(ev);
            }
            Event::End(TagEnd::Image) => match open.pop().flatten() {
                Some((link, dest, at)) => {
                    if out.len() == at {
                        out.push(Event::Text(dest));
                    }
                    if link {
                        out.push(Event::End(TagEnd::Link));
                    }
                }
                None => out.push(ev),
            },
            ev => {
                match ev {
                    Event::Start(Tag::Link { .. }) => links += 1,
                    Event::End(TagEnd::Link) => links = links.saturating_sub(1),
                    _ => {}
                }
                out.push(ev);
            }
        }
    }
    out
}

/// Imagen que no sale a la red: incrustada o un recurso de Mis cosas.
fn local_image(url: &str) -> bool {
    url.starts_with("data:image/") || url.starts_with("surf://") || url.starts_with(crate::notes::assets::RESOURCE_BASE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_images_become_links() {
        let h = answer_html("Mira ![gato](https://x.example/a.png?d=secreto) y ![](//y.example/b.png)", &[]);
        assert!(!h.contains("<img"), "{h}");
        assert!(h.contains("<a href=\"https://x.example/a.png?d=secreto\">gato</a>"), "{h}");
        assert!(h.contains(">//y.example/b.png</a>"), "{h}");
        let h = answer_html("[![logo](https://x.example/l.png)](https://x.example)", &[]);
        assert!(!h.contains("<img") && h.matches("<a ").count() == 1 && h.contains(">logo</a>"), "{h}");
        assert!(answer_html("![x](data:image/png;base64,AA==)", &[]).contains("<img"));
    }

    fn src(id: &str, rid: &str, url: &str) -> SourceRef {
        SourceRef { id: id.into(), uid: rid.into(), resource_id: rid.into(), url: Some(url.into()), ..Default::default() }
    }

    #[test]
    fn uri_component_like_js() {
        assert_eq!(encode_uri_component("{\"a\":\"b c/ñ\"}"), "%7B%22a%22%3A%22b%20c%2F%C3%B1%22%7D");
        assert_eq!(encode_uri_component("A-z_0.!~*'()"), "A-z_0.!~*'()");
    }

    #[test]
    fn markdown_and_citations() {
        let s = vec![src("1", "r1", "https://example.com/a"), src("2", "r2", "https://example.com/b")];
        let h = answer_html("# Título\n\nUno **dos** <citation>1</citation> y <citation>2</citation>.\n\n- a\n- [x] b\n\n| x | y |\n|---|---|\n| 1 | 2 |", &s);
        assert!(h.starts_with("<h1>Título</h1>\n<p>Uno <strong>dos</strong> <citation data-id=\"1\" data-info=\""), "{h}");
        assert!(h.contains("<table>") && h.contains("<li>a</li>") && h.contains("checkbox"), "{h}");
        // data-info: {id, source{…, render_id, all_chunk_ids}, renderID}
        let a = h.find("data-info=\"").unwrap() + 11;
        let enc = &h[a..a + h[a..].find('"').unwrap()];
        let dec = String::from_utf8(
            (0..enc.len())
                .scan(0usize, |i, _| {
                    if *i >= enc.len() {
                        return None;
                    }
                    let b = enc.as_bytes()[*i];
                    if b == b'%' {
                        let v = u8::from_str_radix(&enc[*i + 1..*i + 3], 16).unwrap();
                        *i += 3;
                        Some(Some(v))
                    } else {
                        *i += 1;
                        Some(Some(b))
                    }
                })
                .flatten()
                .collect(),
        )
        .unwrap();
        let v: Value = serde_json::from_str(&dec).unwrap();
        assert_eq!(v["id"], "1");
        assert_eq!(v["renderID"], "1");
        assert_eq!(v["source"]["resource_id"], "r1");
        assert_eq!(v["source"]["metadata"]["url"], "https://example.com/a");
        assert_eq!(v["source"]["all_chunk_ids"][0], "1");
    }

    #[test]
    fn model_html_is_escaped() {
        let h = answer_html("Hola <img src=x onerror=alert(1)> <script>alert(2)</script>", &[]);
        assert!(!h.contains("<img") && !h.contains("<script"), "{h}");
        assert!(h.contains("&lt;img"), "{h}");
    }

    #[test]
    fn directives_become_nodes() {
        let h = answer_html(":::surflet{name=\"Tres en raya\" prompt=\"Juego 3x3\"}", &[]);
        assert_eq!(h, "<surflet data-prompt=\"Juego 3x3\" data-done=\"false\" data-name=\"Tres en raya\"></surflet>");
    }

    #[test]
    fn generation_and_patch() {
        let g = generation_html("g1", Some("¿a<b?"), "completed", Some("<p>x</p>"));
        assert_eq!(g, "<generation data-id=\"g1\" data-status=\"completed\"><prompt data-id=\"g1\">¿a&lt;b?</prompt><output data-id=\"g1\"><p>x</p></output></generation>");
        // Sustituye el bloque a medias.
        let half = "<p data-uuid=\"a\">q</p><generation data-id=\"g1\" data-status=\"generating\"><output data-uuid=\"u\" data-id=\"g1\"><p>x</p></output><loading data-text=\"Writing…\"></loading></generation><p data-uuid=\"b\"></p>";
        assert_eq!(patch_note(half, "g1", &g), format!("<p data-uuid=\"a\">q</p>{g}<p data-uuid=\"b\"></p>"));
        // Si no está, al final delante del párrafo vacío.
        assert_eq!(patch_note("<p>q</p><p></p>", "g1", "<G/>"), "<p>q</p><G/><p></p>");
        assert_eq!(patch_note("<p>q</p>", "g1", "<G/>"), "<p>q</p><G/><p></p>");
        // Otro bloque con otro id no se toca.
        let other = "<generation data-id=\"g0\" data-status=\"completed\"></generation><p></p>";
        assert_eq!(patch_note(other, "g1", "<G/>"), "<generation data-id=\"g0\" data-status=\"completed\"></generation><G/><p></p>");
    }
}
