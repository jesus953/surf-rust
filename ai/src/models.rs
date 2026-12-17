//! Catálogo de modelos: los de Surf 0.5.18, los que añadió nuestro parche (v2.2) y algunos actuales.
//!
//! Fuente: `Twe` en `reference/app/out/renderer/assets/index-61d50517.js` (marcado `/*surf-p30*/`),
//! la lista de ids del addon nativo (`gpt-4.1 … gemini-2.0-flash`) y `30-ai-proxy.js`.

use serde::{Deserialize, Serialize};

use crate::types::Effort;

/// Proveedor. Los nombres serializados son los de Surf (`user.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Provider {
    #[serde(rename = "open-ai")]
    OpenAi,
    #[serde(rename = "anthropic")]
    Anthropic,
    #[serde(rename = "google")]
    Google,
    #[serde(rename = "custom")]
    Custom,
}

impl Provider {
    /// Identificador de Surf.
    pub fn as_str(self) -> &'static str {
        match self {
            Provider::OpenAi => "open-ai",
            Provider::Anthropic => "anthropic",
            Provider::Google => "google",
            Provider::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "open-ai" | "openai" => Some(Provider::OpenAi),
            "anthropic" => Some(Provider::Anthropic),
            "google" => Some(Provider::Google),
            "custom" => Some(Provider::Custom),
            _ => None,
        }
    }

    /// Etiqueta de Surf (`wwe` en el bundle): «Open AI», «Anthropic», «Google», «Custom».
    pub fn label(self) -> &'static str {
        match self {
            Provider::OpenAi => "Open AI",
            Provider::Anthropic => "Anthropic",
            Provider::Google => "Google",
            Provider::Custom => "Custom",
        }
    }

    /// Formato de la API que se usa con este proveedor.
    pub fn wire(self) -> WireFormat {
        match self {
            Provider::Anthropic => WireFormat::AnthropicMessages,
            _ => WireFormat::OpenAiChat,
        }
    }

    /// URL oficial del endpoint de chat.
    pub fn default_endpoint(self) -> Option<&'static str> {
        match self {
            Provider::OpenAi => Some("https://api.openai.com/v1/chat/completions"),
            Provider::Anthropic => Some("https://api.anthropic.com/v1/messages"),
            Provider::Google => Some("https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"),
            Provider::Custom => None,
        }
    }
}

/// Formato de la petición.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireFormat {
    /// Chat Completions de OpenAI (también Google en modo compatible y los servidores locales).
    OpenAiChat,
    /// Messages API de Anthropic.
    AnthropicMessages,
}

/// Nivel del modelo. Surf usa «standard» para las tareas auxiliares (título, modo de chat, nombres).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Premium,
    Standard,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Premium => "premium",
            Tier::Standard => "standard",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "premium" | "premium_vision" => Some(Tier::Premium),
            "standard" => Some(Tier::Standard),
            _ => None,
        }
    }
}

/// De dónde sale la entrada del catálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Lista original de Surf 0.5.18.
    Surf,
    /// Añadido por nuestro parche (sale en el Ajustes → IA del Surf parcheado).
    Patch,
    /// No está en Surf: modelo actual conocido del proveedor. La interfaz puede enseñarlos aparte.
    Extra,
}

/// Un modelo del catálogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub provider: Provider,
    pub tier: Tier,
    /// Icono de Surf: `open-ai`, `claude`, `gemini`.
    pub icon: &'static str,
    pub vision: bool,
    pub supports_json_format: bool,
    /// `max_tokens` del catálogo de Surf/parche (32 000 en los modelos del parche, 16 000 en
    /// GPT-5.4 nano). Surf lo pasa al addon nativo como tamaño máximo del modelo.
    pub surf_max_tokens: Option<u32>,
    /// Ventana de contexto real, si la conocemos.
    pub context_window: Option<u32>,
    /// Máximo de tokens de salida, si lo conocemos.
    pub max_output_tokens: Option<u32>,
    pub origin: Origin,
    /// Retirado por el proveedor: se conserva para reconocer perfiles antiguos, no para ofrecerlo.
    pub retired: bool,
}

impl ModelInfo {
    /// Presupuesto de tokens de entrada que usa el ensamblador de contexto por defecto: el
    /// `max_tokens` de Surf si lo hay; si no, 128 000 (el valor por defecto de Surf para modelos
    /// personalizados) acotado a la ventana real menos la salida.
    pub fn context_budget(&self) -> u32 {
        if let Some(m) = self.surf_max_tokens {
            return m;
        }
        let default = DEFAULT_CONTEXT_BUDGET;
        match self.context_window {
            Some(w) => default.min(w.saturating_sub(self.max_output_tokens.unwrap_or(0).min(w / 2))),
            None => default,
        }
    }
}

