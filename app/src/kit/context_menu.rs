//! Menú contextual de Surf (familia A, `dialog#context-menu`): filas con icono, texto y etiqueta de atajo,
//! separadores, filas de peligro, submenús con buscador y teclado. Medidas: spec/10-menus-tooltips.md § A.
// Parte de esta API todavía no tiene quien la llame (menú ⋮ de notas, selector de notas, avisos de otras piezas).
#![allow(dead_code)]
use std::time::Instant;

use egui::{pos2, vec2, Color32, Key, Modifiers, Pos2, Rect, Sense, Stroke};

use super::{bezier, rgba, rrect, text, Out, Shadow};
use crate::icons::Icons;
use crate::theme::ui as uifont;

const PAD: f32 = 3.5;
const BORDER: f32 = 1.0;
pub const RADIUS: f32 = 9.0;
/// Fila con icono: 1.2em de icono + .4em + .385rem (en unidades de maquetación de Chromium). Sin icono: una línea de texto.
const ROW_H: f32 = 25.33;
const ROW_H_BARE: f32 = 22.85;
const PX: f32 = 6.86;
const PT: f32 = 4.99;
const GAP: f32 = 4.37;
const ICON: f32 = 15.0;
const FONT: f32 = 12.47;
const LS: f32 = 0.175;
/// `max-width: 20ch` del texto de una fila de acción.
const MAX_LABEL: f32 = 138.46;
const HR_H: f32 = 8.0;
const HR_X: f32 = 8.15;
const MIN_W: f32 = 180.0;
/// `max-height: 24.5ch` del submenú.
const SUB_MAX_H: f32 = 166.41;
const SEARCH_H: f32 = 26.0;
const SEARCH_GAP: f32 = 3.5;
/// Ancho propio del `<input>` del buscador (20 caracteres medios de Segoe UI a 11.34 px + relleno + borde).
const SEARCH_MIN_W: f32 = 134.3;
const ANIM: f32 = 0.125;

#[derive(Clone, Default)]
pub struct Action {
    pub id: &'static str,
    pub arg: u64,
    pub icon: &'static str,
    pub label: String,
    /// Etiqueta de atajo a la derecha («shift +») y si lleva el glifo de clic.
    pub tag: String,
    pub tag_glyph: bool,
    pub danger: bool,
    pub disabled: bool,
}

#[derive(Clone, Default)]
pub struct SubMenu {
    pub icon: &'static str,
    pub label: String,
    pub items: Vec<Item>,
    pub search: bool,
    pub danger: bool,
    pub disabled: bool,
}

#[derive(Clone)]
pub enum Item {
    Action(Action),
    Separator,
    Sub(SubMenu),
}

impl Item {
    /// Fila normal. `icon` = nombre en `assets/icons` o "" para no llevar.
    pub fn action(id: &'static str, icon: &'static str, label: impl Into<String>) -> Self {
        Item::Action(Action { id, icon, label: label.into(), ..Default::default() })
    }
    pub fn sep() -> Self {
        Item::Separator
    }
    pub fn sub(icon: &'static str, label: impl Into<String>, items: Vec<Item>) -> Self {
        Item::Sub(SubMenu { icon, label: label.into(), items, ..Default::default() })
    }
    pub fn danger(mut self) -> Self {
        match &mut self {
            Item::Action(a) => a.danger = true,
            Item::Sub(s) => s.danger = true,
            Item::Separator => {}
        }
        self
    }
    pub fn disabled(mut self, on: bool) -> Self {
        match &mut self {
            Item::Action(a) => a.disabled = on,
            Item::Sub(s) => s.disabled = on,
            Item::Separator => {}
        }
        self
    }
    pub fn arg(mut self, arg: u64) -> Self {
        if let Item::Action(a) = &mut self {
            a.arg = arg;
        }
        self
    }
    pub fn tag(mut self, text: impl Into<String>, glyph: bool) -> Self {
        if let Item::Action(a) = &mut self {
            a.tag = text.into();
            a.tag_glyph = glyph;
        }
        self
    }
    /// El submenú lleva buscador arriba.
    pub fn search(mut self) -> Self {
        if let Item::Sub(s) = &mut self {
            s.search = true;
        }
        self
    }
    fn selectable(&self) -> bool {
        match self {
            Item::Action(a) => !a.disabled,
            Item::Sub(s) => !s.disabled,
            Item::Separator => false,
        }
    }
    fn label(&self) -> &str {
        match self {
            Item::Action(a) => &a.label,
            Item::Sub(s) => &s.label,
            Item::Separator => "",
        }
    }
}

