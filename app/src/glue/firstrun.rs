//! Primer arranque: si el perfil de la app está vacío y hay un perfil de Surf, ofrecer traerlo.
//!
//! La importación instala la base de datos y las extensiones por renombrado, así que tiene que ocurrir **antes** de
//! que la app abra su `Store`, cargue extensiones o cree webviews. Por eso esta pantalla va antes de `App::new`
//! (`glue::shell::Shell`): la ventana es la misma, pero la app de verdad se crea al terminar, ya sobre el perfil
//! importado (sesión, ajustes, escritorios y fondo recién escritos). Reimportar desde Ajustes o el menú ☰ reinicia
//! la app con `--surf-reimport keep|replace` y entra directamente aquí (ver `glue::relaunch`).
//!
//! El origen es un parámetro: `SURF_IMPORT_FROM` si está definida (en las pruebas, una COPIA del perfil); si no,
//! `%APPDATA%\Surf`. Solo se lee (garantía del importador).
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::import::{self, Category, CategoryReport, Event, Existing, Message, Options, Report, Status};
use crate::theme;

/// Marca de que el primer arranque ya se resolvió (`<perfil>/first-run.json`).
pub const MARKER: &str = "first-run.json";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct Marker {
    /// «imported» | «skipped».
    pub decision: String,
    pub at: String,
    /// La próxima vez que arranque la app hay que tragarse las pestañas de bienvenida de las extensiones recién
    /// importadas (ver `glue::quiet`). Se pone a `false` en cuanto se usa.
    pub welcome_quiet: bool,
    /// Importación en curso: «first» (primer arranque), «keep» o «replace» (reimportar). Si la app se cierra o se
    /// corta a mitad, sigue puesta y el siguiente arranque vuelve a la importación en vez de arrancar con medio perfil.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub importing: Option<String>,
}

impl Marker {
    pub fn load(profile: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(profile.join(MARKER)).ok()?).ok()
    }
    pub fn save(&self, profile: &Path) {
        let _ = crate::import::ledger::write_atomic(&profile.join(MARKER), &serde_json::to_vec_pretty(self).unwrap_or_default());
    }
}

/// ¿Perfil sin estrenar? (ni ajustes, ni sesión, ni datos, ni importación, ni marca.) También cuenta como sin
/// estrenar el que se quedó a mitad de la importación del primer arranque: se vuelve a ofrecer.
pub fn profile_is_fresh(profile: &Path) -> bool {
    interrupted(profile).as_deref() == Some("first") || !["settings.json", "session.json", "import-state.json", MARKER, "sffs_backend/surf-0-01.sqlite"].iter().any(|f| profile.join(f).exists())
}

/// Importación que se quedó a medias («first», «keep» o «replace»).
pub fn interrupted(profile: &Path) -> Option<String> {
    Marker::load(profile)?.importing
}

/// Reimportación (desde Ajustes o ☰) que se quedó a medias: se repite al arrancar, con el mismo modo.
pub fn interrupted_reimport(profile: &Path) -> Option<Existing> {
    match interrupted(profile)?.as_str() {
        "keep" => Some(Existing::Keep),
        "replace" => Some(Existing::Replace),
        _ => None,
    }
}

/// ¿Parece un perfil de Surf? (misma comprobación que `import::validate`.)
pub fn looks_like_surf(p: &Path) -> bool {
    p.is_dir() && ["sffs_backend", "Partitions", "user.json"].iter().any(|n| p.join(n).exists())
}

/// Perfil de Surf de donde importar: `SURF_IMPORT_FROM` manda (si está definida y no vale, no hay origen: nunca se
/// cae al perfil real); si no, el de siempre (`%APPDATA%\Surf`).
pub fn resolve_source(env: Option<std::ffi::OsString>, default: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    match env {
        Some(v) if !v.is_empty() => Some(PathBuf::from(v)).filter(|p| looks_like_surf(p)),
        _ => default().filter(|p| looks_like_surf(p)),
    }
}

