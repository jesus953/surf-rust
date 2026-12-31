//! Capa web: un WebView2 por pestaña (vía wry) y sus eventos hacia la interfaz.
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use raw_window_handle::HasWindowHandle;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, ContainsFullScreenElementChangedEventHandler, FaviconChangedEventHandler, FocusChangedEventHandler,
    ExecuteScriptCompletedHandler, GetFaviconCompletedHandler, HistoryChangedEventHandler, IsDocumentPlayingAudioChangedEventHandler, NewWindowRequestedEventHandler, SourceChangedEventHandler, WindowCloseRequestedEventHandler,
};
use windows::core::{Interface, BOOL, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

pub type TabId = u64;

#[derive(Debug)]
pub enum WebEvent {
    Title(TabId, String),
    Url(TabId, String),
    LoadStart(TabId),
    LoadEnd(TabId),
    /// Icono de la página (PNG) y si es suyo (`false`: lo pone el motor, p. ej. el del visor de PDF).
    Favicon(TabId, Vec<u8>, bool),
    History(TabId, bool, bool),
    Audio(TabId, bool),
    Fullscreen(TabId, bool),
    /// Tecla con el foco dentro de la web: (vk, ctrl, shift, alt). Solo llegan las que no son texto normal.
    Key(TabId, u32, bool, bool, bool),
    NewTab(TabId, String),
    /// La página quiso abrir una ventana sin que el usuario hiciera nada: bloqueada (se avisa, con «Abrir»).
    Blocked(TabId, String),
    /// La página pidió cerrarse (`window.close()`); wry ya ha destruido su ventana.
    CloseRequested(TabId),
    /// Atajo que la página ve antes que la aplicación (vk, ctrl, shift, alt) y si al final lo usó (ver `KEY_JS`).
    KeyAsk(TabId, u32, bool, bool, bool),
    KeyAnswer(TabId, bool),
    /// Mayús+clic en un enlace (ventana nueva pedida con Mayús): abrir en el mininavegador (ver `mini/`).
    MiniBrowser(TabId, String),
    /// La página abrió una ventana y se le entregó el webview de reserva (conserva `window.opener`): (reserva, url, quien la abre).
    Adopt(TabId, String, TabId),
    /// El ratón tocó un borde de la página: "top" (barra superior colapsable) o "left" (barra lateral oculta).
    Edge(TabId, &'static str),
    /// Reproductor flotante (`assets/fpip.js`): "open", "close", "back", "drag", "size:<esquina>" (ver `fpip.rs`).
    FPip(TabId, String),
    /// El webview ha recibido el foco del teclado (clic dentro de la página): cierra los menús de la interfaz.
    Focus(TabId),
    /// Mensaje de extensiones desde la página (`surf-ext-…`) y URL de la página que lo manda.
    Ext(String, String),
    /// Descargas, permisos, aplicaciones externas, menú de página, zoom, buscar (ver `plumb/`).
    Plumb(TabId, crate::plumb::Ev),
    /// Ciclo de vida de la pestaña: fallos del proceso, estado de la página, suspensión (ver `life/`).
    Life(TabId, crate::life::LifeEvent),
}

/// Script de página: avisa cuando el ratón llega al borde superior o izquierdo (la interfaz no ve el ratón sobre la web).
const EDGE_JS: &str = r#"(()=>{ if (window.top!==window || window.__surfEdge) return; window.__surfEdge=1; let last=0;
addEventListener('mousemove', e=>{ const z = e.clientY<=4 ? 'top' : (e.clientX<=6 ? 'left' : ''); if(!z) return; const n=Date.now(); if(n-last<150) return; last=n;
try{ window.ipc.postMessage('surf-edge:'+z); }catch(_){} }, {passive:true, capture:true}); })();"#;

/// Reproductor flotante con el estilo de Surf en vez de la imagen dentro de imagen de Chromium (ver `fpip.rs`).
const FPIP_JS: &str = include_str!("../assets/fpip.js");