/// Presupuesto de Surf para un modelo personalizado sin `max_tokens` (`max_tokens || 128e3`).
pub const DEFAULT_CONTEXT_BUDGET: u32 = 128_000;

/// Modelo por defecto de Surf (`Awe` en el bundle).
pub const DEFAULT_MODEL_ID: &str = "gpt-4.1";

#[allow(clippy::too_many_arguments)] // tabla constante: una fila por modelo
const fn m(
    id: &'static str,
    label: &'static str,
    provider: Provider,
    tier: Tier,
    vision: bool,
    surf_max_tokens: Option<u32>,
    context_window: Option<u32>,
    max_output_tokens: Option<u32>,
    origin: Origin,
) -> ModelInfo {
    let icon = match provider {
        Provider::Anthropic => "claude",
        Provider::Google => "gemini",
        _ => "open-ai",
    };
    ModelInfo {
        id,
        label,
        provider,
        tier,
        icon,
        vision,
        supports_json_format: true,
        surf_max_tokens,
        context_window,
        max_output_tokens,
        origin,
        retired: false,
    }
}

const fn retired(mut info: ModelInfo) -> ModelInfo {
    info.retired = true;
    info
}

use Origin::{Extra, Patch, Surf};
use Provider::{Anthropic, Google, OpenAi};
use Tier::{Premium, Standard};

const M1: Option<u32> = Some(1_000_000);

/// El catálogo. Primero, en el mismo orden que el Surf parcheado (el orden importa: el modelo
/// «standard» de un proveedor es el primero de la lista); después los de Surf ya retirados y los extra.
pub const CATALOG: &[ModelInfo] = &[
    // --- Surf parcheado (orden de `Twe`) ---
    m("claude-opus-5-5", "Claude Opus 5.5", Anthropic, Premium, true, Some(32_000), M1, Some(128_000), Patch),
    m("claude-fable-5-1", "Claude Fable 5.1", Anthropic, Premium, true, Some(32_000), M1, Some(128_000), Patch),
    m("claude-sonnet-5-5", "Claude Sonnet 5.5", Anthropic, Premium, true, Some(32_000), M1, Some(128_000), Patch),
    m("claude-haiku-5-5", "Claude Haiku 5.5", Anthropic, Standard, true, Some(32_000), M1, Some(128_000), Patch),
    m("gpt-6-astra", "GPT-6 Astra", OpenAi, Premium, true, Some(32_000), None, None, Patch),
    m("gpt-6.1-sol", "GPT-6.1 Sol", OpenAi, Premium, true, Some(32_000), None, None, Patch),
    m("gpt-5.5", "GPT-5.5", OpenAi, Premium, true, Some(32_000), None, None, Patch),
    m("gpt-4.1", "GPT-4.1", OpenAi, Premium, true, None, Some(1_047_576), Some(32_768), Surf),
    m("gpt-4.1-mini", "GPT-4.1 Mini", OpenAi, Standard, true, None, Some(1_047_576), Some(32_768), Surf),
    m("gpt-6-luna", "GPT-6 Luna", OpenAi, Standard, true, Some(32_000), None, None, Patch),
    m("gpt-5.4-nano", "GPT-5.4 nano", OpenAi, Standard, true, Some(16_000), None, None, Patch),
    m("gpt-4o", "GPT-4o", OpenAi, Premium, true, None, Some(128_000), Some(16_384), Surf),
    m("gpt-4o-mini", "GPT-4o Mini", OpenAi, Standard, true, None, Some(128_000), Some(16_384), Surf),
    m("o3-mini", "o3 Mini", OpenAi, Premium, false, None, Some(200_000), Some(100_000), Surf),
    m("gemini-2.0-flash", "Gemini 2.0 Flash", Google, Standard, true, None, Some(1_048_576), Some(8_192), Surf),
    // --- Surf original, retirados por Anthropic (el parche los quitó de la lista) ---
    retired(m("claude-3-7-sonnet-latest", "Claude 3.7 Sonnet", Anthropic, Premium, true, None, Some(200_000), Some(64_000), Surf)),
    retired(m("claude-3-5-sonnet-latest", "Claude 3.5 Sonnet", Anthropic, Premium, true, None, Some(200_000), Some(8_192), Surf)),
    retired(m("claude-3-5-haiku-latest", "Claude 3.5 Haiku", Anthropic, Standard, true, None, Some(200_000), Some(8_192), Surf)),
    // --- Extra: modelos actuales que no están en Surf ---
    m("claude-fable-5-2", "Claude Fable 5.2", Anthropic, Premium, true, None, M1, Some(128_000), Extra),
    m("claude-opus-5", "Claude Opus 5", Anthropic, Premium, true, None, M1, Some(128_000), Extra),
    m("claude-sonnet-5", "Claude Sonnet 5", Anthropic, Premium, true, None, M1, Some(128_000), Extra),
    m("claude-haiku-4-5", "Claude Haiku 4.5", Anthropic, Standard, true, None, Some(200_000), Some(64_000), Extra),
    m("gpt-5", "GPT-5", OpenAi, Premium, true, None, Some(400_000), Some(128_000), Extra),
    m("gpt-5-mini", "GPT-5 Mini", OpenAi, Standard, true, None, Some(400_000), Some(128_000), Extra),
    m("gpt-5-nano", "GPT-5 Nano", OpenAi, Standard, true, None, Some(400_000), Some(128_000), Extra),
    m("gpt-4.1-nano", "GPT-4.1 Nano", OpenAi, Standard, true, None, Some(1_047_576), Some(32_768), Extra),
    m("o3", "o3", OpenAi, Premium, true, None, Some(200_000), Some(100_000), Extra),
    m("o4-mini", "o4 Mini", OpenAi, Standard, true, None, Some(200_000), Some(100_000), Extra),
];

