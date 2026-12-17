//! Ahorro de memoria (parche surf-fix-42 del usuario, en Ajustes → Avanzado): cada 10 s, las pestañas cargadas que
//! llevan en segundo plano el tiempo elegido (1, 5, 15, 30 o 60 min; «Nunca» lo apaga) se descargan: se destruye su
//! webview y su proceso, y al volver a ellas se recargan. Nunca la pestaña que se está viendo ni una que suena (el
//! reloj vuelve a empezar mientras suena, como en el parche).
//!
//! Además de lo que hace el parche (que solo mira el audio): tampoco se descargan las que reproducen vídeo o audio con
//! sonido (aunque estén en pausa de volumen 0 no cuentan), las que usan cámara, micrófono o compartir pantalla, ni
//! las que tienen un formulario escrito sin enviar. A mitad del plazo (como mucho 5 min) la pestaña se suspende
//! (`TrySuspend` + memoria «baja»): deja de gastar CPU y suelta parte de la memoria; al activarla se reanuda sola.
use std::time::{Duration, Instant};

use super::page;
use crate::App;

/// Cada cuánto se revisan las pestañas (como el parche).
pub const TICK: Duration = Duration::from_secs(10);

/// Lo que se sabe de una pestaña para decidir.
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts {
    pub active: bool,
    pub loaded: bool,
    pub audible: bool,
    pub media: bool,
    pub capturing: bool,
    pub dirty_form: bool,
    /// Tiene una descarga en marcha: sin su webview, el motor deja de avisar y no se termina de guardar.
    pub downloading: bool,
    /// Es la ventana emergente de otra pestaña viva, o la que la abrió (se hablan por `window.opener`).
    pub linked: bool,
    pub suspended: bool,
    pub crashed: bool,
    /// Tiempo en segundo plano (desde que dejó de ser la activa o se oyó por última vez).
    pub idle: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// No se toca.
    Keep,
    /// No se toca y su reloj vuelve a cero (activa o sonando).
    Reset,
    Suspend,
    Discard,
}

/// Cuándo suspender antes de descartar.
pub fn suspend_after(limit: Duration) -> Duration {
    (limit / 2).min(Duration::from_secs(300))
}

/// La regla, sin efectos (probada en `tests.rs`).
pub fn decide(f: &Facts, limit: Option<Duration>) -> Verdict {
    if f.active || f.audible || f.media || f.capturing || f.downloading || f.linked {
        return Verdict::Reset;
    }
    let Some(limit) = limit else { return Verdict::Keep };
    if !f.loaded || f.crashed || f.dirty_form {
        return Verdict::Keep;
    }
    if f.idle >= limit {
        Verdict::Discard
    } else if f.idle >= suspend_after(limit) && !f.suspended {
        Verdict::Suspend
    } else {
        Verdict::Keep
    }
}

impl App {
    fn saver_limit(&self) -> Option<Duration> {
        self.life.saver_override.or_else(|| self.settings.tab_saver())
    }

    fn saver_facts(&self, i: usize, active: Option<crate::web::TabId>, now: Instant) -> Facts {
        let t = &self.tabs[i];
        let tl = self.life.tabs.get(&t.id);
        Facts {
            active: Some(t.id) == active,
            loaded: t.web.is_some(),
            audible: t.audible,
            media: tl.is_some_and(|l| l.media),
            capturing: tl.is_some_and(|l| l.capturing),
            dirty_form: tl.is_some_and(|l| l.dirty_form),
            downloading: self.plumb.downloads.iter().any(|d| !d.finished && d.tab == t.id),
            linked: self.saver_linked(i),
            suspended: tl.is_some_and(|l| l.suspended),
            crashed: tl.is_some_and(|l| l.crash.is_some()),
            idle: tl.and_then(|l| l.since).map_or(Duration::ZERO, |s| now.duration_since(s)),
        }
    }

    /// ¿La une `window.opener` a otra pestaña viva?
    fn saver_linked(&self, i: usize) -> bool {
        let child_of = |t: &crate::state::Tab| t.opener.filter(|_| t.web.is_some() && self.life.tabs.get(&t.id).and_then(|l| l.linked) != Some(false));
        let me = &self.tabs[i];
        child_of(me).is_some_and(|o| self.tabs.iter().any(|t| t.id == o && t.web.is_some())) || self.tabs.iter().any(|t| child_of(t) == Some(me.id))
    }

