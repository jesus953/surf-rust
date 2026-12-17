//! Tarjetas de «Mis cosas» (`article.resource-preview.view-card` / `view-responsive`): mismo componente que el
//! escritorio, a la escala de Mis cosas (texto 11.9 px, título SN Pro 17.85) y con alto según el contenido para la
//! mampostería. Los datos (`CardData`), las miniaturas (`Media`) y el pintor (`Pen`) son los del escritorio.
use std::sync::Arc;

use egui::{pos2, vec2, Color32, Rect};

use crate::desktop::card::{hsl, lerp_color, src_key, Pen};
use crate::desktop::media::Media;
use crate::desktop::source::{CardData, CardKind};
use crate::icons::Icons;
use crate::theme;

// Medidas del volcado 07a (tarjeta de archivo 290.8×251.7).
pub const RADIUS: f32 = 15.4;
const FONT: f32 = 11.9;
const LH: f32 = 17.85;
const PAD_X: f32 = 16.66;
const GAP: f32 = 9.52;
const TITLE: f32 = 17.85;
const TITLE_LH: f32 = 22.31;
const META_MB: f32 = 14.28;
const FILE_MEDIA_H: f32 = 166.6;

#[derive(Clone, Copy)]
pub struct Look {
    pub dark: bool,
}

impl Look {
    pub fn bg(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(31, 41, 55)
        } else {
            Color32::WHITE
        }
    }
    pub fn fg(&self) -> Color32 {
        if self.dark {
            Color32::WHITE
        } else {
            Color32::from_rgb(40, 27, 83)
        }
    }
}

fn galley(p: &egui::Painter, text: &str, font: egui::FontId, color: Color32, spacing: f32, lh: f32, max_w: f32, rows: usize) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: font, extra_letter_spacing: spacing, line_height: Some(lh), color, ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: max_w.max(1.0), max_rows: rows, break_anywhere: false, overflow_character: Some('…') };
    p.ctx().fonts_mut(|f| f.layout_job(job))
}

/// Alto de la zona de imagen de una tarjeta de enlace o de imagen, según la proporción conocida (`aspect` = alto/ancho).
fn media_h(d: &CardData, w: f32, aspect: Option<f32>) -> f32 {
    match d.kind {
        CardKind::Image => w * aspect.unwrap_or(0.75).clamp(0.3, 2.5),
        CardKind::File => FILE_MEDIA_H,
        CardKind::Link if d.image.is_some() => w * aspect.unwrap_or(0.56).clamp(0.3, 1.2),
        _ => 0.0,
    }
}

fn title_text(d: &CardData) -> &str {
    &d.title
}

/// Alto de la tarjeta con ancho `w` (mampostería). `aspect` = proporción de la imagen si se conoce.
pub fn measure(p: &egui::Painter, d: &CardData, w: f32, aspect: Option<f32>) -> f32 {
    let inner_w = w - 2.0;
    let text_w = inner_w - 2.0 * PAD_X;
    match d.kind {
        CardKind::Image => 2.0 + media_h(d, inner_w, aspect),
        CardKind::Note => w.min(262.2).max(200.0),
        CardKind::Context => 140.0,
        CardKind::Missing | CardKind::Unknown => 80.0,
        CardKind::Link | CardKind::File => {
            let m = media_h(d, inner_w, aspect);
            let mut h = 2.0;
            h += if m > 0.0 { m + 2.38 + GAP } else { META_MB };
            if !title_text(d).is_empty() {
                let g = galley(p, title_text(d), theme::snpro(TITLE), Color32::BLACK, 0.04, TITLE_LH, text_w, 4);
                h += g.size().y + 1.0 + 6.25;
            }
            if d.kind == CardKind::Link && !d.text.is_empty() {
                let g = galley(p, &d.text, theme::inter(FONT, 420), Color32::BLACK, 0.3, LH, text_w, 6);
                h += g.size().y + 1.19;
            }
            h + GAP + LH + META_MB
        }
    }
}

