//! Prompts personalizados del chat (botón «Prompts personalizados» de los controles del campo de chat, spec 08/28).
//!
//! Como Surf (`NoteInputSavedPrompts`): el botón abre un desplegable con los prompts guardados del usuario (nombre e
//! icono emoji) y al pie «Añadir prompt personalizado»; sin ninguno, «No hay prompts personalizados». Elegir uno lo
//! pregunta en la nota con la pregunta a la vista (`run-prompt` → `NoteUseSuggestion`, `showPrompt: true`). Clic derecho
//! en uno: «Editar» / «Borrar» (con confirmación: «¿Seguro que quieres borrar el prompt "…"?»). El editor es el de Surf
//! (`#tool-dialog`): icono, nombre, prompt, Cancelar / Guardar; Intro guarda, Esc cierra. Surf no los reordena.
//!
//! Se guardan donde los guarda Surf: tabla `apps` de la base (`storeAIApp("inline-screenshot", prompt, name, icon)`,
//! icono `emoji;;📝`), así que una importación del perfil de Surf los trae tal cual.
//!
//! Además, con «Generar prompts automáticamente» (`automatic_chat_prompt_generation`), arriba van las sugerencias para
//! la página activa que Surf generaba con el prompt `page_prompts_generator` (se piden al abrir y se guardan por URL).
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};

use eframe::egui;
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke};
use surf_store::rusqlite::{params, OptionalExtension};
use surf_store::Store;

use crate::i18n::tr;
use crate::kit::context_menu::{ContextMenu, Item as MenuItem};
use crate::kit::dropdown::{Dropdown, Entry, Footer, Glyph, Row};
use crate::kit::{rgba, rrect};
use crate::notes::editor::Slot;
use crate::notes::AskRequest;
use crate::App;

/// `app_type` con el que Surf guarda los prompts personalizados.
pub const APP_TYPE: &str = "inline-screenshot";
pub const DEFAULT_EMOJI: &str = "📝";
/// `target` del desplegable de prompts (para reconocerlo abierto).
const DROPDOWN_TARGET: u64 = 0x5052_4F4D;
/// Emojis del selector de icono (Surf abre un selector completo; aquí, una paleta corta).
const EMOJIS: [&str; 24] = ["📝", "💡", "✨", "🔍", "📚", "🧠", "✍️", "📌", "🗂️", "📊", "🌍", "💬", "🛠️", "🎯", "🧪", "📈", "🧾", "🎨", "⚡", "❓", "✅", "📅", "🔤", "🌐"];

#[derive(Clone, Debug, PartialEq)]
pub struct Prompt {
    pub id: String,
    pub name: String,
    /// Emoji (Surf guarda `emoji;;X`).
    pub emoji: String,
    pub content: String,
    pub created_at: String,
}

/// Surf guarda el texto del prompt con su editor enriquecido (HTML: `<p>…</p>`); aquí se edita y se manda como texto.
pub fn content_text(content: &str) -> String {
    let t = content.trim_start();
    if t.starts_with('<') {
        surf_store::text::html_to_text(content).trim().to_owned()
    } else {
        content.to_owned()
    }
}

fn emoji_of(icon: &str) -> String {
    icon.strip_prefix("emoji;;").filter(|e| !e.is_empty()).unwrap_or(DEFAULT_EMOJI).to_owned()
}

/// Prompts guardados, en el orden en que se crearon.
pub fn list(store: &Store) -> Vec<Prompt> {
    let sql = "SELECT id, COALESCE(name,''), COALESCE(icon,''), content, created_at FROM apps WHERE app_type = ?1 ORDER BY created_at, rowid";
    let Ok(mut st) = store.connection().prepare(sql) else { return Vec::new() };
    let rows = st.query_map([APP_TYPE], |r| {
        Ok(Prompt { id: r.get(0)?, name: r.get(1)?, emoji: emoji_of(&r.get::<_, String>(2)?), content: content_text(&r.get::<_, String>(3)?), created_at: r.get(4)? })
    });
    rows.map(|it| it.flatten().collect()).unwrap_or_default()
}

