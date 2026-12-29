//! Pintado de las tarjetas (`div.homescreen-item` > `article.resource-preview.view-compact`), con giro opcional para
//! la copia que sigue al ratón al arrastrar. Medidas de los volcados 14a-14e (ver spec/05-desktop.md):
//! - marco exterior: radio 11.9, borde 1 px `rgba(0,0,0,.1)`;
//! - `article` (1 px hacia dentro): fondo blanco, radio 13.09, borde 1 px `rgba(50,50,50,.075)`, anillo
//!   `0 0 0 1px rgba(50,50,93,.06)` y sombra `0 2px 5px rgba(50,50,93,.04)`; al pasar el ratón, `outline` 2 px
//!   `rgba(50,50,50,.176)`;
//! - texto de la tarjeta: Inter 10.115 px peso 420 (ls .253), título SN Pro 15.17/18.97 peso 550, pie SN Pro 10.115
//!   al 70 %, favicon 12.64 (radio 3.03), relleno lateral 14.16, hueco 8.09, margen inferior del pie 12.14.
use std::sync::Arc;

use egui::epaint::{Mesh, TextShape, Vertex};
use egui::{pos2, vec2, Color32, Pos2, Rect, Shape, Stroke, TextureId};

use super::media::{Media, MediaSrc};
use super::source::{CardData, CardKind};
use crate::icons::Icons;
use crate::theme;

pub const ITEM_RADIUS: f32 = 11.9;
pub const ARTICLE_RADIUS: f32 = 13.09;
const FONT: f32 = 10.115;
const PAD_X: f32 = 14.161;
const GAP: f32 = 8.092;
pub(crate) const TITLE_SIZE: f32 = 15.1725;
const TITLE_LH: f32 = 18.9656;
const LH: f32 = 15.1725;

/// Colores de la tarjeta (claro: `--background:#fff`, `--text-color:#281b53`; oscuro: `#1f2937` y blanco).
#[derive(Clone, Copy)]
pub struct CardLook {
    pub dark: bool,
}

impl CardLook {
    fn bg(&self) -> Color32 {
        if self.dark {
            Color32::from_rgb(31, 41, 55)
        } else {
            Color32::WHITE
        }
    }
    fn text(&self) -> Color32 {
        if self.dark {
            Color32::WHITE
        } else {
            Color32::from_rgb(40, 27, 83)
        }
    }
}

/// Giro alrededor de un punto + opacidad, para pintar la copia arrastrada.
#[derive(Clone, Copy)]
pub struct Xf {
    pub center: Pos2,
    pub angle: f32,
    pub alpha: f32,
}

impl Xf {
    pub fn none(alpha: f32) -> Self {
        Self { center: Pos2::ZERO, angle: 0.0, alpha }
    }
    fn rotated(&self) -> bool {
        self.angle.abs() > 1e-4
    }
    fn p(&self, q: Pos2) -> Pos2 {
        if !self.rotated() {
            return q;
        }
        let (s, c) = self.angle.sin_cos();
        let d = q - self.center;
        self.center + vec2(d.x * c - d.y * s, d.x * s + d.y * c)
    }
    fn c(&self, col: Color32) -> Color32 {
        if self.alpha >= 1.0 {
            col
        } else {
            col.gamma_multiply(self.alpha)
        }
    }
}

/// Contorno de una caja redondeada (radios arriba-izq., arriba-der., abajo-der., abajo-izq.), en sentido horario.
pub fn rr_points(r: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    let max = (r.width().min(r.height()) / 2.0).max(0.0);
    let corners = [
        (pos2(r.left(), r.top()), radii[0], std::f32::consts::PI),
        (pos2(r.right(), r.top()), radii[1], 1.5 * std::f32::consts::PI),
        (pos2(r.right(), r.bottom()), radii[2], 0.0),
        (pos2(r.left(), r.bottom()), radii[3], 0.5 * std::f32::consts::PI),
    ];
    let mut pts = Vec::with_capacity(48);
    for (i, (corner, rad, a0)) in corners.into_iter().enumerate() {
        let rad = rad.min(max);
        if rad <= 0.01 {
            pts.push(corner);
            continue;
        }
        let sx = if i == 0 || i == 3 { 1.0 } else { -1.0 };
        let sy = if i < 2 { 1.0 } else { -1.0 };
        let c = pos2(corner.x + sx * rad, corner.y + sy * rad);
        let n = 10;
        for k in 0..=n {
            let a = a0 + (k as f32 / n as f32) * 0.5 * std::f32::consts::PI;
            pts.push(pos2(c.x + rad * a.cos(), c.y + rad * a.sin()));
        }
    }
    pts
}

