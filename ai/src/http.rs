//! Cliente HTTP/1.1 mínimo y bloqueante (rustls + ring para HTTPS).
//!
//! Lo justo para las APIs de modelos y YouTube: una petición por conexión (`Connection: close`),
//! cuerpos `Content-Length`, `chunked` o hasta el cierre, sin compresión ni redirecciones. La
//! cancelación ([`CancelToken`]) cierra el socket desde otro hilo, así que una lectura bloqueada
//! vuelve al momento y el servidor ve la conexión cerrada (deja de generar y de cobrar).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::error::{AiError, AiErrorKind};

/// Token de cancelación compartible entre hilos. Clonarlo comparte el mismo estado.
#[derive(Clone, Default)]
pub struct CancelToken {
    inner: Arc<CancelInner>,
}

#[derive(Default)]
struct CancelInner {
    cancelled: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Cancela: marca el token y cierra la conexión en curso, si la hay.
    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::SeqCst);
        if let Ok(mut s) = self.inner.socket.lock() {
            if let Some(sock) = s.take() {
                let _ = sock.shutdown(Shutdown::Both);
            }
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::SeqCst)
    }

    /// Registra el socket de la petición en curso (si ya estaba cancelado, lo cierra).
    fn attach(&self, sock: &TcpStream) {
        let Ok(clone) = sock.try_clone() else { return };
        if let Ok(mut s) = self.inner.socket.lock() {
            if self.is_cancelled() {
                let _ = clone.shutdown(Shutdown::Both);
            } else {
                *s = Some(clone);
            }
        }
    }

    fn detach(&self) {
        if let Ok(mut s) = self.inner.socket.lock() {
            s.take();
        }
    }

    /// Espera `d` o hasta que se cancele. Devuelve `false` si se canceló.
    pub(crate) fn sleep(&self, d: Duration) -> bool {
        let step = Duration::from_millis(50);
        let mut left = d;
        while !left.is_zero() {
            if self.is_cancelled() {
                return false;
            }
            let s = left.min(step);
            std::thread::sleep(s);
            left -= s;
        }
        !self.is_cancelled()
    }
}

impl std::fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CancelToken(cancelled: {})", self.is_cancelled())
    }
}

/// URL `http(s)://host[:puerto]/ruta?consulta`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Url {
    pub https: bool,
    pub host: String,
    pub port: u16,
    /// Ruta con la consulta, empieza por `/`.
    pub path: String,
}

impl Url {
    pub fn parse(url: &str) -> Result<Url, AiError> {
        let bad = || AiError::new(AiErrorKind::Config, format!("URL no válida: {url}"));
        let url = url.trim();
        let (https, rest) = if let Some(r) = strip_prefix_ci(url, "https://") {
            (true, r)
        } else if let Some(r) = strip_prefix_ci(url, "http://") {
            (false, r)
        } else {
            return Err(bad());
        };
        let (authority, path) = match rest.find(['/', '?']) {
            Some(i) if rest.as_bytes()[i] == b'/' => (&rest[..i], rest[i..].to_string()),
            Some(i) => (&rest[..i], format!("/{}", &rest[i..])),
            None => (rest, "/".to_string()),
        };
        // Sin credenciales en la URL.
        if authority.is_empty() || authority.contains('@') {
            return Err(bad());
        }
        let default_port = if https { 443 } else { 80 };
        let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
            // IPv6 literal.
            let end = stripped.find(']').ok_or_else(bad)?;
            let host = &stripped[..end];
            let after = &stripped[end + 1..];
            let port = match after.strip_prefix(':') {
                Some(p) => p.parse().map_err(|_| bad())?,
                None if after.is_empty() => default_port,
                None => return Err(bad()),
            };
            (host.to_string(), port)
        } else {
            match authority.rsplit_once(':') {
                Some((h, p)) => (h.to_string(), p.parse().map_err(|_| bad())?),
                None => (authority.to_string(), default_port),
            }
        };
        if host.is_empty() {
            return Err(bad());
        }
        Ok(Url { https, host: host.to_ascii_lowercase(), port, path })
    }

    fn host_header(&self) -> String {
        let default = if self.https { 443 } else { 80 };
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == default {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    (s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix)).then(|| &s[prefix.len()..])
}

