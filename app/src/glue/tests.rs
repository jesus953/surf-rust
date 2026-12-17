//! Pruebas del pegamento: todo con archivos hechos a mano y claves falsas (`sk-test-FAKE-…`). Nada de red ni IA.
use serde_json::json;
use surf_ai::keys::AiSettings;

use super::firstrun::{decide, profile_is_fresh, resolve_source, Start};
use super::settings_map::{merge, Merge, Wants};
use crate::colors::Preset;
use crate::i18n::Lang;
use crate::import::ledger::{Artifact, Existing};
use crate::secret::Secret;
use crate::settings::model::{ModelSetting, Settings};

const SALT: &str = "sal-de-prueba";
const BOTH: Wants = Wants { settings: true, keys: true };

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("surf-glue-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Intermedio (`surf-settings.json`) como lo escribe la importación: nombres de Surf, sin secretos.
fn inter() -> serde_json::Value {
    json!({
        "user": {
            "defaultBrowser": false,
            "show_changelog": false,
            "settings": {
                "search_engine": "kagi",
                "app_style": "dark",
                "tabs_orientation": "horizontal",
                "auto_toggle_pip": true,
                "cleanup_filenames": true,
                "save_to_active_context": false,
                "selected_model": "mi-modelo",
                "teletransporte": 3,
                "vision_image_tagging": "no-es-un-bool",
                "model_settings": [
                    {"id": "mi-modelo", "label": "Local", "provider": "custom", "provider_url": "http://127.0.0.1:9/v1", "custom_model_name": "falso-1", "max_tokens": 8000, "tier": "premium"},
                    {"id": "gpt-4.1", "provider": "open-ai"}
                ]
            }
        },
        "ui": {"theme_preset": "glass1", "collapsible_topbar": true, "youtube_norecs": true, "language": "en", "tab_saver_minutes": 7, "custom_css": ".x{}", "sidebar_hidden": true},
        "fixes": {"backendCores": 4, "watchdog": true},
        "zoom": {"a.test": 1.5},
        "spellcheck": {"dictionaries": ["es"]}
    })
}

/// `user.json` falso para `surf-ai` (las claves solo existen aquí y en memoria).
fn ai() -> AiSettings {
    AiSettings::from_user_json(
        r#"{"settings":{"selected_model":"mi-modelo","model_settings":[
            {"id":"gpt-4.1","provider":"open-ai","custom_key":"sk-test-FAKE-openai-0001"},
            {"id":"claude-sonnet-5-5","provider":"anthropic","custom_key":"sk-test-FAKE-anthropic-0002"},
            {"id":"mi-modelo","provider":"custom","provider_url":"http://127.0.0.1:9/v1","custom_key":"sk-test-FAKE-custom-0003"}]}}"#,
    )
    .unwrap()
}

fn run(cur: &Settings, prev: &[(String, Artifact)], policy: Existing) -> Merge {
    let prev = prev.to_vec();
    let look = move |k: &str| prev.iter().find(|(n, _)| n == k).map(|(_, a)| a.clone());
    merge(cur, &inter(), Some(&ai()), Some(("Trabajo", "💼")), &look, policy, SALT, BOTH)
}

