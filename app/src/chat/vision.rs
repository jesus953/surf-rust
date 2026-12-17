//! Botonera completa de Visión, como la de Surf (`ScreenPicker`, `svelte-144f2xf`), y su icono animado.
//!
//! Con el ajuste «Botonera completa de Visión (como Surf)» (Ajustes → Apariencia, encendido por defecto), al elegir un
//! área sale debajo de ella (`.toolbox`: centrada en el área, 1em por debajo; con el área a menos de 100 px del borde
//! de abajo, por dentro de ella, `insetTools`):
//! · la pestaña de botones (`ul.buttonGroup`): «Guardar» (la captura a Mis cosas y al contexto activo, «¡Captura
//!   guardada en el contexto!»), «Copiar» (al portapapeles, «¡Captura copiada al portapapeles!») y «Prompts»
//!   (desplegable con los prompts guardados y «Añadir prompt» al pie; clic derecho: Editar / Borrar);
//! · el campo «Pregúntame lo que quieras» (`.chat-input-wrapper`, con el teclado al aparecer) con el selector de
//!   modelo y el botón de enviar: Intro pregunta a la IA con la captura;
//! · si el modelo elegido no tiene visión, el aviso naranja de Surf debajo.
//! El área se mueve arrastrándola por dentro (cursor de mano) y se redimensiona por los bordes y esquinas (18 px a cada
//! lado, como Surf).
//!
//! Diferencia con Surf: allí la respuesta sale en una nota flotante junto al área; aquí la pregunta (o el prompt) va
//! con la captura al chat del panel de notas, que es donde vive el chat en esta versión.
use std::time::Instant;

use eframe::egui;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke};

use super::shot::{prepare, Picker};
use crate::i18n::t;
use crate::kit::dropdown::{Dropdown, Entry, Footer, Glyph, Row};
use crate::kit::rgba;
use crate::App;

/// `lo = 18`: banda de los bordes para redimensionar (a cada lado del borde) y margen del interior para mover.
pub const EDGE: f32 = 18.0;
/// `target` de los desplegables de la botonera.
const PROMPTS_TARGET: u64 = 0x5649_5350;
const MODELS_TARGET: u64 = 0x5649_534D;

/// Bordes que mueve un redimensionado (`nw`, `n`, `ne`…).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dir {
    pub l: bool,
    pub t: bool,
    pub r: bool,
    pub b: bool,
}

impl Dir {
    fn cursor(self) -> CursorIcon {
        match (self.l || self.r, self.t || self.b) {
            (true, true) if (self.l && self.t) || (self.r && self.b) => CursorIcon::ResizeNwSe,
            (true, true) => CursorIcon::ResizeNeSw,
            (true, false) => CursorIcon::ResizeHorizontal,
            _ => CursorIcon::ResizeVertical,
        }
    }
}

/// Interior del área por el que se mueve (el área menos la banda de los bordes).
pub fn inner(s: Rect) -> Rect {
    Rect::from_min_max(s.min + vec2(EDGE, EDGE), s.max - vec2(EDGE, EDGE))
}

/// Borde o esquina bajo `p` (Surf `rx`: esquinas a 18 px o menos; bordes a 18 px de la línea dentro de su tramo).
pub fn resize_dir(p: Pos2, s: Rect) -> Option<Dir> {
    let near = |c: Pos2| p.distance(c) <= EDGE;
    let d = |l, t, r, b| Some(Dir { l, t, r, b });
    if near(s.left_top()) {
        return d(true, true, false, false);
    }
    if near(s.right_top()) {
        return d(false, true, true, false);
    }
    if near(s.right_bottom()) {
        return d(false, false, true, true);
    }
    if near(s.left_bottom()) {
        return d(true, false, false, true);
    }
    let in_y = p.y >= s.top() && p.y <= s.bottom();
    let in_x = p.x >= s.left() && p.x <= s.right();
    if (p.x - s.left()).abs() <= EDGE && in_y {
        return d(true, false, false, false);
    }
    if (p.x - s.right()).abs() <= EDGE && in_y {
        return d(false, false, true, false);
    }
    if (p.y - s.top()).abs() <= EDGE && in_x {
        return d(false, true, false, false);
    }
    if (p.y - s.bottom()).abs() <= EDGE && in_x {
        return d(false, false, false, true);
    }
    None
}

/// Área tras mover (`dir = None`) o redimensionar desde `start` con el desplazamiento `delta`, dentro de `bounds`.
pub fn regrab(start: Rect, dir: Option<Dir>, delta: egui::Vec2, bounds: Rect) -> Rect {
    match dir {
        None => {
            // Surf: se mueve sin salirse de la ventana (aquí, de la página).
            let mut r = start.translate(delta);
            let dx = (bounds.left() - r.left()).max(0.0) + (bounds.right() - r.right()).min(0.0);
            let dy = (bounds.top() - r.top()).max(0.0) + (bounds.bottom() - r.bottom()).min(0.0);
            r = r.translate(vec2(dx, dy));
            r
        }
        Some(d) => {
            let (mut a, mut b) = (start.min, start.max);
            if d.l {
                a.x += delta.x;
            }
            if d.t {
                a.y += delta.y;
            }
            if d.r {
                b.x += delta.x;
            }
            if d.b {
                b.y += delta.y;
            }
            Rect::from_two_pos(a, b).intersect(bounds)
        }
    }
}

