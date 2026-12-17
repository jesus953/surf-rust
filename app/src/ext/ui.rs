//! Flotantes de las extensiones: el desplegable del botón (el `.popover-content` de Surf, svelte-15udem, con su
//! `<browser-action-list>`) y el diálogo de permisos antes de instalar.
use eframe::egui;
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense};

use crate::i18n::tr;
use crate::kit::{self, rgba, Shadow};
use crate::theme::ui as uifont;
use crate::App;

/// `.popover-content`: 200 px (280 vacío); `.installed-extensions`: padding y hueco .75rem.
const W: f32 = 200.0;
const W_EMPTY: f32 = 280.0;
const PAD: f32 = 10.5;
/// `browser-action`: 28×28, hueco .5rem.
const ACTION: f32 = 28.0;
const ACTION_GAP: f32 = 7.0;
/// `rounded-xl`.
const RADIUS: f32 = 10.5;
/// Texto del desplegable (`color: #586884`).
const FG: Color32 = Color32::from_rgb(0x58, 0x68, 0x84);

/// `radial-gradient(143.56% 143.56% at 50% -43.39%, #eef4ff 0%, #ecf3ff 50%, #d2e2ff 100%)`.
fn popover_color(r: Rect, q: Pos2) -> Color32 {
    let c = pos2(r.center().x, r.top() - 0.4339 * r.height());
    let (rx, ry) = (1.4356 * r.width(), 1.4356 * r.height());
    let t = (((q.x - c.x) / rx).powi(2) + ((q.y - c.y) / ry).powi(2)).sqrt().clamp(0.0, 1.0);
    let stops = [(0.0, [0xee, 0xf4, 0xff]), (0.5, [0xec, 0xf3, 0xff]), (1.0, [0xd2, 0xe2, 0xff])];
    let (a, b) = if t <= 0.5 { (stops[0], stops[1]) } else { (stops[1], stops[2]) };
    let f = ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    let ch = |i: usize| (a.1[i] as f32 + (b.1[i] as f32 - a.1[i] as f32) * f).round() as u8;
    Color32::from_rgb(ch(0), ch(1), ch(2))
}

