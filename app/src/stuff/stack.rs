//! Pila de «Mis cosas» en el pie de la barra lateral (`#stuff-stack`, spec 01): las últimas 10 cosas guardadas
//! como tarjetas de 64×55 giradas ±5° (opacidades 1 / .67 / .34…), y al pasar el ratón el botón «Abrir Mis cosas».
//! Clic → abre el cajón. Soltar archivos del Explorador encima → se guardan.
//!
//! Al pasar el ratón, como Surf, las 10 tarjetas salen de la pila y se colocan en rejilla (`--grid-x`/`--grid-y`,
//! columnas = ⌊(ancho de la barra + 10) / 60⌋) con muelle de .3412 s y 4 ms de retardo por tarjeta. Las que salen de la
//! barra por encima de la página abren su hueco en la página. El ajuste «Pila de Mis cosas transparente» (propio de
//! esta versión) cambia el abanico por el comportamiento anterior: las tarjetas solo se vuelven transparentes.
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Vec2};
use surf_store::ListOptions;

use crate::desktop::card::{src_key, Pen, Xf};
use crate::desktop::media::Media;
use crate::desktop::source::{self, CardKind};
use crate::App;

impl App {
    fn stuff_stack_reload(&mut self) {
        if !self.stuff.stack_dirty {
            return;
        }
        self.stuff.stack_dirty = false;
        let Some(store) = self.stuff.store() else { return };
        let ids: Vec<String> = store
            .list(&ListOptions::everything())
            .map(|p| p.items.iter().filter_map(|e| e.as_resource()).take(10).map(|r| r.id.clone()).collect())
            .unwrap_or_default();
        let cards = ids.iter().map(|id| source::resource_card(Some(store), id)).collect();
        self.stuff.stack = cards;
    }

    /// Pinta la pila en la esquina inferior izquierda de la barra lateral `side`.
    pub(crate) fn stuff_stack(&mut self, ui: &mut egui::Ui, side: Rect) {
        let area = Rect::from_min_size(pos2(side.left(), side.bottom() - 105.5), vec2(103.8, 105.5));
        let center = pos2(side.left() + 52.0, side.bottom() - 40.0);
        if self.settings.stack_fade {
            self.stuff_stack_at(ui, area, center, 1.0, side);
        } else {
            self.stuff_stack_fan(ui, area, center, side);
        }
    }

    /// Pestañas horizontales (21o, `div#stuff-stack` de 60×50 a la derecha de la barra): la misma pila en pequeño
    /// (tarjeta de delante de 44×38 medida en 21o) y sin el botón «Abrir Mis cosas».
    pub(crate) fn stuff_stack_bar(&mut self, ui: &mut egui::Ui, r: Rect, bar: Rect) {
        self.stuff_stack_at(ui, r, r.center() + vec2(1.0, 0.5), 0.69, bar);
    }

