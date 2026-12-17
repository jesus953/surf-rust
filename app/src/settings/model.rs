//! Modelo de ajustes. Se guarda en `<perfil>/settings.json`.
//!
//! Dos bloques, con los mismos nombres y valores por defecto que Surf para que importar sea copiar campo a campo:
//! - la raíz = `surf-fixes-ui.json` del parche de la comunidad (`theme_preset`, `collapsible_topbar`, `youtube_clean`,
//!   `youtube_norecs`, `custom_css`, `language`, `tab_saver_minutes`) + lo propio de esta app (`dark`, contexto);
//! - `settings` = el objeto `settings` del `user.json` de Surf (spec/20 §G).
//!
//! Correspondencias que no son 1:1 (para la importación):
//! - `user.json → settings.app_style` («light»/«dark») ↔ `dark` (raíz). No se duplica en `settings`.
//! - Claves de API: Surf las guarda en `settings.model_settings[].custom_key`; con el parche 30 hay una por
//!   proveedor. Aquí: `provider_keys["open-ai" | "anthropic" | "google"]` y, para los modelos personalizados,
//!   `settings.model_settings[].custom_key`. Todas cifradas con DPAPI (`secret::Secret`).
//!
//! Todo lleva `#[serde(default)]` y los campos desconocidos se conservan (`extra`), así un `settings.json` antiguo
//! (solo los cinco primeros campos) o uno de una versión más nueva se leen sin perder nada.
use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::colors::Preset;
use crate::i18n::Lang;
use crate::secret::Secret;

/// Valores válidos de «Ahorro de memoria» (minutos; 0 = nunca), como el parche 42.
pub const TAB_SAVER_CHOICES: [u32; 6] = [0, 1, 5, 15, 30, 60];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    // ── Lo que ya usaba la app ──
    pub theme_preset: Preset,
    /// Modo oscuro (`user.json → settings.app_style == "dark"`).
    pub dark: bool,
    pub collapsible_topbar: bool,
    pub context_name: String,
    pub context_emoji: String,
    // ── `surf-fixes-ui.json` ──
    pub youtube_clean: bool,
    pub youtube_norecs: bool,
    /// CSS del tema «Personalizado» (máx. 256 KiB, como el parche).
    pub custom_css: String,
    pub language: Lang,
    /// «Ahorro de memoria»: minutos sin usar para descargar una pestaña (0 = nunca). Ver `TAB_SAVER_CHOICES`.
    pub tab_saver_minutes: u32,
    /// «Pila de Mis cosas transparente»: al pasar el ratón por la pila del pie de la barra lateral, las tarjetas se
    /// vuelven transparentes en vez de abrirse en rejilla como en Surf (opción propia; apagado = como Surf).
    pub stack_fade: bool,
    /// «Botonera completa de Visión (como Surf)»: tras elegir un área, la botonera de Surf (Guardar / Copiar / Prompts
    /// y el campo para preguntar con la captura) y el área se puede mover y redimensionar. Apagado = «Cancelar /
    /// Copiar / Usar en el chat» con el área fija.
    pub vision_toolbox: bool,
    /// «Icono de Visión animado»: la carita de la píldora de Visión parpadea como en Surf (`face.animated`).
    pub vision_icon_anim: bool,
    // ── Claves de los proveedores integrados (parche 30: una por proveedor) ──
    pub provider_keys: BTreeMap<String, Secret>,
    // ── `user.json → settings` ──
    pub settings: UserSettings,
    /// Campos que esta versión no conoce: se guardan tal cual.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme_preset: Preset::Default,
            dark: false,
            collapsible_topbar: false,
            context_name: "Inicio".into(),
            context_emoji: "🏠".into(),
            youtube_clean: true,
            youtube_norecs: false,
            custom_css: String::new(),
            language: Lang::Es,
            tab_saver_minutes: 1,
            stack_fade: false,
            vision_toolbox: true,
            vision_icon_anim: true,
            provider_keys: BTreeMap::new(),
            settings: UserSettings::default(),
            extra: BTreeMap::new(),
        }
    }
}

