//! Menú desplegable de Surf (spec/10-menus-tooltips.md § B): caja blanca de 196 px con flecha, debajo de su botón.
//! Lo usan el selector de contexto, el menú ⋮ de las notas y el selector de notas. Partes opcionales: buscador
//! arriba, lista con fila resaltada (ratón o teclado) y pie con acciones.
// Parte de esta API todavía no tiene quien la llame (menú ⋮ de notas, selector de notas, avisos de otras piezas).
#![allow(dead_code)]
use std::time::Instant;

use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Shape, Stroke};

use super::context_menu::Outcome;
use super::{arrow_tri, overlay_polygon, rgba, rrect, snap, text, Out, Shadow};
use crate::icons::Icons;
use crate::theme::ui as uifont;

pub const WIDTH: f32 = 196.2;
const BORDER: f32 = 1.0;
const RADIUS: f32 = 10.5;
const PAD: f32 = 3.5;
const ROW_H: f32 = 28.0;
const ROW_RADIUS: f32 = 7.0;
const ROW_PX: f32 = 7.0;
const GAP: f32 = 7.0;
const ICON_BOX: f32 = 17.5;
const FONT: f32 = 13.3;
const DESC_H: f32 = 15.75;
const SEP_H: f32 = 8.0;
const INPUT_H: f32 = 28.9;
/// `sideOffset` 8 + media flecha: la caja empieza 12 px por debajo del botón.
const SIDE_OFFSET: f32 = 12.0;
const MARGIN: f32 = 8.0;
const MAX_LIST_H: f32 = 400.0;
const ANIM: f32 = 0.15;
/// Pie del selector de contexto: borde 1 + relleno 1.75, y dentro `.switcher-actions` (borde 1 + relleno 2.1).
const FOOT_PAD: f32 = 1.75;
const SW_PAD: f32 = 2.1;
const SW_BTN_H: f32 = 25.4;
const SW_GEAR_W: f32 = 32.0;

