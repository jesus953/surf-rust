//! Ajustes de Surf y claves de IA.
//!
//! - `surf-settings.json` (intermedio): los ajustes de Surf con SUS nombres de clave y sin ningún secreto, para que
//!   el modelo de ajustes de la aplicación tome de ahí lo que vaya sabiendo usar.
//! - `settings.json`: el modelo de ajustes completo, campo a campo y sin pisar lo que el usuario cambió en la copia
//!   (`glue::settings_map`). Las claves de IA también van aquí (cifradas con DPAPI): `surf-ai` las lee de `user.json`
//!   y se pasan a `Secret` sin escribirse nunca en claro. Antes iban a `ai-keys.bin`; `glue::keys` migra ese archivo.
use std::path::Path;

use serde_json::{json, Map, Value};

use super::ledger::{self, Existing};
use super::{Category, CategoryReport, Ctx, Status};

fn read_json(path: &Path) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// ¿Puede esta clave de JSON guardar un secreto? (Se descarta entera, valga lo que valga.)
fn is_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k == "key" || k.ends_with("_key") || k.ends_with("-key") || k.contains("apikey") || k.contains("token") || k.contains("secret") || k.contains("password") || k.contains("credential") || k == "authorization"
}

/// Copia de `v` sin las claves que pueden llevar secretos, a cualquier profundidad.
pub fn without_secrets(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(m.iter().filter(|(k, _)| !is_secret_key(k)).map(|(k, v)| (k.clone(), without_secrets(v))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(without_secrets).collect()),
        other => other.clone(),
    }
}

/// Ajustes intermedios, con los nombres de Surf. Devuelve el JSON y cuántos ajustes de `user.json` lleva.
pub fn intermediate(src: &Path) -> (Value, usize) {
    let mut out = Map::new();
    out.insert("_".into(), json!("Ajustes del perfil de Surf importado, con los nombres de clave de Surf y sin claves ni tokens."));
    let mut n = 0;
    if let Some(mut user) = read_json(&src.join("user.json")) {
        if let Some(m) = user.as_object_mut() {
            // Identificador de telemetría: no es un ajuste.
            m.remove("user_id");
        }
        let clean = without_secrets(&user);
        n = clean.get("settings").and_then(Value::as_object).map_or(0, Map::len);
        out.insert("user".into(), clean);
    }
    // Parche de la comunidad para Surf: tema, barra colapsable, idioma, limpieza de YouTube, ahorro de memoria, CSS propio.
    if let Some(ui) = read_json(&src.join("surf-fixes-ui.json")) {
        out.insert("ui".into(), without_secrets(&ui));
    }
    if let Some(cfg) = read_json(&src.join("surf-fixes.json")).and_then(|v| v.get("config").cloned()) {
        out.insert("fixes".into(), without_secrets(&cfg));
    }
    // Permisos por sitio: en Surf van agrupados por la ruta de la partición; aquí, juntos por origen.
    if let Some(Value::Object(by_partition)) = read_json(&src.join("permissions.json")) {
        let mut sites = Map::new();
        for per_site in by_partition.values().filter_map(Value::as_object) {
            for (origin, perms) in per_site {
                sites.insert(origin.clone(), perms.clone());
            }
        }
        out.insert("permissions".into(), Value::Object(sites));
    }
    if let Some(perm) = read_json(&src.join("extension-permissions.json")) {
        out.insert("extension_permissions".into(), perm);
    }
    if let Some(win) = read_json(&src.join("winState.json")) {
        out.insert("window".into(), win);
    }
    // Preferencias de Chromium de la partición de las pestañas: zoom por sitio y diccionarios.
    if let Some(prefs) = read_json(&src.join("Partitions").join("horizon").join("Preferences")) {
        if let Some(Value::Object(by_partition)) = prefs.pointer("/partition/per_host_zoom_levels") {
            let mut zoom = Map::new();
            for per_host in by_partition.values().filter_map(Value::as_object) {
                for (host, z) in per_host {
                    if let Some(level) = z.get("zoom_level").and_then(Value::as_f64) {
                        zoom.insert(host.clone(), json!(level));
                    }
                }
            }
            out.insert("zoom".into(), Value::Object(zoom));
        }
        if let Some(sc) = prefs.get("spellcheck") {
            out.insert("spellcheck".into(), sc.clone());
        }
    }
    (Value::Object(out), n)
}

