# surf-store

Capa de datos en Rust compatible con el perfil de **Surf 0.5.18** (Deta Surf, Electron). Abre los datos que ya
tiene el usuario (`<perfil>/sffs_backend/`) y lee y escribe en el mismo formato que el backend original, de
modo que el Surf de verdad puede seguir abriendo ese perfil.

- API síncrona, sin `async`. Rust 2021. Sin APIs propias de Windows (compila igual en Linux).
- Dependencias: `rusqlite` (*bundled*, con FTS5), `serde`, `serde_json`, `uuid`, `chrono`, `sha2`, `url`,
  `unicode-segmentation`, `unicode-normalization`, `html-escape`.
- **Ojo:** activa la característica `preserve_order` de `serde_json` (para reescribir el JSON de los contextos
  con las claves en su orden). Al depender de esta biblioteca, `serde_json::Map` pasa a conservar el orden de
  inserción en todo el programa en vez de ordenar las claves.
- No forma parte de ningún *workspace*; tiene su propia carpeta `target/`.

```toml
[dependencies]
surf-store = { path = "../store" }
```

## Uso rápido

```rust
use surf_store::{ListOptions, KindFilter, SearchOptions, SpaceData, Store, NewChatMessage};

let store = Store::open(profile_dir)?;            // o open_read_only / open_or_create

// Contextos
for s in store.list_spaces()? { println!("{} {}", s.data.emoji().unwrap_or(""), s.name()); }
let ctx = store.create_space(&SpaceData::named("Viajes").with_emoji("✈️").with_pinned(true))?;
store.rename_space(&ctx.id, "Viajes 2027")?;

// «Mis cosas»: Library, 50 por página, con los datos de la tarjeta
let page = store.list(&ListOptions::everything().page(50, 0).with_previews())?;
let fotos = store.list_resources(&ListOptions::space(&ctx.id).kind(KindFilter::Media))?;

// Notas
let note = store.create_note(Some("Ideas"), Some("<p>Hola</p>"))?;
store.write_note(&note.id, "<p>Hola, mundo</p>")?;      // false si no cambió nada
store.rename_note(&note.id, "Ideas sueltas")?;
store.add_resource_to_space(&ctx.id, &note.id)?;
let html = store.read_note(&note.id)?;

// Búsqueda (FTS5 trigram, como Surf)
let hits = store.search("mundo", &SearchOptions::default())?;

// Historial y sugerencias de la barra de comandos
let e = store.add_navigation("https://example.com/a", "")?;
store.set_history_title(&e.id, "Ejemplo")?;
let since = Some(surf_store::days_ago_ms(90));
let host = store.search_history_by_hostname_prefix("exam", since)?;   // sugerencia «Hostname» (la 1.ª)
let hist = store.search_history("ejem", since)?;                      // sugerencia «History» (5 primeras)

// Chats
let chat = store.create_chat_session("", "")?;
store.append_chat_message(&chat.id, &NewChatMessage::user("¿Qué tal?"))?;
store.append_chat_message(&chat.id, &NewChatMessage::assistant("Bien.", vec![]))?;

// Escritorios y pestañas (JSON exportado de IndexedDB)
let mut state = surf_store::load_desktops(json_path)?;
let desktop = state.desktop_mut(&ctx.id);
surf_store::save_desktops(json_path, &state)?;
```

`cargo run --example dump -- <perfil>` imprime un resumen (cuentas por tipo y por vista, notas, contextos,
historial, chats) sin enseñar ningún texto del usuario.

## API pública

