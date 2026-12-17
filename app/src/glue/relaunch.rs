//! Reiniciar la app (reimportar el perfil de Surf, «Recargar aplicación» del menú ☰).
//!
//! La importación tiene que ocurrir con la app cerrada para ese perfil (base de datos y extensiones se instalan por
//! renombrado), así que reimportar = lanzar otra vez el mismo ejecutable con `--surf-reimport=keep|replace` y cerrar
//! esta ventana. El proceso nuevo espera a que este termine (`--relaunch-wait=<pid>`) antes de mirar la instancia
//! única, para no pasarle a este las URL y salir. Las opciones van en un solo argumento `--x=y`: `plumb::single` las
//! ignora al buscar URL.
use std::time::{Duration, Instant};

use crate::import::Existing;

#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub reimport: Option<Existing>,
    pub wait_pid: Option<u32>,
}

pub fn parse(args: &[String]) -> Args {
    let mut out = Args::default();
    for a in args {
        if let Some(v) = a.strip_prefix("--surf-reimport=") {
            out.reimport = match v {
                "replace" => Some(Existing::Replace),
                "keep" => Some(Existing::Keep),
                _ => None,
            };
        } else if let Some(v) = a.strip_prefix("--relaunch-wait=") {
            out.wait_pid = v.parse().ok();
        }
    }
    out
}

pub fn args() -> Args {
    parse(&std::env::args().skip(1).collect::<Vec<_>>())
}

/// Espera (como mucho 30 s) a que termine el proceso `pid` (la instancia que pidió el reinicio).
pub fn wait_for(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    let t0 = Instant::now();
    // SAFETY: solo se abre el proceso para esperar a que termine.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return };
        let _ = WaitForSingleObject(h, 30_000);
        let _ = CloseHandle(h);
    }
    let _ = t0;
    // El candado de instancia única se suelta al morir el proceso; un respiro para el sistema.
    std::thread::sleep(Duration::from_millis(100));
}

/// Lanza otra vez este ejecutable con `extra` (más `--relaunch-wait=<este pid>`), con el mismo entorno.
pub fn spawn(extra: &[String]) -> Result<u32, String> {
    let exe = std::env::current_exe().map_err(|e| format!("no se encuentra el ejecutable: {e}"))?;
    let mut cmd = std::process::Command::new(exe);
    cmd.args(extra).arg(format!("--relaunch-wait={}", std::process::id()));
    let child = cmd.spawn().map_err(|e| format!("no se pudo reiniciar: {e}"))?;
    Ok(child.id())
}

pub fn reimport_arg(e: Existing) -> String {
    format!("--surf-reimport={}", if e == Existing::Replace { "replace" } else { "keep" })
}
