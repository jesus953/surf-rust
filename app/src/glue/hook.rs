//! Enganches del pegamento en la app (`impl App`): arranque (claves antiguas, filtro de bienvenidas), menú ☰,
//! reimportar desde Ajustes / el menú, reiniciar.
use std::time::Instant;

use windows::core::HSTRING;
use webview2_com::{CallDevToolsProtocolMethodCompletedHandler, ExecuteScriptCompletedHandler};

use super::appmenu::{self, Cmd};
use super::firstrun::Marker;
use crate::i18n::tr;
use crate::kit::confirm::{Check, Confirm, Outcome};
use crate::shortcuts::{Action, PageCmd};
use crate::App;

/// Estado del pegamento dentro de la app.
#[derive(Default)]
pub struct Glue {
    confirm: Option<Confirm<()>>,
    menu_pending: bool,
    /// Pestaña activa en el fotograma anterior (imagen en imagen automática).
    pip_last: Option<crate::web::TabId>,
}

/// «Imagen en imagen automática» (`auto_toggle_pip`): al salir de una pestaña con un vídeo sonando, el vídeo pasa a
/// una ventana flotante; al volver, se quita. Va por DevTools (`Runtime.evaluate` con `userGesture`), porque
/// `requestPictureInPicture` exige un gesto del usuario y `ExecuteScript` no lo da.
const PIP_ENTER: &str = "(()=>{const v=[...document.querySelectorAll('video')].find(v=>!v.paused&&!v.ended&&v.readyState>2&&!v.disablePictureInPicture);if(v&&document.pictureInPictureEnabled&&document.pictureInPictureElement!==v){v.requestPictureInPicture().catch(()=>{})}})()";
const PIP_EXIT: &str = "(()=>{if(document.pictureInPictureElement){document.exitPictureInPicture().catch(()=>{})}})()";

impl App {
    /// Al final de `App::new`: apunta lo que pasó antes de existir el registro y arma el filtro de bienvenidas.
    pub(crate) fn glue_startup(&mut self, notes: Vec<String>) {
        for n in notes {
            self.mark(&n);
        }
        if Marker::load(&self.profile).is_some_and(|m| m.welcome_quiet) {
            self.web.quiet.borrow_mut().arm();
            self.mark("tras importar: se ocultarán las páginas de bienvenida de las extensiones");
        }
    }

    /// Botón ☰: el menú se abre al final del fotograma (es modal y bloquea, como el de Surf).
    pub(crate) fn app_menu(&mut self) {
        self.glue.menu_pending = true;
    }

