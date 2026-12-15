use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use saier_scene::{
    apply_impasto_relief_to_buffer, composite_roi, composite_roi_with_media_override, f32_to_u16,
    u16_to_f32, Affine2D, BlendMode, ColorProfile, DocumentSnapshot, ImpastoLighting, NodeContent,
    NodeId, Rect, RectU32, SceneNode, SemanticMeta, TileBuffer, TileCoord, TileId, TilePool,
    DEFAULT_WATERCOLOR_FRINGE_RADIUS, MEDIA_CH_GLOSS, MEDIA_CH_HEIGHT, MEDIA_CH_PRESENCE,
    MEDIA_CH_WETNESS, TILE_SIZE,
};

fn make_raster_snapshot(
    width: u32,
    height: u32,
    color_tiles: BTreeMap<TileCoord, TileId>,
    media_tiles: Option<BTreeMap<TileCoord, TileId>>,
    lighting: ImpastoLighting,
) -> DocumentSnapshot {
    let mut snap = DocumentSnapshot::new_empty(width, height, ColorProfile::default());
    snap.impasto_lighting = lighting;
    let mut nodes = (*snap.nodes).clone();
    let mut root = (*nodes[&NodeId(0)]).clone();
    root.children = vec![NodeId(1)];
    nodes.insert(NodeId(0), Arc::new(root));
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "Impasto".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds: Rect::EMPTY,
            mask_tiles: None,
            media_tiles: media_tiles.map(Arc::new),
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta::default(),
            content: NodeContent::Raster {
                tiles: Arc::new(color_tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);
    snap
}

#[test]
fn impasto_lighting_sanitization_and_light_direction() {
    let def = ImpastoLighting::default();
    assert!(def.enabled);
    assert!((def.azimuth_deg - 315.0).abs() < 1e-6);
    assert!((def.elevation_deg - 42.0).abs() < 1e-6);
    assert!((def.strength - 1.0).abs() < 1e-6);
    assert!((def.specular - 0.65).abs() < 1e-6);
    assert!(def.is_active());

    let dirty = ImpastoLighting {
        enabled: true,
        azimuth_deg: -45.0,
        elevation_deg: 2.0,
        strength: 9.5,
        specular: -1.0,
    }
    .sanitized();
    assert!((dirty.azimuth_deg - 315.0).abs() < 1e-5);
    assert!((dirty.elevation_deg - 10.0).abs() < 1e-5);
    assert!((dirty.strength - 3.0).abs() < 1e-5);
    assert!((dirty.specular - 0.0).abs() < 1e-5);

    let nan_sanitized = ImpastoLighting {
        enabled: false,
        azimuth_deg: f32::NAN,
        elevation_deg: f32::INFINITY,
        strength: f32::NEG_INFINITY,
        specular: f32::NAN,
    }
    .sanitized();
    assert!(!nan_sanitized.enabled);
    assert!(!nan_sanitized.is_active());
    assert!((nan_sanitized.azimuth_deg - 315.0).abs() < 1e-5);
    assert!((nan_sanitized.elevation_deg - 42.0).abs() < 1e-5);
    assert!((nan_sanitized.strength - 1.0).abs() < 1e-5);
    assert!((nan_sanitized.specular - 0.65).abs() < 1e-5);

    let inactive = ImpastoLighting {
        enabled: true,
        strength: 0.0,
        ..Default::default()
    };
    assert!(!inactive.is_active());

    let dir = def.light_direction();
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    assert!((len - 1.0).abs() < 1e-5);
    let az = 315.0_f32.to_radians();
    let el = 42.0_f32.to_radians();
    assert!((dir[0] - az.cos() * el.cos()).abs() < 1e-5);
    assert!((dir[1] - az.sin() * el.cos()).abs() < 1e-5);
    assert!((dir[2] - el.sin()).abs() < 1e-5);
}

#[test]
fn apply_impasto_relief_flat_zero_shift_and_zero_alpha_invariant() {
    let w = 16usize;
    let h = 16usize;
    let mut buf = vec![[0.4_f32, 0.25, 0.15, 0.8]; w * h];
    // Leave pixel (0, 0) and border row/col transparent.
    buf[..w].fill([0.0; 4]);
    let original = buf.clone();

    // Uniform height across all pixels -> zero Sobel gradient -> exact 0 color shift.
    let flat_height = vec![0.6_f32; (w + 2) * (h + 2)];
    let gloss = vec![0.8_f32; w * h];
    apply_impasto_relief_to_buffer(
        &mut buf,
        w,
        h,
        &flat_height,
        &gloss,
        ImpastoLighting::default(),
    );
    assert_eq!(buf, original);

    // Steep slope on transparent pixels must keep zero-alpha pixels at [0; 4].
    let mut sloped_height = vec![0.0_f32; w * h];
    for y in 0..h {
        for x in 0..w {
            sloped_height[y * w + x] = (x as f32) / ((w - 1) as f32);
        }
    }
    let mut alpha_buf = vec![[0.0_f32; 4]; w * h];
    alpha_buf[8 * w + 8] = [0.5, 0.5, 0.5, 1.0];
    apply_impasto_relief_to_buffer(
        &mut alpha_buf,
        w,
        h,
        &sloped_height,
        &gloss,
        ImpastoLighting::default(),
    );
    for (idx, px) in alpha_buf.iter().enumerate() {
        if idx != 8 * w + 8 {
            assert_eq!(*px, [0.0; 4]);
        }
    }
}

#[test]
fn apply_impasto_relief_directional_ridge_and_azimuth_flip() {
    let w = 32usize;
    let h = 32usize;
    let base_pixel = [0.35_f32, 0.35, 0.35, 1.0];
    let mut height_map = vec![0.0_f32; w * h];
    let gloss_map = vec![0.5_f32; w * h];

    // Smooth cone centered at (16, 16) with radius 10.
    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - 16.0;
            let dy = y as f32 - 16.0;
            let dist = (dx * dx + dy * dy).sqrt();
            height_map[y * w + x] = (1.0 - dist / 10.0).clamp(0.0, 1.0);
        }
    }

    // 1. Top-left light in canvas coords (225 deg: lx < 0, ly < 0) brightens top-left slope (12, 12)
    //    and darkens bottom-right slope (20, 20).
    let mut buf_tl = vec![base_pixel; w * h];
    apply_impasto_relief_to_buffer(
        &mut buf_tl,
        w,
        h,
        &height_map,
        &gloss_map,
        ImpastoLighting {
            azimuth_deg: 225.0,
            ..Default::default()
        },
    );
    let tl_luma = buf_tl[12 * w + 12][0];
    let br_luma = buf_tl[20 * w + 20][0];
    assert!(
        tl_luma > base_pixel[0] && br_luma < base_pixel[0],
        "225 deg light should brighten top-left slope ({tl_luma}) and darken bottom-right ({br_luma})"
    );

    // 2. Default 315 deg vs flipped 135 deg must invert bright/dark opposing slopes.
    let mut buf_315 = vec![base_pixel; w * h];
    apply_impasto_relief_to_buffer(
        &mut buf_315,
        w,
        h,
        &height_map,
        &gloss_map,
        ImpastoLighting {
            azimuth_deg: 315.0,
            ..Default::default()
        },
    );
    let mut buf_135 = vec![base_pixel; w * h];
    apply_impasto_relief_to_buffer(
        &mut buf_135,
        w,
        h,
        &height_map,
        &gloss_map,
        ImpastoLighting {
            azimuth_deg: 135.0,
            ..Default::default()
        },
    );
    // Slope at (20, 12) faces (+X, -Y) == 315 deg; slope at (12, 20) faces (-X, +Y) == 135 deg.
    assert!(
        buf_315[12 * w + 20][0] > base_pixel[0] && buf_315[20 * w + 12][0] < base_pixel[0],
        "315 deg should brighten (+X,-Y) slope and darken (-X,+Y) slope"
    );
    assert!(
        buf_135[20 * w + 12][0] > base_pixel[0] && buf_135[12 * w + 20][0] < base_pixel[0],
        "135 deg should flip bright and dark sides"
    );
    assert!((buf_315[12 * w + 20][0] - buf_135[20 * w + 12][0]).abs() < 1e-4);
}

