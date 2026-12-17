//! Extensiones del navegador (WebView2 con `AreBrowserExtensionsEnabled`): botón de la barra superior con la lista
//! de Surf, emergentes de las acciones, página de opciones en pestaña, activar/desactivar/quitar, instalar y
//! actualizar desde la Chrome Web Store. Fuente única de la lista: `registry` (carpetas `<perfil>/ext/<id>` +
//! `<perfil>/extensions.json`); el motor (`engine`) se sincroniza con ella.
pub mod crx;
pub mod engine;
pub mod install;
pub mod manifest;
pub mod popup;
pub mod registry;
mod ui;
pub mod zip;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::Rect;

use crate::i18n::tr;
use crate::App;
use engine::EngineEvent;
use install::Staged;
use registry::Installed;

const STORE_JS: &str = include_str!("../../assets/ext/store.js");
const SHIM_JS: &str = include_str!("../../assets/ext/shim.js");
/// «Añadir extensión» de Surf: abre la tienda en una pestaña.
pub const STORE_URL: &str = "https://chromewebstore.google.com/category/extensions";

/// Script de página para la Chrome Web Store (botón «Añadir a Surf» en la ficha de una extensión).
pub fn store_script() -> String {
    STORE_JS.replace("Añadir a Surf", tr("Añadir a Surf"))
}

/// ¿La URL es una ficha de la Chrome Web Store? (solo desde ahí se acepta la petición de instalar).
fn is_store_url(url: &str) -> bool {
    let rest = url.strip_prefix("https://").unwrap_or("");
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    matches!(host, "chromewebstore.google.com" | "chrome.google.com")
}

struct Job {
    rx: Receiver<(String, Result<Staged, String>)>,
    toast: u64,
    /// Comprobación de actualización: si no hay versión nueva, no se pregunta nada.
    update: bool,
}

pub struct Exts {
    pub list: Vec<Installed>,
    seen_gen: u64,
    pub engine: engine::Engine,
    /// Ya llegó la lista del motor y se puede sincronizar.
    listed: bool,
    adding: HashSet<String>,
    /// Instalaciones/actualizaciones cuya carga en el motor hay que anunciar: id → texto del aviso.
    announce: HashMap<String, String>,
    /// Botón de extensiones (último fotograma) y desplegable abierto.
    pub button: Rect,
    pub popover: bool,
    popover_rect: Option<Rect>,
    popover_opened: Option<Instant>,
    pub popup: Option<popup::Popup>,
    pending_popup: Option<usize>,
    ignore_focus_until: Option<Instant>,
    icons: HashMap<String, Option<egui::TextureHandle>>,
    jobs: Vec<Job>,
    pub confirm: Option<Staged>,
    confirm_rect: Option<Rect>,
}

impl Exts {
    pub fn new(profile: PathBuf, repaint: egui::Context) -> Self {
        let list = registry::list(&profile);
        Self {
            list,
            seen_gen: registry::generation(),
            engine: engine::Engine::new(repaint),
            listed: false,
            adding: HashSet::new(),
            announce: HashMap::new(),
            button: Rect::NOTHING,
            popover: false,
            popover_rect: None,
            popover_opened: None,
            popup: None,
            pending_popup: None,
            ignore_focus_until: None,
            icons: HashMap::new(),
            jobs: Vec::new(),
            confirm: None,
            confirm_rect: None,
        }
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.list.iter().position(|e| e.id == id || e.runtime_id == id)
    }
}

impl App {
    /// Clic en el botón de extensiones de la barra superior.
    pub(crate) fn ext_button(&mut self, rect: Rect) {
        self.ext.button = rect;
        if self.ext.popup.is_some() {
            self.ext.popup = None;
            return;
        }
        self.ext.popover = !self.ext.popover;
        self.ext.popover_opened = Some(Instant::now());
        if self.ext.popover {
            self.ext.list = registry::list(&self.profile);
            self.kit.tips.hide();
        }
    }

    /// La página ha cogido el foco (clic en la web): se cierran el desplegable y el emergente.
    pub(crate) fn ext_web_focus(&mut self) {
        if self.ext.ignore_focus_until.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.ext.popover = false;
        self.ext.popup = None;
    }

