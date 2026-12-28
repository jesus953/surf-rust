//! Lo que se engancha en cada webview de página: fallos del proceso, visor de PDF, limpiador de YouTube, script de
//! estado (formularios, medios, cámara) y suspender/reanudar/silenciar.
use std::cell::RefCell;
use std::collections::HashMap;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{AddScriptToExecuteOnDocumentCreatedCompletedHandler, ExecuteScriptCompletedHandler, ProcessFailedEventHandler, TrySuspendCompletedHandler};
use windows::core::{Interface, HSTRING};
use wry::WebViewExtWindows;

use super::LifeEvent;
use crate::web::{TabId, WebEvent, WebTab};

/// Fallo de un proceso del motor (`COREWEBVIEW2_PROCESS_FAILED_KIND`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Se cayó el proceso del navegador: mueren todos los webviews.
    BrowserExited,
    /// Se cayó (o se mató) el proceso de la página.
    RenderExited,
    /// La página no responde.
    Unresponsive,
    /// Se cayó el proceso de un marco interno (la página sigue).
    FrameExited,
    /// GPU, utilidades…: WebView2 los recupera solo.
    Other(i32),
}

impl Failure {
    pub fn from_kind(k: COREWEBVIEW2_PROCESS_FAILED_KIND) -> Self {
        match k {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => Self::BrowserExited,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => Self::RenderExited,
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => Self::Unresponsive,
            COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED => Self::FrameExited,
            k => Self::Other(k.0),
        }
    }
    /// La vista ya no sirve: hay que recrearla.
    pub fn is_fatal(&self) -> bool {
        matches!(self, Self::RenderExited)
    }
}

/// Script de estado de la página (va en todas las páginas, solo en el marco principal): avisa cuando hay un formulario
/// escrito sin enviar, cuando suena vídeo/audio con volumen o hay imagen en imagen, y cuando la página usa cámara,
/// micrófono o comparte pantalla. El ahorro de memoria no descarga esas pestañas.
pub const LIFE_JS: &str = r#"(()=>{ if (window.top!==window || window.__surfLife) return; window.__surfLife=1;
const send=m=>{ try{ window.ipc.postMessage('surf-life:'+m); }catch(_){} };
let form=false; const setForm=v=>{ if(v!==form){ form=v; send('form:'+(v?1:0)); } };
addEventListener('input', e=>{ const t=e.target; if(!t||!t.tagName) return; const tag=t.tagName.toLowerCase();
  const text = tag==='textarea' || t.isContentEditable || (tag==='input' && !/^(search|button|submit|checkbox|radio|range|color|file|hidden|image|reset)$/i.test(t.type||'text'));
  if(text && String(t.value!=null ? t.value : (t.textContent||'')).length>0) setForm(true); }, {capture:true, passive:true});
addEventListener('submit', ()=>setForm(false), true);
let med=false; const chk=()=>{ let on=!!document.pictureInPictureElement;
  if(!on) for(const m of document.querySelectorAll('video,audio')) if(!m.paused && !m.ended && !m.muted && m.volume>0){ on=true; break; }
  if(on!==med){ med=on; send('media:'+(on?1:0)); } };
for (const n of ['play','playing','pause','ended','volumechange','emptied','enterpictureinpicture','leavepictureinpicture']) addEventListener(n, chk, true);
const md=navigator.mediaDevices; if(md){ let live=0; const down=()=>{ if(live>0 && --live===0) send('capture:0'); };
  const track=s=>{ try{ for(const t of s.getTracks()){ if(++live===1) send('capture:1'); let gone=false; const end=()=>{ if(!gone){ gone=true; down(); } };
    t.addEventListener('ended', end); const stop=t.stop.bind(t); t.stop=function(){ stop(); end(); }; } }catch(_){} return s; };
  for (const k of ['getUserMedia','getDisplayMedia']){ const f=md[k]; if(typeof f==='function') md[k]=function(...a){ return f.apply(this,a).then(track); }; } }
})();"#;

