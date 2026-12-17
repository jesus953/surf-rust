//! Pestañas horizontales (`tabs_orientation: "horizontal"`, spec 28 y `.app-contents.horizontalTabs` de
//! `spec/css/01-chrome.css`): una sola barra de 50 px arriba (sin barra superior ni lateral) con, de izquierda a
//! derecha: ☰ · ← · → · ⟳ · extensiones, el chip del contexto, las fijadas (cuadrados de 40), un separador, las
//! pestañas del contexto (292 px, 264 como mínimo), y a la derecha «+», el panel de notas, Mis cosas y los botones de
//! la ventana. La página ocupa el resto (desde y = 50, a todo el ancho).
use eframe::egui;
use egui::{pos2, vec2, Color32, Rect, Sense};

use crate::shapes::squircle;
use crate::theme::{ui as uifont, BTN};
use crate::{ellipsize, ellipsize_ls, App};

/// Alto de la barra horizontal.
pub const BAR_H: f32 = 50.0;
const TAB_W_MAX: f32 = 292.0;
const TAB_W_MIN: f32 = 264.0;
const TAB_GAP: f32 = 5.25;
/// Ancho del grupo de la derecha (`.sidebar-meta`, 283.9) y su margen izquierdo (14).
const META_W: f32 = 283.9;

impl App {
    pub(crate) fn horizontal(&self) -> bool {
        !self.settings.vertical_tabs()
    }

    /// Pinta la barra horizontal en `bar` (arriba, 50 px).
    pub(crate) fn ctx_hbar(&mut self, ui: &mut egui::Ui, full: Rect, bar: Rect, ctx: &egui::Context) {
        let tk = self.tk.clone();
        let p = ui.painter().clone();
        self.paint_panel(&p, full, bar, None);
        if self.tk.glass {
            p.line_segment([bar.left_bottom(), bar.right_bottom()], egui::Stroke::new(1.0, tk.line));
        }
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        // Zona libre: mover la ventana y doble clic para maximizar.
        let drag = ui.interact(bar, ui.scope_id().with("hbar-drag"), Sense::click_and_drag());
        if drag.double_clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        } else if drag.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.secondary_clicked() {
            self.kit_sidebar_menu(drag.interact_pointer_pos().unwrap_or(bar.center()));
        }
        let at = |x: f32, y: f32| Rect::from_min_size(pos2(bar.left() + x, bar.top() + y), vec2(BTN, BTN));

        // 1. Navegación (sin el botón de la barra lateral, que aquí no existe).
        if self.tool_button(ui, at(7.0, 9.0), "topbar-menu", true, "menu").clicked() {
            self.open_settings(ctx);
        }
        let (can_b, can_f) = self.tabs.get(self.active).filter(|_| !self.desk.visible()).map(|t| (t.can_back, t.can_forward)).unwrap_or_default();
        if self.tool_button(ui, at(39.0, 9.0), "nav-back", can_b, "back").clicked() {
            if let Some(w) = self.active_web() {
                w.back();
            }
        }
        if self.tool_button(ui, at(71.0, 9.0), "nav-forward", can_f, "fwd").clicked() {
            if let Some(w) = self.active_web() {
                w.forward();
            }
        }
        if self.tool_button(ui, at(103.0, 9.0), "nav-reload", true, "reload").clicked() {
            self.reload_active();
        }
        let ext_r = Rect::from_min_size(pos2(bar.left() + 135.0, bar.top() + 9.6), vec2(30.8, 30.8));
        if self.tool_button(ui, ext_r, "topbar-extensions", true, "ext").clicked() {
            self.ext_button(ext_r);
        }
        self.ext.button = ext_r;

