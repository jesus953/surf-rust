//! `surf-ai`: la capa de IA del clon de Surf 0.5.18 (sin interfaz).
//!
//! - [`client`]: chat en streaming contra OpenAI, Anthropic, Google (modo compatible con OpenAI) o
//!   cualquier servidor compatible con OpenAI (modelos locales). API bloqueante con hilo de fondo,
//!   canal de eventos y cancelación que cierra la conexión.
//! - [`models`]: catálogo (Surf, el parche del usuario y modelos actuales) y capacidades.
//! - [`prompts`]: los prompts literales de Surf y los constructores de mensajes de cada uso.
//! - [`context`]: documentos de contexto → mensajes en el formato de Surf, con presupuesto de tokens.
//! - [`citations`]: `<sources>`, `<answer>`, `<citation>`: lector incremental y JSON para la base.
//! - [`extract`]: JavaScript para sacar el texto de una página (Readability) y transcripciones de YouTube.
//! - [`keys`]: ajustes y claves de un `user.json` de Surf y copia propia cifrada con DPAPI.
//!
//! Regla de oro: las claves no se imprimen, no se registran y no salen en ningún `Debug` ni error.

pub mod citations;
pub mod client;
pub mod context;
pub mod error;
pub mod extract;
mod http;
pub mod keys;
pub mod models;
pub mod prompts;
pub mod secret;
mod sse;
pub mod time;
pub mod types;
mod wire;
mod wire_anthropic;
mod wire_openai;
pub mod web;
mod wire_gemini;
mod wire_responses;

pub use client::{CancelToken, ChatClient, ClientOptions, StreamHandle};
pub use error::{AiError, AiErrorKind};
pub use models::{ModelInfo, Provider, Tier};
pub use secret::ApiKey;
pub use types::{
    ChatRequest, Completion, ContentPart, Effort, ImageData, Message, ProviderConfig, ResponseFormat, Role, StopReason,
    StreamEvent, Usage,
};
pub use wire_anthropic::REFUSAL_NOTE;
