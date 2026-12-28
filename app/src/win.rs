//! Ayudas de Win32: recorte del webview (esquinas redondeadas y huecos para menús) y ajustes de la ventana.
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF};

/// Recorta el HWND a un rectángulo redondeado menos los `holes` (x, y, ancho, alto, radio; píxeles relativos al HWND).
pub fn set_region(hwnd: HWND, w: i32, h: i32, radius: i32, holes: &[[i32; 5]]) {
    unsafe {
        let rgn = if radius > 0 { CreateRoundRectRgn(0, 0, w + 1, h + 1, radius * 2, radius * 2) } else { CreateRectRgn(0, 0, w, h) };
        for hole in holes {
            let (x, y, hw, hh, r) = (hole[0], hole[1], hole[2], hole[3], hole[4]);
            let hr = if r > 0 { CreateRoundRectRgn(x, y, x + hw + 1, y + hh + 1, r * 2, r * 2) } else { CreateRectRgn(x, y, x + hw, y + hh) };
            CombineRgn(Some(rgn), Some(rgn), Some(hr), RGN_DIFF);
            let _ = DeleteObject(hr.into());
        }
        // El sistema pasa a ser dueño de la región.
        SetWindowRgn(hwnd, Some(rgn), true);
    }
}

/// Esquinas redondeadas de Windows 11 para la ventana sin marco.
pub fn round_window(hwnd: HWND) {
    unsafe {
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as *const _, std::mem::size_of_val(&pref) as u32);
    }
}

pub fn hwnd_of(h: &impl raw_window_handle::HasWindowHandle) -> Option<HWND> {
    match h.window_handle().ok()?.as_raw() {
        raw_window_handle::RawWindowHandle::Win32(w) => Some(HWND(w.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Foto del área cliente tal como la presenta Windows (la interfaz y las vistas web hijas juntas), con
/// `PrintWindow(PW_CLIENTONLY | PW_RENDERFULLCONTENT)`. Tarda unos milisegundos, frente a la foto de egui más las de
/// cada vista web (`CapturePreview`), que tardaban hasta medio segundo. `None` si falla o sale entera en negro.
/// Se llama desde otro hilo (`hwnd` como número): así el de la interfaz no se queda esperando.
pub fn print_client(hwnd: isize) -> Option<image::RgbaImage> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    unsafe {
        let h = HWND(hwnd as *mut _);
        let mut rc = RECT::default();
        GetClientRect(h, &mut rc).ok()?;
        let (w, hh) = (rc.right - rc.left, rc.bottom - rc.top);
        if w <= 0 || hh <= 0 {
            return None;
        }
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -hh, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut out = None;
        if let Ok(bmp) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(dc, bmp.into());
            // 1 = solo el área cliente, 2 = con el contenido de DirectComposition (vistas web y wgpu).
            let ok = PrintWindow(h, dc, PRINT_WINDOW_FLAGS(3)).as_bool();
            let _ = GdiFlush();
            if ok && !bits.is_null() {
                let src = std::slice::from_raw_parts(bits as *const u8, (w * hh * 4) as usize);
                let mut rgba = Vec::with_capacity(src.len());
                let mut lit = false;
                for p in src.chunks_exact(4) {
                    lit |= (p[0] | p[1] | p[2]) != 0;
                    rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
                }
                if lit {
                    out = image::RgbaImage::from_raw(w as u32, hh as u32, rgba);
                }
            }
            SelectObject(dc, old);
            let _ = DeleteObject(bmp.into());
        }
        let _ = DeleteDC(dc);
        out
    }
}

/// Posición real del ratón en coordenadas del área cliente (píxeles), aunque esté sobre un webview o parado.
pub fn cursor_in_client(hwnd: HWND) -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        ScreenToClient(hwnd, &mut pt).ok().ok()?;
        Some((pt.x, pt.y))
    }
}
