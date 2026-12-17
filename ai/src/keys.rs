//! Claves y ajustes de IA.
//!
//! - Importar de un perfil de Surf: `user.json` → `settings` (formato deducido del código de Surf, no
//!   de un perfil real): `selected_model`, `model_settings` (una entrada por modelo con lo que el
//!   usuario cambió: `id`, `provider`, `custom_key`, `custom_model_name`, `provider_url`,
//!   `skip_append_open_ai_suffix`, `max_tokens`, `vision`, `label`, `tier`…),
//!   `always_include_screenshot_in_chat`, `automatic_chat_prompt_generation`.
//! - [`AiSettings::models`]: la lista efectiva como la arma Surf (modelos propios primero y luego los
//!   de serie con los ajustes encima) más la regla del parche: una clave por proveedor sirve para
//!   todos sus modelos.
//! - Copia propia cifrada con DPAPI (usuario actual de Windows): [`save_protected`] / [`load_protected`].
//!
//! Las claves van en [`ApiKey`], que no se imprime; los errores nunca llevan su texto.

use std::path::Path;

use serde_json::{Map, Value};

use crate::error::{AiError, AiErrorKind};
use crate::models::{self, ModelInfo, Provider, ReasoningCaps, Tier, DEFAULT_CONTEXT_BUDGET};
use crate::secret::ApiKey;
use crate::types::ProviderConfig;

/// Una entrada de `settings.model_settings`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModelSetting {
    pub id: String,
    /// `open-ai`, `anthropic`, `google`, `custom`.
    pub provider: String,
    pub label: Option<String>,
    pub tier: Option<String>,
    pub icon: Option<String>,
    pub vision: Option<bool>,
    pub supports_json_format: Option<bool>,
    pub max_tokens: Option<u32>,
    pub custom_model_name: Option<String>,
    pub provider_url: Option<String>,
    pub skip_append_open_ai_suffix: bool,
    pub custom_key: Option<ApiKey>,
    /// Campos que no conocemos: se conservan al guardar.
    pub extra: Map<String, Value>,
}

const KNOWN: [&str; 12] = [
    "id",
    "provider",
    "label",
    "tier",
    "icon",
    "vision",
    "supports_json_format",
    "max_tokens",
    "custom_model_name",
    "provider_url",
    "skip_append_open_ai_suffix",
    "custom_key",
];

impl ModelSetting {
    fn from_value(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        let s = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_string).filter(|x| !x.is_empty());
        let id = s("id")?;
        let mut extra = Map::new();
        for (k, val) in o {
            if !KNOWN.contains(&k.as_str()) {
                extra.insert(k.clone(), val.clone());
            }
        }
        Some(ModelSetting {
            provider: s("provider").unwrap_or_else(|| models::infer_provider(&id).map(|p| p.as_str().to_string()).unwrap_or_default()),
            id,
            label: s("label"),
            tier: s("tier"),
            icon: s("icon"),
            vision: o.get("vision").and_then(Value::as_bool),
            supports_json_format: o.get("supports_json_format").and_then(Value::as_bool),
            max_tokens: o.get("max_tokens").and_then(Value::as_f64).filter(|n| *n > 0.0).map(|n| n as u32),
            custom_model_name: s("custom_model_name"),
            provider_url: s("provider_url"),
            skip_append_open_ai_suffix: o.get("skip_append_open_ai_suffix").and_then(Value::as_bool) == Some(true),
            custom_key: s("custom_key").map(ApiKey::new).filter(|k| !k.is_empty()),
            extra,
        })
    }

    fn to_value(&self, with_key: bool) -> Value {
        let mut o = self.extra.clone();
        o.insert("id".into(), Value::from(self.id.clone()));
        o.insert("provider".into(), Value::from(self.provider.clone()));
        let mut put = |k: &str, v: Option<Value>| {
            if let Some(v) = v {
                o.insert(k.into(), v);
            }
        };
        put("label", self.label.clone().map(Value::from));
        put("tier", self.tier.clone().map(Value::from));
        put("icon", self.icon.clone().map(Value::from));
        put("vision", self.vision.map(Value::from));
        put("supports_json_format", self.supports_json_format.map(Value::from));
        put("max_tokens", self.max_tokens.map(Value::from));
        put("custom_model_name", self.custom_model_name.clone().map(Value::from));
        put("provider_url", self.provider_url.clone().map(Value::from));
        put("skip_append_open_ai_suffix", self.skip_append_open_ai_suffix.then_some(Value::from(true)));
        if with_key {
            put("custom_key", self.custom_key.as_ref().map(|k| Value::from(k.expose())));
        }
        Value::Object(o)
    }
}

