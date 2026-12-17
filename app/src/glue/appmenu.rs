//! Menú ☰ de la aplicación (spec 23): en Surf es el menú nativo de Electron (`Menu.popup()` en la posición del
//! cursor, aspecto de Windows 11). Aquí, el mismo menú nativo con Win32 (`TrackPopupMenu`), con las 8 entradas de
//! nivel superior, sus elementos en el mismo orden y los atajos en la etiqueta. Lo que la app no tiene sale
//! desactivado (el motivo está en [`Item::reason`] y en `ENTREGA.md`).
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, SetForegroundWindow, TrackPopupMenu, HMENU, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_TOPALIGN};

use crate::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Cmd {
    Preferences = 1,
    ShowData,
    DefaultBrowser,
    CheckUpdates,
    Invite,
    Quit,
    NewTab,
    CloseTab,
    Screenshot,
    ImportFiles,
    ImportSurf,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
    CopyUrl,
    ToggleTabs,
    ToggleRight,
    ToggleChat,
    ToggleAnnotations,
    TabsOrientation,
    ToggleTheme,
    ZoomReset,
    ZoomIn,
    ZoomOut,
    Fullscreen,
    DevTools,
    Stuff,
    History,
    Reload,
    ForceReload,
    Minimize,
    Maximize,
    CloseWindow,
    Adblocker,
    HistorySwipe,
    ReloadApp,
    ForceReloadApp,
    AppDevTools,
    CheatSheet,
    Changelog,
    Feedback,
    Shortcuts,
}

pub const ALL: [Cmd; 44] = [
    Cmd::Preferences,
    Cmd::ShowData,
    Cmd::DefaultBrowser,
    Cmd::CheckUpdates,
    Cmd::Invite,
    Cmd::Quit,
    Cmd::NewTab,
    Cmd::CloseTab,
    Cmd::Screenshot,
    Cmd::ImportFiles,
    Cmd::ImportSurf,
    Cmd::Cut,
    Cmd::Copy,
    Cmd::Paste,
    Cmd::Delete,
    Cmd::SelectAll,
    Cmd::CopyUrl,
    Cmd::ToggleTabs,
    Cmd::ToggleRight,
    Cmd::ToggleChat,
    Cmd::ToggleAnnotations,
    Cmd::TabsOrientation,
    Cmd::ToggleTheme,
    Cmd::ZoomReset,
    Cmd::ZoomIn,
    Cmd::ZoomOut,
    Cmd::Fullscreen,
    Cmd::DevTools,
    Cmd::Stuff,
    Cmd::History,
    Cmd::Reload,
    Cmd::ForceReload,
    Cmd::Minimize,
    Cmd::Maximize,
    Cmd::CloseWindow,
    Cmd::Adblocker,
    Cmd::HistorySwipe,
    Cmd::ReloadApp,
    Cmd::ForceReloadApp,
    Cmd::AppDevTools,
    Cmd::CheatSheet,
    Cmd::Changelog,
    Cmd::Feedback,
    Cmd::Shortcuts,
];

impl Cmd {
    pub fn from_id(id: u32) -> Option<Cmd> {
        ALL.into_iter().find(|c| *c as u32 == id)
    }
}

/// Estado del que dependen etiquetas y activación.
#[derive(Debug, Clone, Copy, Default)]
pub struct State {
    pub has_tab: bool,
    pub adblocker_on: bool,
    pub history_swipe_on: bool,
}

pub struct Item {
    pub cmd: Cmd,
    pub label: &'static str,
    pub accel: &'static str,
}

