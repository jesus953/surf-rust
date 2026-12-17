//! Nota abierta como pestaña («Abrir como pestaña», «Nota de Surf», Ctrl+N): ocupa la zona de la página, con el
//! título grande encima (`input` de 2.25rem peso 600, columna de 730 px) y el menú ⋮ fijo arriba a la derecha.
//! En los temas de cristal el fondo es `--g-bg-full` sobre el fondo desenfocado (parche «nota a pantalla completa»).
//! También vive aquí «Exportar a…».
use std::path::{Path, PathBuf};

use eframe::egui;
use egui::{pos2, vec2, Color32, Rect, Stroke};
use raw_window_handle::HasWindowHandle;

use super::editor::Slot;
use super::{note_of_url, NOTE_URL};
use crate::theme::{inter, WEB_RADIUS};
use crate::App;

/// Título de pestaña de una nota sin nombre.
const TAB_UNTITLED: &str = "Sin título";
/// Columna de texto de la nota y hueco sobre el título (`margin-top: 4rem`).
const COLUMN: f32 = 730.0;
const TITLE_TOP: f32 = 56.0;
const TITLE_H: f32 = 44.0;

impl App {
    /// Nota que enseña la pestaña activa (si es una pestaña de nota y está a la vista).
    pub(crate) fn notes_full_note(&self) -> Option<String> {
        if self.desk.visible() {
            return None;
        }
        self.tabs.get(self.active).and_then(|t| note_of_url(&t.url)).map(str::to_owned)
    }

    /// `--g-bg-full`: `hsl(h s 97% / .30)`; oscuro `hsl(h s 9% / .50)`. En «Cristal 1» (sin tono propio), su `--g-bg`.
    pub(crate) fn notes_full_tint(&self) -> Color32 {
        match (self.settings.theme_preset, &self.wall) {
            (crate::colors::Preset::Glass, Some(w)) => {
                let sc = if self.settings.dark { w.dark } else { w.light };
                if self.settings.dark {
                    crate::colors::hsl(sc.h, sc.s, 9.0, 0.5)
                } else {
                    crate::colors::hsl(sc.h, sc.s, 97.0, 0.3)
                }
            }
            _ => self.tk.g_bg,
        }
    }

    /// Abre una nota como pestaña (o va a la que ya la tiene).
    pub(crate) fn notes_open_tab(&mut self, id: &str, activate: bool) {
        if let Some(i) = self.tabs.iter().position(|t| note_of_url(&t.url) == Some(id)) {
            if activate {
                self.activate(i);
            }
            return;
        }
        let title = self.notes.data.as_ref().and_then(|d| d.get(id)).map(|n| n.title).unwrap_or_default();
        self.new_tab(&format!("{NOTE_URL}{id}"), activate);
        if let Some(t) = self.tabs.last_mut() {
            t.title = if title.is_empty() { TAB_UNTITLED.to_owned() } else { title };
        }
    }

    /// «Nota de Surf» de la barra de comandos y Ctrl+N: nota nueva abierta como pestaña (Surf no usa el texto escrito).
    pub(crate) fn notes_new_tab(&mut self) {
        if !self.notes.ensure_data() {
            self.kit.toasts.error("No se han podido abrir las notas");
            return;
        }
        match self.notes.data.as_ref().map(|d| d.create("")) {
            Some(Ok(n)) => {
                self.bar = None;
                self.notes_open_tab(&n.id, true);
                self.notes.focus_full = true;
                self.kit.toasts.success("¡Nota creada!");
            }
            Some(Err(e)) => {
                self.mark(&format!("notas: no se pudo crear la nota: {e}"));
                self.kit.toasts.error("No se ha podido crear la nota");
            }
            None => {}
        }
    }

    /// Las pestañas de nota llevan el título de su nota.
    pub(crate) fn notes_sync_tab_titles(&mut self) {
        let Some(d) = self.notes.data.as_ref() else { return };
        let mut changed = false;
        for t in &mut self.tabs {
            if let Some(id) = note_of_url(&t.url) {
                let title = d.get(id).map(|n| n.title).filter(|s| !s.is_empty()).unwrap_or_else(|| TAB_UNTITLED.to_owned());
                if t.title != title {
                    t.title = title;
                    changed = true;
                }
            }
        }
        if changed {
            self.touch_session();
        }
    }

