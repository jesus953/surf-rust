//! Contextos («spaces»): la tabla `spaces`, sus entradas y los subcontextos.
//!
//! La columna `spaces.name` **no es un nombre**: es un objeto JSON con todos los ajustes del contexto. En el
//! perfil real tiene estas claves (en este orden): `showInSidebar`, `liveModeEnabled`, `smartFilterQuery`,
//! `sql_query`, `embedding_query`, `sortBy`, `builtIn`, `default`, `index`, `sources`, `folderName`, `emoji`,
//! `imageIcon`, `pinned`, `useAsBrowsingContext`, `nestingData{parentSpaces, childSpaces, hasChildren,
//! hasParents}`, `selectedNoteResource`. Otras que usa el renderer: `colors` (par de colores), `icon`,
//! `description`, `sortOrder`, `viewType`, `viewDensity`, `imported`. [`SpaceData`] conserva el objeto
//! entero (claves desconocidas y orden incluidos) y da acceso tipado a las conocidas.

use rusqlite::{params, params_from_iter, OptionalExtension};
use serde_json::{json, Map, Value};

use crate::error::{Error, Result};
use crate::store::{placeholders, Store};
use crate::types::{builtin, entry_origin, SPACE_COLOR_PAIRS};
use crate::time;

/// El objeto JSON guardado en `spaces.name`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpaceData(pub Map<String, Value>);

impl SpaceData {
    /// Interpreta el contenido de `spaces.name`. Si no es un objeto JSON (contextos muy antiguos guardaban
    /// solo el nombre) hace lo mismo que Surf: lo toma como `folderName` con los valores por defecto.
    pub fn parse(raw_name: &str) -> SpaceData {
        match serde_json::from_str::<Value>(raw_name) {
            Ok(Value::Object(map)) => SpaceData(map),
            _ => {
                let mut map = Map::new();
                map.insert("folderName".into(), json!(raw_name));
                map.insert("colors".into(), json!(["", ""]));
                map.insert("showInSidebar".into(), json!(false));
                map.insert("sources".into(), json!([]));
                map.insert("liveModeEnabled".into(), json!(false));
                map.insert("smartFilterQuery".into(), Value::Null);
                map.insert("sortBy".into(), json!("resource_added_to_space"));
                SpaceData(map)
            }
        }
    }

    /// Datos mínimos para crear un contexto con ese nombre. [`Store::create_space`] añade los valores por
    /// defecto de Surf.
    pub fn named(folder_name: &str) -> SpaceData {
        let mut map = Map::new();
        map.insert("folderName".into(), json!(folder_name));
        SpaceData(map)
    }

    /// Añade un emoji como icono (estilo constructor).
    pub fn with_emoji(mut self, emoji: &str) -> SpaceData {
        self.set_emoji(Some(emoji));
        self
    }

    /// Añade el par de colores del degradado (estilo constructor).
    pub fn with_colors(mut self, a: &str, b: &str) -> SpaceData {
        self.set_colors(a, b);
        self
    }

    /// Marca el contexto como fijado (estilo constructor).
    pub fn with_pinned(mut self, pinned: bool) -> SpaceData {
        self.set_pinned(pinned);
        self
    }

    /// Serializa al texto que va en `spaces.name` (como `JSON.stringify`).
    pub fn to_json(&self) -> String {
        Value::Object(self.0.clone()).to_string()
    }

    /// Valor de una clave cualquiera.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// Pone una clave cualquiera (conserva su posición si ya existía).
    pub fn set(&mut self, key: &str, value: Value) {
        self.0.insert(key.to_string(), value);
    }

    fn str_of(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
    }

    fn bool_of(&self, key: &str) -> Option<bool> {
        self.0.get(key).and_then(Value::as_bool)
    }

    fn set_opt_str(&mut self, key: &str, value: Option<&str>) {
        match value {
            Some(v) => self.set(key, json!(v)),
            None => {
                // Surf deja la clave a null/undefined; si no existía no la crea.
                if self.0.contains_key(key) {
                    self.set(key, Value::Null);
                }
            }
        }
    }

    /// Nombre visible del contexto (`folderName`).
    pub fn folder_name(&self) -> &str {
        self.0.get("folderName").and_then(Value::as_str).unwrap_or("")
    }

    /// Cambia el nombre visible.
    pub fn set_folder_name(&mut self, name: &str) {
        self.set("folderName", json!(name));
    }

