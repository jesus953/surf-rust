//! Cuadro de pregunta de permisos y de aplicaciones externas.
//!
//! En Surf son cuadros nativos de Electron (`dialog.showMessageBox`: título, mensaje, detalle, casilla y dos botones).
//! Aquí se pintan con el mismo aspecto que el diálogo de confirmación de Surf (`desktop/dialog.rs`: caja de radio 14,
//! borde 2 px, título 15.4/500, texto 12.6 al 75 %, botones de 24.5 px), un poco más ancho porque el detalle lleva
//! la URL, más la casilla del cuadro nativo. No tapa la página entera (encima de la página no se puede pintar
//! translúcido): solo su caja abre hueco en el webview. Escape = no, sin recordar; «Denegar» con la casilla marcada recuerda el «no».
//! También los avisos de las páginas (`alert`, `confirm`, `prompt` y el de salir): con un solo botón, con campo de texto
//! y con Intro = aceptar.
use std::time::Instant;

use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke};

use crate::theme;

pub struct Dialog {
    pub title: String,
    pub lines: Vec<String>,
    pub checkbox: Option<String>,
    pub checked: bool,
    pub cancel: String,
    pub ok: String,
    /// Campo de texto (el de `prompt`), con lo escrito.
    pub input: Option<String>,
    /// Intro acepta (avisos de las páginas; en los permisos no, que el cuadro sale de repente).
    pub enter: bool,
    opened: Instant,
    frames: u32,
}

pub enum Outcome {
    Open,
    /// Escape: no, y nada que recordar.
    Dismiss,
    /// Botón de la izquierda («Denegar» / «Cancelar»).
    No { remember: bool },
    /// Botón de la derecha («Permitir» / «Abrir …»).
    Yes { remember: bool },
}

const W: f32 = 340.0;
const PAD: f32 = 14.0;
/// Lo que tarda el cuadro en hacer caso a los clics.
const GRACE: std::time::Duration = std::time::Duration::from_millis(500);

impl Dialog {
    pub fn new(title: String, lines: Vec<String>, checkbox: Option<String>, cancel: String, ok: String) -> Self {
        Self { title, lines, checkbox, checked: false, cancel, ok, input: None, enter: false, opened: Instant::now(), frames: 0 }
    }

    /// Aviso de una página: Intro acepta y, si `cancel` está vacío, solo hay un botón.
    pub fn page(title: String, lines: Vec<String>, cancel: String, ok: String, input: Option<String>) -> Self {
        Self { input, enter: true, ..Self::new(title, lines, None, cancel, ok) }
    }

