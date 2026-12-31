//! Notificaciones de las webs (API `Notification`, p. ej. «Nuevo correo» de un webmail). WebView2 las pintaba con el
//! cuadro de Edge; aquí las recoge Surf Rust (`NotificationReceived` con `Handled`) y las enseña como tarjetas con el
//! estilo de sus avisos (el degradado y el filo de la barra de comandos), abajo a la derecha de la pantalla en la que
//! está la ventana, encima de todo y sin quitar el foco. Cada una es una ventanita propia (egui no pinta ventanas
//! transparentes: así cada tarjeta lleva las esquinas redondeadas de Windows 11).
//!
//! Como en un navegador: a los 7 s se va (con el ratón encima espera; las que piden `requireInteraction`, no se van),
//! una con la misma etiqueta (`tag`) sustituye a la anterior, como mucho 3 a la vez, suena una brisa suave salvo
//! las silenciosas, y un clic abre Surf Rust en la pestaña que la mandó (la página recibe su `click`).
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke, ViewportBuilder, ViewportCommand, ViewportId};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Notification;
use webview2_com::NotificationCloseRequestedEventHandler;

use super::hook::pwstr;
use super::Ev;
use crate::web::{TabId, WebEvent};
use crate::App;

/// Tarjeta (puntos).
const W: f32 = 360.0;
const H: f32 = 104.0;
const GAP: f32 = 10.0;
const MARGIN: f32 = 16.0;
const LIFE: Duration = Duration::from_secs(7);
const MAX: usize = 3;

pub(super) struct Note {
    id: u64,
    tab: TabId,
    origin: String,
    tag: String,
    title: String,
    body: String,
    sticky: bool,
    favicon: Option<egui::TextureHandle>,
    born: Instant,
    /// Tiempo a la vista sin el ratón encima.
    shown: Duration,
    last: Instant,
    /// Ya se le han puesto las esquinas y el «no activar» a su ventana.
    styled: bool,
    notif: ICoreWebView2Notification,
}

impl App {
    /// Llega una notificación de la pestaña `tab`.
    pub(super) fn plumb_notification(&mut self, tab: TabId, origin: String, notif: ICoreWebView2Notification) {
        let title = pwstr(|s| unsafe { notif.Title(s) });
        let body = pwstr(|s| unsafe { notif.Body(s) });
        let tag = pwstr(|s| unsafe { notif.Tag(s) });
        let mut b = windows::core::BOOL(0);
        let sticky = unsafe { notif.RequiresInteraction(&mut b) }.is_ok() && b.as_bool();
        let mut s = windows::core::BOOL(0);
        let silent = unsafe { notif.IsSilent(&mut s) }.is_ok() && s.as_bool();
        // La misma etiqueta del mismo sitio: sustituye a la que había.
        if !tag.is_empty() {
            if let Some(i) = self.plumb.notes.iter().position(|n| n.tag == tag && n.origin == origin) {
                let old = self.plumb.notes.remove(i);
                let _ = unsafe { old.notif.ReportClosed() };
            }
        }
        while self.plumb.notes.len() >= MAX {
            let old = self.plumb.notes.remove(0);
            let _ = unsafe { old.notif.ReportClosed() };
        }
        self.plumb.next_note += 1;
        let id = self.plumb.next_note;
        // La página la cierra sola (`notification.close()`).
        if let Some(q) = self.plumb.queue.clone() {
            let c = self.plumb.repaint.clone();
            let mut token = 0i64;
            let r = unsafe {
                notif.add_CloseRequested(
                    &NotificationCloseRequestedEventHandler::create(Box::new(move |_, _| {
                        q.borrow_mut().push_back(WebEvent::Plumb(tab, Ev::NotificationClosed(id)));
                        c.request_repaint();
                        Ok(())
                    })),
                    &mut token,
                )
            };
            if let Err(e) = r {
                self.mark(&format!("notificación: sin aviso de cierre ({e})"));
            }
        }
        let _ = unsafe { notif.ReportShown() };
        if !silent {
            sound();
        }
        let now = Instant::now();
        self.plumb.notes.push(Note { id, tab, origin, tag, title, body, sticky, favicon: None, born: now, shown: Duration::ZERO, last: now, styled: false, notif });
        self.mark("notificación de una web: mostrada");
        self.plumb.repaint.request_repaint();
    }

    /// La página cerró la suya.
    pub(super) fn plumb_notification_closed(&mut self, id: u64) {
        self.mark("notificación de una web: la cierra la página");
        self.plumb.notes.retain(|n| n.id != id);
    }