    /// «Abrir en la barra lateral» del menú ⋮ de la nota a pantalla completa: pasa al panel y cierra la pestaña.
    pub(crate) fn notes_open_in_sidebar(&mut self, id: &str) {
        if let Some(h) = &self.notes.full {
            h.flush();
        }
        if let Some(i) = self.tabs.iter().position(|t| note_of_url(&t.url) == Some(id)) {
            self.close_tab(i);
            // Una pestaña de nota cerrada no vuelve con Ctrl+Mayús+T en Surf.
            self.closed.retain(|t| note_of_url(&t.url) != Some(id));
        }
        self.notes.open = true;
        self.notes_switch(id);
        self.notes.focus_pending = true;
        if let Some(h) = self.notes.side.as_mut() {
            h.focus_editor();
        }
        self.placed = None;
    }

    /// Pinta la nota de la pestaña activa en la zona de la página y coloca su editor.
    pub(crate) fn notes_full(&mut self, ui: &mut egui::Ui, full: Rect, web: Rect, ctx: &egui::Context, parent: &impl HasWindowHandle) {
        let Some(id) = self.notes_full_note() else { return };
        self.notes.ensure_data();
        let look = self.notes_look();
        let p = ui.painter().with_clip_rect(web);
        let r = if self.fullscreen_web { 0 } else { WEB_RADIUS.round() as u8 };
        let rounding = egui::CornerRadius::same(r);
        match look.body_bg {
            Some(bg) => {
                p.rect_filled(web, rounding, bg);
            }
            None => self.notes_paint_glass(&p, full, web, rounding, true),
        }
        ui.interact(web, ui.scope_id().with("notes-full-bg"), egui::Sense::click());
        let note = self.notes.data.as_ref().and_then(|d| d.get(&id));
        let Some(note) = note else {
            let msg = if self.notes.data_error.is_some() { "No se han podido abrir las notas" } else { "Esta nota ya no existe" };
            p.text(pos2(web.center().x, web.top() + 160.0), egui::Align2::CENTER_CENTER, msg, inter(18.0, 500), look.text.gamma_multiply(0.7));
            return;
        };

        // Título.
        let col_w = web.width().min(COLUMN);
        let col_left = web.center().x - col_w / 2.0;
        let title = Rect::from_min_size(pos2(col_left + 56.0, web.top() + TITLE_TOP), vec2((col_w - 112.0).max(80.0), TITLE_H));
        if self.notes.full_title.0 != id || (!self.notes.full_title.2 && self.notes.full_title.1 != note.title) {
            self.notes.full_title = (id.clone(), note.title.clone(), false);
        }
        let font = inter(31.5, 600);
        let mut text = std::mem::take(&mut self.notes.full_title.1);
        let before = text.clone();
        let (mut commit, mut to_editor, mut took) = (false, false, false);
        let focused;
        let title_id = egui::Id::unique("surf-notes-full-title");
        // Intro y Escape se leen antes que el campo: lo sueltan y el cursor pasa a la nota.
        let leave = ui.memory(|m| m.has_focus(title_id)) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) | i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        {
            let ui2 = &mut ui.new_child(egui::UiBuilder::new().max_rect(title));
            ui2.set_clip_rect(title.intersect(web));
            let v = &mut ui2.style_mut().visuals;
            v.override_text_color = Some(look.text);
            v.selection.bg_fill = Color32::from_rgba_unmultiplied(0, 120, 215, 90);
            v.selection.stroke = Stroke::new(1.0, look.text);
            // egui pinta el marcador con `weak_text_color` (ignora el color del `RichText`).
            v.weak_text_color = Some(look.placeholder);
            let te = egui::TextEdit::singleline(&mut text)
                .id(title_id)
                .hint_text(egui::RichText::new("Nueva nota").color(look.placeholder).font(font.clone()))
                .font(font)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(title.width());
            let resp = ui2.put(title, te);
            if resp.gained_focus() {
                took = true;
            }
            focused = resp.has_focus();
            if leave {
                ui2.memory_mut(|m| m.surrender_focus(title_id));
                commit = true;
                to_editor = true;
            } else if resp.lost_focus() {
                // Al soltar el campo se guarda el título (si no está vacío).
                commit = true;
            }
        }
        if text != before {
            self.notes.full_title_dirty = Some(std::time::Instant::now());
        }
        self.notes.full_title.1 = text;
        self.notes.full_title.2 = focused;
        if took {
            self.notes_focus_main();
            self.notes.refocus = None;
        }
        if commit {
            self.notes.full_title_dirty = None;
            let text = self.notes.full_title.1.clone();
            self.notes_title_apply(Slot::Full, &text);
            if to_editor {
                if let Some(h) = self.notes.full.as_mut() {
                    h.focus_editor();
                }
            }
        }

