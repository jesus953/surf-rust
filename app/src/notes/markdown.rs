//! «Exportar a…» → Markdown: el HTML de una nota (el que guarda el editor de Surf, tiptap) pasado a Markdown.
//! Lo mismo que hacía el conversor del parche del usuario dentro de la página: títulos, párrafos, negrita, cursiva,
//! tachado, código en línea y en bloque (con su lenguaje), listas (anidadas, numeradas y de tareas), citas, enlaces,
//! imágenes, separadores y tablas. Las respuestas de la IA (`<generation>`) se quedan con su texto (`<output>`);
//! el indicador de carga y el estado interno se descartan. Sin dependencias: un recorrido simple de etiquetas.

/// Una etiqueta o un trozo de texto del HTML.
enum Tok<'a> {
    Open(String, &'a str),
    Close(String),
    Text(&'a str),
}

fn tokens(html: &str) -> Vec<Tok<'_>> {
    let mut out = Vec::new();
    let mut rest = html;
    while !rest.is_empty() {
        match rest.find('<') {
            Some(0) => {
                // Comentarios fuera.
                if rest.starts_with("<!--") {
                    rest = rest.find("-->").map(|i| &rest[i + 3..]).unwrap_or("");
                    continue;
                }
                let Some(end) = rest.find('>') else {
                    out.push(Tok::Text(rest));
                    break;
                };
                let inner = &rest[1..end];
                rest = &rest[end + 1..];
                if let Some(name) = inner.strip_prefix('/') {
                    out.push(Tok::Close(name.trim().to_ascii_lowercase()));
                } else {
                    let inner = inner.trim_end_matches('/');
                    let (name, attrs) = inner.split_once(|c: char| c.is_whitespace()).unwrap_or((inner, ""));
                    out.push(Tok::Open(name.to_ascii_lowercase(), attrs));
                }
            }
            Some(i) => {
                out.push(Tok::Text(&rest[..i]));
                rest = &rest[i..];
            }
            None => {
                out.push(Tok::Text(rest));
                break;
            }
        }
    }
    out
}

/// Valor de un atributo (`name="…"` o `name='…'`), sin decodificar.
fn attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let mut s = attrs;
    while let Some(i) = s.find(name) {
        let before_ok = i == 0 || s[..i].ends_with(|c: char| c.is_whitespace());
        let after = s[i + name.len()..].trim_start();
        if before_ok {
            if let Some(v) = after.strip_prefix('=') {
                let v = v.trim_start();
                let q = v.chars().next()?;
                if q == '"' || q == '\'' {
                    let body = &v[1..];
                    return body.find(q).map(|e| &body[..e]);
                }
                return Some(v.split_whitespace().next().unwrap_or(""));
            }
        }
        s = &s[i + name.len()..];
    }
    None
}

fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // Por bytes: cortar el texto a 12 bytes podía caer en mitad de una letra con tilde.
        let Some(end) = rest.bytes().take(12).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

enum Box_ {
    Quote,
    List { ordered: bool, n: u32, indent: usize },
}

struct Md {
    out: String,
    boxes: Vec<Box_>,
    /// Marcador de la viñeta que espera al primer texto del elemento.
    marker: Option<String>,
    /// Prefijo de bloque pendiente (`# `…) tras el sangrado.
    lead: Option<String>,
    line_start: bool,
    skip: usize,
    pre: bool,
    fence_open: bool,
    links: Vec<String>,
    /// Tabla en curso: filas de celdas y la celda que se está escribiendo (el texto va ahí).
    table: Option<(Vec<Vec<String>>, Vec<String>, Option<String>)>,
    task: Vec<bool>,
}

impl Md {
    fn sink(&mut self) -> &mut String {
        match &mut self.table {
            Some((_, _, Some(cell))) => cell,
            _ => &mut self.out,
        }
    }

    fn in_cell(&self) -> bool {
        matches!(self.table, Some((_, _, Some(_))))
    }

    fn prefix(&mut self) -> String {
        let mut p = String::new();
        let last_list = self.boxes.iter().rposition(|b| matches!(b, Box_::List { .. }));
        for (i, b) in self.boxes.iter().enumerate() {
            match b {
                Box_::Quote => p.push_str("> "),
                Box_::List { indent, .. } => {
                    if Some(i) == last_list {
                        if let Some(m) = self.marker.take() {
                            p.push_str(&m);
                            continue;
                        }
                    }
                    p.push_str(&" ".repeat(*indent));
                }
            }
        }
        if let Some(l) = self.lead.take() {
            p.push_str(&l);
        }
        p
    }