/// Busca un modelo del catálogo por id.
pub fn find(id: &str) -> Option<&'static ModelInfo> {
    CATALOG.iter().find(|m| m.id == id)
}

/// Los modelos que enseña el Surf parcheado en Ajustes → IA, en su orden.
pub fn surf_models() -> impl Iterator<Item = &'static ModelInfo> {
    CATALOG.iter().filter(|m| m.origin != Origin::Extra && !m.retired)
}

/// Modelos no retirados de un proveedor (Surf primero, extra después).
pub fn models_for(provider: Provider) -> impl Iterator<Item = &'static ModelInfo> {
    CATALOG.iter().filter(move |m| m.provider == provider && !m.retired)
}

/// Deduce el proveedor a partir del id (misma regla que `80-browse-for-me.js`).
pub fn infer_provider(id: &str) -> Option<Provider> {
    let id = id.to_ascii_lowercase();
    if id.starts_with("claude") {
        Some(Provider::Anthropic)
    } else if id.starts_with("gemini") {
        Some(Provider::Google)
    } else if id.starts_with("gpt") || id.starts_with("chatgpt") || is_o_series(&id) {
        Some(Provider::OpenAi)
    } else {
        None
    }
}

fn is_o_series(id_lower: &str) -> bool {
    let b = id_lower.as_bytes();
    b.len() >= 2 && b[0] == b'o' && b[1].is_ascii_digit()
}

/// Etiqueta legible para un id que no está en el catálogo (`claude-opus-6-1` → «Claude Opus 6.1»,
/// `gpt-7-vega` → «GPT-7 Vega»).
pub fn pretty_label(id: &str) -> String {
    if let Some(m) = find(id) {
        return m.label.to_string();
    }
    let lower = id.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("claude-") {
        let parts: Vec<&str> = rest.split('-').collect();
        if parts.len() >= 2 && parts[0].chars().all(|c| c.is_ascii_alphabetic()) && parts[1].chars().all(|c| c.is_ascii_digit()) {
            let mut name = String::from("Claude ");
            let mut cs = parts[0].chars();
            if let Some(f) = cs.next() {
                name.push(f.to_ascii_uppercase());
                name.push_str(cs.as_str());
            }
            name.push(' ');
            name.push_str(parts[1]);
            if let Some(minor) = parts.get(2).filter(|p| !p.is_empty() && p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit())) {
                name.push('.');
                name.push_str(minor);
            }
            return name;
        }
    }
    if lower.starts_with("gpt-") {
        let mut out = String::from("GPT-");
        let mut upper_next = false;
        for c in id[4..].chars() {
            if c == '-' {
                out.push(' ');
                upper_next = true;
            } else if upper_next {
                out.push(c.to_ascii_uppercase());
                upper_next = false;
            } else {
                out.push(c);
            }
        }
        return out;
    }
    id.to_string()
}

