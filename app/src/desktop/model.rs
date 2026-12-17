//! Rejilla del escritorio (`#homescreen`, CSS grid de Surf) y utilidades sobre las tarjetas de `surf_store`.
use egui::{pos2, vec2, Pos2, Rect};
use surf_store::DesktopItem;

/// `Desktop.CELL_SIZE` y `Desktop.CELL_GAP` de Surf.
pub const CELL: f32 = 50.0;
pub const GAP: f32 = 10.0;
pub const STEP: f32 = CELL + GAP;

/// Columna y fila de inicio (base 0) tal como las coloca la rejilla: `--cell-x: clamp(x, 1, ∞)`.
pub fn col(it: &DesktopItem) -> i32 {
    (it.x.max(1) - 1).min(i32::MAX as i64) as i32
}
pub fn row(it: &DesktopItem) -> i32 {
    (it.y.max(1) - 1).min(i32::MAX as i64) as i32
}
pub fn span_w(it: &DesktopItem) -> i32 {
    it.width.clamp(1, 1000) as i32
}
pub fn span_h(it: &DesktopItem) -> i32 {
    it.height.clamp(1, 1000) as i32
}

/// `z-index` de la tarjeta: `floor(z / 1000)` (z es `Date.now()` del último toque).
pub fn z_index(it: &DesktopItem) -> i64 {
    it.z.div_euclid(1000)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// La rejilla CSS de `#homescreen`: `grid-template-columns: repeat(auto-fill, 50px)`, filas de 50 px, hueco 10 px.
/// Las columnas que caben son explícitas (50 px); las tarjetas que se salen por la derecha crean columnas implícitas
/// (`auto`) que se reparten el hueco sobrante, así que esas tarjetas quedan estrechas (como en el volcado 05a/14a:
/// 37 columnas + 5 implícitas de 1,6 px en 2268 px).
#[derive(Clone, Debug)]
pub struct Grid {
    /// Caja de `#homescreen` (ventana menos el relleno).
    pub rect: Rect,
    /// Columnas explícitas.
    pub cols: i32,
    #[allow(dead_code)]
    pub extra_cols: i32,
    pub extra_w: f32,
}

impl Grid {
    pub fn new(rect: Rect, items: &[DesktopItem]) -> Self {
        let cols = (((rect.width() + GAP) / STEP).floor() as i32).max(1);
        let max_col = items.iter().map(|i| col(i) + span_w(i)).max().unwrap_or(0);
        let extra_cols = (max_col - cols).max(0);
        let used = cols as f32 * CELL + (cols - 1) as f32 * GAP;
        let extra_w = if extra_cols > 0 { ((rect.width() - used - extra_cols as f32 * GAP) / extra_cols as f32).max(0.0) } else { 0.0 };
        Self { rect, cols, extra_cols, extra_w }
    }

    /// Filas que caben enteras.
    pub fn rows(&self) -> i32 {
        (((self.rect.height() + GAP) / STEP).floor() as i32).max(1)
    }

    fn col_left(&self, c: i32) -> f32 {
        if c <= self.cols {
            self.rect.left() + c as f32 * STEP
        } else {
            self.rect.left() + self.cols as f32 * STEP + (c - self.cols) as f32 * (self.extra_w + GAP)
        }
    }

    fn col_width(&self, c: i32) -> f32 {
        if c < self.cols {
            CELL
        } else {
            self.extra_w
        }
    }

    pub fn item_rect(&self, it: &DesktopItem) -> Rect {
        self.cells_rect(col(it), row(it), span_w(it), span_h(it))
    }

    /// Caja de `w`×`h` celdas desde la columna `c` y la fila `r` (base 0), con las columnas implícitas.
    pub fn cells_rect(&self, c: i32, r: i32, w: i32, h: i32) -> Rect {
        let last = c + w - 1;
        let left = self.col_left(c);
        let right = self.col_left(last) + self.col_width(last);
        let top = self.rect.top() + r as f32 * STEP;
        let bottom = top + h as f32 * CELL + (h - 1) as f32 * GAP;
        Rect::from_min_max(pos2(left, top), pos2(right.max(left), bottom))
    }

    /// Caja ideal (sin columnas implícitas): la de la vista previa al soltar, que Surf coloca con `transform`.
    pub fn ideal_rect(&self, c: i32, r: i32, w: i32, h: i32) -> Rect {
        let min = pos2(self.rect.left() + c as f32 * STEP, self.rect.top() + r as f32 * STEP);
        Rect::from_min_size(min, vec2(w as f32 * CELL + (w - 1) as f32 * GAP, h as f32 * CELL + (h - 1) as f32 * GAP))
    }

    /// `Desktop.cellAtXY`: celda en base 1 (la que usan `x`/`y` de las tarjetas) bajo un punto de la ventana.
    pub fn cell_at(&self, p: Pos2) -> (i64, i64) {
        (((p.x - self.rect.left()) / STEP).floor() as i64 + 1, ((p.y - self.rect.top()) / STEP).floor() as i64 + 1)
    }

    /// Celda (base 0) más cercana a la esquina superior izquierda `p`, limitada para que `w`×`h` quepa en la rejilla.
    pub fn snap(&self, p: Pos2, w: i32, h: i32) -> (i32, i32) {
        let c = ((p.x - self.rect.left()) / STEP).round() as i32;
        let r = ((p.y - self.rect.top()) / STEP).round() as i32;
        let max_c = (self.cols - w).max(0);
        let max_r = (self.rows() - h).max(0);
        (c.clamp(0, max_c), r.clamp(0, max_r))
    }
}

/// Tarjetas que toca el rectángulo de selección.
pub fn band_hits(rects: &[(String, Rect)], band: Rect) -> Vec<String> {
    rects.iter().filter(|(_, r)| r.intersects(band)).map(|(id, _)| id.clone()).collect()
}

/// Desplazamiento (columnas, filas) que se aplica a un grupo arrastrado: el de la tarjeta agarrada (`from` → `to`),
/// recortado para que ninguna tarjeta del grupo se salga de la rejilla (así el grupo conserva su forma).
pub fn group_delta(from: (i32, i32), to: (i32, i32), span: (i32, i32), group: &[(String, i32, i32, i32, i32)], cols: i32, rows: i32) -> (i32, i32) {
    let (mut dc, mut dr) = (to.0 - from.0, to.1 - from.1);
    if group.is_empty() {
        return (dc, dr);
    }
    let all = std::iter::once((from.0, from.1, span.0, span.1)).chain(group.iter().map(|g| (g.1, g.2, g.3, g.4)));
    let (mut min_c, mut min_r, mut max_c, mut max_r) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for (c, r, w, h) in all {
        min_c = min_c.min(c);
        min_r = min_r.min(r);
        max_c = max_c.max(c + w);
        max_r = max_r.max(r + h);
    }
    dc = dc.clamp(-min_c, (cols - max_c).max(-min_c).max(0));
    dr = dr.clamp(-min_r, (rows - max_r).max(-min_r).max(0));
    (dc, dr)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(x: i64, y: i64, w: i64, h: i64) -> DesktopItem {
        DesktopItem { id: String::new(), visible: false, x, y, width: w, height: h, z: 0, item_type: "resource".into(), resource_id: None, space_id: None, extra: Default::default() }
    }

    /// Cajas del volcado `14a-desktop.json` (ventana 2560×1438, relleno 45.5/21/21/271).
    #[test]
    fn grid_matches_dump() {
        let rect = Rect::from_min_size(pos2(271.0, 45.5), vec2(2268.0, 1371.5));
        let items = vec![item(4, 14, 3, 5), item(1, 21, 3, 3), item(41, 5, 2, 2), item(36, 8, 7, 5), item(38, 1, 5, 4), item(34, 16, 6, 6), item(39, 12, 4, 6), item(38, 5, 3, 3), item(41, 7, 2, 1), item(40, 18, 3, 5), item(0, 16, 3, 5), item(34, 13, 5, 3)];
        let g = Grid::new(rect, &items);
        assert_eq!((g.cols, g.extra_cols), (37, 5));
        let want: [[f32; 4]; 12] = [
            [451.0, 825.5, 170.0, 290.0],
            [271.0, 1245.5, 170.0, 170.0],
            [2525.8, 285.5, 13.2, 110.0],
            [2371.0, 465.5, 168.0, 290.0],
            [2491.0, 45.5, 48.0, 230.0],
            [2251.0, 945.5, 253.2, 350.0],
            [2502.6, 705.5, 36.4, 350.0],
            [2491.0, 285.5, 24.8, 170.0],
            [2525.8, 405.5, 13.2, 50.0],
            [2514.2, 1065.5, 24.8, 290.0],
            [271.0, 945.5, 170.0, 290.0],
            [2251.0, 765.5, 241.6, 170.0],
        ];
        for (it, w) in items.iter().zip(want) {
            let r = g.item_rect(it);
            for (a, b) in [r.left(), r.top(), r.width(), r.height()].into_iter().zip(w) {
                assert!((a - b).abs() < 0.06, "tarjeta ({}, {}): {:?} != {:?}", it.x, it.y, r, w);
            }
        }
    }

    /// Redimensionar como Surf: `cellAtXY(clientX − 25, clientY − 25)` y `width = x' − x + 1`.
    #[test]
    fn resize_cells() {
        let rect = Rect::from_min_size(pos2(271.0, 45.5), vec2(2268.0, 1371.5));
        let g = Grid::new(rect, &[]);
        // Tarjeta en x=8 (col 7, 691 px) de 3 celdas; ratón en el borde derecho de la 4.ª celda (691+230=921).
        let (cx, _) = g.cell_at(pos2(921.0 - CELL / 2.0, 500.0));
        assert_eq!(cx - 8 + 1, 4);
    }

    #[test]
    fn band_selects_what_it_touches() {
        let rects = vec![("a".to_string(), Rect::from_min_size(pos2(0.0, 0.0), vec2(50.0, 50.0))), ("b".to_string(), Rect::from_min_size(pos2(100.0, 0.0), vec2(50.0, 50.0))), ("c".to_string(), Rect::from_min_size(pos2(0.0, 200.0), vec2(50.0, 50.0)))];
        assert_eq!(band_hits(&rects, Rect::from_two_pos(pos2(40.0, 40.0), pos2(110.0, 60.0))), vec!["a".to_string(), "b".to_string()]);
        assert!(band_hits(&rects, Rect::from_two_pos(pos2(60.0, 60.0), pos2(90.0, 190.0))).is_empty());
    }

    #[test]
    fn group_moves_together_and_stays_inside() {
        let g = vec![("b".to_string(), 5, 0, 3, 3)];
        // Libre: el desplazamiento de la agarrada.
        assert_eq!(group_delta((0, 0), (2, 1), (3, 3), &g, 37, 22), (2, 1));
        // Hacia la izquierda más allá del borde: se recorta para que la agarrada (columna 0) no salga.
        assert_eq!(group_delta((1, 2), (0, 0), (3, 3), &[("b".to_string(), 0, 2, 3, 3)], 37, 22), (0, -2));
        // Hacia la derecha: la de más a la derecha (5+3) limita en 37 columnas.
        assert_eq!(group_delta((0, 0), (40, 0), (3, 3), &g, 37, 22), (29, 0));
        // Sola: sin recorte extra (ya lo hace `snap`).
        assert_eq!(group_delta((4, 4), (1, 9), (3, 3), &[], 37, 22), (-3, 5));
    }
}
