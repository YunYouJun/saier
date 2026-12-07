use crate::node::SceneNode;
use crate::snapshot::DocumentSnapshot;
use crate::tile::{linear_to_srgb_u8, u16_to_f32, TileBuffer, TileSource};
use crate::types::{BlendMode, NodeId, RectU32, TileCoord, TILE_SIZE};

/// Composites a region of interest from `snapshot` into straight sRGB RGBA8 bytes.
#[must_use]
pub fn composite_roi<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    roi: RectU32,
) -> Vec<u8> {
    composite_roi_with_grid(snapshot, pool, roi, None)
}

/// Composites a region of interest into straight sRGB RGBA8 bytes, optionally
/// drawing a 1px coordinate grid every `grid_step_px` document pixels for AI spatial alignment.
#[must_use]
pub fn composite_roi_with_grid<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    roi: RectU32,
    grid_step_px: Option<u32>,
) -> Vec<u8> {
    let pixel_count = (roi.width as usize) * (roi.height as usize);
    if pixel_count == 0 {
        return Vec::new();
    }

    let mut linear_acc = vec![[0.0_f32; 4]; pixel_count];
    composite_children(snapshot, pool, snapshot.root_id, roi, &mut linear_acc);

    let mut out = Vec::with_capacity(pixel_count * 4);
    for (idx, px) in linear_acc.into_iter().enumerate() {
        let alpha = px[3].clamp(0.0, 1.0);
        let (mut r, mut g, mut b, mut a) = if alpha > 1e-6 {
            (
                linear_to_srgb_u8(px[0] / alpha),
                linear_to_srgb_u8(px[1] / alpha),
                linear_to_srgb_u8(px[2] / alpha),
                (alpha * 255.0).round() as u8,
            )
        } else {
            (0, 0, 0, 0)
        };

        if let Some(step) = grid_step_px.filter(|&s| s > 0) {
            let local_x = (idx as u32) % roi.width;
            let local_y = (idx as u32) / roi.width;
            let doc_x = roi.x + local_x;
            let doc_y = roi.y + local_y;
            if doc_x.is_multiple_of(step) || doc_y.is_multiple_of(step) {
                // Subtle cyan-gray overlay line so underlying strokes remain readable.
                r = ((u16::from(r) * 3 + 96) / 4) as u8;
                g = ((u16::from(g) * 3 + 192) / 4) as u8;
                b = ((u16::from(b) * 3 + 224) / 4) as u8;
                a = a.max(128);
            }
        }

        out.push(r);
        out.push(g);
        out.push(b);
        out.push(a);
    }
    out
}

fn composite_children<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    parent_id: NodeId,
    roi: RectU32,
    acc: &mut [[f32; 4]],
) {
    let Some(parent) = snapshot.node(parent_id) else {
        return;
    };

    let mut clip_base_alpha: Option<Vec<f32>> = None;

    for &child_id in &parent.children {
        let Some(child) = snapshot.node(child_id) else {
            continue;
        };

        if !child.clipping_mask {
            if !child.visible || child.opacity <= 0.0 {
                clip_base_alpha = Some(vec![0.0; acc.len()]);
                continue;
            }
            let layer_buf = render_node_linear(snapshot, pool, child, roi);
            clip_base_alpha = Some(layer_buf.iter().map(|p| p[3]).collect());
            blend_buffer_onto(acc, &layer_buf, child.blend_mode, None);
        } else {
            if !child.visible || child.opacity <= 0.0 {
                continue;
            }
            let mask_alpha = match &clip_base_alpha {
                Some(alpha) => alpha.as_slice(),
                // Without a preceding non-clipping sibling, treat clipping as opaque no-op or invisible?
                // Mainstream tools fall back to normal visibility when there is no base layer below.
                None => {
                    let layer_buf = render_node_linear(snapshot, pool, child, roi);
                    blend_buffer_onto(acc, &layer_buf, child.blend_mode, None);
                    continue;
                }
            };
            let layer_buf = render_node_linear(snapshot, pool, child, roi);
            blend_buffer_onto(acc, &layer_buf, child.blend_mode, Some(mask_alpha));
        }
    }
}