| Zona | Funciones de `Store` |
|---|---|
| Abrir | `open`, `open_read_only`, `open_or_create`, `profile_dir`, `resources_dir`, `db_path`, `is_read_only`, `set_busy_timeout`, `connection`, `user_version`, `integrity_check`, `checkpoint`, `new_id` |
| Contextos | `list_spaces`, `list_spaces_raw`, `sorted_spaces`, `get_space`, `default_space`, `search_spaces`, `create_space`, `update_space`, `patch_space`, `rename_space`, `set_space_pinned`, `delete_space`, `move_space_to_index` |
| Entradas | `space_entries`, `space_entry_counts`, `spaces_of_resource`, `add_resources_to_space`, `add_resource_to_space`, `remove_resources_from_space`, `remove_resource_from_space`, `delete_space_entries`, `sub_spaces`, `add_sub_spaces`, `remove_sub_spaces`, `move_space` |
| «Mis cosas» | `list`, `list_resources`, `count_by_kind`, `count_by_type`, `list_resource_ids_by_tags` |
| Recursos | `get_resource`, `get_resources`, `resource_preview`, `resource_file_path`, `read_resource_bytes`, `read_resource_json`, `find_by_url`, `create_resource`, `write_resource_data`, `delete_resource(s)`, `add_tag`, `update_tag`, `set_tag`, `remove_tag`, `remove_tag_by_id`, `update_metadata`, `rename_resource`, `mark_saved_by_user` |
| Notas | `list_notes`, `list_notes_in_space`, `get_note`, `read_note`, `note_text`, `write_note`, `create_note`, `rename_note`, `delete_note`, `delete_note_if_empty`, `link_chat_to_note` |
| Búsqueda | `search`, `search_resources` |
| Historial | `add_navigation`, `add_search`, `add_history_entry`, `get_history_entry`, `get_history_entries`, `update_history_entry`, `set_history_title`, `recent_history`, `history_view`, `history_count`, `search_history`, `search_history_by_hostname_prefix`, `delete_history_entry`, `clear_history` |
| Chats | `list_chat_sessions`, `search_chat_sessions`, `get_chat_session`, `create_chat_session`, `rename_chat_session`, `delete_chat_session`, `chat_messages`, `append_chat_message`, `clear_chat_messages` |
| JSON | funciones libres `load_desktops(path)`, `save_desktops(path, &state)`; `SavedState::{from_json, to_json, desktop, desktop_mut, pinned_tabs, tabs_in_scope, local_storage_str}` |

Tipos principales: `ResourceItem` (id, `resource_type`, `kind`, `name`, `source_uri`, `tags`, fechas, `path`,
`space_ids`, `preview`), `Tags`/`Tag`, `Kind`, `KindFilter`, `Scope`, `ListOptions`, `Page<T>`, `Entry`,
`Preview`/`ImageRef`/`Attribution`, `Space`/`SpaceData`/`SpaceEntry`/`SortBy`/`Order`, `NoteInfo`,
`SearchOptions`/`SearchResults`/`SearchHit`, `HistoryEntry`, `ChatSession`/`ChatMessage`/`ChatSource`,
`SavedState`/`Desktop`/`DesktopItem`/`DesktopBackground`/`SavedTab`, `TagFilter`/`TagOp`/`SpaceFilter`,
`NewResource`. Constantes: módulos `resource_type`, `tag`, `builtin`, `entry_origin`, y `SPACE_COLOR_PAIRS`.
Utilidades: `time` (formatos de fecha), `urls` (URL canónica, host, «misma página»), `text` (troceado, HTML a
texto). Todo está documentado con `cargo doc`.

## Lo que se encontró en el perfil

### Ficheros

- `sffs_backend/surf-0-01.sqlite` (+ `-wal`/`-shm`): `journal_mode = wal`, `user_version = 2`, claves foráneas
  activas en el backend (los borrados en cascada dependen de ellas).
- `sffs_backend/resources/<id>`: un fichero por recurso, **sin extensión**, con el id como nombre.
- `sffs_backend/index.usearch`: embeddings. No se lee ni se toca.
- **`resources.resource_path` es una ruta absoluta del perfil ORIGINAL** (`C:\Users\…\AppData\Roaming\Surf\…`),
  también en una copia. Esta biblioteca nunca la usa tal cual: toma solo el nombre del fichero y lo busca en
  la carpeta `resources` del perfil abierto (`ResourceItem::path`). Así una copia jamás escribe en el original.
  Los recursos nuevos guardan la ruta absoluta dentro del perfil abierto, como haría Surf.

### Tipos de recurso y formato de su fichero

