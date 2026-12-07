use saier_scene::{AdjustmentSpec, BlendMode, RectU32, SelectionOp, SemanticRole};
use saier_studio::controller::{
    ActivePopover, ActiveTool, ReplaySource, StudioAction, StudioController, TransformMode,
    NAV_SIZE,
};
use saier_studio::rulers::{snap_stroke_point, RulerMode, RulerState, SymmetryMode};
use saier_studio::scratchpad::ScratchpadState;

#[test]
fn decoupled_studio_controller_handles_actions_headlessly() {
    let mut ctrl = StudioController::new();
    let vm0 = ctrl.view_model();
    assert_eq!(vm0.layers.len(), 3); // 纸张底色, 底色, 线稿
    assert_eq!(vm0.tool, ActiveTool::Pen);

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Smudge), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(18.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    ctrl.apply_action(StudioAction::TriggerDemoAiProposal, 1440.0, 900.0);

    let vm1 = ctrl.view_model();
    assert_eq!(vm1.tool, ActiveTool::Smudge);
    assert!((vm1.brush_radius - 18.0).abs() < 1e-4);
    assert_eq!(vm1.layers.len(), 4);
    assert!(vm1.active_proposal_id.is_some());

    ctrl.apply_action(StudioAction::ProposalAccept, 1440.0, 900.0);
    let vm2 = ctrl.view_model();
    assert!(vm2.active_proposal_id.is_none());
    assert_eq!(vm2.layers.len(), 5);

    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    let vm3 = ctrl.view_model();
    assert_eq!(vm3.layers.len(), 4);
}

#[test]
fn sai2_rotation_flip_roundtrip_and_zoom_at_preserve_anchor() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::RotateBy(0.65), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::ToggleFlipHorizontal, 1440.0, 900.0);

    let screen = [612.0, 418.0];
    let doc_before = ctrl.screen_to_doc(screen[0], screen[1]);
    let screen_back = ctrl.doc_to_screen(doc_before[0], doc_before[1]);
    assert!((screen_back[0] - screen[0]).abs() < 1e-3);
    assert!((screen_back[1] - screen[1]).abs() < 1e-3);

    ctrl.zoom_at(screen[0], screen[1], 1.45);
    let doc_after_zoom = ctrl.screen_to_doc(screen[0], screen[1]);
    assert!((doc_after_zoom[0] - doc_before[0]).abs() < 1e-3);
    assert!((doc_after_zoom[1] - doc_before[1]).abs() < 1e-3);
}

#[test]
fn sai2_colors_eyedropper_watercolor_and_layer_ops() {
    let mut ctrl = StudioController::new();
    assert_eq!(ctrl.view_model().active_popover, ActivePopover::None);

    // Swap foreground & secondary colors.
    let fg0 = ctrl.view_model().color;
    let bg0 = ctrl.view_model().secondary_color;
    ctrl.apply_action(StudioAction::SwapColors, 1440.0, 900.0);
    assert_eq!(ctrl.view_model().color, bg0);
    assert_eq!(ctrl.view_model().secondary_color, fg0);

    // Pick color at canvas center (warm paper).
    ctrl.apply_action(StudioAction::PickColorAtScreen(720.0, 450.0), 1440.0, 900.0);
    assert!(ctrl.view_model().color[0] > 0.9);

    // Toggle SAI2 transparent color erase mode & draw straight line + watercolor stroke.
    ctrl.apply_action(StudioAction::ToggleTransparentColor, 1440.0, 900.0);
    assert!(ctrl.view_model().transparent_erase_mode);
    ctrl.apply_action(StudioAction::ToggleTransparentColor, 1440.0, 900.0);
    assert!(!ctrl.view_model().transparent_erase_mode);

    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Watercolor),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetColor([0.2, 0.4, 0.9, 1.0]), 1440.0, 900.0);
    ctrl.begin_pointer(700.0, 440.0, 0.9, 10.0);
    ctrl.move_pointer(740.0, 460.0, 0.9, 18.0);
    ctrl.end_pointer();

    // Add a layer, paint a dot, reorder down, clear, merge down & single-step undo, then delete.
    ctrl.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    let added_id = ctrl.view_model().active_layer.unwrap().id;
    assert_eq!(ctrl.view_model().layers.len(), 4);
    assert_eq!(ctrl.view_model().layers[0].id, added_id);

    ctrl.apply_action(StudioAction::MoveLayerDown(added_id), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers[1].id, added_id);
    ctrl.apply_action(StudioAction::MoveLayerUp(added_id), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers[0].id, added_id);

    ctrl.apply_action(
        StudioAction::SetLayerRole(added_id, SemanticRole::Highlight),
        1440.0,
        900.0,
    );
    assert_eq!(
        ctrl.view_model().active_layer.unwrap().role,
        SemanticRole::Highlight
    );

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.begin_pointer(710.0, 450.0, 1.0, 20.0);
    ctrl.end_pointer();
    ctrl.draw_straight_line_to(760.0, 470.0, 1.0, 30.0);
    assert!(ctrl.view_model().layers[0].tile_count > 0);

    ctrl.apply_action(StudioAction::MergeLayerDown(added_id), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers.len(), 3);
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers.len(), 4);

    ctrl.apply_action(StudioAction::ClearLayer(added_id), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers[0].tile_count, 0);

    ctrl.apply_action(StudioAction::DeleteLayer(added_id), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers.len(), 3);
}

#[test]
fn sai2_pull_string_guide_trajectory_recording_and_replay_scrubber() {
    let mut ctrl = StudioController::new();
    assert_eq!(ctrl.view_model().stabilizer_level, 3);
    assert_eq!(ctrl.view_model().stabilizer_label, "3");
    ctrl.apply_action(StudioAction::SetStabilizerLevel(20), 1440.0, 900.0); // S-5
    assert_eq!(ctrl.view_model().stabilizer_label, "S-5");

    ctrl.begin_pointer(620.0, 420.0, 0.9, 0.0);
    ctrl.move_pointer(720.0, 420.0, 0.9, 12.0);
    let vm_mid = ctrl.view_model();
    assert!(vm_mid.stabilizer_guide_screen.is_some());
    ctrl.end_pointer();

    let vm_after = ctrl.view_model();
    assert!(vm_after.stabilizer_guide_screen.is_none());
    assert_eq!(vm_after.trajectory_strokes, 1);
    assert!(vm_after.trajectory_compressed_bytes > 0);
    assert!(vm_after.trajectory_compressed_bytes < 512);

    ctrl.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
    assert!(ctrl.view_model().replay_mode);
    ctrl.tick_replay(2.0);
    assert!(ctrl.view_model().replay_progress > 0.2);
    ctrl.apply_action(StudioAction::SetReplayProgress(0.5), 1440.0, 900.0);
    let replay_frame = ctrl.composite_committed_rgba().unwrap();
    assert_eq!(replay_frame.len(), 1024 * 1024 * 4);
    ctrl.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
    assert!(!ctrl.view_model().replay_mode);
}

#[test]
fn pc_docks_navigator_and_cursor_doc_coords() {
    let mut ctrl = StudioController::new();
    let vm0 = ctrl.view_model();
    assert!(vm0.show_left_dock);
    assert!(vm0.show_right_dock);
    assert_eq!(
        ctrl.navigator_rgba().len(),
        (NAV_SIZE as usize) * (NAV_SIZE as usize) * 4
    );
    let rev0 = ctrl.navigator_revision();

    ctrl.set_cursor_pos(Some([720.0, 450.0]));
    assert!(ctrl.view_model().cursor_doc_pos.is_some());

    ctrl.apply_action(StudioAction::ToggleLeftDock, 1440.0, 900.0);
    assert!(!ctrl.view_model().show_left_dock);
    ctrl.apply_action(StudioAction::ToggleRightDock, 1440.0, 900.0);
    assert!(!ctrl.view_model().show_right_dock);

    ctrl.refresh_navigator_thumbnail();
    assert!(ctrl.navigator_revision() > rev0);
}

