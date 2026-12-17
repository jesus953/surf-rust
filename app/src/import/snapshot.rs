//! Acceso al perfil de ORIGEN, siempre de solo lectura, y copias instantáneas a una carpeta temporal.
//!
//! Regla de toda la importación: del origen solo se leen bytes (`File::open`, `read_dir`, `metadata`). Ni SQLite ni
//! el lector de LevelDB abren nunca un archivo del origen: trabajan sobre una copia hecha aquí. Así no se crean
//! `-shm`, `-journal`, `LOCK` ni `LOG` en el perfil de Surf, y da igual que Surf esté abierto.
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Carpeta temporal que se borra sola (también si la importación termina con error).
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(base: &Path, tag: &str) -> io::Result<Self> {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = base.join(format!(".surf-import-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
    /// Borra de `base` las carpetas temporales que dejó una importación interrumpida (corte de luz, proceso
    /// matado): pueden contener copias de la base de datos o de las cookies (cifradas) de Surf.
    pub fn sweep_stale(base: &Path, keep: &Path) -> usize {
        let Ok(list) = std::fs::read_dir(base) else { return 0 };
        list.flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".surf-import-") && e.path() != keep && e.path().is_dir())
            .filter(|e| std::fs::remove_dir_all(e.path()).is_ok())
            .count()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Huella barata de un archivo del origen: (tamaño, fecha de modificación).
pub fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

/// Copia los bytes de `src` a `dst` (crea las carpetas de `dst`). `src` se abre solo para leer y compartiendo
/// lectura, escritura y borrado, que es como `std` abre en Windows: no estorba a un Surf en marcha.
pub fn copy_file(src: &Path, dst: &Path, mut on_bytes: impl FnMut(u64)) -> io::Result<u64> {
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut input = std::fs::File::open(src)?;
    let mut output = std::fs::File::create(dst)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        output.write_all(&buf[..n])?;
        total += n as u64;
        on_bytes(n as u64);
    }
    output.flush()?;
    Ok(total)
}

/// Como [`copy_file`], pero escribe en `dst.part` y renombra al final (nunca deja un archivo a medias con el nombre
/// definitivo) y conserva la fecha de modificación del origen (sirve para saber en otra pasada que ya está copiado).
pub fn copy_file_atomic(src: &Path, dst: &Path, on_bytes: impl FnMut(u64)) -> io::Result<u64> {
    let mut name = dst.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let tmp = dst.with_file_name(name);
    let n = match copy_file(src, &tmp, on_bytes) {
        Ok(n) => n,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if let Some((_, mtime)) = stamp(src) {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&tmp) {
            let _ = f.set_modified(mtime);
        }
    }
    if let Err(e) = std::fs::rename(&tmp, dst) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(n)
}

/// ¿Está `dst` al día respecto a `src`? (mismo tamaño y misma fecha, con el margen de los sistemas de archivos).
pub fn same_stamp(src: &Path, dst: &Path) -> bool {
    match (stamp(src), stamp(dst)) {
        (Some((ls, ts)), Some((ld, td))) => {
            let diff = ts.duration_since(td).or_else(|_| td.duration_since(ts)).unwrap_or(Duration::MAX);
            ls == ld && diff <= Duration::from_secs(2)
        }
        _ => false,
    }
}

/// Copia un grupo de archivos que deben verse en el mismo instante (una SQLite y su `-wal`/`-journal`, o una carpeta
/// LevelDB). Tras copiar comprueba que ninguno cambió ni apareció/desapareció mientras tanto; si pasó, repite.
/// `list` devuelve en cada intento los archivos que hay ahora mismo (nombre relativo dentro de `src_dir`).
fn copy_group(src_dir: &Path, dst_dir: &Path, list: &dyn Fn() -> io::Result<Vec<String>>) -> io::Result<Vec<String>> {
    let mut last = io::Error::other("no se pudo obtener una copia estable");
    for attempt in 0..6 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(150 * attempt));
        }
        let _ = std::fs::remove_dir_all(dst_dir);
        std::fs::create_dir_all(dst_dir)?;
        let names = list()?;
        let before: Vec<_> = names.iter().map(|n| stamp(&src_dir.join(n))).collect();
        let mut failed = None;
        for n in &names {
            if let Err(e) = copy_file(&src_dir.join(n), &dst_dir.join(n), |_| {}) {
                failed = Some(e);
                break;
            }
        }
        if let Some(e) = failed {
            // Un archivo que ya no está (compactación de LevelDB, `-journal` borrado al confirmar): se repite.
            last = e;
            continue;
        }
        let after: Vec<_> = names.iter().map(|n| stamp(&src_dir.join(n))).collect();
        if before == after && list()? == names {
            return Ok(names);
        }
        last = io::Error::other("el origen cambió durante la copia");
    }
    Err(last)
}

/// Copia instantánea de una base SQLite (`name` dentro de `src_dir`) con sus acompañantes `-wal` y `-journal`.
/// El `-shm` no se copia: SQLite lo reconstruye a partir del `-wal` al abrir la copia. Devuelve la ruta de la copia.
pub fn snapshot_sqlite(src_dir: &Path, name: &str, dst_dir: &Path) -> io::Result<PathBuf> {
    if !src_dir.join(name).is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("no existe {name}")));
    }
    let list = || -> io::Result<Vec<String>> {
        let mut v = vec![name.to_owned()];
        for suffix in ["-wal", "-journal"] {
            let side = format!("{name}{suffix}");
            // Un acompañante vacío no aporta nada (y un `-journal` de 0 bytes confunde menos si no está).
            if stamp(&src_dir.join(&side)).is_some_and(|(len, _)| len > 0) {
                v.push(side);
            }
        }
        Ok(v)
    };
    copy_group(src_dir, dst_dir, &list)?;
    Ok(dst_dir.join(name))
}

