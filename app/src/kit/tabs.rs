//! Interacción de pestañas con el kit: menús de clic derecho (pestaña y barra lateral), renombrar en la propia fila,
//! arrastrar para reordenar / fijar, y el tirador de ancho de la barra lateral. Aquí vive también `kit_show`, que
//! pinta todos los flotantes al final del fotograma.
use eframe::egui;
use egui::{pos2, vec2, Color32, Pos2, Rect};

use super::context_menu::{ContextMenu, Item, Outcome};
use super::{paint_shadows, tooltip};
use crate::shortcuts::Action;
use crate::theme::ui as uifont;
use crate::web::TabId;
use crate::App;

/// Edición del nombre de una pestaña en su fila (`customTitle` de Surf).
pub(crate) struct Rename {
    pub tab: TabId,
    pub text: String,
    focus: bool,
}

/// Arrastre de una pestaña (se rellena en el punto 4).

impl App {
    /// Abre un menú contextual: el teclado pasa a la ventana (estaba en la página) para que funcionen flechas y Escape.
    pub(crate) fn kit_open_menu(&mut self, menu: ContextMenu) {
        self.kit_take_focus();
        self.kit.tips.hide();
        self.kit.dropdown = None;
        self.kit.menu = Some(menu);
    }

    /// Abre un desplegable de otra pieza (bloc de notas). Sus acciones llegan a `kit_action`.
    pub(crate) fn kit_open_dropdown(&mut self, d: super::dropdown::Dropdown) {
        self.kit_take_focus();
        self.kit.tips.hide();
        self.kit.menu = None;
        self.kit.dropdown = Some(d);
    }

    fn kit_take_focus(&mut self) {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
        let Some(main) = self.main_hwnd else { return };
        if unsafe { GetFocus() } != main {
            if let Some(w) = self.active_web() {
                let _ = w.view.focus_parent();
                self.kit.refocus_web = true;
            }
        }
    }

    /// Devuelve el teclado a la página si se lo quitamos al abrir un flotante.
    fn kit_give_focus_back(&mut self) {
        if self.bar.is_some() {
            // La barra de comandos se queda con el teclado.
            self.kit.refocus_web = false;
            return;
        }
        if self.kit.rename.is_some() {
            // Se devolverá al terminar de renombrar.
            return;
        }
        if std::mem::take(&mut self.kit.refocus_web) {
            if let Some(w) = self.active_web() {
                w.focus();
            }
        }
    }

    /// La página ha recibido el foco (clic en la web): se cierran los menús y se da por terminada la edición.
    pub(crate) fn kit_web_focus(&mut self) {
        self.kit.refocus_web = false;
        self.kit.menu = None;
        self.kit.dropdown = None;
        self.kit_rename_commit();
    }

    /// Menú de clic derecho sobre una pestaña (spec 10: mismo orden y textos que Surf).
    pub(crate) fn kit_tab_menu(&mut self, i: usize, pos: Pos2) {
        if i >= self.tabs.len() {
            return;
        }
        // «Mover pestaña al contexto ▸»: «Crear contexto nuevo» y los demás contextos (`contexts/ui.rs`).
        let move_to = self.ctx_move_submenu();
        let Some(t) = self.tabs.get(i) else { return };
        let muted = self.life_muted(t.id);
        let mut items = vec![
            Item::action("tab.save", "ctx-save", crate::i18n::tr("Guardar")),
            Item::sep(),
            Item::action("tab.copy-url", "ctx-copy", crate::i18n::tr("Copiar URL")),
            Item::action("tab.chat", "ctx-chat", crate::i18n::tr("Abrir en el chat")),
            Item::sep(),
            move_to,
            Item::action("tab.pin", if t.pinned { "ctx-unpin" } else { "ctx-pin" }, if t.pinned { crate::i18n::tr("Desfijar") } else { crate::i18n::tr("Fijar") }),
            Item::action("tab.rename", "ctx-rename", crate::i18n::tr("Renombrar pestaña")).disabled(t.pinned),
            Item::action("tab.close", "ctx-close", crate::i18n::tr("Cerrar")).danger(),
        ];
        // Extra de la copia (Surf no tiene): silenciar, solo si la pestaña suena o ya está silenciada.
        if t.audible || muted {
            items.insert(items.len() - 1, Item::action("tab.mute", "settings-volume", if muted { crate::i18n::tr("Activar sonido") } else { crate::i18n::tr("Silenciar pestaña") }));
        }
        let menu = ContextMenu::new(pos, items).target(t.id);
        self.kit_open_menu(menu);
    }

