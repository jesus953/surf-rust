//! Pintura de la ventana de Ajustes (spec/09). Medidas en px CSS de Surf (área útil 984×761, dpr 1).
//! Todo se pinta a mano con el pintor de egui; solo los campos de texto son widgets de egui.
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Galley, Painter, Pos2, Rect, Sense, Stroke, TextureHandle};

use super::{ai, ext, model, Page, Request, WinState};
use crate::colors::Preset;
use crate::i18n::{self, t, Lang};
use crate::kit::dropdown::{Dropdown, Entry, Glyph, Row};
use crate::kit::rrect;
use crate::theme;

const BAR_H: f32 = 68.2;
const PAD: f32 = 42.0;
const ARTICLE_W: f32 = 630.0;
const SCROLLBAR_W: f32 = 15.0;
const ACCENT: Color32 = Color32::from_rgb(255, 78, 237);

const URL_EXPERIMENTAL: &str = "https://deta.notion.site/Experimental-Mode-152a5244a717801587dfcb374536b73d";
const URL_SMART_NOTES: &str = "https://deta.notion.site/Smart-Notes-17da5244a717805c8525eec0d42f7598";
const URL_AI_MANUAL: &str = "https://deta.notion.site/Using-different-AI-models-in-Surf-199a5244a71780e196fbd02db590e8f4";
const URL_WEB_STORE: &str = "https://chromewebstore.google.com/";

/// Qué desplegable está abierto (el `target` del desplegable del kit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Select {
    Language = 1,
    Search = 2,
    Model = 3,
    Provider = 4,
    Theme = 5,
    Saver = 6,
}

impl Select {
    fn from_u64(v: u64) -> Option<Self> {
        Some(match v {
            1 => Select::Language,
            2 => Select::Search,
            3 => Select::Model,
            4 => Select::Provider,
            5 => Select::Theme,
            6 => Select::Saver,
            _ => return None,
        })
    }
}

/// Estado de la interfaz (se reinicia al abrir la ventana).
#[derive(Default)]
pub(super) struct UiState {
    pub scroll: f32,
    content_h: f32,
    thumb_drag: Option<(f32, f32)>,
    licenses: [bool; 2],
    provider_open: bool,
    /// Proveedor elegido en «Configurar proveedor integrado»: «open-ai», «anthropic», «google» o id de un personalizado.
    provider: String,
    key_draft: String,
    css_draft: Option<String>,
    css_status: Option<(&'static str, Instant)>,
    confirm_uninstall: Option<ext::ExtInfo>,
    images: HashMap<&'static str, (TextureHandle, f32)>,
    /// Momento del último cambio de cada interruptor (para su animación).
    last_page: Option<Page>,
}

/// Colores de la ventana: los de Surf (claro, siempre) o las hojas de cristal del parche 41.
struct Pal {
    glass: bool,
    bg: Color32,
    bar: Color32,
    bar_line: Color32,
    tab_active: Color32,
    tab_hover: Color32,
    text: Color32,
    muted: Color32,
    card: Color32,
    /// Borde inferior (Surf) o completo (cristal).
    card_line: Color32,
    card_full_border: bool,
    link: Color32,
    field: Color32,
    field_line: Color32,
    surf_select: Color32,
    radio_frame: Color32,
    radio_hover: Color32,
    radio_text: Color32,
    pill_btn: Color32,
    ext_item: Color32,
    ext_line: Color32,
    track: Color32,
    thumb: Color32,
    code_bg: Color32,
    dark: bool,
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8)
}

impl Pal {
    fn surf() -> Self {
        Pal {
            glass: false,
            bg: Color32::from_rgb(250, 250, 250),
            bar: Color32::WHITE,
            bar_line: Color32::from_rgb(224, 224, 224),
            tab_active: Color32::from_rgb(240, 240, 240),
            tab_hover: Color32::from_rgb(250, 250, 250),
            text: Color32::from_rgb(12, 8, 26),
            muted: rgba(38, 35, 50, 0.635),
            card: Color32::from_rgb(240, 240, 240),
            card_line: Color32::from_rgb(224, 224, 224),
            card_full_border: false,
            link: Color32::from_rgb(0, 123, 255),
            field: Color32::from_rgb(250, 250, 250),
            field_line: Color32::from_rgb(224, 224, 224),
            surf_select: rgba(0, 0, 0, 0.07),
            radio_frame: rgba(255, 255, 255, 0.6),
            radio_hover: Color32::from_rgb(0xef, 0xf5, 0xff),
            radio_text: Color32::from_rgb(51, 51, 51),
            pill_btn: rgba(209, 213, 219, 0.75),
            ext_item: Color32::WHITE,
            ext_line: Color32::from_rgb(224, 224, 224),
            track: Color32::from_rgb(252, 252, 252),
            thumb: Color32::from_rgb(139, 139, 139),
            code_bg: rgba(0, 0, 0, 0.06),
            dark: false,
        }
    }

    /// `SETTINGS_GLASS_CSS` de `ui-preload.js`: `glass` (claro u oscuro según Windows) y `glass1`.
    fn glass(preset: Preset, system_dark: bool) -> Self {
        let mut p = Pal::surf();
        p.glass = true;
        p.card_full_border = true;
        let dark = preset == Preset::Glass1 || system_dark;
        let (bar, card, card2, line, text, muted) = match (preset, system_dark) {
            (Preset::Glass1, _) => (rgba(16, 16, 20, 0.48), rgba(20, 20, 26, 0.42), rgba(34, 34, 42, 0.55), rgba(255, 255, 255, 0.12), Color32::from_rgb(0xf4, 0xf4, 0xf6), Color32::from_rgb(0xc6, 0xc6, 0xcc)),
            (_, true) => (rgba(28, 28, 34, 0.42), rgba(36, 36, 44, 0.40), rgba(50, 50, 60, 0.50), rgba(255, 255, 255, 0.12), Color32::from_rgb(0xf4, 0xf4, 0xf7), Color32::from_rgb(0xc3, 0xc3, 0xcb)),
            _ => (rgba(255, 255, 255, 0.38), rgba(255, 255, 255, 0.34), rgba(255, 255, 255, 0.52), rgba(255, 255, 255, 0.45), Color32::from_rgb(0x14, 0x14, 0x1a), Color32::from_rgb(0x3c, 0x3c, 0x46)),
        };
        p.bg = glass_fallback(preset, system_dark);
        p.bar = bar;
        p.bar_line = line;
        p.tab_active = card2;
        p.tab_hover = card;
        p.text = text;
        p.muted = muted;
        p.card = card;
        p.card_line = line;
        p.field = card2;
        p.field_line = line;
        p.surf_select = card2;
        p.radio_frame = card2;
        p.radio_hover = card2;
        p.radio_text = text;
        p.ext_item = card;
        p.ext_line = line;
        p.track = rgba(255, 255, 255, if dark { 0.06 } else { 0.25 });
        p.thumb = if dark { rgba(255, 255, 255, 0.45) } else { rgba(0, 0, 0, 0.42) };
        if dark {
            p.link = Color32::from_rgb(0x9e, 0xc1, 0xff);
            p.pill_btn = rgba(255, 255, 255, 0.12);
            p.code_bg = rgba(255, 255, 255, 0.10);
        }
        p.dark = dark;
        p
    }
}

/// `--sg-fallback` (sin fondo de escritorio) y `--sg-tint` del cristal de Ajustes.
pub fn glass_fallback(preset: Preset, system_dark: bool) -> Color32 {
    match (preset, system_dark) {
        (Preset::Glass1, _) => Color32::from_rgb(0x16, 0x16, 0x1b),
        (_, true) => Color32::from_rgb(0x26, 0x26, 0x2c),
        _ => Color32::from_rgb(0x9a, 0x9a, 0xa2),
    }
}

pub fn glass_tint(preset: Preset, system_dark: bool) -> Color32 {
    match (preset, system_dark) {
        (Preset::Glass1, _) => rgba(8, 8, 12, 0.48),
        (_, true) => rgba(10, 10, 14, 0.38),
        _ => rgba(255, 255, 255, 0.22),
    }
}

fn ui_font(size: f32, weight: u16) -> FontId {
    theme::ui(size, weight)
}

fn named(size: f32, name: &str) -> FontId {
    FontId::new(size, FontFamily::Name(name.into()))
}