#[test]
fn every_surf_setting_lands_in_the_model_or_is_listed() {
    let m = run(&Settings::default(), &[], Existing::Replace);
    let s = &m.settings;
    // Raíz (`surf-fixes-ui.json`).
    assert_eq!(s.theme_preset, Preset::Glass1);
    assert!(s.collapsible_topbar && s.youtube_norecs);
    assert_eq!(s.language, Lang::En);
    assert_eq!(s.custom_css, ".x{}");
    assert_eq!(s.tab_saver_minutes, 1, "7 no es un valor válido del parche: se sanea a 1");
    // `user.json → settings` (mismos nombres).
    assert!(s.dark, "app_style dark → dark");
    assert_eq!(s.settings.search_engine, "kagi");
    assert_eq!(s.settings.tabs_orientation, "horizontal");
    assert!(s.settings.auto_toggle_pip && s.settings.cleanup_filenames && !s.settings.save_to_active_context);
    assert_eq!(s.settings.selected_model, "mi-modelo");
    assert_eq!(s.settings.model_settings.len(), 2);
    assert_eq!(s.settings.model_settings[0].extra.get("tier"), Some(&json!("premium")), "los campos de Surf sin nombre propio se conservan");
    assert_eq!(s.settings.extra.get("teletransporte"), Some(&json!(3)), "ajuste desconocido: se guarda tal cual");
    assert!(m.stored_only.contains(&"settings.teletransporte".to_string()));
    assert!(!s.settings.vision_image_tagging, "un tipo equivocado no entra");
    assert!(m.unmapped.iter().any(|(k, _)| k == "settings.vision_image_tagging"));
    assert_eq!((s.context_name.as_str(), s.context_emoji.as_str()), ("Trabajo", "💼"));
    // Sin sitio, con motivo.
    for k in ["ui.sidebar_hidden", "user.defaultBrowser", "user.show_changelog", "fixes.backendCores", "fixes.watchdog", "zoom", "spellcheck"] {
        assert!(m.unmapped.iter().any(|(n, why)| n == k && !why.is_empty()), "falta {k} en «sin equivalente»");
    }
    // Claves: una por proveedor + la del modelo propio, cifradas.
    assert_eq!(s.provider_keys.get("open-ai").map(Secret::expose), Some("sk-test-FAKE-openai-0001"));
    assert_eq!(s.provider_keys.get("anthropic").map(Secret::expose), Some("sk-test-FAKE-anthropic-0002"));
    assert_eq!(s.settings.model_settings[0].custom_key.expose(), "sk-test-FAKE-custom-0003");
    assert_eq!(m.keys_written, 3);
    let disk = serde_json::to_string(s).unwrap();
    assert!(!disk.contains("sk-test-FAKE"), "ninguna clave en claro en settings.json");
    // Las huellas no dejan ver nada.
    assert!(m.records.iter().all(|(_, a)| !a.source.contains("sk-test") && !a.written.contains("kagi")));
}

#[test]
fn the_chat_and_cleanup_read_the_imported_keys() {
    let m = run(&Settings::default(), &[], Existing::Replace);
    let mut s = m.settings;
    // Chat: modelo propio elegido, con su clave.
    let model = crate::chat::config::chat_model(&s).expect("modelo");
    assert_eq!(model.id, "mi-modelo");
    assert!(model.has_key());
    // Limpieza de nombres / Ajustes: misma fuente (`settings::ai::provider_key`).
    s.settings.selected_model = "gpt-5.4-nano".into();
    assert!(crate::settings::ai::provider_key(&s, "open-ai").is_some());
    assert!(crate::chat::config::chat_model(&s).expect("modelo de serie").has_key());
}