    /// Descripción (`description`).
    pub fn description(&self) -> Option<&str> {
        self.str_of("description")
    }

    /// Cambia la descripción.
    pub fn set_description(&mut self, description: Option<&str>) {
        self.set_opt_str("description", description);
    }

    /// Emoji usado como icono (`emoji`).
    pub fn emoji(&self) -> Option<&str> {
        self.str_of("emoji")
    }

    /// Cambia el emoji.
    pub fn set_emoji(&mut self, emoji: Option<&str>) {
        self.set_opt_str("emoji", emoji);
    }

    /// Nombre de un icono de Surf (`icon`); lo usan los contextos integrados.
    pub fn icon(&self) -> Option<&str> {
        self.str_of("icon")
    }

    /// Imagen usada como icono (`imageIcon`): una URL `data:` en base64.
    pub fn image_icon(&self) -> Option<&str> {
        self.str_of("imageIcon")
    }

    /// Par de colores del degradado (`colors`).
    pub fn colors(&self) -> Option<[String; 2]> {
        let arr = self.0.get("colors")?.as_array()?;
        let a = arr.first()?.as_str()?;
        let b = arr.get(1)?.as_str()?;
        if a.is_empty() && b.is_empty() {
            return None;
        }
        Some([a.to_string(), b.to_string()])
    }

    /// Cambia el par de colores.
    pub fn set_colors(&mut self, a: &str, b: &str) {
        self.set("colors", json!([a, b]));
    }

    /// Icono del contexto en el formato de texto que usa el renderer: `icon;;<nombre>`, `emoji;;<emoji>`,
    /// `image;;<data-url>` o `colors;;<a>;;<b>` (por ese orden de preferencia). Sin nada de eso Surf elige un
    /// par de colores al azar; aquí se devuelve el primero de [`SPACE_COLOR_PAIRS`].
    pub fn icon_string(&self) -> String {
        if let Some(icon) = self.icon() {
            return format!("icon;;{icon}");
        }
        if let Some(emoji) = self.emoji() {
            return format!("emoji;;{emoji}");
        }
        if let Some(image) = self.image_icon() {
            return format!("image;;{image}");
        }
        match self.0.get("colors").and_then(Value::as_array) {
            Some(arr) if arr.len() >= 2 => format!(
                "colors;;{};;{}",
                arr[0].as_str().unwrap_or(""),
                arr[1].as_str().unwrap_or("")
            ),
            _ => format!("colors;;{};;{}", SPACE_COLOR_PAIRS[0][0], SPACE_COLOR_PAIRS[0][1]),
        }
    }

    /// `true` si está fijado (`pinned`): sale en el grupo «Fijados».
    pub fn pinned(&self) -> bool {
        self.bool_of("pinned").unwrap_or(false)
    }

    /// Fija o suelta el contexto.
    pub fn set_pinned(&mut self, pinned: bool) {
        self.set("pinned", json!(pinned));
    }

    /// `true` si es el contexto por defecto (`default`), el «Home» que Surf crea al migrar.
    pub fn is_default(&self) -> bool {
        self.bool_of("default").unwrap_or(false)
    }

    /// `showInSidebar`.
    pub fn show_in_sidebar(&self) -> bool {
        self.bool_of("showInSidebar").unwrap_or(false)
    }

    /// `liveModeEnabled`: contexto «en vivo» (fuentes RSS o consulta inteligente).
    pub fn live_mode_enabled(&self) -> bool {
        self.bool_of("liveModeEnabled").unwrap_or(false)
    }

    /// `builtIn`: contexto creado por Surf (p. ej. el de bienvenida).
    pub fn built_in(&self) -> bool {
        self.bool_of("builtIn").unwrap_or(false)
    }

    /// `useAsBrowsingContext`: si el contexto tiene pestañas propias. `None` si aún no se migró.
    pub fn use_as_browsing_context(&self) -> Option<bool> {
        self.bool_of("useAsBrowsingContext")
    }

    /// Posición guardada (`index`) en la lista de contextos.
    pub fn index(&self) -> Option<i64> {
        self.0.get("index").and_then(Value::as_i64)
    }

    /// Cambia la posición guardada.
    pub fn set_index(&mut self, index: i64) {
        self.set("index", json!(index));
    }

    /// Criterio de orden del contenido (`sortBy`), ya traducido de los valores antiguos (`created_at`,
    /// `updated_at`, `source_published_at`) a los actuales. `None` si no está definido.
    pub fn sort_by(&self) -> Option<SortBy> {
        self.str_of("sortBy").and_then(SortBy::parse)
    }

