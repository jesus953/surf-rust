//! Guardar en Mis cosas desde la aplicación: pestañas (botón de la fila, menú «Guardar», «Guardar en un contexto»),
//! bytes y archivos (API para el menú contextual de la página y las descargas), archivos soltados y texto pegado.
//! Como Surf (`bookmarkPage` + `Oo`/`F` de `main.read.js`): la página se extrae con el script de `surf-ai`
//! (Readability), se crea o reutiliza el recurso y el botón de la pestaña pasa por «guardando» → «hecho»; si falla,
//! aviso «¡No se ha podido guardar la página!».
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use eframe::egui;
use surf_ai::extract::{page_script, parse_page_result, ExtractOptions};

use super::data::{self, PageInfo};
use super::{Confirm, SaveState};
use crate::web::TabId;
use crate::App;

/// Espera máxima a la extracción de la página (Surf: `waitForAppDetection(3e3)`).
const EXTRACT_TIMEOUT: Duration = Duration::from_millis(3500);
/// El estado del botón vuelve a nada 1,5 s después (`setTimeout(…, 1500)`).
const STATE_HOLD: Duration = Duration::from_millis(1500);

/// Guardado de una pestaña esperando a su extracción.
pub struct Pending {
    pub tab: TabId,
    pub url: String,
    pub title: String,
    pub rx: Option<Receiver<String>>,
    pub started: Instant,
    pub to_space: Option<String>,
}

impl App {
    /// Botón de guardar de la fila de la pestaña: guarda, o si ya está guardada pide borrarla (`remove-bookmark`).
    pub(crate) fn stuff_tab_button(&mut self, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        let (id, url) = (t.id, t.url.clone());
        if self.stuff.tab_state.get(&id).is_some_and(|(s, _)| *s == SaveState::InProgress) {
            return;
        }
        if self.stuff_tab_saved(i) {
            let rid = self.stuff.store().and_then(|s| data::page_saved(s, &url)).map(|r| r.id);
            if let Some(rid) = rid {
                let title = crate::i18n::tr("Borrar de Mis cosas");
                let msg = crate::i18n::tr("¿Seguro que quieres borrar esta página de Mis cosas?");
                self.stuff.confirm = Some(crate::desktop::dialog::Confirm::new(title, &[msg], crate::i18n::tr("Borrar"), Confirm::UnsaveTab(id, rid)));
                return;
            }
        }
        self.stuff_save_tab(i, None);
    }

    /// ¿Está guardada la página de la pestaña `i`? (con caché por URL; se vacía cuando cambia algo).
    pub(crate) fn stuff_tab_saved(&mut self, i: usize) -> bool {
        let Some(url) = self.tabs.get(i).map(|t| t.url.clone()) else { return false };
        if !data::savable_url(&url) {
            return false;
        }
        if let Some(v) = self.stuff.saved_cache.get(&url) {
            return *v;
        }
        let v = self.stuff.store().is_some_and(|s| data::page_saved(s, &url).is_some());
        self.stuff.saved_cache.insert(url, v);
        v
    }

    /// Estado del botón de guardar de la pestaña (guardando / hecho / error), si tiene.
    pub(crate) fn stuff_tab_state(&self, id: TabId) -> Option<SaveState> {
        self.stuff.tab_state.get(&id).map(|(s, _)| *s)
    }

    /// «Guardar» la pestaña `i` (y, si se da, añadirla a un contexto).
    pub(crate) fn stuff_save_tab(&mut self, i: usize, to_space: Option<String>) {
        let Some(t) = self.tabs.get(i) else { return };
        let (id, url, title) = (t.id, t.url.clone(), t.label().to_owned());
        if !data::savable_url(&url) && notes_id(&url).is_none() {
            return;
        }
        if self.stuff.pending.iter().any(|p| p.tab == id) {
            return;
        }
        self.stuff.tab_state.insert(id, (SaveState::InProgress, Instant::now()));
        // Extracción de la página con el script de `surf-ai` (solo si la pestaña tiene página cargada).
        let rx = self.tabs[i].web.as_ref().and_then(|w| {
            let (tx, rx) = channel::<String>();
            let js = page_script(&ExtractOptions { include_html: true, max_chars: 400_000 });
            let ctx = self.stuff.repaint.clone();
            w.view
                .evaluate_script_with_callback(&js, move |res| {
                    let _ = tx.send(res);
                    if let Some(c) = &ctx {
                        c.request_repaint();
                    }
                })
                .ok()
                .map(|_| rx)
        });
        self.stuff.pending.push(Pending { tab: id, url, title, rx, started: Instant::now(), to_space });
    }

