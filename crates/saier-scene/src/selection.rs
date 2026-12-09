use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::compositor::composite_roi;
use crate::flood_fill::{compute_flood_fill_mask_rgba, sample_reference_rgba};
use crate::snapshot::DocumentSnapshot;
use crate::tile::{u16_to_f32, TileSource};
use crate::types::{NodeId, RectU32, TileCoord, TileId, TILE_SIZE};

/// Boolean combination mode when updating an existing selection.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectionOp {
    #[default]
    Replace,
    Add,
    Subtract,
}

/// Deterministic document-space pixel selection mask (`0` = unselected, `255` = selected).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionMask {
    width: u32,
    height: u32,
    mask: Vec<u8>,
    bounds: Option<RectU32>,
}

impl SelectionMask {
    /// Creates an empty selection mask matching a document canvas size without allocating pixels.
    #[must_use]
    pub fn new_empty(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            mask: Vec::new(),
            bounds: None,
        }
    }

    fn ensure_mask(&mut self) {
        let len = (self.width as usize).saturating_mul(self.height as usize);
        if self.mask.len() != len {
            self.mask.resize(len, 0);
        }
    }

    /// Creates a full-canvas selection (`Cmd/Ctrl+A`).
    #[must_use]
    pub fn select_all(width: u32, height: u32) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        let bounds = (width > 0 && height > 0).then_some(RectU32::new(0, 0, width, height));
        Self {
            width,
            height,
            mask: vec![255; len],
            bounds,
        }
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bounds.is_none()
    }

    #[must_use]
    pub const fn bounds(&self) -> Option<RectU32> {
        self.bounds
    }

    #[must_use]
    pub fn selected_pixel_count(&self) -> usize {
        self.mask.iter().filter(|&&v| v >= 128).count()
    }

    /// Returns normalized selection coverage `[0.0..=1.0]` at document pixel `(x, y)`.
    #[must_use]
    pub fn alpha_at(&self, x: i32, y: i32) -> f32 {
        if self.mask.is_empty()
            || x < 0
            || y < 0
            || x >= self.width as i32
            || y >= self.height as i32
        {
            return 0.0;
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        f32::from(self.mask[idx]) / 255.0
    }

    #[must_use]
    pub fn is_selected(&self, x: u32, y: u32) -> bool {
        if self.mask.is_empty() || x >= self.width || y >= self.height {
            return false;
        }
        self.mask[(y as usize) * (self.width as usize) + (x as usize)] >= 128
    }

    /// Clears the selection (`Deselect`) and releases large dense storage.
    pub fn clear(&mut self) {
        self.mask = Vec::new();
        self.bounds = None;
    }

    /// Inverts every pixel in the selection mask (`InvertSelection`).
    pub fn invert(&mut self) {
        self.ensure_mask();
        for px in &mut self.mask {
            *px = 255 - *px;
        }
        self.recompute_bounds();
    }

    /// Recomputes tight axis-aligned bounding box of non-zero mask pixels.
    pub fn recompute_bounds(&mut self) {
        if self.mask.is_empty() {
            self.bounds = None;
            return;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let mut min_x = usize::MAX;
        let mut min_y = usize::MAX;
        let mut max_x = 0usize;
        let mut max_y = 0usize;
        let mut any = false;

        for y in 0..h {
            let row = &self.mask[y * w..(y + 1) * w];
            for (x, &v) in row.iter().enumerate() {
                if v > 0 {
                    any = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }

        self.bounds = any.then(|| {
            RectU32::new(
                min_x as u32,
                min_y as u32,
                (max_x - min_x + 1) as u32,
                (max_y - min_y + 1) as u32,
            )
        });
    }

    /// Applies an axis-aligned rectangular selection in document pixel coordinates.
    pub fn apply_rect(&mut self, rect: RectU32, op: SelectionOp) {
        if op == SelectionOp::Subtract && self.mask.is_empty() {
            return;
        }
        self.ensure_mask();
        if op == SelectionOp::Replace {
            self.mask.fill(0);
        }
        let x0 = rect.x.min(self.width);
        let y0 = rect.y.min(self.height);
        let x1 = rect.x.saturating_add(rect.width).min(self.width);
        let y1 = rect.y.saturating_add(rect.height).min(self.height);

        let w = self.width as usize;
        for y in y0..y1 {
            let row_start = (y as usize) * w;
            for x in x0..x1 {
                let idx = row_start + (x as usize);
                self.mask[idx] = match op {
                    SelectionOp::Replace | SelectionOp::Add => 255,
                    SelectionOp::Subtract => 0,
                };
            }
        }
        self.recompute_bounds();
    }

    /// Applies a freehand lasso polygon via deterministic even-odd scanline rasterization.
    pub fn apply_lasso_polygon(&mut self, points: &[[f32; 2]], op: SelectionOp) {
        if op == SelectionOp::Subtract && self.mask.is_empty() {
            return;
        }
        self.ensure_mask();
        if op == SelectionOp::Replace {
            self.mask.fill(0);
        }
        if points.len() < 3 || self.width == 0 || self.height == 0 {
            self.recompute_bounds();
            return;
        }

        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for p in points {
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }

        let y0 = (min_y.floor() as i32).clamp(0, self.height as i32 - 1);
        let y1 = (max_y.ceil() as i32).clamp(0, self.height as i32 - 1);
        let w = self.width as usize;
        let mut xs = Vec::with_capacity(16);

        for py in y0..=y1 {
            let sy = py as f32 + 0.5;
            xs.clear();
            for i in 0..points.len() {
                let a = points[i];
                let b = points[(i + 1) % points.len()];
                if (a[1] <= sy && b[1] > sy) || (b[1] <= sy && a[1] > sy) {
                    let t = (sy - a[1]) / (b[1] - a[1]);
                    xs.push(a[0] + t * (b[0] - a[0]));
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));

            let row_start = (py as usize) * w;
            for pair in xs.as_chunks::<2>().0 {
                let x_start = (pair[0].floor() as i32).clamp(0, self.width as i32);
                let x_end = (pair[1].ceil() as i32).clamp(0, self.width as i32);
                for px in x_start..x_end {
                    let idx = row_start + (px as usize);
                    self.mask[idx] = match op {
                        SelectionOp::Replace | SelectionOp::Add => 255,
                        SelectionOp::Subtract => 0,
                    };
                }
            }
        }
        self.recompute_bounds();
    }

    /// Applies an axis-aligned ellipse centered at `(cx, cy)` with radii `(rx, ry)`.
    pub fn apply_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, op: SelectionOp) {
        if op == SelectionOp::Subtract && self.mask.is_empty() {
            return;
        }
        self.ensure_mask();
        if op == SelectionOp::Replace {
            self.mask.fill(0);
        }
        if rx <= 0.0 || ry <= 0.0 || self.width == 0 || self.height == 0 {
            self.recompute_bounds();
            return;
        }
        let x0 = ((cx - rx).floor() as i32).clamp(0, self.width as i32 - 1);
        let x1 = ((cx + rx).ceil() as i32).clamp(0, self.width as i32 - 1);
        let y0 = ((cy - ry).floor() as i32).clamp(0, self.height as i32 - 1);
        let y1 = ((cy + ry).ceil() as i32).clamp(0, self.height as i32 - 1);
        let w = self.width as usize;
        let inv_rx2 = 1.0 / (rx * rx);
        let inv_ry2 = 1.0 / (ry * ry);

        for py in y0..=y1 {
            let dy = (py as f32 + 0.5) - cy;
            let dy2 = dy * dy * inv_ry2;
            let row = (py as usize) * w;
            for px in x0..=x1 {
                let dx = (px as f32 + 0.5) - cx;
                if dx * dx * inv_rx2 + dy2 <= 1.0 {
                    let idx = row + (px as usize);
                    self.mask[idx] = match op {
                        SelectionOp::Replace | SelectionOp::Add => 255,
                        SelectionOp::Subtract => 0,
                    };
                }
            }
        }
        self.recompute_bounds();
    }

    /// Runs a deterministic 4-connected magic wand region fill starting from `seed`.
    ///
    /// Samples `reference_layers` when non-empty (great for lineart + color separation),
    /// or the full flattened document composite when empty. Returns matched pixel count.
    pub fn apply_magic_wand<T: TileSource + Sync>(
        &mut self,
        snapshot: &DocumentSnapshot,
        pool: &T,
        seed: (u32, u32),
        reference_layers: &[NodeId],
        tolerance: f32,
        op: SelectionOp,
    ) -> usize {
        self.apply_magic_wand_with_options(
            snapshot,
            pool,
            seed,
            reference_layers,
            tolerance,
            0,
            true,
            op,
        )
    }

    /// Magic wand with optional line-gap closing (`close_gap > 0`) and global (`!contiguous`) matching.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_magic_wand_with_options<T: TileSource + Sync>(
        &mut self,
        snapshot: &DocumentSnapshot,
        pool: &T,
        seed: (u32, u32),
        reference_layers: &[NodeId],
        tolerance: f32,
        close_gap: u32,
        contiguous: bool,
        op: SelectionOp,
    ) -> usize {
        if op == SelectionOp::Subtract && self.mask.is_empty() {
            return 0;
        }
        self.ensure_mask();
        if op == SelectionOp::Replace {
            self.mask.fill(0);
        }
        let (sx, sy) = seed;
        if sx >= self.width || sy >= self.height {
            self.recompute_bounds();
            return 0;
        }

        let roi = RectU32::new(0, 0, self.width, self.height);
        let w = self.width as usize;
        let h = self.height as usize;

        let rgba_pixels: Vec<[u8; 4]> = if reference_layers.is_empty() {
            let flat = composite_roi(snapshot, pool, roi);
            flat.as_chunks::<4>().0.to_vec()
        } else {
            sample_reference_rgba(snapshot, pool, reference_layers, roi)
        };

        if rgba_pixels.len() != w * h {
            self.recompute_bounds();
            return 0;
        }

        let seed_idx = (sy as usize) * w + (sx as usize);
        let seed_px = rgba_pixels[seed_idx];
        let tol_u8 = (tolerance.clamp(0.0, 1.0) * 255.0).round() as u8;
        let tol = i32::from(tol_u8);
        let mut matched = 0usize;

        if !contiguous {
            for (idx, &px) in rgba_pixels.iter().enumerate() {
                let diff = (i32::from(px[0]) - i32::from(seed_px[0]))
                    .abs()
                    .max((i32::from(px[1]) - i32::from(seed_px[1])).abs())
                    .max((i32::from(px[2]) - i32::from(seed_px[2])).abs())
                    .max((i32::from(px[3]) - i32::from(seed_px[3])).abs());
                if diff <= tol {
                    matched += 1;
                    self.mask[idx] = match op {
                        SelectionOp::Replace | SelectionOp::Add => 255,
                        SelectionOp::Subtract => 0,
                    };
                }
            }
            self.recompute_bounds();
            return matched;
        }

        if close_gap > 0 {
            let res = compute_flood_fill_mask_rgba(
                &rgba_pixels,
                w,
                h,
                &[(sx as usize, sy as usize)],
                tol_u8,
                close_gap,
                0,
                !reference_layers.is_empty(),
            );
            for (idx, &hit) in res.filled.iter().enumerate() {
                if hit {
                    matched += 1;
                    self.mask[idx] = match op {
                        SelectionOp::Replace | SelectionOp::Add => 255,
                        SelectionOp::Subtract => 0,
                    };
                }
            }
            self.recompute_bounds();
            return matched;
        }

        let mut visited = vec![false; w * h];
        let mut queue = VecDeque::new();
        visited[seed_idx] = true;
        queue.push_back((sx as usize, sy as usize));

        while let Some((x, y)) = queue.pop_front() {
            let idx = y * w + x;
            let px = rgba_pixels[idx];
            let diff = (i32::from(px[0]) - i32::from(seed_px[0]))
                .abs()
                .max((i32::from(px[1]) - i32::from(seed_px[1])).abs())
                .max((i32::from(px[2]) - i32::from(seed_px[2])).abs())
                .max((i32::from(px[3]) - i32::from(seed_px[3])).abs());
            if diff > tol {
                continue;
            }

            matched += 1;
            self.mask[idx] = match op {
                SelectionOp::Replace | SelectionOp::Add => 255,
                SelectionOp::Subtract => 0,
            };

            let neighbors = [
                (x > 0).then(|| (x - 1, y)),
                (x + 1 < w).then(|| (x + 1, y)),
                (y > 0).then(|| (x, y - 1)),
                (y + 1 < h).then(|| (x, y + 1)),
            ];
            for (nx, ny) in neighbors.into_iter().flatten() {
                let nidx = ny * w + nx;
                if !visited[nidx] {
                    visited[nidx] = true;
                    queue.push_back((nx, ny));
                }
            }
        }

        self.recompute_bounds();
        matched
    }

    /// Extracts boundary contour edges in document coordinates for marching-ants rendering.
    ///
    /// Setting `step > 1` downsamples contour scanning for very fast UI updates on large canvases.
    #[must_use]
    pub fn boundary_segments(&self, step: u32) -> Vec<([f32; 2], [f32; 2])> {
        let Some(bounds) = self.bounds else {
            return Vec::new();
        };
        let step = step.max(1);
        let x_start = bounds.x - (bounds.x % step);
        let y_start = bounds.y - (bounds.y % step);
        let x_end = (bounds.x + bounds.width).min(self.width);
        let y_end = (bounds.y + bounds.height).min(self.height);

        let mut segs = Vec::new();
        let w = self.width as usize;

        let sample = |x: u32, y: u32| -> bool {
            if self.mask.is_empty() || x >= self.width || y >= self.height {
                return false;
            }
            self.mask[(y as usize) * w + (x as usize)] >= 128
        };

        let mut y = y_start;
        while y < y_end {
            let mut x = x_start;
            while x < x_end {
                let sx = (x + step / 2).min(self.width - 1);
                let sy = (y + step / 2).min(self.height - 1);
                if sample(sx, sy) {
                    let x0 = x as f32;
                    let y0 = y as f32;
                    let x1 = (x + step).min(self.width) as f32;
                    let y1 = (y + step).min(self.height) as f32;

                    if y < step || !sample(sx, sy.saturating_sub(step)) {
                        segs.push(([x0, y0], [x1, y0]));
                    }
                    if y + step >= self.height || !sample(sx, (sy + step).min(self.height)) {
                        segs.push(([x0, y1], [x1, y1]));
                    }
                    if x < step || !sample(sx.saturating_sub(step), sy) {
                        segs.push(([x0, y0], [x0, y1]));
                    }
                    if x + step >= self.width || !sample((sx + step).min(self.width), sy) {
                        segs.push(([x1, y0], [x1, y1]));
                    }
                }
                x += step;
            }
            y += step;
        }
        segs
    }

    /// Expands the selection mask outward by `radius_px` pixels using circular dilation.
    pub fn expand(&mut self, radius_px: u32) {
        if radius_px == 0 || self.is_empty() || self.width == 0 || self.height == 0 {
            return;
        }
        let w = self.width as i32;
        let h = self.height as i32;
        let r = radius_px as i32;
        let r2 = r * r;
        let src = self.mask.clone();
        for y in 0..h {
            let y0 = (y - r).max(0);
            let y1 = (y + r).min(h - 1);
            for x in 0..w {
                let idx = (y as usize) * (w as usize) + (x as usize);
                if src[idx] == 255 {
                    continue;
                }
                let x0 = (x - r).max(0);
                let x1 = (x + r).min(w - 1);
                let mut best = src[idx];
                'outer: for sy in y0..=y1 {
                    let dy = sy - y;
                    let dy2 = dy * dy;
                    let row = (sy as usize) * (w as usize);
                    for sx in x0..=x1 {
                        let dx = sx - x;
                        if dx * dx + dy2 <= r2 {
                            let v = src[row + (sx as usize)];
                            if v > best {
                                best = v;
                                if best == 255 {
                                    break 'outer;
                                }
                            }
                        }
                    }
                }
                self.mask[idx] = best;
            }
        }
        self.recompute_bounds();
    }

    /// Contracts the selection mask inward by `radius_px` pixels using circular erosion.
    pub fn contract(&mut self, radius_px: u32) {
        if radius_px == 0 || self.is_empty() || self.width == 0 || self.height == 0 {
            return;
        }
        let w = self.width as i32;
        let h = self.height as i32;
        let r = radius_px as i32;
        let r2 = r * r;
        let src = self.mask.clone();
        for y in 0..h {
            let y0 = (y - r).max(0);
            let y1 = (y + r).min(h - 1);
            for x in 0..w {
                let idx = (y as usize) * (w as usize) + (x as usize);
                if src[idx] == 0 {
                    continue;
                }
                let x0 = (x - r).max(0);
                let x1 = (x + r).min(w - 1);
                let mut best = src[idx];
                'outer: for sy in y0..=y1 {
                    let dy = sy - y;
                    let dy2 = dy * dy;
                    let row = (sy as usize) * (w as usize);
                    for sx in x0..=x1 {
                        let dx = sx - x;
                        if dx * dx + dy2 <= r2 {
                            let v = src[row + (sx as usize)];
                            if v < best {
                                best = v;
                                if best == 0 {
                                    break 'outer;
                                }
                            }
                        }
                    }
                }
                self.mask[idx] = best;
            }
        }
        self.recompute_bounds();
    }

    /// Feathers the selection edge smoothly using a separable box-blur pass of `radius_px`.
    pub fn feather(&mut self, radius_px: u32) {
        if radius_px == 0 || self.is_empty() || self.width == 0 || self.height == 0 {
            return;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let r = radius_px as isize;
        let mut horiz = vec![0u8; w * h];
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let mut sum = 0u32;
                let mut cnt = 0u32;
                let x0 = (x as isize - r).max(0) as usize;
                let x1 = (x as isize + r).min(w as isize - 1) as usize;
                for sx in x0..=x1 {
                    sum += u32::from(self.mask[row + sx]);
                    cnt += 1;
                }
                horiz[row + x] = (sum / cnt.max(1)) as u8;
            }
        }
        for y in 0..h {
            let y0 = (y as isize - r).max(0) as usize;
            let y1 = (y as isize + r).min(h as isize - 1) as usize;
            for x in 0..w {
                let mut sum = 0u32;
                let mut cnt = 0u32;
                for sy in y0..=y1 {
                    sum += u32::from(horiz[sy * w + x]);
                    cnt += 1;
                }
                self.mask[y * w + x] = (sum / cnt.max(1)) as u8;
            }
        }
        self.recompute_bounds();
    }

    /// Paints or erases a circular brush disk directly into the selection mask (`SelectionPen` / `SelectionEraser`).
    pub fn paint_disk(&mut self, cx: f32, cy: f32, radius: f32, hardness: f32, erase: bool) {
        if self.width == 0 || self.height == 0 || radius <= 0.0 {
            return;
        }
        if erase && self.mask.is_empty() {
            return;
        }
        self.ensure_mask();
        let r = radius.max(0.5);
        let pad = r.ceil() as i32 + 1;
        let x0 = (cx.floor() as i32 - pad).clamp(0, self.width as i32 - 1);
        let y0 = (cy.floor() as i32 - pad).clamp(0, self.height as i32 - 1);
        let x1 = (cx.ceil() as i32 + pad).clamp(0, self.width as i32 - 1);
        let y1 = (cy.ceil() as i32 + pad).clamp(0, self.height as i32 - 1);
        let inner = hardness.clamp(0.0, 0.99);
        let inv_edge = 1.0 / (1.0 - inner).max(0.01);
        let w = self.width as usize;

        for py in y0..=y1 {
            let dy = (py as f32 + 0.5) - cy;
            let row = (py as usize) * w;
            for px in x0..=x1 {
                let dx = (px as f32 + 0.5) - cx;
                let norm = dx.hypot(dy) / r;
                if norm > 1.0 {
                    continue;
                }
                let cov = if norm <= inner {
                    1.0
                } else {
                    let t = ((norm - inner) * inv_edge).clamp(0.0, 1.0);
                    1.0 - t * t * (3.0 - 2.0 * t)
                };
                let val = (cov * 255.0).round() as u8;
                let idx = row + (px as usize);
                if erase {
                    self.mask[idx] = self.mask[idx].saturating_sub(val);
                } else {
                    self.mask[idx] = self.mask[idx].max(val);
                }
            }
        }
        self.recompute_bounds();
    }

    /// Creates a selection mask from the alpha channel of `tiles` (SAI2 "Create Selection from Layer").
    #[must_use]
    pub fn from_layer_alpha<T: TileSource>(
        tiles: &BTreeMap<TileCoord, TileId>,
        pool: &T,
        width: u32,
        height: u32,
    ) -> Self {
        let mut sel = Self::new_empty(width, height);
        if tiles.is_empty() || width == 0 || height == 0 {
            return sel;
        }
        let w = width as usize;
        for (&coord, &tid) in tiles {
            let Some(tile) = pool.get_tile(tid) else {
                continue;
            };
            sel.ensure_mask();
            let (ox, oy) = coord.pixel_origin();
            for ly in 0..TILE_SIZE {
                let dy = oy + ly as i32;
                if dy < 0 || dy >= height as i32 {
                    continue;
                }
                let row = (dy as usize) * w;
                for lx in 0..TILE_SIZE {
                    let dx = ox + lx as i32;
                    if dx < 0 || dx >= width as i32 {
                        continue;
                    }
                    let a = u16_to_f32(tile.get_pixel(lx, ly)[3]);
                    if a > 1e-4 {
                        sel.mask[row + (dx as usize)] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        sel.recompute_bounds();
        sel
    }
}
