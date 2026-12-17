//! Enlaces a aplicaciones externas (tidal:, steam:, mailto:…). Port de nuestro parche 22 de Surf
//! (`surf-fixes/22-external-and-ext-diag.js`): pregunta «¿Abrir <App>?» con la casilla «Permitir siempre que <origen>
//! abra enlaces de este tipo», recuerda en `external-protocols.json` (clave `"<origen> <protocolo>"`) y nunca abre los
//! esquemas peligrosos de `NEVER`.
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Esquemas que se quedan dentro del navegador (lista `WEB` del parche 22; `edge:` y `view-source:` son de WebView2).
pub const WEB: &[&str] = &[
    "http:", "https:", "about:", "blob:", "data:", "file:", "chrome:", "chrome-extension:", "devtools:", "surf:", "surflet:", "crx:", "ws:", "wss:",
    "edge:", "view-source:", "extension:", "chrome-untrusted:", "filesystem:",
];
/// Esquemas que nunca se entregan al sistema (lista `NEVER` del parche 22).
pub const NEVER: &[&str] = &[
    "javascript:", "vbscript:", "ms-msdt:", "search-ms:", "search:", "ms-officecmd:", "ms-cxh:", "ms-cxh-full:", "shell:", "res:", "mk:", "hcp:", "its:", "ms-its:",
    "jar:", "ms-help:", "vnd.ms.radio:", "ie.http:", "ie.https:", "nntp:", "afp:", "ms-appinstaller:",
];
/// Esquemas que abren documentos o programas con lo que diga la dirección (Office y similares): se pregunta siempre, sin
/// ofrecer «Permitir siempre».
pub const ALWAYS_ASK: &[&str] = &[
    "ms-word:", "ms-excel:", "ms-powerpoint:", "ms-officeapp:", "ms-access:", "ms-visio:", "ms-project:", "ms-publisher:", "ms-infopath:", "ms-spd:",
    "microsoft-edge:", "ssh:", "telnet:",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Class {
    /// Lo navega el propio navegador.
    Web,
    /// Prohibido: ni se pregunta.
    Never,
    /// Aplicación externa; lleva el protocolo en minúsculas con los dos puntos («tidal:»).
    External(String),
    /// No es una URL.
    Invalid,
}

/// Protocolo de una URL en minúsculas con «:» (lo que da `new URL(url).protocol`).
pub fn protocol_of(url: &str) -> Option<String> {
    let u = url::Url::parse(url.trim()).ok()?;
    Some(format!("{}:", u.scheme().to_ascii_lowercase()))
}

pub fn classify(url: &str) -> Class {
    let Some(p) = protocol_of(url) else { return Class::Invalid };
    if WEB.contains(&p.as_str()) {
        Class::Web
    } else if NEVER.contains(&p.as_str()) {
        Class::Never
    } else {
        Class::External(p)
    }
}

/// ¿Puede la página `from` abrir `url` en una pestaña o en el mininavegador? Lo que podría en cualquier navegador: la web
/// y las páginas de extensiones; los archivos del equipo, solo desde otro archivo del equipo. Nunca páginas internas.
pub fn page_may_open(from: &str, url: &str) -> bool {
    match protocol_of(url).as_deref() {
        Some("http:" | "https:" | "about:" | "blob:" | "data:" | "chrome-extension:" | "extension:") => true,
        Some("file:") => protocol_of(from).as_deref() == Some("file:"),
        _ => false,
    }
}

/// ¿La abre otra aplicación? (ni web ni prohibido).
pub fn is_external(url: &str) -> bool {
    matches!(classify(url), Class::External(_))
}

/// «tidal:» → «Tidal» (como el parche: primera letra en mayúscula).
pub fn app_name(proto: &str) -> String {
    let p = proto.trim_end_matches(':');
    let mut c = p.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Textos del cuadro, idénticos a los del parche 22.
pub struct Prompt {
    /// Título de la ventana del cuadro nativo (aquí no hay barra de título: no se enseña).
    #[allow(dead_code)]
    pub title: String,
    pub message: String,
    pub detail: String,
    pub checkbox: Option<String>,
    pub ok: String,
    pub cancel: String,
}

pub fn prompt(url: &str, origin: &str, proto: &str) -> Prompt {
    let name = app_name(proto);
    let shown: String = if url.chars().count() > 200 { url.chars().take(200).collect::<String>() + "…" } else { url.to_owned() };
    let host = origin.trim_start_matches("https://").trim_start_matches("http://");
    Prompt {
        title: "Abrir aplicación externa".to_owned(),
        message: format!("¿Abrir {name}?"),
        detail: if origin.is_empty() { shown } else { format!("{origin} quiere abrir esta aplicación:\n{shown}") },
        checkbox: (!origin.is_empty() && !ALWAYS_ASK.contains(&proto)).then(|| format!("Permitir siempre que {host} abra enlaces de este tipo")),
        ok: format!("Abrir {name}"),
        cancel: "Cancelar".to_owned(),
    }
}

/// Escapa lo que no debe llegar crudo al manejador del protocolo (comillas, espacios, <>, `…), como hace Chromium
/// (`EscapeExternalHandlerValue`) antes de lanzar una aplicación externa. Lo ya escapado (%XX) se deja igual.
pub fn escape_for_handler(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for b in url.bytes() {
        let keep = b.is_ascii_alphanumeric() || b"!#$&'()*+,-./:;=?@_~[]%".contains(&b);
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Lo recordado («Permitir siempre…») y las peticiones repetidas en ráfaga.
pub struct Store {
    path: PathBuf,
    remembered: BTreeMap<String, bool>,
    /// Peticiones con cuadro abierto o recién resueltas: no se vuelve a preguntar durante 1,5 s (como el parche).
    pending: HashMap<String, Option<Instant>>,
}

pub fn key(origin: &str, proto: &str) -> String {
    format!("{} {}", if origin.is_empty() { "*" } else { origin }, proto)
}

impl Store {
    pub fn load(profile: &Path) -> Self {
        let path = profile.join("external-protocols.json");
        let remembered = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { path, remembered, pending: HashMap::new() }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn in_memory() -> Self {
        Self { path: PathBuf::new(), remembered: BTreeMap::new(), pending: HashMap::new() }
    }

    pub fn is_remembered(&self, origin: &str, proto: &str) -> bool {
        !ALWAYS_ASK.contains(&proto) && self.remembered.get(&key(origin, proto)) == Some(&true)
    }

    pub fn remember(&mut self, origin: &str, proto: &str) {
        self.remembered.insert(key(origin, proto), true);
        self.save();
    }

    /// Para una futura página de Ajustes (hoy nadie la llama).
    #[allow(dead_code)]
    pub fn forget(&mut self, origin: &str, proto: &str) {
        self.remembered.remove(&key(origin, proto));
        self.save();
    }

    pub fn list(&self) -> Vec<(String, bool)> {
        self.remembered.iter().map(|(k, v)| (k.clone(), *v)).collect()
    }

    /// ¿Hay ya un cuadro abierto (o recién cerrado) para esta misma petición?
    pub fn is_pending(&mut self, origin: &str, proto: &str, now: Instant) -> bool {
        self.pending.retain(|_, until| until.map_or(true, |t| t > now));
        self.pending.contains_key(&key(origin, proto))
    }
    pub fn begin(&mut self, origin: &str, proto: &str) {
        self.pending.insert(key(origin, proto), None);
    }
    pub fn finish(&mut self, origin: &str, proto: &str, now: Instant) {
        self.pending.insert(key(origin, proto), Some(now + Duration::from_millis(1500)));
    }

    fn save(&self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        let tmp = self.path.with_extension("json.tmp");
        if std::fs::write(&tmp, serde_json::to_vec_pretty(&self.remembered).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }
}

/// Entrega la URL al sistema (`ShellExecute`, como `shell.openExternal`). Devuelve false si Windows no tiene quien la abra.
/// Vuelve a comprobar la clase: por aquí no pasa nunca un esquema web ni uno prohibido.
pub fn open(url: &str) -> bool {
    if !matches!(classify(url), Class::External(_)) {
        return false;
    }
    shell_open(&escape_for_handler(url))
}

/// `ShellExecuteW(open)`: lo mismo que hace `shell.openExternal` de Electron. Devuelve false si falla.
fn shell_open(target: &str) -> bool {
    if cfg!(test) {
        // En las pruebas nunca se lanza nada de verdad.
        return false;
    }
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let r = unsafe { ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
    // Valores > 32 = éxito.
    r.0 as isize > 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_page_may_open() {
        assert!(page_may_open("https://a.com/", "https://b.com/") && page_may_open("https://a.com/", "about:blank"));
        assert!(!page_may_open("https://a.com/", "file:///C:/x.html") && !page_may_open("", "FILE:///C:/x.html"));
        assert!(page_may_open("file:///C:/a.html", "file:///C:/b.html"));
        for u in ["javascript:alert(1)", "edge://settings", "chrome://version", "surf://resource/x", "nada"] {
            assert!(!page_may_open("https://a.com/", u), "{u}");
        }
    }

    #[test]
    fn office_links_always_ask() {
        assert!(prompt("ms-word:ofe|u|https://x/a.docx", "https://x", "ms-word:").checkbox.is_none());
        assert!(prompt("tidal://x", "https://x", "tidal:").checkbox.is_some());
    }

    #[test]
    fn classes() {
        assert_eq!(classify("https://tidal.com/x"), Class::Web);
        assert_eq!(classify("FILE:///C:/x.html"), Class::Web);
        assert_eq!(classify("about:blank"), Class::Web);
        assert_eq!(classify("tidal://track/1"), Class::External("tidal:".into()));
        assert_eq!(classify("Steam://run/440"), Class::External("steam:".into()));
        assert_eq!(classify("mailto:a@b.c?subject=hola"), Class::External("mailto:".into()));
        assert_eq!(classify("javascript:alert(1)"), Class::Never);
        assert_eq!(classify("MS-MSDT:/id PCWDiagnostic"), Class::Never);
        assert_eq!(classify("search-ms:query=x"), Class::Never);
        assert_eq!(classify("shell:startup"), Class::Never);
        assert_eq!(classify("sin esquema"), Class::Invalid);
        assert_eq!(classify(""), Class::Invalid);
    }

    #[test]
    fn every_never_and_web_scheme_is_rejected_by_open() {
        for s in NEVER.iter().chain(WEB.iter()) {
            let url = format!("{s}//x");
            assert!(!matches!(classify(&url), Class::External(_)), "{url}");
            assert!(!open(&url), "{url}");
        }
    }

    #[test]
    fn names_and_prompt() {
        assert_eq!(app_name("tidal:"), "Tidal");
        assert_eq!(app_name("ms-teams:"), "Ms-teams");
        let p = prompt("tidal://track/1", "https://listen.tidal.com", "tidal:");
        assert_eq!(p.message, "¿Abrir Tidal?");
        assert_eq!(p.ok, "Abrir Tidal");
        assert_eq!(p.detail, "https://listen.tidal.com quiere abrir esta aplicación:\ntidal://track/1");
        assert_eq!(p.checkbox.as_deref(), Some("Permitir siempre que listen.tidal.com abra enlaces de este tipo"));
        let long = format!("steam://{}", "a".repeat(400));
        let p = prompt(&long, "", "steam:");
        assert!(p.checkbox.is_none());
        assert_eq!(p.detail.chars().count(), 201);
        assert!(p.detail.ends_with('…'));
    }

    #[test]
    fn remember_per_origin_and_protocol() {
        let dir = std::env::temp_dir().join(format!("plumbA-ext-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Store::load(&dir);
        assert!(!s.is_remembered("https://a.com", "tidal:"));
        s.remember("https://a.com", "tidal:");
        assert!(s.is_remembered("https://a.com", "tidal:"));
        assert!(!s.is_remembered("https://a.com", "steam:"));
        assert!(!s.is_remembered("https://b.com", "tidal:"));
        let s2 = Store::load(&dir);
        assert!(s2.is_remembered("https://a.com", "tidal:"));
        // Mismo formato que el parche: {"<origen> <protocolo>": true}
        let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("external-protocols.json")).unwrap()).unwrap();
        assert_eq!(raw["https://a.com tidal:"], serde_json::Value::Bool(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bursts_are_deduplicated() {
        let mut s = Store::in_memory();
        let t0 = Instant::now();
        assert!(!s.is_pending("https://a.com", "tidal:", t0));
        s.begin("https://a.com", "tidal:");
        assert!(s.is_pending("https://a.com", "tidal:", t0 + Duration::from_secs(60)));
        assert!(!s.is_pending("https://a.com", "steam:", t0));
        s.finish("https://a.com", "tidal:", t0);
        assert!(s.is_pending("https://a.com", "tidal:", t0 + Duration::from_millis(1000)));
        assert!(!s.is_pending("https://a.com", "tidal:", t0 + Duration::from_millis(1600)));
    }

    #[test]
    fn escaping() {
        assert_eq!(escape_for_handler("tidal://track/1?x=a%20b&y=1"), "tidal://track/1?x=a%20b&y=1");
        assert_eq!(escape_for_handler("x:a b\"c<d>`e"), "x:a%20b%22c%3Cd%3E%60e");
        assert_eq!(escape_for_handler("mailto:ñ@x.es"), "mailto:%C3%B1@x.es");
    }
}
