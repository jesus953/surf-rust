//! Diálogo de confirmación de Surf como pieza compartida (`dialog.svelte-iaokc6`, spec 23, volcados 18b-18d).
//!
//! Mismo aspecto que el de `desktop/dialog.rs` (de donde sale): caja centrada de 241.5 px (32ch), radio 14, borde
//! 2 px `rgba(72,86,103,.15)`, telón oscuro, cara de Surf al 75 %, título 15.4/500, texto 12.6 al 75 %, botones de
//! 24.5 px «Cancelar» (`rgba(0,0,0,.05)`, con el foco) y el de acción (rojo `rgb(255,77,79)` si es peligroso; azul si
//! no). Añade: ancho a medida, texto que se parte en líneas, una casilla opcional (que puede volver peligrosa la
//! acción y cambiar su texto) y el hueco en la página (`overlays`) para que se vea encima del webview.
//! Escape = cancelar; Intro = confirmar (desde el segundo fotograma, como Surf con el foco en el botón).
use std::time::Instant;

use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke};

use crate::icons::Icons;
use crate::theme;

/// Casilla opcional del diálogo.
pub struct Check {
    pub label: String,
    pub on: bool,
    /// Con la casilla marcada: texto y botón que la sustituyen, y si la acción pasa a ser peligrosa.
    pub lines_on: Vec<String>,
    pub ok_on: String,
    pub danger_on: bool,
}

pub struct Confirm<A> {
    pub title: String,
    pub lines: Vec<String>,
    pub cancel: String,
    pub ok: String,
    pub danger: bool,
    pub width: f32,
    pub check: Option<Check>,
    /// Lo que hay que hacer al confirmar (lo lee quien abre el diálogo).
    #[allow(dead_code)]
    pub action: A,
    opened: Instant,
    frames: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Open,
    Cancel,
    /// Confirmado; `checked` = estado de la casilla (si la hay).
    Confirm { checked: bool },
}

