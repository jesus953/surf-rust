//! Datos de la tarjeta de un recurso, como los calcula el renderer de Surf (`getResourcePreview`).
//!
//! Formato de los ficheros de recurso (`sffs_backend/resources/<id>`, sin extensión), según el tipo:
//!
//! * **Nota** (`application/vnd.space.document.space-note`): HTML del editor tiptap en UTF-8 (`<p>`, `<h1>`…,
//!   tablas, y los bloques propios `<output>` / `<generation>` de las respuestas de la IA). Vacía = `""` o `<p></p>`.
//! * **Enlace** (`application/vnd.space.link`): JSON `{title, description, image, icon, provider, url, author,
//!   content_html, content_plain, date_published, date_modified, keywords[], language, type}`.
//! * **Artículo** (`application/vnd.space.article`): JSON `{title, url, excerpt, content_html, content_plain,
//!   images[], site_name, site_icon, author, author_image, author_url, date_published, date_updated, lang,
//!   direction, word_count, category_name, category_url, stats{views, comments}}`.
//! * **Publicación** (`application/vnd.space.post.*`; YouTube incluido): JSON `{post_id, title, url, excerpt,
//!   content_html, content_plain, images[], video[], links[], author, author_fullname, author_image, author_url,
//!   parent_title, parent_url, site_name, site_icon, date_published, date_edited, edited, lang, stats{…}}`.
//! * **Imágenes, vídeo, audio, PDF y demás ficheros**: los bytes originales tal cual.

use serde_json::Value;

use crate::resources::ResourceItem;
use crate::types::{resource_type as rt, tag, type_label};
use crate::urls;

/// Formato del texto de [`Preview::content`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentKind {
    /// Texto plano.
    Plain,
    /// HTML (documentos importados).
    Html,
    /// HTML de nota de Surf (tiptap).
    RichText,
}

/// Imagen de una tarjeta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageRef {
    /// Otro recurso (o el propio, si es una imagen): Surf lo sirve como `surf://resource/<id>`.
    Resource(String),
    /// URL remota.
    Url(String),
}

/// Línea de origen o de autor del pie de la tarjeta.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attribution {
    /// Texto (nombre del sitio, host, autor…).
    pub text: Option<String>,
    /// Icono remoto (favicon del sitio o avatar del autor).
    pub image_url: Option<String>,
    /// Nombre de un icono de Surf (`link`, `docs`, `code-block`) cuando no hay imagen.
    pub icon: Option<String>,
}

/// Lo que Surf pinta en la tarjeta de un recurso (vista completa).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Preview {
    /// Título de la tarjeta.
    pub title: Option<String>,
    /// Texto o HTML de la tarjeta.
    pub content: Option<String>,
    /// Formato de `content`.
    pub content_kind: Option<ContentKind>,
    /// Imagen de la tarjeta.
    pub image: Option<ImageRef>,
    /// URL a la que lleva.
    pub url: Option<String>,
    /// Origen (sitio).
    pub source: Option<Attribution>,
    /// Autor.
    pub author: Option<Attribution>,
    /// Par de colores de fondo (Reddit, Twitter).
    pub theme: Option<[String; 2]>,
    /// `true` si la tarjeta lleva pie de metadatos (Surf no lo pinta en imágenes; en YouTube solo el autor).
    pub show_source: bool,
}

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|x| !x.is_empty())
}

fn first_string(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|x| !x.is_empty())
}

