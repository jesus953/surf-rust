//! Datos de Surf: `sffs_backend/` (SQLite `surf-0-01.sqlite` + `resources/` + `index.usearch`).
//!
//! La base se copia junto con su `-wal` a una carpeta temporal (copia instantánea, ver `snapshot.rs`), ahí se abre
//! con `surf-store`, se vuelca el WAL (`checkpoint`), se comprueba (`integrity_check`) y se cuenta; el archivo
//! resultante, ya sin WAL, es el que se instala en el destino con un renombrado. El historial va dentro.
use std::path::{Path, PathBuf};

use serde_json::Value;
use surf_store::Store;

use super::ledger::{self, Decision};
use super::snapshot;
use super::{Category, CategoryReport, Ctx, Status};

const BACKEND: &str = "sffs_backend";
const DB: &str = "surf-0-01.sqlite";
const NOTE_TYPE: &str = "application/vnd.space.document.space-note";

/// Recuentos de una base de Surf (para comparar origen y destino).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub resources: i64,
    pub notes: i64,
    pub spaces: i64,
    pub space_entries: i64,
    pub tags: i64,
    pub history: i64,
    pub chats: i64,
    pub chat_messages: i64,
}

pub fn counts(store: &Store) -> Result<Counts, String> {
    let conn = store.connection();
    let n = |sql: &str| -> Result<i64, String> { conn.query_row(sql, [], |r| r.get(0)).map_err(|e| format!("recuento: {e}")) };
    Ok(Counts {
        resources: n("SELECT count(*) FROM resources")?,
        notes: n(&format!("SELECT count(*) FROM resources WHERE resource_type = '{NOTE_TYPE}'"))?,
        spaces: n("SELECT count(*) FROM spaces")?,
        space_entries: n("SELECT count(*) FROM space_entries")?,
        tags: n("SELECT count(*) FROM resource_tags")?,
        history: n("SELECT count(*) FROM history_entries")?,
        chats: n("SELECT count(*) FROM ai_sessions")?,
        chat_messages: n("SELECT count(*) FROM ai_session_messages")?,
    })
}

/// Ids de los recursos de la base (= nombres de archivo en `resources/`).
fn resource_ids(store: &Store) -> Vec<String> {
    let Ok(mut st) = store.connection().prepare("SELECT id FROM resources") else { return Vec::new() };
    st.query_map([], |r| r.get::<_, String>(0)).map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
}

fn sidecars(db: &Path) -> [PathBuf; 2] {
    let with = |suffix: &str| {
        let mut name = db.file_name().unwrap_or_default().to_os_string();
        name.push(suffix);
        db.with_file_name(name)
    };
    [with("-wal"), with("-shm")]
}

/// Huella de la base instalada en un perfil: la del archivo y, si hay un WAL con contenido (la aplicación escribió
/// después), una marca que la hace distinta de cualquier huella apuntada.
fn installed_hash(db: &Path) -> Option<String> {
    let h = ledger::sha_file(db)?;
    let wal = &sidecars(db)[0];
    Some(if std::fs::metadata(wal).is_ok_and(|m| m.len() > 0) { format!("{h}+wal") } else { h })
}