impl Item {
    /// `None` = activo; si no, por qué está desactivado.
    pub fn reason(&self, st: &State) -> Option<&'static str> {
        Some(match self.cmd {
            Cmd::DefaultBrowser => "registrarse como navegador predeterminado es cosa del instalador; la app no escribe en el registro",
            Cmd::Invite => "las invitaciones eran del servidor de Deta, que ya no existe (Ajustes dice «no disponible»)",
            Cmd::Screenshot if !st.has_tab => "no hay ninguna página abierta",
            Cmd::ImportFiles => "Mis cosas aún no importa archivos desde un cuadro (sí arrastrándolos)",
            Cmd::ToggleAnnotations => "la barra de anotaciones de Surf no existe en la app",
            Cmd::Adblocker => "Surf traía un bloqueador propio (Ghostery); aquí bloquean las extensiones (uBlock, Adblock)",
            Cmd::HistorySwipe => "el gesto de deslizar para atrás/adelante no existe en la app",
            Cmd::AppDevTools => "la interfaz es nativa (egui): no hay herramientas de desarrollo de la interfaz",
            Cmd::CheatSheet | Cmd::Changelog | Cmd::Feedback | Cmd::Shortcuts => "páginas de Deta que ya no existen (Ajustes dice «no disponible»)",
            Cmd::Cut | Cmd::Copy | Cmd::Paste | Cmd::Delete | Cmd::SelectAll | Cmd::CopyUrl | Cmd::ZoomReset | Cmd::ZoomIn | Cmd::ZoomOut | Cmd::DevTools | Cmd::Reload | Cmd::ForceReload if !st.has_tab => "no hay ninguna página abierta",
            _ => return None,
        })
    }
}

/// Las 8 entradas de Surf con sus elementos (`None` = separador).
pub fn menu(st: &State) -> Vec<(&'static str, Vec<Option<Item>>)> {
    let it = |cmd, label, accel| Some(Item { cmd, label, accel });
    vec![
        (
            "Surf",
            vec![
                it(Cmd::Preferences, tr("Preferencias"), "Ctrl+,"),
                None,
                it(Cmd::ShowData, tr("Mostrar datos de Surf en el Explorador"), ""),
                it(Cmd::DefaultBrowser, tr("Usar como navegador predeterminado"), ""),
                it(Cmd::CheckUpdates, tr("Buscar actualizaciones"), ""),
                it(Cmd::Invite, tr("Invitar a amigos"), ""),
                None,
                it(Cmd::Quit, tr("Salir de Surf"), ""),
            ],
        ),
        (
            tr("Archivo"),
            vec![
                it(Cmd::NewTab, tr("Nueva pestaña"), "Ctrl+T"),
                it(Cmd::CloseTab, tr("Cerrar pestaña"), "Ctrl+W"),
                None,
                it(Cmd::Screenshot, tr("Hacer captura"), "Ctrl+Shift+1"),
                it(Cmd::ImportFiles, tr("Importar archivos"), ""),
                it(Cmd::ImportSurf, tr("Importar marcadores e historial"), ""),
                None,
                it(Cmd::Quit, tr("Salir de Surf"), ""),
            ],
        ),
        (
            tr("Editar"),
            vec![
                it(Cmd::Cut, tr("Cortar"), "Ctrl+X"),
                it(Cmd::Copy, tr("Copiar"), "Ctrl+C"),
                it(Cmd::Paste, tr("Pegar"), "Ctrl+V"),
                it(Cmd::Delete, tr("Borrar"), ""),
                it(Cmd::SelectAll, tr("Seleccionar todo"), "Ctrl+A"),
                None,
                it(Cmd::CopyUrl, tr("Copiar URL"), "Ctrl+Shift+C"),
            ],
        ),
        (
            tr("Ver"),
            vec![
                it(Cmd::ToggleTabs, tr("Mostrar/ocultar pestañas"), "Ctrl+Shift+B"),
                it(Cmd::ToggleRight, tr("Mostrar/ocultar barra lateral derecha"), "Alt+X"),
                it(Cmd::ToggleChat, tr("Mostrar/ocultar chat lateral"), "Ctrl+E"),
                it(Cmd::ToggleAnnotations, tr("Mostrar/ocultar barra de anotaciones"), "Alt+A"),
                None,
                it(Cmd::TabsOrientation, tr("Cambiar orientación de pestañas"), "Ctrl+Shift+Alt+B"),
                it(Cmd::ToggleTheme, tr("Cambiar tema"), ""),
                None,
                it(Cmd::ZoomReset, tr("Tamaño real"), "Ctrl+0"),
                it(Cmd::ZoomIn, tr("Ampliar"), "Ctrl++"),
                it(Cmd::ZoomOut, tr("Reducir"), "Ctrl+-"),
                None,
                it(Cmd::Fullscreen, tr("Pantalla completa"), "F11"),
                it(Cmd::DevTools, tr("Mostrar/ocultar herramientas de desarrollo"), "Ctrl+Shift+I"),
            ],
        ),
        (
            tr("Navegar"),
            vec![
                it(Cmd::Stuff, tr("Mis cosas"), "Ctrl+O"),
                it(Cmd::History, tr("Historial de navegación"), "Ctrl+Y"),
                None,
                it(Cmd::Reload, tr("Recargar pestaña"), "Ctrl+R"),
                it(Cmd::ForceReload, tr("Forzar recarga de la pestaña"), "Ctrl+Shift+R"),
            ],
        ),
        (tr("Ventana"), vec![it(Cmd::Minimize, tr("Minimizar"), ""), it(Cmd::Maximize, tr("Zoom"), ""), it(Cmd::CloseWindow, tr("Cerrar"), "")]),
        (
            tr("Herramientas"),
            vec![
                it(Cmd::Adblocker, if st.adblocker_on { tr("Desactivar bloqueador de anuncios") } else { tr("Activar bloqueador de anuncios") }, ""),
                it(Cmd::HistorySwipe, if st.history_swipe_on { tr("Desactivar gesto de deslizar en el historial") } else { tr("Activar gesto de deslizar en el historial") }, ""),
                None,
                it(Cmd::ReloadApp, tr("Recargar aplicación"), "Ctrl+Alt+R"),
                it(Cmd::ForceReloadApp, tr("Forzar recarga de la aplicación"), "Ctrl+Alt+Shift+R"),
                it(Cmd::AppDevTools, tr("Herramientas de desarrollo de Surf"), "Alt+Shift+I"),
            ],
        ),
        (
            tr("Ayuda"),
            vec![
                it(Cmd::CheatSheet, tr("Abrir chuleta"), "F1"),
                it(Cmd::Changelog, tr("Abrir novedades"), ""),
                None,
                it(Cmd::Feedback, tr("Enviar comentarios"), "Ctrl+Shift+H"),
                it(Cmd::Shortcuts, tr("Atajos de teclado"), ""),
            ],
        ),
    ]
}

