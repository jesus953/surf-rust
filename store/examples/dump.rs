//! Resumen estructural de un perfil de Surf: cuentas por tipo, notas, contextos… Nunca imprime contenido
//! del usuario: los nombres se sustituyen por su longitud.
//!
//! Uso: `cargo run --example dump -- [carpeta_del_perfil]`
//! (por defecto, la copia de pruebas `%LOCALAPPDATA%\Temp\s60\Surf`). Abre siempre en solo lectura.

use std::path::PathBuf;

use surf_store::{KindFilter, ListOptions, Scope, Store};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = match std::env::args_os().nth(1) {
        Some(arg) => PathBuf::from(arg),
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("falta LOCALAPPDATA; pasa la carpeta del perfil")?)
            .join("Temp")
            .join("s60")
            .join("Surf"),
    };
    let store = Store::open_read_only(&dir)?;
    println!("perfil: {}", dir.display());
    println!("user_version: {}", store.user_version()?);
    println!("integridad: {}", if store.integrity_check().is_ok() { "ok" } else { "DAÑADA" });

    println!("\n== recursos por tipo (todas las filas) ==");
    let mut total = 0;
    for (resource_type, n) in store.count_by_type()? {
        println!("{n:6}  {resource_type}");
        total += n;
    }
    println!("{total:6}  TOTAL");

    println!("\n== «Mis cosas» ==");
    for (label, scope) in [("Library", Scope::Everything), ("Inbox", Scope::Inbox), ("Notes", Scope::Notes)] {
        let visible = store.list_resources(&ListOptions { limit: Some(0), ..ListOptions::new(scope.clone()) })?.total;
        let kinds: Vec<String> = store
            .count_by_kind(&scope)?
            .into_iter()
            .map(|(kind, n)| format!("{}={n}", kind.id()))
            .collect();
        println!("{label:8} {visible:5} recursos visibles  ({})", kinds.join(", "));
    }
    let library = store.list(&ListOptions::everything())?;
    let missing = library
        .items
        .iter()
        .filter_map(|e| e.as_resource())
        .filter(|r| !r.file_exists())
        .count();
    println!("Library con contextos: {} elementos; {missing} recursos sin fichero en esta copia", library.total);
    let surflets = store.list_resources(&ListOptions::everything().kind(KindFilter::Surflets))?.total;
    println!("surflets: {surflets}");

    println!("\n== notas ==");
    let notes = store.list_notes(true)?;
    let hidden = notes.iter().filter(|n| n.hidden).count();
    println!("{} notas ({hidden} ocultas por vacías)", notes.len());
    for note in &notes {
        let html = store.read_note(&note.id)?;
        println!(
            "  título de {:3} car. · {:6} bytes de HTML · {} chats enlazados · modificada {}",
            note.title.chars().count(),
            html.len(),
            note.linked_chats.len(),
            note.updated_at
        );
    }

    println!("\n== contextos ==");
    let counts = store.space_entry_counts()?;
    for space in store.list_spaces()? {
        let n = counts.iter().find(|(id, _)| *id == space.id).map(|(_, n)| *n).unwrap_or(0);
        println!(
            "  #{} nombre de {} car. · {} · {}{}· {n} recursos · {} subcontextos · orden {:?}",
            space.index,
            space.name().chars().count(),
            space.data.icon_string().split(";;").next().unwrap_or(""),
            if space.data.pinned() { "fijado " } else { "" },
            if space.data.is_default() { "por defecto " } else { "" },
            space.child_space_ids.len(),
            space.data.sort_by(),
        );
    }

    println!("\n== historial ==");
    println!("{} entradas; {} en la vista History (una por URL y día)", store.history_count()?, store.history_view(5000)?.len());

    println!("\n== chats ==");
    let sessions = store.list_chat_sessions(None)?;
    let mut messages = 0;
    let mut non_empty = 0;
    for s in &sessions {
        let n = store.chat_messages(&s.id, true)?.len();
        messages += n;
        non_empty += (n > 0) as usize;
    }
    println!("{} sesiones ({non_empty} con mensajes), {messages} mensajes", sessions.len());
    Ok(())
}
