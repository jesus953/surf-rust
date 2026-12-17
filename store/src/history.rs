//! Historial de navegación (`history_entries`).
//!
//! Cómo lo escribe Surf:
//!
//! * **Navegación**: `entry_type = "Navigation"`, `url`, `title` (cadena, puede ser `""`; nunca NULL),
//!   `search_query = NULL`. Una entrada por cada cambio de URL del marco principal; no se repite si la URL
//!   nueva es «la misma página» que la actual ([`crate::urls::same_page`]). El título se corrige después
//!   ([`Store::set_history_title`]) cuando la página lo cambia.
//! * **Búsqueda** desde la barra de comandos: `entry_type = "Search"`, `search_query`, `url` y `title` NULL.
//! * **Importadas** de otro navegador: `ImportChrome`, `ImportFirefox`, `ImportEdge`…
//!
//! Los ids de estas filas son los que guardan las pestañas en `historyStackIds` (su pila atrás/adelante).
//! `created_at` y `updated_at` van en el formato del backend ([`crate::time`]).

use rusqlite::{params, params_from_iter, OptionalExtension};

use crate::error::{Error, Result};
use crate::store::Store;
use crate::time;

/// `entry_type` de una navegación.
pub const HISTORY_NAVIGATION: &str = "Navigation";
/// `entry_type` de una búsqueda.
pub const HISTORY_SEARCH: &str = "Search";

/// Una fila del historial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    /// Id (UUID v4).
    pub id: String,
    /// Tipo tal cual está guardado: `Navigation`, `Search`, `ImportChrome`…
    pub entry_type: String,
    /// URL visitada (NULL en las búsquedas).
    pub url: Option<String>,
    /// Título de la página (NULL en las búsquedas; `""` si aún no se conocía).
    pub title: Option<String>,
    /// Texto buscado (solo en las búsquedas).
    pub search_query: Option<String>,
    /// Fecha de creación tal cual está guardada.
    pub created_at: String,
    /// Fecha de modificación tal cual está guardada.
    pub updated_at: String,
}

impl HistoryEntry {
    /// `true` si es una navegación.
    pub fn is_navigation(&self) -> bool {
        self.entry_type == HISTORY_NAVIGATION
    }
    /// `true` si es una búsqueda.
    pub fn is_search(&self) -> bool {
        self.entry_type == HISTORY_SEARCH
    }
    /// `true` si vino importada de otro navegador.
    pub fn is_import(&self) -> bool {
        self.entry_type.starts_with("Import")
    }
}

const COLUMNS: &str = "id, entry_type, url, title, search_query, created_at, updated_at";

fn entry_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: row.get(0)?,
        entry_type: row.get(1)?,
        url: row.get(2)?,
        title: row.get(3)?,
        search_query: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

/// Milisegundos Unix de «hace `days` días», para el parámetro `since_ms` de las búsquedas (Surf usa 90).
pub fn days_ago_ms(days: i64) -> i64 {
    chrono::Utc::now().timestamp_millis() - days * 24 * 60 * 60 * 1000
}