/// Pintor con giro opcional: lo justo para las tarjetas.
pub struct Pen<'a> {
    pub p: &'a egui::Painter,
    pub xf: Xf,
}

impl Pen<'_> {
    pub fn fill_rr(&self, r: Rect, radius: f32, fill: Color32) {
        if !self.xf.rotated() {
            self.p.rect_filled(r, radius, self.xf.c(fill));
            return;
        }
        let pts: Vec<Pos2> = rr_points(r, [radius; 4]).into_iter().map(|q| self.xf.p(q)).collect();
        self.p.add(Shape::convex_polygon(pts, self.xf.c(fill), Stroke::NONE));
    }

    /// Trazo centrado en el contorno de `r`.
    pub fn stroke_rr(&self, r: Rect, radius: f32, width: f32, color: Color32) {
        if !self.xf.rotated() {
            self.p.rect_stroke(r, radius, Stroke::new(width, self.xf.c(color)), egui::StrokeKind::Middle);
            return;
        }
        let pts: Vec<Pos2> = rr_points(r, [radius; 4]).into_iter().map(|q| self.xf.p(q)).collect();
        self.p.add(Shape::closed_line(pts, Stroke::new(width, self.xf.c(color))));
    }

    /// Imagen recortada a una caja redondeada (radios por esquina).
    pub fn image_rr(&self, tex: TextureId, r: Rect, uv: Rect, radii: [f32; 4], tint: Color32) {
        let tint = self.xf.c(tint);
        if !self.xf.rotated() && radii.iter().all(|x| (x - radii[0]).abs() < 0.01) {
            self.p.add(egui::epaint::RectShape::filled(r, radii[0], tint).with_texture(tex, uv));
            return;
        }
        let pts = rr_points(r, radii);
        let mut mesh = Mesh::with_texture(tex);
        let uvp = |q: Pos2| pos2(uv.left() + (q.x - r.left()) / r.width().max(1e-3) * uv.width(), uv.top() + (q.y - r.top()) / r.height().max(1e-3) * uv.height());
        mesh.vertices.push(Vertex { pos: self.xf.p(r.center()), uv: uvp(r.center()), color: tint });
        for q in &pts {
            mesh.vertices.push(Vertex { pos: self.xf.p(*q), uv: uvp(*q), color: tint });
        }
        let n = pts.len() as u32;
        for k in 0..n {
            mesh.add_triangle(0, 1 + k, 1 + (k + 1) % n);
        }
        self.p.add(Shape::mesh(mesh));
    }

    pub fn text(&self, pos: Pos2, galley: Arc<egui::Galley>, color: Color32) {
        let shape = TextShape::new(self.xf.p(pos), galley, color).with_angle(self.xf.angle).with_opacity_factor(self.xf.alpha.min(1.0));
        self.p.add(shape);
    }

    /// Icono de trazo: se pinta sin girar, centrado donde le toca (son pequeños).
    pub fn icon(&self, icons: &mut Icons, name: &str, r: Rect, tint: Color32) {
        let c = self.xf.p(r.center());
        icons.paint(self.p, name, Rect::from_center_size(c, r.size()), self.xf.c(tint));
    }
}

fn galley(p: &egui::Painter, text: &str, font: egui::FontId, color: Color32, spacing: f32, lh: f32, max_w: f32, max_rows: usize) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: font, extra_letter_spacing: spacing, line_height: Some(lh), color, ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: max_w.max(1.0), max_rows, break_anywhere: false, overflow_character: Some('…') };
    p.ctx().fonts_mut(|f| f.layout_job(job))
}