/// Tiempos de espera.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Timeouts {
    pub connect: Duration,
    /// Máximo sin recibir ni un byte (los modelos que razonan pueden callar un buen rato).
    pub idle: Duration,
}

pub(crate) struct Request<'a> {
    pub method: &'a str,
    pub url: &'a Url,
    pub headers: Vec<(&'a str, String)>,
    pub body: &'a [u8],
}

enum Conn {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(s) => s.read(buf),
            Conn::Tls(s) => match s.read(buf) {
                // Muchos servidores cierran sin `close_notify`: se trata como fin del cuerpo.
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(0),
                r => r,
            },
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Conn::Plain(s) => s.write(buf),
            Conn::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Conn::Plain(s) => s.flush(),
            Conn::Tls(s) => s.flush(),
        }
    }
}

/// Respuesta con el cuerpo aún sin leer.
pub(crate) struct Response {
    pub status: u16,
    headers: Vec<(String, String)>,
    body: Body,
    cancel: CancelToken,
}

enum Framing {
    Length(u64),
    Chunked { left: u64, done: bool },
    UntilClose,
}

struct Body {
    reader: BufReader<Conn>,
    framing: Framing,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn content_type(&self) -> String {
        self.header("content-type").unwrap_or("").to_ascii_lowercase()
    }

    /// `retry-after` (segundos o `retry-after-ms`).
    pub fn retry_after(&self) -> Option<Duration> {
        if let Some(ms) = self.header("retry-after-ms").and_then(|v| v.trim().parse::<f64>().ok()) {
            return Some(Duration::from_millis(ms.max(0.0) as u64));
        }
        self.header("retry-after").and_then(|v| v.trim().parse::<f64>().ok()).map(|s| Duration::from_millis((s.max(0.0) * 1000.0) as u64))
    }

    /// Lee el cuerpo entero (hasta `limit` bytes).
    pub fn read_all(&mut self, limit: usize) -> Result<Vec<u8>, AiError> {
        let mut out = Vec::new();
        let mut buf = [0u8; 16 * 1024];
        loop {
            let n = self.read_chunk(&mut buf)?;
            if n == 0 {
                break;
            }
            if out.len() + n > limit {
                out.extend_from_slice(&buf[..limit - out.len()]);
                break;
            }
            out.extend_from_slice(&buf[..n]);
        }
        Ok(out)
    }

    /// Lee el siguiente trozo del cuerpo; 0 = fin.
    pub fn read_chunk(&mut self, buf: &mut [u8]) -> Result<usize, AiError> {
        let cancel = self.cancel.clone();
        self.body.read(buf).map_err(|e| io_error(e, &cancel))
    }
}

impl Drop for Response {
    fn drop(&mut self) {
        self.cancel.detach();
    }
}

impl Body {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match &mut self.framing {
            Framing::Length(left) => {
                if *left == 0 {
                    return Ok(0);
                }
                let max = (*left).min(buf.len() as u64) as usize;
                let n = self.reader.read(&mut buf[..max])?;
                if n == 0 {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "cuerpo incompleto"));
                }
                *left -= n as u64;
                Ok(n)
            }
            Framing::UntilClose => self.reader.read(buf),
            Framing::Chunked { left, done } => {
                if *done {
                    return Ok(0);
                }
                if *left == 0 {
                    let line = read_line(&mut self.reader)?;
                    let size_txt = line.split(';').next().unwrap_or("").trim();
                    let size = u64::from_str_radix(size_txt, 16)
                        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "tamaño de trozo no válido"))?;
                    if size == 0 {
                        // Cabeceras finales hasta la línea vacía.
                        loop {
                            let l = read_line(&mut self.reader)?;
                            if l.is_empty() {
                                break;
                            }
                        }
                        *done = true;
                        return Ok(0);
                    }
                    *left = size;
                }
                let max = (*left).min(buf.len() as u64) as usize;
                let n = self.reader.read(&mut buf[..max])?;
                if n == 0 {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "trozo incompleto"));
                }
                *left -= n as u64;
                if *left == 0 {
                    let l = read_line(&mut self.reader)?;
                    if !l.is_empty() {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "falta CRLF tras el trozo"));
                    }
                }
                Ok(n)
            }
        }
    }
}

