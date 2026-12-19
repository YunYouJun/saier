use std::collections::{HashMap, HashSet};

use saier_scene::{
    f32_to_u16, u16_to_f32, RectU32, SelectionMask, TileBuffer, TileCoord, MEDIA_CH_GLOSS,
    MEDIA_CH_HEIGHT, MEDIA_CH_PRESENCE, MEDIA_CH_WETNESS, TILE_SIZE,
};

use crate::pigment::{mix_linear_rgb_with_pigment, DEFAULT_PIGMENT_LUMINANCE_PRESERVE};
use crate::stroke::{combine_dual_brush_alpha, BrushDab};
use crate::texture::{sample_brush_texture, BrushTextureKind, CustomBrushTexture, CustomBrushTip};

/// Paper valley/peak flow resistance factor during watercolor diffusion.
pub const DIFFUSION_PAPER_RESISTANCE: f32 = 0.55;
/// Base per-neighbor water/pigment diffusion rate per solver iteration.
pub const DIFFUSION_BASE_RATE: f32 = 0.045;
/// Pigment granulation settling strength in paper valleys.
pub const GRANULATION_MOD_STRENGTH: f32 = 0.36;
/// Coffee-ring / backrun rim pigment accumulation multiplier at wet/dry boundaries.
pub const BACKRUN_EDGE_STRENGTH: f32 = 1.35;
/// Center dilution factor inside pooled wet interiors during backrun pass.
pub const BACKRUN_CENTER_DILUTE: f32 = 0.08;
/// Impasto paint ridge boost near dab perimeter.
pub const IMPASTO_RIDGE_BOOST: f32 = 0.35;

/// Deterministic watercolor & impasto media physics parameters evaluated in document space.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MediaPhysicsParams {
    pub water_amount: f32,
    pub water_diffusion: f32,
    pub granulation: f32,
    pub backrun_strength: f32,
    pub impasto_depth: f32,
    pub impasto_gloss: f32,
    pub pigment_mix: f32,
    pub pigment_luminance_preserve: f32,
    pub palette_knife: bool,
    pub texture_kind: BrushTextureKind,
    pub texture_scale: f32,
}

impl Default for MediaPhysicsParams {
    fn default() -> Self {
        Self {
            water_amount: 0.0,
            water_diffusion: 0.0,
            granulation: 0.0,
            backrun_strength: 0.0,
            impasto_depth: 0.0,
            impasto_gloss: 0.0,
            pigment_mix: 0.0,
            pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            palette_knife: false,
            texture_kind: BrushTextureKind::None,
            texture_scale: 1.0,
        }
    }
}

impl MediaPhysicsParams {
    /// Extracts clamped media physics parameters from a [`BrushDab`].
    #[must_use]
    pub fn from_dab(dab: &BrushDab, palette_knife: bool) -> Self {
        Self {
            water_amount: dab.water_amount.clamp(0.0, 1.0),
            water_diffusion: dab.water_diffusion.clamp(0.0, 1.0),
            granulation: dab.granulation.clamp(0.0, 1.0),
            backrun_strength: dab.backrun_strength.clamp(0.0, 1.0),
            impasto_depth: dab.impasto_depth.clamp(0.0, 1.0),
            impasto_gloss: dab.impasto_gloss.clamp(0.0, 1.0),
            pigment_mix: dab.pigment_mix.clamp(0.0, 1.0),
            pigment_luminance_preserve: dab.pigment_luminance_preserve.clamp(0.0, 1.0),
            palette_knife,
            texture_kind: dab.texture_kind,
            texture_scale: dab.texture_scale.clamp(0.1, 16.0),
        }
    }

    /// Returns `true` when any watercolor wet/diffusion/granulation/backrun channel is active.
    #[inline]
    #[must_use]
    pub fn is_watercolor_active(&self) -> bool {
        self.water_amount > 1e-4
            || self.water_diffusion > 1e-4
            || self.granulation > 1e-4
            || self.backrun_strength > 1e-4
    }

    /// Returns `true` when impasto height/ridge stamping is active.
    #[inline]
    #[must_use]
    pub fn is_impasto_active(&self) -> bool {
        self.impasto_depth > 1e-4
    }

    /// Returns `true` when either watercolor or impasto media physics is active.
    #[inline]
    #[must_use]
    pub fn is_any_active(&self) -> bool {
        self.is_watercolor_active() || self.is_impasto_active()
    }
}

