//! `manifest.json` de una extensión: lo que la interfaz necesita (nombre, versión, emergente, opciones, iconos) y
//! los permisos que se enseñan antes de instalar. El archivo viene de fuera: todo es opcional y se valida.
use std::path::{Path, PathBuf};

use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub manifest_version: u32,
    /// Nombre ya traducido (`__MSG_x__` resuelto con `_locales`).
    pub name: String,
    pub version: String,
    pub description: String,
    /// `action.default_popup` (MV3) o `browser_action.default_popup` (MV2): ruta relativa ya validada.
    pub popup: Option<String>,
    /// `options_ui.page` u `options_page`.
    pub options: Option<String>,
    /// Título del botón (`action.default_title`), si lo hay.
    pub title: Option<String>,
    /// Iconos del botón y, si no hay, los generales: (tamaño, ruta relativa), de menor a mayor.
    pub icons: Vec<(u32, String)>,
    pub permissions: Vec<String>,
    pub host_permissions: Vec<String>,
    /// Sitios donde se inyectan sus scripts de contenido (cuentan como acceso a sitios).
    pub content_matches: Vec<String>,
    /// Clave pública (base64) que fija el id.
    pub key: Option<String>,
}

pub fn strip_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b)
}

/// Ruta interna de la extensión segura: relativa, sin `..`, sin unidad ni barra inicial. Devuelve la forma con `/`.
pub fn safe_rel(p: &str) -> Option<String> {
    let p = p.split(['?', '#']).next().unwrap_or("").replace('\\', "/");
    let p = p.trim_start_matches("./").trim_start_matches('/');
    if p.is_empty() || p.contains(':') || p.contains('\0') {
        return None;
    }
    if p.split('/').any(|c| c == ".." || c.is_empty()) {
        return None;
    }
    Some(p.to_owned())
}

fn str_of(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(str::to_owned)
}

fn str_list(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

fn icon_list(v: Option<&Value>) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = match v {
        Some(Value::String(s)) => safe_rel(s).map(|s| vec![(16, s)]).unwrap_or_default(),
        Some(Value::Object(m)) => m.iter().filter_map(|(k, p)| Some((k.parse().ok()?, safe_rel(p.as_str()?)?))).collect(),
        _ => Vec::new(),
    };
    out.sort_by_key(|(s, _)| *s);
    out
}

impl Manifest {
    /// Lee `<dir>/manifest.json` (con los textos traducidos al idioma de la app).
    pub fn load(dir: &Path) -> Option<Manifest> {
        let bytes = std::fs::read(dir.join("manifest.json")).ok()?;
        let lang = if crate::i18n::lang() == crate::i18n::Lang::Es { "es" } else { "en" };
        Self::parse(&bytes, |raw, default_locale| resolve(dir, raw, default_locale, lang))
    }

    /// Analiza el JSON. `localize(texto, idioma_por_defecto)` resuelve `__MSG_x__`.
    pub fn parse(bytes: &[u8], localize: impl Fn(&str, &str) -> Option<String>) -> Option<Manifest> {
        let v: Value = serde_json::from_slice(strip_bom(bytes)).ok()?;
        if !v.is_object() {
            return None;
        }
        let default_locale = str_of(&v, "default_locale").unwrap_or_else(|| "en".into());
        let loc = |s: String| if s.starts_with("__MSG_") { localize(&s, &default_locale).unwrap_or(s) } else { s };
        let name = loc(str_of(&v, "name")?);
        let action = v.get("action").or_else(|| v.get("browser_action")).or_else(|| v.get("page_action"));
        let popup = action.and_then(|a| str_of(a, "default_popup")).and_then(|p| safe_rel(&p));
        let title = action.and_then(|a| str_of(a, "default_title")).map(loc).filter(|s| !s.is_empty());
        let options = v.get("options_ui").and_then(|o| str_of(o, "page")).or_else(|| str_of(&v, "options_page")).and_then(|p| safe_rel(&p));
        let mut icons = icon_list(action.and_then(|a| a.get("default_icon")));
        if icons.is_empty() {
            icons = icon_list(v.get("icons"));
        }
        let mut permissions = str_list(v.get("permissions"));
        let mut host_permissions = str_list(v.get("host_permissions"));
        let mv = v.get("manifest_version").and_then(|x| x.as_u64()).unwrap_or(2) as u32;
        if mv < 3 {
            // En MV2 los sitios van mezclados con los permisos.
            let (hosts, perms): (Vec<String>, Vec<String>) = permissions.into_iter().partition(|p| is_host_pattern(p));
            permissions = perms;
            host_permissions.extend(hosts);
        }
        let content_matches = v
            .get("content_scripts")
            .and_then(|c| c.as_array())
            .map(|a| a.iter().flat_map(|cs| str_list(cs.get("matches"))).collect())
            .unwrap_or_default();
        Some(Manifest {
            manifest_version: mv,
            name,
            version: str_of(&v, "version").unwrap_or_default(),
            description: str_of(&v, "description").map(loc).unwrap_or_default(),
            popup,
            options,
            title,
            icons,
            permissions,
            host_permissions,
            content_matches,
            key: str_of(&v, "key"),
        })
    }

