use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use saier_scene::{
    composite_roi, composite_roi_with_grid, compute_tile_bounds, f32_to_u16, Affine2D, BlendMode,
    ColorGamut, ColorProfile, DocumentSnapshot, NodeContent, NodeId, Rect, RectU32, RevisionId,
    SceneNode, SelectionMask, SelectionOp, SemanticMeta, SemanticRole, TileBuffer, TileCoord,
    TilePool, TILE_SIZE,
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
