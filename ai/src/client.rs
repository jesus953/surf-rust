//! Cliente de chat en streaming.
//!
//! API bloqueante pensada para una interfaz inmediata (egui): [`ChatClient::stream`] lanza un hilo,
//! devuelve un [`StreamHandle`] y los eventos llegan por un canal que la interfaz vacía en cada
//! fotograma (`try_recv`/`drain`). Un aviso opcional (`notify`) permite pedir un repintado en cuanto
//! llega algo. Cancelar (o soltar el handle) cierra el socket: el proveedor deja de generar.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

pub use crate::http::CancelToken;
use crate::error::{self, AiError, AiErrorKind};
use crate::http::{self, Request, Timeouts, Url};
use crate::models::WireFormat;
use crate::sse::SseParser;
use crate::types::{ChatRequest, Completion, ProviderConfig, StopReason, StreamEvent, Usage};
use crate::wire::WireEvent;
use crate::{wire_anthropic, wire_gemini, wire_openai, wire_responses};

/// Ajustes del cliente.
#[derive(Debug, Clone)]
pub struct ClientOptions {
    pub connect_timeout: Duration,
    /// Máximo sin recibir datos. Los modelos que razonan pueden tardar minutos en el primer token.
    pub idle_timeout: Duration,
    /// Reintentos ante 429/5xx/sobrecarga/red **antes** de recibir nada (nunca a media respuesta).
    pub max_retries: u32,
    /// Espera máxima entre reintentos aunque el proveedor pida más (`retry-after`).
    pub max_retry_wait: Duration,
    /// Anthropic: pedir el respaldo en servidor ante rechazos en los modelos que lo admiten (como el
    /// proxy del parche).
    pub anthropic_refusal_fallback: bool,
    pub user_agent: String,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(15),
            idle_timeout: Duration::from_secs(300),
            max_retries: 2,
            max_retry_wait: Duration::from_secs(20),
            anthropic_refusal_fallback: true,
            user_agent: format!("surf-rust/{}", env!("CARGO_PKG_VERSION")),
        }
    }
}

/// Cliente. Barato de clonar; no guarda claves.
#[derive(Debug, Clone, Default)]
pub struct ChatClient {
    opts: Arc<ClientOptions>,
}

type Notify = Arc<dyn Fn() + Send + Sync>;

/// Respuesta en curso. Al soltarlo se cancela.
pub struct StreamHandle {
    rx: Receiver<StreamEvent>,
    cancel: CancelToken,
    thread: Option<JoinHandle<()>>,
    finished: bool,
}

impl ChatClient {
    pub fn new(opts: ClientOptions) -> Self {
        Self { opts: Arc::new(opts) }
    }

    pub fn options(&self) -> &ClientOptions {
        &self.opts
    }

    /// Empieza una respuesta en streaming en un hilo propio.
    pub fn stream(&self, cfg: ProviderConfig, req: ChatRequest) -> StreamHandle {
        self.spawn(cfg, req, None)
    }

    /// Como [`stream`](Self::stream), y además llama a `notify` (desde el hilo de fondo) tras cada
    /// evento: p. ej. `move || ctx.request_repaint()`.
    pub fn stream_with_notify(
        &self,
        cfg: ProviderConfig,
        req: ChatRequest,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> StreamHandle {
        self.spawn(cfg, req, Some(Arc::new(notify)))
    }

    /// Respuesta completa en el hilo actual (para tareas cortas: título, modo de chat...).
    pub fn complete(&self, cfg: &ProviderConfig, req: &ChatRequest) -> Result<Completion, AiError> {
        self.complete_with_cancel(cfg, req, &CancelToken::new())
    }

    pub fn complete_with_cancel(&self, cfg: &ProviderConfig, req: &ChatRequest, cancel: &CancelToken) -> Result<Completion, AiError> {
        run(&self.opts, cfg, req, cancel, &mut |_| {})
    }

    fn spawn(&self, cfg: ProviderConfig, req: ChatRequest, notify: Option<Notify>) -> StreamHandle {
        let (tx, rx) = mpsc::channel();
        let cancel = CancelToken::new();
        let opts = self.opts.clone();
        let c2 = cancel.clone();
        let thread = std::thread::Builder::new().name("surf-ai-stream".into()).spawn(move || {
            let send = |tx: &Sender<StreamEvent>, ev: StreamEvent| {
                let _ = tx.send(ev);
                if let Some(n) = &notify {
                    n();
                }
            };
            let result = run(&opts, &cfg, &req, &c2, &mut |ev| send(&tx, ev));
            match result {
                Ok(done) => send(&tx, StreamEvent::Done(done)),
                Err(e) => send(&tx, StreamEvent::Error(e)),
            }
        });
        let thread = match thread {
            Ok(t) => Some(t),
            Err(e) => {
                let (tx2, rx2) = mpsc::channel();
                let _ = tx2.send(StreamEvent::Error(AiError::new(AiErrorKind::Config, format!("no se pudo crear el hilo: {e}"))));
                return StreamHandle { rx: rx2, cancel, thread: None, finished: false };
            }
        };
        StreamHandle { rx, cancel, thread, finished: false }
    }
}

impl StreamHandle {
    /// Siguiente evento si ya hay uno.
    pub fn try_recv(&mut self) -> Option<StreamEvent> {
        let ev = self.rx.try_recv().ok();
        self.mark(&ev);
        ev
    }

