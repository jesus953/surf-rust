//! Servidor HTTP/SSE falso para las pruebas (copia de `ai/tests/common/mod.rs`): solo 127.0.0.1, puerto aleatorio.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<String> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone())
    }
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).expect("cuerpo JSON")
    }
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// Trozos del cuerpo con la espera previa a cada uno.
    pub parts: Vec<(Duration, Vec<u8>)>,
    pub chunked: bool,
    /// Tras enviar las partes, no cerrar (simula un modelo que sigue pensando).
    pub hang: bool,
    /// Cerrar sin terminar el cuerpo chunked (corte de red).
    pub abort: bool,
}

impl Reply {
    pub fn json(status: u16, body: &str) -> Reply {
        Reply {
            status,
            headers: vec![("Content-Type".into(), "application/json".into())],
            parts: vec![(Duration::ZERO, body.as_bytes().to_vec())],
            chunked: false,
            hang: false,
            abort: false,
        }
    }

    pub fn sse<S: AsRef<str>>(events: &[S]) -> Reply {
        Reply {
            status: 200,
            headers: vec![("Content-Type".into(), "text/event-stream".into())],
            parts: events.iter().map(|e| (Duration::from_millis(2), e.as_ref().as_bytes().to_vec())).collect(),
            chunked: true,
            hang: false,
            abort: false,
        }
    }

    pub fn header(mut self, k: &str, v: &str) -> Reply {
        self.headers.push((k.into(), v.into()));
        self
    }
}

type Handler = dyn Fn(&Recorded, usize) -> Reply + Send + Sync;

pub struct MockServer {
    pub port: u16,
    pub requests: Arc<Mutex<Vec<Recorded>>>,
    /// Momento en que el cliente cerró una conexión colgada.
    pub disconnected: Arc<Mutex<Option<Instant>>>,
    stop: Arc<AtomicBool>,
}

impl MockServer {
    pub fn start(handler: impl Fn(&Recorded, usize) -> Reply + Send + Sync + 'static) -> MockServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let disconnected = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let handler: Arc<Handler> = Arc::new(handler);
        let (r2, d2, s2) = (requests.clone(), disconnected.clone(), stop.clone());
        std::thread::spawn(move || {
            for (n, conn) in listener.incoming().enumerate() {
                if s2.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(conn) = conn else { continue };
                let (h, r, d) = (handler.clone(), r2.clone(), d2.clone());
                std::thread::spawn(move || serve(conn, n, &*h, &r, &d));
            }
        });
        MockServer { port, requests, disconnected, stop }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn recorded(&self) -> Vec<Recorded> {
        self.requests.lock().expect("lock").clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn serve(conn: TcpStream, n: usize, handler: &Handler, requests: &Mutex<Vec<Recorded>>, disconnected: &Mutex<Option<Instant>>) {
    let mut reader = BufReader::new(conn.try_clone().expect("clone"));
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut it = line.split_whitespace();
    let method = it.next().unwrap_or("").to_string();
    let path = it.next().unwrap_or("").to_string();
    let mut headers = Vec::new();
    loop {
        let mut l = String::new();
        if reader.read_line(&mut l).unwrap_or(0) == 0 {
            return;
        }
        let l = l.trim_end().to_string();
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let len = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0u8; len];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let rec = Recorded { method, path, headers, body };
    requests.lock().expect("lock").push(rec.clone());
    let reply = handler(&rec, n);

    let mut w = conn;
    let mut head = format!("HTTP/1.1 {} X\r\n", reply.status);
    for (k, v) in &reply.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if reply.chunked {
        head.push_str("Transfer-Encoding: chunked\r\n");
    } else {
        let total: usize = reply.parts.iter().map(|(_, p)| p.len()).sum();
        head.push_str(&format!("Content-Length: {total}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    if w.write_all(head.as_bytes()).is_err() {
        return;
    }
    for (delay, part) in &reply.parts {
        std::thread::sleep(*delay);
        let res = if reply.chunked {
            w.write_all(format!("{:x}\r\n", part.len()).as_bytes()).and_then(|_| w.write_all(part)).and_then(|_| w.write_all(b"\r\n"))
        } else {
            w.write_all(part)
        };
        if res.is_err() || w.flush().is_err() {
            return;
        }
    }
    if reply.abort {
        return; // se cierra sin el trozo final
    }
    if reply.hang {
        // Espera a que el cliente cierre: read devuelve 0 o error.
        let _ = w.set_read_timeout(Some(Duration::from_secs(10)));
        let mut buf = [0u8; 64];
        let start = Instant::now();
        loop {
            match w.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            if start.elapsed() > Duration::from_secs(10) {
                return;
            }
        }
        *disconnected.lock().expect("lock") = Some(Instant::now());
        return;
    }
    if reply.chunked {
        let _ = w.write_all(b"0\r\n\r\n");
    }
    let _ = w.flush();
}

/// Evento SSE `data:` de OpenAI.
pub fn oa(json: &str) -> String {
    format!("data: {json}\n\n")
}

/// Evento SSE con nombre (Anthropic).
pub fn an(event: &str, json: &str) -> String {
    format!("event: {event}\ndata: {json}\n\n")
}