#[test]
fn reimport_with_keep_does_not_clobber_what_the_user_changed() {
    // 1) Primera importación.
    let first = run(&Settings::default(), &[], Existing::Replace);
    let mut copy = first.settings.clone();
    // 2) El usuario cambia cosas en la copia: tema, buscador y su propia clave de Anthropic.
    copy.theme_preset = Preset::Nothing;
    copy.settings.search_engine = "duckduckgo".into();
    copy.provider_keys.insert("anthropic".into(), Secret::new("sk-test-FAKE-mine-9999"));
    // 3) Surf también cambia (tema y PiP), y se reimporta con «conservar».
    let mut surf = inter();
    surf["ui"]["theme_preset"] = json!("glass");
    surf["user"]["settings"]["auto_toggle_pip"] = json!(false);
    let prev = first.records.clone();
    let look = move |k: &str| prev.iter().find(|(n, _)| n == k).map(|(_, a)| a.clone());
    let again = merge(&copy, &surf, Some(&ai()), Some(("Trabajo", "💼")), &look, Existing::Keep, SALT, BOTH);
    let s = &again.settings;
    assert_eq!(s.theme_preset, Preset::Nothing, "cambiado en la copia: se respeta");
    assert_eq!(s.settings.search_engine, "duckduckgo", "cambiado en la copia: se respeta");
    assert_eq!(s.provider_keys.get("anthropic").map(Secret::expose), Some("sk-test-FAKE-mine-9999"), "su clave se respeta");
    assert!(!s.settings.auto_toggle_pip, "sin tocar en la copia y cambiado en Surf: se actualiza");
    assert!(again.kept.contains(&"ui.theme_preset".to_string()) && again.kept.contains(&"settings.search_engine".to_string()));
    assert_eq!(again.keys_kept, 1);
    // 4) Con «reemplazar», manda Surf.
    let prev = first.records.clone();
    let look = move |k: &str| prev.iter().find(|(n, _)| n == k).map(|(_, a)| a.clone());
    let rep = merge(&copy, &surf, Some(&ai()), None, &look, Existing::Replace, SALT, BOTH);
    assert_eq!(rep.settings.theme_preset, Preset::Glass);
    assert_eq!(rep.settings.provider_keys.get("anthropic").map(Secret::expose), Some("sk-test-FAKE-anthropic-0002"));
}

#[test]
fn keep_without_a_previous_import_only_fills_defaults() {
    let mut own = Settings::default();
    own.theme_preset = Preset::Oled; // elegido por el usuario antes de importar nunca
    let m = merge(&own, &inter(), None, None, &|_: &str| None, Existing::Keep, SALT, Wants { settings: true, keys: false });
    assert_eq!(m.settings.theme_preset, Preset::Oled);
    assert_eq!(m.settings.settings.search_engine, "kagi", "seguía por defecto: entra el de Surf");
    assert!(m.settings.provider_keys.is_empty(), "sin «claves» no se toca ninguna");
}

#[test]
fn second_identical_pass_changes_nothing() {
    let first = run(&Settings::default(), &[], Existing::Replace);
    let again = run(&first.settings, &first.records, Existing::Keep);
    assert!(again.applied.is_empty(), "{:?}", again.applied);
    assert!(again.kept.is_empty(), "{:?}", again.kept);
    assert_eq!(again.settings, first.settings);
}