    /// Pila con centro `center` y escala `k` (1 = barra lateral), recortada a `clip`.
    fn stuff_stack_at(&mut self, ui: &mut egui::Ui, area: Rect, center: egui::Pos2, k: f32, clip: Rect) {
        self.stuff_stack_reload();
        let ctx = ui.ctx().clone();
        let side = clip;
        let full = k >= 1.0;
        let resp = ui.interact(area, ui.scope_id().with("stuff-stack"), Sense::click_and_drag());
        let hover = ctx.animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.23);
        let mut rects: Vec<(usize, Rect)> = Vec::new();
        let p = ui.painter().with_clip_rect(clip);
        if self.stuff.stack_media.is_none() {
            self.stuff.stack_media = Some(Media::new(&self.profile, &ctx));
        }
        let mut media = self.stuff.stack_media.take();
        if let Some(m) = &mut media {
            m.poll(&ctx);
        }
        let n = self.stuff.stack.len().min(4);
        let scale = k;
        // En la barra horizontal no hay botón que tape la pila: al pasar el ratón solo se abre el abanico.
        let fade = if full { 0.85 } else { 0.0 };
        for k in (0..n).rev() {
            let d = self.stuff.stack[k].clone();
            let seed = d.resource_id.as_deref().map(source::hue_of).unwrap_or(0.0);
            let deg = (seed % 10.0) - 5.0;
            let alpha = [1.0, 0.67, 0.34, 0.01][k] * (1.0 - fade * hover);
            if alpha <= 0.02 {
                continue;
            }
            // Abanico al pasar el ratón: las de detrás se separan hacia arriba.
            let c = center + vec2(0.0, -(k as f32) * 2.0 * scale - hover * k as f32 * 6.0 * scale);
            let r = Rect::from_center_size(c, vec2(64.0, 55.0) * scale);
            rects.push((k, r));
            let pen = Pen { p: &p, xf: Xf { center: c, angle: deg.to_radians(), alpha } };
            self.stuff_stack_card(&ctx, &pen, media.as_mut(), &d, r, scale);
        }
        self.stuff.stack_media = media;
        if let Some(m) = &mut self.stuff.stack_media {
            m.end_frame();
        }
        if full {
            self.stuff_stack_button(&p, side, hover);
        }
        if resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            self.stuff_open(None);
        }
        self.stuff_stack_drag(&ctx, &resp, &rects, side);
        self.stuff_stack_drop(&ctx, area);
    }

    /// Arrastrar una tarjeta de la pila (Surf: las de `#stuff-stack` se arrastran como las del cajón): aquí solo empieza;
    /// lo sigue `stuff_stack_drag_update`. `rects` = (posición en la pila, caja), la de delante es la 0; `side` = la
    /// barra (soltar encima no hace nada).
    fn stuff_stack_drag(&mut self, ctx: &egui::Context, resp: &egui::Response, rects: &[(usize, Rect)], side: Rect) {
        self.stuff.stack_side = Some(side);
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let at = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()).unwrap_or(resp.rect.center());
            let hit = rects.iter().filter(|(_, r)| r.contains(at)).min_by_key(|(i, _)| *i).copied().or(rects.iter().find(|(i, _)| *i == 0).copied());
            let card = hit.and_then(|(i, r)| self.stuff.stack.get(i).map(|d| (d.clone(), at - r.min)));
            self.stuff.stack_drag = card.as_ref().and_then(|(d, _)| d.resource_id.clone()).map(|id| super::Drag { ids: vec![id], start: at, pos: at, active: false });
            self.stuff.stack_drag_card = card;
        }
    }

    /// Cada fotograma, después de la barra lateral (aunque ya no se pinte): fantasma junto al ratón y, al soltar en el
    /// escritorio, la cosa se añade allí como tarjeta.
    pub(crate) fn stuff_stack_drag_update(&mut self, ctx: &egui::Context) {
        let side = self.stuff.stack_side.take();
        let Some(mut dr) = self.stuff.stack_drag.take() else { return };
        let (pos, down) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        if let Some(q) = pos {
            dr.pos = q;
        }
        if !dr.active && dr.pos.distance(dr.start) > 6.0 {
            dr.active = true;
        }
        if dr.active {
            self.stuff_stack_drag_preview(ctx, dr.pos);
        }
        if down {
            self.stuff.stack_drag = Some(dr);
            return;
        }
        self.stuff.stack_drag_card = None;
        let over_side = side.is_some_and(|r| r.contains(dr.pos));
        if dr.active && self.desk.visible() && !over_side {
            for id in &dr.ids {
                self.desk.add_existing(id, Some(dr.pos));
            }
            self.kit.toasts.success(crate::i18n::tr("Añadido al escritorio"));
            self.mark("mis cosas: tarjeta de la pila soltada en el escritorio");
        }
    }

    /// Miniatura de la tarjeta bajo el ratón mientras se arrastra (Surf: la imagen de arrastre del navegador, la
    /// tarjeta de la pila semitransparente, cogida por donde se pulsó). Encima de todo, salvo de las vistas web.
    fn stuff_stack_drag_preview(&mut self, ctx: &egui::Context, pos: Pos2) {
        let Some((d, off)) = self.stuff.stack_drag_card.clone() else { return };
        let r = Rect::from_min_size(pos - off, CARD);
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("stuff-stack-drag-preview")));
        let pen = Pen { p: &p, xf: Xf { center: r.center(), angle: 0.0, alpha: 0.75 } };
        let mut media = self.stuff.stack_media.take();
        self.stuff_stack_card(ctx, &pen, media.as_mut(), &d, r, 1.0);
        self.stuff.stack_media = media;
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        ctx.request_repaint();
    }

    /// Archivos soltados encima de la pila: se guardan.
    fn stuff_stack_drop(&mut self, ctx: &egui::Context, area: Rect) {
        let over = ctx.input(|i| i.pointer.latest_pos()).is_some_and(|q| area.contains(q));
        if over && !self.stuff.open {
            let files: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| p.is_file()).collect());
            for f in files {
                self.stuff_save_file(&f, "drag/local", true);
            }
        }
    }

    /// Botón «Abrir Mis cosas» (96.8×32 en (7, alto − 34.5)), opacidad 0→1 en .23 s (`hover`); siempre a la vista
    /// si la pila está vacía.
    fn stuff_stack_button(&mut self, p: &egui::Painter, side: Rect, hover: f32) {
        if hover <= 0.01 && !self.stuff.stack.is_empty() {
            return;
        }
        let a = hover.max(0.0);
        let b = Rect::from_min_size(pos2(side.left() + 7.0, side.bottom() - 34.5), vec2(96.8, 32.0));
        let fg = self.tk.tab_fg.gamma_multiply(a);
        let bg = if self.tk.dark { Color32::from_rgba_unmultiplied(113, 126, 136, 122) } else { Color32::from_white_alpha(150) };
        p.rect_filled(b, 10.5, bg.gamma_multiply(a));
        self.icons.paint(p, "open-stuff", Rect::from_min_size(pos2(b.left() + 7.0, b.center().y - 9.0), vec2(11.4, 18.0)), fg);
        let g = crate::kit::text(p.ctx(), crate::i18n::tr("Abrir Mis cosas"), crate::theme::ui(12.0, 500), fg, 0.09, None);
        p.galley(Align2::LEFT_CENTER.anchor_size(pos2(b.left() + 25.9, b.center().y), g.size()).min, g, fg);
    }

    /// Una tarjeta de la pila (`r` sin girar; el giro y la opacidad van en `pen`). Blanca en claro; `rgb(17 24 39)`
    /// con borde `rgb(55 65 81)` en oscuro.
    fn stuff_stack_card(&mut self, ctx: &egui::Context, pen: &Pen, media: Option<&mut Media>, d: &source::CardData, r: Rect, scale: f32) {
        let dark = self.tk.dark;
        let face = if dark { Color32::from_rgb(17, 24, 39) } else { Color32::from_rgb(248, 249, 251) };
        let rad = 6.0 * scale;
        pen.fill_rr(r.expand(1.0), rad + 1.0, if dark { Color32::from_rgb(55, 65, 81) } else { Color32::WHITE });
        match (&d.image, d.kind) {
            (Some(src), CardKind::Image | CardKind::Link) => {
                if let Some(m) = media {
                    match m.cover(ctx, &src_key(src), src, r.size()) {
                        Some((tex, uv)) => pen.image_rr(tex, r, uv, [rad; 4], Color32::WHITE),
                        None => pen.fill_rr(r, rad, if dark { face } else { Color32::from_gray(238) }),
                    }
                }
            }
            (_, CardKind::File) => {
                let bg = crate::desktop::card::lerp_color(Color32::WHITE, crate::desktop::card::hsl(d.hue, 1.0, 0.875), 0.35);
                pen.fill_rr(r, rad, bg);
                pen.icon(&mut self.icons, super::card::file_glyph(&d.resource_type), Rect::from_center_size(r.center(), vec2(18.0, 18.0) * scale), crate::desktop::card::hsl(d.hue, 1.0, 0.2));
            }
            _ => {
                pen.fill_rr(r, rad, face);
                pen.icon(&mut self.icons, if d.kind == CardKind::Note { "stuff-notes" } else { "favicon-globe" }, Rect::from_center_size(r.center(), vec2(16.0, 16.0) * scale), Color32::from_rgb(120, 124, 135));
            }
        }
    }

    /// Ratón para la pila: el de pruebas, el de egui o, con el abanico abierto, el real (encima de la página egui no
    /// recibe nada y el abanico tiene que cerrarse al salir).
    fn stuff_stack_pointer(&self, ctx: &egui::Context, fanned: bool) -> Option<Pos2> {
        if let Some(t) = &self.test {
            return t.pointer.or_else(|| ctx.input(|i| i.pointer.hover_pos()));
        }
        ctx.input(|i| i.pointer.hover_pos()).or_else(|| {
            let (x, y) = self.main_hwnd.filter(|_| fanned).and_then(crate::win::cursor_in_client)?;
            let ppp = ctx.pixels_per_point();
            Some(pos2(x as f32 / ppp, y as f32 / ppp))
        })
    }

    /// La pila de la barra lateral con el abanico en rejilla de Surf (ver la cabecera del módulo).
    fn stuff_stack_fan(&mut self, ui: &mut egui::Ui, area: Rect, center: Pos2, side: Rect) {
        self.stuff_stack_reload();
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        let n = self.stuff.stack.len().min(10);
        let cols = ((self.kit.side_w + 10.0) / 60.0).floor().max(1.0) as usize;
        let fan = self.stuff.fan;
        let moving = fan.moving(now, n);
        let out = fan.on || moving;
        // Zona del ratón: la pila y, con el abanico fuera, la rejilla entera (como el `::before` de Surf).
        let mut zone = area;
        if out {
            for i in 0..n {
                zone = zone.union(Rect::from_center_size(center + grid_offset(i, cols), CARD).expand(10.0));
            }
        }
        let blocked = self.stuff.open || self.kit.modal_open() || self.kit.drag.is_some() || self.stuff.stack_drag.as_ref().is_some_and(|d| d.active);
        let q = self.stuff_stack_pointer(&ctx, out);
        // Para abrir: el ratón encima de las tarjetas (no en cualquier punto de la esquina, que se cruza al sacar la
        // barra por el borde izquierdo) y quieto ahí `OPEN_DELAY`. Ya abierto, basta con seguir en la rejilla.
        let cards = Rect::from_center_size(center + vec2(0.0, -4.0), CARD + vec2(10.0, 16.0));
        let since_id = egui::Id::unique("stuff-stack-fan-since");
        let hovered = if fan.on {
            !blocked && q.is_some_and(|q| zone.contains(q))
        } else if !blocked && q.is_some_and(|q| cards.contains(q)) {
            let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(since_id, || now));
            let waited = now.duration_since(since);
            if waited < OPEN_DELAY {
                ctx.request_repaint_after(OPEN_DELAY - waited);
            }
            waited >= OPEN_DELAY
        } else {
            false
        };
        if !q.is_some_and(|q| cards.contains(q) || (fan.on && zone.contains(q))) {
            ctx.data_mut(|d| d.remove::<Instant>(since_id));
        }
        if hovered != fan.on {
            self.stuff.fan = Fan { on: hovered, at: Some(now), from: fan.value(now, 0) };
        }
        let fan = self.stuff.fan;
        let moving = fan.moving(now, n);
        if moving {
            ctx.request_repaint();
        } else if fan.on && self.test.is_none() {
            // Encima de la página no llegan eventos: se mira el ratón real para cerrar el abanico al salir.
            ctx.request_repaint_after(Duration::from_millis(60));
        }
        let hover = ctx.animate_bool_with_time(egui::Id::unique("stuff-stack-fan-btn"), fan.on, 0.23);
        if self.stuff.stack_media.is_none() {
            self.stuff.stack_media = Some(Media::new(&self.profile, &ctx));
        }
        let mut media = self.stuff.stack_media.take();
        if let Some(m) = &mut media {
            m.poll(&ctx);
        }
        let screen = ctx.content_rect();
        let mut clicked = false;
        let mut zone_resp = None;
        let mut rects: Vec<(usize, Rect)> = Vec::new();
        let mut holes: Vec<(Rect, f32)> = Vec::new();
        // Encima de la botonera y de la lista de pestañas (capa intermedia; los menús del kit siguen encima).
        egui::Area::new(egui::Id::unique("stuff-stack-fan")).order(egui::Order::Middle).fixed_pos(zone.min).constrain(false).show(&ctx, |ui| {
            ui.set_clip_rect(screen);
            let resp = ui.allocate_rect(zone, Sense::click_and_drag());
            clicked = resp.clicked();
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let p = ui.painter().clone();
            self.stuff_stack_button(&p, side, hover);
            for i in (0..n).rev() {
                let d = self.stuff.stack[i].clone();
                let seed = d.resource_id.as_deref().map(source::hue_of).unwrap_or(0.0);
                let deg = (seed % 10.0) - 5.0;
                let v = fan.value(now, i);
                // Pila: ±5°, 2 px más arriba cada una, opacidad `1 − i·.33`. Rejilla: sin giro, `1 − i/7·.6`.
                let base = vec2(0.0, -(i as f32) * 2.0);
                let c = center + base + (grid_offset(i, cols) - base) * v;
                let angle = (deg * (1.0 - v)).to_radians();
                let a0 = (1.0 - i as f32 * 0.33).max(0.0);
                let a1 = 1.0 - i as f32 / 7.0 * 0.6;
                let alpha = a0 + (a1 - a0) * v.clamp(0.0, 1.0);
                if alpha <= 0.02 {
                    continue;
                }
                let r = Rect::from_center_size(c, CARD);
                rects.push((i, r));
                let pen = Pen { p: &p, xf: Xf { center: c, angle, alpha } };
                self.stuff_stack_card(&ctx, &pen, media.as_mut(), &d, r, 1.0);
                // Hueco en la página: la caja exacta en reposo; mientras gira, la caja que la contiene.
                let (sin, cos) = angle.abs().sin_cos();
                let ext = vec2(CARD.x * cos + CARD.y * sin, CARD.x * sin + CARD.y * cos) + vec2(2.0, 2.0);
                holes.push(if angle.abs() < 0.002 { (r.expand(1.0), 7.0) } else { (Rect::from_center_size(c, ext), 0.0) });
            }
            zone_resp = Some(resp);
        });
        // Misma capa que la barra lateral asomada (`Order::Middle`, que se crea antes): sin esto la pila queda debajo de
        // ella y en reposo no se ve.
        ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("stuff-stack-fan")));
        self.kit.out.overlays.extend(holes);
        self.stuff.stack_media = media;
        if let Some(m) = &mut self.stuff.stack_media {
            m.end_frame();
        }
        if clicked {
            self.stuff_open(None);
        }
        if let Some(resp) = zone_resp {
            self.stuff_stack_drag(&ctx, &resp, &rects, side);
        }
        self.stuff_stack_drop(&ctx, zone);
    }
}

