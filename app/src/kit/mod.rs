//! Kit de flotantes de Surf: menú contextual (familia A), menú desplegable (familia B), tooltips y toasts,
//! más la interacción de pestañas (clic derecho, renombrar, arrastrar) y el tirador de la barra lateral.
//! Referencia: spec/10-menus-tooltips.md, spec/01-chrome-sidebar.md, spec/css/10-menus-tooltips.css.
//!
//! Todo flotante se pinta en un `egui::Area` en primer plano y registra su forma en `Out::overlays`
//! (→ `App::overlays`) para que el webview tenga un hueco idéntico. Las sombras no pueden ir sobre la página:
//! se pintan en la capa de fondo, recortadas a la botonera (`Out::shadows`).
pub mod confirm;
pub mod context_menu;
pub(crate) mod drag;
pub mod dropdown;
mod tabs;
pub mod toast;
pub mod tooltip;

use std::sync::Arc;

use egui::{pos2, Color32, FontId, Pos2, Rect, Shape, Stroke};

/// Lo que cada flotante deja para el final del fotograma.
#[derive(Default)]
pub struct Out {
    /// Huecos del webview: (caja, radio). Las formas no rectangulares van troceadas en filas de 1 px.
    pub overlays: Vec<(Rect, f32)>,
    /// Sombras `box-shadow` (egui las pinta sobre la botonera; encima de la página, `render::shadow`).
    pub shadows: Vec<Shadow>,
    /// Contorno y color del borde de los flotantes opacos: su esquina se suaviza sobre la página (`render::shadow`).
    pub edges: Vec<crate::render::shadow::Edge>,
    /// Cajas de los flotantes modales (menús): fuera de ellas el ratón no llega a lo de debajo.
    pub modal: Vec<Rect>,
}

/// Una capa de `box-shadow`: caja, radio, desplazamiento, desenfoque, expansión y color.
#[derive(Clone, Copy)]
pub struct Shadow {
    pub rect: Rect,
    pub radius: f32,
    pub offset: egui::Vec2,
    pub blur: f32,
    pub spread: f32,
    pub color: Color32,
}

/// Estado del kit dentro de `App`.
pub struct Kit {
    pub menu: Option<context_menu::ContextMenu>,
    pub dropdown: Option<dropdown::Dropdown>,
    pub tips: tooltip::Tips,
    pub toasts: toast::Toasts,
    /// Pestaña que se está renombrando en la barra lateral.
    pub(crate) rename: Option<tabs::Rename>,
    /// Arrastre de pestaña en curso.
    pub(crate) drag: Option<drag::TabDrag>,
    /// Cajas de las pestañas y de la barra lateral pintadas en este fotograma (para el arrastre).
    pub(crate) tab_rects: Vec<drag::TabRect>,
    pub(crate) side_rect: Option<Rect>,
    /// Ancho actual de la barra lateral (250–400, como Surf) y arrastre del tirador.
    pub side_w: f32,
    pub(crate) resize: Option<(f32, f32)>,
    /// Cajas modales del fotograma anterior (para `filter_input`).
    modal: Vec<Rect>,
    /// Un clic fuera pidió cerrar los menús.
    dismiss: bool,
    /// Botones cuyo «soltar» hay que tragarse (el clic que cerró un menú no debe llegar a lo de debajo).
    swallow: Vec<egui::PointerButton>,
    /// Al cerrar el menú hay que devolver el teclado a la página.
    pub(crate) refocus_web: bool,
    /// Sombras pendientes de pintar este fotograma.
    pub(crate) out: Out,
}

impl Default for Kit {
    fn default() -> Self {
        Self {
            menu: None,
            dropdown: None,
            tips: Default::default(),
            toasts: Default::default(),
            rename: None,
            drag: None,
            tab_rects: Vec::new(),
            side_rect: None,
            side_w: SIDE_DEFAULT,
            resize: None,
            modal: Vec::new(),
            dismiss: false,
            swallow: Vec::new(),
            refocus_web: false,
            out: Out::default(),
        }
    }
}

