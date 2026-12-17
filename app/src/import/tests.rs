//! Pruebas de la importación completa sobre un perfil de Surf de mentira (base real de `surf-store` con WAL vivo,
//! IndexedDB y localStorage en LevelDB, cookies cifradas con una clave propia envuelta con DPAPI, extensiones).
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use surf_store::Store;

use super::backend::tests::{fake_surf_backend, PNG_1X1};
use super::cookies::tests as cookie_fixture;
use super::*;

const EXT_ID: &str = "abcdefghijklmnopabcdefghijklmnop";
const KEY: [u8; 32] = [42u8; 32];

struct Fixture {
    _tmp: snapshot::TempDir,
    src: PathBuf,
    dst: PathBuf,
    /// Conexión «de Surf» abierta sobre el origen (se suelta antes que la carpeta temporal).
    surf: Option<Store>,
    counts: backend::Counts,
    scope: String,
}

/// Construye el perfil de origen. `dst` no existe todavía.
fn fixture(tag: &str) -> Fixture {
    let tmp = snapshot::TempDir::new(&std::env::temp_dir(), tag).unwrap();
    let (src, dst) = (tmp.path().join("Surf"), tmp.path().join("SurfRust"));
    std::fs::create_dir_all(&src).unwrap();
    let (surf, counts, scope) = fake_surf_backend(&src);
    // Fondo del escritorio activo: un recurso de imagen.
    let bg = "99999999-aaaa-4bbb-8ccc-dddddddddddd";
    std::fs::write(src.join("sffs_backend").join("resources").join(bg), PNG_1X1).unwrap();
    std::fs::write(src.join("sffs_backend").join("index.usearch"), b"indice").unwrap();
    std::fs::create_dir_all(src.join("sffs_backend").join("fastembed-cache")).unwrap();
    std::fs::write(src.join("sffs_backend").join("fastembed-cache").join("modelo.bin"), b"grande").unwrap();
    // Interfaz: escritorios, pestañas y localStorage.
    let tab = |id: &str, url: &str, pinned: bool, index: i64, sc: Option<&str>| json!({"id": id, "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-01T00:00:00.000Z", "archived": false, "pinned": pinned, "magic": false, "index": index, "title": format!("Título {id}"), "icon": "", "type": "page", "initialLocation": url, "historyStackIds": [], "currentHistoryIndex": 0, "currentLocation": url, "resourceBookmark": null, "chatResourceBookmark": null, "resourceBookmarkedManually": false, "scopeId": sc});
    let desktops = vec![
        json!({"id": scope, "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-02T00:00:00.000Z", "background_image": {"resourceId": bg, "colorPalette": [[1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12], [13, 14, 15]]}, "items": [{"id": "it1", "x": 1, "y": 2, "width": 3, "height": 3, "z": 5, "type": "resource", "resourceId": bg}]}),
        json!({"id": "$$default", "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-01T00:00:00.000Z", "items": []}),
    ];
    let tabs = vec![
        tab("fijada", "https://fijada.test/", true, 0, None),
        tab("uno", "https://uno.test/pagina", false, 1_797_162_066_948, Some(&scope)),
        tab("dos", "https://dos.test/", false, 1_797_162_066_999, Some(&scope)),
        tab("lejos", "https://otro-contexto.test/", false, 5, Some("otro")),
    ];
    let active = format!("[{{\"tabId\":\"dos\",\"scopeId\":\"{scope}\"}}]");
    idb::tests::write_horizon(&src, 80, &[("desktop", desktops), ("tabs", tabs)], &[("active-surf-scope", &scope), ("activeTabId", "dos"), ("scoped-active-tabs", &active), ("panelSize-vertical-sidebar", "280")]);
    // Ajustes y claves (inventadas).
    std::fs::write(
        src.join("user.json"),
        json!({"user_id": "u-1", "api_key": "CLAVE-FALSA-0", "settings": {"search_engine": "google", "app_style": "light", "selected_model": "m1",
            "model_settings": [{"id": "m1", "label": "Modelo", "provider": "open-ai", "tier": "premium", "icon": "x", "vision": true, "supports_json_format": true, "custom_key": "sk-CLAVE-FALSA-1"}]}})
        .to_string(),
    )
    .unwrap();
    std::fs::write(src.join("surf-fixes-ui.json"), json!({"theme_preset": "glass1", "collapsible_topbar": true, "language": "es"}).to_string()).unwrap();
    // Cookies: partición de las pestañas y sesión por defecto.
    std::fs::write(src.join("Local State"), cookie_fixture::local_state(&KEY)).unwrap();
    cookie_fixture::write_db(&src.join("Partitions").join("horizon").join("Network").join("Cookies"), &KEY, 24, &cookie_fixture::sample_rows());
    // Extensión instalada (dos versiones), otra desinstalada, y datos de la primera.
    for (dir, ver) in [("1.0.0_0", "1.0.0"), ("1.2.0_0", "1.2.0")] {
        let d = src.join("Extensions").join(EXT_ID).join(dir);
        std::fs::create_dir_all(d.join("js")).unwrap();
        std::fs::write(d.join("manifest.json"), json!({"manifest_version": 3, "name": "Prueba", "version": ver, "key": "abc"}).to_string()).unwrap();
        std::fs::write(d.join("js").join("fondo.js"), format!("// {ver}")).unwrap();
    }
    std::fs::create_dir_all(src.join("Extensions").join("ponmlkjihgfedcbaponmlkjihgfedcba")).unwrap();
    leveldb::tests::write_log_db(&src.join("Partitions").join("horizon").join("Local Extension Settings").join(EXT_ID), &[(b"ajuste", Some(b"\"valor\""))]);
    for junk in ["LOCK", "LOG"] {
        std::fs::write(src.join("Partitions").join("horizon").join("Local Extension Settings").join(EXT_ID).join(junk), b"").unwrap();
    }
    Fixture { _tmp: tmp, src, dst, surf: Some(surf), counts, scope }
}