/// Tiempo con el ratón encima de las tarjetas antes de abrir el abanico (sin él se abría al rozar la esquina).
const OPEN_DELAY: Duration = Duration::from_millis(180);
/// Tarjeta de la pila (64×55).
const CARD: Vec2 = vec2(64.0, 55.0);
/// Muelle de `.stack` (`transition: .3412s linear(…)`, puntos del 0 al 80 %; luego 1).
const SPRING: [f32; 81] = [
    0.0, 0.0091, 0.034229, 0.072323, 0.120592, 0.17652, 0.237869, 0.302667, 0.369208, 0.436029, 0.501904, 0.565824, 0.626977, 0.684735, 0.738631, 0.788344, 0.833678, 0.874547, 0.910958, 0.942995, 0.970808, 0.994593, 1.014589, 1.031061, 1.044294, 1.054582, 1.062225,
    1.06752, 1.070757, 1.072214, 1.072157, 1.070834, 1.068475, 1.065291, 1.061473, 1.057192, 1.052599, 1.047827, 1.042989, 1.038181, 1.033484, 1.028962, 1.024667, 1.020637, 1.016901, 1.013477, 1.010373, 1.007593, 1.005133, 1.002984, 1.001133, 0.999565, 0.99826, 0.9972, 0.996362, 0.995725, 0.995268,
    0.994969, 0.994807, 0.994764, 0.994821, 0.99496, 0.995165, 0.995422, 0.995718, 0.996042, 0.996382, 0.996731, 0.997081, 0.997425, 0.997758, 0.998077, 0.998378, 0.998658, 0.998916, 0.999151, 0.999363, 0.999551, 0.999717, 0.99986, 0.999983,
];
const DURATION: f32 = 0.3412;
/// `transition-delay: calc(var(--item) * 4ms)`.
const DELAY: f32 = 0.004;

