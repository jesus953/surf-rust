//! Imágenes de las tarjetas del escritorio sin bloquear la interfaz: se decodifican en hilos de trabajo (respetando la
//! orientación EXIF), se guarda una miniatura en disco (`<perfil>/cache/desk/`, como hace Surf: lado máximo 1000 px) y
//! a la interfaz llegan dos texturas por imagen:
//!  - una «base» pequeña sin recortar (sale enseguida y sirve mientras se redimensiona la tarjeta), y
//!  - una «exacta» al tamaño en píxeles de la tarjeta, recortada como `object-fit: cover` y reducida con Catmull-Rom.
//! Las imágenes remotas (imagen de un enlace, favicon) se descargan a la misma caché con el sistema (urlmon).
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, Rect, TextureHandle, TextureId, Vec2};

/// Lado máximo de la miniatura en disco (Surf: `homescreen:{quality:70,maxDimension:1000}`).
const THUMB_MAX: u32 = 1000;
/// Lado máximo de la textura base.
const BASE_MAX: u32 = 384;
/// Tiempo que debe llevar quieto el tamaño pedido antes de rehacer la textura exacta.
const SETTLE: Duration = Duration::from_millis(140);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MediaSrc {
    File(PathBuf),
    Url(String),
}

struct Job {
    key: String,
    src: MediaSrc,
    /// Tamaño exacto pedido en píxeles físicos.
    size: [u32; 2],
    want_base: bool,
}

enum Done {
    Base(String, egui::ColorImage),
    Exact(String, [u32; 2], egui::ColorImage),
    Failed(String),
}

#[derive(Default)]
struct Entry {
    base: Option<TextureHandle>,
    exact: Option<([u32; 2], TextureHandle)>,
    pending: Option<[u32; 2]>,
    want: Option<([u32; 2], Instant)>,
    failed: bool,
}

pub struct Media {
    tx: Sender<Job>,
    rx: Receiver<Done>,
    entries: HashMap<String, Entry>,
    /// Claves usadas en este fotograma (para soltar las texturas de tarjetas que ya no existen).
    used: HashSet<String>,
}

impl Media {
    pub fn new(profile: &Path, ctx: &egui::Context) -> Self {
        let (tx, job_rx) = channel::<Job>();
        let (done_tx, rx) = channel::<Done>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let cache = profile.join("cache").join("desk");
        // Sin red en pruebas (`SURF_TEST_PORT`) o si se pide (`SURF_OFFLINE`): las imágenes remotas quedan sin cargar.
        let offline = std::env::var_os("SURF_OFFLINE").is_some() || std::env::var_os("SURF_TEST_PORT").is_some();
        let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 4);
        for _ in 0..n {
            let (job_rx, done_tx, cache, ctx) = (job_rx.clone(), done_tx.clone(), cache.clone(), ctx.clone());
            std::thread::spawn(move || loop {
                let job = match job_rx.lock() {
                    Ok(rx) => rx.recv(),
                    Err(_) => return,
                };
                let Ok(job) = job else { return };
                work(&job, &cache, offline, &done_tx);
                ctx.request_repaint();
            });
        }
        Self { tx, rx, entries: HashMap::new(), used: HashSet::new() }
    }

    /// Recoge lo que hayan terminado los hilos de trabajo y lo sube a texturas. Llamar una vez por fotograma.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let opt = egui::TextureOptions::LINEAR;
        while let Ok(done) = self.rx.try_recv() {
            match done {
                Done::Base(key, img) => {
                    if let Some(e) = self.entries.get_mut(&key) {
                        e.base = Some(ctx.load_texture(format!("desk-base-{key}"), img, opt));
                    }
                }
                Done::Exact(key, size, img) => {
                    if let Some(e) = self.entries.get_mut(&key) {
                        e.exact = Some((size, ctx.load_texture(format!("desk-{key}"), img, opt)));
                        if e.pending == Some(size) {
                            e.pending = None;
                        }
                    }
                }
                Done::Failed(key) => {
                    if let Some(e) = self.entries.get_mut(&key) {
                        e.failed = true;
                        e.pending = None;
                    }
                }
            }
        }
    }

    /// Fin del fotograma: suelta lo que no se ha usado.
    pub fn end_frame(&mut self) {
        let used = std::mem::take(&mut self.used);
        self.entries.retain(|k, _| used.contains(k));
    }

    pub fn failed(&self, key: &str) -> bool {
        self.entries.get(key).is_some_and(|e| e.failed)
    }

    /// Textura y UV para pintar `src` cubriendo (`object-fit: cover`) una caja de `size` puntos. `None` mientras carga.
    /// Devuelve además si hace falta repintar pronto (hay una petición esperando a que el tamaño se asiente).
    pub fn cover(&mut self, ctx: &egui::Context, key: &str, src: &MediaSrc, size: Vec2) -> Option<(TextureId, Rect)> {
        let ppp = ctx.pixels_per_point();
        let px = [((size.x * ppp).round() as u32).max(1), ((size.y * ppp).round() as u32).max(1)];
        self.used.insert(key.to_owned());
        let e = self.entries.entry(key.to_owned()).or_default();
        if e.failed {
            return None;
        }
        let have = e.exact.as_ref().map(|(s, _)| *s);
        if have != Some(px) && e.pending != Some(px) {
            let first = have.is_none() && e.pending.is_none();
            let now = Instant::now();
            match e.want {
                Some((w, _)) if w == px => {}
                _ => e.want = Some((px, now)),
            }
            let since = e.want.map(|(_, t)| t).unwrap_or(now);
            if first || now.duration_since(since) >= SETTLE {
                if e.pending.is_none() {
                    e.pending = Some(px);
                    e.want = None;
                    let _ = self.tx.send(Job { key: key.to_owned(), src: src.clone(), size: px, want_base: e.base.is_none() });
                }
            } else {
                ctx.request_repaint_after(SETTLE);
            }
        }
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        match &e.exact {
            Some((s, tex)) if *s == px => Some((tex.id(), full)),
            _ => {
                // Mientras llega la exacta: la base (sin recortar) con el recorte «cover» hecho con las UV.
                let tex = e.base.as_ref().or(e.exact.as_ref().map(|(_, t)| t))?;
                Some((tex.id(), cover_uv(tex.resolution_vec2(), size)))
            }
        }
    }
}

