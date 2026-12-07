/// Width in pixels of the SAI2 interactive Scratchpad mixing area.
pub const SCRATCHPAD_W: u32 = 192;
/// Height in pixels of the SAI2 interactive Scratchpad mixing area.
pub const SCRATCHPAD_H: u32 = 128;

/// Interactive SAI2 color-mixing Scratchpad surface (`192x128` RGBA8).
#[derive(Clone, Debug)]
pub struct ScratchpadState {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    revision: u64,
}

impl Default for ScratchpadState {
    fn default() -> Self {
        Self::new()
    }
}

impl ScratchpadState {
    #[must_use]
    pub fn new() -> Self {
        let len = (SCRATCHPAD_W as usize) * (SCRATCHPAD_H as usize) * 4;
        Self {
            width: SCRATCHPAD_W,
            height: SCRATCHPAD_H,
            rgba: vec![248u8; len],
            revision: 1,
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
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn clear(&mut self) {
        self.rgba.fill(248);
        self.revision = self.revision.saturating_add(1);
    }

    /// Paints a soft round dab of sRGB `[0..1; 4]` color at `(cx, cy)`.
    pub fn paint_dab(&mut self, cx: f32, cy: f32, radius: f32, color: [f32; 4]) {
        let r = radius.clamp(1.0, 32.0);
        let x0 = (cx - r).floor().max(0.0) as u32;
        let y0 = (cy - r).floor().max(0.0) as u32;
        let x1 = (cx + r).ceil().min(self.width as f32) as u32;
        let y1 = (cy + r).ceil().min(self.height as f32) as u32;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let sr = (color[0].clamp(0.0, 1.0)) * 255.0;
        let sg = (color[1].clamp(0.0, 1.0)) * 255.0;
        let sb = (color[2].clamp(0.0, 1.0)) * 255.0;
        let alpha_scale = color[3].clamp(0.05, 1.0);

        for py in y0..y1 {
            let dy = (py as f32) + 0.5 - cy;
            for px in x0..x1 {
                let dx = (px as f32) + 0.5 - cx;
                let dist = dx.hypot(dy);
                if dist > r {
                    continue;
                }
                let falloff = (1.0 - dist / r).clamp(0.0, 1.0);
                let a = (falloff * alpha_scale).clamp(0.0, 1.0);
                let idx = ((py as usize) * (self.width as usize) + (px as usize)) * 4;
                self.rgba[idx] = (self.rgba[idx] as f32 * (1.0 - a) + sr * a).round() as u8;
                self.rgba[idx + 1] = (self.rgba[idx + 1] as f32 * (1.0 - a) + sg * a).round() as u8;
                self.rgba[idx + 2] = (self.rgba[idx + 2] as f32 * (1.0 - a) + sb * a).round() as u8;
                self.rgba[idx + 3] = 255;
            }
        }
        self.revision = self.revision.saturating_add(1);
    }

    /// Blends existing scratchpad pigments around `(cx, cy)` to simulate color mixing.
    pub fn smudge_dab(&mut self, cx: f32, cy: f32, radius: f32, strength: f32) {
        let r = radius.clamp(2.0, 32.0);
        let s = strength.clamp(0.05, 0.9);
        let x0 = (cx - r).floor().max(0.0) as u32;
        let y0 = (cy - r).floor().max(0.0) as u32;
        let x1 = (cx + r).ceil().min(self.width as f32) as u32;
        let y1 = (cy + r).ceil().min(self.height as f32) as u32;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let mut sum_r = 0.0_f32;
        let mut sum_g = 0.0_f32;
        let mut sum_b = 0.0_f32;
        let mut cnt = 0.0_f32;
        for py in y0..y1 {
            for px in x0..x1 {
                let idx = ((py as usize) * (self.width as usize) + (px as usize)) * 4;
                sum_r += f32::from(self.rgba[idx]);
                sum_g += f32::from(self.rgba[idx + 1]);
                sum_b += f32::from(self.rgba[idx + 2]);
                cnt += 1.0;
            }
        }
        if cnt <= 0.0 {
            return;
        }
        let avg = [sum_r / cnt, sum_g / cnt, sum_b / cnt];
        for py in y0..y1 {
            let dy = (py as f32) + 0.5 - cy;
            for px in x0..x1 {
                let dx = (px as f32) + 0.5 - cx;
                let dist = dx.hypot(dy);
                if dist > r {
                    continue;
                }
                let a = (1.0 - dist / r) * s;
                let idx = ((py as usize) * (self.width as usize) + (px as usize)) * 4;
                self.rgba[idx] = (self.rgba[idx] as f32 * (1.0 - a) + avg[0] * a).round() as u8;
                self.rgba[idx + 1] =
                    (self.rgba[idx + 1] as f32 * (1.0 - a) + avg[1] * a).round() as u8;
                self.rgba[idx + 2] =
                    (self.rgba[idx + 2] as f32 * (1.0 - a) + avg[2] * a).round() as u8;
            }
        }
        self.revision = self.revision.saturating_add(1);
    }

    /// Samples sRGB `[0..1; 4]` color from scratchpad pixel coordinates.
    #[must_use]
    pub fn sample_color(&self, x: f32, y: f32) -> Option<[f32; 4]> {
        let px = x.floor() as i32;
        let py = y.floor() as i32;
        if px < 0 || py < 0 || px >= self.width as i32 || py >= self.height as i32 {
            return None;
        }
        let idx = ((py as usize) * (self.width as usize) + (px as usize)) * 4;
        Some([
            f32::from(self.rgba[idx]) / 255.0,
            f32::from(self.rgba[idx + 1]) / 255.0,
            f32::from(self.rgba[idx + 2]) / 255.0,
            1.0,
        ])
    }
}
