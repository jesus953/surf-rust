//! Anfitrión del editor de notas: un WebView2 hijo (mismo entorno que las páginas) con fondo transparente que carga
//! el paquete incrustado (`assets.rs`) y habla con él por el puente de `editor/README.md`:
//! llamadas a `window.surfEditor.*` con `evaluate_script` y eventos JSON por `window.ipc.postMessage`.
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};

use raw_window_handle::HasWindowHandle;
use windows::Win32::Foundation::HWND;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{Rect, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

use super::assets;

/// Dónde vive un editor: en el panel derecho o en la zona de la página (nota abierta como pestaña).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Side,
    Full,
}

/// Caja del campo de chat que comunica el editor (`chat-anchor`), en px de su página.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AnchorRect {
    pub top: f32,
    pub left: f32,
    pub width: f32,
    pub line_top: f32,
    pub line_height: f32,
}

/// Evento del editor ya interpretado.
#[derive(Clone, Debug, PartialEq)]
pub enum EditorEvent {
    Ready,
    /// El fondo de cristal ya está decodificado y puesto en la página (`bg-done`).
    BgDone(String),
    Change { note: String, html: String },
    Focus,
    Blur,
    OpenLink { url: String, background: bool, action: String, resource: Option<String> },
    Height(f32),
    Key(String),
    ChatAnchor { bottom: bool, first_line: bool, write_mode: bool, empty: bool, rect: Option<AnchorRect> },
    Ask { note: String, query: String, selection: bool, first_line: bool },
    Suggestions { note: String },
    SlashCommand(String),
    NodeClick { node: String, data: serde_json::Value },
    /// Mensaje que no entendemos (se apunta en el registro, sin su contenido).
    Unknown(String),
}

/// Interpreta un mensaje del puente. `None` si no es JSON o no trae `type`.
pub fn parse_event(body: &str) -> Option<EditorEvent> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_owned();
    let b = |k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
    Some(match v.get("type")?.as_str()? {
        "ready" => EditorEvent::Ready,
        "bg-done" => EditorEvent::BgDone(s("key")),
        "change" => {
            // Sin id de nota o sin HTML no hay nada que guardar: jamás se inventa un contenido.
            let note = v.get("noteId")?.as_str()?.to_owned();
            let html = v.get("html")?.as_str()?.to_owned();
            EditorEvent::Change { note, html }
        }
        "focus" => EditorEvent::Focus,
        "blur" => EditorEvent::Blur,
        "open-link" => EditorEvent::OpenLink {
            url: s("url"),
            background: b("background"),
            action: s("action"),
            resource: v.get("resourceId").and_then(|x| x.as_str()).map(str::to_owned),
        },
        "height" => EditorEvent::Height(v.get("px").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32),
        "key" => EditorEvent::Key(s("key")),
        "chat-anchor" => {
            let rect = v.get("rect").filter(|r| r.is_object()).map(|r| {
                let f = |k: &str| r.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                AnchorRect { top: f("top"), left: f("left"), width: f("width"), line_top: f("lineTop"), line_height: f("lineHeight") }
            });
            EditorEvent::ChatAnchor { bottom: s("mode") == "bottom", first_line: b("firstLine"), write_mode: b("writeMode"), empty: b("empty"), rect }
        }
        "ask" => EditorEvent::Ask { note: s("noteId"), query: s("query"), selection: b("selection"), first_line: b("firstLine") },
        "suggestions" => EditorEvent::Suggestions { note: s("noteId") },
        "slash-command" => EditorEvent::SlashCommand(s("id")),
        "node-click" => EditorEvent::NodeClick { node: s("node"), data: v.get("data").cloned().unwrap_or(serde_json::Value::Null) },
        other => EditorEvent::Unknown(other.to_owned()),
    })
}

/// Cola compartida de mensajes crudos del puente: (editor, cuerpo).
pub type Inbox = Rc<RefCell<VecDeque<(Slot, String)>>>;

/// Literal de JavaScript de una cadena (JSON es un subconjunto válido salvo U+2028/2029, que se escapan).
pub fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into()).replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029")
}