/// Dibujo a la izquierda de una fila.
pub enum Glyph {
    None,
    /// Emoji del contexto (15.4 px).
    Emoji(String),
    /// Icono SVG de 14 px.
    Icon(&'static str),
    /// Contexto sin emoji: la bola con sus dos colores (icono por defecto de Surf).
    Ball(Color32, Color32),
}

pub struct Entry {
    pub id: &'static str,
    pub arg: u64,
    pub glyph: Glyph,
    pub label: String,
    /// Segunda línea pequeña (10.5 px, opacidad .75).
    pub description: String,
    /// Texto pequeño a la derecha, en la misma línea (antigüedad de una nota en el selector de notas, volcado 06f).
    pub side: String,
    /// Elemento actual: texto azul cielo.
    pub active: bool,
    pub danger: bool,
    pub disabled: bool,
}

impl Entry {
    pub fn new(id: &'static str, glyph: Glyph, label: impl Into<String>) -> Self {
        Self { id, arg: 0, glyph, label: label.into(), description: String::new(), side: String::new(), active: false, danger: false, disabled: false }
    }
    pub fn arg(mut self, arg: u64) -> Self {
        self.arg = arg;
        self
    }
    pub fn active(mut self, on: bool) -> Self {
        self.active = on;
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn disabled(mut self, on: bool) -> Self {
        self.disabled = on;
        self
    }
    pub fn description(mut self, s: impl Into<String>) -> Self {
        self.description = s.into();
        self
    }
    pub fn side(mut self, s: impl Into<String>) -> Self {
        self.side = s.into();
        self
    }
}

pub enum Row {
    Entry(Entry),
    Separator,
}

/// Pie del menú.
pub enum Footer {
    None,
    /// Una fila normal separada por una línea (selector de notas: «Nueva nota»).
    Row(Entry),
    /// Selector de contexto: botón con «+» y texto, más el engranaje (`.switcher-actions`).
    Switcher { id: &'static str, label: &'static str, gear: &'static str },
}

pub struct Dropdown {
    anchor: Rect,
    rows: Vec<Row>,
    search: Option<&'static str>,
    /// Búsqueda «manual» (selector de notas): el dueño cambia las filas según `query()`; aquí no se filtra.
    manual: bool,
    footer: Footer,
    pub target: u64,
    query: String,
    /// Fila resaltada (índice dentro de las visibles).
    hl: Option<usize>,
    scroll: f32,
    opened: Instant,
    init: bool,
    focus_tries: u8,
    /// Clic derecho en una fila: (id, arg, posición). Lo recoge el dueño con `take_secondary` (prompts del chat:
    /// Editar / Borrar, como Surf).
    secondary: Option<(&'static str, u64, egui::Pos2)>,
}

struct Pal {
    bg: Color32,
    border: Color32,
    input_bg: Color32,
    input_text: Color32,
    text: Color32,
    hl: Color32,
    active: Color32,
    danger: Color32,
    sep: Color32,
    strong: Color32,
}

fn pal(dark: bool) -> Pal {
    if dark {
        // Variantes `dark:` de Tailwind de la hoja de Surf (gris 800/700/900, cielo 400).
        Pal {
            bg: Color32::from_rgb(31, 41, 55),
            border: Color32::from_rgb(55, 65, 81),
            input_bg: Color32::from_rgb(17, 24, 39),
            input_text: Color32::from_rgb(243, 244, 246),
            text: Color32::from_rgb(243, 244, 246),
            hl: Color32::from_rgb(55, 65, 81),
            active: Color32::from_rgb(56, 189, 248),
            danger: Color32::from_rgb(248, 113, 113),
            sep: Color32::from_rgb(55, 65, 81),
            strong: Color32::WHITE,
        }
    } else {
        Pal {
            bg: Color32::WHITE,
            border: Color32::from_rgb(229, 231, 235),
            input_bg: Color32::from_rgb(243, 244, 246),
            input_text: Color32::from_rgb(31, 41, 55),
            text: Color32::from_rgb(31, 41, 55),
            hl: Color32::from_rgb(229, 231, 235),
            active: Color32::from_rgb(2, 132, 199),
            danger: Color32::from_rgb(220, 38, 38),
            sep: Color32::from_rgb(243, 244, 246),
            strong: Color32::BLACK,
        }
    }
}

/// Como el ajuste a píxel de Chromium: cada borde de la caja va al píxel más cercano.
fn snap_edges(r: Rect) -> Rect {
    Rect::from_min_max(pos2(r.left().round(), r.top().round()), pos2(r.right().round(), r.bottom().round()))
}

fn row_h(r: &Row) -> f32 {
    match r {
        Row::Separator => SEP_H,
        Row::Entry(e) if !e.description.is_empty() => ROW_H + DESC_H,
        Row::Entry(_) => ROW_H,
    }
}

impl Dropdown {
    /// `anchor` = caja del botón que lo abre.
    pub fn new(anchor: Rect, rows: Vec<Row>) -> Self {
        Self { anchor, rows, search: None, manual: false, footer: Footer::None, target: 0, query: String::new(), hl: None, scroll: 0.0, opened: Instant::now(), init: false, focus_tries: 4, secondary: None }
    }
    /// Clic derecho pendiente en una fila.
    pub fn take_secondary(&mut self) -> Option<(&'static str, u64, egui::Pos2)> {
        self.secondary.take()
    }
    /// Añade el buscador con su texto de ayuda.
    pub fn search(mut self, placeholder: &'static str) -> Self {
        self.search = Some(placeholder);
        self
    }
    /// El buscador no filtra por nombre: quien abre el menú repone las filas con `set_rows` al cambiar `query()`.
    pub fn manual_search(mut self) -> Self {
        self.manual = true;
        self
    }
    /// Texto del buscador.
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        self.rows = rows;
        self.hl = None;
        self.scroll = 0.0;
    }
    pub fn footer(mut self, footer: Footer) -> Self {
        self.footer = footer;
        self
    }
    pub fn target(mut self, target: u64) -> Self {
        self.target = target;
        self
    }

