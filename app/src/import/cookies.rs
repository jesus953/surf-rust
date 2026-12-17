//! Cookies de un perfil de Chromium/Electron (el de Surf): lectura de la base `Network/Cookies` y descifrado.
//!
//! - La clave AES-256 está en `Local State` → `os_crypt.encrypted_key`: base64 de `"DPAPI"` + bloque DPAPI del usuario.
//! - Cada valor (`encrypted_value`) es `"v10"` + 12 bytes de nonce + texto cifrado + 16 bytes de etiqueta (AES-GCM).
//! - Desde la versión 24 de la base (Chromium 130) el texto en claro empieza por SHA-256(`host_key`), que se comprueba
//!   y se quita.
//!
//! Los valores solo viven en memoria ([`Secret`]): no tienen `Debug` ni `Display`, se ponen a cero al soltarlos y
//! ningún mensaje de error los incluye. La base nunca se abre en el perfil de origen, sino sobre una copia instantánea.
use std::path::Path;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use sha2::{Digest, Sha256};
use surf_store::rusqlite::{Connection, OpenFlags};

use super::snapshot;

/// Segundos entre 1601-01-01 (época de Chromium) y 1970-01-01.
const WINDOWS_EPOCH_OFFSET: i64 = 11_644_473_600;

/// Texto secreto: sin `Debug`/`Display`, a cero al soltarlo.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: String) -> Self {
        Self(s)
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // SAFETY: se escriben ceros (UTF-8 válido) sobre el propio búfer.
        unsafe { self.0.as_bytes_mut().fill(0) };
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("«oculto»")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SameSite {
    /// Sin atributo (Chromium lo trata como `Lax`).
    Unspecified,
    None,
    Lax,
    Strict,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cookie {
    /// `host_key` tal cual: con punto inicial vale para el dominio y sus subdominios; sin él, solo para ese host.
    pub host: String,
    pub name: String,
    pub value: Secret,
    pub path: String,
    /// Caducidad en segundos Unix; `None` = cookie de sesión.
    pub expires: Option<f64>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
    /// Clave de partición (CHIPS): sitio de nivel superior, p. ej. `https://ejemplo.com`. `None` = sin particionar.
    pub partition_site: Option<String>,
    pub cross_site_ancestor: bool,
    /// 0 baja, 1 media, 2 alta.
    pub priority: u8,
    /// Esquema con el que se creó: 0 sin dato, 1 http, 2 https. Y su puerto (-1 sin dato).
    pub source_scheme: u8,
    pub source_port: i32,
    /// Última modificación (microsegundos de Chromium): decide entre dos almacenes con la misma cookie.
    pub last_update: i64,
}

impl Cookie {
    /// Identidad de una cookie dentro de un almacén.
    pub fn key(&self) -> (String, String, String, Option<String>) {
        (self.host.clone(), self.name.clone(), self.path.clone(), self.partition_site.clone())
    }
    pub fn is_partitioned(&self) -> bool {
        self.partition_site.is_some()
    }
}

/// Qué pasó con las filas de una base de cookies (solo recuentos).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct ReadStats {
    pub rows: usize,
    /// Cookies válidas que se han leído.
    pub read: usize,
    pub expired: usize,
    pub session: usize,
    pub partitioned: usize,
    /// No se pudieron descifrar (clave distinta, datos dañados o prefijo de dominio que no cuadra).
    pub undecryptable: usize,
    /// Cifrado que esta versión no entiende (p. ej. `v20` de Chrome).
    pub unsupported: usize,
    pub hosts: usize,
}

#[derive(Default)]
pub struct Jar {
    pub cookies: Vec<Cookie>,
}