    /// Icono más cercano (por arriba) al tamaño pedido en píxeles.
    pub fn icon_for(&self, px: u32) -> Option<&str> {
        self.icons.iter().find(|(s, _)| *s >= px).or(self.icons.last()).map(|(_, p)| p.as_str())
    }

    pub fn icon_path(&self, dir: &Path, px: u32) -> Option<PathBuf> {
        Some(dir.join(self.icon_for(px)?))
    }
}

fn is_host_pattern(p: &str) -> bool {
    p == "<all_urls>" || p.contains("://")
}

/// `__MSG_clave__` → texto de `_locales/<idioma>/messages.json` (primero el idioma de la app, luego el de la extensión).
pub fn resolve(dir: &Path, raw: &str, default_locale: &str, ui_lang: &str) -> Option<String> {
    let key = raw.strip_prefix("__MSG_")?.strip_suffix("__")?.to_lowercase();
    for loc in [ui_lang, default_locale, "en"] {
        if safe_rel(loc).is_none() || loc.contains('/') {
            continue;
        }
        let Ok(b) = std::fs::read(dir.join("_locales").join(loc).join("messages.json")) else { continue };
        let Ok(m) = serde_json::from_slice::<Value>(strip_bom(&b)) else { continue };
        let Some(obj) = m.as_object() else { continue };
        if let Some(msg) = obj.iter().find(|(k, _)| k.to_lowercase() == key).and_then(|(_, v)| v.get("message")).and_then(|v| v.as_str()) {
            return Some(msg.to_owned());
        }
    }
    None
}