/// Deterministic paper height in `[0.0, 1.0]` (`0.0` = valley, `1.0` = peak) at document pixel `(doc_x, doc_y)`.
#[inline]
#[must_use]
pub fn sample_paper_height(
    doc_x: i32,
    doc_y: i32,
    kind: BrushTextureKind,
    scale: f32,
    custom_tex: Option<&CustomBrushTexture>,
) -> f32 {
    let effective_kind = if kind == BrushTextureKind::None {
        BrushTextureKind::WatercolorColdPress
    } else {
        kind
    };
    sample_brush_texture(effective_kind, doc_x, doc_y, scale, 1.0, custom_tex).clamp(0.0, 1.0)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Computes the deterministic iteration count for watercolor diffusion from `water_diffusion` in `[0.0, 1.0]`.
#[inline]
#[must_use]
pub fn diffusion_step_count(water_diffusion: f32) -> usize {
    if water_diffusion > 1e-4 {
        (1 + (water_diffusion * 4.0).round() as usize).clamp(1, 5)
    } else {
        0
    }
}

/// Stamps wetness (for watercolor) and/or paint thickness + specular gloss (for impasto / palette knife)
/// into sparse `media_tiles`, maintaining `MEDIA_CH_PRESENCE = max(height, wetness)`.
#[allow(clippy::too_many_arguments)]
pub fn stamp_media_dab<F>(
    media_tiles: &mut HashMap<TileCoord, TileBuffer>,
    base_media: &F,
    dab: &BrushDab,
    params: &MediaPhysicsParams,
    erase: bool,
    custom_tip: Option<&CustomBrushTip>,
    custom_tex: Option<&CustomBrushTexture>,
    selection: Option<&SelectionMask>,
    touched: &mut HashSet<TileCoord>,
) where
    F: Fn(TileCoord) -> Option<TileBuffer>,
{
    let no_base_color = |_coord: TileCoord| -> Option<TileBuffer> { None };
    stamp_media_dab_with_alpha_lock(
        media_tiles,
        base_media,
        dab,
        params,
        erase,
        false,
        None,
        Some(&no_base_color),
        custom_tip,
        custom_tex,
        selection,
        touched,
    );
}

/// Stamps wetness and/or impasto height + gloss into sparse `media_tiles`, respecting `lock_alpha`
/// against `color_tiles` / `base_color` so locked transparent pixels never acquire hidden media.
#[allow(clippy::too_many_arguments)]
pub fn stamp_media_dab_with_alpha_lock<F, FC>(
    media_tiles: &mut HashMap<TileCoord, TileBuffer>,
    base_media: &F,
    dab: &BrushDab,
    params: &MediaPhysicsParams,
    erase: bool,
    lock_alpha: bool,
    color_tiles: Option<&HashMap<TileCoord, TileBuffer>>,
    base_color: Option<&FC>,
    custom_tip: Option<&CustomBrushTip>,
    custom_tex: Option<&CustomBrushTexture>,
    selection: Option<&SelectionMask>,
    touched: &mut HashSet<TileCoord>,
) where
    F: Fn(TileCoord) -> Option<TileBuffer>,
    FC: Fn(TileCoord) -> Option<TileBuffer>,
{
    stamp_media_dab_with_tips_and_alpha_lock(
        media_tiles,
        base_media,
        dab,
        params,
        erase,
        lock_alpha,
        color_tiles,
        base_color,
        custom_tip,
        None,
        custom_tex,
        selection,
        touched,
    );
}

/// Stamps wetness and/or impasto height + gloss into sparse `media_tiles`, respecting `lock_alpha`
/// and optional primary + secondary (dual-brush) [`CustomBrushTip`] masks.
#[allow(clippy::too_many_arguments)]
pub fn stamp_media_dab_with_tips_and_alpha_lock<F, FC>(
    media_tiles: &mut HashMap<TileCoord, TileBuffer>,
    base_media: &F,
    dab: &BrushDab,
    params: &MediaPhysicsParams,
    erase: bool,
    lock_alpha: bool,
    color_tiles: Option<&HashMap<TileCoord, TileBuffer>>,
    base_color: Option<&FC>,
    custom_tip: Option<&CustomBrushTip>,
    dual_tip: Option<&CustomBrushTip>,
    custom_tex: Option<&CustomBrushTexture>,
    selection: Option<&SelectionMask>,
    touched: &mut HashSet<TileCoord>,
) where
    F: Fn(TileCoord) -> Option<TileBuffer>,
    FC: Fn(TileCoord) -> Option<TileBuffer>,
{
    stamp_media_dab_with_tips_alpha_lock_and_version(
        media_tiles,
        base_media,
        dab,
        params,
        erase,
        lock_alpha,
        color_tiles,
        base_color,
        custom_tip,
        dual_tip,
        custom_tex,
        selection,
        touched,
        true,
    );
}

/// Stamps wetness and/or impasto height + gloss into sparse `media_tiles`, supporting explicit
/// `stamp_v2` falloff and binary-mode versioning for deterministic trajectory replay.
#[allow(clippy::too_many_arguments)]
pub fn stamp_media_dab_with_tips_alpha_lock_and_version<F, FC>(
    media_tiles: &mut HashMap<TileCoord, TileBuffer>,
    base_media: &F,
    dab: &BrushDab,
    params: &MediaPhysicsParams,
    erase: bool,
    lock_alpha: bool,
    color_tiles: Option<&HashMap<TileCoord, TileBuffer>>,
    base_color: Option<&FC>,
    custom_tip: Option<&CustomBrushTip>,
    dual_tip: Option<&CustomBrushTip>,
    custom_tex: Option<&CustomBrushTexture>,
    selection: Option<&SelectionMask>,
    touched: &mut HashSet<TileCoord>,
    stamp_v2: bool,
) where
    F: Fn(TileCoord) -> Option<TileBuffer>,
    FC: Fn(TileCoord) -> Option<TileBuffer>,
{
    if dab.opacity <= 0.0 || dab.radius <= 0.0 {
        return;
    }
    if !erase && params.water_amount <= 1e-4 && params.impasto_depth <= 1e-4 {
        return;
    }

    let subpixel_scale = if !stamp_v2 || dab.binary_mode {
        1.0
    } else {
        (dab.radius / 0.5).clamp(0.0, 1.0)
    };
    let r = dab.radius.max(0.5);
    let has_rotation = dab.rotation.abs() > 1e-4;
    let pad = if custom_tip.is_some() && has_rotation {
        (r * 1.45).ceil() as i32 + 1
    } else {
        r.ceil() as i32 + 1
    };

    let doc_x0 = dab.x.floor() as i32 - pad;
    let doc_x1 = dab.x.ceil() as i32 + pad;
    let doc_y0 = dab.y.floor() as i32 - pad;
    let doc_y1 = dab.y.ceil() as i32 + pad;

    let tile_size_i = TILE_SIZE as i32;
    let min_tx = doc_x0.div_euclid(tile_size_i);
    let max_tx = doc_x1.div_euclid(tile_size_i);
    let min_ty = doc_y0.div_euclid(tile_size_i);
    let max_ty = doc_y1.div_euclid(tile_size_i);

    let inv_r = 1.0 / r;
    let inv_roundness = 1.0 / dab.roundness.clamp(0.05, 1.0);
    let (sin_r, cos_r) = if has_rotation {
        (-dab.rotation).sin_cos()
    } else {
        (0.0, 1.0)
    };
    let inner_norm = if stamp_v2 {
        dab.hardness
            .clamp(0.0, 0.99)
            .min((1.0 - 0.5 * inv_r).max(0.0))
    } else {
        dab.hardness.clamp(0.0, 0.99)
    };
    let inner_norm_sq = inner_norm * inner_norm;
    let outer = 1.0 + 0.5 * inv_r;
    let outer_sq = outer * outer;
    let inv_edge = 1.0 / (outer - inner_norm).max(0.01);
    let dab_opacity = (dab.opacity.clamp(0.0, 1.0) * subpixel_scale).clamp(0.0, 1.0);
    let binary_single_pixel = stamp_v2 && dab.binary_mode && dab.radius < 0.75;
    let anchor_x = dab.x.floor() as i32;
    let anchor_y = dab.y.floor() as i32;

    let eval_dab_pixel = |doc_x: i32, doc_y: i32| -> Option<(f32, f32, f32)> {
        let dx = (doc_x as f32 + 0.5) - dab.x;
        let dy = (doc_y as f32 + 0.5) - dab.y;
        let (rx, ry, ly_rot) = if has_rotation {
            let rx_px = dx * cos_r - dy * sin_r;
            let ry_px = dx * sin_r + dy * cos_r;
            (rx_px * inv_r, ry_px * inv_r, ry_px)
        } else {
            (dx * inv_r, dy * inv_r, dy)
        };
        let ny = ry * inv_roundness;
        let d2 = rx * rx + ny * ny;

        let mut falloff = if binary_single_pixel {
            if doc_x == anchor_x && doc_y == anchor_y {
                1.0
            } else {
                return None;
            }
        } else if let Some(tip) = custom_tip {
            tip.sample_normalized(rx, ny)
        } else {
            if d2 >= outer_sq {
                return None;
            }
            if d2 <= inner_norm_sq {
                1.0
            } else {
                let t = ((d2.sqrt() - inner_norm) * inv_edge).clamp(0.0, 1.0);
                1.0 - t * t * (3.0 - 2.0 * t)
            }
        };
        if falloff <= 0.0 {
            return None;
        }

        if dab.dual_tip_strength > 1e-4 {
            if let Some(dt) = dual_tip {
                let sec_a = dt.sample_dual_tiled(
                    dx,
                    dy,
                    r,
                    dab.dual_tip_scale,
                    dab.dual_tip_rotation,
                    dab.dual_tip_offset,
                );
                falloff = combine_dual_brush_alpha(
                    falloff,
                    sec_a,
                    dab.dual_tip_strength,
                    dab.dual_tip_blend,
                );
                if falloff <= 1e-4 {
                    return None;
                }
            }
        }

        let falloff = if dab.binary_mode {
            if falloff >= 0.5 {
                1.0
            } else {
                0.0
            }
        } else {
            falloff
        };
        if falloff <= 1e-4 {
            return None;
        }

        let sel_alpha = match selection {
            Some(m) => m.alpha_at(doc_x, doc_y),
            None => 1.0,
        };
        if sel_alpha <= 0.0 {
            return None;
        }

        let alpha = (dab_opacity * falloff * sel_alpha).clamp(0.0, 1.0);
        if alpha <= 1e-4 {
            return None;
        }
        let r_norm = d2.sqrt().clamp(0.0, 1.0);
        Some((alpha, r_norm, ly_rot))
    };

    // Palette knife first samples average existing height across the dab footprint.
    let avg_h = if !erase && params.impasto_depth > 1e-4 && params.palette_knife {
        let mut sum_h = 0.0_f32;
        let mut sum_w = 0.0_f32;
        for ty in min_ty..=max_ty {
            for tx in min_tx..=max_tx {
                let coord = TileCoord { x: tx, y: ty };
                let (ox, oy) = coord.pixel_origin();
                let x0 = doc_x0.max(ox);
                let x1 = doc_x1.min(ox + tile_size_i - 1);
                let y0 = doc_y0.max(oy);
                let y1 = doc_y1.min(oy + tile_size_i - 1);
                if x0 > x1 || y0 > y1 {
                    continue;
                }
                let borrowed = media_tiles.get(&coord);
                let base_owned = if borrowed.is_none() {
                    base_media(coord)
                } else {
                    None
                };
                let tile_opt = borrowed.or(base_owned.as_ref());
                let c_borrowed = if lock_alpha {
                    color_tiles.and_then(|m| m.get(&coord))
                } else {
                    None
                };
                let c_base_owned = if lock_alpha && c_borrowed.is_none() {
                    base_color.and_then(|f| f(coord))
                } else {
                    None
                };
                let c_tile_opt = c_borrowed.or(c_base_owned.as_ref());
                if lock_alpha && c_tile_opt.is_none() {
                    continue;
                }
                for doc_y in y0..=y1 {
                    let ly = (doc_y - oy) as u32;
                    for doc_x in x0..=x1 {
                        let Some((mut alpha, _, _)) = eval_dab_pixel(doc_x, doc_y) else {
                            continue;
                        };
                        if let Some(c_tile) = c_tile_opt {
                            let lx = (doc_x - ox) as u32;
                            let layer_a = u16_to_f32(c_tile.get_pixel(lx, ly)[3]);
                            if layer_a <= 1e-4 {
                                continue;
                            }
                            alpha *= layer_a;
                        }
                        let h_old = if let Some(tile) = tile_opt {
                            let lx = (doc_x - ox) as u32;
                            u16_to_f32(tile.get_pixel(lx, ly)[MEDIA_CH_HEIGHT])
                        } else {
                            0.0
                        };
                        sum_h += h_old * alpha;
                        sum_w += alpha;
                    }
                }
            }
        }
        if sum_w > 1e-4 {
            (sum_h / sum_w).clamp(0.0, 1.0)
        } else {
            0.0
        }
    } else {
        0.0
    };

    let tile_stride = TILE_SIZE as usize;

    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            let coord = TileCoord { x: tx, y: ty };
            let (ox, oy) = coord.pixel_origin();
            let x0 = doc_x0.max(ox);
            let x1 = doc_x1.min(ox + tile_size_i - 1);
            let y0 = doc_y0.max(oy);
            let y1 = doc_y1.min(oy + tile_size_i - 1);
            if x0 > x1 || y0 > y1 {
                continue;
            }

            let c_borrowed = if lock_alpha && !erase {
                color_tiles.and_then(|m| m.get(&coord))
            } else {
                None
            };
            let c_base_owned = if lock_alpha && !erase && c_borrowed.is_none() {
                base_color.and_then(|f| f(coord))
            } else {
                None
            };
            let c_tile_opt = c_borrowed.or(c_base_owned.as_ref());
            if lock_alpha && !erase && c_tile_opt.is_none() {
                continue;
            }

            let in_map = media_tiles.contains_key(&coord);
            let mut working_owned = if in_map {
                None
            } else if let Some(base) = base_media(coord) {
                Some(base)
            } else if erase {
                continue;
            } else {
                Some(TileBuffer::new_empty())
            };

            let pixels = if let Some(existing) = media_tiles.get_mut(&coord) {
                existing.as_pixels_mut()
            } else if let Some(ref mut owned) = working_owned {
                owned.as_pixels_mut()
            } else {
                continue;
            };

            let mut changed = false;

            for doc_y in y0..=y1 {
                let ly = (doc_y - oy) as usize;
                let row = &mut pixels[ly * tile_stride..(ly + 1) * tile_stride];
                for doc_x in x0..=x1 {
                    let Some((mut alpha, r_norm, ly_rot)) = eval_dab_pixel(doc_x, doc_y) else {
                        continue;
                    };
                    let lx = (doc_x - ox) as usize;
                    if let Some(c_tile) = c_tile_opt {
                        let layer_a = u16_to_f32(c_tile.get_pixel(lx as u32, ly as u32)[3]);
                        if layer_a <= 1e-4 {
                            continue;
                        }
                        alpha *= layer_a;
                    }
                    let old_px = row[lx];

                    if erase {
                        if (old_px[0] | old_px[1] | old_px[2] | old_px[3]) == 0 {
                            continue;
                        }
                        let keep = 1.0 - alpha;
                        let h_u16 = f32_to_u16(u16_to_f32(old_px[MEDIA_CH_HEIGHT]) * keep);
                        let w_u16 = f32_to_u16(u16_to_f32(old_px[MEDIA_CH_WETNESS]) * keep);
                        let g_u16 = if h_u16 == 0 {
                            0
                        } else {
                            f32_to_u16(u16_to_f32(old_px[MEDIA_CH_GLOSS]) * keep)
                        };
                        let p_u16 = h_u16.max(w_u16);
                        let new_px = [h_u16, w_u16, g_u16, p_u16];
                        if new_px != old_px {
                            row[lx] = new_px;
                            changed = true;
                        }
                        continue;
                    }

                    let mut h = u16_to_f32(old_px[MEDIA_CH_HEIGHT]);
                    let mut w = u16_to_f32(old_px[MEDIA_CH_WETNESS]);
                    let mut g = u16_to_f32(old_px[MEDIA_CH_GLOSS]);

                    if params.water_amount > 1e-4 {
                        let paper_h = sample_paper_height(
                            doc_x,
                            doc_y,
                            params.texture_kind,
                            params.texture_scale,
                            custom_tex,
                        );
                        let wet_deposit =
                            alpha * params.water_amount * (0.68 + 0.32 * (1.0 - paper_h));
                        w = w.max(wet_deposit).clamp(0.0, 1.0);
                    }

                    if params.impasto_depth > 1e-4 {
                        if params.palette_knife {
                            let rim = smoothstep(0.62, 0.80, r_norm)
                                * (1.0 - smoothstep(0.86, 0.98, r_norm));
                            let flat_h = avg_h * 0.82;
                            let ridge_h = rim * params.impasto_depth * 0.72;
                            let target_h = (flat_h + ridge_h).clamp(0.0, 1.0);
                            h = (h + (target_h - h) * (0.75 * alpha)).clamp(0.0, 1.0);
                        } else {
                            let ridge = 1.0
                                + IMPASTO_RIDGE_BOOST
                                    * smoothstep(0.45, 0.85, r_norm)
                                    * (1.0 - smoothstep(0.85, 1.0, r_norm));
                            let groove = 0.84 + 0.16 * (ly_rot * 1.15).sin();
                            let deposit = alpha * params.impasto_depth * ridge * groove;
                            h = (h * (1.0 - 0.35 * alpha) + deposit * 0.85).clamp(0.0, 1.0);
                        }
                        if h > 1e-5 {
                            g = (g + (params.impasto_gloss - g) * alpha).clamp(0.0, 1.0);
                        } else {
                            g = 0.0;
                        }
                    }

                    let h_u16 = f32_to_u16(h);
                    let w_u16 = f32_to_u16(w);
                    let g_u16 = if h_u16 == 0 { 0 } else { f32_to_u16(g) };
                    let p_u16 = h_u16.max(w_u16);
                    let new_px = [h_u16, w_u16, g_u16, p_u16];
                    if new_px != old_px {
                        row[lx] = new_px;
                        changed = true;
                    }
                }
            }

            if changed {
                if let Some(owned) = working_owned {
                    media_tiles.insert(coord, owned);
                }
                touched.insert(coord);
            }
        }
    }
}

