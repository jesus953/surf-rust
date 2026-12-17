//! Campo de chat de la nota (`.note-chat-input`, spec 06). El editor solo dice dónde va (`chat-anchor`); aquí se dibuja:
//!  · `bottom`: pegado al fondo del panel (577×93.7, campo de 36 px con 21 px a los lados y 14 debajo);
//!  · `floaty`: flotando tras la última línea, alineado con el texto (523.8 px en un panel de 577);
//!  · `floaty` + primera línea: la propia primera línea de la nota es el campo; fuera quedan el botón de enviar a su
//!    derecha y los controles de contexto debajo.
//! Lo escrito llega a `App::notes_ask` (gancho de la IA); aquí no se llama a ningún modelo.
use eframe::egui;
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke};

use super::editor::{EditorEvent, Slot};
use super::AskRequest;
use crate::kit::tooltip::Kind as Tip;
use crate::kit::{rgba, rrect};
use crate::theme::inter;
use crate::App;

/// Alto de la franja inferior y de la caja de texto.
const STRIP_H: f32 = 93.7;
const BOX_H: f32 = 36.1;

#[derive(Default)]
pub(crate) struct ChatInput {
    /// Texto de cada campo (panel, pestaña).
    text: [String; 2],
    /// Último CSS de anfitrión enviado a cada editor (el fundido sobre la franja inferior).
    host_css: [Option<String>; 2],
    /// Posición animada de la caja (arriba, izquierda), para la transición de .234 s.
    pos: [Option<(f32, f32)>; 2],
    /// El campo tiene el teclado.
    pub focused: Option<Slot>,
}

impl ChatInput {
    pub fn begin_frame(&mut self) {}

    /// La página del editor se recargó: su CSS de anfitrión se perdió.
    pub fn editor_reloaded(&mut self, slot: Slot) {
        self.host_css[slot as usize] = None;
    }
}

impl App {
    /// Dibuja el campo de chat de cada editor visible. `bodies` = caja de cada editor en este fotograma.
    pub(crate) fn notes_chat_input(&mut self, ctx: &egui::Context, _full: Rect) {
        for slot in [Slot::Side, Slot::Full] {
            let body = match slot {
                Slot::Side => self.notes.side_body,
                Slot::Full => self.notes.full_body,
            };
            let Some(body) = body else {
                self.notes.chat.pos[slot as usize] = None;
                continue;
            };
            let anchor = self.notes.host(slot).filter(|h| h.ready && h.note.is_some()).and_then(|h| h.anchor.clone());
            let Some(EditorEvent::ChatAnchor { bottom, first_line, rect, .. }) = anchor else { continue };
            self.notes_chat_one(ctx, slot, body, bottom, first_line, rect);
        }
    }