    /// Sentido del orden (`sortOrder`: `asc` o `desc`).
    pub fn sort_order(&self) -> Option<Order> {
        match self.str_of("sortOrder") {
            Some("asc") => Some(Order::Asc),
            Some("desc") => Some(Order::Desc),
            _ => None,
        }
    }

    /// Nota seleccionada en el bloc de notas de este contexto (`selectedNoteResource`).
    pub fn selected_note_resource(&self) -> Option<&str> {
        self.str_of("selectedNoteResource")
    }

    /// Cambia la nota seleccionada del contexto.
    pub fn set_selected_note_resource(&mut self, resource_id: Option<&str>) {
        self.set_opt_str("selectedNoteResource", resource_id);
    }

    /// Consulta inteligente del contexto (`smartFilterQuery`).
    pub fn smart_filter_query(&self) -> Option<&str> {
        self.str_of("smartFilterQuery")
    }

    /// Fuentes del modo en vivo (`sources`), sin interpretar.
    pub fn sources(&self) -> &[Value] {
        self.0
            .get("sources")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Tipo de vista guardado (`viewType`, p. ej. `masonry`).
    pub fn view_type(&self) -> Option<&str> {
        self.str_of("viewType")
    }

    /// Densidad de vista guardada (`viewDensity`, p. ej. `cozy`).
    pub fn view_density(&self) -> Option<&str> {
        self.str_of("viewDensity")
    }
}

/// Criterio de orden del contenido de un contexto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    /// Por fecha en que se añadió al contexto (`resource_added_to_space`). Valor por defecto al crear.
    AddedToSpace,
    /// Por fecha de modificación del recurso (`resource_updated`). Lo que usa la vista si no hay `sortBy`.
    Updated,
    /// Por fecha de creación del recurso (`resource_created`).
    Created,
    /// Por fecha de publicación de la fuente (`resource_source_published`).
    SourcePublished,
}

impl SortBy {
    /// Valor que se guarda en el JSON y que entiende el backend.
    pub fn as_str(self) -> &'static str {
        match self {
            SortBy::AddedToSpace => "resource_added_to_space",
            SortBy::Updated => "resource_updated",
            SortBy::Created => "resource_created",
            SortBy::SourcePublished => "resource_source_published",
        }
    }

    /// Interpreta el valor guardado (acepta también los nombres antiguos).
    pub fn parse(s: &str) -> Option<SortBy> {
        match s {
            "resource_added_to_space" | "created_at" => Some(SortBy::AddedToSpace),
            "resource_updated" | "updated_at" => Some(SortBy::Updated),
            "resource_created" => Some(SortBy::Created),
            "resource_source_published" | "source_published_at" => Some(SortBy::SourcePublished),
            _ => None,
        }
    }
}

/// Sentido de un orden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    /// Ascendente.
    Asc,
    /// Descendente (por defecto).
    #[default]
    Desc,
}

/// Un contexto (fila de `spaces`).
#[derive(Debug, Clone, PartialEq)]
pub struct Space {
    /// Id (UUID v4).
    pub id: String,
    /// Ajustes y nombre (el JSON de `spaces.name`).
    pub data: SpaceData,
    /// Fecha de creación tal cual está guardada.
    pub created_at: String,
    /// Fecha de modificación tal cual está guardada.
    pub updated_at: String,
    /// Contextos de los que cuelga (`sub_space_entries`).
    pub parent_space_ids: Vec<String>,
    /// Subcontextos.
    pub child_space_ids: Vec<String>,
    /// Posición efectiva en la lista (0, 1, 2…), calculada como lo hace Surf al cargar: por `index` guardado
    /// y, si falta, por orden de modificación. Solo la rellena [`Store::list_spaces`]; si no, es el `index` guardado o -1.
    pub index: i64,
}

impl Space {
    /// Nombre visible.
    pub fn name(&self) -> &str {
        self.data.folder_name()
    }

    /// `true` si es un contexto temporal (`.tempspace`), que Surf nunca muestra.
    pub fn is_temp(&self) -> bool {
        self.data.folder_name() == builtin::TEMP_SPACE_NAME
    }
}