#[test]
fn live_eraser_and_middle_layer_composite_immediately_mid_stroke() {
    use saier_studio::controller::CANVAS_W;

    let mut ctrl = StudioController::new();
    let [sx, sy] = ctrl.doc_to_screen(512.0, 512.0);
    let [dx, dy] = ctrl.screen_to_doc(sx, sy);
    let px_idx = ((dy as u32 * CANVAS_W + dx as u32) as usize) * 4;

    // 1. Paint a solid red stroke on the top Line Art layer and flush.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(20.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), 1440.0, 900.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.move_pointer(sx + 8.0, sy, 1.0, 4.0);
    assert!(ctrl.has_live_dirty());
    let _ = ctrl.flush_live_dirty_rect();
    // Even mid-stroke, the pixel in committed_rgba_cache is already red!
    assert!(ctrl.committed_rgba_cache()[px_idx] > 200);
    assert!(ctrl.committed_rgba_cache()[px_idx + 1] < 20);
    ctrl.end_pointer();
    let _ = ctrl.flush_live_dirty_rect();

    // 2. Switch to Eraser and press down + move WITHOUT calling end_pointer() yet!
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(24.0), 1440.0, 900.0);
    ctrl.begin_pointer(sx, sy, 1.0, 10.0);
    ctrl.move_pointer(sx + 8.0, sy, 1.0, 14.0);
    assert!(ctrl.has_live_dirty());
    let flushed = ctrl
        .flush_live_dirty_rect()
        .expect("live eraser produces dirty rect mid-stroke");
    assert!(flushed.0.width > 0 && flushed.0.height > 0);
    // Paper background (~250, 250, 246) must already be revealed BEFORE end_pointer()!
    assert!(
        ctrl.committed_rgba_cache()[px_idx + 1] > 210,
        "expected paper revealed mid-stroke, got rgb=({}, {}, {})",
        ctrl.committed_rgba_cache()[px_idx],
        ctrl.committed_rgba_cache()[px_idx + 1],
        ctrl.committed_rgba_cache()[px_idx + 2],
    );
    ctrl.end_pointer();

    // 3. Also test SAI2 Transparent Color Erase mid-stroke!
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 1.0, 1.0]), 1440.0, 900.0);
    ctrl.begin_pointer(sx, sy, 1.0, 20.0);
    ctrl.end_pointer();
    let _ = ctrl.flush_live_dirty_rect();
    assert!(ctrl.committed_rgba_cache()[px_idx + 2] > 200);
    assert!(ctrl.committed_rgba_cache()[px_idx] < 20);

    ctrl.apply_action(StudioAction::ToggleTransparentColor, 1440.0, 900.0);
    ctrl.begin_pointer(sx, sy, 1.0, 30.0);
    ctrl.move_pointer(sx + 6.0, sy, 1.0, 34.0);
    let _ = ctrl
        .flush_live_dirty_rect()
        .expect("live transparent erase dirty rect");
    assert!(
        ctrl.committed_rgba_cache()[px_idx] > 210,
        "expected paper revealed mid-stroke during transparent erase"
    );
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::ToggleTransparentColor, 1440.0, 900.0);

    // 4. Hidden layer guard prevents painting when active layer is hidden.
    let active_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::SetLayerVisible(active_id, false),
        1440.0,
        900.0,
    );
    ctrl.begin_pointer(sx, sy, 1.0, 40.0);
    assert!(!ctrl.is_drawing());
    ctrl.apply_action(
        StudioAction::SetLayerVisible(active_id, true),
        1440.0,
        900.0,
    );

    // 5. Painting on middle Base Color layer underneath an opaque Line Art stroke keeps Line Art on top!
    let base_id = ctrl
        .view_model()
        .layers
        .iter()
        .find(|l| l.role == SemanticRole::BaseColor)
        .unwrap()
        .id;
    // Paint black dot at (300, 300) on Line Art
    let [lx, ly] = ctrl.doc_to_screen(300.0, 300.0);
    let [ldx, ldy] = ctrl.screen_to_doc(lx, ly);
    let line_idx = ((ldy as u32 * CANVAS_W + ldx as u32) as usize) * 4;
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1440.0, 900.0);
    ctrl.begin_pointer(lx, ly, 1.0, 50.0);
    ctrl.end_pointer();
    let _ = ctrl.flush_live_dirty_rect();
    assert!(ctrl.committed_rgba_cache()[line_idx] < 40);

    // Paint bright green on Base Color right under (300, 300) — black Line Art pixel remains black mid-stroke!
    ctrl.apply_action(StudioAction::SelectLayer(base_id), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.1, 0.95, 0.1, 1.0]), 1440.0, 900.0);
    ctrl.begin_pointer(lx, ly, 1.0, 60.0);
    ctrl.move_pointer(lx + 4.0, ly, 1.0, 64.0);
    let _ = ctrl.flush_live_dirty_rect();
    assert!(ctrl.committed_rgba_cache()[line_idx] < 40);
    assert!(ctrl.committed_rgba_cache()[line_idx + 1] < 40);
    ctrl.end_pointer();
}

#[test]
fn dynamic_canvas_resize_rescale_crop_flip_rotate_and_png_psd_roundtrip() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 320,
            height: 240,
        },
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.canvas_size(), (320, 240));
    assert_eq!(ctrl.view_model().canvas_width, 320);
    assert_eq!(ctrl.view_model().canvas_height, 240);
    assert_eq!(
        ctrl.composite_committed_rgba().unwrap().len(),
        320 * 240 * 4
    );

    // Paint red mark near top-left (60, 60)
    ctrl.apply_action(StudioAction::SetRadius(10.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), 1440.0, 900.0);
    let [sx, sy] = ctrl.doc_to_screen(60.0, 60.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.end_pointer();

    // Flip horizontally -> red pixel should move to x = 320 - 60 = 260
    ctrl.apply_action(StudioAction::FlipCanvasDocumentHorizontal, 1440.0, 900.0);
    let [fsx, fsy] = ctrl.doc_to_screen(260.0, 60.0);
    let sampled = ctrl.sample_color_at_screen(fsx, fsy).unwrap();
    assert!(sampled[0] > 0.8 && sampled[1] < 0.2);

    // Undo flip restores (60, 60)
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    let sampled_orig = ctrl.sample_color_at_screen(sx, sy).unwrap();
    assert!(sampled_orig[0] > 0.8 && sampled_orig[1] < 0.2);

    // Rotate 90 deg CW -> canvas becomes 240x320, undo restores 320x240
    ctrl.apply_action(StudioAction::RotateCanvasDocument90Cw, 1440.0, 900.0);
    assert_eq!(ctrl.canvas_size(), (240, 320));
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    assert_eq!(ctrl.canvas_size(), (320, 240));

    // Resize canvas with center anchor + Rescale image
    ctrl.apply_action(
        StudioAction::ResizeCanvas {
            width: 400,
            height: 300,
            anchor_center: true,
        },
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.canvas_size(), (400, 300));
    ctrl.apply_action(
        StudioAction::RescaleImage {
            width: 200,
            height: 150,
        },
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.canvas_size(), (200, 150));

    // Crop to selection (via SelectAll -> Resize -> Crop)
    ctrl.apply_action(StudioAction::SelectAll, 1440.0, 900.0);
    ctrl.apply_action(StudioAction::CropToSelection, 1440.0, 900.0);
    assert_eq!(ctrl.canvas_size(), (200, 150));

    // PNG Export & Import as Layer + PSD Export & Import at non-1024 dimensions
    let tmp = std::env::temp_dir().join(format!("saier-stage1-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let png_path = tmp.join("out.png");
    let psd_path = tmp.join("out.psd");

    ctrl.apply_action(StudioAction::ExportPngTo(png_path.clone()), 1440.0, 900.0);
    assert!(png_path.exists());
    let layers_before = ctrl.view_model().layers.len();
    ctrl.apply_action(StudioAction::ImportImageAsLayer(png_path), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers.len(), layers_before + 1);

    ctrl.apply_action(StudioAction::ExportPsdTo(psd_path.clone()), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.canvas_size(), (512, 512));
    ctrl.apply_action(StudioAction::ImportPsdFrom(psd_path), 1440.0, 900.0);
    assert_eq!(ctrl.canvas_size(), (200, 150));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn vector_layer_freehand_curve_anchor_edit_pressure_and_rasterize() {
    use saier_scene::NodeContent;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::AddVectorLayer, 1440.0, 900.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    assert!(ctrl.view_model().active_layer_is_vector);

    // 1. Freehand draw directly on Vector layer with Pen tool
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1440.0, 900.0);
    let [sx0, sy0] = ctrl.doc_to_screen(200.0, 200.0);
    let [sx1, sy1] = ctrl.doc_to_screen(400.0, 220.0);
    let [sx2, sy2] = ctrl.doc_to_screen(420.0, 360.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    ctrl.move_pointer(sx1, sy1, 0.9, 10.0);
    ctrl.move_pointer(sx2, sy2, 0.8, 20.0);
    ctrl.end_pointer();

    let snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes,
        cached_tiles,
    } = &snap.node(vec_id).unwrap().content
    else {
        panic!("expected Vector node");
    };
    assert_eq!(strokes.len(), 1);
    assert!(!cached_tiles.is_empty());

    // 2. VectorCurve click-to-place & commit
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorCurve),
        1440.0,
        900.0,
    );
    let [cx0, cy0] = ctrl.doc_to_screen(500.0, 500.0);
    let [cx1, cy1] = ctrl.doc_to_screen(620.0, 550.0);
    let [cx2, cy2] = ctrl.doc_to_screen(700.0, 480.0);
    ctrl.begin_pointer(cx0, cy0, 1.0, 30.0);
    ctrl.begin_pointer(cx1, cy1, 1.0, 40.0);
    ctrl.begin_pointer(cx2, cy2, 1.0, 50.0);
    assert!(!ctrl.view_model().vector_curve_preview_screen.is_empty());
    ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 1440.0, 900.0);
    assert!(ctrl.view_model().vector_curve_preview_screen.is_empty());
    let snap2 = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: s2, .. } = &snap2.node(vec_id).unwrap().content else {
        panic!("expected Vector node");
    };
    assert_eq!(s2.len(), 2);
    let curve_pt0 = s2[1].points[0];

    // 3. VectorEdit moves anchor and Undo restores it
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorEdit),
        1440.0,
        900.0,
    );
    ctrl.begin_pointer(cx0, cy0, 1.0, 60.0);
    let [cx0_moved, cy0_moved] = ctrl.doc_to_screen(540.0, 520.0);
    ctrl.move_pointer(cx0_moved, cy0_moved, 1.0, 70.0);
    ctrl.end_pointer();
    let snap3 = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: s3, .. } = &snap3.node(vec_id).unwrap().content else {
        panic!("expected Vector node");
    };
    assert!((s3[1].points[0].x - 540.0).abs() < 2.0);
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    let snap4 = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: s4, .. } = &snap4.node(vec_id).unwrap().content else {
        panic!("expected Vector node");
    };
    assert!((s4[1].points[0].x - curve_pt0.x).abs() < 1e-3);

    // 4. VectorPressure adjusts anchor pressure
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorPressure),
        1440.0,
        900.0,
    );
    ctrl.begin_pointer(cx0, cy0, 1.0, 80.0);
    ctrl.move_pointer(cx0, cy0 - 50.0, 1.0, 90.0);
    ctrl.end_pointer();
    let snap5 = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: s5, .. } = &snap5.node(vec_id).unwrap().content else {
        panic!("expected Vector node");
    };
    assert!(s5[1].points[0].pressure > curve_pt0.pressure + 0.3);

    // 5. RasterizeVectorLayer converts Vector -> Raster preserving pixels
    ctrl.apply_action(StudioAction::RasterizeVectorLayer(vec_id), 1440.0, 900.0);
    let active_after = ctrl.view_model().active_layer.unwrap();
    assert!(!ctrl.view_model().active_layer_is_vector);
    assert!(active_after.tile_count > 0);
}

