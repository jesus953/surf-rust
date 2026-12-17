//! Control de pruebas (solo si existe `SURF_TEST_PORT`): un puerto local que acepta órdenes JSON, una por línea, y las
//! convierte en entrada sintética de egui. Sirve para probar la interfaz sin tocar el ratón ni el teclado reales.
//!
//! Órdenes: {"move":[x,y]} {"click":[x,y]} {"rclick":[x,y]} {"dclick":[x,y]} {"down":[x,y]} {"up":[x,y]} {"scroll":[dx,dy]}
//! {"key":"ctrl+shift+b"} {"text":"hola"} {"shot":"C:\\ruta\\salida.png"} {"quit":true} {"settings":"advanced"}
//! Coordenadas en puntos de la interfaz (= px a escala 100 %). Respuesta: "ok\n" por orden.
//!
//! Cualquier orden admite `"win":"settings"` para dirigirla a la ventana de Ajustes en vez de a la principal, p. ej.
//! {"click":[450,34],"win":"settings"} o {"shot":"C:\\ruta\\ajustes.png","win":"settings"} (captura solo esa ventana,
//! 984×761 a escala 100 %). `{"quit":true,"win":"settings"}` cierra solo Ajustes. Se abre con {"key":"ctrl+,"}.
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc::{channel, Receiver};

use egui::{pos2, Event, Key, Modifiers, PointerButton};

pub enum Cmd {
    Events(Vec<Event>),
    /// {"drop":[x,y,"C:\\ruta\\archivo"]}: archivo soltado desde el Explorador en ese punto (`raw.dropped_files`).
    Drop(egui::Pos2, std::path::PathBuf),
    /// Bloc de notas: (verbo, argumento). Ver `notes/test.rs`.
    Notes(String, String),
    /// Mis cosas: (verbo, argumento). Ver `stuff/test.rs`.
    Stuff(String, String),
    Shot(String),
    /// {"toast":["success"|"error"|"warning"|"info"|"loading","texto"]}: muestra un toast del kit.
    Toast(String, String),
    /// {"kitdemo":"dropdown"}: abre un flotante de demostración del kit.
    KitDemo(String),
    Quit,
    /// Ajustes: abrir la ventana en una página (`{"settings":"appearance"}`; páginas: general, ai, appearance,
    /// advanced, extensions). Con `"win":"settings"` solo cambia de página.
    SettingsPage(String),
    /// Fontanería: `{"plumb":"dump"}`, `"answer:yes"`, `"pick:page.copy"`… (ver `App::plumb_test`).
    Plumb(String),
    /// Extensiones: `{"ext":"open"}`, `"popup:<id>"`, `"install:<id>"`, `"confirm"`, `"list"`… (ver `App::ext_test`).
    Ext(String),
    /// Ciclo de vida (`life/`): `{"life":"discard:N"}`, `{"life":"dump:<archivo>"}`, `{"life":"crash"}`…
    Life(String),
    /// Contextos y mininavegador (`contexts/`): `{"ctx":"switch:N"}`, `"new"`, `"move:T:N"`, `"mini:<url>"`,
    /// `"promote"`, `"orient"`, `"dump:<archivo>"`… (ver `App::ctx_test`).
    Ctx(String),
}

/// Ventana a la que va dirigida una orden.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Target {
    #[default]
    Main,
    Settings,
}

pub struct TestCtl {
    rx: Receiver<(Target, Cmd)>,
    /// Órdenes recibidas que aún no ha recogido su ventana.
    pending: Vec<(Target, Cmd)>,
    /// Última posición sintética del ratón (sustituye a la real en las pruebas).
    pub pointer: Option<egui::Pos2>,
    /// Un clic de prueba dejó modificadores puestos (Ctrl/Mayús) que hay que soltar.
    mods_set: bool,
}

fn parse_key(spec: &str) -> Option<(Key, Modifiers)> {
    let mut m = Modifiers::NONE;
    let mut key = None;
    for part in spec.split('+') {
        match part.trim().to_lowercase().as_str() {
            "ctrl" => {
                m.ctrl = true;
                m.command = true;
            }
            "shift" => m.shift = true,
            "alt" => m.alt = true,
            "enter" => key = Some(Key::Enter),
            "escape" | "esc" => key = Some(Key::Escape),
            "tab" => key = Some(Key::Tab),
            "backspace" => key = Some(Key::Backspace),
            "delete" => key = Some(Key::Delete),
            "up" => key = Some(Key::ArrowUp),
            "down" => key = Some(Key::ArrowDown),
            "left" => key = Some(Key::ArrowLeft),
            "right" => key = Some(Key::ArrowRight),
            "space" => key = Some(Key::Space),
            "f11" => key = Some(Key::F11),
            "," | "comma" => key = Some(Key::Comma),
            k => key = Key::from_name(&k.to_uppercase()).or_else(|| Key::from_name(k)),
        }
    }
    key.map(|k| (k, m))
}

