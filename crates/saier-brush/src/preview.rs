use std::collections::HashMap;
use std::f32::consts::PI;

use saier_scene::{u16_to_f32, TileBuffer, TileCoord, TILE_SIZE};

use crate::input::StrokePoint;
use crate::package::DecodedBrushPackage;
use crate::smudge::{apply_mixing_dab_with_dual_tip, SmudgeConfig, SmudgeState};
use crate::stroke::{
    rasterize_dab_into_tile_with_tips, touched_tiles_for_dab, BrushDab, DabGenerator,
};
use crate::texture::{CustomBrushTexture, CustomBrushTip};

/// Deterministically renders a canonical S-curve stroke preview (`canonical-s-v1`)
/// for the first preset in a decoded `.saierbrush` package into straight RGBA8 pixels.
#[must_use]
pub fn render_brush_package_preview_rgba(
    decoded: &DecodedBrushPackage,
    width: u32,
    height: u32,
    dark_mode: bool,
) -> (u32, u32, Vec<u8>) {
    let w = width.clamp(48, 512);
    let h = height.clamp(24, 256);
    let Some(base_preset) = decoded.presets.first() else {
        return (w, h, vec![0u8; (w as usize) * (h as usize) * 4]);
    };

    let mut preset = base_preset.clone();
    preset.base_radius = (h as f32 * 0.22).min(preset.base_radius * 0.85).max(1.5);

    let tips_by_id: HashMap<&str, &CustomBrushTip> =
        decoded.tips.iter().map(|t| (t.id.as_str(), t)).collect();
    let textures_by_id: HashMap<&str, &CustomBrushTexture> = decoded
        .texture_ids
        .iter()
        .zip(&decoded.textures)
        .map(|(id, tex)| (id.as_str(), tex))
        .collect();

    let primary_tip = tips_by_id.get(preset.tip_id.as_str()).copied();
    let dual_tip = preset
        .dual_tip_id
        .as_deref()
        .and_then(|id| tips_by_id.get(id).copied());
    let custom_tex = preset
        .texture_id
        .as_deref()
        .and_then(|id| textures_by_id.get(id).copied());

    let primary_color: [f32; 4] = if dark_mode {
        [0.94, 0.96, 1.0, 1.0]
    } else {
        [0.14, 0.17, 0.24, 1.0]
    };
    let secondary_color: [f32; 4] = [0.94, 0.42, 0.32, 1.0];

    let tx_count = w.div_ceil(TILE_SIZE);
    let ty_count = h.div_ceil(TILE_SIZE);
    let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    for ty in 0..ty_count {
        for tx in 0..tx_count {
            tiles.insert(
                TileCoord {
                    x: tx as i32,
                    y: ty as i32,
                },
                TileBuffer::new_empty(),
            );
        }
    }

    let is_mixing =
        preset.blending > 0.01 && preset.color_amount < 0.99 || preset.water_amount > 0.05;
    if is_mixing {
        seed_smudge_backdrop(&mut tiles, w, h, primary_color, secondary_color);
    }

    let mut generator = DabGenerator::new();
    generator.begin_stroke_with_seed(preset.seed);
    let mut smudge_state = SmudgeState::default();
    let smudge_cfg = SmudgeConfig {
        persistence: 0.74,
        strength: preset.blending.clamp(0.15, 0.95),
        hardness: preset.hardness,
        paint_load: [
            primary_color[0],
            primary_color[1],
            primary_color[2],
            preset.color_amount.clamp(0.0, 1.0),
        ],
        blending: preset.blending.clamp(0.0, 1.0),
        pressure_color_load: preset.pressure_color_load,
        pressure_blending: preset.pressure_blending,
        pressure_dilution: preset.pressure_dilution,
        dilution: 0.2,
        keep_opacity: preset.keep_opacity,
        pigment_mix: preset.pigment_mix,
        color_mix_space: preset.color_mix_space,
        pigment_luminance_preserve: preset.pigment_luminance_preserve,
    };

    let apply_dab = |dab: &BrushDab,
                     tiles: &mut HashMap<TileCoord, TileBuffer>,
                     smudge_state: &mut SmudgeState| {
        if is_mixing {
            apply_mixing_dab_with_dual_tip(
                tiles,
                None,
                smudge_state,
                &smudge_cfg,
                dab,
                false,
                None,
                custom_tex,
                primary_tip,
                dual_tip,
            );
        } else {
            for coord in touched_tiles_for_dab(dab) {
                if let Some(tile) = tiles.get_mut(&coord) {
                    rasterize_dab_into_tile_with_tips(
                        tile,
                        coord,
                        dab,
                        false,
                        false,
                        None,
                        custom_tex,
                        primary_tip,
                        dual_tip,
                    );
                }
            }
        }
    };

    for pt in build_canonical_s_curve(w, h) {
        for dab in generator.add_point(&preset, primary_color, pt) {
            apply_dab(&dab, &mut tiles, &mut smudge_state);
        }
    }
    generator.end_stroke();

    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    for y in 0..h {
        let ty = (y / TILE_SIZE) as i32;
        let ly = y % TILE_SIZE;
        for x in 0..w {
            let tx = (x / TILE_SIZE) as i32;
            let lx = x % TILE_SIZE;
            let Some(tile) = tiles.get(&TileCoord { x: tx, y: ty }) else {
                continue;
            };
            let px = tile.get_pixel(lx, ly);
            let a = u16_to_f32(px[3]);
            if a <= 1e-5 {
                continue;
            }
            let r = (u16_to_f32(px[0]) / a).clamp(0.0, 1.0);
            let g = (u16_to_f32(px[1]) / a).clamp(0.0, 1.0);
            let b = (u16_to_f32(px[2]) / a).clamp(0.0, 1.0);
            let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
            out[idx] = (r * 255.0).round() as u8;
            out[idx + 1] = (g * 255.0).round() as u8;
            out[idx + 2] = (b * 255.0).round() as u8;
            out[idx + 3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    (w, h, out)
}

fn build_canonical_s_curve(width: u32, height: u32) -> Vec<StrokePoint> {
    const STEPS: usize = 44;
    let w = width as f32;
    let h = height as f32;
    let pad_x = (w * 0.08).max(12.0);
    let span_x = (w - pad_x * 2.0).max(24.0);
    let mid_y = h * 0.5;
    let amp_y = (h * 0.25).max(6.0);

    let mut pts = Vec::with_capacity(STEPS + 1);
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let x = pad_x + span_x * t;
        let y = mid_y - (t * PI * 2.0).sin() * amp_y;
        let envelope = (t * PI).sin();
        let double_pulse = 0.72 + 0.28 * (t * PI * 2.5 - 0.6).cos();
        let pressure = (envelope * double_pulse).clamp(0.06, 0.98);
        pts.push(StrokePoint {
            x,
            y,
            pressure,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: (i * 12) as f64,
        });
    }
    pts
}

fn seed_smudge_backdrop(
    tiles: &mut HashMap<TileCoord, TileBuffer>,
    width: u32,
    height: u32,
    primary: [f32; 4],
    secondary: [f32; 4],
) {
    let w = width as f32;
    let h = height as f32;
    let cy = h * 0.5;
    let r = (h * 0.28).max(8.0);
    let start_x = w * 0.14;
    let mid_x = w * 0.5;
    let end_x = w * 0.86;
    for i in 0..=10 {
        let t = i as f32 / 10.0;
        let dab = BrushDab {
            x: start_x + (mid_x - start_x) * t,
            y: cy,
            radius: r,
            opacity: 0.78,
            hardness: 0.45,
            color: primary,
            ..BrushDab::default()
        };
        for coord in touched_tiles_for_dab(&dab) {
            if let Some(tile) = tiles.get_mut(&coord) {
                rasterize_dab_into_tile_with_tips(
                    tile, coord, &dab, false, false, None, None, None, None,
                );
            }
        }
    }
    for i in 0..=10 {
        let t = i as f32 / 10.0;
        let dab = BrushDab {
            x: mid_x + (end_x - mid_x) * t,
            y: cy,
            radius: r,
            opacity: 0.78,
            hardness: 0.45,
            color: secondary,
            ..BrushDab::default()
        };
        for coord in touched_tiles_for_dab(&dab) {
            if let Some(tile) = tiles.get_mut(&coord) {
                rasterize_dab_into_tile_with_tips(
                    tile, coord, &dab, false, false, None, None, None, None,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::parse_brush_package_json;

    #[test]
    fn renders_non_empty_preview_for_pen_and_smudge_presets() {
        let pen_json = r#"{
          "format": "saier.brush-package.v1",
          "version": 1,
          "packageId": "pen-test",
          "name": "Pen",
          "license": "CC0-1.0",
          "presets": [{
            "id": "p", "name": "Pen", "engine": "simple", "tipId": "round-hard",
            "size": 12, "opacity": 1, "spacing": 0.14, "hardness": 0.05
          }]
        }"#;
        let smudge_json = r#"{
          "format": "saier.brush-package.v1",
          "version": 1,
          "packageId": "wc-test",
          "name": "WC",
          "license": "CC0-1.0",
          "presets": [{
            "id": "wc", "name": "WC", "engine": "smudge", "tipId": "round-soft",
            "size": 32, "opacity": 0.85, "spacing": 0.16, "hardness": 0.78,
            "smudge": 0.62, "colorAmount": 0.44, "persistence": 0.74
          }]
        }"#;
        for (json, dark) in [(pen_json, true), (pen_json, false), (smudge_json, true)] {
            let decoded = parse_brush_package_json(json).expect("valid package");
            let (w, h, rgba) = render_brush_package_preview_rgba(&decoded, 200, 50, dark);
            assert_eq!((w, h), (200, 50));
            assert_eq!(rgba.len(), 200 * 50 * 4);
            let nonzero_alpha = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] > 0)
                .count();
            assert!(
                nonzero_alpha > 50,
                "expected visible preview stroke, got {nonzero_alpha}"
            );
        }
    }
}
