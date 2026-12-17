//! Notas de Surf: recursos de tipo `application/vnd.space.document.space-note` cuyo fichero es el HTML del
//! editor (tiptap).
//!
//! Cómo las maneja Surf (y, por tanto, esta biblioteca):
//!
//! * **Crear**: recurso nuevo con nombre = el título (o `""` si no se dio; la interfaz muestra entonces
//!   «New Note»), etiquetas `savedWithAction=chat`, `deleted=false`, `type=<tipo>` y, si nace sin título ni
//!   contenido, `hideInEverything=true` para que no aparezca en «Mis cosas» hasta que tenga algo.
//! * **Guardar contenido**: si el HTML cambió, se quita `hideInEverything`, se escribe el fichero y se
//!   reindexa el texto (ver [`Store::write_resource_data`]).
//! * **Renombrar**: cambia `resource_metadata.name` (y quita `hideInEverything` si el título no está vacío).
//! * **Borrar**: borrado real del recurso (filas y fichero). No hay papelera.
//! * Al cambiar de nota, Surf borra la anterior si quedó vacía (sin texto y sin título o con «New Note»):
//!   [`Store::delete_note_if_empty`].

use std::path::PathBuf;

use crate::error::{Error, Result};
use crate::resources::{NewResource, ResourceItem, SpaceFilter, TagFilter};
use crate::store::Store;
use crate::types::{resource_type, tag};
use crate::text;

/// Título que muestra Surf para una nota sin nombre.
pub const NOTE_FALLBACK_TITLE: &str = "New Note";

/// Resumen de una nota para listas y selectores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteInfo {
    /// Id del recurso.
    pub id: String,
    /// Título guardado (`resource_metadata.name`). Puede estar vacío.
    pub title: String,
    /// Fecha de creación tal cual está guardada.
    pub created_at: String,
    /// Fecha de modificación tal cual está guardada.
    pub updated_at: String,
    /// `true` si Surf la oculta de «Mis cosas» (`hideInEverything` o `silent`): típicamente una nota recién
    /// creada y aún vacía. El bloc de notas sí la muestra.
    pub hidden: bool,
    /// Sesiones de chat enlazadas a la nota (etiquetas `linkedChat`).
    pub linked_chats: Vec<String>,
    /// Ruta del fichero HTML dentro del perfil abierto.
    pub path: PathBuf,
}

impl NoteInfo {
    /// Título a mostrar: el guardado o «New Note» si está vacío.
    pub fn display_title(&self) -> &str {
        if self.title.is_empty() {
            NOTE_FALLBACK_TITLE
        } else {
            &self.title
        }
    }

    fn from_item(item: ResourceItem) -> NoteInfo {
        NoteInfo {
            hidden: item.is_hidden(),
            linked_chats: item
                .tags
                .all(tag::LINKED_CHAT)
                .into_iter()
                .map(str::to_string)
                .collect(),
            id: item.id,
            title: item.name,
            created_at: item.created_at,
            updated_at: item.updated_at,
            path: item.path,
        }
    }
}

impl Store {
    fn require_note(&self, id: &str) -> Result<ResourceItem> {
        let item = self.require_resource(id)?;
        if !item.is_note() {
            return Err(Error::Invalid(format!(
                "el recurso {id} no es una nota (tipo {})",
                item.resource_type
            )));
        }
        Ok(item)
    }

    /// Lista las notas, de la más recientemente modificada a la más antigua.
    ///
    /// Con `include_hidden = true` devuelve todas (lo que carga el bloc de notas: etiquetas `deleted=false` y
    /// `type=nota`); con `false`, solo las que salen en la vista «Notes» de «Mis cosas» (sin `silent` ni
    /// `hideInEverything`).
    pub fn list_notes(&self, include_hidden: bool) -> Result<Vec<NoteInfo>> {
        let mut filters = if include_hidden {
            vec![TagFilter::deleted(false)]
        } else {
            TagFilter::non_hidden_defaults(true)
        };
        filters.push(TagFilter::eq(tag::TYPE, resource_type::NOTE));
        let ids = self.list_resource_ids_by_tags(&filters, &SpaceFilter::Any)?;
        Ok(self
            .hydrate(&ids, false)?
            .into_iter()
            .map(NoteInfo::from_item)
            .collect())
    }

    /// Notas de un contexto (entradas no excluidas cuyo recurso es una nota), en el orden de modificación.
    pub fn list_notes_in_space(&self, space_id: &str) -> Result<Vec<NoteInfo>> {
        let entries = self.space_entries(
            space_id,
            Some(crate::spaces::SortBy::Updated),
            crate::spaces::Order::Desc,
            None,
        )?;
        let mut ids: Vec<String> = Vec::new();
        for e in entries {
            if !e.is_blacklisted()
                && e.resource_type.as_deref() == Some(resource_type::NOTE)
                && !ids.contains(&e.entry_id)
            {
                ids.push(e.entry_id);
            }
        }
        Ok(self
            .hydrate(&ids, false)?
            .into_iter()
            .map(NoteInfo::from_item)
            .collect())
    }

