//! Utilidades de las pruebas: localizar la copia del perfil real y montar perfiles temporales.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use surf_store::Store;

/// Copia del perfil real de Surf (solo lectura). Se puede cambiar con `SURF_STORE_TEST_PROFILE`.
pub fn reference_profile() -> Option<PathBuf> {
    let dir = match std::env::var_os("SURF_STORE_TEST_PROFILE") {
        Some(p) => PathBuf::from(p),
        None => {
            let local = std::env::var_os("LOCALAPPDATA")?;
            PathBuf::from(local).join("Temp").join("s60").join("Surf")
        }
    };
    if dir.join("sffs_backend").join("surf-0-01.sqlite").is_file() {
        Some(dir)
    } else {
        None
    }
}

/// Abre la copia de referencia en solo lectura, o avisa y devuelve `None` si no está.
pub fn open_reference(test: &str) -> Option<Store> {
    match reference_profile() {
        Some(dir) => Some(Store::open_read_only(&dir).expect("abrir la copia de referencia")),
        None => {
            eprintln!("[{test}] sin copia de referencia del perfil de Surf: prueba omitida");
            None
        }
    }
}

/// Perfil temporal bajo `store/testdata-tmp/`, que se borra al soltarlo.
pub struct TempProfile {
    pub dir: PathBuf,
}

impl TempProfile {
    fn base(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("testdata-tmp")
            .join(format!("{name}-{}", &Store::new_id()[..8]));
        std::fs::create_dir_all(&dir).expect("crear carpeta temporal");
        dir
    }

    /// Perfil vacío recién creado (esquema de Surf, sin datos).
    pub fn empty(name: &str) -> TempProfile {
        TempProfile { dir: Self::base(name) }
    }

    /// Copia de trabajo del perfil de referencia: la base de datos (con su WAL) y los ficheros de recurso
    /// pequeños (notas, enlaces…; los binarios grandes no hacen falta). `None` si no hay referencia.
    pub fn copy_of_reference(name: &str) -> Option<TempProfile> {
        let reference = reference_profile()?;
        let dir = Self::base(name);
        let src = reference.join("sffs_backend");
        let dst = dir.join("sffs_backend");
        std::fs::create_dir_all(dst.join("resources")).unwrap();
        for file in ["surf-0-01.sqlite", "surf-0-01.sqlite-wal", "surf-0-01.sqlite-shm"] {
            if src.join(file).is_file() {
                std::fs::copy(src.join(file), dst.join(file)).expect("copiar la base de datos");
            }
        }
        if let Ok(entries) = std::fs::read_dir(src.join("resources")) {
            for entry in entries.flatten() {
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_file() && meta.len() <= 300_000 {
                    // Algunos ficheros (ejecutables descargados) pueden estar bloqueados por el antivirus.
                    let _ = std::fs::copy(entry.path(), dst.join("resources").join(entry.file_name()));
                }
            }
        }
        Some(TempProfile { dir })
    }
}

impl Drop for TempProfile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        // Si era la última, quita también la carpeta contenedora (falla sin más si no está vacía).
        if let Some(parent) = self.dir.parent() {
            let _ = std::fs::remove_dir(parent);
        }
    }
}
