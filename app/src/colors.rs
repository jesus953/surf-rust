//! Color de la interfaz sacado del fondo de escritorio (el mismo cálculo que el ColorService de Surf) y temas.
use egui::Color32;

/// Esquema base: lo que Surf escribe en `--base-color-*` y `--contrast-color`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scheme {
    pub h: f32,
    pub s: f32,
    pub l: f32,
    pub contrast: Color32,
}

impl Default for Scheme {
    fn default() -> Self {
        // Valores de Surf sin paleta (useDefaultPalette, modo claro).
        Self { h: 212.0, s: 92.0, l: 50.0, contrast: hsl(212.0, 92.0, 8.0, 1.0) }
    }
}

pub fn hsl(h: f32, s: f32, l: f32, a: f32) -> Color32 {
    let (s, l) = (s / 100.0, l / 100.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let f = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(f(r), f(g), f(b), (a * 255.0).round() as u8)
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (x, y, z) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let (max, min) = (x.max(y).max(z), x.min(y).min(z));
    let l = (max + min) / 2.0;
    let (mut h, mut s) = (0.0, 0.0);
    if max != min {
        let d = max - min;
        s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
        h = if max == x {
            (y - z) / d + if y < z { 6.0 } else { 0.0 }
        } else if max == y {
            (z - x) / d + 2.0
        } else {
            (x - y) / d + 4.0
        } / 6.0;
    }
    let r1 = |v: f32| (v * 10.0).round() / 10.0;
    (r1(h * 360.0), r1(s * 100.0), r1(l * 100.0))
}

/// `calculateColors` de Surf: color dominante (ColorThief, 5 colores, calidad 5) → base + contraste.
pub fn scheme_from_palette(pal: &[[u8; 3]], dark: bool) -> Scheme {
    let Some(&[r, g, b]) = (if dark { pal.last() } else { pal.first() }) else { return Scheme::default() };
    let (h, s, l) = rgb_to_hsl(r, g, b);
    let lin = |v: u8| {
        let p = v as f32 / 255.0;
        if p <= 0.03928 { p / 12.92 } else { ((p + 0.055) / 1.055).powf(2.4) }
    };
    let lum = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
    let u = if dark { 0.65 } else { 0.45 };
    let cl = if lum < u {
        ((if dark { 92.0 } else { 98.0 }) - (u - lum) * 15.0).max(85.0)
    } else {
        ((if dark { 8.0 } else { 12.0 }) + (lum - u) * 12.0).min(20.0)
    };
    Scheme { h, s, l, contrast: hsl(h, 92.0, cl, 1.0) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    #[default]
    Default,
    /// «Cristal 2 (tintado)».
    Glass,
    /// «Cristal 1 (oscuro)».
    Glass1,
    /// «Oscuro OLED»: negro puro en el fondo de la ventana, el panel de notas y el editor.
    Oled,
    /// «Nothing»: negro con acento rojo y títulos en mayúsculas con fuente de puntos.
    Nothing,
    /// «Alto contraste»: texto y enlaces del editor al máximo contraste, enlaces subrayados y anillo de foco ámbar.
    Contrast,
    /// «Personalizado»: tema predeterminado + los colores del CSS del usuario (`Tokens::apply_custom_css`).
    Custom,
}

impl Preset {
    /// Orden del desplegable «Tema» de Ajustes.
    pub const ALL: [Preset; 7] = [Preset::Default, Preset::Oled, Preset::Nothing, Preset::Contrast, Preset::Glass1, Preset::Glass, Preset::Custom];
    pub fn is_glass(self) -> bool {
        matches!(self, Preset::Glass | Preset::Glass1)
    }
}

/// Colores del editor de notas y del panel derecho que cambian los temas (`spec/css/12-theme-presets.css`).
/// `None` = el tema no lo toca: se usa el valor propio de Surf para ese modo (claro u oscuro).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteTokens {
    /// `.editor { --background }`.
    pub background: Option<Color32>,
    /// `--background-menu` y `--background-menu-muted` (menús y bloques del editor).
    pub menu: Option<Color32>,
    pub menu_muted: Option<Color32>,
    /// `--color-text` y `--color-text-muted`.
    pub text: Option<Color32>,
    pub text_muted: Option<Color32>,
    /// `--color-link` y `--color-link-muted`.
    pub link: Option<Color32>,
    pub link_muted: Option<Color32>,
    /// `--color-brand`, `--color-brand-muted` y `--color-brand-dark`.
    pub brand: Option<Color32>,
    pub brand_muted: Option<Color32>,
    pub brand_dark: Option<Color32>,
    /// Color de los títulos (h1–h6) del editor.
    pub heading: Option<Color32>,
    /// Fondo y texto del panel derecho (`#sidebar-right`, `.text-resource-wrapper`).
    pub panel_bg: Option<Color32>,
    pub panel_fg: Option<Color32>,
    /// Sustituto de las superficies blancas/grises del panel (`.bg-white`, `.bg-gray-50`, `.bg-gray-100`).
    pub surface: Option<Color32>,
    /// Color opaco del degradado sobre la caja de chat (`.note-chat-input.bottom::before`).
    pub chat_fade: Option<Color32>,
    /// Chip del título del chat (`.chat-title`, radio 8).
    pub chat_title_bg: Option<Color32>,
    pub chat_title_fg: Option<Color32>,
    /// `::selection`.
    pub selection_bg: Option<Color32>,
    pub selection_fg: Option<Color32>,
    /// Nothing: h1–h3 en mayúsculas, espaciado .05em y fuente de puntos («Ndot 57» → monoespaciada si no está).
    pub headings_dot_uppercase: bool,
    /// Alto contraste: enlaces subrayados.
    pub links_underlined: bool,
    /// Alto contraste: anillo de foco (3 px, separación 2 px).
    pub focus_ring: Option<Color32>,
}

/// Colores ya resueltos para pintar la botonera.
#[derive(Clone, Debug)]
pub struct Tokens {
    pub glass: bool,
    pub dark: bool,
    /// Texto de botones como «Nueva pestaña» (en cristal pasa a `--g-fg`).
    pub fg: Color32,
    /// Pestañas e iconos de la botonera: siempre `--contrast-color`.
    pub tab_fg: Color32,
    /// Velo sobre el fondo desenfocado en barra lateral y superior.
    pub panel: Color32,
    /// Filo interior de los paneles (solo cristal).
    pub panel_edge: Option<Color32>,
    pub line: Color32,
    pub tab_active: Color32,
    pub tab_active_edge: Color32,
    pub tab_hover: Color32,
    pub tab_pinned: Color32,
    pub tab_pinned_edge: Color32,
    pub btn_hover: Color32,
    pub btn_active: Color32,
    pub ask_bg: Color32,
    pub window_bg: Color32,
    pub g_bg: Color32,
    pub g_bg2: Color32,
    pub g_solid: Color32,
    /// Colores de notas y panel derecho del tema (OLED, Nothing, alto contraste, cristal, personalizado).
    pub notes: NoteTokens,
}

fn white(a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, (a * 255.0).round() as u8)
}
fn black(a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(0, 0, 0, (a * 255.0).round() as u8)
}