    /// Mensaje de una página (`surf-ext-…`). Solo la Chrome Web Store puede pedir instalar, y siempre lo confirma el usuario.
    pub(crate) fn ext_ipc(&mut self, msg: &str, page_url: &str) {
        let Some(id) = msg.strip_prefix("surf-ext-add:") else { return };
        if !is_store_url(page_url) || !crx::valid_id(id) {
            self.mark(&format!("ext: petición de instalar rechazada (origen o id no válidos): {}", page_url.split('?').next().unwrap_or("")));
            return;
        }
        self.ext_install(id, false);
    }

    /// Descarga y prepara una extensión de la tienda; al terminar se enseñan sus permisos para confirmar.
    pub(crate) fn ext_install(&mut self, id: &str, update: bool) {
        if self.ext.jobs.len() > 4 || self.ext.confirm.is_some() {
            self.kit.toasts.warning(tr("Termina antes la instalación en curso"));
            return;
        }
        let toast = self.kit.toasts.loading(if update { tr("Buscando actualización…") } else { tr("Descargando extensión…") });
        let rx = install::start(self.profile.clone(), id.to_owned(), self.ext.engine.prodversion(), self.web_repaint());
        self.ext.jobs.push(Job { rx, toast, update });
        self.mark(&format!("ext: descarga de {id} ({})", if update { "actualización" } else { "instalación" }));
    }

    fn web_repaint(&self) -> egui::Context {
        self.ext.engine_repaint()
    }

    /// Abre el emergente de la extensión `i` (o sus opciones si no tiene, o avisa).
    pub(crate) fn ext_activate(&mut self, i: usize) {
        let Some(e) = self.ext.list.get(i) else { return };
        if !e.enabled {
            self.kit.toasts.info(tr("La extensión está desactivada"));
            return;
        }
        if e.manifest.popup.is_some() {
            self.ext.pending_popup = Some(i);
            self.ext.popover = false;
        } else if e.manifest.options.is_some() {
            self.ext.popover = false;
            self.ext_options(i);
        } else {
            // `action.onClicked` no se puede disparar: WebView2 no tiene API para ello.
            self.kit.toasts.info(tr("Esta extensión no tiene ventana emergente en Surf"));
        }
    }

    pub(crate) fn ext_options(&mut self, i: usize) {
        let Some(e) = self.ext.list.get(i) else { return };
        let Some(page) = e.manifest.options.clone() else { return };
        let url = format!("chrome-extension://{}/{}", e.runtime_id, page);
        self.new_tab(&url, true);
    }

    fn ext_set_enabled(&mut self, i: usize, on: bool) {
        let Some(e) = self.ext.list.get(i) else { return };
        if registry::set_enabled(&self.profile, &e.id, on).is_err() {
            self.kit.toasts.error(tr("No se pudo guardar el cambio"));
        }
    }

    fn ext_uninstall(&mut self, i: usize) {
        let Some(e) = self.ext.list.get(i).cloned() else { return };
        match registry::uninstall(&self.profile, &e.id) {
            Ok(_) => {
                self.kit.toasts.success(tr("Extensión desinstalada"));
            }
            Err(_) => {
                self.kit.toasts.error(tr("No se pudo desinstalar la extensión."));
            }
        }
    }

    /// Acciones del menú contextual de un icono (llegan desde `kit_action`).
    pub(crate) fn ext_action(&mut self, id: &str, arg: u64) {
        let i = arg as usize;
        match id {
            "ext.options" => {
                self.ext.popover = false;
                self.ext_options(i);
            }
            "ext.update" => {
                if let Some(id) = self.ext.list.get(i).map(|e| e.id.clone()) {
                    self.ext_install(&id, true);
                }
            }
            "ext.disable" => self.ext_set_enabled(i, false),
            "ext.enable" => self.ext_set_enabled(i, true),
            "ext.uninstall" => self.ext_uninstall(i),
            _ => {}
        }
    }

    /// Cada fotograma (después de `command_bar`, antes de `kit_show`): motor, descargas, emergente y flotantes.
    pub(crate) fn ext_show(&mut self, ctx: &egui::Context, parent: &eframe::EmbeddedViews, full: Rect) {
        self.ext_engine(ctx);
        self.ext_jobs();
        self.ext_popup(ctx, parent, full);
        self.ext_popover_ui(ctx, full);
        self.ext_confirm_ui(ctx, full);
    }