        // Editor.
        let body = Rect::from_min_max(pos2(web.left(), title.bottom() + 4.0), web.max);
        if self.notes.full.is_none() {
            self.notes_create_host(Slot::Full, parent, ctx);
        }
        let focus = std::mem::take(&mut self.notes.focus_full);
        if self.notes.full.as_ref().is_some_and(|h| h.note.as_deref() != Some(id.as_str())) {
            self.notes_load(Slot::Full);
        }
        self.notes_sync_theme(Slot::Full);
        if let Some(h) = self.notes.full.as_mut() {
            if focus {
                h.focus_editor();
            }
            egui::EmbeddedView::new(super::view_id(Slot::Full)).above().show_in(ui, body);
            self.notes.full_body = Some(body);
        }

        // Menú ⋮ fijo arriba a la derecha (`.note-settings{top:1em;right:1em}`).
        let dots = Rect::from_min_size(pos2(web.right() - 14.0 - 30.8, web.top() + 14.0), vec2(30.8, 30.8));
        let open = self.kit.dropdown.as_ref().is_some_and(|d| d.target == super::app::DOTS_FULL);
        if self.notes_header_button(ui, &p, dots, "dots-vertical", "notes-full-dots", "", &look, open).clicked() {
            if open {
                self.kit.dropdown = None;
            } else {
                self.notes_open_dots(dots, Slot::Full);
            }
        }
    }
}

/// Página HTML independiente con el contenido de la nota.
pub fn export_html(title: &str, html: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let t = esc(title);
    format!(
        "<!doctype html>\n<html lang=\"es\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{t}</title>\n<style>\n\
         body{{max-width:730px;margin:2em auto;padding:0 2em;font-family:Inter,'Segoe UI',system-ui,sans-serif;font-size:16px;line-height:1.6;color:#373530;background:#fff}}\n\
         h1.note-title{{font-size:2.25rem;font-weight:600;margin:1em 0 .5em}}\nimg,video{{max-width:100%}}\npre{{background:#f5f5f4;padding:1em;border-radius:8px;overflow:auto}}\n\
         code{{background:#e0f2fe;border-radius:4px;padding:.1em .3em}}\npre code{{background:none;padding:0}}\nblockquote{{border-left:3px solid #d4d4d4;margin-left:0;padding-left:1em;color:#525252}}\n\
         table{{border-collapse:collapse}}td,th{{border:1px solid #d4d4d4;padding:.3em .6em}}\n\
         @media (prefers-color-scheme: dark){{body{{background:#181818;color:#e5e5e5}}pre{{background:#262626}}code{{background:#1e3a5f}}}}\n\
         </style>\n</head>\n<body>\n<h1 class=\"note-title\">{t}</h1>\n{html}\n</body>\n</html>\n"
    )
}

/// Nombre de fichero válido en Windows a partir del título.
pub fn file_name(title: &str) -> String {
    let clean: String = title.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = clean.trim_matches(|c| c == '.' || c == ' ').chars().take(80).collect();
    if clean.is_empty() { "Nota".into() } else { clean }
}

/// Formato de «Exportar a…», por la extensión elegida en el diálogo (como el parche del usuario: un solo diálogo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Pdf,
    Markdown,
    Html,
}

pub fn format_of(path: &Path) -> Format {
    match path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
        Some("pdf") => Format::Pdf,
        Some("md") | Some("markdown") | Some("txt") => Format::Markdown,
        _ => Format::Html,
    }
}

const SURF_RESOURCE: &str = "surf://resource/";

/// Cambia cada `surf://resource/<id>` (imágenes guardadas en Mis cosas que usa la nota) por lo que devuelva `f`
/// con el id y el fichero; los que no existen se quedan como estaban.
fn map_resources(html: &str, resources: Option<&Path>, mut f: impl FnMut(&str, &Path) -> Option<String>) -> String {
    let Some(dir) = resources else { return html.to_owned() };
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(i) = rest.find(SURF_RESOURCE) {
        out.push_str(&rest[..i]);
        let after = &rest[i + SURF_RESOURCE.len()..];
        let len = after.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(after.len());
        let id = &after[..len];
        match super::assets::resource_file(dir, id).and_then(|file| f(id, &file)) {
            Some(rep) => out.push_str(&rep),
            None => out.push_str(&rest[i..i + SURF_RESOURCE.len() + len]),
        }
        rest = &after[len..];
    }
    out.push_str(rest);
    out
}

