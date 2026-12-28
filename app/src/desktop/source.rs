//! Lo que pinta cada tarjeta, sacado del almacén de Surf (`surf_store`): tipo, título, texto, imagen, favicon, origen.
//! Se resuelve una vez por tarjeta y se guarda en caché (las consultas no se repiten en cada fotograma).
use std::path::PathBuf;

use surf_store::{resource_type as rt, ImageRef, Kind, Store};

use super::media::MediaSrc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardKind {
    /// `image/*`: solo la imagen a sangre.
    Image,
    /// Enlaces, artículos, publicaciones (YouTube…), documentos: imagen arriba, título, extracto y origen.
    Link,
    /// Nota de Surf: el texto de la nota.
    Note,
    /// Cualquier otro fichero (PDF, zip, vídeo, audio…): bloque de color con el icono del tipo.
    File,
    /// Contexto (`type: "space"`).
    Context,
    /// El recurso o el contexto ya no existe (Surf quita la tarjeta al montar el escritorio).
    Missing,
    /// No se pudo leer (almacén no disponible): se pinta vacía pero se conserva.
    Unknown,
}

#[derive(Clone, Debug)]
pub struct CardData {
    pub kind: CardKind,
    pub resource_id: Option<String>,
    pub space_id: Option<String>,
    pub resource_type: String,
    pub title: String,
    pub text: String,
    pub image: Option<MediaSrc>,
    pub favicon: Option<MediaSrc>,
    /// Icono de Surf para el pie cuando no hay favicon (`link`, `docs`…) → se pinta el globo.
    pub source_text: String,
    /// Adónde lleva «Abrir como pestaña» (enlaces).
    pub url: Option<String>,
    /// `canonicalUrl` o `sourceURI` («Copiar URL»).
    pub copy_url: Option<String>,
    /// Fichero del recurso.
    pub path: Option<PathBuf>,
    /// Icono del tipo de archivo y tono (0-359) del bloque de color (`hsl(suma de códigos del id % 360 …)`).
    pub file_icon: &'static str,
    pub hue: f32,
    /// Contexto: emoji y par de colores.
    pub emoji: String,
    pub colors: Option<[String; 2]>,
    pub count: i64,
}

impl CardData {
    fn empty(kind: CardKind) -> Self {
        Self {
            kind,
            resource_id: None,
            space_id: None,
            resource_type: String::new(),
            title: String::new(),
            text: String::new(),
            image: None,
            favicon: None,
            source_text: String::new(),
            url: None,
            copy_url: None,
            path: None,
            file_icon: "file-default",
            hue: 0.0,
            emoji: String::new(),
            colors: None,
            count: 0,
        }
    }

    pub fn is_image(&self) -> bool {
        self.resource_type.starts_with("image/")
    }
}

/// `uR` de Surf: suma de los códigos de los caracteres del id, módulo 360.
pub fn hue_of(id: &str) -> f32 {
    (id.encode_utf16().map(|c| c as u64).sum::<u64>() % 360) as f32
}

/// Icono del tipo de archivo (familia Tabler, como `filetype-*` de Surf).
pub fn file_icon(mime: &str) -> &'static str {
    let m = mime.to_ascii_lowercase();
    if m.starts_with("image/") {
        "file-image"
    } else if m.starts_with("video/") {
        "file-video"
    } else if m.starts_with("audio/") {
        "file-audio"
    } else if m.contains("zip") || m.contains("compressed") || m.contains("tar") || m.contains("7z") || m.contains("rar") || m.contains("bittorrent") {
        "file-archive"
    } else if m.contains("sheet") || m.contains("excel") || m.contains("csv") {
        "file-spreadsheet"
    } else if m.contains("presentation") || m.contains("powerpoint") {
        "file-presentation"
    } else if m.starts_with("font/") {
        "file-font"
    } else if m.contains("javascript") || m.contains("json") || m.contains("xml") || m.contains("html") || m.starts_with("text/x-") {
        "file-code"
    } else if m.contains("pdf") || m.starts_with("text/") || m.contains("document") || m.contains("msword") {
        "file-document"
    } else if m.contains("executable") || m.contains("msdownload") || m.contains("octet-stream") || m.contains("x-msi") {
        "file-application"
    } else {
        "file-default"
    }
}

fn image_src(store: &Store, r: &ImageRef) -> Option<MediaSrc> {
    match r {
        ImageRef::Url(u) if u.starts_with("http://") || u.starts_with("https://") => Some(MediaSrc::Url(u.clone())),
        ImageRef::Url(_) => None,
        ImageRef::Resource(id) => store.get_resource(id).ok().flatten().map(|r| MediaSrc::File(r.path)),
    }
}