#[cfg(windows)]
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` termina en cero y `free` vive durante la llamada.
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(windows::core::PCWSTR(wide.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

#[cfg(not(windows))]
fn free_space(_dir: &Path) -> Option<u64> {
    None
}

struct Snapshot {
    /// «Perfil» temporal: `<tmp>/snap/sffs_backend/surf-0-01.sqlite`, ya sin WAL.
    profile: PathBuf,
    source_hash: String,
    file_hash: String,
    counts: Counts,
    foreign_key_problems: i64,
}

fn take_snapshot(ctx: &mut Ctx) -> Result<Snapshot, String> {
    let profile = ctx.tmp.path().join("snap");
    let dir = profile.join(BACKEND);
    let db = snapshot::snapshot_sqlite(&ctx.src().join(BACKEND), DB, &dir).map_err(|e| format!("no se pudo copiar la base de datos de Surf: {e}"))?;
    // Huella del origen: los bytes tal como estaban (base + WAL), antes de abrir nada.
    let wal = &sidecars(&db)[0];
    let source_hash = format!("{}:{}", ledger::sha_file(&db).unwrap_or_default(), ledger::sha_file(wal).unwrap_or_default());
    std::fs::create_dir_all(dir.join("resources")).map_err(|e| e.to_string())?;
    let (counts, fk) = {
        let store = Store::open(&profile).map_err(|e| format!("la copia de la base no se abre: {e}"))?;
        store.checkpoint().map_err(|e| format!("no se pudo volcar el WAL de la copia: {e}"))?;
        store.integrity_check().map_err(|e| format!("la base de Surf no pasa la comprobación de integridad: {e}"))?;
        let fk: i64 = store.connection().query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap_or(0);
        (counts(&store)?, fk)
    };
    // Al cerrar la última conexión SQLite borra el WAL; por si acaso, que no quede ninguno con datos.
    for side in sidecars(&db) {
        if std::fs::metadata(&side).is_ok_and(|m| m.len() > 0 && side.to_string_lossy().ends_with("-wal")) {
            return Err("la copia de la base conserva un WAL sin volcar".into());
        }
        let _ = std::fs::remove_file(&side);
    }
    let file_hash = ledger::sha_file(&db).ok_or("no se pudo leer la copia de la base")?;
    Ok(Snapshot { profile, source_hash, file_hash, counts, foreign_key_problems: fk })
}

fn counts_into(mut r: CategoryReport, c: &Counts) -> CategoryReport {
    for (k, v) in [("recursos", c.resources), ("notas", c.notes), ("contextos", c.spaces), ("entradas_de_contexto", c.space_entries), ("etiquetas", c.tags), ("chats", c.chats), ("mensajes_de_chat", c.chat_messages)] {
        r.counts.insert(k.into(), Value::from(v));
    }
    r
}

pub(crate) fn import(ctx: &mut Ctx) -> Vec<CategoryReport> {
    let src_backend = ctx.src().join(BACKEND);
    if !src_backend.join(DB).is_file() {
        let why = "el perfil de Surf no tiene base de datos (sffs_backend)";
        return vec![CategoryReport::new(Category::Data, Status::Skipped).note(why), CategoryReport::new(Category::Files, Status::Skipped).note(why), CategoryReport::new(Category::History, Status::Skipped).note(why)];
    }
    ctx.stage(Category::Data, "Copiando la base de datos de Surf…");
    let snap = match take_snapshot(ctx) {
        Ok(s) => s,
        Err(e) => return vec![CategoryReport::failed(Category::Data, e.clone()), CategoryReport::failed(Category::Files, "sin base de datos no se copian los archivos"), CategoryReport::failed(Category::History, e)],
    };
    // Pedido solo como consulta (el fondo y el nombre del contexto salen de la base): no se instala nada en el destino.
    if ![Category::Data, Category::Files, Category::History].iter().any(|c| ctx.wants(*c)) {
        ctx.data_profile = Some(snap.profile.clone());
        return Vec::new();
    }
    let dest_dir = ctx.dest().join(BACKEND);
    let dest_db = dest_dir.join(DB);
    let current = installed_hash(&dest_db);
    let decision = ledger::decide(ctx.ledger.artifacts.get("backend"), current.as_deref(), &snap.source_hash, Some(&snap.file_hash), ctx.opts.existing);
    let mut data = counts_into(CategoryReport::new(Category::Data, Status::Imported), &snap.counts);
    if snap.foreign_key_problems > 0 {
        data.notes.push(format!("la base de Surf ya traía {} referencias sueltas (se copian tal cual)", snap.foreign_key_problems));
    }
    // ¿Qué base acabará en el destino? La de Surf (`from_source`) o la que ya tenía la copia.
    let mut from_source = true;
    match decision {
        Decision::Unchanged => {
            data.status = Status::Unchanged;
            ctx.ledger.record("backend", &snap.source_hash, &snap.file_hash);
        }
        Decision::Keep => {
            data.status = Status::Kept;
            from_source = false;
        }
        Decision::Write { backup, existed } => {
            data.status = if existed { Status::Updated } else { Status::Imported };
            if !ctx.dry() {
                if let Err(e) = install_db(ctx, &snap, &dest_db, backup) {
                    return vec![CategoryReport::failed(Category::Data, e.clone()), CategoryReport::failed(Category::Files, "no se instaló la base de datos"), CategoryReport::failed(Category::History, e)];
                }
            }
        }
    }
    // Comprobación con surf-store sobre lo que queda en el destino (o sobre la copia temporal en un ensayo).
    let check_profile = if ctx.dry() && from_source { snap.profile.clone() } else { ctx.dest().to_path_buf() };
    let mut history = CategoryReport::new(Category::History, data.status).count("entradas", snap.counts.history);
    match Store::open_read_only(&check_profile) {
        Ok(store) => {
            let verified = store.integrity_check().map_err(|e| e.to_string()).and_then(|()| counts(&store));
            match verified {
                Ok(c) if !from_source => {
                    data = counts_into(CategoryReport::new(Category::Data, Status::Kept), &c).count("recursos_en_surf", snap.counts.resources).count("notas_en_surf", snap.counts.notes);
                    data.notes.push("la copia ya tiene datos propios (notas, historial…) y no se sustituyen; para traer los de Surf encima hay que pedir «reemplazar» (se guarda un respaldo). No se mezclan las dos bases".into());
                    history = CategoryReport::new(Category::History, Status::Kept).count("entradas", c.history).count("entradas_en_surf", snap.counts.history);
                }
                Ok(c) if c == snap.counts => {
                    data.counts.insert("comprobado_integridad".into(), true.into());
                    data.counts.insert("recuentos_iguales_al_origen".into(), true.into());
                }
                Ok(_) => {
                    data.status = Status::Failed;
                    data.notes.push("los recuentos del destino no coinciden con los del origen".into());
                }
                Err(e) => {
                    data.status = Status::Failed;
                    data.notes.push(format!("la base del destino no pasa la comprobación: {e}"));
                }
            }
            ctx.data_profile = Some(check_profile.clone());
        }
        Err(e) => {
            data.status = Status::Failed;
            data.notes.push(format!("la base del destino no se abre: {e}"));
        }
    }
    if data.status == Status::Failed {
        history.status = Status::Failed;
    }
    let files = if ctx.wants(Category::Files) { copy_resources(ctx, from_source, decision, &check_profile) } else { CategoryReport::new(Category::Files, Status::Skipped) };
    vec![data, files, history]
}

/// Pone la copia comprobada como base del destino. Lo que hubiera se aparta (si no era nuestro) o se quita.
fn install_db(ctx: &mut Ctx, snap: &Snapshot, dest_db: &Path, backup: bool) -> Result<(), String> {
    let dest_dir = dest_db.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dest_dir.join("resources")).map_err(|e| format!("no se pudo crear {BACKEND}: {e}"))?;
    let busy = |e: std::io::Error| format!("no se pudo sustituir la base de datos del destino ({e}); cierra la aplicación y repite");
    // La base vieja y sus acompañantes se van juntos: un `-wal` viejo junto a la base nueva la corrompería.
    for (path, suffix) in std::iter::once((dest_db.to_path_buf(), "")).chain(sidecars(dest_db).into_iter().zip(["-wal", "-shm"])) {
        if !path.exists() {
            continue;
        }
        if backup {
            ctx.backup.stash(&path, &format!("{BACKEND}/{DB}{suffix}")).map_err(busy)?;
        } else {
            std::fs::remove_file(&path).map_err(busy)?;
        }
    }
    let src_db = snap.profile.join(BACKEND).join(DB);
    if std::fs::rename(&src_db, dest_db).is_err() {
        // Otro volumen (no debería: la carpeta temporal está en el destino): copia + renombrado.
        snapshot::copy_file_atomic(&src_db, dest_db, |_| {}).map_err(|e| format!("no se pudo instalar la base de datos: {e}"))?;
    }
    ctx.ledger.record("backend", &snap.source_hash, &snap.file_hash);
    // `index.usearch` (vectores de la búsqueda semántica): acompaña a la base aunque esta versión no lo use.
    let index = ctx.src().join(BACKEND).join("index.usearch");
    if index.is_file() {
        let _ = snapshot::copy_file_atomic(&index, &dest_dir.join("index.usearch"), |_| {});
    }
    Ok(())
}

/// Copia `resources/`. Con la base de Surf instalada (`from_source`) el origen manda; si la copia conservó su propia
/// base, solo se añaden los archivos que falten y no se toca ninguno existente.
fn copy_resources(ctx: &mut Ctx, from_source: bool, decision: Decision, check_profile: &Path) -> CategoryReport {
    let src_dir = ctx.src().join(BACKEND).join("resources");
    let dst_dir = ctx.dest().join(BACKEND).join("resources");
    let files = match snapshot::walk(&src_dir) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return CategoryReport::failed(Category::Files, format!("no se pudo listar los archivos de Surf: {e}")),
    };
    let total_bytes: u64 = files.iter().map(|f| f.1).sum();
    // Qué hay que copiar.
    let mut todo: Vec<(&String, u64, bool)> = Vec::new(); // (nombre, tamaño, ¿sustituye a uno distinto?)
    let (mut same, mut kept_different) = (0u64, 0u64);
    for (rel, len) in &files {
        let dst = dst_dir.join(rel);
        if !dst.exists() {
            todo.push((rel, *len, false));
        } else if snapshot::same_stamp(&src_dir.join(rel), &dst) {
            same += 1;
        } else if from_source {
            todo.push((rel, *len, true));
        } else {
            kept_different += 1;
        }
    }
    let todo_bytes: u64 = todo.iter().map(|t| t.1).sum();
    let mut r = CategoryReport::new(Category::Files, Status::Unchanged).count("archivos", files.len()).count("bytes", total_bytes).count("ya_estaban", same).count("a_copiar", todo.len()).count("bytes_a_copiar", todo_bytes);
    if kept_different > 0 {
        r.counts.insert("distintos_conservados".into(), kept_different.into());
    }
    r.notes.push("no se copia `fastembed-cache` (modelo de búsqueda semántica: se puede volver a descargar) ni copias antiguas del índice".into());
    if todo.is_empty() {
        r.status = if files.is_empty() { Status::Skipped } else { Status::Unchanged };
        return verify_resources(ctx, r, &files, &dst_dir, from_source, check_profile);
    }
    r.status = if same > 0 || matches!(decision, Decision::Write { existed: true, .. }) { Status::Updated } else { Status::Imported };
    if ctx.dry() {
        return r;
    }
    if let Some(free) = free_space(ctx.dest()) {
        // Margen de 256 MB para no dejar el disco a cero.
        if free < todo_bytes.saturating_add(256 << 20) {
            return CategoryReport::failed(Category::Files, format!("no hay espacio en el disco de destino: hacen falta {} MB y quedan {} MB", todo_bytes >> 20, free >> 20)).count("archivos", files.len()).count("bytes_a_copiar", todo_bytes);
        }
    }
    ctx.stage(Category::Files, "Copiando los archivos guardados…");
    let (mut done, mut copied, mut last_tick) = (0u64, 0u64, std::time::Instant::now());
    let mut errors: Vec<String> = Vec::new();
    let backup_replaced = matches!(decision, Decision::Write { backup: true, .. });
    for (rel, len, replaces) in &todo {
        let (src, dst) = (src_dir.join(rel), dst_dir.join(rel));
        if *replaces && backup_replaced {
            let _ = ctx.backup.stash(&dst, &format!("{BACKEND}/resources/{rel}"));
        }
        let before = done;
        let result = {
            let emit_done = &mut done;
            let tick = &mut last_tick;
            let mut pending: Vec<u64> = Vec::new();
            let res = snapshot::copy_file_atomic(&src, &dst, |n| {
                *emit_done += n;
                if tick.elapsed() >= std::time::Duration::from_millis(200) {
                    *tick = std::time::Instant::now();
                    pending.push(*emit_done);
                }
            });
            (res, pending)
        };
        // El progreso se avisa fuera del cierre de copia (que no puede tomar prestado `ctx`).
        if let Some(d) = result.1.last() {
            ctx.progress(Category::Files, *d, todo_bytes);
        }
        match result.0 {
            Ok(_) => copied += 1,
            Err(e) => {
                done = before + len;
                // Sin nombres de archivo en el informe: solo el motivo.
                if errors.len() < 3 {
                    errors.push(format!("un archivo no se pudo copiar: {e}"));
                }
            }
        }
    }
    ctx.progress(Category::Files, todo_bytes, todo_bytes);
    r.counts.insert("copiados".into(), copied.into());
    let failed = todo.len() as u64 - copied;
    if failed > 0 {
        r.status = Status::Partial;
        r.counts.insert("fallidos".into(), failed.into());
        r.notes.extend(errors);
    }
    verify_resources(ctx, r, &files, &dst_dir, from_source, check_profile)
}

/// Comprueba que cada archivo del origen está en el destino con su tamaño y que cada recurso de la base tiene su
/// archivo.
fn verify_resources(ctx: &mut Ctx, mut r: CategoryReport, files: &[(String, u64)], dst_dir: &Path, from_source: bool, check_profile: &Path) -> CategoryReport {
    if ctx.dry() {
        return r;
    }
    let wrong = files.iter().filter(|(rel, len)| std::fs::metadata(dst_dir.join(rel)).map(|m| m.len()).ok() != Some(*len)).count();
    if from_source {
        r.counts.insert("no_coinciden_con_el_origen".into(), wrong.into());
        if wrong > 0 && r.status != Status::Failed {
            r.status = Status::Partial;
        }
    }
    if let Ok(store) = Store::open_read_only(check_profile) {
        let ids = resource_ids(&store);
        let missing = ids.iter().filter(|id| !dst_dir.join(id).is_file()).count();
        r.counts.insert("recursos_sin_archivo".into(), missing.into());
        if missing > 0 {
            r.notes.push(format!("{missing} recursos de la base no tienen archivo (tampoco lo tenían en Surf si el origen estaba completo)"));
        }
    }
    r
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Perfil de Surf de mentira con una base real de `surf-store` y dos archivos de recurso. Devuelve la conexión
    /// abierta: mientras viva hay WAL con cambios sin volcar, como con Surf en marcha.
    pub fn fake_surf_backend(profile: &Path) -> (Store, Counts, String) {
        let store = Store::open_or_create(profile).unwrap();
        let note = store.create_note(Some("Nota de prueba"), Some("<p>hola</p>")).unwrap();
        store.write_note(&note.id, "<p>hola, mundo</p>").unwrap();
        let space = store.create_space(&surf_store::SpaceData::named("Pruebas").with_emoji("🧪")).unwrap();
        store.add_resource_to_space(&space.id, &note.id).unwrap();
        store.add_navigation("https://ejemplo.test/a", "").unwrap();
        store.add_navigation("https://ejemplo.test/b", "").unwrap();
        // Un archivo suelto en `resources/` (una imagen PNG mínima), como los que deja Surf.
        std::fs::write(store.resources_dir().join("11111111-2222-4333-8444-555555555555"), PNG_1X1).unwrap();
        let c = counts(&store).unwrap();
        (store, c, space.id)
    }

    /// PNG de 1×1 válido.
    pub const PNG_1X1: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49,
        0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
}
