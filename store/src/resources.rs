//! Recursos: lectura, etiquetas, metadatos, creación y borrado.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use rusqlite::{params, params_from_iter, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::preview::Preview;
use crate::store::{placeholders, Store};
use crate::types::{resource_type, tag, Kind};
use crate::{text, time, urls};

/// Una etiqueta de un recurso (`resource_tags`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// Id de la fila.
    pub id: String,
    /// Nombre (ver [`crate::tag`]).
    pub name: String,
    /// Valor (siempre texto; los booleanos son `"true"`/`"false"`).
    pub value: String,
}

/// Las etiquetas de un recurso. Un mismo nombre puede repetirse (p. ej. `linkedChat`, `hashtag`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tags(pub Vec<Tag>);

impl Tags {
    /// Primer valor de la etiqueta `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|t| t.name == name)
            .map(|t| t.value.as_str())
    }

    /// Todos los valores de la etiqueta `name`.
    pub fn all(&self, name: &str) -> Vec<&str> {
        self.0
            .iter()
            .filter(|t| t.name == name)
            .map(|t| t.value.as_str())
            .collect()
    }

    /// `true` si existe alguna etiqueta con ese nombre (sea cual sea su valor).
    pub fn has(&self, name: &str) -> bool {
        self.0.iter().any(|t| t.name == name)
    }

    /// `true` si existe la etiqueta con el valor exacto `value`.
    pub fn has_value(&self, name: &str, value: &str) -> bool {
        self.0.iter().any(|t| t.name == name && t.value == value)
    }

    /// Las etiquetas como mapa nombre → valores.
    pub fn to_map(&self) -> BTreeMap<String, Vec<String>> {
        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for t in &self.0 {
            map.entry(t.name.clone()).or_default().push(t.value.clone());
        }
        map
    }

    /// Itera las etiquetas.
    pub fn iter(&self) -> std::slice::Iter<'_, Tag> {
        self.0.iter()
    }

    /// Número de etiquetas.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// `true` si no hay etiquetas.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Un recurso con sus metadatos y etiquetas: lo que Surf llama «composite resource».
#[derive(Debug, Clone)]
pub struct ResourceItem {
    /// Id (UUID v4).
    pub id: String,
    /// Tipo (`resources.resource_type`, ver [`crate::resource_type`]).
    pub resource_type: String,
    /// Grupo de «Mis cosas» al que pertenece.
    pub kind: Kind,
    /// Nombre o título (`resource_metadata.name`). Puede estar vacío (notas sin título, capturas…).
    pub name: String,
    /// Origen (`resource_metadata.source_uri`): URL de la página o de la descarga. Vacío en las notas.
    pub source_uri: String,
    /// Texto alternativo (`resource_metadata.alt`). Casi siempre vacío.
    pub alt: String,
    /// Contexto del usuario (`resource_metadata.user_context`): la descripción que Surf muestra en la tarjeta
    /// de los elementos que vienen de una fuente RSS.
    pub user_context: String,
    /// Id de la fila de `resource_metadata` (`None` si el recurso no tiene metadatos).
    pub metadata_id: Option<String>,
    /// Etiquetas.
    pub tags: Tags,
    /// Fecha de creación, tal cual está en la base de datos (ver [`crate::time`]).
    pub created_at: String,
    /// Fecha de modificación, tal cual está en la base de datos.
    pub updated_at: String,
    /// Columna `resources.deleted` (Surf borra las filas de verdad; siempre `false` en la práctica).
    pub deleted: bool,
    /// `resources.resource_path` tal cual: la ruta absoluta que escribió Surf (¡la del perfil original!).
    pub stored_path: String,
    /// Ruta real del fichero de contenido dentro del perfil abierto (`resources/<id>`). Puede no existir.
    pub path: PathBuf,
    /// Contextos a los que el usuario lo añadió (`space_entries` con `manually_added = 1`).
    pub space_ids: Vec<String>,
    /// Datos de la tarjeta. Solo se rellena si se pidió (`ListOptions::load_previews`) o con
    /// [`Store::resource_preview`].
    pub preview: Option<Preview>,
}

impl ResourceItem {
    /// URL del recurso: la etiqueta `canonicalUrl` o, si no hay, `source_uri`.
    pub fn url(&self) -> Option<&str> {
        match self.tags.get(tag::CANONICAL_URL) {
            Some(u) if !u.is_empty() => Some(u),
            _ if !self.source_uri.is_empty() => Some(self.source_uri.as_str()),
            _ => None,
        }
    }