/// Ancho de la barra lateral: por defecto y mínimo 250, máximo 400; por debajo de 250 − 75 se oculta (Surf: `ai`, `Hh`, `au`).
pub const SIDE_DEFAULT: f32 = 250.0;
pub const SIDE_MAX: f32 = 400.0;
pub const SIDE_CLOSE: f32 = 75.0;

impl Kit {
    /// Flotantes del kit en una ventana sin página web (la de Ajustes): tooltips, menú, desplegable y toasts, con las
    /// sombras pintadas sin recorte. Devuelve la fila elegida en el menú o el desplegable: (id, arg, target).
    pub fn show_plain(&mut self, ctx: &egui::Context, full: Rect, icons: &mut crate::icons::Icons, dark: bool, fg: Color32) -> Option<(&'static str, u64, u64)> {
        use context_menu::Outcome;
        let mut out = std::mem::take(&mut self.out);
        let dismiss = std::mem::take(&mut self.dismiss);
        let mut picked = None;
        if self.modal_open() {
            self.tips.hide();
        }
        self.tips.show(ctx, full, dark, fg, &mut out);
        if let Some(mut m) = self.menu.take() {
            match m.show(ctx, full, icons, dark, dismiss, &mut out) {
                Outcome::None => self.menu = Some(m),
                Outcome::Close => {}
                Outcome::Pick(id, arg) => picked = Some((id, arg, m.target)),
            }
            ctx.request_repaint();
        }
        if let Some(mut d) = self.dropdown.take() {
            match d.show(ctx, full, icons, dark, dismiss, &mut out) {
                Outcome::None => self.dropdown = Some(d),
                Outcome::Close => {}
                Outcome::Pick(id, arg) => picked = Some((id, arg, d.target)),
            }
            ctx.request_repaint();
        }
        self.toasts.show(ctx, full, icons, dark, None, &mut out);
        paint_shadows(&ctx.layer_painter(egui::LayerId::background()), &out.shadows, &[full]);
        self.modal = std::mem::take(&mut out.modal);
        out.shadows.clear();
        out.edges.clear();
        out.overlays.clear();
        self.out = out;
        picked
    }

    /// ¿Hay un menú abierto (modal)?
    pub fn modal_open(&self) -> bool {
        self.menu.is_some() || self.dropdown.is_some()
    }

    /// Filtra la entrada mientras hay un menú abierto, como el `<dialog>` modal de Surf: un clic fuera solo cierra
    /// el menú (no llega a lo de debajo) y lo de debajo no ve pasar el ratón. Llamar al final de `raw_input_hook`.
    pub fn filter_input(&mut self, raw: &mut egui::RawInput) {
        use egui::Event;
        if !self.modal_open() && self.swallow.is_empty() {
            return;
        }
        let open = self.modal_open();
        let inside = |modal: &[Rect], p: Pos2| modal.iter().any(|r| r.contains(p));
        let mut gone = false;
        let mut out = Vec::with_capacity(raw.events.len());
        for ev in raw.events.drain(..) {
            match &ev {
                Event::PointerButton { pos, button, pressed: true, .. } if open && !inside(&self.modal, *pos) => {
                    self.dismiss = true;
                    if !self.swallow.contains(button) {
                        self.swallow.push(*button);
                    }
                }
                Event::PointerButton { button, pressed: false, .. } if self.swallow.contains(button) => {
                    self.swallow.retain(|b| b != button);
                }
                Event::PointerMoved(p) if open && !self.dismiss && !inside(&self.modal, *p) => {
                    if !gone {
                        gone = true;
                        out.push(Event::PointerGone);
                    }
                }
                _ => {
                    if matches!(ev, Event::PointerMoved(_)) {
                        gone = false;
                    }
                    out.push(ev);
                }
            }
        }
        raw.events = out;
    }
}

