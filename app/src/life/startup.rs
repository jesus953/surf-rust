//! Arranque: marcas de tiempo desde la creación del proceso (no desde `main`) y opciones de eframe con un motor
//! gráfico que arranca rápido.
use std::sync::Mutex;
use std::time::{Duration, Instant};

use eframe::egui_wgpu::{self, wgpu};

static EARLY: Mutex<Vec<(f64, String)>> = Mutex::new(Vec::new());
static T0: Mutex<Option<Instant>> = Mutex::new(None);

/// Instante de creación del proceso: así las marcas de `surf.log` incluyen la carga del ejecutable.
pub fn process_start() -> Instant {
    let now = Instant::now();
    let age = process_age().unwrap_or_default();
    let t0 = now.checked_sub(age).unwrap_or(now);
    if let Ok(mut g) = T0.lock() {
        *g = Some(t0);
    }
    mark("main");
    t0
}

fn process_age() -> Option<Duration> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).ok()? };
    // FILETIME = unidades de 100 ns desde 1601; el reloj del sistema, desde 1970.
    let created = (((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64).checked_sub(116_444_736_000_000_000)?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    now.checked_sub(Duration::from_nanos(created * 100))
}

/// Marca anterior a que exista `surf.log` (o desde otro hilo); `life_frame` las vuelca en el primer fotograma.
pub fn mark(what: impl Into<String>) {
    let t0 = T0.lock().ok().and_then(|g| *g);
    if let (Some(t0), Ok(mut v)) = (t0, EARLY.lock()) {
        v.push((t0.elapsed().as_secs_f64() * 1000.0, what.into()));
    }
}

pub fn drain() -> Vec<(f64, String)> {
    EARLY.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
}

/// Opciones de eframe: solo Direct3D 12 (lo predeterminado de egui-wgpu enumera también Vulkan y OpenGL, y crear
/// esa instancia cuesta bastante más), con `WGPU_BACKEND` para cambiarlo; y marcas de la creación del bucle y la ventana.
pub fn native_options(viewport: egui::ViewportBuilder) -> eframe::NativeOptions {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    // Siempre Direct3D 12. OpenGL NO vale: deja la interfaz en blanco en cuanto hay un webview al lado (visto el 14/12 y el
    // 15/12/2026). El núcleo entero que gastaba D3D12 en reposo está resuelto en `perf::settle_driver`.
    // `WGPU_BACKEND=vulkan|dx12` lo fuerza.
    setup.instance_descriptor.backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::DX12);
    // La interfaz usa pocas texturas: bloques de memoria pequeños en vez de reservar por adelantado.
    setup.device_descriptor = std::sync::Arc::new(|adapter: &wgpu::Adapter| {
        let base = if adapter.get_info().backend == wgpu::Backend::Gl { wgpu::Limits::downlevel_webgl2_defaults() } else { wgpu::Limits::default() };
        wgpu::DeviceDescriptor {
            label: Some("surf"),
            required_limits: wgpu::Limits { max_texture_dimension_2d: 8192, ..base },
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }
    });
    let mut wgpu_options = egui_wgpu::WgpuConfiguration { wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup), ..Default::default() };
    // Para medir: `SURF_PRESENT=fifo|mailbox|immediate|novsync` y `SURF_FRAME_LATENCY=1|2|3`.
    match std::env::var("SURF_PRESENT").as_deref() {
        Ok("fifo") => wgpu_options.surface.present_mode = wgpu::PresentMode::Fifo,
        Ok("mailbox") => wgpu_options.surface.present_mode = wgpu::PresentMode::Mailbox,
        Ok("immediate") => wgpu_options.surface.present_mode = wgpu::PresentMode::Immediate,
        Ok("novsync") => wgpu_options.surface.present_mode = wgpu::PresentMode::AutoNoVsync,
        _ => {}
    }
    if let Some(n) = std::env::var("SURF_FRAME_LATENCY").ok().and_then(|s| s.parse().ok()) {
        wgpu_options.surface.desired_maximum_frame_latency = Some(n);
    }
    eframe::NativeOptions {
        viewport,
        wgpu_options,
        event_loop_builder: Some(Box::new(|_| mark("bucle de eventos: creación"))),
        window_builder: Some(Box::new(|b| {
            mark("ventana: creación");
            b
        })),
        ..Default::default()
    }
}

// ── Entorno del motor web creado de antemano ──
//
// Crear el primer webview cuesta ~200 ms (en release), y buena parte es arrancar el proceso del navegador de WebView2
// (el «entorno»). Se pide al principio de `main`, antes de crear la ventana y el dispositivo gráfico, y se recoge al
// crear el primer webview: así el navegador arranca en paralelo. Las opciones son las mismas que pone wry (argumentos,
// extensiones, idioma, barras de desplazamiento): si no, otro webview creado sin este entorno fallaría.

use std::cell::RefCell;
use std::sync::mpsc;

use webview2_com::Microsoft::Web::WebView2::Win32::{CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2Controller, ICoreWebView2Environment, ICoreWebView2EnvironmentOptions, COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT};
use webview2_com::{CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler};

thread_local! {
    /// Aviso de que el webview oculto de `prewarm` ya está creado (o falló).
    static WARMING: RefCell<Option<mpsc::Receiver<()>>> = const { RefCell::new(None) };
    static PENDING: RefCell<Option<mpsc::Receiver<Option<ICoreWebView2Environment>>>> = const { RefCell::new(None) };
    /// Controlador de calentamiento en una ventana oculta: obliga a arrancar ya el proceso del navegador (el entorno
    /// solo no lo arranca). Se cierra en cuanto existe el primer webview de verdad.
    static WARM: RefCell<Option<(ICoreWebView2Controller, windows::Win32::Foundation::HWND)>> = const { RefCell::new(None) };
}

