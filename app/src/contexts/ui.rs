//! Interfaz de los contextos: desplegable del selector (01g), nombre del selector (clic = escritorio, Mayús+clic =
//! Mis cosas, doble clic = renombrar), submenús «Mover pestaña al contexto ▸», «Abrir en el contexto ▸» y «Guardar
//! enlace en el contexto ▸», y las acciones de esos menús.
use eframe::egui;
use egui::Rect;

use super::{model, SWITCHER_TARGET};
use crate::i18n::tr;
use crate::kit::context_menu::Item;
use crate::kit::dropdown::{Dropdown, Entry, Footer, Glyph, Row};
use crate::theme::ui as uifont;
use crate::App;

/// Texto de una fila de contexto en un menú contextual (el kit solo pinta iconos SVG: el emoji va delante).
/// Filas de contextos del menú de página: los que salen en el selector (`useAsBrowsingContext`) van directos y el resto
/// en «Más contextos ▸» (como el submenú de Surf). `browsing[k]` = el contexto de la fila con `arg == k`. Si ninguno
/// sale en el selector, van todos directos.
fn more_contexts(all: Vec<Item>, browsing: &[bool]) -> Vec<Item> {
    let is_main = |it: &Item| matches!(it, Item::Action(a) if browsing.get(a.arg as usize).copied().unwrap_or(true));
    if !all.iter().any(is_main) || all.iter().all(is_main) {
        return all;
    }
    let (main, rest): (Vec<Item>, Vec<Item>) = all.into_iter().partition(is_main);
    let mut out = main;
    out.push(Item::sub("", tr("Más contextos"), rest));
    out
}

fn label(s: &model::Space) -> String {
    format!("{} {}", s.emoji, s.name).trim().to_owned()
}

impl App {
    fn ctx_switcher_rows(&mut self, query: &str) -> Vec<Row> {
        let order = model::switcher_order(&self.scopes.spaces, &self.scopes.meta.last_used, query);
        let active = self.scopes.active.clone();
        self.scopes.menu_ids = order.iter().map(|&i| self.scopes.spaces[i].id.clone()).collect();
        order
            .iter()
            .enumerate()
            .map(|(k, &i)| {
                let s = &self.scopes.spaces[i];
                let glyph = match (&s.colors, s.emoji.is_empty()) {
                    (Some([a, b]), true) => match (hex(a), hex(b)) {
                        (Some(a), Some(b)) => Glyph::Ball(a, b),
                        _ => Glyph::Emoji(String::new()),
                    },
                    _ => Glyph::Emoji(s.emoji.clone()),
                };
                Row::Entry(Entry::new("ctx.switch", glyph, s.name.clone()).arg(k as u64).active(Some(&s.id) == active.as_ref()))
            })
            .collect()
    }

    /// Desplegable del selector de contexto: contextos de navegación (los usados hace poco primero), buscador que
    /// busca en todos los contextos, y el pie «Nuevo contexto» + engranaje.
    pub(crate) fn ctx_open_switcher(&mut self, anchor: Rect) {
        self.scopes.reload();
        let rows = self.ctx_switcher_rows("");
        self.scopes.switcher_query = Some(String::new());
        let d = Dropdown::new(anchor, rows)
            .search(tr("Busca en tus contextos…"))
            .manual_search()
            .footer(Footer::Switcher { id: "ctx.new", label: tr("Nuevo contexto"), gear: "ctx.settings" })
            .target(SWITCHER_TARGET);
        self.kit_open_dropdown(d);
    }

    /// Con el selector abierto: al cambiar la búsqueda se rehacen las filas.
    pub(crate) fn ctx_switcher_refresh(&mut self) {
        let Some(d) = self.kit.dropdown.as_ref().filter(|d| d.target == SWITCHER_TARGET) else {
            self.scopes.switcher_query = None;
            return;
        };
        let q = d.query().to_owned();
        if self.scopes.switcher_query.as_deref() == Some(q.as_str()) {
            return;
        }
        let rows = self.ctx_switcher_rows(&q);
        self.scopes.switcher_query = Some(q);
        if let Some(d) = self.kit.dropdown.as_mut() {
            d.set_rows(rows);
        }
    }

