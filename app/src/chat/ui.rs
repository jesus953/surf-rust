//! Interfaz del chat que no es el campo de texto (ese lo dibuja `notes/chat.rs`): fila de contexto (spec 08, `08b`:
//! píldoras de 36 px, radio 11, borde `rgb(229,231,235)`, texto 12.25 px peso 500; a la derecha vaciar / añadir /
//! cerrar de 28×28), su menú «+» (selector de contexto) y la burbuja con el icono del primer elemento.
use eframe::egui;
use egui::{pos2, vec2, Color32, Rect, Sense};

use super::context::{self, Item};
use crate::i18n::tr;
use crate::kit::dropdown::{Dropdown, Entry, Glyph, Row};
use crate::kit::tooltip::Kind as Tip;
use crate::kit::{rgba, rrect};
use crate::App;

const PILL_H: f32 = 36.0;
const BTN: f32 = 28.0;

impl App {
    fn chat_dark(&self) -> bool {
        self.tk.dark || (self.tk.glass && self.tk.fg.r() > 128)
    }

    /// Texto de una píldora.
    fn chat_item_label(&self, it: &Item) -> String {
        match it {
            Item::ActiveTab => match self.tabs.get(self.active).filter(|_| !self.desk.visible()) {
                Some(t) => t.label().to_owned(),
                None => tr("No hay ninguna pestaña activa").to_owned(),
            },
            Item::Tab { title, .. } => title.clone(),
            Item::Resource { title, .. } if title.is_empty() => tr("Sin título").to_owned(),
            Item::Resource { title, .. } => title.clone(),
            Item::Space { name, .. } => name.clone(),
            Item::Everything => tr("Todas mis cosas").to_owned(),
            Item::Screenshot { .. } => tr("Captura de pantalla").to_owned(),
        }
    }

    /// Favicon de la pestaña del elemento, si tiene.
    fn chat_item_favicon(&self, it: &Item) -> Option<egui::TextureHandle> {
        let tab = match it {
            Item::ActiveTab if !self.desk.visible() => self.tabs.get(self.active),
            Item::Tab { id, .. } => self.tab_index(*id).and_then(|i| self.tabs.get(i)),
            _ => None,
        };
        tab.and_then(|t| t.favicon.clone())
    }