/// Lista de contextos separada como en la columna izquierda de «Mis cosas» y en el selector de contexto.
#[derive(Debug, Clone, Default)]
pub struct SortedSpaces {
    /// Los fijados, por posición.
    pub pinned: Vec<Space>,
    /// El resto, por posición.
    pub unpinned: Vec<Space>,
}

/// Qué es una entrada de un contexto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryType {
    /// Un recurso (`space_entries`).
    Resource,
    /// Un subcontexto (`sub_space_entries`).
    Space,
}

/// Una entrada de un contexto: un recurso o un subcontexto.
#[derive(Debug, Clone, PartialEq)]
pub struct SpaceEntry {
    /// Id de la fila (`space_entries.id` o `sub_space_entries.id`).
    pub id: String,
    /// Contexto al que pertenece.
    pub space_id: String,
    /// Id del recurso o del subcontexto.
    pub entry_id: String,
    /// Recurso o subcontexto.
    pub entry_type: EntryType,
    /// Cuándo se añadió.
    pub created_at: String,
    /// Última modificación de la entrada.
    pub updated_at: String,
    /// Origen (ver [`crate::entry_origin`]): 1 = a mano, 0 = consulta de IA, 2 = excluida (no se muestra).
    pub manually_added: i64,
    /// Tipo del recurso (`None` en subcontextos o si el recurso ya no existe).
    pub resource_type: Option<String>,
}

impl SpaceEntry {
    /// `true` si la entrada está excluida (`manually_added = 2`) y por tanto no se muestra.
    pub fn is_blacklisted(&self) -> bool {
        self.manually_added == entry_origin::BLACKLISTED
    }
}

fn space_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Space> {
    let raw: String = row.get(1)?;
    let data = SpaceData::parse(&raw);
    Ok(Space {
        id: row.get(0)?,
        index: data.index().unwrap_or(-1),
        data,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
        parent_space_ids: Vec::new(),
        child_space_ids: Vec::new(),
    })
}

impl Store {
    fn load_nesting(&self, spaces: &mut [Space]) -> Result<()> {
        let mut stmt = self.conn.prepare(
            "SELECT parent_space_id, child_space_id FROM sub_space_entries ORDER BY parent_space_id",
        )?;
        let pairs: Vec<(String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for space in spaces.iter_mut() {
            space.parent_space_ids = pairs
                .iter()
                .filter(|(_, c)| *c == space.id)
                .map(|(p, _)| p.clone())
                .collect();
            space.child_space_ids = pairs
                .iter()
                .filter(|(p, _)| *p == space.id)
                .map(|(_, c)| c.clone())
                .collect();
        }
        Ok(())
    }

    /// Todos los contextos tal y como están en la tabla, por fecha de modificación descendente (el orden del
    /// backend), incluidos los temporales.
    pub fn list_spaces_raw(&self) -> Result<Vec<Space>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, created_at, updated_at FROM spaces ORDER BY updated_at DESC")?;
        let mut spaces: Vec<Space> = stmt
            .query_map([], space_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        self.load_nesting(&mut spaces)?;
        Ok(spaces)
    }

    /// Los contextos como los carga Surf: sin los temporales (`.tempspace`), ordenados por su `index` guardado
    /// (los que no lo tienen, por orden de modificación) y con [`Space::index`] renumerado 0, 1, 2…
    pub fn list_spaces(&self) -> Result<Vec<Space>> {
        let mut spaces: Vec<Space> = self
            .list_spaces_raw()?
            .into_iter()
            .filter(|s| !s.is_temp())
            .collect();
        for (pos, space) in spaces.iter_mut().enumerate() {
            space.index = space.data.index().unwrap_or(pos as i64);
        }
        spaces.sort_by_key(|s| s.index); // estable, como Array.prototype.sort
        for (pos, space) in spaces.iter_mut().enumerate() {
            space.index = pos as i64;
        }
        Ok(spaces)
    }

    /// Los contextos separados en fijados y no fijados, cada grupo por posición. Es la lista de la columna
    /// izquierda de «Mis cosas» (grupo «Fijados» y el resto) y del selector de contexto.
    pub fn sorted_spaces(&self) -> Result<SortedSpaces> {
        let mut out = SortedSpaces::default();
        for space in self.list_spaces()? {
            if space.data.pinned() {
                out.pinned.push(space);
            } else {
                out.unpinned.push(space);
            }
        }
        Ok(out)
    }

    /// Un contexto por id (`None` si no existe). Los integrados (`all`, `notes`…) no están en la base de datos.
    pub fn get_space(&self, id: &str) -> Result<Option<Space>> {
        let space = self
            .conn
            .query_row(
                "SELECT id, name, created_at, updated_at FROM spaces WHERE id = ?1",
                params![id],
                space_from_row,
            )
            .optional()?;
        match space {
            Some(space) => {
                let mut one = [space];
                self.load_nesting(&mut one)?;
                let [space] = one;
                Ok(Some(space))
            }
            None => Ok(None),
        }
    }

    fn require_space(&self, id: &str) -> Result<Space> {
        self.get_space(id)?
            .ok_or_else(|| Error::NotFound(format!("contexto {id}")))
    }

    /// El contexto por defecto (el que tiene `default: true`; Surf lo crea como «Home»).
    pub fn default_space(&self) -> Result<Option<Space>> {
        Ok(self
            .list_spaces()?
            .into_iter()
            .find(|s| s.data.is_default()))
    }

    /// Busca contextos por nombre (subcadena, sin distinguir mayúsculas ASCII), por modificación descendente.
    pub fn search_spaces(&self, keyword: &str) -> Result<Vec<Space>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, created_at, updated_at FROM spaces \
             WHERE (CASE WHEN json_valid(name) THEN json_extract(name, '$.folderName') ELSE name END) LIKE ?1 \
             ORDER BY updated_at DESC",
        )?;
        let mut spaces: Vec<Space> = stmt
            .query_map(params![format!("%{keyword}%")], space_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        self.load_nesting(&mut spaces)?;
        Ok(spaces)
    }

