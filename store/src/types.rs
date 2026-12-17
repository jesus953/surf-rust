//! Constantes de Surf: tipos de recurso, nombres de etiqueta y contextos integrados.

/// Tipos de recurso (`resources.resource_type`). Los propios de Surf empiezan por `application/vnd.space.`;
/// el resto son tipos MIME normales (`image/jpeg`, `application/pdf`, `application/zip`…).
pub mod resource_type {
    /// Prefijo de todos los tipos propios de Surf.
    pub const SPACE_PREFIX: &str = "application/vnd.space.";
    /// Nota de Surf. El fichero es el HTML del editor (tiptap).
    pub const NOTE: &str = "application/vnd.space.document.space-note";
    /// Documento genérico (Notion, Google Docs…). Fichero JSON.
    pub const DOCUMENT: &str = "application/vnd.space.document";
    /// Enlace guardado. Fichero JSON (`title`, `description`, `image`, `icon`, `provider`, `url`…).
    pub const LINK: &str = "application/vnd.space.link";
    /// Artículo extraído de una página. Fichero JSON (`title`, `excerpt`, `images`, `site_name`…).
    pub const ARTICLE: &str = "application/vnd.space.article";
    /// Publicación (prefijo). Fichero JSON.
    pub const POST: &str = "application/vnd.space.post";
    /// Vídeo de YouTube.
    pub const POST_YOUTUBE: &str = "application/vnd.space.post.youtube";
    /// Publicación de Reddit.
    pub const POST_REDDIT: &str = "application/vnd.space.post.reddit";
    /// Publicación de Twitter/X.
    pub const POST_TWITTER: &str = "application/vnd.space.post.twitter";
    /// Mensaje de chat (prefijo).
    pub const CHAT_MESSAGE: &str = "application/vnd.space.chat-message";
    /// Hilo de chat (prefijo).
    pub const CHAT_THREAD: &str = "application/vnd.space.chat-thread";
    /// Anotación (resaltado o comentario sobre otro recurso). Oculta por defecto en «Mis cosas».
    pub const ANNOTATION: &str = "application/vnd.space.annotation";
    /// Entrada de historial guardada como recurso. Siempre oculta en «Mis cosas».
    pub const HISTORY_ENTRY: &str = "application/vnd.space.history-entry";
    /// PDF.
    pub const PDF: &str = "application/pdf";
}

/// Nombres de etiqueta (`resource_tags.tag_name`).
pub mod tag {
    /// Cómo se guardó: `download`, `screenshot`, `drag/browser`, `drag/local`, `paste`, `import`,
    /// `generated` (surflet/código generado), `chat` (lo llevan todas las notas), `page-right-click`.
    pub const SAVED_WITH_ACTION: &str = "savedWithAction";
    /// Copia de `resources.resource_type`. La pone el backend en todos los recursos; los filtros por tipo van contra ella.
    pub const TYPE: &str = "type";
    /// `false` en todos los recursos vivos (la pone el backend al crear). Los listados filtran `deleted = false`.
    pub const DELETED: &str = "deleted";
    /// Host de `source_uri`. La pone el backend al crear si el recurso tiene origen.
    pub const HOSTNAME: &str = "hostname";
    /// URL canónica de la página de la que salió (normalizada: sin `www.` ni barra final).
    pub const CANONICAL_URL: &str = "canonicalUrl";
    /// Id del recurso anotado (solo en anotaciones).
    pub const ANNOTATES: &str = "annotates";
    /// Hashtag libre (puede repetirse).
    pub const HASHTAG: &str = "hashtag";
    /// Origen automático de un contexto «en vivo» (`rss`).
    pub const SPACE_SOURCE: &str = "spaceSource";
    /// `true`/`false`: si el usuario ya abrió el recurso.
    pub const VIEWED_BY_USER: &str = "viewedByUser";
    /// Recurso creado en segundo plano (p. ej. la página que se pasó al chat). **Su mera presencia** lo oculta
    /// de «Mis cosas»; Surf la quita cuando el usuario lo guarda de verdad.
    pub const SILENT: &str = "silent";
    /// **Su mera presencia** lo oculta de «Mis cosas» (notas recién creadas y aún vacías, elementos de RSS).
    pub const HIDE_IN_EVERYTHING: &str = "hideInEverything";
    /// Fecha de publicación de la fuente (ISO 8601).
    pub const SOURCE_PUBLISHED_AT: &str = "sourcePublishedAt";
    /// `true` en recursos creados solo para dárselos al chat. Va junto a `silent`.
    pub const CREATED_FOR_CHAT: &str = "createdForChat";
    /// Hash del contenido (código generado).
    pub const CONTENT_HASH: &str = "contentHash";
    /// Id de otro recurso (imagen) que sirve de miniatura. Al borrar el recurso, Surf borra también esa imagen.
    pub const PREVIEW_IMAGE_RESOURCE: &str = "previewImageResource";
    /// Preferencias de vista del usuario para ese recurso.
    pub const USER_VIEW_PREFS: &str = "userViewPreferences";
    /// Id de una sesión de chat (`ai_sessions.id`) enlazada a una nota. Una nota puede tener muchas.
    pub const LINKED_CHAT: &str = "linkedChat";
    /// `partial` | `complete` | `error`: estado de extracción de un enlace importado.
    pub const DATA_STATE: &str = "dataState";
    /// Versión del protocolo de un surflet.
    pub const SURFLET_PROTOCOL_VERSION: &str = "surfletProtocolVersion";
    /// `true`: la nota cambió y sus embeddings se regenerarán cuando hagan falta (la pone el backend).
    pub const GENERATE_LAZY_EMBEDDINGS: &str = "generateLazyEmbeddings";
    /// Etiqueta heredada de versiones antiguas.
    pub const HORIZON_ID: &str = "horizonId";
}

