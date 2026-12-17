//! Descargas: reglas de nombre, destino, textos de los avisos y el estado de cada descarga viva.
//!
//! Surf (proceso principal `will-download` + renderer `onRequestDownloadPath`, `main.read.js`): cada descarga se guarda
//! como **recurso de «Mis cosas»** (`createResource(mime, …, {name, sourceURI}, [savedWithAction=download])`, el fichero
//! va directamente a la ruta del recurso) y, con «Guardar descargas en la carpeta de descargas del sistema»
//! (`save_to_user_downloads`, por defecto sí), al terminar se copia a la carpeta de descargas del sistema. Aviso de
//! carga «Descargando "x"...» → «Descargando "x" (40%)...» → «¡"x" guardado en Mis cosas!» (o «en el contexto activo»
//! si `save_to_active_context` lo metió en uno). No hay lista ni gestor de descargas: solo avisos. Nunca se abre ni se
//! ejecuta nada descargado.
//!
//! Diferencia deliberada: Surf copia a Descargas con `path.join(descargas, nombre)` y **sobrescribe** lo que hubiera;
//! aquí se añade « (1)», « (2)»… como Chromium para no pisar archivos del usuario.
use std::path::{Path, PathBuf};

use webview2_com::Microsoft::Web::WebView2::Win32::*;

use crate::i18n::Lang;
use crate::web::TabId;

/// Caracteres que Windows no admite en un nombre de archivo.
const ILLEGAL: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
/// Largo máximo del nombre (con extensión); deja margen para « (99)» y para la ruta de la carpeta.
pub const MAX_NAME: usize = 180;

/// Limpia el nombre propuesto por el servidor: sin carpetas, sin caracteres prohibidos ni de control, sin puntos o
/// espacios al final, sin nombres reservados de Windows y con un largo razonable. Nunca devuelve una cadena vacía.
pub fn sanitize_filename(raw: &str) -> String {
    // Solo el último componente: nunca se sale de la carpeta de destino.
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let mut s: String = last.chars().map(|c| if ILLEGAL.contains(&c) || c.is_control() { '_' } else { c }).collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_owned();
    if s.chars().all(|c| c == '.' || c == '_' || c == ' ') {
        s.clear();
    }
    if s.is_empty() {
        return "descarga".to_owned();
    }
    let (stem, ext) = split_ext(&s);
    const RESERVED: [&str; 22] = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"];
    let mut stem = stem.to_owned();
    // Windows mira lo que hay antes del PRIMER punto («NUL.tar.gz» también es el dispositivo NUL).
    let device = stem.split('.').next().unwrap_or("").trim();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(device)) {
        stem.insert(0, '_');
    }
    // Recorte por caracteres (no por bytes) conservando la extensión.
    let ext: String = ext.chars().take(20).collect();
    let room = MAX_NAME.saturating_sub(ext.chars().count()).max(1);
    if stem.chars().count() > room {
        stem = stem.chars().take(room).collect::<String>().trim_end().to_owned();
    }
    if stem.is_empty() {
        stem.push_str("descarga");
    }
    format!("{stem}{ext}")
}

/// Parte un nombre en (base, extensión con el punto). Un punto inicial («.gitignore») no cuenta como extensión.
pub fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Ruta libre dentro de `dir`: si ya existe, «nombre (1).ext», «nombre (2).ext»… como Chromium.
pub fn unique_path(dir: &Path, name: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let first = dir.join(name);
    if !exists(&first) {
        return first;
    }
    let (stem, ext) = split_ext(name);
    for n in 1..10_000u32 {
        let p = dir.join(format!("{stem} ({n}){ext}"));
        if !exists(&p) {
            return p;
        }
    }
    dir.join(format!("{stem} ({}){ext}", std::process::id()))
}

/// Nombre tal como lo enseña Surf en los avisos (`mI` en el bundle): base de más de 30 caracteres → 30 + «[...]» + ext.
pub fn display_name(name: &str) -> String {
    let Some(i) = name.rfind('.') else { return name.to_owned() };
    let (stem, ext) = (&name[..i], &name[i..]);
    if stem.chars().count() > 30 {
        format!("{}[...]{}", stem.chars().take(30).collect::<String>(), ext)
    } else {
        name.to_owned()
    }
}

/// Dónde acaba una descarga.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// Como Surf: recurso de «Mis cosas» (y copia en Descargas si el ajuste lo pide).
    Stuff { resource: String, copy_to_downloads: bool },
    /// Sin almacén de «Mis cosas» disponible: directamente en la carpeta de descargas.
    Folder,
    /// «Guardar … como…»: donde eligió el usuario.
    SaveAs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Progress,
    Paused,
    Done,
    Interrupted,
    Cancelled,
}