/// HTML y PDF: las imágenes locales van dentro del archivo (`data:`), así el documento se lleva a cualquier sitio.
pub fn embed_resources(html: &str, resources: Option<&Path>) -> String {
    use base64::Engine;
    map_resources(html, resources, |_, file| {
        let bytes = std::fs::read(file).ok()?;
        // Más de 25 MB por imagen no se incrusta (la página se haría inmanejable).
        if bytes.len() > 25 * 1024 * 1024 {
            return None;
        }
        Some(format!("data:{};base64,{}", super::assets::sniff(&bytes), base64::engine::general_purpose::STANDARD.encode(&bytes)))
    })
}

/// Markdown: las imágenes locales se copian junto al archivo, en `<nombre>_archivos/`, con enlace relativo.
fn export_resources_beside(html: &str, resources: Option<&Path>, md_path: &Path) -> String {
    let stem = md_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Nota".into());
    let folder = format!("{stem}_archivos");
    let dir = md_path.with_file_name(&folder);
    map_resources(html, resources, |id, file| {
        let bytes = std::fs::read(file).ok()?;
        let ext = match super::assets::sniff(&bytes) {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            "image/webp" => "webp",
            "image/svg+xml" => "svg",
            _ => "bin",
        };
        std::fs::create_dir_all(&dir).ok()?;
        let name = format!("{id}.{ext}");
        std::fs::write(dir.join(&name), bytes).ok()?;
        // Espacios en la ruta: codificados para que el enlace de Markdown funcione.
        Some(format!("{}/{}", folder.replace(' ', "%20"), name))
    })
}

/// Escribe la nota en HTML o Markdown según la extensión (el PDF lo hace `PdfJob`). `resources` = carpeta de los
/// recursos del perfil, para las imágenes de la nota.
pub fn export_to(path: &Path, title: &str, html: &str, resources: Option<&Path>) -> Result<(), String> {
    let text = match format_of(path) {
        Format::Markdown => super::markdown::to_markdown(title, &export_resources_beside(html, resources, path)),
        _ => export_html(title, &embed_resources(html, resources)),
    };
    std::fs::write(path, text).map_err(|e| e.to_string())
}

/// «Exportar a…»: pregunta dónde y en qué formato con el diálogo de Windows. `Ok(None)` = cancelado.
pub fn ask_export_path(owner: Option<windows::Win32::Foundation::HWND>, title: &str) -> Result<Option<PathBuf>, String> {
    save_dialog(owner, &file_name(title))
}

/// Página que se imprime a PDF: la misma de la exportación HTML con las reglas de impresión que el usuario afinó en
/// su receta (A4, colores de fondo, tablas y títulos sin partir; los bloques de la IA como bloques normales).
fn export_print_html(title: &str, html: &str) -> String {
    let page = export_html(title, html);
    let print = "<style>@page{size:A4;margin:16mm}html,body{-webkit-print-color-adjust:exact;print-color-adjust:exact}\
                 @media print{body{margin:0 auto;background:#fff;color:#373530}}generation,output,prompt{display:block}\
                 loading{display:none}ol{list-style:decimal}table{overflow:visible}tr,td,th{break-inside:avoid}\
                 h1,h2,h3{break-after:avoid}p:has(+ table),p:has(+ ul),p:has(+ ol){break-after:avoid}pre{white-space:pre-wrap}</style>";
    page.replacen("</head>", &format!("{print}\n</head>"), 1)
}

/// Ventana padre (la principal) para el webview oculto que imprime.
struct Parent(windows::Win32::Foundation::HWND);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let h = std::num::NonZeroIsize::new(self.0 .0 as isize).ok_or(raw_window_handle::HandleError::Unavailable)?;
        let raw = raw_window_handle::RawWindowHandle::Win32(raw_window_handle::Win32WindowHandle::new(h));
        // SAFETY: la ventana principal vive más que este webview (se suelta al terminar el trabajo o al salir).
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) })
    }
}

/// Exportación a PDF en curso: un webview oculto con la nota, que se imprime con `PrintToPdf` de WebView2 en cuanto
/// carga. Nunca bloquea la interfaz: `poll` se llama en cada fotograma hasta que devuelve el resultado.
pub struct PdfJob {
    view: wry::WebView,
    pub path: PathBuf,
    loaded: std::sync::Arc<std::sync::atomic::AtomicBool>,
    done: std::sync::Arc<std::sync::Mutex<Option<Result<(), String>>>>,
    started: std::time::Instant,
    printing: bool,
}

