//! Sombras reales (y bordes suavizados) de los flotantes encima de la página.
//!
//! La página es una ventana hija encima de la superficie de egui, así que lo que egui pinta translúcido no se ve
//! sobre ella (los flotantes solo consiguen un hueco duro con `SetWindowRgn`). Aquí se pinta lo que falta en una
//! **ventana superpuesta** (`WS_EX_LAYERED`, `UpdateLayeredWindow` con alfa por píxel) propiedad de la ventana
//! principal:
//! - sigue a su dueña en el orden Z, se oculta al minimizarla y nunca se activa (`WS_EX_NOACTIVATE`);
//! - deja pasar el ratón (`WS_EX_TRANSPARENT` + `HTTRANSPARENT`);
//! - es un mapa de bits de GDI que compone DWM: si el proceso muere, Windows la destruye con él (sin el riesgo de
//!   «fantasmas» de una superficie OpenGL/wgpu propia);
//! - solo se repinta cuando cambian las sombras (clave de hash), nunca por fotograma.
//!
//! Qué pinta: las `box-shadow` de los flotantes donde egui no las pinta (fuera de la botonera), y, para los
//! flotantes que registran el color de su borde (`Edge`), el anillo de 1 px suavizado de su contorno. Para esos el
//! hueco del webview pasa a ser solo el interior exacto (`set_region`), así la esquina se mezcla con la página como
//! en Chromium en vez de verse en escalera.
//!
//! Uso por fotograma (hilo de la interfaz): los flotantes llaman a `add` mientras se pintan; `output_hook` llama a
//! `set_region` (en lugar de `win::set_region`) y al final a `present`.
use std::cell::RefCell;

use egui::{Color32, Rect};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CombineRgn, CreateCompatibleDC, CreateDIBSection, CreateRectRgn, CreateRoundRectRgn, DeleteDC, DeleteObject, SelectObject, SetWindowRgn,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HRGN, RGN_DIFF, RGN_OR,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsIconic, RegisterClassExW, ShowWindow, UpdateLayeredWindow, HTTRANSPARENT, MA_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE,
    ULW_ALPHA, WM_MOUSEACTIVATE, WM_NCHITTEST, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::kit::Shadow;

/// Contorno de un flotante con el color de su borde exterior (borde compuesto sobre el relleno, ya con la opacidad
/// del flotante). En puntos. Con `bottom`, la mitad de abajo usa ese otro color (flotantes con relleno en degradado,
/// o cuyas esquinas de abajo son de otro color; transparente = sin anillo abajo).
#[derive(Clone, Copy, PartialEq)]
pub struct Edge {
    pub rect: Rect,
    pub radius: f32,
    pub color: Color32,
    pub bottom: Option<Color32>,
}

/// Lo que se ha registrado en este fotograma: tandas de sombras con sus recortes (zonas donde egui ya las pinta).
#[derive(Default)]
struct Frame {
    shadows: Vec<(Shadow, usize)>,
    edges: Vec<(Edge, usize)>,
    /// Zonas en las que la tanda `i` ya está pintada por egui (la botonera): ahí no se repite.
    clips: Vec<Vec<Rect>>,
}