| `resource_type` | `Kind` | Fichero |
|---|---|---|
| `application/vnd.space.document.space-note` | `Note` | HTML del editor tiptap (UTF-8): `<p>`, `<h1-3>`, listas, tablas, `<a>`, y los bloques propios de la IA `<output>` y `<generation>`. Vacía = `""` o `<p></p>` |
| `application/vnd.space.link` | `Link` | JSON: `title, description, image, icon, provider, url, author, type, language, keywords[], content_html, content_plain, date_published, date_modified` |
| `application/vnd.space.article` | `Link` | JSON: `title, url, excerpt, content_html, content_plain, images[], site_name, site_icon, author, author_image, author_url, date_published, date_updated, lang, direction, word_count, category_name, category_url, stats{views, comments}` |
| `application/vnd.space.post.youtube` (y `.post.*`) | `Link` | JSON: `post_id, title, url, excerpt, content_html, content_plain, images[], video[], links[], author, author_fullname, author_image, author_url, parent_title, parent_url, site_name, site_icon, date_published, date_edited, edited, lang, stats{views, up_votes, down_votes, comments}` |
| `image/*`, `video/*`, `audio/*` | `Media` | los bytes originales |
| `application/pdf`, `application/zip`, `application/x-bittorrent`, ejecutables… | `File` | los bytes originales |

Otros tipos que conoce el renderer y no aparecen en este perfil: `…document` (Notion, Google Docs),
`…chat-message`, `…chat-thread`, `…table`, `…annotation` (oculta por defecto), `…history-entry` (siempre oculta).

La tarjeta de «Mis cosas» (`Preview`) se calcula como en el renderer: título = nombre o `title` del JSON; texto =
`description` (enlace) o `excerpt`/`content_plain` (artículo); imagen = etiqueta `previewImageResource`, o
`image`/`images[0]`, o `https://img.youtube.com/vi/<post_id>/mqdefault.jpg` en YouTube, o el propio recurso si
es una imagen; origen = `provider`/`site_name` o el host, con favicon de
`https://www.google.com/s2/favicons?domain=<host>&sz=48` si el JSON no trae icono.

### Metadatos y texto (tablas FTS5 *trigram*)

- `resource_metadata(id, resource_id, name, source_uri, alt, user_context)`: una fila por recurso. `name` es el
  título (vacío en notas sin título e imágenes pegadas); `source_uri`, la URL de origen (vacía en las notas).
- `resource_text_content(id, resource_id, content, content_type, metadata)`: el texto indexado, **troceado**.
  `content_type` visto: `note`, `article`, `link`, `image` (OCR). `metadata` es
  `{"timestamp":null,"url":"<source_uri>","page":null}`.
