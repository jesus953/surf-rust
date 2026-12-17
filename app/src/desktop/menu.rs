//! Menú contextual de Surf (`dialog#context-menu`, spec/10-menus-tooltips.md, familia A), versión autónoma para el
//! escritorio. Todo el dibujo está detrás de `ContextMenu::show`, para poder cambiarlo por el del kit compartido.
//!
//! Medidas (volcados 10f/10g): caja blanca con borde 1 px `rgba(0,0,0,.25)`, radio 9, relleno 3.5, sombra
//! `0 2px 10px rgba(0,0,0,.12)`, ancho mínimo 180; filas de 25.3 px (radio 6, relleno 4.99/6.86/5.39/6.86, hueco 4.37),
//! icono 15×15, texto system-ui 12.47 px peso 500 con espaciado .175 px; fila seleccionada `rgb(36,151,233)` (peligro
//! `rgb(255,77,79)`) con texto blanco; separador 1 px `rgba(0,0,0,.15)` con margen 3.5/8.15; entrada `scale-in`
//! 125 ms desde la esquina superior izquierda.
use std::sync::Arc;
use std::time::Instant;

use egui::{pos2, vec2, Color32, Pos2, Rect, Sense, Stroke};

use crate::icons::Icons;
use crate::theme;

const PAD: f32 = 3.5;
const ROW_H: f32 = 25.3;
const ROW_PAD_X: f32 = 6.86;
const ICON: f32 = 15.0;
const ROW_GAP: f32 = 4.37;
const FONT: f32 = 12.474;
const TAG_FONT: f32 = 10.6;
const TEXT_MAX: f32 = 138.46;
const MIN_W: f32 = 180.0;
const SUB_MIN_W: f32 = 0.0;
const SEP_H: f32 = 8.0; // 3.5 + 1 + 3.5

#[derive(Clone, Debug)]
pub struct MenuItem<A: Clone> {
    pub icon: &'static str,
    pub text: String,
    /// Atajo a la derecha: `Some("shift +")`, `Some("")` (solo el glifo de clic) o `None`.
    pub tag: Option<&'static str>,
    pub danger: bool,
    pub action: Option<A>,
    pub sub: Vec<MenuItem<A>>,
    pub separator: bool,
    /// Submenú con buscador arriba (`search: true` en Surf, p. ej. «Añadir al contexto»).
    pub search: bool,
}

impl<A: Clone> MenuItem<A> {
    pub fn new(icon: &'static str, text: &str, action: A) -> Self {
        Self { icon, text: text.to_owned(), tag: None, danger: false, action: Some(action), sub: Vec::new(), separator: false, search: false }
    }
    pub fn sep() -> Self {
        Self { icon: "", text: String::new(), tag: None, danger: false, action: None, sub: Vec::new(), separator: true, search: false }
    }
    pub fn submenu(icon: &'static str, text: &str, sub: Vec<MenuItem<A>>) -> Self {
        Self { icon, text: text.to_owned(), tag: None, danger: false, action: None, sub, separator: false, search: false }
    }
    pub fn tag(mut self, tag: &'static str) -> Self {
        self.tag = Some(tag);
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn with_search(mut self) -> Self {
        self.search = true;
        self
    }
}

pub enum MenuOutcome<A> {
    /// Sigue abierto.
    Open,
    /// Cerrado sin elegir (clic fuera o Escape).
    Closed,
    Picked(A),
}

pub struct ContextMenu<A: Clone> {
    pub pos: Pos2,
    pub items: Vec<MenuItem<A>>,
    opened: Instant,
    sel: Option<usize>,
    sub_open: Option<usize>,
    sub_sel: Option<usize>,
    /// Fotogramas vividos: el clic que lo abrió no debe cerrarlo.
    frames: u32,
    /// Texto del buscador del submenú abierto.
    query: String,
}

struct Colors {
    bg: Color32,
    border: Color32,
    text: Color32,
    shadow: Color32,
    hr: Color32,
    search_edge: Color32,
}

fn colors(dark: bool) -> Colors {
    if dark {
        Colors { bg: Color32::from_rgb(17, 27, 43), border: Color32::from_rgba_unmultiplied(255, 255, 255, 64), text: Color32::WHITE, shadow: Color32::from_rgba_unmultiplied(125, 125, 125, 64), hr: Color32::from_rgba_unmultiplied(255, 255, 255, 38), search_edge: Color32::from_rgba_unmultiplied(255, 255, 255, 102) }
    } else {
        Colors { bg: Color32::WHITE, border: Color32::from_rgba_unmultiplied(0, 0, 0, 64), text: Color32::from_rgb(33, 14, 31), shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 31), hr: Color32::from_rgba_unmultiplied(0, 0, 0, 38), search_edge: Color32::from_rgba_unmultiplied(0, 0, 0, 102) }
    }
}