/// Script de página: Mayús+clic en un enlace → mininavegador (como Surf), sin abrir la ventana nueva del motor.
const MINI_JS: &str = r#"(()=>{ if (window.top!==window || window.__surfMini) return; window.__surfMini=1;
addEventListener('click', e=>{ if(!e.shiftKey||e.ctrlKey||e.metaKey||e.altKey||e.button!==0) return;
const a=e.target&&e.target.closest&&e.target.closest('a[href]'); if(!a) return; const u=a.href; if(!/^(https?|file):/i.test(u)) return;
e.preventDefault(); e.stopImmediatePropagation(); try{ window.ipc.postMessage('surf-mini:'+u); }catch(_){} }, true); })();"#;

/// Script de página: dice si la página usó (`preventDefault`) un atajo que también es de la aplicación. Se mira cuando
/// han pasado todos los manejadores. La aplicación solo lo escucha si está esperando esa tecla.
const KEY_JS: &str = r#"(()=>{ if (window.__surfKeys) return; window.__surfKeys=1;
addEventListener('keydown', e=>{ if(!e.isTrusted||!e.ctrlKey||e.altKey||e.repeat||!'yefporc'.includes((e.key||'-').toLowerCase())) return;
setTimeout(()=>{ try{ window.top.ipc.postMessage('surf-key:'+(e.defaultPrevented?1:0)); }catch(_){} },0); }, true); })();"#;

pub type Queue = Rc<RefCell<VecDeque<WebEvent>>>;

pub struct WebTab {
    pub view: WebView,
    pub hwnd: HWND,
}

/// Para llamar SIEMPRE justo antes de soltar una vista web. WebView2 (visto en 158.0.4370.61) deja sin soltar una
/// referencia al proceso de red por cada controlador que se cierra estando visible; oculto antes, no deja ninguna.
/// Medido con `tools/fugamin` (`conwry venm` pierde una por cierre, `conwry venmh` cero).
pub fn hide_before_close(view: &WebView) {
    let _ = view.set_visible(false);
}

impl Drop for WebTab {
    fn drop(&mut self) {
        hide_before_close(&self.view);
    }
}

impl WebTab {
    pub fn core(&self) -> ICoreWebView2 {
        self.view.webview()
    }
}

/// Webview de reserva listo para entregarse como «ventana nueva» de una página.
pub type Spare = Rc<RefCell<Option<(TabId, ICoreWebView2)>>>;

pub struct Web {
    env: Option<ICoreWebView2Environment>,
    pub spare: Spare,
    ctx: WebContext,
    pub queue: Queue,
    repaint: egui::Context,
    browser_args: String,
    /// Pestañas de bienvenida de las extensiones tras importar (ver `glue::quiet`).
    pub quiet: crate::glue::quiet::Shared,
    /// Extensiones activas en el motor (todo salvo el webview oculto de la importación).
    extensions: bool,
}

impl Web {
    /// Argumentos del navegador de WebView2 (los mismos para todos los webviews y para el entorno precreado).
    pub fn browser_args() -> String {
        // `--no-first-run --no-default-browser-check`: ninguna pantalla de bienvenida ni aviso de «navegador
        // predeterminado» del motor (WebView2 no los enseña, pero así queda dicho; ver `glue`).
        // Cuantos menos rastreos mejor: sin SmartScreen (mandaría a Microsoft las direcciones visitadas) y
        // sin las llamadas de experimentos y medición de Edge (`config.edge.skype.com`, `ecs.nel.measure.office.net`;
        // comprobado con `--log-net-log`). Siguen las actualizaciones de componentes: certificados revocados y Widevine.
        let mut browser_args = String::from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --no-first-run --no-default-browser-check --disable-background-networking --disable-domain-reliability");
        // Solo con un perfil de pruebas (`SURF_PROFILE`): el de verdad nunca se abre a la depuración remota.
        if let (Ok(port), Some(_)) = (std::env::var("SURF_CDP"), std::env::var_os("SURF_PROFILE")) {
            browser_args.push_str(&format!(" --remote-debugging-port={port}"));
        }
        if std::env::var_os("SURF_IMPORT_OFFLINE_TEST").is_some() {
            // Solo pruebas: el motor web no sale a la red (ni páginas ni extensiones con lo importado): ningún nombre
            // se resuelve salvo el propio equipo y todo pasa por un proxy que no existe.
            browser_args.push_str(" --host-resolver-rules=\"MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1\" --proxy-server=127.0.0.1:9");
        }
        browser_args
    }

