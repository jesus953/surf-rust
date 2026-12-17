//! Iconos SVG de Surf (Tabler y propios), rasterizados a textura al tamaño pedido.
use std::collections::HashMap;

use egui::{Color32, Rect, TextureHandle};

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        fn source(name: &str) -> Option<&'static str> {
            match name { $($name => Some(include_str!(concat!("../assets/icons/", $name, ".svg"))),)* _ => None }
        }
    };
}
icons!(
    "topbar-menu", "topbar-sidebar-toggle", "topbar-extensions", "nav-back", "nav-forward", "nav-reload", "window-minimize",
    "window-maximize", "window-close", "plus", "tab-close", "tab-save-plant", "chevron-down", "favicon-fallback", "favicon-globe",
    "ask-face", "open-stuff", "search", "commandbar-search", "commandbar-action-search", "commandbar-note-illustration",
    // Kit de flotantes (menús contextuales y desplegables).
    "ctx-chat", "ctx-close", "ctx-copy", "ctx-move", "ctx-new-context", "ctx-pin", "ctx-unpin", "ctx-plus", "ctx-rename", "ctx-save",
    "ctx-shortcut-glyph", "ctx-sidebar", "ctx-submenu-chevron", "ctx-trash", "context-switcher-action",
    "toast-success", "toast-error", "toast-warning", "toast-info",
    // Escritorio: tirador de las tarjetas, menús contextuales y tipos de archivo.
    "card-resize-corner", "ctx-details", "ctx-image", "ctx-mini-browser", "ctx-open-tab", "ctx-reload", "ctx-link", "ctx-edit", "ctx-rectangle", "ctx-leave", "stuff-notes", "file-image", "file-document", "file-video", "file-audio", "file-archive", "file-spreadsheet", "file-presentation", "file-font", "file-application", "file-code", "file-default",
    // Ventana de Ajustes.
    "settings-general", "settings-ai", "settings-appearance", "settings-advanced", "settings-extensions", "settings-info",
    "settings-volume", "settings-topbar-ours", "settings-theme-ours", "settings-notes", "settings-notes-sidebar",
    "settings-chat-input", "settings-prompts", "settings-save-context", "settings-downloads", "settings-pip",
    "settings-cleanup", "settings-message", "settings-lazy-context", "settings-vision", "settings-uninstall",
    "settings-provider", "settings-check", "chevron-right", "chevron-up", "provider-openai", "provider-claude", "provider-gemini",
    // Bloc de notas: cabecera del panel, menús y campo de chat de la nota.
    "note-new", "dots-vertical", "sidebar-right-close", "eye", "open-as-tab", "export", "trash", "note-doc", "plus-small", "chat-send", "custom-prompts",
    // Chat con IA (pieza «chat»).
    "chat-context-clear", "chat-context-close", "ctxpicker-active-context", "ctxpicker-all-stuff", "ctxpicker-history", "chat-stop",
    // Mis cosas: columna izquierda, barra del cajón, tipos de archivo y estados del botón de guardar.
    "alert-triangle",
    "stuff-library", "stuff-contexts", "stuff-history", "stuff-new-context", "filter", "view-mode", "open-in-stuff", "edit-emoji", "ctx-select",
    "filetype-a", "filetype-b", "filetype-c", "filetype-d", "bookmark-filled", "check", "spinner",
    // Botonera de Visión (`chat/vision.rs`).
    "vision-off", "vision-copy", "vision-sparkles",
    // Mininavegador (contextos y mininavegador).
    "tabler-arrows-diagonal", "tabler-plant-2", "tabler-world",
);

#[derive(Default)]
pub struct Icons {
    cache: HashMap<(String, u32, u32), TextureHandle>,
}

impl Icons {
    /// Textura del icono a `w`×`h` píxeles físicos. Los iconos de trazo salen en blanco para teñirlos al pintar.
    fn texture(&mut self, ctx: &egui::Context, name: &str, w: u32, h: u32) -> Option<TextureHandle> {
        let key = (name.to_owned(), w, h);
        if let Some(t) = self.cache.get(&key) {
            return Some(t.clone());
        }
        let svg = source(name)?.replace("currentColor", "#ffffff").replace("var(--contrast-color)", "#ffffff");
        let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default()).ok()?;
        let mut pm = resvg::tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
        let size = tree.size();
        let tf = resvg::tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
        resvg::render(&tree, tf, &mut pm.as_mut());
        let img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
        let tex = ctx.load_texture(format!("icon-{name}-{w}x{h}"), img, egui::TextureOptions::LINEAR);
        self.cache.insert(key, tex.clone());
        Some(tex)
    }

    pub fn paint(&mut self, p: &egui::Painter, name: &str, rect: Rect, tint: Color32) {
        let ppp = p.ctx().pixels_per_point();
        let (w, h) = ((rect.width() * ppp).round() as u32, (rect.height() * ppp).round() as u32);
        if let Some(tex) = self.texture(p.ctx(), name, w, h) {
            p.image(tex.id(), rect, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
        }
    }
}