/// Cursor sobre el telón con la botonera completa: mano dentro del área, flechas en los bordes, cruz fuera.
pub fn cursor_at(p: Pos2, sel: Option<Rect>, grab: Option<Option<Dir>>) -> CursorIcon {
    match grab {
        Some(None) => return CursorIcon::Grabbing,
        Some(Some(d)) => return d.cursor(),
        None => {}
    }
    let Some(s) = sel else { return CursorIcon::Crosshair };
    if inner(s).contains(p) {
        return CursorIcon::Grab;
    }
    match resize_dir(p, s) {
        Some(d) => d.cursor(),
        None if s.contains(p) => CursorIcon::Default,
        None => CursorIcon::Crosshair,
    }
}

// ───────────────────────────── Icono animado (`face.animated`) ─────────────────────────────

/// Interpolación lineal de una animación SMIL (`keyTimes`/`values`, `calcMode="linear"`).
fn smil(times: &[f32], values: &[f32], t: f32) -> f32 {
    for i in 1..times.len() {
        if t <= times[i] {
            let k = (t - times[i - 1]) / (times[i] - times[i - 1]).max(1e-6);
            return values[i - 1] + (values[i] - values[i - 1]) * k.clamp(0.0, 1.0);
        }
    }
    *values.last().unwrap_or(&0.0)
}

const FACE_TIMES: [f32; 15] = [0.0, 0.4, 0.41, 0.42, 0.43, 0.44, 0.45, 0.6, 0.8, 0.81, 0.82, 0.83, 0.85, 0.87, 1.0];
const FACE_SCALE: [f32; 15] = [1.0, 1.0, 1.2, 1.5, 1.75, 1.82, 1.8, 1.8, 1.8, 1.78, 1.8, 1.4, 1.15, 1.02, 1.0];
const FACE_ROT: [f32; 15] = [0.0, 0.0, 3.0, 5.0, 6.5, 7.0, 7.0, 7.0, 7.0, 6.8, 7.0, 3.0, 1.0, 0.0, 0.0];
const FRAME_TIMES: [f32; 12] = [0.0, 0.4, 0.42, 0.44, 0.47, 0.6, 0.7, 0.8, 0.82, 0.85, 0.87, 1.0];
const FRAME_OPACITY: [f32; 12] = [1.0, 1.0, 0.0, -0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.1, 1.0];
const FRAME_SCALE: [f32; 12] = [1.0, 1.0, 0.8, 0.85, 0.85, 0.85, 0.85, 0.85, 0.85, 1.0, 1.05, 1.0];
/// Duración del ciclo (`dur="5s"`).
pub const ICON_CYCLE: f32 = 5.0;

/// Estado del icono en el punto `phase` (0..1) del ciclo: (escala y giro de la cara, opacidad y escala del marco y
/// del cursor).
pub fn icon_state(phase: f32) -> (f32, f32, f32, f32) {
    let p = phase.rem_euclid(1.0);
    (smil(&FACE_TIMES, &FACE_SCALE, p), smil(&FACE_TIMES, &FACE_ROT, p), smil(&FRAME_TIMES, &FRAME_OPACITY, p).clamp(0.0, 1.0), smil(&FRAME_TIMES, &FRAME_SCALE, p))
}

/// Tramos del ciclo en los que el icono cambia (fuera de ellos está quieto).
pub fn icon_moving(phase: f32) -> bool {
    let p = phase.rem_euclid(1.0);
    (0.4..0.47).contains(&p) || (0.8..0.87).contains(&p)
}