    /// Carpeta de datos del motor web.
    pub fn data_dir(profile: &std::path::Path) -> std::path::PathBuf {
        profile.join("web")
    }

    pub fn new(profile: &std::path::Path, repaint: egui::Context) -> Self {
        let browser_args = Self::browser_args();
        Self {
            env: None,
            spare: Rc::new(RefCell::new(None)),
            ctx: WebContext::new(Some(Self::data_dir(profile))),
            queue: Rc::new(RefCell::new(VecDeque::new())),
            repaint,
            browser_args,
            quiet: Default::default(),
            extensions: true,
        }
    }

    /// Motor sin extensiones (webview oculto de la importación: ver `import::host`). Las extensiones ya instaladas en
    /// el perfil del motor arrancarían con él y, al reinstalarse tras reemplazar `ext/`, abrirían sus páginas de
    /// bienvenida en ventanas sueltas del propio WebView2 (fuera de la app) cuando el webview oculto ya se ha cerrado.
    pub fn skip_extensions(&mut self) {
        self.extensions = false;
    }

    pub fn create(&mut self, parent: &impl HasWindowHandle, id: TabId, url: &str) -> Result<WebTab, String> {
        let push = {
            let q = self.queue.clone();
            let ctx = self.repaint.clone();
            move |ev: WebEvent| {
                q.borrow_mut().push_back(ev);
                ctx.request_repaint();
            }
        };
        let (p1, p2, p3, p4) = (push.clone(), push.clone(), push.clone(), push.clone());
        let p_life = push.clone();
        let spare = self.spare.clone();
        // Lo que wry no cuenta de cada ventana nueva: si la pidió el usuario y qué página (lo apunta `hook_events`, cuyo
        // manejador corre después del de wry y antes de que wry llame al cierre de abajo). En orden de llegada.
        let asked: Asked = Rc::default();
        let asked_cb = asked.clone();
        let quiet = self.quiet.clone();
        quiet.borrow_mut().start(std::time::Instant::now());
        let mut b = WebViewBuilder::new_with_web_context(&mut self.ctx)
            .with_visible(false)
            .with_additional_browser_args(self.browser_args.clone())
            .with_browser_extensions_enabled(self.extensions)
            .with_browser_accelerator_keys(true)
            .with_document_title_changed_handler(move |t| p1(WebEvent::Title(id, t)))
            .with_on_page_load_handler(move |ev, _url| {
                p2(match ev {
                    PageLoadEvent::Started => WebEvent::LoadStart(id),
                    PageLoadEvent::Finished => WebEvent::LoadEnd(id),
                })
            })
            .with_initialization_script(EDGE_JS)
            .with_initialization_script(MINI_JS)
            .with_initialization_script(KEY_JS)
            .with_initialization_script(crate::ext::store_script())
            .with_initialization_script(crate::life::page::LIFE_JS)
            .with_initialization_script(FPIP_JS)
            .with_ipc_handler(move |req| match req.body().as_str() {
                // Solo desde YouTube (el único sitio donde se pone, de momento).
                m if m.starts_with("surf-fpip:") => {
                    let uri = req.uri().to_string();
                    let host = url::Url::parse(&uri).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
                    if host == "youtube.com" || host.ends_with(".youtube.com") {
                        p4(WebEvent::FPip(id, m["surf-fpip:".len()..].to_owned()));
                    }
                }
                "surf-edge:top" => p4(WebEvent::Edge(id, "top")),
                "surf-edge:left" => p4(WebEvent::Edge(id, "left")),
                // Cualquier página puede mandar esto: solo direcciones que ella misma podría abrir y con el usuario delante.
                m if m.starts_with("surf-mini:") => {
                    let url = &m["surf-mini:".len()..];
                    if crate::plumb::external::page_may_open(&req.uri().to_string(), url) && crate::glue::quiet::system_input_recent() {
                        p4(WebEvent::MiniBrowser(id, url.to_owned()));
                    }
                }
                "surf-key:1" => p4(WebEvent::KeyAnswer(id, true)),
                "surf-key:0" => p4(WebEvent::KeyAnswer(id, false)),
                m if m.starts_with("surf-ext-") => p4(WebEvent::Ext(m.to_owned(), req.uri().to_string())),
                m if m.starts_with("surf-life:") => p4(WebEvent::Life(id, crate::life::LifeEvent::Ipc(m.to_owned()))),
                _ => {}
            })
            .with_new_window_req_handler(move |url, _f| {
                let (user, from) = asked_cb.borrow_mut().pop_front().unwrap_or((true, String::new()));
                // Tras importar: las páginas de bienvenida de las extensiones no se abren (`glue::quiet`).
                if quiet.borrow().active(std::time::Instant::now()) && crate::glue::quiet::system_input_recent() {
                    quiet.borrow_mut().user_input(std::time::Instant::now());
                }
                if quiet.borrow_mut().swallow(&url, std::time::Instant::now()) {
                    return wry::NewWindowResponse::Deny;
                }
                // `window.open("mailto:…")` y similares: no es una ventana, es otra aplicación (pregunta `plumb`).
                if crate::plumb::external::is_external(&url) {
                    p3(WebEvent::Plumb(id, crate::plumb::Ev::External { uri: url, origin: Some(crate::plumb::permissions::origin_of(&from)), user }));
                    return wry::NewWindowResponse::Deny;
                }
                if !crate::plumb::external::page_may_open(&from, &url) {
                    return wry::NewWindowResponse::Deny;
                }
                // Sin gesto del usuario, una página no abre ventanas (como cualquier navegador). Las extensiones sí.
                if !user && matches!(from.split(':').next(), Some("http" | "https" | "file" | "data" | "blob")) {
                    p3(WebEvent::Blocked(id, url));
                    return wry::NewWindowResponse::Deny;
                }
                // Mayús+clic en un enlace: Surf lo abre en el mininavegador (disposición `new-window`).
                let down = |k: i32| unsafe { (GetKeyState(k) as u16 & 0x8000) != 0 };
                if down(VK_SHIFT.0 as i32) && !down(VK_CONTROL.0 as i32) {
                    p3(WebEvent::MiniBrowser(id, url));
                    return wry::NewWindowResponse::Deny;
                }
                // Con reserva: la ventana nueva ES ese webview (login con ventana emergente, window.opener…).
                match spare.borrow_mut().take() {
                    Some((sid, webview)) => {
                        p3(WebEvent::Adopt(sid, url, id));
                        wry::NewWindowResponse::Create { webview }
                    }
                    None => {
                        p3(WebEvent::NewTab(id, url));
                        wry::NewWindowResponse::Deny
                    }
                }
            });
        // Toda espera de WebView2 en este hilo va acotada y nunca anidada (ver `webguard`).
        let guard = crate::webguard::Guard::enter()?;
        if self.env.is_none() {
            // Entorno pedido al arrancar (`life::startup::prewarm`): el navegador ya está en marcha.
            self.env = crate::life::startup::take_environment();
            crate::life::startup::wait_warm();
            if guard.cancelled() {
                return Err(format!("{} al arrancar en {} s", crate::webguard::TIMEOUT, crate::webguard::LIMIT.as_secs()));
            }
        }
        if let Some(env) = &self.env {
            b = b.with_environment(env.clone());
        }
        let built = b.build_as_child(parent);
        crate::webguard::created();
        if guard.cancelled() {
            return Err(format!("{} en {} s", crate::webguard::TIMEOUT, crate::webguard::LIMIT.as_secs()));
        }
        drop(guard);
        let view = built.map_err(|e| e.to_string())?;
        if self.env.is_none() {
            self.env = Some(view.environment());
        }
        let hwnd = view.hwnd();
        crate::life::startup::note_browser(&view.webview());
        crate::life::startup::release_warm();
        unsafe { hook_events(&view, id, push.clone(), asked).map_err(|e| e.to_string())? };
        unsafe { crate::plumb::hook(&view, id, push).map_err(|e| e.to_string())? };
        crate::life::page::hook(&view, id, p_life, crate::life::page::current_yt());
        // La navegación inicial se pide aparte: con `with_url` se perdía en el segundo webview creado seguido.
        // Sin URL = webview de reserva (se queda en blanco hasta que una página lo adopte).
        if !url.is_empty() {
            view.load_url(url).map_err(|e| e.to_string())?;
        }
        Ok(WebTab { view, hwnd })
    }