/// Pinta la tarjeta en `r` (alto ya medido). Devuelve `true` si alguna imagen sigue cargando.
#[allow(clippy::too_many_arguments)]
pub fn paint(pen: &Pen, icons: &mut Icons, media: &mut Media, d: &CardData, r: Rect, look: Look, hover: f32, selected: bool, aspect: Option<f32>) -> bool {
    let p = pen.p;
    let mut loading = false;
    let shadow = egui::epaint::Shadow { offset: [0, 2], blur: 5, spread: 0, color: Color32::from_rgba_unmultiplied(50, 50, 93, 10) };
    p.add(shadow.as_shape(r, RADIUS));
    pen.fill_rr(r, RADIUS, look.bg());
    let inner = r.shrink(1.0);
    let in_rad = RADIUS - 1.0;
    let fg = look.fg();
    let text_w = inner.width() - 2.0 * PAD_X;
    match d.kind {
        CardKind::Image => {
            if let Some(src) = &d.image {
                match media.cover(p.ctx(), &src_key(src), src, inner.size()) {
                    Some((tex, uv)) => pen.image_rr(tex, inner, uv, [in_rad; 4], Color32::WHITE),
                    None => {
                        pen.fill_rr(inner, in_rad, if look.dark { Color32::from_gray(55) } else { Color32::from_gray(236) });
                        loading = !media.failed(&src_key(src));
                    }
                }
            }
        }
        CardKind::Link | CardKind::File => {
            let m = media_h(d, inner.width(), aspect);
            let mut y = inner.top();
            if m > 0.0 {
                let mr = Rect::from_min_size(inner.min, vec2(inner.width(), m));
                if d.kind == CardKind::File {
                    // `.file-card`: color del id al 35 % sobre el fondo e icono del tipo (`filetype-a…d`).
                    let mixed = lerp_color(look.bg(), hsl(d.hue, 1.0, 0.875), 0.35);
                    pen.image_rr_fill(mr, [in_rad, in_rad, 0.0, 0.0], mixed);
                    let s = 35.7;
                    pen.icon(icons, file_glyph(&d.resource_type), Rect::from_center_size(mr.center(), vec2(s, s)), hsl(d.hue, 1.0, 0.2));
                } else if let Some(src) = &d.image {
                    match media.cover(p.ctx(), &src_key(src), src, mr.size()) {
                        Some((tex, uv)) => pen.image_rr(tex, mr, uv, [in_rad, in_rad, 0.0, 0.0], Color32::WHITE),
                        None => {
                            pen.image_rr_fill(mr, [in_rad, in_rad, 0.0, 0.0], if look.dark { Color32::from_gray(55) } else { Color32::from_gray(240) });
                            loading |= !media.failed(&src_key(src));
                        }
                    }
                }
                y += m + 2.38 + GAP;
            } else {
                y += META_MB;
            }
            let x = inner.left() + PAD_X;
            if !d.title.is_empty() {
                let g = galley(p, &d.title, theme::snpro(TITLE), fg, 0.04, TITLE_LH, text_w, 4);
                let h = g.size().y;
                pen.text(pos2(x, y), g, fg);
                y += h + 1.0 + 6.25;
            }
            if d.kind == CardKind::Link && !d.text.is_empty() {
                let g = galley(p, &d.text, theme::inter(FONT, 420), fg, 0.3, LH, text_w, 6);
                pen.text(pos2(x, y), g, fg.gamma_multiply(0.8));
            }
            paint_meta(pen, icons, media, d, inner, fg, text_w, &mut loading);
        }
        CardKind::Note => {
            let pad_y = META_MB;
            let mut y = inner.top() + pad_y;
            let x = inner.left() + PAD_X;
            if !d.title.is_empty() {
                let g = galley(p, &d.title, theme::snpro(TITLE), fg, 0.04, TITLE_LH, text_w, 2);
                let h = g.size().y;
                pen.text(pos2(x, y), g, fg);
                y += h + 6.0;
            }
            let meta_top = inner.bottom() - META_MB - LH;
            let rows = ((meta_top - GAP - y) / LH).floor().max(0.0) as usize;
            if rows > 0 && !d.text.is_empty() {
                let g = galley(p, &d.text, theme::inter(FONT, 420), fg, 0.3, LH, text_w, rows);
                pen.text(pos2(x, y), g, fg.gamma_multiply(0.85));
            }
            paint_meta(pen, icons, media, d, inner, fg, text_w, &mut loading);
        }
        CardKind::Context => {
            let x = inner.left() + PAD_X;
            let icon = Rect::from_min_size(pos2(x, inner.top() + 16.0), vec2(28.0, 28.0));
            if !d.emoji.is_empty() {
                let g = galley(p, &d.emoji, theme::ui(22.0, 400), fg, 0.0, 28.0, 40.0, 1);
                pen.text(icon.min, g, fg);
            } else {
                pen.fill_rr(icon, 8.0, hsl(d.hue, 0.8, 0.7));
            }
            let g = galley(p, &d.title, theme::snpro(TITLE), fg, 0.04, TITLE_LH, text_w, 2);
            pen.text(pos2(x, icon.bottom() + 10.0), g, fg);
            let n = if d.count == 1 { crate::i18n::tr("1 elemento").to_owned() } else { format!("{} {}", d.count, crate::i18n::tr("elementos")) };
            let g = galley(p, &n, theme::snpro(FONT), fg, 0.42, LH, text_w, 1);
            pen.text(pos2(x, inner.bottom() - META_MB - LH), g, fg.gamma_multiply(0.7));
        }
        CardKind::Missing | CardKind::Unknown => {}
    }
    // Borde 1 px `rgba(50,50,50,.075)` + anillo `0 0 0 1px rgba(50,50,93,.06)`; hover: `outline 2px rgba(50,50,50,.176)`;
    // seleccionada: `outline 3px rgba(0,123,255,.4)`.
    pen.stroke_rr(r.shrink(0.5), RADIUS - 0.5, 1.0, Color32::from_rgba_unmultiplied(50, 50, 50, 19));
    pen.stroke_rr(r.expand(0.5), RADIUS + 0.5, 1.0, Color32::from_rgba_unmultiplied(50, 50, 93, 15));
    if selected {
        pen.stroke_rr(r.expand(1.5), RADIUS + 1.5, 3.0, Color32::from_rgba_unmultiplied(0, 123, 255, 102));
    } else if hover > 0.0 {
        let col = if look.dark { Color32::from_rgba_unmultiplied(250, 250, 250, (0.2 * 255.0 * hover) as u8) } else { Color32::from_rgba_unmultiplied(50, 50, 50, (0.176 * 255.0 * hover) as u8) };
        pen.stroke_rr(r.expand(1.0), RADIUS + 1.0, 2.0, col);
    }
    loading
}