    /// Desplegable del selector de contexto (captura 01g): ver `contexts/ui.rs`.
    #[allow(dead_code)]
    pub(crate) fn kit_context_dropdown(&mut self, anchor: Rect) {
        self.ctx_open_switcher(anchor);
    }

    /// Solo para el control de pruebas (`{"kitdemo":"dropdown"}`): un desplegable con las variantes que el selector
    /// de contexto no usa (iconos SVG, separador, fila de peligro, descripción, fila desactivada y pie de una fila).
    pub(crate) fn kit_demo(&mut self, what: &str) {
        use super::dropdown::{Dropdown, Entry, Footer, Glyph, Row};
        if what == "dropdown" {
            let rows = vec![
                Row::Entry(Entry::new("demo", Glyph::Icon("ctx-rename"), "Renombrar")),
                Row::Entry(Entry::new("demo", Glyph::Icon("ctx-copy"), "Duplicar").description("Crea una copia")),
                Row::Entry(Entry::new("demo", Glyph::None, "Sin icono").disabled(true)),
                Row::Separator,
                Row::Entry(Entry::new("demo", Glyph::Icon("ctx-trash"), "Eliminar").danger().arg(1)),
            ];
            let anchor = Rect::from_min_size(pos2(600.0, 10.0), vec2(24.0, 24.0));
            let d = Dropdown::new(anchor, rows).footer(Footer::Row(Entry::new("demo", Glyph::Icon("ctx-plus"), "Nueva nota"))).target(0);
            self.kit_take_focus();
            self.kit.menu = None;
            self.kit.dropdown = Some(d);
        }
    }

    /// Menú de clic derecho en una zona vacía de la barra lateral (volcado 10b).
    pub(crate) fn kit_sidebar_menu(&mut self, pos: Pos2) {
        let items = vec![
            Item::action("side.new-tab", "ctx-plus", crate::i18n::tr("Nueva pestaña")),
            Item::action("side.new-context", "ctx-new-context", crate::i18n::tr("Nuevo contexto")),
            Item::sep(),
            Item::action("side.hide", "ctx-sidebar", crate::i18n::tr("Ocultar barra lateral")),
            Item::action("side.orientation", "", crate::i18n::tr("Cambiar orientación de pestañas")),
            Item::sep(),
            Item::action("side.close-unpinned", "ctx-trash", crate::i18n::tr("Cerrar todas las pestañas no fijadas")).danger(),
        ];
        self.kit_open_menu(ContextMenu::new(pos, items));
    }

    /// Ejecuta la fila elegida de un menú. `target` = lo que guardó quien abrió el menú (id de pestaña).
    fn kit_action(&mut self, id: &str, _arg: u64, target: u64, ctx: &egui::Context) {
        if id.starts_with("ext.") {
            return self.ext_action(id, _arg);
        }
        // Contextos (selector, mover pestaña, nuevo contexto, orientación) y mininavegador.
        if self.ctx_action(id, _arg, target, ctx) || self.mini_action(id, _arg) {
            return;
        }
        let tab = self.tab_index(target);
        match (id, tab) {
            ("tab.copy-url", Some(i)) => {
                let url = self.tabs[i].url.clone();
                super::clipboard_set_text(self.main_hwnd, &url);
                ctx.copy_text(url);
            }
            ("tab.pin", Some(i)) => self.kit_set_pinned(i, !self.tabs[i].pinned, None),
            ("tab.rename", Some(i)) => {
                let text = self.tabs[i].label().to_owned();
                self.kit.rename = Some(Rename { tab: target, text, focus: true });
            }
            ("tab.close", Some(i)) => self.close_tab(i),
            ("tab.mute", Some(i)) => self.life_toggle_mute(i),
            ("side.new-tab", _) => self.open_bar(true, String::new()),
            ("side.hide", _) => self.act(Action::ToggleSidebar, ctx),
            ("side.close-unpinned", _) => {
                // Las del contexto activo (las que se ven).
                let ids: Vec<TabId> = (0..self.tabs.len()).filter(|&i| !self.tabs[i].pinned && self.ctx_visible(i)).map(|i| self.tabs[i].id).collect();
                for id in ids {
                    if let Some(i) = self.tab_index(id) {
                        self.close_tab(i);
                    }
                }
            }
            // TODO(kit): pendientes de las partes de Surf que aún no existen en la copia.
            ("tab.save", Some(i)) => self.stuff_save_tab(i, None),
            ("tab.chat", _) => self.mark("TODO menú: Abrir pestaña en el chat"),
            ("demo", _) => {}
            // Menú de clic derecho de la página y de los avisos de descarga: ver `plumb/app.rs`.
            (s, _) if s.starts_with("page.") || s.starts_with("dl.") => self.plumb_menu_action(s, _arg, target, ctx),
            // Menús y desplegables de Mis cosas (`stuff.*`): ver `stuff/ui.rs`.
            (s, _) if s.starts_with("stuff.") => self.stuff_action(s, _arg, ctx),
            (s, _) if s.starts_with("chat.") => self.chat_action(s, _arg, ctx),
            // Menús del bloc de notas (`note.*`): ver `notes/app.rs`.
            _ => self.notes_action(id, _arg, ctx),
        }
    }

