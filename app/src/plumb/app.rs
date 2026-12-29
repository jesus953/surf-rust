//! `impl App` de la fontanería: cómo llegan sus eventos, sus atajos, sus menús y sus flotantes.
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, Rect};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{ExecuteScriptCompletedHandler, FindStartCompletedHandler, StateChangedEventHandler};
use windows::core::{Interface, HSTRING};
use wry::WebViewExtWindows;

use super::downloads::{self, Dest, Download, Mode, State};
use super::hook::{flag, pwstr};
use super::{external, find, menu, native_menu, permissions, prompt, single, zoom, Ask, Ev, PendingMenu, SaveAsWait};
use crate::i18n::{self, Lang};
use crate::kit::context_menu::{ContextMenu, Item};
use crate::kit::toast::ToastKind;
use crate::shortcuts::PageCmd;
use crate::web::{TabId, WebEvent};
use crate::App;

/// Marca de los menús de página en `ContextMenu::target` (para distinguirlos de los de pestaña, que llevan el id).
const MENU_TOKEN: u64 = 0x5EED_0000_0000_0000;

fn tx(es: &str, en: &str) -> String {
    if i18n::lang() == Lang::En {
        en.to_owned()
    } else {
        es.to_owned()
    }
}

/// Lo que hay bajo el ratón.
unsafe fn read_target(args: &ICoreWebView2ContextMenuRequestedEventArgs) -> menu::Target {
    let Ok(t) = args.ContextMenuTarget() else { return Default::default() };
    let mut k = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND::default();
    let _ = t.Kind(&mut k);
    let kind = match k {
        COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE => menu::TargetKind::Image,
        COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_SELECTED_TEXT => menu::TargetKind::Selection,
        COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_AUDIO => menu::TargetKind::Audio,
        COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_VIDEO => menu::TargetKind::Video,
        _ => menu::TargetKind::Page,
    };
    menu::Target {
        kind,
        editable: flag(|b| t.IsEditable(b)),
        page_url: pwstr(|s| t.PageUri(s)),
        link: flag(|b| t.HasLinkUri(b)).then(|| pwstr(|s| t.LinkUri(s))),
        src: flag(|b| t.HasSourceUri(b)).then(|| pwstr(|s| t.SourceUri(s))),
        selection: if flag(|b| t.HasSelection(b)) { pwstr(|s| t.SelectionText(s)) } else { String::new() },
    }
}

/// Órdenes del menú que iba a enseñar WebView2: (nombre, CommandId, activa), submenús incluidos.
unsafe fn read_native(items: &ICoreWebView2ContextMenuItemCollection, out: &mut Vec<(String, i32, bool)>, depth: u32) {
    let mut n = 0u32;
    if items.Count(&mut n).is_err() || depth > 3 {
        return;
    }
    for i in 0..n {
        let Ok(it) = items.GetValueAtIndex(i) else { continue };
        let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND::default();
        let _ = it.Kind(&mut kind);
        if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SUBMENU {
            if let Ok(ch) = it.Children() {
                read_native(&ch, out, depth + 1);
            }
            continue;
        }
        let mut id = -1i32;
        let _ = it.CommandId(&mut id);
        out.push((pwstr(|s| it.Name(s)), id, flag(|b| it.IsEnabled(b))));
    }
}

/// Cuadro «Guardar como» de Windows (en su propio hilo para no anidar bucles de mensajes en el de la interfaz).
fn save_dialog(owner: isize, dir: PathBuf, name: String) -> Option<PathBuf> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Controls::Dialogs::{GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mut buf = vec![0u16; 2048];
    for (i, c) in name.encode_utf16().take(buf.len() - 1).enumerate() {
        buf[i] = c;
    }
    let dir_w = HSTRING::from(dir.as_os_str());
    let (_, ext) = downloads::split_ext(&name);
    let ext_w = HSTRING::from(ext.trim_start_matches('.'));
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(owner as *mut _),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrInitialDir: PCWSTR(dir_w.as_ptr()),
        lpstrDefExt: if ext.is_empty() { PCWSTR::null() } else { PCWSTR(ext_w.as_ptr()) },
        Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    let ok = unsafe { GetSaveFileNameW(&mut ofn) }.as_bool();
    if !ok {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

/// Ventana principal como padre de los webviews ocultos de descarga.
struct Parent(windows::Win32::Foundation::HWND);

impl raw_window_handle::HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let h = std::num::NonZeroIsize::new(self.0 .0 as isize).ok_or(raw_window_handle::HandleError::Unavailable)?;
        let raw = raw_window_handle::RawWindowHandle::Win32(raw_window_handle::Win32WindowHandle::new(h));
        // SAFETY: la ventana principal vive mientras vive la aplicación (y con ella estos webviews).
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) })
    }
}

/// Nombre de archivo que sugiere una URL (último tramo de la ruta, sin la consulta).
fn name_from_url(url: &str) -> String {
    let seg = url::Url::parse(url).ok().and_then(|u| u.path_segments().and_then(|mut s| s.next_back().map(|x| x.to_owned()))).unwrap_or_default();
    let seg = url::form_urlencoded::parse(format!("x={seg}").as_bytes()).next().map(|(_, v)| v.into_owned()).unwrap_or(seg);
    downloads::sanitize_filename(&seg)
}

/// Explorador con el archivo seleccionado (no abre ni ejecuta el archivo).
fn show_in_folder(path: &Path) {
    use std::os::windows::process::CommandExt;
    let target = if path.exists() { format!("/select,\"{}\"", path.display()) } else { format!("\"{}\"", path.parent().unwrap_or(path).display()) };
    let _ = std::process::Command::new("explorer.exe").raw_arg(target).spawn();
}

impl App {
    /// En `App::new`: cola de eventos, servidor de instancia única y URL de la línea de órdenes.
    pub(crate) fn plumb_startup(&mut self) {
        self.plumb.queue = Some(self.web.queue.clone());
        self.plumb.instance_rx = Some(single::serve(&self.profile, self.plumb.repaint.clone()));
        let urls = single::startup_urls();
        if !urls.is_empty() {
            self.mark(&format!("línea de órdenes: {} URL", urls.len()));
        }
        for u in urls {
            self.new_tab(&u, true);
        }
    }

    fn plumb_web(&self, id: TabId) -> Option<&crate::web::WebTab> {
        self.tab_index(id).and_then(|i| self.tabs[i].web.as_ref()).or_else(|| self.mini.web(id))
    }

    /// La pestaña `id` se queda sin webview: si tiene una descarga a medias, se guarda oculto hasta que acabe.
    pub(crate) fn plumb_park(&mut self, id: TabId, web: Option<crate::web::WebTab>) {
        let Some(w) = web else { return };
        if self.plumb.downloads.iter().any(|d| !d.finished && d.tab == id) {
            // Solo oculto: navegarlo (a `about:blank`) dejaba la descarga parada en 0 % y luego cancelada (las
            // ventanas que solo abren una descarga se cierran en cuanto empieza: así se quedaban todas a medias).
            w.show(false);
            self.plumb.parked.insert(id, w);
        }
    }

    /// Se cayó el motor entero: lo que dependía de él se da por perdido.
    pub(crate) fn plumb_engine_lost(&mut self) {
        self.plumb.fetchers.clear();
        self.plumb.parked.clear();
        self.plumb.menu = None;
        let lost: Vec<u64> = self.plumb.downloads.iter_mut().filter(|d| !d.finished).map(|d| {
            d.state = State::Interrupted;
            d.op = None;
            d.id
        }).collect();
        for id in lost {
            self.plumb_finish_download(id);
        }
    }

    /// Al salir: una descarga a medias no deja en Mis cosas un archivo roto.
    pub(crate) fn plumb_exit(&mut self) {
        for d in self.plumb.downloads.iter_mut().filter(|d| !d.finished) {
            d.cancel();
            if let (Mode::Stuff { resource, .. }, Some(s)) = (&d.mode, self.stuff.store()) {
                let _ = s.delete_resource(resource);
            }
        }
    }

