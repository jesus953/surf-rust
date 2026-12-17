//! Formas de Surf: el «squircle» del worklet Houdini (esquinas con Bézier cúbica).
use egui::{pos2, Color32, Pos2, Rect, Shape, Stroke};

/// Contorno de un squircle. Cada esquina: de (r,0) a (0,r) con controles en (r/s,0) y (0,r/s), s = smooth·10.
pub fn squircle_points(rect: Rect, radius: f32, smooth: f32) -> Vec<Pos2> {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0).max(0.0);
    let s = if smooth <= 0.0 { 1.0 } else { smooth * 10.0 };
    let k = r / s;
    let (l, t, rt, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    // (inicio, control 1, control 2, fin) de cada esquina, en sentido horario empezando arriba-derecha.
    let corners = [
        (pos2(rt - r, t), pos2(rt - k, t), pos2(rt, t + k), pos2(rt, t + r)),
        (pos2(rt, b - r), pos2(rt, b - k), pos2(rt - k, b), pos2(rt - r, b)),
        (pos2(l + r, b), pos2(l + k, b), pos2(l, b - k), pos2(l, b - r)),
        (pos2(l, t + r), pos2(l, t + k), pos2(l + k, t), pos2(l + r, t)),
    ];
    let n = 10;
    let mut pts = Vec::with_capacity(4 * (n + 1));
    for (p0, p1, p2, p3) in corners {
        for i in 0..=n {
            let u = i as f32 / n as f32;
            let v = 1.0 - u;
            let (a, bq, c, d) = (v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u);
            pts.push(pos2(a * p0.x + bq * p1.x + c * p2.x + d * p3.x, a * p0.y + bq * p1.y + c * p2.y + d * p3.y));
        }
    }
    pts
}

pub fn squircle(p: &egui::Painter, rect: Rect, radius: f32, smooth: f32, fill: Color32, edge: Option<(f32, Color32)>) {
    let pts = squircle_points(rect, radius, smooth);
    if fill != Color32::TRANSPARENT {
        p.add(Shape::convex_polygon(pts.clone(), fill, Stroke::NONE));
    }
    if let Some((w, c)) = edge {
        // Filo interior: el mismo contorno encogido medio grosor.
        let inner = squircle_points(rect.shrink(w / 2.0), radius - w / 2.0, smooth);
        p.add(Shape::closed_line(inner, Stroke::new(w, c)));
    }
}

/// Rectángulo redondeado con degradado vertical. `stops` = (posición 0..1, color), en orden.
pub fn vgradient_rounded(p: &egui::Painter, rect: Rect, radius: f32, stops: &[(f32, Color32)]) {
    let color_at = |t: f32| {
        let mut prev = stops[0];
        for &(pos, c) in stops {
            if t <= pos {
                let k = if pos > prev.0 { (t - prev.0) / (pos - prev.0) } else { 0.0 };
                return prev.1.lerp_to_gamma(c, k);
            }
            prev = (pos, c);
        }
        prev.1
    };
    // Contorno por filas: en las esquinas la fila se estrecha según el arco.
    let inset = |y: f32| {
        let d = if y < rect.top() + radius { rect.top() + radius - y } else if y > rect.bottom() - radius { y - (rect.bottom() - radius) } else { 0.0 };
        radius - (radius * radius - d * d).max(0.0).sqrt()
    };
    let mut ys: Vec<f32> = Vec::new();
    let n = radius.ceil() as usize;
    for i in 0..=n {
        ys.push(rect.top() + i as f32);
    }
    for &(pos, _) in stops {
        ys.push(rect.top() + rect.height() * pos);
    }
    for i in 0..=n {
        ys.push(rect.bottom() - i as f32);
    }
    ys.retain(|y| *y >= rect.top() && *y <= rect.bottom());
    ys.sort_by(|a, b| a.total_cmp(b));
    ys.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    let mut mesh = egui::Mesh::default();
    for (k, y) in ys.iter().enumerate() {
        let c = color_at((y - rect.top()) / rect.height());
        let ins = inset(*y);
        mesh.colored_vertex(pos2(rect.left() + ins, *y), c);
        mesh.colored_vertex(pos2(rect.right() - ins, *y), c);
        if k > 0 {
            let i = (k * 2) as u32;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    p.add(Shape::mesh(mesh));
}
