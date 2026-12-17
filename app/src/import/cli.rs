//! Importación desde la línea de órdenes, para probar sin interfaz:
//!
//! ```text
//! surf-rs --import <perfil de Surf> [--profile <perfil de destino>] [--dry-run] [--replace] [--only a,b,…]
//! ```
//! - `--dry-run`: dice qué haría y no escribe nada en el destino (tampoco toca WebView2).
//! - `--replace`: lo que la copia ya tenga propio se sustituye por lo de Surf (con respaldo en `import-backup/`).
//!   Sin él, lo propio de la copia se respeta y solo se trae lo que falte.
//! - `--only`: partes sueltas (`datos,archivos,historial,escritorios,pestanas,fondo,ajustes,claves,extensiones,
//!   datos-extensiones,cookies,sitios`).
//!
//! Solo imprime recuentos. Código de salida: 0 bien, 1 alguna parte falló, 2 no se pudo empezar.
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::host::{pump_until, Host};
use super::inject::{Injector, Inventory};
use super::{Category, CategoryReport, Event, Existing, Options, Report};

/// Salida de texto: la estándar si está redirigida y, si no (el ejecutable es de subsistema gráfico), la consola
/// desde la que se lanzó.
struct Out(Option<Box<dyn Write>>);

impl Out {
    fn new() -> Self {
        use windows::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
        // SAFETY: consultas de consola del propio proceso.
        let redirected = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }.is_ok_and(|h| !h.is_invalid() && !h.0.is_null());
        if redirected {
            return Self(Some(Box::new(std::io::stdout())));
        }
        // SAFETY: solo se engancha a la consola del proceso padre, si la hay.
        if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok() {
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
                return Self(Some(Box::new(f)));
            }
        }
        Self(None)
    }
    fn line(&mut self, text: &str) {
        if let Some(w) = &mut self.0 {
            let _ = writeln!(w, "{text}");
            let _ = w.flush();
        }
    }
}

fn describe(r: &CategoryReport) -> String {
    let counts: Vec<String> = r.counts.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let mut s = format!("  {:<44} {}", r.category.label(), r.status.label());
    if !counts.is_empty() {
        s.push_str(&format!("\n      {}", counts.join("  ")));
    }
    for n in &r.notes {
        s.push_str(&format!("\n      · {n}"));
    }
    s
}

struct Args {
    source: PathBuf,
    dest: PathBuf,
    dry_run: bool,
    replace: bool,
    only: Option<Vec<Category>>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut it = args.iter();
    let (mut source, mut dest, mut dry_run, mut replace, mut only) = (None, None, false, false, None);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--import" => source = Some(PathBuf::from(it.next().ok_or("falta la carpeta después de --import")?)),
            "--profile" => dest = Some(PathBuf::from(it.next().ok_or("falta la carpeta después de --profile")?)),
            "--dry-run" => dry_run = true,
            "--replace" => replace = true,
            "--only" => {
                let list = it.next().ok_or("falta la lista después de --only")?;
                let cats: Result<Vec<Category>, String> = list.split(',').filter(|s| !s.is_empty()).map(|s| Category::parse(s).ok_or_else(|| format!("parte desconocida: {s}"))).collect();
                only = Some(cats?);
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }
    Ok(Args { source: source.ok_or("falta --import <perfil de Surf>")?, dest: dest.unwrap_or_else(crate::profile_dir), dry_run, replace, only })
}