    /// Crea un contexto. A los datos dados se les anteponen los valores por defecto de Surf
    /// (`showInSidebar:false, liveModeEnabled:false, smartFilterQuery:null, sql_query:null,
    /// embedding_query:null, sortBy:"resource_added_to_space", builtIn:false, default:false,
    /// index:<nº de contextos>, sources:[]`). Si no traen emoji, icono, imagen ni colores se elige un par de
    /// colores de [`SPACE_COLOR_PAIRS`], como hace el botón «Nuevo contexto».
    pub fn create_space(&self, data: &SpaceData) -> Result<Space> {
        self.require_writable()?;
        let count = self.list_spaces()?.len();
        let mut map = Map::new();
        map.insert("showInSidebar".into(), json!(false));
        map.insert("liveModeEnabled".into(), json!(false));
        map.insert("smartFilterQuery".into(), Value::Null);
        map.insert("sql_query".into(), Value::Null);
        map.insert("embedding_query".into(), Value::Null);
        map.insert("sortBy".into(), json!("resource_added_to_space"));
        map.insert("builtIn".into(), json!(false));
        map.insert("default".into(), json!(false));
        map.insert("index".into(), json!(count));
        map.insert("sources".into(), json!([]));
        for (k, v) in &data.0 {
            map.insert(k.clone(), v.clone());
        }
        let mut data = SpaceData(map);
        if data.icon().is_none()
            && data.emoji().is_none()
            && data.image_icon().is_none()
            && data.colors().is_none()
        {
            let pick = uuid::Uuid::new_v4().as_bytes()[0] as usize % SPACE_COLOR_PAIRS.len();
            data.set_colors(SPACE_COLOR_PAIRS[pick][0], SPACE_COLOR_PAIRS[pick][1]);
        }

        let id = Store::new_id();
        let created = time::now();
        self.conn.execute(
            "INSERT INTO spaces (id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, data.to_json(), created, created],
        )?;
        self.require_space(&id)
    }

    /// Sustituye el JSON completo de un contexto y actualiza `updated_at`.
    pub fn update_space(&self, id: &str, data: &SpaceData) -> Result<()> {
        self.require_writable()?;
        let n = self.conn.execute(
            "UPDATE spaces SET name = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, data.to_json(), time::now()],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("contexto {id}")));
        }
        Ok(())
    }

    /// Mezcla `patch` sobre los datos actuales del contexto (`{...actual, ...patch}`, como `updateSpaceData`
    /// de Surf) y guarda. Devuelve el contexto actualizado.
    pub fn patch_space(&self, id: &str, patch: &[(&str, Value)]) -> Result<Space> {
        self.require_writable()?;
        let mut space = self.require_space(id)?;
        for (k, v) in patch {
            space.data.set(k, v.clone());
        }
        self.update_space(id, &space.data)?;
        self.require_space(id)
    }