/// Foto de una carpeta: nombre → (tamaño, fecha, SHA-256). Sirve para demostrar que algo no ha cambiado.
fn photo(dir: &Path, skip: &[&str]) -> Vec<(String, u64, Option<std::time::SystemTime>, String)> {
    snapshot::walk(dir)
        .unwrap()
        .into_iter()
        .filter(|(rel, _)| !skip.iter().any(|s| rel.starts_with(s) || rel.ends_with(s)))
        .map(|(rel, _)| {
            // Tamaño y fecha preguntados al archivo, no al listado de la carpeta: con un archivo abierto por otro
            // (el WAL de la conexión «de Surf») el listado de NTFS puede ir atrasado.
            let p = dir.join(&rel);
            let (len, mtime) = snapshot::stamp(&p).map_or((0, None), |s| (s.0, Some(s.1)));
            (rel, len, mtime, ledger::sha_file(&p).unwrap_or_default())
        })
        .collect()
}

/// Compara dos fotos y, si difieren, dice solo qué archivos.
fn assert_same(a: &[(String, u64, Option<std::time::SystemTime>, String)], b: &[(String, u64, Option<std::time::SystemTime>, String)], what: &str) {
    if a != b {
        let names = |x: &[(String, u64, Option<std::time::SystemTime>, String)], y: &[(String, u64, Option<std::time::SystemTime>, String)]| x.iter().filter(|e| !y.contains(e)).map(|e| e.0.clone()).collect::<Vec<_>>();
        panic!("{what}: cambian {:?} / {:?}", names(a, b), names(b, a));
    }
}

fn run_quiet(src: &Path, dst: &Path, existing: Existing, dry_run: bool) -> Outcome {
    let opts = Options { source: src.to_path_buf(), dest: dst.to_path_buf(), dry_run, existing, only: None };
    let mut events = 0;
    let out = run(&opts, &mut |_| events += 1).unwrap();
    assert!(events > 0, "debe avisar del progreso");
    out
}

fn status(o: &Outcome, c: Category) -> Status {
    o.report.get(c).unwrap_or_else(|| panic!("falta {c:?}")).status
}

/// Archivos que la propia importación reescribe en cada pasada (fechas) y los que SQLite crea al abrir para leer.
const VOLATILE: &[&str] = &["import-state.json", "import-report.json", "-shm", "-wal"];

