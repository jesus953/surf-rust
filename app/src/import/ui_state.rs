//! Estado de la interfaz de Surf: escritorios y pestañas (IndexedDB «HorizonDatabase» + localStorage de la partición
//! `surf-app-session`), leídos sin conexión de una copia instantánea de sus carpetas LevelDB.
//!
//! Salidas en el destino:
//! - `horizon-idb.json`: lo mismo que exporta `tools/export-idb.js` (`{version, stores, localStorage}`), que es lo
//!   que lee el escritorio con `surf_store::load_desktops`. Lleva TODAS las pestañas de todos los contextos.
//! - `session.json`: las pestañas que la aplicación sabe mostrar hoy (fijadas + las del contexto activo).
//! - `wallpaper.<ext>`: el fondo del escritorio del contexto activo.
use std::path::{Path, PathBuf};

use serde_json::Value;
use surf_store::{SavedState, Store};

use super::ledger::{self, Decision};
use super::{idb, snapshot, Category, CategoryReport, Ctx, Status};
use crate::state::{SavedTab, Session};

const APP_PARTITION: &str = "surf-app-session";
/// Partición de las pestañas (`persist:horizon`).
const TAB_PARTITION: &str = "horizon";

/// Copia la IndexedDB (con sus blobs) y el localStorage de la interfaz y los lee.
fn read_horizon(ctx: &Ctx) -> Result<idb::Horizon, String> {
    let (idb_src, ls_src) = idb::horizon_paths(ctx.src());
    if !idb_src.is_dir() {
        return Err("el perfil no tiene la base de la interfaz de Surf (IndexedDB)".into());
    }
    let work = ctx.tmp.path().join("horizon");
    let (idb_copy, ls_copy) = (work.join("file__0.indexeddb.leveldb"), work.join("ls"));
    snapshot::snapshot_leveldb(&idb_src, &idb_copy).map_err(|e| format!("no se pudo copiar la IndexedDB de Surf: {e}"))?;
    // Los valores de más de 64 KiB viven en archivos aparte.
    let blob_src = idb_src.with_file_name("file__0.indexeddb.blob");
    if blob_src.is_dir() {
        for (rel, _) in snapshot::walk(&blob_src).map_err(|e| e.to_string())? {
            snapshot::copy_file(&blob_src.join(&rel), &work.join("file__0.indexeddb.blob").join(&rel), |_| {}).map_err(|e| format!("no se pudo copiar un blob de IndexedDB: {e}"))?;
        }
    }
    if ls_src.is_dir() {
        snapshot::snapshot_leveldb(&ls_src, &ls_copy).map_err(|e| format!("no se pudo copiar el localStorage de Surf: {e}"))?;
    } else {
        std::fs::create_dir_all(&ls_copy).map_err(|e| e.to_string())?;
    }
    let h = idb::read_horizon_from(&idb_copy, &ls_copy);
    let _ = std::fs::remove_dir_all(&work);
    h
}

/// ¿Sabe la aplicación abrir esta dirección en una pestaña?
fn is_web_url(url: &str) -> bool {
    ["http://", "https://", "file://", "about:"].iter().any(|p| url.starts_with(p))
}

/// Contexto activo según el localStorage de Surf.
fn active_scope(state: &SavedState) -> String {
    state.local_storage_str("active-surf-scope").filter(|s| !s.is_empty()).unwrap_or("$$default").to_owned()
}

/// Pestaña activa del contexto: `scoped-active-tabs` (lista de `{tabId, scopeId}`) o, si no, `activeTabId`.
fn active_tab_id(state: &SavedState, scope: &str) -> Option<String> {
    let scoped = state.local_storage_str("scoped-active-tabs").and_then(|s| serde_json::from_str::<Value>(s).ok());
    let from_scope = scoped.as_ref().and_then(Value::as_array).and_then(|l| l.iter().find(|e| e["scopeId"].as_str() == Some(scope))).and_then(|e| e["tabId"].as_str()).map(str::to_owned);
    from_scope.or_else(|| state.local_storage_str("activeTabId").map(str::to_owned))
}

