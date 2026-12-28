//! Lo que se ve del ciclo de vida: píldora de carga dentro del área web, página de cuelgue, barras de audio y favicon
//! giratorio de las pestañas que suenan (spec 20, B.7-B.10).
use std::time::Duration;

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke};

use crate::i18n::tr;
use crate::theme::{ui as uifont, WEB_RADIUS};
use crate::web::TabId;
use crate::App;

use super::page::Failure;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashChoice {
    Reload,
    /// Página de error de carga: volver a pedir la misma dirección.
    Retry,
    Wait,
    Close,
}

/// Curva `ease` de CSS (la de las animaciones sin `animation-timing-function`).
fn ease(t: f32) -> f32 {
    crate::kit::bezier(0.25, 0.1, 0.25, 1.0, t)
}

/// Fase de una animación `alternate` infinita de `period` segundos: 0→1→0…
fn alternate(time: f64, period: f64) -> f32 {
    let n = time / period;
    let f = n.fract() as f32;
    if (n.floor() as i64) % 2 == 0 {
        f
    } else {
        1.0 - f
    }
}

/// Píldora de carga (`@keyframes border-width`, 0,7 s alternate): 36→124 px de ancho, opacidad 0→1, escala .8→1,
/// degradado `sky-500/90 → sky-100/50 → sky-500/90`, 6 px de alto a 7 px del borde superior de la página.
pub fn pill_rect(web: Rect, time: f64) -> (Rect, f32) {
    let e = ease(alternate(time, 0.7));
    let scale = 0.8 + 0.2 * e;
    let w = (36.0 + (124.0 - 36.0) * e) * scale;
    let h = 6.0 * scale;
    let c = pos2(web.center().x, web.top() + 7.0 + 3.0);
    (Rect::from_center_size(c, vec2(w, h)), e)
}