    /// Para las demás vistas web de la aplicación (editor de notas): mismo contexto, entorno y argumentos que las páginas.
    pub(crate) fn shared(&mut self) -> (&mut WebContext, Option<ICoreWebView2Environment>, String) {
        if self.env.is_none() {
            // Acotado (ver `webguard`); si ya hay otra espera en curso, sin entorno: lo crea wry.
            if let Ok(_guard) = crate::webguard::Guard::enter() {
                self.env = crate::life::startup::take_environment();
                crate::life::startup::wait_warm();
            }
        }
        (&mut self.ctx, self.env.clone(), self.browser_args.clone())
    }

    /// El proceso del navegador terminó: el entorno ya no sirve y el próximo webview crea uno nuevo.
    pub(crate) fn reset_environment(&mut self) {
        self.env = None;
    }

    /// Si una de esas vistas se creó antes que ninguna página, su entorno pasa a ser el de todas.
    pub(crate) fn adopt_environment(&mut self, view: &WebView) {
        if self.env.is_none() {
            self.env = Some(view.environment());
        }
    }
}

impl Web {
    /// Entorno del motor (después del primer webview).
    pub fn environment(&self) -> Option<ICoreWebView2Environment> {
        self.env.clone()
    }

    /// Constructor de webviews del mismo entorno y perfil, para los emergentes de extensiones (las extensiones las
    /// carga y sincroniza `crate::ext`).
    pub fn popup_builder(&mut self) -> Option<WebViewBuilder<'_>> {
        let env = self.env.clone()?;
        Some(
            WebViewBuilder::new_with_web_context(&mut self.ctx)
                .with_environment(env)
                .with_additional_browser_args(self.browser_args.clone())
                .with_browser_extensions_enabled(true)
                .with_browser_accelerator_keys(true),
        )
    }
}

