//! Instancia única y URL en la línea de órdenes.
//!
//! Surf (`requestSingleInstanceLock` + `second-instance` en `index.jsc`): una segunda ejecución entrega sus argumentos
//! a la ventana abierta y se cierra. Aquí: un mutex con nombre por perfil (dos perfiles distintos sí pueden convivir) y
//! una tubería con nombre que atiende un hilo de la propia aplicación mientras está abierta (nada residente: muere con
//! el proceso). La segunda instancia manda las URL (JSON) y sale; la primera las abre como pestañas y se trae al frente.
//!
//! Navegador predeterminado: no se registra nada (eso es cosa del futuro instalador). Lo que haría falta está en
//! `ENTREGA.md` (ProgID `SurfRustHTML` con `shell\open\command = "surf-rs.exe" --single-argument %1`, `Capabilities`
//! y `RegisteredApplications`); `--single-argument` ya se entiende aquí.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_PIPE_CONNECTED, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_INBOUND};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};
use windows::Win32::System::Threading::CreateMutexW;

/// Tope de lo que se acepta por la tubería.
const MAX_MSG: usize = 64 * 1024;

/// FNV-1a de la ruta del perfil (en minúsculas): da nombres estables por perfil.
fn profile_hash(profile: &Path) -> String {
    let s = profile.to_string_lossy().to_lowercase().replace('/', "\\");
    let s = s.trim_end_matches('\\');
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn pipe_name(profile: &Path) -> String {
    format!(r"\\.\pipe\surf-rs-{}", profile_hash(profile))
}

/// ¿Esta URL se puede abrir desde fuera? Solo web y archivos locales (nada de `javascript:`, `data:`, `mailto:`…).
fn acceptable(url: &str) -> bool {
    match url::Url::parse(url) {
        Ok(u) => matches!(u.scheme(), "http" | "https" | "file") && url.len() < 8192,
        Err(_) => false,
    }
}

/// URL que piden los argumentos (sin el nombre del programa). Admite URL web, rutas de archivo (relativas a `cwd`) y
/// `--single-argument <todo lo demás>` (como Chrome cuando es el navegador predeterminado). Las opciones (`-x`, `--x`)
/// se ignoran; lo que no sea web ni archivo, también.
pub fn parse_args(args: &[String], cwd: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut items: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--single-argument" {
            let rest = args[i + 1..].join(" ");
            if !rest.trim().is_empty() {
                items.push(rest);
            }
            break;
        }
        // `--import <perfil>` lleva valor (lo atiende `import::cli` antes de llegar aquí).
        if a == "--import" || a == "--profile" || a == "--only" {
            i += 2;
            continue;
        }
        if !a.starts_with('-') {
            items.push(a.clone());
        }
        i += 1;
    }
    for raw in items {
        let s = raw.trim().trim_matches('"');
        if s.is_empty() {
            continue;
        }
        let lower = s.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("file:") {
            if acceptable(s) {
                out.push(s.to_owned());
            }
            continue;
        }
        // ¿Una ruta? (`C:\x.pdf`, `.\x.html`, `\\servidor\x`)
        let p = PathBuf::from(s);
        let p = if p.is_absolute() { p } else { cwd.join(p) };
        if p.exists() {
            if let Ok(u) = url::Url::from_file_path(&p) {
                out.push(u.to_string());
            }
            continue;
        }
        // `www.algo.com` sin esquema.
        if !s.contains(char::is_whitespace) && !s.contains([':', '@']) && s.contains('.') && !s.contains('\\') && url::Url::parse(&format!("https://{s}")).is_ok_and(|u| u.host_str().is_some_and(|h| h.contains('.'))) {
            out.push(format!("https://{s}"));
        }
    }
    out
}

/// URL de la línea de órdenes de este proceso.
pub fn startup_urls() -> Vec<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    parse_args(&args, &cwd)
}

/// Candado de instancia única de este proceso (handle y nombre).
static LOCK: std::sync::Mutex<Option<(isize, String)>> = std::sync::Mutex::new(None);

/// Al salir: suelta el candado, para que abrir Surf otra vez no hable con una instancia que ya se está cerrando.
pub fn release() {
    if let Some((h, _)) = LOCK.lock().ok().and_then(|l| l.clone()) {
        unsafe {
            let _ = CloseHandle(windows::Win32::Foundation::HANDLE(h as *mut _));
        }
    }
}

/// Tras `release`: ¿ha arrancado ya otra instancia con este perfil? Si no, se vuelve a tomar el candado.
pub fn taken_by_another() -> bool {
    let Some((_, name)) = LOCK.lock().ok().and_then(|l| l.clone()) else { return true };
    let h = unsafe { CreateMutexW(None, false, &HSTRING::from(name)) };
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    h.is_err() || already
}

/// Al arrancar: si ya hay una ventana con este perfil, le entrega las URL y devuelve el código de salida.
/// Si no, se queda el mutex (hasta que acabe el proceso) y devuelve `None`.
pub fn handoff(profile: &Path) -> Option<i32> {
    if std::env::var_os("SURF_MULTI_INSTANCE").is_some() {
        return None;
    }
    let name = HSTRING::from(format!("Local\\surf-rs-{}", profile_hash(profile)));
    let handle = unsafe { CreateMutexW(None, false, &name) };
    let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    match handle {
        Ok(h) if !already => {
            // Abierto mientras viva la app; al salir lo suelta `release`.
            if let Ok(mut l) = LOCK.lock() {
                *l = Some((h.0 as isize, name.to_string()));
            }
            None
        }
        Ok(h) => {
            unsafe {
                let _ = CloseHandle(h);
            }
            let urls = startup_urls();
            Some(if send(profile, &urls) { 0 } else { 1 })
        }
        // Sin mutex (raro): arranque normal.
        Err(_) => None,
    }
}

