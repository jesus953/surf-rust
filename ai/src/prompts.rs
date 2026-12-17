//! Los prompts literales de Surf 0.5.18 (en `assets/prompts/`, byte a byte, con sus `\r\n`) y los
//! constructores de mensajes para cada uso que tiene la aplicación.
//!
//! Los que vienen del backend nativo terminan en «…UTC is: », «(UTC): » o «date/time: »: el backend
//! les añade la fecha actual con el `Display` de `chrono` (ver [`crate::time::utc_display`]).

use serde_json::Value;

use crate::context::PackedContext;
use crate::time::{iso8601, utc_display, UtcTime};
use crate::types::{ImageData, Message, ResponseFormat};

/// Identificador de cada prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PromptId {
    GeneralChat,
    ContextChat,
    NoteChat,
    CreateApp,
    TitleGenerator,
    ChatModePrompts,
    ChatModeNote,
    PagePromptsGenerator,
    NotePromptsGenerator,
    Rewrite,
    WikipediaTitles,
    FilenameCleanup,
    HistorySearch,
    InlineSummarize,
    InlineExplain,
    InlineTranslate,
    InlineGrammar,
    InlineTransformUser,
    PageSummarize,
    PageToc,
    PageTranslate,
    TextSummarizer,
    ShouldNarrowSearch,
    NeedsSearchBoolean,
    SqlQueryGenerator,
}

macro_rules! prompt_table {
    ($($id:ident => $file:literal, $src:literal;)*) => {
        impl PromptId {
            pub const ALL: &'static [PromptId] = &[$(PromptId::$id),*];

            /// Texto literal.
            pub fn text(self) -> &'static str {
                match self { $(PromptId::$id => include_str!(concat!("../assets/prompts/", $file)),)* }
            }

            /// Nombre del fichero en `assets/prompts/`.
            pub fn file(self) -> &'static str {
                match self { $(PromptId::$id => $file,)* }
            }

            /// De dónde sale en el código de Surf.
            pub fn source(self) -> &'static str {
                match self { $(PromptId::$id => $src,)* }
            }
        }
    };
}

prompt_table! {
    GeneralChat => "general_chat.txt", "backend nativo (`@horizon/backend/index.node`): chat sin contexto";
    ContextChat => "context_chat.txt", "backend nativo: chat con documentos de contexto";
    NoteChat => "note_chat.txt", "backend nativo: chat dentro de una nota (`sendAINoteMessage`)";
    CreateApp => "create_app.txt", "backend nativo: creación de Surflets (`appCreation`)";
    TitleGenerator => "title_generator.txt", "`shared.read.js` `Pc` → `generateTitle` (`VA`)";
    ChatModePrompts => "chat_mode_prompts.txt", "`main.read.js` `qO` → `getChatModeForPromptAndTab`";
    ChatModeNote => "chat_mode_note.txt", "`main.read.js` `BO` → `getChatModeForNoteAndTab`";
    PagePromptsGenerator => "page_prompts_generator.txt", "`main.read.js` `UO` → `generatePrompts` (página)";
    NotePromptsGenerator => "note_prompts_generator.txt", "`main.read.js` `zO` → sugerencias de la nota";
    Rewrite => "rewrite.txt", "`main.read.js` `HO` → reescribir texto de una nota";
    WikipediaTitles => "wikipedia_titles.txt", "`main.read.js` `jO` → contexto «Ask Wikipedia»";
    FilenameCleanup => "filename_cleanup.txt", "`main.read.js` `VO` → `cleanupTitle`";
    HistorySearch => "history_search.txt", "`main.read.js` `WO` → contexto «Browsing History»";
    InlineSummarize => "inline_summarize.txt", "`index-61d50517.js` `Jhe` (`rf.SUMMARIZE`)";
    InlineExplain => "inline_explain.txt", "`index-61d50517.js` `Zhe` (`rf.EXPLAIN`)";
    InlineTranslate => "inline_translate.txt", "`index-61d50517.js` `epe` (`rf.TRANSLATE`)";
    InlineGrammar => "inline_grammar.txt", "`index-61d50517.js` `tpe` (`rf.GRAMMAR`)";
    InlineTransformUser => "inline_transform_user.txt", "`index-61d50517.js` `xpe` (`rf.TRANSFORM_USER`)";
    PageSummarize => "page_summarize.txt", "`index-61d50517.js` `npe` (`xg.SUMMARIZE`, «Summarizer»)";
    PageToc => "page_toc.txt", "`index-61d50517.js` `rpe` (`xg.TOC`, «Table of Contents»)";
    PageTranslate => "page_translate.txt", "`index-61d50517.js` `ipe` (`xg.TRANSLATE`, «Translator»)";
    TextSummarizer => "text_summarizer.txt", "`index-61d50517.js` `Cwe` (`QI`) → `summarizeText`";
    ShouldNarrowSearch => "should_narrow_search.txt", "backend nativo: ¿buscar por embeddings dentro del contexto?";
    NeedsSearchBoolean => "needs_search_boolean.txt", "backend nativo: ¿la consulta necesita búsqueda?";
    SqlQueryGenerator => "sql_query_generator.txt", "backend nativo: espacios inteligentes (SQL)";
}

