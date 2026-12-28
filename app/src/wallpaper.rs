//! Fondo de escritorio: carga en segundo plano, copias desenfocadas para el cristal y color base.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use crate::colors::{scheme_from_palette, Scheme};

pub struct Loaded {
    pub sharp: egui::ColorImage,
    /// Desenfoque de 12 px (tema predeterminado: `backdrop-filter: blur(12px)`).
    pub blur12: egui::ColorImage,
    /// Desenfoque de 30 px, sin teñir: base de los paneles de cristal (ver `glass_panel`).
    pub blur30: image::RgbaImage,
    pub light: Scheme,
    pub dark: Scheme,
}

pub fn find(profile: &Path) -> Option<PathBuf> {
    ["wallpaper.jpg", "wallpaper.png", "wallpaper.webp"].iter().map(|n| profile.join(n)).find(|p| p.is_file())
}

/// Abre la imagen como la pinta el navegador: con la orientación EXIF (las fotos del móvil vienen giradas) y convertida a
/// sRGB si trae otro perfil de color (el móvil guarda en Display P3; sin convertir se ve más apagada que en Surf).
pub fn open_srgb(bytes: &[u8]) -> Option<image::DynamicImage> {
    open_srgb_max(bytes, None)
}

/// Imágenes de más de esto (megapíxeles) no se abren: una de 24000×16000 pedía ~4 GB y medio minuto.
pub const MAX_PIXELS: u64 = 120_000_000;

/// `open_srgb`, reduciendo antes de convertir el color si el lado mayor pasa de `max_side` (fondos enormes: la
/// conversión, la paleta y los desenfoques trabajan sobre la copia pequeña, no sobre la foto entera).
pub fn open_srgb_max(bytes: &[u8], max_side: Option<u32>) -> Option<image::DynamicImage> {
    use image::ImageDecoder;
    let mut dec = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_decoder().ok()?;
    let (w, h) = dec.dimensions();
    if w as u64 * h as u64 > MAX_PIXELS {
        crate::life::startup::mark(format!("imagen demasiado grande ({w}×{h}): no se abre"));
        return None;
    }
    let orientation = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let icc = dec.icc_profile().ok().flatten();
    let mut img = image::DynamicImage::from_decoder(dec).ok()?;
    if let Some(m) = max_side.filter(|m| img.width().max(img.height()) > *m) {
        img = img.thumbnail(m, m);
    }
    if let Some(i) = icc.and_then(|p| to_srgb(&img, &p)) {
        img = i;
    }
    img.apply_orientation(orientation);
    Some(img)
}

fn to_srgb(img: &image::DynamicImage, icc: &[u8]) -> Option<image::DynamicImage> {
    use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
    let src = ColorProfile::new_from_slice(icc).ok()?;
    if src.color_space != DataColorSpace::Rgb {
        return None;
    }
    let t = src.create_transform_8bit(Layout::Rgba, &ColorProfile::new_srgb(), Layout::Rgba, TransformOptions::default()).ok()?;
    let from = img.to_rgba8();
    let mut to = image::RgbaImage::new(from.width(), from.height());
    let row = from.width() as usize * 4;
    for (a, b) in from.as_raw().chunks_exact(row).zip(to.chunks_exact_mut(row)) {
        t.transform(a, b).ok()?;
    }
    Some(to.into())
}

fn to_color_image(img: &image::RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img)
}

fn saturate(img: &mut image::RgbaImage, k: f32) {
    for px in img.pixels_mut() {
        let [r, g, b, _] = px.0;
        let (r, g, b) = (r as f32, g as f32, b as f32);
        let lum = 0.213 * r + 0.715 * g + 0.072 * b;
        let f = |c: f32| (lum + (c - lum) * k).round().clamp(0.0, 255.0) as u8;
        px.0 = [f(r), f(g), f(b), 255];
    }
}

/// Decodifica y prepara todo fuera del hilo de la interfaz. `ref_width` = ancho de ventana de referencia para el radio del desenfoque.
/// El resultado se guarda en `<perfil>/cache/wallpaper/` con el hash del archivo como clave: los arranques siguientes
/// solo leen tres bloques de píxeles ya preparados (sin decodificar el JPEG, ni escalar, ni desenfocar, ni sacar la paleta).
/// `palette`: la que Surf guardó con el fondo del escritorio; manda sobre la calculada.
pub fn load_async(path: PathBuf, max_side: u32, ref_width: f32, palette: Option<Vec<[u8; 3]>>, ctx: egui::Context) -> Receiver<Loaded> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let Ok(bytes) = std::fs::read(&path) else { return };
        let stored = palette.filter(|p| !p.is_empty()).map(|p| (scheme_from_palette(&p, false), scheme_from_palette(&p, true)));
        let dir = path.parent().map(|p| p.join("cache").join("wallpaper"));
        let key = cache_key(&bytes, max_side, ref_width);
        if let Some(mut l) = dir.as_deref().and_then(|d| cache_read(d, &key)) {
            if let Some((a, b)) = stored {
                (l.light, l.dark) = (a, b);
            }
            crate::life::startup::mark("fondo: leído de la caché");
            let _ = tx.send(l);
            ctx.request_repaint();
            return;
        }
        // Paleta y desenfoques no necesitan más del doble del tamaño final.
        let Some(img) = open_srgb_max(&bytes, Some(max_side.saturating_mul(2))) else { return };
        crate::life::startup::mark("fondo: decodificado");
        let rgba_full = img.to_rgba8();
        let pal = crate::palette::of_background(&rgba_full);
        let (mut light, mut dark) = (scheme_from_palette(&pal, false), scheme_from_palette(&pal, true));
        let sharp = if img.width() > max_side || img.height() > max_side { img.resize(max_side, max_side, image::imageops::FilterType::Triangle).to_rgba8() } else { rgba_full };
        let small = |w: u32, radius: f32| {
            let s = img.resize(w, w * 4, image::imageops::FilterType::Triangle).to_rgba8();
            image::imageops::blur(&s, radius * w as f32 / ref_width)
        };
        let blur12 = small(640, 12.0);
        let blur30 = small(320, 30.0);
        if let Some(d) = &dir {
            cache_write(d, &key, &sharp, &blur12, &blur30, light, dark);
        }
        if let Some((a, b)) = stored {
            (light, dark) = (a, b);
        }
        let _ = tx.send(Loaded { sharp: to_color_image(&sharp), blur12: to_color_image(&blur12), blur30, light, dark });
        ctx.request_repaint();
    });
    rx
}