    /// Termina un guardado con lo que haya (extracción o nada).
    fn stuff_finish_save(&mut self, p: Pending, extract: Option<surf_ai::extract::PageExtract>) {
        let page = PageInfo { url: p.url.clone(), title: p.title.clone(), extract };
        let active = self.desk.scope().to_owned();
        let to_active = self.settings.save_to_active_context();
        let Some(store) = self.stuff.store() else {
            self.stuff.tab_state.insert(p.tab, (SaveState::Error, Instant::now()));
            self.kit.toasts.error(crate::i18n::tr("¡No se ha podido guardar la página!"));
            return;
        };
        match data::save_page(store, &page) {
            Ok(saved) => {
                let rid = saved.resource.id.clone();
                // «Guardar en el contexto activo» (Ajustes → Avanzado) o el contexto elegido en el desplegable.
                let space = p.to_space.clone().or_else(|| (to_active && !active.is_empty() && !active.starts_with("$$") && store.get_space(&active).ok().flatten().is_some()).then_some(active));
                if let Some(sp) = &space {
                    let _ = data::add_to_space(store, sp, std::slice::from_ref(&rid));
                }
                self.stuff.tab_state.insert(p.tab, (SaveState::Success, Instant::now()));
                if p.to_space.is_some() {
                    self.kit.toasts.success(crate::i18n::tr("¡Guardado en el contexto!"));
                }
                self.mark(&format!("Mis cosas: pestaña guardada ({}, {})", saved.resource.resource_type, if saved.existed { "ya existía" } else { "nueva" }));
                self.stuff.changed();
            }
            Err(e) => {
                self.mark(&format!("Mis cosas: error al guardar: {e}"));
                self.stuff.tab_state.insert(p.tab, (SaveState::Error, Instant::now()));
                self.kit.toasts.error(crate::i18n::tr("¡No se ha podido guardar la página!"));
            }
        }
    }