/// Ventanas nuevas pedidas y aún sin contestar: (la pidió el usuario, dirección del marco que la pide).
type Asked = Rc<RefCell<VecDeque<(bool, String)>>>;

unsafe fn hook_events(view: &WebView, id: TabId, push: impl Fn(WebEvent) + Clone + 'static, asked: Asked) -> windows::core::Result<()> {
    let wv: ICoreWebView2 = view.webview();
    let controller: ICoreWebView2Controller = view.controller();
    let mut token = 0i64;

    if let Ok(s) = wv.Settings().and_then(|s| s.cast::<ICoreWebView2Settings8>()) {
        let _ = s.SetIsReputationCheckingRequired(false);
    }
    // Sin la página de error de Edge (con su logo): la de Surf se pinta encima (life/ui.rs).
    if let Ok(s) = wv.Settings() {
        let _ = s.SetIsBuiltInErrorPageEnabled(false);
    }
    // Sin el autocompletar de formularios de Edge (su desplegable oscuro no se puede pintar como Surf, y el Surf
    // original, en Electron, no lo tenía). Las contraseñas tampoco las guarda el motor: para eso están las extensiones.
    if let Ok(s) = wv.Settings().and_then(|s| s.cast::<ICoreWebView2Settings4>()) {
        let _ = s.SetIsGeneralAutofillEnabled(false);
        let _ = s.SetIsPasswordAutosaveEnabled(false);
    }

    wv.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut user = BOOL(0);
            let _ = args.IsUserInitiated(&mut user);
            let from = args
                .cast::<ICoreWebView2NewWindowRequestedEventArgs3>()
                .and_then(|a| a.OriginalSourceFrameInfo())
                .and_then(|f| {
                    let mut s = PWSTR::null();
                    f.Source(&mut s)?;
                    Ok(take_pwstr(s))
                })
                .unwrap_or_default();
            asked.borrow_mut().push_back((user.as_bool(), from));
            Ok(())
        })),
        &mut token,
    )?;

    // `window.close()`: wry destruye la ventana del webview y nadie más se entera.
    let p = push.clone();
    wv.add_WindowCloseRequested(
        &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            p(WebEvent::CloseRequested(id));
            Ok(())
        })),
        &mut token,
    )?;

    // URL visible (incluye navegación dentro de la misma página: pushState, #ancla).
    let p = push.clone();
    wv.add_SourceChanged(
        &SourceChangedEventHandler::create(Box::new(move |wv, _| {
            if let Some(wv) = wv {
                let mut s = PWSTR::null();
                wv.Source(&mut s)?;
                p(WebEvent::Url(id, take_pwstr(s)));
            }
            Ok(())
        })),
        &mut token,
    )?;

    let p = push.clone();
    wv.add_HistoryChanged(
        &HistoryChangedEventHandler::create(Box::new(move |wv, _| {
            if let Some(wv) = wv {
                let (mut b, mut f) = (BOOL(0), BOOL(0));
                wv.CanGoBack(&mut b)?;
                wv.CanGoForward(&mut f)?;
                p(WebEvent::History(id, b.as_bool(), f.as_bool()));
            }
            Ok(())
        })),
        &mut token,
    )?;

    let p = push.clone();
    wv.add_ContainsFullScreenElementChanged(
        &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |wv, _| {
            if let Some(wv) = wv {
                let mut b = BOOL(0);
                wv.ContainsFullScreenElement(&mut b)?;
                p(WebEvent::Fullscreen(id, b.as_bool()));
            }
            Ok(())
        })),
        &mut token,
    )?;

    if let Ok(wv8) = wv.cast::<ICoreWebView2_8>() {
        let p = push.clone();
        wv8.add_IsDocumentPlayingAudioChanged(
            &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |wv, _| {
                if let Some(wv8) = wv.and_then(|w| w.cast::<ICoreWebView2_8>().ok()) {
                    let mut b = BOOL(0);
                    wv8.IsDocumentPlayingAudio(&mut b)?;
                    p(WebEvent::Audio(id, b.as_bool()));
                }
                Ok(())
            })),
            &mut token,
        )?;
    }

    if let Ok(wv15) = wv.cast::<ICoreWebView2_15>() {
        let p = push.clone();
        wv15.add_FaviconChanged(
            &FaviconChangedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv15) = wv.and_then(|w| w.cast::<ICoreWebView2_15>().ok()) else { return Ok(()) };
                let p = p.clone();
                let mut s = PWSTR::null();
                let uri = wv15.FaviconUri(&mut s).map(|_| take_pwstr(s)).unwrap_or_default();
                let own = matches!(uri.split(':').next(), Some("http" | "https" | "data" | "blob"));
                let page = wv15.clone();
                wv15.GetFavicon(
                    COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
                    &GetFaviconCompletedHandler::create(Box::new(move |res, stream| {
                        if res.is_ok() {
                            if let Some(stream) = stream {
                                let mut out = Vec::new();
                                let mut buf = [0u8; 8192];
                                loop {
                                    let mut read = 0u32;
                                    let hr = stream.Read(buf.as_mut_ptr() as *mut _, buf.len() as u32, Some(&mut read));
                                    if read == 0 || hr.is_err() {
                                        break;
                                    }
                                    out.extend_from_slice(&buf[..read as usize]);
                                    if out.len() > 2_000_000 {
                                        break;
                                    }
                                }
                                if !out.is_empty() {
                                    // Un PDF enseña el icono del visor, no el del sitio: se pregunta qué hay abierto.
                                    let p = p.clone();
                                    page.ExecuteScript(
                                        windows::core::w!("document.contentType"),
                                        &ExecuteScriptCompletedHandler::create(Box::new(move |_, kind| {
                                            p(WebEvent::Favicon(id, std::mem::take(&mut out), own && !kind.contains("/pdf")));
                                            Ok(())
                                        })),
                                    )?;
                                }
                            }
                        }
                        Ok(())
                    })),
                )?;
                Ok(())
            })),
            &mut token,
        )?;
    }

    // Foco: al entrar el teclado en la página se cierran los menús de la interfaz.
    let p = push.clone();
    controller.add_GotFocus(
        &FocusChangedEventHandler::create(Box::new(move |_, _| {
            p(WebEvent::Focus(id));
            Ok(())
        })),
        &mut token,
    )?;

    // Atajos con el foco dentro de la web.
    let p = push.clone();
    controller.add_AcceleratorKeyPressed(
        &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            args.KeyEventKind(&mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                return Ok(());
            }
            let mut vk = 0u32;
            args.VirtualKey(&mut vk)?;
            let down = |k: i32| (GetKeyState(k) as u16 & 0x8000) != 0;
            let (ctrl, shift, alt) = (down(VK_CONTROL.0 as i32), down(VK_SHIFT.0 as i32), down(VK_MENU.0 as i32));
            // Atajos que muchas webs usan para lo suyo (Ctrl+Y, Ctrl+F…): primero la página; si no los usa, la aplicación.
            if crate::shortcuts::action(vk, ctrl, shift, alt).is_some_and(crate::shortcuts::page_first) {
                if let Ok(a2) = args.cast::<ICoreWebView2AcceleratorKeyPressedEventArgs2>() {
                    if a2.SetIsBrowserAcceleratorKeyEnabled(false).is_ok() {
                        let mut st = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                        let _ = args.PhysicalKeyStatus(&mut st);
                        if !st.WasKeyDown.as_bool() {
                            p(WebEvent::KeyAsk(id, vk, ctrl, shift, alt));
                        }
                        return Ok(());
                    }
                }
            }
            if crate::shortcuts::is_app_shortcut(vk, ctrl, shift, alt) {
                args.SetHandled(true)?;
                p(WebEvent::Key(id, vk, ctrl, shift, alt));
            } else if vk == 0x1B && !ctrl && !shift && !alt {
                // Escape sigue llegando a la página; la aplicación solo lo mira (cerrar el mininavegador).
                p(WebEvent::Key(id, vk, ctrl, shift, alt));
            }
            Ok(())
        })),
        &mut token,
    )?;
    Ok(())
}

impl WebTab {
    /// Coloca el webview (píxeles físicos, relativos al área cliente de la ventana).
    pub fn place(&self, x: i32, y: i32, w: i32, h: i32) {
        let _ = self.view.set_bounds(Rect {
            position: PhysicalPosition::new(x, y).into(),
            size: PhysicalSize::new(w.max(1) as u32, h.max(1) as u32).into(),
        });
    }
    pub fn show(&self, on: bool) {
        let _ = self.view.set_visible(on);
    }
    pub fn navigate(&self, url: &str) {
        let _ = self.view.load_url(url);
    }
    pub fn reload(&self) {
        let _ = self.view.reload();
    }
    pub fn back(&self) {
        unsafe {
            let _ = self.view.webview().GoBack();
        }
    }
    pub fn forward(&self) {
        unsafe {
            let _ = self.view.webview().GoForward();
        }
    }
    pub fn stop(&self) {
        unsafe {
            let _ = self.view.webview().Stop();
        }
    }
    pub fn focus(&self) {
        let _ = self.view.focus();
    }
}