fn text_galley(ctx: &egui::Context, text: &str, size: f32, spacing: f32, color: Color32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: theme::ui(size, 500), extra_letter_spacing: spacing, line_height: Some(size), color, ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: f32::INFINITY, max_rows: 1, ..Default::default() };
    ctx.fonts_mut(|f| f.layout_job(job))
}

/// `cubic-bezier(.19, 1, .22, 1)` evaluada en `t` (la curva de entrada del menú).
fn ease_out_expo(t: f32) -> f32 {
    let (x1, y1, x2, y2) = (0.19f32, 1.0f32, 0.22f32, 1.0f32);
    let bez = |a: f32, b: f32, s: f32| 3.0 * (1.0 - s) * (1.0 - s) * s * a + 3.0 * (1.0 - s) * s * s * b + s * s * s;
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if bez(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez(y1, y2, (lo + hi) / 2.0)
}

impl<A: Clone> ContextMenu<A> {
    pub fn new(pos: Pos2, items: Vec<MenuItem<A>>) -> Self {
        let sel = items.iter().position(|i| !i.separator);
        Self { pos, items, opened: Instant::now(), sel, sub_open: None, sub_sel: None, frames: 0, query: String::new() }
    }

    /// Ancho natural de una fila y alto total de una lista.
    fn measure(ctx: &egui::Context, items: &[MenuItem<A>], min_w: f32) -> (f32, f32) {
        let mut w = min_w - 2.0 * (PAD + 1.0);
        let mut h = 0.0;
        for it in items {
            if it.separator {
                h += SEP_H;
                continue;
            }
            h += ROW_H;
            let mut tw = text_galley(ctx, &it.text, FONT, 0.175, Color32::WHITE).size().x;
            if it.sub.is_empty() {
                tw = tw.min(TEXT_MAX);
            }
            let mut row = ROW_PAD_X + ICON + ROW_GAP + tw + ROW_PAD_X;
            if let Some(tag) = it.tag {
                row += ROW_GAP + Self::tag_width(ctx, tag);
            }
            if !it.sub.is_empty() {
                row += ROW_GAP + ICON;
            }
            w = w.max(row);
        }
        (w, h)
    }

    fn tag_width(ctx: &egui::Context, tag: &str) -> f32 {
        let t = if tag.is_empty() { 0.0 } else { text_galley(ctx, tag, TAG_FONT, 0.265, Color32::WHITE).size().x + 3.5 };
        7.0 + t + ICON
    }

    /// Pinta una lista en `list` (caja interior, sin borde ni relleno). Devuelve (fila bajo el ratón, fila pulsada).
    #[allow(clippy::too_many_arguments)]
    fn rows(ui: &mut egui::Ui, icons: &mut Icons, c: &Colors, items: &[MenuItem<A>], list: Rect, sel: Option<usize>, dimmed: bool, id: egui::Id) -> (Option<usize>, Option<usize>, Vec<Rect>) {
        let p = ui.painter().clone();
        let ctx = ui.ctx().clone();
        let (mut hovered, mut clicked, mut rects) = (None, None, Vec::with_capacity(items.len()));
        let mut y = list.top();
        for (i, it) in items.iter().enumerate() {
            if it.separator {
                let ly = y + 3.5 + 0.5;
                p.line_segment([pos2(list.left() + 8.15, ly), pos2(list.right() - 8.15, ly)], Stroke::new(1.0, c.hr));
                rects.push(Rect::from_min_size(pos2(list.left(), y), vec2(list.width(), SEP_H)));
                y += SEP_H;
                continue;
            }
            let r = Rect::from_min_size(pos2(list.left(), y), vec2(list.width(), ROW_H));
            rects.push(r);
            y += ROW_H;
            let resp = ui.interact(r, id.with(i), Sense::click());
            if resp.hovered() {
                hovered = Some(i);
            }
            if resp.clicked() {
                clicked = Some(i);
            }
            let selected = sel == Some(i);
            let mut fg = c.text;
            if selected {
                let base = if it.danger { Color32::from_rgb(255, 77, 79) } else { Color32::from_rgb(36, 151, 233) };
                if dimmed {
                    // Con un submenú activo la fila madre queda al 30 % y conserva el color del texto.
                    p.rect_filled(r, 6.0, Color32::from_rgba_unmultiplied(36, 151, 233, 77));
                } else {
                    p.rect_filled(r, 6.0, base);
                    fg = Color32::WHITE;
                }
            }
            let ir = Rect::from_min_size(pos2(r.left() + ROW_PAD_X, r.top() + 5.0), vec2(ICON, ICON));
            if !it.icon.is_empty() {
                icons.paint(&p, it.icon, ir, fg);
            }
            let mut right = r.right() - ROW_PAD_X;
            if !it.sub.is_empty() {
                icons.paint(&p, "ctx-submenu-chevron", Rect::from_min_size(pos2(right - ICON, r.top() + 5.0), vec2(ICON, ICON)), fg);
                right -= ICON + ROW_GAP;
            }
            if let Some(tag) = it.tag {
                let tag_fg = if selected && !dimmed || resp.hovered() { fg } else { fg.gamma_multiply(0.75) };
                icons.paint(&p, "ctx-shortcut-glyph", Rect::from_min_size(pos2(right - ICON, r.top() + 5.0), vec2(ICON, ICON)), tag_fg);
                if !tag.is_empty() {
                    let g = text_galley(&ctx, tag, TAG_FONT, 0.265, tag_fg);
                    let gx = right - ICON - 3.5 - g.size().x;
                    p.galley(pos2(gx, r.top() + 5.0 + (ICON - g.size().y) / 2.0), g, tag_fg);
                }
                right -= Self::tag_width(&ctx, tag) + ROW_GAP;
            }
            let tx = ir.right() + ROW_GAP;
            let g = text_galley(&ctx, &it.text, FONT, 0.175, fg);
            let clip = Rect::from_min_max(pos2(tx, r.top()), pos2(right.max(tx), r.bottom()));
            p.with_clip_rect(clip.intersect(p.clip_rect())).galley(pos2(tx, r.top() + 6.3 + (FONT - g.size().y) / 2.0), g, fg);
        }
        (hovered, clicked, rects)
    }

    fn frame(p: &egui::Painter, c: &Colors, outer: Rect) {
        let shadow = egui::epaint::Shadow { offset: [0, 2], blur: 10, spread: 0, color: c.shadow };
        p.add(shadow.as_shape(outer, 9.0));
        p.rect_filled(outer, 9.0, c.bg);
        p.rect_stroke(outer, 9.0, Stroke::new(1.0, c.border), egui::StrokeKind::Inside);
    }

    /// Dibuja el menú por encima de todo y devuelve lo ocurrido. `screen` = ventana entera.
    pub fn show(&mut self, ctx: &egui::Context, icons: &mut Icons, dark: bool, screen: Rect) -> MenuOutcome<A> {
        self.frames += 1;
        let c = colors(dark);
        let (w, h) = Self::measure(ctx, &self.items, MIN_W);
        let size = vec2(w + 2.0 * (PAD + 1.0), h + 2.0 * (PAD + 1.0));
        // Esquina superior izquierda en el punto del clic, recolocado para caber (margen 15.6 = (100% − 31.2) / 2).
        let m = 15.6;
        let x = self.pos.x.min(screen.right() - m - size.x).max(screen.left() + m.min(self.pos.x));
        let y = self.pos.y.min(screen.bottom() - m - size.y).max(screen.top() + m.min(self.pos.y));
        let outer = Rect::from_min_size(pos2(x, y), size);
        let list = outer.shrink(PAD + 1.0);

        // Entrada: escala .5 → 1 y opacidad 0 → 1 en 125 ms.
        let t = (self.opened.elapsed().as_secs_f32() / 0.125).clamp(0.0, 1.0);
        let k = ease_out_expo(t);
        if t < 1.0 {
            ctx.request_repaint();
        }

        let mut outcome = MenuOutcome::Open;
        let area = egui::Area::new(egui::Id::unique("surf-desktop-ctx")).order(egui::Order::Foreground).fixed_pos(screen.min).interactable(true);
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("surf-desktop-ctx"));
        if t < 1.0 {
            let s = 0.5 + 0.5 * k;
            let tf = egui::emath::TSTransform::from_translation(outer.min.to_vec2()) * egui::emath::TSTransform::from_scaling(s) * egui::emath::TSTransform::from_translation(-outer.min.to_vec2());
            ctx.set_transform_layer(layer, tf);
        } else {
            ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
        }
        let mut close = false;
        area.show(ctx, |ui| {
            ui.set_clip_rect(screen);
            if t < 1.0 {
                ui.set_opacity(k);
            }
            // El `<dialog>` es modal: un clic fuera lo cierra y no llega a lo de debajo.
            let back = ui.interact(screen, ui.scope_id().with("backdrop"), Sense::click());
            if self.frames > 1 && (back.clicked() || back.secondary_clicked() || back.middle_clicked()) {
                close = true;
            }
            let p = ui.painter().clone();
            Self::frame(&p, &c, outer);
            let dimmed = false;
            let (hov, clicked, rects) = Self::rows(ui, icons, &c, &self.items, list, self.sel, dimmed, ui.scope_id().with("row"));
            if let Some(i) = hov {
                if self.sel != Some(i) || !dimmed {
                    self.sel = Some(i);
                }
                let open = (!self.items[i].sub.is_empty()).then_some(i);
                if open != self.sub_open {
                    self.query.clear();
                }
                self.sub_open = open;
                if self.sub_open.is_none() {
                    self.sub_sel = None;
                }
            }
            if let Some(i) = clicked {
                if let Some(a) = self.items[i].action.clone() {
                    outcome = MenuOutcome::Picked(a);
                }
            }
            // Submenú: pegado a la derecha de la fila (margen −3), o a la izquierda si no cabe.
            if let Some(i) = self.sub_open {
                let search = self.items[i].search;
                let q = self.query.to_lowercase();
                let sub: Vec<MenuItem<A>> = self.items[i].sub.iter().filter(|s| !search || q.is_empty() || s.text.to_lowercase().contains(&q)).cloned().collect();
                // Con buscador, el ancho mínimo de Surf (168: campo de 159 + relleno); sin él, el del contenido (14g: 155.3).
                let (sw, mut sh) = Self::measure(ctx, &sub, if search { 168.0 } else { SUB_MIN_W });
                // Buscador: 26 px de alto + 3.5 de margen inferior.
                let search_h = if search { 26.0 + 3.5 } else { 0.0 };
                sh += search_h;
                let ssize = vec2(sw + 2.0 * (PAD + 1.0), sh + 2.0 * (PAD + 1.0));
                let row = rects[i];
                let mut sx = outer.right() - 7.5;
                if sx + ssize.x > screen.right() - m {
                    sx = outer.left() + 3.0 - ssize.x;
                }
                let sy = row.top().min(screen.bottom() - m - ssize.y).max(screen.top());
                let souter = Rect::from_min_size(pos2(sx, sy), ssize);
                Self::frame(&p, &c, souter);
                // Que el hueco entre la fila y el submenú no cuente como «fuera».
                ui.interact(souter, ui.scope_id().with("sub-bg"), Sense::click());
                let mut slist = souter.shrink(PAD + 1.0);
                if search {
                    let field = Rect::from_min_size(slist.min, vec2(slist.width(), 26.0));
                    p.rect_stroke(field, 6.0, Stroke::new(1.0, c.search_edge), egui::StrokeKind::Inside);
                    let edit = egui::TextEdit::singleline(&mut self.query)
                        .frame(egui::Frame::NONE)
                        .font(theme::ui(11.34, 500))
                        .text_color(c.text)
                        .hint_text(egui::RichText::new(crate::i18n::en("Search...")).color(Color32::from_rgb(156, 163, 175)).font(theme::ui(11.34, 500)))
                        .margin(egui::Margin::ZERO);
                    // Relleno `3.5 7` del campo: el texto va dentro, sin marco propio de egui. El marcador sale con
                    // `weak_text_color` (egui ignora el color del `RichText`): solo para este campo.
                    let weak = ui.visuals().weak_text_color;
                    ui.visuals_mut().weak_text_color = Some(Color32::from_rgb(156, 163, 175));
                    let r = ui.put(field.shrink2(vec2(7.0, 4.5)), edit);
                    ui.visuals_mut().weak_text_color = weak;
                    if !r.has_focus() {
                        r.request_focus();
                    }
                    slist.min.y += search_h;
                }
                let (shov, sclicked, _) = Self::rows(ui, icons, &c, &sub, slist, self.sub_sel, false, ui.scope_id().with(("sub", i)));
                if shov.is_some() {
                    self.sub_sel = shov;
                    self.sel = Some(i);
                } else if hov == Some(i) {
                    self.sub_sel = None;
                }
                if let Some(j) = sclicked {
                    if let Some(a) = sub[j].action.clone() {
                        outcome = MenuOutcome::Picked(a);
                    }
                }
            }
        });

        // Teclado: flechas, Intro y Escape.
        let (up, down, enter, esc, right, left) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::ArrowRight), i.key_pressed(egui::Key::ArrowLeft)));
        let step = |items: &[MenuItem<A>], from: Option<usize>, dir: i32| -> Option<usize> {
            let n = items.len() as i32;
            let mut i = from.map(|v| v as i32).unwrap_or(if dir > 0 { -1 } else { n });
            for _ in 0..n {
                i = (i + dir).rem_euclid(n);
                if !items[i as usize].separator {
                    return Some(i as usize);
                }
            }
            from
        };
        if up || down {
            let dir = if down { 1 } else { -1 };
            match (self.sub_open, self.sub_sel) {
                (Some(i), Some(_)) if !self.items[i].sub.is_empty() => self.sub_sel = step(&self.items[i].sub, self.sub_sel, dir),
                _ => {
                    self.sel = step(&self.items, self.sel, dir);
                    self.sub_open = None;
                    self.sub_sel = None;
                }
            }
        }
        if right {
            if let Some(i) = self.sel.filter(|i| !self.items[*i].sub.is_empty()) {
                self.sub_open = Some(i);
                self.sub_sel = step(&self.items[i].sub, None, 1);
            }
        }
        if left {
            self.sub_open = None;
            self.sub_sel = None;
        }
        if enter {
            let picked = match (self.sub_open, self.sub_sel) {
                (Some(i), Some(j)) => self.items[i].sub.get(j).and_then(|s| s.action.clone()),
                _ => self.sel.and_then(|i| self.items[i].action.clone()),
            };
            if let Some(a) = picked {
                outcome = MenuOutcome::Picked(a);
            }
        }
        if (esc || close) && matches!(outcome, MenuOutcome::Open) {
            outcome = MenuOutcome::Closed;
        }
        if !matches!(outcome, MenuOutcome::Open) {
            ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
        }
        outcome
    }
}