- **Sorpresa:** el texto de una nota se indexa como **HTML crudo**, no como texto plano: el backend trocea el
  fichero por frases (Unicode UAX #29) en trozos de hasta 2000 bytes con 1 frase de solape, normaliza a NFC,
  quita los caracteres de control y decodifica las entidades. `text::chunk_like_surf` lo reproduce y da
  **exactamente** las mismas filas que dejó Surf en las 5 notas del perfil de referencia (hay una prueba).

### Etiquetas (`resource_tags`)

Todas las de `tag::*` están documentadas en el código. Las que mandan:

| Etiqueta | Significado |
|---|---|
| `type` | copia del tipo; la pone el backend. Los filtros por tipo van contra ella |
| `deleted` | `false` en todo recurso vivo; los listados exigen `deleted=false` |
| `hostname` | host de `source_uri` (la pone el backend al crear) |
| `savedWithAction` | `download`, `drag/local`, `drag/browser`, `paste`, `screenshot`, `import`, `page-right-click`, `generated` (surflets), `chat` (todas las notas) |
| `canonicalUrl` | URL de la página, normalizada (https, sin `www.` ni `/` final; YouTube solo `?v=`) |
| `silent` | creado en segundo plano (p. ej. la página que se pasó al chat). **Su mera presencia lo oculta** |
| `hideInEverything` | **su mera presencia lo oculta** (nota recién creada y vacía, elementos de RSS) |
| `createdForChat` | acompaña a `silent` en lo creado solo para el chat |
| `viewedByUser`, `sourcePublishedAt`, `spaceSource`, `hashtag`, `annotates`, `dataState`, `contentHash`, `userViewPreferences`, `surfletProtocolVersion` | ver código |
| `previewImageResource` | id de la imagen-miniatura; al borrar el recurso se borra también |
| `linkedChat` | id de sesión de chat enlazada a una nota (una nota puede tener decenas) |
| `generateLazyEmbeddings` | la nota cambió; Surf regenerará sus embeddings cuando los necesite |

`updateResourceTag` de Surf hace un `UPDATE` y por tanto **no crea** la etiqueta si no existía
(`Store::update_tag` lo replica; `set_tag` es la versión que sí la crea).

### Contextos (`spaces`)

- `spaces.name` es un **objeto JSON**, no un nombre. Claves reales: `showInSidebar, liveModeEnabled,
  smartFilterQuery, sql_query, embedding_query, sortBy, builtIn, default, index, sources, folderName, emoji,
  imageIcon, pinned, useAsBrowsingContext, nestingData{parentSpaces, childSpaces, hasChildren, hasParents},
  selectedNoteResource`. Otras: `colors` (par de colores), `icon`, `description`, `sortOrder`, `viewType`,
  `viewDensity`, `imported`. `SpaceData` conserva el objeto entero y lo reescribe byte a byte igual si no se toca.
- Icono, por preferencia: `icon` → `emoji` → `imageIcon` (data-URL) → `colors` (`SpaceData::icon_string`).
- Orden de la lista: por `index` (el renderer renumera al cargar); grupos «Fijados» (`pinned`) y resto.
  El contexto «Home» lleva `default: true`. Los llamados `.tempspace` nunca se muestran.
- `sortBy`: `resource_added_to_space` (por defecto al crear), `resource_updated` (lo que usa la vista si falta),
  `resource_created`, `resource_source_published`; los antiguos `created_at`/`updated_at`/`source_published_at`
  se traducen.
- `space_entries.manually_added`: `1` a mano, `0` añadida por la consulta de IA, `2` excluida (no se muestra).
- **Integrados** (no están en la tabla; el renderer los fabrica y guarda sus ajustes en `localStorage`
  `builtInSpace_<id>`): `all` «Library», `inbox` «Inbox», `notes` «Notes», `all-contexts` «Contexts»,
  `pinned-spaces`, `browsing-history` «History». La columna izquierda enseña Library, Contexts, Notes e History.
- Borrar un contexto borra sus entradas (cascada), no sus recursos, y renumera los `index` restantes.

### Qué enseña «Mis cosas» (`Store::list`)

«Visible» = `NonHiddenDefaultTags` del renderer: `deleted=false`, tipo ≠ historial, tipo ≠ anotación, y **sin**
etiqueta `hideInEverything` ni `silent`.

| Vista | Contenido | Orden |
|---|---|---|
| Library (`all`) | recursos visibles **+ todos los contextos** como tarjetas | `created_at` descendente |
| Inbox (`inbox`) | visibles que no están en ningún contexto (`manually_added = 1`) | `updated_at` desc. |
| Notes (`notes`) | visibles de tipo nota | `updated_at` desc. |
| Un contexto | todas sus entradas menos las excluidas, **sin** filtro de visibilidad, más sus subcontextos | `sortBy`/`sortOrder` del contexto |

Filtro por tipo (`KindFilter`): `media` = `image/ video/ audio/`; `notes` = nota; `files` = ni `vnd.space` ni
multimedia; `links` = todo `application/vnd.space.*` — **incluidas las notas**, porque su tipo empieza así (es
lo que hace Surf); `surflets` = `savedWithAction=generated`; `contexts` = solo contextos.
En el perfil de referencia: 145 recursos, 110 visibles (35 media, 68 files, 7 links de los que 5 son notas).

### Notas

- Crear: nombre = título o `""` (la interfaz pinta «New Note»); etiquetas `savedWithAction=chat` y, si nace sin
  título ni texto, `hideInEverything=true`. El bloc de notas lista todas; «Mis cosas», solo las visibles.
- Guardar: Surf compara el SHA-256; si cambió, escribe el fichero, guarda el hash en
  `resource_content_hashes`, rehace las filas `note` de `resource_text_content`, pone
  `generateLazyEmbeddings`, apunta un trabajo en `post_processing_jobs` (`{"type":"finished"}`) y toca
  `updated_at`. `write_note` hace todo eso (escritura atómica) menos los embeddings.
- Renombrar = cambiar `resource_metadata.name`. Borrar = **borrado real** (filas + fichero; la columna
  `deleted` no se usa). Al cambiar de nota, Surf borra la anterior si quedó vacía (`delete_note_if_empty`).

### Historial

`entry_type` = `Navigation` (url + título, `search_query` NULL) o `Search` (solo `search_query`); las importadas,
`ImportChrome`, etc. El título de una navegación nunca es NULL (`""` si aún no se sabe). Las pestañas guardan los
ids en `historyStackIds`. `search_history` usa el mismo SQL que el backend (una fila por URL, 25 como mucho);
como `lower()` y `LIKE` de SQLite solo entienden ASCII, **«Únicas» no coincide con «únicas»** — igual que en Surf.

### Chats

`ai_sessions` (título y `system_prompt` casi siempre vacíos; 52 sesiones, solo 5 con mensajes) y
`ai_session_messages` (sin id; orden por `created_at`): `role` `user`/`assistant`, `msg_type` `text`,
`is_context=1`+`truncatable=1` en los mensajes de contexto que Surf inyecta (JSON, no se muestran).
`sources` es una columna BLOB que guarda **texto**: `""` o un array JSON de citas
`{id, uid, resource_id, metadata{timestamp, url, page}}`.

### Fechas

| Dónde | Formato |
|---|---|
| Todas las `created_at`; `updated_at` de contextos, entradas, historial, chats, trabajos | `2026-12-14 20:21:56.869916500+00:00` (chrono `%F %T%.f%:z`, fracción de 0/3/6/9 cifras, siempre UTC) |
| `resources.updated_at` | `2026-12-14 20:21:58` (`datetime('now')` de SQLite; lo pone cada cambio de etiqueta, metadatos o contenido) |
| JSON de IndexedDB | `2026-12-14T20:21:56.869Z` |

Los dos primeros ordenan bien como texto. Las fechas se exponen como `String` tal cual; `time::parse` las
convierte a `chrono::DateTime<Utc>` y `time::now()` / `time::now_iso()` generan las nuevas.

### JSON de escritorios y pestañas

`load_desktops` acepta `{"desktop":[…],"tabs":[…]}` y también la salida de `tools/export-idb.js`
(`{"version","stores":{"desktop","tabs",…},"localStorage"}`), y reescribe en la misma disposición sin perder
ningún campo (comprobado con `run/import/horizon-idb.json`: ida y vuelta idéntica).

- `desktop.id` = id del contexto (o `$$default`). **`background_image` no es un id**: es
  `{resourceId, colorPalette: [[r,g,b] × 5]}` y falta si no hay fondo (`Desktop::background_resource_id()`).
- Tarjeta: `x, y, width, height` en celdas; `z` = marca de tiempo en ms; `type` `resource`/`space`.
- Pestaña: además de los campos previstos lleva `scopeId` (su contexto); `index` de las no fijadas es
  `Date.now()` de su creación.

## Pruebas

`cargo test` → 26 pruebas (9 unitarias, 9 de lectura, 7 de escritura, 1 de documentación).

- **Lectura**: contra la copia `%LOCALAPPDATA%\Temp\s60\Surf` (o `SURF_STORE_TEST_PROFILE`), abierta en solo
  lectura; si no está, se omiten. Solo hechos estructurales.
- **Escritura**: cada prueba corre sobre un perfil vacío recién creado y sobre una copia de trabajo del perfil
  real en `store/testdata-tmp/` (se borra sola). Al terminar comprueban `PRAGMA integrity_check`,
  `foreign_key_check`, el `integrity-check` de las dos tablas FTS5 y que siguen respondiendo a `MATCH`.

## Lo que NO cubre

- **Embeddings / búsqueda semántica** (`index.usearch`, `embedding_resources`): no se generan ni se limpian.
  Al borrar un recurso sus filas de `embedding_resources` caen en cascada, pero su vector sigue en el índice.
- **Procesado de contenido que no sea de notas**: OCR de imágenes, texto de PDF, de artículos y transcripciones
  de YouTube. `create_resource`/`write_resource_data` escriben el fichero, pero no rellenan
  `resource_text_content` para esos tipos (no saldrán en la búsqueda por contenido hasta que el Surf original
  los reprocese).
- Limpieza de títulos con IA al guardar, extracción de páginas, fuentes RSS de contextos «en vivo», consultas
  inteligentes (`sql_query`).
- La tabla `apps`, la importación de historial/marcadores de otros navegadores y `sub_space_entries` más allá
  de añadir/quitar/mover.
- Referencias que viven fuera de la SQLite: al borrar un recurso o un contexto hay que quitar a mano sus
  tarjetas del escritorio, los `resourceBookmark` de las pestañas y las pestañas del contexto (JSON).
- Migraciones de esquema: no hay. Al abrir solo se comprueba que estén las tablas de Surf 0.5.18
  (`user_version = 2`); un perfil existente nunca se altera, y `open_or_create` crea ese mismo esquema.
- Abrir en solo lectura una base en WAL actualiza su fichero `-shm` (no el `.sqlite` ni el `-wal`).
