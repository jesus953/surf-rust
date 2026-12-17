//! Historial de Surf (`history_entries` de `surf-store`) y sugerencias de la barra de comandos.
//!
//! Escritura como Surf (spec 20, C.11): 500 ms después del último cambio de URL de una pestaña se apunta una
//! navegación, salvo que sea «la misma página» que su entrada actual (`surf_store::urls::same_page`: https, sin `www.`
//! ni `/` final, YouTube por `?v=`, Notion por id). Cada pestaña lleva su pila (como `historyStackIds`): volver a la
//! entrada anterior o a la siguiente es atrás/adelante y no apunta nada; navegar tras ir atrás corta la pila.
//! El título que llega después se guarda en la entrada actual. Las búsquedas de la barra apuntan `Search`.
//! A diferencia de Surf, no se guardan `about:`, páginas de extensiones ni las vistas internas (editor de notas).
//!
//! Todo lo que toca SQLite va en un hilo propio: la interfaz no espera nunca a la base de datos.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use surf_store::{urls, HistoryEntry, Store};

use crate::web::TabId;

/// Retardo de Surf antes de escribir una navegación.
pub const WRITE_DELAY: Duration = Duration::from_millis(500);
/// Ventana de las sugerencias (días), como Surf.
pub const SUGGEST_DAYS: i64 = 90;
const STACK_MAX: usize = 100;

/// URL que no se guardan nunca en el historial.
pub fn excluded(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    if u.is_empty() {
        return true;
    }
    const SCHEMES: [&str; 12] = ["about:", "edge:", "chrome:", "chrome-extension:", "extension:", "devtools:", "javascript:", "data:", "blob:", "view-source:", "surf:", "chrome-error:"];
    if SCHEMES.iter().any(|s| u.starts_with(s)) {
        return true;
    }
    // Vistas internas de la aplicación servidas por protocolos propios de wry (`http://<nombre>.localhost/`).
    let host = urls::hostname(&u).unwrap_or_default();
    host.ends_with(".localhost") && host != "localhost"
}

/// Pila de una pestaña: entradas (id en la base, URL) y la actual.
#[derive(Default, Debug, Clone)]
pub struct Stack {
    pub entries: Vec<(Option<String>, String)>,
    pub index: usize,
}

/// Qué hacer con una URL nueva de una pestaña.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// La misma página que la actual (recarga, ancla equivalente, `www.`…): nada.
    Same,
    /// Atrás o adelante a una entrada que ya está en la pila: se mueve el índice, no se apunta.
    Moved,
    /// Navegación nueva: se apunta (y se corta lo que hubiera por delante).
    Record,
    /// URL excluida.
    Skip,
}

impl Stack {
    /// Decide y aplica el paso (sin escribir en la base: el id lo pone quien escribe con `set_current_id`).
    pub fn step(&mut self, url: &str) -> Step {
        if excluded(url) {
            return Step::Skip;
        }
        if let Some((_, cur)) = self.entries.get(self.index) {
            if urls::same_page(cur, url) {
                return Step::Same;
            }
        }
        if self.index > 0 && self.entries.get(self.index - 1).is_some_and(|(_, u)| urls::same_page(u, url)) {
            self.index -= 1;
            return Step::Moved;
        }
        if self.entries.get(self.index + 1).is_some_and(|(_, u)| urls::same_page(u, url)) {
            self.index += 1;
            return Step::Moved;
        }
        if !self.entries.is_empty() {
            self.entries.truncate(self.index + 1);
        }
        self.entries.push((None, url.to_owned()));
        if self.entries.len() > STACK_MAX {
            self.entries.remove(0);
        }
        self.index = self.entries.len() - 1;
        Step::Record
    }

    /// Una pestaña restaurada: su URL ya es la entrada actual (sin id conocido).
    pub fn seed(url: &str) -> Self {
        Self { entries: vec![(None, url.to_owned())], index: 0 }
    }

    pub fn current_id(&self) -> Option<&str> {
        self.entries.get(self.index).and_then(|(id, _)| id.as_deref())
    }