impl PromptId {
    /// El backend añade la fecha al final (`utc_display`).
    pub fn appends_date(self) -> bool {
        matches!(self, PromptId::GeneralChat | PromptId::ContextChat | PromptId::NoteChat | PromptId::CreateApp | PromptId::ShouldNarrowSearch)
    }

    /// El texto con la fecha añadida si toca.
    pub fn with_date(self, now: UtcTime) -> String {
        if self.appends_date() {
            format!("{}{}", self.text(), utc_display(now))
        } else {
            self.text().to_string()
        }
    }
}

/// `JSON.stringify` de un objeto con las claves en el orden dado (serde_json las ordenaría).
pub(crate) fn ordered_json(pairs: &[(&str, Value)]) -> String {
    let mut out = String::from("{");
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&Value::String((*k).to_string()).to_string());
        out.push(':');
        out.push_str(&v.to_string());
    }
    out.push('}');
    out
}

fn sys_user(system: impl Into<String>, user: impl Into<String>) -> Vec<Message> {
    vec![Message::system(system), Message::user(user)]
}

// ------------------------------------------------------------------------------------------ chat

/// Tipo de chat: decide el prompt de sistema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatKind {
    /// Sin recursos en el contexto (`general: resourceIds.length === 0`).
    General,
    /// Con documentos de contexto.
    Context,
    /// Preguntar dentro de una nota (`noteResourceId`).
    Note,
    /// Crear un Surflet (modo 3 del clasificador).
    AppCreation,
}

impl ChatKind {
    /// La regla de Surf: nota → `Note`; modo «crear app» → `AppCreation`; sin recursos → `General`.
    pub fn choose(in_note: bool, mode: ChatMode, has_resources: bool) -> ChatKind {
        if in_note {
            ChatKind::Note
        } else if mode == ChatMode::AppCreation {
            ChatKind::AppCreation
        } else if has_resources {
            ChatKind::Context
        } else {
            ChatKind::General
        }
    }

    pub fn prompt(self) -> PromptId {
        match self {
            ChatKind::General => PromptId::GeneralChat,
            ChatKind::Context => PromptId::ContextChat,
            ChatKind::Note => PromptId::NoteChat,
            ChatKind::AppCreation => PromptId::CreateApp,
        }
    }
}

/// Mensajes de un turno de chat: sistema (+ fecha), historial, documentos de contexto, la pregunta y
/// las imágenes (capturas, una por mensaje como hace Surf).
///
/// `history` son los mensajes anteriores tal como se guardaron (los de contexto incluidos; las
/// respuestas con su `<answer>`). Para recortarlo al presupuesto usa [`crate::context::fit_history`].
pub fn chat_messages(
    kind: ChatKind,
    history: &[Message],
    context: Option<&PackedContext>,
    query: &str,
    images: &[ImageData],
    now: UtcTime,
) -> Vec<Message> {
    let mut out = Vec::with_capacity(history.len() + 4 + images.len());
    out.push(Message::system(kind.prompt().with_date(now)));
    out.extend(history.iter().filter(|m| m.role != crate::types::Role::System).cloned());
    if let Some(ctx) = context {
        out.extend(ctx.messages.iter().cloned());
    }
    out.push(Message::user(query));
    out.extend(images.iter().cloned().map(Message::image));
    out
}

// ------------------------------------------------------------------------------------------ título

/// Título automático del chat (`generateTitle`): `{"message", "context"}` con el título de la
/// pestaña activa si está en el contexto (`""` si no). Modelo de nivel «standard».
pub fn title_messages(first_message: &str, active_tab_title: &str) -> Vec<Message> {
    sys_user(
        PromptId::TitleGenerator.text(),
        ordered_json(&[("message", Value::from(first_message)), ("context", Value::from(active_tab_title))]),
    )
}