/// UV de una imagen de tamaño `img` para cubrir una caja de proporción `boxed` (centrada).
pub fn cover_uv(img: Vec2, boxed: Vec2) -> Rect {
    if img.x <= 0.0 || img.y <= 0.0 || boxed.x <= 0.0 || boxed.y <= 0.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let (ir, br) = (img.x / img.y, boxed.x / boxed.y);
    if ir > br {
        let w = br / ir;
        Rect::from_min_max(pos2(0.5 - w / 2.0, 0.0), pos2(0.5 + w / 2.0, 1.0))
    } else {
        let h = ir / br;
        Rect::from_min_max(pos2(0.0, 0.5 - h / 2.0), pos2(1.0, 0.5 + h / 2.0))
    }
}

// ───────────────────────────── Hilos de trabajo ─────────────────────────────

fn work(job: &Job, cache: &Path, offline: bool, out: &Sender<Done>) {
    let Some(thumb) = thumb_for(&job.src, &job.key, cache, offline) else {
        let _ = out.send(Done::Failed(job.key.clone()));
        return;
    };
    if job.want_base {
        let side = thumb.width().max(thumb.height()).max(1);
        let base = if side > BASE_MAX { image::imageops::thumbnail(&thumb, (thumb.width() * BASE_MAX / side).max(1), (thumb.height() * BASE_MAX / side).max(1)) } else { thumb.clone() };
        let _ = out.send(Done::Base(job.key.clone(), to_color_image(&base)));
    }
    let [w, h] = job.size;
    let exact = cover_resize(&thumb, w.min(4096), h.min(4096));
    let _ = out.send(Done::Exact(job.key.clone(), job.size, to_color_image(&exact)));
}

fn to_color_image(img: &image::RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img)
}

/// Recorta centrado a la proporción pedida y escala a `w`×`h` (como `object-fit: cover`).
fn cover_resize(img: &image::RgbaImage, w: u32, h: u32) -> image::RgbaImage {
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let (ir, br) = (iw / ih, w as f32 / h as f32);
    let (cw, ch) = if ir > br { ((ih * br).round().max(1.0), ih) } else { (iw, (iw / br).round().max(1.0)) };
    let (cx, cy) = (((iw - cw) / 2.0).max(0.0) as u32, ((ih - ch) / 2.0).max(0.0) as u32);
    let crop = image::imageops::crop_imm(img, cx, cy, (cw as u32).min(img.width() - cx).max(1), (ch as u32).min(img.height() - cy).max(1)).to_image();
    if crop.width() == w && crop.height() == h {
        return crop;
    }
    image::imageops::resize(&crop, w, h, image::imageops::FilterType::CatmullRom)
}

fn open_oriented(path: &Path) -> Option<image::DynamicImage> {
    crate::wallpaper::open_srgb(&std::fs::read(path).ok()?)
}

fn safe_name(key: &str) -> String {
    let mut s: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(80).collect();
    // Las claves largas (URL) se distinguen por un resumen.
    if key.len() > 80 || s != key {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in key.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        s.push_str(&format!("-{h:016x}"));
    }
    s
}

