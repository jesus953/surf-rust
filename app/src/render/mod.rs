//! Fidelidad de dibujo frente a Chromium: grosor del texto (`text`), emojis en color (característica `color_fonts`
//! de epaint en Cargo.toml: no necesita código), sombras reales de
//! los flotantes encima de la página (`shadow`) y formas desenfocadas (`soft`); medida (`stats`).
pub mod text;
pub mod shadow;
pub mod soft;
pub mod stats;

/// Solo pruebas: `SURF_RENDER_OFF=1` desactiva lo de este módulo que se decide en tiempo de ejecución (gamma del texto
/// claro y sombras sobre la página) para medir antes/después con el mismo binario.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("SURF_RENDER_OFF").is_none())
}

/// ¿Mezcla egui en espacio lineal? Pasa cuando la superficie es sRGB (egui-wgpu usa entonces
/// `fs_main_linear_framebuffer`): con el backend OpenGL de wgpu en Windows. Con D3D12 la superficie es `Bgra8Unorm` y
/// la mezcla es en gamma, como Chromium. Cambia el grosor aparente del texto y de todo lo translúcido.
pub fn linear_blending(frame: &eframe::Frame) -> bool {
    static LINEAR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LINEAR.get_or_init(|| {
        let (fmt, backend) = frame.wgpu_render_state().map(|r| (r.target_format, r.adapter.get_info().backend)).unzip();
        let linear = fmt.is_some_and(|f| f.is_srgb());
        stats::note(&format!("superficie {fmt:?} backend {backend:?} mezcla lineal {linear}:"), 0.0);
        linear
    })
}