/// Todo lo que hace falta para pintar una tarjeta.
pub struct CardPaint<'a> {
    pub rect: Rect,
    pub data: &'a CardData,
    pub look: CardLook,
    /// Progreso del `outline` de hover (0-1, transición de 0.125 s).
    pub hover: f32,
}

/// Pinta una tarjeta completa. Devuelve si alguna imagen sigue cargando y la caja del título (si tiene, para
/// renombrarlo con doble clic, como Surf).
pub fn paint_card(pen: &Pen, icons: &mut Icons, media: &mut Media, c: &CardPaint) -> (bool, Option<Rect>) {
    // En píxeles enteros (sin giro): con la caja a medio píxel, el filo blanco de 1 px entre el marco y la imagen se
    // repartía entre dos filas y la imagen lo tapaba (en las de enlace con cabecera oscura, la línea de arriba salía negra).
    let r = if pen.xf.rotated() { c.rect } else { snap(c.rect, pen.p.ctx().pixels_per_point()) };
    let look = c.look;
    let article = r.shrink(1.0);
    let inner = article.shrink(1.0);
    let in_rad = ARTICLE_RADIUS - 1.0;
    let mut loading = false;
    let mut title = None;
    if !pen.xf.rotated() {
        // Sombra suave del `article` (solo sin giro).
        let shadow = egui::epaint::Shadow { offset: [0, 2], blur: 5, spread: 0, color: Color32::from_rgba_unmultiplied(50, 50, 93, 10) };
        pen.p.add(shadow.as_shape(article, ARTICLE_RADIUS));
    }
    // Marco exterior de la tarjeta.
    pen.stroke_rr(r.shrink(0.5), ITEM_RADIUS - 0.5, 1.0, Color32::from_black_alpha(26));
    pen.fill_rr(article, ARTICLE_RADIUS, look.bg());

    let fg = look.text();
    match c.data.kind {
        CardKind::Image => {
            if let Some(src) = &c.data.image {
                match media.cover(pen.p.ctx(), &src_key(src), src, inner.size()) {
                    Some((tex, uv)) => pen.image_rr(tex, inner, uv, [in_rad; 4], Color32::WHITE),
                    None => loading = !media.failed(&src_key(src)),
                }
            }
        }
        CardKind::Link | CardKind::File => {
            let (l, t) = paint_compact(pen, icons, media, c, inner, in_rad, fg);
            loading |= l;
            title = t;
        }
        CardKind::Note => title = paint_note(pen, icons, c, inner, fg),
        CardKind::Context => paint_context(pen, c, inner, fg),
        CardKind::Missing | CardKind::Unknown => {}
    }
    // Borde del `article` y anillo de la sombra `0 0 0 1px`.
    pen.stroke_rr(article.shrink(0.5), ARTICLE_RADIUS - 0.5, 1.0, Color32::from_rgba_unmultiplied(50, 50, 50, 19));
    pen.stroke_rr(article.expand(0.5), ARTICLE_RADIUS + 0.5, 1.0, Color32::from_rgba_unmultiplied(50, 50, 93, 15));
    if c.hover > 0.0 {
        let a = (0.176 * 255.0 * c.hover).round() as u8;
        let col = if look.dark { Color32::from_rgba_unmultiplied(250, 250, 250, (0.2 * 255.0 * c.hover) as u8) } else { Color32::from_rgba_unmultiplied(50, 50, 50, a) };
        pen.stroke_rr(article.expand(1.0), ARTICLE_RADIUS + 1.0, 2.0, col);
    }
    (loading, title)
}

/// La caja con sus bordes en píxeles físicos enteros.
fn snap(r: Rect, ppp: f32) -> Rect {
    let f = |v: f32| (v * ppp).round() / ppp;
    Rect::from_min_max(pos2(f(r.left()), f(r.top())), pos2(f(r.right()), f(r.bottom())))
}

