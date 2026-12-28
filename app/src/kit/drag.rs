//! Arrastre de pestañas (reordenar en la lista vertical, fijar/desfijar arrastrando a la fila de fijadas) y tirador
//! de ancho de la barra lateral. Datos de Surf (su biblioteca «dragcula» y su CSS):
//! - zona muerta de 5 px; el original se queda en su sitio y un «fantasma» sigue al cursor (clon de la pestaña,
//!   centrado, opacidad 90 %, squircle de radio 20, escala `clamp(245/max(w,h), 0, 1)`; sobre la zona de fijadas
//!   pasa a ser un icono de 38×38);
//! - indicador de destino `#3765ee`: línea de 2 px entre pestañas con un punto en cada extremo; en la fila de
//!   fijadas, barra vertical de 42 px entre celdas;
//! - tirador: 3.5 px al borde derecho, zona de agarre de 10.5 px, morado `rgba(168,85,247,.5)` al pasar; ancho
//!   250–400 y, si se arrastra 75 px por debajo del mínimo, la barra se cierra.
use std::time::Instant;

use eframe::egui;
use egui::{pos2, vec2, Color32, Pos2, Rect, Sense};

use super::{rgba, text, Out, Shadow, SIDE_CLOSE, SIDE_DEFAULT, SIDE_MAX};
use crate::shapes::squircle;
use crate::shortcuts::Action;
use crate::theme::{ui as uifont, PINNED_H};
use crate::web::TabId;
use crate::App;

const DEADZONE: f32 = 5.0;
const INDICATOR: Color32 = Color32::from_rgb(0x37, 0x65, 0xee);
const GHOST_MAX: f32 = 245.0;
const GHOST_ICON: f32 = 38.0;

/// Caja de una pestaña pintada en este fotograma.
#[derive(Clone, Copy)]
pub(crate) struct TabRect {
    pub id: TabId,
    pub rect: Rect,
    pub pinned: bool,
}

pub(crate) struct TabDrag {
    tab: TabId,
    press: Pos2,
    /// Caja de la pestaña al empezar (el fantasma es su clon).
    src: Rect,
    src_pinned: bool,
    /// Ya salió de la zona muerta.
    active: bool,
    /// Centro del fantasma (sigue al cursor con retraso).
    ghost: Pos2,
    last: Instant,
}

#[derive(Clone, Copy)]
enum Target {
    None,
    /// Posición en la lista + altura de la línea.
    List(usize, f32),
    /// Posición en la fila de fijadas + x de la barra (None = fila vacía).
    Pinned(usize, Option<f32>),
    /// Pestañas horizontales (21o): posición entre las pestañas del contexto + x de la barra vertical.
    Row(usize, f32),
}

/// Pestañas horizontales: destino por `x` entre las cajas de `cells` (ordenadas de izquierda a derecha) dentro de
/// `zone`; `None` si el cursor no está en ella.
fn row_target(cells: &[Rect], zone: Rect, pos: Pos2) -> Option<(usize, f32)> {
    if !zone.contains(pos) {
        return None;
    }
    let Some((k, r)) = cells.iter().enumerate().min_by(|a, b| (a.1.center().x - pos.x).abs().total_cmp(&(b.1.center().x - pos.x).abs())) else {
        return Some((0, zone.left() + 3.0));
    };
    let idx = if pos.x > r.center().x { k + 1 } else { k };
    let x = if idx == 0 {
        cells[0].left() - 3.0
    } else if idx == cells.len() {
        cells[idx - 1].right() + 3.0
    } else {
        (cells[idx - 1].right() + cells[idx].left()) / 2.0
    };
    Some((idx, x))
}