    /// Espera un evento como mucho `timeout`.
    pub fn recv_timeout(&mut self, timeout: Duration) -> Option<StreamEvent> {
        let ev = self.rx.recv_timeout(timeout).ok();
        self.mark(&ev);
        ev
    }

    /// Todos los eventos que ya han llegado (lo normal en cada fotograma de la interfaz).
    pub fn drain(&mut self) -> Vec<StreamEvent> {
        let mut out = Vec::new();
        while let Some(ev) = self.try_recv() {
            out.push(ev);
        }
        out
    }

    /// Bloquea hasta el final y devuelve el resultado (los eventos intermedios se descartan).
    pub fn wait(mut self) -> Result<Completion, AiError> {
        loop {
            match self.rx.recv() {
                Ok(StreamEvent::Done(c)) => {
                    self.finished = true;
                    return Ok(c);
                }
                Ok(StreamEvent::Error(e)) => {
                    self.finished = true;
                    return Err(e);
                }
                Ok(_) => {}
                Err(_) => return Err(AiError::new(AiErrorKind::Protocol, "el hilo terminó sin respuesta")),
            }
        }
    }

    /// Cancela: cierra la conexión. Llegará un `Error` de tipo `Cancelled` (salvo que ya hubiera
    /// terminado).
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn cancel_token(&self) -> CancelToken {
        self.cancel.clone()
    }

    /// Ya llegó el evento final (`Done` o `Error`).
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    fn mark(&mut self, ev: &Option<StreamEvent>) {
        if matches!(ev, Some(StreamEvent::Done(_) | StreamEvent::Error(_))) {
            self.finished = true;
        }
    }
}

impl Drop for StreamHandle {
    fn drop(&mut self) {
        if !self.finished {
            self.cancel.cancel();
        }
        // No se espera al hilo: tras cerrar el socket termina solo.
        self.thread.take();
    }
}

impl std::fmt::Debug for StreamHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamHandle").field("finished", &self.finished).field("cancel", &self.cancel).finish()
    }
}

fn merge_usage(acc: &mut Usage, u: Usage) {
    let max = |a: &mut u64, b: u64| {
        if b > *a {
            *a = b
        }
    };
    max(&mut acc.input_tokens, u.input_tokens);
    max(&mut acc.output_tokens, u.output_tokens);
    max(&mut acc.cached_input_tokens, u.cached_input_tokens);
    max(&mut acc.reasoning_tokens, u.reasoning_tokens);
    acc.reported |= u.reported;
}

enum Parser {
    OpenAi(wire_openai::OpenAiStream),
    Anthropic(wire_anthropic::AnthropicStream),
    Responses(wire_responses::ResponsesStream),
    Gemini(wire_gemini::GeminiResponse),
}

/// Formato de la petición: el de cada proveedor y, con búsqueda web, el que tiene la herramienta.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Chat,
    Anthropic,
    Responses,
    Gemini,
}