/// Huecos que hay que recortar en el webview: los que egui dice que pinta encima (`paint_areas`), sustituidos por
/// las formas exactas de `overlays` cuando las conocemos. Devuelve (caja, radio) en puntos.
///
/// Una zona de egui que contiene formas declaradas se sustituye por TODAS ellas: un flotante pequeño que cae dentro
/// de un panel grande (la vista previa del contexto en la barra lateral asomada, un tooltip en la barra superior)
/// dejaría el panel detrás de la página si el panel no declara también su forma. Una forma vacía (ancho o alto 0)
/// declara «esta zona no abre hueco» (una barra que se está abriendo y aún no tiene hueco, ver main.rs).
pub fn holes(paint_areas: &[Rect], overlays: &[(Rect, f32)], visible: Rect) -> Vec<(Rect, f32)> {
    let mut out: Vec<(Rect, f32)> = Vec::new();
    for h in paint_areas {
        let inside: Vec<&(Rect, f32)> = overlays.iter().filter(|(o, _)| o.intersects(*h) && h.expand(1.5).contains_rect(o.intersect(visible))).collect();
        if inside.is_empty() {
            out.push((*h, 0.0));
        } else {
            for (o, r) in inside {
                if o.width() > 0.0 && o.height() > 0.0 && !out.iter().any(|(q, _)| q == o) {
                    out.push((*o, *r));
                }
            }
        }
    }
    // Lo declarado en `overlays` está siempre encima de la página, lo diga egui o no: una capa que solo pinta (sin
    // reservar sitio) no sale en `paint_areas`, y sin esto quedaba detrás de la web (Mis cosas, vista previa del contexto).
    for (o, r) in overlays {
        let seen = o.intersect(visible);
        if seen.width() > 0.5 && seen.height() > 0.5 && !out.iter().any(|(q, _)| q == o) {
            out.push((*o, *r));
        }
    }
    out
}

/// Texto en una línea con el espaciado de letras de CSS y «…» si pasa de `max_w`.
pub fn text(ctx: &egui::Context, s: &str, font: FontId, color: Color32, letter_spacing: f32, max_w: Option<f32>) -> Arc<egui::Galley> {
    use egui::text::{LayoutJob, TextFormat, TextWrapping};
    let fmt = TextFormat { font_id: font.clone(), color, extra_letter_spacing: letter_spacing, ..Default::default() };
    let mut job = LayoutJob::default();
    if s.contains('⌘') {
        // Chromium saca «⌘» de una fuente de reserva de ancho completo (≈1 em); la de Segoe UI Symbol es más pequeña.
        let row = ctx.fonts_mut(|f| f.row_height(&font));
        let fmt = TextFormat { line_height: Some(row), ..fmt };
        let big = TextFormat { font_id: FontId::new(font.size * 1.4, font.family.clone()), valign: egui::Align::Center, ..fmt.clone() };
        let mut rest = s;
        while let Some(k) = rest.find('⌘') {
            job.append(&rest[..k], 0.0, fmt.clone());
            job.append("⌘", 0.0, big.clone());
            rest = &rest[k + '⌘'.len_utf8()..];
        }
        job.append(rest, 0.0, fmt);
    } else {
        job.append(s, 0.0, fmt);
    }
    job.wrap = TextWrapping { max_width: max_w.unwrap_or(f32::INFINITY), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ctx.fonts_mut(|f| f.layout_job(job))
}

/// Contorno de un rectángulo redondeado con radio fraccionario (egui redondea los suyos a enteros).
pub fn rr_points(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    if r <= 0.01 {
        return vec![rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    }
    let n = ((r * 1.2).ceil() as usize).clamp(4, 16);
    let centers = [
        (pos2(rect.right() - r, rect.top() + r), -90.0f32),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), 90.0),
        (pos2(rect.left() + r, rect.top() + r), 180.0),
    ];
    let mut pts = Vec::with_capacity(4 * (n + 1));
    for (c, a0) in centers {
        for i in 0..=n {
            let a = (a0 + 90.0 * i as f32 / n as f32).to_radians();
            pts.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
        }
    }
    pts
}