pub fn src_key(src: &MediaSrc) -> String {
    match src {
        MediaSrc::File(p) => format!("f:{}", p.display()),
        MediaSrc::Url(u) => format!("u:{u}"),
    }
}

/// Enlace o archivo en vista compacta: imagen (o bloque de color del archivo) arriba, título, extracto y pie.
fn paint_compact(pen: &Pen, icons: &mut Icons, media: &mut Media, c: &CardPaint, inner: Rect, in_rad: f32, fg: Color32) -> (bool, Option<Rect>) {
    let d = c.data;
    let mut loading = false;
    let text_w = inner.width() - 2.0 * PAD_X;
    // Pie: origen a la izquierda (SN Pro 550 al 70 %), favicon 12.64 a la derecha; margen inferior 12.14.
    let meta_top = inner.bottom() - 12.138 - LH;
    let fav = 12.6437;
    let fav_rect = Rect::from_min_size(pos2(inner.right() - PAD_X - fav, meta_top + (LH - fav) / 2.0), vec2(fav, fav));
    let src_w = text_w - fav - 5.0575;
    if !d.source_text.is_empty() {
        let g = galley(pen.p, &d.source_text, theme::snpro(FONT), fg, 0.354, LH, src_w, 1);
        pen.text(pos2(inner.left() + PAD_X, meta_top), g, fg.gamma_multiply(0.7));
    }
    match (d.kind, &d.favicon) {
        (CardKind::File, _) => pen.icon(icons, d.file_icon, fav_rect, fg.gamma_multiply(0.7)),
        (_, Some(src)) => match media.cover(pen.p.ctx(), &src_key(src), src, fav_rect.size()) {
            Some((tex, uv)) => pen.image_rr(tex, fav_rect, uv, [3.0345; 4], Color32::WHITE),
            None => pen.icon(icons, "favicon-globe", fav_rect, fg.gamma_multiply(0.6)),
        },
        _ => pen.icon(icons, "favicon-globe", fav_rect, fg.gamma_multiply(0.6)),
    }

    // Contenido: título (hasta 4 líneas) y extracto (hasta 4 líneas, al 80 %).
    let title = (!d.title.is_empty()).then(|| galley(pen.p, &d.title, theme::snpro(TITLE_SIZE), fg, 0.03, TITLE_LH, text_w, 4));
    let body = (!d.text.is_empty() && d.kind == CardKind::Link).then(|| galley(pen.p, &d.text, theme::inter(FONT, 400), fg, 0.354, LH, text_w, 4));
    let title_h = title.as_ref().map(|g| g.size().y + 1.0).unwrap_or(0.0);
    let body_h = body.as_ref().map(|g| g.size().y).unwrap_or(0.0);
    let content_h = title_h + if title.is_some() && body.is_some() { 5.31 + 1.0115 } else { 0.0 } + body_h;
    let content_bottom = meta_top - GAP;
    let mut content_top = content_bottom - content_h;

    // Zona de imagen: crece para ocupar lo que sobra (flex-grow), con 2.02 de margen inferior.
    let media_bottom = content_top - GAP - 2.023;
    let media_rect = Rect::from_min_max(inner.min, pos2(inner.right(), media_bottom));
    let has_media = media_rect.height() >= 8.0;
    match d.kind {
        CardKind::File if has_media => {
            // `.file-card`: color del id (hsl(h 100% 87.5%) al 35 % sobre blanco) e icono del tipo (hsl(h 100% 20%)).
            let bg = hsl(d.hue, 1.0, 0.875);
            let mixed = lerp_color(c.look_bg(), bg, 0.35);
            pen.image_rr_fill(media_rect, [in_rad, in_rad, 0.0, 0.0], mixed);
            let s = 30.345; // 3em
            pen.icon(icons, d.file_icon, Rect::from_center_size(media_rect.center(), vec2(s, s)), hsl(d.hue, 1.0, 0.2));
        }
        CardKind::Link if has_media => {
            if let Some(src) = &d.image {
                match media.cover(pen.p.ctx(), &src_key(src), src, media_rect.size()) {
                    Some((tex, uv)) => pen.image_rr(tex, media_rect, uv, [in_rad, in_rad, 0.0, 0.0], Color32::WHITE),
                    None => {
                        if media.failed(&src_key(src)) {
                            // Sin imagen: el contenido sube arriba (no hay `div.media`).
                            content_top = inner.top() + 14.161;
                        } else {
                            loading = true;
                        }
                    }
                }
            } else {
                content_top = inner.top() + 14.161;
            }
        }
        _ => {}
    }
    let x = inner.left() + PAD_X;
    let mut y = content_top.max(inner.top() + 4.0);
    let mut title_rect = None;
    if let Some(g) = title {
        let h = g.size().y;
        title_rect = Some(Rect::from_min_size(pos2(x, y), vec2(text_w, h)));
        pen.text(pos2(x, y), g, fg);
        y += h + 1.0 + 5.31 + 1.0115;
    }
    if let Some(g) = body {
        if y + LH <= meta_top {
            pen.text(pos2(x, y), g, fg.gamma_multiply(0.8));
        }
    }
    (loading, title_rect)
}

