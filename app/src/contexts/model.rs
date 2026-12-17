//! Lógica de contextos sin interfaz (con pruebas en `tests.rs`): lista de contextos, qué pestañas se ven, qué pestaña
//! se activa al cambiar de contexto o al cerrar, la sesión con contextos (`session.json`), la migración de una sesión
//! antigua y la copia de las pestañas en `horizon-idb.json` (el `tabs` de IndexedDB y el `localStorage` de Surf).
//!
//! Reglas de Surf (`shared.read.js`, `TabsManager`): `unpinnedTabs` = no fijadas con `scopeId === activeScopeId`;
//! las fijadas son de todos los contextos (`pinTab` quita el `scopeId`, `unpinTab` pone el activo); `changeScope`
//! activa la última pestaña usada del contexto (`scoped-active-tabs`) o, si no hay, la primera del contexto y enseña
//! el escritorio; `last-used-scopes` guarda los 15 últimos.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

use surf_store::{SavedState, SavedTab as IdbTab, Store};

/// Escritorio que se usa cuando no hay contexto (`activeScopeId === null`).
pub const DEFAULT_DESKTOP: &str = "$$default";
/// `last-used-scopes`: Surf guarda 15.
pub const LAST_USED_MAX: usize = 15;

/// Un contexto de la lista (lo que hace falta para pintarlo y elegirlo).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub emoji: String,
    pub colors: Option<[String; 2]>,
    pub pinned: bool,
    /// `useAsBrowsingContext === true`: sale en el selector de contexto.
    pub browsing: bool,
    pub default: bool,
}

/// Contextos del almacén en el orden de Mis cosas (fijados por posición y luego el resto), sin los temporales.
pub fn load_spaces(store: &Store) -> Option<Vec<Space>> {
    let s = store.sorted_spaces().ok()?;
    Some(
        s.pinned
            .iter()
            .chain(s.unpinned.iter())
            .filter(|sp| !sp.is_temp() && !sp.data.built_in())
            .map(|sp| Space {
                id: sp.id.clone(),
                name: sp.name().to_owned(),
                emoji: sp.data.emoji().unwrap_or_default().to_owned(),
                colors: sp.data.colors(),
                pinned: sp.data.pinned(),
                browsing: sp.data.use_as_browsing_context() == Some(true),
                default: sp.data.is_default(),
            })
            .collect(),
    )
}

/// `changeScope(null)`: el contexto por defecto o, si no hay, el primero.
pub fn default_scope(spaces: &[Space]) -> Option<String> {
    spaces.iter().find(|s| s.default).or_else(|| spaces.first()).map(|s| s.id.clone())
}

/// Id del escritorio de un contexto.
pub fn desktop_id(scope: Option<&str>) -> &str {
    scope.unwrap_or(DEFAULT_DESKTOP)
}

/// Orden del selector de contexto. Sin búsqueda: solo los contextos de navegación, los usados hace poco primero.
/// Con búsqueda: todos los que contienen el texto, los de navegación primero (como `SpaceSwitcher` de Surf).
pub fn switcher_order(spaces: &[Space], last_used: &[String], query: &str) -> Vec<usize> {
    let rank = |i: &usize| last_used.iter().position(|u| *u == spaces[*i].id).unwrap_or(usize::MAX);
    let q = query.trim().to_lowercase();
    let mut v: Vec<usize> = if q.is_empty() {
        (0..spaces.len()).filter(|&i| spaces[i].browsing).collect()
    } else {
        (0..spaces.len()).filter(|&i| spaces[i].name.to_lowercase().contains(&q)).collect()
    };
    v.sort_by_key(rank);
    if !q.is_empty() {
        v.sort_by_key(|&i| !spaces[i].browsing);
    }
    v
}

/// `lastUsedScopes.update`: el nuevo delante, sin repetidos, 15 como mucho.
pub fn push_last_used(list: &mut Vec<String>, id: &str) {
    list.retain(|x| x != id);
    list.insert(0, id.to_owned());
    list.truncate(LAST_USED_MAX);
}

