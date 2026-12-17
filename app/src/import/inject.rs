//! Paso de las cookies importadas al perfil de WebView2 de la aplicación, siempre por la API de WebView2 (nunca
//! escribiendo su base de datos):
//! - `ICoreWebView2CookieManager::AddOrUpdateCookie` para las que esa API representa con exactitud;
//! - `Network.setCookie` del protocolo DevTools (`CallDevToolsProtocolMethod`) para las que no: particionadas (CHIPS),
//!   sin atributo SameSite (el gestor obligaría a ponerles `Lax`) o con prioridad distinta de la normal.
//!
//! Después se leen de vuelta con `GetCookies("")` (gestor) y `Network.getAllCookies` y se comparan nombre, dominio,
//! ruta, valor (en memoria) y atributos. No se navega a ningún sitio: basta un webview en `about:blank`.
//!
//! Todo es asíncrono sobre el hilo de la interfaz: [`Injector::begin`] lanza el trabajo y [`Injector::poll`] se
//! consulta en cada fotograma (o desde el bucle de mensajes de `host::Host`, que es lo que hace la línea de órdenes).
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use serde_json::{json, Value};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{take_pwstr, CallDevToolsProtocolMethodCompletedHandler, GetCookiesCompletedHandler};
use windows::core::{Interface, BOOL, HSTRING, PWSTR};

use super::cookies::{Cookie, SameSite, Secret};

/// Chromium no deja que una cookie caduque a más de 400 días vista: al ponerla recorta la fecha.
const MAX_AGE_SECS: f64 = 400.0 * 86_400.0;

/// Qué hacer con una cookie que ya existe en el destino (mismo nombre, dominio, ruta y partición).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Manda el origen: se sobrescribe (primera importación, «reemplazar»).
    SourceWins,
    /// Se respeta la del destino (reimportación: la sesión de la copia puede ser más reciente).
    MissingOnly,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct InjectReport {
    /// Cookies que se ofrecieron.
    pub offered: usize,
    /// Ya estaban en el destino y se respetaron (`Mode::MissingOnly`).
    pub kept_existing: usize,
    /// Puestas con el gestor de cookies de WebView2.
    pub set_manager: usize,
    /// Puestas con el protocolo DevTools.
    pub set_devtools: usize,
    /// Rechazadas por WebView2 (nombre o valor que no admite, dominio no válido…).
    pub rejected: usize,
    /// Leídas de vuelta con el mismo valor y los mismos atributos.
    pub verified: usize,
    /// De las comprobadas, cuántas devuelve también el gestor de cookies con el mismo valor.
    pub seen_by_manager: usize,
    /// No aparecen al leer de vuelta.
    pub missing_after: usize,
    /// Aparecen, pero con algún atributo distinto (ver `differing_fields`).
    pub differing: usize,
    pub differing_fields: BTreeMap<String, usize>,
    /// Cookies que hay en el perfil de destino al terminar.
    pub total_in_profile: usize,
}

/// Una cookie tal como la devuelve WebView2.
struct Seen {
    name: String,
    domain: String,
    path: String,
    value: Secret,
    expires: Option<f64>,
    secure: bool,
    http_only: bool,
    same_site: SameSite,
    partition: Option<String>,
}

type Key = (String, String, String, Option<String>);

impl Seen {
    fn key(&self) -> Key {
        (self.domain.clone(), self.name.clone(), self.path.clone(), self.partition.clone())
    }
}

/// Las dos lecturas del perfil.
struct Lists {
    manager: Vec<Seen>,
    /// `None` si DevTools no contestó: entonces solo se sabe lo que dice el gestor (sin particiones ni «sin SameSite»).
    devtools: Option<Vec<Seen>>,
}

impl Lists {
    /// La lectura más completa disponible.
    fn best(&self) -> &[Seen] {
        self.devtools.as_deref().unwrap_or(&self.manager)
    }
    fn exact(&self) -> bool {
        self.devtools.is_some()
    }
}

