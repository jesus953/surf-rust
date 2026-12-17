//! Menú de clic derecho dentro de una página.
//!
//! En Surf es un menú nativo de Electron: la librería `electron-context-menu` (sus cadenas y opciones `show*` están en
//! `index.jsc`) más lo que Surf antepone (`prepend`): en un enlace «Open in New Tab», «Open in Context ▸», «Save Link»,
//! «Save Link to Context ▸»; con texto seleccionado «Search Google for “…”» y «Search Perplexity for “…”» (el parche 60
//! traduce solo el prefijo: «Buscar en Google “…”»). El orden de la librería es: cortar/copiar/pegar/seleccionar todo ·
//! imagen · vídeo · enlace · inspeccionar, con separadores que se pliegan. Se enseña como menú NATIVO de Windows
//! (`plumb/native_menu.rs`, como el `Menu.popup` de Surf) y las órdenes nativas se ejecutan con el `CommandId` del
//! menú de WebView2 (`SelectedCommandId`).
//!
//! «Abrir en el mininavegador», «Abrir en el contexto ▸» y «Guardar enlace en el contexto ▸» los añade
//! `contexts::ui::ctx_page_menu`. No están las sugerencias del corrector ortográfico.

/// Lo que hay bajo el ratón (de `ICoreWebView2ContextMenuTarget`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Target {
    pub kind: TargetKind,
    pub editable: bool,
    pub page_url: String,
    pub link: Option<String>,
    /// `SourceUri` de la imagen, el vídeo o el audio.
    pub src: Option<String>,
    pub selection: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TargetKind {
    #[default]
    Page,
    Image,
    Selection,
    Audio,
    Video,
}

/// Una fila del menú (o un separador, con `id` vacío).
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: &'static str,
    pub label: String,
    pub enabled: bool,
}

impl Entry {
    fn new(id: &'static str, label: impl Into<String>) -> Self {
        Self { id, label: label.into(), enabled: true }
    }
    fn sep() -> Self {
        Self { id: "", label: String::new(), enabled: true }
    }
    pub fn is_sep(&self) -> bool {
        self.id.is_empty()
    }
}

/// Orden nativa de WebView2 (`ICoreWebView2ContextMenuItem.Name`) que ejecuta cada fila, si la hay.
/// «Guardar … (como…)» no usan las nativas (`saveImageAs`, `saveLinkAs`, `saveMediaAs`): con el menú pintado por la
/// aplicación WebView2 no hace nada con ellas; se descargan como el `downloadURL` de Surf (ver `plumb_fetch`).
pub fn native_name(id: &str) -> Option<&'static str> {
    Some(match id {
        "page.cut" => "cut",
        "page.copy" => "copy",
        "page.paste" => "paste",
        "page.select-all" => "selectAll",
        "page.copy-image" => "copyImage",
        "page.copy-image-url" => "copyImageLocation",
        "page.inspect" => "inspectElement",
        _ => return None,
    })
}

/// Selección recortada para «Buscar en Google “…”»: en el menú de Surf (spec 27, leído con `Menu.popup`) va recortada
/// a 20 caracteres y «…».
pub fn truncate_selection(s: &str) -> String {
    let t: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > 20 {
        t.chars().take(20).collect::<String>() + "…"
    } else {
        t
    }
}

/// Textos: español (los del parche 60 de Surf) o inglés (los originales).
fn l(en: bool, es: &str, en_s: &str) -> String {
    if en {
        en_s.to_owned()
    } else {
        es.to_owned()
    }
}

