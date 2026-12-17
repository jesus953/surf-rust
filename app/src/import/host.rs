//! Webview oculto para importar desde la línea de órdenes (o en pruebas): una ventana que nunca se muestra y un
//! WebView2 creado con la misma configuración que las pestañas (`web::Web`), parado en `about:blank`.
use std::path::Path;
use std::time::{Duration, Instant};

use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HWND, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, WINDOW_EX_STYLE, WS_OVERLAPPED};

use crate::web::{Web, WebTab};

struct Window(HWND);

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let h = std::num::NonZeroIsize::new(self.0 .0 as isize).ok_or(HandleError::Unavailable)?;
        // SAFETY: la ventana vive tanto como `Window`.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(h))) })
    }
}

/// Despacha los mensajes pendientes del hilo (las respuestas de WebView2 llegan así).
pub fn pump() {
    let mut msg = MSG::default();
    // SAFETY: bucle de mensajes estándar del hilo actual.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Bombea mensajes hasta que `done` devuelva algo o pase `timeout`.
pub fn pump_until<T>(timeout: Duration, mut done: impl FnMut() -> Option<T>) -> Option<T> {
    let t0 = Instant::now();
    loop {
        pump();
        if let Some(v) = done() {
            return Some(v);
        }
        if t0.elapsed() > timeout {
            return None;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

pub struct Host {
    // El orden importa: primero se suelta el webview, luego su entorno y al final la ventana.
    tab: Option<WebTab>,
    web: Option<Web>,
    window: Window,
    browser_pid: u32,
}

impl Host {
    /// Abre el perfil de WebView2 de `profile` (el de la aplicación) sin cargar extensiones ni páginas.
    pub fn open(profile: &Path) -> Result<Self, String> {
        // SAFETY: ventana normal de la clase predefinida STATIC, sin WS_VISIBLE: nunca aparece en pantalla.
        let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("surf-rs import"), WS_OVERLAPPED, 0, 0, 640, 480, None, None, None, None) }.map_err(|e| format!("no se pudo crear la ventana oculta: {e}"))?;
        let window = Window(hwnd);
        let mut web = Web::new(profile, egui::Context::default());
        web.skip_extensions();
        let tab = web.create(&window, u64::MAX, "").map_err(|e| format!("no se pudo abrir WebView2: {e}"))?;
        let mut browser_pid = 0u32;
        // SAFETY: llamada COM sobre el webview recién creado.
        unsafe {
            let _ = tab.core().BrowserProcessId(&mut browser_pid);
        }
        Ok(Self { tab: Some(tab), web: Some(web), window, browser_pid })
    }

    pub fn core(&self) -> Option<ICoreWebView2> {
        self.tab.as_ref().map(WebTab::core)
    }

    /// Como [`Host::close`] pero sin esperar (para la interfaz, que no puede bloquearse): suelta el webview y su entorno
    /// y devuelve el PID del proceso del navegador, para comprobar fotograma a fotograma que ha terminado.
    pub fn begin_close(mut self) -> u32 {
        self.tab = None;
        self.web = None;
        self.browser_pid
    }

    /// Cierra el webview y espera a que el proceso del navegador termine: al salir ordenadamente Chromium vuelca las
    /// cookies a disco. Devuelve `false` si no terminó a tiempo (seguirá cerrándose por su cuenta).
    pub fn close(mut self) -> bool {
        self.tab = None;
        self.web = None;
        pump();
        if self.browser_pid == 0 {
            return false;
        }
        // SAFETY: solo se abre el proceso para esperar a que termine.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, self.browser_pid) else { return true };
            let t0 = Instant::now();
            let mut exited = false;
            while t0.elapsed() < Duration::from_secs(20) {
                if WaitForSingleObject(process, 50) == WAIT_OBJECT_0 {
                    exited = true;
                    break;
                }
                pump();
            }
            let _ = CloseHandle(process);
            exited
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.tab = None;
        self.web = None;
        // SAFETY: la ventana es nuestra y ya no tiene hijos vivos.
        unsafe {
            let _ = DestroyWindow(self.window.0);
        }
    }
}
