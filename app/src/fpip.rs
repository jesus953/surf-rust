//! Reproductor flotante de Surf Rust: la «imagen dentro de imagen» con el estilo de Surf (de momento solo YouTube).
//! La de Chromium no deja cambiar sus controles, y su PiP «de documento» abre en WebView2 una ventana normal. Aquí, al
//! pedirse PiP en la página (`assets/fpip.js`: botón de la web o «Imagen en imagen automática»), la app saca el
//! webview de esa pestaña a una ventanita propia (siempre encima, sin barra de tareas, esquinas de Windows 11) sin
//! recargarlo; la página deja a la vista solo el vídeo con su barra tipo nube. Al cerrar o «volver a la pestaña», el
//! webview vuelve a la ventana principal tal cual (el vídeo no se corta).
use std::time::Duration;

use eframe::egui;
use egui::{pos2, vec2, Color32, Pos2, Vec2, ViewportBuilder, ViewportCommand, ViewportId};

use crate::web::TabId;
use crate::App;

/// Tamaño de partida (puntos) y margen con el borde de la pantalla.
const START: Vec2 = vec2(480.0, 270.0);
const MARGIN: f32 = 24.0;

pub struct Float {
    pub tab: TabId,
    serial: u64,
    /// Ventana ya encontrada, con el webview dentro.
    hwnd: Option<isize>,
    /// Tamaño del área cliente con el que se colocó el webview (píxeles).
    placed: [i32; 2],
    pos: Pos2,
    size: Vec2,
    close: bool,
    /// Moviendo o redimensionando a mano mientras el botón izquierdo siga pulsado: (esquina o `None` = mover,
    /// cursor y rectángulo de la ventana al empezar, en píxeles). La orden de Windows para arrastrar no sirve: el
    /// clic lo tiene el webview, que es de otro proceso.
    grab: Option<(Option<&'static str>, [i32; 2], [i32; 4])>,
}

#[derive(Default)]
pub struct State {
    pub cur: Option<Float>,
    serial: u64,
    /// Dónde y de qué tamaño se dejó la última (para la siguiente).
    last: Option<(Pos2, Vec2)>,
}

impl State {
    /// Pestaña que está en la ventana flotante (la principal no la coloca ni la oculta).
    pub fn tab(&self) -> Option<TabId> {
        self.cur.as_ref().map(|f| f.tab)
    }
}

fn title(serial: u64) -> String {
    format!("Surf Rust - video {serial}")
}

impl App {
    /// Mensaje de la página (`surf-fpip:…`).
    pub(crate) fn fpip_event(&mut self, ctx: &egui::Context, tab: TabId, msg: &str) {
        let mine = self.fpip.tab() == Some(tab);
        match msg {
            "open" => {
                if mine {
                    return;
                }
                if self.fpip.cur.is_some() {
                    self.fpip_close(ctx, false);
                }
                let (pos, size) = self.fpip.last.unwrap_or_else(|| {
                    let work = crate::plumb::work_area_pts(self.main_hwnd, ctx.pixels_per_point()).unwrap_or(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1040.0)));
                    (pos2(work.right() - MARGIN - START.x, work.bottom() - MARGIN - START.y), START)
                });
                self.fpip.serial += 1;
                self.fpip.cur = Some(Float { tab, serial: self.fpip.serial, hwnd: None, placed: [0, 0], pos, size, close: false, grab: None });
                self.mark("vídeo flotante: abierto");
                ctx.request_repaint();
            }
            "close" if mine => self.fpip_close(ctx, false),
            "back" if mine => self.fpip_close(ctx, true),
            "drag" if mine => self.fpip_grab(ctx, None),
            m if mine && m.starts_with("size:") => {
                let dir = match &m[5..] {
                    "nw" => "nw",
                    "ne" => "ne",
                    "sw" => "sw",
                    _ => "se",
                };
                self.fpip_grab(ctx, Some(dir));
            }
            _ => {}
        }
    }

    /// Cada pasada (desde `logic`: también con la ventana principal minimizada).
    pub(crate) fn fpip_frame(&mut self, ctx: &egui::Context) {
        let Some(f) = self.fpip.cur.as_mut() else { return };
        // La pestaña ya no existe o perdió su webview (cerrada, caída): se acabó.
        if !self.tabs.iter().any(|t| t.id == f.tab && t.web.is_some()) {
            self.fpip.cur = None;
            return;
        }
        let vid = ViewportId::from_hash_of(("surf-fpip", f.serial));
        let builder = ViewportBuilder::default()
            .with_title(title(f.serial))
            .with_decorations(false)
            .with_resizable(true)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_min_inner_size([200.0, 112.0])
            .with_inner_size(f.size)
            .with_position(f.pos);
        let mut close = false;
        ctx.show_viewport_immediate(vid, builder, |ui, _| {
            ui.painter().rect_filled(ui.ctx().content_rect(), 0.0, Color32::BLACK);
            if ui.input(|i| i.viewport().close_requested()) {
                close = true;
            }
        });
        if close || f.close {
            self.fpip_close(ctx, false);
            return;
        }
        let ppp = ctx.pixels_per_point();
        let f = self.fpip.cur.as_mut().expect("sigue abierto");
        if f.hwnd.is_none() {
            if let Some(h) = find_window(&title(f.serial)) {
                f.hwnd = Some(h);
                style_window(h);
                if let Some(w) = self.tabs.iter().find(|t| t.id == f.tab).and_then(|t| t.web.as_ref()) {
                    let _ = wry::WebViewExtWindows::reparent(&w.view, h);
                    let _ = w.view.evaluate_script("window.__surfFpipOn && window.__surfFpipOn(true)");
                }
                self.placed = None;
            }
        }
        if let (Some(h), Some(w)) = (f.hwnd, self.tabs.iter().find(|t| t.id == f.tab).and_then(|t| t.web.as_ref())) {
            let [cw, ch] = client_size(h);
            if [cw, ch] != f.placed && cw > 0 && ch > 0 {
                f.placed = [cw, ch];
                w.place(0, 0, cw, ch);
                crate::win::set_region(w.hwnd, cw, ch, (8.0 * ppp).round() as i32, &[]);
                w.show(true);
            }
        }
        // Arrastre o redimensionado en curso: la ventana sigue al ratón hasta soltar el botón.
        if let (Some((dir, c0, r0)), Some(h)) = (f.grab, f.hwnd) {
            if !left_down() {
                f.grab = None;
            } else if let Some([cx, cy]) = cursor() {
                let (dx, dy) = (cx - c0[0], cy - c0[1]);
                let (min_w, min_h) = ((200.0 * ppp) as i32, (112.0 * ppp) as i32);
                let [mut x, mut y, mut w, mut hh] = r0;
                match dir {
                    None => {
                        x += dx;
                        y += dy;
                    }
                    Some(d) => {
                        if d.contains('e') {
                            w = (r0[2] + dx).max(min_w);
                        }
                        if d.contains('s') {
                            hh = (r0[3] + dy).max(min_h);
                        }
                        if d.contains('w') {
                            w = (r0[2] - dx).max(min_w);
                            x = r0[0] + r0[2] - w;
                        }
                        if d.contains('n') {
                            hh = (r0[3] - dy).max(min_h);
                            y = r0[1] + r0[3] - hh;
                        }
                    }
                }
                set_window_rect(h, [x, y, w, hh]);
            }
            ctx.request_repaint();
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(300));
    }

    /// Empieza a mover (`None`) o a redimensionar por una esquina la ventana flotante.
    fn fpip_grab(&mut self, ctx: &egui::Context, dir: Option<&'static str>) {
        let Some(f) = self.fpip.cur.as_mut() else { return };
        let (Some(h), Some(c)) = (f.hwnd, cursor()) else { return };
        if let Some(r) = window_rect_px(h) {
            f.grab = Some((dir, c, r));
            ctx.request_repaint();
        }
    }

    /// Devuelve el webview a la ventana principal; con `back`, además se va a esa pestaña.
    pub(crate) fn fpip_close(&mut self, ctx: &egui::Context, back: bool) {
        let Some(f) = self.fpip.cur.take() else { return };
        if let Some(h) = f.hwnd {
            if let Some((pos, size)) = window_rect_pts(h, ctx.pixels_per_point()) {
                self.fpip.last = Some((pos, size));
            }
        }
        if let Some(w) = self.tabs.iter().find(|t| t.id == f.tab).and_then(|t| t.web.as_ref()) {
            let _ = w.view.evaluate_script("window.__surfFpipOn && window.__surfFpipOn(false)");
            if let Some(main) = self.main_hwnd {
                let _ = wry::WebViewExtWindows::reparent(&w.view, main.0 as isize);
            }
            w.show(false);
        }
        self.placed = None;
        if back {
            if let Some(i) = self.tab_index(f.tab) {
                self.activate(i);
            }
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
            if let Some(h) = self.main_hwnd {
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(h);
                }
            }
        }
        self.mark(if back { "vídeo flotante: vuelve a su pestaña" } else { "vídeo flotante: cerrado" });
        ctx.request_repaint();
    }

    /// En la zona de la página, si la pestaña activa está en la ventana flotante: aviso y botón para traerla.
    pub(crate) fn fpip_placeholder(&mut self, ui: &mut egui::Ui, web: egui::Rect) {
        let p = ui.painter();
        p.rect_filled(web, 0.0, Color32::from_rgb(14, 16, 22));
        let fg = Color32::from_rgb(235, 238, 245);
        p.text(web.center() - vec2(0.0, 18.0), egui::Align2::CENTER_CENTER, crate::i18n::tr("Este vídeo se está viendo en la ventana flotante"), crate::theme::ui(15.0, 500), fg);
        let b = egui::Rect::from_center_size(web.center() + vec2(0.0, 22.0), vec2(180.0, 34.0));
        let r = ui.interact(b, ui.scope_id().with("fpip-back"), egui::Sense::click());
        p.rect_filled(b, 10.0, if r.hovered() { Color32::from_rgb(255, 214, 51) } else { Color32::from_rgb(255, 199, 0) });
        p.text(b.center(), egui::Align2::CENTER_CENTER, crate::i18n::tr("Traer el vídeo aquí"), crate::theme::ui(13.5, 600), Color32::from_rgb(28, 35, 51));
        if r.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if r.clicked() {
            let ctx = ui.ctx().clone();
            self.fpip_close(&ctx, true);
        }
    }
}

