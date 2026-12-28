//! Botonera de Surf: fondo de ventana, paneles (predeterminado y cristal), barra superior, barra lateral y pestañas.
//! Medidas y colores: spec/01-chrome-sidebar.md, spec/02-topbar.md, spec/03-sidebar-hidden-peek.md, spec/12-glass-presets.md.
use eframe::egui;
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke};

use crate::shapes::squircle;
use crate::shortcuts::Action;
use crate::theme::{ui as uifont, BTN, PINNED_H, SIDE_PAD, TAB_GAP, TAB_H};
use crate::{colors, ellipsize, ellipsize_ls, favicon_path, favicon_texture, phi, App, UV};

impl App {
    /// UV para pintar la textura del fondo «cover» en la ventana `full`, recortada a `part`.
    pub(crate) fn cover_uv(tex: &egui::TextureHandle, full: Rect, part: Rect) -> Rect {
        let s = tex.resolution_vec2();
        let (wr, ir) = (full.width() / full.height(), s.x / s.y);
        let (u0, v0, uw, vh) = if ir > wr { (0.5 - wr / ir / 2.0, 0.0, wr / ir, 1.0) } else { (0.0, 0.5 - ir / wr / 2.0, 1.0, ir / wr) };
        let fx = |x: f32| u0 + (x - full.left()) / full.width() * uw;
        let fy = |y: f32| v0 + (y - full.top()) / full.height() * vh;
        Rect::from_min_max(pos2(fx(part.left()), fy(part.top())), pos2(fx(part.right()), fy(part.bottom())))
    }

    /// Fondo de la ventana: la imagen de escritorio (nítida) o el color de reserva.
    pub(crate) fn paint_window_bg(&self, p: &egui::Painter, full: Rect) {
        p.rect_filled(full, 0.0, self.tk.window_bg);
        if let Some(w) = &self.wall {
            p.image(w.sharp.id(), full, Self::cover_uv(&w.sharp, full, full), Color32::WHITE);
        }
    }

    /// `--base-color`: color dominante del fondo para el modo actual.
    pub(crate) fn base_color(&self) -> Color32 {
        let sc = self.wall.as_ref().map(|w| if self.tk.dark { w.dark } else { w.light }).unwrap_or_default();
        colors::hsl(sc.h, sc.s, sc.l, 1.0)
    }

    /// Color del nombre del contexto en el selector.
    pub(crate) fn ctx_name_fg(&self) -> Color32 {
        if self.tk.dark { self.tk.tab_fg } else { Color32::from_black_alpha(217) }
    }

    /// Panel de la botonera (barra lateral, barra superior). `rect` es la caja del elemento en Surf (puede salirse de la ventana).
    /// - Tema predeterminado: `--mixed-bg` sobre el fondo con `backdrop-filter: blur(12px)`.
    /// - Cristal: copia del fondo teñida y con `filter: blur(30px)`; como es un `filter`, los bordes del elemento se
    ///   desvanecen (σ = 30 px) y dejan ver el fondo nítido de la ventana.
    /// `under`: capa opaca extra entre el fondo y el panel (la barra superpuesta lleva blanco al 78 %).
    pub(crate) fn paint_panel(&self, p: &egui::Painter, full: Rect, rect: Rect, under: Option<Color32>) {
        self.paint_panel_round(p, full, rect, under, 0.0);
    }

