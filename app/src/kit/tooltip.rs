//! Tooltips de Surf (spec/10-menus-tooltips.md § C):
//! 1. el de los botones de la botonera (melt-ui): caja gris con borde y flecha, debajo del botón, tras 400 ms;
//! 2. el de CSS (`[data-tooltip]`): burbuja negra con triángulo, encima del elemento, tras 500 ms.
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Shape, Stroke};

use super::{arrow_tri, bezier, overlay_polygon, rgba, rrect, text, Out, Shadow};
use crate::theme::ui as uifont;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Tooltip de botón (`[role=tooltip]`), debajo del ancla.
    Button,
    /// Tooltip CSS negro, encima del ancla (`data-tooltip-position="top"`).
    Css,
}

/// Texto del tooltip de cada botón de la barra superior (tal cual en Surf: mezcla idiomas y usa ⌘ también en Windows).
pub fn tool_tip(id: &str) -> Option<&'static str> {
    Some(match id {
        "menu" => crate::i18n::tr("Mostrar opciones del menú"),
        "side" => crate::i18n::en("Toggle Sidebar (⌘ + Shift + B)"),
        "back" => crate::i18n::en("Go back (⌘ + ←)"),
        "fwd" => crate::i18n::en("Go forward (⌘ + →)"),
        "reload" => crate::i18n::en("Reload Page (⌘ + R)"),
        _ => return None,
    })
}

struct Cur {
    key: egui::Id,
    kind: Kind,
    anchor: Rect,
    text: String,
    since: Instant,
    /// Se pulsó sobre el ancla: no vuelve a salir hasta que el ratón salga (`closeOnPointerDown`).
    suppressed: bool,
}

#[derive(Default)]
pub struct Tips {
    cur: Option<Cur>,
    touched: bool,
}

const BTN_DELAY: f32 = 0.4;
const BTN_ANIM: f32 = 0.15;
const CSS_DELAY: f32 = 0.5;
const CSS_ANIM: f32 = 0.2;

impl Tips {
    /// Cada elemento con tooltip llama aquí en cada fotograma con su estado de ratón.
    pub fn offer(&mut self, kind: Kind, key: egui::Id, anchor: Rect, hovered: bool, pressed: bool, text: &str) {
        if !hovered {
            return;
        }
        self.touched = true;
        match &mut self.cur {
            Some(c) if c.key == key => {
                c.anchor = anchor;
                c.suppressed |= pressed;
                if c.text != text {
                    c.text = text.to_owned();
                }
            }
            _ => self.cur = Some(Cur { key, kind, anchor, text: text.to_owned(), since: Instant::now(), suppressed: pressed }),
        }
    }

    /// Cierra el tooltip visible (p. ej. al abrir un menú).
    pub fn hide(&mut self) {
        if let Some(c) = &mut self.cur {
            c.suppressed = true;
        }
    }

    /// Pinta el tooltip pendiente. `fg` = color de texto del tooltip de botón (`--contrast-color` con fondo propio).
    pub fn show(&mut self, ctx: &egui::Context, full: Rect, dark: bool, fg: Color32, out: &mut Out) {
        if !std::mem::take(&mut self.touched) {
            self.cur = None;
        }
        let Some(c) = &self.cur else { return };
        if c.suppressed {
            return;
        }
        let (delay, dur) = if c.kind == Kind::Button { (BTN_DELAY, BTN_ANIM) } else { (CSS_DELAY, CSS_ANIM) };
        let el = c.since.elapsed().as_secs_f32();
        if el < delay {
            ctx.request_repaint_after(Duration::from_secs_f32(delay - el + 0.005));
            return;
        }
        let t = ((el - delay) / dur).clamp(0.0, 1.0);
        if t < 1.0 {
            ctx.request_repaint();
        }
        match c.kind {
            Kind::Button => button_tip(ctx, full, dark, fg, c.anchor, &c.text, t, out),
            Kind::Css => css_tip(ctx, c.anchor, &c.text, t, out),
        }
    }
}