/// El objeto `settings` de `user.json` (Surf 0.5.18). Nombres y valores por defecto de Surf (spec/20 §G).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct UserSettings {
    pub search_engine: String,
    pub embedding_model: String,
    /// «horizontal» | «vertical».
    pub tabs_orientation: String,
    pub tab_bar_visible: bool,
    /// «Iconos giratorios».
    pub turntable_favicons: bool,
    /// «Imagen en imagen automática».
    pub auto_toggle_pip: bool,
    #[serde(rename = "historySwipeGesture")]
    pub history_swipe_gesture: bool,
    /// «Guardar descargas en la carpeta de descargas del sistema».
    pub save_to_user_downloads: bool,
    /// «Limpieza automática de nombres de archivo».
    pub cleanup_filenames: bool,
    /// «Guardar en el contexto activo».
    pub save_to_active_context: bool,
    #[serde(rename = "adblockerEnabled")]
    pub adblocker_enabled: bool,
    pub use_semantic_search: bool,
    /// Id del modelo elegido (catálogo del crate `ai` o `model_settings[].id`).
    pub selected_model: String,
    /// Modelos personalizados (y, en Surf, claves por modelo).
    pub model_settings: Vec<ModelSetting>,
    pub personas: Vec<serde_json::Value>,
    /// «Generar prompts de chat automáticamente».
    pub automatic_chat_prompt_generation: bool,
    /// «Etiquetar imágenes con IA automáticamente».
    pub vision_image_tagging: bool,
    pub always_include_screenshot_in_chat: bool,
    /// «Prompts personalizados».
    pub enable_custom_prompts: bool,
    pub annotations_sidebar: bool,
    pub show_resource_contexts: bool,
    pub homescreen_link_cmdt: bool,
    pub live_spaces: bool,
    /// «Barra lateral de notas».
    pub experimental_notes_chat_sidebar: bool,
    /// «Campo de chat en la barra lateral (experimental)».
    pub experimental_notes_chat_input: bool,
    pub experimental_chat_web_search: bool,
    pub experimental_note_inline_rewrite: bool,
    pub auto_note_similarity_search: bool,
    /// «Preparar el contexto de la pestaña solo al preguntar» (parche del usuario).
    pub lazy_tab_context: bool,
    pub onboarding: Onboarding,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            search_engine: "google".into(),
            embedding_model: "english_small".into(),
            tabs_orientation: "vertical".into(),
            tab_bar_visible: true,
            turntable_favicons: true,
            auto_toggle_pip: false,
            history_swipe_gesture: false,
            save_to_user_downloads: true,
            cleanup_filenames: false,
            save_to_active_context: true,
            adblocker_enabled: true,
            use_semantic_search: false,
            selected_model: "gpt-4.1".into(),
            model_settings: Vec::new(),
            personas: Vec::new(),
            automatic_chat_prompt_generation: true,
            vision_image_tagging: false,
            always_include_screenshot_in_chat: false,
            enable_custom_prompts: true,
            annotations_sidebar: false,
            show_resource_contexts: true,
            homescreen_link_cmdt: false,
            live_spaces: false,
            experimental_notes_chat_sidebar: true,
            experimental_notes_chat_input: false,
            experimental_chat_web_search: true,
            experimental_note_inline_rewrite: false,
            auto_note_similarity_search: false,
            lazy_tab_context: true,
            onboarding: Onboarding::default(),
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Onboarding {
    pub completed_welcome: bool,
    pub completed_welcome_v2: bool,
    pub completed_chat: bool,
    pub completed_stuff: bool,
}