    /// `paint_panel` con las dos esquinas de abajo redondeadas (`bottom_r`; la barra superior superpuesta).
    pub(crate) fn paint_panel_round(&self, p: &egui::Painter, full: Rect, rect: Rect, under: Option<Color32>, bottom_r: f32) {
        let r8 = bottom_r.round().clamp(0.0, 255.0) as u8;
        let cr = egui::CornerRadius { nw: 0, ne: 0, sw: r8, se: r8 };
        let Some(w) = &self.wall else {
            p.rect_filled(rect, cr, self.tk.window_bg);
            if let Some(c) = under {
                p.rect_filled(rect, cr, c);
            }
            p.rect_filled(rect, cr, self.tk.panel);
            return;
        };
        let Some(glass) = (if self.tk.glass { w.glass.as_ref() } else { None }) else {
            p.add(egui::epaint::RectShape::filled(rect, cr, Color32::WHITE).with_texture(w.blur12.id(), Self::cover_uv(&w.blur12, full, rect)));
            if let Some(c) = under {
                p.rect_filled(rect, cr, c);
            }
            p.rect_filled(rect, cr, self.tk.panel);
            return;
        };
        // Detrás queda el `backdrop-filter: blur(12px)` propio de Surf, así que por los bordes asoma el fondo desenfocado, no nítido.
        let vis = rect.intersect(full);
        p.add(egui::epaint::RectShape::filled(vis, cr, Color32::WHITE).with_texture(w.blur12.id(), Self::cover_uv(&w.blur12, full, vis)));
        if let Some(c) = under {
            p.rect_filled(vis, cr, c);
        }
        let sigma = 30.0;
        let axis = |a: f32, b: f32| {
            let mut v: Vec<f32> = Vec::new();
            for d in [0.0, 6.0, 12.0, 20.0, 30.0, 42.0, 58.0, 80.0] {
                v.push(a + d);
                v.push(b - d);
            }
            // Con esquinas redondeadas, filas y columnas más juntas en ellas para que el arco no salga a trozos.
            for k in 1..8 {
                let d = bottom_r * k as f32 / 8.0;
                v.push(a + d);
                v.push(b - d);
            }
            v.retain(|x| *x >= a && *x <= b);
            v.sort_by(|x, y| x.total_cmp(y));
            v.dedup_by(|x, y| (*x - *y).abs() < 0.5);
            v
        };
        let (xs, ys) = (axis(rect.left(), rect.right()), axis(rect.top(), rect.bottom()));
        let ax: Vec<f32> = xs.iter().map(|x| phi((x - rect.left()) / sigma) - phi((x - rect.right()) / sigma)).collect();
        let ay: Vec<f32> = ys.iter().map(|y| phi((y - rect.top()) / sigma) - phi((y - rect.bottom()) / sigma)).collect();
        let uv = Self::cover_uv(glass, full, rect);
        let mut mesh = egui::Mesh::with_texture(glass.id());
        let br = bottom_r.min(rect.width() / 2.0).min(rect.height()).max(0.0);
        for (j, y) in ys.iter().enumerate() {
            for (i, &gx) in xs.iter().enumerate() {
                let a = (ax[i] * ay[j]).clamp(0.0, 1.0);
                // Esquinas de abajo: el vértice que cae fuera del arco se lleva a él (en horizontal).
                let mut x = gx;
                let dy = y - (rect.bottom() - br);
                if br > 0.0 && dy > 0.0 {
                    let inset = br - (br * br - dy * dy).max(0.0).sqrt();
                    x = x.clamp(rect.left() + inset, rect.right() - inset);
                }
                let u = uv.left() + (x - rect.left()) / rect.width() * uv.width();
                let v = uv.top() + (y - rect.top()) / rect.height() * uv.height();
                mesh.vertices.push(egui::epaint::Vertex { pos: pos2(x, *y), uv: pos2(u, v), color: Color32::WHITE.gamma_multiply(a) });
            }
        }
        let nx = xs.len() as u32;
        for j in 0..ys.len() as u32 - 1 {
            for i in 0..nx - 1 {
                let k = j * nx + i;
                mesh.add_triangle(k, k + 1, k + nx);
                mesh.add_triangle(k + 1, k + nx + 1, k + nx);
            }
        }
        p.add(egui::Shape::mesh(mesh));
    }