    /// Filas de contextos para un submenú (todos menos el activo si `skip_active`), con la acción `id` y el índice
    /// en `menu_ids` como argumento.
    pub(crate) fn ctx_menu_items(&mut self, id: &'static str, skip_active: bool) -> Vec<Item> {
        self.scopes.reload();
        let active = self.scopes.active.clone();
        let list: Vec<model::Space> = self.scopes.spaces.iter().filter(|s| !(skip_active && Some(&s.id) == active.as_ref())).cloned().collect();
        self.scopes.menu_ids = list.iter().map(|s| s.id.clone()).collect();
        list.iter().enumerate().map(|(k, s)| Item::action(id, "", label(s)).arg(k as u64)).collect()
    }

    /// «Mover pestaña al contexto ▸» del menú de la pestaña: «Crear contexto nuevo» y los demás contextos.
    pub(crate) fn ctx_move_submenu(&mut self) -> Item {
        let mut items = vec![Item::action("tab.move-new", "ctx-plus", tr("Crear contexto nuevo"))];
        items.extend(self.ctx_menu_items("tab.move", true));
        Item::sub("ctx-move", tr("Mover pestaña al contexto"), items).search()
    }

    /// Acciones de los menús de contextos (desde `kit_action`). Devuelve `false` si no es suya.
    pub(crate) fn ctx_action(&mut self, id: &str, arg: u64, target: u64, ctx: &egui::Context) -> bool {
        let pick = |s: &Self| s.scopes.menu_ids.get(arg as usize).cloned();
        match id {
            "ctx.switch" => {
                if let Some(sid) = pick(self) {
                    self.ctx_switch(Some(sid));
                }
            }
            "ctx.new" | "side.new-context" => self.ctx_new_and_switch(),
            // Surf abre aquí un cuadro para elegir qué contextos salen en el selector; la copia lleva a la vista
            // «Contexts» de Mis cosas.
            "ctx.settings" => self.stuff_open(Some(crate::stuff::View::Contexts)),
            "tab.move" => {
                if let (Some(i), Some(sid)) = (self.tab_index(target), pick(self)) {
                    self.ctx_move_tab(i, sid, false);
                }
            }
            "tab.move-new" => {
                if let Some(i) = self.tab_index(target) {
                    if let Some(sid) = self.ctx_create(tr("Nuevo contexto")) {
                        self.ctx_move_tab(i, sid, true);
                    }
                }
            }
            "side.orientation" => self.ctx_toggle_orientation(ctx),
            _ => return false,
        }
        true
    }

    /// «Cambiar orientación de pestañas»: vertical ⇄ horizontal, en vivo y guardado (como el ajuste de Ajustes).
    pub(crate) fn ctx_toggle_orientation(&mut self, ctx: &egui::Context) {
        let mut s = self.settings.clone();
        s.settings.tabs_orientation = if s.vertical_tabs() { "horizontal".into() } else { "vertical".into() };
        self.apply_settings(s, ctx);
        self.setwin.sync(&self.settings);
        self.placed = None;
    }