/// GPT-5 y posteriores y la serie «o» rechazan `max_tokens` y exigen `max_completion_tokens`
/// (misma expresión que el proxy: `/^(gpt-[5-9]|o\d)/i`).
pub fn uses_max_completion_tokens(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    if is_o_series(&id) {
        return true;
    }
    id.strip_prefix("gpt-").and_then(|r| r.bytes().next()).is_some_and(|b| (b'5'..=b'9').contains(&b))
}

/// Modelos de Anthropic a los que se ofrece el respaldo en servidor ante un rechazo
/// (`fallbacks: "default"`, beta `server-side-fallback-2026-07-01`). Haiku no lo tiene.
pub fn anthropic_refusal_fallback(id: &str) -> bool {
    matches!(id, "claude-fable-5-2" | "claude-fable-5-1" | "claude-opus-5-5" | "claude-opus-5" | "claude-sonnet-5-5")
}

/// Qué admite un modelo en cuanto a razonamiento y muestreo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReasoningCaps {
    /// Niveles de esfuerzo que acepta (vacío: no se manda ninguno).
    pub efforts: &'static [Effort],
    /// Anthropic: acepta `thinking: {type: "adaptive"}` (y por tanto el resumen del razonamiento).
    pub adaptive_thinking: bool,
    /// Acepta `temperature` distinta de la de por defecto (los modelos que razonan no).
    pub sampling: bool,
}

const E_ALL: &[Effort] = &[Effort::Minimal, Effort::Low, Effort::Medium, Effort::High, Effort::XHigh, Effort::Max];
const E_CLAUDE: &[Effort] = &[Effort::Low, Effort::Medium, Effort::High, Effort::XHigh, Effort::Max];
const E_CLAUDE_46: &[Effort] = &[Effort::Low, Effort::Medium, Effort::High, Effort::Max];
const E_LMH: &[Effort] = &[Effort::Low, Effort::Medium, Effort::High];
const E_GPT5: &[Effort] = &[Effort::Minimal, Effort::Low, Effort::Medium, Effort::High];
const E_GPT5_NEW: &[Effort] = &[Effort::Minimal, Effort::Low, Effort::Medium, Effort::High, Effort::XHigh];

/// Familia y versión de un id de Claude: `claude-opus-5-5` → («opus», 5, 5); `claude-3-5-haiku-latest`
/// → («haiku», 3, 5).
fn claude_version(id: &str) -> Option<(&str, u32, u32)> {
    let rest = id.strip_prefix("claude-")?;
    let parts: Vec<&str> = rest.split('-').collect();
    let num = |s: &&str| s.parse::<u32>().ok();
    if let Some(major) = parts.first().and_then(num) {
        // Esquema antiguo: claude-3-5-sonnet-latest / claude-3-opus-...
        let (minor, family) = match parts.get(1).and_then(num) {
            Some(m) if m < 10 => (m, parts.get(2).copied().unwrap_or("")),
            _ => (0, parts.get(1).copied().unwrap_or("")),
        };
        return Some((family, major, minor));
    }
    let family = parts.first()?;
    let major = parts.get(1).and_then(num)?;
    // La parte menor es de 1-2 cifras; una fecha (20250514) no lo es.
    let minor = parts.get(2).filter(|p| p.len() <= 2).and_then(num).unwrap_or(0);
    Some((family, major, minor))
}

/// Capacidades de razonamiento según el id (vale también para ids que no están en el catálogo).
pub fn reasoning_caps(provider: Provider, id: &str) -> ReasoningCaps {
    let lower = id.to_ascii_lowercase();
    let none = ReasoningCaps { efforts: &[], adaptive_thinking: false, sampling: true };
    match provider {
        Provider::Anthropic => {
            let Some((family, major, minor)) = claude_version(&lower) else { return none };
            let v = (major, minor);
            if v >= (4, 7) {
                ReasoningCaps { efforts: E_CLAUDE, adaptive_thinking: true, sampling: false }
            } else if v == (4, 6) {
                ReasoningCaps { efforts: E_CLAUDE_46, adaptive_thinking: true, sampling: false }
            } else if v == (4, 5) && family == "opus" {
                ReasoningCaps { efforts: E_LMH, adaptive_thinking: false, sampling: false }
            } else {
                // Haiku 4.5 y anteriores: solo `budget_tokens`, que no usamos.
                ReasoningCaps { efforts: &[], adaptive_thinking: false, sampling: false }
            }
        }
        Provider::OpenAi => {
            if is_o_series(&lower) {
                return ReasoningCaps { efforts: E_LMH, adaptive_thinking: false, sampling: false };
            }
            let Some(rest) = lower.strip_prefix("gpt-") else { return none };
            let major: u32 = rest.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0);
            if major >= 6 || (major == 5 && rest.as_bytes().get(1) == Some(&b'.')) {
                ReasoningCaps { efforts: E_GPT5_NEW, adaptive_thinking: false, sampling: false }
            } else if major == 5 && !rest.contains("chat") {
                ReasoningCaps { efforts: E_GPT5, adaptive_thinking: false, sampling: false }
            } else {
                none
            }
        }
        Provider::Google => {
            // Gemini 2.5 y posteriores razonan y aceptan `reasoning_effort` en modo compatible.
            let v: f32 = lower
                .strip_prefix("gemini-")
                .and_then(|r| r.split('-').next())
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            if v >= 2.5 {
                ReasoningCaps { efforts: E_LMH, adaptive_thinking: false, sampling: true }
            } else {
                none
            }
        }
        // Servidor propio: se manda lo que pida el usuario.
        Provider::Custom => ReasoningCaps { efforts: E_ALL, adaptive_thinking: false, sampling: true },
    }
}

