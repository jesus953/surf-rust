//! Lo que se ve detrás del cajón de Mis cosas. La página es otra ventana (WebView2) y el telón no se puede pintar
//! encima: al abrir el cajón se pide una foto de la página (`CapturePreview`, como el mininavegador), y cuando llega
//! la página se tapa (hueco de toda la ventana) y en su caja se pinta la foto con sus esquinas redondeadas; el telón
//! oscurece la foto como oscurecería la página. Con el escritorio a la vista no hace falta foto: se ve el escritorio.
//!
//! Temas de cristal: el cajón deja ver lo de detrás desenfocado y teñido (`backdrop-filter`), y lo de detrás ya lleva
//! el telón encima (como en CSS, donde el telón está pintado antes que el cajón). Sobre la barra lateral y el resto de
//! la botonera, el fondo de escritorio desenfocado (`Wall::blur30`, el del cristal de la barra) con telón y tinte;
//! sobre la página, su foto desenfocada con telón y tinte. El desenfoque de la foto se hace una vez por apertura y en
//! otro hilo; la mezcla del fondo de escritorio (sin desenfoque nuevo), una vez por tema y fondo.
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{pos2, Color32, CornerRadius, Rect, Stroke};

use crate::App;

/// Lo más que se espera a la foto antes de abrir el cajón sin ella (página tapada, como antes; la foto aparece en
/// cuanto llega). Lo normal son 40–60 ms; la primera foto tras arrancar puede tardar más de un segundo.
const WAIT: Duration = Duration::from_millis(300);
/// Con la foto ya pintada debajo de la página, cuánto se espera aún antes de tapar la página. La región de la página
/// cambia al momento pero lo que pinta egui llega a la pantalla unos fotogramas después: sin esta espera, durante esos
/// fotogramas se ve lo que había debajo de la página (el fondo) en vez de la foto.
const SETTLE: Duration = Duration::from_millis(60);
/// Ancho de la copia desenfocada (la foto entera no hace falta: el desenfoque se lleva el detalle).
const BLUR_W: u32 = 360;
/// Radio del desenfoque en puntos (el del cristal de la barra: `blur(30px)`).
const BLUR: f32 = 30.0;

/// Foto decodificada: la nítida y, en los temas de cristal, la desenfocada y teñida.
type Decoded = Option<(egui::ColorImage, Option<egui::ColorImage>)>;

#[derive(Default)]
pub struct PageShot {
    /// El PNG llega aquí desde el manejador de `CapturePreview` (hilo de la interfaz).
    png: Rc<RefCell<Option<Vec<u8>>>>,
    /// Desde cuándo se espera (foto pedida o decodificándose).
    asked: Option<Instant>,
    /// La foto llegó a tiempo: hasta cuándo se pinta solo debajo de la página (ver `SETTLE`).
    settle: Option<Instant>,
    rx: Option<Receiver<Decoded>>,
    pub sharp: Option<egui::TextureHandle>,
    pub glass: Option<egui::TextureHandle>,
    /// Fondo de escritorio de cristal con el telón (clave: tinte, telón y fondo), para lo que no es página.
    wall_glass: Option<(u64, egui::TextureHandle)>,
}

impl PageShot {
    /// ¿Se está esperando la foto (el cajón aún no se enseña)?
    pub fn waiting(&self) -> bool {
        self.asked.is_some_and(|t| t.elapsed() < WAIT) || self.settle.is_some_and(|t| t > Instant::now())
    }
    pub fn clear(&mut self) {
        let wall = self.wall_glass.take();
        *self = Self { wall_glass: wall, ..Self::default() };
    }
}

/// Esquinas de `i = a ∩ b`: la de `a` o la de `b` si la esquina es suya, recta si la forman un borde de cada una.
fn corners(i: Rect, a: Rect, ra: CornerRadius, b: Rect, rb: f32) -> CornerRadius {
    let rb = rb.round() as u8;
    let pick = |x_a: bool, y_a: bool, x_b: bool, y_b: bool, ca: u8| if x_a && y_a { ca } else if x_b && y_b { rb } else { 0 };
    let eq = |p: f32, q: f32| (p - q).abs() < 0.5;
    CornerRadius {
        nw: pick(eq(i.left(), a.left()), eq(i.top(), a.top()), eq(i.left(), b.left()), eq(i.top(), b.top()), ra.nw),
        ne: pick(eq(i.right(), a.right()), eq(i.top(), a.top()), eq(i.right(), b.right()), eq(i.top(), b.top()), ra.ne),
        sw: pick(eq(i.left(), a.left()), eq(i.bottom(), a.bottom()), eq(i.left(), b.left()), eq(i.bottom(), b.bottom()), ra.sw),
        se: pick(eq(i.right(), a.right()), eq(i.bottom(), a.bottom()), eq(i.right(), b.right()), eq(i.bottom(), b.bottom()), ra.se),
    }
}

