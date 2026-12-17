//! Interfaz con la IA. El catálogo de modelos y las llamadas son del crate `ai`; aquí solo hay lo que Ajustes
//! necesita para pintar y guardar: proveedores, una lista de modelos que el crate `ai` puede sustituir
//! (`settings::Window::set_models`) y el acceso a las claves guardadas. Aquí no se llama a ninguna API.
use crate::secret::Secret;

use super::model::{ModelSetting, Settings};

/// Proveedores integrados: (clave de Surf, nombre en la interfaz, icono).
pub const PROVIDERS: [(&str, &str, &str); 3] = [("open-ai", "Open AI", "provider-openai"), ("anthropic", "Anthropic", "provider-claude"), ("google", "Google", "provider-gemini")];

pub fn provider_label(key: &str) -> &'static str {
    PROVIDERS.iter().find(|p| p.0 == key).map(|p| p.1).unwrap_or("Custom")
}

pub fn provider_icon(key: &str) -> &'static str {
    PROVIDERS.iter().find(|p| p.0 == key).map(|p| p.2).unwrap_or("settings-provider")
}

/// Un modelo elegible en «Modelo de IA seleccionado».
#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    pub label: String,
    /// «open-ai» | «anthropic» | «google» | «custom».
    pub provider: String,
}

impl ModelInfo {
    pub fn new(id: &str, label: &str, provider: &str) -> Self {
        Self { id: id.into(), label: label.into(), provider: provider.into() }
    }
}

/// Catálogo de reserva (el de Surf 0.5.18 con el parche 30, mismo orden) hasta que el crate `ai` dé el suyo.
pub fn fallback_models() -> Vec<ModelInfo> {
    [
        ("claude-opus-5-5", "Claude Opus 5.5", "anthropic"),
        ("claude-fable-5-1", "Claude Fable 5.1", "anthropic"),
        ("claude-sonnet-5-5", "Claude Sonnet 5.5", "anthropic"),
        ("claude-haiku-5-5", "Claude Haiku 5.5", "anthropic"),
        ("gpt-6-astra", "GPT-6 Astra", "open-ai"),
        ("gpt-6.1-sol", "GPT-6.1 Sol", "open-ai"),
        ("gpt-5.5", "GPT-5.5", "open-ai"),
        ("gpt-4.1", "GPT-4.1", "open-ai"),
        ("gpt-4.1-mini", "GPT-4.1 Mini", "open-ai"),
        ("gpt-6-luna", "GPT-6 Luna", "open-ai"),
        ("gpt-5.4-nano", "GPT-5.4 nano", "open-ai"),
        ("gpt-4o", "GPT-4o", "open-ai"),
        ("gpt-4o-mini", "GPT-4o Mini", "open-ai"),
        ("o3-mini", "o3 Mini", "open-ai"),
        ("gemini-2.0-flash", "Gemini 2.0 Flash", "google"),
    ]
    .into_iter()
    .map(|(i, l, p)| ModelInfo::new(i, l, p))
    .collect()
}

/// Modelos para el desplegable: el catálogo + los personalizados del usuario.
pub fn all_models(catalog: &[ModelInfo], s: &Settings) -> Vec<ModelInfo> {
    let mut v = catalog.to_vec();
    v.extend(s.settings.model_settings.iter().filter(|m| m.provider == "custom").map(|m| ModelInfo::new(&m.id, if m.label.is_empty() { &m.id } else { &m.label }, "custom")));
    v
}

#[allow(dead_code)] // Para el crate `ai`.
/// Clave guardada para un proveedor integrado («open-ai», «anthropic», «google»), si hay.
pub fn provider_key<'a>(s: &'a Settings, provider: &str) -> Option<&'a Secret> {
    s.provider_keys.get(provider).filter(|k| !k.is_empty())
}

/// Modelo personalizado por id.
pub fn custom_model<'a>(s: &'a Settings, id: &str) -> Option<&'a ModelSetting> {
    s.settings.model_settings.iter().find(|m| m.id == id && m.provider == "custom")
}

/// Versión enmascarada de una clave para la interfaz: nunca más de los 4 últimos caracteres.
pub fn masked(k: &Secret) -> String {
    let s = k.expose();
    let n = s.chars().count();
    if n == 0 {
        return String::new();
    }
    let tail: String = if n > 12 { s.chars().skip(n - 4).collect() } else { String::new() };
    format!("••••••••{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_keys() {
        assert_eq!(masked(&Secret::new("sk-falsa-0123456789abcd")), "••••••••abcd");
        assert_eq!(masked(&Secret::new("corta")), "••••••••");
        assert_eq!(masked(&Secret::default()), "");
    }
}
