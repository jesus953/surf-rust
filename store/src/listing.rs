//! Listados de «Mis cosas» (Oasis): qué se ve en cada vista, en qué orden y con qué filtros.
//!
//! Reglas sacadas del renderer de Surf 0.5.18 (componente `OasisSpace`):
//!
//! * **Library** (`all`): recursos «visibles» + todos los contextos, mezclados por fecha de **creación**
//!   descendente.
//! * **Inbox** (`inbox`): recursos visibles que el usuario no ha metido en ningún contexto, por modificación
//!   descendente.
//! * **Notes** (`notes`): recursos visibles de tipo nota, por modificación descendente.
//! * **Un contexto**: todas sus entradas (recursos y subcontextos) menos las excluidas
//!   (`manually_added = 2`), ordenadas según el `sortBy`/`sortOrder` del contexto (si no hay, por modificación
//!   del recurso, descendente). Aquí **no** se aplica el filtro de visibilidad: lo que está en un contexto se ve.
//!
//! «Visible» = lo que devuelve `SearchResourceTags.NonHiddenDefaultTags()`: etiqueta `deleted = false`, tipo
//! distinto de entrada de historial y de anotación, y **sin** las etiquetas `hideInEverything` ni `silent`
//! (basta con que existan, valgan lo que valgan).

use rusqlite::params_from_iter;

use crate::error::{Error, Result};
use crate::resources::{ResourceItem, TagFilter};
use crate::spaces::{EntryType, Order, SortBy, Space};
use crate::store::Store;
use crate::types::{builtin, is_media_type, resource_type, tag};

/// Vista de «Mis cosas».
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// «Library» (id integrado `all`): todo lo visible, más los contextos.
    Everything,
    /// «Inbox» (id integrado `inbox`): lo visible que no está en ningún contexto.
    Inbox,
    /// «Notes» (id integrado `notes`): las notas visibles.
    Notes,
    /// El contenido de un contexto.
    Space(String),
}

impl Scope {
    /// Convierte un id de contexto (integrado o real) en la vista correspondiente. `all-contexts`,
    /// `pinned-spaces` y `browsing-history` no son listados de recursos y devuelven `None`
    /// (usa [`Store::list_spaces`], [`Store::sorted_spaces`] o [`Store::recent_history`]).
    pub fn from_space_id(id: &str) -> Option<Scope> {
        match id {
            builtin::EVERYTHING => Some(Scope::Everything),
            builtin::INBOX => Some(Scope::Inbox),
            builtin::NOTES => Some(Scope::Notes),
            builtin::ALL_SPACES | builtin::PINNED_SPACES | builtin::BROWSING_HISTORY => None,
            other => Some(Scope::Space(other.to_string())),
        }
    }
}

/// Filtro «por tipo» del botón de filtrar de «Mis cosas» (ids `media`, `notes`, `files`, `links`,
/// `surflets`, `contexts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KindFilter {
    /// «Media»: `image/*`, `video/*`, `audio/*`.
    Media,
    /// «Notes»: solo notas de Surf.
    Notes,
    /// «Files»: lo que no es de Surf (`application/vnd.space.*`) ni imagen/vídeo/audio.
    Files,
    /// «Links»: todo lo que empieza por `application/vnd.space.` — enlaces, artículos, publicaciones… **y
    /// también las notas**, porque su tipo tiene ese prefijo. Es lo que hace Surf.
    Links,
    /// «Surflets»: código generado por la IA (`savedWithAction = generated`).
    Surflets,
    /// «Contexts»: solo contextos (subcontextos dentro de un contexto).
    Contexts,
}

impl KindFilter {
    /// Id del filtro en el renderer.
    pub fn id(self) -> &'static str {
        match self {
            KindFilter::Media => "media",
            KindFilter::Notes => "notes",
            KindFilter::Files => "files",
            KindFilter::Links => "links",
            KindFilter::Surflets => "surflets",
            KindFilter::Contexts => "contexts",
        }
    }

    /// Los seis filtros en el orden del menú de Surf.
    pub const ALL: [KindFilter; 6] = [
        KindFilter::Links,
        KindFilter::Media,
        KindFilter::Notes,
        KindFilter::Surflets,
        KindFilter::Files,
        KindFilter::Contexts,
    ];

    /// ¿Pasa el filtro un recurso de ese tipo? (`is_surflet` solo importa para [`KindFilter::Surflets`]).
    pub fn matches(self, resource_type: &str, is_surflet: bool) -> bool {
        match self {
            KindFilter::Media => is_media_type(resource_type),
            KindFilter::Notes => resource_type == resource_type::NOTE,
            KindFilter::Files => {
                !resource_type.starts_with(resource_type::SPACE_PREFIX) && !is_media_type(resource_type)
            }
            KindFilter::Links => resource_type.starts_with(resource_type::SPACE_PREFIX),
            KindFilter::Surflets => is_surflet,
            KindFilter::Contexts => false,
        }
    }

    /// La misma condición en SQL sobre el alias `r` de `resources`.
    fn sql(self) -> &'static str {
        match self {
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
        }
    }
}