    fn ext_engine(&mut self, _ctx: &egui::Context) {
        if !self.ext.engine.attached() {
            let core = self.tabs.iter().find_map(|t| t.web.as_ref()).map(|w| w.core()).or_else(|| self.spare.as_ref().map(|(_, w)| w.core()));
            if let Some(core) = core {
                self.ext.engine.attach(&core, self.web.environment().as_ref());
            }
        }
        let events: Vec<EngineEvent> = self.ext.engine.events.borrow_mut().drain(..).collect();
        let mut resync = false;
        for ev in events {
            match ev {
                EngineEvent::Listed(l) => {
                    // Las que no salen de `ext/` son del propio motor (Edge trae dos de serie) o restos de antes.
                    let ours = registry::list(&self.profile).iter().map(|e| e.runtime_id.clone()).collect::<HashSet<_>>();
                    let other: Vec<&str> = l.iter().map(|(id, _)| id.as_str()).filter(|id| !ours.contains(*id)).collect();
                    self.mark(&format!("ext: el motor ya tiene {} extensiones ({} de las carpetas; otras: {})", l.len(), l.len() - other.len(), if other.is_empty() { "ninguna".to_string() } else { other.join(", ") }));
                    self.ext.listed = true;
                    resync = true;
                }
                EngineEvent::Added(id, rid) => {
                    self.ext.adding.remove(&id);
                    let sig = self.ext.list.iter().find(|e| e.id == id).map(|e| e.signature()).unwrap_or_default();
                    registry::record_loaded(&self.profile, &id, &rid, &sig);
                    self.mark(&format!("ext: cargada {id}{}", if id != rid { format!(" (id en el motor: {rid})") } else { String::new() }));
                    if let Some(text) = self.ext.announce.remove(&id) {
                        self.kit.toasts.success(text);
                    }
                    resync = true;
                }
                EngineEvent::AddFailed(id, err) => {
                    self.ext.adding.remove(&id);
                    self.mark(&format!("ext: ERROR al cargar {id}: {err}"));
                    if self.ext.announce.remove(&id).is_some() {
                        self.kit.toasts.error(tr("No se pudo cargar la extensión"));
                    }
                }
                EngineEvent::Removed(id) => self.mark(&format!("ext: quitada del motor {id}")),
                EngineEvent::Enabled(id, on) => self.mark(&format!("ext: {id} {}", if on { "activada" } else { "desactivada" })),
                EngineEvent::Failed(e) => self.mark(&format!("ext: ERROR {e}")),
            }
        }
        let gen = registry::generation();
        if gen != self.ext.seen_gen {
            self.ext.seen_gen = gen;
            resync = true;
        }
        if resync {
            self.ext_reconcile();
        }
    }

    /// Hace que el motor tenga exactamente las extensiones de las carpetas, en su estado y versión.
    fn ext_reconcile(&mut self) {
        self.ext.list = registry::list(&self.profile);
        if self.ext.popup.as_ref().is_some_and(|p| self.ext.list.iter().all(|e| e.runtime_id != p.ext_id || !e.enabled)) {
            self.ext.popup = None;
        }
        if !self.ext.listed {
            return;
        }
        let st = registry::load_state(&self.profile);
        let mut wanted = HashSet::new();
        for e in &self.ext.list {
            wanted.insert(e.runtime_id.clone());
            if self.ext.adding.contains(&e.id) {
                continue;
            }
            let stale = st.loaded.get(&e.id).is_some_and(|s| *s != e.signature());
            match self.ext.engine.is_enabled(&e.runtime_id) {
                None => {
                    self.ext.adding.insert(e.id.clone());
                    self.ext.engine.add(&e.id, &e.dir);
                }
                Some(_) if stale => {
                    self.ext.adding.insert(e.id.clone());
                    self.ext.engine.add(&e.id, &e.dir);
                }
                Some(on) if on != e.enabled => self.ext.engine.enable(&e.runtime_id, e.enabled),
                Some(_) => {}
            }
        }
        // Lo que cargamos nosotros alguna vez y ya no está en las carpetas (desinstalada desde Ajustes o desde aquí).
        // Las extensiones propias del motor (visor de PDF de Edge, etc.) no se tocan.
        let ours: HashSet<String> = st.loaded.keys().map(|id| st.aliases.get(id).cloned().unwrap_or_else(|| id.clone())).collect();
        let gone: Vec<String> = self.ext.engine.loaded.borrow().keys().filter(|id| !wanted.contains(*id) && ours.contains(*id)).cloned().collect();
        let mut st = st;
        for id in gone {
            self.ext.engine.remove(&id);
            let folder = st.aliases.iter().find(|(_, r)| **r == id).map(|(f, _)| f.clone()).unwrap_or_else(|| id.clone());
            st.loaded.remove(&folder);
            st.aliases.remove(&folder);
            let _ = registry::save_state(&self.profile, &st);
        }
    }