impl Tokens {
    pub fn new(preset: Preset, dark: bool, sc: Scheme) -> Self {
        // --mixed-bg = color-mix(in hsl, base, hsl(H 100% 100% / .65))  (oscuro: hsl(H 80% 0% / .65))
        let mixed = if dark {
            hsl(sc.h, (sc.s + 80.0 * 0.65) / 1.65, sc.l / 1.65, 0.825)
        } else {
            hsl(sc.h, (sc.s + 100.0 * 0.65) / 1.65, (sc.l + 100.0 * 0.65) / 1.65, 0.825)
        };
        let mut t = Self {
            glass: false,
            dark,
            fg: sc.contrast,
            tab_fg: sc.contrast,
            panel: mixed,
            panel_edge: None,
            line: if dark { white(0.14) } else { black(0.10) },
            tab_active: if dark { white(0.26) } else { white(0.55) },
            tab_active_edge: if dark { white(0.12) } else { white(0.4) },
            tab_hover: if dark { white(0.15) } else { black(0.26) },
            tab_pinned: white(0.15),
            tab_pinned_edge: white(0.26),
            btn_hover: black(0.09),
            btn_active: black(0.13),
            ask_bg: Color32::from_rgba_unmultiplied(7, 89, 133, 102),
            window_bg: if dark { Color32::from_rgb(3, 7, 18) } else { Color32::from_rgb(0xc9, 0xdf, 0xfc) },
            g_bg: mixed,
            g_bg2: mixed,
            g_solid: mixed,
            notes: NoteTokens::default(),
        };
        let rgb = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
        match preset {
            Preset::Default => {}
            Preset::Glass => {
                t.glass = true;
                let (l1, l2, l3) = if dark { (9.0, 14.0, 11.0) } else { (97.0, 99.0, 95.0) };
                t.g_bg = hsl(sc.h, sc.s, l1, 0.58);
                t.g_bg2 = hsl(sc.h, sc.s, l2, if dark { 0.78 } else { 0.72 });
                t.g_solid = hsl(sc.h, sc.s, l3, 0.97);
                t.panel = t.g_bg;
                t.fg = if dark { Color32::from_rgb(0xf4, 0xf4, 0xf7) } else { Color32::from_rgb(0x14, 0x14, 0x1a) };
                t.panel_edge = Some(if dark { white(0.08) } else { white(0.35) });
                t.window_bg = Color32::from_rgb(0x8a, 0x8a, 0x90);
                let fg2 = if dark { rgb(0xc3c3cb) } else { rgb(0x44444e) };
                t.notes = NoteTokens { background: Some(Color32::TRANSPARENT), menu: Some(t.g_bg2), menu_muted: Some(t.g_bg2), text: Some(t.fg), text_muted: Some(fg2), heading: Some(t.fg), panel_bg: Some(t.g_bg), panel_fg: Some(t.fg), surface: Some(Color32::TRANSPARENT), chat_fade: Some(t.g_bg), chat_title_bg: Some(t.g_bg), chat_title_fg: Some(t.fg), ..Default::default() };
            }
            Preset::Glass1 => {
                t.glass = true;
                t.g_bg = Color32::from_rgba_unmultiplied(20, 20, 26, 102);
                t.g_bg2 = Color32::from_rgba_unmultiplied(24, 24, 30, 128);
                t.g_solid = Color32::from_rgba_unmultiplied(22, 22, 28, 247);
                t.panel = t.g_bg;
                t.fg = Color32::from_rgb(0xf4, 0xf4, 0xf6);
                t.panel_edge = Some(white(0.06));
                t.line = white(0.16);
                t.window_bg = Color32::from_rgb(0x10, 0x10, 0x14);
                t.notes = NoteTokens {
                    background: Some(Color32::TRANSPARENT),
                    menu: Some(Color32::from_rgba_unmultiplied(28, 28, 34, 230)),
                    menu_muted: Some(Color32::from_rgba_unmultiplied(40, 40, 48, 230)),
                    text: Some(t.fg),
                    text_muted: Some(rgb(0xc6c6cc)),
                    link: Some(rgb(0x9ec1ff)),
                    link_muted: Some(rgb(0xc4d8ff)),
                    heading: Some(Color32::WHITE),
                    panel_bg: Some(t.g_bg),
                    panel_fg: Some(t.fg),
                    surface: Some(Color32::TRANSPARENT),
                    chat_fade: Some(t.g_bg),
                    chat_title_bg: Some(t.g_bg),
                    chat_title_fg: Some(t.fg),
                    ..Default::default()
                };
            }
            Preset::Oled | Preset::Nothing => {
                // `#app-contents { background-color: #000 }`: solo se ve si no hay imagen de fondo (nunca la tapa).
                t.window_bg = Color32::BLACK;
                let nothing = preset == Preset::Nothing;
                let bg = if nothing { rgb(0x0b0b0b) } else { Color32::BLACK };
                let text = if nothing { rgb(0xf2f2f2) } else { rgb(0xececec) };
                t.notes = NoteTokens {
                    background: Some(bg),
                    menu: Some(if nothing { rgb(0x161616) } else { rgb(0x111111) }),
                    menu_muted: Some(if nothing { rgb(0x1d1d1d) } else { rgb(0x171717) }),
                    text: Some(text),
                    text_muted: Some(if nothing { rgb(0x9c9c9c) } else { rgb(0x9a9a9a) }),
                    heading: Some(text),
                    panel_bg: Some(bg),
                    panel_fg: Some(text),
                    surface: Some(rgb(0x141414)),
                    chat_fade: Some(rgb(0x050505)),
                    chat_title_bg: Some(rgb(0x1b1b1b)),
                    chat_title_fg: Some(rgb(0xf2f2f2)),
                    ..Default::default()
                };
                if nothing {
                    let red = rgb(0xd71921);
                    t.notes.link = Some(red);
                    t.notes.link_muted = Some(rgb(0xa3141b));
                    t.notes.brand = Some(red);
                    t.notes.brand_muted = Some(Color32::from_rgba_unmultiplied(0xd7, 0x19, 0x21, 0xba));
                    t.notes.brand_dark = Some(rgb(0xff3b44));
                    t.notes.selection_bg = Some(red);
                    t.notes.selection_fg = Some(Color32::WHITE);
                    t.notes.headings_dot_uppercase = true;
                }
            }
            Preset::Contrast => {
                t.notes = if dark {
                    NoteTokens { text: Some(Color32::WHITE), text_muted: Some(rgb(0xe0e0e0)), background: Some(Color32::BLACK), link: Some(rgb(0x9ec1ff)), link_muted: Some(rgb(0xc4d8ff)), ..Default::default() }
                } else {
                    NoteTokens { text: Some(Color32::BLACK), text_muted: Some(rgb(0x1f1f1f)), background: Some(Color32::WHITE), link: Some(rgb(0x0033cc)), link_muted: Some(rgb(0x002299)), ..Default::default() }
                };
                t.notes.links_underlined = true;
                t.notes.focus_ring = Some(rgb(0xffbf00));
            }
            Preset::Custom => {}
        }
        t
    }
}

