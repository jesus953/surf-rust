//! Mínimo para medir si WebView2 suelta todo al cerrar un controlador. uso: fugamin <veces> <modo: nada|navega|ext|find|find-avisos|find-quita> <carpeta de datos>
use std::{sync::mpsc, time::{Duration, Instant}};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{core::{w, Interface, Result, HSTRING}, Win32::{Foundation::*, System::{Com::*, Threading::*}, UI::WindowsAndMessaging::*}};
fn pump(ms: u64) { let t = Instant::now(); let mut m = MSG::default(); while t.elapsed() < Duration::from_millis(ms) { unsafe { while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&m); DispatchMessageW(&m); } } std::thread::sleep(Duration::from_millis(5)); } }
fn handles() -> u32 { let mut n = 0; unsafe { let _ = GetProcessHandleCount(GetCurrentProcess(), &mut n); } n }
fn wait<T>(rx: &mpsc::Receiver<T>) -> T { loop { if let Ok(v) = rx.try_recv() { return v; } pump(5); } }
fn main() -> Result<()> { unsafe {
    let a: Vec<String> = std::env::args().collect(); let n: u32 = a[1].parse().unwrap(); let modo = a[2].as_str();
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    let win = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!("fugamin"), WS_POPUP, 0, 0, 400, 300, None, None, None, None)?;
    let o: ICoreWebView2EnvironmentOptions = CoreWebView2EnvironmentOptions::default().into();
    if modo == "ext" { o.cast::<ICoreWebView2EnvironmentOptions6>()?.SetAreBrowserExtensionsEnabled(true)?; }
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2EnvironmentWithOptions(None, &HSTRING::from(&a[3]), &o, &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |_, e| { let _ = tx.send(e); Ok(()) })))?;
    let env = wait(&rx).unwrap();
    let nuevo = || -> Result<ICoreWebView2Controller> { let (tx, rx) = mpsc::channel(); env.CreateCoreWebView2Controller(win, &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |_, c| { let _ = tx.send(c); Ok(()) })))?; Ok(wait(&rx).unwrap()) };
    let fija = nuevo()?; fija.CoreWebView2()?.Navigate(w!("https://example.com/"))?; pump(2500);
    let mut medir = |que: &str| println!("{que}: {} handles", handles());
    println!("pid {}", std::process::id()); medir("inicio");
    for v in 0..3 { for _ in 0..n { let c = nuevo()?; if modo != "nada" { c.CoreWebView2()?.Navigate(w!("https://example.com/?x"))?; } 
        let mut quitar = None;
        if modo.starts_with("find") { let f = c.CoreWebView2()?.cast::<ICoreWebView2_28>()?.Find()?;
            if modo != "find" { let (mut t1, mut t2) = (0i64, 0i64);
                f.add_MatchCountChanged(&FindMatchCountChangedEventHandler::create(Box::new(|_, _| Ok(()))), &mut t1)?;
                f.add_ActiveMatchIndexChanged(&FindActiveMatchIndexChangedEventHandler::create(Box::new(|_, _| Ok(()))), &mut t2)?;
                if modo == "find-quita" { quitar = Some((f, t1, t2)); } } }
        pump(700);
        if let Some((f, a, b)) = quitar { f.remove_MatchCountChanged(a)?; f.remove_ActiveMatchIndexChanged(b)?; }
        c.Close()?; drop(c); pump(150); } pump(3000); medir(&format!("tras {} mas", (v + 1) * n)); }
    if a.len() > 4 { pump(a[4].parse().unwrap()); medir("al final"); }
    fija.Close()?; pump(300); let _ = DestroyWindow(win); Ok(())
} }
