//! Textos de la interfaz en español e inglés. `t("clave")` devuelve el texto en el idioma activo
//! (`Settings::language`, que se cambia en Ajustes → General → «Idioma / Language»).
//! Los textos en español son los que muestra Surf con nuestra traducción (`surf-i18n.js`); los ingleses, los originales.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Es,
    En,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Fija el idioma activo de toda la aplicación (llamar al arrancar y cuando cambie el ajuste).
pub fn set_lang(l: Lang) {
    CURRENT.store(l as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    if CURRENT.load(Ordering::Relaxed) == 1 {
        Lang::En
    } else {
        Lang::Es
    }
}

fn table() -> &'static HashMap<&'static str, (&'static str, &'static str)> {
    static MAP: OnceLock<HashMap<&'static str, (&'static str, &'static str)>> = OnceLock::new();
    MAP.get_or_init(|| TABLE.iter().map(|(k, es, en)| (*k, (*es, *en))).collect())
}

/// Texto de `key` en el idioma `l`. Si la clave no existe devuelve la propia clave (así se ve el fallo en pantalla).
pub fn tl(l: Lang, key: &'static str) -> &'static str {
    match table().get(key) {
        Some((es, en)) => match l {
            Lang::Es => es,
            Lang::En => en,
        },
        None => key,
    }
}

/// Texto de `key` en el idioma activo.
pub fn t(key: &'static str) -> &'static str {
    tl(lang(), key)
}

/// Texto de Surf escrito en español (p. ej. `tr("Nueva pestaña")`) en el idioma activo. En inglés devuelve el
/// original de Surf, sacado de la tabla del parche 60 de la comunidad (`assets/i18n/en-es.json`, inglés → español).
/// Sin traducción conocida devuelve el propio texto. Pensado para que las demás piezas traduzcan sin inventar claves.
pub fn tr(es: &'static str) -> &'static str {
    if lang() == Lang::Es {
        return es;
    }
    back().get(es).copied().unwrap_or(es)
}

/// Al revés que `tr`: un texto que Surf dejaba en inglés también en su versión española (Mis cosas, buscadores, ayudas,
/// frases de espera…). En español devuelve su traducción: la versión española lo traduce todo.
pub fn en(en: &'static str) -> &'static str {
    if lang() != Lang::Es {
        return en;
    }
    static EXTRA: [(&str, &str); 10] = [
        ("Search...", "Buscar..."),
        ("Ask me anything…", "Pregúntame lo que quieras…"),
        ("Found 1 result", "1 resultado encontrado"),
        ("results found", "resultados encontrados"),
        ("Web Search", "Búsqueda web"),
        ("Your browsing history across all contexts", "Tu historial de navegación de todos los contextos"),
        ("Toggle Sidebar (⌘ + Shift + B)", "Mostrar u ocultar la barra lateral (⌘ + Shift + B)"),
        ("Go back (⌘ + ←)", "Atrás (⌘ + ←)"),
        ("Go forward (⌘ + →)", "Adelante (⌘ + →)"),
        ("Reload Page (⌘ + R)", "Recargar página (⌘ + R)"),
    ];
    if let Some((_, es)) = EXTRA.iter().find(|(k, _)| *k == en) {
        return es;
    }
    static MAP: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        let src: HashMap<String, String> = serde_json::from_str(include_str!("../assets/i18n/en-es.json")).unwrap_or_default();
        src.into_iter().map(|(k, v)| (k, &*Box::leak(v.into_boxed_str()))).collect()
    })
    .get(en)
    .copied()
    .unwrap_or(en)
}

#[allow(dead_code)]
/// Igual que `tr`, para textos que no son `'static` (devuelve una copia).
pub fn tr_owned(es: &str) -> String {
    if lang() == Lang::Es {
        return es.to_owned();
    }
    back().get(es).map(|s| (*s).to_owned()).unwrap_or_else(|| es.to_owned())
}

/// Español → inglés (se construye una vez; los textos quedan en memoria toda la vida del proceso).
fn back() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        let src: HashMap<String, String> = serde_json::from_str(include_str!("../assets/i18n/en-es.json")).unwrap_or_default();
        let mut m = HashMap::with_capacity(src.len());
        for (en, es) in src {
            let es: &'static str = Box::leak(es.into_boxed_str());
            let en: &'static str = Box::leak(en.into_boxed_str());
            // Si varios originales comparten traducción, vale el primero que llega (todos sirven).
            m.entry(es).or_insert(en);
        }
        m
    })
}