/// Sesión de la aplicación a partir del estado de Surf: fijadas (en su orden) y después las del contexto activo.
/// Devuelve también cuántas pestañas se dejaron fuera por no ser páginas web.
pub fn session_from(state: &SavedState, sidebar_width: Option<f32>) -> (Session, usize) {
    let scope = active_scope(state);
    let active_id = active_tab_id(state, &scope);
    let mut tabs = Vec::new();
    let (mut active, mut skipped) = (None, 0);
    let in_scope = state.tabs_in_scope(&scope);
    for t in state.pinned_tabs().into_iter().chain(in_scope) {
        let url = t.location().unwrap_or_default();
        if t.tab_type != "page" || !is_web_url(url) {
            skipped += 1;
            continue;
        }
        if active_id.as_deref() == Some(t.id.as_str()) {
            active = Some(tabs.len());
        }
        tabs.push(SavedTab { url: url.to_owned(), title: t.title.clone(), pinned: t.pinned, custom_title: String::new() });
    }
    // Sin pestaña activa conocida: la última no fijada (la aplicación arranca en el escritorio si es una fijada).
    let active = active.or_else(|| tabs.iter().rposition(|t| !t.pinned)).unwrap_or(0);
    (Session { tabs, active, sidebar_hidden: false, sidebar_width: sidebar_width.unwrap_or(0.0) }, skipped)
}

