//! Fuente única de verdad de las extensiones instaladas: las carpetas `<perfil>/ext/<id>` y su estado
//! (activada/desactivada) en `<perfil>/extensions.json`. La usan el botón de extensiones, Ajustes → Extensiones y el
//! motor (WebView2). Quitar una extensión mueve su carpeta a `<perfil>/ext-removed/` (recuperable).
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::manifest::Manifest;

#[derive(Clone, Debug)]
pub struct Installed {
    pub id: String,
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub enabled: bool,
    /// Id con el que la cargó WebView2 (el mismo salvo carpetas sin `key` en el manifiesto).
    pub runtime_id: String,
}

impl Installed {
    /// Firma de lo que hay en disco: si cambia (actualización, importación), hay que volver a cargarla en el motor.
    pub fn signature(&self) -> String {
        format!("{}|{}", self.dir.display(), self.manifest.version)
    }
}

/// Estado guardado. Campos desconocidos se conservan.
#[derive(serde::Serialize, serde::Deserialize, Default, Debug, PartialEq)]
pub struct State {
    #[serde(default)]
    pub disabled: Vec<String>,
    /// id de carpeta → id en WebView2, cuando no coinciden.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub aliases: std::collections::BTreeMap<String, String>,
    /// id → firma (carpeta|versión) de lo último que se cargó en el motor.
    #[serde(default)]
    pub loaded: std::collections::BTreeMap<String, String>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

static GENERATION: AtomicU64 = AtomicU64::new(1);

/// Cambia cada vez que algo modifica las extensiones (instalar, quitar, activar). La app lo mira cada fotograma.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

pub fn bump() {
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

fn state_path(profile: &Path) -> PathBuf {
    profile.join("extensions.json")
}

pub fn load_state(profile: &Path) -> State {
    std::fs::read(state_path(profile)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_state(profile: &Path, st: &State) -> std::io::Result<()> {
    let tmp = profile.join("extensions.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(st).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, state_path(profile))
}

pub fn set_enabled(profile: &Path, id: &str, on: bool) -> std::io::Result<()> {
    let mut st = load_state(profile);
    st.disabled.retain(|x| x != id);
    if !on {
        st.disabled.push(id.to_owned());
        st.disabled.sort();
    }
    save_state(profile, &st)?;
    bump();
    Ok(())
}

/// Apunta qué se cargó en el motor (y con qué id, si no es el de la carpeta).
pub fn record_loaded(profile: &Path, id: &str, runtime_id: &str, signature: &str) {
    let mut st = load_state(profile);
    if id != runtime_id {
        st.aliases.insert(id.to_owned(), runtime_id.to_owned());
    } else {
        st.aliases.remove(id);
    }
    st.loaded.insert(id.to_owned(), signature.to_owned());
    let _ = save_state(profile, &st);
}

/// Extensiones instaladas, ordenadas por id (el orden en que se cargan y el que muestra Surf).
pub fn list(profile: &Path) -> Vec<Installed> {
    let st = load_state(profile);
    let Ok(rd) = std::fs::read_dir(profile.join("ext")) else { return Vec::new() };
    let mut v: Vec<Installed> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            let dir = e.path();
            let manifest = Manifest::load(&dir)?;
            let enabled = !st.disabled.contains(&id);
            let runtime_id = st.aliases.get(&id).cloned().unwrap_or_else(|| id.clone());
            Some(Installed { id, dir, manifest, enabled, runtime_id })
        })
        .collect();
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

/// Mueve una carpeta a `<perfil>/ext-removed/<nombre>[-n]`.
pub fn move_to_removed(profile: &Path, src: &Path, name: &str) -> std::io::Result<PathBuf> {
    let bin = profile.join("ext-removed");
    std::fs::create_dir_all(&bin)?;
    let mut dst = bin.join(name);
    let mut n = 1;
    while dst.exists() {
        dst = bin.join(format!("{name}-{n}"));
        n += 1;
    }
    std::fs::rename(src, &dst)?;
    Ok(dst)
}

/// Desinstala: la carpeta va a `ext-removed/` y el motor la quita de WebView2 en cuanto lo ve.
pub fn uninstall(profile: &Path, id: &str) -> std::io::Result<PathBuf> {
    if id.is_empty() || id.contains(['/', '\\', '.', ':']) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "id no válido"));
    }
    let dst = move_to_removed(profile, &profile.join("ext").join(id), id)?;
    let mut st = load_state(profile);
    st.disabled.retain(|x| x != id);
    // `loaded` se conserva: así el motor sabe que la cargamos nosotros y la quita (y entonces se borra la entrada).
    let _ = save_state(profile, &st);
    bump();
    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str) -> PathBuf {
        let p = crate::ext::zip::tests::tmp(name);
        std::fs::create_dir_all(p.join("ext")).unwrap();
        p
    }

    fn add(p: &Path, id: &str, name: &str) {
        let d = p.join("ext").join(id);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("manifest.json"), format!(r#"{{"name":"{name}","version":"1.0","manifest_version":3}}"#)).unwrap();
    }

    #[test]
    fn enabled_state_persists() {
        let p = profile("state");
        add(&p, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "B");
        add(&p, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "A");
        std::fs::create_dir_all(p.join("ext").join("sin-manifest")).unwrap();
        let l = list(&p);
        assert_eq!(l.iter().map(|e| e.manifest.name.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert!(l.iter().all(|e| e.enabled));
        let g = generation();
        set_enabled(&p, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", false).unwrap();
        assert!(generation() > g);
        let l = list(&p);
        assert!(l[0].enabled && !l[1].enabled);
        // Campos ajenos en el archivo se conservan.
        let mut st = load_state(&p);
        st.extra.insert("futuro".into(), serde_json::json!(1));
        save_state(&p, &st).unwrap();
        set_enabled(&p, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", true).unwrap();
        let st = load_state(&p);
        assert!(st.disabled.is_empty());
        assert_eq!(st.extra.get("futuro"), Some(&serde_json::json!(1)));
        // Archivo roto → estado por defecto (todas activadas), sin fallar.
        std::fs::write(p.join("extensions.json"), b"{roto").unwrap();
        assert!(list(&p).iter().all(|e| e.enabled));
        let _ = std::fs::remove_dir_all(&p);
    }

    #[test]
    fn uninstall_moves_folder() {
        let p = profile("uninstall");
        add(&p, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "A");
        assert!(uninstall(&p, "../x").is_err());
        let dst = uninstall(&p, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        assert!(dst.join("manifest.json").is_file());
        assert!(list(&p).is_empty());
        add(&p, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "A");
        let dst2 = uninstall(&p, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        assert_ne!(dst, dst2);
        let _ = std::fs::remove_dir_all(&p);
    }
}