/// Si la línea de órdenes pide importar, lo hace y devuelve el código de salida; si no, `None` (arranque normal).
pub fn maybe_run() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|a| a == "--import") {
        return None;
    }
    let mut out = Out::new();
    let a = match parse(&args) {
        Ok(a) => a,
        Err(e) => {
            out.line(&format!("surf-rs --import: {e}\nuso: surf-rs --import <perfil de Surf> [--profile <destino>] [--dry-run] [--replace] [--only partes]"));
            return Some(2);
        }
    };
    let opts = Options { source: a.source, dest: a.dest, dry_run: a.dry_run, existing: if a.replace { Existing::Replace } else { Existing::Keep }, only: a.only };
    out.line(&format!(
        "Importar perfil de Surf{}\n  origen:  {}\n  destino: {}\n  lo que ya tenga la copia: {}",
        if opts.dry_run { " — ENSAYO (no se escribe nada)" } else { "" },
        opts.source.display(),
        opts.dest.display(),
        if a.replace { "se sustituye (con respaldo)" } else { "se respeta" }
    ));
    let mut last = Instant::now();
    let outcome = {
        let out = &mut out;
        super::run(&opts, &mut |ev| match ev {
            Event::Stage(_, text) => out.line(&format!("· {text}")),
            Event::Progress { category: Category::Files, done, total } if total > 0 => {
                if last.elapsed() >= Duration::from_secs(2) || done == total {
                    last = Instant::now();
                    out.line(&format!("    {} %  ({} de {} MB)", done * 100 / total, done >> 20, total >> 20));
                }
            }
            Event::Progress { .. } => {}
            // Las cookies se enseñan al final, ya con el resultado de pasarlas a WebView2.
            Event::Finished(r) if r.category == Category::Cookies => {}
            Event::Finished(r) => out.line(&describe(&r)),
        })
    };
    let mut outcome = match outcome {
        Ok(o) => o,
        Err(e) => {
            out.line(&format!("No se ha importado nada: {e}"));
            return Some(2);
        }
    };
    // Cookies → WebView2, con un webview oculto parado en about:blank.
    let (mut injected, mut persisted) = (None, None);
    let cookies = std::mem::take(&mut outcome.cookies);
    if !opts.dry_run && !cookies.is_empty() {
        out.line("· Pasando las sesiones a WebView2…");
        match Host::open(&opts.dest) {
            Ok(host) => {
                let result = host.core().ok_or_else(|| "webview sin núcleo".to_string()).and_then(|core| Injector::begin(&core, cookies, outcome.cookie_mode)).map(|mut inj| pump_until(Duration::from_secs(90), || inj.poll()));
                match result {
                    Ok(Some(r)) => injected = Some(r),
                    Ok(None) => out.line("    WebView2 no contestó a tiempo"),
                    Err(e) => out.line(&format!("    {e}")),
                }
                // Cierre ordenado: Chromium vuelca las cookies al salir. Después se reabre y se cuenta lo que quedó.
                let exited = host.close();
                if injected.is_some() && exited {
                    if let Ok(host) = Host::open(&opts.dest) {
                        if let Some(core) = host.core() {
                            if let Ok(mut inv) = Inventory::begin(&core) {
                                persisted = pump_until(Duration::from_secs(30), || inv.poll()).and_then(Result::ok).map(|(n, _, _)| n);
                            }
                        }
                        host.close();
                    }
                }
            }
            Err(e) => out.line(&format!("    {e}")),
        }
    }
    let had_cookies = outcome.report.get(Category::Cookies).is_some();
    if let Err(e) = super::finish(&opts.dest, &mut outcome.report, injected.as_ref(), persisted) {
        out.line(&format!("no se pudo guardar el informe: {e}"));
    }
    if had_cookies {
        if let Some(r) = outcome.report.get(Category::Cookies) {
            out.line(&describe(r));
        }
    }
    summary(&mut out, &outcome.report);
    Some(if outcome.report.failures() > 0 { 1 } else { 0 })
}

fn summary(out: &mut Out, report: &Report) {
    out.line("");
    out.line(if report.dry_run { "Resumen del ensayo:" } else { "Resumen:" });
    for r in &report.categories {
        out.line(&format!("  {:<44} {}", r.category.label(), r.status.label()));
    }
    if let Some(b) = &report.backup_dir {
        out.line(&format!("Lo sustituido se ha guardado en {b}"));
    }
    if !report.dry_run {
        out.line(&format!("Informe: {}", Report::path(std::path::Path::new(&report.dest)).display()));
    }
    let failed = report.failures();
    if failed > 0 {
        out.line(&format!("{failed} partes han fallado (ver arriba)."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parses_arguments() {
        let a = parse(&s(&["--import", "C:\\a", "--profile", "D:\\b", "--dry-run", "--only", "cookies,pestanas"])).unwrap();
        assert_eq!((a.source, a.dest, a.dry_run, a.replace), (PathBuf::from("C:\\a"), PathBuf::from("D:\\b"), true, false));
        assert_eq!(a.only, Some(vec![Category::Cookies, Category::Tabs]));
        assert!(parse(&s(&["--import"])).is_err());
        assert!(parse(&s(&["--import", "x", "--only", "nada"])).is_err());
        assert!(parse(&s(&["--import", "x", "--otra"])).is_err());
        assert!(parse(&s(&["--profile", "x"])).is_err());
    }
}
