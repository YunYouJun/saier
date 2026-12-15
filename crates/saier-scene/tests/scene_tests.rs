use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use saier_scene::{
    build_tiles_thumbnail_rgba8_area, composite_roi, composite_roi_with_grid,
    composite_roi_with_layer_override, compute_tile_bounds, downsample_rgba8_area,
    downsample_rgba8_area_subrect, f32_to_u16, ActiveLayerCompositeCache, Affine2D, BlendMode,
    ColorGamut, ColorProfile, DocumentSnapshot, LayerBlendSpace, NodeContent, NodeId, Rect,
    RectU32, RevisionId, SceneNode, SelectionMask, SelectionOp, SemanticMeta, SemanticRole,
    TileBuffer, TileCoord, TilePool, DEFAULT_WATERCOLOR_FRINGE_RADIUS, TILE_SIZE,
};

#[test]
fn sparse_tile_pool_rejects_empty_and_gcs_unreferenced() {
    let mut pool = TilePool::new();
    let empty = TileBuffer::new_empty();
    assert!(pool.insert(empty).is_none());
    assert!(pool.is_empty());

    let mut solid = TileBuffer::new_empty();
    solid.blend_pixel_over(10, 10, [1.0, 0.0, 0.0, 1.0], false);
    let t1 = pool.insert(solid).expect("non-empty tile inserted");
    assert_eq!(pool.len(), 1);

    let mut keep = HashSet::new();
    keep.insert(t1);
    assert_eq!(pool.gc(&keep), 0);
    assert_eq!(pool.len(), 1);

    keep.clear();
    assert_eq!(pool.gc(&keep), 1);
    assert!(pool.is_empty());
}

#[test]
fn snapshot_clone_shares_arc_and_outline_strips_tiles() {
    let mut pool = TilePool::new();
    let mut tile = TileBuffer::new_empty();
    tile.blend_pixel_over(5, 5, [0.2, 0.5, 0.9, 1.0], false);
    let tid = pool.insert(tile).expect("tile inserted");

    let mut tiles = BTreeMap::new();
    tiles.insert(TileCoord { x: 1, y: 2 }, tid);
    let bounds = compute_tile_bounds(&tiles);

    let mut snap = DocumentSnapshot::new_empty(
        8192,
        8192,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );
    let mut nodes = (*snap.nodes).clone();
    let mut root = (*nodes[&NodeId(0)]).clone();
    root.children.push(NodeId(1));
    nodes.insert(NodeId(0), Arc::new(root));
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "LineArt".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds,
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
                tags: vec!["ink".to_owned()],
                notes: None,
            },
            content: NodeContent::Raster {
                tiles: Arc::new(tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);
    snap.revision_id = RevisionId(1);

    let cloned = snap.clone();
    assert!(Arc::ptr_eq(&snap.nodes, &cloned.nodes));

    let outline = snap.to_outline();
    assert_eq!(outline.canvas_size, (8192, 8192));
    assert_eq!(outline.root.children.len(), 1);
    assert_eq!(outline.root.children[0].name, "LineArt");
    assert_eq!(outline.root.children[0].tile_count, 1);
    assert_eq!(
        outline.root.children[0].bounds,
        Rect {
            x: TILE_SIZE as f32,
            y: (TILE_SIZE * 2) as f32,
            width: TILE_SIZE as f32,
            height: TILE_SIZE as f32,
        }
    );

    let json = serde_json::to_string(&outline).expect("serialize outline");
    assert!(!json.contains("pixels"));
}

#[test]
fn compositor_respects_clipping_mask_multiply_and_point_query() {
    let mut pool = TilePool::new();

    // Base layer: opaque white square covering (10..20, 10..20).
    let mut base_tile = TileBuffer::new_empty();
    for y in 10..20 {
        for x in 10..20 {
            base_tile.set_pixel(x, y, [f32_to_u16(1.0); 4]);
        }
    }
    let base_tid = pool.insert(base_tile).unwrap();
    let mut base_tiles = BTreeMap::new();
    base_tiles.insert(TileCoord { x: 0, y: 0 }, base_tid);

    // Clipping shadow layer: semi-wide red square covering (0..30, 0..30), clipped to base!
    let mut clip_tile = TileBuffer::new_empty();
    for y in 0..30 {
        for x in 0..30 {
            clip_tile.blend_pixel_over(x, y, [1.0, 0.0, 0.0, 1.0], false);
        }
    }
    let clip_tid = pool.insert(clip_tile).unwrap();
    let mut clip_tiles = BTreeMap::new();
    clip_tiles.insert(TileCoord { x: 0, y: 0 }, clip_tid);

    let mut snap = DocumentSnapshot::new_empty(256, 256, ColorProfile::default());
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
            bounds: compute_tile_bounds(&base_tiles),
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
                tiles: Arc::new(base_tiles),
            },
        }),
    );

    nodes.insert(
        NodeId(2),
        Arc::new(SceneNode {
            id: NodeId(2),
            name: "Shadow".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Multiply,
            clipping_mask: true,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds: compute_tile_bounds(&clip_tiles),
            mask_tiles: None,
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta {
                role: SemanticRole::Shadow,
                ..Default::default()
            },
            content: NodeContent::Raster {
                tiles: Arc::new(clip_tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    let roi = RectU32::new(0, 0, 32, 32);
    let rgba = composite_roi(&snap, &pool, roi);
    assert_eq!(rgba.len(), 32 * 32 * 4);

    // Pixel (5, 5) is outside Base, so clipping mask hides Shadow completely -> transparent.
    let outside_idx = (5 * 32 + 5) * 4;
    assert_eq!(&rgba[outside_idx..outside_idx + 4], &[0, 0, 0, 0]);

    // Pixel (15, 15) is inside Base, white * red Multiply -> red!
    let inside_idx = (15 * 32 + 15) * 4;
    assert_eq!(&rgba[inside_idx..inside_idx + 4], &[255, 0, 0, 255]);

    // Query point (15, 15) returns Shadow (top) then Base (bottom).
    let hits = snap.query_point(&pool, 15, 15);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].name, "Shadow");
    assert_eq!(hits[1].name, "Base");

    // Grid overlay modifies pixel (0, 0) deterministically without altering dimensions.
    let with_grid = composite_roi_with_grid(&snap, &pool, roi, Some(16));
    assert_eq!(with_grid.len(), rgba.len());
    assert_ne!(with_grid[3], 0);
}

#[test]
fn sai2_blend_modes_shade_shine_linear_burn_darken_lighten() {
    let make_solid_tile = |pool: &mut TilePool, color: [f32; 4]| -> BTreeMap<TileCoord, _> {
        let mut t = TileBuffer::new_empty();
        for y in 0..4 {
            for x in 0..4 {
                t.set_pixel(
                    x,
                    y,
                    [
                        f32_to_u16(color[0]),
                        f32_to_u16(color[1]),
                        f32_to_u16(color[2]),
                        f32_to_u16(color[3]),
                    ],
                );
            }
        }
        let tid = pool.insert(t).unwrap();
        let mut map = BTreeMap::new();
        map.insert(TileCoord { x: 0, y: 0 }, tid);
        map
    };

    let run_blend = |base_rgb: [f32; 3], top_rgb: [f32; 3], mode: BlendMode| -> [u8; 4] {
        let mut pool = TilePool::new();
        let base_tiles = make_solid_tile(&mut pool, [base_rgb[0], base_rgb[1], base_rgb[2], 1.0]);
        let top_tiles = make_solid_tile(&mut pool, [top_rgb[0], top_rgb[1], top_rgb[2], 1.0]);

        let mut snap = DocumentSnapshot::new_empty(32, 32, ColorProfile::default());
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
                bounds: compute_tile_bounds(&base_tiles),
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
                    tiles: Arc::new(base_tiles),
                },
            }),
        );
        nodes.insert(
            NodeId(2),
            Arc::new(SceneNode {
                id: NodeId(2),
                name: "Top".to_owned(),
                parent: Some(NodeId(0)),
                children: Vec::new(),
                visible: true,
                opacity: 1.0,
                blend_mode: mode,
                clipping_mask: false,
                lock_alpha: false,
                transform: Affine2D::IDENTITY,
                bounds: compute_tile_bounds(&top_tiles),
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
                    tiles: Arc::new(top_tiles),
                },
            }),
        );
        snap.nodes = Arc::new(nodes);

        let rgba = composite_roi(&snap, &pool, RectU32::new(0, 0, 4, 4));
        [rgba[0], rgba[1], rgba[2], rgba[3]]
    };

    // ShadeShine: top > 0.5 brightens, top < 0.5 darkens.
    let base_px = run_blend([0.4, 0.4, 0.4], [0.5, 0.5, 0.5], BlendMode::ShadeShine);
    let bright_px = run_blend([0.4, 0.4, 0.4], [0.8, 0.8, 0.8], BlendMode::ShadeShine);
    let dark_px = run_blend([0.4, 0.4, 0.4], [0.2, 0.2, 0.2], BlendMode::ShadeShine);
    assert!(bright_px[0] > base_px[0]);
    assert!(dark_px[0] < base_px[0]);

    // LinearBurn: 0.4 + 0.3 - 1.0 clamped to 0.0 -> 0.
    let lb_zero = run_blend([0.4, 0.4, 0.4], [0.3, 0.3, 0.3], BlendMode::LinearBurn);
    assert_eq!(lb_zero[0], 0);

    // Darken & Lighten pick min / max per channel:
    // min([0.8, 0.2, 0.5], [0.3, 0.7, 0.5]) -> [0.3, 0.2, 0.5]
    // max([0.8, 0.2, 0.5], [0.3, 0.7, 0.5]) -> [0.8, 0.7, 0.5]
    let darken = run_blend([0.8, 0.2, 0.5], [0.3, 0.7, 0.5], BlendMode::Darken);
    let lighten = run_blend([0.8, 0.2, 0.5], [0.3, 0.7, 0.5], BlendMode::Lighten);
    assert!(darken[2] > darken[0] && darken[0] > darken[1]);
    assert!(lighten[0] > lighten[1] && lighten[1] > lighten[2]);
}