    /// Menú de clic derecho de la página: con un enlace, Surf añade «Abrir en el mininavegador» y «Abrir en el
    /// contexto ▸» tras «Abrir en pestaña nueva», y «Guardar enlace en el contexto ▸» tras «Guardar enlace».
    pub(crate) fn ctx_page_menu(&mut self, items: Vec<Item>) -> Vec<Item> {
        let has = |id: &str| items.iter().any(|it| matches!(it, Item::Action(a) if a.id == id));
        if !has("page.open-tab") {
            return items;
        }
        // En el menú nativo de Surf los contextos salen por su nombre, sin emoji (spec 27: «GN»).
        let all: Vec<Item> = self
            .ctx_menu_items("page.open-ctx", false)
            .into_iter()
            .map(|it| match it {
                Item::Action(mut a) => {
                    if let Some(s) = self.scopes.spaces.get(a.arg as usize).filter(|s| !s.name.trim().is_empty()) {
                        a.label = s.name.clone();
                    }
                    Item::Action(a)
                }
                other => other,
            })
            .collect();
        // Menú nativo de Surf (spec 27): los contextos del selector y, en «Más contextos ▸», el resto.
        let browsing: Vec<bool> = self.scopes.spaces.iter().map(|s| s.browsing).collect();
        let ctxs = more_contexts(all, &browsing);
        let save: Vec<Item> = ctxs
            .iter()
            .map(|it| match it {
                Item::Action(a) => Item::action("page.save-ctx", "", a.label.clone()).arg(a.arg),
                Item::Sub(s) => Item::sub("", s.label.clone(), s.items.iter().map(|i| if let Item::Action(a) = i { Item::action("page.save-ctx", "", a.label.clone()).arg(a.arg) } else { i.clone() }).collect()),
                other => other.clone(),
            })
            .collect();
        let mut out = Vec::with_capacity(items.len() + 4);
        for it in items {
            let id = match &it {
                Item::Action(a) => a.id,
                _ => "",
            };
            out.push(it);
            if id == "page.open-tab" {
                out.push(Item::action("page.mini", "", tr("Abrir en el mininavegador")));
                if !ctxs.is_empty() {
                    out.push(Item::sub("", tr("Abrir en el contexto"), ctxs.clone()).search());
                }
                out.push(Item::sep());
            } else if id == "page.save-link" && !save.is_empty() {
                out.push(Item::sub("", tr("Guardar enlace en el contexto"), save.clone()).search());
            }
        }
        // Dos separadores seguidos (el de la copia y el de la fontanería) se pliegan en uno.
        let mut tidy: Vec<Item> = Vec::with_capacity(out.len());
        for it in out {
            if matches!(it, Item::Separator) && matches!(tidy.last(), Some(Item::Separator) | None) {
                continue;
            }
            tidy.push(it);
        }
        tidy
    }

    /// Filas propias del menú de la página (desde `plumb_menu_action`). Devuelve `false` si no es suya.
    pub(crate) fn ctx_page_action(&mut self, id: &str, arg: u64, link: &str) -> bool {
        if link.is_empty() {
            return false;
        }
        match id {
            "page.mini" => self.mini_open(link),
            "page.open-ctx" => {
                let Some(scope) = self.scopes.menu_ids.get(arg as usize).cloned() else { return true };
                // `addPageTab(url, {scopeId})` en segundo plano: la pestaña queda en ese contexto.
                let mut t = crate::state::Tab::new(self.next_id, link);
                self.next_id += 1;
                t.scope = Some(scope.clone());
                self.tabs.push(t);
                let name = self.scopes.space(&scope).map(|s| s.name.clone()).unwrap_or_default();
                self.kit.toasts.success(format!("{} {name}!", tr("Pestaña abierta en")));
                self.touch_session();
            }
            "page.save-ctx" => {
                let Some(scope) = self.scopes.menu_ids.get(arg as usize).cloned() else { return true };
                let tid = self.kit.toasts.loading(tr("Guardando en Mis cosas..."));
                let res = self.stuff.store().map(|s| crate::stuff::data::save_text(s, link, "page-right-click"));
                use crate::kit::toast::ToastKind;
                match res {
                    Some(Ok(r)) => {
                        if let Some(s) = self.stuff.store() {
                            let _ = crate::stuff::data::add_to_space(s, &scope, std::slice::from_ref(&r.id));
                        }
                        let name = self.scopes.space(&scope).map(|s| s.name.clone()).unwrap_or_default();
                        self.kit.toasts.update(tid, ToastKind::Success, format!("{} {name}!", tr("Guardado en")));
                        self.stuff.changed();
                    }
                    _ => self.kit.toasts.update(tid, ToastKind::Error, tr("No se ha podido guardar")),
                }
            }
            _ => return false,
        }
        true
    }

