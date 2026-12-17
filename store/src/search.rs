//! Búsqueda de texto completo sobre las tablas FTS5 de Surf (`resource_metadata` y `resource_text_content`,
//! las dos con tokenizador *trigram*).
//!
//! Como en Surf: cada palabra de la consulta se busca como frase literal (todas deben aparecer); primero en
//! los metadatos (`name`, `user_context`, `alt`) y después en el contenido; un recurso sale una sola vez.
//! Con *trigram*, **las palabras de menos de 3 caracteres no encuentran nada**; `SearchOptions::short_fallback`
//! permite suplirlo con un `LIKE` (extensión propia, desactivada por defecto).

use rusqlite::params_from_iter;

use crate::error::Result;
use crate::listing::KindFilter;
use crate::resources::{ResourceItem, TagFilter, TagOp};
use crate::spaces::Space;
use crate::store::Store;
use crate::types::{resource_type, tag};

/// Dónde se encontró la coincidencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchEngine {
    /// En los metadatos (nombre, contexto del usuario, texto alternativo).
    KeywordMetadata,
    /// En el texto del contenido.
    KeywordContent,
}

/// Un resultado de búsqueda.
#[derive(Debug, Clone)]
pub struct SearchHit {
    /// El recurso, con la misma forma que en los listados.
    pub resource: ResourceItem,
    /// Dónde coincidió.
    pub engine: SearchEngine,
}

/// Opciones de [`Store::search`].
#[derive(Debug, Clone)]
pub struct SearchOptions {
    /// Limitar a los recursos de un contexto.
    pub space_id: Option<String>,
    /// Filtros por etiqueta. `None` = los de Surf: lo visible en «Mis cosas» si la búsqueda es global, o
    /// `deleted=false`, no historial y sin `silent` si es dentro de un contexto.
    pub filters: Option<Vec<TagFilter>>,
    /// Filtro por tipo.
    pub kind: Option<KindFilter>,
    /// Máximo de resultados por motor (Surf usa 100).
    pub limit: usize,
    /// Calcular los datos de tarjeta.
    pub load_previews: bool,
    /// Buscar con `LIKE` las consultas con alguna palabra de menos de 3 caracteres (Surf no devuelve nada).
    pub short_fallback: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        SearchOptions {
            space_id: None,
            filters: None,
            kind: None,
            limit: 100,
            load_previews: false,
            short_fallback: false,
        }
    }
}

/// Resultado completo de una búsqueda: recursos y contextos cuyo nombre coincide.
#[derive(Debug, Clone, Default)]
pub struct SearchResults {
    /// Recursos, primero las coincidencias en metadatos y luego en contenido, cada grupo por relevancia.
    pub resources: Vec<SearchHit>,
    /// Contextos cuyo nombre contiene la consulta (subcontextos, si la búsqueda es dentro de un contexto).
    pub spaces: Vec<Space>,
}

