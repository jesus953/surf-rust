//! # surf-store
//!
//! Capa de datos compatible con el perfil de **Surf 0.5.18** (Deta Surf, Electron): abre la base de datos
//! SQLite `sffs_backend/surf-0-01.sqlite` y la carpeta `sffs_backend/resources/` de un perfil existente y lee
//! y escribe en el mismo formato que el backend original, de modo que el Surf original puede seguir
//! abriendo esos datos.
//!
//! ```no_run
//! use surf_store::{ListOptions, Store};
//!
//! let store = Store::open(std::path::Path::new(r"C:\ruta\al\perfil"))?;
//! for space in store.list_spaces()? {
//!     println!("{} {}", space.data.emoji().unwrap_or(""), space.name());
//! }
//! let page = store.list_resources(&ListOptions::everything().page(50, 0).with_previews())?;
//! let note = store.create_note(Some("Ideas"), Some("<p>Hola</p>"))?;
//! store.write_note(&note.id, "<p>Hola, mundo</p>")?;
//! # Ok::<(), surf_store::Error>(())
//! ```
//!
//! Módulos: [`store`] (abrir el perfil), [`resources`] y [`listing`] (recursos y vistas de «Mis cosas»),
//! [`notes`], [`spaces`] (contextos), [`search`], [`history`], [`chats`], [`desktop`] (JSON de escritorios y
//! pestañas), [`preview`] (datos de las tarjetas y formato de los ficheros), [`time`] (formatos de fecha),
//! [`types`] (constantes de Surf), [`urls`] y [`text`].

#![warn(missing_docs)]

pub mod chats;
pub mod desktop;
pub mod error;
pub mod history;
pub mod listing;
pub mod notes;
pub mod preview;
pub mod resources;
pub mod schema;
pub mod search;
pub mod spaces;
pub mod store;
pub mod text;
pub mod time;
pub mod types;
pub mod urls;

pub use chats::{ChatMessage, ChatSession, ChatSource, ChatSourceMetadata, NewChatMessage};
pub use desktop::{
    load_desktops, save_desktops, Desktop, DesktopBackground, DesktopItem, SavedState, SavedTab,
};
pub use error::{Error, Result};
pub use history::{days_ago_ms, HistoryEntry, HISTORY_NAVIGATION, HISTORY_SEARCH};
pub use listing::{Entry, KindFilter, ListOptions, Page, Scope};
pub use notes::{NoteInfo, NOTE_FALLBACK_TITLE};
pub use preview::{Attribution, ContentKind, ImageRef, Preview};
pub use resources::{NewResource, ResourceItem, SpaceFilter, Tag, TagFilter, TagOp, Tags};
pub use search::{SearchEngine, SearchHit, SearchOptions, SearchResults};
pub use spaces::{EntryType, Order, SortBy, SortedSpaces, Space, SpaceData, SpaceEntry};
pub use store::Store;
pub use types::{builtin, entry_origin, resource_type, tag, type_label, Kind, SPACE_COLOR_PAIRS};

/// `chrono`, reexportado para trabajar con las fechas de [`time`].
pub use chrono;
/// `serde_json`, reexportado (los datos de un contexto y los campos extra del JSON de escritorios lo usan).
pub use serde_json;
/// `rusqlite`, reexportado: la aplicación abre con él otras bases SQLite (p. ej. las cookies de Chromium al importar
/// un perfil) sin añadir su propio `rusqlite` (dos `libsqlite3-sys` no pueden enlazarse juntos).
pub use rusqlite;