pub(crate) fn import(ctx: &mut Ctx) -> Vec<CategoryReport> {
    ctx.stage(Category::Desktops, "Leyendo escritorios y pestañas…");
    let horizon = match read_horizon(ctx) {
        Ok(h) => h,
        Err(e) => return vec![CategoryReport::failed(Category::Desktops, e.clone()), CategoryReport::failed(Category::Tabs, e.clone()), CategoryReport::failed(Category::Wallpaper, e)],
    };
    let state = match SavedState::from_json(&horizon.json.to_string()) {
        Ok(s) => s,
        Err(e) => {
            let e = format!("el estado de la interfaz no se entiende: {e}");
            return vec![CategoryReport::failed(Category::Desktops, e.clone()), CategoryReport::failed(Category::Tabs, e.clone()), CategoryReport::failed(Category::Wallpaper, e)];
        }
    };
    let mut out = Vec::new();

    // --- Escritorios (y, dentro del mismo archivo, todas las pestañas de todos los contextos) ---
    let cards: usize = state.desktops.iter().map(|d| d.items.len()).sum();
    let with_bg = state.desktops.iter().filter(|d| d.background_resource_id().is_some()).count();
    let mut desktops = CategoryReport::new(Category::Desktops, Status::Imported).count("escritorios", state.desktops.len()).count("tarjetas", cards).count("con_fondo", with_bg).count("pestañas_en_el_archivo", state.tabs.len());
    if horizon.unreadable > 0 {
        desktops.notes.push(format!("{} registros de IndexedDB no se pudieron leer", horizon.unreadable));
    }
    let mut desktops_ours = true;
    if ctx.wants(Category::Desktops) || ctx.wants(Category::Tabs) {
        match state.to_json() {
            Ok(text) => match ctx.put_file("desktops", "horizon-idb.json", text.as_bytes()) {
                Ok(put) => {
                    desktops.status = put.status();
                    desktops_ours = put != super::Put::Kept;
                    if put == super::Put::Kept {
                        desktops.notes.push("la copia ya tiene sus propios escritorios y se conservan".into());
                    }
                }
                Err(e) => desktops = CategoryReport::failed(Category::Desktops, e),
            },
            Err(e) => desktops = CategoryReport::failed(Category::Desktops, format!("no se pudo generar horizon-idb.json: {e}")),
        }
    }
    out.push(desktops);

    // --- Pestañas de la sesión ---
    let sidebar_width = state.local_storage_str("panelSize-vertical-sidebar").and_then(|s| s.parse::<f32>().ok()).filter(|w| *w >= 100.0 && *w <= 1000.0);
    ctx.sidebar_width = sidebar_width;
    let scope = active_scope(&state);
    let (session, skipped) = session_from(&state, sidebar_width);
    let pinned = session.tabs.iter().filter(|t| t.pinned).count();
    let other_scopes = state.tabs.iter().filter(|t| !t.pinned && !t.archived && t.scope_id.as_deref() != Some(scope.as_str())).count();
    let mut tabs = CategoryReport::new(Category::Tabs, Status::Imported).count("pestañas", session.tabs.len()).count("fijadas", pinned).count("del_contexto_activo", session.tabs.len() - pinned).count("de_otros_contextos", other_scopes).count("archivadas", state.tabs.iter().filter(|t| t.archived).count());
    if skipped > 0 {
        tabs.notes.push(format!("{skipped} pestañas no son páginas web (vistas internas de Surf) y no se abren"));
    }
    if other_scopes > 0 {
        tabs.notes.push(format!("{other_scopes} pestañas de otros contextos quedan guardadas en horizon-idb.json: aparecerán cuando la aplicación cambie de contexto"));
    }
    if ctx.wants(Category::Tabs) {
        match serde_json::to_vec_pretty(&session).map_err(|e| e.to_string()).and_then(|bytes| ctx.put_file("session", "session.json", &bytes)) {
            Ok(put) => {
                tabs.status = put.status();
                if put == super::Put::Kept {
                    tabs.notes.push("la copia ya tiene su propia sesión de pestañas y se conserva".into());
                }
            }
            Err(e) => tabs = CategoryReport::failed(Category::Tabs, e),
        }
    }
    out.push(tabs);

    // --- Contexto activo (nombre y emoji) y fondo ---
    let store = ctx.data_profile.as_deref().and_then(|p| Store::open_read_only(p).ok());
    let space = store.as_ref().and_then(|s| if scope == "$$default" { s.default_space().ok().flatten() } else { s.get_space(&scope).ok().flatten() });
    let contexts = store.as_ref().and_then(|s| s.list_spaces().ok()).map_or(0, |l| l.len());
    if let Some(sp) = &space {
        ctx.context = Some((sp.name().to_owned(), sp.data.emoji().unwrap_or_default().to_owned()));
    }
    let mut wall = CategoryReport::new(Category::Wallpaper, Status::Skipped).count("contextos", contexts).count("contexto_activo_encontrado", space.is_some());
    if ctx.wants(Category::Wallpaper) {
        let background = state.desktop(&scope).and_then(|d| d.background_resource_id()).map(str::to_owned);
        wall = apply_wallpaper(ctx, wall, background.as_deref(), desktops_ours);
    }
    out.push(wall);
    out
}

/// Archivo de imagen del fondo: el recurso en el perfil de Surf o, si falta, la copia que guarda el parche de Surf
/// (`surf-fixes-desktop-bg.<ext>`, con su clave en `surf-fixes-desktop-bg.json`).
fn wallpaper_source(src: &Path, resource_id: &str) -> Option<PathBuf> {
    // Un id de recurso es un UUID: nada de separadores de ruta.
    if resource_id.is_empty() || !resource_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let direct = src.join("sffs_backend").join("resources").join(resource_id);
    if direct.is_file() {
        return Some(direct);
    }
    let meta: Value = serde_json::from_slice(&std::fs::read(src.join("surf-fixes-desktop-bg.json")).ok()?).ok()?;
    if meta["key"].as_str() != Some(resource_id) {
        return None;
    }
    ["jpg", "png", "webp"].iter().map(|e| src.join(format!("surf-fixes-desktop-bg.{e}"))).find(|p| p.is_file())
}