/// Manda las URL a la instancia abierta (espera hasta 3 s a que la tubería esté libre).
fn send(profile: &Path, urls: &[String]) -> bool {
    let name = HSTRING::from(pipe_name(profile));
    let body = serde_json::to_vec(urls).unwrap_or_else(|_| b"[]".to_vec());
    // Que la otra instancia pueda ponerse delante (la ventana en primer plano es la nuestra ahora mismo).
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
    }
    for _ in 0..30 {
        let h = unsafe { CreateFileW(&name, GENERIC_WRITE.0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) };
        match h {
            Ok(h) => {
                let mut written = 0u32;
                let ok = unsafe { WriteFile(h, Some(&body), Some(&mut written), None) }.is_ok();
                unsafe {
                    let _ = CloseHandle(h);
                }
                return ok && written as usize == body.len();
            }
            Err(_) => unsafe {
                let _ = WaitNamedPipeW(&name, 100);
                std::thread::sleep(std::time::Duration::from_millis(100));
            },
        }
    }
    false
}

/// Hilo que atiende la tubería mientras la aplicación está abierta. Cada mensaje es una lista de URL (puede ir vacía:
/// entonces solo hay que traer la ventana al frente).
pub fn serve(profile: &Path, repaint: egui::Context) -> Receiver<Vec<String>> {
    let (tx, rx) = channel();
    let name = HSTRING::from(pipe_name(profile));
    let _ = std::thread::Builder::new().name("surf-instancia".into()).spawn(move || loop {
        let pipe: HANDLE = unsafe { CreateNamedPipeW(&name, PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 0, MAX_MSG as u32, 0, None) };
        if pipe.is_invalid() {
            return;
        }
        let connected = unsafe { ConnectNamedPipe(pipe, None) }.is_ok() || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        if connected {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let mut n = 0u32;
                let ok = unsafe { ReadFile(pipe, Some(&mut chunk), Some(&mut n), None) }.is_ok();
                if !ok || n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n as usize]);
                if buf.len() > MAX_MSG {
                    buf.clear();
                    break;
                }
            }
            let urls: Vec<String> = serde_json::from_slice::<Vec<String>>(&buf).unwrap_or_default().into_iter().filter(|u| acceptable(u)).take(50).collect();
            if tx.send(urls).is_err() {
                return;
            }
            repaint.request_repaint();
        }
        unsafe {
            let _ = DisconnectNamedPipe(pipe);
            let _ = CloseHandle(pipe);
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn urls_from_arguments() {
        let cwd = std::env::temp_dir();
        assert_eq!(parse_args(&s(&["https://example.com/a?b=1"]), &cwd), ["https://example.com/a?b=1"]);
        assert_eq!(parse_args(&s(&["--flag", "http://127.0.0.1:8080/x", "-y"]), &cwd), ["http://127.0.0.1:8080/x"]);
        assert_eq!(parse_args(&s(&["www.example.com"]), &cwd), ["https://www.example.com"]);
        // Nunca esquemas peligrosos ni cosas que no son URL.
        assert!(parse_args(&s(&["javascript:alert(1)", "data:text/html,x", "mailto:a@b.c", "hola mundo", "noexiste"]), &cwd).is_empty());
        // Chrome como predeterminado: `--single-argument %1` (la URL puede llevar espacios).
        assert_eq!(parse_args(&s(&["--single-argument", "https://a.com/x y"]), &cwd), ["https://a.com/x y"]);
        assert_eq!(parse_args(&s(&["--import", "C:\\perfil", "https://a.com"]), &cwd), ["https://a.com"]);
        assert_eq!(parse_args(&s(&["\"https://a.com\""]), &cwd), ["https://a.com"]);
    }

    #[test]
    fn file_paths_become_file_urls() {
        let dir = std::env::temp_dir().join(format!("plumbA-args-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("página de prueba.html");
        std::fs::write(&f, b"<p>x</p>").unwrap();
        let out = parse_args(&s(&[f.to_str().unwrap()]), Path::new("C:\\"));
        assert_eq!(out.len(), 1);
        assert!(out[0].starts_with("file:///"), "{}", out[0]);
        assert!(out[0].ends_with("p%C3%A1gina%20de%20prueba.html"), "{}", out[0]);
        // Relativa al directorio actual.
        let out = parse_args(&s(&["página de prueba.html"]), &dir);
        assert_eq!(out.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_per_profile() {
        assert_eq!(profile_hash(Path::new("C:\\A\\perfil")), profile_hash(Path::new("c:/a/PERFIL/")));
        assert_ne!(profile_hash(Path::new("C:\\A\\perfil")), profile_hash(Path::new("C:\\B\\perfil")));
        assert!(pipe_name(Path::new("C:\\x")).starts_with(r"\\.\pipe\surf-rs-"));
    }

    #[test]
    fn pipe_round_trip() {
        // Un perfil inventado: tubería propia de la prueba.
        let profile = std::env::temp_dir().join(format!("plumbA-pipe-{}", std::process::id()));
        let ctx = egui::Context::default();
        let rx = serve(&profile, ctx);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(send(&profile, &s(&["https://example.com/", "javascript:alert(1)"])));
        let got = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        assert_eq!(got, ["https://example.com/"]);
        assert!(send(&profile, &[]));
        assert!(rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap().is_empty());
    }
}