impl<A> Confirm<A> {
    /// Como Surf: acción peligrosa (botón rojo), 241.5 px.
    pub fn new(title: &str, lines: &[&str], ok: &str, action: A) -> Self {
        Self {
            title: title.into(),
            lines: lines.iter().map(|s| s.to_string()).collect(),
            cancel: crate::i18n::tr("Cancelar").into(),
            ok: ok.into(),
            danger: true,
            width: 241.5,
            check: None,
            action,
            opened: Instant::now(),
            frames: 0,
        }
    }
    pub fn safe(mut self) -> Self {
        self.danger = false;
        self
    }
    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }
    pub fn with_check(mut self, c: Check) -> Self {
        self.check = Some(c);
        self
    }

    /// Pinta el diálogo sobre `screen` y añade su caja a `overlays` (hueco en la página web).
    pub fn show(&mut self, ctx: &egui::Context, screen: Rect, icons: &mut Icons, dark: bool, overlays: &mut Vec<(Rect, f32)>) -> Outcome {
        self.frames += 1;
        let t = (self.opened.elapsed().as_secs_f32() / 0.215).clamp(0.0, 1.0);
        let k = 1.0 - (1.0 - t).powi(4);
        if t < 1.0 {
            ctx.request_repaint();
        }
        let (bg, fg, border) = if dark {
            (Color32::from_rgb(30, 33, 40), Color32::WHITE, Color32::from_rgba_unmultiplied(188, 191, 215, 51))
        } else {
            (Color32::from_rgb(233, 234, 240), Color32::BLACK, Color32::from_rgba_unmultiplied(72, 86, 103, 38))
        };
        let checked = self.check.as_ref().is_some_and(|c| c.on);
        let (lines, ok, danger) = match &self.check {
            Some(c) if c.on => (c.lines_on.clone(), c.ok_on.clone(), c.danger_on || self.danger),
            _ => (self.lines.clone(), self.ok.clone(), self.danger),
        };
        let inner_w = self.width - 18.0;
        // `p { text-align: center }`: cada renglón centrado (con `halign` las filas quedan alrededor de x = 0).
        let galleys: Vec<_> = lines
            .iter()
            .map(|l| {
                let mut job = egui::text::LayoutJob::simple(l.clone(), theme::ui(12.6, 400), fg.gamma_multiply(0.75), inner_w - 12.0);
                job.halign = egui::Align::Center;
                ctx.fonts_mut(|f| f.layout_job(job))
            })
            .collect();
        let text_h: f32 = galleys.iter().map(|g| g.size().y.max(18.9)).sum();
        let check_h = if self.check.is_some() { 30.0 } else { 0.0 };
        let h = 12.5 + 58.2 + 9.43 + 23.1 + 3.5 + text_h + check_h + 19.9 + 24.5 + 8.9;
        let rect = Rect::from_center_size(screen.center(), vec2(self.width, h));
        overlays.push((rect, 14.0));
        let mut out = Outcome::Open;
        let mut toggle = false;
        egui::Area::new(egui::Id::unique("surf-kit-confirm")).order(egui::Order::Foreground).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
            ui.set_clip_rect(screen);
            let p = ui.painter().clone();
            // Telón modal: tapa la ventana y se come los clics (sobre la página solo se ve la caja).
            p.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(80, 80, 80, (127.0 * k) as u8));
            let _ = ui.interact(screen, ui.scope_id().with("backdrop"), Sense::click());
            ui.set_opacity(k);
            let p = ui.painter().clone();
            let shadow = egui::epaint::Shadow { offset: [0, 3], blur: 4, spread: 0, color: Color32::from_rgba_unmultiplied(50, 50, 93, 26) };
            p.add(shadow.as_shape(rect, 14.0));
            let shadow = egui::epaint::Shadow { offset: [0, 2], blur: 10, spread: 0, color: Color32::from_black_alpha(26) };
            p.add(shadow.as_shape(rect, 14.0));
            p.rect_filled(rect, 14.0, bg);
            p.rect_stroke(rect, 14.0, Stroke::new(2.0, border), egui::StrokeKind::Inside);
            let inner = rect.shrink(9.0);
            let icon = Rect::from_center_size(pos2(inner.center().x, inner.top() + 3.5 + 10.5 + 18.6), vec2(41.5, 37.2));
            icons.paint(&p, "ask-face", Rect::from_center_size(icon.center(), vec2(37.2, 37.2)), fg.gamma_multiply(0.75));
            let mut y = inner.top() + 3.5 + 58.2 + 9.43;
            p.text(pos2(inner.center().x, y + 23.1 / 2.0), Align2::CENTER_CENTER, &self.title, theme::ui(15.4, 500), fg);
            y += 23.1 + 3.5;
            for g in &galleys {
                let gh = g.size().y.max(18.9);
                p.galley(pos2(inner.center().x, y + (gh - g.size().y) / 2.0), g.clone(), fg);
                y += gh;
            }
            if let Some(c) = &self.check {
                let row = Rect::from_min_size(pos2(inner.left() + 6.0, y + 8.0), vec2(inner.width() - 12.0, 20.0));
                let r = ui.interact(row, ui.scope_id().with("check"), Sense::click());
                let bx = Rect::from_min_size(pos2(row.left(), row.center().y - 7.0), vec2(14.0, 14.0));
                if c.on {
                    p.rect_filled(bx, 3.5, Color32::from_rgb(0x2f, 0x6b, 0xff));
                    p.text(bx.center(), Align2::CENTER_CENTER, "✓", theme::ui(11.0, 700), Color32::WHITE);
                } else {
                    p.rect_stroke(bx, 3.5, Stroke::new(1.2, fg.gamma_multiply(if r.hovered() { 0.8 } else { 0.5 })), egui::StrokeKind::Inside);
                }
                p.text(pos2(bx.right() + 7.0, row.center().y), Align2::LEFT_CENTER, &c.label, theme::ui(12.6, 400), fg);
                if r.clicked() && self.frames > 1 {
                    toggle = true;
                }
            }
            let by = rect.bottom() - 9.0 - 24.5;
            let bw = (inner.width() - 7.0) / 2.0;
            let cancel = Rect::from_min_size(pos2(inner.left(), by), vec2(bw, 24.5));
            let okr = Rect::from_min_size(pos2(inner.left() + bw + 7.0, by), vec2(bw, 24.5));
            let rc = ui.interact(cancel, ui.scope_id().with("cancel"), Sense::click());
            let ro = ui.interact(okr, ui.scope_id().with("ok"), Sense::click());
            let cancel_bg = if rc.hovered() { Color32::from_black_alpha(32) } else { Color32::from_black_alpha(13) };
            let ok_bg = match (danger, ro.hovered()) {
                (true, false) => Color32::from_rgb(255, 77, 79),
                (true, true) => Color32::from_rgb(235, 62, 66),
                (false, false) => Color32::from_rgb(0x2f, 0x6b, 0xff),
                (false, true) => Color32::from_rgb(0x24, 0x5a, 0xe6),
            };
            p.rect_filled(cancel, 7.0, cancel_bg);
            p.rect_filled(okr, 7.0, ok_bg);
            p.text(cancel.center(), Align2::CENTER_CENTER, &self.cancel, theme::ui(12.6, 500), fg);
            p.text(okr.center(), Align2::CENTER_CENTER, &ok, theme::ui(12.6, 500), Color32::WHITE);
            if self.frames > 1 {
                if rc.clicked() {
                    out = Outcome::Cancel;
                }
                if ro.clicked() {
                    out = Outcome::Confirm { checked };
                }
            }
        });
        // La capa de arriba solo pinta, no reserva sitio: sin esta, la caja no abre hueco y queda detrás de la página web.
        egui::Area::new(egui::Id::unique("surf-kit-confirm-hole")).order(egui::Order::Foreground).interactable(false).fixed_pos(rect.min).constrain(false).fade_in(false).show(ctx, |ui| {
            ui.allocate_rect(rect, Sense::hover());
        });
        if toggle {
            if let Some(c) = &mut self.check {
                c.on = !c.on;
            }
        }
        let (esc, enter) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter)));
        if esc {
            out = Outcome::Cancel;
        } else if enter && self.frames > 1 {
            out = Outcome::Confirm { checked };
        }
        out
    }
}