    /// Botón de la botonera: 32×32, icono 18, opacidad .6 → 1 y squircle al pasar el ratón.
    pub(crate) fn tool_button(&mut self, ui: &mut egui::Ui, rect: Rect, icon: &str, enabled: bool, id: &str) -> egui::Response {
        let resp = ui.interact(rect, ui.scope_id().with(id), if enabled { Sense::click() } else { Sense::hover() });
        let p = ui.painter().clone();
        let hot = enabled && resp.hovered();
        let down = hot && resp.is_pointer_button_down_on();
        if let Some(tip) = crate::kit::tooltip::tool_tip(id) {
            self.kit.tips.offer(crate::kit::tooltip::Kind::Button, resp.id, rect, resp.hovered(), resp.is_pointer_button_down_on(), tip);
        }
        if hot {
            let r = if down { rect.shrink(1.0) } else { rect.shrink(0.5) };
            squircle(&p, r, 14.0, 0.44, if down { self.tk.btn_active } else { self.tk.btn_hover }, None);
        }
        let op = if !enabled { 0.4 } else if hot { 1.0 } else { 0.6 };
        // Microanimaciones de Surf: atrás/adelante se desplazan 3,5 px al pasar el ratón.
        let t = ui.ctx().animate_bool_with_time(resp.id.with("h"), hot, 0.2);
        let mut ir = Rect::from_center_size(rect.center(), vec2(18.0, 18.0));
        match icon {
            "nav-back" => ir = ir.translate(vec2(-3.5 * t, 0.0)),
            "nav-forward" => ir = ir.translate(vec2(3.5 * t, 0.0)),
            _ => {}
        }
        self.icons.paint(&p, icon, ir, self.tk.tab_fg.gamma_multiply(op));
        resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::NotAllowed })
    }

    /// Capa que la barra superior superpuesta lleva debajo del panel.
    pub(crate) fn topbar_under(&self) -> Color32 {
        if self.tk.dark { Color32::from_rgba_unmultiplied(18, 18, 18, 209) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 199) }
    }

    /// Color (opaco, aproximado) de la barra superior superpuesta en el punto `at`, para el contorno suavizado de sus
    /// esquinas sobre la página (`render::shadow::Edge`): el fondo desenfocado (muestra del de 30 px en vez del de 12),
    /// la capa de debajo y, en cristal, el panel con la opacidad que le deja ahí su `filter: blur(30px)` (`paint_panel`).
    pub(crate) fn topbar_color_at(&self, full: Rect, bar: Rect, at: egui::Pos2) -> Color32 {
        let under = self.topbar_under();
        let Some(w) = &self.wall else { return self.tk.window_bg.to_opaque().blend(under).blend(self.tk.panel) };
        // Muestra «cover» del fondo de 30 px (como `cover_uv`).
        let (iw, ih) = w.blur30.dimensions();
        let (wr, ir) = (full.width() / full.height(), iw as f32 / ih.max(1) as f32);
        let (u0, v0, uw, vh) = if ir > wr { (0.5 - wr / ir / 2.0, 0.0, wr / ir, 1.0) } else { (0.0, 0.5 - ir / wr / 2.0, 1.0, ir / wr) };
        let u = u0 + (at.x - full.left()) / full.width() * uw;
        let v = v0 + (at.y - full.top()) / full.height() * vh;
        let px = w.blur30.get_pixel(((u * iw as f32) as u32).min(iw.saturating_sub(1)), ((v * ih as f32) as u32).min(ih.saturating_sub(1))).0;
        let c = Color32::from_rgb(px[0], px[1], px[2]).blend(under);
        if !(self.tk.glass && w.glass.is_some()) {
            return c.blend(self.tk.panel);
        }
        // Píxel del panel de cristal (`wallpaper::glass_panel`: tinte y luego `saturate(1.5)`) y su opacidad en `at`.
        let [tr, tg, tb, ta] = self.tk.g_bg.to_srgba_unmultiplied();
        let ta = ta as f32 / 255.0;
        let mix = |c: u8, t: u8| c as f32 * (1.0 - ta) + t as f32 * ta;
        let (r, g, b) = (mix(px[0], tr), mix(px[1], tg), mix(px[2], tb));
        let lum = 0.213 * r + 0.715 * g + 0.072 * b;
        let sat = |c: f32| (lum + (c - lum) * 1.5).round().clamp(0.0, 255.0) as u8;
        let glass = Color32::from_rgb(sat(r), sat(g), sat(b));
        let sigma = 30.0;
        let a = (phi((at.x - bar.left()) / sigma) - phi((at.x - bar.right()) / sigma)) * (phi((at.y - bar.top()) / sigma) - phi((at.y - bar.bottom()) / sigma));
        c.lerp_to_gamma(glass, a.clamp(0.0, 1.0))
    }

    pub(crate) fn topbar(&mut self, ui: &mut egui::Ui, full: Rect, bar: Rect, ctx: &egui::Context, overlay: bool) {
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let p = ui.painter().clone();
        // Superpuesta (colapsable): nuestra regla le pone debajo blanco al 78 % (oscuro: rgba(18,18,18,.82)), y sus
        // esquinas de abajo van redondeadas como las de la página (el hueco del webview tiene la misma forma, ver main.rs).
        let under = overlay.then(|| self.topbar_under());
        let round = if overlay { crate::theme::WEB_RADIUS } else { 0.0 };
        self.paint_panel_round(&p, full, bar, under, round);
        let line = [pos2(bar.left() + round, bar.bottom()), pos2(bar.right() - round, bar.bottom())];
        if overlay {
            p.line_segment(line, Stroke::new(1.0, Color32::from_black_alpha(15)));
        }
        if self.tk.glass {
            p.line_segment(line, Stroke::new(1.0, self.tk.line));
        }
        // Zona libre: arrastre de la ventana y doble clic para maximizar.
        let drag = ui.interact(bar, ui.scope_id().with("drag"), Sense::click_and_drag());
        if drag.double_clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        } else if drag.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let at = |x: f32, y: f32| Rect::from_min_size(pos2(bar.left() + x, bar.top() + y), vec2(BTN, BTN));
        // ☰: el menú nativo de la aplicación, como Surf (spec 23; `glue::appmenu`).
        if self.tool_button(ui, at(7.0, 7.0), "topbar-menu", true, "menu").clicked() {
            self.app_menu();
        }
        if self.tool_button(ui, at(42.8, 7.0), "topbar-sidebar-toggle", true, "side").clicked() {
            self.act(Action::ToggleSidebar, ctx);
        }
        let ext_r = at(78.1, 7.0);
        if self.tool_button(ui, ext_r, "topbar-extensions", true, "ext").clicked() {
            self.ext_button(ext_r);
        }
        self.ext.button = ext_r;
        let (can_b, can_f, loading) = self.tabs.get(self.active).map(|t| (t.can_back, t.can_forward, t.loading)).unwrap_or_default();
        if self.tool_button(ui, at(self.kit.side_w - 103.0, 7.0), "nav-back", can_b, "back").clicked() {
            if let Some(w) = self.active_web() {
                w.back();
            }
        }
        if self.tool_button(ui, at(self.kit.side_w - 71.0, 7.0), "nav-forward", can_f, "fwd").clicked() {
            if let Some(w) = self.active_web() {
                w.forward();
            }
        }
        // Como en Surf, el botón no cambia mientras carga (spec 20, B.8): siempre recarga.
        let _ = loading;
        if self.tool_button(ui, at(self.kit.side_w - 39.0, 7.0), "nav-reload", true, "reload").clicked() {
            self.reload_active();
        }
        // Botones de ventana.
        let cap = |k: f32| Rect::from_min_size(pos2(bar.right() - k, bar.top() + 5.3), vec2(BTN, BTN));
        if self.tool_button(ui, cap(117.0), "window-minimize", true, "min").clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        if self.tool_button(ui, cap(78.0), "window-maximize", true, "max").clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }
        if self.tool_button(ui, cap(39.0), "window-close", true, "close").clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub(crate) fn sidebar(&mut self, ui: &mut egui::Ui, full: Rect, side: Rect, peeking: bool) {
        let tk = self.tk.clone();
        let p = ui.painter().clone();
        // La caja del `nav` de Surf mide siempre el alto de la ventana, aunque empiece bajo la barra superior.
        // Barra lateral asomada: el `nav` lleva `bg-blue-300/75` DEBAJO del fondo de `#left-sidebar` (spec 03).
        let veil = (peeking && !tk.glass).then(|| Color32::from_rgba_unmultiplied(147, 197, 253, 191));
        self.paint_panel(&p, full, Rect::from_min_size(side.min, vec2(side.width(), full.height())), veil);
        // Sin filo claro: en los temas de cristal el `::before` (z-index −1, `isolation`) tapa el `box-shadow` inset de
        // la caja de la barra lateral; en las capturas de Surf no se ve (12a, 13a).
        // Que los clics en zonas vacías de la barra no lleguen a lo de debajo.
        let bg = ui.interact(side, ui.scope_id().with("sidebar-bg"), Sense::click());
        if bg.secondary_clicked() {
            // Clic derecho en una zona vacía: menú de la barra lateral.
            self.kit_sidebar_menu(bg.interact_pointer_pos().unwrap_or(side.center()));
        }

        let x0 = side.left() + SIDE_PAD;
        let w = side.width() - 2.0 * SIDE_PAD;
        // Con la barra superior plegable la barra lateral llega hasta arriba y su contenido empieza 8 px más abajo:
        // pegado arriba quedaba raro, y los 42,5 px de la barra superior de Surf se veían demasiado bajos.
        let top = side.top() + if self.settings.collapsible_topbar && side.top() <= full.top() + 0.5 { 8.0 } else { 0.0 };
        let mut y = top;
        let mut activate: Option<usize> = None;
        let mut close: Option<usize> = None;
        let mut save: Option<usize> = None;

        // 1. Pestañas fijadas: rejilla de celdas iguales, solo el favicon.
        let pinned: Vec<usize> = (0..self.tabs.len()).filter(|&i| self.tabs[i].pinned).collect();
        if !pinned.is_empty() {
            let n = pinned.len() as f32;
            let cw = (w - 6.0 * (n - 1.0)) / n;
            for (k, &i) in pinned.iter().enumerate() {
                let r = Rect::from_min_size(pos2(x0 + k as f32 * (cw + 6.0), y), vec2(cw, PINNED_H));
                let id = self.tabs[i].id;
                let resp = ui.interact(r, ui.scope_id().with(("pin", id)), Sense::click_and_drag());
                let fill = if self.tab_is_active(i) { tk.tab_active } else if resp.hovered() { tk.tab_hover } else { tk.tab_pinned };
                let edge = if self.tab_is_active(i) { tk.tab_active_edge } else { tk.tab_pinned_edge };
                squircle(&p, r, 16.0, 0.33, fill, Some((0.75, edge)));
                self.paint_favicon(&p, Rect::from_center_size(r.center(), vec2(16.0, 16.0)), i);
                if resp.clicked() {
                    activate = Some(i);
                }
                if resp.middle_clicked() {
                    close = Some(i);
                }
                self.kit_tab_events(ui, i, r, &resp);
            }
            y += PINNED_H;
        }

        // 2. Selector de contexto: recorte del fondo + emoji + nombre + desplegable.
        y += 14.0;
        let sel = Rect::from_min_size(pos2(x0, y), vec2(w, 42.0));
        self.scopes.selector_rect = Some(sel);
        match &self.wall {
            Some(wl) => {
                let s = wl.sharp.resolution_vec2();
                let (rr, ir) = (sel.width() / sel.height(), s.x / s.y);
                let uv = if ir > rr { Rect::from_min_max(pos2(0.5 - rr / ir / 2.0, 0.0), pos2(0.5 + rr / ir / 2.0, 1.0)) } else { Rect::from_min_max(pos2(0.0, 0.5 - ir / rr / 2.0), pos2(1.0, 0.5 + ir / rr / 2.0)) };
                p.add(egui::epaint::RectShape::filled(sel, 12.0, Color32::WHITE).with_texture(wl.sharp.id(), uv));
            }
            None => {
                p.rect_filled(sel, 12.0, tk.tab_pinned);
            }
        }
        // Degradado bajo el nombre para que se lea: color base del fondo (`--base-color`) → transparente, de izquierda a derecha.
        let base = self.base_color();
        let name_fg = self.ctx_name_fg();
        let grad = Rect::from_min_max(pos2(sel.left() + 3.0, sel.top() + 7.0), pos2(sel.right() - 4.0, sel.bottom() - 7.0));
        // Surf lo difumina (`filter: blur(3.3px)`): bordes suaves, no un rectángulo duro (render/soft.rs).
        // Solo con fondo de escritorio (`.custom .title:before`): un contexto sin imagen no lleva degradado.
        if self.wall.is_some() {
            p.add(crate::render::soft::blurred_hgradient(grad, base, 3.3));
        }
        // Contexto activo (`contexts/`): emoji y nombre; el nombre se puede renombrar en el sitio (doble clic).
        let (_, name) = self.ctx_label();
        self.ctx_paint_icon(&p, Rect::from_center_size(pos2(sel.left() + 21.0, sel.center().y), vec2(21.0, 21.0)), 17.5);
        let drop = Rect::from_min_size(pos2(sel.right() - 38.5, sel.top() + 3.5), vec2(35.0, 35.0));
        // Clic en el nombre (`#context-name.open-desktop`): escritorio; Mayús+clic: Mis cosas; doble clic: renombrar.
        let name_r = Rect::from_min_max(sel.min, pos2(drop.left() - 2.0, sel.bottom()));
        let text_r = Rect::from_min_max(pos2(sel.left() + 38.8, sel.center().y - 11.0), pos2(drop.left() - 6.0, sel.center().y + 11.0));
        if !self.ctx_selector_name(ui, name_r, text_r) {
            let g = ellipsize(&p, &name, uifont(14.7, 450), name_fg, text_r.width());
            p.galley(pos2(text_r.left(), sel.center().y - 0.5 - g.size().y / 2.0), g, name_fg);
        }
        let dresp = ui.interact(drop, ui.scope_id().with("ctx-drop"), Sense::click());
        if dresp.clicked() {
            self.ctx_open_switcher(drop);
        }
        let drop_bg = if tk.dark { base.gamma_multiply(if dresp.hovered() { 0.95 } else { 0.8 }) } else { Color32::from_rgba_unmultiplied(238, 211, 243, if dresp.hovered() { 190 } else { 112 }) };
        p.rect_filled(drop, 9.8, drop_bg);
        self.icons.paint(&p, "chevron-down", Rect::from_center_size(drop.center(), vec2(18.0, 18.0)), tk.fg);
        y += 42.0;

        // 3. Lista de pestañas + «Nueva pestaña»: caja con scroll vertical sin barra (`overflow: hidden auto`, relleno
        // 6 px arriba y abajo). Si las pestañas no caben, el botón de la lista se apaga y aparece el del pie.
        y += 14.0;
        let list_box = Rect::from_min_max(pos2(x0, y), pos2(x0 + w, (side.bottom() - 146.0 - 14.0).max(y)));
        let rows: Vec<usize> = (0..self.tabs.len()).filter(|&i| !self.tabs[i].pinned && self.ctx_visible(i)).collect();
        let content_h = 6.0 + rows.len() as f32 * (TAB_H + TAB_GAP) + 39.5 + 6.0;
        let overflow = content_h > list_box.height() + 0.5;
        let active_row = rows.iter().position(|&i| i == self.active && !self.desk.visible());
        let scroll = self.sidebar_scroll(ui, list_box, content_h, active_row.map(|k| (self.tabs[rows[k]].id, 6.0 + k as f32 * (TAB_H + TAB_GAP))), rows.len());
        let lp = p.with_clip_rect(list_box.intersect(p.clip_rect()));
        y = list_box.top() + 6.0 - scroll;
        for &i in &rows {
            let r = Rect::from_min_size(pos2(x0, y), vec2(w, TAB_H));
            y += TAB_H + TAB_GAP;
            let id = self.tabs[i].id;
            let vis = r.intersect(list_box);
            if vis.height() <= 0.5 {
                // Fuera de la vista: no se pinta, pero su caja sigue contando para soltar una pestaña arrastrada.
                self.kit.tab_rects.push(crate::kit::drag::TabRect { id, rect: r, pinned: false });
                continue;
            }
            let p = &lp;
            let resp = ui.interact(vis, ui.scope_id().with(("tab", id)), Sense::click_and_drag());
            let xr = Rect::from_min_size(pos2(r.left() + 8.4, r.top() + 8.75), vec2(23.0, 23.0));
            let sr = Rect::from_min_size(pos2(r.right() - 33.4, r.top() + 7.75), vec2(25.0, 25.0));
            // Durante un arrastre de pestaña no hay `:hover` (como en el arrastre HTML5 de Surf).
            let hovered = ui.rect_contains_pointer(vis) && !self.kit_dragging();
            let xresp = (hovered && xr.intersects(list_box)).then(|| ui.interact(xr.intersect(list_box), ui.scope_id().with(("tabx", id)), Sense::click()));
            let sresp = (hovered && sr.intersects(list_box)).then(|| ui.interact(sr.intersect(list_box), ui.scope_id().with(("tabs", id)), Sense::click()));
            if self.tab_is_active(i) {
                squircle(p, r, 16.0, 0.33, tk.tab_active, Some((0.75, tk.tab_active_edge)));
            } else if hovered {
                squircle(p, r, 16.0, 0.33, tk.tab_hover, None);
            }
            let fav = Rect::from_min_size(pos2(r.left() + 11.9, r.top() + 12.25), vec2(16.0, 16.0));
            if hovered {
                if xresp.as_ref().is_some_and(|x| x.hovered()) {
                    p.rect_filled(xr, 7.0, tk.btn_hover);
                }
                self.icons.paint(p, "tab-close", fav, tk.tab_fg);
                if sresp.as_ref().is_some_and(|x| x.hovered()) {
                    p.rect_filled(sr, 7.0, tk.btn_hover);
                }
                self.stuff_paint_save_icon(p, sr, i, tk.tab_fg);
            } else {
                self.paint_favicon(p, fav, i);
                // Guardando / hecho / error se ven aunque no haya ratón encima.
                if self.stuff_tab_state(self.tabs[i].id).is_some() {
                    self.stuff_paint_save_icon(p, sr, i, tk.tab_fg);
                }
            }
            let mut max_w = if hovered { w - 80.9 } else { w - 53.1 };
            // Barras de audio a la derecha del título cuando suena y no hay ratón encima (spec 20, B.9).
            let bars = self.tabs[i].audible && !hovered;
            if bars {
                max_w -= 17.0;
            }
            // «Renombrar pestaña»: el título pasa a ser un campo de texto en la propia fila.
            if !self.kit_rename_ui(ui, i, Rect::from_min_size(pos2(r.left() + 37.7, r.top() + 9.5), vec2(max_w, 21.0))) {
                // `.title`: `letter-spacing: .11px` (sin él cabe una letra de más antes de «…»).
                let galley = ellipsize_ls(p, self.tabs[i].label(), uifont(14.0, 420), tk.tab_fg, max_w, 0.11);
                let end = r.left() + 37.7 + galley.size().x;
                p.galley(pos2(r.left() + 37.7, r.top() + 9.5 + (21.0 - galley.size().y) / 2.0), galley, tk.tab_fg);
                if bars {
                    // 1.5ch ≈ 11 px, opacidad .35; quietas si la pestaña está silenciada.
                    let br = Rect::from_min_size(pos2(end + 6.0, r.center().y - 5.5), vec2(11.0, 11.0));
                    let still = self.life_muted(id);
                    crate::life::ui::paint_audio_bars(p, br, tk.tab_fg.gamma_multiply(if still { 0.2 } else { 0.35 }), p.ctx().input(|i| i.time), id, still);
                }
            }
            if xresp.is_some_and(|x| x.clicked()) || resp.middle_clicked() {
                close = Some(i);
            } else if sresp.as_ref().is_some_and(|x| x.clicked()) {
                save = Some(i);
            } else if resp.clicked() {
                activate = Some(i);
            }
            self.kit_tab_events(ui, i, r, &resp);
        }
        // «Nueva pestaña» de la lista o, si la lista desborda, la del pie (`.flex-shrink-0`, 43 px de alto).
        let nt = if overflow { Rect::from_min_size(pos2(x0, list_box.bottom() + 14.0), vec2(w, 43.0)) } else { Rect::from_min_size(pos2(x0, y), vec2(w, 39.5)) };
        let resp = ui.interact(nt, ui.scope_id().with("newtab"), Sense::click());
        if resp.hovered() {
            let down = resp.is_pointer_button_down_on();
            squircle(&p, if down { nt.shrink(1.0) } else { nt }, 16.0, 0.33, if down { tk.btn_active } else { tk.btn_hover }, None);
        }
        self.icons.paint(&p, "plus", Rect::from_min_size(pos2(nt.left() + 14.0, nt.center().y - 9.0), vec2(18.0, 18.0)), tk.fg);
        // `letter-spacing: .15px`, como el botón de Surf.
        let ng = crate::kit::text(ui.ctx(), crate::i18n::tr("Nueva pestaña"), uifont(14.7, 400), tk.fg, 0.15, None);
        p.galley(pos2(nt.left() + 39.0, nt.center().y - 0.5 - ng.size().y / 2.0), ng, tk.fg);
        if resp.clicked() {
            self.open_bar(true, String::new());
        }

        // 4. Pie (`.sidebar-meta`, 110 px). Su degradado no existe en pantalla: el CSS usa `--mixed-bg-transparent`, que
        // Surf no define, y Chromium descarta la declaración entera. Solo se ve la trama de puntos de `::after`.
        let meta = Rect::from_min_max(pos2(side.left(), side.bottom() - 105.5), pos2(side.right(), side.bottom() + 4.5));
        crate::render::soft::dot_noise(&p, meta);
        // Pila de «Mis cosas» (abajo a la izquierda).
        self.stuff_stack(ui, side);
        // Botón «Preguntar»; con el bloc de notas abierto pasa a «Cerrar chat» con el recuadro azul fijo.
        let notes_open = self.notes.open;
        let label = if notes_open { "Cerrar chat" } else { "Preguntar" };
        let lw = crate::kit::text(ui.ctx(), label, uifont(17.5, 500), Color32::WHITE, 0.0, None).size().x;
        let aw = (39.5 + lw + 10.0).max(125.3);
        let ask = Rect::from_min_size(pos2(side.right() - 6.9 - aw, side.bottom() - 42.5), vec2(aw, 40.0));
        let aresp = ui.interact(ask, ui.scope_id().with("ask"), Sense::click());
        self.kit.tips.offer(crate::kit::tooltip::Kind::Css, aresp.id, ask, aresp.hovered(), false, "Chat (Ctrl + E)");
        if aresp.hovered() || notes_open {
            p.rect_filled(ask, 10.5, tk.ask_bg);
        }
        if aresp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if aresp.clicked() {
            self.notes_toggle();
        }
        // En cristal, `#left-sidebar button, span { color: var(--g-fg) }`: oscuro en Cristal 2 claro (captura 12a).
        let ask_fg = if tk.glass { tk.fg } else { Color32::WHITE };
        self.icons.paint(&p, "ask-face", Rect::from_min_size(pos2(ask.left() + 7.0, ask.top() + 7.0), vec2(29.0, 26.0)), ask_fg);
        p.text(pos2(ask.left() + 39.5, ask.center().y - 0.5), Align2::LEFT_CENTER, crate::i18n::tr(label), uifont(17.5, 500), ask_fg);
        // Flotante con los tres botones «magnéticos» que salen al pasar el ratón (chat/floaty.rs).
        self.ask_floaty(ui, ask);

        // Tirador de ancho (encima de todo lo demás de la barra).
        self.kit_sidebar_end(ui, side, top, peeking);

        if let Some(i) = save {
            self.stuff_tab_button(i);
        }
        if let Some(i) = close {
            self.close_tab(i);
        } else if let Some(i) = activate {
            self.tab_clicked(i);
        }
    }

    /// Desplazamiento de la lista de pestañas: rueda del ratón encima de la lista y, cuando cambia la pestaña activa
    /// (o se abre una), la lleva a la vista como el `scrollIntoView` de Surf. `active` = (id, y dentro del contenido).
    fn sidebar_scroll(&self, ui: &egui::Ui, list_box: Rect, content_h: f32, active: Option<(crate::web::TabId, f32)>, n: usize) -> f32 {
        let sid = egui::Id::unique("surf-tab-list-scroll");
        let (mut off, last) = ui.ctx().data(|d| d.get_temp::<(f32, Option<crate::web::TabId>, usize)>(sid)).map(|(o, a, k)| (o, (a, k))).unwrap_or((0.0, (None, 0)));
        if ui.rect_contains_pointer(list_box) {
            off -= ui.input(|i| i.smooth_scroll_delta.y);
        }
        if let Some((id, top)) = active {
            if last != (Some(id), n) {
                let (a, b) = (top, top + TAB_H);
                if a - 6.0 < off {
                    off = a - 6.0;
                } else if b + 6.0 > off + list_box.height() {
                    off = b + 6.0 - list_box.height();
                }
            }
        }
        let off = off.clamp(0.0, (content_h - list_box.height()).max(0.0));
        ui.ctx().data_mut(|d| d.insert_temp(sid, (off, active.map(|a| a.0), n)));
        off
    }

    pub(crate) fn paint_favicon(&mut self, p: &egui::Painter, r: Rect, i: usize) {
        if self.tabs[i].favicon.is_none() && !self.tabs[i].favicon_tried {
            self.tabs[i].favicon_tried = true;
            if let Some(png) = favicon_path(&self.profile, &self.tabs[i].url).and_then(|f| std::fs::read(f).ok()) {
                self.tabs[i].favicon = favicon_texture(p.ctx(), self.tabs[i].id, &png);
            }
        }
        match &self.tabs[i].favicon {
            // Suena y están activados los iconos giratorios: el favicon gira (spec 20, B.9).
            Some(tex) if self.tabs[i].audible && self.settings.turntable_favicons() => {
                crate::life::ui::paint_spinning(p, r, tex, p.ctx().input(|i| i.time));
            }
            Some(tex) => {
                p.add(egui::epaint::RectShape::filled(r, 2.0, Color32::WHITE).with_texture(tex.id(), UV));
            }
            None => {
                let icon = if self.tabs[i].web.is_some() { "favicon-fallback" } else { "favicon-globe" };
                let tint = if icon == "favicon-fallback" { Color32::from_rgba_unmultiplied(120, 124, 135, 110) } else { self.tk.tab_fg.gamma_multiply(0.6) };
                self.icons.paint(p, icon, r, tint);
            }
        }
    }

}