#[test]
fn compositor_impasto_cross_tile_boundary_has_zero_seam_and_live_ids_include_media_tiles() {
    let mut pool = TilePool::new();

    // Solid mid-gray paint across tiles (0, 0) and (1, 0) in a 512x256 document.
    let mut color_t0 = TileBuffer::new_empty();
    let mut color_t1 = TileBuffer::new_empty();
    let mut media_t0 = TileBuffer::new_empty();
    let mut media_t1 = TileBuffer::new_empty();

    for y in 0..TILE_SIZE {
        for x in 0..TILE_SIZE {
            let px = [f32_to_u16(0.4), f32_to_u16(0.4), f32_to_u16(0.4), u16::MAX];
            color_t0.set_pixel(x, y, px);
            color_t1.set_pixel(x, y, px);

            // Continuous ramp across x = 240..272 spanning the 256px boundary.
            let gx0 = x as f32;
            let h0 = ((gx0 - 240.0) / 32.0).clamp(0.0, 1.0);
            if h0 > 0.0 {
                let h0_u16 = f32_to_u16(h0);
                media_t0.set_pixel(x, y, [h0_u16, 0, f32_to_u16(0.7), h0_u16]);
            }

            let gx1 = (TILE_SIZE + x) as f32;
            let h1 = ((gx1 - 240.0) / 32.0).clamp(0.0, 1.0);
            if h1 > 0.0 {
                let h1_u16 = f32_to_u16(h1);
                media_t1.set_pixel(x, y, [h1_u16, 0, f32_to_u16(0.7), h1_u16]);
            }
        }
    }
    assert_eq!(MEDIA_CH_HEIGHT, 0);
    assert_eq!(MEDIA_CH_WETNESS, 1);
    assert_eq!(MEDIA_CH_GLOSS, 2);
    assert_eq!(MEDIA_CH_PRESENCE, 3);
    assert!(u16_to_f32(media_t0.get_pixel(255, 16)[MEDIA_CH_HEIGHT]) > 0.4);

    let c_tid0 = pool.insert(color_t0).unwrap();
    let c_tid1 = pool.insert(color_t1).unwrap();
    let m_tid0 = pool.insert(media_t0).unwrap();
    let m_tid1 = pool.insert(media_t1).unwrap();

    let mut color_tiles = BTreeMap::new();
    color_tiles.insert(TileCoord { x: 0, y: 0 }, c_tid0);
    color_tiles.insert(TileCoord { x: 1, y: 0 }, c_tid1);

    let mut media_tiles = BTreeMap::new();
    media_tiles.insert(TileCoord { x: 0, y: 0 }, m_tid0);
    media_tiles.insert(TileCoord { x: 1, y: 0 }, m_tid1);

    let snap = make_raster_snapshot(
        512,
        256,
        color_tiles.clone(),
        Some(media_tiles),
        ImpastoLighting {
            enabled: true,
            azimuth_deg: 180.0, // from -X left, facing right-rising ramp
            elevation_deg: 35.0,
            strength: 1.5,
            specular: 0.8,
        },
    );

    // 1. collect_live_tile_ids and collect_tile_arcs include media_tiles.
    let mut live_ids = HashSet::new();
    snap.collect_live_tile_ids(&mut live_ids);
    assert!(live_ids.contains(&m_tid0));
    assert!(live_ids.contains(&m_tid1));
    assert_eq!(live_ids.len(), 4);
    let arcs = snap.collect_tile_arcs(&pool);
    assert!(arcs.contains_key(&m_tid0));
    assert!(arcs.contains_key(&m_tid1));

    // 2. Full ROI spanning x=240..272 matches stitched left (240..256) + right (256..272) bit-for-bit.
    let full_roi = composite_roi(&snap, &pool, RectU32::new(240, 8, 32, 16));
    let left_roi = composite_roi(&snap, &pool, RectU32::new(240, 8, 16, 16));
    let right_roi = composite_roi(&snap, &pool, RectU32::new(256, 8, 16, 16));

    for row in 0..16usize {
        let full_row = &full_roi[row * 32 * 4..(row + 1) * 32 * 4];
        let left_row = &left_roi[row * 16 * 4..(row + 1) * 16 * 4];
        let right_row = &right_roi[row * 16 * 4..(row + 1) * 16 * 4];
        assert_eq!(
            &full_row[..16 * 4],
            left_row,
            "tile seam mismatch on left half at row {row}"
        );
        assert_eq!(
            &full_row[16 * 4..],
            right_row,
            "tile seam mismatch on right half at row {row}"
        );
    }

    // 3. composite_roi_with_media_override shades even when node.media_tiles is None.
    let snap_no_media = make_raster_snapshot(
        512,
        256,
        color_tiles,
        None,
        ImpastoLighting {
            enabled: true,
            azimuth_deg: 180.0,
            elevation_deg: 35.0,
            strength: 1.5,
            specular: 0.8,
        },
    );
    let mut ov_media = TileBuffer::new_empty();
    for y in 0..32u32 {
        for x in 0..32u32 {
            let h = (x as f32 / 31.0).clamp(0.0, 1.0);
            let hu = f32_to_u16(h);
            ov_media.set_pixel(x, y, [hu, 0, f32_to_u16(0.5), hu]);
        }
    }
    let mut ov_map = HashMap::new();
    ov_map.insert(TileCoord { x: 0, y: 0 }, ov_media);
    let plain = composite_roi(&snap_no_media, &pool, RectU32::new(8, 8, 16, 16));
    let shaded = composite_roi_with_media_override(
        &snap_no_media,
        &pool,
        RectU32::new(8, 8, 16, 16),
        None,
        None,
        Some((NodeId(1), &ov_map)),
    );
    assert_ne!(plain, shaded);
}

