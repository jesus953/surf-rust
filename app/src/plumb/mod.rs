//! Fontanería del navegador, parte A: descargas, permisos, protocolos externos, buscar en la página, zoom, menú de
//! clic derecho de la página, agente de usuario, instancia única y URL en la línea de órdenes, imprimir.
//!
//! Agente de usuario: no se toca. Surf (parche 35) quita de su UA los «Surf/x» y «Electron/x» para presentar el UA
//! normal de su motor; el UA por defecto de WebView2 ya es el de su motor (Chromium/Edge) sin marcas de la aplicación,
//! así que el resultado equivale. No se copia el truco de Surf de hacerse pasar por Firefox en `accounts.google.com`
//! (es un disfraz por sitio).
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use webview2_com::Microsoft::Web::WebView2::Win32::*;

use crate::web::TabId;

mod app;
pub mod downloads;
pub mod external;
pub mod find;
mod hook;
pub mod menu;
mod native_menu;
mod notify;
pub mod permissions;
pub mod prompt;
pub mod single;
pub mod zoom;

pub use hook::hook;

/// Eventos de WebView2 para la fontanería (`WebEvent::Plumb`).
pub enum Ev {
    ContextMenu(ICoreWebView2ContextMenuRequestedEventArgs, ICoreWebView2Deferral),
    DownloadStarting(ICoreWebView2DownloadStartingEventArgs, ICoreWebView2Deferral),
    /// Cambió el estado de una descarga (se repasan todas).
    DownloadChanged,
    Permission(ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2Deferral),
    /// `alert`, `confirm`, `prompt` o el aviso de salir de la página (`beforeunload`): los pinta Surf Rust, no Edge.
    ScriptDialog(ICoreWebView2ScriptDialogOpeningEventArgs, ICoreWebView2Deferral),
    /// Notificación de la web (`new Notification(…)`): la enseña Surf Rust (`notify.rs`), no Edge. (origen, notificación)
    Notification(String, ICoreWebView2Notification),
    /// La página cerró la suya (`notification.close()`).
    NotificationClosed(u64),
    /// Una página quiere abrir otra aplicación. `origin = None`: se deduce de la pestaña.
    External { uri: String, origin: Option<String>, user: bool },
    Zoom(f64),
    Navigated(String),
    FindCount(i32),
    FindActive(i32),
    /// Texto seleccionado en la página (JSON de `getSelection().toString()`), para la barra de búsqueda.
    Selection(String),
    /// Terminó una navegación (para los webviews ocultos de descarga).
    Loaded,
    /// La navegación principal falló (`COREWEBVIEW2_WEB_ERROR_STATUS`): página de error propia (life/ui.rs).
    LoadFailed(i32),
    /// Dirección del elemento multimedia bajo el ratón (JSON), para el menú abierto con esa marca.
    MenuSrc(u64, String),
}

impl std::fmt::Debug for Ev {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Ev::ContextMenu(..) => "ContextMenu",
            Ev::DownloadStarting(..) => "DownloadStarting",
            Ev::DownloadChanged => "DownloadChanged",
            Ev::Permission(..) => "Permission",
            Ev::ScriptDialog(..) => "ScriptDialog",
            Ev::Notification(..) => "Notification",
            Ev::NotificationClosed(..) => "NotificationClosed",
            Ev::External { .. } => "External",
            Ev::Zoom(_) => "Zoom",
            Ev::Navigated(_) => "Navigated",
            Ev::FindCount(_) => "FindCount",
            Ev::FindActive(_) => "FindActive",
            Ev::Selection(_) => "Selection",
            Ev::Loaded => "Loaded",
            Ev::LoadFailed(_) => "LoadFailed",
            Ev::MenuSrc(..) => "MenuSrc",
        };
        write!(f, "plumb::Ev::{name}")
    }
}

/// Menú de clic derecho a la espera de que el usuario elija.
struct PendingMenu {
    token: u64,
    tab: TabId,
    args: ICoreWebView2ContextMenuRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
    /// Órdenes nativas que ofrecía WebView2: (nombre, CommandId, activa).
    native: Vec<(String, i32, bool)>,
    target: menu::Target,
    /// Filas del menú nativo (spec 27) y dónde se pidió (puntos de egui, en la ventana principal).
    items: Vec<crate::kit::context_menu::Item>,
    pos: egui::Pos2,
    /// Se espera un poco a la dirección de la imagen/vídeo antes de enseñarlo (`MenuSrc`).
    since: Instant,
    wants_src: bool,
}

/// Pregunta en cola (permiso o aplicación externa).
enum Ask {
    Permission { tab: TabId, origin: String, kind: permissions::Kind, reqs: Vec<(ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2Deferral)> },
    External { origin: String, proto: String, url: String },
    Script { tab: TabId, args: ICoreWebView2ScriptDialogOpeningEventArgs, deferral: ICoreWebView2Deferral },
}

/// Descarga de una URL pedida por la aplicación (`downloadURL` de Electron): un webview oculto del mismo perfil la
/// abre; si la respuesta es una descarga, llega por `DownloadStarting`; si la página se muestra (una imagen, un
/// HTML), un script la vuelve a pedir y la entrega como descarga (`fetch` → `blob:` → `<a download>`).
struct Fetcher {
    view: crate::web::WebTab,
    save_as: bool,
    /// URL pedida (la de la descarga puede ser `blob:`).
    url: String,
    started: bool,
    until: Instant,
}