fn pt(v: &serde_json::Value) -> Option<egui::Pos2> {
    Some(pos2(v.get(0)?.as_f64()? as f32, v.get(1)?.as_f64()? as f32))
}

/// Archivo «soltado» por el control de pruebas.
#[derive(Debug)]
struct TestFile(std::path::PathBuf);

impl egui::DroppedFile for TestFile {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn parse(line: &str) -> Option<(Target, Cmd)> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let target = match v.get("win").and_then(|w| w.as_str()) {
        Some("settings") => Target::Settings,
        _ => Target::Main,
    };
    parse_cmd(&v).map(|c| (target, c))
}

fn parse_cmd(v: &serde_json::Value) -> Option<Cmd> {
    // `"mods":"ctrl"|"shift"|"ctrl+shift"` en un clic: el clic lleva esos modificadores (Ctrl/Mayús + clic).
    let mods = v.get("mods").and_then(|m| m.as_str()).map(|m| {
        let mut out = Modifiers::NONE;
        for k in m.split('+') {
            match k {
                "ctrl" => {
                    out.ctrl = true;
                    out.command = true;
                }
                "shift" => out.shift = true,
                "alt" => out.alt = true,
                _ => {}
            }
        }
        out
    });
    let button = |pos, button, pressed| Event::PointerButton { pos, button, pressed, modifiers: mods.unwrap_or(Modifiers::NONE) };
    let click = |p: egui::Pos2, b: PointerButton| vec![Event::PointerMoved(p), button(p, b, true), button(p, b, false)];
    if let Some(p) = v.get("move").and_then(pt) {
        return Some(Cmd::Events(vec![Event::PointerMoved(p)]));
    }
    if let Some(p) = v.get("click").and_then(pt) {
        return Some(Cmd::Events(click(p, PointerButton::Primary)));
    }
    if let Some(p) = v.get("rclick").and_then(pt) {
        return Some(Cmd::Events(click(p, PointerButton::Secondary)));
    }
    if let Some(p) = v.get("dclick").and_then(pt) {
        let mut e = click(p, PointerButton::Primary);
        e.extend(click(p, PointerButton::Primary));
        return Some(Cmd::Events(e));
    }
    if let Some(p) = v.get("down").and_then(pt) {
        return Some(Cmd::Events(vec![Event::PointerMoved(p), button(p, PointerButton::Primary, true)]));
    }
    if let Some(p) = v.get("up").and_then(pt) {
        return Some(Cmd::Events(vec![Event::PointerMoved(p), button(p, PointerButton::Primary, false)]));
    }
    if let Some(d) = v.get("scroll").and_then(pt) {
        return Some(Cmd::Events(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: d.to_vec2(), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }]));
    }
    if let Some((key, modifiers)) = v.get("key").and_then(|k| k.as_str()).and_then(parse_key) {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        return Some(Cmd::Events(vec![ev(true), ev(false)]));
    }
    if let Some(t) = v.get("text").and_then(|t| t.as_str()) {
        return Some(Cmd::Events(vec![Event::Text(t.to_owned())]));
    }
    if let Some(d) = v.get("drop").and_then(|d| d.as_array()) {
        let (x, y, f) = (d.first()?.as_f64()?, d.get(1)?.as_f64()?, d.get(2)?.as_str()?);
        return Some(Cmd::Drop(pos2(x as f32, y as f32), f.into()));
    }
    if let Some(p) = v.get("shot").and_then(|t| t.as_str()) {
        return Some(Cmd::Shot(p.to_owned()));
    }
    if let Some(t) = v.get("toast") {
        return Some(Cmd::Toast(t.get(0)?.as_str()?.to_owned(), t.get(1)?.as_str()?.to_owned()));
    }
    if let Some(k) = v.get("kitdemo").and_then(|k| k.as_str()) {
        return Some(Cmd::KitDemo(k.to_owned()));
    }
    if let Some(p) = v.get("settings").and_then(|p| p.as_str()) {
        return Some(Cmd::SettingsPage(p.to_owned()));
    }
    if let Some(n) = v.get("notes") {
        return Some(Cmd::Notes(n.get(0)?.as_str()?.to_owned(), n.get(1).and_then(|a| a.as_str()).unwrap_or_default().to_owned()));
    }
    if let Some(n) = v.get("stuff") {
        return Some(Cmd::Stuff(n.get(0)?.as_str()?.to_owned(), n.get(1).and_then(|a| a.as_str()).unwrap_or_default().to_owned()));
    }
    if let Some(c) = v.get("plumb").and_then(|c| c.as_str()) {
        return Some(Cmd::Plumb(c.to_owned()));
    }
    if let Some(c) = v.get("ext").and_then(|c| c.as_str()) {
        return Some(Cmd::Ext(c.to_owned()));
    }
    if let Some(c) = v.get("life").and_then(|c| c.as_str()) {
        return Some(Cmd::Life(c.to_owned()));
    }
    if let Some(c) = v.get("ctx").and_then(|c| c.as_str()) {
        return Some(Cmd::Ctx(c.to_owned()));
    }
    if v.get("quit").is_some() {
        return Some(Cmd::Quit);
    }
    None
}