/// SVG del icono de Surf (`face.animated`, 31×27) en un estado. `transform: scale(1.25)` del `svg` incluido: el lienzo
/// es de 38,75×33,75 y el dibujo va centrado.
pub fn icon_svg(state: (f32, f32, f32, f32)) -> String {
    let (fs, fr, op, ms) = state;
    let border = "M7.99725 4.85181L9.88897 4.78168L9.9538 6.53048L8.06209 6.60061C7.33365 6.62761 6.89254 6.64533 6.56467 6.68439C6.3271 6.71269 6.24245 6.74337 6.22546 6.75072C6.08744 6.82773 5.97728 6.94638 5.9107 7.08972C5.90463 7.1072 5.8803 7.19389 5.86967 7.43291C5.85499 7.76277 5.86998 8.20398 5.89699 8.93242L5.92446 9.67336L4.17566 9.73819L4.14819 8.99725C4.09632 7.59808 4.07038 6.8985 4.32287 6.35399C4.54496 5.87503 4.91298 5.47867 5.37418 5.22173C5.8985 4.92962 6.59808 4.90368 7.99725 4.85181ZM4.23812 11.4229L4.34742 14.3711L6.09621 14.3062L5.98692 11.358L4.23812 11.4229ZM23.9038 10.6938L24.0131 13.642L25.7619 13.5772L25.6526 10.629L23.9038 10.6938ZM25.5901 8.94429L25.5627 8.20335C25.5108 6.80418 25.4848 6.1046 25.1927 5.58028C24.9358 5.11908 24.5394 4.75106 24.0605 4.52896C23.516 4.27648 22.8164 4.30242 21.4172 4.35429L19.5254 4.42442L19.5903 6.17322L21.482 6.10309C22.2105 6.07608 22.6517 6.06109 22.9816 6.07576C23.2205 6.0864 23.3072 6.11072 23.3247 6.11679C23.4681 6.18337 23.5867 6.29354 23.6637 6.43156C23.6711 6.44852 23.7018 6.53317 23.7301 6.77077C23.7691 7.09864 23.7868 7.53974 23.8139 8.26818L23.8413 9.00912L25.5901 8.94429ZM25.8243 15.2619L24.0755 15.3267L24.103 16.0676C24.13 16.796 24.145 17.2373 24.1303 17.5671C24.1197 17.8061 24.0954 17.8928 24.0893 17.9103C24.0227 18.0536 23.9125 18.1723 23.7745 18.2493C23.7575 18.2567 23.6729 18.2873 23.4353 18.3156C23.1075 18.3547 22.6663 18.3724 21.9379 18.3994L20.0461 18.4696L20.111 20.2184L22.0027 20.1482C23.4019 20.0963 24.1015 20.0704 24.6258 19.7783C25.087 19.5214 25.455 19.125 25.6771 18.646C25.9296 18.1015 25.9037 17.4019 25.8518 16.0028L25.8243 15.2619ZM6.15867 15.9909L4.40987 16.0558L4.43734 16.7967C4.48921 18.1958 4.51515 18.8954 4.80726 19.4198C5.0642 19.881 5.46056 20.249 5.93952 20.4711C6.48403 20.7235 7.18361 20.6976 8.58278 20.6457L10.4745 20.5756L10.4097 18.8268L8.51795 18.8969C7.78951 18.9239 7.3483 18.9389 7.01845 18.9243C6.77941 18.9136 6.69272 18.8893 6.67525 18.8832C6.53191 18.8167 6.41326 18.7065 6.33625 18.5685C6.32891 18.5515 6.29823 18.4668 6.26992 18.2293C6.23086 17.9014 6.21315 17.4603 6.18614 16.7318L6.15867 15.9909ZM11.6021 4.71816L11.667 6.46696L17.8771 6.23673L17.8123 4.48793L11.6021 4.71816ZM12.1877 20.5121L12.1228 18.7633L18.333 18.5331L18.3978 20.2819L12.1877 20.5121Z";
    let cursor = "M21.5516 16.0591C21.3784 15.8856 21.0819 16.0082 21.0819 16.2534V21.498C21.0819 21.7406 21.3733 21.8644 21.5479 21.6958L22.822 20.4659L22.9158 20.3844H25.2045C25.4493 20.3844 25.5721 20.0885 25.3992 19.9152L21.5516 16.0591Z";
    // `transform-origin` 15 13 (cara y marco) y 23 18 (cursor); la escala y el giro de la cara se suman.
    let about = |cx: f32, cy: f32, inner: String| format!("translate({cx} {cy}) {inner} translate({} {})", -cx, -cy);
    let face = about(15.0, 13.0, format!("scale({fs}) rotate({fr})"));
    let frame = about(15.0, 13.0, format!("scale({ms})"));
    let cur = about(23.0, 18.0, format!("scale({ms})"));
    format!(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="38.75" height="33.75" viewBox="0 0 38.75 33.75"><g transform="translate(19.375 16.875) scale(1.25) translate(-15.5 -13.5)">"##,
            r##"<g transform="{face}"><rect x="16.3409" y="11.4247" width="2.36972" height="1.78768" rx="0.893841" transform="rotate(-91.9771 16.3409 11.4247)" fill="#5B6882"/>"##,
            r##"<rect x="11.481" y="11.6339" width="2.41129" height="1.78768" rx="0.893841" transform="rotate(-91.9771 11.481 11.6339)" fill="#5B6882"/>"##,
            r##"<path d="M10.7994 14.1994C11.5246 15.2186 13.0046 15.9527 14.947 15.8856C16.9726 15.8157 18.4028 14.9812 19.0677 13.9139" stroke="#5B6882" fill="none" stroke-linecap="round" stroke-linejoin="bevel"/></g>"##,
            r##"<g transform="{frame}"><path fill-rule="evenodd" clip-rule="evenodd" d="{border}" fill="#5B6882" opacity="{op}"/></g>"##,
            r##"<g transform="{cur}"><path d="{cursor}" fill="#5B6882" stroke="#5B6882" stroke-width="2" opacity="{op}"/>"##,
            r##"<path fill-rule="evenodd" clip-rule="evenodd" d="{cursor}" fill="#FF6FCA" opacity="{op}"/></g></g></svg>"##
        ),
        face = face,
        frame = frame,
        cur = cur,
        border = border,
        cursor = cursor,
        op = op
    )
}

/// Medida lógica del lienzo del icono (31×27 × 1,25).
pub const ICON_CANVAS: egui::Vec2 = vec2(38.75, 33.75);