    /// Desde `logic` (también con Surf Rust minimizado, cuando eframe no llama a `ui`): recoge de la cola las
    /// notificaciones y pinta sus tarjetas. Sin esto, con la ventana minimizada no salían hasta volver a ella.
    pub(crate) fn plumb_notes_logic(&mut self, ctx: &egui::Context) {
        if let Some(q) = self.plumb.queue.clone() {
            let pending = std::mem::take(&mut *q.borrow_mut());
            let mut keep = std::collections::VecDeque::with_capacity(pending.len());
            for ev in pending {
                match ev {
                    WebEvent::Plumb(id, Ev::Notification(origin, notif)) => self.plumb_notification(id, origin, notif),
                    WebEvent::Plumb(_, Ev::NotificationClosed(n)) => self.plumb_notification_closed(n),
                    other => keep.push_back(other),
                }
            }
            // Lo demás, en su orden, por delante de lo que haya llegado entretanto.
            let mut q = q.borrow_mut();
            keep.append(&mut q);
            *q = keep;
        }
        self.plumb_notes_show(ctx);
    }

    /// Las tarjetas a la vista (una ventanita cada una).
    fn plumb_notes_show(&mut self, ctx: &egui::Context) {
        if self.plumb.notes.is_empty() {
            return;
        }
        let ppp = ctx.pixels_per_point();
        let work = work_area(self.main_hwnd, ppp).unwrap_or_else(|| Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1040.0)));
        let dark = self.tk.dark;
        let now = Instant::now();
        let mut clicked = None;
        let mut closed = Vec::new();
        let n = self.plumb.notes.len();
        for (k, i) in (0..n).rev().enumerate() {
            // La más nueva abajo; las anteriores, encima.
            let pos = pos2(work.right() - MARGIN - W, work.bottom() - MARGIN - (k as f32 + 1.0) * H - k as f32 * GAP);
            let note = &mut self.plumb.notes[i];
            if note.favicon.is_none() {
                note.favicon = crate::favicon_path(&self.profile, &note.origin).and_then(|f| std::fs::read(f).ok()).and_then(|png| crate::favicon_texture(ctx, note.tab, &png));
            }
            let title = format!("Surf Rust · {}", note.id);
            let builder = ViewportBuilder::default()
                .with_title(title.clone())
                .with_decorations(false)
                .with_resizable(false)
                .with_taskbar(false)
                .with_always_on_top()
                .with_active(false)
                .with_inner_size([W, H])
                .with_position(pos);
            let mut act = None;
            let mut hovered = false;
            ctx.show_viewport_immediate(ViewportId::from_hash_of(("surf-note", note.id)), builder, |ui, _| {
                let (a, h) = paint(ui, note, dark);
                act = a;
                hovered = h;
            });
            if !note.styled {
                note.styled = style_window(&title);
            }
            if !hovered {
                note.shown += now.saturating_duration_since(note.last);
            }
            note.last = now;
            match act {
                Some(Act::Open) => clicked = Some(i),
                Some(Act::Close) => closed.push(i),
                None if !note.sticky && note.shown >= LIFE => closed.push(i),
                None => {}
            }
        }
        if let Some(i) = clicked {
            let note = self.plumb.notes.remove(i);
            unsafe {
                let _ = note.notif.ReportClicked();
                let _ = note.notif.ReportClosed();
            }
            // Surf Rust delante, en la pestaña que la mandó.
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
            if let Some(h) = self.main_hwnd {
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(h);
                }
            }
            if let Some(k) = self.tab_index(note.tab) {
                self.activate(k);
            }
            self.mark("notificación de una web: abierta");
        } else {
            closed.sort_unstable();
            for i in closed.into_iter().rev() {
                let note = self.plumb.notes.remove(i);
                let _ = unsafe { note.notif.ReportClosed() };
            }
        }
        if !self.plumb.notes.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
}

enum Act {
    Open,
    Close,
}