/// Color CSS sencillo: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()/rgba()`, `transparent`, `black`, `white`.
pub fn parse_css_color(v: &str) -> Option<Color32> {
    let v = v.trim().trim_end_matches("!important").trim().to_ascii_lowercase();
    match v.as_str() {
        "transparent" => return Some(Color32::TRANSPARENT),
        "black" => return Some(Color32::BLACK),
        "white" => return Some(Color32::WHITE),
        _ => {}
    }
    if let Some(hex) = v.strip_prefix('#') {
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let d: Vec<u8> = hex.chars().filter_map(|c| c.to_digit(16).map(|x| x as u8)).collect();
        return match d.len() {
            3 | 4 => Some(Color32::from_rgba_unmultiplied(d[0] * 17, d[1] * 17, d[2] * 17, if d.len() == 4 { d[3] * 17 } else { 255 })),
            6 | 8 => Some(Color32::from_rgba_unmultiplied(d[0] * 16 + d[1], d[2] * 16 + d[3], d[4] * 16 + d[5], if d.len() == 8 { d[6] * 16 + d[7] } else { 255 })),
            _ => None,
        };
    }
    let inner = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb("))?.strip_suffix(')')?;
    let parts: Vec<f32> = inner.split([',', '/', ' ']).filter(|p| !p.is_empty()).map(|p| p.trim().trim_end_matches('%').parse::<f32>()).collect::<Result<_, _>>().ok()?;
    if parts.len() < 3 {
        return None;
    }
    let ch = |x: f32| x.round().clamp(0.0, 255.0) as u8;
    let a = parts.get(3).map(|a| if *a > 1.0 { a / 100.0 } else { *a }).unwrap_or(1.0);
    Some(Color32::from_rgba_unmultiplied(ch(parts[0]), ch(parts[1]), ch(parts[2]), ch(a * 255.0)))
}

/// Declaraciones `propiedad: valor` de los bloques del CSS cuyo selector contiene `selector` (sin `@media` ni anidados).
fn css_declarations(css: &str, selector: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = css;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else { break };
        let sel = rest[..open].rsplit('}').next().unwrap_or("");
        if sel.split(',').any(|s| s.trim() == selector || s.trim().ends_with(&format!(" {selector}"))) {
            for decl in rest[open + 1..open + close].split(';') {
                if let Some((k, v)) = decl.split_once(':') {
                    out.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
                }
            }
        }
        rest = &rest[open + close + 1..];
    }
    out
}