impl Jar {
    /// Añade las cookies de `other` que no estén ya (misma identidad): el almacén añadido primero manda.
    pub fn merge_missing(&mut self, other: Vec<Cookie>) -> usize {
        let have: std::collections::HashSet<_> = self.cookies.iter().map(Cookie::key).collect();
        let before = self.cookies.len();
        self.cookies.extend(other.into_iter().filter(|c| !have.contains(&c.key())));
        self.cookies.len() - before
    }
    pub fn len(&self) -> usize {
        self.cookies.len()
    }
    pub fn host_count(&self) -> usize {
        self.cookies.iter().map(|c| c.host.trim_start_matches('.')).collect::<std::collections::HashSet<_>>().len()
    }
}

/// Clave AES del perfil. Se pone a cero al soltarla.
pub struct OsCryptKey([u8; 32]);

impl Drop for OsCryptKey {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

impl OsCryptKey {
    /// Lee `os_crypt.encrypted_key` de un `Local State` (texto JSON) y lo descifra con DPAPI (usuario actual).
    pub fn from_local_state(json_text: &str) -> Result<Self, String> {
        let v: serde_json::Value = serde_json::from_str(json_text.trim_start_matches('\u{feff}')).map_err(|_| "«Local State» no es JSON válido".to_string())?;
        let b64 = v.pointer("/os_crypt/encrypted_key").and_then(|k| k.as_str()).ok_or("«Local State» sin os_crypt.encrypted_key")?;
        let mut blob = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| "clave de cifrado mal codificada".to_string())?;
        let wrapped = blob.strip_prefix(b"DPAPI").ok_or("clave de cifrado con un formato desconocido (no es DPAPI)")?;
        let mut plain = dpapi_unprotect(wrapped)?;
        blob.fill(0);
        let key: Result<[u8; 32], _> = plain.as_slice().try_into();
        plain.fill(0);
        key.map(Self).map_err(|_| "la clave de cifrado no mide 32 bytes".to_string())
    }

    #[cfg(test)]
    pub fn from_bytes(k: [u8; 32]) -> Self {
        Self(k)
    }

    /// Descifra un `encrypted_value`. `host` = `host_key` de la fila; `has_host_hash` = base de versión ≥ 24.
    fn decrypt(&self, encrypted: &[u8], host: &str, has_host_hash: bool) -> Result<Secret, Fail> {
        let body = match encrypted.get(..3) {
            Some(b"v10") => &encrypted[3..],
            Some(b"v11") | Some(b"v20") => return Err(Fail::Unsupported),
            _ => return Err(Fail::Unsupported),
        };
        if body.len() < 12 + 16 {
            return Err(Fail::Undecryptable);
        }
        let (nonce, ct) = body.split_at(12);
        let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&self.0));
        let mut plain = cipher.decrypt(Nonce::from_slice(nonce), ct).map_err(|_| Fail::Undecryptable)?;
        let value = if has_host_hash {
            let digest = Sha256::digest(host.as_bytes());
            match plain.strip_prefix(digest.as_slice()) {
                Some(rest) => rest.to_vec(),
                None => {
                    plain.fill(0);
                    return Err(Fail::Undecryptable);
                }
            }
        } else {
            plain.clone()
        };
        plain.fill(0);
        String::from_utf8(value).map(Secret::new).map_err(|e| {
            let mut bytes = e.into_bytes();
            bytes.fill(0);
            Fail::Undecryptable
        })
    }
}

enum Fail {
    Undecryptable,
    Unsupported,
}