impl Store {
    /// Inserta una entrada de historial con los campos tal cual.
    pub fn add_history_entry(
        &self,
        entry_type: &str,
        url: Option<&str>,
        title: Option<&str>,
        search_query: Option<&str>,
    ) -> Result<HistoryEntry> {
        self.require_writable()?;
        let entry = HistoryEntry {
            id: Store::new_id(),
            entry_type: entry_type.to_string(),
            url: url.map(str::to_string),
            title: title.map(str::to_string),
            search_query: search_query.map(str::to_string),
            created_at: time::now(),
            updated_at: time::now(),
        };
        self.conn.execute(
            "INSERT INTO history_entries (id, entry_type, url, title, search_query, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                entry.id,
                entry.entry_type,
                entry.url,
                entry.title,
                entry.search_query,
                entry.created_at,
                entry.updated_at
            ],
        )?;
        Ok(entry)
    }

    /// Apunta una navegación (`Navigation`). `title` puede ir vacío y corregirse luego. Quien llama decide
    /// si procede (Surf no apunta si la URL es la misma página que la entrada actual de la pestaña).
    pub fn add_navigation(&self, url: &str, title: &str) -> Result<HistoryEntry> {
        self.add_history_entry(HISTORY_NAVIGATION, Some(url), Some(title), None)
    }

    /// Apunta una búsqueda hecha desde la barra de comandos (`Search`).
    pub fn add_search(&self, query: &str) -> Result<HistoryEntry> {
        self.add_history_entry(HISTORY_SEARCH, None, None, Some(query))
    }

    /// Una entrada por id.
    pub fn get_history_entry(&self, id: &str) -> Result<Option<HistoryEntry>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM history_entries WHERE id = ?1"),
                params![id],
                entry_from_row,
            )
            .optional()?)
    }

    /// Varias entradas por id, en el orden pedido (las que no existen se omiten). Sirve para resolver la pila
    /// `historyStackIds` de una pestaña.
    pub fn get_history_entries(&self, ids: &[String]) -> Result<Vec<HistoryEntry>> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(e) = self.get_history_entry(id)? {
                out.push(e);
            }
        }
        Ok(out)
    }

    /// Guarda los cambios de una entrada (tipo, URL, título, consulta) y pone `updated_at` a ahora.
    pub fn update_history_entry(&self, entry: &HistoryEntry) -> Result<()> {
        self.require_writable()?;
        let n = self.conn.execute(
            "UPDATE history_entries SET entry_type = ?1, url = ?2, title = ?3, search_query = ?4, updated_at = ?5 WHERE id = ?6",
            params![
                entry.entry_type,
                entry.url,
                entry.title,
                entry.search_query,
                time::now(),
                entry.id
            ],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("entrada de historial {}", entry.id)));
        }
        Ok(())
    }

    /// Cambia el título de una entrada (lo que hace Surf en `page-title-updated`).
    pub fn set_history_title(&self, id: &str, title: &str) -> Result<()> {
        self.require_writable()?;
        let n = self.conn.execute(
            "UPDATE history_entries SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![title, time::now(), id],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("entrada de historial {id}")));
        }
        Ok(())
    }

    /// Las entradas más recientes primero (`ORDER BY created_at DESC`), con límite opcional.
    pub fn recent_history(&self, limit: Option<usize>) -> Result<Vec<HistoryEntry>> {
        let mut sql = format!("SELECT {COLUMNS} FROM history_entries ORDER BY created_at DESC");
        if let Some(l) = limit {
            sql.push_str(&format!(" LIMIT {l}"));
        }
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], entry_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// El historial como lo pinta la vista «History» de «Mis cosas»: las `limit` entradas más recientes
    /// (Surf carga 5000), solo navegaciones e importadas con URL, y una sola por URL y día.
    pub fn history_view(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut out = Vec::new();
        for e in self.recent_history(Some(limit))? {
            let Some(url) = e.url.as_deref().filter(|u| !u.is_empty()) else {
                continue;
            };
            if !(e.is_navigation() || e.is_import()) {
                continue;
            }
            let day = e.created_at.get(..10).unwrap_or("");
            if seen.insert(format!("{url}-{day}")) {
                out.push(e);
            }
        }
        Ok(out)
    }

    /// Número total de entradas.
    pub fn history_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM history_entries", [], |row| row.get(0))?)
    }

    /// Entradas cuyo host empieza por `prefix` (con o sin `www.`, http o https), de la más reciente a la más
    /// antigua. Es la consulta de la sugerencia «Hostname» de la barra de comandos (Surf la limita a 90 días:
    /// `since_ms = Some(days_ago_ms(90))`, y se queda con la primera).
    pub fn search_history_by_hostname_prefix(
        &self,
        prefix: &str,
        since_ms: Option<i64>,
    ) -> Result<Vec<HistoryEntry>> {
        let mut sql = format!(
            "SELECT {COLUMNS} FROM history_entries WHERE url LIKE ?1 OR url LIKE ?2 OR url LIKE ?3 OR url LIKE ?4"
        );
        let patterns = [
            format!("https://{prefix}%"),
            format!("http://{prefix}%"),
            format!("https://www.{prefix}%"),
            format!("http://www.{prefix}%"),
        ];
        // (Sin paréntesis en los OR, como en Surf: el filtro de fecha solo acota la última alternativa.)
        let mut stmt;
        let rows = match since_ms {
            Some(ms) => {
                sql.push_str(" AND created_at >= datetime(?5, 'unixepoch') ORDER BY created_at DESC");
                stmt = self.conn.prepare(&sql)?;
                stmt.query_map(
                    params![patterns[0], patterns[1], patterns[2], patterns[3], ms as f64 / 1000.0],
                    entry_from_row,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?
            }
            None => {
                sql.push_str(" ORDER BY created_at DESC");
                stmt = self.conn.prepare(&sql)?;
                stmt.query_map(
                    params![patterns[0], patterns[1], patterns[2], patterns[3]],
                    entry_from_row,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?
            }
        };
        Ok(rows)
    }

    /// Busca en el historial por URL y título, una fila por URL, 25 como mucho, con el mismo SQL y el mismo
    /// orden que el backend de Surf (coincidencia exacta en el título, luego en la URL, luego aproximadas;
    /// títulos cortos y URLs más visitadas primero). Es la consulta de la sugerencia «History» de la barra de
    /// comandos (con `since_ms = Some(days_ago_ms(90))`) y del buscador de la vista «History» (sin fecha).
    pub fn search_history(&self, query: &str, since_ms: Option<i64>) -> Result<Vec<HistoryEntry>> {
        let search = query.trim().to_lowercase();
        let pattern = format!("%{search}%");
        let terms: Vec<String> = search
            .split_whitespace()
            .filter(|t| t.len() > 1)
            .map(|t| {
                let chars: Vec<char> = t.chars().collect();
                let stem_len = chars.len().min(std::cmp::max(3, chars.len().saturating_sub(2)));
                format!("%{}%", chars.into_iter().take(stem_len).collect::<String>())
            })
            .collect();
        let since = since_ms.map(|ms| ms as f64 / 1000.0);

        let mut args: Vec<rusqlite::types::Value> = vec![pattern.into()];
        let sql = if terms.is_empty() {
            let mut sql = format!(
                "SELECT {COLUMNS}, COUNT(url) AS url_count FROM history_entries WHERE (url LIKE ?1 OR title LIKE ?1)"
            );
            if let Some(s) = since {
                sql.push_str(" AND created_at >= datetime(?2, 'unixepoch')");
                args.push(s.into());
            }
            sql.push_str(
                " GROUP BY url ORDER BY CASE \
                    WHEN instr(substr(url, instr(url, '://') + 3), ?1) > 0 THEN 1 \
                    WHEN title LIKE ?1 THEN 2 \
                    WHEN url LIKE ?1 THEN 3 \
                    ELSE 4 END, url_count DESC, created_at DESC LIMIT 25",
            );
            sql
        } else {
            let mut sql = format!(
                "SELECT {COLUMNS}, COUNT(url) AS url_count, \
                 CASE WHEN title IS NOT NULL THEN length(title) ELSE 9999 END AS title_length \
                 FROM history_entries WHERE (url LIKE ?1 OR ("
            );
            for (i, term) in terms.iter().enumerate() {
                if i > 0 {
                    sql.push_str(" AND ");
                }
                sql.push_str(&format!("lower(title) LIKE ?{}", i + 2));
                args.push(term.clone().into());
            }
            sql.push_str("))");
            if let Some(s) = since {
                sql.push_str(&format!(
                    " AND created_at >= datetime(?{}, 'unixepoch')",
                    terms.len() + 2
                ));
                args.push(s.into());
            }
            sql.push_str(
                " GROUP BY url ORDER BY CASE \
                    WHEN lower(title) LIKE ?1 THEN 1 \
                    WHEN url LIKE ?1 THEN 2 \
                    ELSE 3 END, title_length ASC, url_count DESC, created_at DESC LIMIT 25",
            );
            sql
        };
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(args.iter()), entry_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Borra una entrada.
    pub fn delete_history_entry(&self, id: &str) -> Result<()> {
        self.require_writable()?;
        self.conn
            .execute("DELETE FROM history_entries WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Borra todo el historial.
    pub fn clear_history(&self) -> Result<()> {
        self.require_writable()?;
        self.conn.execute("DELETE FROM history_entries", [])?;
        Ok(())
    }
}