impl App {
    /// Llamar con la respuesta de cada pestaña: anota su caja y arranca el arrastre.
    pub(crate) fn kit_tab_drag_events(&mut self, ui: &egui::Ui, i: usize, r: Rect, resp: &egui::Response) {
        let Some(t) = self.tabs.get(i) else { return };
        self.kit.tab_rects.push(TabRect { id: t.id, rect: r, pinned: t.pinned });
        let renaming = self.kit.rename.as_ref().is_some_and(|x| x.tab == t.id);
        if resp.drag_started_by(egui::PointerButton::Primary) && !renaming && !self.kit.modal_open() {
            let press = ui.input(|i| i.pointer.press_origin()).unwrap_or(r.center());
            self.kit.drag = Some(TabDrag { tab: t.id, press, src: r, src_pinned: t.pinned, active: false, ghost: press, last: Instant::now() });
        }
    }

    /// ¿Se está arrastrando esta pestaña? (para no tratar el gesto como clic).
    pub(crate) fn kit_dragging(&self) -> bool {
        self.kit.drag.as_ref().is_some_and(|d| d.active)
    }

    /// Al final de `sidebar()`: guarda la caja de la barra y atiende el tirador de ancho.
    /// `top` = donde empieza el contenido (las fijadas); las zonas de arrastre de pestañas cuentan desde ahí.
    pub(crate) fn kit_sidebar_end(&mut self, ui: &mut egui::Ui, side: Rect, top: f32, peeking: bool) {
        self.kit.side_rect = Some(Rect::from_min_max(pos2(side.left(), top), side.max));
        let handle = Rect::from_min_max(pos2(side.right() - 3.5, side.top()), side.right_bottom());
        let grab = Rect::from_min_max(pos2(side.right() - 10.5, side.top()), side.right_bottom());
        if peeking {
            // Asomada: no redimensiona, y el tirador solo se ve con el ratón encima, como sin asomar (antes se veía
            // siempre y quedaba una raya morada fija en el borde).
            let on = ui.rect_contains_pointer(grab);
            let t = ui.ctx().animate_bool_with_time(egui::Id::unique("surf-side-resize"), on, 0.3);
            if t > 0.0 {
                ui.painter().rect_filled(handle, 0.0, rgba(168, 85, 247, 0.5 * t));
            }
            return;
        }
        let resp = ui.interact(grab, ui.scope_id().with("side-resize"), Sense::drag());
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let x = ui.input(|i| i.pointer.press_origin()).map(|q| q.x).unwrap_or(side.right());
            self.kit.resize = Some((self.kit.side_w, x));
        }
        let mut close = false;
        if let (Some((w0, x0)), Some(q)) = (self.kit.resize, ui.input(|i| i.pointer.latest_pos())) {
            if resp.dragged() {
                let w = w0 + (q.x - x0);
                if w < SIDE_DEFAULT - SIDE_CLOSE {
                    close = true;
                } else {
                    self.kit.side_w = w.clamp(SIDE_DEFAULT, SIDE_MAX);
                }
            }
        }
        if close {
            // Arrastrado muy por debajo del mínimo: la barra se cierra y el ancho vuelve al de fábrica.
            self.kit.resize = None;
            self.kit.side_w = SIDE_DEFAULT;
            let ctx = ui.ctx().clone();
            self.act(Action::ToggleSidebar, &ctx);
            return;
        }
        if resp.drag_stopped() && self.kit.resize.take().is_some() {
            self.touch_session();
        }
        let on = resp.hovered() || self.kit.resize.is_some();
        if on {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
            self.kit.tips.hide();
        }
        let t = ui.ctx().animate_bool_with_time(egui::Id::unique("surf-side-resize"), on, 0.3);
        if t > 0.0 {
            ui.painter().rect_filled(handle, 0.0, rgba(168, 85, 247, 0.5 * t));
        }
    }

    /// Estado del arrastre de pestaña: destino, indicador, fantasma y, al soltar, el movimiento.
    pub(crate) fn kit_drag_update(&mut self, ctx: &egui::Context, out: &mut Out) {
        let rects = std::mem::take(&mut self.kit.tab_rects);
        let side = self.kit.side_rect.take();
        let Some(mut d) = self.kit.drag.take() else { return };
        let (Some(side), Some(i)) = (side, self.tab_index(d.tab)) else { return };
        let (pos, down, esc) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.key_pressed(egui::Key::Escape)));
        if esc {
            return;
        }
        let pos = pos.unwrap_or(d.ghost);
        if !d.active {
            if !down {
                return;
            }
            if pos.distance(d.press) < DEADZONE {
                self.kit.drag = Some(d);
                return;
            }
            d.active = true;
            d.ghost = pos;
            d.last = Instant::now();
        }
        self.kit.tips.hide();

        // Zonas de destino: la fila de fijadas (arriba) y la lista (debajo del selector de contexto).
        let has_row = self.tabs.iter().any(|t| t.pinned);
        let row_bottom = side.top() + if has_row { PINNED_H } else { 0.0 };
        let pin_zone = Rect::from_min_max(pos2(side.left(), side.top() - 6.0), pos2(side.right(), row_bottom + if has_row { 7.0 } else { 14.0 }));
        let list_zone = Rect::from_min_max(pos2(side.left(), row_bottom + 14.0 + 42.0 + 7.0), pos2(side.right(), side.bottom() - 146.0));
        let mut pins: Vec<Rect> = rects.iter().filter(|r| r.pinned && r.id != d.tab).map(|r| r.rect).collect();
        pins.sort_by(|a, b| a.left().total_cmp(&b.left()));
        let mut list: Vec<Rect> = rects.iter().filter(|r| !r.pinned && r.id != d.tab).map(|r| r.rect).collect();
        list.sort_by(|a, b| a.top().total_cmp(&b.top()));

        let horizontal = self.horizontal();
        // Pestañas horizontales: `side` es la barra de 50 px; fijadas y pestañas del contexto van en fila.
        let h_zone = |pinned: bool| {
            rects.iter().filter(|r| r.pinned == pinned).map(|r| r.rect).reduce(|a, b| a.union(b)).map(|z| Rect::from_min_max(pos2(z.left() - 20.0, side.top()), pos2(z.right() + if pinned { 20.0 } else { 60.0 }, side.bottom())))
        };
        let mut row: Vec<Rect> = rects.iter().filter(|r| !r.pinned && r.id != d.tab).map(|r| r.rect).collect();
        row.sort_by(|a, b| a.left().total_cmp(&b.left()));
        let target = if horizontal {
            if let Some((idx, x)) = h_zone(true).and_then(|z| row_target(&pins, z, pos)) {
                Target::Pinned(idx, Some(x))
            } else if let Some((idx, x)) = h_zone(false).and_then(|z| row_target(&row, z, pos)) {
                Target::Row(idx, x)
            } else {
                Target::None
            }
        } else if pin_zone.contains(pos) {
            // Celda más cercana; se inserta detrás si el cursor pasa de su centro.
            match pins.iter().enumerate().min_by(|a, b| (a.1.center().x - pos.x).abs().total_cmp(&(b.1.center().x - pos.x).abs())) {
                None => Target::Pinned(0, None),
                Some((k, r)) => {
                    let idx = if pos.x > r.center().x { k + 1 } else { k };
                    let x = if idx == 0 {
                        pins[0].left() - 3.0
                    } else if idx == pins.len() {
                        pins[idx - 1].right() + 3.0
                    } else {
                        (pins[idx - 1].right() + pins[idx].left()) / 2.0
                    };
                    Target::Pinned(idx, Some(x))
                }
            }
        } else if list_zone.contains(pos) {
            match list.iter().enumerate().min_by(|a, b| (a.1.center().y - pos.y).abs().total_cmp(&(b.1.center().y - pos.y).abs())) {
                None => Target::List(0, list_zone.top() + 3.0),
                Some((k, r)) => {
                    let idx = if pos.y > r.center().y { k + 1 } else { k };
                    let y = if idx == 0 {
                        list[0].top()
                    } else if idx == list.len() {
                        list[idx - 1].bottom()
                    } else {
                        (list[idx - 1].bottom() + list[idx].top()) / 2.0
                    };
                    Target::List(idx, y)
                }
            }
        } else {
            Target::None
        };

        // Pasar por encima del selector de contexto abre el escritorio (Surf: `DragEnter` → escritorio a la vista).
        self.ctx_drag_hover(pos);
        if !down {
            // Soltar: mueve la pestaña a su destino; fuera de la barra, al escritorio o a Mis cosas (`contexts/`).
            match target {
                Target::List(idx, _) | Target::Row(idx, _) => self.kit_set_pinned(i, false, Some(idx)),
                Target::Pinned(idx, _) => self.kit_set_pinned(i, true, Some(idx)),
                Target::None => self.ctx_drop_tab(i, pos, side),
            }
            ctx.request_repaint();
            return;
        }
        let other = matches!(target, Target::None) && self.ctx_drop_ok(pos, side);
        ctx.set_cursor_icon(if matches!(target, Target::None) && !other { egui::CursorIcon::NoDrop } else { egui::CursorIcon::Default });

        // Indicador de destino.
        let ind_id = egui::Id::unique("surf-drop-indicator");
        egui::Area::new(ind_id).order(egui::Order::Foreground).fixed_pos(side.min).constrain(false).fade_in(false).interactable(false).show(ctx, |ui| {
            ui.allocate_rect(side, Sense::hover());
            let p = ui.painter().clone();
            let dot = |c: Pos2| {
                p.circle_filled(c, 3.5, INDICATOR);
                p.circle_filled(c, 1.5, Color32::WHITE);
            };
            match target {
                Target::List(_, y) => {
                    // `top` con transición de .1 s.
                    let y = ctx.animate_value_with_time(ind_id.with("y"), y, 0.1);
                    let w = side.width() - 14.0;
                    let (x0, x1) = (side.left() + 7.0 + w * 0.03, side.right() - 7.0 - w * 0.03);
                    p.line_segment([pos2(x0, y), pos2(x1, y)], egui::Stroke::new(2.0, INDICATOR));
                    dot(pos2(x0, y));
                    dot(pos2(x1, y));
                }
                Target::Row(_, x) => {
                    // Horizontal: barra vertical de la altura de la pestaña (38) entre pestañas.
                    let x = ctx.animate_value_with_time(ind_id.with("x"), x, 0.1);
                    let cy = side.center().y;
                    p.line_segment([pos2(x, cy - 17.0), pos2(x, cy + 17.0)], egui::Stroke::new(2.0, INDICATOR));
                    dot(pos2(x, cy - 17.0));
                    dot(pos2(x, cy + 17.0));
                }
                Target::Pinned(_, Some(x)) => {
                    let x = ctx.animate_value_with_time(ind_id.with("x"), x, 0.1);
                    let cy = if horizontal { side.center().y } else { side.top() + PINNED_H / 2.0 };
                    p.line_segment([pos2(x, cy - 21.0), pos2(x, cy + 21.0)], egui::Stroke::new(2.0, INDICATOR));
                    dot(pos2(x, cy - 21.0));
                    dot(pos2(x, cy + 21.0));
                }
                Target::Pinned(_, None) => {}
                Target::None => {}
            }
            if !has_row && !horizontal {
                // Sin fijadas: franja azul claro donde iría la fila (más marcada con el cursor encima).
                let bar = Rect::from_min_size(pos2(side.left() + 14.0, side.top() + 3.5), vec2(side.width() - 28.0, 7.0));
                let c = if matches!(target, Target::Pinned(..)) { Color32::from_rgb(186, 230, 253) } else { Color32::from_rgb(224, 242, 254) };
                super::rrect(&p, bar, 3.5, c, None);
            }
        });

        // Fantasma: sigue al cursor con un pequeño retraso (transición de 235 ms en Surf).
        let dt = d.last.elapsed().as_secs_f32().min(0.1);
        d.last = Instant::now();
        let k = 1.0 - (-dt / 0.045).exp();
        d.ghost += (pos - d.ghost) * k;
        let over_pins = matches!(target, Target::Pinned(..));
        let ghost_id = egui::Id::unique("surf-drag-ghost");
        let m = ctx.animate_bool_with_time(ghost_id.with("icon"), over_pins, 0.175);
        let full_size = d.src.size();
        let size = vec2(egui::lerp(full_size.x..=GHOST_ICON, m), egui::lerp(full_size.y..=GHOST_ICON, m));
        let scale = (GHOST_MAX / size.x.max(size.y)).clamp(0.0, 1.0);
        let gr = Rect::from_center_size(d.ghost, size);
        let over_web = if horizontal { pos.y > side.bottom() } else { pos.x > side.right() };
        let (fill, fg) = match &self.wall {
            // Sin fondo propio: blanco. Con él: mezcla del color base con negro al 20 % (queda translúcido).
            None => (Color32::WHITE, self.tk.tab_fg),
            Some(w) => {
                let sc = if self.settings.dark { w.dark } else { w.light };
                let a = if over_web { 1.0 } else { 0.6 };
                (crate::colors::hsl(sc.h, (sc.s / 1.2 + 13.3).min(100.0), if self.settings.dark { sc.l / 1.2 } else { (sc.l / 1.2).max(70.0) }, a), self.tk.tab_fg)
            }
        };
        let title = self.tabs[i].label().to_owned();
        let pinned_src = d.src_pinned;
        egui::Area::new(ghost_id).order(egui::Order::Tooltip).fixed_pos(gr.min).constrain(false).fade_in(false).interactable(false).show(ctx, |ui| {
            ui.set_opacity(if over_web { 1.0 } else { 0.9 });
            ui.allocate_rect(gr, Sense::hover());
            let p = ui.painter().clone();
            squircle(&p, gr, 20.0f32.min(size.y / 2.0), 0.33, fill, None);
            if pinned_src || m >= 1.0 {
                self.paint_favicon(&p, Rect::from_center_size(gr.center(), vec2(16.0, 16.0)), i);
            } else {
                // Clon de la fila: favicon a la izquierda y título; al encoger hacia el icono el título se va.
                let fx = egui::lerp(gr.left() + 11.9..=gr.center().x - 8.0, m);
                self.paint_favicon(&p, Rect::from_min_size(pos2(fx, gr.center().y - 8.0), vec2(16.0, 16.0)), i);
                let max_w = gr.width() - 37.7 - 12.0;
                if max_w > 20.0 {
                    let c = fg.gamma_multiply(1.0 - m);
                    let g = text(ui.ctx(), &title, uifont(14.0, 420), c, 0.0, Some(max_w));
                    p.with_clip_rect(gr).galley(pos2(gr.left() + 37.7, gr.center().y - g.size().y / 2.0), g, c);
                }
            }
        });
        let c = gr.center();
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Tooltip, ghost_id), egui::emath::TSTransform::new(vec2(c.x * (1.0 - scale), c.y * (1.0 - scale)), scale));
        let shown = Rect::from_center_size(c, size * scale);
        out.overlays.push((shown, (20.0f32.min(size.y / 2.0) * scale - 3.0).max(0.0)));
        out.shadows.push(Shadow { rect: shown, radius: 20.0 * scale, offset: vec2(0.0, 2.0), blur: 2.0, spread: -1.0, color: rgba(0, 0, 0, 0.09) });

        self.kit.drag = Some(d);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod row_tests {
    use super::*;

    #[test]
    fn horizontal_drop_position_follows_the_cursor_x() {
        let cells = [Rect::from_min_size(pos2(100.0, 6.0), vec2(200.0, 38.0)), Rect::from_min_size(pos2(307.0, 6.0), vec2(200.0, 38.0))];
        let zone = Rect::from_min_max(pos2(80.0, 0.0), pos2(570.0, 50.0));
        assert_eq!(row_target(&cells, zone, pos2(120.0, 25.0)), Some((0, 97.0)));
        assert_eq!(row_target(&cells, zone, pos2(250.0, 25.0)), Some((1, 303.5)));
        assert_eq!(row_target(&cells, zone, pos2(500.0, 25.0)), Some((2, 510.0)));
        // Fuera de la barra (en la página): sin destino en la fila.
        assert_eq!(row_target(&cells, zone, pos2(250.0, 80.0)), None);
    }
}
