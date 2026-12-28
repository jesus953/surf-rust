//! Capturas de pantalla en el chat (Surf: elemento de contexto «Screenshot», herramienta de captura de un área y
//! `always_include_screenshot_in_chat`).
//!
//! · Captura de la página activa con `Page.captureScreenshot` del protocolo de DevTools de WebView2 (lo que se ve de la
//!   página, en píxeles reales; equivale a `CapturePreview` pero devuelve el PNG por texto y no necesita un `IStream`).
//! · Herramienta de área (Surf: `ScreenPicker`; menú ☰ «Hacer captura», «Captura de pantalla» en el «+» del contexto,
//!   «Usar Visión» de «Preguntar» y, como en Surf, **con la barra de comandos de Ctrl+T**): congela la página con esa
//!   captura encima (un hueco del kit sobre la vista web) y pone el telón de Surf (todo desenfocado 1,25 px y
//!   oscurecido un 7,5 %) con la píldora «Haz clic y arrastra para usar Visión» (encima de la barra, o abajo del todo
//!   sin ella). Se arrastra un área (borde punteado) y se elige «Usar en el chat» (o Intro) o «Copiar»; sin la barra,
//!   «Página entera» toma todo. Un clic suelto o Esc cierran (con la barra, las dos); la de la barra vive lo que viva
//!   la barra.
//! · La captura entra en la fila de contexto como píldora con su miniatura; se manda como imagen solo a modelos con
//!   visión (aviso si el elegido no la tiene), reducida a 1568 px en el lado largo y en JPEG.
//! · Con «Incluir siempre una captura en el chat», cada pregunta lleva una captura de la página activa (Surf la
//!   añadía cuando su clasificador de modo decía «texto»; aquí no hay clasificador, así que va siempre).
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Instant;

use base64::Engine;
use eframe::egui;
use egui::{pos2, vec2, Color32, Pos2, Rect, Sense, Stroke};
use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
use windows::core::HSTRING;
use wry::WebViewExtWindows;

use super::context::{self, Item};
use crate::i18n::{t as t_, tr};
use crate::kit::rrect;
use crate::App;

/// Lado largo máximo de la imagen que se manda (lo que recomiendan los proveedores; más no mejora la lectura).
pub const MAX_SIDE: u32 = 1568;
/// Píxeles máximos (≈ 1,15 MP).
pub const MAX_PIXELS: u64 = 1_150_000;
const JPEG_QUALITY: u8 = 85;

/// Captura lista para mandar.
pub(crate) struct Shot {
    pub id: u64,
    pub jpeg: Vec<u8>,
    pub w: u32,
    pub h: u32,
    pub thumb: Option<egui::TextureHandle>,
}

impl Shot {
    pub fn image_data(&self) -> surf_ai::ImageData {
        surf_ai::ImageData::from_bytes("image/jpeg", &self.jpeg)
    }
}

/// Herramienta de área en marcha (Surf: `ScreenPicker`). Como Surf, fotografía la ventana entera: lo que pinta egui
/// (`ViewportCommand::Screenshot`) con las fotos de las vistas web a la vista (`CapturePreview`) pegadas en sus cajas,
/// así funciona igual sobre el escritorio, sobre una página o con el bloc de notas abierto.
pub(crate) struct Picker {
    /// Foto rápida de la ventana entera (`win::print_client`), ya con su textura nítida y la desenfocada, y lo que
    /// tardaron la foto y la foto con el desenfoque (ms). `None` dentro = ha fallado y se sigue por el camino lento.
    fast: Option<Receiver<Option<(image::RgbaImage, egui::ColorImage, egui::ColorImage, (u128, u128))>>>,
    /// Foto de lo que pinta egui (llega en uno o dos fotogramas).
    ui_rx: Option<Receiver<Arc<egui::ColorImage>>>,
    ui_img: Option<Arc<egui::ColorImage>>,
    /// Composición y desenfoque de la foto, en otro hilo (en el de la interfaz la congelaban casi medio segundo):
    /// (foto compuesta, textura nítida, textura desenfocada, vistas web pegadas, vistas sin foto).
    work: Option<Receiver<(image::RgbaImage, egui::ColorImage, egui::ColorImage, usize, usize)>>,
    /// Fotos de las vistas web a la vista: (caja, PNG cuando llega).
    parts: Vec<(Rect, Rc<RefCell<Option<Vec<u8>>>>)>,
    /// La ventana entera ya compuesta.
    pub(super) img: Option<image::RgbaImage>,
    tex: Option<egui::TextureHandle>,
    /// La misma foto con el `backdrop-filter: blur(1.25px)` del telón.
    blur: Option<egui::TextureHandle>,
    drag: Option<Pos2>,
    pub(super) sel: Option<Rect>,
    started: Instant,
    /// Mover o redimensionar el área (botonera completa): (dirección; `None` = mover, punto donde se pulsó, área de
    /// partida).
    pub(super) grab: Option<(Option<super::vision::Dir>, Pos2, Rect)>,
    /// Caja de la ventana que cubre la foto, y la de la página si había una («Página entera»).
    pub(super) area: Rect,
    page: Option<Rect>,
    /// Abierta con la barra de comandos (Ctrl+T; `fromTty` en Surf): vive lo que viva la barra, la píldora va encima
    /// de ella y sin área no hay botonera.
    pub bar: bool,
    /// Caja de la barra de comandos en este fotograma (la botonera no se pone debajo de ella).
    pub bar_rect: Option<Rect>,
    /// Pestaña activa y escritorio a la vista al hacer la foto (si cambian, la foto ya no vale).
    pub(super) tab: Option<crate::web::TabId>,
    desk: bool,
    /// Fotogramas pintados con la foto. El hueco en las vistas web se abre en el tercero: así la foto ya está pintada
    /// (y presentada) debajo cuando se apartan y no asoma el fondo un fotograma.
    frames: u32,
    /// Botonera completa (Surf): campo «Pregúntame lo que quieras», si ya se le dio el teclado, y caja del último
    /// fotograma.
    pub(super) input: String,
    pub(super) input_focused: bool,
    pub(super) toolbox: Option<Rect>,
}

impl Picker {
    /// La foto ya está y la herramienta tapa la ventana.
    pub fn ready(&self) -> bool {
        self.tex.is_some()
    }

    /// Área elegida (para el control de pruebas).
    pub fn selection(&self) -> Option<Rect> {
        self.sel
    }
}

