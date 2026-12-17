# surf-ai

Capa de IA del clon en Rust de Surf 0.5.18 (sin interfaz): chat en streaming con OpenAI, Anthropic,
Google y servidores compatibles con OpenAI; catálogo de modelos; los prompts de Surf literales;
contexto con presupuesto de tokens; el formato de respuesta con citas; extracción de páginas y
transcripciones de YouTube; claves de un perfil de Surf y copia propia cifrada con DPAPI.

Crate independiente (`[workspace]` propio). Dependencias: `serde`, `serde_json`, `base64`, `rustls`
(con *ring*, sin aws-lc: no necesita NASM ni CMake), `webpki-roots` y `windows-sys` (DPAPI). Sin
runtime asíncrono: el cliente HTTP/1.1 es propio (`src/http.rs`) para que cancelar cierre el socket
de verdad.

```powershell
cargo build; cargo test; cargo clippy --all-targets
# Prueba del JavaScript de extracción en jsdom (npm install jsdom en una carpeta aparte):
node tools\test-extract.js assets\extract <carpeta>\node_modules
```

Las pruebas no llaman a ningún modelo: usan un servidor HTTP/SSE falso dentro del propio proceso
(`tests/common/mod.rs`, solo `127.0.0.1`, puerto aleatorio) y claves falsas `sk-test-FAKE-…`.

## API pública

| Módulo | Qué hay |
|---|---|
| raíz | `ChatClient`, `ClientOptions`, `StreamHandle`, `CancelToken`, `ChatRequest`, `Message`, `ContentPart`, `ImageData`, `Role`, `ProviderConfig`, `Provider`, `Tier`, `Effort`, `ResponseFormat`, `StreamEvent`, `Completion`, `StopReason`, `Usage`, `AiError`, `AiErrorKind`, `ApiKey`, `REFUSAL_NOTE` |
| `client` | `ChatClient::{new, stream, stream_with_notify, complete, complete_with_cancel}`; `StreamHandle::{try_recv, recv_timeout, drain, wait, cancel, cancel_token, is_finished}` (soltarlo cancela) |
| `types` | `ChatRequest { model, messages, max_output_tokens, temperature, response_format, effort, show_reasoning }` + `with_*`, `strip_images`; `Message::{system, user, assistant, context, image, from_stored, text_content}`; `ImageData::{from_bytes, from_url, to_url}`; `ProviderConfig::{openai, anthropic, google, custom, with_base_url}` (+ `skip_append_suffix`, `include_usage`) |
| `error` | `AiErrorKind` (`MissingKey`, `BadKey`, `PermissionDenied`, `RateLimited`, `QuotaExceeded`, `ContextTooLong`, `ModelNotFound`, `ContentFiltered`, `BadRequest`, `Overloaded`, `Server`, `Network`, `Timeout`, `Cancelled`, `Protocol`, `Config`); `AiError::{user_message, is_retryable, is_cancelled}` + `status`, `retry_after`, `detail` (sin claves) |
| `models` | `CATALOG`, `find`, `surf_models`, `models_for`, `infer_provider`, `pretty_label`, `model_for_tier`, `model_for_task` + `Task`, `reasoning_caps` → `ReasoningCaps { efforts, adaptive_thinking, sampling }` + `clamp`, `Provider::{wire, default_endpoint, label, parse}`, `WireFormat`, `uses_max_completion_tokens`, `anthropic_refusal_fallback` |
| `prompts` | `PromptId` (25, con `text`, `file`, `source`, `with_date`), `ChatKind::{choose, prompt}`, `chat_messages`, `title_messages` + `clean_title`, `chat_mode_messages` / `note_chat_mode_messages` + `parse_chat_mode` → `ChatMode`, `page_prompt_suggestions_messages` / `note_prompt_suggestions_messages` + `parse_prompt_suggestions`, `inline_transform_messages` (`InlineTool`), `page_tool_messages` (`PageTool`), `summarize_text_messages`, `filename_cleanup_messages`, `rewrite_query`, `wikipedia_titles_messages` + `parse_wikipedia_titles`, `history_search_messages` + `parse_history_queries`, `needs_search_messages` + `parse_bool`, `narrow_search_request` + `parse_narrow_decision`, `strip_think` |
| `context` | `ContextDoc`, `PackOptions`, `pack` → `PackedContext { messages, sources, used_tokens, truncated, dropped_docs }`, `context_json`, `chunk_text`, `estimate_tokens`, `message_tokens`, `fit_history`, `kind_for_resource_type` |
| `citations` | `SourceRef`, `AnswerStream::{new, push, finish, display_text, segments, cited_ids, raw, sources, store_sources_json}`, `Segment`, `CitationKind`, `parse_sources_block`, `sources_block`, `sources_to_store_json`, `sources_from_store_json`, `display_text`, `segments`, `parse_directives` → `Directive::{Surflet, WebSearch}` |
| `extract` | `page_script(&ExtractOptions)`, `parse_page_result` → `PageExtract` (+ `to_context_doc`), `YOUTUBE_TRACKS_JS`; `extract::youtube::{video_id, fetch_transcript, YoutubeOptions, Transcript (to_text, to_text_with_times, to_context_docs), parse_srv1, tracks_from_player, pick_track, srv1_url, transcript_post_script, parse_post_message, PageTracks}` |
| `keys` | `AiSettings::{from_user_json, import_surf_profile, models, selected, model_for_tier, set_provider_key, providers_with_key, to_json}`, `ModelSetting`, `EffectiveModel::{provider_config, api_model_id, context_budget, reasoning_caps, has_key}`, `save_protected`, `load_protected`, `protect`, `unprotect` |
| `secret` / `time` | `ApiKey::{new, expose, is_empty}` (sin `Display`, `Debug` = «oculta», se borra al soltarla); `UtcTime`, `utc_display`, `iso8601` |