/// Pure slice-level deterministic watercolor diffusion, granulation, and backrun solver.
///
/// Both [`diffuse_watercolor_tiles`] and GPU parity tests invoke this exact solver.
pub fn diffuse_watercolor_buffers(
    color: &mut [[f32; 4]],
    wetness: &mut [f32],
    paper_height: &[f32],
    width: usize,
    height: usize,
    params: &MediaPhysicsParams,
    lock_alpha: bool,
) {
    let len = width.saturating_mul(height);
    if len == 0 || color.len() < len || wetness.len() < len || paper_height.len() < len {
        return;
    }

    const NEIGHBORS: [(isize, isize, f32); 8] = [
        (-1, 0, 1.0),
        (1, 0, 1.0),
        (0, -1, 1.0),
        (0, 1, 1.0),
        (-1, -1, 0.5),
        (1, -1, 0.5),
        (-1, 1, 0.5),
        (1, 1, 0.5),
    ];

    let steps = diffusion_step_count(params.water_diffusion);
    let wd = params.water_diffusion.clamp(0.0, 1.0);
    let threads = if len >= 16_384 && height >= 32 {
        std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8)
            .min(height / 16)
    } else {
        1
    };

    // 1. Anisotropic paper-guided Jacobi ping-pong diffusion.
    if steps > 0 {
        let mut color_src = color[..len].to_vec();
        let mut color_dst = vec![[0.0_f32; 4]; len];
        let mut wet_src = wetness[..len].to_vec();
        let mut wet_dst = vec![0.0_f32; len];
        let use_km = params.pigment_mix > 1e-4;

        let diffuse_row = |y: usize,
                           c_src: &[[f32; 4]],
                           w_src: &[f32],
                           c_dst_row: &mut [[f32; 4]],
                           w_dst_row: &mut [f32]| {
            for x in 0..width {
                let idx = y * width + x;
                let w_p = w_src[idx];
                // Fast path: skip pixels where center and all 8 neighbors are completely dry.
                if w_p == 0.0 {
                    let y_min = y.saturating_sub(1);
                    let y_max = (y + 1).min(height - 1);
                    let x_min = x.saturating_sub(1);
                    let x_max = (x + 1).min(width - 1);
                    let mut any_wet = false;
                    'wet_check: for ny in y_min..=y_max {
                        let row_off = ny * width;
                        for nx in x_min..=x_max {
                            if w_src[row_off + nx] > 0.0 {
                                any_wet = true;
                                break 'wet_check;
                            }
                        }
                    }
                    if !any_wet {
                        w_dst_row[x] = 0.0;
                        c_dst_row[x] = c_src[idx];
                        continue;
                    }
                }

                let ph_p = paper_height[idx].clamp(0.0, 1.0);
                let mut raw_out_sum = 0.0_f32;
                let mut in_wet_sum = 0.0_f32;
                let mut in_c = [0.0_f32; 4];
                let mut in_straight_km = [0.0_f32; 3];

                for &(dx, dy, w_dir) in &NEIGHBORS {
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx < 0 || ny < 0 || nx >= width as isize || ny >= height as isize {
                        continue;
                    }
                    let q_idx = (ny as usize) * width + (nx as usize);
                    let ph_q = paper_height[q_idx].clamp(0.0, 1.0);
                    let w_q = w_src[q_idx];

                    let out_rate = (1.0 - DIFFUSION_PAPER_RESISTANCE * ph_q).max(0.0)
                        * w_dir
                        * DIFFUSION_BASE_RATE
                        * wd;
                    raw_out_sum += out_rate;

                    if w_q > 1e-5 {
                        let in_rate = (1.0 - DIFFUSION_PAPER_RESISTANCE * ph_p).max(0.0)
                            * w_dir
                            * DIFFUSION_BASE_RATE
                            * wd;
                        let inflow = w_q * in_rate;
                        in_wet_sum += inflow;

                        let c_q = c_src[q_idx];
                        if c_q[3] > 1e-5 {
                            if use_km {
                                let q_a = c_q[3];
                                let q_inv_a = 1.0 / q_a;
                                let q_straight = [
                                    (c_q[0] * q_inv_a).clamp(0.0, 1.0),
                                    (c_q[1] * q_inv_a).clamp(0.0, 1.0),
                                    (c_q[2] * q_inv_a).clamp(0.0, 1.0),
                                ];
                                let w_c = q_a * inflow;
                                if in_c[3] <= 1e-6 {
                                    in_straight_km = q_straight;
                                    in_c[3] = w_c;
                                } else {
                                    let new_a = in_c[3] + w_c;
                                    let t = (w_c / new_a.max(1e-6)).clamp(0.0, 1.0);
                                    in_straight_km = mix_linear_rgb_with_pigment(
                                        in_straight_km,
                                        q_straight,
                                        t,
                                        params.pigment_mix,
                                        params.pigment_luminance_preserve,
                                    );
                                    in_c[3] = new_a;
                                }
                            } else {
                                in_c[0] += c_q[0] * inflow;
                                in_c[1] += c_q[1] * inflow;
                                in_c[2] += c_q[2] * inflow;
                                in_c[3] += c_q[3] * inflow;
                            }
                        }
                    }
                }

                let out_sum = raw_out_sum.min(0.45);
                w_dst_row[x] = (w_p * (1.0 - out_sum) + in_wet_sum).clamp(0.0, 1.0);

                let cur = c_src[idx];
                let out_c = (w_p * out_sum).min(0.45);
                if in_c[3] > 1e-5 {
                    let in_straight = if use_km {
                        in_straight_km
                    } else {
                        let in_inv_a = 1.0 / in_c[3];
                        [
                            (in_c[0] * in_inv_a).clamp(0.0, 1.0),
                            (in_c[1] * in_inv_a).clamp(0.0, 1.0),
                            (in_c[2] * in_inv_a).clamp(0.0, 1.0),
                        ]
                    };
                    if use_km {
                        let stay_a = cur[3] * (1.0 - out_c);
                        let mixed = if cur[3] > 1e-5 {
                            let cur_inv_a = 1.0 / cur[3];
                            let cur_straight = [
                                (cur[0] * cur_inv_a).clamp(0.0, 1.0),
                                (cur[1] * cur_inv_a).clamp(0.0, 1.0),
                                (cur[2] * cur_inv_a).clamp(0.0, 1.0),
                            ];
                            let mix_t = (in_c[3] / (stay_a + in_c[3]).max(1e-5)).clamp(0.0, 1.0);
                            mix_linear_rgb_with_pigment(
                                cur_straight,
                                in_straight,
                                mix_t,
                                params.pigment_mix,
                                params.pigment_luminance_preserve,
                            )
                        } else {
                            in_straight
                        };
                        let next_a = if lock_alpha {
                            cur[3]
                        } else {
                            (stay_a + in_c[3]).clamp(0.0, 1.0)
                        };
                        c_dst_row[x] = [
                            (mixed[0] * next_a).clamp(0.0, next_a),
                            (mixed[1] * next_a).clamp(0.0, next_a),
                            (mixed[2] * next_a).clamp(0.0, next_a),
                            next_a,
                        ];
                    } else if lock_alpha {
                        if cur[3] <= 1e-5 {
                            c_dst_row[x] = cur;
                        } else {
                            let keep = 1.0 - out_c;
                            let denom = (cur[3] * keep + in_c[3]).max(1e-5);
                            let scale = cur[3] / denom;
                            c_dst_row[x] = [
                                ((cur[0] * keep + in_c[0]) * scale).clamp(0.0, cur[3]),
                                ((cur[1] * keep + in_c[1]) * scale).clamp(0.0, cur[3]),
                                ((cur[2] * keep + in_c[2]) * scale).clamp(0.0, cur[3]),
                                cur[3],
                            ];
                        }
                    } else {
                        let keep = 1.0 - out_c;
                        let raw_a = cur[3] * keep + in_c[3];
                        let next_a = raw_a.clamp(0.0, 1.0);
                        let norm = if raw_a > 1.0 { next_a / raw_a } else { 1.0 };
                        c_dst_row[x] = [
                            ((cur[0] * keep + in_c[0]) * norm).clamp(0.0, next_a),
                            ((cur[1] * keep + in_c[1]) * norm).clamp(0.0, next_a),
                            ((cur[2] * keep + in_c[2]) * norm).clamp(0.0, next_a),
                            next_a,
                        ];
                    }
                } else if !lock_alpha && cur[3] > 1e-5 {
                    let keep = 1.0 - out_c;
                    let next_a = (cur[3] * keep).clamp(0.0, 1.0);
                    c_dst_row[x] = [
                        (cur[0] * keep).clamp(0.0, next_a),
                        (cur[1] * keep).clamp(0.0, next_a),
                        (cur[2] * keep).clamp(0.0, next_a),
                        next_a,
                    ];
                } else {
                    c_dst_row[x] = cur;
                }
            }
        };

        for _ in 0..steps {
            if threads > 1 {
                let band_rows = height.div_ceil(threads);
                let c_src_ref = &color_src;
                let w_src_ref = &wet_src;
                std::thread::scope(|s| {
                    for (band_idx, (c_band, w_band)) in color_dst
                        .chunks_mut(band_rows * width)
                        .zip(wet_dst.chunks_mut(band_rows * width))
                        .enumerate()
                    {
                        let y_start = band_idx * band_rows;
                        s.spawn(move || {
                            for (dy, (c_row, w_row)) in c_band
                                .chunks_exact_mut(width)
                                .zip(w_band.chunks_exact_mut(width))
                                .enumerate()
                            {
                                diffuse_row(y_start + dy, c_src_ref, w_src_ref, c_row, w_row);
                            }
                        });
                    }
                });
            } else {
                for (y, (c_row, w_row)) in color_dst
                    .chunks_exact_mut(width)
                    .zip(wet_dst.chunks_exact_mut(width))
                    .enumerate()
                {
                    diffuse_row(y, &color_src, &wet_src, c_row, w_row);
                }
            }
            std::mem::swap(&mut color_src, &mut color_dst);
            std::mem::swap(&mut wet_src, &mut wet_dst);
        }

        color[..len].copy_from_slice(&color_src);
        wetness[..len].copy_from_slice(&wet_src);
    }

    // 2. Paper-valley granulation pass.
    let gran = params.granulation.clamp(0.0, 1.0);
    if gran > 1e-4 {
        let gran_chunk = |c_band: &mut [[f32; 4]], w_band: &[f32], p_band: &[f32]| {
            for ((cur, &w), &ph) in c_band.iter_mut().zip(w_band.iter()).zip(p_band.iter()) {
                if w <= 0.02 || cur[3] <= 1e-4 {
                    continue;
                }
                let valley = 1.0 - ph.clamp(0.0, 1.0);
                let mod_g =
                    (1.0 + gran * GRANULATION_MOD_STRENGTH * (valley - 0.5)).clamp(0.65, 1.32);
                let shade = (1.0 - gran * 0.16 * (valley - 0.5)).clamp(0.75, 1.15);
                let inv_a = 1.0 / cur[3];
                let straight = [
                    (cur[0] * inv_a * shade).clamp(0.0, 1.0),
                    (cur[1] * inv_a * shade).clamp(0.0, 1.0),
                    (cur[2] * inv_a * shade).clamp(0.0, 1.0),
                ];
                let next_a = if lock_alpha {
                    cur[3]
                } else {
                    (cur[3] * mod_g).clamp(0.0, 1.0)
                };
                *cur = [
                    (straight[0] * next_a).clamp(0.0, next_a),
                    (straight[1] * next_a).clamp(0.0, next_a),
                    (straight[2] * next_a).clamp(0.0, next_a),
                    next_a,
                ];
            }
        };
        if threads > 1 {
            let band_rows = height.div_ceil(threads);
            let band_len = band_rows * width;
            std::thread::scope(|s| {
                for (band_idx, c_band) in color[..len].chunks_mut(band_len).enumerate() {
                    let start = band_idx * band_len;
                    let end = start + c_band.len();
                    let w_band = &wetness[start..end];
                    let p_band = &paper_height[start..end];
                    s.spawn(move || gran_chunk(c_band, w_band, p_band));
                }
            });
        } else {
            gran_chunk(&mut color[..len], &wetness[..len], &paper_height[..len]);
        }
    }

    // 3. Backrun / coffee-ring pigment rim pass.
    let backrun = params.backrun_strength.clamp(0.0, 1.0);
    if backrun > 1e-4 {
        let wet_snap = wetness[..len].to_vec();
        let backrun_band = |y_start: usize, c_band: &mut [[f32; 4]], wet_ref: &[f32]| {
            for (dy, c_row) in c_band.chunks_exact_mut(width).enumerate() {
                let y = y_start + dy;
                let row_off = y * width;
                let up_off = y.saturating_sub(1) * width;
                let dn_off = (y + 1).min(height - 1) * width;
                for (x, cur) in c_row.iter_mut().enumerate() {
                    let a = cur[3];
                    if a <= 1e-4 {
                        continue;
                    }
                    let w = wet_ref[row_off + x];
                    let left = wet_ref[row_off + x.saturating_sub(1)];
                    let right = wet_ref[row_off + (x + 1).min(width - 1)];
                    let up = wet_ref[up_off + x];
                    let down = wet_ref[dn_off + x];
                    let min_neighbor_wet = left.min(right).min(up).min(down);
                    let dry_edge = (w - min_neighbor_wet).clamp(0.0, 1.0);

                    if w > 0.04 && dry_edge > 0.05 {
                        let edge_f = (dry_edge * backrun * BACKRUN_EDGE_STRENGTH).clamp(0.0, 0.72);
                        let inv_a = 1.0 / a;
                        let dark_mul = 1.0 - edge_f * 0.42;
                        let straight = [
                            (cur[0] * inv_a * dark_mul).clamp(0.0, 1.0),
                            (cur[1] * inv_a * dark_mul).clamp(0.0, 1.0),
                            (cur[2] * inv_a * dark_mul).clamp(0.0, 1.0),
                        ];
                        let next_a = if lock_alpha {
                            a
                        } else {
                            (a + (1.0 - a) * edge_f * 0.28).clamp(0.0, 1.0)
                        };
                        *cur = [
                            (straight[0] * next_a).clamp(0.0, next_a),
                            (straight[1] * next_a).clamp(0.0, next_a),
                            (straight[2] * next_a).clamp(0.0, next_a),
                            next_a,
                        ];
                    } else if w > 0.25 && dry_edge < 0.02 && !lock_alpha {
                        let center_f = (1.0 - BACKRUN_CENTER_DILUTE * backrun * w).clamp(0.85, 1.0);
                        let next_a = (a * center_f).clamp(0.0, 1.0);
                        *cur = [
                            (cur[0] * center_f).clamp(0.0, next_a),
                            (cur[1] * center_f).clamp(0.0, next_a),
                            (cur[2] * center_f).clamp(0.0, next_a),
                            next_a,
                        ];
                    }
                }
            }
        };
        if threads > 1 {
            let band_rows = height.div_ceil(threads);
            let wet_ref = &wet_snap;
            std::thread::scope(|s| {
                for (band_idx, c_band) in color[..len].chunks_mut(band_rows * width).enumerate() {
                    let y_start = band_idx * band_rows;
                    s.spawn(move || backrun_band(y_start, c_band, wet_ref));
                }
            });
        } else {
            backrun_band(0, &mut color[..len], &wet_snap);
        }
    }
}