/// Destino que se nombra en el aviso final.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dest {
    Stuff,
    ActiveContext,
    Folder(String),
}

fn pick(lang: Lang, es: String, en: String) -> String {
    if lang == Lang::En {
        en
    } else {
        es
    }
}

/// Texto del aviso para cada estado (los de Surf; en español, los de nuestra traducción).
pub fn toast_text(lang: Lang, state: State, name: &str, received: u64, total: Option<u64>, dest: &Dest) -> String {
    let n = display_name(name);
    match state {
        State::Progress => match total.filter(|t| *t > 0) {
            // Surf: Math.round(recibidos/total·100) y solo si queda entre 0 y 100.
            Some(t) if received <= t => {
                let p = ((received as f64 / t as f64) * 100.0).round() as u32;
                pick(lang, format!("Descargando \"{n}\" ({p}%)..."), format!("Downloading \"{n}\" ({p}%)..."))
            }
            _ => pick(lang, format!("Descargando \"{n}\"..."), format!("Downloading \"{n}\"...")),
        },
        State::Paused => pick(lang, format!("Descarga de \"{n}\" en pausa"), format!("Download of \"{n}\" paused")),
        State::Done => match dest {
            Dest::Stuff => pick(lang, format!("¡\"{n}\" guardado en Mis cosas!"), format!("\"{n}\" saved to your stuff!")),
            Dest::ActiveContext => pick(lang, format!("¡\"{n}\" guardado en el contexto activo!"), format!("\"{n}\" saved to active context!")),
            Dest::Folder(f) => pick(lang, format!("\"{n}\" guardado en {f}"), format!("\"{n}\" saved to {f}")),
        },
        State::Interrupted => pick(lang, format!("Descarga de \"{n}\" interrumpida"), format!("Download of \"{n}\" interrupted")),
        State::Cancelled => pick(lang, format!("Descarga de \"{n}\" cancelada"), format!("Download of \"{n}\" cancelled")),
    }
}

/// Texto del aviso cuando no se pudo ni empezar (`download path error` de Surf).
pub fn failed_text(lang: Lang, name: &str) -> String {
    let n = display_name(name);
    pick(lang, format!("La descarga de \"{n}\" ha fallado"), format!("Download of \"{n}\" failed"))
}

/// Carpeta de descargas del sistema (FOLDERID_Downloads) o, si falla, `%USERPROFILE%\Downloads`.
/// Con `SURF_DOWNLOADS` (pruebas) se usa esa carpeta.
pub fn system_downloads_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("SURF_DOWNLOADS") {
        return PathBuf::from(p);
    }
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};
    unsafe {
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None) {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            if !s.is_empty() {
                return PathBuf::from(s);
            }
        }
    }
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("Downloads")
}

