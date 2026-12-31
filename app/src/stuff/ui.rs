//! El cajón de «Mis cosas» (spec 07): telón, columna de contextos, barra, cabecera, rejilla de tarjetas, historial,
//! detalles, menús (kit), diálogos y arrastre. Medidas del volcado 07a con el cajón en (280, 115.8, 2000×1294.2).
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Key, Pos2, Rect, Sense, Stroke};
use surf_store::{KindFilter, Order, SortBy};

use super::card::{self, Look};
use super::data;
use super::{Confirm, Drag, Edit, EditTarget, Item, Layout, View};
use crate::desktop::card::{Pen, Xf};
use crate::desktop::dialog::{Confirm as Dialog, DialogOutcome};
use crate::desktop::media::Media;
use crate::desktop::source::CardKind;
use crate::i18n::tr;
use crate::kit::context_menu::{ContextMenu, Item as MItem};
use crate::kit::dropdown::{Dropdown, Entry as DEntry, Glyph, Row};
use crate::kit::tooltip::Kind as TipKind;
use crate::theme;
use crate::App;

const SIDE_W: f32 = 256.0;
const NAV_H: f32 = 56.0;
const HEADER_H: f32 = 185.5;
const BLUE: Color32 = Color32::from_rgb(36, 69, 129);
const NAV_FG: Color32 = Color32::from_rgb(3, 24, 74);
const GRID_BG: Color32 = Color32::from_rgb(247, 249, 251);
const DETAILS_W: f32 = 380.0;

/// Colores del cajón según el tema.
#[derive(Clone, Copy)]
struct Pal {
    dark: bool,
    /// Tema de cristal: el fondo de la caja es el cristal (`backdrop`) y todo lo de dentro, translúcido.
    glass: bool,
    panel: Color32,
    side: Color32,
    grid: Color32,
    fg: Color32,
    blue: Color32,
    sel: Color32,
    hover: Color32,
    /// «Fijados» y «Nuevo contexto».
    muted: Color32,
    accent: Color32,
    /// Fondo de los detalles y del campo de edición en línea.
    solid: Color32,
    /// Barra pegajosa de arriba cuando se ha bajado (se multiplica por su opacidad).
    nav: Color32,
}

impl Pal {
    fn new(tk: &crate::colors::Tokens) -> Self {
        if tk.glass {
            // Cristal: texto del tema y capas translúcidas encima del cristal. «Cristal 1» es oscuro aunque el modo
            // sea claro: manda la claridad del texto del tema.
            let dark = tk.fg.r() as u32 + tk.fg.g() as u32 + tk.fg.b() as u32 > 384;
            let (w, b) = (Color32::from_white_alpha, Color32::from_black_alpha);
            let lay = |a: f32| if dark { b((a * 255.0) as u8) } else { w((a * 255.0) as u8) };
            let hl = |a: f32| w((a * 255.0) as u8);
            let fg = tk.fg;
            Pal {
                dark,
                glass: true,
                panel: Color32::TRANSPARENT,
                side: lay(if dark { 0.14 } else { 0.22 }),
                grid: lay(if dark { 0.10 } else { 0.16 }),
                fg,
                blue: fg,
                sel: hl(if dark { 0.16 } else { 0.55 }),
                hover: hl(if dark { 0.09 } else { 0.32 }),
                muted: fg.gamma_multiply(0.7),
                accent: fg,
                solid: tk.g_bg2,
                nav: tk.g_bg2,
            }
        } else if tk.dark {
            let fg = Color32::from_rgb(243, 244, 246);
            Pal { dark: true, glass: false, panel: Color32::from_rgb(17, 24, 39), side: Color32::from_rgba_unmultiplied(17, 24, 39, 242), grid: Color32::from_rgb(17, 24, 39), fg, blue: fg, sel: Color32::from_rgb(55, 65, 81), hover: Color32::from_rgb(75, 85, 99), muted: Color32::from_rgb(209, 213, 219), accent: Color32::from_rgb(147, 197, 253), solid: Color32::from_rgb(31, 41, 55), nav: Color32::from_rgb(17, 24, 39) }
        } else {
            Pal { dark: false, glass: false, panel: Color32::WHITE, side: Color32::from_rgba_unmultiplied(255, 255, 255, 242), grid: GRID_BG, fg: NAV_FG, blue: BLUE, sel: Color32::from_rgb(224, 242, 254), hover: Color32::from_rgb(240, 249, 255), muted: Color32::from_rgb(50, 79, 134), accent: Color32::from_rgb(52, 108, 181), solid: Color32::WHITE, nav: GRID_BG }
        }
    }
}

fn text(p: &egui::Painter, pos: Pos2, align: Align2, s: &str, font: egui::FontId, color: Color32, max_w: f32) -> Rect {
    let g = crate::kit::text(p.ctx(), s, font, color, 0.0, Some(max_w));
    let r = align.anchor_size(pos, g.size());
    p.galley(r.min, g, color);
    r
}

impl App {
    pub(crate) fn stuff_toggle(&mut self) {
        if self.stuff.open {
            self.stuff_close();
        } else {
            self.stuff_open(None);
        }
    }