#[derive(Default)]
struct Shared {
    manager_list: Option<Result<Vec<Seen>, String>>,
    devtools_list: Option<Result<Vec<Seen>, String>>,
    /// Respuestas de `Network.setCookie` que faltan, las que salieron bien y los índices de las que fallaron.
    devtools_pending: usize,
    devtools_ok: Vec<usize>,
    devtools_failed: Vec<usize>,
}

enum Phase {
    /// Esperando el inventario inicial del destino.
    Inventory,
    /// Esperando las respuestas de DevTools.
    Setting,
    /// Esperando la lectura de comprobación.
    Verifying,
    Done,
}

pub struct Injector {
    core: ICoreWebView2,
    manager: ICoreWebView2CookieManager,
    cookies: Vec<Cookie>,
    mode: Mode,
    shared: Rc<RefCell<Shared>>,
    phase: Phase,
    report: InjectReport,
    /// Índices de `cookies` que se pusieron de verdad (para comprobarlas).
    set: Vec<usize>,
    /// Índices de las que no aparecieron o quedaron distintas (diagnóstico en pruebas).
    #[cfg_attr(not(test), allow(dead_code))]
    problems: Vec<usize>,
    started: std::time::Instant,
}

fn pw(f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut s = PWSTR::null();
    match f(&mut s) {
        Ok(()) => take_pwstr(s),
        Err(_) => String::new(),
    }
}

unsafe fn seen_from_manager(c: &ICoreWebView2Cookie) -> Seen {
    let mut expires = -1.0f64;
    let _ = c.Expires(&mut expires);
    let (mut secure, mut http_only, mut session) = (BOOL(0), BOOL(0), BOOL(0));
    let _ = c.IsSecure(&mut secure);
    let _ = c.IsHttpOnly(&mut http_only);
    let _ = c.IsSession(&mut session);
    let mut ss = COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX;
    let _ = c.SameSite(&mut ss);
    Seen {
        name: pw(|p| c.Name(p)),
        domain: pw(|p| c.Domain(p)),
        path: pw(|p| c.Path(p)),
        value: Secret::new(pw(|p| c.Value(p))),
        expires: (!session.as_bool() && expires >= 0.0).then_some(expires),
        secure: secure.as_bool(),
        http_only: http_only.as_bool(),
        same_site: if ss == COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE {
            SameSite::None
        } else if ss == COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT {
            SameSite::Strict
        } else {
            SameSite::Lax
        },
        partition: None,
    }
}

/// Cookies de una respuesta de `Network.getAllCookies`.
fn seen_from_devtools(json_text: &str) -> Result<Vec<Seen>, String> {
    let v: Value = serde_json::from_str(json_text).map_err(|_| "respuesta de DevTools ilegible".to_string())?;
    let list = v.get("cookies").and_then(Value::as_array).ok_or("respuesta de DevTools sin cookies")?;
    Ok(list
        .iter()
        .map(|c| {
            let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
            let b = |k: &str| c.get(k).and_then(Value::as_bool).unwrap_or(false);
            let partition = match c.get("partitionKey") {
                Some(Value::Object(o)) => o.get("topLevelSite").and_then(Value::as_str).map(str::to_owned),
                Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
                _ => None,
            };
            Seen {
                name: s("name"),
                domain: s("domain"),
                path: s("path"),
                value: Secret::new(s("value")),
                expires: if b("session") { None } else { c.get("expires").and_then(Value::as_f64).filter(|e| *e >= 0.0) },
                secure: b("secure"),
                http_only: b("httpOnly"),
                same_site: match c.get("sameSite").and_then(Value::as_str) {
                    Some("None") => SameSite::None,
                    Some("Lax") => SameSite::Lax,
                    Some("Strict") => SameSite::Strict,
                    _ => SameSite::Unspecified,
                },
                partition,
            }
        })
        .collect())
}