#[cfg(windows)]
fn dpapi(input: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let blob_in = CRYPT_INTEGER_BLOB { cbData: input.len() as u32, pbData: input.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `blob_in` apunta a `input` durante la llamada; `out` lo reserva el sistema y se libera con LocalFree.
    unsafe {
        let r = if protect {
            CryptProtectData(&blob_in, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&blob_in, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if r.is_err() || out.pbData.is_null() {
            return Err(if protect { "DPAPI no pudo proteger los datos".into() } else { "DPAPI no pudo abrir la clave (¿perfil de otro usuario u otro equipo?)".into() });
        }
        let slice = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let v = slice.to_vec();
        slice.fill(0);
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(v)
    }
}

#[cfg(not(windows))]
fn dpapi(_input: &[u8], _protect: bool) -> Result<Vec<u8>, String> {
    Err("DPAPI solo existe en Windows".into())
}

fn dpapi_unprotect(blob: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(blob, false)
}

#[cfg(test)]
pub fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(plain, true)
}

/// Microsegundos desde 1601 → segundos Unix.
fn chromium_to_unix(us: i64) -> f64 {
    us as f64 / 1e6 - WINDOWS_EPOCH_OFFSET as f64
}

/// Lee y descifra todas las cookies vigentes de una base (ya copiada fuera del perfil). `now_unix` = ahora.
pub fn read_db(db: &Path, key: &OsCryptKey, now_unix: f64) -> Result<(Vec<Cookie>, ReadStats), String> {
    let err = |e: surf_store::rusqlite::Error| format!("base de cookies: {e}");
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(err)?;
    let version: i64 = conn.query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get::<_, String>(0)).ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let columns: Vec<String> = {
        let mut st = conn.prepare("SELECT name FROM pragma_table_info('cookies')").map_err(err)?;
        let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(err)?;
        rows.filter_map(Result::ok).collect()
    };
    if !columns.iter().any(|c| c == "encrypted_value") {
        return Err("base de cookies con un esquema desconocido".into());
    }
    // Columnas que no existen en versiones antiguas → valor neutro.
    let col = |name: &str, default: &str| if columns.iter().any(|c| c == name) { name.to_owned() } else { default.to_owned() };
    let sql = format!(
        "SELECT host_key, name, value, encrypted_value, path, expires_utc, is_secure, is_httponly, has_expires, {}, {}, {}, {}, {}, {}, {} FROM cookies",
        col("samesite", "-1"),
        col("top_frame_site_key", "''"),
        col("has_cross_site_ancestor", "0"),
        col("priority", "1"),
        col("last_update_utc", "0"),
        col("source_scheme", "0"),
        col("source_port", "-1"),
    );
    let mut st = conn.prepare(&sql).map_err(err)?;
    let mut rows = st.query([]).map_err(err)?;
    let mut stats = ReadStats::default();
    let mut out = Vec::new();
    while let Some(r) = rows.next().map_err(err)? {
        stats.rows += 1;
        let host: String = r.get(0).map_err(err)?;
        let name: String = r.get(1).map_err(err)?;
        let plain: String = r.get(2).unwrap_or_default();
        let encrypted: Vec<u8> = r.get(3).unwrap_or_default();
        let path: String = r.get(4).unwrap_or_else(|_| "/".into());
        let expires_utc: i64 = r.get(5).unwrap_or(0);
        let has_expires = r.get::<_, i64>(8).unwrap_or(1) != 0;
        let expires = (has_expires && expires_utc != 0).then(|| chromium_to_unix(expires_utc));
        if expires.is_some_and(|e| e <= now_unix) {
            stats.expired += 1;
            continue;
        }
        let value = if encrypted.is_empty() {
            Secret::new(plain)
        } else {
            match key.decrypt(&encrypted, &host, version >= 24) {
                Ok(v) => v,
                Err(Fail::Undecryptable) => {
                    stats.undecryptable += 1;
                    continue;
                }
                Err(Fail::Unsupported) => {
                    stats.unsupported += 1;
                    continue;
                }
            }
        };
        let partition: String = r.get(10).unwrap_or_default();
        let cookie = Cookie {
            host,
            name,
            value,
            path,
            expires,
            secure: r.get::<_, i64>(6).unwrap_or(0) != 0,
            http_only: r.get::<_, i64>(7).unwrap_or(0) != 0,
            same_site: match r.get::<_, i64>(9).unwrap_or(-1) {
                0 => SameSite::None,
                1 => SameSite::Lax,
                2 => SameSite::Strict,
                _ => SameSite::Unspecified,
            },
            partition_site: (!partition.is_empty()).then_some(partition),
            cross_site_ancestor: r.get::<_, i64>(11).unwrap_or(0) != 0,
            priority: r.get::<_, i64>(12).unwrap_or(1).clamp(0, 2) as u8,
            last_update: r.get(13).unwrap_or(0),
            source_scheme: r.get::<_, i64>(14).unwrap_or(0).clamp(0, 2) as u8,
            source_port: r.get::<_, i64>(15).unwrap_or(-1).clamp(-1, 65535) as i32,
        };
        if cookie.expires.is_none() {
            stats.session += 1;
        }
        if cookie.is_partitioned() {
            stats.partitioned += 1;
        }
        out.push(cookie);
    }
    stats.read = out.len();
    stats.hosts = out.iter().map(|c| c.host.trim_start_matches('.')).collect::<std::collections::HashSet<_>>().len();
    Ok((out, stats))
}

/// Dónde guarda cookies un perfil de Surf, por orden de preferencia: la partición de las pestañas
/// (`persist:horizon`, que es la que usan los `<webview>`) y la sesión por defecto de Electron (ventanas emergentes
/// y ajustes). La partición `surf-app-session` es la de la propia interfaz (iconos y miniaturas): no lleva sesiones.
pub fn stores(profile: &Path) -> Vec<(&'static str, std::path::PathBuf)> {
    vec![("horizon", profile.join("Partitions").join("horizon").join("Network")), ("default", profile.join("Network"))]
}

/// Lee las cookies de un perfil de Surf: copia cada base a `tmp`, la descifra y junta los almacenes.
/// Devuelve el tarro y los recuentos por almacén. `Err` solo si no hay clave; un almacén ilegible se anota y se sigue.
pub fn read_profile(profile: &Path, tmp: &Path, now_unix: f64) -> Result<(Jar, Vec<(String, Result<ReadStats, String>)>), String> {
    let local_state = std::fs::read_to_string(profile.join("Local State")).map_err(|e| format!("no se puede leer «Local State»: {e}"))?;
    let key = OsCryptKey::from_local_state(&local_state)?;
    let mut jar = Jar::default();
    let mut per_store = Vec::new();
    for (name, dir) in stores(profile) {
        if !dir.join("Cookies").is_file() {
            continue;
        }
        let copy_dir = tmp.join(format!("cookies-{name}"));
        let result = snapshot::snapshot_sqlite(&dir, "Cookies", &copy_dir)
            .map_err(|e| match e.raw_os_error() {
                // 32 = ERROR_SHARING_VIOLATION, 33 = ERROR_LOCK_VIOLATION: Surf abierto con la base bloqueada.
                Some(32) | Some(33) => "Surf tiene bloqueada la base de cookies: ciérralo y repite la importación".to_string(),
                _ => format!("no se pudo copiar la base de cookies: {e}"),
            })
            .and_then(|db| read_db(&db, &key, now_unix));
        let _ = std::fs::remove_dir_all(&copy_dir);
        per_store.push((
            name.to_owned(),
            result.map(|(cookies, stats)| {
                jar.merge_missing(cookies);
                stats
            }),
        ));
    }
    Ok((jar, per_store))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Esquema de la tabla de cookies de Chromium 130+ (versión 24).
    const SCHEMA: &str = "CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
        CREATE TABLE cookies(creation_utc INTEGER NOT NULL, host_key TEXT NOT NULL, top_frame_site_key TEXT NOT NULL, name TEXT NOT NULL,
          value TEXT NOT NULL, encrypted_value BLOB NOT NULL, path TEXT NOT NULL, expires_utc INTEGER NOT NULL, is_secure INTEGER NOT NULL,
          is_httponly INTEGER NOT NULL, last_access_utc INTEGER NOT NULL, has_expires INTEGER NOT NULL, is_persistent INTEGER NOT NULL,
          priority INTEGER NOT NULL, samesite INTEGER NOT NULL, source_scheme INTEGER NOT NULL, source_port INTEGER NOT NULL,
          last_update_utc INTEGER NOT NULL, source_type INTEGER NOT NULL, has_cross_site_ancestor INTEGER NOT NULL);
        CREATE UNIQUE INDEX cookies_unique_index ON cookies(host_key, top_frame_site_key, has_cross_site_ancestor, name, path, source_scheme, source_port);";

    pub struct Row<'a> {
        pub host: &'a str,
        pub name: &'a str,
        pub value: &'a str,
        pub path: &'a str,
        /// Segundos Unix; `None` = de sesión.
        pub expires: Option<i64>,
        pub secure: bool,
        pub http_only: bool,
        pub same_site: i64,
        pub partition: &'a str,
    }

    pub fn encrypt(key: &[u8; 32], host: &str, value: &[u8], with_hash: bool, nonce_seed: u8) -> Vec<u8> {
        let mut plain = if with_hash { Sha256::digest(host.as_bytes()).to_vec() } else { Vec::new() };
        plain.extend_from_slice(value);
        let nonce = [nonce_seed; 12];
        let ct = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key)).encrypt(Nonce::from_slice(&nonce), plain.as_slice()).unwrap();
        let mut out = b"v10".to_vec();
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        out
    }

    /// Escribe una base de cookies como la de Chromium con las filas dadas, cifradas con `key`.
    pub fn write_db(path: &Path, key: &[u8; 32], version: i64, rows: &[Row]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let _ = std::fs::remove_file(path);
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute("INSERT INTO meta VALUES('version', ?1)", [version.to_string()]).unwrap();
        for (i, r) in rows.iter().enumerate() {
            let enc = encrypt(key, r.host, r.value.as_bytes(), version >= 24, i as u8 + 1);
            let expires = r.expires.map_or(0, |e| (e + WINDOWS_EPOCH_OFFSET) * 1_000_000);
            conn.execute(
                "INSERT INTO cookies VALUES(?1, ?2, ?3, ?4, '', ?5, ?6, ?7, ?8, ?9, 0, ?10, ?10, 1, ?11, 2, 443, ?1, 0, 0)",
                surf_store::rusqlite::params![13_400_000_000_000_000i64 + i as i64, r.host, r.partition, r.name, enc, r.path, expires, r.secure, r.http_only, r.expires.is_some(), r.same_site],
            )
            .unwrap();
        }
    }

    /// `Local State` con la clave envuelta con DPAPI del usuario que ejecuta la prueba.
    pub fn local_state(key: &[u8; 32]) -> String {
        let mut blob = b"DPAPI".to_vec();
        blob.extend(dpapi_protect(key).unwrap());
        serde_json::json!({"os_crypt": {"audit_enabled": true, "encrypted_key": base64::engine::general_purpose::STANDARD.encode(blob)}}).to_string()
    }

    pub const NOW: f64 = 1_800_000_000.0;

    /// Filas de prueba: de todo un poco. Los valores son inventados.
    pub fn sample_rows() -> Vec<Row<'static>> {
        vec![
            Row { host: ".ejemplo.test", name: "sid", value: "valor-secreto-1", path: "/", expires: Some(1_900_000_000), secure: true, http_only: true, same_site: 0, partition: "" },
            Row { host: "www.ejemplo.test", name: "__Host-tok", value: "ñandú=€;ok", path: "/", expires: Some(1_900_000_100), secure: true, http_only: true, same_site: 2, partition: "" },
            Row { host: "www.ejemplo.test", name: "pref", value: "", path: "/app", expires: Some(1_900_000_200), secure: false, http_only: false, same_site: -1, partition: "" },
            Row { host: ".otro.test", name: "caducada", value: "x", path: "/", expires: Some(1_700_000_000), secure: true, http_only: false, same_site: 1, partition: "" },
            Row { host: ".otro.test", name: "sesion", value: "s", path: "/", expires: None, secure: true, http_only: false, same_site: 1, partition: "" },
            Row { host: ".incrustado.test", name: "chips", value: "p", path: "/", expires: Some(1_900_000_300), secure: true, http_only: true, same_site: 0, partition: "https://ejemplo.test" },
        ]
    }

    #[test]
    fn decrypts_synthetic_profile_with_dpapi_wrapped_key() {
        let tmp = snapshot::TempDir::new(&std::env::temp_dir(), "cookies").unwrap();
        let profile = tmp.path().join("Surf");
        let key = [7u8; 32];
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("Local State"), local_state(&key)).unwrap();
        let rows = sample_rows();
        write_db(&profile.join("Partitions").join("horizon").join("Network").join("Cookies"), &key, 24, &rows);
        // Sesión por defecto: una cookie repetida (pierde frente a la de las pestañas) y una nueva.
        write_db(
            &profile.join("Network").join("Cookies"),
            &key,
            24,
            &[
                Row { host: ".ejemplo.test", name: "sid", value: "valor-viejo", path: "/", expires: Some(1_900_000_000), secure: true, http_only: true, same_site: 0, partition: "" },
                Row { host: "login.ejemplo.test", name: "extra", value: "e", path: "/", expires: Some(1_900_000_000), secure: true, http_only: false, same_site: 1, partition: "" },
            ],
        );
        let before = snapshot::walk(&profile).unwrap();
        let (jar, per_store) = read_profile(&profile, &tmp.path().join("work"), NOW).unwrap();
        assert_eq!(snapshot::walk(&profile).unwrap(), before, "el origen no debe cambiar (ni -journal ni -shm)");
        let stats: Vec<_> = per_store.iter().map(|(n, r)| (n.as_str(), r.clone().unwrap())).collect();
        assert_eq!(stats[0].0, "horizon");
        assert_eq!(stats[0].1, ReadStats { rows: 6, read: 5, expired: 1, session: 1, partitioned: 1, undecryptable: 0, unsupported: 0, hosts: 4 });
        assert_eq!(stats[1].1.read, 2);
        assert_eq!(jar.len(), 6, "5 de las pestañas + 1 nueva de la sesión por defecto");
        let get = |name: &str| jar.cookies.iter().find(|c| c.name == name).unwrap();
        let sid = get("sid");
        assert_eq!((sid.host.as_str(), sid.value.expose(), sid.path.as_str()), (".ejemplo.test", "valor-secreto-1", "/"));
        assert_eq!((sid.expires, sid.secure, sid.http_only, sid.same_site), (Some(1_900_000_000.0), true, true, SameSite::None));
        let host = get("__Host-tok");
        assert_eq!((host.host.as_str(), host.value.expose(), host.same_site), ("www.ejemplo.test", "ñandú=€;ok", SameSite::Strict));
        let pref = get("pref");
        assert_eq!((pref.value.expose(), pref.path.as_str(), pref.secure, pref.http_only, pref.same_site), ("", "/app", false, false, SameSite::Unspecified));
        assert_eq!(get("sesion").expires, None);
        assert_eq!(get("chips").partition_site.as_deref(), Some("https://ejemplo.test"));
        assert_eq!(get("extra").host, "login.ejemplo.test");
        assert_eq!(format!("{:?}", sid.value), "«oculto»");
        assert!(!format!("{sid:?}").contains("valor-secreto"));
    }

    #[test]
    fn older_layout_wrong_key_and_tampered_rows() {
        let tmp = snapshot::TempDir::new(&std::env::temp_dir(), "cookies").unwrap();
        let key = [9u8; 32];
        let db = tmp.path().join("Cookies");
        // Versión 23: el valor no lleva el SHA-256 del dominio delante.
        write_db(&db, &key, 23, &[Row { host: ".a.test", name: "n", value: "antiguo", path: "/", expires: Some(1_900_000_000), secure: false, http_only: false, same_site: 1, partition: "" }]);
        let (c, s) = read_db(&db, &OsCryptKey::from_bytes(key), NOW).unwrap();
        assert_eq!((c[0].value.expose(), s.read), ("antiguo", 1));
        // Clave equivocada: nada se descifra y nada se inventa.
        let (c, s) = read_db(&db, &OsCryptKey::from_bytes([1u8; 32]), NOW).unwrap();
        assert_eq!((c.len(), s.undecryptable), (0, 1));
        // Versión 24 con una fila movida a otro dominio (el prefijo no cuadra), otra `v20` y otra truncada.
        write_db(&db, &key, 24, &[Row { host: ".a.test", name: "ok", value: "v", path: "/", expires: Some(1_900_000_000), secure: false, http_only: false, same_site: 1, partition: "" }]);
        let conn = Connection::open(&db).unwrap();
        let moved = encrypt(&key, ".otro.test", b"robada", true, 50);
        let mut v20 = encrypt(&key, ".a.test", b"x", true, 51);
        v20[..3].copy_from_slice(b"v20");
        for (name, blob) in [("movida", moved), ("v20", v20), ("corta", b"v10abc".to_vec())] {
            conn.execute("INSERT INTO cookies VALUES(1, '.a.test', '', ?1, '', ?2, '/', 0, 0, 0, 0, 0, 0, 1, 1, 2, 443, 1, 0, 0)", surf_store::rusqlite::params![name, blob]).unwrap();
        }
        drop(conn);
        let (c, s) = read_db(&db, &OsCryptKey::from_bytes(key), NOW).unwrap();
        assert_eq!(c.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["ok"]);
        assert_eq!((s.rows, s.read, s.undecryptable, s.unsupported), (4, 1, 2, 1));
    }

    #[test]
    fn local_state_errors_do_not_leak() {
        assert!(OsCryptKey::from_local_state("{}").is_err());
        assert!(OsCryptKey::from_local_state(r#"{"os_crypt":{"encrypted_key":"QUJD"}}"#).is_err());
        let not_dpapi = base64::engine::general_purpose::STANDARD.encode(b"DPAPIbasura-que-no-es-un-bloque");
        let e = OsCryptKey::from_local_state(&format!(r#"{{"os_crypt":{{"encrypted_key":"{not_dpapi}"}}}}"#)).err().unwrap();
        assert!(!e.contains("basura"));
    }

    /// Recuento sobre el perfil de desarrollo (copia del real). Solo números: ni nombres ni valores.
    #[test]
    fn dev_profile_counts_only() {
        let Some(profile) = std::env::var_os("SURF_IMPORT_TEST_PROFILE").map(std::path::PathBuf::from).or_else(|| std::env::var_os("LOCALAPPDATA").map(|l| std::path::PathBuf::from(l).join("Temp").join("s60").join("Surf"))).filter(|p| p.join("Local State").is_file()) else {
            eprintln!("sin perfil de desarrollo: prueba omitida");
            return;
        };
        let tmp = snapshot::TempDir::new(&std::env::temp_dir(), "cookies-dev").unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
        let (jar, per_store) = read_profile(&profile, tmp.path(), now).unwrap();
        for (name, r) in &per_store {
            let s = r.as_ref().unwrap();
            eprintln!("{name}: {s:?}");
            assert_eq!(s.undecryptable, 0, "todas las filas deben descifrarse con la clave del perfil");
            assert_eq!(s.unsupported, 0);
            assert_eq!(s.rows, s.read + s.expired);
        }
        eprintln!("total {} cookies de {} hosts", jar.len(), jar.host_count());
        assert!(jar.len() > 0);
        assert!(std::fs::read_dir(tmp.path()).unwrap().next().is_none(), "no deben quedar copias de la base");
    }
}