    /// Abre el cajón (en una vista concreta si se da). El teclado pasa a la ventana: la página queda tapada.
    pub(crate) fn stuff_open(&mut self, view: Option<View>) {
        self.close_bar();
        if let Some(v) = view {
            self.stuff.set_view(v);
        }
        if !self.stuff.open {
            // Reabierto mientras se cerraba: la foto de la página sigue valiendo.
            let reopening = self.stuff.closing.is_some() && self.stuff.shot.sharp.is_some();
            self.stuff.open = true;
            self.stuff.opened_at = Some(Instant::now());
            self.stuff.closing = None;
            self.stuff.changed();
            // La página se queda a la vista detrás del telón: primero su foto (el cajón espera a que llegue).
            if !reopening {
                self.stuff_shot_request();
            }
        }
        if let Some(h) = self.main_hwnd {
            unsafe {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(h));
            }
        }
        self.placed = None;
    }

    pub(crate) fn stuff_close(&mut self) {
        if self.stuff.open {
            self.stuff.open = false;
            self.stuff.closing = Some(Instant::now());
            self.stuff.edit = None;
            self.stuff.search_open = false;
            self.stuff.drag = None;
            self.placed = None;
            if let Some(w) = self.active_web().filter(|_| !self.desk.visible()) {
                w.focus();
            }
        }
    }

    /// Caja del cajón: centrado, anclado a 28 px del borde inferior, 90 % del alto (máx. alto − 72), ancho
    /// `min(95vw, 2000)`, mínimo 905.6 × 377.
    fn stuff_rect(&self, full: Rect) -> Rect {
        let max_h = (full.height() - 72.0).max(200.0);
        let def = vec2((full.width() * 0.95).min(2000.0), full.height() * 0.9);
        let s = self.stuff.size.unwrap_or(def);
        let w = s.x.clamp(905.625f32.min(full.width() - 20.0), (full.width() * 0.95).min(2000.0).max(300.0));
        let h = s.y.clamp(377.34f32.min(max_h), max_h);
        Rect::from_min_size(pos2(full.center().x - w / 2.0, full.bottom() - 28.0 - h), vec2(w, h))
    }

    /// Pinta Mis cosas (si está abierto) y su diálogo de confirmación. `web` = caja de la página. Llamar después de
    /// `self.overlays.clear()`.
    pub(crate) fn stuff_show(&mut self, ctx: &egui::Context, full: Rect, web: Rect) {
        self.stuff_frame(ctx);
        self.stuff_import_poll();
        self.stuff_stack_drag_update(ctx);
        self.stuff_shot_poll(ctx, web);
        if self.stuff.open && self.stuff.shot.waiting() {
            // Esperando la foto de la página (unas decenas de ms): la página sigue como estaba y la animación de
            // entrada empieza cuando llega.
            self.stuff.opened_at = Some(Instant::now());
            return;
        }
        let dialog_open = self.stuff.confirm.is_some();
        let anim = self.stuff.opened_at.map(|t| (t.elapsed().as_secs_f32() / 0.175).min(1.0)).unwrap_or(1.0);
        let closing = self.stuff.closing.map(|t| t.elapsed().as_secs_f32() / 0.175).filter(|t| *t < 1.0);
        if closing.is_none() {
            self.stuff.closing = None;
            if !self.stuff.open && self.stuff.shot.sharp.is_some() {
                self.stuff.shot.clear();
            }
        }
        if self.stuff.open || closing.is_some() {
            // El telón tapa también la página (y el bloc de notas): hueco de toda la ventana. La página se sigue
            // viendo en su foto (`backdrop`).
            self.overlays.push((full, 0.0));
            let k = if self.stuff.open { crate::kit::bezier(0.165, 0.84, 0.44, 1.0, anim) } else { 1.0 - crate::kit::bezier(0.165, 0.84, 0.44, 1.0, closing.unwrap_or(1.0)) };
            if k < 1.0 {
                ctx.request_repaint();
            }
            egui::Area::new(egui::Id::unique("stuff-drawer")).order(egui::Order::Foreground).fixed_pos(full.min).interactable(true).show(ctx, |ui| {
                ui.set_clip_rect(full);
                self.stuff_paint(ui, full, web, k);
            });
        } else if dialog_open {
            self.overlays.push((full, 0.0));
        }
        if let Some(mut d) = self.stuff.confirm.take() {
            match d.show(ctx, full, &mut self.icons, self.tk.dark) {
                DialogOutcome::Open => self.stuff.confirm = Some(d),
                DialogOutcome::Cancel => {}
                DialogOutcome::Confirm => self.stuff_confirmed(d.action),
            }
        }
    }

    fn stuff_paint(&mut self, ui: &mut egui::Ui, full: Rect, web: Rect, k: f32) {
        let ctx = ui.ctx().clone();
        let pal = Pal::new(&self.tk);
        let p = ui.painter().clone();
        // La página, en foto, debajo del telón.
        self.stuff_paint_page(&p, web);
        // Telón `#0006` (oscuro `#374151cc`) a pantalla completa.
        // (El del modo de la app, no el de la paleta: «Cristal 1» tiene paleta oscura también en modo claro.)
        let veil = super::backdrop::veil(self.tk.dark).gamma_multiply(k);
        p.rect_filled(full, 0.0, veil);
        let modal = self.kit.modal_open() || self.stuff.confirm.is_some();
        let backdrop = ui.interact(full, egui::Id::unique("stuff-backdrop"), Sense::click());
        if !self.stuff.open {
            return;
        }
        // Mientras se arrastra una tarjeta fuera del cajón, el cajón baja (como Surf) para poder soltar detrás.
        let dragging_out = self.stuff.drag.as_ref().is_some_and(|d| d.active && !self.stuff_rect(full).contains(d.pos));
        let base = self.stuff_rect(full);
        let off = (1.0 - k) * (base.height() + 40.0) + if dragging_out { base.height() + 40.0 } else { 0.0 };
        let d = base.translate(vec2(0.0, off));
        if backdrop.clicked() && !modal && !d.contains(backdrop.interact_pointer_pos().unwrap_or(d.center())) {
            self.stuff_close();
            return;
        }
        // Teclado (si no hay un menú o un diálogo encima).
        if !modal && self.stuff.edit.is_none() {
            self.stuff_keys(&ctx);
            if !self.stuff.open {
                return;
            }
        }
        self.stuff.reload();
        if self.stuff.media.is_none() {
            self.stuff.media = Some(Media::new(&self.profile, &ctx));
        }
        if let Some(m) = &mut self.stuff.media {
            m.poll(&ctx);
        }

        // Caja: fondo blanco, radio 16/7/16/16, borde 1 px rgba(0,0,0,.05). En cristal, lo de detrás desenfocado.
        let radius = egui::CornerRadius { nw: 16, ne: 7, sw: 16, se: 16 };
        if pal.glass {
            self.stuff_paint_glass(&p, full, web, d, radius);
        }
        p.add(egui::epaint::RectShape::new(d, radius, pal.panel, Stroke::new(1.0, Color32::from_black_alpha(13)), egui::StrokeKind::Inside));
        let inner = d.shrink(1.0);
        let side = Rect::from_min_size(inner.min, vec2(SIDE_W, inner.height()));
        let main = Rect::from_min_max(pos2(side.right(), inner.top()), inner.max);
        self.stuff_resize_handles(ui, d, full);
        self.stuff_sidebar(ui, &p, side, d, pal);
        self.stuff_main(ui, main, pal);
        self.stuff_drag_update(ui, full, d);
        self.stuff_dropped_files(&ctx, d);
        if let Some(m) = &mut self.stuff.media {
            m.end_frame();
        }
    }

    fn stuff_keys(&mut self, ctx: &egui::Context) {
        let (esc, find, del, all, paste) = ctx.input(|i| {
            let paste = i.events.iter().find_map(|e| if let egui::Event::Paste(t) = e { Some(t.clone()) } else { None });
            (i.key_pressed(Key::Escape), i.modifiers.command && i.key_pressed(Key::F), i.key_pressed(Key::Delete), i.modifiers.command && i.key_pressed(Key::A), paste)
        });
        let typing = ctx.memory(|m| m.focused().is_some());
        if esc {
            // Primero el buscador, luego la selección / los detalles, luego el cajón.
            if self.stuff.search_open {
                self.stuff.search_open = false;
                if !self.stuff.query.is_empty() {
                    self.stuff.query.clear();
                    self.stuff.dirty = true;
                }
                ctx.memory_mut(|m| m.surrender_focus(egui::Id::unique("stuff-search")));
            } else if self.stuff.details.is_some() {
                self.stuff.details = None;
            } else if !self.stuff.selected.is_empty() {
                self.stuff.selected.clear();
                self.stuff.select_mode = false;
            } else {
                self.stuff_close();
            }
            return;
        }
        if find {
            self.stuff.search_open = true;
            self.stuff.search_focus = true;
        }
        if !typing {
            if del && !self.stuff.selected.is_empty() {
                self.stuff_ask_delete(self.stuff.selected.iter().cloned().collect());
            }
            if all {
                self.stuff.selected = self.stuff.items.iter().filter(|i| matches!(i, Item::Resource { .. })).map(|i| i.id().to_owned()).collect();
                self.stuff.select_mode = !self.stuff.selected.is_empty();
            }
            if let Some(t) = paste.filter(|t| !t.trim().is_empty()) {
                self.stuff_save_text(&t, "paste");
            }
        }
    }

    /// Tiradores invisibles de 8 px (izquierda, derecha, arriba y esquinas superiores).
    fn stuff_resize_handles(&mut self, ui: &mut egui::Ui, d: Rect, full: Rect) {
        let hs = [
            (1u8, Rect::from_min_max(pos2(d.left() - 4.0, d.top() + 16.0), pos2(d.left() + 4.0, d.bottom())), CursorIcon::ResizeHorizontal),
            (2, Rect::from_min_max(pos2(d.right() - 4.0, d.top() + 16.0), pos2(d.right() + 4.0, d.bottom())), CursorIcon::ResizeHorizontal),
            (3, Rect::from_min_max(pos2(d.left() + 16.0, d.top() - 4.0), pos2(d.right() - 16.0, d.top() + 4.0)), CursorIcon::ResizeVertical),
            (4, Rect::from_min_size(d.left_top() - vec2(4.0, 4.0), vec2(16.0, 16.0)), CursorIcon::ResizeNwSe),
            (5, Rect::from_min_size(pos2(d.right() - 12.0, d.top() - 4.0), vec2(16.0, 16.0)), CursorIcon::ResizeNeSw),
        ];
        for (k, r, cur) in hs {
            let resp = ui.interact(r, egui::Id::unique(("stuff-resize", k)), Sense::drag());
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(cur);
            }
            if resp.drag_started() {
                self.stuff.resizing = Some((k, resp.interact_pointer_pos().unwrap_or(r.center()), d.size()));
            }
            if resp.dragged() {
                if let (Some((kk, start, size)), Some(pos)) = (self.stuff.resizing, resp.interact_pointer_pos()) {
                    let dx = pos.x - start.x;
                    let dy = pos.y - start.y;
                    let mut s = size;
                    // Centrado: cada lado mueve el doble de ancho.
                    match kk {
                        1 => s.x -= 2.0 * dx,
                        2 => s.x += 2.0 * dx,
                        3 => s.y -= dy,
                        4 => {
                            s.x -= 2.0 * dx;
                            s.y -= dy
                        }
                        _ => {
                            s.x += 2.0 * dx;
                            s.y -= dy
                        }
                    }
                    self.stuff.size = Some(vec2(s.x.max(300.0), s.y.min(full.height() - 72.0)));
                }
            }
            if resp.drag_stopped() {
                self.stuff.resizing = None;
            }
        }
    }

    // ───────────────────────── Columna izquierda ─────────────────────────

    fn stuff_sidebar(&mut self, ui: &mut egui::Ui, p: &egui::Painter, side: Rect, d: Rect, pal: Pal) {
        p.add(egui::epaint::RectShape::filled(side, egui::CornerRadius { nw: 15, sw: 15, ne: 0, se: 0 }, pal.side));
        let x = d.left() + 11.5;
        let mut y = d.top() + 15.0;
        let builtins: [(View, &str, &'static str); 4] = [(View::Library, "stuff-library", "Library"), (View::Contexts, "stuff-contexts", "Contexts"), (View::Notes, "stuff-notes", "Notes"), (View::History, "stuff-history", "History")];
        for (v, icon, label) in builtins {
            let row = Rect::from_min_size(pos2(x + 1.0, y + 1.0), vec2(233.0, 36.0));
            let resp = ui.interact(row, egui::Id::unique(("stuff-builtin", label)), Sense::click());
            let sel = self.stuff.view == v;
            if sel {
                p.rect_filled(row, 12.0, pal.sel);
            } else if resp.hovered() {
                p.rect_filled(row, 12.0, pal.hover);
            }
            self.icons.paint(p, icon, Rect::from_min_size(pos2(d.left() + 26.5, row.center().y - 9.0), vec2(18.0, 18.0)), pal.blue);
            text(p, pos2(d.left() + 51.5, row.center().y), Align2::LEFT_CENTER, crate::i18n::en(label), theme::ui(13.3, 450), pal.blue, 180.0);
            if resp.clicked() {
                self.stuff.set_view(v);
            }
            self.stuff_drop_target(ui, row, None);
            y += 38.0 + 3.5;
        }

        // Contextos (fijados primero), con desplazamiento.
        let list_top = d.top() + 188.0;
        let list_bottom = d.bottom() - 56.0;
        let list = Rect::from_min_max(pos2(side.left(), list_top), pos2(side.right(), list_bottom));
        let ctxs = self.stuff.ctxs.clone();
        let lp = p.with_clip_rect(list);
        let scroll_id = egui::Id::unique("stuff-side-scroll");
        let mut off: f32 = ui.ctx().data(|m| m.get_temp(scroll_id)).unwrap_or(0.0);
        if ui.rect_contains_pointer(list) {
            off -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        let mut yy = list_top - off;
        let mut first_unpinned = true;
        let pinned_any = ctxs.iter().any(|c| c.pinned);
        if pinned_any {
            text(&lp, pos2(d.left() + 23.0, yy + 12.45), Align2::LEFT_CENTER, tr("Fijados"), theme::ui(11.9, 400), pal.muted, 200.0);
            yy += 24.9 + 3.5;
        }
        for c in &ctxs {
            if !c.pinned && first_unpinned {
                first_unpinned = false;
                if pinned_any {
                    yy += 10.5;
                }
            }
            let row = Rect::from_min_size(pos2(d.left() + 13.5, yy), vec2(231.0, 36.7));
            yy += 38.7 + 3.5;
            if row.bottom() < list.top() || row.top() > list.bottom() {
                continue;
            }
            let resp = ui.interact(row.intersect(list), egui::Id::unique(("stuff-ctx", &c.id)), Sense::click());
            let sel = self.stuff.view.space_id() == Some(c.id.as_str());
            let drop_hover = self.stuff.drag.as_ref().is_some_and(|dr| dr.active && row.contains(dr.pos));
            if sel || drop_hover {
                lp.rect_filled(row, 12.0, pal.sel);
            } else if resp.hovered() {
                lp.rect_filled(row, 12.0, pal.hover);
            }
            let ix = d.left() + 27.5;
            if c.emoji.is_empty() {
                let a = crate::desktop::card::hsl(c.hue, 0.8, 0.7);
                lp.rect_filled(Rect::from_min_size(pos2(ix, row.center().y - 7.0), vec2(17.5, 14.0)), 3.0, a);
            } else {
                text(&lp, pos2(ix + 8.0, row.center().y), Align2::CENTER_CENTER, &c.emoji, theme::ui(14.0, 400), pal.blue, 30.0);
            }
            let editing = self.stuff.edit.as_ref().is_some_and(|e| e.target == EditTarget::Context(c.id.clone()));
            if editing {
                self.stuff_edit_field(ui, Rect::from_min_size(pos2(d.left() + 52.0, row.top() + 6.0), vec2(180.0, 24.0)), 14.0, pal);
            } else {
                text(&lp, pos2(d.left() + 52.0, row.center().y), Align2::LEFT_CENTER, &c.name, theme::ui(14.0, 450), pal.blue, 180.0);
            }
            if resp.clicked() {
                self.stuff.set_view(View::Space(c.id.clone()));
            }
            if resp.double_clicked() {
                self.stuff.edit = Some(Edit { target: EditTarget::Context(c.id.clone()), text: c.name.clone(), focus: true });
            }
            if resp.secondary_clicked() {
                self.stuff_folder_menu(&c.id, resp.interact_pointer_pos().unwrap_or(row.center()));
            }
            self.stuff_drop_target(ui, row, Some(&c.id));
        }
        let content_h = yy + off - list_top;
        off = off.clamp(0.0, (content_h - list.height()).max(0.0));
        ui.ctx().data_mut(|m| m.insert_temp(scroll_id, off));
        // Degradados de 35 px arriba/abajo cuando hay más.
        if off > 0.5 {
            fade(p, Rect::from_min_size(list.min, vec2(list.width(), 35.0)), pal.panel, true);
        }
        if content_h - off > list.height() + 0.5 {
            fade(p, Rect::from_min_max(pos2(list.left(), list.bottom() - 35.0), list.max), pal.panel, false);
        }

        // «Nuevo contexto» +
        let b = Rect::from_center_size(pos2(side.left() + 128.0, d.bottom() - 28.5), vec2(132.0, 27.0));
        let resp = ui.interact(b, egui::Id::unique("stuff-new-context"), Sense::click());
        let col = pal.accent;
        if resp.hovered() {
            p.rect_filled(b, 6.0, pal.hover);
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        text(p, pos2(b.left() + 3.0, b.center().y), Align2::LEFT_CENTER, tr("Nuevo contexto"), theme::ui(14.0, 400), col, 110.0);
        self.icons.paint(p, "stuff-new-context", Rect::from_min_size(pos2(b.right() - 20.0, b.center().y - 8.5), vec2(17.0, 17.0)), col);
        self.kit.tips.offer(TipKind::Css, resp.id, b, resp.hovered(), false, tr("Crear un contexto nuevo"));
        if resp.clicked() {
            self.stuff_new_context();
        }
    }

    /// Una fila de la columna izquierda acepta tarjetas arrastradas: a un contexto se añaden (`None` = integrado: nada).
    fn stuff_drop_target(&mut self, ui: &egui::Ui, row: Rect, space: Option<&str>) {
        let Some(dr) = &self.stuff.drag else { return };
        if !dr.active || !row.contains(dr.pos) || !ui.input(|i| i.pointer.any_released()) {
            return;
        }
        let ids = dr.ids.clone();
        self.stuff.drag = None;
        let Some(space) = space else { return };
        let from = self.stuff.view.space_id().map(str::to_owned);
        let ok = self.stuff.store().is_some_and(|s| data::add_to_space(s, space, &ids).is_ok());
        if ok {
            let name = self.stuff.ctx_name(space).unwrap_or_default().to_owned();
            let _ = from;
            self.kit.toasts.success(format!("{} {name}", tr("Añadido a")));
            self.stuff.changed();
        }
    }

    fn stuff_new_context(&mut self) {
        let Some(id) = self.stuff.store().and_then(|s| data::create_context(s, crate::i18n::en("New Context")).ok()) else {
            self.kit.toasts.error(tr("No se ha podido crear el contexto"));
            return;
        };
        self.stuff.changed();
        self.stuff.set_view(View::Space(id.clone()));
        self.stuff.edit = Some(Edit { target: EditTarget::Context(id), text: crate::i18n::en("New Context").into(), focus: true });
        self.kit.toasts.success(tr("¡Contexto nuevo creado!"));
    }

    /// Campo de edición en línea (título de recurso o nombre de contexto). Intro / perder el foco guarda; Escape cancela.
    fn stuff_edit_field(&mut self, ui: &mut egui::Ui, r: Rect, size: f32, pal: Pal) {
        let Some(mut e) = self.stuff.edit.take() else { return };
        let id = egui::Id::unique("stuff-edit");
        ui.painter().rect(r.expand(2.0), 4.0, pal.solid, Stroke::new(2.0, Color32::from_rgba_unmultiplied(0, 110, 255, 102)), egui::StrokeKind::Outside);
        let resp = ui.put(r, egui::TextEdit::singleline(&mut e.text).id(id).frame(egui::Frame::NONE).font(theme::ui(size, 450)).text_color(pal.blue).margin(egui::Margin::ZERO));
        if std::mem::take(&mut e.focus) {
            resp.request_focus();
            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(e.text.chars().count()))));
                st.store(ui.ctx(), id);
            }
        }
        let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if esc {
            return;
        }
        if enter || resp.lost_focus() {
            let t = e.text.trim().to_owned();
            if let Some(store) = self.stuff.store() {
                match &e.target {
                    EditTarget::Resource(rid) => {
                        let _ = data::rename(store, rid, &t);
                    }
                    EditTarget::Context(cid) if !t.is_empty() => {
                        let _ = data::rename_context(store, cid, &t);
                    }
                    EditTarget::Context(_) => {}
                }
            }
            self.stuff.changed();
            return;
        }
        self.stuff.edit = Some(e);
    }

    // ───────────────────────── Zona principal ─────────────────────────

    fn stuff_main(&mut self, ui: &mut egui::Ui, main: Rect, pal: Pal) {
        let p = ui.painter().with_clip_rect(main);
        let details = self.stuff.details.clone();
        let view_r = if details.is_some() { Rect::from_min_max(main.min, pos2(main.right() - DETAILS_W, main.bottom())) } else { main };
        let ctx = ui.ctx().clone();
        let scroll_id = egui::Id::unique("stuff-main-scroll");
        if ui.rect_contains_pointer(view_r) && !self.kit.modal_open() {
            self.stuff.scroll -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        let content_top = view_r.top();
        let y0 = content_top - self.stuff.scroll;
        // Cabecera (fondo = imagen del escritorio bajo un degradado a #F7F9FB) y rejilla.
        let header = Rect::from_min_size(pos2(view_r.left(), y0), vec2(view_r.width(), HEADER_H));
        let grid_top = header.bottom();
        if pal.glass {
            // Cristal: un solo velo para cabecera y rejilla (dos capas translúcidas juntas dejan una raya).
            p.rect_filled(view_r, 0.0, pal.grid);
        }
        self.stuff_header(ui, &p, header, pal);
        if !pal.glass {
            p.rect_filled(Rect::from_min_max(pos2(view_r.left(), grid_top.max(view_r.top())), view_r.max), 0.0, pal.grid);
        }
        let grid = Rect::from_min_max(pos2(view_r.left(), grid_top), pos2(view_r.right(), grid_top + 10_000.0));
        // El fondo se registra antes que las tarjetas: así las tarjetas quedan encima para el ratón.
        let bg = ui.interact(Rect::from_min_max(pos2(view_r.left(), grid_top.max(view_r.top())), view_r.max), egui::Id::unique("stuff-grid-bg"), Sense::click());
        let content_h = if self.stuff.view == View::History { self.stuff_history(ui, &p, grid, view_r, pal) } else { self.stuff_grid(ui, &p, grid, view_r, pal) };
        let max_scroll = (HEADER_H + content_h - view_r.height()).max(0.0);
        self.stuff.scroll = self.stuff.scroll.clamp(0.0, max_scroll);
        let _ = scroll_id;
        // Fondo: clic derecho → menú del fondo; clic → quita la selección.
        if bg.clicked() && !ctx.input(|i| i.modifiers.command || i.modifiers.shift) {
            self.stuff.selected.clear();
            self.stuff.select_mode = false;
        }
        if bg.secondary_clicked() {
            self.stuff_bg_menu(bg.interact_pointer_pos().unwrap_or(view_r.center()));
        }
        // Barra pegajosa: fondo translúcido cuando se ha bajado.
        let nav = Rect::from_min_size(view_r.min, vec2(view_r.width(), NAV_H));
        if self.stuff.scroll > 200.0 {
            let a = ((self.stuff.scroll - 200.0) / 100.0).clamp(0.0, 1.0);
            p.rect_filled(nav, 0.0, pal.nav.gamma_multiply(0.95 * a));
            let (emoji, name) = self.stuff_title();
            let col = pal.fg.gamma_multiply(a);
            text(&p, pos2(nav.left() + 7.0 + 12.0, nav.center().y), Align2::CENTER_CENTER, &emoji, theme::ui(18.0, 400), col, 30.0);
            text(&p, pos2(nav.left() + 42.0, nav.center().y), Align2::LEFT_CENTER, &name, theme::inter(17.5, 420), col, 200.0);
        }
        self.stuff_navbar(ui, &p, nav, pal);
        if let Some(id) = details {
            self.stuff_details(ui, Rect::from_min_max(pos2(main.right() - DETAILS_W, main.top()), main.max), &id, pal);
        }
    }

    fn stuff_title(&self) -> (String, String) {
        match &self.stuff.view {
            View::Library => (String::new(), crate::i18n::en("Library").to_owned()),
            View::Contexts => (String::new(), crate::i18n::en("Contexts").to_owned()),
            View::Notes => (String::new(), crate::i18n::en("Notes").to_owned()),
            View::History => (String::new(), crate::i18n::en("History").to_owned()),
            View::Space(id) => self.stuff.ctxs.iter().find(|c| &c.id == id).map(|c| (c.emoji.clone(), c.name.clone())).unwrap_or_default(),
        }
    }

    fn stuff_header(&mut self, ui: &mut egui::Ui, p: &egui::Painter, h: Rect, pal: Pal) {
        // Vistas integradas (Library, Contexts, Notes, History): el cielo de Surf (`vendorBackgroundLight/Dark`);
        // un contexto: su fondo de escritorio.
        let builtin = self.stuff.view.space_id().is_none();
        if builtin {
            if self.stuff.vendor.as_ref().map(|v| v.0) != Some(pal.dark) {
                let bytes: &[u8] = if pal.dark { include_bytes!("../../assets/stuff/vendor-dark.webp") } else { include_bytes!("../../assets/stuff/vendor-light.webp") };
                self.stuff.vendor = image::load_from_memory(bytes).ok().map(|img| {
                    let img = img.to_rgba8();
                    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                    (pal.dark, ui.ctx().load_texture("stuff-vendor", ci, egui::TextureOptions::LINEAR))
                });
            }
            if let Some((_, t)) = &self.stuff.vendor {
                let uv = crate::desktop::media::cover_uv(t.resolution_vec2(), h.size());
                header_image(p, h, t.id(), uv, pal.glass);
            }
        } else if let Some(w) = &self.wall {
            let s = w.blur12.resolution_vec2();
            let uv = crate::desktop::media::cover_uv(s, h.size());
            header_image(p, h, w.blur12.id(), uv, pal.glass);
        }
        // `linear-gradient(rgba(247,249,251,.5), rgb(247,249,251))`. En cristal la imagen ya se desvanece sola sobre
        // el velo de la rejilla: sin degradado.
        if !pal.glass {
            let (top, bot) = if pal.dark {
                (Color32::from_rgba_unmultiplied(17, 24, 39, 128), pal.grid)
            } else {
                (Color32::from_rgba_unmultiplied(247, 249, 251, 128), GRID_BG)
            };
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(h.left_top(), top);
            mesh.colored_vertex(h.right_top(), top);
            mesh.colored_vertex(h.left_bottom(), bot);
            mesh.colored_vertex(h.right_bottom(), bot);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            p.add(egui::Shape::mesh(mesh));
        }
        // Icono + título (42 px, alto de línea 63) en (42, 49).
        let (emoji, name) = self.stuff_title();
        let ty = h.top() + 49.0 + 31.5;
        let mut x = h.left() + 37.0;
        let icon = match &self.stuff.view {
            View::Library => Some("stuff-library"),
            View::Contexts => Some("stuff-contexts"),
            View::Notes => Some("stuff-notes"),
            View::History => Some("stuff-history"),
            View::Space(_) => None,
        };
        if let Some(i) = icon {
            self.icons.paint(p, i, Rect::from_center_size(pos2(x + 21.0, ty), vec2(34.0, 34.0)), pal.fg);
            x += 52.5;
        } else if !emoji.is_empty() {
            text(p, pos2(x + 21.0, ty), Align2::CENTER_CENTER, &emoji, theme::ui(32.0, 400), pal.fg, 50.0);
            x += 52.5;
        }
        let space = self.stuff.view.space_id().map(str::to_owned);
        let editing = space.as_ref().is_some_and(|s| self.stuff.edit.as_ref().is_some_and(|e| e.target == EditTarget::Context(s.clone())));
        if editing {
            self.stuff_edit_field(ui, Rect::from_min_size(pos2(x, ty - 26.0), vec2(700.0, 52.0)), 42.0, pal);
        } else {
            let r = text(p, pos2(x, ty), Align2::LEFT_CENTER, &name, theme::ui(42.0, 400), pal.fg, h.width() - 300.0);
            // Descripción de las vistas integradas (Surf las deja en inglés; aquí, en el idioma activo), 21 px al 70 %.
            let desc = match &self.stuff.view {
                View::Library => Some("Everything you've collected in one place"),
                View::Contexts => Some("All your contexts in one place"),
                View::History => Some("Your browsing history across all contexts"),
                _ => None,
            };
            if let Some(d) = desc {
                text(p, pos2(h.left() + 42.0, ty + 46.0), Align2::LEFT_CENTER, crate::i18n::en(d), theme::ui(21.0, 400), pal.fg.gamma_multiply(0.7), h.width() - 300.0);
            }
            if let Some(s) = space {
                let resp = ui.interact(r, egui::Id::unique("stuff-headline"), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::Text);
                }
                if resp.clicked() {
                    self.stuff.edit = Some(Edit { target: EditTarget::Context(s), text: name.clone(), focus: true });
                }
            }
        }
    }

    fn stuff_navbar(&mut self, ui: &mut egui::Ui, p: &egui::Painter, nav: Rect, pal: Pal) {
        let mut right = nav.right() - 7.0;
        let cy = nav.top() + 27.85;
        let fg = pal.fg;
        // «Preguntar al contexto» (contextos y Library).
        if matches!(self.stuff.view, View::Space(_) | View::Library) {
            let label = tr("Preguntar al contexto");
            let w = crate::kit::text(ui.ctx(), label, theme::ui(12.6, 500), fg, 0.28, None).size().x + 39.0;
            let r = Rect::from_min_size(pos2(right - w, cy - 16.4), vec2(w, 32.8));
            let resp = ui.interact(r, egui::Id::unique("stuff-ask"), Sense::click());
            let a = if resp.hovered() { 1.0 } else { 0.7 };
            if resp.hovered() {
                p.rect_filled(r, 10.5, Color32::from_rgba_unmultiplied(128, 128, 128, 50));
            }
            self.icons.paint(p, "ask-face", Rect::from_min_size(pos2(r.left() + 6.3, r.center().y - 10.1), vec2(20.2, 18.1)), fg.gamma_multiply(a));
            text(p, pos2(r.left() + 32.7, r.center().y), Align2::LEFT_CENTER, label, theme::ui(12.6, 500), fg.gamma_multiply(a), 200.0);
            self.kit.tips.offer(TipKind::Css, resp.id, r, resp.hovered(), false, tr("Pregunta a la IA de Surf sobre los elementos de este contexto (ctrl+↵)"));
            if resp.clicked() {
                let space = self.stuff.view.space_id().map(str::to_owned);
                self.stuff_close();
                self.chat_use_space(space.as_deref());
            }
            right = r.left() - 10.5;
        }
        // Cambiar vista y filtrar (30.2 × 30.2, icono 17.6, hueco 7).
        let has_view = self.stuff.view != View::History;
        let has_filter = matches!(self.stuff.view, View::Library | View::Space(_));
        if has_view {
            let r = Rect::from_min_size(pos2(right - 30.2, cy - 15.1), vec2(30.2, 30.2));
            if self.stuff_nav_button(ui, p, r, "view-mode", "stuff-viewbtn", tr("Cambiar cómo se muestran los elementos"), pal) {
                self.stuff_view_dropdown(r);
            }
            right = r.left() - 7.0;
        }
        if has_filter {
            let r = Rect::from_min_size(pos2(right - 30.2, cy - 15.1), vec2(30.2, 30.2));
            let active = self.stuff.filter.is_some();
            if active {
                p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(128, 128, 128, 70));
            }
            if self.stuff_nav_button(ui, p, r, "filter", "stuff-filterbtn", tr("Filtrar elementos por tipo"), pal) {
                self.stuff_filter_dropdown(r);
            }
            right = r.left() - 3.5;
        }
        // Buscador: plegado 33.6×35; desplegado 242.8×37 con «Ctrl + F».
        let open = self.stuff.search_open || !self.stuff.query.is_empty();
        let w = if open { 242.8 } else { 33.6 };
        let r = Rect::from_min_size(pos2(right - w, cy - if open { 18.5 } else { 17.5 }), vec2(w, if open { 37.0 } else { 35.0 }));
        let resp = ui.interact(r, egui::Id::unique("stuff-searchbtn"), Sense::click());
        if open {
            p.rect(r, 10.5, Color32::from_rgba_unmultiplied(128, 128, 128, 102), Stroke::new(1.0, Color32::from_rgba_unmultiplied(128, 128, 128, 230)), egui::StrokeKind::Inside);
        } else if resp.hovered() {
            p.rect_filled(r, 10.5, Color32::from_rgba_unmultiplied(128, 128, 128, 102));
        }
        self.icons.paint(p, "search", Rect::from_min_size(pos2(r.left() + 8.4, r.center().y - 8.4), vec2(16.8, 16.8)), fg);
        if !open {
            self.kit.tips.offer(TipKind::Css, resp.id, r, resp.hovered(), false, crate::i18n::en("Search"));
        }
        if resp.clicked() && !open {
            self.stuff.search_open = true;
            self.stuff.search_focus = true;
        }
        if open {
            let sid = egui::Id::unique("stuff-search");
            let ir = Rect::from_min_size(pos2(r.left() + 32.2, r.center().y - 10.5), vec2(160.0, 21.0));
            let before = self.stuff.query.clone();
            let te = egui::TextEdit::singleline(&mut self.stuff.query).id(sid).frame(egui::Frame::NONE).font(theme::ui(14.0, 400)).text_color(fg).hint_text(egui::RichText::new(tr("Buscar")).color(fg.gamma_multiply(0.5)).font(theme::ui(14.0, 400))).margin(egui::Margin::ZERO);
            // egui pinta el marcador con `weak_text_color` (ignora el color del `RichText`): solo para este campo.
            let weak = ui.visuals().weak_text_color;
            ui.visuals_mut().weak_text_color = Some(fg.gamma_multiply(0.5));
            let tr_resp = ui.put(ir, te);
            ui.visuals_mut().weak_text_color = weak;
            if std::mem::take(&mut self.stuff.search_focus) {
                tr_resp.request_focus();
            }
            if self.stuff.query != before {
                self.stuff.dirty = true;
                self.stuff.scroll = 0.0;
            }
            if tr_resp.lost_focus() && self.stuff.query.is_empty() {
                self.stuff.search_open = false;
            }
            text(p, pos2(r.right() - 8.4, r.center().y), Align2::RIGHT_CENTER, "Ctrl + F", theme::ui(12.6, 400), fg.gamma_multiply(0.7), 60.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn stuff_nav_button(&mut self, ui: &mut egui::Ui, p: &egui::Painter, r: Rect, icon: &str, id: &str, tip: &str, pal: Pal) -> bool {
        let resp = ui.interact(r, egui::Id::unique(id), Sense::click());
        if resp.hovered() {
            p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(128, 128, 128, 60));
        }
        self.icons.paint(p, icon, Rect::from_center_size(r.center(), vec2(17.6, 17.6)), pal.fg);
        self.kit.tips.offer(TipKind::Css, resp.id, r, resp.hovered(), false, tip);
        resp.clicked()
    }

    fn stuff_filter_dropdown(&mut self, anchor: Rect) {
        let cur = self.stuff.filter;
        let mut rows = vec![Row::Entry(DEntry::new("stuff.filter", Glyph::Icon("filter"), tr("Todos los tipos")).arg(0).active(cur.is_none()))];
        let labels: [(&str, KindFilter); 6] = [("Enlaces", KindFilter::Links), ("Multimedia", KindFilter::Media), ("Notas", KindFilter::Notes), ("Surflets", KindFilter::Surflets), ("Archivos", KindFilter::Files), ("Contextos", KindFilter::Contexts)];
        rows.push(Row::Separator);
        for (k, (l, f)) in labels.iter().enumerate() {
            rows.push(Row::Entry(DEntry::new("stuff.filter", Glyph::None, tr(l)).arg(k as u64 + 1).active(cur == Some(*f))));
        }
        self.kit_open_dropdown(Dropdown::new(anchor, rows));
    }

    fn stuff_view_dropdown(&mut self, anchor: Rect) {
        let mut rows = Vec::new();
        let space = self.stuff.view.space_id().is_some();
        if matches!(self.stuff.view, View::Library | View::Notes | View::Space(_)) {
            let sort = self.stuff.sort;
            let opts: Vec<(&str, SortBy)> = if space {
                vec![("Añadido al contexto", SortBy::AddedToSpace), ("Guardado por primera vez", SortBy::Created), ("Última modificación", SortBy::Updated), ("Fuente publicada", SortBy::SourcePublished)]
            } else {
                vec![("Guardado por primera vez", SortBy::Created), ("Última modificación", SortBy::Updated)]
            };
            let default = if space { None } else if self.stuff.view == View::Notes { Some(SortBy::Updated) } else { Some(SortBy::Created) };
            for (l, s) in opts {
                let active = sort == Some(s) || (sort.is_none() && default == Some(s));
                rows.push(Row::Entry(DEntry::new("stuff.sort", Glyph::None, tr(l)).arg(s as u64).description(tr("Ordenar por")).active(active)));
            }
            rows.push(Row::Separator);
            let asc = self.stuff.order == Some(Order::Asc);
            rows.push(Row::Entry(DEntry::new("stuff.order", Glyph::None, tr("Más recientes primero")).arg(0).active(!asc)));
            rows.push(Row::Entry(DEntry::new("stuff.order", Glyph::None, tr("Más antiguos primero")).arg(1).active(asc)));
            rows.push(Row::Separator);
        }
        let l = self.stuff.layout();
        rows.push(Row::Entry(DEntry::new("stuff.layout", Glyph::None, tr("Mosaico")).arg(0).active(l == Layout::Masonry)));
        rows.push(Row::Entry(DEntry::new("stuff.layout", Glyph::None, tr("Cuadrícula")).arg(1).active(l == Layout::Grid)));
        self.kit_open_dropdown(Dropdown::new(anchor, rows));
    }

    /// Rejilla de tarjetas (mampostería o cuadrícula). Devuelve el alto del contenido.
    fn stuff_grid(&mut self, ui: &mut egui::Ui, p: &egui::Painter, grid: Rect, clip: Rect, pal: Pal) -> f32 {
        let items = self.stuff.items.clone();
        if items.is_empty() {
            let msg = if !self.stuff.query.trim().is_empty() || self.stuff.filter.is_some() { tr("No se ha encontrado nada") } else { tr("Añade tus primeros elementos") };
            let c = pos2(grid.center().x, grid.top() + 140.0);
            text(p, c, Align2::CENTER_CENTER, msg, theme::ui(21.0, 500), pal.fg.gamma_multiply(0.6), 600.0);
            if self.stuff.query.trim().is_empty() && self.stuff.filter.is_none() {
                text(p, c + vec2(0.0, 34.0), Align2::CENTER_CENTER, tr("Arrastra y suelta aquí pestañas, contextos y otros elementos de Mis cosas y de casi cualquier sitio."), theme::ui(14.0, 400), pal.fg.gamma_multiply(0.5), 700.0);
            }
            return 320.0;
        }
        // «Contexts»: rejilla fija de tarjetas de carpeta de 262 px (spec 26), sea cual sea la vista elegida.
        let contexts = self.stuff.view == View::Contexts;
        let layout = if contexts { Layout::Grid } else { self.stuff.layout() };
        let (pad, gap, minw) = match layout {
            _ if contexts => (26.41, 20.75, 262.2),
            Layout::Masonry => (56.0, 41.0, 250.0),
            Layout::Grid => (26.4, 20.8, 250.0),
        };
        let avail = grid.width() - 2.0 * pad;
        let cols = match layout {
            // Densidad de Surf por ancho del contenedor (xl ≥ 1701 → 5 columnas…).
            Layout::Masonry => match grid.width() {
                w if w >= 1701.0 => 5,
                w if w >= 1201.0 => 4,
                w if w >= 901.0 => 3,
                w if w >= 601.0 => 2,
                _ => 1,
            },
            Layout::Grid => (((avail + gap) / (minw + gap)).floor() as usize).max(1),
        };
        let cw = if contexts { minw } else { (avail - gap * (cols as f32 - 1.0)) / cols as f32 };
        let mut heights = vec![grid.top() + 10.5 + pad; cols];
        let look = Look { dark: pal.dark };
        let now_ptr = ui.input(|i| i.pointer.hover_pos());
        let mut loading = false;
        let mut row_y = grid.top() + 10.5 + pad;
        let mut row_h: f32 = 0.0;
        let edit_target = self.stuff.edit.as_ref().map(|e| e.target.clone());
        for (n, item) in items.iter().enumerate() {
            let Some(cd) = item.card() else { continue };
            let aspect = self.stuff.aspect_of(cd);
            let (x, y, h) = match layout {
                Layout::Masonry => {
                    let h = card::measure(p, cd, cw, aspect);
                    let (c, _) = heights.iter().enumerate().fold((0, f32::MAX), |acc, (i, v)| if *v < acc.1 { (i, *v) } else { acc });
                    let y = heights[c];
                    heights[c] += h + gap;
                    (grid.left() + pad + c as f32 * (cw + gap), y, h)
                }
                Layout::Grid => {
                    let c = n % cols;
                    if c == 0 && n > 0 {
                        row_y += row_h + gap;
                        row_h = 0.0;
                    }
                    let h = cw;
                    row_h = row_h.max(h);
                    (grid.left() + pad + c as f32 * (cw + gap), row_y, h)
                }
            };
            let r = Rect::from_min_size(pos2(x, y), vec2(cw, h));
            if r.bottom() < clip.top() - 200.0 || r.top() > clip.bottom() + 200.0 {
                continue;
            }
            let id = item.id().to_owned();
            let resp = ui.interact(r.intersect(clip), egui::Id::unique(("stuff-card", &id)), Sense::click_and_drag());
            let hovered = now_ptr.is_some_and(|q| r.contains(q) && clip.contains(q)) && self.stuff.drag.is_none();
            let hv = ui.ctx().animate_bool_with_time(egui::Id::unique(("stuff-hover", &id)), hovered, 0.125);
            let selected = self.stuff.selected.contains(&id);
            let dragging = self.stuff.drag.as_ref().is_some_and(|d| d.active && d.ids.contains(&id));
            let pen = Pen { p, xf: Xf::none(if dragging { 0.4 } else { 1.0 }) };
            if contexts && matches!(item, Item::Space { .. }) {
                let tex = self.stuff.folder_tex.get_or_insert_with(|| {
                    // Esquinas: arriba a la izquierda cian claro → abajo a la derecha azul (medido en 21f).
                    let px = [Color32::from_rgb(110, 197, 243), Color32::from_rgb(92, 176, 241), Color32::from_rgb(95, 178, 241), Color32::from_rgb(76, 153, 239)];
                    ui.ctx().load_texture("stuff-folder", egui::ColorImage::new([2, 2], px.to_vec()), egui::TextureOptions::LINEAR)
                });
                card::paint_folder(p, tex, r, cd, hv, pal.dark, pal.fg);
            } else {
                let mut media = self.stuff.media.take();
                if let Some(m) = &mut media {
                    loading |= card::paint(&pen, &mut self.icons, m, cd, r, look, hv, selected, aspect);
                }
                self.stuff.media = media;
            }
            if edit_target.as_ref() == Some(&EditTarget::Resource(id.clone())) {
                let ty = r.top() + card::title_offset(cd, cw, aspect);
                self.stuff_edit_field(ui, Rect::from_min_size(pos2(r.left() + 16.66, ty), vec2(cw - 33.0, 24.0)), 17.0, pal);
            }
            self.stuff_card_events(ui, &resp, item);
        }
        if loading {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        }
        let bottom = match layout {
            Layout::Masonry => heights.iter().cloned().fold(0.0, f32::max) - gap,
            Layout::Grid => row_y + row_h,
        };
        bottom + pad - grid.top()
    }

    fn stuff_card_events(&mut self, ui: &egui::Ui, resp: &egui::Response, item: &Item) {
        let id = item.id().to_owned();
        let m = ui.input(|i| i.modifiers);
        if resp.clicked() {
            if m.command || self.stuff.select_mode {
                if !self.stuff.selected.remove(&id) {
                    self.stuff.selected.insert(id.clone());
                }
                self.stuff.select_mode = !self.stuff.selected.is_empty();
            } else if m.alt {
                self.stuff.details = Some(id.clone());
            } else if m.shift {
                self.stuff_mini_browser(&id);
            } else {
                self.stuff_open_item(item, true);
            }
        }
        if resp.middle_clicked() {
            self.stuff_open_item(item, false);
        }
        if resp.secondary_clicked() {
            let pos = resp.interact_pointer_pos().unwrap_or(resp.rect.center());
            match item {
                Item::Space { id, .. } => self.stuff_folder_menu(id, pos),
                _ => self.stuff_card_menu(&id, pos),
            }
        }
        if resp.drag_started() && matches!(item, Item::Resource { .. }) {
            let ids = if self.stuff.selected.contains(&id) { self.stuff.selected.iter().cloned().collect() } else { vec![id.clone()] };
            let at = resp.interact_pointer_pos().unwrap_or(resp.rect.center());
            self.stuff.drag = Some(Drag { ids, start: at, pos: at, active: false });
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }

    /// Historial (21g): tarjetas de enlace en mampostería, como «Library» (5 columnas a este ancho), sin agrupar por
    /// días; la más reciente primero. Devuelve el alto.
    fn stuff_history(&mut self, ui: &mut egui::Ui, p: &egui::Painter, grid: Rect, clip: Rect, pal: Pal) -> f32 {
        let items = self.stuff.items.clone();
        if items.is_empty() {
            text(p, pos2(grid.center().x, grid.top() + 130.0), Align2::CENTER_CENTER, tr("No se ha encontrado nada"), theme::ui(21.0, 500), pal.fg.gamma_multiply(0.6), 600.0);
            return 300.0;
        }
        let (pad, gap) = (56.0, 41.0);
        let cols = history_cols(grid.width());
        let cw = (grid.width() - 2.0 * pad - gap * (cols as f32 - 1.0)) / cols as f32;
        let mut heights = vec![grid.top() + 10.5 + pad; cols];
        let look = Look { dark: pal.dark };
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut loading = false;
        for item in &items {
            let Item::History { id, url, title, .. } = item else { continue };
            let foot = card::history_foot(url);
            let favicon = url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| crate::desktop::media::MediaSrc::Url(format!("https://www.google.com/s2/favicons?domain={h}&sz=48"))));
            let hc = card::HistoryCard { title: if title.trim().is_empty() { url.as_str() } else { title.as_str() }, foot: &foot, favicon: favicon.as_ref() };
            let h = card::measure_history(p, &hc, cw);
            let (c, _) = heights.iter().enumerate().fold((0, f32::MAX), |acc, (i, v)| if *v < acc.1 { (i, *v) } else { acc });
            let r = Rect::from_min_size(pos2(grid.left() + pad + c as f32 * (cw + gap), heights[c]), vec2(cw, h));
            heights[c] += h + gap;
            if r.bottom() < clip.top() - 200.0 || r.top() > clip.bottom() + 200.0 {
                continue;
            }
            let resp = ui.interact(r.intersect(clip), egui::Id::unique(("stuff-hist", id)), Sense::click());
            let hovered = pointer.is_some_and(|q| r.contains(q) && clip.contains(q));
            let hv = ui.ctx().animate_bool_with_time(egui::Id::unique(("stuff-hist-hover", id)), hovered, 0.125);
            let restore_hover = pointer.is_some_and(|q| card::history_restore_rect(r).expand(4.0).contains(q) && clip.contains(q));
            let pen = Pen { p, xf: Xf::none(1.0) };
            let mut media = self.stuff.media.take();
            if let Some(m) = &mut media {
                loading |= card::paint_history(&pen, &mut self.icons, m, &hc, r, look, hv, restore_hover);
            }
            self.stuff.media = media;
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.clicked() {
                let active = !ui.input(|i| i.modifiers.command);
                self.new_tab(url, active);
                if active {
                    self.stuff_close();
                }
            }
            if resp.secondary_clicked() {
                self.stuff.menu_ids = vec![id.clone(), url.clone()];
                self.stuff.menu_ctxs = self.stuff.ctxs.iter().map(|c| c.id.clone()).collect();
                let ctx_items: Vec<MItem> = self.stuff.ctxs.iter().enumerate().map(|(k, c)| MItem::action("stuff.hist-save-ctx", "", format!("{} {}", c.emoji, c.name).trim().to_owned()).arg(k as u64)).collect();
                let mut items = vec![MItem::action("stuff.hist-open", "ctx-open-tab", tr("Abrir como pestaña")).tag("", true), MItem::action("stuff.hist-mini", "ctx-mini-browser", tr("Mininavegador")).tag(tr("shift +"), true), MItem::sep()];
                if !ctx_items.is_empty() {
                    items.push(MItem::sub("ctx-plus", tr("Guardar en el contexto"), ctx_items).search());
                    items.push(MItem::sep());
                }
                items.push(MItem::action("stuff.hist-copy", "ctx-copy", tr("Copiar URL")));
                items.push(MItem::sep());
                items.push(MItem::action("stuff.hist-delete", "ctx-trash", tr("Borrar entrada")).danger());
                self.kit_open_menu(ContextMenu::new(resp.interact_pointer_pos().unwrap_or(r.center()), items));
            }
        }
        if loading {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        }
        heights.iter().cloned().fold(0.0, f32::max) - gap + pad - grid.top()
    }

    // ───────────────────────── Detalles ─────────────────────────

    fn stuff_details(&mut self, ui: &mut egui::Ui, r: Rect, id: &str, pal: Pal) {
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, egui::CornerRadius { nw: 0, ne: 7, sw: 0, se: 15 }, if pal.glass { pal.solid } else { pal.panel });
        p.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, Color32::from_black_alpha(20)));
        let block = ui.interact(r, egui::Id::unique("stuff-details-bg"), Sense::click());
        let _ = block;
        let Some(item) = self.stuff.store().and_then(|s| s.get_resource(id).ok().flatten()) else { return };
        let spaces: Vec<String> = self.stuff.store().and_then(|s| s.spaces_of_resource(id).ok()).unwrap_or_default();
        let card = self.stuff.items.iter().find(|i| i.id() == id).and_then(|i| i.card().cloned()).unwrap_or_else(|| crate::desktop::source::resource_card(self.stuff.store(), id));
        let x = r.left() + 24.0;
        let w = r.width() - 48.0;
        let mut y = r.top() + 20.0;
        text(&p, pos2(x, y + 12.0), Align2::LEFT_CENTER, tr("Ver detalles"), theme::ui(13.0, 600), pal.fg.gamma_multiply(0.6), w - 40.0);
        let close = Rect::from_min_size(pos2(r.right() - 44.0, y), vec2(26.0, 26.0));
        let cresp = ui.interact(close, egui::Id::unique("stuff-details-close"), Sense::click());
        if cresp.hovered() {
            p.rect_filled(close, 7.0, pal.hover);
        }
        self.icons.paint(&p, "tab-close", close.shrink(5.0), pal.fg);
        if cresp.clicked() {
            self.stuff.details = None;
            return;
        }
        y += 44.0;
        // Vista previa (la misma tarjeta, a lo ancho del panel).
        let aspect = self.stuff.aspect_of(&card);
        let ch = card::measure(&p, &card, w, aspect).min(320.0);
        let cr = Rect::from_min_size(pos2(x, y), vec2(w, ch));
        let pen = Pen { p: &p, xf: Xf::none(1.0) };
        let mut media = self.stuff.media.take();
        if let Some(m) = &mut media {
            card::paint(&pen, &mut self.icons, m, &card, cr, Look { dark: pal.dark }, 0.0, false, aspect);
        }
        self.stuff.media = media;
        y += ch + 20.0;
        // Título editable.
        let editing = self.stuff.edit.as_ref().is_some_and(|e| e.target == EditTarget::Resource(id.to_owned()));
        if editing {
            self.stuff_edit_field(ui, Rect::from_min_size(pos2(x, y), vec2(w, 26.0)), 18.0, pal);
        } else {
            let t = if item.name.is_empty() { card.title.clone() } else { item.name.clone() };
            let t = if t.is_empty() { tr("Sin título").to_owned() } else { t };
            let rr = text(&p, pos2(x, y + 13.0), Align2::LEFT_CENTER, &t, theme::snpro(18.0), pal.fg, w);
            let er = ui.interact(rr, egui::Id::unique("stuff-details-title"), Sense::click());
            if er.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Text);
            }
            if er.clicked() {
                self.stuff.edit = Some(Edit { target: EditTarget::Resource(id.to_owned()), text: item.name.clone(), focus: true });
            }
        }
        y += 40.0;
        let row = |p: &egui::Painter, y: &mut f32, k: &str, v: &str| {
            if v.is_empty() {
                return;
            }
            text(p, pos2(x, *y + 9.0), Align2::LEFT_CENTER, k, theme::ui(12.6, 500), pal.fg.gamma_multiply(0.55), 110.0);
            text(p, pos2(x + 110.0, *y + 9.0), Align2::LEFT_CENTER, v, theme::ui(12.6, 400), pal.fg, w - 110.0);
            *y += 26.0;
        };
        row(&p, &mut y, tr("Tipo"), &surf_store::type_label(&item.resource_type));
        row(&p, &mut y, tr("Fuente"), item.url().unwrap_or(""));
        let created = item.created().map(|t| t.with_timezone(&surf_store::chrono::Local).format("%d/%m/%Y %H:%M").to_string()).unwrap_or_default();
        let updated = item.updated().map(|t| t.with_timezone(&surf_store::chrono::Local).format("%d/%m/%Y %H:%M").to_string()).unwrap_or_default();
        row(&p, &mut y, tr("Creado"), &created);
        row(&p, &mut y, tr("Modificado"), &updated);
        let names: Vec<String> = spaces.iter().filter_map(|s| self.stuff.ctx_name(s).map(str::to_owned)).collect();
        row(&p, &mut y, tr("Guardado en"), &names.join(", "));
        y += 14.0;
        // Botones.
        let mut buttons: Vec<(&'static str, &'static str, &str)> = vec![("stuff.open", "ctx-open-tab", tr("Abrir como pestaña"))];
        if item.url().is_some() {
            buttons.push(("stuff.copy-url", "ctx-copy", tr("Copiar URL")));
        }
        if !item.resource_type.starts_with(surf_store::resource_type::SPACE_PREFIX) || item.resource_type == surf_store::resource_type::PDF {
            buttons.push(("stuff.explorer", "search", tr("Abrir en el Explorador")));
        }
        buttons.push(("stuff.delete", "ctx-trash", tr("Borrar de Mis cosas")));
        for (act, icon, label) in buttons {
            let b = Rect::from_min_size(pos2(x, y), vec2(w, 34.0));
            let resp = ui.interact(b, egui::Id::unique(("stuff-details-btn", act)), Sense::click());
            let danger = act == "stuff.delete";
            let col = if danger { Color32::from_rgb(220, 38, 38) } else { pal.fg };
            if resp.hovered() {
                p.rect_filled(b, 9.0, if danger { Color32::from_rgba_unmultiplied(220, 38, 38, 30) } else { pal.hover });
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            self.icons.paint(&p, icon, Rect::from_min_size(pos2(b.left() + 10.0, b.center().y - 7.5), vec2(15.0, 15.0)), col);
            text(&p, pos2(b.left() + 34.0, b.center().y), Align2::LEFT_CENTER, label, theme::ui(13.3, 500), col, w - 40.0);
            if resp.clicked() {
                self.stuff.menu_ids = vec![id.to_owned()];
                let ctx = ui.ctx().clone();
                self.stuff_action(act, 0, &ctx);
            }
            y += 38.0;
        }
    }

    // ───────────────────────── Menús ─────────────────────────

    /// Menú de una tarjeta (orden y condiciones de `resource-preview` con `origin != "homescreen"`).
    fn stuff_card_menu(&mut self, id: &str, pos: Pos2) {
        if !self.stuff.selected.contains(id) {
            self.stuff.selected.clear();
            self.stuff.select_mode = false;
        }
        let multi = self.stuff.selected.len() > 1;
        let ids: Vec<String> = if multi { self.stuff.selected.iter().cloned().collect() } else { vec![id.to_owned()] };
        let Some(r) = self.stuff.store().and_then(|s| s.get_resource(id).ok().flatten()) else { return };
        self.stuff.menu_ids = ids.clone();
        let in_space = self.stuff.view.space_id().is_some();
        let current = self.stuff.view.space_id().map(str::to_owned);
        self.stuff.menu_ctxs = self.stuff.ctxs.iter().filter(|c| Some(&c.id) != current.as_ref()).map(|c| c.id.clone()).collect();
        let ctx_items: Vec<MItem> = self.stuff.menu_ctxs.iter().enumerate().filter_map(|(k, cid)| self.stuff.ctxs.iter().find(|c| &c.id == cid).map(|c| MItem::action("stuff.add-ctx", "", format!("{} {}", c.emoji, c.name).trim().to_owned()).arg(k as u64))).collect();
        let mut items = Vec::new();
        if multi {
            items.push(MItem::action("stuff.open-all", "ctx-open-tab", tr("Abrir como pestañas")));
            items.push(MItem::sep());
            if !ctx_items.is_empty() {
                items.push(MItem::sub("ctx-plus", tr("Añadir al contexto"), ctx_items).search());
                items.push(MItem::sep());
            }
            if in_space {
                items.push(MItem::action("stuff.remove-ctx", "ctx-close", format!("{} ({})", tr("Quitar del contexto"), ids.len())).danger());
            }
            items.push(MItem::action("stuff.delete", "ctx-trash", format!("{} ({})", tr("Borrar de Mis cosas"), ids.len())).danger());
            self.kit_open_menu(ContextMenu::new(pos, items));
            return;
        }
        let url = r.url().map(str::to_owned);
        let is_space_type = r.resource_type.starts_with(surf_store::resource_type::SPACE_PREFIX);
        let is_file = !is_space_type || r.resource_type == surf_store::resource_type::PDF;
        let is_image = r.resource_type.starts_with("image/");
        let has_title = !r.name.trim().is_empty();
        items.push(MItem::action("stuff.open", "ctx-open-tab", tr("Abrir como pestaña")).tag("", true));
        items.push(MItem::action("stuff.mini", "ctx-mini-browser", tr("Mininavegador")).tag(tr("shift +"), true));
        items.push(MItem::action("stuff.details", "ctx-details", tr("Ver detalles")).tag(tr("alt +"), true));
        items.push(MItem::sep());
        if !ctx_items.is_empty() {
            items.push(MItem::sub("ctx-plus", tr("Añadir al contexto"), ctx_items).search());
            items.push(MItem::sep());
        }
        items.push(MItem::action("stuff.select", "ctx-select", tr("Seleccionar")));
        if url.is_some() {
            items.push(MItem::action("stuff.copy-url", "ctx-copy", tr("Copiar URL")));
        }
        items.push(MItem::action("stuff.chat", "ctx-chat", tr("Usar en el chat")));
        if is_file {
            items.push(MItem::action("stuff.explorer", "search", tr("Abrir en el Explorador")));
        }
        items.push(MItem::sep());
        if !(is_image) || !has_title {
            items.push(MItem::action("stuff.edit-title", "ctx-rename", if has_title { tr("Editar título") } else { tr("Añadir título") }));
        }
        if in_space {
            items.push(MItem::sub("ctx-trash", tr("Borrar"), vec![MItem::action("stuff.remove-ctx", "ctx-close", tr("Quitar del contexto")).danger(), MItem::action("stuff.delete", "ctx-trash", tr("Borrar de Mis cosas")).danger()]).danger());
        } else {
            items.push(MItem::action("stuff.delete", "ctx-trash", tr("Borrar de Mis cosas")).danger());
        }
        self.kit_open_menu(ContextMenu::new(pos, items));
    }

    /// Menú de un contexto (fila de la columna o tarjeta de contexto).
    fn stuff_folder_menu(&mut self, id: &str, pos: Pos2) {
        let pinned = self.stuff.ctxs.iter().find(|c| c.id == id).is_some_and(|c| c.pinned);
        self.stuff.menu_ids = vec![id.to_owned()];
        let items = vec![
            MItem::action("stuff.ctx-open", "ctx-open-tab", tr("Abrir contexto")),
            MItem::action("stuff.ctx-ask", "ctx-chat", tr("Preguntar al contexto")),
            MItem::sep(),
            MItem::action("stuff.ctx-pin", if pinned { "ctx-unpin" } else { "ctx-pin" }, if pinned { tr("Desfijar") } else { tr("Fijar") }),
            MItem::action("stuff.ctx-rename", "ctx-rename", tr("Renombrar")),
            MItem::action("stuff.ctx-delete", "ctx-trash", tr("Borrar de Mis cosas")).danger(),
        ];
        self.kit_open_menu(ContextMenu::new(pos, items));
    }

    /// Menú del fondo de la rejilla.
    fn stuff_bg_menu(&mut self, pos: Pos2) {
        let mut items = vec![MItem::action("stuff.new-note", "note-new", tr("Nueva nota")), MItem::action("stuff.new-context", "ctx-new-context", tr("Nuevo contexto"))];
        if !self.stuff.items.is_empty() {
            items.push(MItem::sep());
            items.push(MItem::action("stuff.select-all", "ctx-select", tr("Seleccionar todo")));
        }
        self.kit_open_menu(ContextMenu::new(pos, items));
    }

    /// Acciones de los menús y desplegables de Mis cosas (`stuff.*`), llamadas desde `kit_action`.
    pub(crate) fn stuff_action(&mut self, id: &str, arg: u64, ctx: &egui::Context) {
        let ids = self.stuff.menu_ids.clone();
        let first = ids.first().cloned().unwrap_or_default();
        match id {
            "stuff.filter" => {
                let all = [KindFilter::Links, KindFilter::Media, KindFilter::Notes, KindFilter::Surflets, KindFilter::Files, KindFilter::Contexts];
                self.stuff.filter = if arg == 0 { None } else { all.get(arg as usize - 1).copied() };
                self.stuff.dirty = true;
                self.stuff.scroll = 0.0;
            }
            "stuff.sort" => {
                self.stuff.sort = [SortBy::AddedToSpace, SortBy::Updated, SortBy::Created, SortBy::SourcePublished].get(arg as usize).copied();
                self.stuff.dirty = true;
            }
            "stuff.order" => {
                self.stuff.order = Some(if arg == 1 { Order::Asc } else { Order::Desc });
                self.stuff.dirty = true;
            }
            "stuff.layout" => {
                let key = self.stuff.view_key_pub();
                self.stuff.layout_override.insert(key, if arg == 1 { Layout::Grid } else { Layout::Masonry });
            }
            "stuff.open" => {
                if let Some(item) = self.stuff.items.iter().find(|i| i.id() == first).cloned() {
                    self.stuff_open_item(&item, true);
                } else if let Some(card) = self.stuff.store().map(|s| crate::desktop::source::resource_card(Some(s), &first)) {
                    let item = Item::Resource { id: first.clone(), card, created: String::new(), updated: String::new() };
                    self.stuff_open_item(&item, true);
                }
            }
            "stuff.open-all" => {
                for i in self.stuff.items.clone().iter().filter(|i| ids.iter().any(|x| x == i.id())) {
                    self.stuff_open_item(i, false);
                }
            }
            "stuff.mini" => self.stuff_mini_browser(&first),
            "stuff.details" => self.stuff.details = Some(first),
            "stuff.select" => {
                self.stuff.selected.insert(first);
                self.stuff.select_mode = true;
            }
            "stuff.select-all" => {
                self.stuff.selected = self.stuff.items.iter().filter(|i| matches!(i, Item::Resource { .. })).map(|i| i.id().to_owned()).collect();
                self.stuff.select_mode = true;
            }
            "stuff.copy-url" => {
                let url = self.stuff.store().and_then(|s| s.get_resource(&first).ok().flatten()).and_then(|r| r.url().map(str::to_owned));
                if let Some(u) = url {
                    crate::kit::clipboard_set_text(self.main_hwnd, &u);
                    ctx.copy_text(u);
                    self.kit.toasts.success(tr("¡URL copiada al portapapeles!"));
                }
            }
            "stuff.explorer" => {
                if let Some(path) = self.stuff.store().and_then(|s| s.get_resource(&first).ok().flatten()).map(|r| r.path).filter(|p| p.exists()) {
                    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
                }
            }
            "stuff.chat" => {
                self.stuff_close();
                self.chat_use_resources(&ids);
            }
            "stuff.edit-title" => {
                let name = self.stuff.store().and_then(|s| s.get_resource(&first).ok().flatten()).map(|r| r.name).unwrap_or_default();
                self.stuff.edit = Some(Edit { target: EditTarget::Resource(first), text: name, focus: true });
            }
            "stuff.add-ctx" => {
                let Some(space) = self.stuff.menu_ctxs.get(arg as usize).cloned() else { return };
                let ok = self.stuff.store().is_some_and(|s| data::add_to_space(s, &space, &ids).is_ok());
                if ok {
                    self.kit.toasts.success(tr("Añadido al contexto"));
                    self.stuff.changed();
                } else {
                    self.kit.toasts.error(tr("No se pudo añadir al contexto"));
                }
            }
            "stuff.remove-ctx" => {
                if let Some(space) = self.stuff.view.space_id().map(str::to_owned) {
                    if self.stuff.store().is_some_and(|s| data::remove_from_space(s, &space, &ids).is_ok()) {
                        self.kit.toasts.success(tr("¡Elementos quitados!"));
                        self.stuff.selected.clear();
                        self.stuff.changed();
                    }
                }
            }
            "stuff.delete" => self.stuff_ask_delete(ids),
            "stuff.new-note" => {
                let id = self.stuff.store().and_then(|s| s.create_note(None, None).ok()).map(|n| n.id);
                if let Some(id) = id {
                    if let Some(space) = self.stuff.view.space_id().map(str::to_owned) {
                        let _ = self.stuff.store().map(|s| data::add_to_space(s, &space, std::slice::from_ref(&id)));
                    }
                    self.stuff_close();
                    self.new_tab(&format!("surf://resource/{id}"), true);
                }
            }
            "stuff.new-context" => self.stuff_new_context(),
            "stuff.ctx-open" => self.stuff.set_view(View::Space(first)),
            "stuff.ctx-ask" => {
                self.stuff_close();
                self.chat_use_space(Some(&first));
            }
            "stuff.ctx-pin" => {
                let pinned = self.stuff.ctxs.iter().find(|c| c.id == first).is_some_and(|c| c.pinned);
                let _ = self.stuff.store().map(|s| data::set_context_pinned(s, &first, !pinned));
                self.stuff.changed();
            }
            "stuff.ctx-rename" => {
                let name = self.stuff.ctx_name(&first).unwrap_or_default().to_owned();
                self.stuff.edit = Some(Edit { target: EditTarget::Context(first), text: name, focus: true });
            }
            "stuff.ctx-delete" => {
                self.stuff.confirm = Some(Dialog::new(tr("Borrar contexto"), &[tr("¿Seguro que quieres borrar este contexto?")], tr("Borrar"), Confirm::DeleteContext(first)));
            }
            "stuff.hist-open" => {
                if let Some(u) = ids.get(1).cloned() {
                    self.new_tab(&u, true);
                    self.stuff_close();
                }
            }
            "stuff.hist-mini" => {
                if let Some(u) = ids.get(1).cloned() {
                    self.mini_open(&u);
                }
            }
            "stuff.hist-copy" => {
                if let Some(u) = ids.get(1).cloned() {
                    crate::kit::clipboard_set_text(self.main_hwnd, &u);
                    ctx.copy_text(u);
                    self.kit.toasts.success(tr("¡URL copiada al portapapeles!"));
                }
            }
            "stuff.hist-save-ctx" => {
                let (Some(u), Some(space)) = (ids.get(1).cloned(), self.stuff.menu_ctxs.get(arg as usize).cloned()) else { return };
                let title = self.stuff.store().and_then(|s| s.get_history_entry(&first).ok().flatten()).and_then(|e| e.title).unwrap_or_default();
                let res = self.stuff.store().and_then(|s| data::save_page(s, &data::PageInfo { url: u, title, extract: None }).ok().map(|sv| data::add_to_space(s, &space, &[sv.resource.id]).is_ok()));
                if res == Some(true) {
                    self.kit.toasts.success(tr("¡Guardado en el contexto!"));
                    self.stuff.changed();
                }
            }
            "stuff.hist-delete" => {
                if self.stuff.store().is_some_and(|s| s.delete_history_entry(&first).is_ok()) {
                    self.stuff.dirty = true;
                }
            }
            _ => self.mark(&format!("Mis cosas: acción desconocida {id}")),
        }
    }

    fn stuff_ask_delete(&mut self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        let title = if n == 1 { tr("Borrar 1 elemento").to_owned() } else { format!("{} {n} {}", tr("Borrar"), tr("elementos")) };
        let msg = if n == 1 { tr("¿Seguro que quieres borrar 1 elemento de Mis cosas?").to_owned() } else { format!("{} {n} {}", tr("¿Seguro que quieres borrar"), tr("elementos de Mis cosas?")) };
        let mut d = Dialog::new(&title, &[&msg], tr("Quitar"), Confirm::DeleteResources(ids));
        d.cancel = tr("Cancelar").into();
        self.stuff.confirm = Some(d);
    }

    fn stuff_confirmed(&mut self, c: Confirm) {
        match c {
            Confirm::DeleteResources(ids) => {
                let ok = self.stuff.store().is_some_and(|s| data::delete(s, &ids).is_ok());
                if ok {
                    self.kit.toasts.success(if ids.len() > 1 { tr("¡Elementos borrados!") } else { tr("¡Recurso borrado!") });
                    if self.stuff.details.as_ref().is_some_and(|d| ids.contains(d)) {
                        self.stuff.details = None;
                    }
                    self.stuff.selected.clear();
                    self.stuff.select_mode = false;
                } else {
                    self.kit.toasts.error(tr("No se ha podido borrar"));
                }
                self.stuff.changed();
            }
            Confirm::DeleteContext(id) => {
                if self.stuff.store().is_some_and(|s| data::delete_context(s, &id).is_ok()) {
                    self.kit.toasts.success(tr("¡Contexto eliminado!"));
                    if self.stuff.view.space_id() == Some(id.as_str()) {
                        self.stuff.set_view(View::Library);
                    }
                } else {
                    self.kit.toasts.error(tr("No se ha podido borrar el contexto"));
                }
                self.stuff.changed();
            }
            Confirm::UnsaveTab(tab, rid) => self.stuff_unsave(tab, &rid),
        }
    }

    /// Abrir un elemento: enlace → pestaña; nota → su pestaña de nota; imagen/archivo → visor (hoy `file:///`);
    /// contexto → su vista.
    pub(crate) fn stuff_open_item(&mut self, item: &Item, active: bool) {
        match item {
            Item::Space { id, .. } => self.stuff.set_view(View::Space(id.clone())),
            Item::History { url, .. } => {
                self.new_tab(url, active);
                if active {
                    self.stuff_close();
                }
            }
            Item::Resource { id, card, .. } => {
                let url = match card.kind {
                    CardKind::Note => Some(format!("surf://resource/{id}")),
                    CardKind::Link => card.url.clone(),
                    // GANCHO: visor `surf://resource/<id>` para imágenes y archivos (lo mismo que hace el escritorio).
                    _ => card.path.as_ref().filter(|p| p.is_file()).map(|p| format!("file:///{}", p.display().to_string().replace('\\', "/"))),
                };
                if let Some(u) = url {
                    self.new_tab(&u, active);
                    if active {
                        self.stuff_close();
                    }
                }
            }
        }
    }

    /// Mininavegador (`mini/`): enlaces, imágenes y archivos; Mis cosas se cierra para que se vea. Las notas y los
    /// contextos se abren como siempre.
    pub(crate) fn stuff_mini_browser(&mut self, id: &str) {
        let url = self.stuff.items.iter().find(|i| i.id() == id).and_then(|i| match i {
            Item::History { url, .. } => Some(url.clone()),
            _ => None,
        });
        let opened = match url {
            Some(u) => {
                self.mini_open(&u);
                true
            }
            None => self.mini_open_resource(id),
        };
        if opened {
            self.stuff_close();
            return;
        }
        if let Some(item) = self.stuff.items.iter().find(|i| i.id() == id).cloned() {
            self.stuff_open_item(&item, false);
        }
    }

    /// Abre Mis cosas con los detalles de un recurso (escritorio y bloc de notas: «Ver detalles»).
    pub(crate) fn stuff_open_details(&mut self, id: &str) {
        self.stuff_open(None);
        self.stuff.details = Some(id.to_owned());
    }

    /// Abre Mis cosas editando el título de un recurso (escritorio: «Editar título»).
    pub(crate) fn stuff_edit_title(&mut self, id: &str) {
        self.stuff_open_details(id);
        let name = self.stuff.store().and_then(|s| s.get_resource(id).ok().flatten()).map(|r| r.name).unwrap_or_default();
        self.stuff.edit = Some(Edit { target: EditTarget::Resource(id.to_owned()), text: name, focus: true });
    }

    // ───────────────────────── Arrastre ─────────────────────────

    fn stuff_drag_update(&mut self, ui: &mut egui::Ui, full: Rect, d: Rect) {
        let Some(mut dr) = self.stuff.drag.take() else { return };
        let (pos, down, released) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.any_released()));
        if let Some(q) = pos {
            dr.pos = q;
        }
        if !dr.active && dr.pos.distance(dr.start) > 6.0 {
            dr.active = true;
        }
        if dr.active {
            Self::stuff_drag_ghost(ui.ctx(), &dr);
        }
        if released || !down {
            if dr.active && !d.contains(dr.pos) {
                self.stuff_drop_outside(&dr, full);
            }
            return;
        }
        self.stuff.drag = Some(dr);
    }

    /// Fantasma del arrastre: una pastilla con el número de elementos junto al ratón.
    pub(super) fn stuff_drag_ghost(ctx: &egui::Context, dr: &Drag) {
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("stuff-drag-ghost")));
        let label = if dr.ids.len() == 1 { tr("1 elemento").to_owned() } else { format!("{} {}", dr.ids.len(), tr("elementos")) };
        let g = crate::kit::text(ctx, &label, theme::ui(13.0, 500), Color32::WHITE, 0.0, None);
        let r = Rect::from_min_size(dr.pos + vec2(12.0, 12.0), g.size() + vec2(20.0, 12.0));
        p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(2, 132, 199, 230));
        p.galley(r.min + vec2(10.0, 6.0), g, Color32::WHITE);
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        ctx.request_repaint();
    }

    /// Soltar fuera del cajón: sobre la barra lateral → se abren como pestañas; sobre el escritorio → tarjetas.
    fn stuff_drop_outside(&mut self, dr: &Drag, full: Rect) {
        let side_w = if self.sidebar_hidden { 0.0 } else { self.kit.side_w };
        if dr.pos.x <= full.left() + side_w {
            for id in &dr.ids {
                if let Some(item) = self.stuff.items.iter().find(|i| i.id() == id).cloned() {
                    self.stuff_open_item(&item, false);
                }
            }
            return;
        }
        if self.desk.visible() {
            for (n, id) in dr.ids.iter().enumerate() {
                // Varias a la vez: una al lado de otra (4 celdas de 60 px), no apiladas en la misma celda.
                self.desk.add_existing(id, Some(dr.pos + vec2(n as f32 * 240.0, 0.0)));
            }
            self.kit.toasts.success(tr("Añadido al escritorio"));
        }
    }

    /// Archivos soltados desde el Explorador encima del cajón: se guardan (`drag/local`).
    fn stuff_dropped_files(&mut self, ctx: &egui::Context, d: Rect) {
        let files: Vec<std::path::PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| p.is_file()).collect());
        let over = ctx.input(|i| i.pointer.latest_pos()).is_none_or(|q| d.contains(q));
        if files.is_empty() || !over {
            return;
        }
        let n = files.len();
        let mut ok = 0;
        for f in files {
            if self.stuff_save_file(&f, "drag/local", false).is_some() {
                ok += 1;
            }
        }
        if ok > 0 {
            self.kit.toasts.success(if n > 1 { tr("¡Recursos guardados!") } else { tr("¡Guardado en Mis cosas!") });
        }
    }
}

