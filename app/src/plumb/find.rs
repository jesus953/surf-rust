//! Barra «Buscar en la página» (Ctrl+F), la de Surf (`FindInPage`, `.find-wrapper.svelte-4lakr2` en
//! `index-6fc7535d.css`): caja fija arriba a la derecha de la página (`top: 2rem; right: 5rem`), 300 px, relleno 7,
//! radio 11.5, borde `rgba(0,0,0,.1)`, fondo `#fffc` con desenfoque 16 (aquí opaco: encima de la página no se puede
//! pintar translúcido), hueco 14 entre campo, contador «activa/total» y los botones ↑ ↓ ✕ (28×28, radio 8, hover
//! `#f3d8f2`). El campo (14 px, relleno `6 0 6 6`, radio 8) se tiñe `#fbeaf2` con un contorno `#e173a8` de 2 px a 2 px
//! al tener el foco. Teclas: Intro / ↓ siguiente, Mayús+Intro / ↑ anterior, Escape cierra, Retroceso con el campo
//! vacío cierra. Escribir busca de nuevo; vaciar el campo quita los resaltados.
//! El texto de ayuda es «find in page» en Surf (el parche 60 no lo traduce): aquí «Buscar en la página».
use egui::{pos2, vec2, Color32, Key, Rect, Sense, Stroke};

use crate::theme;
use crate::web::TabId;

pub struct FindBar {
    pub tab: TabId,
    pub text: String,
    /// Término de la búsqueda en curso (para saber si Intro es «siguiente» o una búsqueda nueva).
    pub started: String,
    pub count: i32,
    pub active: i32,
    pub focus: bool,
}

pub enum Out {
    None,
    /// El texto cambió: buscar de nuevo (vacío = parar y quitar resaltados).
    Changed,
    Next,
    Prev,
    Close,
}

pub const W: f32 = 300.0;
pub const RADIUS: f32 = 11.5;
const PAD: f32 = 7.0;
const GAP: f32 = 14.0;
const BTN: f32 = 28.0;

impl FindBar {
    pub fn new(tab: TabId) -> Self {
        Self { tab, text: String::new(), started: String::new(), count: 0, active: 0, focus: true }
    }

    /// Caja de la barra dentro de la zona de la página `web`.
    pub fn rect(web: Rect) -> Rect {
        let w = W.min(web.width() * 0.8);
        let h = 2.0 + 2.0 * PAD + 30.0;
        Rect::from_min_size(pos2(web.right() - 70.0 - w, web.top() + 28.0), vec2(w, h))
    }