fn non_empty(text: &str) -> Option<String> {
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

fn clean_provider(text: &str) -> String {
    let t = text.trim();
    if t == "Wikimedia Foundation, Inc." {
        "Wikipedia".to_string()
    } else {
        t.to_string()
    }
}

/// Surf descarta la descripción genérica de los repositorios de GitHub.
fn clean_description(text: Option<String>, host: Option<&str>) -> Option<String> {
    let text = text?;
    if host == Some("github.com")
        && text.starts_with("Contribute to ")
        && text.contains(" development by creating an account on GitHub.")
    {
        return None;
    }
    Some(text)
}

const FIGMA_HOSTS: [&str; 2] = ["figma.com", "www.figma.com"];

/// Calcula la tarjeta de un recurso. Nunca falla: si el fichero falta o no se entiende, devuelve lo que se
/// pueda sacar de los metadatos.
pub(crate) fn build_preview(item: &ResourceItem) -> Preview {
    let ty = item.resource_type.as_str();
    let canonical = item.tags.get(tag::CANONICAL_URL).filter(|u| !u.is_empty());
    let url = canonical
        .map(str::to_string)
        .or_else(|| non_empty(&item.source_uri));
    let preview_image = item
        .preview_image_resource()
        .filter(|x| !x.is_empty())
        .map(|id| ImageRef::Resource(id.to_string()));
    let from_source = item.tags.has(tag::SPACE_SOURCE);
    let user_context = if from_source {
        non_empty(&item.user_context)
    } else {
        None
    };
    let name = non_empty(&item.name);

    let mut p = Preview {
        show_source: true,
        ..Default::default()
    };

    if ty == rt::NOTE {
        let html = std::fs::read_to_string(&item.path).unwrap_or_default();
        p.content = if crate::text::note_html_is_empty(&html) {
            None
        } else {
            Some(html)
        };
        p.content_kind = Some(ContentKind::RichText);
        p.image = preview_image;
        p.url = url;
        p.source = Some(Attribution {
            text: Some(name.unwrap_or_else(|| "Note".to_string())),
            image_url: None,
            icon: Some("docs".to_string()),
        });
        return p;
    }

    if ty.starts_with(rt::SPACE_PREFIX) {
        // Tipos JSON.
        let data: Value = std::fs::read(&item.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or(Value::Null);
        let data_url = s(&data, "url");
        let host = canonical
            .map(str::to_string)
            .or_else(|| data_url.clone())
            .and_then(|u| urls::hostname(&u));
        let favicon = host.as_deref().map(urls::favicon_url);
        let is_figma = host.as_deref().is_some_and(|h| FIGMA_HOSTS.contains(&h));
        p.url = data_url.clone().or(url);

        if ty == rt::LINK {
            let description = clean_description(s(&data, "description"), host.as_deref());
            p.title = name.or_else(|| s(&data, "title"));
            p.content = if is_figma {
                None
            } else {
                user_context.or(description)
            };
            p.content_kind = Some(ContentKind::Plain);
            p.image = preview_image.or_else(|| s(&data, "image").map(ImageRef::Url));
            p.source = Some(Attribution {
                text: s(&data, "provider")
                    .map(|x| clean_provider(&x))
                    .or_else(|| host.clone())
                    .or_else(|| Some(type_label(ty))),
                image_url: s(&data, "icon").or(favicon),
                icon: Some("link".to_string()),
            });
        } else if ty == rt::ARTICLE {
            let excerpt = clean_description(
                s(&data, "excerpt").or_else(|| s(&data, "content_plain")),
                host.as_deref(),
            );
            p.title = name.or_else(|| s(&data, "title"));
            p.content = if is_figma {
                None
            } else {
                user_context.or(excerpt)
            };
            p.content_kind = Some(ContentKind::Plain);
            p.image = preview_image.or_else(|| first_string(&data, "images").map(ImageRef::Url));
            p.source = Some(Attribution {
                text: s(&data, "site_name")
                    .map(|x| clean_provider(&x))
                    .or_else(|| host.clone())
                    .or_else(|| Some(type_label(ty))),
                image_url: s(&data, "site_icon").or(favicon),
                icon: Some("link".to_string()),
            });
        } else if ty.starts_with(rt::POST) {
            let is_youtube = ty == rt::POST_YOUTUBE;
            let mut image: Option<String> = None;
            if ty == rt::POST_REDDIT {
                p.theme = Some(["#ff4500".to_string(), "#ff7947".to_string()]);
            } else if ty == rt::POST_TWITTER {
                p.theme = Some(["#000".to_string(), "#252525".to_string()]);
            } else if is_youtube {
                let video_id = s(&data, "post_id").or_else(|| {
                    data_url
                        .as_deref()
                        .and_then(|u| url::Url::parse(u).ok())
                        .and_then(|u| {
                            u.query_pairs()
                                .find(|(k, _)| k == "v")
                                .map(|(_, v)| v.into_owned())
                        })
                });
                image = video_id
                    .map(|id| format!("https://img.youtube.com/vi/{id}/mqdefault.jpg"))
                    .or_else(|| first_string(&data, "images"));
            }
            let excerpt = s(&data, "excerpt").or_else(|| s(&data, "content_plain"));
            let data_title = s(&data, "title");
            // Surf solo pinta el título si no repite el texto de la publicación.
            let name_differs = name.is_some() && name != excerpt;
            let title_differs = data_title.is_some() && data_title != excerpt;
            p.title = if name_differs || title_differs {
                name.or(data_title)
            } else {
                None
            };
            p.content = if is_youtube {
                None
            } else {
                user_context.or(excerpt)
            };
            p.content_kind = Some(ContentKind::Plain);
            p.image = preview_image.or_else(|| image.map(ImageRef::Url));
            let source_text = if ty == rt::POST_REDDIT {
                s(&data, "parent_title")
            } else {
                s(&data, "site_name")
            };
            p.source = Some(Attribution {
                text: source_text
                    .or_else(|| host.clone())
                    .or_else(|| Some(type_label(ty))),
                image_url: favicon,
                icon: Some("link".to_string()),
            });
            p.author = Some(Attribution {
                text: s(&data, "author").or_else(|| s(&data, "parent_title")),
                image_url: s(&data, "author_image"),
                icon: None,
            });
            // En las tarjetas de YouTube el pie solo lleva el autor.
            p.show_source = !is_youtube;
        } else if ty.starts_with(rt::DOCUMENT) {
            p.title = name.or_else(|| s(&data, "title"));
            p.content = user_context
                .or_else(|| s(&data, "content_html").filter(|h| h != "<p></p>"));
            p.content_kind = Some(ContentKind::Html);
            p.image = preview_image;
            p.source = Some(Attribution {
                text: s(&data, "editor_name"),
                image_url: favicon,
                icon: None,
            });
            p.author = Some(Attribution {
                text: s(&data, "author"),
                image_url: s(&data, "author_image"),
                icon: None,
            });
        } else if ty == rt::ANNOTATION {
            let inner = data.get("data").cloned().unwrap_or(Value::Null);
            p.title = name;
            p.content = s(&inner, "content_plain");
            p.content_kind = Some(ContentKind::Plain);
            p.image = preview_image;
            p.url = canonical.map(str::to_string).or_else(|| s(&inner, "url"));
            p.source = Some(Attribution {
                text: host.clone().or_else(|| Some(type_label(ty))),
                image_url: favicon,
                icon: None,
            });
        } else {
            p.title = name
                .or_else(|| s(&data, "title"))
                .or_else(|| Some(type_label(ty)));
            p.content = s(&data, "content_plain");
            p.content_kind = Some(ContentKind::Plain);
            p.image = preview_image.or_else(|| s(&data, "image").map(ImageRef::Url));
            p.source = Some(Attribution {
                text: s(&data, "provider")
                    .map(|x| clean_provider(&x))
                    .or_else(|| host.clone())
                    .or_else(|| Some(type_label(ty))),
                image_url: s(&data, "icon").or(favicon),
                icon: Some("link".to_string()),
            });
        }
        return p;
    }

    let host = canonical.and_then(urls::hostname);
    if ty.starts_with("image/") {
        p.image = Some(preview_image.unwrap_or_else(|| ImageRef::Resource(item.id.clone())));
        p.url = url;
        p.source = Some(Attribution {
            text: name
                .or_else(|| host.clone())
                .or_else(|| canonical.map(str::to_string))
                .or_else(|| Some(type_label(ty))),
            image_url: host.as_deref().map(urls::favicon_url),
            icon: None,
        });
        p.show_source = false;
        return p;
    }

    if item.is_surflet() {
        p.title = name;
        p.image = preview_image;
        p.url = url;
        p.source = Some(Attribution {
            text: Some(match &host {
                Some(h) => format!("Generated on {h}"),
                None => "Surflet".to_string(),
            }),
            image_url: None,
            icon: Some("code-block".to_string()),
        });
        return p;
    }

    // Fichero cualquiera.
    let label = type_label(ty);
    let source_text = match (&host, canonical) {
        (Some(h), _) => h.clone(),
        (None, Some(c)) if c.starts_with("file://") || c.starts_with("/Users/") => {
            format!("Local {label}")
        }
        _ => label,
    };
    p.title = name;
    p.image = preview_image;
    p.url = url;
    p.source = Some(Attribution {
        text: Some(source_text),
        image_url: host.as_deref().map(urls::favicon_url),
        icon: None,
    });
    p
}