/// (clave, español, inglés).
static TABLE: &[(&str, &str, &str)] = &[
    // ── Botonera (ventana principal) ──
    ("chrome.new_tab", "Nueva pestaña", "New Tab"),
    ("chrome.ask", "Preguntar", "Ask"),
    ("chrome.unpin", "Desanclar", "Unpin"),
    ("chrome.pin_tab", "Anclar pestaña", "Pin Tab"),
    ("chrome.close_tab", "Cerrar pestaña", "Close Tab"),
    ("chrome.settings", "Ajustes", "Settings"),
    ("cmdbar.placeholder", "Busca en la web, escribe una URL o haz una pregunta...", "Search the web, enter URL or ask a question..."),
    ("cmdbar.note", "Nota de Surf", "Surf Note"),
    ("cmdbar.search", "Buscar", "Search"),
    ("cmdbar.open_tabs", "Pestañas abiertas", "Open Tabs"),
    ("cmdbar.open", "Abrir", "Open"),
    ("find.placeholder", "Buscar en la página", "find in page"),
    ("desk.note", "Nota", "Note"),
    ("ctx.home", "Inicio", "Home"),
    ("popup.blocked", "Ventana emergente bloqueada", "Pop-up blocked"),
    ("page.local-link", "Una página web no puede abrir archivos de tu equipo", "A web page cannot open files on your computer"),
    ("session.unsaved", "No se puede guardar la sesión en el disco", "The session cannot be saved to disk"),
    ("cmdbar.ask", "Preguntar", "Ask"),
    // ── Ventana de Ajustes ──
    ("settings.title", "Configuración de Surf", "Surf Settings"),
    ("settings.tab.general", "General", "General"),
    ("settings.tab.ai", "IA", "AI"),
    ("settings.tab.appearance", "Apariencia", "Appearance"),
    ("settings.tab.advanced", "Avanzado", "Advanced"),
    ("settings.tab.extensions", "Extensiones", "Extensions"),
    // General
    ("general.check_updates", "Buscar actualizaciones", "Check for Updates"),
    ("general.changelog", "Novedades", "Changelog"),
    ("general.shortcuts", "Atajos de teclado", "Keyboard Shortcuts"),
    ("general.language", "Idioma / Language", "Idioma / Language"),
    ("general.language.hint", "El idioma se aplica al momento en todas las ventanas.", "The language is applied right away in every window."),
    ("general.search_engine", "Buscador predeterminado", "Default Search Engine"),
    ("general.search.browse_for_me", "Navegar por mí ✨ (IA)", "Browse for me ✨ (AI)"),
    ("general.invite", "Invitar a amigos", "Invite Friends"),
    ("general.invite_link", "Crear enlace de invitación", "Create Invite Link"),
    ("general.licenses", "Licencias de código abierto", "Open Source Licenses"),
    ("general.misc", "Varios", "Miscellaneous"),
    ("general.up_to_date", "Estás usando la última versión.", "You are on the latest version."),
    ("general.not_available", "Aún no disponible en esta versión.", "Not available in this version yet."),
    ("general.misc.text", "Mientras Surf está en alfa, recogemos telemetría anónima sobre cómo lo usas para mejorar el producto.\nEn esta copia no se envía nada: no hay telemetría.", "While Surf is in alpha we collect some anonymized telemetry on how you use Surf, to improve the product.\nThis copy sends nothing: there is no telemetry."),
    ("general.licenses.text", "Surf en Rust usa, entre otros: egui y eframe (MIT/Apache-2.0), wgpu (MIT/Apache-2.0), wry (MIT/Apache-2.0), WebView2 (Microsoft), image (MIT/Apache-2.0), resvg (MPL-2.0), serde (MIT/Apache-2.0), color-thief (MIT), windows-rs (MIT/Apache-2.0), Inter (OFL-1.1), Gambarino (ITF FFL) e iconos Tabler (MIT).\nSurf es un proyecto de Deta GmbH; esta copia es una reimplementación independiente de su interfaz.", "Surf in Rust uses, among others: egui and eframe (MIT/Apache-2.0), wgpu (MIT/Apache-2.0), wry (MIT/Apache-2.0), WebView2 (Microsoft), image (MIT/Apache-2.0), resvg (MPL-2.0), serde (MIT/Apache-2.0), color-thief (MIT), windows-rs (MIT/Apache-2.0), Inter (OFL-1.1), Gambarino (ITF FFL) and Tabler icons (MIT).\nSurf is a project by Deta GmbH; this copy is an independent reimplementation of its interface."),
    // IA
    ("ai.selected_model", "Modelo de IA seleccionado", "Selected AI Model"),
    ("ai.p1", "Elige entre los modelos de IA integrados de OpenAI y Anthropic, o configura tu propio modelo personalizado abajo. El modelo seleccionado se usará en todas las funciones de Surf.", "Choose from built-in AI models by OpenAI and Anthropic, or configure your own custom model below. Your selected model will be used across all Surf features."),
    ("ai.p2", "Surf puede cambiar a modelos más eficientes del mismo proveedor para ciertas funciones.", "Surf may switch to more efficient models from the same provider for certain features."),
    ("ai.tip", "Consejo:", "Tip:"),
    ("ai.p3", " El modelo también se puede cambiar desde el chat lateral, la herramienta Visión y dentro de las notas.", " The model can also be changed from the chat sidebar, vision tool, and within notes."),
    ("ai.configure", "Configura tus modelos de IA", "Configure your AI Models"),
    ("ai.configure.p_a", "Configura los proveedores de IA integrados o añade tus propios modelos personalizados. Visita nuestro ", "Configure the built-in AI providers or add your own custom models. Visit our "),
    ("ai.manual", "manual", "manual"),
    ("ai.configure.p_b", " para más información e instrucciones para configurar tus propios modelos.", " for more information and setup instructions on how to configure your own models."),
    ("ai.builtin", "Configurar proveedor integrado", "Configure Built-In Provider"),
    ("ai.custom", "Configurar modelo personalizado", "Configure Custom Model"),
    ("ai.select_model", "Seleccionar modelo", "Select Model"),
    ("ai.select_to_configure", "Elige el modelo que quieres configurar", "Select model to configure"),
    ("ai.provider.custom", "Personalizado", "Custom"),
    ("ai.own_key_a", "Usa tu propia clave de API para ", "Set your own API key for "),
    ("ai.own_key_b", " para saltarte nuestros servicios y límites de cuota y que Surf hable con ", " to skip our services and quota limits and let Surf talk with "),
    ("ai.own_key_c", " directamente. Más detalles en el ", "'s API directly. More details in the "),
    ("ai.key", "Clave de API del proveedor", "Provider API Key"),
    ("ai.key.optional", "Clave de API del proveedor (opcional)", "Provider API Key (optional)"),
    ("ai.key.placeholder", "tu clave de API", "your API key"),
    ("ai.key.optional.placeholder", "clave de API opcional", "optional API key"),
    ("ai.key.info", "Indica tu propia clave de API para usarla con el proveedor integrado", "Specify your own API key to use with the built-in provider"),
    ("ai.key.custom.info", "Clave de API para la API compatible con OpenAI del proveedor", "API key for the provider's Open AI compatible API"),
    ("ai.key.saved", "Clave guardada (cifrada en este equipo)", "Key saved (encrypted on this PC)"),
    ("ai.custom.p_a", "Aquí puedes configurar tu propio modelo y proveedor. Consulta el ", "Here you can configure your own custom model and provider. Check out the "),
    ("ai.custom.p_b", " para más detalles sobre cómo configurarlo.", " for more details on how to configure it."),
    ("ai.custom.name", "Nombre", "Name"),
    ("ai.custom.name.placeholder", "Mi modelo personalizado", "My Custom Model"),
    ("ai.custom.name.info", "Ponle un nombre a tu modelo personalizado para identificarlo en la interfaz de Surf", "Give your custom model a name so you can identify it within Surf's UI"),
    ("ai.custom.endpoint", "Endpoint de API del proveedor", "Provider API Endpoint"),
    ("ai.custom.endpoint.info", "URL completa del endpoint de API compatible con OpenAI del proveedor", "Full URL of the model provider's OpenAI compatible API endpoint"),
    ("ai.custom.model_id", "ID del modelo del proveedor", "Provider Model ID"),
    ("ai.custom.model_id.info", "El ID del modelo en la API del proveedor", "The ID of the model from the provider's API"),
    ("ai.custom.context", "Tamaño de contexto (tokens)", "Context Size (tokens)"),
    ("ai.custom.context.info", "Número máximo de tokens que admite el modelo en la ventana de contexto", "Maximum number of tokens the model supports in the context window"),
    ("ai.custom.vision", "Admite visión", "Supports Vision"),
    ("ai.custom.vision.info", "¿El modelo admite funciones de visión como el etiquetado de imágenes?", "Does the model support vision features like image tagging"),
    ("ai.custom.json", "Admite formato JSON", "Supports JSON Format"),
    ("ai.custom.json.info", "¿El modelo admite salida en formato JSON?", "Does the model support outputing in JSON format"),
    ("ai.custom.delete", "Borrar", "Delete"),
    ("ai.custom.new", "Proveedor personalizado", "Custom Provider"),
    ("ai.hint.a", "Modelos nuevos incluidos: Claude Opus 5.5, Fable 5.1, Sonnet 5.5 y Haiku 5.5; GPT-6 Astra, GPT-6.1 Sol, GPT-6 Luna, GPT-5.5 y GPT-5.4 nano (el más barato). Basta con poner la API key del proveedor una vez: se usa para todos sus modelos.", "New models included: Claude Opus 5.5, Fable 5.1, Sonnet 5.5 and Haiku 5.5; GPT-6 Astra, GPT-6.1 Sol, GPT-6 Luna, GPT-5.5 and GPT-5.4 nano (the cheapest). Enter the provider's API key once: it is used for all of its models."),
    ("ai.hint.b", "Para un modelo que salga en el futuro, añade un modelo personalizado (+) con el nombre exacto del modelo y este endpoint: ", "For a model released in the future, add a custom model (+) with the exact model name and this endpoint: "),
    ("ai.hint.c", " (Claude) o ", " (Claude) or "),
    ("ai.hint.d", " (OpenAI).", " (OpenAI)."),
    // Apariencia
    ("appearance.tabs.horizontal", "Pestañas horizontales", "Horizontal Tabs"),
    ("appearance.tabs.vertical", "Pestañas verticales", "Vertical Tabs"),
    ("appearance.light", "Claro", "Light"),
    ("appearance.dark", "Oscuro", "Dark"),
    ("appearance.turntable", "Iconos giratorios", "Turntable Favicons"),
    ("appearance.turntable.desc", "Los iconos de las pestañas girarán para indicar que se está reproduciendo contenido.", "Tabs will have their favicons spinning to indicate media playing."),
    ("appearance.topbar", "Barra superior colapsable", "Collapsible top bar"),
    ("appearance.topbar.desc", "Oculta la barra superior (menú, navegación y controles de ventana) para ganar espacio. Aparece al acercar el ratón al borde superior.", "Hides the top bar (menu, navigation and window controls) to save space. It appears when the mouse reaches the top edge."),
    ("appearance.yt_clean", "Sin Shorts ni jugables en YouTube", "No Shorts or Playables on YouTube"),
    ("appearance.yt_clean.desc", "Oculta los Shorts y los jugables (Playables) del inicio, búsquedas, barra lateral y pestañas de YouTube. Los enlaces a Shorts se abren como vídeo normal.", "Hides Shorts and Playables from YouTube's home, search, sidebar and tabs. Shorts links open as a normal video."),
    ("appearance.yt_norecs", "Sin recomendaciones en YouTube", "No recommendations on YouTube"),
    ("appearance.yt_norecs.desc", "Oculta el feed de recomendaciones del inicio, los vídeos relacionados al ver un vídeo y las sugerencias de la pantalla final. Suscripciones, búsquedas y canales siguen igual.", "Hides the home recommendations feed, the related videos while watching and the end screen suggestions. Subscriptions, search and channels stay the same."),
    ("appearance.stack_fade", "Pila de Mis cosas transparente", "Transparent My Stuff stack"),
    ("appearance.stack_fade.desc", "Al pasar el ratón por la pila de Mis cosas del pie de la barra lateral, las tarjetas se vuelven transparentes en vez de abrirse en rejilla.", "When hovering the My Stuff stack at the bottom of the sidebar, the cards turn transparent instead of spreading out into a grid."),
    ("appearance.theme", "Tema", "Theme"),
    ("appearance.theme.desc", "Ajustes de color para la interfaz y el editor de notas. «Personalizado» te deja escribir tu propio CSS.", "Color settings for the interface and the notes editor. \"Custom\" lets you write your own CSS."),
    ("theme.default", "Predeterminado", "Default"),
    ("theme.oled", "Oscuro OLED", "OLED dark"),
    ("theme.nothing", "Nothing", "Nothing"),
    ("theme.contrast", "Alto contraste", "High contrast"),
    ("theme.glass1", "Cristal 1 (oscuro)", "Glass 1 (dark)"),
    ("theme.glass", "Cristal 2 (tintado)", "Glass 2 (tinted)"),
    ("theme.custom", "Personalizado", "Custom"),
    ("appearance.css.placeholder", "/* Escribe aquí tu CSS. Ejemplo: */\n.editor { --background: #101014; --color-text: #e6e6e6; }\n#app-contents { --background-image: none !important; background: #1b1b1f !important; }", "/* Write your CSS here. Example: */\n.editor { --background: #101014; --color-text: #e6e6e6; }\n#app-contents { --background-image: none !important; background: #1b1b1f !important; }"),
    ("appearance.css.reset", "Restablecer", "Reset"),
    ("appearance.css.apply", "Aplicar", "Apply"),
    ("appearance.css.applied", "CSS aplicado", "CSS applied"),
    ("appearance.css.was_reset", "CSS restablecido", "CSS reset"),
    ("appearance.css.help", "En esta versión nativa el CSS se guarda tal cual, pero solo se aplican los colores: las variables del editor de notas (", "In this native version the CSS is stored as is, but only colours are applied: the notes editor variables ("),
    ("appearance.css.help_b", ") y el fondo de ", ") and the background of "),
    ("appearance.css.help_c", ". El resto de reglas se ignoran. Ctrl+Enter aplica.", ". Every other rule is ignored. Ctrl+Enter applies."),
    // Avanzado
    ("advanced.intro", "Algunas de estas funciones aún están en desarrollo y puede que no funcionen como se espera. Pruébalas y danos tu opinión. ", "Some of these features are still under development and may not work as expected. Try them out and let us know what you think. "),
    ("advanced.intro.link", "Más información en la documentación ↗", "More information in the docs ↗"),
    ("advanced.notes", "Notas de Surf", "Surf Notes"),
    ("advanced.notes.desc", "Accede desde tus notas de Surf a funciones de IA que entienden el contexto, como el autocompletado, la generación de citas y más. ", "Access context-aware Surf AI features like auto completion, citation generation, and more from within your Surf notes. "),
    ("advanced.more_info", "Más información", "More information"),
    ("advanced.notes_sidebar", "Barra lateral de notas", "Notes Sidebar"),
    ("advanced.notes_sidebar.desc", "Crea y consulta notas de Surf en la barra lateral, sustituyendo la antigua interfaz de chat.", "Create and view Surf notes in the sidebar replacing the old chat interface."),
    ("advanced.chat_input", "Campo de chat en la barra lateral (experimental)", "Sidebar Chat Input (experimental)"),
    ("advanced.chat_input.desc", "Muestra un campo de chat tradicional en la barra lateral de notas.", "Show a traditional chat input in the notes sidebar."),
    ("advanced.prompts", "Prompts personalizados", "Custom Prompts"),
    ("advanced.prompts.desc", "Guarda prompts personalizados en las notas para reutilizarlos rápidamente.", "Save custom prompts inside notes for quick re-use."),
    ("advanced.save_context", "Guardar en el contexto activo", "Save to Active Context"),
    ("advanced.save_context.desc", "Si está activado, al pulsar guardar en una pestaña o mensaje de chat, o al descargar algo, se guardará en el contexto activo en lugar de en la bandeja de entrada.", "If enabled clicking the save button on a tab or chat message or downloading something will save it to the currently active context instead of the inbox."),
    ("advanced.downloads", "Guardar descargas en la carpeta de descargas del sistema", "Save Downloads to System Downloads Folder"),
    ("advanced.downloads.desc", "Si está activado, se guardará una copia de lo que descargues con Surf en la carpeta de descargas del sistema, además de en Mis cosas.", "If enabled, a copy of the files you download with Surf will be saved to your system's default downloads folder in addition to your stuff in Surf."),
    ("advanced.pip", "Imagen en imagen automática", "Automatic Picture-in-Picture"),
    ("advanced.pip.desc", "Si cambias de pestaña mientras se reproduce un vídeo, seguirá reproduciéndose en una ventana flotante.", "Switching away from the active tab while a video is playing, it will continue playing the video inside a floating window."),
    ("advanced.cleanup", "Limpieza automática de nombres de archivo", "Automatic Filename Cleanup"),
    ("advanced.cleanup.desc", "Limpia automáticamente los nombres de archivo al guardar recursos.", "Automatically clean up filenames when saving resources."),
    ("advanced.auto_prompts", "Generar prompts de chat automáticamente", "Auto Generate Chat Prompts"),
    ("advanced.auto_prompts.desc", "Deja que Surf genere prompts de chat a partir del contenido y los metadatos de la página. Se mostrarán directamente en el chat lateral.", "Let Surf generate chat prompts for you based on the page content and metadata. The prompts will be shown directly in the chat sidebar."),
    ("advanced.lazy", "Preparar el contexto de la pestaña solo al preguntar", "Prepare tab context only when asking"),
    ("advanced.lazy.desc", "No procesa la pestaña activa para la IA en cada cambio de pestaña ni al abrir una nota; solo cuando envías un mensaje. Ahorra CPU y memoria.", "Don't process the active tab for AI context on every tab switch or when opening a note; only when you send a message. Saves CPU and memory."),
    ("advanced.saver", "Ahorro de memoria", "Memory saver"),
    ("advanced.saver.desc", "Descarga de la memoria las pestañas que no usas durante este tiempo; al volver a una, se recarga. Nunca la pestaña que estás viendo ni las que reproducen audio.", "Unloads from memory the tabs you don't use for this long; going back to one reloads it. Never the tab you are viewing or the ones playing audio."),
    ("saver.never", "Nunca", "Never"),
    ("saver.1", "1 minuto", "1 minute"),
    ("saver.5", "5 minutos", "5 minutes"),
    ("saver.15", "15 minutos", "15 minutes"),
    ("saver.30", "30 minutos", "30 minutes"),
    ("saver.60", "1 hora", "1 hour"),
    ("advanced.vision", "Etiquetar imágenes con IA automáticamente", "Auto Tag Images with AI"),
    ("advanced.vision.desc", "Usa la visión de la IA para detectar y etiquetar automáticamente el contenido de tus imágenes guardadas y organizarlas mejor.", "Use AI vision to automatically detect and tag the content of your saved images for better organization."),
    // Extensiones
    ("ext.intro", "Surf incluye compatibilidad experimental con extensiones, de momento limitada a los gestores de contraseñas más populares.", "Surf comes with experimental extension support, currently limited to most popular password managers."),
    ("ext.store", "Abrir Chrome Web Store", "Open Chrome Web Store"),
    ("ext.installed", "Extensiones instaladas", "Installed Extensions"),
    ("ext.none", "Todavía no tienes extensiones.", "You don't have any extensions yet."),
    ("ext.none.desc", "Instala tu gestor de contraseñas favorito desde la Chrome Web Store.", "Install your favorite password manager from the Chrome Web Store."),
    ("ext.version", "Versión: ", "Version: "),
    ("ext.uninstall", "Desinstalar", "Uninstall"),
    ("ext.options", "Opciones", "Options"),
    ("ext.disabled", "desactivada", "disabled"),
    ("ext.uninstall.title", "Desinstalar extensión", "Uninstall Extension"),
    ("ext.uninstall.q_a", "¿Seguro que quieres desinstalar \"", "Are you sure you want to uninstall \""),
    ("ext.uninstall.q_b", "\"?", "\"?"),
    ("ext.uninstalled", "Extensión desinstalada.", "Extension uninstalled."),
    ("ext.uninstall_failed", "No se pudo desinstalar la extensión.", "Could not uninstall the extension."),
    ("dialog.cancel", "Cancelar", "Cancel"),
    ("page.dialog.says", "dice", "says"),
    ("page.dialog.this", "Esta página dice", "This page says"),
    ("page.dialog.ok", "Aceptar", "OK"),
    ("page.dialog.leave_title", "¿Salir de esta página?", "Leave this page?"),
    ("page.dialog.leave_text", "Es posible que no se guarden los cambios que hayas hecho.", "Changes you made may not be saved."),
    ("page.dialog.leave", "Salir", "Leave"),
    ("note.now", "ahora", "now"),
    ("desk.untitled", "Sin título", "Untitled"),
    ("stuff.import_title", "Importar archivos a Mis cosas", "Import files to My Stuff"),
    ("stuff.imported_n", "archivos guardados en Mis cosas", "files saved to My Stuff"),
    ("fpip.here", "Este vídeo se está viendo en la ventana flotante", "This video is playing in the floating window"),
    ("fpip.back", "Traer el vídeo aquí", "Bring the video back"),
    // Visión (`chat/shot.rs`): píldora de instrucciones sobre la página.
    ("vision.instructions", "Haz clic y arrastra para usar Visión", "Click and drag to use Vision"),
    ("vision.save", "Guardar", "Save"),
    ("vision.copy", "Copiar", "Copy"),
    ("vision.prompts", "Prompts", "Prompts"),
    ("vision.add_prompt", "Añadir prompt", "Add Prompt"),
    ("vision.ask", "Pregúntame lo que quieras", "Ask me anything"),
    ("vision.send", "Enviar mensaje ⏎", "Send message ⏎"),
    ("vision.saved", "¡Captura guardada en el contexto!", "Screenshot saved to context!"),
    ("vision.save_failed", "No se ha podido guardar la captura", "Failed to save screenshot"),
    ("vision.copied", "¡Captura copiada al portapapeles!", "Screenshot copied to clipboard!"),
    ("vision.no_vision_a", "Visión no compatible con", "Vision not supported by"),
    ("vision.no_vision_b", "Cambia de modelo para usar esta captura en el chat.", "Switch models to use this screenshot in the chat."),
    ("vision.no_vision", "Visión no compatible", "Vision not supported"),
    ("vision.configure", "Configurar modelos", "Configure Models"),
    ("appearance.vision_toolbox", "Botonera completa de Visión (como Surf)", "Full Vision toolbar (like Surf)"),
    ("appearance.vision_toolbox.desc", "Tras elegir un área con Visión: Guardar, Copiar, Prompts y un campo para preguntar a la IA con la captura; el área se puede mover y redimensionar. Apagado: Cancelar / Copiar / Usar en el chat, con el área fija.", "After picking an area with Vision: Save, Copy, Prompts and a field to ask the AI about the screenshot; the area can be moved and resized. Off: Cancel / Copy / Use in chat, with a fixed area."),
    ("appearance.vision_icon", "Icono de Visión animado", "Animated Vision icon"),
    ("appearance.vision_icon.desc", "La carita de la píldora «Haz clic y arrastra para usar Visión» parpadea como en Surf. Apagado: icono quieto.", "The face in the «Click and drag to use Vision» pill blinks like in Surf. Off: still icon."),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_complete() {
        assert_eq!(table().len(), TABLE.len(), "hay claves repetidas");
        for (k, es, en) in TABLE {
            assert!(!es.is_empty() && !en.is_empty(), "texto vacío en {k}");
        }
    }

    #[test]
    fn surf_table_reverse() {
        assert_eq!(tl(Lang::En, "chrome.new_tab"), "New Tab");
        set_lang(Lang::En);
        assert_eq!(tr("Nueva pestaña"), "New Tab");
        assert_eq!(tr("Mover pestaña al contexto"), "Move Tab to Context");
        assert_eq!(tr("texto sin traducción"), "texto sin traducción");
        set_lang(Lang::Es);
        assert_eq!(tr("Nueva pestaña"), "Nueva pestaña");
    }
}
