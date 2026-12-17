//! Pruebas de lectura contra la copia del perfil real (`%LOCALAPPDATA%\Temp\s60\Surf`). Si la copia no está,
//! se omiten. Solo comprueban hechos estructurales y nunca imprimen contenido del usuario.

mod common;

use surf_store::{
    resource_type, tag, Entry, Error, Kind, KindFilter, ListOptions, Scope, SearchOptions,
    SpaceFilter, TagFilter,
};

#[test]
fn abre_en_solo_lectura() {
    let Some(store) = common::open_reference("abre_en_solo_lectura") else { return };
    assert!(store.is_read_only());
    assert_eq!(store.user_version().unwrap(), 2);
    store.integrity_check().unwrap();
    assert!(store.resources_dir().is_dir());
    // Nada de escribir.
    assert!(matches!(store.create_note(Some("x"), None), Err(Error::ReadOnly)));
    assert!(matches!(store.add_navigation("https://example.com", ""), Err(Error::ReadOnly)));
    assert!(matches!(
        store.create_space(&surf_store::SpaceData::named("x")),
        Err(Error::ReadOnly)
    ));
}

#[test]
fn contextos() {
    let Some(store) = common::open_reference("contextos") else { return };
    let spaces = store.list_spaces().unwrap();
    assert!(!spaces.is_empty(), "debe haber al menos un contexto");
    for (pos, space) in spaces.iter().enumerate() {
        assert_eq!(space.id.len(), 36);
        assert!(!space.name().is_empty());
        assert_eq!(space.index, pos as i64);
        assert!(surf_store::time::parse(&space.created_at).is_some());
        assert!(surf_store::time::parse(&space.updated_at).is_some());
        // El JSON se reescribe idéntico si no se toca.
        let raw: String = store
            .connection()
            .query_row("SELECT name FROM spaces WHERE id = ?1", [&space.id], |r| r.get(0))
            .unwrap();
        assert_eq!(space.data.to_json(), raw, "ida y vuelta del JSON de spaces.name");
        assert!(!space.data.icon_string().is_empty());

        let entries = store
            .space_entries(&space.id, None, surf_store::Order::Desc, None)
            .unwrap();
        let visibles = entries.iter().filter(|e| !e.is_blacklisted()).count();
        let page = store.list(&ListOptions::space(&space.id)).unwrap();
        assert!(page.total <= visibles);
        assert_eq!(page.items.len(), page.total);
        assert_eq!(store.get_space(&space.id).unwrap().unwrap().id, space.id);
    }
    let sorted = store.sorted_spaces().unwrap();
    assert_eq!(sorted.pinned.len() + sorted.unpinned.len(), spaces.len());
    assert!(store.default_space().unwrap().is_some());
    assert!(store.get_space("all").unwrap().is_none(), "los integrados no están en la tabla");
}