    /// Host de [`ResourceItem::url`].
    pub fn hostname(&self) -> Option<String> {
        self.url().and_then(urls::hostname)
    }

    /// `true` si Surf lo oculta de «Mis cosas» (tiene la etiqueta `silent` o `hideInEverything`).
    pub fn is_hidden(&self) -> bool {
        self.tags.has(tag::SILENT) || self.tags.has(tag::HIDE_IN_EVERYTHING)
    }

    /// `true` si es código generado por la IA («surflet»): `savedWithAction = generated`.
    pub fn is_surflet(&self) -> bool {
        self.tags.has_value(tag::SAVED_WITH_ACTION, "generated")
    }

    /// `true` si es una nota de Surf.
    pub fn is_note(&self) -> bool {
        self.resource_type == resource_type::NOTE
    }

    /// Id del recurso-imagen que sirve de miniatura (`previewImageResource`).
    pub fn preview_image_resource(&self) -> Option<&str> {
        self.tags.get(tag::PREVIEW_IMAGE_RESOURCE)
    }

    /// Fecha de creación interpretada.
    pub fn created(&self) -> Option<DateTime<Utc>> {
        time::parse(&self.created_at)
    }

    /// Fecha de modificación interpretada.
    pub fn updated(&self) -> Option<DateTime<Utc>> {
        time::parse(&self.updated_at)
    }

    /// `true` si el fichero de contenido existe en el perfil abierto.
    pub fn file_exists(&self) -> bool {
        self.path.is_file()
    }
}

/// Datos para crear un recurso con [`Store::create_resource`].
#[derive(Debug, Clone, Default)]
pub struct NewResource {
    /// Tipo (`image/png`, `application/vnd.space.link`…).
    pub resource_type: String,
    /// Nombre o título.
    pub name: String,
    /// URL de origen (vacía si no tiene).
    pub source_uri: String,
    /// Texto alternativo.
    pub alt: String,
    /// Contexto del usuario.
    pub user_context: String,
    /// Etiquetas `(nombre, valor)`. No pueden usarse `deleted` ni `type` (las pone el backend).
    pub tags: Vec<(String, String)>,
    /// Contenido del fichero. `None` crea el recurso sin fichero (se puede escribir después).
    pub data: Option<Vec<u8>>,
}

/// Operador de un filtro por etiqueta, como los de Surf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagOp {
    /// Tiene la etiqueta con ese valor exacto.
    Eq,
    /// Tiene la etiqueta con un valor distinto.
    Ne,
    /// Tiene la etiqueta y su valor empieza por el dado (`LIKE 'valor%'`).
    Prefix,
    /// Tiene la etiqueta y su valor termina por el dado.
    Suffix,
    /// No tiene ninguna etiqueta con ese nombre (el valor se ignora).
    NotExists,
    /// Tiene la etiqueta y su valor no empieza por el dado.
    NePrefix,
    /// Tiene la etiqueta y su valor no termina por el dado.
    NeSuffix,
}

/// Filtro por etiqueta. Varios filtros se combinan con «y» (Surf hace un `INTERSECT` por filtro).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagFilter {
    /// Nombre de la etiqueta.
    pub name: String,
    /// Valor con el que comparar.
    pub value: String,
    /// Operador.
    pub op: TagOp,
}

impl TagFilter {
    /// Filtro genérico.
    pub fn new(name: &str, value: &str, op: TagOp) -> TagFilter {
        TagFilter {
            name: name.to_string(),
            value: value.to_string(),
            op,
        }
    }
    /// `name = value`.
    pub fn eq(name: &str, value: &str) -> TagFilter {
        Self::new(name, value, TagOp::Eq)
    }
    /// No existe la etiqueta `name`.
    pub fn not_exists(name: &str) -> TagFilter {
        Self::new(name, "", TagOp::NotExists)
    }
    /// `deleted = <deleted>`.
    pub fn deleted(deleted: bool) -> TagFilter {
        Self::eq(tag::DELETED, if deleted { "true" } else { "false" })
    }
    /// Filtro sobre la etiqueta `type`.
    pub fn resource_type(value: &str, op: TagOp) -> TagFilter {
        Self::new(tag::TYPE, value, op)
    }