    pub fn set_current_id(&mut self, id: String) {
        if let Some(e) = self.entries.get_mut(self.index) {
            e.0 = Some(id);
        }
    }
}

/// Una sugerencia de la barra de comandos: texto que se ve y adónde lleva.
#[derive(Debug, Clone, PartialEq)]
pub struct Sugg {
    pub name: String,
    pub url: String,
}

/// Sugerencias del historial para un texto.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Suggestions {
    pub q: String,
    /// «Hostname»: la entrada más reciente cuyo host empieza por el texto.
    pub host: Option<Sugg>,
    /// «History»: hasta 5, sin la que repita la de «Hostname».
    pub history: Vec<Sugg>,
}

/// URL sin `http(s)://`, sin `www.` y sin `/` final (el nombre de la sugerencia «Hostname» de Surf).
pub fn bare_url(url: &str) -> String {
    let s = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let s = s.strip_prefix("www.").unwrap_or(s);
    s.strip_suffix('/').unwrap_or(s).to_owned()
}

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        s.chars().take(n).collect::<String>() + "…"
    } else {
        s.to_owned()
    }
}

/// Arma las sugerencias como Surf a partir de lo que devuelve la base (ver `search_history*` de `surf-store`).
pub fn build(q: &str, host: &[HistoryEntry], hist: &[HistoryEntry]) -> Suggestions {
    let usable = |e: &&HistoryEntry| e.url.as_deref().is_some_and(|u| !excluded(u));
    let host = host.iter().find(usable).map(|e| {
        let url = e.url.clone().unwrap_or_default();
        Sugg { name: bare_url(&url), url }
    });
    let picked: Vec<&HistoryEntry> = hist
        .iter()
        .filter(usable)
        .filter(|e| host.as_ref().is_none_or(|h| !urls::same_page(&h.url, e.url.as_deref().unwrap_or_default())))
        .take(5)
        .collect();
    let history = picked
        .iter()
        .map(|e| {
            let url = e.url.clone().unwrap_or_default();
            let title = e.title.clone().unwrap_or_default();
            let twins = picked.iter().filter(|o| o.title.as_deref().unwrap_or_default() == title).count();
            let name = if title.trim().is_empty() {
                bare_url(&url)
            } else if twins > 1 {
                format!("{}  —  {}", cut(&title, 25), cut(&bare_url(&url), 15))
            } else {
                title
            };
            Sugg { name, url }
        })
        .collect();
    Suggestions { q: q.to_owned(), host, history }
}

/// Secciones de la barra de comandos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Navigate,
    Search,
    Hostname,
    OpenTabs,
    History,
}

/// ¿Navegar o buscar? (spec 20, D): localhost/IP, algo con esquema que `new URL()` aceptaría, o forma de dominio.
pub fn is_navigation(q: &str) -> bool {
    let q = q.trim();
    if q.is_empty() || q.contains(char::is_whitespace) {
        return false;
    }
    let lower = q.to_ascii_lowercase();
    if lower.starts_with("localhost") || lower.starts_with("127.0.0.1") {
        return true;
    }
    if let Some((scheme, rest)) = q.split_once(':') {
        let valid = !scheme.is_empty() && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
        // «ejemplo.com:8080» no es un esquema; «about:blank», «foo:bar», «https://…» sí.
        if valid && !scheme.contains('.') && !rest.is_empty() {
            return true;
        }
    }
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")).unwrap_or(&lower);
    let host = rest.split('/').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2
        && labels[..labels.len() - 1].iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-'))
        && labels.last().is_some_and(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic()))
}