/// Lo mínimo de una pestaña para estas reglas (se saca de `state::Tab`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TabRec {
    pub sid: String,
    pub url: String,
    pub title: String,
    pub custom_title: String,
    pub pinned: bool,
    pub scope: Option<String>,
}

/// Regla de arranque de Surf: se abre la pestaña activa guardada, salvo que sea fijada o de otro contexto (o no
/// haya ninguna): entonces, escritorio. También si el escritorio del contexto estaba a la vista al salir
/// (`opened-desktops`).
pub fn starts_on_desktop(tabs: &[TabRec], active_tab: usize, scope: Option<&str>, opened_desktops: &[String]) -> bool {
    let desk = desktop_id(scope);
    tabs.get(active_tab).is_none_or(|t| t.pinned || t.scope.as_deref() != scope) || opened_desktops.iter().any(|d| d == desk)
}

/// Orden visual: fijadas y luego las no fijadas del contexto activo.
pub fn visual_order(tabs: &[TabRec], active: Option<&str>) -> Vec<usize> {
    let pinned = (0..tabs.len()).filter(|&i| tabs[i].pinned);
    let scoped = (0..tabs.len()).filter(|&i| !tabs[i].pinned && tabs[i].scope.as_deref() == active);
    pinned.chain(scoped).collect()
}

/// Orden de Ctrl+Tab (`cycle` de Surf): primero las no fijadas del contexto y luego las fijadas.
pub fn cycle_order(tabs: &[TabRec], active: Option<&str>) -> Vec<usize> {
    let scoped = (0..tabs.len()).filter(|&i| !tabs[i].pinned && tabs[i].scope.as_deref() == active);
    let pinned = (0..tabs.len()).filter(|&i| tabs[i].pinned);
    scoped.chain(pinned).collect()
}

/// Qué hacer con la pestaña activa al cambiar de contexto (`changeScope`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnSwitch {
    /// La activa es fijada (o ya es del contexto nuevo): se queda.
    Keep,
    /// Activar esta pestaña; `stored` = era la última usada del contexto (si no, además se enseña el escritorio).
    Activate { index: usize, stored: bool },
    /// El contexto no tiene pestañas: escritorio.
    Desktop,
}

pub fn pick_on_switch(tabs: &[TabRec], active_tab: Option<usize>, new_scope: Option<&str>, scoped_active: &[ScopedActive]) -> OnSwitch {
    let cur = active_tab.and_then(|i| tabs.get(i));
    if cur.is_some_and(|t| t.pinned || (new_scope.is_some() && t.scope.as_deref() == new_scope)) {
        return OnSwitch::Keep;
    }
    let in_scope = |t: &TabRec| !t.pinned && t.scope.as_deref() == new_scope;
    let stored = scoped_active
        .iter()
        .find(|s| s.scope_id.as_deref() == new_scope)
        .and_then(|s| tabs.iter().position(|t| t.sid == s.tab_id && in_scope(t)));
    if let Some(index) = stored {
        return OnSwitch::Activate { index, stored: true };
    }
    match tabs.iter().position(in_scope) {
        Some(index) => OnSwitch::Activate { index, stored: false },
        None => OnSwitch::Desktop,
    }
}

/// Pestaña que pasa a ser activa al cerrar la activa `closed` (índices de antes de quitarla): la siguiente en orden
/// visual o, si era la última, la anterior. Devuelve el índice DESPUÉS de quitarla.
pub fn pick_after_close(order: &[usize], closed: usize) -> Option<usize> {
    let pos = order.iter().position(|&k| k == closed)?;
    let rest: Vec<usize> = order.iter().copied().filter(|&k| k != closed).collect();
    let k = *rest.get(pos.min(rest.len().checked_sub(1)?))?;
    Some(if k > closed { k - 1 } else { k })
}

/// Entrada de `scoped-active-tabs` (misma forma que en el `localStorage` de Surf).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopedActive {
    #[serde(rename = "tabId")]
    pub tab_id: String,
    #[serde(rename = "scopeId", default)]
    pub scope_id: Option<String>,
}

