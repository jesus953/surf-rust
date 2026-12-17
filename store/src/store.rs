//! Apertura del perfil y utilidades comunes.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::error::{Error, Result};
use crate::schema;

/// Carpeta del backend dentro del perfil de Surf.
pub const BACKEND_DIR: &str = "sffs_backend";
/// Nombre del fichero SQLite.
pub const DB_FILE: &str = "surf-0-01.sqlite";
/// Carpeta con un fichero por recurso.
pub const RESOURCES_DIR: &str = "resources";

/// Espera por defecto cuando otro proceso (p. ej. el Surf original) tiene bloqueada la base de datos.
/// Surf usa 60 s; aquí es más corta para no congelar la interfaz. Se cambia con [`Store::set_busy_timeout`].
pub const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Un perfil de Surf abierto: la base de datos SQLite más la carpeta de recursos.
///
/// Todas las operaciones son síncronas. `Store` es `Send` pero no `Sync` (una conexión SQLite): para usarlo
/// desde varios hilos, mételo en un `Mutex` o abre un `Store` por hilo (WAL admite varios lectores y un escritor).
pub struct Store {
    pub(crate) conn: Connection,
    profile_dir: PathBuf,
    backend_dir: PathBuf,
    resources_dir: PathBuf,
    read_only: bool,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("profile_dir", &self.profile_dir)
            .field("read_only", &self.read_only)
            .finish()
    }
}

impl Store {
    /// Abre para lectura y escritura el perfil de Surf que hay en `profile_dir`
    /// (`<profile_dir>/sffs_backend/surf-0-01.sqlite` y `<profile_dir>/sffs_backend/resources/`).
    ///
    /// No crea ni migra nada: si la base de datos no existe o no tiene el esquema de Surf, devuelve error.
    pub fn open(profile_dir: &Path) -> Result<Store> {
        Self::open_impl(profile_dir, false, false)
    }

    /// Abre el perfil en solo lectura. Cualquier operación de escritura devuelve [`Error::ReadOnly`].
    ///
    /// Nota: una base de datos en modo WAL necesita poder usar su fichero `-shm` incluso para leer, así que la
    /// carpeta debe ser escribible si hay un `-wal` pendiente (SQLite no modifica el `.sqlite` en este modo).
    pub fn open_read_only(profile_dir: &Path) -> Result<Store> {
        Self::open_impl(profile_dir, true, false)
    }

    /// Como [`Store::open`], pero si el perfil no tiene todavía datos de Surf crea las carpetas y una base de
    /// datos vacía con el mismo esquema que Surf 0.5.18 (WAL, `user_version = 2`).
    pub fn open_or_create(profile_dir: &Path) -> Result<Store> {
        Self::open_impl(profile_dir, false, true)
    }

    fn open_impl(profile_dir: &Path, read_only: bool, create: bool) -> Result<Store> {
        let backend_dir = profile_dir.join(BACKEND_DIR);
        let db_path = backend_dir.join(DB_FILE);
        let resources_dir = backend_dir.join(RESOURCES_DIR);

        let exists = db_path.is_file();
        if !exists && !create {
            return Err(Error::NotFound(format!(
                "base de datos de Surf en {}",
                db_path.display()
            )));
        }
        if create {
            std::fs::create_dir_all(&resources_dir)?;
        }

        let flags = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
        } else if create {
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
        };
        let conn = Connection::open_with_flags(&db_path, flags)?;
        conn.busy_timeout(DEFAULT_BUSY_TIMEOUT)?;

        if read_only {
            conn.pragma_update(None, "query_only", true)?;
        } else {
            // Los mismos ajustes por conexión que el backend de Surf (los que afectan al comportamiento).
            // journal_mode es persistente: en un perfil de Surf ya es WAL y esto no cambia nada.
            let _mode: String =
                conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
            conn.pragma_update(None, "synchronous", "NORMAL")?;
        }
        // El backend de Surf (rusqlite «bundled») corre con las claves foráneas activas: de ellas dependen
        // los borrados en cascada de etiquetas, entradas de contexto, mensajes de chat…
        conn.pragma_update(None, "foreign_keys", true)?;

        if !exists && create {
            conn.execute_batch(schema::SCHEMA_SQL)?;
            conn.pragma_update(None, "user_version", schema::USER_VERSION)?;
        }

        let store = Store {
            conn,
            profile_dir: profile_dir.to_path_buf(),
            backend_dir,
            resources_dir,
            read_only,
        };
        store.check_schema()?;
        Ok(store)
    }

    fn check_schema(&self) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
        let names: Vec<String> = stmt
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for table in schema::REQUIRED_TABLES {
            if !names.iter().any(|n| n == table) {
                return Err(Error::Invalid(format!(
                    "la base de datos no parece de Surf: falta la tabla `{table}`"
                )));
            }
        }
        Ok(())
    }

    /// Carpeta del perfil con la que se abrió.
    pub fn profile_dir(&self) -> &Path {
        &self.profile_dir
    }

    /// `<perfil>/sffs_backend`.
    pub fn backend_dir(&self) -> &Path {
        &self.backend_dir
    }

    /// `<perfil>/sffs_backend/resources`: un fichero por recurso, con el id como nombre.
    pub fn resources_dir(&self) -> &Path {
        &self.resources_dir
    }

    /// Ruta del fichero SQLite.
    pub fn db_path(&self) -> PathBuf {
        self.backend_dir.join(DB_FILE)
    }

    /// `true` si se abrió con [`Store::open_read_only`].
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Cambia el tiempo máximo de espera ante un bloqueo de otro proceso.
    pub fn set_busy_timeout(&self, timeout: Duration) -> Result<()> {
        self.conn.busy_timeout(timeout)?;
        Ok(())
    }

    /// Conexión SQLite subyacente, por si hace falta una consulta que la biblioteca no cubre.
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// `PRAGMA user_version` (2 en Surf 0.5.18).
    pub fn user_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    /// Ejecuta `PRAGMA integrity_check` y devuelve `Ok(())` solo si SQLite responde `ok`.
    pub fn integrity_check(&self) -> Result<()> {
        let mut stmt = self.conn.prepare("PRAGMA integrity_check")?;
        let rows: Vec<String> = stmt
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if rows.len() == 1 && rows[0] == "ok" {
            Ok(())
        } else {
            Err(Error::Invalid(format!(
                "integrity_check: {}",
                rows.join("; ")
            )))
        }
    }

    /// Vuelca el WAL al fichero principal (`PRAGMA wal_checkpoint(TRUNCATE)`). Opcional; SQLite lo hace solo.
    pub fn checkpoint(&self) -> Result<()> {
        self.require_writable()?;
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    pub(crate) fn require_writable(&self) -> Result<()> {
        if self.read_only {
            Err(Error::ReadOnly)
        } else {
            Ok(())
        }
    }

    /// Identificador nuevo, como los de Surf (UUID v4 en minúsculas con guiones).
    pub fn new_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }
}

/// Construye `?,?,?` para una cláusula `IN`.
pub(crate) fn placeholders(n: usize) -> String {
    let mut s = String::with_capacity(n * 2);
    for i in 0..n {
        if i > 0 {
            s.push(',');
        }
        s.push('?');
    }
    s
}