## Ejemplo: un chat en streaming desde la interfaz

```rust
use surf_ai::{ChatClient, ChatRequest, StreamEvent, citations::AnswerStream, context, keys, prompts, time::UtcTime};

// Al abrir: ajustes y claves (copia propia cifrada; la primera vez, importados del perfil de Surf).
let settings = keys::load_protected(&profile.join("ai-keys.bin"))?;
let model = settings.selected().expect("hay modelos");
let cfg = model.provider_config()?;                 // Err(MissingKey) → pedir la clave en Ajustes → IA

// Al enviar: contexto (texto de las pestañas sacado con extract::page_script), mensajes y stream.
let packed = context::pack(&docs, &context::PackOptions {
    budget_tokens: model.context_budget() * 3 / 4,
    query: query.clone(),
    ..Default::default()
});
let kind = prompts::ChatKind::choose(false, mode, !packed.messages.is_empty());
let msgs = prompts::chat_messages(kind, &history, Some(&packed), &query, &screenshots, UtcTime::now());
let ctx = egui_ctx.clone();
self.handle = Some(ChatClient::default().stream_with_notify(
    cfg, ChatRequest::new(model.api_model_id(), msgs), move || ctx.request_repaint()));
self.answer = AnswerStream::new(packed.sources);

// En cada fotograma (hilo de la interfaz): nunca bloquea.
if let Some(h) = &mut self.handle {
    for ev in h.drain() {
        match ev {
            StreamEvent::Started | StreamEvent::Thinking => self.thinking = true,
            StreamEvent::Reasoning(r) => self.reasoning.push_str(&r),
            StreamEvent::Delta(t) => { self.answer.push(&t); }
            StreamEvent::Done(done) => {
                self.answer.finish();
                // Guardar como Surf: content = respuesta tal cual (con <answer>), sources = JSON de citas.
                store.append_chat_message(&chat_id, &assistant_message(self.answer.raw(), self.answer.store_sources_json()))?;
            }
            StreamEvent::Error(e) => self.error = Some(e.user_message()),
        }
    }
}
// Pintar: self.answer.segments() → Segment::Text (Markdown) y Segment::Citation { id, source, .. }.
// Botón «Parar»: h.cancel() (cierra la conexión; llega Error(Cancelled)).
```