/// Pie `.metadata`: origen (SN Pro 550 al 70 %) a la izquierda y favicon 14.9 (radio 3.57) a la derecha.
#[allow(clippy::too_many_arguments)]
fn paint_meta(pen: &Pen, icons: &mut Icons, media: &mut Media, d: &CardData, inner: Rect, fg: Color32, text_w: f32, loading: &mut bool) {
    let meta_top = inner.bottom() - META_MB - LH;
    let fav = 14.875;
    let fr = Rect::from_min_size(pos2(inner.right() - PAD_X - fav, meta_top + (LH - fav) / 2.0), vec2(fav, fav));
    if !d.source_text.is_empty() {
        let g = galley(pen.p, &d.source_text, theme::snpro(FONT), fg, 0.42, LH, text_w - fav - 6.0, 1);
        pen.text(pos2(inner.left() + PAD_X, meta_top), g, fg.gamma_multiply(0.7));
    }
    match (d.kind, &d.favicon) {
        (CardKind::Note, _) => pen.icon(icons, "stuff-notes", fr, fg.gamma_multiply(0.7)),
        (_, Some(src)) => match media.cover(pen.p.ctx(), &src_key(src), src, fr.size()) {
            Some((tex, uv)) => pen.image_rr(tex, fr, uv, [3.57; 4], Color32::WHITE),
            None => {
                *loading |= !media.failed(&src_key(src));
                pen.icon(icons, "favicon-globe", fr, fg.gamma_multiply(0.6));
            }
        },
        _ => pen.icon(icons, "favicon-globe", fr, fg.gamma_multiply(0.6)),
    }
}

/// Tarjeta de la vista «History» (21g): la `.resource-preview` de enlace sin imagen, con el título (hasta 4 líneas) y
/// un pie con favicon, dirección y el botón ⟲ de 13 px a la derecha. Medido en 21g: 99 px con título de 2 líneas.
pub struct HistoryCard<'a> {
    pub title: &'a str,
    /// Dirección sin esquema ni `www.` (`history_foot`).
    pub foot: &'a str,
    pub favicon: Option<&'a crate::desktop::media::MediaSrc>,
}

pub fn measure_history(p: &egui::Painter, c: &HistoryCard, w: f32) -> f32 {
    let text_w = w - 2.0 - 2.0 * PAD_X;
    let g = galley(p, c.title, theme::snpro(TITLE), Color32::BLACK, 0.04, TITLE_LH, text_w, 4);
    META_MB + g.size().y + GAP + LH + META_MB
}

