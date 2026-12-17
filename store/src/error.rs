//! Tipo de error de la biblioteca.

use std::fmt;

/// Error de `surf-store`.
#[derive(Debug)]
pub enum Error {
    /// Error de SQLite.
    Sqlite(rusqlite::Error),
    /// Error de entrada/salida (ficheros de recursos, JSON de escritorio…).
    Io(std::io::Error),
    /// JSON no válido (nombre de un contexto, fichero de un enlace, exportación de IndexedDB…).
    Json(serde_json::Error),
    /// No existe el recurso, contexto, sesión… con ese identificador.
    NotFound(String),
    /// Se intentó escribir en un almacén abierto en solo lectura.
    ReadOnly,
    /// El perfil o los datos no tienen la forma esperada.
    Invalid(String),
}

/// Resultado de `surf-store`.
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Sqlite(e) => write!(f, "sqlite: {e}"),
            Error::Io(e) => write!(f, "io: {e}"),
            Error::Json(e) => write!(f, "json: {e}"),
            Error::NotFound(what) => write!(f, "no encontrado: {what}"),
            Error::ReadOnly => write!(f, "el almacén está abierto en solo lectura"),
            Error::Invalid(what) => write!(f, "datos no válidos: {what}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Sqlite(e) => Some(e),
            Error::Io(e) => Some(e),
            Error::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sqlite(e)
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}
