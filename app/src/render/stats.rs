//! Medida del coste por fotograma (solo pruebas): con `SURF_FRAMESTATS=<archivo>` se anota cada 30 fotogramas la
//! media, el percentil 95 y el máximo de `frame.info().cpu_usage` (todo el fotograma menos la espera de vsync).
use std::io::Write;
use std::sync::Mutex;

static SAMPLES: Mutex<Vec<f32>> = Mutex::new(Vec::new());

pub fn frame(info: &eframe::IntegrationInfo) {
    let Some(path) = std::env::var_os("SURF_FRAMESTATS") else { return };
    let Some(s) = info.cpu_usage else { return };
    let Ok(mut v) = SAMPLES.lock() else { return };
    v.push(s * 1000.0);
    if v.len() >= 30 {
        let mut sorted = v.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let mean = sorted.iter().sum::<f32>() / sorted.len() as f32;
        let p95 = sorted[(sorted.len() * 95 / 100).min(sorted.len() - 1)];
        let max = sorted[sorted.len() - 1];
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "fotogramas {}  media {mean:.2} ms  p95 {p95:.2} ms  máx {max:.2} ms", sorted.len());
        }
        v.clear();
    }
}

/// Anota el coste de rehacer el mapa de bits de las sombras (`shadow::present`), en ms.
pub fn note(what: &str, ms: f64) {
    let Some(path) = std::env::var_os("SURF_FRAMESTATS") else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{what} {ms:.2} ms");
    }
}
