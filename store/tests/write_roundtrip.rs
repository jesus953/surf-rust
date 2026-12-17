//! Pruebas de escritura. Cada una se ejecuta dos veces: sobre un perfil vacío recién creado y, si está
//! disponible, sobre una copia de trabajo del perfil real (en `store/testdata-tmp/`, que se borra al acabar).

mod common;

use common::TempProfile;
use surf_store::{
    entry_origin, resource_type, tag, ChatSource, ChatSourceMetadata, EntryType, Error, KindFilter,
    ListOptions, NewChatMessage, NewResource, Order, SearchOptions, SortBy, SpaceData, Store,
};

/// Ejecuta `f` sobre un perfil vacío y sobre una copia del real.
fn on_both(name: &str, f: impl Fn(&Store, bool)) {
    let empty = TempProfile::empty(&format!("{name}-vacio"));
    {
        let store = Store::open_or_create(&empty.dir).expect("crear perfil vacío");
        assert_eq!(store.user_version().unwrap(), 2);
        f(&store, false);
        check_health(&store);
    }
    // Se puede volver a abrir con `open` normal.
    Store::open(&empty.dir).expect("reabrir el perfil creado");

    match TempProfile::copy_of_reference(&format!("{name}-copia")) {
        Some(copy) => {
            let store = Store::open(&copy.dir).expect("abrir la copia de trabajo");
            f(&store, true);
            check_health(&store);
        }
        None => eprintln!("[{name}] sin copia de referencia: solo se probó el perfil vacío"),
    }
}

/// Tras escribir: la base de datos está íntegra y las tablas FTS responden.
fn check_health(store: &Store) {
    store.integrity_check().expect("integrity_check");
    let conn = store.connection();
    let fk: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fk, 0, "sin claves foráneas rotas");
    for table in ["resource_metadata", "resource_text_content"] {
        conn.execute(
            &format!("INSERT INTO {table}({table}) VALUES ('integrity-check')"),
            [],
        )
        .unwrap_or_else(|e| panic!("índice FTS de {table} dañado: {e}"));
        let _: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE {table} MATCH '\"prueba\"'"),
                [],
                |r| r.get(0),
            )
            .unwrap();
    }
    store.search("comprobación final", &SearchOptions::default()).unwrap();
    let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!(mode, "wal");
}

fn count(store: &Store, sql: &str, id: &str) -> i64 {
    store.connection().query_row(sql, [id], |r| r.get(0)).unwrap()
}

