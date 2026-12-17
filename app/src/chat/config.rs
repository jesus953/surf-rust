//! Los ajustes de la app (`settings::model::Settings`: claves DPAPI por proveedor, modelos propios, modelo elegido) →
//! `surf_ai::keys::AiSettings`, que resuelve el modelo efectivo con las reglas de Surf (catálogo, niveles, clave
//! heredada del parche 30). Una sola fuente de verdad: el desplegable de Ajustes se rellena con este mismo catálogo.
use surf_ai::keys::{AiSettings, EffectiveModel, ModelSetting as AiModel};
use surf_ai::{models, AiError, AiErrorKind, ApiKey, Provider, Tier};

use crate::settings::ai::ModelInfo;
use crate::settings::model::Settings;

/// Ajustes de IA en el formato del crate `ai`.
pub fn ai_settings(s: &Settings) -> AiSettings {
    let u = &s.settings;
    let mut out = AiSettings {
        selected_model: (!u.selected_model.is_empty()).then(|| u.selected_model.clone()),
        model_settings: u
            .model_settings
            .iter()
            .filter(|m| !m.id.is_empty())
            .map(|m| {
                let ne = |x: &str| (!x.is_empty()).then(|| x.to_owned());
                AiModel {
                    id: m.id.clone(),
                    provider: if m.provider.is_empty() { "custom".into() } else { m.provider.clone() },
                    label: ne(&m.label),
                    custom_model_name: ne(&m.custom_model_name),
                    provider_url: ne(&m.provider_url),
                    skip_append_open_ai_suffix: m.skip_append_open_ai_suffix,
                    max_tokens: (m.max_tokens > 0).then_some(m.max_tokens),
                    vision: Some(m.vision),
                    supports_json_format: Some(m.supports_json_format),
                    custom_key: (!m.custom_key.is_empty()).then(|| ApiKey::new(m.custom_key.expose())),
                    ..Default::default()
                }
            })
            .collect(),
        always_include_screenshot_in_chat: u.always_include_screenshot_in_chat,
        automatic_chat_prompt_generation: u.automatic_chat_prompt_generation,
    };
    for (name, key) in &s.provider_keys {
        if let Some(p) = Provider::parse(name).filter(|p| *p != Provider::Custom) {
            if !key.is_empty() {
                out.set_provider_key(p, ApiKey::new(key.expose()));
            }
        }
    }
    out
}

/// Modelo con el que se responde en el chat (el elegido en Ajustes → IA). `Err(MissingKey)` si no hay clave.
pub fn chat_model(s: &Settings) -> Result<EffectiveModel, AiError> {
    let ai = ai_settings(s);
    let m = ai.selected().ok_or_else(|| AiError::new(AiErrorKind::Config, "no hay ningún modelo"))?;
    // Un modelo propio sin clave puede ser válido (servidor local); uno de serie no.
    if m.provider != Provider::Custom && !m.has_key() {
        let mut e = AiError::new(AiErrorKind::MissingKey, "sin clave");
        e.provider = Some(m.provider);
        return Err(e);
    }
    Ok(m)
}

/// Modelo para tareas cortas (sugerencias): nivel «standard» por la regla `getMatchingModel`.
#[allow(dead_code)]
pub fn standard_model(s: &Settings) -> Option<EffectiveModel> {
    ai_settings(s).model_for_tier(Tier::Standard).filter(|m| m.provider == Provider::Custom || m.has_key())
}

/// Catálogo para el desplegable «Modelo de IA seleccionado» de Ajustes (los personalizados los añade Ajustes).
pub fn settings_catalogue() -> Vec<ModelInfo> {
    models::surf_models().map(|m| ModelInfo::new(m.id, m.label, m.provider.as_str())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::Secret;
    use crate::settings::model::ModelSetting;

    #[test]
    fn provider_key_reaches_the_selected_model() {
        let mut s = Settings::default();
        s.settings.selected_model = "gpt-5.4-nano".into();
        assert_eq!(chat_model(&s).map(|_| ()).unwrap_err().kind, AiErrorKind::MissingKey);
        s.provider_keys.insert("open-ai".into(), Secret::new("sk-test-FAKE-openai"));
        let m = chat_model(&s).expect("modelo");
        assert_eq!(m.id, "gpt-5.4-nano");
        assert!(m.has_key());
    }

    #[test]
    fn custom_model_without_key_is_usable() {
        let mut s = Settings::default();
        s.settings.model_settings.push(ModelSetting { id: "mock".into(), label: "Falso".into(), provider_url: "http://127.0.0.1:9/v1".into(), custom_model_name: "falso-1".into(), ..Default::default() });
        s.settings.selected_model = "mock".into();
        let m = chat_model(&s).expect("modelo propio");
        assert_eq!(m.provider, Provider::Custom);
        assert_eq!(m.api_model_id(), "falso-1");
        assert!(m.provider_config().is_ok());
    }

    #[test]
    fn catalogue_is_the_ai_crate_one() {
        let c = settings_catalogue();
        assert!(c.iter().any(|m| m.id == "gpt-5.4-nano" && m.provider == "open-ai"));
        assert!(c.iter().all(|m| ["open-ai", "anthropic", "google"].contains(&m.provider.as_str())));
    }
}