fn spring(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0) * 100.0;
    let k = x.floor() as usize;
    if k + 1 >= SPRING.len() {
        return 1.0;
    }
    SPRING[k] + (SPRING[k + 1] - SPRING[k]) * (x - k as f32)
}

/// Desplazamiento de la tarjeta `i` en la rejilla: `translate(grid-x·70 − 12, grid-y·−60 − 30)`, con
/// `grid-x = i % columnas` y `grid-y = ⌊i / columnas⌋`.
fn grid_offset(i: usize, cols: usize) -> Vec2 {
    let cols = cols.max(1);
    vec2((i % cols) as f32 * 70.0 - 12.0, -((i / cols) as f32) * 60.0 - 30.0)
}

/// Estado del abanico: hacia dónde va, desde cuándo y desde qué punto (0 = pila, 1 = rejilla) salió.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fan {
    pub on: bool,
    pub at: Option<Instant>,
    pub from: f32,
}

impl Fan {
    /// Posición de la tarjeta `i` (0 = pila, 1 = rejilla; el muelle se pasa un poco de 1 y de 0).
    fn value(&self, now: Instant, i: usize) -> f32 {
        let to = if self.on { 1.0 } else { 0.0 };
        let Some(at) = self.at else { return to };
        let t = (now.duration_since(at).as_secs_f32() - i as f32 * DELAY) / DURATION;
        self.from + (to - self.from) * spring(t)
    }
    fn moving(&self, now: Instant, n: usize) -> bool {
        self.at.is_some_and(|at| now.duration_since(at).as_secs_f32() < DURATION + n as f32 * DELAY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_like_surf() {
        // Barra de 250 px → ⌊260 / 60⌋ = 4 columnas.
        assert_eq!(grid_offset(0, 4), vec2(-12.0, -30.0));
        assert_eq!(grid_offset(3, 4), vec2(198.0, -30.0));
        assert_eq!(grid_offset(4, 4), vec2(-12.0, -90.0));
        assert_eq!(grid_offset(9, 4), vec2(58.0, -150.0));
    }

    #[test]
    fn spring_ends_at_one_and_overshoots() {
        assert_eq!(spring(0.0), 0.0);
        assert_eq!(spring(1.0), 1.0);
        assert!(spring(0.29) > 1.07);
        let t0 = Instant::now();
        let f = Fan { on: true, at: Some(t0), from: 0.0 };
        assert_eq!(f.value(t0, 0), 0.0);
        assert!((f.value(t0 + Duration::from_secs(1), 9) - 1.0).abs() < 1e-6);
        // Cerrar a medio camino: sale de donde estaba.
        let g = Fan { on: false, at: Some(t0), from: 0.6 };
        assert!((g.value(t0, 0) - 0.6).abs() < 1e-6);
        assert!(g.value(t0 + Duration::from_secs(1), 0).abs() < 1e-6);
    }
}