/// `addTabToScopedActiveTabs`: una por contexto.
pub fn set_scoped_active(list: &mut Vec<ScopedActive>, sid: &str, scope: Option<&str>) {
    list.retain(|s| s.scope_id.as_deref() != scope && s.tab_id != sid);
    list.push(ScopedActive { tab_id: sid.to_owned(), scope_id: scope.map(str::to_owned) });
}

// ───────────────────────── Sesión ─────────────────────────

/// Pestaña de `session.json` con contexto. Mismas claves que `state::SavedTab` más `scope` y `sid`: una sesión nueva
/// se sigue pudiendo leer como `state::Session` (las claves de más se ignoran).
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct CtxTab {
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub custom_title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sid: String,
}

/// Estado de los contextos dentro de `session.json`. Que exista marca una sesión ya migrada.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct CtxMeta {
    #[serde(default)]
    pub active_scope: Option<String>,
    #[serde(default)]
    pub scoped_active: Vec<ScopedActive>,
    #[serde(default)]
    pub last_used: Vec<String>,
    /// `opened-desktops`: escritorios que estaban a la vista al salir de su contexto.
    #[serde(default)]
    pub opened_desktops: Vec<String>,
}

/// `session.json` con contextos (superconjunto de `state::Session`).
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct CtxSession {
    pub tabs: Vec<CtxTab>,
    pub active: usize,
    #[serde(default)]
    pub sidebar_hidden: bool,
    #[serde(default)]
    pub sidebar_width: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contexts: Option<CtxMeta>,
}

impl CtxSession {
    /// Carga con el mismo orden de respaldo que `state::Session::load` (principal, `.bak`, `.tmp`), así se lee el
    /// mismo fichero que leyó la aplicación.
    pub fn load(profile: &Path) -> Option<Self> {
        let p = crate::state::Session::path(profile);
        [p.clone(), p.with_extension("json.bak"), p.with_extension("json.tmp")]
            .iter()
            .find_map(|f| std::fs::read(f).ok().and_then(|b| serde_json::from_slice::<Self>(&b).ok()))
    }
    pub fn save(&self, profile: &Path) -> bool {
        serde_json::to_vec_pretty(self).is_ok_and(|bytes| crate::state::Session::save_bytes(profile, &bytes))
    }
}

/// Lee un valor del `localStorage` de Surf que se guarda como JSON dentro de una cadena (o ya como JSON).
fn ls_json(state: &SavedState, key: &str) -> Option<Value> {
    match state.local_storage.get(key)? {
        Value::String(s) => serde_json::from_str(s).ok(),
        v => Some(v.clone()),
    }
}

/// Cadena simple del `localStorage` (`active-surf-scope`, `activeTabId`), sin comillas.
fn ls_str(state: &SavedState, key: &str) -> Option<String> {
    let s = state.local_storage_str(key)?.trim_matches('"').to_owned();
    (!s.is_empty() && s != "null").then_some(s)
}

/// Resultado de cargar las pestañas: la lista (en orden), el estado y qué índice era el activo.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Loaded {
    pub tabs: Vec<TabRec>,
    pub meta: CtxMeta,
    pub active: usize,
    /// Pestañas añadidas desde `horizon-idb.json` (otros contextos) en la migración.
    pub merged: usize,
}

/// Contexto válido: existe en la lista (o no hay lista, sin almacén: entonces se acepta tal cual).
fn valid_scope(spaces: &[Space], id: Option<&str>) -> bool {
    match id {
        Some(id) => spaces.is_empty() || spaces.iter().any(|s| s.id == id),
        None => spaces.is_empty(),
    }
}

