//! Flotante del botón «Preguntar» de la barra lateral: al pasar el ratón salen tres botones «magnéticos» («Preguntar a
//! este contexto», «Preguntar a esta pestaña» y «Usar Visión»). En Surf es la acción `vk` (`floaty`) del componente
//! del botón (`ask-button`, `svelte-y44qs7`) más el botón `magnetic-button` (`svelte-tlsw1i`); ver ENTREGA.md.
//!
//! · Disparador `hover`: `mouseenter` del envoltorio del botón abre; `mouseleave` cierra si el ratón no pasa a un hijo
//!   (la zona `#floaty-N-hit-area`, invisible, de 410×210 por encima del botón, y los propios botones). Mientras está
//!   abierto esa zona recibe el ratón (`pointer-events: auto`), de modo que las pestañas de debajo no lo ven.
//! · Cada botón sale del centro del botón «Preguntar» con un muelle de svelte (`stiffness .15`, `damping .6`) hasta su
//!   desplazamiento (`offsetX`, `offsetY`) y crece de escala 0 a 1 (la opacidad es la escala). Al cerrar vuelve al
//!   centro; a los 300 ms se destruyen.
//! · Imán: con el ratón a menos de 60 px del centro del botón, este se desplaza hacia él y crece hasta 1.075.
//! · Clic: «Preguntar a este contexto» y «Preguntar a esta pestaña» actúan a los 400 ms; «Usar Visión», al instante.
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{pos2, vec2, Color32, Id, Pos2, Rect, Sense, Vec2};

use super::context::Item;
use crate::colors::{hsl, Scheme};
use crate::i18n::tr;
use crate::kit::{rgba, text, Shadow};
use crate::shapes::{squircle, vgradient_rounded};
use crate::theme::ui as uifont;
use crate::App;

/// `springConfig` que pasa el botón «Preguntar» (el valor por defecto de `vk` es `damping .8`).
const STIFFNESS: f32 = 0.15;
const DAMPING: f32 = 0.6;
/// Margen de la zona de impacto alrededor de los botones (`U = 20`) y mitad del cuadro que se les supone (50).
const MARGIN: f32 = 20.0;
const HALF: f32 = 50.0;
/// Relleno `.75rem 1.5rem` (rem = 14 px), radio del squircle y alto de línea (`line-height: 1.5`).
const PAD_Y: f32 = 10.5;
const PAD_X: f32 = 21.0;
const RADIUS: f32 = 18.0;
const LINE: f32 = 21.0;
const FONT: f32 = 14.0;
/// Icono del botón: caja de 16 px; la imagen se pinta con `transform: scale(2)` (clara) o `scale(1.75)` (oscuro).
const ICON: f32 = 16.0;
const ICON_GAP: f32 = 4.0;
/// Imán (`config` por defecto del botón).
const ATTRACT: f32 = 60.0;
const SNAP: f32 = 50.0;
const FRICTION: f32 = 0.25;
const ATTRACTION: f32 = 0.05;
const MAX_VEL: f32 = 12.0;
const MOVE_SCALE: f32 = 1.15;
const SCALE_FACTOR: f32 = 1.075;
/// Tras cerrar, los botones siguen vivos 300 ms; los clics sobre contexto y pestaña esperan 400 ms.
const DESTROY: Duration = Duration::from_millis(300);
const CLICK_DELAY: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    Context,
    Tab,
    Vision,
}

/// (acción, `offsetX`, `offsetY`) en el orden de Surf.
const BUTTONS: [(Act, f32, f32); 3] = [(Act::Context, -150.0, -100.0), (Act::Tab, 120.0, -40.0), (Act::Vision, 35.0, -95.0)];

/// `spring()` de svelte/motion para un número: valor y valor anterior; el tiempo va en fotogramas de 1/60 s.
#[derive(Clone, Copy, Default)]
struct Spring {
    v: f32,
    last: f32,
}