/// Nota: título (si tiene) y el texto, con el relleno de sección de Surf (1.4em / 1.2em).
fn paint_note(pen: &Pen, icons: &mut Icons, c: &CardPaint, inner: Rect, fg: Color32) -> Option<Rect> {
    let d = c.data;
    let pad_x = 1.4 * FONT;
    let pad_y = 1.2 * FONT;
    let w = inner.width() - 2.0 * pad_x;
    let mut y = inner.top() + pad_y;
    let meta_top = inner.bottom() - 12.138 - LH;
    let mut title_rect = None;
    if !d.title.is_empty() {
        let g = galley(pen.p, &d.title, theme::snpro(TITLE_SIZE), fg, 0.03, TITLE_LH, w, 2);
        title_rect = Some(Rect::from_min_size(pos2(inner.left() + pad_x, y), vec2(w, g.size().y)));
        let h = g.size().y;
        pen.text(pos2(inner.left() + pad_x, y), g, fg);
        y += h + 6.3;
    }
    let rows = (((meta_top - GAP - y) / LH).floor() as usize).max(0);
    if rows > 0 && !d.text.is_empty() {
        let g = galley(pen.p, &d.text, theme::inter(FONT, 400), fg, 0.253, LH, w, rows);
        pen.text(pos2(inner.left() + pad_x, y), g, fg.gamma_multiply(0.8));
    }
    let fav = 12.6437;
    let fr = Rect::from_min_size(pos2(inner.right() - PAD_X - fav, meta_top + (LH - fav) / 2.0), vec2(fav, fav));
    pen.icon(icons, "stuff-notes", fr, fg.gamma_multiply(0.7));
    let g = galley(pen.p, &d.source_text, theme::snpro(FONT), fg, 0.354, LH, w - fav - 5.0, 1);
    pen.text(pos2(inner.left() + PAD_X, meta_top), g, fg.gamma_multiply(0.7));
    title_rect
}

/// Contexto: icono (emoji o par de colores) y nombre.
fn paint_context(pen: &Pen, c: &CardPaint, inner: Rect, fg: Color32) {
    let d = c.data;
    let w = inner.width() - 2.0 * PAD_X;
    let icon = Rect::from_min_size(pos2(inner.left() + PAD_X, inner.top() + 14.161), vec2(24.0, 24.0));
    if !d.emoji.is_empty() {
        let g = galley(pen.p, &d.emoji, theme::ui(19.0, 400), fg, 0.0, 24.0, 40.0, 1);
        pen.text(icon.min, g, fg);
    } else {
        let (a, b) = d.colors.as_ref().map(|[a, b]| (parse_hex(a), parse_hex(b))).unwrap_or((None, None));
        let a = a.unwrap_or(hsl(d.hue, 0.8, 0.7));
        let b = b.unwrap_or(hsl((d.hue + 40.0) % 360.0, 0.8, 0.6));
        pen.fill_rr(icon, 7.0, lerp_color(a, b, 0.5));
    }
    let g = galley(pen.p, &d.title, theme::snpro(TITLE_SIZE), fg, 0.03, TITLE_LH, w, 3);
    pen.text(pos2(inner.left() + PAD_X, icon.bottom() + 8.0), g, fg);
    if d.count > 0 {
        let meta_top = inner.bottom() - 12.138 - LH;
        let t = if d.count == 1 { "1 elemento".to_owned() } else { format!("{} elementos", d.count) };
        let g = galley(pen.p, &t, theme::snpro(FONT), fg, 0.354, LH, w, 1);
        pen.text(pos2(inner.left() + PAD_X, meta_top), g, fg.gamma_multiply(0.7));
    }
}