Tareas cortas (título, modo de chat, sugerencias) con `ChatClient::complete` desde un hilo, con el
modelo de nivel «standard»: `settings.model_for_tier(Tier::Standard)`.

## El JavaScript de extracción

`extract::page_script(&ExtractOptions { include_html, max_chars })` es una expresión para
`ExecuteScript` (síncrona). Lleva dentro Mozilla Readability 0.6.0 (Apache-2.0,
`assets/extract/LICENSE-readability.md`), la misma biblioteca que usa Surf, encapsulada para no tocar la
página. Devuelve:

```text
{ version: 1, kind: "article"|"link"|"youtube", url, title, lang, selection, readerable, truncated,
  data: { title, url, date_published, date_updated, site_name, site_icon, author, author_image, author_url,
          excerpt, content_plain, content_html|null, word_count, lang, direction, images[], category_name,
          category_url, stats{views, comments} },
  metadata: { title, description, image, icon, language, author, date_published, date_modified,
              provider, type, keywords[] },
  youtube: null | { video_id, title, channel, length_seconds, description } }
```

Reglas de Surf: metadatos de `<meta>` como `extractMetadataFromDocument` (`og:title`, `description`,
`og:site_name` o el host, `article:*`, `link[rel=icon]`); si `isProbablyReaderable`, artículo con
Readability (`ARTICLE`), si no, `document.body.innerText` (`LINK`). `parse_page_result` acepta el JSON
que devuelve WebView2 (también doblemente codificado).

YouTube: `youtube::fetch_transcript` hace lo del parche 32 (cliente IOS y luego ANDROID en
`youtubei/v1/player`, pista manual en el idioma preferido → manual → automática, formato `srv1`). Si
YouTube pide «no eres un bot», el host inyecta `youtube::transcript_post_script(id, langs)` en la pestaña
del vídeo (usa la sesión del usuario e incluso la URL con *PO token* que ya pidió el reproductor) y
recibe el resultado por `WebMessageReceived` → `youtube::parse_post_message`. `YOUTUBE_TRACKS_JS` da
las pistas de forma síncrona.

## Inventario de prompts

Todos en `assets/prompts/` byte a byte (con sus `\r\n`; `.gitattributes` los marca `-text` para que
git no los toque). Los del renderer se han comparado con los literales del código legible; los del
backend nativo los extrajo `tools/extract-prompts.js` del addon `@horizon/backend/index.node` (no está
en `reference/`, así que no se han podido volver a comprobar).