/// Hace la petición con reintentos y va emitiendo eventos.
fn run(
    opts: &ClientOptions,
    cfg: &ProviderConfig,
    req: &ChatRequest,
    cancel: &CancelToken,
    emit: &mut dyn FnMut(StreamEvent),
) -> Result<Completion, AiError> {
    let provider = cfg.provider;
    let with_p = |e: AiError| if e.provider.is_none() { e.with_provider(provider) } else { e };
    if req.model.trim().is_empty() {
        return Err(with_p(AiError::new(AiErrorKind::Config, "falta el modelo")));
    }
    if cfg.api_key.is_empty() && cfg.provider != crate::models::Provider::Custom {
        return Err(with_p(AiError::new(AiErrorKind::MissingKey, "")));
    }
    let wire = provider.wire();
    let route = match (wire, req.web_search, provider) {
        (WireFormat::AnthropicMessages, _, _) => Route::Anthropic,
        (_, true, crate::models::Provider::OpenAi) => Route::Responses,
        (_, true, crate::models::Provider::Google) => Route::Gemini,
        _ => Route::Chat,
    };
    if req.web_search && crate::web::support(provider, &req.model) == crate::web::Support::Unsupported {
        return Err(with_p(AiError::new(AiErrorKind::BadRequest, "este modelo no tiene búsqueda web")));
    }
    let fallback = route == Route::Anthropic && wire_anthropic::uses_fallback(req, opts.anthropic_refusal_fallback);
    let (url, body, mut headers) = match route {
        Route::Chat => (wire_openai::endpoint(cfg).map_err(with_p)?, wire_openai::build_body(cfg, req), wire_openai::headers(cfg)),
        Route::Anthropic => (wire_anthropic::endpoint(cfg), wire_anthropic::build_body(req, fallback), wire_anthropic::headers(cfg, fallback)),
        Route::Responses => (wire_responses::endpoint(cfg), wire_responses::build_body(req), wire_openai::headers(cfg)),
        Route::Gemini => (wire_gemini::endpoint(cfg, &req.model), wire_gemini::build_body(req), wire_gemini::headers(cfg)),
    };
    headers.push(("User-Agent", opts.user_agent.clone()));
    let url = Url::parse(&url).map_err(with_p)?;
    let body = serde_json::to_vec(&body).map_err(|e| with_p(AiError::new(AiErrorKind::Config, e.to_string())))?;
    let timeouts = Timeouts { connect: opts.connect_timeout, idle: opts.idle_timeout };
    let key = cfg.api_key.expose();

    let mut attempt = 0;
    let mut resp = loop {
        let r = http::send(&Request { method: "POST", url: &url, headers: headers.clone(), body: &body }, timeouts, cancel);
        let err = match r {
            Ok(resp) if resp.status == 200 => break resp,
            Ok(mut resp) => {
                let retry_after = resp.retry_after();
                let raw = resp.read_all(256 * 1024).unwrap_or_default();
                error::from_http(provider, resp.status, retry_after, &String::from_utf8_lossy(&raw), key)
            }
            Err(e) => {
                let mut e = with_p(e);
                e.detail = error::redact(&e.detail, key);
                e
            }
        };
        if err.is_cancelled() || !err.is_retryable() || attempt >= opts.max_retries {
            return Err(err);
        }
        attempt += 1;
        let backoff = Duration::from_millis(800 * (1 << (attempt - 1)));
        let wait = err.retry_after.unwrap_or(backoff).min(opts.max_retry_wait);
        if !cancel.sleep(wait) {
            return Err(AiError::cancelled().with_provider(provider));
        }
    };

    emit(StreamEvent::Started);
    let mut parser = match route {
        Route::Chat => Parser::OpenAi(wire_openai::OpenAiStream::new(cfg, req.web_search)),
        Route::Anthropic => Parser::Anthropic(wire_anthropic::AnthropicStream::new(cfg)),
        Route::Responses => Parser::Responses(wire_responses::ResponsesStream::new(cfg)),
        Route::Gemini => Parser::Gemini(wire_gemini::GeminiResponse::new(cfg)),
    };
    let mut done = Completion { model: req.model.clone(), ..Completion::default() };
    let mut finished = false;
    let mut handle = |events: Vec<WireEvent>, done: &mut Completion, finished: &mut bool| -> Result<(), AiError> {
        for ev in events {
            match ev {
                WireEvent::Text(t) => {
                    done.text.push_str(&t);
                    emit(StreamEvent::Delta(t));
                }
                WireEvent::Reasoning(r) => {
                    done.reasoning.push_str(&r);
                    emit(StreamEvent::Reasoning(r));
                }
                WireEvent::Thinking => emit(StreamEvent::Thinking),
                WireEvent::Model(m) => done.model = m,
                WireEvent::Usage(u) => merge_usage(&mut done.usage, u),
                WireEvent::Stop(s) => done.stop_reason = s,
                WireEvent::Done => *finished = true,
                WireEvent::WebSearch(q) => emit(StreamEvent::WebSearch(q)),
                WireEvent::WebSource(s) => emit(StreamEvent::WebSource(s)),
                WireEvent::Error(e) => return Err(with_p(e)),
            }
        }
        Ok(())
    };

    let is_sse = resp.content_type().contains("text/event-stream");
    if !is_sse {
        let raw = resp.read_all(32 * 1024 * 1024).map_err(with_p)?;
        let text = String::from_utf8_lossy(&raw);
        let events = match &mut parser {
            Parser::OpenAi(p) => p.on_body(&text),
            Parser::Gemini(p) => p.on_body(&text),
            Parser::Anthropic(_) | Parser::Responses(_) => {
                return Err(with_p(AiError::new(AiErrorKind::Protocol, "se esperaba text/event-stream")));
            }
        };
        handle(events, &mut done, &mut finished)?;
    } else {
        let mut sse = SseParser::new();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let n = resp.read_chunk(&mut buf).map_err(with_p)?;
            let events = if n == 0 { sse.finish() } else { sse.feed(&buf[..n]) };
            for ev in events {
                let wire_events = match &mut parser {
                    Parser::OpenAi(p) => p.on_event(&ev),
                    Parser::Anthropic(p) => p.on_event(&ev),
                    Parser::Responses(p) => p.on_event(&ev),
                    Parser::Gemini(_) => Vec::new(),
                };
                handle(wire_events, &mut done, &mut finished)?;
            }
            if n == 0 || finished {
                break;
            }
        }
    }
    drop(resp);
    if cancel.is_cancelled() {
        return Err(AiError::cancelled().with_provider(provider));
    }
    if !finished && done.stop_reason == StopReason::Unknown {
        // La conexión se cerró sin el final del protocolo: respuesta cortada.
        return Err(with_p(AiError::new(AiErrorKind::Network, "la conexión se cerró antes de terminar la respuesta")));
    }
    Ok(done)
}