/// Convierte la consulta del usuario en una expresión FTS5 segura: cada palabra entre comillas.
pub(crate) fn escape_fts_query(keyword: &str) -> String {
    keyword
        .replace('"', "\"\"")
        .split_whitespace()
        .map(|token| format!("\"{token}\""))
        .collect::<Vec<_>>()
        .join(" ")
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

impl Store {
    /// Busca recursos y contextos. Ver la documentación del módulo [`crate::search`].
    pub fn search(&self, query: &str, opts: &SearchOptions) -> Result<SearchResults> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(SearchResults::default());
        }
        let filters = opts.filters.clone().unwrap_or_else(|| {
            if opts.space_id.is_some() {
                vec![
                    TagFilter::deleted(false),
                    TagFilter::resource_type(resource_type::HISTORY_ENTRY, TagOp::Ne),
                    TagFilter::not_exists(tag::SILENT),
                ]
            } else {
                TagFilter::non_hidden_defaults(true)
            }
        });

        let mut cond_params: Vec<String> = Vec::new();
        let mut conds: Vec<String> = filters.iter().map(|f| f.sql(&mut cond_params)).collect();
        // Surf descarta los tipos «….ignore».
        conds.push("r.resource_type NOT LIKE '%.ignore'".to_string());
        if let Some(kind) = opts.kind {
            if let Some(sql) = kind_sql(kind) {
                conds.push(sql.to_string());
            }
        }
        if let Some(space_id) = &opts.space_id {
            conds.push("r.id IN (SELECT resource_id FROM space_entries WHERE space_id = ?)".to_string());
            cond_params.push(space_id.clone());
        }
        let cond = conds.join(" AND ");

        let tokens: Vec<&str> = query.split_whitespace().collect();
        let too_short = tokens.iter().any(|t| t.chars().count() < 3);

        let mut found: Vec<(String, SearchEngine)> = Vec::new();
        let push = |ids: Vec<String>, engine: SearchEngine, found: &mut Vec<(String, SearchEngine)>| {
            for id in ids {
                if !found.iter().any(|(x, _)| *x == id) {
                    found.push((id, engine));
                }
            }
        };

        if too_short && opts.short_fallback {
            // Extensión: todas las palabras como subcadena (sin distinguir mayúsculas ASCII).
            let mut meta_conds = Vec::new();
            let mut content_conds = Vec::new();
            let mut like_params: Vec<String> = Vec::new();
            for t in &tokens {
                like_params.push(format!("%{}%", escape_like(t)));
                meta_conds.push(
                    "(m.name LIKE ? ESCAPE '\\' OR m.user_context LIKE ? ESCAPE '\\' OR m.alt LIKE ? ESCAPE '\\')",
                );
                content_conds.push("c.content LIKE ? ESCAPE '\\'");
            }
            let mut meta_params: Vec<String> = Vec::new();
            for p in &like_params {
                meta_params.extend([p.clone(), p.clone(), p.clone()]);
            }
            meta_params.extend(cond_params.iter().cloned());
            let sql = format!(
                "SELECT r.id FROM resource_metadata m JOIN resources r ON r.id = m.resource_id \
                 WHERE {} AND {cond} ORDER BY r.updated_at DESC LIMIT {}",
                meta_conds.join(" AND "),
                opts.limit
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let ids: Vec<String> = stmt
                .query_map(params_from_iter(meta_params.iter()), |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            push(ids, SearchEngine::KeywordMetadata, &mut found);

            let mut content_params = like_params.clone();
            content_params.extend(cond_params.iter().cloned());
            let sql = format!(
                "SELECT DISTINCT r.id FROM resource_text_content c JOIN resources r ON r.id = c.resource_id \
                 WHERE {} AND {cond} ORDER BY r.updated_at DESC LIMIT {}",
                content_conds.join(" AND "),
                opts.limit
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let ids: Vec<String> = stmt
                .query_map(params_from_iter(content_params.iter()), |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            push(ids, SearchEngine::KeywordContent, &mut found);
        } else if !too_short {
            let escaped = escape_fts_query(query);

            let mut meta_params = vec![format!("{{name user_context alt}}: {escaped}")];
            meta_params.extend(cond_params.iter().cloned());
            let sql = format!(
                "SELECT r.id FROM resource_metadata JOIN resources r ON r.id = resource_metadata.resource_id \
                 WHERE resource_metadata MATCH ? AND {cond} ORDER BY rank LIMIT {}",
                opts.limit
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let ids: Vec<String> = stmt
                .query_map(params_from_iter(meta_params.iter()), |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            push(ids, SearchEngine::KeywordMetadata, &mut found);

            let mut content_params = vec![escaped];
            content_params.extend(cond_params.iter().cloned());
            let sql = format!(
                "SELECT r.id FROM resource_text_content JOIN resources r ON r.id = resource_text_content.resource_id \
                 WHERE resource_text_content MATCH ? AND {cond} ORDER BY rank LIMIT {}",
                opts.limit
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let ids: Vec<String> = stmt
                .query_map(params_from_iter(content_params.iter()), |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            push(ids, SearchEngine::KeywordContent, &mut found);
        }

        let ids: Vec<String> = found.iter().map(|(id, _)| id.clone()).collect();
        let items = self.hydrate(&ids, opts.load_previews)?;
        let resources = items
            .into_iter()
            .map(|resource| {
                let engine = found
                    .iter()
                    .find(|(id, _)| *id == resource.id)
                    .map(|(_, e)| *e)
                    .unwrap_or(SearchEngine::KeywordMetadata);
                SearchHit { resource, engine }
            })
            .collect();

        let spaces = match &opts.space_id {
            Some(parent) => self
                .search_spaces(query)?
                .into_iter()
                .filter(|s| s.parent_space_ids.contains(parent))
                .collect(),
            None => self.search_spaces(query)?,
        };
        Ok(SearchResults { resources, spaces })
    }

    /// Atajo: busca en todo lo visible de «Mis cosas» y devuelve solo los recursos.
    pub fn search_resources(&self, query: &str) -> Result<Vec<ResourceItem>> {
        Ok(self
            .search(query, &SearchOptions::default())?
            .resources
            .into_iter()
            .map(|h| h.resource)
            .collect())
    }
}

fn kind_sql(kind: KindFilter) -> Option<&'static str> {
    Some(match kind {
        KindFilter::Media => "substr(r.resource_type, 1, 6) IN ('image/', 'video/', 'audio/')",
        KindFilter::Notes => "r.resource_type = 'application/vnd.space.document.space-note'",
        KindFilter::Files => {
            "(substr(r.resource_type, 1, 22) != 'application/vnd.space.' \
             AND substr(r.resource_type, 1, 6) NOT IN ('image/', 'video/', 'audio/'))"
        }
        KindFilter::Links => "substr(r.resource_type, 1, 22) = 'application/vnd.space.'",
        KindFilter::Surflets => {
            "EXISTS (SELECT 1 FROM resource_tags t WHERE t.resource_id = r.id \
             AND t.tag_name = 'savedWithAction' AND t.tag_value = 'generated')"
        }
        KindFilter::Contexts => "0",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapa() {
        assert_eq!(escape_fts_query("hola mundo"), "\"hola\" \"mundo\"");
        assert_eq!(escape_fts_query("di \"algo\""), "\"di\" \"\"\"algo\"\"\"");
        assert_eq!(escape_fts_query("a OR b*"), "\"a\" \"OR\" \"b*\"");
    }
}