fn render_node_linear<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    node: &SceneNode,
    roi: RectU32,
) -> Vec<[f32; 4]> {
    let pixel_count = (roi.width as usize) * (roi.height as usize);
    let mut buf = vec![[0.0_f32; 4]; pixel_count];
    let opacity = node.opacity.clamp(0.0, 1.0);
    if !node.visible || opacity <= 0.0 {
        return buf;
    }

    if let Some(tiles) = node.tiles() {
        sample_tiles_into_roi(tiles, pool, roi, opacity, &mut buf);
    } else if !node.children.is_empty() {
        composite_children(snapshot, pool, node.id, roi, &mut buf);
        if (opacity - 1.0).abs() > f32::EPSILON {
            for px in &mut buf {
                px[0] *= opacity;
                px[1] *= opacity;
                px[2] *= opacity;
                px[3] *= opacity;
            }
        }
    }
    buf
}

fn sample_tiles_into_roi<T: TileSource>(
    tiles: &std::collections::BTreeMap<TileCoord, crate::types::TileId>,
    pool: &T,
    roi: RectU32,
    opacity: f32,
    out: &mut [[f32; 4]],
) {
    if tiles.is_empty() {
        return;
    }

    let min_tx = (roi.x as i32).div_euclid(TILE_SIZE as i32);
    let max_tx = ((roi.x + roi.width - 1) as i32).div_euclid(TILE_SIZE as i32);
    let min_ty = (roi.y as i32).div_euclid(TILE_SIZE as i32);
    let max_ty = ((roi.y + roi.height - 1) as i32).div_euclid(TILE_SIZE as i32);

    for ty in min_ty..=max_ty {
        for tx in min_tx..=max_tx {
            let coord = TileCoord { x: tx, y: ty };
            let Some(tile_id) = tiles.get(&coord) else {
                continue;
            };
            let Some(tile) = pool.get_tile(*tile_id) else {
                continue;
            };
            blit_tile_to_roi(tile, coord, roi, opacity, out);
        }
    }
}

fn blit_tile_to_roi(
    tile: &TileBuffer,
    coord: TileCoord,
    roi: RectU32,
    opacity: f32,
    out: &mut [[f32; 4]],
) {
    let (ox, oy) = coord.pixel_origin();
    let tile_x0 = ox.max(roi.x as i32);
    let tile_y0 = oy.max(roi.y as i32);
    let tile_x1 = (ox + TILE_SIZE as i32).min((roi.x + roi.width) as i32);
    let tile_y1 = (oy + TILE_SIZE as i32).min((roi.y + roi.height) as i32);

    for doc_y in tile_y0..tile_y1 {
        let ly = (doc_y - oy) as u32;
        let roi_y = (doc_y - roi.y as i32) as usize;
        for doc_x in tile_x0..tile_x1 {
            let lx = (doc_x - ox) as u32;
            let roi_x = (doc_x - roi.x as i32) as usize;
            let px = tile.get_pixel(lx, ly);
            if px[3] == 0 {
                continue;
            }
            let idx = roi_y * (roi.width as usize) + roi_x;
            out[idx] = [
                u16_to_f32(px[0]) * opacity,
                u16_to_f32(px[1]) * opacity,
                u16_to_f32(px[2]) * opacity,
                u16_to_f32(px[3]) * opacity,
            ];
        }
    }
}

fn blend_buffer_onto(
    dst: &mut [[f32; 4]],
    src: &[[f32; 4]],
    mode: BlendMode,
    clip_mask_alpha: Option<&[f32]>,
) {
    for (idx, (d, &s_raw)) in dst.iter_mut().zip(src.iter()).enumerate() {
        let mask_a = clip_mask_alpha.map_or(1.0, |m| m[idx].clamp(0.0, 1.0));
        if mask_a <= 0.0 || s_raw[3] <= 0.0 {
            continue;
        }
        let s = [
            s_raw[0] * mask_a,
            s_raw[1] * mask_a,
            s_raw[2] * mask_a,
            s_raw[3] * mask_a,
        ];
        *d = blend_premul_pixel(*d, s, mode);
    }
}