pub fn source() -> Option<PathBuf> {
    resolve_source(std::env::var_os("SURF_IMPORT_FROM"), import::default_source)
}

/// Cómo arrancar.
#[derive(Debug, Clone, PartialEq)]
pub enum Start {
    Normal,
    /// Pantalla de bienvenida con la oferta de importar.
    Offer(PathBuf),
    /// Importar ya (reimportación pedida desde Ajustes o el menú ☰).
    Import { source: PathBuf, existing: Existing },
}

/// Decisión del arranque (pura, para las pruebas).
pub fn decide(fresh: bool, source: Option<PathBuf>, reimport: Option<Existing>) -> Start {
    match (reimport, source) {
        (Some(existing), Some(source)) => Start::Import { source, existing },
        (None, Some(source)) if fresh => Start::Offer(source),
        _ => Start::Normal,
    }
}

// ───────────────────────────── Pantalla ─────────────────────────────

enum Phase {
    Offer,
    Running,
    /// Pasando las cookies a WebView2 con un webview oculto (`import::host`).
    Cookies,
    /// Esperando a que el navegador del webview oculto termine (vuelca las cookies a disco al salir).
    Closing { pid: u32, since: Instant },
    Report,
    Failed(String),
}

/// Cómo terminó la pantalla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finished {
    Imported,
    Skipped,
}

pub struct FirstRun {
    profile: PathBuf,
    source: PathBuf,
    existing: Existing,
    phase: Phase,
    rx: Option<Receiver<Message>>,
    stage: String,
    files: (u64, u64),
    done: Vec<CategoryReport>,
    outcome: Option<Box<import::Outcome>>,
    host: Option<import::host::Host>,
    injector: Option<import::inject::Injector>,
    injected: Option<import::inject::InjectReport>,
    report: Option<Report>,
    icon: Option<egui::TextureHandle>,
    started: Instant,
    log: Vec<String>,
}

const BLUE: Color32 = Color32::from_rgb(0x2f, 0x6b, 0xff);
const INK: Color32 = Color32::from_rgb(0x1d, 0x1f, 0x24);
const MUTED: Color32 = Color32::from_rgb(0x5f, 0x66, 0x73);

impl FirstRun {
    pub fn new(profile: PathBuf, start: Start) -> Option<Self> {
        let (source, existing, run) = match start {
            Start::Normal => return None,
            // Primera vez: reemplazar (no hay nada). Si la anterior se cortó a mitad, lo ya traído es de Surf:
            // conservar evita apartar a `import-backup/` medio perfil y lo que falte se completa.
            Start::Offer(s) => (s, if interrupted(&profile).is_some() { Existing::Keep } else { Existing::Replace }, false),
            Start::Import { source, existing } => (source, existing, true),
        };
        let mut me = Self {
            profile,
            source,
            existing,
            phase: Phase::Offer,
            rx: None,
            stage: String::new(),
            files: (0, 0),
            done: Vec::new(),
            outcome: None,
            host: None,
            injector: None,
            injected: None,
            report: None,
            icon: None,
            started: Instant::now(),
            log: Vec::new(),
        };
        if run {
            me.phase = Phase::Running;
        }
        Some(me)
    }