#[test]
fn selection_mask_rect_lasso_invert_and_magic_wand() {
    let mut sel = SelectionMask::new_empty(64, 64);
    assert!(sel.is_empty());

    // Rect + Add + Subtract + Invert
    sel.apply_rect(RectU32::new(10, 10, 20, 20), SelectionOp::Replace);
    assert_eq!(sel.selected_pixel_count(), 400);
    assert!(sel.is_selected(15, 15));
    assert!(!sel.is_selected(5, 5));

    sel.apply_rect(RectU32::new(20, 10, 20, 20), SelectionOp::Add);
    assert_eq!(sel.selected_pixel_count(), 600);
    sel.apply_rect(RectU32::new(10, 10, 10, 20), SelectionOp::Subtract);
    assert_eq!(sel.selected_pixel_count(), 400);
    assert!(!sel.is_selected(15, 15));
    assert!(sel.is_selected(25, 15));

    let segs = sel.boundary_segments(1);
    assert!(!segs.is_empty());

    sel.invert();
    assert_eq!(sel.selected_pixel_count(), 64 * 64 - 400);
    assert!(sel.is_selected(15, 15));
    assert!(!sel.is_selected(25, 15));

    // Lasso triangle covering center (32, 32)
    sel.clear();
    sel.apply_lasso_polygon(
        &[[20.0, 20.0], [45.0, 20.0], [32.0, 48.0]],
        SelectionOp::Replace,
    );
    assert!(sel.is_selected(32, 30));
    assert!(!sel.is_selected(10, 10));

    // Magic wand stopped by drawn box barrier
    let mut pool = TilePool::new();
    let mut barrier_tile = TileBuffer::new_empty();
    for x in 10..=30 {
        barrier_tile.blend_pixel_over(x, 10, [0.0, 0.0, 0.0, 1.0], false);
        barrier_tile.blend_pixel_over(x, 30, [0.0, 0.0, 0.0, 1.0], false);
    }
    for y in 10..=30 {
        barrier_tile.blend_pixel_over(10, y, [0.0, 0.0, 0.0, 1.0], false);
        barrier_tile.blend_pixel_over(30, y, [0.0, 0.0, 0.0, 1.0], false);
    }
    let tid = pool.insert(barrier_tile).unwrap();
    let mut tiles = BTreeMap::new();
    tiles.insert(TileCoord { x: 0, y: 0 }, tid);

    let mut snap = DocumentSnapshot::new_empty(64, 64, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    let mut root = (*nodes[&NodeId(0)]).clone();
    root.children = vec![NodeId(1)];
    nodes.insert(NodeId(0), Arc::new(root));
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "LineArt".to_owned(),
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

    let mut wand = SelectionMask::new_empty(64, 64);
    let hit = wand.apply_magic_wand(
        &snap,
        &pool,
        (20, 20),
        &[NodeId(1)],
        0.1,
        SelectionOp::Replace,
    );
    assert_eq!(hit, 19 * 19);
    assert!(wand.is_selected(20, 20));
    assert!(!wand.is_selected(5, 5));
}

#[test]
fn selection_boundary_loops_extracts_minimal_closed_polygons() {
    // 1. Empty selection -> no loops
    let mut sel = SelectionMask::new_empty(128, 128);
    assert!(sel.boundary_loops().is_empty());

    // 2. Rectangle -> exactly 1 closed loop of 4 exact corners (collinear runs merged)
    sel.apply_rect(RectU32::new(10, 20, 50, 30), SelectionOp::Replace);
    let loops = sel.boundary_loops();
    assert_eq!(loops.len(), 1);
    assert_eq!(
        loops[0],
        vec![[10.0, 20.0], [60.0, 20.0], [60.0, 50.0], [10.0, 50.0]]
    );

    // 3. Hollow rectangle (subtract inner box) -> 2 closed loops of 4 corners each
    sel.apply_rect(RectU32::new(20, 25, 20, 10), SelectionOp::Subtract);
    let hollow = sel.boundary_loops();
    assert_eq!(hollow.len(), 2);
    assert_eq!(hollow[0].len(), 4);
    assert_eq!(hollow[1].len(), 4);

    // 4. Diagonal checkerboard saddle -> 2 separate non-crossing 4-corner loops
    let mut saddle = SelectionMask::new_empty(16, 16);
    saddle.apply_rect(RectU32::new(4, 4, 2, 2), SelectionOp::Replace);
    saddle.apply_rect(RectU32::new(6, 6, 2, 2), SelectionOp::Add);
    let saddle_loops = saddle.boundary_loops();
    assert_eq!(saddle_loops.len(), 2);
    assert_eq!(saddle_loops[0].len(), 4);
    assert_eq!(saddle_loops[1].len(), 4);

    // 5. Full canvas selection -> 1 loop spanning exact canvas bounds
    let full = SelectionMask::select_all(64, 48);
    let full_loops = full.boundary_loops();
    assert_eq!(full_loops.len(), 1);
    assert_eq!(
        full_loops[0],
        vec![[0.0, 0.0], [64.0, 0.0], [64.0, 48.0], [0.0, 48.0]]
    );

    // 6. Pinched saddle (3x3 minus top-left (0,0) and center (1,1)): must split into 2 strictly
    // simple loops with zero repeated vertices inside any loop.
    let mut pinched = SelectionMask::new_empty(8, 8);
    pinched.apply_rect(RectU32::new(0, 0, 3, 3), SelectionOp::Replace);
    pinched.apply_rect(RectU32::new(0, 0, 1, 1), SelectionOp::Subtract);
    pinched.apply_rect(RectU32::new(1, 1, 1, 1), SelectionOp::Subtract);
    let pinched_loops = pinched.boundary_loops();
    assert_eq!(pinched_loops.len(), 2);
    for lp in &pinched_loops {
        let mut uniq = lp
            .iter()
            .map(|&[x, y]| (x as i32, y as i32))
            .collect::<Vec<_>>();
        uniq.sort_unstable();
        uniq.dedup();
        assert_eq!(uniq.len(), lp.len(), "loop must not self-touch: {lp:?}");
    }

    // 7. Thin 1px horizontal stripes across 512x512 (every even row selected): step-1 exceeds
    // edge budget, coarse fallback uses block-OR so contour stays visible and bounded.
    let mut stripes = SelectionMask::new_empty(512, 512);
    for y in (0..512).step_by(2) {
        stripes.apply_rect(RectU32::new(0, y, 512, 1), SelectionOp::Add);
    }
    let stripe_loops = stripes.boundary_loops();
    assert!(
        !stripe_loops.is_empty(),
        "thin stripe fallback must preserve a visible contour"
    );
    let total_verts: usize = stripe_loops.iter().map(Vec::len).sum();
    assert!(
        total_verts <= 32_768,
        "fallback contour vertices must stay bounded, got {total_verts}"
    );
}

#[test]
fn composite_roi_with_layer_override_matches_committed_snapshot() {
    let mut pool = TilePool::new();
    let mut base_tile = TileBuffer::new_empty();
    for y in 0..32 {
        for x in 0..32 {
            base_tile.blend_pixel_over(x, y, [0.9, 0.9, 0.9, 1.0], false);
        }
    }
    let base_tid = pool.insert(base_tile).unwrap();
    let mut base_tiles = BTreeMap::new();
    base_tiles.insert(TileCoord { x: 0, y: 0 }, base_tid);

    let mut top_tile = TileBuffer::new_empty();
    for y in 8..24 {
        for x in 8..24 {
            top_tile.blend_pixel_over(x, y, [1.0, 0.0, 0.0, 1.0], false);
        }
    }
    let top_tid = pool.insert(top_tile.clone()).unwrap();
    let mut top_tiles = BTreeMap::new();
    top_tiles.insert(TileCoord { x: 0, y: 0 }, top_tid);

    let mut snap = DocumentSnapshot::new_empty(64, 64, ColorProfile::default());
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
            bounds: compute_tile_bounds(&base_tiles),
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
                tiles: Arc::new(base_tiles),
            },
        }),
    );
    nodes.insert(
        NodeId(2),
        Arc::new(SceneNode {
            id: NodeId(2),
            name: "Top".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D::IDENTITY,
            bounds: compute_tile_bounds(&top_tiles),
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
                tiles: Arc::new(top_tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    // Override NodeId(2)'s tile (0,0) by erasing pixel (16, 16)
    let mut erased_tile = top_tile;
    erased_tile.erase_pixel(16, 16, 1.0);
    erased_tile.erase_pixel(11, 10, 0.5);
    let mut overrides = HashMap::new();
    overrides.insert(TileCoord { x: 0, y: 0 }, erased_tile);

    let roi = RectU32::new(8, 8, 16, 16);
    let live_rgba =
        composite_roi_with_layer_override(&snap, &pool, roi, Some((NodeId(2), &overrides)));

    // Pixel (16, 16) -> local (8, 8) in ROI should reveal gray base layer, while (10, 10) stays red!
    let revealed_idx = (8 * 16 + 8) * 4;
    let red_idx = (2 * 16 + 2) * 4;
    assert!(live_rgba[revealed_idx] > 200);
    assert!(live_rgba[revealed_idx + 1] > 200);
    assert!(live_rgba[red_idx] > 230);
    assert!(live_rgba[red_idx + 1] < 20);

    let mut cache = ActiveLayerCompositeCache::new();
    cache.ensure_valid(&snap, &pool, NodeId(2));
    assert_eq!(
        cache.composite_live_roi(&snap, &pool, roi, Some(&overrides)),
        Some(live_rgba.clone())
    );

    snap.layer_blend_space = LayerBlendSpace::EncodedRgb;
    assert!(cache
        .composite_live_roi(&snap, &pool, roi, Some(&overrides))
        .is_none());
    let encoded =
        composite_roi_with_layer_override(&snap, &pool, roi, Some((NodeId(2), &overrides)));
    let edge_green_idx = (2 * 16 + 3) * 4 + 1;
    assert_eq!(encoded[edge_green_idx], 122);
    assert_eq!(live_rgba[edge_green_idx], 179);

    cache.ensure_valid(&snap, &pool, NodeId(2));
    assert_eq!(
        cache.composite_live_roi(&snap, &pool, roi, Some(&overrides)),
        Some(encoded)
    );
}

#[test]
fn selection_expand_contract_feather_paint_disk_and_from_layer_alpha() {
    use saier_scene::{SelectionMask, SelectionOp};

    let mut sel = SelectionMask::new_empty(64, 64);
    sel.apply_rect(RectU32::new(20, 20, 10, 10), SelectionOp::Replace);
    assert_eq!(sel.selected_pixel_count(), 100);

    sel.expand(2);
    assert!(sel.selected_pixel_count() > 160);
    assert!(sel.is_selected(18, 25));

    sel.contract(2);
    assert!(sel.selected_pixel_count() <= 130);

    sel.feather(2);
    let edge_alpha = sel.alpha_at(19, 25);
    assert!(edge_alpha > 0.0 && edge_alpha < 1.0);

    sel.clear();
    sel.paint_disk(32.0, 32.0, 6.0, 1.0, false);
    assert!(sel.is_selected(32, 32));
    sel.paint_disk(32.0, 32.0, 3.0, 1.0, true);
    assert!(!sel.is_selected(32, 32));
    assert!(sel.is_selected(37, 32));

    let mut pool = TilePool::new();
    let mut tile = TileBuffer::new_empty();
    tile.set_pixel(10, 10, [f32_to_u16(1.0); 4]);
    let tid = pool.insert(tile).unwrap();
    let mut map = BTreeMap::new();
    map.insert(TileCoord { x: 0, y: 0 }, tid);
    let from_alpha = SelectionMask::from_layer_alpha(&map, &pool, 64, 64);
    assert!(from_alpha.is_selected(10, 10));
    assert!(!from_alpha.is_selected(11, 10));
}

#[test]
fn watercolor_fringe_matches_across_tiles_bands_and_single_pixel_samples() {
    let mut pool = TilePool::new();
    let mut left = TileBuffer::new_empty();
    for y in 0..64 {
        for x in 0..256 {
            left.set_pixel(x, y, [u16::MAX; 4]);
        }
    }
    let mut snap = DocumentSnapshot::new_empty(512, 128, ColorProfile::default());
    let root_id = snap.root_id;
    let nodes = Arc::make_mut(&mut snap.nodes);
    let mut group = (**nodes.get(&root_id).unwrap()).clone();
    Arc::make_mut(nodes.get_mut(&root_id).unwrap()).children = vec![NodeId(1)];
    group.id = NodeId(1);
    group.parent = Some(root_id);
    let mut raster = group.clone();
    group.children = vec![NodeId(2)];
    raster.id = NodeId(2);
    raster.parent = Some(group.id);
    raster.blend_mode = BlendMode::Normal;
    let tiles = BTreeMap::from([(TileCoord { x: 0, y: 0 }, pool.insert(left.clone()).unwrap())]);
    raster.bounds = compute_tile_bounds(&tiles);
    raster.content = NodeContent::Raster {
        tiles: Arc::new(tiles),
    };
    let adjacent = HashMap::from([(TileCoord { x: 1, y: 0 }, left)]);
    for radius in [1.0, 3.0, 8.0, 15.0] {
        for (layer, parent, offset) in [(1., 0., 0.), (0., 1., 0.), (1., 0.5, 0.5)] {
            raster.watercolor_fringe = layer;
            raster.watercolor_fringe_radius = radius;
            group.watercolor_fringe = parent;
            group.watercolor_fringe_radius = radius;
            raster.transform.0[4] = offset;
            let nodes = Arc::make_mut(&mut snap.nodes);
            nodes.insert(group.id, Arc::new(group.clone()));
            nodes.insert(raster.id, Arc::new(raster.clone()));
            let full = composite_roi(&snap, &pool, RectU32::new(0, 0, 512, 128));
            let tile = composite_roi(&snap, &pool, RectU32::new(0, 0, 256, 64));
            for y in 0..64 {
                assert_eq!(
                    &tile[y * 1024..(y + 1) * 1024],
                    &full[y * 2048..y * 2048 + 1024]
                );
            }
            for (x, y) in [(0, 0), (255, 30), (256, 30), (12, 63), (255, 63)] {
                let sample = composite_roi(&snap, &pool, RectU32::new(x, y, 1, 1));
                let i = ((y * 512 + x) * 4) as usize;
                assert_eq!(sample, full[i..i + 4]);
            }
            assert!(full[255 * 4] < 255 && full[63 * 2048 + 12 * 4] < 255);
            if offset == 0. {
                assert_eq!(full[0], 255);
                let live = composite_roi_with_layer_override(
                    &snap,
                    &pool,
                    RectU32::new(255, 30, 1, 1),
                    Some((raster.id, &adjacent)),
                );
                assert_eq!(live, [255; 4]);
            }
        }
    }
}

#[test]
fn watercolor_fringe_radius_widens_band_and_concentrates_pigment_chroma() {
    use saier_scene::srgb_to_linear_f32;

    let mut pool = TilePool::new();
    let mut tile = TileBuffer::new_empty();
    let lin = [
        f32_to_u16(srgb_to_linear_f32(1.0)),
        f32_to_u16(srgb_to_linear_f32(0.78)),
        f32_to_u16(srgb_to_linear_f32(0.65)),
        u16::MAX,
    ];
    for y in 0..128 {
        for x in 0..256 {
            tile.set_pixel(x, y, lin);
        }
    }
    let tid = pool.insert(tile).unwrap();
    let tiles = BTreeMap::from([(TileCoord { x: 0, y: 0 }, tid)]);

    let make_snap = |radius: f32| {
        let mut snap = DocumentSnapshot::new_empty(512, 128, ColorProfile::default());
        let root_id = snap.root_id;
        let nodes = Arc::make_mut(&mut snap.nodes);
        let mut node = (**nodes.get(&root_id).unwrap()).clone();
        Arc::make_mut(nodes.get_mut(&root_id).unwrap()).children = vec![NodeId(1)];
        node.id = NodeId(1);
        node.parent = Some(root_id);
        node.bounds = compute_tile_bounds(&tiles);
        node.watercolor_fringe = 1.0;
        node.watercolor_fringe_radius = radius;
        node.content = NodeContent::Raster {
            tiles: Arc::new(tiles.clone()),
        };
        nodes.insert(NodeId(1), Arc::new(node));
        snap
    };

    let rgba_r1 = composite_roi(&make_snap(1.0), &pool, RectU32::new(0, 0, 512, 128));
    let rgba_r8 = composite_roi(&make_snap(8.0), &pool, RectU32::new(0, 0, 512, 128));

    let px_at = |buf: &[u8], x: usize, y: usize| -> [u8; 4] {
        let i = (y * 512 + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    };
    let sat_of = |p: [u8; 4]| -> f32 {
        let max = p[0].max(p[1]).max(p[2]) as f32;
        let min = p[0].min(p[1]).min(p[2]) as f32;
        if max <= 1e-4 {
            0.0
        } else {
            (max - min) / max
        }
    };
    let luma_of =
        |p: [u8; 4]| -> f32 { 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32 };

    // Interior far from edges (x=100, y=64) stays unshaded.
    let interior = px_at(&rgba_r8, 100, 64);
    assert_eq!(interior, px_at(&rgba_r1, 100, 64));
    assert_eq!(interior, [255, 199, 166, 255]);

    // 4px inside the right edge (x=251, y=64): untouched at radius=1.0, shaded at radius=8.0.
    let d4_r1 = px_at(&rgba_r1, 251, 64);
    let d4_r8 = px_at(&rgba_r8, 251, 64);
    assert_eq!(d4_r1, interior);
    assert!(
        luma_of(d4_r8) < luma_of(interior) - 5.0,
        "radius=8.0 must darken 4px inside edge: d4_r8={d4_r8:?}, interior={interior:?}"
    );

    // At the edge pixel (x=255, y=64), pigment concentration deepens luma AND boosts saturation.
    let edge_r8 = px_at(&rgba_r8, 255, 64);
    assert!(luma_of(edge_r8) < luma_of(interior));
    assert!(
        sat_of(edge_r8) > sat_of(interior) + 0.05,
        "expected pigment-concentrated saturation boost: edge={edge_r8:?} ({:.3}) vs interior={interior:?} ({:.3})",
        sat_of(edge_r8),
        sat_of(interior)
    );
}

#[test]
fn hsl_blends_passthrough_adjustment_mask_fringe_and_transform() {
    use saier_scene::AdjustmentSpec;

    let mut pool = TilePool::new();
    let mut base_tile = TileBuffer::new_empty();
    for y in 4..20 {
        for x in 4..20 {
            base_tile.blend_pixel_over(x, y, [0.8, 0.25, 0.25, 1.0], false);
        }
    }
    let base_tid = pool.insert(base_tile).unwrap();
    let mut base_tiles = BTreeMap::new();
    base_tiles.insert(TileCoord { x: 0, y: 0 }, base_tid);

    let mut mask_tile = TileBuffer::new_empty();
    for y in 4..12 {
        for x in 4..20 {
            mask_tile.set_pixel(x, y, [f32_to_u16(1.0); 4]);
        }
    }
    let mask_tid = pool.insert(mask_tile).unwrap();
    let mut mask_tiles = BTreeMap::new();
    mask_tiles.insert(TileCoord { x: 0, y: 0 }, mask_tid);

    let mut snap = DocumentSnapshot::new_empty(64, 64, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    {
        let root = Arc::make_mut(nodes.get_mut(&NodeId(0)).unwrap());
        root.children = vec![NodeId(1), NodeId(2), NodeId(3)];
    }

    // Node 1: Raster layer with watercolor_fringe and mask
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
            bounds: compute_tile_bounds(&base_tiles),
            mask_tiles: Some(Arc::new(mask_tiles)),
            media_tiles: None,
            mask_enabled: true,
            watercolor_fringe: 0.85,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            locked: false,
            selection_source: false,
            paper_texture: None,
            semantic: SemanticMeta::default(),
            content: NodeContent::Raster {
                tiles: Arc::new(base_tiles.clone()),
            },
        }),
    );

    // Node 2: PassThrough Group containing BrightnessContrast adjustment layer (Node 4)
    nodes.insert(
        NodeId(2),
        Arc::new(SceneNode {
            id: NodeId(2),
            name: "AdjGroup".to_owned(),
            parent: Some(NodeId(0)),
            children: vec![NodeId(4)],
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::PassThrough,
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
            content: NodeContent::Group,
        }),
    );
    nodes.insert(
        NodeId(4),
        Arc::new(SceneNode {
            id: NodeId(4),
            name: "Bright".to_owned(),
            parent: Some(NodeId(2)),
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
            content: NodeContent::Adjustment(AdjustmentSpec::BrightnessContrast {
                brightness: 0.18,
                contrast: 0.1,
            }),
        }),
    );

    // Node 3: Transformed + Luminosity top layer (shifted +20 in X)
    let mut top_tile = TileBuffer::new_empty();
    for y in 6..10 {
        for x in 6..10 {
            top_tile.blend_pixel_over(x, y, [0.1, 0.2, 0.9, 1.0], false);
        }
    }
    let top_tid = pool.insert(top_tile).unwrap();
    let mut top_tiles = BTreeMap::new();
    top_tiles.insert(TileCoord { x: 0, y: 0 }, top_tid);
    nodes.insert(
        NodeId(3),
        Arc::new(SceneNode {
            id: NodeId(3),
            name: "Transformed".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Color,
            clipping_mask: false,
            lock_alpha: false,
            transform: Affine2D([1.0, 0.0, 0.0, 1.0, 20.0, 0.0]),
            bounds: compute_tile_bounds(&top_tiles),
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
                tiles: Arc::new(top_tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    let out = composite_roi(&snap, &pool, RectU32::new(0, 0, 48, 32));
    let px_at = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 48 + x) * 4;
        [out[i], out[i + 1], out[i + 2], out[i + 3]]
    };

    // Mask hides (10, 16) while keeping (10, 8) visible!
    assert_eq!(px_at(10, 16)[3], 0);
    assert_eq!(px_at(10, 8)[3], 255);

    // Watercolor fringe darkens edge pixel (4, 8) compared to interior pixel (10, 8)
    assert!(px_at(4, 8)[0] < px_at(10, 8)[0]);

    // Transformed Node 3 sits at x=26..30 (original x=6..10 shifted +20)
    assert!(px_at(27, 7)[2] > 180);

    // Disabling mask reveals (10, 16)
    let mut nodes2 = (*snap.nodes).clone();
    let mut n1 = (*nodes2[&NodeId(1)]).clone();
    n1.mask_enabled = false;
    nodes2.insert(NodeId(1), Arc::new(n1));
    snap.nodes = Arc::new(nodes2);
    let out2 = composite_roi(&snap, &pool, RectU32::new(0, 0, 48, 32));
    assert_eq!(out2[(16 * 48 + 10) * 4 + 3], 255);
}

#[test]
fn tone_curves_lut_and_adjustment_layer_modify_midtones() {
    use saier_scene::{build_curve_lut, sample_curve_lut};

    let identity = build_curve_lut(&[[0.0, 0.0], [1.0, 1.0]]);
    assert!((sample_curve_lut(&identity, 0.5) - 0.5).abs() < 0.01);

    // Brighten midtones
    let lifted = build_curve_lut(&[[0.0, 0.0], [0.5, 0.8], [1.0, 1.0]]);
    assert!(sample_curve_lut(&lifted, 0.5) > 0.75);

    let mut pool = TilePool::new();
    let mut buf = TileBuffer::new_empty();
    let mid_lin = saier_scene::srgb_u8_to_linear(128);
    let p = [
        f32_to_u16(mid_lin),
        f32_to_u16(mid_lin),
        f32_to_u16(mid_lin),
        f32_to_u16(1.0),
    ];
    buf.set_pixel(4, 4, p);
    let tid = pool.insert(buf).unwrap();
    let mut layer_tiles = BTreeMap::new();
    layer_tiles.insert(TileCoord { x: 0, y: 0 }, tid);

    let mut snap = DocumentSnapshot::new_empty(
        16,
        16,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );
    let mut nodes = (*snap.nodes).clone();
    nodes.insert(
        NodeId(0),
        Arc::new(SceneNode {
            id: NodeId(0),
            name: "Root".to_owned(),
            parent: None,
            children: vec![NodeId(1), NodeId(2)],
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
            content: NodeContent::Group,
        }),
    );
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "Layer".to_owned(),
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
                tiles: Arc::new(layer_tiles),
            },
        }),
    );
    nodes.insert(
        NodeId(2),
        Arc::new(SceneNode {
            id: NodeId(2),
            name: "Curves".to_owned(),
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
            content: NodeContent::Adjustment(saier_scene::AdjustmentSpec::Curves {
                rgb: vec![[0.0, 0.0], [0.5, 0.8], [1.0, 1.0]],
                r: vec![[0.0, 0.0], [1.0, 1.0]],
                g: vec![[0.0, 0.0], [1.0, 1.0]],
                b: vec![[0.0, 0.0], [1.0, 1.0]],
            }),
        }),
    );
    snap.nodes = Arc::new(nodes);

    let out = composite_roi(&snap, &pool, RectU32::new(0, 0, 16, 16));
    let px = &out[(4 * 16 + 4) * 4..(4 * 16 + 4) * 4 + 4];
    assert!(
        px[0] > 180,
        "expected curves to brighten midtones, got {}",
        px[0]
    );
}