    /// Los filtros con los que Surf lista «lo visible» (`SearchResourceTags.NonHiddenDefaultTags`):
    /// no borrado, no es entrada de historial, sin `hideInEverything`, sin `silent` y, salvo que se pida lo
    /// contrario, no es una anotación.
    pub fn non_hidden_defaults(exclude_annotations: bool) -> Vec<TagFilter> {
        let mut v = vec![
            Self::deleted(false),
            Self::resource_type(resource_type::HISTORY_ENTRY, TagOp::Ne),
            Self::not_exists(tag::HIDE_IN_EVERYTHING),
            Self::not_exists(tag::SILENT),
        ];
        if exclude_annotations {
            v.push(Self::resource_type(resource_type::ANNOTATION, TagOp::Ne));
        }
        v
    }

    /// Condición SQL sobre el alias `r` de `resources` y sus parámetros.
    pub(crate) fn sql(&self, out_params: &mut Vec<String>) -> String {
        let exists = |cmp: &str| {
            format!(
                "EXISTS (SELECT 1 FROM resource_tags t WHERE t.resource_id = r.id AND t.tag_name = ? AND t.tag_value {cmp} ?)"
            )
        };
        match self.op {
            TagOp::Eq => {
                out_params.push(self.name.clone());
                out_params.push(self.value.clone());
                exists("=")
            }
            TagOp::Ne => {
                out_params.push(self.name.clone());
                out_params.push(self.value.clone());
                exists("!=")
            }
            TagOp::Prefix => {
                out_params.push(self.name.clone());
                out_params.push(format!("{}%", self.value));
                exists("LIKE")
            }
            TagOp::Suffix => {
                out_params.push(self.name.clone());
                out_params.push(format!("%{}", self.value));
                exists("LIKE")
            }
            TagOp::NePrefix => {
                out_params.push(self.name.clone());
                out_params.push(format!("{}%", self.value));
                exists("NOT LIKE")
            }
            TagOp::NeSuffix => {
                out_params.push(self.name.clone());
                out_params.push(format!("%{}", self.value));
                exists("NOT LIKE")
            }
            TagOp::NotExists => {
                out_params.push(self.name.clone());
                // Como en Surf, el recurso debe tener alguna etiqueta (todas tienen `type` y `deleted`).
                "(NOT EXISTS (SELECT 1 FROM resource_tags t WHERE t.resource_id = r.id AND t.tag_name = ?) \
                 AND EXISTS (SELECT 1 FROM resource_tags t WHERE t.resource_id = r.id))"
                    .to_string()
            }
        }
    }
}

/// Restricción por contexto de [`Store::list_resource_ids_by_tags`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceFilter {
    /// Sin restricción.
    Any,
    /// Solo recursos que el usuario no ha metido en ningún contexto (la «Inbox» de Surf).
    NotInAnySpace,
    /// Solo recursos con entrada en ese contexto.
    InSpace(String),
}

/// Extrae el nombre de fichero de una ruta guardada por Surf, venga con `\` (Windows) o con `/`.
pub(crate) fn file_name_of(stored: &str) -> &str {
    stored
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(stored)
}

struct RawResource {
    id: String,
    resource_path: String,
    resource_type: String,
    created_at: String,
    updated_at: String,
    deleted: i64,
}

impl Store {
    /// Ruta real del fichero de un recurso dentro del perfil abierto.
    ///
    /// `resources.resource_path` guarda la ruta absoluta del perfil donde Surf creó el recurso; aquí solo se
    /// aprovecha su nombre de fichero (en 0.5.18 es el id, sin extensión) y se resuelve contra
    /// [`Store::resources_dir`], de modo que una copia del perfil nunca apunta al original.
    pub fn resource_file_path(&self, id: &str, stored_path: &str) -> PathBuf {
        let name = file_name_of(stored_path);
        if !name.is_empty() && name != "." && name != ".." && name != "__dummy" && name != id {
            let candidate = self.resources_dir().join(name);
            if candidate.is_file() {
                return candidate;
            }
        }
        self.resources_dir().join(id)
    }