fn paint_pill(p: &egui::Painter, r: Rect, alpha: f32) {
    let sky500 = |a: f32| Color32::from_rgba_unmultiplied(0x0e, 0xa5, 0xe9, (a * alpha * 255.0) as u8);
    let sky100 = |a: f32| Color32::from_rgba_unmultiplied(0xe0, 0xf2, 0xfe, (a * alpha * 255.0) as u8);
    let stops = [(0.0, sky500(0.9)), (0.5, sky100(0.5)), (1.0, sky500(0.9))];
    let mut mesh = egui::Mesh::default();
    for (k, (t, c)) in stops.iter().enumerate() {
        let x = r.left() + r.width() * t;
        mesh.colored_vertex(pos2(x, r.top()), *c);
        mesh.colored_vertex(pos2(x, r.bottom()), *c);
        if k > 0 {
            let i = (k * 2) as u32;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Barras de audio (`svg.bar-visualizer`, 4 barras, `viewBox 0 0 100 100`, hueco 10, `ry 10`): cada una escala en
/// vertical 1 → .5 → 1 con su duración (1500 ± 150 ms) y retraso (i·100 ± 200 ms), fijos por pestaña.
pub fn paint_audio_bars(p: &egui::Painter, r: Rect, color: Color32, time: f64, seed: u64, still: bool) {
    let unit = r.width() / 100.0;
    let bw = 17.5 * unit;
    let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut rnd = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s % 1000) as f64 / 1000.0 * 2.0 - 1.0
    };
    for i in 0..4 {
        let dur = 1.5 + 0.15 * rnd();
        let delay = i as f64 * 0.1 + 0.2 * rnd();
        let k = if still {
            1.0
        } else {
            let ph = ((time - delay).rem_euclid(dur) / dur) as f32;
            // 0 → 50 % → 100 %: 1 → .5 → 1, con la curva cubic-bezier(.25,.1,.25,1) en cada tramo.
            if ph < 0.5 {
                1.0 - 0.5 * ease(ph * 2.0)
            } else {
                0.5 + 0.5 * ease((ph - 0.5) * 2.0)
            }
        };
        let x = r.left() + (i as f32) * (bw + 10.0 * unit);
        let h = r.height() * k;
        let bar = Rect::from_center_size(pos2(x + bw / 2.0, r.center().y), vec2(bw, h));
        p.rect_filled(bar, (10.0 * unit).min(bw / 2.0), color);
    }
}

/// Favicon girando (`spin 13.5s linear infinite`) cuando la pestaña suena y están activados los iconos giratorios.
pub fn paint_spinning(p: &egui::Painter, r: Rect, tex: &egui::TextureHandle, time: f64) {
    let a = (time / 13.5).fract() as f32 * std::f32::consts::TAU;
    let mut m = egui::Mesh::with_texture(tex.id());
    m.add_rect_with_uv(r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    m.rotate(egui::emath::Rot2::from_angle(a), r.center());
    p.add(egui::Shape::mesh(m));
}

impl App {
    /// Flotantes del ciclo de vida sobre la zona web: píldora de carga y página de cuelgue. Va después de los demás
    /// flotantes y antes de `output_hook` (añade sus huecos a `overlays`).
    pub(crate) fn life_show(&mut self, ctx: &egui::Context, web: Rect) {
        if self.desk.visible() || self.notes_full_note().is_some() {
            return;
        }
        let Some(t) = self.tabs.get(self.active) else { return };
        let id = t.id;
        let crash = self.life.tabs.get(&id).and_then(|l| l.crash);
        if let Some(f) = crash {
            self.life_crash_page(ctx, web, id, f);
            return;
        }
        let load_error = self.life.tabs.get(&id).and_then(|l| l.load_error);
        if let (Some(st), Some(_)) = (load_error, t.web.as_ref()) {
            let (title, text, code) = load_error_texts(st);
            self.life_error_page(ctx, web, id, title, text, code, &[(tr("Recargar página"), CrashChoice::Retry, true)]);
            return;
        }
        if t.loading && t.web.is_some() && !self.fullscreen_web {
            let time = ctx.input(|i| i.time);
            let (r, e) = pill_rect(web, time);
            egui::Area::new(egui::Id::unique("surf-life-pill")).order(egui::Order::Foreground).interactable(false).fixed_pos(r.min).constrain(false).fade_in(false).show(ctx, |ui| {
                ui.allocate_rect(r, Sense::hover());
                paint_pill(ui.painter(), r, e);
            });
            self.overlays.push((r, r.height() / 2.0));
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    /// Página de error en la zona web (estilo de la página de error de Surf: icono de aviso, título, texto, URL,
    /// código y botones). Bloqueo: «Cerrar página» / «Recargar página». Sin respuesta: «Esperar» / «Recargar página».
    fn life_crash_page(&mut self, ctx: &egui::Context, web: Rect, id: TabId, f: Failure) {
        let (title, text, code) = match f {
            Failure::Unresponsive => (tr("La página web no responde"), tr("La página web no responde. ¿Quieres esperar o recargarla?"), "RENDER_PROCESS_UNRESPONSIVE (2)".to_owned()),
            _ => (tr("No se ha podido cargar la web"), tr("La página web se ha bloqueado. ¿Quieres cerrarla o recargarla?"), "RENDER_PROCESS_EXITED (1)".to_owned()),
        };
        let buttons: [(&str, CrashChoice, bool); 2] = if f == Failure::Unresponsive {
            [(tr("Esperar"), CrashChoice::Wait, false), (tr("Recargar página"), CrashChoice::Reload, true)]
        } else {
            [(tr("Cerrar página"), CrashChoice::Close, false), (tr("Recargar página"), CrashChoice::Reload, true)]
        };
        self.life_error_page(ctx, web, id, title, text, code, &buttons);
    }

    /// Página de error de Surf en la zona web: icono, título, texto, dirección, código y botones.
    #[allow(clippy::too_many_arguments)]
    fn life_error_page(&mut self, ctx: &egui::Context, web: Rect, id: TabId, title: &str, text: &str, code: String, buttons: &[(&str, CrashChoice, bool)]) {
        let dark = self.settings.dark;
        let (bg, fg) = if dark { (Color32::from_rgb(0x17, 0x17, 0x17), Color32::from_rgb(0xf5, 0xf5, 0xf5)) } else { (Color32::WHITE, Color32::from_rgb(0x17, 0x17, 0x17)) };
        let url = self.tabs.iter().find(|t| t.id == id).map(|t| t.url.clone()).unwrap_or_default();
        // Sin respuesta, el webview sigue ahí: la página de error va encima, en un hueco del tamaño de la zona web.
        let mut choice = None;
        egui::Area::new(egui::Id::unique("surf-life-crash")).order(egui::Order::Foreground).fixed_pos(web.min).constrain(false).fade_in(false).show(ctx, |ui| {
            ui.allocate_rect(web, Sense::hover());
            let p = ui.painter();
            p.rect_filled(web, WEB_RADIUS, bg);
            let w = 600.0_f32.min(web.width() * 0.9);
            let x = web.center().x - w / 2.0;
            let mut y = web.center().y - 130.0;
            let ic = Rect::from_min_size(pos2(x, y), vec2(40.0, 40.0));
            self.icons.paint(p, "alert-triangle", ic, fg);
            y += 40.0 + 28.0;
            let g = p.layout(title.to_owned(), uifont(21.0, 700), fg, w);
            p.galley(pos2(x, y), g.clone(), fg);
            y += g.size().y + 28.0;
            let g = p.layout(text.to_owned(), uifont(15.4, 400), fg, w);
            p.galley(pos2(x, y), g.clone(), fg);
            y += g.size().y + 28.0;
            let link = Color32::from_rgb(0x42, 0x5d, 0xf3);
            let g = p.layout_no_wrap(url.clone(), uifont(15.4, 400), link);
            let g = if g.size().x > w { p.layout(url.chars().take(120).collect(), uifont(15.4, 400), link, w) } else { g };
            p.galley(pos2(x, y), g.clone(), link);
            y += g.size().y + 28.0;
            let g = p.layout_no_wrap(code.clone(), FontId::monospace(15.4), fg.gamma_multiply(0.5));
            p.galley(pos2(x, y), g.clone(), fg);
            y += g.size().y + 28.0;
            let mut bx = x;
            for (k, &(label, c, primary)) in buttons.iter().enumerate() {
                let g = p.layout_no_wrap(label.to_owned(), uifont(15.4, 500), Color32::WHITE);
                let r = Rect::from_min_size(pos2(bx, y), vec2(g.size().x + 28.0, g.size().y + 14.0));
                let resp = ui.interact(r, ui.scope_id().with(("btn", k)), Sense::click());
                let r = if resp.is_pointer_button_down_on() { r.shrink2(r.size() * 0.025) } else { r };
                let (fill, text) = if primary {
                    (if resp.hovered() { Color32::from_rgb(0xf9, 0x2d, 0x90) } else { Color32::from_rgb(0xf7, 0x3b, 0x95) }, Color32::WHITE)
                } else {
                    (if resp.hovered() { fg.gamma_multiply(0.12) } else { fg.gamma_multiply(0.06) }, fg)
                };
                p.rect(r, 8.0, fill, Stroke::NONE, egui::StrokeKind::Inside);
                p.text(r.center(), Align2::CENTER_CENTER, label, uifont(15.4, 500), text);
                if resp.clicked() {
                    choice = Some(c);
                }
                bx = r.right() + 12.0;
            }
        });
        self.overlays.push((web, WEB_RADIUS));
        if let Some(c) = choice {
            self.life_crash_choice(id, c);
        }
    }

    /// Silenciar / activar el sonido de una pestaña (menú de la pestaña; Surf no tiene botón propio).
    pub(crate) fn life_toggle_mute(&mut self, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        let id = t.id;
        let muted = !self.life.tabs.get(&id).is_some_and(|l| l.muted);
        if let Some(w) = &t.web {
            super::page::set_muted(w, muted);
        }
        self.life.tab(id).muted = muted;
    }

    pub(crate) fn life_muted(&self, id: TabId) -> bool {
        self.life.tabs.get(&id).is_some_and(|l| l.muted)
    }
}

/// Título, texto y código de la página de error de carga (tabla de Surf por código de red de Chromium; lo que no está
/// en ella, «No se ha podido cargar la web»).
fn load_error_texts(st: i32) -> (&'static str, &'static str, String) {
    use crate::i18n::en;
    let generic = en("An error occurred while trying to load the page.");
    if st >= 1000 {
        let code = st - 1000;
        let title = match code {
            404 => "Not Found",
            500 => "Internal Server Error",
            _ => "Failed to load website",
        };
        return (en(title), generic, format!("HTTP_ERROR ({code})"));
    }
    let (title, name, n) = match st {
        13 => ("Name Not Resolved", "NAME_NOT_RESOLVED", -105),
        11 => ("Internet Disconnected", "INTERNET_DISCONNECTED", -106),
        7 => ("Connection Timed Out", "CONNECTION_TIMED_OUT", -118),
        10 => ("Connection Reset", "CONNECTION_RESET", -101),
        12 => ("Website Refused to Connect", "CONNECTION_REFUSED", -102),
        6 => ("Address Unreachable", "ADDRESS_UNREACHABLE", -109),
        15 => ("Too Many Redirects", "TOO_MANY_REDIRECTS", -310),
        1 => ("Failed to load website", "CERT_COMMON_NAME_INVALID", -200),
        2 => ("Failed to load website", "CERT_DATE_INVALID", -201),
        3 => ("Failed to load website", "BAD_SSL_CLIENT_AUTH_CERT", -117),
        4 => ("Failed to load website", "CERT_REVOKED", -206),
        5 => ("Failed to load website", "CERT_INVALID", -207),
        8 => ("Failed to load website", "INVALID_HTTP_RESPONSE", -370),
        0 => ("Website Refused to Connect", "CONNECTION_REFUSED", -102),
        _ => ("Failed to load website", "UNEXPECTED", -9),
    };
    let text = if st == 11 { en("Connection issue detected. Please check your internet connection and try again.") } else { generic };
    (en(title), text, format!("{name} ({n})"))
}