#[test]
fn sai2_blend_modes_paper_texture_ellipse_and_magic_wand_options() {
    use saier_scene::{blend_premul_pixel, LayerPaperTexture, SelectionMask, SelectionOp};

    // 1. BlendMode::{Shade, Shine, BinaryColor}
    let dst = [0.4, 0.4, 0.4, 1.0];
    let shade = blend_premul_pixel(dst, [0.5, 0.5, 0.5, 1.0], BlendMode::Shade);
    assert!(shade[0] < dst[0] && shade[0] > 0.1);
    let shine = blend_premul_pixel(dst, [0.5, 0.5, 0.5, 1.0], BlendMode::Shine);
    assert!(shine[0] > dst[0]);
    let bin_hi = blend_premul_pixel(
        [0.2, 0.2, 0.2, 1.0],
        [0.7, 0.1, 0.8, 0.9],
        BlendMode::BinaryColor,
    );
    assert_eq!(bin_hi, [1.0, 0.0, 1.0, 1.0]);
    let bin_lo = blend_premul_pixel(
        [0.2, 0.2, 0.2, 1.0],
        [0.7, 0.1, 0.8, 0.2],
        BlendMode::BinaryColor,
    );
    assert_eq!(bin_lo, [0.2, 0.2, 0.2, 1.0]);

    // 2. LayerPaperTexture modulates layer pixels deterministically
    let mut pool = TilePool::new();
    let mut buf = TileBuffer::new_empty();
    for y in 0..32u32 {
        for x in 0..32u32 {
            buf.set_pixel(x, y, [f32_to_u16(0.8); 4]);
        }
    }
    let tid = pool.insert(buf).unwrap();
    let mut tiles = BTreeMap::new();
    tiles.insert(TileCoord { x: 0, y: 0 }, tid);

    let mut snap = DocumentSnapshot::new_empty(64, 64, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    if let Some(root) = nodes.get_mut(&NodeId(0)) {
        let mut r = (**root).clone();
        r.children = vec![NodeId(1)];
        *root = Arc::new(r);
    }
    nodes.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "PaperLayer".to_owned(),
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
            paper_texture: Some(LayerPaperTexture {
                kind: "canvas".to_owned(),
                scale: 1.0,
                strength: 0.8,
            }),
            semantic: SemanticMeta::default(),
            content: NodeContent::Raster {
                tiles: Arc::new(tiles.clone()),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);
    let textured = composite_roi(&snap, &pool, RectU32::new(0, 0, 32, 32));
    let mut distinct_vals = std::collections::BTreeSet::new();
    for y in 0..16usize {
        for x in 0..16usize {
            distinct_vals.insert(textured[(y * 32 + x) * 4 + 3]);
        }
    }
    assert!(
        distinct_vals.len() > 2,
        "expected canvas paper grain variation"
    );
    // Noise/Grain paper texture responds to `scale`.
    let noise_1x: Vec<f32> = (0..8)
        .map(|x| {
            saier_scene::sample_layer_paper_texture_factor(
                x,
                0,
                &LayerPaperTexture {
                    kind: "noise".to_owned(),
                    scale: 1.0,
                    strength: 1.0,
                },
            )
        })
        .collect();
    let noise_3x: Vec<f32> = (0..8)
        .map(|x| {
            saier_scene::sample_layer_paper_texture_factor(
                x,
                0,
                &LayerPaperTexture {
                    kind: "noise".to_owned(),
                    scale: 3.0,
                    strength: 1.0,
                },
            )
        })
        .collect();
    assert_ne!(noise_1x, noise_3x);
    assert!((noise_3x[0] - noise_3x[1]).abs() < 1e-6);
    assert!((noise_3x[1] - noise_3x[2]).abs() < 1e-6);

    // 3. SelectionMask::apply_ellipse
    let mut sel = SelectionMask::new_empty(64, 64);
    sel.apply_ellipse(32.0, 32.0, 12.0, 8.0, SelectionOp::Replace);
    assert!(sel.is_selected(32, 32));
    assert!(!sel.is_selected(32, 10));

    // 4. Magic Wand close_gap + non-contiguous
    let mut line_buf = TileBuffer::new_empty();
    let black = [0, 0, 0, f32_to_u16(1.0)];
    let red = [f32_to_u16(1.0), 0, 0, f32_to_u16(1.0)];
    // Two disjoint red patches on opposite sides
    for y in 4..10u32 {
        for x in 4..10u32 {
            line_buf.set_pixel(x, y, red);
            line_buf.set_pixel(x + 20, y, red);
        }
    }
    // Box around (16..28, 16..28) with a 2px gap in top wall at x=22..24
    for i in 16..=28u32 {
        if !(22..=23).contains(&i) {
            line_buf.set_pixel(i, 16, black);
        }
        line_buf.set_pixel(i, 28, black);
        line_buf.set_pixel(16, i, black);
        line_buf.set_pixel(28, i, black);
    }
    let tid2 = pool.insert(line_buf).unwrap();
    let mut tiles2 = BTreeMap::new();
    tiles2.insert(TileCoord { x: 0, y: 0 }, tid2);
    let mut nodes2 = (*snap.nodes).clone();
    if let Some(n1) = nodes2.get_mut(&NodeId(1)) {
        let mut p = (**n1).clone();
        p.paper_texture = None;
        p.content = NodeContent::Raster {
            tiles: Arc::new(tiles2),
        };
        *n1 = Arc::new(p);
    }
    snap.nodes = Arc::new(nodes2);

    let mut wand = SelectionMask::new_empty(64, 64);
    let hit_global = wand.apply_magic_wand_with_options(
        &snap,
        &pool,
        (6, 6),
        &[],
        0.05,
        0,
        false,
        SelectionOp::Replace,
    );
    assert_eq!(
        hit_global, 72,
        "non-contiguous wand matches both red islands"
    );

    let mut wand_gap = SelectionMask::new_empty(64, 64);
    let hit_closed = wand_gap.apply_magic_wand_with_options(
        &snap,
        &pool,
        (22, 22),
        &[],
        0.05,
        2,
        true,
        SelectionOp::Replace,
    );
    assert!(
        hit_closed < 200,
        "expected close_gap=2 to seal the 2px gap in box, got {hit_closed}"
    );
}

#[test]
fn codex_ruler_layer_does_not_break_clipping_stack_and_wand_seed_works() {
    use saier_scene::{RulerLayerSpec, TileBuffer};

    // 1. Ruler placed between base and clipped layer must not zero out clip base alpha
    let mut pool = TilePool::new();
    let mut base_tile = TileBuffer::new_empty();
    let mut clip_tile = TileBuffer::new_empty();
    for y in 8..24 {
        for x in 8..24 {
            base_tile.blend_pixel_over(x, y, [0.9, 0.2, 0.2, 1.0], false);
            clip_tile.blend_pixel_over(x, y, [0.1, 0.2, 0.95, 1.0], false);
        }
    }
    let mut base_tiles = BTreeMap::new();
    base_tiles.insert(TileCoord { x: 0, y: 0 }, pool.insert(base_tile).unwrap());
    let mut clip_tiles = BTreeMap::new();
    clip_tiles.insert(TileCoord { x: 0, y: 0 }, pool.insert(clip_tile).unwrap());

    let mut snap = DocumentSnapshot::new_empty(64, 64, ColorProfile::default());
    let mut nodes = (*snap.nodes).clone();
    {
        let root = Arc::make_mut(nodes.get_mut(&NodeId(0)).unwrap());
        root.children = vec![NodeId(1), NodeId(2), NodeId(3)];
    }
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
                tiles: Arc::new(base_tiles),
            },
        }),
    );
    nodes.insert(
        NodeId(2),
        Arc::new(SceneNode {
            id: NodeId(2),
            name: "Ruler".to_owned(),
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
            content: NodeContent::Ruler(RulerLayerSpec::default()),
        }),
    );
    nodes.insert(
        NodeId(3),
        Arc::new(SceneNode {
            id: NodeId(3),
            name: "Clipped".to_owned(),
            parent: Some(NodeId(0)),
            children: Vec::new(),
            visible: true,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            clipping_mask: true,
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
                tiles: Arc::new(clip_tiles),
            },
        }),
    );
    snap.nodes = Arc::new(nodes);

    let out = composite_roi(&snap, &pool, RectU32::new(16, 16, 1, 1));
    assert!(
        out[2] > 230 && out[0] < 110,
        "clipped layer should render over base even with a ruler node in between: {out:?}"
    );

    // 2. Magic wand with close_gap=3 clicking 1px inside a solid boundary still selects interior
    let mut box_tile = TileBuffer::new_empty();
    for y in 10..40 {
        for x in 10..40 {
            if x == 10 || x == 39 || y == 10 || y == 39 {
                box_tile.blend_pixel_over(x, y, [0.0, 0.0, 0.0, 1.0], false);
            }
        }
    }
    let mut b_tiles = BTreeMap::new();
    b_tiles.insert(TileCoord { x: 0, y: 0 }, pool.insert(box_tile).unwrap());
    let mut snap2 = DocumentSnapshot::new_empty(64, 64, ColorProfile::default());
    let mut n2 = (*snap2.nodes).clone();
    {
        let root = Arc::make_mut(n2.get_mut(&NodeId(0)).unwrap());
        root.children = vec![NodeId(1)];
    }
    n2.insert(
        NodeId(1),
        Arc::new(SceneNode {
            id: NodeId(1),
            name: "Box".to_owned(),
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
                tiles: Arc::new(b_tiles),
            },
        }),
    );
    snap2.nodes = Arc::new(n2);
    let mut wand = SelectionMask::new_empty(64, 64);
    let hit = wand.apply_magic_wand_with_options(
        &snap2,
        &pool,
        (11, 11),
        &[],
        0.05,
        3,
        true,
        SelectionOp::Replace,
    );
    assert!(
        hit > 500,
        "adjacent-to-wall seed with close_gap=3 must resolve interior, got {hit}"
    );
}