impl ReasoningCaps {
    /// El nivel más cercano que admite el modelo (`None` si no admite ninguno).
    pub fn clamp(&self, wanted: Effort) -> Option<Effort> {
        if self.efforts.contains(&wanted) {
            return Some(wanted);
        }
        let below = self.efforts.iter().rev().find(|e| **e < wanted).copied();
        let above = self.efforts.iter().find(|e| **e > wanted).copied();
        // Hacia abajo salvo que no haya nada por debajo (p. ej. `Minimal` en Claude → `Low`).
        below.or(above)
    }
}

/// Tareas de Surf y el nivel de modelo que pide cada una.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    /// Chat (barra lateral o nota): el modelo elegido, sea del nivel que sea.
    Chat,
    /// Crear un «Surflet» (app en HTML).
    CreateApp,
    /// Título automático del chat.
    Title,
    /// Decidir si hace falta captura de pantalla o crear una app.
    ChatMode,
    /// Sugerencias de prompts para una página o una nota.
    PromptSuggestions,
    /// Limpiar el nombre de un archivo guardado.
    FilenameCleanup,
    /// Resumir, explicar, traducir o corregir una selección.
    InlineTransform,
}

impl Task {
    /// Nivel que pide Surf (`tier:` en cada llamada a `createChatCompletion`).
    pub fn tier(self) -> Tier {
        match self {
            Task::Chat | Task::CreateApp | Task::InlineTransform => Tier::Premium,
            Task::Title | Task::ChatMode | Task::PromptSuggestions | Task::FilenameCleanup => Tier::Standard,
        }
    }
}

/// Modelo para un nivel, con la regla de Surf (`getMatchingModel`): si el elegido ya es de ese nivel,
/// el elegido; si se pide «standard» y el elegido es «premium», el primer «standard» del mismo
/// proveedor en `available`; en cualquier otro caso, el elegido.
pub fn model_for_tier<'a>(selected: &'a ModelInfo, tier: Tier, available: &'a [ModelInfo]) -> &'a ModelInfo {
    if selected.tier == tier {
        return selected;
    }
    if tier == Tier::Standard && selected.tier == Tier::Premium {
        if let Some(found) =
            available.iter().find(|m| m.provider == selected.provider && m.tier == Tier::Standard && !m.retired)
        {
            return found;
        }
    }
    selected
}