/// Línea sin `\r\n` (máximo 64 KiB).
fn read_line<R: BufRead>(r: &mut R) -> io::Result<String> {
    let mut raw = Vec::new();
    let n = r.by_ref().take(64 * 1024).read_until(b'\n', &mut raw)?;
    if n == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "conexión cerrada"));
    }
    while matches!(raw.last(), Some(b'\n' | b'\r')) {
        raw.pop();
    }
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

/// Configuración TLS compartida: raíces de Mozilla y *ring* (se evita aws-lc a propósito: no hace
/// falta NASM ni CMake para compilar en Windows).
#[allow(deprecated)] // `ring::default_provider` está marcado obsoleto solo por no traer post-cuántica.
fn tls_config() -> Result<Arc<rustls::ClientConfig>, AiError> {
    static CONFIG: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let builder = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?;
            let mut cfg = builder.with_root_certificates(roots).with_no_client_auth();
            cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
            Ok(Arc::new(cfg))
        })
        .clone()
        .map_err(|e| AiError::new(AiErrorKind::Config, format!("TLS: {e}")))
}

fn io_error(e: io::Error, cancel: &CancelToken) -> AiError {
    if cancel.is_cancelled() {
        return AiError::cancelled();
    }
    let kind = match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => AiErrorKind::Timeout,
        io::ErrorKind::InvalidData => AiErrorKind::Protocol,
        _ => AiErrorKind::Network,
    };
    AiError::new(kind, e.to_string())
}

/// Envía la petición y lee el estado y las cabeceras.
pub(crate) fn send(req: &Request<'_>, timeouts: Timeouts, cancel: &CancelToken) -> Result<Response, AiError> {
    if cancel.is_cancelled() {
        return Err(AiError::cancelled());
    }
    let url = req.url;
    let addrs: Vec<_> = (url.host.as_str(), url.port)
        .to_socket_addrs()
        .map_err(|e| if cancel.is_cancelled() { AiError::cancelled() } else { AiError::new(AiErrorKind::Network, format!("no se resuelve {}: {e}", url.host)) })?
        .collect();
    let mut last_err = None;
    let mut sock = None;
    for addr in addrs {
        if cancel.is_cancelled() {
            return Err(AiError::cancelled());
        }
        match TcpStream::connect_timeout(&addr, timeouts.connect) {
            Ok(s) => {
                sock = Some(s);
                break;
            }
            Err(e) => last_err = Some(e),
        }
    }
    let sock = match sock {
        Some(s) => s,
        None => {
            let e = last_err.unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, "sin direcciones"));
            let mut err = io_error(e, cancel);
            if err.kind == AiErrorKind::Timeout {
                err.kind = AiErrorKind::Network;
            }
            return Err(err);
        }
    };
    let _ = sock.set_nodelay(true);
    let _ = sock.set_read_timeout(Some(timeouts.idle));
    let _ = sock.set_write_timeout(Some(timeouts.idle));
    cancel.attach(&sock);
    let res = exchange(req, sock, cancel);
    if res.is_err() {
        cancel.detach();
    }
    res
}

