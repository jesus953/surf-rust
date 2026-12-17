//! Diálogo de confirmación de Surf (`dialog.svelte-iaokc6`, volcados 18b-18d): «Restablecer escritorio» y «Quitar fondo».
//! Caja de 32ch (241.5 px) centrada en la ventana, radio 14 (1rem), borde 2 px `rgba(72,86,103,.15)`, relleno 7,
//! hueco 9.43; telón `rgba(80,80,80,.5)`; icono de cara a .75; título 15.4/23.1 peso 500; texto 12.6/18.9 al 75 %;
//! botones de 24.5 px (radio 7, 12.6 px peso 500): «Cancelar» `rgba(0,0,0,.05)` y el de peligro `rgb(255,77,79)`.
use std::time::Instant;

use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke};

use crate::icons::Icons;
use crate::theme;

pub struct Confirm<A> {
    pub title: String,
    pub lines: Vec<String>,
    pub cancel: String,
    pub ok: String,
    pub action: A,
    opened: Instant,
    frames: u32,
}

pub enum DialogOutcome {
    Open,
    Cancel,
    Confirm,
}

const W: f32 = 241.5;

impl<A> Confirm<A> {
    pub fn new(title: &str, lines: &[&str], ok: &str, action: A) -> Self {
        Self { title: title.into(), lines: lines.iter().map(|s| s.to_string()).collect(), cancel: crate::i18n::tr("Cancelar").into(), ok: ok.into(), action, opened: Instant::now(), frames: 0 }
    }

    pub fn show(&mut self, ctx: &egui::Context, screen: Rect, icons: &mut Icons, dark: bool) -> DialogOutcome {
        self.frames += 1;
        let t = (self.opened.elapsed().as_secs_f32() / 0.215).clamp(0.0, 1.0);
        let k = 1.0 - (1.0 - t).powi(4);
        if t < 1.0 {
            ctx.request_repaint();
        }
        let (bg, fg, border) = if dark {
            (Color32::from_rgb(30, 33, 40), Color32::WHITE, Color32::from_rgba_unmultiplied(188, 191, 215, 51))
        } else {
            // `--fill: color-mix(base, 55% #fbf5ef)`; con el fondo de las capturas sale `rgb(233,234,240)`.
            (Color32::from_rgb(233, 234, 240), Color32::BLACK, Color32::from_rgba_unmultiplied(72, 86, 103, 38))
        };
        // Alto (volcado 18b, 197.9 px con dos líneas): 12.5 · icono 58.2 · 9.43 · título 23.1 + 3.5 + texto · 19.9 ·
        // botones 24.5 · 8.9.
        // Las líneas largas («¿Seguro que quieres borrar…?») se parten al ancho de la caja (Surf: 32ch).
        let wrap = W - 18.0 - 7.0;
        let galleys: Vec<_> = self
            .lines
            .iter()
            .map(|l| {
                let mut job = egui::text::LayoutJob::simple(l.clone(), theme::ui(12.6, 400), fg.gamma_multiply(0.75), wrap);
                job.halign = egui::Align::Center;
                ctx.fonts_mut(|f| f.layout_job(job))
            })
            .collect();
        let rows: usize = galleys.iter().map(|g| g.rows.len().max(1)).sum();
        let text_h = rows as f32 * 18.9;
        let h = 12.5 + 58.2 + 9.43 + 23.1 + 3.5 + text_h + 19.9 + 24.5 + 8.9;
        let rect = Rect::from_center_size(screen.center(), vec2(W, h));
        let mut out = DialogOutcome::Open;
        egui::Area::new(egui::Id::unique("surf-desktop-dialog")).order(egui::Order::Foreground).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
            ui.set_clip_rect(screen);
            let p = ui.painter().clone();
            // Telón modal: tapa la ventana entera y se come los clics.
            p.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(80, 80, 80, (127.0 * k) as u8));
            let back = ui.interact(screen, ui.scope_id().with("backdrop"), Sense::click());
            let _ = back;
            ui.set_opacity(k);
            let p = ui.painter().clone();
            let shadow = egui::epaint::Shadow { offset: [0, 3], blur: 4, spread: 0, color: Color32::from_rgba_unmultiplied(50, 50, 93, 26) };
            p.add(shadow.as_shape(rect, 14.0));
            let shadow = egui::epaint::Shadow { offset: [0, 2], blur: 10, spread: 0, color: Color32::from_black_alpha(26) };
            p.add(shadow.as_shape(rect, 14.0));
            p.rect_filled(rect, 14.0, bg);
            p.rect_stroke(rect, 14.0, Stroke::new(2.0, border), egui::StrokeKind::Inside);
            let inner = rect.shrink(9.0);
            // Icono (cara de Surf) 41.5×37.2 con 10.5 de relleno vertical.
            let icon = Rect::from_center_size(pos2(inner.center().x, inner.top() + 3.5 + 10.5 + 18.6), vec2(41.5, 37.2));
            icons.paint(&p, "ask-face", Rect::from_center_size(icon.center(), vec2(37.2, 37.2)), fg.gamma_multiply(0.75));
            let mut y = inner.top() + 3.5 + 58.2 + 9.43;
            p.text(pos2(inner.center().x, y + 23.1 / 2.0), Align2::CENTER_CENTER, &self.title, theme::ui(15.4, 500), fg);
            y += 23.1 + 3.5;
            for g in &galleys {
                let n = g.rows.len().max(1) as f32;
                let gh = g.size().y;
                // Cada fila ocupa 18.9 px (interlineado de Surf), centrada en su hueco.
                p.galley(pos2(inner.center().x, y + (18.9 * n - gh) / 2.0), g.clone(), fg.gamma_multiply(0.75));
                y += 18.9 * n;
            }
            let by = rect.bottom() - 9.0 - 24.5;
            let bw = (inner.width() - 7.0) / 2.0;
            let cancel = Rect::from_min_size(pos2(inner.left(), by), vec2(bw, 24.5));
            let ok = Rect::from_min_size(pos2(inner.left() + bw + 7.0, by), vec2(bw, 24.5));
            let rc = ui.interact(cancel, ui.scope_id().with("cancel"), Sense::click());
            let ro = ui.interact(ok, ui.scope_id().with("ok"), Sense::click());
            let cancel_bg = if rc.hovered() { Color32::from_black_alpha(26) } else { Color32::from_black_alpha(13) };
            let ok_bg = if ro.hovered() { Color32::from_rgb(255, 102, 104) } else { Color32::from_rgb(255, 77, 79) };
            p.rect_filled(cancel, 7.0, cancel_bg);
            p.rect_filled(ok, 7.0, ok_bg);
            p.text(cancel.center(), Align2::CENTER_CENTER, &self.cancel, theme::ui(12.6, 500), fg);
            p.text(ok.center(), Align2::CENTER_CENTER, &self.ok, theme::ui(12.6, 500), Color32::WHITE);
            if self.frames > 1 {
                if rc.clicked() {
                    out = DialogOutcome::Cancel;
                }
                if ro.clicked() {
                    out = DialogOutcome::Confirm;
                }
            }
        });
        let (esc, enter) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter)));
        if esc {
            out = DialogOutcome::Cancel;
        } else if enter && self.frames > 1 {
            out = DialogOutcome::Confirm;
        }
        out
    }
}