/// Limpia la salida del generador de títulos (espacios, comillas, «Title:»). Surf la usaba tal cual.
pub fn clean_title(output: &str) -> String {
    let mut t = strip_think(output).trim().to_string();
    for prefix in ["Title:", "Output:", "Título:"] {
        if let Some(rest) = t.strip_prefix(prefix) {
            t = rest.trim().to_string();
        }
    }
    let t = t.lines().next().unwrap_or("").trim();
    t.trim_matches(|c| matches!(c, '"' | '\'' | '«' | '»' | '“' | '”' | '*')).trim().to_string()
}

/// Quita un bloque `<think>…</think>` inicial (`filterOutReasoning` de Surf).
pub fn strip_think(output: &str) -> &str {
    let t = output.trim_start();
    if let Some(rest) = t.strip_prefix("<think>") {
        if let Some(i) = rest.find("</think>") {
            return rest[i + "</think>".len()..].trim_start();
        }
    }
    output
}

// ------------------------------------------------------------------------------------- modo de chat

/// Modo de respuesta (`Yo`/`N5`): 1 solo texto, 2 texto con captura de la página, 3 crear app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatMode {
    TextOnly = 1,
    TextWithScreenshot = 2,
    AppCreation = 3,
}

/// Clasificador del chat lateral: `prompts` de la más reciente a la primera.
pub fn chat_mode_messages(prompts_newest_first: &[&str], has_app_in_context: bool, page: Option<(&str, &str)>) -> Vec<Message> {
    let mut pairs = vec![
        ("prompts", Value::from(prompts_newest_first.iter().map(|p| Value::from(*p)).collect::<Vec<_>>())),
        ("has_app_in_context", Value::from(has_app_in_context)),
    ];
    if let Some((title, url)) = page {
        pairs.push(("title", Value::from(title)));
        pairs.push(("url", Value::from(url)));
    }
    sys_user(PromptId::ChatModePrompts.text(), ordered_json(&pairs))
}

/// Clasificador dentro de una nota.
pub fn note_chat_mode_messages(prompt: &str, note_content: &str, page: Option<(&str, &str)>) -> Vec<Message> {
    let mut pairs = vec![("prompt", Value::from(prompt)), ("note_content", Value::from(note_content))];
    if let Some((title, url)) = page {
        pairs.push(("title", Value::from(title)));
        pairs.push(("url", Value::from(url)));
    }
    sys_user(PromptId::ChatModeNote.text(), ordered_json(&pairs))
}

/// Interpreta la salida del clasificador como Surf: quita «Final Answer:», «Answer:» o la valla
/// ```json, lee el número; si no es 1-3, `TextOnly`. Con «incluir siempre captura» un 1 pasa a 2.
pub fn parse_chat_mode(output: &str, always_include_screenshot: bool) -> ChatMode {
    let mut r = strip_think(output).trim().to_string();
    if let Some(x) = r.strip_prefix("Final Answer:") {
        r = x.trim().to_string();
    } else if let Some(x) = r.strip_prefix("Answer:") {
        r = x.trim().to_string();
    } else if r.starts_with("```json") {
        r = r.replacen("```json", "", 1).replacen("```", "", 1).trim().to_string();
    }
    let mode = match serde_json::from_str::<Value>(&r).ok().and_then(|v| v.as_i64()) {
        Some(1) => ChatMode::TextOnly,
        Some(2) => ChatMode::TextWithScreenshot,
        Some(3) => ChatMode::AppCreation,
        _ => ChatMode::TextOnly,
    };
    if mode == ChatMode::TextOnly && always_include_screenshot {
        ChatMode::TextWithScreenshot
    } else {
        mode
    }
}

// ----------------------------------------------------------------------------- prompts sugeridos

/// Sugerencia de prompt (`{label, prompt}`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct PromptSuggestion {
    pub label: String,
    pub prompt: String,
}

/// Sugerencias para una página: `{"title","url","content"}`.
pub fn page_prompt_suggestions_messages(title: &str, url: &str, content: &str) -> Vec<Message> {
    sys_user(
        PromptId::PagePromptsGenerator.text(),
        ordered_json(&[("title", Value::from(title)), ("url", Value::from(url)), ("content", Value::from(content))]),
    )
}

