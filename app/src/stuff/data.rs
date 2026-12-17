//! Datos de «Mis cosas» sobre `surf_store` (sin interfaz): guardar una página, un archivo, unos bytes o un texto
//! como lo hace Surf 0.5.18, y renombrar, borrar y mover entre contextos. Todo lo que escribe pasa por aquí y está
//! cubierto por las pruebas de abajo (`cargo test stuff::`).
use serde_json::{json, Value};
use surf_ai::extract::{PageExtract, PageKind};
use surf_store::{entry_origin, resource_type as rt, tag, NewResource, ResourceItem, SpaceData, Store};

/// Lo que se sabe de una pestaña al guardarla.
#[derive(Debug, Clone, Default)]
pub struct PageInfo {
    pub url: String,
    /// Título de la pestaña (`tab.title`).
    pub title: String,
    /// Resultado del script de extracción (`surf_ai::extract::page_script`), si la página respondió a tiempo.
    pub extract: Option<PageExtract>,
}

/// Resultado de guardar.
#[derive(Debug, Clone)]
pub struct Saved {
    pub resource: ResourceItem,
    /// `true` si ya existía y solo se marcó como guardado por el usuario (no se duplica).
    pub existed: bool,
}

pub type Result<T> = std::result::Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn has(item: &ResourceItem, name: &str) -> bool {
    item.tags.has(name)
}

fn has_true(item: &ResourceItem, name: &str) -> bool {
    item.tags.has_value(name, "true")
}

/// Surf quita `&t=…` de las URL de YouTube antes de guardarlas (`bookmarkPage`).
pub fn clean_url(url: &str) -> String {
    let host = url.split_once("://").map(|(_, r)| r.split(['/', '?', '#']).next().unwrap_or("")).unwrap_or("");
    if ["youtube.com", "youtu.be", "youtube.de", "www.youtube.com", "www.youtu.be", "www.youtube.de"].contains(&host) {
        if let Some(i) = url.find("&t") {
            return url[..i].to_owned();
        }
    }
    url.to_owned()
}

/// ¿Se puede guardar esta dirección? (Surf no guarda sus propias páginas `surf://`, ni páginas vacías.)
pub fn savable_url(url: &str) -> bool {
    let u = url.trim();
    !(u.is_empty() || u.starts_with("about:") || u.starts_with("surf://") || u.starts_with("data:") || u.starts_with("file:") || u.starts_with("edge:") || u.starts_with("chrome:"))
}

/// Recurso que Surf asocia a una página al detectarla (`getResourcesFromSourceURL` + el filtro de la detección):
/// el primero que no sea anotación, entrada de historial, Surflet generado, ni algo creado solo para el chat y
/// oculto.
pub fn bookmark_of(store: &Store, url: &str) -> Option<ResourceItem> {
    let url = clean_url(url);
    let found = store.find_by_url(&url).ok()?;
    found.into_iter().find(|r| {
        r.resource_type != rt::ANNOTATION
            && r.resource_type != rt::HISTORY_ENTRY
            && !r.tags.has_value(tag::SAVED_WITH_ACTION, "generated")
            && !(has_true(r, tag::HIDE_IN_EVERYTHING) && has_true(r, tag::CREATED_FOR_CHAT))
    })
}

/// `resourceBookmarkedManually` tras la detección: el recurso está guardado «de verdad» (no es uno silencioso
/// creado para el chat, ni uno de una fuente de contexto en vivo oculto).
pub fn is_saved_by_user(item: &ResourceItem) -> bool {
    !has(item, tag::SILENT) && !(has(item, tag::HIDE_IN_EVERYTHING) && has(item, tag::SPACE_SOURCE))
}

/// ¿Está guardada esta página? (botón de guardar de la pestaña).
pub fn page_saved(store: &Store, url: &str) -> Option<ResourceItem> {
    bookmark_of(store, url).filter(is_saved_by_user)
}

fn opt(s: &Option<String>) -> Value {
    match s {
        Some(v) => Value::from(v.as_str()),
        None => Value::Null,
    }
}