    /// Cada fotograma, después de los demás flotantes.
    pub(crate) fn glue_frame(&mut self, ctx: &egui::Context, full: egui::Rect) {
        let now = Instant::now();
        if ctx.input(|i| i.pointer.any_pressed() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))) {
            self.web.quiet.borrow_mut().user_input(now);
        }
        let expired = {
            let mut q = self.web.quiet.borrow_mut();
            let e = q.expired(now).then_some(q.swallowed);
            if e.is_some() {
                q.disarm();
            }
            e
        };
        if let Some(n) = expired {
            if let Some(mut m) = Marker::load(&self.profile) {
                m.welcome_quiet = false;
                m.save(&self.profile);
            }
            self.mark(&format!("tras importar: {n} ventanas de bienvenida de extensiones no se han abierto"));
        } else if self.web.quiet.borrow().active(now) {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        // Imagen en imagen automática al cambiar de pestaña.
        let active = self.tabs.get(self.active).filter(|_| !self.desk.visible()).map(|t| t.id);
        if active != self.glue.pip_last {
            if self.settings.auto_picture_in_picture() {
                for (id, js) in [(self.glue.pip_last, PIP_ENTER), (active, PIP_EXIT)] {
                    if let Some(w) = id.and_then(|id| self.tabs.iter().find(|t| t.id == id)).and_then(|t| t.web.as_ref()) {
                        let params = serde_json::json!({ "expression": js, "userGesture": true }).to_string();
                        // SAFETY: llamada COM sobre un webview vivo; el resultado no interesa.
                        let _ = unsafe { w.core().CallDevToolsProtocolMethod(&HSTRING::from("Runtime.evaluate"), &HSTRING::from(params), &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())))) };
                    }
                }
            }
            self.glue.pip_last = active;
        }
        if let Some(mut d) = self.glue.confirm.take() {
            let dark = self.settings.dark;
            match d.show(ctx, full, &mut self.icons, dark, &mut self.overlays) {
                Outcome::Open => self.glue.confirm = Some(d),
                Outcome::Cancel => {}
                Outcome::Confirm { checked } => {
                    let e = if checked { crate::import::Existing::Replace } else { crate::import::Existing::Keep };
                    self.glue_restart(ctx, vec![super::relaunch::reimport_arg(e)]);
                }
            }
        }
        if std::mem::take(&mut self.glue.menu_pending) {
            if let Some(h) = self.main_hwnd {
                let st = appmenu::State { has_tab: !self.desk.visible() && self.tabs.get(self.active).is_some_and(|t| t.web.is_some()), adblocker_on: self.settings.settings.adblocker_enabled, history_swipe_on: self.settings.settings.history_swipe_gesture };
                match appmenu::popup(h, &st) {
                    Some(c) => self.app_menu_cmd(c, ctx),
                    None => self.mark("menú ☰: cerrado sin elegir"),
                }
            }
        }
    }

    /// «Importar de Surf…» (Ajustes → General, menú ☰ → Archivo): pregunta y reinicia en modo importación.
    pub(crate) fn glue_reimport_prompt(&mut self) {
        if super::firstrun::source().is_none() {
            self.kit.toasts.error(tr("No se ha encontrado ningún perfil de Surf en este equipo."));
            return;
        }
        self.setwin.close();
        let d = Confirm::new(tr("Importar de Surf"), &[tr("Se trae lo nuevo de tu perfil de Surf; lo que hayas cambiado aquí se respeta."), tr("La app se reiniciará.")], tr("Importar"), ())
            .safe()
            .width(320.0)
            .with_check(Check {
                label: tr("Reemplazar lo de esta copia").into(),
                on: false,
                lines_on: vec![tr("Lo de Surf sustituye a lo de esta copia: notas, ajustes, pestañas y extensiones.").into(), tr("Lo que hay ahora se guarda en import-backup.").into()],
                ok_on: tr("Reemplazar").into(),
                danger_on: true,
            });
        self.glue.confirm = Some(d);
    }

    /// Reinicia la app (con `extra` en la línea de órdenes del proceso nuevo).
    fn glue_restart(&mut self, ctx: &egui::Context, extra: Vec<String>) {
        match super::relaunch::spawn(&extra) {
            Ok(pid) => {
                self.mark(&format!("reinicio pedido (proceso nuevo {pid}) {}", extra.join(" ")));
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(e) => {
                self.mark(&format!("ERROR al reiniciar: {e}"));
                self.kit.toasts.error(tr("No se ha podido reiniciar la app."));
            }
        }
    }

    fn glue_script(&self, js: &str) {
        if let Some(w) = self.active_web() {
            // SAFETY: llamada COM sobre un webview vivo; el resultado no interesa.
            let _ = unsafe { w.core().ExecuteScript(&HSTRING::from(js), &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())))) };
        }
    }

    pub(crate) fn app_menu_cmd(&mut self, c: Cmd, ctx: &egui::Context) {
        self.mark(&format!("menú ☰: {c:?}"));
        match c {
            Cmd::Preferences => self.act(Action::OpenSettings, ctx),
            Cmd::ShowData => {
                let _ = std::process::Command::new("explorer.exe").arg(&self.profile).spawn();
            }
            Cmd::CheckUpdates => {
                self.kit.toasts.info(crate::i18n::t("general.up_to_date"));
            }
            Cmd::Quit | Cmd::CloseWindow => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Cmd::NewTab => self.act(Action::NewTab, ctx),
            Cmd::CloseTab => self.act(Action::CloseTab, ctx),
            Cmd::ImportSurf => self.glue_reimport_prompt(),
            Cmd::Cut => self.glue_script("document.execCommand('cut')"),
            Cmd::Copy => self.glue_script("document.execCommand('copy')"),
            Cmd::Paste => self.glue_script("document.execCommand('paste')"),
            Cmd::Delete => self.glue_script("document.execCommand('delete')"),
            Cmd::SelectAll => self.glue_script("document.execCommand('selectAll')"),
            Cmd::CopyUrl => {
                if let Some(url) = self.tabs.get(self.active).map(|t| t.url.clone()) {
                    if crate::kit::clipboard_set_text(self.main_hwnd, &url) {
                        self.kit.toasts.info(tr("URL copiada"));
                    }
                }
            }
            Cmd::ToggleTabs => self.act(Action::ToggleSidebar, ctx),
            Cmd::ToggleRight | Cmd::ToggleChat => self.act(Action::ToggleNotes, ctx),
            Cmd::TabsOrientation => {
                let mut s = self.settings.clone();
                s.settings.tabs_orientation = if s.vertical_tabs() { "horizontal".into() } else { "vertical".into() };
                self.apply_settings(s, ctx);
            }
            Cmd::ToggleTheme => {
                let mut s = self.settings.clone();
                s.dark = !s.dark;
                self.apply_settings(s, ctx);
            }
            Cmd::ZoomReset => self.act(Action::Page(PageCmd::ZoomReset), ctx),
            Cmd::ZoomIn => self.act(Action::Page(PageCmd::ZoomIn), ctx),
            Cmd::ZoomOut => self.act(Action::Page(PageCmd::ZoomOut), ctx),
            Cmd::Fullscreen => self.act(Action::Fullscreen, ctx),
            Cmd::DevTools => {
                if let Some(w) = self.active_web() {
                    // SAFETY: llamada COM sobre un webview vivo.
                    let _ = unsafe { w.core().OpenDevToolsWindow() };
                }
            }
            Cmd::Stuff => self.act(Action::ToggleStuff, ctx),
            Cmd::History => self.stuff_open(Some(crate::stuff::View::History)),
            Cmd::Reload => self.reload_active(),
            Cmd::ForceReload if self.active_web().is_none() => self.reload_active(),
            Cmd::ForceReload => {
                if let Some(w) = self.active_web() {
                    // SAFETY: llamada COM sobre un webview vivo.
                    let _ = unsafe { w.core().CallDevToolsProtocolMethod(&HSTRING::from("Page.reload"), &HSTRING::from(r#"{"ignoreCache":true}"#), &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())))) };
                }
            }
            Cmd::Minimize => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
            Cmd::Maximize => {
                let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
            }
            Cmd::ReloadApp | Cmd::ForceReloadApp => self.glue_restart(ctx, Vec::new()),
            // Desactivados en el menú (ver `appmenu::Item::reason`).
            // Captura de un área de la página (chat: `chat/shot.rs`).
            // Visión también sobre el escritorio (fotografía la ventana entera).
            Cmd::Screenshot => self.chat_shot_start(),
            Cmd::ImportFiles => self.stuff_import_dialog(),
            Cmd::DefaultBrowser | Cmd::Invite | Cmd::ToggleAnnotations | Cmd::Adblocker | Cmd::HistorySwipe | Cmd::AppDevTools | Cmd::CheatSheet | Cmd::Changelog | Cmd::Feedback | Cmd::Shortcuts => {}
        }
    }
}
