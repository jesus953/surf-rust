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