impl super::Stuff {
    pub fn view_key_pub(&self) -> String {
        self.view_key()
    }
}

/// Imagen de la cabecera. En cristal se desvanece hacia abajo (`.55 → 0`) para que el cristal siga a la vista y no
/// quede un bloque opaco encima de la rejilla translúcida.
fn header_image(p: &egui::Painter, h: Rect, tex: egui::TextureId, uv: Rect, glass: bool) {
    if !glass {
        p.add(egui::epaint::RectShape::filled(h, 0.0, Color32::WHITE).with_texture(tex, uv));
        return;
    }
    let (top, bot) = (Color32::from_white_alpha(140), Color32::TRANSPARENT);
    let mut mesh = egui::Mesh::with_texture(tex);
    mesh.vertices.push(egui::epaint::Vertex { pos: h.left_top(), uv: uv.left_top(), color: top });
    mesh.vertices.push(egui::epaint::Vertex { pos: h.right_top(), uv: uv.right_top(), color: top });
    mesh.vertices.push(egui::epaint::Vertex { pos: h.left_bottom(), uv: uv.left_bottom(), color: bot });
    mesh.vertices.push(egui::epaint::Vertex { pos: h.right_bottom(), uv: uv.right_bottom(), color: bot });
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}

fn fade(p: &egui::Painter, r: Rect, c: Color32, top: bool) {
    let (a, b) = if top { (c, Color32::TRANSPARENT) } else { (Color32::TRANSPARENT, c) };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(r.left_top(), a);
    mesh.colored_vertex(r.right_top(), a);
    mesh.colored_vertex(r.left_bottom(), b);
    mesh.colored_vertex(r.right_bottom(), b);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}

/// Columnas de la mampostería de Mis cosas según el ancho del contenedor (xl ≥ 1701 → 5…), como `stuff_grid`.
fn history_cols(w: f32) -> usize {
    match w {
        w if w >= 1701.0 => 5,
        w if w >= 1201.0 => 4,
        w if w >= 901.0 => 3,
        w if w >= 601.0 => 2,
        _ => 1,
    }
}