/// Filas para `t`. `native(name)` = estado de esa orden en el menú que WebView2 iba a enseñar (`None` si no está;
/// `Some(enabled)` si está).
pub fn entries(t: &Target, english: bool, native: &dyn Fn(&str) -> Option<bool>) -> Vec<Entry> {
    let en = english;
    let has_text = !t.selection.trim().is_empty();
    let link = t.link.as_deref().filter(|s| !s.is_empty());
    let src = t.src.as_deref().filter(|s| !s.is_empty() && !s.starts_with("blob:"));
    let media_none = matches!(t.kind, TargetKind::Page | TargetKind::Selection);
    let mut v = Vec::new();

    // Lo que antepone Surf.
    if let Some(_l) = link {
        v.push(Entry::new("page.open-tab", l(en, "Abrir en pestaña nueva", "Open in New Tab")));
        v.push(Entry::new("page.save-link", l(en, "Guardar enlace", "Save Link")));
        // Visto en Surf (spec 27): «Copiar enlace» va en este grupo, justo tras «Guardar enlace en el contexto ▸»,
        // y no hay «Guardar enlace como…».
        if media_none {
            v.push(Entry::new("page.copy-link", l(en, "Copiar enlace", "Copy Link")));
        }
        v.push(Entry::sep());
    }
    if has_text {
        let q = truncate_selection(&t.selection);
        v.push(Entry::new("page.search-google", if en { format!("Search Google for “{q}”") } else { format!("Buscar en Google “{q}”") }));
        v.push(Entry::new("page.search-perplexity", if en { format!("Search Perplexity for “{q}”") } else { format!("Buscar en Perplexity “{q}”") }));
        v.push(Entry::sep());
    }

    // electron-context-menu.
    let state = |id: &str, default: bool| native_name(id).and_then(native).unwrap_or(default);
    if t.editable {
        let mut e = Entry::new("page.cut", l(en, "Cortar", "Cut"));
        e.enabled = has_text && state("page.cut", true);
        v.push(e);
    }
    if t.editable || has_text {
        let mut e = Entry::new("page.copy", l(en, "Copiar", "Copy"));
        e.enabled = has_text && state("page.copy", true);
        v.push(e);
    }
    if t.editable {
        let mut e = Entry::new("page.paste", l(en, "Pegar", "Paste"));
        e.enabled = state("page.paste", true);
        v.push(e);
    }
    v.push(Entry::new("page.select-all", l(en, "Seleccionar todo", "Select All")));
    v.push(Entry::sep());

    // WebView2 no siempre trae `SourceUri` de la imagen: basta con que ofrezca sus órdenes de imagen.
    let image_native = native("saveImageAs").is_some() || native("copyImage").is_some();
    if t.kind == TargetKind::Image && (src.is_some() || image_native) {
        v.push(Entry::new("page.save-image", l(en, "Guardar imagen", "Save Image")));
        v.push(Entry::new("page.copy-image", l(en, "Copiar imagen", "Copy Image")));
        v.push(Entry::new("page.copy-image-url", l(en, "Copiar dirección de la imagen", "Copy Image Address")));
    }
    if t.kind == TargetKind::Video && src.is_some() {
        // «Guardar vídeo» (a Mis cosas) no está en Surf: la librería solo trae «Guardar vídeo como…».
        v.push(Entry::new("page.save-video-as", l(en, "Guardar vídeo como…", "Save Video As…")));
        v.push(Entry::new("page.copy-video-url", l(en, "Copiar dirección del vídeo", "Copy Video Address")));
    }
    v.push(Entry::sep());
    v.push(Entry::new("page.inspect", l(en, "Inspeccionar elemento", "Inspect Element")));

    // Las órdenes nativas que WebView2 no ofrece aquí se quitan (salvo las que tienen plan B propio).
    let fallback = ["page.cut", "page.copy", "page.paste", "page.select-all", "page.inspect"];
    v.retain(|e| e.is_sep() || fallback.contains(&e.id) || (e.id == "page.copy-image-url" && src.is_some()) || native_name(e.id).is_none_or(|n| native(n).is_some()));
    tidy(v)
}

