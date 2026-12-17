//! Estado de la ventana (como `winState.json` de Surf): posición y tamaño normales, maximizada, en qué monitor.
//! Se guarda medio segundo después de mover o redimensionar, y al salir. Al arrancar se coloca la ventana (todavía
//! oculta: eframe la enseña tras el primer fotograma) donde estaba; si ese sitio ya no cae en ningún monitor (se
//! desconectó uno), se lleva al monitor más cercano y se encoge para que quepa, como hace Surf con
//! `screen.getDisplayMatching`.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, IsZoomed, SetWindowPlacement, SW_HIDE, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
pub struct WinState {
    /// Rectángulo normal (sin maximizar) en píxeles físicos, coordenadas de área de trabajo (`rcNormalPosition`).
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    #[serde(rename = "isMaximized")]
    pub maximized: bool,
    /// Tamaño interior en puntos de egui (para crear la ventana ya con su tamaño).
    #[serde(default)]
    pub inner_w: f32,
    #[serde(default)]
    pub inner_h: f32,
}

pub fn path(profile: &Path) -> PathBuf {
    profile.join("winState.json")
}

pub fn load(profile: &Path) -> Option<WinState> {
    let s: WinState = serde_json::from_slice(&std::fs::read(path(profile)).ok()?).ok()?;
    (s.width >= 200 && s.height >= 150).then_some(s)
}

fn save(profile: &Path, s: &WinState) {
    let p = path(profile);
    let tmp = p.with_extension("json.tmp");
    if std::fs::write(&tmp, serde_json::to_vec_pretty(s).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, &p);
    }
}

/// Lleva `r` (x, y, ancho, alto) dentro de `work` si no se solapa lo bastante con él: lo encoge para que quepa y lo
/// mueve lo justo. Con al menos 100×50 px visibles en el monitor, se deja donde está.
pub fn fit(r: [i32; 4], work: [i32; 4]) -> [i32; 4] {
    let [x, y, w, h] = r;
    let [wx, wy, ww, wh] = work;
    let ix = (x + w).min(wx + ww) - x.max(wx);
    let iy = (y + h).min(wy + wh) - y.max(wy);
    if ix >= 100.min(w) && iy >= 50.min(h) && y >= wy - 8 {
        return r;
    }
    let w = w.min(ww);
    let h = h.min(wh);
    let x = x.clamp(wx, wx + ww - w);
    let y = y.clamp(wy, wy + wh - h);
    [x, y, w, h]
}

/// Área de trabajo del monitor más cercano a `r`.
fn work_area_near(r: [i32; 4]) -> Option<[i32; 4]> {
    let rect = RECT { left: r[0], top: r[1], right: r[0] + r[2], bottom: r[1] + r[3] };
    unsafe {
        let m = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(m, &mut mi).as_bool().then(|| {
            // `rcNormalPosition` va en coordenadas de área de trabajo: el origen es la esquina del área de trabajo
            // del monitor principal. Basta con el tamaño y la posición relativa del área de este monitor.
            let w = mi.rcWork;
            let m = mi.rcMonitor;
            let _ = m;
            [w.left, w.top, w.right - w.left, w.bottom - w.top]
        })
    }
}

/// ¿Se arranca con posición o tamaño forzados (pruebas: `SURF_POS`/`SURF_SIZE`)? Entonces no se restaura ni se guarda.
pub fn forced() -> bool {
    std::env::var_os("SURF_POS").is_some() || std::env::var_os("SURF_SIZE").is_some()
}

/// Tamaño con el que crear la ventana (antes de colocarla en el primer fotograma).
pub fn initial_size(profile: &Path) -> Option<[f32; 2]> {
    if forced() {
        return None;
    }
    let s = load(profile)?;
    (s.inner_w >= 300.0 && s.inner_h >= 200.0).then_some([s.inner_w, s.inner_h])
}

pub struct Tracker {
    profile: PathBuf,
    last: Option<(egui::Rect, bool, bool)>,
    dirty: Option<Instant>,
    inner: Option<egui::Vec2>,
    enabled: bool,
}

impl Tracker {
    pub fn new(profile: &Path) -> Self {
        Self { profile: profile.to_owned(), last: None, dirty: None, inner: None, enabled: !forced() }
    }

    /// Primer fotograma: coloca la ventana (oculta todavía) donde estaba.
    pub fn restore(&mut self, hwnd: HWND, ctx: &egui::Context) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let s = load(&self.profile)?;
        let r = fit([s.x, s.y, s.width, s.height], work_area_near([s.x, s.y, s.width, s.height])?);
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        unsafe {
            GetWindowPlacement(hwnd, &mut wp).ok()?;
            wp.rcNormalPosition = RECT { left: r[0], top: r[1], right: r[0] + r[2], bottom: r[1] + r[3] };
            // Oculta: eframe la enseña después del primer fotograma.
            wp.showCmd = SW_HIDE.0 as u32;
            SetWindowPlacement(hwnd, &wp).ok()?;
        }
        if s.maximized {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
        Some(format!("ventana: restaurada {}×{} en ({}, {}){}", r[2], r[3], r[0], r[1], if s.maximized { ", maximizada" } else { "" }))
    }

    /// Cada fotograma: si la ventana se movió o cambió de tamaño, se guarda 500 ms después.
    pub fn track(&mut self, hwnd: HWND, ctx: &egui::Context) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let (outer, inner, maxed, full) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.maximized.unwrap_or(false), v.fullscreen.unwrap_or(false))
        });
        let now = (outer.unwrap_or(egui::Rect::NOTHING), maxed, full);
        if self.last != Some(now) {
            if self.last.is_some() {
                self.dirty = Some(Instant::now());
            }
            self.last = Some(now);
            if !maxed && !full {
                self.inner = inner.map(|r| r.size());
            }
        }
        if let Some(t) = self.dirty {
            let wait = Duration::from_millis(500);
            if t.elapsed() >= wait {
                self.dirty = None;
                if !full {
                    return self.save_now(hwnd);
                }
            } else {
                ctx.request_repaint_after(wait - t.elapsed());
            }
        }
        None
    }

    pub fn save_now(&mut self, hwnd: HWND) -> Option<String> {
        if !self.enabled || self.last.is_some_and(|l| l.2) {
            return None;
        }
        let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        unsafe { GetWindowPlacement(hwnd, &mut wp).ok()? };
        let r = wp.rcNormalPosition;
        // Cerrada estando minimizada: vale cómo volvería a verse.
        let minimized = wp.showCmd == SW_SHOWMINIMIZED.0 as u32;
        let maximized = (minimized && wp.flags.contains(WPF_RESTORETOMAXIMIZED)) || wp.showCmd == SW_SHOWMAXIMIZED.0 as u32 || unsafe { IsZoomed(hwnd).as_bool() };
        let old = load(&self.profile);
        let inner = self.inner.or_else(|| old.map(|o| egui::vec2(o.inner_w, o.inner_h))).unwrap_or_default();
        let s = WinState { x: r.left, y: r.top, width: r.right - r.left, height: r.bottom - r.top, maximized, inner_w: inner.x, inner_h: inner.y };
        if s.width < 200 || s.height < 150 || old == Some(s) {
            return None;
        }
        save(&self.profile, &s);
        Some(format!("ventana: guardada {}×{} en ({}, {}){}", s.width, s.height, s.x, s.y, if maximized { ", maximizada" } else { "" }))
    }
}
