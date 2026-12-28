//! Ventana de «imagen dentro de imagen» (PiP) de los vídeos. La crea el motor web en su propio proceso
//! (`msedgewebview2.exe`), así que Windows la trataba como otra aplicación: botón propio en la barra de tareas (y en
//! docks) llamado «Microsoft Edge WebView2» con su icono. Surf Rust la adopta en cuanto aparece: fuera de la barra de
//! tareas (`WS_EX_TOOLWINDOW`) y con el icono de Surf Rust. Sigue en el proceso del motor (no se puede mover), pero ya
//! no parece otro programa.
//!
//! Sin sondeos ni nada residente: un `SetWinEventHook` fuera de contexto, solo para el proceso del motor de esta app,
//! que Windows entrega en el hilo de la interfaz cuando ese proceso crea o enseña una ventana.
use std::cell::RefCell;
use std::collections::HashSet;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClassNameW, GetWindow, GetWindowLongPtrW, IsWindowVisible, LoadImageW, PostMessageW, SetWindowLongPtrW, ShowWindowAsync, EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, GA_ROOT, GWL_EXSTYLE,
    GW_OWNER, HICON, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, OBJID_WINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WINEVENT_OUTOFCONTEXT, WM_SETICON, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

thread_local! {
    /// Procesos del motor ya vigilados (el motor puede reiniciarse con otro PID).
    static WATCHED: RefCell<HashSet<u32>> = RefCell::new(HashSet::new());
    /// Iconos de Surf Rust (pequeño y grande), cargados del recurso del ejecutable la primera vez.
    static ICONS: RefCell<Option<(HICON, HICON)>> = const { RefCell::new(None) };
}

/// Empieza a vigilar las ventanas del proceso del motor `pid` (una vez por proceso). Hilo de la interfaz.
pub fn watch(pid: u32) {
    if pid == 0 || !WATCHED.with(|w| w.borrow_mut().insert(pid)) {
        return;
    }
    // SAFETY: gancho fuera de contexto (no inyecta nada en el otro proceso); vive lo que la app.
    let hook = unsafe { SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, None, Some(on_event), pid, 0, WINEVENT_OUTOFCONTEXT) };
    if hook.is_invalid() {
        WATCHED.with(|w| w.borrow_mut().remove(&pid));
    }
}

unsafe extern "system" fn on_event(_hook: HWINEVENTHOOK, event: u32, hwnd: HWND, id_object: i32, id_child: i32, _thread: u32, _time: u32) {
    if id_object != OBJID_WINDOW.0 || id_child != 0 || hwnd.is_invalid() {
        return;
    }
    unsafe {
        // Solo ventanas de primer nivel sin dueño, de Chromium y siempre encima: la de PiP (las vistas web son hijas
        // de la ventana de Surf Rust, y las herramientas de desarrollo no van siempre encima).
        if GetAncestor(hwnd, GA_ROOT) != hwnd || GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
            return;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut class) as usize;
        if !String::from_utf16_lossy(&class[..n]).starts_with("Chrome_WidgetWin") {
            return;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if ex & WS_EX_TOPMOST.0 as isize == 0 {
            return;
        }
        if ex & WS_EX_TOOLWINDOW.0 as isize == 0 {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize));
            // Si ya se ve, la barra de tareas ya le ha dado botón: se esconde y se vuelve a enseñar (sin activarla)
            // para que lo quite. Asíncrono: es una ventana de otro proceso.
            if event == EVENT_OBJECT_SHOW || IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_HIDE);
                let _ = ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
            }
        }
        if let Some((small, big)) = icons() {
            let _ = PostMessageW(Some(hwnd), WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(small.0 as isize));
            let _ = PostMessageW(Some(hwnd), WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(big.0 as isize));
        }
    }
}

/// Icono del ejecutable (recurso 1, el de `build.rs`) a 16 y 32 px.
fn icons() -> Option<(HICON, HICON)> {
    ICONS.with(|c| {
        if c.borrow().is_none() {
            // SAFETY: recurso propio del ejecutable; los iconos se quedan cargados mientras viva la app.
            unsafe {
                let module = GetModuleHandleW(None).ok()?;
                let load = |size: i32| LoadImageW(Some(module.into()), PCWSTR(1 as *const u16), IMAGE_ICON, size, size, LR_DEFAULTCOLOR).ok().map(|h| HICON(h.0));
                *c.borrow_mut() = Some((load(16)?, load(32)?));
            }
        }
        *c.borrow()
    })
}