#[test]
fn mis_cosas() {
    let Some(store) = common::open_reference("mis_cosas") else { return };
    let all = store.list(&ListOptions::everything()).unwrap();
    assert!(all.total > 0);
    assert_eq!(all.items.len(), all.total);

    let n_spaces = store.list_spaces().unwrap().len();
    let resources = store.list_resources(&ListOptions::everything()).unwrap();
    assert_eq!(resources.total + n_spaces, all.total);
    assert!(resources.total > 0);

    // Nada oculto, borrado ni de historial; orden por creación descendente.
    let mut last: Option<String> = None;
    for item in &resources.items {
        assert!(!item.is_hidden());
        assert!(!item.deleted);
        assert!(item.tags.has_value(tag::DELETED, "false"));
        assert_eq!(item.tags.get(tag::TYPE), Some(item.resource_type.as_str()));
        assert_ne!(item.resource_type, resource_type::HISTORY_ENTRY);
        assert_ne!(item.resource_type, resource_type::ANNOTATION);
        assert_eq!(item.kind, Kind::from_type(&item.resource_type));
        assert!(item.created().is_some() && item.updated().is_some());
        assert!(item.path.starts_with(store.resources_dir()));
        if let Some(prev) = &last {
            assert!(*prev >= item.created_at);
        }
        last = Some(item.created_at.clone());
    }

    // El total visible coincide con la cuenta hecha a mano sobre las etiquetas.
    let ids = store
        .list_resource_ids_by_tags(&TagFilter::non_hidden_defaults(true), &SpaceFilter::Any)
        .unwrap();
    assert_eq!(ids.len(), resources.total);
    let total_rows: i64 = store.count_by_type().unwrap().iter().map(|(_, n)| n).sum();
    assert!(resources.total as i64 <= total_rows);

    // Filtros por tipo: Media + Files + Links (que incluye las notas) = todo.
    let counts = store.count_by_kind(&Scope::Everything).unwrap();
    let get = |k: KindFilter| counts.iter().find(|(x, _)| *x == k).unwrap().1;
    assert_eq!(
        get(KindFilter::Media) + get(KindFilter::Files) + get(KindFilter::Links),
        resources.total
    );
    assert!(get(KindFilter::Notes) <= get(KindFilter::Links));
    for kind in [KindFilter::Media, KindFilter::Files, KindFilter::Links, KindFilter::Notes] {
        let page = store
            .list_resources(&ListOptions::everything().kind(kind))
            .unwrap();
        assert_eq!(page.total, get(kind));
        assert!(page
            .items
            .iter()
            .all(|r| kind.matches(&r.resource_type, r.is_surflet())));
    }
    let only_spaces = store
        .list(&ListOptions::everything().kind(KindFilter::Contexts))
        .unwrap();
    assert_eq!(only_spaces.total, n_spaces);
    assert!(only_spaces.items.iter().all(|e| matches!(e, Entry::Space(_))));

    // Paginación: dos páginas seguidas = el principio del listado completo.
    let first = store.list(&ListOptions::everything().page(7, 0)).unwrap();
    let second = store.list(&ListOptions::everything().page(7, 7)).unwrap();
    assert_eq!(first.total, all.total);
    let paged: Vec<&str> = first.items.iter().chain(second.items.iter()).map(Entry::id).collect();
    let full: Vec<&str> = all.items.iter().take(paged.len()).map(Entry::id).collect();
    assert_eq!(paged, full);
    assert_eq!(first.has_more(), all.total > 7);

    // Inbox ⊆ todo, y ninguno está en un contexto.
    let inbox = store.list_resources(&ListOptions::inbox()).unwrap();
    assert!(inbox.total <= resources.total);
    assert!(inbox.items.iter().all(|r| r.space_ids.is_empty()));
}

#[test]
fn tarjetas() {
    let Some(store) = common::open_reference("tarjetas") else { return };
    let page = store
        .list_resources(&ListOptions::everything().with_previews())
        .unwrap();
    let mut with_image = 0;
    for item in &page.items {
        let preview = item.preview.as_ref().expect("se pidieron las tarjetas");
        match item.kind {
            Kind::Media if item.resource_type.starts_with("image/") => {
                assert!(preview.image.is_some());
                assert!(!preview.show_source);
            }
            Kind::Note => assert!(preview.source.as_ref().unwrap().text.is_some()),
            _ => assert!(preview.source.is_some()),
        }
        if preview.image.is_some() {
            with_image += 1;
        }
    }
    // En el perfil de referencia hay imágenes visibles.
    if page.items.iter().any(|i| i.resource_type.starts_with("image/")) {
        assert!(with_image > 0);
    }
    // Los enlaces y artículos (aunque estén ocultos) son JSON con título.
    let ids = store
        .list_resource_ids_by_tags(
            &[TagFilter::resource_type("application/vnd.space.", surf_store::TagOp::Prefix)],
            &SpaceFilter::Any,
        )
        .unwrap();
    let mut json_ok = 0;
    for item in store.get_resources(&ids).unwrap() {
        if item.is_note() || !item.file_exists() {
            continue;
        }
        let value = store.read_resource_json(&item.id).unwrap();
        assert!(value.is_object());
        assert!(value.get("url").is_some());
        let preview = store.resource_preview(&item);
        assert!(preview.url.is_some());
        json_ok += 1;
    }
    eprintln!("[tarjetas] {} visibles, {with_image} con imagen, {json_ok} ficheros JSON leídos", page.total);
}