#[derive(Default)]
struct State {
    frame: Frame,
    hwnd: Option<HWND>,
    shown: bool,
    key: u64,
    /// Último recorte aplicado al webview (argumentos de `set_region`) y bordes con los que se hizo: si los bordes
    /// cambian sin que cambien los huecos (p. ej. el último fotograma de la animación de un menú), se rehace.
    last_region: Option<(HWND, (i32, i32), i32, i32, i32, Vec<[i32; 5]>, f32)>,
    region_edges: Vec<(Rect, f32)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Registra sombras (y bordes) de flotantes. `egui_clips` = cajas donde egui ya pinta esas mismas sombras (no se
/// repiten ahí). Llamar en el orden en que se apilan (lo de encima, lo último).
pub fn add(shadows: &[Shadow], edges: &[Edge], egui_clips: &[Rect]) {
    if !super::enabled() || (shadows.is_empty() && edges.is_empty()) {
        return;
    }
    STATE.with_borrow_mut(|s| {
        let batch = s.frame.clips.len();
        s.frame.clips.push(egui_clips.to_vec());
        s.frame.shadows.extend(shadows.iter().map(|sh| (*sh, batch)));
        s.frame.edges.extend(edges.iter().map(|e| (*e, batch)));
    });
}

/// Recorta el webview como `win::set_region`, pero los huecos de los flotantes con borde registrado (`Edge`) son el
/// interior exacto (los píxeles con cobertura completa): su anillo suavizado lo pinta la ventana superpuesta.
/// `origin` = esquina del webview en píxeles del área cliente; `ppp` = píxeles por punto.
pub fn set_region(hwnd: HWND, origin: (i32, i32), w: i32, h: i32, radius: i32, holes: &[[i32; 5]], ppp: f32) {
    let edges: Vec<(f32, f32, f32, f32, f32)> = STATE.with_borrow_mut(|s| {
        s.last_region = Some((hwnd, origin, w, h, radius, holes.to_vec(), ppp));
        s.region_edges = s.frame.edges.iter().map(|(e, _)| (e.rect, e.radius)).collect();
        s.frame.edges.iter().map(|(e, _)| (e.rect.left() * ppp, e.rect.top() * ppp, e.rect.right() * ppp, e.rect.bottom() * ppp, e.radius * ppp)).collect()
    });
    unsafe {
        let rgn = if radius > 0 { CreateRoundRectRgn(0, 0, w + 1, h + 1, radius * 2, radius * 2) } else { CreateRectRgn(0, 0, w, h) };
        for hole in holes {
            let (x, y, hw, hh, r) = (hole[0], hole[1], hole[2], hole[3], hole[4]);
            // ¿Es el hueco de un flotante con borde? (mismo rectángulo, en píxeles, ±1).
            let (ax, ay) = (x + origin.0, y + origin.1);
            let edge = edges.iter().find(|e| (e.0.round() as i32 - ax).abs() <= 1 && (e.1.round() as i32 - ay).abs() <= 1 && ((e.2 - e.0).round() as i32 - hw).abs() <= 1 && ((e.3 - e.1).round() as i32 - hh).abs() <= 1);
            let hr = match edge {
                Some(e) => interior_region(*e, origin),
                None if r > 0 => CreateRoundRectRgn(x, y, x + hw + 1, y + hh + 1, r * 2, r * 2),
                None => CreateRectRgn(x, y, x + hw, y + hh),
            };
            CombineRgn(Some(rgn), Some(rgn), Some(hr), RGN_DIFF);
            let _ = DeleteObject(hr.into());
        }
        // El sistema pasa a ser dueño de la región.
        SetWindowRgn(hwnd, Some(rgn), true);
    }
}

/// Recorta una ventana propia a su rectángulo redondeado (`w`×`h` px, radio `radius` px). Con las sombras activas,
/// solo los píxeles de cobertura completa: el anillo suavizado lo pinta la ventana superpuesta con el `Edge` que
/// registre el flotante (p. ej. el emergente de una extensión). Si no, como `win::set_region`.
pub fn set_window_region(hwnd: HWND, w: i32, h: i32, radius: f32) {
    if !super::enabled() {
        crate::win::set_region(hwnd, w, h, radius.round() as i32, &[]);
        return;
    }
    unsafe {
        let rgn = interior_region((0.0, 0.0, w as f32, h as f32, radius), (0, 0));
        SetWindowRgn(hwnd, Some(rgn), true);
    }
}

/// Región con los píxeles de cobertura completa del rectángulo redondeado `e` (píxeles del cliente), relativa a `origin`.
unsafe fn interior_region(e: (f32, f32, f32, f32, f32), origin: (i32, i32)) -> HRGN {
    let (x0, y0, x1, y1, r) = e;
    let rgn = CreateRectRgn(0, 0, 0, 0);
    let (py0, py1) = (y0.floor() as i32, y1.ceil() as i32);
    let add = |a: i32, b: i32, t: i32, bt: i32| {
        if b > a && bt > t {
            let part = CreateRectRgn(a - origin.0, t - origin.1, b - origin.0, bt - origin.1);
            CombineRgn(Some(rgn), Some(rgn), Some(part), RGN_OR);
            let _ = DeleteObject(part.into());
        }
    };
    let run = |py: i32| -> (i32, i32) {
        let cy = py as f32 + 0.5;
        let (mut a, mut b) = (i32::MAX, i32::MIN);
        for px in x0.floor() as i32..x1.ceil() as i32 {
            if coverage(px as f32 + 0.5, cy, x0, y0, x1, y1, r) >= 0.999 {
                a = a.min(px);
                b = b.max(px + 1);
            }
        }
        (a, b)
    };
    // Filas de las esquinas una a una; el tramo central de golpe.
    let rr = r.ceil() as i32 + 1;
    let mid0 = (py0 + rr).min(py1);
    let mid1 = (py1 - rr).max(mid0);
    for py in (py0..mid0).chain(mid1..py1) {
        let (a, b) = run(py);
        add(a, b, py, py + 1);
    }
    if mid1 > mid0 {
        let (a, b) = run(mid0);
        add(a, b, mid0, mid1);
    }
    rgn
}

/// Cobertura (0..1) del rectángulo redondeado en el punto (centro de píxel).
#[inline]
fn coverage(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    let (hx, hy) = ((x1 - x0) * 0.5, (y1 - y0) * 0.5);
    let r = r.min(hx).min(hy).max(0.0);
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let d = outside + qx.max(qy).min(0.0) - r;
    (0.5 - d).clamp(0.0, 1.0)
}

/// Pinta (o esconde) la ventana superpuesta con lo registrado en este fotograma y vacía el registro.
/// `main` = ventana principal; `client` = tamaño del área cliente en puntos.
pub fn present(main: Option<HWND>, ppp: f32, client: Rect) {
    // Huecos iguales pero bordes distintos: el recorte del webview se hizo con otros contornos; rehacerlo.
    let redo = STATE.with_borrow(|s| {
        let now: Vec<(Rect, f32)> = s.frame.edges.iter().map(|(e, _)| (e.rect, e.radius)).collect();
        s.last_region.clone().filter(|_| now != s.region_edges)
    });
    if let Some((hwnd, origin, w, h, radius, holes, ppp)) = redo {
        set_region(hwnd, origin, w, h, radius, &holes, ppp);
    }
    STATE.with_borrow_mut(|s| {
        let frame = std::mem::take(&mut s.frame);
        let Some(main) = main else { return };
        if frame.shadows.is_empty() && frame.edges.is_empty() {
            if s.shown {
                if let Some(h) = s.hwnd {
                    unsafe {
                        let _ = ShowWindow(h, SW_HIDE);
                    }
                }
                s.shown = false;
                s.key = 0;
            }
            return;
        }
        if unsafe { IsIconic(main).as_bool() } {
            return;
        }
        let mut origin = POINT { x: 0, y: 0 };
        unsafe {
            let _ = ClientToScreen(main, &mut origin);
        }
        let key = hash_frame(&frame, ppp, client, origin);
        if key == s.key && s.shown {
            return;
        }
        s.key = key;
        let t0 = std::time::Instant::now();
        let rendered = render(&frame, ppp, client);
        super::stats::note("sombras: mapa", t0.elapsed().as_secs_f64() * 1000.0);
        let Some(bmp) = rendered else {
            if let (Some(h), true) = (s.hwnd, s.shown) {
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
            s.shown = false;
            return;
        };
        let hwnd = match s.hwnd {
            Some(h) => h,
            None => match create_window(main) {
                Some(h) => {
                    s.hwnd = Some(h);
                    h
                }
                None => return,
            },
        };
        let pos = POINT { x: origin.x + bmp.x, y: origin.y + bmp.y };
        let t1 = std::time::Instant::now();
        let uploaded = upload(hwnd, &bmp, pos);
        super::stats::note("sombras: UpdateLayeredWindow", t1.elapsed().as_secs_f64() * 1000.0);
        if uploaded && !s.shown {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            s.shown = true;
        }
        dump_for_tests(&bmp);
    });
}

/// Mapa de bits listo para `UpdateLayeredWindow`: BGRA premultiplicado, en píxeles del área cliente.
struct Bitmap {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    bgra: Vec<u8>,
}

fn hash_frame(f: &Frame, ppp: f32, client: Rect, origin: POINT) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut put = |v: f32| v.to_bits().hash(&mut h);
    for (s, b) in &f.shadows {
        for v in [s.rect.left(), s.rect.top(), s.rect.right(), s.rect.bottom(), s.radius, s.offset.x, s.offset.y, s.blur, s.spread] {
            put(v);
        }
        put(f32::from_bits(u32::from_le_bytes(s.color.to_array())));
        put(*b as f32);
    }
    for (e, _) in &f.edges {
        for v in [e.rect.left(), e.rect.top(), e.rect.right(), e.rect.bottom(), e.radius] {
            put(v);
        }
        put(f32::from_bits(u32::from_le_bytes(e.color.to_array())));
        put(f32::from_bits(u32::from_le_bytes(e.bottom.unwrap_or(e.color).to_array())));
    }
    for c in f.clips.iter().flatten() {
        for v in [c.left(), c.top(), c.right(), c.bottom()] {
            put(v);
        }
    }
    for v in [ppp, client.width(), client.height(), origin.x as f32, origin.y as f32] {
        put(v);
    }
    h.finish()
}

/// Caja de una sombra ya desplazada y expandida, en píxeles: (x0, y0, x1, y1, radio, sigma).
fn shadow_px(s: &Shadow, ppp: f32) -> (f32, f32, f32, f32, f32, f32) {
    let r = s.rect.translate(s.offset).expand(s.spread);
    ((r.left() * ppp), (r.top() * ppp), (r.right() * ppp), (r.bottom() * ppp), ((s.radius + s.spread).max(0.0) * ppp), s.blur * 0.5 * ppp)
}

fn render(f: &Frame, ppp: f32, client: Rect) -> Option<Bitmap> {
    let (cw, ch) = ((client.width() * ppp).round() as i32, (client.height() * ppp).round() as i32);
    // Caja total: sombras con su desenfoque (3σ) y bordes con 1 px de margen, dentro del área cliente.
    let (mut bx0, mut by0, mut bx1, mut by1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    let mut grow = |x0: f32, y0: f32, x1: f32, y1: f32| {
        bx0 = bx0.min(x0.floor() as i32);
        by0 = by0.min(y0.floor() as i32);
        bx1 = bx1.max(x1.ceil() as i32);
        by1 = by1.max(y1.ceil() as i32);
    };
    for (s, _) in &f.shadows {
        if s.color.a() == 0 {
            continue;
        }
        let (x0, y0, x1, y1, _, sg) = shadow_px(s, ppp);
        let m = 3.0 * sg + 1.0;
        grow(x0 - m, y0 - m, x1 + m, y1 + m);
    }
    for (e, _) in &f.edges {
        grow(e.rect.left() * ppp - 1.0, e.rect.top() * ppp - 1.0, e.rect.right() * ppp + 1.0, e.rect.bottom() * ppp + 1.0);
    }
    let (bx0, by0, bx1, by1) = (bx0.max(0), by0.max(0), bx1.min(cw), by1.min(ch));
    if bx1 <= bx0 || by1 <= by0 {
        return None;
    }
    let (w, h) = ((bx1 - bx0) as usize, (by1 - by0) as usize);
    // Acumulador premultiplicado (r, g, b, a) en 0..1.
    let mut acc = vec![[0.0f32; 4]; w * h];

    // Flotantes en orden de apilado: cada sombra se compone y luego el flotante tapa lo de debajo (su interior queda
    // transparente para que se vea el de egui por el hueco; su anillo, con el color del borde si lo conocemos).
    let mut i = 0;
    while i < f.shadows.len() || i == 0 {
        // Sombras consecutivas del mismo flotante (misma caja).
        let Some((first, _)) = f.shadows.get(i) else { break };
        let mut j = i;
        while j < f.shadows.len() && f.shadows[j].0.rect == first.rect && f.shadows[j].0.radius == first.radius {
            let (s, batch) = &f.shadows[j];
            composite_shadow(&mut acc, w, h, bx0, by0, s, ppp, &f.clips[*batch]);
            j += 1;
        }
        let panel = (first.rect.left() * ppp, first.rect.top() * ppp, first.rect.right() * ppp, first.rect.bottom() * ppp, first.radius * ppp);
        let edge = f.edges.iter().find(|(e, _)| e.rect == first.rect).map(|(e, _)| (e.color, e.bottom.unwrap_or(e.color)));
        cover_panel(&mut acc, w, h, bx0, by0, panel, edge, &clip_px(&f.clips[f.shadows[i].1], ppp));
        i = j;
    }
    // Bordes de flotantes sin sombra.
    for (e, batch) in &f.edges {
        if !f.shadows.iter().any(|(s, _)| s.rect == e.rect) {
            let panel = (e.rect.left() * ppp, e.rect.top() * ppp, e.rect.right() * ppp, e.rect.bottom() * ppp, e.radius * ppp);
            cover_panel(&mut acc, w, h, bx0, by0, panel, Some((e.color, e.bottom.unwrap_or(e.color))), &clip_px(&f.clips[*batch], ppp));
        }
    }

    let mut bgra = vec![0u8; w * h * 4];
    let mut any = false;
    for (k, p) in acc.iter().enumerate() {
        let a = (p[3].clamp(0.0, 1.0) * 255.0).round() as u8;
        if a == 0 {
            continue;
        }
        any = true;
        let q = |v: f32| ((v.clamp(0.0, 1.0) * 255.0).round() as u8).min(a);
        bgra[k * 4] = q(p[2]);
        bgra[k * 4 + 1] = q(p[1]);
        bgra[k * 4 + 2] = q(p[0]);
        bgra[k * 4 + 3] = a;
    }
    any.then_some(Bitmap { x: bx0, y: by0, w: w as i32, h: h as i32, bgra })
}

/// Rectángulos de recorte de egui en píxeles, redondeados como las tijeras de egui-wgpu.
fn clip_px(clips: &[Rect], ppp: f32) -> Vec<(i32, i32, i32, i32)> {
    clips.iter().map(|c| ((c.left() * ppp).round() as i32, (c.top() * ppp).round() as i32, (c.right() * ppp).round() as i32, (c.bottom() * ppp).round() as i32)).collect()
}

fn in_clips(clips: &[(i32, i32, i32, i32)], x: i32, y: i32) -> bool {
    clips.iter().any(|c| x >= c.0 && x < c.2 && y >= c.1 && y < c.3)
}

/// Compone una `box-shadow` (rectángulo redondeado desenfocado: tres pasadas de caja ≈ gaussiana de σ = blur/2)
/// sobre el acumulador, sin su propia caja (CSS no pinta la sombra exterior bajo el elemento) ni donde egui ya la pinta.
#[allow(clippy::too_many_arguments)]
fn composite_shadow(acc: &mut [[f32; 4]], w: usize, h: usize, bx0: i32, by0: i32, s: &Shadow, ppp: f32, clips: &[Rect]) {
    if s.color.a() == 0 {
        return;
    }
    let (x0, y0, x1, y1, r, sg) = shadow_px(s, ppp);
    let pad = (3.0 * sg).ceil() as i32 + 1;
    let (lx0, ly0) = (x0.floor() as i32 - pad, y0.floor() as i32 - pad);
    let (lw, lh) = ((x1.ceil() as i32 + pad - lx0).max(1) as usize, (y1.ceil() as i32 + pad - ly0).max(1) as usize);
    let mut m = vec![0.0f32; lw * lh];
    for yy in 0..lh {
        let cy = (ly0 + yy as i32) as f32 + 0.5;
        for xx in 0..lw {
            m[yy * lw + xx] = coverage((lx0 + xx as i32) as f32 + 0.5, cy, x0, y0, x1, y1, r);
        }
    }
    if sg >= 0.5 {
        // Ancho de caja para que tres pasadas den la varianza σ²: 3·(n² − 1)/12 = σ².
        let n = ((4.0 * sg * sg + 1.0).sqrt().round() as usize).max(1) | 1;
        let mut tmp = vec![0.0f32; lw.max(lh)];
        for _ in 0..3 {
            for yy in 0..lh {
                box_blur(&mut m[yy * lw..(yy + 1) * lw], 1, n, &mut tmp);
            }
            for xx in 0..lw {
                box_blur(&mut m[xx..], lw, n, &mut tmp);
            }
        }
    }
    let clips = clip_px(clips, ppp);
    let own = (s.rect.left() * ppp, s.rect.top() * ppp, s.rect.right() * ppp, s.rect.bottom() * ppp, s.radius * ppp);
    let c = s.color.to_normalized_gamma_f32();
    // `Color32` es premultiplicado: pasamos a color + alfa.
    let ca = c[3];
    let col = if ca > 0.0 { [c[0] / ca, c[1] / ca, c[2] / ca] } else { [0.0; 3] };
    for yy in 0..lh {
        let py = ly0 + yy as i32;
        if py < by0 || py >= by0 + h as i32 {
            continue;
        }
        for xx in 0..lw {
            let px = lx0 + xx as i32;
            if px < bx0 || px >= bx0 + w as i32 {
                continue;
            }
            let mut a = m[yy * lw + xx] * ca;
            if a <= 0.0005 || in_clips(&clips, px, py) {
                continue;
            }
            a *= 1.0 - coverage(px as f32 + 0.5, py as f32 + 0.5, own.0, own.1, own.2, own.3, own.4);
            let d = &mut acc[(py - by0) as usize * w + (px - bx0) as usize];
            for k in 0..3 {
                d[k] = col[k] * a + d[k] * (1.0 - a);
            }
            d[3] = a + d[3] * (1.0 - a);
        }
    }
}

/// Media móvil de ancho `n` (impar) sobre `len` elementos separados `stride`, con bordes a cero.
fn box_blur(v: &mut [f32], stride: usize, n: usize, tmp: &mut [f32]) {
    let len = if stride == 1 { v.len() } else { (v.len() + stride - 1) / stride };
    let half = n / 2;
    let inv = 1.0 / n as f32;
    let mut sum = 0.0f32;
    for k in 0..half.min(len) {
        sum += v[k * stride];
    }
    for i in 0..len {
        if i + half < len {
            sum += v[(i + half) * stride];
        }
        if i > half {
            sum -= v[(i - half - 1) * stride];
        }
        tmp[i] = sum * inv;
    }
    for i in 0..len {
        v[i * stride] = tmp[i];
    }
}

/// El flotante tapa lo de debajo: interior transparente (se ve el de egui por el hueco) y, si se conoce el color del
/// borde, anillo suavizado con ese color (donde egui no pinta ya: fuera de la botonera). `edge` = (arriba, abajo).
#[allow(clippy::too_many_arguments)]
fn cover_panel(acc: &mut [[f32; 4]], w: usize, h: usize, bx0: i32, by0: i32, p: (f32, f32, f32, f32, f32), edge: Option<(Color32, Color32)>, clips: &[(i32, i32, i32, i32)]) {
    let (x0, y0, x1, y1, r) = p;
    let ec = edge.map(|(t, b)| (t.to_normalized_gamma_f32(), b.to_normalized_gamma_f32()));
    let ya = (y0.floor() as i32).max(by0);
    let yb = (y1.ceil() as i32).min(by0 + h as i32);
    let xa = (x0.floor() as i32).max(bx0);
    let xb = (x1.ceil() as i32).min(bx0 + w as i32);
    for py in ya..yb {
        for px in xa..xb {
            let c = coverage(px as f32 + 0.5, py as f32 + 0.5, x0, y0, x1, y1, r);
            if c <= 0.0 {
                continue;
            }
            let d = &mut acc[(py - by0) as usize * w + (px - bx0) as usize];
            if c >= 0.999 {
                *d = [0.0; 4];
                continue;
            }
            for k in 0..4 {
                d[k] *= 1.0 - c;
            }
            if let (Some((et, eb)), false) = (ec, in_clips(clips, px, py)) {
                // `to_normalized_gamma_f32` de un `Color32` ya es premultiplicado.
                let e = if py as f32 + 0.5 < (y0 + y1) * 0.5 { et } else { eb };
                for k in 0..4 {
                    d[k] += e[k] * c;
                }
            }
        }
    }
}

fn create_window(owner: HWND) -> Option<HWND> {
    unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
    unsafe {
        let inst = GetModuleHandleW(None).ok()?;
        let class = w!("SurfRsShadow");
        let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: class, ..Default::default() };
        // Si ya estaba registrada (segunda ventana), RegisterClassExW falla y no pasa nada.
        RegisterClassExW(&wc);
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class,
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )
        .ok()
    }
}

fn upload(hwnd: HWND, b: &Bitmap, pos: POINT) -> bool {
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return false;
        }
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: b.w, biHeight: -b.h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let ok = match CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(bmp) if !bits.is_null() => {
                std::ptr::copy_nonoverlapping(b.bgra.as_ptr(), bits as *mut u8, b.bgra.len());
                let old = SelectObject(dc, bmp.into());
                let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
                let size = SIZE { cx: b.w, cy: b.h };
                let src = POINT { x: 0, y: 0 };
                let r = UpdateLayeredWindow(hwnd, None, Some(&pos), Some(&size), Some(dc), Some(&src), Default::default(), Some(&blend), ULW_ALPHA).is_ok();
                SelectObject(dc, old);
                let _ = DeleteObject(bmp.into());
                r
            }
            _ => false,
        };
        let _ = DeleteDC(dc);
        ok
    }
}