pub struct EditorHost {
    pub slot: Slot,
    pub view: WebView,
    pub hwnd: HWND,
    /// La página ya avisó con `ready`.
    pub ready: bool,
    /// Nota cargada (la del último `setContent` pedido) y el último HTML suyo que conoce la parte nativa
    /// (lo cargado o lo último que llegó por `change`).
    pub note: Option<String>,
    pub known_html: String,
    /// Carga pendiente de que la página esté lista: (nota, html).
    pending: Option<(String, String)>,
    /// Tema ya aplicado (para no repetir llamadas).
    theme: String,
    vars: String,
    /// Última colocación aplicada: caja en px, huecos y radio inferior izquierdo.
    pub placed: Option<([i32; 4], Vec<[i32; 5]>, i32)>,
    pub visible: bool,
    /// Hay que enfocar el editor en cuanto esté listo y con contenido.
    pub want_focus: bool,
    pub focused: bool,
    /// Último `chat-anchor` recibido.
    pub anchor: Option<EditorEvent>,
    /// Clave del trozo de cristal que tiene la página de fondo (0 = ninguno). Ver `App::notes_editor_glass`.
    pub glass_key: u64,
    /// Cuándo se le mandó el primer fondo tras enseñarse (el editor sigue oculto unos fotogramas hasta que se pinta).
    pub bg_at: Option<std::time::Instant>,
    /// Visible pero recortado a nada (región vacía) mientras espera su fondo: así la página pinta y puede avisar.
    pub clipped: bool,
}

impl Drop for EditorHost {
    fn drop(&mut self) {
        crate::web::hide_before_close(&self.view);
    }
}

