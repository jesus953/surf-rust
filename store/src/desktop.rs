//! Escritorios y pestañas: lo que Surf guarda en IndexedDB (`HorizonDatabase`) y aquí vive en un fichero JSON.
//!
//! Se aceptan dos disposiciones del fichero y se vuelve a escribir en la misma en que se leyó:
//!
//! * plana: `{ "desktop": [ … ], "tabs": [ … ] }`
//! * la de `tools/export-idb.js`: `{ "version": 80, "stores": { "desktop": [ … ], "tabs": [ … ], … },
//!   "localStorage": { … } }`
//!
//! Todo campo que no se conoce se conserva (`extra`) y se vuelve a escribir.
//!
//! Formato de los objetos, visto en un perfil real:
//!
//! * **desktop**: `{id, createdAt, updatedAt, background_image?, items[]}`. `id` es el id del contexto (o
//!   `$$default`, el escritorio anterior a los contextos). `background_image` falta si no hay fondo y, si lo
//!   hay, es `{resourceId, colorPalette: [[r,g,b] × 5]}`.
//! * **item**: `{id, visible, x, y, width, height, z, type, resourceId | spaceId}`. `x`/`y`/`width`/`height`
//!   van en **celdas** de la rejilla (50 px + 10 px de hueco); `z` es una marca de tiempo en ms (la última
//!   tocada queda encima); `type` es `resource` o `space`.
//! * **tabs**: `{id, createdAt, updatedAt, archived, pinned, magic, index, title, icon, type, initialLocation,
//!   currentLocation, historyStackIds[], currentHistoryIndex, currentDetectedApp{…}?, resourceBookmark,
//!   chatResourceBookmark, resourceBookmarkedManually, scopeId?}`. `index` de una pestaña normal es
//!   `Date.now()` de cuando se creó (se ordenan de menor a mayor); `scopeId` es el contexto al que pertenece;
//!   `historyStackIds` son ids de `history_entries`. Las fechas son ISO 8601 (`toISOString()`).

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::error::Result;

fn lenient_i64<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<i64, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.round() as i64))
            .unwrap_or(0),
        Value::String(s) => s.trim().parse::<f64>().map(|f| f.round() as i64).unwrap_or(0),
        Value::Bool(b) => b as i64,
        _ => 0,
    })
}

fn lenient_bool<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<bool, D::Error> {
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::Bool(b) => b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => s == "true",
        _ => false,
    })
}

/// Fondo de un escritorio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DesktopBackground {
    /// La forma actual: recurso de imagen y paleta de 5 colores `[r, g, b]` sacada de ella.
    Image {
        /// Id del recurso de imagen.
        #[serde(rename = "resourceId")]
        resource_id: String,
        /// Paleta dominante (de ahí sale el color de la interfaz).
        #[serde(rename = "colorPalette", default, skip_serializing_if = "Option::is_none")]
        color_palette: Option<Vec<[u8; 3]>>,
        /// Campos desconocidos.
        #[serde(flatten)]
        extra: Map<String, Value>,
    },
    /// Solo el id del recurso (forma simplificada, admitida al leer).
    ResourceId(String),
    /// Cualquier otra cosa: se conserva tal cual.
    Other(Value),
}

impl DesktopBackground {
    /// Fondo a partir de un recurso de imagen, sin paleta.
    pub fn from_resource(resource_id: &str) -> DesktopBackground {
        DesktopBackground::Image {
            resource_id: resource_id.to_string(),
            color_palette: None,
            extra: Map::new(),
        }
    }

    /// Id del recurso de imagen.
    pub fn resource_id(&self) -> Option<&str> {
        match self {
            DesktopBackground::Image { resource_id, .. } => Some(resource_id),
            DesktopBackground::ResourceId(id) => Some(id),
            DesktopBackground::Other(v) => v.get("resourceId").and_then(Value::as_str),
        }
    }

