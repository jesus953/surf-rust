//! Órdenes de prueba del bloc de notas por el puerto de pruebas: `{"notes":["<verbo>","<argumento>"]}`.
//!  · `toggle` / `open` / `close` — panel.            · `switch`, `<id>` — cambia la nota del panel.
//!  · `new` — nota nueva en el panel.                  · `tab`, `<id>` — abre la nota como pestaña.
//!  · `eval` / `evalfull`, `<js>` — ejecuta JS en el editor del panel / de la pestaña.
//!  · `result`, `<fichero>|<js>` — ejecuta JS en el editor del panel y escribe el resultado (JSON) en el fichero.
//!  · `dump`, `<fichero>` — estado en JSON (sin contenido de notas: ids, longitudes y contadores).
//!  · `export`, `<fichero>` — exporta la nota activa a ese fichero, sin diálogo.
//!  · `delete`, `<id>` — borra sin preguntar (solo pruebas).   · `focus` — teclado al editor del panel.
use eframe::egui;

use super::editor::{EditorEvent, Slot};
use crate::App;

impl App {
    pub(crate) fn notes_test(&mut self, verb: &str, arg: &str, ctx: &egui::Context) {
        match verb {
            "toggle" => self.notes_toggle(),
            "open" => self.notes_open(true),
            "close" => self.notes_close(),
            "new" => {
                self.notes_new(true);
            }
            "switch" => {
                self.notes.open = true;
                self.notes_switch(arg);
            }
            "tab" => self.notes_open_tab(arg, true),
            "focus" => {
                if let Some(h) = self.notes.side.as_mut() {
                    h.focus_editor();
                }
            }
            "eval" | "evalfull" => {
                let slot = if verb == "eval" { Slot::Side } else { Slot::Full };
                if let Some(h) = self.notes.host(slot) {
                    let _ = h.view.evaluate_script(arg);
                }
            }
            "result" => {
                if let (Some((path, js)), Some(h)) = (arg.split_once('|'), self.notes.side.as_ref()) {
                    let path = std::path::PathBuf::from(path);
                    let _ = h.view.evaluate_script_with_callback(js, move |json| {
                        let _ = std::fs::write(&path, json);
                    });
                }
            }
            "export" => {
                if let Some(id) = self.notes.active.clone() {
                    self.notes_export(&id, Some(arg.into()));
                }
            }
            "delete" => {
                self.notes.confirm = None;
                self.notes_delete(arg);
            }
            "dump" => {
                let host = |h: Option<&super::editor::EditorHost>| match h {
                    Some(h) => {
                        let anchor = match &h.anchor {
                            Some(EditorEvent::ChatAnchor { bottom, first_line, empty, rect, .. }) => {
                                serde_json::json!({"bottom": bottom, "firstLine": first_line, "empty": empty, "rect": rect.map(|r| [r.top, r.left, r.width, r.line_top, r.line_height])})
                            }
                            _ => serde_json::Value::Null,
                        };
                        serde_json::json!({"ready": h.ready, "note": h.note, "focused": h.focused, "visible": h.visible, "known_len": h.known_html.len(), "placed": h.placed.as_ref().map(|p| p.0), "anchor": anchor})
                    }
                    None => serde_json::Value::Null,
                };
                let notes: Vec<serde_json::Value> = self
                    .notes
                    .data
                    .as_ref()
                    .map(|d| d.list().into_iter().map(|n| serde_json::json!({"id": n.id, "title_len": n.title.chars().count(), "hidden": n.hidden, "html_len": d.read(&n.id).map(|h| h.len()), "updated": n.updated_at})).collect())
                    .unwrap_or_default();
                let rect = |r: Option<egui::Rect>| r.map(|r| [r.left(), r.top(), r.width(), r.height()]);
                let v = serde_json::json!({
                    "open": self.notes.open,
                    "title_editing": self.notes.title_edit.is_some(),
                    "width": self.notes.width,
                    "active": self.notes.active,
                    "title_len": self.notes.title.chars().count(),
                    "panel": rect(self.notes.panel),
                    "side_body": rect(self.notes.side_body),
                    "switch": rect(self.notes.switch_rect),
                    "menu_rows": self.notes.menu_notes.len(),
                    "dropdown": self.kit.dropdown.is_some(),
                    "full_body": rect(self.notes.full_body),
                    "saves": self.notes.saves,
                    "renames": self.notes.renames,
                    "asked": self.notes.asked.len(),
                    "data_error": self.notes.data_error,
                    "side": host(self.notes.side.as_ref()),
                    "full": host(self.notes.full.as_ref()),
                    "tabs": self.tabs.iter().map(|t| serde_json::json!({"url_is_note": super::note_of_url(&t.url).is_some(), "url": if super::note_of_url(&t.url).is_some() || t.url.starts_with("about:") || t.url.contains("example.") { t.url.clone() } else { String::new() }})).collect::<Vec<_>>(),
                    "active_tab": self.active,
                    "notes": notes,
                });
                let _ = std::fs::write(arg, serde_json::to_vec_pretty(&v).unwrap_or_default());
            }
            v if v.starts_with("chat") => self.chat_test(v, arg),
            _ => self.mark(&format!("notas: orden de prueba desconocida «{verb}»")),
        }
        ctx.request_repaint();
    }
}