    fn ext_jobs(&mut self) {
        let mut i = 0;
        while i < self.ext.jobs.len() {
            let Ok((id, res)) = self.ext.jobs[i].rx.try_recv() else {
                i += 1;
                continue;
            };
            let job = self.ext.jobs.remove(i);
            match res {
                Err(e) => {
                    self.mark(&format!("ext: {id}: {e}"));
                    self.kit.toasts.update(job.toast, crate::kit::toast::ToastKind::Error, format!("{} {e}", tr("No se pudo instalar:")));
                }
                Ok(s) => {
                    self.mark(&format!("ext: {id} preparada v{} (instalada: {:?})", s.manifest.version, s.installed_version));
                    let newer = s.installed_version.as_deref().is_none_or(|old| install::newer(&s.manifest.version, old));
                    if job.update && !newer {
                        install::discard(&s);
                        self.kit.toasts.update(job.toast, crate::kit::toast::ToastKind::Success, tr("La extensión ya está al día"));
                        continue;
                    }
                    // Actualización sin permisos nuevos: directa, como Chrome. Si pide más, se pregunta.
                    let old_warn = self.ext.list.iter().find(|e| e.id == id).map(|e| manifest::warnings(&e.manifest)).unwrap_or_default();
                    let more = s.warnings.iter().any(|w| !old_warn.contains(w));
                    self.kit.toasts.dismiss(job.toast);
                    if s.installed_version.is_some() && !more {
                        self.ext_commit(s);
                    } else {
                        self.ext.confirm = Some(s);
                    }
                }
            }
        }
    }

    /// Instala lo preparado (el usuario ya aceptó o es una actualización sin permisos nuevos).
    pub(crate) fn ext_commit(&mut self, s: Staged) {
        let text = match &s.installed_version {
            Some(_) => format!("{} {}", tr("Actualizada a la versión"), s.manifest.version),
            None => format!("{} «{}»", tr("Extensión añadida:"), s.manifest.name),
        };
        match install::commit(&self.profile, &s) {
            Ok(_) => {
                // Nueva: activada. La carga en el motor la hace la sincronización (y entonces se avisa).
                let _ = registry::set_enabled(&self.profile, &s.id, true);
                self.ext.announce.insert(s.id.clone(), text);
                if !self.ext.engine.attached() {
                    self.kit.toasts.info(tr("La extensión se cargará al abrir una página"));
                }
            }
            Err(e) => {
                install::discard(&s);
                self.mark(&format!("ext: no se pudo instalar {}: {e}", s.id));
                self.kit.toasts.error(tr("No se pudo instalar la extensión"));
            }
        }
    }