/// Nombre vacío o repetido (Surf: `UNIQUE(name, app_type)`).
fn check_name(store: &Store, name: &str, except: Option<&str>) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err(tr("Ponle un nombre al prompt").to_owned());
    }
    let other: Option<String> = store
        .connection()
        .query_row("SELECT id FROM apps WHERE app_type = ?1 AND name = ?2", params![APP_TYPE, name.trim()], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    match other {
        Some(id) if Some(id.as_str()) != except => Err(tr("Ya hay un prompt con ese nombre").to_owned()),
        _ => Ok(()),
    }
}

pub fn create(store: &Store, name: &str, content: &str, emoji: &str) -> Result<Prompt, String> {
    check_name(store, name, None)?;
    let now = surf_store::time::now();
    let p = Prompt { id: Store::new_id(), name: name.trim().to_owned(), emoji: emoji.to_owned(), content: content.to_owned(), created_at: now.clone() };
    store
        .connection()
        .execute(
            "INSERT INTO apps (id, name, icon, meta, app_type, content, created_at, updated_at) VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, ?6)",
            params![p.id, p.name, format!("emoji;;{}", p.emoji), APP_TYPE, p.content, now],
        )
        .map_err(|e| e.to_string())?;
    Ok(p)
}

/// Guarda los cambios en su sitio (Surf borraba y volvía a crear, y el prompt pasaba al final de la lista).
pub fn update(store: &Store, id: &str, name: &str, content: &str, emoji: &str) -> Result<(), String> {
    check_name(store, name, Some(id))?;
    let n = store
        .connection()
        .execute(
            "UPDATE apps SET name = ?2, icon = ?3, content = ?4, updated_at = ?5 WHERE id = ?1 AND app_type = ?6",
            params![id, name.trim(), format!("emoji;;{emoji}"), content, surf_store::time::now(), APP_TYPE],
        )
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err(tr("El prompt ya no existe").to_owned());
    }
    Ok(())
}

pub fn delete(store: &Store, id: &str) -> Result<(), String> {
    store.connection().execute("DELETE FROM apps WHERE id = ?1 AND app_type = ?2", params![id, APP_TYPE]).map(|_| ()).map_err(|e| e.to_string())
}

/// Editor de un prompt (nuevo o existente).
pub(crate) struct Editor {
    pub id: Option<String>,
    pub name: String,
    pub content: String,
    pub emoji: String,
    pub picking: bool,
    pub error: Option<String>,
    anchor: Rect,
    frames: u32,
}

/// Sugerencias generadas para una página (por URL).
#[derive(Default)]
pub(crate) struct Suggest {
    pub cache: HashMap<String, Vec<surf_ai::prompts::PromptSuggestion>>,
    /// Pendiente: (URL, canal con el texto de la página o el resultado).
    pub page: Option<(String, String, Receiver<String>)>,
    pub job: Option<(String, Receiver<Vec<surf_ai::prompts::PromptSuggestion>>)>,
}

#[derive(Default)]
pub(crate) struct PromptsState {
    pub items: Vec<Prompt>,
    /// Editor del campo desde el que se abrió el desplegable.
    pub slot: Option<Slot>,
    pub anchor: Option<Rect>,
    pub editor: Option<Editor>,
    pub confirm: Option<crate::kit::confirm::Confirm<String>>,
    /// Prompt sobre el que se abrió el menú de clic derecho.
    pub menu_for: Option<String>,
    pub suggest: Suggest,
}

impl App {
    pub(crate) fn chat_prompts_reload(&mut self) {
        self.chat.prompts.items = self.chat.store().map(list).unwrap_or_default();
    }

