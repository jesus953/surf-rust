//! Importación del perfil de Surf (Electron) al perfil de esta aplicación.
//!
//! Uso desde la interfaz (ver `ENTREGA.md` de la pieza):
//! ```ignore
//! let rx = import::start(import::Options::new(source, profile));      // hilo aparte: no bloquea la ventana
//! // en cada fotograma: rx.try_recv() → Message::Event(..) para la barra de progreso, Message::Done(outcome)
//! // con el resultado: en el hilo de la interfaz y con cualquier webview vivo,
//! let mut inj = import::inject::Injector::begin(&tab.web.core(), outcome.cookies, outcome.cookie_mode)?;
//! // …y en cada fotograma inj.poll(); al terminar: import::finish(&profile, &mut outcome.report, Some(&r), None)
//! ```
//! Desde la línea de órdenes: `surf-rs --import <origen> [--profile <destino>] [--dry-run] [--replace]` (`cli.rs`).
//!
//! Garantías: el origen solo se lee (`snapshot.rs`), origen y destino no pueden ser la misma carpeta ni estar uno
//! dentro del otro, repetir la importación no duplica nada (`ledger.rs`) y ningún informe contiene valores de
//! cookies, claves, texto de notas ni direcciones.
pub mod backend;
pub mod cli;
pub mod cookies;
pub mod extensions;
pub mod host;
pub mod idb;
pub mod inject;
pub mod ledger;
pub mod leveldb;
pub mod settings;
pub mod snapshot;
#[cfg(test)]
mod tests;
pub mod ui_state;

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};

pub use ledger::Existing;
use ledger::{Backup, Decision, Ledger};

/// Lo que se importa, por partes (cada una sale en el informe).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Base de datos de Surf: recursos, notas, contextos, chats.
    Data,
    /// Archivos de los recursos (`sffs_backend/resources`).
    Files,
    /// Historial (va dentro de la base de datos).
    History,
    /// Escritorios de cada contexto (tarjetas, fondo).
    Desktops,
    /// Pestañas y fijadas.
    Tabs,
    /// Fondo de la ventana y nombre/emoji del contexto activo.
    Wallpaper,
    Settings,
    /// Claves de los proveedores de IA.
    Keys,
    Extensions,
    /// Datos guardados por las extensiones (`chrome.storage.local`).
    ExtensionStorage,
    /// Sesiones iniciadas (cookies).
    Cookies,
    /// localStorage / IndexedDB de los sitios: no se importa, solo se cuenta.
    SiteStorage,
}