#[test]
fn nota_ciclo_completo() {
    on_both("nota", |store, _| {
        let before_all = store.list_notes(true).unwrap().len();
        let before_visible = store.list_notes(false).unwrap().len();

        // Crear vacía: existe, pero oculta en «Mis cosas».
        let note = store.create_note(None, None).unwrap();
        assert_eq!(note.title, "");
        assert_eq!(note.display_title(), "New Note");
        assert!(note.hidden);
        assert!(note.path.is_file());
        assert!(note.path.starts_with(store.resources_dir()));
        assert_eq!(store.read_note(&note.id).unwrap(), "");
        assert_eq!(store.list_notes(true).unwrap().len(), before_all + 1);
        assert_eq!(store.list_notes(false).unwrap().len(), before_visible);

        let item = store.get_resource(&note.id).unwrap().unwrap();
        assert_eq!(item.resource_type, resource_type::NOTE);
        assert!(item.tags.has_value(tag::SAVED_WITH_ACTION, "chat"));
        assert!(item.tags.has_value(tag::HIDE_IN_EVERYTHING, "true"));
        assert!(item.tags.has_value(tag::DELETED, "false"));
        assert!(item.tags.has_value(tag::TYPE, resource_type::NOTE));
        assert!(item.tags.has_value(tag::GENERATE_LAZY_EMBEDDINGS, "true"));
        assert!(item.metadata_id.is_some());
        // Formatos de fecha como los de Surf.
        assert!(item.created_at.ends_with("+00:00"));
        assert_eq!(item.updated_at.len(), 19, "updated_at lo pone datetime('now')");
        assert_eq!(std::path::Path::new(&item.stored_path), item.path.as_path());

        // Escribir: cambia el fichero, el texto indexado y la visibilidad.
        let html = "<h1>Lista de la compra</h1><p>Tomates zarzamora y <strong>berenjenas</strong> &amp; pan.</p>";
        assert!(store.write_note(&note.id, html).unwrap());
        assert!(!store.write_note(&note.id, html).unwrap(), "mismo contenido: no cambia nada");
        assert_eq!(store.read_note(&note.id).unwrap(), html);
        assert_eq!(
            store.note_text(&note.id).unwrap(),
            "Lista de la compra\nTomates zarzamora y berenjenas & pan."
        );
        let listed = store.list_notes(false).unwrap();
        assert_eq!(listed.len(), before_visible + 1);
        assert_eq!(listed[0].id, note.id, "la recién modificada va la primera");
        assert!(!listed[0].hidden);
        assert_eq!(
            count(store, "SELECT COUNT(*) FROM resource_text_content WHERE resource_id = ?1 AND content_type = 'note'", &note.id),
            1
        );
        assert_eq!(
            count(store, "SELECT COUNT(*) FROM resource_content_hashes WHERE resource_id = ?1 AND length(content_hash) = 64", &note.id),
            1
        );
        assert_eq!(
            count(store, "SELECT COUNT(*) FROM post_processing_jobs WHERE resource_id = ?1 AND state = '{\"type\":\"finished\"}'", &note.id),
            2,
            "un trabajo por cada contenido distinto (vacío y con texto)"
        );
        // No quedan temporales.
        let leftovers = std::fs::read_dir(store.resources_dir())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0);

        // La búsqueda la encuentra por contenido…
        let hits = store.search("zarzamora", &SearchOptions::default()).unwrap();
        assert!(hits.resources.iter().any(|h| h.resource.id == note.id));
        // …y, tras renombrar, por título.
        store.rename_note(&note.id, "Mercado del sábado").unwrap();
        let renamed = store.get_note(&note.id).unwrap().unwrap();
        assert_eq!(renamed.title, "Mercado del sábado");
        let hits = store.search("sábado", &SearchOptions::default()).unwrap();
        assert!(hits.resources.iter().any(|h| h.resource.id == note.id));
        assert_eq!(
            count(store, "SELECT COUNT(*) FROM resource_metadata WHERE resource_id = ?1", &note.id),
            1
        );

        // Aparece en «Mis cosas» (Notes, Links y Library) con su tarjeta.
        let in_notes = store.list_resources(&ListOptions::notes().with_previews()).unwrap();
        let card = in_notes.items.iter().find(|r| r.id == note.id).unwrap();
        assert_eq!(card.preview.as_ref().unwrap().content.as_deref(), Some(html));
        for opts in [
            ListOptions::everything().kind(KindFilter::Notes),
            ListOptions::everything().kind(KindFilter::Links),
            ListOptions::inbox(),
        ] {
            assert!(store.list_resources(&opts).unwrap().items.iter().any(|r| r.id == note.id));
        }
        assert!(!store
            .list_resources(&ListOptions::everything().kind(KindFilter::Files))
            .unwrap()
            .items
            .iter()
            .any(|r| r.id == note.id));

        // Texto largo: varios trozos, y al acortarlo no quedan trozos viejos.
        let long = format!("<p>{}</p>", "Una frase cualquiera para rellenar. ".repeat(300));
        assert!(store.write_note(&note.id, &long).unwrap());
        assert!(
            count(store, "SELECT COUNT(*) FROM resource_text_content WHERE resource_id = ?1", &note.id) > 3
        );
        assert!(store.write_note(&note.id, "<p>corta</p>").unwrap());
        assert_eq!(
            count(store, "SELECT COUNT(*) FROM resource_text_content WHERE resource_id = ?1", &note.id),
            1
        );
        assert!(store.search("zarzamora", &SearchOptions::default()).unwrap().resources.iter().all(|h| h.resource.id != note.id));

        // Borrar: desaparecen filas y fichero.
        assert!(!store.delete_note_if_empty(&note.id).unwrap());
        store.delete_note(&note.id).unwrap();
        assert!(store.get_note(&note.id).unwrap().is_none());
        assert!(!note.path.exists());
        for sql in [
            "SELECT COUNT(*) FROM resources WHERE id = ?1",
            "SELECT COUNT(*) FROM resource_tags WHERE resource_id = ?1",
            "SELECT COUNT(*) FROM resource_metadata WHERE resource_id = ?1",
            "SELECT COUNT(*) FROM resource_text_content WHERE resource_id = ?1",
            "SELECT COUNT(*) FROM resource_content_hashes WHERE resource_id = ?1",
            "SELECT COUNT(*) FROM post_processing_jobs WHERE resource_id = ?1",
        ] {
            assert_eq!(count(store, sql, &note.id), 0, "{sql}");
        }
        assert_eq!(store.list_notes(true).unwrap().len(), before_all);
        assert!(matches!(store.write_note(&note.id, "x"), Err(Error::NotFound(_))));

        // Nota con título y contenido desde el principio: visible; y la vacía abandonada se borra sola.
        let titled = store.create_note(Some("Con título"), Some("<p>hola</p>")).unwrap();
        assert!(!titled.hidden);
        let abandoned = store.create_note(None, Some("<p></p>")).unwrap();
        assert!(store.delete_note_if_empty(&abandoned.id).unwrap());
        store.delete_note(&titled.id).unwrap();
    });
}