/// Solo pruebas: con `SURF_SHADOW_DUMP=<carpeta>` guarda el último mapa de bits (PNG RGBA sin premultiplicar) y su
/// posición en el área cliente (`shadow.txt`), para componerlo con una captura de `PrintWindow`, que no lo incluye.
fn dump_for_tests(b: &Bitmap) {
    let Some(dir) = std::env::var_os("SURF_SHADOW_DUMP") else { return };
    let dir = std::path::PathBuf::from(dir);
    let mut rgba = Vec::with_capacity(b.bgra.len());
    for p in b.bgra.chunks_exact(4) {
        let a = p[3] as f32 / 255.0;
        let un = |v: u8| if a > 0.0 { ((v as f32 / a).round().min(255.0)) as u8 } else { 0 };
        rgba.extend_from_slice(&[un(p[2]), un(p[1]), un(p[0]), p[3]]);
    }
    let _ = image::save_buffer(dir.join("shadow.png"), &rgba, b.w as u32, b.h as u32, image::ColorType::Rgba8);
    let _ = std::fs::write(dir.join("shadow.txt"), format!("{} {} {} {}", b.x, b.y, b.w, b.h));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn coverage_is_exact_inside_and_soft_on_the_edge() {
        let (x0, y0, x1, y1, r) = (10.0, 10.0, 110.0, 60.0, 10.0);
        assert_eq!(coverage(60.5, 35.5, x0, y0, x1, y1, r), 1.0);
        assert_eq!(coverage(5.5, 35.5, x0, y0, x1, y1, r), 0.0);
        // Píxel a caballo del borde izquierdo (10.0): mitad dentro.
        assert!((coverage(10.0, 35.5, x0, y0, x1, y1, r) - 0.5).abs() < 0.01);
        // La esquina redondeada deja fuera el píxel de la punta.
        assert_eq!(coverage(10.5, 10.5, x0, y0, x1, y1, r), 0.0);
    }

    #[test]
    fn shadow_is_outside_the_box_and_fades() {
        let s = Shadow { rect: Rect::from_min_size(pos2(40.0, 40.0), vec2(100.0, 60.0)), radius: 9.0, offset: vec2(0.0, 2.0), blur: 10.0, spread: 0.0, color: Color32::from_black_alpha(31) };
        let mut st = Frame::default();
        st.clips.push(Vec::new());
        st.shadows.push((s, 0));
        let b = render(&st, 1.0, Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0))).expect("mapa");
        let a_at = |x: i32, y: i32| if x < b.x || y < b.y || x >= b.x + b.w || y >= b.y + b.h { 0 } else { b.bgra[(((y - b.y) * b.w + (x - b.x)) * 4 + 3) as usize] };
        // Dentro de la caja: transparente (se ve el flotante por el hueco).
        assert_eq!(a_at(90, 70), 0);
        // Justo debajo: sombra visible; más lejos, se desvanece.
        assert!(a_at(90, 103) > 5, "debajo {}", a_at(90, 103));
        assert!(a_at(90, 103) > a_at(90, 112));
        assert_eq!(a_at(90, 130), 0);
    }

    #[test]
    fn egui_clips_are_left_alone() {
        let s = Shadow { rect: Rect::from_min_size(pos2(40.0, 40.0), vec2(100.0, 60.0)), radius: 9.0, offset: vec2(0.0, 2.0), blur: 10.0, spread: 0.0, color: Color32::from_black_alpha(31) };
        let mut st = Frame::default();
        st.clips.push(vec![Rect::from_min_max(pos2(0.0, 0.0), pos2(90.0, 200.0))]);
        st.shadows.push((s, 0));
        let b = render(&st, 1.0, Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0))).expect("mapa");
        let a_at = |x: i32, y: i32| b.bgra[(((y - b.y) * b.w + (x - b.x)) * 4 + 3) as usize];
        assert_eq!(a_at(60, 103), 0);
        assert!(a_at(120, 103) > 5);
    }

    #[test]
    fn edge_ring_takes_the_border_color() {
        let e = Edge { rect: Rect::from_min_size(pos2(20.5, 20.0), vec2(50.0, 30.0)), radius: 9.0, color: Color32::from_rgb(191, 191, 191), bottom: None };
        let mut st = Frame::default();
        st.clips.push(Vec::new());
        st.edges.push((e, 0));
        let b = render(&st, 1.0, Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0))).expect("mapa");
        let px = |x: i32, y: i32| {
            let k = (((y - b.y) * b.w + (x - b.x)) * 4) as usize;
            [b.bgra[k], b.bgra[k + 3]]
        };
        // Columna 20 a medio cubrir: alfa ≈ 0,5 y color premultiplicado ≈ 191·0,5.
        let [c, a] = px(20, 35);
        assert!((120..=135).contains(&a), "alfa {a}");
        assert!((90..=100).contains(&c), "color {c}");
        // Interior transparente.
        assert_eq!(px(45, 35)[1], 0);
    }

    #[test]
    fn edge_bottom_color_is_used_in_the_lower_half() {
        let e = Edge { rect: Rect::from_min_size(pos2(20.5, 20.0), vec2(50.0, 30.0)), radius: 9.0, color: Color32::from_rgb(200, 200, 200), bottom: Some(Color32::TRANSPARENT) };
        let mut st = Frame::default();
        st.clips.push(Vec::new());
        st.edges.push((e, 0));
        let b = render(&st, 1.0, Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0))).expect("mapa");
        let a_at = |x: i32, y: i32| b.bgra[(((y - b.y) * b.w + (x - b.x)) * 4 + 3) as usize];
        // Columna 20 a medio cubrir: anillo arriba, nada abajo.
        assert!(a_at(20, 31) > 90, "arriba {}", a_at(20, 31));
        assert_eq!(a_at(20, 39), 0);
    }
}