impl Category {
    pub const ALL: [Category; 12] = [
        Category::Data,
        Category::Files,
        Category::History,
        Category::Desktops,
        Category::Tabs,
        Category::Wallpaper,
        Category::Settings,
        Category::Keys,
        Category::Extensions,
        Category::ExtensionStorage,
        Category::Cookies,
        Category::SiteStorage,
    ];
    /// Nombre para la interfaz.
    pub fn label(self) -> &'static str {
        match self {
            Category::Data => "Datos (notas, recursos, contextos, chats)",
            Category::Files => "Archivos guardados",
            Category::History => "Historial",
            Category::Desktops => "Escritorios",
            Category::Tabs => "Pestañas",
            Category::Wallpaper => "Fondo y contexto",
            Category::Settings => "Ajustes",
            Category::Keys => "Claves de IA",
            Category::Extensions => "Extensiones",
            Category::ExtensionStorage => "Datos de las extensiones",
            Category::Cookies => "Sesiones iniciadas (cookies)",
            Category::SiteStorage => "Datos locales de los sitios",
        }
    }
    /// Nombre corto para `--only`.
    pub fn slug(self) -> &'static str {
        match self {
            Category::Data => "datos",
            Category::Files => "archivos",
            Category::History => "historial",
            Category::Desktops => "escritorios",
            Category::Tabs => "pestanas",
            Category::Wallpaper => "fondo",
            Category::Settings => "ajustes",
            Category::Keys => "claves",
            Category::Extensions => "extensiones",
            Category::ExtensionStorage => "datos-extensiones",
            Category::Cookies => "cookies",
            Category::SiteStorage => "sitios",
        }
    }
    pub fn parse(s: &str) -> Option<Category> {
        Category::ALL.into_iter().find(|c| c.slug() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Traído por primera vez.
    Imported,
    /// Ya estaba de otra importación y se ha puesto al día.
    Updated,
    /// Ya estaba al día: no se ha tocado nada.
    Unchanged,
    /// El destino tiene cambios propios y se ha respetado.
    Kept,
    /// Hecho en parte (ver notas).
    Partial,
    /// No había nada que traer.
    Skipped,
    /// Esta versión no lo importa (ver notas).
    NotImported,
    Failed,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Imported => "importado",
            Status::Updated => "actualizado",
            Status::Unchanged => "sin cambios",
            Status::Kept => "conservado lo de la copia",
            Status::Partial => "parcial",
            Status::Skipped => "nada que importar",
            Status::NotImported => "no se importa",
            Status::Failed => "ERROR",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CategoryReport {
    pub category: Category,
    pub status: Status,
    /// Recuentos (nunca contenido).
    pub counts: Map<String, Value>,
    /// Qué se dejó fuera y por qué, avisos.
    pub notes: Vec<String>,
}

impl CategoryReport {
    pub fn new(category: Category, status: Status) -> Self {
        Self { category, status, counts: Map::new(), notes: Vec::new() }
    }
    pub fn count(mut self, key: &str, n: impl Into<Value>) -> Self {
        self.counts.insert(key.to_owned(), n.into());
        self
    }
    pub fn note(mut self, text: impl Into<String>) -> Self {
        self.notes.push(text.into());
        self
    }
    pub fn failed(category: Category, why: impl Into<String>) -> Self {
        Self::new(category, Status::Failed).note(why)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub source: String,
    pub dest: String,
    pub dry_run: bool,
    pub replace_existing: bool,
    pub started: String,
    pub finished: String,
    /// Carpeta donde quedó lo que se sustituyó (si hubo algo).
    pub backup_dir: Option<String>,
    pub categories: Vec<CategoryReport>,
}

impl Report {
    pub fn get(&self, c: Category) -> Option<&CategoryReport> {
        self.categories.iter().find(|r| r.category == c)
    }
    pub fn failures(&self) -> usize {
        self.categories.iter().filter(|r| r.status == Status::Failed).count()
    }
    pub fn path(dest: &Path) -> PathBuf {
        dest.join("import-report.json")
    }
}

/// Avisos de progreso para la interfaz.
#[derive(Clone, Debug)]
pub enum Event {
    /// Empieza una parte: texto corto para enseñar («Copiando archivos…»). La categoría es para la interfaz (la línea
    /// de órdenes solo enseña el texto).
    Stage(#[allow(dead_code)] Category, String),
    /// Avance dentro de una parte (bytes o elementos).
    Progress { category: Category, done: u64, total: u64 },
    /// Una parte ha terminado.
    Finished(CategoryReport),
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Perfil de Surf (p. ej. `%APPDATA%\Surf`). Solo se lee.
    pub source: PathBuf,
    /// Perfil de esta aplicación.
    pub dest: PathBuf,
    /// Solo decir qué se haría: no escribe nada en el destino.
    pub dry_run: bool,
    pub existing: Existing,
    /// Limitar a estas partes (`None` = todo).
    pub only: Option<Vec<Category>>,
}

impl Options {
    #[allow(dead_code)] // API para la interfaz
    pub fn new(source: impl Into<PathBuf>, dest: impl Into<PathBuf>) -> Self {
        Self { source: source.into(), dest: dest.into(), dry_run: false, existing: Existing::Keep, only: None }
    }
}

/// Perfil de Surf por defecto en este equipo (para el botón «Importar de Surf» de la interfaz).
#[allow(dead_code)] // lo usará la pantalla de primer arranque
pub fn default_source() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("APPDATA")?).join("Surf");
    p.is_dir().then_some(p)
}

/// Resultado de [`run`]: el informe y las cookies ya descifradas, que hay que pasar a WebView2 en el hilo de la
/// interfaz con [`inject::Injector`] (necesita un webview vivo).
pub struct Outcome {
    pub report: Report,
    pub cookies: Vec<cookies::Cookie>,
    pub cookie_mode: inject::Mode,
}

/// Mensajes del hilo de importación ([`start`]).
#[allow(dead_code)] // API para la interfaz
pub enum Message {
    Event(Event),
    Done(Result<Box<Outcome>, String>),
}

/// Lanza la importación en un hilo y devuelve el canal por el que llegan el progreso y el resultado.
#[allow(dead_code)] // API para la interfaz
pub fn start(opts: Options, wake: impl Fn() + Send + 'static) -> std::sync::mpsc::Receiver<Message> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let tx2 = tx.clone();
        let result = run(&opts, &mut |ev| {
            let _ = tx2.send(Message::Event(ev));
            wake();
        });
        let _ = tx.send(Message::Done(result.map(Box::new)));
        wake();
    });
    rx
}