fn apply_wallpaper(ctx: &mut Ctx, mut r: CategoryReport, background: Option<&str>, desktops_ours: bool) -> CategoryReport {
    if !desktops_ours {
        // El fondo va con los escritorios: si la copia conserva los suyos, también su fondo.
        r.status = Status::Kept;
        r.notes.push("se conserva el fondo de la copia (sus escritorios no se han sustituido)".into());
        return r;
    }
    let current_file = crate::wallpaper::find(ctx.dest());
    let current = current_file.as_deref().and_then(ledger::sha_file);
    let source_file = background.and_then(|id| wallpaper_source(ctx.src(), id));
    if background.is_some() && source_file.is_none() {
        r.status = Status::Partial;
        r.notes.push("el escritorio activo tiene fondo, pero su imagen no está en el perfil de Surf".into());
        return r;
    }
    // Huella de lo que habría que dejar: la de la imagen, o «sin-fondo».
    let wanted = source_file.as_deref().and_then(ledger::sha_file).unwrap_or_else(|| "sin-fondo".into());
    let dest_now = current.clone().or_else(|| ctx.ledger.artifacts.get("wallpaper").filter(|a| a.written == "sin-fondo").map(|a| a.written.clone()));
    r.counts.insert("escritorio_activo_con_fondo".into(), background.is_some().into());
    match ledger::decide(ctx.ledger.artifacts.get("wallpaper"), dest_now.as_deref(), &wanted, Some(&wanted), ctx.opts.existing) {
        Decision::Unchanged => {
            ctx.ledger.record("wallpaper", &wanted, &wanted);
            r.status = Status::Unchanged;
        }
        Decision::Keep => {
            r.status = Status::Kept;
            r.notes.push("la copia ya tiene un fondo propio y se conserva".into());
        }
        Decision::Write { existed, .. } => {
            r.status = if existed { Status::Updated } else { Status::Imported };
            if source_file.is_none() && current.is_none() {
                // Ni Surf ni la copia tienen fondo.
                r.status = Status::Skipped;
            }
            if !ctx.dry() {
                // `apply_wallpaper` (escritorio) deja el fondo anterior como `wallpaper.prev.<ext>`: no hace falta respaldo.
                let applied = crate::desktop::apply_wallpaper(ctx.dest(), source_file.as_deref());
                if source_file.is_some() && applied.is_none() {
                    return CategoryReport::failed(Category::Wallpaper, "no se pudo copiar la imagen de fondo (¿formato no reconocido?)");
                }
                ctx.ledger.record("wallpaper", &wanted, &wanted);
            }
        }
    }
    r
}

