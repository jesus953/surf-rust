//! Permisos por sitio (cámara, micrófono, ubicación, notificaciones, portapapeles…).
//!
//! Surf (proceso principal, `setPermissionRequestHandler`; cadenas de `index.jsc`) pregunta con un cuadro nativo:
//! título «<Permiso> Request», mensaje «This website wants to use your camera.», botones «Allow»/«Deny» y la casilla
//! «Remember this decision». Lo recordado va a `permissions.json` por origen (anidado bajo la ruta de la partición); lo
//! no recordado vale hasta cerrar Surf (`inMemoryPermission…`). Concede sin preguntar `sensors`, `screen-wake-lock`,
//! `pointerLock`, `display-capture`, `midi`… Aquí, por encargo, **no se concede nada en silencio** salvo la
//! reproducción automática (que ya permite la bandera `--autoplay-policy` del motor): sensores y demás se preguntan, lo
//! desconocido se deniega, y cerrar el cuadro sin responder deniega (sin recordar). `permissions.json` vive en el perfil
//! del clon y WebView2 no guarda nada por su cuenta (`SavesInProfile = false`).
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Tipos de permiso que entiende el clon (los de `COREWEBVIEW2_PERMISSION_KIND`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Microphone,
    Camera,
    /// Petición conjunta (getUserMedia con audio y vídeo): un solo cuadro, como en Surf.
    CameraAndMicrophone,
    Geolocation,
    Notifications,
    ClipboardRead,
    MultipleDownloads,
    FileSystem,
    LocalFonts,
    Midi,
    WindowManagement,
    Sensors,
    Autoplay,
    Other,
}

/// Qué hacer con una petición antes de mirar lo guardado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Se concede sin preguntar (solo la reproducción automática).
    Allow,
    /// Se pregunta al usuario (o se aplica lo recordado).
    Ask,
    /// Se deniega sin preguntar (tipos que el clon no conoce).
    Deny,
}