/// Pinta la tarjeta de historial. Devuelve `true` si el favicon sigue cargando.
#[allow(clippy::too_many_arguments)]
pub fn paint_history(pen: &Pen, icons: &mut Icons, media: &mut Media, c: &HistoryCard, r: Rect, look: Look, hover: f32, restore_hover: bool) -> bool {
    let p = pen.p;
    let mut loading = false;
    let shadow = egui::epaint::Shadow { offset: [0, 2], blur: 5, spread: 0, color: Color32::from_rgba_unmultiplied(50, 50, 93, 10) };
    p.add(shadow.as_shape(r, RADIUS));
    pen.fill_rr(r, RADIUS, look.bg());
    let inner = r.shrink(1.0);
    let fg = look.fg();
    let text_w = inner.width() - 2.0 * PAD_X;
    let x = inner.left() + PAD_X;
    let g = galley(p, c.title, theme::snpro(TITLE), fg, 0.04, TITLE_LH, text_w, 4);
    pen.text(pos2(x, r.top() + META_MB), g, fg);
    // Pie: favicon · dirección · ⟲.
    let meta_top = r.bottom() - META_MB - LH;
    let fav = 14.875;
    let fr = Rect::from_min_size(pos2(x, meta_top + (LH - fav) / 2.0), vec2(fav, fav));
    match c.favicon {
        Some(src) => match media.cover(p.ctx(), &src_key(src), src, fr.size()) {
            Some((tex, uv)) => pen.image_rr(tex, fr, uv, [3.57; 4], Color32::WHITE),
            None => {
                loading |= !media.failed(&src_key(src));
                pen.icon(icons, "favicon-globe", fr, fg.gamma_multiply(0.6));
            }
        },
        None => pen.icon(icons, "favicon-globe", fr, fg.gamma_multiply(0.6)),
    }
    let restore = history_restore_rect(r);
    let g = galley(p, c.foot, theme::snpro(FONT), fg, 0.42, LH, (restore.left() - 8.0 - (fr.right() + 6.0)).max(10.0), 1);
    pen.text(pos2(fr.right() + 6.0, meta_top), g, fg.gamma_multiply(0.7));
    if restore_hover {
        pen.fill_rr(restore.expand(3.5), 5.0, fg.gamma_multiply(0.08));
    }
    pen.icon(icons, "stuff-history", restore, fg.gamma_multiply(if restore_hover { 0.9 } else { 0.6 }));
    pen.stroke_rr(r.shrink(0.5), RADIUS - 0.5, 1.0, Color32::from_rgba_unmultiplied(50, 50, 50, 19));
    pen.stroke_rr(r.expand(0.5), RADIUS + 0.5, 1.0, Color32::from_rgba_unmultiplied(50, 50, 93, 15));
    if hover > 0.0 {
        let col = if look.dark { Color32::from_rgba_unmultiplied(250, 250, 250, (0.2 * 255.0 * hover) as u8) } else { Color32::from_rgba_unmultiplied(50, 50, 50, (0.176 * 255.0 * hover) as u8) };
        pen.stroke_rr(r.expand(1.0), RADIUS + 1.0, 2.0, col);
    }
    loading
}

/// Botón ⟲ del pie de la tarjeta de historial (13 px, a 16 px del borde derecho; medido en 21g).
pub fn history_restore_rect(r: Rect) -> Rect {
    let meta_top = r.bottom() - META_MB - LH;
    Rect::from_center_size(pos2(r.right() - 16.0 - 6.5, meta_top + LH / 2.0), vec2(13.0, 13.0))
}

/// Texto del pie de la tarjeta de historial: la dirección sin esquema, sin `www.` y sin la `/` final.
pub fn history_foot(url: &str) -> String {
    let s = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let s = s.strip_prefix("www.").unwrap_or(s);
    s.strip_suffix('/').unwrap_or(s).to_owned()
}

/// Icono de tipo de archivo de la tarjeta de Mis cosas (`filetype-*` del volcado 07a: a = vídeo, b = documento,
/// c = archivo comprimido, d = código u otro binario); para audio, imagen, hojas, etc., los de Tabler del escritorio.
pub fn file_glyph(mime: &str) -> &'static str {
    let m = mime.to_ascii_lowercase();
    if m.starts_with("video/") {
        "filetype-a"
    } else if m.contains("zip") || m.contains("compressed") || m.contains("tar") || m.contains("rar") || m.contains("7z") || m.contains("bittorrent") {
        "filetype-c"
    } else if m.contains("pdf") || m.starts_with("text/plain") || m.contains("wordprocessing") || m.contains("msword") {
        "filetype-b"
    } else if m.contains("octet-stream") || m.contains("json") || m.contains("xml") || m.contains("javascript") || m.contains("html") || m.contains("executable") || m.contains("msdownload") {
        "filetype-d"
    } else {
        crate::desktop::source::file_icon(mime)
    }
}