#[test]
fn area_downsampler_preserves_offset_thin_lineart_and_is_halo_free() {
    let cw = 1024u32;
    let ch = 1024u32;
    let mut img = vec![255u8; (cw * ch * 4) as usize];
    for y in 16..1000u32 {
        let x = y + 1;
        let idx = ((y * cw + x) * 4) as usize;
        img[idx] = 0;
        img[idx + 1] = 0;
        img[idx + 2] = 0;
        img[idx + 3] = 255;
    }

    let nav = downsample_rgba8_area(&img, cw, ch, 256, 256);
    assert_eq!(nav.len(), 256 * 256 * 4);
    for d in 8..248u32 {
        let idx = ((d * 256 + d) * 4) as usize;
        assert!(
            nav[idx] < 252,
            "offset 1px diagonal dropped in area-filtered Navigator at ({d},{d}): r={}",
            nav[idx]
        );
    }

    // Opaque white next to transparent black produces zero dark fringe on 2x area downsample.
    let mut edge = vec![0u8; (32 * 32 * 4) as usize];
    for y in 0..32u32 {
        for x in 0..16u32 {
            let idx = ((y * 32 + x) * 4) as usize;
            edge[idx..idx + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    let edge_down = downsample_rgba8_area(&edge, 32, 32, 16, 16);
    for px in edge_down.as_chunks::<4>().0 {
        if px[3] > 0 {
            assert!(
                px[0] >= 254 && px[1] >= 254 && px[2] >= 254,
                "dark fringe on transparent-black edge: {px:?}"
            );
        }
    }

    // Sparse tile thumbnail preserves offset 1px line in 48x48 output.
    let mut pool = TilePool::new();
    let mut tile = TileBuffer::new_empty();
    for i in 10..240u32 {
        tile.set_pixel(i + 1, i, [0, 0, 0, u16::MAX]);
    }
    let mut tiles = BTreeMap::new();
    tiles.insert(TileCoord { x: 0, y: 0 }, pool.insert(tile).unwrap());
    let thumb = build_tiles_thumbnail_rgba8_area(&tiles, &pool, 256, 256, 48, 48);
    let covered = thumb.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count();
    assert!(
        covered >= 35,
        "1px diagonal dropped in layer thumbnail: covered={covered}"
    );

    // Incremental subrect area downsampling matches full downsampling bit-for-bit.
    let mut sub_dst = nav;
    let mut patched = img;
    for py in 120..240u32 {
        for px in 300..440u32 {
            let idx = ((py * cw + px) * 4) as usize;
            patched[idx..idx + 4].copy_from_slice(&[180, 40, 210, 255]);
        }
    }
    downsample_rgba8_area_subrect(
        &patched,
        cw,
        ch,
        &mut sub_dst,
        256,
        256,
        RectU32::new(300, 120, 140, 120),
    );
    let full_dst = downsample_rgba8_area(&patched, cw, ch, 256, 256);
    assert_eq!(sub_dst, full_dst);
}

#[test]
fn lz4_roundtrip_and_tile_buffer_compression_exact() {
    use saier_scene::{
        compress_block, compress_tile_buffer, decompress_block, decompress_tile_buffer, Lz4Error,
    };

    assert!(compress_block(&[]).is_empty());
    assert_eq!(decompress_block(&[], 0).unwrap(), Vec::<u8>::new());

    // Short, repetitive (overlapping RLE match), and pseudo-random inputs all round-trip exactly.
    let short = b"saier!";
    assert_eq!(
        decompress_block(&compress_block(short), short.len()).unwrap(),
        short
    );

    let mut repetitive = Vec::with_capacity(8192);
    for i in 0..8192 {
        repetitive.push(((i % 7) as u8).wrapping_mul(19));
    }
    let comp_rep = compress_block(&repetitive);
    assert!(comp_rep.len() < repetitive.len() / 4);
    assert_eq!(
        decompress_block(&comp_rep, repetitive.len()).unwrap(),
        repetitive
    );

    let mut state = 0x1234_5678_9abc_def0_u64;
    let mut noisy = vec![0u8; 4096];
    for b in &mut noisy {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        *b = (state >> 24) as u8;
    }
    let comp_noisy = compress_block(&noisy);
    assert_eq!(decompress_block(&comp_noisy, noisy.len()).unwrap(), noisy);

    // Corrupted inputs return explicit errors instead of panicking.
    assert_eq!(decompress_block(&[0x10], 4), Err(Lz4Error::UnexpectedEof));
    assert_eq!(
        decompress_block(&[0x40, 1, 2, 3, 4, 0, 0], 10),
        Err(Lz4Error::InvalidOffset)
    );

    // Smoothly painted 256x256 RGBA16 tile compresses well and round-trips bit-for-bit.
    let mut tile = TileBuffer::new_empty();
    for y in 32..192u32 {
        for x in 32..192u32 {
            let shade = ((x + y) & 255) as f32 / 255.0;
            tile.set_pixel(
                x,
                y,
                [
                    f32_to_u16(shade),
                    f32_to_u16(0.45),
                    f32_to_u16(0.85),
                    u16::MAX,
                ],
            );
        }
    }
    let compressed_tile = compress_tile_buffer(&tile);
    assert!(
        compressed_tile.len() < saier_scene::TILE_CPU_BYTES / 4,
        "expected >=4x tile compression, got {} bytes",
        compressed_tile.len()
    );
    let restored = decompress_tile_buffer(&compressed_tile).unwrap();
    assert_eq!(restored, tile);
}

#[test]
fn batch_insert_keeps_sparse_ids_and_persisted_hashes() {
    let tiles: Vec<_> = [1, 2, 0, 3, 4, 0, 0, 0, 5]
        .into_iter()
        .enumerate()
        .map(|(i, seed)| {
            let mut tile = TileBuffer::new_empty();
            if seed != 0 {
                tile.set_pixel(0, 0, [seed, 17, 33, u16::MAX]);
            }
            (TileCoord { x: i as i32, y: 1 }, tile)
        })
        .collect();

    let mut single = TilePool::new();
    let expected: Vec<_> = tiles
        .iter()
        .map(|(coord, tile)| (*coord, single.insert(tile.clone())))
        .collect();
    let mut batch = TilePool::new();
    let result = batch.insert_tiles(tiles);
    assert_eq!(result, expected);
    assert_eq!(batch.len(), 5);
    for (_, id) in &result {
        if let Some(id) = *id {
            assert_eq!(batch.entry_meta(id), single.entry_meta(id));
            assert!(batch.get(id) == single.get(id));
        }
    }
    // Fixed digests from the original scalar algorithm guard the on-disk format.
    assert_eq!(
        batch.entry_meta(result[0].1.unwrap()).unwrap().0,
        0xfc93e8fc362a20ac
    );
    assert_eq!(
        batch.entry_meta(result[1].1.unwrap()).unwrap().0,
        0x5acd6a3004867319
    );
}

#[test]
fn tile_pool_three_tier_compression_disk_spill_and_clone_safe_gc() {
    use saier_scene::{TilePoolBudget, TileResidency, TILE_CPU_BYTES};

    let spill_root = std::env::temp_dir().join(format!(
        "saier-scene-spill-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));

    let make_tile = |seed: u16| -> TileBuffer {
        let mut buf = TileBuffer::new_empty();
        for y in 0..64u32 {
            for x in 0..64u32 {
                buf.set_pixel(
                    x,
                    y,
                    [
                        seed.wrapping_add(x as u16 * 17),
                        y as u16 * 31,
                        seed,
                        u16::MAX,
                    ],
                );
            }
        }
        buf
    };

    let mut pool = TilePool::with_budget(TilePoolBudget {
        max_cpu_resident_bytes: TILE_CPU_BYTES * 2,
        max_compressed_bytes: 1,
        enable_disk_spill: true,
    })
    .with_spill_dir(spill_root.clone());

    let id1 = pool.insert(make_tile(101)).unwrap();
    let id2 = pool.insert(make_tile(202)).unwrap();
    let _id3 = pool.insert(make_tile(303)).unwrap();
    let id4 = pool.insert(make_tile(404)).unwrap();

    // Touch id1 so it is newer in LRU than id2, and pin id4.
    let _ = pool.get(id1).unwrap();
    let mut pinned = HashSet::new();
    pinned.insert(id4);

    let report = pool.enforce_budget(&pinned);
    assert!(report.compressed_tiles >= 2);
    assert!(report.evicted_tiles >= 1);

    let stats = pool.stats();
    assert!(stats.cpu_resident_bytes <= TILE_CPU_BYTES * 2);
    assert_eq!(pool.residency(id4), Some(TileResidency::CpuResident));
    assert_eq!(pool.residency(id2), Some(TileResidency::Evicted));

    // entry_meta and get_unpromoted read Evicted tiles without waking them back to CpuResident.
    let (h2, r2) = pool.entry_meta(id2).unwrap();
    assert_eq!(r2, TileResidency::Evicted);
    assert_eq!(h2, make_tile(202).content_hash());
    assert_eq!(*pool.get_unpromoted(id2).unwrap(), make_tile(202));
    assert_eq!(pool.residency(id2), Some(TileResidency::Evicted));

    // Even when all tiles are pinned, hard RAM cap is strictly enforced (Phase 1b).
    let mut all_pinned = HashSet::new();
    all_pinned.insert(id1);
    all_pinned.insert(id2);
    all_pinned.insert(_id3);
    all_pinned.insert(id4);
    let _ = pool.get(id1).unwrap();
    let _ = pool.get(_id3).unwrap();
    let _ = pool.enforce_budget(&all_pinned);
    assert!(pool.stats().cpu_resident_bytes <= TILE_CPU_BYTES * 2);

    // Clone the pool while id2 is still Evicted on disk; GC on clone must not break original.
    let mut cloned = pool.clone();
    let mut only_id4 = HashSet::new();
    only_id4.insert(id4);
    assert_eq!(cloned.gc(&only_id4), 3);
    assert!(!cloned.contains(id2));

    // Transparent demand page-in on original pool returns exact pixels from disk.
    let restored2 = pool.get(id2).unwrap();
    assert_eq!(*restored2, make_tile(202));
    assert_eq!(pool.residency(id2), Some(TileResidency::CpuResident));
    assert!(pool.stats().page_in_from_disk_count >= 1);

    drop(cloned);
    drop(pool);
    let _ = std::fs::remove_dir_all(&spill_root);
}

#[test]
fn giant_empty_selection_mask_avoids_dense_allocation() {
    let mut sel = SelectionMask::new_empty(65_536, 65_536);
    assert!(sel.is_empty());
    assert_eq!(sel.bounds(), None);
    assert_eq!(sel.selected_pixel_count(), 0);
    assert_eq!(sel.alpha_at(10, 10), 0.0);
    assert!(!sel.is_selected(10, 10));

    // Subtracting or clearing on an already-empty giant selection remains zero-allocation.
    sel.apply_rect(
        RectU32::new(0, 0, 128, 128),
        saier_scene::SelectionOp::Subtract,
    );
    assert!(sel.is_empty());
    sel.clear();
    assert!(sel.is_empty());
}

#[test]
fn flat_preview_matches_center_samples_and_declines_effects() {
    use saier_scene::compositor::sample_flat_preview;
    let mut pool = TilePool::new();
    let mut snap = DocumentSnapshot::new_empty(513, 333, ColorProfile::default());
    let mut root = snap.node(snap.root_id).unwrap().as_ref().clone();
    let nodes = Arc::make_mut(&mut snap.nodes);
    for id in [NodeId(1), NodeId(2)] {
        let mut tile = TileBuffer::new_empty();
        for y in 0..TILE_SIZE {
            for x in 0..TILE_SIZE {
                tile.blend_pixel_over(
                    x,
                    y,
                    [x as f32 / 256., y as f32 / 256., id.0 as f32 * 0.4, 0.8],
                    false,
                );
            }
        }
        let tid = pool.insert(tile).unwrap();
        let mut tiles = BTreeMap::new();
        tiles.insert(TileCoord { x: 1, y: 0 }, tid);
        tiles.insert(TileCoord { x: 0, y: 1 }, tid);
        nodes.insert(
            id,
            Arc::new(SceneNode {
                id,
                parent: Some(root.id),
                children: vec![],
                opacity: 0.6,
                content: NodeContent::Raster {
                    tiles: Arc::new(tiles),
                },
                ..root.clone()
            }),
        );
        root.children.push(id);
    }
    nodes.insert(root.id, Arc::new(root));
    let mut expected = Vec::new();
    for y in 0..33 {
        for x in 0..57 {
            let px = ((x as f64 + 0.5) / 57. * 513.) as u32;
            let py = ((y as f64 + 0.5) / 33. * 333.) as u32;
            expected.extend(composite_roi(&snap, &pool, RectU32::new(px, py, 1, 1)));
        }
    }
    assert!(expected.iter().any(|&v| v != 0));
    assert_eq!(sample_flat_preview(&snap, &pool, 57, 33).unwrap(), expected);
    Arc::make_mut(Arc::make_mut(&mut snap.nodes).get_mut(&NodeId(2)).unwrap()).clipping_mask = true;
    assert!(sample_flat_preview(&snap, &pool, 57, 33).is_none());
}
