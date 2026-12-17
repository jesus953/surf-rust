//! Errores de la capa de IA, con mensaje para el usuario en español.

use std::fmt;
use std::time::Duration;

use crate::models::Provider;

/// Clase de error: decide el mensaje al usuario y si merece la pena reintentar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiErrorKind {
    /// No hay clave configurada para el proveedor.
    MissingKey,
    /// El proveedor rechaza la clave (401).
    BadKey,
    /// La clave no tiene permiso para ese modelo o esa región (403).
    PermissionDenied,
    /// Demasiadas peticiones (429): se puede reintentar más tarde.
    RateLimited,
    /// Sin saldo o límite de gasto alcanzado (402, `insufficient_quota`, tope mensual).
    QuotaExceeded,
    /// La conversación no cabe en la ventana de contexto del modelo.
    ContextTooLong,
    /// El modelo no existe o está retirado (404).
    ModelNotFound,
    /// La petición no pasa los filtros de contenido del proveedor.
    ContentFiltered,
    /// Petición mal formada (400) por otra causa.
    BadRequest,
    /// El proveedor está saturado (529/503).
    Overloaded,
    /// Error interno del proveedor (5xx).
    Server,
    /// No se pudo conectar o la conexión se cortó.
    Network,
    /// El servidor tardó demasiado en responder.
    Timeout,
    /// Cancelado por el usuario.
    Cancelled,
    /// La respuesta no tiene el formato esperado.
    Protocol,
    /// Configuración incorrecta (URL inválida, modelo vacío...).
    Config,
}

/// Error de una llamada a un modelo.
#[derive(Debug, Clone, PartialEq)]
pub struct AiError {
    pub kind: AiErrorKind,
    pub provider: Option<Provider>,
    /// Código HTTP, si el error viene de una respuesta.
    pub status: Option<u16>,
    /// Detalle técnico (mensaje del proveedor, ya sin claves). Para el registro, no para el usuario.
    pub detail: String,
    /// Espera recomendada por el proveedor (`retry-after`).
    pub retry_after: Option<Duration>,
}

impl AiError {
    pub fn new(kind: AiErrorKind, detail: impl Into<String>) -> Self {
        Self { kind, provider: None, status: None, detail: detail.into(), retry_after: None }
    }

    pub(crate) fn with_provider(mut self, provider: Provider) -> Self {
        self.provider = Some(provider);
        self
    }


    pub fn cancelled() -> Self {
        Self::new(AiErrorKind::Cancelled, "cancelado")
    }

    pub fn is_cancelled(&self) -> bool {
        self.kind == AiErrorKind::Cancelled
    }

    /// `true` si tiene sentido reintentar la misma petición más tarde sin cambiar nada.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self.kind,
            AiErrorKind::RateLimited
                | AiErrorKind::Overloaded
                | AiErrorKind::Server
                | AiErrorKind::Network
                | AiErrorKind::Timeout
        )
    }

    fn provider_name(&self) -> &'static str {
        match self.provider {
            Some(Provider::OpenAi) => "OpenAI",
            Some(Provider::Anthropic) => "Anthropic",
            Some(Provider::Google) => "Google",
            Some(Provider::Custom) => "el servidor del modelo",
            None => "el proveedor de IA",
        }
    }

    /// Mensaje para enseñar al usuario (español, sin jerga ni datos sensibles).
    pub fn user_message(&self) -> String {
        let p = self.provider_name();
        match self.kind {
            AiErrorKind::MissingKey => {
                format!("Falta la clave de API de {p}. Añádela en Ajustes → IA.")
            }
            AiErrorKind::BadKey => {
                format!("{} no acepta la clave de API. Revísala en Ajustes → IA.", capitalize(p))
            }
            AiErrorKind::PermissionDenied => {
                format!("La clave de {p} no tiene permiso para usar este modelo.")
            }
            AiErrorKind::RateLimited => match self.retry_after {
                Some(d) if d.as_secs() > 0 => format!(
                    "Demasiadas peticiones a {p}. Vuelve a intentarlo dentro de {} s.",
                    d.as_secs()
                ),
                _ => format!("Demasiadas peticiones a {p}. Vuelve a intentarlo dentro de un momento."),
            },
            AiErrorKind::QuotaExceeded => {
                format!("La cuenta de {p} se ha quedado sin saldo o ha llegado a su límite de gasto.")
            }
            AiErrorKind::ContextTooLong => {
                "El contenido es demasiado largo para este modelo. Quita elementos del contexto o haz una pregunta más concreta.".to_string()
            }
            AiErrorKind::ModelNotFound => {
                format!("El modelo elegido no está disponible en {p}. Elige otro en Ajustes → IA.")
            }
            AiErrorKind::ContentFiltered => {
                "La consulta no ha pasado los filtros de contenido del proveedor. Prueba a formularla de otra manera.".to_string()
            }
            AiErrorKind::BadRequest => format!("{} ha rechazado la petición.", capitalize(p)),
            AiErrorKind::Overloaded => {
                format!("{} está saturado ahora mismo. Vuelve a intentarlo dentro de un momento.", capitalize(p))
            }
            AiErrorKind::Server => {
                format!("{} ha tenido un error interno. Vuelve a intentarlo dentro de un momento.", capitalize(p))
            }
            AiErrorKind::Network => {
                format!("No se ha podido conectar con {p}. Comprueba la conexión a internet.")
            }
            AiErrorKind::Timeout => format!("{} ha tardado demasiado en responder.", capitalize(p)),
            AiErrorKind::Cancelled => "Respuesta cancelada.".to_string(),
            AiErrorKind::Protocol => format!("La respuesta de {p} no se ha podido interpretar."),
            AiErrorKind::Config => "La configuración del modelo no es válida. Revísala en Ajustes → IA.".to_string(),
        }
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.user_message())?;
        if !self.detail.is_empty() {
            match self.status {
                Some(s) => write!(f, " [{s}: {}]", self.detail),
                None => write!(f, " [{}]", self.detail),
            }
        } else {
            Ok(())
        }
    }
}