/// Tipo, JSON y nombre del recurso de una página extraída, con las claves en el orden de Surf (ver
/// `store/README.md`, «Tipos de recurso»).
pub fn page_resource(page: &PageInfo) -> (String, Value, String) {
    let url = clean_url(&page.url);
    let Some(x) = &page.extract else {
        // Sin detección: `createResourceLink({title, url})`.
        return (rt::LINK.into(), json!({ "title": page.title, "url": url }), page.title.clone());
    };
    let d = &x.data;
    let m = &x.metadata;
    let title = d.title.clone().filter(|t| !t.trim().is_empty()).or_else(|| m.title.clone().filter(|t| !t.trim().is_empty())).unwrap_or_else(|| page.title.clone());
    match x.kind {
        PageKind::Article => (
            rt::ARTICLE.into(),
            json!({
                "title": title, "url": url, "excerpt": opt(&d.excerpt), "content_html": opt(&d.content_html),
                "content_plain": d.content_plain, "images": d.images, "site_name": opt(&d.site_name),
                "site_icon": opt(&d.site_icon), "author": opt(&d.author), "author_image": Value::Null,
                "author_url": Value::Null, "date_published": opt(&d.date_published), "date_updated": opt(&d.date_updated),
                "lang": opt(&d.lang), "direction": opt(&d.direction), "word_count": d.word_count,
                "category_name": Value::Null, "category_url": Value::Null,
                "stats": { "views": Value::Null, "comments": Value::Null }
            }),
            title,
        ),
        PageKind::Youtube => {
            let yt = x.youtube.as_ref();
            let vid = yt.map(|y| y.video_id.clone()).unwrap_or_default();
            let ytitle = yt.and_then(|y| y.title.clone()).unwrap_or_else(|| title.clone());
            let desc = yt.and_then(|y| y.description.clone()).or_else(|| m.description.clone());
            (
                rt::POST_YOUTUBE.into(),
                json!({
                    "post_id": vid, "title": ytitle, "url": url, "excerpt": opt(&desc), "content_html": Value::Null,
                    "content_plain": desc.clone().unwrap_or_default(),
                    "images": if vid.is_empty() { Vec::<String>::new() } else { vec![format!("https://img.youtube.com/vi/{vid}/mqdefault.jpg")] },
                    "video": [], "links": [], "author": opt(&yt.and_then(|y| y.channel.clone())), "author_fullname": Value::Null,
                    "author_image": Value::Null, "author_url": Value::Null, "parent_title": Value::Null, "parent_url": Value::Null,
                    "site_name": "YouTube", "site_icon": opt(&m.icon), "date_published": opt(&m.date_published),
                    "date_edited": Value::Null, "edited": Value::Null, "lang": opt(&m.language),
                    "stats": { "views": Value::Null, "up_votes": Value::Null, "down_votes": Value::Null, "comments": Value::Null }
                }),
                ytitle,
            )
        }
        PageKind::Link => (
            rt::LINK.into(),
            json!({
                "title": title, "description": opt(&m.description), "image": opt(&m.image), "icon": opt(&m.icon),
                "provider": opt(&m.provider), "url": url, "author": opt(&m.author), "type": opt(&m.og_type),
                "language": opt(&m.language), "keywords": m.keywords, "content_html": opt(&d.content_html),
                "content_plain": d.content_plain, "date_published": opt(&m.date_published),
                "date_modified": opt(&m.date_modified)
            }),
            title,
        ),
    }
}

/// «Guardar» una pestaña (`bookmarkPage` de Surf con `silent: false`):
/// - una página de Surf (`surf://resource/<id>`) devuelve su recurso;
/// - si la página ya tiene recurso (mismo `canonicalUrl`), no se duplica: se marca como guardado por el usuario
///   (`markResourceAsSavedByUser`: fuera `silent`/`hideInEverything`/`createdForChat` y sube arriba en Library),
///   se actualiza nombre y origen y, si hay extracción nueva, el contenido;
/// - si no, se crea un enlace / artículo / publicación con `canonicalUrl` y `viewedByUser=true`.
pub fn save_page(store: &Store, page: &PageInfo) -> Result<Saved> {
    if let Some(id) = page.url.strip_prefix("surf://resource/").or_else(|| page.url.strip_prefix("surf://surf/resource/")) {
        let r = store.get_resource(id.split(['?', '#', '/']).next().unwrap_or(id)).map_err(err)?.ok_or("recurso no encontrado")?;
        return Ok(Saved { resource: r, existed: true });
    }
    if !savable_url(&page.url) {
        return Err("esta página no se puede guardar".into());
    }
    let url = clean_url(&page.url);
    if let Some(existing) = bookmark_of(store, &url) {
        store.mark_saved_by_user(&existing.id).map_err(err)?;
        // Sin título conocido se deja el que tenía.
        let title = Some(page.title.as_str()).filter(|t| !t.trim().is_empty());
        store.update_metadata(&existing.id, title, Some(&url), None, None).map_err(err)?;
        if page.extract.is_some() && existing.resource_type.starts_with(rt::SPACE_PREFIX) && !existing.is_note() {
            // `freshWebview`: se refresca el contenido con lo extraído ahora.
            let (_, data, name) = page_resource(page);
            store.write_resource_data(&existing.id, data.to_string().as_bytes()).map_err(err)?;
            let name = if name.trim().is_empty() { page.title.clone() } else { name };
            store.update_metadata(&existing.id, Some(&name), Some(&url), None, None).map_err(err)?;
        }
        let r = store.get_resource(&existing.id).map_err(err)?.ok_or("recurso no encontrado")?;
        return Ok(Saved { resource: r, existed: true });
    }
    let (kind, data, name) = page_resource(page);
    let new = NewResource {
        resource_type: kind,
        name,
        source_uri: url.clone(),
        tags: vec![(tag::CANONICAL_URL.into(), url), (tag::VIEWED_BY_USER.into(), "true".into())],
        data: Some(data.to_string().into_bytes()),
        ..Default::default()
    };
    let r = store.create_resource(&new).map_err(err)?;
    Ok(Saved { resource: r, existed: false })
}