/// Coordenadas de textura de `part` dentro de una foto que cubre `whole` entera.
fn uv_in(whole: Rect, part: Rect) -> Rect {
    let f = |p: egui::Pos2| pos2((p.x - whole.left()) / whole.width().max(1.0), (p.y - whole.top()) / whole.height().max(1.0));
    Rect::from_min_max(f(part.min), f(part.max))
}

/// Telón del cajón: `#0006`; en oscuro `#374151cc`.
pub fn veil(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgba_unmultiplied(55, 65, 81, 204)
    } else {
        Color32::from_rgba_unmultiplied(0, 0, 0, 102)
    }
}

/// `img` con el telón encima (mezcla normal, sin tocar la transparencia).
fn veiled(img: &image::RgbaImage, veil: Color32) -> image::RgbaImage {
    let [vr, vg, vb, va] = veil.to_srgba_unmultiplied();
    let a = va as f32 / 255.0;
    let mut out = img.clone();
    for px in out.pixels_mut() {
        let mix = |c: u8, v: u8| (c as f32 * (1.0 - a) + v as f32 * a).round() as u8;
        px.0 = [mix(px.0[0], vr), mix(px.0[1], vg), mix(px.0[2], vb), px.0[3]];
    }
    out
}

/// Decodifica la foto y, si hay tinte (tema de cristal), la reduce, la desenfoca, le pone el telón y la tiñe como el
/// cristal de la barra (`wallpaper::glass_panel`). `web_w` = ancho de la página en puntos (para el radio del desenfoque).
fn decode(png: &[u8], web_w: f32, glass: Option<(Color32, Color32)>) -> Decoded {
    let img = image::load_from_memory(png).ok()?.to_rgba8();
    let sharp = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
    let glass = glass.map(|(tint, veil)| {
        let w = BLUR_W.min(img.width()).max(1);
        let h = ((img.height() as f32 * w as f32 / img.width().max(1) as f32).round() as u32).max(1);
        let small = image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle);
        crate::wallpaper::glass_panel(&veiled(&blur_clamped(&small, BLUR * w as f32 / web_w.max(1.0)), veil), tint)
    });
    Some((sharp, glass))
}

/// Desenfoque gaussiano que alarga los bordes (como `backdrop-filter`, que no oscurece los lados): se amplía la imagen
/// repitiendo el borde, se desenfoca y se recorta.
fn blur_clamped(img: &image::RgbaImage, sigma: f32) -> image::RgbaImage {
    let pad = (sigma * 3.0).ceil() as u32;
    let (w, h) = img.dimensions();
    let big = image::RgbaImage::from_fn(w + 2 * pad, h + 2 * pad, |x, y| {
        let cx = x.saturating_sub(pad).min(w - 1);
        let cy = y.saturating_sub(pad).min(h - 1);
        *img.get_pixel(cx, cy)
    });
    let b = image::imageops::blur(&big, sigma);
    image::imageops::crop_imm(&b, pad, pad, w, h).to_image()
}

impl App {
    /// Al abrir el cajón: pide la foto de la página si la página está a la vista.
    pub(crate) fn stuff_shot_request(&mut self) {
        self.stuff.shot.clear();
        if self.desk.visible() || self.notes_full_note().is_some() || self.mini.is_open() {
            return;
        }
        let (Some(w), Some(c)) = (self.active_web(), self.mini.repaint.clone()) else { return };
        let slot = self.stuff.shot.png.clone();
        // Una página quieta no pinta y `CapturePreview` espera a su siguiente fotograma (más de un segundo con la
        // ventana fuera de la pantalla): una animación de dos fotogramas, invisible y sin tocar el DOM, lo provoca.
        let _ = w.view.evaluate_script("document.documentElement.animate([{opacity:1},{opacity:.999}],{duration:40})");
        if crate::mini::capture(w, slot, c).is_ok() {
            self.stuff.shot.asked = Some(Instant::now());
        }
    }