/// Copia `src` a la carpeta `dir` con el nombre `name` sin pisar nada. Devuelve la ruta final.
pub fn copy_without_overwrite(src: &Path, dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    // `create_new` evita la carrera entre «no existe» y escribir (otra descarga con el mismo nombre a la vez).
    for _ in 0..5 {
        let dst = unique_path(dir, name, |p| p.exists());
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&dst) {
            Ok(f) => {
                drop(f);
                // `fs::copy` copia también la marca «viene de internet» (`Zone.Identifier`): Windows avisa al abrir un
                // programa descargado, igual que con cualquier navegador.
                return match std::fs::copy(src, &dst) {
                    Ok(_) => Ok(dst),
                    Err(e) => {
                        let _ = std::fs::remove_file(&dst);
                        Err(e)
                    }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("no hay nombre libre"))
}

/// Una descarga viva. `op` es el objeto de WebView2 (solo se toca desde el hilo de la interfaz).
pub struct Download {
    pub id: u64,
    /// Pestaña que la empezó.
    #[allow(dead_code)]
    pub tab: TabId,
    pub url: String,
    pub name: String,
    /// Donde escribe WebView2.
    pub path: PathBuf,
    #[allow(dead_code)]
    pub mime: String,
    pub mode: Mode,
    pub received: u64,
    pub total: Option<u64>,
    pub state: State,
    pub toast: u64,
    /// Copia en la carpeta de descargas del sistema (al terminar, si se hizo).
    pub copied: Option<PathBuf>,
    /// El usuario pulsó «Cancelar» (WebView2 lo comunica como interrupción).
    pub cancel_asked: bool,
    /// Ya se procesó el final (recurso, copia, aviso).
    pub finished: bool,
    pub op: Option<ICoreWebView2DownloadOperation>,
}

impl Download {
    pub fn active(&self) -> bool {
        matches!(self.state, State::Progress | State::Paused)
    }

    /// Lee del objeto de WebView2 el progreso y el estado. Devuelve true si cambió algo.
    pub fn refresh(&mut self) -> bool {
        let Some(op) = &self.op else { return false };
        let before = (self.received, self.total, self.state);
        unsafe {
            let (mut got, mut total) = (0i64, 0i64);
            let _ = op.BytesReceived(&mut got);
            let _ = op.TotalBytesToReceive(&mut total);
            self.received = got.max(0) as u64;
            self.total = (total > 0).then_some(total as u64);
            let mut st = COREWEBVIEW2_DOWNLOAD_STATE::default();
            if op.State(&mut st).is_ok() {
                self.state = if st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                    State::Done
                } else if st == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
                    let mut why = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
                    let _ = op.InterruptReason(&mut why);
                    if why == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED {
                        State::Paused
                    } else if why == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED || self.cancel_asked {
                        State::Cancelled
                    } else {
                        State::Interrupted
                    }
                } else {
                    // En curso (una pausa llega como interrupción `USER_PAUSED`).
                    State::Progress
                };
            }
        }
        if !self.active() {
            // Terminada: se suelta el objeto COM (y con él sus manejadores).
            self.op = None;
        }
        before != (self.received, self.total, self.state)
    }

    pub fn pause(&mut self) {
        if let Some(op) = &self.op {
            if unsafe { op.Pause() }.is_ok() {
                self.state = State::Paused;
            }
        }
    }
    pub fn resume(&mut self) {
        if let Some(op) = &self.op {
            let mut can = windows::core::BOOL(0);
            unsafe {
                let _ = op.CanResume(&mut can);
                if (can.as_bool() || self.state == State::Paused) && op.Resume().is_ok() {
                    self.state = State::Progress;
                }
            }
        }
    }
    pub fn cancel(&mut self) {
        self.cancel_asked = true;
        if let Some(op) = &self.op {
            unsafe {
                let _ = op.Cancel();
            }
        }
    }
}

/// ¿Es un PDF? Por el tipo MIME o, si el servidor no lo dice bien, por la extensión.
pub fn is_pdf(mime: &str, name: &str) -> bool {
    mime.trim().eq_ignore_ascii_case("application/pdf") || (matches!(mime.trim(), "" | "application/octet-stream" | "binary/octet-stream" | "application/x-download" | "application/force-download") && name.to_lowercase().ends_with(".pdf"))
}