    fn notes_chat_one(&mut self, ctx: &egui::Context, slot: Slot, body: Rect, bottom: bool, first_line: bool, rect: Option<super::editor::AnchorRect>) {
        let k = slot as usize;
        let dark = self.tk.dark || (self.tk.glass && self.tk.fg.r() > 128);
        let ink = |a: f32| if dark { rgba(255, 255, 255, a * 2.0) } else { rgba(0, 0, 0, a) };
        let glass = self.tk.glass;
        let body_bg = self.notes_look().body_bg;

        // Fundido del texto de la nota sobre la franja inferior: lo pinta la propia página (la franja es un hueco).
        let css = match (bottom, body_bg) {
            (true, Some(bg)) => format!(
                "body::after{{content:'';position:fixed;left:0;right:0;bottom:{STRIP_H}px;height:28px;pointer-events:none;z-index:50;background:linear-gradient(0deg,rgb({},{},{}),rgba({},{},{},0));}}",
                bg.r(), bg.g(), bg.b(), bg.r(), bg.g(), bg.b()
            ),
            _ => String::new(),
        };
        if self.notes.chat.host_css[k].as_deref() != Some(css.as_str()) {
            if let Some(h) = self.notes.host(slot).filter(|h| h.ready) {
                h.set_host_css(&css);
                self.notes.chat.host_css[k] = Some(css);
            }
        }

        // Geometría.
        let (strip, target) = if bottom {
            let strip = Rect::from_min_max(pos2(body.left(), body.bottom() - STRIP_H), body.max);
            (Some(strip), Some(Rect::from_min_size(pos2(body.left() + 21.0, strip.top() + 43.6), vec2(body.width() - 42.0, BOX_H))))
        } else {
            let Some(a) = rect else { return };
            let floaty = Rect::from_min_size(pos2(body.left() + a.left, body.top() + a.top), vec2(a.width, 34.0));
            if first_line {
                // La primera línea es el campo: solo el botón de enviar (a su derecha) y los controles de contexto.
                let send = Rect::from_min_size(pos2(floaty.right() - 26.8, body.top() + a.line_top + 7.8), vec2(16.1, 16.1));
                let controls = Rect::from_min_size(pos2(floaty.right() - 80.7, floaty.top() - 1.0), vec2(80.7, 35.0));
                self.notes.chat.pos[k] = None;
                self.notes_chat_first_line(ctx, slot, body, send, controls, ink(0.6));
                return;
            }
            (None, Some(Rect::from_min_size(floaty.min, vec2(floaty.width(), BOX_H))))
        };
        let Some(target) = target else { return };
        if !body.contains(target.center()) {
            return;
        }
        // Transición `top/left .234s ease-out` entre posiciones.
        let (ty, tx) = match self.notes.chat.pos[k] {
            Some((y, x)) => {
                let dt = ctx.input(|i| i.stable_dt).min(0.05);
                let f = 1.0 - (-dt / 0.06).exp();
                let (ny, nx) = (y + (target.top() - y) * f, x + (target.left() - x) * f);
                if (ny - target.top()).abs() > 0.3 || (nx - target.left()).abs() > 0.3 {
                    ctx.request_repaint();
                    (ny, nx)
                } else {
                    (target.top(), target.left())
                }
            }
            None => (target.top(), target.left()),
        };
        self.notes.chat.pos[k] = Some((ty, tx));
        let bx = Rect::from_min_size(pos2(tx, ty), target.size());

        let hole = strip.unwrap_or(bx);
        let id = egui::Id::unique("surf-note-chat").with(k);
        let mut submit = false;
        // Respuesta en curso en esta nota: el botón de enviar pasa a «Parar» (pieza de IA, `chat/`).
        let note_id = self.notes.host(slot).and_then(|h| h.note.clone());
        let busy = note_id.as_deref().is_some_and(|n| self.chat.busy(n));
        let mut stop = false;
        let mut text = std::mem::take(&mut self.notes.chat.text[k]);
        let mut took_focus = false;
        let mut has_focus = false;
        let mut slash = false;
        egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(hole.min).constrain(false).fade_in(false).show(ctx, |ui| {
            ui.set_clip_rect(body);
            ui.allocate_rect(hole, Sense::click());
            let p = ui.painter().clone();
            if let Some(strip) = strip {
                // La franja tapa la nota: mismo fondo que el panel (en cristal, su misma textura, que ya está debajo).
                if let Some(bg) = body_bg {
                    let sw = if slot == Slot::Side { super::RADIUS.round() as u8 } else { 0 };
                    p.rect_filled(strip, egui::CornerRadius { sw, ..Default::default() }, bg);
                }
                // Controles de contexto arriba a la derecha (prompts guardados y burbuja de contexto).
                // Con la fila de contexto abierta, ésta ocupa su sitio (en Surf la burbuja se despliega en la fila).
                if !self.chat.row_open {
                    self.notes_chat_controls(ui, &p, slot, Rect::from_min_size(pos2(strip.right() - 21.0 - 80.7, strip.top()), vec2(80.7, 40.1)), ink(0.6), 3.0);
                }
            }
            let te_id = ui.scope_id().with("input");
            let active = !text.is_empty() || ui.memory(|m| m.has_focus(te_id));
            if active {
                // `0 2px 5px -1px rgba(50,50,93,.05), 0 1px 2px -1px rgba(0,0,0,.1)` (la extensión negativa, encogiendo la caja).
                for (dy, blur, c) in [(2, 5, rgba(50, 50, 93, 0.05)), (1, 2, rgba(0, 0, 0, 0.1))] {
                    let sh = egui::epaint::Shadow { offset: [0, dy], blur, spread: 0, color: c };
                    p.add(sh.as_shape(bx.shrink(1.0), 12.0));
                }
            }
            if glass && strip.is_none() {
                rrect(&p, bx, 12.0, self.tk.g_bg2, None);
            }
            rrect(&p, bx, 12.0, ink(0.02), Some((1.0, ink(if active { 0.086 } else { 0.016 }))));
            // Texto: Inter 16 px peso 420; ayuda «Ask me anything…» en `rgb(161,161,161)`.
            // Globo de búsqueda web (pieza de IA) a la izquierda de enviar; el texto deja su sitio.
            let globe = self.settings.settings.experimental_chat_web_search;
            let tr = Rect::from_min_max(pos2(bx.left() + 11.0, bx.top() + 3.0), pos2(bx.right() - if globe { 66.0 } else { 38.0 }, bx.bottom() - 3.0));
            let ui2 = &mut ui.new_child(egui::UiBuilder::new().max_rect(tr));
            ui2.set_clip_rect(bx.shrink(1.0));
            let v = &mut ui2.style_mut().visuals;
            let fg = if dark { Color32::from_rgb(235, 235, 235) } else { Color32::from_rgb(55, 53, 48) };
            v.override_text_color = Some(fg);
            v.selection.bg_fill = rgba(0, 120, 215, 0.35);
            v.selection.stroke = Stroke::new(1.0, fg);
            let te = egui::TextEdit::singleline(&mut text)
                .id(te_id)
                .hint_text(egui::RichText::new(crate::i18n::en("Ask me anything…")).color(Color32::from_rgb(161, 161, 161)).font(inter(16.0, 420)))
                .font(inter(16.0, 420))
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(tr.width());
            let r = ui2.put(tr, te);
            // «/» al empezar abre los prompts guardados (Surf: `saved-prompts`, captura 21r).
            if r.changed() && text == "/" {
                slash = true;
            }
            if r.gained_focus() || r.clicked() {
                took_focus = true;
            }
            has_focus = r.has_focus();
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                submit = true;
            }
            if r.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::Text);
            }
            // Enviar.
            let send = Rect::from_min_size(pos2(bx.right() - 26.8, bx.top() + 10.0), vec2(16.1, 16.1));
            if globe {
                let g = Rect::from_center_size(pos2(send.center().x - 28.0, send.center().y), vec2(24.0, 24.0));
                self.chat_globe(ui, &p, g, if dark { Color32::from_rgb(235, 235, 235) } else { Color32::from_rgb(3, 24, 74) });
            }
            let sr = ui.interact(send.expand(7.0), ui.scope_id().with("send"), Sense::click());
            if sr.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let dim = if busy { if sr.hovered() { 1.0 } else { 0.8 } } else if text.trim().is_empty() { 0.4 } else if sr.hovered() { 1.0 } else { 0.8 };
            let (icon, tip) = if busy { ("chat-stop", crate::i18n::tr("Parar")) } else { ("chat-send", "Enviar mensaje") };
            // «Parar» es un icono de trazo (blanco para teñir): tinta del texto; «Enviar» lleva sus colores.
            let tint = if busy && !dark { Color32::from_rgb(3, 24, 74) } else { Color32::WHITE };
            self.icons.paint(&p, icon, crate::kit::snap(send), tint.gamma_multiply(dim));
            self.kit.tips.offer(Tip::Button, sr.id, send.expand(7.0), sr.hovered(), sr.is_pointer_button_down_on(), tip);
            if sr.clicked() {
                if busy {
                    stop = true;
                } else {
                    submit = true;
                }
            }
        });
        self.overlays.push((hole, if strip.is_some() { 0.0 } else { 12.0 }));
        // Fila de contexto del chat (pieza de IA), encima de la caja.
        // En la franja de abajo, encima del campo (ocupando el sitio de los controles); flotante, debajo como en Surf
        // (si no cabe en el panel, encima).
        let below = Rect::from_min_size(pos2(bx.left(), bx.bottom() + 8.75), vec2(bx.width(), 36.0));
        let above = Rect::from_min_size(pos2(bx.left(), bx.top() - 8.75 - 36.0), vec2(bx.width(), 36.0));
        let row = if strip.is_none() && body.contains(below.center()) && body.bottom() - below.bottom() > 4.0 { below } else { above };
        self.chat_context_row(ctx, body, row);
        if slash && self.settings.custom_prompts() {
            text.clear();
            self.chat_prompts_click(slot, Rect::from_min_size(pos2(bx.right() - 35.0, bx.top()), vec2(35.0, BOX_H)));
        }
        if let (true, Some(n)) = (stop, note_id.as_deref()) {
            self.chat_stop(n);
        }
        if took_focus {
            // El teclado estaba en la vista web del editor: tiene que volver a la ventana para escribir aquí.
            self.notes_focus_main();
            self.notes.refocus = None;
        }
        self.notes.chat.focused = match (has_focus, self.notes.chat.focused) {
            (true, _) => Some(slot),
            (false, Some(s)) if s == slot => None,
            (_, f) => f,
        };
        if submit && !text.trim().is_empty() {
            let note = self.notes.host(slot).and_then(|h| h.note.clone());
            if let Some(note) = note {
                let query = std::mem::take(&mut text).trim().to_owned();
                self.notes_ask(AskRequest { note, slot, query, selection: false, first_line: false, from_input: true });
            }
        }
        self.notes.chat.text[k] = text;
    }

    /// Primera línea como campo de chat: botón de enviar y controles de contexto, cada uno en su hueco.
    fn notes_chat_first_line(&mut self, ctx: &egui::Context, slot: Slot, body: Rect, send: Rect, controls: Rect, fg: Color32) {
        if !body.contains(send.center()) {
            return;
        }
        let id = egui::Id::unique("surf-note-chat-first").with(slot as usize);
        let union = send.expand(7.0).union(controls);
        let mut clicked = false;
        egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(union.min).constrain(false).fade_in(false).show(ctx, |ui| {
            ui.set_clip_rect(body);
            // La capa reserva la caja entera; los huecos reales sobre el editor son los tres de abajo.
            ui.allocate_rect(union, Sense::hover());
            let p = ui.painter().clone();
            let sr = ui.interact(send.expand(7.0), ui.scope_id().with("send"), Sense::click());
            if sr.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            self.icons.paint(&p, "chat-send", crate::kit::snap(send), Color32::WHITE.gamma_multiply(if sr.hovered() { 1.0 } else { 0.8 }));
            self.kit.tips.offer(Tip::Button, sr.id, send.expand(7.0), sr.hovered(), sr.is_pointer_button_down_on(), "Enviar mensaje");
            clicked = sr.clicked();
            // Globo de búsqueda web (pieza de IA), a la izquierda de enviar.
            let globe = Rect::from_center_size(pos2(send.center().x - 28.0, send.center().y), vec2(24.0, 24.0));
            self.chat_globe(ui, &p, globe, fg);
            if body.contains(controls.center()) && !self.chat.row_open {
                self.notes_chat_controls(ui, &p, slot, controls, fg, 0.0);
            }
        });
        self.overlays.push((send.expand(4.0), 6.0));
        if self.settings.settings.experimental_chat_web_search {
            self.overlays.push((Rect::from_center_size(pos2(send.center().x - 28.0, send.center().y), vec2(24.0, 24.0)), 7.0));
        }
        if body.contains(controls.center()) && !self.chat.row_open {
            self.overlays.push((Rect::from_min_size(pos2(controls.left(), controls.top() + 1.0), vec2(35.0, 34.0)), 10.5));
            self.overlays.push((Rect::from_min_size(pos2(controls.left() + 45.5, controls.top() + 1.0), vec2(31.0, 34.0)), 10.5));
        }
        // Fila de contexto del chat (pieza de IA), bajo la primera línea.
        self.chat_context_row(ctx, body, Rect::from_min_size(pos2(body.left() + 21.0, controls.bottom() + 4.0), vec2(body.width() - 42.0, 36.0)));
        if clicked {
            // Enviar = Intro en la primera línea: lo resuelve el editor, que avisa con `ask`.
            if let Some(h) = self.notes.host(slot) {
                h.focus_editor();
                h.press_enter();
            }
        }
    }

    /// Controles de contexto del chat (spec 08): botón «Prompts personalizados» y burbuja de contexto. Sin la pieza de
    /// IA solo se dibujan; al pulsarlos avisan de que falta.
    fn notes_chat_controls(&mut self, ui: &mut egui::Ui, p: &egui::Painter, slot: Slot, r: Rect, fg: Color32, pad_top: f32) {
        // «Prompts personalizados» solo con `enable_custom_prompts` (Surf).
        let show_saved = self.settings.custom_prompts();
        let saved = Rect::from_min_size(pos2(r.left(), r.top() + pad_top), vec2(35.0, 35.0));
        let sr = ui.interact(saved, ui.scope_id().with("saved-prompts"), if show_saved { Sense::click() } else { Sense::hover() });
        if show_saved {
            if sr.hovered() {
                rrect(p, saved.shrink(3.5), 8.0, rgba(128, 128, 128, 0.15), None);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            self.icons.paint(p, "custom-prompts", crate::kit::snap(Rect::from_center_size(saved.center(), vec2(17.5, 17.5))), fg.gamma_multiply(if sr.hovered() { 1.0 } else { 0.7 }));
            self.kit.tips.offer(Tip::Button, sr.id, saved, sr.hovered(), sr.is_pointer_button_down_on(), crate::i18n::tr("Prompts personalizados"));
        }
        // Burbuja de contexto: 24×24, radio 8.4, `rgb(250,250,250)` con borde `rgba(0,0,0,.1)`.
        let bubble = Rect::from_min_size(pos2(r.left() + 49.0, r.top() + pad_top + 3.0), vec2(24.0, 24.0));
        let br = ui.interact(bubble.expand(3.5), ui.scope_id().with("context-bubble"), Sense::click());
        if br.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let dark = self.tk.dark || (self.tk.glass && self.tk.fg.r() > 128);
        let (fill, edge) = if dark { (Color32::from_rgb(38, 38, 38), rgba(255, 255, 255, 0.14)) } else { (Color32::from_rgb(250, 250, 250), rgba(0, 0, 0, 0.1)) };
        rrect(p, bubble, 8.4, fill, Some((1.0, edge)));
        // Icono del primer elemento del contexto y, al pulsar, la fila de contexto (pieza de IA, `chat/ui.rs`).
        self.chat_paint_bubble(p, bubble, fg);
        self.kit.tips.offer(Tip::Button, br.id, bubble.expand(3.5), br.hovered(), br.is_pointer_button_down_on(), crate::i18n::tr("Modificar contexto"));
        if sr.clicked() && show_saved {
            self.chat_prompts_click(slot, saved);
        }
        if br.clicked() {
            self.chat.row_open = !self.chat.row_open;
        }
    }
}