/// «Guardar … como…» esperando a que el usuario elija dónde.
struct SaveAsWait {
    tab: TabId,
    args: ICoreWebView2DownloadStartingEventArgs,
    deferral: ICoreWebView2Deferral,
    url: String,
    mime: String,
    name: String,
}

pub struct Plumb {
    pub perms: permissions::Store,
    pub external: external::Store,
    pub zoom: zoom::ZoomMemory,
    /// Zoom actual de cada pestaña (el último que puso la aplicación o el motor) y su sitio.
    tab_zoom: HashMap<TabId, f64>,
    tab_site: HashMap<TabId, String>,
    /// Indicador de zoom: (pestaña, porcentaje, hasta cuándo).
    zoom_badge: Option<(TabId, u32, Instant)>,
    find: Option<find::FindBar>,
    /// Ctrl+F con la barra ya abierta: si no hay selección, se cierra (como Surf).
    find_reselect: bool,
    menu: Option<PendingMenu>,
    menu_seq: u64,
    /// Solo pruebas (`{"plumb":"hold:1"}`): el menú de página no se enseña y espera a `pick:` (un menú nativo
    /// bloquea el hilo y el control de pruebas no llega a él).
    hold_menu: bool,
    pub downloads: Vec<downloads::Download>,
    next_download: u64,
    save_waits: HashMap<u64, SaveAsWait>,
    save_rx: Option<Receiver<(u64, Option<PathBuf>)>>,
    save_tx: Option<std::sync::mpsc::Sender<(u64, Option<PathBuf>)>>,
    fetchers: HashMap<TabId, Fetcher>,
    /// Webviews de pestañas cerradas con una descarga a medias: ocultos hasta que termine (sin ellos, el motor deja de
    /// avisar y el archivo se queda sin guardar del todo).
    parked: HashMap<TabId, crate::web::WebTab>,
    asks: VecDeque<Ask>,
    dialog: Option<prompt::Dialog>,
    /// Notificaciones de las webs a la vista.
    notes: Vec<notify::Note>,
    next_note: u64,
    /// Hay que devolver el teclado a la página al cerrar la pregunta / la barra.
    refocus: bool,
    instance_rx: Option<Receiver<Vec<String>>>,
    queue: Option<crate::web::Queue>,
    repaint: egui::Context,
    /// Zona de la página en el último fotograma (para colocar el menú y los flotantes).
    web_rect: egui::Rect,
    last_poll: Instant,
}

/// Zona de trabajo (sin la barra de tareas) del monitor de la ventana principal, en puntos.
pub(crate) fn work_area_pts(main: Option<windows::Win32::Foundation::HWND>, ppp: f32) -> Option<egui::Rect> {
    notify::work_area(main, ppp)
}

impl Plumb {
    /// La pestaña estrena webview: su zoom vuelve a ser el de fábrica hasta que se le ponga el del sitio.
    pub fn fresh_view(&mut self, id: TabId) {
        self.tab_zoom.remove(&id);
        self.tab_site.remove(&id);
    }

    pub fn new(profile: &std::path::Path, repaint: egui::Context) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self {
            perms: permissions::Store::load(profile),
            external: external::Store::load(profile),
            zoom: Default::default(),
            tab_zoom: HashMap::new(),
            tab_site: HashMap::new(),
            zoom_badge: None,
            find: None,
            find_reselect: false,
            menu: None,
            menu_seq: 0,
            hold_menu: false,
            downloads: Vec::new(),
            next_download: 1,
            save_waits: HashMap::new(),
            save_rx: Some(rx),
            save_tx: Some(tx),
            fetchers: HashMap::new(),
            parked: HashMap::new(),
            asks: VecDeque::new(),
            dialog: None,
            notes: Vec::new(),
            next_note: 0,
            refocus: false,
            instance_rx: None,
            queue: None,
            repaint,
            web_rect: egui::Rect::NOTHING,
            last_poll: Instant::now(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::shortcuts::{action, is_app_shortcut, Action, PageCmd};

    #[test]
    fn page_shortcuts_like_surf() {
        assert_eq!(action('F' as u32, true, false, false), Some(Action::Page(PageCmd::Find)));
        assert_eq!(action('P' as u32, true, false, false), Some(Action::Page(PageCmd::Print)));
        // «+» (VK_OEM_PLUS, también con Mayús en el teclado de EE. UU.), «+» del teclado numérico, «-» y «0».
        assert_eq!(action(0xBB, true, false, false), Some(Action::Page(PageCmd::ZoomIn)));
        assert_eq!(action(0xBB, true, true, false), Some(Action::Page(PageCmd::ZoomIn)));
        assert_eq!(action(0x6B, true, false, false), Some(Action::Page(PageCmd::ZoomIn)));
        assert_eq!(action(0xBD, true, false, false), Some(Action::Page(PageCmd::ZoomOut)));
        assert_eq!(action(0x30, true, false, false), Some(Action::Page(PageCmd::ZoomReset)));
        assert_eq!(action(0x60, true, false, false), Some(Action::Page(PageCmd::ZoomReset)));
        // Se los queda la aplicación (no el buscador ni la impresión ni el zoom propios de WebView2).
        assert!(is_app_shortcut('F' as u32, true, false, false));
        assert!(is_app_shortcut(0xBD, true, false, false));
        // Sin Ctrl no son atajos; Ctrl+1 sigue siendo «pestaña 1».
        assert_eq!(action('F' as u32, false, false, false), None);
        assert_eq!(action(0x31, true, false, false), Some(Action::SelectTab(0)));
    }
}