/// Trozo de un párrafo con formato.
#[derive(Clone, Copy)]
enum Span<'a> {
    T(&'a str),
    B(&'a str),
    #[allow(dead_code)]
    I(&'a str),
    L(&'a str, &'static str),
    C(&'a str),
}

/// Párrafo con `line-height` de CSS (egui centra el texto en la línea, como Chromium).
struct Para {
    galley: Arc<Galley>,
    links: Vec<(std::ops::Range<usize>, &'static str)>,
}

fn para(ctx: &egui::Context, spans: &[Span], font: FontId, lh: f32, color: Color32, link: Color32, code_bg: Color32, wrap: f32) -> Para {
    let mut job = LayoutJob::default();
    let mut links = Vec::new();
    let mut chars = 0usize;
    let base = TextFormat { font_id: font.clone(), color, line_height: Some(lh), ..Default::default() };
    for s in spans {
        let (text, fmt) = match *s {
            Span::T(x) => (x, base.clone()),
            Span::B(x) => (x, TextFormat { font_id: ui_font(font.size, 700), ..base.clone() }),
            Span::I(x) => (x, TextFormat { font_id: named(font.size, "ui-italic"), ..base.clone() }),
            Span::L(x, url) => {
                links.push((chars..chars + x.chars().count(), url));
                (x, TextFormat { color: link, ..base.clone() })
            }
            Span::C(x) => (x, TextFormat { font_id: named(12.0, "mono"), background: code_bg, ..base.clone() }),
        };
        chars += text.chars().count();
        job.append(text, 0.0, fmt);
    }
    job.wrap = TextWrapping { max_width: wrap, ..Default::default() };
    let galley = ctx.fonts_mut(|f| f.layout_job(job));
    Para { galley, links }
}

impl Para {
    fn h(&self) -> f32 {
        self.galley.size().y
    }
    fn w(&self) -> f32 {
        self.galley.size().x
    }
    /// Cajas de los enlaces una vez colocado en `at`.
    fn link_rects(&self, at: Pos2) -> Vec<(Rect, &'static str)> {
        let mut out: Vec<(Rect, &'static str)> = Vec::new();
        let mut c = 0usize;
        for row in &self.galley.rows {
            for g in &row.row.glyphs {
                if let Some((_, url)) = self.links.iter().find(|(r, _)| r.contains(&c)) {
                    let r = Rect::from_min_size(at + row.pos.to_vec2() + vec2(g.pos.x, 0.0), vec2(g.advance_width, row.row.size.y));
                    match out.last_mut() {
                        Some((last, u)) if *u == *url && (last.top() - r.top()).abs() < 0.5 && (last.right() - r.left()).abs() < 1.0 => *last = last.union(r),
                        _ => out.push((r, *url)),
                    }
                }
                c += 1;
            }
            if row.ends_with_newline {
                c += 1;
            }
        }
        out
    }
}

/// Lo que se necesita para pintar una página.
struct Cx<'a> {
    ctx: egui::Context,
    ui: &'a mut egui::Ui,
    p: Painter,
    pal: Pal,
    /// Zona visible del contenido (debajo de las pestañas).
    clip: Rect,
    /// Hay un diálogo encima: el contenido no reacciona.
    blocked: bool,
}

impl Cx<'_> {
    fn interact(&mut self, r: Rect, id: impl std::hash::Hash + std::fmt::Debug, sense: Sense) -> egui::Response {
        let vis = r.intersect(self.clip);
        let sense = if self.blocked || !vis.is_positive() { Sense::hover() } else { sense };
        let resp = self.ui.interact(if vis.is_positive() { vis } else { Rect::from_min_size(self.clip.min, vec2(0.0, 0.0)) }, self.ui.scope_id().with(egui::IdSalt::new(id)), sense);
        if resp.hovered() && sense.senses_click() {
            self.ctx.set_cursor_icon(egui::CursorIcon::Default);
        }
        resp
    }

    fn text(&self, pos: Pos2, align: Align2, s: &str, font: FontId, color: Color32) -> Rect {
        self.p.text(pos, align, s, font, color)
    }

    fn para(&self, spans: &[Span], font: FontId, lh: f32, color: Color32, wrap: f32) -> Para {
        para(&self.ctx, spans, font, lh, color, self.pal.link, self.pal.code_bg, wrap)
    }

    /// Pinta un párrafo y hace clicables sus enlaces. Devuelve la URL pulsada.
    fn paint_para(&mut self, pr: &Para, at: Pos2, key: &str) -> Option<&'static str> {
        self.p.galley(at, pr.galley.clone(), self.pal.text);
        let mut hit = None;
        for (i, (r, url)) in pr.link_rects(at).into_iter().enumerate() {
            if self.interact(r, (key, "link", i), Sense::click()).clicked() {
                hit = Some(url);
            }
        }
        hit
    }

    fn width(&self, s: &str, font: FontId) -> f32 {
        self.ctx.fonts_mut(|f| f.layout_no_wrap(s.to_owned(), font, Color32::WHITE)).size().x
    }

    /// Tarjeta de ajuste: fondo, radio y borde inferior de 1 px (o borde completo con cristal).
    fn card(&self, r: Rect, radius: f32) {
        if self.pal.card_full_border {
            rrect(&self.p, r, radius, self.pal.card, Some((1.0, self.pal.card_line)));
        } else {
            rrect(&self.p, r, radius, self.pal.card_line, None);
            rrect(&self.p, Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - 1.0)), radius, self.pal.card, None);
        }
    }

    /// Interruptor de Surf (48×25.6). Devuelve true si se ha pulsado.
    fn switch(&mut self, at: Pos2, on: bool, key: &str) -> bool {
        let r = Rect::from_min_size(at, vec2(48.0, 25.6));
        let resp = self.interact(r, (key, "switch"), Sense::click());
        let k = self.ctx.animate_bool_with_time(self.ui.scope_id().with(egui::IdSalt::new((key, "switch-anim"))), on, 0.3);
        let fill = lerp_color(Color32::from_rgb(204, 204, 204), ACCENT, k);
        self.p.rect_filled(r, CornerRadius::same(13), fill);
        let c = pos2(r.left() + 3.2 + 10.4 + 20.8 * k, r.top() + 2.08 + 10.4);
        self.p.circle_filled(c, 10.4, Color32::WHITE);
        resp.clicked()
    }

    fn icon(&mut self, icons: &mut crate::icons::Icons, name: &str, r: Rect, tint: Color32) {
        icons.paint(&self.p, name, r, tint);
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

fn load_image(ctx: &egui::Context, name: &'static str) -> Option<(TextureHandle, f32)> {
    let bytes: &[u8] = match name {
        "app-icon" => include_bytes!("../../assets/settings/app-icon.png"),
        "tabs-horizontal" => include_bytes!("../../assets/settings/tabs-horizontal.jpg"),
        "tabs-vertical" => include_bytes!("../../assets/settings/tabs-vertical.jpg"),
        "theme-light" => include_bytes!("../../assets/settings/theme-light.webp"),
        "theme-dark" => include_bytes!("../../assets/settings/theme-dark.webp"),
        _ => return None,
    };
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], img.as_raw());
    Some((ctx.load_texture(format!("settings-{name}"), ci, egui::TextureOptions::LINEAR), w as f32 / h as f32))
}

/// Pinta una textura recortada a una caja redondeada (`object-fit: cover|contain` según `cover`).
fn paint_image(p: &Painter, tex: &TextureHandle, aspect: f32, r: Rect, radius: f32, cover: bool) {
    let box_aspect = r.width() / r.height();
    let mut uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let mut dst = r;
    if cover {
        if aspect > box_aspect {
            let f = box_aspect / aspect;
            uv = Rect::from_min_max(pos2((1.0 - f) / 2.0, 0.0), pos2((1.0 + f) / 2.0, 1.0));
        } else {
            let f = aspect / box_aspect;
            uv = Rect::from_min_max(pos2(0.0, (1.0 - f) / 2.0), pos2(1.0, (1.0 + f) / 2.0));
        }
    } else if aspect > box_aspect {
        let h = r.width() / aspect;
        dst = Rect::from_center_size(r.center(), vec2(r.width(), h));
    } else {
        let w = r.height() * aspect;
        dst = Rect::from_center_size(r.center(), vec2(w, r.height()));
    }
    let mut shape = egui::epaint::RectShape::filled(dst, CornerRadius::same(radius.round() as u8), Color32::WHITE);
    shape.brush = Some(Arc::new(egui::epaint::Brush { fill_texture_id: tex.id(), uv }));
    p.add(shape);
}

impl WinState {
    pub(super) fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let full = ui.max_rect();
        let system_dark = ctx.input(|i| i.raw.system_theme) == Some(egui::Theme::Dark);
        let preset = self.s.theme_preset;
        let pal = if preset.is_glass() { Pal::glass(preset, system_dark) } else { Pal::surf() };
        let dark_ui = pal.dark;
        let p = ui.painter().clone();

        // Fondo.
        if pal.glass {
            if let Some(b) = &self.backdrop {
                let r = full.expand(60.0);
                p.rect_filled(full, 0.0, pal.bg);
                paint_image(&p, &b.texture, b.aspect, r, 0.0, true);
            } else {
                p.rect_filled(full, 0.0, pal.bg);
                p.rect_filled(full, 0.0, glass_tint(preset, system_dark));
            }
        } else {
            p.rect_filled(full, 0.0, pal.bg);
        }

        if self.ui.last_page != Some(self.page) {
            self.ui.last_page = Some(self.page);
            self.ui.scroll = 0.0;
            if self.page == Page::Extensions || self.exts.is_none() {
                self.exts = Some(ext::list(&self.profile));
            }
        }

        // Contenido con scroll.
        let scrollable = self.ui.content_h > full.height() - BAR_H + 0.5;
        let sb = if scrollable { SCROLLBAR_W } else { 0.0 };
        let view = Rect::from_min_max(pos2(full.left(), full.top() + BAR_H), pos2(full.right() - sb, full.bottom()));
        let max_scroll = (self.ui.content_h - view.height()).max(0.0);
        let modal = self.ui.confirm_uninstall.is_some() || self.kit.modal_open();
        if !modal && ctx.input(|i| i.pointer.hover_pos()).is_some_and(|q| full.contains(q) && q.y > full.top() + BAR_H) {
            let dy = ctx.input(|i| i.smooth_scroll_delta.y);
            if dy != 0.0 {
                self.ui.scroll -= dy;
                // El desplazamiento suave de egui se reparte en varios fotogramas.
                ctx.request_repaint();
            }
        }
        self.ui.scroll = self.ui.scroll.clamp(0.0, max_scroll);
        let aw = ARTICLE_W.min(view.width() - 2.0 * PAD).max(200.0);
        let ax = view.left() + ((view.width() - aw) / 2.0).max(PAD).round_to_half();
        let ay = view.top() + PAD - self.ui.scroll;
        let mut cx = Cx { ctx: ctx.clone(), ui, p: p.with_clip_rect(view), pal, clip: view, blocked: modal };
        let bottom = match self.page {
            Page::General => self.page_general(&mut cx, ax, ay, aw),
            Page::Ai => self.page_ai(&mut cx, ax, ay, aw),
            Page::Appearance => self.page_appearance(&mut cx, ax, ay, aw),
            Page::Advanced => self.page_advanced(&mut cx, ax, ay, aw),
            Page::Extensions => self.page_extensions(&mut cx, ax, ay, aw),
        };
        let content_h = bottom + PAD - (view.top() - self.ui.scroll);
        if (content_h - self.ui.content_h).abs() > 0.5 {
            self.ui.content_h = content_h;
            ctx.request_repaint();
        }

        // Pestañas (encima del contenido).
        cx.p = p.clone();
        cx.clip = full;
        self.tabs_bar(&mut cx, full);
        if scrollable {
            self.scrollbar(&mut cx, Rect::from_min_max(pos2(full.right() - SCROLLBAR_W, full.top() + BAR_H), full.right_bottom()), view.height(), max_scroll);
        }
        if self.ui.confirm_uninstall.is_some() {
            self.uninstall_dialog(&mut cx, full);
        }
        drop(cx);

