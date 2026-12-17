//! Mininavegador de Surf (spec 27, `21v-mini-browser`): una página flotante sobre el área de la página, con telón
//! `rgba(0,0,0,.4)`, márgenes de 28 px a los lados, cabecera blanca de 36 px (favicon, título, host · atrás, adelante,
//! recargar | abrir en pestaña nueva, guardar en el contexto, cerrar) y debajo su propio webview.
//!
//! Se abre con «Abrir en el mininavegador» del menú del enlace, Mayús+clic en un enlace de la página o en una tarjeta
//! (escritorio, Mis cosas). «Abrir en pestaña nueva» convierte el mininavegador en una pestaña: el MISMO webview pasa a
//! la lista (conserva la página, el historial y el desplazamiento). Escape, Ctrl+W o «Cerrar» lo cierran.
//!
//! Capas: el webview del mininavegador es otra ventana hija, encima de la de la página. El telón no se puede pintar
//! sobre la página (es otra ventana): al abrir se pide una foto de la página (`CapturePreview`) y, cuando llega, la
//! página se oculta y en su sitio se pinta la foto oscurecida. Hasta entonces la página sigue a la vista y el marco
//! del mininavegador le abre un hueco (`App::overlays`).
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{pos2, vec2, Align2, Color32, Rect, Sense};
use webview2_com::Microsoft::Web::WebView2::Win32::*;

use crate::i18n::tr;
use crate::theme::ui as uifont;
use crate::web::{TabId, WebEvent, WebTab};
use crate::{ellipsize, App};

const HEADER_H: f32 = 36.0;
const RADIUS: f32 = 12.0;
const SIDE: f32 = 28.0;
/// Margen vertical medido en 21v (81.3 − 42.5 arriba y lo mismo abajo).
const VERT: f32 = 38.8;

pub struct View {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub favicon: Option<egui::TextureHandle>,
    pub can_back: bool,
    pub can_forward: bool,
    pub loading: bool,
    pub web: Option<WebTab>,
    /// Foto de la página de debajo (para el telón) y su llegada.
    snapshot: Option<egui::TextureHandle>,
    snap: Rc<RefCell<Option<Vec<u8>>>>,
    snap_until: Option<Instant>,
    opened: Instant,
    placed: Option<([i32; 4], Vec<[i32; 5]>)>,
    raised: bool,
    focus: bool,
}

#[derive(Default)]
pub struct Mini {
    pub view: Option<View>,
    /// Para despertar la interfaz desde los manejadores COM (se pone en cada fotograma).
    pub repaint: Option<egui::Context>,
    /// Dirección que se abrirá en cuanto el motor pueda crear otro webview.
    pub later: Option<String>,
    /// Caja del marco en este fotograma (para el hueco en la página).
    frame: Option<Rect>,
}

impl Mini {
    pub fn is_open(&self) -> bool {
        self.view.is_some()
    }
    /// Su webview y la caja donde se ve (para el menú de clic derecho).
    pub fn web(&self, id: TabId) -> Option<&WebTab> {
        self.view.as_ref().filter(|v| v.id == id).and_then(|v| v.web.as_ref())
    }
    pub fn body(&self) -> Option<Rect> {
        self.frame.map(|f| Rect::from_min_max(pos2(f.left(), f.top() + HEADER_H), f.max))
    }
    pub fn id(&self) -> Option<TabId> {
        self.view.as_ref().map(|v| v.id)
    }
}

/// Ventana principal como padre del webview (los webviews de la aplicación son hijos de la ventana de egui).
struct Parent(windows::Win32::Foundation::HWND);

impl raw_window_handle::HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let h = std::num::NonZeroIsize::new(self.0 .0 as isize).ok_or(raw_window_handle::HandleError::Unavailable)?;
        let raw = raw_window_handle::RawWindowHandle::Win32(raw_window_handle::Win32WindowHandle::new(h));
        // SAFETY: la ventana principal vive mientras vive la aplicación (y con ella este webview).
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) })
    }
}