fn wipe(mut s: String) {
    // SAFETY: ceros sobre el propio búfer (UTF-8 válido).
    unsafe { s.as_bytes_mut().fill(0) };
}

/// ¿Representa el gestor de cookies de WebView2 esta cookie sin perder nada?
fn manager_is_exact(c: &Cookie) -> bool {
    !c.is_partitioned() && c.same_site != SameSite::Unspecified && c.priority == 1
}

impl Injector {
    /// Empieza a pasar `cookies` al perfil del webview `core`. No bloquea: hay que llamar a [`Injector::poll`].
    pub fn begin(core: &ICoreWebView2, cookies: Vec<Cookie>, mode: Mode) -> Result<Self, String> {
        let manager = unsafe { core.cast::<ICoreWebView2_2>().and_then(|c| c.CookieManager()) }.map_err(|e| format!("WebView2 sin gestor de cookies: {e}"))?;
        let mut me = Self {
            core: core.clone(),
            manager,
            report: InjectReport { offered: cookies.len(), ..Default::default() },
            cookies,
            mode,
            shared: Rc::new(RefCell::new(Shared::default())),
            phase: Phase::Inventory,
            set: Vec::new(),
            problems: Vec::new(),
            started: std::time::Instant::now(),
        };
        me.request_lists()?;
        Ok(me)
    }

