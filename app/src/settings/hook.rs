//! Enlace de la ventana de Ajustes con la principal (`impl App`): abrirla, aplicar en vivo lo que cambia y guardarlo,
//! el fondo de cristal y el control de pruebas.
use std::time::Duration;

use super::{viewport_id, Backdrop, Request};
use crate::App;

impl App {
    /// Ajustes → abrir (☰, Ctrl+,).
    pub(crate) fn open_settings(&mut self, ctx: &egui::Context) {
        self.setwin.open(ctx, &self.settings);
        self.settings_backdrop(ctx, true);
    }

    /// Recoge lo que ha cambiado la ventana de Ajustes y lo aplica. Va en `App::logic`, que eframe llama también
    /// cuando la ventana principal está tapada u oculta (entonces no hay `ui`).
    pub(crate) fn settings_logic(&mut self, ctx: &egui::Context) {
        if let Some(new) = self.setwin.take_changed() {
            self.apply_settings(new, ctx);
        }
        for r in self.setwin.take_requests() {
            match r {
                Request::OpenUrl(url) => self.new_tab(&url, true),
                Request::ImportSurf => self.glue_reimport_prompt(),
            }
        }
    }

    /// Mantiene viva la ventana de Ajustes: llamar en cada `ui` de la principal.
    pub(crate) fn settings_frame(&mut self, ctx: &egui::Context) {
        if self.setwin.is_open() {
            self.settings_backdrop(ctx, false);
            self.setwin.show(ctx);
        }
    }

    /// Aplica unos ajustes nuevos en vivo y los guarda.
    pub(crate) fn apply_settings(&mut self, new: super::Settings, ctx: &egui::Context) {
        let ch = self.settings.diff(&new);
        if !ch.any() {
            return;
        }
        self.settings = new;
        if ch.language {
            crate::i18n::set_lang(self.settings.language);
        }
        if ch.theme {
            self.retheme(ctx);
            self.settings_backdrop(ctx, true);
        }
        if ch.topbar {
            self.topbar_until = None;
            self.placed = None;
        }
        self.settings.save(&self.profile);
        // Si el cambio vino de otro sitio (menú ☰, orientación, contextos…), la ventana de Ajustes abierta lo recibe;
        // si no, su copia vieja lo desharía con el siguiente clic.
        self.setwin.sync(&self.settings);
        self.mark(&format!("ajustes aplicados: {ch:?}"));
        ctx.request_repaint();
    }

    /// Fondo de cristal de la ventana de Ajustes: el fondo de escritorio desenfocado (≈ `blur(32px) saturate(1.4)`
    /// a tamaño de la ventana) y teñido con `--sg-tint`. Se rehace al cambiar de tema o de modo de Windows.
    fn settings_backdrop(&mut self, ctx: &egui::Context, force: bool) {
        let preset = self.settings.theme_preset;
        let system_dark = ctx.input(|i| i.raw.system_theme) == Some(egui::Theme::Dark);
        let key = (preset, system_dark, self.wall.is_some());
        if !force && self.setwin_backdrop_key == Some(key) {
            return;
        }
        self.setwin_backdrop_key = Some(key);
        let b = match (&self.wall, preset.is_glass()) {
            (Some(w), true) => {
                // `blur30` está desenfocado para una ventana de 2560 px; la de Ajustes mide ~1100 (con el margen de
                // −60 px): hace falta más desenfoque relativo.
                let extra = image::imageops::blur(&w.blur30, 8.5);
                let img = crate::wallpaper::glass_panel(&extra, super::ui::glass_tint(preset, system_dark));
                let aspect = img.width() as f32 / img.height().max(1) as f32;
                Some(Backdrop { texture: ctx.load_texture("settings-backdrop", img, egui::TextureOptions::LINEAR), aspect })
            }
            _ => None,
        };
        self.setwin.set_backdrop(b);
    }

    /// `raw_input_hook` de la ventana de Ajustes: órdenes de prueba con `"win":"settings"` y filtro modal del kit.
    pub(crate) fn settings_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(t) = &mut self.test {
            let before = raw.events.len();
            let cmds = t.drain_for(crate::testctl::Target::Settings, raw);
            // Repintar solo si llegó algo: repintar Ajustes en cada fotograma deja a la ventana principal sin
            // `WM_PAINT` (Windows sirve antes el de esta) y la principal deja de pintar y de cerrar esta ventana.
            let busy = raw.events.len() != before || !cmds.is_empty() || t.has_pending(crate::testctl::Target::Settings);
            for cmd in cmds {
                match cmd {
                    crate::testctl::Cmd::Shot(path) => {
                        let cb = egui::ScreenshotCallback::new(move |img: std::sync::Arc<egui::ColorImage>| {
                            let _ = image::save_buffer(&path, img.as_raw(), img.width() as u32, img.height() as u32, image::ColorType::Rgba8);
                        });
                        ctx.send_viewport_cmd_to(viewport_id(), egui::ViewportCommand::Screenshot(cb));
                    }
                    crate::testctl::Cmd::Quit => {
                        self.setwin.close();
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                    }
                    crate::testctl::Cmd::SettingsPage(p) => {
                        if let Some(p) = super::Page::parse(&p) {
                            self.setwin.set_page(p);
                        }
                    }
                    _ => {}
                }
            }
            if busy {
                ctx.request_repaint_of(viewport_id());
            }
        }
        self.setwin.filter_input(raw);
    }

    /// Desde el `raw_input_hook` de la principal: si hay órdenes para Ajustes, despertar a esa ventana (o abrirla).
    pub(crate) fn settings_wake_for_tests(&mut self, ctx: &egui::Context) {
        let Some(t) = &mut self.test else { return };
        if t.has_pending(crate::testctl::Target::Settings) {
            if self.setwin.is_open() {
                ctx.request_repaint_of(viewport_id());
                ctx.request_repaint_after_for(Duration::from_millis(30), viewport_id());
            } else {
                t.discard(crate::testctl::Target::Settings);
            }
        }
    }
}
