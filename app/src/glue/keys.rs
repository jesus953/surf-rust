//! Una sola historia para las claves de los proveedores de IA.
//!
//! **Almacén canónico: `settings.json`** (`provider_keys[«open-ai»|«anthropic»|«google»]` y, para los modelos
//! propios, `settings.model_settings[].custom_key`), cifradas con DPAPI del usuario de Windows (`secret::Secret`:
//! en disco `dpapi:<hex>`, `Debug` enmascarado). Es lo que ya leían Ajustes → IA (campo de clave), el chat
//! (`chat::config::ai_settings`) y la limpieza de nombres de Mis cosas (`settings::ai::provider_key`); la importación
//! escribe ahí también (`glue::settings_map`).
//!
//! El otro candidato, `ai-keys.bin` (`surf_ai::keys::save_protected`, también DPAPI), solo lo escribía la importación
//! y nadie lo leía. Si un perfil lo tiene (importado antes de este cambio), [`migrate_legacy`] lo pasa a
//! `settings.json` al arrancar, **sin pisar** una clave que ya esté en los ajustes, comprueba que se puede volver a
//! leer y borra el archivo.
use std::path::Path;

use surf_ai::keys::AiSettings;

use crate::secret::Secret;
use crate::settings::model::Settings;

/// Archivo antiguo de claves (`surf_ai::keys`).
pub const LEGACY_FILE: &str = "ai-keys.bin";

/// Qué hizo la migración (solo recuentos).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Migrated {
    /// Claves que pasaron a `settings.json`.
    pub moved: usize,
    /// Claves que ya estaban en los ajustes (manda la de los ajustes).
    pub already: usize,
}

/// Pasa las claves de `ai` a `s` donde `s` no tenga ya una. Devuelve el recuento.
pub fn fill_missing(s: &mut Settings, ai: &AiSettings) -> Migrated {
    let mut m = Migrated::default();
    for p in super::settings_map::PROVIDERS {
        let key = ai.model_settings.iter().filter(|x| x.provider == p || (p == "open-ai" && x.provider == "openai")).find_map(|x| x.custom_key.as_ref()).filter(|k| !k.is_empty());
        let Some(key) = key else { continue };
        if s.provider_keys.get(p).is_some_and(|k| !k.is_empty()) {
            m.already += 1;
        } else {
            s.provider_keys.insert(p.to_owned(), Secret::new(key.expose()));
            m.moved += 1;
        }
    }
    for x in ai.model_settings.iter().filter(|x| x.provider == "custom") {
        let Some(key) = x.custom_key.as_ref().filter(|k| !k.is_empty()) else { continue };
        match s.settings.model_settings.iter_mut().find(|e| e.id == x.id) {
            Some(e) if !e.custom_key.is_empty() => m.already += 1,
            Some(e) => {
                e.custom_key = Secret::new(key.expose());
                m.moved += 1;
            }
            // Modelo propio que solo estaba en el archivo de claves: se trae entero.
            None => {
                s.settings.model_settings.push(crate::settings::model::ModelSetting {
                    id: x.id.clone(),
                    label: x.label.clone().unwrap_or_default(),
                    provider: "custom".into(),
                    provider_url: x.provider_url.clone().unwrap_or_default(),
                    custom_key: Secret::new(key.expose()),
                    custom_model_name: x.custom_model_name.clone().unwrap_or_default(),
                    max_tokens: x.max_tokens.unwrap_or(128_000),
                    vision: x.vision.unwrap_or(false),
                    supports_json_format: x.supports_json_format.unwrap_or(false),
                    skip_append_open_ai_suffix: x.skip_append_open_ai_suffix,
                    ..Default::default()
                });
                m.moved += 1;
            }
        }
    }
    m
}

/// Si el perfil tiene `ai-keys.bin`, pasa sus claves a `settings.json` y lo borra. `Ok(None)` = no había archivo.
/// Si algo falla, el archivo se deja donde está (se reintenta en el próximo arranque).
pub fn migrate_legacy(profile: &Path, s: &mut Settings) -> Result<Option<Migrated>, String> {
    let path = profile.join(LEGACY_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let ai = surf_ai::keys::load_protected(&path).map_err(|e| format!("no se pudo leer {LEGACY_FILE}: {e}"))?;
    let m = fill_missing(s, &ai);
    if m.moved > 0 {
        s.save(profile);
        // Comprobar que lo guardado se lee igual antes de borrar el archivo antiguo.
        let back = Settings::load(profile);
        if back.provider_keys != s.provider_keys || back.settings.model_settings != s.settings.model_settings {
            return Err("las claves no se pudieron comprobar en settings.json; se deja ai-keys.bin".into());
        }
    }
    std::fs::remove_file(&path).map_err(|e| format!("no se pudo borrar {LEGACY_FILE}: {e}"))?;
    Ok(Some(m))
}