/// Modelo personalizado de Surf (`model_settings[]`): endpoint compatible con OpenAI.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ModelSetting {
    pub id: String,
    pub label: String,
    /// «custom» para los personalizados; «open-ai» | «anthropic» | «google» para entradas de Surf con clave propia.
    pub provider: String,
    pub provider_url: String,
    pub custom_key: Secret,
    pub custom_model_name: String,
    pub max_tokens: u32,
    pub vision: bool,
    pub supports_json_format: bool,
    pub skip_append_open_ai_suffix: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Default for ModelSetting {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            provider: "custom".into(),
            provider_url: String::new(),
            custom_key: Secret::default(),
            custom_model_name: String::new(),
            max_tokens: 128_000,
            vision: false,
            supports_json_format: false,
            skip_append_open_ai_suffix: false,
            extra: BTreeMap::new(),
        }
    }
}

/// Buscadores de Surf (spec/20 §D): clave, nombre del desplegable, URL (+ sufijo).
/// El desplegable de Ajustes enseña solo los 6 primeros + «Navegar por mí» (como Surf); el resto se alcanza con
/// los atajos de la barra de comandos.
pub const SEARCH_ENGINES: &[(&str, &str, &str, &str)] = &[
    ("google", "Google", "https://google.com/search?q=", ""),
    ("duckduckgo", "Duckduckgo", "https://duckduckgo.com/?q=", ""),
    ("ecosia", "Ecosia", "https://www.ecosia.org/search?method=index&q=", ""),
    ("brave", "Brave", "https://search.brave.com/search?source=web&q=", ""),
    ("perplexity", "Perplexity", "https://www.perplexity.ai/?q=", ""),
    ("kagi", "Kagi", "https://kagi.com/search?q=", ""),
    ("bing", "Bing", "https://www.bing.com/search?q=", ""),
    ("copilot", "Copilot", "https://www.bing.com/search?q=", "&qs=SYC&showconv=1&sendquery=1&FORM=ASCHT2&sp=2&lq=0"),
    ("wolframalpha", "Wolframalpha", "https://www.wolframalpha.com/input?i=", ""),
    ("twitter", "Twitter", "https://twitter.com/search?q=", "&src=typed_query"),
    ("reddit", "Reddit", "https://www.reddit.com/search/?q=", ""),
    ("unsplash", "Unsplash", "https://unsplash.com/s/photos/", ""),
    ("pinterest", "Pinterest", "https://www.pinterest.com/search/pins/?q=", "&rs=typed"),
    ("youtube", "Youtube", "https://www.youtube.com/results?search_query=", ""),
    ("gmail", "Gmail", "https://mail.google.com/mail/u/0/#search/", ""),
];
/// Buscador del parche 80 («Navegar por mí ✨ (IA)»).
pub const BROWSE_FOR_ME: &str = "surf-browse";
/// Los que salen en el desplegable de Ajustes, en su orden.
pub const SEARCH_ENGINES_MENU: [&str; 7] = ["google", "duckduckgo", "ecosia", "brave", "perplexity", "kagi", BROWSE_FOR_ME];

pub fn search_engine_label(key: &str) -> &'static str {
    if key == BROWSE_FOR_ME {
        return crate::i18n::t("general.search.browse_for_me");
    }
    SEARCH_ENGINES.iter().find(|e| e.0 == key).map(|e| e.1).unwrap_or("Google")
}

/// Qué ha cambiado entre dos versiones de los ajustes (para aplicarlo en vivo).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Changes {
    /// Tema, modo oscuro o CSS personalizado → recalcular `Tokens`.
    pub theme: bool,
    pub language: bool,
    pub topbar: bool,
    pub search_engine: bool,
    pub youtube: bool,
    pub tab_saver: bool,
    pub ai: bool,
    /// Cualquier otra cosa (solo hay que guardar).
    pub other: bool,
}

impl Changes {
    pub fn any(&self) -> bool {
        *self != Changes::default()
    }
}