/// Clave de la caché: hash del archivo + tamaño máximo + radio de referencia (+ versión del formato).
fn cache_key(bytes: &[u8], max_side: u32, ref_width: f32) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(bytes);
    let hex: String = h.iter().take(10).map(|b| format!("{b:02x}")).collect();
    format!("{hex}-{max_side}-{}-v2", ref_width.round() as u32)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CacheMeta {
    sizes: [[u32; 2]; 3],
    /// (h, s, l, contraste RGBA) claro y oscuro.
    light: (f32, f32, f32, [u8; 4]),
    dark: (f32, f32, f32, [u8; 4]),
}

fn scheme_tuple(s: Scheme) -> (f32, f32, f32, [u8; 4]) {
    (s.h, s.s, s.l, s.contrast.to_array())
}

fn scheme_of(t: (f32, f32, f32, [u8; 4])) -> Scheme {
    let [r, g, b, a] = t.3;
    Scheme { h: t.0, s: t.1, l: t.2, contrast: egui::Color32::from_rgba_premultiplied(r, g, b, a) }
}

fn cache_write(dir: &Path, key: &str, sharp: &image::RgbaImage, b12: &image::RgbaImage, b30: &image::RgbaImage, light: Scheme, dark: Scheme) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    // Solo se guarda el fondo actual: se borran las cachés de fondos anteriores.
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if !e.file_name().to_string_lossy().starts_with(key) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let meta = CacheMeta { sizes: [[sharp.width(), sharp.height()], [b12.width(), b12.height()], [b30.width(), b30.height()]], light: scheme_tuple(light), dark: scheme_tuple(dark) };
    let mut blob = Vec::with_capacity(sharp.len() + b12.len() + b30.len());
    blob.extend_from_slice(sharp.as_raw());
    blob.extend_from_slice(b12.as_raw());
    blob.extend_from_slice(b30.as_raw());
    let (pm, pb) = (dir.join(format!("{key}.json")), dir.join(format!("{key}.rgba")));
    // Primero los píxeles y luego la descripción: sin `.json` completo no hay caché válida.
    if std::fs::write(&pb, &blob).is_ok() {
        let _ = std::fs::write(&pm, serde_json::to_vec(&meta).unwrap_or_default());
    }
}

fn cache_read(dir: &Path, key: &str) -> Option<Loaded> {
    let meta: CacheMeta = serde_json::from_slice(&std::fs::read(dir.join(format!("{key}.json"))).ok()?).ok()?;
    let blob = std::fs::read(dir.join(format!("{key}.rgba"))).ok()?;
    let mut at = 0usize;
    let mut take = |[w, h]: [u32; 2]| -> Option<image::RgbaImage> {
        let n = (w as usize) * (h as usize) * 4;
        let part = blob.get(at..at + n)?.to_vec();
        at += n;
        image::RgbaImage::from_raw(w, h, part)
    };
    let sharp = take(meta.sizes[0])?;
    let b12 = take(meta.sizes[1])?;
    let b30 = take(meta.sizes[2])?;
    Some(Loaded { sharp: to_color_image(&sharp), blur12: to_color_image(&b12), blur30: b30, light: scheme_of(meta.light), dark: scheme_of(meta.dark) })
}

/// Panel de cristal como lo pinta el `::before` de nuestro tema: `linear-gradient(tinte), imagen` y encima
/// `filter: blur(30px) saturate(1.5)` → el tinte se mezcla ANTES de saturar.
pub fn glass_panel(blur30: &image::RgbaImage, tint: egui::Color32) -> egui::ColorImage {
    let mut img = blur30.clone();
    let [tr, tg, tb, ta] = tint.to_srgba_unmultiplied();
    let a = ta as f32 / 255.0;
    for px in img.pixels_mut() {
        let mix = |c: u8, t: u8| (c as f32 * (1.0 - a) + t as f32 * a).round() as u8;
        px.0 = [mix(px.0[0], tr), mix(px.0[1], tg), mix(px.0[2], tb), 255];
    }
    saturate(&mut img, 1.5);
    to_color_image(&img)
}

#[cfg(test)]
mod gif_tests {
    /// Un GIF (animado, dos fotogramas) se abre: el primer fotograma, a su tamaño.
    #[test]
    fn opens_gif() {
        let mut bytes = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut bytes);
            for c in [[255u8, 0, 0, 255], [0, 0, 255, 255]] {
                let f = image::Frame::new(image::RgbaImage::from_pixel(8, 6, image::Rgba(c)));
                enc.encode_frame(f).unwrap();
            }
        }
        let img = super::open_srgb(&bytes).expect("el GIF no se abre");
        assert_eq!((img.width(), img.height()), (8, 6));
    }
}