/// Distancia desde arriba de la tarjeta hasta su título (para editarlo en su sitio).
pub fn title_offset(d: &CardData, w: f32, aspect: Option<f32>) -> f32 {
    let m = media_h(d, w - 2.0, aspect);
    match d.kind {
        CardKind::Note => 1.0 + META_MB,
        CardKind::Image => (1.0 + m - 40.0).max(1.0),
        _ => 1.0 + if m > 0.0 { m + 2.38 + GAP } else { META_MB },
    }
}

/// Tarjeta de contexto de la vista «Contexts» (`div.context-card`, 262×262, spec 26): fondo `rgba(245,250,255,.5)`,
/// carpeta azul con pestaña y, en el centro, el icono del contexto sobre un disco translúcido; pie con icono + nombre.
pub fn paint_folder(p: &egui::Painter, tex: &egui::TextureHandle, r: Rect, d: &CardData, hover: f32, dark: bool, fg: Color32) {
    let bg = if dark { Color32::from_rgba_unmultiplied(31, 41, 55, 128) } else { Color32::from_rgba_unmultiplied(245, 250, 255, 128) };
    p.rect_filled(r, 12.0, bg);
    let s = r.width() / 262.2;
    let at = |x: f32, y: f32| r.min + egui::vec2(x * s, y * s);
    // Leve elevación al pasar el ratón (transición .2 s).
    let lift = egui::vec2(0.0, -3.0 * hover);
    let tab = Rect::from_min_max(at(40.0, 29.0), at(100.0, 44.0)).translate(lift);
    p.rect_filled(tab, 4.0, Color32::from_rgb(74, 150, 238));
    let back = Rect::from_min_max(at(20.0, 38.0), at(242.0, 60.0)).translate(lift);
    p.rect_filled(back, 10.0, Color32::from_rgb(74, 150, 238));
    let body = Rect::from_min_max(at(20.0, 42.0), at(242.0, 206.0)).translate(lift);
    let shadow = egui::epaint::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(if dark { 60 } else { 22 }) };
    p.add(shadow.as_shape(body, 10.0));
    let uv = Rect::from_min_max(egui::pos2(0.25, 0.25), egui::pos2(0.75, 0.75));
    p.add(egui::epaint::RectShape::filled(body, 10.0, Color32::WHITE).with_texture(tex.id(), uv));
    let c = body.center() + egui::vec2(0.0, 0.0);
    p.circle_filled(c, 30.0 * s, Color32::from_white_alpha(46));
    let emoji = if d.emoji.is_empty() { "📁" } else { d.emoji.as_str() };
    p.text(c, egui::Align2::CENTER_CENTER, emoji, crate::theme::ui(26.0 * s, 400), Color32::WHITE);
    // Pie: icono + nombre en negrita.
    let y = r.top() + 247.0 * s;
    p.text(egui::pos2(r.left() + 21.0 * s, y), egui::Align2::LEFT_CENTER, emoji, crate::theme::ui(15.0, 400), fg);
    let name = crate::kit::text(p.ctx(), &d.title, crate::theme::ui(14.0, 600), fg, 0.0, Some(r.width() - 70.0));
    p.galley(egui::pos2(r.left() + 46.0 * s, y - name.size().y / 2.0), name, fg);
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[test]
    fn history_footer_drops_scheme_www_and_trailing_slash() {
        assert_eq!(history_foot("https://example.com/"), "example.com");
        assert_eq!(history_foot("https://www.example.com/a/b?c=1"), "example.com/a/b?c=1");
        assert_eq!(history_foot("file:///G:/x/a.html"), "/G:/x/a.html");
        assert_eq!(history_foot("about:blank"), "about:blank");
    }

    #[test]
    fn restore_button_sits_in_the_footer_corner() {
        let r = Rect::from_min_size(pos2(592.0, 369.0), vec2(292.0, 99.0));
        let b = history_restore_rect(r);
        // 21g: ⟲ de 13 px entre x 855-867 e y 438-450.
        assert!((b.left() - 855.0).abs() < 1.0 && (b.top() - 438.0).abs() < 1.0, "{b:?}");
    }
}