    /// Revisión periódica (cada `TICK`). Despierta la interfaz solo si hay pestañas en segundo plano cargadas.
    pub(crate) fn saver_tick(&mut self, ctx: &egui::Context) {
        let limit = self.saver_limit();
        let tick = self.life.saver_override.map_or(TICK, |o| TICK.min(o / 4).max(Duration::from_secs(1)));
        let active = self.tabs.get(self.active).filter(|_| !self.desk.visible()).map(|t| t.id);
        let now = Instant::now();
        // Descartes en curso: se espera a tener la posición de desplazamiento (o 1 s) y se vuelve a comprobar.
        let mut waiting = false;
        for i in 0..self.tabs.len() {
            let id = self.tabs[i].id;
            let Some(at) = self.life.tabs.get(&id).and_then(|l| l.discard_at) else { continue };
            let have_scroll = self.life.tabs.get(&id).is_some_and(|l| l.scroll.is_some());
            if !have_scroll && now < at {
                waiting = true;
                continue;
            }
            let mut f = self.saver_facts(i, active, now);
            f.idle = Duration::MAX;
            self.life.tab(id).discard_at = None;
            if decide(&f, Some(Duration::ZERO)) == Verdict::Discard {
                let why = self.life.tabs.get(&id).map(|l| l.discard_reason.clone()).unwrap_or_default();
                self.saver_discard_now(i, &why);
            }
        }
        if waiting {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        let background = self.tabs.iter().any(|t| t.web.is_some() && Some(t.id) != active);
        if limit.is_some() && background {
            ctx.request_repaint_after(tick);
        }
        if self.life.last_tick.elapsed() < tick {
            return;
        }
        self.life.last_tick = now;
        for i in 0..self.tabs.len() {
            let id = self.tabs[i].id;
            self.life.tab(id).since.get_or_insert(now);
            let facts = self.saver_facts(i, active, now);
            match decide(&facts, limit) {
                Verdict::Keep => {}
                Verdict::Reset => {
                    if Some(id) != active {
                        self.life.tab(id).since = Some(now);
                    }
                }
                Verdict::Suspend => {
                    if let Some(w) = &self.tabs[i].web {
                        page::read_scroll(w, id, self.life_push(ctx));
                        page::suspend(w, id, self.life_push(ctx));
                        self.life.tab(id).suspended = true;
                    }
                }
                Verdict::Discard => self.saver_discard(i, ctx, format!("tras {} s en segundo plano", facts.idle.as_secs())),
            }
        }
    }

    /// Empieza a descargar: pide la posición de desplazamiento y descarga cuando llegue (o en 1 s).
    fn saver_discard(&mut self, i: usize, ctx: &egui::Context, why: String) {
        let id = self.tabs[i].id;
        if self.life.tabs.get(&id).is_some_and(|l| l.discard_at.is_some()) {
            return;
        }
        // Suspendida: los scripts no corren; vale la posición leída al suspenderla.
        let known = self.life.tabs.get(&id).is_some_and(|l| l.suspended && l.scroll.is_some());
        if !known {
            if let Some(w) = &self.tabs[i].web {
                page::read_scroll(w, id, self.life_push(ctx));
            }
            self.life.tab(id).scroll = None;
        }
        let tl = self.life.tab(id);
        tl.discard_at = Some(Instant::now() + Duration::from_secs(1));
        tl.discard_reason = why;
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn saver_discard_now(&mut self, i: usize, why: &str) {
        let id = self.tabs[i].id;
        let tl = self.life.tab(id);
        tl.suspended = false;
        tl.discarded = true;
        tl.restore_scroll = tl.scroll.is_some();
        tl.since = None;
        tl.media = false;
        tl.capturing = false;
        tl.dirty_form = false;
        self.tabs[i].web = None;
        self.tabs[i].loading = false;
        self.mark(&format!("ahorro de memoria: pestaña #{id} descargada {why}"));
    }

    /// Para que los manejadores COM devuelvan eventos a la cola de la interfaz.
    pub(crate) fn life_push(&self, ctx: &egui::Context) -> impl Fn(crate::web::WebEvent) + Clone + 'static {
        let q = self.web.queue.clone();
        let ctx = ctx.clone();
        move |ev| {
            q.borrow_mut().push_back(ev);
            ctx.request_repaint();
        }
    }

    /// Descarga una pestaña ya (control de pruebas `{"life":"discard:N"}`), con las mismas reglas de exclusión.
    /// Devuelve `false` si las reglas no lo permiten.
    pub(crate) fn saver_force(&mut self, i: usize, ctx: &egui::Context) -> bool {
        if i >= self.tabs.len() {
            return false;
        }
        let active = self.tabs.get(self.active).filter(|_| !self.desk.visible()).map(|t| t.id);
        let mut f = self.saver_facts(i, active, Instant::now());
        f.idle = Duration::MAX;
        if decide(&f, Some(Duration::ZERO)) != Verdict::Discard {
            return false;
        }
        self.saver_discard(i, ctx, "(prueba)".into());
        true
    }
}
