//! Ciclo de vida del navegador (pieza «plumbB»): ahorro de memoria, estados de las pestañas, sesión y pila de
//! cerradas, historial y sugerencias, arranque, estado de la ventana, scripts de página (limpiador de YouTube) y PDF.
//!
//! Todo entra en `App` por unos pocos ganchos:
//! `life_frame` (cada fotograma), `life_observe` / `life_event` (eventos del motor web), `life_show` (píldora de carga
//! y página de cuelgue), `life_feed_bar` / `life_typed` (barra de comandos), `life_closed` / `life_reopen`
//! (Ctrl+Shift+T), `life_exit` (al cerrar) y `Life::hold` (no recrear el webview de una pestaña colgada).
pub mod closed;
pub mod history;
pub mod page;
pub mod perf;
pub mod saver;
pub mod shutdown;
pub mod startup;
pub mod ui;
pub mod winstate;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::state::Tab;
use crate::web::{TabId, WebEvent};
use crate::App;

pub use closed::ClosedStack;

/// Lo que el motor web cuenta del ciclo de vida de una pestaña (llega como `WebEvent::Life`).
#[derive(Debug, Clone)]
pub enum LifeEvent {
    /// `ProcessFailed` del webview (tipo de fallo de WebView2).
    ProcessFailed(page::Failure),
    /// Mensaje del script de página (`surf-life:…`): formulario sin enviar, medios, captura.
    Ipc(String),
    /// Resultado de leer la posición de desplazamiento antes de suspender/descartar.
    Scroll(f64, f64),
    /// `TrySuspend` terminó (true = suspendida).
    Suspended(bool),
    /// La página cargada conserva (o no) `window.opener`.
    Linked(bool),
}

/// Estado propio de cada pestaña (no va en `Tab` para no tocar el modelo compartido).
#[derive(Default)]
pub struct TabLife {
    /// Desde cuándo está en segundo plano (o cuándo se oyó por última vez): reloj del ahorro de memoria.
    pub since: Option<Instant>,
    pub suspended: bool,
    /// La página tiene un formulario tocado sin enviar / reproduce vídeo o audio con sonido / usa cámara o micro.
    pub dirty_form: bool,
    pub media: bool,
    pub capturing: bool,
    pub muted: bool,
    /// Desplazamiento guardado al suspender; se repone al recargar tras el descarte.
    pub scroll: Option<(f64, f64)>,
    pub restore_scroll: bool,
    /// Descartada por el ahorro de memoria (para el registro y las pruebas).
    pub discarded: bool,
    /// Descarte pedido: se hace al llegar la posición de desplazamiento o en este instante.
    pub discard_at: Option<Instant>,
    pub discard_reason: String,
    /// Página colgada o bloqueada: se enseña la página de error en lugar del webview.
    pub crash: Option<page::Failure>,
    /// La última navegación falló (estado de WebView2): página de error de carga hasta la siguiente navegación.
    pub load_error: Option<i32>,
    /// «Esperar» en una página que no responde: no volver a preguntar hasta este instante.
    pub wait_until: Option<Instant>,
    /// ¿Conserva la página `window.opener`? `None` = aún no se sabe.
    pub linked: Option<bool>,
}

pub struct Life {
    profile: PathBuf,
    pub tabs: HashMap<TabId, TabLife>,
    last_active: Option<TabId>,
    last_tick: Instant,
    pub history: history::History,
    pub win: winstate::Tracker,
    pub perf: perf::Perf,
    /// Configuración del limpiador de YouTube ya enviada a los webviews.
    yt_cfg: u8,
    first: bool,
    /// Límite del ahorro de memoria para pruebas (`SURF_SAVER_SECS`), en vez de los minutos de Ajustes.
    saver_override: Option<Duration>,
    /// Arranque anterior sin cierre limpio (se borra `surf.lock` al salir).
    pub unclean: bool,
}

