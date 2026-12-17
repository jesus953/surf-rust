//! Utilidades de URL equivalentes a las del renderer de Surf.

use url::Url;

/// Host de una URL (`https://www.example.com/x` → `www.example.com`). Es el valor de la etiqueta `hostname`.
pub fn hostname(uri: &str) -> Option<String> {
    Url::parse(uri)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
}

/// Quita `http(s)://`, `www.` y las barras finales, como `U()` del renderer.
fn strip_scheme_www(s: &str) -> &str {
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let s = s.strip_prefix("www.").unwrap_or(s);
    s.trim_end_matches('/')
}

/// Host sin `www.` (`https://www.example.com/x` → `example.com`).
pub fn hostname_without_www(uri: &str) -> Option<String> {
    hostname(uri).map(|h| strip_scheme_www(&h).to_string())
}

/// ¿Parece una dirección web para Surf? Réplica de la expresión
/// `^(?:https?:\/\/)?(?:[\w-]+\.)+[a-zA-Z]{2,}(?:\/[^\s]*)?$` (sin puerto, sin `?` pegado al host).
pub fn looks_like_web_url(s: &str) -> bool {
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    if path.chars().any(char::is_whitespace) {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let word = |l: &str| {
        !l.is_empty()
            && l.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    let (tld, others) = labels.split_last().expect("al menos dos etiquetas");
    others.iter().all(|l| word(l)) && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())
}

/// Normaliza una URL como lo hace Surf antes de guardarla en la etiqueta `canonicalUrl`: fuerza `https`,
/// quita `www.` y la barra final, y reduce los vídeos de YouTube a `…/watch?v=<id>` y las páginas de Notion a su id.
/// Devuelve `None` si Surf no la considera una dirección web (entonces Surf guarda el valor tal cual).
pub fn normalize_canonical_url(input: &str) -> Option<String> {
    if !looks_like_web_url(input) {
        return None;
    }
    let upgraded = if !input.starts_with("http") {
        format!("https://{input}")
    } else {
        match Url::parse(input) {
            Ok(u) if u.scheme() == "http" => u.as_str().replacen("http:", "https:", 1),
            Ok(_) => input.to_string(),
            Err(_) => input.to_string(),
        }
    };
    let mut url = Url::parse(&upgraded).ok()?;
    let host = strip_scheme_www(url.host_str().unwrap_or("")).to_string();
    if host == "notion.so" {
        let path = url.path().to_string();
        let segments: Vec<&str> = path.split('/').collect();
        if let Some(last) = segments.last() {
            if let Some((_, id)) = last.rsplit_once('-') {
                if id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit()) {
                    let first = segments.get(1).copied().unwrap_or("");
                    url.set_path(&format!("{first}/{id}"));
                    let _ = url.set_host(Some("notion.so"));
                }
            }
        }
    } else if host == "youtube.com" && url.path().starts_with("/watch") {
        let video = url
            .query_pairs()
            .find(|(k, _)| k == "v")
            .map(|(_, v)| v.into_owned());
        if let Some(v) = video {
            url.set_path("/watch");
            url.set_query(None);
            url.query_pairs_mut().append_pair("v", &v);
        }
    }
    let stripped = strip_scheme_www(url.as_str());
    Some(format!("{}://{}", url.scheme(), stripped))
}

/// Clave con la que Surf decide si dos URL son «la misma página» (para no repetir entradas de historial ni
/// marcadores): la forma canónica de [`normalize_canonical_url`] o, si no es una dirección web, la URL tal cual.
pub fn page_key(url: &str) -> String {
    normalize_canonical_url(url).unwrap_or_else(|| url.to_string())
}

/// `true` si Surf consideraría que las dos URL son la misma página (ver [`page_key`]).
pub fn same_page(a: &str, b: &str) -> bool {
    page_key(a) == page_key(b)
}

/// URL del favicon que usa Surf para un host (servicio de Google, 48 px).
pub fn favicon_url(host: &str) -> String {
    format!("https://www.google.com/s2/favicons?domain={host}&sz=48")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonica() {
        assert_eq!(
            normalize_canonical_url("https://www.example.com/a/b/").as_deref(),
            Some("https://example.com/a/b")
        );
        assert_eq!(
            normalize_canonical_url("http://example.com").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            normalize_canonical_url("example.com/x?y=1").as_deref(),
            Some("https://example.com/x?y=1")
        );
        assert_eq!(
            normalize_canonical_url("https://www.youtube.com/watch?v=abc123&t=10s").as_deref(),
            Some("https://youtube.com/watch?v=abc123")
        );
        assert_eq!(normalize_canonical_url("surf://resource/x"), None);
        assert_eq!(normalize_canonical_url("https://localhost:3000/x"), None);
        assert_eq!(hostname("https://www.google.com/search?q=a").as_deref(), Some("www.google.com"));
        assert_eq!(hostname_without_www("https://www.google.com/").as_deref(), Some("google.com"));
        assert_eq!(hostname("no es una url"), None);
        assert!(same_page("http://www.example.com/a/", "https://example.com/a"));
        assert!(!same_page("https://example.com/a#x", "https://example.com/a"));
    }
}
