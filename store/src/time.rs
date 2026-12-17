//! Marcas de tiempo tal y como las escribe Surf.
//!
//! En la SQLite conviven dos formatos de texto, siempre en UTC:
//!
//! * `2026-12-14 20:21:56.869916500+00:00` — el que escribe el backend en Rust (`chrono::DateTime<Utc>`
//!   pasado por rusqlite, formato `%F %T%.f%:z`; la fracción tiene 0, 3, 6 o 9 cifras). Lo llevan todas las
//!   columnas `created_at` y casi todas las `updated_at`.
//! * `2026-12-14 20:21:58` — el de `datetime('now')` de SQLite. Solo aparece en `resources.updated_at`
//!   (lo pone `touch_resource` cada vez que cambia una etiqueta, los metadatos o el contenido).
//!
//! Los dos ordenan bien como texto, que es como ordena Surf (`ORDER BY updated_at DESC`).
//! El JSON de IndexedDB (escritorio, pestañas) usa ISO 8601 de JavaScript: `2026-12-14T20:21:56.869Z`.

use chrono::{DateTime, NaiveDateTime, SecondsFormat, Utc};

/// Formato de `chrono` con el que el backend de Surf guarda las fechas.
pub const SURF_FORMAT: &str = "%Y-%m-%d %H:%M:%S%.f%:z";

/// Da formato a una fecha como lo hace el backend de Surf (`2026-12-14 20:21:56.869916500+00:00`).
pub fn format(dt: DateTime<Utc>) -> String {
    dt.format(SURF_FORMAT).to_string()
}

/// Ahora, en el formato del backend de Surf.
pub fn now() -> String {
    format(Utc::now())
}

/// Ahora, como `new Date().toISOString()` de JavaScript (`2026-12-14T20:21:56.869Z`), para el JSON de IndexedDB.
pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Interpreta cualquiera de los formatos que usa Surf (los dos de la SQLite y el ISO de IndexedDB).
pub fn parse(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if let Ok(dt) = DateTime::parse_from_str(s, SURF_FORMAT) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f") {
        return Some(naive.and_utc());
    }
    None
}

/// Milisegundos desde 1970 de una marca de tiempo de Surf (0 si no se entiende). Útil para ordenar como
/// lo hace el renderer (`new Date(x).getTime()`).
pub fn millis(s: &str) -> i64 {
    parse(s).map(|d| d.timestamp_millis()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatos() {
        let a = parse("2026-12-14 20:21:56.869916500+00:00").unwrap();
        assert_eq!(format(a), "2026-12-14 20:21:56.869916500+00:00");
        let b = parse("2026-07-29 11:25:22.575852+00:00").unwrap();
        assert_eq!(format(b), "2026-07-29 11:25:22.575852+00:00");
        let c = parse("2026-12-14 20:21:58").unwrap();
        assert_eq!(format(c), "2026-12-14 20:21:58+00:00");
        assert!(parse("2026-12-14T20:21:56.869Z").is_some());
        assert!(parse("ayer").is_none());
        assert!(a < c);
        let n = now();
        assert!(n.ends_with("+00:00") && parse(&n).is_some());
        assert!(now_iso().ends_with('Z'));
    }
}