/// Valores de `space_entries.manually_added`.
pub mod entry_origin {
    /// La añadió la consulta inteligente (IA) del contexto.
    pub const LLM_QUERY: i64 = 0;
    /// La añadió el usuario. Es el valor normal.
    pub const MANUALLY_ADDED: i64 = 1;
    /// Excluida a mano de un contexto «en vivo»: no se muestra.
    pub const BLACKLISTED: i64 = 2;
}

/// Identificadores de los contextos integrados de «Mis cosas». No existen en la tabla `spaces`: el renderer
/// los fabrica y guarda sus ajustes en `localStorage` (`builtInSpace_<id>`).
pub mod builtin {
    /// «Library»: todo lo guardado (recursos visibles + contextos).
    pub const EVERYTHING: &str = "all";
    /// «Inbox»: lo guardado que aún no está en ningún contexto.
    pub const INBOX: &str = "inbox";
    /// «Notes»: todas las notas visibles.
    pub const NOTES: &str = "notes";
    /// «Contexts»: todos los contextos.
    pub const ALL_SPACES: &str = "all-contexts";
    /// Contextos fijados (vista interna; no tiene fila propia en la columna izquierda).
    pub const PINNED_SPACES: &str = "pinned-spaces";
    /// «History»: historial de navegación.
    pub const BROWSING_HISTORY: &str = "browsing-history";
    /// Nombre de carpeta de los contextos temporales, que Surf nunca muestra.
    pub const TEMP_SPACE_NAME: &str = ".tempspace";

