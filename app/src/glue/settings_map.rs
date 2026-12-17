//! Ajustes de Surf → modelo de ajustes de la app (`settings::model::Settings`), campo a campo.
//!
//! Entrada: el intermedio que escribe la importación (`surf-settings.json`: `user` = `user.json` sin secretos,
//! `ui` = `surf-fixes-ui.json`, `fixes`, `permissions`, `window`, `zoom`…) y las claves que `surf-ai` lee de
//! `user.json` (nunca pasan por aquí en claro más que para cifrarlas con `Secret`).
//!
//! Regla de fusión por campo (la misma idea que `import::ledger`, pero campo a campo para no perder nada):
//! - el valor de la copia es igual al de Surf → nada que hacer;
//! - «reemplazar» → manda Surf;
//! - «conservar» (reimportar) → manda Surf solo si el campo está como lo dejó la importación anterior (o, si nunca se
//!   importó, si sigue con su valor por defecto); si el usuario lo cambió en la copia, se respeta.
//! De cada campo escrito se apunta una huella con sal (`ajuste:<campo>` en `import-state.json`), nunca el valor.
use std::collections::BTreeMap;

use serde_json::{Map, Value};
use surf_ai::keys::AiSettings;

use crate::import::ledger::{sha_hex, Artifact, Existing};
use crate::secret::Secret;
use crate::settings::model::Settings;

/// Claves de `surf-fixes-ui.json` que tienen sitio en la raíz de `settings.json` (mismo nombre).
pub const UI_FIELDS: [&str; 7] = ["theme_preset", "collapsible_topbar", "youtube_clean", "youtube_norecs", "custom_css", "language", "tab_saver_minutes"];
/// Proveedores integrados (parche 30: una clave por proveedor).
pub const PROVIDERS: [&str; 3] = ["open-ai", "anthropic", "google"];

/// Ajustes de Surf sin sitio en la app, con el motivo (para el informe y la entrega).
pub fn no_home_reason(path: &str) -> Option<&'static str> {
    Some(match path {
        "ui.sidebar_hidden" => "va en session.json (lo pone la importación de pestañas)",
        "user.defaultBrowser" => "la app no se registra como navegador predeterminado (lo hará el instalador)",
        "user.show_changelog" | "user.initialized_tabs" => "estado interno de Surf",
        "zoom" => "la app no guarda el zoom por sitio entre sesiones (Surf tampoco lo aplicaba al volver)",
        "spellcheck" => "WebView2 usa el corrector de Windows",
        "extension_permissions" => "WebView2 gestiona los permisos de las extensiones",
        p if p.starts_with("fixes.") => "configuración del Electron de Surf (backend, GPU, proxys): sin equivalente",
        p if p.starts_with("ui.") => "ajuste del parche sin equivalente en la app",
        p if p.starts_with("user.") => "dato de la cuenta de Surf, no es un ajuste",
        _ => return None,
    })
}

/// Qué se quiere fusionar.
#[derive(Clone, Copy, Debug)]
pub struct Wants {
    pub settings: bool,
    pub keys: bool,
}