/// Pinta una tarjeta en su ventana. Devuelve lo pulsado y si el ratón está encima.
fn paint(ui: &mut egui::Ui, note: &Note, dark: bool) -> (Option<Act>, bool) {
    let ctx = ui.ctx().clone();
    let full = ctx.content_rect();
    let p = ui.painter().clone();
    let (fg, line) = if dark { (Color32::from_rgb(240, 242, 248), Color32::from_rgba_unmultiplied(188, 191, 215, 51)) } else { (crate::cmdbar::TEXT, crate::cmdbar::LINE) };
    if dark {
        p.rect_filled(full, 0.0, Color32::from_rgb(30, 33, 40));
    } else {
        crate::shapes::vgradient_rounded(&p, full, 0.0, &[(0.0, crate::cmdbar::BG_TOP), (0.28, Color32::from_rgb(0xec, 0xf3, 0xff)), (1.0, crate::cmdbar::BG_BOTTOM)]);
    }
    p.rect_stroke(full, 0.0, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    // Entra en 150 ms.
    let k = (note.born.elapsed().as_secs_f32() / 0.15).clamp(0.0, 1.0);
    if k < 1.0 {
        ctx.request_repaint();
    }
    let mut p = p;
    p.set_opacity(k);
    let card = ui.interact(full, ui.scope_id().with("card"), Sense::click());
    let hovered = card.hovered() || ctx.input(|i| i.pointer.hover_pos()).is_some_and(|q| full.contains(q));
    let pad = 14.0;
    let x = full.left() + pad;
    // Cabecera: favicon + sitio + «ahora»; la ✕ a la derecha.
    let fav = Rect::from_min_size(pos2(x, full.top() + pad), vec2(16.0, 16.0));
    match &note.favicon {
        Some(t) => {
            p.add(egui::epaint::RectShape::filled(fav, 3.0, Color32::WHITE).with_texture(t.id(), crate::UV));
        }
        None => {
            p.circle_filled(fav.center(), 7.0, fg.gamma_multiply(0.25));
        }
    }
    let host = note.origin.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
    let close = Rect::from_min_size(pos2(full.right() - pad - 20.0, full.top() + pad - 2.0), vec2(20.0, 20.0));
    let head_w = close.left() - 8.0 - (fav.right() + 8.0);
    let g = crate::ellipsize(&p, &format!("{host} · {}", crate::i18n::tr("ahora")), crate::theme::ui(12.0, 450), fg.gamma_multiply(0.6), head_w);
    p.galley(pos2(fav.right() + 8.0, fav.center().y - g.size().y / 2.0), g, fg);
    let cr = ui.interact(close, ui.scope_id().with("close"), Sense::click());
    if hovered {
        if cr.hovered() {
            p.rect_filled(close, 6.0, Color32::from_black_alpha(if dark { 60 } else { 18 }));
        }
        let c = close.center();
        let s = 4.0;
        let st = Stroke::new(1.4, fg.gamma_multiply(0.7));
        p.line_segment([c + vec2(-s, -s), c + vec2(s, s)], st);
        p.line_segment([c + vec2(-s, s), c + vec2(s, -s)], st);
    }
    // Título (una línea) y texto (hasta dos).
    let w = full.width() - 2.0 * pad;
    let mut y = fav.bottom() + 8.0;
    if !note.title.is_empty() {
        let g = crate::ellipsize(&p, &note.title, crate::theme::ui(14.5, 600), fg, w);
        p.galley(pos2(x, y), g.clone(), fg);
        y += g.size().y + 3.0;
    }
    if !note.body.is_empty() {
        let mut job = egui::text::LayoutJob::simple(note.body.replace('\n', " "), crate::theme::ui(13.0, 400), fg.gamma_multiply(0.75), w);
        job.wrap.max_rows = 2;
        job.wrap.break_anywhere = false;
        job.wrap.overflow_character = Some('…');
        let g = ctx.fonts_mut(|f| f.layout_job(job));
        p.galley(pos2(x, y), g, fg);
    }
    if hovered {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let act = if cr.clicked() {
        Some(Act::Close)
    } else if card.clicked() {
        Some(Act::Open)
    } else {
        None
    };
    (act, hovered)
}

/// Zona de trabajo (sin la barra de tareas) del monitor de la ventana principal, en puntos.
pub(super) fn work_area(main: Option<windows::Win32::Foundation::HWND>, ppp: f32) -> Option<Rect> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    let h = main?;
    unsafe {
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return None;
        }
        let r = mi.rcWork;
        Some(Rect::from_min_max(pos2(r.left as f32 / ppp, r.top as f32 / ppp), pos2(r.right as f32 / ppp, r.bottom as f32 / ppp)))
    }
}

/// Esquinas redondeadas de Windows 11, sin botón en la barra de tareas y sin quitar el foco al pulsarla.
fn style_window(title: &str) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW};
    unsafe {
        let Ok(h) = FindWindowW(None, &HSTRING::from(title)) else { return false };
        if h.is_invalid() {
            return false;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize);
        crate::win::round_window(h);
        true
    }
}

/// Sonido propio de las notificaciones: una brisa de aire muy suave (`assets/sound/brisa.wav`, sintetizado con
/// `tools/brisa.py`; menos de un segundo, pico a −20 dBFS).
static BRISA: &[u8] = include_bytes!("../../assets/sound/brisa.wav");

fn sound() {
    use windows::core::PCWSTR;
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    // SAFETY: con `SND_MEMORY` el puntero es el WAV entero; es estático, así que sigue vivo mientras suena.
    unsafe {
        let _ = PlaySoundW(PCWSTR(BRISA.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}