/// Atajo de [`model_for_tier`] sobre el catálogo de Surf (sin los extra).
pub fn model_for_task(selected_id: &str, task: Task) -> Option<&'static ModelInfo> {
    let selected = find(selected_id)?;
    let tier = task.tier();
    if selected.tier == tier {
        return Some(selected);
    }
    if tier == Tier::Standard && selected.tier == Tier::Premium {
        if let Some(found) = surf_models().find(|m| m.provider == selected.provider && m.tier == Tier::Standard) {
            return Some(found);
        }
    }
    Some(selected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_matches_patched_surf() {
        let ids: Vec<&str> = surf_models().map(|m| m.id).collect();
        assert_eq!(
            ids,
            [
                "claude-opus-5-5", "claude-fable-5-1", "claude-sonnet-5-5", "claude-haiku-5-5", "gpt-6-astra",
                "gpt-6.1-sol", "gpt-5.5", "gpt-4.1", "gpt-4.1-mini", "gpt-6-luna", "gpt-5.4-nano", "gpt-4o",
                "gpt-4o-mini", "o3-mini", "gemini-2.0-flash"
            ]
        );
        let nano = find("gpt-5.4-nano").expect("nano");
        assert_eq!((nano.label, nano.tier, nano.surf_max_tokens, nano.vision), ("GPT-5.4 nano", Tier::Standard, Some(16_000), true));
        assert!(!find("o3-mini").expect("o3-mini").vision);
        // Sin ids repetidos.
        for (i, a) in CATALOG.iter().enumerate() {
            assert!(CATALOG[i + 1..].iter().all(|b| b.id != a.id), "repetido {}", a.id);
        }
    }

    #[test]
    fn tier_rules() {
        assert_eq!(model_for_task("gpt-6-astra", Task::Title).map(|m| m.id), Some("gpt-4.1-mini"));
        assert_eq!(model_for_task("claude-opus-5-5", Task::ChatMode).map(|m| m.id), Some("claude-haiku-5-5"));
        // Un «standard» elegido sirve para todo.
        assert_eq!(model_for_task("gpt-5.4-nano", Task::Chat).map(|m| m.id), Some("gpt-5.4-nano"));
        assert_eq!(model_for_task("gpt-5.4-nano", Task::Title).map(|m| m.id), Some("gpt-5.4-nano"));
        assert_eq!(model_for_task("no-existe", Task::Chat), None);
    }

    #[test]
    fn id_rules() {
        for id in ["gpt-5", "gpt-5.4-nano", "GPT-6-astra", "o3-mini", "o1", "gpt-9x"] {
            assert!(uses_max_completion_tokens(id), "{id}");
        }
        for id in ["gpt-4.1", "gpt-4o", "gpt-35", "ollama", "o", "omni", "claude-opus-5-5"] {
            assert!(!uses_max_completion_tokens(id), "{id}");
        }
        assert_eq!(infer_provider("claude-opus-9"), Some(Provider::Anthropic));
        assert_eq!(infer_provider("o4-mini"), Some(Provider::OpenAi));
        assert_eq!(infer_provider("llama3"), None);
        assert_eq!(pretty_label("claude-opus-6-1"), "Claude Opus 6.1");
        assert_eq!(pretty_label("gpt-7-vega"), "GPT-7 Vega");
        assert_eq!(pretty_label("gpt-5.4-nano"), "GPT-5.4 nano");
        assert_eq!(find("gpt-4.1").expect("gpt-4.1").context_budget(), 128_000);
        assert_eq!(find("gpt-4o").expect("gpt-4o").context_budget(), 111_616);
        assert_eq!(find("claude-opus-5-5").expect("opus").context_budget(), 32_000);
    }

    #[test]
    fn reasoning_capabilities() {
        let c = reasoning_caps(Provider::Anthropic, "claude-opus-5-5");
        assert!(c.adaptive_thinking && !c.sampling);
        assert_eq!(c.clamp(Effort::Minimal), Some(Effort::Low));
        assert_eq!(c.clamp(Effort::Max), Some(Effort::Max));
        assert_eq!(reasoning_caps(Provider::Anthropic, "claude-sonnet-4-6").clamp(Effort::XHigh), Some(Effort::High));
        assert!(reasoning_caps(Provider::Anthropic, "claude-haiku-4-5").efforts.is_empty());
        assert!(reasoning_caps(Provider::Anthropic, "claude-3-7-sonnet-latest").efforts.is_empty());
        assert!(reasoning_caps(Provider::Anthropic, "claude-sonnet-4-20250514").efforts.is_empty());
        assert!(reasoning_caps(Provider::Anthropic, "claude-opus-6").adaptive_thinking);
        let g = reasoning_caps(Provider::OpenAi, "gpt-5.4-nano");
        assert!(!g.sampling && g.efforts.contains(&Effort::XHigh));
        assert_eq!(reasoning_caps(Provider::OpenAi, "gpt-5-mini").clamp(Effort::Max), Some(Effort::High));
        assert!(reasoning_caps(Provider::OpenAi, "gpt-4.1").efforts.is_empty());
        assert!(reasoning_caps(Provider::OpenAi, "gpt-4.1").sampling);
        assert_eq!(reasoning_caps(Provider::OpenAi, "o3-mini").efforts.len(), 3);
        assert!(reasoning_caps(Provider::Google, "gemini-2.0-flash").efforts.is_empty());
        assert!(!reasoning_caps(Provider::Google, "gemini-2.5-pro").efforts.is_empty());
    }
}