    /// Paleta de colores, si viene.
    pub fn color_palette(&self) -> Option<&[[u8; 3]]> {
        match self {
            DesktopBackground::Image { color_palette, .. } => color_palette.as_deref(),
            _ => None,
        }
    }
}

/// Una tarjeta del escritorio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesktopItem {
    /// Id de la tarjeta.
    pub id: String,
    /// Marca interna del renderer (si la tarjeta ya se pintó). En disco suele ser `false`.
    #[serde(default, deserialize_with = "lenient_bool")]
    pub visible: bool,
    /// Columna (en celdas).
    #[serde(default, deserialize_with = "lenient_i64")]
    pub x: i64,
    /// Fila (en celdas).
    #[serde(default, deserialize_with = "lenient_i64")]
    pub y: i64,
    /// Ancho (en celdas).
    #[serde(default, deserialize_with = "lenient_i64")]
    pub width: i64,
    /// Alto (en celdas).
    #[serde(default, deserialize_with = "lenient_i64")]
    pub height: i64,
    /// Orden de apilado: marca de tiempo en ms de la última vez que se tocó.
    #[serde(default, deserialize_with = "lenient_i64")]
    pub z: i64,
    /// `resource` o `space`.
    #[serde(rename = "type", default)]
    pub item_type: String,
    /// Recurso que muestra (si `type` es `resource`).
    #[serde(rename = "resourceId", default, skip_serializing_if = "Option::is_none")]
    pub resource_id: Option<String>,
    /// Contexto que muestra (si `type` es `space`).
    #[serde(rename = "spaceId", default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<String>,
    /// Campos desconocidos.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// El escritorio de un contexto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Desktop {
    /// Id del contexto (o `$$default`).
    pub id: String,
    /// Fecha de creación (ISO 8601).
    #[serde(rename = "createdAt", default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    /// Fecha de modificación (ISO 8601).
    #[serde(rename = "updatedAt", default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// Fondo (`None` si no tiene).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_image: Option<DesktopBackground>,
    /// Tarjetas.
    #[serde(default)]
    pub items: Vec<DesktopItem>,
    /// Campos desconocidos.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Desktop {
    /// Id del recurso de imagen del fondo, si lo hay.
    pub fn background_resource_id(&self) -> Option<&str> {
        self.background_image.as_ref().and_then(|b| b.resource_id())
    }
}

