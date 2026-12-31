// Surf alpha, copia nativa en Rust. Ver PLAN.md y spec/.
#![windows_subsystem = "windows"]

mod chat;
mod chrome;
mod cmdbar;
mod colors;
mod contexts;
mod desktop;
mod ext;
mod glue;
mod i18n;
mod icons;
mod import;
mod kit;
mod life;
mod mini;
mod secret;
mod settings;
mod notes;
mod palette;
mod pip;
mod fpip;
mod plumb;
mod render;
mod shapes;
mod shortcuts;
mod state;
mod stuff;
mod testctl;
mod theme;
mod wallpaper;
mod web;
mod webguard;
mod win;

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{pos2, vec2, Color32, Rect, Sense};

use colors::{Scheme, Tokens};
use shortcuts::Action;
use state::{Session, Settings, Tab};
use theme::{TOPBAR_H, WEB_RADIUS};
use web::{TabId, Web, WebEvent};

const HOME: &str = "https://www.google.com/";
const UV: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

fn web_id() -> egui::Id {
    egui::Id::unique("surf-web")
}

struct Wall {
    sharp: egui::TextureHandle,
    blur12: egui::TextureHandle,
    blur30: image::RgbaImage,
    /// Panel de cristal del tema actual (fondo desenfocado + tinte + saturación), o `None` fuera de los temas de cristal.
    glass: Option<egui::TextureHandle>,
    light: Scheme,
    dark: Scheme,
}

/// Función de distribución normal estándar (para el desvanecido de los bordes de un `filter: blur`).
fn phi(x: f32) -> f32 {
    // Aproximación de Abramowitz-Stegun de erf.
    let z = x / std::f32::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * z.abs());
    let y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * (-z * z).exp();
    0.5 * (1.0 + if z >= 0.0 { y } else { -y })
}

struct App {
    t0: Instant,
    profile: PathBuf,
    log: Option<std::fs::File>,
    settings: Settings,
    tk: Tokens,
    icons: icons::Icons,
    web: Web,
    tabs: Vec<Tab>,
    active: usize,
    next_id: TabId,
    /// Pestañas cerradas (Ctrl+Shift+T), ver `life::closed`.
    closed: life::ClosedStack,
    sidebar_hidden: bool,
    bar: Option<cmdbar::CmdBar>,
    /// Paneles flotantes redondeados de este fotograma (caja, radio): para recortar igual el hueco del webview.
    overlays: Vec<(Rect, f32)>,
    /// Webview de reserva (ver `web::Spare`) y cuándo crear el siguiente.
    spare: Option<(TabId, web::WebTab)>,
    spare_at: Option<Instant>,
    /// Control de pruebas (`SURF_TEST_PORT`).
    test: Option<testctl::TestCtl>,
    wall: Option<Wall>,
    wall_rx: Option<std::sync::mpsc::Receiver<wallpaper::Loaded>>,
    /// Última colocación aplicada al webview activo: (id, rect en px, huecos, radio).
    placed: Option<(TabId, [i32; 4], Vec<[i32; 5]>, i32)>,
    dirty_session: Option<Instant>,
    first_frame: bool,
    /// La ventana estaba minimizada en el último fotograma (sus vistas web, ocultas: ver `window_minimized`).
    was_minimized: bool,
    first_load_logged: bool,
    shot: Option<(PathBuf, Instant)>,
    fullscreen_web: bool,
    /// Pestaña que está a pantalla completa y si la ventana ya lo estaba antes (F11).
    fullscreen_by: Option<(TabId, bool)>,
    /// Ventanas emergentes bloqueadas, por si el usuario las abre desde el aviso: (pestaña que la pidió, dirección).
    blocked: Vec<(TabId, String)>,
    /// Atajo que se ha dejado ver antes a la página: (pestaña, vk, ctrl, shift, alt, desde cuándo).
    key_wait: Option<(TabId, u32, bool, bool, bool, Instant)>,
    main_hwnd: Option<windows::Win32::Foundation::HWND>,
    /// Barra superior colapsable: instante hasta el que sigue visible; y barra lateral asomada.
    topbar_until: Option<Instant>,
    peek_until: Option<Instant>,
    /// Deslizamiento de la barra lateral asomada y de la barra superior colapsable.
    peek_slide: BarSlide,
    top_slide: BarSlide,
    /// Flotantes (menús, tooltips, toasts) e interacción de pestañas: ver `kit/`.
    kit: kit::Kit,
    /// Escritorio (se ve cuando no hay pestaña activa).
    desk: desktop::Desktop,
    /// Ventana de Ajustes y clave (tema, Windows oscuro, hay fondo) de su fondo de cristal.
    setwin: settings::Window,
    setwin_backdrop_key: Option<(colors::Preset, bool, bool)>,
    /// Bloc de notas: panel derecho y notas abiertas como pestaña (ver `notes/`).
    notes: notes::Notes,
    /// Reproductor flotante (PiP con el estilo de Surf; `fpip.rs`).
    fpip: fpip::State,
    /// «Mis cosas» (Ctrl+O) y guardar (ver `stuff/`).
    stuff: stuff::Stuff,
    /// Extensiones: botón, emergentes, instalación (`ext/`).
    ext: ext::Exts,
    /// Chat con IA dentro de las notas (ver `chat/`).
    chat: chat::Chat,
    /// Descargas, permisos, aplicaciones externas, buscar, zoom, menú de página, instancia única (`plumb/`).
    plumb: plumb::Plumb,
    /// Ciclo de vida: ahorro de memoria, historial, estado de la ventana… (`life/`).
    life: life::Life,
    /// Contextos: pestañas por contexto, selector, sesión con contextos (`contexts/`).
    scopes: contexts::Contexts,
    /// Mininavegador (`mini/`).
    mini: mini::Mini,
    /// Menú ☰, reimportar, filtro de bienvenidas de extensiones (`glue/`).
    glue: glue::Glue,
}

/// `transition: all .2s cubic-bezier(.4, 0, .2, 1)` de la barra lateral asomada (spec 03, `ease` de Tailwind).
const PEEK_EASE: [f32; 4] = [0.4, 0.0, 0.2, 1.0];
const PEEK_SECS: f64 = 0.2;
/// `transition: transform .16s ease` de la barra superior colapsable (spec 02, `TOPBAR_CSS`).
const TOP_EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.0];
const TOP_SECS: f64 = 0.16;

/// Retraso del hueco de una barra que se abre respecto a lo que pinta egui (ver `BarSlide::hole`).
const HOLE_LAG: f64 = 0.034;

/// Deslizamiento de una barra superpuesta a la página, como una transición CSS de `transform`: sigue la curva de
/// Bézier y, si se da la vuelta a medias, sale desde donde está con la duración recortada en proporción (como
/// Chromium al invertir una transición), sin saltos. 0 = escondida, 1 = fuera.
#[derive(Default)]
struct BarSlide {
    from: f32,
    to: f32,
    start: f64,
    dur: f64,
    /// Cajas visibles de la barra en los últimos fotogramas (instante, caja) y desde cuándo se ve (ver `hole`).
    seen: std::collections::VecDeque<(f64, Rect)>,
    since: Option<f64>,
}

impl BarSlide {
    fn at(&self, now: f64, ease: [f32; 4]) -> f32 {
        if self.dur <= 0.0 || now >= self.start + self.dur {
            return self.to;
        }
        let k = ((now - self.start) / self.dur).max(0.0) as f32;
        self.from + (self.to - self.from) * kit::bezier(ease[0], ease[1], ease[2], ease[3], k)
    }

    /// Avanza hacia `on` (`secs` = recorrido entero) y devuelve (posición, ¿sigue moviéndose?).
    fn step(&mut self, on: bool, now: f64, secs: f64, ease: [f32; 4]) -> (f32, bool) {
        let target = if on { 1.0 } else { 0.0 };
        if target != self.to {
            let cur = self.at(now, ease);
            self.from = cur;
            self.to = target;
            self.start = now;
            self.dur = secs * (target - cur).abs() as f64;
        }
        (self.at(now, ease), now < self.start + self.dur)
    }