/// Lee la sesión: si ya tiene contextos, tal cual; si es antigua (sin `contexts`), la migra: las no fijadas pasan al
/// contexto activo de `horizon-idb.json` (o al de por defecto), se les busca su id de Surf, y se añaden las pestañas
/// de los demás contextos que solo estaban en `horizon-idb.json` (lo que deja una importación).
pub fn load(session: &CtxSession, state: Option<&SavedState>, spaces: &[Space]) -> Loaded {
    match &session.contexts {
        Some(meta) => {
            let mut meta = meta.clone();
            if !valid_scope(spaces, meta.active_scope.as_deref()) {
                meta.active_scope = default_scope(spaces);
            }
            let tabs = session
                .tabs
                .iter()
                .map(|t| TabRec { sid: t.sid.clone(), url: t.url.clone(), title: t.title.clone(), custom_title: t.custom_title.clone(), pinned: t.pinned, scope: if t.pinned { None } else { t.scope.clone() } })
                .collect();
            Loaded { tabs, meta, active: session.active, merged: 0 }
        }
        None => migrate(session, state, spaces),
    }
}

fn migrate(session: &CtxSession, state: Option<&SavedState>, spaces: &[Space]) -> Loaded {
    let empty = SavedState::default();
    let st = state.unwrap_or(&empty);
    let ls_scope = ls_str(st, "active-surf-scope");
    let active = if ls_scope.is_some() && valid_scope(spaces, ls_scope.as_deref()) { ls_scope } else { default_scope(spaces) };
    let live: Vec<&IdbTab> = st.tabs.iter().filter(|t| !t.archived).collect();
    let mut used: Vec<&str> = Vec::new();
    let mut tabs: Vec<TabRec> = Vec::new();
    for t in &session.tabs {
        let scope = if t.pinned { None } else { t.scope.clone().or_else(|| active.clone()) };
        let sid = if !t.sid.is_empty() {
            t.sid.clone()
        } else {
            live.iter()
                .find(|x| !used.contains(&x.id.as_str()) && x.pinned == t.pinned && x.location() == Some(t.url.as_str()) && (t.pinned || x.scope_id == scope))
                .map(|x| x.id.clone())
                .unwrap_or_else(super::new_sid)
        };
        used.push(live.iter().find(|x| x.id == sid).map(|x| x.id.as_str()).unwrap_or(""));
        tabs.push(TabRec { sid, url: t.url.clone(), title: t.title.clone(), custom_title: t.custom_title.clone(), pinned: t.pinned, scope });
    }
    // Pestañas de los demás contextos (solo de contextos que existen), por su `index` como las ordena Surf.
    let mut others: Vec<&&IdbTab> = live
        .iter()
        .filter(|x| !x.pinned && !used.contains(&x.id.as_str()) && x.scope_id.is_some() && x.scope_id != active)
        .filter(|x| spaces.is_empty() || spaces.iter().any(|s| Some(&s.id) == x.scope_id.as_ref()))
        .filter(|x| (x.tab_type.is_empty() || x.tab_type == "page") && x.location().is_some_and(|u| !u.is_empty()))
        .collect();
    others.sort_by_key(|x| x.index);
    let merged = others.len();
    for x in others {
        let custom = x.extra.get("customTitle").and_then(Value::as_str).unwrap_or_default().to_owned();
        tabs.push(TabRec { sid: x.id.clone(), url: x.location().unwrap_or_default().to_owned(), title: x.title.clone(), custom_title: custom, pinned: false, scope: x.scope_id.clone() });
    }
    let sids: Vec<&str> = tabs.iter().map(|t| t.sid.as_str()).collect();
    let scoped_active: Vec<ScopedActive> = ls_json(st, "scoped-active-tabs")
        .and_then(|v| serde_json::from_value::<Vec<ScopedActive>>(v).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|s| sids.contains(&s.tab_id.as_str()))
        .collect();
    let strings = |key: &str| -> Vec<String> { ls_json(st, key).and_then(|v| serde_json::from_value::<Vec<String>>(v).ok()).unwrap_or_default() };
    let mut last_used: Vec<String> = strings("last-used-scopes").into_iter().filter(|s| valid_scope(spaces, Some(s))).collect();
    last_used.truncate(LAST_USED_MAX);
    let meta = CtxMeta { active_scope: active, scoped_active, last_used, opened_desktops: strings("opened-desktops") };
    Loaded { tabs, meta, active: session.active, merged }
}