    /// Pide las dos lecturas del perfil (gestor y DevTools).
    fn request_lists(&mut self) -> Result<(), String> {
        {
            let mut sh = self.shared.borrow_mut();
            sh.manager_list = None;
            sh.devtools_list = None;
        }
        let sh = self.shared.clone();
        let handler = GetCookiesCompletedHandler::create(Box::new(move |result, list| {
            let out = match (result, list) {
                (Ok(()), Some(list)) => unsafe {
                    let mut n = 0u32;
                    let _ = list.Count(&mut n);
                    Ok((0..n).filter_map(|i| list.GetValueAtIndex(i).ok()).map(|c| seen_from_manager(&c)).collect())
                },
                (Err(e), _) => Err(format!("GetCookies: {e}")),
                _ => Err("GetCookies sin lista".to_string()),
            };
            sh.borrow_mut().manager_list = Some(out);
            Ok(())
        }));
        unsafe { self.manager.GetCookies(&HSTRING::new(), &handler) }.map_err(|e| format!("GetCookies: {e}"))?;
        let sh = self.shared.clone();
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json_text: String| {
            let out = match result {
                Ok(()) => seen_from_devtools(&json_text),
                Err(e) => Err(format!("Network.getAllCookies: {e}")),
            };
            wipe(json_text);
            sh.borrow_mut().devtools_list = Some(out);
            Ok(())
        }));
        if let Err(e) = unsafe { self.core.CallDevToolsProtocolMethod(&HSTRING::from("Network.getAllCookies"), &HSTRING::from("{}"), &handler) } {
            self.shared.borrow_mut().devtools_list = Some(Err(format!("Network.getAllCookies: {e}")));
        }
        Ok(())
    }

    fn lists_ready(&self) -> bool {
        let sh = self.shared.borrow();
        sh.manager_list.is_some() && sh.devtools_list.is_some()
    }

    fn take_lists(&mut self) -> Result<Lists, String> {
        let mut sh = self.shared.borrow_mut();
        let devtools = sh.devtools_list.take().and_then(Result::ok);
        let manager = sh.manager_list.take().unwrap_or_else(|| Err("WebView2 no devolvió las cookies".into()))?;
        Ok(Lists { manager, devtools })
    }

    fn set_with_manager(&self, c: &Cookie) -> windows::core::Result<()> {
        unsafe {
            let cookie = self.manager.CreateCookie(&HSTRING::from(c.name.as_str()), &HSTRING::from(c.value.expose()), &HSTRING::from(c.host.as_str()), &HSTRING::from(c.path.as_str()))?;
            // Sin caducidad = cookie de sesión (el valor por defecto de WebView2 es -1).
            if let Some(e) = c.expires {
                cookie.SetExpires(e)?;
            }
            cookie.SetIsSecure(c.secure)?;
            cookie.SetIsHttpOnly(c.http_only)?;
            cookie.SetSameSite(match c.same_site {
                SameSite::None => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
                SameSite::Strict => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT,
                // Sin atributo, Chromium aplica Lax: es el equivalente que ofrece esta API (solo se llega aquí si
                // DevTools falló).
                SameSite::Lax | SameSite::Unspecified => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX,
            })?;
            self.manager.AddOrUpdateCookie(&cookie)
        }
    }

    fn set_with_devtools(&self, index: usize) -> windows::core::Result<()> {
        let c = &self.cookies[index];
        let priority = ["Low", "Medium", "High"][usize::from(c.priority.min(2))];
        let mut p = json!({
            "name": c.name, "value": c.value.expose(), "domain": c.host, "path": c.path,
            "secure": c.secure, "httpOnly": c.http_only, "priority": priority,
        });
        if let Some(e) = c.expires {
            p["expires"] = json!(e);
        }
        match c.same_site {
            SameSite::None => p["sameSite"] = json!("None"),
            SameSite::Lax => p["sameSite"] = json!("Lax"),
            SameSite::Strict => p["sameSite"] = json!("Strict"),
            SameSite::Unspecified => {}
        }
        match c.source_scheme {
            1 => p["sourceScheme"] = json!("NonSecure"),
            2 => p["sourceScheme"] = json!("Secure"),
            _ => {}
        }
        if c.source_port > 0 {
            p["sourcePort"] = json!(c.source_port);
        }
        if let Some(site) = &c.partition_site {
            p["partitionKey"] = json!({"topLevelSite": site, "hasCrossSiteAncestor": c.cross_site_ancestor});
        }
        let text = p.to_string();
        let sh = self.shared.clone();
        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json_text: String| {
            let ok = result.is_ok() && serde_json::from_str::<Value>(&json_text).ok().and_then(|v| v.get("success").and_then(Value::as_bool)).unwrap_or(false);
            let mut sh = sh.borrow_mut();
            sh.devtools_pending = sh.devtools_pending.saturating_sub(1);
            if ok {
                sh.devtools_ok.push(index);
            } else {
                sh.devtools_failed.push(index);
            }
            Ok(())
        }));
        let r = unsafe { self.core.CallDevToolsProtocolMethod(&HSTRING::from("Network.setCookie"), &HSTRING::from(text.as_str()), &handler) };
        wipe(text);
        r
    }

    /// Avanza el trabajo. Devuelve el informe cuando ha terminado (y a partir de entonces, siempre el mismo).
    pub fn poll(&mut self) -> Option<InjectReport> {
        // Tope de seguridad: si WebView2 no contesta en 60 s se da por terminado con lo que haya.
        let timed_out = self.started.elapsed() > std::time::Duration::from_secs(60);
        match self.phase {
            Phase::Inventory => {
                if !self.lists_ready() && !timed_out {
                    return None;
                }
                let existing: HashSet<Key> = self.take_lists().map(|l| l.best().iter().map(Seen::key).collect()).unwrap_or_default();
                for i in 0..self.cookies.len() {
                    let c = &self.cookies[i];
                    if self.mode == Mode::MissingOnly && existing.contains(&c.key()) {
                        self.report.kept_existing += 1;
                        continue;
                    }
                    if manager_is_exact(c) {
                        if self.set_with_manager(c).is_ok() {
                            self.report.set_manager += 1;
                            self.set.push(i);
                        } else {
                            self.report.rejected += 1;
                        }
                    } else {
                        self.shared.borrow_mut().devtools_pending += 1;
                        if self.set_with_devtools(i).is_err() {
                            let mut sh = self.shared.borrow_mut();
                            sh.devtools_pending -= 1;
                            sh.devtools_failed.push(i);
                        }
                    }
                }
                self.phase = Phase::Setting;
                None
            }
            Phase::Setting => {
                if self.shared.borrow().devtools_pending > 0 && !timed_out {
                    return None;
                }
                let (ok, failed) = {
                    let mut sh = self.shared.borrow_mut();
                    (std::mem::take(&mut sh.devtools_ok), std::mem::take(&mut sh.devtools_failed))
                };
                self.report.set_devtools = ok.len();
                self.set.extend(ok);
                // Lo que DevTools no aceptó: una normal aún puede entrar por el gestor (pierde solo el matiz que
                // la llevó a DevTools); una particionada no tiene otra vía.
                for i in failed {
                    let c = &self.cookies[i];
                    if !c.is_partitioned() && self.set_with_manager(c).is_ok() {
                        self.report.set_manager += 1;
                        self.set.push(i);
                    } else {
                        self.report.rejected += 1;
                    }
                }
                if self.request_lists().is_err() {
                    self.phase = Phase::Done;
                    return Some(self.report.clone());
                }
                self.phase = Phase::Verifying;
                None
            }
            Phase::Verifying => {
                if !self.lists_ready() && !timed_out {
                    return None;
                }
                let Ok(lists) = self.take_lists() else {
                    self.report.missing_after = self.set.len();
                    self.phase = Phase::Done;
                    return Some(self.report.clone());
                };
                self.verify(&lists);
                self.phase = Phase::Done;
                Some(self.report.clone())
            }
            Phase::Done => Some(self.report.clone()),
        }
    }

    fn verify(&mut self, lists: &Lists) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        self.report.total_in_profile = lists.best().len();
        let by_key: HashMap<Key, &Seen> = lists.best().iter().map(|s| (s.key(), s)).collect();
        let by_manager: HashMap<(&str, &str, &str), &Seen> = lists.manager.iter().map(|s| ((s.domain.as_str(), s.name.as_str(), s.path.as_str()), s)).collect();
        for &i in &self.set {
            let c = &self.cookies[i];
            // Con solo la lectura del gestor no hay particiones: se busca sin ella.
            let key = if lists.exact() { c.key() } else { (c.host.clone(), c.name.clone(), c.path.clone(), None) };
            let Some(s) = by_key.get(&key) else {
                self.report.missing_after += 1;
                self.problems.push(i);
                continue;
            };
            let mut diff: Vec<&str> = Vec::new();
            if s.value != c.value {
                diff.push("valor");
            }
            match (s.expires, c.expires) {
                (None, None) => {}
                (Some(a), Some(b)) if (a - b).abs() <= 1.0 => {}
                // Más de 400 días: Chromium la recorta a ese tope.
                (Some(a), Some(b)) if b > now + MAX_AGE_SECS - 3600.0 && a > now + MAX_AGE_SECS - 3600.0 && a <= b => {}
                _ => diff.push("caducidad"),
            }
            if s.secure != c.secure {
                diff.push("secure");
            }
            if s.http_only != c.http_only {
                diff.push("httpOnly");
            }
            // El gestor no sabe decir «sin atributo»: lo enseña como Lax.
            let same_site_ok = s.same_site == c.same_site || (!lists.exact() && c.same_site == SameSite::Unspecified && s.same_site == SameSite::Lax);
            if !same_site_ok {
                diff.push("sameSite");
            }
            if diff.is_empty() {
                self.report.verified += 1;
                if by_manager.get(&(c.host.as_str(), c.name.as_str(), c.path.as_str())).is_some_and(|m| m.value == c.value) {
                    self.report.seen_by_manager += 1;
                }
            } else {
                self.report.differing += 1;
                self.problems.push(i);
                for d in diff {
                    *self.report.differing_fields.entry(d.to_owned()).or_default() += 1;
                }
            }
        }
    }
}