    /// Hueco de la página para la barra que se ve en `shown`, y si aún tiene que alcanzarla (pedir otro fotograma).
    /// El recorte del webview (`SetWindowRgn`) se ve en el siguiente refresco de pantalla, pero el fotograma de egui
    /// llega uno o dos refrescos después: con el hueco de la barra de este fotograma, al abrirse se veía por delante
    /// de ella el cristal del fondo. Así que el hueco es lo común a las cajas de los últimos `HOLE_LAG` s (al abrirse,
    /// la de hace 50 ms; al cerrarse, la de ahora): lo que se ve siempre es barra o página, nunca un hueco vacío.
    /// Sin hueco todavía devuelve una caja vacía (en `kit::holes`, «esta zona no abre hueco»).
    fn hole(&mut self, shown: Rect, now: f64) -> (Rect, bool) {
        let since = *self.since.get_or_insert(now);
        self.seen.push_back((now, shown));
        while self.seen.len() > 1 && self.seen[0].0 < now - HOLE_LAG {
            self.seen.pop_front();
        }
        let none = Rect::from_min_size(shown.min, vec2(0.0, 0.0));
        if now - since < HOLE_LAG {
            return (none, true);
        }
        let h = self.seen.iter().fold(shown, |a, (_, r)| a.intersect(*r));
        let behind = self.seen.iter().any(|(_, r)| *r != shown);
        (if h.is_positive() { h } else { none }, behind)
    }

    /// La barra ya no se ve.
    fn gone(&mut self) {
        self.seen.clear();
        self.since = None;
    }
}

fn profile_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("SURF_PROFILE") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("SurfRust")
}

impl App {
    fn new(egui_ctx: &egui::Context, t0: Instant) -> Self {
        life::startup::mark("App::new");
        let profile = profile_dir();
        std::fs::create_dir_all(&profile).ok();
        theme::install_fonts(&egui_ctx);
        life::startup::mark("fuentes instaladas");
        // Modo claro de egui: texto sin realce de cobertura (como el de Chromium sobre fondo claro) y emojis en color.
        egui_ctx.set_theme(egui::Theme::Light);
        // El registro no crece sin fin: al pasar de 1 MB, el anterior queda en `surf.log.1` y se empieza otro.
        let log_path = profile.join("surf.log");
        if std::fs::metadata(&log_path).is_ok_and(|m| m.len() > 1_000_000) {
            let _ = std::fs::rename(&log_path, profile.join("surf.log.1"));
        }
        let log = std::fs::OpenOptions::new().create(true).append(true).open(&log_path).ok();
        let session = Session::load(&profile).unwrap_or_default();
        let mut settings = Settings::load(&profile);
        // Una sola historia de claves: las de un `ai-keys.bin` antiguo pasan a `settings.json` (`glue::keys`).
        let key_note = match glue::keys::migrate_legacy(&profile, &mut settings) {
            Ok(Some(m)) => Some(format!("claves: ai-keys.bin migrado a settings.json ({} pasadas, {} ya estaban)", m.moved, m.already)),
            Ok(None) => None,
            Err(e) => Some(format!("claves: {e}")),
        };
        i18n::set_lang(settings.language);
        let mut next_id = 1;
        let mut tabs: Vec<Tab> = session
            .tabs
            .iter()
            .map(|s| {
                let mut t = Tab::new(next_id, &s.url);
                next_id += 1;
                t.title = s.title.clone();
                t.pinned = s.pinned;
                t.custom_title = s.custom_title.clone();
                t
            })
            .collect();
        let from_session = tabs.len();
        let mut opened = false;
        if let Ok(urls) = std::env::var("SURF_OPEN") {
            for u in urls.split('|').filter(|u| !u.is_empty()) {
                tabs.push(Tab::new(next_id, u));
                next_id += 1;
                opened = true;
            }
        }
        let active = if opened { tabs.len() - 1 } else { session.active.min(tabs.len().saturating_sub(1)) };
        let shot = std::env::var_os("SURF_SHOT").map(|p| {
            let ms: u64 = std::env::var("SURF_SHOT_MS").ok().and_then(|s| s.parse().ok()).unwrap_or(2500);
            (PathBuf::from(p), Instant::now() + Duration::from_millis(ms))
        });
        let tk = settings.tokens(Scheme::default());
        let mut app = Self {
            t0,
            life: life::Life::new(&profile, &egui_ctx),
            web: Web::new(&profile, egui_ctx.clone()),
            desk: desktop::Desktop::new(&profile),
            setwin: settings::Window::new(profile.clone()),
            setwin_backdrop_key: None,
            notes: notes::Notes::new(&profile),
            fpip: Default::default(),
            stuff: stuff::Stuff::new(&profile),
            ext: ext::Exts::new(profile.clone(), egui_ctx.clone()),
            chat: chat::Chat::new(&profile),
            plumb: plumb::Plumb::new(&profile, egui_ctx.clone()),
            scopes: contexts::Contexts::new(&profile),
            mini: Default::default(),
            profile,
            log,
            settings,
            tk,
            icons: Default::default(),
            tabs,
            active,
            next_id,
            closed: Default::default(),
            sidebar_hidden: session.sidebar_hidden,
            bar: None,
            overlays: Vec::new(),
            spare: None,
            spare_at: None,
            test: testctl::TestCtl::start(&egui_ctx),
            wall: None,
            wall_rx: None,
            placed: None,
            dirty_session: None,
            first_frame: true,
            was_minimized: false,
            first_load_logged: false,
            shot,
            fullscreen_web: false,
            fullscreen_by: None,
            blocked: Vec::new(),
            key_wait: None,
            main_hwnd: None,
            topbar_until: None,
            peek_until: None,
            peek_slide: BarSlide::default(),
            top_slide: BarSlide::default(),
            kit: kit::Kit::default(),
            glue: Default::default(),
        };
        // Contextos (sesión con contextos o migración) y regla de arranque de Surf: si la activa guardada es fijada o
        // de otro contexto, se arranca en el escritorio.
        if app.ctx_startup(from_session, opened) {
            app.desk.open();
        }
        if session.sidebar_width >= kit::SIDE_DEFAULT {
            app.kit.side_w = session.sidebar_width.min(kit::SIDE_MAX);
        }
        app.plumb_startup();
        app.mark(&format!("===== arranque: app creada (Surf {})", glue::packaging::version_string()));
        if let Some(n) = key_note {
            app.mark(&n);
        }
        app
    }

    fn mark(&mut self, what: &str) {
        let ms = self.t0.elapsed().as_secs_f64() * 1000.0;
        if let Some(f) = &mut self.log {
            let _ = writeln!(f, "+{ms:9.1} ms  {what}");
        }
    }

    fn retheme(&mut self, ctx: &egui::Context) {
        let sc = self.wall.as_ref().map(|w| if self.settings.dark { w.dark } else { w.light }).unwrap_or_default();
        self.tk = self.settings.tokens(sc);
        if let Some(w) = &mut self.wall {
            w.glass = self.tk.glass.then(|| ctx.load_texture("wall-glass", wallpaper::glass_panel(&w.blur30, self.tk.g_bg), egui::TextureOptions::LINEAR));
        }
    }

    fn poll_wallpaper(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.wall_rx else { return };
        let Ok(l) = rx.try_recv() else { return };
        self.wall_rx = None;
        let opt = egui::TextureOptions::LINEAR;
        self.wall = Some(Wall {
            sharp: ctx.load_texture("wall", l.sharp, opt),
            blur12: ctx.load_texture("wall-b12", l.blur12, opt),
            blur30: l.blur30,
            glass: None,
            light: l.light,
            dark: l.dark,
        });
        self.retheme(ctx);
        let sc = self.wall.as_ref().map(|w| w.light).unwrap_or_default();
        self.mark(&format!("fondo listo: base hsl({}, {}%, {}%)", sc.h, sc.s, sc.l));
    }

    fn touch_session(&mut self) {
        self.dirty_session.get_or_insert_with(Instant::now);
    }

    fn save_session(&mut self) {
        // Sesión con contextos (misma forma que `Session` más el contexto de cada pestaña) y su copia en
        // `horizon-idb.json`: ver `contexts/`.
        self.ctx_save_session();
        self.dirty_session = None;
    }

