//! La app de eframe: primero, si toca, la pantalla de primer arranque (`firstrun`); después, la app de verdad
//! (`App`), creada ya sobre el perfil importado. Todo lo demás se delega tal cual en `App`.
use std::time::Instant;

use super::firstrun::{FirstRun, Start};
use crate::App;

pub struct Shell {
    t0: Instant,
    first: Option<FirstRun>,
    app: Option<App>,
    /// Control de pruebas mientras está la pantalla de primer arranque (luego pasa a la app).
    test: Option<crate::testctl::TestCtl>,
    /// Notas para `surf.log` de antes de que exista la app.
    notes: Vec<String>,
}

impl Shell {
    pub fn new(cc: &eframe::CreationContext<'_>, t0: Instant, start: Start, notes: Vec<String>) -> Self {
        let profile = crate::profile_dir();
        // Solo pruebas: `SURF_ZOOM=1.25|1.5` simula una pantalla al 125 %/150 % sin tocar la escala de Windows.
        if let Some(z) = std::env::var("SURF_ZOOM").ok().and_then(|z| z.parse::<f32>().ok()).filter(|z| (0.5..=3.0).contains(z)) {
            cc.egui_ctx.set_zoom_factor(z);
        }
        match FirstRun::new(profile, start) {
            Some(first) => {
                crate::theme::install_fonts(&cc.egui_ctx);
                cc.egui_ctx.set_theme(egui::Theme::Light);
                Self { t0, first: Some(first), app: None, test: crate::testctl::TestCtl::start(&cc.egui_ctx), notes }
            }
            None => {
                let mut app = App::new(&cc.egui_ctx, t0);
                app.glue_startup(notes);
                Self { t0, first: None, app: Some(app), test: None, notes: Vec::new() }
            }
        }
    }

    fn start_app(&mut self, ctx: &egui::Context) {
        let mut notes = std::mem::take(&mut self.notes);
        if let Some(f) = &mut self.first {
            notes.extend(f.take_log());
        }
        self.first = None;
        let test = self.test.take();
        let mut app = App::new(ctx, self.t0);
        if test.is_some() {
            app.test = test;
        }
        app.glue_startup(notes);
        self.app = Some(app);
        ctx.request_repaint();
    }
}

impl eframe::App for Shell {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(a) = &mut self.app {
            eframe::App::logic(a, ctx, frame);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        crate::life::perf::settle_driver(ui.ctx(), frame);
        if let Some(a) = &mut self.app {
            eframe::App::ui(a, ui, frame);
            return;
        }
        let ctx = ui.ctx().clone();
        let Some(first) = &mut self.first else { return };
        if ctx.input(|i| i.viewport().close_requested()) && first.busy() {
            // A mitad de importar no se cierra (cada parte se instala de golpe, pero mejor terminar).
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if first.ui(ui).is_some() {
            self.start_app(&ctx);
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(a) = &mut self.app {
            eframe::App::raw_input_hook(a, ctx, raw);
            return;
        }
        let Some(t) = &mut self.test else { return };
        for cmd in t.drain(raw) {
            match cmd {
                crate::testctl::Cmd::Shot(path) => {
                    ctx.request_screenshot(move |img| {
                        let _ = image::save_buffer(&path, img.as_raw(), img.width() as u32, img.height() as u32, image::ColorType::Rgba8);
                    });
                    ctx.request_repaint();
                }
                crate::testctl::Cmd::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                _ => {}
            }
        }
    }

    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        if let Some(a) = &mut self.app {
            eframe::App::output_hook(a, ctx, output);
        }
    }

    fn on_exit(&mut self) {
        if let Some(a) = &mut self.app {
            eframe::App::on_exit(a);
        }
    }
}