/// Pide una foto PNG de la página (`ICoreWebView2::CapturePreview`); llega a `slot` en el hilo de la interfaz.
/// También la usa el cajón de Mis cosas (`stuff::backdrop`) para dejar la página a la vista detrás del telón.
pub(crate) fn capture(web: &WebTab, slot: Rc<RefCell<Option<Vec<u8>>>>, repaint: egui::Context) -> windows::core::Result<()> {
    capture_core(&web.core(), slot, repaint)
}

/// Como `capture`, para cualquier webview (también el editor del bloc de notas).
pub(crate) fn capture_core(core: &ICoreWebView2, slot: Rc<RefCell<Option<Vec<u8>>>>, repaint: egui::Context) -> windows::core::Result<()> {
    use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    unsafe {
        let stream = CreateStreamOnHGlobal(windows::Win32::Foundation::HGLOBAL::default(), true)?;
        let s2 = stream.clone();
        core.CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
            &stream,
            &webview2_com::CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                if hr.is_ok() {
                    if let Ok(hg) = GetHGlobalFromStream(&s2) {
                        let n = GlobalSize(hg);
                        let p = GlobalLock(hg) as *const u8;
                        if !p.is_null() && n > 0 {
                            *slot.borrow_mut() = Some(std::slice::from_raw_parts(p, n).to_vec());
                        }
                        let _ = GlobalUnlock(hg);
                    }
                }
                repaint.request_repaint();
                Ok(())
            })),
        )
    }
}

/// Host sin `www.` (lo que enseña la cabecera).
fn host_of(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_owned())).unwrap_or_default()
}