    /// Definición de un contexto integrado tal y como la declara el renderer.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct BuiltinSpace {
        /// Identificador (`all`, `inbox`…).
        pub id: &'static str,
        /// Nombre que muestra Surf (en inglés; no pasa por la traducción).
        pub folder_name: &'static str,
        /// Descripción que muestra la cabecera.
        pub description: &'static str,
        /// Nombre del icono de Surf.
        pub icon: &'static str,
    }

    /// Los cinco contextos integrados, en el orden del renderer. «Inbox» solo se muestra si el ajuste
    /// `save_to_active_context` está desactivado; con los ajustes por defecto se ven los otros cuatro.
    pub const ALL: [BuiltinSpace; 5] = [
        BuiltinSpace {
            id: INBOX,
            folder_name: "Inbox",
            description: "Your recent saves waiting to be organized into contexts",
            icon: "circle-dot",
        },
        BuiltinSpace {
            id: EVERYTHING,
            folder_name: "Library",
            description: "Everything you've collected in one place",
            icon: "save",
        },
        BuiltinSpace {
            id: ALL_SPACES,
            folder_name: "Contexts",
            description: "All your contexts in one place",
            icon: "grid",
        },
        BuiltinSpace {
            id: NOTES,
            folder_name: "Notes",
            description: "All your notes in one place",
            icon: "docs",
        },
        BuiltinSpace {
            id: BROWSING_HISTORY,
            folder_name: "History",
            description: "Your browsing history across all contexts",
            icon: "history",
        },
    ];

    /// `true` si `id` es uno de los identificadores integrados (incluido `pinned-spaces`).
    pub fn is_builtin(id: &str) -> bool {
        matches!(
            id,
            EVERYTHING | INBOX | NOTES | ALL_SPACES | PINNED_SPACES | BROWSING_HISTORY
        )
    }
}

/// Pares de colores (degradado) entre los que Surf elige al azar al crear un contexto sin emoji ni icono.
pub const SPACE_COLOR_PAIRS: [[&str; 2]; 20] = [
    ["#76E0FF", "#4EC9FB"],
    ["#76FFB4", "#4FFBA0"],
    ["#7FFF76", "#4FFA4C"],
    ["#D8FF76", "#BAFB4E"],
    ["#FFF776", "#FBE24E"],
    ["#FFE076", "#FBC94E"],
    ["#FFBA76", "#FB8E4E"],
    ["#FF7676", "#FB4E4E"],
    ["#FF76BA", "#FB4EC9"],
    ["#D876FF", "#BA4EFB"],
    ["#7676FF", "#4E4EFB"],
    ["#76B4FF", "#4EA0FB"],
    ["#76FFE0", "#4EFBC9"],
    ["#76FFD8", "#4EFBBF"],
    ["#76FFF7", "#4EFBE2"],
    ["#76FFB4", "#4FFBA0"],
    ["#76FF76", "#4FFB4E"],
    ["#A4FF76", "#8EFB4E"],
    ["#FFF776", "#FBE24E"],
    ["#FFE076", "#FBC94E"],
];

/// Grupo al que pertenece un recurso en «Mis cosas», según su tipo.
///
/// Es la clasificación del filtro «por tipo» del renderer. Cada recurso cae en un solo `Kind`, pero ojo con
/// el filtro «Links» de Surf, que en realidad incluye también las notas (ver [`crate::KindFilter::Links`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Nota de Surf (`application/vnd.space.document.space-note`).
    Note,
    /// Cualquier otro tipo propio de Surf (`application/vnd.space.*`): enlaces, artículos, vídeos de YouTube,
    /// publicaciones, documentos, anotaciones…
    Link,
    /// `image/*`, `video/*` o `audio/*`.
    Media,
    /// Todo lo demás: PDF, zip, ejecutables, torrents…
    File,
}

impl Kind {
    /// Clasifica un `resource_type`.
    pub fn from_type(resource_type: &str) -> Kind {
        if resource_type == resource_type::NOTE {
            Kind::Note
        } else if resource_type.starts_with(resource_type::SPACE_PREFIX) {
            Kind::Link
        } else if is_media_type(resource_type) {
            Kind::Media
        } else {
            Kind::File
        }
    }
}

pub(crate) fn is_media_type(t: &str) -> bool {
    t.starts_with("image/") || t.starts_with("video/") || t.starts_with("audio/")
}