/// Copia instantánea de una carpeta LevelDB: `CURRENT`, `MANIFEST-*`, tablas y diarios. No se copian `LOCK` ni `LOG*`
/// (no hacen falta para leer) y nunca se abre la base de origen como LevelDB.
pub fn snapshot_leveldb(src_dir: &Path, dst_dir: &Path) -> io::Result<()> {
    let list = || -> io::Result<Vec<String>> {
        let mut v = Vec::new();
        for e in std::fs::read_dir(src_dir)? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            let wanted = name == "CURRENT" || name.starts_with("MANIFEST-") || [".ldb", ".sst", ".log"].iter().any(|x| name.ends_with(x));
            if wanted && e.file_type().is_ok_and(|t| t.is_file()) {
                v.push(name);
            }
        }
        v.sort();
        Ok(v)
    };
    copy_group(src_dir, dst_dir, &list).map(|_| ())
}

/// Todos los archivos bajo `dir` (rutas relativas con `/`), en orden. Los enlaces y carpetas especiales se ignoran.
pub fn walk(dir: &Path) -> io::Result<Vec<(String, u64)>> {
    fn rec(base: &Path, rel: &str, out: &mut Vec<(String, u64)>) -> io::Result<()> {
        let here = if rel.is_empty() { base.to_path_buf() } else { base.join(rel) };
        for e in std::fs::read_dir(&here)? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            let child = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            let ty = e.file_type()?;
            if ty.is_dir() {
                rec(base, &child, out)?;
            } else if ty.is_file() {
                out.push((child, e.metadata()?.len()));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    rec(dir, "", &mut out)?;
    out.sort();
    Ok(out)
}

/// Ruta absoluta y normalizada para comparar carpetas (resuelve `..`, mayúsculas de unidad y enlaces si existen).
pub fn normalized(p: &Path) -> PathBuf {
    let abs = std::fs::canonicalize(p).unwrap_or_else(|_| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()));
    let s = abs.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    PathBuf::from(s.trim_end_matches(['\\', '/']).to_lowercase())
}

/// ¿Es `inner` la misma carpeta que `outer` o está dentro de ella?
pub fn is_same_or_inside(inner: &Path, outer: &Path) -> bool {
    normalized(inner).starts_with(normalized(outer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_group_skips_empty_sidecars_and_shm() {
        let t = TempDir::new(&std::env::temp_dir(), "snap").unwrap();
        let (src, dst) = (t.path().join("src"), t.path().join("dst"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("db"), b"main").unwrap();
        std::fs::write(src.join("db-wal"), b"wal").unwrap();
        std::fs::write(src.join("db-journal"), b"").unwrap();
        std::fs::write(src.join("db-shm"), b"shm").unwrap();
        let copy = snapshot_sqlite(&src, "db", &dst).unwrap();
        assert_eq!(std::fs::read(copy).unwrap(), b"main");
        let names: Vec<_> = walk(&dst).unwrap().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["db", "db-wal"]);
    }

    #[test]
    fn leveldb_group_leaves_lock_and_log() {
        let t = TempDir::new(&std::env::temp_dir(), "snap").unwrap();
        let (src, dst) = (t.path().join("src"), t.path().join("dst"));
        std::fs::create_dir_all(&src).unwrap();
        for n in ["CURRENT", "MANIFEST-000001", "000003.log", "000005.ldb", "LOCK", "LOG", "LOG.old"] {
            std::fs::write(src.join(n), n).unwrap();
        }
        snapshot_leveldb(&src, &dst).unwrap();
        let names: Vec<_> = walk(&dst).unwrap().into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["000003.log", "000005.ldb", "CURRENT", "MANIFEST-000001"]);
    }

    #[test]
    fn stale_temp_folders_are_swept() {
        let base = TempDir::new(&std::env::temp_dir(), "sweep").unwrap();
        let mine = TempDir::new(base.path(), "work").unwrap();
        let stale = base.path().join(".surf-import-work-1-0");
        std::fs::create_dir_all(stale.join("snap")).unwrap();
        std::fs::write(stale.join("snap").join("Cookies"), b"x").unwrap();
        std::fs::create_dir_all(base.path().join("web")).unwrap();
        assert_eq!(TempDir::sweep_stale(base.path(), mine.path()), 1);
        assert!(!stale.exists() && mine.path().is_dir() && base.path().join("web").is_dir());
    }

    #[test]
    fn containment() {
        let t = TempDir::new(&std::env::temp_dir(), "snap").unwrap();
        let a = t.path().join("Surf");
        std::fs::create_dir_all(a.join("sub")).unwrap();
        assert!(is_same_or_inside(&a, &a));
        assert!(is_same_or_inside(&a.join("sub"), &a));
        assert!(is_same_or_inside(&a.join("sub").join("..").join("."), &a));
        assert!(!is_same_or_inside(&a, &a.join("sub")));
        assert!(!is_same_or_inside(&t.path().join("SurfRust"), &a));
    }

    #[test]
    fn atomic_copy_keeps_mtime_and_is_detected() {
        let t = TempDir::new(&std::env::temp_dir(), "snap").unwrap();
        let (src, dst) = (t.path().join("a"), t.path().join("out").join("b"));
        std::fs::write(&src, b"hola").unwrap();
        assert!(!same_stamp(&src, &dst));
        assert_eq!(copy_file_atomic(&src, &dst, |_| {}).unwrap(), 4);
        assert!(same_stamp(&src, &dst));
        assert!(!dst.with_file_name("b.part").exists());
    }
}
