//! Apagado de Windows y fallos inesperados: las dos salidas en las que `on_exit` no llega a ejecutarse.
//!
//! Windows pregunta a cada ventana si puede apagarse (`WM_QUERYENDSESSION`) y luego avisa de que lo hace
//! (`WM_ENDSESSION`); al volver de ese segundo aviso puede matar el proceso. Se guarda todo al preguntar, y en el aviso
//! se espera un momento a que termine lo que falte (el texto del editor de notas llega por mensajes).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, WM_ENDSESSION, WM_QUERYENDSESSION};

static ASKED: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicBool = AtomicBool::new(false);
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// Vigila los avisos de apagado de la ventana principal.
pub fn watch(hwnd: HWND, ctx: egui::Context) {
    let _ = CTX.set(ctx);
    // SAFETY: ventana propia y en su hilo; el procedimiento es una función estática.
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(proc), 0x5355_5246, 0);
    }
}

/// ¿Hay que guardar ya? (Una vez por aviso.)
pub fn take() -> bool {
    PENDING.swap(false, Ordering::SeqCst)
}

fn ask() {
    PENDING.store(true, Ordering::SeqCst);
    if let Some(c) = CTX.get() {
        c.request_repaint();
    }
}

/// Deja trabajar a la interfaz: hasta que haya guardado y 400 ms más (los mensajes del editor), con un tope de 2 s.
fn drain() {
    let start = Instant::now();
    let mut saved: Option<Instant> = None;
    while start.elapsed() < Duration::from_secs(2) && saved.is_none_or(|t| t.elapsed() < Duration::from_millis(400)) {
        let mut msg = MSG::default();
        // SAFETY: bucle de mensajes normal en el hilo de la ventana.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if saved.is_none() && !PENDING.load(Ordering::SeqCst) {
            saved = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_QUERYENDSESSION => {
            ASKED.store(true, Ordering::SeqCst);
            ask();
            return LRESULT(1);
        }
        WM_ENDSESSION if w.0 != 0 => {
            if !ASKED.swap(false, Ordering::SeqCst) {
                ask();
            }
            drain();
            return LRESULT(0);
        }
        // Otro programa canceló el apagado: se sigue como si nada.
        WM_ENDSESSION => ASKED.store(false, Ordering::SeqCst),
        _ => {}
    }
    DefSubclassProc(hwnd, msg, w, l)
}

/// Los fallos inesperados quedan escritos en `<perfil>/panic.log` (el `.exe` no tiene consola donde verlos).
pub fn log_panics(path: std::path::PathBuf) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let fresh = std::fs::metadata(&path).is_ok_and(|m| m.len() > 500_000);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&path) {
            let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let _ = writeln!(f, "[{when}] {info}\n{}\n", std::backtrace::Backtrace::force_capture());
        }
        before(info);
    }));
}