/// CSS del parche 29 (YouTube sin Shorts ni Playables), copiado tal cual de `31-ui-tweaks.js`.
const YT_CSS: &str = "ytd-reel-shelf-renderer, ytd-rich-shelf-renderer[is-shorts], ytd-rich-section-renderer:has(ytd-rich-shelf-renderer[is-shorts]),\nytd-rich-section-renderer:has([is-shorts]), ytd-rich-item-renderer:has(a[href^=\"/shorts/\"]), ytd-video-renderer:has(a[href^=\"/shorts/\"]),\nytd-grid-video-renderer:has(a[href^=\"/shorts/\"]), ytd-compact-video-renderer:has(a[href^=\"/shorts/\"]), yt-lockup-view-model:has(a[href^=\"/shorts/\"]),\nytm-shorts-lockup-view-model, ytm-shorts-lockup-view-model-v2, grid-shelf-view-model:has(ytm-shorts-lockup-view-model),\ngrid-shelf-view-model:has(ytm-shorts-lockup-view-model-v2), ytd-item-section-renderer:has(> #contents > ytd-reel-shelf-renderer),\nytd-guide-entry-renderer:has(a[title=\"Shorts\"]), ytd-guide-entry-renderer:has(a[href=\"/shorts\"]), ytd-guide-entry-renderer:has(a[href^=\"/shorts/\"]),\nytd-mini-guide-entry-renderer[aria-label=\"Shorts\"], ytd-mini-guide-entry-renderer:has(a[title=\"Shorts\"]), ytd-mini-guide-entry-renderer:has(a[href^=\"/shorts\"]),\nyt-tab-shape[tab-title=\"Shorts\"], ytd-notification-renderer:has(a[href^=\"/shorts/\"]),\nyt-chip-cloud-chip-renderer:has(yt-formatted-string[title=\"Shorts\"]), yt-chip-cloud-chip-renderer:has([title=\"Shorts\"]),\nytd-rich-section-renderer:has(a[href^=\"/playables\"]), ytd-rich-shelf-renderer:has(a[href^=\"/playables\"]),\nytd-rich-item-renderer:has(a[href^=\"/playables\"]), ytd-rich-section-renderer:has(ytd-mini-game-card-view-model),\nytd-rich-shelf-renderer:has(ytd-mini-game-card-view-model), ytd-mini-game-card-view-model,\nytd-guide-entry-renderer:has(a[href^=\"/playables\"]), ytd-guide-entry-renderer:has(a[href^=\"/gaming/games\"]),\nytd-mini-guide-entry-renderer:has(a[href^=\"/playables\"]) { display: none !important; }";
/// CSS del parche 29c (YouTube sin recomendaciones).
const YT_RECS_CSS: &str = "ytd-browse[page-subtype=\"home\"] ytd-rich-grid-renderer, ytd-browse[page-subtype=\"home\"] ytd-feed-filter-chip-bar-renderer,\nytd-watch-flexy #related, ytd-watch-flexy ytd-watch-next-secondary-results-renderer,\n.ytp-endscreen-content, .ytp-ce-element, .ytp-autonav-endscreen-countdown-overlay, .ytp-autonav-endscreen-upnext-container,\n.ytp-fullscreen-grid, .ytp-fullscreen-grid-stills-container { display: none !important; }";

/// Bits de configuración: 1 = sin Shorts (`youtube_clean`), 2 = sin recomendaciones (`youtube_norecs`).
pub fn yt_config(s: &crate::state::Settings) -> u8 {
    (s.youtube_clean() as u8) | ((s.youtube_no_recommendations() as u8) << 1)
}