    fn ext_popup(&mut self, ctx: &egui::Context, parent: &eframe::EmbeddedViews, full: Rect) {
        if let Some(i) = self.ext.pending_popup.take() {
            self.ext.popup = None;
            if let Some(e) = self.ext.list.get(i).cloned() {
                let page = e.manifest.popup.clone().unwrap_or_default();
                let url = format!("chrome-extension://{}/{}", e.runtime_id, page);
                // Pestaña que mira el usuario (con el escritorio a la vista no hay ninguna).
                let target = (!self.desk.visible()).then(|| self.tabs.get(self.active)).flatten().filter(|t| t.web.is_some());
                let cfg = match target {
                    Some(t) => {
                        let nth = self.tabs.iter().filter(|o| o.web.is_some() && o.url == t.url && o.id < t.id).count();
                        serde_json::json!({ "url": t.url, "nth": nth })
                    }
                    None => serde_json::json!({}),
                };
                let shim = SHIM_JS.replace("/*SURF_CFG*/null", &cfg.to_string());
                self.ext.ignore_focus_until = Some(Instant::now() + Duration::from_millis(1000));
                let anchor = egui::pos2(self.ext.button.left(), self.ext.button.bottom() + 4.0);
                match popup::create(&mut self.web, parent, &e.runtime_id, &url, shim, anchor, ctx.clone()) {
                    Ok(p) => {
                        // WebView2 da por «ventana con foco» al webview recién creado: para el service worker de la
                        // extensión la pestaña activa sería el emergente. Se devuelve el foco a la pestaña del usuario
                        // mientras el emergente carga y pregunta; el emergente lo recibe después (`popup::tick`).
                        if let Some(w) = target.and_then(|t| t.web.as_ref()) {
                            w.focus();
                        }
                        self.mark(&format!("ext: emergente de {} → {}", e.id, crate::short_url(&url)));
                        self.ext.popup = Some(p);
                    }
                    Err(err) => {
                        self.mark(&format!("ext: ERROR emergente {}: {err}", e.id));
                        self.kit.toasts.error(tr("No se pudo abrir la extensión"));
                    }
                }
            }
        }
        let Some(p) = &mut self.ext.popup else { return };
        p.tick(ctx, full);
        let opened = p.take_opened();
        let mut close = p.should_close() || !opened.is_empty();
        // Clic en la interfaz fuera del emergente (el propio emergente es otra ventana: egui no ve sus clics).
        let ppp = ctx.pixels_per_point();
        let rect = p.rect(ppp);
        let pressed = ctx.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
        if let Some(pos) = pressed {
            if !rect.is_some_and(|r| r.contains(pos)) && !self.ext.button.contains(pos) {
                close = true;
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if close {
            if let Some(p) = self.ext.popup.take() {
                self.mark(&format!("ext: emergente de {} cerrado", p.ext_id));
            }
        }
        for url in opened {
            self.new_tab(&url, true);
        }
    }

    /// Órdenes del control de pruebas: `{"ext":"open"}`, `"popup:<id>"`, `"close"`, `"options:<id>"`,
    /// `"enable:<id>"`, `"disable:<id>"`, `"install:<id>"`, `"update:<id>"`, `"confirm"`, `"cancel"`, `"list"`.
    pub(crate) fn ext_test(&mut self, cmd: &str) {
        let (op, arg) = cmd.split_once(':').unwrap_or((cmd, ""));
        let idx = self.ext.find(arg);
        match (op, idx) {
            ("open", _) => {
                if self.ext.button == Rect::NOTHING {
                    self.ext.button = Rect::from_min_size(egui::pos2(78.1, 7.0), egui::vec2(32.0, 32.0));
                }
                let b = self.ext.button;
                self.ext_button(b);
            }
            ("popup", Some(i)) => {
                if self.ext.button == Rect::NOTHING {
                    self.ext.button = Rect::from_min_size(egui::pos2(78.1, 7.0), egui::vec2(32.0, 32.0));
                }
                self.ext_activate(i);
            }
            ("close", _) => {
                self.ext.popup = None;
                self.ext.popover = false;
            }
            ("options", Some(i)) => self.ext_options(i),
            ("enable", Some(i)) => self.ext_set_enabled(i, true),
            ("disable", Some(i)) => self.ext_set_enabled(i, false),
            ("uninstall", Some(i)) => self.ext_uninstall(i),
            ("install", _) if crx::valid_id(arg) => self.ext_install(arg, false),
            ("update", Some(i)) => {
                let id = self.ext.list[i].id.clone();
                self.ext_install(&id, true);
            }
            ("confirm", _) => {
                if let Some(s) = self.ext.confirm.take() {
                    self.ext_commit(s);
                }
            }
            ("cancel", _) => {
                if let Some(s) = self.ext.confirm.take() {
                    install::discard(&s);
                }
            }
            ("list", _) => {
                let rows: Vec<String> = self
                    .ext
                    .list
                    .iter()
                    .map(|e| format!("{} «{}» v{} carpeta:{} motor:{:?}", e.id, e.manifest.name, e.manifest.version, if e.enabled { "on" } else { "off" }, self.ext.engine.is_enabled(&e.runtime_id)))
                    .collect();
                let popup = self.ext.popup.as_ref().map(|p| format!("{} {:?}", p.ext_id, p.size()));
                let confirm = self.ext.confirm.as_ref().map(|s| format!("{} v{} avisos={:?}", s.id, s.manifest.version, s.warnings));
                self.mark(&format!("ext: LISTA motor={} [{}] emergente={popup:?} confirmar={confirm:?}", self.ext.engine.version, rows.join(" | ")));
            }
            _ => self.mark(&format!("ext: orden de prueba desconocida: {cmd}")),
        }
    }
}

impl Exts {
    fn engine_repaint(&self) -> egui::Context {
        self.engine.repaint()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn store_origin_check() {
        assert!(super::is_store_url("https://chromewebstore.google.com/detail/x/abcdefghijklmnopabcdefghijklmnop"));
        assert!(!super::is_store_url("https://chromewebstore.google.com.evil.example/detail"));
        assert!(!super::is_store_url("http://chromewebstore.google.com/detail"));
        assert!(!super::is_store_url("https://evil.example/?u=https://chromewebstore.google.com/"));
    }
}