impl Drop for PdfJob {
    fn drop(&mut self) {
        crate::web::hide_before_close(&self.view);
    }
}

impl PdfJob {
    pub fn start(web: &mut crate::web::Web, parent: windows::Win32::Foundation::HWND, path: PathBuf, title: &str, html: &str, resources: Option<&Path>, repaint: Option<egui::Context>) -> Result<Self, String> {
        use std::sync::atomic::{AtomicBool, Ordering};
        use wry::WebViewBuilderExtWindows;
        let (ctx, env, args) = web.shared();
        let loaded = std::sync::Arc::new(AtomicBool::new(false));
        let flag = loaded.clone();
        let mut b = wry::WebViewBuilder::new_with_web_context(ctx)
            .with_visible(false)
            .with_focused(false)
            .with_additional_browser_args(args)
            .with_devtools(false)
            // Es solo para imprimir: lo que traiga la nota no ejecuta nada.
            .with_javascript_disabled()
            .with_html(export_print_html(title, &embed_resources(html, resources)))
            .with_on_page_load_handler(move |ev, _| {
                if matches!(ev, wry::PageLoadEvent::Finished) {
                    flag.store(true, Ordering::SeqCst);
                    if let Some(c) = &repaint {
                        c.request_repaint();
                    }
                }
            })
            // Es una copia para imprimir: ni enlaces ni ventanas nuevas.
            .with_navigation_handler(|u| u.starts_with("data:") || u == "about:blank")
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_bounds(wry::Rect { position: wry::dpi::LogicalPosition::new(0, 0).into(), size: wry::dpi::LogicalSize::new(800, 1100).into() });
        if let Some(env) = env {
            b = b.with_environment(env);
        }
        let view = b.build_as_child(&Parent(parent)).map_err(|e| e.to_string())?;
        Ok(Self { view, path, loaded, done: Default::default(), started: std::time::Instant::now(), printing: false })
    }

    /// `Some(resultado)` cuando ha terminado (bien, mal o por tiempo).
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        use std::sync::atomic::Ordering;
        if let Some(r) = self.done.lock().ok().and_then(|mut d| d.take()) {
            return Some(r);
        }
        if !self.printing && self.loaded.load(Ordering::SeqCst) {
            self.printing = true;
            if let Err(e) = self.print() {
                return Some(Err(e));
            }
        }
        (self.started.elapsed() > std::time::Duration::from_secs(30)).then(|| Err("se agotó el tiempo".to_owned()))
    }

    fn print(&self) -> Result<(), String> {
        use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Environment6, ICoreWebView2_7};
        use windows::core::{Interface, HSTRING};
        use wry::WebViewExtWindows;
        let core: ICoreWebView2_7 = self.view.webview().cast().map_err(|e| format!("el motor web no sabe imprimir a PDF ({e})"))?;
        let settings = self.view.environment().cast::<ICoreWebView2Environment6>().ok().and_then(|e| unsafe { e.CreatePrintSettings() }.ok());
        if let Some(s) = &settings {
            unsafe {
                let _ = s.SetShouldPrintBackgrounds(true);
                let _ = s.SetShouldPrintHeaderAndFooter(false);
            }
        }
        let done = self.done.clone();
        let handler = webview2_com::PrintToPdfCompletedHandler::create(Box::new(move |hr, ok| {
            let ok: bool = ok.into();
            if let Ok(mut d) = done.lock() {
                *d = Some(match hr {
                    Ok(()) if ok => Ok(()),
                    Ok(()) => Err("no se pudo escribir el PDF".to_owned()),
                    Err(e) => Err(e.to_string()),
                });
            }
            Ok(())
        }));
        unsafe { core.PrintToPdf(&HSTRING::from(self.path.as_os_str()), settings.as_ref(), &handler) }.map_err(|e| e.to_string())
    }
}

