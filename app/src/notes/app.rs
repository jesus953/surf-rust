//! Enganche del bloc de notas con `App`: abrir y cerrar el panel, elegir nota, pintar el panel y su cabecera,
//! colocar el editor, atender sus eventos (guardado, teclas, enlaces) y los menús. `main.rs` solo llama a
//! `notes_frame`, `notes_panel`, `notes_overlays`, `notes_place`, `notes_closing` y `notes_exit`.
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{pos2, vec2, Color32, Rect, Sense, Stroke};
use raw_window_handle::HasWindowHandle;

use super::editor::{EditorEvent, EditorHost, Slot};
use super::{data, AskRequest, Exit, Pending, TitleEdit, ANIM, CLOSE_W, GAP, HEADER_H, MAX_W, MIN_W, RADIUS, TOP, UNTITLED};
use crate::kit::dropdown::{Dropdown, Entry, Footer, Glyph, Row};
use crate::kit::tooltip::Kind as Tip;
use crate::shapes::squircle;
use crate::shortcuts;
use crate::theme::{ui as uifont, TOPBAR_H};
use crate::App;

/// `target` de los desplegables del bloc de notas (para reconocer el selector abierto).
const SWITCHER: u64 = 0x6e6f_7461_0001;
const DOTS: u64 = 0x6e6f_7461_0002;
pub(crate) const DOTS_FULL: u64 = 0x6e6f_7461_0003;
/// Notas que enseña el selector (como Surf).
const SWITCHER_MAX: usize = 50;

/// Colores del panel según el tema (spec 06, 11 y 12).
pub(crate) struct Look {
    /// Fondo de la cabecera y del cuerpo (`None` = cristal: se pinta la textura).
    pub header_bg: Option<Color32>,
    pub body_bg: Option<Color32>,
    pub text: Color32,
    pub icon: Color32,
    pub line: Color32,
    pub chip_hover: Color32,
    pub chip_idle: Color32,
    pub placeholder: Color32,
    pub switch_hover: Color32,
}

