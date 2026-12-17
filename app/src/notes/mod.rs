//! Bloc de notas de Surf (spec/06-notes-sidebar.md): el panel derecho con una nota, su cabecera (nota nueva, título,
//! selector de notas, menú ⋮, cerrar), el editor web alojado (`editor.rs`), el guardado (`data.rs`) y la nota abierta
//! como pestaña a pantalla completa. El enganche con `App` está en `app.rs`; el campo de chat de la nota, en `chat.rs`.
pub mod assets;
pub mod data;
pub mod editor;

mod app;
mod chat;
mod full;
pub mod markdown;
mod test;

use std::path::{Path, PathBuf};
use std::time::Instant;

use egui::Rect;
use serde::{Deserialize, Serialize};

use editor::{EditorHost, Inbox, Slot};

/// Ancho del panel (`--right-sidebar-size`). En Surf se guarda en `panelSize-right-sidebar` y sin valor guardado
/// queda en 380; aquí el de fábrica es 577, el de todas las capturas de referencia.
pub const DEFAULT_W: f32 = 577.0;
/// Límites al arrastrar el tirador (`ps = 380`, `jh = 800`) y umbral por debajo del cual el panel se cierra (380 − 75).
pub const MIN_W: f32 = 380.0;
pub const MAX_W: f32 = 800.0;
pub const CLOSE_W: f32 = 305.0;
/// Hueco entre la página y el panel.
pub const GAP: f32 = 7.0;
/// Alto de la cabecera (30.8 + 2 × 10.5 + 1 de borde).
pub const HEADER_H: f32 = 52.8;
/// Radio de las esquinas izquierdas del panel.
pub const RADIUS: f32 = 10.5;
/// El panel empieza 3.5 px por encima del borde inferior de la barra superior (`margin-top: 39px`).
pub const TOP: f32 = 39.0;
/// Entrada y salida del panel: `slide-from-right` / `slide-to-right`, .35 s `cubic-bezier(.19, 1, .22, 1)`.
pub const ANIM: f32 = 0.35;
/// Dirección de las pestañas que muestran una nota a pantalla completa (en Surf son pestañas de tipo `resource`,
/// sin dirección; aquí la pestaña guarda `surf://resource/<id>`, la misma forma que espera el escritorio).
pub const NOTE_URL: &str = "surf://resource/";
/// Nombre que enseña Surf en las notas sin título (el valor del campo, no un texto de ayuda).
pub const UNTITLED: &str = "New Note";

pub fn view_id(slot: Slot) -> egui::Id {
    match slot {
        Slot::Side => egui::Id::unique("surf-notes-side"),
        Slot::Full => egui::Id::unique("surf-notes-full"),
    }
}

/// Id de la nota que muestra una pestaña, si es una pestaña de nota.
pub fn note_of_url(url: &str) -> Option<&str> {
    let id = url.strip_prefix(NOTE_URL).or_else(|| url.strip_prefix("surf://surf/resource/"))?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then_some(id)
}

/// Lo que se recuerda entre sesiones (`<perfil>/notes.json`).
#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
#[serde(default)]
struct Saved {
    width: f32,
    /// Última nota activa del panel.
    active: Option<String>,
}

/// Edición del título en la cabecera.
pub(crate) struct TitleEdit {
    pub text: String,
    pub focus: bool,
    /// Editor al que pertenece el título (panel o nota a pantalla completa).
    pub slot: Slot,
    /// Último cambio aún sin guardar (Surf guarda 500 ms después de la última tecla).
    pub dirty: Option<Instant>,
}

/// Acción pendiente de confirmar en un diálogo.
#[derive(Clone, Debug)]
pub(crate) enum Pending {
    Delete(String),
}

/// Pregunta a la IA hecha desde una nota (la recibe el gancho `App::notes_ask`).
#[derive(Clone, Debug, PartialEq)]
pub struct AskRequest {
    /// Nota desde la que se pregunta.
    pub note: String,
    /// Dónde está esa nota: panel derecho o pestaña.
    pub slot: Slot,
    /// Texto de la pregunta.
    pub query: String,
    /// La pregunta es el texto seleccionado (si no, la línea del cursor o lo escrito en el campo de chat).
    pub selection: bool,
    /// Se hizo desde la primera línea de la nota (en Surf esa línea pasa a ser el título de la respuesta).
    pub first_line: bool,
    /// Vino del campo de chat flotante (no de una tecla dentro del editor).
    pub from_input: bool,
}

/// Cierre de la aplicación en dos tiempos: primero se piden los cambios que el editor aún no ha enviado.
pub(crate) enum Exit {
    Idle,
    /// Esperando el contenido de cada editor: (editor, nota, canal, plazo).
    Waiting(Vec<(Slot, String, std::sync::mpsc::Receiver<Option<String>>)>, Instant),
    Done,
}

