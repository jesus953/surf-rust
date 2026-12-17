//! Zoom de la página.
//!
//! Surf (`WebviewWrapper` de `main.read.js`): Ctrl + `+`/`=`/`]` amplía y Ctrl + `-`/`/` reduce en pasos de **0,05**
//! (`setZoomFactor(actual ± .05)`), Ctrl+0 vuelve a 1; y enseña 3 s un indicador con el porcentaje abajo a la izquierda
//! de la página (`.zoom-preview`). No guarda nada en disco: el zoom vive en el motor, que en Electron/Chromium es por
//! **sitio** durante la sesión (`HostZoomMap`). WebView2 lo tiene por vista, así que aquí se recuerda por sitio en
//! memoria y se aplica al navegar, igual que lo veía el usuario en Surf; al reiniciar, todo vuelve al 100 %.
use std::collections::HashMap;

pub const STEP: f64 = 0.05;
pub const MIN: f64 = 0.25;
pub const MAX: f64 = 5.0;

/// Siguiente factor: `dir` = +1 amplía, −1 reduce, 0 restablece.
pub fn step(current: f64, dir: i32) -> f64 {
    if dir == 0 {
        return 1.0;
    }
    let z = current + dir as f64 * STEP;
    ((z * 100.0).round() / 100.0).clamp(MIN, MAX)
}

/// Porcentaje que enseña el indicador (`Math.max(0, Math.round(100·z))`).
pub fn percent(z: f64) -> u32 {
    (z * 100.0).round().max(0.0) as u32
}

/// Clave de sitio: el host en minúsculas (con puerto si lo hay); `file` para los archivos locales.
pub fn site_key(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    match u.scheme() {
        "http" | "https" => {
            let host = u.host_str()?.to_ascii_lowercase();
            Some(match u.port() {
                Some(p) => format!("{host}:{p}"),
                None => host,
            })
        }
        "file" => Some("file".to_owned()),
        _ => None,
    }
}

/// Zoom recordado por sitio durante la sesión.
#[derive(Default)]
pub struct ZoomMemory {
    by_site: HashMap<String, f64>,
}

impl ZoomMemory {
    pub fn get(&self, url: &str) -> f64 {
        site_key(url).and_then(|k| self.by_site.get(&k).copied()).unwrap_or(1.0)
    }

    pub fn set(&mut self, url: &str, z: f64) {
        let Some(k) = site_key(url) else { return };
        if (z - 1.0).abs() < 0.001 {
            self.by_site.remove(&k);
        } else {
            self.by_site.insert(k, z);
        }
    }

    pub fn len(&self) -> usize {
        self.by_site.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_like_surf() {
        assert_eq!(step(1.0, 1), 1.05);
        assert_eq!(step(1.05, 1), 1.1);
        assert_eq!(step(1.0, -1), 0.95);
        assert_eq!(step(1.37, 0), 1.0);
        // Sin errores de coma flotante acumulados.
        let mut z = 1.0;
        for _ in 0..7 {
            z = step(z, 1);
        }
        assert_eq!(z, 1.35);
        assert_eq!(step(MIN, -1), MIN);
        assert_eq!(step(MAX, 1), MAX);
        assert_eq!(percent(1.05), 105);
        assert_eq!(percent(0.95), 95);
        assert_eq!(percent(1.0), 100);
    }

    #[test]
    fn remembered_per_site_for_the_session() {
        let mut m = ZoomMemory::default();
        assert_eq!(m.get("https://example.com/a"), 1.0);
        m.set("https://example.com/a", 1.25);
        assert_eq!(m.get("https://EXAMPLE.com/otra?x=1"), 1.25);
        assert_eq!(m.get("https://www.example.com/"), 1.0);
        assert_eq!(m.get("http://127.0.0.1:8080/x"), 1.0);
        m.set("http://127.0.0.1:8080/x", 0.9);
        assert_eq!(m.get("http://127.0.0.1:8080/y"), 0.9);
        assert_eq!(m.get("http://127.0.0.1:9090/y"), 1.0);
        // Volver al 100 % lo olvida.
        m.set("https://example.com/", 1.0);
        assert_eq!(m.get("https://example.com/a"), 1.0);
        assert_eq!(m.len(), 1);
        // Sin sitio (about:, data:) no se recuerda.
        m.set("about:blank", 2.0);
        assert_eq!(m.get("about:blank"), 1.0);
        assert_eq!(site_key("file:///C:/x.html").as_deref(), Some("file"));
    }
}