/// Rectángulo redondeado relleno con un color que depende del punto (malla de franjas horizontales).
fn fill_rounded(p: &egui::Painter, rect: Rect, radius: f32, color: impl Fn(Pos2) -> Color32) {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let mut ys: Vec<f32> = Vec::new();
    let steps = (r.ceil() as usize).max(2);
    for i in 0..=steps {
        ys.push(rect.top() + r * i as f32 / steps as f32);
    }
    let mid = ((rect.height() - 2.0 * r) / 12.0).ceil().max(1.0) as usize;
    for i in 1..mid {
        ys.push(rect.top() + r + (rect.height() - 2.0 * r) * i as f32 / mid as f32);
    }
    for i in 0..=steps {
        ys.push(rect.bottom() - r + r * i as f32 / steps as f32);
    }
    ys.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    let extent = |y: f32| {
        let dy = if y < rect.top() + r { rect.top() + r - y } else if y > rect.bottom() - r { y - (rect.bottom() - r) } else { 0.0 };
        let dx = r - (r * r - dy.min(r) * dy.min(r)).max(0.0).sqrt();
        (rect.left() + dx, rect.right() - dx)
    };
    const COLS: usize = 8;
    let mut mesh = egui::Mesh::default();
    for (row, &y) in ys.iter().enumerate() {
        let (xl, xr) = extent(y);
        for c in 0..=COLS {
            let q = pos2(xl + (xr - xl) * c as f32 / COLS as f32, y);
            mesh.colored_vertex(q, color(q));
        }
        if row > 0 {
            let (a, b) = (((row - 1) * (COLS + 1)) as u32, (row * (COLS + 1)) as u32);
            for c in 0..COLS as u32 {
                mesh.add_triangle(a + c, a + c + 1, b + c);
                mesh.add_triangle(a + c + 1, b + c + 1, b + c);
            }
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// `.action-button`: fondo blanco al 40 % (80 % al pasar), radio .5rem, padding .5rem.
fn action_button(p: &egui::Painter, r: Rect, hovered: bool) {
    kit::rrect(p, r, 7.0, Color32::from_white_alpha(if hovered { 204 } else { 102 }), None);
}

impl App {
    fn ext_icon(&mut self, ctx: &egui::Context, i: usize) -> Option<egui::TextureHandle> {
        let e = self.ext.list.get(i)?;
        let key = format!("{}|{}", e.id, e.manifest.version);
        if let Some(t) = self.ext.icons_get(&key) {
            return t;
        }
        let px = (20.0 * ctx.pixels_per_point()).ceil() as u32;
        let tex = e.manifest.icon_path(&e.dir, px).and_then(|path| {
            // El archivo es de la extensión: solo dentro de su carpeta y con un tamaño sensato.
            let meta = std::fs::metadata(&path).ok()?;
            if meta.len() > 4 * 1024 * 1024 || !path.starts_with(&e.dir) {
                return None;
            }
            let img = image::open(&path).ok()?.to_rgba8();
            let img = if img.width() > 256 || img.height() > 256 { image::imageops::resize(&img, 128, 128, image::imageops::FilterType::Triangle) } else { img };
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            Some(ctx.load_texture(format!("ext-icon-{key}"), ci, egui::TextureOptions::LINEAR))
        });
        self.ext.icons_put(key, tex.clone());
        tex
    }

    /// El desplegable del botón de extensiones.
    pub(crate) fn ext_popover_ui(&mut self, ctx: &egui::Context, full: Rect) {
        if !self.ext.popover {
            self.ext.popover_rect = None;
            return;
        }
        let n = self.ext.list.len();
        let empty = n == 0;
        let w = if empty { W_EMPTY } else { W };
        let inner_w = w - 2.0 * PAD;
        // Iconos en filas centradas.
        let per_row = (((inner_w + ACTION_GAP) / (ACTION + ACTION_GAP)).floor() as usize).max(1);
        let rows = n.div_ceil(per_row).max(1);
        let grid_h = (rows as f32 * ACTION + (rows - 1) as f32 * ACTION_GAP).max(28.0);
        let btn_font = uifont(13.0, 500);
        let add_label = tr("Añadir extensión");
        let add_g = kit::text(ctx, add_label, btn_font.clone(), FG, 0.0, None);
        const BTN_H: f32 = 32.0;
        // Texto vacío de Surf (con «gestores de contraseñas» en negrita).
        let (h, empty_layout) = if empty {
            let tw = w - 2.0 * 21.0 - 2.0 * 7.0;
            let mut job = egui::text::LayoutJob::default();
            let fmt = |wt: u16| egui::TextFormat { font_id: uifont(14.0, wt), color: FG, line_height: Some(21.0), ..Default::default() };
            job.append(tr("Surf incluye compatibilidad experimental con extensiones, de momento limitada a los "), 0.0, fmt(400));
            job.append(tr("gestores de contraseñas"), 0.0, fmt(700));
            job.append(tr(" más populares."), 0.0, fmt(400));
            job.wrap.max_width = tw;
            let g1 = ctx.fonts_mut(|f| f.layout_job(job));
            let mut job2 = egui::text::LayoutJob::default();
            job2.append(tr("Busca tu gestor de contraseñas favorito en la Chrome Web Store e instálalo para usarlo con Surf."), 0.0, fmt(400));
            job2.wrap.max_width = tw;
            let g2 = ctx.fonts_mut(|f| f.layout_job(job2));
            let h = 14.0 + 7.0 + g1.size().y + 10.5 + g2.size().y + 10.5 + BTN_H + 7.0 + 14.0;
            (h, Some((g1, g2)))
        } else {
            (PAD + grid_h + PAD + 3.5 + BTN_H + PAD, None)
        };
        // `position: bottom`, `sideOffset: 3`, centrado con el botón y dentro de la ventana.
        let b = self.ext.button;
        let x = (b.center().x - w / 2.0).clamp(full.left() + 8.0, (full.right() - w - 8.0).max(full.left() + 8.0));
        let rect = Rect::from_min_size(pos2(x, b.bottom() + 3.0), vec2(w, h));
        self.ext.popover_rect = Some(rect);
        self.overlays.push((rect, RADIUS));
        // Anillo suavizado del contorno encima de la página (el borde `#e5e7eb` es opaco).
        self.kit.out.edges.push(crate::render::shadow::Edge { rect, radius: RADIUS, color: Color32::from_rgb(0xe5, 0xe7, 0xeb), bottom: None });
        // `shadow-xl`: 0 20px 25px -5px rgb(0 0 0 / .1), 0 8px 10px -6px rgb(0 0 0 / .1).
        for (dy, blur, spread) in [(20.0, 25.0, -5.0), (8.0, 10.0, -6.0)] {
            self.kit.out.shadows.push(Shadow { rect, radius: RADIUS, offset: vec2(0.0, dy), blur, spread, color: rgba(0, 0, 0, 0.1) });
        }

        let mut clicked: Option<usize> = None;
        let mut menu: Option<(usize, Pos2)> = None;
        let mut add = false;
        let mut gear = false;
        let modal = self.kit.modal_open();
        egui::Area::new(egui::Id::unique("surf-ext-popover")).order(egui::Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
            ui.set_clip_rect(full);
            ui.allocate_rect(rect, Sense::hover());
            let p = ui.painter().clone();
            fill_rounded(&p, rect, RADIUS, |q| popover_color(rect, q));
            kit::rrect(&p, rect, RADIUS, Color32::TRANSPARENT, Some((1.0, Color32::from_rgb(0xe5, 0xe7, 0xeb))));
            if let Some((g1, g2)) = &empty_layout {
                let mut y = rect.top() + 14.0 + 7.0;
                p.galley(pos2(rect.left() + 28.0, y), g1.clone(), FG);
                y += g1.size().y + 10.5;
                p.galley(pos2(rect.left() + 28.0, y), g2.clone(), FG);
                y += g2.size().y + 10.5;
                let label = tr("Abrir Web Store");
                let g = kit::text(ctx, label, btn_font.clone(), FG, 0.0, None);
                let br = Rect::from_min_size(pos2(rect.left() + 28.0, y), vec2(g.size().x + 14.0, BTN_H));
                let r = ui.interact(br, ui.scope_id().with("ext-store"), Sense::click());
                action_button(&p, br, r.hovered() && !modal);
                p.galley(pos2(br.left() + 7.0, br.center().y - g.size().y / 2.0), g, FG);
                if r.clicked() {
                    add = true;
                }
                return;
            }
            // Iconos (`browser-action-list`: flex-wrap, centrados).
            let top = rect.top() + PAD;
            for row in 0..rows {
                let in_row = (n - row * per_row).min(per_row);
                let row_w = in_row as f32 * ACTION + (in_row.saturating_sub(1)) as f32 * ACTION_GAP;
                let x0 = rect.center().x - row_w / 2.0;
                for c in 0..in_row {
                    let i = row * per_row + c;
                    let ar = Rect::from_min_size(pos2(x0 + c as f32 * (ACTION + ACTION_GAP), top + row as f32 * (ACTION + ACTION_GAP)), vec2(ACTION, ACTION));
                    let resp = ui.interact(ar, ui.scope_id().with(("ext-action", i)), Sense::click());
                    let enabled = self.ext.list[i].enabled;
                    if resp.hovered() && !modal {
                        kit::rrect(&p, ar, 4.0, Color32::from_white_alpha(77), None);
                    }
                    let ir = Rect::from_center_size(ar.center(), vec2(20.0, 20.0));
                    let tint = if enabled { Color32::WHITE } else { Color32::from_white_alpha(90) };
                    match self.ext_icon(ctx, i) {
                        Some(t) => {
                            p.image(t.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
                        }
                        None => {
                            let initial = self.ext.list[i].manifest.name.chars().next().unwrap_or('?').to_uppercase().to_string();
                            kit::rrect(&p, ir, 4.0, FG.gamma_multiply(if enabled { 1.0 } else { 0.4 }), None);
                            p.text(ir.center(), Align2::CENTER_CENTER, initial, uifont(12.0, 700), Color32::WHITE);
                        }
                    }
                    let e = &self.ext.list[i];
                    let tip = match (&e.manifest.title, e.enabled) {
                        (_, false) => format!("{} ({})", e.manifest.name, tr("desactivada")),
                        (Some(t), true) if *t != e.manifest.name => format!("{}: {t}", e.manifest.name),
                        _ => e.manifest.name.clone(),
                    };
                    self.kit.tips.offer(kit::tooltip::Kind::Button, resp.id, ar, resp.hovered() && !modal, resp.is_pointer_button_down_on(), &tip);
                    if resp.clicked() {
                        clicked = Some(i);
                    }
                    if resp.secondary_clicked() {
                        menu = Some((i, resp.interact_pointer_pos().unwrap_or(ar.center())));
                    }
                }
            }
            // `.button-group`: «+ Añadir extensión» y el engranaje (abre Ajustes).
            let by = top + grid_h + PAD + 3.5;
            let aw = 7.0 + 16.0 + 3.5 + add_g.size().x + 7.0;
            let gw = 40.0;
            let total = aw + 3.5 + gw;
            let x0 = rect.center().x - total / 2.0;
            let ar = Rect::from_min_size(pos2(x0, by), vec2(aw, BTN_H));
            let gr = Rect::from_min_size(pos2(ar.right() + 3.5, by), vec2(gw, BTN_H));
            let ra = ui.interact(ar, ui.scope_id().with("ext-add"), Sense::click());
            let rg = ui.interact(gr, ui.scope_id().with("ext-gear"), Sense::click());
            action_button(&p, ar, ra.hovered() && !modal);
            action_button(&p, gr, rg.hovered() && !modal);
            self.icons.paint(&p, "plus", Rect::from_center_size(pos2(ar.left() + 7.0 + 8.0, ar.center().y), vec2(16.0, 16.0)), FG);
            p.galley(pos2(ar.left() + 7.0 + 16.0 + 3.5, ar.center().y - add_g.size().y / 2.0), add_g.clone(), FG);
            self.icons.paint(&p, "settings-general", Rect::from_center_size(gr.center(), vec2(16.0, 16.0)), FG);
            add |= ra.clicked();
            gear = rg.clicked();
        });

        if let Some(i) = clicked {
            self.ext_activate(i);
        }
        if let Some((i, pos)) = menu {
            self.ext_icon_menu(i, pos);
        }
        if add {
            self.ext.popover = false;
            self.new_tab(super::STORE_URL, true);
        }
        if gear {
            self.ext.popover = false;
            self.open_settings(ctx);
            self.setwin.set_page(crate::settings::Page::Extensions);
        }
        // Se cierra con Escape o con un clic fuera (salvo el que lo abrió y mientras hay un menú del kit encima).
        let just = self.ext.popover_opened.is_some_and(|t| t.elapsed().as_millis() < 150);
        let pressed = ctx.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
        if !modal && !just {
            if let Some(pos) = pressed {
                if !rect.contains(pos) && !self.ext.button.contains(pos) {
                    self.ext.popover = false;
                }
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.ext.popover = false;
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    /// Menú contextual de un icono (kit): opciones, actualizar, activar/desactivar, desinstalar.
    fn ext_icon_menu(&mut self, i: usize, pos: Pos2) {
        use crate::kit::context_menu::{ContextMenu, Item};
        let Some(e) = self.ext.list.get(i) else { return };
        let has_options = e.manifest.options.is_some();
        let toggle = if e.enabled { Item::action("ext.disable", "ctx-close", tr("Desactivar")) } else { Item::action("ext.enable", "settings-check", tr("Activar")) };
        let items = vec![
            Item::action("ext.options", "settings-general", tr("Opciones")).disabled(!has_options).arg(i as u64),
            Item::action("ext.update", "ctx-reload", tr("Buscar actualización")).arg(i as u64),
            toggle.arg(i as u64),
            Item::sep(),
            Item::action("ext.uninstall", "ctx-trash", tr("Desinstalar")).danger().arg(i as u64),
        ];
        self.kit_open_menu(ContextMenu::new(pos, items));
    }

    /// Diálogo «¿Añadir …?» con los permisos que pide la extensión (antes de instalarla o de actualizarla si pide más).
    pub(crate) fn ext_confirm_ui(&mut self, ctx: &egui::Context, full: Rect) {
        let Some(s) = &self.ext.confirm else {
            self.ext.confirm_rect = None;
            return;
        };
        let dark = self.tk.dark;
        let (bg, fg, muted, line) = if dark {
            (Color32::from_rgb(0x23, 0x23, 0x2a), Color32::from_rgb(0xf3, 0xf4, 0xf6), Color32::from_rgb(0x9c, 0xa3, 0xaf), Color32::from_rgb(0x3f, 0x3f, 0x46))
        } else {
            (Color32::WHITE, Color32::from_rgb(0x1f, 0x29, 0x37), Color32::from_rgb(0x6b, 0x72, 0x80), Color32::from_rgb(0xe5, 0xe7, 0xeb))
        };
        let w = 440.0;
        let tw = w - 42.0;
        let title = match &s.installed_version {
            Some(v) => format!("{} «{}» ({v} → {})", tr("¿Actualizar"), s.manifest.name, s.manifest.version) + "?",
            None => format!("{} «{}»?", tr("¿Añadir"), s.manifest.name),
        };
        let tg = kit::text(ctx, &title, uifont(17.0, 600), fg, 0.0, Some(tw));
        let lead = if s.warnings.is_empty() { tr("No necesita permisos especiales.") } else { tr("Podrá:") };
        let lg = kit::text(ctx, lead, uifont(14.0, 400), muted, 0.0, Some(tw));
        let wg: Vec<_> = s
            .warnings
            .iter()
            .map(|t| {
                let mut job = egui::text::LayoutJob::single_section(t.clone(), egui::TextFormat { font_id: uifont(14.0, 400), color: fg, line_height: Some(20.0), ..Default::default() });
                job.wrap.max_width = tw - 16.0;
                ctx.fonts_mut(|f| f.layout_job(job))
            })
            .collect();
        let list_h: f32 = wg.iter().map(|g| g.size().y + 6.0).sum();
        let h = 21.0 + tg.size().y + 12.0 + lg.size().y + 8.0 + list_h + 18.0 + 34.9 + 21.0;
        let rect = Rect::from_center_size(full.center(), vec2(w, h));
        self.ext.confirm_rect = Some(rect);
        self.overlays.push((rect, 14.0));
        self.kit.out.edges.push(crate::render::shadow::Edge { rect, radius: 14.0, color: bg.blend(line), bottom: None });
        self.kit.out.shadows.push(Shadow { rect, radius: 14.0, offset: vec2(0.0, 8.0), blur: 30.0, spread: 0.0, color: rgba(0, 0, 0, 0.18) });
        let ok_label = if s.installed_version.is_some() { tr("Actualizar") } else { tr("Añadir extensión") };
        let mut decision: Option<bool> = None;
        egui::Area::new(egui::Id::unique("surf-ext-confirm")).order(egui::Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
            ui.set_clip_rect(full);
            ui.allocate_rect(rect, Sense::hover());
            let p = ui.painter().clone();
            kit::rrect(&p, rect, 14.0, bg, Some((1.0, line)));
            let mut y = rect.top() + 21.0;
            p.galley(pos2(rect.left() + 21.0, y), tg.clone(), fg);
            y += tg.size().y + 12.0;
            p.galley(pos2(rect.left() + 21.0, y), lg.clone(), muted);
            y += lg.size().y + 8.0;
            for g in &wg {
                p.circle_filled(pos2(rect.left() + 21.0 + 4.0, y + 10.0), 2.0, fg);
                p.galley(pos2(rect.left() + 21.0 + 16.0, y), g.clone(), fg);
                y += g.size().y + 6.0;
            }
            let by = rect.bottom() - 21.0 - 34.9;
            let f = uifont(12.6, 600);
            let okw = kit::text(ctx, ok_label, f.clone(), Color32::WHITE, 0.0, None).size().x + 30.0;
            let cl = tr("Cancelar");
            let cw = kit::text(ctx, cl, f.clone(), fg, 0.0, None).size().x + 30.0;
            let okr = Rect::from_min_size(pos2(rect.right() - 21.0 - okw, by), vec2(okw, 34.9));
            let cr = Rect::from_min_size(pos2(okr.left() - 10.0 - cw, by), vec2(cw, 34.9));
            let ok = ui.interact(okr, ui.scope_id().with("ok"), Sense::click());
            let cancel = ui.interact(cr, ui.scope_id().with("cancel"), Sense::click());
            kit::rrect(&p, okr, 7.0, if ok.hovered() { Color32::from_rgb(0x1d, 0x4e, 0xd8) } else { Color32::from_rgb(0x25, 0x63, 0xeb) }, None);
            p.text(okr.center(), Align2::CENTER_CENTER, ok_label, f.clone(), Color32::WHITE);
            let cbg = if dark { Color32::from_rgb(0x33, 0x33, 0x3a) } else if cancel.hovered() { Color32::from_rgb(0xe5, 0xe7, 0xeb) } else { Color32::from_rgb(0xf3, 0xf4, 0xf6) };
            kit::rrect(&p, cr, 7.0, cbg, None);
            p.text(cr.center(), Align2::CENTER_CENTER, cl, f, fg);
            if ok.clicked() {
                decision = Some(true);
            } else if cancel.clicked() {
                decision = Some(false);
            }
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            decision = Some(false);
        }
        match decision {
            Some(true) => {
                if let Some(s) = self.ext.confirm.take() {
                    self.ext_commit(s);
                }
            }
            Some(false) => {
                if let Some(s) = self.ext.confirm.take() {
                    super::install::discard(&s);
                    self.kit.toasts.info(tr("Instalación cancelada"));
                }
            }
            None => {}
        }
    }
}

impl super::Exts {
    pub(super) fn icons_get(&self, key: &str) -> Option<Option<egui::TextureHandle>> {
        self.icons.get(key).cloned()
    }

    pub(super) fn icons_put(&mut self, key: String, t: Option<egui::TextureHandle>) {
        self.icons.insert(key, t);
    }
}
