//! Contexto del chat (la fila de píldoras de la nota, spec 08): qué elementos acompañan a la pregunta y cómo se
//! convierte cada uno en documentos para el modelo. Por defecto, la pestaña activa (como Surf: sin pestaña activa la
//! fila dice «No hay ninguna pestaña activa»). La nota desde la que se pregunta va siempre (ver `job::build`).
use surf_ai::context::{kind_for_resource_type, ContextDoc};
use surf_store::{ListOptions, Store};

use crate::web::TabId;

/// Máximo de recursos que se leen de un contexto o de «Todas mis cosas» (Surf: `limit` 30 del RAG).
pub const MAX_RESOURCES: usize = 30;
/// Máximo de texto por recurso.
const MAX_CHARS: usize = 200_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// La pestaña activa en el momento de preguntar.
    ActiveTab,
    /// Una pestaña concreta (elegida con «+»).
    Tab { id: TabId, title: String },
    /// Un recurso de «Mis cosas» o del escritorio («Usar en el chat»).
    Resource { id: String, title: String },
    /// Un contexto («Preguntar al contexto», «Contexto activo»).
    Space { id: String, name: String },
    /// «Todas mis cosas».
    Everything,
    /// Captura de pantalla (`Chat::shots`).
    Screenshot { id: u64 },
}

impl Item {
    pub fn icon(&self) -> &'static str {
        match self {
            Item::ActiveTab | Item::Tab { .. } => "favicon-globe",
            Item::Resource { .. } => "note-doc",
            Item::Space { .. } => "ctxpicker-active-context",
            Item::Everything => "ctxpicker-all-stuff",
            Item::Screenshot { .. } => "ctx-image",
        }
    }
}

/// Añade sin repetir.
pub fn add(items: &mut Vec<Item>, item: Item) {
    let same = |a: &Item| match (a, &item) {
        (Item::Tab { id: x, .. }, Item::Tab { id: y, .. }) => x == y,
        (Item::Resource { id: x, .. }, Item::Resource { id: y, .. }) => x == y,
        (Item::Space { id: x, .. }, Item::Space { id: y, .. }) => x == y,
        (a, b) => a == b,
    };
    if !items.iter().any(same) {
        items.push(item);
    }
}

fn cut(mut s: String) -> String {
    if s.len() > MAX_CHARS {
        let mut end = MAX_CHARS;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

/// Texto de un recurso guardado: nota → su texto; si no, el texto que Surf ya extrajo (`resource_text_content`); si no,
/// el JSON del recurso (artículos y enlaces: `content_plain`/`description`); si no, título y URL.
pub fn resource_doc(store: &Store, id: &str) -> Option<ContextDoc> {
    let r = store.get_resource(id).ok().flatten()?;
    let mut content = String::new();
    if r.is_note() {
        content = store.note_text(id).unwrap_or_default();
    } else {
        if let Ok(mut stmt) = store.connection().prepare("SELECT content FROM resource_text_content WHERE resource_id = ?1 ORDER BY rowid LIMIT 400") {
            if let Ok(rows) = stmt.query_map([id], |row| row.get::<_, String>(0)) {
                for t in rows.flatten() {
                    if content.len() > MAX_CHARS {
                        break;
                    }
                    if !content.is_empty() {
                        content.push('\n');
                    }
                    content.push_str(&t);
                }
            }
        }
        if content.trim().is_empty() && r.resource_type.starts_with("application/vnd.space") {
            if let Ok(v) = store.read_resource_json(id) {
                let pick = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_owned).filter(|x| !x.trim().is_empty());
                content = pick("content_plain").or_else(|| pick("description")).or_else(|| pick("excerpt")).unwrap_or_default();
            }
        }
    }
    if content.trim().is_empty() {
        content = [r.name.as_str(), r.source_uri.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("\n");
    }
    Some(ContextDoc {
        resource_id: r.id.clone(),
        kind: kind_for_resource_type(&r.resource_type).into(),
        title: (!r.name.is_empty()).then(|| r.name.clone()),
        source_url: (!r.source_uri.is_empty()).then(|| r.source_uri.clone()),
        created_at: Some(r.created_at.clone()),
        content: cut(content),
        ..Default::default()
    })
}

/// Recursos de un contexto o de «Todas mis cosas».
pub fn list_docs(store: &Store, space: Option<&str>) -> Vec<ContextDoc> {
    let opts = match space {
        Some(s) => ListOptions::space(s),
        None => ListOptions::everything(),
    }
    .page(MAX_RESOURCES, 0);
    let items = store.list_resources(&opts).map(|p| p.items).unwrap_or_default();
    items.iter().filter_map(|r| resource_doc(store, &r.id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_does_not_repeat() {
        let mut v = vec![Item::ActiveTab];
        add(&mut v, Item::ActiveTab);
        add(&mut v, Item::Resource { id: "a".into(), title: "x".into() });
        add(&mut v, Item::Resource { id: "a".into(), title: "otro título".into() });
        add(&mut v, Item::Space { id: "s".into(), name: "S".into() });
        assert_eq!(v.len(), 3);
    }

    #[test]
    fn note_resource_gives_its_text() {
        let dir = std::env::temp_dir().join(format!("surf-chat-ctx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open_or_create(&dir).expect("perfil vacío");
        let n = store.create_note(Some("Mi nota"), None).expect("nota");
        store.write_note(&n.id, "<p>Hola mundo</p>").expect("guardar");
        let d = resource_doc(&store, &n.id).expect("doc");
        assert_eq!(d.kind, "Note");
        assert_eq!(d.title.as_deref(), Some("Mi nota"));
        assert!(d.content.contains("Hola mundo"));
        assert!(resource_doc(&store, "no-existe").is_none());
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
