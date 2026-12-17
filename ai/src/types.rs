//! Tipos comunes: mensajes, petición, eventos del stream y resultado.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::AiError;
use crate::models::Provider;
use crate::secret::ApiKey;

/// Quién habla. Surf solo guarda `user` y `assistant`; `system` va aparte en la petición.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

/// Imagen de entrada (visión).
#[derive(Clone, PartialEq)]
pub enum ImageData {
    /// Bytes en base64 con su tipo MIME (`image/png`, `image/jpeg`, `image/webp`, `image/gif`).
    Base64 { media_type: String, data: String },
    /// URL `https://` pública (el proveedor la descarga).
    Url(String),
}

impl ImageData {
    /// Codifica bytes en base64.
    pub fn from_bytes(media_type: &str, bytes: &[u8]) -> Self {
        use base64::Engine;
        ImageData::Base64 {
            media_type: media_type.to_string(),
            data: base64::engine::general_purpose::STANDARD.encode(bytes),
        }
    }

    /// Acepta lo que guarda Surf en `inline_images`: una URL `data:image/...;base64,...` o una URL http(s).
    pub fn from_url(url: &str) -> Option<Self> {
        if let Some(rest) = url.strip_prefix("data:") {
            let (meta, data) = rest.split_once(',')?;
            let media_type = meta.strip_suffix(";base64")?;
            if media_type.is_empty() || data.is_empty() {
                return None;
            }
            return Some(ImageData::Base64 { media_type: media_type.to_ascii_lowercase(), data: data.to_string() });
        }
        let lower = url.to_ascii_lowercase();
        (lower.starts_with("https://") || lower.starts_with("http://")).then(|| ImageData::Url(url.to_string()))
    }

    /// La forma que espera OpenAI: `data:<mime>;base64,<datos>` o la URL tal cual.
    pub fn to_url(&self) -> String {
        match self {
            ImageData::Base64 { media_type, data } => format!("data:{media_type};base64,{data}"),
            ImageData::Url(u) => u.clone(),
        }
    }
}

impl fmt::Debug for ImageData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageData::Base64 { media_type, data } => write!(f, "Base64({media_type}, {} caracteres)", data.len()),
            ImageData::Url(_) => write!(f, "Url(…)"),
        }
    }
}

/// Parte de un mensaje.
#[derive(Debug, Clone, PartialEq)]
pub enum ContentPart {
    Text(String),
    Image(ImageData),
}

/// Mensaje de la conversación. `truncatable` e `is_context` son las mismas marcas que guarda Surf en
/// `ai_session_messages`: los documentos de contexto son `user` + `truncatable` + `is_context`.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub role: Role,
    pub content: Vec<ContentPart>,
    /// Se puede recortar o quitar si la conversación no cabe.
    pub truncatable: bool,
    /// Es un documento de contexto (no un turno del usuario).
    pub is_context: bool,
}

impl Message {
    pub fn text(role: Role, text: impl Into<String>) -> Self {
        Self { role, content: vec![ContentPart::Text(text.into())], truncatable: false, is_context: false }
    }
    pub fn system(text: impl Into<String>) -> Self {
        Self::text(Role::System, text)
    }
    pub fn user(text: impl Into<String>) -> Self {
        Self::text(Role::User, text)
    }
    pub fn assistant(text: impl Into<String>) -> Self {
        Self::text(Role::Assistant, text)
    }
    /// Documento de contexto: `user`, recortable.
    pub fn context(text: impl Into<String>) -> Self {
        Self { role: Role::User, content: vec![ContentPart::Text(text.into())], truncatable: true, is_context: true }
    }
    /// Imagen suelta en un mensaje `user` (así las manda Surf: una por mensaje).
    pub fn image(image: ImageData) -> Self {
        Self { role: Role::User, content: vec![ContentPart::Image(image)], truncatable: false, is_context: true }
    }

    /// Todo el texto del mensaje (sin imágenes).
    pub fn text_content(&self) -> String {
        let mut out = String::new();
        for p in &self.content {
            if let ContentPart::Text(t) = p {
                out.push_str(t);
            }
        }
        out
    }

    pub fn has_image(&self) -> bool {
        self.content.iter().any(|p| matches!(p, ContentPart::Image(_)))
    }