impl App {
    /// Abre `url` en el mininavegador (si ya está abierto, navega en él).
    pub(crate) fn mini_open(&mut self, url: &str) {
        if let Some(v) = &mut self.mini.view {
            v.url = url.to_owned();
            if let Some(w) = &v.web {
                w.navigate(url);
                w.focus();
            }
            return;
        }
        let Some(h) = self.main_hwnd else { return };
        // Justo detrás de otro webview el motor se atasca (`webguard::GAP`): se abre en cuanto se pueda.
        if let Some(wait) = crate::webguard::rest() {
            self.mini.later = Some(url.to_owned());
            if let Some(c) = &self.mini.repaint {
                c.request_repaint_after(wait);
            }
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let web = match self.web.create(&Parent(h), id, url) {
            Ok(w) => {
                w.show(false);
                Some(w)
            }
            Err(e) => {
                self.mark(&format!("mininavegador: no se pudo crear el webview ({e})"));
                return;
            }
        };
        self.close_bar();
        let snap = Rc::new(RefCell::new(None));
        let mut snap_until = None;
        let page = self.tabs.get(self.active).filter(|_| !self.desk.visible()).and_then(|t| t.web.as_ref());
        if let (Some(w), Some(c)) = (page, self.mini.repaint.clone()) {
            if capture(w, snap.clone(), c).is_ok() {
                snap_until = Some(Instant::now() + Duration::from_millis(1500));
            }
        }
        self.kit.menu = None;
        self.kit.dropdown = None;
        self.mini.view = Some(View {
            id,
            url: url.to_owned(),
            title: String::new(),
            favicon: None,
            can_back: false,
            can_forward: false,
            loading: true,
            web,
            snapshot: None,
            snap,
            snap_until,
            opened: Instant::now(),
            placed: None,
            raised: false,
            focus: true,
        });
        self.mark("mininavegador abierto");
    }


    /// Cierra el mininavegador (y devuelve el teclado a la página).
    pub(crate) fn mini_close(&mut self) -> bool {
        let Some(v) = self.mini.view.take() else { return false };
        drop(v);
        self.mini.frame = None;
        self.placed = None;
        if let Some(w) = self.active_web().filter(|_| !self.desk.visible()) {
            w.focus();
        }
        true
    }

    /// «Abrir en pestaña nueva»: el webview del mininavegador pasa a ser una pestaña activa (al final, como Surf).
    pub(crate) fn mini_promote(&mut self) {
        let Some(mut v) = self.mini.view.take() else { return };
        self.mini.frame = None;
        let mut t = crate::state::Tab::new(v.id, &v.url);
        t.title = v.title.clone();
        t.favicon = v.favicon.take();
        t.can_back = v.can_back;
        t.can_forward = v.can_forward;
        t.loading = v.loading;
        t.web = v.web.take();
        if let Some(w) = &t.web {
            // La región del mininavegador (sin esquinas de arriba) no vale para la pestaña: se rehace al colocarla.
            crate::win::set_region(w.hwnd, 1, 1, 0, &[]);
        }
        self.life.history.seed(t.id, &t.url);
        self.tabs.push(t);
        self.activate(self.tabs.len() - 1);
        self.touch_session();
    }

    /// Eventos del webview del mininavegador. Devuelve `true` si el evento era suyo.
    pub(crate) fn mini_event(&mut self, ev: &WebEvent, ctx: &egui::Context) -> bool {
        let Some(mid) = self.mini.id() else { return false };
        let v = self.mini.view.as_mut().expect("abierto");
        match ev {
            WebEvent::Title(id, t) if *id == mid => v.title = t.clone(),
            WebEvent::Url(id, u) if *id == mid => {
                if u != "about:blank" {
                    v.url = u.clone();
                }
            }
            WebEvent::LoadStart(id) if *id == mid => v.loading = true,
            WebEvent::LoadEnd(id) if *id == mid => v.loading = false,
            WebEvent::History(id, b, f) if *id == mid => {
                v.can_back = *b;
                v.can_forward = *f;
            }
            WebEvent::Favicon(id, png, _) if *id == mid => v.favicon = crate::favicon_texture(ctx, *id, png),
            WebEvent::Key(id, 0x1B, false, false, false) if *id == mid => {
                self.mini_close();
            }
            // Ctrl+W dentro del mininavegador lo cierra (orden de Surf: flotante, escritorio, mininavegador, pestaña).
            WebEvent::Key(id, 0x57, true, false, false) if *id == mid => {
                self.mini_close();
            }
            WebEvent::NewTab(id, url) if *id == mid => {
                let url = url.clone();
                self.new_tab(&url, true);
                self.mini_close();
            }
            WebEvent::Focus(id) if *id == mid => {
                self.kit_web_focus();
            }
            _ => return false,
        }
        true
    }

    /// ¿Está la foto de la página a la vista (y por tanto la página oculta)?
    pub(crate) fn mini_covers_page(&self) -> bool {
        self.mini.view.as_ref().is_some_and(|v| v.snapshot.is_some())
    }

    /// Pinta el telón, la foto de la página, el marco y la cabecera, y pone el webview en su sitio. `web` = caja de
    /// la página. Llamar después de pintar la interfaz y antes de los flotantes del kit.
    pub(crate) fn mini_show(&mut self, ctx: &egui::Context, web: Rect) {
        if let Some(u) = self.mini.later.take() {
            self.mini_open(&u);
        }
        let Some(v) = self.mini.view.as_mut() else { return };
        // Foto de la página: cuando llega, sustituye a la página.
        if let Some(png) = v.snap.borrow_mut().take() {
            if let Ok(img) = image::load_from_memory(&png) {
                let img = img.to_rgba8();
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
                v.snapshot = Some(ctx.load_texture("mini-snapshot", ci, egui::TextureOptions::LINEAR));
                self.placed = None;
            }
            v.snap_until = None;
        }
        if v.snap_until.is_some_and(|t| t < Instant::now()) {
            v.snap_until = None;
        } else if v.snap_until.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        let t = ctx.animate_bool_with_time(egui::Id::unique(("surf-mini-in", v.id)), v.opened.elapsed() > Duration::from_millis(1), 0.24);
        let w = (web.width() - 2.0 * SIDE).min(2304.0);
        let frame = Rect::from_min_size(pos2(web.center().x - w / 2.0, web.top() + VERT), vec2(w, (web.height() - 2.0 * VERT).max(HEADER_H + 40.0)));
        let header = Rect::from_min_size(frame.min, vec2(frame.width(), HEADER_H));
        let body = Rect::from_min_max(pos2(frame.left(), header.bottom()), frame.max);
        self.mini.frame = Some(frame);
        let title = v.title.clone();
        let url = v.url.clone();
        let (can_b, can_f) = (v.can_back, v.can_forward);
        let fav = v.favicon.clone();
        let snapshot = v.snapshot.clone();
        let id = v.id;
        let mut act: Option<&'static str> = None;
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.kit.menu.is_none() && self.kit.dropdown.is_none() && self.bar.is_none();
        let mut save_anchor: Option<Rect> = None;
        egui::Area::new(egui::Id::unique("surf-mini")).order(egui::Order::Middle).fixed_pos(web.min).constrain(false).show(ctx, |ui| {
            ui.set_clip_rect(web);
            ui.allocate_rect(web, Sense::hover());
            let p = ui.painter().clone();
            // Telón (la foto de la página oscurecida; sin foto, solo sobre lo que no es página).
            if let Some(s) = &snapshot {
                p.add(egui::epaint::RectShape::filled(web, crate::theme::WEB_RADIUS, Color32::WHITE).with_texture(s.id(), crate::UV));
            }
            p.rect_filled(web, crate::theme::WEB_RADIUS, Color32::from_black_alpha((102.0 * t) as u8));
            // Clic en el telón: no hace nada (como en la captura: solo «Cerrar» cierra).
            let _ = ui.interact(web, ui.scope_id().with("mini-backdrop"), Sense::click());
            // Marco: cabecera blanca con las esquinas de arriba redondeadas y el cuerpo negro debajo.
            let hdr_fill = Color32::WHITE;
            p.rect_filled(frame, RADIUS, Color32::BLACK);
            p.add(egui::epaint::RectShape::filled(header.with_max_y(header.bottom() + RADIUS), egui::CornerRadius { nw: RADIUS as u8, ne: RADIUS as u8, sw: 0, se: 0 }, hdr_fill));
            p.line_segment([pos2(header.left(), header.bottom() - 0.5), pos2(header.right(), header.bottom() - 0.5)], egui::Stroke::new(1.0, Color32::from_rgb(224, 224, 224)));
            // Izquierda: favicon, título y host.
            let fr = Rect::from_min_size(pos2(header.left() + 14.0, header.center().y - 8.0), vec2(16.0, 16.0));
            match &fav {
                Some(tex) => {
                    p.add(egui::epaint::RectShape::filled(fr, 2.0, Color32::WHITE).with_texture(tex.id(), crate::UV));
                }
                None => self.icons.paint(&p, "tabler-world", fr, Color32::from_rgb(31, 41, 55)),
            }
            let fg = Color32::from_rgb(31, 41, 55);
            let tg = ellipsize(&p, if title.is_empty() { &url } else { &title }, uifont(14.0, 500), fg.gamma_multiply(0.75), 600.0);
            let tx = fr.right() + 7.0;
            let tw = tg.size().x;
            p.galley(pos2(tx, header.center().y - tg.size().y / 2.0), tg, fg.gamma_multiply(0.75));
            p.text(pos2(tx + tw + 10.5, header.center().y), Align2::LEFT_CENTER, host_of(&url), uifont(14.0, 400), fg.gamma_multiply(0.5));
            // Derecha: atrás, adelante, recargar | abrir en pestaña, guardar, cerrar.
            let r = header.right();
            let btn = |x: f32, s: f32| Rect::from_center_size(pos2(r - x, header.center().y), vec2(s, s));
            let buttons: [(&'static str, &'static str, f32, bool, &'static str); 6] = [
                ("back", "nav-back", 218.0, can_b, "Volver"),
                ("fwd", "nav-forward", 186.0, can_f, "Avanzar"),
                ("reload", "nav-reload", 154.0, true, ""),
                ("tab", "tabler-arrows-diagonal", 85.0, true, "Abrir en pestaña nueva"),
                ("save", "tabler-plant-2", 54.0, true, ""),
                ("close", "window-close", 23.0, true, "Cerrar"),
            ];
            for (key, icon, x, enabled, tip) in buttons {
                let br = btn(x, 25.0);
                let resp = ui.interact(br, ui.scope_id().with(("mini-btn", key)), if enabled { Sense::click() } else { Sense::hover() });
                if enabled && resp.hovered() {
                    p.rect_filled(br, 7.0, Color32::from_black_alpha(14));
                }
                let k = ui.ctx().animate_bool_with_time(resp.id.with("h"), enabled && resp.hovered(), 0.2);
                let dx = match key {
                    "back" => -4.0 * k,
                    "fwd" => 4.0 * k,
                    _ => 0.0,
                };
                let size = if key == "save" { 16.0 } else { 18.0 };
                let ir = Rect::from_center_size(br.center() + vec2(dx, 0.0), vec2(size, size));
                self.icons.paint(&p, icon, ir, fg.gamma_multiply(if enabled { 1.0 } else { 0.25 }));
                if !tip.is_empty() {
                    self.kit.tips.offer(crate::kit::tooltip::Kind::Css, resp.id, br, resp.hovered(), false, tr(tip));
                }
                if resp.clicked() {
                    act = Some(key);
                    if key == "save" {
                        save_anchor = Some(br);
                    }
                }
            }
            let sep = Rect::from_center_size(pos2(r - 120.5 + 1.0, header.center().y), vec2(2.0, 17.5));
            p.rect_filled(sep, 1.0, Color32::from_rgba_unmultiplied(12, 74, 110, 51));
            // Cuerpo: el webview.
            egui::EmbeddedView::new(egui::Id::unique(("surf-mini-view", id))).above().show_in(ui, body);
        });
        if snapshot.is_none() {
            self.overlays.push((frame, RADIUS));
            // Esquinas de arriba (cabecera blanca) suavizadas encima de la página; las de abajo son del webview.
            crate::render::shadow::add(&[], &[crate::render::shadow::Edge { rect: frame, radius: RADIUS, color: Color32::WHITE, bottom: Some(Color32::TRANSPARENT) }], &[]);
        }
        if esc {
            act = Some("close");
        }
        match act {
            Some("back") => {
                if let Some(w) = self.mini.view.as_ref().and_then(|v| v.web.as_ref()) {
                    w.back();
                }
            }
            Some("fwd") => {
                if let Some(w) = self.mini.view.as_ref().and_then(|v| v.web.as_ref()) {
                    w.forward();
                }
            }
            Some("reload") => {
                if let Some(w) = self.mini.view.as_ref().and_then(|v| v.web.as_ref()) {
                    w.reload();
                }
            }
            Some("tab") => self.mini_promote(),
            Some("save") => {
                // La planta de Surf abre «guardar en el contexto»: aquí, el submenú de contextos.
                let mut items = vec![crate::kit::context_menu::Item::action("mini.save", "ctx-save", tr("Guardar"))];
                let ctxs = self.ctx_menu_items("mini.save-ctx", false);
                if !ctxs.is_empty() {
                    items.push(crate::kit::context_menu::Item::sub("", tr("Guardar enlace en el contexto"), ctxs).search());
                }
                let pos = save_anchor.map(|r| r.left_bottom() + vec2(0.0, 4.0)).unwrap_or(header.right_top());
                self.kit_open_menu(crate::kit::context_menu::ContextMenu::new(pos, items));
            }
            Some("close") => {
                self.mini_close();
            }
            _ => {}
        }
    }

    /// Acciones del menú «guardar» del mininavegador (desde `kit_action`).
    pub(crate) fn mini_action(&mut self, id: &str, arg: u64) -> bool {
        let Some(url) = self.mini.view.as_ref().map(|v| v.url.clone()) else { return id.starts_with("mini.") };
        match id {
            "mini.save" => {
                let _ = self.stuff_save_text(&url, "page-right-click");
            }
            "mini.save-ctx" => {
                self.ctx_page_action("page.save-ctx", arg, &url);
            }
            _ => return false,
        }
        true
    }

    /// Coloca el webview del mininavegador (en `output_hook`).
    pub(crate) fn mini_place(&mut self, ctx: &egui::Context, output: &egui::FullOutput) {
        let ppp = ctx.pixels_per_point();
        let px = |r: &Rect| [(r.left() * ppp).round() as i32, (r.top() * ppp).round() as i32, (r.width() * ppp).round() as i32, (r.height() * ppp).round() as i32];
        let overlays = &self.overlays;
        let Some(v) = self.mini.view.as_mut() else { return };
        let Some(w) = &v.web else { return };
        let view = output.platform_output.embedded_views.iter().find(|e| e.id == egui::Id::unique(("surf-mini-view", v.id)));
        match view {
            Some(e) if e.visible.is_positive() => {
                let r = px(&e.visible);
                let holes: Vec<[i32; 5]> = crate::kit::holes(&e.egui_paint_areas, overlays, e.visible)
                    .iter()
                    .filter(|(h, _)| !h.contains_rect(e.visible))
                    .map(|(h, rad)| {
                        let q = px(h);
                        [q[0] - r[0], q[1] - r[1], q[2], q[3], (rad * ppp).round() as i32]
                    })
                    .collect();
                let same = matches!(&v.placed, Some((pr, ph)) if *pr == r && *ph == holes);
                if !same {
                    w.place(r[0], r[1], r[2], r[3]);
                    set_body_region(w.hwnd, r[2], r[3], (RADIUS * ppp).round() as i32, &holes);
                    v.placed = Some((r, holes));
                }
                w.show(true);
                if !v.raised {
                    v.raised = true;
                    raise(w.hwnd);
                }
                if std::mem::take(&mut v.focus) {
                    w.focus();
                }
            }
            _ => w.show(false),
        }
    }
}

/// Región del cuerpo: esquinas de abajo redondeadas, las de arriba rectas (pegadas a la cabecera), menos los huecos.
fn set_body_region(hwnd: windows::Win32::Foundation::HWND, w: i32, h: i32, radius: i32, holes: &[[i32; 5]]) {
    use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF, RGN_OR};
    unsafe {
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, radius * 2, radius * 2);
        let top = CreateRectRgn(0, 0, w, radius.min(h));
        CombineRgn(Some(rgn), Some(rgn), Some(top), RGN_OR);
        let _ = DeleteObject(top.into());
        for hole in holes {
            let (x, y, hw, hh, r) = (hole[0], hole[1], hole[2], hole[3], hole[4]);
            let hr = if r > 0 { CreateRoundRectRgn(x, y, x + hw + 1, y + hh + 1, r * 2, r * 2) } else { CreateRectRgn(x, y, x + hw, y + hh) };
            CombineRgn(Some(rgn), Some(rgn), Some(hr), RGN_DIFF);
            let _ = DeleteObject(hr.into());
        }
        SetWindowRgn(hwnd, Some(rgn), true);
    }
}

/// Pone el webview encima de sus hermanos (las páginas de las pestañas).
fn raise(hwnd: windows::Win32::Foundation::HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE};
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

impl App {
    /// Mayús+clic en una tarjeta (escritorio, Mis cosas): enlaces por su URL; imágenes y archivos por su fichero.
    /// Las notas no son páginas: devuelve `false` y quien llama las abre como siempre.
    pub(crate) fn mini_open_resource(&mut self, id: &str) -> bool {
        let Some(r) = self.scopes.store().and_then(|s| s.get_resource(id).ok().flatten()) else { return false };
        let url = if r.kind == surf_store::Kind::Note {
            return false;
        } else if r.source_uri.starts_with("http://") || r.source_uri.starts_with("https://") {
            r.source_uri.clone()
        } else if r.path.is_file() {
            format!("file:///{}", r.path.display().to_string().replace('\\', "/"))
        } else {
            return false;
        };
        self.mini_open(&url);
        true
    }
}