fn find_window(title: &str) -> Option<isize> {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    let h = unsafe { FindWindowW(None, &HSTRING::from(title)) }.ok()?;
    (!h.is_invalid()).then_some(h.0 as isize)
}

/// Sin botón en la barra de tareas y con las esquinas redondeadas de Windows 11.
fn style_window(h: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW};
    let h = HWND(h as *mut _);
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize));
    }
    crate::win::round_window(h);
}

fn client_size(h: isize) -> [i32; 2] {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    let mut r = RECT::default();
    if unsafe { GetClientRect(HWND(h as *mut _), &mut r) }.is_err() {
        return [0, 0];
    }
    [r.right - r.left, r.bottom - r.top]
}

fn window_rect_pts(h: isize, ppp: f32) -> Option<(Pos2, Vec2)> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let mut r = RECT::default();
    unsafe { GetWindowRect(HWND(h as *mut _), &mut r) }.ok()?;
    Some((pos2(r.left as f32 / ppp, r.top as f32 / ppp), vec2((r.right - r.left) as f32 / ppp, (r.bottom - r.top) as f32 / ppp)))
}

fn window_rect_px(h: isize) -> Option<[i32; 4]> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let mut r = RECT::default();
    unsafe { GetWindowRect(HWND(h as *mut _), &mut r) }.ok()?;
    Some([r.left, r.top, r.right - r.left, r.bottom - r.top])
}

fn set_window_rect(h: isize, [x, y, w, hh]: [i32; 4]) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};
    unsafe {
        let _ = SetWindowPos(HWND(h as *mut _), None, x, y, w, hh, SWP_NOACTIVATE | SWP_NOZORDER);
    }
}

fn cursor() -> Option<[i32; 2]> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some([p.x, p.y])
}

fn left_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    (unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } as u16 & 0x8000) != 0
}