    /// Pinta el cuadro centrado en `area` (la zona de la página). Devuelve la respuesta y la caja (para el hueco).
    pub fn show(&mut self, ctx: &egui::Context, area: Rect, dark: bool) -> (Outcome, Rect) {
        self.frames += 1;
        let t = (self.opened.elapsed().as_secs_f32() / 0.215).clamp(0.0, 1.0);
        let k = 1.0 - (1.0 - t).powi(4);
        // El cuadro sale cuando quiere la página: los clics que ya iban de camino no contestan por el usuario.
        let ready = self.frames > 1 && self.opened.elapsed() >= GRACE;
        if t < 1.0 {
            ctx.request_repaint();
        }
        let (bg, fg, border) = if dark {
            (Color32::from_rgb(30, 33, 40), Color32::WHITE, Color32::from_rgba_unmultiplied(188, 191, 215, 51))
        } else {
            (Color32::from_rgb(233, 234, 240), Color32::BLACK, Color32::from_rgba_unmultiplied(72, 86, 103, 38))
        };
        let inner_w = W - 2.0 * PAD;
        let title = ctx.fonts_mut(|f| f.layout(self.title.clone(), theme::ui(15.4, 500), fg, inner_w));
        let body: Vec<_> = self.lines.iter().map(|l| ctx.fonts_mut(|f| f.layout(l.clone(), theme::ui(12.6, 400), fg.gamma_multiply(0.75), inner_w))).collect();
        let check = self.checkbox.as_ref().map(|c| ctx.fonts_mut(|f| f.layout(c.clone(), theme::ui(12.6, 400), fg, inner_w - 22.0)));
        let mut h = PAD + title.size().y + 6.0;
        for g in &body {
            h += g.size().y + 2.0;
        }
        if let Some(c) = &check {
            h += 10.0 + c.size().y.max(16.0);
        }
        if self.input.is_some() {
            h += 10.0 + 28.0;
        }
        h += 16.0 + 24.5 + 10.0;
        let rect = Rect::from_center_size(area.center(), vec2(W, h));
        let mut out = Outcome::Open;
        let checked = &mut self.checked;
        let input = &mut self.input;
        let first = self.frames == 1;
        egui::Area::new(egui::Id::unique("surf-plumb-prompt")).order(egui::Order::Foreground).fixed_pos(rect.min).interactable(true).show(ctx, |ui| {
            ui.set_opacity(k);
            ui.allocate_rect(rect, Sense::click());
            let p = ui.painter().clone();
            p.rect_filled(rect, 14.0, bg);
            p.rect_stroke(rect, 14.0, Stroke::new(2.0, border), egui::StrokeKind::Inside);
            let x = rect.left() + PAD;
            let mut y = rect.top() + PAD;
            p.galley(pos2(x, y), title.clone(), fg);
            y += title.size().y + 6.0;
            for g in &body {
                p.galley(pos2(x, y), g.clone(), fg);
                y += g.size().y + 2.0;
            }
            if let Some(c) = &check {
                y += 10.0;
                let row = Rect::from_min_size(pos2(x, y), vec2(inner_w, c.size().y.max(16.0)));
                let r = ui.interact(row, ui.scope_id().with("check"), Sense::click());
                let bx = Rect::from_min_size(pos2(x, row.center().y - 7.0), vec2(14.0, 14.0));
                let on = *checked;
                p.rect_filled(bx, 3.0, if on { Color32::from_rgb(36, 151, 233) } else if dark { Color32::from_gray(50) } else { Color32::WHITE });
                p.rect_stroke(bx, 3.0, Stroke::new(1.0, if on { Color32::from_rgb(36, 151, 233) } else { fg.gamma_multiply(0.35) }), egui::StrokeKind::Inside);
                if on {
                    let pts = vec![pos2(bx.left() + 3.0, bx.center().y), pos2(bx.left() + 6.0, bx.bottom() - 3.5), pos2(bx.right() - 3.0, bx.top() + 3.5)];
                    p.add(egui::Shape::line(pts, Stroke::new(1.8, Color32::WHITE)));
                }
                p.galley(pos2(x + 22.0, row.center().y - c.size().y / 2.0), c.clone(), fg);
                if r.clicked() && ready {
                    *checked = !*checked;
                }
                if r.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                y += row.height();
            }
            if let Some(text) = input.as_mut() {
                y += 10.0;
                let row = Rect::from_min_size(pos2(x, y), vec2(inner_w, 28.0));
                p.rect_filled(row, 7.0, if dark { Color32::from_gray(45) } else { Color32::WHITE });
                p.rect_stroke(row, 7.0, Stroke::new(1.0, fg.gamma_multiply(0.2)), egui::StrokeKind::Inside);
                let edit = egui::TextEdit::singleline(text).frame(egui::Frame::NONE).font(theme::ui(12.6, 400)).text_color(fg).desired_width(inner_w - 16.0);
                let r = ui.put(row.shrink2(vec2(8.0, 5.0)), edit);
                if first {
                    r.request_focus();
                }
                y += row.height();
            }
            let _ = y;
            let by = rect.bottom() - 10.0 - 24.5;
            let single = self.cancel.is_empty();
            let bw = if single { inner_w } else { (inner_w - 7.0) / 2.0 };
            let cancel = Rect::from_min_size(pos2(x, by), vec2(if single { 0.0 } else { bw }, 24.5));
            let ok = Rect::from_min_size(pos2(if single { x } else { x + bw + 7.0 }, by), vec2(bw, 24.5));
            let rc = ui.interact(cancel, ui.scope_id().with("cancel"), Sense::click());
            let ro = ui.interact(ok, ui.scope_id().with("ok"), Sense::click());
            let cancel_bg = if rc.hovered() { Color32::from_black_alpha(26) } else { Color32::from_black_alpha(13) };
            let ok_bg = if ro.hovered() { Color32::from_rgb(64, 166, 238) } else { Color32::from_rgb(36, 151, 233) };
            if !single {
                p.rect_filled(cancel, 7.0, cancel_bg);
                p.text(cancel.center(), Align2::CENTER_CENTER, &self.cancel, theme::ui(12.6, 500), fg);
            }
            p.rect_filled(ok, 7.0, ok_bg);
            p.text(ok.center(), Align2::CENTER_CENTER, &self.ok, theme::ui(12.6, 500), Color32::WHITE);
            if ready {
                if rc.clicked() {
                    out = Outcome::No { remember: *checked };
                }
                if ro.clicked() {
                    out = Outcome::Yes { remember: *checked };
                }
            }
        });
        // Teclado: Escape = no. Intro NO concede nada (el cuadro sale de repente y el usuario puede estar escribiendo).
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            out = Outcome::Dismiss;
        } else if self.enter && ready && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            out = Outcome::Yes { remember: false };
        }
        (out, rect)
    }
}