/// Estado compartido por los pasos de una pasada.
pub(crate) struct Ctx<'a> {
    pub opts: &'a Options,
    pub ledger: Ledger,
    pub backup: Backup,
    pub tmp: snapshot::TempDir,
    emit: &'a mut dyn FnMut(Event),
    /// Perfil donde hay una base de datos de Surf legible después del paso de datos (el destino o, en un ensayo,
    /// la copia temporal).
    pub data_profile: Option<PathBuf>,
    /// Nombre y emoji del contexto activo (lo averigua el paso de escritorios; lo usa el de ajustes).
    pub context: Option<(String, String)>,
    /// Barra lateral: (oculta, ancho) según Surf.
    pub sidebar_width: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Put {
    Created,
    Updated,
    Unchanged,
    Kept,
}

impl Put {
    pub fn status(self) -> Status {
        match self {
            Put::Created => Status::Imported,
            Put::Updated => Status::Updated,
            Put::Unchanged => Status::Unchanged,
            Put::Kept => Status::Kept,
        }
    }
}

impl Ctx<'_> {
    pub fn stage(&mut self, c: Category, text: &str) {
        (self.emit)(Event::Stage(c, text.to_owned()));
    }
    pub fn progress(&mut self, category: Category, done: u64, total: u64) {
        (self.emit)(Event::Progress { category, done, total });
    }
    pub fn wants(&self, c: Category) -> bool {
        self.opts.only.as_ref().is_none_or(|o| o.contains(&c))
    }
    pub fn dry(&self) -> bool {
        self.opts.dry_run
    }
    pub fn src(&self) -> &Path {
        &self.opts.source
    }
    pub fn dest(&self) -> &Path {
        &self.opts.dest
    }

    /// Deja `bytes` en `<destino>/<rel>` siguiendo la regla común (`ledger::decide`). En un ensayo no escribe.
    pub fn put_file(&mut self, name: &str, rel: &str, bytes: &[u8]) -> Result<Put, String> {
        let path = self.opts.dest.join(rel);
        let new = ledger::sha_hex(bytes);
        let current = ledger::sha_file(&path);
        match ledger::decide(self.ledger.artifacts.get(name), current.as_deref(), &new, Some(&new), self.opts.existing) {
            Decision::Unchanged => {
                self.ledger.record(name, &new, &new);
                Ok(Put::Unchanged)
            }
            Decision::Keep => Ok(Put::Kept),
            Decision::Write { backup, existed } => {
                if !self.opts.dry_run {
                    if backup {
                        self.backup.stash(&path, rel).map_err(|e| format!("no se pudo apartar {rel}: {e}"))?;
                    }
                    ledger::write_atomic(&path, bytes).map_err(|e| format!("no se pudo escribir {rel}: {e}"))?;
                    self.ledger.record(name, &new, &new);
                }
                Ok(if existed { Put::Updated } else { Put::Created })
            }
        }
    }
}

fn now_iso() -> String {
    surf_store::time::now_iso()
}

/// Comprobaciones previas: que el origen parezca un perfil de Surf y que no sea (ni contenga, ni esté dentro de) el
/// destino.
pub fn validate(opts: &Options) -> Result<(), String> {
    let (src, dst) = (&opts.source, &opts.dest);
    if !src.is_dir() {
        return Err(format!("no existe la carpeta de origen: {}", src.display()));
    }
    if !["sffs_backend", "Partitions", "user.json"].iter().any(|n| src.join(n).exists()) {
        return Err(format!("{} no parece un perfil de Surf (no tiene sffs_backend, Partitions ni user.json)", src.display()));
    }
    if dst.as_os_str().is_empty() {
        return Err("falta la carpeta de destino".into());
    }
    if snapshot::is_same_or_inside(dst, src) || snapshot::is_same_or_inside(src, dst) {
        return Err("el origen y el destino son la misma carpeta (o una está dentro de la otra): no se importa nada".into());
    }
    if dst.is_file() {
        return Err(format!("el destino no es una carpeta: {}", dst.display()));
    }
    Ok(())
}