pub enum Outcome {
    None,
    Close,
    /// Fila elegida: (id, arg).
    Pick(&'static str, u64),
}

struct Sub {
    parent: usize,
    query: String,
    sel: Option<usize>,
    scroll: f32,
    /// Intentos que quedan de dar el foco al buscador (el primer fotograma de un `Area` es de medida y no cuenta).
    focus: u8,
    /// Abierto con el teclado: no se cierra al salir el ratón.
    sticky: bool,
}

pub struct ContextMenu {
    /// Punto del clic (esquina superior izquierda del menú, salvo que no quepa).
    pub click: Pos2,
    pub items: Vec<Item>,
    /// Dato del que abre el menú (p. ej. el id de la pestaña).
    pub target: u64,
    opened: Instant,
    origin: Option<Pos2>,
    sel: Option<usize>,
    sub: Option<Sub>,
    /// Con el teclado en uso, el ratón parado no cambia la selección.
    keyboard: bool,
    init: bool,
}

struct Pal {
    bg: Color32,
    border: Color32,
    text: Color32,
    sel: Color32,
    danger: Color32,
    hr: Color32,
    shadow: Color32,
    input_border: Color32,
    input_focus: Color32,
}

fn pal(dark: bool) -> Pal {
    Pal {
        bg: if dark { Color32::from_rgb(0x11, 0x1b, 0x2b) } else { Color32::WHITE },
        border: if dark { rgba(255, 255, 255, 0.25) } else { rgba(0, 0, 0, 0.25) },
        text: if dark { Color32::WHITE } else { Color32::from_rgb(0x21, 0x0e, 0x1f) },
        sel: Color32::from_rgb(0x24, 0x97, 0xe9),
        danger: Color32::from_rgb(0xff, 0x4d, 0x4f),
        hr: rgba(0, 0, 0, 0.15),
        shadow: if dark { rgba(125, 125, 125, 0.25) } else { rgba(0, 0, 0, 0.12) },
        input_border: rgba(0, 0, 0, 0.15),
        input_focus: rgba(0, 0, 0, 0.4),
    }
}

fn row_h(it: &Item) -> f32 {
    match it {
        Item::Separator => HR_H,
        Item::Action(a) if a.icon.is_empty() => ROW_H_BARE,
        Item::Sub(_) | Item::Action(_) => ROW_H,
    }
}

fn label_w(ctx: &egui::Context, s: &str) -> f32 {
    text(ctx, s, uifont(FONT, 600), Color32::WHITE, LS, None).size().x
}

fn tag_w(ctx: &egui::Context, a: &Action) -> f32 {
    if a.tag.is_empty() && !a.tag_glyph {
        return 0.0;
    }
    let mut w = GAP + 7.0;
    if !a.tag.is_empty() {
        w += text(ctx, &a.tag, uifont(FONT * 0.85, 450), Color32::WHITE, FONT * 0.85 * 0.025, None).size().x;
    }
    if a.tag_glyph {
        w += if a.tag.is_empty() { 15.0 } else { 3.5 + 15.0 };
    }
    w
}

fn row_w(ctx: &egui::Context, it: &Item) -> f32 {
    match it {
        Item::Separator => 0.0,
        Item::Action(a) => PX + if a.icon.is_empty() { 0.0 } else { ICON + GAP } + label_w(ctx, &a.label).min(MAX_LABEL) + tag_w(ctx, a) + PX,
        Item::Sub(s) => PX + if s.icon.is_empty() { 0.0 } else { ICON + GAP } + label_w(ctx, &s.label) + GAP + ICON + PX,
    }
}

/// (ancho interior, alto del contenido) de una lista de filas.
fn measure(ctx: &egui::Context, items: &[&Item], min_inner: f32) -> (f32, f32) {
    let w = items.iter().map(|it| row_w(ctx, it)).fold(min_inner, f32::max);
    let h = items.iter().map(|it| row_h(it)).sum();
    (w, h)
}

/// Siguiente fila seleccionable desde `from` en el sentido `dir`, dando la vuelta (como `i0` de Surf).
fn step(items: &[&Item], from: Option<usize>, dir: i32) -> Option<usize> {
    let n = items.len() as i32;
    if n == 0 {
        return None;
    }
    let mut z = from.map(|f| f as i32).unwrap_or(-1) + dir;
    for _ in 0..n {
        if z < 0 {
            z = n - 1;
        }
        if z >= n {
            z = 0;
        }
        if items[z as usize].selectable() {
            return Some(z as usize);
        }
        z += dir;
    }
    from
}

/// Abre el submenú de la fila `k` (si lo es y no está ya abierto).
fn open_sub(items: &[Item], sub: &mut Option<Sub>, k: usize, sticky: bool) {
    if let Some(Item::Sub(m)) = items.get(k) {
        if m.disabled {
            return;
        }
        if sub.as_ref().map(|s| s.parent) != Some(k) {
            let refs: Vec<&Item> = m.items.iter().collect();
            *sub = Some(Sub { parent: k, query: String::new(), sel: step(&refs, None, 1), scroll: 0.0, focus: 4, sticky });
        } else if let Some(s) = sub {
            s.sticky |= sticky;
        }
    }
}

struct Rows {
    hovered: Option<usize>,
    clicked: Option<usize>,
    rects: Vec<Rect>,
}

/// Pinta las filas desde `origin` (esquina del contenido) y devuelve la interacción.
#[allow(clippy::too_many_arguments)]
fn rows(ui: &mut egui::Ui, icons: &mut Icons, pal: &Pal, items: &[&Item], origin: Pos2, inner_w: f32, sel: Option<usize>, clip: Rect, salt: &str) -> Rows {
    let p = ui.painter().with_clip_rect(clip);
    let ctx = ui.ctx().clone();
    let mut out = Rows { hovered: None, clicked: None, rects: Vec::with_capacity(items.len()) };
    let mut y = origin.y;
    for (k, it) in items.iter().enumerate() {
        let h = row_h(it);
        let row = Rect::from_min_size(pos2(origin.x, y), vec2(inner_w, h));
        y += h;
        out.rects.push(row);
        let (icon, label, danger, disabled, is_sub, action) = match it {
            Item::Separator => {
                let ly = row.top() + 3.5 + 0.5;
                p.line_segment([pos2(row.left() + HR_X, ly), pos2(row.right() - HR_X, ly)], Stroke::new(1.0, pal.hr));
                continue;
            }
            Item::Action(a) => (a.icon, a.label.as_str(), a.danger, a.disabled, false, Some(a)),
            Item::Sub(s) => (s.icon, s.label.as_str(), s.danger, s.disabled, true, None),
        };
        let vis = row.intersect(clip);
        if vis.is_positive() {
            let resp = ui.interact(vis, ui.scope_id().with((salt, k)), if disabled { Sense::hover() } else { Sense::click() });
            if resp.hovered() {
                out.hovered = Some(k);
                ui.ctx().set_cursor_icon(if disabled { egui::CursorIcon::NotAllowed } else if is_sub { egui::CursorIcon::Default } else { egui::CursorIcon::PointingHand });
            }
            if resp.clicked() {
                out.clicked = Some(k);
            }
        }
        let selected = sel == Some(k) && !disabled;
        if selected {
            rrect(&p, row, 6.0, if danger { pal.danger } else { pal.sel }, None);
        }
        let mut fg = if selected { Color32::WHITE } else { pal.text };
        if disabled {
            fg = fg.gamma_multiply(0.45);
        }
        let mut x = row.left() + PX;
        let cy = row.top() + if icon.is_empty() && !is_sub { PT + FONT / 2.0 } else { PT + 7.48 };
        if !icon.is_empty() {
            icons.paint(&p, icon, super::snap(Rect::from_min_size(pos2(x, cy - ICON / 2.0), vec2(ICON, ICON))), fg);
            x += ICON + GAP;
        }
        let g = text(&ctx, label, uifont(FONT, 600), fg, LS, if is_sub { None } else { Some(MAX_LABEL) });
        p.galley(pos2(x, cy - g.size().y / 2.0), g, fg);
        if is_sub {
            icons.paint(&p, "ctx-submenu-chevron", super::snap(Rect::from_min_size(pos2(row.right() - PX - ICON, cy - ICON / 2.0), vec2(ICON, ICON))), fg);
        } else if let Some(a) = action {
            if !a.tag.is_empty() || a.tag_glyph {
                // `.item-tag`: al 75 % salvo en la fila seleccionada.
                let tfg = if selected { fg } else { fg.gamma_multiply(0.75) };
                let mut rx = row.right() - PX;
                if a.tag_glyph {
                    icons.paint(&p, "ctx-shortcut-glyph", super::snap(Rect::from_min_size(pos2(rx - 15.0, cy - 7.5), vec2(15.0, 15.0))), tfg);
                    rx -= 15.0 + 3.5;
                }
                if !a.tag.is_empty() {
                    let tg = text(&ctx, &a.tag, uifont(FONT * 0.85, 450), tfg, FONT * 0.85 * 0.025, None);
                    p.galley(pos2(rx - tg.size().x, cy - tg.size().y / 2.0), tg, tfg);
                }
            }
        }
    }
    out
}

impl ContextMenu {
    pub fn new(click: Pos2, items: Vec<Item>) -> Self {
        Self { click, items, target: 0, opened: Instant::now(), origin: None, sel: None, sub: None, keyboard: false, init: false }
    }
    pub fn target(mut self, target: u64) -> Self {
        self.target = target;
        self
    }