/// Sugerencias para una nota: `{"title","content","contexts"}` (HTML de la nota; `contexts` = nombre
/// del espacio y etiquetas de las menciones).
pub fn note_prompt_suggestions_messages(title: &str, content_html: &str, contexts: &[&str]) -> Vec<Message> {
    sys_user(
        PromptId::NotePromptsGenerator.text(),
        ordered_json(&[
            ("title", Value::from(title)),
            ("content", Value::from(content_html)),
            ("contexts", Value::from(contexts.iter().map(|c| Value::from(*c)).collect::<Vec<_>>())),
        ]),
    )
}

/// Primer valor JSON (`[` o `{`) de una salida que puede traer vallas o texto alrededor.
fn json_in(output: &str) -> Option<Value> {
    let t = strip_think(output).trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Some(v);
    }
    let start = t.find(['[', '{'])?;
    let end = t.rfind([']', '}'])?;
    (end > start).then(|| serde_json::from_str::<Value>(&t[start..=end]).ok()).flatten()
}

pub fn parse_prompt_suggestions(output: &str) -> Vec<PromptSuggestion> {
    let Some(v) = json_in(output) else { return Vec::new() };
    let items = match v {
        Value::Array(a) => a,
        Value::Object(ref o) => o.values().find_map(|x| x.as_array().cloned()).unwrap_or_default(),
        _ => Vec::new(),
    };
    items
        .into_iter()
        .filter_map(|i| serde_json::from_value::<PromptSuggestion>(i).ok())
        .filter(|s| !s.label.trim().is_empty() && !s.prompt.trim().is_empty())
        .collect()
}

// --------------------------------------------------------------------------- herramientas en línea

/// Herramientas sobre una selección (`Iwe`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineTool {
    Summarize,
    Explain,
    Translate,
    Grammar,
}

/// Mensajes de una herramienta en línea. Sin `custom_query` usa `tool`; con ella, el prompt del
/// usuario (`TRANSFORM_USER`). Cada trozo va en un mensaje `user` distinto, como en Surf; la página
/// se añade solo si `include_page_context`.
pub fn inline_transform_messages(
    tool: InlineTool,
    custom_query: Option<&str>,
    selection: &str,
    page_text: Option<&str>,
    include_page_context: bool,
) -> Vec<Message> {
    let reference = match page_text {
        Some(p) => format!("\n\nFull page content to use only as reference:\n{p}"),
        None => String::new(),
    };
    let extra = format!("Additional context from the page: \"{reference}\"");
    let (system, mut parts) = match custom_query {
        Some(q) => (PromptId::InlineTransformUser, vec![q.to_string(), selection.to_string()]),
        None => (
            match tool {
                InlineTool::Summarize => PromptId::InlineSummarize,
                InlineTool::Explain => PromptId::InlineExplain,
                InlineTool::Translate => PromptId::InlineTranslate,
                InlineTool::Grammar => PromptId::InlineGrammar,
            },
            vec![selection.to_string()],
        ),
    };
    if include_page_context {
        parts.push(extra);
    }
    let mut out = vec![Message::system(system.text())];
    out.extend(parts.into_iter().map(Message::user));
    out
}

/// Herramientas sobre la página entera (resumen, índice, traducción).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageTool {
    Summarize,
    TableOfContents,
    Translate,
}

pub fn page_tool_messages(tool: PageTool, page_text: &str) -> Vec<Message> {
    let id = match tool {
        PageTool::Summarize => PromptId::PageSummarize,
        PageTool::TableOfContents => PromptId::PageToc,
        PageTool::Translate => PromptId::PageTranslate,
    };
    sys_user(id.text(), page_text)
}

/// `summarizeText`: el prompt `Cwe` más un añadido opcional separado por un espacio.
pub fn summarize_text_messages(text: &str, extra_system: Option<&str>) -> Vec<Message> {
    let mut system = PromptId::TextSummarizer.text().to_string();
    if let Some(x) = extra_system.filter(|x| !x.is_empty()) {
        system.push(' ');
        system.push_str(x);
    }
    sys_user(system, text)
}

// ------------------------------------------------------------------------------------ varios

/// `cleanupTitle`: nombre de archivo o nota más limpio. `$DATE` = `toISOString()`.
pub fn filename_cleanup_messages(input: &str, context: Option<&str>, now: UtcTime) -> Vec<Message> {
    let mut pairs = vec![("input", Value::from(input))];
    if let Some(c) = context {
        pairs.push(("context", Value::from(c)));
    }
    sys_user(PromptId::FilenameCleanup.text().replace("$DATE", &iso8601(now)), ordered_json(&pairs))
}