impl EditorHost {
    /// Crea el editor como hijo de la ventana. `theme` = nombre para `setTheme` (ver `theme_name`).
    pub fn create(web: &mut crate::web::Web, parent: &impl HasWindowHandle, slot: Slot, inbox: Inbox, repaint: egui::Context, resources: &Path, theme: &str) -> Result<Self, String> {
        // La ventana principal borraba con su pincel blanco de clase el hueco de un editor al ocultarlo o moverlo
        // (un fotograma blanco hasta que egui repinta): sin pincel de fondo no se borra nada.
        if let Ok(raw_window_handle::RawWindowHandle::Win32(w)) = parent.window_handle().map(|h| h.as_raw()) {
            use windows::Win32::Graphics::Gdi::{GetStockObject, NULL_BRUSH};
            use windows::Win32::UI::WindowsAndMessaging::{SetClassLongPtrW, GCLP_HBRBACKGROUND};
            unsafe {
                SetClassLongPtrW(HWND(w.hwnd.get() as *mut _), GCLP_HBRBACKGROUND, GetStockObject(NULL_BRUSH).0 as isize);
            }
        }
        let (ctx, env, args) = web.shared();
        let had_env = env.is_some();
        let mut b = WebViewBuilder::new_with_web_context(ctx)
            .with_visible(false)
            .with_transparent(true)
            .with_focused(false)
            .with_additional_browser_args(args)
            .with_browser_extensions_enabled(true)
            // Sin aceleradores del navegador (recargar perdería el estado) ni su menú contextual (trae «Actualizar»).
            .with_browser_accelerator_keys(false)
            .with_default_context_menus(false)
            .with_hotkeys_zoom(false)
            .with_custom_protocol(assets::SCHEME.to_owned(), assets::handler(resources.to_path_buf()))
            .with_ipc_handler(move |req| {
                inbox.borrow_mut().push_back((slot, req.body().clone()));
                repaint.request_repaint();
            })
            // La página nunca navega: solo se admite su propio origen.
            .with_navigation_handler(|url| url.strip_prefix(assets::ORIGIN).is_some_and(|r| r.is_empty() || r.starts_with('/')) || url == "about:blank")
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny);
        if let Some(env) = env {
            b = b.with_environment(env);
        }
        // Espera acotada y nunca anidada (ver `webguard`): un fallo se reintenta, no congela la interfaz.
        let guard = crate::webguard::Guard::enter()?;
        let built = b.build_as_child(parent);
        crate::webguard::created();
        if guard.cancelled() {
            return Err(format!("{} en {} s", crate::webguard::TIMEOUT, crate::webguard::LIMIT.as_secs()));
        }
        drop(guard);
        let view = built.map_err(|e| e.to_string())?;
        if !had_env {
            web.adopt_environment(&view);
        }
        let hwnd = view.hwnd();
        // Idioma de la app (Ajustes → General); se aplica a los editores que se abran desde ese momento.
        let lang = if crate::i18n::lang() == crate::i18n::Lang::En { "en" } else { "es" };
        view.load_url(&format!("{}/index.html?theme={}&lang={lang}", assets::ORIGIN, theme)).map_err(|e| e.to_string())?;
        Ok(Self {
            slot,
            view,
            hwnd,
            ready: false,
            note: None,
            known_html: String::new(),
            pending: None,
            theme: theme.to_owned(),
            vars: String::new(),
            placed: None,
            visible: false,
            want_focus: false,
            focused: false,
            anchor: None,
            glass_key: 0,
            bg_at: None,
            clipped: true,
        })
    }

    pub(crate) fn eval(&self, js: &str) {
        let _ = self.view.evaluate_script(js);
    }

    /// La página avisó con `ready`: se aplican el prefijo de recursos, las opciones y la carga pendiente.
    pub fn on_ready(&mut self) {
        self.ready = true;
        self.eval(&format!("window.surfEditor.setResourceBase({});", js_str(assets::RESOURCE_BASE)));
        // `ai:true`: Intro en la primera línea, Ctrl+Intro y «/» → «Ask Surf» avisan con `ask` (lo recibe el gancho
        // `App::notes_ask`). Teclas de la aplicación que el editor no usa: las de su lista más las nuestras.
        self.eval(
            "window.surfEditor.setOptions({ai:true, forwardKeys:['ctrl+e','ctrl+t','ctrl+l','ctrl+w','ctrl+o','ctrl+shift+b','ctrl+tab','ctrl+shift+tab',\
             'ctrl+shift+t','ctrl+1','ctrl+2','ctrl+3','ctrl+4','ctrl+5','ctrl+6','ctrl+7','ctrl+8','ctrl+9','f11',\
             'ctrl+r','ctrl+shift+r','f5','ctrl+p','ctrl+s','ctrl+f','ctrl+g','ctrl+n','ctrl+h','ctrl+j','ctrl+d']});",
        );
        if !self.vars.is_empty() {
            let v = std::mem::take(&mut self.vars);
            self.set_css_vars(&v);
        }
        let t = std::mem::take(&mut self.theme);
        self.set_theme(&t);
        if let Some((note, html)) = self.pending.take() {
            self.send_content(&note, &html);
        }
    }

    fn send_content(&mut self, note: &str, html: &str) {
        self.eval(&format!("window.surfEditor.setContent({}, {{noteId:{}}});", js_str(html), js_str(note)));
        if std::mem::take(&mut self.want_focus) {
            self.focus_editor();
        }
    }

    /// Carga una nota. Si el editor tenía un cambio pendiente de la anterior, lo envía antes con su `noteId`
    /// (lo hace la propia página dentro de `setContent`).
    pub fn load(&mut self, note: &str, html: &str) {
        self.note = Some(note.to_owned());
        self.known_html = html.to_owned();
        self.anchor = None;
        if self.ready {
            self.send_content(note, html);
        } else {
            self.pending = Some((note.to_owned(), html.to_owned()));
        }
    }

    /// Refresca el contenido de la nota ya cargada (se editó en el otro editor), sin mover el desplazamiento.
    pub fn refresh(&mut self, html: &str) {
        let Some(note) = self.note.clone() else { return };
        self.known_html = html.to_owned();
        if self.ready {
            self.eval(&format!("window.surfEditor.setContent({}, {{noteId:{}, keepScroll:true}});", js_str(html), js_str(&note)));
        } else {
            self.pending = Some((note, html.to_owned()));
        }
    }

    /// Deja el editor sin nota (la que tenía se borró): no debe volver a avisar cambios de ella.
    pub fn clear(&mut self) {
        self.note = None;
        self.known_html.clear();
        self.pending = None;
        self.anchor = None;
        if self.ready {
            self.eval("window.surfEditor.setContent('', {noteId:null});");
        }
    }

    /// Pide al editor que envíe ya el cambio pendiente (llega por `change`).
    pub fn flush(&self) {
        if self.ready {
            self.eval("window.surfEditor.flush();");
        }
    }

    /// Pide el HTML actual con respuesta directa (para el cierre de la aplicación, cuando ya no se puede esperar
    /// al `change`). La respuesta llega por el canal: `Some(html)` o `None` si la página no pudo contestar.
    pub fn request_content(&self) -> Option<Receiver<Option<String>>> {
        if !self.ready || self.note.is_none() {
            return None;
        }
        let (tx, rx) = channel();
        let ok = self
            .view
            .evaluate_script_with_callback("(function(){try{window.surfEditor.flush();return window.surfEditor.getContent();}catch(e){return null;}})()", move |json| {
                // El resultado llega serializado como JSON: una cadena o `null`.
                let _ = tx.send(serde_json::from_str::<Option<String>>(&json).ok().flatten());
            })
            .is_ok();
        ok.then_some(rx)
    }

    pub fn set_theme(&mut self, theme: &str) {
        if self.theme == theme {
            return;
        }
        self.theme = theme.to_owned();
        if self.ready {
            self.eval(&format!("window.surfEditor.setTheme({});", js_str(theme)));
        }
    }

    /// Variables de color del fondo de escritorio (`--contrast-color`, `--base-color…`), como objeto JSON.
    pub fn set_css_vars(&mut self, json: &str) {
        if self.vars == json {
            return;
        }
        self.vars = json.to_owned();
        if self.ready {
            self.eval(&format!("window.surfEditor.setCssVars({json});"));
        }
    }

    /// CSS propio del anfitrión (hueco del campo de chat, columna de la nota a pantalla completa…): sustituye al anterior.
    pub fn set_host_css(&self, css: &str) {
        if self.ready {
            self.eval(&format!(
                "(function(){{var s=document.getElementById('surf-host-css');if(!s){{s=document.createElement('style');s.id='surf-host-css';document.head.appendChild(s);}}s.textContent={};}})();",
                js_str(css)
            ));
        }
    }

    /// Lleva el teclado al editor (al final del texto la primera vez; donde estaba después).
    pub fn focus_editor(&mut self) {
        if !self.ready {
            self.want_focus = true;
            return;
        }
        let _ = self.view.focus();
        self.eval("window.surfEditor.focus();");
    }

    /// Inserta HTML en el cursor (lo usará la pieza de IA para escribir la respuesta en la nota).
    #[allow(dead_code)]
    pub fn insert_html(&self, html: &str) {
        if self.ready {
            self.eval(&format!("window.surfEditor.insertHTML({});", js_str(html)));
        }
    }

    /// Intro dentro del editor (botón de enviar de la primera línea: el editor decide y avisa con `ask`).
    pub fn press_enter(&self) {
        if self.ready {
            self.eval("(function(){var e=document.querySelector('.ProseMirror');if(e){e.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',code:'Enter',keyCode:13,which:13,bubbles:true,cancelable:true}));}})();");
        }
    }

    /// Coloca el editor (px físicos del área cliente).
    pub fn place(&self, x: i32, y: i32, w: i32, h: i32) {
        let _ = self.view.set_bounds(Rect { position: PhysicalPosition::new(x, y).into(), size: PhysicalSize::new(w.max(1) as u32, h.max(1) as u32).into() });
    }

    pub fn show(&mut self, on: bool) {
        if self.visible != on {
            self.visible = on;
            let _ = self.view.set_visible(on);
            if !on {
                self.placed = None;
            }
        }
    }
}