pub struct Notes {
    pub(crate) profile: PathBuf,
    pub(crate) data: Option<data::NoteData>,
    /// Si los datos no se pudieron abrir, por qué (se enseña en el panel).
    pub(crate) data_error: Option<String>,
    /// Panel abierto (lo que quiere el usuario) y nota que muestra.
    pub open: bool,
    pub width: f32,
    pub(crate) active: Option<String>,
    /// Título guardado de la nota activa (vacío = sin título).
    pub(crate) title: String,
    pub(crate) side: Option<EditorHost>,
    pub(crate) full: Option<EditorHost>,
    pub(crate) inbox: Inbox,
    /// Caja del panel y de su editor en este fotograma (para colocar el webview en `output_hook`).
    pub(crate) panel: Option<Rect>,
    pub(crate) side_body: Option<Rect>,
    /// Botón «Cambiar de nota» en este fotograma (su sitio depende del ancho del título).
    pub(crate) switch_rect: Option<Rect>,
    pub(crate) full_body: Option<Rect>,
    pub(crate) title_edit: Option<TitleEdit>,
    /// Arrastre del tirador de ancho: desplazamiento del ratón respecto al borde.
    pub(crate) resize: Option<f32>,
    pub(crate) confirm: Option<crate::desktop::dialog::Confirm<Pending>>,
    /// Notas de las filas del selector abierto (las filas llevan su índice).
    pub(crate) menu_notes: Vec<String>,
    /// Último texto buscado en el selector (para rehacer las filas cuando cambia).
    pub(crate) menu_query: Option<String>,
    /// Al cerrarse un menú o un diálogo, el teclado vuelve al editor.
    pub(crate) refocus: Option<Slot>,
    pub(crate) chat: chat::ChatInput,
    /// Enfocar el editor del panel en cuanto exista y esté listo.
    pub(crate) focus_pending: bool,
    /// Enfocar el editor de la nota a pantalla completa en cuanto se pinte.
    pub(crate) focus_full: bool,
    /// Título de la nota a pantalla completa: (nota, texto del campo, el campo tiene el teclado).
    pub(crate) full_title: (String, String, bool),
    /// Última tecla en ese título (se guarda 500 ms después, como el de la cabecera).
    pub(crate) full_title_dirty: Option<Instant>,
    /// Fallos seguidos al crear un editor y cuándo fue el último.
    pub(crate) host_fail: Option<(u32, Instant)>,
    /// Nota sobre la que actúa el menú ⋮ abierto.
    pub(crate) menu_note: Option<String>,
    /// Notas que se dejaron atrás: se borran, si siguen vacías y sin título, cuando vence su plazo.
    pub(crate) drop_if_empty: Vec<(String, Instant)>,
    pub(crate) exit: Exit,
    /// Textura del cristal del panel: (clave del tema y del fondo, textura).
    pub(crate) glass: Option<(u64, egui::TextureHandle)>,
    pub(crate) glass_full: Option<(u64, egui::TextureHandle)>,
    /// «Exportar a…» → PDF en curso (webview oculto que imprime).
    pub(crate) pdf: Option<full::PdfJob>,
    saved: Saved,
    /// Preguntas a la IA recibidas (hasta que exista la pieza de IA solo se apuntan; ver `App::notes_ask`).
    pub asked: Vec<AskRequest>,
    /// Momento del último guardado (para el indicador de pruebas).
    pub(crate) last_save: Option<Instant>,
    pub(crate) saves: u64,
    pub(crate) renames: u64,
    /// Aviso de error de guardado ya mostrado (para no repetirlo en cada tecla).
    pub(crate) save_error_shown: bool,
}

impl Notes {
    pub fn new(profile: &Path) -> Self {
        let saved: Saved = std::fs::read(profile.join("notes.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let width = if saved.width >= MIN_W { saved.width.min(MAX_W) } else { DEFAULT_W };
        Self {
            profile: profile.to_path_buf(),
            data: None,
            data_error: None,
            // Como en Surf, el panel siempre arranca cerrado.
            open: false,
            width,
            active: saved.active.clone(),
            title: String::new(),
            side: None,
            full: None,
            inbox: Default::default(),
            panel: None,
            side_body: None,
            switch_rect: None,
            full_body: None,
            title_edit: None,
            resize: None,
            confirm: None,
            menu_notes: Vec::new(),
            menu_query: None,
            refocus: None,
            chat: Default::default(),
            focus_pending: false,
            focus_full: false,
            full_title: Default::default(),
            full_title_dirty: None,
            host_fail: None,
            menu_note: None,
            drop_if_empty: Vec::new(),
            exit: Exit::Idle,
            glass: None,
            glass_full: None,
            pdf: None,
            saved,
            asked: Vec::new(),
            last_save: None,
            saves: 0,
            renames: 0,
            save_error_shown: false,
        }
    }

    /// Abre los datos la primera vez que hacen falta.
    pub(crate) fn ensure_data(&mut self) -> bool {
        if self.data.is_none() && self.data_error.is_none() {
            match data::NoteData::open(&self.profile) {
                Ok(d) => self.data = Some(d),
                Err(e) => self.data_error = Some(e),
            }
        }
        self.data.is_some()
    }

    pub(crate) fn host(&mut self, slot: Slot) -> Option<&mut EditorHost> {
        match slot {
            Slot::Side => self.side.as_mut(),
            Slot::Full => self.full.as_mut(),
        }
    }

    /// Guarda `notes.json` si cambió algo (panel abierto, ancho, nota activa).
    pub(crate) fn persist(&mut self) {
        let now = Saved { width: self.width, active: self.active.clone() };
        if now != self.saved {
            let p = self.profile.join("notes.json");
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, serde_json::to_vec_pretty(&now).unwrap_or_default()).is_ok() && std::fs::rename(&tmp, &p).is_ok() {
                self.saved = now;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_urls() {
        assert_eq!(note_of_url("surf://resource/abc-123"), Some("abc-123"));
        assert_eq!(note_of_url("surf://surf/resource/abc-123"), Some("abc-123"));
        assert_eq!(note_of_url("surf://resource/"), None);
        assert_eq!(note_of_url("surf://resource/../x"), None);
        assert_eq!(note_of_url("https://example.com/"), None);
    }
}
