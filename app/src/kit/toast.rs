//! Toasts de Surf (componente `Toast` de su hoja `index-*.css` y su servicio de avisos): pastillas arriba, centradas,
//! apiladas cada 50 px con la más nueva arriba. Entran creciendo desde escala 0 con un muelle de 0.5884 s, se van
//! encogiendo a .9 y se quitan a los 300 ms. Por defecto duran 3 s (el ratón encima para el reloj); las de carga
//! se quedan hasta que alguien las cambia o las cierra.
// Parte de esta API todavía no tiene quien la llame (menú ⋮ de notas, selector de notas, avisos de otras piezas).
#![allow(dead_code)]
use std::time::Instant;

use eframe::egui;
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke};

use super::{rgba, rrect, snap, text, Out, Shadow};
use crate::colors::Scheme;
use crate::icons::Icons;
use crate::theme::ui as uifont;

/// `transition-timing-function: linear(...)` del toast (muelle con rebote; un valor por cada 1 % del recorrido).
const SPRING: [f32; 95] = [0.0, 0.006959, 0.026335, 0.056008, 0.094036, 0.138652, 0.188268, 0.241462, 0.296979, 0.353718, 0.410728, 0.467196, 0.522437, 0.575887, 0.627088, 0.675684, 0.721406, 0.764064, 0.803537, 0.839769, 0.872751, 0.902525, 0.929165, 0.95278, 0.973503, 0.991484, 1.00689, 1.0199, 1.03069, 1.03946, 1.04637, 1.05163, 1.0554, 1.05785, 1.05915, 1.05946, 1.05891, 1.05765, 1.0558, 1.05346, 1.05075, 1.04776, 1.04457, 1.04125, 1.03787, 1.03448, 1.03113, 1.02787, 1.02471, 1.02169, 1.01882, 1.01614, 1.01363, 1.01131, 1.00919, 1.00726, 1.00552, 1.00397, 1.00259, 1.00139, 1.00034, 0.999452, 0.998701, 0.99808, 0.997578, 0.997184, 0.996887, 0.996676, 0.996542, 0.996475, 0.996466, 0.996506, 0.996588, 0.996703, 0.996846, 0.99701, 0.99719, 0.997382, 0.99758, 0.997781, 0.997982, 0.998181, 0.998374, 0.998561, 0.998739, 0.998908, 0.999066, 0.999213, 0.999349, 0.999473, 0.999586, 0.999688, 0.999778, 0.999858, 0.999928];
const DURATION: f32 = 0.5884;
const TIMEOUT: f32 = 3.0;
const OUTRO: f32 = 0.3;
const STEP: f32 = 50.0;
const TOP: f32 = 14.0;
const PAD: f32 = 7.0;
const GAP: f32 = 7.0;
const ICON: f32 = 22.0;
const RADIUS: f32 = 13.0;
const HEIGHT: f32 = ICON + 2.0 * PAD + 2.0;

fn spring(t: f32) -> f32 {
    // Un valor por cada 1 % hasta el 94 %; de ahí al final ya vale 1.
    let x = t.clamp(0.0, 1.0) * 100.0;
    let k = x.floor() as usize;
    if k + 1 >= SPRING.len() {
        return 1.0;
    }
    SPRING[k] + (SPRING[k + 1] - SPRING[k]) * (x - k as f32)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToastKind {
    Success,
    Error,
    Warning,
    Info,
    Loading,
}

impl ToastKind {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "success" => Self::Success,
            "error" => Self::Error,
            "warning" => Self::Warning,
            "info" => Self::Info,
            "loading" => Self::Loading,
            _ => return None,
        })
    }
}

/// Propiedad con transición de muelle: al cambiar el destino arranca desde el valor del momento.
#[derive(Clone, Copy)]
struct Anim {
    from: f32,
    to: f32,
    start: Instant,
}

impl Anim {
    fn new(v: f32) -> Self {
        Self { from: v, to: v, start: Instant::now() }
    }
    fn get(&self) -> f32 {
        self.from + (self.to - self.from) * spring(self.start.elapsed().as_secs_f32() / DURATION)
    }
    fn set(&mut self, to: f32) {
        if (to - self.to).abs() > 0.001 {
            self.from = self.get();
            self.to = to;
            self.start = Instant::now();
        }
    }
    fn moving(&self) -> bool {
        self.start.elapsed().as_secs_f32() < DURATION && (self.from - self.to).abs() > 0.001
    }
}

struct Toast {
    id: u64,
    kind: ToastKind,
    text: String,
    /// De carga pero en pausa: la rueda no gira (y no hace falta repintar).
    still: bool,
    /// Botón de acción (`{action: {label, handler}}` de Surf): texto y dato para quien lo atienda.
    action: Option<(String, u64)>,
    /// Segundos que le quedan (None = no caduca).
    left: Option<f32>,
    /// Momento en que empezó a irse.
    outro: Option<Instant>,
    born: Instant,
    y: Anim,
    scale: Anim,
    width: Anim,
    opacity: Anim,
}