    /// Nombre del contexto en el selector: clic = mostrar/ocultar el escritorio, Mayús+clic = el contexto en Mis
    /// cosas, doble clic = renombrar en el sitio. Devuelve `true` si está en edición (y ya está pintado).
    pub(crate) fn ctx_selector_name(&mut self, ui: &mut egui::Ui, hit: Rect, text_rect: Rect) -> bool {
        let resp = ui.interact(hit, ui.scope_id().with("ctx-name"), egui::Sense::click());
        if self.scopes.rename.is_none() {
            self.ctx_hover_preview(ui.ctx(), hit);
        }
        if self.scopes.rename.is_none() {
            if resp.double_clicked() && self.scopes.active.is_some() {
                let (_, name) = self.ctx_label();
                self.scopes.rename = Some((name, true));
            } else if resp.clicked() {
                if ui.input(|i| i.modifiers.shift) {
                    if let Some(id) = self.scopes.active.clone() {
                        self.stuff_open(Some(crate::stuff::View::Space(id)));
                    }
                } else if self.desk.visible() && self.ctx_visible(self.active) && !self.tabs.is_empty() {
                    self.activate(self.active);
                } else {
                    self.open_desktop();
                }
            }
        }
        let fg = self.ctx_name_fg();
        let Some((text, focus)) = self.scopes.rename.as_mut() else { return false };
        let (mut commit, mut cancel) = (false, false);
        {
            let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(text_rect));
            ui.set_clip_rect(text_rect.expand(2.0));
            let v = &mut ui.style_mut().visuals;
            v.override_text_color = Some(fg);
            v.selection.bg_fill = egui::Color32::from_rgba_unmultiplied(0, 120, 215, 110);
            let te = egui::TextEdit::singleline(text).font(uifont(14.7, 450)).frame(egui::Frame::NONE).margin(egui::Margin::ZERO).desired_width(text_rect.width());
            let r = ui.put(text_rect, te);
            if *focus {
                *focus = false;
                r.request_focus();
                if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                    let n = text.chars().count();
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                    st.store(ui.ctx(), r.id);
                }
            } else if r.lost_focus() {
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                } else {
                    commit = true;
                }
            }
        }
        if cancel {
            self.scopes.rename = None;
        } else if commit {
            self.ctx_rename_commit();
        }
        true
    }
}