/// Importa (bloquea hasta terminar; para la interfaz mejor [`start`]). Las cookies no se pasan aquí a WebView2:
/// vuelven en [`Outcome`] para inyectarlas desde el hilo de la interfaz. Después hay que llamar a [`finish`].
pub fn run(opts: &Options, emit: &mut dyn FnMut(Event)) -> Result<Outcome, String> {
    validate(opts)?;
    let started = now_iso();
    if !opts.dry_run {
        std::fs::create_dir_all(&opts.dest).map_err(|e| format!("no se pudo crear el destino: {e}"))?;
    }
    // Copias temporales: dentro del destino (mismo volumen: instalar la base es un renombrado) o, en un ensayo,
    // en la carpeta temporal del sistema para no escribir nada en el destino.
    let tmp_base = if opts.dry_run { std::env::temp_dir() } else { opts.dest.clone() };
    let tmp = snapshot::TempDir::new(&tmp_base, "work").map_err(|e| format!("no se pudo crear la carpeta temporal: {e}"))?;
    if !opts.dry_run {
        snapshot::TempDir::sweep_stale(&opts.dest, tmp.path());
    }
    let stamp: String = started.chars().filter(|c| c.is_ascii_digit()).take(14).collect();
    let mut ctx = Ctx {
        opts,
        ledger: Ledger::load(&opts.dest),
        backup: Backup::new(&opts.dest, &stamp),
        tmp,
        emit,
        data_profile: None,
        context: None,
        sidebar_width: None,
    };
    let mut categories: Vec<CategoryReport> = Vec::new();
    let mut cookies_out = Vec::new();
    let mut push = |ctx: &mut Ctx, reports: Vec<CategoryReport>| {
        for r in reports {
            if ctx.wants(r.category) {
                (ctx.emit)(Event::Finished(r.clone()));
                categories.push(r);
            }
        }
    };

    // 1) Datos: base de datos + archivos de recursos + historial. Va primero: el fondo y el contexto salen de aquí.
    let needs_data = [Category::Data, Category::Files, Category::History, Category::Wallpaper, Category::Settings].iter().any(|c| ctx.wants(*c));
    if needs_data {
        let reports = backend::import(&mut ctx);
        push(&mut ctx, reports);
    }
    // 2) Escritorios, pestañas, fondo y contexto activo.
    if [Category::Desktops, Category::Tabs, Category::Wallpaper, Category::Settings].iter().any(|c| ctx.wants(*c)) {
        let reports = ui_state::import(&mut ctx);
        push(&mut ctx, reports);
    }
    // 3) Ajustes y claves.
    if ctx.wants(Category::Settings) || ctx.wants(Category::Keys) {
        let reports = settings::import(&mut ctx);
        push(&mut ctx, reports);
    }
    // 4) Extensiones y sus datos.
    if ctx.wants(Category::Extensions) || ctx.wants(Category::ExtensionStorage) {
        let reports = extensions::import(&mut ctx);
        push(&mut ctx, reports);
    }
    // 5) Cookies: se leen y descifran aquí; se inyectan después, en el hilo de la interfaz.
    if ctx.wants(Category::Cookies) {
        ctx.stage(Category::Cookies, "Leyendo las sesiones iniciadas…");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        let work = ctx.tmp.path().join("cookies");
        let report = match cookies::read_profile(ctx.src(), &work, now) {
            Ok((jar, per_store)) => {
                let mut r = CategoryReport::new(Category::Cookies, if jar.len() == 0 { Status::Skipped } else { Status::Imported });
                let (mut expired, mut bad) = (0, 0);
                for (name, res) in &per_store {
                    match res {
                        Ok(s) => {
                            expired += s.expired;
                            bad += s.undecryptable + s.unsupported;
                            r.counts.insert(format!("leidas_{name}"), s.read.into());
                        }
                        Err(e) => r.notes.push(format!("almacén «{name}»: {e}")),
                    }
                }
                r = r.count("cookies", jar.len()).count("sitios", jar.host_count()).count("particionadas", jar.cookies.iter().filter(|c| c.is_partitioned()).count()).count("caducadas_omitidas", expired).count("ilegibles", bad);
                if bad > 0 {
                    r.notes.push(format!("{bad} cookies no se pudieron descifrar y se omiten"));
                }
                r.notes.push("pendiente de pasar a WebView2".into());
                cookies_out = jar.cookies;
                r
            }
            Err(e) => CategoryReport::failed(Category::Cookies, e),
        };
        push(&mut ctx, vec![report]);
    }
    // 6) Lo que no viaja: almacenamiento local de los sitios (solo se cuenta).
    if ctx.wants(Category::SiteStorage) {
        let report = ui_state::site_storage_summary(&mut ctx);
        push(&mut ctx, vec![report]);
    }

    let backup_dir = (ctx.backup.moved > 0).then(|| ctx.backup.root().display().to_string());
    if !opts.dry_run {
        ctx.ledger.last_run = now_iso();
        ctx.ledger.runs += 1;
        ctx.ledger.save(&opts.dest).map_err(|e| format!("no se pudo guardar import-state.json: {e}"))?;
    }
    let report = Report {
        source: opts.source.display().to_string(),
        dest: opts.dest.display().to_string(),
        dry_run: opts.dry_run,
        replace_existing: opts.existing == Existing::Replace,
        started,
        finished: now_iso(),
        backup_dir,
        categories,
    };
    // Primera vez (o «reemplazar»): manda Surf. Reimportación: no se pisan las sesiones de la copia.
    let cookie_mode = if opts.existing == Existing::Replace { inject::Mode::SourceWins } else { inject::Mode::MissingOnly };
    Ok(Outcome { report, cookies: cookies_out, cookie_mode })
}