    fn tab_index(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn new_tab(&mut self, url: &str, activate: bool) {
        let t = Tab::new(self.next_id, url);
        self.next_id += 1;
        self.tabs.push(t);
        if activate {
            self.activate(self.tabs.len() - 1);
        }
        self.touch_session();
    }

    fn activate(&mut self, i: usize) {
        if i < self.tabs.len() {
            // Una pestaña de otro contexto cambia antes de contexto (`makeActive` → `changeScope`).
            self.ctx_on_activate(i);
            self.active = i;
            self.desk.close();
            if notes::note_of_url(&self.tabs[i].url).is_some() && self.notes.data_error.is_some() {
                self.notes_retry();
            }
            self.tabs[i].last_active = Instant::now();
            self.placed = None;
            self.touch_session();
        }
    }

    fn close_tab(&mut self, i: usize) {
        // Siguiente activa en orden visual del contexto; sin no fijadas en el contexto, escritorio (`contexts/`).
        self.ctx_close_tab(i);
    }

    fn act(&mut self, a: Action, ctx: &egui::Context) {
        match a {
            Action::NewTab => self.open_bar(true, String::new()),
            // Sin página a la vista (escritorio o ninguna pestaña) no hay dirección que cambiar: pestaña nueva.
            Action::FocusUrl if self.desk.visible() || self.tabs.is_empty() => self.open_bar(true, String::new()),
            Action::FocusUrl => {
                let url = self.tabs.get(self.active).map(|t| t.url.clone()).unwrap_or_default();
                self.open_bar(false, url);
            }
            // Orden de Surf: ocultar el escritorio si está a la vista; una fijada no se cierra, se descarga y se
            // salta a la siguiente; lo demás se cierra.
            Action::CloseTab if self.desk.visible() => {
                if !self.tabs.is_empty() && self.ctx_visible(self.active) {
                    self.activate(self.active);
                }
            }
            Action::CloseTab if self.mini.is_open() => {
                self.mini_close();
            }
            Action::CloseTab if self.tabs.get(self.active).is_some_and(|t| t.pinned) => self.ctx_close_pinned_active(),
            Action::CloseTab => self.close_tab(self.active),
            // La pestaña vuelve también a su contexto.
            Action::ReopenTab => self.ctx_reopen(),
            // Ctrl+1: el escritorio (aunque no haya pestañas).
            Action::SelectTab(n) if shortcuts::select_target(n).is_none() => self.open_desktop(),
            Action::NextTab | Action::PrevTab | Action::SelectTab(_) if self.tabs.is_empty() => {}
            // Solo las que se ven: no fijadas del contexto y fijadas (`cycle` de Surf).
            Action::NextTab => self.ctx_cycle(true),
            Action::PrevTab => self.ctx_cycle(false),
            Action::SelectTab(n) => self.ctx_select(shortcuts::select_target(n).unwrap_or(0)),
            Action::ToggleSidebar => {
                self.sidebar_hidden = !self.sidebar_hidden;
                self.peek_until = None;
                self.touch_session();
            }
            Action::Fullscreen if self.fullscreen_web => self.leave_fullscreen(ctx),
            Action::Fullscreen => {
                let on = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
            }
            // Con un desplegable o menú abierto encima (p. ej. los de la botonera de Visión), Escape es suyo.
            Action::Escape if self.kit.dropdown.is_some() || self.kit.menu.is_some() => {}
            Action::Escape => {
                if self.bar.is_none() && self.mini.is_open() {
                    self.mini_close();
                } else {
                    self.close_bar();
                }
            }
            Action::OpenSettings => self.open_settings(ctx),
            Action::ToggleNotes => self.notes_toggle(),
            Action::NewNote => self.notes_new_tab(),
            Action::ToggleStuff => self.stuff_toggle(),
            Action::Page(c) => self.plumb_page(c, ctx),
            Action::Menu(c) => self.app_menu_cmd(c, ctx),
        }
    }

    /// Sale de la pantalla completa de una página (vídeo): la interfaz vuelve y la página se entera.
    fn leave_fullscreen(&mut self, ctx: &egui::Context) {
        self.fullscreen_web = false;
        let Some((id, before)) = self.fullscreen_by.take() else { return };
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(before));
        self.placed = None;
        if let Some(w) = self.tab_index(id).and_then(|i| self.tabs[i].web.as_ref()) {
            let _ = w.view.evaluate_script("document.fullscreenElement&&document.exitFullscreen()");
        }
    }

    /// Ventana minimizada: sus vistas web se ocultan, como recomienda WebView2 (dejan de pintar y sueltan memoria de la
    /// GPU; el sonido, las descargas y el PiP siguen). Al volver, la pestaña se coloca y se enseña otra vez (las notas y
    /// el mininavegador se enseñan solos en cada fotograma).
    fn window_minimized(&mut self, ctx: &egui::Context, minimized: bool) {
        if minimized {
            let floating = self.fpip.tab();
            for w in self.tabs.iter().filter(|t| Some(t.id) != floating).filter_map(|t| t.web.as_ref()) {
                w.show(false);
            }
            for h in [&mut self.notes.side, &mut self.notes.full].into_iter().flatten() {
                h.show(false);
            }
            if let Some(w) = self.mini.id().and_then(|id| self.mini.web(id)) {
                w.show(false);
            }
            self.mark("ventana minimizada: páginas ocultas");
        } else {
            self.placed = None;
            ctx.request_repaint();
            self.mark("ventana restaurada");
        }
    }

    /// La página pidió cerrarse. Una ventana emergente se cierra y se vuelve a quien la abrió; una pestaña normal no se
    /// cierra sola (como en cualquier navegador): su webview ya no existe, así que se vuelve a cargar.
    fn page_close(&mut self, id: TabId) {
        if self.mini.id() == Some(id) {
            self.mini_close();
            return;
        }
        let Some(i) = self.tab_index(id) else { return };
        let t = &mut self.tabs[i];
        let opener = t.opener;
        let again = t.close_asked.replace(Instant::now()).is_some_and(|w| w.elapsed() < Duration::from_secs(10));
        if t.pinned || (opener.is_none() && t.can_back && !again) {
            t.web = None;
            t.loading = false;
            self.placed = None;
            return;
        }
        let shown = i == self.active && !self.desk.visible();
        self.close_tab(i);
        if let Some(k) = opener.filter(|_| shown).and_then(|o| self.tab_index(o)) {
            self.activate(k);
        }
    }

    /// Abre la ventana bloqueada número `n` (botón «Abrir» del aviso).
    pub(crate) fn open_blocked(&mut self, n: usize) {
        if let Some((from, url)) = self.blocked.get(n).cloned() {
            self.new_tab_from(from, &url);
        }
    }

    fn new_tab_from(&mut self, from: TabId, url: &str) {
        let id = self.next_id;
        self.new_tab(url, true);
        if let Some(i) = self.tab_index(id) {
            self.tabs[i].opener = Some(from);
        }
    }

    /// Recargar la pestaña activa. Si su página se cayó (no hay webview) se vuelve a crear.
    pub(crate) fn reload_active(&mut self) {
        if self.desk.visible() {
            return;
        }
        let Some(t) = self.tabs.get(self.active).filter(|t| notes::note_of_url(&t.url).is_none()) else { return };
        let id = t.id;
        if t.web.is_none() || self.life.tabs.get(&id).is_some_and(|l| l.crash.is_some()) {
            self.life_crash_choice(id, life::ui::CrashChoice::Reload);
        } else if let Some(w) = &t.web {
            w.reload();
        }
    }

    fn active_web(&self) -> Option<&web::WebTab> {
        self.tabs.get(self.active).and_then(|t| t.web.as_ref())
    }

    /// Clic en una pestaña: si ya es la que se ve, Surf abre la barra con su dirección para editarla (como Ctrl+L);
    /// si no, la activa.
    pub(crate) fn tab_clicked(&mut self, i: usize) {
        let showing = self.tab_is_active(i) && self.bar.is_none() && self.tabs.get(i).is_some_and(|t| notes::note_of_url(&t.url).is_none());
        if showing {
            let url = self.tabs[i].url.clone();
            self.open_bar(false, url);
        } else {
            self.activate(i);
        }
    }

    fn open_bar(&mut self, new_tab: bool, text: String) {
        self.bar = Some(cmdbar::CmdBar::new(new_tab, text));
        // Como Surf, Ctrl+T (no Ctrl+L, que edita la dirección) pone Visión sobre la página con la píldora «Haz clic y
        // arrastra para usar Visión»; si ya estaba abierta, sigue y pasa a ir con la barra (`chat/shot.rs`).
        self.chat_shot_bar_open(new_tab);
        // El teclado tiene que volver a la ventana principal (estaba dentro del webview).
        if let Some(w) = self.active_web() {
            let _ = w.view.focus_parent();
        }
    }

    fn close_bar(&mut self) {
        if self.bar.take().is_some() {
            if let Some(w) = self.active_web() {
                w.focus();
            }
        }
    }

