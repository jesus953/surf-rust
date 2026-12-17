//! Emergente de la acción de una extensión (`action.default_popup`): un webview pequeño del mismo entorno y perfil
//! (así `chrome.*` funciona), anclado bajo el botón de extensiones, con el tamaño de su contenido como en Chromium
//! (25×25 … 800×600), que se cierra con un clic fuera, Escape, al perder el foco o con `window.close()`.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{AcceleratorKeyPressedEventHandler, FocusChangedEventHandler, WindowCloseRequestedEventHandler};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE};
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{WebView, WebViewExtWindows};

pub const MIN: (u32, u32) = (25, 25);
pub const MAX: (u32, u32) = (800, 600);
const RADIUS: i32 = 8;

/// Tamaño preferido del documento, como lo calcula Chromium para los emergentes: ancho «max-content» del documento
/// y alto del contenido a ese ancho, sin depender del tamaño actual del webview (así también encoge). Los estilos de
/// la medida van en línea SIN `!important`: anulan los tamaños normales del autor (`height:100%`…), pero no los que
/// él marca `!important` (Proton Pass fija `html,body{width:600px!important;height:430px!important}`), como en Chrome,
/// donde esos tamaños explícitos mandan. Devuelve también el color de fondo de las esquinas de arriba y de abajo
/// (para el anillo suavizado del contorno, ver `render::shadow`).
const MEASURE_JS: &str = r#"(()=>{const d=document.documentElement,b=document.body;if(!d||!b||location.href==='about:blank')return null;
const s=[d.getAttribute('style'),b.getAttribute('style')];
const put=(e,k,v)=>e.style.setProperty(k,v);
put(d,'width','max-content');put(d,'height','auto');put(d,'min-height','0');put(d,'overflow','visible');put(b,'height','auto');put(b,'min-height','0');
const r=d.getBoundingClientRect(),br=b.getBoundingClientRect(),m=getComputedStyle(b);
const w=Math.max(r.width,br.right+(parseFloat(m.marginRight)||0)),h=Math.max(r.height,br.bottom+(parseFloat(m.marginBottom)||0),d.scrollHeight);
s[0]==null?d.removeAttribute('style'):d.setAttribute('style',s[0]);s[1]==null?b.removeAttribute('style'):b.setAttribute('style',s[1]);
const cv=window.__surfCv||(window.__surfCv=document.createElement('canvas').getContext('2d',{willReadFrequently:true}));
const rgba=(c)=>{cv.clearRect(0,0,1,1);cv.fillStyle='#0000';cv.fillStyle=c;cv.fillRect(0,0,1,1);return cv.getImageData(0,0,1,1).data;};
const col=(x,y)=>{if(innerWidth<4||innerHeight<4)return null;const a=[0,0,0,0];
for(let e=document.elementFromPoint(x,y);e&&a[3]<0.999;e=e.parentElement){const p=rgba(getComputedStyle(e).backgroundColor);if(!p[3])continue;const k=p[3]/255*(1-a[3]);for(let i=0;i<3;i++)a[i]+=p[i]*k;a[3]+=k;}
const t=rgba(getComputedStyle(d).color),dark=t[0]+t[1]+t[2]>384,c=dark?18:255;
return [0,1,2].map((i)=>Math.round(a[i]+c*(1-a[3])));};
return [Math.ceil(w-0.01),Math.ceil(h-0.01),document.readyState,col(1,1),col(1,innerHeight-2)];})()"#;

/// Lo que el webview cuenta desde sus manejadores (algunos exigen `Send`).
#[derive(Default)]
pub struct Shared {
    /// Tamaño medido (ancho << 32 | alto), 0 = todavía no.
    size: AtomicU64,
    pub close: AtomicBool,
    pub had_focus: AtomicBool,
    pub measuring: AtomicBool,
    /// Fondo de las esquinas de arriba y de abajo (RGB), para el anillo suavizado del contorno.
    corners: Mutex<Option<([u8; 3], [u8; 3])>>,
    /// URL que la extensión quiso abrir en otra ventana (→ pestaña nueva).
    pub open: Mutex<Vec<String>>,
}

pub struct Popup {
    pub ext_id: String,
    pub view: WebView,
    hwnd: HWND,
    pub shared: Arc<Shared>,
    /// Esquina superior izquierda en puntos lógicos (bajo el botón).
    pub anchor: egui::Pos2,
    created: Instant,
    last_measure: Instant,
    shown: Option<(i32, i32, i32, i32)>,
    focused: bool,
}