    fn plumb_active_id(&self) -> Option<TabId> {
        if self.desk.visible() {
            return None;
        }
        self.tabs.get(self.active).filter(|t| t.web.is_some()).map(|t| t.id)
    }

    /// Quita el teclado a la página para un flotante de la fontanería (y apunta que hay que devolverlo).
    fn plumb_take_focus(&mut self) {
        if let Some(w) = self.active_web() {
            let _ = w.view.focus_parent();
            self.plumb.refocus = true;
        }
    }

    fn plumb_give_focus(&mut self) {
        if std::mem::take(&mut self.plumb.refocus) && self.bar.is_none() && self.kit.menu.is_none() {
            if let Some(w) = self.active_web() {
                w.focus();
            }
        }
    }

    pub(crate) fn plumb_event(&mut self, id: TabId, ev: Ev, ctx: &egui::Context) {
        match ev {
            Ev::ContextMenu(args, deferral) => self.plumb_context_menu(id, args, deferral, ctx),
            Ev::DownloadStarting(args, deferral) => self.plumb_download_starting(id, args, deferral),
            Ev::DownloadChanged => self.plumb_poll_downloads(),
            Ev::Permission(args, deferral) => self.plumb_permission(id, args, deferral),
            Ev::Notification(origin, notif) => self.plumb_notification(id, origin, notif),
            Ev::NotificationClosed(n) => self.plumb_notification_closed(n),
            Ev::ScriptDialog(args, deferral) => {
                self.mark("página: aviso de la página");
                self.plumb.asks.push_back(Ask::Script { tab: id, args, deferral });
                ctx.request_repaint();
            }
            Ev::External { uri, origin, user } => self.plumb_external(id, uri, origin, user),
            Ev::Zoom(z) => {
                let known = self.plumb.tab_zoom.insert(id, z);
                // Solo es «del usuario» si lleva Ctrl (Ctrl+rueda); si no, es el motor ajustándose al navegar.
                let ctrl = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) } as u16 & 0x8000 != 0;
                if ctrl && known.is_none_or(|k| (k - z).abs() > 0.001) {
                    if let Some(i) = self.tab_index(id) {
                        let url = self.tabs[i].url.clone();
                        self.plumb.zoom.set(&url, z);
                        self.plumb.zoom_badge = Some((id, zoom::percent(z), Instant::now() + Duration::from_secs(3)));
                    }
                }
            }
            Ev::Navigated(url) => {
                let site = zoom::site_key(&url).unwrap_or_default();
                if self.plumb.tab_site.get(&id) != Some(&site) {
                    self.plumb.tab_site.insert(id, site);
                    let want = self.plumb.zoom.get(&url);
                    let cur = self.plumb.tab_zoom.get(&id).copied().unwrap_or(1.0);
                    if (want - cur).abs() > 0.001 {
                        if let Some(w) = self.plumb_web(id) {
                            let _ = unsafe { w.view.controller().SetZoomFactor(want) };
                        }
                        self.plumb.tab_zoom.insert(id, want);
                    }
                }
            }
            Ev::FindCount(n) => {
                if let Some(f) = self.plumb.find.as_mut().filter(|f| f.tab == id) {
                    f.count = n;
                }
            }
            Ev::FindActive(n) => {
                if let Some(f) = self.plumb.find.as_mut().filter(|f| f.tab == id) {
                    f.active = n;
                }
            }
            Ev::MenuSrc(token, json) => {
                let src: String = serde_json::from_str(&json).unwrap_or_default();
                if let Some(m) = self.plumb.menu.as_mut().filter(|m| m.token == token) {
                    if !src.is_empty() && m.target.src.as_deref().is_none_or(str::is_empty) {
                        m.target.src = Some(src);
                    }
                }
            }
            Ev::LoadFailed(st) => {
                self.mark(&format!("página: error de carga {st} en #{id}"));
                // Cancelada (otra navegación) o cortada (descargas, y la carga interna de la página de error que sigue
                // a cada fallo): sin página de error. Sin respuesta y estado desconocido = no se pudo conectar.
                if [9, 14].contains(&st) || (st >= 1000 && self.life.tabs.get(&id).is_some_and(|l| l.load_error.is_some())) {
                    return;
                }
                self.life.tab(id).load_error = Some(st);
                ctx.request_repaint();
            }
            Ev::Loaded => {
                // Webview oculto de descarga que acabó MOSTRANDO algo: se vuelve a pedir como archivo.
                let Some(f) = self.plumb.fetchers.get(&id).filter(|f| !f.started) else { return };
                let name = serde_json::to_string(&name_from_url(&f.url)).unwrap_or_else(|_| "\"descarga\"".into());
                let js = format!("(async()=>{{try{{const r=await fetch(location.href,{{credentials:'include'}});const b=await r.blob();const a=document.createElement('a');a.href=URL.createObjectURL(b);a.download={name};document.documentElement.appendChild(a);a.click();}}catch(e){{}}}})()");
                let _ = f.view.view.evaluate_script(&js);
            }
            Ev::Selection(json) => {
                let reselect = std::mem::take(&mut self.plumb.find_reselect);
                let text: String = serde_json::from_str::<String>(&json).unwrap_or_default();
                let text = text.lines().next().unwrap_or("").trim().chars().take(200).collect::<String>();
                let Some(f) = self.plumb.find.as_mut().filter(|f| f.tab == id) else { return };
                if !text.is_empty() {
                    f.text = text;
                    f.focus = true;
                    self.plumb_find_start();
                } else if reselect {
                    self.plumb_find_close();
                }
            }
        }
    }

    // ───────────────────────── Atajos ─────────────────────────

    pub(crate) fn plumb_page(&mut self, cmd: PageCmd, _ctx: &egui::Context) {
        // Mis cosas tiene su propio Ctrl+F; con el escritorio o una nota no hay página.
        if self.stuff.open || self.bar.is_some() {
            return;
        }
        let Some(id) = self.plumb_active_id() else { return };
        match cmd {
            PageCmd::Find => self.plumb_find_toggle(id),
            PageCmd::Print => {
                if let Some(w) = self.plumb_web(id) {
                    if let Ok(w16) = w.core().cast::<ICoreWebView2_16>() {
                        let _ = unsafe { w16.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_SYSTEM) };
                    }
                }
            }
            PageCmd::ZoomIn | PageCmd::ZoomOut | PageCmd::ZoomReset => {
                let dir = match cmd {
                    PageCmd::ZoomIn => 1,
                    PageCmd::ZoomOut => -1,
                    _ => 0,
                };
                let Some(i) = self.tab_index(id) else { return };
                let Some(w) = &self.tabs[i].web else { return };
                let c = w.view.controller();
                let mut cur = 1.0f64;
                let _ = unsafe { c.ZoomFactor(&mut cur) };
                let z = zoom::step(cur, dir);
                self.plumb.tab_zoom.insert(id, z);
                let _ = unsafe { c.SetZoomFactor(z) };
                let url = self.tabs[i].url.clone();
                self.plumb.zoom.set(&url, z);
                self.plumb.zoom_badge = Some((id, zoom::percent(z), Instant::now() + Duration::from_secs(3)));
            }
        }
    }

    // ───────────────────────── Buscar en la página ─────────────────────────

    fn plumb_find_toggle(&mut self, id: TabId) {
        let reopen = self.plumb.find.as_ref().is_some_and(|f| f.tab == id);
        if !reopen {
            self.plumb_find_close();
            self.plumb.find = Some(find::FindBar::new(id));
        } else if let Some(f) = &mut self.plumb.find {
            f.focus = true;
        }
        self.plumb.find_reselect = reopen;
        self.plumb_take_focus();
        // Surf rellena el campo con lo seleccionado en la página (`getSelection`).
        if let Some(w) = self.plumb_web(id) {
            let q = self.plumb.queue.clone();
            let c = self.plumb.repaint.clone();
            let _ = unsafe {
                w.core().ExecuteScript(
                    &HSTRING::from("(window.getSelection && window.getSelection().toString()) || ''"),
                    &ExecuteScriptCompletedHandler::create(Box::new(move |_, json| {
                        if let Some(q) = &q {
                            q.borrow_mut().push_back(WebEvent::Plumb(id, Ev::Selection(json)));
                            c.request_repaint();
                        }
                        Ok(())
                    })),
                )
            };
        }
    }

    fn plumb_find_api(&self, id: TabId) -> Option<ICoreWebView2Find> {
        let w = self.plumb_web(id)?;
        unsafe { w.core().cast::<ICoreWebView2_28>().ok()?.Find().ok() }
    }

    fn plumb_find_start(&mut self) {
        let Some(f) = &self.plumb.find else { return };
        let (id, term) = (f.tab, f.text.clone());
        let Some(api) = self.plumb_find_api(id) else {
            self.mark("buscar en la página: este WebView2 no tiene la API Find (ICoreWebView2_28)");
            return;
        };
        unsafe {
            let _ = api.Stop();
        }
        if let Some(f) = &mut self.plumb.find {
            f.count = 0;
            f.active = 0;
            f.started = term.clone();
        }
        if term.is_empty() {
            return;
        }
        let Some(env) = self.web.environment().and_then(|e| e.cast::<ICoreWebView2Environment15>().ok()) else { return };
        unsafe {
            let Ok(opts) = env.CreateFindOptions() else { return };
            let _ = opts.SetFindTerm(&HSTRING::from(term.as_str()));
            let _ = opts.SetSuppressDefaultFindDialog(true);
            let _ = opts.SetShouldHighlightAllMatches(true);
            let _ = opts.SetIsCaseSensitive(false);
            let _ = opts.SetShouldMatchWord(false);
            let _ = api.Start(&opts, &FindStartCompletedHandler::create(Box::new(|_| Ok(()))));
        }
    }

    fn plumb_find_close(&mut self) {
        if let Some(f) = self.plumb.find.take() {
            if let Some(api) = self.plumb_find_api(f.tab) {
                // Quita los resaltados.
                unsafe {
                    let _ = api.Stop();
                }
            }
            self.plumb_give_focus();
        }
    }

    fn plumb_find_ui(&mut self, ctx: &egui::Context, web: Rect) {
        let Some(mut f) = self.plumb.find.take() else { return };
        if self.tab_index(f.tab).is_none() {
            return;
        }
        if self.plumb_active_id() != Some(f.tab) {
            // Es de otra pestaña: sigue abierta allí, sin pintarse.
            self.plumb.find = Some(f);
            return;
        }
        let (out, rect) = f.show(ctx, web);
        self.overlays.push((rect, find::RADIUS));
        let same = f.text == f.started;
        let id = f.tab;
        self.plumb.find = Some(f);
        match out {
            find::Out::None => {}
            find::Out::Changed => self.plumb_find_start(),
            find::Out::Next | find::Out::Prev => {
                if !same {
                    self.plumb_find_start();
                } else if let Some(api) = self.plumb_find_api(id) {
                    unsafe {
                        let _ = if matches!(out, find::Out::Next) { api.FindNext() } else { api.FindPrevious() };
                    }
                }
            }
            find::Out::Close => self.plumb_find_close(),
        }
    }

    // ───────────────────────── Menú de clic derecho ─────────────────────────

    fn plumb_context_menu(&mut self, id: TabId, args: ICoreWebView2ContextMenuRequestedEventArgs, deferral: ICoreWebView2Deferral, ctx: &egui::Context) {
        self.plumb_menu_finish(None);
        let target = unsafe { read_target(&args) };
        let mut native = Vec::new();
        if let Ok(items) = unsafe { args.MenuItems() } {
            unsafe { read_native(&items, &mut native, 0) };
        }
        // Solo nombres de órdenes y tipos (nada de URL ni texto de la página).
        let names: Vec<&str> = native.iter().map(|n| n.0.as_str()).collect();
        self.mark(&format!("menú de página: {:?} editable={} enlace={} fuente={} selección={} · nativas {names:?}", target.kind, target.editable, target.link.is_some(), target.src.is_some(), !target.selection.is_empty()));
        let english = i18n::lang() == Lang::En;
        let lookup = |n: &str| native.iter().find(|(m, _, _)| m == n).map(|(_, _, e)| *e);
        let entries = menu::entries(&target, english, &lookup);
        let items: Vec<Item> = entries.iter().map(|e| if e.is_sep() { Item::sep() } else { Item::action(e.id, "", e.label.clone()).disabled(!e.enabled) }).collect();
        // Enlace: «Abrir en el mininavegador», «Abrir en el contexto ▸», «Guardar enlace en el contexto ▸» (`contexts/`).
        let items = self.ctx_page_menu(items);
        let mut loc = windows::Win32::Foundation::POINT::default();
        let _ = unsafe { args.Location(&mut loc) };
        let ppp = ctx.pixels_per_point();
        let base = if let Some(b) = self.mini.body().filter(|_| self.mini.id() == Some(id)) {
            b.min
        } else if self.plumb.web_rect.is_positive() { self.plumb.web_rect.min } else { pos2(0.0, 0.0) };
        let pos = base + vec2(loc.x as f32 / ppp, loc.y as f32 / ppp);
        self.plumb.menu_seq += 1;
        let token = MENU_TOKEN | self.plumb.menu_seq;
        // WebView2 no siempre trae la dirección de la imagen/vídeo: se pregunta a la página por el elemento del punto.
        let wants_src = target.kind != menu::TargetKind::Page && target.kind != menu::TargetKind::Selection && target.src.as_deref().is_none_or(str::is_empty);
        if wants_src {
            if let (Some(w), Some(q)) = (self.plumb_web(id), self.plumb.queue.clone()) {
                let c = self.plumb.repaint.clone();
                let js = format!("(()=>{{const d=devicePixelRatio||1;let e=document.elementFromPoint({}/d,{}/d);while(e&&!(e.currentSrc||e.src))e=e.parentElement;return e?String(e.currentSrc||e.src):''}})()", loc.x, loc.y);
                let _ = unsafe {
                    w.core().ExecuteScript(
                        &HSTRING::from(js),
                        &ExecuteScriptCompletedHandler::create(Box::new(move |_, json| {
                            q.borrow_mut().push_back(WebEvent::Plumb(id, Ev::MenuSrc(token, json)));
                            c.request_repaint();
                            Ok(())
                        })),
                    )
                };
            }
        }
        // Menú NATIVO como Surf (`Menu.popup`): se enseña en `plumb_show` (ver `plumb_native_menu`).
        self.plumb.menu = Some(PendingMenu { token, tab: id, args, deferral, native, target, items, pos, since: Instant::now(), wants_src });
        ctx.request_repaint();
    }

    /// Enseña el menú de página pendiente (nativo, bloquea mientras está abierto) y ejecuta lo elegido.
    fn plumb_native_menu(&mut self, ctx: &egui::Context) {
        let Some(m) = &self.plumb.menu else { return };
        if self.plumb.hold_menu {
            return;
        }
        // Se espera hasta 250 ms a la dirección de la imagen o el vídeo (llega por `MenuSrc`).
        let src_known = m.target.src.as_deref().is_some_and(|s| !s.is_empty());
        if m.wants_src && !src_known && m.since.elapsed() < Duration::from_millis(250) {
            ctx.request_repaint_after(Duration::from_millis(20));
            return;
        }
        let Some(owner) = self.main_hwnd else { return self.plumb_menu_finish(None) };
        let (token, items) = (m.token, m.items.clone());
        let ppp = ctx.pixels_per_point();
        let mut at = windows::Win32::Foundation::POINT { x: (m.pos.x * ppp).round() as i32, y: (m.pos.y * ppp).round() as i32 };
        // SAFETY: ventana principal viva; solo convierte coordenadas.
        let _ = unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(owner, &mut at) };
        let picked = native_menu::popup(owner, &items, at);
        // Lo que llegó de las páginas mientras el menú bloqueaba el hilo espera en la cola: otro fotograma.
        ctx.request_repaint();
        match picked {
            Some((id, arg)) => self.plumb_menu_action(id, arg, token, ctx),
            None => self.plumb_menu_finish(None),
        }
    }

    /// Termina el aplazamiento del menú (con la orden nativa elegida, si la hay).
    fn plumb_menu_finish(&mut self, cmd: Option<i32>) {
        if let Some(m) = self.plumb.menu.take() {
            unsafe {
                if let Some(c) = cmd {
                    let _ = m.args.SetSelectedCommandId(c);
                }
                let _ = m.deferral.Complete();
            }
        }
    }

    /// Filas de los menús de la fontanería (`page.*` y `dl.*`), desde `kit_action`.
    pub(crate) fn plumb_menu_action(&mut self, id: &str, arg: u64, target: u64, _ctx: &egui::Context) {
        if id.starts_with("dl.") {
            return self.plumb_download_action(id, arg);
        }
        let Some(m) = self.plumb.menu.take_if(|m| m.token == target) else { return };
        let (tab, t) = (m.tab, m.target.clone());
        // Dirección de la imagen: la de `SourceUri` si la hay; si no, la orden nativa.
        let src_known = t.src.as_deref().is_some_and(|s| !s.is_empty());
        if let Some(name) = menu::native_name(id).filter(|_| !(id == "page.copy-image-url" && src_known)) {
            let cmd = m.native.iter().find(|(n, _, _)| n == name).map(|x| x.1);
            self.plumb.menu = Some(m);
            self.plumb_menu_finish(cmd);
            if cmd.is_none() {
                // Plan B sin la orden nativa.
                let Some(w) = self.plumb_web(tab) else { return };
                let js = match id {
                    "page.cut" => "document.execCommand('cut')",
                    "page.copy" => "document.execCommand('copy')",
                    "page.paste" => "document.execCommand('paste')",
                    "page.select-all" => "document.execCommand('selectAll')",
                    _ => "",
                };
                if !js.is_empty() {
                    let _ = w.view.evaluate_script(js);
                } else if id == "page.inspect" {
                    let _ = unsafe { w.core().OpenDevToolsWindow() };
                }
            }
            return;
        }
        self.plumb.menu = Some(m);
        self.plumb_menu_finish(None);
        let link = t.link.clone().unwrap_or_default();
        let src = t.src.clone().unwrap_or_default();
        // Un enlace a un archivo del equipo puesto en una web no se abre (ningún navegador lo hace); copiarlo, sí.
        if id != "page.copy-link" && external::protocol_of(&link).as_deref() == Some("file:") && !external::page_may_open(&t.page_url, &link) {
            self.kit.toasts.error(i18n::tr("Una página web no puede abrir archivos de tu equipo"));
            return;
        }
        if matches!(id, "page.open-tab" | "page.mini") && external::is_external(&link) {
            self.plumb_external(tab, link, Some(permissions::origin_of(&t.page_url)), true);
            return;
        }
        if self.ctx_page_action(id, arg, &link) {
            return;
        }
        match id {
            "page.open-tab" if !link.is_empty() => self.new_tab(&link, false),
            "page.save-link" if !link.is_empty() => {
                let _ = self.stuff_save_text(&link, "page-right-click");
            }
            "page.search-google" => self.new_tab(&format!("https://google.com/search?q={}", crate::settings::model::encode_query(t.selection.trim())), true),
            "page.search-perplexity" => self.new_tab(&format!("https://www.perplexity.ai/?q={}", crate::settings::model::encode_query(t.selection.trim())), true),
            "page.copy-image-url" | "page.copy-video-url" if !src.is_empty() => {
                crate::kit::clipboard_set_text(self.main_hwnd, &src);
            }
            "page.copy-link" if !link.is_empty() => {
                crate::kit::clipboard_set_text(self.main_hwnd, &link);
            }
            // Como Surf (`downloadURL`): «Guardar imagen» es una descarga más → Mis cosas (y Descargas).
            "page.save-image" if !src.is_empty() => self.plumb_fetch(&src, false),
            "page.save-image-as" | "page.save-video-as" if !src.is_empty() => self.plumb_fetch(&src, true),
            "page.save-link-as" if !link.is_empty() => self.plumb_fetch(&link, true),
            "page.save-image" | "page.save-image-as" | "page.save-video-as" => {
                self.kit.toasts.error(tx("No se ha encontrado la dirección del archivo", "Could not find the file address"));
            }
            _ => {}
        }
    }

    // ───────────────────────── Descargas ─────────────────────────

    /// Descarga una URL como el `downloadURL` de Electron (con las cookies del perfil): ver `Fetcher`.
    fn plumb_fetch(&mut self, url: &str, save_as: bool) {
        if !matches!(url::Url::parse(url).map(|u| u.scheme().to_owned()).as_deref(), Ok("http" | "https" | "data" | "blob" | "file")) {
            return;
        }
        let Some(h) = self.main_hwnd else { return };
        let fid = self.next_id;
        self.next_id += 1;
        match self.web.create(&Parent(h), fid, url) {
            Ok(view) => {
                view.show(false);
                self.plumb.fetchers.insert(fid, super::Fetcher { view, save_as, url: url.to_owned(), started: false, until: Instant::now() + Duration::from_secs(20) });
            }
            Err(e) => {
                self.mark(&format!("descarga: no se pudo crear el webview oculto ({e})"));
                self.kit.toasts.error(downloads::failed_text(i18n::lang(), &name_from_url(url)));
            }
        }
    }

    fn plumb_download_starting(&mut self, tab: TabId, args: ICoreWebView2DownloadStartingEventArgs, deferral: ICoreWebView2Deferral) {
        // Ventana nueva que solo abre una descarga (`target="_blank"`, `window.open`): Chromium la cierra en cuanto
        // empieza, wry destruye entonces su webview y la descarga se quedaba en 0 % y acababa cancelada. Se cancela ahí
        // y se vuelve a pedir desde el webview oculto de descargas (mismas cookies del perfil), que vive hasta que acaba.
        if let Some(t) = self.tab_index(tab).map(|i| &self.tabs[i]).filter(|t| t.opener.is_some()) {
            let url = unsafe { args.DownloadOperation() }.ok().map(|o| pwstr(|s| unsafe { o.Uri(s) })).unwrap_or_default();
            let shown = t.web.as_ref().map(|w| pwstr(|s| unsafe { w.core().Source(s) })).unwrap_or_default();
            let refetchable = url.starts_with("https://") || url.starts_with("http://");
            if refetchable && (shown.is_empty() || shown == "about:blank" || shown == url) {
                unsafe {
                    let _ = args.SetCancel(true);
                    let _ = deferral.Complete();
                }
                self.mark("descarga desde una ventana nueva: se pide de nuevo desde el webview oculto");
                self.plumb_fetch(&url, false);
                return;
            }
        }
        // Una navegación que acaba en descarga no «empieza a cargar» (`LoadStart`): sin esto, la página de error de un
        // fallo anterior seguía puesta, ya con la dirección de la descarga.
        if let Some(l) = self.life.tabs.get_mut(&tab) {
            l.load_error = None;
        }
        // Tampoco cambia de página: la pestaña vuelve a la dirección que muestra (escrita en la barra, se quedaba la
        // de la descarga, y al restaurar la sesión se volvía a descargar).
        if let Some(i) = self.tab_index(tab) {
            if let Some(w) = self.tabs[i].web.as_ref() {
                let shown = pwstr(|s| unsafe { w.core().Source(s) });
                if !shown.is_empty() && shown != self.tabs[i].url {
                    self.tabs[i].url = shown;
                    self.touch_session();
                }
            }
        }
        let op = unsafe { args.DownloadOperation() }.ok();
        let url = op.as_ref().map(|o| pwstr(|s| unsafe { o.Uri(s) })).unwrap_or_default();
        let mime = op.as_ref().map(|o| pwstr(|s| unsafe { o.MimeType(s) })).unwrap_or_default();
        let proposed = pwstr(|s| unsafe { args.ResultFilePath(s) });
        let name = downloads::sanitize_filename(Path::new(&proposed).file_name().map(|n| n.to_string_lossy().into_owned()).as_deref().unwrap_or(&proposed));
        // ¿Lo pidió la aplicación (Guardar imagen / … como…)? Entonces manda su modo y su URL de origen.
        let (save_as, url) = match self.plumb.fetchers.get_mut(&tab) {
            Some(f) => {
                f.started = true;
                (f.save_as, if url.starts_with("blob:") || url.is_empty() { f.url.clone() } else { url })
            }
            None => (false, url),
        };
        if save_as {
            self.plumb.next_download += 1;
            let wid = self.plumb.next_download;
            let owner = self.main_hwnd.map(|h| h.0 as isize).unwrap_or(0);
            let dir = downloads::system_downloads_dir();
            let n = name.clone();
            if let Some(tx) = self.plumb.save_tx.clone() {
                let repaint = self.plumb.repaint.clone();
                let _ = std::thread::Builder::new().name("surf-guardar-como".into()).spawn(move || {
                    let r = save_dialog(owner, dir, n);
                    let _ = tx.send((wid, r));
                    repaint.request_repaint();
                });
            }
            self.plumb.save_waits.insert(wid, SaveAsWait { tab, args, deferral, url, mime, name });
            return;
        }
        self.plumb_begin_download(tab, args, deferral, op, url, mime, name, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn plumb_begin_download(&mut self, tab: TabId, args: ICoreWebView2DownloadStartingEventArgs, deferral: ICoreWebView2Deferral, op: Option<ICoreWebView2DownloadOperation>, url: String, mime: String, name: String, chosen: Option<PathBuf>) {
        let lang = i18n::lang();
        let folder = || (downloads::unique_path(&downloads::system_downloads_dir(), &name, |p| p.exists()), Mode::Folder);
        let (path, mode) = if let Some(p) = chosen {
            (p, Mode::SaveAs)
        } else {
            let copy = self.settings.save_downloads_to_system_folder();
            let new = surf_store::NewResource {
                resource_type: if mime.is_empty() { "application/octet-stream".into() } else { mime.clone() },
                name: name.clone(),
                source_uri: if url.starts_with("data:") || url.starts_with("blob:") { String::new() } else { url.clone() },
                tags: vec![(surf_store::tag::SAVED_WITH_ACTION.to_string(), "download".to_string())],
                data: None,
                ..Default::default()
            };
            match self.stuff.store().map(|s| s.create_resource(&new)) {
                Some(Ok(r)) => (r.path.clone(), Mode::Stuff { resource: r.id, copy_to_downloads: copy }),
                Some(Err(e)) => {
                    self.mark(&format!("descarga: no se pudo crear el recurso ({e}); va a la carpeta de descargas"));
                    folder()
                }
                None => folder(),
            }
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let ok = unsafe { args.SetResultFilePath(&HSTRING::from(path.as_os_str())) }.is_ok();
        unsafe {
            let _ = deferral.Complete();
        }
        if !ok {
            self.kit.toasts.error(downloads::failed_text(lang, &name));
            if let Mode::Stuff { resource, .. } = &mode {
                if let Some(s) = self.stuff.store() {
                    let _ = s.delete_resource(resource);
                }
            }
            return;
        }
        self.plumb.next_download += 1;
        let did = self.plumb.next_download;
        let total = op.as_ref().and_then(|o| {
            let mut t = 0i64;
            unsafe { o.TotalBytesToReceive(&mut t) }.ok().filter(|_| t > 0).map(|_| t as u64)
        });
        let toast = self.kit.toasts.loading(downloads::toast_text(lang, State::Progress, &name, 0, total, &Dest::Stuff));
        if let (Some(o), Some(q)) = (&op, self.plumb.queue.clone()) {
            let c = self.plumb.repaint.clone();
            let mut token = 0i64;
            let _ = unsafe {
                o.add_StateChanged(
                    &StateChangedEventHandler::create(Box::new(move |_, _| {
                        q.borrow_mut().push_back(WebEvent::Plumb(tab, Ev::DownloadChanged));
                        c.request_repaint();
                        Ok(())
                    })),
                    &mut token,
                )
            };
        }
        let kind = match &mode {
            Mode::Stuff { copy_to_downloads: true, .. } => "Mis cosas + Descargas",
            Mode::Stuff { .. } => "Mis cosas",
            Mode::Folder => "carpeta de descargas",
            Mode::SaveAs => "guardar como",
        };
        self.mark(&format!("descarga #{did} empieza ({kind})"));
        self.plumb.downloads.push(Download { id: did, tab, url, name, path, mime, mode, received: 0, total, state: State::Progress, toast, copied: None, cancel_asked: false, finished: false, op });
        // Se guardan como mucho 30 terminadas (para «Mostrar en la carpeta» desde su aviso).
        let done = self.plumb.downloads.iter().filter(|d| d.finished).count();
        if done > 30 {
            if let Some(i) = self.plumb.downloads.iter().position(|d| d.finished) {
                self.plumb.downloads.remove(i);
            }
        }
    }

    fn plumb_poll_downloads(&mut self) {
        let lang = i18n::lang();
        let mut ended = Vec::new();
        for d in self.plumb.downloads.iter_mut().filter(|d| !d.finished) {
            if !d.refresh() {
                continue;
            }
            match d.state {
                State::Progress | State::Paused => {
                    // En pausa sigue como aviso «de carga» para poder reanudarla con el clic derecho (Surf lo cambia a «info»).
                    let text = downloads::toast_text(lang, d.state, &d.name, d.received, d.total, &Dest::Stuff);
                    self.kit.toasts.update(d.toast, ToastKind::Loading, text);
                    self.kit.toasts.set_still(d.toast, d.state == State::Paused);
                }
                _ => ended.push(d.id),
            }
        }
        for id in ended {
            self.plumb_finish_download(id);
        }
    }

    fn plumb_finish_download(&mut self, did: u64) {
        let lang = i18n::lang();
        let Some(i) = self.plumb.downloads.iter().position(|d| d.id == did) else { return };
        self.plumb.downloads[i].finished = true;
        let tab = self.plumb.downloads[i].tab;
        // ¿La pidió la app («Guardar imagen», «Guardar enlace como…»)? Entonces no es una navegación de la página.
        let from_app = self.plumb.fetchers.remove(&tab).is_some();
        let (state, mode, path, name, url, toast) = {
            let d = &self.plumb.downloads[i];
            (d.state, d.mode.clone(), d.path.clone(), d.name.clone(), d.url.clone(), d.toast)
        };
        match state {
            State::Done => {
                let dest = match &mode {
                    Mode::Stuff { resource, copy_to_downloads } => {
                        if *copy_to_downloads {
                            match downloads::copy_without_overwrite(&path, &downloads::system_downloads_dir(), &name) {
                                Ok(p) => self.plumb.downloads[i].copied = Some(p),
                                Err(e) => self.mark(&format!("descarga #{did}: no se pudo copiar a Descargas ({e})")),
                            }
                        }
                        let active = self.desk.scope().to_owned();
                        let ctx_ok = self.settings.save_to_active_context() && !active.is_empty() && !active.starts_with("$$");
                        let item = self.stuff.store().and_then(|s| s.get_resource(resource).ok().flatten());
                        let in_ctx = ctx_ok && !self.stuff.open && self.stuff.store().is_some_and(|s| s.get_space(&active).ok().flatten().is_some());
                        // Contexto activo, limpieza de nombre (si está activada) y refrescar Mis cosas: lo mismo que al guardar.
                        let _ = self.stuff_after_save(item.map(Ok), &name, &url, None);
                        if in_ctx {
                            Dest::ActiveContext
                        } else {
                            Dest::Stuff
                        }
                    }
                    Mode::Folder | Mode::SaveAs => Dest::Folder(path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
                };
                self.kit.toasts.update(toast, ToastKind::Success, downloads::toast_text(lang, State::Done, &name, 0, None, &dest));
                self.mark(&format!("descarga #{did} terminada"));
                // Un PDF que la web sirve como descarga se abre además en una pestaña con el visor, como en Surf.
                let mime = self.plumb.downloads[i].mime.clone();
                // El servidor puede decir que es un PDF y mandar otra cosa: se mira el archivo, y siempre se abre con
                // nombre de PDF (un HTML abierto como archivo local tendría más permisos que una web).
                if !from_app && !matches!(mode, Mode::SaveAs) && downloads::is_pdf(&mime, &name) && downloads::looks_like_pdf(&path) {
                    let named = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
                    // El archivo de Mis cosas no tiene extensión y el visor la necesita: la copia de Descargas o un
                    // enlace duro en `<perfil>/pdf`.
                    let shown = self.plumb.downloads[i].copied.clone().filter(|p| matches!(mode, Mode::Stuff { .. }) && named(p)).or_else(|| {
                        if matches!(mode, Mode::Folder) && named(&path) {
                            return Some(path.clone());
                        }
                        let dir = self.profile.join("pdf");
                        let _ = std::fs::create_dir_all(&dir);
                        let file = if name.to_lowercase().ends_with(".pdf") { name.clone() } else { format!("{name}.pdf") };
                        let p = downloads::unique_path(&dir, &file, |p| p.exists());
                        std::fs::hard_link(&path, &p).or_else(|_| std::fs::copy(&path, &p).map(|_| ())).ok().map(|_| p)
                    });
                    if let Some(u) = shown.and_then(|p| url::Url::from_file_path(p).ok()) {
                        self.new_tab(u.as_str(), true);
                    }
                }
            }
            State::Interrupted | State::Cancelled => {
                if let Mode::Stuff { resource, .. } = &mode {
                    // Un recurso sin archivo no sirve: se quita (con lo que quede a medias).
                    if let Some(s) = self.stuff.store() {
                        let _ = s.delete_resource(resource);
                    }
                    let _ = std::fs::remove_file(&path);
                    self.stuff.changed();
                }
                self.kit.toasts.update(toast, ToastKind::Error, downloads::toast_text(lang, state, &name, 0, None, &Dest::Stuff));
                self.mark(&format!("descarga #{did} {}", if state == State::Cancelled { "cancelada" } else { "interrumpida" }));
            }
            _ => {}
        }
    }

    fn plumb_download_menu(&mut self, toast: u64, pos: egui::Pos2) {
        let Some(d) = self.plumb.downloads.iter().find(|d| d.toast == toast) else { return };
        let did = d.id;
        let mut items = Vec::new();
        if d.active() {
            if d.state == State::Paused {
                items.push(Item::action("dl.resume", "", tx("Reanudar", "Resume")).arg(did));
            } else {
                items.push(Item::action("dl.pause", "", tx("Pausar", "Pause")).arg(did));
            }
            items.push(Item::action("dl.cancel", "", tx("Cancelar", "Cancel")).danger().arg(did));
        } else if d.state == State::Done {
            items.push(Item::action("dl.show", "", tx("Mostrar en la carpeta", "Show in Folder")).arg(did));
            if matches!(d.mode, Mode::Stuff { .. }) {
                items.push(Item::action("dl.details", "", tx("Ver en Mis cosas", "Show in My Stuff")).arg(did));
            }
        }
        if !items.is_empty() {
            self.kit_open_menu(ContextMenu::new(pos, items));
        }
    }

    fn plumb_download_action(&mut self, id: &str, did: u64) {
        let Some(i) = self.plumb.downloads.iter().position(|d| d.id == did) else { return };
        match id {
            "dl.pause" => self.plumb.downloads[i].pause(),
            "dl.resume" => self.plumb.downloads[i].resume(),
            "dl.cancel" => self.plumb.downloads[i].cancel(),
            "dl.show" => {
                let d = &self.plumb.downloads[i];
                show_in_folder(d.copied.as_deref().unwrap_or(&d.path));
            }
            "dl.details" => {
                if let Mode::Stuff { resource, .. } = self.plumb.downloads[i].mode.clone() {
                    self.stuff_open_details(&resource);
                }
            }
            _ => {}
        }
        self.plumb_poll_downloads();
    }

    // ───────────────────────── Permisos y aplicaciones externas ─────────────────────────

    fn plumb_permission(&mut self, tab: TabId, args: ICoreWebView2PermissionRequestedEventArgs, deferral: ICoreWebView2Deferral) {
        let mut k = COREWEBVIEW2_PERMISSION_KIND::default();
        let _ = unsafe { args.PermissionKind(&mut k) };
        let kind = permissions::Kind::from_webview2(k);
        let uri = pwstr(|s| unsafe { args.Uri(s) });
        let mut origin = permissions::origin_of(&uri);
        if origin == "file://" {
            // Archivos del equipo: cada uno es su propio sitio (no comparten lo concedido).
            let url = self.tab_index(tab).map(|i| self.tabs[i].url.clone()).filter(|u| u.starts_with("file:")).unwrap_or(uri);
            origin = url.split(['?', '#']).next().unwrap_or_default().to_owned();
        }
        let decided = match kind.policy() {
            permissions::Policy::Allow => Some(true),
            permissions::Policy::Deny => Some(false),
            // Sin origen (data:, about:) no hay a quién recordar ni a quién preguntar: no.
            permissions::Policy::Ask if origin.is_empty() => Some(false),
            permissions::Policy::Ask => self.plumb.perms.lookup(&origin, kind),
        };
        if let Some(allow) = decided {
            answer_permission(&args, &deferral, allow);
            return;
        }
        // Cámara y micrófono de la misma página: un solo cuadro.
        for (n, a) in self.plumb.asks.iter_mut().enumerate() {
            if let Ask::Permission { tab: t, origin: o, kind: k2, reqs } = a {
                if *t == tab && *o == origin {
                    if let Some(m) = k2.merge(kind) {
                        *k2 = m;
                        reqs.push((args, deferral));
                        if n == 0 {
                            self.plumb.dialog = None;
                        }
                        return;
                    }
                }
            }
        }
        self.plumb.asks.push_back(Ask::Permission { tab, origin, kind, reqs: vec![(args, deferral)] });
    }

    fn plumb_external(&mut self, tab: TabId, uri: String, origin: Option<String>, user: bool) {
        let proto = match external::classify(&uri) {
            external::Class::External(p) => p,
            _ => {
                self.mark("aplicación externa: esquema no permitido, descartado");
                return;
            }
        };
        let origin = origin.filter(|o| !o.is_empty() && o != "null").unwrap_or_else(|| self.tab_index(tab).map(|i| permissions::origin_of(&self.tabs[i].url)).unwrap_or_default());
        // Desde una pestaña de fondo (o sin gesto del usuario) se pregunta siempre, aunque esté recordado.
        let foreground = self.plumb_active_id() == Some(tab);
        if foreground && user && self.plumb.external.is_remembered(&origin, &proto) {
            external::open(&uri);
            return;
        }
        let now = Instant::now();
        if self.plumb.external.is_pending(&origin, &proto, now) {
            return;
        }
        self.plumb.external.begin(&origin, &proto);
        self.plumb.asks.push_back(Ask::External { origin, proto, url: uri });
    }

    fn plumb_dialog_for(ask: &Ask) -> prompt::Dialog {
        match ask {
            Ask::Permission { origin, kind, .. } => {
                let host = origin.trim_start_matches("https://").trim_start_matches("http://").to_owned();
                prompt::Dialog::new(i18n::tr_owned(kind.name()), vec![i18n::tr_owned(kind.message()), host], Some(i18n::tr("Recordar esta decisión").to_owned()), i18n::tr("Denegar").to_owned(), i18n::tr("Permitir").to_owned())
            }
            Ask::External { origin, proto, url } => {
                let p = external::prompt(url, origin, proto);
                prompt::Dialog::new(p.message, p.detail.lines().map(str::to_owned).collect(), p.checkbox, p.cancel, p.ok)
            }
            Ask::Script { args, .. } => {
                let mut kind = COREWEBVIEW2_SCRIPT_DIALOG_KIND::default();
                let _ = unsafe { args.Kind(&mut kind) };
                let msg = pwstr(|s| unsafe { args.Message(s) });
                let lines: Vec<String> = msg.lines().map(str::to_owned).collect();
                // Como los navegadores: el aviso lleva el sitio que lo pide.
                let uri = pwstr(|s| unsafe { args.Uri(s) });
                let host = permissions::origin_of(&uri).trim_start_matches("https://").trim_start_matches("http://").to_owned();
                let title = if host.is_empty() { i18n::tr("Esta página dice").to_owned() } else { format!("{host} {}", i18n::tr("dice")) };
                let (cancel, ok) = (i18n::tr("Cancelar").to_owned(), i18n::tr("Aceptar").to_owned());
                if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_BEFOREUNLOAD {
                    prompt::Dialog::page(i18n::tr("¿Salir de esta página?").to_owned(), vec![i18n::tr("Es posible que no se guarden los cambios que hayas hecho.").to_owned()], cancel, i18n::tr("Salir").to_owned(), None)
                } else if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_ALERT {
                    prompt::Dialog::page(title, lines, String::new(), ok, None)
                } else if kind == COREWEBVIEW2_SCRIPT_DIALOG_KIND_PROMPT {
                    let default = pwstr(|s| unsafe { args.DefaultText(s) });
                    prompt::Dialog::page(title, lines, cancel, ok, Some(default))
                } else {
                    prompt::Dialog::page(title, lines, cancel, ok, None)
                }
            }
        }
    }

    fn plumb_asks_ui(&mut self, ctx: &egui::Context, web: Rect, full: Rect) {
        // Peticiones de pestañas que ya no existen: se deniegan.
        let alive: Vec<TabId> = self.tabs.iter().map(|t| t.id).chain(self.mini.id()).collect();
        let before = self.plumb.asks.len();
        let mut kept = std::collections::VecDeque::new();
        for (n, a) in std::mem::take(&mut self.plumb.asks).into_iter().enumerate() {
            match a {
                Ask::Permission { tab, reqs, .. } if !alive.contains(&tab) => {
                    for (a, d) in &reqs {
                        answer_permission(a, d, false);
                    }
                    if n == 0 {
                        self.plumb.dialog = None;
                    }
                }
                Ask::Script { tab, deferral, .. } if !alive.contains(&tab) => {
                    let _ = unsafe { deferral.Complete() };
                    if n == 0 {
                        self.plumb.dialog = None;
                    }
                }
                a => kept.push_back(a),
            }
        }
        self.plumb.asks = kept;
        if self.plumb.asks.len() != before && self.plumb.asks.is_empty() {
            self.plumb_give_focus();
        }
        let Some(front) = self.plumb.asks.front() else { return };
        if self.plumb.dialog.is_none() {
            self.plumb.dialog = Some(Self::plumb_dialog_for(front));
            self.plumb_take_focus();
        }
        let area = if web.is_positive() { web } else { full };
        let Some(d) = self.plumb.dialog.as_mut() else { return };
        let (out, rect) = d.show(ctx, area, self.tk.dark);
        self.overlays.push((rect, 14.0));
        let (yes, remember) = match out {
            prompt::Outcome::Open => return,
            prompt::Outcome::Dismiss => (false, false),
            prompt::Outcome::No { remember } => (false, remember),
            prompt::Outcome::Yes { remember } => (true, remember),
        };
        self.plumb_answer(yes, remember);
    }

    fn plumb_answer(&mut self, yes: bool, remember: bool) {
        let typed = self.plumb.dialog.take().and_then(|d| d.input);
        let Some(ask) = self.plumb.asks.pop_front() else { return };
        match ask {
            Ask::Permission { origin, kind, reqs, .. } => {
                // Como Surf: lo no recordado vale hasta cerrar la aplicación.
                self.plumb.perms.set(&origin, kind, yes, remember);
                for (a, d) in &reqs {
                    answer_permission(a, d, yes);
                }
                self.mark(&format!("permiso {}: {}{}", kind.key(), if yes { "concedido" } else { "denegado" }, if remember { " (recordado)" } else { "" }));
            }
            Ask::External { origin, proto, url } => {
                if yes {
                    if remember && !origin.is_empty() {
                        self.plumb.external.remember(&origin, &proto);
                    }
                    let ok = external::open(&url);
                    self.mark(&format!("aplicación externa {proto}: {}", if ok { "abierta" } else { "sin aplicación que la abra" }));
                }
                self.plumb.external.finish(&origin, &proto, Instant::now());
            }
            Ask::Script { args, deferral, .. } => {
                // Aceptar (con lo escrito, en `prompt`); sin `Accept` la página recibe «cancelar» / se queda.
                unsafe {
                    if yes {
                        if let Some(t) = &typed {
                            let _ = args.SetResultText(&HSTRING::from(t.as_str()));
                        }
                        let _ = args.Accept();
                    }
                    let _ = deferral.Complete();
                }
                self.mark(&format!("página: aviso {}", if yes { "aceptado" } else { "cancelado" }));
            }
        }
        self.plumb_give_focus();
    }

    // ───────────────────────── Cada fotograma ─────────────────────────

    /// Flotantes y tareas de la fontanería. En `ui()`, después de `ext_show` y antes de `kit_show`.
    pub(crate) fn plumb_show(&mut self, ctx: &egui::Context, full: Rect, web: Rect) {
        self.plumb.web_rect = web;

        // Otra ejecución nos pasó URL (o solo quiere la ventana delante).
        let msgs: Vec<Vec<String>> = self.plumb.instance_rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for urls in msgs {
            self.mark(&format!("segunda instancia: {} URL", urls.len()));
            for u in urls {
                self.new_tab(&u, true);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            if let Some(h) = self.main_hwnd {
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(h);
                }
            }
        }

        // «Guardar como…»: respuesta del cuadro de Windows.
        let answers: Vec<(u64, Option<PathBuf>)> = self.plumb.save_rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for (wid, res) in answers {
            let Some(w) = self.plumb.save_waits.remove(&wid) else { continue };
            match res {
                Some(p) => {
                    let op = unsafe { w.args.DownloadOperation() }.ok();
                    self.plumb_begin_download(w.tab, w.args, w.deferral, op, w.url, w.mime, w.name, Some(p));
                }
                None => {
                    unsafe {
                        let _ = w.args.SetCancel(true);
                        let _ = w.deferral.Complete();
                    }
                    self.plumb.fetchers.remove(&w.tab);
                }
            }
        }

        // Webviews ocultos de descarga que no consiguieron nada.
        let now = Instant::now();
        let stale: Vec<TabId> = self.plumb.fetchers.iter().filter(|(_, f)| now >= f.until && (!f.started || now >= f.until + Duration::from_secs(600))).map(|(k, _)| *k).collect();
        for k in stale {
            if let Some(f) = self.plumb.fetchers.remove(&k) {
                if !f.started {
                    self.kit.toasts.error(downloads::failed_text(i18n::lang(), &name_from_url(&f.url)));
                }
            }
        }
        if !self.plumb.fetchers.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }

        // El menú de página (nativo) está pendiente: se enseña; si su pestaña ya no existe, WebView2 no espera más.
        if let Some(m) = &self.plumb.menu {
            if self.plumb_web(m.tab).is_none() {
                self.plumb_menu_finish(None);
            } else {
                self.plumb_native_menu(ctx);
            }
        }

        // Descargas: progreso cada 250 ms y clic derecho en su aviso.
        if !self.plumb.parked.is_empty() {
            let downloads = &self.plumb.downloads;
            self.plumb.parked.retain(|id, _| downloads.iter().any(|d| !d.finished && d.tab == *id));
        }
        // En pausa no hay nada que contar: al reanudar avisa el motor (`DownloadChanged`).
        if self.plumb.downloads.iter().any(|d| !d.finished && d.state != State::Paused) {
            if self.plumb.last_poll.elapsed() >= Duration::from_millis(250) {
                self.plumb.last_poll = Instant::now();
                self.plumb_poll_downloads();
            }
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if let Some((toast, pos)) = self.kit.toasts.take_secondary_click() {
            self.plumb_download_menu(toast, pos);
        }

        if !self.desk.visible() {
            self.plumb_find_ui(ctx, web);
            self.plumb_zoom_badge(ctx, web);
        }
        self.plumb_asks_ui(ctx, web, full);
    }

    fn plumb_zoom_badge(&mut self, ctx: &egui::Context, web: Rect) {
        let Some((id, pct, until)) = self.plumb.zoom_badge else { return };
        let now = Instant::now();
        if now >= until || self.plumb_active_id() != Some(id) {
            if now >= until {
                self.plumb.zoom_badge = None;
            }
            return;
        }
        ctx.request_repaint_after(until - now);
        // `.zoom-preview`: abajo a la izquierda (1.5rem), relleno .5rem 1rem, radio 12, fondo blanco al 90 %,
        // cifras a 1.25rem y «%» a .85rem al 40 % con .4rem de separación.
        let ink = Color32::from_rgb(20, 20, 20);
        let digits = ctx.fonts_mut(|f| f.layout_no_wrap(pct.to_string(), crate::theme::ui(17.5, 400), ink));
        let percent = ctx.fonts_mut(|f| f.layout_no_wrap("%".to_owned(), crate::theme::ui(11.9, 400), ink.gamma_multiply(0.4)));
        let w = 14.0 + digits.size().x + 5.6 + percent.size().x + 14.0;
        let h = 7.0 + digits.size().y + 7.0;
        let rect = Rect::from_min_size(pos2(web.left() + 21.0, web.bottom() - 21.0 - h), vec2(w, h));
        // Interactuable: si no, egui no la cuenta entre lo que pinta encima de la página y no se abre hueco en el webview.
        egui::Area::new(egui::Id::unique("surf-zoom-badge")).order(egui::Order::Foreground).fixed_pos(rect.min).interactable(true).show(ctx, |ui| {
            ui.allocate_rect(rect, egui::Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect, 12.0, Color32::from_rgb(252, 252, 252));
            let y = rect.center().y;
            p.galley(pos2(rect.left() + 14.0, y - digits.size().y / 2.0), digits.clone(), ink);
            p.galley(pos2(rect.left() + 14.0 + digits.size().x + 5.6, y - percent.size().y / 2.0 + 1.5), percent.clone(), ink);
        });
        self.overlays.push((rect, 12.0));
    }

    // ───────────────────────── Control de pruebas ─────────────────────────

    /// `{"plumb":"dump"}` (estado a `surf.log`, sin datos personales), `"answer:yes|no|yes-remember|no-remember|dismiss"`
    /// (responde la pregunta abierta), `"menu"` (filas del menú de página a `surf.log`), `"pick:<id>"` (elige una fila
    /// del menú de página), `"find:<texto>"`, `"zoom:in|out|reset"`, `"open-urls:<a>|<b>"` (como una segunda instancia).
    pub(crate) fn plumb_test(&mut self, cmd: &str, ctx: &egui::Context) {
        let (verb, arg) = cmd.split_once(':').unwrap_or((cmd, ""));
        match verb {
            "dump" => {
                let dl: Vec<String> = self.plumb.downloads.iter().map(|d| format!("#{} {:?} {}/{:?} {}", d.id, d.state, d.received, d.total, match &d.mode { Mode::Stuff { copy_to_downloads, .. } => if *copy_to_downloads { "stuff+copia" } else { "stuff" }, Mode::Folder => "carpeta", Mode::SaveAs => "como" })).collect();
                let find = self.plumb.find.as_ref().map(|f| format!("{}/{} «{}»", f.active, f.count, f.text.chars().count()));
                let zoom = self.plumb_active_id().and_then(|id| self.plumb.tab_zoom.get(&id).copied());
                let msg = format!(
                    "plumb: descargas={dl:?} permisos_recordados={} externos_recordados={} preguntas={} menú_abierto={} buscar={find:?} zoom_activa={zoom:?} sitios_con_zoom={}",
                    self.plumb.perms.list().len(),
                    self.plumb.external.list().len(),
                    self.plumb.asks.len(),
                    self.plumb.menu.is_some(),
                    self.plumb.zoom.len()
                );
                self.mark(&msg);
            }
            "answer" => {
                let (yes, remember) = match arg {
                    "yes" => (true, false),
                    "yes-remember" => (true, true),
                    "no-remember" => (false, true),
                    _ => (false, false),
                };
                self.plumb_answer(yes, remember);
            }
            // Una fila del menú ☰ por su nombre (`appmenu:ImportSurf`), sin abrir el menú nativo.
            "appmenu" => match crate::glue::appmenu::ALL.iter().copied().find(|c| format!("{c:?}") == arg) {
                Some(c) => self.app_menu_cmd(c, ctx),
                None => self.mark(&format!("plumb: fila desconocida del menú ☰: {arg}")),
            },
            "hold" => self.plumb.hold_menu = arg == "1",
            "menu" => {
                let rows: Vec<String> = self.plumb.menu.as_ref().map(|m| native_menu::describe(&m.items)).unwrap_or_default();
                self.mark(&format!("plumb: menú = {rows:?}"));
            }
            // `pick:<id>` o `pick:<id>#<n>` (fila n de un submenú de contextos).
            "pick" => {
                let (id, n) = match arg.split_once('#') {
                    Some((i, n)) => (i, n.parse::<u64>().ok()),
                    None => (arg, None),
                };
                if let Some(m) = &self.plumb.menu {
                    if let Some((id, a)) = native_menu::find(&m.items, id, n) {
                        let token = m.token;
                        self.plumb_menu_action(id, a, token, ctx);
                    }
                }
            }
            "find" => {
                if let Some(id) = self.plumb_active_id() {
                    if self.plumb.find.as_ref().is_none_or(|f| f.tab != id) {
                        self.plumb_find_toggle(id);
                    }
                    if let Some(f) = &mut self.plumb.find {
                        f.text = arg.to_owned();
                    }
                    self.plumb_find_start();
                }
            }
            "zoom" => {
                let c = match arg {
                    "in" => PageCmd::ZoomIn,
                    "out" => PageCmd::ZoomOut,
                    _ => PageCmd::ZoomReset,
                };
                self.plumb_page(c, ctx);
            }
            "open-urls" => {
                for u in arg.split('|').filter(|u| !u.is_empty()) {
                    self.new_tab(u, true);
                }
            }
            _ => {}
        }
        ctx.request_repaint();
    }
}

fn answer_permission(args: &ICoreWebView2PermissionRequestedEventArgs, deferral: &ICoreWebView2Deferral, allow: bool) {
    unsafe {
        let _ = args.SetState(if allow { COREWEBVIEW2_PERMISSION_STATE_ALLOW } else { COREWEBVIEW2_PERMISSION_STATE_DENY });
        let _ = deferral.Complete();
    }
}