    /// Una vez por fotograma: extracciones que llegan o caducan, nombres limpios de la IA y estados que expiran.
    pub(crate) fn stuff_frame(&mut self, ctx: &egui::Context) {
        if self.stuff.repaint.is_none() {
            self.stuff.repaint = Some(ctx.clone());
        }
        let mut done = Vec::new();
        let mut k = 0;
        while k < self.stuff.pending.len() {
            let p = &self.stuff.pending[k];
            let got = p.rx.as_ref().and_then(|rx| rx.try_recv().ok());
            let timed_out = p.rx.is_none() || p.started.elapsed() >= EXTRACT_TIMEOUT;
            if got.is_some() || timed_out {
                let p = self.stuff.pending.remove(k);
                let extract = got.and_then(|s| parse_page_result(&s).ok()).filter(|x| !x.data.content_plain.is_empty() || x.data.title.is_some());
                done.push((p, extract));
            } else {
                k += 1;
            }
        }
        for (p, x) in done {
            self.stuff_finish_save(p, x);
        }
        if !self.stuff.pending.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        // Estados del botón: «hecho»/«error» duran 1,5 s.
        let before = self.stuff.tab_state.len();
        self.stuff.tab_state.retain(|_, (s, t)| *s == SaveState::InProgress || t.elapsed() < STATE_HOLD);
        if !self.stuff.tab_state.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(250));
        } else if before > 0 {
            ctx.request_repaint();
        }
        // Limpieza de nombres: el resultado se aplica al momento y otra vez 4,5 s después (parche 29g).
        while let Ok(c) = self.stuff.cleanup_rx.try_recv() {
            self.stuff_apply_cleaned(&c);
            self.stuff.cleanup_wait.push((Instant::now() + Duration::from_millis(4500), c, String::new()));
        }
        let due: Vec<_> = {
            let now = Instant::now();
            let (due, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.stuff.cleanup_wait).into_iter().partition(|(t, _, _)| *t <= now);
            self.stuff.cleanup_wait = keep;
            due
        };
        for (_, c, _) in due {
            self.stuff_apply_cleaned(&c);
        }
        if !self.stuff.cleanup_wait.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    fn stuff_apply_cleaned(&mut self, c: &super::cleanup::Cleaned) {
        let Some(store) = self.stuff.store() else { return };
        let Ok(Some(r)) = store.get_resource(&c.resource_id) else { return };
        if super::cleanup::should_apply(&r.name, c, &r.source_uri) && r.name != c.cleaned {
            let _ = data::rename(store, &c.resource_id, &c.cleaned);
            self.stuff.changed();
        }
    }

    /// API para otras piezas (menú contextual de la página: «Guardar imagen en Mis cosas», descargas, capturas):
    /// guarda `bytes` con su tipo, nombre y URL de origen. `action` = `savedWithAction` de Surf (`page-right-click`,
    /// `download`, `screenshot`…). Aplica «Guardar en el contexto activo» y, solo si `action` es `download`, lanza la
    /// limpieza del nombre si está activa (como Surf). Devuelve el id del recurso.
    #[allow(dead_code)] // Gancho para el menú contextual de página y las descargas (otra pieza).
    pub(crate) fn stuff_save_bytes(&mut self, bytes: Vec<u8>, mime: &str, name: &str, source_url: &str, action: &str, toast: bool) -> Option<String> {
        let tid = toast.then(|| self.kit.toasts.loading(crate::i18n::tr("Guardando en Mis cosas...")));
        let res = self.stuff.store().map(|s| data::save_bytes(s, bytes, mime, name, source_url, action));
        let clean = if action == "download" { name } else { "" };
        self.stuff_after_save(res, clean, source_url, tid)
    }

    /// Archivo del disco (soltado sobre Mis cosas o sobre la pila; `drag/local`).
    /// «Archivo → Importar archivos» (Surf: importar a Mis cosas): cuadro de Windows para elegir uno o varios
    /// archivos; se guardan en Mis cosas como los soltados desde el Explorador. El cuadro va en otro hilo.
    pub(crate) fn stuff_import_dialog(&mut self) {
        if self.stuff.import_rx.is_some() {
            return;
        }
        let owner = self.main_hwnd.map(|h| h.0 as isize).unwrap_or(0);
        let (tx, rx) = std::sync::mpsc::channel();
        let repaint = self.stuff.repaint.clone();
        let title = crate::i18n::tr("Importar archivos a Mis cosas").to_owned();
        let _ = std::thread::Builder::new().name("surf-importar".into()).spawn(move || {
            let _ = tx.send(open_files_dialog(owner, &title));
            if let Some(c) = repaint {
                c.request_repaint();
            }
        });
        self.stuff.import_rx = Some(rx);
    }

    /// Cada fotograma: lo elegido en el cuadro de importar.
    pub(crate) fn stuff_import_poll(&mut self) {
        let Some(rx) = &self.stuff.import_rx else { return };
        let Ok(files) = rx.try_recv() else { return };
        self.stuff.import_rx = None;
        let files: Vec<PathBuf> = files.into_iter().filter(|p| p.is_file()).collect();
        if files.is_empty() {
            return;
        }
        let one = files.len() == 1;
        let mut ok = 0;
        for f in &files {
            if self.stuff_save_file(f, "import/local", one).is_some() {
                ok += 1;
            }
        }
        if !one && ok > 0 {
            self.kit.toasts.success(format!("{ok} {}", crate::i18n::tr("archivos guardados en Mis cosas")));
        }
        self.mark(&format!("mis cosas: importados {ok} de {} archivos", files.len()));
    }

    pub(crate) fn stuff_save_file(&mut self, path: &Path, action: &str, toast: bool) -> Option<String> {
        let tid = toast.then(|| self.kit.toasts.loading(crate::i18n::tr("Guardando en Mis cosas...")));
        let res = self.stuff.store().map(|s| data::save_file(s, path, action));
        // Sin limpieza de nombre: Surf solo la aplica a las descargas (`cleanup_filenames` en el manejador de la
        // descarga); un archivo propio soltado desde el Explorador conserva su nombre y no gasta una llamada a la IA.
        self.stuff_after_save(res, "", "", tid)
    }

    /// Texto pegado (Ctrl+V en Mis cosas): URL → enlace; otro texto → nota.
    pub(crate) fn stuff_save_text(&mut self, text: &str, action: &str) -> Option<String> {
        let tid = self.kit.toasts.loading(crate::i18n::tr("Guardando en Mis cosas..."));
        let res = self.stuff.store().map(|s| data::save_text(s, text, action));
        self.stuff_after_save(res, "", "", Some(tid))
    }

    pub(crate) fn stuff_after_save(&mut self, res: Option<data::Result<surf_store::ResourceItem>>, name: &str, url: &str, tid: Option<u64>) -> Option<String> {
        use crate::kit::toast::ToastKind;
        match res {
            Some(Ok(r)) => {
                // Dentro de un contexto abierto en Mis cosas, lo guardado entra en él; si no, el contexto activo.
                let space = if self.stuff.open { self.stuff.view.space_id().map(str::to_owned) } else { None };
                let active = self.desk.scope().to_owned();
                let space = space.or_else(|| (self.settings.save_to_active_context() && !active.starts_with("$$") && !active.is_empty()).then_some(active));
                if let Some(sp) = space {
                    if let Some(s) = self.stuff.store() {
                        if s.get_space(&sp).ok().flatten().is_some() {
                            let _ = data::add_to_space(s, &sp, std::slice::from_ref(&r.id));
                        }
                    }
                }
                if let Some(t) = tid {
                    self.kit.toasts.update(t, ToastKind::Success, crate::i18n::tr("¡Guardado en Mis cosas!"));
                }
                let tx = self.stuff.cleanup_tx.clone();
                if let Some(c) = self.stuff.repaint.clone() {
                    super::cleanup::spawn(&self.settings, &r.id, name, url, tx, c);
                }
                self.stuff.changed();
                Some(r.id)
            }
            _ => {
                if let Some(t) = tid {
                    self.kit.toasts.update(t, ToastKind::Error, crate::i18n::tr("No se ha podido guardar"));
                }
                None
            }
        }
    }

    /// Confirmado «Borrar de Mis cosas» desde el botón de una pestaña guardada.
    pub(crate) fn stuff_unsave(&mut self, tab: TabId, rid: &str) {
        use crate::kit::toast::ToastKind;
        let t = self.kit.toasts.loading(crate::i18n::tr("Borrando de Mis cosas…"));
        let ok = self.stuff.store().is_some_and(|s| data::delete(s, &[rid.to_owned()]).is_ok());
        if ok {
            self.kit.toasts.update(t, ToastKind::Success, crate::i18n::tr("¡Página borrada de Mis cosas!"));
        } else {
            self.kit.toasts.update(t, ToastKind::Error, crate::i18n::tr("¡No se ha podido borrar la página de Mis cosas!"));
        }
        let _ = tab;
        self.stuff.changed();
    }
}