/// Datos de una tarjeta de recurso. `None` en `store` = almacén no disponible.
pub fn resource_card(store: Option<&Store>, id: &str) -> CardData {
    let Some(store) = store else { return CardData::empty(CardKind::Unknown) };
    let item = match store.get_resource(id) {
        Ok(Some(item)) => item,
        Ok(None) => return CardData::empty(CardKind::Missing),
        Err(_) => return CardData::empty(CardKind::Unknown),
    };
    let mut c = CardData::empty(CardKind::File);
    c.resource_id = Some(item.id.clone());
    c.resource_type = item.resource_type.clone();
    c.copy_url = item.url().map(str::to_owned);
    c.path = Some(item.path.clone());
    c.hue = hue_of(&item.id);
    c.file_icon = file_icon(&item.resource_type);
    c.title = item.name.clone();
    if item.resource_type.starts_with("image/") {
        c.kind = CardKind::Image;
        c.image = Some(MediaSrc::File(item.path.clone()));
        return c;
    }
    if item.resource_type == rt::NOTE {
        c.kind = CardKind::Note;
        c.text = store.note_text(&item.id).unwrap_or_default().trim().to_owned();
        c.source_text = crate::i18n::tr("Nota").into();
        return c;
    }
    if item.kind == Kind::Link {
        c.kind = CardKind::Link;
        let pv = store.resource_preview(&item);
        if let Some(t) = pv.title.filter(|t| !t.trim().is_empty()) {
            c.title = t;
        }
        // El extracto, en texto plano (los documentos traen HTML).
        c.text = match pv.content_kind {
            Some(surf_store::ContentKind::Plain) | None => pv.content.unwrap_or_default(),
            Some(_) => surf_store::text::html_to_text(&pv.content.unwrap_or_default()),
        }
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
        c.image = pv.image.as_ref().and_then(|r| image_src(store, r)).or_else(|| item.preview_image_resource().and_then(|p| image_src(store, &ImageRef::Resource(p.to_owned()))));
        c.url = pv.url.clone().or_else(|| item.url().map(str::to_owned));
        if let Some(src) = pv.source.filter(|_| pv.show_source).or(pv.author) {
            c.source_text = src.text.unwrap_or_default();
            c.favicon = src.image_url.filter(|u| u.starts_with("http")).map(MediaSrc::Url);
        }
        if c.source_text.is_empty() {
            c.source_text = item.hostname().unwrap_or_default();
        }
        if c.favicon.is_none() {
            if let Some(host) = item.hostname() {
                c.favicon = Some(MediaSrc::Url(format!("https://www.google.com/s2/favicons?domain={host}&sz=48")));
            }
        }
        return c;
    }
    // Ficheros: nombre y, al pie, el origen o el tipo.
    c.kind = CardKind::File;
    if c.title.is_empty() {
        c.title = surf_store::type_label(&item.resource_type);
    }
    c.source_text = item.hostname().unwrap_or_else(|| surf_store::type_label(&item.resource_type));
    c
}

/// Datos de una tarjeta de contexto.
pub fn space_card(store: Option<&Store>, id: &str) -> CardData {
    let Some(store) = store else { return CardData::empty(CardKind::Unknown) };
    let space = match store.get_space(id) {
        Ok(Some(s)) => s,
        Ok(None) => return CardData::empty(CardKind::Missing),
        Err(_) => return CardData::empty(CardKind::Unknown),
    };
    let mut c = CardData::empty(CardKind::Context);
    c.space_id = Some(space.id.clone());
    c.title = space.name().to_owned();
    c.emoji = space.data.emoji().unwrap_or_default().to_owned();
    c.colors = space.data.colors();
    c.hue = hue_of(&space.id);
    c.count = store.space_entry_counts().ok().and_then(|v| v.into_iter().find(|(s, _)| *s == space.id).map(|(_, n)| n)).unwrap_or(0);
    c
}

/// Contextos para «Añadir al contexto»: (id, nombre, emoji), fijados primero.
pub fn spaces(store: Option<&Store>) -> Vec<(String, String, String)> {
    let Some(store) = store else { return Vec::new() };
    let Ok(s) = store.sorted_spaces() else { return Vec::new() };
    s.pinned
        .iter()
        .chain(s.unpinned.iter())
        .filter(|sp| !sp.name().is_empty() && !sp.name().ends_with(".tempspace"))
        .map(|sp| (sp.id.clone(), sp.name().to_owned(), sp.data.emoji().unwrap_or_default().to_owned()))
        .collect()
}

/// MIME de un fichero soltado sobre el escritorio, por su extensión.
pub fn mime_of(path: &std::path::Path) -> String {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "exe" => "application/x-msdownload",
        "torrent" => "application/x-bittorrent",
        _ => "application/octet-stream",
    }
    .to_owned()
}