/// Pregunta para reescribir texto de una nota: va como mensaje de chat normal (con contexto).
pub fn rewrite_query(instruction: &str, text: &str) -> String {
    format!("{}   {}", PromptId::Rewrite.text().replace("${INSTRUCTION}", instruction), text)
}

/// Página de Wikipedia relacionada con la pregunta.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct WikipediaTitle {
    pub title: String,
    #[serde(default = "default_lang")]
    pub lang: String,
}

fn default_lang() -> String {
    "en".into()
}

pub fn wikipedia_titles_messages(prompt: &str) -> Vec<Message> {
    sys_user(PromptId::WikipediaTitles.text(), prompt)
}

/// Como Surf: si la salida no sirve, `[{title: prompt, lang: "en"}]`.
pub fn parse_wikipedia_titles(output: &str, prompt: &str) -> Vec<WikipediaTitle> {
    let parsed: Vec<WikipediaTitle> = json_in(output)
        .and_then(|v| serde_json::from_value::<Vec<WikipediaTitle>>(v).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !t.title.trim().is_empty())
        .collect();
    if parsed.is_empty() {
        vec![WikipediaTitle { title: prompt.to_string(), lang: "en".into() }]
    } else {
        parsed
    }
}

/// Consulta al historial.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct HistoryQuery {
    pub query: String,
    /// `keyword` o `prefix`.
    #[serde(rename = "type", default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub since: Option<String>,
}

fn default_kind() -> String {
    "keyword".into()
}

pub fn history_search_messages(prompt: &str, now: UtcTime) -> Vec<Message> {
    sys_user(PromptId::HistorySearch.text().replace("$DATE", &iso8601(now)), prompt)
}

/// Como Surf: si la salida no sirve, una búsqueda por palabra clave con la pregunta entera.
pub fn parse_history_queries(output: &str, prompt: &str) -> Vec<HistoryQuery> {
    let parsed: Vec<HistoryQuery> = json_in(output)
        .and_then(|v| serde_json::from_value::<Vec<HistoryQuery>>(v).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|q| !q.query.trim().is_empty())
        .collect();
    if parsed.is_empty() {
        vec![HistoryQuery { query: prompt.to_string(), kind: "keyword".into(), since: None }]
    } else {
        parsed
    }
}

/// ¿Hace falta buscar dentro del contexto? (prompt del backend). Respuesta `true`/`false`.
pub fn needs_search_messages(query: &str) -> Vec<Message> {
    sys_user(PromptId::NeedsSearchBoolean.text(), query)
}

pub fn parse_bool(output: &str) -> Option<bool> {
    let t = strip_think(output).trim().trim_matches(|c: char| c == '`' || c == '"' || c == '\'' || c == '.').to_ascii_lowercase();
    match t.as_str() {
        "true" | "yes" => Some(true),
        "false" | "no" => Some(false),
        _ => None,
    }
}

/// Decisión de [`narrow_search_messages`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct NarrowDecision {
    pub should_search: bool,
    #[serde(default)]
    pub relevant_context_ids: Vec<String>,
}

/// ¿Buscar por fragmentos dentro del contexto y qué documentos importan? El backend pasa los
/// metadatos de cada documento y la pregunta; el esquema de respuesta exacto del backend no está en
/// el código legible: usamos `{should_search, relevant_context_ids}` con salida estructurada.
pub fn narrow_search_request(query: &str, contexts_metadata: &[Value], now: UtcTime) -> (Vec<Message>, ResponseFormat) {
    let user = ordered_json(&[("query", Value::from(query)), ("contexts", Value::from(contexts_metadata.to_vec()))]);
    let schema = serde_json::json!({
        "type": "object",
        "properties": {
            "should_search": {"type": "boolean"},
            "relevant_context_ids": {"type": "array", "items": {"type": "string"}}
        },
        "required": ["should_search", "relevant_context_ids"],
        "additionalProperties": false
    });
    (
        sys_user(PromptId::ShouldNarrowSearch.with_date(now), user),
        ResponseFormat::JsonSchema { name: "narrow_search".into(), schema, strict: true },
    )
}