    /// Cambia el nombre visible de un contexto.
    pub fn rename_space(&self, id: &str, folder_name: &str) -> Result<Space> {
        self.patch_space(id, &[("folderName", json!(folder_name))])
    }

    /// Fija o suelta un contexto.
    pub fn set_space_pinned(&self, id: &str, pinned: bool) -> Result<Space> {
        self.patch_space(id, &[("pinned", json!(pinned))])
    }

    /// Borra un contexto (sus entradas y relaciones de subcontexto caen en cascada; los recursos no se borran)
    /// y renumera el `index` de los que quedan, como hace Surf.
    ///
    /// Las pestañas y el escritorio de ese contexto viven en IndexedDB/JSON: limpiarlos es cosa de quien llama.
    pub fn delete_space(&self, id: &str) -> Result<()> {
        self.require_writable()?;
        let n = self
            .conn
            .execute("DELETE FROM spaces WHERE id = ?1", params![id])?;
        if n == 0 {
            return Err(Error::NotFound(format!("contexto {id}")));
        }
        self.renumber_spaces(&self.list_spaces()?)
    }

    fn renumber_spaces(&self, ordered: &[Space]) -> Result<()> {
        for (pos, space) in ordered.iter().enumerate() {
            if space.data.index() != Some(pos as i64) {
                let mut data = space.data.clone();
                data.set_index(pos as i64);
                self.update_space(&space.id, &data)?;
            }
        }
        Ok(())
    }

    /// Mueve un contexto a la posición `index` de la lista y renumera el resto.
    pub fn move_space_to_index(&self, id: &str, index: usize) -> Result<()> {
        self.require_writable()?;
        let mut spaces = self.list_spaces()?;
        let from = spaces
            .iter()
            .position(|s| s.id == id)
            .ok_or_else(|| Error::NotFound(format!("contexto {id}")))?;
        let space = spaces.remove(from);
        let to = index.min(spaces.len());
        spaces.insert(to, space);
        self.renumber_spaces(&spaces)
    }