#[test]
fn notas() {
    let Some(store) = common::open_reference("notas") else { return };
    let notes = store.list_notes(true).unwrap();
    assert!(!notes.is_empty(), "el perfil de referencia tiene notas");
    let visible = store.list_notes(false).unwrap();
    assert!(visible.len() <= notes.len());
    assert!(visible.iter().all(|n| !n.hidden));
    let in_view = store.list_resources(&ListOptions::notes()).unwrap();
    assert_eq!(in_view.total, visible.len());

    let mut last: Option<String> = None;
    let mut chunk_matches = 0;
    for note in &notes {
        assert!(note.path.is_file(), "falta el fichero de una nota");
        assert!(!note.display_title().is_empty());
        let html = store.read_note(&note.id).unwrap();
        let text = store.note_text(&note.id).unwrap();
        assert!(text.len() <= html.len());
        assert!(!text.contains("<p>"));
        if let Some(prev) = &last {
            assert!(*prev >= note.updated_at);
        }
        last = Some(note.updated_at.clone());
        assert_eq!(store.get_note(&note.id).unwrap().unwrap().id, note.id);

        // El troceador reproduce lo que el backend de Surf dejó en resource_text_content.
        let mut stmt = store
            .connection()
            .prepare("SELECT content FROM resource_text_content WHERE resource_id = ?1 AND content_type = 'note' ORDER BY rowid")
            .unwrap();
        let stored: Vec<String> = stmt
            .query_map([&note.id], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        if stored == surf_store::text::chunk_like_surf(&html) {
            chunk_matches += 1;
        }
    }
    eprintln!("[notas] {} notas, {} visibles, troceado idéntico al de Surf en {chunk_matches}", notes.len(), visible.len());
    assert!(chunk_matches * 2 >= notes.len(), "el troceado debería coincidir con el de Surf en la mayoría");
    assert!(matches!(store.read_note("no-existe"), Err(Error::NotFound(_))));
}

#[test]
fn busqueda() {
    let Some(store) = common::open_reference("busqueda") else { return };
    // Una palabra de al menos 4 letras sacada del nombre de algún recurso visible.
    let page = store.list_resources(&ListOptions::everything()).unwrap();
    let mut probe: Option<(String, String)> = None;
    for item in &page.items {
        if let Some(word) = item
            .name
            .split(|c: char| !c.is_alphanumeric())
            .find(|w| w.chars().count() >= 4)
        {
            probe = Some((item.id.clone(), word.to_string()));
            break;
        }
    }
    let Some((id, word)) = probe else {
        eprintln!("[busqueda] sin nombres con los que probar");
        return;
    };
    let results = store.search(&word, &SearchOptions::default()).unwrap();
    assert!(!results.resources.is_empty());
    assert!(results.resources.iter().any(|h| h.resource.id == id));
    assert!(results.resources.iter().all(|h| !h.resource.is_hidden()));
    let upper = store.search_resources(&word.to_uppercase()).unwrap();
    assert!(upper.iter().any(|r| r.id == id), "trigram no distingue mayúsculas");

    // Contenido: una palabra del texto de una nota visible encuentra esa nota.
    if let Some(note) = store.list_notes(false).unwrap().into_iter().next() {
        let text = store.note_text(&note.id).unwrap();
        if let Some(w) = text
            .split(|c: char| !c.is_alphanumeric())
            .find(|w| w.chars().count() >= 6)
        {
            let hits = store.search(w, &SearchOptions::default()).unwrap();
            assert!(hits.resources.iter().any(|h| h.resource.id == note.id));
        }
    }

    // Consultas raras no rompen el FTS.
    for q in ["", "  ", "\"", "a", "ab", "AND OR NOT", "x* (y) -z", "ñandú çç"] {
        store.search(q, &SearchOptions::default()).unwrap();
    }
    let mut opts = SearchOptions { short_fallback: true, ..Default::default() };
    opts.limit = 5;
    assert!(store.search("a", &opts).unwrap().resources.len() <= 10);
    let nothing = store.search("zzqqxxyyzzqq", &SearchOptions::default()).unwrap();
    assert!(nothing.resources.is_empty());
}

#[test]
fn historial() {
    let Some(store) = common::open_reference("historial") else { return };
    let total = store.history_count().unwrap();
    assert!(total > 0);
    let recent = store.recent_history(Some(50)).unwrap();
    assert_eq!(recent.len() as i64, total.min(50));
    for pair in recent.windows(2) {
        assert!(pair[0].created_at >= pair[1].created_at);
    }
    for e in &recent {
        assert!(e.is_navigation() || e.is_search() || e.is_import());
        assert!(surf_store::time::parse(&e.created_at).is_some());
        assert_eq!(store.get_history_entry(&e.id).unwrap().unwrap(), *e);
    }
    let view = store.history_view(5000).unwrap();
    assert!(!view.is_empty() && view.len() as i64 <= total.min(5000));

    // Busca por el host de la entrada más reciente con URL.
    if let Some(host) = recent
        .iter()
        .filter_map(|e| e.url.as_deref())
        .filter_map(surf_store::urls::hostname_without_www)
        .find(|h| h.len() >= 4)
    {
        let by_host = store.search_history_by_hostname_prefix(&host, None).unwrap();
        assert!(!by_host.is_empty());
        let by_text = store.search_history(&host, None).unwrap();
        assert!(!by_text.is_empty() && by_text.len() <= 25);
        let urls: std::collections::HashSet<_> = by_text.iter().map(|e| e.url.clone()).collect();
        assert_eq!(urls.len(), by_text.len(), "una fila por URL");
        // Con fecha en el futuro no sale nada.
        let future = surf_store::days_ago_ms(-3650);
        assert!(store.search_history(&host, Some(future)).unwrap().is_empty());
    }
    assert!(store.search_history("", None).unwrap().len() <= 25);
}

#[test]
fn chats() {
    let Some(store) = common::open_reference("chats") else { return };
    let sessions = store.list_chat_sessions(None).unwrap();
    assert!(!sessions.is_empty());
    assert_eq!(store.list_chat_sessions(Some(3)).unwrap().len(), sessions.len().min(3));
    let mut messages = 0;
    let mut with_sources = 0;
    for s in &sessions {
        assert_eq!(s.id.len(), 36);
        let all = store.chat_messages(&s.id, true).unwrap();
        let shown = store.chat_messages(&s.id, false).unwrap();
        assert!(shown.len() <= all.len());
        assert!(shown.iter().all(|m| !m.is_context));
        for m in &all {
            assert!(matches!(m.role.as_str(), "user" | "assistant" | "system"));
            assert!(matches!(m.msg_type.as_str(), "text" | "image"));
            assert!(surf_store::time::parse(&m.created_at).is_some());
            if !m.sources.is_empty() {
                with_sources += 1;
                assert!(m.sources.iter().all(|src| !src.resource_id.is_empty()));
            }
        }
        messages += all.len();
    }
    eprintln!("[chats] {} sesiones, {messages} mensajes, {with_sources} con citas", sessions.len());
}

#[test]
fn json_de_escritorios_exportado() {
    // Si el jefe de obra ya exportó la IndexedDB, debe leerse y reescribirse sin perder nada.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("run")
        .join("import")
        .join("horizon-idb.json");
    if !path.is_file() {
        eprintln!("[json_de_escritorios_exportado] sin exportación: prueba omitida");
        return;
    }
    let state = surf_store::load_desktops(&path).unwrap();
    for d in &state.desktops {
        assert!(!d.id.is_empty());
        for item in &d.items {
            assert!(item.width > 0 && item.height > 0);
            assert!(item.resource_id.is_some() || item.space_id.is_some());
        }
    }
    for t in &state.tabs {
        assert!(!t.id.is_empty() && !t.tab_type.is_empty());
    }
    let original: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let rewritten: serde_json::Value = serde_json::from_str(&state.to_json().unwrap()).unwrap();
    assert_eq!(original, rewritten, "la ida y vuelta conserva todo el JSON");
    eprintln!("[json_de_escritorios_exportado] {} escritorios, {} pestañas", state.desktops.len(), state.tabs.len());
}
