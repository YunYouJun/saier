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
            mask_enabled: true,
            watercolor_fringe: 0.0,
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
            mask_enabled: true,
            watercolor_fringe: 0.0,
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