    /// Reconstruye un mensaje guardado por Surf (`ai_session_messages`: `role`, `content`,
    /// `msg_type` `text`/`image`, `truncatable`, `is_context`). `None` si el rol no es conocido o la
    /// imagen no se puede leer.
    pub fn from_stored(role: &str, content: &str, msg_type: &str, truncatable: bool, is_context: bool) -> Option<Self> {
        let role = match role {
            "user" => Role::User,
            "assistant" => Role::Assistant,
            "system" => Role::System,
            _ => return None,
        };
        let part = if msg_type == "image" {
            ContentPart::Image(ImageData::from_url(content)?)
        } else {
            ContentPart::Text(content.to_string())
        };
        Some(Self { role, content: vec![part], truncatable, is_context })
    }
}

/// Formato de salida estructurada.
#[derive(Debug, Clone, PartialEq)]
pub enum ResponseFormat {
    /// «Devuelve un objeto JSON»: `response_format: {type: "json_object"}` en OpenAI; instrucción de
    /// sistema en Anthropic (igual que hacía nuestro proxy).
    JsonObject,
    /// JSON que cumple un esquema. Con `strict` se usa la salida estructurada nativa del proveedor
    /// (OpenAI `json_schema` estricto, Anthropic `output_config.format`); sin él, OpenAI recibe el
    /// esquema no estricto y Anthropic una instrucción de sistema con el esquema.
    JsonSchema { name: String, schema: serde_json::Value, strict: bool },
}

/// Esfuerzo de razonamiento (solo se envía si se pide y el modelo lo admite; si no, cada proveedor
/// usa su valor por defecto). OpenAI: `reasoning_effort`; Anthropic: `output_config.effort`
/// (`Minimal` se manda como `low`, que es su mínimo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Effort {
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Minimal => "minimal",
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::XHigh => "xhigh",
            Effort::Max => "max",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "minimal" | "none" => Effort::Minimal,
            "low" => Effort::Low,
            "medium" => Effort::Medium,
            "high" => Effort::High,
            "xhigh" => Effort::XHigh,
            "max" => Effort::Max,
            _ => return None,
        })
    }
}

/// Petición de chat independiente del proveedor.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    /// Id del modelo tal como lo espera el proveedor (`gpt-5.4-nano`, `claude-opus-5-5`, el nombre local...).
    pub model: String,
    pub messages: Vec<Message>,
    /// Máximo de tokens de salida. `None`: OpenAI/compatibles usan su valor por defecto; Anthropic, que
    /// lo exige, recibe [`crate::wire_anthropic::DEFAULT_MAX_TOKENS`] acotado al máximo del modelo.
    pub max_output_tokens: Option<u32>,
    /// Solo para OpenAI y compatibles. Anthropic (API `2026-10-21`) rechaza los parámetros de muestreo,
    /// así que ahí se ignora.
    pub temperature: Option<f32>,
    pub response_format: Option<ResponseFormat>,
    pub effort: Option<Effort>,
    /// Pedir el resumen del razonamiento cuando el proveedor lo da (Anthropic `display: summarized`;
    /// los servidores compatibles lo mandan solos en `reasoning_content`). Llega como
    /// [`StreamEvent::Reasoning`].
    pub show_reasoning: bool,
    /// Búsqueda web con la herramienta propia del proveedor (Anthropic `web_search`, OpenAI Responses
    /// `web_search`, Google `google_search`; compatibles: `web_search_options`). Ver
    /// [`crate::web::support`]. Las búsquedas llegan como [`StreamEvent::WebSearch`] y las fuentes como
    /// [`StreamEvent::WebSource`]; el texto trae `<citation>wN</citation>` donde el proveedor citó.
    pub web_search: bool,
}

impl ChatRequest {
    pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            messages,
            max_output_tokens: None,
            temperature: None,
            response_format: None,
            effort: None,
            show_reasoning: false,
            web_search: false,
        }
    }

    pub fn with_web_search(mut self, on: bool) -> Self {
        self.web_search = on;
        self
    }

    pub fn with_max_output_tokens(mut self, n: u32) -> Self {
        self.max_output_tokens = Some(n);
        self
    }

    pub fn with_effort(mut self, effort: Effort) -> Self {
        self.effort = Some(effort);
        self
    }

    pub fn with_response_format(mut self, f: ResponseFormat) -> Self {
        self.response_format = Some(f);
        self
    }

    /// Quita las imágenes (para modelos sin visión). Devuelve cuántas quitó; los mensajes que se
    /// quedan vacíos desaparecen.
    pub fn strip_images(&mut self) -> usize {
        let mut n = 0;
        for m in &mut self.messages {
            let before = m.content.len();
            m.content.retain(|p| !matches!(p, ContentPart::Image(_)));
            n += before - m.content.len();
        }
        self.messages.retain(|m| !m.content.is_empty());
        n
    }
}

