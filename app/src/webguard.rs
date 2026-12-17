//! Que crear un webview no pueda colgar la interfaz.
//!
//! **La causa** (reproducida: al activar la tercera pestaña sin cargar la interfaz se quedaba quieta, 0 % de CPU y
//! «respondiendo»): WebView2, mientras atiende uno de sus mensajes en nuestro hilo, hace una llamada COM saliente. El
//! bucle modal de COM despacha entonces el `WM_PAINT` de la ventana principal; winit no está dentro de su manejador, así
//! que eframe pinta un fotograma *anidado* dentro de la llamada de WebView2. Si ese fotograma crea un webview, wry
//! espera el controlador con `wait_with_pump`, pero WebView2 no puede terminarlo hasta que vuelva su llamada, que está
//! debajo en la misma pila: interbloqueo para siempre.
//!
//! (Disparador visto por rev1: Escape en la barra de comandos deja el foco en la página; al ocultarla para enseñar otra
//! pestaña sin cargar, WebView2 no termina de crear la siguiente. Su arreglo va en `main.rs::output_hook`.)
//!
//! **Red de seguridad** (esto): toda creación va dentro de [`Guard`]. Un vigía corta la espera a los [`LIMIT`] (manda
//! `WM_QUIT` al hilo, que hace volver el `wait_with_pump` de wry/webview2-com con error; la creación falla y se
//! reintenta en el fotograma siguiente, que ya funciona porque la llamada de WebView2 de debajo ha terminado); una
//! creación anidada falla al momento; y si la misma pestaña se corta dos veces seguidas se enseña la página de error
//! con «Recargar» en vez de volver a esperar ([`give_up`]).
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, PostThreadMessageW, MSG, PM_REMOVE, WM_QUIT};

/// Lo más que se espera a WebView2 en el hilo de la interfaz.
pub const LIMIT: Duration = Duration::from_secs(8);

#[derive(Clone, Copy)]
struct Entry {
    since: Instant,
    cancelled: bool,
}

/// Esperas en curso por hilo (el de la interfaz; en las pruebas, varios a la vez).
static STATE: Mutex<Option<HashMap<u32, Entry>>> = Mutex::new(None);
static WATCHDOG: std::sync::Once = std::sync::Once::new();

fn with<R>(f: impl FnOnce(&mut HashMap<u32, Entry>) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

fn tid() -> u32 {
    unsafe { GetCurrentThreadId() }
}

/// Espera acotada de WebView2 en curso (crear un webview, el entorno, el calentamiento).
pub struct Guard {
    tid: u32,
}

impl Guard {
    /// `Err` si este hilo ya está esperando (fotograma anidado): mejor fallar y reintentar.
    pub fn enter() -> Result<Self, String> {
        let t = tid();
        let nested = with(|m| {
            if m.contains_key(&t) {
                return true;
            }
            m.insert(t, Entry { since: Instant::now(), cancelled: false });
            false
        });
        if nested {
            return Err("creación anidada de webview (se reintenta en el siguiente fotograma)".into());
        }
        WATCHDOG.call_once(|| {
            let _ = std::thread::Builder::new().name("surf-vigia-webview".into()).spawn(watchdog);
        });
        Ok(Self { tid: t })
    }

    /// ¿La cortó el vigía?
    pub fn cancelled(&self) -> bool {
        with(|m| m.get(&self.tid).is_some_and(|e| e.cancelled))
    }
}

/// Respiro entre el final de una creación y el principio de la siguiente. Crear un webview justo detrás de otro deja a
/// WebView2 sin contestar (visto en 158 con tres `window.open` seguidos: dos esperas de 8 s en todas las pruebas; con
/// 100 ms o más entre creaciones, ninguna).
pub const GAP: Duration = Duration::from_millis(250);

static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Se acaba de crear (o de intentar crear) un webview.
pub fn created() {
    if let Ok(mut l) = LAST.lock() {
        *l = Some(Instant::now());
    }
}

/// Lo que falta para poder crear otro webview (`None` = ya se puede).
pub fn rest() -> Option<Duration> {
    let since = LAST.lock().ok().and_then(|l| *l)?.elapsed();
    GAP.checked_sub(since).filter(|d| !d.is_zero())
}

impl Drop for Guard {
    fn drop(&mut self) {
        let cancelled = with(|m| m.remove(&self.tid).is_some_and(|e| e.cancelled));
        if cancelled {
            // El `WM_QUIT` del vigía no debe llegar al bucle de winit (cerraría la app): se retira si sigue en la cola.
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, None, WM_QUIT, WM_QUIT, PM_REMOVE).as_bool() {}
            }
        }
    }
}

fn watchdog() {
    loop {
        std::thread::sleep(Duration::from_millis(250));
        // Con el cerrojo tomado: `Drop` no puede quitar la entrada entre la comprobación y el envío.
        with(|m| {
            for (t, e) in m.iter_mut() {
                if !e.cancelled && e.since.elapsed() > LIMIT {
                    e.cancelled = true;
                    crate::life::startup::mark(format!("motor web: sin respuesta en {} s; se corta la espera", LIMIT.as_secs()));
                    unsafe {
                        let _ = PostThreadMessageW(*t, WM_QUIT, WPARAM(0), LPARAM(0));
                    }
                }
            }
        });
    }
}

/// Texto de los errores de espera cortada (para distinguirlos de los fallos normales, que se reintentan sin más).
pub const TIMEOUT: &str = "el motor web no respondió";

pub fn is_timeout(err: &str) -> bool {
    err.starts_with(TIMEOUT)
}

thread_local! {
    static STRIKES: RefCell<HashMap<u64, u32>> = RefCell::new(HashMap::new());
}

/// Apunta un fallo al crear el webview de la pestaña `id`. `true` = rendirse (segundo corte seguido): enseñar la
/// página de error en vez de reintentar y congelar otros 8 s.
pub fn give_up(id: u64, err: &str) -> bool {
    if !is_timeout(err) {
        return false;
    }
    STRIKES.with(|s| {
        let mut s = s.borrow_mut();
        let n = s.entry(id).or_insert(0);
        *n += 1;
        if *n >= 2 {
            s.remove(&id);
            true
        } else {
            false
        }
    })
}

/// Creación buena: se olvidan los fallos de esa pestaña.
pub fn succeeded(id: u64) {
    STRIKES.with(|s| {
        s.borrow_mut().remove(&id);
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn gives_up_after_two_timeouts_in_a_row() {
        let t = format!("{} en 8 s", super::TIMEOUT);
        assert!(!super::give_up(7, "0x8007139F"), "los fallos normales se reintentan siempre");
        assert!(!super::give_up(7, &t));
        super::succeeded(7);
        assert!(!super::give_up(7, &t), "tras una creación buena se empieza de cero");
        assert!(super::give_up(7, &t));
        assert!(!super::give_up(7, &t), "después de rendirse, otra oportunidad (Recargar)");
    }

    #[test]
    fn nested_wait_fails_at_once() {
        let g = super::Guard::enter().unwrap();
        assert!(super::Guard::enter().is_err());
        assert!(!g.cancelled());
        drop(g);
        assert!(super::Guard::enter().is_ok());
    }
}