impl Kind {
    /// Clave en `permissions.json` (los nombres de Electron/Surf donde existen).
    pub fn key(self) -> &'static str {
        match self {
            Kind::Microphone => "media:audio",
            Kind::Camera => "media:video",
            Kind::CameraAndMicrophone => "media:audio:video",
            Kind::Geolocation => "geolocation",
            Kind::Notifications => "notifications",
            Kind::ClipboardRead => "clipboard-read",
            Kind::MultipleDownloads => "automatic-downloads",
            Kind::FileSystem => "fileSystem",
            Kind::LocalFonts => "local-fonts",
            Kind::Midi => "midiSysex",
            Kind::WindowManagement => "window-management",
            Kind::Sensors => "sensors",
            Kind::Autoplay => "autoplay",
            Kind::Other => "other",
        }
    }

    pub fn policy(self) -> Policy {
        match self {
            Kind::Autoplay => Policy::Allow,
            Kind::Other => Policy::Deny,
            _ => Policy::Ask,
        }
    }

    /// Nombre para el título del cuadro (los de Surf, traducidos por el parche 60).
    pub fn name(self) -> &'static str {
        match self {
            Kind::Microphone => "Micrófono",
            Kind::Camera => "Cámara",
            Kind::CameraAndMicrophone => "Cámara y micrófono",
            Kind::Geolocation => "Ubicación",
            Kind::Notifications => "Notificaciones",
            Kind::ClipboardRead => "Portapapeles",
            Kind::MultipleDownloads => "Descargas múltiples",
            Kind::FileSystem => "Archivos",
            Kind::LocalFonts => "Fuentes locales",
            Kind::Midi => "Dispositivos MIDI",
            Kind::WindowManagement => "Gestión de ventanas",
            Kind::Sensors => "Sensores",
            Kind::Autoplay => "Reproducción automática",
            Kind::Other => "Permiso",
        }
    }

    /// Mensaje del cuadro (los de Surf en español; los que Surf no tiene siguen su fórmula genérica).
    pub fn message(self) -> &'static str {
        match self {
            Kind::Microphone => "Este sitio web quiere usar tu micrófono.",
            Kind::Camera => "Este sitio web quiere usar tu cámara.",
            Kind::CameraAndMicrophone => "Este sitio web quiere usar tu cámara y tu micrófono.",
            Kind::Geolocation => "Este sitio web quiere saber tu ubicación.",
            Kind::Notifications => "Este sitio web quiere enviarte notificaciones.",
            Kind::ClipboardRead => "Este sitio web quiere leer tu portapapeles.",
            Kind::WindowManagement => "Este sitio web quiere gestionar las ventanas del navegador.",
            Kind::MultipleDownloads => "Este sitio web quiere descargar varios archivos.",
            Kind::FileSystem => "Este sitio web quiere leer y modificar archivos de tu equipo.",
            Kind::LocalFonts => "Este sitio web solicita permiso para ver las fuentes instaladas.",
            Kind::Midi => "Este sitio web solicita permiso para controlar dispositivos MIDI.",
            Kind::Sensors => "Este sitio web solicita permiso para usar los sensores.",
            Kind::Autoplay => "Este sitio web solicita permiso para reproducir contenido automáticamente.",
            Kind::Other => "Este sitio web solicita un permiso.",
        }
    }

    /// Los permisos simples que componen este (para guardar y consultar por separado).
    pub fn parts(self) -> &'static [Kind] {
        match self {
            Kind::CameraAndMicrophone => &[Kind::Camera, Kind::Microphone],
            Kind::Microphone => &[Kind::Microphone],
            Kind::Camera => &[Kind::Camera],
            Kind::Geolocation => &[Kind::Geolocation],
            Kind::Notifications => &[Kind::Notifications],
            Kind::ClipboardRead => &[Kind::ClipboardRead],
            Kind::MultipleDownloads => &[Kind::MultipleDownloads],
            Kind::FileSystem => &[Kind::FileSystem],
            Kind::LocalFonts => &[Kind::LocalFonts],
            Kind::Midi => &[Kind::Midi],
            Kind::WindowManagement => &[Kind::WindowManagement],
            Kind::Sensors => &[Kind::Sensors],
            Kind::Autoplay => &[Kind::Autoplay],
            Kind::Other => &[Kind::Other],
        }
    }
}

impl Kind {
    /// Tipo de WebView2 → tipo del clon.
    pub fn from_webview2(k: webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PERMISSION_KIND) -> Kind {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        match k {
            COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => Kind::Microphone,
            COREWEBVIEW2_PERMISSION_KIND_CAMERA => Kind::Camera,
            COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => Kind::Geolocation,
            COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => Kind::Notifications,
            COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS => Kind::Sensors,
            COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => Kind::ClipboardRead,
            COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS => Kind::MultipleDownloads,
            COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE => Kind::FileSystem,
            COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY => Kind::Autoplay,
            COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS => Kind::LocalFonts,
            COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES => Kind::Midi,
            COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT => Kind::WindowManagement,
            _ => Kind::Other,
        }
    }

    /// Cámara + micrófono pedidos a la vez se preguntan en un solo cuadro (como `media` en Surf).
    pub fn merge(self, other: Kind) -> Option<Kind> {
        match (self, other) {
            (Kind::Camera, Kind::Microphone) | (Kind::Microphone, Kind::Camera) => Some(Kind::CameraAndMicrophone),
            (Kind::CameraAndMicrophone, Kind::Camera | Kind::Microphone) => Some(Kind::CameraAndMicrophone),
            (a, b) if a == b => Some(a),
            _ => None,
        }
    }
}

