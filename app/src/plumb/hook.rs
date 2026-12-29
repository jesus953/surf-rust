//! Eventos de WebView2 que atiende la fontanería. Se registran al crear cada webview de pestaña (`web::Web::create`)
//! y llegan a la aplicación como `WebEvent::Plumb(id, Ev)` por la misma cola que los demás.
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, ContextMenuRequestedEventHandler, DownloadStartingEventHandler, FindActiveMatchIndexChangedEventHandler, FindMatchCountChangedEventHandler, IsDefaultDownloadDialogOpenChangedEventHandler,
    LaunchingExternalUriSchemeEventHandler, NotificationReceivedEventHandler,
    NavigationCompletedEventHandler, PermissionRequestedEventHandler, ScriptDialogOpeningEventHandler, SourceChangedEventHandler, ZoomFactorChangedEventHandler,
};
use windows::core::{Interface, BOOL, PWSTR};
use wry::{WebView, WebViewExtWindows};

use super::Ev;
use crate::web::{TabId, WebEvent};

/// Lee una cadena `PWSTR` de un método COM de WebView2.
pub(crate) fn pwstr(f: impl FnOnce(&mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut s = PWSTR::null();
    match f(&mut s) {
        Ok(()) => take_pwstr(s),
        Err(_) => String::new(),
    }
}

pub(crate) fn flag(f: impl FnOnce(&mut BOOL) -> windows::core::Result<()>) -> bool {
    let mut b = BOOL(0);
    f(&mut b).is_ok() && b.as_bool()
}

/// # Safety
/// Llamar en el hilo de la interfaz con un webview recién creado.
pub unsafe fn hook(view: &WebView, id: TabId, push: impl Fn(WebEvent) + Clone + 'static) -> windows::core::Result<()> {
    let wv: ICoreWebView2 = view.webview();
    let controller: ICoreWebView2Controller = view.controller();
    let mut token = 0i64;

    // Menú de clic derecho: se pinta con el kit; WebView2 espera (aplazamiento) a que el usuario elija.
    if let Ok(w11) = wv.cast::<ICoreWebView2_11>() {
        let p = push.clone();
        w11.add_ContextMenuRequested(
            &ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                args.SetHandled(true)?;
                let deferral = args.GetDeferral()?;
                p(WebEvent::Plumb(id, Ev::ContextMenu(args, deferral)));
                Ok(())
            })),
            &mut token,
        )?;
    }

    // Descargas: sin el cuadro de descargas de Edge; el destino lo decide la aplicación.
    if let Ok(w4) = wv.cast::<ICoreWebView2_4>() {
        let p = push.clone();
        w4.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                args.SetHandled(true)?;
                let deferral = args.GetDeferral()?;
                p(WebEvent::Plumb(id, Ev::DownloadStarting(args, deferral)));
                Ok(())
            })),
            &mut token,
        )?;
    }

    // Avisos de la página (`alert`, `confirm`, `prompt`, «¿Salir de la página?»): con el diálogo de Surf, no el de Edge.
    if let Ok(s) = wv.Settings() {
        let _ = s.SetAreDefaultScriptDialogsEnabled(false);
    }
    let p = push.clone();
    wv.add_ScriptDialogOpening(
        &ScriptDialogOpeningEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let deferral = args.GetDeferral()?;
            p(WebEvent::Plumb(id, Ev::ScriptDialog(args, deferral)));
            Ok(())
        })),
        &mut token,
    )?;

    // El panel «Descargas» de Edge se abría igualmente (con descargas canceladas y nombres de archivo internos), aunque
    // la descarga ya estuviera gestionada: en cuanto se abre, se cierra. Las descargas las enseña Surf Rust.
    if let Ok(w9) = wv.cast::<ICoreWebView2_9>() {
        w9.add_IsDefaultDownloadDialogOpenChanged(
            &IsDefaultDownloadDialogOpenChangedEventHandler::create(Box::new(move |wv, _| {
                if let Some(w9) = wv.and_then(|w| w.cast::<ICoreWebView2_9>().ok()) {
                    let mut open = BOOL(0);
                    if w9.IsDefaultDownloadDialogOpen(&mut open).is_ok() && open.as_bool() {
                        let _ = w9.CloseDefaultDownloadDialog();
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
    }

    // Notificaciones de la web: con las tarjetas de Surf Rust (`notify.rs`), no con el cuadro de Edge.
    if let Ok(w24) = wv.cast::<ICoreWebView2_24>() {
        let p = push.clone();
        w24.add_NotificationReceived(
            &NotificationReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                args.SetHandled(true)?;
                let origin = pwstr(|s| args.SenderOrigin(s));
                p(WebEvent::Plumb(id, Ev::Notification(origin, args.Notification()?)));
                Ok(())
            })),
            &mut token,
        )?;
    }

    // Permisos: los recuerda la aplicación (`permissions.json`), no el perfil de WebView2.
    let p = push.clone();
    wv.add_PermissionRequested(
        &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            if let Ok(a3) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
                let _ = a3.SetSavesInProfile(false);
            }
            let deferral = args.GetDeferral()?;
            p(WebEvent::Plumb(id, Ev::Permission(args, deferral)));
            Ok(())
        })),
        &mut token,
    )?;

    // Aplicaciones externas (mailto:, tel:, tidal://…): se cancela el cuadro de WebView2 y pregunta la aplicación.
    if let Ok(w18) = wv.cast::<ICoreWebView2_18>() {
        let p = push.clone();
        w18.add_LaunchingExternalUriScheme(
            &LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let uri = pwstr(|s| args.Uri(s));
                let origin = pwstr(|s| args.InitiatingOrigin(s));
                let user = flag(|b| args.IsUserInitiated(b));
                args.SetCancel(true)?;
                p(WebEvent::Plumb(id, Ev::External { uri, origin: Some(origin), user }));
                Ok(())
            })),
            &mut token,
        )?;
    }

    // Zoom (también el de Ctrl+rueda, que hace el propio motor).
    let p = push.clone();
    controller.add_ZoomFactorChanged(
        &ZoomFactorChangedEventHandler::create(Box::new(move |c, _| {
            if let Some(c) = c {
                let mut z = 1.0f64;
                c.ZoomFactor(&mut z)?;
                p(WebEvent::Plumb(id, Ev::Zoom(z)));
            }
            Ok(())
        })),
        &mut token,
    )?;

    // Navegación (para aplicar el zoom recordado del sitio).
    let p = push.clone();
    wv.add_SourceChanged(
        &SourceChangedEventHandler::create(Box::new(move |wv, _| {
            if let Some(wv) = wv {
                let url = pwstr(|s| wv.Source(s));
                p(WebEvent::Plumb(id, Ev::Navigated(url)));
            }
            Ok(())
        })),
        &mut token,
    )?;

    let p = push.clone();
    wv.add_NavigationCompleted(
        &NavigationCompletedEventHandler::create(Box::new(move |wv, args| {
            // Fallo de red de la página principal: Surf enseña su propia página de error (`did-fail-load`), no la de
            // Edge. Cancelada (otra navegación, descarga) o desconocida (respuestas HTTP con error, que sí se ven) no.
            if let Some(a) = args {
                let mut ok = BOOL(1);
                let mut st = COREWEBVIEW2_WEB_ERROR_STATUS(0);
                let mut http = 0i32;
                if let Ok(a2) = a.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                    let _ = a2.HttpStatusCode(&mut http);
                }
                // Con respuesta del servidor (un 404 o un 500 con su página) no hay página de error: se ve la suya.
                if a.IsSuccess(&mut ok).is_ok() && !ok.as_bool() && a.WebErrorStatus(&mut st).is_ok() && http == 0 {
                    p(WebEvent::Plumb(id, Ev::LoadFailed(st.0)));
                }
                // Error HTTP sin página propia (cuerpo vacío): el motor pone la suya, la de Edge, que no se puede
                // quitar con el ajuste; se tapa con la de Surf. Código 1000 + estado HTTP.
                if http >= 400 {
                    if let Some(wv) = &wv {
                        let p2 = p.clone();
                        crate::life::page::exec(wv, "!!document.getElementById('main-frame-error')", move |r| {
                            if r.trim() == "true" {
                                p2(WebEvent::Plumb(id, Ev::LoadFailed(1000 + http)));
                            }
                        });
                    }
                }
            }
            p(WebEvent::Plumb(id, Ev::Loaded));
            Ok(())
        })),
        &mut token,
    )?;

    // Buscar en la página: recuento y coincidencia activa.
    if let Ok(find) = wv.cast::<ICoreWebView2_28>().and_then(|w| w.Find()) {
        let p = push.clone();
        find.add_MatchCountChanged(
            &FindMatchCountChangedEventHandler::create(Box::new(move |f, _| {
                if let Some(f) = f {
                    let mut n = 0i32;
                    f.MatchCount(&mut n)?;
                    p(WebEvent::Plumb(id, Ev::FindCount(n)));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let p = push.clone();
        find.add_ActiveMatchIndexChanged(
            &FindActiveMatchIndexChangedEventHandler::create(Box::new(move |f, _| {
                if let Some(f) = f {
                    let mut n = 0i32;
                    f.ActiveMatchIndex(&mut n)?;
                    p(WebEvent::Plumb(id, Ev::FindActive(n)));
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}