/// Desenfoque del telón (gaussiano de `sigma` píxeles) a resolución completa en unos milisegundos: `fast_blur` tardaba
/// ~0,3 s en una ventana grande y era lo que retrasaba Visión, y reducir la foto y ampliarla se veía pixelado. Pasadas
/// de núcleos binomiales separables (5 tomas = varianza 1, 3 tomas = varianza ½) hasta sumar `sigma²`, repartidas por
/// filas entre los núcleos del procesador.
pub fn soften(img: &image::RgbaImage, sigma: f32) -> image::RgbaImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w == 0 || h == 0 {
        return img.clone();
    }
    let var = sigma * sigma;
    let mut kernels: Vec<&[u32]> = vec![&[1, 4, 6, 4, 1]; var.floor() as usize];
    if var - var.floor() >= 0.25 {
        kernels.push(&[1, 2, 1]);
    }
    let mut a = img.as_raw().clone();
    let mut b = vec![0u8; a.len()];
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(16);
    let rows_per = h.div_ceil(threads);
    for k in kernels {
        for horizontal in [true, false] {
            let src = &a;
            std::thread::scope(|sc| {
                for (n, chunk) in b.chunks_mut(rows_per * w * 4).enumerate() {
                    sc.spawn(move || blur_rows(src, chunk, n * rows_per, w, h, k, horizontal));
                }
            });
            std::mem::swap(&mut a, &mut b);
        }
    }
    image::RgbaImage::from_raw(w as u32, h as u32, a).unwrap_or_default()
}

/// Una pasada del núcleo `k` (de suma potencia de 2) sobre las filas `y0..` que caben en `out`, con el borde repetido.
fn blur_rows(src: &[u8], out: &mut [u8], y0: usize, w: usize, h: usize, k: &[u32], horizontal: bool) {
    let r = k.len() / 2;
    let shift = k.iter().sum::<u32>().trailing_zeros();
    let half = 1u32 << (shift - 1);
    for (dy, row) in out.chunks_exact_mut(w * 4).enumerate() {
        let y = y0 + dy;
        for x in 0..w {
            let mut acc = [half; 3];
            for (i, &kv) in k.iter().enumerate() {
                let o = i as isize - r as isize;
                let (sx, sy) = if horizontal { ((x as isize + o).clamp(0, w as isize - 1) as usize, y) } else { (x, (y as isize + o).clamp(0, h as isize - 1) as usize) };
                let p = (sy * w + sx) * 4;
                acc[0] += kv * src[p] as u32;
                acc[1] += kv * src[p + 1] as u32;
                acc[2] += kv * src[p + 2] as u32;
            }
            let q = x * 4;
            row[q] = (acc[0] >> shift) as u8;
            row[q + 1] = (acc[1] >> shift) as u8;
            row[q + 2] = (acc[2] >> shift) as u8;
            row[q + 3] = 255;
        }
    }
}

/// Une la foto de la interfaz y las de las vistas web (cajas en puntos; `scale` = píxeles de la foto por punto).
pub fn compose(base: &image::RgbaImage, parts: &[(Rect, image::RgbaImage)], scale: f32) -> image::RgbaImage {
    let mut out = base.clone();
    for (r, img) in parts {
        let (w, h) = ((r.width() * scale).round().max(1.0) as u32, (r.height() * scale).round().max(1.0) as u32);
        let part = if (img.width(), img.height()) == (w, h) { img.clone() } else { image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle) };
        image::imageops::replace(&mut out, &part, (r.left() * scale).round() as i64, (r.top() * scale).round() as i64);
    }
    out
}

/// `blur(1.25px)` del telón de Surf, en puntos.
const BACKDROP_BLUR: f32 = 1.25;
/// Fotogramas con la foto ya pintada antes de apartar la página (y después de volver a mostrarla, al cerrar).
const HOLE_AFTER: u32 = 3;
/// `rgba(0,0,0,.075)` del telón.
const BACKDROP_DIM: u8 = 19;
/// `bottom: 11.5rem` (rem = 14 px) con la barra de comandos; `.edge` = `bottom: 1rem` sin ella.
const PILL_BOTTOM_BAR: f32 = 161.0;
const PILL_BOTTOM_EDGE: f32 = 14.0;
/// Icono `face.animated` (31×27) y `.icon { margin-top: 1px }`.
const PILL_ICON: egui::Vec2 = vec2(31.0, 27.0);

/// Puntos de un borde `3px dotted` alrededor de `rect` (Surf: `#screen-picker-frame`, radio .75rem): centros de los
/// puntos, uno cada 6 px sobre la línea media del borde, repartidos para que cierren sin hueco.
pub fn dotted_ring(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let (w, h) = (rect.width() - 2.0 * r, rect.height() - 2.0 * r);
    let arc = std::f32::consts::FRAC_PI_2 * r;
    let total = 2.0 * (w + h) + 4.0 * arc;
    if total <= 0.0 {
        return vec![rect.center()];
    }
    let n = (total / 6.0).round().max(4.0) as usize;
    let step = total / n as f32;
    // Tramos en el sentido de las agujas del reloj desde la esquina de arriba a la izquierda (tras su arco).
    let at = |mut d: f32| -> Pos2 {
        let corner = |c: Pos2, a0: f32, d: f32| {
            let a = a0 + if r > 0.0 { d / r } else { 0.0 };
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        };
        let half_pi = std::f32::consts::FRAC_PI_2;
        let pi = std::f32::consts::PI;
        if d < w {
            return pos2(rect.left() + r + d, rect.top());
        }
        d -= w;
        if d < arc {
            return corner(pos2(rect.right() - r, rect.top() + r), -half_pi, d);
        }
        d -= arc;
        if d < h {
            return pos2(rect.right(), rect.top() + r + d);
        }
        d -= h;
        if d < arc {
            return corner(pos2(rect.right() - r, rect.bottom() - r), 0.0, d);
        }
        d -= arc;
        if d < w {
            return pos2(rect.right() - r - d, rect.bottom());
        }
        d -= w;
        if d < arc {
            return corner(pos2(rect.left() + r, rect.bottom() - r), half_pi, d);
        }
        d -= arc;
        if d < h {
            return pos2(rect.left(), rect.bottom() - r - d);
        }
        d -= h;
        corner(pos2(rect.left() + r, rect.top() + r), pi, d.min(arc))
    };
    (0..n).map(|i| at(i as f32 * step)).collect()
}

/// Caja de la píldora de instrucciones (centrada en la ventana, con su `bottom`) para un texto de `text_w` puntos.
pub fn pill_rect(full: Rect, bar: bool, text_w: f32) -> Rect {
    // padding .5rem 1.25rem .5rem 1rem, gap .5rem, borde .5 px.
    let w = 0.5 + 14.0 + PILL_ICON.x + 7.0 + text_w + 17.5 + 0.5;
    let h = 0.5 + 7.0 + PILL_ICON.y + 1.0 + 7.0 + 0.5;
    let bottom = full.bottom() - if bar { PILL_BOTTOM_BAR } else { PILL_BOTTOM_EDGE };
    Rect::from_min_size(pos2((full.center().x - w / 2.0).round(), bottom - h), vec2(w, h))
}

/// `{"data":"<base64>"}` de `Page.captureScreenshot` → bytes de la imagen.
pub fn decode_cdp(json: &str) -> Result<Vec<u8>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let b64 = v.get("data").and_then(|d| d.as_str()).ok_or("sin datos")?;
    base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string())
}