/// Dónde y con qué clave se llama. `Debug` no enseña la clave.
#[derive(Clone, PartialEq)]
pub struct ProviderConfig {
    pub provider: Provider,
    pub api_key: ApiKey,
    /// URL base o completa. `None` = la oficial del proveedor. Para `Custom` es obligatoria:
    /// vale `http://127.0.0.1:8080`, `.../v1` o la ruta entera `.../v1/chat/completions`.
    pub base_url: Option<String>,
    /// Como en Surf (`skip_append_open_ai_suffix`): usar `base_url` tal cual, sin añadir
    /// `/v1/chat/completions`.
    pub skip_append_suffix: bool,
    /// Pedir el recuento de tokens en el stream (`stream_options.include_usage`). Algunos servidores
    /// locales antiguos no conocen el campo; por eso en `Custom` va apagado por defecto.
    pub include_usage: bool,
}

impl ProviderConfig {
    pub fn openai(api_key: impl Into<ApiKey>) -> Self {
        Self { provider: Provider::OpenAi, api_key: api_key.into(), base_url: None, skip_append_suffix: false, include_usage: true }
    }
    pub fn anthropic(api_key: impl Into<ApiKey>) -> Self {
        Self { provider: Provider::Anthropic, api_key: api_key.into(), base_url: None, skip_append_suffix: false, include_usage: true }
    }
    pub fn google(api_key: impl Into<ApiKey>) -> Self {
        Self { provider: Provider::Google, api_key: api_key.into(), base_url: None, skip_append_suffix: false, include_usage: true }
    }
    /// Servidor compatible con OpenAI (llama.cpp, Ollama, LM Studio, vLLM...). La clave puede ir vacía.
    pub fn custom(base_url: impl Into<String>, api_key: impl Into<ApiKey>) -> Self {
        Self {
            provider: Provider::Custom,
            api_key: api_key.into(),
            base_url: Some(base_url.into()),
            skip_append_suffix: false,
            include_usage: false,
        }
    }
    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }
}

impl fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderConfig")
            .field("provider", &self.provider)
            .field("api_key", &self.api_key)
            .field("base_url", &self.base_url)
            .field("skip_append_suffix", &self.skip_append_suffix)
            .field("include_usage", &self.include_usage)
            .finish()
    }
}

/// Por qué terminó la respuesta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StopReason {
    /// Final normal.
    EndTurn,
    /// Se alcanzó el máximo de tokens de salida: la respuesta está cortada.
    MaxTokens,
    /// El proveedor declinó o filtró la respuesta.
    Refusal,
    /// El modelo pidió una herramienta (no las usamos; se trata como final).
    ToolUse,
    /// El proveedor no dio motivo (o uno desconocido).
    #[default]
    Unknown,
}

/// Tokens consumidos, si el proveedor los informa.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Parte de la entrada servida desde caché (más barata).
    pub cached_input_tokens: u64,
    /// Parte de la salida gastada en razonamiento (OpenAI la detalla; Anthropic la incluye en la salida).
    pub reasoning_tokens: u64,
    /// `false` si el proveedor no mandó datos de uso.
    pub reported: bool,
}

/// Respuesta terminada.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Completion {
    /// Todo el texto (lo mismo que la suma de los `Delta`).
    pub text: String,
    /// Resumen del razonamiento, si el proveedor lo mandó (suma de los `Reasoning`).
    pub reasoning: String,
    pub stop_reason: StopReason,
    pub usage: Usage,
    /// Modelo que respondió según el proveedor (puede diferir del pedido: alias, respaldo por rechazo).
    pub model: String,
}

/// Eventos que llegan por el canal de [`crate::StreamHandle`].
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    /// El servidor aceptó la petición y empieza a responder.
    Started,
    /// Trozo de texto de la respuesta.
    Delta(String),
    /// Trozo del resumen del razonamiento (si se pidió `show_reasoning` o el servidor lo manda).
    Reasoning(String),
    /// El modelo está razonando sin enseñar el texto. Sirve para animar «Pensando…»; se manda una
    /// vez por bloque de razonamiento.
    Thinking,
    /// El proveedor hizo una búsqueda web con esta consulta (solo con `web_search`).
    WebSearch(String),
    /// Fuente web (resultado o cita) con su id `wN`; llega antes que el `<citation>wN</citation>` que la cite.
    WebSource(crate::web::WebSource),
    /// Final correcto. Último evento.
    Done(Completion),
    /// Final con error o cancelación. Último evento.
    Error(AiError),
}
