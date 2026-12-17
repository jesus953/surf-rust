//! Chats con la IA (`ai_sessions` y `ai_session_messages`).
//!
//! Formato encontrado en el perfil real:
//!
//! * **Sesión**: `id` UUID v4, `system_prompt` y `title` casi siempre `""`, `created_at`/`updated_at` en el
//!   formato del backend. `updated_at` pasa a ser la fecha del último mensaje.
//! * **Mensaje** (sin id propio; se ordenan por `created_at`): `role` = `user` | `assistant` (el backend
//!   también admite `system`), `msg_type` = `text` (o `image`, con la URL de la imagen como contenido),
//!   `content` = el texto. Los mensajes de **contexto** que Surf inyecta antes de la pregunta (contenido de las
//!   pestañas y recursos, como JSON) llevan `role = user`, `is_context = 1` y `truncatable = 1`, y no se
//!   muestran en la conversación.
//! * `sources`: aunque la columna es BLOB, guarda **texto**: `""` en los mensajes del usuario y, en los del
//!   asistente, un array JSON de citas `[{"id","uid","resource_id","metadata":{"timestamp","url","page"}}]`
//!   (`id` = número de la cita en el texto, `uid` = id de la fila de `resource_text_content` citada).
//! * Borrar una sesión borra sus mensajes en cascada. Una nota apunta a sus chats con etiquetas `linkedChat`.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::store::Store;
use crate::time;

/// Una sesión de chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSession {
    /// Id (UUID v4).
    pub id: String,
    /// Título (vacío mientras no se genera uno).
    pub title: String,
    /// Instrucciones de sistema propias de la sesión (normalmente vacías).
    pub system_prompt: String,
    /// Fecha de creación (NULL en sesiones de versiones muy antiguas).
    pub created_at: Option<String>,
    /// Fecha del último mensaje o cambio.
    pub updated_at: Option<String>,
}

/// Datos de la fuente de una cita.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ChatSourceMetadata {
    /// Segundo del vídeo citado.
    pub timestamp: Option<f64>,
    /// URL de la fuente.
    pub url: Option<String>,
    /// Página del PDF citado.
    pub page: Option<u32>,
}

/// Una cita de un mensaje del asistente.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatSource {
    /// Número de la cita dentro del texto.
    pub id: String,
    /// Id de la fila de `resource_text_content` citada.
    pub uid: String,
    /// Recurso citado.
    pub resource_id: String,
    /// Dónde está exactamente la cita.
    pub metadata: Option<ChatSourceMetadata>,
}

/// Un mensaje de una sesión.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatMessage {
    /// `rowid` de la fila (los mensajes no tienen id; sirve de clave estable para la interfaz).
    pub rowid: i64,
    /// Sesión a la que pertenece.
    pub session_id: String,
    /// `user`, `assistant` o `system`.
    pub role: String,
    /// Texto (o URL de imagen si `msg_type` es `image`).
    pub content: String,
    /// `text` o `image`.
    pub msg_type: String,
    /// El backend puede recortarlo si el contexto no cabe.
    pub truncatable: bool,
    /// Mensaje de contexto inyectado por Surf (no se muestra).
    pub is_context: bool,
    /// Citas (solo en respuestas del asistente).
    pub sources: Vec<ChatSource>,
    /// Fecha tal cual está guardada.
    pub created_at: String,
}

/// Datos para añadir un mensaje con [`Store::append_chat_message`].
#[derive(Debug, Clone, PartialEq)]
pub struct NewChatMessage {
    /// `user`, `assistant` o `system`.
    pub role: String,
    /// Texto.
    pub content: String,
    /// `text` (por defecto) o `image`.
    pub msg_type: String,
    /// Recortable.
    pub truncatable: bool,
    /// De contexto.
    pub is_context: bool,
    /// Citas. `None` guarda `""` (como en los mensajes del usuario); `Some` guarda el array JSON (aunque esté vacío).
    pub sources: Option<Vec<ChatSource>>,
}

impl NewChatMessage {
    /// Mensaje de texto del usuario.
    pub fn user(content: &str) -> NewChatMessage {
        NewChatMessage {
            role: "user".into(),
            content: content.into(),
            msg_type: "text".into(),
            truncatable: false,
            is_context: false,
            sources: None,
        }
    }

    /// Respuesta de texto del asistente, con sus citas.
    pub fn assistant(content: &str, sources: Vec<ChatSource>) -> NewChatMessage {
        NewChatMessage {
            role: "assistant".into(),
            content: content.into(),
            msg_type: "text".into(),
            truncatable: false,
            is_context: false,
            sources: Some(sources),
        }
    }

    /// Mensaje de contexto (rol `user`, recortable, oculto en la conversación).
    pub fn context(content: &str) -> NewChatMessage {
        NewChatMessage {
            role: "user".into(),
            content: content.into(),
            msg_type: "text".into(),
            truncatable: true,
            is_context: true,
            sources: None,
        }
    }
}