    pub fn show(&mut self, ctx: &egui::Context, web: Rect) -> (Out, Rect) {
        let rect = Self::rect(web);
        let mut out = Out::None;
        let ink = Color32::from_rgb(20, 20, 20);
        egui::Area::new(egui::Id::unique("surf-find")).order(egui::Order::Foreground).fixed_pos(rect.min).interactable(true).show(ctx, |ui| {
            ui.allocate_rect(rect, Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(rect, RADIUS, Color32::from_rgb(253, 253, 253));
            p.rect_stroke(rect, RADIUS, Stroke::new(1.0, Color32::from_black_alpha(26)), egui::StrokeKind::Inside);
            let inner = rect.shrink(1.0 + PAD);
            // Botones a la derecha.
            let actions_w = 3.0 * BTN + 2.0 * 7.0;
            let ax = inner.right() - actions_w;
            let label = if self.text.is_empty() { String::new() } else { format!("{}/{}", self.active.max(0), self.count.max(0)) };
            let g = ui.painter().layout_no_wrap(label, theme::ui(14.0, 400), ink);
            let res_w = g.size().x;
            let input = Rect::from_min_max(inner.left_top(), pos2(ax - GAP - res_w - GAP, inner.bottom())).shrink2(vec2(0.0, (inner.height() - 30.0) / 2.0));
            p.galley(pos2(ax - GAP - res_w, inner.center().y - g.size().y / 2.0), g, ink);

            // Campo.
            let id = egui::Id::unique("surf-find-input");
            let focused = ui.memory(|m| m.has_focus(id));
            if focused {
                p.rect_stroke(input.expand(2.0 + 1.0), 10.0, Stroke::new(2.0, Color32::from_rgb(0xe1, 0x73, 0xa8)), egui::StrokeKind::Middle);
                p.rect_filled(input, 8.0, Color32::from_rgb(0xfb, 0xea, 0xf2));
            } else {
                p.rect_filled(input, 8.0, Color32::from_rgba_unmultiplied(255, 255, 255, 204));
                p.rect_stroke(input, 8.0, Stroke::new(0.5, Color32::from_black_alpha(13)), egui::StrokeKind::Inside);
            }
            let field = Rect::from_min_max(pos2(input.left() + 6.0, input.top()), input.right_bottom());
            // Las teclas especiales se miran antes de que el campo las procese.
            let (enter, up, down, esc, back) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown), i.key_pressed(Key::Escape), i.key_pressed(Key::Backspace)));
            // Mayús según la propia pulsación (el estado global puede no traerla, p. ej. con el control de pruebas).
            let shift = ui.input(|i| i.modifiers.shift || i.events.iter().any(|e| matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.shift)));
            let was_empty = self.text.is_empty();
            {
                let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(field));
                let v = &mut ui.style_mut().visuals;
                v.override_text_color = Some(ink);
                // egui pinta el marcador con `weak_text_color` (ignora el color del `RichText`).
                v.weak_text_color = Some(Color32::from_rgb(156, 163, 175));
                v.selection.bg_fill = Color32::from_rgba_unmultiplied(225, 115, 168, 90);
                v.selection.stroke = Stroke::new(1.0, ink);
                let te = egui::TextEdit::singleline(&mut self.text)
                    .id(id)
                    // Surf deja «find in page» sin traducir; aquí va en el idioma de la app, gris `rgb(156, 163, 175)` (spec 27).
                    .hint_text(egui::RichText::new(crate::i18n::tr("Buscar en la página")).font(theme::ui(14.0, 400)).color(Color32::from_rgb(156, 163, 175)))
                    .font(theme::ui(14.0, 400))
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width(field.width());
                let r = ui.put(field, te);
                if self.focus {
                    self.focus = false;
                    r.request_focus();
                    if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                        let n = self.text.chars().count();
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                        st.store(ui.ctx(), r.id);
                    }
                }
                let has_focus = r.has_focus() || r.lost_focus();
                if has_focus {
                    if esc {
                        out = Out::Close;
                    } else if (enter && shift) || up {
                        out = Out::Prev;
                    } else if enter || down {
                        out = Out::Next;
                    } else if back && was_empty {
                        out = Out::Close;
                    } else if r.changed() {
                        out = Out::Changed;
                    }
                    // Intro y las flechas no deben sacar el foco del campo.
                    if r.lost_focus() && !esc && !matches!(out, Out::Close) {
                        r.request_focus();
                    }
                } else if r.changed() {
                    out = Out::Changed;
                }
            }

            for (k, what) in ["up", "down", "close"].into_iter().enumerate() {
                let b = Rect::from_min_size(pos2(ax + k as f32 * (BTN + 7.0), inner.center().y - BTN / 2.0), vec2(BTN, BTN));
                let r = ui.interact(b, ui.scope_id().with(("find-btn", k)), Sense::click());
                if r.hovered() {
                    p.rect_filled(b, 8.0, Color32::from_rgb(0xf3, 0xd8, 0xf2));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                // Glifos de texto como en Surf (Segoe UI; «✕» sale de Segoe UI Symbol, como en Chromium).
                let glyph = match what {
                    "up" => "↑",
                    "down" => "↓",
                    _ => "✕",
                };
                p.text(b.center() + vec2(0.0, 0.5), egui::Align2::CENTER_CENTER, glyph, theme::ui(14.0, 400), ink);
                if r.clicked() {
                    out = match what {
                        "up" => Out::Prev,
                        "down" => Out::Next,
                        _ => Out::Close,
                    };
                }
            }
        });
        (out, rect)
    }
}
