//! Contextos (los `scopes` de Surf): cada pestaña no fijada pertenece a un contexto; la barra enseña las fijadas
//! (comunes) y las del contexto activo; cambiar de contexto cambia las pestañas, el escritorio, el fondo y el color, el
//! nombre del selector y el «contexto activo» que ven Mis cosas y el chat.
//!
//! Datos (una sola fuente para cada cosa):
//! - Contextos: `surf_store` (`spaces` de la SQLite de Surf), los mismos que enseña Mis cosas.
//! - Pestañas: `session.json` manda (guardado a prueba de cortes, ver `state::Session::save_bytes`); cada pestaña lleva
//!   su `scope` y su id de Surf (`sid`), y la sesión lleva `contexts` (contexto activo, última pestaña de cada contexto,
//!   contextos usados hace poco, escritorios abiertos). Cada vez que se guarda la sesión se copian las pestañas y ese
//!   estado en `horizon-idb.json` (almacén `tabs` y `localStorage`, como los deja Surf), dentro del mismo `SavedState`
//!   que usa el escritorio, que lo escribe.
//! - Una sesión antigua (sin `contexts`, p. ej. la que deja la importación) se migra al arrancar: ver `model::load`.
//!
//! Reglas: `model.rs` (con pruebas en `tests.rs`). Interfaz: `ui.rs` (selector, menús), `horizontal.rs` (pestañas
//! horizontales).
pub mod horizontal;
pub mod model;
#[cfg(test)]
mod tests;
pub mod ui;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use surf_store::{SpaceData, Store};

use crate::i18n::tr;
use crate::App;
use model::{CtxMeta, CtxSession, OnSwitch, Space, TabRec};

/// Surf descarga las pestañas del contexto que se deja a los 5 minutos (`Rc` en `shared.read.js`).
const UNLOAD_AFTER: Duration = Duration::from_secs(5 * 60);
/// Pila de pestañas cerradas (para devolver cada una a su contexto con Ctrl+Mayús+T).
const CLOSED_MAX: usize = 96;
/// Marca del desplegable del selector de contexto (`Dropdown::target`).
pub const SWITCHER_TARGET: u64 = 0xC7C7_0001;
/// Dato del botón «Cambiar» del toast de pestaña movida: marca | id de la pestaña.
pub const TOAST_SWITCH: u64 = 0xC7C7_5000_0000_0000;
/// «Abrir» en el aviso de ventana emergente bloqueada (los 16 bits bajos = cuál).
pub const TOAST_POPUP: u64 = 0xC7C7_6000_0000_0000;
/// Escritura de `horizon-idb.json` como mucho cada 3 s (puede pesar: lleva también los escritorios).
const IDB_EVERY: Duration = Duration::from_secs(3);