fn session_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatSession> {
    Ok(ChatSession {
        id: row.get(0)?,
        system_prompt: row.get(1)?,
        title: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

fn sources_from_value(value: rusqlite::types::ValueRef<'_>) -> Vec<ChatSource> {
    let bytes: &[u8] = match value {
        rusqlite::types::ValueRef::Text(b) | rusqlite::types::ValueRef::Blob(b) => b,
        _ => return Vec::new(),
    };
    serde_json::from_slice(bytes).unwrap_or_default()
}

impl Store {
    /// Sesiones de chat, de la más reciente a la más antigua (`ORDER BY updated_at DESC`).
    pub fn list_chat_sessions(&self, limit: Option<usize>) -> Result<Vec<ChatSession>> {
        let mut sql =
            "SELECT id, system_prompt, title, created_at, updated_at FROM ai_sessions ORDER BY updated_at DESC"
                .to_string();
        if let Some(l) = limit {
            sql.push_str(&format!(" LIMIT {l}"));
        }
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], session_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Sesiones cuyo título contiene `query`.
    pub fn search_chat_sessions(&self, query: &str, limit: Option<usize>) -> Result<Vec<ChatSession>> {
        let mut sql = "SELECT id, system_prompt, title, created_at, updated_at FROM ai_sessions \
                       WHERE title LIKE ?1 ORDER BY updated_at DESC"
            .to_string();
        if let Some(l) = limit {
            sql.push_str(&format!(" LIMIT {l}"));
        }
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![format!("%{query}%")], session_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Una sesión por id.
    pub fn get_chat_session(&self, id: &str) -> Result<Option<ChatSession>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, system_prompt, title, created_at, updated_at FROM ai_sessions WHERE id = ?1",
                params![id],
                session_from_row,
            )
            .optional()?)
    }

    /// Crea una sesión vacía (Surf las crea con título y `system_prompt` vacíos).
    pub fn create_chat_session(&self, title: &str, system_prompt: &str) -> Result<ChatSession> {
        self.require_writable()?;
        let session = ChatSession {
            id: Store::new_id(),
            title: title.to_string(),
            system_prompt: system_prompt.to_string(),
            updated_at: Some(time::now()),
            created_at: Some(time::now()),
        };
        self.conn.execute(
            "INSERT INTO ai_sessions (id, system_prompt, title, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                session.id,
                session.system_prompt,
                session.title,
                session.created_at,
                session.updated_at
            ],
        )?;
        Ok(session)
    }

    /// Cambia el título de una sesión (y su `updated_at`).
    pub fn rename_chat_session(&self, id: &str, title: &str) -> Result<()> {
        self.require_writable()?;
        let n = self.conn.execute(
            "UPDATE ai_sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title, time::now(), id],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("sesión de chat {id}")));
        }
        Ok(())
    }

    /// Borra una sesión y, en cascada, sus mensajes. Las etiquetas `linkedChat` de las notas no se tocan
    /// (Surf tampoco las limpia).
    pub fn delete_chat_session(&self, id: &str) -> Result<()> {
        self.require_writable()?;
        self.conn
            .execute("DELETE FROM ai_sessions WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Mensajes de una sesión en orden cronológico. Con `include_context = false` (lo que hace Surf al abrir
    /// un chat) se omiten los mensajes de contexto.
    pub fn chat_messages(&self, session_id: &str, include_context: bool) -> Result<Vec<ChatMessage>> {
        let sql = format!(
            "SELECT rowid, ai_session_id, role, content, truncatable, is_context, msg_type, sources, created_at \
             FROM ai_session_messages WHERE ai_session_id = ?1 {} ORDER BY created_at ASC, rowid ASC",
            if include_context { "" } else { "AND is_context = 0" }
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![session_id], |row| {
            Ok(ChatMessage {
                rowid: row.get(0)?,
                session_id: row.get(1)?,
                role: row.get(2)?,
                content: row.get(3)?,
                truncatable: row.get::<_, i64>(4)? != 0,
                is_context: row.get::<_, i64>(5)? != 0,
                msg_type: row.get(6)?,
                sources: sources_from_value(row.get_ref(7)?),
                created_at: row.get(8)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Añade un mensaje al final de una sesión y pone el `updated_at` de la sesión a la fecha del mensaje.
    pub fn append_chat_message(&self, session_id: &str, message: &NewChatMessage) -> Result<ChatMessage> {
        self.require_writable()?;
        if self.get_chat_session(session_id)?.is_none() {
            return Err(Error::NotFound(format!("sesión de chat {session_id}")));
        }
        let sources_text = match &message.sources {
            Some(sources) => serde_json::to_string(sources)?,
            None => String::new(),
        };
        let created_at = time::now();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO ai_session_messages (ai_session_id, role, content, truncatable, is_context, msg_type, sources, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                session_id,
                message.role,
                message.content,
                message.truncatable,
                message.is_context,
                message.msg_type,
                sources_text,
                created_at
            ],
        )?;
        let rowid = tx.last_insert_rowid();
        tx.execute(
            "UPDATE ai_sessions SET updated_at = ?1 WHERE id = ?2",
            params![created_at, session_id],
        )?;
        tx.commit()?;
        Ok(ChatMessage {
            rowid,
            session_id: session_id.to_string(),
            role: message.role.clone(),
            content: message.content.clone(),
            msg_type: message.msg_type.clone(),
            truncatable: message.truncatable,
            is_context: message.is_context,
            sources: message.sources.clone().unwrap_or_default(),
            created_at,
        })
    }

    /// Borra todos los mensajes de una sesión (la sesión se conserva).
    pub fn clear_chat_messages(&self, session_id: &str) -> Result<()> {
        self.require_writable()?;
        self.conn.execute(
            "DELETE FROM ai_session_messages WHERE ai_session_id = ?1",
            params![session_id],
        )?;
        Ok(())
    }
}