#[test]
fn wetness_only_media_tiles_skip_impasto_relief() {
    let mut pool = TilePool::new();
    let mut color_t = TileBuffer::new_empty();
    let mut wet_media_t = TileBuffer::new_empty();

    for y in 0..64u32 {
        for x in 0..64u32 {
            color_t.set_pixel(
                x,
                y,
                [
                    f32_to_u16(0.45),
                    f32_to_u16(0.35),
                    f32_to_u16(0.25),
                    u16::MAX,
                ],
            );
            // Varying wetness & presence across the tile, but ZERO height and gloss.
            let wet = ((x + y) as f32 / 126.0).clamp(0.0, 1.0);
            let wet_u16 = f32_to_u16(wet);
            wet_media_t.set_pixel(x, y, [0, wet_u16, 0, wet_u16]);
        }
    }

    let c_tid = pool.insert(color_t).unwrap();
    let m_tid = pool.insert(wet_media_t).unwrap();

    let mut color_tiles = BTreeMap::new();
    color_tiles.insert(TileCoord { x: 0, y: 0 }, c_tid);
    let mut media_tiles = BTreeMap::new();
    media_tiles.insert(TileCoord { x: 0, y: 0 }, m_tid);

    let lighting = ImpastoLighting {
        enabled: true,
        azimuth_deg: 225.0,
        elevation_deg: 35.0,
        strength: 2.0,
        specular: 1.0,
    };

    let snap_no_media = make_raster_snapshot(256, 256, color_tiles.clone(), None, lighting);
    let snap_wet_only = make_raster_snapshot(256, 256, color_tiles, Some(media_tiles), lighting);

    let roi = RectU32::new(0, 0, 64, 64);
    let out_no_media = composite_roi(&snap_no_media, &pool, roi);
    let out_wet_only = composite_roi(&snap_wet_only, &pool, roi);
    assert_eq!(out_no_media, out_wet_only);

    // Also verify transformed wetness-only layer produces zero change.
    let mut snap_xform_no_media = snap_no_media;
    let mut nodes_a = (*snap_xform_no_media.nodes).clone();
    Arc::make_mut(nodes_a.get_mut(&NodeId(1)).unwrap()).transform =
        Affine2D([1.0, 0.0, 0.0, 1.0, 0.5, 0.25]);
    snap_xform_no_media.nodes = Arc::new(nodes_a);

    let mut snap_xform_wet = snap_wet_only;
    let mut nodes_b = (*snap_xform_wet.nodes).clone();
    Arc::make_mut(nodes_b.get_mut(&NodeId(1)).unwrap()).transform =
        Affine2D([1.0, 0.0, 0.0, 1.0, 0.5, 0.25]);
    snap_xform_wet.nodes = Arc::new(nodes_b);

    assert_eq!(
        composite_roi(&snap_xform_no_media, &pool, roi),
        composite_roi(&snap_xform_wet, &pool, roi)
    );
}

