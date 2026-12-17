//! Barra de comandos («Teletype», Ctrl+T / Ctrl+L): caja de 600 px centrada abajo que crece hacia arriba. Ver spec/04.
use egui::{pos2, vec2, Align2, Color32, Key, Modifiers, Rect, Sense, Stroke};

use crate::icons::Icons;
use crate::state::Tab;
use crate::theme::inter;
use crate::web::TabId;

pub const WIDTH: f32 = 600.0;
pub const RADIUS: f32 = 18.0;
pub(crate) const TEXT: Color32 = Color32::from_rgb(0x58, 0x68, 0x84);
pub(crate) const LINE: Color32 = Color32::from_rgba_premultiplied(33, 39, 50, 96); // rgba(88,104,132,.376)
/// Fondo arriba y abajo (el degradado de `show`).
pub(crate) const BG_TOP: Color32 = Color32::from_rgb(0xed, 0xf4, 0xff);
pub(crate) const BG_BOTTOM: Color32 = Color32::from_rgb(0xd4, 0xe3, 0xff);

/// Contorno de la caja (borde compuesto sobre el degradado) para el anillo suavizado de sus esquinas encima de la
/// página (`render::shadow`): sin él, el hueco duro del webview las deja en escalera.
pub fn edge(bx: Rect) -> crate::render::shadow::Edge {
    crate::render::shadow::Edge { rect: bx, radius: RADIUS, color: BG_TOP.blend(LINE), bottom: Some(BG_BOTTOM.blend(LINE)) }
}

pub struct CmdBar {
    pub text: String,
    /// true = el resultado se abre en pestaña nueva (Ctrl+T); false = en la actual (Ctrl+L).
    pub new_tab: bool,
    focus: bool,
    active: usize,
    /// La selección la puso el usuario (flechas o ratón); si no, se elige la de Surf al cambiar las filas.
    picked: bool,
    /// Sugerencias del historial para el texto actual (las pone `App::life_feed_bar`).
    pub hist: Option<crate::life::history::Suggestions>,
    /// Filas del último fotograma (para el control de pruebas).
    last_rows: Vec<String>,
    /// Visión está a la vista con la barra (Ctrl+T, `chat/shot.rs`): un clic fuera de la caja no la cierra, lo decide
    /// esa herramienta (clic suelto = se cierran las dos; arrastrar = se elige un área y la barra se queda).
    pub vision: bool,
    /// Hay un desplegable, menú o diálogo encima: las flechas y Escape son suyos.
    pub modal: bool,
}

pub enum Outcome {
    None,
    Close,
    /// Texto para navegar o buscar.
    Go(String),
    Tab(TabId),
    /// Botón «Nota de Surf»: nota nueva abierta como pestaña.
    Note,
    /// «Preguntar» (Ctrl+Intro): la pregunta va al chat de la nota.
    Ask(String),
}

enum Item {
    /// «Navigate» (el texto parece una dirección) o «Search».
    Search(Section),
    Tab(usize),
    /// «Hostname»: dominio visitado que empieza por el texto.
    Host,
    /// «History»: la k-ésima sugerencia del historial.
    History(usize),
}

use crate::life::history::Section;

impl CmdBar {
    pub fn new(new_tab: bool, text: String) -> Self {
        Self { text, new_tab, focus: true, active: 0, picked: false, hist: None, last_rows: Vec::new(), vision: false, modal: false }
    }