/// Opciones de [`Store::list`].
#[derive(Debug, Clone)]
pub struct ListOptions {
    /// Vista.
    pub scope: Scope,
    /// Filtro por tipo (`None` = todo).
    pub kind: Option<KindFilter>,
    /// Máximo de elementos (`None` = todos).
    pub limit: Option<usize>,
    /// Elementos que saltarse.
    pub offset: usize,
    /// Calcular los datos de tarjeta de cada recurso (lee los ficheros; más lento).
    pub load_previews: bool,
    /// Solo para [`Scope::Space`]: criterio de orden. `None` = el del contexto (`sortBy`) o, si no tiene, por
    /// modificación del recurso.
    pub sort_by: Option<SortBy>,
    /// Solo para [`Scope::Space`]: sentido. `None` = el del contexto (`sortOrder`) o descendente.
    pub order: Option<Order>,
    /// Incluir las anotaciones (Surf las oculta salvo con el ajuste `show_annotations_in_oasis`).
    pub include_annotations: bool,
}

impl ListOptions {
    /// Opciones por defecto para una vista: sin filtro, sin límite, sin tarjetas.
    pub fn new(scope: Scope) -> ListOptions {
        ListOptions {
            scope,
            kind: None,
            limit: None,
            offset: 0,
            load_previews: false,
            sort_by: None,
            order: None,
            include_annotations: false,
        }
    }
    /// «Library».
    pub fn everything() -> ListOptions {
        Self::new(Scope::Everything)
    }
    /// «Inbox».
    pub fn inbox() -> ListOptions {
        Self::new(Scope::Inbox)
    }
    /// «Notes».
    pub fn notes() -> ListOptions {
        Self::new(Scope::Notes)
    }
    /// Un contexto.
    pub fn space(space_id: &str) -> ListOptions {
        Self::new(Scope::Space(space_id.to_string()))
    }
    /// Pone el filtro por tipo.
    pub fn kind(mut self, kind: KindFilter) -> ListOptions {
        self.kind = Some(kind);
        self
    }
    /// Pone la paginación.
    pub fn page(mut self, limit: usize, offset: usize) -> ListOptions {
        self.limit = Some(limit);
        self.offset = offset;
        self
    }
    /// Pide también los datos de tarjeta.
    pub fn with_previews(mut self) -> ListOptions {
        self.load_previews = true;
        self
    }
}

/// Un elemento de un listado: recurso o contexto.
#[derive(Debug, Clone)]
pub enum Entry {
    /// Un recurso.
    Resource(Box<ResourceItem>),
    /// Un contexto (en «Library») o subcontexto (dentro de un contexto).
    Space(Box<Space>),
}

impl Entry {
    /// Id del recurso o del contexto.
    pub fn id(&self) -> &str {
        match self {
            Entry::Resource(r) => &r.id,
            Entry::Space(s) => &s.id,
        }
    }
    /// El recurso, si lo es.
    pub fn as_resource(&self) -> Option<&ResourceItem> {
        match self {
            Entry::Resource(r) => Some(r),
            Entry::Space(_) => None,
        }
    }
    /// El contexto, si lo es.
    pub fn as_space(&self) -> Option<&Space> {
        match self {
            Entry::Space(s) => Some(s),
            Entry::Resource(_) => None,
        }
    }
}

/// Una página de resultados.
#[derive(Debug, Clone)]
pub struct Page<T> {
    /// Elementos de esta página, en orden.
    pub items: Vec<T>,
    /// Total de elementos que cumplen el filtro (sin paginar).
    pub total: usize,
    /// Desplazamiento pedido.
    pub offset: usize,
    /// Límite pedido.
    pub limit: Option<usize>,
}

impl<T> Page<T> {
    /// `true` si quedan elementos después de esta página.
    pub fn has_more(&self) -> bool {
        self.offset + self.items.len() < self.total
    }
}

/// Condición «visible» sobre el alias `r` (ver la documentación del módulo).
fn visible_sql(include_annotations: bool, out_params: &mut Vec<String>) -> String {
    TagFilter::non_hidden_defaults(!include_annotations)
        .iter()
        .map(|f| f.sql(out_params))
        .chain(std::iter::once("r.deleted = 0".to_string()))
        .collect::<Vec<_>>()
        .join(" AND ")
}

