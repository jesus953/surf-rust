//! Como `fugamin`, pero con wry. uso: conwry <veces> <modo> <datos>; modo = letras: v(isible) e(xtensiones) n(avega) m(ueve tamaño) f(oco) o(culta antes) h (oculta justo al cerrar, sin espera) r (enseña la otra)
use std::{num::NonZeroIsize, time::{Duration, Instant}};
use raw_window_handle::*; use wry::{*, dpi::*}; use wry::WebViewBuilderExtWindows; use wry::WebViewExtWindows;
use windows::{core::w, Win32::{Foundation::*, System::{Com::*, Threading::*}, UI::WindowsAndMessaging::*}};
struct V(HWND);
impl HasWindowHandle for V { fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> { Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(NonZeroIsize::new(self.0.0 as isize).unwrap()))) }) } }
fn pump(ms: u64) { let t = Instant::now(); let mut m = MSG::default(); while t.elapsed() < Duration::from_millis(ms) { unsafe { while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&m); DispatchMessageW(&m); } } std::thread::sleep(Duration::from_millis(5)); } }
fn handles() -> u32 { let mut n = 0; unsafe { let _ = GetProcessHandleCount(GetCurrentProcess(), &mut n); } n }
fn main() { unsafe {
    let a: Vec<String> = std::env::args().collect(); let n: u32 = a[1].parse().unwrap(); let m = a[2].as_str();
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let win = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!("conwry"), WS_POPUP | WS_CLIPCHILDREN, 0, 0, 400, 300, None, None, None, None).unwrap();
    if m.contains('v') { let _ = ShowWindow(win, SW_SHOWNOACTIVATE); }
    let mut ctx = WebContext::new(Some(a[3].clone().into())); let mut env = None;
    let mut nuevo = || { let mut b = WebViewBuilder::new_with_web_context(&mut ctx).with_visible(false).with_browser_extensions_enabled(m.contains('e')); if let Some(e) = &env { b = b.with_environment(Clone::clone(e)); } let w = b.build_as_child(&V(win)).unwrap(); if env.is_none() { env = Some(w.environment()); } w };
    let fija = nuevo(); let _ = fija.load_url("https://example.com/"); let _ = fija.set_visible(true); pump(2500);
    println!("inicio: {} handles", handles());
    for v in 0..2 { for i in 0..n { let w = nuevo(); if m.contains('n') { let _ = w.load_url("https://example.com/?x"); }
        if m.contains('m') { let _ = w.set_bounds(Rect { position: LogicalPosition::new(5, 5).into(), size: LogicalSize::new(300, 200).into() }); let _ = w.set_visible(true); let _ = fija.set_visible(false); }
        if m.contains('f') { let _ = w.focus(); } pump(700); if m.contains('o') { let _ = w.set_visible(false); let _ = fija.set_visible(true); pump(100); } let _ = i; if m.contains('h') { let _ = w.set_visible(false); } if m.contains('r') { let _ = fija.set_visible(true); } drop(w); pump(150); }
        pump(3000); println!("tras {} mas: {} handles", (v + 1) * n, handles()); }
    drop(fija); pump(300); let _ = DestroyWindow(win);
} }