/// Recuento del perfil de WebView2 (arranque de humo y comprobación tras reabrir). Nunca valores.
pub struct Inventory {
    inner: Injector,
}

impl Inventory {
    pub fn begin(core: &ICoreWebView2) -> Result<Self, String> {
        Ok(Self { inner: Injector::begin(core, Vec::new(), Mode::MissingOnly)? })
    }
    /// `Some((cookies, sitios, particionadas))` cuando termina.
    pub fn poll(&mut self) -> Option<Result<(usize, usize, usize), String>> {
        if !self.inner.lists_ready() {
            return None;
        }
        Some(self.inner.take_lists().map(|l| {
            let all = l.best();
            let hosts: HashSet<&str> = all.iter().map(|s| s.domain.trim_start_matches('.')).collect();
            (all.len(), hosts.len(), all.iter().filter(|s| s.partition.is_some()).count())
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::host::{pump_until, Host};
    use std::time::Duration;

    fn now() -> f64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64()
    }

    fn cookie(host: &str, name: &str, value: &str) -> Cookie {
        Cookie {
            host: host.into(),
            name: name.into(),
            value: Secret::new(value.into()),
            path: "/".into(),
            expires: Some((now() + 30.0 * 86_400.0).floor()),
            secure: true,
            http_only: true,
            same_site: SameSite::Lax,
            partition_site: None,
            cross_site_ancestor: false,
            priority: 1,
            last_update: 0,
            source_scheme: 2,
            source_port: 443,
        }
    }

    /// Cookies inventadas (dominios `.test`) que cubren cada caso: de dominio, de un solo host, con prefijos
    /// `__Host-`/`__Secure-`, sin SameSite, de sesión, particionada, no segura con ruta y valor vacío, prioridad alta
    /// con valor no ASCII y caducidad más allá del tope de Chromium.
    fn sample() -> Vec<Cookie> {
        vec![
            Cookie { same_site: SameSite::None, ..cookie(".ejemplo.test", "sid", "valor-secreto-1") },
            Cookie { same_site: SameSite::Strict, ..cookie("www.ejemplo.test", "__Host-tok", "abc=def%3B") },
            cookie(".ejemplo.test", "__Secure-s", "x"),
            Cookie { same_site: SameSite::Unspecified, secure: false, http_only: false, path: "/app".into(), source_scheme: 1, source_port: 80, ..cookie("www.ejemplo.test", "pref", "") },
            Cookie { expires: None, http_only: false, ..cookie(".otro.test", "sesion", "s") },
            Cookie { same_site: SameSite::None, partition_site: Some("https://ejemplo.test".into()), cross_site_ancestor: true, ..cookie(".incrustado.test", "chips", "p") },
            Cookie { priority: 2, ..cookie("solo.otro.test", "alta", "ñandú €") },
            Cookie { expires: Some((now() + 5.0 * 365.0 * 86_400.0).floor()), ..cookie(".lejos.test", "eterna", "e") },
        ]
    }

    /// Ida y vuelta real por WebView2 en un perfil temporal y sin navegar: poner, leer de vuelta, cerrar, reabrir
    /// (lo que quedó en disco) y repetir sin duplicar.
    #[test]
    fn webview2_roundtrip_with_synthetic_cookies() {
        let tmp = crate::import::snapshot::TempDir::new(&std::env::temp_dir(), "wv2").unwrap();
        let host = match Host::open(tmp.path()) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("sin WebView2 ({e}): prueba omitida");
                return;
            }
        };
        let core = host.core().unwrap();
        let mut inj = Injector::begin(&core, sample(), Mode::MissingOnly).unwrap();
        let rep = pump_until(Duration::from_secs(40), || inj.poll()).expect("WebView2 no contestó");
        eprintln!("{rep:?}");
        for &i in &inj.problems {
            eprintln!("  problema con «{}» de {}", inj.cookies[i].name, inj.cookies[i].host);
        }
        assert_eq!((rep.offered, rep.kept_existing, rep.rejected, rep.missing_after, rep.differing), (8, 0, 0, 0, 0));
        // Por el gestor: las que representa con exactitud. Por DevTools: sin SameSite, particionada y prioridad alta.
        assert_eq!((rep.set_manager, rep.set_devtools), (5, 3));
        assert_eq!((rep.verified, rep.total_in_profile), (8, 8));
        assert_eq!(rep.seen_by_manager, 8, "el gestor de cookies también las devuelve todas");
        drop(inj);
        drop(core);
        assert!(host.close(), "el navegador debe cerrarse");

        // Segunda apertura: lo que quedó en disco (todo menos la de sesión).
        let host = Host::open(tmp.path()).unwrap();
        let core = host.core().unwrap();
        let mut inv = Inventory::begin(&core).unwrap();
        let counts = pump_until(Duration::from_secs(20), || inv.poll()).unwrap().unwrap();
        assert_eq!(counts, (7, 5, 1), "persisten 7 cookies de 5 sitios, 1 particionada");
        drop(inv);
        // Reimportar respetando el destino: solo entra la que falta (la de sesión); las demás no se tocan aunque
        // el origen traiga otro valor.
        let mut again = sample();
        again[0].value = Secret::new("otro-valor".into());
        let mut inj = Injector::begin(&core, again.clone(), Mode::MissingOnly).unwrap();
        let rep = pump_until(Duration::from_secs(40), || inj.poll()).unwrap();
        assert_eq!((rep.kept_existing, rep.set_manager + rep.set_devtools, rep.total_in_profile), (7, 1, 8), "{rep:?}");
        drop(inj);
        // Con «manda el origen» se sobrescribe sin duplicar.
        let mut inj = Injector::begin(&core, again, Mode::SourceWins).unwrap();
        let rep = pump_until(Duration::from_secs(40), || inj.poll()).unwrap();
        assert_eq!((rep.kept_existing, rep.verified, rep.total_in_profile, rep.missing_after + rep.differing), (0, 8, 8, 0), "{rep:?}");
        drop(inj);
        drop(core);
        host.close();
    }

    /// Exploración sobre el perfil de desarrollo: pasa sus cookies a un perfil temporal de WebView2 y dice cuántas
    /// se leen de vuelta. De las que fallan solo se enseñan rasgos (nunca el valor). `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn dev_profile_inject_counts() {
        let profile = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Temp").join("s60").join("Surf");
        let tmp = crate::import::snapshot::TempDir::new(&std::env::temp_dir(), "wv2-dev").unwrap();
        let (jar, _) = crate::import::cookies::read_profile(&profile, &tmp.path().join("work"), now()).unwrap();
        let host = Host::open(&tmp.path().join("dest")).unwrap();
        let core = host.core().unwrap();
        let mut inj = Injector::begin(&core, jar.cookies, Mode::SourceWins).unwrap();
        let rep = pump_until(Duration::from_secs(60), || inj.poll()).expect("WebView2 no contestó");
        eprintln!("{rep:?}");
        for &i in &inj.problems {
            let c = &inj.cookies[i];
            let v = c.value.expose();
            eprintln!(
                "  problema: nombre_len={} prefijo={:?} host_con_punto={} valor_len={} ascii={} ctl={} comillas={} espacio={} coma={} part={} secure={} ss={:?} ruta_raiz={} sesion={}",
                c.name.len(),
                c.name.split('-').next().filter(|p| p.starts_with("__")),
                c.host.starts_with('.'),
                v.len(),
                v.is_ascii(),
                v.bytes().any(|b| b < 0x20 || b == 0x7f),
                v.contains('"'),
                v.contains(' '),
                v.contains(','),
                c.is_partitioned(),
                c.secure,
                c.same_site,
                c.path == "/",
                c.expires.is_none()
            );
        }
        assert_eq!(rep.rejected + rep.missing_after, 0);
        drop(inj);
        drop(core);
        host.close();
    }
}