fn notes_id(url: &str) -> Option<&str> {
    crate::notes::note_of_url(url)
}

impl App {
    /// Icono del botón de guardar de una pestaña según su estado (`OG` de Surf): guardando → giro, hecho → ✓,
    /// error → ✕, ya guardada → marcador relleno (16 px), si no → el de guardar (18 px).
    pub(crate) fn stuff_paint_save_icon(&mut self, p: &egui::Painter, r: egui::Rect, i: usize, tint: egui::Color32) {
        use egui::vec2;
        let id = self.tabs[i].id;
        let (name, size) = match self.stuff_tab_state(id) {
            Some(SaveState::InProgress) => ("spinner", 16.0),
            Some(SaveState::Success) => ("check", 16.0),
            Some(SaveState::Error) => ("tab-close", 16.0),
            None if self.stuff_tab_saved(i) => ("bookmark-filled", 16.0),
            None => ("tab-save-plant", 18.0),
        };
        let rect = egui::Rect::from_center_size(r.center(), vec2(size, size));
        if name == "spinner" {
            // Gira: se pinta con la pluma del escritorio (sabe rotar alrededor del centro).
            let t = self.t0.elapsed().as_secs_f32();
            let ang = (t * 360.0 / 0.8).to_radians();
            let pts: Vec<egui::Pos2> = (0..=20).map(|k| {
                let a = ang + k as f32 / 20.0 * 4.7;
                rect.center() + vec2(a.cos(), a.sin()) * (size / 2.0 - 1.5)
            }).collect();
            p.add(egui::Shape::line(pts, egui::Stroke::new(1.8, tint)));
            p.ctx().request_repaint();
        } else {
            self.icons.paint(p, name, rect, tint);
        }
    }
}

/// Cuadro «Abrir» de Windows con selección múltiple. Devuelve las rutas elegidas (vacío si se cancela).
fn open_files_dialog(owner: isize, title: &str) -> Vec<PathBuf> {
    use windows::core::{HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mut buf = vec![0u16; 64 * 1024];
    let title_w = HSTRING::from(title);
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(owner as *mut _),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        Flags: OFN_EXPLORER | OFN_ALLOWMULTISELECT | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !unsafe { GetOpenFileNameW(&mut ofn) }.as_bool() {
        return Vec::new();
    }
    parse_multiselect(&buf)
}

/// Resultado de `OFN_ALLOWMULTISELECT | OFN_EXPLORER`: «ruta\0» con un solo archivo, o «carpeta\0a\0b\0\0» con varios.
fn parse_multiselect(buf: &[u16]) -> Vec<PathBuf> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, c) in buf.iter().enumerate() {
        if *c == 0 {
            if i == start {
                break;
            }
            parts.push(String::from_utf16_lossy(&buf[start..i]));
            start = i + 1;
        }
    }
    match parts.len() {
        0 => Vec::new(),
        1 => vec![PathBuf::from(&parts[0])],
        _ => parts[1..].iter().map(|n| PathBuf::from(&parts[0]).join(n)).collect(),
    }
}

#[cfg(test)]
mod import_tests {
    #[test]
    fn multiselect_one_and_many() {
        let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let one = [w("C:\\a\\x.png"), vec![0, 0]].concat();
        assert_eq!(super::parse_multiselect(&one), vec![std::path::PathBuf::from("C:\\a\\x.png")]);
        let many = [w("C:\\a"), vec![0], w("x.png"), vec![0], w("y.pdf"), vec![0, 0]].concat();
        assert_eq!(super::parse_multiselect(&many), vec![std::path::PathBuf::from("C:\\a\\x.png"), std::path::PathBuf::from("C:\\a\\y.pdf")]);
    }
}