        // Flotantes del kit (desplegables y avisos).
        let fg = if dark_ui { Color32::from_rgb(229, 231, 235) } else { Color32::from_rgb(31, 41, 55) };
        if let Some((id, arg, target)) = self.kit.show_plain(&ctx, full, &mut self.icons, dark_ui, fg) {
            self.pick(id, arg, target);
        }
        if let Some((_, at)) = self.ui.css_status {
            if at.elapsed() > Duration::from_millis(2500) {
                self.ui.css_status = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
    }

    fn changed(&mut self) {
        self.s.sanitize();
        self.dirty = true;
    }

    fn open_url(&mut self, url: &str) {
        self.requests.push(Request::OpenUrl(url.to_owned()));
    }

    // ───────────────────────────── pestañas y scroll ─────────────────────────────

    fn tabs_bar(&mut self, cx: &mut Cx, full: Rect) {
        let bar = Rect::from_min_size(full.min, vec2(full.width(), BAR_H));
        cx.p.rect_filled(bar, 0.0, cx.pal.bar);
        cx.p.rect_filled(Rect::from_min_max(pos2(bar.left(), bar.bottom() - 1.0), bar.right_bottom()), 0.0, cx.pal.bar_line);
        let font = ui_font(16.8, 400);
        let widths: Vec<f32> = Page::ALL.iter().map(|pg| 14.0 + 24.0 + 7.0 + cx.width(pg.label(), font.clone()) + 14.0).collect();
        let total: f32 = widths.iter().sum::<f32>() + 7.0 * (widths.len() as f32 - 1.0);
        let mut x = (bar.center().x - total / 2.0).round_to_half();
        for (pg, w) in Page::ALL.iter().zip(widths) {
            let r = Rect::from_min_size(pos2(x, bar.top() + 14.0), vec2(w, 39.2));
            let resp = cx.interact(r, ("tab", *pg as u8), Sense::click());
            let active = *pg == self.page;
            let bg = if resp.hovered() { Some(cx.pal.tab_hover) } else if active { Some(cx.pal.tab_active) } else { None };
            if let Some(bg) = bg {
                cx.p.rect_filled(r, CornerRadius::same(7), bg);
            }
            let col = if active || resp.hovered() { cx.pal.text } else { cx.pal.muted };
            cx.icon(&mut self.icons, pg.icon(), Rect::from_min_size(pos2(r.left() + 14.0, r.top() + 7.6), vec2(24.0, 24.0)), col);
            cx.text(pos2(r.left() + 45.0, r.center().y), Align2::LEFT_CENTER, pg.label(), font.clone(), col);
            if resp.clicked() && !active {
                self.page = *pg;
            }
            x += w + 7.0;
        }
    }

    fn scrollbar(&mut self, cx: &mut Cx, track: Rect, view_h: f32, max_scroll: f32) {
        cx.p.rect_filled(track, 0.0, cx.pal.track);
        let arrow = 17.0;
        let inner = Rect::from_min_max(pos2(track.left(), track.top() + arrow), pos2(track.right(), track.bottom() - arrow));
        let total = view_h + max_scroll;
        let th = (inner.height() * view_h / total).max(20.0);
        let ty = inner.top() + (inner.height() - th) * if max_scroll > 0.0 { self.ui.scroll / max_scroll } else { 0.0 };
        let thumb = Rect::from_min_size(pos2(track.left() + 3.0, ty), vec2(9.0, th));
        let resp = cx.interact(Rect::from_min_size(pos2(track.left(), ty), vec2(track.width(), th)), "thumb", Sense::drag());
        if resp.drag_started() {
            self.ui.thumb_drag = resp.interact_pointer_pos().map(|q| (q.y, self.ui.scroll));
        }
        if resp.dragged() {
            if let (Some((y0, s0)), Some(q)) = (self.ui.thumb_drag, resp.interact_pointer_pos()) {
                let k = max_scroll / (inner.height() - th).max(1.0);
                self.ui.scroll = (s0 + (q.y - y0) * k).clamp(0.0, max_scroll);
            }
        } else {
            self.ui.thumb_drag = None;
        }
        cx.p.rect_filled(thumb, CornerRadius::same(4), cx.pal.thumb);
        // Flechas (triángulos de la barra clásica de Windows).
        for (up, cy) in [(true, track.top() + arrow / 2.0 + 1.0), (false, track.bottom() - arrow / 2.0 - 1.0)] {
            let c = pos2(track.center().x, cy);
            let pts = if up { vec![c + vec2(-4.0, 2.5), c + vec2(4.0, 2.5), c + vec2(0.0, -2.5)] } else { vec![c + vec2(-4.0, -2.5), c + vec2(4.0, -2.5), c + vec2(0.0, 2.5)] };
            cx.p.add(egui::Shape::convex_polygon(pts, cx.pal.thumb, Stroke::NONE));
            let r = Rect::from_center_size(c, vec2(track.width(), arrow));
            if cx.interact(r, ("arrow", up), Sense::click()).clicked() {
                self.ui.scroll = (self.ui.scroll + if up { -40.0 } else { 40.0 }).clamp(0.0, max_scroll);
            }
        }
    }

    // ───────────────────────────── controles compartidos ─────────────────────────────

    /// `<select>` nativo de la pestaña General (fondo claro, borde 1 px, radio 8). Devuelve si se ha pulsado.
    fn native_select(&mut self, cx: &mut Cx, right: f32, y: f32, label: &str, longest: f32, key: &str) -> Option<Rect> {
        let w = (longest + 14.0 + 2.0 + 26.0).max(166.0).round();
        let r = Rect::from_min_size(pos2(right - w, y), vec2(w, 39.0));
        let resp = cx.interact(r, (key, "select"), Sense::click());
        rrect(&cx.p, r, 8.0, cx.pal.field, Some((1.0, cx.pal.field_line)));
        cx.text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, label, ui_font(15.4, 400), cx.pal.text);
        self.icons.paint(&cx.p, "chevron-down", Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(14.0, 14.0)), cx.pal.text);
        resp.clicked().then_some(r)
    }

    /// `.surf-select` de nuestros parches (14 px, padding 6 30 6 12, radio 10).
    fn surf_select(&mut self, cx: &mut Cx, right: f32, y: f32, label: &str, longest: f32, key: &str) -> (Rect, bool) {
        let w = (longest + 42.0).round();
        let r = Rect::from_min_size(pos2(right - w, y), vec2(w, 33.0));
        let resp = cx.interact(r, (key, "surf-select"), Sense::click());
        rrect(&cx.p, r, 10.0, cx.pal.surf_select, if cx.pal.glass { Some((1.0, cx.pal.field_line)) } else { None });
        cx.text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, label, ui_font(14.0, 400), cx.pal.text);
        self.icons.paint(&cx.p, "chevron-down", Rect::from_center_size(pos2(r.right() - 15.0, r.center().y), vec2(13.0, 13.0)), cx.pal.text);
        (r, resp.clicked())
    }

    fn open_select(&mut self, anchor: Rect, which: Select, options: Vec<(String, &'static str)>, current: usize) {
        let rows = options
            .into_iter()
            .enumerate()
            .map(|(i, (label, icon))| Row::Entry(Entry::new("settings.select", if icon.is_empty() { Glyph::None } else { Glyph::Icon(icon) }, label).arg(i as u64).active(i == current)))
            .collect();
        self.kit.dropdown = Some(Dropdown::new(anchor, rows).target(which as u64));
    }

    fn pick(&mut self, id: &str, arg: u64, target: u64) {
        if id != "settings.select" {
            return;
        }
        let i = arg as usize;
        match Select::from_u64(target) {
            Some(Select::Language) => {
                self.s.language = if i == 1 { Lang::En } else { Lang::Es };
                i18n::set_lang(self.s.language);
                self.exts = None;
                self.changed();
            }
            Some(Select::Search) => {
                if let Some(k) = model::SEARCH_ENGINES_MENU.get(i) {
                    self.s.settings.search_engine = (*k).into();
                    self.changed();
                }
            }
            Some(Select::Model) => {
                if let Some(m) = ai::all_models(&self.models, &self.s).get(i) {
                    self.s.settings.selected_model = m.id.clone();
                    self.changed();
                }
            }
            Some(Select::Provider) => {
                let mut keys: Vec<String> = ai::PROVIDERS.iter().map(|p| p.0.to_owned()).collect();
                keys.extend(self.s.settings.model_settings.iter().filter(|m| m.provider == "custom").map(|m| m.id.clone()));
                if let Some(k) = keys.get(i) {
                    self.ui.provider = k.clone();
                    self.ui.key_draft.clear();
                    self.ui.provider_open = true;
                }
            }
            Some(Select::Theme) => {
                if let Some(pr) = Preset::ALL.get(i) {
                    self.s.theme_preset = *pr;
                    self.changed();
                }
            }
            Some(Select::Saver) => {
                if let Some(m) = model::TAB_SAVER_CHOICES.get(i) {
                    self.s.tab_saver_minutes = *m;
                    self.changed();
                }
            }
            None => {}
        }
    }

    /// Tarjeta `.setting` con una fila: icono + título + descripción a la izquierda y el control a la derecha.
    /// `ctrl_w` = ancho del control. Devuelve (caja de la tarjeta, posición del control).
    fn setting_card(&mut self, cx: &mut Cx, x: f32, y: f32, w: f32, icon: &str, icon_sz: f32, title: &str, desc: &str, ctrl_w: f32) -> (Rect, Pos2) {
        let info_w = w - 42.0 - ctrl_w - 7.0;
        let d = cx.para(&[Span::T(desc)], ui_font(15.4, 400), 23.1, cx.pal.muted, info_w);
        let h = 21.0 + (25.2 + 7.0 + d.h()).max(25.6) + 21.0 + 1.0;
        let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
        if r.intersects(cx.clip) {
            cx.card(r, 12.0);
            self.title_row(cx, pos2(x + 21.0, y + 21.0), icon, icon_sz, title, 16.8, 25.2);
            cx.p.galley(pos2(x + 21.0, y + 21.0 + 32.2), d.galley.clone(), cx.pal.muted);
        }
        (r, pos2(x + w - 21.0 - ctrl_w, y + 21.0))
    }

    /// Icono + título (h2/h3, peso 500).
    fn title_row(&mut self, cx: &mut Cx, at: Pos2, icon: &str, icon_sz: f32, title: &str, size: f32, lh: f32) {
        let ir = Rect::from_min_size(pos2(at.x, at.y + (lh - icon_sz) / 2.0), vec2(icon_sz, icon_sz));
        self.icons.paint(&cx.p, icon, ir, cx.pal.text);
        cx.text(pos2(at.x + icon_sz + 7.0, at.y + lh / 2.0), Align2::LEFT_CENTER, title, ui_font(size, 600), cx.pal.text);
    }

    // ───────────────────────────── General ─────────────────────────────

    fn page_general(&mut self, cx: &mut Cx, ax: f32, ay: f32, aw: f32) -> f32 {
        let cxm = ax + aw / 2.0;
        if !self.ui.images.contains_key("app-icon") {
            if let Some(t) = load_image(&cx.ctx, "app-icon") {
                self.ui.images.insert("app-icon", t);
            }
        }
        if let Some((tex, a)) = self.ui.images.get("app-icon") {
            paint_image(&cx.p, tex, *a, Rect::from_min_size(pos2(cxm - 50.0, ay), vec2(100.0, 100.0)), 0.0, false);
        }
        // «Surf» + versión.
        let name_f = ui_font(28.0, 700);
        let name_w = cx.width("Surf Rust", name_f.clone());
        let ver = env!("CARGO_PKG_VERSION");
        let ver_w = cx.width(ver, ui_font(14.0, 400)) + 14.0;
        let total = name_w + 7.0 + ver_w;
        let x0 = cxm - total / 2.0;
        cx.text(pos2(x0, ay + 107.0 + 21.0), Align2::LEFT_CENTER, "Surf Rust", name_f, cx.pal.text);
        let pill = Rect::from_min_size(pos2(x0 + name_w + 7.0, ay + 115.0), vec2(ver_w, 25.9));
        cx.p.rect_filled(pill, CornerRadius::same(7), Color32::from_rgb(0xd7, 0xe1, 0xfd));
        cx.text(pill.center(), Align2::CENTER_CENTER, ver, ui_font(14.0, 400), Color32::from_rgb(0x67, 0x8f, 0xff));

        // Enlaces: Buscar actualizaciones - Novedades - Atajos de teclado.
        let lf = ui_font(15.4, 400);
        let labels = [t("general.check_updates"), t("general.changelog"), t("general.shortcuts")];
        let dash = cx.width(" - ", lf.clone());
        let ws: Vec<f32> = labels.iter().map(|l| cx.width(l, lf.clone()) + 28.0).collect();
        let total = ws.iter().sum::<f32>() + dash * 2.0;
        let mut x = cxm - total / 2.0;
        let ly = ay + 156.0;
        for (i, (l, w)) in labels.iter().zip(&ws).enumerate() {
            let r = Rect::from_min_size(pos2(x, ly), vec2(*w, 44.1));
            let resp = cx.interact(r, ("general-link", i), Sense::click());
            cx.text(r.center(), Align2::CENTER_CENTER, l, lf.clone(), cx.pal.link);
            if resp.clicked() {
                match i {
                    0 => {
                        self.kit.toasts.info(t("general.up_to_date"));
                    }
                    _ => {
                        self.kit.toasts.info(t("general.not_available"));
                    }
                }
            }
            x += w;
            if i < 2 {
                cx.text(pos2(x + dash / 2.0, r.center().y), Align2::CENTER_CENTER, "-", lf.clone(), cx.pal.text);
                x += dash;
            }
        }

        // Idioma / Language.
        let mut y = ay + 256.1;
        let r = Rect::from_min_size(pos2(ax, y), vec2(aw, 68.0));
        cx.card(r, 14.0);
        cx.text(pos2(ax + 14.0, y + 34.0), Align2::LEFT_CENTER, t("general.language"), ui_font(16.8, 600), cx.pal.text);
        let langs = ["Español", "English"];
        let cur = if self.s.language == Lang::En { 1 } else { 0 };
        let longest = langs.iter().map(|l| cx.width(l, ui_font(15.4, 400))).fold(0.0, f32::max);
        if let Some(a) = self.native_select(cx, ax + aw - 14.0, y + 14.0, langs[cur], longest, "lang") {
            self.open_select(a, Select::Language, langs.iter().map(|l| (l.to_string(), "")).collect(), cur);
        }

        // Buscador predeterminado.
        y += 68.0 + 35.0;
        let r = Rect::from_min_size(pos2(ax, y), vec2(aw, 68.0));
        cx.card(r, 14.0);
        cx.text(pos2(ax + 14.0, y + 34.0), Align2::LEFT_CENTER, t("general.search_engine"), ui_font(16.8, 600), cx.pal.text);
        let names: Vec<&str> = model::SEARCH_ENGINES_MENU.iter().map(|k| model::search_engine_label(k)).collect();
        let cur = model::SEARCH_ENGINES_MENU.iter().position(|k| *k == self.s.settings.search_engine).unwrap_or(0);
        let longest = names.iter().map(|l| cx.width(l, ui_font(15.4, 400))).fold(0.0, f32::max);
        let shown = model::search_engine_label(&self.s.settings.search_engine);
        if let Some(a) = self.native_select(cx, ax + aw - 14.0, y + 14.0, shown, longest, "search") {
            self.open_select(a, Select::Search, names.iter().map(|l| (l.to_string(), "")).collect(), cur);
        }

        // Invitar a amigos.
        y += 68.0 + 35.0;
        let r = Rect::from_min_size(pos2(ax, y), vec2(aw, 73.1));
        cx.card(r, 14.0);
        cx.text(pos2(ax + 14.0, y + 36.0), Align2::LEFT_CENTER, t("general.invite"), ui_font(14.0, 400), cx.pal.text);
        let bl = t("general.invite_link");
        let bw = cx.width(bl, lf.clone()) + 28.0;
        let br = Rect::from_min_size(pos2(ax + aw - 14.0 - bw, y + 14.0), vec2(bw, 44.1));
        if cx.interact(br, "invite", Sense::click()).clicked() {
            self.kit.toasts.info(t("general.not_available"));
        }
        cx.text(br.center(), Align2::CENTER_CENTER, bl, lf.clone(), cx.pal.link);

        // Importar de Surf (no está en Surf: la app trae el perfil de Surf; ver `glue`).
        y += 73.1 + 35.0;
        let r = Rect::from_min_size(pos2(ax, y), vec2(aw, 73.1));
        cx.card(r, 14.0);
        cx.text(pos2(ax + 14.0, y + 36.0), Align2::LEFT_CENTER, crate::i18n::tr("Traer de nuevo tu perfil de Surf"), ui_font(14.0, 400), cx.pal.text);
        let bl = crate::i18n::tr("Importar de Surf…");
        let bw = cx.width(bl, lf.clone()) + 28.0;
        let br = Rect::from_min_size(pos2(ax + aw - 14.0 - bw, y + 14.0), vec2(bw, 44.1));
        if cx.interact(br, "import-surf", Sense::click()).clicked() {
            self.requests.push(Request::ImportSurf);
        }
        cx.text(br.center(), Align2::CENTER_CENTER, bl, lf.clone(), cx.pal.link);

        // Licencias de código abierto / Varios.
        y += 73.1 + 14.0 + 7.0;
        for (i, key) in ["general.licenses", "general.misc"].into_iter().enumerate() {
            let label = t(key);
            let f = ui_font(14.0, 400);
            let tw = 18.0 + 7.0 + cx.width(label, f.clone());
            let tr = Rect::from_min_size(pos2(cxm - tw / 2.0, y), vec2(tw, 21.0));
            let resp = cx.interact(tr, ("license", i), Sense::click());
            let col = if resp.hovered() { cx.pal.link } else { cx.pal.text };
            let open = self.ui.licenses[i];
            let rot = cx.ctx.animate_bool_with_time(cx.ui.scope_id().with(egui::IdSalt::new(("lic-rot", i))), open, 0.2);
            let ir = Rect::from_min_size(pos2(tr.left(), y + 1.5), vec2(18.0, 18.0));
            // `.license-icon.open` gira 180°: a mitad de la animación se cambia al chevron hacia arriba.
            self.icons.paint(&cx.p, if rot > 0.5 { "chevron-up" } else { "chevron-down" }, ir, col);
            cx.text(pos2(tr.left() + 25.0, y + 10.5), Align2::LEFT_CENTER, label, f, col);
            if resp.clicked() {
                self.ui.licenses[i] = !open;
            }
            y += 21.0;
            if open {
                y += 14.0;
                let body = if i == 0 { t("general.licenses.text") } else { t("general.misc.text") };
                let box_r = Rect::from_min_size(pos2(ax, y), vec2(aw, 300.0));
                rrect(&cx.p, box_r, 8.0, if cx.pal.glass { cx.pal.card } else { Color32::WHITE }, Some((1.0, cx.pal.card_line)));
                let pr = cx.para(&[Span::T(body)], ui_font(14.0, 400), 21.0, cx.pal.text, aw - 30.0);
                let pc = cx.p.with_clip_rect(box_r.shrink(1.0).intersect(cx.clip));
                pc.galley(pos2(ax + 15.0, y + 15.0), pr.galley, cx.pal.text);
                y += 300.0;
            }
            y += 7.0;
        }
        y - 7.0
    }

    // ───────────────────────────── IA ─────────────────────────────

    fn page_ai(&mut self, cx: &mut Cx, ax: f32, ay: f32, aw: f32) -> f32 {
        let inner = aw - 35.0;
        let tx = ax + 17.5;
        let body_f = ui_font(14.0, 400);
        // Tarjeta 1: modelo seleccionado.
        let mut y = ay + 14.0;
        let p1 = cx.para(&[Span::T(t("ai.p1"))], body_f.clone(), 21.0, cx.pal.text, inner);
        let p2 = cx.para(&[Span::T(t("ai.p2"))], body_f.clone(), 21.0, cx.pal.text, inner);
        let p3 = cx.para(&[Span::B(t("ai.tip")), Span::T(t("ai.p3"))], body_f.clone(), 21.0, cx.pal.text, inner);
        let h1 = 17.5 + 35.0 + 10.5 + p1.h() + 10.5 + p2.h() + 10.5 + p3.h() + 17.5 + 1.0;
        let card1 = Rect::from_min_size(pos2(ax, y), vec2(aw, h1));
        cx.card(card1, 14.0);
        cx.text(pos2(tx, y + 17.5 + 17.5), Align2::LEFT_CENTER, t("ai.selected_model"), ui_font(17.5, 600), cx.pal.text);
        let models = ai::all_models(&self.models, &self.s);
        let cur = models.iter().position(|m| m.id == self.s.settings.selected_model);
        let (label, prov) = cur.map(|i| (models[i].label.clone(), models[i].provider.clone())).unwrap_or_else(|| (self.s.settings.selected_model.clone(), "custom".into()));
        if let Some(a) = self.pill_button(cx, ax + aw - 17.5, y + 17.5, ai::provider_icon(&prov), &label, "model") {
            self.open_select(a, Select::Model, models.iter().map(|m| (m.label.clone(), ai::provider_icon(&m.provider))).collect(), cur.unwrap_or(usize::MAX));
        }
        let mut py = y + 17.5 + 35.0 + 10.5;
        for pr in [&p1, &p2, &p3] {
            cx.p.galley(pos2(tx, py), pr.galley.clone(), cx.pal.text);
            py += pr.h() + 10.5;
        }
        y = card1.bottom() + 35.0;

        // Tarjeta 2: configurar modelos.
        let p4 = cx.para(&[Span::T(t("ai.configure.p_a")), Span::L(t("ai.manual"), URL_AI_MANUAL), Span::T(t("ai.configure.p_b"))], body_f.clone(), 21.0, cx.pal.text, inner);
        let card_top = y;
        let head_y = y + 17.5 + 24.5 + 10.5 + p4.h() + 21.0;
        // Primero se calcula el alto del bloque desplegado para pintar la tarjeta debajo.
        let expanded_h = if self.ui.provider_open { self.provider_block_h(cx, inner) } else { 0.0 };
        let h2 = head_y - y + 35.0 + expanded_h + 17.5 + 1.0;
        let card2 = Rect::from_min_size(pos2(ax, card_top), vec2(aw, h2));
        cx.card(card2, 14.0);
        cx.text(pos2(tx, y + 17.5 + 12.25), Align2::LEFT_CENTER, t("ai.configure"), ui_font(17.5, 600), cx.pal.text);
        if let Some(url) = cx.paint_para(&p4, pos2(tx, y + 17.5 + 24.5 + 10.5), "p4") {
            self.open_url(url);
        }
        // Cabecera «Configurar proveedor integrado» / «Configurar modelo personalizado».
        if self.ui.provider.is_empty() {
            self.ui.provider = "open-ai".into();
        }
        let is_custom = !ai::PROVIDERS.iter().any(|p| p.0 == self.ui.provider);
        let title = if is_custom { t("ai.custom") } else { t("ai.builtin") };
        let tf = ui_font(15.4, 600);
        let tw = 22.0 + 7.0 + cx.width(title, tf.clone());
        let tr = Rect::from_min_size(pos2(tx, head_y + 5.9), vec2(tw, 23.1));
        let open = self.ui.provider_open;
        let rot = cx.ctx.animate_bool_with_time(cx.ui.scope_id().with(egui::IdSalt::new("prov-rot")), open, 0.15);
        let ic = Rect::from_min_size(pos2(tx, head_y + 6.5), vec2(22.0, 22.0));
        if rot > 0.5 {
            self.icons.paint(&cx.p, "chevron-down", ic.shrink(1.0), cx.pal.text);
        } else {
            self.icons.paint(&cx.p, "settings-provider", ic, cx.pal.text);
        }
        cx.text(pos2(tx + 29.0, head_y + 17.5), Align2::LEFT_CENTER, title, tf, cx.pal.text);
        if cx.interact(tr, "prov-title", Sense::click()).clicked() {
            self.ui.provider_open = !open;
        }
        // Proveedor elegido (desplegable) y «+».
        let plabel = if is_custom {
            ai::custom_model(&self.s, &self.ui.provider).map(|m| if m.label.is_empty() { t("ai.provider.custom").to_owned() } else { m.label.clone() }).unwrap_or_else(|| t("ai.provider.custom").to_owned())
        } else {
            ai::provider_label(&self.ui.provider).to_owned()
        };
        let picon = if is_custom { "settings-provider" } else { ai::provider_icon(&self.ui.provider) };
        let right = ax + aw - 17.5;
        let pb = self.pill_button(cx, right, head_y, picon, &plabel, "provider");
        let pw = self.pill_width(cx, &plabel);
        let plus = Rect::from_min_size(pos2(right - pw - 7.0 - 32.0, head_y + 1.5), vec2(32.0, 32.0));
        let presp = cx.interact(plus, "add-custom", Sense::click());
        cx.p.rect_filled(plus, CornerRadius::same(11), if presp.hovered() { cx.pal.pill_btn.gamma_multiply(1.15) } else { cx.pal.pill_btn });
        self.icons.paint(&cx.p, "plus", Rect::from_center_size(plus.center(), vec2(18.0, 18.0)), cx.pal.text);
        if presp.clicked() {
            self.add_custom_model();
        }
        if let Some(a) = pb {
            let mut opts: Vec<(String, &'static str)> = ai::PROVIDERS.iter().map(|p| (p.1.to_owned(), p.2)).collect();
            opts.extend(self.s.settings.model_settings.iter().filter(|m| m.provider == "custom").map(|m| (if m.label.is_empty() { m.id.clone() } else { m.label.clone() }, "settings-provider")));
            let mut keys: Vec<String> = ai::PROVIDERS.iter().map(|p| p.0.to_owned()).collect();
            keys.extend(self.s.settings.model_settings.iter().filter(|m| m.provider == "custom").map(|m| m.id.clone()));
            let cur = keys.iter().position(|k| *k == self.ui.provider).unwrap_or(0);
            self.open_select(a, Select::Provider, opts, cur);
        }
        if self.ui.provider_open {
            self.provider_block(cx, tx, head_y + 35.0, inner);
        }
        // margen inferior de la tarjeta (14) + hueco del `wrapper` (7) + `margin-top` del párrafo (14).
        y = card2.bottom() + 35.0;

        // Nota del parche 30.
        let hint = cx.para(
            &[
                Span::T(t("ai.hint.a")),
                Span::T("\n"),
                Span::T(t("ai.hint.b")),
                // Espacios duros a los lados (el `padding: 0 4px` del `code`): un salto de línea no deja una caja vacía.
                Span::C("\u{a0}http://127.0.0.1:47654/anthropic/v1/chat/completions\u{a0}"),
                Span::T(t("ai.hint.c")),
                Span::C("\u{a0}http://127.0.0.1:47654/openai/v1/chat/completions\u{a0}"),
                Span::T(t("ai.hint.d")),
            ],
            ui_font(13.0, 400),
            19.5,
            cx.pal.text.gamma_multiply(0.8),
            aw,
        );
        cx.p.galley(pos2(ax, y), hint.galley.clone(), cx.pal.text);
        y + hint.h()
    }

    fn pill_width(&self, cx: &Cx, label: &str) -> f32 {
        7.0 + 18.0 + 7.0 + cx.width(label, ui_font(14.0, 400)) + 7.0 + 18.0 + 7.0
    }

    /// Botón gris de Surf con icono, texto y flecha (35 px de alto, radio 10.5), alineado a la derecha en `right`.
    fn pill_button(&mut self, cx: &mut Cx, right: f32, y: f32, icon: &str, label: &str, key: &str) -> Option<Rect> {
        let w = self.pill_width(cx, label);
        let r = Rect::from_min_size(pos2(right - w, y), vec2(w, 35.0));
        let resp = cx.interact(r, (key, "pill"), Sense::click());
        cx.p.rect_filled(r, CornerRadius::same(11), if resp.hovered() { cx.pal.pill_btn.gamma_multiply(1.15) } else { cx.pal.pill_btn });
        self.icons.paint(&cx.p, icon, Rect::from_min_size(pos2(r.left() + 7.0, r.top() + 8.5), vec2(18.0, 18.0)), if icon.starts_with("provider-") { Color32::WHITE } else { cx.pal.text });
        cx.text(pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, label, ui_font(14.0, 400), cx.pal.text);
        self.icons.paint(&cx.p, "chevron-down", Rect::from_min_size(pos2(r.right() - 25.0, r.top() + 8.5), vec2(18.0, 18.0)), cx.pal.text.gamma_multiply(0.6));
        resp.clicked().then_some(r)
    }

    fn add_custom_model(&mut self) {
        let n = self.s.settings.model_settings.iter().filter(|m| m.provider == "custom").count() + 1;
        let id = format!("custom-{}-{n}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0));
        let label = if n == 1 { t("ai.custom.new").to_owned() } else { format!("{} {n}", t("ai.custom.new")) };
        self.s.settings.model_settings.push(model::ModelSetting { id: id.clone(), label, ..Default::default() });
        self.ui.provider = id;
        self.ui.provider_open = true;
        self.ui.key_draft.clear();
        self.changed();
    }

    /// Alto del bloque desplegado del proveedor (mismo cálculo que `provider_block`).
    fn provider_block_h(&self, cx: &Cx, inner: f32) -> f32 {
        let is_custom = !ai::PROVIDERS.iter().any(|p| p.0 == self.ui.provider);
        let intro = self.provider_intro(cx, inner, is_custom);
        let fields = if is_custom { 5.0 } else { 1.0 };
        let mut h = 14.0 + intro.h() + 14.0 + fields * (21.0 + 7.0 + 35.0 + 14.0);
        if is_custom {
            h += 2.0 * (25.6 + 14.0) + 35.0;
        }
        h
    }

    fn provider_intro(&self, cx: &Cx, inner: f32, is_custom: bool) -> Para {
        let f = ui_font(14.0, 400);
        if is_custom {
            cx.para(&[Span::T(t("ai.custom.p_a")), Span::L(t("ai.manual"), URL_AI_MANUAL), Span::T(t("ai.custom.p_b"))], f, 21.0, cx.pal.text, inner)
        } else {
            let name = ai::provider_label(&self.ui.provider);
            cx.para(&[Span::T(t("ai.own_key_a")), Span::B(name), Span::T(t("ai.own_key_b")), Span::T(name), Span::T(t("ai.own_key_c")), Span::L(t("ai.manual"), URL_AI_MANUAL), Span::T(".")], f, 21.0, cx.pal.text, inner)
        }
    }

    /// Campos del proveedor elegido: clave de API (integrados) o el modelo personalizado completo.
    fn provider_block(&mut self, cx: &mut Cx, x: f32, y0: f32, w: f32) {
        let is_custom = !ai::PROVIDERS.iter().any(|p| p.0 == self.ui.provider);
        let intro = self.provider_intro(cx, w, is_custom);
        let mut y = y0 + 14.0;
        if let Some(url) = cx.paint_para(&intro, pos2(x, y), "prov-intro") {
            self.open_url(url);
        }
        y += intro.h() + 14.0;
        if !is_custom {
            let prov = self.ui.provider.clone();
            let saved = self.s.provider_keys.get(&prov).cloned().unwrap_or_default();
            if let Some(v) = self.key_field(cx, x, y, w, t("ai.key"), t("ai.key.placeholder"), &saved, "builtin-key") {
                if v.is_empty() {
                    self.s.provider_keys.remove(&prov);
                } else {
                    self.s.provider_keys.insert(prov, crate::secret::Secret::new(v));
                }
                self.changed();
            }
            return;
        }
        let Some(idx) = self.s.settings.model_settings.iter().position(|m| m.id == self.ui.provider) else { return };
        let mut m = self.s.settings.model_settings[idx].clone();
        let before = m.clone();
        self.text_field(cx, x, y, w, t("ai.custom.name"), t("ai.custom.name.placeholder"), &mut m.label, "cm-name");
        y += 77.0;
        self.text_field(cx, x, y, w, t("ai.custom.endpoint"), "https://api.example.com/v1/chat/completions", &mut m.provider_url, "cm-url");
        y += 77.0;
        self.text_field(cx, x, y, w, t("ai.custom.model_id"), "gpt-4o", &mut m.custom_model_name, "cm-model");
        y += 77.0;
        if let Some(v) = self.key_field(cx, x, y, w, t("ai.key.optional"), t("ai.key.optional.placeholder"), &m.custom_key, "cm-key") {
            m.custom_key = crate::secret::Secret::new(v);
        }
        y += 77.0;
        let mut ctxs = m.max_tokens.to_string();
        self.text_field(cx, x, y, w, t("ai.custom.context"), "128000", &mut ctxs, "cm-ctx");
        if let Ok(v) = ctxs.trim().parse::<u32>() {
            m.max_tokens = v;
        } else if ctxs.trim().is_empty() {
            m.max_tokens = 0;
        }
        y += 77.0;
        for (label, val, key) in [(t("ai.custom.vision"), &mut m.vision, "cm-vision"), (t("ai.custom.json"), &mut m.supports_json_format, "cm-json")] {
            cx.text(pos2(x, y + 12.8), Align2::LEFT_CENTER, label, ui_font(14.0, 600), cx.pal.text);
            if cx.switch(pos2(x + w - 48.0, y), *val, key) {
                *val = !*val;
            }
            y += 25.6 + 14.0;
        }
        // Borrar.
        let dl = t("ai.custom.delete");
        let dw = cx.width(dl, ui_font(12.6, 600)) + 28.0 + 16.0 + 7.0;
        let dr = Rect::from_min_size(pos2(x + w - dw, y), vec2(dw, 34.9));
        let resp = cx.interact(dr, "cm-delete", Sense::click());
        danger_button(cx, &mut self.icons, dr, dl, resp.hovered());
        if resp.clicked() {
            self.s.settings.model_settings.remove(idx);
            if self.s.settings.selected_model == before.id {
                self.s.settings.selected_model = model::UserSettings::default().selected_model;
            }
            self.ui.provider = "open-ai".into();
            self.changed();
            return;
        }
        if m != before {
            self.s.settings.model_settings[idx] = m;
            self.changed();
        }
    }

    /// Etiqueta + campo de texto de una línea (35 px, radio 10.5).
    fn text_field(&mut self, cx: &mut Cx, x: f32, y: f32, w: f32, label: &str, hint: &str, value: &mut String, key: &str) {
        cx.text(pos2(x, y + 10.5), Align2::LEFT_CENTER, label, ui_font(14.0, 600), cx.pal.text);
        let r = Rect::from_min_size(pos2(x, y + 28.0), vec2(w, 35.0));
        if !r.intersects(cx.clip) {
            return;
        }
        rrect(&cx.p, r, 10.5, if cx.pal.glass { cx.pal.field } else { Color32::WHITE }, Some((1.0, cx.pal.field_line)));
        let edit = egui::TextEdit::singleline(value)
            .id(cx.ui.scope_id().with(egui::IdSalt::new((key, "edit"))))
            .frame(egui::Frame::NONE)
            .font(ui_font(14.0, 400))
            .text_color(cx.pal.text)
            .hint_text(egui::RichText::new(hint).font(ui_font(14.0, 400)).color(cx.pal.muted))
            .desired_width(w - 21.0)
            .interactive(!cx.blocked);
        let inner = Rect::from_min_size(pos2(r.left() + 10.5, r.top() + 7.0), vec2(w - 21.0, 21.0));
        let muted = cx.pal.muted;
        cx.ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(inner.expand(2.0).intersect(cx.clip));
            // egui pinta el marcador con `weak_text_color` e ignora el color del `RichText`.
            ui.style_mut().visuals.weak_text_color = Some(muted);
            ui.add(edit);
        });
    }

    /// Campo de clave de API: nunca enseña la clave guardada (solo «••••» + 4 últimos caracteres en el texto de
    /// ayuda). Lo escrito se guarda al pulsar Intro o al salir del campo; vacío + «Borrar» la quita.
    /// Devuelve el nuevo valor si hay que guardar.
    fn key_field(&mut self, cx: &mut Cx, x: f32, y: f32, w: f32, label: &str, hint: &str, saved: &crate::secret::Secret, key: &str) -> Option<String> {
        cx.text(pos2(x, y + 10.5), Align2::LEFT_CENTER, label, ui_font(14.0, 600), cx.pal.text);
        if !saved.is_empty() {
            let lw = cx.width(label, ui_font(14.0, 600));
            cx.text(pos2(x + lw + 10.0, y + 10.5), Align2::LEFT_CENTER, &format!("{}  {}", ai::masked(saved), t("ai.key.saved")), ui_font(12.6, 400), cx.pal.muted);
        }
        let r = Rect::from_min_size(pos2(x, y + 28.0), vec2(w, 35.0));
        if !r.intersects(cx.clip) {
            return None;
        }
        let clear_w = if saved.is_empty() { 0.0 } else { 70.0 };
        rrect(&cx.p, Rect::from_min_max(r.min, pos2(r.right() - clear_w, r.bottom())), 10.5, if cx.pal.glass { cx.pal.field } else { Color32::WHITE }, Some((1.0, cx.pal.field_line)));
        let id = cx.ui.scope_id().with(egui::IdSalt::new((key, "key-edit")));
        let edit = egui::TextEdit::singleline(&mut self.ui.key_draft)
            .id(id)
            .password(true)
            .frame(egui::Frame::NONE)
            .font(ui_font(14.0, 400))
            .text_color(cx.pal.text)
            .hint_text(egui::RichText::new(if saved.is_empty() { hint.to_owned() } else { ai::masked(saved) }).font(ui_font(14.0, 400)).color(cx.pal.muted))
            .desired_width(w - 21.0 - clear_w)
            .interactive(!cx.blocked);
        let inner = Rect::from_min_size(pos2(r.left() + 10.5, r.top() + 7.0), vec2(w - 21.0 - clear_w, 21.0));
        let muted = cx.pal.muted;
        let resp = cx.ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(inner.expand(2.0).intersect(cx.clip));
            ui.style_mut().visuals.weak_text_color = Some(muted);
            ui.add(edit)
        });
        let mut out = None;
        if resp.inner.lost_focus() && !self.ui.key_draft.trim().is_empty() {
            out = Some(std::mem::take(&mut self.ui.key_draft).trim().to_owned());
        }
        if !saved.is_empty() {
            let br = Rect::from_min_max(pos2(r.right() - clear_w + 7.0, r.top()), r.max);
            let b = cx.interact(br, (key, "clear"), Sense::click());
            rrect(&cx.p, br, 10.5, if b.hovered() { Color32::from_rgb(254, 226, 226) } else { Color32::from_rgb(254, 242, 242) }, Some((1.0, Color32::from_rgb(254, 202, 202))));
            cx.text(br.center(), Align2::CENTER_CENTER, t("ai.custom.delete"), ui_font(12.6, 600), Color32::from_rgb(220, 38, 38));
            if b.clicked() {
                self.ui.key_draft.clear();
                out = Some(String::new());
            }
        }
        out
    }

    // ───────────────────────────── Apariencia ─────────────────────────────

    fn page_appearance(&mut self, cx: &mut Cx, ax: f32, ay: f32, aw: f32) -> f32 {
        for n in ["tabs-horizontal", "tabs-vertical", "theme-light", "theme-dark"] {
            if !self.ui.images.contains_key(n) {
                if let Some(t) = load_image(&cx.ctx, n) {
                    self.ui.images.insert(n, t);
                }
            }
        }
        let cont_x = ax + (aw - 554.0) / 2.0;
        // Orientación de pestañas.
        let vertical = self.s.vertical_tabs();
        let items = [("tabs-horizontal", t("appearance.tabs.horizontal"), !vertical, 164.8, false), ("tabs-vertical", t("appearance.tabs.vertical"), vertical, 164.8, false)];
        for (i, (img, label, checked, fh, cover)) in items.into_iter().enumerate() {
            if self.radio_item(cx, pos2(cont_x + 7.0 + i as f32 * 298.0, ay + 14.0), img, label, checked, fh, cover, ("orient", i)) {
                self.s.settings.tabs_orientation = if i == 0 { "horizontal".into() } else { "vertical".into() };
                self.changed();
            }
        }
        // Claro / Oscuro.
        let y2 = ay + 238.3;
        let items = [("theme-light", t("appearance.light"), !self.s.dark, 183.9, true), ("theme-dark", t("appearance.dark"), self.s.dark, 184.6, false)];
        for (i, (img, label, checked, fh, cover)) in items.into_iter().enumerate() {
            if self.radio_item(cx, pos2(cont_x + 7.0 + i as f32 * 298.0, y2 + 14.0), img, label, checked, fh, cover, ("style", i)) {
                self.s.dark = i == 1;
                self.changed();
            }
        }
        // Tarjetas.
        let cw = 467.9f32.min(aw);
        let x = ax + (aw - cw) / 2.0;
        let mut y = ay + 496.4;
        let (r, at) = self.setting_card(cx, x, y, cw, "settings-volume", 20.0, t("appearance.turntable"), t("appearance.turntable.desc"), 48.0);
        if cx.switch(at, self.s.settings.turntable_favicons, "turntable") {
            self.s.settings.turntable_favicons = !self.s.settings.turntable_favicons;
            self.changed();
        }
        y = r.bottom() + 16.0;
        let (r, at) = self.setting_card(cx, x, y, cw, "settings-topbar-ours", 24.0, t("appearance.topbar"), t("appearance.topbar.desc"), 48.0);
        if cx.switch(at, self.s.collapsible_topbar, "topbar") {
            self.s.collapsible_topbar = !self.s.collapsible_topbar;
            self.changed();
        }
        y = r.bottom() + 16.0;
        let (r, at) = self.setting_card(cx, x, y, cw, "settings-topbar-ours", 24.0, t("appearance.yt_clean"), t("appearance.yt_clean.desc"), 48.0);
        if cx.switch(at, self.s.youtube_clean, "yt-clean") {
            self.s.youtube_clean = !self.s.youtube_clean;
            self.changed();
        }
        y = r.bottom() + 16.0;
        let (r, at) = self.setting_card(cx, x, y, cw, "settings-topbar-ours", 24.0, t("appearance.yt_norecs"), t("appearance.yt_norecs.desc"), 48.0);
        if cx.switch(at, self.s.youtube_norecs, "yt-norecs") {
            self.s.youtube_norecs = !self.s.youtube_norecs;
            self.changed();
        }
        y = r.bottom() + 16.0;
        let (r, at) = self.setting_card(cx, x, y, cw, "stuff-library", 20.0, t("appearance.stack_fade"), t("appearance.stack_fade.desc"), 48.0);
        if cx.switch(at, self.s.stack_fade, "stack-fade") {
            self.s.stack_fade = !self.s.stack_fade;
            self.changed();
        }
        y = r.bottom() + 16.0;
        let (r, at) = self.setting_card(cx, x, y, cw, "settings-vision", 20.0, t("appearance.vision_toolbox"), t("appearance.vision_toolbox.desc"), 48.0);
        if cx.switch(at, self.s.vision_toolbox, "vision-toolbox") {
            self.s.vision_toolbox = !self.s.vision_toolbox;
            self.changed();
        }
        y = r.bottom() + 16.0;
        let (r, at) = self.setting_card(cx, x, y, cw, "settings-vision", 20.0, t("appearance.vision_icon"), t("appearance.vision_icon.desc"), 48.0);
        if cx.switch(at, self.s.vision_icon_anim, "vision-icon") {
            self.s.vision_icon_anim = !self.s.vision_icon_anim;
            self.changed();
        }
        y = r.bottom() + 16.0;
        self.theme_card(cx, x, y, cw)
    }

    /// Selector visual (`.radio-item`): marco de 1 px con la imagen, anillo azul si está elegido y el nombre debajo.
    #[allow(clippy::too_many_arguments)]
    fn radio_item(&mut self, cx: &mut Cx, at: Pos2, img: &'static str, label: &str, checked: bool, frame_h: f32, cover: bool, key: (&str, usize)) -> bool {
        let frame = Rect::from_min_size(at, vec2(242.0, frame_h));
        let hit = Rect::from_min_size(at, vec2(242.0, frame_h + 10.5 + 28.0));
        let resp = cx.interact(hit, key, Sense::click());
        if checked {
            rrect(&cx.p, frame.expand(4.0), 16.0, rgba(59, 130, 246, 0.8), None);
        }
        rrect(&cx.p, frame, 12.0, if resp.hovered() { cx.pal.radio_hover } else { cx.pal.radio_frame }, None);
        if let Some((tex, a)) = self.ui.images.get(img) {
            let ir = frame.shrink(1.0);
            let ir = if cover { ir } else { Rect::from_min_size(ir.min, vec2(ir.width(), (ir.width() / a).min(ir.height()))) };
            paint_image(&cx.p, tex, *a, ir, 11.0, cover);
        }
        let f = named(17.5, "arial");
        let job = {
            let mut j = LayoutJob::default();
            j.append(label, 0.0, TextFormat { font_id: f, color: cx.pal.radio_text, extra_letter_spacing: 0.175, line_height: Some(28.0), ..Default::default() });
            j
        };
        let g = cx.ctx.fonts_mut(|fo| fo.layout_job(job));
        cx.p.galley(pos2(frame.center().x - g.size().x / 2.0, frame.bottom() + 10.5), g, cx.pal.radio_text);
        resp.clicked() && !checked
    }

    fn theme_card(&mut self, cx: &mut Cx, x: f32, y: f32, w: f32) -> f32 {
        let names: Vec<&'static str> = Preset::ALL.iter().map(|p| preset_label(*p)).collect();
        let longest = names.iter().map(|n| cx.width(n, ui_font(14.0, 400))).fold(0.0, f32::max);
        let sel_w = (longest + 42.0).round();
        let custom = self.s.theme_preset == Preset::Custom;
        // Alto de la fila (como `setting_card`) + editor de CSS si el tema es «Personalizado».
        let info_w = w - 42.0 - sel_w - 7.0;
        let d = cx.para(&[Span::T(t("appearance.theme.desc"))], ui_font(15.4, 400), 23.1, cx.pal.muted, info_w);
        let row_h = (25.2 + 7.0 + d.h()).max(33.0);
        let help = cx.para(
            &[
                Span::T(t("appearance.css.help")),
                Span::C(".editor { --background; --color-text; --color-text-muted; --color-link; --color-brand; --background-menu }"),
                Span::T(t("appearance.css.help_b")),
                Span::C("#app-contents"),
                Span::T(t("appearance.css.help_c")),
            ],
            ui_font(12.0, 400),
            18.0,
            cx.pal.text.gamma_multiply(0.75),
            w - 42.0,
        );
        let editor_h = if custom { 14.0 + 14.0 + 240.0 + 8.0 + 31.0 + 8.0 + help.h() } else { 0.0 };
        let h = 21.0 + row_h + editor_h + 21.0 + 1.0;
        let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
        cx.card(r, 12.0);
        self.title_row(cx, pos2(x + 21.0, y + 21.0), "settings-theme-ours", 24.0, t("appearance.theme"), 16.8, 25.2);
        cx.p.galley(pos2(x + 21.0, y + 21.0 + 32.2), d.galley.clone(), cx.pal.muted);
        let cur = Preset::ALL.iter().position(|p| *p == self.s.theme_preset).unwrap_or(0);
        let (a, clicked) = self.surf_select(cx, x + w - 21.0, y + 21.0, names[cur], longest, "theme");
        if clicked {
            self.open_select(a, Select::Theme, names.iter().map(|n| (n.to_string(), "")).collect(), cur);
        }
        if custom {
            let ex = x + 21.0;
            let ew = w - 42.0;
            let mut ey = y + 21.0 + row_h + 28.0;
            if self.ui.css_draft.is_none() {
                self.ui.css_draft = Some(self.s.custom_css.clone());
            }
            let ta = Rect::from_min_size(pos2(ex, ey), vec2(ew, 240.0));
            rrect(&cx.p, ta, 10.0, if cx.pal.dark { rgba(0, 0, 0, 0.35) } else { rgba(255, 255, 255, 0.75) }, Some((1.0, if cx.pal.dark { rgba(255, 255, 255, 0.15) } else { rgba(0, 0, 0, 0.12) })));
            let mut apply = false;
            if ta.intersects(cx.clip) {
                let inner = ta.shrink2(vec2(12.0, 10.0));
                let id = cx.ui.scope_id().with(egui::IdSalt::new("css-edit"));
                let draft = self.ui.css_draft.get_or_insert_with(String::new);
                let blocked = cx.blocked;
                let (text_col, muted) = (cx.pal.text, cx.pal.muted);
                let clip = cx.clip;
                cx.ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                    ui.set_clip_rect(inner.expand(2.0).intersect(clip));
                    ui.style_mut().visuals.weak_text_color = Some(muted);
                    egui::ScrollArea::vertical().id_salt("css-scroll").max_height(inner.height()).show(ui, |ui| {
                        let te = egui::TextEdit::multiline(draft)
                            .id(id)
                            .frame(egui::Frame::NONE)
                            .font(named(12.5, "mono"))
                            .text_color(text_col)
                            .hint_text(egui::RichText::new(t("appearance.css.placeholder")).color(muted).font(named(12.5, "mono")))
                            .desired_width(inner.width())
                            .desired_rows(13)
                            .lock_focus(true)
                            .interactive(!blocked);
                        let resp = ui.add(te);
                        if resp.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter)) {
                            apply = true;
                        }
                    });
                });
            }
            ey += 240.0 + 8.0;
            // Fila de botones: estado · Restablecer · Aplicar.
            let bf = ui_font(13.0, 400);
            let apply_l = t("appearance.css.apply");
            let reset_l = t("appearance.css.reset");
            let aw_ = cx.width(apply_l, bf.clone()) + 28.0;
            let rw = cx.width(reset_l, bf.clone()) + 28.0;
            let ar = Rect::from_min_size(pos2(ex + ew - aw_, ey), vec2(aw_, 31.0));
            let rr = Rect::from_min_size(pos2(ar.left() - 8.0 - rw, ey), vec2(rw, 31.0));
            let a_resp = cx.interact(ar, "css-apply", Sense::click());
            let r_resp = cx.interact(rr, "css-reset", Sense::click());
            cx.p.rect_filled(rr, CornerRadius::same(10), if cx.pal.dark { rgba(255, 255, 255, 0.1) } else { rgba(0, 0, 0, 0.08) });
            cx.text(rr.center(), Align2::CENTER_CENTER, reset_l, bf.clone(), cx.pal.text);
            cx.p.rect_filled(ar, CornerRadius::same(10), ACCENT);
            cx.text(ar.center(), Align2::CENTER_CENTER, apply_l, bf.clone(), Color32::WHITE);
            if let Some((msg, _)) = self.ui.css_status {
                let col = cx.pal.text.gamma_multiply(0.65);
                cx.text(pos2(ex, ar.center().y), Align2::LEFT_CENTER, msg, ui_font(12.0, 400), col);
            }
            if a_resp.clicked() || apply {
                self.s.custom_css = self.ui.css_draft.clone().unwrap_or_default();
                self.s.theme_preset = Preset::Custom;
                self.ui.css_status = Some((t("appearance.css.applied"), Instant::now()));
                self.changed();
            }
            if r_resp.clicked() {
                self.ui.css_draft = Some(String::new());
                self.s.custom_css.clear();
                self.ui.css_status = Some((t("appearance.css.was_reset"), Instant::now()));
                self.changed();
            }
            ey += 31.0 + 8.0;
            cx.p.galley(pos2(ex, ey), help.galley.clone(), cx.pal.text);
        } else {
            self.ui.css_draft = None;
        }
        r.bottom()
    }

    // ───────────────────────────── Avanzado ─────────────────────────────

    fn page_advanced(&mut self, cx: &mut Cx, ax: f32, ay: f32, aw: f32) -> f32 {
        // Aviso de funciones experimentales.
        let p = cx.para(&[Span::T(t("advanced.intro")), Span::L(t("advanced.intro.link"), URL_EXPERIMENTAL)], ui_font(15.4, 400), 23.1, cx.pal.muted, aw - 14.0 - 25.0 - 14.0);
        let bh = 7.0 + p.h() + 7.0;
        let total_w = 25.0 + 14.0 + p.w();
        let bx = ax + (aw - total_w) / 2.0;
        self.icons.paint(&cx.p, "settings-info", Rect::from_min_size(pos2(bx, ay + (bh - 25.0) / 2.0), vec2(25.0, 25.0)), cx.pal.text);
        if let Some(url) = cx.paint_para(&p, pos2(bx + 39.0, ay + 7.0), "adv-intro") {
            self.open_url(url);
        }
        let mut y = ay + bh + 28.0;

        // «Notas de Surf» con sus dos sub-ajustes.
        let inner = aw - 42.0;
        let np = cx.para(&[Span::T(t("advanced.notes.desc")), Span::L(t("advanced.more_info"), URL_SMART_NOTES)], ui_font(14.0, 400), 21.0, cx.pal.text, inner);
        let subs = [
            ("settings-notes-sidebar", t("advanced.notes_sidebar"), t("advanced.notes_sidebar.desc"), self.s.settings.experimental_notes_chat_sidebar),
            ("settings-chat-input", t("advanced.chat_input"), t("advanced.chat_input.desc"), self.s.settings.experimental_notes_chat_input),
        ];
        let sub_paras: Vec<Para> = subs.iter().map(|s| cx.para(&[Span::T(s.2)], ui_font(14.0, 400), 21.0, cx.pal.text, inner - 55.0)).collect();
        let mut h = 21.0 + 25.2 + 7.0 + np.h();
        for sp in &sub_paras {
            h += 14.0 + 3.5 + (23.1 + sp.h()).max(25.6) + 10.5;
        }
        h += 21.0 + 1.0;
        let card = Rect::from_min_size(pos2(ax, y), vec2(aw, h));
        cx.card(card, 12.0);
        self.title_row(cx, pos2(ax + 21.0, y + 21.0), "settings-notes", 20.0, t("advanced.notes"), 16.8, 25.2);
        if let Some(url) = cx.paint_para(&np, pos2(ax + 21.0, y + 21.0 + 32.2), "notes-desc") {
            self.open_url(url);
        }
        let mut sy = y + 21.0 + 32.2 + np.h();
        for (i, (s, sp)) in subs.iter().zip(&sub_paras).enumerate() {
            sy += 14.0 + 3.5;
            self.title_row(cx, pos2(ax + 21.0, sy), s.0, 20.0, s.1, 15.4, 23.1);
            cx.p.galley(pos2(ax + 21.0, sy + 23.1), sp.galley.clone(), cx.pal.text);
            if cx.switch(pos2(ax + aw - 21.0 - 48.0, sy), s.3, if i == 0 { "notes-sidebar" } else { "chat-input" }) {
                let v = if i == 0 { &mut self.s.settings.experimental_notes_chat_sidebar } else { &mut self.s.settings.experimental_notes_chat_input };
                *v = !*v;
                self.changed();
            }
            sy += (23.1 + sp.h()).max(25.6) + 10.5;
        }
        y = card.bottom() + 14.0;

        // Interruptores sencillos, en el orden de Surf; «Ahorro de memoria» tras «Preparar el contexto…».
        type Get = fn(&mut model::UserSettings) -> &mut bool;
        let rows: [(&str, &str, &str, Get); 6] = [
            ("settings-prompts", "advanced.prompts", "advanced.prompts.desc", |s| &mut s.enable_custom_prompts),
            ("settings-save-context", "advanced.save_context", "advanced.save_context.desc", |s| &mut s.save_to_active_context),
            ("settings-downloads", "advanced.downloads", "advanced.downloads.desc", |s| &mut s.save_to_user_downloads),
            ("settings-pip", "advanced.pip", "advanced.pip.desc", |s| &mut s.auto_toggle_pip),
            ("settings-cleanup", "advanced.cleanup", "advanced.cleanup.desc", |s| &mut s.cleanup_filenames),
            ("settings-message", "advanced.auto_prompts", "advanced.auto_prompts.desc", |s| &mut s.automatic_chat_prompt_generation),
        ];
        for (icon, title, desc, get) in rows {
            let (r, at) = self.setting_card(cx, ax, y, aw, icon, 20.0, t(title), t(desc), 48.0);
            let on = *get(&mut self.s.settings);
            if cx.switch(at, on, title) {
                *get(&mut self.s.settings) = !on;
                self.changed();
            }
            y = r.bottom() + 14.0;
        }
        let (r, at) = self.setting_card(cx, ax, y, aw, "settings-lazy-context", 20.0, t("advanced.lazy"), t("advanced.lazy.desc"), 48.0);
        if cx.switch(at, self.s.settings.lazy_tab_context, "lazy") {
            self.s.settings.lazy_tab_context = !self.s.settings.lazy_tab_context;
            self.changed();
        }
        y = r.bottom() + 14.0;
        // Ahorro de memoria.
        let labels: Vec<&'static str> = ["saver.never", "saver.1", "saver.5", "saver.15", "saver.30", "saver.60"].iter().map(|k| t(k)).collect();
        let longest = labels.iter().map(|n| cx.width(n, ui_font(14.0, 400))).fold(0.0, f32::max);
        let sel_w = (longest + 42.0).round();
        let (r, at) = self.setting_card(cx, ax, y, aw, "settings-topbar-ours", 24.0, t("advanced.saver"), t("advanced.saver.desc"), sel_w);
        let cur = model::TAB_SAVER_CHOICES.iter().position(|m| *m == self.s.tab_saver_minutes).unwrap_or(1);
        let (a, clicked) = self.surf_select(cx, at.x + sel_w, at.y, labels[cur], longest, "saver");
        if clicked {
            self.open_select(a, Select::Saver, labels.iter().map(|n| (n.to_string(), "")).collect(), cur);
        }
        y = r.bottom() + 14.0;
        let (r, at) = self.setting_card(cx, ax, y, aw, "settings-vision", 20.0, t("advanced.vision"), t("advanced.vision.desc"), 48.0);
        if cx.switch(at, self.s.settings.vision_image_tagging, "vision") {
            self.s.settings.vision_image_tagging = !self.s.settings.vision_image_tagging;
            self.changed();
        }
        r.bottom()
    }

    // ───────────────────────────── Extensiones ─────────────────────────────

    fn page_extensions(&mut self, cx: &mut Cx, ax: f32, ay: f32, aw: f32) -> f32 {
        let p = cx.para(&[Span::T(t("ext.intro"))], ui_font(15.4, 400), 23.1, cx.pal.muted, aw - 28.0 - 25.0 - 14.0);
        let bh = 14.0 + p.h() + 14.0;
        self.icons.paint(&cx.p, "settings-info", Rect::from_min_size(pos2(ax + 14.0, ay + 17.5), vec2(25.0, 25.0)), cx.pal.text);
        cx.p.galley(pos2(ax + 53.0, ay + 14.0), p.galley.clone(), cx.pal.muted);
        let mut y = ay + bh + 21.0;

        // «Abrir Chrome Web Store».
        let label = t("ext.store").to_uppercase();
        let f = ui_font(12.6, 600);
        let job = {
            let mut j = LayoutJob::default();
            j.append(&label, 0.0, TextFormat { font_id: f, color: Color32::WHITE, extra_letter_spacing: 1.0, ..Default::default() });
            j
        };
        let g = cx.ctx.fonts_mut(|fo| fo.layout_job(job));
        let bw = g.size().x + 32.0;
        let br = Rect::from_min_size(pos2(ax + aw / 2.0 - bw / 2.0, y + 14.0), vec2(bw, 34.9));
        let resp = cx.interact(br, "store", Sense::click());
        let lift = if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 };
        let br = br.translate(vec2(0.0, lift));
        let shadow = egui::epaint::RectShape::filled(br.translate(vec2(0.0, if resp.hovered() { 6.0 } else { 4.0 })), CornerRadius::same(11), rgba(0, 0, 0, if resp.hovered() { 0.15 } else { 0.10 })).with_blur_width(if resp.hovered() { 20.0 } else { 15.0 });
        cx.p.add(shadow);
        store_gradient(&cx.p, br);
        cx.p.galley(pos2(br.center().x - g.size().x / 2.0, br.center().y - g.size().y / 2.0), g, Color32::WHITE);
        if resp.clicked() {
            self.open_url(URL_WEB_STORE);
        }
        y += 62.9 + 21.0 + 7.0;

        // Extensiones instaladas.
        cx.text(pos2(ax + aw / 2.0, y + 15.75), Align2::CENTER_CENTER, t("ext.installed"), ui_font(21.0, 600), cx.pal.text);
        y += 31.5 + 14.0;
        let list = self.exts.clone().unwrap_or_default();
        if list.is_empty() {
            cx.text(pos2(ax + aw / 2.0, y + 20.0), Align2::CENTER_CENTER, t("ext.none"), ui_font(15.4, 600), cx.pal.text);
            cx.text(pos2(ax + aw / 2.0, y + 46.0), Align2::CENTER_CENTER, t("ext.none.desc"), ui_font(13.3, 400), cx.pal.muted);
            return y + 60.0;
        }
        for (i, e) in list.iter().enumerate() {
            let r = Rect::from_min_size(pos2(ax, y), vec2(aw, 76.5));
            let hov = cx.interact(r, ("ext-row", i), Sense::hover()).hovered();
            let (bg, line) = if hov && !cx.pal.glass { (cx.pal.bg, Color32::from_rgb(209, 209, 209)) } else { (cx.pal.ext_item, cx.pal.ext_line) };
            rrect(&cx.p, r, 14.0, bg, Some((1.0, line)));
            cx.text(pos2(r.left() + 18.5, r.top() + 15.0 + 11.55), Align2::LEFT_CENTER, &e.name, ui_font(15.4, 600), cx.pal.text);
            let vl = t("ext.version");
            let vf = ui_font(13.3, 400);
            let vw = cx.width(vl, vf.clone());
            let vy = r.top() + 41.6 + 10.0;
            cx.text(pos2(r.left() + 18.5, vy), Align2::LEFT_CENTER, vl, vf, cx.pal.muted);
            cx.text(pos2(r.left() + 18.5 + vw, vy), Align2::LEFT_CENTER, &e.version, named(13.3, "ui-italic"), cx.pal.muted);
            let ul = t("ext.uninstall");
            let uw = 15.0 + 16.0 + 7.0 + cx.width(ul, ui_font(12.6, 600)) + 15.0;
            let ur = Rect::from_min_size(pos2(r.right() - 18.5 - uw, r.top() + 20.8), vec2(uw, 34.9));
            let uresp = cx.interact(ur, ("ext-uninstall", i), Sense::click());
            danger_button(cx, &mut self.icons, ur.translate(vec2(0.0, if uresp.is_pointer_button_down_on() { 1.0 } else { 0.0 })), ul, uresp.hovered());
            if uresp.clicked() {
                self.ui.confirm_uninstall = Some(e.clone());
            }
            y += 76.5 + 10.5;
        }
        y - 10.5
    }

    /// Confirmación de «Desinstalar» (diálogo modal centrado).
    fn uninstall_dialog(&mut self, cx: &mut Cx, full: Rect) {
        let Some(e) = self.ui.confirm_uninstall.clone() else { return };
        cx.p.rect_filled(full, 0.0, rgba(0, 0, 0, 0.25));
        let q = format!("{}{}{}", t("ext.uninstall.q_a"), e.name, t("ext.uninstall.q_b"));
        let w = 420.0;
        let pq = cx.para(&[Span::T(&q)], ui_font(14.0, 400), 21.0, cx.pal.text, w - 42.0);
        let h = 21.0 + 28.0 + 10.0 + pq.h() + 21.0 + 34.9 + 21.0;
        let r = Rect::from_center_size(full.center(), vec2(w, h));
        let shadow = egui::epaint::RectShape::filled(r.translate(vec2(0.0, 8.0)), CornerRadius::same(14), rgba(0, 0, 0, 0.18)).with_blur_width(30.0);
        cx.p.add(shadow);
        rrect(&cx.p, r, 14.0, if cx.pal.dark { Color32::from_rgb(0x23, 0x23, 0x2a) } else { Color32::WHITE }, Some((1.0, cx.pal.card_line)));
        cx.text(pos2(r.left() + 21.0, r.top() + 21.0 + 14.0), Align2::LEFT_CENTER, t("ext.uninstall.title"), ui_font(18.0, 600), cx.pal.text);
        cx.p.galley(pos2(r.left() + 21.0, r.top() + 21.0 + 38.0), pq.galley.clone(), cx.pal.text);
        let by = r.bottom() - 21.0 - 34.9;
        let ul = t("ext.uninstall");
        let uw = 15.0 + 16.0 + 7.0 + cx.width(ul, ui_font(12.6, 600)) + 15.0;
        let ur = Rect::from_min_size(pos2(r.right() - 21.0 - uw, by), vec2(uw, 34.9));
        let cl = t("dialog.cancel");
        let cw = cx.width(cl, ui_font(12.6, 600)) + 30.0;
        let crr = Rect::from_min_size(pos2(ur.left() - 10.0 - cw, by), vec2(cw, 34.9));
        // El diálogo sí reacciona aunque el contenido esté bloqueado.
        let was = cx.blocked;
        cx.blocked = false;
        let u = cx.interact(ur, "dlg-uninstall", Sense::click());
        let c = cx.interact(crr, "dlg-cancel", Sense::click());
        cx.blocked = was;
        danger_button(cx, &mut self.icons, ur, ul, u.hovered());
        rrect(&cx.p, crr, 7.0, if c.hovered() { cx.pal.pill_btn } else { cx.pal.surf_select }, None);
        cx.text(crr.center(), Align2::CENTER_CENTER, cl, ui_font(12.6, 600), cx.pal.text);
        let esc = cx.ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if c.clicked() || esc {
            self.ui.confirm_uninstall = None;
        } else if u.clicked() {
            self.ui.confirm_uninstall = None;
            match ext::uninstall(&self.profile, &e.id) {
                Ok(_) => {
                    self.kit.toasts.success(t("ext.uninstalled"));
                }
                Err(_) => {
                    self.kit.toasts.error(t("ext.uninstall_failed"));
                }
            }
            self.exts = Some(ext::list(&self.profile));
        }
    }
}