/// Id de pestaña como los de Surf: 10 caracteres en base 36.
pub fn new_sid() -> String {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(N.fetch_add(1, Ordering::Relaxed));
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    let mut x = h.finish();
    let abc = b"0123456789abcdefghijklmnopqrstuvwxyz";
    (0..10)
        .map(|_| {
            let c = abc[(x % 36) as usize] as char;
            x /= 36;
            c
        })
        .collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub struct Contexts {
    profile: PathBuf,
    store: Option<Store>,
    store_tried: bool,
    /// Contextos, en el orden de Mis cosas. Vacío si no hay almacén (entonces todo va al escritorio `$$default`).
    pub spaces: Vec<Space>,
    /// Contexto activo (`active-surf-scope`).
    pub active: Option<String>,
    pub meta: CtxMeta,
    /// Pestañas del contexto que se dejó, con la hora a la que se descargan (por `sid`).
    offload: HashMap<String, Instant>,
    /// `Stuff::gen` visto la última vez (si cambia, se recarga la lista de contextos).
    stuff_gen: u64,
    /// Contextos que ofrece el menú o desplegable abierto (el `arg` de la fila es su posición aquí).
    pub menu_ids: Vec<String>,
    /// Búsqueda del selector la última vez que se rellenó.
    pub switcher_query: Option<String>,
    /// Renombrar el contexto activo en el propio selector (texto, pedir foco).
    pub rename: Option<(String, bool)>,
    /// Pestañas cerradas: (url, contexto), la más reciente al final.
    closed: Vec<(String, Option<String>)>,
    /// Hay que poner el fondo del contexto activo (se hace en `ctx_frame`, que tiene el `egui::Context`).
    wall_pending: bool,
    /// Fondo puesto: `None` = aún ninguno; `Some(None)` = sin fondo.
    wall_applied: Option<Option<PathBuf>>,
    /// Caja del selector de contexto en este fotograma (soltar pestañas encima abre el escritorio).
    pub selector_rect: Option<egui::Rect>,
    /// Ya se cargó la sesión (antes no se guarda nada).
    pub ready: bool,
    /// `horizon-idb.json` tiene cambios en memoria sin escribir, y cuándo se escribió por última vez (se escribe como
    /// mucho cada `IDB_EVERY`: la sesión, que manda, ya se guardó; al salir se escribe siempre).
    idb_pending: bool,
    idb_written: Option<Instant>,
    /// La última escritura de `session.json` falló (se avisa una vez).
    save_failed: bool,
}

impl Contexts {
    pub fn new(profile: &Path) -> Self {
        Self {
            profile: profile.to_owned(),
            store: None,
            store_tried: false,
            spaces: Vec::new(),
            active: None,
            meta: CtxMeta::default(),
            offload: HashMap::new(),
            stuff_gen: u64::MAX,
            menu_ids: Vec::new(),
            switcher_query: None,
            rename: None,
            closed: Vec::new(),
            wall_pending: false,
            wall_applied: None,
            selector_rect: None,
            ready: false,
            idb_pending: false,
            idb_written: None,
            save_failed: false,
        }
    }

    pub fn store(&mut self) -> Option<&Store> {
        if !self.store_tried {
            self.store_tried = true;
            self.store = Store::open(&self.profile).ok();
        }
        self.store.as_ref()
    }

    /// Vuelve a leer la lista de contextos. `None` si no hay almacén (la lista anterior se conserva).
    pub fn reload(&mut self) -> Option<()> {
        let spaces = model::load_spaces(self.store()?)?;
        self.spaces = spaces;
        Some(())
    }

    pub fn space(&self, id: &str) -> Option<&Space> {
        self.spaces.iter().find(|s| s.id == id)
    }

    pub fn active(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// Duración de la descarga diferida (`SURF_CTX_UNLOAD_SECS` la acorta en pruebas).
    fn unload_after() -> Duration {
        std::env::var("SURF_CTX_UNLOAD_SECS").ok().and_then(|s| s.parse().ok()).map(Duration::from_secs).unwrap_or(UNLOAD_AFTER)
    }
}

impl App {
    pub(crate) fn tab_rec(&self, i: usize) -> TabRec {
        let t = &self.tabs[i];
        TabRec { sid: t.sid.clone(), url: t.url.clone(), title: t.title.clone(), custom_title: t.custom_title.clone(), pinned: t.pinned, scope: t.scope.clone() }
    }

    pub(crate) fn tab_recs(&self) -> Vec<TabRec> {
        (0..self.tabs.len()).map(|i| self.tab_rec(i)).collect()
    }

    /// ¿La pestaña `i` se ve en la barra (fijada o del contexto activo)?
    pub(crate) fn ctx_visible(&self, i: usize) -> bool {
        self.tabs.get(i).is_some_and(|t| t.pinned || t.scope.as_deref() == self.scopes.active())
    }

    /// Orden visual: fijadas + no fijadas del contexto activo.
    pub(crate) fn ctx_order(&self) -> Vec<usize> {
        model::visual_order(&self.tab_recs(), self.scopes.active())
    }

    /// Las fijadas no tienen contexto; una no fijada sin contexto (recién creada) entra en el activo.
    pub(crate) fn ctx_fixup(&mut self) {
        let active = self.scopes.active.clone();
        for t in &mut self.tabs {
            if t.pinned {
                t.scope = None;
            } else if t.scope.is_none() {
                t.scope = active.clone();
            }
        }
    }

    /// Escritorio del contexto activo.
    pub(crate) fn ctx_desktop_id(&self) -> String {
        model::desktop_id(self.scopes.active()).to_owned()
    }

    /// Emoji y nombre del contexto activo para el selector (sin almacén: los de los ajustes).
    pub(crate) fn ctx_label(&self) -> (String, String) {
        match self.scopes.active().and_then(|id| self.scopes.space(id)) {
            Some(s) => (s.emoji.clone(), s.name.clone()),
            // El nombre por defecto («Inicio») va en el idioma de la app; uno puesto por el usuario, tal cual.
            None if self.scopes.spaces.is_empty() => (self.settings.context_emoji.clone(), if self.settings.context_name == "Inicio" { crate::i18n::tr("Inicio").to_owned() } else { self.settings.context_name.clone() }),
            None => (String::new(), tr("Cambiar de contexto").to_owned()),
        }
    }

    // ───────────────────────── Arranque y sesión ─────────────────────────

    /// Al arrancar, con las pestañas ya creadas desde `session.json` (las `n` primeras) y las de `SURF_OPEN` detrás:
    /// les pone contexto e id, migra una sesión antigua, añade las de otros contextos que solo estaban en
    /// `horizon-idb.json` y aplica la regla de arranque de Surf. Devuelve `true` si hay que empezar en el escritorio.
    pub(crate) fn ctx_startup(&mut self, n: usize, opened: bool) -> bool {
        self.scopes.reload();
        let session = CtxSession::load(&self.profile).unwrap_or_default();
        let spaces = self.scopes.spaces.clone();
        let loaded = model::load(&session, self.desk.saved_state_mut().map(|s| &*s), &spaces);
        let same = loaded.tabs.len() >= n && (0..n).all(|k| loaded.tabs[k].url == self.tabs[k].url && loaded.tabs[k].pinned == self.tabs[k].pinned);
        if same {
            for (k, r) in loaded.tabs.iter().enumerate().take(n) {
                let t = &mut self.tabs[k];
                if !r.sid.is_empty() {
                    t.sid = r.sid.clone();
                }
                t.scope = r.scope.clone();
            }
            // Las añadidas por la migración van detrás de las de la sesión (y delante de las de `SURF_OPEN`).
            for (k, r) in loaded.tabs.iter().enumerate().skip(n) {
                let mut t = crate::state::Tab::new(self.next_id, &r.url);
                self.next_id += 1;
                t.title = r.title.clone();
                t.custom_title = r.custom_title.clone();
                t.sid = r.sid.clone();
                t.scope = r.scope.clone();
                self.tabs.insert(k, t);
            }
            if opened {
                self.active = self.tabs.len() - 1;
            }
        }
        if loaded.merged > 0 {
            self.mark(&format!("contextos: {} pestañas de otros contextos recuperadas de horizon-idb.json", loaded.merged));
        }
        self.scopes.meta = loaded.meta;
        self.scopes.active = self.scopes.meta.active_scope.clone();
        if self.scopes.active.is_none() && !spaces.is_empty() {
            self.scopes.active = model::default_scope(&spaces);
        }
        self.ctx_fixup();
        if !opened {
            self.active = loaded.active.min(self.tabs.len().saturating_sub(1));
        }
        // `SURF_OPEN`: la pestaña abierta entra en el contexto activo y se ve.
        let desk = self.ctx_desktop_id();
        self.desk.set_scope(&desk);
        self.scopes.wall_pending = false;
        self.scopes.ready = true;
        let n_ctx = self.tabs.iter().filter(|t| !t.pinned).map(|t| t.scope.clone()).collect::<std::collections::BTreeSet<_>>().len();
        self.mark(&format!("contextos: {} contextos, {} pestañas en {} contextos, activo {}", spaces.len(), self.tabs.len(), n_ctx, if self.scopes.active.is_some() { "sí" } else { "ninguno" }));
        // Regla de Surf: si la activa guardada es fijada o de otro contexto, escritorio. Y si el escritorio de este
        // contexto estaba abierto al salir, también.
        let opened_desks = if opened { Vec::new() } else { self.scopes.meta.opened_desktops.clone() };
        let on_desktop = model::starts_on_desktop(&self.tab_recs(), self.active, self.scopes.active(), &opened_desks);
        if let Some(t) = self.tabs.get(self.active).filter(|t| !t.pinned && !on_desktop) {
            let (sid, scope) = (t.sid.clone(), t.scope.clone());
            model::set_scoped_active(&mut self.scopes.meta.scoped_active, &sid, scope.as_deref());
        }
        on_desktop
    }

    /// Fondo del contexto activo: el de su escritorio; si lo declara pero falta el fichero, el fondo global
    /// (`wallpaper.*`); si no tiene, ninguno, salvo que ningún escritorio tenga fondo (perfil de un solo fondo).
    pub(crate) fn ctx_wallpaper_path(&mut self) -> Option<PathBuf> {
        let desk = self.ctx_desktop_id();
        let path = match self.desk.background_of(&desk) {
            Some(Some(p)) => Some(p),
            Some(None) => crate::wallpaper::find(&self.profile),
            None if self.desk.any_background() => None,
            None => crate::wallpaper::find(&self.profile),
        };
        self.scopes.wall_applied = Some(path.clone());
        path
    }

    /// Paleta que Surf guardó con el fondo del contexto activo.
    pub(crate) fn ctx_palette(&mut self) -> Option<Vec<[u8; 3]>> {
        let desk = self.ctx_desktop_id();
        self.desk.palette_for(&desk)
    }

    /// `save_session`: la sesión con contextos y la copia en `horizon-idb.json`.
    pub(crate) fn ctx_save_session(&mut self) {
        self.ctx_fixup();
        let tabs = self.tab_recs();
        self.scopes.meta.active_scope = self.scopes.active.clone();
        let s = model::to_session(&tabs, self.active, self.sidebar_hidden, self.kit.side_w, &self.scopes.meta);
        let saved = s.save(&self.profile);
        if !saved && !std::mem::replace(&mut self.scopes.save_failed, true) {
            self.mark("ERROR: no se puede escribir session.json");
            self.kit.toasts.error(tr("No se puede guardar la sesión en el disco"));
        } else if saved {
            self.scopes.save_failed = false;
        }
        if !self.scopes.ready {
            return;
        }
        let active_sid = self.tabs.get(self.active).filter(|_| !self.desk.visible()).map(|t| t.sid.clone());
        let meta = self.scopes.meta.clone();
        if let Some(st) = self.desk.saved_state_mut() {
            model::sync_state(st, &tabs, &meta, active_sid.as_deref(), &surf_store::time::now_iso(), now_ms());
            self.desk.mark_dirty();
            self.scopes.idb_pending = true;
            self.ctx_flush_idb(false);
        }
    }

    /// Escribe `horizon-idb.json` si hay cambios y ha pasado `IDB_EVERY` (o `force`).
    pub(crate) fn ctx_flush_idb(&mut self, force: bool) {
        if !self.scopes.idb_pending || !(force || self.scopes.idb_written.is_none_or(|t| t.elapsed() >= IDB_EVERY)) {
            return;
        }
        self.scopes.idb_pending = false;
        self.scopes.idb_written = Some(Instant::now());
        self.desk.mark_dirty();
        self.desk.flush();
    }

    // ───────────────────────── Cambio de contexto ─────────────────────────

    /// Efectos de entrar en un contexto (sin elegir pestaña): contexto activo, recientes, descargas diferidas,
    /// escritorio y fondo. Lo comparten el selector (`ctx_switch`) y activar una pestaña de otro contexto.
    fn ctx_enter_scope(&mut self, scope: Option<String>) {
        let prev = self.scopes.active.clone();
        self.ctx_track_desktop();
        if let Some(id) = &scope {
            model::push_last_used(&mut self.scopes.meta.last_used, id);
        }
        if prev == scope {
            return;
        }
        self.scopes.active = scope.clone();
        self.scopes.meta.active_scope = scope.clone();
        // Volver al contexto cancela sus descargas pendientes; las del que se deja se programan (5 min).
        let now = Instant::now();
        let after = Contexts::unload_after();
        for t in &self.tabs {
            if t.pinned {
                continue;
            }
            if t.scope == scope {
                self.scopes.offload.remove(&t.sid);
            } else if t.scope == prev && t.web.is_some() {
                self.scopes.offload.insert(t.sid.clone(), now + after);
            }
        }
        let desk = self.ctx_desktop_id();
        self.desk.set_scope(&desk);
        self.scopes.wall_pending = true;
        self.scopes.rename = None;
        self.placed = None;
        self.mark("contextos: cambio de contexto");
        self.touch_session();
    }

    /// Antes de activar la pestaña `i` (`makeActive`): si es de otro contexto, se cambia a él; y se apunta como la
    /// última usada de su contexto.
    pub(crate) fn ctx_on_activate(&mut self, i: usize) {
        self.ctx_fixup();
        let Some(t) = self.tabs.get(i) else { return };
        if t.pinned {
            return;
        }
        let (sid, scope) = (t.sid.clone(), t.scope.clone());
        if scope.as_deref() != self.scopes.active() {
            self.ctx_enter_scope(scope.clone());
        }
        model::set_scoped_active(&mut self.scopes.meta.scoped_active, &sid, scope.as_deref());
    }

    /// Cambiar de contexto desde el selector (`changeScope`): `None` = el de por defecto.
    pub(crate) fn ctx_switch(&mut self, scope: Option<String>) {
        let scope = scope.or_else(|| model::default_scope(&self.scopes.spaces));
        // Un contexto que no era «de navegación» pasa a serlo al usarlo (`ensureSpaceIsBrowsingContext`).
        if let Some(id) = &scope {
            if self.scopes.space(id).is_some_and(|s| !s.browsing) {
                if let Some(store) = self.scopes.store() {
                    let _ = store.patch_space(id, &[("useAsBrowsingContext", serde_json::json!(true))]);
                }
                self.scopes.reload();
                self.stuff.changed();
            }
        }
        self.ctx_fixup();
        self.ctx_track_desktop();
        let new_desk = model::desktop_id(scope.as_deref()).to_owned();
        let was_open = self.scopes.meta.opened_desktops.iter().any(|d| *d == new_desk);
        self.ctx_enter_scope(scope.clone());
        let recs = self.tab_recs();
        let cur = (!self.tabs.is_empty()).then_some(self.active);
        match model::pick_on_switch(&recs, cur, scope.as_deref(), &self.scopes.meta.scoped_active) {
            OnSwitch::Keep => {
                if was_open {
                    self.open_desktop();
                } else {
                    self.desk.close();
                }
            }
            OnSwitch::Activate { index, stored } => {
                self.active = index;
                self.tabs[index].last_active = Instant::now();
                model::set_scoped_active(&mut self.scopes.meta.scoped_active, &recs[index].sid, scope.as_deref());
                if stored && !was_open {
                    self.desk.close();
                } else {
                    self.open_desktop();
                }
            }
            OnSwitch::Desktop => self.open_desktop(),
        }
        self.placed = None;
        self.touch_session();
    }

    /// Apunta si el escritorio del contexto activo está a la vista (`opened-desktops`).
    fn ctx_track_desktop(&mut self) {
        let id = self.ctx_desktop_id();
        let list = &mut self.scopes.meta.opened_desktops;
        let has = list.iter().any(|d| *d == id);
        let vis = self.desk.visible();
        if vis && !has {
            list.push(id);
        } else if !vis && has {
            list.retain(|d| *d != id);
        } else {
            return;
        }
        self.touch_session();
    }

    /// Cada fotograma: lista de contextos al día (si Mis cosas cambió algo), contextos borrados, descargas
    /// diferidas, fondo pendiente y el buscador del selector.
    pub(crate) fn ctx_frame(&mut self, ctx: &egui::Context) {
        if self.stuff.gen != self.scopes.stuff_gen {
            self.scopes.stuff_gen = self.stuff.gen;
            let before: Vec<String> = self.scopes.spaces.iter().map(|s| s.id.clone()).collect();
            if self.scopes.reload().is_some() {
                self.ctx_spaces_changed(&before);
            }
        }
        self.ctx_fixup();
        if !self.scopes.offload.is_empty() {
            let now = Instant::now();
            let due: Vec<String> = self.scopes.offload.iter().filter(|(_, at)| **at <= now).map(|(s, _)| s.clone()).collect();
            for sid in due {
                self.scopes.offload.remove(&sid);
                if let Some(i) = self.tabs.iter().position(|t| t.sid == sid) {
                    let t = &self.tabs[i];
                    if !t.pinned && t.scope.as_deref() != self.scopes.active() && t.web.is_some() && self.saver_force(i, ctx) {
                        self.mark("contextos: pestaña del contexto anterior descargada");
                    }
                }
            }
            if let Some(next) = self.scopes.offload.values().min() {
                ctx.request_repaint_after(next.saturating_duration_since(now).max(Duration::from_millis(200)));
            }
        }
        if std::mem::take(&mut self.scopes.wall_pending) {
            let old = self.scopes.wall_applied.clone();
            let path = self.ctx_wallpaper_path();
            if old.as_ref() != Some(&path) {
                match path {
                    Some(p) => {
                        let max = (ctx.input(|i| i.max_texture_side) as u32).min(3840);
                        let pal = self.ctx_palette();
                        self.wall_rx = Some(crate::wallpaper::load_async(p, max, 2560.0, pal, ctx.clone()));
                    }
                    None => {
                        self.wall_rx = None;
                        self.wall = None;
                        self.retheme(ctx);
                    }
                }
            }
        }
        self.ctx_track_desktop();
        self.ctx_switcher_refresh();
        if self.scopes.idb_pending {
            self.ctx_flush_idb(false);
            ctx.request_repaint_after(IDB_EVERY);
        }
    }

    /// La lista de contextos cambió (Mis cosas creó, renombró o borró): como `validateActiveScope` y
    /// `deleteScopedTabs` de Surf, las pestañas de un contexto borrado se cierran y, si era el activo, se pasa al
    /// de por defecto.
    fn ctx_spaces_changed(&mut self, before: &[String]) {
        let gone: Vec<String> = before.iter().filter(|id| self.scopes.space(id).is_none()).cloned().collect();
        if gone.is_empty() {
            return;
        }
        let ids: Vec<u64> = self.tabs.iter().filter(|t| !t.pinned && t.scope.as_ref().is_some_and(|s| gone.contains(s))).map(|t| t.id).collect();
        for id in ids {
            if let Some(i) = self.tab_index(id) {
                self.ctx_remove_tab(i);
            }
        }
        self.scopes.meta.last_used.retain(|s| !gone.contains(s));
        self.scopes.meta.scoped_active.retain(|s| !s.scope_id.as_ref().is_some_and(|x| gone.contains(x)));
        if self.scopes.active.as_ref().is_some_and(|a| gone.contains(a)) {
            self.ctx_switch(None);
        }
        self.touch_session();
    }

    // ───────────────────────── Cerrar, recorrer, mover ─────────────────────────

    /// Quita la pestaña `i` sin más reglas (contexto borrado).
    fn ctx_remove_tab(&mut self, i: usize) {
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        let t = self.tabs.remove(i);
        self.scopes.offload.remove(&t.sid);
        self.scopes.meta.scoped_active.retain(|s| s.tab_id != t.sid);
        drop(t);
        self.active = active_id.and_then(|id| self.tab_index(id)).unwrap_or(0);
        self.placed = None;
    }

    /// `close_tab` (TabsManager.delete): la activa pasa a ser la siguiente en orden visual (fijadas + no fijadas
    /// del contexto) o, si era la última, la anterior; si no quedan no fijadas en el contexto, escritorio.
    pub(crate) fn ctx_close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.ctx_fixup();
        let order = self.ctx_order();
        let closing = self.tabs[i].id;
        let was_active = i == self.active;
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        self.scopes.closed.push((self.tabs[i].url.clone(), self.tabs[i].scope.clone()));
        if self.scopes.closed.len() > CLOSED_MAX {
            self.scopes.closed.remove(0);
        }
        self.life_closed(i);
        let sid = self.tabs[i].sid.clone();
        self.scopes.offload.remove(&sid);
        self.scopes.meta.scoped_active.retain(|s| s.tab_id != sid);
        let mut t = self.tabs.remove(i);
        self.plumb_park(t.id, t.web.take());
        drop(t);
        if self.tabs.is_empty() {
            self.active = 0;
        } else if was_active {
            match model::pick_after_close(&order, i) {
                Some(k) => {
                    self.active = k;
                    if let Some(t) = self.tabs.get(k).filter(|t| !t.pinned) {
                        let (sid, scope) = (t.sid.clone(), t.scope.clone());
                        model::set_scoped_active(&mut self.scopes.meta.scoped_active, &sid, scope.as_deref());
                    }
                }
                None => self.active = 0,
            }
        } else {
            self.active = active_id.filter(|id| *id != closing).and_then(|id| self.tab_index(id)).unwrap_or(0);
        }
        let any_scoped = self.tabs.iter().any(|t| !t.pinned && t.scope.as_deref() == self.scopes.active());
        if !any_scoped || (was_active && model::pick_after_close(&order, i).is_none()) {
            self.open_desktop();
        }
        self.placed = None;
        self.touch_session();
    }

    /// Ctrl+W sobre una fijada (`deleteActive`): no se cierra; se descarga y se salta a la siguiente en orden visual
    /// (o a la penúltima si era la última).
    pub(crate) fn ctx_close_pinned_active(&mut self) {
        let i = self.active;
        if let Some(t) = self.tabs.get_mut(i) {
            let (id, web) = (t.id, t.web.take());
            t.loading = false;
            self.plumb_park(id, web);
        }
        let order = self.ctx_order();
        let Some(pos) = order.iter().position(|&k| k == i) else { return };
        if pos + 1 < order.len() {
            self.activate(order[pos + 1]);
        } else if order.len() > 1 {
            self.activate(order[order.len() - 2]);
        } else {
            self.open_desktop();
        }
    }

    /// Ctrl+Tab / Ctrl+Mayús+Tab (`cycle`): no fijadas del contexto y luego fijadas, dando la vuelta.
    pub(crate) fn ctx_cycle(&mut self, forward: bool) {
        let order = model::cycle_order(&self.tab_recs(), self.scopes.active());
        if order.is_empty() {
            return;
        }
        let pos = order.iter().position(|&k| k == self.active && !self.desk.visible());
        let next = match (pos, forward) {
            (Some(p), true) => order[(p + 1) % order.len()],
            (Some(p), false) => order[(p + order.len() - 1) % order.len()],
            (None, true) => order[0],
            (None, false) => order[order.len() - 1],
        };
        self.activate(next);
    }

    /// Ctrl+2…9: la enésima en orden visual (`n` desde 0; Ctrl+1 es el escritorio). Más allá de la última, la última.
    pub(crate) fn ctx_select(&mut self, n: usize) {
        let order = self.ctx_order();
        if let Some(&i) = order.get(n.min(order.len().saturating_sub(1))) {
            self.activate(i);
        }
    }

    /// Ctrl+Mayús+T: la pestaña vuelve también a su contexto (Surf restaura el registro entero).
    pub(crate) fn ctx_reopen(&mut self) {
        let before = self.tabs.len();
        self.life_reopen();
        if self.tabs.len() == before {
            return;
        }
        let i = self.active;
        let url = self.tabs[i].url.clone();
        let Some(k) = self.scopes.closed.iter().rposition(|(u, _)| *u == url) else { return };
        let (_, scope) = self.scopes.closed.remove(k);
        let valid = scope.as_ref().is_some_and(|s| self.scopes.spaces.is_empty() || self.scopes.space(s).is_some());
        if !self.tabs[i].pinned && valid && scope != self.tabs[i].scope {
            self.tabs[i].scope = scope;
            self.activate(i);
        }
    }

    /// Botón de acción de un toast (desde `kit_show`): «Cambiar» activa la pestaña movida (y con ello su contexto).
    pub(crate) fn ctx_toast_action(&mut self, data: u64) {
        if data & 0xFFFF_F000_0000_0000 == TOAST_POPUP {
            self.open_blocked((data & 0xFFFF) as usize);
        }
        if data & 0xFFFF_F000_0000_0000 == TOAST_SWITCH {
            if let Some(i) = self.tab_index(data & !0xFFFF_F000_0000_0000) {
                self.activate(i);
            }
        }
    }

    /// «Mover pestaña al contexto» (`scopeTab`): si era la activa y el destino no es el contexto activo, se activa
    /// otra del contexto (o la primera fijada, o el escritorio). `follow` = luego se cambia a ese contexto (contexto
    /// recién creado).
    pub(crate) fn ctx_move_tab(&mut self, i: usize, scope: String, follow: bool) {
        if i >= self.tabs.len() {
            return;
        }
        let id = self.tabs[i].id;
        let target = Some(scope.clone());
        if i == self.active && !self.desk.visible() && target.as_deref() != self.scopes.active() {
            let order = self.ctx_order();
            let other = order.iter().copied().find(|&k| k != i && !self.tabs[k].pinned).or_else(|| order.iter().copied().find(|&k| k != i && self.tabs[k].pinned));
            match other {
                Some(k) => self.activate(k),
                None => self.open_desktop(),
            }
        }
        let Some(i) = self.tab_index(id) else { return };
        let sid = self.tabs[i].sid.clone();
        self.scopes.meta.scoped_active.retain(|s| s.tab_id != sid);
        self.tabs[i].pinned = false;
        self.tabs[i].scope = target;
        // Sus webviews siguen cargados: se descargan como las demás del contexto que no está a la vista.
        if self.tabs[i].web.is_some() && Some(scope.as_str()) != self.scopes.active() {
            self.scopes.offload.insert(sid, Instant::now() + Contexts::unload_after());
        }
        let name = self.scopes.space(&scope).map(|s| s.name.clone()).unwrap_or_default();
        let text = format!("{} {name}!", tr("Pestañas movidas a"));
        if follow {
            self.kit.toasts.success(text);
            self.activate(i);
        } else {
            // Surf: `success("Tabs moved to …!", {action: {label: "Switch", handler: makeActive(tab)}})`.
            self.kit.toasts.with_action(crate::kit::toast::ToastKind::Success, text, tr("Cambiar"), TOAST_SWITCH | id);
        }
        self.placed = None;
        self.touch_session();
    }

    /// Crea un contexto de navegación (`createNewBrowsingSpace`) y devuelve su id.
    pub(crate) fn ctx_create(&mut self, name: &str) -> Option<String> {
        let mut data = SpaceData::named(name);
        data.set("useAsBrowsingContext", serde_json::json!(true));
        let id = match self.scopes.store().map(|s| s.create_space(&data)) {
            Some(Ok(s)) => s.id,
            _ => {
                self.kit.toasts.error(tr("No se ha podido crear el contexto"));
                return None;
            }
        };
        self.scopes.reload();
        self.stuff.changed();
        self.scopes.stuff_gen = self.stuff.gen;
        Some(id)
    }

    /// «Nuevo contexto» del selector o del menú de la barra: se crea, se cambia a él y se pone a renombrar.
    pub(crate) fn ctx_new_and_switch(&mut self) {
        let Some(id) = self.ctx_create(tr("Nuevo contexto")) else { return };
        self.ctx_switch(Some(id));
        self.kit.toasts.success(tr("¡Nuevo contexto creado!"));
        let (_, name) = self.ctx_label();
        self.scopes.rename = Some((name, true));
    }

    /// Guarda el nombre editado en el selector.
    pub(crate) fn ctx_rename_commit(&mut self) {
        let Some((text, _)) = self.scopes.rename.take() else { return };
        let Some(id) = self.scopes.active.clone() else { return };
        let name = text.trim();
        if name.is_empty() || self.scopes.space(&id).is_some_and(|s| s.name == name) {
            return;
        }
        if let Some(store) = self.scopes.store() {
            let _ = store.rename_space(&id, name);
        }
        self.scopes.reload();
        self.stuff.changed();
        self.scopes.stuff_gen = self.stuff.gen;
    }
}
