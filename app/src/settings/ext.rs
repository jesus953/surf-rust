//! Extensiones instaladas (Ajustes → Extensiones). La lista y la desinstalación son las de `crate::ext::registry`
//! (fuente única, compartida con el botón de extensiones); al desinstalar, el motor la quita de WebView2 enseguida.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct ExtInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Desactivada desde el botón de extensiones.
    pub enabled: bool,
}

/// Lista ordenada por id (el orden en que WebView2 las carga y el que muestra Surf).
pub fn list(profile: &Path) -> Vec<ExtInfo> {
    crate::ext::registry::list(profile)
        .into_iter()
        .map(|e| ExtInfo { id: e.id, name: e.manifest.name, version: e.manifest.version, enabled: e.enabled })
        .collect()
}

/// Desinstala: mueve la carpeta a `<perfil>/ext-removed/<id>` (recuperable) y avisa al motor.
pub fn uninstall(profile: &Path, id: &str) -> std::io::Result<PathBuf> {
    crate::ext::registry::uninstall(profile, id)
}