/// Rectángulo redondeado: relleno y borde interior (como `border` de CSS, pintado sobre el relleno).
pub fn rrect(p: &egui::Painter, rect: Rect, radius: f32, fill: Color32, border: Option<(f32, Color32)>) {
    if fill != Color32::TRANSPARENT {
        p.add(Shape::convex_polygon(rr_points(rect, radius), fill, Stroke::NONE));
    }
    if let Some((w, c)) = border {
        p.add(Shape::closed_line(rr_points(rect.shrink(w / 2.0), radius - w / 2.0), Stroke::new(w, c)));
    }
}

/// Registra como hueco del webview un polígono convexo cualquiera, troceado en filas de 1 px.
pub fn overlay_polygon(overlays: &mut Vec<(Rect, f32)>, pts: &[Pos2]) {
    if pts.len() < 3 {
        return;
    }
    let (mut y0, mut y1) = (f32::INFINITY, f32::NEG_INFINITY);
    for q in pts {
        y0 = y0.min(q.y);
        y1 = y1.max(q.y);
    }
    let mut y = y0.floor();
    while y < y1 {
        let yc = (y + 0.5).clamp(y0, y1);
        let (mut a, mut b) = (f32::INFINITY, f32::NEG_INFINITY);
        for k in 0..pts.len() {
            let (p0, p1) = (pts[k], pts[(k + 1) % pts.len()]);
            if (p0.y - yc) * (p1.y - yc) <= 0.0 && (p0.y - p1.y).abs() > 1e-4 {
                let x = p0.x + (yc - p0.y) / (p1.y - p0.y) * (p1.x - p0.x);
                a = a.min(x);
                b = b.max(x);
            }
        }
        if b > a {
            overlays.push((Rect::from_min_max(pos2(a, y), pos2(b, y + 1.0)), 0.0));
        }
        y += 1.0;
    }
}

/// `cubic-bezier(x1, y1, x2, y2)` de CSS evaluada en `t` (0..1).
pub fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let f = |a: f32, b: f32, u: f32| 3.0 * (1.0 - u) * (1.0 - u) * u * a + 3.0 * (1.0 - u) * u * u * b + u * u * u;
    // Busca u tal que x(u) = t (bisección; x es monótona).
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if f(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    f(y1, y2, (lo + hi) / 2.0)
}

/// Color CSS `rgba(r, g, b, a)`.
pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8)
}

/// Pinta las sombras en `p` (capa de fondo) recortadas a cada caja de `clips` (la botonera).
pub fn paint_shadows(p: &egui::Painter, shadows: &[Shadow], clips: &[Rect]) {
    for clip in clips {
        let pc = p.with_clip_rect(*clip);
        for s in shadows {
            let r = s.rect.translate(s.offset).expand(s.spread);
            if !r.expand(s.blur).intersects(*clip) {
                continue;
            }
            let rad = (s.radius + s.spread).max(0.0);
            pc.add(egui::epaint::RectShape::filled(r, rad, s.color).with_blur_width(s.blur));
        }
    }
}

/// Triángulo de la flecha de un flotante: rombo de `side` px girado 45° con centro en `c`; se ve la mitad de arriba
/// (`up`) o la de abajo. Devuelve (ápice, base izquierda, base derecha).
pub fn arrow_tri(c: Pos2, side: f32, up: bool) -> [Pos2; 3] {
    let h = side * std::f32::consts::FRAC_1_SQRT_2;
    let s = if up { -1.0 } else { 1.0 };
    [pos2(c.x, c.y + s * h), pos2(c.x - h, c.y), pos2(c.x + h, c.y)]
}