#[test]
fn smudge_interpolation_binary_pen_selection_pen_gradient_and_text() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );

    // 1. BinaryPen produces strictly binary alpha (0 or 65535)
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::BinaryPen),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(8.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1440.0, 900.0);
    let [bx, by] = ctrl.doc_to_screen(64.0, 64.0);
    ctrl.begin_pointer(bx, by, 1.0, 0.0);
    ctrl.end_pointer();
    let active_id = ctrl.view_model().active_layer.unwrap().id;
    let snap = ctrl.store().snapshot("main").unwrap();
    let tile_id = snap
        .node(active_id)
        .unwrap()
        .tiles()
        .unwrap()
        .values()
        .next()
        .copied()
        .unwrap();
    let tile = ctrl.store().pool().get(tile_id).unwrap();
    for y in 40..90 {
        for x in 40..90 {
            let a = tile.get_pixel(x, y)[3];
            assert!(a == 0 || a == 65535, "expected binary alpha, got {a}");
        }
    }

    // 2. Smudge interpolates continuously across a long jump
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Smudge), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(10.0), 1440.0, 900.0);
    let [s0x, s0y] = ctrl.doc_to_screen(64.0, 64.0);
    let [s1x, s1y] = ctrl.doc_to_screen(160.0, 64.0);
    ctrl.begin_pointer(s0x, s0y, 1.0, 10.0);
    ctrl.move_pointer(s1x, s1y, 1.0, 30.0);
    ctrl.end_pointer();
    let [mid_sx, mid_sy] = ctrl.doc_to_screen(110.0, 64.0);
    let mid_col = ctrl.sample_color_at_screen(mid_sx, mid_sy).unwrap();
    assert!(mid_col[0] < 0.85, "smudge should carry pigment to midpoint");

    // 3. SelectionPen & SelectionEraser paint/erase selection
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectionPen),
        1440.0,
        900.0,
    );
    let [px, py] = ctrl.doc_to_screen(128.0, 128.0);
    ctrl.begin_pointer(px, py, 1.0, 40.0);
    ctrl.end_pointer();
    assert!(ctrl.view_model().has_selection);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectionEraser),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(30.0), 1440.0, 900.0);
    ctrl.begin_pointer(px, py, 1.0, 50.0);
    ctrl.end_pointer();
    assert!(!ctrl.view_model().has_selection);

    // 4. Gradient fills active layer
    ctrl.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Gradient),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetColor([0.9, 0.1, 0.1, 1.0]), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetSecondaryColor([0.1, 0.1, 0.9, 1.0]),
        1440.0,
        900.0,
    );
    let [g0x, g0y] = ctrl.doc_to_screen(20.0, 200.0);
    let [g1x, g1y] = ctrl.doc_to_screen(220.0, 200.0);
    ctrl.begin_pointer(g0x, g0y, 1.0, 60.0);
    ctrl.move_pointer(g1x, g1y, 1.0, 70.0);
    assert!(ctrl.view_model().gradient_preview_screen.is_some());
    ctrl.end_pointer();
    let left_col = ctrl.sample_color_at_screen(g0x, g0y).unwrap();
    let right_col = ctrl.sample_color_at_screen(g1x, g1y).unwrap();
    assert!(left_col[0] > right_col[0] + 0.3);
    assert!(right_col[2] > left_col[2] + 0.3);

    // 5. Text tool stamps a non-empty text layer
    let layers_before = ctrl.view_model().layers.len();
    ctrl.apply_action(
        StudioAction::SetTextToolContent("SAI2".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Text), 1440.0, 900.0);
    let [tx, ty] = ctrl.doc_to_screen(40.0, 40.0);
    ctrl.begin_pointer(tx, ty, 1.0, 80.0);
    ctrl.end_pointer();
    assert_eq!(ctrl.view_model().layers.len(), layers_before + 1);
    assert!(ctrl.view_model().active_layer.unwrap().tile_count > 0);
}