    /// Datos de una nota, o `None` si no existe o no es una nota.
    pub fn get_note(&self, id: &str) -> Result<Option<NoteInfo>> {
        Ok(self
            .get_resource(id)?
            .filter(ResourceItem::is_note)
            .map(NoteInfo::from_item))
    }

    /// Lee el HTML de una nota. Una nota sin fichero todavía se lee como cadena vacía.
    pub fn read_note(&self, id: &str) -> Result<String> {
        let item = self.require_note(id)?;
        match std::fs::read(&item.path) {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(e.into()),
        }
    }

    /// Texto plano de una nota (sin etiquetas HTML), para resúmenes y vistas previas.
    pub fn note_text(&self, id: &str) -> Result<String> {
        Ok(text::html_to_text(&self.read_note(id)?))
    }

    /// Guarda el HTML de una nota. Escritura atómica; si el contenido cambió, reindexa el texto y actualiza
    /// `updated_at` como Surf (ver [`Store::write_resource_data`]) y, si la nota estaba oculta por vacía, la
    /// hace visible en «Mis cosas». Devuelve `false` si el contenido era idéntico (no se toca nada).
    pub fn write_note(&self, id: &str, html: &str) -> Result<bool> {
        self.require_writable()?;
        let item = self.require_note(id)?;
        // Mismo atajo que el renderer: si el hash no cambia, no hay nada que guardar.
        let changed = {
            use sha2::{Digest, Sha256};
            let hash = format!("{:x}", Sha256::digest(html.as_bytes()));
            let old: Option<String> = rusqlite::OptionalExtension::optional(self.conn.query_row(
                "SELECT content_hash FROM resource_content_hashes WHERE resource_id = ?1",
                [id],
                |row| row.get(0),
            ))?;
            old.as_deref() != Some(hash.as_str()) || !item.path.is_file()
        };
        if !changed {
            return Ok(false);
        }
        if !html.is_empty() && item.tags.has(tag::HIDE_IN_EVERYTHING) {
            self.remove_tag(id, tag::HIDE_IN_EVERYTHING)?;
        }
        self.write_resource_data(id, html.as_bytes())
    }

    /// Crea una nota. `title` y `html` pueden faltar; si faltan los dos, la nota nace oculta en «Mis cosas»
    /// (`hideInEverything`) hasta que se escriba algo, igual que en Surf.
    pub fn create_note(&self, title: Option<&str>, html: Option<&str>) -> Result<NoteInfo> {
        self.require_writable()?;
        let title = title.unwrap_or("");
        let html = html.unwrap_or("");
        let mut tags = vec![(tag::SAVED_WITH_ACTION.to_string(), "chat".to_string())];
        if title.is_empty() && html.is_empty() {
            tags.push((tag::HIDE_IN_EVERYTHING.to_string(), "true".to_string()));
        }
        let item = self.create_resource(&NewResource {
            resource_type: resource_type::NOTE.to_string(),
            name: title.to_string(),
            tags,
            data: Some(html.as_bytes().to_vec()),
            ..Default::default()
        })?;
        Ok(NoteInfo::from_item(item))
    }

    /// Cambia el título de una nota (y la hace visible en «Mis cosas» si el título no está vacío).
    pub fn rename_note(&self, id: &str, title: &str) -> Result<()> {
        self.require_writable()?;
        let item = self.require_note(id)?;
        if !title.is_empty() && item.tags.has(tag::HIDE_IN_EVERYTHING) {
            self.remove_tag(id, tag::HIDE_IN_EVERYTHING)?;
        }
        self.rename_resource(id, title)
    }

    /// Borra una nota (borrado real, como Surf).
    pub fn delete_note(&self, id: &str) -> Result<()> {
        self.require_writable()?;
        self.require_note(id)?;
        self.delete_resource(id)
    }

    /// Borra la nota si está vacía para Surf: sin contenido (nada o `<p></p>`) y sin título o con el título
    /// «New Note». Es lo que hace Surf con la nota que se abandona al cambiar a otra. Devuelve `true` si la borró.
    pub fn delete_note_if_empty(&self, id: &str) -> Result<bool> {
        self.require_writable()?;
        let item = self.require_note(id)?;
        let html = self.read_note(id)?;
        let untitled = item.name.is_empty() || item.name == NOTE_FALLBACK_TITLE;
        if text::note_html_is_empty(&html) && untitled {
            self.delete_resource(id)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Enlaza una sesión de chat a una nota (etiqueta `linkedChat`), como hace Surf cuando la nota abre un chat.
    pub fn link_chat_to_note(&self, note_id: &str, session_id: &str) -> Result<()> {
        self.require_note(note_id)?;
        self.add_tag(note_id, tag::LINKED_CHAT, session_id)
    }
}