#[test]
fn recursos_y_etiquetas() {
    on_both("recursos", |store, _| {
        let link_json = br#"{"title":"Un sitio","description":"Descripcion","image":null,"icon":null,"provider":"Ejemplo","url":"https://www.example.org/pagina/"}"#;
        let link = store
            .create_resource(&NewResource {
                resource_type: resource_type::LINK.into(),
                name: "Un sitio de pruebas".into(),
                source_uri: "https://www.example.org/pagina/".into(),
                tags: vec![
                    (tag::CANONICAL_URL.into(), "https://www.example.org/pagina/".into()),
                    (tag::VIEWED_BY_USER.into(), "true".into()),
                    (tag::SILENT.into(), "true".into()),
                ],
                data: Some(link_json.to_vec()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(link.tags.get(tag::HOSTNAME), Some("www.example.org"));
        assert_eq!(link.tags.get(tag::CANONICAL_URL), Some("https://example.org/pagina"));
        assert_eq!(link.url(), Some("https://example.org/pagina"));
        assert!(link.is_hidden());
        assert_eq!(store.read_resource_json(&link.id).unwrap()["provider"], "Ejemplo");
        // Oculto (silent) → no sale en Library; se encuentra por URL.
        let visible = |id: &str| {
            store
                .list_resources(&ListOptions::everything())
                .unwrap()
                .items
                .iter()
                .any(|r| r.id == id)
        };
        assert!(!visible(&link.id));
        assert_eq!(store.find_by_url("http://example.org/pagina").unwrap()[0].id, link.id);

        // Guardarlo «de verdad» lo hace visible.
        store.mark_saved_by_user(&link.id).unwrap();
        assert!(visible(&link.id));
        let preview = store.resource_preview(&store.get_resource(&link.id).unwrap().unwrap());
        assert_eq!(preview.title.as_deref(), Some("Un sitio de pruebas"));
        assert_eq!(preview.content.as_deref(), Some("Descripcion"));
        assert_eq!(preview.source.unwrap().text.as_deref(), Some("Ejemplo"));

        // Etiquetas.
        store.add_tag(&link.id, tag::HASHTAG, "uno").unwrap();
        store.add_tag(&link.id, tag::HASHTAG, "dos").unwrap();
        store.add_tag(&link.id, tag::HASHTAG, "dos").unwrap();
        let item = store.get_resource(&link.id).unwrap().unwrap();
        assert_eq!(item.tags.all(tag::HASHTAG), vec!["uno", "dos"]);
        assert_eq!(item.tags.to_map()[tag::HASHTAG].len(), 2);
        assert_eq!(store.update_tag(&link.id, tag::VIEWED_BY_USER, "false").unwrap(), 1);
        assert_eq!(store.update_tag(&link.id, "noExiste", "x").unwrap(), 0);
        store.set_tag(&link.id, tag::DATA_STATE, "partial").unwrap();
        store.set_tag(&link.id, tag::DATA_STATE, "complete").unwrap();
        assert_eq!(store.remove_tag(&link.id, tag::HASHTAG).unwrap(), 2);
        let item = store.get_resource(&link.id).unwrap().unwrap();
        assert_eq!(item.tags.get(tag::VIEWED_BY_USER), Some("false"));
        assert_eq!(item.tags.all(tag::DATA_STATE), vec!["complete"]);
        assert!(!item.tags.has(tag::HASHTAG));
        let tag_id = item.tags.iter().find(|t| t.name == tag::DATA_STATE).unwrap().id.clone();
        store.remove_tag_by_id(&tag_id).unwrap();
        assert!(store.create_resource(&NewResource {
            resource_type: "image/png".into(),
            tags: vec![(tag::TYPE.into(), "x".into())],
            ..Default::default()
        }).is_err());

        // Una imagen con miniatura enlazada: al borrar el recurso cae también la miniatura.
        let thumb = store
            .create_resource(&NewResource {
                resource_type: "image/png".into(),
                name: "miniatura".into(),
                tags: vec![(tag::SAVED_WITH_ACTION.into(), "screenshot".into())],
                data: Some(vec![0x89, b'P', b'N', b'G']),
                ..Default::default()
            })
            .unwrap();
        assert!(thumb.file_exists());
        assert_eq!(count(store, "SELECT COUNT(*) FROM resource_content_hashes WHERE resource_id = ?1", &thumb.id), 0);
        store.add_tag(&link.id, tag::PREVIEW_IMAGE_RESOURCE, &thumb.id).unwrap();
        assert!(store.write_resource_data(&thumb.id, &[1, 2, 3]).unwrap());
        assert!(!store.write_resource_data(&thumb.id, &[1, 2, 3]).unwrap());
        assert_eq!(store.read_resource_bytes(&thumb.id).unwrap(), vec![1, 2, 3]);
        store.delete_resource(&link.id).unwrap();
        assert!(store.get_resource(&link.id).unwrap().is_none());
        assert!(store.get_resource(&thumb.id).unwrap().is_none());
        assert!(!thumb.path.exists());
        store.delete_resources(&["no-existe".to_string()]).unwrap();
    });
}

#[test]
fn contextos_y_entradas() {
    on_both("contextos", |store, _| {
        let before = store.list_spaces().unwrap();
        let space = store
            .create_space(&SpaceData::named("Pruebas de humo").with_emoji("🧪").with_pinned(true))
            .unwrap();
        assert_eq!(space.name(), "Pruebas de humo");
        assert_eq!(space.data.emoji(), Some("🧪"));
        assert!(space.data.pinned());
        assert_eq!(space.data.index(), Some(before.len() as i64));
        assert_eq!(space.data.sort_by(), Some(SortBy::AddedToSpace));
        assert!(space.created_at.ends_with("+00:00"));
        // El JSON empieza por los valores por defecto de Surf, en su orden.
        assert!(space.data.to_json().starts_with(
            r#"{"showInSidebar":false,"liveModeEnabled":false,"smartFilterQuery":null,"sql_query":null,"embedding_query":null,"sortBy":"resource_added_to_space","builtIn":false,"default":false,"index":"#
        ));
        let plain = store.create_space(&SpaceData::named("Sin icono")).unwrap();
        assert!(plain.data.colors().is_some(), "sin icono se le da un par de colores");

        let listed = store.list_spaces().unwrap();
        assert_eq!(listed.len(), before.len() + 2);
        assert!(store.sorted_spaces().unwrap().pinned.iter().any(|s| s.id == space.id));
        assert!(store.search_spaces("de humo").unwrap().iter().any(|s| s.id == space.id));

        let renamed = store.rename_space(&space.id, "Pruebas").unwrap();
        assert_eq!(renamed.name(), "Pruebas");
        assert_eq!(renamed.data.emoji(), Some("🧪"), "renombrar no pierde nada");
        assert!(renamed.updated_at >= space.updated_at);

        // Recursos dentro del contexto.
        let a = store.create_note(Some("Nota A"), Some("<p>a</p>")).unwrap();
        let b = store.create_note(Some("Nota B"), Some("<p>b</p>")).unwrap();
        let ids = vec![a.id.clone(), b.id.clone()];
        assert_eq!(store.add_resources_to_space(&space.id, &ids, entry_origin::MANUALLY_ADDED).unwrap(), 2);
        assert_eq!(store.add_resources_to_space(&space.id, &ids, entry_origin::MANUALLY_ADDED).unwrap(), 0);
        let entries = store.space_entries(&space.id, Some(SortBy::AddedToSpace), Order::Desc, None).unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| e.manually_added == 1 && e.entry_type == EntryType::Resource));
        assert_eq!(entries[0].resource_type.as_deref(), Some(resource_type::NOTE));
        assert_eq!(store.spaces_of_resource(&a.id).unwrap(), vec![space.id.clone()]);
        assert_eq!(store.get_resource(&a.id).unwrap().unwrap().space_ids, vec![space.id.clone()]);
        assert_eq!(store.list_notes_in_space(&space.id).unwrap().len(), 2);
        let counts = store.space_entry_counts().unwrap();
        assert_eq!(counts.iter().find(|(id, _)| *id == space.id).unwrap().1, 2);

        // Ya no están en la Inbox; sí en el listado del contexto.
        let inbox = store.list_resources(&ListOptions::inbox()).unwrap();
        assert!(inbox.items.iter().all(|r| r.id != a.id && r.id != b.id));
        let page = store.list(&ListOptions::space(&space.id)).unwrap();
        assert_eq!(page.total, 2);
        let page = store.list(&ListOptions::space(&space.id).kind(KindFilter::Media)).unwrap();
        assert_eq!(page.total, 0);
        let scoped = store
            .search("Nota", &SearchOptions { space_id: Some(space.id.clone()), ..Default::default() })
            .unwrap();
        assert_eq!(scoped.resources.len(), 2);

        // Excluir uno (lista negra) lo esconde del listado; añadirlo a mano lo recupera.
        store.remove_resource_from_space(&space.id, &b.id).unwrap();
        store.add_resources_to_space(&space.id, std::slice::from_ref(&b.id), entry_origin::BLACKLISTED).unwrap();
        assert_eq!(store.list(&ListOptions::space(&space.id)).unwrap().total, 1);
        store.add_resource_to_space(&space.id, &b.id).unwrap();
        assert_eq!(store.list(&ListOptions::space(&space.id)).unwrap().total, 2);
        assert_eq!(store.space_entries(&space.id, None, Order::Desc, None).unwrap().len(), 2);

        // Subcontextos.
        store.add_sub_spaces(&space.id, std::slice::from_ref(&plain.id)).unwrap();
        store.add_sub_spaces(&space.id, std::slice::from_ref(&plain.id)).unwrap();
        assert_eq!(store.sub_spaces(&space.id).unwrap().len(), 1);
        assert_eq!(store.get_space(&plain.id).unwrap().unwrap().parent_space_ids, vec![space.id.clone()]);
        assert_eq!(store.get_space(&space.id).unwrap().unwrap().child_space_ids, vec![plain.id.clone()]);
        let with_sub = store.list(&ListOptions::space(&space.id)).unwrap();
        assert_eq!(with_sub.total, 3);
        assert_eq!(store.list(&ListOptions::space(&space.id).kind(KindFilter::Contexts)).unwrap().total, 1);
        assert_eq!(store.list_resources(&ListOptions::space(&space.id)).unwrap().total, 2);
        store.remove_sub_spaces(&space.id, std::slice::from_ref(&plain.id)).unwrap();
        store.move_space(&plain.id, &space.id).unwrap();
        assert_eq!(store.sub_spaces(&space.id).unwrap().len(), 1);
        assert!(store.add_sub_spaces(&space.id, std::slice::from_ref(&space.id)).is_err());
        assert!(store.add_resource_to_space("all", &a.id).is_err());

        // Reordenar y borrar: los índices quedan 0..n sin huecos.
        store.move_space_to_index(&space.id, 0).unwrap();
        assert_eq!(store.list_spaces().unwrap()[0].id, space.id);
        store.remove_resource_from_space(&space.id, &a.id).unwrap();
        assert_eq!(store.space_entries(&space.id, None, Order::Desc, None).unwrap().len(), 2);
        store.delete_space(&space.id).unwrap();
        assert!(store.get_space(&space.id).unwrap().is_none());
        assert_eq!(count(store, "SELECT COUNT(*) FROM space_entries WHERE space_id = ?1", &space.id), 0);
        assert_eq!(count(store, "SELECT COUNT(*) FROM sub_space_entries WHERE parent_space_id = ?1", &space.id), 0);
        assert!(store.get_note(&b.id).unwrap().is_some(), "borrar el contexto no borra sus recursos");
        store.delete_space(&plain.id).unwrap();
        let after = store.list_spaces().unwrap();
        assert_eq!(after.len(), before.len());
        for (pos, s) in after.iter().enumerate() {
            assert_eq!(s.data.index(), Some(pos as i64));
        }
        assert!(matches!(store.delete_space(&space.id), Err(Error::NotFound(_))));
        store.delete_resources(&[a.id, b.id]).unwrap();
    });
}

#[test]
fn historial() {
    on_both("historial", |store, _| {
        let before = store.history_count().unwrap();
        let nav = store
            .add_navigation("https://www.pruebas-surf-store.example/articulo/uno", "")
            .unwrap();
        assert_eq!(nav.entry_type, "Navigation");
        assert_eq!(nav.title.as_deref(), Some(""));
        assert!(nav.search_query.is_none());
        assert!(nav.created_at.ends_with("+00:00"));
        store.set_history_title(&nav.id, "Artículo de pruebas únicas").unwrap();
        store.add_navigation("https://www.pruebas-surf-store.example/articulo/uno", "Artículo de pruebas únicas").unwrap();
        store.add_navigation("https://pruebas-surf-store.example/otra", "Otra página").unwrap();
        let search = store.add_search("cómo hacer pruebas").unwrap();
        assert_eq!(search.entry_type, "Search");
        assert!(search.url.is_none() && search.title.is_none());
        assert_eq!(store.history_count().unwrap(), before + 4);

        let recent = store.recent_history(Some(4)).unwrap();
        assert_eq!(recent[0].id, search.id);
        assert!(recent[0].is_search());
        let stored = store.get_history_entry(&nav.id).unwrap().unwrap();
        assert_eq!(stored.title.as_deref(), Some("Artículo de pruebas únicas"));
        assert!(stored.updated_at > stored.created_at);
        assert_eq!(store.get_history_entries(&[search.id.clone(), nav.id.clone()]).unwrap().len(), 2);

        // Sugerencias de la barra de comandos.
        let since = Some(surf_store::days_ago_ms(90));
        let by_host = store.search_history_by_hostname_prefix("pruebas-surf", since).unwrap();
        assert_eq!(by_host.len(), 3);
        assert!(by_host[0].created_at >= by_host[1].created_at);
        let by_text = store.search_history("pruebas-surf-store", since).unwrap();
        assert_eq!(by_text.len(), 2, "una fila por URL");
        let by_title = store.search_history("pruebas únicas", since).unwrap();
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].url.as_deref(), Some("https://www.pruebas-surf-store.example/articulo/uno"));
        let fuzzy = store.search_history("articulos pruebas-surf", None).unwrap();
        assert!(fuzzy.is_empty() || fuzzy.len() <= 25);
        assert!(store.search_history("zzqqxxyy-no-existe", None).unwrap().is_empty());

        // Vista «History»: una por URL y día, sin búsquedas.
        let view = store.history_view(5000).unwrap();
        assert_eq!(
            view.iter().filter(|e| e.url.as_deref().is_some_and(|u| u.contains("pruebas-surf-store.example"))).count(),
            2
        );
        assert!(view.iter().all(|e| !e.is_search()));

        let mut edited = stored.clone();
        edited.url = Some("https://pruebas-surf-store.example/cambiada".into());
        store.update_history_entry(&edited).unwrap();
        assert_eq!(store.get_history_entry(&nav.id).unwrap().unwrap().url, edited.url);

        store.delete_history_entry(&nav.id).unwrap();
        assert!(store.get_history_entry(&nav.id).unwrap().is_none());
        assert!(matches!(store.set_history_title(&nav.id, "x"), Err(Error::NotFound(_))));
        assert_eq!(store.history_count().unwrap(), before + 3);
    });
    // Vaciar el historial, solo en un perfil vacío.
    let tmp = TempProfile::empty("historial-borrar");
    let store = Store::open_or_create(&tmp.dir).unwrap();
    store.add_navigation("https://example.com/", "Ejemplo").unwrap();
    store.clear_history().unwrap();
    assert_eq!(store.history_count().unwrap(), 0);
}