/// Script de documento del limpiador: en `*.youtube.com` mete (o quita) las hojas de estilo del parche. Las deja en
/// `<html>` desde el primer momento (antes de que pinte YouTube) y expone `__surfYtApply` para cambiarlo en vivo.
pub fn yt_script(cfg: u8) -> String {
    format!(
        r#"(()=>{{ if (window.top!==window || !/(^|\.)youtube\.com$/i.test(location.hostname)) return;
const CSS={clean}, RECS={recs};
const put=(id,css,on)=>{{ let el=document.getElementById(id); if(!on){{ if(el) el.remove(); return true; }}
  if(el) return true; const root=document.head||document.documentElement; if(!root) return false;
  el=document.createElement('style'); el.id=id; el.textContent=css; root.appendChild(el); return true; }};
const apply=(c,r)=>put('surf-yt-clean',CSS,!!c) & put('surf-yt-norecs',RECS,!!r);
window.__surfYtApply=apply;
if(!apply({c},{r})){{ const mo=new MutationObserver(()=>{{ if(apply({c},{r})) mo.disconnect(); }}); mo.observe(document,{{childList:true,subtree:true}}); }}
}})();"#,
        clean = serde_json::to_string(YT_CSS).unwrap_or_default(),
        recs = serde_json::to_string(YT_RECS_CSS).unwrap_or_default(),
        c = cfg & 1,
        r = (cfg >> 1) & 1
    )
}

/// Con «sin Shorts», una URL `/shorts/<id>` de YouTube se abre como vídeo normal (parche 29).
pub fn shorts_to_watch(url: &str, enabled: bool) -> Option<String> {
    if !enabled {
        return None;
    }
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/')?;
    let host = host.split(':').next()?.to_ascii_lowercase();
    if !(host == "youtube.com" || host.ends_with(".youtube.com")) {
        return None;
    }
    let id = path.strip_prefix("shorts/")?;
    let id: String = id.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
    (id.len() >= 6).then(|| format!("https://www.youtube.com/watch?v={id}"))
}

static YT_CFG: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

/// Configuración del limpiador para los webviews que se creen a partir de ahora.
pub fn current_yt() -> u8 {
    YT_CFG.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_current_yt(cfg: u8) {
    YT_CFG.store(cfg, std::sync::atomic::Ordering::Relaxed);
}

thread_local! {
    /// Id del script del limpiador de YouTube registrado en cada webview (para quitarlo al cambiar el ajuste).
    static YT_IDS: RefCell<HashMap<TabId, String>> = RefCell::new(HashMap::new());
}

fn add_yt_script(wv: &ICoreWebView2, id: TabId, cfg: u8) {
    let js = HSTRING::from(yt_script(cfg));
    let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |res, sid| {
        if res.is_ok() {
            YT_IDS.with(|m| m.borrow_mut().insert(id, sid));
        }
        Ok(())
    }));
    unsafe {
        let _ = wv.AddScriptToExecuteOnDocumentCreated(&js, &handler);
    }
}

/// Se llama al crear el webview de una página (`web::Web::create`).
pub fn hook(view: &wry::WebView, id: TabId, push: impl Fn(WebEvent) + Clone + 'static, yt_cfg: u8) {
    let wv: ICoreWebView2 = view.webview();
    unsafe {
        let mut token = 0i64;
        let p = push.clone();
        let _ = wv.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                    args.ProcessFailedKind(&mut kind)?;
                    p(WebEvent::Life(id, LifeEvent::ProcessFailed(Failure::from_kind(kind))));
                }
                Ok(())
            })),
            &mut token,
        );
        // Visor de PDF de Edge: sin «Guardar como» (el visor de Surf tiene un solo «Download to System», que aquí
        // es «Guardar»); lo demás (zoom, girar, ajustar, diseño de página, índice, buscar, pantalla completa) se queda.
        if let Ok(s) = wv.Settings().and_then(|s| s.cast::<ICoreWebView2Settings7>()) {
            let _ = s.SetHiddenPdfToolbarItems(COREWEBVIEW2_PDF_TOOLBAR_ITEMS_SAVE_AS);
        }
    }
    add_yt_script(&wv, id, yt_cfg);
    let _ = push;
}

/// Cambió el ajuste del limpiador: se sustituye el script de documento y se aplica a la página que ya está abierta.
pub fn yt_update(w: &WebTab, id: TabId, cfg: u8) {
    let wv = w.core();
    if let Some(old) = YT_IDS.with(|m| m.borrow_mut().remove(&id)) {
        unsafe {
            let _ = wv.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(old));
        }
    }
    add_yt_script(&wv, id, cfg);
    exec(&wv, &format!("window.__surfYtApply&&window.__surfYtApply({},{})", cfg & 1, (cfg >> 1) & 1), |_| {});
}