/// Filas de la barra en el orden en que Surf las enseña y la que queda seleccionada al teclear.
///
/// Surf mete las secciones en este orden: `Navigate|Search, Browser Commands, Open Tabs, Hostname, Context,
/// Suggestion, Resource, History`, y luego las ordena (orden estable) por la prioridad de visualización más alta de
/// cada una: Navigate/Search y Hostname ALTA, Open Tabs NORMAL, History BAJA. La seleccionada es la primera con la
/// prioridad de selección máxima: Navigate y Hostname MÁXIMA, Search ALTA, Open Tabs NORMAL.
pub fn layout(q: &str, host: bool, tabs: usize, hist: usize) -> (Vec<(Section, usize)>, usize) {
    if q.trim().is_empty() {
        return (Vec::new(), 0);
    }
    let first = if is_navigation(q) { Section::Navigate } else { Section::Search };
    // (sección, filas, prioridad de visualización, de selección)
    let groups = [(first, 1, 2, if first == Section::Navigate { 3 } else { 2 }), (Section::OpenTabs, tabs.min(5), 1, 1), (Section::Hostname, host as usize, 2, 3), (Section::History, hist.min(5), 0, 0)];
    let mut groups: Vec<_> = groups.into_iter().filter(|g| g.1 > 0).collect();
    groups.sort_by(|a, b| b.2.cmp(&a.2));
    let mut rows = Vec::new();
    let mut best = (0usize, -1i32);
    for (s, n, _, sel) in groups {
        for k in 0..n {
            if sel > best.1 {
                best = (rows.len(), sel);
            }
            rows.push((s, k));
        }
    }
    (rows, best.0)
}

enum Cmd {
    Seed(TabId, String),
    Nav(TabId, String, Option<String>),
    Title(TabId, String),
    Search(String),
    Suggest(u64, String),
    Retain(HashSet<TabId>),
    Flush(Sender<()>),
}

enum Out {
    Wrote,
    Suggest(u64, Suggestions),
}

/// Lado de la interfaz: cola de escrituras con retardo y últimas sugerencias.
pub struct History {
    tx: Sender<Cmd>,
    rx: Receiver<Out>,
    pending: HashMap<TabId, (String, Option<String>, Instant)>,
    seq: u64,
    asked: String,
    pub last: Option<Suggestions>,
}

impl History {
    pub fn start(profile: &Path, repaint: egui::Context) -> Self {
        let (tx, crx) = channel::<Cmd>();
        let (otx, rx) = channel::<Out>();
        let profile = profile.to_owned();
        let _ = std::thread::Builder::new().name("surf-historial".into()).spawn(move || worker(profile, crx, otx, repaint));
        Self { tx, rx, pending: HashMap::new(), seq: 0, asked: String::new(), last: None }
    }

    pub fn seed(&mut self, id: TabId, url: &str) {
        let _ = self.tx.send(Cmd::Seed(id, url.to_owned()));
    }

    pub fn url_changed(&mut self, id: TabId, url: &str) {
        self.pending.insert(id, (url.to_owned(), None, Instant::now()));
    }

    pub fn title_changed(&mut self, id: TabId, title: &str) {
        match self.pending.get_mut(&id) {
            Some(p) => p.1 = Some(title.to_owned()),
            None => {
                let _ = self.tx.send(Cmd::Title(id, title.to_owned()));
            }
        }
    }

    pub fn search(&mut self, q: &str) {
        let q = q.trim();
        if !q.is_empty() {
            let _ = self.tx.send(Cmd::Search(q.to_owned()));
        }
    }

    /// Pide sugerencias (solo con más de 2 caracteres, como Surf). `last` se rellena cuando lleguen.
    pub fn suggest(&mut self, q: &str) {
        let q = q.trim();
        if q == self.asked {
            return;
        }
        self.asked = q.to_owned();
        if q.chars().count() <= 2 {
            self.last = None;
            return;
        }
        self.seq += 1;
        let _ = self.tx.send(Cmd::Suggest(self.seq, q.to_owned()));
    }

    pub fn retain(&mut self, ids: &HashSet<TabId>) {
        self.pending.retain(|id, _| ids.contains(id));
        let _ = self.tx.send(Cmd::Retain(ids.clone()));
    }