    fn pump(&mut self, ctx: &egui::Context) {
        loop {
            let ev = self.web.queue.borrow_mut().pop_front();
            let Some(ev) = ev else { break };
            // Lo del webview del mininavegador es suyo (título, historial, Escape…).
            if self.mini_event(&ev, ctx) {
                continue;
            }
            self.life_observe(&ev);
            match ev {
                WebEvent::Title(id, t) => {
                    if let Some(i) = self.tab_index(id) {
                        self.tabs[i].title = t;
                        self.touch_session();
                    }
                }
                WebEvent::Url(id, u) => {
                    if let Some(i) = self.tab_index(id) {
                        if u != "about:blank" {
                            self.tabs[i].url = u;
                            self.touch_session();
                        }
                    }
                }
                WebEvent::LoadStart(id) => {
                    if let Some(l) = self.life.tabs.get_mut(&id) {
                        l.load_error = None;
                    }
                    if let Some(i) = self.tab_index(id) {
                        self.tabs[i].loading = true;
                    }
                }
                WebEvent::LoadEnd(id) => {
                    if let Some(i) = self.tab_index(id) {
                        self.tabs[i].loading = false;
                        if self.spare.is_none() && self.spare_at.is_none() {
                            self.spare_at = Some(Instant::now() + Duration::from_millis(1500));
                        }
                        if !self.first_load_logged && self.tabs[i].url != "about:blank" {
                            self.first_load_logged = true;
                            let u = self.tabs[i].url.clone();
                            self.mark(&format!("primera página cargada: {}", short_url(&u)));
                        }
                    }
                }
                WebEvent::Favicon(id, png, own) => {
                    if let Some(i) = self.tab_index(id) {
                        if let Some(tex) = favicon_texture(ctx, id, &png) {
                            self.tabs[i].favicon = Some(tex);
                            if let Some(path) = favicon_path(&self.profile, &self.tabs[i].url).filter(|_| own) {
                                let _ = std::fs::create_dir_all(path.parent().unwrap());
                                let _ = std::fs::write(path, &png);
                            }
                        }
                    }
                }
                WebEvent::History(id, b, f) => {
                    if let Some(i) = self.tab_index(id) {
                        self.tabs[i].can_back = b;
                        self.tabs[i].can_forward = f;
                    }
                }
                WebEvent::Audio(id, on) => {
                    if let Some(i) = self.tab_index(id) {
                        self.tabs[i].audible = on;
                    }
                }
                WebEvent::Fullscreen(id, on) => {
                    if on && !self.desk.visible() && self.tabs.get(self.active).map(|t| t.id) == Some(id) {
                        if !self.fullscreen_web {
                            self.fullscreen_by = Some((id, ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))));
                        }
                        self.fullscreen_web = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                        self.placed = None;
                    } else if !on && self.fullscreen_by.is_some_and(|(f, _)| f == id) {
                        self.leave_fullscreen(ctx);
                    }
                }
                WebEvent::Key(_, vk, c, s, a) => {
                    if let Some(a) = shortcuts::action(vk, c, s, a) {
                        self.act(a, ctx);
                    }
                }
                WebEvent::KeyAsk(id, vk, c, s, a) => self.key_wait = Some((id, vk, c, s, a, Instant::now())),
                WebEvent::KeyAnswer(id, used) => {
                    if let Some((_, vk, c, s, a, _)) = self.key_wait.take_if(|k| k.0 == id) {
                        if let Some(a) = shortcuts::action(vk, c, s, a).filter(|_| !used) {
                            self.act(a, ctx);
                        }
                    }
                }
                WebEvent::NewTab(from, url) => self.new_tab_from(from, &url),
                WebEvent::CloseRequested(id) => self.page_close(id),
                WebEvent::Blocked(from, url) => {
                    // Una página que insiste no llena la pantalla de avisos: uno por dirección.
                    if !self.blocked.iter().any(|(f, u)| *f == from && *u == url) && self.blocked.len() < 50 {
                        self.blocked.push((from, url));
                        self.kit.toasts.with_action(
                            kit::toast::ToastKind::Warning,
                            i18n::tr("Ventana emergente bloqueada"),
                            i18n::tr("Abrir"),
                            contexts::TOAST_POPUP | (self.blocked.len() - 1) as u64,
                        );
                    }
                }
                // Mayús+clic en un enlace: mininavegador (Surf: disposición `new-window`).
                WebEvent::MiniBrowser(_, url) => self.mini_open(&url),
                WebEvent::Adopt(sid, url, from) => {
                    // La abrió el mininavegador: pasa a ser pestaña para que la ventana nueva conserve a quien la abrió.
                    if self.mini.id() == Some(from) {
                        self.mini_promote();
                    }
                    // La reserva pasa a ser una pestaña normal, justo detrás de la que la abrió.
                    if let Some((id, webtab)) = self.spare.take().filter(|(id, _)| *id == sid) {
                        let mut t = Tab::new(id, &url);
                        t.web = Some(webtab);
                        t.loading = true;
                        t.opener = Some(from);
                        let at = (self.tab_index(from).unwrap_or(self.active) + 1).min(self.tabs.len());
                        self.tabs.insert(at, t);
                        self.activate(at);
                        self.spare_at = Some(Instant::now() + Duration::from_millis(600));
                    }
                }
                WebEvent::Edge(_, "top") => {
                    if self.settings.collapsible_topbar {
                        self.topbar_until = Some(Instant::now() + Duration::from_millis(900));
                    }
                }
                WebEvent::FPip(id, msg) => self.fpip_event(ctx, id, &msg),
                WebEvent::Edge(_, _) => {
                    if self.sidebar_hidden {
                        self.peek_until = Some(Instant::now() + Duration::from_millis(900));
                    }
                }
                WebEvent::Focus(_) => {
                    self.kit_web_focus();
                    self.ext_web_focus();
                }
                WebEvent::Ext(msg, url) => self.ext_ipc(&msg, &url),
                WebEvent::Plumb(id, ev) => self.plumb_event(id, ev, ctx),
                WebEvent::Life(id, e) => self.life_event(id, e),
            }
        }
    }

    /// Todo lo que vive en memoria, al disco (al salir y cuando Windows se apaga).
    fn save_all(&mut self) {
        self.save_session();
        self.ctx_flush_idb(true);
        self.life_exit();
        self.desk.flush();
    }

    /// Después de `pump`: pantalla completa que ya no corresponde y atajos que la página no contestó.
    fn after_pump(&mut self, ctx: &egui::Context) {
        if let Some((id, _)) = self.fullscreen_by {
            let showing = !self.desk.visible() && self.tabs.get(self.active).is_some_and(|t| t.id == id && t.web.is_some());
            if !showing {
                self.leave_fullscreen(ctx);
            }
        }
        // Sin respuesta (visor de PDF, marco de otro sitio, página ocupada): el atajo es de la aplicación.
        const WAIT: Duration = Duration::from_millis(150);
        if let Some((_, vk, c, s, a, at)) = self.key_wait {
            match WAIT.checked_sub(at.elapsed()) {
                Some(left) => ctx.request_repaint_after(left + Duration::from_millis(5)),
                None => {
                    self.key_wait = None;
                    if let Some(a) = shortcuts::action(vk, c, s, a) {
                        self.act(a, ctx);
                    }
                }
            }
        }
    }

    fn command_bar(&mut self, ctx: &egui::Context, full: Rect) {
        let Some(mut bar) = self.bar.take() else { return };
        self.life_feed_bar(&mut bar);
        bar.vision = self.chat_shot_bar_ready();
        bar.modal = self.kit.dropdown.is_some() || self.kit.menu.is_some() || self.chat.prompts.editor.is_some() || self.chat.prompts.confirm.is_some();
        let (rect, out) = bar.show(ctx, full, &self.tabs, &mut self.icons);
        self.overlays.push((rect, cmdbar::RADIUS));
        if let Some(pk) = self.chat.picker.as_mut() {
            pk.bar_rect = Some(rect);
        }
        // Halo de la barra de comandos (`0 0 89px rgba(0,0,0,.18)`) y anillo suavizado de su contorno: egui no puede
        // pintarlos sobre la página.
        render::shadow::add(&[kit::Shadow { rect, radius: cmdbar::RADIUS, offset: egui::Vec2::ZERO, blur: 89.0, spread: 0.0, color: kit::rgba(0, 0, 0, 0.18) }], &[cmdbar::edge(rect)], &[]);
        match out {
            cmdbar::Outcome::None => self.bar = Some(bar),
            cmdbar::Outcome::Close => {
                self.bar = Some(bar);
                self.close_bar();
            }
            cmdbar::Outcome::Note => self.notes_new_tab(),
            cmdbar::Outcome::Ask(text) => self.chat_ask_text(&text),
            cmdbar::Outcome::Tab(id) => {
                if let Some(i) = self.tab_index(id) {
                    self.activate(i);
                }
            }
            cmdbar::Outcome::Go(text) => {
                let url = normalize(&text, &self.settings);
                self.life_typed(&text, &url);
                if bar.new_tab || self.desk.visible() || self.tabs.is_empty() {
                    self.new_tab(&url, true);
                } else if let Some(t) = self.tabs.get_mut(self.active) {
                    t.url = url.clone();
                    // Si su página se había caído, la dirección nueva la vuelve a crear.
                    if t.web.is_none() {
                        self.life.tab(t.id).crash = None;
                    }
                    if let Some(w) = &t.web {
                        w.navigate(&url);
                        w.focus();
                    }
                }
            }
        }
    }

    fn resize_edges(&self, ui: &mut egui::Ui, full: Rect, ctx: &egui::Context) {
        use egui::viewport::ResizeDirection as D;
        let (maximized, fullscreen) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
        if maximized || fullscreen {
            return;
        }
        let e = 4.0;
        let zones = [
            (Rect::from_min_max(full.left_top(), pos2(full.left() + e * 2.0, full.top() + e * 2.0)), D::NorthWest, egui::CursorIcon::ResizeNwSe),
            (Rect::from_min_max(pos2(full.right() - e * 2.0, full.top()), pos2(full.right(), full.top() + e * 2.0)), D::NorthEast, egui::CursorIcon::ResizeNeSw),
            (Rect::from_min_max(pos2(full.left(), full.bottom() - e * 2.0), pos2(full.left() + e * 2.0, full.bottom())), D::SouthWest, egui::CursorIcon::ResizeNeSw),
            (Rect::from_min_max(pos2(full.right() - e * 2.0, full.bottom() - e * 2.0), full.right_bottom()), D::SouthEast, egui::CursorIcon::ResizeNwSe),
            (Rect::from_min_max(full.left_top(), pos2(full.right(), full.top() + e)), D::North, egui::CursorIcon::ResizeVertical),
            (Rect::from_min_max(pos2(full.left(), full.bottom() - e), full.right_bottom()), D::South, egui::CursorIcon::ResizeVertical),
            (Rect::from_min_max(full.left_top(), pos2(full.left() + e, full.bottom())), D::West, egui::CursorIcon::ResizeHorizontal),
            (Rect::from_min_max(pos2(full.right() - e, full.top()), full.right_bottom()), D::East, egui::CursorIcon::ResizeHorizontal),
        ];
        for (n, (r, dir, cur)) in zones.into_iter().enumerate() {
            let resp = ui.interact(r, ui.scope_id().with(("edge", n)), Sense::drag());
            if resp.hovered() || resp.dragged() {
                ctx.set_cursor_icon(cur);
            }
            if resp.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
            }
        }
    }
}