    /// Pinta el menú (y su submenú) y devuelve lo elegido. `dismiss` = hubo un clic fuera.
    pub fn show(&mut self, ctx: &egui::Context, full: Rect, icons: &mut Icons, dark: bool, dismiss: bool, out: &mut Out) -> Outcome {
        let pal = pal(dark);
        let root: Vec<&Item> = self.items.iter().collect();
        let (inner_w, inner_h) = measure(ctx, &root, MIN_W - 2.0 * (PAD + BORDER));
        let size = vec2(inner_w + 2.0 * (PAD + BORDER), inner_h + 2.0 * (PAD + BORDER));
        // Colocación de Surf: si no cabe a la derecha/abajo del clic, se pasa al otro lado; después, dentro de la ventana.
        let origin = *self.origin.get_or_insert_with(|| {
            let mut o = self.click;
            if o.x + size.x > full.right() {
                o.x -= size.x;
            }
            if o.y + size.y > full.bottom() {
                o.y -= size.y;
            }
            pos2(o.x.clamp(full.left(), (full.right() - size.x).max(full.left())), o.y.clamp(full.top(), (full.bottom() - size.y).max(full.top())))
        });
        let bx = Rect::from_min_size(origin, size);
        // El clic que abre el menú sigue «vivo» en su primer fotograma: no debe contar como clic dentro del menú.
        let fresh = !self.init;
        if !self.init {
            // La primera fila útil viene seleccionada al abrir.
            self.init = true;
            self.sel = step(&root, None, 1);
        }
        let mut result = if dismiss { Outcome::Close } else { Outcome::None };

        // Submenú: filas filtradas por el buscador.
        let sub_items: Vec<Item> = match &self.sub {
            Some(s) => match self.items.get(s.parent) {
                Some(Item::Sub(m)) => {
                    let q = s.query.trim().to_lowercase();
                    m.items.iter().filter(|it| q.is_empty() || (!matches!(it, Item::Separator) && it.label().to_lowercase().contains(&q))).cloned().collect()
                }
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        let sub_refs: Vec<&Item> = sub_items.iter().collect();

        // Teclado: lo atiende el menú activo (el submenú si está abierto).
        let (up, down, enter, right, left, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::ArrowLeft),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if up || down || enter || right || left {
            self.keyboard = true;
        }
        if let Some(s) = &mut self.sub {
            if down {
                s.sel = step(&sub_refs, s.sel, 1);
            }
            if up {
                s.sel = step(&sub_refs, s.sel, -1);
            }
            if enter {
                if let Some(Item::Action(a)) = s.sel.and_then(|k| sub_refs.get(k)) {
                    if !a.disabled {
                        result = Outcome::Pick(a.id, a.arg);
                    }
                }
            }
            if left || esc {
                ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowLeft));
                self.sub = None;
            }
        } else {
            if down {
                self.sel = step(&root, self.sel, 1);
            }
            if up {
                self.sel = step(&root, self.sel, -1);
            }
            if let Some(k) = self.sel {
                match root.get(k) {
                    Some(Item::Action(a)) if enter && !a.disabled => result = Outcome::Pick(a.id, a.arg),
                    Some(Item::Sub(_)) if enter || right => open_sub(&self.items, &mut self.sub, k, true),
                    _ => {}
                }
            }
            if esc {
                result = Outcome::Close;
            }
        }

        // Entrada: `scale-in` 125 ms, de 0.5 a 1 con origen arriba a la izquierda, y opacidad 0 → 1.
        let t = (self.opened.elapsed().as_secs_f32() / ANIM).clamp(0.0, 1.0);
        let e = bezier(0.19, 1.0, 0.22, 1.0, t);
        let scale = 0.5 + 0.5 * e;
        if t < 1.0 {
            ctx.request_repaint();
        }
        let moved = ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
        let pointer = ctx.input(|i| i.pointer.latest_pos());

        let area_id = egui::Id::unique("surf-ctx-menu");
        let layer = egui::LayerId::new(egui::Order::Foreground, area_id);
        let mut sub_anchor: Option<Rect> = None;
        egui::Area::new(area_id).order(egui::Order::Foreground).fixed_pos(bx.min).constrain(false).fade_in(false).show(ctx, |ui| {
            ui.set_opacity(e);
            ui.allocate_rect(bx, Sense::click());
            let p = ui.painter().clone();
            rrect(&p, bx, RADIUS, pal.bg, Some((BORDER, pal.border)));
            let content = bx.shrink(PAD + BORDER);
            let r = rows(ui, icons, &pal, &root, content.min, inner_w, self.sel, bx, "r");
            if let (Some(k), true) = (r.hovered, moved) {
                // El ratón manda al moverse: selecciona la fila y abre (o cierra) el submenú.
                self.keyboard = false;
                if root[k].selectable() {
                    self.sel = Some(k);
                }
                match root[k] {
                    Item::Sub(_) => open_sub(&self.items, &mut self.sub, k, false),
                    _ => self.sub = None,
                }
            }
            let in_box = pointer.is_some_and(|q| bx.contains(q));
            if fresh {
            } else if let Some(k) = r.clicked {
                match root[k] {
                    Item::Action(a) => result = Outcome::Pick(a.id, a.arg),
                    Item::Sub(_) => open_sub(&self.items, &mut self.sub, k, true),
                    Item::Separator => {}
                }
            } else if in_box && ui.input(|i| i.pointer.secondary_clicked() || (i.pointer.any_click() && r.hovered.is_none())) {
                // Clic en el relleno o en un separador, o clic derecho: el `<dialog>` de Surf se cierra con cualquier clic.
                result = Outcome::Close;
            }
            if let Some(s) = &self.sub {
                sub_anchor = r.rects.get(s.parent).copied();
            }
        });
        let tf = egui::emath::TSTransform::new(origin.to_vec2() * (1.0 - scale), scale);
        ctx.set_transform_layer(layer, tf);
        let shown = Rect::from_min_size(origin, size * scale);
        out.overlays.push((shown, RADIUS * scale));
        out.modal.push(shown);
        out.shadows.push(Shadow { rect: shown, radius: RADIUS * scale, offset: vec2(0.0, 2.0), blur: 10.0, spread: 0.0, color: pal.shadow.gamma_multiply(e) });
        out.edges.push(crate::render::shadow::Edge { rect: shown, radius: RADIUS * scale, color: pal.bg.blend(pal.border).gamma_multiply(e), bottom: None });

        // Submenú: pegado a la derecha de su fila (3 px montado); a la izquierda si no cabe; sube si se sale por abajo.
        if let (Some(anchor), true) = (sub_anchor, self.sub.is_some()) {
            let has_search = matches!(self.items.get(self.sub.as_ref().map(|s| s.parent).unwrap_or(0)), Some(Item::Sub(m)) if m.search);
            let (mut sw, sh) = measure(ctx, &sub_refs, if has_search { SEARCH_MIN_W } else { 0.0 });
            if sub_refs.is_empty() {
                sw = sw.max(SEARCH_MIN_W);
            }
            let head = if has_search { SEARCH_H + SEARCH_GAP } else { 0.0 };
            let total_h = head + sh + 2.0 * (PAD + BORDER);
            let ssize = vec2(sw + 2.0 * (PAD + BORDER), total_h.min(SUB_MAX_H));
            let mut so = pos2(anchor.right() - 3.0, anchor.top());
            if so.x + ssize.x > full.right() {
                so.x = anchor.left() + 3.0 - ssize.x;
            }
            if so.y + ssize.y > full.bottom() {
                so.y = full.bottom() - ssize.y;
            }
            let sb = Rect::from_min_size(so, ssize);
            let max_scroll = (total_h - ssize.y).max(0.0);
            let mut pick: Option<(&'static str, u64)> = None;
            let mut close_sub = false;
            egui::Area::new(egui::Id::unique("surf-ctx-sub")).order(egui::Order::Foreground).fixed_pos(sb.min).constrain(false).fade_in(false).show(ctx, |ui| {
                ui.allocate_rect(sb, Sense::click());
                let p = ui.painter().clone();
                rrect(&p, sb, RADIUS, pal.bg, Some((BORDER, pal.border)));
                let Some(s) = &mut self.sub else { return };
                let clip = sb.shrink(BORDER);
                if pointer.is_some_and(|q| sb.contains(q)) {
                    s.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
                }
                // La fila elegida con el teclado queda a la vista.
                if let (true, Some(k)) = (up || down, s.sel) {
                    let top: f32 = head + sub_refs[..k].iter().map(|it| row_h(it)).sum::<f32>();
                    let bottom = top + row_h(sub_refs[k]);
                    let view = ssize.y - 2.0 * (PAD + BORDER);
                    if top < s.scroll {
                        s.scroll = top;
                    } else if bottom > s.scroll + view {
                        s.scroll = bottom - view;
                    }
                }
                s.scroll = s.scroll.clamp(0.0, max_scroll);
                let content = pos2(sb.left() + PAD + BORDER, sb.top() + PAD + BORDER - s.scroll);
                if has_search {
                    let ir = Rect::from_min_size(content, vec2(sw, SEARCH_H));
                    let pc = p.with_clip_rect(clip);
                    let ui2 = &mut ui.new_child(egui::UiBuilder::new().max_rect(ir.shrink2(vec2(7.0, 3.5))));
                    ui2.set_clip_rect(clip.intersect(ir));
                    let v = &mut ui2.style_mut().visuals;
                    v.override_text_color = Some(pal.text);
                    // egui pinta el marcador con `weak_text_color` (ignora el color del `RichText`).
                    v.weak_text_color = Some(Color32::from_rgb(156, 163, 175));
                    v.selection.bg_fill = rgba(36, 151, 233, 0.35);
                    v.selection.stroke = Stroke::new(1.0, pal.text);
                    let te = egui::TextEdit::singleline(&mut s.query)
                        .hint_text(egui::RichText::new(crate::i18n::en("Search...")).color(Color32::from_rgb(156, 163, 175)).font(uifont(11.34, 600)))
                        .font(uifont(11.34, 600))
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::ZERO)
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width(ir.width() - 14.0);
                    let tr = ui2.put(ir.shrink2(vec2(7.0, 3.5)), te);
                    if s.focus > 0 {
                        s.focus = if tr.has_focus() { 0 } else { s.focus - 1 };
                        tr.request_focus();
                    }
                    if tr.changed() {
                        s.sel = None;
                        s.scroll = 0.0;
                    }
                    rrect(&pc, ir, 6.0, Color32::TRANSPARENT, Some((1.0, if ui.memory(|m| m.has_focus(tr.id)) { pal.input_focus } else { pal.input_border })));
                }
                let r = rows(ui, icons, &pal, &sub_refs, pos2(content.x, content.y + head), sw, s.sel, clip, "s");
                if let Some(k) = r.hovered {
                    if moved && sub_refs[k].selectable() {
                        s.sel = Some(k);
                    }
                }
                if let Some(k) = r.clicked {
                    if let Item::Action(a) = sub_refs[k] {
                        pick = Some((a.id, a.arg));
                    }
                } else if ui.input(|i| i.pointer.any_click()) && pointer.is_some_and(|q| sb.contains(q)) && r.hovered.is_none() && !(has_search && pointer.is_some_and(|q| q.y < sb.top() + PAD + BORDER + SEARCH_H)) {
                    close_sub = true;
                }
                // Tras filtrar, la primera fila útil queda seleccionada.
                if s.sel.is_none() {
                    s.sel = step(&sub_refs, None, 1);
                }
                // Abierto con el ratón: se cierra al salir de la fila y del submenú (en Surf es `:hover` de CSS).
                if !s.sticky && moved && !pointer.is_some_and(|q| sb.contains(q) || anchor.contains(q)) {
                    close_sub = true;
                }
            });
            out.overlays.push((sb, RADIUS));
            out.modal.push(sb);
            out.shadows.push(Shadow { rect: sb, radius: RADIUS, offset: vec2(0.0, 2.0), blur: 10.0, spread: 0.0, color: pal.shadow });
            out.edges.push(crate::render::shadow::Edge { rect: sb, radius: RADIUS, color: pal.bg.blend(pal.border), bottom: None });
            if let Some((id, arg)) = pick {
                result = Outcome::Pick(id, arg);
            }
            if close_sub && matches!(result, Outcome::None) {
                self.sub = None;
            }
        }
        result
    }
}
