//! «Limpieza automática de nombres de archivo» (Ajustes → Avanzado, `cleanup_filenames`): al guardar un archivo en
//! Mis cosas Surf pide a la IA un nombre legible (`cleanupTitle`, prompt `filename_cleanup` con `$DATE`) y, si llega,
//! lo pone como nombre del recurso. Con el parche 29g del usuario, 4,5 s después se vuelve a poner si algo lo pisó con
//! el nombre original. Aquí: la llamada (en un hilo, nunca en el de la interfaz) con `surf-ai`, y la regla de cuándo
//! aplicar el resultado. Las pruebas usan un servidor falso en 127.0.0.1: nunca se llama a un modelo de verdad.
use std::sync::mpsc::Sender;

use surf_ai::{prompts, time::UtcTime, ChatClient, ChatRequest, ProviderConfig};

use crate::settings::model::Settings;

/// Proveedor y modelo para la tarea `FilenameCleanup`: nivel «standard» por la regla `getMatchingModel` de Surf, con
/// la misma resolución que el chat (claves de Ajustes, clave heredada, modelos propios). Al proveedor se le manda el
/// nombre de API del modelo (`custom_model_name` en los propios, no su id interno). `None` si no hay clave.
pub fn provider_for(s: &Settings) -> Option<(ProviderConfig, String)> {
    let m = crate::chat::config::standard_model(s)?;
    let cfg = m.provider_config().ok()?;
    Some((cfg, m.api_model_id()))
}

/// Limpia la salida del modelo: una línea, sin comillas ni prefijos, con longitud razonable.
pub fn tidy(output: &str) -> Option<String> {
    let line = prompts::strip_think(output).lines().map(str::trim).find(|l| !l.is_empty())?.to_owned();
    let t = line.trim_matches(|c: char| c == '"' || c == '\'' || c == '«' || c == '»' || c == '`').trim();
    let t = t.strip_prefix("Title:").or_else(|| t.strip_prefix("Output:")).unwrap_or(t).trim();
    (!t.is_empty() && t.chars().count() <= 200).then(|| t.to_owned())
}

/// Llamada bloqueante (llamar desde un hilo). `input` = nombre actual (título o nombre del archivo), `context` = URL.
pub fn clean_title(cfg: &ProviderConfig, model: &str, input: &str, context: Option<&str>) -> Option<String> {
    let msgs = prompts::filename_cleanup_messages(input, context, UtcTime::now());
    let req = ChatRequest::new(model, msgs).with_max_output_tokens(200);
    let done = ChatClient::default().complete(cfg, &req).ok()?;
    tidy(&done.text)
}

/// Resultado que vuelve al hilo de la interfaz.
#[derive(Debug, Clone)]
pub struct Cleaned {
    pub resource_id: String,
    /// Nombre con el que se guardó (si el usuario lo cambió mientras tanto, no se pisa).
    pub original: String,
    pub cleaned: String,
}

/// Lanza la limpieza en segundo plano si el ajuste está activo y hay proveedor. Devuelve `false` si no se lanzó.
pub fn spawn(settings: &Settings, resource_id: &str, original: &str, url: &str, tx: Sender<Cleaned>, repaint: egui::Context) -> bool {
    if !settings.cleanup_filenames() || original.trim().is_empty() {
        return false;
    }
    let Some((cfg, model)) = provider_for(settings) else { return false };
    let (rid, orig, url) = (resource_id.to_owned(), original.to_owned(), url.to_owned());
    std::thread::Builder::new()
        .name("surf-limpieza-nombre".into())
        .spawn(move || {
            let ctx = (!url.is_empty()).then_some(url.as_str());
            if let Some(cleaned) = clean_title(&cfg, &model, &orig, ctx) {
                if cleaned != orig {
                    let _ = tx.send(Cleaned { resource_id: rid, original: orig, cleaned });
                    repaint.request_repaint();
                }
            }
        })
        .is_ok()
}

/// Regla de Surf (parche 29g) para aplicar el nombre limpio: solo si el nombre actual sigue siendo el original, está
/// vacío o es la propia URL (nunca pisa un título que el usuario haya puesto a mano entretanto).
pub fn should_apply(current: &str, c: &Cleaned, url: &str) -> bool {
    current.is_empty() || current == c.original || (!url.is_empty() && current == url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Servidor HTTP falso compatible con OpenAI: responde una vez con `body` y devuelve lo que recibió.
    fn mock(body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            // Cabeceras + cuerpo (Content-Length).
            loop {
                let n = s.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(i) = text.find("\r\n\r\n") {
                    let len = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                    if buf.len() >= i + 4 + len {
                        break;
                    }
                }
            }
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
            s.write_all(resp.as_bytes()).unwrap();
            String::from_utf8_lossy(&buf).to_string()
        });
        (format!("http://127.0.0.1:{port}/v1"), h)
    }

    #[test]
    fn cleans_with_mock_server() {
        let (url, h) = mock(r#"{"id":"x","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":"\"Informe anual 2026\""},"finish_reason":"stop"}]}"#);
        let cfg = ProviderConfig::custom(url, "");
        let out = clean_title(&cfg, "modelo-falso", "inf_anual-2026_v3_FINAL.pdf", Some("https://example.com/f.pdf"));
        let req = h.join().unwrap();
        assert_eq!(out.as_deref(), Some("Informe anual 2026"));
        // Se mandó el prompt de Surf con la entrada y el contexto.
        assert!(req.contains("inf_anual-2026_v3_FINAL.pdf"));
        assert!(req.contains("https://example.com/f.pdf"));
        assert!(req.contains("modelo-falso"));
    }

    #[test]
    fn tidy_and_apply_rule() {
        assert_eq!(tidy("  \n«Hola mundo»\nmás").as_deref(), Some("Hola mundo"));
        assert_eq!(tidy("<think>x</think>Title: Algo").as_deref(), Some("Algo"));
        assert_eq!(tidy("   "), None);
        let c = Cleaned { resource_id: "r".into(), original: "a_b.pdf".into(), cleaned: "A b".into() };
        assert!(should_apply("a_b.pdf", &c, "https://x/a_b.pdf"));
        assert!(should_apply("", &c, ""));
        assert!(should_apply("https://x/a_b.pdf", &c, "https://x/a_b.pdf"));
        assert!(!should_apply("Puesto a mano", &c, "https://x/a_b.pdf"));
    }

    #[test]
    fn custom_model_sends_its_api_name_not_its_id() {
        let mut s = Settings::default();
        s.settings.selected_model = "id-interno".into();
        s.settings.model_settings = vec![crate::settings::model::ModelSetting { id: "id-interno".into(), label: "Local".into(), provider: "custom".into(), provider_url: "http://127.0.0.1:9/v1".into(), custom_model_name: "modelo-api".into(), ..Default::default() }];
        let (_, model) = provider_for(&s).expect("modelo propio sin clave = válido");
        assert_eq!(model, "modelo-api");
    }

    #[test]
    fn no_provider_without_key() {
        let s = Settings::default();
        assert!(provider_for(&s).is_none());
    }
}