pub fn parse_narrow_decision(output: &str) -> Option<NarrowDecision> {
    json_in(output).and_then(|v| serde_json::from_value(v).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_prompts_present() {
        for p in PromptId::ALL {
            assert!(p.text().len() > 50 || matches!(p, PromptId::Rewrite | PromptId::TextSummarizer), "{p:?}");
            assert!(!p.source().is_empty());
        }
        assert_eq!(PromptId::ALL.len(), 25);
        assert!(PromptId::ContextChat.text().ends_with("The current date and time in UTC is: "));
        assert!(PromptId::InlineSummarize.text().contains("\r\n"));
        let now = UtcTime::from_unix(1_797_330_030, 0);
        assert!(PromptId::NoteChat.with_date(now).ends_with("Current date/time (UTC): 2026-12-15 10:20:30 UTC"));
        assert!(!PromptId::TitleGenerator.with_date(now).contains("2026"));
    }

    #[test]
    fn builders_match_surf_json() {
        let m = title_messages("¿Qué es \"X\"?", "");
        assert_eq!(m[1].text_content(), r#"{"message":"¿Qué es \"X\"?","context":""}"#);
        let m = chat_mode_messages(&["b", "a"], false, Some(("T", "https://x")));
        assert_eq!(m[1].text_content(), r#"{"prompts":["b","a"],"has_app_in_context":false,"title":"T","url":"https://x"}"#);
        let now = UtcTime::from_unix(1_797_330_030, 123_000_000);
        let m = filename_cleanup_messages("IMG_1.png", None, now);
        assert_eq!(m[1].text_content(), r#"{"input":"IMG_1.png"}"#);
        assert!(!m[0].text_content().contains("$DATE"));
        assert!(m[0].text_content().contains("2026-12-15T10:20:30.123Z"));
        assert!(rewrite_query("más corto", "texto").starts_with("Rewrite the following text based on the user's instruction: más corto"));
        assert!(rewrite_query("x", "texto").ends_with("!\r\n   texto"));
        let m = inline_transform_messages(InlineTool::Explain, None, "sel", Some("página"), true);
        assert_eq!(m.len(), 3);
        assert_eq!(m[2].text_content(), "Additional context from the page: \"\n\nFull page content to use only as reference:\npágina\"");
        let m = inline_transform_messages(InlineTool::Explain, Some("¿por qué?"), "sel", None, false);
        assert_eq!((m.len(), m[0].text_content() == PromptId::InlineTransformUser.text()), (3, true));
    }

    #[test]
    fn parsers() {
        assert_eq!(parse_chat_mode("Final Answer: 2", false), ChatMode::TextWithScreenshot);
        assert_eq!(parse_chat_mode("```json\n3\n```", false), ChatMode::AppCreation);
        assert_eq!(parse_chat_mode("no sé", false), ChatMode::TextOnly);
        assert_eq!(parse_chat_mode("1", true), ChatMode::TextWithScreenshot);
        assert_eq!(parse_chat_mode("<think>hmm</think>3", false), ChatMode::AppCreation);
        let s = parse_prompt_suggestions("```json\n[{\"label\":\"Resumir\",\"prompt\":\"Resume la página.\"},{\"label\":\"\",\"prompt\":\"x\"}]\n```");
        assert_eq!(s, vec![PromptSuggestion { label: "Resumir".into(), prompt: "Resume la página.".into() }]);
        assert_eq!(clean_title("\"Promesas de JavaScript\"\n"), "Promesas de JavaScript");
        assert_eq!(parse_wikipedia_titles("basura", "Roma")[0].title, "Roma");
        assert_eq!(parse_wikipedia_titles(r#"[{"title":"Roma","lang":"es"}]"#, "x")[0].lang, "es");
        let q = parse_history_queries(r#"[{"query":"https://bbc.com","type":"prefix"}]"#, "x");
        assert_eq!((q[0].kind.as_str(), q[0].since.clone()), ("prefix", None));
        assert_eq!(parse_bool(" True. "), Some(true));
        assert_eq!(parse_narrow_decision(r#"{"should_search":false,"relevant_context_ids":["2"]}"#).map(|d| d.relevant_context_ids), Some(vec!["2".to_string()]));
        assert_eq!(ChatKind::choose(false, ChatMode::TextWithScreenshot, false), ChatKind::General);
        assert_eq!(ChatKind::choose(false, ChatMode::AppCreation, true), ChatKind::AppCreation);
        assert_eq!(ChatKind::choose(true, ChatMode::AppCreation, true), ChatKind::Note);
    }
}