#[test]
fn full_import_then_idempotent_rerun() {
    let mut fx = fixture("e2e");
    let before = photo(&fx.src, &["-shm"]);
    let first = run_quiet(&fx.src, &fx.dst, Existing::Keep, false);
    assert_eq!(first.report.failures(), 0, "{:#?}", first.report.categories);
    assert_same(&photo(&fx.src, &["-shm"]), &before, "la importación no debe tocar el origen");
    assert!(!fx.src.join("sffs_backend").join("surf-0-01.sqlite-journal").exists());

    // Datos: misma base (WAL incluido), íntegra, con los mismos recuentos; archivos de recurso copiados.
    for c in [Category::Data, Category::Files, Category::History, Category::Desktops, Category::Tabs, Category::Wallpaper, Category::Settings, Category::Keys, Category::Extensions, Category::ExtensionStorage] {
        assert_eq!(status(&first, c), Status::Imported, "{c:?}");
    }
    {
        let store = Store::open_read_only(&fx.dst).unwrap();
        store.integrity_check().unwrap();
        assert_eq!(backend::counts(&store).unwrap(), fx.counts);
        assert_eq!(fx.counts.history, 2);
        assert_eq!(store.list_notes(true).unwrap().len(), 1);
        let note = &store.list_notes(true).unwrap()[0];
        assert_eq!(store.read_note(&note.id).unwrap(), "<p>hola, mundo</p>", "el contenido de la nota viaja en su archivo");
    }
    let res = fx.dst.join("sffs_backend").join("resources");
    assert_eq!(snapshot::walk(&res).unwrap().len(), snapshot::walk(&fx.src.join("sffs_backend").join("resources")).unwrap().len());
    assert_eq!(first.report.get(Category::Files).unwrap().counts["recursos_sin_archivo"], 0);
    assert!(fx.dst.join("sffs_backend").join("index.usearch").is_file());
    assert!(!fx.dst.join("sffs_backend").join("fastembed-cache").exists());

    // Escritorios y pestañas: lo que lee la aplicación.
    let state = surf_store::load_desktops(&fx.dst.join("horizon-idb.json")).unwrap();
    assert_eq!((state.desktops.len(), state.tabs.len()), (2, 4));
    let desk = state.desktop(&fx.scope).unwrap();
    assert_eq!(desk.items.len(), 1);
    assert_eq!((desk.items[0].x, desk.items[0].y, desk.items[0].width, desk.items[0].z), (1, 2, 3, 5));
    assert_eq!(desk.background_resource_id(), Some("99999999-aaaa-4bbb-8ccc-dddddddddddd"));
    assert_eq!(state.local_storage_str("active-surf-scope"), Some(fx.scope.as_str()));
    let session = crate::state::Session::load(&fx.dst).unwrap();
    assert_eq!(session.tabs.iter().map(|t| (t.url.as_str(), t.pinned)).collect::<Vec<_>>(), [("https://fijada.test/", true), ("https://uno.test/pagina", false), ("https://dos.test/", false)]);
    assert_eq!((session.active, session.sidebar_width), (2, 280.0));
    assert_eq!(session.tabs[1].title, "Título uno");

    // Fondo y contexto.
    assert_eq!(std::fs::read(fx.dst.join("wallpaper.png")).unwrap(), PNG_1X1);
    let settings = crate::state::Settings::load(&fx.dst);
    assert_eq!((settings.context_name.as_str(), settings.context_emoji.as_str()), ("Pruebas", "🧪"));
    assert_eq!((settings.theme_preset, settings.collapsible_topbar, settings.dark), (crate::colors::Preset::Glass1, true, false));

    // Ajustes intermedios sin secretos; claves solo en el almacén protegido.
    let inter = std::fs::read_to_string(fx.dst.join("surf-settings.json")).unwrap();
    assert!(inter.contains("search_engine") && !inter.contains("CLAVE-FALSA"));
    for f in ["import-state.json", "settings.json", "session.json", "horizon-idb.json"] {
        assert!(!std::fs::read_to_string(fx.dst.join(f)).unwrap().contains("CLAVE-FALSA"), "{f} no debe llevar claves");
        assert!(!std::fs::read_to_string(fx.dst.join(f)).unwrap_or_default().contains("valor-secreto"), "{f} no debe llevar cookies");
    }
    // Una sola historia de claves (`glue::keys`): van cifradas a settings.json, donde las leen Ajustes, el chat y la
    // limpieza de nombres; ya no se escribe `ai-keys.bin`.
    assert!(!fx.dst.join("ai-keys.bin").exists());
    assert_eq!(settings.provider_keys.get("open-ai").map(crate::secret::Secret::expose), Some("sk-CLAVE-FALSA-1"));
    assert_eq!(settings.provider_keys.len(), 1);

    // Extensión: la versión más reciente, con su estructura; sus datos, en el perfil de WebView2.
    let ext = fx.dst.join("ext").join(EXT_ID);
    assert!(std::fs::read_to_string(ext.join("manifest.json")).unwrap().contains("1.2.0"));
    assert_eq!(std::fs::read_to_string(ext.join("js").join("fondo.js")).unwrap(), "// 1.2.0");
    assert!(!fx.dst.join("ext").join("ponmlkjihgfedcbaponmlkjihgfedcba").exists());
    let storage = extensions::webview_extension_settings(&fx.dst).join(EXT_ID);
    assert_eq!(leveldb::read_dir(&storage).unwrap().get(&b"ajuste"[..]).map(Vec::as_slice), Some(&b"\"valor\""[..]));
    assert!(!storage.join("LOCK").exists() && !storage.join("LOG").exists());

    // Cookies: descifradas en memoria para WebView2, nunca en disco.
    assert_eq!(first.cookies.len(), 5);
    assert_eq!(first.cookie_mode, inject::Mode::MissingOnly);
    assert_eq!(first.report.get(Category::Cookies).unwrap().counts["caducadas_omitidas"], 1);
    assert_eq!(status(&first, Category::SiteStorage), Status::NotImported);
    assert!(first.report.backup_dir.is_none());
    assert!(!std::fs::read_dir(&fx.dst).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".surf-import")), "no deben quedar carpetas temporales");

    // Segunda pasada con todo igual: nada cambia en el destino ni en el origen.
    let dest_before = photo(&fx.dst, VOLATILE);
    let second = run_quiet(&fx.src, &fx.dst, Existing::Keep, false);
    assert_eq!(second.report.failures(), 0);
    for c in [Category::Data, Category::Files, Category::History, Category::Desktops, Category::Tabs, Category::Wallpaper, Category::Settings, Category::Keys, Category::Extensions, Category::ExtensionStorage] {
        assert_eq!(status(&second, c), Status::Unchanged, "{c:?} en la segunda pasada");
    }
    assert_same(&photo(&fx.dst, VOLATILE), &dest_before, "la segunda pasada no debe cambiar ni duplicar nada");
    assert_eq!(second.report.get(Category::Files).unwrap().counts["a_copiar"], 0);
    assert_eq!(second.cookies.len(), 5);
    assert_same(&photo(&fx.src, &["-shm"]), &before, "el origen");
    // Tercera, pidiendo reemplazar: como todo es nuestro y está al día, tampoco hay nada que hacer ni que respaldar.
    let third = run_quiet(&fx.src, &fx.dst, Existing::Replace, false);
    assert_eq!(status(&third, Category::Data), Status::Unchanged);
    assert!(third.report.backup_dir.is_none());
    assert_eq!(third.cookie_mode, inject::Mode::SourceWins);
    assert_same(&photo(&fx.dst, VOLATILE), &dest_before, "el destino");
    fx.surf = None;
}