/// Texto en una línea con «…» si no cabe en `max_w`.
fn ellipsize(p: &egui::Painter, text: &str, font: egui::FontId, color: Color32, max_w: f32) -> Arc<egui::Galley> {
    ellipsize_ls(p, text, font, color, max_w, 0.0)
}

/// Como `text-overflow: ellipsis` de Chromium, con `letter-spacing`: el prefijo más largo que cabe junto con «…»
/// (sin quitar el espacio final: Surf enseña «Claude …»).
fn ellipsize_ls(p: &egui::Painter, text: &str, font: egui::FontId, color: Color32, max_w: f32, spacing: f32) -> Arc<egui::Galley> {
    let lay = |s: String| {
        let mut job = egui::text::LayoutJob::default();
        job.append(&s, 0.0, egui::TextFormat { font_id: font.clone(), color, extra_letter_spacing: spacing, ..Default::default() });
        p.layout_job(job)
    };
    let g = lay(text.to_owned());
    if g.size().x <= max_w {
        return g;
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if lay(chars[..mid].iter().collect::<String>() + "…").size().x <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lay(chars[..lo].iter().collect::<String>() + "…")
}

fn favicon_texture(ctx: &egui::Context, id: TabId, png: &[u8]) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(png).ok()?;
    let img = img.resize_exact(32, 32, image::imageops::FilterType::CatmullRom).to_rgba8();
    Some(ctx.load_texture(format!("fav{id}"), egui::ColorImage::from_rgba_unmultiplied([32, 32], &img), egui::TextureOptions::LINEAR))
}

/// Lo justo de una dirección para el registro: `https://sitio` (la ruta y la consulta pueden llevar datos privados).
pub(crate) fn short_url(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(u) => match u.host_str() {
            Some(h) => format!("{}://{h}", u.scheme()),
            None => format!("{}:", u.scheme()),
        },
        Err(_) => "(dirección no válida)".to_owned(),
    }
}

/// Caché de favicons por sitio: `<perfil>/favicons/<host>.png`.
fn favicon_path(profile: &std::path::Path, url: &str) -> Option<PathBuf> {
    let rest = url.split_once("://")?.1;
    let host: String = rest.split(['/', '?', '#']).next()?.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect();
    (!host.is_empty()).then(|| profile.join("favicons").join(format!("{host}.png")))
}

/// ¿Es una dirección de este equipo o de la red de casa? (`localhost`, IP privadas, `.local`, `nombre:puerto`.)
fn is_local_host(s: &str) -> bool {
    let auth = s.split(['/', '?', '#']).next().unwrap_or_default();
    if auth.starts_with('[') {
        let ip = auth.trim_start_matches('[').split(']').next().unwrap_or_default();
        return ip.parse::<std::net::Ipv6Addr>().is_ok_and(|a| a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local());
    }
    let (host, port) = match auth.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (auth, None),
    };
    let host = host.to_ascii_lowercase();
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified();
    }
    let named_port = !host.is_empty() && !host.contains('.') && port.is_some_and(|p| !p.is_empty() && p.parse::<u16>().is_ok());
    host == "localhost" || [".localhost", ".local", ".lan", ".home.arpa", ".internal"].iter().any(|t| host.ends_with(t)) || named_port
}

