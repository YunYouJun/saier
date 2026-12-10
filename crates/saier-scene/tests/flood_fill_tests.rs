use std::collections::BTreeMap;
use std::sync::Arc;

use saier_scene::{
    compute_tile_bounds, smart_flood_fill, u16_to_f32, Affine2D, BlendMode, ColorProfile,
    DocumentSnapshot, FloodFillParams, NodeContent, NodeId, Rect, SceneNode, SemanticMeta,
    SemanticRole, TileBuffer, TileCoord, TilePool,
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