#[test]
fn refuses_same_or_nested_folders_and_non_profiles() {
    let mut fx = fixture("guard");
    let opts = |s: &Path, d: &Path| Options { source: s.to_path_buf(), dest: d.to_path_buf(), dry_run: false, existing: Existing::Replace, only: None };
    let before = photo(&fx.src, &["-shm"]);
    for dest in [fx.src.clone(), fx.src.join("dentro"), fx.src.join("sffs_backend").join("..").join("."), fx.src.parent().unwrap().to_path_buf()] {
        let r = run(&opts(&fx.src, &dest), &mut |_| {});
        assert!(r.is_err(), "debe negarse con destino {}", dest.display());
    }
    assert_same(&photo(&fx.src, &["-shm"]), &before, "el origen");
    assert!(!fx.src.join("dentro").exists());
    // Una carpeta cualquiera no es un perfil de Surf; una que no existe, tampoco.
    let empty = fx.src.parent().unwrap().join("vacia");
    std::fs::create_dir_all(&empty).unwrap();
    assert!(run(&opts(&empty, &fx.dst), &mut |_| {}).is_err());
    assert!(run(&opts(&fx.src.join("no-existe"), &fx.dst), &mut |_| {}).is_err());
    assert!(!fx.dst.exists(), "si no empieza, no crea el destino");
    fx.surf = None;
}

