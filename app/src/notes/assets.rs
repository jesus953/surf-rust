//! Paquete del editor de notas (`app/assets/editor/`, ver `editor/README.md`) incrustado en el ejecutable y servido
//! por un protocolo propio de wry: `http://surfnote.localhost/…`. Así funciona igual instalado que en desarrollo,
//! sin rutas sueltas. También sirve los recursos de Surf que usan las notas (`/res/<id>` ← `surf://resource/<id>`).
use std::borrow::Cow;
use std::path::{Path, PathBuf};

use wry::http::{Request, Response, StatusCode};

/// Nombre del protocolo (wry lo publica como `http://<nombre>.localhost/`).
pub const SCHEME: &str = "surfnote";
/// Origen de la página del editor.
pub const ORIGIN: &str = "http://surfnote.localhost";
/// Prefijo que se pasa a `surfEditor.setResourceBase`.
pub const RESOURCE_BASE: &str = "http://surfnote.localhost/res/";

const INDEX: &[u8] = include_bytes!("../../assets/editor/index.html");
const JS: &[u8] = include_bytes!("../../assets/editor/editor.js");
const CSS: &[u8] = include_bytes!("../../assets/editor/editor.css");
// La Inter normal es el mismo archivo que ya usa la interfaz (`theme.rs`): el enlazador guarda una sola copia.
const INTER: &[u8] = include_bytes!("../../assets/fonts/Inter-Variable.ttf");
const INTER_ITALIC: &[u8] = include_bytes!("../../assets/editor/fonts/Inter-Variable-Italic.ttf");

fn asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    Some(match path {
        "/" | "/index.html" => (INDEX, "text/html; charset=utf-8"),
        "/editor.js" => (JS, "text/javascript; charset=utf-8"),
        "/editor.css" => (CSS, "text/css; charset=utf-8"),
        "/fonts/Inter-Variable.ttf" => (INTER, "font/ttf"),
        "/fonts/Inter-Variable-Italic.ttf" => (INTER_ITALIC, "font/ttf"),
        _ => return None,
    })
}

/// Tipo de un recurso por sus primeros bytes (los archivos de Surf no llevan extensión).
pub(crate) fn sniff(bytes: &[u8]) -> &'static str {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, 0xFF, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        [b'B', b'M', ..] => "image/bmp",
        _ if bytes.starts_with(b"<svg") || bytes.starts_with(b"<?xml") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

fn reply(status: StatusCode, mime: &str, body: Cow<'static, [u8]>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .body(body)
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(&[][..])))
}

/// Archivo de un recurso de Surf dentro de `<perfil>/sffs_backend/resources`. El id solo puede llevar letras,
/// cifras y guiones: nada de rutas.
pub(crate) fn resource_file(resources: &Path, id: &str) -> Option<PathBuf> {
    let ok = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    ok.then(|| resources.join(id)).filter(|p| p.is_file())
}

/// Manejador del protocolo: el paquete incrustado y, bajo `/res/`, los recursos del perfil (solo lectura).
pub fn handler(resources: PathBuf) -> impl Fn(wry::WebViewId, Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> + Send + Sync + 'static {
    move |_id, req| {
        let path = req.uri().path();
        if let Some((bytes, mime)) = asset(path) {
            return reply(StatusCode::OK, mime, Cow::Borrowed(bytes));
        }
        if let Some(id) = path.strip_prefix("/res/") {
            if let Some(bytes) = resource_file(&resources, id).and_then(|f| std::fs::read(f).ok()) {
                let mime = sniff(&bytes);
                return reply(StatusCode::OK, mime, Cow::Owned(bytes));
            }
        }
        reply(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", Cow::Borrowed(b"no encontrado"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_is_embedded() {
        for p in ["/", "/index.html", "/editor.js", "/editor.css", "/fonts/Inter-Variable.ttf", "/fonts/Inter-Variable-Italic.ttf"] {
            let (bytes, _) = asset(p).expect(p);
            assert!(!bytes.is_empty(), "{p} vacío");
        }
        assert!(asset("/../Cargo.toml").is_none());
        // La página pide exactamente estos archivos (rutas relativas).
        let html = String::from_utf8_lossy(INDEX);
        assert!(html.contains("href=\"editor.css\"") && html.contains("src=\"editor.js\""));
    }

    #[test]
    fn resource_ids_cannot_escape() {
        let dir = std::env::temp_dir();
        assert!(resource_file(&dir, "..").is_none());
        assert!(resource_file(&dir, "a/b").is_none());
        assert!(resource_file(&dir, "a\\b").is_none());
        assert!(resource_file(&dir, "").is_none());
    }
}
