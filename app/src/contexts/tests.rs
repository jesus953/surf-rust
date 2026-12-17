//! Pruebas de los contextos (reglas puras de `model.rs`; no abren ventanas ni tocan el perfil del usuario).
use super::model::*;
use serde_json::json;
use surf_store::SavedState;

fn tab(sid: &str, pinned: bool, scope: Option<&str>) -> TabRec {
    TabRec { sid: sid.into(), url: format!("https://{sid}.test/"), title: sid.to_uppercase(), custom_title: String::new(), pinned, scope: scope.map(str::to_owned) }
}

fn space(id: &str, browsing: bool, default: bool) -> Space {
    Space { id: id.into(), name: format!("Ctx {id}"), emoji: String::new(), colors: None, pinned: false, browsing, default }
}

/// Carpeta temporal propia de cada prueba (se borra al acabar).
struct Tmp(std::path::PathBuf);
impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("surf-ctx-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Estado de `horizon-idb.json` como lo deja Surf: dos contextos con pestañas, una fijada y el `localStorage`.
fn idb() -> SavedState {
    let v = json!({
        "version": 1,
        "stores": {
            "desktop": [{"id": "A", "items": []}, {"id": "B", "items": []}],
            "tabs": [
                {"id": "pin1", "pinned": true, "index": 1, "title": "P", "type": "page", "currentLocation": "https://pin.test/", "historyStackIds": ["h1"], "currentHistoryIndex": 0},
                {"id": "a1", "pinned": false, "index": 100, "title": "A1", "type": "page", "currentLocation": "https://a1.test/", "scopeId": "A", "historyStackIds": [], "currentHistoryIndex": -1},
                {"id": "b2", "pinned": false, "index": 300, "title": "B2", "type": "page", "initialLocation": "https://b2.test/", "scopeId": "B", "customTitle": "Mía"},
                {"id": "b1", "pinned": false, "index": 200, "title": "B1", "type": "page", "currentLocation": "https://b1.test/", "scopeId": "B"},
                {"id": "gone", "pinned": false, "index": 400, "title": "X", "type": "page", "currentLocation": "https://x.test/", "scopeId": "DELETED"},
                {"id": "arch", "archived": true, "pinned": false, "index": 500, "type": "page", "currentLocation": "https://old.test/", "scopeId": "B"},
                {"id": "imp", "pinned": false, "index": 50, "type": "importer", "scopeId": "B"}
            ]
        },
        "localStorage": {
            "active-surf-scope": "A",
            "activeTabId": "a1",
            "scoped-active-tabs": "[{\"tabId\":\"a1\",\"scopeId\":\"A\"},{\"tabId\":\"b2\",\"scopeId\":\"B\"},{\"tabId\":\"nope\",\"scopeId\":\"B\"}]",
            "last-used-scopes": "[\"A\",\"B\",\"DELETED\"]",
            "opened-desktops": "[\"B\"]"
        }
    });
    SavedState::from_json(&v.to_string()).unwrap()
}

/// La sesión antigua que deja la importación: fijadas + las del contexto activo, sin contextos.
fn old_session() -> CtxSession {
    serde_json::from_value(json!({
        "tabs": [
            {"url": "https://pin.test/", "title": "P", "pinned": true},
            {"url": "https://a1.test/", "title": "A1", "pinned": false},
            {"url": "https://local.test/", "title": "Propia", "pinned": false}
        ],
        "active": 1,
        "sidebar_hidden": false,
        "sidebar_width": 0.0
    }))
    .unwrap()
}

fn spaces() -> Vec<Space> {
    vec![space("A", true, true), space("B", true, false), space("C", false, false)]
}

#[test]
fn tabs_are_filtered_by_context() {
    let tabs = vec![tab("p", true, None), tab("a1", false, Some("A")), tab("b1", false, Some("B")), tab("a2", false, Some("A"))];
    assert_eq!(visual_order(&tabs, Some("A")), [0, 1, 3]);
    assert_eq!(visual_order(&tabs, Some("B")), [0, 2]);
    // Ctrl+Tab: primero las del contexto, luego las fijadas.
    assert_eq!(cycle_order(&tabs, Some("A")), [1, 3, 0]);
    // Sin contexto (perfil sin almacén): solo las que no tienen.
    assert_eq!(visual_order(&tabs, None), [0]);
}

#[test]
fn switching_picks_stored_then_first_then_desktop() {
    let tabs = vec![tab("p", true, None), tab("a1", false, Some("A")), tab("b1", false, Some("B")), tab("b2", false, Some("B"))];
    let stored = vec![ScopedActive { tab_id: "b2".into(), scope_id: Some("B".into()) }];
    assert_eq!(pick_on_switch(&tabs, Some(1), Some("B"), &stored), OnSwitch::Activate { index: 3, stored: true });
    // Sin la última usada: la primera del contexto (y Surf enseña además el escritorio).
    assert_eq!(pick_on_switch(&tabs, Some(1), Some("B"), &[]), OnSwitch::Activate { index: 2, stored: false });
    // La guardada ya no está en el contexto (se movió): también la primera.
    let moved = vec![ScopedActive { tab_id: "a1".into(), scope_id: Some("B".into()) }];
    assert_eq!(pick_on_switch(&tabs, Some(1), Some("B"), &moved), OnSwitch::Activate { index: 2, stored: false });
    // Contexto vacío: escritorio. Fijada activa: se queda.
    assert_eq!(pick_on_switch(&tabs, Some(1), Some("C"), &stored), OnSwitch::Desktop);
    assert_eq!(pick_on_switch(&tabs, Some(0), Some("B"), &stored), OnSwitch::Keep);
}

#[test]
fn switch_and_back_restores_the_last_tab() {
    let tabs = vec![tab("a1", false, Some("A")), tab("a2", false, Some("A")), tab("b1", false, Some("B"))];
    let mut stored = Vec::new();
    // En A se usó a2; se cambia a B y se usa b1; al volver a A vuelve a2.
    set_scoped_active(&mut stored, "a2", Some("A"));
    assert_eq!(pick_on_switch(&tabs, Some(1), Some("B"), &stored), OnSwitch::Activate { index: 2, stored: false });
    set_scoped_active(&mut stored, "b1", Some("B"));
    assert_eq!(pick_on_switch(&tabs, Some(2), Some("A"), &stored), OnSwitch::Activate { index: 1, stored: true });
    assert_eq!(pick_on_switch(&tabs, Some(1), Some("B"), &stored), OnSwitch::Activate { index: 2, stored: true });
    // Una por contexto.
    set_scoped_active(&mut stored, "a1", Some("A"));
    assert_eq!(stored.iter().filter(|s| s.scope_id.as_deref() == Some("A")).count(), 1);
    // Recientes: el nuevo delante, sin repetidos, 15 como mucho.
    let mut last = vec!["A".to_string(), "B".to_string()];
    push_last_used(&mut last, "B");
    assert_eq!(last, ["B", "A"]);
    for k in 0..20 {
        push_last_used(&mut last, &format!("x{k}"));
    }
    assert_eq!(last.len(), LAST_USED_MAX);
}

#[test]
fn closing_the_active_tab_goes_to_the_next_visible() {
    // Visual: [fijada 0, a1 1, a2 3]; b1 (2) es de otro contexto.
    let order = vec![0, 1, 3];
    assert_eq!(pick_after_close(&order, 1), Some(2)); // a2, que pasa de 3 a 2
    assert_eq!(pick_after_close(&order, 3), Some(1)); // era la última: la anterior
    assert_eq!(pick_after_close(&[1], 1), None);
}

#[test]
fn startup_rule() {
    let tabs = vec![tab("p", true, None), tab("a1", false, Some("A")), tab("b1", false, Some("B"))];
    assert!(!starts_on_desktop(&tabs, 1, Some("A"), &[]));
    assert!(starts_on_desktop(&tabs, 0, Some("A"), &[]), "fijada → escritorio");
    assert!(starts_on_desktop(&tabs, 2, Some("A"), &[]), "de otro contexto → escritorio");
    assert!(starts_on_desktop(&[], 0, Some("A"), &[]), "sin pestañas → escritorio");
    assert!(starts_on_desktop(&tabs, 1, Some("A"), &["A".into()]), "escritorio abierto al salir");
}

#[test]
fn switcher_lists_browsing_contexts_by_recent_use() {
    let sp = spaces();
    assert_eq!(switcher_order(&sp, &["B".into()], ""), [1, 0]);
    // Buscando salen todos los que coinciden, los de navegación primero.
    assert_eq!(switcher_order(&sp, &[], "ctx"), [0, 1, 2]);
    assert_eq!(switcher_order(&sp, &[], "c"), [0, 1, 2]);
    assert_eq!(switcher_order(&sp, &[], " C "), [0, 1, 2]);
    assert_eq!(default_scope(&sp).as_deref(), Some("A"));
}

#[test]
fn old_session_is_migrated_without_losing_tabs() {
    let st = idb();
    let l = load(&old_session(), Some(&st), &spaces());
    // Las 3 de la sesión, en su orden, y detrás las de B por su `index` (b1, b2); ni la archivada, ni la del
    // contexto borrado, ni la que no es página.
    let urls: Vec<&str> = l.tabs.iter().map(|t| t.url.as_str()).collect();
    assert_eq!(urls, ["https://pin.test/", "https://a1.test/", "https://local.test/", "https://b1.test/", "https://b2.test/"]);
    assert_eq!(l.merged, 2);
    assert_eq!(l.tabs[0].scope, None);
    assert_eq!(l.tabs[1].scope.as_deref(), Some("A"));
    assert_eq!(l.tabs[2].scope.as_deref(), Some("A"));
    assert_eq!(l.tabs[3].scope.as_deref(), Some("B"));
    // Ids de Surf recuperados por URL; la pestaña propia recibe uno nuevo.
    assert_eq!((l.tabs[0].sid.as_str(), l.tabs[1].sid.as_str(), l.tabs[4].sid.as_str()), ("pin1", "a1", "b2"));
    assert_eq!(l.tabs[2].sid.len(), 10);
    assert_eq!(l.tabs[4].custom_title, "Mía");
    assert_eq!(l.meta.active_scope.as_deref(), Some("A"));
    assert_eq!(l.meta.scoped_active.len(), 2, "sin la entrada de una pestaña que no existe");
    assert_eq!(l.meta.last_used, ["A", "B"]);
    assert_eq!(l.meta.opened_desktops, ["B"]);
    assert_eq!(l.active, 1);
}

#[test]
fn migration_without_horizon_or_store() {
    // Sin `horizon-idb.json` y con contextos: todo al de por defecto.
    let l = load(&old_session(), None, &spaces());
    assert!(l.tabs.iter().filter(|t| !t.pinned).all(|t| t.scope.as_deref() == Some("A")));
    assert_eq!(l.tabs.len(), 3);
    // Sin almacén (sin contextos): las pestañas quedan sin contexto y se siguen viendo.
    let l = load(&old_session(), None, &[]);
    assert!(l.tabs.iter().all(|t| t.scope.is_none()));
    assert_eq!(visual_order(&l.tabs, l.meta.active_scope.as_deref()), [0, 1, 2]);
    // El contexto activo guardado ya no existe: el de por defecto.
    let mut s = to_session(&l.tabs, 0, false, 0.0, &CtxMeta { active_scope: Some("DELETED".into()), ..Default::default() });
    s.tabs[1].scope = Some("A".into());
    assert_eq!(load(&s, None, &spaces()).meta.active_scope.as_deref(), Some("A"));
}

#[test]
fn session_round_trip_and_old_reader() {
    let tmp = Tmp::new("rt");
    let tabs = vec![tab("p", true, None), tab("a1", false, Some("A")), tab("b1", false, Some("B"))];
    let meta = CtxMeta { active_scope: Some("B".into()), scoped_active: vec![ScopedActive { tab_id: "b1".into(), scope_id: Some("B".into()) }], last_used: vec!["B".into(), "A".into()], opened_desktops: vec![] };
    to_session(&tabs, 2, true, 300.0, &meta).save(&tmp.0);
    let back = CtxSession::load(&tmp.0).unwrap();
    let l = load(&back, None, &spaces());
    assert_eq!(l.tabs, tabs);
    assert_eq!(l.meta, meta);
    assert_eq!(l.active, 2);
    // La sesión nueva se sigue leyendo como la antigua (`state::Session`): mismas pestañas.
    let old = crate::state::Session::load(&tmp.0).unwrap();
    assert_eq!(old.tabs.len(), 3);
    assert_eq!((old.active, old.sidebar_hidden, old.sidebar_width), (2, true, 300.0));
    assert!(old.tabs[0].pinned && old.tabs[2].url == "https://b1.test/");
    // Corte a mitad de escritura: se usa la copia anterior (`.bak`).
    to_session(&tabs[..2], 1, false, 0.0, &meta).save(&tmp.0);
    std::fs::write(tmp.0.join("session.json"), b"{\"tabs\":[{\"url\":").unwrap();
    let bak = CtxSession::load(&tmp.0).unwrap();
    assert_eq!(bak.tabs.len(), 3);
    assert!(bak.contexts.is_some());
}

/// Lo que se ve en `horizon-idb.json` tras cada operación coincide con la sesión.
fn assert_consistent(st: &SavedState, tabs: &[TabRec], meta: &CtxMeta, active_sid: Option<&str>) {
    let pages: Vec<&surf_store::SavedTab> = st.tabs.iter().filter(|t| t.tab_type == "page").collect();
    assert_eq!(pages.len(), tabs.len());
    for (x, t) in pages.iter().zip(tabs) {
        assert_eq!(x.id, t.sid);
        assert_eq!(x.pinned, t.pinned);
        assert_eq!(x.scope_id, if t.pinned { None } else { t.scope.clone() });
        assert_eq!(x.location(), Some(t.url.as_str()));
    }
    // `index` creciente en el orden de la lista dentro de cada clase (Surf ordena por él).
    for pinned in [true, false] {
        let idx: Vec<i64> = pages.iter().filter(|x| x.pinned == pinned).map(|x| x.index).collect();
        assert!(idx.windows(2).all(|w| w[0] < w[1]), "índices {idx:?}");
    }
    assert_eq!(st.local_storage_str("active-surf-scope"), meta.active_scope.as_deref());
    assert_eq!(st.local_storage_str("activeTabId"), Some(active_sid.unwrap_or("")));
    let sa: Vec<ScopedActive> = serde_json::from_str(st.local_storage_str("scoped-active-tabs").unwrap()).unwrap();
    assert_eq!(sa, meta.scoped_active);
    let lu: Vec<String> = serde_json::from_str(st.local_storage_str("last-used-scopes").unwrap()).unwrap();
    assert_eq!(lu, meta.last_used);
    // Y al leerlo de nuevo como lo haría la migración, salen las mismas pestañas por contexto.
    for scope in ["A", "B"] {
        let a: Vec<&str> = st.tabs_in_scope(scope).iter().filter(|t| t.tab_type == "page").map(|t| t.id.as_str()).collect();
        let b: Vec<&str> = tabs.iter().filter(|t| !t.pinned && t.scope.as_deref() == Some(scope)).map(|t| t.sid.as_str()).collect();
        let (mut a, mut b) = (a, b);
        a.sort();
        b.sort();
        assert_eq!(a, b, "contexto {scope}");
    }
}

#[test]
fn horizon_stays_consistent_after_create_move_close_switch() {
    let mut st = idb();
    let l = load(&old_session(), Some(&st), &spaces());
    let (mut tabs, mut meta) = (l.tabs, l.meta);
    let now = "2026-12-15T20:00:00.000Z";
    sync_state(&mut st, &tabs, &meta, Some("a1"), now, 1_000);
    assert_consistent(&st, &tabs, &meta, Some("a1"));
    // Se conserva lo que la aplicación no conoce (pila del historial) y la pestaña que no es página.
    assert_eq!(st.tabs.iter().find(|t| t.id == "pin1").unwrap().history_stack_ids, ["h1"]);
    assert!(st.tabs.iter().any(|t| t.id == "imp"));
    assert!(!st.tabs.iter().any(|t| t.id == "arch" || t.id == "gone"));

    // Crear una pestaña en A.
    tabs.push(tab("new1", false, Some("A")));
    sync_state(&mut st, &tabs, &meta, Some("new1"), now, 2_000);
    assert_consistent(&st, &tabs, &meta, Some("new1"));
    let n = st.tabs.iter().find(|t| t.id == "new1").unwrap();
    assert_eq!((n.tab_type.as_str(), n.initial_location.as_deref(), n.current_history_index), ("page", Some("https://new1.test/"), -1));

    // Moverla a B (y que deje de ser la última usada de A).
    tabs.last_mut().unwrap().scope = Some("B".into());
    meta.scoped_active.retain(|s| s.tab_id != "new1");
    sync_state(&mut st, &tabs, &meta, Some("a1"), now, 3_000);
    assert_consistent(&st, &tabs, &meta, Some("a1"));

    // Cerrar a1.
    tabs.retain(|t| t.sid != "a1");
    meta.scoped_active.retain(|s| s.tab_id != "a1");
    sync_state(&mut st, &tabs, &meta, None, now, 4_000);
    assert_consistent(&st, &tabs, &meta, None);
    assert!(!st.tabs.iter().any(|t| t.id == "a1"));

    // Cambiar a B.
    meta.active_scope = Some("B".into());
    push_last_used(&mut meta.last_used, "B");
    set_scoped_active(&mut meta.scoped_active, "b2", Some("B"));
    sync_state(&mut st, &tabs, &meta, Some("b2"), now, 5_000);
    assert_consistent(&st, &tabs, &meta, Some("b2"));

    // Fijar b1: pierde el contexto.
    let k = tabs.iter().position(|t| t.sid == "b1").unwrap();
    tabs[k].pinned = true;
    tabs[k].scope = None;
    sync_state(&mut st, &tabs, &meta, Some("b2"), now, 6_000);
    assert_consistent(&st, &tabs, &meta, Some("b2"));

    // Ida y vuelta por el JSON: se lee igual (y una sesión antigua vacía recupera todas desde aquí).
    let st2 = SavedState::from_json(&st.to_json().unwrap()).unwrap();
    assert_consistent(&st2, &tabs, &meta, Some("b2"));
    let empty: CtxSession = serde_json::from_value(json!({"tabs": [], "active": 0})).unwrap();
    let again = load(&empty, Some(&st2), &spaces());
    // Desde una sesión vacía solo vuelven las de los contextos no activos (las del activo las manda la sesión).
    assert!(again.tabs.iter().all(|t| t.scope.as_deref() != Some("B")));
}

#[test]
fn page_menu_and_sids() {
    let a = super::new_sid();
    let b = super::new_sid();
    assert_eq!(a.len(), 10);
    assert_ne!(a, b);
    assert!(a.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
}