impl CardPaint<'_> {
    fn look_bg(&self) -> Color32 {
        self.look.bg()
    }
}

impl Pen<'_> {
    /// Relleno liso con radios por esquina.
    pub fn image_rr_fill(&self, r: Rect, radii: [f32; 4], fill: Color32) {
        let pts: Vec<Pos2> = rr_points(r, radii).into_iter().map(|q| self.xf.p(q)).collect();
        self.p.add(Shape::convex_polygon(pts, self.xf.c(fill), Stroke::NONE));
    }
}

pub fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h % 360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let f = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(r), f(g), f(b))
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

fn parse_hex(s: &str) -> Option<Color32> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Tirador de redimensionar (20×20, desplazado un 35 % hacia fuera): trazo `M2 18C13 18 18 13 18 2` de 4 px.
pub fn paint_handle(p: &egui::Painter, icons: &mut Icons, item: Rect, color: Color32) {
    let r = handle_rect(item);
    icons.paint(p, "card-resize-corner", r, color);
}

/// Caja del tirador: `bottom:0; right:0` dentro del borde de 1 px y `translate(35%, 35%)` → (derecha − 14, abajo − 14).
pub fn handle_rect(item: Rect) -> Rect {
    Rect::from_min_size(item.right_bottom() - vec2(14.0, 14.0), vec2(20.0, 20.0))
}

/// Cuadro de la vista previa al soltar: fondo `rgba(200,200,200,.15)`, borde 2 px discontinuo del color de contraste,
/// radio 7 (`.5em`).
pub fn paint_drop_preview(p: &egui::Painter, r: Rect, contrast: Color32) {
    p.rect_filled(r, 7.0, Color32::from_rgba_unmultiplied(200, 200, 200, 38));
    let pts = rr_points(r.shrink(1.0), [6.0; 4]);
    let mut closed = pts.clone();
    if let Some(f) = pts.first() {
        closed.push(*f);
    }
    p.extend(Shape::dashed_line(&closed, Stroke::new(2.0, contrast), 4.0, 4.0));
}

/// Anillo de tarjeta seleccionada: `outline: 3px solid rgba(0, 123, 255, .4)` alrededor del `article` (como en Mis cosas).
pub fn paint_selected(p: &egui::Painter, item: Rect, alpha: f32) {
    let article = item.shrink(1.0);
    let col = Color32::from_rgba_unmultiplied(0, 123, 255, (102.0 * alpha) as u8);
    p.rect_stroke(article.expand(1.5), ARTICLE_RADIUS + 1.5, egui::Stroke::new(3.0, col), egui::StrokeKind::Middle);
}

/// Insignia con el número de tarjetas que se arrastran juntas (esquina superior derecha de la copia flotante).
pub fn paint_count_badge(p: &egui::Painter, rect: Rect, n: usize) {
    let c = rect.right_top() + egui::vec2(-4.0, 4.0);
    let text = n.to_string();
    let w = (12.0 + 7.5 * text.len() as f32).max(24.0);
    let r = Rect::from_center_size(c, egui::vec2(w, 24.0));
    p.rect_filled(r, 12.0, Color32::from_rgb(0, 123, 255));
    p.text(r.center(), egui::Align2::CENTER_CENTER, text, crate::theme::ui(13.0, 600), Color32::WHITE);
}