/// Nombre legible de un tipo de recurso, como el que usa Surf de reserva en las tarjetas
/// (`image/png` → `PNG`, `application/vnd.space.link` → `Link`, desconocido → el propio tipo).
pub fn type_label(resource_type: &str) -> String {
    const TABLE: &[(&str, &str)] = &[
        ("image/png", "PNG"),
        ("image/jpeg", "JPEG"),
        ("image/gif", "GIF"),
        ("image/svg+xml", "SVG"),
        ("image/bmp", "BMP"),
        ("image/webp", "WebP"),
        ("image/tiff", "TIFF"),
        ("video/mp4", "MP4"),
        ("video/ogg", "OGG"),
        ("video/webm", "WebM"),
        ("video/quicktime", "QuickTime"),
        ("video/x-msvideo", "AVI"),
        ("audio/mpeg", "MP3"),
        ("audio/ogg", "OGG"),
        ("audio/wav", "WAV"),
        ("audio/webm", "WebM"),
        ("text/plain", "Text"),
        ("text/markdown", "Markdown"),
        ("text/x-markdown", "Markdown"),
        ("text/html", "HTML"),
        ("text/css", "CSS"),
        ("text/csv", "CSV"),
        ("font/otf", "OTF"),
        ("font/ttf", "TTF"),
        ("font/woff", "WOFF"),
        ("font/woff2", "WOFF2"),
        ("application/json", "JSON"),
        ("application/xml", "XML"),
        ("application/pdf", "PDF"),
        ("application/javascript", "JavaScript"),
        ("application/zip", "ZIP"),
        ("application/msword", "Word"),
        ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "Word"),
        ("application/vnd.ms-excel", "Excel"),
        ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "Excel"),
        ("application/vnd.ms-powerpoint", "PowerPoint"),
        ("application/vnd.openxmlformats-officedocument.presentationml.presentation", "PowerPoint"),
        ("application/epub+zip", "EPUB"),
        ("application/x-rar-compressed", "RAR"),
        ("application/x-7z-compressed", "7Z"),
        ("application/x-tar", "TAR"),
        ("application/gzip", "GZIP"),
        ("application/x-bzip2", "BZIP2"),
        ("application/x-xz", "XZ"),
        ("application/vnd.rar", "RAR"),
        ("application/vnd.oasis.opendocument.text", "OpenDocument Text"),
        ("application/vnd.oasis.opendocument.spreadsheet", "OpenDocument Spreadsheet"),
        ("application/vnd.oasis.opendocument.presentation", "OpenDocument Presentation"),
        ("application/vnd.oasis.opendocument.graphics", "OpenDocument Graphics"),
        ("application/vnd.oasis.opendocument.chart", "OpenDocument Chart"),
        ("application/vnd.oasis.opendocument.formula", "OpenDocument Formula"),
        ("application/vnd.oasis.opendocument.database", "OpenDocument Database"),
        ("application/vnd.oasis.opendocument.image", "OpenDocument Image"),
        ("application/x-apple-diskimage", "Apple Disk Image"),
        ("application/vnd.space.link", "Link"),
        ("application/vnd.space.article", "Article"),
        ("application/vnd.space.post", "Post"),
        ("application/vnd.space.chat-message", "Comment"),
        ("application/vnd.space.chat-thread", "Chat"),
        ("application/vnd.space.document.space-note", "Document"),
        ("application/vnd.space.document", "Document"),
        ("application/vnd.space.table-column", "Table Column"),
        ("application/vnd.space.table", "Table"),
        ("application/vnd.space.annotation", "Annotation"),
        ("application/vnd.space.history-entry", "Link"),
    ];
    if resource_type.is_empty() {
        return "unknown".to_string();
    }
    if let Some((_, label)) = TABLE.iter().find(|(k, _)| *k == resource_type) {
        return (*label).to_string();
    }
    if let Some((_, label)) = TABLE.iter().find(|(k, _)| resource_type.contains(k)) {
        return (*label).to_string();
    }
    resource_type.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clasifica() {
        assert_eq!(Kind::from_type(resource_type::NOTE), Kind::Note);
        assert_eq!(Kind::from_type(resource_type::POST_YOUTUBE), Kind::Link);
        assert_eq!(Kind::from_type("image/webp"), Kind::Media);
        assert_eq!(Kind::from_type("video/mp4"), Kind::Media);
        assert_eq!(Kind::from_type("application/pdf"), Kind::File);
        assert_eq!(Kind::from_type("binary/octet-stream"), Kind::File);
        assert_eq!(type_label("application/vnd.space.post.youtube"), "Post");
        assert_eq!(type_label("application/x-bittorrent"), "application/x-bittorrent");
        assert!(builtin::is_builtin("all") && !builtin::is_builtin("x"));
    }
}
