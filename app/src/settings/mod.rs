//! Ajustes de Surf: el modelo (`model`), la ventana aparte de 1000×800 con marco de Windows (spec/09) y el enlace
//! con la ventana principal (`hook`).
//!
//! La ventana es un viewport diferido de egui con su propio estado (`WinState`) detrás de un `Arc<Mutex<…>>`. Edita
//! una copia de los ajustes; cada cambio se publica (`dirty`) y la ventana principal lo recoge en su siguiente
//! fotograma (`App::settings_frame`), lo aplica en vivo y lo guarda.
pub mod ai;
pub mod ext;
mod hook;
pub mod model;
mod ui;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use egui::{TextureHandle, ViewportBuilder, ViewportId};

use crate::i18n::t;
pub use model::Settings;

/// Id del viewport de la ventana de Ajustes.
pub fn viewport_id() -> ViewportId {
    ViewportId::from_hash_of("surf-settings-window")
}

/// Área útil de la ventana de Surf (1000×800 exteriores con el marco de Windows).
pub const INNER_SIZE: [f32; 2] = [984.0, 761.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    General,
    Ai,
    Appearance,
    Advanced,
    Extensions,
}

impl Page {
    pub const ALL: [Page; 5] = [Page::General, Page::Ai, Page::Appearance, Page::Advanced, Page::Extensions];
    fn icon(self) -> &'static str {
        match self {
            Page::General => "settings-general",
            Page::Ai => "settings-ai",
            Page::Appearance => "settings-appearance",
            Page::Advanced => "settings-advanced",
            Page::Extensions => "settings-extensions",
        }
    }
    fn label(self) -> &'static str {
        t(match self {
            Page::General => "settings.tab.general",
            Page::Ai => "settings.tab.ai",
            Page::Appearance => "settings.tab.appearance",
            Page::Advanced => "settings.tab.advanced",
            Page::Extensions => "settings.tab.extensions",
        })
    }
    pub fn parse(s: &str) -> Option<Page> {
        Some(match s {
            "general" => Page::General,
            "ai" | "ia" => Page::Ai,
            "appearance" | "apariencia" => Page::Appearance,
            "advanced" | "avanzado" => Page::Advanced,
            "extensions" | "extensiones" => Page::Extensions,
            _ => return None,
        })
    }
}

/// Lo que la ventana de Ajustes pide a la principal.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Abrir una URL en una pestaña nueva (enlaces de ayuda, Chrome Web Store…).
    OpenUrl(String),
    /// «Importar de Surf…» (General): la app pregunta y se reinicia en modo importación (`glue`).
    ImportSurf,
}

/// Fondo de la ventana con los temas de cristal: el fondo de escritorio desenfocado y teñido.
#[derive(Clone)]
pub struct Backdrop {
    pub texture: TextureHandle,
    /// Proporción ancho/alto de la imagen (para el `cover`).
    pub aspect: f32,
}

/// Estado de la ventana (vive dentro del `Mutex`).
pub struct WinState {
    pub(crate) open: bool,
    profile: PathBuf,
    page: Page,
    /// Copia de trabajo de los ajustes y si hay cambios que la principal aún no ha recogido.
    s: Settings,
    dirty: bool,
    requests: Vec<Request>,
    models: Vec<ai::ModelInfo>,
    exts: Option<Vec<ext::ExtInfo>>,
    backdrop: Option<Backdrop>,
    icons: crate::icons::Icons,
    kit: crate::kit::Kit,
    ui: ui::UiState,
}

#[derive(Clone)]
pub struct Window {
    shared: Arc<Mutex<WinState>>,
}

#[allow(dead_code)] // `page`, `set_models` y `sync` son para otras piezas (crate `ai`, importación).
impl Window {
    pub fn new(profile: PathBuf) -> Self {
        let st = WinState {
            open: false,
            profile,
            page: Page::General,
            s: Settings::default(),
            dirty: false,
            requests: Vec::new(),
            models: ai::fallback_models(),
            exts: None,
            backdrop: None,
            icons: Default::default(),
            kit: Default::default(),
            ui: Default::default(),
        };
        Self { shared: Arc::new(Mutex::new(st)) }
    }

    fn lock(&self) -> MutexGuard<'_, WinState> {
        // Un pánico dentro de la ventana no debe dejar la app sin ajustes: se sigue con el estado que hubiera.
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Abre la ventana (o la trae al frente) con los ajustes actuales.
    pub fn open(&self, ctx: &egui::Context, current: &Settings) {
        let mut st = self.lock();
        if st.open {
            ctx.send_viewport_cmd_to(viewport_id(), egui::ViewportCommand::Focus);
        } else {
            st.open = true;
            st.s = current.clone();
            st.dirty = false;
            st.exts = None;
            st.ui = Default::default();
        }
        ctx.request_repaint_of(viewport_id());
    }

    pub fn close(&self) {
        self.lock().open = false;
    }

    pub fn is_open(&self) -> bool {
        self.lock().open
    }

    pub fn page(&self) -> Page {
        self.lock().page
    }

    pub fn set_page(&self, p: Page) {
        let mut st = self.lock();
        st.page = p;
        st.ui.scroll = 0.0;
    }

    /// Catálogo de modelos del crate `ai` (sustituye al de reserva).
    pub fn set_models(&self, models: Vec<ai::ModelInfo>) {
        self.lock().models = models;
    }

    pub fn set_backdrop(&self, b: Option<Backdrop>) {
        self.lock().backdrop = b;
    }

    /// Si la principal cambia los ajustes por su cuenta, la ventana abierta los recibe (salvo que tenga cambios
    /// propios sin recoger, que mandan).
    pub fn sync(&self, current: &Settings) {
        let mut st = self.lock();
        if st.open && !st.dirty && st.s != *current {
            st.s = current.clone();
        }
    }

    /// Ajustes nuevos si la ventana ha cambiado algo desde la última vez.
    pub fn take_changed(&self) -> Option<Settings> {
        let mut st = self.lock();
        if !st.dirty {
            return None;
        }
        st.dirty = false;
        Some(st.s.clone())
    }

    pub fn take_requests(&self) -> Vec<Request> {
        std::mem::take(&mut self.lock().requests)
    }

    /// Filtro modal del kit para la entrada de la ventana de Ajustes (llamar desde `raw_input_hook`).
    pub fn filter_input(&self, raw: &mut egui::RawInput) {
        self.lock().kit.filter_input(raw);
    }

    /// Mantiene viva la ventana: llamar en cada fotograma de la principal.
    pub fn show(&self, ctx: &egui::Context) {
        if !self.lock().open {
            return;
        }
        let builder = ViewportBuilder::default().with_title(t("settings.title")).with_inner_size(INNER_SIZE).with_min_inner_size([520.0, 360.0]).with_resizable(true);
        let shared = self.shared.clone();
        let root = ctx.clone();
        ctx.show_viewport_deferred(viewport_id(), builder, move |ui, _class| {
            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
            if ui.input(|i| i.viewport().close_requested()) {
                st.open = false;
                root.request_repaint_of(ViewportId::ROOT);
                return;
            }
            st.frame(ui);
            if st.dirty || !st.requests.is_empty() {
                root.request_repaint_of(ViewportId::ROOT);
            }
        });
    }
}
