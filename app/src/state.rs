//! Modelo de pestañas y sesión guardada.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::web::{TabId, WebTab};

pub struct Tab {
    pub id: TabId,
    pub title: String,
    /// Nombre puesto a mano («Renombrar pestaña»); vacío = se usa el título de la página.
    pub custom_title: String,
    pub url: String,
    pub pinned: bool,
    pub loading: bool,
    pub audible: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub favicon: Option<egui::TextureHandle>,
    pub favicon_tried: bool,
    /// `None` = pestaña sin cargar (se crea al activarla).
    pub web: Option<WebTab>,
    pub last_active: std::time::Instant,
    /// Contexto al que pertenece (`scopeId` de Surf; las fijadas no tienen): ver `contexts/`.
    pub scope: Option<String>,
    /// Id estable de la pestaña (el `id` de Surf en `horizon-idb.json`): ver `contexts/`.
    pub sid: String,
    /// Pestaña que la abrió (`window.open`, enlace con `target`): al cerrarse sola se vuelve a ella.
    pub opener: Option<TabId>,
    /// Última vez que la página pidió cerrarse sin ser una ventana emergente.
    pub close_asked: Option<std::time::Instant>,
}

impl Tab {
    pub fn new(id: TabId, url: &str) -> Self {
        Self {
            id,
            title: String::new(),
            custom_title: String::new(),
            url: url.to_owned(),
            pinned: false,
            loading: false,
            audible: false,
            can_back: false,
            can_forward: false,
            favicon: None,
            favicon_tried: false,
            web: None,
            last_active: std::time::Instant::now(),
            scope: None,
            sid: crate::contexts::new_sid(),
            opener: None,
            close_asked: None,
        }
    }
    pub fn label(&self) -> &str {
        if !self.custom_title.is_empty() {
            &self.custom_title
        } else if self.title.is_empty() {
            &self.url
        } else {
            &self.title
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct SavedTab {
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub custom_title: String,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    #[serde(default)]
    pub sidebar_hidden: bool,
    /// Ancho de la barra lateral (0 = el de fábrica, 250).
    #[serde(default)]
    pub sidebar_width: f32,
}

impl Session {
    pub fn path(profile: &Path) -> PathBuf {
        profile.join("session.json")
    }
    /// Carga la sesión. Si `session.json` falta o está roto (corte de luz a mitad de escritura, disco lleno…), se usa
    /// la copia anterior (`session.json.bak`) y, si tampoco, la escritura a medias (`session.json.tmp`).
    pub fn load(profile: &Path) -> Option<Self> {
        let p = Self::path(profile);
        [p.clone(), p.with_extension("json.bak"), p.with_extension("json.tmp")]
            .iter()
            .find_map(|f| std::fs::read(f).ok().and_then(|b| serde_json::from_slice::<Self>(&b).ok()))
    }
    /// Guardado a prueba de cortes: se escribe entero en `.tmp` y se lleva al disco (`sync_all`), la sesión anterior
    /// pasa a `.bak` y el `.tmp` ocupa su lugar (renombrar es atómico en NTFS). Siempre queda una copia válida.
    #[allow(dead_code)] // La aplicación guarda con `contexts/` (misma forma con más campos); lo usan las pruebas.
    pub fn save(&self, profile: &Path) {
        let Ok(bytes) = serde_json::to_vec_pretty(self) else { return };
        Self::save_bytes(profile, &bytes);
    }
    /// Escribe `bytes` como `session.json` con el mismo método a prueba de cortes (lo usa `contexts/` para la sesión
    /// con contextos, que es la misma estructura con más campos).
    /// `false` = no se pudo escribir (la sesión anterior sigue en su sitio).
    pub fn save_bytes(profile: &Path, bytes: &[u8]) -> bool {
        use std::io::Write;
        let p = Self::path(profile);
        let tmp = p.with_extension("json.tmp");
        let written = std::fs::File::create(&tmp).and_then(|mut f| {
            f.write_all(bytes)?;
            f.sync_all()
        });
        if written.is_err() {
            return false;
        }
        if p.is_file() {
            let _ = std::fs::rename(&p, p.with_extension("json.bak"));
        }
        std::fs::rename(&tmp, &p).is_ok()
    }
}

/// Los ajustes viven en `settings::model` (modelo completo de Ajustes); se reexportan aquí por compatibilidad.
pub use crate::settings::model::Settings;
