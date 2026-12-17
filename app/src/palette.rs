//! Paleta dominante de una imagen: port exacto del `color-thief` de Surf (MMCQ, `shared.js`). La crate `color-thief`
//! reparte los cortes de otra forma y el último color (el que usa el modo oscuro) salía distinto.

const N: usize = 32;

fn idx(r: usize, g: usize, b: usize) -> usize {
    (r << 10) + (g << 5) + b
}

#[derive(Clone, Copy)]
struct VBox {
    /// (mínimo, máximo) de cada canal, en cubos de 8 niveles.
    ch: [(usize, usize); 3],
    count: u64,
}

impl VBox {
    fn new(ch: [(usize, usize); 3], h: &[u64]) -> Self {
        let mut b = Self { ch, count: 0 };
        b.count = b.cells().map(|(r, g, bl)| h[idx(r, g, bl)]).sum();
        b
    }
    fn cells(&self) -> impl Iterator<Item = (usize, usize, usize)> + use<> {
        let [r, g, b] = self.ch;
        (r.0..=r.1).flat_map(move |x| (g.0..=g.1).flat_map(move |y| (b.0..=b.1).map(move |z| (x, y, z))))
    }
    fn side(&self, c: usize) -> i64 {
        self.ch[c].1 as i64 - self.ch[c].0 as i64 + 1
    }
    fn volume(&self) -> i64 {
        self.side(0) * self.side(1) * self.side(2)
    }
    fn product(&self) -> i128 {
        self.count as i128 * self.volume() as i128
    }
    fn avg(&self, h: &[u64]) -> [u8; 3] {
        if self.ch.iter().all(|c| c.0 == c.1) {
            return [0, 1, 2].map(|i| (self.ch[i].0 << 3) as u8);
        }
        let (mut n, mut sum) = (0u64, [0f64; 3]);
        for (r, g, b) in self.cells() {
            let f = h[idx(r, g, b)];
            n += f;
            for (s, v) in sum.iter_mut().zip([r, g, b]) {
                *s += f as f64 * (v as f64 + 0.5) * 8.0;
            }
        }
        if n > 0 {
            sum.map(|s| (s / n as f64) as u8)
        } else {
            [0, 1, 2].map(|i| (8 * (self.ch[i].0 + self.ch[i].1 + 1) / 2).min(255) as u8)
        }
    }
}

/// Corte por la mediana del canal más largo. Segundo valor `None` = no se pudo partir.
fn cut(h: &[u64], v: &VBox) -> (Option<VBox>, Option<VBox>) {
    if v.count == 1 {
        return (Some(*v), None);
    }
    let longest = v.side(0).max(v.side(1)).max(v.side(2));
    let c = (0..3).find(|c| v.side(*c) == longest).unwrap_or(0);
    let (lo, hi) = v.ch[c];
    let mut per = [0u64; N];
    for cell in v.cells() {
        per[[cell.0, cell.1, cell.2][c]] += h[idx(cell.0, cell.1, cell.2)];
    }
    let mut acc = [0u64; N];
    let mut total = 0;
    for i in lo..=hi {
        total += per[i];
        acc[i] = total;
    }
    for i in lo..=hi {
        if acc[i] as f64 > total as f64 / 2.0 {
            let (left, right) = ((i - lo) as f64, (hi - i) as f64);
            let mut d = if left <= right { (hi as i64 - 1).min((i as f64 + right / 2.0) as i64) } else { (lo as i64).max((i as f64 - 1.0 - left / 2.0) as i64) }.max(0) as usize;
            while d < hi && acc[d] == 0 {
                d += 1;
            }
            while total - acc[d] == 0 && d > lo && acc[d - 1] > 0 {
                d -= 1;
            }
            if d >= hi {
                return (Some(*v), None);
            }
            let (mut a, mut b) = (v.ch, v.ch);
            a[c].1 = d;
            b[c].0 = d + 1;
            return (Some(VBox::new(a, h)), Some(VBox::new(b, h)));
        }
    }
    (None, None)
}

