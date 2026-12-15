use std::collections::BTreeMap;
use std::sync::Arc;

use saier_scene::{
    compute_tile_bounds, smart_flood_fill, u16_to_f32, Affine2D, BlendMode, ColorProfile,
    DocumentSnapshot, FloodFillParams, NodeContent, NodeId, Rect, SceneNode, SemanticMeta,
    SemanticRole, TileBuffer, TileCoord, TilePool, DEFAULT_WATERCOLOR_FRINGE_RADIUS,
};

#[test]
fn reference_layer_smart_flood_fill_closes_gaps_without_leaking() {
    let mut pool = TilePool::new();
    let mut line_tile = TileBuffer::new_empty();

    // Draw a 60x60 box (x in 20..=80, y in 20..=80) with a 3px gap at x=80, y in 49..=51.
    for i in 20..=80 {
        line_tile.blend_pixel_over(i, 20, [0.0, 0.0, 0.0, 1.0], false);
        line_tile.blend_pixel_over(i, 80, [0.0, 0.0, 0.0, 1.0], false);
        line_tile.blend_pixel_over(20, i, [0.0, 0.0, 0.0, 1.0], false);
        if !(49..=51).contains(&i) {
            line_tile.blend_pixel_over(80, i, [0.0, 0.0, 0.0, 1.0], false);
        }
    }
    let line_tid = pool.insert(line_tile).unwrap();
    let mut line_tiles = BTreeMap::new();
    line_tiles.insert(TileCoord { x: 0, y: 0 }, line_tid);

    let mut snap = DocumentSnapshot::new_empty(128, 128, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    let mut root = (*nodes[&NodeId(0)]).clone();
    root.children = vec![NodeId(1), NodeId(2)];
    nodes.insert(NodeId(0), Arc::new(root));

    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "BaseColor".to_owned(),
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
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta {
                role: SemanticRole::BaseColor,
                ..Default::default()
            },
            content: NodeContent::Raster {
                tiles: Arc::new(BTreeMap::new()),
            },
        }),
    );
    nodes.insert(
        NodeId(2),
        Arc::new(SceneNode {
            id: NodeId(2),
            name: "LineArt".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds: compute_tile_bounds(&line_tiles),
            mask_tiles: None,
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta {
                role: SemanticRole::LineArt,
                ..Default::default()
            },
            content: NodeContent::Raster {
                tiles: Arc::new(line_tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    // Without gap closing, flood fill leaks outside to (10, 10).
    let leaked = smart_flood_fill(
        &snap,
        &pool,
        &FloodFillParams {
            reference_layers: vec![NodeId(2)],
            target_layer: NodeId(1),
            seed_points: vec![(50, 50)],
            color: [0.2, 0.7, 0.9, 1.0],
            tolerance: 0.1,
            close_gap_px: 0,
            expand_px: 0,
            roi: None,
        },
    )
    .unwrap();
    let leaked_buf = leaked.dirty_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    assert!(u16_to_f32(leaked_buf.get_pixel(10, 10)[3]) > 0.5);

    // With close_gap_px = 4, the 3px gap is sealed and (10, 10) stays untouched!
    let sealed = smart_flood_fill(
        &snap,
        &pool,
        &FloodFillParams {
            reference_layers: vec![NodeId(2)],
            target_layer: NodeId(1),
            seed_points: vec![(50, 50)],
            color: [0.2, 0.7, 0.9, 1.0],
            tolerance: 0.1,
            close_gap_px: 4,
            expand_px: 0,
            roi: None,
        },
    )
    .unwrap();
    let sealed_buf = sealed.dirty_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    assert!(u16_to_f32(sealed_buf.get_pixel(50, 50)[3]) > 0.9);
    assert_eq!(sealed_buf.get_pixel(10, 10), [0, 0, 0, 0]);
    assert!(sealed.filled_pixel_count < leaked.filled_pixel_count);
}

#[test]
fn smart_flood_fill_fills_90_degree_and_acute_corners_without_leaking_gaps() {
    let mut pool = TilePool::new();
    let mut line_tile = TileBuffer::new_empty();

    // 1) Box (x in 20..=80, y in 20..=80) with a 3px gap at x=80, y in 49..=51.
    for i in 20..=80 {
        line_tile.blend_pixel_over(i, 20, [0.0, 0.0, 0.0, 1.0], false);
        line_tile.blend_pixel_over(i, 80, [0.0, 0.0, 0.0, 1.0], false);
        line_tile.blend_pixel_over(20, i, [0.0, 0.0, 0.0, 1.0], false);
        if !(49..=51).contains(&i) {
            line_tile.blend_pixel_over(80, i, [0.0, 0.0, 0.0, 1.0], false);
        }
    }

    // 2) Acute triangle in x in 100..=160, y in 20..=100 (sharp top apex at (130, 20)).
    for y in 20..=100 {
        let t = (y - 20) as f32 / 80.0;
        let dx = (t * 25.0).round() as u32;
        line_tile.blend_pixel_over(130 - dx, y, [0.0, 0.0, 0.0, 1.0], false);
        line_tile.blend_pixel_over(130 + dx, y, [0.0, 0.0, 0.0, 1.0], false);
    }
    for x in 105..=155 {
        line_tile.blend_pixel_over(x, 100, [0.0, 0.0, 0.0, 1.0], false);
    }

    let line_tid = pool.insert(line_tile).unwrap();
    let mut line_tiles = BTreeMap::new();
    line_tiles.insert(TileCoord { x: 0, y: 0 }, line_tid);

    let mut snap = DocumentSnapshot::new_empty(200, 150, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    let mut root = (*nodes[&NodeId(0)]).clone();
    root.children = vec![NodeId(1), NodeId(2)];
    nodes.insert(NodeId(0), Arc::new(root));
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "BaseColor".to_owned(),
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
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta {
                role: SemanticRole::BaseColor,
                ..Default::default()
            },
            content: NodeContent::Raster {
                tiles: Arc::new(BTreeMap::new()),
            },
        }),
    );
    nodes.insert(
        NodeId(2),
        Arc::new(SceneNode {
            id: NodeId(2),
            name: "LineArt".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds: compute_tile_bounds(&line_tiles),
            mask_tiles: None,
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta {
                role: SemanticRole::LineArt,
                ..Default::default()
            },
            content: NodeContent::Raster {
                tiles: Arc::new(line_tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    let box_fill = smart_flood_fill(
        &snap,
        &pool,
        &FloodFillParams {
            reference_layers: vec![NodeId(2)],
            target_layer: NodeId(1),
            seed_points: vec![(50, 50)],
            color: [0.2, 0.7, 0.9, 1.0],
            tolerance: 0.1,
            close_gap_px: 4,
            expand_px: 0,
            roi: None,
        },
    )
    .unwrap();
    let box_buf = box_fill.dirty_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    // 90-degree interior corner pixels (21, 21) and (21, 79) must be filled!
    assert!(u16_to_f32(box_buf.get_pixel(21, 21)[3]) > 0.9);
    assert!(u16_to_f32(box_buf.get_pixel(21, 79)[3]) > 0.9);
    // Sealed 3px gap at x=80 must still NOT leak outside!
    assert_eq!(box_buf.get_pixel(81, 50), [0, 0, 0, 0]);
    assert_eq!(box_buf.get_pixel(10, 10), [0, 0, 0, 0]);

    let tri_fill = smart_flood_fill(
        &snap,
        &pool,
        &FloodFillParams {
            reference_layers: vec![NodeId(2)],
            target_layer: NodeId(1),
            seed_points: vec![(130, 75)],
            color: [0.9, 0.3, 0.2, 1.0],
            tolerance: 0.1,
            close_gap_px: 4,
            expand_px: 0,
            roi: None,
        },
    )
    .unwrap();
    let tri_buf = tri_fill.dirty_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    // Acute wedge pocket near apex (130, 26) must be filled without leaving a deep white notch.
    assert!(u16_to_f32(tri_buf.get_pixel(130, 26)[3]) > 0.9);
    assert_eq!(tri_buf.get_pixel(100, 25), [0, 0, 0, 0]);
}

#[test]
fn fill_spread_field_propagates_monotonically_around_obstacles() {
    use saier_scene::eval_fill_spread_alpha;

    let mut pool = TilePool::new();
    let mut line_tile = TileBuffer::new_empty();
    // Closed box x in 20..=100, y in 20..=100 with an interior obstacle wall dividing partial flow.
    for i in 20..=100 {
        line_tile.blend_pixel_over(i, 20, [0.0, 0.0, 0.0, 1.0], false);
        line_tile.blend_pixel_over(i, 100, [0.0, 0.0, 0.0, 1.0], false);
        line_tile.blend_pixel_over(20, i, [0.0, 0.0, 0.0, 1.0], false);
        line_tile.blend_pixel_over(100, i, [0.0, 0.0, 0.0, 1.0], false);
    }
    for y in 21..=80 {
        line_tile.blend_pixel_over(60, y, [0.0, 0.0, 0.0, 1.0], false);
    }
    let tid = pool.insert(line_tile).unwrap();
    let mut line_tiles = BTreeMap::new();
    line_tiles.insert(TileCoord { x: 0, y: 0 }, tid);

    let mut snap = DocumentSnapshot::new_empty(128, 128, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    let mut root = (*nodes[&NodeId(0)]).clone();
    root.children = vec![NodeId(1), NodeId(2)];
    nodes.insert(NodeId(0), Arc::new(root));
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "Base".to_owned(),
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
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta::default(),
            content: NodeContent::Raster {
                tiles: Arc::new(BTreeMap::new()),
            },
        }),
    );
    nodes.insert(
        NodeId(2),
        Arc::new(SceneNode {
            id: NodeId(2),
            name: "Line".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds: compute_tile_bounds(&line_tiles),
            mask_tiles: None,
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta::default(),
            content: NodeContent::Raster {
                tiles: Arc::new(line_tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    let out = smart_flood_fill(
        &snap,
        &pool,
        &FloodFillParams {
            reference_layers: vec![NodeId(2)],
            target_layer: NodeId(1),
            seed_points: vec![(30, 30)],
            color: [0.0, 0.6, 1.0, 1.0],
            tolerance: 0.1,
            close_gap_px: 0,
            expand_px: 0,
            roi: None,
        },
    )
    .unwrap();
    let spread = out.spread.expect("spread field populated");
    let dist_at = |x: u32, y: u32| -> u16 {
        let bx = x - spread.bounds.x;
        let by = y - spread.bounds.y;
        spread.distances[(by * spread.bounds.width + bx) as usize]
    };

    let d_seed = dist_at(30, 30);
    let d_far = dist_at(90, 30);
    assert_eq!(d_seed, 0);
    assert!(
        d_far > 90 && d_far <= spread.max_dist,
        "d_far={d_far}, max={}",
        spread.max_dist
    );
    assert_eq!(
        eval_fill_spread_alpha(d_seed, spread.max_dist, 0.0, 8.0),
        0.0
    );
    assert_eq!(
        eval_fill_spread_alpha(d_far, spread.max_dist, 0.25, 8.0),
        0.0
    );
    assert!(eval_fill_spread_alpha(d_seed, spread.max_dist, 0.25, 8.0) > 0.99);
    assert_eq!(
        eval_fill_spread_alpha(d_far, spread.max_dist, 1.0, 8.0),
        1.0
    );
}

#[test]
fn multi_seed_stray_lineart_seed_does_not_breach_reference_barrier() {
    let mut pool = TilePool::new();
    let mut line_tile = TileBuffer::new_empty();
    for i in 20..=80 {
        line_tile.blend_pixel_over(i, 20, [0.0, 0.0, 0.0, 1.0], false);
        line_tile.blend_pixel_over(i, 80, [0.0, 0.0, 0.0, 1.0], false);
        line_tile.blend_pixel_over(20, i, [0.0, 0.0, 0.0, 1.0], false);
        line_tile.blend_pixel_over(80, i, [0.0, 0.0, 0.0, 1.0], false);
    }
    let line_tid = pool.insert(line_tile).unwrap();
    let mut line_tiles = BTreeMap::new();
    line_tiles.insert(TileCoord { x: 0, y: 0 }, line_tid);

    let mut snap = DocumentSnapshot::new_empty(128, 128, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    let mut root = (*nodes[&NodeId(0)]).clone();
    root.children = vec![NodeId(1), NodeId(2)];
    nodes.insert(NodeId(0), Arc::new(root));
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "BaseColor".to_owned(),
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
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta::default(),
            content: NodeContent::Raster {
                tiles: Arc::new(BTreeMap::new()),
            },
        }),
    );
    nodes.insert(
        NodeId(2),
        Arc::new(SceneNode {
            id: NodeId(2),
            name: "LineArt".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds: compute_tile_bounds(&line_tiles),
            mask_tiles: None,
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta::default(),
            content: NodeContent::Raster {
                tiles: Arc::new(line_tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    // Seed (50, 50) is inside the box; (20, 50) accidentally lands directly on the black stroke.
    let out = smart_flood_fill(
        &snap,
        &pool,
        &FloodFillParams {
            reference_layers: vec![NodeId(2)],
            target_layer: NodeId(1),
            seed_points: vec![(50, 50), (20, 50)],
            color: [0.3, 0.8, 0.4, 1.0],
            tolerance: 0.14,
            close_gap_px: 1,
            expand_px: 0,
            roi: None,
        },
    )
    .unwrap();
    assert_eq!(out.ignored_seed_count, 1);
    let buf = out.dirty_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    assert!(u16_to_f32(buf.get_pixel(50, 50)[3]) > 0.9);
    assert_eq!(buf.get_pixel(10, 10), [0, 0, 0, 0]);
}

#[test]
fn multi_seed_distinct_colors_fill_independently_without_crossing_separator() {
    let mut pool = TilePool::new();
    let mut base_tile = TileBuffer::new_empty();
    // Red box (10..=40), black barrier (41..=45), green box (46..=80), y in 10..=60.
    for y in 10..=60 {
        for x in 10..=40 {
            base_tile.blend_pixel_over(x, y, [0.9, 0.1, 0.1, 1.0], false);
        }
        for x in 41..=45 {
            base_tile.blend_pixel_over(x, y, [0.0, 0.0, 0.0, 1.0], false);
        }
        for x in 46..=80 {
            base_tile.blend_pixel_over(x, y, [0.1, 0.8, 0.2, 1.0], false);
        }
    }
    let tid = pool.insert(base_tile).unwrap();
    let mut tiles = BTreeMap::new();
    tiles.insert(TileCoord { x: 0, y: 0 }, tid);

    let mut snap = DocumentSnapshot::new_empty(128, 128, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    let mut root = (*nodes[&NodeId(0)]).clone();
    root.children = vec![NodeId(1)];
    nodes.insert(NodeId(0), Arc::new(root));
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "Base".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds: compute_tile_bounds(&tiles),
            mask_tiles: None,
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta::default(),
            content: NodeContent::Raster {
                tiles: Arc::new(tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    // Fill both red (25, 35) and green (60, 35) zones with blue at once; black barrier must stay black.
    let out = smart_flood_fill(
        &snap,
        &pool,
        &FloodFillParams {
            reference_layers: Vec::new(),
            target_layer: NodeId(1),
            seed_points: vec![(25, 35), (60, 35)],
            color: [0.1, 0.2, 0.95, 1.0],
            tolerance: 0.1,
            close_gap_px: 0,
            expand_px: 0,
            roi: None,
        },
    )
    .unwrap();
    assert_eq!(out.ignored_seed_count, 0);
    let buf = out.dirty_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    assert!(u16_to_f32(buf.get_pixel(25, 35)[2]) > 0.8);
    assert!(u16_to_f32(buf.get_pixel(60, 35)[2]) > 0.8);
    // Barrier remains untouched black.
    assert!(u16_to_f32(buf.get_pixel(43, 35)[0]) < 0.05);
    assert!(u16_to_f32(buf.get_pixel(43, 35)[2]) < 0.05);
}

#[test]
fn rasterize_filled_polygon_fills_concave_shape_with_aa_and_spread() {
    use saier_scene::{rasterize_filled_polygon, FillShapeParams};

    let pool = TilePool::new();
    let mut snap = DocumentSnapshot::new_empty(128, 128, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    let mut root = (*nodes[&NodeId(0)]).clone();
    root.children = vec![NodeId(1)];
    nodes.insert(NodeId(0), Arc::new(root));
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "Base".to_owned(),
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
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta::default(),
            content: NodeContent::Raster {
                tiles: Arc::new(BTreeMap::new()),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    // Concave chevron / V-neck silhouette.
    let out = rasterize_filled_polygon(
        &snap,
        &pool,
        &FillShapeParams {
            target_layer: NodeId(1),
            polygon: vec![
                [20.0, 20.0],
                [60.0, 50.0],
                [100.0, 20.0],
                [100.0, 90.0],
                [20.0, 90.0],
            ],
            color: [0.1, 0.7, 0.95, 1.0],
            feather_px: 0.0,
        },
    )
    .unwrap();
    assert!(out.filled_pixel_count > 3000);
    assert!(out.spread.is_some());
    let buf = out.dirty_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    // Inside lower body (60, 75) -> opaque cyan.
    assert!(u16_to_f32(buf.get_pixel(60, 75)[3]) > 0.99);
    // Inside V-notch cutout (60, 32) -> empty.
    assert_eq!(buf.get_pixel(60, 32), [0, 0, 0, 0]);
    // Outside shape (10, 10) -> empty.
    assert_eq!(buf.get_pixel(10, 10), [0, 0, 0, 0]);
}

#[test]
fn negative_expand_px_erodes_filled_region_inward_safely() {
    use saier_scene::compute_flood_fill_mask_rgba;

    // 32x32 image with opaque black border outside x in 6..26, y in 6..26 (20x20 transparent pocket).
    let w = 32usize;
    let h = 32usize;
    let mut ref_rgba = vec![[0u8, 0, 0, 255]; w * h];
    for y in 6..26 {
        for x in 6..26 {
            ref_rgba[y * w + x] = [0, 0, 0, 0];
        }
    }

    let shrink1 = compute_flood_fill_mask_rgba(&ref_rgba, w, h, &[(16, 16)], 12, 0, -1, true);
    assert!(!shrink1.filled[6 * w + 6]);
    assert!(!shrink1.filled[6 * w + 16]);
    assert!(shrink1.filled[7 * w + 7]);
    assert!(shrink1.filled[24 * w + 24]);
    assert!(!shrink1.filled[25 * w + 25]);

    let shrink2 = compute_flood_fill_mask_rgba(&ref_rgba, w, h, &[(16, 16)], 12, 0, -2, true);
    assert!(!shrink2.filled[7 * w + 7]);
    assert!(shrink2.filled[8 * w + 8]);
    assert!(shrink2.filled[23 * w + 23]);
    assert!(!shrink2.filled[24 * w + 24]);

    // Over-erosion beyond half-width yields an empty mask cleanly without panicking.
    let over = compute_flood_fill_mask_rgba(&ref_rgba, w, h, &[(16, 16)], 12, 0, -12, true);
    assert!(!over.filled.iter().any(|&v| v));
}

#[test]
fn large_close_gap_px_bounds_pocket_search_to_roi() {
    use saier_scene::compute_flood_fill_mask_rgba;

    // Small 16x16 image with a vertical black barrier at x = 8 and seed inside the dilated wall.
    let w = 16usize;
    let h = 16usize;
    let mut ref_rgba = vec![[0u8, 0, 0, 0]; w * h];
    for y in 0..h {
        ref_rgba[y * w + 8] = [0, 0, 0, 255];
    }

    for close_gap in [100_000_u32, u32::MAX] {
        let mask = compute_flood_fill_mask_rgba(&ref_rgba, w, h, &[(7, 8)], 12, close_gap, 0, true);
        assert!(mask.filled[8 * w + 7], "seed at (7,8) should remain filled");
        assert!(
            !mask.filled[8 * w + 8],
            "barrier pixel at (8,8) must not be filled"
        );
        assert!(
            !mask.filled[8 * w + 12],
            "pixels across full-height barrier at x=12 must remain unfilled"
        );
    }
}

#[test]
fn m12_05_codex_round14_contracted_roi_connectivity_and_padded_work_area_bound() {
    use saier_scene::{resolve_contracted_sample_roi, RectU32};

    let mut pool = TilePool::new();
    let mut line_tile = TileBuffer::new_empty();

    // Vertical dividing barrier at x = 32 strictly spanning y in 16..48 (ROI y bounds),
    // leaving halo rows (y < 16 and y >= 48) completely open!
    for y in 16..48 {
        line_tile.blend_pixel_over(32, y, [0.0, 0.0, 0.0, 1.0], false);
    }
    // External wall sitting 1px outside explicit ROI (x = 15, y in 16..48) to verify
    // contraction still erodes inward from barriers just outside the ROI.
    for y in 16..48 {
        line_tile.blend_pixel_over(15, y, [0.0, 0.0, 0.0, 1.0], false);
    }
    let line_tid = pool.insert(line_tile).unwrap();
    let mut line_tiles = BTreeMap::new();
    line_tiles.insert(TileCoord { x: 0, y: 0 }, line_tid);

    let mut snap = DocumentSnapshot::new_empty(128, 128, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    let mut root = (*nodes[&NodeId(0)]).clone();
    root.children = vec![NodeId(1), NodeId(2)];
    nodes.insert(NodeId(0), Arc::new(root));
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "Base".to_owned(),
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
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta {
                role: SemanticRole::BaseColor,
                ..Default::default()
            },
            content: NodeContent::Raster {
                tiles: Arc::new(BTreeMap::new()),
            },
        }),
    );
    nodes.insert(
        NodeId(2),
        Arc::new(SceneNode {
            id: NodeId(2),
            name: "Line".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds: compute_tile_bounds(&line_tiles),
            mask_tiles: None,
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta {
                role: SemanticRole::LineArt,
                ..Default::default()
            },
            content: NodeContent::Raster {
                tiles: Arc::new(line_tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    let out = smart_flood_fill(
        &snap,
        &pool,
        &FloodFillParams {
            reference_layers: vec![NodeId(2)],
            target_layer: NodeId(1),
            seed_points: vec![(24, 32)],
            color: [0.2, 0.6, 0.9, 1.0],
            tolerance: 0.1,
            close_gap_px: 0,
            expand_px: -2,
            roi: Some(RectU32::new(16, 16, 32, 32)),
        },
    )
    .unwrap();
    let buf = out.dirty_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    // Interior of LEFT half is filled, while right side across x = 32 must stay empty (no halo bypass).
    assert!(buf.get_pixel(24, 32)[3] > 0);
    assert_eq!(buf.get_pixel(40, 32), [0, 0, 0, 0]);
    assert_eq!(buf.get_pixel(33, 32), [0, 0, 0, 0]);
    // Erosion from external wall at x = 15 contracts x = 16 and x = 17, leaving x = 18 filled.
    assert_eq!(buf.get_pixel(16, 32), [0, 0, 0, 0]);
    assert_eq!(buf.get_pixel(17, 32), [0, 0, 0, 0]);
    assert!(buf.get_pixel(18, 32)[3] > 0);

    // Requested negative-expand halos cover up to 128px within budget for both small explicit
    // ROIs and implicit 2K working windows, while extreme gap radii reject cleanly (None) instead
    // of silently truncating the contraction boundary check.
    let small_explicit = RectU32::new(1000, 1000, 64, 64);
    let max_explicit =
        resolve_contracted_sample_roi(8192, 8192, small_explicit, -128, 0, true).unwrap();
    assert_eq!(max_explicit, RectU32::new(872, 872, 320, 320));
    assert!(
        resolve_contracted_sample_roi(8192, 8192, small_explicit, -4, 100_000, true).is_none(),
        "extreme contraction halo exceeding working pixel budget must reject cleanly"
    );

    let implicit_2k = RectU32::new(1024, 1024, 2048, 2048);
    let max_implicit =
        resolve_contracted_sample_roi(8192, 8192, implicit_2k, -128, 0, false).unwrap();
    assert_eq!(max_implicit, RectU32::new(896, 896, 2304, 2304));
    assert!(
        resolve_contracted_sample_roi(8192, 8192, implicit_2k, -8, 100_000, false).is_none(),
        "extreme implicit 2K contraction halo exceeding budget must reject cleanly"
    );
}

#[test]
fn m12_05_codex_round15_contraction_samples_full_100px_exterior_barrier() {
    use saier_scene::RectU32;

    let mut pool = TilePool::new();
    let mut line_tiles = BTreeMap::new();
    // Vertical barrier at x = 48 (80px outside explicit ROI x = 128), spanning y in 0..320.
    // Open canvas borders on right/top/bottom? Put barriers on the other three edges far away
    // or close top/bottom at x=48..319, or simply draw a 1px box enclosing x=48..300, y=40..280!
    for tx in 0..5 {
        for ty in 0..5 {
            let mut tile = TileBuffer::new_empty();
            let ox = tx * saier_scene::TILE_SIZE as i32;
            let oy = ty * saier_scene::TILE_SIZE as i32;
            for ly in 0..saier_scene::TILE_SIZE {
                let y = oy + ly as i32;
                for lx in 0..saier_scene::TILE_SIZE {
                    let x = ox + lx as i32;
                    let on_wall = (x == 48 && (10..=300).contains(&y))
                        || (x == 300 && (10..=300).contains(&y))
                        || ((y == 10 || y == 300) && (48..=300).contains(&x));
                    if on_wall {
                        tile.blend_pixel_over(lx, ly, [0.0, 0.0, 0.0, 1.0], false);
                    }
                }
            }
            if !tile.is_empty() {
                let tid = pool.insert(tile).unwrap();
                line_tiles.insert(TileCoord { x: tx, y: ty }, tid);
            }
        }
    }

    let mut snap = DocumentSnapshot::new_empty(320, 320, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    let mut root = (*nodes[&NodeId(0)]).clone();
    root.children = vec![NodeId(1), NodeId(2)];
    nodes.insert(NodeId(0), Arc::new(root));
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "Base".to_owned(),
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
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta {
                role: SemanticRole::BaseColor,
                ..Default::default()
            },
            content: NodeContent::Raster {
                tiles: Arc::new(BTreeMap::new()),
            },
        }),
    );
    nodes.insert(
        NodeId(2),
        Arc::new(SceneNode {
            id: NodeId(2),
            name: "Line".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds: compute_tile_bounds(&line_tiles),
            mask_tiles: None,
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta {
                role: SemanticRole::LineArt,
                ..Default::default()
            },
            content: NodeContent::Raster {
                tiles: Arc::new(line_tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    // Explicit ROI is x=128..160, y=128..160; nearest barrier at x=48 is 80px outside ROI.
    // With expand_px=-100, distance from x=48 is x-48 <= 100 for x in 48..=148, so x=128..=148
    // must be eroded (empty) while x=149..160 (distance 101..111 from x=48; >100 from all walls)
    // remains filled.
    let out = smart_flood_fill(
        &snap,
        &pool,
        &FloodFillParams {
            reference_layers: vec![NodeId(2)],
            target_layer: NodeId(1),
            seed_points: vec![(150, 144)],
            color: [0.2, 0.7, 0.9, 1.0],
            tolerance: 0.1,
            close_gap_px: 0,
            expand_px: -100,
            roi: Some(RectU32::new(128, 128, 32, 32)),
        },
    )
    .unwrap();
    let filled_rgba = saier_scene::sample_reference_rgba(
        &{
            let mut filled_snap = snap.clone();
            let mut n2 = (*filled_snap.nodes).clone();
            let mut base = (*n2[&NodeId(1)]).clone();
            let mut tmap = BTreeMap::new();
            for (coord, buf) in out.dirty_tiles {
                let tid = pool.insert(buf).unwrap();
                tmap.insert(coord, tid);
            }
            base.content = NodeContent::Raster {
                tiles: Arc::new(tmap),
            };
            n2.insert(NodeId(1), Arc::new(base));
            filled_snap.nodes = Arc::new(n2);
            filled_snap
        },
        &pool,
        &[NodeId(1)],
        RectU32::new(128, 128, 32, 32),
    );
    // rx = x - 128; ry = 144 - 128 = 16
    assert_eq!(filled_rgba[16 * 32 + (148 - 128)][3], 0);
    assert!(
        filled_rgba[16 * 32 + (149 - 128)][3] > 200,
        "expected x=149 (distance 101 from x=48) to survive -100px contraction"
    );
}