pub(crate) fn import(ctx: &mut Ctx) -> Vec<CategoryReport> {
    let (ws, wk) = (ctx.wants(Category::Settings), ctx.wants(Category::Keys));
    if !ws && !wk {
        return Vec::new();
    }
    ctx.stage(if ws { Category::Settings } else { Category::Keys }, "Importando los ajustes…");
    // Ajustes y claves van al mismo `settings.json` (una sola historia de ajustes y claves: ver `glue::keys`), así que
    // se fusionan juntos y el archivo se escribe una vez.
    let (inter, n_user) = intermediate(ctx.src());
    let mut out = Vec::new();
    let has = |k: &str| inter.get(k).is_some();
    let mut settings_report = None;
    if ws && !has("user") && !has("ui") {
        settings_report = Some(CategoryReport::new(Category::Settings, Status::Skipped).note("el perfil de Surf no tiene user.json ni surf-fixes-ui.json"));
    }
    let mut inter_put = None;
    if ws && settings_report.is_none() {
        let bytes = serde_json::to_vec_pretty(&inter).unwrap_or_default();
        match ctx.put_file("surf-settings", "surf-settings.json", &bytes) {
            Ok(p) => inter_put = Some(p),
            Err(e) => settings_report = Some(CategoryReport::failed(Category::Settings, e)),
        }
    }
    // Claves: solo a través de `surf-ai` (este módulo pasa rutas y recibe recuentos).
    let mut keys_report = None;
    let mut ai = None;
    if wk {
        if !ctx.src().join("user.json").is_file() {
            keys_report = Some(CategoryReport::new(Category::Keys, Status::Skipped).note("el perfil de Surf no tiene user.json"));
        } else {
            match surf_ai::keys::AiSettings::import_surf_profile(ctx.src()) {
                Ok(a) => ai = Some(a),
                // El error de surf-ai habla del formato del archivo, nunca de su contenido.
                Err(e) => keys_report = Some(CategoryReport::failed(Category::Keys, format!("surf-ai no pudo leer los modelos de user.json: {e}"))),
            }
        }
    }
    let path = ctx.dest().join("settings.json");
    let existed = path.is_file();
    let current = crate::settings::model::Settings::load(ctx.dest());
    let salt = ctx.ledger.salt.clone();
    let artifacts = ctx.ledger.artifacts.clone();
    let prev = |k: &str| artifacts.get(k).cloned();
    let context = ctx.context.clone();
    let wants = crate::glue::settings_map::Wants { settings: ws && settings_report.is_none(), keys: wk && keys_report.is_none() };
    let m = crate::glue::settings_map::merge(&current, &inter, ai.as_ref(), context.as_ref().map(|(a, b)| (a.as_str(), b.as_str())), &prev, ctx.opts.existing, &salt, wants);
    let mut write_err = None;
    if m.changed() && !ctx.dry() {
        if ctx.opts.existing == Existing::Replace && existed {
            // Copia de lo que había (se vuelve a escribir enseguida con lo de Surf).
            let _ = ctx.backup.stash(&path, "settings.json");
        }
        match serde_json::to_vec_pretty(&m.settings).map_err(|e| e.to_string()).and_then(|b| ledger::write_atomic(&path, &b).map_err(|e| e.to_string())) {
            Ok(()) => {}
            Err(e) => write_err = Some(format!("no se pudo escribir settings.json: {e}")),
        }
    }
    if write_err.is_none() && !ctx.dry() {
        for (k, a) in &m.records {
            ctx.ledger.artifacts.insert(k.clone(), a.clone());
        }
    }
    let status_of = |applied: usize, kept: usize| {
        if applied > 0 {
            if existed {
                Status::Updated
            } else {
                Status::Imported
            }
        } else if kept > 0 {
            Status::Kept
        } else {
            Status::Unchanged
        }
    };
    if ws {
        let r = settings_report.take().unwrap_or_else(|| {
            let applied = m.applied.iter().filter(|f| !f.starts_with("provider_keys.") && !f.ends_with(".custom_key")).count();
            let mut r = CategoryReport::new(Category::Settings, status_of(applied, m.kept.len()))
                .count("ajustes_de_surf", n_user)
                .count("ajustes_del_parche", inter.get("ui").and_then(Value::as_object).map_or(0, Map::len))
                .count("aplicados", applied)
                .count("respetados_de_la_copia", m.kept.len())
                .count("ya_iguales", m.unchanged)
                .count("guardados_sin_uso", m.stored_only.len())
                .count("sin_equivalente", m.unmapped.len())
                .count("sitios_con_zoom", inter.get("zoom").and_then(Value::as_object).map_or(0, Map::len));
            if let Some(e) = &write_err {
                r.status = Status::Failed;
                r.notes.push(e.clone());
            }
            if !m.kept.is_empty() {
                r.notes.push(format!("se respetan {} ajustes cambiados en la copia: {}", m.kept.len(), m.kept.join(", ")));
            }
            if !m.stored_only.is_empty() {
                r.notes.push(format!("se guardan sin uso (la app aún no tiene esa función): {}", m.stored_only.join(", ")));
            }
            // Sin equivalente: agrupados por motivo, solo nombres de clave.
            let mut by_reason: Vec<(&str, Vec<&str>)> = Vec::new();
            for (k, why) in &m.unmapped {
                match by_reason.iter_mut().find(|(w, _)| w == why) {
                    Some((_, v)) => v.push(k),
                    None => by_reason.push((why, vec![k])),
                }
            }
            for (why, keys) in by_reason {
                let shown: Vec<&str> = keys.iter().take(6).copied().collect();
                let more = if keys.len() > 6 { format!(" y {} más", keys.len() - 6) } else { String::new() };
                r.notes.push(format!("sin equivalente ({why}): {}{more}", shown.join(", ")));
            }
            // Permisos por sitio y estado de la ventana.
            let (pw, pk, precs) = crate::glue::settings_map::merge_permissions(ctx.dest(), &inter, &prev, ctx.opts.existing, &salt, ctx.dry());
            if !ctx.dry() {
                for (k, a) in precs {
                    ctx.ledger.artifacts.insert(k, a);
                }
            }
            r = r.count("sitios_con_permisos", inter.get("permissions").and_then(Value::as_object).map_or(0, Map::len)).count("permisos_escritos", pw).count("permisos_respetados", pk);
            if crate::glue::settings_map::window_state(ctx.dest(), &inter, ctx.dry()) {
                r = r.count("estado_de_ventana", 1);
            }
            if inter_put == Some(super::Put::Kept) {
                r.notes.push("surf-settings.json (copia de referencia de los ajustes de Surf) se ha cambiado en la copia y se conserva".into());
            }
            r
        });
        out.push(r);
    }
    if wk {
        let r = keys_report.take().unwrap_or_else(|| {
            let ai = ai.as_ref();
            let models = ai.map_or(0, |a| a.models().len());
            let with_key = ai.map_or(0, |a| a.providers_with_key().len());
            let mut r = CategoryReport::new(Category::Keys, status_of(m.keys_written, m.keys_kept)).count("modelos", models).count("proveedores_con_clave", with_key).count("claves_escritas", m.keys_written).count("claves_respetadas", m.keys_kept);
            if with_key == 0 && m.keys_written == 0 {
                r.status = Status::Skipped;
                r.notes.push("Surf no tenía ninguna clave de proveedor guardada".into());
            }
            if m.keys_kept > 0 {
                r.notes.push("la copia ya tiene sus propias claves y se conservan".into());
            }
            if let Some(e) = &write_err {
                r.status = Status::Failed;
                r.notes.push(e.clone());
            }
            r.notes.push("las claves quedan cifradas (DPAPI) en settings.json, el mismo sitio que usan Ajustes, el chat y la limpieza de nombres".into());
            r
        });
        out.push(r);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_dropped_at_any_depth() {
        let v = json!({
            "user_id": "u", "api_key": "SECRETO-1",
            "settings": {"search_engine": "google", "model_settings": [{"id": "m", "provider": "openai", "custom_key": "SECRETO-2", "label": "M"}], "nested": {"access_token": "SECRETO-3", "refreshToken": "SECRETO-4", "ok": true}},
        });
        let clean = without_secrets(&v);
        let text = clean.to_string();
        assert!(!text.contains("SECRETO"), "no debe quedar ningún secreto");
        assert_eq!(clean["settings"]["search_engine"], "google");
        assert_eq!(clean["settings"]["model_settings"][0]["label"], "M");
        assert_eq!(clean["settings"]["nested"]["ok"], true);
    }

    #[test]
    fn intermediate_keeps_surf_names_and_flattens_partitions() {
        let t = crate::import::snapshot::TempDir::new(&std::env::temp_dir(), "settings").unwrap();
        let p = t.path();
        std::fs::write(p.join("user.json"), json!({"user_id": "x", "api_key": "SECRETO", "settings": {"search_engine": "google", "app_style": "dark", "model_settings": [{"id": "a", "custom_key": "SECRETO"}]}}).to_string()).unwrap();
        std::fs::write(p.join("surf-fixes-ui.json"), json!({"theme_preset": "glass1", "collapsible_topbar": true, "language": "es"}).to_string()).unwrap();
        std::fs::write(p.join("permissions.json"), json!({"C:\\ruta\\Partitions\\horizon": {"https://a.test": {"geolocation": false}}}).to_string()).unwrap();
        std::fs::create_dir_all(p.join("Partitions").join("horizon")).unwrap();
        std::fs::write(p.join("Partitions").join("horizon").join("Preferences"), json!({"partition": {"per_host_zoom_levels": {"x": {"a.test": {"zoom_level": 1.5, "last_modified": "1"}}}}, "spellcheck": {"dictionaries": ["es"]}}).to_string()).unwrap();
        let (v, n) = intermediate(p);
        assert_eq!(n, 3);
        assert!(!v.to_string().contains("SECRETO"));
        assert!(v["user"].get("user_id").is_none());
        assert_eq!(v["ui"]["theme_preset"], "glass1");
        assert_eq!(v["permissions"]["https://a.test"]["geolocation"], false);
        assert_eq!(v["zoom"]["a.test"], 1.5);
        assert_eq!(v["spellcheck"]["dictionaries"][0], "es");
    }
}
