//! Enganche del escritorio con `App` (pintado dentro de `ui`, eventos, fondo de ventana). Lo mínimo en `main.rs`.
use eframe::egui;
use egui::{pos2, Rect};

use super::{apply_wallpaper, homescreen_rect, DesktopEvent, Look};
use crate::{wallpaper, App};

impl App {
    /// Abre el escritorio (clic en el nombre del contexto). La página se oculta hasta que se active una pestaña.
    pub(crate) fn open_desktop(&mut self) {
        self.close_bar();
        if let Some(w) = self.active_web() {
            let _ = w.view.focus_parent();
        }
        self.desk.open();
        self.placed = None;
    }

    /// `true` si la pestaña `i` se pinta como activa (con el escritorio visible no hay pestaña activa).
    pub(crate) fn tab_is_active(&self, i: usize) -> bool {
        i == self.active && !self.desk.visible()
    }

    /// Pinta el escritorio en el hueco de la página (`web`) y atiende lo que pida.
    pub(crate) fn desktop(&mut self, ui: &mut egui::Ui, full: Rect, web: Rect, ctx: &egui::Context) {
        // El webview está oculto: que se vuelva a colocar al salir.
        self.placed = None;
        let side = if self.sidebar_hidden || self.horizontal() { 0.0 } else { self.kit.side_w };
        let area = homescreen_rect(full, side);
        let region = Rect::from_min_max(pos2(full.left() + side, web.top()), full.right_bottom());
        let look = Look { dark: self.settings.dark, contrast: self.tk.tab_fg, covered: self.stuff.open };
        self.desk.sync_data(self.stuff.gen);
        let events = self.desk.show(ui, area, region, &mut self.icons, look);
        for ev in events {
            self.desktop_event(ev, ctx);
        }
    }

    fn desktop_event(&mut self, ev: DesktopEvent, ctx: &egui::Context) {
        match ev {
            DesktopEvent::OpenTab { url, active } => self.new_tab(&url, active),
            DesktopEvent::OpenResource { id, path, active } => {
                // GANCHO: hasta que exista el visor de recursos (`surf://resource/<id>`), el fichero se abre en una pestaña.
                match path.filter(|p| p.is_file()) {
                    Some(p) => self.new_tab(&format!("file:///{}", p.display().to_string().replace('\\', "/")), active),
                    None => self.mark(&format!("escritorio: recurso {id} sin fichero")),
                }
            }
            DesktopEvent::Wallpaper(src) => match apply_wallpaper(&self.profile, src.as_deref()) {
                Some(path) => {
                    let max = (ctx.input(|i| i.max_texture_side) as u32).min(3840);
                    let pal = self.ctx_palette();
                    self.wall_rx = Some(wallpaper::load_async(path, max, 2560.0, pal, ctx.clone()));
                }
                None => {
                    self.wall = None;
                    self.retheme(ctx);
                }
            },
            // Mis cosas: detalles, editar título y abrir un contexto.
            DesktopEvent::Details { id } => self.stuff_open_details(&id),
            DesktopEvent::EditTitle { id } => self.stuff_edit_title(&id),
            DesktopEvent::OpenContext { id } => self.stuff_open(Some(crate::stuff::View::Space(id))),
            DesktopEvent::UseInChat { id } => self.chat_use_resources(std::slice::from_ref(&id)),
            // Mayús+clic / «Mininavegador» del menú de la tarjeta (ver `mini/`).
            DesktopEvent::MiniBrowser { id } => {
                if !self.mini_open_resource(&id) {
                    self.mark("escritorio: mininavegador sin URL ni fichero");
                }
            }
            // GANCHOS pendientes (bloc de notas, mininavegador, detalles, chat, contextos, avisos del kit…).
            other => self.mark(&format!("escritorio: {other:?} (pendiente)")),
        }
    }
}