/// Los ajustes de IA de Surf que nos interesan.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AiSettings {
    pub selected_model: Option<String>,
    pub model_settings: Vec<ModelSetting>,
    pub always_include_screenshot_in_chat: bool,
    pub automatic_chat_prompt_generation: bool,
}

/// Un modelo ya resuelto: catálogo + ajustes del usuario + clave heredada.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectiveModel {
    pub id: String,
    pub label: String,
    pub provider: Provider,
    pub tier: Tier,
    pub vision: bool,
    pub max_tokens: Option<u32>,
    pub custom_model_name: Option<String>,
    pub provider_url: Option<String>,
    pub skip_append_open_ai_suffix: bool,
    /// Entrada del catálogo, si es un modelo de serie.
    pub info: Option<&'static ModelInfo>,
    key: Option<ApiKey>,
}

impl EffectiveModel {
    pub fn has_key(&self) -> bool {
        self.key.as_ref().is_some_and(|k| !k.is_empty())
    }

    /// Nombre que se manda a la API. Personalizado: `custom_model_name ?? label` (Surf); de serie:
    /// `custom_model_name || id` (parche).
    pub fn api_model_id(&self) -> String {
        match self.provider {
            Provider::Custom => self.custom_model_name.clone().unwrap_or_else(|| self.label.clone()),
            _ => self.custom_model_name.clone().unwrap_or_else(|| self.id.clone()),
        }
    }

    /// Presupuesto de tokens de entrada (Surf: `max_tokens || 128e3` en los personalizados,
    /// `|| 32e3` en los del parche).
    pub fn context_budget(&self) -> u32 {
        if let Some(m) = self.max_tokens {
            return m;
        }
        match (self.provider, self.info) {
            (Provider::Custom, _) => DEFAULT_CONTEXT_BUDGET,
            (_, Some(info)) => info.context_budget(),
            _ => 32_000,
        }
    }

    pub fn reasoning_caps(&self) -> ReasoningCaps {
        models::reasoning_caps(self.provider, &self.api_model_id())
    }

    /// Dónde llamar y con qué clave. Error `MissingKey` si falta (salvo en servidores propios).
    pub fn provider_config(&self) -> Result<ProviderConfig, AiError> {
        let key = self.key.clone().unwrap_or_default();
        match self.provider {
            Provider::Custom => {
                let url = self
                    .provider_url
                    .clone()
                    .filter(|u| !u.trim().is_empty())
                    .ok_or_else(|| AiError::new(AiErrorKind::Config, "el modelo propio no tiene URL").with_provider(Provider::Custom))?;
                let mut c = ProviderConfig::custom(url, key);
                c.skip_append_suffix = self.skip_append_open_ai_suffix;
                Ok(c)
            }
            p => {
                if key.is_empty() {
                    return Err(AiError::new(AiErrorKind::MissingKey, "").with_provider(p));
                }
                Ok(match p {
                    Provider::OpenAi => ProviderConfig::openai(key),
                    Provider::Anthropic => ProviderConfig::anthropic(key),
                    _ => ProviderConfig::google(key),
                })
            }
        }
    }
}