    /// Entradas de un contexto (recursos y subcontextos) en el orden pedido, igual que `getSpaceContents` de
    /// Surf. Incluye las excluidas (`manually_added = 2`); quien pinta debe saltárselas
    /// ([`SpaceEntry::is_blacklisted`]) o usar [`Store::list`], que ya lo hace.
    ///
    /// Sin `sort_by` ordena por la modificación de la entrada, como el backend.
    pub fn space_entries(
        &self,
        space_id: &str,
        sort_by: Option<SortBy>,
        order: Order,
        limit: Option<usize>,
    ) -> Result<Vec<SpaceEntry>> {
        let join = "LEFT JOIN resources r ON se.resource_id = r.id";
        let (sort_field, join_clause) = match sort_by {
            Some(SortBy::AddedToSpace) => ("se.created_at", join.to_string()),
            Some(SortBy::Updated) => ("r.updated_at", join.to_string()),
            Some(SortBy::Created) => ("r.created_at", join.to_string()),
            Some(SortBy::SourcePublished) => (
                "COALESCE(rt.tag_value, se.created_at)",
                format!(
                    "{join} LEFT JOIN resource_tags rt ON r.id = rt.resource_id AND rt.tag_name = 'sourcePublishedAt'"
                ),
            ),
            None => ("se.updated_at", join.to_string()),
        };
        let space_sort = match sort_by {
            Some(SortBy::Created) | Some(SortBy::Updated) => "created_at",
            _ => "updated_at",
        };
        let direction = match order {
            Order::Asc => "ASC",
            Order::Desc => "DESC",
        };
        let mut sql = format!(
            "SELECT se.id, se.space_id, se.resource_id AS entry_id, 'resource' AS entry_type, se.created_at, \
                    se.updated_at, se.manually_added, r.resource_type, {sort_field} AS sort_value \
             FROM space_entries se {join_clause} WHERE se.space_id = ?1 \
             UNION ALL \
             SELECT ss.id, ss.parent_space_id AS space_id, ss.child_space_id AS entry_id, 'space' AS entry_type, \
                    ss.created_at, ss.updated_at, ss.manually_added, NULL AS resource_type, ss.{space_sort} AS sort_value \
             FROM sub_space_entries ss LEFT JOIN spaces s ON ss.child_space_id = s.id WHERE ss.parent_space_id = ?1 \
             ORDER BY sort_value {direction}"
        );
        if let Some(limit) = limit {
            sql.push_str(&format!(" LIMIT {limit}"));
        }
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![space_id], |row| {
            let entry_type: String = row.get(3)?;
            Ok(SpaceEntry {
                id: row.get(0)?,
                space_id: row.get(1)?,
                entry_id: row.get(2)?,
                entry_type: if entry_type == "space" {
                    EntryType::Space
                } else {
                    EntryType::Resource
                },
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
                manually_added: row.get(6)?,
                resource_type: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Número de recursos visibles (no excluidos) de cada contexto: `(space_id, cuántos)`.
    pub fn space_entry_counts(&self) -> Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, (SELECT COUNT(*) FROM space_entries se WHERE se.space_id = s.id AND se.manually_added != 2) \
             FROM spaces s",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Ids de los contextos en los que el usuario metió un recurso (`manually_added = 1`), del más antiguo al más nuevo.
    pub fn spaces_of_resource(&self, resource_id: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT space_id FROM space_entries WHERE resource_id = ?1 AND manually_added = 1 ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![resource_id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Añade recursos a un contexto con el origen dado (normalmente [`entry_origin::MANUALLY_ADDED`]).
    ///
    /// Como Surf: se saltan los que ya tienen una entrada con ese mismo origen y, al añadir a mano, se borra
    /// antes cualquier otra entrada de ese recurso en el contexto (p. ej. una exclusión). Devuelve cuántas
    /// entradas se crearon. Los ids integrados (`all`, `inbox`…) no son contextos reales y dan error.
    pub fn add_resources_to_space(
        &self,
        space_id: &str,
        resource_ids: &[String],
        origin: i64,
    ) -> Result<usize> {
        self.require_writable()?;
        if builtin::is_builtin(space_id) {
            return Err(Error::Invalid(format!(
                "`{space_id}` es un contexto integrado: no admite entradas"
            )));
        }
        self.require_space(space_id)?;
        let tx = self.conn.unchecked_transaction()?;
        let now = time::now();
        let mut created = 0;
        for rid in resource_ids {
            let already: i64 = tx.query_row(
                "SELECT COUNT(*) FROM space_entries WHERE space_id = ?1 AND resource_id = ?2 AND manually_added = ?3",
                params![space_id, rid, origin],
                |row| row.get(0),
            )?;
            if already > 0 {
                continue;
            }
            if origin == entry_origin::MANUALLY_ADDED {
                tx.execute(
                    "DELETE FROM space_entries WHERE space_id = ?1 AND resource_id = ?2",
                    params![space_id, rid],
                )?;
            }
            created += tx.execute(
                "INSERT INTO space_entries (id, space_id, resource_id, created_at, updated_at, manually_added) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT DO NOTHING",
                params![Store::new_id(), space_id, rid, now, now, origin],
            )?;
        }
        tx.commit()?;
        Ok(created)
    }

    /// Añade un recurso a un contexto «a mano».
    pub fn add_resource_to_space(&self, space_id: &str, resource_id: &str) -> Result<()> {
        self.add_resources_to_space(
            space_id,
            &[resource_id.to_string()],
            entry_origin::MANUALLY_ADDED,
        )?;
        Ok(())
    }

    /// Quita recursos de un contexto (borra sus entradas; los recursos siguen en «Mis cosas»). Devuelve
    /// cuántas entradas se borraron.
    pub fn remove_resources_from_space(
        &self,
        space_id: &str,
        resource_ids: &[String],
    ) -> Result<usize> {
        self.require_writable()?;
        let mut removed = 0;
        let tx = self.conn.unchecked_transaction()?;
        for chunk in resource_ids.chunks(500) {
            let sql = format!(
                "DELETE FROM space_entries WHERE space_id = ? AND resource_id IN ({})",
                placeholders(chunk.len())
            );
            let mut args: Vec<&str> = vec![space_id];
            args.extend(chunk.iter().map(String::as_str));
            removed += tx.execute(&sql, params_from_iter(args))?;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// Quita un recurso de un contexto.
    pub fn remove_resource_from_space(&self, space_id: &str, resource_id: &str) -> Result<()> {
        self.remove_resources_from_space(space_id, &[resource_id.to_string()])?;
        Ok(())
    }

    /// Borra entradas por el id de su fila (de recursos o de subcontextos, según `entry_type`).
    pub fn delete_space_entries(&self, entry_ids: &[String], entry_type: EntryType) -> Result<()> {
        self.require_writable()?;
        let table = match entry_type {
            EntryType::Resource => "space_entries",
            EntryType::Space => "sub_space_entries",
        };
        let tx = self.conn.unchecked_transaction()?;
        for id in entry_ids {
            tx.execute(&format!("DELETE FROM {table} WHERE id = ?1"), params![id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Subcontextos directos de un contexto.
    pub fn sub_spaces(&self, parent_space_id: &str) -> Result<Vec<Space>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.name, s.created_at, s.updated_at FROM sub_space_entries ss \
             JOIN spaces s ON s.id = ss.child_space_id WHERE ss.parent_space_id = ?1 ORDER BY ss.updated_at DESC",
        )?;
        let mut spaces: Vec<Space> = stmt
            .query_map(params![parent_space_id], space_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        self.load_nesting(&mut spaces)?;
        Ok(spaces)
    }

    /// Cuelga `child_space_ids` de `parent_space_id` (si ya colgaban, no hace nada).
    pub fn add_sub_spaces(&self, parent_space_id: &str, child_space_ids: &[String]) -> Result<()> {
        self.require_writable()?;
        let tx = self.conn.unchecked_transaction()?;
        let now = time::now();
        for child in child_space_ids {
            if child == parent_space_id {
                return Err(Error::Invalid(
                    "un contexto no puede ser subcontexto de sí mismo".into(),
                ));
            }
            tx.execute(
                "INSERT INTO sub_space_entries (id, parent_space_id, child_space_id, created_at, updated_at, manually_added) \
                 VALUES (?1, ?2, ?3, ?4, ?5, 1) ON CONFLICT DO NOTHING",
                params![Store::new_id(), parent_space_id, child, now, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Descuelga subcontextos de su padre (no los borra).
    pub fn remove_sub_spaces(&self, parent_space_id: &str, child_space_ids: &[String]) -> Result<()> {
        self.require_writable()?;
        let tx = self.conn.unchecked_transaction()?;
        for child in child_space_ids {
            tx.execute(
                "DELETE FROM sub_space_entries WHERE parent_space_id = ?1 AND child_space_id = ?2",
                params![parent_space_id, child],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Mueve un contexto para que cuelgue de `new_parent_space_id` (como `moveSpace` de Surf: cambia el padre
    /// de su relación actual o crea una si no tenía).
    pub fn move_space(&self, space_id: &str, new_parent_space_id: &str) -> Result<()> {
        self.require_writable()?;
        if space_id == new_parent_space_id {
            return Err(Error::Invalid(
                "un contexto no puede ser subcontexto de sí mismo".into(),
            ));
        }
        let tx = self.conn.unchecked_transaction()?;
        let now = time::now();
        let updated = tx.execute(
            "UPDATE sub_space_entries SET parent_space_id = ?2, updated_at = ?3 WHERE child_space_id = ?1",
            params![space_id, new_parent_space_id, now],
        )?;
        if updated == 0 {
            tx.execute(
                "INSERT INTO sub_space_entries (id, parent_space_id, child_space_id, created_at, updated_at, manually_added) \
                 VALUES (?1, ?2, ?3, ?4, ?5, 1) ON CONFLICT DO NOTHING",
                params![Store::new_id(), new_parent_space_id, space_id, now, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datos_de_contexto() {
        let raw = r#"{"showInSidebar":false,"sortBy":"created_at","index":3,"folderName":"Casa","emoji":"🏠","pinned":true,"cosaRara":{"x":1}}"#;
        let mut d = SpaceData::parse(raw);
        assert_eq!(d.folder_name(), "Casa");
        assert_eq!(d.emoji(), Some("🏠"));
        assert!(d.pinned());
        assert_eq!(d.index(), Some(3));
        assert_eq!(d.sort_by(), Some(SortBy::AddedToSpace));
        assert_eq!(d.icon_string(), "emoji;;🏠");
        // Sin cambios, el JSON sale idéntico (orden y claves desconocidas incluidos).
        assert_eq!(d.to_json(), raw);
        d.set_folder_name("Hogar");
        assert!(d.to_json().contains(r#""folderName":"Hogar","emoji""#));
        assert!(d.to_json().ends_with(r#""cosaRara":{"x":1}}"#));

        let legacy = SpaceData::parse("solo un nombre");
        assert_eq!(legacy.folder_name(), "solo un nombre");
        assert_eq!(legacy.colors(), None);
        assert!(legacy.icon_string().starts_with("colors;;"));
    }
}