    /// Recoge la foto (y la manda a decodificar fuera del hilo de la interfaz) y sube las texturas cuando están.
    pub(crate) fn stuff_shot_poll(&mut self, ctx: &egui::Context, web: Rect) {
        let shot = &mut self.stuff.shot;
        if let Some(png) = shot.png.borrow_mut().take() {
            let (tx, rx) = channel();
            let tint = self.tk.glass.then_some((self.tk.g_bg, veil(self.tk.dark)));
            let c = ctx.clone();
            let web_w = web.width();
            std::thread::spawn(move || {
                let _ = tx.send(decode(&png, web_w, tint));
                c.request_repaint();
            });
            shot.rx = Some(rx);
        }
        if let Some(rx) = &shot.rx {
            match rx.try_recv() {
                Ok(d) => {
                    shot.rx = None;
                    if shot.asked.take().is_some_and(|t| t.elapsed() < WAIT) && d.is_some() {
                        shot.settle = Some(Instant::now() + SETTLE);
                    }
                    if let Some((sharp, glass)) = d {
                        shot.sharp = Some(ctx.load_texture("stuff-page", sharp, egui::TextureOptions::LINEAR));
                        shot.glass = glass.map(|g| ctx.load_texture("stuff-page-glass", g, egui::TextureOptions::LINEAR));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    shot.rx = None;
                    shot.asked = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if shot.waiting() {
            ctx.request_repaint_after(Duration::from_millis(8));
        } else {
            shot.asked = None;
            shot.settle = None;
        }
    }

    /// Pinta la foto debajo de la página (llamar justo antes de su `EmbeddedView`): mientras la página está a la vista
    /// no se ve, y cuando el cajón la tapa ya está en pantalla.
    pub(crate) fn stuff_under_page(&self, ui: &egui::Ui, web: Rect) {
        if self.stuff.shot.sharp.is_some() {
            self.stuff_paint_page(ui.painter(), web);
        }
    }

    /// Radio de las esquinas de la página (rectas a pantalla completa).
    fn stuff_page_radius(&self) -> f32 {
        if self.fullscreen_web {
            0.0
        } else {
            crate::theme::WEB_RADIUS
        }
    }

    /// La foto de la página en su caja, con las esquinas de la página.
    pub(crate) fn stuff_paint_page(&self, p: &egui::Painter, web: Rect) {
        if let Some(t) = &self.stuff.shot.sharp {
            p.add(egui::epaint::RectShape::filled(web, self.stuff_page_radius(), Color32::WHITE).with_texture(t.id(), crate::UV));
        }
    }

    /// Fondo de cristal del cajón `d` (esquinas `radius`): el escritorio desenfocado con el telón y el tinte y, encima
    /// de la página, su foto igual.
    pub(crate) fn stuff_paint_glass(&mut self, p: &egui::Painter, full: Rect, web: Rect, d: Rect, radius: CornerRadius) {
        let (tint, veil) = (self.tk.g_bg, veil(self.tk.dark));
        let wall = self.wall.as_ref().map(|w| (w.sharp.id(), &w.blur30));
        match wall {
            Some((id, blur30)) => {
                let key = {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    (tint.to_array(), veil.to_array(), id).hash(&mut h);
                    h.finish()
                };
                if self.stuff.shot.wall_glass.as_ref().map(|(k, _)| *k) != Some(key) {
                    // Solo mezcla (el desenfoque ya está hecho): una imagen de 320 px de ancho, una vez por tema y fondo.
                    let img = crate::wallpaper::glass_panel(&veiled(blur30, veil), tint);
                    self.stuff.shot.wall_glass = Some((key, p.ctx().load_texture("stuff-wall-glass", img, egui::TextureOptions::LINEAR)));
                }
                if let Some((_, tex)) = &self.stuff.shot.wall_glass {
                    let uv = Self::cover_uv(tex, full, d);
                    p.add(egui::epaint::RectShape::filled(d, radius, Color32::WHITE).with_texture(tex.id(), uv));
                }
            }
            None => {
                p.rect_filled(d, radius, self.tk.window_bg);
                p.rect_filled(d, radius, veil);
                p.rect_filled(d, radius, tint);
            }
        }
        if let Some(tex) = &self.stuff.shot.glass {
            let i = d.intersect(web);
            if i.is_positive() {
                let r = corners(i, d, radius, web, self.stuff_page_radius());
                p.add(egui::epaint::RectShape::filled(i, r, Color32::WHITE).with_texture(tex.id(), uv_in(web, i)));
            }
        }
        if let Some(edge) = self.tk.panel_edge {
            p.add(egui::epaint::RectShape::stroke(d, radius, Stroke::new(1.0, edge), egui::StrokeKind::Inside));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_of_the_overlap() {
        let d = Rect::from_min_max(pos2(20.0, 100.0), pos2(980.0, 900.0));
        let web = Rect::from_min_max(pos2(250.0, 50.0), pos2(1000.0, 928.0));
        let r = CornerRadius { nw: 16, ne: 7, sw: 16, se: 16 };
        let i = d.intersect(web);
        // Izquierda: borde de la página con arriba/abajo del cajón → rectas; derecha: esquinas del cajón.
        let c = corners(i, d, r, web, 10.5);
        assert_eq!((c.nw, c.ne, c.sw, c.se), (0, 7, 0, 16));
        // El cajón dentro de la página: sus propias esquinas.
        let inner = Rect::from_min_max(pos2(300.0, 100.0), pos2(900.0, 900.0));
        let c = corners(inner.intersect(web), inner, r, web, 10.5);
        assert_eq!((c.nw, c.ne, c.sw, c.se), (16, 7, 16, 16));
        // La página dentro del cajón: las de la página.
        let big = Rect::from_min_max(pos2(0.0, 0.0), pos2(2000.0, 2000.0));
        let c = corners(big.intersect(web), big, r, web, 10.5);
        assert_eq!((c.nw, c.ne, c.sw, c.se), (11, 11, 11, 11));
    }

    #[test]
    fn uv_maps_the_part() {
        let web = Rect::from_min_max(pos2(100.0, 0.0), pos2(300.0, 100.0));
        let uv = uv_in(web, Rect::from_min_max(pos2(200.0, 50.0), pos2(300.0, 100.0)));
        assert_eq!(uv, Rect::from_min_max(pos2(0.5, 0.5), pos2(1.0, 1.0)));
    }
}