    /// Fija o desfija la pestaña `i`. Como en Surf, cambia de lista y entra en la posición `at` de la lista de
    /// destino (contada entre las de su clase) o al final.
    pub(crate) fn kit_set_pinned(&mut self, i: usize, pinned: bool, at: Option<usize>) {
        if i >= self.tabs.len() {
            return;
        }
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        let mut t = self.tabs.remove(i);
        t.pinned = pinned;
        // Fijar quita el contexto; desfijar la mete en el activo (`pinTab` / `unpinTab`; ver `contexts/`).
        t.scope = None;
        // Índice real en `tabs` de la posición `at` dentro de las pestañas de la misma clase que se ven.
        let active_scope = self.scopes.active.clone();
        let same: Vec<usize> = (0..self.tabs.len()).filter(|&k| self.tabs[k].pinned == pinned && (pinned || self.tabs[k].scope == active_scope)).collect();
        let dst = match at {
            Some(n) if n < same.len() => same[n],
            _ => same.last().map(|k| k + 1).unwrap_or(if pinned { 0 } else { self.tabs.len() }),
        };
        self.tabs.insert(dst.min(self.tabs.len()), t);
        self.ctx_fixup();
        if let Some(a) = active_id.and_then(|id| self.tab_index(id)) {
            self.active = a;
        }
        self.placed = None;
        self.touch_session();
    }

    /// Guarda el nombre editado (Intro o perder el foco). Vacío = vuelve el título de la página.
    pub(crate) fn kit_rename_commit(&mut self) {
        if let Some(r) = self.kit.rename.take() {
            if let Some(i) = self.tab_index(r.tab) {
                let same_as_title = r.text == self.tabs[i].title;
                self.tabs[i].custom_title = if same_as_title { String::new() } else { r.text };
                self.touch_session();
            }
        }
    }