impl Spring {
    /// Un paso; devuelve true si ya está en reposo.
    fn tick(&mut self, target: f32, dt: f32) -> bool {
        let delta = target - self.v;
        let vel = (self.v - self.last) / if dt > 0.0 { dt } else { 1.0 / 60.0 };
        let acc = STIFFNESS * delta - DAMPING * vel;
        let d = (vel + acc) * dt;
        self.last = self.v;
        if d.abs() < 0.01 && delta.abs() < 0.01 {
            self.v = target;
            true
        } else {
            self.v += d;
            false
        }
    }
}

#[derive(Clone, Copy)]
struct Btn {
    x: Spring,
    y: Spring,
    s: Spring,
    /// Desplazamiento y escala del imán (`translate(g, h) scale(_)`), con su velocidad y objetivo.
    mx: f32,
    my: f32,
    ms: f32,
    vx: f32,
    vy: f32,
    tx: f32,
    ty: f32,
    ts: f32,
}

impl Btn {
    fn new() -> Self {
        Self { x: Spring::default(), y: Spring::default(), s: Spring::default(), mx: 0.0, my: 0.0, ms: 1.0, vx: 0.0, vy: 0.0, tx: 0.0, ty: 0.0, ts: 1.0 }
    }

    /// Un fotograma del bucle `requestAnimationFrame` del botón.
    fn magnet_step(&mut self) {
        self.vx += (self.tx - self.mx) * ATTRACTION;
        self.vy += (self.ty - self.my) * ATTRACTION;
        self.vx *= FRICTION;
        self.vy *= FRICTION;
        if self.vx.abs() < 0.01 {
            self.vx = 0.0;
        }
        if self.vy.abs() < 0.01 {
            self.vy = 0.0;
        }
        let m = (self.vx * self.vx + self.vy * self.vy).sqrt();
        if m > MAX_VEL {
            self.vx = self.vx / m * MAX_VEL;
            self.vy = self.vy / m * MAX_VEL;
        }
        self.mx += self.vx;
        self.my += self.vy;
        self.ms += (self.ts - self.ms) * 0.2;
    }

    fn magnet_moving(&self) -> bool {
        (self.tx - self.mx).abs() > 0.05 || (self.ty - self.my).abs() > 0.05 || (self.ts - self.ms).abs() > 0.001 || self.vx != 0.0 || self.vy != 0.0
    }
}

#[derive(Clone)]
struct St {
    open: bool,
    /// Momento en que se cerró (para destruir los botones a los 300 ms).
    closed_at: Option<Instant>,
    btn: [Btn; 3],
    last: Instant,
    /// Fotogramas de 1/60 s pendientes del imán.
    acc: f32,
    /// Acción con clic dado y a qué hora toca.
    pending: Option<(Act, Instant)>,
}

impl St {
    fn new() -> Self {
        Self { open: false, closed_at: None, btn: [Btn::new(); 3], last: Instant::now(), acc: 0.0, pending: None }
    }
}

/// Zona de impacto de `vk` (`h()`): caja que cubre el botón y los cuadros de 100×100 de cada flotante, más 20 px.
fn hit_area(ask: Rect) -> Rect {
    let (w, h) = (ask.width(), ask.height());
    let (mut l, mut r, mut t, mut b) = (0.0f32, w, 0.0f32, h);
    for (_, ox, oy) in BUTTONS {
        l = l.min(w / 2.0 + ox - HALF);
        r = r.max(w / 2.0 + ox + HALF);
        t = t.min(h / 2.0 + oy - HALF);
        b = b.max(h / 2.0 + oy + HALF);
    }
    Rect::from_min_max(ask.min + vec2(l - MARGIN, t - MARGIN), ask.min + vec2(r + MARGIN, b + MARGIN))
}

/// `color-mix(in hsl, base, otro)` al 50 %, con el tono por el arco corto.
fn mix_hsl(a: Scheme, h2: f32, s2: f32, l2: f32) -> Color32 {
    let mut dh = h2 - a.h;
    if dh > 180.0 {
        dh -= 360.0;
    } else if dh < -180.0 {
        dh += 360.0;
    }
    hsl((a.h + dh / 2.0).rem_euclid(360.0), (a.s + s2) / 2.0, (a.l + l2) / 2.0, 1.0)
}

/// Colores del botón según el tema: (relleno, texto, texto al pasar el ratón, filo, ¿sombra interior azulada?).
struct Look {
    fill: Color32,
    fg: Color32,
    fg_hover: Color32,
    edge: Option<Color32>,
    inner: bool,
}