| Prompt | Fichero | Origen en Surf | Uso |
|---|---|---|---|
| Chat general | `general_chat.txt` | backend nativo | `chat_messages(ChatKind::General)`; + fecha UTC |
| Chat con contexto | `context_chat.txt` | backend nativo | `ChatKind::Context`; + fecha |
| Chat en nota | `note_chat.txt` | backend nativo (`sendAINoteMessage`) | `ChatKind::Note`; + fecha |
| Crear Surflet | `create_app.txt` | backend nativo (`appCreation`) | `ChatKind::AppCreation`; + fecha |
| Título | `title_generator.txt` | `shared.read.js` `Pc` (`generateTitle`) | `title_messages` |
| Modo de chat | `chat_mode_prompts.txt` | `main.read.js` `qO` (`getChatModeForPromptAndTab`) | `chat_mode_messages` + `parse_chat_mode` |
| Modo en nota | `chat_mode_note.txt` | `main.read.js` `BO` (`getChatModeForNoteAndTab`) | `note_chat_mode_messages` |
| Sugerencias de página | `page_prompts_generator.txt` | `main.read.js` `UO` (`generatePrompts`) | `page_prompt_suggestions_messages` |
| Sugerencias de nota | `note_prompts_generator.txt` | `main.read.js` `zO` | `note_prompt_suggestions_messages` |
| Reescribir | `rewrite.txt` | `main.read.js` `HO` | `rewrite_query` (va como pregunta de chat) |
| Wikipedia | `wikipedia_titles.txt` | `main.read.js` `jO` (contexto «Ask Wikipedia») | `wikipedia_titles_messages` |
| Nombre de archivo | `filename_cleanup.txt` | `main.read.js` `VO` (`cleanupTitle`, `$DATE`) | `filename_cleanup_messages` |
| Historial | `history_search.txt` | `main.read.js` `WO` (contexto «Browsing History», `$DATE`) | `history_search_messages` |
| Resumir selección | `inline_summarize.txt` | `index-61d50517.js` `Jhe` | `inline_transform_messages(Summarize)` |
| Explicar selección | `inline_explain.txt` | `index-61d50517.js` `Zhe` | `InlineTool::Explain` |
| Traducir selección | `inline_translate.txt` | `index-61d50517.js` `epe` | `InlineTool::Translate` |
| Corregir selección | `inline_grammar.txt` | `index-61d50517.js` `tpe` | `InlineTool::Grammar` |
| Prompt propio sobre selección | `inline_transform_user.txt` | `index-61d50517.js` `xpe` | `custom_query: Some(..)` |
| Resumen de página | `page_summarize.txt` | `index-61d50517.js` `npe` («Summarizer») | `page_tool_messages` |
| Índice de página | `page_toc.txt` | `index-61d50517.js` `rpe` | `PageTool::TableOfContents` |
| Traducir página | `page_translate.txt` | `index-61d50517.js` `ipe` | `PageTool::Translate` |
| Resumir texto | `text_summarizer.txt` | `index-61d50517.js` `Cwe` (`summarizeText`) | `summarize_text_messages` |
| ¿Acotar búsqueda? | `should_narrow_search.txt` | backend nativo | `narrow_search_request` (+ fecha) |
| ¿Necesita búsqueda? | `needs_search_boolean.txt` | backend nativo | `needs_search_messages` |
| SQL de espacios inteligentes | `sql_query_generator.txt` | backend nativo | solo `PromptId::SqlQueryGenerator.text()` |

Formatos copiados de Surf: el JSON de los mensajes auxiliares se escribe con las claves en el mismo
orden que `JSON.stringify` (`{"message","context"}`, `{"prompts","has_app_in_context","title","url"}`…);
las herramientas en línea mandan cada trozo en un mensaje `user` aparte; las imágenes, una por mensaje.

## Formato de contexto y citas (visto en el perfil de prueba)

- Cada documento: mensaje `user` `truncatable` + `is_context` con
  `{"id","content","type","title","author","source_url","page","description","created_at"}` (en ese
  orden; `type` `Link`/`Article`/…; `created_at` `2026-12-15 10:20:30.123456789 UTC`).
- El backend manda primero `<sources><source><id/><uid/><resource_id/><content/><metadata><timestamp/><url/><page/></metadata></source>…</sources>`
  y luego la respuesta del modelo `<answer>…<citation>1</citation>…</answer>`. `AnswerStream` acepta las
  dos cosas (con o sin bloque de fuentes) y nunca enseña una etiqueta a medio llegar.
- Lo que se guarda: `content` = respuesta tal cual (empieza por `<answer>`); `sources` =
  `[{id, uid, resource_id, metadata{timestamp, url, page}}]` (`store_sources_json`), lo que lee
  `surf-store` (`ChatSource`). No hay módulo `session`: las sesiones y mensajes son de `surf-store`
  (`Message::from_stored` convierte una fila en mensaje para el historial).

## Modelos y formato de la API