        // 2. Chip del contexto: fondo del contexto, emoji 21, nombre (máx. 106) y el desplegable 21×21.
        let (_, name) = self.ctx_label();
        let name_w = crate::kit::text(ctx, &name, uifont(14.7, 450), Color32::BLACK, 0.0, None).size().x.min(106.2) + 7.7;
        let chip = Rect::from_min_size(pos2(bar.left() + 172.8, bar.top() + 6.8), vec2(7.0 + 21.0 + 3.5 + name_w + 5.25 + 21.0 + 7.0, 36.5));
        self.scopes.selector_rect = Some(chip);
        match &self.wall {
            Some(wl) => {
                let s = wl.sharp.resolution_vec2();
                let (rr, ir) = (chip.width() / chip.height(), s.x / s.y);
                let uv = if ir > rr { Rect::from_min_max(pos2(0.5 - rr / ir / 2.0, 0.0), pos2(0.5 + rr / ir / 2.0, 1.0)) } else { Rect::from_min_max(pos2(0.0, 0.5 - ir / rr / 2.0), pos2(1.0, 0.5 + ir / rr / 2.0)) };
                p.add(egui::epaint::RectShape::filled(chip, 12.0, Color32::WHITE).with_texture(wl.sharp.id(), uv));
            }
            None => {
                p.rect_filled(chip, 12.0, tk.tab_pinned);
            }
        }
        let title = Rect::from_min_max(pos2(chip.left() + 3.0, chip.top() + 7.0), pos2(chip.right() - 4.0, chip.bottom() - 4.0));
        // Como en la barra lateral: `--base-color` → transparente, difuminado, y solo con fondo de escritorio.
        if self.wall.is_some() {
            p.add(crate::render::soft::blurred_hgradient(title, self.base_color(), 3.3));
        }
        let icon = Rect::from_min_size(pos2(chip.left() + 7.0, chip.center().y - 10.5), vec2(21.0, 21.0));
        self.ctx_paint_icon(&p, icon, 15.4);
        let name_r = Rect::from_min_size(pos2(icon.right() + 3.5, chip.center().y - 11.2), vec2(name_w, 22.4));
        let trig = Rect::from_min_size(pos2(chip.right() - 7.0 - 21.0, chip.center().y - 10.5), vec2(21.0, 21.0));
        let hit = Rect::from_min_max(chip.min, pos2(trig.left() - 1.0, chip.bottom()));
        if !self.ctx_selector_name(ui, hit, name_r.shrink2(vec2(3.85, 0.0))) {
            let name_fg = self.ctx_name_fg();
            let g = ellipsize(&p, &name, uifont(14.7, 450), name_fg, 106.2);
            p.galley(pos2(name_r.left() + 3.85, name_r.center().y - g.size().y / 2.0), g, name_fg);
        }
        let tresp = ui.interact(trig, ui.scope_id().with("hbar-ctx-drop"), Sense::click());
        let trig_bg = if tk.dark { self.base_color().gamma_multiply(if tresp.hovered() { 0.95 } else { 0.8 }) } else { Color32::from_rgba_unmultiplied(238, 211, 243, if tresp.hovered() { 190 } else { 140 }) };
        p.rect_filled(trig, 7.9, trig_bg);
        self.icons.paint(&p, "chevron-down", trig.shrink(2.1), tk.fg.gamma_multiply(0.8));
        if tresp.clicked() {
            self.ctx_open_switcher(trig);
        }

        // 3. Fijadas: cuadrados de 40 con el favicon.
        let mut x = chip.right() + 14.0;
        let mut activate: Option<usize> = None;
        let mut close: Option<usize> = None;
        let pinned: Vec<usize> = (0..self.tabs.len()).filter(|&i| self.tabs[i].pinned).collect();
        for &i in &pinned {
            let r = Rect::from_min_size(pos2(x, bar.top() + 5.0), vec2(40.0, 40.0));
            x += 46.0;
            let id = self.tabs[i].id;
            let resp = ui.interact(r, ui.scope_id().with(("hpin", id)), Sense::click_and_drag());
            let fill = if self.tab_is_active(i) {
                tk.tab_active
            } else if resp.hovered() {
                tk.tab_hover
            } else {
                Color32::from_white_alpha(51)
            };
            squircle(&p, r, 12.5, 0.24, fill, Some((0.75, Color32::from_white_alpha(102))));
            self.paint_favicon(&p, Rect::from_center_size(r.center(), vec2(16.0, 16.0)), i);
            if resp.clicked() {
                activate = Some(i);
            }
            if resp.middle_clicked() {
                close = Some(i);
            }
            self.kit_tab_events(ui, i, r, &resp);
        }
        if !pinned.is_empty() {
            x -= 6.0;
        }

        // 4. Separador.
        let sep = Rect::from_min_size(pos2(x + 14.0, bar.top() + 12.5), vec2(3.9, 25.0));
        p.rect_filled(sep, 2.0, Color32::from_rgba_unmultiplied(240, 249, 255, 128));

