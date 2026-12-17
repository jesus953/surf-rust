//! Lado WebView2: las extensiones que tiene instaladas el perfil del motor (que las recuerda entre arranques) y
//! cómo se sincronizan con las carpetas de `<perfil>/ext` (añadir, quitar, activar/desactivar). Todas las llamadas
//! son asíncronas; los resultados llegan por `events` en el hilo de la interfaz.
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::rc::Rc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler, ProfileAddBrowserExtensionCompletedHandler,
    ProfileGetBrowserExtensionsCompletedHandler,
};
use windows::core::{Interface, BOOL, HSTRING, PWSTR};

#[derive(Debug)]
pub enum EngineEvent {
    /// Lista inicial: (id, activada).
    Listed(Vec<(String, bool)>),
    /// (id de carpeta, id en WebView2).
    Added(String, String),
    AddFailed(String, String),
    Removed(String),
    Enabled(String, bool),
    Failed(String),
}

pub type Loaded = Rc<RefCell<HashMap<String, ICoreWebView2BrowserExtension>>>;
type Events = Rc<RefCell<VecDeque<EngineEvent>>>;

pub struct Engine {
    profile: Option<ICoreWebView2Profile7>,
    /// Objetos de WebView2 por id (para quitar / activar).
    pub loaded: Loaded,
    pub events: Events,
    repaint: egui::Context,
    /// Versión del motor (`BrowserVersionString`), para pedir el CRX a la tienda.
    pub version: String,
}

fn ext_info(e: &ICoreWebView2BrowserExtension) -> Option<(String, bool)> {
    unsafe {
        let mut id = PWSTR::null();
        e.Id(&mut id).ok()?;
        let mut on = BOOL(0);
        e.IsEnabled(&mut on).ok()?;
        Some((take_pwstr(id), on.as_bool()))
    }
}

fn push(events: &Events, repaint: &egui::Context, ev: EngineEvent) {
    events.borrow_mut().push_back(ev);
    repaint.request_repaint();
}

impl Engine {
    pub fn new(repaint: egui::Context) -> Self {
        Self { profile: None, loaded: Default::default(), events: Default::default(), repaint, version: String::new() }
    }

    pub fn repaint(&self) -> egui::Context {
        self.repaint.clone()
    }

    pub fn attached(&self) -> bool {
        self.profile.is_some()
    }

    /// Versión mayor del motor (p. ej. "143.0.3650.80" → "143.0"), para `prodversion`.
    pub fn prodversion(&self) -> String {
        let mut it = self.version.split('.');
        match (it.next(), it.next()) {
            (Some(a), Some(b)) if a.parse::<u32>().is_ok() => format!("{a}.{b}"),
            _ => "131.0".into(),
        }
    }

    /// Se engancha al perfil del primer webview y pide la lista de extensiones que ya tiene instaladas.
    pub fn attach(&mut self, wv: &ICoreWebView2, env: Option<&ICoreWebView2Environment>) {
        if self.profile.is_some() {
            return;
        }
        if let Some(env) = env {
            unsafe {
                let mut v = PWSTR::null();
                if env.BrowserVersionString(&mut v).is_ok() {
                    self.version = take_pwstr(v);
                }
            }
        }
        let Some(profile) = wv.cast::<ICoreWebView2_13>().ok().and_then(|w| unsafe { w.Profile() }.ok()).and_then(|p| p.cast::<ICoreWebView2Profile7>().ok()) else {
            push(&self.events, &self.repaint, EngineEvent::Failed("WebView2 sin ICoreWebView2Profile7 (runtime demasiado antiguo)".into()));
            return;
        };
        let (ev, rp, loaded) = (self.events.clone(), self.repaint.clone(), self.loaded.clone());
        let r = unsafe {
            profile.GetBrowserExtensions(&ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |res, list| {
                let mut out = Vec::new();
                if let (Ok(()), Some(list)) = (res, list) {
                    let mut n = 0u32;
                    list.Count(&mut n)?;
                    for i in 0..n {
                        if let Ok(e) = list.GetValueAtIndex(i) {
                            if let Some(info) = ext_info(&e) {
                                loaded.borrow_mut().insert(info.0.clone(), e);
                                out.push(info);
                            }
                        }
                    }
                }
                push(&ev, &rp, EngineEvent::Listed(out));
                Ok(())
            })))
        };
        if let Err(e) = r {
            push(&self.events, &self.repaint, EngineEvent::Failed(format!("GetBrowserExtensions: {e}")));
        }
        self.profile = Some(profile);
    }

    /// Añade (o vuelve a añadir tras actualizar) la extensión de una carpeta. Con el mismo id, WebView2 se queda con la nueva.
    pub fn add(&self, expected_id: &str, dir: &Path) {
        let Some(profile) = &self.profile else { return };
        let (ev, rp, loaded) = (self.events.clone(), self.repaint.clone(), self.loaded.clone());
        let want = expected_id.to_owned();
        let w2 = want.clone();
        let r = unsafe {
            profile.AddBrowserExtension(
                &HSTRING::from(dir.as_os_str()),
                &ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |res, ext| {
                    match (res, ext.as_ref().and_then(ext_info)) {
                        (Ok(()), Some((id, _))) => {
                            if let Some(e) = ext {
                                loaded.borrow_mut().insert(id.clone(), e);
                            }
                            push(&ev, &rp, EngineEvent::Added(want.clone(), id));
                        }
                        (r, _) => push(&ev, &rp, EngineEvent::AddFailed(want.clone(), format!("{r:?}"))),
                    }
                    Ok(())
                })),
            )
        };
        if let Err(e) = r {
            push(&self.events, &self.repaint, EngineEvent::AddFailed(w2, e.to_string()));
        }
    }

    /// Quita la extensión del perfil del motor (deja de funcionar en todas las páginas al momento).
    pub fn remove(&self, id: &str) {
        let Some(e) = self.loaded.borrow_mut().remove(id) else { return };
        let (ev, rp, id2) = (self.events.clone(), self.repaint.clone(), id.to_owned());
        let r = unsafe {
            e.Remove(&BrowserExtensionRemoveCompletedHandler::create(Box::new(move |res| {
                push(&ev, &rp, if res.is_ok() { EngineEvent::Removed(id2) } else { EngineEvent::Failed(format!("Remove {id2}: {res:?}")) });
                Ok(())
            })))
        };
        if let Err(err) = r {
            push(&self.events, &self.repaint, EngineEvent::Failed(format!("Remove {id}: {err}")));
        }
    }

    pub fn enable(&self, id: &str, on: bool) {
        let Some(e) = self.loaded.borrow().get(id).cloned() else { return };
        let (ev, rp, id2) = (self.events.clone(), self.repaint.clone(), id.to_owned());
        let r = unsafe {
            e.Enable(
                on,
                &BrowserExtensionEnableCompletedHandler::create(Box::new(move |res| {
                    push(&ev, &rp, if res.is_ok() { EngineEvent::Enabled(id2, on) } else { EngineEvent::Failed(format!("Enable {id2}: {res:?}")) });
                    Ok(())
                })),
            )
        };
        if let Err(err) = r {
            push(&self.events, &self.repaint, EngineEvent::Failed(format!("Enable {id}: {err}")));
        }
    }

    /// Estado real en el motor: ¿cargada y activada?
    pub fn is_enabled(&self, id: &str) -> Option<bool> {
        self.loaded.borrow().get(id).and_then(ext_info).map(|(_, on)| on)
    }
}