impl Life {
    pub fn new(profile: &Path, ctx: &egui::Context) -> Self {
        let lock = profile.join("surf.lock");
        let unclean = lock.is_file();
        let _ = std::fs::write(&lock, std::process::id().to_string());
        Self {
            profile: profile.to_owned(),
            tabs: HashMap::new(),
            last_active: None,
            last_tick: Instant::now(),
            history: history::History::start(profile, ctx.clone()),
            win: winstate::Tracker::new(profile),
            perf: perf::Perf::new(),
            yt_cfg: 0,
            first: true,
            saver_override: std::env::var("SURF_SAVER_SECS").ok().and_then(|s| s.parse::<u64>().ok()).map(Duration::from_secs),
            unclean,
        }
    }

    /// `true` = no crear (todavía) el webview de esta pestaña: está colgada y espera a que el usuario elija.
    pub fn hold(&self, id: TabId) -> bool {
        self.tabs.get(&id).is_some_and(|t| t.crash.is_some_and(|c| c.is_fatal()))
    }

    pub fn tab(&mut self, id: TabId) -> &mut TabLife {
        self.tabs.entry(id).or_default()
    }
}

impl App {
    /// Cada fotograma de la ventana principal (después de `pump`).
    pub(crate) fn life_frame(&mut self, ctx: &egui::Context) {
        self.life.perf.frame(ctx);
        // Marcas de otros hilos o de antes de que existiera el registro (`startup::mark`).
        for (t, d) in startup::drain() {
            self.mark_at(t, &d);
        }
        if self.life.first {
            self.life.first = false;
            perf::spawn_idle_probe(ctx.clone());
            if self.life.unclean {
                self.mark("sesión: el arranque anterior no se cerró bien (se restaura igual)");
            }
            if let Some(h) = self.main_hwnd {
                if let Some(msg) = self.life.win.restore(h, ctx) {
                    self.mark(&msg);
                }
            }
            // El historial parte de la URL que ya tiene cada pestaña restaurada: recargarla no es una visita nueva.
            for t in &self.tabs {
                self.life.history.seed(t.id, &t.url);
            }
            self.life.yt_cfg = page::yt_config(&self.settings);
            page::set_current_yt(self.life.yt_cfg);
        }
        if let Some(r) = self.life.perf.report.take() {
            self.mark(&r);
        }
        // Pestaña activa: la que deja de serlo empieza a contar; la nueva se reanuda si estaba suspendida.
        let active = self.tabs.get(self.active).filter(|_| !self.desk.visible()).map(|t| t.id);
        if active != self.life.last_active {
            let now = Instant::now();
            if let Some(old) = self.life.last_active {
                self.life.tab(old).since = Some(now);
            }
            if let Some(id) = active {
                let tl = self.life.tab(id);
                tl.since = None;
                tl.discarded = false;
                if tl.suspended {
                    tl.suspended = false;
                    if let Some(w) = self.tabs.iter().find(|t| t.id == id).and_then(|t| t.web.as_ref()) {
                        page::resume(w);
                    }
                }
            }
            self.life.last_active = active;
        }
        // Limpiador de YouTube: si cambió el ajuste, se vuelve a registrar en cada webview vivo.
        let yt = page::yt_config(&self.settings);
        if yt != self.life.yt_cfg {
            self.life.yt_cfg = yt;
            page::set_current_yt(yt);
            for t in &self.tabs {
                if let Some(w) = &t.web {
                    page::yt_update(w, t.id, yt);
                }
            }
        }
        self.saver_tick(ctx);
        self.history_frame(ctx);
        if let Some(h) = self.main_hwnd {
            if !self.fullscreen_web {
                if let Some(msg) = self.life.win.track(h, ctx) {
                    self.mark(&msg);
                }
            }
        }
        // Pestañas que suenan: el favicon gira y las barras de audio se mueven (a ~20 imágenes por segundo).
        if !self.sidebar_hidden && self.tabs.iter().any(|t| t.audible) {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        self.life_prune();
    }

    /// Quita el estado de pestañas que ya no existen.
    fn life_prune(&mut self) {
        if self.life.tabs.len() > self.tabs.len() {
            let ids: std::collections::HashSet<TabId> = self.tabs.iter().map(|t| t.id).collect();
            self.life.tabs.retain(|id, _| {
                let keep = ids.contains(id);
                if !keep {
                    page::forget(*id);
                }
                keep
            });
            self.life.history.retain(&ids);
        }
    }

    /// Mira (sin consumir) cada evento del motor web: historial, limpiador de YouTube, desplazamiento.
    pub(crate) fn life_observe(&mut self, ev: &WebEvent) {
        match ev {
            WebEvent::Url(id, url) => {
                self.life.history.url_changed(*id, url);
                if let Some(target) = page::shorts_to_watch(url, self.settings.youtube_clean()) {
                    if let Some(w) = self.tabs.iter().find(|t| t.id == *id).and_then(|t| t.web.as_ref()) {
                        w.navigate(&target);
                    }
                }
            }
            WebEvent::Title(id, title) => self.life.history.title_changed(*id, title),
            WebEvent::LoadStart(id) => {
                // Una pestaña silenciada sigue silenciada aunque su webview sea nuevo (tras descargarla).
                if self.life_muted(*id) {
                    if let Some(w) = self.tabs.iter().find(|t| t.id == *id).and_then(|t| t.web.as_ref()) {
                        page::set_muted(w, true);
                    }
                }
                // Navegación nueva: la página anterior ya no tiene formularios a medias ni medios.
                let tl = self.life.tab(*id);
                tl.dirty_form = false;
                tl.media = false;
                tl.capturing = false;
                if tl.crash.is_some_and(|c| !c.is_fatal()) {
                    tl.crash = None;
                }
            }
            WebEvent::LoadEnd(id) => {
                if let Some(w) = self.tabs.iter().find(|t| t.id == *id && t.opener.is_some()).and_then(|t| t.web.as_ref()) {
                    let (q, id) = (self.web.queue.clone(), *id);
                    page::has_opener(w, move |on| q.borrow_mut().push_back(WebEvent::Life(id, LifeEvent::Linked(on))));
                }
                let tl = self.life.tabs.entry(*id).or_default();
                if tl.restore_scroll {
                    tl.restore_scroll = false;
                    if let Some((x, y)) = tl.scroll.take() {
                        if let Some(w) = self.tabs.iter().find(|t| t.id == *id).and_then(|t| t.web.as_ref()) {
                            page::scroll_to(w, x, y);
                        }
                    }
                }
            }
            WebEvent::Audio(id, on) => {
                if *on {
                    self.life.tab(*id).since = Some(Instant::now());
                }
            }
            _ => {}
        }
    }

    /// Eventos propios (`WebEvent::Life`).
    pub(crate) fn life_event(&mut self, id: TabId, ev: LifeEvent) {
        match ev {
            LifeEvent::ProcessFailed(f) => self.life_failed(id, f),
            LifeEvent::Ipc(m) => {
                let tl = self.life.tab(id);
                match m.as_str() {
                    "surf-life:form:1" => tl.dirty_form = true,
                    "surf-life:form:0" => tl.dirty_form = false,
                    "surf-life:media:1" => tl.media = true,
                    "surf-life:media:0" => tl.media = false,
                    "surf-life:capture:1" => tl.capturing = true,
                    "surf-life:capture:0" => tl.capturing = false,
                    _ => {}
                }
            }
            LifeEvent::Scroll(x, y) => self.life.tab(id).scroll = Some((x, y)),
            LifeEvent::Suspended(ok) => self.life.tab(id).suspended = ok,
            LifeEvent::Linked(on) => self.life.tab(id).linked = Some(on),
        }
    }

    /// Fallo de un proceso del motor web.
    fn life_failed(&mut self, id: TabId, f: page::Failure) {
        // La caída del motor entero la puede contar cualquier vista (la de reserva, el mininavegador, una ya cerrada).
        let i = match self.tab_index(id) {
            Some(i) => i,
            None if f == page::Failure::BrowserExited => 0,
            None => return,
        };
        match f {
            page::Failure::Unresponsive if self.life.tab(id).wait_until.is_some_and(|t| Instant::now() < t) => {}
            page::Failure::BrowserExited => {
                // Se cayó el motor entero: todos los webviews están muertos. Se sueltan y se recrean al activarlos.
                self.mark("motor web: el proceso del navegador terminó; se recrean las vistas al usarlas");
                for t in &mut self.tabs {
                    t.web = None;
                    t.loading = false;
                }
                self.spare = None;
                *self.web.spare.borrow_mut() = None;
                self.mini_close();
                self.notes_engine_lost();
                self.plumb_engine_lost();
                self.web.reset_environment();
                self.placed = None;
            }
            page::Failure::FrameExited => {}
            f => {
                self.mark(&format!("pestaña #{id}: {f:?}"));
                self.tabs[i].loading = false;
                if f.is_fatal() {
                    // El proceso de la página ya no existe: se suelta el webview y se ofrece recargar.
                    self.tabs[i].web = None;
                    self.tabs[i].audible = false;
                    self.placed = None;
                }
                self.life.tab(id).crash = Some(f);
            }
        }
    }

    /// Respuesta del usuario en la página de cuelgue.
    pub(crate) fn life_crash_choice(&mut self, id: TabId, choice: ui::CrashChoice) {
        let Some(i) = self.tab_index(id) else { return };
        let tl = self.life.tab(id);
        tl.crash = None;
        match choice {
            ui::CrashChoice::Reload => {
                if let Some(w) = &self.tabs[i].web {
                    // No responde: se tira la vista (recargar en el mismo proceso colgado no serviría).
                    let _ = w;
                    self.tabs[i].web = None;
                }
                self.placed = None;
            }
            ui::CrashChoice::Retry => {
                tl.load_error = None;
                if let Some(w) = &self.tabs[i].web {
                    w.reload();
                }
            }
            ui::CrashChoice::Wait => {
                self.life.tab(id).wait_until = Some(Instant::now() + Duration::from_secs(15));
            }
            ui::CrashChoice::Close => self.close_tab(i),
        }
    }

    /// Ctrl+Shift+T: la pestaña cerrada más reciente vuelve a su posición, con título e icono.
    pub(crate) fn life_reopen(&mut self) {
        let Some(c) = self.closed.pop() else { return };
        let mut t = Tab::new(self.next_id, &c.tab.url);
        self.next_id += 1;
        t.title = c.tab.title.clone();
        t.pinned = c.tab.pinned;
        t.custom_title = c.tab.custom_title.clone();
        t.favicon = c.favicon;
        self.life.history.seed(t.id, &t.url);
        let at = c.index.min(self.tabs.len());
        self.tabs.insert(at, t);
        self.activate(at);
        self.touch_session();
    }

    /// Antes de quitar una pestaña de la lista: a la pila de cerradas (con su posición) y fuera del historial.
    pub(crate) fn life_closed(&mut self, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        self.closed.push(
            crate::state::SavedTab { url: t.url.clone(), title: t.title.clone(), pinned: t.pinned, custom_title: t.custom_title.clone() },
            i,
            t.favicon.clone(),
        );
    }

    /// Al cerrar la aplicación.
    pub(crate) fn life_exit(&mut self) {
        if let Some(h) = self.main_hwnd {
            self.life.win.save_now(h);
        }
        self.life.history.flush();
        let _ = std::fs::remove_file(self.life.profile.join("surf.lock"));
    }

    /// Escrituras del historial y respuestas de sugerencias.
    fn history_frame(&mut self, ctx: &egui::Context) {
        if self.life.history.frame(ctx) {
            // Quien escribe en el almacén avisa a «Mis cosas» (su vista «History»).
            self.stuff.changed();
        }
    }

    /// Antes de pintar la barra de comandos: pide sugerencias del texto actual y le pasa las últimas que haya.
    pub(crate) fn life_feed_bar(&mut self, bar: &mut crate::cmdbar::CmdBar) {
        self.life.history.suggest(&bar.text);
        bar.hist = self.life.history.last.clone().filter(|s| s.q == bar.text.trim());
    }

    /// Se envió la barra: si es una búsqueda (no una dirección), se apunta en el historial como `Search`.
    pub(crate) fn life_typed(&mut self, text: &str, url: &str) {
        let q = text.trim();
        if !q.is_empty() && url == self.settings.search_url(q) {
            self.life.history.search(q);
        }
    }

    /// Órdenes del control de pruebas: `{"life":"discard:N"}`, `{"life":"dump:<archivo>"}`, `{"life":"crash"}`,
    /// `{"life":"hang"}`, `{"life":"mute:N"}`.
    pub(crate) fn life_test(&mut self, cmd: &str, ctx: &egui::Context) {
        let (verb, arg) = cmd.split_once(':').unwrap_or((cmd, ""));
        match verb {
            "discard" => {
                let i: usize = arg.parse().unwrap_or(usize::MAX);
                let ok = self.saver_force(i, ctx);
                self.mark(&format!("prueba: descargar pestaña {i} → {}", if ok { "sí" } else { "no (excluida)" }));
            }
            "choose" => {
                let c = match arg {
                    "reload" => ui::CrashChoice::Reload,
                    "wait" => ui::CrashChoice::Wait,
                    _ => ui::CrashChoice::Close,
                };
                if let Some(id) = self.tabs.get(self.active).map(|t| t.id) {
                    self.life_crash_choice(id, c);
                }
            }
            "mute" => {
                let i: usize = arg.parse().unwrap_or(usize::MAX);
                self.life_toggle_mute(i);
            }
            "crash" | "hang" => {
                // Mata (o cuelga) el proceso de la página activa con el protocolo de depuración.
                if let Some(w) = self.active_web() {
                    let method = if verb == "crash" { "Page.crash" } else { "Runtime.evaluate" };
                    let params = if verb == "crash" { "{}" } else { r#"{"expression":"setTimeout(()=>{for(;;){}},50)"}"# };
                    page::devtools(w, method, params);
                }
            }
            "dump" => {
                let tabs: Vec<serde_json::Value> = self
                    .tabs
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        let l = self.life.tabs.get(&t.id);
                        serde_json::json!({
                            "i": i, "id": t.id, "url": t.url, "title": t.title, "pinned": t.pinned,
                            "loaded": t.web.is_some(), "loading": t.loading, "audible": t.audible,
                            "active": i == self.active && !self.desk.visible(),
                            "suspended": l.is_some_and(|l| l.suspended), "discarded": l.is_some_and(|l| l.discarded),
                            "dirty_form": l.is_some_and(|l| l.dirty_form), "media": l.is_some_and(|l| l.media),
                            "muted": l.is_some_and(|l| l.muted), "crash": l.and_then(|l| l.crash).map(|c| format!("{c:?}")),
                            "scroll": l.and_then(|l| l.scroll).map(|(x, y)| [x, y]),
                        })
                    })
                    .collect();
                let bar = self.bar.as_ref().map(|b| b.debug_rows());
                let v = serde_json::json!({ "tabs": tabs, "closed": self.closed.len(), "bar": bar, "unclean_start": self.life.unclean });
                let _ = std::fs::write(arg, serde_json::to_vec_pretty(&v).unwrap_or_default());
            }
            _ => {}
        }
    }

    /// Marca con un tiempo ya medido (las de antes de que existiera el registro).
    fn mark_at(&mut self, ms: f64, what: &str) {
        use std::io::Write;
        if let Some(f) = &mut self.log {
            let _ = writeln!(f, "+{ms:9.1} ms  {what}");
        }
    }
}