    fn write(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.in_cell() {
            self.sink().push_str(text);
            return;
        }
        if self.line_start {
            let p = self.prefix();
            self.out.push_str(&p);
            self.line_start = false;
        }
        self.out.push_str(text);
    }

    fn newline(&mut self) {
        if self.in_cell() {
            self.sink().push(' ');
            return;
        }
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        self.line_start = true;
    }

    /// Separación entre bloques: línea en blanco (dentro de una lista, solo salto de línea).
    fn block(&mut self) {
        if self.in_cell() {
            return;
        }
        self.newline();
        let in_list = self.boxes.iter().any(|b| matches!(b, Box_::List { .. }));
        if !in_list && !self.out.is_empty() && !self.out.ends_with("\n\n") {
            let quote = self.boxes.iter().any(|b| matches!(b, Box_::Quote));
            if quote {
                let p: String = self.boxes.iter().filter(|b| matches!(b, Box_::Quote)).map(|_| ">").collect::<Vec<_>>().join(" ");
                self.out.push_str(&p);
            }
            self.out.push('\n');
        }
        self.line_start = true;
    }

    fn text(&mut self, raw: &str) {
        if self.skip > 0 {
            return;
        }
        let t = decode(raw);
        if self.pre {
            let mut first = true;
            for line in t.split('\n') {
                if !first {
                    self.out.push('\n');
                    self.line_start = true;
                }
                first = false;
                if !line.is_empty() {
                    self.write(line);
                }
            }
            return;
        }
        let collapsed: String = {
            let mut s = String::with_capacity(t.len());
            let mut space = false;
            for c in t.chars() {
                if c.is_whitespace() && c != '\u{a0}' {
                    space = true;
                } else {
                    if space && !s.is_empty() {
                        s.push(' ');
                    }
                    if space && s.is_empty() && !self.line_start && !self.out.ends_with([' ', '\n']) {
                        s.push(' ');
                    }
                    space = false;
                    s.push(if c == '\u{a0}' { ' ' } else { c });
                }
            }
            if space && !s.is_empty() {
                s.push(' ');
            }
            s
        };
        if collapsed.is_empty() || (self.line_start && collapsed.trim().is_empty()) {
            return;
        }
        let c = if self.line_start { collapsed.trim_start().to_owned() } else { collapsed };
        let c = if self.in_cell() { c.replace('|', "\\|") } else { c };
        self.write(&c);
    }

    fn open(&mut self, name: &str, attrs: &str) {
        if self.skip > 0 {
            if matches!(name, "loading" | "script" | "style" | "template") {
                self.skip += 1;
            }
            return;
        }
        match name {
            "loading" | "script" | "style" | "template" => self.skip += 1,
            "p" | "div" | "section" | "article" | "details" | "generation" | "output" | "prompt" => {
                if !self.marker_pending() {
                    self.block();
                }
                if name == "prompt" {
                    // La pregunta hecha a la IA, como cita breve.
                    self.lead = Some("> ".into());
                }
            }
            "summary" => {
                self.block();
                self.write("**");
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.block();
                let n = name[1..].parse::<usize>().unwrap_or(1);
                self.lead = Some(format!("{} ", "#".repeat(n)));
            }
            "br" => {
                if self.pre {
                    self.out.push('\n');
                    self.line_start = true;
                } else if self.in_cell() {
                    self.sink().push(' ');
                } else {
                    self.write("  ");
                    self.newline();
                }
            }
            "hr" => {
                self.block();
                self.write("---");
                self.block();
            }
            "blockquote" => {
                self.block();
                self.boxes.push(Box_::Quote);
            }
            "ul" | "ol" => {
                if !self.boxes.iter().any(|b| matches!(b, Box_::List { .. })) {
                    self.block();
                } else {
                    self.newline();
                }
                let ordered = name == "ol";
                let start = attr(attrs, "start").and_then(|s| s.parse().ok()).unwrap_or(1);
                self.task.push(attr(attrs, "data-type").is_some_and(|t| t.eq_ignore_ascii_case("taskList")));
                self.boxes.push(Box_::List { ordered, n: start, indent: if ordered { 3 } else { 2 } });
            }
            "li" => {
                self.newline();
                let task = self.task.last().copied().unwrap_or(false);
                let checked = attr(attrs, "data-checked").is_some_and(|v| v == "true");
                if let Some(Box_::List { ordered, n, indent }) = self.boxes.iter_mut().rev().find(|b| matches!(b, Box_::List { .. })) {
                    let m = if *ordered {
                        let m = format!("{n}. ");
                        *n += 1;
                        *indent = m.len();
                        m
                    } else if task {
                        if checked { "- [x] ".to_owned() } else { "- [ ] ".to_owned() }
                    } else {
                        "- ".to_owned()
                    };
                    self.marker = Some(m);
                }
            }
            "label" | "input" if self.task.last().copied().unwrap_or(false) => {}
            "strong" | "b" => self.write("**"),
            "em" | "i" => self.write("*"),
            "s" | "del" | "strike" => self.write("~~"),
            "code" => {
                if self.pre {
                    if !self.fence_open {
                        let lang = attr(attrs, "class").and_then(|c| c.split_whitespace().find_map(|k| k.strip_prefix("language-"))).unwrap_or("");
                        self.write(&format!("```{lang}"));
                        self.out.push('\n');
                        self.line_start = true;
                        self.fence_open = true;
                    }
                } else {
                    self.write("`");
                }
            }
            "pre" => {
                self.block();
                self.pre = true;
                self.fence_open = false;
            }
            "a" => {
                self.write("[");
                self.links.push(decode(attr(attrs, "href").unwrap_or("")));
            }
            "img" => {
                let src = decode(attr(attrs, "src").unwrap_or(""));
                let alt = decode(attr(attrs, "alt").unwrap_or(""));
                if !src.is_empty() && !src.starts_with("data:") {
                    self.write(&format!("![{alt}]({src})"));
                }
            }
            "citation" => self.write("["),
            "table" => {
                self.block();
                self.table = Some((Vec::new(), Vec::new(), None));
            }
            "td" | "th" => {
                if let Some((_, _, cell)) = &mut self.table {
                    *cell = Some(String::new());
                }
            }
            _ => {}
        }
    }

