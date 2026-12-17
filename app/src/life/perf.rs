//! Medidas de la interfaz: imágenes por segundo y quién pide repintar (`SURF_PERF=1`), para cazar repintados
//! continuos cuando no cambia nada. Escribe una línea en `surf.log` cada 10 s.
use std::collections::HashMap;
use std::time::Instant;

pub struct Perf {
    on: bool,
    frames: u32,
    since: Instant,
    causes: HashMap<String, u32>,
    pub report: Option<String>,
}

impl Perf {
    pub fn new() -> Self {
        Self { on: std::env::var_os("SURF_PERF").is_some(), frames: 0, since: Instant::now(), causes: HashMap::new(), report: None }
    }

    pub fn frame(&mut self, ctx: &egui::Context) {
        FRAMES.fetch_add(1, Ordering::Relaxed);
        if !self.on {
            return;
        }
        self.frames += 1;
        for c in ctx.repaint_causes() {
            *self.causes.entry(format!("{}:{}", c.file.rsplit(['/', '\\']).next().unwrap_or(c.file), c.line)).or_default() += 1;
        }
        let el = self.since.elapsed().as_secs_f32();
        if el >= 10.0 {
            let mut top: Vec<(String, u32)> = self.causes.drain().collect();
            top.sort_by(|a, b| b.1.cmp(&a.1));
            top.truncate(6);
            let causes: Vec<String> = top.iter().map(|(k, n)| format!("{k}×{n}")).collect();
            self.report = Some(format!("perf: {:.1} fotogramas/s en {:.0} s; causas: {}", self.frames as f32 / el, el, causes.join(", ")));
            self.frames = 0;
            self.since = Instant::now();
            // Sin esto, una ventana quieta no volvería a informar.
            ctx.request_repaint_after(std::time::Duration::from_secs(10));
        }
    }
}

// ── CPU en reposo ──
//
// Una sola medida por arranque, en un hilo: a los 15 s se mira cuánta CPU gasta el proceso de la interfaz durante 5 s
// y cuántos fotogramas pinta. Con la interfaz quieta debe ser ~0 %. Queda en `surf.log`.

use std::sync::atomic::{AtomicU64, Ordering};

pub static FRAMES: AtomicU64 = AtomicU64::new(0);

// ── El hilo de AMD que gira en vacío ──
//
// El controlador de AMD (hilo de `amdxc64.dll`, Direct3D 12; con Vulkan, `amdvlk64.dll`) observa a cada programa que
// empieza a pintar y, hasta que ha visto unos 128 fotogramas, espera el siguiente preguntando sin parar: un núcleo
// entero. Un juego los pasa en 2 s; una interfaz que se queda quieta, nunca. Se pintan seguidos al arrancar y se acaba
// para siempre (no vuelve tras estar quieta). Medido con `tools/giro` (RX 5700 XT, 32.0.21030.2001): con 120 fotogramas
// gira, con 150 ya no. No depende del monitor, del modo de presentar ni de Anti-Lag.
const SETTLE_FRAMES: u64 = 180;
const AMD: u32 = 0x1002;

/// Pide otro fotograma mientras el controlador de AMD siga observando. Se llama una vez por fotograma de la ventana.
pub fn settle_driver(ctx: &egui::Context, frame: &eframe::Frame) {
    static VENDOR: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    static SEEN: AtomicU64 = AtomicU64::new(0);
    if *VENDOR.get_or_init(|| frame.wgpu_render_state().map_or(0, |r| r.adapter.get_info().vendor)) == AMD && SEEN.fetch_add(1, Ordering::Relaxed) < SETTLE_FRAMES {
        ctx.request_repaint();
    }
}

fn cpu_ms() -> Option<f64> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).ok()? };
    let v = |f: FILETIME| (((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64) as f64 / 10_000.0;
    Some(v(k) + v(u))
}

pub fn spawn_idle_probe(ctx: egui::Context) {
    if std::env::var_os("SURF_NO_PROBE").is_some() {
        return;
    }
    let _ = std::thread::Builder::new().name("surf-sonda-cpu".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(15));
        let (Some(a), f0) = (cpu_ms(), FRAMES.load(Ordering::Relaxed)) else { return };
        std::thread::sleep(std::time::Duration::from_secs(5));
        let (Some(b), f1) = (cpu_ms(), FRAMES.load(Ordering::Relaxed)) else { return };
        let pct = (b - a) / 5000.0 * 100.0;
        let frames = f1 - f0;
        let hint = if pct > 30.0 && frames < 10 { " — gasto sin pintar: el motor gráfico" } else { "" };
        super::startup::mark(format!("perf: CPU de la interfaz en reposo {pct:.1} % de un núcleo, {frames} fotogramas en 5 s{hint}"));
        // Un fotograma para que la marca llegue a `surf.log`.
        ctx.request_repaint();
    });
}