/// Botón rojo de «Desinstalar» / «Borrar» (`.uninstall-btn`).
fn danger_button(cx: &Cx, icons: &mut crate::icons::Icons, r: Rect, label: &str, hovered: bool) {
    let (bg, line) = if hovered { (Color32::from_rgb(254, 226, 226), Color32::from_rgb(252, 165, 165)) } else { (Color32::from_rgb(254, 242, 242), Color32::from_rgb(254, 202, 202)) };
    rrect(&cx.p, r, 7.0, bg, Some((1.0, line)));
    let red = Color32::from_rgb(220, 38, 38);
    icons.paint(&cx.p, "settings-uninstall", Rect::from_min_size(pos2(r.left() + 15.0, r.center().y - 8.0), vec2(16.0, 16.0)), red);
    cx.text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, label, ui_font(12.6, 600), red);
}

/// `radial-gradient(circle at 50% -50%, rgb(215,143,215) 0%, rgb(45,150,205) 35%, rgb(74,144,226) 100%)`, radio 10.5.
fn store_gradient(p: &Painter, r: Rect) {
    let c = pos2(r.center().x, r.top() - r.height() * 0.5);
    // `circle` sin tamaño = farthest-corner.
    let far = [r.left_bottom(), r.right_bottom(), r.left_top(), r.right_top()].iter().map(|q| q.distance(c)).fold(0.0, f32::max);
    let stops = [(0.0, Color32::from_rgb(215, 143, 215)), (0.35, Color32::from_rgb(45, 150, 205)), (1.0, Color32::from_rgb(74, 144, 226))];
    let col = |d: f32| {
        let t = (d / far).clamp(0.0, 1.0);
        let k = stops.windows(2).find(|w| t <= w[1].0).unwrap_or(&stops[1..3]);
        let f = ((t - k[0].0) / (k[1].0 - k[0].0)).clamp(0.0, 1.0);
        lerp_color(k[0].1, k[1].1, f)
    };
    // Malla: columnas finas × filas, recortada a la caja redondeada con un polígono de puntos.
    let pts = crate::kit::rr_points(r, 10.5);
    let mut mesh = egui::Mesh::default();
    let center = r.center();
    mesh.colored_vertex(center, col(center.distance(c)));
    for q in &pts {
        mesh.colored_vertex(*q, col(q.distance(c)));
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    // Relleno interior más fino (el centro de un abanico no capta el 35 %): filas horizontales.
    let rows = 12;
    let inner = r.shrink2(vec2(10.5, 0.0));
    for k in 0..rows {
        let y0 = inner.top() + inner.height() * k as f32 / rows as f32;
        let y1 = inner.top() + inner.height() * (k + 1) as f32 / rows as f32;
        let cols = 24;
        for j in 0..cols {
            let x0 = inner.left() + inner.width() * j as f32 / cols as f32;
            let x1 = inner.left() + inner.width() * (j + 1) as f32 / cols as f32;
            let base = mesh.vertices.len() as u32;
            for q in [pos2(x0, y0), pos2(x1, y0), pos2(x1, y1), pos2(x0, y1)] {
                mesh.colored_vertex(q, col(q.distance(c)));
            }
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

fn preset_label(p: Preset) -> &'static str {
    t(match p {
        Preset::Default => "theme.default",
        Preset::Oled => "theme.oled",
        Preset::Nothing => "theme.nothing",
        Preset::Contrast => "theme.contrast",
        Preset::Glass1 => "theme.glass1",
        Preset::Glass => "theme.glass",
        Preset::Custom => "theme.custom",
    })
}

trait RoundHalf {
    fn round_to_half(self) -> f32;
}

impl RoundHalf for f32 {
    fn round_to_half(self) -> f32 {
        (self * 2.0).round() / 2.0
    }
}
