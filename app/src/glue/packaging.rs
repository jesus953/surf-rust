//! Lo que necesita un futuro instalador: icono, versión y que nada dependa de rutas de desarrollo.
//!
//! - Todos los recursos (iconos SVG, fuentes propias, editor de notas, textos, imágenes de Ajustes, scripts de
//!   extensiones) van **dentro del ejecutable** (`include_bytes!`/`include_str!`): `surf-rs.exe` funciona copiado a
//!   cualquier carpeta. Lo único que se lee fuera son las fuentes de Windows (`%WINDIR%\Fonts`: Segoe UI, Arial,
//!   Consolas) y el runtime de WebView2 del sistema.
//! - Perfil por defecto: `%APPDATA%\SurfRust` (`SURF_PROFILE` lo cambia).
//! - Icono: [`APP_ICON`] elige entre los dos candidatos de `icon/` (copiados a `assets/icon/`). La ventana y la barra
//!   de tareas lo toman de aquí; el icono del propio `.exe` en el Explorador necesita un recurso de Windows (ver
//!   `ENTREGA.md`: `build.rs` con el mismo archivo).
use std::sync::Arc;

/// Candidatos de icono (el que se usa es `APP_ICON`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // el que no está elegido
pub enum Icon {
    Cactus,
    Girasol,
}

/// **El icono de la app.** Cambiar solo esta constante (y, cuando exista, el `build.rs` del recurso del `.exe`).
pub const APP_ICON: Icon = Icon::Girasol;

/// Versión de Surf que copia la app (la que enseña Ajustes → General).
pub const SURF_VERSION: &str = "0.5.18";

pub fn icon_bytes(i: Icon) -> &'static [u8] {
    match i {
        Icon::Cactus => include_bytes!("../../assets/icon/cactus.ico"),
        Icon::Girasol => include_bytes!("../../assets/icon/girasol.ico"),
    }
}

/// Icono de la ventana (la entrada más grande del `.ico`).
pub fn window_icon() -> Option<Arc<egui::IconData>> {
    let img = image::load_from_memory_with_format(icon_bytes(APP_ICON), image::ImageFormat::Ico).ok()?.to_rgba8();
    Some(Arc::new(egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }))
}

/// «0.5.18 (surf-rs 0.1.0)»: la versión de Surf que se copia y la del ejecutable.
pub fn version_string() -> String {
    format!("Rust {} (alpha {SURF_VERSION})", env!("CARGO_PKG_VERSION"))
}
