//! Tipografías y medidas de la interfaz. Los valores salen del Surf real (ver spec/ y reference/dumps).
use egui::{FontFamily, FontId};
use std::sync::Arc;

// Medidas en px CSS de Surf (1rem = 14 px). Ver spec/01-chrome-sidebar.md y spec/02-topbar.md.
pub const TOPBAR_H: f32 = 42.5;
pub const SIDEBAR_W: f32 = 250.0;
pub const SIDE_PAD: f32 = 7.0;
pub const WEB_RADIUS: f32 = 10.5;
pub const TAB_H: f32 = 40.5;
pub const TAB_GAP: f32 = 2.0;
pub const PINNED_H: f32 = 42.6;
pub const BTN: f32 = 32.0;

/// Fuente de la botonera: Segoe UI (lo que Chromium resuelve en Windows para la pila de Surf).
///
/// Pesos como los elige DirectWrite (Chromium en Windows) entre las caras estáticas 400/600/700: el más cercano y,
/// a igual distancia, el más grueso. Así 420/450 → Regular y **500 → Semibold** (medido en las capturas: los anchos
/// de «Idioma / Language», «Restablecer escritorio»… a 500 coinciden con Semibold al 0,1 px; con Regular salen 3 % cortos).
pub fn ui(size: f32, weight: u16) -> FontId {
    let name = match weight {
        0..=499 => "ui-400",
        500..=649 => "ui-600",
        _ => "ui-700",
    };
    FontId::new(size, FontFamily::Name(name.into()))
}

/// Pesos de Inter (variable) con familia propia: los que usa el CSS de Surf. Chromium dibuja el peso exacto.
const INTER_WEIGHTS: [u16; 7] = [400, 420, 450, 500, 550, 600, 700];

/// Inter (notas, barra de comandos, tarjetas), al peso de `INTER_WEIGHTS` más cercano.
pub fn inter(size: f32, weight: u16) -> FontId {
    let w = INTER_WEIGHTS.iter().copied().min_by_key(|w| w.abs_diff(weight)).unwrap_or(400);
    let name = match w {
        420 => "inter-420",
        450 => "inter-450",
        500 => "inter-500",
        550 => "inter-550",
        600 => "inter-600",
        700 => "inter-700",
        _ => "inter-400",
    };
    FontId::new(size, FontFamily::Name(name.into()))
}

/// SN Pro (títulos de las tarjetas de recurso). Solo hay peso 550, el que usa Surf.
pub fn snpro(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("snpro-550".into()))
}

pub fn install_fonts(ctx: &egui::Context) {
    use egui::epaint::text::{FontData, FontDefinitions, FontTweak, VariationCoords};
    let inter: &'static [u8] = include_bytes!("../assets/fonts/Inter-Variable.ttf");
    let mut defs = FontDefinitions::empty();
    // Fuentes de Windows: `%WINDIR%\Fonts` (no siempre es C:\Windows).
    let fonts_dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let win = |f: &str| std::fs::read(fonts_dir.join(f)).ok();
    let mut fallbacks: Vec<String> = Vec::new();
    for (name, file) in [("segoe-emoji", "seguiemj.ttf"), ("segoe-symbol", "seguisym.ttf")] {
        if let Some(bytes) = win(file) {
            defs.font_data.insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
            fallbacks.push(name.to_owned());
        }
    }
    let family = |defs: &mut FontDefinitions, name: &str, data: FontData| {
        defs.font_data.insert(name.to_owned(), Arc::new(data));
        let mut fam = vec![name.to_owned()];
        if name != "ui-400" && defs.font_data.contains_key("ui-400") {
            fam.push("ui-400".to_owned());
        }
        fam.extend(fallbacks.iter().cloned());
        defs.families.insert(FontFamily::Name(name.into()), fam);
    };
    for (name, file) in [("ui-400", "segoeui.ttf"), ("ui-600", "seguisb.ttf"), ("ui-700", "segoeuib.ttf")] {
        match win(file) {
            Some(bytes) => family(&mut defs, name, FontData::from_owned(bytes)),
            None => family(&mut defs, name, FontData::from_static(inter)),
        }
    }
    for w in INTER_WEIGHTS {
        let tweak = FontTweak { coords: VariationCoords::new([("wght", w as f32), ("opsz", 14.0)]), ..Default::default() };
        family(&mut defs, &format!("inter-{w}"), FontData::from_static(inter).tweak(tweak));
    }
    // Ventana de Ajustes: Arial (rótulos de los selectores visuales), Segoe UI cursiva y Consolas (código).
    for (name, file) in [("arial", "arial.ttf"), ("ui-italic", "segoeuii.ttf"), ("mono", "consola.ttf")] {
        match win(file) {
            Some(bytes) => family(&mut defs, name, FontData::from_owned(bytes)),
            None => family(&mut defs, name, FontData::from_static(inter)),
        }
    }
    family(&mut defs, "gambarino", FontData::from_static(include_bytes!("../assets/fonts/Gambarino-Regular.ttf")));
    // SN Pro (títulos y origen de las tarjetas de recurso): peso 550.
    let snpro: &'static [u8] = include_bytes!("../assets/fonts/SNPro-Variable.ttf");
    family(&mut defs, "snpro-550", FontData::from_static(snpro).tweak(FontTweak { coords: VariationCoords::new([("wght", 550.0)]), ..Default::default() }));
    let base = defs.families[&FontFamily::Name("ui-400".into())].clone();
    defs.families.insert(FontFamily::Proportional, base.clone());
    defs.families.insert(FontFamily::Monospace, base);
    ctx.set_fonts(defs);
}