/// Lo que guarda cada sitio en el navegador además de las cookies. No se importa: aquí solo se cuenta para el informe.
pub(crate) fn site_storage_summary(ctx: &mut Ctx) -> CategoryReport {
    ctx.stage(Category::SiteStorage, "Contando los datos locales de los sitios…");
    let part = ctx.src().join("Partitions").join(TAB_PARTITION);
    let count_dirs = |dir: &Path, suffix: &str| -> usize {
        std::fs::read_dir(dir).map(|rd| rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("http") && e.file_name().to_string_lossy().ends_with(suffix)).count()).unwrap_or(0)
    };
    let indexeddb = count_dirs(&part.join("IndexedDB"), ".indexeddb.leveldb");
    let service_workers = part.join("Service Worker").is_dir();
    let (mut origins, mut keys) = (0usize, 0usize);
    let ls_src = part.join("Local Storage").join("leveldb");
    if ls_src.is_dir() {
        let copy = ctx.tmp.path().join("site-ls");
        if snapshot::snapshot_leveldb(&ls_src, &copy).is_ok() {
            if let Ok(all) = idb::read_local_storage(&copy) {
                for (origin, m) in &all {
                    if origin.starts_with("http") {
                        origins += 1;
                        keys += m.len();
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&copy);
    }
    let mut r = CategoryReport::new(Category::SiteStorage, Status::NotImported).count("sitios_con_localStorage", origins).count("claves_de_localStorage", keys).count("sitios_con_IndexedDB", indexeddb).count("hay_service_workers", service_workers);
    r.notes.push("localStorage, IndexedDB, service workers y caché de cada sitio se quedan en Surf: los sitios que guardan ahí su sesión (en vez de en cookies) pedirán entrar otra vez".into());
    let _ = APP_PARTITION;
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(tabs: Value, ls: Value) -> SavedState {
        SavedState::from_json(&serde_json::json!({"version": 80, "stores": {"desktop": [], "tabs": tabs}, "localStorage": ls}).to_string()).unwrap()
    }

    fn tab(id: &str, url: &str, pinned: bool, index: i64, scope: Option<&str>) -> Value {
        serde_json::json!({"id": id, "title": format!("t-{id}"), "type": "page", "pinned": pinned, "archived": false, "index": index, "currentLocation": url, "initialLocation": url, "scopeId": scope})
    }

    #[test]
    fn session_takes_pinned_then_active_scope_in_order() {
        let tabs = serde_json::json!([
            tab("b", "https://b.test/", false, 200, Some("ctx1")),
            tab("p2", "https://p2.test/", true, 1, None),
            tab("a", "https://a.test/", false, 100, Some("ctx1")),
            tab("otro", "https://otro.test/", false, 50, Some("ctx2")),
            tab("p1", "https://p1.test/", true, 0, None),
            tab("interna", "surf://resource/x", false, 150, Some("ctx1")),
            serde_json::json!({"id": "arch", "title": "", "type": "page", "pinned": false, "archived": true, "index": 10, "currentLocation": "https://arch.test/", "scopeId": "ctx1"}),
        ]);
        let ls = serde_json::json!({"active-surf-scope": "ctx1", "activeTabId": "otro", "scoped-active-tabs": "[{\"tabId\":\"b\",\"scopeId\":\"ctx1\"},{\"tabId\":\"otro\",\"scopeId\":\"ctx2\"}]", "panelSize-vertical-sidebar": "300"});
        let st = state(tabs, ls);
        let (s, skipped) = session_from(&st, Some(300.0));
        let urls: Vec<&str> = s.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(urls, ["https://p1.test/", "https://p2.test/", "https://a.test/", "https://b.test/"]);
        assert_eq!(s.tabs.iter().map(|t| t.pinned).collect::<Vec<_>>(), [true, true, false, false]);
        assert_eq!((s.active, skipped, s.sidebar_width), (3, 1, 300.0));
        assert_eq!(s.tabs[2].title, "t-a");
    }

    #[test]
    fn session_without_known_active_tab_or_scope() {
        let st = state(serde_json::json!([tab("p", "https://p.test/", true, 0, None), tab("x", "https://x.test/", false, 5, Some("$$default"))]), serde_json::json!({}));
        let (s, _) = session_from(&st, None);
        assert_eq!((s.tabs.len(), s.active), (2, 1));
        let (empty, _) = session_from(&state(serde_json::json!([]), serde_json::json!({})), None);
        assert_eq!((empty.tabs.len(), empty.active), (0, 0));
    }

    #[test]
    fn wallpaper_source_rejects_paths() {
        let t = snapshot::TempDir::new(&std::env::temp_dir(), "wall").unwrap();
        assert!(wallpaper_source(t.path(), "..\\..\\algo").is_none());
        assert!(wallpaper_source(t.path(), "").is_none());
        std::fs::create_dir_all(t.path().join("sffs_backend").join("resources")).unwrap();
        std::fs::write(t.path().join("sffs_backend").join("resources").join("abc-123"), b"x").unwrap();
        assert!(wallpaper_source(t.path(), "abc-123").is_some());
        // Copia del parche de Surf como reserva.
        std::fs::write(t.path().join("surf-fixes-desktop-bg.json"), br#"{"key":"def-456","url":"file:///x"}"#).unwrap();
        std::fs::write(t.path().join("surf-fixes-desktop-bg.jpg"), b"y").unwrap();
        assert!(wallpaper_source(t.path(), "def-456").is_some_and(|p| p.ends_with("surf-fixes-desktop-bg.jpg")));
        assert!(wallpaper_source(t.path(), "zzz-999").is_none());
    }
}