impl Tokens {
    /// Tema «Personalizado»: de todo el CSS del usuario, la interfaz nativa aplica solo los colores que sabe traducir:
    /// las variables de `.editor` y el color de fondo de `#app-contents`. El resto de reglas se ignora.
    pub fn apply_custom_css(&mut self, css: &str) {
        // Quita los comentarios para que no confundan a la búsqueda de bloques.
        let mut clean = String::with_capacity(css.len());
        let mut rest = css;
        while let Some(i) = rest.find("/*") {
            clean.push_str(&rest[..i]);
            rest = rest[i + 2..].find("*/").map(|j| &rest[i + 2 + j + 2..]).unwrap_or("");
        }
        clean.push_str(rest);
        for (k, v) in css_declarations(&clean, ".editor") {
            let c = parse_css_color(&v);
            match k.as_str() {
                "--background" => self.notes.background = c.or(self.notes.background),
                "--background-menu" => self.notes.menu = c.or(self.notes.menu),
                "--background-menu-muted" => self.notes.menu_muted = c.or(self.notes.menu_muted),
                "--color-text" => self.notes.text = c.or(self.notes.text),
                "--color-text-muted" => self.notes.text_muted = c.or(self.notes.text_muted),
                "--color-link" => self.notes.link = c.or(self.notes.link),
                "--color-link-muted" => self.notes.link_muted = c.or(self.notes.link_muted),
                "--color-brand" => self.notes.brand = c.or(self.notes.brand),
                "--color-brand-dark" => self.notes.brand_dark = c.or(self.notes.brand_dark),
                _ => {}
            }
        }
        for (k, v) in css_declarations(&clean, "#app-contents") {
            if k == "background" || k == "background-color" {
                // `background: #1b1b1f !important` o `background: #000 url(...)`: vale el primer color que aparezca.
                if let Some(c) = v.split_whitespace().find_map(parse_css_color).or_else(|| parse_css_color(&v)) {
                    self.window_bg = c;
                }
            }
        }
        for (k, v) in css_declarations(&clean, "#sidebar-right").into_iter().chain(css_declarations(&clean, ".sidebar-right")) {
            match k.as_str() {
                "background" | "background-color" => self.notes.panel_bg = parse_css_color(&v).or(self.notes.panel_bg),
                "color" => self.notes.panel_fg = parse_css_color(&v).or(self.notes.panel_fg),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_colors() {
        assert_eq!(parse_css_color("#101014"), Some(Color32::from_rgb(0x10, 0x10, 0x14)));
        assert_eq!(parse_css_color("#fff"), Some(Color32::WHITE));
        assert_eq!(parse_css_color("rgba(0, 0, 0, .5)"), Some(Color32::from_rgba_unmultiplied(0, 0, 0, 128)));
        assert_eq!(parse_css_color("#1b1b1f !important"), Some(Color32::from_rgb(0x1b, 0x1b, 0x1f)));
        assert_eq!(parse_css_color("none"), None);
    }

    #[test]
    fn custom_css_colours_only() {
        let mut t = Tokens::new(Preset::Custom, false, Scheme::default());
        t.apply_custom_css("/* x { */ .editor { --background: #101014; --color-text: #e6e6e6; font-size: 20px }\n#app-contents { --background-image: none !important; background: #1b1b1f !important; }");
        assert_eq!(t.notes.background, Some(Color32::from_rgb(0x10, 0x10, 0x14)));
        assert_eq!(t.notes.text, Some(Color32::from_rgb(0xe6, 0xe6, 0xe6)));
        assert_eq!(t.window_bg, Color32::from_rgb(0x1b, 0x1b, 0x1f));
    }

    #[test]
    fn presets_recolour_notes() {
        let oled = Tokens::new(Preset::Oled, true, Scheme::default());
        assert_eq!(oled.window_bg, Color32::BLACK);
        assert_eq!(oled.notes.panel_bg, Some(Color32::BLACK));
        let nothing = Tokens::new(Preset::Nothing, true, Scheme::default());
        assert_eq!(nothing.notes.link, Some(Color32::from_rgb(0xd7, 0x19, 0x21)));
        assert!(nothing.notes.headings_dot_uppercase);
        let hc = Tokens::new(Preset::Contrast, false, Scheme::default());
        assert!(hc.notes.links_underlined && hc.notes.focus_ring.is_some());
        assert!(!Tokens::new(Preset::Default, false, Scheme::default()).glass);
    }
}