impl AiSettings {
    /// Lee el texto de un `user.json` de Surf (`{…, "settings": {…}}`; también acepta el objeto
    /// `settings` suelto).
    pub fn from_user_json(text: &str) -> Result<Self, AiError> {
        let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| AiError::new(AiErrorKind::Config, format!("user.json no es JSON válido (línea {})", e.line())))?;
        let s = v.get("settings").unwrap_or(&v);
        if !s.is_object() {
            return Err(AiError::new(AiErrorKind::Config, "user.json sin «settings»"));
        }
        Ok(Self::from_settings_value(s))
    }

    fn from_settings_value(s: &Value) -> Self {
        AiSettings {
            selected_model: s.get("selected_model").and_then(Value::as_str).map(str::to_string).filter(|x| !x.is_empty()),
            model_settings: s
                .get("model_settings")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(ModelSetting::from_value).collect())
                .unwrap_or_default(),
            always_include_screenshot_in_chat: s.get("always_include_screenshot_in_chat").and_then(Value::as_bool).unwrap_or(false),
            automatic_chat_prompt_generation: s.get("automatic_chat_prompt_generation").and_then(Value::as_bool).unwrap_or(false),
        }
    }

    /// Importa de la carpeta de un perfil de Surf (`<perfil>/user.json`).
    pub fn import_surf_profile(profile_dir: &Path) -> Result<Self, AiError> {
        let path = profile_dir.join("user.json");
        let text = std::fs::read_to_string(&path).map_err(|e| AiError::new(AiErrorKind::Config, format!("no se puede leer user.json: {e}")))?;
        Self::from_user_json(&text)
    }

    /// JSON de los ajustes. Con `with_keys == false` las claves se omiten (para registros o
    /// exportar sin secretos).
    pub fn to_json(&self, with_keys: bool) -> Value {
        let mut o = Map::new();
        if let Some(s) = &self.selected_model {
            o.insert("selected_model".into(), Value::from(s.clone()));
        }
        o.insert("model_settings".into(), Value::Array(self.model_settings.iter().map(|m| m.to_value(with_keys)).collect()));
        o.insert("always_include_screenshot_in_chat".into(), Value::from(self.always_include_screenshot_in_chat));
        o.insert("automatic_chat_prompt_generation".into(), Value::from(self.automatic_chat_prompt_generation));
        Value::Object(o)
    }

    /// La lista de modelos como en Ajustes → IA (y el orden que usa la regla de niveles).
    pub fn models(&self) -> Vec<EffectiveModel> {
        let mut out = Vec::new();
        for s in self.model_settings.iter().filter(|s| s.provider == "custom") {
            out.push(EffectiveModel {
                id: s.id.clone(),
                label: s.label.clone().or_else(|| s.custom_model_name.clone()).unwrap_or_else(|| s.id.clone()),
                provider: Provider::Custom,
                tier: s.tier.as_deref().and_then(Tier::parse).unwrap_or(Tier::Premium),
                vision: s.vision.unwrap_or(false),
                max_tokens: s.max_tokens,
                custom_model_name: s.custom_model_name.clone(),
                provider_url: s.provider_url.clone(),
                skip_append_open_ai_suffix: s.skip_append_open_ai_suffix,
                info: None,
                key: s.custom_key.clone(),
            });
        }
        for info in models::surf_models() {
            let s = self.model_settings.iter().find(|s| s.id == info.id);
            out.push(EffectiveModel {
                id: info.id.to_string(),
                label: s.and_then(|s| s.label.clone()).unwrap_or_else(|| info.label.to_string()),
                provider: info.provider,
                tier: s.and_then(|s| s.tier.as_deref()).and_then(Tier::parse).unwrap_or(info.tier),
                vision: s.and_then(|s| s.vision).unwrap_or(info.vision),
                max_tokens: s.and_then(|s| s.max_tokens).or(info.surf_max_tokens),
                custom_model_name: s.and_then(|s| s.custom_model_name.clone()),
                provider_url: None,
                skip_append_open_ai_suffix: false,
                info: Some(info),
                key: s.and_then(|s| s.custom_key.clone()),
            });
        }
        // Parche 30: la primera clave de cada proveedor vale para sus otros modelos. Las entradas de
        // ajustes de modelos que ya no están en el catálogo también cuentan.
        let mut inherited: Vec<(Provider, ApiKey)> = Vec::new();
        let candidates = out
            .iter()
            .filter(|m| m.provider != Provider::Custom)
            .filter_map(|m| m.key.clone().map(|k| (m.provider, k)))
            .chain(self.model_settings.iter().filter_map(|s| Some((Provider::parse(&s.provider)?, s.custom_key.clone()?))));
        for (p, k) in candidates {
            if p != Provider::Custom && !inherited.iter().any(|(q, _)| *q == p) {
                inherited.push((p, k));
            }
        }
        for m in out.iter_mut().filter(|m| m.provider != Provider::Custom && m.key.is_none()) {
            m.key = inherited.iter().find(|(p, _)| *p == m.provider).map(|(_, k)| k.clone());
        }
        out
    }

    /// El modelo elegido (`selected_model`, o el primero de la lista como Surf).
    pub fn selected(&self) -> Option<EffectiveModel> {
        let list = self.models();
        let id = self.selected_model.as_deref().unwrap_or(models::DEFAULT_MODEL_ID);
        list.iter().find(|m| m.id == id).cloned().or_else(|| list.into_iter().next())
    }

    /// Modelo para un nivel (`getMatchingModel`): el elegido si ya es de ese nivel; si se pide
    /// «standard» y el elegido es «premium», el primer «standard» del mismo proveedor.
    pub fn model_for_tier(&self, tier: Tier) -> Option<EffectiveModel> {
        let sel = self.selected()?;
        if sel.tier == tier {
            return Some(sel);
        }
        if tier == Tier::Standard && sel.tier == Tier::Premium {
            if let Some(m) = self.models().into_iter().find(|m| m.provider == sel.provider && m.tier == Tier::Standard) {
                return Some(m);
            }
        }
        Some(sel)
    }

    /// Guarda la clave de un proveedor (en la entrada de su primer modelo de serie, como haría
    /// Ajustes → IA). Clave vacía = quitarla de todos sus modelos.
    pub fn set_provider_key(&mut self, provider: Provider, key: ApiKey) {
        if provider == Provider::Custom {
            return;
        }
        let p = provider.as_str();
        for s in self.model_settings.iter_mut().filter(|s| s.provider == p) {
            s.custom_key = None;
        }
        if key.is_empty() {
            return;
        }
        let Some(first) = models::surf_models().find(|m| m.provider == provider) else { return };
        match self.model_settings.iter_mut().find(|s| s.id == first.id) {
            Some(s) => s.custom_key = Some(key),
            None => self.model_settings.push(ModelSetting {
                id: first.id.to_string(),
                provider: p.to_string(),
                custom_key: Some(key),
                ..ModelSetting::default()
            }),
        }
    }

    /// Proveedores con clave.
    pub fn providers_with_key(&self) -> Vec<Provider> {
        let mut out = Vec::new();
        for s in &self.model_settings {
            if let (Some(p), true) = (Provider::parse(&s.provider), s.custom_key.is_some()) {
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        out
    }
}

// ------------------------------------------------------------------------------------------ DPAPI

const MAGIC: &[u8] = b"SURFAI1\n";
const ENTROPY: &[u8] = b"surf-rust/ai/keys/v1";

/// Cifra con DPAPI (solo el mismo usuario de Windows puede descifrar).
#[cfg(windows)]
pub fn protect(plain: &[u8]) -> Result<Vec<u8>, AiError> {
    dpapi::run(plain, true)
}

#[cfg(windows)]
pub fn unprotect(blob: &[u8]) -> Result<Vec<u8>, AiError> {
    dpapi::run(blob, false)
}

#[cfg(not(windows))]
pub fn protect(_plain: &[u8]) -> Result<Vec<u8>, AiError> {
    Err(AiError::new(AiErrorKind::Config, "el almacén cifrado de claves solo existe en Windows (DPAPI)"))
}

#[cfg(not(windows))]
pub fn unprotect(_blob: &[u8]) -> Result<Vec<u8>, AiError> {
    Err(AiError::new(AiErrorKind::Config, "el almacén cifrado de claves solo existe en Windows (DPAPI)"))
}

#[cfg(windows)]
mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

    use super::ENTROPY;
    use crate::error::{AiError, AiErrorKind};

    pub(super) fn run(input: &[u8], encrypt: bool) -> Result<Vec<u8>, AiError> {
        let len = u32::try_from(input.len()).map_err(|_| AiError::new(AiErrorKind::Config, "datos demasiado grandes"))?;
        let mut inp = input.to_vec();
        let mut ent = ENTROPY.to_vec();
        let in_blob = CRYPT_INTEGER_BLOB { cbData: len, pbData: inp.as_mut_ptr() };
        let ent_blob = CRYPT_INTEGER_BLOB { cbData: ent.len() as u32, pbData: ent.as_mut_ptr() };
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        // SAFETY: los punteros apuntan a búferes vivos durante la llamada; `out` lo reserva el
        // sistema y se libera con LocalFree tras copiarlo.
        let ok = unsafe {
            if encrypt {
                CryptProtectData(&in_blob, std::ptr::null(), &ent_blob, std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            } else {
                CryptUnprotectData(&in_blob, std::ptr::null_mut(), &ent_blob, std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            }
        };
        inp.fill(0);
        if ok == 0 || out.pbData.is_null() {
            let code = std::io::Error::last_os_error();
            return Err(AiError::new(AiErrorKind::Config, format!("DPAPI: {code}")));
        }
        // SAFETY: el sistema devolvió `cbData` bytes válidos en `pbData`.
        let data = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
        // SAFETY: memoria reservada por DPAPI con LocalAlloc; se borra antes de liberarla.
        unsafe {
            std::ptr::write_bytes(out.pbData, 0, out.cbData as usize);
            LocalFree(out.pbData as _);
        }
        Ok(data)
    }
}

/// Guarda los ajustes (con claves) cifrados en `path` (escritura atómica).
pub fn save_protected(path: &Path, settings: &AiSettings) -> Result<(), AiError> {
    let mut plain = serde_json::to_vec(&settings.to_json(true)).map_err(|e| AiError::new(AiErrorKind::Config, e.to_string()))?;
    let blob = protect(&plain);
    plain.fill(0);
    let mut file = MAGIC.to_vec();
    file.extend_from_slice(&blob?);
    let io = |e: std::io::Error| AiError::new(AiErrorKind::Config, format!("no se pudo guardar las claves: {e}"));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &file).map_err(io)?;
    std::fs::rename(&tmp, path).map_err(io)
}

/// Lee lo guardado con [`save_protected`]. Si el archivo no existe, ajustes vacíos.
pub fn load_protected(path: &Path) -> Result<AiSettings, AiError> {
    let file = match std::fs::read(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(AiSettings::default()),
        Err(e) => return Err(AiError::new(AiErrorKind::Config, format!("no se pudo leer las claves: {e}"))),
    };
    let blob = file.strip_prefix(MAGIC).ok_or_else(|| AiError::new(AiErrorKind::Config, "archivo de claves no reconocido"))?;
    let mut plain = unprotect(blob)?;
    let parsed = serde_json::from_slice::<Value>(&plain);
    plain.fill(0);
    let v = parsed.map_err(|_| AiError::new(AiErrorKind::Config, "archivo de claves dañado"))?;
    Ok(AiSettings::from_settings_value(&v))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Perfil de prueba hecho a mano (claves falsas).
    const USER_JSON: &str = r#"{
      "user_id": "u-1",
      "settings": {
        "selected_model": "claude-opus-5-5",
        "embedding_model": "english_small",
        "always_include_screenshot_in_chat": true,
        "model_settings": [
          {"id": "claude-sonnet-5-5", "provider": "anthropic", "custom_key": "sk-ant-test-FAKE-000000000000"},
          {"id": "gpt-4.1", "provider": "open-ai", "custom_key": "sk-test-FAKE-openai-111111"},
          {"id": "llama-local", "provider": "custom", "label": "Llama local", "custom_model_name": "llama3.1:8b",
           "provider_url": "http://127.0.0.1:11434", "max_tokens": 8000, "vision": false, "extra_field": 7}
        ]
      }
    }"#;

    #[test]
    fn surf_resolution_rules() {
        let s = AiSettings::from_user_json(USER_JSON).expect("json");
        assert!(s.always_include_screenshot_in_chat);
        let models = s.models();
        assert_eq!(models[0].id, "llama-local");
        assert_eq!(models[0].api_model_id(), "llama3.1:8b");
        assert_eq!(models[0].context_budget(), 8000);
        let sel = s.selected().expect("elegido");
        assert_eq!(sel.id, "claude-opus-5-5");
        // Clave heredada del Sonnet (parche 30).
        assert!(sel.has_key());
        let cfg = sel.provider_config().expect("config");
        assert_eq!(cfg.provider, Provider::Anthropic);
        assert_eq!(cfg.api_key.expose(), "sk-ant-test-FAKE-000000000000");
        assert_eq!(s.model_for_tier(Tier::Standard).map(|m| m.id), Some("claude-haiku-5-5".to_string()));
        let custom = models[0].provider_config().expect("custom");
        assert_eq!(custom.base_url.as_deref(), Some("http://127.0.0.1:11434"));
        // Google sin clave.
        let gem = models.iter().find(|m| m.id == "gemini-2.0-flash").expect("gemini");
        assert_eq!(gem.provider_config().map_err(|e| e.kind), Err(AiErrorKind::MissingKey));
        // Nada de claves en Debug ni en el JSON sin claves.
        let dbg = format!("{s:?} {models:?}");
        assert!(!dbg.contains("FAKE"), "{dbg}");
        assert!(!s.to_json(false).to_string().contains("FAKE"));
        assert!(s.to_json(true).to_string().contains("extra_field"));
    }

    #[test]
    fn set_key_and_round_trip() {
        let mut s = AiSettings::default();
        s.set_provider_key(Provider::OpenAi, ApiKey::new("sk-test-FAKE-222222222222"));
        assert_eq!(s.providers_with_key(), vec![Provider::OpenAi]);
        let m = s.models().into_iter().find(|m| m.id == "gpt-5.4-nano").expect("nano");
        assert!(m.has_key());
        s.set_provider_key(Provider::OpenAi, ApiKey::default());
        assert!(s.providers_with_key().is_empty());
        assert!(AiSettings::from_user_json("no json").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_round_trip() {
        let dir = std::env::temp_dir().join(format!("surf-ai-test-{}", std::process::id()));
        let path = dir.join("ai-keys.bin");
        let s = AiSettings::from_user_json(USER_JSON).expect("json");
        save_protected(&path, &s).expect("guardar");
        let raw = std::fs::read(&path).expect("leer");
        assert!(raw.starts_with(MAGIC));
        assert!(!String::from_utf8_lossy(&raw).contains("FAKE"), "la clave no puede ir en claro");
        let back = load_protected(&path).expect("cargar");
        assert_eq!(back, s);
        // Otro contenido = error claro, sin pánico.
        std::fs::write(&path, b"SURFAI1\nbasura").expect("escribir");
        assert_eq!(load_protected(&path).map_err(|e| e.kind), Err(AiErrorKind::Config));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(load_protected(&path).map(|s| s.model_settings.len()).ok(), Some(0));
    }
}