impl App {
    /// Emergente al pasar por el nombre del contexto (01f, `ul.hover-buttons` 180×137): miniatura del escritorio
    /// (fondo + tarjetas a escala, píldora «Escritorio») y «Abrir en Mis cosas». Se ve mientras el ratón está en el
    /// nombre o en el propio emergente (`mouseenter`/`mouseleave` de Surf, sin retardo) y no con el escritorio ya a la
    /// vista.
    fn ctx_hover_preview(&mut self, ctx: &egui::Context, hit: Rect) {
        use egui::{pos2, vec2, Color32, Sense};
        let id = egui::Id::unique("surf-ctx-hover-preview");
        let Some(sel) = self.scopes.selector_rect else { return };
        let horizontal = self.horizontal();
        // Vertical: (14, 138.3) con el selector en (7, 99.1); horizontal: debajo del chip.
        let at = if horizontal { pos2(sel.left(), sel.bottom() + 3.5) } else { pos2(sel.left() + 7.0, sel.top() + 39.2) };
        let pop = Rect::from_min_size(at, vec2(180.0, 136.8));
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let was = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let inside = pointer.is_some_and(|q| hit.contains(q) || (was && pop.expand(2.0).contains(q)));
        let busy = self.desk.visible() || self.kit_dragging() || self.kit.modal_open() || self.stuff.open || ctx.input(|i| i.pointer.any_down() && !was);
        let show = inside && !busy;
        ctx.data_mut(|d| d.insert_temp(id, show));
        let t = ctx.animate_bool_with_time(id.with("t"), show, 0.125);
        if t <= 0.0 {
            return;
        }
        let dark = self.tk.dark;
        let full = ctx.content_rect();
        let side = if self.sidebar_hidden || horizontal { 0.0 } else { self.kit.side_w };
        let boxes = self.desk.preview_boxes(crate::desktop::homescreen_rect(full, side));
        let wall = self.wall.as_ref().map(|w| (w.sharp.id(), w.sharp.resolution_vec2()));
        let mut open_desktop = false;
        let mut open_stuff = false;
        egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(pop.min).constrain(false).interactable(true).show(ctx, |ui| {
            ui.set_opacity(t);
            // `scale-in` de .125 s: crece desde el 95 % arriba a la izquierda.
            let k = 0.95 + 0.05 * t;
            let r = Rect::from_min_size(pop.min, pop.size() * k);
            ui.allocate_rect(r, Sense::hover());
            let p = ui.painter().clone();
            let (bg, border, fg) = if dark { (Color32::from_rgb(31, 41, 55), Color32::from_white_alpha(46), Color32::from_rgb(229, 231, 235)) } else { (Color32::WHITE, Color32::from_black_alpha(64), Color32::from_rgb(33, 14, 31)) };
            p.rect(r, 9.0, bg, egui::Stroke::new(1.0, border), egui::StrokeKind::Inside);
            // Miniatura 171×84 (radio 7): fondo `cover` + tarjetas escaladas a ancho de ventana → 171.
            let th = Rect::from_min_size(r.min + vec2(4.5, 4.5), vec2(171.0, 84.0) * k);
            match wall {
                Some((tex, s)) => {
                    let (rr, ir) = (th.width() / th.height(), s.x / s.y);
                    let uv = if ir > rr { Rect::from_min_max(pos2(0.5 - rr / ir / 2.0, 0.0), pos2(0.5 + rr / ir / 2.0, 1.0)) } else { Rect::from_min_max(pos2(0.0, 0.5 - ir / rr / 2.0), pos2(1.0, 0.5 + ir / rr / 2.0)) };
                    p.add(egui::epaint::RectShape::filled(th, 7.0, Color32::WHITE).with_texture(tex, uv));
                }
                None => {
                    p.rect_filled(th, 7.0, if dark { Color32::from_rgb(55, 65, 81) } else { Color32::from_rgb(224, 236, 250) });
                }
            }
            let scale = th.width() / full.width().max(1.0);
            let clip = p.with_clip_rect(th);
            for b in &boxes {
                let c = Rect::from_min_size(th.min + (b.min - full.min) * scale, b.size() * scale);
                if c.top() > th.bottom() {
                    continue;
                }
                clip.rect(c, 1.5, Color32::from_rgba_unmultiplied(240, 244, 255, 225), egui::Stroke::new(0.5, Color32::from_rgba_unmultiplied(80, 90, 140, 70)), egui::StrokeKind::Inside);
            }
            let tresp = ui.interact(th, id.with("thumb"), Sense::click());
            // Píldora «Escritorio» centrada: `rgba(2,132,199,.8)`, 12.47 px/500, relleno 2 5, radio 16.
            let g = crate::kit::text(ui.ctx(), tr("Escritorio"), uifont(12.47, 500), Color32::WHITE, 0.18, None);
            let pill = Rect::from_center_size(th.center(), g.size() + vec2(10.0, 4.0));
            p.rect_filled(pill, 16.0, Color32::from_rgba_unmultiplied(2, 132, 199, if tresp.hovered() { 235 } else { 204 }));
            p.galley(pill.min + vec2(5.0, 2.0), g, Color32::WHITE);
            // Separador y «Abrir en Mis cosas».
            let hr_y = r.top() + 97.2 * k;
            p.hline((r.left() + 6.3)..=(r.right() - 6.3), hr_y, egui::Stroke::new(1.0, Color32::from_black_alpha(38)));
            let br = Rect::from_min_size(pos2(r.left() + 4.5, r.top() + 107.0 * k), vec2(171.0, 25.3) * k);
            let bresp = ui.interact(br, id.with("stuff"), Sense::click());
            if bresp.hovered() {
                p.rect_filled(br, 6.0, if dark { Color32::from_white_alpha(18) } else { Color32::from_black_alpha(10) });
            }
            self.icons.paint(&p, "open-in-stuff", Rect::from_min_size(pos2(br.left() + 6.9, br.center().y - 7.5), vec2(15.0, 15.0)), fg);
            let g = crate::kit::text(ui.ctx(), tr("Abrir en Mis cosas"), uifont(12.47, 500), fg, 0.18, Some(138.5));
            p.galley(pos2(br.left() + 26.2, br.center().y - g.size().y / 2.0), g, fg);
            if tresp.hovered() || bresp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            open_desktop = tresp.clicked();
            open_stuff = bresp.clicked();
        });
        // En horizontal cae encima de la página: hueco en la región del webview (lo recoge `kit_show`).
        self.kit.out.overlays.push((pop, 9.0));
        if open_desktop {
            ctx.data_mut(|d| d.insert_temp(id, false));
            self.open_desktop();
        } else if open_stuff {
            ctx.data_mut(|d| d.insert_temp(id, false));
            match self.scopes.active.clone() {
                Some(sid) => self.stuff_open(Some(crate::stuff::View::Space(sid))),
                None => self.stuff_open(None),
            }
        }
        if t < 1.0 {
            ctx.request_repaint();
        }
    }
}