pub fn create(web: &mut crate::web::Web, parent: &eframe::EmbeddedViews, ext_id: &str, url: &str, shim: String, anchor: egui::Pos2, repaint: egui::Context) -> Result<Popup, String> {
    let shared = Arc::new(Shared::default());
    let s2 = shared.clone();
    let r2 = repaint.clone();
    let b = web.popup_builder().ok_or("el motor web todavía no está listo")?;
    let view = b
        // Visible desde el principio, pero de 1×1 y sin región (no se ve): WebView2 da por activa a la ventana al
        // enseñarla, y eso tiene que pasar ANTES de devolver el foco a la pestaña del usuario (ver `ext_popup`).
        .with_visible(true)
        .with_bounds(wry::Rect { position: PhysicalPosition::new(0, 0).into(), size: PhysicalSize::new(1u32, 1u32).into() })
        .with_focused(false)
        .with_initialization_script(shim)
        .with_new_window_req_handler(move |url, _f| {
            if let Ok(mut v) = s2.open.lock() {
                v.push(url);
            }
            r2.request_repaint();
            wry::NewWindowResponse::Deny
        })
        .build_as_child(parent)
        .map_err(|e| e.to_string())?;
    let hwnd = view.hwnd();
    crate::win::set_region(hwnd, 0, 0, 0, &[]);
    unsafe { hook(&view, shared.clone(), repaint).map_err(|e| e.to_string())? };
    view.load_url(url).map_err(|e| e.to_string())?;
    let now = Instant::now();
    Ok(Popup { ext_id: ext_id.to_owned(), view, hwnd, shared, anchor, created: now, last_measure: now - Duration::from_secs(1), shown: None, focused: false })
}

unsafe fn hook(view: &WebView, shared: Arc<Shared>, repaint: egui::Context) -> windows::core::Result<()> {
    let wv: ICoreWebView2 = view.webview();
    let controller: ICoreWebView2Controller = view.controller();
    let mut token = 0i64;
    let (s, r) = (shared.clone(), repaint.clone());
    wv.add_WindowCloseRequested(
        &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            s.close.store(true, Ordering::Relaxed);
            r.request_repaint();
            Ok(())
        })),
        &mut token,
    )?;
    let s = shared.clone();
    controller.add_GotFocus(
        &FocusChangedEventHandler::create(Box::new(move |_, _| {
            s.had_focus.store(true, Ordering::Relaxed);
            Ok(())
        })),
        &mut token,
    )?;
    let (s, r) = (shared.clone(), repaint.clone());
    controller.add_LostFocus(
        &FocusChangedEventHandler::create(Box::new(move |_, _| {
            // Como Chromium: el emergente se cierra al perder el foco (si llegó a tenerlo).
            if s.had_focus.load(Ordering::Relaxed) {
                s.close.store(true, Ordering::Relaxed);
                r.request_repaint();
            }
            Ok(())
        })),
        &mut token,
    )?;
    let (s, r) = (shared, repaint);
    controller.add_AcceleratorKeyPressed(
        &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            args.KeyEventKind(&mut kind)?;
            let mut vk = 0u32;
            args.VirtualKey(&mut vk)?;
            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && vk == 0x1B {
                args.SetHandled(true)?;
                s.close.store(true, Ordering::Relaxed);
                r.request_repaint();
            }
            Ok(())
        })),
        &mut token,
    )?;
    Ok(())
}

impl Popup {
    /// Tamaño medido en px CSS (ya acotado a 25×25 … 800×600).
    pub fn size(&self) -> Option<(u32, u32)> {
        let v = self.shared.size.load(Ordering::Relaxed);
        (v != 0).then(|| (((v >> 32) as u32).clamp(MIN.0, MAX.0), ((v & 0xFFFF_FFFF) as u32).clamp(MIN.1, MAX.1)))
    }

    pub fn should_close(&self) -> bool {
        self.shared.close.load(Ordering::Relaxed)
    }

    pub fn take_opened(&self) -> Vec<String> {
        self.shared.open.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
    }