#[test]
fn legacy_ai_keys_file_moves_into_settings_without_overwriting() {
    let dir = tmp("legacy");
    surf_ai::keys::save_protected(&dir.join("ai-keys.bin"), &ai()).unwrap();
    let mut s = Settings::default();
    s.provider_keys.insert("anthropic".into(), Secret::new("sk-test-FAKE-already-here"));
    s.settings.model_settings.push(ModelSetting { id: "mi-modelo".into(), provider: "custom".into(), ..Default::default() });
    let m = super::keys::migrate_legacy(&dir, &mut s).unwrap().unwrap();
    assert_eq!((m.moved, m.already), (2, 1));
    assert!(!dir.join("ai-keys.bin").exists(), "el archivo antiguo se borra");
    let back = Settings::load(&dir);
    assert_eq!(back.provider_keys.get("open-ai").map(Secret::expose), Some("sk-test-FAKE-openai-0001"));
    assert_eq!(back.provider_keys.get("anthropic").map(Secret::expose), Some("sk-test-FAKE-already-here"));
    assert_eq!(back.settings.model_settings[0].custom_key.expose(), "sk-test-FAKE-custom-0003");
    let raw = std::fs::read_to_string(dir.join("settings.json")).unwrap();
    assert!(!raw.contains("sk-test-FAKE"));
    // Sin archivo: nada.
    assert_eq!(super::keys::migrate_legacy(&dir, &mut s).unwrap(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn first_run_decision() {
    let src = std::path::PathBuf::from("X:/surf");
    assert_eq!(decide(true, Some(src.clone()), None), Start::Offer(src.clone()));
    assert_eq!(decide(false, Some(src.clone()), None), Start::Normal, "perfil ya usado: nada");
    assert_eq!(decide(true, None, None), Start::Normal, "sin Surf: arranque normal");
    assert_eq!(decide(false, Some(src.clone()), Some(Existing::Keep)), Start::Import { source: src.clone(), existing: Existing::Keep });
    assert_eq!(decide(true, None, Some(Existing::Replace)), Start::Normal);
}

#[test]
fn fresh_profile_and_source_resolution() {
    let p = tmp("fresh");
    assert!(profile_is_fresh(&p));
    std::fs::write(p.join("surf.log"), "x").unwrap();
    assert!(profile_is_fresh(&p), "el registro no cuenta");
    std::fs::write(p.join("first-run.json"), "{}").unwrap();
    assert!(!profile_is_fresh(&p), "ya se decidió una vez");
    std::fs::remove_file(p.join("first-run.json")).unwrap();
    std::fs::write(p.join("settings.json"), "{}").unwrap();
    assert!(!profile_is_fresh(&p));
    // Origen: con la variable definida nunca se mira el perfil por defecto, aunque la variable no valga.
    let surf = tmp("src");
    std::fs::write(surf.join("user.json"), "{}").unwrap();
    assert_eq!(resolve_source(Some(surf.clone().into_os_string()), || panic!("no debe mirar el perfil real")), Some(surf.clone()));
    assert_eq!(resolve_source(Some(p.clone().into_os_string()), || panic!("no debe mirar el perfil real")), None, "no es un perfil de Surf");
    assert_eq!(resolve_source(None, || Some(surf.clone())), Some(surf.clone()));
    assert_eq!(resolve_source(None, || None), None);
    let _ = std::fs::remove_dir_all(&p);
    let _ = std::fs::remove_dir_all(&surf);
}

#[test]
fn interrupted_import_is_resumed() {
    use super::firstrun::{interrupted_reimport, Marker};
    let p = tmp("cut");
    // Primer arranque cortado a mitad: ya hay base y sesión, pero la marca dice «importando» → se vuelve a ofrecer.
    std::fs::create_dir_all(p.join("sffs_backend")).unwrap();
    std::fs::write(p.join("sffs_backend/surf-0-01.sqlite"), "x").unwrap();
    std::fs::write(p.join("session.json"), "{}").unwrap();
    Marker { importing: Some("first".into()), ..Default::default() }.save(&p);
    assert!(profile_is_fresh(&p), "importación del primer arranque a medias");
    assert_eq!(interrupted_reimport(&p), None);
    // Terminada: ya no.
    Marker { decision: "imported".into(), ..Default::default() }.save(&p);
    assert!(!profile_is_fresh(&p));
    assert_eq!(interrupted_reimport(&p), None);
    // Reimportación cortada: se repite con su modo; el perfil no cuenta como nuevo.
    Marker { decision: "imported".into(), importing: Some("keep".into()), ..Default::default() }.save(&p);
    assert!(!profile_is_fresh(&p));
    assert_eq!(interrupted_reimport(&p), Some(Existing::Keep));
    Marker { decision: "imported".into(), importing: Some("replace".into()), ..Default::default() }.save(&p);
    assert_eq!(interrupted_reimport(&p), Some(Existing::Replace));
    // Una marca antigua (sin el campo) se sigue leyendo.
    std::fs::write(p.join("first-run.json"), r#"{"decision":"imported","at":"x","welcome_quiet":false}"#).unwrap();
    assert_eq!(interrupted_reimport(&p), None);
    let _ = std::fs::remove_dir_all(&p);
}

#[test]
fn broken_desktops_json_is_not_overwritten() {
    // Un `horizon-idb.json` cortado no debe sustituirse por uno vacío (lleva todos los escritorios y las pestañas de
    // los contextos): se aparta y se sigue con la copia de la última lectura buena (`.bak`).
    let p = tmp("idb-cut");
    let json = r#"{"version":1,"stores":{"desktop":[],"tabs":[]},"localStorage":{"marca":"\"buena\""}}"#;
    std::fs::write(p.join("horizon-idb.json"), json).unwrap();
    let mut d = crate::desktop::Desktop::new(&p);
    assert!(d.saved_state_mut().is_some_and(|s| s.local_storage.contains_key("marca")));
    assert!(p.join("horizon-idb.json.bak").is_file(), "copia de la lectura buena");
    std::fs::write(p.join("horizon-idb.json"), &json[..json.len() / 2]).unwrap();
    let mut d = crate::desktop::Desktop::new(&p);
    assert!(d.saved_state_mut().is_some_and(|s| s.local_storage.contains_key("marca")), "se recupera de la copia");
    let aside = std::fs::read_dir(&p).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("horizon-idb.json.roto-")).count();
    assert_eq!(aside, 1, "el roto se aparta");
    let _ = std::fs::remove_dir_all(&p);
}

#[test]
fn relaunch_arguments() {
    let a = super::relaunch::parse(&["--surf-reimport=replace".into(), "--relaunch-wait=1234".into(), "https://x.test".into()]);
    assert_eq!(a.reimport, Some(Existing::Replace));
    assert_eq!(a.wait_pid, Some(1234));
    assert_eq!(super::relaunch::parse(&["--surf-reimport=keep".into()]).reimport, Some(Existing::Keep));
    assert_eq!(super::relaunch::parse(&["--surf-reimport=otra".into()]).reimport, None);
    // La instancia única ignora estas opciones al buscar URL.
    let urls = crate::plumb::single::parse_args(&["--surf-reimport=keep".into(), "--relaunch-wait=9".into()], std::path::Path::new("."));
    assert!(urls.is_empty());
}

#[test]
fn welcome_tabs_are_swallowed_only_right_after_an_import() {
    use super::quiet::{Quiet, WINDOW};
    let t0 = std::time::Instant::now();
    let mut q = Quiet::default();
    assert!(!q.swallow("https://welcome.test/", t0), "sin armar no hace nada");
    q.arm();
    q.start(t0);
    assert!(q.swallow("chrome-extension://abc/help/index.html", t0));
    assert!(q.swallow("https://welcome.test/thanks", t0 + std::time::Duration::from_secs(3)));
    q.user_input(t0 + std::time::Duration::from_secs(10));
    assert!(!q.swallow("https://link.test/", t0 + std::time::Duration::from_millis(10_300)), "clic del usuario hace un momento");
    assert!(q.swallow("chrome-extension://abc/x.html", t0 + std::time::Duration::from_millis(10_300)));
    assert!(!q.swallow("https://welcome.test/", t0 + WINDOW + std::time::Duration::from_secs(1)), "pasado el plazo, nada");
    assert!(q.expired(t0 + WINDOW));
    assert_eq!(q.swallowed, 3);
}

#[test]
fn app_menu_has_surfs_eight_menus_and_every_command_once() {
    use super::appmenu::{menu, Cmd, State, ALL};
    let st = State { has_tab: true, ..Default::default() };
    let m = menu(&st);
    assert_eq!(m.len(), 8);
    let mut seen: Vec<Cmd> = m.iter().flat_map(|(_, items)| items.iter().flatten().map(|i| i.cmd)).collect();
    seen.sort_by_key(|c| *c as u32);
    seen.dedup();
    assert_eq!(seen.len(), ALL.len(), "cada orden aparece en el menú");
    for c in ALL {
        assert_eq!(Cmd::from_id(c as u32), Some(c));
    }
    // Sin página, las órdenes de página salen desactivadas.
    let none = State::default();
    let edit = &menu(&none)[2].1;
    assert!(edit.iter().flatten().all(|i| i.reason(&none).is_some()));
}

#[test]
fn window_icon_decodes() {
    let i = super::packaging::window_icon().expect("icono");
    assert!(i.width >= 32 && i.rgba.len() == (i.width * i.height * 4) as usize);
    for c in [super::packaging::Icon::Cactus, super::packaging::Icon::Girasol] {
        assert!(image::load_from_memory_with_format(super::packaging::icon_bytes(c), image::ImageFormat::Ico).is_ok());
    }
}