fn exchange(req: &Request<'_>, sock: TcpStream, cancel: &CancelToken) -> Result<Response, AiError> {
    let url = req.url;
    let mut conn = if url.https {
        let name = rustls::pki_types::ServerName::try_from(url.host.clone())
            .map_err(|_| AiError::new(AiErrorKind::Config, format!("nombre de servidor no válido: {}", url.host)))?;
        let tls = rustls::ClientConnection::new(tls_config()?, name)
            .map_err(|e| AiError::new(AiErrorKind::Network, format!("TLS: {e}")))?;
        Conn::Tls(Box::new(rustls::StreamOwned::new(tls, sock)))
    } else {
        Conn::Plain(sock)
    };

    let mut head = format!("{} {} HTTP/1.1\r\nHost: {}\r\n", req.method, url.path, url.host_header());
    let has = |name: &str| req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    if !has("user-agent") {
        head.push_str("User-Agent: surf-rust\r\n");
    }
    if !has("accept-encoding") {
        head.push_str("Accept-Encoding: identity\r\n");
    }
    head.push_str("Connection: close\r\n");
    for (k, v) in &req.headers {
        if v.contains(['\r', '\n']) {
            return Err(AiError::new(AiErrorKind::Config, format!("cabecera no válida: {k}")));
        }
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    if !req.body.is_empty() || req.method != "GET" {
        head.push_str(&format!("Content-Length: {}\r\n", req.body.len()));
    }
    head.push_str("\r\n");
    let mut out = head.into_bytes();
    out.extend_from_slice(req.body);
    conn.write_all(&out).and_then(|_| conn.flush()).map_err(|e| tls_or_io(e, cancel))?;

    let mut reader = BufReader::with_capacity(16 * 1024, conn);
    let status_line = read_line(&mut reader).map_err(|e| tls_or_io(e, cancel))?;
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or("");
    let status: u16 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    if !version.starts_with("HTTP/1.") || status < 100 {
        return Err(AiError::new(AiErrorKind::Protocol, "respuesta HTTP no válida"));
    }
    let mut headers = Vec::new();
    loop {
        let line = read_line(&mut reader).map_err(|e| io_error(e, cancel))?;
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
        if headers.len() > 200 {
            return Err(AiError::new(AiErrorKind::Protocol, "demasiadas cabeceras"));
        }
    }
    let get = |n: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.to_ascii_lowercase());
    let framing = if req.method == "HEAD" || status == 204 || status == 304 {
        Framing::Length(0)
    } else if get("transfer-encoding").is_some_and(|v| v.contains("chunked")) {
        Framing::Chunked { left: 0, done: false }
    } else if let Some(len) = get("content-length").and_then(|v| v.parse::<u64>().ok()) {
        Framing::Length(len)
    } else {
        Framing::UntilClose
    };
    if (100..200).contains(&status) {
        return Err(AiError::new(AiErrorKind::Protocol, "respuesta 1xx inesperada"));
    }
    Ok(Response { status, headers, body: Body { reader, framing }, cancel: cancel.clone() })
}

fn tls_or_io(e: io::Error, cancel: &CancelToken) -> AiError {
    let mut err = io_error(e, cancel);
    if err.kind == AiErrorKind::Protocol {
        // Fallo del apretón TLS (certificado, versión...): para el usuario es un problema de conexión.
        err.kind = AiErrorKind::Network;
    }
    err
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_urls() {
        let u = Url::parse("https://api.openai.com/v1/chat/completions").expect("url");
        assert_eq!((u.https, u.host.as_str(), u.port, u.path.as_str()), (true, "api.openai.com", 443, "/v1/chat/completions"));
        let u = Url::parse("http://127.0.0.1:8080").expect("url");
        assert_eq!((u.https, u.port, u.path.as_str(), u.host_header()), (false, 8080, "/", "127.0.0.1:8080".to_string()));
        let u = Url::parse("HTTP://[::1]:9000/x?y=1").expect("url");
        assert_eq!((u.host.as_str(), u.port, u.path.as_str(), u.host_header()), ("::1", 9000, "/x?y=1", "[::1]:9000".to_string()));
        let u = Url::parse("http://localhost?q=1").expect("url");
        assert_eq!(u.path, "/?q=1");
        assert!(Url::parse("ftp://x").is_err());
        assert!(Url::parse("http://user:pw@host/").is_err());
        assert!(Url::parse("http://:80/").is_err());
    }
}