/// Textura del icono en un estado (se rehace solo cuando el estado cambia).
pub fn icon_texture(ctx: &egui::Context, phase: f32) -> Option<egui::TextureHandle> {
    let st = icon_state(phase);
    let q = |v: f32| (v * 200.0).round() as i32;
    let key_state = (q(st.0), q(st.1), q(st.2), q(st.3));
    let ppp = ctx.pixels_per_point();
    let key = egui::Id::unique(("surf-vision-face", (ppp * 100.0) as u32));
    let cached: Option<((i32, i32, i32, i32), egui::TextureHandle)> = ctx.data(|d| d.get_temp(key));
    if let Some((k, tex)) = &cached {
        if *k == key_state {
            return Some(tex.clone());
        }
    }
    let svg = icon_svg(st);
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default()).ok()?;
    // Al doble de la medida en píxeles reales para que el filtrado no lo emborrone.
    let w = (ICON_CANVAS.x * 2.0 * ppp).round() as u32;
    let h = (ICON_CANVAS.y * 2.0 * ppp).round() as u32;
    let mut pm = resvg::tiny_skia::Pixmap::new(w, h)?;
    let size = tree.size();
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height()), &mut pm.as_mut());
    let img = egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], pm.data());
    let tex = match cached {
        Some((_, mut tex)) => {
            tex.set(img, egui::TextureOptions::LINEAR);
            tex
        }
        None => ctx.load_texture("surf-vision-face", img, egui::TextureOptions::LINEAR),
    };
    ctx.data_mut(|d| d.insert_temp(key, (key_state, tex.clone())));
    Some(tex)
}

/// Pide el siguiente repintado del icono: seguido mientras se mueve; si no, al empezar el siguiente tramo.
pub fn icon_schedule(ctx: &egui::Context, since: Instant) {
    let phase = since.elapsed().as_secs_f32() / ICON_CYCLE;
    if icon_moving(phase) {
        ctx.request_repaint();
        return;
    }
    let p = phase.rem_euclid(1.0);
    let next = [0.4f32, 0.8, 1.4].into_iter().find(|s| *s > p).unwrap_or(1.4);
    ctx.request_repaint_after(std::time::Duration::from_secs_f32((next - p) * ICON_CYCLE));
}

// ───────────────────────────── Botonera ─────────────────────────────

/// Lo que se ha pulsado en la botonera.
pub(super) enum Act {
    Save,
    Copy,
    Prompts(Rect),
    Models(Rect),
    Ask(String),
}

/// Colores de la botonera (`light-dark(...)` de Surf).
struct Pal {
    bg: Color32,
    border: Color32,
    ink: Color32,
}

fn pal(dark: bool) -> Pal {
    if dark {
        Pal { bg: Color32::from_rgb(24, 24, 24), border: rgba(255, 255, 255, 0.085), ink: Color32::WHITE }
    } else {
        Pal { bg: Color32::WHITE, border: rgba(0, 0, 0, 0.125), ink: Color32::from_rgb(0x22, 0x22, 0x22) }
    }
}

/// Icono del proveedor del modelo (el `icon` de los modelos de Surf).
fn provider_icon(p: surf_ai::models::Provider) -> &'static str {
    use surf_ai::models::Provider as P;
    match p {
        P::OpenAi => "provider-openai",
        P::Anthropic => "provider-claude",
        P::Google => "provider-gemini",
        P::Custom => "settings-provider",
    }
}