pub struct Toasts {
    items: Vec<Toast>,
    next: u64,
    last: Instant,
    /// Clic derecho sobre un toast: (id, punto). Lo recoge quien tenga un menú para él (descargas, `plumb/`).
    secondary: Option<(u64, egui::Pos2)>,
    /// Botón de acción pulsado: (id del toast, dato de la acción).
    acted: Option<(u64, u64)>,
}

impl Default for Toasts {
    fn default() -> Self {
        Self { items: Vec::new(), next: 1, last: Instant::now(), secondary: None, acted: None }
    }
}

impl Toasts {
    /// Añade un toast y devuelve su identificador (para `update` / `dismiss`).
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>) -> u64 {
        let id = self.next;
        self.next += 1;
        let left = if kind == ToastKind::Loading { None } else { Some(TIMEOUT) };
        // Estado `.starting`: escala 0, arriba del todo, ancho 0 y transparente.
        self.items.insert(0, Toast { id, kind, text: text.into(), still: false, action: None, left, outro: None, born: Instant::now(), y: Anim::new(0.0), scale: Anim::new(0.0), width: Anim::new(0.0), opacity: Anim::new(0.0) });
        id
    }
    pub fn success(&mut self, text: impl Into<String>) -> u64 {
        self.push(ToastKind::Success, text)
    }
    /// Toast con un botón de acción a la derecha del texto (p. ej. «Cambiar» al mover una pestaña de contexto).
    /// Al pulsarlo, el toast se va y `take_action` devuelve `(id, data)`.
    pub fn with_action(&mut self, kind: ToastKind, text: impl Into<String>, label: impl Into<String>, data: u64) -> u64 {
        let id = self.push(kind, text);
        if let Some(t) = self.items.iter_mut().find(|t| t.id == id) {
            t.action = Some((label.into(), data));
        }
        id
    }
    /// Último botón de acción pulsado (se vacía al leerlo).
    pub fn take_action(&mut self) -> Option<(u64, u64)> {
        self.acted.take()
    }
    pub fn error(&mut self, text: impl Into<String>) -> u64 {
        self.push(ToastKind::Error, text)
    }
    pub fn warning(&mut self, text: impl Into<String>) -> u64 {
        self.push(ToastKind::Warning, text)
    }
    pub fn info(&mut self, text: impl Into<String>) -> u64 {
        self.push(ToastKind::Info, text)
    }
    /// Toast de carga: no caduca; termínalo con `update` (p. ej. a `Success`) o `dismiss`.
    pub fn loading(&mut self, text: impl Into<String>) -> u64 {
        self.push(ToastKind::Loading, text)
    }
    /// Cambia tipo y texto de un toast vivo y reinicia su reloj.
    pub fn update(&mut self, id: u64, kind: ToastKind, text: impl Into<String>) {
        if let Some(t) = self.items.iter_mut().find(|t| t.id == id && t.outro.is_none()) {
            t.kind = kind;
            t.text = text.into();
            t.left = if kind == ToastKind::Loading { None } else { Some(TIMEOUT) };
        }
    }
    pub fn set_still(&mut self, id: u64, still: bool) {
        if let Some(t) = self.items.iter_mut().find(|t| t.id == id) {
            t.still = still;
        }
    }
    pub fn dismiss(&mut self, id: u64) {
        if let Some(t) = self.items.iter_mut().find(|t| t.id == id && t.outro.is_none()) {
            t.outro = Some(Instant::now());
        }
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    /// Último clic derecho sobre un toast (se vacía al leerlo).
    pub fn take_secondary_click(&mut self) -> Option<(u64, egui::Pos2)> {
        self.secondary.take()
    }

    /// `scheme` = colores del fondo de escritorio (`body.custom`), si lo hay.
    pub fn show(&mut self, ctx: &egui::Context, full: Rect, icons: &mut Icons, dark: bool, scheme: Option<Scheme>, out: &mut Out) {
        let dt = self.last.elapsed().as_secs_f32().min(0.25);
        self.last = Instant::now();
        self.items.retain(|t| !t.outro.is_some_and(|o| o.elapsed().as_secs_f32() >= OUTRO));
        if self.items.is_empty() {
            return;
        }
        // Colores: `--fill` y su borde (mezcla con el inverso al 25 %).
        let mix = |a: Color32, b: Color32, t: f32| Color32::from_rgb(egui::lerp(a.r() as f32..=b.r() as f32, t).round() as u8, egui::lerp(a.g() as f32..=b.g() as f32, t).round() as u8, egui::lerp(a.b() as f32..=b.b() as f32, t).round() as u8);
        let (toward, inverse) = if dark { (Color32::BLACK, Color32::WHITE) } else { (Color32::WHITE, Color32::BLACK) };
        let (fill, fg) = match scheme {
            Some(sc) => (mix(crate::colors::hsl(sc.h, sc.s, sc.l, 1.0), toward, 0.55), sc.contrast),
            None if dark => (Color32::BLACK, Color32::WHITE),
            None => (Color32::from_rgb(0xfb, 0xf5, 0xef), Scheme::default().contrast),
        };
        let border = mix(fill, inverse, 0.25);
        let text_fg = fg.gamma_multiply(0.8);
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let cx = full.center().x;
        let mut moving = false;
        let mut closing: Option<u64> = None;
        let mut acted: Option<(u64, u64)> = None;

        // `--i`: 0 para la más nueva. Las que se van conservan su sitio.
        for (i, t) in self.items.iter_mut().enumerate() {
            let g = text(ctx, &t.text, uifont(14.0, 600), text_fg, 0.006, None);
            let icon_w = if t.kind == ToastKind::Loading { 18.0 } else { ICON };
            // Botón de acción: 12.6 px/500 con relleno 3.5 7, tras el texto.
            let ag = t.action.as_ref().map(|(l, _)| text(ctx, l, uifont(12.6, 500), fg, 0.0, None));
            let action_w = ag.as_ref().map(|g| GAP + g.size().x + 14.0).unwrap_or(0.0);
            let full_w = 2.0 + 2.0 * PAD + icon_w + GAP + g.size().x + action_w;
            match t.outro {
                None => {
                    t.y.set(TOP + i as f32 * STEP);
                    t.scale.set(1.0);
                    t.width.set(1.0);
                    t.opacity.set(1.0);
                }
                Some(_) => {
                    t.y.set(TOP / 2.0 + i as f32 * STEP);
                    t.scale.set(0.9);
                    t.width.set(0.0);
                    t.opacity.set(0.0);
                }
            }
            let (y, scale, wf, op) = (t.y.get(), t.scale.get(), t.width.get().max(0.0), t.opacity.get().clamp(0.0, 1.0));
            moving |= t.y.moving() || t.scale.moving() || t.width.moving() || t.opacity.moving() || t.outro.is_some();
            let w = (full_w * wf).max(2.0);
            let bx = Rect::from_min_size(pos2(cx - w / 2.0, full.top() + y), vec2(w, HEIGHT));
            // Caja en pantalla tras la escala (origen arriba en el centro).
            let shown = Rect::from_min_size(pos2(cx - w * scale / 2.0, bx.top()), vec2(w, HEIGHT) * scale);
            let hovered = t.outro.is_none() && pointer.is_some_and(|q| shown.expand2(vec2(8.0, 8.0)).contains(q));
            if let (Some(left), false) = (t.left.as_mut(), hovered) {
                // El reloj solo corre sin el ratón encima.
                if t.outro.is_none() {
                    *left -= dt;
                    if *left <= 0.0 {
                        t.outro = Some(Instant::now());
                    }
                    moving = true;
                }
            }
            let id = egui::Id::unique(("surf-toast", t.id));
            let close_r = Rect::from_center_size(pos2(bx.right() + 7.0 - 12.0, bx.top() - 7.0 + 12.0), vec2(24.0, 24.0));
            let area = bx.union(close_r);
            let kind = t.kind;
            let tid = t.id;
            let action_data = t.action.as_ref().map(|a| a.1);
            let mut right_click = None;
            let still = t.still;
            let spin = if still { 0.0 } else { t.born.elapsed().as_secs_f32() };
            egui::Area::new(id).order(egui::Order::Tooltip).fixed_pos(area.min).constrain(false).fade_in(false).show(ctx, |ui| {
                ui.set_opacity(op);
                ui.allocate_rect(area, Sense::hover());
                let body = ui.interact(bx, ui.scope_id().with("body"), Sense::click());
                if body.secondary_clicked() {
                    right_click = body.interact_pointer_pos().map(|q| (tid, q));
                }
                let p = ui.painter().clone();
                rrect(&p, bx, RADIUS, fill, Some((1.0, border)));
                let pc = p.with_clip_rect(bx.shrink(1.0));
                let content_left = cx - full_w / 2.0 + 1.0 + PAD;
                let cy = bx.center().y;
                match kind {
                    ToastKind::Loading => {
                        // Rueda de 18 px: aro al 25 % y un cuarto al 75 % que da una vuelta por segundo.
                        let c = pos2(content_left + 9.0, cy);
                        pc.circle_stroke(c, 7.5, Stroke::new(3.0, fg.gamma_multiply(0.25)));
                        let a0 = spin * std::f32::consts::TAU + std::f32::consts::PI;
                        let pts: Vec<egui::Pos2> = (0..=12).map(|k| a0 + k as f32 / 12.0 * std::f32::consts::FRAC_PI_2).map(|a| pos2(c.x + 7.5 * a.cos(), c.y + 7.5 * a.sin())).collect();
                        pc.add(egui::Shape::line(pts, Stroke::new(3.0, fg.gamma_multiply(0.75))));
                    }
                    _ => {
                        let (name, color) = match kind {
                            ToastKind::Success => ("toast-success", Color32::from_rgb(0x3c, 0xb3, 0x71)),
                            ToastKind::Error => ("toast-error", Color32::from_rgb(0xcd, 0x5c, 0x5c)),
                            ToastKind::Warning => ("toast-warning", Color32::from_rgb(0xff, 0x8c, 0x00)),
                            _ => ("toast-info", Color32::from_rgb(0x87, 0xce, 0xeb)),
                        };
                        icons.paint(&pc, name, snap(Rect::from_min_size(pos2(content_left, cy - ICON / 2.0), vec2(ICON, ICON))), color);
                    }
                }
                pc.galley(pos2(content_left + icon_w + GAP, cy - g.size().y / 2.0), g.clone(), text_fg);
                if let (Some(ag), Some(data)) = (ag.clone(), action_data) {
                    let ar = Rect::from_min_size(pos2(content_left + icon_w + GAP + g.size().x + GAP, cy - (ag.size().y + 7.0) / 2.0), ag.size() + vec2(14.0, 7.0));
                    let resp = ui.interact(ar.intersect(bx), ui.scope_id().with("action"), Sense::click());
                    rrect(&pc, ar, 8.0, fg.gamma_multiply(if resp.hovered() { 0.14 } else { 0.08 }), None);
                    pc.galley(ar.min + vec2(7.0, 3.5), ag, fg);
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() && wf > 0.9 {
                        acted = Some((tid, data));
                    }
                }
                // Botón de cerrar: solo con el ratón encima.
                if hovered && wf > 0.9 {
                    let resp = ui.interact(close_r, ui.scope_id().with("close"), Sense::click());
                    rrect(&p, close_r, 12.0, fill, Some((1.0, border)));
                    icons.paint(&p, "ctx-close", snap(Rect::from_center_size(close_r.center(), vec2(15.0, 15.0))), fg);
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        closing = Some(t.id);
                    }
                }
            });
            if right_click.is_some() {
                self.secondary = right_click;
            }
            ctx.set_transform_layer(egui::LayerId::new(egui::Order::Tooltip, id), egui::emath::TSTransform::new(vec2(cx * (1.0 - scale), bx.top() * (1.0 - scale)), scale));
            if op > 0.05 && shown.width() > 4.0 {
                let radius = (RADIUS * scale).min(shown.width() / 2.0);
                out.overlays.push((shown, radius));
                // Anillos suavizados (caja y botón de cerrar) encima de la página: sin ellos, esquinas en escalera.
                let edge = fill.blend(border).gamma_multiply(op);
                out.edges.push(crate::render::shadow::Edge { rect: shown, radius, color: edge, bottom: None });
                if hovered && wf > 0.9 {
                    out.overlays.push((close_r, 12.0));
                    out.edges.push(crate::render::shadow::Edge { rect: close_r, radius: 12.0, color: edge, bottom: None });
                }
                out.shadows.push(Shadow { rect: shown, radius, offset: vec2(0.0, 0.0), blur: 0.0, spread: 1.0, color: rgba(0x32, 0x32, 0x5d, 0.06 * op) });
                out.shadows.push(Shadow { rect: shown, radius, offset: vec2(0.0, 2.0), blur: 5.0, spread: 0.0, color: rgba(0x32, 0x32, 0x5d, 0.04 * op) });
            }
            if kind == ToastKind::Loading && !still {
                moving = true;
            }
        }
        if let Some(id) = closing {
            self.dismiss(id);
        }
        if let Some((id, data)) = acted {
            self.dismiss(id);
            self.acted = Some((id, data));
        }
        if moving {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod action_tests {
    use super::*;

    #[test]
    fn action_toast_keeps_its_label_and_data() {
        let mut t = Toasts::default();
        let id = t.with_action(ToastKind::Success, "Pestañas movidas a X!", "Cambiar", 42);
        let it = t.items.iter().find(|x| x.id == id).expect("toast");
        assert_eq!(it.action, Some(("Cambiar".to_owned(), 42)));
        assert_eq!(t.take_action(), None);
        // Un toast normal no lleva botón.
        let id2 = t.success("hecho");
        assert!(t.items.iter().find(|x| x.id == id2).is_some_and(|x| x.action.is_none()));
    }
}