    /// Cada fotograma: mide (cada 100 ms), coloca y enseña cuando ya hay tamaño. `full` = ventana en puntos.
    pub fn tick(&mut self, ctx: &egui::Context, full: egui::Rect) {
        let now = Instant::now();
        // Hasta tener tamaño se mide más a menudo: la extensión espera a ese tamaño para preguntar por las pestañas
        // (ver `assets/ext/shim.js`).
        let every = Duration::from_millis(if self.shown.is_some() { 100 } else { 40 });
        if now.duration_since(self.last_measure) >= every && !self.shared.measuring.swap(true, Ordering::Relaxed) {
            self.last_measure = now;
            let s = self.shared.clone();
            let r = ctx.clone();
            let _ = self.view.evaluate_script_with_callback(MEASURE_JS, move |res| {
                s.measuring.store(false, Ordering::Relaxed);
                if let Ok(serde_json::Value::Array(a)) = serde_json::from_str::<serde_json::Value>(&res) {
                    let w = a.first().and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let h = a.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let ready = a.get(2).and_then(|v| v.as_str()) != Some("loading");
                    let rgb = |v: Option<&serde_json::Value>| -> Option<[u8; 3]> {
                        let c = v?.as_array()?;
                        let k = |i: usize| c.get(i).and_then(|x| x.as_u64()).map(|x| x.min(255) as u8);
                        Some([k(0)?, k(1)?, k(2)?])
                    };
                    if let (Some(t), Some(b), Ok(mut c)) = (rgb(a.get(3)), rgb(a.get(4)), s.corners.lock()) {
                        if *c != Some((t, b)) {
                            *c = Some((t, b));
                            r.request_repaint();
                        }
                    }
                    if ready && w >= 1.0 && h >= 1.0 {
                        let v = ((w as u64) << 32) | (h as u64 & 0xFFFF_FFFF);
                        if s.size.swap(v, Ordering::Relaxed) != v {
                            r.request_repaint();
                        }
                    }
                }
            });
        }
        ctx.request_repaint_after(every);
        // Sin medida a los 2 s (página que no responde): se enseña igual con un tamaño razonable.
        let size = self.size().or_else(|| (now.duration_since(self.created) > Duration::from_secs(2)).then_some((320, 240)));
        let Some((w, h)) = size else { return };
        let ppp = ctx.pixels_per_point();
        // Dentro de la ventana: si no cabe a la derecha, se pega al borde.
        let lw = w as f32;
        let x = self.anchor.x.min(full.right() - lw - 8.0).max(full.left() + 8.0);
        let y = self.anchor.y;
        let px = ((x * ppp).round() as i32, (y * ppp).round() as i32, (lw * ppp).round() as i32, (h as f32 * ppp).round() as i32);
        if self.shown != Some(px) {
            let _ = self.view.set_bounds(wry::Rect { position: PhysicalPosition::new(px.0, px.1).into(), size: PhysicalSize::new(px.2.max(1) as u32, px.3.max(1) as u32).into() });
            // Región = solo los píxeles enteros del contorno redondeado; el anillo suavizado lo pinta la ventana de
            // las sombras con el fondo de las esquinas (abajo), así no se ven en escalera sobre la página.
            crate::render::shadow::set_window_region(self.hwnd, px.2, px.3, RADIUS as f32 * ppp);
            if self.shown.is_none() {
                unsafe {
                    let _ = SetWindowPos(self.hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
            self.shown = Some(px);
        }
        let corners = self.shared.corners.lock().ok().and_then(|c| *c).unwrap_or(([255; 3], [255; 3]));
        let rgb = |c: [u8; 3]| egui::Color32::from_rgb(c[0], c[1], c[2]);
        let rect = egui::Rect::from_min_size(egui::pos2(px.0 as f32 / ppp, px.1 as f32 / ppp), egui::vec2(px.2 as f32 / ppp, px.3 as f32 / ppp));
        crate::render::shadow::add(&[], &[crate::render::shadow::Edge { rect, radius: RADIUS as f32, color: rgb(corners.0), bottom: Some(rgb(corners.1)) }], &[]);
        // El teclado pasa al emergente un poco después de enseñarse (antes, la extensión ya ha preguntado por la
        // pestaña activa y el motor aún la ve como la última con foco).
        if !self.focused && now.duration_since(self.created) > Duration::from_millis(700) {
            self.focused = true;
            let _ = self.view.focus();
        }
    }

    /// Caja en puntos (para saber si un clic cae dentro).
    pub fn rect(&self, ppp: f32) -> Option<egui::Rect> {
        let (x, y, w, h) = self.shown?;
        Some(egui::Rect::from_min_size(egui::pos2(x as f32 / ppp, y as f32 / ppp), egui::vec2(w as f32 / ppp, h as f32 / ppp)))
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        let _ = self.view.set_visible(false);
    }
}