#[test]
fn chats() {
    on_both("chats", |store, _| {
        let before = store.list_chat_sessions(None).unwrap().len();
        let session = store.create_chat_session("", "").unwrap();
        assert_eq!(session.id.len(), 36);
        assert!(session.created_at.as_deref().unwrap().ends_with("+00:00"));
        assert_eq!(store.list_chat_sessions(None).unwrap().len(), before + 1);

        store.append_chat_message(&session.id, &NewChatMessage::context("{\"tabs\":[]}")).unwrap();
        let question = store.append_chat_message(&session.id, &NewChatMessage::user("¿Qué hay de nuevo?")).unwrap();
        let source = ChatSource {
            id: "1".into(),
            uid: Store::new_id(),
            resource_id: Store::new_id(),
            metadata: Some(ChatSourceMetadata { timestamp: None, url: Some("https://example.com".into()), page: Some(3) }),
        };
        let answer = store
            .append_chat_message(&session.id, &NewChatMessage::assistant("Nada <citation>1</citation>.", vec![source.clone()]))
            .unwrap();
        assert!(answer.rowid > question.rowid);

        let shown = store.chat_messages(&session.id, false).unwrap();
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0].role, "user");
        assert_eq!(shown[0].content, "¿Qué hay de nuevo?");
        assert!(shown[0].sources.is_empty());
        assert_eq!(shown[1].role, "assistant");
        assert_eq!(shown[1].sources, vec![source]);
        let all = store.chat_messages(&session.id, true).unwrap();
        assert_eq!(all.len(), 3);
        assert!(all[0].is_context && all[0].truncatable);

        // Formato en disco como el de Surf: sources es TEXTO ('' o JSON) y la sesión toma la fecha del último mensaje.
        let conn = store.connection();
        let kinds: Vec<(String, String, i64)> = conn
            .prepare("SELECT role, typeof(sources), length(sources) FROM ai_session_messages WHERE ai_session_id = ?1 ORDER BY rowid")
            .unwrap()
            .query_map([&session.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(kinds[0], ("user".to_string(), "text".to_string(), 0));
        assert_eq!(kinds[1], ("user".to_string(), "text".to_string(), 0));
        assert_eq!(kinds[2].1, "text");
        assert!(kinds[2].2 > 2);
        let stored = store.get_chat_session(&session.id).unwrap().unwrap();
        assert_eq!(stored.updated_at.as_deref(), Some(answer.created_at.as_str()));
        assert_eq!(store.list_chat_sessions(Some(1)).unwrap()[0].id, session.id);

        store.rename_chat_session(&session.id, "Novedades de prueba").unwrap();
        assert!(store.search_chat_sessions("de prueba", None).unwrap().iter().any(|s| s.id == session.id));
        assert!(matches!(
            store.append_chat_message("no-existe", &NewChatMessage::user("x")),
            Err(Error::NotFound(_))
        ));

        // Una nota enlazada a este chat.
        let note = store.create_note(Some("Con chat"), None).unwrap();
        store.link_chat_to_note(&note.id, &session.id).unwrap();
        assert_eq!(store.get_note(&note.id).unwrap().unwrap().linked_chats, vec![session.id.clone()]);
        store.delete_note(&note.id).unwrap();

        store.delete_chat_session(&session.id).unwrap();
        assert!(store.get_chat_session(&session.id).unwrap().is_none());
        assert_eq!(count(store, "SELECT COUNT(*) FROM ai_session_messages WHERE ai_session_id = ?1", &session.id), 0);
        assert_eq!(store.list_chat_sessions(None).unwrap().len(), before);
    });
}