/// Recorte opcional (en píxeles de la imagen), reducción a `MAX_SIDE`/`MAX_PIXELS` y JPEG. Devuelve (jpeg, ancho, alto).
pub fn prepare(img: &image::RgbaImage, crop: Option<(u32, u32, u32, u32)>) -> Result<(Vec<u8>, u32, u32), String> {
    let mut work = match crop {
        Some((x, y, w, h)) => {
            let x = x.min(img.width().saturating_sub(1));
            let y = y.min(img.height().saturating_sub(1));
            let w = w.clamp(1, img.width() - x);
            let h = h.clamp(1, img.height() - y);
            image::imageops::crop_imm(img, x, y, w, h).to_image()
        }
        None => img.clone(),
    };
    let (w, h) = (work.width(), work.height());
    let mut scale = (MAX_SIDE as f64 / w.max(h) as f64).min(1.0);
    let px = (w as f64 * scale) * (h as f64 * scale);
    if px > MAX_PIXELS as f64 {
        scale *= (MAX_PIXELS as f64 / px).sqrt();
    }
    if scale < 1.0 {
        let nw = ((w as f64 * scale).round() as u32).max(1);
        let nh = ((h as f64 * scale).round() as u32).max(1);
        work = image::imageops::resize(&work, nw, nh, image::imageops::FilterType::Triangle);
    }
    let rgb = image::DynamicImage::ImageRgba8(work).to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY).encode_image(&rgb).map_err(|e| e.to_string())?;
    Ok((out, rgb.width(), rgb.height()))
}

/// Miniatura cuadrada (recorte centrado) para la píldora del contexto.
pub fn thumb(jpeg: &[u8], side: u32) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(jpeg).ok()?.to_rgba8();
    let s = img.width().min(img.height());
    let sq = image::imageops::crop_imm(&img, (img.width() - s) / 2, (img.height() - s) / 2, s, s).to_image();
    let t = image::imageops::resize(&sq, side, side, image::imageops::FilterType::Triangle);
    Some(egui::ColorImage::from_rgba_unmultiplied([side as usize, side as usize], t.as_raw()))
}

/// Pide la captura de lo visible de una pestaña. La respuesta llega por el canal (en el hilo de la interfaz).
pub(crate) fn capture(w: &crate::web::WebTab, repaint: Option<egui::Context>) -> Receiver<Result<Vec<u8>, String>> {
    let (tx, rx) = channel();
    let tx2 = tx.clone();
    let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |res, json: String| {
        let out = match res {
            Ok(()) => decode_cdp(&json),
            Err(e) => Err(e.to_string()),
        };
        let _ = tx.send(out);
        if let Some(c) = &repaint {
            c.request_repaint();
        }
        Ok(())
    }));
    let params = r#"{"format":"png","captureBeyondViewport":false,"fromSurface":true}"#;
    if let Err(e) = unsafe { w.core().CallDevToolsProtocolMethod(&HSTRING::from("Page.captureScreenshot"), &HSTRING::from(params), &handler) } {
        let _ = tx2.send(Err(e.to_string()));
    }
    rx
}

impl App {
    /// Añade una captura (ya preparada) a la fila de contexto y abre el chat.
    pub(crate) fn chat_shot_add(&mut self, ctx: &egui::Context, jpeg: Vec<u8>, w: u32, h: u32) {
        self.chat.shot_seq += 1;
        let id = self.chat.shot_seq;
        let thumb = thumb(&jpeg, 48).map(|c| ctx.load_texture(format!("surf-chat-shot-{id}"), c, egui::TextureOptions::LINEAR));
        self.chat.shots.push(Shot { id, jpeg, w, h, thumb });
        context::add(&mut self.chat.items, Item::Screenshot { id });
        self.chat.row_open = true;
        if !self.notes.open {
            self.notes_open(false);
        }
        self.mark(&format!("chat: captura añadida al contexto ({w}×{h})"));
    }