impl App {
    /// Pila de «Mis cosas» de la barra lateral (abajo a la izquierda; ver `stuff/stack.rs`).
    fn ctx_stack_rect(side: Rect) -> Rect {
        Rect::from_min_size(egui::pos2(side.left(), side.bottom() - 105.5), egui::vec2(103.8, 105.5))
    }

    /// ¿Se puede soltar aquí una pestaña que no va a la barra? (escritorio a la vista o pila de Mis cosas).
    pub(crate) fn ctx_drop_ok(&self, pos: egui::Pos2, side: Rect) -> bool {
        if self.horizontal() {
            // `side` = barra horizontal: la pila va a su derecha y el escritorio debajo.
            return Self::ctx_hstack_rect(side).contains(pos) || (self.desk.visible() && pos.y > side.bottom());
        }
        Self::ctx_stack_rect(side).contains(pos) || (self.desk.visible() && pos.x > side.right())
    }

    /// Pila de Mis cosas en la barra horizontal (`div#stuff-stack` de 60×50; ver `contexts/horizontal.rs`).
    pub(crate) fn ctx_hstack_rect(bar: Rect) -> Rect {
        Rect::from_min_size(egui::pos2(bar.right() - 191.0, bar.top()), egui::vec2(60.0, 50.0))
    }

    /// Arrastrando una pestaña por encima del selector de contexto: se enseña el escritorio para poder soltarla ahí.
    pub(crate) fn ctx_drag_hover(&mut self, pos: egui::Pos2) {
        if !self.desk.visible() && self.scopes.selector_rect.is_some_and(|r| r.contains(pos)) {
            self.open_desktop();
        }
    }

    /// Pestaña soltada fuera de la barra: en el escritorio → tarjeta de enlace en esa celda (`add_link`); en la pila
    /// de Mis cosas → se guarda (como el botón de guardar).
    pub(crate) fn ctx_drop_tab(&mut self, i: usize, pos: egui::Pos2, side: Rect) {
        let Some(t) = self.tabs.get(i) else { return };
        let h = self.horizontal();
        let on_stack = if h { Self::ctx_hstack_rect(side).contains(pos) } else { Self::ctx_stack_rect(side).contains(pos) };
        let on_desk = if h { pos.y > side.bottom() } else { pos.x > side.right() };
        if on_stack {
            self.stuff_save_tab(i, None);
        } else if self.desk.visible() && on_desk {
            let (url, title) = (t.url.clone(), t.label().to_owned());
            if url.starts_with("http") && self.desk.add_link(&url, &title, Some(pos)) {
                self.stuff.changed();
            } else {
                self.kit.toasts.error(tr("No se pudo añadir al Desktop"));
            }
        }
    }
}