/// Ventana oculta para el controlador de calentamiento.
fn hidden_window() -> Option<windows::Win32::Foundation::HWND> {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_POPUP};
    unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("surf-calentamiento"), WS_POPUP, 0, 0, 16, 16, None, None, None, None).ok() }
}

/// Cierra el controlador de calentamiento (llamar después de crear el primer webview).
pub fn release_warm() {
    if let Some((c, h)) = WARM.with(|w| w.borrow_mut().take()) {
        unsafe {
            let _ = c.SetIsVisible(false); // ver `web::hide_before_close`
            let _ = c.Close();
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(h);
        }
    }
}

/// Pide el entorno (no bloquea). `data_dir` y `args` deben ser los de `web::Web`.
pub fn prewarm(data_dir: &std::path::Path, args: &str) {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, MAX_LOCALE_NAME};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    let (tx, rx) = mpsc::channel();
    let ok = unsafe {
        // Apartamento de un solo hilo, el mismo que pondrá winit (OleInitialize) después.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let options = CoreWebView2EnvironmentOptions::default();
        options.set_additional_browser_arguments(args.to_owned());
        options.set_are_browser_extensions_enabled(true);
        let lcid = GetUserDefaultUILanguage();
        let mut lang = [0u16; MAX_LOCALE_NAME as usize];
        LCIDToLocaleName(lcid as u32, Some(&mut lang), LOCALE_ALLOW_NEUTRAL_NAMES);
        options.set_language(String::from_utf16_lossy(&lang));
        options.set_scroll_bar_style(COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT);
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(data_dir.as_os_str()),
            &ICoreWebView2EnvironmentOptions::from(options),
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |res, env| {
                mark(match (&res, &env) {
                    (Ok(()), Some(_)) => "motor web: entorno listo".to_owned(),
                    (r, _) => format!("motor web: entorno no disponible ({r:?}); lo creará wry"),
                });
                if let (Some(env), Some(h)) = (&env, hidden_window()) {
                    let (ctx, crx) = mpsc::channel();
                    let asked = env.CreateCoreWebView2Controller(
                        h,
                        &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |r, c| {
                            mark("motor web: navegador en marcha");
                            let _ = ctx.send(());
                            match (r, c) {
                                (Ok(()), Some(c)) => WARM.with(|w| *w.borrow_mut() = Some((c, h))),
                                _ => unsafe {
                                    let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(h);
                                },
                            }
                            Ok(())
                        })),
                    );
                    if asked.is_ok() {
                        WARMING.with(|w| *w.borrow_mut() = Some(crx));
                    }
                }
                let _ = tx.send(res.ok().and(env));
                Ok(())
            })),
        )
        .is_ok()
    };
    if ok {
        PENDING.with(|p| *p.borrow_mut() = Some(rx));
    }
}

/// Espera (con los mensajes en marcha) a que termine de arrancar el webview oculto de `prewarm`. Crear otro mientras
/// tanto falla con 0x8007139F («no está en el estado correcto») y habría que reintentarlo en el fotograma siguiente.
pub fn wait_warm() {
    if let Some(rx) = WARMING.with(|w| w.borrow_mut().take()) {
        let _ = webview2_com::wait_with_pump(rx);
    }
}

/// El entorno pedido con `prewarm`, esperándolo (con los mensajes en marcha) si aún no está. `None` = que wry lo cree.
pub fn take_environment() -> Option<ICoreWebView2Environment> {
    let rx = PENDING.with(|p| p.borrow_mut().take())?;
    webview2_com::wait_with_pump(rx).ok().flatten()
}

// ── Cierre ──

/// PID del proceso principal de WebView2 de esta app (0 = aún ninguno).
static BROWSER_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn note_browser(wv: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2) {
    let mut pid = 0u32;
    if unsafe { wv.BrowserProcessId(&mut pid) }.is_ok() && pid != 0 {
        BROWSER_PID.store(pid, std::sync::atomic::Ordering::Relaxed);
        // Su ventana de imagen dentro de imagen, sin botón propio en la barra de tareas (pip.rs).
        crate::pip::watch(pid);
    }
}

/// Con la app ya cerrada: espera a que el motor web termine solo (guarda cookies y demás; suele tardar menos de 2 s) y, si
/// a los 6 s sigue vivo, lo termina. Visto una vez el 16/12/2026 con el perfil real:
/// 11 procesos vivos minutos después de cerrar; no se pudo reproducir (10 intentos) y la causa no se conoce: esto es una red. Si entretanto se ha vuelto a abrir Surf, ese motor es ya el de la ventana nueva: no se toca.
pub fn finish_browser(profile: &std::path::Path) {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, MSG, PM_REMOVE};
    crate::plumb::single::release();
    let pid = BROWSER_PID.load(std::sync::atomic::Ordering::Relaxed);
    if pid == 0 {
        return;
    }
    let t0 = std::time::Instant::now();
    // SAFETY: el PID es el del motor que arrancó esta app; el handle se abre ya, así que no puede pasar a ser otro proceso.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid) else { return };
        let mut done = false;
        while !done && t0.elapsed() < Duration::from_secs(6) {
            done = WaitForSingleObject(h, 50) == WAIT_OBJECT_0;
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        if !done && !crate::plumb::single::taken_by_another() {
            let ok = TerminateProcess(h, 0).is_ok();
            let line = format!("+ cierre: el motor web seguía vivo a los {:.0} s; terminado: {ok}\n", t0.elapsed().as_secs_f32());
            if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(profile.join("surf.log")) {
                let _ = std::io::Write::write_all(&mut f, line.as_bytes());
            }
        }
        let _ = CloseHandle(h);
    }
}