/// Runs watercolor diffusion, granulation, and backrun simulation across `roi` in sparse tile maps
/// using the pure-Rust CPU solver.
#[allow(clippy::too_many_arguments)]
pub fn diffuse_watercolor_tiles<FC, FM>(
    color_tiles: &mut HashMap<TileCoord, TileBuffer>,
    media_tiles: &mut HashMap<TileCoord, TileBuffer>,
    base_color: &FC,
    base_media: &FM,
    roi: RectU32,
    canvas_size: (u32, u32),
    params: &MediaPhysicsParams,
    custom_tex: Option<&CustomBrushTexture>,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
    touched_color: &mut HashSet<TileCoord>,
    touched_media: &mut HashSet<TileCoord>,
) where
    FC: Fn(TileCoord) -> Option<TileBuffer>,
    FM: Fn(TileCoord) -> Option<TileBuffer>,
{
    diffuse_watercolor_tiles_with_solver(
        color_tiles,
        media_tiles,
        base_color,
        base_media,
        roi,
        canvas_size,
        params,
        custom_tex,
        lock_alpha,
        selection,
        touched_color,
        touched_media,
        diffuse_watercolor_buffers,
    );
}

/// Maximum interior chunk dimension (in pixels) for [`diffuse_watercolor_tiles_with_solver`]
/// so large ROIs stay within CPU memory and GPU storage-buffer binding limits.
pub const MAX_DIFFUSION_CHUNK_DIM: u32 = 512;