/// ¿Empieza como un PDF? (La cabecera `%PDF-` puede ir dentro del primer KB.)
pub fn looks_like_pdf(path: &Path) -> bool {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(1024).read_to_end(&mut head)).is_ok() && head.windows(5).any(|w| w == b"%PDF-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_keeps_the_internet_mark() {
        let dir = std::env::temp_dir().join(format!("surf-marca-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("recurso");
        std::fs::write(&src, b"hola").unwrap();
        let ads = |p: &Path| PathBuf::from(format!("{}:Zone.Identifier", p.display()));
        std::fs::write(ads(&src), b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let dst = copy_without_overwrite(&src, &dir.join("descargas"), "a.exe").unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"hola");
        assert!(String::from_utf8_lossy(&std::fs::read(ads(&dst)).unwrap()).contains("ZoneId=3"));
        assert!(!looks_like_pdf(&dst));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_strips_paths_and_illegal_chars() {
        assert_eq!(sanitize_filename("informe final.txt"), "informe final.txt");
        assert_eq!(sanitize_filename("..\\..\\con<>:|?*.exe."), "con______.exe");
        assert_eq!(sanitize_filename("C:/Windows/System32/cmd.exe"), "cmd.exe");
        assert_eq!(sanitize_filename("a\u{0}b\tc.txt"), "a_b_c.txt");
        assert_eq!(sanitize_filename("año nuevo — «acta».pdf"), "año nuevo — «acta».pdf");
    }

    #[test]
    fn sanitize_never_empty_and_no_reserved_names() {
        assert_eq!(sanitize_filename(""), "descarga");
        assert_eq!(sanitize_filename("..."), "descarga");
        assert_eq!(sanitize_filename("///"), "descarga");
        assert_eq!(sanitize_filename("???"), "descarga");
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("nul.txt"), "_nul.txt");
        assert_eq!(sanitize_filename("com1.tar.gz"), "_com1.tar.gz");
        assert_eq!(sanitize_filename("console.log"), "console.log");
        assert_eq!(sanitize_filename("  hola.txt  "), "hola.txt");
    }

    #[test]
    fn sanitize_limits_length_keeping_extension() {
        let out = sanitize_filename(&format!("{}.txt", "n".repeat(300)));
        assert_eq!(out.chars().count(), MAX_NAME);
        assert!(out.ends_with(".txt"));
        let out = sanitize_filename(&format!("{}.pdf", "ñ".repeat(300)));
        assert_eq!(out.chars().count(), MAX_NAME);
        assert!(out.ends_with(".pdf"));
    }

    #[test]
    fn unique_path_counts_like_chromium() {
        let dir = Path::new("D:\\Descargas");
        let taken = ["D:\\Descargas\\a.txt", "D:\\Descargas\\a (1).txt", "D:\\Descargas\\sin"];
        let exists = |p: &Path| taken.iter().any(|t| Path::new(t) == p);
        assert_eq!(unique_path(dir, "b.txt", exists), dir.join("b.txt"));
        assert_eq!(unique_path(dir, "a.txt", exists), dir.join("a (2).txt"));
        assert_eq!(unique_path(dir, "sin", exists), dir.join("sin (1)"));
        let exists2 = |p: &Path| p == Path::new("D:\\Descargas\\x.tar.gz");
        assert_eq!(unique_path(dir, "x.tar.gz", exists2), dir.join("x.tar (1).gz"));
    }

    #[test]
    fn copy_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("plumbA-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.bin");
        std::fs::write(&src, b"nuevo").unwrap();
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("a.txt"), b"del usuario").unwrap();
        let p1 = copy_without_overwrite(&src, &out, "a.txt").unwrap();
        assert_eq!(p1, out.join("a (1).txt"));
        assert_eq!(std::fs::read(out.join("a.txt")).unwrap(), b"del usuario");
        assert_eq!(std::fs::read(&p1).unwrap(), b"nuevo");
        let p2 = copy_without_overwrite(&src, &out, "b.txt").unwrap();
        assert_eq!(p2, out.join("b.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn display_name_like_surf() {
        assert_eq!(display_name("corto.zip"), "corto.zip");
        assert_eq!(display_name(&format!("{}.zip", "a".repeat(30))), format!("{}.zip", "a".repeat(30)));
        assert_eq!(display_name(&format!("{}.zip", "a".repeat(31))), format!("{}[...].zip", "a".repeat(30)));
        assert_eq!(display_name("sin_extension"), "sin_extension");
    }

    #[test]
    fn toast_texts() {
        let es = Lang::Es;
        assert_eq!(toast_text(es, State::Progress, "a.zip", 0, None, &Dest::Stuff), "Descargando \"a.zip\"...");
        assert_eq!(toast_text(es, State::Progress, "a.zip", 40, Some(100), &Dest::Stuff), "Descargando \"a.zip\" (40%)...");
        assert_eq!(toast_text(es, State::Progress, "a.zip", 1, Some(3), &Dest::Stuff), "Descargando \"a.zip\" (33%)...");
        assert_eq!(toast_text(es, State::Progress, "a.zip", 200, Some(100), &Dest::Stuff), "Descargando \"a.zip\"...");
        assert_eq!(toast_text(es, State::Done, "a.zip", 1, Some(1), &Dest::Stuff), "¡\"a.zip\" guardado en Mis cosas!");
        assert_eq!(toast_text(es, State::Done, "a.zip", 1, Some(1), &Dest::ActiveContext), "¡\"a.zip\" guardado en el contexto activo!");
        assert_eq!(toast_text(es, State::Done, "a.zip", 1, Some(1), &Dest::Folder("Descargas".into())), "\"a.zip\" guardado en Descargas");
        assert_eq!(toast_text(es, State::Cancelled, "a.zip", 1, Some(1), &Dest::Stuff), "Descarga de \"a.zip\" cancelada");
        assert_eq!(toast_text(es, State::Interrupted, "a.zip", 1, Some(1), &Dest::Stuff), "Descarga de \"a.zip\" interrumpida");
        assert_eq!(toast_text(es, State::Paused, "a.zip", 1, Some(1), &Dest::Stuff), "Descarga de \"a.zip\" en pausa");
        // Los de Surf en inglés, tal cual.
        assert_eq!(toast_text(Lang::En, State::Done, "a.zip", 1, Some(1), &Dest::Stuff), "\"a.zip\" saved to your stuff!");
        assert_eq!(toast_text(Lang::En, State::Progress, "a.zip", 40, Some(100), &Dest::Stuff), "Downloading \"a.zip\" (40%)...");
    }

    #[test]
    fn pdf_detection() {
        assert!(is_pdf("application/pdf", "x"));
        assert!(is_pdf("application/octet-stream", "Acta.PDF"));
        assert!(!is_pdf("application/zip", "a.pdf"));
        assert!(!is_pdf("application/octet-stream", "a.zip"));
    }
}