#[test]
fn json_de_escritorios() {
    let tmp = TempProfile::empty("escritorios");
    let path = tmp.dir.join("estado").join("desktops.json");
    let mut state = surf_store::SavedState::default();
    {
        let desktop = state.desktop_mut("contexto-1");
        desktop.background_image = Some(surf_store::DesktopBackground::from_resource("imagen-1"));
        desktop.items.push(surf_store::DesktopItem {
            id: "tarjeta-1".into(),
            visible: false,
            x: 2,
            y: 3,
            width: 3,
            height: 5,
            z: 1_792_950_911_388,
            item_type: "resource".into(),
            resource_id: Some("recurso-1".into()),
            space_id: None,
            extra: Default::default(),
        });
    }
    state.tabs.push(surf_store::SavedTab {
        id: "pestaña-1".into(),
        tab_type: "page".into(),
        title: "Ejemplo".into(),
        index: 1_797_162_066_948,
        initial_location: Some("https://example.com".into()),
        scope_id: Some("contexto-1".into()),
        ..Default::default()
    });
    surf_store::save_desktops(&path, &state).unwrap();
    let loaded = surf_store::load_desktops(&path).unwrap();
    assert_eq!(loaded, state);
    assert_eq!(loaded.desktop("contexto-1").unwrap().background_resource_id(), Some("imagen-1"));
    assert_eq!(loaded.tabs_in_scope("contexto-1").len(), 1);
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(raw.starts_with(r#"{"desktop":[{"id":"contexto-1","createdAt":""#));
    assert!(raw.contains(r#""resourceBookmark":null"#));
    assert!(raw.contains(r#""type":"resource","resourceId":"recurso-1""#));
    // Sobrescribir no deja temporales.
    surf_store::save_desktops(&path, &loaded).unwrap();
    assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn perfil_inexistente() {
    let tmp = TempProfile::empty("inexistente");
    assert!(matches!(Store::open(&tmp.dir), Err(Error::NotFound(_))));
    assert!(matches!(Store::open_read_only(&tmp.dir), Err(Error::NotFound(_))));
    // Una SQLite que no es de Surf se rechaza.
    let backend = tmp.dir.join("sffs_backend");
    std::fs::create_dir_all(&backend).unwrap();
    rusqlite::Connection::open(backend.join("surf-0-01.sqlite"))
        .unwrap()
        .execute_batch("CREATE TABLE otra (x)")
        .unwrap();
    assert!(matches!(Store::open(&tmp.dir), Err(Error::Invalid(_))));
}