/// Avisos de permisos como los del diálogo de instalación de Chrome (solo los que Chrome enseña).
pub fn warnings(m: &Manifest) -> Vec<String> {
    use crate::i18n::tr;
    let mut out: Vec<String> = Vec::new();
    let mut hosts: Vec<&str> = m.host_permissions.iter().chain(m.content_matches.iter()).map(String::as_str).collect();
    hosts.sort();
    hosts.dedup();
    let all = hosts.iter().any(|h| matches!(*h, "<all_urls>" | "*://*/*" | "http://*/*" | "https://*/*") || h.starts_with("*://*/") || h.starts_with("https://*/") || h.starts_with("http://*/"));
    let perm = |p: &str| m.permissions.iter().any(|x| x == p);
    if all || perm("proxy") || perm("debugger") || perm("pageCapture") {
        out.push(tr("Leer y cambiar todos tus datos en todos los sitios web").to_owned());
    } else if !hosts.is_empty() {
        let mut names: Vec<String> = hosts
            .iter()
            .filter_map(|h| {
                let rest = h.split_once("://").map(|(_, r)| r).unwrap_or(h);
                let host = rest.split('/').next().unwrap_or("").trim_start_matches("*.");
                (!host.is_empty()).then(|| host.to_owned())
            })
            .collect();
        names.sort();
        names.dedup();
        if names.len() <= 3 {
            out.push(format!("{} {}", tr("Leer y cambiar tus datos en:"), names.join(", ")));
        } else {
            out.push(format!("{} ({})", tr("Leer y cambiar tus datos en varios sitios web"), names.len()));
        }
    }
    let table: &[(&str, &'static str)] = &[
        ("history", "Leer y cambiar tu historial de navegación"),
        ("tabs", "Leer tu historial de navegación"),
        ("webNavigation", "Leer tu historial de navegación"),
        ("declarativeNetRequestFeedback", "Leer tu historial de navegación"),
        ("topSites", "Leer una lista de los sitios web que más visitas"),
        ("bookmarks", "Leer y cambiar tus marcadores"),
        ("declarativeNetRequest", "Bloquear contenido en cualquier página"),
        ("clipboardRead", "Leer los datos que copias y pegas"),
        ("clipboardWrite", "Modificar los datos que copias y pegas"),
        ("downloads", "Gestionar tus descargas"),
        ("management", "Gestionar tus aplicaciones, extensiones y temas"),
        ("nativeMessaging", "Comunicarse con aplicaciones nativas que colaboren con ella"),
        ("notifications", "Mostrar notificaciones"),
        ("privacy", "Cambiar tus ajustes de privacidad"),
        ("contentSettings", "Cambiar los ajustes que controlan el acceso de los sitios web a cookies, JavaScript, complementos, ubicación, micrófono, cámara, etc."),
        ("geolocation", "Detectar tu ubicación física"),
        ("desktopCapture", "Capturar el contenido de tu pantalla"),
        ("tabCapture", "Leer y cambiar todos tus datos en todos los sitios web"),
        ("sessions", "Leer tu historial de navegación en todos los dispositivos donde has iniciado sesión"),
        ("cookies", "Leer y cambiar las cookies de los sitios a los que tiene acceso"),
    ];
    for (p, text) in table {
        if perm(p) {
            let t = tr(*text).to_owned();
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str, _: &str) -> Option<String> {
        None
    }

    #[test]
    fn parses_mv3_action_and_options() {
        let j = br#"{"manifest_version":3,"name":"Prueba","version":"1.2.3","action":{"default_popup":"popup.html","default_icon":{"32":"i/32.png","16":"i/16.png"}},
            "options_ui":{"page":"opts/index.html"},"permissions":["storage","tabs"],"host_permissions":["<all_urls>"],"key":"QUJD"}"#;
        let m = Manifest::parse(j, none).unwrap();
        assert_eq!(m.name, "Prueba");
        assert_eq!(m.version, "1.2.3");
        assert_eq!(m.popup.as_deref(), Some("popup.html"));
        assert_eq!(m.options.as_deref(), Some("opts/index.html"));
        assert_eq!(m.icons, vec![(16, "i/16.png".into()), (32, "i/32.png".into())]);
        assert_eq!(m.icon_for(20), Some("i/32.png"));
        assert_eq!(m.icon_for(64), Some("i/32.png"));
        assert_eq!(m.key.as_deref(), Some("QUJD"));
    }

    #[test]
    fn mv2_hosts_split_and_bom() {
        let mut j = vec![0xEF, 0xBB, 0xBF];
        j.extend_from_slice(br#"{"name":"__MSG_n__","version":"2","browser_action":{"default_popup":"./p.html?x=1"},"options_page":"o.html","permissions":["storage","https://*.example.com/*"],"icons":{"128":"big.png"}}"#);
        let m = Manifest::parse(&j, |k, _| (k == "__MSG_n__").then(|| "Nombre".to_owned())).unwrap();
        assert_eq!(m.manifest_version, 2);
        assert_eq!(m.name, "Nombre");
        assert_eq!(m.popup.as_deref(), Some("p.html"));
        assert_eq!(m.permissions, vec!["storage".to_string()]);
        assert_eq!(m.host_permissions, vec!["https://*.example.com/*".to_string()]);
        assert_eq!(m.icons, vec![(128, "big.png".into())]);
    }

    #[test]
    fn rejects_unsafe_paths_and_garbage() {
        let j = br#"{"name":"x","version":"1","action":{"default_popup":"../../evil.html"},"options_page":"C:/Windows/x.html","icons":{"16":"/abs.png","32":"a/../b.png"}}"#;
        let m = Manifest::parse(j, none).unwrap();
        assert_eq!(m.popup, None);
        assert_eq!(m.options, None);
        assert_eq!(m.icons, vec![(16, "abs.png".into())]);
        assert!(Manifest::parse(b"[1,2]", none).is_none());
        assert!(Manifest::parse(b"{\"version\":\"1\"}", none).is_none());
        assert!(Manifest::parse(b"no json", none).is_none());
        assert_eq!(safe_rel("a\\b.html").as_deref(), Some("a/b.html"));
        assert_eq!(safe_rel("a//b"), None);
    }

    #[test]
    fn permission_warnings() {
        let j = br#"{"name":"x","version":"1","manifest_version":3,"permissions":["storage","tabs","webNavigation","declarativeNetRequest"],"host_permissions":["<all_urls>"]}"#;
        let w = warnings(&Manifest::parse(j, none).unwrap());
        assert_eq!(w.len(), 3, "{w:?}"); // todos los sitios + historial (una vez) + bloquear contenido
        let j = br#"{"name":"x","version":"1","manifest_version":3,"permissions":["storage"],"content_scripts":[{"matches":["https://www.youtube.com/*","https://m.youtube.com/*"]}]}"#;
        let w = warnings(&Manifest::parse(j, none).unwrap());
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("m.youtube.com") && w[0].contains("www.youtube.com"));
        let j = br#"{"name":"x","version":"1","permissions":["storage","alarms"]}"#;
        assert!(warnings(&Manifest::parse(j, none).unwrap()).is_empty());
    }
}