fn save_dialog(owner: Option<windows::Win32::Foundation::HWND>, name: &str) -> Result<Option<PathBuf>, String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileSaveDialog, IFileSaveDialog, SIGDN_FILESYSPATH};
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        d.SetTitle(&HSTRING::from(crate::i18n::tr("Exportar nota"))).map_err(|e| e.to_string())?;
        // Un solo diálogo; el formato sale del tipo elegido (PDF por defecto, como el parche «Exportar a…»).
        let names = [(HSTRING::from("PDF (*.pdf)"), HSTRING::from("*.pdf")), (HSTRING::from("Markdown (*.md)"), HSTRING::from("*.md")), (HSTRING::from("HTML (*.html)"), HSTRING::from("*.html"))];
        let specs: Vec<COMDLG_FILTERSPEC> = names.iter().map(|(n, p)| COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(p.as_ptr()) }).collect();
        d.SetFileTypes(&specs).map_err(|e| e.to_string())?;
        d.SetFileTypeIndex(1).map_err(|e| e.to_string())?;
        d.SetFileName(&HSTRING::from(name)).map_err(|e| e.to_string())?;
        d.SetDefaultExtension(&HSTRING::from("pdf")).map_err(|e| e.to_string())?;
        if d.Show(owner).is_err() {
            return Ok(None);
        }
        let item = d.GetResult().map_err(|e| e.to_string())?;
        let pw = item.GetDisplayName(SIGDN_FILESYSPATH).map_err(|e| e.to_string())?;
        let path = pw.to_string().map_err(|e| e.to_string());
        CoTaskMemFree(Some(pw.0 as *const _));
        let mut path = PathBuf::from(path?);
        // Sin extensión conocida: la del tipo elegido en el diálogo.
        let known = path.extension().is_some_and(|e| ["pdf", "md", "markdown", "txt", "html", "htm"].contains(&e.to_string_lossy().to_ascii_lowercase().as_str()));
        if !known {
            let ext = match d.GetFileTypeIndex().unwrap_or(1) {
                2 => "md",
                3 => "html",
                _ => "pdf",
            };
            let mut os = path.into_os_string();
            os.push(format!(".{ext}"));
            path = PathBuf::from(os);
        }
        Ok(Some(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_keeps_the_note_and_escapes_the_title() {
        let page = export_html("a <b> & c", "<p>hola <strong>mundo</strong></p>");
        assert!(page.contains("<title>a &lt;b&gt; &amp; c</title>"));
        assert!(page.contains("<p>hola <strong>mundo</strong></p>"));
    }

    #[test]
    fn export_format_follows_the_extension() {
        assert_eq!(format_of(Path::new("a.PDF")), Format::Pdf);
        assert_eq!(format_of(Path::new("a.md")), Format::Markdown);
        assert_eq!(format_of(Path::new("a.html")), Format::Html);
        assert_eq!(format_of(Path::new("a")), Format::Html);
        let dir = std::env::temp_dir().join(format!("surf-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let md = dir.join("n.md");
        export_to(&md, "Plan", "<p>uno <strong>dos</strong></p>", None).unwrap();
        assert_eq!(std::fs::read_to_string(&md).unwrap(), "# Plan\n\nuno **dos**\n");
        let html = dir.join("n.html");
        export_to(&html, "Plan", "<p>uno</p>", None).unwrap();
        assert!(std::fs::read_to_string(&html).unwrap().contains("<p>uno</p>"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn note_images_are_embedded_or_copied_beside() {
        let dir = std::env::temp_dir().join(format!("surf-export-img-{}", std::process::id()));
        let res = dir.join("res");
        std::fs::create_dir_all(&res).unwrap();
        let png = [0x89u8, b'P', b'N', b'G', 1, 2, 3];
        std::fs::write(res.join("abc-123"), png).unwrap();
        let note = r#"<p>x</p><img src="surf://resource/abc-123"><img src="surf://resource/no-existe"><img src="https://e.com/a.png">"#;
        let html = embed_resources(note, Some(&res));
        assert!(html.contains("src=\"data:image/png;base64,iVBORwECAw==\""));
        assert!(html.contains("surf://resource/no-existe") && html.contains("https://e.com/a.png"));
        let md_path = dir.join("Mi nota.md");
        export_to(&md_path, "Mi nota", note, Some(&res)).unwrap();
        let md = std::fs::read_to_string(&md_path).unwrap();
        assert!(md.contains("![](Mi%20nota_archivos/abc-123.png)"), "{md}");
        assert_eq!(std::fs::read(dir.join("Mi nota_archivos").join("abc-123.png")).unwrap(), png);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn print_page_keeps_the_note_and_adds_print_rules() {
        let page = export_print_html("T", "<generation><output><p>x</p></output></generation>");
        assert!(page.contains("@page{size:A4"));
        assert!(page.contains("<p>x</p>"));
        assert!(page.find("@page").unwrap() < page.find("</head>").unwrap());
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name("a/b:c*?"), "a b c");
        assert_eq!(file_name("  ..  "), "Nota");
        assert_eq!(file_name("Plan 2026"), "Plan 2026");
    }
}