/// Origen (`https://sitio.com`, con puerto si no es el habitual) de una URL; cadena vacía si no tiene.
pub fn origin_of(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(u) => match u.origin() {
            o @ url::Origin::Tuple(..) => o.ascii_serialization(),
            url::Origin::Opaque(_) if u.scheme() == "file" => "file://".to_owned(),
            _ => String::new(),
        },
        Err(_) => String::new(),
    }
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    /// origen → (permiso → concedido).
    #[serde(default)]
    sites: BTreeMap<String, BTreeMap<String, bool>>,
}

/// Decisiones recordadas (en disco) y de esta sesión (en memoria).
pub struct Store {
    path: PathBuf,
    saved: BTreeMap<String, BTreeMap<String, bool>>,
    session: HashMap<(String, &'static str), bool>,
}

impl Store {
    pub fn load(profile: &Path) -> Self {
        let path = profile.join("permissions.json");
        let saved = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<File>(&b).ok()).map(|f| f.sites).unwrap_or_default();
        Self { path, saved, session: HashMap::new() }
    }

    /// Solo memoria (pruebas).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn in_memory() -> Self {
        Self { path: PathBuf::new(), saved: BTreeMap::new(), session: HashMap::new() }
    }

    fn one(&self, origin: &str, kind: Kind) -> Option<bool> {
        if let Some(v) = self.session.get(&(origin.to_owned(), kind.key())) {
            return Some(*v);
        }
        self.saved.get(origin).and_then(|m| m.get(kind.key())).copied()
    }

    /// Decisión conocida para `kind` en `origin`. Un permiso compuesto solo está concedido si lo están todas sus
    /// partes, y denegado si lo está alguna.
    pub fn lookup(&self, origin: &str, kind: Kind) -> Option<bool> {
        if origin.is_empty() {
            return None;
        }
        let mut all = true;
        for part in kind.parts() {
            match self.one(origin, *part) {
                Some(false) => return Some(false),
                Some(true) => {}
                None => all = false,
            }
        }
        all.then_some(true)
    }

    /// Guarda la decisión: `remember` → disco; si no, solo hasta cerrar la aplicación.
    pub fn set(&mut self, origin: &str, kind: Kind, allow: bool, remember: bool) {
        if origin.is_empty() {
            return;
        }
        for part in kind.parts() {
            if remember {
                self.saved.entry(origin.to_owned()).or_default().insert(part.key().to_owned(), allow);
                self.session.remove(&(origin.to_owned(), part.key()));
            } else {
                self.session.insert((origin.to_owned(), part.key()), allow);
            }
        }
        if remember {
            self.save();
        }
    }

    /// Olvida un permiso (o todos, con `None`) de un sitio.
    #[allow(dead_code)] // Ajustes (gestionar permisos) e importación del perfil de Surf: aún sin quien la llame.
    pub fn remove(&mut self, origin: &str, kind: Option<Kind>) {
        match kind {
            Some(k) => {
                for part in k.parts() {
                    if let Some(m) = self.saved.get_mut(origin) {
                        m.remove(part.key());
                    }
                    self.session.remove(&(origin.to_owned(), part.key()));
                }
                if self.saved.get(origin).is_some_and(|m| m.is_empty()) {
                    self.saved.remove(origin);
                }
            }
            None => {
                self.saved.remove(origin);
                self.session.retain(|(o, _), _| o != origin);
            }
        }
        self.save();
    }

    #[allow(dead_code)] // Ajustes (gestionar permisos) e importación del perfil de Surf: aún sin quien la llame.
    pub fn clear_all(&mut self) {
        self.saved.clear();
        self.session.clear();
        self.save();
    }

    /// Lo recordado en disco: (origen, permiso, concedido). Para la pantalla de ajustes.
    pub fn list(&self) -> Vec<(String, String, bool)> {
        self.saved.iter().flat_map(|(o, m)| m.iter().map(move |(k, v)| (o.clone(), k.clone(), *v))).collect()
    }

    /// Importa el `permissions.json` de Surf (anidado por partición). Devuelve cuántas entradas ha añadido; las
    /// `openExternal:<protocolo>` se devuelven aparte como (origen, protocolo, concedido) para `external-protocols.json`.
    #[allow(dead_code)] // Ajustes (gestionar permisos) e importación del perfil de Surf: aún sin quien la llame.
    pub fn import_surf(&mut self, json: &str) -> (usize, Vec<(String, String, bool)>) {
        let mut n = 0;
        let mut external = Vec::new();
        let Ok(serde_json::Value::Object(parts)) = serde_json::from_str::<serde_json::Value>(json) else { return (0, external) };
        for sites in parts.values().filter_map(|v| v.as_object()) {
            for (origin, perms) in sites {
                for (key, val) in perms.as_object().into_iter().flatten() {
                    let Some(allow) = val.as_bool() else { continue };
                    if let Some(proto) = key.strip_prefix("openExternal:") {
                        external.push((origin.clone(), proto.to_owned(), allow));
                        continue;
                    }
                    let keys: &[&str] = match key.as_str() {
                        "media" | "media:audio:video" => &["media:audio", "media:video"],
                        other => std::slice::from_ref(match other {
                            "media:audio" => &"media:audio",
                            "media:video" => &"media:video",
                            "geolocation" => &"geolocation",
                            "notifications" => &"notifications",
                            "clipboard-read" => &"clipboard-read",
                            "window-management" => &"window-management",
                            "midiSysex" => &"midiSysex",
                            "fileSystem" => &"fileSystem",
                            _ => continue,
                        }),
                    };
                    for k in keys {
                        self.saved.entry(origin.clone()).or_default().insert((*k).to_owned(), allow);
                        n += 1;
                    }
                }
            }
        }
        if n > 0 {
            self.save();
        }
        (n, external)
    }

    fn save(&self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        let tmp = self.path.with_extension("json.tmp");
        let body = serde_json::to_vec_pretty(&File { sites: self.saved.clone() }).unwrap_or_default();
        if std::fs::write(&tmp, body).is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        assert_eq!(origin_of("https://Ejemplo.com/a/b?c#d"), "https://ejemplo.com");
        assert_eq!(origin_of("https://ejemplo.com:443/"), "https://ejemplo.com");
        assert_eq!(origin_of("http://127.0.0.1:9953/pages/x.html"), "http://127.0.0.1:9953");
        assert_eq!(origin_of("file:///C:/x/y.html"), "file://");
        assert_eq!(origin_of("data:text/html,hola"), "");
        assert_eq!(origin_of("about:blank"), "");
        assert_eq!(origin_of("no es una url"), "");
    }

    #[test]
    fn session_vs_remembered() {
        let dir = std::env::temp_dir().join(format!("plumbA-perm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Store::load(&dir);
        assert_eq!(s.lookup("https://a.com", Kind::Camera), None);
        s.set("https://a.com", Kind::Camera, true, false); // solo sesión
        s.set("https://a.com", Kind::Geolocation, false, true); // recordado
        assert_eq!(s.lookup("https://a.com", Kind::Camera), Some(true));
        assert_eq!(s.lookup("https://a.com", Kind::Geolocation), Some(false));
        assert_eq!(s.lookup("https://b.com", Kind::Geolocation), None);
        // Otra sesión: solo queda lo recordado.
        let s2 = Store::load(&dir);
        assert_eq!(s2.lookup("https://a.com", Kind::Camera), None);
        assert_eq!(s2.lookup("https://a.com", Kind::Geolocation), Some(false));
        assert_eq!(s2.list(), vec![("https://a.com".to_owned(), "geolocation".to_owned(), false)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn combined_camera_and_microphone() {
        let mut s = Store::in_memory();
        s.set("https://a.com", Kind::Camera, true, true);
        assert_eq!(s.lookup("https://a.com", Kind::CameraAndMicrophone), None); // falta el micrófono
        s.set("https://a.com", Kind::Microphone, false, true);
        assert_eq!(s.lookup("https://a.com", Kind::CameraAndMicrophone), Some(false));
        s.set("https://b.com", Kind::CameraAndMicrophone, true, true);
        assert_eq!(s.lookup("https://b.com", Kind::Camera), Some(true));
        assert_eq!(s.lookup("https://b.com", Kind::Microphone), Some(true));
        assert_eq!(s.lookup("https://b.com", Kind::CameraAndMicrophone), Some(true));
    }

    #[test]
    fn remembering_replaces_session_choice_and_remove_forgets() {
        let mut s = Store::in_memory();
        s.set("https://a.com", Kind::Notifications, false, false);
        s.set("https://a.com", Kind::Notifications, true, true);
        assert_eq!(s.lookup("https://a.com", Kind::Notifications), Some(true));
        s.remove("https://a.com", Some(Kind::Notifications));
        assert_eq!(s.lookup("https://a.com", Kind::Notifications), None);
        assert!(s.list().is_empty());
        s.set("https://a.com", Kind::Camera, true, true);
        s.set("https://a.com", Kind::ClipboardRead, true, false);
        s.remove("https://a.com", None);
        assert_eq!(s.lookup("https://a.com", Kind::Camera), None);
        assert_eq!(s.lookup("https://a.com", Kind::ClipboardRead), None);
    }

    #[test]
    fn empty_origin_is_never_stored() {
        let mut s = Store::in_memory();
        s.set("", Kind::Camera, true, true);
        assert_eq!(s.lookup("", Kind::Camera), None);
        assert!(s.list().is_empty());
    }

    #[test]
    fn policies() {
        assert_eq!(Kind::Autoplay.policy(), Policy::Allow);
        assert_eq!(Kind::Sensors.policy(), Policy::Ask);
        assert_eq!(Kind::Camera.policy(), Policy::Ask);
        assert_eq!(Kind::MultipleDownloads.policy(), Policy::Ask);
        assert_eq!(Kind::Other.policy(), Policy::Deny);
        for k in [Kind::Microphone, Kind::Camera, Kind::Geolocation, Kind::Notifications, Kind::ClipboardRead, Kind::FileSystem, Kind::LocalFonts, Kind::Midi, Kind::WindowManagement] {
            assert_eq!(k.policy(), Policy::Ask, "{k:?}");
        }
    }

    #[test]
    fn camera_and_microphone_merge() {
        assert_eq!(Kind::Camera.merge(Kind::Microphone), Some(Kind::CameraAndMicrophone));
        assert_eq!(Kind::CameraAndMicrophone.merge(Kind::Camera), Some(Kind::CameraAndMicrophone));
        assert_eq!(Kind::Camera.merge(Kind::Camera), Some(Kind::Camera));
        assert_eq!(Kind::Camera.merge(Kind::Geolocation), None);
    }

    #[test]
    fn webview2_kinds() {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        assert_eq!(Kind::from_webview2(COREWEBVIEW2_PERMISSION_KIND_CAMERA), Kind::Camera);
        assert_eq!(Kind::from_webview2(COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION), Kind::Other);
        assert_eq!(Kind::from_webview2(COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ), Kind::ClipboardRead);
    }

    #[test]
    fn import_from_surf() {
        let json = r#"{"C:\\ruta\\Partitions\\horizon":{"https://a.com":{"geolocation":false,"persistent-storage":false},
            "https://b.com":{"openExternal:whatsapp:":true,"media:audio:video":true},"https://c.com":{"notifications":false}}}"#;
        let mut s = Store::in_memory();
        let (n, ext) = s.import_surf(json);
        assert_eq!(n, 4);
        assert_eq!(ext, vec![("https://b.com".to_owned(), "whatsapp:".to_owned(), true)]);
        assert_eq!(s.lookup("https://a.com", Kind::Geolocation), Some(false));
        assert_eq!(s.lookup("https://b.com", Kind::CameraAndMicrophone), Some(true));
        assert_eq!(s.lookup("https://c.com", Kind::Notifications), Some(false));
        assert_eq!(s.import_surf("no es json").0, 0);
    }
}