/// Una pestaña guardada.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SavedTab {
    /// Id de la pestaña.
    pub id: String,
    /// Fecha de creación (ISO 8601).
    #[serde(rename = "createdAt", default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    /// Fecha de modificación (ISO 8601).
    #[serde(rename = "updatedAt", default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// Archivada (Surf ya no lo usa; siempre `false`).
    #[serde(default, deserialize_with = "lenient_bool")]
    pub archived: bool,
    /// Fijada: sale en la fila de iconos de arriba y es común a todos los contextos.
    #[serde(default, deserialize_with = "lenient_bool")]
    pub pinned: bool,
    /// Pestaña «mágica» (seleccionada para el chat).
    #[serde(default, deserialize_with = "lenient_bool")]
    pub magic: bool,
    /// Posición: se ordenan de menor a mayor. En las no fijadas es `Date.now()` de su creación.
    #[serde(default, deserialize_with = "lenient_i64")]
    pub index: i64,
    /// Título.
    #[serde(default)]
    pub title: String,
    /// URL del favicon.
    #[serde(default)]
    pub icon: String,
    /// Tipo: `page` (web) y otros internos (`space`, `resource`, `onboarding`…).
    #[serde(rename = "type", default)]
    pub tab_type: String,
    /// URL con la que se creó.
    #[serde(rename = "initialLocation", default, skip_serializing_if = "Option::is_none")]
    pub initial_location: Option<String>,
    /// URL actual.
    #[serde(rename = "currentLocation", default, skip_serializing_if = "Option::is_none")]
    pub current_location: Option<String>,
    /// Pila atrás/adelante: ids de `history_entries`.
    #[serde(rename = "historyStackIds", default)]
    pub history_stack_ids: Vec<String>,
    /// Posición dentro de la pila.
    #[serde(rename = "currentHistoryIndex", default, deserialize_with = "lenient_i64")]
    pub current_history_index: i64,
    /// App detectada en la página (`{appId, appName, hostname, canonicalUrl, resourceType,
    /// appResourceIdentifier, resourceNeedsPicking}`), sin interpretar.
    #[serde(rename = "currentDetectedApp", default, skip_serializing_if = "Option::is_none")]
    pub current_detected_app: Option<Value>,
    /// Recurso guardado de esta página (`null` si no hay).
    #[serde(rename = "resourceBookmark", default)]
    pub resource_bookmark: Option<String>,
    /// Recurso creado para el chat de esta página (`null` si no hay).
    #[serde(rename = "chatResourceBookmark", default)]
    pub chat_resource_bookmark: Option<String>,
    /// El usuario la guardó a mano.
    #[serde(rename = "resourceBookmarkedManually", default, deserialize_with = "lenient_bool")]
    pub resource_bookmarked_manually: bool,
    /// Contexto al que pertenece (las fijadas no tienen).
    #[serde(rename = "scopeId", default, skip_serializing_if = "Option::is_none")]
    pub scope_id: Option<String>,
    /// Campos desconocidos.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl SavedTab {
    /// URL a cargar: la actual o, si falta, la inicial.
    pub fn location(&self) -> Option<&str> {
        self.current_location
            .as_deref()
            .or(self.initial_location.as_deref())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Layout {
    #[default]
    Flat,
    Stores,
}

/// Orden de claves con que se leyó el fichero (raíz y `stores`), para escribirlo igual.
/// No cuenta al comparar dos estados.
#[derive(Debug, Clone, Default)]
struct KeyOrder {
    root: Vec<String>,
    stores: Vec<String>,
}

impl PartialEq for KeyOrder {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Devuelve `map` con las claves de `order` primero y en ese orden; las demás, detrás como estaban.
fn reorder(map: Map<String, Value>, order: &[String]) -> Map<String, Value> {
    if order.is_empty() {
        return map;
    }
    let mut map = map;
    let mut out = Map::new();
    for k in order {
        if let Some(v) = map.shift_remove(k) {
            out.insert(k.clone(), v);
        }
    }
    for (k, v) in map {
        out.insert(k, v);
    }
    out
}

/// Escritorios y pestañas cargados de un fichero JSON.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavedState {
    /// Escritorios (uno por contexto).
    pub desktops: Vec<Desktop>,
    /// Pestañas.
    pub tabs: Vec<SavedTab>,
    /// `localStorage` del renderer si el fichero lo trae (claves útiles: `activeTabId`, `active-surf-scope`,
    /// `activeNoteId`, `scoped-active-tabs`, `last-used-scopes`, `opened-desktops`, `builtInSpace_<id>`).
    pub local_storage: Map<String, Value>,
    /// Resto del fichero (otros almacenes de IndexedDB, `version`…), que se vuelve a escribir tal cual.
    pub extra: Map<String, Value>,
    layout: Layout,
    order: KeyOrder,
}

impl SavedState {
    /// Escritorio de un contexto.
    pub fn desktop(&self, id: &str) -> Option<&Desktop> {
        self.desktops.iter().find(|d| d.id == id)
    }

    /// Escritorio de un contexto para modificarlo; lo crea vacío si no existía.
    pub fn desktop_mut(&mut self, id: &str) -> &mut Desktop {
        if let Some(pos) = self.desktops.iter().position(|d| d.id == id) {
            return &mut self.desktops[pos];
        }
        let now = crate::time::now_iso();
        self.desktops.push(Desktop {
            id: id.to_string(),
            created_at: Some(now.clone()),
            updated_at: Some(now),
            ..Default::default()
        });
        self.desktops.last_mut().expect("recién añadido")
    }

    /// Pestañas fijadas, por posición.
    pub fn pinned_tabs(&self) -> Vec<&SavedTab> {
        let mut tabs: Vec<&SavedTab> = self.tabs.iter().filter(|t| t.pinned && !t.archived).collect();
        tabs.sort_by_key(|t| t.index);
        tabs
    }

    /// Pestañas no fijadas de un contexto, por posición.
    pub fn tabs_in_scope(&self, scope_id: &str) -> Vec<&SavedTab> {
        let mut tabs: Vec<&SavedTab> = self
            .tabs
            .iter()
            .filter(|t| !t.pinned && !t.archived && t.scope_id.as_deref() == Some(scope_id))
            .collect();
        tabs.sort_by_key(|t| t.index);
        tabs
    }

    /// Valor de una clave de `localStorage` como texto.
    pub fn local_storage_str(&self, key: &str) -> Option<&str> {
        self.local_storage.get(key).and_then(Value::as_str)
    }

    /// Interpreta el JSON de un fichero de escritorios/pestañas.
    pub fn from_json(text: &str) -> Result<SavedState> {
        let root: Value = serde_json::from_str(text)?;
        let Value::Object(mut root) = root else {
            return Err(crate::Error::Invalid(
                "el JSON de escritorios debe ser un objeto".into(),
            ));
        };
        let mut state = SavedState::default();
        state.order.root = root.keys().cloned().collect();
        let take_list = |map: &mut Map<String, Value>, key: &str| -> Value {
            map.shift_remove(key).unwrap_or(Value::Array(Vec::new()))
        };
        if let Some(Value::Object(stores)) = root.get_mut("stores") {
            state.layout = Layout::Stores;
            state.order.stores = stores.keys().cloned().collect();
            state.desktops = serde_json::from_value(take_list(stores, "desktop"))?;
            state.tabs = serde_json::from_value(take_list(stores, "tabs"))?;
        } else {
            state.desktops = serde_json::from_value(take_list(&mut root, "desktop"))?;
            state.tabs = serde_json::from_value(take_list(&mut root, "tabs"))?;
        }
        if let Some(Value::Object(ls)) = root.shift_remove("localStorage") {
            state.local_storage = ls;
        }
        state.extra = root;
        Ok(state)
    }

    /// Serializa en la misma disposición en que se leyó (plana si se creó de cero).
    pub fn to_json(&self) -> Result<String> {
        let desktops = serde_json::to_value(&self.desktops)?;
        let tabs = serde_json::to_value(&self.tabs)?;
        let mut root = self.extra.clone();
        match self.layout {
            Layout::Flat => {
                root.insert("desktop".into(), desktops);
                root.insert("tabs".into(), tabs);
            }
            Layout::Stores => {
                let mut stores = match root.shift_remove("stores") {
                    Some(Value::Object(m)) => m,
                    _ => Map::new(),
                };
                stores.insert("desktop".into(), desktops);
                stores.insert("tabs".into(), tabs);
                root.insert("stores".into(), Value::Object(reorder(stores, &self.order.stores)));
            }
        }
        if !self.local_storage.is_empty() || self.layout == Layout::Stores {
            root.insert("localStorage".into(), Value::Object(self.local_storage.clone()));
        }
        let root = reorder(root, &self.order.root);
        Ok(serde_json::to_string(&Value::Object(root))?)
    }
}

/// Lee el fichero JSON de escritorios y pestañas (ver la documentación del módulo para el formato).
pub fn load_desktops(path: &Path) -> Result<SavedState> {
    let text = std::fs::read_to_string(path)?;
    // Tolera el BOM que añaden algunas herramientas de Windows.
    SavedState::from_json(text.trim_start_matches('\u{feff}'))
}

/// Escribe el fichero JSON de escritorios y pestañas de forma atómica (temporal + renombrado).
pub fn save_desktops(path: &Path, state: &SavedState) -> Result<()> {
    let json = state.to_json()?;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(dir) = dir {
        std::fs::create_dir_all(dir)?;
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "desktops.json".to_string());
    let tmp = path.with_file_name(format!(".{file_name}.{}.tmp", &crate::Store::new_id()[..8]));
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(json.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAT: &str = r#"{"desktop":[{"id":"ctx","createdAt":"2026-01-01T00:00:00.000Z","updatedAt":"2026-01-02T00:00:00.000Z","background_image":{"resourceId":"img","colorPalette":[[1,2,3],[4,5,6]]},"items":[{"visible":false,"x":3,"y":4,"width":2,"height":5,"z":1792950911388,"id":"it","type":"resource","resourceId":"res","nuevo":7}],"raro":true},{"id":"$$default","items":[]}],"tabs":[{"id":"t1","createdAt":"a","updatedAt":"b","archived":false,"pinned":true,"magic":false,"index":0,"title":"T","icon":"","type":"page","initialLocation":"https://a.b","historyStackIds":["h1"],"currentHistoryIndex":0,"currentLocation":"https://a.b/c","resourceBookmark":null,"chatResourceBookmark":null,"resourceBookmarkedManually":false},{"id":"t2","index":1797162066948.0,"type":"page","scopeId":"ctx","pinned":0,"futuro":{"a":1}}]}"#;

    #[test]
    fn plano() {
        let state = SavedState::from_json(FLAT).unwrap();
        assert_eq!(state.desktops.len(), 2);
        let d = state.desktop("ctx").unwrap();
        assert_eq!(d.background_resource_id(), Some("img"));
        assert_eq!(d.background_image.as_ref().unwrap().color_palette().unwrap().len(), 2);
        assert_eq!(d.items[0].x, 3);
        assert_eq!(d.items[0].z, 1792950911388);
        assert_eq!(d.items[0].resource_id.as_deref(), Some("res"));
        assert_eq!(d.items[0].extra.get("nuevo"), Some(&Value::from(7)));
        assert_eq!(d.extra.get("raro"), Some(&Value::Bool(true)));
        assert!(state.desktop("$$default").unwrap().background_image.is_none());
        assert_eq!(state.pinned_tabs().len(), 1);
        let scoped = state.tabs_in_scope("ctx");
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].index, 1797162066948);
        assert!(scoped[0].extra.contains_key("futuro"));
        assert_eq!(state.tabs[0].location(), Some("https://a.b/c"));

        // Ida y vuelta: mismo contenido.
        let again = SavedState::from_json(&state.to_json().unwrap()).unwrap();
        assert_eq!(again, state);
    }

    #[test]
    fn exportacion_de_indexeddb() {
        let nested = format!(
            r#"{{"version":80,"stores":{{"cards":[],"desktop":{},"tabs":[],"userData":[{{"k":1}}]}},"localStorage":{{"activeTabId":"t1"}}}}"#,
            r#"[{"id":"ctx","items":[],"background_image":"solo-id"}]"#
        );
        let mut state = SavedState::from_json(&nested).unwrap();
        assert_eq!(state.desktops[0].background_resource_id(), Some("solo-id"));
        assert_eq!(state.local_storage_str("activeTabId"), Some("t1"));
        state.desktop_mut("otro").items.push(DesktopItem {
            id: "n".into(),
            visible: false,
            x: 1,
            y: 1,
            width: 3,
            height: 3,
            z: 5,
            item_type: "resource".into(),
            resource_id: Some("r".into()),
            space_id: None,
            extra: Map::new(),
        });
        let out: Value = serde_json::from_str(&state.to_json().unwrap()).unwrap();
        assert_eq!(out["version"], 80);
        assert_eq!(out["stores"]["userData"][0]["k"], 1);
        assert_eq!(out["stores"]["desktop"].as_array().unwrap().len(), 2);
        assert_eq!(out["localStorage"]["activeTabId"], "t1");
        assert!(out.get("desktop").is_none());
    }
}
