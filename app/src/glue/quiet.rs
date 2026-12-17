//! Pestañas de bienvenida de las extensiones recién importadas.
//!
//! Al instalarse por primera vez en WebView2, varias extensiones abren su página de bienvenida (`tabs.create` en
//! `runtime.onInstalled`), que aquí llega como «ventana nueva» (`web.rs`, `with_new_window_req_handler`). Tras una
//! importación no son nuevas para el usuario, así que en el primer arranque después de importar se tragan las
//! ventanas nuevas que no ha pedido nadie durante un plazo corto. El filtro se arma solo si la importación trajo
//! extensiones (`first-run.json → welcome_quiet`), y se desarma solo.
//!
//! WebView2 no dice si una ventana nueva la pidió un gesto del usuario (wry no expone `IsUserInitiated`), así que la
//! regla es de tiempo: hasta [`WINDOW`] después de crear el primer webview (cuando `ext` sincroniza las
//! extensiones). Las direcciones `chrome-extension://` (páginas propias de la extensión) se tragan siempre en ese
//! plazo; las web también, salvo que el usuario haya hecho clic en la app hace menos de un segundo.
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Plazo tras el arranque de las extensiones.
pub const WINDOW: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub struct Quiet {
    armed: bool,
    until: Option<Instant>,
    last_user_input: Option<Instant>,
    pub swallowed: usize,
}

pub type Shared = Rc<RefCell<Quiet>>;

impl Quiet {
    pub fn arm(&mut self) {
        self.armed = true;
    }
    /// Empieza a contar el plazo (al crear el primer webview, que es cuando se instalan las extensiones).
    pub fn start(&mut self, now: Instant) {
        if self.armed && self.until.is_none() {
            self.until = Some(now + WINDOW);
        }
    }
    pub fn user_input(&mut self, now: Instant) {
        self.last_user_input = Some(now);
    }
    pub fn active(&self, now: Instant) -> bool {
        self.armed && self.until.is_none_or(|u| now < u)
    }
    /// ¿Tragarse esta ventana nueva?
    pub fn swallow(&mut self, url: &str, now: Instant) -> bool {
        if !self.active(now) {
            return false;
        }
        let ext_page = url.starts_with("chrome-extension://");
        let user = self.last_user_input.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(1));
        let yes = ext_page || !user;
        if yes {
            self.swallowed += 1;
        }
        yes
    }
    /// ¿Ha pasado el plazo? (para desarmar y apuntarlo en `first-run.json`.)
    pub fn expired(&self, now: Instant) -> bool {
        self.armed && self.until.is_some_and(|u| now >= u)
    }
    pub fn disarm(&mut self) {
        self.armed = false;
    }
}
/// ¿Ha tocado el usuario el ratón o el teclado hace menos de 1 s? (`GetLastInputInfo`, de todo el escritorio). Los
/// clics dentro de una página no pasan por egui: sin esto, un emergente que el usuario abre en una web durante el
/// plazo tras importar se tragaba como si fuera una bienvenida de extensión.
pub fn system_input_recent() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut li = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: estructura propia con su tamaño.
    if !unsafe { GetLastInputInfo(&mut li) }.as_bool() {
        return false;
    }
    // `GetTickCount` en 32 bits, como `dwTime` (la resta envuelve bien).
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
    now.wrapping_sub(li.dwTime) < 1000
}