    /// Líneas para `surf.log` (las recoge la app al crearse).
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Running | Phase::Cookies | Phase::Closing { .. })
    }

    fn begin(&mut self, ctx: &egui::Context) {
        let opts = Options { existing: self.existing, ..Options::new(self.source.clone(), self.profile.clone()) };
        if let Err(e) = import::validate(&opts) {
            self.phase = Phase::Failed(e);
            return;
        }
        self.log.push(format!("primer arranque: importación empezada ({})", if self.existing == Existing::Replace { "reemplazar" } else { "conservar lo de la copia" }));
        let first = !matches!(Marker::load(&self.profile), Some(Marker { importing: None, .. }));
        let mut m = Marker::load(&self.profile).unwrap_or_default();
        if m.importing.is_none() {
            m.importing = Some(if first { "first" } else if self.existing == Existing::Replace { "replace" } else { "keep" }.into());
        }
        m.save(&self.profile);
        let c = ctx.clone();
        self.rx = Some(import::start(opts, move || c.request_repaint()));
        self.done.clear();
        self.started = Instant::now();
        self.phase = Phase::Running;
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if matches!(self.phase, Phase::Running) && self.rx.is_none() {
            self.begin(ctx);
        }
        if let Some(rx) = &self.rx {
            while let Ok(m) = rx.try_recv() {
                match m {
                    Message::Event(Event::Stage(_, t)) => self.stage = t,
                    Message::Event(Event::Progress { category: Category::Files, done, total }) => self.files = (done, total),
                    Message::Event(Event::Progress { .. }) => {}
                    Message::Event(Event::Finished(r)) => self.done.push(r),
                    Message::Done(Ok(o)) => {
                        self.outcome = Some(o);
                        self.phase = Phase::Cookies;
                    }
                    Message::Done(Err(e)) => self.phase = Phase::Failed(e),
                }
            }
            if !matches!(self.phase, Phase::Running) {
                self.rx = None;
            }
        }
        if matches!(self.phase, Phase::Cookies) {
            self.cookies_step();
        }
        if let Phase::Closing { pid, since } = self.phase {
            if pid == 0 || process_exited(pid) || since.elapsed() > Duration::from_secs(20) {
                self.finish();
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    /// Cookies → WebView2 en este hilo (el de la interfaz), sin bloquear: un paso por fotograma.
    fn cookies_step(&mut self) {
        let Some(outcome) = self.outcome.as_mut() else { return };
        if self.injector.is_none() && self.injected.is_none() {
            let cookies = std::mem::take(&mut outcome.cookies);
            if cookies.is_empty() {
                self.phase = Phase::Closing { pid: 0, since: Instant::now() };
                return;
            }
            self.stage = tr("Pasando las sesiones iniciadas al navegador…").into();
            match import::host::Host::open(&self.profile) {
                Ok(host) => {
                    let started = host.core().ok_or_else(|| "webview sin núcleo".to_string()).and_then(|core| import::inject::Injector::begin(&core, cookies, outcome.cookie_mode));
                    match started {
                        Ok(inj) => self.injector = Some(inj),
                        Err(e) => self.log.push(format!("primer arranque: cookies sin pasar: {e}")),
                    }
                    self.host = Some(host);
                }
                Err(e) => self.log.push(format!("primer arranque: cookies sin pasar: {e}")),
            }
            if self.injector.is_none() {
                self.close_host();
            }
            return;
        }
        if let Some(inj) = self.injector.as_mut() {
            if let Some(r) = inj.poll() {
                self.injected = Some(r);
                self.injector = None;
                self.close_host();
            }
        }
    }

    fn close_host(&mut self) {
        self.stage = tr("Guardando las sesiones…").into();
        let pid = self.host.take().map(|h| h.begin_close()).unwrap_or(0);
        self.phase = Phase::Closing { pid, since: Instant::now() };
    }

    fn finish(&mut self) {
        let Some(outcome) = self.outcome.take() else { return };
        let mut report = outcome.report;
        if let Err(e) = import::finish(&self.profile, &mut report, self.injected.as_ref(), None) {
            self.log.push(format!("primer arranque: no se pudo guardar el informe: {e}"));
        }
        let ext_new = report.get(Category::Extensions).is_some_and(|r| matches!(r.status, Status::Imported | Status::Updated | Status::Partial));
        Marker { decision: "imported".into(), at: surf_store::time::now_iso(), welcome_quiet: ext_new, importing: None }.save(&self.profile);
        let failed = report.failures();
        self.log.push(format!("primer arranque: importación terminada en {:.1} s, {} partes, {failed} con error", self.started.elapsed().as_secs_f32(), report.categories.len()));
        if std::env::var_os("SURF_IMPORT_OFFLINE_TEST").is_some() {
            self.log.extend(offline_test_tweaks(&self.profile));
        }
        self.report = Some(report);
        self.phase = Phase::Report;
    }

    /// Pinta la pantalla. Devuelve `Some` cuando hay que pasar a la app.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<Finished> {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        let full = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(full, 0.0, Color32::from_rgb(233, 234, 240));
        // Arrastrar la ventana (sin marco) desde la franja superior; cerrar solo si no se está importando.
        let strip = Rect::from_min_max(full.min, pos2(full.right(), full.top() + 40.0));
        let drag = ui.interact(strip, ui.scope_id().with("fr-drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if !self.busy() {
            let x = Rect::from_center_size(pos2(full.right() - 24.0, full.top() + 20.0), vec2(32.0, 28.0));
            let r = ui.interact(x, ui.scope_id().with("fr-close"), Sense::click());
            if r.hovered() {
                p.rect_filled(x, 6.0, Color32::from_black_alpha(18));
            }
            p.text(x.center(), Align2::CENTER_CENTER, "✕", theme::ui(14.0, 400), INK);
            if r.clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.icon.is_none() {
            self.icon = image::load_from_memory(include_bytes!("../../assets/settings/app-icon.png")).ok().map(|i| {
                let i = i.to_rgba8();
                ctx.load_texture("first-run-icon", egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()), egui::TextureOptions::LINEAR)
            });
        }
        let w = 640.0_f32.min(full.width() - 40.0);
        let card_h = (full.height() - 100.0).clamp(300.0, 720.0);
        let card = Rect::from_center_size(full.center(), vec2(w, card_h));
        let shadow = egui::epaint::Shadow { offset: [0, 4], blur: 24, spread: 0, color: Color32::from_black_alpha(28) };
        p.add(shadow.as_shape(card, 16.0));
        p.rect_filled(card, 16.0, Color32::WHITE);
        p.rect_stroke(card, 16.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(72, 86, 103, 38)), egui::StrokeKind::Inside);
        let inner = card.shrink2(vec2(36.0, 30.0));
        let mut y = inner.top();
        if let Some(t) = &self.icon {
            p.image(t.id(), Rect::from_min_size(pos2(inner.left(), y), vec2(52.0, 52.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        let (title, sub) = match &self.phase {
            Phase::Offer => (tr("Trae tu Surf"), tr("Hemos encontrado tu perfil de Surf en este equipo. Puedes traerlo tal cual: tus pestañas, notas, Mis cosas y ajustes te estarán esperando.")),
            Phase::Running | Phase::Cookies | Phase::Closing { .. } => (tr("Importando tu Surf…"), tr("Puede tardar unos minutos si tienes muchos archivos guardados. Surf no se modifica: solo se lee.")),
            Phase::Report => (tr("Listo"), tr("Esto es lo que se ha traído de Surf.")),
            Phase::Failed(_) => (tr("No se ha podido importar"), tr("No se ha cambiado nada en Surf.")),
        };
        p.text(pos2(inner.left() + 66.0, y + 8.0), Align2::LEFT_TOP, title, theme::ui(24.0, 700), INK);
        let g = p.layout(sub.to_owned(), theme::ui(14.0, 400), MUTED, inner.width() - 66.0);
        let sub_h = g.size().y;
        p.galley(pos2(inner.left() + 66.0, y + 40.0), g, MUTED);
        y += (40.0 + sub_h).max(52.0) + 18.0;
        let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 34.0), inner.max);
        let body = Rect::from_min_max(pos2(inner.left(), y), pos2(inner.right(), foot.top() - 14.0));
        let (enter, esc) = ctx.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        let failed = if let Phase::Failed(w) = &self.phase { Some(w.clone()) } else { None };
        let kind = match &self.phase {
            Phase::Offer => 0,
            Phase::Report => 2,
            Phase::Failed(_) => 3,
            _ => 1,
        };
        match kind {
            0 => {
                self.paint_offer(&p, body);
                let (imp, skip) = buttons(ui, foot, (tr("Importar"), "fr-import"), Some((tr("Empezar desde cero"), "fr-skip")));
                if imp.clicked() || enter {
                    self.begin(&ctx);
                } else if skip.is_some_and(|r| r.clicked()) || esc {
                    Marker { decision: "skipped".into(), at: surf_store::time::now_iso(), welcome_quiet: false, importing: None }.save(&self.profile);
                    self.log.push("primer arranque: importación omitida (empezar desde cero)".into());
                    return Some(Finished::Skipped);
                }
            }
            1 => self.paint_progress(&p, body),
            2 => {
                self.paint_report(ui, body);
                if buttons(ui, foot, (tr("Empezar a navegar"), "fr-go"), None).0.clicked() || enter {
                    return Some(Finished::Imported);
                }
            }
            _ => {
                let g = p.layout(failed.unwrap_or_default(), theme::ui(14.0, 400), Color32::from_rgb(0xc4, 0x2b, 0x1c), body.width());
                p.galley(body.min, g, INK);
                let (retry, skip) = buttons(ui, foot, (tr("Reintentar"), "fr-retry"), Some((tr("Empezar desde cero"), "fr-skip2")));
                if retry.clicked() || enter {
                    self.begin(&ctx);
                } else if skip.is_some_and(|r| r.clicked()) || esc {
                    match Marker::load(&self.profile) {
                        // Reimportación fallida: la app sigue como estaba (ya importada antes).
                        Some(mut m) if !m.decision.is_empty() => {
                            m.importing = None;
                            m.save(&self.profile);
                        }
                        _ => Marker { decision: "skipped".into(), at: surf_store::time::now_iso(), welcome_quiet: false, importing: None }.save(&self.profile),
                    }
                    return Some(Finished::Skipped);
                }
            }
        }
        None
    }

    fn paint_offer(&self, p: &egui::Painter, body: Rect) {
        let col_w = (body.width() - 24.0) / 2.0;
        let comes: [&'static str; 7] = [
            tr("Pestañas abiertas y fijadas de todos tus contextos"),
            tr("Notas, Mis cosas, contextos, chats e historial"),
            tr("Escritorios y fondo"),
            tr("Ajustes, tema e idioma, y tus claves de IA (cifradas)"),
            tr("Extensiones y sus datos"),
            tr("Sesiones iniciadas (cookies)"),
            tr("Permisos de los sitios"),
        ];
        let caveats: [&'static str; 6] = [
            tr("Los datos locales de los sitios no se traen: algunas webs te pedirán entrar otra vez."),
            tr("Las cookies solo se pueden leer en este mismo equipo y usuario de Windows."),
            tr("Las pestañas de los demás contextos se cargan al cambiar a ellos."),
            tr("Las extensiones con cuenta (gestores de contraseñas) pedirán entrar otra vez."),
            tr("El zoom por sitio y el corrector no se traen."),
            tr("Mejor con Surf cerrado. Surf no se modifica: solo se lee."),
        ];
        let col = |x: f32, head: &str, items: &[&'static str], mark: &str, mark_col: Color32| {
            let mut y = body.top();
            p.text(pos2(x, y), Align2::LEFT_TOP, head, theme::ui(13.0, 600), INK);
            y += 26.0;
            for it in items {
                p.text(pos2(x, y + 1.0), Align2::LEFT_TOP, mark, theme::ui(13.0, 700), mark_col);
                let g = p.layout((*it).to_owned(), theme::ui(13.0, 400), INK, col_w - 20.0);
                let h = g.size().y;
                p.galley(pos2(x + 18.0, y), g, INK);
                y += h + 8.0;
            }
        };
        col(body.left(), tr("Qué se trae"), &comes, "✓", Color32::from_rgb(0x1a, 0x9e, 0x55));
        col(body.left() + col_w + 24.0, tr("Ten en cuenta"), &caveats, "!", Color32::from_rgb(0xd0, 0x8a, 0x00));
        let src = format!("{} {}", tr("Origen:"), self.source.display());
        p.text(pos2(body.left(), body.bottom()), Align2::LEFT_BOTTOM, src, theme::ui(11.5, 400), MUTED);
    }

    fn paint_progress(&self, p: &egui::Painter, body: Rect) {
        let mut y = body.top();
        p.text(pos2(body.left(), y), Align2::LEFT_TOP, &self.stage, theme::ui(14.0, 500), INK);
        y += 30.0;
        // Avance: cada parte cuenta 1, salvo los archivos (lo que más tarda), que cuentan 10 y avanzan por bytes; al
        // final, 1 más para pasar las cookies al navegador.
        const FILES_W: f32 = 10.0;
        let total = Category::ALL.len() as f32 - 1.0 + FILES_W + 1.0;
        let files_done = self.done.iter().any(|r| r.category == Category::Files);
        let mut done = self.done.iter().map(|r| if r.category == Category::Files { FILES_W } else { 1.0 }).sum::<f32>();
        if self.files.1 > 0 && !files_done {
            done += FILES_W * self.files.0 as f32 / self.files.1 as f32;
        }
        if !matches!(self.phase, Phase::Running) {
            done = total - if matches!(self.phase, Phase::Closing { .. }) { 0.3 } else { 0.7 };
        }
        let bar = Rect::from_min_size(pos2(body.left(), y), vec2(body.width(), 8.0));
        p.rect_filled(bar, 4.0, Color32::from_black_alpha(18));
        let f = (done / total).clamp(0.02, 1.0);
        p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * f, 8.0)), 4.0, BLUE);
        y += 18.0;
        if self.files.1 > 0 && !self.done.iter().any(|r| r.category == Category::Files) {
            let t = format!("{} MB / {} MB", self.files.0 >> 20, self.files.1 >> 20);
            p.text(pos2(body.left(), y), Align2::LEFT_TOP, t, theme::ui(12.0, 400), MUTED);
        }
        y += 26.0;
        for r in &self.done {
            if y > body.bottom() - 18.0 {
                break;
            }
            p.text(pos2(body.left(), y), Align2::LEFT_TOP, tr(r.category.label()), theme::ui(13.0, 400), INK);
            p.text(pos2(body.right(), y), Align2::RIGHT_TOP, tr(r.status.label()), theme::ui(13.0, 500), status_color(r.status));
            y += 22.0;
        }
    }

    fn paint_report(&self, ui: &mut egui::Ui, body: Rect) {
        let Some(rep) = &self.report else { return };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
        egui::ScrollArea::vertical().max_height(body.height()).auto_shrink([false, false]).show(&mut child, |ui| {
            ui.set_width(body.width() - 12.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            for r in &rep.categories {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(tr(r.category.label())).font(theme::ui(13.5, 600)).color(INK));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(tr(r.status.label())).font(theme::ui(13.0, 600)).color(status_color(r.status)));
                    });
                });
                let counts = summarize(r);
                if !counts.is_empty() {
                    ui.label(egui::RichText::new(counts).font(theme::ui(12.0, 400)).color(MUTED));
                }
                for n in r.notes.iter().take(3) {
                    ui.label(egui::RichText::new(format!("· {n}")).font(theme::ui(12.0, 400)).color(MUTED));
                }
                ui.add_space(8.0);
            }
            if let Some(b) = &rep.backup_dir {
                ui.label(egui::RichText::new(format!("{} {b}", tr("Lo que había en esta copia se ha guardado en"))).font(theme::ui(12.0, 400)).color(MUTED));
            }
            ui.label(egui::RichText::new(format!("{} {}", tr("Informe completo:"), Report::path(&self.profile).display())).font(theme::ui(12.0, 400)).color(MUTED));
        });
    }
}