    /// Pinta la barra y devuelve (caja ocupada, resultado).
    pub fn show(&mut self, ctx: &egui::Context, full: Rect, tabs: &[Tab], icons: &mut Icons) -> (Rect, Outcome) {
        let q = self.text.trim().to_lowercase();
        // Pestañas abiertas que contienen el texto (5 como mucho, como Surf).
        let open: Vec<usize> = if q.is_empty() { Vec::new() } else { tabs.iter().enumerate().filter(|(_, t)| t.title.to_lowercase().contains(&q) || t.url.to_lowercase().contains(&q)).map(|(i, _)| i).take(5).collect() };
        let typed = self.text.trim().to_owned();
        let hist_owned = self.hist.clone();
        let hist = hist_owned.as_ref();
        let host = hist.is_some_and(|h| h.host.is_some());
        let n_hist = hist.map_or(0, |h| h.history.len());
        // Orden y selección de Surf (ver `life::history::layout`).
        let (rows, default) = crate::life::history::layout(&self.text, host, open.len(), n_hist);
        let items: Vec<(Section, Item)> = rows
            .iter()
            .map(|(s, k)| {
                (
                    *s,
                    match s {
                        Section::Navigate | Section::Search => Item::Search(*s),
                        Section::Hostname => Item::Host,
                        Section::OpenTabs => Item::Tab(open[*k]),
                        Section::History => Item::History(*k),
                    },
                )
            })
            .collect();
        if !self.picked {
            self.active = default;
        }
        self.active = self.active.min(items.len().saturating_sub(1));
        let section_title = |s: Section| match s {
            Section::Navigate => crate::i18n::tr("Navegar"),
            Section::Search => crate::i18n::tr("Buscar"),
            Section::Hostname => crate::i18n::tr("Dominio"),
            Section::OpenTabs => crate::i18n::tr("Pestañas abiertas"),
            Section::History => crate::i18n::tr("Historial"),
        };
        let label_of = |it: &Item| -> String {
            match it {
                Item::Search(_) => typed.clone(),
                Item::Tab(i) => tabs[*i].label().to_owned(),
                Item::Host => hist.and_then(|h| h.host.as_ref()).map(|s| s.name.clone()).unwrap_or_default(),
                Item::History(k) => hist.and_then(|h| h.history.get(*k)).map(|s| s.name.clone()).unwrap_or_default(),
            }
        };
        let url_of = |it: &Item| -> Option<String> {
            match it {
                Item::Host => hist.and_then(|h| h.host.as_ref()).map(|s| s.url.clone()),
                Item::History(k) => hist.and_then(|h| h.history.get(*k)).map(|s| s.url.clone()),
                _ => None,
            }
        };
        self.last_rows = items.iter().enumerate().map(|(k, (s, it))| format!("{}{:?}: {}", if k == self.active { "> " } else { "" }, s, label_of(it))).collect();

        // Alto del menú: secciones (10,5 de margen + 32,2) y filas (44,6 con 3,5 de margen), más 9,2 al final.
        let mut menu_h = 0.0;
        let mut prev: Option<Section> = None;
        for (s, _) in &items {
            if prev != Some(*s) {
                menu_h += 10.5 + 32.2;
                prev = Some(*s);
            }
            menu_h += 3.5 + 44.6;
        }
        if !items.is_empty() {
            menu_h += 9.2;
        }
        let h = 1.0 + 45.5 + menu_h + 61.6 + 1.0;
        let w = WIDTH.min(full.width() - 24.0);
        let bx = Rect::from_min_size(pos2((full.center().x - w / 2.0).round(), full.bottom() - 28.0 - h), vec2(w, h));
        let mut out = Outcome::None;

        egui::Area::new(egui::Id::unique("surf-cmdbar")).order(egui::Order::Foreground).fixed_pos(bx.min).show(ctx, |ui| {
            ui.allocate_rect(bx, Sense::click());
            let p = ui.painter().clone();
            // Fondo: degradado radial de Surf (#eef4ff → #ecf3ff → #d2e2ff), aquí vertical.
            crate::shapes::vgradient_rounded(&p, bx, RADIUS, &[(0.0, BG_TOP), (0.28, Color32::from_rgb(0xec, 0xf3, 0xff)), (1.0, BG_BOTTOM)]);
            p.rect_stroke(bx, RADIUS, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
            p.rect_stroke(bx.shrink(1.0), RADIUS - 1.0, Stroke::new(1.0, Color32::from_white_alpha(150)), egui::StrokeKind::Inside);

            // Cabecera: «Nota de Surf».
            let head = Rect::from_min_size(pos2(bx.left() + 1.0, bx.top() + 1.0), vec2(w - 2.0, 45.5));
            p.line_segment([head.left_bottom(), head.right_bottom()], Stroke::new(1.0, LINE));
            let nb = Rect::from_min_size(pos2(head.left() + 7.0, head.top() + 7.0), vec2(129.0, 34.0));
            let nresp = ui.interact(nb, ui.scope_id().with("note"), Sense::click());
            if nresp.hovered() {
                p.rect_filled(nb, 11.0, Color32::from_white_alpha(140));
            }
            if nresp.clicked() {
                out = Outcome::Note;
            }
            icons.paint(&p, "commandbar-note-illustration", Rect::from_min_size(pos2(nb.left() + 7.0, nb.top() + 3.5), vec2(27.0, 27.0)), Color32::WHITE);
            p.text(pos2(nb.left() + 38.0, nb.center().y), Align2::LEFT_CENTER, crate::i18n::tr("Nota de Surf"), inter(14.0, 420), TEXT);

            // Teclas antes del campo de texto: flechas mueven la selección, Escape cierra.
            let (up, down, esc) = if self.modal { (false, false, false) } else { ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Escape))) };
            if !items.is_empty() {
                if down {
                    self.active = (self.active + 1) % items.len();
                    self.picked = true;
                }
                if up {
                    self.active = (self.active + items.len() - 1) % items.len();
                    self.picked = true;
                }
            }
            if esc {
                out = Outcome::Close;
            }

            // Menú de resultados.
            let mut y = head.bottom();
            let section = |p: &egui::Painter, y: &mut f32, title: &str| {
                *y += 10.5;
                p.text(pos2(bx.left() + 18.5, *y + 16.1), Align2::LEFT_CENTER, title, inter(14.0, 420), TEXT);
                *y += 32.2;
            };
            let mut prev: Option<Section> = None;
            for (k, (sec, it)) in items.iter().enumerate() {
                if prev != Some(*sec) {
                    section(&p, &mut y, section_title(*sec));
                    prev = Some(*sec);
                }
                y += 3.5;
                let row = Rect::from_min_size(pos2(bx.left() + 8.0, y), vec2(w - 16.0, 44.6));
                y += 44.6;
                let resp = ui.interact(row, ui.scope_id().with(("row", k)), Sense::click());
                if resp.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                    self.active = k;
                    self.picked = true;
                }
                if k == self.active {
                    p.rect_filled(row, 11.0, Color32::WHITE);
                }
                let icon = Rect::from_min_size(pos2(row.left() + 17.5, row.top() + 13.3), vec2(18.0, 18.0));
                let label = match it {
                    Item::Search(Section::Navigate) => {
                        icons.paint(&p, "favicon-globe", icon, TEXT);
                        label_of(it)
                    }
                    Item::Search(_) => {
                        icons.paint(&p, "commandbar-action-search", icon, TEXT);
                        label_of(it)
                    }
                    Item::Host | Item::History(_) => {
                        icons.paint(&p, "stuff-history", icon, TEXT);
                        label_of(it)
                    }
                    Item::Tab(i) => {
                        match &tabs[*i].favicon {
                            Some(tex) => {
                                p.image(tex.id(), icon, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                            }
                            None => icons.paint(&p, "favicon-globe", icon, TEXT),
                        }
                        tabs[*i].label().to_owned()
                    }
                };
                let pc = p.with_clip_rect(Rect::from_min_max(pos2(row.left() + 46.0, row.top()), pos2(row.right() - 14.0, row.bottom())));
                pc.text(pos2(row.left() + 46.0, row.center().y), Align2::LEFT_CENTER, label, inter(15.75, 420), TEXT);
                if resp.clicked() {
                    out = match it {
                        Item::Search(_) => Outcome::Go(self.text.clone()),
                        Item::Tab(i) => Outcome::Tab(tabs[*i].id),
                        Item::Host | Item::History(_) => Outcome::Go(url_of(it).unwrap_or_else(|| self.text.clone())),
                    };
                }
            }
            if !items.is_empty() {
                y += 3.5 + 4.7;
                p.line_segment([pos2(bx.left() + 1.0, y), pos2(bx.right() - 1.0, y)], Stroke::new(1.0, LINE));
            }

            // Pie: lupa + campo de texto + acciones.
            let foot = Rect::from_min_size(pos2(bx.left() + 8.7, bx.bottom() - 1.0 - 7.7 - 46.2), vec2(w - 17.4, 46.2));
            for (dy, a) in [(1.0, 15u8), (2.0, 10), (4.0, 5)] {
                p.rect_filled(foot.translate(vec2(0.0, dy)), 11.0, Color32::from_rgba_unmultiplied(2, 54, 97, a));
            }
            p.rect_filled(foot, 11.0, Color32::WHITE);
            icons.paint(&p, "commandbar-search", Rect::from_min_size(pos2(foot.left() + 9.1, foot.top() + 11.1), vec2(24.0, 24.0)), TEXT);
            let has_text = !self.text.trim().is_empty();
            let actions_w = if has_text { 228.0 } else { 0.0 };
            let input = Rect::from_min_max(pos2(foot.left() + 39.4, foot.top() + 9.1), pos2(foot.right() - 9.1 - actions_w, foot.bottom() - 9.1));
            {
                // Interfaz hija acotada al campo: así el área no crece más allá de la caja.
                let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(input));
                let v = &mut ui.style_mut().visuals;
                v.override_text_color = Some(TEXT);
                // egui pinta el marcador con `weak_text_color` (ignora el color del `RichText`): `#666` de Surf.
                v.weak_text_color = Some(Color32::from_rgb(0x66, 0x66, 0x66));
                v.selection.bg_fill = Color32::from_rgba_unmultiplied(59, 130, 246, 70);
                v.selection.stroke = Stroke::new(1.0, TEXT);
                let te = egui::TextEdit::singleline(&mut self.text)
                    .hint_text(egui::RichText::new(crate::i18n::tr("Busca en la web, escribe una URL o haz una pregunta...")).font(inter(17.5, 400)).color(Color32::from_rgb(0x66, 0x66, 0x66)))
                    .font(inter(17.5, 400))
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width(input.width());
                let r = ui.put(input, te);
                if self.focus {
                    self.focus = false;
                    r.request_focus();
                    if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                        let n = self.text.chars().count();
                        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                        st.store(ui.ctx(), r.id);
                    }
                }
                if r.changed() {
                    self.active = 0;
                    self.picked = false;
                }
                if r.lost_focus() && matches!(out, Outcome::None) {
                    if ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers.ctrl) && has_text {
                        out = Outcome::Ask(self.text.trim().to_owned());
                    } else if ui.input(|i| i.key_pressed(Key::Enter)) {
                        out = match items.get(self.active).map(|(_, it)| it) {
                            Some(Item::Tab(i)) => Outcome::Tab(tabs[*i].id),
                            Some(it @ (Item::Host | Item::History(_))) => Outcome::Go(url_of(it).unwrap_or_else(|| self.text.clone())),
                            _ if has_text => Outcome::Go(self.text.clone()),
                            _ => Outcome::Close,
                        };
                    } else if !ui.rect_contains_pointer(bx) {
                        // Clic fuera de la caja (con Visión a la vista, lo atiende ella; la barra se queda sin el teclado).
                        if !self.vision {
                            out = Outcome::Close;
                        }
                    } else {
                        r.request_focus();
                    }
                }
            }
            if has_text {
                // «Abrir ⏎ | Preguntar Ctrl ⏎»
                let key = |p: &egui::Painter, x: f32, label: &str, wk: f32| {
                    let k = Rect::from_min_size(pos2(x, foot.center().y - 12.0), vec2(wk, 24.0));
                    p.rect_filled(k, 5.0, Color32::from_rgba_unmultiplied(88, 104, 132, 51));
                    p.text(k.center(), Align2::CENTER_CENTER, label, inter(13.3, 500), TEXT);
                };
                let x0 = foot.right() - 9.1 - 219.0;
                p.text(pos2(x0, foot.center().y), Align2::LEFT_CENTER, crate::i18n::tr("Abrir"), inter(14.0, 420), TEXT);
                key(&p, x0 + 36.0, "⏎", 26.0);
                p.rect_filled(Rect::from_min_size(pos2(x0 + 69.0, foot.center().y - 12.5), vec2(2.0, 25.0)), 1.0, Color32::from_rgba_unmultiplied(88, 104, 132, 96));
                p.text(pos2(x0 + 78.0, foot.center().y), Align2::LEFT_CENTER, crate::i18n::tr("Preguntar"), inter(14.0, 420), TEXT);
                key(&p, x0 + 147.0, "Ctrl", 35.0);
                key(&p, x0 + 186.0, "⏎", 26.0);
            }
        });
        (bx, out)
    }
}

impl CmdBar {
    /// Filas visibles («> » = la seleccionada), para el control de pruebas.
    pub fn debug_rows(&self) -> Vec<String> {
        self.last_rows.clone()
    }
}