fn iterate(q: &mut Vec<VBox>, h: &[u64], target: f64, by: fn(&VBox) -> i128) {
    let (mut size, mut tries) = (q.len(), 0);
    while tries < 1000 {
        if size as f64 >= target {
            return;
        }
        tries += 1;
        q.sort_by_key(by);
        let Some(v) = q.pop() else { return };
        if v.count == 0 {
            q.push(v);
            tries += 1;
            continue;
        }
        let (Some(a), b) = cut(h, &v) else { return };
        q.push(a);
        if let Some(b) = b {
            q.push(b);
            size += 1;
        }
    }
}

/// `getPalette(img, n, step)`: de mayor a menor (píxeles × volumen).
pub fn palette(rgba: &[u8], n: usize, step: usize) -> Vec<[u8; 3]> {
    let mut h = vec![0u64; N * N * N];
    let mut ch = [(N - 1, 0usize); 3];
    for p in rgba.chunks_exact(4).step_by(step.max(1)) {
        if p[3] < 125 || (p[0] > 250 && p[1] > 250 && p[2] > 250) {
            continue;
        }
        let q = [p[0], p[1], p[2]].map(|v| (v >> 3) as usize);
        h[idx(q[0], q[1], q[2])] += 1;
        for (c, v) in ch.iter_mut().zip(q) {
            *c = (c.0.min(v), c.1.max(v));
        }
    }
    if ch[0].0 > ch[0].1 {
        return Vec::new();
    }
    let mut q = vec![VBox::new(ch, &h)];
    iterate(&mut q, &h, 0.75 * n as f64, |v| v.count as i128);
    iterate(&mut q, &h, n as f64, VBox::product);
    q.sort_by_key(VBox::product);
    q.iter().rev().map(|v| v.avg(&h)).collect()
}

/// Lo que Surf guarda como `colorPalette` de un fondo (`setBackgroundImage`): 5 colores, del más claro al más oscuro.
/// El modo claro usa el primero y el oscuro el último.
pub fn of_background(rgba: &[u8]) -> Vec<[u8; 3]> {
    let mut p = palette(rgba, 5, 5);
    let bright = |c: &[u8; 3]| 0.299 * c[0] as f64 + 0.587 * c[1] as f64 + 0.114 * c[2] as f64;
    p.sort_by(|a, b| bright(b).total_cmp(&bright(a)));
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dos_colores() {
        let mut px = Vec::new();
        for i in 0..1000 {
            px.extend_from_slice(if i % 4 == 0 { &[20, 30, 10, 255] } else { &[200, 210, 240, 255] });
        }
        let p = palette(&px, 5, 1);
        assert!(p.iter().any(|c| c[0] > 190) && p.iter().any(|c| c[0] < 30), "{p:?}");
        assert!(palette(&[255; 400], 5, 5).is_empty());
    }

    #[test]
    fn fondo_de_claro_a_oscuro() {
        let mut px = Vec::new();
        for i in 0..3000 {
            px.extend_from_slice(match i % 6 {
                0 | 1 => &[36, 43, 21, 255],
                2 => &[136, 137, 148, 255],
                _ => &[211, 220, 242, 255],
            });
        }
        let p = of_background(&px);
        let (light, dark) = (crate::colors::scheme_from_palette(&p, false), crate::colors::scheme_from_palette(&p, true));
        assert!(light.l > 80.0 && dark.l < 20.0, "{p:?}");
        assert!((60.0..100.0).contains(&dark.h), "oliva, no azul: {}", dark.h);
    }

    /// `SURF_WALL=<imagen>`: enseña la paleta del fondo (para compararla con la que guardó Surf).
    #[test]
    #[ignore]
    fn imprime() {
        let img = crate::wallpaper::open_srgb(&std::fs::read(std::env::var("SURF_WALL").unwrap()).unwrap()).unwrap();
        println!("{:?}", of_background(&img.to_rgba8()));
    }
}