    fn raw_resources(&self, ids: &[String]) -> Result<HashMap<String, RawResource>> {
        let mut map = HashMap::with_capacity(ids.len());
        for chunk in ids.chunks(500) {
            let sql = format!(
                "SELECT id, resource_path, resource_type, created_at, updated_at, deleted FROM resources WHERE id IN ({})",
                placeholders(chunk.len())
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |row| {
                Ok(RawResource {
                    id: row.get(0)?,
                    resource_path: row.get(1)?,
                    resource_type: row.get(2)?,
                    created_at: row.get(3)?,
                    updated_at: row.get(4)?,
                    deleted: row.get(5)?,
                })
            })?;
            for r in rows {
                let r = r?;
                map.insert(r.id.clone(), r);
            }
        }
        Ok(map)
    }

    /// Carga los recursos `ids` (con metadatos, etiquetas y contextos) en el mismo orden. Los ids que no
    /// existen se omiten.
    pub fn get_resources(&self, ids: &[String]) -> Result<Vec<ResourceItem>> {
        self.hydrate(ids, false)
    }

    pub(crate) fn hydrate(&self, ids: &[String], load_previews: bool) -> Result<Vec<ResourceItem>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut raw = self.raw_resources(ids)?;

        type Meta = (String, String, String, String, String);
        let mut metadata: HashMap<String, Meta> = HashMap::new();
        let mut tags: HashMap<String, Vec<Tag>> = HashMap::new();
        let mut spaces: HashMap<String, Vec<String>> = HashMap::new();
        for chunk in ids.chunks(500) {
            let ph = placeholders(chunk.len());
            // Metadatos (tabla FTS5: una fila por recurso).
            let mut stmt = self.conn.prepare(&format!(
                "SELECT id, resource_id, name, source_uri, alt, user_context FROM resource_metadata WHERE resource_id IN ({ph})"
            ))?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |row| {
                Ok((
                    row.get::<_, String>(1)?,
                    (
                        row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    ),
                ))
            })?;
            for r in rows {
                let (rid, m) = r?;
                metadata.entry(rid).or_insert(m);
            }