fn status_color(s: Status) -> Color32 {
    match s {
        Status::Imported | Status::Updated => Color32::from_rgb(0x1a, 0x9e, 0x55),
        Status::Kept | Status::Unchanged => Color32::from_rgb(0x2f, 0x6b, 0xff),
        Status::Partial => Color32::from_rgb(0xd0, 0x8a, 0x00),
        Status::Failed => Color32::from_rgb(0xc4, 0x2b, 0x1c),
        Status::Skipped | Status::NotImported => MUTED,
    }
}

/// Primeros recuentos de una parte en texto corto («recursos 145 · notas 5 …»). Solo números.
pub fn summarize(r: &CategoryReport) -> String {
    r.counts
        .iter()
        .filter(|(k, v)| v.as_u64().is_some_and(|n| n > 0) && !k.starts_with("bytes_"))
        .take(4)
        .map(|(k, v)| {
            let n = v.as_u64().unwrap_or(0);
            if k.as_str() == "bytes" {
                format!("{:.1} GB", n as f64 / (1u64 << 30) as f64)
            } else {
                format!("{} {n}", k.replace('_', " "))
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Botones del pie: el principal a la derecha y, si hay, el secundario a su izquierda.
fn buttons(ui: &mut egui::Ui, foot: Rect, primary: (&str, &str), secondary: Option<(&str, &str)>) -> (egui::Response, Option<egui::Response>) {
    let width = |ui: &egui::Ui, t: &str| ui.painter().layout_no_wrap(t.to_owned(), theme::ui(14.0, 600), INK).size().x + 36.0;
    let wp = width(ui, primary.0);
    let rp = Rect::from_min_max(pos2(foot.right() - wp, foot.top()), foot.max);
    let a = paint_button(ui, rp, true, primary.0, primary.1);
    let b = secondary.map(|(t, id)| {
        let ws = width(ui, t);
        let rs = Rect::from_min_max(pos2(rp.left() - 12.0 - ws, foot.top()), pos2(rp.left() - 12.0, foot.bottom()));
        paint_button(ui, rs, false, t, id)
    });
    (a, b)
}

fn paint_button(ui: &mut egui::Ui, r: Rect, primary: bool, text: &str, id: &str) -> egui::Response {
    let resp = ui.interact(r, ui.scope_id().with(id), Sense::click());
    let p = ui.painter();
    let hover = resp.hovered();
    if primary {
        p.rect_filled(r, 9.0, if hover { Color32::from_rgb(0x24, 0x5a, 0xe6) } else { BLUE });
        p.text(r.center(), Align2::CENTER_CENTER, text, theme::ui(14.0, 600), Color32::WHITE);
    } else {
        p.rect_filled(r, 9.0, if hover { Color32::from_black_alpha(30) } else { Color32::from_black_alpha(14) });
        p.text(r.center(), Align2::CENTER_CENTER, text, theme::ui(14.0, 600), INK);
    }
    resp
}

fn process_exited(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    // SAFETY: solo se abre el proceso para consultar si terminó.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let done = WaitForSingleObject(h, 0) == WAIT_OBJECT_0;
        let _ = CloseHandle(h);
        done
    }
}

/// Solo pruebas (`SURF_IMPORT_OFFLINE_TEST`): el motor web arranca sin red (`Web::browser_args`), así que las pestañas
/// y las extensiones importadas se quedan como en la importación real (mismas URL e identificadores, lo que necesitan
/// los contextos para emparejar sesión y escritorios) sin llegar a ningún sitio con las cookies importadas.
fn offline_test_tweaks(_profile: &Path) -> Vec<String> {
    vec!["prueba sin red: el motor web arranca sin red (pestañas y extensiones tal cual)".to_owned()]
}