const SPACE_NOT_TEMP: &str =
    "(CASE WHEN json_valid(s.name) THEN json_extract(s.name, '$.folderName') ELSE s.name END) IS NOT '.tempspace'";

fn limit_clause(limit: Option<usize>, offset: usize) -> String {
    match (limit, offset) {
        (Some(l), o) => format!(" LIMIT {l} OFFSET {o}"),
        (None, 0) => String::new(),
        (None, o) => format!(" LIMIT -1 OFFSET {o}"),
    }
}

impl Store {
    /// Lista una vista de «Mis cosas» tal y como la muestra Surf (ver la documentación del módulo
    /// [`crate::listing`]). En «Library» y dentro de un contexto pueden venir contextos mezclados con los
    /// recursos; para quedarte solo con recursos usa [`Store::list_resources`].
    pub fn list(&self, opts: &ListOptions) -> Result<Page<Entry>> {
        self.list_impl(opts, true)
    }

    /// Como [`Store::list`] pero solo con recursos (los contextos no cuentan ni para el total ni para la
    /// paginación).
    pub fn list_resources(&self, opts: &ListOptions) -> Result<Page<ResourceItem>> {
        let page = self.list_impl(opts, false)?;
        Ok(Page {
            items: page
                .items
                .into_iter()
                .filter_map(|e| match e {
                    Entry::Resource(r) => Some(*r),
                    Entry::Space(_) => None,
                })
                .collect(),
            total: page.total,
            offset: page.offset,
            limit: page.limit,
        })
    }

    /// Cuántos recursos visibles hay de cada grupo en una vista: `(filtro, cuántos)` para Media, Notes, Files
    /// y Links, en ese orden. Recuerda que «Links» incluye las notas.
    pub fn count_by_kind(&self, scope: &Scope) -> Result<Vec<(KindFilter, usize)>> {
        let mut out = Vec::new();
        for kind in [
            KindFilter::Media,
            KindFilter::Notes,
            KindFilter::Files,
            KindFilter::Links,
        ] {
            let mut opts = ListOptions::new(scope.clone()).kind(kind);
            opts.limit = Some(0);
            out.push((kind, self.list_impl(&opts, false)?.total));
        }
        Ok(out)
    }

    fn list_impl(&self, opts: &ListOptions, with_spaces: bool) -> Result<Page<Entry>> {
        match &opts.scope {
            Scope::Space(space_id) => self.list_space(space_id, opts, with_spaces),
            scope => self.list_builtin(scope, opts, with_spaces),
        }
    }