/// Sesión a guardar.
pub fn to_session(tabs: &[TabRec], active: usize, sidebar_hidden: bool, sidebar_width: f32, meta: &CtxMeta) -> CtxSession {
    CtxSession {
        tabs: tabs.iter().map(|t| CtxTab { url: t.url.clone(), title: t.title.clone(), pinned: t.pinned, custom_title: t.custom_title.clone(), scope: if t.pinned { None } else { t.scope.clone() }, sid: t.sid.clone() }).collect(),
        active,
        sidebar_hidden,
        sidebar_width,
        contexts: Some(meta.clone()),
    }
}

/// Copia las pestañas y el estado de los contextos en `horizon-idb.json` (almacén `tabs` y `localStorage`), conservando
/// lo que la aplicación no conoce de cada pestaña (pila del historial, marcadores…). `active_sid` = `activeTabId`.
pub fn sync_state(state: &mut SavedState, tabs: &[TabRec], meta: &CtxMeta, active_sid: Option<&str>, now_iso: &str, now_ms: i64) {
    let mut old: Vec<IdbTab> = std::mem::take(&mut state.tabs);
    let mut out: Vec<IdbTab> = Vec::with_capacity(tabs.len());
    // `index` creciente en el orden de la lista, dentro de cada clase (Surf ordena por él).
    let (mut prev_pin, mut prev_un) = (i64::MIN, i64::MIN);
    for t in tabs {
        let mut x = match old.iter().position(|o| o.id == t.sid) {
            Some(k) => old.swap_remove(k),
            None => IdbTab {
                id: t.sid.clone(),
                created_at: Some(now_iso.to_owned()),
                updated_at: Some(now_iso.to_owned()),
                index: if t.pinned { 0 } else { now_ms },
                tab_type: "page".into(),
                initial_location: Some(t.url.clone()),
                current_history_index: -1,
                ..Default::default()
            },
        };
        let scope = if t.pinned { None } else { t.scope.clone() };
        let changed = x.pinned != t.pinned || x.scope_id != scope || x.title != t.title || x.current_location.as_deref() != Some(t.url.as_str());
        x.pinned = t.pinned;
        x.scope_id = scope;
        x.title = t.title.clone();
        x.current_location = Some(t.url.clone());
        if x.tab_type.is_empty() {
            x.tab_type = "page".into();
        }
        if t.custom_title.is_empty() {
            x.extra.shift_remove("customTitle");
        } else {
            x.extra.insert("customTitle".into(), json!(t.custom_title));
        }
        let prev = if t.pinned { &mut prev_pin } else { &mut prev_un };
        if x.index <= *prev {
            x.index = *prev + 1;
        }
        *prev = x.index;
        if changed {
            x.updated_at = Some(now_iso.to_owned());
        }
        out.push(x);
    }
    // Las que no son páginas (otros tipos que la aplicación no muestra) se conservan; las páginas que ya no están, no.
    out.extend(old.into_iter().filter(|o| !(o.tab_type.is_empty() || o.tab_type == "page")));
    state.tabs = out;
    let ls = &mut state.local_storage;
    ls.insert("active-surf-scope".into(), meta.active_scope.clone().map(Value::String).unwrap_or(Value::Null));
    ls.insert("activeTabId".into(), json!(active_sid.unwrap_or("")));
    ls.insert("scoped-active-tabs".into(), json!(serde_json::to_string(&meta.scoped_active).unwrap_or_else(|_| "[]".into())));
    ls.insert("last-used-scopes".into(), json!(serde_json::to_string(&meta.last_used).unwrap_or_else(|_| "[]".into())));
    ls.insert("opened-desktops".into(), json!(serde_json::to_string(&meta.opened_desktops).unwrap_or_else(|_| "[]".into())));
}