impl App {
    pub(crate) fn notes_look(&self) -> Look {
        let tk = &self.tk;
        let ph = Color32::from_rgb(156, 163, 175);
        if tk.glass {
            Look { header_bg: None, body_bg: None, text: tk.fg, icon: tk.fg, line: tk.line, chip_hover: tk.g_bg2, chip_idle: tk.g_bg, placeholder: tk.fg.gamma_multiply(0.5), switch_hover: tk.g_bg2 }
        } else if tk.dark {
            Look {
                header_bg: Some(Color32::from_rgb(17, 24, 39)),
                body_bg: Some(Color32::from_rgb(24, 24, 24)),
                text: Color32::from_rgb(243, 244, 246),
                icon: tk.tab_fg,
                line: Color32::from_rgb(55, 65, 81),
                chip_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 38),
                chip_idle: Color32::from_rgba_unmultiplied(255, 255, 255, 31),
                placeholder: ph,
                switch_hover: Color32::from_rgb(31, 41, 55),
            }
        } else {
            Look {
                header_bg: Some(Color32::WHITE),
                body_bg: Some(Color32::WHITE),
                text: Color32::from_rgb(17, 24, 39),
                icon: tk.tab_fg,
                line: Color32::from_rgb(224, 242, 254),
                chip_hover: Color32::from_black_alpha(13),
                chip_idle: Color32::TRANSPARENT,
                placeholder: ph,
                switch_hover: Color32::from_rgb(186, 230, 253),
            }
        }
    }

    fn notes_theme(&self) -> &'static str {
        super::editor::theme_name(self.settings.theme_preset, self.settings.dark)
    }

    /// Variables de color que Surf saca del fondo de escritorio, para `surfEditor.setCssVars`.
    fn notes_vars(&self) -> String {
        let Some(w) = &self.wall else { return String::new() };
        let sc = if self.settings.dark { w.dark } else { w.light };
        let c = sc.contrast;
        serde_json::json!({
            "--base-color-hue": format!("{}", sc.h),
            "--base-color-saturation": format!("{}", sc.s),
            "--base-color-lightness": format!("{}", sc.l),
            "--base-color": format!("hsl({}, {}%, {}%)", sc.h, sc.s, sc.l),
            "--contrast-color": format!("rgb({}, {}, {})", c.r(), c.g(), c.b()),
        })
        .to_string()
    }

    /// El teclado vuelve a la ventana principal (estaba en un webview): hace falta para escribir en la interfaz.
    pub(crate) fn notes_focus_main(&mut self) -> Option<Slot> {
        use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
        let had = [Slot::Side, Slot::Full].into_iter().find(|s| self.notes.host(*s).is_some_and(|h| h.focused));
        if let Some(main) = self.main_hwnd {
            unsafe {
                let _ = SetFocus(Some(main));
            }
        }
        had
    }

    // ------------------------------------------------------------------ abrir, cerrar y elegir nota

    /// Ctrl+E, botón «Preguntar»/«Cerrar chat» y botón de cerrar del panel.
    pub(crate) fn notes_toggle(&mut self) {
        if self.notes.open {
            self.notes_close();
        } else {
            self.notes_open(true);
        }
    }

    /// El usuario vuelve a abrir las notas: un fallo anterior no cuenta, se prueba otra vez.
    pub(crate) fn notes_retry(&mut self) {
        self.notes.data_error = None;
        self.notes.host_fail = None;
    }

    /// Se cayó el motor web entero: los editores se vuelven a crear.
    pub(crate) fn notes_engine_lost(&mut self) {
        self.notes.side = None;
        self.notes.full = None;
        self.notes_retry();
    }

    pub(crate) fn notes_open(&mut self, focus: bool) {
        self.notes.open = true;
        self.notes_retry();
        if self.notes.ensure_data() {
            self.notes_ensure_active();
        }
        if focus {
            match self.notes.side.as_mut() {
                Some(h) => h.focus_editor(),
                None => self.notes.focus_pending = true,
            }
        }
        self.placed = None;
        self.notes.persist();
    }

    pub(crate) fn notes_close(&mut self) {
        if !self.notes.open {
            return;
        }
        self.notes_title_commit();
        self.notes.open = false;
        self.notes.resize = None;
        let had_focus = self.notes.side.as_ref().is_some_and(|h| h.focused);
        if let Some(h) = &self.notes.side {
            h.flush();
        }
        if self.kit.dropdown.as_ref().is_some_and(|d| d.target == SWITCHER || d.target == DOTS) {
            self.kit.dropdown = None;
        }
        if had_focus {
            // El teclado vuelve a la página (o a la ventana si no hay página a la vista).
            match self.active_web() {
                Some(w) if !self.desk.visible() => w.focus(),
                _ => {
                    self.notes_focus_main();
                }
            }
        }
        self.placed = None;
        self.notes.persist();
    }

    /// Garantiza que el panel tiene una nota: la última activa si sigue existiendo; si no, una nueva vacía
    /// (Surf: `activeNoteId` o `createNote("")`). La vacía se borra sola al cambiar de nota si no se escribe en ella.
    fn notes_ensure_active(&mut self) {
        let Some(d) = self.notes.data.as_ref() else { return };
        let keep = self.notes.active.as_deref().and_then(|id| d.get(id));
        let pick = match keep {
            Some(n) => Some(n),
            None => match d.create("") {
                Ok(n) => Some(n),
                Err(e) => {
                    self.notes.data_error = Some(format!("No se pudo crear una nota: {e}"));
                    None
                }
            },
        };
        match pick {
            Some(n) => {
                let changed = self.notes.active.as_deref() != Some(n.id.as_str());
                self.notes.active = Some(n.id.clone());
                self.notes.title = n.title;
                if changed || self.notes.side.as_ref().is_some_and(|h| h.note.as_deref() != Some(n.id.as_str())) {
                    self.notes_load(Slot::Side);
                }
            }
            None => self.notes.active = None,
        }
    }

    /// Carga en un editor la nota que le toca (panel: la activa). Si la nota no se puede leer no se carga nada.
    pub(crate) fn notes_load(&mut self, slot: Slot) {
        let id = match slot {
            Slot::Side => self.notes.active.clone(),
            Slot::Full => self.notes_full_note(),
        };
        let html = id.as_deref().and_then(|id| self.notes.data.as_ref()?.read(id));
        let Some(h) = self.notes.host(slot) else { return };
        match (id, html) {
            (Some(id), Some(html)) => h.load(&id, &html),
            _ => h.clear(),
        }
    }

    /// Cambia la nota del panel. La anterior se borra más tarde si quedó vacía y sin título (como Surf).
    pub(crate) fn notes_switch(&mut self, id: &str) {
        if !self.notes.ensure_data() {
            return;
        }
        self.notes_title_commit();
        let Some(n) = self.notes.data.as_ref().and_then(|d| d.get(id)) else {
            self.kit.toasts.error("No se ha encontrado la nota");
            return;
        };
        let prev = self.notes.active.replace(n.id.clone());
        self.notes.title = n.title;
        self.notes_load(Slot::Side);
        if let Some(p) = prev.filter(|p| p != id) {
            // Nunca se comprueba al momento: el editor puede tener todavía un cambio de esa nota en camino.
            self.notes.drop_if_empty.push((p, Instant::now() + Duration::from_millis(2500)));
        }
        self.notes.persist();
    }

    /// Nota nueva en el panel (botón de la cabecera y «Crear nota» del selector). Como en Surf, la que se deja atrás
    /// se borra si estaba vacía y sin título.
    pub(crate) fn notes_new(&mut self, toast: bool) -> Option<String> {
        if !self.notes.ensure_data() {
            self.kit.toasts.error("No se han podido abrir las notas");
            return None;
        }
        match self.notes.data.as_ref().map(|d| d.create("")) {
            Some(Ok(n)) => {
                let id = n.id.clone();
                self.notes.open = true;
                self.notes_switch(&id);
                match self.notes.side.as_mut() {
                    Some(h) => h.focus_editor(),
                    None => self.notes.focus_pending = true,
                }
                self.placed = None;
                if toast {
                    // «Note cleared!» en Surf (su traducción: «¡Nota borrada!»).
                    self.kit.toasts.success("¡Nota borrada!");
                }
                Some(id)
            }
            Some(Err(e)) => {
                self.mark(&format!("notas: no se pudo crear la nota: {e}"));
                self.kit.toasts.error("No se ha podido crear la nota");
                None
            }
            None => None,
        }
    }

    /// Termina la edición del título de la cabecera, guardando lo escrito.
    pub(crate) fn notes_title_commit(&mut self) {
        let Some(ed) = self.notes.title_edit.take() else { return };
        self.notes_title_apply(ed.slot, &ed.text);
    }

    /// Guarda ya el título escrito en la nota a pantalla completa (en la nota en la que se escribió).
    pub(crate) fn notes_full_title_commit(&mut self) {
        if self.notes.full_title_dirty.take().is_some() {
            let (id, text) = (self.notes.full_title.0.clone(), self.notes.full_title.1.clone());
            self.notes_title_save(&id, &text);
        }
    }

    /// Guarda el título de la nota de un editor. Como Surf: un título vacío no se guarda, y «New Note» en una nota
    /// sin nombre tampoco (es el texto que enseña el campo, no un título).
    pub(crate) fn notes_title_apply(&mut self, slot: Slot, text: &str) {
        let id = match slot {
            Slot::Side => self.notes.active.clone(),
            Slot::Full => self.notes_full_note(),
        };
        if let Some(id) = id {
            self.notes_title_save(&id, text);
        }
    }

    fn notes_title_save(&mut self, id: &str, text: &str) {
        let id = id.to_owned();
        let Some(d) = self.notes.data.as_ref() else { return };
        let text = text.trim();
        let current = d.get(&id).map(|n| n.title).unwrap_or_default();
        if text.is_empty() || text == current || (current.is_empty() && (text == UNTITLED || text == crate::i18n::en(UNTITLED))) {
            return;
        }
        match d.rename(&id, text) {
            Ok(()) => {
                if self.notes.active.as_deref() == Some(id.as_str()) {
                    self.notes.title = text.to_owned();
                }
                self.notes.renames += 1;
                self.notes_sync_tab_titles();
            }
            Err(e) => {
                self.mark(&format!("notas: no se pudo renombrar: {e}"));
                self.kit.toasts.error("No se ha podido cambiar el título");
            }
        }
    }

    /// Borra una nota (ya confirmada). Si era la del panel, pasa a la más reciente o a una nueva.
    pub(crate) fn notes_delete(&mut self, id: &str) {
        let Some(d) = self.notes.data.as_mut() else { return };
        // Los editores dejan de hablar de ella antes de borrarla.
        for slot in [Slot::Side, Slot::Full] {
            if let Some(h) = match slot {
                Slot::Side => self.notes.side.as_mut(),
                Slot::Full => self.notes.full.as_mut(),
            } {
                if h.note.as_deref() == Some(id) {
                    h.clear();
                }
            }
        }
        match d.delete(id) {
            Ok(()) => {
                self.kit.toasts.success("¡Nota eliminada!");
                // Sus pestañas se cierran.
                let tabs: Vec<_> = self.tabs.iter().filter(|t| super::note_of_url(&t.url) == Some(id)).map(|t| t.id).collect();
                for tid in tabs {
                    if let Some(i) = self.tab_index(tid) {
                        self.close_tab(i);
                    }
                }
                self.closed.retain(|t| super::note_of_url(&t.url) != Some(id));
                if self.notes.active.as_deref() == Some(id) {
                    self.notes.active = None;
                    self.notes.title.clear();
                    self.notes_ensure_active();
                }
                self.notes.persist();
            }
            Err(e) => {
                self.mark(&format!("notas: no se pudo borrar: {e}"));
                self.kit.toasts.error("No se ha podido borrar la nota");
                self.notes_load(Slot::Side);
                self.notes_load(Slot::Full);
            }
        }
    }

    // ------------------------------------------------------------------ eventos del editor

    /// Una vez por fotograma, antes de pintar: eventos de los editores y tareas pendientes.
    pub(crate) fn notes_frame(&mut self, ctx: &egui::Context) {
        self.notes.panel = None;
        self.notes.side_body = None;
        self.notes.full_body = None;
        self.notes.chat.begin_frame();
        self.notes_poll_pdf(ctx);
        loop {
            let msg = self.notes.inbox.borrow_mut().pop_front();
            let Some((slot, body)) = msg else { break };
            match super::editor::parse_event(&body) {
                Some(ev) => self.notes_event(slot, ev, ctx),
                None => self.mark(&format!("notas: mensaje del editor sin interpretar ({} bytes)", body.len())),
            }
        }
        // Notas abandonadas que quedaron vacías: se borran cuando ya no puede llegar ningún cambio suyo.
        let now = Instant::now();
        if self.notes.drop_if_empty.iter().any(|(_, t)| *t <= now) {
            let due: Vec<String> = self.notes.drop_if_empty.iter().filter(|(_, t)| *t <= now).map(|(id, _)| id.clone()).collect();
            self.notes.drop_if_empty.retain(|(_, t)| *t > now);
            for id in due {
                let in_use = self.notes.active.as_deref() == Some(id.as_str())
                    || self.tabs.iter().any(|t| super::note_of_url(&t.url) == Some(id.as_str()))
                    || [&self.notes.side, &self.notes.full].into_iter().flatten().any(|h| h.note.as_deref() == Some(id.as_str()));
                if !in_use {
                    if let Some(d) = self.notes.data.as_ref() {
                        if d.delete_if_empty(&id) {
                            self.mark("notas: nota vacía abandonada, borrada");
                        }
                    }
                }
            }
        } else if let Some((_, t)) = self.notes.drop_if_empty.first() {
            ctx.request_repaint_after(t.saturating_duration_since(now) + Duration::from_millis(20));
        }
        // El de la nota a pantalla completa, igual; y al momento si ya no está a la vista (otra pestaña, escritorio).
        if let Some(t) = self.notes.full_title_dirty {
            if t.elapsed() >= Duration::from_millis(500) || self.notes_full_note().as_deref() != Some(self.notes.full_title.0.as_str()) {
                self.notes_full_title_commit();
            } else {
                ctx.request_repaint_after(Duration::from_millis(120));
            }
        }
        // Título de la cabecera: Surf lo guarda 500 ms después de la última tecla.
        if let Some(ed) = self.notes.title_edit.as_mut() {
            match ed.dirty {
                Some(t) if t.elapsed() >= Duration::from_millis(500) => {
                    ed.dirty = None;
                    let (slot, text) = (ed.slot, ed.text.clone());
                    self.notes_title_apply(slot, &text);
                }
                Some(_) => ctx.request_repaint_after(Duration::from_millis(120)),
                None => {}
            }
        }
        // El teclado vuelve al editor cuando se cierra el menú o el diálogo que se lo quitó.
        if self.notes.refocus.is_some() && !self.kit.modal_open() && self.notes.confirm.is_none() && self.notes.title_edit.is_none() && self.bar.is_none() {
            if let Some(slot) = self.notes.refocus.take() {
                let visible = slot == Slot::Full || self.notes.open;
                if let Some(h) = self.notes.host(slot).filter(|_| visible) {
                    h.focus_editor();
                }
            }
        }
        self.notes_exit_poll(ctx);
    }

    fn notes_event(&mut self, slot: Slot, ev: EditorEvent, ctx: &egui::Context) {
        match ev {
            EditorEvent::Ready => {
                self.notes.chat.editor_reloaded(slot);
                let (theme, vars) = (self.notes_theme(), self.notes_vars());
                let focus = slot == Slot::Side && std::mem::take(&mut self.notes.focus_pending);
                if let Some(h) = self.notes.host(slot) {
                    h.set_css_vars(&vars);
                    h.set_theme(theme);
                    h.want_focus |= focus;
                    let reload = h.ready;
                    h.on_ready();
                    if reload {
                        // La página se recargó sola: se vuelve a cargar la nota desde el disco.
                        self.notes_load(slot);
                    }
                }
                self.mark(&format!("notas: editor {slot:?} listo"));
            }
            EditorEvent::Change { note, html } => self.notes_save(slot, &note, &html),
            EditorEvent::Focus => {
                if let Some(h) = self.notes.host(slot) {
                    h.focused = true;
                }
                self.notes.refocus = None;
                // Como un clic en una página: se cierran los menús de la interfaz y termina la edición del título.
                self.kit_web_focus();
                self.notes_title_commit();
                // Los campos de la interfaz sueltan el teclado (lo tiene la vista web).
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
                self.notes.confirm = None;
                ctx.request_repaint();
            }
            EditorEvent::Blur => {
                if let Some(h) = self.notes.host(slot) {
                    h.focused = false;
                }
            }
            EditorEvent::OpenLink { url, background, action, resource } => self.notes_open_link(&url, background, &action, resource.as_deref()),
            EditorEvent::Height(_) => {}
            EditorEvent::BgDone(key) => {
                if let Some(h) = self.notes.host(slot).filter(|h| h.glass_key != 0 && h.glass_key.to_string() == key) {
                    h.bg_at.get_or_insert_with(Instant::now);
                }
            }
            EditorEvent::Key(k) => self.notes_key(slot, &k, ctx),
            EditorEvent::ChatAnchor { .. } => {
                if let Some(h) = self.notes.host(slot) {
                    h.anchor = Some(ev);
                }
            }
            EditorEvent::Ask { note, query, selection, first_line } => self.notes_ask(AskRequest { note, slot, query, selection, first_line, from_input: false }),
            EditorEvent::Suggestions { .. } => self.mark("notas: sugerencias de la IA pedidas (pendiente de la pieza de IA)"),
            EditorEvent::SlashCommand(id) => self.mark(&format!("notas: orden «/{id}» (pendiente)")),
            EditorEvent::NodeClick { node, data } if node == "citation" => self.chat_citation_click(&data),
            EditorEvent::NodeClick { node, .. } => self.mark(&format!("notas: clic en un nodo «{node}» (pendiente)")),
            EditorEvent::Unknown(t) => self.mark(&format!("notas: evento «{t}» sin atender")),
        }
    }

    /// Guarda un cambio del editor. Solo se escribe en la nota que dice el evento.
    fn notes_save(&mut self, slot: Slot, note: &str, html: &str) {
        if let Some(h) = self.notes.host(slot) {
            if h.note.as_deref() == Some(note) {
                h.known_html = html.to_owned();
            }
        }
        let Some(d) = self.notes.data.as_mut() else { return };
        let res = if d.get(note).is_some() {
            d.save(note, html)
        } else if !data::html_is_empty(html) {
            // La nota ya no existe (se borró mientras el cambio venía de camino): el texto no se tira.
            d.create("Nota recuperada").and_then(|n| d.save(&n.id, html))
        } else {
            Ok(false)
        };
        match res {
            Ok(true) => {
                self.notes.saves += 1;
                self.notes.last_save = Some(Instant::now());
                self.notes.save_error_shown = false;
                // El otro editor enseña la misma nota: se pone al día si no se está escribiendo en él.
                let other = if slot == Slot::Side { Slot::Full } else { Slot::Side };
                if let Some(o) = self.notes.host(other) {
                    if o.note.as_deref() == Some(note) && o.known_html != html && !o.focused {
                        o.refresh(html);
                    }
                }
            }
            Ok(false) => {}
            Err(e) => {
                self.mark(&format!("notas: ERROR al guardar: {e}"));
                if !std::mem::replace(&mut self.notes.save_error_shown, true) {
                    self.kit.toasts.error("No se ha podido guardar la nota");
                }
            }
        }
    }

    /// Teclas de la aplicación pulsadas dentro del editor.
    fn notes_key(&mut self, _slot: Slot, key: &str, ctx: &egui::Context) {
        let (mut ctrl, mut shift, mut alt, mut name) = (false, false, false, "");
        for part in key.split('+') {
            match part {
                "ctrl" => ctrl = true,
                "shift" => shift = true,
                "alt" => alt = true,
                k => name = k,
            }
        }
        let vk = match name {
            "tab" => 0x09,
            "f11" => 0x7A,
            k if k.len() == 1 => k.to_ascii_uppercase().as_bytes()[0] as u32,
            // Escape y los aceleradores del navegador (F5, Ctrl+R…) no hacen nada dentro de una nota.
            _ => return,
        };
        if let Some(a) = shortcuts::action(vk, ctrl, shift, alt) {
            if a != shortcuts::Action::Escape {
                self.act(a, ctx);
            }
        }
    }

    /// Clic en un enlace de la nota: pestaña nueva (Ctrl+clic: en segundo plano).
    fn notes_open_link(&mut self, url: &str, background: bool, action: &str, resource: Option<&str>) {
        if let Some(id) = resource {
            // Enlace a un recurso de Surf: si es una nota se abre como pestaña; lo demás queda para «Mis cosas».
            if self.notes.data.as_ref().is_some_and(|d| d.get(id).is_some()) {
                self.notes_open_tab(id, !background);
            } else {
                self.mark("notas: enlace a un recurso (pendiente del visor de recursos)");
            }
            return;
        }
        let ok = ["http://", "https://", "file://", "about:"].iter().any(|p| url.starts_with(p));
        if !ok {
            self.mark("notas: enlace con un esquema que no se abre");
            return;
        }
        match action {
            // Mayús+clic (mininavegador) y Alt+clic (detalles) aún no existen: se abre como pestaña.
            "preview" | "details" => self.new_tab(url, true),
            _ => self.new_tab(url, !background),
        }
    }

    /// GANCHO DE IA. Aquí llega cada pregunta hecha desde una nota: Intro en la primera línea, Ctrl+Intro, «/» →
    /// «Ask Surf» o el campo de chat flotante. La pieza de IA debe sustituir el cuerpo: generar la respuesta y
    /// escribirla en la nota con `EditorHost::insert_html` (bloque `<generation>`/`<output>` de Surf).
    pub(crate) fn notes_ask(&mut self, req: AskRequest) {
        self.mark(&format!("notas: pregunta a la IA ({} caracteres, primera línea: {}, campo: {})", req.query.chars().count(), req.first_line, req.from_input));
        self.notes.asked.push(req.clone());
        // Pieza de IA: `chat/app.rs`.
        self.chat_ask(req);
    }

    // ------------------------------------------------------------------ panel

    /// Avance de la entrada/salida (0 = cerrado, 1 = abierto): .35 s `cubic-bezier(.19, 1, .22, 1)`.
    fn notes_anim(&self, ctx: &egui::Context) -> f32 {
        let t = ctx.animate_bool_with_time_and_easing(egui::Id::unique("surf-notes-open"), self.notes.open, ANIM, |t| crate::kit::bezier(0.19, 1.0, 0.22, 1.0, t));
        t.clamp(0.0, 1.0)
    }

    /// Tema y colores del fondo de escritorio al día en un editor.
    pub(crate) fn notes_sync_theme(&mut self, slot: Slot) {
        let theme = self.notes_theme();
        let vars = self.notes_vars();
        if let Some(h) = self.notes.host(slot) {
            h.set_theme(theme);
            if !vars.is_empty() {
                h.set_css_vars(&vars);
            }
        }
    }

    /// Pinta el panel derecho y devuelve la caja que le queda a la página. `web` = zona de la página sin el panel.
    pub(crate) fn notes_panel(&mut self, ui: &mut egui::Ui, full: Rect, web: Rect, ctx: &egui::Context, parent: &impl HasWindowHandle) -> Rect {
        let t = self.notes_anim(ctx);
        if t <= 0.0 {
            return web;
        }
        if self.notes.data.is_none() && self.notes.data_error.is_none() {
            // Panel abierto desde la sesión anterior: los datos se abren al pintarlo por primera vez.
            if self.notes.ensure_data() {
                self.notes_ensure_active();
            }
        }
        let w = self.notes.width.min(full.width() - self.kit.side_w - 200.0).max(240.0);
        let top = full.top() + if self.settings.collapsible_topbar { 0.0 } else { TOP.min(TOPBAR_H) };
        // Entra deslizándose desde la derecha; la página se estrecha a la vez.
        let shift = (w + GAP) * (1.0 - t);
        let panel = Rect::from_min_max(pos2(full.right() - w + shift, top), pos2(full.right() + shift, full.bottom()));
        let page = Rect::from_min_max(web.min, pos2((panel.left() - GAP).min(web.right()), web.bottom()));
        let look = self.notes_look();
        let p = ui.painter().with_clip_rect(panel.intersect(full));

        // Fondo: blanco / gris 900 con las esquinas izquierdas redondeadas, o el cristal del tema.
        let rounding = egui::CornerRadius { nw: RADIUS.round() as u8, sw: RADIUS.round() as u8, ne: 0, se: 0 };
        let header = Rect::from_min_size(panel.min, vec2(panel.width(), HEADER_H));
        let body = Rect::from_min_max(pos2(panel.left(), header.bottom()), panel.max);
        match (look.header_bg, look.body_bg) {
            (Some(h), Some(b)) => {
                p.rect_filled(panel, rounding, b);
                p.rect_filled(header, egui::CornerRadius { nw: rounding.nw, ..Default::default() }, h);
            }
            _ => self.notes_paint_glass(&p, full, panel, rounding, false),
        }
        // Que nada de debajo (escritorio) reciba los clics del panel.
        ui.interact(panel, ui.scope_id().with("notes-bg"), Sense::click());

        self.notes_header(ui, &p, header, &look);

        // Cuerpo: el editor (vista web encima de egui) o el aviso de que no hay datos.
        if let Some(err) = self.notes.data_error.clone() {
            let c = look.text.gamma_multiply(0.6);
            p.text(pos2(body.center().x, body.top() + 120.0), egui::Align2::CENTER_CENTER, "No se han podido abrir las notas", crate::theme::inter(16.0, 500), look.text);
            let g = crate::kit::text(ctx, &err, crate::theme::inter(13.0, 400), c, 0.0, Some(body.width() - 64.0));
            p.galley(pos2(body.center().x - g.size().x / 2.0, body.top() + 140.0), g, c);
        } else if self.notes.active.is_some() {
            if self.notes.side.is_none() && t > 0.0 {
                self.notes_create_host(Slot::Side, parent, ctx);
            }
            if self.notes.side.is_some() {
                egui::EmbeddedView::new(super::view_id(Slot::Side)).above().show_in(ui, body);
                // El campo de chat solo con el panel quieto.
                self.notes.side_body = (t >= 1.0).then_some(body);
            }
        }
        self.notes_sync_theme(Slot::Side);
        self.notes.panel = Some(panel);
        if t < 1.0 {
            self.placed = None;
        }
        page
    }

    pub(crate) fn notes_create_host(&mut self, slot: Slot, parent: &impl HasWindowHandle, ctx: &egui::Context) {
        let Some(res) = self.notes.data.as_ref().map(|d| d.resources_dir()) else { return };
        // Justo detrás de otro webview el motor se atasca (`webguard::GAP`); y si acaba de fallar, se espera un poco y a
        // la segunda se deja (se enseña el error; al volver a abrir las notas se intenta de nuevo).
        if let Some(wait) = crate::webguard::rest() {
            return ctx.request_repaint_after(wait);
        }
        if let Some((n, at)) = self.notes.host_fail {
            if n >= 2 {
                return;
            }
            if let Some(wait) = Duration::from_secs(1).checked_sub(at.elapsed()) {
                return ctx.request_repaint_after(wait);
            }
        }
        let theme = self.notes_theme();
        match EditorHost::create(&mut self.web, parent, slot, self.notes.inbox.clone(), ctx.clone(), &res, theme) {
            Ok(mut h) => {
                self.notes.host_fail = None;
                h.want_focus = slot == Slot::Side && std::mem::take(&mut self.notes.focus_pending);
                match slot {
                    Slot::Side => self.notes.side = Some(h),
                    Slot::Full => self.notes.full = Some(h),
                }
                self.notes_load(slot);
                self.mark(&format!("notas: editor {slot:?} creado"));
            }
            Err(e) => {
                self.mark(&format!("notas: ERROR al crear el editor: {e}"));
                let n = self.notes.host_fail.map_or(0, |f| f.0) + 1;
                self.notes.host_fail = Some((n, Instant::now()));
                if n >= 2 {
                    self.notes.data_error.get_or_insert(format!("No se pudo crear el editor: {e}"));
                }
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
    }

    /// Cristal del panel: el fondo de escritorio desenfocado 30 px y saturado (el `backdrop-filter` del tema) con el
    /// tinte `--g-bg` encima, y el filo interior de 1 px (`--g-shadow`). `full_note` = tinte `--g-bg-full`.
    pub(crate) fn notes_paint_glass(&mut self, p: &egui::Painter, full: Rect, rect: Rect, rounding: egui::CornerRadius, full_note: bool) {
        let tint = if full_note { self.notes_full_tint() } else { self.tk.g_bg };
        let slot = if full_note { &mut self.notes.glass_full } else { &mut self.notes.glass };
        match &self.wall {
            Some(w) => {
                let key = {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    (tint.to_array(), w.sharp.id(), self.settings.theme_preset as u8).hash(&mut h);
                    h.finish()
                };
                if slot.as_ref().map(|(k, _)| *k) != Some(key) {
                    let sat = if self.settings.theme_preset == crate::colors::Preset::Glass1 { 1.5 } else { 1.6 };
                    let img = glass_backdrop(&w.blur30, tint, sat);
                    *slot = Some((key, p.ctx().load_texture(if full_note { "notes-glass-full" } else { "notes-glass" }, img, egui::TextureOptions::LINEAR)));
                }
                if let Some((_, tex)) = slot.as_ref() {
                    let uv = Self::cover_uv(tex, full, rect);
                    p.add(egui::epaint::RectShape::filled(rect, rounding, Color32::WHITE).with_texture(tex.id(), uv));
                }
            }
            None => {
                // Sin fondo de escritorio: el color de reserva del tema con el tinte encima.
                p.rect_filled(rect, rounding, self.tk.window_bg);
                p.rect_filled(rect, rounding, tint);
            }
        }
        if let Some(edge) = self.tk.panel_edge {
            p.rect_stroke(rect, rounding, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        }
    }

    /// Cabecera: nota nueva · título · cambiar de nota ····· ⋮ · cerrar panel (spec 06 § Cabecera).
    fn notes_header(&mut self, ui: &mut egui::Ui, p: &egui::Painter, header: Rect, look: &Look) {
        let ctx = ui.ctx().clone();
        // Borde inferior discontinuo de 1 px (rayas de 3 px cada 5, como lo pinta Chromium).
        let y = header.bottom() - 0.5;
        let mut x = header.left();
        while x < header.right() {
            p.line_segment([pos2(x, y), pos2((x + 3.0).min(header.right()), y)], Stroke::new(1.0, look.line));
            x += 5.0;
        }
        let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(pos2(header.left() + x, header.top() + y), vec2(w, h));
        let has_note = self.notes.active.is_some() && self.notes.data_error.is_none();

        // Nota nueva.
        if self.notes_header_button(ui, p, at(14.0, 10.5, 30.8, 30.8), "note-new", "notes-new", "Nueva nota", look, false).clicked() {
            self.notes_new(true);
        }

        // Título: chip con squircle (radio 8, smooth .28), relleno 2 × 8; campo de 14 px peso 450. Una nota sin
        // nombre enseña «New Note» (es el valor del campo en Surf, por eso no está traducido).
        let font = uifont(14.0, 450);
        let max_text = (header.width() - 28.0 - 10.5 - 68.6 - 30.8 - 3.5 - 3.5 - 25.0 - 16.0).max(40.0);
        let editing = self.notes.title_edit.as_ref().is_some_and(|e| e.slot == Slot::Side);
        let shown = match (&self.notes.title_edit, editing) {
            (Some(e), true) => e.text.clone(),
            _ if self.notes.title.is_empty() => crate::i18n::en(UNTITLED).to_owned(),
            _ => self.notes.title.clone(),
        };
        let (label, color) = if shown.is_empty() { ("Título de la nota", look.placeholder) } else { (shown.as_str(), look.text) };
        let g = crate::kit::text(&ctx, label, font.clone(), color, 0.0, Some(max_text));
        let text_w = if editing { (g.size().x + 12.0).clamp(60.0, max_text) } else { g.size().x };
        let chip = at(48.3, 13.4, text_w + 16.0, 25.0);
        let resp = ui.interact(chip, ui.scope_id().with("notes-title"), if has_note { Sense::click() } else { Sense::hover() });
        let fill = if editing || resp.hovered() { look.chip_hover } else { look.chip_idle };
        if fill != Color32::TRANSPARENT {
            squircle(p, chip, 8.0, 0.28, fill, None);
        }
        if self.tk.glass {
            // Tema de cristal: `box-shadow: 0 0 0 1px var(--g-line) inset`, radio 8.
            crate::kit::rrect(p, chip, 8.0, Color32::TRANSPARENT, Some((1.0, look.line)));
        }
        if resp.hovered() && has_note {
            ctx.set_cursor_icon(egui::CursorIcon::Text);
        }
        let text_rect = Rect::from_min_size(pos2(chip.left() + 8.0, chip.top() + 2.0), vec2(text_w, 21.0));
        if resp.clicked() && !editing {
            self.notes_title_commit();
            self.notes.refocus = None;
            self.notes_focus_main();
            self.notes.title_edit = Some(TitleEdit { text: shown.clone(), focus: true, slot: Slot::Side, dirty: None });
        }
        if editing || (resp.clicked() && self.notes.title_edit.is_some()) {
            let (mut done, mut enter) = (false, false);
            // Intro se lee antes que el campo (que se la queda): termina la edición y pasa el cursor a la nota.
            let enter_key = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            if let Some(ed) = self.notes.title_edit.as_mut() {
                let ui2 = &mut ui.new_child(egui::UiBuilder::new().max_rect(text_rect));
                ui2.set_clip_rect(chip);
                let v = &mut ui2.style_mut().visuals;
                v.override_text_color = Some(look.text);
                v.selection.bg_fill = Color32::from_rgba_unmultiplied(0, 120, 215, 110);
                v.selection.stroke = Stroke::new(1.0, look.text);
                // egui pinta el marcador con `weak_text_color` (ignora el color del `RichText`).
                v.weak_text_color = Some(look.placeholder);
                let te = egui::TextEdit::singleline(&mut ed.text)
                    .hint_text(egui::RichText::new("Título de la nota").color(look.placeholder).font(font.clone()))
                    .font(font)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width(text_rect.width());
                let r = ui2.put(text_rect, te);
                if r.changed() {
                    ed.dirty = Some(Instant::now());
                }
                if ed.focus {
                    // El foco se pide hasta que agarra.
                    ed.focus = !r.has_focus();
                    if ed.focus {
                        r.request_focus();
                        ctx.request_repaint();
                    }
                }
                if enter_key {
                    done = true;
                    enter = true;
                } else if !ed.focus && r.lost_focus() {
                    done = true;
                }
            }
            if done {
                self.notes_title_commit();
                if enter {
                    // Intro en el título: el cursor pasa a la nota.
                    if let Some(h) = self.notes.side.as_mut() {
                        h.focus_editor();
                    }
                }
            }
        } else {
            p.galley(pos2(text_rect.left(), text_rect.center().y - g.size().y / 2.0), g, color);
        }

        // Cambiar de nota: 25×25, radio 5.25, chevron de 18 px al 60 % (gira al abrir).
        let sw = Rect::from_min_size(pos2(chip.right() + 3.5, header.top() + 12.6), vec2(25.0, 25.0));
        self.notes.switch_rect = Some(sw);
        let sresp = ui.interact(sw, ui.scope_id().with("notes-switch"), Sense::click());
        let open = self.kit.dropdown.as_ref().is_some_and(|d| d.target == SWITCHER);
        if sresp.hovered() {
            crate::kit::rrect(p, sw, 5.25, look.switch_hover, None);
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let ir = crate::kit::snap(Rect::from_center_size(sw.center(), vec2(18.0, 18.0)));
        if open {
            // Girado 180°: se pinta con las UV invertidas.
            self.notes_icon_flipped(p, "chevron-down", ir, look.text.gamma_multiply(0.6));
        } else {
            self.icons.paint(p, "chevron-down", ir, look.text.gamma_multiply(0.6));
        }
        self.kit.tips.offer(Tip::Css, sresp.id, sw, sresp.hovered() && !open, sresp.is_pointer_button_down_on(), "Cambiar de nota");
        if sresp.clicked() {
            if open {
                self.kit.dropdown = None;
            } else {
                self.notes_open_switcher(sw);
            }
        }

        // Derecha: ⋮ y cerrar panel.
        let dots = Rect::from_min_size(pos2(header.right() - 14.0 - 30.8 - 7.0 - 30.8, header.top() + 10.5), vec2(30.8, 30.8));
        let dots_open = self.kit.dropdown.as_ref().is_some_and(|d| d.target == DOTS);
        if self.notes_header_button(ui, p, dots, "dots-vertical", "notes-dots", "", look, dots_open).clicked() && has_note {
            if dots_open {
                self.kit.dropdown = None;
            } else {
                self.notes_open_dots(dots, Slot::Side);
            }
        }
        // Cerrar panel: sin tooltip (`data-tooltip-disable`); el icono pasa a un aspa al pasar el ratón.
        let close = Rect::from_min_size(pos2(header.right() - 14.0 - 30.8, header.top() + 10.5), vec2(30.8, 30.8));
        let over = ui.rect_contains_pointer(close);
        if self.notes_header_button(ui, p, close, if over { "ctx-close" } else { "sidebar-right-close" }, "notes-close", "", look, false).clicked() {
            self.notes_close();
        }
    }

    /// Botón estándar de la botonera dentro del panel (30.8 px, icono 16.8, opacidad .6 → 1, squircle al pasar).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn notes_header_button(&mut self, ui: &mut egui::Ui, p: &egui::Painter, rect: Rect, icon: &str, id: &str, tip: &str, look: &Look, active: bool) -> egui::Response {
        let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click());
        let hot = resp.hovered() || active;
        let down = resp.is_pointer_button_down_on();
        if hot {
            let r = if down { rect.shrink(0.9) } else { rect.shrink(0.45) };
            let fill = if self.tk.dark || self.tk.glass && self.tk.fg.r() > 128 { Color32::from_rgba_unmultiplied(255, 255, 255, 30) } else if down { self.tk.btn_active } else { self.tk.btn_hover };
            squircle(p, r, 14.0, 0.44, fill, None);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let ir = crate::kit::snap(Rect::from_center_size(rect.center(), vec2(16.8, 16.8)));
        self.icons.paint(p, icon, ir, look.icon.gamma_multiply(if hot { 1.0 } else { 0.6 }));
        if !tip.is_empty() {
            self.kit.tips.offer(Tip::Button, resp.id, rect, resp.hovered(), down, tip);
        }
        resp
    }

    /// Pinta un icono girado 180° (el chevron del selector abierto).
    fn notes_icon_flipped(&mut self, p: &egui::Painter, name: &str, rect: Rect, tint: Color32) {
        // `Icons::paint` no deja girar: se pinta en una capa propia transformada alrededor de su centro.
        let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::unique("surf-notes-chevron"));
        let pp = p.ctx().layer_painter(layer).with_clip_rect(p.clip_rect());
        self.icons.paint(&pp, name, rect, tint);
        let c = rect.center();
        p.ctx().set_transform_layer(layer, egui::emath::TSTransform::new(vec2(2.0 * c.x, 2.0 * c.y), -1.0));
    }

    /// Tirador de ancho en el borde izquierdo del panel (franja de 3.5 px, 10.5 de agarre; morado al pasar, transición
    /// de .3 s). Como en Surf: entre 380 y 800 px, y por debajo de 305 el panel se cierra y vuelve a 380.
    fn notes_resize_handle(&mut self, ctx: &egui::Context, full: Rect, panel: Rect) {
        let strip = Rect::from_min_max(pos2(panel.left(), panel.top()), pos2(panel.left() + 3.5, panel.bottom()));
        let grab = Rect::from_min_max(pos2(panel.left() - 3.5, panel.top()), pos2(panel.left() + 7.0, panel.bottom()));
        let (mut released, mut close) = (false, false);
        egui::Area::new(egui::Id::unique("surf-notes-resize")).order(egui::Order::Foreground).fixed_pos(grab.min).constrain(false).fade_in(false).show(ctx, |ui| {
            let resp = ui.allocate_rect(grab, Sense::click_and_drag());
            let hot = resp.hovered() || resp.dragged() || self.notes.resize.is_some();
            if hot {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeColumn);
            }
            let a = ctx.animate_bool_with_time(egui::Id::unique("surf-notes-resize-hot"), hot, 0.3);
            if a > 0.0 {
                ui.painter().rect_filled(strip, 0.0, Color32::from_rgba_unmultiplied(168, 85, 247, (127.0 * a) as u8));
            }
            if resp.drag_started() {
                // Desde donde se pulsó (egui avisa del arrastre cuando el ratón ya se ha movido unos píxeles).
                if let Some(q) = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()) {
                    self.notes.resize = Some(q.x - panel.left());
                }
            }
            if let (Some(off), Some(q), true) = (self.notes.resize, ctx.input(|i| i.pointer.latest_pos()), resp.dragged()) {
                let w = full.right() - (q.x - off);
                if w < CLOSE_W {
                    close = true;
                } else {
                    let max = MAX_W.min(full.width() - self.kit.side_w - 200.0).max(MIN_W);
                    self.notes.width = w.clamp(MIN_W, max);
                    self.placed = None;
                }
            }
            if resp.drag_stopped() || (self.notes.resize.is_some() && !ctx.input(|i| i.pointer.primary_down())) {
                released = true;
            }
        });
        // Hueco sobre el editor: solo la franja de 3.5 px (sin esto el hueco sería toda la zona de agarre). Debajo
        // está el fondo del panel, así que no se nota.
        self.overlays.push((strip, 0.0));
        if close {
            self.notes.resize = None;
            self.notes.width = MIN_W;
            self.notes_close();
        } else if released {
            self.notes.resize = None;
            self.notes.persist();
        }
    }

    // ------------------------------------------------------------------ menús (kit)

    fn notes_switcher_rows(&mut self, query: &str) -> Vec<Row> {
        let Some(d) = self.notes.data.as_ref() else { return Vec::new() };
        let active = self.notes.active.clone();
        let notes = if query.trim().is_empty() { d.list() } else { d.search(query) };
        self.notes.menu_notes.clear();
        let mut rows = Vec::new();
        for n in notes.into_iter().filter(|n| !n.title.is_empty() && Some(&n.id) != active.as_ref()).take(SWITCHER_MAX) {
            rows.push(Row::Entry(Entry::new("note.switch", Glyph::Icon("note-doc"), n.title.clone()).arg(self.notes.menu_notes.len() as u64).side(data::age(&n.updated_at))));
            self.notes.menu_notes.push(n.id);
        }
        rows
    }

    /// Desplegable «Cambiar de nota» (volcado 06f): buscador, notas con título por fecha y pie «Crear nota».
    fn notes_open_switcher(&mut self, anchor: Rect) {
        if !self.notes.ensure_data() {
            return;
        }
        self.notes_title_commit();
        let rows = self.notes_switcher_rows("");
        let d = Dropdown::new(anchor, rows).search("Busca una nota…").manual_search().footer(Footer::Row(Entry::new("note.new", Glyph::Icon("plus-small"), "Crear nota"))).target(SWITCHER);
        self.notes.menu_query = Some(String::new());
        self.notes.refocus = self.notes_focus_main().or(self.notes.refocus);
        self.kit_open_dropdown(d);
    }

    /// Menú ⋮ de la nota (volcado 06d). En la nota a pantalla completa, «Abrir en la barra lateral» en vez de
    /// «Abrir como pestaña».
    pub(crate) fn notes_open_dots(&mut self, anchor: Rect, slot: Slot) {
        self.notes_title_commit();
        self.notes.menu_note = match slot {
            Slot::Side => self.notes.active.clone(),
            Slot::Full => self.notes_full_note(),
        };
        let second = match slot {
            Slot::Side => Entry::new("note.tab", Glyph::Icon("open-as-tab"), "Abrir como pestaña"),
            Slot::Full => Entry::new("note.sidebar", Glyph::Icon("ctx-sidebar"), "Abrir en la barra lateral"),
        };
        let rows = vec![
            Row::Entry(Entry::new("note.details", Glyph::Icon("eye"), "Ver detalles")),
            Row::Entry(second),
            Row::Entry(Entry::new("note.export", Glyph::Icon("export"), "Exportar a…")),
            Row::Separator,
            Row::Entry(Entry::new("note.delete", Glyph::Icon("trash"), "Borrar nota").danger()),
        ];
        self.notes.refocus = self.notes_focus_main().or(self.notes.refocus);
        self.kit_open_dropdown(Dropdown::new(anchor, rows).target(if slot == Slot::Side { DOTS } else { DOTS_FULL }));
    }

    /// Acciones de los menús del bloc de notas (llegan desde `kit_action`).
    pub(crate) fn notes_action(&mut self, id: &str, arg: u64, _ctx: &egui::Context) {
        let target = self.notes.menu_note.clone();
        match (id, target) {
            ("note.switch", _) => {
                if let Some(note) = self.notes.menu_notes.get(arg as usize).cloned() {
                    self.notes_switch(&note);
                    self.notes.refocus = Some(Slot::Side);
                }
            }
            ("note.new", _) => {
                self.notes_new(false);
            }
            ("note.tab", Some(note)) => {
                // Surf: abre la pestaña y cierra el panel.
                self.notes.refocus = None;
                if let Some(h) = &self.notes.side {
                    h.flush();
                }
                self.notes_open_tab(&note, true);
                self.notes.focus_full = true;
                self.notes_close();
            }
            ("note.sidebar", Some(note)) => {
                self.notes.refocus = None;
                self.notes_open_in_sidebar(&note);
            }
            // Los detalles del recurso se abren en «Mis cosas» (spec 07).
            ("note.details", Some(note)) => self.stuff_open_details(&note),
            ("note.export", Some(note)) => self.notes_export(&note, None),
            ("note.delete", Some(note)) => {
                let title = self.notes.data.as_ref().and_then(|d| d.get(&note)).map(|n| n.title).unwrap_or_default();
                let name = if title.is_empty() { crate::i18n::en(UNTITLED).to_owned() } else { title };
                let line = format!("«{name}»");
                self.notes.confirm = Some(crate::desktop::dialog::Confirm::new("¿Seguro que quieres borrar la nota?", &[line.as_str()], "Borrar", Pending::Delete(note)));
            }
            _ => {}
        }
    }

    /// Flotantes propios al final del fotograma (después de `kit_show`): selector con búsqueda, diálogo y campo de chat.
    pub(crate) fn notes_overlays(&mut self, ctx: &egui::Context, full: Rect) {
        // Selector abierto: las filas siguen al texto del buscador (por título y por contenido).
        match self.kit.dropdown.as_ref().filter(|d| d.target == SWITCHER).map(|d| d.query().to_owned()) {
            Some(q) => {
                if self.notes.menu_query.as_deref() != Some(q.as_str()) {
                    let rows = self.notes_switcher_rows(&q);
                    if let Some(d) = self.kit.dropdown.as_mut() {
                        d.set_rows(rows);
                    }
                    self.notes.menu_query = Some(q);
                }
            }
            None => self.notes.menu_query = None,
        }
        self.notes_chat_input(ctx, full);
        if let Some(panel) = self.notes.panel.filter(|_| self.notes.open) {
            self.notes_resize_handle(ctx, full, panel);
        }
        if let Some(mut c) = self.notes.confirm.take() {
            use crate::desktop::dialog::DialogOutcome;
            match c.show(ctx, full, &mut self.icons, self.tk.dark) {
                DialogOutcome::Open => {
                    // Hueco exacto de la caja sobre las vistas web (el telón solo oscurece la interfaz). El diálogo no
                    // reserva sitio en su capa, así que el hueco lo declara una capa propia, sin interacción.
                    let h = 12.5 + 58.2 + 9.43 + 23.1 + 3.5 + c.lines.len() as f32 * 18.9 + 19.9 + 24.5 + 8.9;
                    let bx = Rect::from_center_size(full.center(), vec2(241.5, h));
                    egui::Area::new(egui::Id::unique("surf-notes-dialog-hole")).order(egui::Order::Foreground).interactable(false).fixed_pos(bx.min).constrain(false).fade_in(false).show(ctx, |ui| {
                        ui.allocate_rect(bx, Sense::hover());
                    });
                    self.overlays.push((bx, 14.0));
                    self.notes.confirm = Some(c);
                }
                DialogOutcome::Cancel => {}
                DialogOutcome::Confirm => match c.action {
                    Pending::Delete(id) => self.notes_delete(&id),
                },
            }
        }
    }

    /// «Exportar a…» (extra del parche del usuario): guarda la nota en PDF, Markdown o HTML donde elija. `to` = destino ya
    /// elegido (pruebas), sin diálogo.
    pub(crate) fn notes_export(&mut self, id: &str, to: Option<std::path::PathBuf>) {
        let Some((title, html)) = self.notes.data.as_ref().and_then(|d| Some((d.get(id)?.title, d.read(id)?))) else { return };
        let title = if title.is_empty() { "Nota".to_owned() } else { title };
        let path = match to {
            Some(p) => p,
            None => match super::full::ask_export_path(self.main_hwnd, &title) {
                Ok(Some(p)) => p,
                Ok(None) => return,
                Err(e) => {
                    self.notes_export_done(Err(e), None);
                    return;
                }
            },
        };
        if super::full::format_of(&path) == super::full::Format::Pdf {
            if self.notes.pdf.is_some() {
                self.kit.toasts.error(crate::i18n::tr("Ya se está exportando otra nota a PDF"));
                return;
            }
            let Some(parent) = self.main_hwnd else { return };
            let repaint = self.stuff.repaint.clone();
            let res = self.notes.data.as_ref().map(|d| d.resources_dir());
            match super::full::PdfJob::start(&mut self.web, parent, path, &title, &html, res.as_deref(), repaint) {
                Ok(job) => {
                    self.mark("notas: exportando a PDF");
                    self.notes.pdf = Some(job);
                }
                Err(e) => self.notes_export_done(Err(e), None),
            }
            return;
        }
        let dir = self.notes.data.as_ref().map(|d| d.resources_dir());
        let res = super::full::export_to(&path, &title, &html, dir.as_deref());
        self.notes_export_done(res, Some(path));
    }

    fn notes_export_done(&mut self, res: Result<(), String>, path: Option<std::path::PathBuf>) {
        match res {
            Ok(()) => {
                self.mark("notas: nota exportada");
                let name = path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.kit.toasts.success(format!("{} {name}", crate::i18n::tr("Nota exportada:")));
            }
            Err(e) => {
                self.mark(&format!("notas: no se pudo exportar: {e}"));
                self.kit.toasts.error(format!("{} {e}", crate::i18n::tr("No se pudo exportar:")));
            }
        }
    }

    /// Una vez por fotograma: el PDF que se está imprimiendo.
    fn notes_poll_pdf(&mut self, ctx: &egui::Context) {
        let Some(job) = self.notes.pdf.as_mut() else { return };
        match job.poll() {
            Some(res) => {
                let path = job.path.clone();
                self.notes.pdf = None;
                self.notes_export_done(res, Some(path));
            }
            None => ctx.request_repaint_after(Duration::from_millis(100)),
        }
    }

    // ------------------------------------------------------------------ colocación de los editores y cierre

    /// Coloca los editores (ventanas hijas) donde egui dejó sus vistas y les recorta los huecos de los flotantes.
    pub(crate) fn notes_place(&mut self, ctx: &egui::Context, output: &egui::FullOutput) {
        let ppp = ctx.pixels_per_point();
        let px = |r: &Rect| [(r.left() * ppp).round() as i32, (r.top() * ppp).round() as i32, (r.width() * ppp).round() as i32, (r.height() * ppp).round() as i32];
        for slot in [Slot::Side, Slot::Full] {
            let view = output.platform_output.embedded_views.iter().find(|v| v.id == super::view_id(slot));
            // ¿Tiene ya su fondo de cristal puesto? Si no, el editor se coloca pero recortado a nada (oculto de verdad
            // no pintaría y nunca avisaría) y se ve el cristal que pinta egui debajo.
            let ok = match view {
                Some(v) if v.visible.is_positive() && (slot == Slot::Full || self.notes.open) => {
                    let ok = self.notes_editor_glass(slot, v.visible, ctx.content_rect());
                    if !ok {
                        ctx.request_repaint_after(Duration::from_millis(16));
                    }
                    ok
                }
                _ => false,
            };
            let radius = (RADIUS * ppp).round() as i32;
            let overlays = &self.overlays;
            let Some(h) = (match slot {
                Slot::Side => self.notes.side.as_mut(),
                Slot::Full => self.notes.full.as_mut(),
            }) else {
                continue;
            };
            match view {
                Some(v) if v.visible.is_positive() && (slot == Slot::Full || self.notes.open) => {
                    let r = px(&v.visible);
                    let holes: Vec<[i32; 5]> = crate::kit::holes(&v.egui_paint_areas, overlays, v.visible)
                        .iter()
                        .map(|(hole, rad)| {
                            let q = px(hole);
                            [q[0] - r[0], q[1] - r[1], q[2], q[3], (rad * ppp).round() as i32]
                        })
                        .collect();
                    let rad = if slot == Slot::Side || !self.fullscreen_web { radius } else { 0 };
                    let same = matches!(&h.placed, Some((pr, ph, prad)) if *pr == r && *ph == holes && *prad == rad) && h.clipped == !ok;
                    if !same {
                        // Esperando su fondo sigue en su sitio pero recortado a nada (visible, para que la página pinte
                        // y avise); al completarse se obliga a la página a pintar otro fotograma.
                        h.place(r[0], r[1], r[2], r[3]);
                        if ok {
                            set_editor_region(h.hwnd, r[2], r[3], rad, slot == Slot::Full, &holes);
                        } else {
                            set_editor_region(h.hwnd, 0, 0, 0, false, &[]);
                        }
                        h.clipped = !ok;
                        h.placed = Some((r, holes, rad));
                    }
                    h.show(true);
                }
                _ => {
                    h.show(false);
                    h.glass_key = 0;
                    h.bg_at = None;
                    h.clipped = true;
                }
            }
        }
    }

    /// Fondo de la página del editor en los temas de cristal. El editor es un WebView2 hijo con fondo transparente,
    /// pero una ventana hija no deja ver lo que pinta egui debajo (con D3D12 sale un fondo opaco). Así que la página
    /// recibe como imagen su trozo exacto del mismo cristal que pinta el panel (fondo desenfocado 30 px, saturado y
    /// teñido), y se vuelve a mandar solo cuando cambian el fondo, el tema o la caja del editor.
    fn notes_editor_glass(&mut self, slot: Slot, r: Rect, full: Rect) -> bool {
        let glass = self.notes_look().body_bg.is_none();
        let tint = if slot == Slot::Full { self.notes_full_tint() } else { self.tk.g_bg };
        let sat = if self.settings.theme_preset == crate::colors::Preset::Glass1 { 1.5 } else { 1.6 };
        let key = match (&self.wall, glass) {
            (Some(w), true) => {
                use std::hash::{Hash, Hasher};
                let mut hs = std::collections::hash_map::DefaultHasher::new();
                (w.sharp.id(), tint.to_array(), self.settings.theme_preset as u8, [r.left(), r.top(), r.width(), r.height(), full.width(), full.height()].map(|x| x.round() as i32)).hash(&mut hs);
                hs.finish().max(1)
            }
            // Sin fondo de escritorio: el mismo color liso que pinta el panel (transparente se veía blanco).
            (None, true) => {
                let mix = self.tk.window_bg.blend(tint);
                u32::from_be_bytes(mix.to_opaque().to_array()) as u64
            }
            _ => 0,
        };
        // El panel del lateral al cerrarse se recorta del todo: redimensionar el WebView2 deja ver un fogonazo blanco.

        let Some(h) = (match slot {
            Slot::Side => self.notes.side.as_mut(),
            Slot::Full => self.notes.full.as_mut(),
        }) else {
            return false;
        };
        if !h.ready {
            return false;
        }
        // Fondo listo: sin cristal, enseguida; con cristal, unos fotogramas después de mandarlo a la página.
        // Ya en pantalla no se vuelve a ocultar por un cambio de caja (arrastrar el borde del panel).
        let listo = |h: &EditorHost| key == 0 || !h.clipped || h.bg_at.is_some_and(|t| t.elapsed() >= Duration::from_millis(150));
        if h.glass_key == key {
            return listo(h);
        }
        h.bg_at = None;
        // La imagen se decodifica en la página antes de ponerla y ésta avisa (`bg-done`): hasta entonces el editor
        // sigue oculto (si no, salía un fogonazo blanco mientras decodificaba).
        let (css, img) = match (&self.wall, key) {
            (Some(w), k) if k != 0 => match glass_piece(&w.blur30, full, r, tint, sat) {
                Some(b64) => (String::from("0 0 / 100% 100% no-repeat"), format!("data:image/png;base64,{b64}")),
                None => return false,
            },
            (None, k) if k != 0 => (format!("#{:06x}", k >> 8), String::new()),
            _ => (String::new(), String::new()),
        };
        let q = |s: &str| serde_json::to_string(s).unwrap_or_default();
        h.eval(&format!(
            "(async()=>{{const k={};const u={};const c={};let b=c;if(u){{const i=new Image();i.src=u;try{{await i.decode();}}catch(e){{}}b='url('+JSON.stringify(u)+') '+c;}}\
             document.documentElement.style.background=b;const e=document.documentElement;e.style.outline='1px solid transparent';requestAnimationFrame(()=>{{e.style.outline='';requestAnimationFrame(()=>requestAnimationFrame(()=>window.ipc.postMessage(JSON.stringify({{type:'bg-done',key:k}}))));}});}})();",
            q(&key.to_string()),
            q(&img),
            q(&css)
        ));
        h.glass_key = key;
        listo(h)
    }

    /// La ventana quiere cerrarse: antes se recogen los cambios que el editor aún no ha enviado (su espera de 400 ms).
    /// Devuelve `true` si el cierre debe esperar.
    pub(crate) fn notes_closing(&mut self, ctx: &egui::Context) -> bool {
        match &self.notes.exit {
            Exit::Done => false,
            Exit::Waiting(..) => true,
            Exit::Idle => {
                self.notes_title_commit();
                self.notes_full_title_commit();
                let mut waits = Vec::new();
                for h in [&self.notes.side, &self.notes.full].into_iter().flatten() {
                    if let (Some(note), Some(rx)) = (h.note.clone(), h.request_content()) {
                        waits.push((h.slot, note, rx));
                    }
                }
                if waits.is_empty() {
                    self.notes.exit = Exit::Done;
                    return false;
                }
                self.notes.exit = Exit::Waiting(waits, Instant::now() + Duration::from_millis(1500));
                ctx.request_repaint();
                true
            }
        }
    }

    /// Recoge las respuestas del cierre; cuando están todas (o vence el plazo) deja cerrar la ventana.
    fn notes_exit_poll(&mut self, ctx: &egui::Context) {
        let Exit::Waiting(waits, deadline) = &mut self.notes.exit else { return };
        let mut got: Vec<(Slot, String, Option<String>)> = Vec::new();
        waits.retain(|(slot, note, rx)| match rx.try_recv() {
            Ok(html) => {
                got.push((*slot, note.clone(), html));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        });
        let finished = waits.is_empty() || Instant::now() >= *deadline;
        for (slot, note, html) in got {
            // Solo si el editor sigue en esa nota y el contenido difiere de lo último conocido.
            let differs = self.notes.host(slot).is_some_and(|h| h.note.as_deref() == Some(note.as_str()) && html.as_deref().is_some_and(|x| x != h.known_html));
            if let (true, Some(html)) = (differs, html) {
                self.notes_save(slot, &note, &html);
            }
        }
        if finished {
            self.notes.exit = Exit::Done;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    /// Al salir: estado del panel y limpieza de la nota vacía que quedara abandonada.
    pub(crate) fn notes_exit(&mut self) {
        self.notes.persist();
        if let Some(d) = self.notes.data.as_ref() {
            for (id, _) in std::mem::take(&mut self.notes.drop_if_empty) {
                if self.notes.active.as_deref() != Some(id.as_str()) && !self.tabs.iter().any(|t| super::note_of_url(&t.url) == Some(id.as_str())) {
                    d.delete_if_empty(&id);
                }
            }
        }
    }
}

/// `backdrop-filter: blur(30px) saturate(k)` del fondo y, encima, el tinte del tema.
fn glass_backdrop(blur30: &image::RgbaImage, tint: Color32, saturate: f32) -> egui::ColorImage {
    let out = glass_rgba(blur30, tint, saturate);
    egui::ColorImage::from_rgba_unmultiplied([out.width() as usize, out.height() as usize], out.as_raw())
}

fn glass_rgba(blur30: &image::RgbaImage, tint: Color32, saturate: f32) -> image::RgbaImage {
    let [tr, tg, tb, ta] = tint.to_srgba_unmultiplied();
    let a = ta as f32 / 255.0;
    let mut out = image::RgbaImage::new(blur30.width(), blur30.height());
    for (px, o) in blur30.pixels().zip(out.pixels_mut()) {
        let (r, g, b) = (px.0[0] as f32, px.0[1] as f32, px.0[2] as f32);
        let lum = 0.213 * r + 0.715 * g + 0.072 * b;
        let s = |c: f32| (lum + (c - lum) * saturate).clamp(0.0, 255.0);
        let mix = |c: f32, t: u8| (s(c) * (1.0 - a) + t as f32 * a).round() as u8;
        o.0 = [mix(r, tr), mix(g, tg), mix(b, tb), 255];
    }
    out
}

/// Trozo del cristal (como `glass_backdrop` sobre la imagen entera, con el mismo encuadre «cover» que el panel) que
/// queda bajo `part` en la ventana `full`, en PNG y base64.
fn glass_piece(blur30: &image::RgbaImage, full: Rect, part: Rect, tint: Color32, saturate: f32) -> Option<String> {
    use base64::Engine;
    let (iw, ih) = (blur30.width() as f32, blur30.height() as f32);
    if iw < 1.0 || ih < 1.0 || full.width() < 1.0 || full.height() < 1.0 || part.width() < 1.0 || part.height() < 1.0 {
        return None;
    }
    let (wr, ir) = (full.width() / full.height(), iw / ih);
    let (u0, v0, uw, vh) = if ir > wr { (0.5 - wr / ir / 2.0, 0.0, wr / ir, 1.0) } else { (0.0, 0.5 - ir / wr / 2.0, 1.0, ir / wr) };
    let fx = |x: f32| ((u0 + (x - full.left()) / full.width() * uw) * iw).clamp(0.0, iw);
    let fy = |y: f32| ((v0 + (y - full.top()) / full.height() * vh) * ih).clamp(0.0, ih);
    let (x0, y0) = (fx(part.left()).floor() as u32, fy(part.top()).floor() as u32);
    let (x1, y1) = (fx(part.right()).ceil() as u32, fy(part.bottom()).ceil() as u32);
    let (cw, ch) = (x1.saturating_sub(x0).max(1).min(blur30.width() - x0.min(blur30.width() - 1)), y1.saturating_sub(y0).max(1).min(blur30.height() - y0.min(blur30.height() - 1)));
    let crop = image::imageops::crop_imm(blur30, x0.min(blur30.width() - 1), y0.min(blur30.height() - 1), cw, ch).to_image();
    let rgba = glass_rgba(&crop, tint, saturate);
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(rgba).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(png))
}

/// Región del editor: rectángulo con la esquina inferior izquierda redondeada (la del panel) menos los huecos.
fn set_editor_region(hwnd: windows::Win32::Foundation::HWND, w: i32, h: i32, radius: i32, both: bool, holes: &[[i32; 5]]) {
    use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF, RGN_OR};
    unsafe {
        let rgn = CreateRectRgn(0, 0, w, h);
        if radius > 0 {
            // Se quita el cuadrado de la esquina y se devuelve su cuarto de círculo.
            let corner = CreateRectRgn(0, h - radius, radius, h);
            CombineRgn(Some(rgn), Some(rgn), Some(corner), RGN_DIFF);
            let _ = DeleteObject(corner.into());
            let round = CreateRoundRectRgn(0, h - 2 * radius - 1, 2 * radius + 1, h + 1, radius * 2, radius * 2);
            CombineRgn(Some(rgn), Some(rgn), Some(round), RGN_OR);
            let _ = DeleteObject(round.into());
            if both {
                // Nota a pantalla completa: también la esquina inferior derecha.
                let corner = CreateRectRgn(w - radius, h - radius, w, h);
                CombineRgn(Some(rgn), Some(rgn), Some(corner), RGN_DIFF);
                let _ = DeleteObject(corner.into());
                let round = CreateRoundRectRgn(w - 2 * radius - 1, h - 2 * radius - 1, w + 1, h + 1, radius * 2, radius * 2);
                CombineRgn(Some(rgn), Some(rgn), Some(round), RGN_OR);
                let _ = DeleteObject(round.into());
            }
        }
        for hole in holes {
            let (x, y, hw, hh, r) = (hole[0], hole[1], hole[2], hole[3], hole[4]);
            let hr = if r > 0 { CreateRoundRectRgn(x, y, x + hw + 1, y + hh + 1, r * 2, r * 2) } else { CreateRectRgn(x, y, x + hw, y + hh) };
            CombineRgn(Some(rgn), Some(rgn), Some(hr), RGN_DIFF);
            let _ = DeleteObject(hr.into());
        }
        SetWindowRgn(hwnd, Some(rgn), false);
    }
}