impl TestCtl {
    pub fn start(ctx: &egui::Context) -> Option<Self> {
        // Nunca con el perfil de verdad: solo si se ha pedido uno de pruebas.
        std::env::var_os("SURF_PROFILE")?;
        let port: u16 = std::env::var("SURF_TEST_PORT").ok()?.parse().ok()?;
        let listener = TcpListener::bind(("127.0.0.1", port)).ok()?;
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut out = match stream.try_clone() {
                    Ok(s) => s,
                    Err(_) => continue,
                };
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let ok = match parse(&line) {
                        Some(cmd) => tx.send(cmd).is_ok(),
                        None => false,
                    };
                    ctx.request_repaint();
                    let _ = out.write_all(if ok { b"ok\n" } else { b"error\n" });
                }
            }
        });
        Some(Self { rx, pending: Vec::new(), pointer: None, mods_set: false })
    }

    /// Vuelca las órdenes pendientes de la ventana principal en la entrada de egui. Devuelve las que no son eventos.
    pub fn drain(&mut self, raw: &mut egui::RawInput) -> Vec<Cmd> {
        self.drain_for(Target::Main, raw)
    }

    /// Igual que `drain`, para la ventana `target` (las órdenes de las demás ventanas se quedan esperando a la suya).
    pub fn drain_for(&mut self, target: Target, raw: &mut egui::RawInput) -> Vec<Cmd> {
        while let Ok(c) = self.rx.try_recv() {
            self.pending.push(c);
        }
        let mut rest = Vec::new();
        let mut keep = Vec::new();
        for (t, cmd) in self.pending.drain(..) {
            if t != target {
                keep.push((t, cmd));
                continue;
            }
            match cmd {
                Cmd::Events(evs) => {
                    if target == Target::Main {
                        for e in &evs {
                            if let Event::PointerMoved(p) | Event::PointerButton { pos: p, .. } = e {
                                self.pointer = Some(*p);
                            }
                        }
                    } else {
                        // La ventana secundaria puede no tener el foco del sistema durante las pruebas.
                        raw.focused = true;
                    }
                    // Clic con modificadores: el estado de teclas del fotograma también (egui lo lee de ahí).
                    // (se deshace en la siguiente tanda de órdenes).
                    if let Some(m) = evs.iter().find_map(|e| match e {
                        Event::PointerButton { modifiers, .. } if !modifiers.is_none() => Some(*modifiers),
                        _ => None,
                    }) {
                        raw.events.push(Event::ModifiersChanged(m));
                        self.mods_set = true;
                    } else if std::mem::take(&mut self.mods_set) {
                        raw.events.push(Event::ModifiersChanged(Modifiers::NONE));
                    }
                    raw.events.extend(evs);
                }
                Cmd::Drop(p, path) => {
                    self.pointer = Some(p);
                    raw.events.push(Event::PointerMoved(p));
                    raw.dropped_files.push(std::sync::Arc::new(TestFile(path)));
                }
                other => rest.push(other),
            }
        }
        self.pending = keep;
        rest
    }

    /// ¿Quedan órdenes esperando a la ventana `target`?
    pub fn has_pending(&self, target: Target) -> bool {
        self.pending.iter().any(|(t, _)| *t == target)
    }

    /// Descarta las órdenes de una ventana que no está abierta.
    pub fn discard(&mut self, target: Target) {
        self.pending.retain(|(t, _)| *t != target);
    }
}
