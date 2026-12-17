//! Grosor del texto como Chromium/Skia en Windows.
//!
//! Skia no mezcla la cobertura de los glifos tal cual: antes la pasa por una tabla que depende de la luminancia del
//! color del texto. Medido contra las capturas del Surf real (`lab/` de la entrega render2, alfa extraído con el fondo
//! ajustado): el texto oscuro sobre claro coincide con la cobertura cruda de epaint (`Off`: tinta ×0,99–1,02) y el
//! texto claro sobre oscuro con `cobertura^0,45` (tinta ×0,94–0,97; con `Off` sale ×0,73, demasiado fino).
//!
//! epaint aplica una sola función al atlas de glifos para todo el contexto, así que se elige por el color dominante
//! del texto de la interfaz (el de la botonera). El texto de color contrario en el mismo tema (p. ej. la fila
//! resaltada en blanco de un menú claro) queda ~25 % más fino que en Surf: arreglarlo del todo pide una tabla por
//! color en epaint (ver ENTREGA de render2).
use egui::epaint::FontColorTransferFunction;
use egui::Color32;

/// Exponente de cobertura de Skia para texto claro (ajustado en 4 recortes: pestañas, menú oscuro, cristal oscuro).
pub const LIGHT_TEXT_GAMMA: f32 = 0.45;

/// Con mezcla lineal (superficie sRGB: backend OpenGL de wgpu) el texto oscuro sale ~27 % más fino y el claro ~8 %
/// (simulado sobre los mismos recortes, `lab/linfit.py`): se compensa con estos exponentes.
pub const LINEAR_DARK_TEXT_GAMMA: f32 = 0.55;
pub const LINEAR_LIGHT_TEXT_GAMMA: f32 = 0.8;

/// ¿Es «claro» este color de texto? Luminancia relativa (sRGB lineal) por encima de 0,4.
pub fn is_light(c: Color32) -> bool {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b()) > 0.4
}

/// Función de transferencia del atlas para un color de texto dominante.
pub fn transfer_for(fg: Color32, linear_blending: bool) -> FontColorTransferFunction {
    match (is_light(fg), linear_blending) {
        (true, false) => FontColorTransferFunction::Gamma(LIGHT_TEXT_GAMMA),
        (false, false) => FontColorTransferFunction::Off,
        (true, true) => FontColorTransferFunction::Gamma(LINEAR_LIGHT_TEXT_GAMMA),
        (false, true) => FontColorTransferFunction::Gamma(LINEAR_DARK_TEXT_GAMMA),
    }
}

/// Ajusta la función del atlas al color dominante del texto (`tk.tab_fg`). Barato: solo compara; cuando cambia
/// (cambio de tema), epaint rehace el atlas una vez.
pub fn sync(ctx: &egui::Context, fg: Color32, linear_blending: bool) {
    let want = if super::enabled() { transfer_for(fg, linear_blending) } else { FontColorTransferFunction::Off };
    if ctx.global_style().visuals.text_options.color_transfer_function != want {
        ctx.all_styles_mut(|s| s.visuals.text_options.color_transfer_function = want);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_text_keeps_raw_coverage() {
        // Contraste del tema claro de Surf (rgb(3, 24, 74)) y texto del menú (rgb(33, 14, 31)).
        assert_eq!(transfer_for(Color32::from_rgb(3, 24, 74), false), FontColorTransferFunction::Off);
        assert_eq!(transfer_for(Color32::from_rgb(33, 14, 31), false), FontColorTransferFunction::Off);
    }

    #[test]
    fn light_text_gets_skia_gamma() {
        // Contraste del tema oscuro (rgb(230, 252, 182)) y blanco.
        assert_eq!(transfer_for(Color32::from_rgb(230, 252, 182), false), FontColorTransferFunction::Gamma(LIGHT_TEXT_GAMMA));
        assert_eq!(transfer_for(Color32::WHITE, false), FontColorTransferFunction::Gamma(LIGHT_TEXT_GAMMA));
    }

    #[test]
    fn linear_blending_needs_heavier_coverage() {
        assert_eq!(transfer_for(Color32::from_rgb(3, 24, 74), true), FontColorTransferFunction::Gamma(LINEAR_DARK_TEXT_GAMMA));
        assert_eq!(transfer_for(Color32::WHITE, true), FontColorTransferFunction::Gamma(LINEAR_LIGHT_TEXT_GAMMA));
    }
}