    pub fn show(&mut self, ctx: &egui::Context, full: Rect, icons: &mut Icons, dark: bool, dismiss: bool, out: &mut Out) -> Outcome {
        let pal = pal(dark);
        let fresh = !self.init;
        self.init = true;

        // Filas visibles: con texto en el buscador solo las que lo contienen (y sin separadores).
        let q = self.query.trim().to_lowercase();
        let vis: Vec<&Row> = self.rows.iter().filter(|r| self.manual || q.is_empty() || matches!(r, Row::Entry(e) if e.label.to_lowercase().contains(&q))).collect();
        let selectable = |k: usize| matches!(vis.get(k), Some(Row::Entry(e)) if !e.disabled);
        if self.hl.is_some_and(|k| !selectable(k)) {
            self.hl = None;
        }

        // Medidas.
        let head_h = if self.search.is_some() { 2.0 * PAD + INPUT_H } else { 0.0 };
        let rows_h: f32 = vis.iter().map(|r| row_h(r)).sum();
        let list_h = (rows_h + 2.0 * PAD).min(MAX_LIST_H);
        let foot_h = match self.footer {
            Footer::None => 0.0,
            Footer::Row(_) => BORDER + 2.0 * FOOT_PAD + ROW_H,
            Footer::Switcher { .. } => BORDER + 2.0 * FOOT_PAD + BORDER + 2.0 * SW_PAD + SW_BTN_H,
        };
        let size = vec2(WIDTH, 2.0 * BORDER + head_h + list_h + foot_h);

        // Colocación: centrado bajo el botón, a 8 px como poco de los bordes; encima si no cabe debajo.
        let x = (self.anchor.center().x - size.x / 2.0).clamp(full.left() + MARGIN, (full.right() - MARGIN - size.x).max(full.left() + MARGIN));
        let below = self.anchor.bottom() + SIDE_OFFSET;
        let up = below + size.y > full.bottom() - MARGIN && self.anchor.top() - SIDE_OFFSET - size.y >= full.top() + MARGIN;
        let y = if up { self.anchor.top() - SIDE_OFFSET - size.y } else { below };
        let bx = snap_edges(Rect::from_min_size(pos2(x, y), size));
        let ax = self.anchor.center().x.clamp(bx.left() + RADIUS + 6.0, bx.right() - RADIUS - 6.0);
        let tri = arrow_tri(pos2(ax, if up { bx.bottom() } else { bx.top() }), 8.0, !up);

        // Teclado.
        let (k_up, k_down, k_enter, k_esc) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        let mut result = if dismiss || k_esc { Outcome::Close } else { Outcome::None };
        let n = vis.len();
        if (k_up || k_down) && n > 0 {
            let dir: isize = if k_down { 1 } else { -1 };
            let mut k = match self.hl {
                Some(k) => k as isize,
                None => if k_down { -1 } else { n as isize },
            };
            for _ in 0..n {
                k = (k + dir).rem_euclid(n as isize);
                if selectable(k as usize) {
                    self.hl = Some(k as usize);
                    break;
                }
            }
        }
        if k_enter {
            // Intro elige la fila resaltada; con el buscador filtrando, la única (o primera) que queda.
            let k = self.hl.or_else(|| if !q.is_empty() { (0..n).find(|k| selectable(*k)) } else { None });
            if let Some(Row::Entry(e)) = k.and_then(|k| vis.get(k)) {
                result = Outcome::Pick(e.id, e.arg);
            }
        }

        // Entrada (flyAndScale): 150 ms, baja 8 px, escala .95 → 1 y opacidad 0 → 1.
        let t = (self.opened.elapsed().as_secs_f32() / ANIM).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - t).powi(3);
        if t < 1.0 {
            ctx.request_repaint();
        }
        let moved = ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
        let pointer = ctx.input(|i| i.pointer.latest_pos());
        let union = bx.union(Rect::from_min_max(pos2(tri[1].x, tri[0].y.min(tri[1].y)), pos2(tri[2].x, tri[0].y.max(tri[2].y))));