/// Caja `rgb(243,244,246)` con borde `rgb(229,231,235)`, radio 10.5, relleno 10.5, texto 12.25 px peso 500;
/// flecha = rombo de 8 px girado 45° centrado en el borde superior, a la altura del centro del botón.
#[allow(clippy::too_many_arguments)]
fn button_tip(ctx: &egui::Context, full: Rect, dark: bool, fg: Color32, anchor: Rect, label: &str, t: f32, out: &mut Out) {
    let (bg, border) = if dark { (Color32::from_rgb(31, 41, 55), Color32::from_rgb(55, 65, 81)) } else { (Color32::from_rgb(243, 244, 246), Color32::from_rgb(229, 231, 235)) };
    let g = text(ctx, label, uifont(12.25, 600), fg, 0.0, None);
    let size = vec2(g.size().x + 2.0 * 10.5 + 2.0, 17.5 + 2.0 * 10.5 + 2.0);
    // Debajo del botón: 8 de separación + media flecha; centrado y a 8 px como poco de los bordes de la ventana. Si
    // no cabe debajo (botones pegados al borde de abajo, como el globo del chat de la nota), encima y con la flecha
    // hacia abajo, como hace bits-ui al darle la vuelta.
    let x = (anchor.center().x - size.x / 2.0).clamp(full.left() + 8.0, (full.right() - 8.0 - size.x).max(full.left() + 8.0));
    let above = anchor.bottom() + 12.0 + size.y > full.bottom() - 8.0 && anchor.top() - 12.0 - size.y >= full.top() + 8.0;
    let bx = if above { Rect::from_min_size(pos2(x, anchor.top() - 12.0 - size.y), size) } else { Rect::from_min_size(pos2(x, anchor.bottom() + 12.0), size) };
    let tri = if above { arrow_tri(pos2(anchor.center().x, bx.bottom()), 8.0, false) } else { arrow_tri(pos2(anchor.center().x, bx.top()), 8.0, true) };
    // Entrada (flyAndScale de bits-ui): 150 ms, se acerca 8 px desde el botón, escala .95 → 1 y opacidad 0 → 1.
    let e = 1.0 - (1.0 - t).powi(3);
    let dy = if above { -8.0 } else { 8.0 } * (1.0 - e);
    let scale = 0.95 + 0.05 * e;
    let union = bx.union(Rect::from_points(&tri));
    let id = egui::Id::unique("surf-tip-button");
    egui::Area::new(id).order(egui::Order::Tooltip).fixed_pos(union.min).constrain(false).fade_in(false).interactable(false).show(ctx, |ui| {
        ui.set_opacity(e);
        ui.allocate_rect(union, egui::Sense::hover());
        let p = ui.painter().clone();
        // La flecha va debajo de la caja en el DOM: su mitad inferior queda tapada.
        p.add(Shape::convex_polygon(tri.to_vec(), bg, Stroke::NONE));
        p.line_segment([tri[1], tri[0]], Stroke::new(1.0, border));
        p.line_segment([tri[0], tri[2]], Stroke::new(1.0, border));
        rrect(&p, bx, 10.5, bg, Some((1.0, border)));
        p.galley(pos2(bx.left() + 11.5, bx.center().y - g.size().y / 2.0), g.clone(), fg);
    });
    let c = bx.center();
    ctx.set_transform_layer(egui::LayerId::new(egui::Order::Tooltip, id), egui::emath::TSTransform::new(vec2(c.x * (1.0 - scale), c.y * (1.0 - scale) + dy), scale));
    if t >= 1.0 {
        out.overlays.push((bx, 10.5));
        out.edges.push(crate::render::shadow::Edge { rect: bx, radius: 10.5, color: bg.blend(border), bottom: None });
        overlay_polygon(&mut out.overlays, &tri);
        out.shadows.push(Shadow { rect: bx, radius: 10.5, offset: vec2(0.0, 4.0), blur: 6.0, spread: -1.0, color: rgba(0, 0, 0, 0.1) });
        out.shadows.push(Shadow { rect: bx, radius: 10.5, offset: vec2(0.0, 2.0), blur: 4.0, spread: -2.0, color: rgba(0, 0, 0, 0.1) });
    }
}

/// Burbuja `rgba(0,0,0,.95)`, radio 8, relleno `5px 7px`, texto blanco 14 px, alto 27.5, ancho 70–250;
/// triángulo de 12×6 pegado al elemento. Aparece con opacidad 0 → 1 en .2 s.
fn css_tip(ctx: &egui::Context, anchor: Rect, label: &str, t: f32, out: &mut Out) {
    let bg = rgba(0, 0, 0, 0.95);
    let g = text(ctx, label, uifont(14.0, 400), Color32::WHITE, 0.0, Some(250.0 - 14.0));
    let w = (g.size().x + 14.0).clamp(70.0, 250.0);
    let cx = anchor.center().x;
    let bx = Rect::from_min_size(pos2(cx - w / 2.0, anchor.top() - 6.0 - 27.5), vec2(w, 27.5));
    let tri: [Pos2; 3] = [pos2(cx - 6.0, anchor.top() - 6.0), pos2(cx + 6.0, anchor.top() - 6.0), pos2(cx, anchor.top())];
    let e = bezier(0.0, 0.0, 0.58, 1.0, t);
    let union = bx.union(Rect::from_min_max(tri[0], pos2(tri[1].x, tri[2].y)));
    egui::Area::new(egui::Id::unique("surf-tip-css")).order(egui::Order::Tooltip).fixed_pos(union.min).constrain(false).fade_in(false).interactable(false).show(ctx, |ui| {
        ui.set_opacity(e);
        ui.allocate_rect(union, egui::Sense::hover());
        let p = ui.painter().clone();
        rrect(&p, bx, 8.0, bg, None);
        p.add(Shape::convex_polygon(tri.to_vec(), bg, Stroke::NONE));
        let _ = Align2::CENTER_CENTER;
        p.galley(pos2(bx.center().x - g.size().x / 2.0, bx.center().y - g.size().y / 2.0), g.clone(), Color32::WHITE);
    });
    out.overlays.push((bx, 8.0));
    out.edges.push(crate::render::shadow::Edge { rect: bx, radius: 8.0, color: bg.gamma_multiply(e), bottom: None });
    overlay_polygon(&mut out.overlays, &tri);
}