    fn list_builtin(&self, scope: &Scope, opts: &ListOptions, with_spaces: bool) -> Result<Page<Entry>> {
        let mut sql_params: Vec<String> = Vec::new();
        let mut cond = visible_sql(opts.include_annotations, &mut sql_params);
        match scope {
            Scope::Inbox => cond.push_str(
                " AND r.id NOT IN (SELECT resource_id FROM space_entries WHERE manually_added = 1)",
            ),
            Scope::Notes => {
                cond.push_str(&format!(" AND {}", TagFilter::eq(tag::TYPE, resource_type::NOTE).sql(&mut sql_params)));
            }
            _ => {}
        }
        if let Some(kind) = opts.kind {
            cond.push_str(" AND ");
            cond.push_str(kind.sql());
        }

        // Solo «Library» mezcla contextos, y solo sin filtro de tipo (o con el filtro «Contexts»).
        let spaces_only = *scope == Scope::Everything && opts.kind == Some(KindFilter::Contexts);
        let mix_spaces = *scope == Scope::Everything && with_spaces && (opts.kind.is_none() || spaces_only);

        let resources_sql = format!(
            "SELECT r.id AS id, 'resource' AS item_type, r.created_at AS created_at, r.updated_at AS updated_at \
             FROM resources r WHERE {cond}"
        );
        let spaces_sql = format!(
            "SELECT s.id AS id, 'space' AS item_type, s.created_at AS created_at, s.updated_at AS updated_at \
             FROM spaces s WHERE {SPACE_NOT_TEMP}"
        );
        let (base, base_params): (String, Vec<String>) = if spaces_only {
            if with_spaces {
                (spaces_sql, Vec::new())
            } else {
                (format!("{resources_sql} AND 0"), sql_params)
            }
        } else if mix_spaces {
            (format!("{resources_sql} UNION ALL {spaces_sql}"), sql_params)
        } else {
            (resources_sql, sql_params)
        };
        let order = match scope {
            Scope::Everything => "created_at DESC, id DESC",
            _ => "updated_at DESC, id DESC",
        };

        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM ({base})"),
            params_from_iter(base_params.iter()),
            |row| row.get(0),
        )?;
        let sql = format!(
            "SELECT id, item_type FROM ({base}) ORDER BY {order}{}",
            limit_clause(opts.limit, opts.offset)
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows: Vec<(String, String)> = stmt
            .query_map(params_from_iter(base_params.iter()), |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;

        let items = self.materialize(rows, opts.load_previews)?;
        Ok(Page {
            items,
            total: total as usize,
            offset: opts.offset,
            limit: opts.limit,
        })
    }

    fn list_space(&self, space_id: &str, opts: &ListOptions, with_spaces: bool) -> Result<Page<Entry>> {
        if builtin::is_builtin(space_id) {
            return match Scope::from_space_id(space_id) {
                Some(scope @ (Scope::Everything | Scope::Inbox | Scope::Notes)) => {
                    self.list_builtin(&scope, opts, with_spaces)
                }
                _ => Err(Error::Invalid(format!(
                    "`{space_id}` no es un listado de recursos"
                ))),
            };
        }
        let space = self
            .get_space(space_id)?
            .ok_or_else(|| Error::NotFound(format!("contexto {space_id}")))?;
        let sort_by = opts
            .sort_by
            .or_else(|| space.data.sort_by())
            .unwrap_or(SortBy::Updated);
        let order = opts
            .order
            .or_else(|| space.data.sort_order())
            .unwrap_or(Order::Desc);

        let entries = self.space_entries(space_id, Some(sort_by), order, None)?;
        // Para el filtro «Surflets» hace falta mirar una etiqueta.
        let surflets: Vec<String> = if opts.kind == Some(KindFilter::Surflets) {
            let mut stmt = self.conn.prepare(
                "SELECT se.resource_id FROM space_entries se JOIN resource_tags t ON t.resource_id = se.resource_id \
                 WHERE se.space_id = ?1 AND t.tag_name = 'savedWithAction' AND t.tag_value = 'generated'",
            )?;
            let ids = stmt
                .query_map([space_id], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            ids
        } else {
            Vec::new()
        };

        let mut seen: Vec<(String, EntryType)> = Vec::new();
        let mut rows: Vec<(String, String)> = Vec::new();
        for e in entries {
            if e.is_blacklisted() {
                continue;
            }
            let keep = match (e.entry_type, opts.kind) {
                (EntryType::Space, None) => with_spaces,
                (EntryType::Space, Some(KindFilter::Contexts)) => with_spaces,
                (EntryType::Space, Some(_)) => false,
                (EntryType::Resource, Some(KindFilter::Contexts)) => false,
                (EntryType::Resource, None) => e.resource_type.is_some(),
                (EntryType::Resource, Some(kind)) => match &e.resource_type {
                    Some(t) => kind.matches(t, surflets.contains(&e.entry_id)),
                    None => false,
                },
            };
            if !keep {
                continue;
            }
            let key = (e.entry_id.clone(), e.entry_type);
            if seen.contains(&key) {
                continue; // mismo recurso con dos entradas (a mano + IA): una sola tarjeta
            }
            seen.push(key);
            rows.push((
                e.entry_id,
                match e.entry_type {
                    EntryType::Resource => "resource".to_string(),
                    EntryType::Space => "space".to_string(),
                },
            ));
        }
        let total = rows.len();
        let page_rows: Vec<(String, String)> = rows
            .into_iter()
            .skip(opts.offset)
            .take(opts.limit.unwrap_or(usize::MAX))
            .collect();
        let items = self.materialize(page_rows, opts.load_previews)?;
        Ok(Page {
            items,
            total,
            offset: opts.offset,
            limit: opts.limit,
        })
    }

    /// Convierte pares `(id, 'resource' | 'space')` en entradas completas, conservando el orden.
    fn materialize(&self, rows: Vec<(String, String)>, load_previews: bool) -> Result<Vec<Entry>> {
        let resource_ids: Vec<String> = rows
            .iter()
            .filter(|(_, t)| t == "resource")
            .map(|(id, _)| id.clone())
            .collect();
        let mut resources: std::collections::HashMap<String, ResourceItem> = self
            .hydrate(&resource_ids, load_previews)?
            .into_iter()
            .map(|r| (r.id.clone(), r))
            .collect();
        let has_spaces = rows.iter().any(|(_, t)| t == "space");
        let mut spaces: std::collections::HashMap<String, Space> = if has_spaces {
            self.list_spaces_raw()?
                .into_iter()
                .map(|s| (s.id.clone(), s))
                .collect()
        } else {
            Default::default()
        };
        let mut out = Vec::with_capacity(rows.len());
        for (id, item_type) in rows {
            if item_type == "space" {
                if let Some(s) = spaces.remove(&id) {
                    out.push(Entry::Space(Box::new(s)));
                }
            } else if let Some(r) = resources.remove(&id) {
                out.push(Entry::Resource(Box::new(r)));
            }
        }
        Ok(out)
    }
}