pub fn blend_premul_pixel(dst: [f32; 4], src: [f32; 4], mode: BlendMode) -> [f32; 4] {
    let sa = src[3].clamp(0.0, 1.0);
    if sa <= 0.0 {
        return dst;
    }
    let da = dst[3].clamp(0.0, 1.0);

    match mode {
        BlendMode::Normal => {
            let inv_sa = 1.0 - sa;
            [
                src[0] + dst[0] * inv_sa,
                src[1] + dst[1] * inv_sa,
                src[2] + dst[2] * inv_sa,
                sa + da * inv_sa,
            ]
        }
        BlendMode::Erase => {
            let keep = 1.0 - sa;
            [dst[0] * keep, dst[1] * keep, dst[2] * keep, dst[3] * keep]
        }
        BlendMode::AddGlow => [
            (dst[0] + src[0]).min(1.0),
            (dst[1] + src[1]).min(1.0),
            (dst[2] + src[2]).min(1.0),
            (da + sa * (1.0 - da)).min(1.0),
        ],
        BlendMode::Multiply
        | BlendMode::Screen
        | BlendMode::Overlay
        | BlendMode::Darken
        | BlendMode::Lighten
        | BlendMode::ColorDodge
        | BlendMode::ColorBurn
        | BlendMode::LinearBurn
        | BlendMode::SoftLight
        | BlendMode::HardLight
        | BlendMode::ShadeShine => {
            // Unpremultiply for separable blend math, then re-composite with Porter-Duff.
            let sr = (src[0] / sa).clamp(0.0, 1.0);
            let sg = (src[1] / sa).clamp(0.0, 1.0);
            let sb = (src[2] / sa).clamp(0.0, 1.0);

            let (dr, dg, db) = if da > 1e-6 {
                (
                    (dst[0] / da).clamp(0.0, 1.0),
                    (dst[1] / da).clamp(0.0, 1.0),
                    (dst[2] / da).clamp(0.0, 1.0),
                )
            } else {
                (sr, sg, sb)
            };

            let blend_channel = |b: f32, s: f32| -> f32 {
                match mode {
                    BlendMode::Multiply => b * s,
                    BlendMode::Screen => 1.0 - (1.0 - b) * (1.0 - s),
                    BlendMode::Overlay => {
                        if b < 0.5 {
                            2.0 * b * s
                        } else {
                            1.0 - 2.0 * (1.0 - b) * (1.0 - s)
                        }
                    }
                    BlendMode::Darken => b.min(s),
                    BlendMode::Lighten => b.max(s),
                    BlendMode::LinearBurn => (b + s - 1.0).max(0.0),
                    BlendMode::ColorDodge => {
                        if s >= 0.9999 {
                            1.0
                        } else {
                            (b / (1.0 - s)).min(1.0)
                        }
                    }
                    BlendMode::ColorBurn => {
                        if s <= 0.0001 {
                            0.0
                        } else {
                            (1.0 - (1.0 - b) / s).max(0.0)
                        }
                    }
                    BlendMode::HardLight => {
                        if s < 0.5 {
                            2.0 * b * s
                        } else {
                            1.0 - 2.0 * (1.0 - b) * (1.0 - s)
                        }
                    }
                    BlendMode::SoftLight => ((1.0 - 2.0 * s) * b * b + 2.0 * s * b).clamp(0.0, 1.0),
                    BlendMode::ShadeShine => {
                        if s >= 0.5 {
                            (b + (2.0 * s - 1.0)).min(1.0)
                        } else {
                            (b * (2.0 * s)).max(0.0)
                        }
                    }
                    _ => s,
                }
            };

            let br = blend_channel(dr, sr);
            let bg = blend_channel(dg, sg);
            let bb = blend_channel(db, sb);

            let inv_sa = 1.0 - sa;
            let inv_da = 1.0 - da;
            // SVG/PDF compositing equation for premultiplied separable blend modes.
            let out_r = src[0] * inv_da + dst[0] * inv_sa + sa * da * br;
            let out_g = src[1] * inv_da + dst[1] * inv_sa + sa * da * bg;
            let out_b = src[2] * inv_da + dst[2] * inv_sa + sa * da * bb;
            let out_a = sa + da * inv_sa;
            [
                out_r.clamp(0.0, 1.0),
                out_g.clamp(0.0, 1.0),
                out_b.clamp(0.0, 1.0),
                out_a.clamp(0.0, 1.0),
            ]
        }
    }
}