/// Olvida el id del script de una pestaña cuyo webview ya no existe.
pub fn forget(id: TabId) {
    YT_IDS.with(|m| m.borrow_mut().remove(&id));
}

pub(crate) fn exec(wv: &ICoreWebView2, js: &str, done: impl FnOnce(String) + 'static) {
    let mut done = Some(done);
    let handler = ExecuteScriptCompletedHandler::create(Box::new(move |res, out| {
        if let (Ok(()), Some(f)) = (res, done.take()) {
            f(out);
        }
        Ok(())
    }));
    unsafe {
        let _ = wv.ExecuteScript(&HSTRING::from(js), &handler);
    }
}

/// Lee la posición de desplazamiento (llega como `LifeEvent::Scroll`).
pub fn read_scroll(w: &WebTab, id: TabId, push: impl Fn(WebEvent) + 'static) {
    exec(&w.core(), "JSON.stringify([window.scrollX||0, window.scrollY||0])", move |out| {
        // ExecuteScript devuelve JSON: aquí una cadena JSON que contiene el array.
        let inner: String = serde_json::from_str(&out).unwrap_or_default();
        if let Ok(v) = serde_json::from_str::<[f64; 2]>(&inner) {
            push(WebEvent::Life(id, LifeEvent::Scroll(v[0], v[1])));
        }
    });
}

/// Repone la posición tras recargar una pestaña descargada (otra vez a los 400 ms, por si la página aún crecía).
pub fn scroll_to(w: &WebTab, x: f64, y: f64) {
    let js = format!("(()=>{{const go=()=>window.scrollTo({x},{y});go();setTimeout(go,400);}})()");
    exec(&w.core(), &js, |_| {});
}

/// Suspende una pestaña en segundo plano: memoria «baja» y `TrySuspend` (el webview está oculto, requisito de la API).
pub fn suspend(w: &WebTab, id: TabId, push: impl Fn(WebEvent) + 'static) {
    let wv = w.core();
    unsafe {
        if let Ok(wv19) = wv.cast::<ICoreWebView2_19>() {
            let _ = wv19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
        }
        if let Ok(wv3) = wv.cast::<ICoreWebView2_3>() {
            let mut push = Some(push);
            let _ = wv3.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(move |res, ok| {
                if let Some(p) = push.take() {
                    p(WebEvent::Life(id, LifeEvent::Suspended(res.is_ok() && ok)));
                }
                Ok(())
            })));
        }
    }
}

/// ¿Conserva la página `window.opener`? (Un enlace normal a pestaña nueva lo pierde.)
pub fn has_opener(w: &WebTab, done: impl FnOnce(bool) + 'static) {
    exec(&w.core(), "!!window.opener", move |r| done(r == "true"));
}

/// Vuelve a la normalidad una pestaña suspendida (al activarla; hacerla visible ya la reanuda, esto lo asegura).
pub fn resume(w: &WebTab) {
    let wv = w.core();
    unsafe {
        if let Ok(wv3) = wv.cast::<ICoreWebView2_3>() {
            let _ = wv3.Resume();
        }
        if let Ok(wv19) = wv.cast::<ICoreWebView2_19>() {
            let _ = wv19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
        }
    }
}

/// Silencia o no la pestaña.
pub fn set_muted(w: &WebTab, muted: bool) {
    unsafe {
        if let Ok(wv8) = w.core().cast::<ICoreWebView2_8>() {
            let _ = wv8.SetIsMuted(muted);
        }
    }
}

/// Llama a un método del protocolo de depuración (solo para el control de pruebas: matar o colgar la página).
pub fn devtools(w: &WebTab, method: &str, params: &str) {
    let handler = webview2_com::CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
    unsafe {
        let _ = w.core().CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(params), &handler);
    }
}