    /// Campo de texto del nombre en la fila de la pestaña `i` (como el `<input>` de Surf: sin fondo ni borde, misma
    /// fuente y color, 1.75 px de relleno lateral, todo seleccionado al abrir). Devuelve `true` si la fila está en
    /// edición y ya está pintada.
    pub(crate) fn kit_rename_ui(&mut self, ui: &mut egui::Ui, i: usize, rect: Rect) -> bool {
        let id = self.tabs[i].id;
        let fg = self.tk.tab_fg;
        let Some(r) = self.kit.rename.as_mut().filter(|r| r.tab == id) else { return false };
        let ir = rect.shrink2(vec2(1.75, 0.0));
        let (mut commit, mut cancel) = (false, false);
        {
            let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(ir));
            ui.set_clip_rect(rect);
            let v = &mut ui.style_mut().visuals;
            v.override_text_color = Some(fg);
            v.weak_text_color = Some(fg.gamma_multiply(0.5));
            v.selection.bg_fill = Color32::from_rgba_unmultiplied(0, 120, 215, 110);
            v.selection.stroke = egui::Stroke::new(1.0, fg);
            let te = egui::TextEdit::singleline(&mut r.text)
                .hint_text(egui::RichText::new("Enter tab name").color(fg.gamma_multiply(0.5)).font(uifont(14.0, 420)))
                .font(uifont(14.0, 420))
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(ir.width());
            let resp = ui.put(ir, te);
            if r.focus {
                r.focus = false;
                resp.request_focus();
                if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), resp.id) {
                    let n = r.text.chars().count();
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
                    st.store(ui.ctx(), resp.id);
                }
            } else if resp.lost_focus() {
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                } else {
                    commit = true;
                }
            }
        }
        if cancel {
            self.kit.rename = None;
            self.kit_give_focus_back();
        } else if commit {
            self.kit_rename_commit();
            self.kit_give_focus_back();
        }
        true
    }

    /// Eventos de ratón de una pestaña de la barra lateral (fila o celda fijada): clic derecho → menú.
    pub(crate) fn kit_tab_events(&mut self, ui: &egui::Ui, i: usize, _r: Rect, resp: &egui::Response) {
        self.kit_tab_drag_events(ui, i, _r, resp);
        if resp.secondary_clicked() {
            let pos = resp.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.latest_pos())).unwrap_or(resp.rect.center());
            self.kit_tab_menu(i, pos);
        }
    }

    /// Pinta los flotantes del kit (tooltips, menús…) y deja sus huecos en `self.overlays`. Llamar al final del
    /// fotograma, después de la barra de comandos. `web` = caja de la página.
    pub(crate) fn kit_show(&mut self, ctx: &egui::Context, full: Rect, web: Rect) {
        let mut out = std::mem::take(&mut self.kit.out);
        let dismiss = std::mem::take(&mut self.kit.dismiss);
        let dark = self.tk.dark;

        // Tooltips: el de botón toma `--contrast-color` cuando el color sale del fondo de escritorio (`.custom`).
        let fg = if self.wall.is_some() {
            self.tk.tab_fg
        } else if dark {
            Color32::from_rgb(229, 231, 235)
        } else {
            Color32::from_rgb(31, 41, 55)
        };
        if self.kit.modal_open() {
            self.kit.tips.hide();
        }
        self.kit.tips.show(ctx, full, dark, fg, &mut out);

        if let Some(mut m) = self.kit.menu.take() {
            match m.show(ctx, full, &mut self.icons, dark, dismiss, &mut out) {
                Outcome::None => self.kit.menu = Some(m),
                Outcome::Close => self.kit_give_focus_back(),
                Outcome::Pick(id, arg) => {
                    self.kit_action(id, arg, m.target, ctx);
                    self.kit_give_focus_back();
                }
            }
            ctx.request_repaint();
        }
        if let Some(mut d) = self.kit.dropdown.take() {
            match d.show(ctx, full, &mut self.icons, dark, dismiss, &mut out) {
                Outcome::None => self.kit.dropdown = Some(d),
                Outcome::Close => self.kit_give_focus_back(),
                Outcome::Pick(id, arg) => {
                    self.kit_action(id, arg, d.target, ctx);
                    self.kit_give_focus_back();
                }
            }
            ctx.request_repaint();
        }

        self.kit_drag_update(ctx, &mut out);
        let scheme = self.wall.as_ref().map(|w| if dark { w.dark } else { w.light });
        self.kit.toasts.show(ctx, full, &mut self.icons, dark, scheme, &mut out);
        if let Some((_, data)) = self.kit.toasts.take_action() {
            self.ctx_toast_action(data);
        }

        // Sombras: en la capa de fondo y solo sobre la botonera (encima de la página no se puede pintar translúcido).
        let chrome = [
            Rect::from_min_max(full.left_top(), pos2(web.left(), full.bottom())),
            Rect::from_min_max(pos2(web.left(), full.top()), pos2(full.right(), web.top())),
        ];
        let clips: Vec<Rect> = chrome.into_iter().filter(|r| r.is_positive()).collect();
        paint_shadows(&ctx.layer_painter(egui::LayerId::background()), &out.shadows, &clips);
        // Encima de la página: ventana superpuesta con sombra y bordes suavizados (ver render/shadow.rs).
        crate::render::shadow::add(&out.shadows, &out.edges, &clips);
        out.edges.clear();
        self.overlays.append(&mut out.overlays);
        self.kit.modal = std::mem::take(&mut out.modal);
        out.shadows.clear();
        self.kit.out = out;
        let _ = tooltip::Kind::Button;
    }
}