- Catálogo = lista de `Twe` del Surf parcheado (Claude Opus/Fable/Sonnet/Haiku 5.x, GPT-6 Astra/6.1
  Sol/5.5/Luna, GPT-5.4 nano, GPT-4.1/4o, o3-mini, Gemini 2.0 Flash) + los Claude 3.x retirados (para
  reconocer perfiles viejos) + algunos actuales (`Origin::Extra`). Niveles «premium/standard» y la
  regla de `getMatchingModel` para las tareas auxiliares.
- Los modelos del parche iban por el proxy local `127.0.0.1:47654`; aquí se llama directamente a cada
  proveedor con lo que hacía el proxy:
  - **OpenAI** (Chat Completions): `max_completion_tokens` (nunca `max_tokens`), `reasoning_effort`
    solo si el modelo razona, sin `temperature` en los que razonan, `stream_options.include_usage`.
  - **Anthropic** (Messages, `anthropic-version: 2026-10-21`): `system` aparte, mensajes del mismo rol
    fusionados, nunca empieza ni acaba en el asistente («Hola.»/«Continúa.» como el proxy), imágenes
    base64/URL, `max_tokens` 32 000 por defecto, sin parámetros de muestreo, `output_config.effort`,
    `thinking: {adaptive, display: summarized}` si se pide `show_reasoning`, y el respaldo ante rechazos
    (`fallbacks: "default"` + beta `server-side-fallback-2026-07-01`) en Fable 5.1/5.2, Opus 5/5.5 y
    Sonnet 5.5. Un rechazo añade la nota del parche (`REFUSAL_NOTE`).
  - **Google**: endpoint compatible con OpenAI de Gemini.
  - **Propio** (`custom`): URL de Ajustes con la regla de sufijo (`/v1/chat/completions` salvo
    `skip_append_open_ai_suffix`), `max_tokens`, clave opcional; razonamiento en `reasoning_content` /
    `reasoning` o en `<think>…</think>` al principio del texto; si el servidor ignora el stream, se lee el
    JSON entero.
- Errores → `AiErrorKind` con mensaje en español (`user_message`); 429/5xx/529/red se reintentan
  (2 veces, respetando `retry-after`, máx. 20 s) solo antes de recibir nada.

## Diferencias con Surf

- Surf hace el chat en su backend nativo (RAG por embeddings, `limit` 30). Aquí no hay embeddings: si
  los documentos caben van enteros; si no, se trocean y se eligen fragmentos con BM25 repartidos entre
  documentos. La estimación de tokens es aproximada (por exceso), sin tokenizador.
- `uid` de las fuentes: si el texto no viene de `resource_text_content`, es el id del recurso (o
  `recurso@segundo` en transcripciones).
- El esquema de respuesta de `should_narrow_search` no está en el código legible: usamos
  `{should_search, relevant_context_ids}` con salida estructurada.
- Fecha que el backend añade a los prompts: formato `Display` de chrono (deducido de `created_at`).
- `clean_title` quita comillas y prefijos; Surf usaba la salida tal cual.
- Sufijo de URL de modelos propios: la regla tolerante de `80-browse-for-me.js` (acepta base, `/v1` o
  la ruta completa) en vez del simple añadido de Surf.
- `content_plain` se normaliza (espacios por línea, como mucho una línea en blanco) y se corta en
  `max_chars`.

## Lo que no cubre

- Interfaz, guardado en la base (lo hace `surf-store`), búsqueda web de `:::websearch` y la creación de
  Surflets (solo se reconocen las directivas con `parse_directives`).
- Embeddings y SQL de espacios inteligentes (el prompt está, el flujo no).
- Herramientas (tool use), Responses API de OpenAI, proxies HTTP, compresión de respuestas,
  redirecciones, HTTP/2.
- El almacén cifrado solo existe en Windows (DPAPI); en Linux `protect` devuelve error.
- Extractores específicos de Surf para Twitter/X, Reddit, Slack, Notion… (aquí todo es artículo o
  enlace).
- Pruebas reales contra los proveedores: todas las pruebas usan el servidor falso local.