/// Guarda unos bytes (imagen o archivo de una página, contenido pegado…). `action` = `savedWithAction` de Surf
/// (`download`, `page-right-click`, `paste`, `drag/local`, `drag/browser`, `screenshot`…). `source_url` es la URL de
/// origen (vacía si no hay); con ella se pone `canonicalUrl` como hace Surf con las descargas.
pub fn save_bytes(store: &Store, bytes: Vec<u8>, mime: &str, name: &str, source_url: &str, action: &str) -> Result<ResourceItem> {
    let mut tags = vec![(tag::SAVED_WITH_ACTION.to_string(), action.to_string())];
    if !source_url.is_empty() && !source_url.starts_with("data:") {
        tags.push((tag::CANONICAL_URL.into(), source_url.into()));
    }
    let new = NewResource {
        resource_type: if mime.is_empty() { "application/octet-stream".into() } else { mime.into() },
        name: name.into(),
        source_uri: if source_url.starts_with("data:") { String::new() } else { source_url.into() },
        tags,
        data: Some(bytes),
        ..Default::default()
    };
    store.create_resource(&new).map_err(err)
}

/// Guarda un archivo del disco (soltado desde el Explorador: `drag/local`).
pub fn save_file(store: &Store, path: &std::path::Path, action: &str) -> Result<ResourceItem> {
    let bytes = std::fs::read(path).map_err(err)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    save_bytes(store, bytes, &crate::desktop::source::mime_of(path), &name, "", action)
}