        let id = egui::Id::unique("surf-dropdown");
        let mut query = std::mem::take(&mut self.query);
        let mut hl = self.hl;
        let mut scroll = self.scroll;
        let mut changed = false;
        egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(union.min).constrain(false).fade_in(false).show(ctx, |ui| {
            ui.set_opacity(e);
            ui.allocate_rect(union, Sense::click());
            let p = ui.painter().clone();
            rrect(&p, bx, RADIUS, pal.bg, Some((BORDER, pal.border)));
            // La flecha es un rombo del color del fondo, sin borde, pintado sobre el borde de la caja.
            p.add(Shape::convex_polygon(tri.to_vec(), pal.bg, Stroke::NONE));
            let inner = bx.shrink(BORDER);
            let mut y = inner.top();

            // Buscador.
            if let Some(hint) = self.search {
                let ir = snap_edges(Rect::from_min_size(pos2(inner.left() + PAD, y + PAD), vec2(inner.width() - 2.0 * PAD, INPUT_H)));
                rrect(&p, ir, 7.0, pal.input_bg, Some((1.0, pal.border)));
                let tr_rect = ir.shrink2(vec2(8.0, 4.5));
                let ui2 = &mut ui.new_child(egui::UiBuilder::new().max_rect(tr_rect));
                ui2.set_clip_rect(ir.shrink(1.0));
                let v = &mut ui2.style_mut().visuals;
                v.override_text_color = Some(pal.input_text);
                // egui pinta el marcador con `weak_text_color` (ignora el color del `RichText`).
                v.weak_text_color = Some(Color32::from_rgb(156, 163, 175));
                v.selection.bg_fill = rgba(2, 132, 199, 0.3);
                v.selection.stroke = Stroke::new(1.0, pal.input_text);
                let te = egui::TextEdit::singleline(&mut query)
                    .hint_text(egui::RichText::new(hint).color(Color32::from_rgb(156, 163, 175)).font(uifont(FONT, 450)))
                    .font(uifont(FONT, 450))
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .align(Align2::LEFT_CENTER)
                    .desired_width(tr_rect.width());
                let tr = ui2.put(tr_rect, te);
                // El foco se pide hasta que agarra: el primer fotograma de un `Area` es de medida y no cuenta.
                if self.focus_tries > 0 {
                    self.focus_tries -= 1;
                    if tr.has_focus() {
                        self.focus_tries = 0;
                    } else {
                        tr.request_focus();
                    }
                }
                if tr.changed() {
                    changed = true;
                }
                // `:focus` de CSS no depende de que la ventana esté activa: se mira el foco de egui, no el del sistema.
                if ui.memory(|m| m.has_focus(tr.id)) {
                    // `outline: 1px solid` por fuera del borde.
                    rrect(&p, ir.expand(1.0), 8.0, Color32::TRANSPARENT, Some((1.0, Color32::from_rgb(3, 105, 161))));
                }
                y += head_h;
            }

            // Lista.
            let list = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), list_h));
            let max_scroll = (rows_h + 2.0 * PAD - list_h).max(0.0);
            if pointer.is_some_and(|q| list.contains(q)) {
                scroll -= ui.input(|i| i.smooth_scroll_delta.y);
            }
            if let (true, Some(k)) = (k_up || k_down, hl) {
                let top: f32 = vis[..k].iter().map(|r| row_h(r)).sum();
                let bottom = top + row_h(vis[k]);
                let view = list_h - 2.0 * PAD;
                if top < scroll {
                    scroll = top;
                } else if bottom > scroll + view {
                    scroll = bottom - view;
                }
            }
            scroll = scroll.clamp(0.0, max_scroll);
            let pl = p.with_clip_rect(list);
            let mut ry = list.top() + PAD - scroll;
            for (k, r) in vis.iter().enumerate() {
                let h = row_h(r);
                let row = Rect::from_min_size(pos2(list.left() + PAD, ry), vec2(list.width() - 2.0 * PAD, h));
                ry += h;
                let en = match r {
                    Row::Separator => {
                        let ly = (row.top() + 3.5).round() + 0.5;
                        pl.line_segment([pos2(list.left(), ly), pos2(list.right(), ly)], Stroke::new(1.0, pal.sep));
                        continue;
                    }
                    Row::Entry(en) => en,
                };
                let shown = row.intersect(list);
                if shown.is_positive() {
                    let resp = ui.interact(shown, ui.scope_id().with(("dd-row", k)), if en.disabled { Sense::hover() } else { Sense::click() });
                    if resp.hovered() && !en.disabled {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        if moved {
                            hl = Some(k);
                        }
                    }
                    if resp.clicked() && !fresh {
                        result = Outcome::Pick(en.id, en.arg);
                    }
                    if resp.secondary_clicked() && !fresh {
                        self.secondary = resp.interact_pointer_pos().map(|p| (en.id, en.arg, p));
                    }
                }
                if hl == Some(k) {
                    rrect(&pl, snap_edges(row), ROW_RADIUS, pal.hl, None);
                }
                let mut fg = if en.danger { pal.danger } else if en.active { pal.active } else { pal.text };
                if en.disabled {
                    fg = fg.gamma_multiply(0.5);
                }
                let cy = row.top() + ROW_H / 2.0;
                let mut x = row.left() + ROW_PX;
                match &en.glyph {
                    Glyph::None => {}
                    Glyph::Emoji(s) => {
                        // Emoji en color (epaint con `color_fonts`): el color del texto solo aporta la opacidad.
                        pl.text(pos2(x + ICON_BOX / 2.0, cy), Align2::CENTER_CENTER, s, uifont(15.4, 400), pal.text);
                        x += ICON_BOX + GAP;
                    }
                    Glyph::Icon(name) => {
                        icons.paint(&pl, name, snap(Rect::from_center_size(pos2(x + ICON_BOX / 2.0, cy), vec2(14.0, 14.0))), fg);
                        x += ICON_BOX + GAP;
                    }
                    Glyph::Ball(a, b) => {
                        super::paint_ball(&pl, Rect::from_center_size(pos2(x + ICON_BOX / 2.0, cy), vec2(15.4, 15.4)), *a, *b);
                        x += ICON_BOX + GAP;
                    }
                }
                let mut right = row.right() - ROW_PX;
                if !en.side.is_empty() {
                    let dc = fg.gamma_multiply(0.75);
                    let g = text(ui.ctx(), &en.side, uifont(10.5, 400), dc, 0.0, None);
                    right -= g.size().x;
                    pl.galley(pos2(right, cy - g.size().y / 2.0), g, dc);
                    right -= GAP;
                }
                let g = text(ui.ctx(), &en.label, uifont(FONT, 400), fg, 0.0, Some(right - x));
                pl.galley(pos2(x, cy - g.size().y / 2.0), g, fg);
                if !en.description.is_empty() {
                    let dc = fg.gamma_multiply(0.75);
                    let g = text(ui.ctx(), &en.description, uifont(10.5, 400), dc, 0.0, Some(row.right() - ROW_PX - x));
                    pl.galley(pos2(x, row.top() + ROW_H - 3.5), g, dc);
                }
            }
            y += list_h;