    fn chat_paint_item_icon(&mut self, p: &egui::Painter, it: &Item, r: Rect, tint: Color32) {
        // Captura: su miniatura (Surf: la vista previa de la imagen como icono del elemento).
        if let Item::Screenshot { id } = it {
            if let Some(tex) = self.chat.shots.iter().find(|s| s.id == *id).and_then(|s| s.thumb.clone()) {
                let r = r.expand(2.0);
                p.add(egui::epaint::RectShape::filled(r, 3.0, Color32::WHITE).with_texture(tex.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
                return;
            }
        }
        match self.chat_item_favicon(it) {
            Some(tex) => {
                p.image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => self.icons.paint(p, it.icon(), crate::kit::snap(r), tint),
        }
    }

    /// Icono de la burbuja de contexto (el del primer elemento; vacío → el de la nota).
    pub(crate) fn chat_paint_bubble(&mut self, p: &egui::Painter, bubble: Rect, fg: Color32) {
        let r = Rect::from_center_size(bubble.center(), vec2(14.0, 14.0));
        match self.chat.items.first().cloned() {
            Some(it) => self.chat_paint_item_icon(p, &it, r, fg),
            None => self.icons.paint(p, "note-doc", crate::kit::snap(r), fg),
        }
    }

    /// Fila de contexto encima del campo de chat. `row` = caja de la fila (ancho del campo, 36 de alto).
    pub(crate) fn chat_context_row(&mut self, ctx: &egui::Context, body: Rect, row: Rect) {
        if !self.chat.row_open || !body.contains(row.center()) {
            return;
        }
        let dark = self.chat_dark();
        let (fill, edge, ink) = if dark {
            (Color32::from_rgb(38, 38, 38), rgba(255, 255, 255, 0.14), Color32::from_rgb(235, 235, 235))
        } else {
            (Color32::WHITE, Color32::from_rgb(229, 231, 235), Color32::from_rgb(3, 24, 74))
        };
        let items = self.chat.items.clone();
        let labels: Vec<String> = items.iter().map(|i| self.chat_item_label(i)).collect();
        let font = crate::theme::inter(12.25, 500);
        let btns = Rect::from_min_max(pos2(row.right() - 4.2 - (BTN * 3.0 + 7.0), row.top()), pos2(row.right() - 4.2, row.top() + BTN));
        let pills_clip = Rect::from_min_max(row.min, pos2(btns.left() - 14.0, row.bottom()));
        let mut remove: Option<usize> = None;
        let (mut clear, mut add, mut close) = (false, false, false);
        let id = egui::Id::unique("surf-chat-context-row");
        let mut holes: Vec<(Rect, f32)> = Vec::new();
        egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(row.min).constrain(false).fade_in(false).show(ctx, |ui| {
            ui.set_clip_rect(body);
            ui.allocate_rect(row, Sense::hover());
            let p = ui.painter().clone();
            let mut x = row.left();
            for (k, (it, label)) in items.iter().zip(&labels).enumerate() {
                let g = crate::kit::text(ctx, label, font.clone(), ink, 0.0, Some(220.0));
                let w = (10.5 + 14.0 + 7.0 + g.size().x + 10.5 + 18.0).max(40.0);
                let pill = Rect::from_min_size(pos2(x, row.top()), vec2(w, PILL_H));
                if pill.left() >= pills_clip.right() - 24.0 {
                    break;
                }
                let pill = pill.intersect(pills_clip);
                let resp = ui.interact(pill, ui.scope_id().with(("pill", k)), Sense::hover());
                let pp = p.with_clip_rect(pills_clip.intersect(body));
                rrect(&pp, pill, 11.0, fill, Some((1.0, edge)));
                self.chat_paint_item_icon(&pp, it, Rect::from_min_size(pos2(pill.left() + 10.5, pill.center().y - 7.0), vec2(14.0, 14.0)), ink);
                pp.galley(pos2(pill.left() + 31.5, pill.center().y - g.size().y / 2.0), g, ink);
                // Quitar (aparece al pasar por encima).
                let xr = Rect::from_center_size(pos2(pill.right() - 14.0, pill.center().y), vec2(16.0, 16.0));
                let xresp = ui.interact(xr, ui.scope_id().with(("pill-x", k)), Sense::click());
                if resp.hovered() || xresp.hovered() {
                    if xresp.hovered() {
                        rrect(&pp, xr, 5.0, rgba(128, 128, 128, 0.2), None);
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    self.icons.paint(&pp, "chat-context-close", crate::kit::snap(xr.shrink(3.0)), ink.gamma_multiply(0.7));
                    self.kit.tips.offer(Tip::Button, xresp.id, xr, xresp.hovered(), false, tr("Quitar del contexto"));
                }
                if xresp.clicked() {
                    remove = Some(k);
                }
                holes.push((pill, 11.0));
                x = pill.right() + 7.0;
            }
            if items.is_empty() {
                let g = crate::kit::text(ctx, tr("Sin contexto"), font.clone(), ink.gamma_multiply(0.6), 0.0, None);
                p.galley(pos2(row.left() + 4.0, row.center().y - g.size().y / 2.0), g, ink);
            }
            // Vaciar, añadir, cerrar.
            for (n, (icon, tip)) in [("chat-context-clear", tr("Vaciar el contexto")), ("plus-small", tr("Añadir contexto")), ("chat-context-close", tr("Cerrar"))].into_iter().enumerate() {
                let r = Rect::from_min_size(pos2(btns.left() + n as f32 * (BTN + 3.5), btns.top()), vec2(BTN, BTN));
                let resp = ui.interact(r, ui.scope_id().with(("btn", n)), Sense::click());
                if resp.hovered() {
                    rrect(&p, r, 8.0, rgba(128, 128, 128, 0.15), None);
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                self.icons.paint(&p, icon, crate::kit::snap(Rect::from_center_size(r.center(), vec2(14.0, 14.0))), ink.gamma_multiply(if resp.hovered() { 1.0 } else { 0.6 }));
                self.kit.tips.offer(Tip::Button, resp.id, r, resp.hovered(), resp.is_pointer_button_down_on(), tip);
                if resp.clicked() {
                    match n {
                        0 => clear = true,
                        1 => add = true,
                        _ => close = true,
                    }
                }
                holes.push((r, 8.0));
            }
        });
        self.overlays.extend(holes);
        if items.is_empty() {
            self.overlays.push((Rect::from_min_size(row.min, vec2(120.0, PILL_H)), 0.0));
        }
        if let Some(k) = remove {
            if k < self.chat.items.len() {
                self.chat.items.remove(k);
            }
        }
        if clear {
            self.chat.items.clear();
        }
        if close {
            self.chat.row_open = false;
        }
        if add {
            let anchor = Rect::from_min_size(pos2(btns.left() + BTN + 3.5, btns.top()), vec2(BTN, BTN));
            self.chat_open_add_menu(anchor);
        }
    }

    /// Selector de contexto (menú del botón «+»): «Contexto activo», «Todas mis cosas» y una fila por pestaña.
    fn chat_open_add_menu(&mut self, anchor: Rect) {
        let mut rows = vec![
            Row::Entry(Entry::new("chat.ctx-active", Glyph::Icon("ctxpicker-active-context"), tr("Contexto activo"))),
            Row::Entry(Entry::new("chat.ctx-all", Glyph::Icon("ctxpicker-all-stuff"), tr("Todas mis cosas"))),
            // Surf: «Add Screenshot» junto a «Add Context».
            Row::Entry(Entry::new("chat.shot", Glyph::Icon("ctx-image"), tr("Captura de pantalla")).disabled(self.desk.visible() || self.active_web().is_none())),
            Row::Separator,
        ];
        self.chat.menu_tabs = self.tabs.iter().map(|t| (t.id, t.label().to_owned())).collect();
        for (i, (_, title)) in self.chat.menu_tabs.iter().enumerate() {
            rows.push(Row::Entry(Entry::new("chat.ctx-tab", Glyph::Icon("favicon-globe"), title.clone()).arg(i as u64).side(tr("Pestaña"))));
        }
        let d = Dropdown::new(anchor, rows).search(tr("Busca en pestañas o en Mis cosas"));
        self.kit_open_dropdown(d);
    }

    /// Filas elegidas en los menús del chat (`chat.*`, desde `kit_action`).
    pub(crate) fn chat_action(&mut self, id: &str, arg: u64, _ctx: &egui::Context) {
        if id.starts_with("chat.prompt-") {
            return self.chat_prompts_action(id, arg);
        }
        if id.starts_with("chat.vision-") {
            return self.chat_vision_action(id, arg, _ctx);
        }
        if id == "chat.shot" {
            return self.chat_shot_start();
        }
        match id {
            "chat.ctx-active" => {
                let scope = self.desk.scope().to_owned();
                let space = (!scope.is_empty() && !scope.starts_with("$$")).then_some(scope);
                let item = match space.and_then(|s| self.chat.store().and_then(|st| st.get_space(&s).ok().flatten()).map(|sp| (s, sp.name().to_owned()))) {
                    Some((id, name)) => Item::Space { id, name },
                    None => Item::Everything,
                };
                context::add(&mut self.chat.items, item);
            }
            "chat.ctx-all" => context::add(&mut self.chat.items, Item::Everything),
            "chat.ctx-tab" => {
                if let Some((tid, title)) = self.chat.menu_tabs.get(arg as usize).cloned() {
                    context::add(&mut self.chat.items, Item::Tab { id: tid, title });
                }
            }
            _ => {}
        }
        self.chat.row_open = true;
    }
}