/// Copia texto al portapapeles de Windows. (eframe se compila sin su portapapeles, así que `ctx.copy_text` solo
/// alcanza al portapapeles interno de egui.)
pub fn clipboard_set_text(owner: Option<windows::Win32::Foundation::HWND>, text: &str) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(owner).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = match GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            Ok(h) => {
                let p = GlobalLock(h) as *mut u16;
                if p.is_null() {
                    false
                } else {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                    let _ = GlobalUnlock(h);
                    // Si sale bien, la memoria pasa a ser del sistema.
                    SetClipboardData(CF_UNICODETEXT, Some(HANDLE(h.0))).is_ok()
                }
            }
            Err(_) => false,
        };
        let _ = CloseClipboard();
        ok
    }
}

/// Como Chromium con los `<svg>`: la caja de un icono se ajusta a píxeles enteros para que sus trazos salgan nítidos.
pub fn snap(r: Rect) -> Rect {
    Rect::from_min_size(Pos2::new(r.min.x.round(), r.min.y.round()), r.size())
}

/// Bola con degradado diagonal de `a` a `b` (icono por defecto de un contexto sin emoji).
pub fn paint_ball(p: &egui::Painter, r: Rect, a: Color32, b: Color32) {
    let c = r.center();
    let rad = r.width().min(r.height()) / 2.0 * 0.86;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c, a.lerp_to_gamma(b, 0.5));
    let n = 32;
    for k in 0..=n {
        let t = k as f32 / n as f32 * std::f32::consts::TAU;
        let q = c + egui::vec2(t.cos(), t.sin()) * rad;
        let f = ((q.x - (c.x - rad)) + (q.y - (c.y - rad))) / (4.0 * rad);
        mesh.colored_vertex(q, a.lerp_to_gamma(b, f.clamp(0.0, 1.0)));
        if k > 0 {
            mesh.add_triangle(0, k as u32, k as u32 + 1);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod hole_tests {
    use super::*;

    #[test]
    fn declared_overlays_always_open_a_hole() {
        let page = Rect::from_min_max(egui::pos2(250.0, 0.0), egui::pos2(1600.0, 1000.0));
        let full = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1600.0, 1000.0));
        // Egui no informa de la capa: el hueco se abre igual.
        assert_eq!(holes(&[], &[(full, 0.0)], page), vec![(full, 0.0)]);
        // Informa: un solo hueco, con la forma exacta.
        assert_eq!(holes(&[page], &[(full, 0.0)], page), vec![(full, 0.0)]);
        // Fuera de la página: nada que recortar.
        let side = Rect::from_min_max(egui::pos2(0.0, 100.0), egui::pos2(250.0, 200.0));
        assert!(holes(&[], &[(side, 8.0)], page).is_empty());
    }

    #[test]
    fn a_bar_keeps_its_hole_under_a_popup_inside_it() {
        let page = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1500.0, 950.0));
        let bar = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(250.0, 950.0));
        let pop = Rect::from_min_size(egui::pos2(14.0, 138.0), egui::vec2(180.0, 137.0));
        // La barra asomada (Area) y la vista previa del contexto (otra Area dentro): sin declarar la barra, el hueco
        // se quedaba en la vista previa y la barra detrás de la página.
        assert_eq!(holes(&[bar, pop], &[(pop, 9.0)], page), vec![(pop, 9.0)]);
        // Con la barra declarada, las dos.
        let h = holes(&[bar, pop], &[(bar, 0.0), (pop, 9.0)], page);
        assert!(h.contains(&(bar, 0.0)) && h.contains(&(pop, 9.0)) && h.len() == 2);
        // Forma vacía: la zona no abre hueco (la barra empieza a abrirse).
        let none = Rect::from_min_size(bar.min, egui::vec2(0.0, 0.0));
        assert!(holes(&[bar], &[(none, 0.0)], page).is_empty());
    }
}