/// Abre el menú en la posición del cursor y devuelve lo elegido (bloquea mientras está abierto, como Surf).
pub fn popup(owner: HWND, st: &State) -> Option<Cmd> {
    // SAFETY: menús Win32 creados y destruidos aquí; el dueño es la ventana principal.
    unsafe {
        let root = CreatePopupMenu().ok()?;
        let mut subs: Vec<HMENU> = Vec::new();
        for (title, items) in menu(st) {
            let Ok(sub) = CreatePopupMenu() else { continue };
            for i in items {
                match i {
                    None => {
                        let _ = AppendMenuW(sub, MF_SEPARATOR, 0, None);
                    }
                    Some(i) => {
                        let text = if i.accel.is_empty() { i.label.to_owned() } else { format!("{}\t{}", i.label, i.accel) };
                        let mut flags = MF_STRING;
                        if i.reason(st).is_some() {
                            flags |= MF_GRAYED;
                        }
                        let _ = MF_CHECKED;
                        let _ = AppendMenuW(sub, flags, i.cmd as usize, &HSTRING::from(text));
                    }
                }
            }
            let _ = AppendMenuW(root, MF_POPUP, sub.0 as usize, &HSTRING::from(title));
            subs.push(sub);
        }
        // Solo pruebas: cerrar el menú solo al cabo de N ms (el control de pruebas no puede tocar un menú nativo).
        if let Some(ms) = std::env::var("SURF_TEST_MENU_CANCEL_MS").ok().and_then(|v| v.parse::<u64>().ok()) {
            let h = owner.0 as isize;
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(ms));
                // SAFETY: mensaje a la ventana principal; si ya no existe, no pasa nada.
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(h as *mut _)), windows::Win32::UI::WindowsAndMessaging::WM_CANCELMODE, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0));
            });
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(owner);
        let id = TrackPopupMenu(root, TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN | TPM_TOPALIGN, pt.x, pt.y, None, owner, None);
        // Destruir el menú raíz destruye también los submenús.
        let _ = DestroyMenu(root);
        let _ = subs;
        Cmd::from_id(id.0 as u32)
    }
}