    fn marker_pending(&self) -> bool {
        self.marker.is_some()
    }

    fn close(&mut self, name: &str) {
        if self.skip > 0 {
            if matches!(name, "loading" | "script" | "style" | "template") {
                self.skip -= 1;
            }
            return;
        }
        match name {
            "p" | "div" | "section" | "article" | "details" | "generation" | "output" | "prompt" => {
                if self.boxes.iter().any(|b| matches!(b, Box_::List { .. })) {
                    self.newline();
                } else {
                    self.block();
                }
            }
            "summary" => {
                self.write("**");
                self.block();
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.lead = None;
                self.block();
            }
            "blockquote" => {
                if let Some(i) = self.boxes.iter().rposition(|b| matches!(b, Box_::Quote)) {
                    self.boxes.remove(i);
                }
                // La línea «>» en blanco que dejó el último párrafo de la cita sobra.
                while self.out.ends_with('\n') && self.out.trim_end_matches('\n').ends_with('>') {
                    let t = self.out.trim_end_matches('\n');
                    let cut = t.rfind('\n').map(|i| i + 1).unwrap_or(0);
                    if !t[cut..].chars().all(|c| c == '>' || c == ' ') {
                        break;
                    }
                    self.out.truncate(cut);
                }
                self.block();
            }
            "ul" | "ol" => {
                if let Some(i) = self.boxes.iter().rposition(|b| matches!(b, Box_::List { .. })) {
                    self.boxes.remove(i);
                }
                self.task.pop();
                self.marker = None;
                if self.boxes.iter().any(|b| matches!(b, Box_::List { .. })) {
                    self.newline();
                } else {
                    self.block();
                }
            }
            "li" => {
                // Un elemento vacío deja al menos su viñeta.
                if self.marker.is_some() {
                    self.write("");
                    let p = self.prefix();
                    self.out.push_str(p.trim_end());
                }
                self.newline();
            }
            "strong" | "b" => self.write("**"),
            "em" | "i" => self.write("*"),
            "s" | "del" | "strike" => self.write("~~"),
            "code" => {
                if !self.pre {
                    self.write("`");
                }
            }
            "pre" => {
                self.pre = false;
                if self.fence_open {
                    self.newline();
                    self.write("```");
                    self.fence_open = false;
                }
                self.block();
            }
            "a" => {
                let href = self.links.pop().unwrap_or_default();
                self.write(&format!("]({href})"));
            }
            "citation" => self.write("]"),
            "td" | "th" => {
                if let Some((_, row, cell)) = &mut self.table {
                    if let Some(c) = cell.take() {
                        row.push(c.split_whitespace().collect::<Vec<_>>().join(" "));
                    }
                }
            }
            "tr" => {
                if let Some((rows, row, _)) = &mut self.table {
                    if !row.is_empty() {
                        rows.push(std::mem::take(row));
                    }
                }
            }
            "table" => {
                if let Some((rows, _, _)) = self.table.take() {
                    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
                    if cols > 0 {
                        for (i, r) in rows.iter().enumerate() {
                            let mut line = String::from("|");
                            for c in 0..cols {
                                line.push(' ');
                                line.push_str(r.get(c).map(String::as_str).unwrap_or(""));
                                line.push_str(" |");
                            }
                            self.write(&line);
                            self.newline();
                            if i == 0 {
                                self.write(&format!("|{}", " --- |".repeat(cols)));
                                self.newline();
                            }
                        }
                    }
                    self.block();
                }
            }
            _ => {}
        }
    }
}