impl App {
    fn ask_floaty_look(&self) -> Look {
        let tk = &self.tk;
        let scheme = self.wall.as_ref().map(|w| if tk.dark { w.dark } else { w.light });
        if tk.glass {
            // `#left-sidebar button { color: var(--g-fg) }` y el relleno `--g-solid`: legible sobre el vidrio.
            return Look { fill: tk.g_solid, fg: tk.fg, fg_hover: tk.fg, edge: Some(tk.line), inner: false };
        }
        let (fill, fg) = match (tk.dark, scheme) {
            // `.custom.dark`: `color-mix(in hsl, var(--base-color), hsl(0, 80%, 0%))`.
            (true, Some(sc)) => (mix_hsl(sc, 0.0, 80.0, 0.0), Color32::WHITE),
            // Oscuro: `--ring-color` (rgba(59,130,246,.75)).
            (true, None) => (rgba(59, 130, 246, 0.75), Color32::WHITE),
            (false, Some(sc)) => (mix_hsl(sc, 0.0, 80.0, 90.0), Color32::BLACK),
            (false, None) => (Color32::WHITE, Color32::BLACK),
        };
        Look { fill, fg, fg_hover: tk.tab_fg, edge: None, inner: !tk.dark }
    }

    /// Textura del icono de «Usar Visión» (en oscuro `vision.light`), rasterizada a la medida de la pantalla.
    fn ask_floaty_icon(&self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let dark = self.tk.dark;
        let ppp = ctx.pixels_per_point();
        let key = Id::unique(("surf-ask-floaty-icon", dark, (ppp * 100.0) as u32));
        if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
            return Some(t);
        }
        let svg = if dark { include_str!("../../assets/icons/ask-vision-light.svg") } else { include_str!("../../assets/icons/ask-vision.svg") };
        let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default()).ok()?;
        // 32×25.6 px lógicos (el mayor de los dos) por 1.5 para que el escalado no emborrone.
        let w = (32.0 * 1.5 * ppp).round() as u32;
        let h = (w as f32 * 0.8).round() as u32;
        let mut pm = resvg::tiny_skia::Pixmap::new(w, h)?;
        let size = tree.size();
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height()), &mut pm.as_mut());
        let img = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], pm.data());
        let tex = ctx.load_texture(format!("ask-vision-{dark}"), img, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
        Some(tex)
    }

    /// Dibuja y atiende el flotante del botón «Preguntar» (`ask` = su caja en la barra lateral). Se llama cada
    /// fotograma que se pinta la barra; las cajas visibles se declaran en `kit.out.overlays` (hueco en la página).
    pub(crate) fn ask_floaty(&mut self, ui: &egui::Ui, ask: Rect) {
        let ctx = ui.ctx().clone();
        let sid = Id::unique("surf-ask-floaty");
        let mut st: St = ctx.data(|d| d.get_temp(sid)).unwrap_or_else(St::new);
        let now = Instant::now();
        let (w, h) = (ask.width(), ask.height());
        let hit = hit_area(ask);

        // Ratón: el de egui o, con el flotante abierto y sin pruebas, la posición real (encima de la página egui no
        // recibe nada y el flotante se cerraría al cruzar la zona de impacto que cae sobre ella).
        let mut pointer = ctx.input(|i| i.pointer.latest_pos());
        if let Some(t) = &self.test {
            pointer = t.pointer.or(pointer);
        } else if st.open {
            if let Some((x, y)) = self.main_hwnd.and_then(crate::win::cursor_in_client) {
                let ppp = ctx.pixels_per_point();
                pointer = Some(pos2(x as f32 / ppp, y as f32 / ppp));
            }
        }
        // Con otra herramienta encima (Visión, barra de comandos, Mis cosas) el flotante se cierra.
        let blocked = self.kit.modal_open() || self.kit_dragging() || self.chat.picker.is_some() || self.bar.is_some() || self.stuff.open;

        // Medidas de cada botón (según el idioma y el tema).
        let look = self.ask_floaty_look();
        let dark = self.tk.dark;
        let icon_scale = if dark { 1.75 } else { 2.0 };
        let labels = [tr("Preguntar a este contexto"), tr("Preguntar a esta pestaña"), tr("Usar Visión")];
        let natural: Vec<Vec2> = labels
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let tw = text(&ctx, l, uifont(FONT, 400), look.fg, 0.0, None).size().x;
                let icon = if BUTTONS[i].0 == Act::Vision { ICON + ICON_GAP } else { 0.0 };
                vec2(2.0 * PAD_X + icon + tw, 2.0 * PAD_Y + LINE)
            })
            .collect();

        // Dónde está cada botón ahora (translate + scale del contenedor y translate + scale del imán).
        let c0 = ask.center();
        let place = |st: &St, i: usize| -> (Rect, Rect, f32, Vec2) {
            let b = &st.btn[i];
            let (tx, ty, s) = (b.x.v - w / 2.0, b.y.v - h / 2.0, b.s.v);
            let b0 = Rect::from_min_size(ask.min, natural[i]);
            let r1 = Rect::from_center_size(b0.center() + vec2(b.mx, b.my), natural[i] * b.ms);
            let map = |p: Pos2| c0 + (p - c0) * s + vec2(tx, ty);
            let fin = Rect::from_two_pos(map(r1.min), map(r1.max));
            (b0, fin, s, vec2(tx, ty))
        };

        // Abrir / cerrar.
        let live = st.open || st.closed_at.is_some_and(|t| now.duration_since(t) < DESTROY);
        let over_btn = live && (0..3).any(|i| pointer.is_some_and(|q| place(&st, i).1.contains(q)) && st.btn[i].s.v > 0.05);
        let in_ask = pointer.is_some_and(|q| ask.contains(q));
        let keep = st.open && pointer.is_some_and(|q| hit.contains(q) || over_btn);
        if !blocked && !st.open && in_ask {
            st.open = true;
            st.closed_at = None;
        } else if st.open && (blocked || !(in_ask || keep)) {
            st.open = false;
            st.closed_at = Some(now);
        }
        let live = st.open || st.closed_at.is_some_and(|t| now.duration_since(t) < DESTROY);

        // Muelles: fotogramas de 1/60 s transcurridos (acotados, para que un parón no los dispare).
        let dt = (now.duration_since(st.last).as_secs_f32() * 60.0).min(3.0);
        st.last = now;
        let mut moving = false;
        if dt > 0.01 {
            st.acc = (st.acc + dt).min(4.0);
            let steps = st.acc.floor() as u32;
            st.acc -= steps as f32;
            for (i, (_, ox, oy)) in BUTTONS.iter().enumerate() {
                // Dentro de la ventana (Surf lo deja cortado por el borde izquierdo con la barra a 250 px): los tres se
                // desplazan juntos, así no cambia cómo quedan entre sí.
                let leftmost = BUTTONS.iter().map(|b| b.1).fold(f32::MAX, f32::min);
                let ox = ox + (8.0 - (ask.left() + leftmost)).max(0.0);
                let (tx, ty, ts) = if st.open { (w / 2.0 + ox, h / 2.0 + oy, 1.0) } else { (w / 2.0, h / 2.0, 0.0) };
                let b = &mut st.btn[i];
                let settled = [b.x.tick(tx, dt), b.y.tick(ty, dt), b.s.tick(ts, dt)];
                moving |= settled.contains(&false);
                for _ in 0..steps {
                    b.magnet_step();
                }
                moving |= b.magnet_moving();
            }
        }

        // Imán: el botón de más arriba bajo el ratón (el último del DOM) atrae; los demás se sueltan.
        let top = if live { (0..3).rev().find(|&i| st.btn[i].s.v > 0.05 && pointer.is_some_and(|q| place(&st, i).1.contains(q))) } else { None };
        for i in 0..3 {
            let (_, fin, _, _) = place(&st, i);
            let b = &mut st.btn[i];
            match (top == Some(i), pointer) {
                (true, Some(q)) => {
                    let d = q - fin.center();
                    let dist = d.length();
                    if dist < ATTRACT {
                        let e = if dist < SNAP { 0.8 } else { 1.0 - (dist - SNAP) / (ATTRACT - SNAP) };
                        b.tx = d.x * e * MOVE_SCALE;
                        b.ty = d.y * e * MOVE_SCALE;
                        b.ts = if dist < SNAP { SCALE_FACTOR } else { 1.0 + (SCALE_FACTOR - 1.0) * (1.0 - dist / ATTRACT) };
                    } else {
                        (b.tx, b.ty, b.ts) = (0.0, 0.0, 1.0);
                    }
                }
                _ => (b.tx, b.ty, b.ts) = (0.0, 0.0, 1.0),
            }
        }

        // Clic pendiente (la espera de 400 ms de Surf).
        let mut fire = None;
        if let Some((act, at)) = st.pending {
            if now >= at {
                fire = Some(act);
                st.pending = None;
            } else {
                ctx.request_repaint_after(at - now);
            }
        }

        if live {
            // Zona de impacto: mientras está abierto recibe el ratón y las pestañas de debajo no lo ven.
            if st.open {
                egui::Area::new(Id::unique("surf-ask-floaty-hit")).order(egui::Order::Foreground).fixed_pos(hit.min).constrain(false).fade_in(false).interactable(false).show(&ctx, |ui| {
                    // El botón «Preguntar» (z-index 10000) queda por encima de la zona (z-index 100): se recorta.
                    for r in [
                        Rect::from_min_max(hit.min, pos2(hit.right(), ask.top())),
                        Rect::from_min_max(pos2(hit.left(), ask.top()), pos2(ask.left(), ask.bottom())),
                        Rect::from_min_max(pos2(ask.right(), ask.top()), pos2(hit.right(), ask.bottom())),
                        Rect::from_min_max(pos2(hit.left(), ask.bottom()), hit.max),
                    ] {
                        if r.is_positive() {
                            ui.allocate_rect(r, Sense::click());
                        }
                    }
                });
            }
            let tex = self.ask_floaty_icon(&ctx);
            for i in 0..3 {
                let (b0, fin, s, tr_) = place(&st, i);
                let alpha = s.clamp(0.0, 1.0);
                if alpha < 0.004 {
                    continue;
                }
                let (act, _, _) = BUTTONS[i];
                let b = st.btn[i];
                let r1 = Rect::from_center_size(b0.center() + vec2(b.mx, b.my), natural[i] * b.ms);
                let hovered = top == Some(i);
                let aid = Id::unique(("surf-ask-floaty-btn", i));
                let layer = egui::LayerId::new(egui::Order::Tooltip, aid);
                let mut clicked = false;
                egui::Area::new(aid).order(egui::Order::Tooltip).fixed_pos(b0.min).constrain(false).fade_in(false).show(&ctx, |ui| {
                    ui.set_opacity(alpha);
                    let resp = ui.interact(r1, ui.scope_id().with("b"), Sense::click());
                    clicked = resp.clicked();
                    if resp.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let p = ui.painter().clone();
                    squircle(&p, r1, RADIUS * b.ms, 0.33, look.fill, look.edge.map(|e| (1.0, e)));
                    if look.inner {
                        // `inset 0 3px 4px -1px var(--ring-color-shade)`: un velo azul en el borde de arriba.
                        vgradient_rounded(&p, r1, RADIUS * b.ms, &[(0.0, rgba(59, 130, 246, 0.12)), (0.12, Color32::TRANSPARENT), (1.0, Color32::TRANSPARENT)]);
                    }
                    let fg = if hovered { look.fg_hover } else { look.fg };
                    let k = b.ms;
                    let mut x = r1.left() + PAD_X * k;
                    if act == Act::Vision {
                        // Caja de 16×16 con la imagen de 30:24 centrada y escalada ×2 (o ×1.75).
                        let c = pos2(x + ICON * k / 2.0, r1.center().y);
                        let sz = vec2(ICON * icon_scale, ICON * 0.8 * icon_scale) * k;
                        if let Some(tex) = &tex {
                            p.image(tex.id(), Rect::from_center_size(c, sz), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        x += (ICON + ICON_GAP) * k;
                    }
                    let g = text(&ctx, labels[i], uifont(FONT * k, 400), fg, 0.0, None);
                    p.galley(pos2(x, r1.center().y - g.size().y / 2.0), g, fg);
                });
                // `translate(X, Y) scale(s)` del contenedor, con origen en el centro del botón «Preguntar».
                ctx.set_transform_layer(layer, egui::emath::TSTransform::new(c0.to_vec2() * (1.0 - s) + tr_, s));
                // Sombra `0 2px 2px -1px var(--black-09)` (al pasar el ratón `0 3px 2px -1px`) y hueco en la página.
                let rad = RADIUS * b.ms * s;
                self.kit.out.shadows.push(Shadow { rect: fin, radius: rad, offset: vec2(0.0, if hovered { 3.0 } else { 2.0 } * s), blur: 2.0 * s, spread: -1.0, color: rgba(0, 0, 0, 0.09 * alpha) });
                self.kit.out.overlays.push((fin, rad));
                if clicked && st.pending.is_none() && st.open {
                    // `Vision` actúa al instante; contexto y pestaña tras 400 ms.
                    if act == Act::Vision {
                        fire = Some(act);
                    } else {
                        st.pending = Some((act, now + CLICK_DELAY));
                    }
                }
            }
        }
        if moving {
            ctx.request_repaint();
        } else if st.open {
            // Abierto y en reposo: solo hay que vigilar el ratón (encima de la página egui no recibe sus movimientos).
            ctx.request_repaint_after(Duration::from_millis(60));
        } else if let Some(t) = st.closed_at.filter(|t| now.duration_since(*t) < DESTROY) {
            ctx.request_repaint_after(DESTROY - now.duration_since(t));
        }
        ctx.data_mut(|d| d.insert_temp(sid, st));

        if let Some(act) = fire {
            self.ask_floaty_act(act);
        }
    }

    /// Lo que hace cada botón (los eventos `open-space-and-chat`, `open-chat-with-tab` y `openScreenshot` de Surf).
    fn ask_floaty_act(&mut self, act: Act) {
        match act {
            Act::Context => {
                // El contexto activo; sin él (o en «Todas mis cosas») entra todo, como el elemento «Contexto activo».
                let scope = self.desk.scope().to_owned();
                let space = (!scope.is_empty() && !scope.starts_with("$$")).then_some(scope);
                self.chat_use_space(space.as_deref());
            }
            Act::Tab => {
                // `onlyUseTabInContext`: el contexto pasa a ser solo esa pestaña y se abre el chat. Sin pestaña
                // activa (escritorio) Surf solo anota el fallo en su registro.
                if self.desk.visible() {
                    return;
                }
                let Some(t) = self.tabs.get(self.active) else { return };
                let item = Item::Tab { id: t.id, title: t.label().to_owned() };
                self.chat.items = vec![item];
                self.chat.row_open = true;
                if !self.notes.open {
                    self.notes_open(false);
                }
            }
            Act::Vision => self.chat_shot_start(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_area_is_410_by_210_like_the_dump() {
        // Volcado de Surf: botón en (117.8, 1395.5) de 125.3×40 → zona en (−39.6, 1245.5) de 410×210.
        let ask = Rect::from_min_size(pos2(117.8, 1395.5), vec2(125.3, 40.0));
        let h = hit_area(ask);
        assert!((h.left() + 39.55).abs() < 0.1 && (h.top() - 1245.5).abs() < 0.1, "{h:?}");
        assert!((h.width() - 410.0).abs() < 0.1 && (h.height() - 210.0).abs() < 0.1, "{h:?}");
    }

    #[test]
    fn spring_settles_on_target() {
        let mut s = Spring::default();
        for _ in 0..600 {
            s.tick(1.0, 1.0);
        }
        assert_eq!(s.v, 1.0);
    }

    #[test]
    fn spring_is_nearly_critically_damped() {
        // Con rigidez .15 y amortiguación .6 casi no rebasa el destino y se asienta en menos de un segundo.
        let mut s = Spring::default();
        let (mut peak, mut frames) = (0.0f32, 0);
        while !s.tick(1.0, 1.0) && frames < 200 {
            peak = peak.max(s.v);
            frames += 1;
        }
        assert!(peak < 1.05 && frames < 60, "{peak} {frames}");
    }
}