/// Miniatura (lado máximo `THUMB_MAX`) de la imagen, de la caché en disco si está al día.
fn thumb_for(src: &MediaSrc, key: &str, cache: &Path, offline: bool) -> Option<image::RgbaImage> {
    let file = match src {
        MediaSrc::File(p) => p.clone(),
        MediaSrc::Url(url) => {
            let dst = cache.join(format!("{}.dl", safe_name(url)));
            // Favicon del sitio que ya guardó el navegador (`<perfil>/favicons/<host>.png`): sin red y el mismo icono
            // que en las pestañas. Para el servicio de favicons de Google se usa siempre; para otras URL, si no hay red.
            let local = local_favicon(cache, url);
            if !dst.is_file() {
                match local {
                    Some(f) if offline || url.contains("/s2/favicons?") => f,
                    _ if offline => return None,
                    _ => {
                        std::fs::create_dir_all(cache).ok()?;
                        if !download(url, &dst) {
                            let _ = std::fs::remove_file(&dst);
                            return local_favicon(cache, url).and_then(|f| open_oriented(&f)).map(|i| i.to_rgba8());
                        }
                        dst
                    }
                }
            } else {
                dst
            }
        }
    };
    let meta = std::fs::metadata(&file).ok()?;
    let stamp = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let stem = format!("{}-{}-{}-srgb", safe_name(key), meta.len(), stamp);
    for ext in ["jpg", "png"] {
        if let Ok(img) = image::open(cache.join(format!("{stem}.{ext}"))) {
            return Some(img.to_rgba8());
        }
    }
    let img = open_oriented(&file)?;
    let small = if img.width().max(img.height()) > THUMB_MAX { img.resize(THUMB_MAX, THUMB_MAX, image::imageops::FilterType::CatmullRom) } else { img };
    let rgba = small.to_rgba8();
    // Solo merece la pena guardar la miniatura si el original es grande (decodificarlo tarda).
    if meta.len() > 300_000 && std::fs::create_dir_all(cache).is_ok() {
        let opaque = rgba.pixels().all(|p| p.0[3] == 255);
        let tmp = cache.join(format!("{stem}.tmp"));
        let ok = if opaque {
            // Sin transparencia: JPEG (pequeño y rápido de abrir).
            let rgb = image::DynamicImage::ImageRgba8(rgba.clone()).to_rgb8();
            std::fs::File::create(&tmp).ok().is_some_and(|f| {
                let mut w = std::io::BufWriter::new(f);
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, 90).encode_image(&rgb).is_ok()
            })
        } else {
            rgba.save_with_format(&tmp, image::ImageFormat::Png).is_ok()
        };
        if ok {
            let _ = std::fs::rename(&tmp, cache.join(format!("{stem}.{}", if opaque { "jpg" } else { "png" })));
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    Some(rgba)
}

/// Descarga `url` a `dst` con la pila de red del sistema (sin dependencias). Bloquea: solo desde hilos de trabajo.
fn download(url: &str, dst: &Path) -> bool {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return false;
    }
    use windows::core::HSTRING;
    use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
    let (u, d) = (HSTRING::from(url), HSTRING::from(dst.as_os_str()));
    // SAFETY: llamada bloqueante de urlmon con cadenas válidas; no se pasa ningún objeto COM.
    unsafe { URLDownloadToFileW(None, &u, &d, 0, None).is_ok() }
}

/// Favicon guardado por el navegador para el sitio de `url` (`<perfil>/favicons/<host>.png`; `cache` es
/// `<perfil>/cache/desk`). Para `…/s2/favicons?domain=<host>` el sitio es el del parámetro. Prueba también con y sin `www.`.
fn local_favicon(cache: &Path, url: &str) -> Option<PathBuf> {
    let dir = cache.parent()?.parent()?.join("favicons");
    let host = match url.split_once("domain=") {
        Some((_, rest)) if url.contains("/s2/favicons?") => rest.split('&').next()?.to_owned(),
        _ => url.split_once("://")?.1.split(['/', '?', '#']).next()?.to_owned(),
    };
    let host: String = host.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect();
    if host.is_empty() {
        return None;
    }
    let bare = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    [host.clone(), bare.clone(), format!("www.{bare}")].into_iter().map(|h| dir.join(format!("{h}.png"))).find(|p| p.is_file())
}

#[cfg(test)]
mod favicon_tests {
    use super::local_favicon;

    #[test]
    fn local_favicon_by_host_and_google_domain() {
        let root = std::env::temp_dir().join(format!("surf-fav-{}", std::process::id()));
        let cache = root.join("cache").join("desk");
        std::fs::create_dir_all(root.join("favicons")).unwrap();
        std::fs::write(root.join("favicons").join("www.example.org.png"), b"x").unwrap();
        let want = root.join("favicons").join("www.example.org.png");
        assert_eq!(local_favicon(&cache, "https://www.google.com/s2/favicons?domain=example.org&sz=48"), Some(want.clone()));
        assert_eq!(local_favicon(&cache, "https://www.example.org/favicon.ico"), Some(want));
        assert_eq!(local_favicon(&cache, "https://otro.net/a.png"), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