/// Runs watercolor diffusion across `roi` in sparse tile maps, delegating the flat-buffer solver
/// (e.g. CPU [`diffuse_watercolor_buffers`] or GPU `GpuEngine::diffuse_watercolor_buffers`).
#[allow(clippy::too_many_arguments)]
pub fn diffuse_watercolor_tiles_with_solver<FC, FM, S>(
    color_tiles: &mut HashMap<TileCoord, TileBuffer>,
    media_tiles: &mut HashMap<TileCoord, TileBuffer>,
    base_color: &FC,
    base_media: &FM,
    roi: RectU32,
    canvas_size: (u32, u32),
    params: &MediaPhysicsParams,
    custom_tex: Option<&CustomBrushTexture>,
    lock_alpha: bool,
    selection: Option<&SelectionMask>,
    touched_color: &mut HashSet<TileCoord>,
    touched_media: &mut HashSet<TileCoord>,
    mut solver: S,
) where
    FC: Fn(TileCoord) -> Option<TileBuffer>,
    FM: Fn(TileCoord) -> Option<TileBuffer>,
    S: FnMut(&mut [[f32; 4]], &mut [f32], &[f32], usize, usize, &MediaPhysicsParams, bool),
{
    if !params.is_watercolor_active()
        || roi.width == 0
        || roi.height == 0
        || canvas_size.0 == 0
        || canvas_size.1 == 0
        || (params.water_diffusion <= 1e-4
            && params.granulation <= 1e-4
            && params.backrun_strength <= 1e-4)
    {
        return;
    }

    let steps = diffusion_step_count(params.water_diffusion);
    let spread_pad = (steps as u32).min(8);
    let halo = (steps as u32 + 2).min(10);
    let region_x0 = roi.x.saturating_sub(spread_pad).min(canvas_size.0);
    let region_y0 = roi.y.saturating_sub(spread_pad).min(canvas_size.1);
    let region_x1 = roi
        .x
        .saturating_add(roi.width)
        .saturating_add(spread_pad)
        .min(canvas_size.0);
    let region_y1 = roi
        .y
        .saturating_add(roi.height)
        .saturating_add(spread_pad)
        .min(canvas_size.1);
    if region_x0 >= region_x1 || region_y0 >= region_y1 {
        return;
    }

    let tile_size_u = TILE_SIZE;
    let multi_chunk = (region_x1 - region_x0) > MAX_DIFFUSION_CHUNK_DIM
        || (region_y1 - region_y0) > MAX_DIFFUSION_CHUNK_DIM;

    // When multiple chunks are needed, snapshot overlapping pre-diffusion tiles so adjacent
    // chunk halos read an immutable pre-chunk state and produce order-independent results.
    let mut color_snap = None;
    let mut media_snap = None;
    if multi_chunk {
        let sx0 = region_x0.saturating_sub(halo).min(canvas_size.0);
        let sy0 = region_y0.saturating_sub(halo).min(canvas_size.1);
        let sx1 = region_x1.saturating_add(halo).min(canvas_size.0);
        let sy1 = region_y1.saturating_add(halo).min(canvas_size.1);
        let mut c_snap = HashMap::new();
        let mut m_snap = HashMap::new();
        if sx0 < sx1 && sy0 < sy1 {
            let s_min_tx = (sx0 / tile_size_u) as i32;
            let s_max_tx = ((sx1 - 1) / tile_size_u) as i32;
            let s_min_ty = (sy0 / tile_size_u) as i32;
            let s_max_ty = ((sy1 - 1) / tile_size_u) as i32;
            for ty in s_min_ty..=s_max_ty {
                for tx in s_min_tx..=s_max_tx {
                    let coord = TileCoord { x: tx, y: ty };
                    if let Some(t) = color_tiles.get(&coord) {
                        c_snap.insert(coord, t.clone());
                    }
                    if let Some(t) = media_tiles.get(&coord) {
                        m_snap.insert(coord, t.clone());
                    }
                }
            }
        }
        color_snap = Some(c_snap);
        media_snap = Some(m_snap);
    }

    let mut iy0 = region_y0;
    while iy0 < region_y1 {
        let iy1 = (iy0 + MAX_DIFFUSION_CHUNK_DIM).min(region_y1);
        let mut ix0 = region_x0;
        while ix0 < region_x1 {
            let ix1 = (ix0 + MAX_DIFFUSION_CHUNK_DIM).min(region_x1);

            let hx0 = ix0.saturating_sub(halo).min(canvas_size.0);
            let hy0 = iy0.saturating_sub(halo).min(canvas_size.1);
            let hx1 = ix1.saturating_add(halo).min(canvas_size.0);
            let hy1 = iy1.saturating_add(halo).min(canvas_size.1);
            let hw = (hx1 - hx0) as usize;
            let hh = (hy1 - hy0) as usize;
            let hlen = hw * hh;

            let mut color_buf = vec![[0.0_f32; 4]; hlen];
            let mut wet_buf = vec![0.0_f32; hlen];
            let mut paper_buf = vec![0.0_f32; hlen];

            let h_min_tx = (hx0 / tile_size_u) as i32;
            let h_max_tx = ((hx1 - 1) / tile_size_u) as i32;
            let h_min_ty = (hy0 / tile_size_u) as i32;
            let h_max_ty = ((hy1 - 1) / tile_size_u) as i32;

            // Sample existing color, wetness, and paper height across the chunk halo.
            let c_read_map = color_snap.as_ref().unwrap_or(color_tiles);
            let m_read_map = media_snap.as_ref().unwrap_or(media_tiles);
            for ty in h_min_ty..=h_max_ty {
                for tx in h_min_tx..=h_max_tx {
                    let coord = TileCoord { x: tx, y: ty };
                    let (ox, oy) = coord.pixel_origin();
                    let rx0 = hx0.max(ox as u32);
                    let rx1 = hx1.min(ox as u32 + tile_size_u);
                    let ry0 = hy0.max(oy as u32);
                    let ry1 = hy1.min(oy as u32 + tile_size_u);

                    let c_borrowed = c_read_map.get(&coord);
                    let c_base = if c_borrowed.is_none() {
                        base_color(coord)
                    } else {
                        None
                    };
                    let c_tile = c_borrowed.or(c_base.as_ref());

                    let m_borrowed = m_read_map.get(&coord);
                    let m_base = if m_borrowed.is_none() {
                        base_media(coord)
                    } else {
                        None
                    };
                    let m_tile = m_borrowed.or(m_base.as_ref());

                    for doc_y in ry0..ry1 {
                        let ly = doc_y - oy as u32;
                        let row_off = (doc_y - hy0) as usize * hw;
                        for doc_x in rx0..rx1 {
                            let lx = doc_x - ox as u32;
                            let idx = row_off + (doc_x - hx0) as usize;

                            if let Some(ct) = c_tile {
                                let px = ct.get_pixel(lx, ly);
                                color_buf[idx] = [
                                    u16_to_f32(px[0]),
                                    u16_to_f32(px[1]),
                                    u16_to_f32(px[2]),
                                    u16_to_f32(px[3]),
                                ];
                            }
                            if let Some(mt) = m_tile {
                                let px = mt.get_pixel(lx, ly);
                                wet_buf[idx] = u16_to_f32(px[MEDIA_CH_WETNESS]);
                            }
                            paper_buf[idx] = sample_paper_height(
                                doc_x as i32,
                                doc_y as i32,
                                params.texture_kind,
                                params.texture_scale,
                                custom_tex,
                            );
                        }
                    }
                }
            }

            let orig_color = color_buf.clone();
            let orig_wet = wet_buf.clone();

            solver(
                &mut color_buf,
                &mut wet_buf,
                &paper_buf,
                hw,
                hh,
                params,
                lock_alpha,
            );

            // Write modified color & media pixels back ONLY for the chunk interior [ix0..ix1, iy0..iy1].
            let i_min_tx = (ix0 / tile_size_u) as i32;
            let i_max_tx = ((ix1 - 1) / tile_size_u) as i32;
            let i_min_ty = (iy0 / tile_size_u) as i32;
            let i_max_ty = ((iy1 - 1) / tile_size_u) as i32;

            for ty in i_min_ty..=i_max_ty {
                for tx in i_min_tx..=i_max_tx {
                    let coord = TileCoord { x: tx, y: ty };
                    let (ox, oy) = coord.pixel_origin();
                    let rx0 = ix0.max(ox as u32);
                    let rx1 = ix1.min(ox as u32 + tile_size_u);
                    let ry0 = iy0.max(oy as u32);
                    let ry1 = iy1.min(oy as u32 + tile_size_u);

                    let mut color_changed_pixels = false;
                    let mut media_changed_pixels = false;
                    for doc_y in ry0..ry1 {
                        let row_off = (doc_y - hy0) as usize * hw;
                        for doc_x in rx0..rx1 {
                            let idx = row_off + (doc_x - hx0) as usize;
                            let sel =
                                selection.map_or(1.0, |m| m.alpha_at(doc_x as i32, doc_y as i32));
                            if sel <= 0.0 {
                                continue;
                            }
                            if color_buf[idx] != orig_color[idx] {
                                color_changed_pixels = true;
                            }
                            if !(lock_alpha && orig_color[idx][3] <= 1e-4)
                                && (wet_buf[idx] - orig_wet[idx]).abs() > 1e-6
                            {
                                media_changed_pixels = true;
                            }
                        }
                    }

                    if color_changed_pixels {
                        let in_map = color_tiles.contains_key(&coord);
                        let mut c_owned = if in_map {
                            None
                        } else {
                            Some(base_color(coord).unwrap_or_default())
                        };
                        let c_tile = if let Some(existing) = color_tiles.get_mut(&coord) {
                            existing
                        } else if let Some(ref mut owned) = c_owned {
                            owned
                        } else {
                            continue;
                        };

                        let mut tile_dirty = false;
                        for doc_y in ry0..ry1 {
                            let ly = doc_y - oy as u32;
                            let row_off = (doc_y - hy0) as usize * hw;
                            for doc_x in rx0..rx1 {
                                let lx = doc_x - ox as u32;
                                let idx = row_off + (doc_x - hx0) as usize;
                                let sel = selection
                                    .map_or(1.0, |m| m.alpha_at(doc_x as i32, doc_y as i32));
                                if sel <= 0.0 {
                                    continue;
                                }
                                let oc = orig_color[idx];
                                let nc = color_buf[idx];
                                if oc == nc {
                                    continue;
                                }
                                let blended = if sel >= 1.0 - 1e-5 {
                                    nc
                                } else {
                                    let inv_s = 1.0 - sel;
                                    [
                                        oc[0] * inv_s + nc[0] * sel,
                                        oc[1] * inv_s + nc[1] * sel,
                                        oc[2] * inv_s + nc[2] * sel,
                                        oc[3] * inv_s + nc[3] * sel,
                                    ]
                                };
                                let next_a_u16 = f32_to_u16(blended[3]);
                                let next_px = [
                                    f32_to_u16(blended[0]).min(next_a_u16),
                                    f32_to_u16(blended[1]).min(next_a_u16),
                                    f32_to_u16(blended[2]).min(next_a_u16),
                                    next_a_u16,
                                ];
                                if next_px != c_tile.get_pixel(lx, ly) {
                                    c_tile.set_pixel(lx, ly, next_px);
                                    tile_dirty = true;
                                }
                            }
                        }
                        if tile_dirty {
                            if let Some(owned) = c_owned {
                                color_tiles.insert(coord, owned);
                            }
                            touched_color.insert(coord);
                        }
                    }

                    if media_changed_pixels {
                        let in_map = media_tiles.contains_key(&coord);
                        let mut m_owned = if in_map {
                            None
                        } else {
                            Some(base_media(coord).unwrap_or_default())
                        };
                        let m_tile = if let Some(existing) = media_tiles.get_mut(&coord) {
                            existing
                        } else if let Some(ref mut owned) = m_owned {
                            owned
                        } else {
                            continue;
                        };

                        let mut tile_dirty = false;
                        for doc_y in ry0..ry1 {
                            let ly = doc_y - oy as u32;
                            let row_off = (doc_y - hy0) as usize * hw;
                            for doc_x in rx0..rx1 {
                                let lx = doc_x - ox as u32;
                                let idx = row_off + (doc_x - hx0) as usize;
                                if lock_alpha && orig_color[idx][3] <= 1e-4 {
                                    continue;
                                }
                                let sel = selection
                                    .map_or(1.0, |m| m.alpha_at(doc_x as i32, doc_y as i32));
                                if sel <= 0.0 {
                                    continue;
                                }
                                let ow = orig_wet[idx];
                                let nw = wet_buf[idx];
                                if (nw - ow).abs() <= 1e-6 {
                                    continue;
                                }
                                let blended_w = if sel >= 1.0 - 1e-5 {
                                    nw
                                } else {
                                    ow * (1.0 - sel) + nw * sel
                                };
                                let old_px = m_tile.get_pixel(lx, ly);
                                let h_u16 = old_px[MEDIA_CH_HEIGHT];
                                let w_u16 = f32_to_u16(blended_w);
                                let g_u16 = old_px[MEDIA_CH_GLOSS];
                                let p_u16 = h_u16.max(w_u16);
                                let next_px = [h_u16, w_u16, g_u16, p_u16];
                                if next_px != old_px {
                                    m_tile.set_pixel(lx, ly, next_px);
                                    tile_dirty = true;
                                }
                            }
                        }
                        if tile_dirty {
                            if let Some(owned) = m_owned {
                                media_tiles.insert(coord, owned);
                            }
                            touched_media.insert(coord);
                        }
                    }
                }
            }

            ix0 = ix1;
        }
        iy0 = iy1;
    }
}

/// Dries a media tile by zeroing wetness (`MEDIA_CH_WETNESS`), recomputing `MEDIA_CH_PRESENCE`
/// from impasto height, and returning `None` when the dried tile is completely empty.
#[must_use]
pub fn dry_media_tile_buffer(buf: &TileBuffer) -> Option<TileBuffer> {
    let mut dried = buf.clone();
    let mut any_non_zero = false;
    for px in dried.as_pixels_mut() {
        let h = px[MEDIA_CH_HEIGHT];
        px[MEDIA_CH_WETNESS] = 0;
        if h == 0 {
            px[MEDIA_CH_GLOSS] = 0;
            px[MEDIA_CH_PRESENCE] = 0;
        } else {
            px[MEDIA_CH_PRESENCE] = h;
            any_non_zero = true;
        }
    }
    any_non_zero.then_some(dried)
}
