//! Formas con `filter: blur()` de CSS pintadas como malla (sin texturas ni pasadas extra): el alfa es el producto de
//! perfiles gaussianos en x e y, exacto para un rectángulo desenfocado (el radio de esquina queda absorbido por el
//! desenfoque cuando es del mismo orden).
use egui::{pos2, Color32, Mesh, Rect, Shape};

/// Φ, función de distribución de la normal (aprox. de Abramowitz-Stegun, error < 1e-4).
fn phi(z: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.231_641_9 * z.abs());
    let d = 0.398_942_3 * (-z * z / 2.0).exp();
    let p = d * t * (0.319_381_5 + t * (-0.356_563_8 + t * (1.781_478 + t * (-1.821_256 + t * 1.330_274))));
    if z >= 0.0 { 1.0 - p } else { p }
}

/// Degradado horizontal `linear-gradient(to right, color, transparent)` en `rect`, desenfocado con σ = `blur` px.
pub fn blurred_hgradient(rect: Rect, color: Color32, blur: f32) -> Shape {
    let s = blur.max(0.01);
    let mut xs: Vec<f32> = Vec::new();
    for k in -4..=4 {
        xs.push(rect.left() + k as f32 * s * 0.5);
    }
    for k in 1..=16 {
        xs.push(rect.left() + 2.0 * s + (rect.width() - 2.0 * s) * k as f32 / 16.0);
    }
    xs.push(rect.right() + 2.0 * s);
    let mut ys: Vec<f32> = Vec::new();
    for k in -4..=4 {
        ys.push(rect.top() + k as f32 * s * 0.5);
    }
    for k in -4..=4 {
        ys.push(rect.bottom() + k as f32 * s * 0.5);
    }
    ys.sort_by(|a, b| a.total_cmp(b));
    ys.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    // Alfa del degradado lineal desenfocado en x: convolución de (1 − t) en [izq, der] con la gaussiana.
    let gx = |x: f32| {
        let t = ((x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        let edge = phi((x - rect.left()) / s) * phi((rect.right() - x) / s);
        (1.0 - t) * edge
    };
    let gy = |y: f32| phi((y - rect.top()) / s) * phi((rect.bottom() - y) / s);
    let [r, g, b, _] = color.to_array();
    let mut mesh = Mesh::default();
    let cols = xs.len() as u32;
    for &y in &ys {
        for &x in &xs {
            let a = (gx(x) * gy(y) * 255.0).round().clamp(0.0, 255.0) as u8;
            mesh.colored_vertex(pos2(x, y), Color32::from_rgba_unmultiplied(r, g, b, a));
        }
    }
    for j in 0..ys.len() as u32 - 1 {
        for i in 0..cols - 1 {
            let k = j * cols + i;
            mesh.add_triangle(k, k + 1, k + cols);
            mesh.add_triangle(k + 1, k + cols, k + cols + 1);
        }
    }
    Shape::mesh(mesh)
}

/// Trama de puntos del pie de la barra lateral (`dotnoise-light-grey`, máscara de transparente a opaca en la mitad
/// superior). El CSS pide `mix-blend-mode: color-dodge`, pero `.sidebar-meta` es un grupo aislado (z-index) sin fondo:
/// no hay nada con lo que mezclar y se ve como transparencia normal (medido en las capturas 01, 11a, 12a y 12c).
pub fn dot_noise(p: &egui::Painter, rect: egui::Rect) {
    let ctx = p.ctx();
    let id = egui::Id::unique("dotnoise");
    let tex = match ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        Some(t) => t,
        None => {
            let Ok(img) = image::load_from_memory(include_bytes!("../../assets/dotnoise-light-grey.png")) else { return };
            let img = img.to_rgba8();
            let opts = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::LINEAR };
            let t = ctx.load_texture("dotnoise", egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()), opts);
            ctx.data_mut(|d| d.insert_temp(id, t.clone()));
            t
        }
    };
    let size = tex.size_vec2();
    let mut mesh = egui::Mesh::with_texture(tex.id());
    for (k, (t, m)) in [(0.0, 0.0), (0.5, 1.0), (1.0, 1.0)].into_iter().enumerate() {
        let y = rect.top() + rect.height() * t;
        let v = (y - rect.center().y) / size.y + 0.5;
        let c = egui::Color32::WHITE.gamma_multiply(m);
        for x in [rect.left(), rect.right()] {
            let u = (x - rect.center().x) / size.x + 0.5;
            mesh.vertices.push(egui::epaint::Vertex { pos: egui::pos2(x, y), uv: egui::pos2(u, v), color: c });
        }
        if k > 0 {
            let i = k as u32 * 2;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phi_is_a_cdf() {
        assert!((phi(0.0) - 0.5).abs() < 1e-3);
        assert!(phi(3.0) > 0.998 && phi(-3.0) < 0.002);
    }
}