/// Markdown de la nota, con el título como `# ` si lo tiene.
pub fn to_markdown(title: &str, html: &str) -> String {
    let mut md = Md { out: String::new(), boxes: Vec::new(), marker: None, lead: None, line_start: true, skip: 0, pre: false, fence_open: false, links: Vec::new(), table: None, task: Vec::new() };
    for t in tokens(html) {
        match t {
            Tok::Open(n, a) => md.open(&n, a),
            Tok::Close(n) => md.close(&n),
            Tok::Text(s) => md.text(s),
        }
    }
    let body = md.out.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
    let mut body = body.trim().to_owned();
    // Más de una línea en blanco seguida sobra.
    while body.contains("\n\n\n") {
        body = body.replace("\n\n\n", "\n\n");
    }
    match (title.trim(), body.is_empty()) {
        ("", _) => format!("{body}\n"),
        (t, true) => format!("# {t}\n"),
        (t, false) => format!("# {t}\n\n{body}\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::to_markdown;

    #[test]
    fn basic_blocks_and_inline() {
        let html = r#"<h1>Título</h1><p>Hola <strong>mundo</strong>, <em>cursiva</em>, <s>no</s> y <code>x &lt; 2</code>.</p><p>Con <a href="https://example.com/?a=1&amp;b=2">enlace</a>.</p><hr><blockquote><p>Cita</p></blockquote>"#;
        let md = to_markdown("Nota", html);
        assert_eq!(md, "# Nota\n\n# Título\n\nHola **mundo**, *cursiva*, ~~no~~ y `x < 2`.\n\nCon [enlace](https://example.com/?a=1&b=2).\n\n---\n\n> Cita\n");
    }

    #[test]
    fn lists_nested_ordered_and_tasks() {
        let html = r#"<ul><li><p>uno</p><ul><li><p>anidado</p></li></ul></li><li><p>dos</p></li></ul><ol><li><p>primero</p></li><li><p>segundo</p></li></ol><ul data-type="taskList"><li data-checked="true" data-type="taskItem"><label><input type="checkbox" checked><span></span></label><div><p>hecha</p></div></li><li data-checked="false"><label><input type="checkbox"></label><div><p>pendiente</p></div></li></ul>"#;
        let md = to_markdown("", html);
        assert_eq!(md, "- uno\n  - anidado\n- dos\n\n1. primero\n2. segundo\n\n- [x] hecha\n- [ ] pendiente\n");
    }

    #[test]
    fn code_table_and_ai_blocks() {
        let html = "<pre><code class=\"language-rust\">fn main() {\n    let a = 1 &lt; 2;\n}</code></pre><table><tbody><tr><th><p>A</p></th><th><p>B</p></th></tr><tr><td><p>1</p></td><td><p>x|y</p></td></tr></tbody></table><generation data-status=\"completed\"><prompt>¿Qué es?</prompt><loading>Pensando…</loading><output><p>Respuesta <citation>1</citation>.</p></output></generation>";
        let md = to_markdown("", html);
        assert_eq!(md, "```rust\nfn main() {\n    let a = 1 < 2;\n}\n```\n\n| A | B |\n| --- | --- |\n| 1 | x\\|y |\n\n> ¿Qué es?\n\nRespuesta [1].\n");
    }

    #[test]
    fn entities_next_to_accents() {
        assert_eq!(to_markdown("", "<p>a&nbsp;canción &éééééééé; y &amp;</p>"), "a canción &éééééééé; y &\n");
    }

    #[test]
    fn empty_note_and_entities() {
        assert_eq!(to_markdown("T", "<p></p>"), "# T\n");
        assert_eq!(to_markdown("", "<p>a&nbsp;b &amp; &#233;&#x41;</p>"), "a b & éA\n");
    }
}