#[test]
fn dry_run_writes_nothing() {
    let mut fx = fixture("dry");
    let before = photo(&fx.src, &["-shm"]);
    let o = run_quiet(&fx.src, &fx.dst, Existing::Keep, true);
    assert!(o.report.dry_run);
    assert_eq!(o.report.failures(), 0, "{:#?}", o.report.categories);
    assert!(!fx.dst.exists(), "un ensayo no crea ni el destino");
    assert_eq!(status(&o, Category::Data), Status::Imported);
    assert_eq!(o.report.get(Category::Files).unwrap().counts["a_copiar"], 3);
    assert_eq!(o.report.get(Category::Tabs).unwrap().counts["pestañas"], 3);
    assert_eq!(o.cookies.len(), 5);
    let mut report = o.report;
    finish(&fx.dst, &mut report, None, None).unwrap();
    assert!(!fx.dst.exists());
    assert_same(&photo(&fx.src, &["-shm"]), &before, "el origen");
    fx.surf = None;
}

#[test]
fn keeps_changes_made_in_the_copy_unless_replace_is_asked() {
    let mut fx = fixture("keep");
    run_quiet(&fx.src, &fx.dst, Existing::Keep, false);
    // La copia se usa: una nota nueva, otra sesión de pestañas y otros ajustes.
    {
        let store = Store::open(&fx.dst).unwrap();
        store.create_note(Some("Hecha en la copia"), Some("<p>propia</p>")).unwrap();
    }
    std::fs::write(fx.dst.join("session.json"), br#"{"tabs":[{"url":"https://propia.test/","title":"Propia","pinned":false}],"active":0}"#).unwrap();
    // Y Surf también sigue usándose: más historial.
    fx.surf.as_ref().unwrap().add_navigation("https://ejemplo.test/c", "").unwrap();
    let source_counts = backend::counts(fx.surf.as_ref().unwrap()).unwrap();

    let keep = run_quiet(&fx.src, &fx.dst, Existing::Keep, false);
    assert_eq!(keep.report.failures(), 0);
    assert_eq!(status(&keep, Category::Data), Status::Kept);
    assert_eq!(status(&keep, Category::History), Status::Kept);
    assert_eq!(status(&keep, Category::Tabs), Status::Kept);
    assert!(keep.report.backup_dir.is_none());
    {
        let store = Store::open_read_only(&fx.dst).unwrap();
        assert_eq!(store.list_notes(true).unwrap().len(), 2, "la nota de la copia sigue ahí");
        assert_eq!(backend::counts(&store).unwrap().history, 2);
    }
    assert!(std::fs::read_to_string(fx.dst.join("session.json")).unwrap().contains("propia.test"));

    // Con «reemplazar»: manda Surf y lo de la copia queda en el respaldo.
    let replace = run_quiet(&fx.src, &fx.dst, Existing::Replace, false);
    assert_eq!(replace.report.failures(), 0, "{:#?}", replace.report.categories);
    assert_eq!(status(&replace, Category::Data), Status::Updated);
    assert_eq!(status(&replace, Category::Tabs), Status::Updated);
    {
        let store = Store::open_read_only(&fx.dst).unwrap();
        store.integrity_check().unwrap();
        assert_eq!(backend::counts(&store).unwrap(), source_counts);
        assert_eq!(store.list_notes(true).unwrap().len(), 1);
    }
    let backup = PathBuf::from(replace.report.backup_dir.clone().expect("debe haber respaldo"));
    assert!(std::fs::read_to_string(backup.join("session.json")).unwrap().contains("propia.test"));
    assert!(backup.join("sffs_backend").join("surf-0-01.sqlite").is_file(), "la base de la copia se guarda entera");
    let session = crate::state::Session::load(&fx.dst).unwrap();
    assert_eq!(session.tabs.len(), 3);
    fx.surf = None;
}

/// Ajustes y claves, campo a campo (`glue::settings_map`): reimportar con «conservar» trae lo nuevo de Surf sin pisar
/// lo que el usuario cambió en la copia; «reemplazar» pone lo de Surf y guarda el `settings.json` anterior.
#[test]
fn settings_reimport_keeps_fields_changed_in_the_copy() {
    let mut fx = fixture("ajustes");
    run_quiet(&fx.src, &fx.dst, Existing::Keep, false);
    let mut s = crate::settings::model::Settings::load(&fx.dst);
    assert_eq!(s.theme_preset, crate::colors::Preset::Glass1);
    s.theme_preset = crate::colors::Preset::Nothing;
    s.provider_keys.insert("open-ai".into(), crate::secret::Secret::new("sk-test-FAKE-propia"));
    s.save(&fx.dst);
    // Surf cambia otras cosas.
    std::fs::write(fx.src.join("surf-fixes-ui.json"), json!({"theme_preset": "glass", "collapsible_topbar": false, "language": "es"}).to_string()).unwrap();
    let user: Value = serde_json::from_slice(&std::fs::read(fx.src.join("user.json")).unwrap()).unwrap();
    let mut user = user;
    user["settings"]["search_engine"] = json!("kagi");
    std::fs::write(fx.src.join("user.json"), user.to_string()).unwrap();

    let keep = run_quiet(&fx.src, &fx.dst, Existing::Keep, false);
    assert_eq!(keep.report.failures(), 0, "{:#?}", keep.report.categories);
    assert_eq!(status(&keep, Category::Settings), Status::Updated);
    assert_eq!(status(&keep, Category::Keys), Status::Kept);
    let s = crate::settings::model::Settings::load(&fx.dst);
    assert_eq!(s.theme_preset, crate::colors::Preset::Nothing, "cambiado en la copia");
    assert!(!s.collapsible_topbar, "sin tocar en la copia: lo nuevo de Surf");
    assert_eq!(s.settings.search_engine, "kagi");
    assert_eq!(s.provider_keys.get("open-ai").map(crate::secret::Secret::expose), Some("sk-test-FAKE-propia"));
    assert!(keep.report.backup_dir.is_none());

    let replace = run_quiet(&fx.src, &fx.dst, Existing::Replace, false);
    assert_eq!(replace.report.failures(), 0);
    let s = crate::settings::model::Settings::load(&fx.dst);
    assert_eq!(s.theme_preset, crate::colors::Preset::Glass);
    assert_eq!(s.provider_keys.get("open-ai").map(crate::secret::Secret::expose), Some("sk-CLAVE-FALSA-1"));
    let backup = PathBuf::from(replace.report.backup_dir.clone().expect("respaldo"));
    assert!(backup.join("settings.json").is_file());
    for f in ["settings.json", "import-state.json", "import-report.json"] {
        let t = std::fs::read_to_string(fx.dst.join(f)).unwrap_or_default();
        assert!(!t.contains("CLAVE-FALSA") && !t.contains("sk-test-FAKE"), "{f} sin claves en claro");
    }
    fx.surf = None;
}

#[test]
fn source_changes_reach_an_untouched_copy() {
    let mut fx = fixture("update");
    run_quiet(&fx.src, &fx.dst, Existing::Keep, false);
    fx.surf.as_ref().unwrap().add_navigation("https://ejemplo.test/nueva", "").unwrap();
    let note = fx.surf.as_ref().unwrap().create_note(Some("Nueva en Surf"), Some("<p>x</p>")).unwrap();
    let again = run_quiet(&fx.src, &fx.dst, Existing::Keep, false);
    assert_eq!(again.report.failures(), 0, "{:#?}", again.report.categories);
    assert_eq!(status(&again, Category::Data), Status::Updated);
    assert_eq!(status(&again, Category::Desktops), Status::Unchanged);
    assert!(again.report.backup_dir.is_none(), "lo que dejó la importación anterior no necesita respaldo");
    let store = Store::open_read_only(&fx.dst).unwrap();
    assert_eq!(backend::counts(&store).unwrap(), backend::counts(fx.surf.as_ref().unwrap()).unwrap());
    assert_eq!(store.read_note(&note.id).unwrap(), "<p>x</p>");
    drop(store);
    fx.surf = None;
}

#[test]
fn only_selected_parts_run() {
    let mut fx = fixture("only");
    let opts = Options { source: fx.src.clone(), dest: fx.dst.clone(), dry_run: false, existing: Existing::Keep, only: Some(vec![Category::Extensions, Category::Cookies]) };
    let o = run(&opts, &mut |_| {}).unwrap();
    assert_eq!(o.report.categories.iter().map(|r| r.category).collect::<Vec<_>>(), [Category::Extensions, Category::Cookies]);
    assert!(fx.dst.join("ext").join(EXT_ID).join("manifest.json").is_file());
    assert!(!fx.dst.join("sffs_backend").exists() && !fx.dst.join("session.json").exists());
    assert_eq!(o.cookies.len(), 5);
    // El fondo y el nombre del contexto salen de la base de datos, pero pedirlos solos no la instala.
    let opts = Options { only: Some(vec![Category::Wallpaper, Category::Settings, Category::Tabs]), ..opts };
    let o = run(&opts, &mut |_| {}).unwrap();
    assert_eq!(o.report.categories.iter().map(|r| r.category).collect::<Vec<_>>(), [Category::Tabs, Category::Wallpaper, Category::Settings]);
    assert_eq!(o.report.failures(), 0);
    assert!(fx.dst.join("session.json").is_file() && crate::wallpaper::find(&fx.dst).is_some());
    assert!(!fx.dst.join("sffs_backend").exists(), "la base solo se consultó");
    let settings: Value = serde_json::from_slice(&std::fs::read(fx.dst.join("settings.json")).unwrap()).unwrap();
    assert_eq!(settings["context_name"], json!("Pruebas"));
    fx.surf = None;
}

/// Informe final: el resultado de WebView2 se apunta en la parte de cookies y el archivo solo lleva recuentos.
#[test]
fn finish_merges_cookie_results_into_the_report() {
    let mut fx = fixture("finish");
    let o = run_quiet(&fx.src, &fx.dst, Existing::Keep, false);
    let mut report = o.report;
    let injected = inject::InjectReport { offered: 5, set_manager: 3, set_devtools: 1, kept_existing: 1, verified: 4, total_in_profile: 5, ..Default::default() };
    finish(&fx.dst, &mut report, Some(&injected), Some(4)).unwrap();
    let c = report.get(Category::Cookies).unwrap();
    assert_eq!(c.status, Status::Imported);
    assert_eq!((c.counts["puestas"].clone(), c.counts["comprobadas"].clone(), c.counts["en_disco_tras_reabrir"].clone()), (json!(4), json!(4), json!(4)));
    let saved: Value = serde_json::from_slice(&std::fs::read(Report::path(&fx.dst)).unwrap()).unwrap();
    assert_eq!(saved["categories"].as_array().unwrap().len(), report.categories.len());
    let text = saved.to_string();
    for secret in ["valor-secreto", "CLAVE-FALSA", "hola, mundo", "uno.test"] {
        assert!(!text.contains(secret), "el informe no debe contener «{secret}»");
    }
    // Sin resultado de WebView2 en una importación real: la parte de cookies queda como fallida.
    let mut report2 = run_quiet(&fx.src, &fx.dst, Existing::Keep, false).report;
    finish(&fx.dst, &mut report2, None, None).unwrap();
    assert_eq!(report2.get(Category::Cookies).unwrap().status, Status::Failed);
    fx.surf = None;
}

/// Ensayo sobre el perfil de desarrollo (copia del real): no escribe nada, no falla y no toca el perfil.
/// Solo se imprimen recuentos.
#[test]
fn dev_profile_dry_run_leaves_it_untouched() {
    let Some(profile) = std::env::var_os("SURF_IMPORT_TEST_PROFILE").map(PathBuf::from).or_else(|| std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("Temp").join("s60").join("Surf"))).filter(|p| p.join("sffs_backend").is_dir()) else {
        eprintln!("sin perfil de desarrollo: prueba omitida");
        return;
    };
    // Foto barata (nombre, tamaño, fecha) de todo el perfil, sin leer contenidos.
    let stamps = |p: &Path| -> Vec<(String, u64, Option<std::time::SystemTime>)> { snapshot::walk(p).unwrap().into_iter().map(|(rel, len)| (rel.clone(), len, snapshot::stamp(&p.join(&rel)).map(|s| s.1))).collect() };
    let before = stamps(&profile);
    let tmp = snapshot::TempDir::new(&std::env::temp_dir(), "dev-dry").unwrap();
    let dest = tmp.path().join("destino");
    let o = run_quiet(&profile, &dest, Existing::Keep, true);
    for r in &o.report.categories {
        eprintln!("{:?}: {:?} {}", r.category, r.status, serde_json::to_string(&r.counts).unwrap());
    }
    assert_eq!(o.report.failures(), 0);
    assert!(!dest.exists());
    assert_eq!(stamps(&profile), before, "el perfil de desarrollo no debe cambiar (ni un -shm, ni un LOCK)");
    let data = o.report.get(Category::Data).unwrap();
    assert_eq!(data.counts["comprobado_integridad"], true);
    assert_eq!(data.counts["recuentos_iguales_al_origen"], true);
    assert!(o.cookies.len() > 100);
}