#[test]
fn filters_rulers_symmetry_and_perspective_deform_work_end_to_end() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.95, 0.05, 0.05, 1.0]),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(12.0), 1440.0, 900.0);

    // 1. Vertical symmetry mirrors dabs to opposite side of x=256
    ctrl.apply_action(
        StudioAction::SetSymmetryMode(SymmetryMode::Vertical),
        1440.0,
        900.0,
    );
    let [sx, sy] = ctrl.doc_to_screen(120.0, 200.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.end_pointer();
    ctrl.apply_action(
        StudioAction::SetSymmetryMode(SymmetryMode::None),
        1440.0,
        900.0,
    );

    let sym_rgba = ctrl.sync_committed_cache_full().unwrap().to_vec();
    let mirror_idx = (200 * 512 + (512 - 120)) * 4;
    assert!(sym_rgba[mirror_idx] > 180);
    assert!(sym_rgba[mirror_idx + 1] < 120);

    // 2. Filters: Invert Colors swaps R <-> B/G brightness, then Undo restores red
    ctrl.apply_action(StudioAction::ApplyInvertColors, 1440.0, 900.0);
    let inv_rgba = ctrl.sync_committed_cache_full().unwrap().to_vec();
    assert!(inv_rgba[mirror_idx] < 100);
    assert!(inv_rgba[mirror_idx + 2] > 180);
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    let restored_rgba = ctrl.sync_committed_cache_full().unwrap().to_vec();
    assert!(restored_rgba[mirror_idx] > 180);

    // Gaussian blur & Outline stroke run cleanly and are undoable
    ctrl.apply_action(StudioAction::ApplyGaussianBlur(2.0), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::ApplyOutlineStroke {
            width_px: 2.0,
            color: [0.0, 0.0, 0.0, 1.0],
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);

    // 3. Ruler snapping math & controller ruler mode
    let straight = RulerState {
        mode: RulerMode::Straight,
        origin: [256.0, 256.0],
        angle_rad: 0.0,
        ..RulerState::default()
    };
    let snapped = snap_stroke_point([180.0, 999.0], Some([100.0, 256.0]), &straight);
    assert!((snapped[1] - 256.0).abs() < 1e-4);

    let ellipse = RulerState {
        mode: RulerMode::Ellipse,
        origin: [256.0, 256.0],
        angle_rad: 0.0,
        radius_x: 100.0,
        radius_y: 50.0,
        ..RulerState::default()
    };
    let es = snap_stroke_point([356.0, 300.0], None, &ellipse);
    let norm = ((es[0] - 256.0) / 100.0).powi(2) + ((es[1] - 256.0) / 50.0).powi(2);
    assert!((norm - 1.0).abs() < 1e-3);

    // 4. Perspective Deform Free Transform warps 4 corners and commits cleanly
    ctrl.apply_action(StudioAction::BeginFreeTransform, 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetTransformMode(TransformMode::PerspectiveDeform),
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetTransformCorner {
            index: 1,
            pos: [450.0, 140.0],
        },
        1440.0,
        900.0,
    );
    assert_eq!(
        ctrl.view_model().transform_mode,
        TransformMode::PerspectiveDeform
    );
    ctrl.apply_action(StudioAction::FlipTransformHorizontal, 1440.0, 900.0);
    ctrl.apply_action(StudioAction::CommitFreeTransform, 1440.0, 900.0);
    assert!(!ctrl.view_model().free_transform_active);
    let _unused = (RectU32::new(0, 0, 1, 1), SelectionOp::Replace);
}

#[test]
fn hierarchical_groups_adjustments_masks_and_watercolor_fringe() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );

    // Create a group folder & two child raster layers inside it
    ctrl.apply_action(StudioAction::AddGroupLayer, 1440.0, 900.0);
    let group_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::SetLayerBlendMode(group_id, BlendMode::PassThrough),
        1440.0,
        900.0,
    );

    ctrl.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    let child_a = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::MoveLayerIntoGroup {
            layer_id: child_a,
            group_id,
        },
        1440.0,
        900.0,
    );

    ctrl.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    let child_b = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::MoveLayerIntoGroup {
            layer_id: child_b,
            group_id,
        },
        1440.0,
        900.0,
    );

    // Self-cycle or ancestor-cycle into child_a must be refused
    ctrl.apply_action(
        StudioAction::MoveLayerIntoGroup {
            layer_id: group_id,
            group_id,
        },
        1440.0,
        900.0,
    );

    // Check hierarchical depth projection and collapse toggle
    let vm = ctrl.view_model();
    let row_a = vm.layers.iter().find(|l| l.id == child_a).unwrap();
    let row_b = vm.layers.iter().find(|l| l.id == child_b).unwrap();
    assert_eq!(row_a.depth, 1);
    assert_eq!(row_b.depth, 1);
    assert_eq!(row_a.parent_id, Some(group_id));

    // Reorder inside group (move child_a up over child_b)
    ctrl.apply_action(StudioAction::MoveLayerUp(child_a), 1440.0, 900.0);
    let vm_reordered = ctrl.view_model();
    let idx_a = vm_reordered
        .layers
        .iter()
        .position(|l| l.id == child_a)
        .unwrap();
    let idx_b = vm_reordered
        .layers
        .iter()
        .position(|l| l.id == child_b)
        .unwrap();
    assert!(idx_a < idx_b); // top-most appears first in reversed display order

    // Paint child_a with watercolor_fringe & attach mask, then paint black onto mask to hide
    ctrl.apply_action(StudioAction::SelectLayer(child_a), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.9, 0.2, 0.2, 1.0]), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(20.0), 1440.0, 900.0);
    let [sx, sy] = ctrl.doc_to_screen(200.0, 200.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.end_pointer();

    ctrl.apply_action(
        StudioAction::SetLayerWatercolorFringe {
            id: child_a,
            fringe: 0.75,
        },
        1440.0,
        900.0,
    );
    assert!((ctrl.view_model().active_layer.unwrap().watercolor_fringe - 0.75).abs() < 1e-4);

    // Add layer mask & paint black (hides pixels at 200, 200)
    ctrl.apply_action(StudioAction::AddLayerMask(child_a), 1440.0, 900.0);
    assert!(ctrl.view_model().active_layer.unwrap().has_mask);
    assert!(ctrl.view_model().active_layer.unwrap().editing_mask);

    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1440.0, 900.0);
    ctrl.begin_pointer(sx, sy, 1.0, 20.0);
    ctrl.end_pointer();

    let masked_rgba = ctrl.sync_committed_cache_full().unwrap().to_vec();
    let center_idx = (200 * 512 + 200) * 4;
    // White paper shows through (~250+), whereas disabling mask reveals the red stroke
    assert!(masked_rgba[center_idx + 1] > 230);

    ctrl.apply_action(StudioAction::ToggleLayerMaskEnabled(child_a), 1440.0, 900.0);
    let unmasked_rgba = ctrl.sync_committed_cache_full().unwrap().to_vec();
    assert!(unmasked_rgba[center_idx + 1] < 210);

    // Undo mask toggle restores hidden state; collapse hides children in view_model
    ctrl.apply_action(StudioAction::ToggleGroupCollapsed(group_id), 1440.0, 900.0);
    let vm_collapsed = ctrl.view_model();
    assert!(!vm_collapsed.layers.iter().any(|l| l.id == child_a));
    ctrl.apply_action(StudioAction::ToggleGroupCollapsed(group_id), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::MoveLayerOutOfGroup(child_b), 1440.0, 900.0);
    assert_eq!(
        ctrl.view_model()
            .layers
            .iter()
            .find(|l| l.id == child_b)
            .unwrap()
            .depth,
        0
    );

    // Adjustment layer creation & live parameter update
    ctrl.apply_action(
        StudioAction::AddAdjustmentLayer(AdjustmentSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.0,
        }),
        1440.0,
        900.0,
    );
    let adj_id = ctrl.view_model().active_layer.unwrap().id;
    assert!(ctrl.view_model().active_layer.unwrap().is_adjustment);
    ctrl.apply_action(
        StudioAction::UpdateAdjustmentLayer {
            id: adj_id,
            spec: AdjustmentSpec::HueSaturation {
                hue: 90.0,
                saturation: 0.1,
                lightness: 0.0,
            },
        },
        1440.0,
        900.0,
    );
    assert!(matches!(
        ctrl.view_model().active_layer.unwrap().adjustment_spec,
        Some(AdjustmentSpec::HueSaturation { hue, .. }) if (hue - 90.0).abs() < 1e-4
    ));
}

#[test]
fn user_swatches_and_scratchpad_mixing() {
    let mut ctrl = StudioController::new();
    let count0 = ctrl.view_model().user_swatches.len();
    ctrl.apply_action(
        StudioAction::AddUserSwatch([0.25, 0.75, 0.45, 1.0]),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().user_swatches.len(), count0 + 1);
    ctrl.apply_action(StudioAction::RemoveUserSwatch(count0), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().user_swatches.len(), count0);

    let mut pad = ScratchpadState::new();
    pad.paint_dab(40.0, 40.0, 10.0, [1.0, 0.0, 0.0, 1.0]);
    pad.paint_dab(44.0, 40.0, 10.0, [0.0, 0.0, 1.0, 0.5]);
    pad.smudge_dab(42.0, 40.0, 10.0, 0.6);
    let mixed = pad.sample_color(42.0, 40.0).unwrap();
    assert!(mixed[0] > 0.1 && mixed[2] > 0.1);
    pad.clear();
    let cleared = pad.sample_color(42.0, 40.0).unwrap();
    assert!(cleared[0] > 0.9 && cleared[1] > 0.9 && cleared[2] > 0.9);
}