impl App {
    /// Dibuja la botonera bajo el área (capa de delante: en Surf va por encima de todo, también de la barra).
    pub(super) fn chat_vision_toolbox(&mut self, ctx: &egui::Context, pk: &mut Picker, full: Rect, web: Rect) -> Option<Act> {
        let s = pk.sel?;
        let dark = self.tk.dark;
        let pal = pal(dark);
        let model = super::config::ai_settings(&self.settings).selected();
        let no_vision = model.as_ref().is_some_and(|m| !m.vision);
        // Medidas (fuente base 14 px; `.toolbox > ul` a .9em = 12,6 px).
        let zero = crate::kit::text(ctx, "0", crate::theme::ui(14.0, 400), pal.ink, 0.0, None).size().x;
        let w = (44.0 * zero).round().min(web.width() - 8.0);
        let fs = 12.6;
        let bfont = crate::theme::ui(fs, 450);
        let pad_g = 0.2 * fs; // padding de `ul.buttonGroup`
        let (bpx, bpy) = (0.7 * fs, 0.25 * fs); // padding de cada botón
        let gap = 0.5 * zero * fs / 14.0; // .5ch
        let bh = (fs * 1.5).max(16.0) + 2.0 * bpy;
        let group_h = 1.0 + 2.0 * pad_g + bh;
        let input_h = 1.0 + 12.0 + 26.0 + 12.0 + 1.0;
        let dfs = 11.2; // `.vision-disclaimer { font-size: .8em }`
        let dis_h = if no_vision { 2.0 * dfs * 1.5 + 2.0 * 0.45 * dfs + 1.0 } else { 0.0 };
        let total_h = group_h + input_h - 1.0 + dis_h;
        // Colocación (`top: anchor(end) + 1em`, centrada; `insetTools` si el área acaba a menos de 100 px del borde).
        let left = (s.center().x - w / 2.0).clamp(web.left() + 4.0, (web.right() - 4.0 - w).max(web.left() + 4.0));
        let mut top = if s.bottom() > full.bottom() - 100.0 { s.bottom() - 14.0 - total_h } else { s.bottom() + 14.0 };
        let probe = Rect::from_min_size(pos2(left, top), vec2(w, total_h));
        if pk.bar && pk.bar_rect.is_some_and(|b| b.expand(6.0).intersects(probe)) {
            top = (s.top() - 14.0 - total_h).max(web.top() + 4.0);
        }
        let mut act = None;
        let resizing = pk.grab.is_some();
        egui::Area::new(egui::Id::unique("surf-vision-toolbox")).order(egui::Order::Foreground).fixed_pos(pos2(left, top)).constrain(false).fade_in(false).show(ctx, |ui| {
            let p = ui.painter().clone();
            // ── Pestaña de botones ──
            let labels: [(&str, &str, bool); 3] = [(t("vision.save"), "ctx-save", false), (t("vision.copy"), "vision-copy", false), (t("vision.prompts"), "vision-sparkles", true)];
            let gals: Vec<_> = labels.iter().map(|(l, _, _)| crate::kit::text(ctx, l, bfont.clone(), pal.ink, 0.13, None)).collect();
            let icon = 16.0;
            let widths: Vec<f32> = gals.iter().map(|g| bpx + g.size().x + gap + icon + bpx).collect();
            let gw = 2.0 + 2.0 * pad_g + widths.iter().sum::<f32>();
            let group = Rect::from_min_size(pos2(left + fs, top), vec2(gw, group_h));
            let input = Rect::from_min_size(pos2(left, group.bottom() - 1.0), vec2(w, input_h));
            let whole = Rect::from_min_max(pos2(left, top), pos2(left + w, input.bottom() + dis_h));
            // Lo que no es botón tampoco deja pasar el clic al telón.
            ui.interact(group.union(input).union(whole.intersect(Rect::from_min_size(pos2(left + 11.2, input.bottom()), vec2(w, dis_h)))), ui.scope_id().with("vision-tb-bg"), Sense::click());
            pk.toolbox = Some(group.union(input));
            let corner = egui::CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 };
            p.rect(group, corner, pal.bg, Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
            let mut x = group.left() + 1.0 + pad_g;
            let radii = 12.0 - pad_g;
            for (k, ((label, ic, icon_first), g)) in labels.iter().zip(gals).enumerate() {
                let r = Rect::from_min_size(pos2(x, group.top() + 1.0 + pad_g), vec2(widths[k], bh));
                let resp = ui.interact(r, ui.scope_id().with(("vision-tb", k)), if resizing { Sense::hover() } else { Sense::click() });
                let active = k == 2 && self.kit.dropdown.as_ref().is_some_and(|d| d.target == PROMPTS_TARGET);
                let hot = resp.hovered() || active;
                let ink = if hot { Color32::from_rgb(0x22, 0x22, 0x22) } else { pal.ink };
                if hot {
                    let cr = egui::CornerRadius { nw: if k == 0 { radii as u8 } else { 0 }, ne: if k == 2 { radii as u8 } else { 0 }, sw: 0, se: 0 };
                    p.rect_filled(r, cr, rgba(147, 199, 253, 0.9));
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
                let gy = r.center().y - g.size().y / 2.0;
                let iy = r.center().y - icon / 2.0;
                if *icon_first {
                    self.icons.paint(&p, ic, Rect::from_min_size(pos2(r.left() + bpx, iy), vec2(icon, icon)), ink);
                    p.galley(pos2(r.left() + bpx + icon + gap, gy), g, ink);
                } else {
                    let gwid = g.size().x;
                    p.galley(pos2(r.left() + bpx, gy), g, ink);
                    self.icons.paint(&p, ic, Rect::from_min_size(pos2(r.left() + bpx + gwid + gap, iy), vec2(icon, icon)), ink);
                }
                let _ = label;
                if resp.clicked() {
                    act = Some(match k {
                        0 => Act::Save,
                        1 => Act::Copy,
                        _ => Act::Prompts(r),
                    });
                }
                x = r.right();
            }
            // ── Campo «Pregúntame lo que quieras» (`.chat-input-wrapper`, `shadow-lg`) ──
            for (dy, blur, a) in [(10.0, 15.0, 0.1), (4.0, 6.0, 0.1)] {
                let sh = egui::epaint::Shadow { offset: [0, dy as i8], blur: blur as u8, spread: 0, color: rgba(0, 0, 0, a) };
                p.add(sh.as_shape(input.shrink(3.0), 14.0));
            }
            p.rect(input, 14.0, pal.bg, Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
            let btn = 28.0;
            let send = Rect::from_min_size(pos2(input.right() - 16.0 + 4.0 - btn, input.center().y - btn / 2.0), vec2(btn, btn));
            let mbtn = send.translate(vec2(-(btn + 4.0), 0.0));
            // Selector de modelo: el icono del modelo elegido.
            let mresp = ui.interact(mbtn, ui.scope_id().with("vision-tb-model"), Sense::click());
            let mopen = self.kit.dropdown.as_ref().is_some_and(|d| d.target == MODELS_TARGET);
            if mresp.hovered() || mopen {
                p.rect_filled(mbtn, 8.0, if dark { rgba(255, 255, 255, 0.1) } else { rgba(0, 0, 0, 0.06) });
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            let micon = model.as_ref().map(|m| provider_icon(m.provider)).unwrap_or("settings-provider");
            self.icons.paint(&p, micon, Rect::from_center_size(mbtn.center(), vec2(16.0, 16.0)), if matches!(micon, "provider-claude" | "provider-gemini") { Color32::WHITE } else { pal.ink });
            if mresp.clicked() {
                act = Some(Act::Models(mbtn));
            }
            // Enviar (icono `cursor` naranja de Surf).
            let sresp = ui.interact(send, ui.scope_id().with("vision-tb-send"), Sense::click());
            if sresp.hovered() {
                p.rect_filled(send, 8.0, if dark { rgba(255, 255, 255, 0.1) } else { rgba(0, 0, 0, 0.06) });
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            self.icons.paint(&p, "chat-send", Rect::from_center_size(send.center(), vec2(18.4, 16.1)), Color32::WHITE);
            let sresp = sresp.on_hover_text(t("vision.send"));
            let field = Rect::from_min_max(pos2(input.left() + 16.0, input.top() + 12.0), pos2(mbtn.left() - 8.0, input.bottom() - 12.0));
            let te_resp = {
                let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(field));
                let v = &mut ui.style_mut().visuals;
                v.override_text_color = Some(pal.ink);
                v.weak_text_color = Some(if dark { rgba(255, 255, 255, 0.45) } else { Color32::from_rgb(0x9c, 0xa3, 0xaf) });
                v.selection.bg_fill = rgba(59, 130, 246, 0.3);
                v.text_cursor.stroke = Stroke::new(1.5, pal.ink);
                let te = egui::TextEdit::singleline(&mut pk.input)
                    .hint_text(t("vision.ask"))
                    .font(crate::theme::ui(14.5, 400))
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .align(Align2::LEFT_CENTER)
                    .desired_width(field.width());
                ui.put(field, te)
            };
            // `autofocus`: el teclado va al campo al aparecer la botonera.
            if !pk.input_focused {
                pk.input_focused = true;
                te_resp.request_focus();
            }
            let enter = te_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (enter || sresp.clicked()) && !pk.input.trim().is_empty() {
                act = Some(Act::Ask(pk.input.trim().to_owned()));
            }
            // ── Aviso de modelo sin visión (`.vision-disclaimer`) ──
            if let (true, Some(m)) = (no_vision, model.as_ref()) {
                let orange = Color32::from_rgb(0xf1, 0x98, 0x40);
                let f = crate::theme::ui(dfs, 450);
                let l1 = crate::kit::text(ctx, &format!("{} {}.", t("vision.no_vision_a"), m.label), f.clone(), orange, 0.112, None);
                let l2 = crate::kit::text(ctx, t("vision.no_vision_b"), f, orange, 0.112, None);
                let (px, py) = (0.75 * dfs, 0.45 * dfs);
                let iw = 19.0;
                let dw = px + iw + 0.75 * dfs + l1.size().x.max(l2.size().x) + px;
                let d = Rect::from_min_size(pos2(left + dfs, input.bottom()), vec2(dw.min(w - dfs), dis_h));
                let cr = egui::CornerRadius { nw: 0, ne: 0, sw: 12, se: 12 };
                p.rect(d, cr, Color32::WHITE, Stroke::new(1.0, rgba(0, 0, 0, 0.15)), egui::StrokeKind::Inside);
                // El icono va con `transform: scale(1.5)`.
                let ic = Rect::from_center_size(pos2(d.left() + px + iw / 2.0, d.center().y), vec2(iw * 1.5, iw * 1.5 * 29.0 / 31.0));
                self.icons.paint(&p, "vision-off", ic, orange);
                let tx = d.left() + px + iw + 0.75 * dfs;
                let lh = dfs * 1.5;
                p.galley(pos2(tx, d.top() + py + (lh - l1.size().y) / 2.0), l1, orange);
                p.galley(pos2(tx, d.top() + py + lh + (lh - l2.size().y) / 2.0), l2, orange);
            }
        });
        act
    }

    /// Abre el desplegable de prompts de la botonera (los guardados; «Añadir prompt» al pie).
    pub(super) fn chat_vision_prompts(&mut self, anchor: Rect) {
        self.chat_prompts_reload();
        self.chat.prompts.anchor = Some(anchor);
        let rows: Vec<Row> = self.chat.prompts.items.iter().enumerate().map(|(i, p)| Row::Entry(Entry::new("chat.vision-prompt", Glyph::Emoji(p.emoji.clone()), p.name.clone()).arg(i as u64))).collect();
        let d = Dropdown::new(anchor, rows).target(PROMPTS_TARGET).footer(Footer::Row(Entry::new("chat.vision-prompt-add", Glyph::Icon("plus-small"), t("vision.add_prompt"))));
        self.kit_open_dropdown(d);
        self.mark(&format!("chat: Visión, prompts ({})", self.chat.prompts.items.len()));
    }

    /// Abre el selector de modelo del campo (Surf `ModelPicker`: modelos por proveedor, «Visión no compatible» en los
    /// que no la tienen, «Configurar modelos» al pie).
    pub(super) fn chat_vision_models(&mut self, anchor: Rect) {
        let ai = super::config::ai_settings(&self.settings);
        let sel = ai.selected().map(|m| m.id);
        let models = ai.models();
        let mut rows = Vec::new();
        for (i, m) in models.iter().enumerate() {
            if i > 0 && models[i - 1].provider != m.provider {
                rows.push(Row::Separator);
            }
            let mut e = Entry::new("chat.vision-model", Glyph::Icon(provider_icon(m.provider)), m.label.clone()).arg(i as u64).active(sel.as_deref() == Some(m.id.as_str()));
            if !m.vision {
                e = e.description(t("vision.no_vision"));
            }
            rows.push(Row::Entry(e));
        }
        let d = Dropdown::new(anchor, rows).target(MODELS_TARGET).footer(Footer::Row(Entry::new("chat.vision-models-config", Glyph::Icon("settings-ai"), t("vision.configure"))));
        self.kit_open_dropdown(d);
    }

    /// Filas elegidas en los desplegables de la botonera (`chat.vision-*`, desde `chat_action`).
    pub(crate) fn chat_vision_action(&mut self, id: &str, arg: u64, ctx: &egui::Context) {
        self.mark(&format!("chat: {id} {arg}"));
        match id {
            "chat.vision-prompt" => {
                let Some(p) = self.chat.prompts.items.get(arg as usize).cloned() else { return };
                let text = if p.content.trim().is_empty() { p.name.clone() } else { p.content.clone() };
                if let Some(pk) = self.chat.picker.take() {
                    self.chat_vision_ask(ctx, pk, &text);
                }
            }
            "chat.vision-prompt-add" => self.chat_prompts_action("chat.prompt-add", 0),
            "chat.vision-model" => {
                let models = super::config::ai_settings(&self.settings).models();
                if let Some(m) = models.get(arg as usize) {
                    let mut s = self.settings.clone();
                    s.settings.selected_model = m.id.clone();
                    self.apply_settings(s, ctx);
                }
            }
            "chat.vision-models-config" => {
                self.open_settings(ctx);
                self.setwin.set_page(crate::settings::Page::Ai);
            }
            _ => {}
        }
    }

    /// Recorte del área en píxeles de la foto.
    pub(super) fn chat_vision_crop(pk: &Picker) -> Option<(u32, u32, u32, u32)> {
        let (s, img, web) = (pk.sel?, pk.img.as_ref()?, pk.area);
        let (iw, ih) = (img.width() as f32, img.height() as f32);
        let x = ((s.left() - web.left()) * iw / web.width()).max(0.0) as u32;
        let y = ((s.top() - web.top()) * ih / web.height()).max(0.0) as u32;
        let w = ((s.width() * iw / web.width()).round() as u32).clamp(1, img.width().saturating_sub(x).max(1));
        let h = ((s.height() * ih / web.height()).round() as u32).clamp(1, img.height().saturating_sub(y).max(1));
        Some((x, y, w, h))
    }

    /// El área a tamaño real (lo que guardan «Guardar» y «Copiar» en Surf: PNG sin reducir).
    fn chat_vision_full(pk: &Picker) -> Option<image::RgbaImage> {
        let (x, y, w, h) = Self::chat_vision_crop(pk)?;
        Some(image::imageops::crop_imm(pk.img.as_ref()?, x, y, w, h).to_image())
    }

    /// Pregunta (campo o prompt) con la captura del área: la captura entra en el contexto del chat y la pregunta va al
    /// chat del panel de notas. Cierra Visión (y la barra con la que iba).
    pub(super) fn chat_vision_ask(&mut self, ctx: &egui::Context, pk: Picker, query: &str) {
        let crop = Self::chat_vision_crop(&pk);
        let img = pk.img.clone().unwrap_or_default();
        self.chat_shot_finish(&pk, ctx);
        match prepare(&img, crop) {
            Ok((jpeg, w, h)) => {
                self.mark(&format!("chat: Visión pregunta con la captura ({w}×{h}, {} caracteres)", query.chars().count()));
                self.chat_shot_add(ctx, jpeg, w, h);
                self.chat_ask_text(query);
            }
            Err(e) => {
                self.mark(&format!("chat: captura fallida: {e}"));
                self.kit.toasts.error(crate::i18n::tr("No se ha podido hacer la captura"));
            }
        }
    }

    /// «Guardar»: la captura a Mis cosas (PNG) y al contexto activo, como Surf (`save-screenshot`).
    pub(super) fn chat_vision_save(&mut self, ctx: &egui::Context, pk: Picker) {
        let png = Self::chat_vision_full(&pk).and_then(|i| {
            let mut out = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(i).write_to(&mut out, image::ImageFormat::Png).ok().map(|_| out.into_inner())
        });
        self.chat_shot_finish(&pk, ctx);
        let url = self.tabs.iter().find(|t| Some(t.id) == pk.tab).filter(|_| !self.desk.visible()).map(|t| t.url.clone()).unwrap_or_default();
        let active = self.desk.scope().to_owned();
        let saved = png.and_then(|png| {
            let store = self.stuff.store()?;
            let new = surf_store::NewResource {
                resource_type: "image/png".into(),
                name: screenshot_name(&url),
                source_uri: url.clone(),
                alt: format!("Screenshot of {} taken on {}", if url.is_empty() { "surf" } else { &url }, local_stamp(false)),
                user_context: "Screenshot taken via WebviewWrapper".into(),
                tags: vec![(surf_store::tag::SAVED_WITH_ACTION.into(), "screenshot".into())],
                data: Some(png),
            };
            let r = store.create_resource(&new).ok()?;
            if !active.is_empty() && !active.starts_with("$$") && store.get_space(&active).ok().flatten().is_some() {
                let _ = crate::stuff::data::add_to_space(store, &active, std::slice::from_ref(&r.id));
            }
            Some(r.id)
        });
        match saved {
            Some(id) => {
                self.stuff.changed();
                self.kit.toasts.success(t("vision.saved"));
                self.mark(&format!("chat: Visión, captura guardada en Mis cosas ({id})"));
            }
            None => {
                self.kit.toasts.error(t("vision.save_failed"));
            }
        }
    }

    /// «Copiar»: el área a tamaño real al portapapeles.
    pub(super) fn chat_vision_copy(&mut self, ctx: &egui::Context, pk: Picker) {
        let img = Self::chat_vision_full(&pk);
        self.chat_shot_finish(&pk, ctx);
        if let Some(i) = img {
            ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()));
            self.kit.toasts.success(t("vision.copied"));
            self.mark(&format!("chat: Visión, captura copiada ({}×{})", i.width(), i.height()));
        }
    }
}

/// Nombre del recurso como Surf: el dominio sin `www.` ni la terminación, y la fecha
/// (`screenshot-<dominio>--MM-DD-AAAA--HH-MM-SS.png`).
pub fn screenshot_name(url: &str) -> String {
    let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| "surf.browser".into());
    let host = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    let parts: Vec<&str> = host.split('.').collect();
    let base = if parts.len() > 1 { parts[..parts.len() - 1].join(".") } else { host.clone() };
    format!("screenshot-{base}--{}.png", local_stamp(true))
}