fn normalize(input: &str, settings: &Settings) -> String {
    let s = input.trim();
    let has_scheme = s.split_once(':').map(|(a, _)| !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '+') && !a.contains('.')).unwrap_or(false);
    if has_scheme && (s.contains("://") || s.starts_with("about:") || s.starts_with("data:")) {
        s.to_owned()
    } else if !s.contains(' ') && is_local_host(s) {
        // El router, un servidor en marcha en el equipo…: casi nunca tienen https.
        format!("http://{s}")
    } else if !s.contains(' ') && s.contains('.') {
        format!("https://{s}")
    } else {
        settings.search_url(s)
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if life::shutdown::take() {
            // Windows se apaga o cierra la sesión: no habrá `on_exit`.
            self.mark("Windows se apaga: guardando");
            self.notes_title_commit();
            self.notes_full_title_commit();
            for h in [&self.notes.side, &self.notes.full].into_iter().flatten() {
                h.flush();
            }
            self.save_all();
            self.notes.persist();
        }
        self.settings_logic(ctx);
        // Notificaciones de las webs: aquí y no en `ui`, que con la ventana minimizada no se llama.
        self.plumb_notes_logic(ctx);
        // Reproductor flotante: también con la ventana principal minimizada.
        self.fpip_frame(ctx);
        let minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        if minimized != self.was_minimized {
            self.was_minimized = minimized;
            self.window_minimized(ctx, minimized);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.first_frame {
            self.first_frame = false;
            self.main_hwnd = win::hwnd_of(frame.embedded_views());
            if let Some(h) = self.main_hwnd {
                win::round_window(h);
                life::shutdown::watch(h, ctx.clone());
                win::edge_watch(h, ctx.clone());
            }
            // Fondo del escritorio del contexto activo (ver `contexts/`).
            if let Some(path) = self.ctx_wallpaper_path() {
                let max = (ctx.input(|i| i.max_texture_side) as u32).min(3840);
                let pal = self.ctx_palette();
                self.wall_rx = Some(wallpaper::load_async(path, max, 2560.0, pal, ctx.clone()));
            }
            if let Ok(t) = std::env::var("SURF_TEST_BAR") {
                // Solo para pruebas: abre la barra de comandos con un texto.
                self.bar = Some(cmdbar::CmdBar::new(true, t));
            }
            self.mark("primer fotograma");
        }
        self.poll_wallpaper(&ctx);
        // Grosor del texto como Skia: cobertura cruda para texto oscuro, gamma 0,45 para texto claro (ver render/text.rs).
        render::text::sync(&ctx, self.tk.tab_fg, render::linear_blending(frame));
        render::stats::frame(frame.info());
        self.mini.repaint = Some(ctx.clone());
        self.ctx_frame(&ctx);
        self.pump(&ctx);
        self.after_pump(&ctx);
        self.life_frame(&ctx);
        self.settings_frame(&ctx);
        // Bloc de notas: eventos de sus editores; y al cerrar la ventana, antes se recogen sus cambios sin enviar.
        self.notes_frame(&ctx);
        self.chat_frame(&ctx);
        if ctx.input(|i| i.viewport().close_requested()) && self.notes_closing(&ctx) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }

        // Atajos con el foco en la interfaz.
        let keys: Vec<Action> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. } => shortcuts::from_egui(*key, *modifiers),
                    _ => None,
                })
                .collect()
        });
        for a in keys {
            if a == Action::Escape && self.bar.is_none() {
                continue;
            }
            self.act(a, &ctx);
        }

        // Pestaña activa sin cargar → crear su webview ahora (con el escritorio a la vista no hay pestaña activa).
        if let Some(t) = self.tabs.get(self.active).filter(|t| !self.desk.visible() && notes::note_of_url(&t.url).is_none()) {
            if let Some(wait) = webguard::rest().filter(|_| t.web.is_none()) {
                ctx.request_repaint_after(wait);
            } else if t.web.is_none() && !self.life.hold(t.id) {
                let (id, url) = (t.id, t.url.clone());
                match self.web.create(frame.embedded_views(), id, &url) {
                    Ok(w) => {
                        webguard::succeeded(id);
                        self.plumb.fresh_view(id);
                        self.tabs[self.active].web = Some(w);
                        self.tabs[self.active].loading = true;
                        self.mark(&format!("webview #{id} creado → {}", short_url(&url)));
                    }
                    Err(e) => {
                        self.mark(&format!("ERROR al crear el webview: {e}"));
                        // Dos esperas cortadas seguidas: página de error con «Recargar» en vez de otra congelación.
                        if webguard::give_up(id, &e) {
                            self.life.tab(id).crash = Some(life::page::Failure::RenderExited);
                        }
                    }
                }
            }
        }

        // Webview de reserva para ventanas emergentes: se crea con calma, fuera del arranque.
        if self.spare.is_none() && webguard::rest().is_none() && self.spare_at.is_some_and(|t| t <= Instant::now()) {
            self.spare_at = None;
            let id = self.next_id;
            self.next_id += 1;
            if let Ok(w) = self.web.create(frame.embedded_views(), id, "") {
                *self.web.spare.borrow_mut() = Some((id, w.core()));
                self.spare = Some((id, w));
            }
        } else if self.spare_at.is_some() {
            ctx.request_repaint_after(Duration::from_millis(300));
        }

        let full = ui.max_rect();
        let p = ui.painter().clone();
        self.paint_window_bg(&p, full);
        let now = Instant::now();
        // Ratón: lo que ve egui o, mientras hay un panel superpuesto abierto, la posición real (el ratón puede estar
        // parado, o encima de la página, y entonces egui no recibe nada).
        let mut pointer = ctx.input(|i| i.pointer.latest_pos());
        // Bordes tocados con la página sin responder (ver `win::edge_watch`); el hilo solo mira si hay barras escondidas.
        win::EDGE_WATCH.store(self.test.is_none() && (self.sidebar_hidden || self.settings.collapsible_topbar), std::sync::atomic::Ordering::Relaxed);
        match win::EDGE_HIT.swap(0, std::sync::atomic::Ordering::Relaxed) {
            1 if self.sidebar_hidden => self.peek_until = Some(now + Duration::from_millis(900)),
            2 if self.settings.collapsible_topbar => self.topbar_until = Some(now + Duration::from_millis(900)),
            _ => {}
        }
        if let Some(t) = &self.test {
            // En pruebas manda el ratón sintético, no el real.
            pointer = t.pointer.or(pointer);
        } else if self.topbar_until.is_some() || self.peek_until.is_some() {
            if let Some((x, y)) = self.main_hwnd.and_then(win::cursor_in_client) {
                let ppp = ctx.pixels_per_point();
                let q = pos2(x as f32 / ppp, y as f32 / ppp);
                pointer = full.contains(q).then_some(q);
            }
        }

        // Huecos de las barras superpuestas (barra lateral asomada, barra superior colapsable) para este fotograma.
        let mut bar_holes: Vec<(Rect, f32)> = Vec::new();
        let web_rect = if self.fullscreen_web {
            full
        } else if self.horizontal() {
            // Pestañas horizontales: una sola barra de 50 px arriba y la página a todo el ancho (`contexts/horizontal.rs`).
            let bar = Rect::from_min_max(full.left_top(), pos2(full.right(), full.top() + contexts::horizontal::BAR_H));
            let web = Rect::from_min_max(pos2(full.left(), bar.bottom()), full.right_bottom());
            if self.desk.visible() {
                self.desktop(ui, full, web, &ctx);
            } else {
                self.paint_panel(&p, full, web, None);
            }
            let web = self.notes_panel(ui, full, web, &ctx, frame.embedded_views());
            self.ctx_hbar(ui, full, bar, &ctx);
            self.resize_edges(ui, full, &ctx);
            web
        } else {
            let collapsible = self.settings.collapsible_topbar;
            let top_h = if collapsible { 0.0 } else { TOPBAR_H };
            let side_w = if self.sidebar_hidden { 0.0 } else { self.kit.side_w };
            let web = Rect::from_min_max(pos2(full.left() + side_w, full.top() + top_h), full.right_bottom());
            // El velo de la zona web (lo que asoma en las esquinas redondeadas de la página), o el escritorio.
            if self.desk.visible() {
                self.desktop(ui, full, web, &ctx);
            } else {
                self.paint_panel(&p, full, web, None);
            }
            // Bloc de notas: el panel derecho estrecha la página.
            let web = self.notes_panel(ui, full, web, &ctx, frame.embedded_views());
            let side = Rect::from_min_max(pos2(full.left(), full.top() + top_h), pos2(full.left() + self.kit.side_w, full.bottom()));
            if !self.sidebar_hidden {
                self.sidebar(ui, full, side, false);
            }
            if !collapsible {
                self.topbar(ui, full, Rect::from_min_max(full.left_top(), pos2(full.right(), full.top() + TOPBAR_H)), &ctx, false);
            }

            // Barras superpuestas a la página: su hueco en el webview se declara después de `self.overlays.clear()`.
            // La caja que egui da de su `Area` es la de la barra entera, así que con el hueco declarado los flotantes
            // que caen dentro (vista previa del contexto, tooltips) no sustituyen a la barra en `kit::holes`.
            let time = ctx.input(|i| i.time);
            // Mientras hay un menú, un arrastre o un renombrado que viene de la barra, no se esconde.
            let busy = self.kit.modal_open() || self.kit_dragging() || self.kit.rename.is_some() || self.scopes.rename.is_some();
            // Barra lateral oculta: asoma por encima de la página al tocar el borde izquierdo.
            if self.sidebar_hidden {
                if pointer.is_some_and(|q| q.x <= full.left() + 14.0 || (self.peek_until.is_some() && side.contains(q))) || (busy && self.peek_until.is_some()) {
                    self.peek_until = Some(now + Duration::from_millis(300));
                }
                let on = self.peek_until.is_some_and(|t| t > now);
                if !on {
                    self.peek_until = None;
                }
                let (t, moving) = self.peek_slide.step(on, time, PEEK_SECS, PEEK_EASE);
                let r = side.translate(vec2(-self.kit.side_w * (1.0 - t), 0.0));
                let shown = r.intersect(full);
                if t > 0.0 && shown.width() >= 0.5 {
                    // Sin `constrain` (egui la metería entera en la ventana y su caja sería la de la barra fuera) ni
                    // `fade_in` (los primeros fotogramas saldría translúcida sobre el cristal).
                    egui::Area::new(egui::Id::unique("surf-peek-area")).order(egui::Order::Middle).fixed_pos(r.min).constrain(false).fade_in(false).show(&ctx, |ui| {
                        ui.set_clip_rect(shown);
                        ui.allocate_rect(r, Sense::hover());
                        self.sidebar(ui, full, r, true);
                    });
                    let (h, behind) = self.peek_slide.hole(shown, time);
                    bar_holes.push((h, 0.0));
                    if behind {
                        ctx.request_repaint();
                    }
                } else {
                    self.peek_slide.gone();
                }
                if moving {
                    ctx.request_repaint();
                } else if on {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
            }
            // Barra superior colapsable: superpuesta; aparece al tocar el borde superior y se oculta 350 ms después de salir.
            if collapsible {
                let bar = Rect::from_min_max(full.left_top(), pos2(full.right(), full.top() + TOPBAR_H));
                if pointer.is_some_and(|q| q.y <= full.top() + 6.0 || (self.topbar_until.is_some() && bar.contains(q))) || (busy && self.topbar_until.is_some()) {
                    self.topbar_until = Some(now + Duration::from_millis(350));
                }
                let on = self.topbar_until.is_some_and(|t| t > now);
                if !on {
                    self.topbar_until = None;
                }
                let (t, moving) = self.top_slide.step(on, time, TOP_SECS, TOP_EASE);
                let r = bar.translate(vec2(0.0, -TOPBAR_H * (1.0 - t)));
                let shown = r.intersect(full);
                if t > 0.0 && shown.height() >= 0.5 {
                    egui::Area::new(egui::Id::unique("surf-topbar-area")).order(egui::Order::Foreground).fixed_pos(r.min).constrain(false).fade_in(false).show(&ctx, |ui| {
                        ui.set_clip_rect(shown);
                        ui.allocate_rect(r, Sense::hover());
                        self.topbar(ui, full, r, &ctx, true);
                    });
                    let (h, behind) = self.top_slide.hole(shown, time);
                    if behind {
                        ctx.request_repaint();
                    }
                    if h.is_positive() {
                        // Esquinas de abajo redondeadas como las de la página: el hueco sube un radio por encima de la
                        // ventana (sus esquinas de arriba quedan fuera) y su contorno se suaviza sobre la página con
                        // `render::shadow`, como los menús del kit, que pinta también la sombra de la regla de Surf. El
                        // borde de abajo va a píxel entero (la barra mide 42,5): así el contorno suavizado solo está en
                        // las esquinas y la raya de debajo es la sombra `0 1px 0`.
                        let ppp = ctx.pixels_per_point();
                        let floor = |y: f32| (y * ppp).floor() / ppp;
                        let hole = Rect::from_min_max(pos2(h.left(), h.top() - WEB_RADIUS), pos2(h.right(), floor(h.bottom())));
                        let shape = Rect::from_min_max(pos2(r.left(), r.top() - WEB_RADIUS), pos2(r.right(), floor(r.bottom())));
                        // Donde egui ya pinta (la botonera a la izquierda de la página) no hace falta.
                        let chrome = Rect::from_min_max(full.left_top(), pos2(web.left(), full.bottom()));
                        let shadow = |offset: f32, blur: f32, alpha: u8| kit::Shadow { rect: shape, radius: WEB_RADIUS, offset: vec2(0.0, offset), blur, spread: 0.0, color: Color32::from_black_alpha(alpha) };
                        // `box-shadow: 0 1px 0 rgba(0,0,0,.06), 0 6px 18px rgba(0,0,0,.08)` (spec 02).
                        render::shadow::add(&[shadow(1.0, 0.0, 15), shadow(6.0, 18.0, 20)], &[], &[chrome].into_iter().filter(|c| c.is_positive()).collect::<Vec<_>>());
                        // El color de la barra cambia mucho de un lado a otro (cristal sobre el fondo): el hueco va en dos
                        // mitades solapadas, cada una con el color de su esquina. Se solapan al menos un radio a cada lado de
                        // una costura en píxeles enteros, así que su unión no tiene muescas, y en la costura no se pinta
                        // contorno (allí debajo está la barra).
                        let o = (WEB_RADIUS * ppp).ceil() / ppp;
                        let mid = (hole.center().x * ppp).round() / ppp;
                        let halves = [Rect::from_min_max(hole.min, pos2(mid + o, hole.bottom())), Rect::from_min_max(pos2(mid - o, hole.top()), hole.max)];
                        let inset = 3.0;
                        let colors = [
                            self.topbar_color_at(full, r, pos2(r.left() + inset, r.bottom() - inset)),
                            self.topbar_color_at(full, r, pos2(r.right() - inset, r.bottom() - inset)),
                        ];
                        let edges: Vec<render::shadow::Edge> = halves.iter().zip(colors).map(|(&rect, color)| render::shadow::Edge { rect, radius: WEB_RADIUS, color, bottom: None }).collect();
                        let seam = Rect::from_min_max(pos2(mid - o - 1.0, hole.top()), pos2(mid + o + 1.0, hole.bottom() + 1.0));
                        let clips: Vec<Rect> = [chrome, seam].into_iter().filter(|c| c.is_positive()).collect();
                        render::shadow::add(&[], &edges, &clips);
                        bar_holes.extend(halves.iter().map(|&h| (h, WEB_RADIUS)));
                    } else {
                        bar_holes.push((h, 0.0));
                    }
                } else {
                    self.top_slide.gone();
                }
                if moving {
                    ctx.request_repaint();
                } else if on {
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
            }
            self.resize_edges(ui, full, &ctx);
            web
        };
        if self.notes_full_note().is_some() {
            // Pestaña de nota: en la zona de la página va la nota a pantalla completa, no una vista de página.
            self.notes_full(ui, full, web_rect, &ctx, frame.embedded_views());
        } else if !self.desk.visible() && !self.mini_covers_page() {
            // Foto de la página para el cajón de Mis cosas, debajo de la página (`stuff/backdrop.rs`).
            if self.tabs.get(self.active).map(|t| t.id).is_some_and(|id| self.fpip.tab() == Some(id)) {
                // La página está en la ventana flotante: aquí, el aviso para traerla.
                self.fpip_placeholder(ui, web_rect);
            } else {
                self.stuff_under_page(ui, web_rect);
                egui::EmbeddedView::new(web_id()).above().show_in(ui, web_rect);
            }
        }
        self.overlays.clear();
        self.overlays.extend(bar_holes);
        self.mini_show(&ctx, web_rect);
        self.stuff_show(&ctx, full, web_rect);
        self.command_bar(&ctx, full);
        self.ext_show(&ctx, frame.embedded_views(), full);
        self.plumb_show(&ctx, full, web_rect);
        // Chat: herramienta de captura sobre la página y editor de prompts (debajo de menús y avisos del kit).
        self.chat_show(&ctx, full, web_rect);
        self.kit_show(&ctx, full, web_rect);
        self.notes_overlays(&ctx, full);
        self.life_show(&ctx, web_rect);
        self.glue_frame(&ctx, full);

        if let Some(t) = self.dirty_session {
            if t.elapsed().as_millis() > 800 {
                self.save_session();
            } else {
                ctx.request_repaint_after(Duration::from_millis(900));
            }
        }
        if let Some((path, when)) = self.shot.clone() {
            if Instant::now() >= when {
                self.shot = None;
                let c2 = ctx.clone();
                ctx.request_screenshot(move |img| {
                    let _ = image::save_buffer(&path, img.as_raw(), img.width() as u32, img.height() as u32, image::ColorType::Rgba8);
                    c2.send_viewport_cmd(egui::ViewportCommand::Close);
                });
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if raw.viewport_id == settings::viewport_id() {
            self.settings_input_hook(ctx, raw);
            return;
        }
        let Some(t) = &mut self.test else {
            self.kit.filter_input(raw);
            return;
        };
        for cmd in t.drain(raw) {
            match cmd {
                testctl::Cmd::Shot(path) => {
                    ctx.request_screenshot(move |img| {
                        let _ = image::save_buffer(&path, img.as_raw(), img.width() as u32, img.height() as u32, image::ColorType::Rgba8);
                    });
                    ctx.request_repaint();
                }
                testctl::Cmd::Toast(kind, text) => {
                    if let Some(k) = kit::toast::ToastKind::parse(&kind) {
                        self.kit.toasts.push(k, text);
                    }
                    ctx.request_repaint();
                }
                testctl::Cmd::KitDemo(what) => {
                    self.kit_demo(&what);
                    ctx.request_repaint();
                }
                testctl::Cmd::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                testctl::Cmd::SettingsPage(p) => {
                    self.open_settings(ctx);
                    if let Some(p) = settings::Page::parse(&p) {
                        self.setwin.set_page(p);
                    }
                }
                testctl::Cmd::Notes(verb, arg) => self.notes_test(&verb, &arg, ctx),
                testctl::Cmd::Stuff(verb, arg) => self.stuff_test(&verb, &arg, ctx),
                testctl::Cmd::Ext(c) => {
                    self.ext_test(&c);
                    ctx.request_repaint();
                }
                testctl::Cmd::Plumb(c) => self.plumb_test(&c, ctx),
                testctl::Cmd::Life(c) => {
                    self.life_test(&c, ctx);
                    ctx.request_repaint();
                }
                testctl::Cmd::Ctx(c) => {
                    self.ctx_test(&c, ctx);
                    ctx.request_repaint();
                }
                testctl::Cmd::Events(_) | testctl::Cmd::Drop(..) => {}
            }
        }
        self.settings_wake_for_tests(ctx);
        if self.test.is_some() {
            // Las pruebas corren con la ventana detrás; los campos de texto solo escriben con la ventana en primer plano.
            raw.focused = true;
        }
        self.kit.filter_input(raw);
    }

    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        let ppp = ctx.pixels_per_point();
        let px = |r: &Rect| [(r.left() * ppp).round() as i32, (r.top() * ppp).round() as i32, (r.width() * ppp).round() as i32, (r.height() * ppp).round() as i32];
        let view = output.platform_output.embedded_views.iter().find(|v| v.id == web_id());
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        // La pestaña activa aún no tiene webview (se crea al principio del fotograma siguiente): la anterior sigue a
        // la vista hasta entonces. Ocultar antes una página que tiene el teclado deja a WebView2 sin terminar el
        // controlador nuevo y la app se cuelga esperándolo (Escape en la barra de comandos → clic en una pestaña
        // sin cargar).
        let shown_key = egui::Id::unique("surf-shown-web");
        let pending = !self.desk.visible()
            && self.tabs.get(self.active).is_some_and(|t| t.web.is_none() && !self.life.hold(t.id) && notes::note_of_url(&t.url).is_none() && t.last_active.elapsed() < Duration::from_secs(1));
        let keep = if pending { ctx.data(|d| d.get_temp::<TabId>(shown_key)) } else { None };
        let radius = if self.fullscreen_web { 0 } else { (WEB_RADIUS * ppp).round() as i32 };
        let floating = self.fpip.tab();
        for t in &self.tabs {
            let Some(w) = &t.web else { continue };
            // En la ventana flotante: ni se coloca ni se oculta desde aquí.
            if floating == Some(t.id) {
                continue;
            }
            match (Some(t.id) == active_id, view) {
                (true, Some(v)) => {
                    let r = px(&v.visible);
                    // Huecos: lo que egui pinta encima, con la forma exacta de nuestros flotantes cuando la conocemos.
                    let holes: Vec<[i32; 5]> = kit::holes(&v.egui_paint_areas, &self.overlays, v.visible)
                        .iter()
                        .map(|(h, rad)| {
                            let q = px(h);
                            [q[0] - r[0], q[1] - r[1], q[2], q[3], (rad * ppp).round() as i32]
                        })
                        .collect();
                    let same = matches!(&self.placed, Some((id, pr, ph, rad)) if *id == t.id && *pr == r && *ph == holes && *rad == radius);
                    if !same {
                        w.place(r[0], r[1], r[2], r[3]);
                        render::shadow::set_region(w.hwnd, (r[0], r[1]), r[2], r[3], radius, &holes, ppp);
                        w.show(true);
                        self.placed = Some((t.id, r, holes, radius));
                        ctx.data_mut(|d| d.insert_temp(shown_key, t.id));
                    }
                }
                _ if keep == Some(t.id) => {}
                _ => w.show(false),
            }
        }
        self.notes_place(ctx, output);
        self.mini_place(ctx, output);
        // Sombras y bordes suavizados de los flotantes encima de la página (ventana superpuesta; render/shadow.rs).
        render::shadow::present(self.main_hwnd, ppp, ctx.content_rect());
    }

    fn on_exit(&mut self) {
        self.plumb_exit();
        self.save_all();
        self.notes_exit();
    }

}

fn main() -> eframe::Result {
    // `surf-rs --import <perfil de Surf> …`: importa sin abrir la ventana y sale (ver `import/cli.rs`).
    if let Some(code) = import::cli::maybe_run() {
        std::process::exit(code);
    }
    life::shutdown::log_panics(profile_dir().join("panic.log"));
    let t0 = life::startup::process_start();
    // Reinicio pedido por otra instancia (reimportar, «Recargar aplicación»): esperar a que termine (`glue::relaunch`).
    let relaunch = glue::relaunch::args();
    if let Some(pid) = relaunch.wait_pid {
        glue::relaunch::wait_for(pid);
    }
    // Instancia única por perfil: si ya hay una ventana, le pasa las URL y sale (ver `plumb/single.rs`).
    if let Some(code) = plumb::single::handoff(&profile_dir()) {
        std::process::exit(code);
    }
    // Primer arranque con un perfil de Surf a mano, o reimportación: la pantalla de importar va antes que la app
    // (`glue::firstrun`). Entonces no se precalienta WebView2: la importación escribe en su perfil.
    let fresh = glue::firstrun::profile_is_fresh(&profile_dir());
    // Una reimportación cortada a mitad (cierre, corte de luz) se repite con el mismo modo.
    let reimport = relaunch.reimport.or_else(|| glue::firstrun::interrupted_reimport(&profile_dir()));
    let source = if fresh || reimport.is_some() { glue::firstrun::source() } else { None };
    let start = glue::firstrun::decide(fresh, source, reimport);
    let mut notes = Vec::new();
    if reimport.is_some() && start == glue::firstrun::Start::Normal {
        notes.push("reimportar: no se encuentra el perfil de Surf; arranque normal".to_owned());
    }
    // El navegador de WebView2 arranca mientras se crean la ventana y el dispositivo gráfico.
    if start == glue::firstrun::Start::Normal {
        life::startup::prewarm(&web::Web::data_dir(&profile_dir()), &web::Web::browser_args());
    }
    let mut viewport = egui::ViewportBuilder::default().with_title("Surf Rust").with_inner_size([1500.0, 950.0]).with_min_inner_size([520.0, 360.0]).with_decorations(false);
    if let Some(icon) = glue::packaging::window_icon() {
        viewport = viewport.with_icon(icon);
    }
    if std::env::var_os("SURF_TOPMOST").is_some() {
        // Solo para pruebas: deja la ventana encima para poder capturarla.
        viewport = viewport.with_always_on_top();
    }
    if let Some((x, y)) = std::env::var("SURF_POS").ok().and_then(|s| s.split_once(',').map(|(a, b)| (a.parse::<f32>().unwrap_or(0.0), b.parse::<f32>().unwrap_or(0.0)))) {
        viewport = viewport.with_position([x, y]);
    }
    if let Some((w, h)) = std::env::var("SURF_SIZE").ok().and_then(|s| s.split_once('x').map(|(a, b)| (a.parse::<f32>().unwrap_or(1500.0), b.parse::<f32>().unwrap_or(950.0)))) {
        viewport = viewport.with_inner_size([w, h]);
    }
    if let Some(size) = life::winstate::initial_size(&profile_dir()) {
        viewport = viewport.with_inner_size(size);
    }
    let opts = life::startup::native_options(viewport);
    let r = eframe::run_native("surf", opts, Box::new(move |cc| Ok(Box::new(glue::shell::Shell::new(cc, t0, start, notes)))));
    // La ventana ya no está y las páginas están sueltas: que no quede el motor web vivo por detrás.
    life::startup::finish_browser(&profile_dir());
    r
}

#[cfg(test)]
mod address_tests {
    use super::*;

    #[test]
    fn local_addresses_use_http() {
        let s = Settings::default();
        for a in ["localhost", "localhost:3000/a", "127.0.0.1:8080", "192.168.1.1", "10.0.0.2/x?y", "nas.local", "mipc:8123", "[::1]:80"] {
            assert_eq!(normalize(a, &s), format!("http://{a}"));
        }
        for a in ["github.com", "8.8.8.8", "172.32.0.1", "sub.localhost.com", "a.com:8080"] {
            assert_eq!(normalize(a, &s), format!("https://{a}"));
        }
        assert_eq!(normalize("https://192.168.1.1", &s), "https://192.168.1.1");
        assert!(normalize("nota: comprar pan", &s).starts_with("http") && !normalize("nota:", &s).starts_with("http://nota"));
    }

    #[test]
    fn log_keeps_only_the_site() {
        assert_eq!(short_url("https://a.com/b?token=1#c"), "https://a.com");
        assert_eq!(short_url("file:///C:/privado.html"), "file:");
    }
}