            // Pie.
            let hover_bg = rgba(2, 132, 199, 0.1);
            let hover_fg = Color32::from_rgb(2, 132, 199);
            match &self.footer {
                Footer::None => {}
                Footer::Row(en) => {
                    let ly = y.round() + 0.5;
                    p.line_segment([pos2(inner.left(), ly), pos2(inner.right(), ly)], Stroke::new(1.0, pal.border));
                    let row = Rect::from_min_size(pos2(inner.left() + FOOT_PAD, y + BORDER + FOOT_PAD), vec2(inner.width() - 2.0 * FOOT_PAD, ROW_H));
                    let resp = ui.interact(row, ui.scope_id().with("dd-foot"), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        rrect(&p, snap_edges(row), ROW_RADIUS, pal.hl, None);
                    }
                    if resp.clicked() && !fresh {
                        result = Outcome::Pick(en.id, en.arg);
                    }
                    let mut x = row.left() + ROW_PX;
                    if let Glyph::Icon(name) = &en.glyph {
                        icons.paint(&p, name, snap(Rect::from_center_size(pos2(x + ICON_BOX / 2.0, row.center().y), vec2(14.0, 14.0))), pal.text);
                        x += ICON_BOX + GAP;
                    }
                    let g = text(ui.ctx(), &en.label, uifont(FONT, 400), pal.text, 0.0, Some(row.right() - ROW_PX - x));
                    p.galley(pos2(x, row.center().y - g.size().y / 2.0), g, pal.text);
                }
                Footer::Switcher { id: new_id, label, gear } => {
                    let ly = y.round() + 0.5;
                    p.line_segment([pos2(inner.left(), ly), pos2(inner.right(), ly)], Stroke::new(1.0, pal.border));
                    let sw = Rect::from_min_max(pos2(inner.left() + FOOT_PAD, y + BORDER + FOOT_PAD), pos2(inner.right() - FOOT_PAD, inner.bottom() - FOOT_PAD));
                    let ly = sw.top().round() + 0.5;
                    p.line_segment([pos2(sw.left(), ly), pos2(sw.right(), ly)], Stroke::new(1.0, rgba(88, 104, 132, 0.376)));
                    let top = sw.top() + BORDER + SW_PAD;
                    let gear_r = Rect::from_min_size(pos2(sw.right() - SW_PAD - SW_GEAR_W, top), vec2(SW_GEAR_W, SW_BTN_H));
                    let new_r = Rect::from_min_max(pos2(sw.left() + SW_PAD, top), pos2(gear_r.left() - 3.5, top + SW_BTN_H));
                    for (r, salt, pick) in [(new_r, "dd-new", *new_id), (gear_r, "dd-gear", *gear)] {
                        let resp = ui.interact(r, ui.scope_id().with(salt), Sense::click());
                        let over = resp.hovered();
                        let fg = if over { hover_fg } else { pal.strong };
                        if over {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            rrect(&p, r, 6.0, hover_bg, None);
                        }
                        if resp.clicked() && !fresh {
                            result = Outcome::Pick(pick, 0);
                        }
                        if salt == "dd-new" {
                            let ic = snap(Rect::from_min_size(pos2(r.left() + 7.0, r.center().y - 9.0), vec2(18.0, 18.0)));
                            icons.paint(&p, "ctx-plus", ic, fg);
                            let g = text(ui.ctx(), label, uifont(12.25, 600), fg, 0.0, Some(r.right() - 7.0 - (r.left() + 7.0 + 18.0 + 3.5)));
                            p.galley(pos2(r.left() + 7.0 + 18.0 + 3.5, r.center().y - g.size().y / 2.0), g, fg);
                        } else {
                            icons.paint(&p, "context-switcher-action", snap(Rect::from_center_size(r.center(), vec2(18.0, 18.0))), fg);
                        }
                    }
                }
            }
        });
        self.query = query;
        self.hl = hl;
        self.scroll = scroll;
        if changed {
            self.hl = None;
            self.scroll = 0.0;
        }

        let c = bx.center();
        let scale = 0.95 + 0.05 * e;
        let dy = if up { 8.0 } else { -8.0 } * (1.0 - e);
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Foreground, id), egui::emath::TSTransform::new(vec2(c.x * (1.0 - scale), c.y * (1.0 - scale) + dy), scale));
        out.modal.push(bx);
        if t >= 1.0 {
            out.overlays.push((bx, RADIUS));
            out.edges.push(crate::render::shadow::Edge { rect: bx, radius: RADIUS, color: pal.bg.blend(pal.border), bottom: None });
            overlay_polygon(&mut out.overlays, &tri);
        } else {
            // Durante la entrada la caja se mueve: el hueco cubre el recorrido.
            out.overlays.push((bx.expand(8.0), RADIUS));
        }
        out.shadows.push(Shadow { rect: bx, radius: RADIUS, offset: vec2(0.0, 20.0), blur: 25.0, spread: -5.0, color: rgba(0, 0, 0, 0.1 * e) });
        out.shadows.push(Shadow { rect: bx, radius: RADIUS, offset: vec2(0.0, 8.0), blur: 10.0, spread: -6.0, color: rgba(0, 0, 0, 0.1 * e) });
        result
    }
}