#[allow(dead_code)] // Accesores para piezas que aún no existen (ver ENTREGA.md).
impl Settings {
    /// Lee `settings.json`; si falta o está roto (corte de luz, edición a mano), usa la copia anterior (`.bak`) o el
    /// temporal. Un `settings.json` ilegible no se pisa: se aparta como `settings.json.corrupt` (lleva las claves
    /// cifradas y los ajustes del usuario; el siguiente guardado escribiría los valores por defecto encima).
    pub fn load(profile: &Path) -> Self {
        let p = profile.join("settings.json");
        let read = |f: &Path| std::fs::read(f).ok().and_then(|b| serde_json::from_slice::<Self>(&b).ok());
        let mut s = match read(&p) {
            Some(s) => s,
            None => {
                if p.is_file() {
                    let mut aside = profile.join("settings.json.corrupt");
                    if aside.exists() {
                        aside = profile.join(format!("settings.json.corrupt-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)));
                    }
                    let _ = std::fs::rename(&p, &aside);
                }
                read(&profile.join("settings.json.bak")).or_else(|| read(&profile.join("settings.json.tmp"))).unwrap_or_default()
            }
        };
        s.sanitize();
        s
    }

    /// Guardado a prueba de cortes (como `session.json`): se escribe entero en `.tmp` y se lleva al disco, el anterior
    /// pasa a `.bak` y el `.tmp` ocupa su lugar. Siempre queda una copia válida.
    pub fn save(&self, profile: &Path) {
        use std::io::Write;
        let p = profile.join("settings.json");
        let tmp = profile.join("settings.json.tmp");
        let Ok(bytes) = serde_json::to_vec_pretty(self) else { return };
        let written = std::fs::File::create(&tmp).and_then(|mut f| {
            f.write_all(&bytes)?;
            f.sync_all()
        });
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        if p.is_file() {
            let _ = std::fs::rename(&p, profile.join("settings.json.bak"));
        }
        if std::fs::rename(&tmp, &p).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Mismos límites que el parche 30 (`sanitize`).
    pub fn sanitize(&mut self) {
        if !TAB_SAVER_CHOICES.contains(&self.tab_saver_minutes) {
            self.tab_saver_minutes = 1;
        }
        if self.custom_css.len() > 256 * 1024 {
            let mut end = 256 * 1024;
            while !self.custom_css.is_char_boundary(end) {
                end -= 1;
            }
            self.custom_css.truncate(end);
        }
        let s = &mut self.settings;
        if s.tabs_orientation != "horizontal" && s.tabs_orientation != "vertical" {
            s.tabs_orientation = "vertical".into();
        }
        if s.search_engine != BROWSE_FOR_ME && !SEARCH_ENGINES.iter().any(|e| e.0 == s.search_engine) {
            s.search_engine = "google".into();
        }
    }

    pub fn diff(&self, new: &Settings) -> Changes {
        let (a, b) = (&self.settings, &new.settings);
        let mut c = Changes {
            theme: self.theme_preset != new.theme_preset || self.dark != new.dark || (new.theme_preset == Preset::Custom && self.custom_css != new.custom_css),
            language: self.language != new.language,
            topbar: self.collapsible_topbar != new.collapsible_topbar,
            search_engine: a.search_engine != b.search_engine,
            youtube: self.youtube_clean != new.youtube_clean || self.youtube_norecs != new.youtube_norecs,
            tab_saver: self.tab_saver_minutes != new.tab_saver_minutes,
            ai: self.provider_keys != new.provider_keys || a.selected_model != b.selected_model || a.model_settings != b.model_settings,
            other: false,
        };
        if !c.any() && self != new {
            c.other = true;
        }
        c
    }

    /// Colores de la interfaz para estos ajustes (tema + modo + CSS personalizado).
    pub fn tokens(&self, scheme: crate::colors::Scheme) -> crate::colors::Tokens {
        let mut t = crate::colors::Tokens::new(self.theme_preset, self.dark, scheme);
        if self.theme_preset == Preset::Custom && !self.custom_css.is_empty() {
            t.apply_custom_css(&self.custom_css);
        }
        t
    }

    // ── Accesores para funciones que todavía no existen en la app (los valores se guardan y se ven en Ajustes) ──

    /// URL de búsqueda de `query` (sin codificar) con el buscador elegido. «Navegar por mí» (necesita la IA del
    /// parche 80) cae en Google mientras no exista.
    pub fn search_url(&self, query: &str) -> String {
        let key = self.settings.search_engine.as_str();
        let (_, _, base, suffix) = SEARCH_ENGINES.iter().find(|e| e.0 == key).copied().unwrap_or(SEARCH_ENGINES[0]);
        format!("{base}{}{suffix}", encode_query(query))
    }
    /// «Ahorro de memoria»: `None` = nunca.
    pub fn tab_saver(&self) -> Option<std::time::Duration> {
        (self.tab_saver_minutes > 0).then(|| std::time::Duration::from_secs(self.tab_saver_minutes as u64 * 60))
    }
    pub fn vertical_tabs(&self) -> bool {
        self.settings.tabs_orientation != "horizontal"
    }
    pub fn turntable_favicons(&self) -> bool {
        self.settings.turntable_favicons
    }
    pub fn youtube_clean(&self) -> bool {
        self.youtube_clean
    }
    pub fn youtube_no_recommendations(&self) -> bool {
        self.youtube_norecs
    }
    pub fn auto_picture_in_picture(&self) -> bool {
        self.settings.auto_toggle_pip
    }
    pub fn save_downloads_to_system_folder(&self) -> bool {
        self.settings.save_to_user_downloads
    }
    pub fn cleanup_filenames(&self) -> bool {
        self.settings.cleanup_filenames
    }
    pub fn save_to_active_context(&self) -> bool {
        self.settings.save_to_active_context
    }
    pub fn notes_sidebar(&self) -> bool {
        self.settings.experimental_notes_chat_sidebar
    }
    pub fn notes_chat_input(&self) -> bool {
        self.settings.experimental_notes_chat_input
    }
    pub fn custom_prompts(&self) -> bool {
        self.settings.enable_custom_prompts
    }
    pub fn auto_chat_prompts(&self) -> bool {
        self.settings.automatic_chat_prompt_generation
    }
    pub fn lazy_tab_context(&self) -> bool {
        self.settings.lazy_tab_context
    }
    pub fn vision_image_tagging(&self) -> bool {
        self.settings.vision_image_tagging
    }
    pub fn selected_model(&self) -> &str {
        &self.settings.selected_model
    }
}

/// `encodeURIComponent` (lo que usa Surf para la consulta).
pub fn encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_settings_file_is_kept_aside_and_backup_used() {
        let dir = std::env::temp_dir().join(format!("surf-settings-cut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Dos guardados: el segundo deja el primero en `.bak`.
        let mut s = Settings { theme_preset: Preset::Glass, ..Default::default() };
        s.save(&dir);
        s.collapsible_topbar = true;
        s.save(&dir);
        assert!(dir.join("settings.json.bak").is_file());
        // Corte a mitad de escritura: el archivo queda a medias.
        let full = std::fs::read(dir.join("settings.json")).unwrap();
        std::fs::write(dir.join("settings.json"), &full[..full.len() / 2]).unwrap();
        let back = Settings::load(&dir);
        assert_eq!(back.theme_preset, Preset::Glass, "se usa la copia anterior, no los valores por defecto");
        assert!(dir.join("settings.json.corrupt").is_file(), "el roto se aparta, no se pisa");
        assert!(!dir.join("settings.json").exists());
        // Sin copia anterior: valores por defecto y el roto también se aparta.
        std::fs::remove_file(dir.join("settings.json.bak")).unwrap();
        std::fs::write(dir.join("settings.json"), b"{\"theme_pre").unwrap();
        assert_eq!(Settings::load(&dir), Settings::load(&dir.join("no-existe")));
        assert!(std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("settings.json.corrupt")).count() == 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_file_still_loads_and_keeps_unknown_fields() {
        let old = r#"{"theme_preset":"glass","dark":false,"collapsible_topbar":true,"context_name":"GN","context_emoji":"x","futuro":42}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(s.theme_preset, Preset::Glass);
        assert!(s.collapsible_topbar);
        assert_eq!(s.settings.search_engine, "google");
        assert_eq!(s.tab_saver_minutes, 1);
        let back = serde_json::to_string(&s).unwrap();
        assert!(back.contains("\"futuro\":42"));
    }

    #[test]
    fn surf_names_round_trip() {
        let j = r#"{"settings":{"search_engine":"kagi","historySwipeGesture":true,"adblockerEnabled":false,"teletype":1,
            "model_settings":[{"id":"m1","label":"Mi modelo","provider":"custom","provider_url":"http://x","custom_key":"sk-falsa-123","max_tokens":8000}]}}"#;
        let s: Settings = serde_json::from_str(j).unwrap();
        assert_eq!(s.settings.search_engine, "kagi");
        assert!(s.settings.history_swipe_gesture && !s.settings.adblocker_enabled);
        assert_eq!(s.settings.model_settings[0].custom_key.expose(), "sk-falsa-123");
        let out = serde_json::to_string(&s).unwrap();
        assert!(out.contains("\"teletype\":1") && out.contains("historySwipeGesture"));
        // La clave nunca sale en claro.
        assert!(!out.contains("sk-falsa-123"));
        let again: Settings = serde_json::from_str(&out).unwrap();
        assert_eq!(again.settings.model_settings[0].custom_key.expose(), "sk-falsa-123");
    }

    #[test]
    fn save_and_reload_same_values() {
        let dir = std::env::temp_dir().join(format!("surf-rs-settings-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Settings::default();
        s.theme_preset = Preset::Nothing;
        s.dark = true;
        s.collapsible_topbar = true;
        s.language = Lang::En;
        s.tab_saver_minutes = 15;
        s.custom_css = ".editor { --background: #000; }".into();
        s.provider_keys.insert("anthropic".into(), Secret::new("clave-falsa-de-prueba-1234"));
        s.settings.search_engine = "kagi".into();
        s.settings.tabs_orientation = "horizontal".into();
        s.settings.auto_toggle_pip = true;
        s.settings.selected_model = "claude-haiku-5-5".into();
        s.settings.model_settings.push(ModelSetting { id: "custom-1".into(), label: "Local".into(), provider_url: "http://127.0.0.1:1/v1".into(), custom_key: Secret::new("otra-falsa"), ..Default::default() });
        s.save(&dir);
        let raw = std::fs::read_to_string(dir.join("settings.json")).unwrap();
        assert!(!raw.contains("clave-falsa") && !raw.contains("otra-falsa"), "las claves no se guardan en claro");
        let back = Settings::load(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(back, s);
    }

    #[test]
    fn search_urls() {
        let mut s = Settings::default();
        assert_eq!(s.search_url("a b"), "https://google.com/search?q=a%20b");
        s.settings.search_engine = "copilot".into();
        assert!(s.search_url("x").ends_with("&lq=0"));
        s.settings.search_engine = BROWSE_FOR_ME.into();
        assert!(s.search_url("x").starts_with("https://google.com"));
    }

    #[test]
    fn diff_flags() {
        let a = Settings::default();
        let mut b = a.clone();
        b.dark = true;
        assert!(a.diff(&b).theme);
        let mut c = a.clone();
        c.settings.cleanup_filenames = true;
        let d = a.diff(&c);
        assert!(d.other && !d.theme);
        let mut e = a.clone();
        e.tab_saver_minutes = 7;
        e.sanitize();
        assert_eq!(e.tab_saver_minutes, 1);
    }
}