#[test]
fn transformed_impasto_layer_samples_smoothly() {
    let mut pool = TilePool::new();
    let mut color_t = TileBuffer::new_empty();
    let mut media_t = TileBuffer::new_empty();

    // Smooth linear height ramp in X on a uniform gray layer.
    for y in 0..64u32 {
        for x in 0..64u32 {
            color_t.set_pixel(
                x,
                y,
                [f32_to_u16(0.4), f32_to_u16(0.4), f32_to_u16(0.4), u16::MAX],
            );
            let h = (x as f32 / 63.0).clamp(0.0, 1.0);
            let hu = f32_to_u16(h);
            media_t.set_pixel(x, y, [hu, 0, f32_to_u16(0.5), hu]);
        }
    }

    let c_tid = pool.insert(color_t).unwrap();
    let m_tid = pool.insert(media_t).unwrap();
    let mut color_tiles = BTreeMap::new();
    color_tiles.insert(TileCoord { x: 0, y: 0 }, c_tid);
    let mut media_tiles = BTreeMap::new();
    media_tiles.insert(TileCoord { x: 0, y: 0 }, m_tid);

    let mut snap = make_raster_snapshot(
        256,
        256,
        color_tiles,
        Some(media_tiles),
        ImpastoLighting {
            enabled: true,
            azimuth_deg: 180.0,
            elevation_deg: 35.0,
            strength: 1.5,
            specular: 0.5,
        },
    );

    // Apply a 0.5px subpixel translation + slight rotation: bilinear sampling must keep
    // adjacent interior pixels smooth without stair-step normal spikes.
    let angle = 0.25_f32;
    let (s, c) = angle.sin_cos();
    let mut nodes = (*snap.nodes).clone();
    Arc::make_mut(nodes.get_mut(&NodeId(1)).unwrap()).transform =
        Affine2D([c, s, -s, c, 12.5, 4.25]);
    snap.nodes = Arc::new(nodes);

    let out = composite_roi(&snap, &pool, RectU32::new(20, 20, 24, 24));
    let mut max_step = 0u8;
    for y in 0..24usize {
        for x in 1..24usize {
            let a = out[(y * 24 + x - 1) * 4];
            let b = out[(y * 24 + x) * 4];
            max_step = max_step.max(a.abs_diff(b));
        }
    }
    assert!(
        max_step <= 8,
        "transformed impasto relief should sample smoothly without stair-step spikes (max_step={max_step})"
    );
}