/// Resultado de la fusión (solo nombres de campo y recuentos: ningún valor).
#[derive(Debug, Default)]
pub struct Merge {
    pub settings: Settings,
    /// Huellas para `import-state.json` (`ajuste:<campo>`).
    pub records: Vec<(String, Artifact)>,
    /// Campos escritos con el valor de Surf.
    pub applied: Vec<String>,
    /// Campos que el usuario cambió en la copia y se respetan.
    pub kept: Vec<String>,
    /// Campos que ya coincidían.
    pub unchanged: usize,
    /// Campos de `user.json → settings` que la app guarda sin usar (Surf los conoce, la app aún no): `settings.extra`.
    pub stored_only: Vec<String>,
    /// Claves de Surf sin sitio, con el motivo.
    pub unmapped: Vec<(String, &'static str)>,
    /// Claves de proveedor / de modelo propio escritas.
    pub keys_written: usize,
    pub keys_kept: usize,
}

impl Merge {
    pub fn changed(&self) -> bool {
        !self.applied.is_empty()
    }
}

fn hash(salt: &str, field: &str, v: &str) -> String {
    sha_hex(format!("{salt}\n{field}\n{v}").as_bytes())
}

/// Copia sin las claves de los modelos (para comparar `model_settings` sin depender del cifrado).
fn strip_keys(v: &Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|e| match e {
                    Value::Object(o) => Value::Object(o.iter().filter(|(k, _)| k.as_str() != "custom_key").map(|(k, v)| (k.clone(), v.clone())).collect()),
                    other => other.clone(),
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Pone `v` en `root` siguiendo un puntero JSON simple (`/a/b`), creando objetos si faltan.
fn set_pointer(root: &mut Value, ptr: &str, v: Value) {
    let mut cur = root;
    let parts: Vec<&str> = ptr.trim_start_matches('/').split('/').collect();
    for (i, p) in parts.iter().enumerate() {
        if !cur.is_object() {
            *cur = Value::Object(Map::new());
        }
        let Some(obj) = cur.as_object_mut() else { return };
        if i + 1 == parts.len() {
            obj.insert((*p).to_owned(), v);
            return;
        }
        cur = obj.entry((*p).to_owned()).or_insert_with(|| Value::Object(Map::new()));
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Choice {
    Same,
    Write,
    Keep,
}

/// La regla de fusión de un campo (ver cabecera).
fn choose(prev: Option<&Artifact>, cur: &str, default: &str, new: &str, policy: Existing) -> Choice {
    if cur == new {
        return Choice::Same;
    }
    if policy == Existing::Replace {
        return Choice::Write;
    }
    let untouched = match prev {
        Some(a) => a.written == cur,
        None => cur == default,
    };
    if untouched {
        Choice::Write
    } else {
        Choice::Keep
    }
}

/// Un campo candidato: puntero en el JSON de `Settings` y valor de Surf.
struct Cand {
    field: String,
    ptr: String,
    value: Value,
}

/// Fusiona los ajustes de Surf (`inter`, el intermedio) y sus claves (`ai`) sobre `current`.
/// `prev` da la huella de la importación anterior de cada campo; `salt` es la de `import-state.json`.
pub fn merge(current: &Settings, inter: &Value, ai: Option<&AiSettings>, context: Option<(&str, &str)>, prev: &dyn Fn(&str) -> Option<Artifact>, policy: Existing, salt: &str, wants: Wants) -> Merge {
    let mut out = Merge { settings: current.clone(), ..Default::default() };
    let defaults = serde_json::to_value(Settings::default()).unwrap_or(Value::Null);
    let known_user: Vec<String> = defaults.get("settings").and_then(Value::as_object).map(|o| o.keys().cloned().collect()).unwrap_or_default();

    if wants.settings {
        let mut cands: Vec<Cand> = Vec::new();
        // `surf-fixes-ui.json`.
        if let Some(ui) = inter.get("ui").and_then(Value::as_object) {
            for (k, v) in ui {
                if UI_FIELDS.contains(&k.as_str()) {
                    cands.push(Cand { field: format!("ui.{k}"), ptr: format!("/{k}"), value: v.clone() });
                } else if let Some(r) = no_home_reason(&format!("ui.{k}")) {
                    out.unmapped.push((format!("ui.{k}"), r));
                }
            }
        }
        // `user.json`.
        if let Some(user) = inter.get("user").and_then(Value::as_object) {
            for k in user.keys() {
                if k == "settings" {
                    continue;
                }
                if let Some(r) = no_home_reason(&format!("user.{k}")) {
                    out.unmapped.push((format!("user.{k}"), r));
                }
            }
            if let Some(s) = user.get("settings").and_then(Value::as_object) {
                for (k, v) in s {
                    if k == "app_style" {
                        cands.push(Cand { field: "settings.app_style".into(), ptr: "/dark".into(), value: Value::Bool(v.as_str() == Some("dark")) });
                        continue;
                    }
                    let value = if k == "model_settings" { strip_keys(v) } else { v.clone() };
                    if !known_user.contains(k) {
                        out.stored_only.push(format!("settings.{k}"));
                    }
                    cands.push(Cand { field: format!("settings.{k}"), ptr: format!("/settings/{k}"), value });
                }
            }
        }
        for k in ["fixes"] {
            if let Some(o) = inter.get(k).and_then(Value::as_object) {
                for key in o.keys() {
                    let path = format!("{k}.{key}");
                    if let Some(r) = no_home_reason(&path) {
                        out.unmapped.push((path, r));
                    }
                }
            }
        }
        for k in ["zoom", "spellcheck", "extension_permissions"] {
            if inter.get(k).is_some_and(|v| v.as_object().is_none_or(|o| !o.is_empty())) {
                out.unmapped.push((k.to_owned(), no_home_reason(k).unwrap_or("")));
            }
        }
        if let Some((name, emoji)) = context {
            cands.push(Cand { field: "contexto.nombre".into(), ptr: "/context_name".into(), value: Value::from(name) });
            cands.push(Cand { field: "contexto.emoji".into(), ptr: "/context_emoji".into(), value: Value::from(emoji) });
        }

        let mut doc = serde_json::to_value(&out.settings).unwrap_or(Value::Null);
        for c in cands {
            let is_models = c.ptr == "/settings/model_settings";
            let norm = |v: Option<&Value>| -> String {
                let v = v.cloned().unwrap_or(Value::Null);
                if is_models {
                    strip_keys(&v).to_string()
                } else {
                    v.to_string()
                }
            };
            // Validar: que el valor de Surf entre en el modelo (tipo y límites).
            let mut trial = doc.clone();
            set_pointer(&mut trial, &c.ptr, c.value.clone());
            let Ok(mut parsed) = serde_json::from_value::<Settings>(trial.clone()) else {
                out.unmapped.push((c.field.clone(), "valor con un tipo que la app no entiende"));
                continue;
            };
            parsed.sanitize();
            let san = serde_json::to_value(&parsed).unwrap_or(Value::Null);
            let new_v = norm(san.pointer(&c.ptr));
            let cur_v = norm(doc.pointer(&c.ptr));
            let def_v = norm(defaults.pointer(&c.ptr));
            let key = format!("ajuste:{}", c.field);
            let (new_h, cur_h, def_h) = (hash(salt, &c.field, &new_v), hash(salt, &c.field, &cur_v), hash(salt, &c.field, &def_v));
            match choose(prev(&key).as_ref(), &cur_h, &def_h, &new_h, policy) {
                Choice::Same => {
                    out.unchanged += 1;
                    out.records.push((key, Artifact { source: new_h.clone(), written: new_h }));
                }
                Choice::Keep => out.kept.push(c.field.clone()),
                Choice::Write => {
                    if let Some(v) = san.pointer(&c.ptr).cloned() {
                        set_pointer(&mut doc, &c.ptr, v);
                    }
                    out.applied.push(c.field.clone());
                    out.records.push((key, Artifact { source: new_h.clone(), written: new_h }));
                }
            }
        }
        if let Ok(mut s) = serde_json::from_value::<Settings>(doc) {
            // `model_settings` llega de Surf sin claves: se conservan las de la copia para los mismos modelos.
            for m in s.settings.model_settings.iter_mut() {
                if let Some(old) = out.settings.settings.model_settings.iter().find(|o| o.id == m.id) {
                    m.custom_key = old.custom_key.clone();
                }
            }
            s.sanitize();
            out.settings = s;
        }
    }

    if wants.keys {
        if let Some(ai) = ai {
            merge_keys(&mut out, ai, prev, policy, salt);
        }
    }
    out
}

/// Claves de Surf (`surf-ai`) → `provider_keys` y `model_settings[].custom_key` (cifradas con DPAPI por `Secret`).
fn merge_keys(out: &mut Merge, ai: &AiSettings, prev: &dyn Fn(&str) -> Option<Artifact>, policy: Existing, salt: &str) {
    let mut wanted: Vec<(String, String)> = Vec::new(); // (campo, clave)
    for p in PROVIDERS {
        // Como el parche 30: la primera clave guardada para ese proveedor vale para todos sus modelos.
        if let Some(k) = ai.model_settings.iter().filter(|m| m.provider == p || (p == "open-ai" && m.provider == "openai")).find_map(|m| m.custom_key.as_ref()) {
            if !k.is_empty() {
                wanted.push((format!("provider_keys.{p}"), k.expose().to_owned()));
            }
        }
    }
    for m in ai.model_settings.iter().filter(|m| m.provider == "custom") {
        if let Some(k) = m.custom_key.as_ref().filter(|k| !k.is_empty()) {
            if out.settings.settings.model_settings.iter().any(|x| x.id == m.id) {
                wanted.push((format!("model_settings.{}.custom_key", m.id), k.expose().to_owned()));
            }
        }
    }
    let empty = hash(salt, "clave", "");
    for (field, key) in wanted {
        let cur = if let Some(p) = field.strip_prefix("provider_keys.") {
            out.settings.provider_keys.get(p).map(|s| s.expose().to_owned()).unwrap_or_default()
        } else {
            let id = field.trim_start_matches("model_settings.").trim_end_matches(".custom_key");
            out.settings.settings.model_settings.iter().find(|m| m.id == id).map(|m| m.custom_key.expose().to_owned()).unwrap_or_default()
        };
        let (new_h, cur_h) = (hash(salt, "clave", &key), hash(salt, "clave", &cur));
        let rec = format!("ajuste:{field}");
        match choose(prev(&rec).as_ref(), &cur_h, &empty, &new_h, policy) {
            Choice::Same => out.records.push((rec, Artifact { source: new_h.clone(), written: new_h })),
            Choice::Keep => out.keys_kept += 1,
            Choice::Write => {
                if let Some(p) = field.strip_prefix("provider_keys.") {
                    out.settings.provider_keys.insert(p.to_owned(), Secret::new(key));
                } else {
                    let id = field.trim_start_matches("model_settings.").trim_end_matches(".custom_key");
                    if let Some(m) = out.settings.settings.model_settings.iter_mut().find(|m| m.id == id) {
                        m.custom_key = Secret::new(key);
                    }
                }
                out.keys_written += 1;
                out.applied.push(field.clone());
                out.records.push((rec, Artifact { source: new_h.clone(), written: new_h }));
            }
        }
    }
}

/// Permisos por sitio de Surf (`permissions` del intermedio, ya juntos por origen) → `permissions.json` de la app
/// (`plumb::permissions`), con la misma regla: con «conservar» no se pisa una decisión que el usuario tomó en la
/// copia. Devuelve (escritos, respetados) y las huellas. Los «abrir aplicación externa» permitidos van a
/// `external-protocols.json`.
pub fn merge_permissions(dest: &std::path::Path, inter: &Value, prev: &dyn Fn(&str) -> Option<Artifact>, policy: Existing, salt: &str, dry: bool) -> (usize, usize, Vec<(String, Artifact)>) {
    let Some(sites) = inter.get("permissions").filter(|v| v.as_object().is_some_and(|o| !o.is_empty())) else { return (0, 0, Vec::new()) };
    // `import_surf` espera el formato de Surf (agrupado por partición).
    let wrapped = serde_json::json!({ "surf": sites }).to_string();
    let mut norm = crate::plumb::permissions::Store::in_memory();
    let (_, external) = norm.import_surf(&wrapped);
    let path = dest.join("permissions.json");
    let mut file: Value = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| serde_json::json!({ "sites": {} }));
    let (mut written, mut kept, mut records) = (0, 0, Vec::new());
    let absent = hash(salt, "permiso", "null");
    for (origin, key, allow) in norm.list() {
        let ptr = format!("/sites/{}/{}", origin.replace('~', "~0").replace('/', "~1"), key.replace('~', "~0").replace('/', "~1"));
        let cur = file.pointer(&ptr).cloned().unwrap_or(Value::Null).to_string();
        let new = Value::Bool(allow).to_string();
        let rec = format!("permiso:{origin} {key}");
        let (new_h, cur_h) = (hash(salt, "permiso", &new), hash(salt, "permiso", &cur));
        match choose(prev(&rec).as_ref(), &cur_h, &absent, &new_h, policy) {
            Choice::Same => records.push((rec, Artifact { source: new_h.clone(), written: new_h })),
            Choice::Keep => kept += 1,
            Choice::Write => {
                let site = file.get_mut("sites").and_then(Value::as_object_mut).map(|s| s.entry(origin.clone()).or_insert_with(|| Value::Object(Map::new())));
                if let Some(Value::Object(m)) = site {
                    m.insert(key.clone(), Value::Bool(allow));
                }
                written += 1;
                records.push((rec, Artifact { source: new_h.clone(), written: new_h }));
            }
        }
    }
    if !dry {
        if written > 0 {
            let _ = crate::import::ledger::write_atomic(&path, &serde_json::to_vec_pretty(&file).unwrap_or_default());
        }
        let mut ext = crate::plumb::external::Store::load(dest);
        for (origin, proto, allow) in external.into_iter().filter(|e| e.2) {
            let _ = allow;
            if !ext.is_remembered(&origin, &proto) {
                ext.remember(&origin, &proto);
                written += 1;
            }
        }
    }
    (written, kept, records)
}

/// Estado de la ventana de Surf (`winState.json`, mismo formato: x, y, width, height, isMaximized) → el de la app,
/// solo si la copia aún no tiene el suyo.
pub fn window_state(dest: &std::path::Path, inter: &Value, dry: bool) -> bool {
    let Some(w) = inter.get("window") else { return false };
    let path = crate::life::winstate::path(dest);
    if path.exists() {
        return false;
    }
    let ok = ["x", "y", "width", "height"].iter().all(|k| w.get(k).is_some_and(Value::is_number));
    if !ok {
        return false;
    }
    let mut o = BTreeMap::new();
    for k in ["x", "y", "width", "height"] {
        o.insert(k, w.get(k).cloned().unwrap_or(Value::Null));
    }
    o.insert("isMaximized", Value::Bool(w.get("isMaximized").and_then(Value::as_bool).unwrap_or(false)));
    if !dry {
        let _ = crate::import::ledger::write_atomic(&path, &serde_json::to_vec_pretty(&o).unwrap_or_default());
    }
    true
}