/// Cierra la importación: apunta en el informe el resultado de pasar las cookies a WebView2 (`cookies`; `None` si no
/// se pudo o era un ensayo), cuántas siguen ahí tras reabrir el perfil (`persisted`, opcional) y guarda
/// `<destino>/import-report.json` (solo recuentos).
pub fn finish(dest: &Path, report: &mut Report, cookies: Option<&inject::InjectReport>, persisted: Option<usize>) -> std::io::Result<()> {
    if let Some(r) = report.categories.iter_mut().find(|r| r.category == Category::Cookies) {
        r.notes.retain(|n| n != "pendiente de pasar a WebView2");
        if r.status != Status::Failed && r.status != Status::Skipped {
            match cookies {
                Some(c) => {
                    r.counts.insert("puestas".into(), (c.set_manager + c.set_devtools).into());
                    r.counts.insert("puestas_gestor".into(), c.set_manager.into());
                    r.counts.insert("puestas_devtools".into(), c.set_devtools.into());
                    r.counts.insert("respetadas_del_destino".into(), c.kept_existing.into());
                    r.counts.insert("rechazadas".into(), c.rejected.into());
                    r.counts.insert("comprobadas".into(), c.verified.into());
                    r.counts.insert("comprobadas_por_el_gestor".into(), c.seen_by_manager.into());
                    r.counts.insert("no_aparecen".into(), c.missing_after.into());
                    r.counts.insert("con_diferencias".into(), c.differing.into());
                    r.counts.insert("total_en_el_perfil".into(), c.total_in_profile.into());
                    for (field, n) in &c.differing_fields {
                        r.notes.push(format!("{n} cookies quedaron con «{field}» distinto"));
                    }
                    let set = c.set_manager + c.set_devtools;
                    r.status = if c.rejected + c.missing_after > 0 {
                        Status::Partial
                    } else if set == 0 {
                        Status::Unchanged
                    } else {
                        Status::Imported
                    };
                    if c.rejected + c.missing_after > 0 {
                        r.notes.push(format!("{} cookies no las aceptó WebView2", c.rejected + c.missing_after));
                    }
                }
                None if report.dry_run => r.notes.push("ensayo: no se han pasado a WebView2".into()),
                None => {
                    r.status = Status::Failed;
                    r.notes.push("no se pudieron pasar a WebView2".into());
                }
            }
            if let Some(n) = persisted {
                r.counts.insert("en_disco_tras_reabrir".into(), n.into());
            }
        }
    }
    report.finished = now_iso();
    if report.dry_run {
        return Ok(());
    }
    ledger::write_atomic(&Report::path(dest), &serde_json::to_vec_pretty(report).unwrap_or_default())
}