/// Texto pegado o soltado: una URL se guarda como enlace (`createResourceLink`), cualquier otro texto como nota.
pub fn save_text(store: &Store, text: &str, action: &str) -> Result<ResourceItem> {
    let t = text.trim();
    if t.is_empty() {
        return Err("texto vacío".into());
    }
    if (t.starts_with("http://") || t.starts_with("https://")) && !t.contains(char::is_whitespace) {
        if let Some(existing) = bookmark_of(store, t) {
            store.mark_saved_by_user(&existing.id).map_err(err)?;
            return store.get_resource(&existing.id).map_err(err)?.ok_or_else(|| "recurso no encontrado".into());
        }
        let new = NewResource {
            resource_type: rt::LINK.into(),
            name: t.into(),
            source_uri: t.into(),
            tags: vec![(tag::SAVED_WITH_ACTION.into(), action.into()), (tag::CANONICAL_URL.into(), t.into())],
            data: Some(json!({ "title": t, "url": t }).to_string().into_bytes()),
            ..Default::default()
        };
        return store.create_resource(&new).map_err(err);
    }
    let html: String = t.split("\n\n").map(|p| format!("<p>{}</p>", html_escape(p).replace('\n', "<br>"))).collect();
    let note = store.create_note(Some(""), Some(&html)).map_err(err)?;
    // Una nota con texto no debe quedar oculta.
    let _ = store.remove_tag(&note.id, tag::HIDE_IN_EVERYTHING);
    store.set_tag(&note.id, tag::SAVED_WITH_ACTION, action).map_err(err)?;
    store.get_resource(&note.id).map_err(err)?.ok_or_else(|| "nota no encontrada".into())
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// «Editar título»: el nombre del recurso (`resource_metadata.name`).
pub fn rename(store: &Store, id: &str, title: &str) -> Result<()> {
    store.rename_resource(id, title.trim()).map_err(err)
}

/// «Borrar de Mis cosas»: borrado real del recurso (filas y fichero), como Surf.
pub fn delete(store: &Store, ids: &[String]) -> Result<()> {
    store.delete_resources(ids).map_err(err)
}

/// «Añadir al contexto» (entrada `manually_added = 1`).
pub fn add_to_space(store: &Store, space: &str, ids: &[String]) -> Result<usize> {
    store.add_resources_to_space(space, ids, entry_origin::MANUALLY_ADDED).map_err(err)
}

/// «Quitar del contexto»: el recurso sigue en Mis cosas.
pub fn remove_from_space(store: &Store, space: &str, ids: &[String]) -> Result<usize> {
    store.remove_resources_from_space(space, ids).map_err(err)
}

#[allow(dead_code)] // API: mover entre contextos (aún sin gesto propio en la interfaz; Surf solo añade al soltar).
/// Mover de un contexto a otro (arrastrar de una tarjeta a otro contexto de la columna izquierda con el contexto
/// abierto): se añade al destino y se quita del origen.
pub fn move_to_space(store: &Store, from: Option<&str>, to: &str, ids: &[String]) -> Result<()> {
    add_to_space(store, to, ids)?;
    if let Some(f) = from.filter(|f| *f != to) {
        remove_from_space(store, f, ids)?;
    }
    Ok(())
}

/// «Nuevo contexto» de Mis cosas: `folderName` «New Context» fijado, con un par de colores al azar.
pub fn create_context(store: &Store, name: &str) -> Result<String> {
    let s = store.create_space(&SpaceData::named(name).with_pinned(true)).map_err(err)?;
    Ok(s.id)
}

pub fn rename_context(store: &Store, id: &str, name: &str) -> Result<()> {
    store.rename_space(id, name.trim()).map(|_| ()).map_err(err)
}

pub fn set_context_pinned(store: &Store, id: &str, pinned: bool) -> Result<()> {
    store.set_space_pinned(id, pinned).map(|_| ()).map_err(err)
}

/// Borra el contexto (y sus entradas), no sus recursos.
pub fn delete_context(store: &Store, id: &str) -> Result<()> {
    store.delete_space(id).map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use surf_store::{ListOptions, Scope};

    struct Tmp(std::path::PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fresh() -> (Tmp, Store) {
        let dir = std::env::temp_dir().join(format!("surf-stuff-test-{}", Store::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open_or_create(&dir).unwrap();
        (Tmp(dir), store)
    }

    fn check(store: &Store) {
        store.integrity_check().expect("integrity_check");
    }

    fn visible_ids(store: &Store, opts: &ListOptions) -> Vec<String> {
        store.list(opts).unwrap().items.iter().map(|e| e.id().to_owned()).collect()
    }

    fn extract(kind: &str) -> PageExtract {
        let j = json!({
            "version": 1, "kind": kind, "url": "https://example.com/a", "title": "Doc", "lang": "es", "selection": "",
            "readerable": kind == "article", "truncated": false,
            "data": { "title": "Título extraído", "url": "https://example.com/a", "site_name": "Ejemplo", "excerpt": "Resumen",
                      "content_plain": "Texto de prueba", "content_html": null, "images": ["https://example.com/i.png"], "word_count": 3 },
            "metadata": { "title": "Meta", "description": "Descripción", "image": "https://example.com/og.png", "icon": null,
                          "provider": "Ejemplo", "type": "website", "keywords": ["a"] },
            "youtube": null
        });
        surf_ai::extract::parse_page_result(&j.to_string()).unwrap()
    }

    #[test]
    fn saving_again_without_title_keeps_the_name() {
        let (_t, store) = fresh();
        let page = |title: &str| PageInfo { url: "https://example.com/x".into(), title: title.into(), extract: None };
        save_page(&store, &page("Receta")).unwrap();
        let again = save_page(&store, &page("")).unwrap();
        assert!(again.existed && again.resource.name == "Receta");
    }

    #[test]
    fn save_link_without_extraction() {
        let (_t, store) = fresh();
        let s = save_page(&store, &PageInfo { url: "https://www.example.com/page/".into(), title: "Página".into(), extract: None }).unwrap();
        assert!(!s.existed);
        let r = &s.resource;
        assert_eq!(r.resource_type, rt::LINK);
        assert_eq!(r.name, "Página");
        assert_eq!(r.tags.get(tag::VIEWED_BY_USER), Some("true"));
        assert_eq!(r.tags.get(tag::CANONICAL_URL), Some("https://example.com/page"));
        assert_eq!(r.tags.get(tag::HOSTNAME), Some("www.example.com"));
        assert_eq!(r.tags.get(tag::DELETED), Some("false"));
        assert!(!r.tags.has(tag::SAVED_WITH_ACTION));
        let v = store.read_resource_json(&r.id).unwrap();
        assert_eq!(v["url"], "https://www.example.com/page/");
        assert_eq!(v["title"], "Página");
        // Visible en Library e Inbox (no está en ningún contexto), no en Notes.
        assert!(visible_ids(&store, &ListOptions::everything()).contains(&r.id));
        assert!(visible_ids(&store, &ListOptions::inbox()).contains(&r.id));
        assert!(!visible_ids(&store, &ListOptions::notes()).contains(&r.id));
        assert!(page_saved(&store, "https://example.com/page").is_some());
        check(&store);
    }

    #[test]
    fn save_article_and_link_json() {
        let (_t, store) = fresh();
        let a = save_page(&store, &PageInfo { url: "https://example.com/a".into(), title: "Pestaña".into(), extract: Some(extract("article")) }).unwrap();
        assert_eq!(a.resource.resource_type, rt::ARTICLE);
        assert_eq!(a.resource.name, "Título extraído");
        let v = store.read_resource_json(&a.resource.id).unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(|k| k.as_str()).collect();
        assert_eq!(&keys[..5], &["title", "url", "excerpt", "content_html", "content_plain"]);
        assert_eq!(v["content_plain"], "Texto de prueba");
        // La tarjeta se puede pintar: título y texto salen de su JSON.
        let pv = store.resource_preview(&a.resource);
        assert_eq!(pv.title.as_deref(), Some("Título extraído"));

        let l = save_page(&store, &PageInfo { url: "https://example.org/b".into(), title: "B".into(), extract: Some(extract("link")) }).unwrap();
        assert_eq!(l.resource.resource_type, rt::LINK);
        let v = store.read_resource_json(&l.resource.id).unwrap();
        assert_eq!(v["description"], "Descripción");
        assert_eq!(v["image"], "https://example.com/og.png");
        assert_eq!(v["url"], "https://example.org/b");
        check(&store);
    }

    #[test]
    fn saving_twice_does_not_duplicate() {
        let (_t, store) = fresh();
        let p = PageInfo { url: "https://example.com/x?y=1".into(), title: "X".into(), extract: None };
        let a = save_page(&store, &p).unwrap();
        // Un recurso silencioso (creado para el chat) de la misma página: al guardar se reutiliza y deja de estar oculto.
        store.set_tag(&a.resource.id, tag::SILENT, "true").unwrap();
        assert!(page_saved(&store, &p.url).is_none());
        assert!(!visible_ids(&store, &ListOptions::everything()).contains(&a.resource.id));
        let b = save_page(&store, &PageInfo { title: "X nuevo".into(), ..p.clone() }).unwrap();
        assert!(b.existed);
        assert_eq!(a.resource.id, b.resource.id);
        assert_eq!(b.resource.name, "X nuevo");
        assert!(!b.resource.tags.has(tag::SILENT));
        assert_eq!(store.find_by_url(&p.url).unwrap().len(), 1);
        assert!(visible_ids(&store, &ListOptions::everything()).contains(&a.resource.id));
        // YouTube: el `&t=` no cuenta.
        let y1 = save_page(&store, &PageInfo { url: "https://www.youtube.com/watch?v=abc&t=30s".into(), title: "V".into(), extract: None }).unwrap();
        let y2 = save_page(&store, &PageInfo { url: "https://www.youtube.com/watch?v=abc".into(), title: "V".into(), extract: None }).unwrap();
        assert_eq!(y1.resource.id, y2.resource.id);
        assert!(y2.existed);
        assert!(save_page(&store, &PageInfo { url: "about:blank".into(), ..Default::default() }).is_err());
        check(&store);
    }

    #[test]
    fn rename_delete_and_contexts() {
        let (_t, store) = fresh();
        let a = save_page(&store, &PageInfo { url: "https://a.example/".into(), title: "A".into(), extract: None }).unwrap().resource;
        let b = save_bytes(&store, vec![1, 2, 3], "application/zip", "b.zip", "https://dl.example/b.zip", "download").unwrap();
        assert_eq!(b.tags.get(tag::SAVED_WITH_ACTION), Some("download"));
        assert_eq!(std::fs::read(&b.path).unwrap(), vec![1, 2, 3]);

        rename(&store, &a.id, "  Nuevo nombre ").unwrap();
        assert_eq!(store.get_resource(&a.id).unwrap().unwrap().name, "Nuevo nombre");

        let c1 = create_context(&store, "Uno").unwrap();
        let c2 = create_context(&store, "Dos").unwrap();
        assert!(store.get_space(&c1).unwrap().unwrap().data.pinned());
        add_to_space(&store, &c1, &[a.id.clone(), b.id.clone()]).unwrap();
        // Ya no están en la bandeja de entrada.
        assert!(!visible_ids(&store, &ListOptions::inbox()).contains(&a.id));
        assert_eq!(visible_ids(&store, &ListOptions::space(&c1)).len(), 2);
        move_to_space(&store, Some(&c1), &c2, &[a.id.clone()]).unwrap();
        assert_eq!(visible_ids(&store, &ListOptions::space(&c1)), vec![b.id.clone()]);
        assert_eq!(visible_ids(&store, &ListOptions::space(&c2)), vec![a.id.clone()]);
        remove_from_space(&store, &c1, &[b.id.clone()]).unwrap();
        assert!(visible_ids(&store, &ListOptions::inbox()).contains(&b.id));
        rename_context(&store, &c2, "Dos bis").unwrap();
        assert_eq!(store.get_space(&c2).unwrap().unwrap().name(), "Dos bis");
        set_context_pinned(&store, &c2, false).unwrap();

        // Borrar el contexto no borra sus recursos.
        delete_context(&store, &c2).unwrap();
        assert!(store.get_resource(&a.id).unwrap().is_some());
        assert!(matches!(Scope::from_space_id(&c2), Some(Scope::Space(_))));
        // Borrar de Mis cosas: filas y fichero fuera.
        let path = b.path.clone();
        delete(&store, &[a.id.clone(), b.id.clone()]).unwrap();
        assert!(store.get_resource(&a.id).unwrap().is_none());
        assert!(!path.exists());
        assert!(page_saved(&store, "https://a.example/").is_none());
        check(&store);
    }

    #[test]
    fn save_text_url_and_note() {
        let (_t, store) = fresh();
        let l = save_text(&store, "https://pegado.example/x", "paste").unwrap();
        assert_eq!(l.resource_type, rt::LINK);
        assert_eq!(l.tags.get(tag::SAVED_WITH_ACTION), Some("paste"));
        let again = save_text(&store, "https://pegado.example/x", "paste").unwrap();
        assert_eq!(again.id, l.id);
        let n = save_text(&store, "Hola <mundo>\n\nSegundo", "paste").unwrap();
        assert_eq!(n.resource_type, rt::NOTE);
        assert!(store.read_note(&n.id).unwrap().contains("Hola &lt;mundo&gt;"));
        assert!(visible_ids(&store, &ListOptions::notes()).contains(&n.id));
        check(&store);
    }

    /// Con la copia del perfil del usuario (si está): guardar y borrar deja la base sana y no cambia el número de
    /// recursos visibles.
    #[test]
    fn real_profile_copy_roundtrip() {
        let Some(src) = std::env::var_os("SURF_STUFF_TEST_PROFILE").map(std::path::PathBuf::from) else { return };
        let dir = std::env::temp_dir().join(format!("surf-stuff-real-{}", Store::new_id()));
        let _t = Tmp(dir.clone());
        let db = src.join("sffs_backend");
        std::fs::create_dir_all(dir.join("sffs_backend/resources")).unwrap();
        for f in ["surf-0-01.sqlite", "surf-0-01.sqlite-wal", "surf-0-01.sqlite-shm"] {
            let _ = std::fs::copy(db.join(f), dir.join("sffs_backend").join(f));
        }
        let store = Store::open(&dir).unwrap();
        let before = store.list(&ListOptions::everything()).unwrap().total;
        let s = save_page(&store, &PageInfo { url: "https://prueba.invalid/stuff".into(), title: "Prueba".into(), extract: None }).unwrap();
        assert_eq!(store.list(&ListOptions::everything()).unwrap().total, before + 1);
        delete(&store, &[s.resource.id]).unwrap();
        assert_eq!(store.list(&ListOptions::everything()).unwrap().total, before);
        check(&store);
    }
}