            let mut stmt = self.conn.prepare(&format!(
                "SELECT id, resource_id, tag_name, tag_value FROM resource_tags WHERE resource_id IN ({ph}) ORDER BY rowid"
            ))?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |row| {
                Ok((
                    row.get::<_, String>(1)?,
                    Tag {
                        id: row.get(0)?,
                        name: row.get(2)?,
                        value: row.get(3)?,
                    },
                ))
            })?;
            for r in rows {
                let (rid, t) = r?;
                tags.entry(rid).or_default().push(t);
            }

            let mut stmt = self.conn.prepare(&format!(
                "SELECT resource_id, space_id FROM space_entries WHERE resource_id IN ({ph}) AND manually_added = 1 ORDER BY created_at ASC"
            ))?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for r in rows {
                let (rid, sid) = r?;
                spaces.entry(rid).or_default().push(sid);
            }
        }

        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(r) = raw.remove(id) else { continue };
            let (metadata_id, name, source_uri, alt, user_context) = match metadata.remove(id) {
                Some((mid, n, s, a, u)) => (Some(mid), n, s, a, u),
                None => (None, String::new(), String::new(), String::new(), String::new()),
            };
            let path = self.resource_file_path(&r.id, &r.resource_path);
            let mut item = ResourceItem {
                kind: Kind::from_type(&r.resource_type),
                id: r.id,
                resource_type: r.resource_type,
                name,
                source_uri,
                alt,
                user_context,
                metadata_id,
                tags: Tags(tags.remove(id).unwrap_or_default()),
                created_at: r.created_at,
                updated_at: r.updated_at,
                deleted: r.deleted != 0,
                stored_path: r.resource_path,
                path,
                space_ids: spaces.remove(id).unwrap_or_default(),
                preview: None,
            };
            if load_previews {
                item.preview = Some(crate::preview::build_preview(&item));
            }
            out.push(item);
        }
        Ok(out)
    }

    /// Un recurso por id, o `None` si no existe.
    pub fn get_resource(&self, id: &str) -> Result<Option<ResourceItem>> {
        Ok(self.hydrate(&[id.to_string()], false)?.into_iter().next())
    }

    pub(crate) fn require_resource(&self, id: &str) -> Result<ResourceItem> {
        self.get_resource(id)?
            .ok_or_else(|| Error::NotFound(format!("recurso {id}")))
    }

    /// Calcula los datos de la tarjeta de un recurso (lee su fichero si hace falta). Ver [`Preview`].
    pub fn resource_preview(&self, item: &ResourceItem) -> Preview {
        crate::preview::build_preview(item)
    }

    /// Número de recursos por tipo (`resource_type` → cuántos), sin filtrar nada.
    pub fn count_by_type(&self) -> Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT resource_type, COUNT(*) FROM resources GROUP BY resource_type ORDER BY COUNT(*) DESC, resource_type",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Ids de los recursos que cumplen todos los filtros, ordenados como Surf (`updated_at DESC, id DESC`).
    /// Es el equivalente de `listResourceIDsByTags` del renderer.
    pub fn list_resource_ids_by_tags(
        &self,
        filters: &[TagFilter],
        space: &SpaceFilter,
    ) -> Result<Vec<String>> {
        if filters.is_empty() {
            return Ok(Vec::new()); // Surf devuelve vacío sin filtros.
        }
        let mut sql_params: Vec<String> = Vec::new();
        let mut conds: Vec<String> = filters.iter().map(|f| f.sql(&mut sql_params)).collect();
        match space {
            SpaceFilter::Any => {}
            SpaceFilter::NotInAnySpace => conds.push(
                "r.id NOT IN (SELECT resource_id FROM space_entries WHERE manually_added = 1)"
                    .to_string(),
            ),
            SpaceFilter::InSpace(id) => {
                conds.push(
                    "r.id IN (SELECT resource_id FROM space_entries WHERE space_id = ?)".to_string(),
                );
                sql_params.push(id.clone());
            }
        }
        let sql = format!(
            "SELECT r.id FROM resources r WHERE {} ORDER BY r.updated_at DESC, r.id DESC",
            conds.join(" AND ")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(sql_params.iter()), |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Recursos guardados de una URL (etiqueta `canonicalUrl`, comparando también la forma normalizada),
    /// sin los borrados. Equivale a `getResourcesFromSourceURL` de Surf; sirve para saber si una página ya
    /// está guardada.
    pub fn find_by_url(&self, url: &str) -> Result<Vec<ResourceItem>> {
        let mut ids: Vec<String> = Vec::new();
        let mut candidates = vec![url.to_string()];
        if let Some(n) = urls::normalize_canonical_url(url) {
            if n != url {
                candidates.insert(0, n);
            }
        }
        for c in candidates {
            let found = self.list_resource_ids_by_tags(
                &[TagFilter::eq(tag::CANONICAL_URL, &c), TagFilter::deleted(false)],
                &SpaceFilter::Any,
            )?;
            for id in found {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        self.hydrate(&ids, false)
    }

    /// Lee el fichero de contenido de un recurso.
    pub fn read_resource_bytes(&self, id: &str) -> Result<Vec<u8>> {
        let item = self.require_resource(id)?;
        Ok(std::fs::read(&item.path)?)
    }

    /// Lee el fichero de un recurso de tipo JSON (enlaces, artículos, publicaciones…).
    pub fn read_resource_json(&self, id: &str) -> Result<serde_json::Value> {
        let bytes = self.read_resource_bytes(id)?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    // ------------------------------------------------------------------ escritura

    pub(crate) fn touch_resource(conn: &rusqlite::Connection, id: &str) -> Result<()> {
        conn.execute(
            "UPDATE resources SET updated_at = datetime('now') WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub(crate) fn insert_tag(
        conn: &rusqlite::Connection,
        resource_id: &str,
        name: &str,
        value: &str,
    ) -> Result<String> {
        let id = Store::new_id();
        conn.execute(
            "INSERT INTO resource_tags (id, resource_id, tag_name, tag_value) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT(resource_id, tag_name, tag_value) DO NOTHING",
            params![id, resource_id, name, value],
        )?;
        Self::touch_resource(conn, resource_id)?;
        Ok(id)
    }

    /// Crea un recurso como lo hace el backend de Surf: fila en `resources`, fila de metadatos, etiqueta
    /// `hostname` si tiene origen, las etiquetas dadas y las internas `deleted=false` y `type=<tipo>`.
    /// Si `data` no es `None`, escribe además el fichero (ver [`Store::write_resource_data`]).
    pub fn create_resource(&self, new: &NewResource) -> Result<ResourceItem> {
        self.require_writable()?;
        if new.resource_type.is_empty() {
            return Err(Error::Invalid("resource_type vacío".into()));
        }
        for (name, _) in &new.tags {
            if name == tag::DELETED || name == tag::TYPE {
                return Err(Error::Invalid(format!(
                    "la etiqueta `{name}` está reservada"
                )));
            }
        }
        std::fs::create_dir_all(self.resources_dir())?;

        let id = Store::new_id();
        let path = self.resources_dir().join(&id);
        let now = time::now();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO resources (id, resource_path, resource_type, created_at, updated_at, deleted) VALUES (?1, ?2, ?3, ?4, ?5, 0)",
            params![id, path.to_string_lossy(), new.resource_type, now, now],
        )?;
        tx.execute(
            "INSERT INTO resource_metadata (id, resource_id, name, source_uri, alt, user_context) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![Store::new_id(), id, new.name, new.source_uri, new.alt, new.user_context],
        )?;
        if !new.source_uri.is_empty() {
            if let Some(host) = urls::hostname(&new.source_uri) {
                Self::insert_tag(&tx, &id, tag::HOSTNAME, &host)?;
            }
        }
        for (name, value) in &new.tags {
            // Surf normaliza la URL canónica antes de guardarla.
            let value = if name == tag::CANONICAL_URL {
                urls::normalize_canonical_url(value).unwrap_or_else(|| value.clone())
            } else {
                value.clone()
            };
            Self::insert_tag(&tx, &id, name, &value)?;
        }
        Self::insert_tag(&tx, &id, tag::DELETED, "false")?;
        Self::insert_tag(&tx, &id, tag::TYPE, &new.resource_type)?;
        tx.commit()?;

        if let Some(data) = &new.data {
            self.write_resource_data(&id, data)?;
        }
        self.require_resource(&id)
    }

    /// Escribe (de forma atómica: fichero temporal + renombrado) el contenido de un recurso.
    ///
    /// Para las notas replica lo que hace Surf al cerrar el fichero cuando el contenido cambió: guarda el
    /// SHA-256 en `resource_content_hashes`, rehace las filas `note` de `resource_text_content` (el HTML
    /// troceado, que es lo que indexa la búsqueda), pone la etiqueta `generateLazyEmbeddings`, apunta el
    /// trabajo en `post_processing_jobs` y actualiza `resources.updated_at`. Los embeddings no se tocan.
    /// Para el resto de tipos solo escribe el fichero y actualiza `updated_at`; el procesado (OCR, texto de
    /// artículos, PDF) se deja al Surf original («Reprocesar contenido»).
    ///
    /// Devuelve `false` si el contenido era idéntico al que ya había (entonces no cambia nada, como en Surf).
    pub fn write_resource_data(&self, id: &str, data: &[u8]) -> Result<bool> {
        self.require_writable()?;
        let item = self.require_resource(id)?;
        let is_note = item.is_note();
        let hash = format!("{:x}", Sha256::digest(data));

        if is_note {
            let old: Option<String> = self
                .conn
                .query_row(
                    "SELECT content_hash FROM resource_content_hashes WHERE resource_id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()?;
            if old.as_deref() == Some(hash.as_str()) && item.path.is_file() {
                return Ok(false);
            }
        } else if let Ok(existing) = std::fs::read(&item.path) {
            if existing == data {
                return Ok(false);
            }
        }

        // Fichero temporal en la misma carpeta y renombrado encima.
        let dir = self.resources_dir();
        std::fs::create_dir_all(dir)?;
        let target = dir.join(file_name_or_id(&item));
        let tmp = dir.join(format!(".{}.{}.tmp", id, &Store::new_id()[..8]));
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(data)?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, &target)
        };
        if let Err(e) = write() {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }

        let tx = self.conn.unchecked_transaction()?;
        if is_note {
            tx.execute(
                "INSERT OR REPLACE INTO resource_content_hashes (resource_id, content_hash) VALUES (?1, ?2)",
                params![id, hash],
            )?;
            let job_created = time::now();
            let content = String::from_utf8_lossy(data);
            Self::upsert_text_content(
                &tx,
                id,
                "note",
                &text::chunk_like_surf(&content),
                &item.source_uri,
            )?;
            Self::insert_tag(&tx, id, tag::GENERATE_LAZY_EMBEDDINGS, "true")?;
            tx.execute(
                "INSERT INTO post_processing_jobs (id, created_at, updated_at, resource_id, content_hash, state) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    Store::new_id(),
                    job_created,
                    time::now(),
                    id,
                    hash,
                    r#"{"type":"finished"}"#
                ],
            )?;
        } else {
            Self::touch_resource(&tx, id)?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Sustituye las filas de `resource_text_content` de un recurso y tipo de contenido por `chunks`.
    pub(crate) fn upsert_text_content(
        conn: &rusqlite::Connection,
        resource_id: &str,
        content_type: &str,
        chunks: &[String],
        source_uri: &str,
    ) -> Result<()> {
        conn.execute(
            "DELETE FROM resource_text_content WHERE resource_id = ?1 AND content_type = ?2",
            params![resource_id, content_type],
        )?;
        // Mismo JSON que serializa el backend: {"timestamp":null,"url":"…","page":null}
        let metadata = format!(
            "{{\"timestamp\":null,\"url\":{},\"page\":null}}",
            serde_json::to_string(source_uri)?
        );
        for chunk in chunks {
            conn.execute(
                "INSERT INTO resource_text_content (id, resource_id, content, content_type, metadata) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![Store::new_id(), resource_id, chunk, content_type, metadata],
            )?;
        }
        Ok(())
    }

    /// Borra recursos como Surf: elimina las filas (no hay papelera: `resources`, metadatos, texto y, en
    /// cascada, etiquetas, entradas de contexto, hashes, trabajos y referencias de embeddings), los ficheros
    /// y también las imágenes de miniatura enlazadas con `previewImageResource`.
    ///
    /// No toca el índice de embeddings (`index.usearch`) ni las referencias que guarde la interfaz
    /// (tarjetas del escritorio, marcadores de pestañas): eso es cosa de quien llama.
    pub fn delete_resources(&self, ids: &[String]) -> Result<()> {
        self.require_writable()?;
        if ids.is_empty() {
            return Ok(());
        }
        let mut all: Vec<String> = Vec::new();
        let items = self.hydrate(ids, false)?;
        for item in &items {
            if let Some(preview) = item.preview_image_resource() {
                if !preview.is_empty() && !all.iter().any(|x| x == preview) {
                    all.push(preview.to_string());
                }
            }
        }
        for id in ids {
            if !all.contains(id) {
                all.push(id.clone());
            }
        }
        let paths: Vec<PathBuf> = self
            .raw_resources(&all)?
            .into_values()
            .map(|r| self.resource_file_path(&r.id, &r.resource_path))
            .collect();

        let tx = self.conn.unchecked_transaction()?;
        for chunk in all.chunks(500) {
            let ph = placeholders(chunk.len());
            tx.execute(
                &format!("DELETE FROM resources WHERE id IN ({ph})"),
                params_from_iter(chunk.iter()),
            )?;
            tx.execute(
                &format!("DELETE FROM resource_metadata WHERE resource_id IN ({ph})"),
                params_from_iter(chunk.iter()),
            )?;
            tx.execute(
                &format!("DELETE FROM resource_text_content WHERE resource_id IN ({ph})"),
                params_from_iter(chunk.iter()),
            )?;
        }
        tx.commit()?;

        for path in paths {
            // Un fichero que ya no está o que otro proceso tiene abierto no deshace el borrado.
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }

    /// Borra un recurso (ver [`Store::delete_resources`]).
    pub fn delete_resource(&self, id: &str) -> Result<()> {
        self.delete_resources(&[id.to_string()])
    }

    /// Añade una etiqueta (si ya existe con ese mismo valor no hace nada) y actualiza `updated_at`.
    pub fn add_tag(&self, resource_id: &str, name: &str, value: &str) -> Result<()> {
        self.require_writable()?;
        self.require_resource(resource_id)?;
        let tx = self.conn.unchecked_transaction()?;
        Self::insert_tag(&tx, resource_id, name, value)?;
        tx.commit()?;
        Ok(())
    }

    /// Cambia el valor de las etiquetas `name` que ya tenga el recurso. Como en Surf (`updateResourceTag`),
    /// **no crea** la etiqueta si no existía; para eso está [`Store::add_tag`] o [`Store::set_tag`].
    /// Devuelve cuántas filas cambió.
    pub fn update_tag(&self, resource_id: &str, name: &str, value: &str) -> Result<usize> {
        self.require_writable()?;
        let tx = self.conn.unchecked_transaction()?;
        let n = tx.execute(
            "UPDATE resource_tags SET tag_value = ?3 WHERE resource_id = ?1 AND tag_name = ?2",
            params![resource_id, name, value],
        )?;
        Self::touch_resource(&tx, resource_id)?;
        tx.commit()?;
        Ok(n)
    }

    /// Deja exactamente una etiqueta `name` con ese valor (la crea o la actualiza).
    pub fn set_tag(&self, resource_id: &str, name: &str, value: &str) -> Result<()> {
        self.require_writable()?;
        self.require_resource(resource_id)?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM resource_tags WHERE resource_id = ?1 AND tag_name = ?2 AND tag_value != ?3",
            params![resource_id, name, value],
        )?;
        Self::insert_tag(&tx, resource_id, name, value)?;
        tx.commit()?;
        Ok(())
    }

    /// Quita todas las etiquetas `name` del recurso y actualiza `updated_at`. Devuelve cuántas quitó.
    pub fn remove_tag(&self, resource_id: &str, name: &str) -> Result<usize> {
        self.require_writable()?;
        let tx = self.conn.unchecked_transaction()?;
        let n = tx.execute(
            "DELETE FROM resource_tags WHERE resource_id = ?1 AND tag_name = ?2",
            params![resource_id, name],
        )?;
        Self::touch_resource(&tx, resource_id)?;
        tx.commit()?;
        Ok(n)
    }

    /// Quita una etiqueta por el id de su fila.
    pub fn remove_tag_by_id(&self, tag_id: &str) -> Result<()> {
        self.require_writable()?;
        let tx = self.conn.unchecked_transaction()?;
        let resource_id: Option<String> = tx
            .query_row(
                "SELECT resource_id FROM resource_tags WHERE id = ?1",
                params![tag_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(resource_id) = resource_id else {
            return Err(Error::NotFound(format!("etiqueta {tag_id}")));
        };
        tx.execute("DELETE FROM resource_tags WHERE id = ?1", params![tag_id])?;
        Self::touch_resource(&tx, &resource_id)?;
        tx.commit()?;
        Ok(())
    }

    /// Cambia los metadatos de un recurso (los campos a `None` se dejan como están) y actualiza `updated_at`.
    /// Así renombra Surf (`updateResourceMetadata`).
    pub fn update_metadata(
        &self,
        resource_id: &str,
        name: Option<&str>,
        source_uri: Option<&str>,
        alt: Option<&str>,
        user_context: Option<&str>,
    ) -> Result<()> {
        self.require_writable()?;
        let item = self.require_resource(resource_id)?;
        let tx = self.conn.unchecked_transaction()?;
        let name = name.unwrap_or(&item.name);
        let source_uri = source_uri.unwrap_or(&item.source_uri);
        let alt = alt.unwrap_or(&item.alt);
        let user_context = user_context.unwrap_or(&item.user_context);
        match &item.metadata_id {
            Some(mid) => {
                tx.execute(
                    "UPDATE resource_metadata SET resource_id = ?2, name = ?3, source_uri = ?4, alt = ?5, user_context = ?6 WHERE id = ?1",
                    params![mid, resource_id, name, source_uri, alt, user_context],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO resource_metadata (id, resource_id, name, source_uri, alt, user_context) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![Store::new_id(), resource_id, name, source_uri, alt, user_context],
                )?;
            }
        }
        Self::touch_resource(&tx, resource_id)?;
        tx.commit()?;
        Ok(())
    }

    /// Cambia el nombre de un recurso.
    pub fn rename_resource(&self, resource_id: &str, name: &str) -> Result<()> {
        self.update_metadata(resource_id, Some(name), None, None, None)
    }

    /// Lo que hace Surf cuando el usuario guarda de verdad algo que estaba oculto
    /// (`markResourceAsSavedByUser`): quita `silent`, `hideInEverything` y `createdForChat` y pone la fecha
    /// de creación a ahora.
    pub fn mark_saved_by_user(&self, resource_id: &str) -> Result<()> {
        self.require_writable()?;
        self.require_resource(resource_id)?;
        let tx = self.conn.unchecked_transaction()?;
        for name in [tag::SILENT, tag::HIDE_IN_EVERYTHING, tag::CREATED_FOR_CHAT] {
            tx.execute(
                "DELETE FROM resource_tags WHERE resource_id = ?1 AND tag_name = ?2",
                params![resource_id, name],
            )?;
            Self::touch_resource(&tx, resource_id)?;
        }
        tx.execute(
            "UPDATE resources SET created_at = ?2 WHERE id = ?1",
            params![resource_id, time::now()],
        )?;
        tx.commit()?;
        Ok(())
    }
}

fn file_name_or_id(item: &ResourceItem) -> String {
    match item.path.file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => item.id.clone(),
    }
}