/// Pliega separadores repetidos y quita los de los extremos (lo que hace la librería).
fn tidy(v: Vec<Entry>) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::with_capacity(v.len());
    for e in v {
        if e.is_sep() && out.last().is_none_or(|p| p.is_sep()) {
            continue;
        }
        out.push(e);
    }
    while out.last().is_some_and(|e| e.is_sep()) {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[Entry]) -> Vec<&'static str> {
        v.iter().map(|e| if e.is_sep() { "—" } else { e.id }).collect()
    }
    fn all(_: &str) -> Option<bool> {
        Some(true)
    }

    #[test]
    fn plain_page() {
        let t = Target { page_url: "https://a.com".into(), ..Default::default() };
        assert_eq!(ids(&entries(&t, false, &all)), ["page.select-all", "—", "page.inspect"]);
    }

    #[test]
    fn link() {
        let t = Target { link: Some("https://b.com/x".into()), ..Default::default() };
        assert_eq!(
            ids(&entries(&t, false, &all)),
            ["page.open-tab", "page.save-link", "page.copy-link", "—", "page.select-all", "—", "page.inspect"]
        );
    }

    #[test]
    fn image_inside_a_link_hides_copy_link_like_the_library() {
        let t = Target { kind: TargetKind::Image, link: Some("https://b.com".into()), src: Some("https://b.com/i.png".into()), ..Default::default() };
        let v = ids(&entries(&t, false, &all));
        assert_eq!(
            v,
            ["page.open-tab", "page.save-link", "—", "page.select-all", "—", "page.save-image", "page.copy-image", "page.copy-image-url", "—", "page.inspect"]
        );
    }

    #[test]
    fn selection_and_search_labels() {
        let t = Target { kind: TargetKind::Selection, selection: "  hola   mundo  ".into(), ..Default::default() };
        let v = entries(&t, false, &all);
        assert_eq!(ids(&v), ["page.search-google", "page.search-perplexity", "—", "page.copy", "page.select-all", "—", "page.inspect"]);
        assert_eq!(v[0].label, "Buscar en Google “hola mundo”");
        let v = entries(&t, true, &all);
        assert_eq!(v[1].label, "Search Perplexity for “hola mundo”");
        assert_eq!(truncate_selection(&"x".repeat(40)), format!("{}…", "x".repeat(20)));
        assert_eq!(truncate_selection(&"x".repeat(20)), "x".repeat(20));
    }

    #[test]
    fn editable_field() {
        let t = Target { editable: true, ..Default::default() };
        let v = entries(&t, false, &all);
        assert_eq!(ids(&v), ["page.cut", "page.copy", "page.paste", "page.select-all", "—", "page.inspect"]);
        // Sin texto seleccionado, cortar y copiar están desactivados (como `can.cut && hasText`).
        assert!(!v[0].enabled && !v[1].enabled && v[2].enabled);
        // Pegar sigue lo que diga WebView2.
        let no_paste = |n: &str| Some(n != "paste");
        assert!(!entries(&t, false, &no_paste)[2].enabled);
    }

    #[test]
    fn video_and_missing_native_commands() {
        let t = Target { kind: TargetKind::Video, src: Some("https://v.com/a.mp4".into()), ..Default::default() };
        assert_eq!(ids(&entries(&t, false, &all)), ["page.select-all", "—", "page.save-video-as", "page.copy-video-url", "—", "page.inspect"]);
        // «Guardar como» y copiar la dirección no dependen de WebView2 (hay dirección).
        let none = |_: &str| None;
        assert_eq!(ids(&entries(&t, false, &none)), ["page.select-all", "—", "page.save-video-as", "page.copy-video-url", "—", "page.inspect"]);
        // Una imagen `blob:` no cuenta como dirección propia: solo lo que ofrezca WebView2.
        let t = Target { kind: TargetKind::Image, src: Some("blob:https://a/1".into()), ..Default::default() };
        assert_eq!(ids(&entries(&t, false, &none)), ["page.select-all", "—", "page.inspect"]);
    }

    #[test]
    fn image_without_source_uri_uses_native_commands() {
        let t = Target { kind: TargetKind::Image, ..Default::default() };
        let img = |n: &str| ["saveImageAs", "copyImage", "copyImageLocation", "inspectElement"].contains(&n).then_some(true);
        assert_eq!(ids(&entries(&t, false, &img)), ["page.select-all", "—", "page.save-image", "page.copy-image", "page.copy-image-url", "—", "page.inspect"]);
        let none = |_: &str| None;
        assert_eq!(ids(&entries(&t, false, &none)), ["page.select-all", "—", "page.inspect"]);
        // Con dirección se puede guardar aunque WebView2 no ofrezca nada.
        let t = Target { kind: TargetKind::Image, src: Some("https://a/i.png".into()), ..Default::default() };
        assert_eq!(ids(&entries(&t, false, &none)), ["page.select-all", "—", "page.save-image", "page.copy-image-url", "—", "page.inspect"]);
    }

    #[test]
    fn native_names() {
        assert_eq!(native_name("page.copy"), Some("copy"));
        assert_eq!(native_name("page.save-image"), None);
        assert_eq!(native_name("page.copy-image-url"), Some("copyImageLocation"));
        assert_eq!(native_name("page.open-tab"), None);
    }
}