impl std::error::Error for AiError {}

/// Quita de un texto cualquier clave: la propia de la petición y todo lo que parezca una (`sk-...`).
/// Los proveedores a veces devuelven parte de la clave en el mensaje de error.
pub(crate) fn redact(text: &str, key: &str) -> String {
    let mut out = if key.len() >= 6 { text.replace(key, "[clave]") } else { text.to_string() };
    for prefix in ["sk-", "AIza"] {
        let mut from = 0;
        while let Some(pos) = out[from..].find(prefix) {
            let start = from + pos;
            // Solo al principio de palabra: «task-management-...» no es una clave.
            let boundary = out[..start].chars().next_back().is_none_or(|c| !c.is_ascii_alphanumeric());
            if !boundary {
                from = start + prefix.len();
                continue;
            }
            let end = out[start..]
                .char_indices()
                .find(|(_, c)| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '*' | '.')))
                .map(|(i, _)| start + i)
                .unwrap_or(out.len());
            if end - start >= 12 {
                out.replace_range(start..end, "[clave]");
                from = start + "[clave]".len();
            } else {
                from = end.max(start + prefix.len());
            }
            if from >= out.len() {
                break;
            }
        }
    }
    out
}

/// Interpreta una respuesta de error HTTP de cualquier proveedor.
///
/// Formatos: OpenAI y compatibles `{"error":{"message","type","code"}}`; Anthropic
/// `{"type":"error","error":{"type","message"}}`; servidores locales a veces `{"error":"texto"}` o texto
/// plano. `key` sirve para borrar la clave si el proveedor la repite en el mensaje.
pub(crate) fn from_http(
    provider: Provider,
    status: u16,
    retry_after: Option<Duration>,
    body: &str,
    key: &str,
) -> AiError {
    let (etype, code, message) = parse_error_body(body);
    let mut e = classify(status, &etype, &code, &message);
    e.provider = Some(provider);
    e.status = Some(status);
    let mut detail = String::new();
    for part in [&etype, &code] {
        if !part.is_empty() && !detail.contains(part.as_str()) {
            if !detail.is_empty() {
                detail.push_str(", ");
            }
            detail.push_str(part);
        }
    }
    if !message.is_empty() {
        if !detail.is_empty() {
            detail.push_str(": ");
        }
        detail.push_str(&message);
    }
    e.detail = truncate(&redact(&detail, key), 400);
    e.retry_after = retry_after;
    e
}

/// Error que llega dentro del stream (`event: error` de Anthropic, `data: {"error":…}` de OpenAI).
pub(crate) fn from_stream_error(provider: Provider, value: &serde_json::Value, key: &str) -> AiError {
    let body = value.to_string();
    let (etype, code, message) = parse_error_body(&body);
    // Sin código HTTP: se deduce del tipo.
    let status = match etype.as_str() {
        "overloaded_error" => 529,
        "rate_limit_error" => 429,
        "api_error" | "server_error" => 500,
        "authentication_error" => 401,
        "permission_error" => 403,
        "not_found_error" => 404,
        "billing_error" => 402,
        _ => 0,
    };
    let mut e = classify(status, &etype, &code, &message);
    e.provider = Some(provider);
    e.detail = truncate(&redact(&format!("{etype}: {message}"), key), 400);
    if status == 0 && e.kind == AiErrorKind::BadRequest {
        e.kind = AiErrorKind::Server;
    }
    e
}

fn parse_error_body(body: &str) -> (String, String, String) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return (String::new(), String::new(), truncate(body.trim(), 300));
    };
    let err = v.get("error").unwrap_or(&v);
    if let Some(s) = err.as_str() {
        return (String::new(), String::new(), s.to_string());
    }
    let s = |k: &str| match err.get(k) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    let mut message = s("message");
    if message.is_empty() {
        message = v.get("message").and_then(|m| m.as_str()).unwrap_or("").to_string();
    }
    (s("type"), s("code"), message)
}