/// Fecha y hora locales: para el nombre (`MM-DD-AAAA--HH-MM-SS`) o legible (`DD/MM/AAAA HH:MM:SS`).
fn local_stamp(for_name: bool) -> String {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    if for_name {
        format!("{:02}-{:02}-{:04}--{:02}-{:02}-{:02}", st.wMonth, st.wDay, st.wYear, st.wHour, st.wMinute, st.wSecond)
    } else {
        format!("{:02}/{:02}/{:04} {:02}:{:02}:{:02}", st.wDay, st.wMonth, st.wYear, st.wHour, st.wMinute, st.wSecond)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grab_zones_and_resize() {
        let s = Rect::from_min_size(pos2(100.0, 100.0), vec2(200.0, 100.0));
        // Interior = mover; bandas de 18 px a cada lado del borde = redimensionar; esquinas a 18 px.
        assert!(inner(s).contains(pos2(150.0, 150.0)));
        assert_eq!(resize_dir(pos2(105.0, 104.0), s), Some(Dir { l: true, t: true, r: false, b: false }));
        assert_eq!(resize_dir(pos2(310.0, 150.0), s), Some(Dir { l: false, t: false, r: true, b: false }));
        assert_eq!(resize_dir(pos2(200.0, 190.0), s), Some(Dir { l: false, t: false, r: false, b: true }));
        assert_eq!(resize_dir(pos2(400.0, 400.0), s), None);
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 400.0));
        // Mover sin salirse.
        assert_eq!(regrab(s, None, vec2(-500.0, 0.0), bounds), Rect::from_min_size(pos2(0.0, 100.0), vec2(200.0, 100.0)));
        // Esquina de abajo a la derecha: crece.
        let r = regrab(s, Some(Dir { l: false, t: false, r: true, b: true }), vec2(50.0, 20.0), bounds);
        assert_eq!(r, Rect::from_min_max(pos2(100.0, 100.0), pos2(350.0, 220.0)));
        // Borde izquierdo pasado del derecho: se da la vuelta.
        let r = regrab(s, Some(Dir { l: true, t: false, r: false, b: false }), vec2(250.0, 0.0), bounds);
        assert_eq!(r, Rect::from_min_max(pos2(300.0, 100.0), pos2(350.0, 200.0)));
    }

    #[test]
    fn face_animation_follows_surf_keyframes() {
        // Quieto al principio; a mitad del ciclo, la cara crece 1,8 y gira 7°, el marco y el cursor no se ven.
        assert_eq!(icon_state(0.1), (1.0, 0.0, 1.0, 1.0));
        let (fs, fr, op, ms) = icon_state(0.7);
        assert!((fs - 1.8).abs() < 1e-4 && (fr - 7.0).abs() < 1e-4 && op == 0.0 && (ms - 0.85).abs() < 1e-4);
        assert!(icon_moving(0.42) && !icon_moving(0.6) && !icon_moving(0.95));
        // El SVG se lee y se dibuja.
        let svg = icon_svg(icon_state(0.43));
        assert!(resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default(), &resvg::usvg::Resolvers::default()).is_ok());
        assert!(screenshot_name("https://www.es.wikipedia.org/wiki/X").starts_with("screenshot-es.wikipedia--"));
    }
}