    /// Cada fotograma: manda las navegaciones maduras y recoge respuestas. Devuelve `true` si se escribió algo.
    pub fn frame(&mut self, ctx: &egui::Context) -> bool {
        let now = Instant::now();
        let ready: Vec<TabId> = self.pending.iter().filter(|(_, p)| now.duration_since(p.2) >= WRITE_DELAY).map(|(id, _)| *id).collect();
        for id in ready {
            if let Some((url, title, _)) = self.pending.remove(&id) {
                let _ = self.tx.send(Cmd::Nav(id, url, title));
            }
        }
        if let Some(next) = self.pending.values().map(|p| p.2 + WRITE_DELAY).min() {
            ctx.request_repaint_after(next.saturating_duration_since(now) + Duration::from_millis(5));
        }
        let mut wrote = false;
        while let Ok(o) = self.rx.try_recv() {
            match o {
                Out::Wrote => wrote = true,
                Out::Suggest(seq, s) if seq == self.seq => self.last = Some(s),
                Out::Suggest(..) => {}
            }
        }
        wrote
    }

    /// Escribe ya lo pendiente y espera (al salir).
    pub fn flush(&mut self) {
        for (id, (url, title, _)) in self.pending.drain() {
            let _ = self.tx.send(Cmd::Nav(id, url, title));
        }
        let (tx, rx) = channel();
        if self.tx.send(Cmd::Flush(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }
}

fn open_store(profile: &PathBuf) -> Option<Store> {
    Store::open(profile).or_else(|_| Store::open_or_create(profile)).ok()
}

fn worker(profile: PathBuf, rx: Receiver<Cmd>, tx: Sender<Out>, repaint: egui::Context) {
    let mut store: Option<Store> = None;
    let mut tried = false;
    let mut stacks: HashMap<TabId, Stack> = HashMap::new();
    let mut get = |store: &mut Option<Store>| -> bool {
        if !tried {
            tried = true;
            *store = open_store(&profile);
        }
        store.is_some()
    };
    for cmd in rx {
        match cmd {
            Cmd::Seed(id, url) => {
                stacks.insert(id, Stack::seed(&url));
            }
            Cmd::Nav(id, url, title) => {
                let st = stacks.entry(id).or_default();
                match st.step(&url) {
                    Step::Record => {
                        if get(&mut store) {
                            if let Some(Ok(e)) = store.as_ref().map(|s| s.add_navigation(&url, title.as_deref().unwrap_or(""))) {
                                st.set_current_id(e.id);
                                let _ = tx.send(Out::Wrote);
                                repaint.request_repaint();
                            }
                        }
                    }
                    Step::Same | Step::Moved => {
                        if let (Some(t), Some(eid)) = (title, st.current_id().map(str::to_owned)) {
                            if get(&mut store) {
                                let _ = store.as_ref().map(|s| s.set_history_title(&eid, &t));
                            }
                        }
                    }
                    Step::Skip => {}
                }
            }
            Cmd::Title(id, title) => {
                if let Some(eid) = stacks.get(&id).and_then(|s| s.current_id().map(str::to_owned)) {
                    if !title.is_empty() && get(&mut store) {
                        let _ = store.as_ref().map(|s| s.set_history_title(&eid, &title));
                    }
                }
            }
            Cmd::Search(q) => {
                if get(&mut store) && store.as_ref().is_some_and(|s| s.add_search(&q).is_ok()) {
                    let _ = tx.send(Out::Wrote);
                }
            }
            Cmd::Suggest(seq, q) => {
                let s = if get(&mut store) {
                    let st = store.as_ref().expect("abierta");
                    let since = Some(surf_store::days_ago_ms(SUGGEST_DAYS));
                    let host = st.search_history_by_hostname_prefix(&q, since).unwrap_or_default();
                    let hist = st.search_history(&q, since).unwrap_or_default();
                    build(&q, &host, &hist)
                } else {
                    Suggestions { q: q.clone(), ..Default::default() }
                };
                let _ = tx.send(Out::Suggest(seq, s));
                repaint.request_repaint();
            }
            Cmd::Retain(ids) => stacks.retain(|id, _| ids.contains(id)),
            Cmd::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}
