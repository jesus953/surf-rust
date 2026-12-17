//! Búsqueda web en el chat (el globo del campo de chat). Surf 0.5.18 buscaba él mismo: el modelo escribía
//! `:::websearch{query="…"}`, un nodo del editor abría DuckDuckGo en una vista oculta, leía los enlaces y volvía a
//! preguntar con ellos como documentos de contexto. Aquí no se raspa ningún buscador ni se añade un servicio: la
//! petición lleva la herramienta de búsqueda del propio proveedor del modelo (ver `surf_ai::web`) y lo que devuelve
//! se enseña como en Surf: el nodo `websearch` con la consulta, la lista de resultados y citas `<citation>` normales.
use eframe::egui;
use surf_ai::keys::EffectiveModel;
use surf_ai::web::{self, Support, WebSource};

use super::render::{attr, text_escape};
use crate::i18n::tr;

/// Se añade a los mensajes cuando el globo está encendido: el prompt de notas de Surf pide escribir `:::websearch`,
/// pero aquí la búsqueda la hace el proveedor.
pub const SYSTEM_NOTE: &str = "Web search is enabled: you have a built-in web search tool. When the query needs recent or external information, use that tool directly instead of writing a :::websearch directive, and cite the pages you use.";

/// Pregunta de seguimiento cuando el modelo pidió una búsqueda con `:::websearch` (Surf: «Please complete my original
/// query now that I have the web search results…», modo `NoteWebSearch`).
pub fn followup_query(search: &str, original: &str) -> String {
    format!("Search the web for \"{search}\" and then complete my original query with the results. My original query: {original}")
}

/// ¿Se puede buscar con este modelo? `Err` = motivo para el usuario.
pub fn availability(model: &EffectiveModel) -> Result<Support, String> {
    match web::support(model.provider, &model.api_model_id()) {
        Support::Unsupported => Err(format!("{} {}", tr("El modelo elegido no tiene búsqueda web:"), model.label)),
        s => Ok(s),
    }
}

/// Texto de carga mientras busca (el de Surf en su nodo de búsqueda).
pub fn searching_text(query: &str) -> String {
    format!("{}{query}\"...", crate::i18n::en("Searching for \""))
}

/// Dominio de una URL para enseñarlo junto al título.
fn host(url: &str) -> &str {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let h = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    h.strip_prefix("www.").unwrap_or(h)
}

/// Bloque que va delante de la respuesta: un nodo `websearch` por consulta (el editor lo pinta «Web Search: consulta»)
/// con los resultados en `data-results`, y la lista de resultados plegable (Surf: «Found N results» con enlaces).
pub fn block_html(queries: &[String], sources: &[WebSource]) -> String {
    if queries.is_empty() && sources.is_empty() {
        return String::new();
    }
    let results: Vec<serde_json::Value> = sources.iter().map(|s| serde_json::json!({"title": if s.title.is_empty() { host(&s.url) } else { s.title.as_str() }, "url": s.url})).collect();
    let results = serde_json::Value::Array(results).to_string();
    let mut out = String::new();
    for q in queries {
        out.push_str(&format!(
            "<websearch data-query=\"{}\" data-results=\"{}\" data-done=\"true\" data-name=\"{}\" data-limit=\"{}\"></websearch>",
            attr(q),
            attr(&results),
            attr(crate::i18n::en("Web Search")),
            sources.len().max(5)
        ));
    }
    if !sources.is_empty() {
        let n = sources.len();
        let summary = if n == 1 { crate::i18n::en("Found 1 result").to_string() } else { match crate::i18n::en("results found") { "results found" => format!("Found {n} results"), es => format!("{n} {es}") } };
        out.push_str(&format!("<details><summary>{}</summary><div><ol>", text_escape(&summary)));
        for s in sources {
            let title = if s.title.is_empty() { host(&s.url) } else { s.title.as_str() };
            // Título y dominio (si el título ya es el dominio, una vez).
            let site = if title == host(&s.url) { String::new() } else { format!(" · {}", text_escape(host(&s.url))) };
            out.push_str(&format!("<li><p><a href=\"{}\">{}</a>{site}</p></li>", attr(&s.url), text_escape(title)));
        }
        out.push_str("</ol></div></details>");
    }
    out
}

impl crate::App {
    /// Globo del campo de chat (solo con `experimental_chat_web_search`): enciende o apaga la búsqueda web. `r` = caja
    /// del botón (24×24). Si el modelo elegido no tiene búsqueda web, no se enciende y se dice por qué.
    pub(crate) fn chat_globe(&mut self, ui: &mut egui::Ui, p: &egui::Painter, r: egui::Rect, fg: egui::Color32) {
        if !self.settings.settings.experimental_chat_web_search {
            return;
        }
        let on = self.chat.web_search;
        let resp = ui.interact(r, ui.scope_id().with("surf-chat-globe"), egui::Sense::click());
        let blue = egui::Color32::from_rgb(36, 151, 233);
        if on {
            crate::kit::rrect(p, r, 7.0, crate::kit::rgba(36, 151, 233, if resp.hovered() { 0.22 } else { 0.14 }), None);
        } else if resp.hovered() {
            crate::kit::rrect(p, r, 7.0, crate::kit::rgba(128, 128, 128, 0.15), None);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let icon = egui::Rect::from_center_size(r.center(), egui::vec2(15.0, 15.0));
        let tint = if on { blue } else { fg.gamma_multiply(if resp.hovered() { 1.0 } else { 0.7 }) };
        self.icons.paint(p, "tabler-world", crate::kit::snap(icon), tint);
        let tip = if on { tr("Búsqueda web activada") } else { tr("Buscar en la web") };
        self.kit.tips.offer(crate::kit::tooltip::Kind::Button, resp.id, r, resp.hovered(), resp.is_pointer_button_down_on(), tip);
        if resp.clicked() {
            if on {
                self.chat.web_search = false;
            } else {
                match super::config::chat_model(&self.settings).map_err(|e| super::job::error_message(&e)).and_then(|m| availability(&m)) {
                    Ok(s) => {
                        self.chat.web_search = true;
                        if s == Support::Compatible {
                            self.kit.toasts.info(tr("Búsqueda web activada. Con un modelo propio depende de que su servidor la admita."));
                        }
                    }
                    Err(msg) => {
                        self.kit.toasts.error(msg);
                    }
                }
            }
            self.mark(&format!("chat: búsqueda web {}", if self.chat.web_search { "activada" } else { "desactivada" }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_lists_queries_and_results() {
        let src = vec![WebSource { id: "w1".into(), url: "https://www.aemet.es/x?a=1&b=2".into(), title: "AEMET <Madrid>".into() }, WebSource { id: "w2".into(), url: "https://b.example/".into(), title: String::new() }];
        let h = block_html(&["tiempo \"Madrid\"".into()], &src);
        assert!(h.starts_with("<websearch data-query=\"tiempo &quot;Madrid&quot;\""));
        assert!(h.contains("data-done=\"true\""));
        assert!(h.contains("<summary>2 resultados encontrados</summary>"));
        assert!(h.contains("<a href=\"https://www.aemet.es/x?a=1&amp;b=2\">AEMET &lt;Madrid&gt;</a> · aemet.es"));
        assert!(h.contains(">b.example</a>"));
        assert_eq!(block_html(&[], &[]), "");
    }
}
