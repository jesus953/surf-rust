//! Pegamento para que la app sea un producto usable desde el primer arranque (pieza «glue»):
//! - `firstrun` + `shell`: pantalla de primer arranque que ofrece importar el perfil de Surf, lo importa con
//!   progreso antes de crear la app, enseña el informe y entra en la app con las pestañas importadas.
//! - `relaunch`: reimportar (Ajustes, menú ☰) y «Recargar aplicación» reinician el proceso.
//! - `settings_map`: ajustes de Surf → modelo de ajustes, campo a campo, sin pisar lo cambiado en la copia.
//! - `keys`: una sola historia de claves (`settings.json`, DPAPI) y migración del antiguo `ai-keys.bin`.
//! - `appmenu` + `hook`: el menú ☰ nativo de Surf.
//! - `quiet`: sin pestañas de bienvenida de las extensiones tras importar.
//! - `packaging`: icono, versión y comprobaciones para empaquetar.
pub mod appmenu;
pub mod firstrun;
mod hook;
pub mod keys;
pub mod packaging;
pub mod quiet;
pub mod relaunch;
pub mod settings_map;
pub mod shell;
#[cfg(test)]
mod tests;

pub use hook::Glue;