    /// Pide la foto de la ventana (la interfaz y las vistas web a la vista) y pone la herramienta: la píldora y el
    /// telón salen en cuanto llega la de la interfaz; la foto tapa las vistas web cuando llegan las suyas.
    fn chat_shot_begin(&mut self, bar: bool) -> Result<(), &'static str> {
        let Some(ctx) = self.chat.repaint.clone() else { return Err("la interfaz aún no ha pintado") };
        let full = self.chat.full_rect;
        if !full.is_positive() {
            return Err("la ventana aún no ha pintado");
        }
        // Lo rápido: una sola foto de la ventana tal como se ve (`PrintWindow`), recortada y desenfocada en otro hilo.
        // Si falla, la de antes: la de egui y la de cada vista web, compuestas.
        let fast = self.main_hwnd.map(|h| {
            let (tx, rx) = channel();
            let (hwnd, ppp, c2) = (h.0 as isize, ctx.pixels_per_point(), ctx.clone());
            std::thread::spawn(move || {
                let t0 = Instant::now();
                let got = crate::win::print_client(hwnd).map(|raw| {
                    let (x, y) = (((full.left() * ppp).round().max(0.0) as u32).min(raw.width() - 1), ((full.top() * ppp).round().max(0.0) as u32).min(raw.height() - 1));
                    let w = ((full.width() * ppp).round() as u32).clamp(1, raw.width() - x);
                    let h = ((full.height() * ppp).round() as u32).clamp(1, raw.height() - y);
                    let img = if (x, y, w, h) == (0, 0, raw.width(), raw.height()) { raw } else { image::imageops::crop_imm(&raw, x, y, w, h).to_image() };
                    let grab_ms = t0.elapsed().as_millis();
                    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                    let b = soften(&img, BACKDROP_BLUR * ppp);
                    let bi = egui::ColorImage::from_rgba_unmultiplied([b.width() as usize, b.height() as usize], b.as_raw());
                    (img, ci, bi, (grab_ms, t0.elapsed().as_millis()))
                });
                let _ = tx.send(got);
                c2.request_repaint();
            });
            rx
        });
        let (parts, page) = self.chat_shot_views(&ctx, fast.is_none());
        let rx = fast.is_none().then(|| Self::chat_shot_request_ui(&ctx));
        ctx.request_repaint();
        let tab = self.tabs.get(self.active).map(|t| t.id);
        let desk = self.desk.visible();
        self.chat.picker = Some(Picker {
            fast,
            ui_rx: rx,
            ui_img: None,
            work: None,
            parts,
            img: None,
            tex: None,
            blur: None,
            drag: None,
            sel: None,
            started: Instant::now(),
            grab: None,
            area: full,
            page,
            bar,
            bar_rect: None,
            tab,
            desk,
            frames: 0,
            input: String::new(),
            input_focused: false,
            toolbox: None,
        });
        Ok(())
    }

    /// Cajas de las vistas web a la vista (página activa y bloc de notas) y la de la página («Página entera»). Con
    /// `capture`, además pide la foto de cada una (camino lento); sin él, las cajas sirven para el rastro al cerrar.
    fn chat_shot_views(&mut self, ctx: &egui::Context, capture: bool) -> (Vec<(Rect, Rc<RefCell<Option<Vec<u8>>>>)>, Option<Rect>) {
        // Una vista quieta no pinta y `CapturePreview` espera a su siguiente fotograma (más de un segundo): una
        // animación de dos fotogramas, invisible y sin tocar el DOM, lo provoca (ver `stuff/backdrop.rs`).
        const NUDGE: &str = "document.documentElement.animate([{opacity:1},{opacity:.999}],{duration:40})";
        let ppp = ctx.pixels_per_point();
        let mut parts = Vec::new();
        let mut page = None;
        let web = self.chat.web_rect;
        if !self.desk.visible() && self.notes_full_note().is_none() && web.is_positive() {
            if let Some(w) = self.active_web() {
                let slot = Rc::new(RefCell::new(None));
                let ok = !capture || {
                    let _ = w.view.evaluate_script(NUDGE);
                    crate::mini::capture(w, slot.clone(), ctx.clone()).is_ok()
                };
                if ok {
                    parts.push((web, slot));
                    page = Some(web);
                }
            }
        }
        // El bloc de notas (panel y nota en pestaña) también es una vista web.
        let full_note = self.notes_full_note().is_some();
        for (h, shown) in [(self.notes.side.as_ref(), self.notes.open), (self.notes.full.as_ref(), full_note)] {
            let Some(h) = h.filter(|h| shown && h.visible) else { continue };
            let Some((r, _, _)) = &h.placed else { continue };
            let rect = Rect::from_min_size(pos2(r[0] as f32 / ppp, r[1] as f32 / ppp), vec2(r[2] as f32 / ppp, r[3] as f32 / ppp));
            let slot = Rc::new(RefCell::new(None));
            let ok = !capture || {
                let _ = h.view.evaluate_script(NUDGE);
                crate::mini::capture_core(&h.view.webview(), slot.clone(), ctx.clone()).is_ok()
            };
            if ok {
                parts.push((rect, slot));
                if full_note && page.is_none() && rect.intersects(web) {
                    page = Some(rect);
                }
            }
        }
        (parts, page)
    }

    /// Pide la foto de lo que pinta egui (camino lento).
    fn chat_shot_request_ui(ctx: &egui::Context) -> Receiver<Arc<egui::ColorImage>> {
        let (tx, rx) = channel();
        let c2 = ctx.clone();
        ctx.request_screenshot(move |img| {
            let _ = tx.send(img);
            c2.request_repaint();
        });
        rx
    }

    /// Herramienta de área (menú ☰ «Hacer captura», «+» del contexto, «Usar Visión» de «Preguntar»).
    pub(crate) fn chat_shot_start(&mut self) {
        if let Some(pk) = self.chat.picker.as_mut() {
            // Ya estaba a la vista con la barra: Surf cierra la barra y la herramienta sigue sola.
            if pk.bar {
                pk.bar = false;
                pk.bar_rect = None;
                self.close_bar();
                self.notes_focus_main();
            }
            return;
        }
        // Surf cierra la barra de comandos al empezar Visión desde fuera de ella; también los menús.
        self.close_bar();
        self.kit.dropdown = None;
        self.kit.menu = None;
        self.notes_focus_main();
        match self.chat_shot_begin(false) {
            Ok(()) => self.mark("chat: herramienta de captura"),
            Err(why) => {
                self.mark(&format!("chat: Visión no se puede poner: {why}"));
                self.kit.toasts.error(tr("No se ha podido hacer la captura"));
            }
        }
    }

    /// Al abrir la barra de comandos: con Ctrl+T (`new_tab`) Visión se pone sobre la ventana, como en Surf (el
    /// `ScreenPicker` va con el «Teletype» salvo en modo edición, Ctrl+L). Si ya estaba abierta, pasa a ir con la barra.
    pub(crate) fn chat_shot_bar_open(&mut self, new_tab: bool) {
        if let Some(pk) = self.chat.picker.as_mut() {
            pk.bar = true;
            return;
        }
        if !new_tab {
            return;
        }
        let why = if self.stuff.open {
            Err("Mis cosas está abierto")
        } else {
            self.chat_shot_begin(true)
        };
        match why {
            Ok(()) => self.mark("chat: Visión con la barra de comandos"),
            Err(why) => self.mark(&format!("chat: Ctrl+T sin Visión: {why}")),
        }
    }

    /// Cierra una herramienta: su foto se queda debajo de las vistas web unos fotogramas más (sin destello) y, si iba
    /// con la barra, se cierra también la barra (Surf: `close` → `showNewTabOverlay = 0`).
    pub(super) fn chat_shot_finish(&mut self, pk: &Picker, ctx: &egui::Context) {
        self.chat_shot_ghost(pk, ctx);
        if pk.bar {
            self.close_bar();
        }
    }

    /// Al cerrar una herramienta que ya tapaba las vistas web: su foto se queda debajo de ellas unos fotogramas más.
    fn chat_shot_ghost(&mut self, pk: &Picker, ctx: &egui::Context) {
        if let (Some(tex), true) = (pk.tex.clone(), pk.frames >= HOLE_AFTER) {
            let rects = pk.parts.iter().map(|(r, _)| *r).collect();
            self.chat.picker_ghost = Some((tex, HOLE_AFTER as u8, pk.area, rects));
            ctx.request_repaint();
        }
    }

    /// Visión está tapando la ventana con la barra de comandos abierta (la barra no se cierra al hacer clic fuera).
    pub(crate) fn chat_shot_bar_ready(&self) -> bool {
        self.chat.picker.as_ref().is_some_and(|p| p.bar && p.ready())
    }

    /// Captura de la página entera para la pregunta (`always_include_screenshot_in_chat`).
    pub(crate) fn chat_shot_auto(&mut self) -> Option<Receiver<Result<Vec<u8>, String>>> {
        let w = self.tabs.get(self.active).filter(|_| !self.desk.visible()).and_then(|t| t.web.as_ref())?;
        let url = &self.tabs[self.active].url;
        if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file:")) {
            return None;
        }
        Some(capture(w, self.chat.repaint.clone()))
    }

    /// Icono de Visión de la píldora (`face.animated` de Surf): animado con el ajuste «Icono de Visión animado»; si no,
    /// quieto en su primer fotograma.
    fn chat_shot_pill_icon(ctx: &egui::Context, since: Instant, anim: bool) -> Option<egui::TextureHandle> {
        let phase = if anim {
            super::vision::icon_schedule(ctx, since);
            since.elapsed().as_secs_f32() / super::vision::ICON_CYCLE
        } else {
            0.0
        };
        super::vision::icon_texture(ctx, phase)
    }

    /// Píldora «Haz clic y arrastra para usar Visión» (Surf: `.instructions`): fondo `--background-dark`, texto
    /// `--text` 13,3 px peso 450, borde .5 px; entra con opacidad 0→1 y 3 px de subida en 145 ms tras 123 ms.
    /// Devuelve la caja pintada (si ya se ve).
    fn chat_shot_pill(ctx: &egui::Context, p: &egui::Painter, full: Rect, bar: bool, since: Instant, anim: bool) -> Option<Rect> {
        let t = since.elapsed().as_secs_f32();
        let k = crate::kit::bezier(0.0, 0.0, 0.58, 1.0, (t - 0.123) / 0.145);
        if k < 1.0 {
            ctx.request_repaint();
        }
        if k <= 0.0 {
            return None;
        }
        let g = crate::kit::text(ctx, t_("vision.instructions"), crate::theme::ui(13.3, 450), crate::cmdbar::TEXT, 0.0, None);
        let pill = pill_rect(full, bar, g.size().x).translate(vec2(0.0, 3.0 * (1.0 - k)));
        let mut p = p.clone();
        p.set_opacity(k);
        let r = pill.height() / 2.0;
        crate::shapes::vgradient_rounded(&p, pill, r, &[(0.0, crate::cmdbar::BG_TOP), (0.28, Color32::from_rgb(0xec, 0xf3, 0xff)), (1.0, crate::cmdbar::BG_BOTTOM)]);
        p.rect_stroke(pill, r, Stroke::new(0.5, crate::cmdbar::LINE), egui::StrokeKind::Inside);
        let icon = Rect::from_min_size(pos2(pill.left() + 0.5 + 14.0, pill.top() + 0.5 + 7.0 + 1.0), PILL_ICON);
        if let Some(tex) = Self::chat_shot_pill_icon(ctx, since, anim) {
            // Lienzo de 31×27 con `transform: scale(1.25)`, centrado en la caja del icono.
            let ir = Rect::from_center_size(icon.center(), super::vision::ICON_CANVAS);
            p.image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        p.galley(pos2(icon.right() + 7.0, pill.center().y - g.size().y / 2.0), g, crate::cmdbar::TEXT);
        Some(pill)
    }

    /// Recoge las fotos. Devuelve `false` si la herramienta se ha caído (sin foto de la interfaz).
    fn chat_shot_collect(&mut self, ctx: &egui::Context, pk: &mut Picker) -> bool {
        if let Some(rx) = &pk.fast {
            match rx.try_recv() {
                Ok(Some((img, ci, bi, grab_ms))) => {
                    pk.fast = None;
                    pk.tex = Some(ctx.load_texture("surf-chat-shot-picker", ci, egui::TextureOptions::LINEAR));
                    pk.blur = Some(ctx.load_texture("surf-chat-shot-picker-blur", bi, egui::TextureOptions::LINEAR));
                    pk.img = Some(img);
                    let ms = pk.started.elapsed().as_millis();
                    self.mark(&format!("chat: foto de Visión lista en {ms} ms (ventana entera: foto {} ms, con desenfoque {} ms)", grab_ms.0, grab_ms.1));
                    return true;
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(4));
                    return true;
                }
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    // Sin foto de la ventana (p. ej. fuera de pantalla): las de egui y las vistas web, como antes.
                    self.mark("chat: foto rápida de Visión fallida; se compone la de egui y las vistas web");
                    pk.fast = None;
                    let (parts, _) = self.chat_shot_views(ctx, true);
                    pk.parts = parts;
                    pk.ui_rx = Some(Self::chat_shot_request_ui(ctx));
                    ctx.request_repaint();
                    return true;
                }
            }
        }
        if let Some(rx) = &pk.ui_rx {
            match rx.try_recv() {
                Ok(img) => {
                    pk.ui_rx = None;
                    pk.ui_img = Some(img);
                }
                Err(TryRecvError::Empty) => {
                    if pk.started.elapsed().as_secs() >= 3 {
                        self.mark("chat: captura fallida: la interfaz no ha devuelto su foto");
                        return false;
                    }
                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                    return true;
                }
                Err(TryRecvError::Disconnected) => {
                    self.mark("chat: captura fallida: sin foto de la interfaz");
                    return false;
                }
            }
        }
        if pk.img.is_some() {
            return true;
        }
        if let Some(rx) = &pk.work {
            match rx.try_recv() {
                Ok((img, ci, bi, got, missing)) => {
                    pk.work = None;
                    pk.tex = Some(ctx.load_texture("surf-chat-shot-picker", ci, egui::TextureOptions::LINEAR));
                    pk.blur = Some(ctx.load_texture("surf-chat-shot-picker-blur", bi, egui::TextureOptions::LINEAR));
                    pk.img = Some(img);
                    let ms = pk.started.elapsed().as_millis();
                    self.mark(&format!("chat: foto de Visión lista en {ms} ms ({got} vistas web, {missing} sin foto)"));
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(16)),
                Err(TryRecvError::Disconnected) => {
                    self.mark("chat: captura fallida: no se pudo componer la foto");
                    return false;
                }
            }
            return true;
        }
        let Some(base) = pk.ui_img.clone() else { return true };
        let waiting = pk.parts.iter().any(|(_, s)| s.borrow().is_none());
        // Una vista que no contesta en 2,5 s queda como la pinta egui (su caja vacía).
        if waiting && pk.started.elapsed().as_millis() < 2500 {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            return true;
        }
        let area = pk.area;
        let parts: Vec<(Rect, Option<Vec<u8>>)> = pk.parts.iter().map(|(r, slot)| (r.translate(-area.min.to_vec2()), slot.borrow().clone())).collect();
        let (tx, rx) = channel();
        let c2 = ctx.clone();
        std::thread::spawn(move || {
            let mut raw = image::RgbaImage::from_raw(base.width() as u32, base.height() as u32, base.as_raw().to_vec()).unwrap_or_default();
            for px in raw.pixels_mut() {
                px.0[3] = 255;
            }
            let scale = raw.width() as f32 / area.width().max(1.0);
            let mut got = Vec::new();
            let mut missing = 0;
            for (r, bytes) in parts {
                match bytes.and_then(|b| image::load_from_memory(&b).ok()) {
                    Some(i) => got.push((r, i.to_rgba8())),
                    None => missing += 1,
                }
            }
            let img = compose(&raw, &got, scale);
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            // Desenfoque del telón en píxeles de la foto.
            let b = soften(&img, BACKDROP_BLUR * scale);
            let bi = egui::ColorImage::from_rgba_unmultiplied([b.width() as usize, b.height() as usize], b.as_raw());
            let _ = tx.send((img, ci, bi, got.len(), missing));
            c2.request_repaint();
        });
        pk.work = Some(rx);
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
        true
    }

    /// Dibuja la herramienta de área sobre la ventana: la foto de la ventana (con hueco en las vistas web) y, como el
    /// telón de Surf, todo desenfocado y oscurecido salvo el área elegida.
    pub(crate) fn chat_shot_show(&mut self, ctx: &egui::Context, full: Rect, web: Rect) {
        self.chat.full_rect = full;
        self.chat.web_rect = web;
        // Capturas que ya no están en el contexto: fuera.
        let items = &self.chat.items;
        self.chat.shots.retain(|s| items.iter().any(|i| *i == Item::Screenshot { id: s.id }));
        // Recién cerrada: su foto sigue debajo de las vistas web hasta que vuelven a verse.
        if let Some((tex, n, area, rects)) = self.chat.picker_ghost.take() {
            egui::Area::new(egui::Id::unique("surf-chat-shot-ghost")).order(egui::Order::Middle).fixed_pos(area.min).constrain(false).fade_in(false).interactable(false).show(ctx, |ui| {
                for r in &rects {
                    let uv = Rect::from_min_max(pos2((r.left() - area.left()) / area.width(), (r.top() - area.top()) / area.height()), pos2((r.right() - area.left()) / area.width(), (r.bottom() - area.top()) / area.height()));
                    ui.painter().image(tex.id(), *r, uv, Color32::WHITE);
                }
            });
            if n > 1 {
                self.chat.picker_ghost = Some((tex, n - 1, area, rects));
            }
            ctx.request_repaint();
        }
        let Some(mut pk) = self.chat.picker.take() else { return };
        // La de la barra vive lo que viva la barra (Surf: `ScreenPicker` montado mientras el «Teletype» está abierto).
        if pk.bar && self.bar.is_none() {
            self.mark("chat: Visión cerrada con la barra de comandos");
            self.chat_shot_ghost(&pk, ctx);
            return;
        }
        // Otra pestaña (o el escritorio) delante: la foto ya no es de lo que se ve. Con la barra, se rehace.
        if self.desk.visible() != pk.desk || self.tabs.get(self.active).map(|t| t.id) != pk.tab {
            if pk.bar {
                self.chat_shot_bar_open(true);
            }
            return;
        }
        if !self.chat_shot_collect(ctx, &mut pk) {
            if !pk.bar {
                self.kit.toasts.error(tr("No se ha podido hacer la captura"));
            }
            return;
        }
        // Hasta que llega la foto de la interfaz no se pinta nada (si no, saldría en ella).
        if pk.tex.is_none() && (pk.fast.is_some() || pk.ui_img.is_none()) {
            // wgpu solo entrega la foto (`map_async`) al pintar otro fotograma: sin repintar, llegaba con el siguiente
            // parpadeo del cursor (~0,5 s) y entretanto la barra de comandos se quedaba a medio aparecer.
            ctx.request_repaint();
            self.chat.picker = Some(pk);
            return;
        }
        let ready = pk.img.is_some();
        let area = pk.area;
        let full_tb = self.settings.vision_toolbox;
        let anim = self.settings.vision_icon_anim;
        // Con un desplegable, un menú o el editor de prompts abiertos, el telón no cierra ni atiende teclas.
        let modal = self.kit.dropdown.is_some() || self.kit.menu.is_some() || self.chat.prompts.editor.is_some() || self.chat.prompts.confirm.is_some();
        let uv_of = |r: Rect| Rect::from_min_max(pos2((r.left() - area.left()) / area.width(), (r.top() - area.top()) / area.height()), pos2((r.right() - area.left()) / area.width(), (r.bottom() - area.top()) / area.height()));
        let blue = Color32::from_rgb(36, 151, 233);
        let mut action: Option<&'static str> = None;
        let mut close = false;
        let mut pill: Option<Rect> = None;
        // La píldora cuenta desde que se abrió (en Surf sale con la barra).
        let since = pk.started;
        let img_ref = pk.img.take();
        // Debajo de la barra de comandos, menús y avisos (capa del medio); encima de toda la interfaz.
        egui::Area::new(egui::Id::unique("surf-chat-shot-picker")).order(egui::Order::Middle).fixed_pos(full.min).constrain(false).fade_in(false).show(ctx, |ui| {
            ui.set_clip_rect(full);
            // El telón cubre la ventana entera (`#screen-picker-backdrop { inset: 0 }`): nada de debajo responde.
            let resp = ui.allocate_rect(full, Sense::click_and_drag());
            let p = ui.painter().clone();
            let dim = Color32::from_black_alpha(BACKDROP_DIM);
            let (Some(tex), Some(blur), Some(img)) = (pk.tex.clone(), pk.blur.clone(), img_ref.as_ref()) else {
                // Sin la foto de las vistas web aún: el telón sobre la interfaz y la píldora (las vistas web siguen
                // vivas encima hasta que llegue).
                p.rect_filled(full, 0.0, dim);
                pill = Self::chat_shot_pill(ctx, &p, full, pk.bar, since, anim);
                return;
            };
            let (iw, ih) = (img.width() as f32, img.height() as f32);
            // Color de la foto bajo un punto (para el borde punteado con `mix-blend-mode: exclusion` de Surf: blanco
            // sobre la página = su inverso).
            let under = |q: Pos2| -> Color32 {
                if !area.contains(q) {
                    return Color32::WHITE;
                }
                let x = (((q.x - area.left()) * iw / area.width()) as u32).min(img.width() - 1);
                let y = (((q.y - area.top()) * ih / area.height()) as u32).min(img.height() - 1);
                let px = img.get_pixel(x, y).0;
                Color32::from_rgb(255 - px[0], 255 - px[1], 255 - px[2])
            };
            p.image(blur.id(), area, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            if resp.drag_started() {
                // Desde donde se pulsó (egui avisa del arrastre tras unos píxeles). Con la botonera completa, dentro
                // del área se mueve y por los bordes se redimensiona (Surf); si no, el área se queda como está.
                let o = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
                pk.drag = None;
                pk.grab = None;
                if let Some(o) = o {
                    match pk.sel {
                        Some(s) if full_tb && super::vision::inner(s).contains(o) => pk.grab = Some((None, o, s)),
                        Some(s) if full_tb && super::vision::resize_dir(o, s).is_some() => pk.grab = Some((super::vision::resize_dir(o, s), o, s)),
                        Some(s) if s.contains(o) => {}
                        _ => {
                            pk.drag = Some(o);
                            pk.sel = None;
                        }
                    }
                }
            }
            if let (Some(a), Some(b)) = (pk.drag, resp.interact_pointer_pos()) {
                if resp.dragged() || resp.drag_stopped() {
                    let s = Rect::from_two_pos(a, b).intersect(area);
                    pk.sel = (s.width() > 0.0 && s.height() > 0.0).then_some(s);
                }
            }
            if let (Some((dir, o, start)), Some(b)) = (pk.grab, resp.interact_pointer_pos()) {
                if resp.dragged() || resp.drag_stopped() {
                    pk.sel = Some(super::vision::regrab(start, dir, b - o, area));
                }
            }
            if resp.drag_stopped() {
                pk.grab = None;
            }
            if resp.drag_stopped() && pk.drag.take().is_some() {
                if pk.sel.is_none_or(|s| s.width() <= 2.0 || s.height() <= 2.0) {
                    // Surf: un área de 2 px o menos cierra la herramienta.
                    close = true;
                } else if pk.bar && !full_tb {
                    // Con área elegida, Surf pasa el teclado al campo de Visión: la barra lo suelta (Intro = al chat).
                    ctx.memory_mut(|m| {
                        if let Some(id) = m.focused() {
                            m.surrender_focus(id);
                        }
                    });
                }
            }
            let sel = pk.sel;
            let keep = |q: Pos2| sel.is_some_and(|s| if full_tb { s.expand(super::vision::EDGE).contains(q) } else { s.contains(q) });
            if resp.clicked() && !resp.interact_pointer_pos().is_some_and(keep) {
                // Clic suelto fuera del área: se cierra (con la barra, las dos).
                close = true;
            }
            if resp.hovered() || pk.drag.is_some() || pk.grab.is_some() {
                let cur = match (full_tb, ui.input(|i| i.pointer.hover_pos())) {
                    _ if pk.drag.is_some() => egui::CursorIcon::Crosshair,
                    (true, Some(q)) => super::vision::cursor_at(q, pk.sel, pk.grab.map(|g| g.0)),
                    _ => egui::CursorIcon::Crosshair,
                };
                ctx.set_cursor_icon(cur);
            }
            // Telón: oscurecido un 7,5 % (y desenfocado) salvo el área elegida, que se ve tal cual.
            match pk.sel {
                Some(s) => {
                    p.image(tex.id(), s, uv_of(s), Color32::WHITE);
                    for r in [
                        Rect::from_min_max(full.min, pos2(full.right(), s.top())),
                        Rect::from_min_max(pos2(full.left(), s.bottom()), full.max),
                        Rect::from_min_max(pos2(full.left(), s.top()), pos2(s.left(), s.bottom())),
                        Rect::from_min_max(pos2(s.right(), s.top()), pos2(full.right(), s.bottom())),
                    ] {
                        p.rect_filled(r, 0.0, dim);
                    }
                    // `#screen-picker-frame`: 3 px punteado, radio .75rem, por fuera del área.
                    for q in dotted_ring(s.expand(1.5), 9.0) {
                        p.circle_filled(q, 1.5, under(q));
                    }
                }
                None => {
                    p.rect_filled(full, 0.0, dim);
                }
            }
            // Píldora de instrucciones mientras no haya un área (Surf: área < 900 px²).
            if pk.sel.is_none_or(|s| s.width() * s.height() < 900.0) {
                pill = Self::chat_shot_pill(ctx, &p, full, pk.bar, since, anim);
            }
            if full_tb {
                // La botonera de Surf va aparte (capa de delante), después de esta.
                return;
            }
            // Botonera propia: con área, debajo de ella (o encima si no cabe o la tapa la barra); sin área y sin la
            // barra, arriba al centro con «Página entera».
            let buttons: Vec<(&'static str, &str, bool)> = if pk.sel.is_some() && pk.drag.is_none() {
                vec![("cancel", tr("Cancelar"), false), ("copy", tr("Copiar"), false), ("chat", tr("Usar en el chat"), true)]
            } else if !pk.bar {
                vec![("cancel", tr("Cancelar"), false), ("full", tr("Página entera"), true)]
            } else {
                Vec::new()
            };
            if buttons.is_empty() || pk.drag.is_some() {
                return;
            }
            let bounds = pk.page.unwrap_or(area);
            let font = crate::theme::ui(12.6, 500);
            let gs: Vec<_> = buttons.iter().map(|(_, l, prim)| crate::kit::text(ctx, l, font.clone(), if *prim { Color32::WHITE } else { Color32::from_rgb(3, 24, 74) }, 0.0, None)).collect();
            let bw: f32 = gs.iter().map(|g| g.size().x + 24.0).sum::<f32>() + 6.0 * (gs.len() as f32 - 1.0);
            let tw = bw + 12.0;
            let th = 40.0;
            let bar = match pk.sel {
                Some(s) => {
                    let x = (s.right() - tw).clamp(area.left() + 10.0, area.right() - tw - 10.0);
                    let below = Rect::from_min_size(pos2(x, s.bottom() + 10.0), vec2(tw, th));
                    let blocked = pk.bar_rect.filter(|_| pk.bar).is_some_and(|b| b.expand(6.0).intersects(below));
                    if below.bottom() < area.bottom() && !blocked {
                        below
                    } else {
                        Rect::from_min_size(pos2(x, (s.top() - 10.0 - th).max(area.top() + 10.0)), vec2(tw, th))
                    }
                }
                None => Rect::from_min_size(pos2(bounds.center().x - tw / 2.0, bounds.top() + 16.0), vec2(tw, th)),
            };
            let sh = egui::epaint::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(50) };
            p.add(sh.as_shape(bar, 12.0));
            rrect(&p, bar, 12.0, Color32::WHITE, Some((1.0, Color32::from_rgb(229, 231, 235))));
            let mut x = bar.left() + 6.0;
            for ((id, _, prim), g) in buttons.iter().zip(gs) {
                let r = Rect::from_min_size(pos2(x, bar.top() + 6.0), vec2(g.size().x + 24.0, th - 12.0));
                let br = ui.interact(r, ui.scope_id().with(("shot-btn", *id)), Sense::click());
                let fill = match (*prim, br.hovered()) {
                    (true, false) => blue,
                    (true, true) => Color32::from_rgb(21, 132, 212),
                    (false, true) => Color32::from_black_alpha(20),
                    (false, false) => Color32::from_black_alpha(8),
                };
                rrect(&p, r, 8.0, fill, None);
                p.galley(r.center() - g.size() / 2.0, g.clone(), Color32::WHITE);
                if br.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if br.clicked() {
                    action = Some(*id);
                }
                x = r.right() + 6.0;
            }
        });
        pk.img = img_ref;
        // Botonera de Surf (con el ajuste): con un área de 900 px² o más, también mientras se arrastra.
        let mut vact = None;
        if ready && full_tb && pk.sel.is_some_and(|s| s.width() * s.height() >= 900.0) {
            vact = self.chat_vision_toolbox(ctx, &mut pk, full, area);
        } else {
            pk.toolbox = None;
            pk.input_focused = false;
        }
        if ready {
            // La herramienta tapa la ventana: hueco en todas las vistas web (desde el tercer fotograma con la foto).
            pk.frames += 1;
            if pk.frames >= HOLE_AFTER {
                self.overlays.push((full, 0.0));
            } else {
                ctx.request_repaint();
            }
        }
        // La píldora sobre una vista web aún viva: su hueco y su borde suavizado, como la barra.
        if let Some(r) = pill.filter(|_| pk.frames < HOLE_AFTER) {
            self.overlays.push((r, r.height() / 2.0));
            let line = crate::cmdbar::LINE.gamma_multiply(0.5);
            let edge = crate::render::shadow::Edge { rect: r, radius: r.height() / 2.0, color: crate::cmdbar::BG_TOP.blend(line), bottom: Some(crate::cmdbar::BG_BOTTOM.blend(line)) };
            crate::render::shadow::add(&[], &[edge], &[]);
        }
        if !ready {
            // Aún sin foto: solo Escape (o lo que cierre la barra).
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !modal {
                self.mark("chat: captura cancelada");
                self.chat_shot_finish(&pk, ctx);
                return;
            }
            self.chat.picker = Some(pk);
            return;
        }
        match vact {
            Some(super::vision::Act::Prompts(r)) => self.chat_vision_prompts(r),
            Some(super::vision::Act::Models(r)) => self.chat_vision_models(r),
            Some(super::vision::Act::Save) => return self.chat_vision_save(ctx, pk),
            Some(super::vision::Act::Copy) => return self.chat_vision_copy(ctx, pk),
            Some(super::vision::Act::Ask(q)) => return self.chat_vision_ask(ctx, pk, &q),
            None => {}
        }
        if close && !modal {
            action = Some("cancel");
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !modal {
            action = Some("cancel");
        }
        // Intro (botonera propia): con área, al chat; sin ella, la página entera (con la barra, Intro es de la barra:
        // solo con área). Con la de Surf, Intro es de su campo.
        if !full_tb && !modal && ctx.input(|i| i.key_pressed(egui::Key::Enter)) && action.is_none() && (pk.sel.is_some() || !pk.bar) {
            action = Some(if pk.sel.is_some() { "chat" } else { "full" });
        }
        let Some(a) = action else {
            self.chat.picker = Some(pk);
            return;
        };
        if a == "cancel" {
            self.mark("chat: captura cancelada");
            self.chat_shot_finish(&pk, ctx);
            return;
        }
        if a == "full" {
            pk.sel = pk.page.or(Some(area));
        }
        let crop = Self::chat_vision_crop(&pk);
        let img = pk.img.clone().unwrap_or_default();
        self.chat_shot_finish(&pk, ctx);
        match prepare(&img, crop) {
            Ok((jpeg, w, h)) if a == "copy" => {
                let copied = image::load_from_memory(&jpeg).ok().map(|i| i.to_rgba8());
                if let Some(i) = copied {
                    ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()));
                    self.kit.toasts.success(tr("Captura copiada al portapapeles"));
                }
                self.mark(&format!("chat: captura copiada ({w}×{h})"));
            }
            Ok((jpeg, w, h)) => self.chat_shot_add(ctx, jpeg, w, h),
            Err(e) => {
                self.mark(&format!("chat: captura fallida: {e}"));
                self.kit.toasts.error(tr("No se ha podido hacer la captura"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img).write_to(&mut out, image::ImageFormat::Png).expect("png");
        out.into_inner()
    }

    #[test]
    fn cdp_png_is_decoded_cropped_and_downscaled() {
        let raw = png(3000, 1800);
        let json = format!("{{\"data\":\"{}\"}}", base64::engine::general_purpose::STANDARD.encode(&raw));
        let bytes = decode_cdp(&json).expect("base64");
        let img = image::load_from_memory(&bytes).expect("png").to_rgba8();
        // Página entera: cabe en 1568 de lado y ≈1,15 MP, en JPEG.
        let (jpeg, w, h) = prepare(&img, None).expect("prep");
        assert!(w <= MAX_SIDE && h <= MAX_SIDE);
        assert!((w as u64) * (h as u64) <= MAX_PIXELS + 2_000);
        assert!((w as f32 / h as f32 - 3000.0 / 1800.0).abs() < 0.01);
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
        // Un área pequeña no se agranda.
        let (_, w, h) = prepare(&img, Some((100, 50, 400, 300))).expect("crop");
        assert_eq!((w, h), (400, 300));
        // Recorte que se sale: se ajusta a la imagen.
        let (_, w, h) = prepare(&img, Some((2900, 1700, 500, 500))).expect("borde");
        assert_eq!((w, h), (100, 100));
        assert!(decode_cdp("{}").is_err());
        assert!(thumb(&jpeg, 48).is_some_and(|t| t.size() == [48, 48]));
    }

    #[test]
    fn window_photo_is_composed_with_the_web_views() {
        // Interfaz de 200×100 px a escala 2 (100×50 puntos); una vista web de 20×10 puntos en (10, 5).
        let base = image::RgbaImage::from_pixel(200, 100, image::Rgba([10, 10, 10, 255]));
        let page = image::RgbaImage::from_pixel(40, 20, image::Rgba([250, 0, 0, 255]));
        let out = compose(&base, &[(Rect::from_min_size(pos2(10.0, 5.0), vec2(20.0, 10.0)), page)], 2.0);
        assert_eq!(out.get_pixel(20, 10).0, [250, 0, 0, 255]);
        assert_eq!(out.get_pixel(59, 29).0, [250, 0, 0, 255]);
        assert_eq!(out.get_pixel(60, 30).0, [10, 10, 10, 255]);
        // Una foto de otra medida se escala a su caja.
        let small = image::RgbaImage::from_pixel(5, 5, image::Rgba([0, 250, 0, 255]));
        let out = compose(&base, &[(Rect::from_min_size(pos2(90.0, 40.0), vec2(20.0, 20.0)), small)], 2.0);
        assert_eq!(out.get_pixel(199, 99).0, [0, 250, 0, 255]);
    }

    #[test]
    fn vision_frame_and_pill_geometry() {
        // Borde punteado: un punto cada ~6 px, todos sobre el contorno redondeado (radio 9).
        let r = Rect::from_min_size(pos2(100.0, 50.0), vec2(300.0, 200.0));
        let pts = dotted_ring(r, 9.0);
        let perim = 2.0 * (282.0 + 182.0) + 4.0 * std::f32::consts::FRAC_PI_2 * 9.0;
        assert_eq!(pts.len(), (perim / 6.0).round() as usize);
        for q in &pts {
            let d = r.shrink(9.0).distance_to_pos(*q);
            assert!((d - 9.0).abs() < 0.05, "punto fuera del contorno: {q:?} ({d})");
        }
        assert!(pts.windows(2).all(|w| (w[0] - w[1]).length() < 6.5));
        // Píldora: centrada en la ventana, 43 px de alto, a 161 px del borde de abajo con la barra y a 14 sin ella.
        let full = Rect::from_min_size(pos2(0.0, 0.0), vec2(1500.0, 950.0));
        let p = pill_rect(full, true, 200.0);
        assert_eq!(p.height(), 43.0);
        assert!((p.center().x - 750.0).abs() <= 0.5);
        assert_eq!(p.bottom(), 950.0 - 161.0);
        assert_eq!(p.width(), 0.5 + 14.0 + 31.0 + 7.0 + 200.0 + 17.5 + 0.5);
        assert_eq!(pill_rect(full, false, 200.0).bottom(), 950.0 - 14.0);
    }
}