fn classify(status: u16, etype: &str, code: &str, message: &str) -> AiError {
    let msg = message.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| msg.contains(n) || code == *n || etype == *n);
    let context = has(&[
        "context_length_exceeded",
        "prompt is too long",
        "maximum context length",
        "context length",
        "context window",
        "too many tokens",
        "request_too_large",
        "string_above_max_length",
        "exceed_context_size_error",
    ]);
    let quota = has(&["insufficient_quota", "billing_error", "credit balance", "exceeded your current quota", "spend limit"]);
    let model_missing = has(&["model_not_found", "not_found_error"])
        || (msg.contains("model") && (msg.contains("does not exist") || msg.contains("not found") || msg.contains("no such model")));
    let filtered = has(&["content_filter", "content_policy_violation", "invalid_prompt"]) && !context;
    let kind = match status {
        401 => AiErrorKind::BadKey,
        402 => AiErrorKind::QuotaExceeded,
        403 if quota => AiErrorKind::QuotaExceeded,
        403 => AiErrorKind::PermissionDenied,
        404 => AiErrorKind::ModelNotFound,
        408 | 504 => AiErrorKind::Timeout,
        413 => AiErrorKind::ContextTooLong,
        429 if quota => AiErrorKind::QuotaExceeded,
        429 => AiErrorKind::RateLimited,
        503 | 529 => AiErrorKind::Overloaded,
        500..=599 if etype == "overloaded_error" => AiErrorKind::Overloaded,
        500..=599 => AiErrorKind::Server,
        _ if etype == "authentication_error" || code == "invalid_api_key" => AiErrorKind::BadKey,
        _ if context => AiErrorKind::ContextTooLong,
        _ if quota => AiErrorKind::QuotaExceeded,
        _ if model_missing => AiErrorKind::ModelNotFound,
        _ if filtered => AiErrorKind::ContentFiltered,
        _ if etype == "rate_limit_error" => AiErrorKind::RateLimited,
        _ if etype == "overloaded_error" => AiErrorKind::Overloaded,
        _ if etype == "permission_error" => AiErrorKind::PermissionDenied,
        _ => AiErrorKind::BadRequest,
    };
    AiError::new(kind, "")
}

pub(crate) fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_removes_keys() {
        let key = "sk-test-FAKE-0123456789abcdef";
        let msg = format!("Incorrect API key provided: {key}. You can find your key at ...");
        let r = redact(&msg, key);
        assert!(!r.contains("FAKE"));
        // Claves parcialmente enmascaradas por el proveedor.
        let r2 = redact("Incorrect API key provided: sk-proj-********************abcd.", "otra");
        assert!(!r2.contains("abcd"), "{r2}");
        // Texto normal intacto.
        assert_eq!(redact("task-list sk-1", "x"), "task-list sk-1");
        assert_eq!(redact("task-management-systems-overview", "x"), "task-management-systems-overview");
    }

    #[test]
    fn messages_are_spanish_and_have_no_detail() {
        let mut e = AiError::new(AiErrorKind::RateLimited, "rate_limit_error").with_provider(Provider::Anthropic);
        e.retry_after = Some(Duration::from_secs(12));
        assert_eq!(e.user_message(), "Demasiadas peticiones a Anthropic. Vuelve a intentarlo dentro de 12 s.");
        assert!(e.is_retryable());
        let e = AiError::new(AiErrorKind::BadKey, "x").with_provider(Provider::OpenAi);
        assert_eq!(e.user_message(), "OpenAI no acepta la clave de API. Revísala en Ajustes → IA.");
        assert!(!e.is_retryable());
    }

    #[test]
    fn classifies_provider_errors() {
        let key = "sk-test-FAKE-abcdefghijklmnop";
        let e = from_http(Provider::OpenAi, 429, None, r#"{"error":{"message":"You exceeded your current quota","type":"insufficient_quota","code":"insufficient_quota"}}"#, key);
        assert_eq!(e.kind, AiErrorKind::QuotaExceeded);
        let e = from_http(Provider::OpenAi, 400, None, r#"{"error":{"message":"This model's maximum context length is 128000 tokens","type":"invalid_request_error","code":"context_length_exceeded"}}"#, key);
        assert_eq!(e.kind, AiErrorKind::ContextTooLong);
        let e = from_http(Provider::Anthropic, 400, None, r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 1200000 tokens > 1000000 maximum"}}"#, key);
        assert_eq!(e.kind, AiErrorKind::ContextTooLong);
        let e = from_http(Provider::Anthropic, 404, None, r#"{"type":"error","error":{"type":"not_found_error","message":"model: claude-x"}}"#, key);
        assert_eq!(e.kind, AiErrorKind::ModelNotFound);
        let e = from_http(Provider::Anthropic, 529, None, r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#, key);
        assert_eq!(e.kind, AiErrorKind::Overloaded);
        let e = from_http(Provider::OpenAi, 401, None, &format!(r#"{{"error":{{"message":"Incorrect API key provided: {key}","code":"invalid_api_key"}}}}"#), key);
        assert_eq!(e.kind, AiErrorKind::BadKey);
        assert!(!e.detail.contains("FAKE") && !e.to_string().contains("FAKE"), "{e}");
        let e = from_http(Provider::Custom, 400, None, "plain text error", key);
        assert_eq!((e.kind, e.detail.as_str()), (AiErrorKind::BadRequest, "plain text error"));
    }
}