        // 5. Pestañas del contexto.
        let strip = Rect::from_min_max(pos2(sep.right() + 14.0, bar.top() + 6.0), pos2(bar.right() - META_W - 14.0, bar.top() + 44.0));
        let list: Vec<usize> = (0..self.tabs.len()).filter(|&i| !self.tabs[i].pinned && self.ctx_visible(i)).collect();
        if !list.is_empty() && strip.width() > 40.0 {
            let n = list.len() as f32;
            let w = ((strip.width() - TAB_GAP * (n - 1.0)) / n).clamp(TAB_W_MIN, TAB_W_MAX).min(strip.width());
            let clip = p.with_clip_rect(strip);
            let mut tx = strip.left();
            for &i in &list {
                let r = Rect::from_min_size(pos2(tx, strip.top()), vec2(w, 38.0));
                tx += w + TAB_GAP;
                if r.left() >= strip.right() {
                    break;
                }
                let id = self.tabs[i].id;
                let vis = r.intersect(strip);
                let resp = ui.interact(vis, ui.scope_id().with(("htab", id)), Sense::click_and_drag());
                let hovered = ui.rect_contains_pointer(vis) && !self.kit_dragging();
                if self.tab_is_active(i) {
                    squircle(&clip, r, 14.0, 0.28, tk.tab_active, Some((0.75, tk.tab_active_edge)));
                } else if hovered {
                    squircle(&clip, r, 14.0, 0.28, tk.tab_hover, None);
                }
                let fav = Rect::from_min_size(pos2(r.left() + 10.5, r.center().y - 8.0), vec2(16.0, 16.0));
                let xr = fav.expand(3.5);
                let xresp = hovered.then(|| ui.interact(xr, ui.scope_id().with(("htabx", id)), Sense::click()));
                if hovered {
                    if xresp.as_ref().is_some_and(|x| x.hovered()) {
                        clip.rect_filled(xr, 7.0, tk.btn_hover);
                    }
                    self.icons.paint(&clip, "tab-close", fav, tk.tab_fg);
                } else {
                    self.paint_favicon(&clip, fav, i);
                }
                let tw = r.width() - 10.5 - 16.0 - 7.46 - 3.5 - 10.5;
                let g = ellipsize_ls(&clip, self.tabs[i].label(), uifont(14.0, 420), tk.tab_fg, tw.max(10.0), 0.11);
                clip.galley(pos2(fav.right() + 7.46, r.center().y - g.size().y / 2.0), g, tk.tab_fg);
                if xresp.is_some_and(|x| x.clicked()) || resp.middle_clicked() {
                    close = Some(i);
                } else if resp.clicked() {
                    activate = Some(i);
                }
                self.kit_tab_events(ui, i, r, &resp);
            }
        }

        // 6. A la derecha: «+», panel de notas, Mis cosas y los botones de la ventana.
        let meta = bar.right() - META_W + 7.0;
        // «+» (`.new-tab-button`, sin `muted`: opacidad 1) y el panel derecho (icono de barra lateral derecha, `muted`).
        let new_r = at(meta - bar.left(), 8.5);
        let new_resp = ui.interact(new_r, ui.scope_id().with("hnew"), Sense::click());
        if new_resp.hovered() {
            squircle(&p, new_r.shrink(0.5), 14.0, 0.44, tk.btn_hover, None);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        self.icons.paint(&p, "plus", Rect::from_center_size(new_r.center(), vec2(18.0, 18.0)), tk.fg);
        if new_resp.clicked() {
            self.open_bar(true, String::new());
        }
        let notes_r = at(meta - bar.left() + 39.9, 8.5);
        let nresp = ui.interact(notes_r, ui.scope_id().with("hnotes"), Sense::click());
        if nresp.hovered() || self.notes.open {
            squircle(&p, notes_r.shrink(0.5), 14.0, 0.44, if self.notes.open { tk.btn_active } else { tk.btn_hover }, None);
        }
        self.icons.paint(&p, "settings-notes-sidebar", Rect::from_center_size(notes_r.center(), vec2(18.0, 18.0)), tk.fg.gamma_multiply(if nresp.hovered() || self.notes.open { 1.0 } else { 0.6 }));
        self.kit.tips.offer(crate::kit::tooltip::Kind::Css, nresp.id, notes_r, nresp.hovered(), false, "Chat (Ctrl + E)");
        if nresp.clicked() {
            self.notes_toggle();
        }
        // `div#stuff-stack` (60×50): la pila de Mis cosas en pequeño, como en la barra lateral (21o).
        let stuff_r = Self::ctx_hstack_rect(bar);
        self.stuff_stack_bar(ui, stuff_r, bar);
        // Para arrastrar pestañas en fila (`kit/drag.rs`): la barra hace de «barra lateral».
        self.kit.side_rect = Some(bar);
        let cap = |k: f32| Rect::from_min_size(pos2(bar.right() - 14.0 - k, bar.top() + 9.0), vec2(BTN, BTN));
        if self.tool_button(ui, cap(110.0), "window-minimize", true, "min").clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        if self.tool_button(ui, cap(71.0), "window-maximize", true, "max").clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }
        if self.tool_button(ui, cap(32.0), "window-close", true, "close").clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        if let Some(i) = close {
            self.close_tab(i);
        } else if let Some(i) = activate {
            self.tab_clicked(i);
        }
    }
}
