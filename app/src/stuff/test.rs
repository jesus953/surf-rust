//! Órdenes de prueba `{"stuff":["verbo","argumento"]}` (puerto `SURF_TEST_PORT`). Lo que informan va a `surf.log`
//! solo con recuentos y tipos (nada de títulos ni direcciones del usuario).
use eframe::egui;

use super::View;
use crate::App;

impl App {
    pub(crate) fn stuff_test(&mut self, verb: &str, arg: &str, ctx: &egui::Context) {
        match verb {
            "open" => self.stuff_open(None),
            "close" => self.stuff_close(),
            "toggle" => self.stuff_toggle(),
            // library | contexts | notes | history | <id de contexto> | first-context
            "view" => {
                let v = match arg {
                    "library" => View::Library,
                    "contexts" => View::Contexts,
                    "notes" => View::Notes,
                    "history" => View::History,
                    "first-context" => match self.stuff.ctxs.first() {
                        Some(c) => View::Space(c.id.clone()),
                        None => View::Library,
                    },
                    id => View::Space(id.to_owned()),
                };
                self.stuff_open(Some(v));
            }
            "search" => {
                self.stuff.search_open = true;
                self.stuff.query = arg.to_owned();
                self.stuff.dirty = true;
            }
            // Guardar la pestaña n (o la activa).
            "save-tab" => {
                let i = arg.parse().unwrap_or(self.active);
                self.stuff_save_tab(i, None);
            }
            "tab-button" => {
                let i = arg.parse().unwrap_or(self.active);
                self.stuff_tab_button(i);
            }
            "details" => {
                let n: usize = arg.parse().unwrap_or(0);
                if let Some(id) = self.stuff.items.get(n).map(|i| i.id().to_owned()) {
                    self.stuff.details = Some(id);
                }
            }
            "select" => {
                let n: usize = arg.parse().unwrap_or(0);
                if let Some(id) = self.stuff.items.get(n).map(|i| i.id().to_owned()) {
                    self.stuff.selected.insert(id);
                    self.stuff.select_mode = true;
                }
            }
            // Acción de menú sobre el elemento n: "stuff.delete:0", "stuff.select:2"…
            "act" => {
                let (act, n) = arg.split_once(':').unwrap_or((arg, "0"));
                let n: usize = n.parse().unwrap_or(0);
                if let Some(id) = self.stuff.items.get(n).map(|i| i.id().to_owned()) {
                    self.stuff.menu_ids = vec![id];
                    let act: &'static str = match act {
                        "stuff.delete" => "stuff.delete",
                        "stuff.select" => "stuff.select",
                        "stuff.details" => "stuff.details",
                        "stuff.edit-title" => "stuff.edit-title",
                        "stuff.copy-url" => "stuff.copy-url",
                        _ => "stuff.unknown",
                    };
                    self.stuff_action(act, 0, ctx);
                }
            }
            "dump" => {
                self.stuff.reload();
                let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
                for i in &self.stuff.items {
                    let k = match i {
                        super::Item::Resource { card, .. } => format!("{:?}", card.kind),
                        super::Item::Space { .. } => "Context".into(),
                        super::Item::History { .. } => "History".into(),
                    };
                    *kinds.entry(k).or_default() += 1;
                }
                let saved: usize = (0..self.tabs.len()).filter(|&i| self.stuff_tab_saved(i)).count();
                let states: Vec<String> = self.tabs.iter().filter_map(|t| self.stuff_tab_state(t.id).map(|s| format!("{s:?}"))).collect();
                let line = format!(
                    "Mis cosas (prueba): abierto={} vista={} elementos={} tipos={:?} contextos={} seleccion={} detalles={} pestañas_guardadas={}/{} estados={:?} pila={}",
                    self.stuff.open,
                    match &self.stuff.view {
                        View::Space(_) => "contexto",
                        View::Library => "library",
                        View::Contexts => "contexts",
                        View::Notes => "notes",
                        View::History => "history",
                    },
                    self.stuff.items.len(),
                    kinds,
                    self.stuff.ctxs.len(),
                    self.stuff.selected.len(),
                    self.stuff.details.is_some(),
                    saved,
                    self.tabs.len(),
                    states,
                    self.stuff.stack.len()
                );
                self.mark(&line);
            }
            _ => self.mark(&format!("Mis cosas (prueba): orden desconocida {verb}")),
        }
        ctx.request_repaint();
    }
}
