//! Chat con IA (spec 08). En Surf alpha con `experimental_notes_chat_sidebar` el chat vive en la nota: cada pregunta
//! (Intro en la primera línea, Ctrl+Intro, «/» → Ask Surf, el campo de chat flotante, Ctrl+Intro en la barra de
//! comandos) añade a la nota un bloque `<generation>` donde la respuesta se escribe mientras llega; la conversación se
//! guarda en `ai_sessions` enlazada a la nota.
//!
//! · `config`  ajustes de la app → modelo efectivo (crate `ai`), catálogo para Ajustes.
//! · `context` elementos de la fila de contexto → documentos.
//! · `job`     petición (prompt de Surf + contexto + historial), stream → cambios del bloque, guardado del turno.
//! · `render`  respuesta → HTML de la nota (citas de Surf), bloque final y parcheo del fichero.
//! · `app`     enganche con `App` (gancho `notes_ask`, editores, avisos, «Usar en el chat»…).
//! · `ui`      fila de contexto, botón «Parar», menú «+».
//! · `prompts` prompts personalizados (desplegable, editor, tabla `apps` de Surf) y sugerencias de la página.
//! · `shot`    capturas de la página (herramienta de área, captura automática) como contexto con imagen.
//! · `web`     búsqueda web con la herramienta del proveedor (globo del campo de chat).
pub mod config;
pub mod context;
pub mod job;
pub mod render;
pub mod web;

mod app;
mod floaty;
pub(crate) mod prompts;
pub(crate) mod shot;
mod vision;
mod ui;

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use eframe::egui;

use surf_ai::context::ContextDoc;
use surf_ai::keys::EffectiveModel;
use surf_ai::ProviderConfig;
use surf_store::Store;

use crate::notes::editor::Slot;
use context::Item;
use job::{Ask, Job};

/// Pregunta reuniendo el contexto (texto de las pestañas por `ExecuteScript`) antes de mandarla.
pub(crate) struct Gathering {
    pub gen_id: String,
    pub ask: Ask,
    pub slot: Slot,
    pub model: EffectiveModel,
    pub cfg: ProviderConfig,
    pub docs: Vec<ContextDoc>,
    /// Extracciones pendientes: (canal, id de recurso si la página está guardada, URL, título).
    pub waits: Vec<(Receiver<String>, String, String, String)>,
    pub deadline: Instant,
    /// El bloque ya está en el editor.
    pub begun: bool,
    /// Captura automática de la página pendiente (`always_include_screenshot_in_chat`).
    pub shot_wait: Option<Receiver<Result<Vec<u8>, String>>>,
}

/// Respuesta en curso y el editor donde se escribe.
pub(crate) struct Running {
    pub job: Job,
    pub slot: Slot,
    /// El bloque se creó en ese editor y sigue mostrando la nota. Si el editor cambia de nota, se suelta para siempre
    /// y el final se escribe en el fichero de la nota.
    pub attached: bool,
    /// El bloque llegó a crearse en el editor (si el editor no estaba listo al preguntar, se crea en cuanto lo esté).
    pub begun: bool,
}

#[derive(Default, Debug, Clone, serde::Serialize)]
pub struct Stats {
    pub asked: u64,
    pub started: u64,
    pub completed: u64,
    pub stopped: u64,
    pub failed: u64,
    pub persisted: u64,
    /// Preguntas que llevaron imágenes / búsqueda web; búsquedas y fuentes web recibidas; seguimientos por `:::websearch`.
    pub images_sent: u64,
    pub web_requests: u64,
    pub web_searches: u64,
    pub web_sources: u64,
    pub followups: u64,
    pub patched_files: u64,
    pub last_error: Option<String>,
}

pub struct Chat {
    profile: PathBuf,
    store: Option<Store>,
    store_error: bool,
    /// Elementos de la fila de contexto (por defecto, la pestaña activa).
    pub items: Vec<Item>,
    /// Fila de contexto desplegada.
    pub row_open: bool,
    pub(crate) gathering: Vec<Gathering>,
    pub(crate) running: Vec<Running>,
    /// Conversación de cada nota en esta sesión de la app (nota → `ai_sessions.id`).
    pub(crate) sessions: HashMap<String, String>,
    /// Pestañas del menú «+» abierto (las filas llevan su índice).
    pub(crate) menu_tabs: Vec<(crate::web::TabId, String)>,
    pub(crate) catalogue_sent: bool,
    /// Para repintar desde los hilos (extracción de páginas).
    pub(crate) repaint: Option<egui::Context>,
    pub stats: Stats,
    /// Globo del campo de chat: búsqueda web encendida (para toda la sesión de la app, como el resto del contexto).
    pub web_search: bool,
    /// Capturas de la fila de contexto (`Item::Screenshot`).
    pub(crate) shots: Vec<shot::Shot>,
    pub(crate) shot_seq: u64,
    pub(crate) picker: Option<shot::Picker>,
    /// Foto de Visión que se sigue pintando debajo de la página unos fotogramas al cerrarla (sin destello).
    pub(crate) picker_ghost: Option<(egui::TextureHandle, u8, egui::Rect, Vec<egui::Rect>)>,
    /// Ventana y página del último fotograma (para fotografiar la ventana al empezar Visión).
    pub(crate) full_rect: egui::Rect,
    pub(crate) web_rect: egui::Rect,
    pub(crate) prompts: prompts::PromptsState,
    /// Preguntas de seguimiento pendientes (el modelo pidió `:::websearch`): (nota, editor, pregunta).
    pub(crate) followups: Vec<(String, Slot, String)>,
    /// La próxima pregunta va con búsqueda web aunque el globo esté apagado (seguimiento de `:::websearch`).
    pub(crate) force_web: bool,
}

impl Chat {
    pub fn new(profile: &std::path::Path) -> Self {
        Self {
            profile: profile.to_path_buf(),
            store: None,
            store_error: false,
            items: vec![Item::ActiveTab],
            row_open: false,
            gathering: Vec::new(),
            running: Vec::new(),
            sessions: HashMap::new(),
            menu_tabs: Vec::new(),
            catalogue_sent: false,
            repaint: None,
            stats: Stats::default(),
            web_search: false,
            shots: Vec::new(),
            shot_seq: 0,
            picker: None,
            picker_ghost: None,
            full_rect: egui::Rect::NOTHING,
            web_rect: egui::Rect::NOTHING,
            prompts: Default::default(),
            followups: Vec::new(),
            force_web: false,
        }
    }

    /// Conexión propia con la base de Surf (la abre la primera vez).
    pub(crate) fn store(&mut self) -> Option<&Store> {
        if self.store.is_none() && !self.store_error {
            match Store::open_or_create(&self.profile) {
                Ok(s) => self.store = Some(s),
                Err(_) => self.store_error = true,
            }
        }
        self.store.as_ref()
    }

    /// Hay una pregunta en marcha (reuniendo contexto o respondiendo) para esta nota.
    pub fn busy(&self, note: &str) -> bool {
        self.gathering.iter().any(|g| g.ask.note == note) || self.running.iter().any(|r| r.job.ask.note == note && r.job.running())
    }
}
