//! Piezas comunes a los dos formatos de la API.

use crate::error::AiError;
use crate::types::{StopReason, Usage};

/// Lo que sale de interpretar un evento del proveedor.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum WireEvent {
    Text(String),
    Reasoning(String),
    /// Empieza un bloque de razonamiento sin texto visible.
    Thinking,
    Model(String),
    Usage(Usage),
    Stop(StopReason),
    /// Fin del flujo (`[DONE]`, `message_stop`).
    Done,
    Error(AiError),
    /// Búsqueda web hecha por el proveedor (consulta).
    WebSearch(String),
    /// Fuente web nueva.
    WebSource(crate::web::WebSource),
}

/// Separa `<think>…</think>` al principio de la respuesta (modelos locales tipo DeepSeek/Qwen que
/// razonan dentro del texto). Solo actúa si la respuesta empieza por `<think>`.
#[derive(Debug, Default)]
pub(crate) struct ThinkSplitter {
    state: ThinkState,
    pending: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum ThinkState {
    #[default]
    Undecided,
    Inside,
    /// Recién cerrado: se comen los saltos de línea antes del texto.
    AfterClose,
    Outside,
}

const OPEN: &str = "<think>";
const CLOSE: &str = "</think>";

impl ThinkSplitter {
    pub fn push(&mut self, chunk: &str, out: &mut Vec<WireEvent>) {
        self.pending.push_str(chunk);
        loop {
            match self.state {
                ThinkState::Outside => {
                    if !self.pending.is_empty() {
                        out.push(WireEvent::Text(std::mem::take(&mut self.pending)));
                    }
                    return;
                }
                ThinkState::Undecided => {
                    let trimmed = self.pending.trim_start();
                    if trimmed.is_empty() {
                        return;
                    }
                    if trimmed.starts_with(OPEN) {
                        let start = self.pending.len() - trimmed.len() + OPEN.len();
                        self.pending.drain(..start);
                        self.state = ThinkState::Inside;
                        out.push(WireEvent::Thinking);
                    } else if OPEN.starts_with(trimmed) {
                        return; // todavía puede ser «<thi…»
                    } else {
                        self.state = ThinkState::Outside;
                    }
                }
                ThinkState::Inside => {
                    if let Some(i) = self.pending.find(CLOSE) {
                        let reasoning: String = self.pending[..i].to_string();
                        self.pending.drain(..i + CLOSE.len());
                        if !reasoning.is_empty() {
                            out.push(WireEvent::Reasoning(reasoning));
                        }
                        self.state = ThinkState::AfterClose;
                    } else {
                        // Se guarda lo que podría ser el principio de «</think>».
                        let keep = (1..CLOSE.len())
                            .rev()
                            .find(|n| self.pending.ends_with(&CLOSE[..*n]))
                            .unwrap_or(0);
                        let cut = self.pending.len() - keep;
                        if cut > 0 {
                            let r: String = self.pending.drain(..cut).collect();
                            out.push(WireEvent::Reasoning(r));
                        }
                        return;
                    }
                }
                ThinkState::AfterClose => {
                    let t = self.pending.trim_start();
                    if t.is_empty() {
                        self.pending.clear();
                        return;
                    }
                    self.pending = t.to_string();
                    self.state = ThinkState::Outside;
                }
            }
        }
    }

    /// Fin de la respuesta: lo pendiente sale como texto (o razonamiento si no se cerró).
    pub fn finish(&mut self, out: &mut Vec<WireEvent>) {
        if self.pending.is_empty() {
            return;
        }
        let rest = std::mem::take(&mut self.pending);
        match self.state {
            ThinkState::Inside => out.push(WireEvent::Reasoning(rest)),
            ThinkState::AfterClose => {}
            _ => out.push(WireEvent::Text(rest)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(chunks: &[&str]) -> (String, String) {
        let mut s = ThinkSplitter::default();
        let mut out = Vec::new();
        for c in chunks {
            s.push(c, &mut out);
        }
        s.finish(&mut out);
        let mut text = String::new();
        let mut reasoning = String::new();
        for e in out {
            match e {
                WireEvent::Text(t) => text.push_str(&t),
                WireEvent::Reasoning(r) => reasoning.push_str(&r),
                _ => {}
            }
        }
        (text, reasoning)
    }

    #[test]
    fn splits_think_blocks() {
        assert_eq!(run(&["\n<thi", "nk>pien", "so</th", "ink>\n\nHola", " mundo"]), ("Hola mundo".into(), "pienso".into()));
        assert_eq!(run(&["Hola <think>no</think>"]), ("Hola <think>no</think>".into(), String::new()));
        assert_eq!(run(&["<", "b>x</b>"]), ("<b>x</b>".into(), String::new()));
        assert_eq!(run(&["<think>sin cerrar"]), (String::new(), "sin cerrar".into()));
    }
}