#[test]
fn p0_quit_guard_duplicate_rename_and_clipboard() {
    let mut ctrl = StudioController::new();
    assert!(!ctrl.view_model().has_unsaved_changes);

    // Clean session approves quit immediately
    ctrl.apply_action(StudioAction::RequestQuit, 1440.0, 900.0);
    assert!(ctrl.should_quit());
    assert!(!ctrl.view_model().quit_confirm_open);

    // Fresh controller with edits opens modal quit dialog instead of quitting
    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    assert!(ctrl.view_model().has_unsaved_changes);
    ctrl.apply_action(StudioAction::RequestQuit, 1440.0, 900.0);
    assert!(!ctrl.should_quit());
    assert!(ctrl.view_model().quit_confirm_open);

    ctrl.apply_action(StudioAction::CancelQuit, 1440.0, 900.0);
    assert!(!ctrl.view_model().quit_confirm_open);
    assert!(!ctrl.should_quit());

    // Saving clears dirty flag
    let temp_dir = std::env::temp_dir().join(format!("saier_p0_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let proj_path = temp_dir.join("guard_test.saier");
    ctrl.apply_action(
        StudioAction::SaveProjectAs(proj_path.clone()),
        1440.0,
        900.0,
    );
    assert!(!ctrl.view_model().has_unsaved_changes);
    assert!(ctrl
        .view_model()
        .recent_files
        .iter()
        .any(|p| p.ends_with("guard_test.saier")));

    // Paint + Copy / Cut / Paste + Duplicate / Rename
    let active_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.begin_pointer(480.0, 420.0, 0.9, 0.1);
    ctrl.move_pointer(540.0, 460.0, 0.9, 0.2);
    ctrl.end_pointer();

    ctrl.apply_action(StudioAction::CopySelection, 1440.0, 900.0);
    assert!(ctrl.view_model().has_clipboard);
    let count_before_paste = ctrl.view_model().layers.len();
    ctrl.apply_action(StudioAction::PasteClipboard, 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers.len(), count_before_paste + 1);

    ctrl.apply_action(StudioAction::SelectLayer(active_id), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::CutSelection, 1440.0, 900.0);

    ctrl.apply_action(StudioAction::DuplicateLayer(active_id), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers.len(), count_before_paste + 2);
    let dup_id = ctrl.view_model().active_layer.unwrap().id;
    assert_ne!(dup_id, active_id);

    ctrl.apply_action(
        StudioAction::RenameLayer {
            id: dup_id,
            name: "Renamed CJK 图层".to_owned(),
        },
        1440.0,
        900.0,
    );
    assert_eq!(
        ctrl.view_model().active_layer.unwrap().name,
        "Renamed CJK 图层"
    );

    // RequestQuit then Discard confirms quit
    ctrl.apply_action(StudioAction::RequestQuit, 1440.0, 900.0);
    assert!(ctrl.view_model().quit_confirm_open);
    ctrl.apply_action(StudioAction::ConfirmQuitDiscard, 1440.0, 900.0);
    assert!(ctrl.should_quit());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn p0_prefs_persistence_and_cjk_text_rasterizer() {
    let temp_dir = std::env::temp_dir().join(format!("saier_p0_prefs_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let prefs_path = temp_dir.join("preferences.json");

    let prefs = saier_studio::prefs::StudioPreferences {
        locale: Some(saier_studio::i18n::Locale::En),
        theme_id: Some("obsidian".to_owned()),
        keymap_preset: None,
        keymap_overrides: Vec::new(),
        user_swatches: vec![[0.2, 0.4, 0.8, 1.0]],
        recent_files: vec!["/tmp/a.saier".to_owned()],
        show_left_dock: true,
        show_right_dock: false,
        auto_check_updates: false,
        skipped_update_version: Some("0.2.0".to_owned()),
        ..Default::default()
    };
    prefs.save_to_path(&prefs_path).unwrap();
    let loaded = saier_studio::prefs::StudioPreferences::load_from_path(&prefs_path);
    assert_eq!(loaded, prefs);

    // Verify CJK + Latin text rasterization produces non-empty tiles
    let tiles = saier_studio::text_render::rasterize_text_to_tiles(
        "云绘 Saier",
        40.0,
        64.0,
        36.0,
        [0.1, 0.1, 0.1, 1.0],
        512,
        512,
    );
    assert!(
        !tiles.is_empty(),
        "rasterizing CJK + Latin string should emit non-empty tiles"
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn p1_multi_document_tabs_and_jpeg_export_import() {
    let mut ctrl = StudioController::new();
    assert_eq!(ctrl.view_model().tabs.len(), 1);
    assert_eq!(ctrl.view_model().active_tab_index, 0);

    // Paint and add a layer in tab 0
    ctrl.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    let tab0_layers = ctrl.view_model().layers.len();
    assert_eq!(tab0_layers, 4);

    // Open tab 1 with different dimensions
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    let vm = ctrl.view_model();
    assert_eq!(vm.tabs.len(), 2);
    assert_eq!(vm.active_tab_index, 1);
    assert_eq!(vm.canvas_width, 512);
    assert_eq!(vm.layers.len(), 3);

    // Paint on tab 1, export as JPEG + PNG, and import PNG cleanly as a new layer
    ctrl.begin_pointer(500.0, 420.0, 0.9, 0.1);
    ctrl.move_pointer(560.0, 460.0, 0.9, 0.2);
    ctrl.end_pointer();

    let tmp_dir = std::env::temp_dir().join(format!("saier_p1_test_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let jpg_path = tmp_dir.join("export.jpg");
    ctrl.apply_action(StudioAction::ExportJpegTo(jpg_path.clone()), 1440.0, 900.0);
    assert!(jpg_path.exists());
    let jpg_data = std::fs::read(&jpg_path).unwrap();
    assert_eq!(&jpg_data[0..2], &[0xFF, 0xD8]);
    assert_eq!(&jpg_data[jpg_data.len() - 2..], &[0xFF, 0xD9]);

    let png_path = tmp_dir.join("export.png");
    ctrl.apply_action(StudioAction::ExportPngTo(png_path.clone()), 1440.0, 900.0);
    assert!(png_path.exists());

    ctrl.apply_action(StudioAction::ImportImageAsLayer(png_path), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers.len(), 4);

    if cfg!(target_os = "macos")
        || cfg!(target_os = "windows")
        || std::process::Command::new("magick")
            .arg("-version")
            .output()
            .is_ok()
        || std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok()
    {
        ctrl.apply_action(StudioAction::ImportImageAsLayer(jpg_path), 1440.0, 900.0);
        assert_eq!(ctrl.view_model().layers.len(), 5);
    }

    // Switch back to tab 0 and verify 1024x1024 + 4 layers preserved
    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().active_tab_index, 0);
    assert_eq!(ctrl.view_model().canvas_width, 1024);
    assert_eq!(ctrl.view_model().layers.len(), tab0_layers);

    // Close tab 1 cleanly
    ctrl.apply_action(StudioAction::CloseDocumentTab(1), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().tabs.len(), 1);
    assert_eq!(ctrl.view_model().active_tab_index, 0);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn p2_liquify_mesh_warp_curves_reference_and_animation() {
    let mut ctrl = StudioController::new();
    // 1. Paint red stroke on active layer and smudge/liquify push it
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.9, 0.1, 0.1, 1.0]), 1440.0, 900.0);
    ctrl.begin_pointer(500.0, 420.0, 0.9, 0.1);
    ctrl.move_pointer(520.0, 420.0, 0.9, 0.2);
    ctrl.end_pointer();

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Liquify), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetLiquifyStrength(0.85), 1440.0, 900.0);
    ctrl.begin_pointer(510.0, 420.0, 0.9, 0.3);
    ctrl.move_pointer(530.0, 420.0, 0.9, 0.4);
    ctrl.end_pointer();

    // 2. Mesh Warp mode & point warp
    ctrl.apply_action(StudioAction::BeginFreeTransform, 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetTransformMode(TransformMode::MeshWarp),
        1440.0,
        900.0,
    );
    let vm_mesh = ctrl.view_model();
    assert_eq!(vm_mesh.transform_mode, TransformMode::MeshWarp);
    assert_eq!(vm_mesh.transform_mesh_points_screen.len(), 16);
    ctrl.apply_action(
        StudioAction::SetTransformMeshPoint {
            index: 5,
            pos: [520.0, 430.0],
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::CommitFreeTransform, 1440.0, 900.0);

    // 3. Tone Curves filter & non-destructive adjustment layer
    ctrl.apply_action(
        StudioAction::ApplyToneCurves {
            rgb: vec![[0.0, 0.0], [0.5, 0.75], [1.0, 1.0]],
            r: vec![[0.0, 0.0], [1.0, 1.0]],
            g: vec![[0.0, 0.0], [1.0, 1.0]],
            b: vec![[0.0, 0.0], [1.0, 1.0]],
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::AddAdjustmentLayer(AdjustmentSpec::Curves {
            rgb: vec![[0.0, 0.0], [0.5, 0.65], [1.0, 1.0]],
            r: vec![[0.0, 0.0], [1.0, 1.0]],
            g: vec![[0.0, 0.0], [1.0, 1.0]],
            b: vec![[0.0, 0.0], [1.0, 1.0]],
        }),
        1440.0,
        900.0,
    );

    // 4. Floating Reference Image Window
    ctrl.apply_action(StudioAction::ToggleReferenceWindow, 1440.0, 900.0);
    assert!(ctrl.view_model().ref_image.visible);
    ctrl.apply_action(StudioAction::ToggleReferenceFlipH, 1440.0, 900.0);
    ctrl.apply_action(StudioAction::ToggleReferenceGrayscale, 1440.0, 900.0);
    assert!(ctrl.view_model().ref_image.flip_h);
    assert!(ctrl.view_model().ref_image.grayscale);

    // 5. Animation Timeline & Onion Skin + tick playback
    ctrl.apply_action(StudioAction::ToggleAnimationTimeline, 1440.0, 900.0);
    assert!(ctrl.view_model().animation.enabled);
    let frames0 = ctrl.view_model().animation.frame_count;
    ctrl.apply_action(StudioAction::AddAnimationFrame, 1440.0, 900.0);
    assert_eq!(ctrl.view_model().animation.frame_count, frames0 + 1);
    ctrl.apply_action(StudioAction::ToggleAnimationPlayback, 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetAnimationFps(24.0), 1440.0, 900.0);
    assert!(ctrl.tick_animation(0.05));
    ctrl.apply_action(StudioAction::ToggleOnionSkin, 1440.0, 900.0);
    assert!(ctrl.sync_committed_cache_full().is_some());
}

#[test]
fn timelapse_persists_across_saier_save_load_and_continues_recording() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-ctrl-tl-persist-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let saier_path = tmp_dir.join("work.saier");

    let mut ctrl = StudioController::new();
    let f0 = ctrl.flush_timelapse_count();
    assert!(f0 >= 1);

    // Draw first stroke (commits to main + appends timelapse frame)
    ctrl.begin_pointer(480.0, 380.0, 0.85, 0.0);
    ctrl.move_pointer(560.0, 420.0, 0.9, 0.2);
    ctrl.end_pointer();
    let f1 = ctrl.flush_timelapse_count();
    assert!(
        f1 > f0,
        "expected timelapse frames to increase after stroke"
    );

    ctrl.apply_action(
        StudioAction::SaveProjectAs(saier_path.clone()),
        1440.0,
        900.0,
    );

    // Load into a fresh controller instance and verify frame count restored AND observer re-attached
    let mut reloaded = StudioController::new();
    reloaded.apply_action(StudioAction::LoadProjectFrom(saier_path), 1440.0, 900.0);
    assert_eq!(reloaded.flush_timelapse_count(), f1);

    reloaded.apply_action(StudioAction::SetColor([0.1, 0.2, 0.9, 1.0]), 1440.0, 900.0);
    reloaded.begin_pointer(600.0, 460.0, 0.85, 0.5);
    reloaded.move_pointer(680.0, 500.0, 0.9, 0.8);
    reloaded.end_pointer();
    let f2 = reloaded.flush_timelapse_count();
    assert!(
        f2 > f1,
        "expected observer to stay attached after LoadProjectFrom: f1={f1}, f2={f2}"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn timelapse_is_isolated_per_document_tab_and_replays_full_canvas() {
    let mut ctrl = StudioController::new();
    let base_tab0 = ctrl.flush_timelapse_count();
    ctrl.apply_action(StudioAction::SetRadius(24.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), 1440.0, 900.0);
    ctrl.begin_pointer(720.0, 450.0, 1.0, 0.0);
    ctrl.move_pointer(780.0, 480.0, 1.0, 20.0);
    ctrl.end_pointer();
    let tab0_after_stroke = ctrl.flush_timelapse_count();
    assert!(tab0_after_stroke > base_tab0);

    // Open a second tab: timelapse starts fresh with 1 init frame instead of carrying tab 0's history.
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    let tab1_init = ctrl.flush_timelapse_count();
    assert_eq!(tab1_init, 1);

    // Switch back to tab 0 -> restored frames >= 2 -> ToggleReplayMode selects TimelapseFrames
    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1440.0, 900.0);
    assert_eq!(ctrl.flush_timelapse_count(), tab0_after_stroke);
    ctrl.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
    let vm_replay = ctrl.view_model();
    assert!(vm_replay.replay_mode);
    assert_eq!(vm_replay.replay_source, ReplaySource::TimelapseFrames);
    ctrl.apply_action(StudioAction::SetReplayProgress(1.0), 1440.0, 900.0);
    let rgba = ctrl.composite_committed_rgba().unwrap();
    assert_eq!(rgba.len(), 1024 * 1024 * 4);
    assert!(
        rgba.as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] > 180 && px[2] < 80),
        "expected red brush stroke visible in full-canvas timelapse replay"
    );
}

#[test]
fn prefs_backward_compat_and_auto_update_defaults() {
    let temp_dir = std::env::temp_dir().join(format!("saier_updater_prefs_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let legacy_path = temp_dir.join("legacy.json");
    std::fs::write(&legacy_path, r#"{"show_left_dock":false}"#).unwrap();

    let loaded = saier_studio::prefs::StudioPreferences::load_from_path(&legacy_path);
    assert!(!loaded.show_left_dock);
    assert!(loaded.show_right_dock);
    assert!(loaded.auto_check_updates);
    assert_eq!(loaded.skipped_update_version, None);

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn auto_update_toggle_skip_and_offline_behavior() {
    use saier_studio::updater::{ReleaseAsset, ReleaseManifestV1, UpdateJobEvent, UpdateState};
    use std::collections::BTreeMap;

    let mut ctrl = StudioController::new();
    assert!(ctrl.view_model().update.auto_check_updates);

    ctrl.apply_action(StudioAction::SetAutoCheckUpdates(false), 1440.0, 900.0);
    assert!(!ctrl.view_model().update.auto_check_updates);
    assert!(!ctrl.should_auto_check_updates());

    let mut assets = BTreeMap::new();
    let sample_sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    assets.insert(
        "windowsX64Installer".to_owned(),
        ReleaseAsset {
            name: "Saier-Studio-windows-x86_64-setup.exe".to_owned(),
            url: "https://github.com/YunYouJun/saier/releases/download/studio-v9.9.9/Saier-Studio-windows-x86_64-setup.exe".to_owned(),
            size: 1024,
            sha256: sample_sha.to_owned(),
        },
    );
    let newer_manifest = ReleaseManifestV1 {
        schema_version: 1,
        product: "Saier Studio".to_owned(),
        tag: "studio-v9.9.9".to_owned(),
        version: "9.9.9".to_owned(),
        prerelease: false,
        published_at: "2026-12-08T00:00:00Z".to_owned(),
        homepage: "https://www.yunle.fun/apps/saier".to_owned(),
        release_url: "https://github.com/YunYouJun/saier/releases/tag/studio-v9.9.9".to_owned(),
        checksums_url:
            "https://github.com/YunYouJun/saier/releases/download/studio-v9.9.9/SHA256SUMS.txt"
                .to_owned(),
        assets,
    };

    // Newer version surfaces Available + banner
    ctrl.handle_update_job_event(UpdateJobEvent::CheckFinished {
        manual: false,
        result: Ok(newer_manifest.clone()),
    });
    let vm = ctrl.view_model();
    assert!(vm.update.show_banner);
    assert!(
        matches!(vm.update.state, UpdateState::Available(ref info) if info.latest_version == "9.9.9")
    );

    // Dismiss hides banner while retaining Available state
    ctrl.apply_action(StudioAction::DismissUpdateBanner, 1440.0, 900.0);
    let vm = ctrl.view_model();
    assert!(!vm.update.show_banner);
    assert!(matches!(vm.update.state, UpdateState::Available(_)));

    // Skipping version suppresses subsequent automatic checks
    ctrl.apply_action(
        StudioAction::SkipUpdateVersion("9.9.9".to_owned()),
        1440.0,
        900.0,
    );
    assert_eq!(
        ctrl.view_model().update.skipped_version.as_deref(),
        Some("9.9.9")
    );
    ctrl.handle_update_job_event(UpdateJobEvent::CheckFinished {
        manual: false,
        result: Ok(newer_manifest.clone()),
    });
    assert!(matches!(ctrl.view_model().update.state, UpdateState::Idle));

    // Manual check still surfaces skipped version
    ctrl.handle_update_job_event(UpdateJobEvent::CheckFinished {
        manual: true,
        result: Ok(newer_manifest),
    });
    assert!(matches!(
        ctrl.view_model().update.state,
        UpdateState::Available(_)
    ));

    // Offline auto-check stays Idle quietly; manual check surfaces Failed
    ctrl.handle_update_job_event(UpdateJobEvent::CheckFinished {
        manual: false,
        result: Err("network unreachable".to_owned()),
    });
    assert!(matches!(ctrl.view_model().update.state, UpdateState::Idle));

    ctrl.handle_update_job_event(UpdateJobEvent::CheckFinished {
        manual: true,
        result: Err("network unreachable".to_owned()),
    });
    assert!(
        matches!(ctrl.view_model().update.state, UpdateState::Failed(ref e) if e == "network unreachable")
    );
}

#[test]
fn off_canvas_stroke_exit_does_not_poison_straight_line_anchor() {
    let mut ctrl = StudioController::new();
    let [in_sx, in_sy] = ctrl.doc_to_screen(400.0, 400.0);
    let [out_sx, out_sy] = ctrl.doc_to_screen(-180.0, -140.0);

    ctrl.begin_pointer(in_sx, in_sy, 1.0, 10.0);
    ctrl.move_pointer(out_sx, out_sy, 1.0, 18.0);
    ctrl.end_pointer();

    // Moving the cursor back inside the canvas with Shift held must NOT show a straight-line
    // preview anchored to the out-of-bounds (-180, -140) endpoint.
    let [next_sx, next_sy] = ctrl.doc_to_screen(520.0, 480.0);
    ctrl.set_cursor_pos(Some([next_sx, next_sy]));
    ctrl.set_shift_held(true);
    assert!(ctrl.view_model().straight_line_preview_screen.is_none());

    // Shift+click falls back to a normal dot/stroke at the target rather than drawing a ray from
    // off-canvas (-180, -140) to (520, 480).
    let before = ctrl.composite_committed_rgba().unwrap();
    ctrl.draw_straight_line_to(next_sx, next_sy, 1.0, 30.0);
    let after = ctrl.composite_committed_rgba().unwrap();

    // Sample midpoint (460, 440) or near top-left (100, 100) along the bogus ray from (-180,-140)->(520,480):
    // y at x=100 along that line would be ~108; verify it stayed unpainted paper!
    let idx = (108usize * 1024 + 100usize) * 4;
    assert_eq!(&before[idx..idx + 4], &after[idx..idx + 4]);
}

#[test]
fn non_finite_coords_ignored_and_undo_clear_select_reset_straight_line_anchor() {
    let mut ctrl = StudioController::new();
    let [sx0, sy0] = ctrl.doc_to_screen(300.0, 300.0);
    let [sx1, sy1] = ctrl.doc_to_screen(420.0, 380.0);

    // Non-finite begin/move do not start or crash a stroke.
    ctrl.begin_pointer(f32::NAN, sy0, 1.0, 0.0);
    assert!(!ctrl.is_drawing());

    ctrl.begin_pointer(sx0, sy0, 1.0, 10.0);
    ctrl.move_pointer(f32::INFINITY, sy1, 1.0, 14.0);
    ctrl.end_pointer();

    ctrl.set_cursor_pos(Some([sx1, sy1]));
    ctrl.set_shift_held(true);
    assert!(ctrl.view_model().straight_line_preview_screen.is_some());

    // Undo clears last_stroke_end_doc so Shift preview disappears.
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    assert!(ctrl.view_model().straight_line_preview_screen.is_none());

    // Draw again, then ClearLayer clears last_stroke_end_doc.
    ctrl.set_shift_held(false);
    ctrl.begin_pointer(sx0, sy0, 1.0, 20.0);
    ctrl.end_pointer();
    ctrl.set_shift_held(true);
    assert!(ctrl.view_model().straight_line_preview_screen.is_some());
    let active_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::ClearLayer(active_id), 1440.0, 900.0);
    assert!(ctrl.view_model().straight_line_preview_screen.is_none());

    // Draw again, then SelectLayer clears last_stroke_end_doc.
    ctrl.set_shift_held(false);
    ctrl.begin_pointer(sx0, sy0, 1.0, 30.0);
    ctrl.end_pointer();
    ctrl.set_shift_held(true);
    assert!(ctrl.view_model().straight_line_preview_screen.is_some());
    let base_id = ctrl.view_model().layers[1].id;
    ctrl.apply_action(StudioAction::SelectLayer(base_id), 1440.0, 900.0);
    assert!(ctrl.view_model().straight_line_preview_screen.is_none());
}

#[test]
fn gpu_live_stroke_queues_dabs_mid_stroke_and_commits_deterministically_on_pen_up() {
    let mut ctrl = StudioController::new();
    ctrl.set_gpu_live_stroke_enabled(true);
    ctrl.apply_action(StudioAction::SetRadius(28.0), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.12, 0.28, 0.88, 1.0]),
        1440.0,
        900.0,
    );

    let [sx0, sy0] = ctrl.doc_to_screen(320.0, 320.0);
    let [sx1, sy1] = ctrl.doc_to_screen(480.0, 360.0);
    ctrl.begin_pointer(sx0, sy0, 0.8, 10.0);
    assert!(ctrl.is_gpu_live_stroke_active());
    assert!(!ctrl.has_live_dirty());

    ctrl.move_pointer(sx1, sy1, 0.9, 26.0);
    let (clear_first, dabs) = ctrl.take_gpu_live_frame_ops();
    assert!(clear_first);
    assert!(!dabs.is_empty());

    let before_commit = ctrl.composite_committed_rgba().unwrap();
    ctrl.end_pointer();
    assert!(!ctrl.is_gpu_live_stroke_active());
    assert!(ctrl.needs_gpu_live_clear());
    let after_commit = ctrl.composite_committed_rgba().unwrap();
    assert_ne!(before_commit, after_commit);

    // Non-eligible paths fall back to immediate CPU stroke: eraser & middle layer.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 1440.0, 900.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 40.0);
    assert!(!ctrl.is_gpu_live_stroke_active());
    ctrl.end_pointer();

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    let mid_id = ctrl.view_model().layers[1].id;
    ctrl.apply_action(StudioAction::SelectLayer(mid_id), 1440.0, 900.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 50.0);
    assert!(!ctrl.is_gpu_live_stroke_active());
    ctrl.end_pointer();
}

#[test]
fn global_pressure_curve_and_pen_buttons_persist_and_map_stylus_pressure() {
    use saier_brush::{GlobalPressureCurve, PressureCurvePreset};
    use saier_studio::prefs::{PenButtonAction, StudioPreferences};

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::ApplyPressureCurvePreset(PressureCurvePreset::Soft),
        1440.0,
        900.0,
    );
    assert!(ctrl.map_stylus_pressure(0.5) > 0.6);

    let custom = GlobalPressureCurve {
        points: [[0.0, 0.05], [0.35, 0.25], [0.7, 0.8], [1.0, 1.0]],
    };
    ctrl.apply_action(
        StudioAction::SetGlobalPressureCurve(custom.clone()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetPenButtonAction {
            button: 1,
            action: PenButtonAction::ToggleEraser,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetPenButtonAction {
            button: 2,
            action: PenButtonAction::BrushResize,
        },
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.pen_button_action(1), PenButtonAction::ToggleEraser);
    assert_eq!(ctrl.pen_button_action(2), PenButtonAction::BrushResize);

    let temp_dir = std::env::temp_dir().join(format!("saier_p2_prefs_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let path = temp_dir.join("prefs.json");
    let vm = ctrl.view_model();
    let prefs = StudioPreferences {
        pressure_curve: vm.global_pressure_curve.clone(),
        pen_button_1: vm.pen_button_1,
        pen_button_2: vm.pen_button_2,
        ..Default::default()
    };
    prefs.save_to_path(&path).unwrap();
    let loaded = StudioPreferences::load_from_path(&path);
    assert_eq!(loaded.pressure_curve, custom.sanitized());
    assert_eq!(loaded.pen_button_1, PenButtonAction::ToggleEraser);
    assert_eq!(loaded.pen_button_2, PenButtonAction::BrushResize);
}

#[test]
fn workspace_layout_presets_panel_swapping_and_split_view_persist() {
    use saier_studio::prefs::{
        DockSide, SplitViewMode, StudioPanelId, StudioPreferences, WorkspacePreset,
    };

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::SetWorkspacePreset(WorkspacePreset::LeftHanded),
        1440.0,
        900.0,
    );
    let vm = ctrl.view_model();
    assert_eq!(vm.workspace_layout.preset, WorkspacePreset::LeftHanded);
    assert_eq!(vm.workspace_layout.tool_strip_side, DockSide::Right);
    assert_eq!(
        vm.workspace_layout.panel_side(StudioPanelId::ColorWheel),
        DockSide::Right
    );
    assert_eq!(
        vm.workspace_layout.panel_side(StudioPanelId::Layers),
        DockSide::Left
    );

    ctrl.apply_action(
        StudioAction::SetWorkspacePreset(WorkspacePreset::MinimalFocus),
        1440.0,
        900.0,
    );
    assert!(!ctrl.view_model().show_left_dock);
    assert!(!ctrl.view_model().show_right_dock);

    // Moving Layers from Right -> Left automatically reveals the Left dock.
    ctrl.apply_action(
        StudioAction::TogglePanelSide(StudioPanelId::Layers),
        1440.0,
        900.0,
    );
    let vm2 = ctrl.view_model();
    assert!(vm2.show_left_dock);
    assert_eq!(
        vm2.workspace_layout.panel_side(StudioPanelId::Layers),
        DockSide::Left
    );

    ctrl.apply_action(
        StudioAction::TogglePanelCollapsed(StudioPanelId::Navigator),
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetSplitViewMode(SplitViewMode::CanvasMirror),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::ToggleSplitGrayscale, 1440.0, 900.0);
    let vm3 = ctrl.view_model();
    assert!(vm3.workspace_layout.is_collapsed(StudioPanelId::Navigator));
    assert_eq!(vm3.workspace_layout.split_view, SplitViewMode::CanvasMirror);
    assert!(vm3.workspace_layout.split_grayscale);
    let (sw, sh, rgba, rev) = ctrl.split_preview_pixels();
    assert!(sw > 0 && sh > 0 && rev > 0);
    assert_eq!(rgba.len(), (sw as usize) * (sh as usize) * 4);

    let temp_dir = std::env::temp_dir().join(format!("saier_p3_prefs_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let path = temp_dir.join("prefs.json");
    let prefs = StudioPreferences {
        workspace_layout: vm3.workspace_layout,
        ..Default::default()
    };
    prefs.save_to_path(&path).unwrap();
    let loaded = StudioPreferences::load_from_path(&path);
    assert_eq!(loaded.workspace_layout, prefs.workspace_layout);
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn prefs_backward_compat_migrates_legacy_recent_files_and_onboarding_defaults() {
    use saier_studio::prefs::{recent_thumbnail_key, StudioPreferences};

    let temp_dir = std::env::temp_dir().join(format!("saier_recent_compat_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();

    let legacy_artwork = temp_dir.join("legacy-sketch.saier");
    std::fs::write(&legacy_artwork, b"placeholder").unwrap();

    let legacy_json = serde_json::json!({
        "recent_files": [legacy_artwork.display().to_string()]
    });
    let prefs_path = temp_dir.join("preferences.json");
    std::fs::write(
        &prefs_path,
        serde_json::to_string_pretty(&legacy_json).unwrap(),
    )
    .unwrap();

    let loaded = StudioPreferences::load_from_path(&prefs_path);
    assert!(!loaded.onboarding_completed);
    assert!(loaded.show_welcome_on_startup);
    assert!(loaded.recent_artworks.is_empty());

    let migrated = loaded.resolved_recent_artworks();
    assert_eq!(migrated.len(), 1);
    assert_eq!(migrated[0].title, "legacy-sketch");
    assert!(!migrated[0].pinned);
    assert_eq!(
        migrated[0].thumbnail_key.as_deref(),
        Some(recent_thumbnail_key(&legacy_artwork.display().to_string()).as_str())
    );
    assert!(migrated[0].last_opened_unix_secs > 0);

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn startup_onboarding_and_welcome_lifecycle() {
    use saier_studio::controller::{ActivePopover, StudioAction, StudioController};
    use saier_studio::prefs::StudioPreferences;

    // 1. First-run launch with no initial file opens Onboarding step 0.
    let mut first_run = StudioController::new();
    first_run.apply_loaded_preferences(StudioPreferences::default(), false, true);
    let vm = first_run.view_model();
    assert_eq!(vm.active_popover, ActivePopover::Onboarding);
    assert!(!vm.onboarding_completed);
    assert_eq!(vm.onboarding_step, 0);

    first_run.apply_action(StudioAction::SetOnboardingStep(2), 1440.0, 900.0);
    assert_eq!(first_run.view_model().onboarding_step, 2);

    first_run.apply_action(StudioAction::CompleteOnboarding, 1440.0, 900.0);
    let vm_done = first_run.view_model();
    assert_eq!(vm_done.active_popover, ActivePopover::None);
    assert!(vm_done.onboarding_completed);

    // Pressing Esc / ClosePopovers on Onboarding also marks onboarding completed.
    let mut dismissed = StudioController::new();
    dismissed.apply_loaded_preferences(StudioPreferences::default(), false, true);
    assert_eq!(
        dismissed.view_model().active_popover,
        ActivePopover::Onboarding
    );
    dismissed.apply_action(StudioAction::ClosePopovers, 1440.0, 900.0);
    assert_eq!(dismissed.view_model().active_popover, ActivePopover::None);
    assert!(dismissed.view_model().onboarding_completed);

    // 2. Returning launch with welcome enabled opens Welcome Hub.
    let returning_prefs = StudioPreferences {
        onboarding_completed: true,
        show_welcome_on_startup: true,
        ..Default::default()
    };
    let mut returning = StudioController::new();
    returning.apply_loaded_preferences(returning_prefs, false, true);
    assert_eq!(
        returning.view_model().active_popover,
        ActivePopover::Welcome
    );

    // 3. Returning launch with show_welcome_on_startup = false keeps canvas clean.
    let quiet_prefs = StudioPreferences {
        onboarding_completed: true,
        show_welcome_on_startup: false,
        ..Default::default()
    };
    let mut quiet = StudioController::new();
    quiet.apply_loaded_preferences(quiet_prefs, false, true);
    assert_eq!(quiet.view_model().active_popover, ActivePopover::None);

    // 4. Launching directly into a file suppresses both Onboarding and Welcome.
    let mut with_file = StudioController::new();
    with_file.apply_loaded_preferences(StudioPreferences::default(), true, true);
    assert_eq!(with_file.view_model().active_popover, ActivePopover::None);
}

#[test]
fn recent_artworks_save_preview_pin_prune_and_clear() {
    use saier_storage::SaierProjectDb;
    use saier_studio::controller::{StudioAction, StudioController};
    use saier_studio::prefs::StudioPreferences;

    let temp_dir =
        std::env::temp_dir().join(format!("saier_recent_lifecycle_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();

    let path_a = temp_dir.join("alpha.saier");
    let path_b = temp_dir.join("beta.saier");
    let path_missing = temp_dir.join("gone.saier");

    let mut ctrl = StudioController::new();
    ctrl.apply_loaded_preferences(
        StudioPreferences {
            onboarding_completed: true,
            show_welcome_on_startup: false,
            ..Default::default()
        },
        false,
        false,
    );

    ctrl.begin_pointer(120.0, 120.0, 0.9, 1.0);
    ctrl.move_pointer(240.0, 220.0, 0.9, 2.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::SaveProjectAs(path_a.clone()), 1440.0, 900.0);

    // Verify embedded preview PNG persisted in `.saier` SQLite DB.
    let db = SaierProjectDb::open(&path_a).unwrap();
    let preview = db.load_preview_png().unwrap();
    assert!(preview.is_some());
    let (pw, ph, png_bytes) = preview.unwrap();
    assert!(pw > 0 && ph > 0);
    assert!(png_bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]));
    drop(db);

    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SaveProjectAs(path_b.clone()), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SaveProjectAs(path_missing.clone()),
        1440.0,
        900.0,
    );
    let _ = std::fs::remove_file(&path_missing);

    let vm = ctrl.view_model();
    assert_eq!(vm.recent_artworks.len(), 3);
    assert_eq!(vm.recent_files.len(), 3);
    let alpha_view = vm
        .recent_artworks
        .iter()
        .find(|e| e.title == "alpha")
        .unwrap();
    assert_eq!(alpha_view.width, 1024);
    assert_eq!(alpha_view.height, 1024);
    assert!(ctrl
        .recent_thumbnails()
        .contains_key(&alpha_view.thumbnail_key));

    // Pin alpha -> moves to top and survives ClearRecentArtworks.
    ctrl.apply_action(
        StudioAction::TogglePinRecentArtwork(path_a.display().to_string()),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().recent_artworks[0].title, "alpha");
    assert!(ctrl.view_model().recent_artworks[0].pinned);

    // PruneMissingRecentArtworks removes only path_missing.
    ctrl.apply_action(StudioAction::PruneMissingRecentArtworks, 1440.0, 900.0);
    let titles_after_prune: Vec<String> = ctrl
        .view_model()
        .recent_artworks
        .iter()
        .map(|e| e.title.clone())
        .collect();
    assert_eq!(titles_after_prune, vec!["alpha", "beta"]);

    // ClearRecentArtworks removes unpinned beta while keeping pinned alpha.
    ctrl.apply_action(StudioAction::ClearRecentArtworks, 1440.0, 900.0);
    let titles_after_clear: Vec<String> = ctrl
        .view_model()
        .recent_artworks
        .iter()
        .map(|e| e.title.clone())
        .collect();
    assert_eq!(titles_after_clear, vec!["alpha"]);

    // RemoveRecentArtwork explicitly removes even pinned entry.
    ctrl.apply_action(
        StudioAction::RemoveRecentArtwork(path_a.display().to_string()),
        1440.0,
        900.0,
    );
    assert!(ctrl.view_model().recent_artworks.is_empty());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn open_recent_artwork_smart_tab_behavior() {
    use saier_studio::controller::{ActivePopover, StudioAction, StudioController};
    use saier_studio::prefs::StudioPreferences;

    let temp_dir = std::env::temp_dir().join(format!("saier_recent_tabs_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();

    let path_a = temp_dir.join("art_a.saier");
    let path_b = temp_dir.join("art_b.saier");

    let mut seed = StudioController::new();
    seed.apply_action(
        StudioAction::NewCanvas {
            width: 800,
            height: 600,
        },
        1440.0,
        900.0,
    );
    seed.apply_action(StudioAction::SaveProjectAs(path_a.clone()), 1440.0, 900.0);
    seed.apply_action(
        StudioAction::NewCanvas {
            width: 640,
            height: 480,
        },
        1440.0,
        900.0,
    );
    seed.apply_action(StudioAction::SaveProjectAs(path_b.clone()), 1440.0, 900.0);

    // 1. Clean unbound tab reuses current tab and closes Welcome.
    let mut ctrl = StudioController::new();
    ctrl.apply_loaded_preferences(
        StudioPreferences {
            onboarding_completed: true,
            show_welcome_on_startup: true,
            ..Default::default()
        },
        false,
        true,
    );
    assert_eq!(ctrl.view_model().active_popover, ActivePopover::Welcome);
    ctrl.apply_action(
        StudioAction::OpenRecentArtwork(path_a.clone()),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().tabs.len(), 1);
    assert_eq!(ctrl.canvas_size(), (800, 600));
    assert_eq!(ctrl.view_model().active_popover, ActivePopover::None);

    // 2. Dirty or already-bound tab opens a second tab for path_b.
    ctrl.begin_pointer(720.0, 450.0, 0.8, 1.0);
    ctrl.move_pointer(760.0, 480.0, 0.8, 2.0);
    ctrl.end_pointer();
    assert!(ctrl.has_unsaved_changes());
    ctrl.apply_action(
        StudioAction::OpenRecentArtwork(path_b.clone()),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().tabs.len(), 2);
    assert_eq!(ctrl.view_model().active_tab_index, 1);
    assert_eq!(ctrl.canvas_size(), (640, 480));
    assert!(ctrl.view_model().tabs[0].dirty);

    // 3. Reopening path_a switches back to tab 0 without creating a third tab.
    ctrl.apply_action(StudioAction::OpenWelcomeHub, 1440.0, 900.0);
    assert_eq!(ctrl.view_model().active_popover, ActivePopover::Welcome);
    ctrl.apply_action(
        StudioAction::OpenRecentArtwork(path_a.clone()),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().tabs.len(), 2);
    assert_eq!(ctrl.view_model().active_tab_index, 0);
    assert_eq!(ctrl.view_model().active_popover, ActivePopover::None);

    // 4. Opening a missing file leaves Welcome open with a clear error message.
    let missing = temp_dir.join("missing.saier");
    ctrl.apply_action(StudioAction::OpenWelcomeHub, 1440.0, 900.0);
    ctrl.apply_action(StudioAction::OpenRecentArtwork(missing), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().active_popover, ActivePopover::Welcome);

    let _ = std::fs::remove_dir_all(&temp_dir);
}