impl App {
    /// Control de pruebas `{"ctx":…}`: `switch:N` (N-ésimo contexto de la lista), `switch-id:<id>`, `new`,
    /// `move:T:N` (pestaña visible T al contexto N), `mini:<url>`, `promote`, `close-mini`, `orient`,
    /// `open-switcher`, `dump:<archivo>` (recuentos, sin títulos ni URL).
    pub(crate) fn ctx_test(&mut self, cmd: &str, ctx: &egui::Context) {
        let (verb, arg) = cmd.split_once(':').unwrap_or((cmd, ""));
        match verb {
            "switch" => {
                self.scopes.reload();
                if let Some(s) = arg.parse::<usize>().ok().and_then(|n| self.scopes.spaces.get(n)) {
                    let id = s.id.clone();
                    self.ctx_switch(Some(id));
                }
            }
            "switch-id" => self.ctx_switch(Some(arg.to_owned())),
            "new" => self.ctx_new_and_switch(),
            "rename" => {
                self.scopes.rename = Some((arg.to_owned(), false));
                self.ctx_rename_commit();
            }
            "move" => {
                let mut it = arg.split(':').filter_map(|x| x.parse::<usize>().ok());
                let (Some(t), Some(n)) = (it.next(), it.next()) else { return };
                let order = self.ctx_order();
                if let (Some(&i), Some(s)) = (order.get(t), self.scopes.spaces.get(n)) {
                    let id = s.id.clone();
                    self.ctx_move_tab(i, id, false);
                }
            }
            "mini" => self.mini_open(arg),
            "promote" => self.mini_promote(),
            "close-mini" => {
                self.mini_close();
            }
            "orient" => self.ctx_toggle_orientation(ctx),
            "open-switcher" => {
                if let Some(r) = self.scopes.selector_rect {
                    self.ctx_open_switcher(Rect::from_min_size(egui::pos2(r.right() - 38.5, r.top() + 3.5), egui::vec2(35.0, 35.0)));
                }
            }
            "dump" => {
                self.save_session();
                let visible = (0..self.tabs.len()).filter(|&i| self.ctx_visible(i)).count();
                let active_k = self.scopes.active.as_ref().and_then(|a| self.scopes.spaces.iter().position(|s| &s.id == a));
                let per: Vec<usize> = self.scopes.spaces.iter().map(|s| self.tabs.iter().filter(|t| !t.pinned && t.scope.as_deref() == Some(s.id.as_str())).count()).collect();
                let out = serde_json::json!({
                    "spaces": self.scopes.spaces.len(),
                    "active_index": active_k,
                    "tabs": self.tabs.len(),
                    "pinned": self.tabs.iter().filter(|t| t.pinned).count(),
                    "visible": visible,
                    "per_space": per,
                    "active_tab_visible": self.ctx_visible(self.active),
                    "desktop": self.desk.visible(),
                    "desktop_id_is_active": self.desk.scope() == self.ctx_desktop_id(),
                    "wallpaper": self.wall.is_some() || self.wall_rx.is_some(),
                    "mini": self.mini.is_open(),
                    "horizontal": self.horizontal(),
                    "loaded_webviews": self.tabs.iter().filter(|t| t.web.is_some()).count(),
                });
                let _ = std::fs::write(arg, serde_json::to_vec_pretty(&out).unwrap_or_default());
            }
            _ => {}
        }
    }
}

/// `#rrggbb` → color.
fn hex(s: &str) -> Option<egui::Color32> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(egui::Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

impl App {
    /// Icono del contexto activo en `r`: su emoji o, si no tiene, la bola con sus dos colores (`colors`), como el
    /// icono por defecto de Surf.
    pub(crate) fn ctx_paint_icon(&self, p: &egui::Painter, r: Rect, emoji_size: f32) {
        let (emoji, _) = self.ctx_label();
        if !emoji.is_empty() {
            p.text(r.center(), egui::Align2::CENTER_CENTER, &emoji, uifont(emoji_size, 400), egui::Color32::WHITE);
            return;
        }
        let Some([a, b]) = self.scopes.active().and_then(|id| self.scopes.space(id)).and_then(|s| s.colors.clone()) else { return };
        let (Some(a), Some(b)) = (hex(&a), hex(&b)) else { return };
        crate::kit::paint_ball(p, r, a, b);
    }
}

#[cfg(test)]
mod page_menu_tests {
    use super::*;

    #[test]
    fn contexts_outside_the_selector_go_to_more_contexts() {
        let all = |n: u64| (0..n).map(|k| Item::action("page.open-ctx", "", format!("c{k}")).arg(k)).collect::<Vec<_>>();
        let out = more_contexts(all(3), &[true, false, true]);
        let ids: Vec<String> = out
            .iter()
            .map(|i| match i {
                Item::Action(a) => format!("{}", a.arg),
                Item::Sub(s) => format!("{}:{}", s.label, s.items.len()),
                Item::Separator => "-".into(),
            })
            .collect();
        assert_eq!(ids, ["0", "2", "Más contextos:1"]);
        // Todos (o ninguno) en el selector: sin «Más contextos».
        assert_eq!(more_contexts(all(2), &[true, true]).len(), 2);
        assert_eq!(more_contexts(all(2), &[false, false]).len(), 2);
    }
}