    /// Filas del desplegable: sugerencias de la página (si las hay), los prompts guardados o el aviso de vacío.
    fn chat_prompts_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let url = self.chat_prompts_page().map(|(u, _)| u);
        if let Some(list) = url.as_ref().and_then(|u| self.chat.prompts.suggest.cache.get(u)).filter(|l| !l.is_empty()) {
            for (i, s) in list.iter().enumerate() {
                rows.push(Row::Entry(Entry::new("chat.prompt-suggest", Glyph::Icon("settings-message"), s.label.clone()).arg(i as u64).side(tr("Sugerencia"))));
            }
            rows.push(Row::Separator);
        } else if url.as_ref().is_some_and(|u| self.chat.prompts.suggest.page.as_ref().is_some_and(|p| &p.0 == u) || self.chat.prompts.suggest.job.as_ref().is_some_and(|j| &j.0 == u)) {
            rows.push(Row::Entry(Entry::new("chat.prompt-none", Glyph::Icon("settings-message"), tr("Generando sugerencias…")).disabled(true)));
            rows.push(Row::Separator);
        }
        if self.chat.prompts.items.is_empty() {
            rows.push(Row::Entry(Entry::new("chat.prompt-none", Glyph::None, tr("No hay prompts personalizados")).disabled(true)));
        }
        for (i, p) in self.chat.prompts.items.iter().enumerate() {
            rows.push(Row::Entry(Entry::new("chat.prompt-run", Glyph::Emoji(p.emoji.clone()), p.name.clone()).arg(i as u64)));
        }
        rows
    }

    /// Página activa para las sugerencias (URL, título), si es una página web.
    fn chat_prompts_page(&self) -> Option<(String, String)> {
        if self.desk.visible() {
            return None;
        }
        let t = self.tabs.get(self.active)?;
        (t.url.starts_with("http://") || t.url.starts_with("https://")).then(|| (t.url.clone(), t.label().to_owned()))
    }

    /// Botón «Prompts personalizados» (Surf solo lo enseña con `enable_custom_prompts`).
    pub(crate) fn chat_prompts_click(&mut self, slot: Slot, anchor: Rect) {
        self.chat_prompts_reload();
        self.chat.prompts.slot = Some(slot);
        self.chat.prompts.anchor = Some(anchor);
        self.chat_prompts_start_suggestions();
        let d = Dropdown::new(anchor, self.chat_prompts_rows()).target(DROPDOWN_TARGET).footer(Footer::Row(Entry::new("chat.prompt-add", Glyph::Icon("plus-small"), tr("Añadir prompt personalizado"))));
        self.kit_open_dropdown(d);
        self.mark(&format!("chat: prompts personalizados ({})", self.chat.prompts.items.len()));
    }

    /// Sugerencias de la página activa (`automatic_chat_prompt_generation`): texto de la página por `ExecuteScript` y
    /// luego el prompt `page_prompts_generator` con el modelo «standard», en un hilo.
    fn chat_prompts_start_suggestions(&mut self) {
        if !self.settings.auto_chat_prompts() {
            return;
        }
        let Some((url, _)) = self.chat_prompts_page() else { return };
        let s = &self.chat.prompts.suggest;
        if s.cache.contains_key(&url) || s.page.as_ref().is_some_and(|p| p.0 == url) || s.job.as_ref().is_some_and(|j| j.0 == url) {
            return;
        }
        if super::config::standard_model(&self.settings).is_none() {
            return;
        }
        let Some(w) = self.tabs.get(self.active).and_then(|t| t.web.as_ref()) else { return };
        let (tx, rx) = channel::<String>();
        let js = surf_ai::extract::page_script(&surf_ai::extract::ExtractOptions { include_html: false, max_chars: 12_000 });
        let repaint = self.chat.repaint.clone();
        if w.view.evaluate_script_with_callback(&js, move |res| {
            let _ = tx.send(res);
            if let Some(c) = &repaint {
                c.request_repaint();
            }
        })
        .is_ok()
        {
            let title = self.tabs[self.active].label().to_owned();
            self.chat.prompts.suggest.page = Some((url, title, rx));
        }
    }

    /// En cada fotograma: sugerencias que llegan, clic derecho en el desplegable, editor y confirmación de borrado.
    pub(crate) fn chat_prompts_frame(&mut self, ctx: &egui::Context, full: Rect) {
        // Texto de la página → petición de sugerencias.
        if let Some((url, title, rx)) = self.chat.prompts.suggest.page.take() {
            match rx.try_recv() {
                Ok(json) => {
                    let content = surf_ai::extract::parse_page_result(&json).map(|p| p.data.content_plain).unwrap_or_default();
                    if let Some(model) = super::config::standard_model(&self.settings) {
                        if let Ok(cfg) = model.provider_config() {
                            let (tx, rx) = channel();
                            let req = surf_ai::ChatRequest::new(model.api_model_id(), surf_ai::prompts::page_prompt_suggestions_messages(&title, &url, &content));
                            let repaint = ctx.clone();
                            std::thread::spawn(move || {
                                let out = surf_ai::ChatClient::default().complete(&cfg, &req).map(|c| surf_ai::prompts::parse_prompt_suggestions(&c.text)).unwrap_or_default();
                                let _ = tx.send(out);
                                repaint.request_repaint();
                            });
                            self.chat.prompts.suggest.job = Some((url, rx));
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => self.chat.prompts.suggest.page = Some((url, title, rx)),
                Err(_) => {}
            }
        }
        if let Some((url, rx)) = self.chat.prompts.suggest.job.take() {
            match rx.try_recv() {
                Ok(list) => {
                    self.mark(&format!("chat: {} sugerencias de prompts para la página", list.len()));
                    self.chat.prompts.suggest.cache.insert(url, list.into_iter().take(5).collect());
                    self.chat_prompts_refresh_dropdown();
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => self.chat.prompts.suggest.job = Some((url, rx)),
                Err(_) => {
                    self.chat.prompts.suggest.cache.insert(url, Vec::new());
                    self.chat_prompts_refresh_dropdown();
                }
            }
        }
        // Clic derecho en un prompt guardado: Editar / Borrar (Surf).
        let sec = self.kit.dropdown.as_mut().and_then(|d| d.take_secondary());
        if let Some(("chat.prompt-run" | "chat.vision-prompt", i, pos)) = sec {
            if let Some(p) = self.chat.prompts.items.get(i as usize) {
                self.chat.prompts.menu_for = Some(p.id.clone());
                let items = vec![MenuItem::action("chat.prompt-edit", "ctx-edit", tr("Editar")), MenuItem::action("chat.prompt-delete", "ctx-trash", tr("Borrar")).danger()];
                self.kit_open_menu(ContextMenu::new(pos, items));
            }
        }
        self.chat_prompts_editor(ctx, full);
        if let Some(mut c) = self.chat.prompts.confirm.take() {
            use crate::kit::confirm::Outcome;
            match c.show(ctx, full, &mut self.icons, self.tk.dark, &mut self.overlays) {
                Outcome::Open => self.chat.prompts.confirm = Some(c),
                Outcome::Cancel => self.mark("chat: borrado de prompt cancelado"),
                Outcome::Confirm { .. } => self.chat_prompts_delete(&c.action),
            }
        }
    }

    fn chat_prompts_refresh_dropdown(&mut self) {
        if self.kit.dropdown.as_ref().is_some_and(|d| d.target == DROPDOWN_TARGET) {
            let rows = self.chat_prompts_rows();
            if let Some(d) = self.kit.dropdown.as_mut() {
                d.set_rows(rows);
            }
        }
    }

    fn chat_prompts_delete(&mut self, id: &str) {
        let Some(store) = self.chat.store() else { return };
        match delete(store, id) {
            Ok(()) => {
                self.chat_prompts_reload();
                self.kit.toasts.success(tr("Prompt borrado"));
            }
            Err(e) => {
                self.mark(&format!("chat: no se pudo borrar el prompt: {e}"));
                self.kit.toasts.error(tr("No se ha podido borrar el prompt"));
            }
        }
    }

    /// Acciones `chat.prompt-*` del desplegable y de su menú de clic derecho.
    pub(crate) fn chat_prompts_action(&mut self, id: &str, arg: u64) {
        self.mark(&format!("chat: {id} {arg}"));
        match id {
            "chat.prompt-run" => {
                if let Some(p) = self.chat.prompts.items.get(arg as usize).cloned() {
                    let text = if p.content.trim().is_empty() { p.name.clone() } else { p.content.clone() };
                    self.chat_prompts_run(&text);
                }
            }
            "chat.prompt-suggest" => {
                let url = self.chat_prompts_page().map(|(u, _)| u);
                let s = url.and_then(|u| self.chat.prompts.suggest.cache.get(&u).and_then(|l| l.get(arg as usize)).cloned());
                if let Some(s) = s {
                    self.chat_prompts_run(&s.prompt);
                }
            }
            "chat.prompt-add" => self.chat_prompts_open_editor(None),
            "chat.prompt-edit" => {
                let p = self.chat.prompts.menu_for.take().and_then(|id| self.chat.prompts.items.iter().find(|p| p.id == id).cloned());
                if let Some(p) = p {
                    self.chat_prompts_open_editor(Some(p));
                }
            }
            "chat.prompt-delete" => {
                let p = self.chat.prompts.menu_for.take().and_then(|id| self.chat.prompts.items.iter().find(|p| p.id == id).cloned());
                if let Some(p) = p {
                    let msg = format!("{} «{}»?", tr("¿Seguro que quieres borrar el prompt"), p.name);
                    self.chat.prompts.confirm = Some(crate::kit::confirm::Confirm::new(tr("Borrar prompt"), &[msg.as_str(), tr("No se puede deshacer.")], tr("Borrar"), p.id));
                }
            }
            _ => {}
        }
    }

    /// Pregunta el prompt en la nota del campo desde el que se abrió (Surf: `NoteUseSuggestion`, pregunta a la vista).
    pub(crate) fn chat_prompts_run(&mut self, text: &str) {
        let slot = self.chat.prompts.slot.unwrap_or(Slot::Side);
        let note = self.notes.host(slot).and_then(|h| h.note.clone()).or_else(|| self.notes.active.clone());
        match note {
            Some(note) => self.chat_ask(AskRequest { note, slot, query: text.to_owned(), selection: false, first_line: false, from_input: true }),
            None => {
                self.kit.toasts.error(tr("No hay ninguna nota abierta para preguntar"));
            }
        }
    }

    fn chat_prompts_open_editor(&mut self, p: Option<Prompt>) {
        let anchor = self.chat.prompts.anchor.unwrap_or(Rect::from_min_size(pos2(200.0, 200.0), vec2(30.0, 30.0)));
        let e = match p {
            Some(p) => Editor { id: Some(p.id), name: p.name, content: p.content, emoji: p.emoji, picking: false, error: None, anchor, frames: 0 },
            None => Editor { id: None, name: String::new(), content: String::new(), emoji: DEFAULT_EMOJI.into(), picking: false, error: None, anchor, frames: 0 },
        };
        self.kit.dropdown = None;
        self.notes_focus_main();
        self.chat.prompts.editor = Some(e);
    }

    /// Guarda lo del editor. `Ok` = cerrar.
    fn chat_prompts_save(&mut self, e: &Editor) -> Result<(), String> {
        let store = self.chat.store().ok_or_else(|| tr("No se ha podido abrir la base de datos").to_owned())?;
        match &e.id {
            Some(id) => update(store, id, &e.name, &e.content, &e.emoji)?,
            None => {
                create(store, &e.name, &e.content, &e.emoji)?;
            }
        }
        self.chat_prompts_reload();
        Ok(())
    }

    /// Editor de Surf (`#tool-dialog`, 45ch, `bg-neutral-50`, borde `blue-300`, radio 12): icono | nombre + prompt;
    /// Cancelar / Guardar abajo a la derecha. Encima del botón que abrió los prompts.
    fn chat_prompts_editor(&mut self, ctx: &egui::Context, full: Rect) {
        let Some(mut e) = self.chat.prompts.editor.take() else { return };
        e.frames += 1;
        let dark = self.tk.dark;
        let (bg, border, ink, field) = if dark {
            (Color32::from_rgb(31, 41, 55), Color32::from_rgb(55, 65, 81), Color32::from_rgb(243, 244, 246), Color32::from_rgb(17, 24, 39))
        } else {
            (Color32::from_rgb(250, 250, 250), Color32::from_rgb(147, 197, 253), Color32::from_rgb(3, 24, 74), Color32::WHITE)
        };
        let w = 380.0;
        let picker_h = if e.picking { 4.0 * 30.0 + 10.0 } else { 0.0 };
        let h = 14.0 + 30.0 + 7.0 + 110.0 + 21.0 + 31.5 + 14.0 + picker_h + if e.error.is_some() { 20.0 } else { 0.0 };
        let mut x = e.anchor.right() - w;
        let mut y = e.anchor.top() - 8.0 - h;
        if y < full.top() + 8.0 {
            y = (e.anchor.bottom() + 8.0).min(full.bottom() - h - 8.0);
        }
        x = x.clamp(full.left() + 8.0, (full.right() - w - 8.0).max(full.left() + 8.0));
        let rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
        let mut close = false;
        let mut save = false;
        let (esc, enter, shift) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter), i.modifiers.shift));
        egui::Area::new(egui::Id::unique("surf-chat-prompt-editor")).order(egui::Order::Foreground).fixed_pos(rect.min).constrain(false).show(ctx, |ui| {
            ui.set_clip_rect(full);
            ui.allocate_rect(rect, Sense::click());
            let p = ui.painter().clone();
            let sh = egui::epaint::Shadow { offset: [0, 4], blur: 6, spread: 0, color: Color32::from_black_alpha(26) };
            p.add(sh.as_shape(rect, 12.0));
            rrect(&p, rect, 12.0, bg, Some((1.0, border)));
            let inner = rect.shrink(14.0);
            // Icono (emoji) a la izquierda: abre la paleta.
            let ib = Rect::from_min_size(inner.min, vec2(30.0, 30.0));
            let ir = ui.interact(ib, ui.scope_id().with("emoji"), Sense::click());
            rrect(&p, ib, 8.0, if ir.hovered() { rgba(128, 128, 128, 0.18) } else { rgba(128, 128, 128, 0.08) }, None);
            p.text(ib.center(), Align2::CENTER_CENTER, &e.emoji, crate::theme::ui(17.0, 400), ink);
            if ir.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            self.kit.tips.offer(crate::kit::tooltip::Kind::Button, ir.id, ib, ir.hovered(), false, tr("Cambiar icono"));
            if ir.clicked() {
                e.picking = !e.picking;
            }
            let fx = ib.right() + 21.0;
            let mut fy = inner.top();
            if e.picking {
                for (k, em) in EMOJIS.iter().enumerate() {
                    let c = Rect::from_min_size(pos2(fx + (k % 8) as f32 * 33.0, fy + (k / 8) as f32 * 30.0), vec2(30.0, 28.0));
                    let r = ui.interact(c, ui.scope_id().with(("em", k)), Sense::click());
                    if r.hovered() || e.emoji == *em {
                        rrect(&p, c, 6.0, rgba(36, 151, 233, if r.hovered() { 0.18 } else { 0.1 }), None);
                    }
                    p.text(c.center(), Align2::CENTER_CENTER, *em, crate::theme::ui(16.0, 400), ink);
                    if r.clicked() {
                        e.emoji = (*em).to_owned();
                        e.picking = false;
                    }
                }
                fy += picker_h;
            }
            let field_w = inner.right() - fx;
            let style = |ui: &mut egui::Ui| {
                let v = &mut ui.style_mut().visuals;
                v.override_text_color = Some(ink);
                v.extreme_bg_color = field;
                v.selection.bg_fill = rgba(0, 120, 215, 0.35);
                v.widgets.inactive.bg_stroke = Stroke::new(1.0, rgba(128, 128, 128, 0.3));
                v.widgets.hovered.bg_stroke = Stroke::new(1.0, rgba(128, 128, 128, 0.5));
                v.selection.stroke = Stroke::new(1.0, Color32::from_rgb(36, 151, 233));
                v.widgets.inactive.corner_radius = egui::CornerRadius::same(7);
                v.widgets.hovered.corner_radius = egui::CornerRadius::same(7);
                v.widgets.active.corner_radius = egui::CornerRadius::same(7);
            };
            let name_r = Rect::from_min_size(pos2(fx, fy), vec2(field_w, 30.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(name_r));
            style(&mut child);
            let name_id = egui::Id::unique("surf-chat-prompt-name");
            let te = egui::TextEdit::singleline(&mut e.name).id(name_id).hint_text(tr("Nombre")).font(crate::theme::ui(13.3, 400)).desired_width(field_w).margin(egui::Margin::symmetric(8, 6));
            child.add(te);
            if e.frames == 2 && e.id.is_none() {
                ctx.memory_mut(|m| m.request_focus(name_id));
            }
            let body_r = Rect::from_min_size(pos2(fx, fy + 37.0), vec2(field_w, 110.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body_r));
            style(&mut child);
            egui::ScrollArea::vertical().id_salt("surf-chat-prompt-body").max_height(110.0).show(&mut child, |ui| {
                let te = egui::TextEdit::multiline(&mut e.content).id(egui::Id::unique("surf-chat-prompt-text")).hint_text(tr("Tu prompt")).font(crate::theme::ui(13.3, 400)).desired_width(field_w - 4.0).desired_rows(5).margin(egui::Margin::symmetric(8, 6));
                ui.add(te);
            });
            let mut by = rect.bottom() - 14.0 - 31.5;
            if let Some(err) = &e.error {
                p.text(pos2(fx, by - 6.0), Align2::LEFT_BOTTOM, err, crate::theme::ui(12.0, 400), Color32::from_rgb(220, 38, 38));
                by += 0.0;
            }
            // Cancelar (`bg-neutral-200/80`) y Guardar (`bg-sky-300`), `px-3 py-2`, radio 7, 12.25 px peso 500.
            let font = crate::theme::ui(12.25, 500);
            let g_save = crate::kit::text(ctx, tr("Guardar"), font.clone(), ink, 0.0, None);
            let g_cancel = crate::kit::text(ctx, tr("Cancelar"), font.clone(), ink, 0.0, None);
            let save_r = Rect::from_min_size(pos2(inner.right() - g_save.size().x - 21.0, by), vec2(g_save.size().x + 21.0, 31.5));
            let cancel_r = Rect::from_min_size(pos2(save_r.left() - 10.5 - g_cancel.size().x - 21.0, by), vec2(g_cancel.size().x + 21.0, 31.5));
            let can_save = !e.name.trim().is_empty();
            let rc = ui.interact(cancel_r, ui.scope_id().with("cancel"), Sense::click());
            let rs = ui.interact(save_r, ui.scope_id().with("save"), if can_save { Sense::click() } else { Sense::hover() });
            let (c_bg, s_bg) = if dark {
                (if rc.hovered() { Color32::from_rgb(75, 85, 99) } else { Color32::from_rgb(55, 65, 81) }, if rs.hovered() { Color32::from_rgb(7, 89, 133) } else { Color32::from_rgb(3, 105, 161) })
            } else {
                (if rc.hovered() { Color32::from_rgb(212, 212, 212) } else { rgba(229, 229, 229, 0.8) }, if rs.hovered() { Color32::from_rgb(186, 230, 253) } else { Color32::from_rgb(125, 211, 252) })
            };
            rrect(&p, cancel_r, 7.0, c_bg, None);
            rrect(&p, save_r, 7.0, if can_save { s_bg } else { s_bg.gamma_multiply(0.4) }, None);
            p.galley(cancel_r.center() - g_cancel.size() / 2.0, g_cancel, ink);
            p.galley(save_r.center() - g_save.size() / 2.0, g_save, if can_save { ink } else { ink.gamma_multiply(0.4) });
            for r in [&rc, &rs] {
                if r.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }
            if e.frames > 1 {
                close |= rc.clicked();
                save |= rs.clicked();
            }
        });
        self.overlays.push((rect, 12.0));
        // Teclado como Surf: Esc cierra; Intro (sin Mayús) en el nombre guarda.
        let name_focused = ctx.memory(|m| m.has_focus(egui::Id::unique("surf-chat-prompt-name")));
        if esc {
            close = true;
        } else if enter && !shift && name_focused && e.frames > 1 {
            save = true;
        }
        if save && !e.name.trim().is_empty() {
            match self.chat_prompts_save(&e) {
                Ok(()) => {
                    self.mark(&format!("chat: prompt guardado ({} en total)", self.chat.prompts.items.len()));
                    return;
                }
                Err(msg) => e.error = Some(msg),
            }
        }
        if !close {
            self.chat.prompts.editor = Some(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> (std::path::PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!("surf-chat-prompts-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = Store::open_or_create(&dir).expect("perfil");
        (dir, s)
    }

    #[test]
    fn prompts_persist_in_surf_apps_table() {
        let (dir, s) = temp_store("crud");
        assert!(list(&s).is_empty());
        let a = create(&s, "Resumir", "Resume esta página en 3 puntos", "✨").expect("crear");
        std::thread::sleep(std::time::Duration::from_millis(5));
        let b = create(&s, "Traducir", "Traduce al inglés", DEFAULT_EMOJI).expect("crear");
        // Mismo formato que Surf: `apps`, `inline-screenshot`, icono `emoji;;X`.
        let (ty, icon): (String, String) = s.connection().query_row("SELECT app_type, icon FROM apps WHERE id = ?1", [&a.id], |r| Ok((r.get(0)?, r.get(1)?))).expect("fila");
        assert_eq!((ty.as_str(), icon.as_str()), (APP_TYPE, "emoji;;✨"));
        // Nombre repetido o vacío: error, nada nuevo.
        assert!(create(&s, "Resumir", "otro", "📝").is_err());
        assert!(create(&s, "  ", "x", "📝").is_err());
        // Editar en su sitio.
        update(&s, &a.id, "Resumen", "Resume en 5 puntos", "📚").expect("editar");
        assert!(update(&s, &a.id, "Traducir", "x", "📝").is_err(), "no puede tomar el nombre de otro");
        let l = list(&s);
        assert_eq!(l.iter().map(|p| (p.name.as_str(), p.emoji.as_str())).collect::<Vec<_>>(), vec![("Resumen", "📚"), ("Traducir", "📝")]);
        assert_eq!(l[0].content, "Resume en 5 puntos");
        delete(&s, &b.id).expect("borrar");
        assert_eq!(list(&s).len(), 1);
        // Otro tipo de app en la misma tabla (Surflets) no se lista ni se borra.
        s.connection()
            .execute("INSERT INTO apps (id,name,icon,meta,app_type,content,created_at,updated_at) VALUES ('x','App',NULL,NULL,'surflet','<html>','t','t')", [])
            .expect("otra");
        assert_eq!(list(&s).len(), 1);
        delete(&s, "x").expect("no toca otros tipos");
        let n: i64 = s.connection().query_row("SELECT count(*) FROM apps", [], |r| r.get(0)).expect("n");
        assert_eq!(n, 2);
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn imported_surf_rows_are_read() {
        // Fila como la escribe Surf (`storeAIApp`): icono vacío → emoji por defecto; reabrir la base las conserva.
        let (dir, s) = temp_store("import");
        s.connection()
            .execute("INSERT INTO apps (id,name,icon,meta,app_type,content,created_at,updated_at) VALUES ('p1','De Surf','',NULL,?1,'<p>Hola</p>','2026-07-21 12:40:32.090810700+00:00','2026-07-21 12:40:32.090810700+00:00')", [APP_TYPE])
            .expect("fila");
        drop(s);
        let s = Store::open_or_create(&dir).expect("reabrir");
        let l = list(&s);
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].name.as_str(), l[0].emoji.as_str(), l[0].content.as_str()), ("De Surf", DEFAULT_EMOJI, "Hola"));
        // Texto HTML del editor de Surf → texto.
        assert_eq!(content_text("<p data-uuid=\"x\">Resume esto</p><p data-uuid=\"y\">en español</p>").replace('\n', " ").split_whitespace().collect::<Vec<_>>().join(" "), "Resume esto en español");
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