/// Nombre de tema para `surfEditor.setTheme`.
pub fn theme_name(preset: crate::colors::Preset, dark: bool) -> &'static str {
    use crate::colors::Preset::*;
    match (preset, dark) {
        (Default, false) => "default-light",
        (Default, true) => "default-dark",
        (Glass, false) => "glass",
        (Glass, true) => "glass-dark",
        (Glass1, false) => "glass1",
        (Glass1, true) => "glass1-dark",
        (Oled, _) => "oled",
        (Nothing, _) => "nothing",
        (Contrast, _) => "contrast",
        // Tema con CSS propio: el editor usa el claro u oscuro normal.
        (_, false) => "default-light",
        (_, true) => "default-dark",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bridge_events() {
        assert_eq!(parse_event(r#"{"type":"ready","version":"1.0.0"}"#), Some(EditorEvent::Ready));
        assert_eq!(parse_event(r#"{"type":"change","noteId":"n1","html":"<p>a</p>"}"#), Some(EditorEvent::Change { note: "n1".into(), html: "<p>a</p>".into() }));
        assert_eq!(parse_event(r#"{"type":"key","key":"ctrl+e"}"#), Some(EditorEvent::Key("ctrl+e".into())));
        assert_eq!(
            parse_event(r#"{"type":"open-link","url":"https://example.com/","newTab":true,"background":true,"action":"new-tab","resourceId":null}"#),
            Some(EditorEvent::OpenLink { url: "https://example.com/".into(), background: true, action: "new-tab".into(), resource: None })
        );
        let a = parse_event(r#"{"type":"chat-anchor","mode":"bottom","firstLine":false,"writeMode":true,"empty":false,"rect":{"top":10.5,"left":23.6,"width":523.8,"lineTop":1,"lineHeight":30}}"#);
        assert_eq!(a, Some(EditorEvent::ChatAnchor { bottom: true, first_line: false, write_mode: true, empty: false, rect: Some(AnchorRect { top: 10.5, left: 23.6, width: 523.8, line_top: 1.0, line_height: 30.0 }) }));
        assert_eq!(parse_event("no es json"), None);
    }

    /// Un `change` sin nota o sin HTML no puede convertirse en una escritura.
    #[test]
    fn change_without_note_or_html_is_dropped() {
        assert_eq!(parse_event(r#"{"type":"change","noteId":null,"html":"<p>a</p>"}"#), None);
        assert_eq!(parse_event(r#"{"type":"change","noteId":"n1"}"#), None);
        assert_eq!(parse_event(r#"{"type":"change","noteId":"n1","html":null}"#), None);
    }

    #[test]
    fn js_strings_are_safe() {
        assert_eq!(js_str("a\"b\\c\n</script>"), r#""a\"b\\c\n</script>""#);
        assert_eq!(js_str("x\u{2028}y"), "\"x\\u2028y\"");
    }
}
