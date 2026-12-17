//! Memoria de la importación (`<perfil>/import-state.json`) y regla común para no pisar nada ni duplicar.
//!
//! De cada cosa que se escribe en el destino se apunta una huella de lo que había en el origen y otra de lo que se
//! dejó escrito. Con eso, en otra pasada:
//! - el destino sigue como lo dejamos y el origen no cambió → no se toca (pasada idempotente);
//! - el destino sigue como lo dejamos y el origen cambió → se actualiza;
//! - el destino lo cambió la aplicación (o no lo escribimos nosotros) → se respeta, salvo que se pida reemplazar,
//!   y en ese caso lo que había se aparta en `import-backup/<fecha>/` antes de escribir.
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Qué hacer con lo que ya existe en el destino y no viene de una importación anterior (o cambió después).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Existing {
    /// Respetarlo (reimportar más tarde sin perder lo hecho en la copia).
    #[default]
    Keep,
    /// Sustituirlo por lo de Surf, guardando antes una copia de respaldo (primer arranque: «tráeme mi Surf»).
    Replace,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    /// Huella de lo que había en el origen cuando se importó.
    pub source: String,
    /// Huella de lo que se dejó en el destino.
    pub written: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Ledger {
    #[serde(default)]
    pub version: u32,
    /// Sal de las huellas de datos secretos (para que la huella no sirva para comprobar una clave candidata).
    #[serde(default)]
    pub salt: String,
    #[serde(default)]
    pub last_run: String,
    #[serde(default)]
    pub runs: u32,
    #[serde(default)]
    pub artifacts: BTreeMap<String, Artifact>,
}

impl Ledger {
    pub fn path(dest: &Path) -> PathBuf {
        dest.join("import-state.json")
    }
    pub fn load(dest: &Path) -> Self {
        let mut l: Ledger = std::fs::read(Self::path(dest)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if l.salt.is_empty() {
            l.salt = surf_store::Store::new_id();
        }
        l.version = 1;
        l
    }
    pub fn save(&self, dest: &Path) -> std::io::Result<()> {
        write_atomic(&Self::path(dest), &serde_json::to_vec_pretty(self).unwrap_or_default())
    }
    pub fn record(&mut self, name: &str, source: &str, written: &str) {
        self.artifacts.insert(name.to_owned(), Artifact { source: source.to_owned(), written: written.to_owned() });
    }
}

pub fn sha_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 de un archivo, leído por trozos. `None` si no existe o no se puede leer.
pub fn sha_file(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(hex(&h.finalize()))
}

/// Escritura atómica: archivo temporal al lado + renombrado.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".import-tmp");
    let tmp = path.with_file_name(name);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Escribir. `backup` = lo que hay no es nuestro: apartarlo antes. `existed` = ya había algo.
    Write { backup: bool, existed: bool },
    /// Ya está al día.
    Unchanged,
    /// Hay algo propio de la copia y no se pidió reemplazar.
    Keep,
}

/// La regla común. `dest` = huella de lo que hay ahora en el destino (`None` = no existe); `new_written` = huella de
/// lo que se escribiría, si se conoce de antemano (archivos pequeños).
pub fn decide(prev: Option<&Artifact>, dest: Option<&str>, source: &str, new_written: Option<&str>, policy: Existing) -> Decision {
    let Some(dest) = dest else { return Decision::Write { backup: false, existed: false } };
    if new_written == Some(dest) {
        return Decision::Unchanged;
    }
    let ours = prev.is_some_and(|a| a.written == dest);
    if ours {
        if prev.is_some_and(|a| a.source == source) {
            Decision::Unchanged
        } else {
            Decision::Write { backup: false, existed: true }
        }
    } else if policy == Existing::Replace {
        Decision::Write { backup: true, existed: true }
    } else {
        Decision::Keep
    }
}

/// Carpeta de respaldo de esta pasada: se crea solo si hace falta.
pub struct Backup {
    root: PathBuf,
    pub moved: usize,
}

impl Backup {
    pub fn new(dest: &Path, stamp: &str) -> Self {
        Self { root: dest.join("import-backup").join(stamp), moved: 0 }
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    /// Aparta `path` (archivo o carpeta) en el respaldo, con el nombre relativo `rel`. Si no existe no hace nada.
    pub fn stash(&mut self, path: &Path, rel: &str) -> std::io::Result<()> {
        if !path.exists() {
            return Ok(());
        }
        let target = self.root.join(rel);
        if let Some(p) = target.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::rename(path, &target)?;
        self.moved += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_table() {
        let a = Artifact { source: "s1".into(), written: "w1".into() };
        use Decision::{Unchanged, Write};
        use Existing::{Keep, Replace};
        // No hay nada → se escribe.
        assert_eq!(decide(None, None, "s1", None, Keep), Write { backup: false, existed: false });
        // Lo dejamos nosotros y nada cambió → idempotente.
        assert_eq!(decide(Some(&a), Some("w1"), "s1", None, Keep), Unchanged);
        assert_eq!(decide(Some(&a), Some("w1"), "s1", None, Replace), Unchanged);
        // Lo dejamos nosotros y el origen cambió → se actualiza sin respaldo.
        assert_eq!(decide(Some(&a), Some("w1"), "s2", None, Keep), Write { backup: false, existed: true });
        // La copia lo cambió → se respeta; con «reemplazar», respaldo y escritura.
        assert_eq!(decide(Some(&a), Some("otro"), "s2", None, Keep), Decision::Keep);
        assert_eq!(decide(Some(&a), Some("otro"), "s2", None, Replace), Write { backup: true, existed: true });
        // Existe sin que conste importación → igual que «lo cambió la copia».
        assert_eq!(decide(None, Some("x"), "s1", None, Keep), Decision::Keep);
        // Aunque no conste, si ya es idéntico a lo que se escribiría no hay nada que hacer.
        assert_eq!(decide(None, Some("w9"), "s1", Some("w9"), Keep), Unchanged);
    }

    #[test]
    fn backup_moves_files_aside() {
        let t = crate::import::snapshot::TempDir::new(&std::env::temp_dir(), "ledger").unwrap();
        let f = t.path().join("session.json");
        std::fs::write(&f, b"viejo").unwrap();
        let mut b = Backup::new(t.path(), "20260101-000000");
        b.stash(&f, "session.json").unwrap();
        b.stash(&t.path().join("no-existe"), "x").unwrap();
        assert!(!f.exists());
        assert_eq!(std::fs::read(b.root().join("session.json")).unwrap(), b"viejo");
        assert_eq!(b.moved, 1);
    }
}
