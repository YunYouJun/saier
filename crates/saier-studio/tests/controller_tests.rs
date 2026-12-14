use saier_scene::{
    AdjustmentSpec, BlendMode, NodeContent, RectU32, RulerLayerKind, RulerLayerSpec, SelectionOp,
    SemanticRole, TextAlign, TextLayerSpec, TextOrientation,
};
use saier_studio::controller::{
    ActivePopover, ActiveTool, ReplaySource, StudioAction, StudioController, TransformMode,
    NAV_SIZE,
};
use saier_studio::prefs::{StudioPreferences, StylusBackendPref};
use saier_studio::rulers::{
    snap_stroke_point, snap_stroke_point_to_ruler_layer, RulerMode, RulerState, SymmetryMode,
};
use saier_studio::scratchpad::ScratchpadState;
use saier_studio::stylus_backend::{resolve_effective_backend, sdl_stylus_hints};
use saier_studio::text_edit::TextEditKeyAction;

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
    assert!(ctrl.is_text_editing());
    assert_eq!(ctrl.view_model().layers.len(), layers_before);
    ctrl.apply_action(StudioAction::CommitTextEdit, 1440.0, 900.0);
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
fn group_fringe_refreshes_tile_edges_during_paint_erase_and_fill() {
    use StudioAction as A;
    let mut ctrl = StudioController::new();
    let set = |ctrl: &mut StudioController, action| ctrl.apply_action(action, 1440., 900.);
    set(
        &mut ctrl,
        A::NewCanvas {
            width: 512,
            height: 192,
        },
    );
    set(&mut ctrl, A::AddGroupLayer);
    let group_id = ctrl.view_model().active_layer.unwrap().id;
    set(
        &mut ctrl,
        A::SetLayerWatercolorFringe {
            id: group_id,
            fringe: 1.,
        },
    );
    set(&mut ctrl, A::AddRasterLayer);
    let layer_id = ctrl.view_model().active_layer.unwrap().id;
    set(&mut ctrl, A::MoveLayerIntoGroup { layer_id, group_id });
    set(&mut ctrl, A::SelectLayer(layer_id));
    ctrl.set_gpu_live_stroke_enabled(false);
    ctrl.sync_committed_cache_full().unwrap();
    for (tool, radius) in [(ActiveTool::Pen, 40.), (ActiveTool::Eraser, 16.)] {
        set(&mut ctrl, A::SelectTool(tool));
        set(&mut ctrl, A::SetColor([0.9, 0.2, 0.1, 1.]));
        set(&mut ctrl, A::SetHardness(1.));
        set(&mut ctrl, A::SetRadius(radius));
        let [x, y] = ctrl.doc_to_screen(256. - radius, 96.);
        ctrl.begin_pointer(x, y, 1., 0.);
        let updates = ctrl.flush_live_dirty_rects();
        assert!(updates.iter().any(|(rect, _)| rect.x == 256));
        ctrl.end_pointer();
        ctrl.flush_live_dirty_rects();
        assert!(ctrl.committed_rgba_cache() == ctrl.composite_committed_rgba().unwrap());
    }
    // Constrain a fill to one side of the tile boundary. The display wave
    // must also refresh the adjacent column, without enlarging the selection.
    set(&mut ctrl, A::SelectTool(ActiveTool::SelectRect));
    let [x, y] = ctrl.doc_to_screen(256., 60.);
    let [u, v] = ctrl.doc_to_screen(300., 136.);
    ctrl.begin_pointer(x, y, 1., 20.);
    ctrl.move_pointer(u, v, 1., 28.);
    ctrl.end_pointer();
    set(&mut ctrl, A::SelectTool(ActiveTool::FloodFill));
    let [x, y] = ctrl.doc_to_screen(275., 96.);
    ctrl.begin_pointer(x, y, 1., 40.);
    ctrl.end_pointer();
    assert!(ctrl.tick_fill_spread(1.));
    let updates = ctrl.flush_live_dirty_rects();
    assert_eq!(updates[0].0.x, 255);
    assert!(ctrl.committed_rgba_cache() == ctrl.composite_committed_rgba().unwrap());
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

#[test]
fn sai2_mixing_blur_bristle_tip_and_min_size_density_work_in_controller() {
    use saier_studio::controller::{ActiveTool, StudioAction, StudioController};

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        800.0,
        600.0,
    );

    // 1. Configure Pen with bristle tip, min_size/min_density, and blending > 0
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushTip("bristle".to_owned()),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetBrushMinSize(0.25), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetBrushMinDensity(0.4), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetRadius(16.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 1.0, 1.0]), 800.0, 600.0);

    let vm = ctrl.view_model();
    assert_eq!(vm.active_tip_id, "bristle");
    assert!((vm.brush_min_size - 0.25).abs() < 1e-4);
    assert!((vm.brush_min_density - 0.4).abs() < 1e-4);

    // Paint blue patch
    let [sx0, sy0] = ctrl.doc_to_screen(80.0, 128.0);
    let [sx1, sy1] = ctrl.doc_to_screen(160.0, 128.0);
    ctrl.begin_pointer(sx0, sy0, 0.9, 1.0);
    ctrl.move_pointer(sx1, sy1, 0.9, 16.0);
    ctrl.end_pointer();

    // Paint red across it with Pen blending = 0.7 -> commits mixed stroke
    ctrl.apply_action(StudioAction::SetBrushBlending(0.7), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
    let [mx0, my0] = ctrl.doc_to_screen(96.0, 128.0);
    let [mx1, my1] = ctrl.doc_to_screen(140.0, 128.0);
    ctrl.begin_pointer(mx0, my0, 0.85, 32.0);
    ctrl.move_pointer(mx1, my1, 0.85, 48.0);
    ctrl.end_pointer();
    assert!(ctrl.has_unsaved_changes());

    // 2. Switch to Blur tool and soften edge, then verify Undo restores pre-blur pixels
    let before_blur = ctrl.sync_committed_cache_full().unwrap().to_vec();
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Blur), 800.0, 600.0);
    assert_eq!(ctrl.view_model().tool, ActiveTool::Blur);
    ctrl.begin_pointer(mx0, my0, 0.9, 64.0);
    ctrl.move_pointer(mx1, my1, 0.9, 80.0);
    ctrl.end_pointer();
    let after_blur = ctrl.sync_committed_cache_full().unwrap().to_vec();
    assert_ne!(before_blur, after_blur);
    ctrl.apply_action(StudioAction::Undo, 800.0, 600.0);
    let after_undo = ctrl.sync_committed_cache_full().unwrap().to_vec();
    assert_eq!(before_blur, after_undo);
}

#[test]
fn sai2_vector_line_split_join_per_stroke_edits_and_transform() {
    use saier_scene::NodeContent;
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, 1280.0, 800.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    assert!(ctrl.view_model().active_layer_is_vector);

    // 1. VectorLine places sharp corner points (`corner == true`)
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorLine),
        1280.0,
        800.0,
    );
    for (dx, dy, t) in [
        (100.0, 100.0, 1.0),
        (220.0, 100.0, 10.0),
        (220.0, 220.0, 20.0),
    ] {
        let [sx, sy] = ctrl.doc_to_screen(dx, dy);
        ctrl.begin_pointer(sx, sy, 1.0, t);
        ctrl.end_pointer();
    }
    ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 1280.0, 800.0);

    let snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &snap.node(vec_id).unwrap().content else {
        panic!("expected vector node");
    };
    assert_eq!(strokes.len(), 1);
    let s1_id = strokes[0].id;
    assert_eq!(strokes[0].points.len(), 3);
    assert!(strokes[0].points.iter().all(|p| p.corner));

    // 2. Select stroke + anchor in VectorEdit, edit width/color/preset, toggle corner
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorEdit),
        1280.0,
        800.0,
    );
    let [mx, my] = ctrl.doc_to_screen(220.0, 100.0);
    ctrl.begin_pointer(mx, my, 1.0, 30.0);
    ctrl.end_pointer();
    let vm = ctrl.view_model();
    assert_eq!(vm.selected_vector_stroke_ids, vec![s1_id]);
    assert_eq!(vm.selected_vector_anchor, Some((s1_id, 1)));
    assert_eq!(vm.selected_vector_anchor_corner, Some(true));

    ctrl.apply_action(
        StudioAction::SetSelectedVectorStrokesWidth(12.0),
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::SetSelectedVectorStrokesColor([0.1, 0.8, 0.2, 1.0]),
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::SetSelectedVectorStrokesBrushPreset("pencil".to_owned()),
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::ToggleSelectedVectorAnchorCorner,
        1280.0,
        800.0,
    );

    let snap2 = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: st2, .. } = &snap2.node(vec_id).unwrap().content else {
        panic!("expected vector node");
    };
    assert!((st2[0].width - 12.0).abs() < 1e-4);
    assert!((st2[0].color[1] - 0.8).abs() < 1e-4);
    assert_eq!(st2[0].brush_preset_id, "pencil");
    assert!(!st2[0].points[1].corner);

    // 3. Split stroke at interior anchor -> 2 strokes, then Join back into 1 stroke + Undo
    ctrl.apply_action(StudioAction::SplitSelectedVectorStroke, 1280.0, 800.0);
    let snap3 = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: st3, .. } = &snap3.node(vec_id).unwrap().content else {
        panic!("expected vector node");
    };
    assert_eq!(st3.len(), 2);
    assert_eq!(ctrl.view_model().selected_vector_stroke_ids.len(), 2);

    ctrl.apply_action(StudioAction::JoinSelectedVectorStrokes, 1280.0, 800.0);
    let snap4 = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: st4, .. } = &snap4.node(vec_id).unwrap().content else {
        panic!("expected vector node");
    };
    assert_eq!(st4.len(), 1);
    assert_eq!(st4[0].points.len(), 3);

    // 4. Transform selected stroke + verify Undo restores
    let before_pt0 = st4[0].points[0];
    ctrl.apply_action(
        StudioAction::TransformSelectedVectorStrokes {
            dx: 40.0,
            dy: -20.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_rad: 0.0,
        },
        1280.0,
        800.0,
    );
    let snap5 = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: st5, .. } = &snap5.node(vec_id).unwrap().content else {
        panic!("expected vector node");
    };
    assert!((st5[0].points[0].x - (before_pt0.x + 40.0)).abs() < 1e-3);
    assert!((st5[0].points[0].y - (before_pt0.y - 20.0)).abs() < 1e-3);

    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);
    let snap6 = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: st6, .. } = &snap6.node(vec_id).unwrap().content else {
        panic!("expected vector node");
    };
    assert!((st6[0].points[0].x - before_pt0.x).abs() < 1e-3);
}

#[test]
fn phase3_lock_sel_source_ellipse_fill_stroke_multilayer_mesh_and_dpi() {
    use saier_scene::{BlendMode, LayerPaperTexture};
    use saier_studio::controller::{px_to_inches, px_to_mm, TransformMode};

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1280.0,
        800.0,
    );

    // 1. Canvas DPI + unit conversion + Undo/Redo
    assert!((ctrl.view_model().canvas_dpi - 300.0).abs() < 1e-3);
    assert!((px_to_inches(300.0, 300.0) - 1.0).abs() < 1e-4);
    assert!((px_to_mm(300.0, 300.0) - 25.4).abs() < 1e-3);
    ctrl.apply_action(StudioAction::SetCanvasDpi(600.0), 1280.0, 800.0);
    assert!((ctrl.view_model().canvas_dpi - 600.0).abs() < 1e-3);
    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);
    assert!((ctrl.view_model().canvas_dpi - 300.0).abs() < 1e-3);
    ctrl.apply_action(StudioAction::Redo, 1280.0, 800.0);
    assert!((ctrl.view_model().canvas_dpi - 600.0).abs() < 1e-3);

    // 2. ActiveTool::SelectEllipse + FillSelection + StrokeSelection + Layer Lock Guard
    let base_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectEllipse),
        1280.0,
        800.0,
    );
    let [ex0, ey0] = ctrl.doc_to_screen(40.0, 40.0);
    let [ex1, ey1] = ctrl.doc_to_screen(120.0, 100.0);
    ctrl.begin_pointer(ex0, ey0, 1.0, 1.0);
    ctrl.move_pointer(ex1, ey1, 1.0, 10.0);
    ctrl.end_pointer();
    assert!(ctrl.view_model().has_selection);

    ctrl.apply_action(StudioAction::SetColor([0.9, 0.1, 0.1, 1.0]), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::FillSelection, 1280.0, 800.0);
    let after_fill = ctrl.sync_committed_cache_full().unwrap().to_vec();
    assert!(after_fill[(70 * 256 + 80) * 4 + 3] > 0);

    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.9, 1.0]), 1280.0, 800.0);
    ctrl.apply_action(
        StudioAction::StrokeSelection { width_px: 4.0 },
        1280.0,
        800.0,
    );
    let after_stroke = ctrl.sync_committed_cache_full().unwrap().to_vec();
    assert_ne!(after_fill, after_stroke);

    // Lock base layer -> ClearLayer / FillSelection / DeleteLayer are blocked!
    ctrl.apply_action(StudioAction::SetLayerLocked(base_id, true), 1280.0, 800.0);
    assert!(ctrl.view_model().active_layer.unwrap().locked);
    ctrl.apply_action(StudioAction::ClearLayer(base_id), 1280.0, 800.0);
    assert_eq!(
        ctrl.sync_committed_cache_full().unwrap().to_vec(),
        after_stroke
    );
    ctrl.apply_action(StudioAction::SetLayerLocked(base_id, false), 1280.0, 800.0);

    // 3. Blend modes Shade/Shine/BinaryColor & Paper texture + selection_source
    ctrl.apply_action(
        StudioAction::SetLayerBlendMode(base_id, BlendMode::Shade),
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::SetLayerPaperTexture {
            id: base_id,
            texture: Some(LayerPaperTexture {
                kind: "canvas".to_owned(),
                scale: 1.0,
                strength: 0.5,
            }),
        },
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::SetLayerSelectionSource(base_id, true),
        1280.0,
        800.0,
    );
    assert!(ctrl.view_model().active_layer.unwrap().selection_source);

    // 4. Multi-layer select + Multi-layer Free Transform + Dynamic MeshWarp (2..=8)
    ctrl.apply_action(StudioAction::Deselect, 1280.0, 800.0);
    ctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    let top_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1280.0, 800.0);
    let [px0, py0] = ctrl.doc_to_screen(140.0, 140.0);
    let [px1, py1] = ctrl.doc_to_screen(180.0, 180.0);
    ctrl.begin_pointer(px0, py0, 1.0, 20.0);
    ctrl.move_pointer(px1, py1, 1.0, 30.0);
    ctrl.end_pointer();

    ctrl.apply_action(
        StudioAction::SelectLayerMulti {
            id: base_id,
            additive: true,
            range: false,
        },
        1280.0,
        800.0,
    );
    assert_eq!(ctrl.view_model().selected_layer_ids.len(), 2);

    ctrl.apply_action(StudioAction::BeginFreeTransform, 1280.0, 800.0);
    assert!(ctrl.view_model().free_transform_active);
    ctrl.apply_action(
        StudioAction::SetTransformMode(TransformMode::MeshWarp),
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::SetTransformMeshGrid { cols: 6, rows: 5 },
        1280.0,
        800.0,
    );
    let vm_mesh = ctrl.view_model();
    assert_eq!(vm_mesh.transform_mesh_cols, 6);
    assert_eq!(vm_mesh.transform_mesh_rows, 5);
    assert_eq!(vm_mesh.transform_mesh_points_screen.len(), 30);

    ctrl.apply_action(
        StudioAction::SetTransformMeshPoint {
            index: 0,
            pos: [24.0, 24.0],
        },
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::CommitFreeTransform, 1280.0, 800.0);
    assert!(!ctrl.view_model().free_transform_active);

    // Group selected layers cleanly
    ctrl.apply_action(StudioAction::SelectLayer(base_id), 1280.0, 800.0);
    ctrl.apply_action(
        StudioAction::SelectLayerMulti {
            id: top_id,
            additive: true,
            range: false,
        },
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::GroupSelectedLayers, 1280.0, 800.0);
    assert!(ctrl.view_model().active_layer.unwrap().is_group);
}

#[test]
fn phase4_editable_text_layers_cjk_vertical_outline_persist_and_rasterize() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1280.0,
        800.0,
    );

    let initial_spec = TextLayerSpec {
        text: "云绘SAI2".to_owned(),
        font_size: 40.0,
        outline_width: 2.0,
        x: 64.0,
        y: 64.0,
        ..TextLayerSpec::default()
    };
    ctrl.apply_action(
        StudioAction::AddTextLayer(initial_spec.clone()),
        1280.0,
        800.0,
    );
    let active = ctrl.view_model().active_layer.unwrap();
    let text_id = active.id;
    assert_eq!(active.text_spec.as_ref().unwrap().text, "云绘SAI2");
    assert!(active.tile_count > 0);

    // Edit text, orientation (vertical), size, and outline cleanly
    let vert_spec = TextLayerSpec {
        text: "竖排测试".to_owned(),
        font_size: 56.0,
        orientation: TextOrientation::Vertical,
        outline_width: 3.0,
        ..initial_spec
    };
    ctrl.apply_action(
        StudioAction::UpdateTextLayer {
            id: text_id,
            spec: vert_spec.clone(),
        },
        1280.0,
        800.0,
    );
    let updated = ctrl.view_model().active_layer.unwrap();
    assert_eq!(updated.text_spec.as_ref().unwrap().text, "竖排测试");
    assert_eq!(
        updated.text_spec.as_ref().unwrap().orientation,
        TextOrientation::Vertical
    );
    assert!(updated.tile_count > 0);

    // Undo restores original horizontal spec; Redo reapplies vertical spec
    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);
    assert_eq!(
        ctrl.view_model()
            .active_layer
            .unwrap()
            .text_spec
            .unwrap()
            .text,
        "云绘SAI2"
    );
    ctrl.apply_action(StudioAction::Redo, 1280.0, 800.0);
    assert_eq!(
        ctrl.view_model()
            .active_layer
            .unwrap()
            .text_spec
            .unwrap()
            .text,
        "竖排测试"
    );

    // Persist to .saier and reload in fresh controller
    let tmp_path = std::env::temp_dir().join(format!(
        "saier-phase4-text-{}-{}.saier",
        std::process::id(),
        1
    ));
    let _ = std::fs::remove_file(&tmp_path);
    ctrl.apply_action(StudioAction::SaveProjectAs(tmp_path.clone()), 1280.0, 800.0);
    let mut reloaded = StudioController::new();
    reloaded.apply_action(
        StudioAction::LoadProjectFrom(tmp_path.clone()),
        1280.0,
        800.0,
    );
    let _ = std::fs::remove_file(&tmp_path);

    let snap = reloaded.store().snapshot("main").unwrap();
    let has_text_node = snap.nodes.values().any(|n| {
        matches!(
            &n.content,
            NodeContent::Text { spec, cached_tiles }
                if spec.text == "竖排测试"
                    && spec.orientation == TextOrientation::Vertical
                    && !cached_tiles.is_empty()
        )
    });
    assert!(has_text_node);

    // Rasterize converts editable text layer into Raster layer
    reloaded.apply_action(StudioAction::SelectLayer(text_id), 1280.0, 800.0);
    reloaded.apply_action(StudioAction::RasterizeTextLayer(text_id), 1280.0, 800.0);
    let after_rast = reloaded.view_model().active_layer.unwrap();
    assert!(after_rast.text_spec.is_none());
    assert!(after_rast.tile_count > 0);
}

#[test]
fn phase4_independent_ruler_layers_snap_visibility_and_persist() {
    // 1. Unit accuracy check for parallel, concentric, and perspective rulers
    let parallel_spec = RulerLayerSpec {
        kind: RulerLayerKind::Parallel,
        origin: [200.0, 200.0],
        angle_rad: 0.0,
        ..RulerLayerSpec::default()
    };
    let snapped_p =
        snap_stroke_point_to_ruler_layer(&parallel_spec, Some([100.0, 150.0]), [240.0, 210.0]);
    assert!((snapped_p[0] - 240.0).abs() < 1e-3);
    assert!((snapped_p[1] - 150.0).abs() < 1e-3);

    let concentric_spec = RulerLayerSpec {
        kind: RulerLayerKind::Concentric,
        origin: [200.0, 200.0],
        ..RulerLayerSpec::default()
    };
    let snapped_c =
        snap_stroke_point_to_ruler_layer(&concentric_spec, Some([300.0, 200.0]), [200.0, 250.0]);
    let dist_c = (snapped_c[0] - 200.0).hypot(snapped_c[1] - 200.0);
    assert!((dist_c - 100.0).abs() < 1e-3);

    let persp_spec = RulerLayerSpec {
        kind: RulerLayerKind::Perspective2P,
        vp_a: [50.0, 250.0],
        vp_b: [450.0, 250.0],
        snap_vertical: true,
        ..RulerLayerSpec::default()
    };
    let snapped_v =
        snap_stroke_point_to_ruler_layer(&persp_spec, Some([250.0, 120.0]), [255.0, 300.0]);
    assert!((snapped_v[0] - 250.0).abs() < 1e-3);

    // 2. Controller integration: stroke snapping + visibility toggle + .saier persistence
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    let paint_layer_id = ctrl.view_model().active_layer.unwrap().id;

    ctrl.apply_action(
        StudioAction::AddRulerLayer(RulerLayerKind::Parallel),
        1280.0,
        800.0,
    );
    let ruler_id = ctrl.view_model().active_layer.unwrap().id;
    assert_eq!(ctrl.view_model().ruler_layers.len(), 1);

    ctrl.apply_action(StudioAction::SelectLayer(paint_layer_id), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1280.0, 800.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.9, 0.15, 0.15, 1.0]),
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(8.0), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::SetStabilizerLevel(0), 1280.0, 800.0);

    let [sx0, sy0] = ctrl.doc_to_screen(80.0, 140.0);
    let [sx1, sy1] = ctrl.doc_to_screen(240.0, 230.0);
    let [sx_snap, sy_snap] = ctrl.doc_to_screen(240.0, 140.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 10.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 30.0);
    ctrl.end_pointer();

    // Parallel horizontal ruler keeps y=140 instead of jumping down to y=230
    let on_snap_col = ctrl.sample_color_at_screen(sx_snap, sy_snap).unwrap();
    let off_snap_col = ctrl.sample_color_at_screen(sx1, sy1).unwrap();
    assert!(
        on_snap_col[0] > 0.7 && on_snap_col[1] < 0.6,
        "expected snapped red at (240,140), got on={on_snap_col:?}, off={off_snap_col:?}"
    );
    assert!(
        off_snap_col[0] > 0.85 && off_snap_col[1] > 0.85,
        "expected white at unsnapped (240,230), got off={off_snap_col:?}"
    );

    // Hiding the ruler layer disables snapping cleanly
    ctrl.apply_action(
        StudioAction::SetLayerVisible(ruler_id, false),
        1280.0,
        800.0,
    );
    let [ux0, uy0] = ctrl.doc_to_screen(80.0, 300.0);
    let [ux1, uy1] = ctrl.doc_to_screen(240.0, 380.0);
    ctrl.begin_pointer(ux0, uy0, 1.0, 40.0);
    ctrl.move_pointer(ux1, uy1, 1.0, 60.0);
    ctrl.end_pointer();
    let free_col = ctrl.sample_color_at_screen(ux1, uy1).unwrap();
    assert!(
        free_col[0] > 0.7 && free_col[1] < 0.6,
        "expected unsnapped red at (240,380), got free={free_col:?}"
    );

    // Persistence roundtrip preserves NodeContent::Ruler
    let tmp_path = std::env::temp_dir().join(format!(
        "saier-phase4-ruler-{}-{}.saier",
        std::process::id(),
        2
    ));
    let _ = std::fs::remove_file(&tmp_path);
    ctrl.apply_action(StudioAction::SaveProjectAs(tmp_path.clone()), 1280.0, 800.0);
    let mut reloaded = StudioController::new();
    reloaded.apply_action(
        StudioAction::LoadProjectFrom(tmp_path.clone()),
        1280.0,
        800.0,
    );
    let _ = std::fs::remove_file(&tmp_path);
    assert!(reloaded
        .view_model()
        .ruler_layers
        .iter()
        .any(|r| r.spec.kind == RulerLayerKind::Parallel));
}

#[test]
fn phase4_stylus_backend_selector_prefs_roundtrip_and_sdl_hints() {
    use saier_studio::stylus_backend::supported_backends;

    let auto_hints = sdl_stylus_hints(StylusBackendPref::Auto);
    assert!(auto_hints.contains(&("SDL_PEN_MOUSE_EVENTS", "0")));
    #[cfg(target_os = "windows")]
    {
        assert!(supported_backends().contains(&StylusBackendPref::WindowsInk));
        assert!(supported_backends().contains(&StylusBackendPref::Wintab));
        assert_eq!(
            resolve_effective_backend(StylusBackendPref::WindowsInk),
            StylusBackendPref::WindowsInk
        );
        assert_eq!(
            resolve_effective_backend(StylusBackendPref::Wintab),
            StylusBackendPref::Wintab
        );
    }
    #[cfg(not(target_os = "windows"))]
    {
        assert_eq!(supported_backends(), &[StylusBackendPref::Auto]);
        assert_eq!(
            resolve_effective_backend(StylusBackendPref::Wintab),
            StylusBackendPref::Auto
        );
        assert!(
            sdl_stylus_hints(StylusBackendPref::Wintab).contains(&("SDL_PEN_MOUSE_EVENTS", "0"))
        );
    }

    // Backwards-compatible deserialization when stylus_backend field is absent
    let legacy: StudioPreferences = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy.stylus_backend, StylusBackendPref::Auto);

    let mut ctrl = StudioController::new();
    assert_eq!(ctrl.view_model().stylus_backend, StylusBackendPref::Auto);
    ctrl.apply_action(
        StudioAction::SetStylusBackend(StylusBackendPref::Wintab),
        1280.0,
        800.0,
    );
    assert_eq!(ctrl.view_model().stylus_backend, StylusBackendPref::Wintab);

    let prefs = StudioPreferences {
        stylus_backend: StylusBackendPref::WindowsInk,
        ..StudioPreferences::default()
    };
    let json = serde_json::to_string(&prefs).unwrap();
    let decoded: StudioPreferences = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.stylus_backend, StylusBackendPref::WindowsInk);

    let mut ctrl2 = StudioController::new();
    ctrl2.apply_loaded_preferences(decoded, true, false);
    assert_eq!(
        ctrl2.view_model().stylus_backend,
        StylusBackendPref::WindowsInk
    );
}

#[test]
fn codex_p1_p2_regression_suite() {
    // 1. [P1 #1] Tab isolation prevents cross-document layer deletion
    let mut ctrl = StudioController::new();
    let first_id = ctrl.view_model().layers[0].id;
    let last_id = ctrl.view_model().layers.last().unwrap().id;
    ctrl.apply_action(StudioAction::SelectLayer(first_id), 1280.0, 800.0);
    ctrl.apply_action(
        StudioAction::SelectLayerMulti {
            id: last_id,
            additive: true,
            range: false,
        },
        1280.0,
        800.0,
    );
    assert_eq!(ctrl.view_model().selected_layer_ids.len(), 2);

    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 256,
            height: 256,
        },
        1280.0,
        800.0,
    );
    let new_tab_layer_count = ctrl.view_model().layers.len();
    ctrl.apply_action(StudioAction::DeleteSelectedLayers, 1280.0, 800.0);
    // Single-selected active layer in new tab cannot delete unrelated layers (e.g. NodeId(1), NodeId(3))
    assert_eq!(ctrl.view_model().layers.len(), new_tab_layer_count - 1);

    // 2. [P1 #2, P2 #3, P2 #10] Vector lock_alpha edit, layer lock guard, and split stroke order
    let mut vctrl = StudioController::new();
    vctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1280.0,
        800.0,
    );
    vctrl.apply_action(StudioAction::AddVectorLayer, 1280.0, 800.0);
    let vec_id = vctrl.view_model().active_layer.unwrap().id;
    assert_eq!(vctrl.view_model().active_layer.unwrap().kind_id, "vector");
    vctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorLine),
        1280.0,
        800.0,
    );
    for (x, y) in [(40.0, 80.0), (140.0, 80.0), (240.0, 80.0)] {
        let [sx, sy] = vctrl.doc_to_screen(x, y);
        vctrl.begin_pointer(sx, sy, 1.0, 10.0);
        vctrl.end_pointer();
    }
    vctrl.apply_action(StudioAction::CommitActiveVectorCurve, 1280.0, 800.0);
    let s1_id = vctrl.view_model().selected_vector_stroke_ids[0];

    // Add a second stroke on top
    for (x, y) in [(100.0, 120.0), (180.0, 120.0)] {
        let [sx, sy] = vctrl.doc_to_screen(x, y);
        vctrl.begin_pointer(sx, sy, 1.0, 20.0);
        vctrl.end_pointer();
    }
    vctrl.apply_action(StudioAction::CommitActiveVectorCurve, 1280.0, 800.0);
    let s2_id = vctrl.view_model().selected_vector_stroke_ids[0];

    // Enable alpha lock on the vector layer & edit stroke width -> artwork must remain visible!
    vctrl.apply_action(StudioAction::SetLayerLockAlpha(vec_id, true), 1280.0, 800.0);
    vctrl.apply_action(
        StudioAction::SelectVectorStroke {
            stroke_id: s1_id,
            additive: false,
        },
        1280.0,
        800.0,
    );
    vctrl.apply_action(
        StudioAction::SetSelectedVectorStrokesWidth(12.0),
        1280.0,
        800.0,
    );
    assert!(
        vctrl.view_model().active_layer.unwrap().tile_count > 0,
        "vector edit under lock_alpha must keep cached tiles populated"
    );

    // Split s1 at its middle anchor -> s2 must remain last (topmost) in stroke list
    let [mx, my] = vctrl.doc_to_screen(140.0, 80.0);
    vctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorEdit),
        1280.0,
        800.0,
    );
    vctrl.begin_pointer(mx, my, 1.0, 30.0);
    vctrl.end_pointer();
    vctrl.apply_action(StudioAction::SplitSelectedVectorStroke, 1280.0, 800.0);
    let snap_split = vctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &snap_split.node(vec_id).unwrap().content else {
        panic!("expected vector node");
    };
    assert_eq!(strokes.len(), 3);
    assert_eq!(
        strokes.last().unwrap().id,
        s2_id,
        "splitting earlier stroke must preserve later stroke on top"
    );

    // Locked vector layer blocks mutations
    vctrl.apply_action(StudioAction::SetLayerLocked(vec_id, true), 1280.0, 800.0);
    vctrl.apply_action(
        StudioAction::SetSelectedVectorStrokesWidth(24.0),
        1280.0,
        800.0,
    );
    let snap_locked = vctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: locked_strokes,
        ..
    } = &snap_locked.node(vec_id).unwrap().content
    else {
        panic!("expected vector node");
    };
    assert!(
        locked_strokes.iter().all(|s| (s.width - 24.0).abs() > 1.0),
        "locked vector layer must block stroke width edits"
    );
    vctrl.apply_action(StudioAction::SetLayerLocked(vec_id, false), 1280.0, 800.0);

    // 3. [P2 #7 & #8] Selection-scoped vector FT + PerspectiveDeform commit
    // Select around s2 (y=120) so earlier strokes (y=80) remain unaffected
    vctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectRect),
        1280.0,
        800.0,
    );
    let [r0x, r0y] = vctrl.doc_to_screen(90.0, 105.0);
    let [r1x, r1y] = vctrl.doc_to_screen(190.0, 135.0);
    vctrl.begin_pointer(r0x, r0y, 1.0, 40.0);
    vctrl.move_pointer(r1x, r1y, 1.0, 45.0);
    vctrl.end_pointer();
    vctrl.apply_action(StudioAction::BeginFreeTransform, 1280.0, 800.0);
    assert!(vctrl.view_model().free_transform_active);
    vctrl.apply_action(
        StudioAction::SetTransformMode(TransformMode::PerspectiveDeform),
        1280.0,
        800.0,
    );
    let corners = vctrl.view_model().transform_corners_screen.unwrap();
    // Drag top-right corner down-right in perspective mode
    vctrl.begin_pointer(corners[1][0], corners[1][1], 1.0, 50.0);
    vctrl.move_pointer(corners[1][0] + 20.0, corners[1][1] + 40.0, 1.0, 55.0);
    vctrl.end_pointer();
    vctrl.apply_action(StudioAction::CommitFreeTransform, 1280.0, 800.0);

    let snap_ft = vctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: ft_strokes,
        ..
    } = &snap_ft.node(vec_id).unwrap().content
    else {
        panic!("expected vector node");
    };
    // Stroke 0 (y=80) was outside selection -> unchanged
    assert!((ft_strokes[0].points[0].y - 80.0).abs() < 1e-2);
    // Stroke s2 (at bottom) was inside selection -> moved cleanly by perspective transform
    let moved_s2 = ft_strokes.iter().find(|s| s.id == s2_id).unwrap();
    assert!((moved_s2.points[1].y - 120.0).abs() > 2.0);

    // 4. [P2 #11 & #12 & #19] Text Resize + Rasterize preserves mask/paper + Blending trajectory
    let mut tctrl = StudioController::new();
    tctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1280.0,
        800.0,
    );
    tctrl.apply_action(
        StudioAction::AddTextLayer(TextLayerSpec {
            text: "Geo".to_owned(),
            x: 80.0,
            y: 80.0,
            font_size: 40.0,
            ..TextLayerSpec::default()
        }),
        1280.0,
        800.0,
    );
    let text_id = tctrl.view_model().active_layer.unwrap().id;
    tctrl.apply_action(StudioAction::AddLayerMask(text_id), 1280.0, 800.0);
    tctrl.apply_action(
        StudioAction::SetLayerPaperTexture {
            id: text_id,
            texture: Some(saier_scene::LayerPaperTexture {
                kind: "paper".to_owned(),
                scale: 1.0,
                strength: 0.5,
            }),
        },
        1280.0,
        800.0,
    );
    tctrl.apply_action(
        StudioAction::ResizeCanvas {
            width: 612,
            height: 612,
            anchor_center: true,
        },
        1280.0,
        800.0,
    );
    let text_after_resize = tctrl.view_model().active_layer.unwrap().text_spec.unwrap();
    assert!(
        (text_after_resize.x - 130.0).abs() < 1e-3 && (text_after_resize.y - 130.0).abs() < 1e-3
    );

    tctrl.apply_action(StudioAction::RasterizeTextLayer(text_id), 1280.0, 800.0);
    let rast = tctrl.view_model().active_layer.unwrap();
    assert_eq!(rast.kind_id, "raster");
    assert!(rast.has_mask);
    assert_eq!(
        rast.paper_texture.as_ref().map(|t| t.kind.as_str()),
        Some("paper")
    );

    // Blending stroke must record trajectory points
    tctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    tctrl.apply_action(StudioAction::SetBrushBlending(0.6), 1280.0, 800.0);
    let traj_before = tctrl.view_model().trajectory_strokes;
    let [b0x, b0y] = tctrl.doc_to_screen(100.0, 100.0);
    let [b1x, b1y] = tctrl.doc_to_screen(200.0, 100.0);
    tctrl.begin_pointer(b0x, b0y, 1.0, 10.0);
    tctrl.move_pointer(b1x, b1y, 1.0, 25.0);
    tctrl.end_pointer();
    assert_eq!(tctrl.view_model().trajectory_strokes, traj_before + 1);
}

#[test]
fn codex_cycle2_regression_suite() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 160,
            height: 160,
        },
        1280.0,
        800.0,
    );

    // 1. Rotating and horizontal mirroring document rotates & mirrors editable text.
    ctrl.apply_action(
        StudioAction::AddTextLayer(TextLayerSpec {
            text: "F".to_owned(),
            font_size: 40.0,
            x: 20.0,
            y: 30.0,
            color: [0.0, 0.0, 0.0, 1.0],
            ..TextLayerSpec::default()
        }),
        1280.0,
        800.0,
    );
    let text_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::FlipCanvasDocumentHorizontal, 1280.0, 800.0);
    let flipped_spec = ctrl.view_model().active_layer.unwrap().text_spec.unwrap();
    assert!(flipped_spec.flip_x);
    assert!(flipped_spec.x > 120.0);
    let flipped_rgba = ctrl.composite_committed_rgba().unwrap();
    let has_right_ink = (20..75).any(|y| {
        (100..155).any(|x| {
            let idx = (y * 160 + x) * 4;
            flipped_rgba[idx] < 180
        })
    });
    assert!(has_right_ink, "flipped text did not render near right edge");

    ctrl.apply_action(StudioAction::RotateCanvasDocument90Cw, 1280.0, 800.0);
    let rotated_spec = ctrl.view_model().active_layer.unwrap().text_spec.unwrap();
    assert!((rotated_spec.rotation_deg - 90.0).abs() < 1e-3);
    assert_eq!(ctrl.view_model().active_layer.unwrap().id, text_id);

    // 2. Layer locks block MergeLayerDown, ApplyBrightnessContrast, and DeleteLayer on unlocked group w/ locked child.
    let mut lock_ctrl = StudioController::new();
    lock_ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1280.0,
        800.0,
    );
    let base_id = lock_ctrl
        .view_model()
        .layers
        .iter()
        .find(|l| {
            l.kind_id == "raster" && l.name != lock_ctrl.view_model().active_layer.unwrap().name
        })
        .unwrap()
        .id;
    let upper_id = lock_ctrl.view_model().active_layer.unwrap().id;
    lock_ctrl.apply_action(StudioAction::SetColor([0.8, 0.2, 0.2, 1.0]), 1280.0, 800.0);
    let [sx0, sy0] = lock_ctrl.doc_to_screen(40.0, 40.0);
    let [sx1, sy1] = lock_ctrl.doc_to_screen(60.0, 60.0);
    lock_ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    lock_ctrl.move_pointer(sx1, sy1, 1.0, 10.0);
    lock_ctrl.end_pointer();
    let before_filter = lock_ctrl.composite_committed_rgba().unwrap();

    lock_ctrl.apply_action(StudioAction::SetLayerLocked(upper_id, true), 1280.0, 800.0);
    lock_ctrl.apply_action(
        StudioAction::ApplyBrightnessContrast {
            brightness: 0.4,
            contrast: 0.4,
        },
        1280.0,
        800.0,
    );
    assert_eq!(lock_ctrl.composite_committed_rgba().unwrap(), before_filter);

    let count_before_merge = lock_ctrl.view_model().layers.len();
    lock_ctrl.apply_action(StudioAction::MergeLayerDown(upper_id), 1280.0, 800.0);
    assert_eq!(lock_ctrl.view_model().layers.len(), count_before_merge);

    // Unlock upper, lock lower -> MergeLayerDown still blocked.
    lock_ctrl.apply_action(StudioAction::SetLayerLocked(upper_id, false), 1280.0, 800.0);
    lock_ctrl.apply_action(StudioAction::SetLayerLocked(base_id, true), 1280.0, 800.0);
    lock_ctrl.apply_action(StudioAction::MergeLayerDown(upper_id), 1280.0, 800.0);
    assert_eq!(lock_ctrl.view_model().layers.len(), count_before_merge);

    // Unlocked group containing a locked descendant cannot be deleted.
    lock_ctrl.apply_action(StudioAction::SelectLayer(base_id), 1280.0, 800.0);
    lock_ctrl.apply_action(StudioAction::GroupSelectedLayers, 1280.0, 800.0);
    let locked_grp = lock_ctrl.view_model().active_layer.unwrap().id;
    let count_before_del = lock_ctrl.view_model().layers.len();
    lock_ctrl.apply_action(StudioAction::DeleteLayer(locked_grp), 1280.0, 800.0);
    assert_eq!(lock_ctrl.view_model().layers.len(), count_before_del);

    // 3. Narrow 8x8 untouched mesh warp preserves 2px vector stroke width (~1.0 scale, NOT 1.26).
    let mut vec_ctrl = StudioController::new();
    vec_ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 160,
            height: 160,
        },
        1280.0,
        800.0,
    );
    vec_ctrl.apply_action(StudioAction::AddVectorLayer, 1280.0, 800.0);
    vec_ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorLine),
        1280.0,
        800.0,
    );
    vec_ctrl.apply_action(StudioAction::SetRadius(1.0), 1280.0, 800.0);
    let [vx0, vy0] = vec_ctrl.doc_to_screen(40.0, 40.0);
    let [vx1, vy1] = vec_ctrl.doc_to_screen(40.0, 48.0);
    vec_ctrl.begin_pointer(vx0, vy0, 1.0, 0.0);
    vec_ctrl.begin_pointer(vx1, vy1, 1.0, 10.0);
    vec_ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 1280.0, 800.0);
    vec_ctrl.apply_action(StudioAction::BeginFreeTransform, 1280.0, 800.0);
    vec_ctrl.apply_action(
        StudioAction::SetTransformMode(TransformMode::MeshWarp),
        1280.0,
        800.0,
    );
    vec_ctrl.apply_action(StudioAction::CommitFreeTransform, 1280.0, 800.0);
    let v_id = vec_ctrl.view_model().active_layer.unwrap().id;
    let vsnap = vec_ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &vsnap.node(v_id).unwrap().content else {
        panic!("expected Vector node");
    };
    let width_after = strokes.first().unwrap().width;
    assert!(
        (width_after - 2.0).abs() < 0.05,
        "untouched narrow mesh shrank vector stroke width to {width_after}"
    );

    // 4. GroupSelectedLayers keeps selected layers at their original Z position below unselected top layer,
    // Undo removes undone layer from selected_layer_ids, FillSelection matches Brush color, Duplicate preserves paper_texture,
    // Ruler overlay stays visible when collapsed and hidden when parent group is hidden, Watercolor blending=0 disables pigment pickup.
    let mut gctrl = StudioController::new();
    gctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1280.0,
        800.0,
    );
    gctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    let mid_a = gctrl.view_model().active_layer.unwrap().id;
    gctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    let mid_b = gctrl.view_model().active_layer.unwrap().id;
    gctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    let top_layer = gctrl.view_model().active_layer.unwrap().id;

    // Group mid_a and mid_b together: top_layer must stay ABOVE the newly created group!
    gctrl.apply_action(StudioAction::SelectLayer(mid_a), 1280.0, 800.0);
    gctrl.apply_action(
        StudioAction::SelectLayerMulti {
            id: mid_b,
            additive: true,
            range: false,
        },
        1280.0,
        800.0,
    );
    assert_eq!(gctrl.view_model().selected_layer_ids.len(), 2);
    gctrl.apply_action(StudioAction::GroupSelectedLayers, 1280.0, 800.0);
    let top_item_idx = gctrl
        .view_model()
        .layers
        .iter()
        .position(|l| l.id == top_layer)
        .unwrap();
    let grp_item_idx = gctrl
        .view_model()
        .layers
        .iter()
        .position(|l| l.kind_id == "group")
        .unwrap();
    assert!(
        top_item_idx < grp_item_idx,
        "grouped lower layers jumped above top layer: top={top_item_idx}, grp={grp_item_idx}"
    );

    // Undo removing newly added layer prunes selected_layer_ids cleanly.
    gctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    let transient = gctrl.view_model().active_layer.unwrap().id;
    gctrl.apply_action(
        StudioAction::SelectLayerMulti {
            id: top_layer,
            additive: true,
            range: false,
        },
        1280.0,
        800.0,
    );
    assert!(gctrl.view_model().selected_layer_ids.contains(&transient));
    gctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);
    assert!(!gctrl.view_model().selected_layer_ids.contains(&transient));

    // FillSelection matches Pen midtone color.
    gctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    gctrl.apply_action(StudioAction::SetColor([0.5, 0.5, 0.5, 1.0]), 1280.0, 800.0);
    gctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectRect),
        1280.0,
        800.0,
    );
    let [rx0, ry0] = gctrl.doc_to_screen(10.0, 10.0);
    let [rx1, ry1] = gctrl.doc_to_screen(30.0, 30.0);
    gctrl.begin_pointer(rx0, ry0, 1.0, 0.0);
    gctrl.move_pointer(rx1, ry1, 1.0, 10.0);
    gctrl.end_pointer();
    gctrl.apply_action(StudioAction::FillSelection, 1280.0, 800.0);
    gctrl.apply_action(StudioAction::Deselect, 1280.0, 800.0);
    gctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1280.0, 800.0);
    let [px0, py0] = gctrl.doc_to_screen(80.0, 80.0);
    gctrl.begin_pointer(px0, py0, 1.0, 0.0);
    gctrl.move_pointer(px0 + 1.0, py0 + 1.0, 1.0, 10.0);
    gctrl.end_pointer();
    let fill_cmp = gctrl.composite_committed_rgba().unwrap();
    let fi = (20 * 128 + 20) * 4;
    let bi = (80 * 128 + 80) * 4;
    assert!(
        (i16::from(fill_cmp[fi]) - i16::from(fill_cmp[bi])).abs() <= 2,
        "fill RGB {:?} != brush RGB {:?}",
        &fill_cmp[fi..fi + 4],
        &fill_cmp[bi..bi + 4]
    );

    // DuplicateLayer preserves paper_texture & SetLayerSelectionSource rejects non-pixel layers.
    let paint_id = gctrl.view_model().active_layer.unwrap().id;
    gctrl.apply_action(
        StudioAction::SetLayerPaperTexture {
            id: paint_id,
            texture: Some(saier_scene::LayerPaperTexture {
                kind: "canvas".to_owned(),
                scale: 1.2,
                strength: 0.55,
            }),
        },
        1280.0,
        800.0,
    );
    gctrl.apply_action(StudioAction::DuplicateLayer(paint_id), 1280.0, 800.0);
    assert_eq!(
        gctrl
            .view_model()
            .active_layer
            .unwrap()
            .paper_texture
            .as_ref()
            .map(|t| t.kind.as_str()),
        Some("canvas")
    );

    // Ruler inside group stays visible when collapsed and hides when group visibility is false.
    gctrl.apply_action(
        StudioAction::AddRulerLayer(RulerLayerKind::Parallel),
        1280.0,
        800.0,
    );
    let ruler_id = gctrl.view_model().active_layer.unwrap().id;
    gctrl.apply_action(
        StudioAction::SetLayerSelectionSource(ruler_id, true),
        1280.0,
        800.0,
    );
    assert!(
        !gctrl.view_model().active_layer.unwrap().selection_source,
        "non-pixel ruler must not become explicit selection source"
    );
    gctrl.apply_action(StudioAction::GroupSelectedLayers, 1280.0, 800.0);
    let rgrp = gctrl.view_model().active_layer.unwrap().id;
    gctrl.apply_action(StudioAction::ToggleGroupCollapsed(rgrp), 1280.0, 800.0);
    assert!(
        gctrl
            .view_model()
            .ruler_layers
            .iter()
            .any(|r| r.id == ruler_id && r.visible),
        "ruler inside collapsed visible group should remain visible"
    );
    gctrl.apply_action(StudioAction::SetLayerVisible(rgrp, false), 1280.0, 800.0);
    assert!(
        gctrl
            .view_model()
            .ruler_layers
            .iter()
            .any(|r| r.id == ruler_id && !r.visible),
        "ruler inside hidden group should become invisible"
    );

    // Zero Watercolor blending disables pigment pickup.
    gctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    gctrl.apply_action(
        StudioAction::SetColor([0.9, 0.05, 0.05, 1.0]),
        1280.0,
        800.0,
    );
    let [wx0, wy0] = gctrl.doc_to_screen(40.0, 64.0);
    let [wx1, wy1] = gctrl.doc_to_screen(90.0, 64.0);
    gctrl.begin_pointer(wx0, wy0, 1.0, 0.0);
    gctrl.move_pointer(wx1, wy1, 1.0, 10.0);
    gctrl.end_pointer();
    gctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Watercolor),
        1280.0,
        800.0,
    );
    gctrl.apply_action(StudioAction::SetBrushBlending(0.0), 1280.0, 800.0);
    gctrl.apply_action(StudioAction::SetColor([0.05, 0.1, 0.9, 1.0]), 1280.0, 800.0);
    let [wx2, wy2] = gctrl.doc_to_screen(100.0, 64.0);
    gctrl.begin_pointer(wx0, wy0, 1.0, 20.0);
    gctrl.move_pointer(wx2, wy2, 1.0, 35.0);
    gctrl.end_pointer();
    let water_rgba = gctrl.composite_committed_rgba().unwrap();
    let wi = (64 * 128 + 96) * 4;
    assert!(
        water_rgba[wi] <= water_rgba[wi + 1] && water_rgba[wi + 2] > 180,
        "watercolor blending=0 picked up red pigment onto blank canvas at x=96: {:?}",
        &water_rgba[wi..wi + 4]
    );
}

#[test]
fn selection_drag_realtime_preview_modifiers_pasteboard_and_contour_loops() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 200,
            height: 200,
        },
        1280.0,
        800.0,
    );

    // 1. Rect marquee started from pasteboard outside canvas clamps cleanly & updates live preview.
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectRect),
        1280.0,
        800.0,
    );
    let [sx0, sy0] = ctrl.doc_to_screen(-20.0, -15.0);
    let [sx1, sy1] = ctrl.doc_to_screen(80.0, 50.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    assert!(ctrl.selection_drag_active());
    ctrl.move_pointer(sx1, sy1, 1.0, 16.0);
    let vm_drag = ctrl.view_model();
    assert!(vm_drag.selection_drag_active);
    assert!(vm_drag.active_rect_preview_screen.is_some());
    assert_eq!(vm_drag.active_selection_size_doc, Some([80, 50]));
    assert_eq!(vm_drag.active_selection_drag_op, Some(SelectionOp::Replace));

    // Holding Shift mid-drag constrains raw box to 1:1 (dx=100, dy=65 -> [-20..80] x [-15..85]),
    // clamped to document -> [0..80] x [0..85].
    ctrl.set_shift_held(true);
    let vm_sq = ctrl.view_model();
    assert_eq!(vm_sq.active_selection_size_doc, Some([80, 85]));
    ctrl.set_shift_held(false);

    // Commit rect -> produces a single minimal 4-corner closed contour loop!
    ctrl.end_pointer();
    assert!(!ctrl.selection_drag_active());
    let vm_committed = ctrl.view_model();
    assert!(vm_committed.has_selection);
    assert_eq!(vm_committed.selection_loops_screen.len(), 1);
    assert_eq!(vm_committed.selection_loops_screen[0].len(), 4);
    assert!(vm_committed.active_rect_preview_screen.is_none());

    // 2. Holding Shift at drag start with an existing selection acts as Add, and KeyCommand::CancelModal
    // cancels the active drag without wiping the committed selection.
    ctrl.set_shift_held(true);
    let [ax0, ay0] = ctrl.doc_to_screen(100.0, 100.0);
    let [ax1, ay1] = ctrl.doc_to_screen(140.0, 130.0);
    ctrl.begin_pointer(ax0, ay0, 1.0, 32.0);
    ctrl.move_pointer(ax1, ay1, 1.0, 48.0);
    assert_eq!(
        ctrl.view_model().active_selection_drag_op,
        Some(SelectionOp::Add)
    );
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(saier_studio::keymap::KeyCommand::CancelModal),
        1280.0,
        800.0,
    );
    assert!(!ctrl.selection_drag_active());
    assert!(
        ctrl.view_model().has_selection,
        "cancelling an in-progress drag must preserve the committed selection"
    );
    ctrl.set_shift_held(false);

    // 2b. Pre-held Shift when inspector op is ALREADY Add does not select the op, so it constrains 1:1!
    ctrl.apply_action(
        StudioAction::SetSelectionOp(SelectionOp::Add),
        1280.0,
        800.0,
    );
    ctrl.set_shift_held(true);
    let [q0x, q0y] = ctrl.doc_to_screen(100.0, 100.0);
    let [q1x, q1y] = ctrl.doc_to_screen(140.0, 115.0);
    ctrl.begin_pointer(q0x, q0y, 1.0, 50.0);
    ctrl.move_pointer(q1x, q1y, 1.0, 58.0);
    assert_eq!(ctrl.view_model().active_selection_size_doc, Some([40, 40]));
    ctrl.cancel_selection_drag();
    ctrl.set_shift_held(false);
    ctrl.apply_action(
        StudioAction::SetSelectionOp(SelectionOp::Replace),
        1280.0,
        800.0,
    );

    // 2c. Pre-held Shift+Alt together in Replace leaves op=Replace and honors BOTH 1:1 and center-origin.
    ctrl.set_shift_held(true);
    ctrl.set_alt_held(true);
    let [c0x, c0y] = ctrl.doc_to_screen(100.0, 100.0);
    let [c1x, c1y] = ctrl.doc_to_screen(120.0, 108.0);
    ctrl.begin_pointer(c0x, c0y, 1.0, 60.0);
    ctrl.move_pointer(c1x, c1y, 1.0, 62.0);
    assert_eq!(
        ctrl.view_model().active_selection_drag_op,
        Some(SelectionOp::Replace)
    );
    assert_eq!(ctrl.view_model().active_selection_size_doc, Some([40, 40]));
    ctrl.cancel_selection_drag();
    ctrl.set_shift_held(false);
    ctrl.set_alt_held(false);

    // 3. Holding Alt at drag start subtracts an inner hole -> produces 2 closed loops of 4 corners.
    ctrl.set_alt_held(true);
    let [hx0, hy0] = ctrl.doc_to_screen(20.0, 10.0);
    let [hx1, hy1] = ctrl.doc_to_screen(60.0, 40.0);
    ctrl.begin_pointer(hx0, hy0, 1.0, 64.0);
    ctrl.move_pointer(hx1, hy1, 1.0, 80.0);
    assert_eq!(
        ctrl.view_model().active_selection_drag_op,
        Some(SelectionOp::Subtract)
    );
    ctrl.end_pointer();
    ctrl.set_alt_held(false);
    let vm_hollow = ctrl.view_model();
    assert_eq!(vm_hollow.selection_loops_screen.len(), 2);
    assert_eq!(vm_hollow.selection_loops_screen[0].len(), 4);
    assert_eq!(vm_hollow.selection_loops_screen[1].len(), 4);

    // 4. Centered 1:1 ellipse near left canvas edge keeps circular geometry (not squashed).
    ctrl.apply_action(StudioAction::Deselect, 1280.0, 800.0);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectEllipse),
        1280.0,
        800.0,
    );
    ctrl.set_shift_held(true);
    ctrl.set_alt_held(true);
    let [ex0, ey0] = ctrl.doc_to_screen(10.0, 50.0);
    let [ex1, ey1] = ctrl.doc_to_screen(40.0, 60.0);
    ctrl.begin_pointer(ex0, ey0, 1.0, 96.0);
    ctrl.move_pointer(ex1, ey1, 1.0, 112.0);
    let vm_ellipse = ctrl.view_model();
    assert!(vm_ellipse.active_selection_preview_closed);
    assert_eq!(vm_ellipse.active_lasso_preview_screen.len(), 64);
    assert_eq!(vm_ellipse.active_selection_size_doc, Some([60, 60]));
    ctrl.end_pointer();
    ctrl.set_shift_held(false);
    ctrl.set_alt_held(false);
    let eb = ctrl.view_model().selection_bounds.unwrap();
    // Circle centered at (10, 50) radius 30 extends right to x=40 and vertically [20..80].
    assert_eq!(eb.x, 0);
    assert_eq!(eb.width, 40);
    assert_eq!(eb.y, 20);
    assert_eq!(eb.height, 60);

    // 5. Concave lasso exiting outside canvas preserves exact edge crossing (not bent by clamping).
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectLasso),
        1280.0,
        800.0,
    );
    let [lx0, ly0] = ctrl.doc_to_screen(150.0, 50.0);
    let [lx1, ly1] = ctrl.doc_to_screen(250.0, 25.0);
    let [lx2, ly2] = ctrl.doc_to_screen(250.0, 75.0);
    ctrl.begin_pointer(lx0, ly0, 1.0, 128.0);
    ctrl.move_pointer(lx1, ly1, 1.0, 144.0);
    ctrl.move_pointer(lx2, ly2, 1.0, 160.0);
    let vm_lasso = ctrl.view_model();
    assert!(!vm_lasso.active_selection_preview_closed);
    assert!(vm_lasso.active_lasso_preview_screen.len() >= 3);
    ctrl.end_pointer();
    let lb = ctrl.view_model().selection_bounds.unwrap();
    // Segment (150,50)->(250,25) crosses right canvas edge x=200 at y=37.5 (not bent to y=25!).
    assert!(
        lb.y >= 36,
        "clamping lasso vertex bent edge crossing above y=36: bounds={lb:?}"
    );

    // 6. Mid-drag Space repositioning under zoom + rotation + flip + mid-drag pan does not leak pan.
    ctrl.apply_action(StudioAction::Deselect, 1280.0, 800.0);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectRect),
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::ZoomBy(1.5), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::ToggleFlipHorizontal, 1280.0, 800.0);
    ctrl.apply_action(StudioAction::RotateBy(0.35), 1280.0, 800.0);
    let [sp0x, sp0y] = ctrl.doc_to_screen(60.0, 60.0);
    let [sp1x, sp1y] = ctrl.doc_to_screen(100.0, 90.0);
    ctrl.begin_pointer(sp0x, sp0y, 1.0, 180.0);
    ctrl.move_pointer(sp1x, sp1y, 1.0, 190.0);
    // Pan viewport while pointer stays at same screen position, then engage Space and move 0 px.
    ctrl.pan_by(45.0, -30.0);
    ctrl.set_canvas_nav_state(saier_studio::cursor::CanvasNavState {
        space_held: true,
        ..saier_studio::cursor::CanvasNavState::default()
    });
    ctrl.move_pointer(sp1x, sp1y, 1.0, 200.0);
    ctrl.set_canvas_nav_state(saier_studio::cursor::CanvasNavState::default());
    ctrl.end_pointer();
    let sb = ctrl.view_model().selection_bounds.unwrap();
    assert!(
        (sb.x as i32 - 60).abs() <= 1 && (sb.y as i32 - 60).abs() <= 1,
        "viewport pan leaked into Space marquee reposition: bounds={sb:?}"
    );

    // 7. Deselect during an active brush stroke must NOT strand the brush stroke.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::SetColor([0.9, 0.1, 0.1, 1.0]), 1280.0, 800.0);
    let [bx0, by0] = ctrl.doc_to_screen(30.0, 150.0);
    let [bx1, by1] = ctrl.doc_to_screen(90.0, 150.0);
    ctrl.begin_pointer(bx0, by0, 1.0, 210.0);
    assert!(ctrl.is_drawing());
    ctrl.apply_action(StudioAction::Deselect, 1280.0, 800.0);
    assert!(
        ctrl.is_drawing(),
        "Deselect during a brush stroke must keep drawing_active true"
    );
    ctrl.move_pointer(bx1, by1, 1.0, 226.0);
    ctrl.end_pointer();
    assert!(!ctrl.is_drawing());
    assert!(!ctrl.view_model().has_selection);
    let painted = ctrl.composite_committed_rgba().unwrap();
    let mid_idx = (150 * 200 + 60) * 4;
    assert!(
        painted[mid_idx] > 180 && painted[mid_idx + 1] < 120 && painted[mid_idx + 2] < 120,
        "brush stroke interrupted by Deselect failed to commit pixels: {:?}",
        &painted[mid_idx..mid_idx + 4]
    );

    // 8. End-to-end: SelectRect -> switch back to Pen -> paint INSIDE selection succeeds,
    // paint OUTSIDE selection stays clipped & shows hint, Deselect -> paint anywhere succeeds.
    ctrl.apply_action(StudioAction::ResetView, 1280.0, 800.0);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectRect),
        1280.0,
        800.0,
    );
    let [r0x, r0y] = ctrl.doc_to_screen(20.0, 20.0);
    let [r1x, r1y] = ctrl.doc_to_screen(80.0, 80.0);
    ctrl.begin_pointer(r0x, r0y, 1.0, 300.0);
    ctrl.move_pointer(r1x, r1y, 1.0, 316.0);
    ctrl.end_pointer();
    assert!(ctrl.view_model().has_selection);

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1280.0, 800.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.05, 0.15, 0.95, 1.0]),
        1280.0,
        800.0,
    );
    // Paint INSIDE selection [20..80, 20..80]: must deposit blue pixels.
    let [i0x, i0y] = ctrl.doc_to_screen(30.0, 50.0);
    let [i1x, i1y] = ctrl.doc_to_screen(70.0, 50.0);
    ctrl.begin_pointer(i0x, i0y, 1.0, 330.0);
    ctrl.move_pointer(i1x, i1y, 1.0, 346.0);
    assert!(ctrl.has_live_dirty());
    ctrl.end_pointer();
    let after_in = ctrl.composite_committed_rgba().unwrap();
    let in_idx = (50 * 200 + 50) * 4;
    assert!(
        after_in[in_idx + 2] > 180 && after_in[in_idx] < 120,
        "Pen stroke inside active selection must paint pixels: {:?}",
        &after_in[in_idx..in_idx + 4]
    );

    // Paint OUTSIDE selection at (150, 50): must stay clipped and warn user in status_message.
    let before_out = ctrl.composite_committed_rgba().unwrap();
    let [o0x, o0y] = ctrl.doc_to_screen(140.0, 50.0);
    let [o1x, o1y] = ctrl.doc_to_screen(170.0, 50.0);
    ctrl.begin_pointer(o0x, o0y, 1.0, 360.0);
    assert!(
        ctrl.view_model().status_message.contains("选区")
            || ctrl.view_model().status_message.contains("selection"),
        "starting a brush stroke outside selection should hint why painting is clipped"
    );
    ctrl.move_pointer(o1x, o1y, 1.0, 376.0);
    ctrl.end_pointer();
    let after_out = ctrl.composite_committed_rgba().unwrap();
    let out_idx = (50 * 200 + 155) * 4;
    assert_eq!(
        &after_out[out_idx..out_idx + 4],
        &before_out[out_idx..out_idx + 4],
        "Pen stroke outside active selection must remain clipped"
    );

    // After Deselect, painting at (155, 50) succeeds cleanly.
    ctrl.apply_action(StudioAction::Deselect, 1280.0, 800.0);
    ctrl.begin_pointer(o0x, o0y, 1.0, 390.0);
    ctrl.move_pointer(o1x, o1y, 1.0, 406.0);
    ctrl.end_pointer();
    let after_desel = ctrl.composite_committed_rgba().unwrap();
    assert!(
        after_desel[out_idx + 2] > 180 && after_desel[out_idx] < 120,
        "Pen stroke after Deselect must paint normally: {:?}",
        &after_desel[out_idx..out_idx + 4]
    );
}

#[test]
fn incremental_navigator_cached_layer_thumbs_and_overlay_subrect_work() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 256,
            height: 256,
        },
        800.0,
        600.0,
    );
    let _ = ctrl.sync_committed_cache_full();
    ctrl.refresh_layer_thumbnails();
    ctrl.refresh_navigator_thumbnail();

    let bg_id = ctrl.view_model().layers.last().unwrap().id;
    let bg_thumb_before = ctrl.layer_thumbnail_rgba(bg_id).unwrap().to_vec();

    // Draw a localized stroke on a second layer, flush dirty rects, and incrementally refresh Navigator.
    ctrl.apply_action(StudioAction::AddRasterLayer, 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([0.9, 0.1, 0.2, 1.0]), 800.0, 600.0);
    let [sx0, sy0] = ctrl.doc_to_screen(40.0, 40.0);
    let [sx1, sy1] = ctrl.doc_to_screen(88.0, 88.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 10.0);
    let _ = ctrl.flush_live_dirty_rects();
    ctrl.end_pointer();
    let _ = ctrl.flush_live_dirty_rects();

    ctrl.refresh_navigator_thumbnail();
    ctrl.refresh_layer_thumbnails();
    let incremental_nav = ctrl.navigator_rgba().to_vec();
    assert_eq!(
        ctrl.layer_thumbnail_rgba(bg_id).unwrap(),
        bg_thumb_before.as_slice()
    );

    // Force a full rebuild and verify incremental Navigator matches full area downsampling.
    let mut full_ctrl_copy = ctrl.composite_committed_rgba().unwrap();
    let expected_nav = saier_scene::downsample_rgba8_area(&full_ctrl_copy, 256, 256, 256, 256);
    full_ctrl_copy.clear();
    assert_eq!(incremental_nav, expected_nav);

    // Free Transform drag emits a tight overlay dirty subrect strictly smaller than the full canvas.
    ctrl.apply_action(StudioAction::BeginFreeTransform, 800.0, 600.0);
    let first_sub = ctrl.take_overlay_dirty_subrect().expect("tight ft subrect");
    assert!(first_sub.0.width < 256 && first_sub.0.height < 256);
}

#[test]
fn ruler_canvas_handles_drag_vps_horizon_and_undo_atomically() {
    use saier_studio::RulerHandleKind;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 800,
            height: 600,
        },
        1200.0,
        900.0,
    );
    let raster_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::AddRulerLayer(RulerLayerKind::Perspective3P),
        1200.0,
        900.0,
    );
    let ruler_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SelectLayer(raster_id), 1200.0, 900.0);

    // Move off-canvas VP3 handle directly (vp_c starts at y = 600 * 1.35 = 810, outside 800x600 canvas).
    let ruler_vm = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == ruler_id)
        .expect("3P ruler overlay");
    assert!(ruler_vm.is_focused);
    assert!(ruler_vm.horizon_screen.is_some());
    let orig_spec = ruler_vm.spec.clone();
    assert!(orig_spec.vp_c[1] > 600.0);

    let vpc_h = ruler_vm
        .handles
        .iter()
        .find(|h| h.kind == RulerHandleKind::VpC)
        .expect("VP3 handle");
    assert_eq!(
        ctrl.hit_test_ruler_handle_screen(vpc_h.pos_screen[0], vpc_h.pos_screen[1]),
        Some((ruler_id, RulerHandleKind::VpC))
    );

    ctrl.begin_pointer(vpc_h.pos_screen[0], vpc_h.pos_screen[1], 1.0, 0.0);
    assert!(ctrl.ruler_drag_active());
    let dst_vpc = ctrl.doc_to_screen(480.0, 740.0);
    ctrl.move_pointer(dst_vpc[0], dst_vpc[1], 1.0, 16.0);
    // Live preview updates before release.
    let mid_vm = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == ruler_id)
        .unwrap();
    assert!((mid_vm.spec.vp_c[0] - 480.0).abs() < 1.5);
    assert!((mid_vm.spec.vp_c[1] - 740.0).abs() < 1.5);
    ctrl.end_pointer();
    assert!(!ctrl.ruler_drag_active());

    // Drag horizon move + horizon rotate (with Shift snap to 15deg/30deg) and verify vertical snap.
    let vm_after_vpc = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == ruler_id)
        .unwrap();
    let h_mv = vm_after_vpc
        .handles
        .iter()
        .find(|h| h.kind == RulerHandleKind::HorizonMove)
        .unwrap();
    ctrl.begin_pointer(h_mv.pos_screen[0], h_mv.pos_screen[1], 1.0, 30.0);
    let h_mv_dst = ctrl.doc_to_screen(h_mv.pos_doc[0] + 20.0, h_mv.pos_doc[1] + 50.0);
    ctrl.move_pointer(h_mv_dst[0], h_mv_dst[1], 1.0, 40.0);
    ctrl.end_pointer();

    let vm_after_hmv = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == ruler_id)
        .unwrap();
    assert!((vm_after_hmv.spec.vp_a[1] - (orig_spec.vp_a[1] + 50.0)).abs() < 1.5);
    assert!((vm_after_hmv.spec.vp_b[1] - (orig_spec.vp_b[1] + 50.0)).abs() < 1.5);

    // Single-step Undo restores HorizonMove, then second Undo restores VP3 back to original.
    ctrl.apply_action(StudioAction::Undo, 1200.0, 900.0);
    let vm_undo1 = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == ruler_id)
        .unwrap();
    assert!((vm_undo1.spec.vp_a[1] - orig_spec.vp_a[1]).abs() < 1e-3);

    ctrl.apply_action(StudioAction::Undo, 1200.0, 900.0);
    let vm_undo2 = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == ruler_id)
        .unwrap();
    assert!((vm_undo2.spec.vp_c[0] - orig_spec.vp_c[0]).abs() < 1e-3);
    assert!((vm_undo2.spec.vp_c[1] - orig_spec.vp_c[1]).abs() < 1e-3);
}

#[test]
fn ruler_ellipse_handles_horizon_rotate_and_multi_ruler_focus_work() {
    use saier_studio::RulerHandleKind;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 800,
            height: 600,
        },
        1200.0,
        900.0,
    );
    let raster_id = ctrl.view_model().active_layer.unwrap().id;

    // 1. Add Perspective2P and test Shift+HorizonRotate & grid_density Undo.
    ctrl.apply_action(
        StudioAction::AddRulerLayer(RulerLayerKind::Perspective2P),
        1200.0,
        900.0,
    );
    let p2_id = ctrl.view_model().active_layer.unwrap().id;
    let mut dense_spec = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == p2_id)
        .unwrap()
        .spec;
    let base_rays = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == p2_id)
        .unwrap()
        .rays_screen
        .len();
    dense_spec.grid_density = 16;
    ctrl.apply_action(
        StudioAction::UpdateRulerLayer {
            id: p2_id,
            spec: dense_spec,
        },
        1200.0,
        900.0,
    );
    let more_rays = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == p2_id)
        .unwrap()
        .rays_screen
        .len();
    assert!(more_rays > base_rays);
    ctrl.apply_action(StudioAction::Undo, 1200.0, 900.0);
    assert_eq!(
        ctrl.view_model()
            .ruler_layers
            .into_iter()
            .find(|r| r.id == p2_id)
            .unwrap()
            .spec
            .grid_density,
        8
    );

    // 2. Add Ellipse ruler above P2P, keep raster layer active, drag Ellipse Center/Rx/Rotate handles.
    ctrl.apply_action(
        StudioAction::AddRulerLayer(RulerLayerKind::Ellipse),
        1200.0,
        900.0,
    );
    let ell_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SelectLayer(raster_id), 1200.0, 900.0);
    assert_eq!(ctrl.view_model().focused_ruler_layer, Some(ell_id));

    let ell_vm = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == ell_id)
        .unwrap();
    let rx_h = ell_vm
        .handles
        .iter()
        .find(|h| h.kind == RulerHandleKind::RadiusX)
        .unwrap();
    ctrl.set_shift_held(true);
    ctrl.begin_pointer(rx_h.pos_screen[0], rx_h.pos_screen[1], 1.0, 10.0);
    let dst_rx = ctrl.doc_to_screen(ell_vm.spec.origin[0] + 150.0, ell_vm.spec.origin[1]);
    ctrl.move_pointer(dst_rx[0], dst_rx[1], 1.0, 20.0);
    ctrl.end_pointer();
    ctrl.set_shift_held(false);

    let ell_circle = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == ell_id)
        .unwrap()
        .spec;
    assert!((ell_circle.radii[0] - 150.0).abs() < 1.5);
    assert!((ell_circle.radii[1] - 150.0).abs() < 1.5);

    // 3. Clicking P2P's primary handle switches focus from Ellipse to P2P WITHOUT changing raster active_layer!
    let p2_vm = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == p2_id)
        .unwrap();
    assert!(!p2_vm.is_focused);
    assert_eq!(p2_vm.handles.len(), 1);
    let p2_vp1 = &p2_vm.handles[0];
    assert_eq!(
        ctrl.hit_test_ruler_handle_screen(p2_vp1.pos_screen[0], p2_vp1.pos_screen[1]),
        Some((p2_id, RulerHandleKind::VpA))
    );
    ctrl.begin_pointer(p2_vp1.pos_screen[0], p2_vp1.pos_screen[1], 1.0, 30.0);
    ctrl.end_pointer();
    assert_eq!(ctrl.view_model().focused_ruler_layer, Some(p2_id));
    assert_eq!(ctrl.view_model().active_layer.unwrap().id, raster_id);

    // 4. Locking P2P prevents dragging its handles.
    ctrl.apply_action(StudioAction::SetLayerLocked(p2_id, true), 1200.0, 900.0);
    assert!(ctrl
        .hit_test_ruler_handle_screen(p2_vp1.pos_screen[0], p2_vp1.pos_screen[1])
        .is_none());
}

#[test]
fn ruler_focus_precedence_undo_history_and_mid_drag_undo_cancel_work() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 800,
            height: 600,
        },
        1200.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::AddRulerLayer(RulerLayerKind::Perspective2P),
        1200.0,
        900.0,
    );
    let r_a = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::AddRulerLayer(RulerLayerKind::Ellipse),
        1200.0,
        900.0,
    );
    let r_b = ctrl.view_model().active_layer.unwrap().id;
    // Even though r_b is selected as `active_layer`, clicking r_a's primary handle switches explicit canvas focus to r_a.
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_b));
    let ra_vm0 = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_a)
        .unwrap();
    let ra_vp1 = &ra_vm0.handles[0];
    ctrl.begin_pointer(ra_vp1.pos_screen[0], ra_vp1.pos_screen[1], 1.0, 0.0);
    ctrl.end_pointer();
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_a));
    let ra_vm1 = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_a)
        .unwrap();
    assert!(ra_vm1.is_focused);
    assert!(ra_vm1.handles.len() >= 4, "secondary handles must reveal for canvas-focused ruler even when another ruler is active_layer");

    // Undo reverts only the focus switch back to r_b; Redo restores focus to r_a.
    ctrl.apply_action(StudioAction::Undo, 1200.0, 900.0);
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_b));
    ctrl.apply_action(StudioAction::Redo, 1200.0, 900.0);
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_a));

    // Pressing Undo mid-drag cancels drawing_active and cleans pointer state so subsequent move+end does not draw a brush stroke.
    ctrl.begin_pointer(ra_vp1.pos_screen[0], ra_vp1.pos_screen[1], 1.0, 10.0);
    assert!(ctrl.ruler_drag_active());
    assert!(ctrl.is_drawing());
    ctrl.apply_action(StudioAction::Undo, 1200.0, 900.0);
    assert!(!ctrl.ruler_drag_active());
    assert!(!ctrl.is_drawing());
    ctrl.move_pointer(400.0, 300.0, 1.0, 20.0);
    ctrl.end_pointer();
    ctrl.set_shift_held(true);
    ctrl.set_cursor_pos(Some([450.0, 320.0]));
    assert!(ctrl.view_model().straight_line_preview_screen.is_none());
}

#[test]
fn ruler_focus_persists_across_select_save_reload_overlap_hidden_and_slider_preview() {
    use saier_studio::RulerHandleKind;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 800,
            height: 600,
        },
        1200.0,
        900.0,
    );
    let raster_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::AddRulerLayer(RulerLayerKind::Perspective2P),
        1200.0,
        900.0,
    );
    let r_a = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::AddRulerLayer(RulerLayerKind::Perspective3P),
        1200.0,
        900.0,
    );
    let r_b = ctrl.view_model().active_layer.unwrap().id;

    // 1. Force both rulers to share the exact same VP1 coordinates; non-focused ruler A must expose an unobstructed clickable handle.
    let shared_vp_a = [180.0, 240.0];
    for rid in [r_a, r_b] {
        let mut s = ctrl
            .view_model()
            .ruler_layers
            .into_iter()
            .find(|r| r.id == rid)
            .unwrap()
            .spec;
        s.vp_a = shared_vp_a;
        ctrl.apply_action(
            StudioAction::UpdateRulerLayer { id: rid, spec: s },
            1200.0,
            900.0,
        );
    }
    let ra_overlay = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_a)
        .unwrap();
    let rb_overlay = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_b)
        .unwrap();
    assert!(!ra_overlay.is_focused && rb_overlay.is_focused);
    let ra_handle_scr = ra_overlay.handles[0].pos_screen;
    let rb_handle_scr = rb_overlay.handles[0].pos_screen;
    assert!(
        (ra_handle_scr[0] - rb_handle_scr[0]).hypot(ra_handle_scr[1] - rb_handle_scr[1]) >= 16.0
    );
    assert_eq!(
        ctrl.hit_test_ruler_handle_screen(ra_handle_scr[0], ra_handle_scr[1]),
        Some((r_a, RulerHandleKind::VpA))
    );

    // 2. Select r_a via layer list (no commit), then focus r_b on canvas -> Undo must restore r_a!
    ctrl.apply_action(StudioAction::SelectLayer(r_a), 1200.0, 900.0);
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_a));
    let rb_as_unfocused = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_b)
        .unwrap();
    let rb_pick = rb_as_unfocused.handles[0].pos_screen;
    ctrl.begin_pointer(rb_pick[0], rb_pick[1], 1.0, 0.0);
    ctrl.end_pointer();
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_b));
    ctrl.apply_action(StudioAction::Undo, 1200.0, 900.0);
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_a));
    ctrl.apply_action(StudioAction::Redo, 1200.0, 900.0);
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_b));

    // 3. Commit focus A -> focus B, save .saier project and reopen in a fresh controller: focus + Undo/Redo must persist!
    ctrl.apply_action(StudioAction::FocusRulerLayer(r_a), 1200.0, 900.0);
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_a));
    ctrl.apply_action(StudioAction::FocusRulerLayer(r_b), 1200.0, 900.0);
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_b));

    let tmp_dir = std::env::temp_dir().join(format!("saier-m5-02-focus-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let _ = std::fs::create_dir_all(&tmp_dir);
    let proj_path = tmp_dir.join("ruler_focus.saier");
    ctrl.apply_action(
        StudioAction::SaveProjectAs(proj_path.clone()),
        1200.0,
        900.0,
    );

    let mut reloaded = StudioController::new();
    reloaded.apply_action(StudioAction::LoadProjectFrom(proj_path), 1200.0, 900.0);
    assert_eq!(reloaded.focused_ruler_layer(), Some(r_b));
    reloaded.apply_action(StudioAction::Undo, 1200.0, 900.0);
    assert_eq!(reloaded.focused_ruler_layer(), Some(r_a));
    reloaded.apply_action(StudioAction::Redo, 1200.0, 900.0);
    assert_eq!(reloaded.focused_ruler_layer(), Some(r_b));
    let _ = std::fs::remove_dir_all(&tmp_dir);

    // 4. Reject focusing a hidden ruler (does not switch focus and does not add an undo step).
    ctrl.apply_action(StudioAction::SetLayerVisible(r_a, false), 1200.0, 900.0);
    let head_before_hidden_focus = ctrl.store().head_commit_id("main").unwrap();
    ctrl.apply_action(StudioAction::FocusRulerLayer(r_a), 1200.0, 900.0);
    assert_eq!(
        ctrl.store().head_commit_id("main").unwrap(),
        head_before_hidden_focus
    );
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_b));

    // 5. PreviewRulerLayer updates rays without creating a commit, then final UpdateRulerLayer creates one commit.
    let mut prev_spec = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_b)
        .unwrap()
        .spec;
    let base_rays = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_b)
        .unwrap()
        .rays_screen
        .len();
    prev_spec.grid_density = 18;
    ctrl.apply_action(
        StudioAction::PreviewRulerLayer {
            id: r_b,
            spec: prev_spec.clone(),
        },
        1200.0,
        900.0,
    );
    assert_eq!(
        ctrl.store().head_commit_id("main").unwrap(),
        head_before_hidden_focus
    );
    let preview_rays = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_b)
        .unwrap()
        .rays_screen
        .len();
    assert!(preview_rays > base_rays);
    ctrl.apply_action(
        StudioAction::UpdateRulerLayer {
            id: r_b,
            spec: prev_spec,
        },
        1200.0,
        900.0,
    );
    assert_ne!(
        ctrl.store().head_commit_id("main").unwrap(),
        head_before_hidden_focus
    );
    ctrl.apply_action(StudioAction::Undo, 1200.0, 900.0);
    assert_eq!(
        ctrl.store().head_commit_id("main").unwrap(),
        head_before_hidden_focus
    );

    // 6. Holding Shift over a ruler handle after a stroke suppresses straight_line_preview_screen.
    ctrl.apply_action(StudioAction::SelectLayer(raster_id), 1200.0, 900.0);
    let [sx0, sy0] = ctrl.doc_to_screen(400.0, 300.0);
    let [sx1, sy1] = ctrl.doc_to_screen(440.0, 320.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 100.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 110.0);
    ctrl.end_pointer();
    ctrl.set_shift_held(true);
    let b_handle = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_b)
        .unwrap()
        .handles[0]
        .pos_screen;
    ctrl.set_cursor_pos(Some(b_handle));
    assert!(ctrl.view_model().straight_line_preview_screen.is_none());

    // 7. Preserve ruler focus across unrelated stroke Undo/Redo.
    ctrl.apply_action(StudioAction::SetLayerVisible(r_a, true), 1200.0, 900.0);
    ctrl.apply_action(StudioAction::SelectLayer(r_a), 1200.0, 900.0);
    ctrl.apply_action(StudioAction::SelectLayer(raster_id), 1200.0, 900.0);
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_a));
    ctrl.set_shift_held(false);
    ctrl.begin_pointer(sx0, sy0, 1.0, 200.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 210.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::Undo, 1200.0, 900.0);
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_a));
    ctrl.apply_action(StudioAction::Redo, 1200.0, 900.0);
    assert_eq!(ctrl.focused_ruler_layer(), Some(r_a));

    // 8. Unchanged UpdateRulerLayer spec does NOT append a commit.
    let head_before_noop = ctrl.store().head_commit_id("main").unwrap();
    let rb_spec_now = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_b)
        .unwrap()
        .spec;
    ctrl.apply_action(
        StudioAction::UpdateRulerLayer {
            id: r_b,
            spec: rb_spec_now,
        },
        1200.0,
        900.0,
    );
    assert_eq!(
        ctrl.store().head_commit_id("main").unwrap(),
        head_before_noop
    );

    // 9. Point handle on unfocused ruler wins hit test over selected ruler's horizon line.
    ctrl.apply_action(StudioAction::SelectLayer(r_b), 1200.0, 900.0);
    let rb_horiz = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_b)
        .unwrap()
        .horizon_screen
        .unwrap();
    let horiz_mid_doc = ctrl.screen_to_doc(
        (rb_horiz.0[0] + rb_horiz.1[0]) * 0.5,
        (rb_horiz.0[1] + rb_horiz.1[1]) * 0.5,
    );
    let mut ra_on_horiz = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_a)
        .unwrap()
        .spec;
    ra_on_horiz.vp_a = horiz_mid_doc;
    ctrl.apply_action(
        StudioAction::UpdateRulerLayer {
            id: r_a,
            spec: ra_on_horiz,
        },
        1200.0,
        900.0,
    );
    let ra_handle_on_horiz = ctrl
        .view_model()
        .ruler_layers
        .into_iter()
        .find(|r| r.id == r_a)
        .unwrap()
        .handles[0]
        .pos_screen;
    assert_eq!(
        ctrl.hit_test_ruler_handle_screen(ra_handle_on_horiz[0], ra_handle_on_horiz[1]),
        Some((r_a, RulerHandleKind::VpA))
    );

    // 10. Small 80x80 canvas caps default stagger so a second 2P ruler stays separated.
    let mut small = StudioController::new();
    small.apply_action(
        StudioAction::NewDocumentTab {
            width: 80,
            height: 80,
        },
        800.0,
        600.0,
    );
    small.apply_action(
        StudioAction::AddRulerLayer(RulerLayerKind::Perspective2P),
        800.0,
        600.0,
    );
    small.apply_action(
        StudioAction::AddRulerLayer(RulerLayerKind::Perspective2P),
        800.0,
        600.0,
    );
    let small_layers = small.view_model().ruler_layers;
    assert_eq!(small_layers.len(), 2);
    let focused_small = small_layers.iter().find(|r| r.is_focused).unwrap();
    assert!((focused_small.spec.vp_b[0] - focused_small.spec.vp_a[0]).abs() >= 20.0);
    assert!(focused_small.horizon_screen.is_some());
}

#[test]
fn tilt_dynamics_tool_profiles_and_custom_presets_roundtrip() {
    let mut ctrl = StudioController::new();
    // Default Pen starts with zero tilt dynamics for clean lineart.
    let pen_vm = ctrl.view_model();
    assert_eq!(pen_vm.tool, ActiveTool::Pen);
    assert_eq!(pen_vm.brush_tilt_size, 0.0);

    // Switching to Pencil activates side-shading tilt profile automatically.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pencil), 800.0, 600.0);
    let pencil_vm = ctrl.view_model();
    assert_eq!(pencil_vm.tool, ActiveTool::Pencil);
    assert!(pencil_vm.brush_tilt_size > 0.5);
    assert!(pencil_vm.brush_tilt_roundness > 0.4);
    assert!(pencil_vm.brush_tilt_angle_follow > 0.8);
    assert!(pencil_vm.brush_tilt_texture_density > 0.4);

    // Tweaking tilt sliders persists in tool profile & saves/loads via custom preset.
    ctrl.apply_action(StudioAction::SetBrushTiltSize(1.4), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetBrushTiltRoundness(0.75), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetBrushTiltAngleFollow(0.8), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetBrushTiltScatter(0.6), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetBrushTiltTextureDensity(0.85), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 800.0, 600.0);
    let saved_id = ctrl
        .view_model()
        .active_custom_preset_id
        .expect("saved custom preset id");

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    assert_eq!(ctrl.view_model().brush_tilt_size, 0.0);

    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset(saved_id),
        800.0,
        600.0,
    );
    let restored = ctrl.view_model();
    assert!((restored.brush_tilt_size - 1.4).abs() < 1e-4);
    assert!((restored.brush_tilt_roundness - 0.75).abs() < 1e-4);
    assert!((restored.brush_tilt_angle_follow - 0.8).abs() < 1e-4);
    assert!((restored.brush_tilt_scatter - 0.6).abs() < 1e-4);
    assert!((restored.brush_tilt_texture_density - 0.85).abs() < 1e-4);

    // Non-finite stylus tilt does not poison strokes.
    ctrl.set_pen_tilt(f32::NAN, 45.0);
    ctrl.begin_pointer(200.0, 200.0, 0.7, 0.0);
    ctrl.move_pointer(240.0, 200.0, 0.7, 16.0);
    ctrl.end_pointer();

    // Vector layer freehand strokes preserve custom tilt overrides in `VectorStrokeStyle`.
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pencil), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetBrushTiltRoundness(0.0), 800.0, 600.0);
    ctrl.set_pen_tilt(65.0, 0.0);
    let [vx0, vy0] = ctrl.doc_to_screen(220.0, 220.0);
    let [vx1, vy1] = ctrl.doc_to_screen(320.0, 220.0);
    ctrl.begin_pointer(vx0, vy0, 0.7, 30.0);
    ctrl.move_pointer(vx1, vy1, 0.7, 46.0);
    ctrl.end_pointer();

    let snap = ctrl.store().snapshot("main").unwrap();
    let saier_scene::NodeContent::Vector {
        strokes,
        cached_tiles,
    } = &snap.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer node");
    };
    assert_eq!(strokes.len(), 1);
    let vec_preset = saier_brush::preset_for_vector_stroke(&strokes[0]);
    assert!((vec_preset.tilt_roundness - 0.0).abs() < 1e-5);
    assert!(strokes[0]
        .style
        .as_ref()
        .is_some_and(|s| s.tilt_dynamics_v2));

    // Legacy vector stroke (style: None) keeps pre-M5-03 legacy tilt evaluator after adding a new stroke or resizing.
    let legacy_stroke = saier_scene::VectorStroke {
        id: 999_001,
        brush_preset_id: "pen".to_owned(),
        color: [0.0, 0.0, 0.0, 1.0],
        width: 12.0,
        opacity: None,
        style: None,
        points: std::sync::Arc::new(vec![
            saier_scene::VectorPoint {
                x: 80.0,
                y: 80.0,
                pressure: 1.0,
                tilt_x: 0.7,
                tilt_y: 0.0,
                corner: true,
            },
            saier_scene::VectorPoint {
                x: 160.0,
                y: 80.0,
                pressure: 1.0,
                tilt_x: 0.7,
                tilt_y: 0.0,
                corner: true,
            },
        ]),
    };
    let legacy_preset = saier_brush::preset_for_vector_stroke(&legacy_stroke);
    assert!(legacy_preset.legacy_tilt);

    let tiles_before_resize = cached_tiles.clone();
    ctrl.apply_action(
        StudioAction::ResizeCanvas {
            width: 1024,
            height: 1024,
            anchor_center: false,
        },
        800.0,
        600.0,
    );
    let snap_resized = ctrl.store().snapshot("main").unwrap();
    let saier_scene::NodeContent::Vector {
        strokes: resized_strokes,
        cached_tiles: tiles_after_resize,
    } = &snap_resized.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer node");
    };
    assert_eq!(resized_strokes.len(), 1);
    assert!(!tiles_after_resize.is_empty());
    let coord = tiles_before_resize.keys().next().copied().unwrap();
    let t_before = ctrl
        .store()
        .pool()
        .get(tiles_before_resize.get(&coord).copied().unwrap())
        .unwrap();
    let t_after = ctrl
        .store()
        .pool()
        .get(tiles_after_resize.get(&coord).copied().unwrap())
        .unwrap();
    assert_eq!(t_before.content_hash(), t_after.content_hash());

    // Selecting Bristle tip from Pen then returning to Round Hard must restore Pen's zero tilt defaults.
    let mut tip_ctrl = StudioController::new();
    assert_eq!(tip_ctrl.view_model().tool, ActiveTool::Pen);
    assert_eq!(tip_ctrl.view_model().brush_tilt_size, 0.0);
    tip_ctrl.apply_action(
        StudioAction::SelectBuiltinBrushTip("bristle".to_owned()),
        800.0,
        600.0,
    );
    assert!(tip_ctrl.view_model().brush_tilt_size > 0.4);
    tip_ctrl.apply_action(
        StudioAction::SelectBuiltinBrushTip("round-hard".to_owned()),
        800.0,
        600.0,
    );
    assert_eq!(tip_ctrl.view_model().brush_tilt_size, 0.0);
}

#[test]
fn tiled_10000x10000_studio_controller_paints_and_avoids_dense_cache() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 10_000,
            height: 10_000,
        },
        1200.0,
        800.0,
    );
    assert_eq!(ctrl.canvas_size(), (10_000, 10_000));
    assert!(ctrl.is_tiled_canvas());
    assert!(ctrl.committed_rgba_cache().is_empty());
    let (ow, oh) = ctrl.overlay_dimensions();
    assert!(ow <= 2048 && oh <= 2048);
    assert_eq!(ctrl.overlay_rgba().len(), (ow * oh * 4) as usize);

    // Sync full must leave dense cache empty on >4096 tiled canvases.
    assert!(ctrl.sync_committed_cache_full().is_none());
    assert!(ctrl.committed_rgba_cache().is_empty());

    // Paint crimson dot at (128, 128) in tile (0, 0) and far edge dot at (9900, 9900) in tile (38, 38).
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1200.0, 800.0);
    ctrl.apply_action(StudioAction::SetRadius(24.0), 1200.0, 800.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.92, 0.08, 0.08, 1.0]),
        1200.0,
        800.0,
    );
    let [s1x, s1y] = ctrl.doc_to_screen(128.0, 128.0);
    ctrl.begin_pointer(s1x, s1y, 1.0, 0.0);
    ctrl.end_pointer();

    let [s2x, s2y] = ctrl.doc_to_screen(9900.0, 9900.0);
    ctrl.begin_pointer(s2x, s2y, 1.0, 10.0);
    ctrl.end_pointer();

    let (w0, h0, tile0) = ctrl.composite_tile_rgba(0, 0).unwrap();
    assert_eq!((w0, h0), (256, 256));
    let idx0 = (128 * 256 + 128) * 4;
    assert!(
        tile0[idx0] > 200 && tile0[idx0 + 1] <= 100 && tile0[idx0] > tile0[idx0 + 2] + 100,
        "expected crimson painted pixel in tile (0,0), got {:?}",
        &tile0[idx0..idx0 + 4]
    );

    let (wf, hf, tile_far) = ctrl.composite_tile_rgba(38, 38).unwrap();
    assert_eq!((wf, hf), (256, 256));
    let lx = 9900 - 38 * 256;
    let ly = 9900 - 38 * 256;
    let idx_far = (ly * 256 + lx) * 4;
    assert!(
        tile_far[idx_far] > 200
            && tile_far[idx_far + 1] <= 100
            && tile_far[idx_far] > tile_far[idx_far + 2] + 100,
        "expected crimson painted pixel in tile (38,38), got {:?}",
        &tile_far[idx_far..idx_far + 4]
    );

    // Navigator refresh uses sampled grid and must NOT allocate a 400 MB dense cache.
    ctrl.refresh_navigator_thumbnail();
    assert!(ctrl.committed_rgba_cache().is_empty());
    assert_eq!(ctrl.navigator_rgba().len(), 256 * 256 * 4);

    // Fitting a 32768x32768 canvas inside a standard window must zoom below 8%.
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 32_768,
            height: 32_768,
        },
        1200.0,
        800.0,
    );
    assert!(ctrl.committed_rgba_cache().is_empty());
    assert!(ctrl.view_model().zoom < 0.08);
    assert!(ctrl.view_model().zoom >= 0.01);

    // Painting and refreshing navigator on 32768x32768 stays bounded (no giant selection/timelapse OOM).
    let [gx, gy] = ctrl.doc_to_screen(100.0, 100.0);
    ctrl.begin_pointer(gx, gy, 1.0, 0.0);
    ctrl.end_pointer();
    ctrl.refresh_navigator_thumbnail();
    assert!(ctrl.committed_rgba_cache().is_empty());
    assert_eq!(ctrl.navigator_rgba().len(), 256 * 256 * 4);
}

#[test]
fn gpu_textured_live_stroke_and_wet_mix_commit_parity() {
    use saier_brush::BrushTextureKind;
    use saier_gpu::{GpuConfig, GpuEngine, GpuError};
    use std::sync::Arc;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => Arc::new(e),
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    // 1. Textured, elliptical, tilted, bristle-tip Pencil stays on GPU live-stroke overlay.
    let mut ctrl = StudioController::new();
    ctrl.set_gpu_engine(Arc::clone(&engine));
    ctrl.set_gpu_live_stroke_enabled(true);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pencil), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(28.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushRoundness(0.6), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetBrushTexture(BrushTextureKind::PaperGrain),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetBrushTextureStrength(0.65), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushTip("bristle".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetColor([0.1, 0.25, 0.85, 1.0]),
        1440.0,
        900.0,
    );
    ctrl.set_pen_tilt(18.0, -9.0);

    let [p0x, p0y] = ctrl.doc_to_screen(220.0, 220.0);
    let [p1x, p1y] = ctrl.doc_to_screen(360.0, 260.0);
    ctrl.begin_pointer(p0x, p0y, 0.85, 0.0);
    assert!(ctrl.is_gpu_live_stroke_active());
    assert!(ctrl.gpu_live_brush_tip().is_some());
    ctrl.move_pointer(p1x, p1y, 0.90, 16.0);
    assert!(ctrl.is_gpu_live_stroke_active());
    let (_clr, live_dabs) = ctrl.take_gpu_live_frame_ops();
    assert!(!live_dabs.is_empty());
    let before = ctrl.composite_committed_rgba().unwrap();
    ctrl.end_pointer();
    assert!(!ctrl.is_gpu_live_stroke_active());
    let after = ctrl.composite_committed_rgba().unwrap();
    assert_ne!(before, after);

    // 2. Watercolor wet-mix with attached GpuEngine activates GPU wet-mix session & commits tiles on pen-up.
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Watercolor),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(40.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetWatercolorWetEdge(0.45), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.85, 0.15, 0.25, 1.0]),
        1440.0,
        900.0,
    );
    let [w0x, w0y] = ctrl.doc_to_screen(200.0, 300.0);
    let [w1x, w1y] = ctrl.doc_to_screen(340.0, 310.0);
    ctrl.begin_pointer(w0x, w0y, 0.9, 20.0);
    assert!(ctrl.is_gpu_wet_mix_active());
    assert!(ctrl.is_in_raster_stroke());
    ctrl.move_pointer(w1x, w1y, 0.9, 36.0);
    assert!(ctrl.has_pending_gpu_wet_mix_dabs());
    let before_wc = ctrl.composite_committed_rgba().unwrap();
    ctrl.end_pointer();
    assert!(!ctrl.is_gpu_wet_mix_active());
    assert!(!ctrl.has_pending_gpu_wet_mix_dabs());
    let after_wc = ctrl.composite_committed_rgba().unwrap();
    assert_ne!(before_wc, after_wc);
}

#[test]
fn gpu_wet_mix_pen_up_refreshes_only_stroke_bounds_and_matches_full_canvas() {
    use saier_gpu::{GpuConfig, GpuEngine, GpuError};
    use StudioAction as A;
    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => std::sync::Arc::new(e),
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    let mut ctrl = StudioController::new();
    let set = |c: &mut StudioController, action| c.apply_action(action, 1440., 900.);
    set(
        &mut ctrl,
        A::NewCanvas {
            width: 512,
            height: 384,
        },
    );
    ctrl.set_gpu_engine(engine.clone());
    ctrl.set_gpu_live_stroke_enabled(true);
    set(
        &mut ctrl,
        A::SelectBuiltinBrushPreset("sai_watercolor_blend".into()),
    );
    set(&mut ctrl, A::SetRadius(64.));
    let id = ctrl.view_model().active_layer.unwrap().id;
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, 512, 384)
        .unwrap();
    for (i, fringe) in [0., 0.75, 1.].into_iter().enumerate() {
        set(&mut ctrl, A::SetLayerWatercolorFringe { id, fringe });
        set(
            &mut ctrl,
            A::SetColor([0.2, 0.8 - 0.25 * i as f32, 0.5, 1.]),
        );
        let before = ctrl.sync_committed_cache_full().unwrap().to_vec();
        let [x, y] = ctrl.doc_to_screen(252., 253.);
        let time = i as f64 * 100.;
        ctrl.begin_pointer(x, y, 0.9, time);
        assert!(ctrl.is_gpu_wet_mix_active());
        // Also cover a short stroke fully queued between two presentation frames.
        if i != 2 {
            assert!(ctrl.record_gpu_wet_mix_offscreen_for_test(
                &mut renderer,
                &engine.device,
                &engine.queue
            ));
        }
        ctrl.move_pointer(x + 14., y + 5., 1., time + 8.);
        ctrl.end_pointer();
        let updates = ctrl.flush_live_dirty_rects();
        let bytes: usize = updates.iter().map(|(_, rgba)| rgba.len()).sum();
        assert!(
            bytes > 0 && bytes < before.len() / 2,
            "uploaded {bytes} bytes"
        );
        let full = ctrl.composite_committed_rgba().unwrap();
        assert!(before != full);
        assert!(ctrl.committed_rgba_cache() == full);
        set(&mut ctrl, A::Undo);
        assert!(ctrl.composite_committed_rgba().unwrap() == before);
        set(&mut ctrl, A::Redo);
        assert!(ctrl.composite_committed_rgba().unwrap() == full);
    }
}

#[test]
fn gpu_wet_mix_prevents_double_composite_pins_layer_and_supports_250px_color_amount() {
    use saier_gpu::{GpuConfig, GpuEngine, GpuError, PresentUniforms};
    use std::sync::Arc;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => Arc::new(e),
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let mut ctrl = StudioController::new();
    ctrl.set_gpu_engine(Arc::clone(&engine));
    ctrl.set_gpu_live_stroke_enabled(true);

    // Verify radius >= 125.0 (250px diameter) is not clamped down and color_amount controls load.
    ctrl.apply_action(StudioAction::SetRadius(125.0), 1440.0, 900.0);
    assert!((ctrl.view_model().brush_radius - 125.0).abs() < 1e-4);
    ctrl.apply_action(StudioAction::SetBrushColorAmount(0.0), 1440.0, 900.0);

    // Seed a semi-transparent green dab on top layer over white base layer, then add a 2nd layer.
    let base_layer = ctrl.view_model().layers.last().unwrap().id;
    let top_layer = ctrl.view_model().layers[0].id;
    ctrl.apply_action(StudioAction::SelectLayer(top_layer), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(24.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(0.45), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.1, 0.8, 0.2, 1.0]), 1440.0, 900.0);
    ctrl.set_gpu_live_stroke_enabled(false);
    let [mx, my] = ctrl.doc_to_screen(120.0, 120.0);
    ctrl.begin_pointer(mx, my, 1.0, 0.0);
    ctrl.end_pointer();
    ctrl.set_gpu_live_stroke_enabled(true);
    let initial_full = ctrl.composite_committed_rgba().unwrap();

    // Now paint with Watercolor *away* from (120, 120) at (180, 180) inside the same tile (0,0),
    // and also switch active_layer to base_layer mid-stroke to test both fixes!
    let (cw, ch) = ctrl.canvas_size();
    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, cw, ch)
        .unwrap();

    ctrl.apply_action(
        StudioAction::SetLayerVisible(top_layer, false),
        1440.0,
        900.0,
    );
    let base_before_rgba = ctrl.composite_committed_rgba().unwrap();
    ctrl.apply_action(
        StudioAction::SetLayerVisible(top_layer, true),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SelectLayer(top_layer), 1440.0, 900.0);

    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Watercolor),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetBrushColorAmount(0.85), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.9, 0.1, 0.1, 1.0]), 1440.0, 900.0);
    let [wx, wy] = ctrl.doc_to_screen(190.0, 190.0);
    ctrl.begin_pointer(wx, wy, 0.9, 10.0);
    assert!(ctrl.record_gpu_wet_mix_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue
    ));

    // Readback preview at (120, 120): must match initial translucent mark without double-compositing!
    let uniforms = PresentUniforms {
        viewport_size: [cw as f32, ch as f32],
        canvas_size: [cw as f32, ch as f32],
        pan: [0.0, 0.0],
        zoom: 1.0,
        proposal_opacity: 0.0,
        split_x: -1.0,
        show_proposal: 0,
        dark_theme: 0,
        rotation_rad: 0.0,
        flip_h: 0,
        show_grid: 0,
        surface_is_srgb: 1,
        _pad1: 0,
    };
    let (preview_rgba, _) = renderer.render_existing_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &uniforms,
        cw,
        ch,
    );
    let mark_idx = ((120 * cw + 120) * 4) as usize;
    for ch_idx in 0..3 {
        let diff = (i32::from(preview_rgba[mark_idx + ch_idx])
            - i32::from(initial_full[mark_idx + ch_idx]))
        .abs();
        assert!(
            diff <= 3,
            "preview double-composited translucent mark at ch={ch_idx}: before={:?} preview={:?}",
            &initial_full[mark_idx..mark_idx + 4],
            &preview_rgba[mark_idx..mark_idx + 4]
        );
    }

    // Switch layer mid-stroke, then lift pen: stroke must commit to pinned `top_layer`, NOT `base_layer`!
    ctrl.apply_action(StudioAction::SelectLayer(base_layer), 1440.0, 900.0);
    ctrl.end_pointer();
    ctrl.apply_action(
        StudioAction::SetLayerVisible(top_layer, false),
        1440.0,
        900.0,
    );
    let base_after_rgba = ctrl.composite_committed_rgba().unwrap();
    assert_eq!(
        base_before_rgba, base_after_rgba,
        "pinned wet stroke leaked onto newly selected layer"
    );
    ctrl.apply_action(
        StudioAction::SetLayerVisible(top_layer, true),
        1440.0,
        900.0,
    );
    let final_full = ctrl.composite_committed_rgba().unwrap();
    assert_ne!(
        final_full, initial_full,
        "top_layer did not receive pinned wet stroke"
    );
}

#[test]
fn select_tool_eyedropper_mid_wet_stroke_commits_and_cleans_up() {
    use saier_gpu::{GpuConfig, GpuEngine, GpuError};
    use std::sync::Arc;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => Arc::new(e),
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    ctrl.set_gpu_engine(engine);
    ctrl.set_gpu_live_stroke_enabled(true);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Watercolor),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(24.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.1, 0.3, 0.9, 1.0]), 1440.0, 900.0);
    let before = ctrl.composite_committed_rgba().unwrap();

    let p0 = ctrl.doc_to_screen(160.0, 160.0);
    let p1 = ctrl.doc_to_screen(220.0, 160.0);
    ctrl.begin_pointer(p0[0], p0[1], 0.9, 0.0);
    ctrl.move_pointer(p1[0], p1[1], 0.9, 16.0);
    assert!(ctrl.is_gpu_wet_mix_active());

    // Switching to Eyedropper mid-stroke must finish & commit the active GPU wet-mix stroke cleanly.
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Eyedropper),
        1440.0,
        900.0,
    );
    assert!(
        !ctrl.is_gpu_wet_mix_active(),
        "GPU wet-mix session was stranded after mid-stroke tool switch"
    );
    let after = ctrl.composite_committed_rgba().unwrap();
    assert_ne!(
        before, after,
        "mid-stroke tool switch discarded active wet-mix stroke instead of committing"
    );
}

#[test]
fn select_tool_preserves_per_tool_color_amount() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    ctrl.set_gpu_live_stroke_enabled(false);
    // Give Pen blending + zero color_amount (pure wet-mixing pickup), then switch away and back.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushBlending(0.8), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushColorAmount(0.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(16.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.9, 0.1, 0.1, 1.0]), 1440.0, 900.0);

    // Switching to Watercolor must NOT inherit Pen's color_amount == 0.0.
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Watercolor),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetColor([0.9, 0.1, 0.1, 1.0]), 1440.0, 900.0);
    let before = ctrl.composite_committed_rgba().unwrap();
    let w0 = ctrl.doc_to_screen(64.0, 64.0);
    let w1 = ctrl.doc_to_screen(128.0, 64.0);
    ctrl.begin_pointer(w0[0], w0[1], 0.9, 0.0);
    ctrl.move_pointer(w1[0], w1[1], 0.9, 16.0);
    ctrl.end_pointer();
    let after_wc = ctrl.composite_committed_rgba().unwrap();
    assert_ne!(
        before, after_wc,
        "Watercolor inherited zero color_amount from Pen and painted nothing"
    );

    // Switching back to Pen restores Pen's saved color_amount == 0.0 (pure pickup on empty white pixels).
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    let p0 = ctrl.doc_to_screen(64.0, 192.0);
    let p1 = ctrl.doc_to_screen(128.0, 192.0);
    ctrl.begin_pointer(p0[0], p0[1], 0.9, 0.0);
    ctrl.move_pointer(p1[0], p1[1], 0.9, 32.0);
    ctrl.end_pointer();
    let after_pen = ctrl.composite_committed_rgba().unwrap();
    assert_eq!(
        after_wc, after_pen,
        "Pen did not preserve its own color_amount == 0.0 after switching back"
    );
}

#[test]
fn rotated_square_tip_cross_tile_stroke_has_no_clipped_corners() {
    let mut ctrl = StudioController::new();
    let cw = 320u32;
    let ch = 320u32;
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: cw,
            height: ch,
        },
        1440.0,
        900.0,
    );
    ctrl.set_gpu_live_stroke_enabled(false);
    let square_tip = saier_brush::CustomBrushTip {
        id: "test-solid-square".to_owned(),
        name: "Test Solid Square".to_owned(),
        width: 32,
        height: 32,
        alpha: vec![255; 32 * 32],
    };

    // 1. Dry Pen stroke with rotated square tip at x=178 (radius=48 -> rotated corner at x~110 < 128).
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.register_custom_tip_for_test(square_tip.clone());
    ctrl.apply_action(StudioAction::SetRadius(48.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetBrushRotation(std::f32::consts::FRAC_PI_4),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1440.0, 900.0);
    let _ = ctrl.flush_live_dirty_rect();

    let p = ctrl.doc_to_screen(178.0, 80.0);
    ctrl.begin_pointer(p[0], p[1], 1.0, 0.0);
    ctrl.end_pointer();

    let (dirty_rect, _) = ctrl
        .flush_live_dirty_rect()
        .expect("rotated square tip stroke should record dirty rect");
    assert!(
        dirty_rect.x < 128,
        "rotated square-tip dirty rect missed cross-tile corner x<128: {dirty_rect:?}"
    );
    let rgba_pen = ctrl.composite_committed_rgba().unwrap();
    let pen_corner_hit = (72..88).any(|y| {
        (114..128).any(|x| {
            let idx = (y * cw as usize + x) * 4;
            rgba_pen[idx] < 245
        })
    });
    assert!(
        pen_corner_hit,
        "rotated square-tip corner extending beyond radius into tile x=0 was clipped"
    );

    // 2. CPU Watercolor wet-mix stroke with the same rotated square tip at (178, 220).
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Watercolor),
        1440.0,
        900.0,
    );
    ctrl.register_custom_tip_for_test(square_tip);
    ctrl.apply_action(StudioAction::SetRadius(48.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(0.95), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetBrushRotation(std::f32::consts::FRAC_PI_4),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1440.0, 900.0);
    let _ = ctrl.flush_live_dirty_rect();

    let w = ctrl.doc_to_screen(178.0, 220.0);
    ctrl.begin_pointer(w[0], w[1], 1.0, 16.0);
    ctrl.end_pointer();
    let (wc_dirty, _) = ctrl
        .flush_live_dirty_rect()
        .expect("rotated wet-mix square tip should record dirty rect");
    assert!(
        wc_dirty.x < 128,
        "rotated wet-mix dirty rect missed cross-tile corner x<128: {wc_dirty:?}"
    );
    let rgba_wc = ctrl.composite_committed_rgba().unwrap();
    let wc_corner_hit = (212..228).any(|y| {
        (114..128).any(|x| {
            let idx = (y * cw as usize + x) * 4;
            rgba_wc[idx] < 245
        })
    });
    assert!(
        wc_corner_hit,
        "rotated wet-mix square corner extending beyond radius into tile x=0 was clipped"
    );
}

#[test]
fn import_sai2_from_action_and_drop_file_updates_document_and_report() {
    fn encode_dpcm_zero_tile(symbol_count: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut buf: u64 = 0;
        let mut bits: u32 = 0;
        let mut rem = symbol_count;
        while rem > 0 {
            let run = rem.min(135);
            if run >= 8 {
                buf |= (1u64 << 7) << bits;
                bits += 8;
                buf |= 1u64 << bits;
                bits += 1;
                buf |= ((run - 8) as u64) << bits;
                bits += 7;
                rem -= run;
            } else {
                buf |= 0b01u64 << bits;
                bits += 2;
                rem -= 1;
            }
            while bits >= 8 {
                out.push((buf & 0xff) as u8);
                buf >>= 8;
                bits -= 8;
            }
        }
        if bits > 0 {
            out.push((buf & 0xff) as u8);
        }
        out
    }

    let mut layr = Vec::new();
    layr.extend_from_slice(b"layr");
    layr.extend_from_slice(&2u32.to_le_bytes()); // layer_id
    layr.extend_from_slice(&0u32.to_le_bytes()); // link_group_id
    layr.extend_from_slice(&0u32.to_le_bytes()); // name_number
    layr.extend_from_slice(b"norm");
    layr.extend_from_slice(&0i32.to_le_bytes());
    layr.extend_from_slice(&0i32.to_le_bytes());
    layr.extend_from_slice(&0i32.to_le_bytes());
    layr.extend_from_slice(&0i32.to_le_bytes());
    layr.extend_from_slice(&1u32.to_le_bytes());
    layr.extend_from_slice(&1u32.to_le_bytes());
    layr.extend_from_slice(b"mul ");
    layr.extend_from_slice(&80u32.to_le_bytes());
    layr.extend_from_slice(&0x0001_0000u32.to_le_bytes());
    let utf16: Vec<u16> = "線画".encode_utf16().collect();
    let mut name_val = Vec::with_capacity(2 + utf16.len() * 2);
    name_val.extend_from_slice(&(utf16.len() as u16).to_le_bytes());
    for cu in utf16 {
        name_val.extend_from_slice(&cu.to_le_bytes());
    }
    layr.extend_from_slice(b"name");
    layr.extend_from_slice(&(name_val.len() as u32).to_le_bytes());
    layr.extend_from_slice(&name_val);
    layr.extend_from_slice(&0u32.to_le_bytes());

    let subtile = encode_dpcm_zero_tile(4096);
    let mut row = Vec::new();
    row.push(0xff);
    row.push(0xa0);
    row.extend_from_slice(&(subtile.len() as u16).to_le_bytes());
    row.extend_from_slice(&subtile);
    row.push(0xff);
    row.push(0xf1);
    let mut lpix = Vec::new();
    lpix.extend_from_slice(b"dpcm");
    lpix.extend_from_slice(&(row.len() as u32).to_le_bytes());
    lpix.extend_from_slice(&row);

    let data_start = 64u64 + 32u64;
    let mut sai2 = Vec::new();
    sai2.extend_from_slice(b"SAI-CANVAS-TYPE0");
    sai2.extend_from_slice(&[0x00, 0x01, 0x03, 0x00]);
    sai2.extend_from_slice(&320u32.to_le_bytes());
    sai2.extend_from_slice(&240u32.to_le_bytes());
    sai2.extend_from_slice(&0u32.to_le_bytes());
    sai2.extend_from_slice(&2u32.to_le_bytes());
    sai2.extend_from_slice(&2u32.to_le_bytes());
    sai2.extend_from_slice(&[0u8; 16]);
    sai2.extend_from_slice(&0xff808080u32.to_le_bytes());
    sai2.extend_from_slice(b"norm");
    sai2.extend_from_slice(b"layr");
    sai2.extend_from_slice(&2u32.to_le_bytes());
    sai2.extend_from_slice(&data_start.to_le_bytes());
    sai2.extend_from_slice(b"lpix");
    sai2.extend_from_slice(&2u32.to_le_bytes());
    sai2.extend_from_slice(&(data_start + layr.len() as u64).to_le_bytes());
    sai2.extend_from_slice(&layr);
    sai2.extend_from_slice(&lpix);

    let tmp = std::env::temp_dir().join(format!("saier-m801-ctrl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sai2_path = tmp.join("sketch.sai2");
    std::fs::write(&sai2_path, &sai2).unwrap();

    // 1. Fresh controller import marks the imported SAI2 document as unsaved and preserves layer + bg.
    let mut ctrl = StudioController::new();
    assert!(!ctrl.has_unsaved_changes());
    ctrl.apply_action(
        StudioAction::ImportSai2From(sai2_path.clone()),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.canvas_size(), (320, 240));
    assert!(
        ctrl.has_unsaved_changes(),
        "imported SAI2 document must require save prompt before closing"
    );
    let report = ctrl
        .last_sai2_import_report
        .as_ref()
        .expect("SAI2 import report should be populated");
    assert_eq!(report.imported_layer_count, 1);
    assert!(ctrl.view_model().layers.iter().any(|l| l.name == "線画"));

    // 2. Menu ImportSai2From while active tab has unsaved edits opens a new tab instead of overwriting.
    let tabs_before = ctrl.view_model().tabs.len();
    ctrl.apply_action(
        StudioAction::ImportSai2From(sai2_path.clone()),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().tabs.len(), tabs_before + 1);

    // 3. Staged macOS cloud import preserves original display_path title & recent artwork entry.
    let staged_copy = tmp.join("project");
    std::fs::copy(&sai2_path, &staged_copy).unwrap();
    let cloud_display = tmp.join("CloudCharacter.sai2");
    ctrl.apply_action(
        StudioAction::LoadProjectFromStaged {
            display_path: cloud_display.clone(),
            staged_path: staged_copy,
        },
        1440.0,
        900.0,
    );
    let active_tab = ctrl
        .view_model()
        .tabs
        .into_iter()
        .find(|t| t.active)
        .unwrap();
    assert_eq!(active_tab.title, "CloudCharacter");
    assert!(ctrl
        .view_model()
        .recent_artworks
        .iter()
        .any(|r| r.path == cloud_display.to_string_lossy()));

    // 4. Drag-and-drop path routes .sai2 into importer.
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.canvas_size(), (512, 512));
    ctrl.apply_action(StudioAction::DropFile(sai2_path), 1440.0, 900.0);
    assert_eq!(ctrl.canvas_size(), (320, 240));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn import_sai2_vector_ruler_selection_and_thumbnail_invalidation() {
    fn make_layr(id: u32, kind: &[u8; 4], tile_w: u32, tile_h: u32, name: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"layr");
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // link_group_id
        out.extend_from_slice(&0u32.to_le_bytes()); // name_number
        out.extend_from_slice(kind);
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&tile_w.to_le_bytes());
        out.extend_from_slice(&tile_h.to_le_bytes());
        out.extend_from_slice(b"norm");
        out.extend_from_slice(&100u32.to_le_bytes());
        out.extend_from_slice(&0x0001_0000u32.to_le_bytes());
        let utf16: Vec<u16> = name.encode_utf16().collect();
        let mut name_val = Vec::with_capacity(2 + utf16.len() * 2);
        name_val.extend_from_slice(&(utf16.len() as u16).to_le_bytes());
        for cu in utf16 {
            name_val.extend_from_slice(&cu.to_le_bytes());
        }
        out.extend_from_slice(b"name");
        out.extend_from_slice(&(name_val.len() as u32).to_le_bytes());
        out.extend_from_slice(&name_val);
        out.extend_from_slice(&0u32.to_le_bytes());
        out
    }

    fn make_solid_lpix_red() -> Vec<u8> {
        let mut row = Vec::new();
        row.push(0xff);
        row.push(0x50);
        row.extend_from_slice(&0x0000u16.to_le_bytes()); // B14
        row.extend_from_slice(&0x0000u16.to_le_bytes()); // G14
        row.extend_from_slice(&0x4000u16.to_le_bytes()); // R14
        row.extend_from_slice(&0x4000u16.to_le_bytes()); // A14
        row.push(0xff);
        row.push(0xf1);
        let mut lpix = Vec::new();
        lpix.extend_from_slice(b"dpcm");
        lpix.extend_from_slice(&(row.len() as u32).to_le_bytes());
        lpix.extend_from_slice(&row);
        lpix
    }

    fn make_solid_mask() -> Vec<u8> {
        let mut row = Vec::new();
        row.push(0xff);
        row.push(0x50);
        row.extend_from_slice(&0x4000u16.to_le_bytes());
        row.push(0xff);
        row.push(0xfe); // 0xf0 | (0 + 2 & 15) = 0xf2 -> wait: canvas 64x64 has 2x2 sub-tiles
        let mut m = Vec::new();
        m.extend_from_slice(b"dpcm");
        // For canvas 64x64, mask grid is 2x2 sub-tiles; row0 solid + skip1, row1 skip2.
        let mut r0 = Vec::new();
        r0.push(0xff);
        r0.push(0x50);
        r0.extend_from_slice(&0x4000u16.to_le_bytes());
        r0.push(0xff);
        r0.push(0x01);
        r0.extend_from_slice(&0u16.to_le_bytes()); // skip 1 sub-tile (tx=1)
        r0.push(0xff);
        r0.push(0xf2);
        let r1 = vec![0xff, 0x00, 0x01, 0x00, 0xff, 0xf2]; // skip 2 sub-tiles
        m.extend_from_slice(&(r0.len() as u32).to_le_bytes());
        m.extend_from_slice(&(r1.len() as u32).to_le_bytes());
        m.extend_from_slice(&r0);
        m.extend_from_slice(&r1);
        drop(row);
        m
    }

    fn push_tlv(buf: &mut Vec<u8>, tag: &[u8; 4], val: &[u8]) {
        buf.extend_from_slice(tag);
        buf.extend_from_slice(&(val.len() as u32).to_le_bytes());
        buf.extend_from_slice(val);
    }

    fn make_liwk() -> Vec<u8> {
        let mut strk = Vec::new();
        strk.extend_from_slice(&1u32.to_le_bytes());
        strk.extend_from_slice(&0u32.to_le_bytes());
        let mut scol = Vec::new();
        scol.extend_from_slice(&0u16.to_le_bytes()); // B14
        scol.extend_from_slice(&0x4000u16.to_le_bytes()); // G14
        scol.extend_from_slice(&0u16.to_le_bytes()); // R14
        scol.extend_from_slice(&0x4000u16.to_le_bytes()); // A14
        push_tlv(&mut strk, b"scol", &scol);
        let mut inkd = vec![0u8; 24];
        inkd[0..4].copy_from_slice(&5.0f32.to_le_bytes());
        inkd[4..8].copy_from_slice(&1.0f32.to_le_bytes());
        inkd[20..24].copy_from_slice(&1u32.to_le_bytes());
        push_tlv(&mut strk, b"inkd", &inkd);
        strk.extend_from_slice(&0u32.to_le_bytes());
        strk.extend_from_slice(&7u32.to_le_bytes());
        let mut hdr = [0u8; 32];
        hdr[0..4].copy_from_slice(&7u32.to_le_bytes());
        strk.extend_from_slice(&hdr);
        for (i, pos) in [[8.0f64, 16.0], [28.0, 24.0], [50.0, 44.0]]
            .iter()
            .enumerate()
        {
            strk.extend_from_slice(&((i + 1) as u32).to_le_bytes());
            strk.extend_from_slice(&pos[0].to_le_bytes());
            strk.extend_from_slice(&pos[1].to_le_bytes());
            strk.extend_from_slice(&[0u8; 32]);
            strk.extend_from_slice(&0.8f32.to_le_bytes());
            strk.extend_from_slice(&1.0f32.to_le_bytes());
            strk.extend_from_slice(&0u32.to_le_bytes());
        }
        strk.extend_from_slice(&0u32.to_le_bytes());
        strk.extend_from_slice(&0u32.to_le_bytes());

        let mut out = Vec::new();
        push_tlv(&mut out, b"strk", &strk);
        out.extend_from_slice(&0u32.to_le_bytes());
        out
    }

    fn make_pers() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"pers");
        push_tlv(&mut out, b"kind", &2u32.to_le_bytes());
        let mut vp1 = Vec::new();
        vp1.extend_from_slice(&(-40.0f32).to_le_bytes());
        vp1.extend_from_slice(&32.0f32.to_le_bytes());
        push_tlv(&mut out, b"vp1 ", &vp1);
        let mut vp2 = Vec::new();
        vp2.extend_from_slice(&140.0f32.to_le_bytes());
        vp2.extend_from_slice(&32.0f32.to_le_bytes());
        push_tlv(&mut out, b"vp2 ", &vp2);
        out.extend_from_slice(&0u32.to_le_bytes());
        out
    }

    let chunks: Vec<([u8; 4], u32, Vec<u8>)> = vec![
        (*b"layr", 1, make_layr(1, b"norm", 1, 1, "RedFill")),
        (*b"lpix", 1, make_solid_lpix_red()),
        (*b"layr", 2, make_layr(2, b"liwk", 0, 0, "VectorInk")),
        (*b"liwk", 2, make_liwk()),
        (*b"layr", 3, make_layr(3, b"pers", 0, 0, "Horizon2P")),
        (*b"pers", 3, make_pers()),
        (*b"layr", 4, make_layr(4, b"pers", 0, 0, "FuturePers")),
        (*b"pers", 4, b"persXXXX".to_vec()),
        (*b"mask", 1, make_solid_mask()),
    ];

    let table_len = (chunks.len() * 16) as u64;
    let mut data_off = 64u64 + table_len;
    let mut sai2 = Vec::new();
    sai2.extend_from_slice(b"SAI-CANVAS-TYPE0");
    sai2.extend_from_slice(&[0x00, 0x01, 0x03, 0x00]);
    sai2.extend_from_slice(&64u32.to_le_bytes());
    sai2.extend_from_slice(&64u32.to_le_bytes());
    sai2.extend_from_slice(&0u32.to_le_bytes());
    sai2.extend_from_slice(&chunks.len().to_le_bytes()[0..4]);
    sai2.extend_from_slice(&4u32.to_le_bytes());
    sai2.extend_from_slice(&[0u8; 16]);
    sai2.extend_from_slice(&0xffffffffu32.to_le_bytes());
    sai2.extend_from_slice(b"norm");
    for (tag, id, payload) in &chunks {
        sai2.extend_from_slice(tag);
        sai2.extend_from_slice(&id.to_le_bytes());
        sai2.extend_from_slice(&data_off.to_le_bytes());
        data_off += payload.len() as u64;
    }
    for (_, _, payload) in &chunks {
        sai2.extend_from_slice(payload);
    }

    let tmp = std::env::temp_dir().join(format!("saier-m802-ctrl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sai2_path = tmp.join("m802_scene.sai2");
    std::fs::write(&sai2_path, &sai2).unwrap();

    // Start on a same-size 64x64 clean canvas and warm thumbnail cache first.
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 64,
            height: 64,
        },
        1440.0,
        900.0,
    );
    for layer in &ctrl.view_model().layers {
        let _ = ctrl.layer_thumbnail_rgba(layer.id);
    }

    ctrl.apply_action(StudioAction::ImportSai2From(sai2_path), 1440.0, 900.0);
    assert_eq!(ctrl.canvas_size(), (64, 64));
    assert!(ctrl.has_unsaved_changes());

    // 1. Thumbnail cache was invalidated: RedFill layer shows solid red thumbnail pixels.
    let red_layer_id = ctrl
        .view_model()
        .layers
        .iter()
        .find(|l| l.name == "RedFill")
        .expect("RedFill layer should exist")
        .id;
    let thumb = ctrl
        .layer_thumbnail_rgba(red_layer_id)
        .expect("RedFill thumbnail should render");
    assert!(
        thumb
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] > 200 && px[1] < 25 && px[2] < 25 && px[3] > 200),
        "thumbnail cache should be invalidated on same-size import"
    );

    // 2. Selection mask chunk was decoded and installed into controller.
    let vm = ctrl.view_model();
    assert!(vm.has_selection);
    assert!(vm.selection_bounds.is_some());
    assert!(
        !vm.last_sai2_import_diagnostics.is_empty(),
        "diagnostic notices should surface in StudioViewModel"
    );
    assert!(!vm.ruler_layers.is_empty());

    // 3. Report + snapshot hold Vector node + Ruler node.
    let report = ctrl.last_sai2_import_report.as_ref().unwrap();
    assert_eq!(report.imported_vector_layer_count, 1);
    assert_eq!(report.imported_ruler_count, 1);
    let snap = ctrl.store().snapshot("main").unwrap();
    let has_vector = snap.nodes.values().any(|n| {
        matches!(
            &n.content,
            NodeContent::Vector {
                strokes,
                cached_tiles
            } if n.name == "VectorInk" && !strokes.is_empty() && !cached_tiles.is_empty()
        )
    });
    let has_ruler = snap.nodes.values().any(|n| {
        matches!(
            &n.content,
            NodeContent::Ruler(spec)
                if n.name == "Horizon2P" && spec.kind == RulerLayerKind::Perspective2P
        )
    });
    assert!(
        has_vector,
        "controller snapshot must contain imported VectorInk node"
    );
    assert!(
        has_ruler,
        "controller snapshot must contain imported Horizon2P ruler node"
    );

    // 4. [P3] Diagnostics stay scoped per tab across NewDocumentTab / SwitchDocumentTab.
    let imported_tab_idx = ctrl.view_model().active_tab_index;
    let orig_diag_count = ctrl.view_model().last_sai2_import_diagnostics.len();
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    assert!(
        ctrl.view_model().last_sai2_import_diagnostics.is_empty(),
        "switching to a clean tab must clear SAI2 diagnostics from the footer"
    );
    ctrl.apply_action(
        StudioAction::SwitchDocumentTab(imported_tab_idx),
        1440.0,
        900.0,
    );
    assert_eq!(
        ctrl.view_model().last_sai2_import_diagnostics.len(),
        orig_diag_count,
        "switching back to the imported SAI2 tab must restore its diagnostics report"
    );

    // 5. [P3] Dropping a corrupt `.sai2` onto a modified tab leaves active tab & count unchanged.
    let corrupt_path = tmp.join("corrupt.sai2");
    std::fs::write(&corrupt_path, b"NOT_A_SAI2_FILE").unwrap();
    let tabs_before_drop = ctrl.view_model().tabs.len();
    let active_idx_before = ctrl.view_model().active_tab_index;
    ctrl.apply_action(StudioAction::DropFile(corrupt_path), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().tabs.len(), tabs_before_drop);
    assert_eq!(ctrl.view_model().active_tab_index, active_idx_before);
    assert_eq!(
        ctrl.view_model().last_sai2_import_diagnostics.len(),
        orig_diag_count
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn m6_03_gpu_filter_liquify_and_mesh_warp_preview_lifecycle_and_commit_parity() {
    use saier_gpu::{GpuConfig, GpuEngine, GpuError};
    use std::sync::Arc;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => Arc::new(e),
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        512.0,
        512.0,
    );
    ctrl.set_gpu_engine(Arc::clone(&engine));
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 512.0, 512.0);
    ctrl.apply_action(StudioAction::SetRadius(28.0), 512.0, 512.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.90, 0.25, 0.20, 1.0]),
        512.0,
        512.0,
    );
    let p0 = ctrl.doc_to_screen(220.0, 256.0);
    let p1 = ctrl.doc_to_screen(290.0, 256.0);
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
    ctrl.move_pointer(p1[0], p1[1], 1.0, 8.0);
    ctrl.end_pointer();

    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, 512, 512)
        .unwrap();
    let baseline = ctrl.sync_committed_cache_full().unwrap().to_vec();
    let uniforms = ctrl.present_uniforms(512.0, 512.0);
    let (base_screen, _) = renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &baseline,
        None,
        &uniforms,
        512,
        512,
    );

    // 1. Filter preview lifecycle (non-committing, dispatches on GPU, clears cleanly).
    let head_before = ctrl.store().head_commit_id("main").unwrap();
    ctrl.apply_action(StudioAction::PreviewGaussianBlur(8.0), 512.0, 512.0);
    assert!(ctrl.has_pending_gpu_preview());
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head_before);
    assert!(ctrl.record_gpu_preview_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue,
        &uniforms,
    ));
    let (blur_screen, _) = renderer.render_existing_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &uniforms,
        512,
        512,
    );
    assert_ne!(
        blur_screen, base_screen,
        "GPU GaussianBlur preview must visibly update"
    );

    ctrl.apply_action(
        StudioAction::PreviewHueSaturation {
            hue_deg: 120.0,
            sat_delta: 0.2,
            light_delta: 0.0,
        },
        512.0,
        512.0,
    );
    assert!(ctrl.has_pending_gpu_preview());
    assert!(ctrl.record_gpu_preview_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue,
        &uniforms,
    ));
    ctrl.apply_action(StudioAction::ClearFilterPreview, 512.0, 512.0);
    assert!(ctrl.committed_dirty);
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head_before);

    // Refresh baseline committed texture after ClearFilterPreview.
    let restored = ctrl.sync_committed_cache_full().unwrap().to_vec();
    assert_eq!(restored, baseline);
    let _ = renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &restored,
        None,
        &uniforms,
        512,
        512,
    );

    // 2. GPU Liquify lifecycle & 1-step Undo.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Liquify), 512.0, 512.0);
    ctrl.apply_action(StudioAction::SetRadius(32.0), 512.0, 512.0);
    let ls0 = ctrl.doc_to_screen(256.0, 256.0);
    let ls1 = ctrl.doc_to_screen(256.0, 224.0);
    let ls2 = ctrl.doc_to_screen(256.0, 200.0);
    ctrl.begin_pointer(ls0[0], ls0[1], 1.0, 16.0);
    ctrl.move_pointer(ls1[0], ls1[1], 1.0, 24.0);
    ctrl.move_pointer(ls2[0], ls2[1], 1.0, 32.0);
    assert!(ctrl.has_pending_gpu_preview());
    assert!(ctrl.record_gpu_preview_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue,
        &uniforms,
    ));
    ctrl.end_pointer();
    assert_ne!(ctrl.store().head_commit_id("main").unwrap(), head_before);
    let after_liquify = ctrl.sync_committed_cache_full().unwrap().to_vec();
    assert_ne!(
        after_liquify, baseline,
        "GPU Liquify commit must deform pixels"
    );

    ctrl.apply_action(StudioAction::Undo, 512.0, 512.0);
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head_before);
    let after_undo = ctrl.sync_committed_cache_full().unwrap().to_vec();
    assert_eq!(
        after_undo, baseline,
        "GPU Liquify must undo cleanly in 1 step"
    );

    // 3. GPU Free Transform + MeshWarp preview & cancel/commit lifecycle.
    ctrl.apply_action(StudioAction::BeginFreeTransform, 512.0, 512.0);
    assert!(ctrl.has_pending_gpu_preview());
    assert!(ctrl.record_gpu_preview_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue,
        &uniforms,
    ));
    ctrl.apply_action(
        StudioAction::SetTransformMeshPoint {
            index: 5,
            pos: [275.0, 210.0],
        },
        512.0,
        512.0,
    );
    assert!(ctrl.has_pending_gpu_preview());
    assert!(ctrl.record_gpu_preview_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue,
        &uniforms,
    ));
    let (warp_screen, _) = renderer.render_existing_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &uniforms,
        512,
        512,
    );
    assert_ne!(warp_screen, base_screen);

    ctrl.apply_action(StudioAction::CancelFreeTransform, 512.0, 512.0);
    assert!(ctrl.has_pending_gpu_preview());
    assert!(ctrl.record_gpu_preview_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue,
        &uniforms,
    ));
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head_before);

    ctrl.apply_action(StudioAction::BeginFreeTransform, 512.0, 512.0);
    ctrl.apply_action(
        StudioAction::SetTransformMeshPoint {
            index: 5,
            pos: [270.0, 215.0],
        },
        512.0,
        512.0,
    );
    ctrl.apply_action(StudioAction::CommitFreeTransform, 512.0, 512.0);
    assert_ne!(ctrl.store().head_commit_id("main").unwrap(), head_before);
}

#[test]
fn m6_03_filter_selection_invalidation_thin_stroke_downsample_undo_transform_and_liquify_bounds() {
    use saier_gpu::{GpuConfig, GpuEngine, GpuError};
    use std::sync::Arc;

    let engine = match GpuEngine::new_headless(GpuConfig::default()) {
        Ok(e) => Arc::new(e),
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU error: {err}"),
    };

    // 1. Thin 1px stroke on a 2560x2560 zoomed-out canvas (> 2048px downsample) remains visible
    // under neutral GPU filter preview, and changing selection invalidates cached preview buffers.
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 2560,
            height: 2560,
        },
        512.0,
        512.0,
    );
    ctrl.set_gpu_engine(Arc::clone(&engine));
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 512.0, 512.0);
    ctrl.apply_action(StudioAction::SetRadius(0.75), 512.0, 512.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 512.0, 512.0);
    let p0 = ctrl.doc_to_screen(200.0, 1280.0);
    let p1 = ctrl.doc_to_screen(2360.0, 1280.0);
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
    ctrl.move_pointer(p1[0], p1[1], 1.0, 16.0);
    ctrl.end_pointer();

    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, 2560, 2560)
        .unwrap();
    let uniforms = ctrl.present_uniforms(512.0, 512.0);
    let baseline = ctrl.sync_committed_cache_full().unwrap().to_vec();
    let (base_screen, _) = renderer.render_committed_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &baseline,
        None,
        &uniforms,
        512,
        512,
    );

    ctrl.apply_action(
        StudioAction::PreviewBrightnessContrast {
            brightness: 0.0,
            contrast: 0.0,
        },
        512.0,
        512.0,
    );
    assert!(ctrl.record_gpu_preview_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue,
        &uniforms,
    ));
    let (thin_screen, _) = renderer.render_existing_offscreen_for_test(
        &engine.device,
        &engine.queue,
        &uniforms,
        512,
        512,
    );
    let stroke_px_count = thin_screen
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] > 0 && px[0] < 245)
        .count();
    let base_dark_count = base_screen
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] > 0 && px[0] < 245)
        .count();
    assert!(
        stroke_px_count > 50 && base_dark_count > 50,
        "1px stroke must remain visible in downsampled GPU filter preview (base={base_dark_count}, preview={stroke_px_count})"
    );

    // Selection change while filter preview is active must invalidate cached session & trigger redraw.
    ctrl.apply_action(
        StudioAction::PreviewHueSaturation {
            hue_deg: 120.0,
            sat_delta: 100.0,
            light_delta: 0.0,
        },
        512.0,
        512.0,
    );
    assert!(ctrl.record_gpu_preview_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue,
        &uniforms,
    ));
    ctrl.apply_action(StudioAction::SelectAll, 512.0, 512.0);
    assert!(ctrl.has_pending_gpu_preview());
    ctrl.apply_action(StudioAction::Deselect, 512.0, 512.0);
    assert!(ctrl.has_pending_gpu_preview());
    ctrl.apply_action(StudioAction::ClearFilterPreview, 512.0, 512.0);

    // 2. Undo during an active FreeTransform cancels transform & keeps state in sync.
    ctrl.apply_action(StudioAction::BeginFreeTransform, 512.0, 512.0);
    assert!(ctrl.free_transform_active());
    ctrl.apply_action(StudioAction::Undo, 512.0, 512.0);
    assert!(
        !ctrl.free_transform_active(),
        "Undo must cancel active free_transform rather than leaving orphaned overlay"
    );

    // 3. Huge pointer delta on Liquify Push derives halo from shader clamp without exploding tile budget.
    ctrl.apply_action(StudioAction::Redo, 512.0, 512.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Liquify), 512.0, 512.0);
    ctrl.apply_action(StudioAction::SetRadius(24.0), 512.0, 512.0);
    let ls0 = ctrl.doc_to_screen(1280.0, 1280.0);
    let ls1 = ctrl.doc_to_screen(2200.0, 1280.0);
    ctrl.begin_pointer(ls0[0], ls0[1], 1.0, 0.0);
    ctrl.move_pointer(ls1[0], ls1[1], 1.0, 8.0);
    assert!(ctrl.record_gpu_preview_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue,
        &uniforms,
    ));
    ctrl.end_pointer();
}

#[test]
fn imported_pigment_brush_package_propagates_through_controller_renders_green_and_guards_live_dab()
{
    use saier_brush::parse_brush_package_json;

    let tmp_dir =
        std::env::temp_dir().join(format!("saier-m9-01-ctrl-pigment-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let pkg_path = tmp_dir.join("pigment-brush.saierbrush");
    let export_path = tmp_dir.join("pigment-brush-export.saierbrush");

    let pkg_json = r#"{
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "m9-pigment-test",
        "name": "M9 Pigment Test",
        "presets": [{
            "id": "m9-pigment-custom",
            "name": "M9 Pigment Custom",
            "engine": "simple",
            "tipId": "round-hard",
            "size": 24.0,
            "opacity": 0.55,
            "spacing": 0.15,
            "hardness": 0.9,
            "blending": 0.0,
            "pigmentMix": 0.85,
            "pigmentLuminancePreserve": 0.42
        }]
    }"#;
    std::fs::write(&pkg_path, pkg_json).unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.set_gpu_live_stroke_enabled(true);
    ctrl.apply_action(StudioAction::SetRadius(24.0), 1440.0, 900.0);
    assert!(
        ctrl.can_start_gpu_live_stroke_for_test(false),
        "standard non-pigment pen >=16px should allow GPU live stroke"
    );

    ctrl.set_brush_package_path_for_test(pkg_path);
    ctrl.apply_action(StudioAction::ImportBrushPackage, 1440.0, 900.0);

    let vm = ctrl.view_model();
    assert!((vm.brush_pigment_mix - 0.85).abs() < 1e-4);
    assert!((vm.brush_pigment_luminance_preserve - 0.42).abs() < 1e-4);
    let preset = ctrl.current_preset_for_test();
    assert!((preset.pigment_mix - 0.85).abs() < 1e-4);
    assert!((preset.pigment_luminance_preserve - 0.42).abs() < 1e-4);
    let smudge_cfg = ctrl.active_smudge_config_for_test();
    assert!((smudge_cfg.pigment_mix - 0.85).abs() < 1e-4);
    assert!((smudge_cfg.pigment_luminance_preserve - 0.42).abs() < 1e-4);
    assert!(
        !ctrl.can_start_gpu_live_stroke_for_test(false),
        "pigment_mix > 1e-4 must bypass fixed-blend live_dab.wgsl preview"
    );

    // Paint an opaque yellow stroke first (temporarily disabling pigmentMix), then re-select
    // the imported custom preset to verify SelectCustomBrushPreset + ToolBrushProfile restore.
    ctrl.apply_action(StudioAction::SetBrushPigmentMix(0.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.85, 0.0, 1.0]), 1440.0, 900.0);
    let p_a = ctrl.doc_to_screen(96.0, 128.0);
    let p_b = ctrl.doc_to_screen(160.0, 128.0);
    ctrl.begin_pointer(p_a[0], p_a[1], 1.0, 0.0);
    ctrl.move_pointer(p_b[0], p_b[1], 1.0, 16.0);
    ctrl.end_pointer();

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset("m9-pigment-custom".to_owned()),
        1440.0,
        900.0,
    );
    assert!((ctrl.current_preset_for_test().pigment_mix - 0.85).abs() < 1e-4);
    assert!((ctrl.current_preset_for_test().pigment_luminance_preserve - 0.42).abs() < 1e-4);
    assert!(!ctrl.can_start_gpu_live_stroke_for_test(false));

    // Paint translucent blue at (128, 128) over yellow using the imported optical pigment brush.
    let p_mid = ctrl.doc_to_screen(128.0, 128.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.0, 0.15, 0.95, 1.0]),
        1440.0,
        900.0,
    );
    ctrl.begin_pointer(p_mid[0], p_mid[1], 1.0, 32.0);
    ctrl.end_pointer();

    let rgba = ctrl.composite_committed_rgba().unwrap();
    let mid_idx = (128 * 256 + 128) * 4;
    assert!(
        rgba[mid_idx + 1] > rgba[mid_idx] && rgba[mid_idx + 1] > rgba[mid_idx + 2],
        "expected green-dominant rendered overlap from imported pigment brush, got {:?}",
        &rgba[mid_idx..mid_idx + 4]
    );

    // SaveCustomBrushPreset + ToolBrushProfile roundtrip + ExportBrushPackage retain pigment fields.
    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    assert!((ctrl.current_preset_for_test().pigment_mix - 0.85).abs() < 1e-4);
    assert!((ctrl.current_preset_for_test().pigment_luminance_preserve - 0.42).abs() < 1e-4);

    ctrl.set_brush_package_path_for_test(export_path.clone());
    ctrl.apply_action(StudioAction::ExportBrushPackage, 1440.0, 900.0);
    let exported_json = std::fs::read_to_string(&export_path).unwrap();
    let redecoded = parse_brush_package_json(&exported_json).unwrap();
    assert!((redecoded.presets[0].pigment_mix - 0.85).abs() < 1e-4);
    assert!((redecoded.presets[0].pigment_luminance_preserve - 0.42).abs() < 1e-4);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn studio_pigment_brush_and_low_mix_trajectory_replay_match_live_canvas() {
    // 1. Blue over yellow with optical pigment brush: Studio trajectory replay matches live canvas within <= 3.
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(24.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetHardness(0.9), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushPigmentMix(0.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.85, 0.0, 1.0]), 1440.0, 900.0);

    let p_a = ctrl.doc_to_screen(96.0, 128.0);
    let p_b = ctrl.doc_to_screen(160.0, 128.0);
    ctrl.begin_pointer(p_a[0], p_a[1], 1.0, 0.0);
    ctrl.move_pointer(p_b[0], p_b[1], 1.0, 16.0);
    ctrl.end_pointer();

    ctrl.apply_action(StudioAction::SetBrushPigmentMix(1.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(0.55), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.0, 0.15, 0.95, 1.0]),
        1440.0,
        900.0,
    );
    let p_mid = ctrl.doc_to_screen(128.0, 128.0);
    ctrl.begin_pointer(p_mid[0], p_mid[1], 1.0, 32.0);
    ctrl.end_pointer();

    let live = ctrl.composite_committed_rgba().unwrap();
    ctrl.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetReplaySource(ReplaySource::StrokeTrajectory),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetReplayProgress(1.0), 1440.0, 900.0);
    let replay = ctrl.composite_committed_rgba().unwrap();

    let mid_idx = (128 * 256 + 128) * 4;
    let live_px = &live[mid_idx..mid_idx + 4];
    let replay_px = &replay[mid_idx..mid_idx + 4];
    assert!(
        replay_px[1] > replay_px[0] && replay_px[1] > replay_px[2],
        "expected green-dominant pigment trajectory replay, got replay={replay_px:?} live={live_px:?}"
    );
    for ch in 0..4 {
        assert!(
            replay_px[ch].abs_diff(live_px[ch]) <= 3,
            "pigment replay ch={ch} mismatch: replay={replay_px:?} vs live={live_px:?}"
        );
    }

    // 2. Low active pigment_mix=0.0019 recorded by Studio retains active state (>1e-4) and matches linear-light live canvas.
    let mut ctrl_low = StudioController::new();
    ctrl_low.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    ctrl_low.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl_low.apply_action(StudioAction::SetRadius(20.0), 1440.0, 900.0);
    ctrl_low.apply_action(StudioAction::SetHardness(0.9), 1440.0, 900.0);
    ctrl_low.apply_action(StudioAction::SetBrushPigmentMix(0.0019), 1440.0, 900.0);
    ctrl_low.apply_action(StudioAction::SetOpacity(1.0), 1440.0, 900.0);
    ctrl_low.apply_action(StudioAction::SetColor([1.0, 0.85, 0.0, 1.0]), 1440.0, 900.0);
    let c0 = ctrl_low.doc_to_screen(64.0, 64.0);
    ctrl_low.begin_pointer(c0[0], c0[1], 1.0, 0.0);
    ctrl_low.end_pointer();

    ctrl_low.apply_action(StudioAction::SetOpacity(0.55), 1440.0, 900.0);
    ctrl_low.apply_action(
        StudioAction::SetColor([0.0, 0.15, 0.95, 1.0]),
        1440.0,
        900.0,
    );
    ctrl_low.begin_pointer(c0[0], c0[1], 1.0, 16.0);
    ctrl_low.end_pointer();

    let strokes = ctrl_low.trajectory_strokes_for_test();
    assert_eq!(strokes.len(), 2);
    for (idx_s, stroke) in strokes.iter().enumerate() {
        let recorded_pm = stroke
            .brush_overrides
            .as_ref()
            .and_then(|ov| ov.pigment_mix);
        assert!(
            recorded_pm.is_some_and(|v| (v - 0.0019).abs() < 1e-6 && v > 1e-4),
            "stroke {idx_s} must preserve exact active pigment_mix=0.0019, got {recorded_pm:?}"
        );
    }

    let live_low = ctrl_low.composite_committed_rgba().unwrap();
    ctrl_low.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
    ctrl_low.apply_action(
        StudioAction::SetReplaySource(ReplaySource::StrokeTrajectory),
        1440.0,
        900.0,
    );
    ctrl_low.apply_action(StudioAction::SetReplayProgress(1.0), 1440.0, 900.0);
    let replay_low = ctrl_low.composite_committed_rgba().unwrap();

    let low_idx = (64 * 128 + 64) * 4;
    let live_low_px = &live_low[low_idx..low_idx + 4];
    let replay_low_px = &replay_low[low_idx..low_idx + 4];
    for ch in 0..4 {
        assert!(
            replay_low_px[ch].abs_diff(live_low_px[ch]) <= 3,
            "low-active pigment replay ch={ch} mismatch (must stay in linear-light path): replay={replay_low_px:?} vs live={live_low_px:?}"
        );
    }
}

#[test]
fn m7_02_on_canvas_text_editing_ime_handles_and_roundtrip_work() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1280.0,
        800.0,
    );

    // 1. Add initial horizontal text layer and click on it with Text tool to enter canvas edit mode.
    let spec = TextLayerSpec {
        text: "Hello World".to_owned(),
        font_size: 42.0,
        font_weight: 400,
        italic: false,
        align: TextAlign::Left,
        color: [0.05, 0.08, 0.12, 1.0],
        x: 64.0,
        y: 96.0,
        ..TextLayerSpec::default()
    };
    ctrl.apply_action(StudioAction::AddTextLayer(spec), 1280.0, 800.0);
    let text_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Text), 1280.0, 800.0);

    let [sx, sy] = ctrl.doc_to_screen(90.0, 112.0);
    ctrl.begin_pointer(sx, sy, 1.0, 100.0);
    ctrl.end_pointer();
    assert!(ctrl.is_text_editing());
    assert_eq!(ctrl.text_edit_layer_id(), Some(text_id));
    assert!(ctrl.text_edit_ime_rect_screen().is_some());

    // Double-click rapid streak selects a word cleanly.
    ctrl.begin_pointer(sx, sy, 1.0, 220.0);
    ctrl.end_pointer();
    assert!(
        ctrl.text_edit_selected_text().is_some(),
        "Double-click inside text box should select a word"
    );

    // 2. IME preedit renders inline before commit without altering stored node text.
    ctrl.apply_action(
        StudioAction::TextEditPreedit {
            text: "nihao".to_owned(),
            start: 5,
            length: 0,
        },
        1280.0,
        800.0,
    );
    let overlay_pre = ctrl.view_model().text_edit_overlay.unwrap();
    assert!(overlay_pre.has_preedit);
    assert!(!overlay_pre.preedit_quads_screen.is_empty());
    let stored_during_preedit = ctrl
        .store()
        .snapshot("main")
        .unwrap()
        .node(text_id)
        .and_then(|n| match &n.content {
            NodeContent::Text { spec, .. } => Some(spec.text.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(stored_during_preedit, "Hello World");

    // Insert committed IME text and finish with CommitTextEdit -> 1 Undo step.
    ctrl.apply_action(
        StudioAction::TextEditInsert("你好".to_owned()),
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::TextEditKey(TextEditKeyAction::End { extend: false }),
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::TextEditKey(TextEditKeyAction::Enter),
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::TextEditInsert("SAI3".to_owned()),
        1280.0,
        800.0,
    );
    let mut rich = ctrl.view_model().text_edit_overlay.unwrap().spec;
    rich.font_weight = 700;
    rich.italic = true;
    rich.align = TextAlign::Center;
    ctrl.apply_action(StudioAction::UpdateActiveTextEditSpec(rich), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::CommitTextEdit, 1280.0, 800.0);
    assert!(!ctrl.is_text_editing());

    let committed_spec = ctrl.view_model().active_layer.unwrap().text_spec.unwrap();
    assert!(committed_spec.text.contains("你好"));
    assert!(
        committed_spec.text.ends_with('\n'.to_string().as_str())
            || committed_spec.text.contains("SAI3")
    );
    assert_eq!(committed_spec.font_weight, 700);
    assert!(committed_spec.italic);
    assert_eq!(committed_spec.align, TextAlign::Center);

    // Single Undo reverts all text edits made during that session; Redo restores them.
    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);
    assert_eq!(
        ctrl.view_model()
            .active_layer
            .unwrap()
            .text_spec
            .unwrap()
            .text,
        "Hello World"
    );
    ctrl.apply_action(StudioAction::Redo, 1280.0, 800.0);
    assert!(
        ctrl.view_model()
            .active_layer
            .unwrap()
            .text_spec
            .unwrap()
            .italic
    );

    // 3. Transform handles: drag rotate knob & bottom-right corner on canvas.
    ctrl.apply_action(StudioAction::BeginTextEdit(text_id), 1280.0, 800.0);
    let overlay_box = ctrl.view_model().text_edit_overlay.unwrap();
    let br = overlay_box.box_corners_screen[2];
    ctrl.begin_pointer(br[0], br[1], 1.0, 1000.0);
    ctrl.move_pointer(br[0] + 40.0, br[1] + 20.0, 1.0, 1016.0);
    ctrl.end_pointer();
    let resized = ctrl.view_model().text_edit_overlay.unwrap();
    assert!(resized.spec.box_width.is_some());
    assert!(resized.spec.box_height.is_some());

    let rk = resized.rotate_knob_screen;
    ctrl.begin_pointer(rk[0], rk[1], 1.0, 1050.0);
    ctrl.move_pointer(rk[0] + 60.0, rk[1] + 30.0, 1.0, 1066.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::CommitTextEdit, 1280.0, 800.0);

    let after_handle_spec = ctrl.view_model().active_layer.unwrap().text_spec.unwrap();
    assert!(after_handle_spec.rotation_deg.abs() > 1.0);
    assert!(after_handle_spec.box_width.is_some());

    // 4. .saier save/load roundtrip preserves typography & box dimensions, and .psd export succeeds.
    let tmp_saier =
        std::env::temp_dir().join(format!("saier-m702-text-{}.saier", std::process::id()));
    let tmp_psd = std::env::temp_dir().join(format!("saier-m702-text-{}.psd", std::process::id()));
    let _ = std::fs::remove_file(&tmp_saier);
    let _ = std::fs::remove_file(&tmp_psd);
    ctrl.apply_action(
        StudioAction::SaveProjectAs(tmp_saier.clone()),
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::ExportPsdTo(tmp_psd.clone()), 1280.0, 800.0);
    assert!(tmp_psd.exists());

    let mut reloaded = StudioController::new();
    reloaded.apply_action(
        StudioAction::LoadProjectFrom(tmp_saier.clone()),
        1280.0,
        800.0,
    );
    let _ = std::fs::remove_file(&tmp_saier);
    let _ = std::fs::remove_file(&tmp_psd);
    let reloaded_snap = reloaded.store().snapshot("main").unwrap();
    let saved_node = reloaded_snap
        .nodes
        .values()
        .find_map(|n| match &n.content {
            NodeContent::Text { spec, .. } => Some(spec.clone()),
            _ => None,
        })
        .expect("saved text node should exist");
    assert_eq!(saved_node.font_weight, 700);
    assert!(saved_node.italic);
    assert_eq!(saved_node.align, TextAlign::Center);
    assert_eq!(saved_node.box_width, after_handle_spec.box_width);
    assert!((saved_node.rotation_deg - after_handle_spec.rotation_deg).abs() < 1e-3);

    // 5. Clicking empty canvas with empty default text and canceling removes placeholder layer cleanly.
    reloaded.apply_action(
        StudioAction::SetTextToolContent(String::new()),
        1280.0,
        800.0,
    );
    reloaded.apply_action(StudioAction::SelectTool(ActiveTool::Text), 1280.0, 800.0);
    let count_before_empty = reloaded.view_model().layers.len();
    let [ex, ey] = reloaded.doc_to_screen(420.0, 420.0);
    reloaded.begin_pointer(ex, ey, 1.0, 1200.0);
    reloaded.end_pointer();
    assert!(reloaded.is_text_editing());
    reloaded.apply_action(StudioAction::CancelTextEdit, 1280.0, 800.0);
    assert!(!reloaded.is_text_editing());
    assert_eq!(reloaded.view_model().layers.len(), count_before_empty);
}

#[test]
fn m7_03_icc_import_export_gamut_conversion_and_cmyk_soft_proofing_work() {
    use saier_scene::{ColorGamut, ParsedIccProfile, SoftProofProfile};
    use saier_storage::{
        decode_image_file_with_icc, decode_psd_bytes, encode_rgba8_to_png_with_profile,
        extract_jpeg_icc_profile,
    };

    // 1. Open a Display P3 PNG with embedded ICC -> document keeps Display P3 gamut
    let p3_png = encode_rgba8_to_png_with_profile(
        &vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 40, 255, 255, 250, 250, 250, 255,
        ],
        2,
        2,
        false,
        false,
        300.0,
        ColorGamut::DisplayP3,
        None,
    )
    .unwrap();
    let p3_path = std::env::temp_dir().join(format!("saier-m703-p3-{}.png", std::process::id()));
    std::fs::write(&p3_path, &p3_png).unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::OpenExternalFile(p3_path.clone()),
        1280.0,
        800.0,
    );
    let _ = std::fs::remove_file(&p3_path);
    assert_eq!(ctrl.document_gamut(), ColorGamut::DisplayP3);
    assert_eq!(ctrl.view_model().document_gamut, ColorGamut::DisplayP3);

    // 2. Convert working gamut Display P3 -> sRGB (undoable)
    ctrl.apply_action(
        StudioAction::SetDocumentColorGamut {
            gamut: ColorGamut::Srgb,
            convert_pixels: true,
        },
        1280.0,
        800.0,
    );
    assert_eq!(ctrl.document_gamut(), ColorGamut::Srgb);
    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);
    assert_eq!(ctrl.document_gamut(), ColorGamut::DisplayP3);
    ctrl.apply_action(StudioAction::Redo, 1280.0, 800.0);
    assert_eq!(ctrl.document_gamut(), ColorGamut::Srgb);

    // Switch to Adobe RGB before exporting with soft proof enabled
    ctrl.apply_action(
        StudioAction::SetDocumentColorGamut {
            gamut: ColorGamut::AdobeRgb,
            convert_pixels: true,
        },
        1280.0,
        800.0,
    );
    assert_eq!(ctrl.document_gamut(), ColorGamut::AdobeRgb);

    // 3. Export Adobe RGB PNG before soft proofing, then enable CMYK soft proofing + gamut warning and verify exports are byte-for-byte identical
    let out_png_clean =
        std::env::temp_dir().join(format!("saier-m703-clean-{}.png", std::process::id()));
    ctrl.apply_action(
        StudioAction::ExportPngTo(out_png_clean.clone()),
        1280.0,
        800.0,
    );
    let clean_png_bytes = std::fs::read(&out_png_clean).unwrap();
    let _ = std::fs::remove_file(&out_png_clean);

    ctrl.apply_action(
        StudioAction::SetSoftProofProfile(SoftProofProfile::JapanColor2001Coated),
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::ToggleGamutWarning, 1280.0, 800.0);
    let gpu_cm = ctrl.gpu_color_management();
    assert_eq!(gpu_cm.doc_gamut, ColorGamut::AdobeRgb);
    assert_eq!(
        gpu_cm.soft_proof.profile,
        SoftProofProfile::JapanColor2001Coated
    );
    assert!(gpu_cm.soft_proof.gamut_warning);

    let out_png = std::env::temp_dir().join(format!("saier-m703-out-{}.png", std::process::id()));
    let out_jpg = std::env::temp_dir().join(format!("saier-m703-out-{}.jpg", std::process::id()));
    let out_psd = std::env::temp_dir().join(format!("saier-m703-out-{}.psd", std::process::id()));
    ctrl.apply_action(StudioAction::ExportPngTo(out_png.clone()), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::ExportJpegTo(out_jpg.clone()), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::ExportPsdTo(out_psd.clone()), 1280.0, 800.0);

    let proof_png_bytes = std::fs::read(&out_png).unwrap();
    assert_eq!(
        clean_png_bytes, proof_png_bytes,
        "CMYK soft proofing and gamut warning must never alter exported PNG pixels"
    );
    let dec_png = decode_image_file_with_icc(&out_png).unwrap();
    assert_eq!(dec_png.gamut, ColorGamut::AdobeRgb);
    assert!(dec_png.rgba8[0] >= 215 && dec_png.rgba8[1] <= 5 && dec_png.rgba8[2] <= 5);
    let jpg_bytes = std::fs::read(&out_jpg).unwrap();
    let jpg_icc = ParsedIccProfile::parse(&extract_jpeg_icc_profile(&jpg_bytes).unwrap()).unwrap();
    assert_eq!(jpg_icc.classify_gamut(), Some(ColorGamut::AdobeRgb));
    let psd_bytes = std::fs::read(&out_psd).unwrap();
    let dec_psd = decode_psd_bytes(&psd_bytes).unwrap();
    assert_eq!(
        dec_psd.snapshot("main").unwrap().color_profile.gamut(),
        ColorGamut::AdobeRgb
    );

    let _ = std::fs::remove_file(&out_png);
    let _ = std::fs::remove_file(&out_jpg);
    let _ = std::fs::remove_file(&out_psd);
}

#[test]
fn opening_a_new_tab_commits_pending_text_to_its_original_canvas() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Text), 1280.0, 800.0);
    let [x, y] = ctrl.doc_to_screen(180.0, 240.0);
    ctrl.begin_pointer(x, y, 1.0, 0.0);
    ctrl.end_pointer();
    ctrl.apply_action(
        StudioAction::TextEditInsert("Original canvas".to_owned()),
        1280.0,
        800.0,
    );
    assert!(ctrl.is_text_editing());

    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 64,
            height: 64,
        },
        1280.0,
        800.0,
    );
    assert!(!ctrl.is_text_editing());
    assert!(ctrl.view_model().tabs[0].dirty);
    assert!(ctrl
        .view_model()
        .layers
        .iter()
        .all(|layer| layer.text_spec.is_none()));
    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1280.0, 800.0);
    let layers = ctrl.view_model().layers;
    assert!(layers.iter().any(|layer| layer
        .text_spec
        .as_ref()
        .is_some_and(|spec| spec.text == "Original canvas")));
}

#[test]
fn review_m702_provisional_text_undo_cancel_save_ghost_preedit_rotation_and_softwrap_work() {
    use saier_scene::{NodeContent, TextAlign, TextLayerSpec};
    use saier_studio::text_edit::TextEditKeyAction;
    use saier_studio::text_render::{layout_text_layer, text_hit_test_caret};

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 600,
            height: 600,
        },
        1280.0,
        800.0,
    );

    // #8: Provisional new text layer — Cancel leaves zero layers & unchanged head commit; Commit creates 1 undoable commit.
    let head_before = ctrl.store().head_commit_id("main").unwrap();
    let layers_before = ctrl.view_model().layers.len();
    ctrl.apply_action(
        StudioAction::SetTextToolContent("DraftText".to_owned()),
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Text), 1280.0, 800.0);
    let [bx, by] = ctrl.doc_to_screen(80.0, 80.0);
    ctrl.begin_pointer(bx, by, 1.0, 10.0);
    ctrl.end_pointer();
    assert!(ctrl.is_text_editing());
    assert!(ctrl.has_unsaved_changes());
    assert_eq!(ctrl.view_model().layers.len(), layers_before);
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head_before);
    ctrl.apply_action(StudioAction::CancelTextEdit, 1280.0, 800.0);
    assert!(!ctrl.is_text_editing());
    assert_eq!(ctrl.view_model().layers.len(), layers_before);
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head_before);

    // Click again, replace draft text, Commit -> 1 single commit so 1 Undo deletes the new layer cleanly.
    ctrl.begin_pointer(bx, by, 1.0, 20.0);
    ctrl.end_pointer();
    ctrl.apply_action(
        StudioAction::TextEditInsert("FinalText".to_owned()),
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::CommitTextEdit, 1280.0, 800.0);
    assert_eq!(ctrl.view_model().layers.len(), layers_before + 1);
    let text_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);
    assert_eq!(ctrl.view_model().layers.len(), layers_before);
    ctrl.apply_action(StudioAction::Redo, 1280.0, 800.0);
    assert_eq!(ctrl.view_model().layers.len(), layers_before + 1);

    // #2: Pending edits to saved text mark dirty and auto-commit on SaveProjectAs.
    let tmp_proj = std::env::temp_dir().join(format!(
        "saier-review-text-save-{}.saier",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&tmp_proj);
    ctrl.apply_action(StudioAction::SaveProjectAs(tmp_proj.clone()), 1280.0, 800.0);
    assert!(!ctrl.has_unsaved_changes());

    ctrl.apply_action(StudioAction::BeginTextEdit(text_id), 1280.0, 800.0);
    ctrl.apply_action(
        StudioAction::TextEditKey(TextEditKeyAction::SelectAll),
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::TextEditInsert("SavedInline".to_owned()),
        1280.0,
        800.0,
    );
    assert!(
        ctrl.has_unsaved_changes(),
        "unsaved canvas text draft must mark document dirty before clicking Done"
    );
    ctrl.apply_action(StudioAction::SaveProjectAs(tmp_proj.clone()), 1280.0, 800.0);
    assert!(!ctrl.is_text_editing());
    assert!(!ctrl.has_unsaved_changes());

    let mut reloaded = StudioController::new();
    reloaded.apply_action(
        StudioAction::OpenExternalFile(tmp_proj.clone()),
        1280.0,
        800.0,
    );
    let saved_text = reloaded
        .store()
        .snapshot("main")
        .unwrap()
        .nodes
        .values()
        .find_map(|n| match &n.content {
            NodeContent::Text { spec, .. } => Some(spec.text.clone()),
            _ => None,
        });
    assert_eq!(saved_text.as_deref(), Some("SavedInline"));
    let _ = std::fs::remove_file(&tmp_proj);

    // #3: Moving text across a 256px tile boundary clears old tile with zero ghosting; #9 preedit dismissal rebuilds tiles; #10 rotation keeps visual box center fixed.
    let tile_spec = TextLayerSpec {
        text: "MOVE".to_owned(),
        font_family: "Default".to_owned(),
        font_size: 48.0,
        color: [0.0, 0.0, 0.0, 1.0],
        x: 60.0,
        y: 60.0,
        box_width: Some(260.0),
        align: TextAlign::Left,
        ..TextLayerSpec::default()
    };
    ctrl.apply_action(StudioAction::AddTextLayer(tile_spec), 1280.0, 800.0);
    let move_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::BeginTextEdit(move_id), 1280.0, 800.0);

    // Preedit click dismissal (#9)
    ctrl.apply_action(
        StudioAction::TextEditPreedit {
            text: "PREEDIT_ZZZ".to_owned(),
            start: 11,
            length: 0,
        },
        1280.0,
        800.0,
    );
    assert!(
        ctrl.view_model()
            .text_edit_overlay
            .as_ref()
            .unwrap()
            .has_preedit
    );
    let box_pt = ctrl.doc_to_screen(68.0, 72.0);
    ctrl.begin_pointer(box_pt[0], box_pt[1], 1.0, 100.0);
    ctrl.end_pointer();
    assert!(
        !ctrl
            .view_model()
            .text_edit_overlay
            .as_ref()
            .unwrap()
            .has_preedit
    );

    // Vacated tile clearing (#3): move from x=60 to x=360 (across x=256 boundary) while editing
    let mut moved_spec = ctrl
        .view_model()
        .text_edit_overlay
        .as_ref()
        .unwrap()
        .spec
        .clone();
    moved_spec.x = 360.0;
    moved_spec.y = 320.0;
    ctrl.apply_action(
        StudioAction::UpdateActiveTextEditSpec(moved_spec),
        1280.0,
        800.0,
    );
    for px_x in [70u32, 90, 110] {
        let [sx, sy] = ctrl.doc_to_screen(px_x as f32, 82.0);
        let col = ctrl.sample_color_at_screen(sx, sy).unwrap();
        let _ = col; // Paper is sampled if committed; verify composited RGBA directly in old tile
    }
    let rgba = ctrl.composite_committed_rgba().unwrap();
    let old_sample = ((80 * 600 + 80) * 4) as usize;
    assert!(
        rgba[old_sample] > 240 && rgba[old_sample + 1] > 240 && rgba[old_sample + 2] > 235,
        "vacated old tile at (80,80) must show clean paper, got {:?}",
        &rgba[old_sample..old_sample + 4]
    );

    // #10: Rotation drag preserves visual box center
    let ov_before = ctrl.view_model().text_edit_overlay.clone().unwrap();
    let center_before = [
        (ov_before.box_corners_screen[0][0] + ov_before.box_corners_screen[2][0]) * 0.5,
        (ov_before.box_corners_screen[0][1] + ov_before.box_corners_screen[2][1]) * 0.5,
    ];
    let knob = ov_before.rotate_knob_screen;
    ctrl.begin_pointer(knob[0], knob[1], 1.0, 200.0);
    ctrl.move_pointer(center_before[0] + 80.0, center_before[1], 1.0, 220.0);
    ctrl.end_pointer();
    let ov_after = ctrl.view_model().text_edit_overlay.clone().unwrap();
    assert!(ov_after.spec.rotation_deg.abs() > 20.0);
    let center_after = [
        (ov_after.box_corners_screen[0][0] + ov_after.box_corners_screen[2][0]) * 0.5,
        (ov_after.box_corners_screen[0][1] + ov_after.box_corners_screen[2][1]) * 0.5,
    ];
    let shift_px = (center_after[0] - center_before[0]).hypot(center_after[1] - center_before[1]);
    assert!(
        shift_px < 1.5,
        "rotation drag shifted box center by {shift_px:.2}px"
    );
    ctrl.apply_action(StudioAction::CommitTextEdit, 1280.0, 800.0);

    // #11: Soft-wrap caret preserves visual line 2 at shared byte boundary
    let wrap_spec = TextLayerSpec {
        text: "AAAA BBBB".to_owned(),
        font_family: "Default".to_owned(),
        font_size: 24.0,
        box_width: Some(80.0),
        ..TextLayerSpec::default()
    };
    let wrap_layout = layout_text_layer(&wrap_spec);
    assert!(
        wrap_layout.lines.len() >= 2,
        "expected soft wrap into >=2 lines, got {}",
        wrap_layout.lines.len()
    );
    let l1_start = wrap_layout.lines[1].byte_start;
    let first_glyph_l1 = &wrap_layout.glyphs[wrap_layout.lines[1].glyph_range.clone()][0];
    let click_l1_start = [
        wrap_layout.lines[1].origin_x + 1.0,
        first_glyph_l1.local_y + 4.0,
    ];
    let (hit_idx, prefer_downstream) =
        text_hit_test_caret(&wrap_spec, &wrap_layout, click_l1_start);
    assert_eq!(hit_idx, l1_start);
    assert!(
        prefer_downstream,
        "clicking start of wrapped line 2 must set downstream affinity"
    );
    let mut wrap_session = saier_studio::text_edit::TextEditSession::new(
        saier_scene::NodeId(999),
        wrap_spec.clone(),
        false,
        std::collections::HashMap::new(),
    );
    wrap_session.caret = hit_idx;
    wrap_session.anchor = hit_idx;
    wrap_session.caret_affinity_downstream = prefer_downstream;
    assert!(wrap_session.handle_key(TextEditKeyAction::End { extend: false }, &wrap_layout));
    assert_eq!(wrap_session.caret, wrap_layout.lines[1].byte_end);
}

#[test]
fn review_m703_picker_gamut_parity_and_text_vector_conversion_work() {
    use saier_scene::{ColorGamut, NodeContent, TextLayerSpec};
    use saier_storage::encode_rgba8_to_png_with_profile;

    // #7: In a Display P3 document, painting with sRGB picker [1, 0, 0, 1] produces the same working RGB as an sRGB red PNG AND eyedropper reads back [1, 0, 0, 1].
    let p3_png = encode_rgba8_to_png_with_profile(
        &[255u8, 0, 0, 255].repeat(16 * 16),
        16,
        16,
        false,
        false,
        300.0,
        ColorGamut::DisplayP3,
        None,
    )
    .unwrap();
    let tmp_p3 = std::env::temp_dir().join(format!("saier-review-p3-{}.png", std::process::id()));
    std::fs::write(&tmp_p3, &p3_png).unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::OpenExternalFile(tmp_p3.clone()),
        1280.0,
        800.0,
    );
    let _ = std::fs::remove_file(&tmp_p3);
    assert_eq!(ctrl.document_gamut(), ColorGamut::DisplayP3);

    ctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::SetRadius(8.0), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), 1280.0, 800.0);
    let [sx, sy] = ctrl.doc_to_screen(8.0, 8.0);
    ctrl.begin_pointer(sx, sy, 1.0, 10.0);
    ctrl.end_pointer();

    let snap_p3 = ctrl.store().snapshot("main").unwrap();
    let active_lid = ctrl.view_model().active_layer.unwrap().id;
    let tid = *snap_p3
        .node(active_lid)
        .unwrap()
        .tiles()
        .unwrap()
        .values()
        .next()
        .unwrap();
    let px = ctrl.store().pool().get(tid).unwrap().get_pixel(8, 8);
    let expected_p3_red =
        saier_scene::gamut_to_gamut_matrix(ColorGamut::Srgb, ColorGamut::DisplayP3);
    let stored_r = saier_scene::u16_to_f32(px[0]);
    let stored_g = saier_scene::u16_to_f32(px[1]);
    assert!(
        (stored_r - expected_p3_red[0][0]).abs() < 0.02
            && (stored_g - expected_p3_red[1][0]).abs() < 0.02,
        "expected sRGB red converted to Display P3 working color ({:.3}, {:.3}), got ({:.3}, {:.3})",
        expected_p3_red[0][0],
        expected_p3_red[1][0],
        stored_r,
        stored_g
    );
    let sampled_srgb = ctrl.sample_color_at_screen(sx, sy).unwrap();
    assert!(
        (sampled_srgb[0] - 1.0).abs() < 0.03 && sampled_srgb[1] < 0.04,
        "eyedropper on Display P3 stroke painted with sRGB red should return sRGB red, got {sampled_srgb:?}"
    );

    // #6: Convert Working Color Profile converts Text & Vector colors and tiles in the same transaction.
    let text_spec = TextLayerSpec {
        text: "Color".to_owned(),
        color: [1.0, 0.0, 0.0, 1.0],
        outline_color: [0.0, 1.0, 0.0, 1.0],
        x: 4.0,
        y: 4.0,
        font_size: 16.0,
        ..TextLayerSpec::default()
    };
    ctrl.apply_action(StudioAction::AddTextLayer(text_spec), 1280.0, 800.0);
    let text_id = ctrl.view_model().active_layer.unwrap().id;

    ctrl.apply_action(StudioAction::AddVectorLayer, 1280.0, 800.0);
    let vlid = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1280.0, 800.0);
    let [v0x, v0y] = ctrl.doc_to_screen(2.0, 2.0);
    let [v1x, v1y] = ctrl.doc_to_screen(12.0, 12.0);
    ctrl.begin_pointer(v0x, v0y, 1.0, 30.0);
    ctrl.move_pointer(v1x, v1y, 1.0, 40.0);
    ctrl.end_pointer();

    let text_before_r = match &ctrl
        .store()
        .snapshot("main")
        .unwrap()
        .node(text_id)
        .unwrap()
        .content
    {
        NodeContent::Text { spec, .. } => spec.color[0],
        _ => panic!("expected text"),
    };
    let vec_before_r = match &ctrl
        .store()
        .snapshot("main")
        .unwrap()
        .node(vlid)
        .unwrap()
        .content
    {
        NodeContent::Vector { strokes, .. } => strokes[0].color[0],
        _ => panic!("expected vector"),
    };

    ctrl.apply_action(
        StudioAction::SetDocumentColorGamut {
            gamut: ColorGamut::AdobeRgb,
            convert_pixels: true,
        },
        1280.0,
        800.0,
    );
    let snap_adobe = ctrl.store().snapshot("main").unwrap();
    let text_after_r = match &snap_adobe.node(text_id).unwrap().content {
        NodeContent::Text { spec, .. } => spec.color[0],
        _ => panic!("expected text"),
    };
    let vec_after_r = match &snap_adobe.node(vlid).unwrap().content {
        NodeContent::Vector { strokes, .. } => strokes[0].color[0],
        _ => panic!("expected vector"),
    };
    assert!(
        (text_after_r - text_before_r).abs() > 0.05,
        "text layer color should convert from DisplayP3 ({text_before_r}) to AdobeRgb ({text_after_r})"
    );
    assert!(
        (vec_after_r - vec_before_r).abs() > 0.05,
        "vector stroke color should convert from DisplayP3 ({vec_before_r}) to AdobeRgb ({vec_after_r})"
    );

    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);
    assert_eq!(ctrl.document_gamut(), ColorGamut::DisplayP3);
    let text_undone_r = match &ctrl
        .store()
        .snapshot("main")
        .unwrap()
        .node(text_id)
        .unwrap()
        .content
    {
        NodeContent::Text { spec, .. } => spec.color[0],
        _ => panic!("expected text"),
    };
    assert!((text_undone_r - text_before_r).abs() < 1e-5);
}

#[test]
fn set_document_color_gamut_commits_active_free_transform_before_conversion() {
    use saier_scene::ColorGamut;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 800.0);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::SetRadius(24.0), 1280.0, 800.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1280.0, 800.0);
    let [sx0, sy0] = ctrl.doc_to_screen(400.0, 300.0);
    let [sx1, sy1] = ctrl.doc_to_screen(420.0, 300.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 10.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 20.0);
    ctrl.end_pointer();

    let layer_id = ctrl.view_model().active_layer.expect("active layer").id;
    let sample_doc = |c: &StudioController| -> [u16; 4] {
        let snap = c.store().snapshot("main").unwrap();
        let node = snap.node(layer_id).unwrap();
        let tiles = node.tiles().unwrap();
        for (&_coord, &tid) in tiles.iter() {
            if let Some(buf) = c.store().pool().get(tid) {
                for py in 0..saier_scene::TILE_SIZE {
                    for px in 0..saier_scene::TILE_SIZE {
                        let px_val = buf.get_pixel(px, py);
                        if px_val[3] > 60_000 {
                            return px_val;
                        }
                    }
                }
            }
        }
        panic!("expected opaque stroke pixel");
    };

    let before_px = sample_doc(&ctrl);
    assert!(before_px[0] > 60_000 && before_px[1] < 1000);

    // Start Free Transform, then convert sRGB -> Display P3 while transform is active.
    ctrl.apply_action(StudioAction::BeginFreeTransform, 1280.0, 800.0);
    assert!(ctrl.view_model_for_frame(false).free_transform_active);

    ctrl.apply_action(
        StudioAction::SetDocumentColorGamut {
            gamut: ColorGamut::DisplayP3,
            convert_pixels: true,
        },
        1280.0,
        800.0,
    );
    assert!(
        !ctrl.view_model_for_frame(false).free_transform_active,
        "converting working profile must resolve active free transform first"
    );

    // Applying a subsequent CommitFreeTransform must be a no-op and preserve converted P3 red.
    ctrl.apply_action(StudioAction::CommitFreeTransform, 1280.0, 800.0);
    let after_px = sample_doc(&ctrl);
    // Pure sRGB red converted into Display P3 loses red intensity (~0.8225) and gains green (~0.0332).
    assert!(
        after_px[0] < 58_000 && after_px[1] > 1000,
        "expected converted Display P3 red, got {after_px:?}"
    );
}

#[test]
fn set_document_color_gamut_deduplicates_shared_raster_tiles() {
    use saier_scene::ColorGamut;

    let mut ctrl = StudioController::new();
    let snap = ctrl.store().snapshot("main").unwrap();
    let paper_id = snap
        .node(snap.root_id)
        .unwrap()
        .children
        .first()
        .copied()
        .expect("paper layer");

    let before_unique: std::collections::HashSet<_> = snap
        .node(paper_id)
        .unwrap()
        .tiles()
        .unwrap()
        .values()
        .copied()
        .collect();
    let tile_count = snap.node(paper_id).unwrap().tiles().unwrap().len();
    assert!(tile_count > 1, "expected multi-tile paper layer");
    assert_eq!(before_unique.len(), 1, "paper tiles should start shared");

    ctrl.apply_action(
        StudioAction::SetDocumentColorGamut {
            gamut: ColorGamut::DisplayP3,
            convert_pixels: true,
        },
        1280.0,
        800.0,
    );

    let after_unique: std::collections::HashSet<_> = ctrl
        .store()
        .snapshot("main")
        .unwrap()
        .node(paper_id)
        .unwrap()
        .tiles()
        .unwrap()
        .values()
        .copied()
        .collect();
    assert_eq!(
        after_unique.len(),
        1,
        "converting shared raster tiles must reuse a single converted TileId per source TileId"
    );
}

#[test]
fn m9_02_impasto_stroke_shades_with_lighting_and_undoes_atomically() {
    use saier_scene::{ImpastoLighting, MEDIA_CH_GLOSS, MEDIA_CH_HEIGHT, MEDIA_CH_WETNESS};

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    ctrl.set_gpu_live_stroke_enabled(true);
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("impasto_oil".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(14.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushBlending(0.0), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.75, 0.25, 0.15, 1.0]),
        1440.0,
        900.0,
    );

    let vm = ctrl.view_model();
    assert!(vm.brush_impasto_depth > 0.7);
    assert!(vm.brush_impasto_gloss > 0.4);
    assert!(
        !ctrl.can_start_gpu_live_stroke_for_test(false),
        "active impasto brush must bypass fixed-blend GPU live stroke"
    );

    let active_id = vm.active_layer.as_ref().expect("active layer").id;

    // Live stroke renders relief shading even before commit (top rim brighter than bottom rim under 315deg top-left lighting).
    let p0 = ctrl.doc_to_screen(64.0, 128.0);
    let p_mid = ctrl.doc_to_screen(128.0, 128.0);
    let p1 = ctrl.doc_to_screen(192.0, 128.0);
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
    ctrl.move_pointer(p_mid[0], p_mid[1], 1.0, 8.0);
    ctrl.move_pointer(p1[0], p1[1], 1.0, 16.0);
    let live_rgba = ctrl.composite_committed_rgba().expect("live composite");
    assert_eq!(live_rgba.len(), 256 * 256 * 4);
    let lum_px = |rgba: &[u8], x: usize, y: usize| -> f32 {
        let i = (y * 256 + x) * 4;
        0.2126 * f32::from(rgba[i])
            + 0.7152 * f32::from(rgba[i + 1])
            + 0.0722 * f32::from(rgba[i + 2])
    };
    let live_top: f32 = (114..125).map(|y| lum_px(&live_rgba, 96, y)).sum();
    let live_bot: f32 = (132..143).map(|y| lum_px(&live_rgba, 96, y)).sum();
    assert!(
        (live_top - live_bot).abs() > 2.0,
        "live stroke must render 3D impasto relief shading before commit: top={live_top}, bot={live_bot}"
    );
    ctrl.end_pointer();

    // After commit, layer holds media_tiles with non-zero impasto height & gloss, and 0 wetness.
    let snap = ctrl.store().snapshot("main").unwrap();
    let node = snap.node(active_id).unwrap();
    let media_map = node.media_tiles.as_ref().expect("media_tiles committed");
    let pool = ctrl.store().pool();
    let mut max_h = 0u16;
    let mut max_g = 0u16;
    let mut max_w = 0u16;
    for &tid in media_map.values() {
        let buf = pool.get(tid).unwrap();
        for px in buf.as_pixels() {
            max_h = max_h.max(px[MEDIA_CH_HEIGHT]);
            max_g = max_g.max(px[MEDIA_CH_GLOSS]);
            max_w = max_w.max(px[MEDIA_CH_WETNESS]);
        }
    }
    assert!(max_h > 0, "impasto stroke must deposit non-zero height");
    assert!(max_g > 0, "impasto stroke must deposit non-zero gloss");
    assert_eq!(max_w, 0, "impasto oil stroke should not deposit wetness");

    let vm_after = ctrl.view_model();
    let layer_after = vm_after.active_layer.as_ref().unwrap();
    assert!(layer_after.has_impasto_media);
    assert!(!layer_after.has_wet_media);

    // Single Undo atomically reverts both raster pixels and media_tiles!
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    let snap_undone = ctrl.store().snapshot("main").unwrap();
    let node_undone = snap_undone.node(active_id).unwrap();
    assert!(
        node_undone.media_tiles.is_none(),
        "single undo must atomically revert media_tiles"
    );
    assert!(
        node_undone.tiles().unwrap().is_empty(),
        "single undo must atomically revert color tiles"
    );
    assert!(!ctrl.view_model().active_layer.unwrap().has_impasto_media);

    // Redo restores both, then verify SetImpastoLighting azimuth flip alters top vs bottom rim shading.
    ctrl.apply_action(StudioAction::Redo, 1440.0, 900.0);
    assert!(ctrl.view_model().active_layer.unwrap().has_impasto_media);

    ctrl.apply_action(
        StudioAction::SetImpastoLighting(ImpastoLighting {
            enabled: true,
            azimuth_deg: 270.0,
            elevation_deg: 35.0,
            strength: 2.0,
            specular: 1.5,
        }),
        1440.0,
        900.0,
    );
    let top_lit = ctrl.composite_committed_rgba().unwrap();

    ctrl.apply_action(
        StudioAction::SetImpastoLighting(ImpastoLighting {
            enabled: true,
            azimuth_deg: 90.0,
            elevation_deg: 35.0,
            strength: 2.0,
            specular: 1.5,
        }),
        1440.0,
        900.0,
    );
    let bot_lit = ctrl.composite_committed_rgba().unwrap();

    let lum_at = |rgba: &[u8], x: usize, y: usize| -> f32 {
        let i = (y * 256 + x) * 4;
        0.2126 * f32::from(rgba[i])
            + 0.7152 * f32::from(rgba[i + 1])
            + 0.0722 * f32::from(rgba[i + 2])
    };
    let mut top_band_diff = 0.0_f32;
    let mut bot_band_diff = 0.0_f32;
    for y in 110..126 {
        top_band_diff += lum_at(&top_lit, 128, y) - lum_at(&bot_lit, 128, y);
    }
    for y in 130..146 {
        bot_band_diff += lum_at(&bot_lit, 128, y) - lum_at(&top_lit, 128, y);
    }
    assert!(
        top_band_diff > 5.0 && bot_band_diff > 5.0,
        "flipping light azimuth 270->90 must shift top/bottom rim brightness: top_diff={top_band_diff}, bot_diff={bot_band_diff}"
    );
}

#[test]
fn m9_02_wet_watercolor_diffuses_and_dry_layers_are_undoable() {
    use saier_scene::MEDIA_CH_WETNESS;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("wet_watercolor".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(14.0), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.1, 0.35, 0.85, 1.0]),
        1440.0,
        900.0,
    );

    let vm0 = ctrl.view_model();
    assert!(vm0.brush_water_amount > 0.5);
    assert!(vm0.brush_water_diffusion > 0.5);
    assert!(vm0.brush_granulation > 0.4);
    assert!(vm0.brush_backrun_strength > 0.4);

    let active_id = vm0.active_layer.as_ref().unwrap().id;
    let p0 = ctrl.doc_to_screen(96.0, 128.0);
    let p1 = ctrl.doc_to_screen(160.0, 128.0);
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
    ctrl.move_pointer(p1[0], p1[1], 1.0, 16.0);
    ctrl.end_pointer();

    let vm1 = ctrl.view_model();
    let active1 = vm1.active_layer.as_ref().unwrap();
    assert!(
        active1.has_wet_media,
        "wet watercolor stroke must leave wet media"
    );

    // Verify wetness channel is non-zero in media_tiles and diffusion spread wetness past initial dab rim.
    let snap1 = ctrl.store().snapshot("main").unwrap();
    let node1 = snap1.node(active_id).unwrap();
    assert!(node1.media_tiles.is_some());
    assert!(!node1.tiles().unwrap().is_empty());
    let m_tid1 = node1.media_tiles.as_ref().unwrap()[&saier_scene::TileCoord { x: 0, y: 0 }];
    let media_buf1 = ctrl.store().pool().get(m_tid1).unwrap();
    let mut wet_pixel_count = 0usize;
    for px in media_buf1.as_pixels() {
        if px[MEDIA_CH_WETNESS] > 0 {
            wet_pixel_count += 1;
        }
    }
    assert!(
        wet_pixel_count > 100,
        "wet watercolor stroke should populate wide wet region, got {wet_pixel_count}"
    );

    // DryActiveLayer clears wetness to 0 while keeping color pixels, and is undoable.
    ctrl.apply_action(StudioAction::DryActiveLayer, 1440.0, 900.0);
    assert!(
        !ctrl.view_model().active_layer.unwrap().has_wet_media,
        "DryActiveLayer must clear wetness"
    );
    let snap_dry = ctrl.store().snapshot("main").unwrap();
    if let Some(m) = &snap_dry.node(active_id).unwrap().media_tiles {
        for &tid in m.values() {
            let buf = ctrl.store().pool().get(tid).unwrap();
            assert!(buf.as_pixels().iter().all(|px| px[MEDIA_CH_WETNESS] == 0));
        }
    }

    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    assert!(
        ctrl.view_model().active_layer.unwrap().has_wet_media,
        "Undo must restore wetness after DryActiveLayer"
    );

    // Add a second wet layer and test DryAllLayers.
    ctrl.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    let p2 = ctrl.doc_to_screen(128.0, 96.0);
    let p3 = ctrl.doc_to_screen(128.0, 160.0);
    ctrl.begin_pointer(p2[0], p2[1], 1.0, 0.0);
    ctrl.move_pointer(p3[0], p3[1], 1.0, 16.0);
    ctrl.end_pointer();
    assert!(
        ctrl.view_model()
            .layers
            .iter()
            .filter(|l| l.has_wet_media)
            .count()
            >= 2,
        "both wet layers should report has_wet_media"
    );

    ctrl.apply_action(StudioAction::DryAllLayers, 1440.0, 900.0);
    assert!(
        ctrl.view_model().layers.iter().all(|l| !l.has_wet_media),
        "DryAllLayers must clear wetness across all visible raster layers"
    );
}

#[test]
fn m9_02_palette_knife_and_eraser_modify_and_clear_media_tiles() {
    use saier_scene::{MEDIA_CH_HEIGHT, MEDIA_CH_PRESENCE};

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("impasto_oil".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(18.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushBlending(0.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.2, 0.6, 0.3, 1.0]), 1440.0, 900.0);

    let p0 = ctrl.doc_to_screen(128.0, 128.0);
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
    ctrl.end_pointer();

    let active_id = ctrl.view_model().active_layer.unwrap().id;
    let center_height_before = {
        let snap = ctrl.store().snapshot("main").unwrap();
        let tid = snap.node(active_id).unwrap().media_tiles.as_ref().unwrap()
            [&saier_scene::TileCoord { x: 0, y: 0 }];
        let buf = ctrl.store().pool().get(tid).unwrap();
        buf.get_pixel(128, 128)[MEDIA_CH_HEIGHT]
    };
    assert!(center_height_before > 0);

    // Palette knife flattens interior and pushes raised ridges at edges.
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("palette_knife".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(14.0), 1440.0, 900.0);
    let p_knife_a = ctrl.doc_to_screen(120.0, 128.0);
    let p_knife_b = ctrl.doc_to_screen(136.0, 128.0);
    ctrl.begin_pointer(p_knife_a[0], p_knife_a[1], 1.0, 0.0);
    ctrl.move_pointer(p_knife_b[0], p_knife_b[1], 1.0, 16.0);
    ctrl.end_pointer();
    assert!(ctrl.view_model().active_layer.unwrap().has_impasto_media);

    // Eraser must bypass GPU live stroke when layer has media_tiles and clear media_tiles!
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(32.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1440.0, 900.0);
    ctrl.set_gpu_live_stroke_enabled(true);
    assert!(
        !ctrl.can_start_gpu_live_stroke_for_test(true),
        "eraser on layer with media_tiles must not start GPU live stroke"
    );
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
    ctrl.end_pointer();

    let center_after_erase = {
        let snap = ctrl.store().snapshot("main").unwrap();
        snap.node(active_id)
            .unwrap()
            .media_tiles
            .as_ref()
            .and_then(|m| m.get(&saier_scene::TileCoord { x: 0, y: 0 }))
            .and_then(|tid| ctrl.store().pool().get(*tid))
            .map_or(0, |buf| buf.get_pixel(128, 128)[MEDIA_CH_PRESENCE])
    };
    assert_eq!(
        center_after_erase, 0,
        "eraser must clear media_tiles presence at erased center"
    );

    // Single Undo restores erased media_tiles.
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    let restored_presence = {
        let snap = ctrl.store().snapshot("main").unwrap();
        let tid = snap.node(active_id).unwrap().media_tiles.as_ref().unwrap()
            [&saier_scene::TileCoord { x: 0, y: 0 }];
        ctrl.store().pool().get(tid).unwrap().get_pixel(128, 128)[MEDIA_CH_PRESENCE]
    };
    assert!(restored_presence > 0);
}

#[test]
fn m9_02_saierbrush_import_export_and_gpu_live_stroke_guard() {
    use saier_brush::parse_brush_package_json;

    let tmp_dir =
        std::env::temp_dir().join(format!("saier-m9-02-ctrl-media-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let pkg_path = tmp_dir.join("media-brush.saierbrush");
    let export_path = tmp_dir.join("media-brush-export.saierbrush");

    let pkg_json = r#"{
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "m9-media-test",
        "name": "M9 Media Test",
        "presets": [{
            "id": "m9-media-custom",
            "name": "M9 Media Custom",
            "engine": "simple",
            "tipId": "flat_bristle",
            "size": 24.0,
            "opacity": 0.85,
            "spacing": 0.15,
            "hardness": 0.7,
            "blending": 0.0,
            "waterAmount": 0.64,
            "waterDiffusion": 0.52,
            "granulation": 0.41,
            "backrunStrength": 0.33,
            "impastoDepth": 0.77,
            "impastoGloss": 0.59
        }]
    }"#;
    std::fs::write(&pkg_path, pkg_json).unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.set_gpu_live_stroke_enabled(true);
    ctrl.apply_action(StudioAction::SetRadius(24.0), 1440.0, 900.0);
    assert!(ctrl.can_start_gpu_live_stroke_for_test(false));

    ctrl.set_brush_package_path_for_test(pkg_path);
    ctrl.apply_action(StudioAction::ImportBrushPackage, 1440.0, 900.0);

    let vm = ctrl.view_model();
    assert!((vm.brush_water_amount - 0.64).abs() < 1e-4);
    assert!((vm.brush_water_diffusion - 0.52).abs() < 1e-4);
    assert!((vm.brush_granulation - 0.41).abs() < 1e-4);
    assert!((vm.brush_backrun_strength - 0.33).abs() < 1e-4);
    assert!((vm.brush_impasto_depth - 0.77).abs() < 1e-4);
    assert!((vm.brush_impasto_gloss - 0.59).abs() < 1e-4);
    assert!(!ctrl.can_start_gpu_live_stroke_for_test(false));

    let preset = ctrl.current_preset_for_test();
    assert!((preset.water_amount - 0.64).abs() < 1e-4);
    assert!((preset.water_diffusion - 0.52).abs() < 1e-4);
    assert!((preset.granulation - 0.41).abs() < 1e-4);
    assert!((preset.backrun_strength - 0.33).abs() < 1e-4);
    assert!((preset.impasto_depth - 0.77).abs() < 1e-4);
    assert!((preset.impasto_gloss - 0.59).abs() < 1e-4);

    // Paint a stroke so active layer gets media_tiles, then reset to standard Pen -> still bypasses GPU live stroke!
    let p = ctrl.doc_to_screen(128.0, 128.0);
    ctrl.begin_pointer(p[0], p[1], 1.0, 0.0);
    ctrl.end_pointer();

    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 1440.0, 900.0);
    ctrl.set_brush_package_path_for_test(export_path.clone());
    ctrl.apply_action(StudioAction::ExportBrushPackage, 1440.0, 900.0);
    let exported = std::fs::read_to_string(&export_path).unwrap();
    let redecoded = parse_brush_package_json(&exported).unwrap();
    assert!((redecoded.presets[0].water_amount - 0.64).abs() < 1e-4);
    assert!((redecoded.presets[0].water_diffusion - 0.52).abs() < 1e-4);
    assert!((redecoded.presets[0].granulation - 0.41).abs() < 1e-4);
    assert!((redecoded.presets[0].backrun_strength - 0.33).abs() < 1e-4);
    assert!((redecoded.presets[0].impasto_depth - 0.77).abs() < 1e-4);
    assert!((redecoded.presets[0].impasto_gloss - 0.59).abs() < 1e-4);

    ctrl.apply_action(StudioAction::SetBrushWaterAmount(0.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushWaterDiffusion(0.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushGranulation(0.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushBackrunStrength(0.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushImpastoDepth(0.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushImpastoGloss(0.0), 1440.0, 900.0);
    assert!(
        !ctrl.can_start_gpu_live_stroke_for_test(false),
        "layer with committed media_tiles must bypass fixed-blend GPU live stroke even with plain Pen"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m9_02_duplicate_and_clear_layer_preserve_and_prune_media_tiles() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("impasto_oil".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(20.0), 1440.0, 900.0);

    let p0 = ctrl.doc_to_screen(80.0, 128.0);
    let p1 = ctrl.doc_to_screen(176.0, 128.0);
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
    ctrl.move_pointer(p1[0], p1[1], 1.0, 16.0);
    ctrl.end_pointer();

    let orig_layer = ctrl.view_model().active_layer.unwrap().id;
    let orig_item = ctrl
        .view_model()
        .layers
        .iter()
        .find(|l| l.id == orig_layer)
        .cloned()
        .unwrap();
    assert!(orig_item.has_impasto_media);

    // Duplicating a layer must preserve its impasto media_tiles on the new copy.
    ctrl.apply_action(StudioAction::DuplicateLayer(orig_layer), 1440.0, 900.0);
    let dup_layer = ctrl.view_model().active_layer.unwrap().id;
    assert_ne!(dup_layer, orig_layer);
    let dup_item = ctrl
        .view_model()
        .layers
        .iter()
        .find(|l| l.id == dup_layer)
        .cloned()
        .unwrap();
    assert!(
        dup_item.has_impasto_media,
        "duplicated impasto layer must preserve media_tiles"
    );

    // Clearing the duplicated layer must remove both raster and media_tiles, and undo restores both.
    ctrl.apply_action(StudioAction::ClearLayer(dup_layer), 1440.0, 900.0);
    let after_clear = ctrl
        .view_model()
        .layers
        .iter()
        .find(|l| l.id == dup_layer)
        .cloned()
        .unwrap();
    assert!(
        !after_clear.has_impasto_media && !after_clear.has_wet_media,
        "clearing layer must prune media_tiles to prevent ghost impasto relief"
    );

    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    let after_undo = ctrl
        .view_model()
        .layers
        .iter()
        .find(|l| l.id == dup_layer)
        .cloned()
        .unwrap();
    assert!(
        after_undo.has_impasto_media,
        "single undo after ClearLayer must restore media_tiles atomically"
    );
}

#[test]
fn m9_02_merge_down_geometry_free_transform_and_cut_sync_media_tiles() {
    use saier_scene::{MEDIA_CH_GLOSS, MEDIA_CH_HEIGHT};

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("impasto_oil".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(12.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1440.0, 900.0);

    // Paint impasto on bottom layer at (32, 64)
    let p0 = ctrl.doc_to_screen(32.0, 64.0);
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
    ctrl.end_pointer();
    let below_id = ctrl.view_model().active_layer.unwrap().id;

    // Add upper layer and paint opaque flat paint over (32, 64), and impasto at (96, 64)
    ctrl.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    let upper_id = ctrl.view_model().active_layer.unwrap().id;
    let p_upper_impasto = ctrl.doc_to_screen(96.0, 64.0);
    ctrl.begin_pointer(p_upper_impasto[0], p_upper_impasto[1], 1.0, 10.0);
    ctrl.end_pointer();

    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("pen".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(12.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 1440.0, 900.0);
    let p_flat = ctrl.doc_to_screen(32.0, 64.0);
    ctrl.begin_pointer(p_flat[0], p_flat[1], 1.0, 20.0);
    ctrl.end_pointer();

    // Merge upper down onto below: (32, 64) ridge is buried by opaque flat paint, (96, 64) ridge is preserved.
    ctrl.apply_action(StudioAction::MergeLayerDown(upper_id), 1440.0, 900.0);
    let snap = ctrl.store().snapshot("main").unwrap();
    let merged_node = snap.node(below_id).unwrap();
    let media_map = merged_node.media_tiles.as_ref().unwrap();
    let pool = ctrl.store().pool();
    let tile = pool
        .get(media_map[&saier_scene::TileCoord { x: 0, y: 0 }])
        .unwrap();
    assert_eq!(
        tile.get_pixel(32, 64)[MEDIA_CH_HEIGHT],
        0,
        "opaque flat paint on upper layer must cover buried impasto height on merge down"
    );
    assert!(
        tile.get_pixel(96, 64)[MEDIA_CH_HEIGHT] > 0,
        "upper impasto ridge must survive merge down"
    );
    assert!(tile.get_pixel(96, 64)[MEDIA_CH_GLOSS] > 0);

    // Undo merge down restores cleanly
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    let snap_undone = ctrl.store().snapshot("main").unwrap();
    let below_undone = snap_undone.node(below_id).unwrap();
    let tid_undone =
        below_undone.media_tiles.as_ref().unwrap()[&saier_scene::TileCoord { x: 0, y: 0 }];
    assert!(
        ctrl.store()
            .pool()
            .get(tid_undone)
            .unwrap()
            .get_pixel(32, 64)[MEDIA_CH_HEIGHT]
            > 0
    );

    // Redo merge down so (96, 64) is active on below_id
    ctrl.apply_action(StudioAction::Redo, 1440.0, 900.0);

    // FlipCanvasDocumentHorizontal geometry transform must mirror media_tiles from x=96 to x=31
    ctrl.apply_action(StudioAction::FlipCanvasDocumentHorizontal, 1440.0, 900.0);
    let snap_flip = ctrl.store().snapshot("main").unwrap();
    let tid_flip = snap_flip
        .node(below_id)
        .unwrap()
        .media_tiles
        .as_ref()
        .unwrap()[&saier_scene::TileCoord { x: 0, y: 0 }];
    let buf_flip = ctrl.store().pool().get(tid_flip).unwrap();
    assert_eq!(buf_flip.get_pixel(96, 64)[MEDIA_CH_HEIGHT], 0);
    assert!(buf_flip.get_pixel(31, 64)[MEDIA_CH_HEIGHT] > 0);
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);

    // Free transform (select rect around (96, 64) and drag by (-32, 0)) must move media_tiles too
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectRect),
        1440.0,
        900.0,
    );
    let s0 = ctrl.doc_to_screen(80.0, 48.0);
    let s1 = ctrl.doc_to_screen(112.0, 80.0);
    ctrl.begin_pointer(s0[0], s0[1], 1.0, 30.0);
    ctrl.move_pointer(s1[0], s1[1], 1.0, 40.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::BeginFreeTransform, 1440.0, 900.0);
    let ft0 = ctrl.doc_to_screen(96.0, 64.0);
    let ft1 = ctrl.doc_to_screen(64.0, 64.0);
    ctrl.begin_pointer(ft0[0], ft0[1], 1.0, 50.0);
    ctrl.move_pointer(ft1[0], ft1[1], 1.0, 60.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::CommitFreeTransform, 1440.0, 900.0);
    let snap_ft = ctrl.store().snapshot("main").unwrap();
    let tid_ft = snap_ft
        .node(below_id)
        .unwrap()
        .media_tiles
        .as_ref()
        .unwrap()[&saier_scene::TileCoord { x: 0, y: 0 }];
    let buf_ft = ctrl.store().pool().get(tid_ft).unwrap();
    assert_eq!(buf_ft.get_pixel(96, 64)[MEDIA_CH_HEIGHT], 0);
    assert!(buf_ft.get_pixel(64, 64)[MEDIA_CH_HEIGHT] > 0);

    // CutSelection around (64, 64) must clear media_tiles inside selection and undo atomically
    let c0 = ctrl.doc_to_screen(48.0, 48.0);
    let c1 = ctrl.doc_to_screen(80.0, 80.0);
    ctrl.begin_pointer(c0[0], c0[1], 1.0, 70.0);
    ctrl.move_pointer(c1[0], c1[1], 1.0, 80.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::CutSelection, 1440.0, 900.0);
    let snap_cut = ctrl.store().snapshot("main").unwrap();
    let cut_has_h = snap_cut
        .node(below_id)
        .unwrap()
        .media_tiles
        .as_ref()
        .and_then(|m| m.get(&saier_scene::TileCoord { x: 0, y: 0 }))
        .and_then(|tid| ctrl.store().pool().get(*tid))
        .is_some_and(|b| b.get_pixel(64, 64)[MEDIA_CH_HEIGHT] > 0);
    assert!(
        !cut_has_h,
        "cut_selection must erase media_tiles inside selection"
    );

    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    let snap_uncut = ctrl.store().snapshot("main").unwrap();
    let tid_uncut = snap_uncut
        .node(below_id)
        .unwrap()
        .media_tiles
        .as_ref()
        .unwrap()[&saier_scene::TileCoord { x: 0, y: 0 }];
    assert!(
        ctrl.store()
            .pool()
            .get(tid_uncut)
            .unwrap()
            .get_pixel(64, 64)[MEDIA_CH_HEIGHT]
            > 0,
        "undo after cut_selection must restore media_tiles"
    );
}

#[test]
fn m9_02_lock_alpha_prevents_hidden_media_deposits_on_live_and_replay() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    let layer_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::SetLayerLockAlpha(layer_id, true),
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("impasto_oil".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(16.0), 1440.0, 900.0);

    // Paint on a completely transparent alpha-locked layer -> neither color nor media may be deposited!
    let p0 = ctrl.doc_to_screen(64.0, 64.0);
    let p1 = ctrl.doc_to_screen(80.0, 64.0);
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
    ctrl.move_pointer(p1[0], p1[1], 1.0, 16.0);
    ctrl.end_pointer();

    let snap = ctrl.store().snapshot("main").unwrap();
    let node = snap.node(layer_id).unwrap();
    let media_empty = node.media_tiles.as_ref().is_none_or(|m| m.is_empty());
    assert!(
        media_empty,
        "lock_alpha on transparent pixels must not deposit hidden media_tiles"
    );

    // Replay must also produce transparent pixels with no hidden impasto shading!
    let replayed = ctrl.trajectory_strokes_for_test().to_vec();
    let mut rec = saier_timelapse::TrajectoryRecorder::new();
    rec.replace_strokes(replayed);
    let replay_rgba = rec.render_replay_rgba_with_options(
        128,
        128,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );
    assert!(
        replay_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|&px| px == [255, 255, 255, 255]),
        "replaying alpha-locked impasto stroke on empty layer must leave paper untouched"
    );
}

#[test]
fn m9_02_preview_impasto_lighting_does_not_flood_undo_stack_and_reconciles_trajectory() {
    use saier_scene::ImpastoLighting;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("impasto_oil".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(16.0), 1440.0, 900.0);
    let p0 = ctrl.doc_to_screen(48.0, 64.0);
    let p1 = ctrl.doc_to_screen(80.0, 64.0);
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
    ctrl.move_pointer(p1[0], p1[1], 1.0, 16.0);
    ctrl.end_pointer();

    let head_before = ctrl.store().head_commit_id("main").unwrap();
    let base_rgba = ctrl.composite_committed_rgba().unwrap();

    // Dragging PreviewImpastoLighting updates rendered shading and view_model without adding Undo steps.
    ctrl.apply_action(
        StudioAction::PreviewImpastoLighting(ImpastoLighting {
            enabled: true,
            azimuth_deg: 135.0,
            elevation_deg: 35.0,
            strength: 2.0,
            specular: 1.5,
        }),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head_before);
    assert!((ctrl.view_model().impasto_lighting.azimuth_deg - 135.0).abs() < 1e-4);
    let preview_rgba = ctrl.composite_committed_rgba().unwrap();
    assert_ne!(base_rgba, preview_rgba);

    // Committing SetImpastoLighting adds exactly 1 Undo step.
    let final_lighting = ImpastoLighting {
        enabled: true,
        azimuth_deg: 135.0,
        elevation_deg: 35.0,
        strength: 2.0,
        specular: 1.5,
    };
    ctrl.apply_action(
        StudioAction::SetImpastoLighting(final_lighting),
        1440.0,
        900.0,
    );
    let head_after_set = ctrl.store().head_commit_id("main").unwrap();
    assert_ne!(head_after_set, head_before);

    // Duplicate SetImpastoLighting is a no-op (no extra Undo commit).
    ctrl.apply_action(
        StudioAction::SetImpastoLighting(final_lighting),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head_after_set);

    // Undoing SetImpastoLighting removes it from trajectory as well, and Redo restores it.
    let traj_before_undo = ctrl.trajectory_strokes_for_test().len();
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head_before);
    assert_eq!(
        ctrl.trajectory_strokes_for_test().len(),
        traj_before_undo - 1
    );

    ctrl.apply_action(StudioAction::Redo, 1440.0, 900.0);
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head_after_set);
    assert_eq!(ctrl.trajectory_strokes_for_test().len(), traj_before_undo);
}

#[test]
fn m9_02_trajectory_records_palette_knife_and_selection_clip() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectRect),
        1440.0,
        900.0,
    );
    let s0 = ctrl.doc_to_screen(32.0, 32.0);
    let s1 = ctrl.doc_to_screen(80.0, 80.0);
    ctrl.begin_pointer(s0[0], s0[1], 1.0, 0.0);
    ctrl.move_pointer(s1[0], s1[1], 1.0, 8.0);
    ctrl.end_pointer();
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("palette_knife".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(12.0), 1440.0, 900.0);
    let p0 = ctrl.doc_to_screen(40.0, 56.0);
    let p1 = ctrl.doc_to_screen(96.0, 56.0);
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 10.0);
    ctrl.move_pointer(p1[0], p1[1], 1.0, 26.0);
    ctrl.end_pointer();

    let strokes = ctrl.trajectory_strokes_for_test();
    let last = strokes
        .iter()
        .rfind(|s| !s.hover)
        .expect("recorded palette_knife stroke");
    assert_eq!(last.preset_id, "palette_knife");
    assert_eq!(
        last.brush_overrides.as_ref().and_then(|o| o.palette_knife),
        Some(true)
    );
    assert!(
        last.selection_clip.is_some(),
        "selected wet/impasto stroke must record selection_clip for replay"
    );
}

#[test]
fn m9_03_color_dynamics_uses_secondary_color_and_matches_trajectory_replay() {
    let run_stroke = |secondary: [f32; 4]| -> (Vec<u8>, StudioController) {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            1440.0,
            900.0,
        );
        ctrl.apply_action(
            StudioAction::SelectBuiltinBrushPreset("foliage_dynamics".to_owned()),
            1440.0,
            900.0,
        );
        ctrl.apply_action(StudioAction::SetRadius(8.0), 1440.0, 900.0);
        ctrl.apply_action(StudioAction::SetStabilizerLevel(0), 1440.0, 900.0);
        ctrl.apply_action(
            StudioAction::SetColor([0.05, 0.55, 0.15, 1.0]),
            1440.0,
            900.0,
        );
        ctrl.apply_action(StudioAction::SetSecondaryColor(secondary), 1440.0, 900.0);

        let points = [
            (20.0_f32, 64.0_f32, 0.25_f32, 0.0_f64),
            (48.0, 56.0, 0.55, 12.0),
            (76.0, 72.0, 0.85, 24.0),
            (108.0, 64.0, 1.0, 36.0),
        ];
        let s0 = ctrl.doc_to_screen(points[0].0, points[0].1);
        ctrl.begin_pointer(s0[0], s0[1], points[0].2, points[0].3);
        for &(dx, dy, p, t) in &points[1..] {
            let s = ctrl.doc_to_screen(dx, dy);
            ctrl.move_pointer(s[0], s[1], p, t);
        }
        ctrl.end_pointer();
        let rgba = ctrl.composite_committed_rgba().unwrap();
        (rgba, ctrl)
    };

    let (rgba_warm_bg, mut ctrl) = run_stroke([0.96, 0.20, 0.10, 1.0]);
    let live_warm_cache = ctrl.sync_committed_cache_full().unwrap().to_vec();
    let (rgba_cool_bg, _) = run_stroke([0.10, 0.25, 0.96, 1.0]);

    // 1. Changing secondary_color visibly shifts the rendered foliage stroke.
    let diff_count = rgba_warm_bg
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rgba_cool_bg.as_chunks::<4>().0.iter())
        .filter(|(a, b)| {
            a[0].abs_diff(b[0]) > 4 || a[1].abs_diff(b[1]) > 4 || a[2].abs_diff(b[2]) > 4
        })
        .count();
    assert!(
        diff_count > 16,
        "expected secondary_color to influence foliage_dynamics stroke (diff_count={diff_count})"
    );

    // 2. Trajectory records M9-03 color dynamics + secondary_color_srgb and replays deterministically.
    let strokes = ctrl.trajectory_strokes_for_test();
    let last = strokes
        .iter()
        .rfind(|s| !s.hover)
        .expect("recorded foliage_dynamics stroke");
    assert_eq!(last.preset_id, "foliage_dynamics");
    assert_eq!(
        last.brush_overrides
            .as_ref()
            .and_then(|o| o.secondary_color_srgb),
        Some([245, 51, 26, 255])
    );

    ctrl.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetReplaySource(ReplaySource::StrokeTrajectory),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetReplayProgress(1.0), 1440.0, 900.0);
    let replay_rgba_a = ctrl.composite_committed_rgba().unwrap();
    ctrl.apply_action(StudioAction::SetReplayProgress(0.5), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetReplayProgress(1.0), 1440.0, 900.0);
    let replay_rgba_b = ctrl.composite_committed_rgba().unwrap();
    assert_eq!(
        replay_rgba_a, replay_rgba_b,
        "trajectory replay of foliage_dynamics must be deterministic"
    );
    let live_stroke_px = |px: &[u8]| px[0] < 245 || px[1] < 245 || px[2] < 245;
    let mut inter = 0usize;
    let mut union = 0usize;
    let mut sum_abs_diff = 0u64;
    for (a, b) in live_warm_cache
        .as_chunks::<4>()
        .0
        .iter()
        .zip(replay_rgba_a.as_chunks::<4>().0.iter())
    {
        let la = live_stroke_px(a);
        let rb = live_stroke_px(b);
        if la && rb {
            inter += 1;
            sum_abs_diff += u64::from(a[0].abs_diff(b[0]))
                + u64::from(a[1].abs_diff(b[1]))
                + u64::from(a[2].abs_diff(b[2]));
        }
        if la || rb {
            union += 1;
        }
    }
    let iou = (inter as f32) / (union.max(1) as f32);
    let mean_ch_diff = (sum_abs_diff as f32) / ((inter.max(1) * 3) as f32);
    assert!(
        iou > 0.90 && mean_ch_diff < 18.0,
        "live committed foliage_dynamics canvas must match trajectory replay (iou={iou:.3}, mean_ch_diff={mean_ch_diff:.2})"
    );
    let non_paper_pixels = replay_rgba_a
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] < 245 || px[1] < 245 || px[2] < 245)
        .count();
    assert!(
        non_paper_pixels > 32,
        "expected non-empty foliage_dynamics trajectory replay (non_paper_pixels={non_paper_pixels})"
    );
}

#[test]
fn m9_03_dual_brush_cpu_gpu_and_saierbrush_package_roundtrip() {
    use saier_brush::{parse_brush_package_json, CustomBrushTip, DualBrushBlendMode};
    use saier_gpu::{GpuConfig, GpuEngine, GpuError};
    use std::sync::Arc;

    // 1. CPU Dual Brush cutout: dual_chalk (strength=0.78) vs strength=0.0 produce distinct output.
    let paint_dual_cpu = |radius: f32, strength: f32| -> Vec<u8> {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            1440.0,
            900.0,
        );
        ctrl.apply_action(
            StudioAction::SelectBuiltinBrushPreset("dual_chalk".to_owned()),
            1440.0,
            900.0,
        );
        ctrl.apply_action(StudioAction::SetRadius(radius), 1440.0, 900.0);
        ctrl.apply_action(
            StudioAction::SetBrushDualTipStrength(strength),
            1440.0,
            900.0,
        );
        ctrl.apply_action(
            StudioAction::SetColor([0.12, 0.14, 0.20, 1.0]),
            1440.0,
            900.0,
        );
        let p0 = ctrl.doc_to_screen(24.0, 64.0);
        let p1 = ctrl.doc_to_screen(104.0, 64.0);
        ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
        ctrl.move_pointer(p1[0], p1[1], 1.0, 16.0);
        ctrl.end_pointer();
        ctrl.composite_committed_rgba().unwrap()
    };

    let cpu_with_dual = paint_dual_cpu(16.0, 0.78);
    let cpu_no_dual = paint_dual_cpu(16.0, 0.0);
    let cpu_diff = cpu_with_dual
        .as_chunks::<4>()
        .0
        .iter()
        .zip(cpu_no_dual.as_chunks::<4>().0.iter())
        .filter(|(a, b)| {
            a[0].abs_diff(b[0]) > 4 || a[1].abs_diff(b[1]) > 4 || a[2].abs_diff(b[2]) > 4
        })
        .count();
    assert!(
        cpu_diff > 16,
        "expected dual_chalk secondary tip cutout to alter CPU stroke (cpu_diff={cpu_diff})"
    );

    // 2. GPU live stroke & batch compute paths match CPU dual-brush cutout at exact same radius & stroke.
    let cpu_with_dual_24 = paint_dual_cpu(24.0, 0.78);
    let cpu_no_dual_24 = paint_dual_cpu(24.0, 0.0);
    if let Ok(engine) = GpuEngine::new_headless(GpuConfig::default()).map(Arc::new) {
        let mut gpu_ctrl = StudioController::new();
        gpu_ctrl.set_gpu_engine(Arc::clone(&engine));
        gpu_ctrl.set_gpu_live_stroke_enabled(true);
        gpu_ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            1440.0,
            900.0,
        );
        gpu_ctrl.apply_action(
            StudioAction::SelectBuiltinBrushPreset("dual_chalk".to_owned()),
            1440.0,
            900.0,
        );
        gpu_ctrl.apply_action(StudioAction::SetRadius(24.0), 1440.0, 900.0);
        gpu_ctrl.apply_action(
            StudioAction::SetColor([0.12, 0.14, 0.20, 1.0]),
            1440.0,
            900.0,
        );
        let p0 = gpu_ctrl.doc_to_screen(24.0, 64.0);
        let p1 = gpu_ctrl.doc_to_screen(104.0, 64.0);
        assert!(gpu_ctrl.has_gpu_engine_for_test());
        assert!(gpu_ctrl.can_start_gpu_live_stroke_for_test(false));
        gpu_ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
        assert!(gpu_ctrl.resolve_dual_tip().is_some());
        gpu_ctrl.move_pointer(p1[0], p1[1], 1.0, 16.0);
        gpu_ctrl.end_pointer();
        let gpu_rgba = gpu_ctrl.composite_committed_rgba().unwrap();
        assert_ne!(gpu_rgba, cpu_no_dual_24);
        let max_ch_diff = gpu_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(cpu_with_dual_24.as_chunks::<4>().0.iter())
            .map(|(a, b)| {
                a[0].abs_diff(b[0])
                    .max(a[1].abs_diff(b[1]))
                    .max(a[2].abs_diff(b[2]))
                    .max(a[3].abs_diff(b[3]))
            })
            .max()
            .unwrap_or(0);
        assert!(
            max_ch_diff <= 2,
            "expected CPU vs GPU dual-brush parity within <=2/255 at radius 24, got max_ch_diff={max_ch_diff}"
        );
    } else if let Err(err) = GpuEngine::new_headless(GpuConfig::default()) {
        assert!(
            matches!(err, GpuError::NoAdapter),
            "unexpected GPU error: {err}"
        );
    }

    // 3. `.saierbrush` export/import roundtrip preserves all 12 M9-03 fields & custom secondary tip.
    let tmp_dir = std::env::temp_dir().join(format!("saier_m9_03_pkg_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let pkg_path = tmp_dir.join("m9_03_custom_dual.saierbrush");

    let custom_dual = CustomBrushTip::new(
        "custom_dual_grid".to_owned(),
        "Custom Dual Grid".to_owned(),
        16,
        16,
        (0..256)
            .map(|i| {
                if ((i % 16) + (i / 16)) % 2 == 0 {
                    220
                } else {
                    40
                }
            })
            .collect(),
    )
    .unwrap();

    let mut ctrl = StudioController::new();
    ctrl.register_custom_tip_for_test(custom_dual.clone());
    ctrl.apply_action(StudioAction::SetBrushHueJitter(0.21), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushSaturationJitter(0.32), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushLightnessJitter(0.43), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushFgBgJitter(0.54), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetBrushColorPressureShift(-0.35),
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetBrushColorVelocityShift(0.65),
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetBrushDualTipId(Some("custom_dual_grid".to_owned())),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetBrushDualTipScale(1.75), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushDualTipScatter(0.85), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushDualTipRotation(0.5), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetBrushDualTipStrength(0.77), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetBrushDualTipBlend(DualBrushBlendMode::Overlay),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 1440.0, 900.0);
    ctrl.set_brush_package_path_for_test(pkg_path.clone());
    ctrl.apply_action(StudioAction::ExportBrushPackage, 1440.0, 900.0);

    let json = std::fs::read_to_string(&pkg_path).unwrap();
    let decoded = parse_brush_package_json(&json).unwrap();
    assert!(
        decoded.tips.iter().any(|t| t.id == "custom_dual_grid"),
        "exported .saierbrush must embed custom secondary tip bitmap"
    );

    let mut ctrl2 = StudioController::new();
    ctrl2.set_brush_package_path_for_test(pkg_path);
    ctrl2.apply_action(StudioAction::ImportBrushPackage, 1440.0, 900.0);
    let vm = ctrl2.view_model();
    assert!((vm.brush_hue_jitter - 0.21).abs() < 1e-4);
    assert!((vm.brush_saturation_jitter - 0.32).abs() < 1e-4);
    assert!((vm.brush_lightness_jitter - 0.43).abs() < 1e-4);
    assert!((vm.brush_fg_bg_jitter - 0.54).abs() < 1e-4);
    assert!((vm.brush_color_pressure_shift - (-0.35)).abs() < 1e-4);
    assert!((vm.brush_color_velocity_shift - 0.65).abs() < 1e-4);
    assert_eq!(vm.brush_dual_tip_id.as_deref(), Some("custom_dual_grid"));
    assert!((vm.brush_dual_tip_scale - 1.75).abs() < 1e-4);
    assert!((vm.brush_dual_tip_scatter - 0.85).abs() < 1e-4);
    assert!((vm.brush_dual_tip_rotation - 0.5).abs() < 1e-4);
    assert!((vm.brush_dual_tip_strength - 0.77).abs() < 1e-4);
    assert_eq!(vm.brush_dual_tip_blend, DualBrushBlendMode::Overlay);
    assert_eq!(
        ctrl2.resolve_dual_tip().map(|t| t.alpha),
        Some(custom_dual.alpha.clone())
    );

    // 4. Persisted/synced brush library reloads custom secondary tip bitmap on a fresh controller.
    let sync_dir = tmp_dir.join("sync_lib");
    let _ = std::fs::create_dir_all(&sync_dir);
    ctrl2.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir.clone())),
        1440.0,
        900.0,
    );
    ctrl2.apply_action(StudioAction::SaveCustomBrushPreset, 1440.0, 900.0);
    let mut ctrl3 = StudioController::new();
    ctrl3.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir)),
        1440.0,
        900.0,
    );
    let saved_id = ctrl3
        .view_model()
        .custom_presets
        .last()
        .expect("reloaded custom preset")
        .id
        .clone();
    ctrl3.apply_action(
        StudioAction::SelectCustomBrushPreset(saved_id),
        1440.0,
        900.0,
    );
    assert_eq!(
        ctrl3.resolve_dual_tip().map(|t| t.alpha),
        Some(custom_dual.alpha),
        "fresh controller must reload persisted custom secondary tip bitmap from brush library"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m9_03_dual_tip_disablement_transition_preservation_and_media_cutout() {
    use saier_brush::{export_single_preset_package_with_tips, BrushPreset, CustomBrushTip};

    // 1. `dual_chalk` with dual tip set to `None` records `dual_tip_disabled: Some(true)` and replays without cutout.
    let run_dual_chalk_replay =
        |disable_tip: bool, strength: Option<f32>| -> (Vec<u8>, StudioController) {
            let mut ctrl = StudioController::new();
            ctrl.apply_action(
                StudioAction::NewCanvas {
                    width: 128,
                    height: 128,
                },
                1440.0,
                900.0,
            );
            ctrl.apply_action(
                StudioAction::SelectBuiltinBrushPreset("dual_chalk".to_owned()),
                1440.0,
                900.0,
            );
            ctrl.apply_action(StudioAction::SetRadius(16.0), 1440.0, 900.0);
            ctrl.apply_action(StudioAction::SetStabilizerLevel(0), 1440.0, 900.0);
            if disable_tip {
                ctrl.apply_action(StudioAction::SetBrushDualTipId(None), 1440.0, 900.0);
            }
            if let Some(s) = strength {
                ctrl.apply_action(StudioAction::SetBrushDualTipStrength(s), 1440.0, 900.0);
            }
            let p0 = ctrl.doc_to_screen(24.0, 64.0);
            let p1 = ctrl.doc_to_screen(104.0, 64.0);
            ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
            ctrl.move_pointer(p1[0], p1[1], 1.0, 16.0);
            ctrl.end_pointer();
            ctrl.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
            ctrl.apply_action(
                StudioAction::SetReplaySource(ReplaySource::StrokeTrajectory),
                1440.0,
                900.0,
            );
            ctrl.apply_action(StudioAction::SetReplayProgress(1.0), 1440.0, 900.0);
            (ctrl.composite_committed_rgba().unwrap(), ctrl)
        };

    let (replay_no_dual, ctrl) = run_dual_chalk_replay(true, None);
    let (replay_strength_zero, _) = run_dual_chalk_replay(false, Some(0.0));
    let (replay_with_cutout, _) = run_dual_chalk_replay(false, None);

    let strokes = ctrl.trajectory_strokes_for_test();
    let last = strokes.iter().rfind(|s| !s.hover).expect("recorded stroke");
    assert_eq!(
        last.brush_overrides
            .as_ref()
            .and_then(|o| o.dual_tip_disabled),
        Some(true)
    );
    assert_eq!(
        last.brush_overrides
            .as_ref()
            .and_then(|o| o.dual_tip_id.as_ref()),
        None
    );

    assert_eq!(
        replay_no_dual, replay_strength_zero,
        "dual_chalk with dual_tip_id=None must replay identically to dual_tip_strength=0.0 (no cutout)"
    );
    assert_ne!(
        replay_no_dual, replay_with_cutout,
        "dual_chalk with dual_tip_id=None must not apply default charcoal cutout on replay"
    );

    // 2. Importing `.saierbrush` after `foliage_dynamics` clears `active_builtin_preset_id` and preserves
    //    the imported preset's spacing & seed; switching tools away and back preserves `foliage_dynamics`.
    let tmp_dir =
        std::env::temp_dir().join(format!("saier_m9_03_transition_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let pkg_path = tmp_dir.join("imported_custom_spacing_seed.saierbrush");
    let mut imported_preset = BrushPreset::default_pen(12.0);
    imported_preset.id = "custom_spacing_seed".to_owned();
    imported_preset.name = "Custom Spacing Seed".to_owned();
    imported_preset.spacing = 0.67;
    imported_preset.seed = 0xDEAD_BEEF_CAFE_BABE;
    let pkg_json = export_single_preset_package_with_tips(&imported_preset, None, None).unwrap();
    std::fs::write(&pkg_path, pkg_json).unwrap();

    let mut tctrl = StudioController::new();
    tctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("foliage_dynamics".to_owned()),
        1440.0,
        900.0,
    );
    let foliage_base = BrushPreset::from_id("foliage_dynamics", 12.0);
    tctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 1440.0, 900.0);
    tctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    let restored = tctrl.current_preset_for_test();
    assert_eq!(restored.id, "foliage_dynamics");
    assert!((restored.spacing - foliage_base.spacing).abs() < 1e-5);
    assert_eq!(restored.seed, foliage_base.seed);

    tctrl.set_brush_package_path_for_test(pkg_path);
    tctrl.apply_action(StudioAction::ImportBrushPackage, 1440.0, 900.0);
    let after_import = tctrl.current_preset_for_test();
    assert_ne!(after_import.id, "foliage_dynamics");
    assert!((after_import.spacing - 0.67).abs() < 1e-5);
    assert_eq!(after_import.seed, 0xDEAD_BEEF_CAFE_BABE);
    let _ = std::fs::remove_dir_all(&tmp_dir);

    // 3. Dual-brush stroke with active impasto punches matching holes in BOTH color tiles and media_tiles.
    let checker_dual = CustomBrushTip::new(
        "checker_media_hole".to_owned(),
        "Checker Media Hole".to_owned(),
        16,
        16,
        (0..256)
            .map(|i| {
                let x = i % 16;
                let y = i / 16;
                if x < 8 && y < 8 {
                    0
                } else {
                    255
                }
            })
            .collect(),
    )
    .unwrap();
    let paint_impasto_dual = |dual_strength: f32| -> (Vec<u8>, Vec<[u16; 4]>) {
        let mut mctrl = StudioController::new();
        mctrl.register_custom_tip_for_test(checker_dual.clone());
        mctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            1440.0,
            900.0,
        );
        mctrl.apply_action(
            StudioAction::SelectBuiltinBrushPreset("impasto_oil".to_owned()),
            1440.0,
            900.0,
        );
        mctrl.apply_action(StudioAction::SetRadius(16.0), 1440.0, 900.0);
        mctrl.apply_action(
            StudioAction::SetBrushDualTipId(Some("checker_media_hole".to_owned())),
            1440.0,
            900.0,
        );
        mctrl.apply_action(
            StudioAction::SetBrushDualTipStrength(dual_strength),
            1440.0,
            900.0,
        );
        let pt = mctrl.doc_to_screen(64.0, 64.0);
        mctrl.begin_pointer(pt[0], pt[1], 1.0, 0.0);
        mctrl.end_pointer();
        let rgba = mctrl.composite_committed_rgba().unwrap();
        let snap = mctrl.store().snapshot("main").unwrap();
        let active_id = mctrl.view_model().active_layer.unwrap().id;
        let media_map = snap
            .node(active_id)
            .unwrap()
            .media_tiles
            .as_ref()
            .expect("impasto media_tiles");
        let tid = media_map[&saier_scene::TileCoord { x: 0, y: 0 }];
        let tile = mctrl.store().pool().get(tid).unwrap();
        let mut media_pixels = Vec::with_capacity(64 * 64);
        for py in 0..64u32 {
            for px in 0..64u32 {
                media_pixels.push(tile.get_pixel(px, py));
            }
        }
        (rgba, media_pixels)
    };
    let (rgba_solid, media_solid) = paint_impasto_dual(0.0);
    let (rgba_hole, media_hole) = paint_impasto_dual(1.0);
    assert_ne!(
        rgba_solid, rgba_hole,
        "dual brush must alter color tiles on impasto stroke"
    );
    let media_diff_count = media_solid
        .iter()
        .zip(media_hole.iter())
        .filter(|(a, b)| a[0].abs_diff(b[0]) > 256 || a[3].abs_diff(b[3]) > 256)
        .count();
    assert!(
        media_diff_count > 16,
        "dual brush must punch matching holes in media_tiles (media_diff_count={media_diff_count})"
    );
}

#[test]
fn m9_03_mid_stroke_dual_tip_picker_change_and_cpu_wet_foliage_preset_id() {
    // 1. Mid-stroke SetBrushDualTipId(None) must NOT disable the active stroke's dual tip or
    //    corrupt its recorded `dual_tip_disabled` flag.
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("dual_chalk".to_owned()),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(16.0), 1440.0, 900.0);
    let p0 = ctrl.doc_to_screen(24.0, 64.0);
    let p1 = ctrl.doc_to_screen(96.0, 64.0);
    ctrl.begin_pointer(p0[0], p0[1], 1.0, 0.0);
    ctrl.apply_action(StudioAction::SetBrushDualTipId(None), 1440.0, 900.0);
    ctrl.move_pointer(p1[0], p1[1], 1.0, 16.0);
    ctrl.end_pointer();

    let strokes = ctrl.trajectory_strokes_for_test();
    assert_eq!(strokes.len(), 1);
    let ov = strokes[0].brush_overrides.as_ref();
    assert_ne!(
        ov.and_then(|o| o.dual_tip_disabled),
        Some(true),
        "mid-stroke SetBrushDualTipId(None) must not mark active stroke as dual_tip_disabled"
    );

    // 2. CPU wet recording on `foliage_dynamics` (with blending enabled) must preserve `"foliage_dynamics"`.
    let mut wctrl = StudioController::new();
    wctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    wctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("foliage_dynamics".to_owned()),
        1440.0,
        900.0,
    );
    wctrl.apply_action(StudioAction::SetBrushBlending(0.45), 1440.0, 900.0);
    let wp0 = wctrl.doc_to_screen(32.0, 64.0);
    let wp1 = wctrl.doc_to_screen(88.0, 64.0);
    wctrl.begin_pointer(wp0[0], wp0[1], 1.0, 0.0);
    wctrl.move_pointer(wp1[0], wp1[1], 1.0, 16.0);
    wctrl.end_pointer();

    let wstrokes = wctrl.trajectory_strokes_for_test();
    assert_eq!(wstrokes.len(), 1);
    assert_eq!(
        wstrokes[0].preset_id, "foliage_dynamics",
        "CPU wet recording on foliage_dynamics must preserve preset_id"
    );
}

#[test]
fn workspace_layout_legacy_json_floating_panels_and_custom_workspaces() {
    use saier_studio::prefs::{
        DockSide, FloatingPanelRect, StudioPanelId, StudioPreferences, WorkspaceLayout,
        WorkspacePreset,
    };

    // 1. Legacy WorkspaceLayout JSON without floating/hidden/metrics/floating_rects deserializes cleanly.
    let legacy_json = r#"{
        "preset": "CspDualLeft",
        "tool_strip_side": "Left",
        "color_side": "Left",
        "brush_side": "Left",
        "navigator_side": "Right",
        "layers_side": "Left",
        "color_collapsed": true,
        "brush_collapsed": false,
        "navigator_collapsed": false,
        "layers_collapsed": false,
        "split_view": "Off",
        "split_grayscale": false
    }"#;
    let legacy: WorkspaceLayout = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(legacy.preset, WorkspacePreset::CspDualLeft);
    assert!(legacy.color_collapsed);
    assert!(!legacy.is_floating(StudioPanelId::ColorWheel));
    assert!(!legacy.is_hidden(StudioPanelId::Layers));
    assert!((legacy.left_dock_width - 256.0).abs() < 1e-3);
    assert!((legacy.right_dock_width - 276.0).abs() < 1e-3);
    assert!((legacy.left_split_ratio - 0.42).abs() < 1e-3);
    assert!((legacy.right_split_ratio - 0.28).abs() < 1e-3);
    assert!(legacy.floating_rects.is_empty());

    // 2. Controller floating / hiding / docking & auto-showing target dock side.
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::SetDockVisibility {
            left: Some(false),
            right: Some(false),
        },
        1440.0,
        900.0,
    );
    assert!(!ctrl.view_model().show_left_dock);
    assert!(!ctrl.view_model().show_right_dock);

    // Float ColorWheel -> hidden/collapsed cleared, appears in floating_panels().
    ctrl.apply_action(
        StudioAction::TogglePanelCollapsed(StudioPanelId::ColorWheel),
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetPanelFloating {
            panel: StudioPanelId::ColorWheel,
            floating: true,
        },
        1440.0,
        900.0,
    );
    let vm = ctrl.view_model();
    assert!(vm.workspace_layout.is_floating(StudioPanelId::ColorWheel));
    assert!(!vm.workspace_layout.is_collapsed(StudioPanelId::ColorWheel));
    assert_eq!(
        vm.workspace_layout.floating_panels(),
        vec![StudioPanelId::ColorWheel]
    );
    assert!(!vm
        .workspace_layout
        .panels_for_side(DockSide::Left)
        .contains(&StudioPanelId::ColorWheel));

    // SetFloatingPanelRect stores rect.
    let rect = FloatingPanelRect {
        x: 120.0,
        y: 90.0,
        width: 260.0,
        height: 300.0,
    };
    ctrl.apply_action(
        StudioAction::SetFloatingPanelRect {
            panel: StudioPanelId::ColorWheel,
            rect,
        },
        1440.0,
        900.0,
    );
    assert_eq!(
        ctrl.view_model()
            .workspace_layout
            .floating_rect(StudioPanelId::ColorWheel),
        Some(rect)
    );

    // Hide floating panel -> removed from floating_panels().
    ctrl.apply_action(
        StudioAction::SetPanelHidden {
            panel: StudioPanelId::ColorWheel,
            hidden: true,
        },
        1440.0,
        900.0,
    );
    assert!(ctrl
        .view_model()
        .workspace_layout
        .floating_panels()
        .is_empty());

    // DockPanelToSide -> unfloats, unhides, moves to Right, and auto-shows right dock.
    ctrl.apply_action(
        StudioAction::DockPanelToSide {
            panel: StudioPanelId::ColorWheel,
            side: DockSide::Right,
        },
        1440.0,
        900.0,
    );
    let vm2 = ctrl.view_model();
    assert!(vm2.show_right_dock);
    assert!(!vm2.workspace_layout.is_floating(StudioPanelId::ColorWheel));
    assert!(!vm2.workspace_layout.is_hidden(StudioPanelId::ColorWheel));
    assert_eq!(
        vm2.workspace_layout.panel_side(StudioPanelId::ColorWheel),
        DockSide::Right
    );

    // 3. Dock metrics clamping + Custom workspace save / apply / delete + Reset.
    ctrl.apply_action(
        StudioAction::SetDockMetrics {
            left_width: Some(999.0),
            right_width: Some(100.0),
            left_split_ratio: Some(0.05),
            right_split_ratio: Some(0.95),
        },
        1440.0,
        900.0,
    );
    let vm3 = ctrl.view_model();
    assert!((vm3.workspace_layout.left_dock_width - 360.0).abs() < 1e-3);
    assert!((vm3.workspace_layout.right_dock_width - 240.0).abs() < 1e-3);
    assert!((vm3.workspace_layout.left_split_ratio - 0.18).abs() < 1e-3);
    assert!((vm3.workspace_layout.right_split_ratio - 0.78).abs() < 1e-3);

    ctrl.apply_action(
        StudioAction::SaveCustomWorkspace("  Coloring  ".to_owned()),
        1440.0,
        900.0,
    );
    let vm4 = ctrl.view_model();
    assert_eq!(vm4.custom_workspaces, vec!["Coloring".to_owned()]);
    assert_eq!(vm4.active_custom_workspace.as_deref(), Some("Coloring"));

    // Reset layout clears active_custom_workspace & restores defaults.
    ctrl.apply_action(StudioAction::ResetWorkspaceLayout, 1440.0, 900.0);
    let vm5 = ctrl.view_model();
    assert_eq!(vm5.active_custom_workspace, None);
    assert!(vm5.show_left_dock);
    assert!(vm5.show_right_dock);
    assert!((vm5.workspace_layout.left_dock_width - 256.0).abs() < 1e-3);

    // Apply custom workspace restores saved layout & dock visibility.
    ctrl.apply_action(
        StudioAction::ApplyCustomWorkspace("Coloring".to_owned()),
        1440.0,
        900.0,
    );
    let vm6 = ctrl.view_model();
    assert_eq!(vm6.active_custom_workspace.as_deref(), Some("Coloring"));
    assert!(!vm6.show_left_dock);
    assert!((vm6.workspace_layout.left_dock_width - 360.0).abs() < 1e-3);

    // Delete custom workspace removes it and clears active_custom_workspace.
    ctrl.apply_action(
        StudioAction::DeleteCustomWorkspace("Coloring".to_owned()),
        1440.0,
        900.0,
    );
    let vm7 = ctrl.view_model();
    assert!(vm7.custom_workspaces.is_empty());
    assert_eq!(vm7.active_custom_workspace, None);

    // Verify StudioPreferences JSON roundtrip with custom_workspaces.
    let prefs = StudioPreferences {
        workspace_layout: vm6.workspace_layout,
        ..Default::default()
    };
    let serialized = serde_json::to_string(&prefs).unwrap();
    let deserialized: StudioPreferences = serde_json::from_str(&serialized).unwrap();
    assert_eq!(deserialized.workspace_layout, prefs.workspace_layout);
}

#[test]
fn ai_cleanup_disabled_by_default_and_refuses_when_disabled() {
    use saier_studio::ai_cleanup::{MockCleanupMode, MockCleanupProvider};
    use std::sync::Arc;

    let mut ctrl = StudioController::new();
    let vm0 = ctrl.view_model();
    assert!(!vm0.ai_assist.enabled);
    assert!(!vm0.ai_cleanup_running);

    ctrl.apply_action(
        StudioAction::StartAiLineartCleanup {
            prompt: "clean".to_owned(),
            style: None,
            provider: None,
        },
        1440.0,
        900.0,
    );
    let vm1 = ctrl.view_model();
    assert!(!vm1.ai_cleanup_running);
    assert!(vm1.ai_cleanup_error.is_some());
    assert!(vm1.active_proposal_id.is_none());

    ctrl.start_ai_cleanup_with_provider(
        Arc::new(MockCleanupProvider {
            mode: MockCleanupMode::RasterWithShift(0, 0),
        }),
        "clean".to_owned(),
        None,
    );
    assert!(!ctrl.ai_cleanup_running());
    assert!(ctrl.view_model().active_proposal_id.is_none());
}

fn draw_test_sketch_stroke(ctrl: &mut StudioController) {
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(4.0), 1440.0, 900.0);
    ctrl.begin_pointer(620.0, 400.0, 0.8, 0.0);
    ctrl.move_pointer(720.0, 450.0, 0.9, 16.0);
    ctrl.move_pointer(820.0, 500.0, 0.85, 32.0);
    ctrl.end_pointer();
}

fn wait_for_ai_cleanup_completion(ctrl: &mut StudioController) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        ctrl.poll_background_jobs();
        if !ctrl.ai_cleanup_running() && ctrl.view_model().active_proposal_id.is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("timed out waiting for mock AI cleanup proposal");
}

#[test]
fn ai_cleanup_raster_flow_red_blue_nudge_luma_accept_and_undo() {
    use saier_studio::ai_cleanup::{MockCleanupMode, MockCleanupProvider, ProposalCompareMode};
    use std::sync::Arc;

    let mut ctrl = StudioController::new();
    draw_test_sketch_stroke(&mut ctrl);
    let layers_before = ctrl.view_model().layers.len();

    ctrl.apply_action(StudioAction::SetAiAssistEnabled(true), 1440.0, 900.0);
    ctrl.start_ai_cleanup_with_provider(
        Arc::new(MockCleanupProvider {
            mode: MockCleanupMode::RasterWithShift(3, -2),
        }),
        "clean anime lineart".to_owned(),
        None,
    );
    wait_for_ai_cleanup_completion(&mut ctrl);

    let vm1 = ctrl.view_model();
    assert!(vm1.active_proposal_id.is_some());
    assert!(vm1.proposal_is_ai_cleanup);
    assert!(!vm1.proposal_is_vector);
    assert_eq!(vm1.proposal_compare_mode, ProposalCompareMode::RedBlue);
    assert!(!vm1.proposal_split_mode);
    assert_eq!(
        ctrl.present_uniforms(1440.0, 900.0).show_proposal,
        saier_gpu::PROPOSAL_MODE_RED_BLUE
    );

    // Red/Blue mode isolates ONLY the AI proposal layer (corner pixels must be transparent).
    let isolated = ctrl.composite_proposal_rgba().expect("proposal rgba");
    assert_eq!(&isolated[0..4], &[0, 0, 0, 0]);
    assert!(isolated.as_chunks::<4>().0.iter().any(|px| px[3] > 0));

    // Alignment nudge & reset work without re-calling AI.
    ctrl.apply_action(
        StudioAction::ProposalNudgeOffset { dx: 2, dy: -1 },
        1440.0,
        900.0,
    );
    let vm2 = ctrl.view_model();
    assert_eq!(vm2.proposal_nudge_x, 2);
    assert_eq!(vm2.proposal_nudge_y, -1);

    ctrl.apply_action(StudioAction::ProposalResetOffset, 1440.0, 900.0);
    let vm3 = ctrl.view_model();
    assert_eq!(vm3.proposal_nudge_x, 0);
    assert_eq!(vm3.proposal_nudge_y, 0);

    // Force luma-to-alpha toggle.
    ctrl.apply_action(StudioAction::ProposalSetForceLumaAlpha(true), 1440.0, 900.0);
    assert!(ctrl.view_model().proposal_force_luma_alpha);

    // Accept commits 1 new layer in 1 Undo step.
    ctrl.apply_action(StudioAction::ProposalAccept, 1440.0, 900.0);
    let vm4 = ctrl.view_model();
    assert!(vm4.active_proposal_id.is_none());
    assert_eq!(vm4.layers.len(), layers_before + 1);
    assert_eq!(
        ctrl.present_uniforms(1440.0, 900.0).show_proposal,
        saier_gpu::PROPOSAL_MODE_OFF
    );

    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers.len(), layers_before);
}

#[test]
fn ai_cleanup_raster_vectorize_with_current_brush_and_inking_animation() {
    use saier_studio::ai_cleanup::{MockCleanupMode, MockCleanupProvider};
    use std::sync::Arc;

    let mut ctrl = StudioController::new();
    draw_test_sketch_stroke(&mut ctrl);
    let layers_before = ctrl.view_model().layers.len();

    ctrl.apply_action(StudioAction::SetAiAssistEnabled(true), 1440.0, 900.0);
    ctrl.start_ai_cleanup_with_provider(
        Arc::new(MockCleanupProvider {
            mode: MockCleanupMode::RasterWithShift(0, 0),
        }),
        "clean".to_owned(),
        None,
    );
    wait_for_ai_cleanup_completion(&mut ctrl);

    let tip_alpha = vec![255, 0, 0, 255];
    ctrl.register_custom_tip_for_test(
        saier_brush::CustomBrushTip::new("reink-tip", "Re-ink tip", 2, 2, tip_alpha.clone())
            .unwrap(),
    );

    ctrl.apply_action(
        StudioAction::ProposalVectorizeWithCurrentBrush,
        1440.0,
        900.0,
    );
    let vm1 = ctrl.view_model();
    assert!(vm1.proposal_is_vector);
    assert!(vm1.proposal_vector_stroke_count >= 1);
    assert!(vm1.proposal_inking_anim_progress.is_some());
    assert!(ctrl.has_active_ai_animation());

    let p0 = vm1.proposal_inking_anim_progress.unwrap();
    assert!(ctrl.tick_inking_preview(0.4));
    let p1 = ctrl.view_model().proposal_inking_anim_progress.unwrap();
    assert!(p1 > p0);

    ctrl.apply_action(StudioAction::ProposalSkipInkingAnimation, 1440.0, 900.0);
    assert!(!ctrl.has_active_ai_animation());
    assert!(ctrl.view_model().proposal_inking_anim_progress.is_none());

    ctrl.apply_action(StudioAction::ProposalAccept, 1440.0, 900.0);
    let vm2 = ctrl.view_model();
    assert!(vm2.active_proposal_id.is_none());
    assert_eq!(vm2.layers.len(), layers_before + 1);
    let active_id = vm2.active_layer.expect("active layer").id;
    let snap = ctrl.store().snapshot("main").expect("main snap");
    match &snap.node(active_id).expect("new vector node").content {
        NodeContent::Vector { strokes, .. } => {
            assert!(!strokes.is_empty());
            assert!(strokes.iter().all(|stroke| {
                matches!(
                    stroke.style.as_ref().and_then(|style| style.tip.as_ref()),
                    Some(saier_scene::VectorStrokeTip::Bitmap { width: 2, height: 2, alpha })
                        if alpha.as_ref() == &tip_alpha
                )
            }));
        }
        other => panic!("expected Vector layer, got {other:?}"),
    }
}

#[test]
fn ai_cleanup_vector_provider_animated_preview_accept_and_undo() {
    use saier_studio::ai_cleanup::{MockCleanupMode, MockCleanupProvider, ProposalCompareMode};
    use std::sync::Arc;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    let [sx, sy] = ctrl.doc_to_screen(32.0, 40.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.end_pointer();
    let layers_before = ctrl.view_model().layers.len();

    ctrl.apply_action(StudioAction::SetAiAssistEnabled(true), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectEllipse),
        1440.0,
        900.0,
    );
    let [x0, y0] = ctrl.doc_to_screen(16.0, 24.0);
    let [x1, y1] = ctrl.doc_to_screen(48.0, 56.0);
    ctrl.begin_pointer(x0, y0, 1.0, 0.0);
    ctrl.move_pointer(x1, y1, 1.0, 16.0);
    ctrl.end_pointer();
    ctrl.start_ai_cleanup_with_provider(
        Arc::new(MockCleanupProvider {
            mode: MockCleanupMode::VectorStrokes,
        }),
        "trace vector".to_owned(),
        None,
    );
    wait_for_ai_cleanup_completion(&mut ctrl);

    let vm1 = ctrl.view_model();
    assert!(vm1.proposal_is_vector);
    assert_eq!(vm1.proposal_vector_stroke_count, 1);
    assert_eq!(vm1.proposal_compare_mode, ProposalCompareMode::RedBlue);
    assert!(ctrl.has_active_ai_animation());

    // Advance animation to completion.
    assert!(ctrl.tick_inking_preview(2.5));
    assert!(!ctrl.has_active_ai_animation());

    ctrl.apply_action(StudioAction::ProposalAccept, 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers.len(), layers_before + 1);
    let layer = ctrl.view_model().active_layer.unwrap().id;
    let canvas_width = ctrl.store().snapshot("main").unwrap().canvas_size.0;
    let mask_alpha = |ctrl: &StudioController, x: u32, y: u32| {
        let snap = ctrl.store().snapshot("main").unwrap();
        let node = snap.node(layer).unwrap();
        let mask = node
            .mask_tiles
            .as_ref()
            .expect("selection mask persists after merge");
        assert!(node.mask_enabled);
        mask.get(&saier_scene::TileCoord::from_pixel(x as i32, y as i32))
            .and_then(|id| ctrl.store().pool().get(*id))
            .map_or(0, |tile| {
                tile.get_pixel(x % saier_scene::TILE_SIZE, y % saier_scene::TILE_SIZE)[3]
            })
    };
    assert_eq!(mask_alpha(&ctrl, 17, 25), 0);
    assert_eq!(mask_alpha(&ctrl, 32, 40), u16::MAX);

    ctrl.apply_action(StudioAction::FlipCanvasDocumentHorizontal, 1440.0, 900.0);
    assert_eq!(mask_alpha(&ctrl, canvas_width - 1 - 32, 40), u16::MAX);
    assert_eq!(mask_alpha(&ctrl, 32, 40), 0);
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers.len(), layers_before);
}

#[test]
fn vectorize_active_layer_creates_new_vector_layer_with_single_undo() {
    let mut ctrl = StudioController::new();
    draw_test_sketch_stroke(&mut ctrl);
    let vm0 = ctrl.view_model();
    let layers_before = vm0.layers.len();
    let source_layer_id = vm0.active_layer.expect("active layer").id;

    ctrl.apply_action(StudioAction::VectorizeActiveLayer, 1440.0, 900.0);
    let vm1 = ctrl.view_model();
    assert_eq!(vm1.layers.len(), layers_before + 1);
    let new_layer_id = vm1.active_layer.expect("new vector layer").id;
    assert_ne!(new_layer_id, source_layer_id);

    let snap = ctrl.store().snapshot("main").expect("main snap");
    assert!(matches!(
        snap.node(source_layer_id).expect("source").content,
        NodeContent::Raster { .. }
    ));
    match &snap.node(new_layer_id).expect("vectorized").content {
        NodeContent::Vector { strokes, .. } => assert!(!strokes.is_empty()),
        other => panic!("expected Vector layer, got {other:?}"),
    }

    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    assert_eq!(ctrl.view_model().layers.len(), layers_before);
}

#[test]
#[ignore = "requires live Gemini API key in OS keychain or GEMINI_API_KEY"]
fn live_gemini_nano_banana_3_cleanup_and_vectorize_smoke() {
    use saier_studio::ai_cleanup::{
        get_gemini_api_key, AiCleanupProviderKind, CleanupLineStyle, GeminiImageSize,
        ProposalCompareMode,
    };

    assert!(
        get_gemini_api_key().is_some(),
        "Gemini API key must be set in OS Keychain or GEMINI_API_KEY"
    );

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 512,
            height: 512,
        },
        1200.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetAiAssistEnabled(true), 1200.0, 900.0);
    ctrl.apply_action(StudioAction::AcknowledgeAiPrivacy, 1200.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetAiCleanupProvider(AiCleanupProviderKind::Gemini),
        1200.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetAiGeminiModel("gemini-nano-banana-3".to_owned()),
        1200.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetAiGeminiImageSize(GeminiImageSize::Size1K),
        1200.0,
        900.0,
    );

    // Draw a simple rough cat-head sketch on the active raster layer.
    ctrl.apply_action(StudioAction::SetColor([0.1, 0.1, 0.15, 1.0]), 1200.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(4.0), 1200.0, 900.0);
    let draw_poly = |c: &mut StudioController, pts: &[(f32, f32)]| {
        if pts.len() < 2 {
            return;
        }
        let [sx0, sy0] = c.doc_to_screen(pts[0].0, pts[0].1);
        c.begin_pointer(sx0, sy0, 0.85, 0.0);
        for (i, &(x, y)) in pts.iter().enumerate().skip(1) {
            let [sx, sy] = c.doc_to_screen(x, y);
            c.move_pointer(sx, sy, 0.85, (i as f64) * 8.0);
        }
        c.end_pointer();
    };
    let mut head = Vec::new();
    for i in 0..=24 {
        let t = (i as f32) / 24.0 * std::f32::consts::TAU;
        head.push((256.0 + t.cos() * 110.0, 280.0 + t.sin() * 95.0));
    }
    draw_poly(&mut ctrl, &head);
    draw_poly(&mut ctrl, &[(175.0, 215.0), (165.0, 125.0), (225.0, 185.0)]);
    draw_poly(&mut ctrl, &[(337.0, 215.0), (347.0, 125.0), (287.0, 185.0)]);
    draw_poly(&mut ctrl, &[(215.0, 265.0), (225.0, 275.0)]);
    draw_poly(&mut ctrl, &[(297.0, 265.0), (287.0, 275.0)]);

    ctrl.apply_action(
        StudioAction::StartAiLineartCleanup {
            prompt: "Clean crisp anime cat head lineart, closed contours".to_owned(),
            style: Some(CleanupLineStyle::CelClosed),
            provider: Some(AiCleanupProviderKind::Gemini),
        },
        1200.0,
        900.0,
    );

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while ctrl.ai_cleanup_running() {
        assert!(
            std::time::Instant::now() < deadline,
            "Gemini Nano Banana 3 cleanup timed out"
        );
        let _ = ctrl.poll_background_jobs();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = ctrl.poll_background_jobs();

    let vm = ctrl.view_model();
    assert!(
        vm.ai_cleanup_error.is_none(),
        "Gemini Nano Banana 3 failed: {:?}",
        vm.ai_cleanup_error
    );
    assert!(vm.active_proposal_id.is_some(), "proposal should be active");
    assert_eq!(vm.proposal_compare_mode, ProposalCompareMode::RedBlue);
    println!(
        "LIVE GEMINI OK: had_native_alpha={}, auto_offset={:?}, notes={:?}",
        vm.proposal_had_native_alpha, vm.proposal_auto_offset, vm.proposal_notes
    );

    ctrl.apply_action(
        StudioAction::ProposalVectorizeWithCurrentBrush,
        1200.0,
        900.0,
    );
    let vm_vec = ctrl.view_model();
    assert!(vm_vec.proposal_is_vector);
    assert!(
        vm_vec.proposal_vector_stroke_count >= 1,
        "expected >= 1 vectorized strokes"
    );
    println!(
        "LIVE M10-02 VECTORIZE OK: strokes={}",
        vm_vec.proposal_vector_stroke_count
    );

    ctrl.apply_action(StudioAction::ProposalSkipInkingAnimation, 1200.0, 900.0);
    ctrl.apply_action(StudioAction::ProposalAccept, 1200.0, 900.0);
    assert!(ctrl.view_model().active_proposal_id.is_none());
}

#[test]
#[ignore = "requires live local codex CLI login"]
fn live_codex_cleanup_vector_smoke() {
    use saier_studio::ai_cleanup::{AiCleanupProviderKind, CleanupLineStyle, ProposalCompareMode};

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 512,
            height: 512,
        },
        1200.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetAiAssistEnabled(true), 1200.0, 900.0);
    ctrl.apply_action(StudioAction::AcknowledgeAiPrivacy, 1200.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetAiCleanupProvider(AiCleanupProviderKind::Codex),
        1200.0,
        900.0,
    );

    draw_test_sketch_stroke(&mut ctrl);

    ctrl.apply_action(
        StudioAction::StartAiLineartCleanup {
            prompt: "Trace the rough stroke cleanly with 1-3 smooth vector strokes".to_owned(),
            style: Some(CleanupLineStyle::CelClosed),
            provider: Some(AiCleanupProviderKind::Codex),
        },
        1200.0,
        900.0,
    );

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while ctrl.ai_cleanup_running() {
        assert!(
            std::time::Instant::now() < deadline,
            "Codex cleanup timed out"
        );
        let _ = ctrl.poll_background_jobs();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = ctrl.poll_background_jobs();

    let vm = ctrl.view_model();
    assert!(
        vm.ai_cleanup_error.is_none(),
        "Codex cleanup failed: {:?}",
        vm.ai_cleanup_error
    );
    assert!(vm.proposal_is_vector);
    assert!(vm.proposal_vector_stroke_count >= 1);
    assert_eq!(vm.proposal_compare_mode, ProposalCompareMode::RedBlue);
    println!(
        "LIVE CODEX OK: vector_strokes={}, notes={:?}",
        vm.proposal_vector_stroke_count, vm.proposal_notes
    );

    ctrl.apply_action(StudioAction::ProposalSkipInkingAnimation, 1200.0, 900.0);
    ctrl.apply_action(StudioAction::ProposalAccept, 1200.0, 900.0);
    assert!(ctrl.view_model().active_proposal_id.is_none());
}

#[test]
fn codex_review_m10_privacy_hidden_group_bounded_preview_and_click_skip_consume() {
    use saier_studio::ai_cleanup::{
        CleanupOutput, CleanupProgress, CleanupProvider, CleanupRequest, MockCleanupMode,
        MockCleanupProvider, ProposalCompareMode,
    };
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    struct InspectingProvider {
        saw_existing_ink: Arc<Mutex<Option<bool>>>,
    }
    impl CleanupProvider for InspectingProvider {
        fn kind(&self) -> saier_studio::ai_cleanup::AiCleanupProviderKind {
            saier_studio::ai_cleanup::AiCleanupProviderKind::Gemini
        }
        fn run(
            &self,
            req: &CleanupRequest,
            _cancel: &AtomicBool,
            _on_progress: &mut dyn FnMut(CleanupProgress),
        ) -> Result<CleanupOutput, String> {
            *self.saw_existing_ink.lock().unwrap() = Some(req.existing_ink_context_rgba.is_some());
            MockCleanupProvider {
                mode: MockCleanupMode::VectorStrokes,
            }
            .run(req, _cancel, _on_progress)
        }
    }

    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::SetAiAssistEnabled(true), 800.0, 600.0);
    ctrl.apply_action(StudioAction::AcknowledgeAiPrivacy, 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetAiShowInkingAnimation(true), 800.0, 600.0);

    // Draw a visible draft stroke on layer 1.
    draw_test_sketch_stroke(&mut ctrl);
    let draft_layer = ctrl.view_model().active_layer.unwrap().id;

    // Create a hidden group containing a visible "LineArt" child with pixels.
    ctrl.apply_action(StudioAction::AddGroupLayer, 800.0, 600.0);
    let group_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::AddRasterLayer, 800.0, 600.0);
    let secret_ink_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::RenameLayer {
            id: secret_ink_id,
            name: "Hidden LineArt".to_owned(),
        },
        800.0,
        600.0,
    );
    draw_test_sketch_stroke(&mut ctrl);
    ctrl.apply_action(
        StudioAction::MoveLayerIntoGroup {
            layer_id: secret_ink_id,
            group_id,
        },
        800.0,
        600.0,
    );
    // Hide the parent group while leaving the child's own `visible = true`.
    ctrl.apply_action(StudioAction::SetLayerVisible(group_id, false), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SelectLayer(draft_layer), 800.0, 600.0);

    let saw_ink = Arc::new(Mutex::new(None));
    let provider = Arc::new(InspectingProvider {
        saw_existing_ink: Arc::clone(&saw_ink),
    });
    ctrl.apply_action(StudioAction::SelectLayer(secret_ink_id), 800.0, 600.0);
    ctrl.start_ai_cleanup_with_provider(provider.clone(), String::new(), None);
    assert!(!ctrl.ai_cleanup_running());
    assert!(ctrl.view_model().ai_cleanup_error.is_some());
    assert_eq!(*saw_ink.lock().unwrap(), None);
    ctrl.apply_action(StudioAction::SelectLayer(draft_layer), 800.0, 600.0);
    ctrl.start_ai_cleanup_with_provider(provider, String::new(), None);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while ctrl.ai_cleanup_running() {
        assert!(std::time::Instant::now() < deadline);
        let _ = ctrl.poll_background_jobs();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = ctrl.poll_background_jobs();
    assert_eq!(
        *saw_ink.lock().unwrap(),
        Some(false),
        "lineart inside a hidden group must never be uploaded as reference context"
    );

    // Bounded overview preview rendering must return exact requested dimensions.
    assert_eq!(
        ctrl.view_model().proposal_compare_mode,
        ProposalCompareMode::RedBlue
    );
    let overview = ctrl
        .composite_proposal_rgba_for_size(128, 128)
        .expect("bounded overview proposal rgba");
    assert_eq!(overview.len(), 128 * 128 * 4);

    // Clicking the canvas during active inking animation skips playback and consumes the click
    // without starting a drawing stroke on the draft layer.
    assert!(ctrl.has_active_ai_animation());
    let head_before_click = ctrl.store().head_commit_id("main").unwrap();
    ctrl.begin_pointer(400.0, 300.0, 0.8, 100.0);
    assert!(!ctrl.has_active_ai_animation());
    assert!(
        !ctrl.is_drawing(),
        "skip click must not start a brush stroke"
    );
    ctrl.end_pointer();
    assert_eq!(
        ctrl.store().head_commit_id("main").unwrap(),
        head_before_click,
        "skip click must not mutate main branch"
    );
}

#[test]
fn ai_cleanup_rejects_blank_draft_and_oversized_roi() {
    use saier_studio::ai_cleanup::{MockCleanupMode, MockCleanupProvider};
    use std::sync::Arc;

    let provider = Arc::new(MockCleanupProvider {
        mode: MockCleanupMode::RasterWithShift(0, 0),
    });
    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::SetAiAssistEnabled(true), 1440.0, 900.0);
    draw_test_sketch_stroke(&mut ctrl);
    ctrl.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    for _ in 0..2 {
        ctrl.start_ai_cleanup_with_provider(provider.clone(), String::new(), None);
        assert!(!ctrl.ai_cleanup_running());
        assert!(ctrl.view_model().ai_cleanup_error.is_some());
        ctrl.apply_action(StudioAction::SelectAll, 1440.0, 900.0);
    }

    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 5000,
            height: 5000,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SelectAll, 1440.0, 900.0);
    ctrl.start_ai_cleanup_with_provider(provider, String::new(), None);
    assert!(!ctrl.ai_cleanup_running());
    let error = ctrl.view_model().ai_cleanup_error.unwrap();
    assert!(
        error.contains("pixel budget") || error.contains("像素预算"),
        "{error}"
    );
}

#[test]
fn ai_cleanup_keeps_original_ellipse_through_nudge_and_preview_downsampling() {
    use saier_studio::ai_cleanup::ProposalCompareMode;
    use saier_studio::ai_cleanup::{
        CleanupOutput, CleanupProgress, CleanupProvider, CleanupRequest,
    };
    use std::sync::{atomic::AtomicBool, Arc};
    struct SolidProvider;
    impl CleanupProvider for SolidProvider {
        fn kind(&self) -> saier_studio::ai_cleanup::AiCleanupProviderKind {
            saier_studio::ai_cleanup::AiCleanupProviderKind::Gemini
        }

        fn run(
            &self,
            req: &CleanupRequest,
            _cancel: &AtomicBool,
            _progress: &mut dyn FnMut(CleanupProgress),
        ) -> Result<CleanupOutput, String> {
            Ok(CleanupOutput::Raster {
                raw_context_rgba: [0, 0, 0, 255].repeat((req.context_w * req.context_h) as usize),
                context_w: req.context_w,
                context_h: req.context_h,
                core_offset_x: req.core_offset_x,
                core_offset_y: req.core_offset_y,
                cleaned_rgba: [0, 0, 0, 255].repeat((req.core_w * req.core_h) as usize),
                width: req.core_w,
                height: req.core_h,
                had_native_alpha: true,
                auto_offset: (0, 0),
                notes: None,
            })
        }
    }

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetAiAssistEnabled(true), 1440.0, 900.0);
    let snap = ctrl.store().snapshot("main").unwrap();
    let base = snap
        .nodes
        .values()
        .find(|node| node.semantic.role == saier_scene::SemanticRole::Background)
        .unwrap();
    ctrl.apply_action(StudioAction::SetLayerVisible(base.id, false), 1440.0, 900.0);
    let [mid_x, mid_y] = ctrl.doc_to_screen(50.0, 50.0);
    ctrl.begin_pointer(mid_x, mid_y, 1.0, 0.0);
    ctrl.end_pointer();
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectEllipse),
        1440.0,
        900.0,
    );
    let [x0, y0] = ctrl.doc_to_screen(20.0, 20.0);
    let [x1, y1] = ctrl.doc_to_screen(80.0, 80.0);
    ctrl.begin_pointer(x0, y0, 1.0, 0.0);
    ctrl.move_pointer(x1, y1, 1.0, 16.0);
    ctrl.end_pointer();
    ctrl.start_ai_cleanup_with_provider(Arc::new(SolidProvider), String::new(), None);
    ctrl.apply_action(StudioAction::Deselect, 1440.0, 900.0);
    wait_for_ai_cleanup_completion(&mut ctrl);

    for _ in 0..2 {
        let preview = ctrl.composite_proposal_rgba_for_size(128, 128).unwrap();
        assert_eq!(preview[(26 * 128 + 26) * 4 + 3], 0);
        assert_eq!(preview[(50 * 128 + 50) * 4 + 3], 255);
        ctrl.apply_action(
            StudioAction::ProposalNudgeOffset { dx: 1, dy: 0 },
            1440.0,
            900.0,
        );
    }
    // The selected ellipse contributes partial coverage to a reduced pixel
    // even though the center of that source footprint is unselected.
    for mode in [
        ProposalCompareMode::RedBlue,
        ProposalCompareMode::Overlay,
        ProposalCompareMode::Split,
    ] {
        ctrl.apply_action(StudioAction::ProposalSetCompareMode(mode), 1440.0, 900.0);
        let overview = ctrl.composite_proposal_rgba_for_size(4, 4).unwrap();
        assert!((1..255).contains(&overview[3]), "{mode:?}");
    }
}

#[test]
fn ai_cleanup_cancels_on_document_flip_and_controller_drop() {
    use saier_studio::ai_cleanup::{
        CleanupOutput, CleanupProgress, CleanupProvider, CleanupRequest,
    };
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    };
    use std::time::{Duration, Instant};

    struct WaitingProvider(mpsc::Sender<bool>);
    impl CleanupProvider for WaitingProvider {
        fn kind(&self) -> saier_studio::ai_cleanup::AiCleanupProviderKind {
            saier_studio::ai_cleanup::AiCleanupProviderKind::Gemini
        }

        fn run(
            &self,
            _req: &CleanupRequest,
            cancel: &AtomicBool,
            _progress: &mut dyn FnMut(CleanupProgress),
        ) -> Result<CleanupOutput, String> {
            let end = Instant::now() + Duration::from_secs(3);
            while !cancel.load(Ordering::Relaxed) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            self.0.send(cancel.load(Ordering::Relaxed)).unwrap();
            Err("cancelled".to_owned())
        }
    }

    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::SetAiAssistEnabled(true), 1440.0, 900.0);
    draw_test_sketch_stroke(&mut ctrl);
    let (tx, rx) = mpsc::channel();
    ctrl.start_ai_cleanup_with_provider(Arc::new(WaitingProvider(tx.clone())), String::new(), None);
    assert!(ctrl.ai_cleanup_running());
    ctrl.apply_action(StudioAction::FlipCanvasDocumentHorizontal, 1440.0, 900.0);
    assert!(!ctrl.ai_cleanup_running());
    assert!(rx.recv_timeout(Duration::from_secs(4)).unwrap());

    ctrl.start_ai_cleanup_with_provider(Arc::new(WaitingProvider(tx)), String::new(), None);
    assert!(ctrl.ai_cleanup_running());
    drop(ctrl);
    assert!(rx.recv_timeout(Duration::from_secs(4)).unwrap());
}

#[test]
fn lasso_fill_respects_selection_symmetry_alpha_lock_and_history() {
    use saier_scene::{TileBuffer, TileCoord};

    let mut ctrl = StudioController::new();
    let (w, h) = (800.0, 600.0);
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 96,
            height: 96,
        },
        w,
        h,
    );
    let layer = ctrl.view_model().active_layer.unwrap().id;
    let pixels = |ctrl: &StudioController| {
        let snap = ctrl.store().snapshot("main").unwrap();
        snap.node(layer)
            .unwrap()
            .tiles()
            .unwrap()
            .get(&TileCoord { x: 0, y: 0 })
            .and_then(|id| ctrl.store().pool().get(*id))
            .as_deref()
            .cloned()
            .unwrap_or_else(TileBuffer::new_empty)
    };
    let drag = |ctrl: &mut StudioController, points: &[[f32; 2]]| {
        for (i, &[x, y]) in points.iter().enumerate() {
            let [sx, sy] = ctrl.doc_to_screen(x, y);
            if i == 0 {
                ctrl.begin_pointer(sx, sy, 1.0, 0.0);
            } else {
                ctrl.move_pointer(sx, sy, 1.0, i as f64 * 16.0);
            }
        }
    };
    let rect = [[16.0, 12.0], [55.0, 12.0], [55.0, 72.0], [16.0, 72.0]];
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::SelectRect), w, h);
    drag(&mut ctrl, &[[0.0, 24.0], [96.0, 80.0]]);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::LassoFill), w, h);
    ctrl.apply_action(StudioAction::SetSymmetryMode(SymmetryMode::Vertical), w, h);
    ctrl.apply_action(StudioAction::SetColor([0.9, 0.2, 0.1, 1.0]), w, h);
    ctrl.apply_action(StudioAction::SetOpacity(0.5), w, h);
    ctrl.apply_action(StudioAction::SetLassoFillFeather(3.0), w, h);
    let before = ctrl.store().head_commit_id("main").unwrap();

    drag(&mut ctrl, &rect);
    assert!(ctrl.selection_overlay_view().active_lasso_fill_mode);
    assert!(ctrl.cancel_selection_drag());
    ctrl.end_pointer();
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), before);

    drag(&mut ctrl, &rect);
    ctrl.end_pointer();
    let filled = pixels(&ctrl);
    assert_eq!(filled.get_pixel(24, 40)[3], 32768);
    assert_eq!(filled.get_pixel(71, 40), filled.get_pixel(24, 40));
    assert_eq!(filled.get_pixel(48, 40)[3], 32768);
    assert_eq!(filled.get_pixel(24, 16), [0; 4]);
    assert!((1..32768).contains(&filled.get_pixel(15, 40)[3]));
    assert!(!ctrl.selection_overlay_view().active_lasso_fill_mode);

    ctrl.apply_action(StudioAction::Undo, w, h);
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), before);
    assert!(pixels(&ctrl).is_empty());
    ctrl.apply_action(StudioAction::Redo, w, h);
    assert_eq!(pixels(&ctrl), filled);

    ctrl.apply_action(StudioAction::ToggleTransparentColor, w, h);
    ctrl.apply_action(StudioAction::SetLayerLockAlpha(layer, true), w, h);
    let locked = ctrl.store().head_commit_id("main").unwrap();
    drag(&mut ctrl, &rect);
    ctrl.end_pointer();
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), locked);

    ctrl.apply_action(StudioAction::SetLayerLockAlpha(layer, false), w, h);
    drag(&mut ctrl, &rect);
    ctrl.end_pointer();
    assert_eq!(pixels(&ctrl).get_pixel(48, 40)[3], 16384);

    let events = ctrl.trajectory_strokes_for_test();
    assert_eq!(events.len(), 2);
    assert!(events[1].erase);
    assert!(events
        .iter()
        .all(|event| event.fill.as_ref().is_some_and(|fill| fill.instant)));
    let mut trajectory = saier_timelapse::TrajectoryRecorder::new();
    trajectory.replace_strokes(events.to_vec());
    let replay = trajectory.render_replay_rgba_with_options(
        96,
        96,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            paper_rgba: [251, 250, 247, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );
    // Trajectory composites onto paper in encoded RGB. Use the live layer alpha to
    // check its affected pixels without comparing two different paper compositor paths.
    let color = events[0].color_srgb;
    let erased = pixels(&ctrl);
    for [x, y] in [[24, 40], [71, 40], [48, 40], [24, 16], [15, 40]] {
        let offset = (y as usize * 96 + x as usize) * 4;
        let alpha = saier_scene::u16_to_f32(erased.get_pixel(x, y)[3]);
        let paper = [251_u8, 250, 247];
        for channel in 0..3 {
            let expected = (f32::from(color[channel]) * alpha
                + f32::from(paper[channel]) * (1.0 - alpha))
                .round() as u8;
            assert!(replay[offset + channel].abs_diff(expected) <= 2);
        }
    }

    ctrl.apply_action(StudioAction::Undo, w, h);
    assert_eq!(pixels(&ctrl), filled);

    ctrl.apply_action(StudioAction::AddLayerMask(layer), w, h);
    let masked = ctrl.store().head_commit_id("main").unwrap();
    drag(&mut ctrl, &rect);
    assert!(!ctrl.selection_drag_active());
    ctrl.end_pointer();
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), masked);
    assert_eq!(pixels(&ctrl), filled);
}

#[test]
fn spring_tool_tap_hold_use_and_cancel_restore_the_correct_tool() {
    use saier_studio::keymap::{KeyChord, KeyCodeName};

    let mut ctrl = StudioController::new();
    let (w, h) = (800.0, 600.0);
    let eraser = KeyChord::plain(KeyCodeName::E);
    assert!(ctrl.handle_key_down_chord(eraser, 100, w, h));
    assert!(!ctrl.handle_key_up_code(KeyCodeName::E, 180));
    assert_eq!(ctrl.active_tool(), ActiveTool::Eraser);

    let pen = KeyChord::plain(KeyCodeName::B);
    assert!(ctrl.handle_key_down_chord(pen, 200, w, h));
    assert!(ctrl.handle_key_up_code(KeyCodeName::B, 420));
    assert_eq!(ctrl.active_tool(), ActiveTool::Eraser);

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), w, h);
    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, w, h);
    let original_preset = ctrl.view_model().active_custom_preset_id;
    assert!(original_preset.is_some());
    let [sx, sy] = ctrl.doc_to_screen(48.0, 48.0);
    ctrl.handle_key_down_chord(eraser, 500, w, h);
    ctrl.begin_pointer(sx, sy, 1.0, 510.0);
    assert!(!ctrl.handle_key_up_code(KeyCodeName::E, 530));
    assert_eq!(ctrl.active_tool(), ActiveTool::Eraser);
    ctrl.end_pointer();
    assert_eq!(ctrl.active_tool(), ActiveTool::Pen);
    assert_eq!(ctrl.view_model().active_custom_preset_id, original_preset);

    let lasso = KeyChord::shift(KeyCodeName::G);
    ctrl.handle_key_down_chord(lasso, 600, w, h);
    ctrl.begin_pointer(sx, sy, 1.0, 610.0);
    assert!(!ctrl.handle_key_up_code(KeyCodeName::G, 625));
    assert!(ctrl.cancel_selection_drag());
    assert_eq!(ctrl.active_tool(), ActiveTool::Pen);

    ctrl.handle_key_down_chord(eraser, 700, w, h);
    ctrl.begin_pointer(sx, sy, 1.0, 710.0);
    ctrl.end_pointer();
    assert!(ctrl.handle_key_up_code(KeyCodeName::E, 730));
    assert_eq!(ctrl.active_tool(), ActiveTool::Pen);

    ctrl.handle_key_down_chord(eraser, 800, w, h);
    assert!(ctrl.release_spring_tool());
    assert_eq!(ctrl.active_tool(), ActiveTool::Pen);
}

#[test]
fn gradient_map_filter_and_adjustment_match_with_transient_preview() {
    let mut ctrl = StudioController::new();
    let (w, h) = (800.0, 600.0);
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 64,
            height: 64,
        },
        w,
        h,
    );
    let vm = ctrl.view_model();
    let paper = vm.layers.last().unwrap().id;
    let raster = vm.active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SetLayerVisible(paper, false), w, h);
    ctrl.apply_action(StudioAction::SetColor([0.57, 0.42, 0.71, 1.0]), w, h);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::LassoFill), w, h);
    let [sx, sy] = ctrl.doc_to_screen(14.0, 14.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    for (i, (x, y)) in [(48.0, 14.0), (48.0, 48.0), (14.0, 48.0)]
        .into_iter()
        .enumerate()
    {
        let [sx, sy] = ctrl.doc_to_screen(x, y);
        ctrl.move_pointer(sx, sy, 1.0, (i + 1) as f64 * 8.0);
    }
    ctrl.end_pointer();

    let stops = vec![
        (1.0, [1.0, 0.85, 0.3, 1.0]),
        (0.0, [0.02, 0.1, 0.4, 1.0]),
        (0.4, [0.23, 0.7, 0.55, 1.0]),
    ];
    let base = ctrl.composite_committed_rgba().unwrap();
    let head = ctrl.store().head_commit_id("main").unwrap();
    ctrl.apply_action(StudioAction::PreviewGradientMap(stops.clone()), w, h);
    let preview = ctrl.composite_committed_rgba().unwrap();
    assert_ne!(preview, base);
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head);
    ctrl.apply_action(StudioAction::ApplyGradientMap(stops.clone()), w, h);
    assert_eq!(ctrl.composite_committed_rgba().unwrap(), preview);
    ctrl.apply_action(StudioAction::Undo, w, h);
    assert_eq!(ctrl.composite_committed_rgba().unwrap(), base);

    ctrl.apply_action(
        StudioAction::AddAdjustmentLayer(AdjustmentSpec::GradientMap { stops }),
        w,
        h,
    );
    assert_eq!(ctrl.composite_committed_rgba().unwrap(), preview);
    let layer = ctrl.view_model().active_layer.unwrap().id;
    let head = ctrl.store().head_commit_id("main").unwrap();
    let changed = vec![(0.0, [0.8, 0.0, 0.0, 1.0]), (1.0, [1.0, 0.0, 0.6, 1.0])];
    ctrl.apply_action(
        StudioAction::PreviewGradientMapLayer {
            id: layer,
            stops: changed.clone(),
        },
        w,
        h,
    );
    let live = ctrl.composite_committed_rgba().unwrap();
    assert_ne!(live, preview);
    assert_eq!(ctrl.store().head_commit_id("main").unwrap(), head);
    ctrl.apply_action(StudioAction::SelectLayer(raster), w, h);
    assert_eq!(ctrl.composite_committed_rgba().unwrap(), preview);
    ctrl.apply_action(
        StudioAction::UpdateAdjustmentLayer {
            id: layer,
            spec: AdjustmentSpec::GradientMap { stops: changed },
        },
        w,
        h,
    );
    assert_eq!(ctrl.composite_committed_rgba().unwrap(), live);
    ctrl.apply_action(StudioAction::Undo, w, h);
    assert_eq!(ctrl.composite_committed_rgba().unwrap(), preview);
}

#[test]
fn artist_brush_presets_render_distinct_deterministic_strokes() {
    use std::collections::HashSet;

    let (w, h) = (800.0, 600.0);
    let render = |id: &str| {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            w,
            h,
        );
        let base = ctrl.composite_committed_rgba().unwrap();
        ctrl.apply_action(StudioAction::SelectBuiltinBrushPreset(id.to_owned()), w, h);
        assert_eq!(
            ctrl.view_model().active_builtin_preset_id.as_deref(),
            Some(id)
        );
        let [x, y] = ctrl.doc_to_screen(22.0, 37.0);
        ctrl.begin_pointer(x, y, 0.35, 0.0);
        for (i, (x, y, pressure)) in [(47.0, 51.0, 0.85), (76.0, 46.0, 0.6), (102.0, 71.0, 1.0)]
            .into_iter()
            .enumerate()
        {
            let [x, y] = ctrl.doc_to_screen(x, y);
            ctrl.move_pointer(x, y, pressure, (i + 1) as f64 * 16.0);
        }
        ctrl.end_pointer();
        let painted = ctrl.composite_committed_rgba().unwrap();
        assert_ne!(painted, base, "{id} must leave a visible stroke");
        painted
    };
    let mut rendered = HashSet::new();
    for id in [
        "sai_gpen",
        "sai_watercolor_blend",
        "sketch_pencil",
        "square_gouache",
        "dry_ink_brush",
    ] {
        let stroke = render(id);
        assert_eq!(stroke, render(id), "{id} must render deterministically");
        assert!(rendered.insert(stroke), "{id} must be distinct");
    }
}

#[test]
fn pressure_mix_follows_tool_profiles_and_can_activate_a_dry_pen() {
    use saier_studio::controller::BrushPressureMix;

    let mut ctrl = StudioController::new();
    let (w, h) = (800.0, 600.0);
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        w,
        h,
    );
    ctrl.set_gpu_live_stroke_enabled(false);
    assert!(!ctrl.view_model().can_adjust_pressure_mix);
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("sai_watercolor_blend".into()),
        w,
        h,
    );
    let initial = ctrl.view_model().brush_pressure_mix;
    assert_eq!(initial, BrushPressureMix::simple(0.65));
    assert_eq!(initial.summary(), (0.65, false));
    let custom = BrushPressureMix {
        color_load: 0.12,
        blending: 0.72,
        dilution: 0.4,
    };
    ctrl.apply_action(StudioAction::SetBrushPressureMix(custom), w, h);
    let vm = ctrl.view_model();
    assert!(vm.can_adjust_pressure_mix);
    assert_eq!(vm.brush_pressure_mix.summary(), (0.72, true));
    let preset = ctrl.current_preset_for_test();
    assert_eq!(preset.pressure_color_load, custom.color_load);
    assert_eq!(preset.pressure_blending, custom.blending);
    assert_eq!(preset.pressure_dilution, custom.dilution);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Smudge), w, h);
    assert!(!ctrl.view_model().can_adjust_pressure_mix);
    assert_eq!(ctrl.active_smudge_config_for_test().pressure_blending, 0.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Watercolor), w, h);
    assert_eq!(ctrl.view_model().brush_pressure_mix, custom);
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("watercolor".into()),
        w,
        h,
    );
    assert_eq!(
        ctrl.view_model().brush_pressure_mix,
        BrushPressureMix::default()
    );

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), w, h);
    ctrl.apply_action(StudioAction::SetBrushBlending(0.0), w, h);
    ctrl.apply_action(StudioAction::SetBrushPressureMix(custom), w, h);
    assert!(ctrl.view_model().can_adjust_pressure_mix);
    let [x, y] = ctrl.doc_to_screen(64.0, 64.0);
    ctrl.begin_pointer(x, y, 0.35, 0.0);
    ctrl.end_pointer();
    let mix = ctrl
        .trajectory_strokes_for_test()
        .last()
        .unwrap()
        .mix_op
        .unwrap();
    assert_eq!(mix.blending_u8, 0);
    assert_eq!(mix.pressure_blending_u8, 184);
}

#[test]
fn pressure_mix_freezes_at_pen_down_and_replays_variable_pressure() {
    use saier_studio::controller::BrushPressureMix;
    use saier_timelapse::{TrajectoryRecorder, TrajectoryReplayOptions};

    let paint = |change_mid_stroke: bool, enabled: bool, base_color: bool| {
        let mut ctrl = StudioController::new();
        let (w, h) = (800.0, 600.0);
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            w,
            h,
        );
        let paper = ctrl.composite_committed_rgba().unwrap()[..4]
            .try_into()
            .unwrap();
        if base_color {
            ctrl.apply_action(StudioAction::SetRadius(90.0), w, h);
            ctrl.apply_action(StudioAction::SetHardness(1.0), w, h);
            ctrl.apply_action(StudioAction::SetOpacity(1.0), w, h);
            ctrl.apply_action(StudioAction::SetColor([0.95, 0.42, 0.15, 1.0]), w, h);
            let [cx, cy] = ctrl.doc_to_screen(64.0, 64.0);
            ctrl.begin_pointer(cx, cy, 1.0, 0.0);
            ctrl.end_pointer();
        }
        ctrl.set_gpu_live_stroke_enabled(false);
        ctrl.apply_action(
            StudioAction::SelectBuiltinBrushPreset("sai_watercolor_blend".into()),
            w,
            h,
        );
        ctrl.apply_action(StudioAction::SetRadius(18.0), w, h);
        ctrl.apply_action(StudioAction::SetStabilizerLevel(0), w, h);
        ctrl.apply_action(StudioAction::SetColor([0.1, 0.3, 0.8, 1.0]), w, h);
        if !enabled {
            ctrl.apply_action(
                StudioAction::SetBrushPressureMix(BrushPressureMix::default()),
                w,
                h,
            );
        }
        let [x, y] = ctrl.doc_to_screen(24.0, 64.0);
        ctrl.begin_pointer(x, y, 0.2, 0.0);
        if change_mid_stroke {
            ctrl.apply_action(
                StudioAction::SetBrushPressureMix(BrushPressureMix::default()),
                w,
                h,
            );
            ctrl.apply_action(StudioAction::SetBrushColorAmount(0.0), w, h);
            ctrl.apply_action(StudioAction::SetWatercolorDilution(1.0), w, h);
            ctrl.apply_action(StudioAction::SetBrushPigmentMix(0.0), w, h);
            ctrl.apply_action(StudioAction::SetBrushBlending(0.0), w, h);
        }
        for (i, pressure) in [0.4, 0.8, 1.0, 0.6, 0.2].into_iter().enumerate() {
            let [x, y] = ctrl.doc_to_screen(40.0 + i as f32 * 16.0, 64.0);
            ctrl.move_pointer(x, y, pressure, (i + 1) as f64 * 16.0);
        }
        ctrl.end_pointer();
        let mut rec = TrajectoryRecorder::new();
        rec.replace_strokes(ctrl.trajectory_strokes_for_test().to_vec());
        let encoded = rec.encode_zstd().unwrap();
        rec.replace_strokes(TrajectoryRecorder::decode_zstd(&encoded).unwrap());
        let mix = rec.strokes().last().unwrap().mix_op.unwrap();
        let live = ctrl.composite_committed_rgba().unwrap();
        let replay = rec.render_replay_rgba_with_options(
            128,
            128,
            1.0,
            TrajectoryReplayOptions {
                paper_rgba: paper,
                show_cursor: false,
                include_hover: false,
                animate_fills: false,
            },
        );
        (mix, live, replay)
    };
    for base_color in [false, true] {
        let (mix, live, replay) = paint(false, true, base_color);
        let (edited_mix, edited_live, edited_replay) = paint(true, true, base_color);
        assert_eq!(mix, edited_mix);
        assert_eq!(mix.pressure_color_load_u8, 166);
        assert_eq!(mix.pressure_blending_u8, 124);
        assert_eq!(mix.pressure_dilution_u8, 75);
        assert!(live == edited_live && replay == edited_replay);
        let (_, old_live, old_replay) = paint(false, false, base_color);
        assert!(live != old_live && replay != old_replay);
        // Compare the painted centerline, allowing for 8-bit trajectory and replay quantization.
        let max_error = (24..=104)
            .flat_map(|x| (0..3).map(move |ch| (64 * 128 + x) * 4 + ch))
            .map(|i| live[i].abs_diff(replay[i]))
            .max()
            .unwrap();
        assert!(
            max_error <= 6,
            "max centerline error = {max_error}, base={base_color}"
        );
    }
}

#[test]
fn pressure_watercolor_preserves_independent_density_response() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("sai_watercolor_blend".into()),
        800.,
        600.,
    );
    let expected = saier_brush::BrushPreset::default_sai_watercolor_blend(18.);
    let current = ctrl.current_preset_for_test();
    assert_eq!(current.pressure_size, expected.pressure_size);
    assert_eq!(current.pressure_opacity, expected.pressure_opacity);
    ctrl.apply_action(StudioAction::SetPressureGamma(1.5), 800., 600.);
    let adjusted = ctrl.current_preset_for_test();
    assert_eq!(
        adjusted.pressure_size.gamma,
        1.5 * expected.pressure_size.gamma
    );
    assert_eq!(
        adjusted.pressure_opacity.gamma,
        1.5 * expected.pressure_opacity.gamma
    );

    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("sai2_watercolor".into()),
        800.,
        600.,
    );
    let calibrated = ctrl.current_preset_for_test();
    assert_eq!(calibrated.pressure_size.min, 0.30);
    assert_eq!(calibrated.pressure_color_load, 1.0);
    let [x, y] = ctrl.doc_to_screen(64., 64.);
    ctrl.begin_pointer(x, y, 0.4, 0.);
    ctrl.apply_action(StudioAction::SetPressureGamma(1.0), 800., 600.);
    ctrl.end_pointer();
    let stroke = ctrl.trajectory_strokes_for_test().last().unwrap();
    assert!(stroke.brush_overrides.as_ref().unwrap().pressure_spacing);
    assert_eq!(
        stroke.brush_overrides.as_ref().unwrap().pressure_curves,
        Some([calibrated.pressure_size, calibrated.pressure_opacity])
    );
}

#[test]
fn wacom_pressure_sweep_preserves_levels_and_pickup_on_default_watercolor() {
    use saier_studio::stylus_backend::normalize_wintab_pressure;
    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Watercolor), 800., 600.);
    let preset = ctrl.current_preset_for_test();
    let mut expected = saier_brush::BrushPreset::default_sai2_watercolor(18.);
    expected.icon = preset.icon.clone();
    assert_eq!(preset, expected);
    for max in [2047, 4095, 8191] {
        let mut last = -1.;
        for raw in 0..=max {
            ctrl.set_pen_pressure(normalize_wintab_pressure(raw, 0, max as i32));
            let mapped = ctrl.mapped_pen_pressure();
            assert!(mapped > last, "levels={} raw={raw}", max + 1);
            assert!((mapped - raw as f32 / max as f32).abs() < 0.00001);
            last = mapped;
        }
    }
    ctrl.apply_action(StudioAction::SetWatercolorWetEdge(0.42), 800., 600.);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800., 600.);
    ctrl.apply_action(
        StudioAction::SelectBuiltinBrushPreset("square_gouache".into()),
        800.,
        600.,
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Watercolor), 800., 600.);
    assert_eq!(ctrl.current_preset_for_test().wet_edge, 0.42);
}

#[test]
fn wacom_simulated_default_watercolor_ramps_across_sample_rates() {
    use saier_studio::stylus_backend::normalize_wintab_pressure;
    let mut coverage = Vec::new();
    let mut strips = Vec::new();
    for hz in [60, 120, 200, 240] {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 320,
                height: 96,
            },
            800.,
            600.,
        );
        ctrl.set_gpu_live_stroke_enabled(false);
        ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Watercolor), 800., 600.);
        ctrl.apply_action(StudioAction::SetColor([0.05, 0.18, 0.82, 1.]), 800., 600.);
        let before = ctrl.composite_committed_rgba().unwrap();
        let n = hz / 2;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let raw = ((1.0 - (2.0 * t - 1.0).abs()) * 8191.).round() as u32;
            ctrl.set_pen_pressure(normalize_wintab_pressure(raw, 0, 8191));
            let p = ctrl.mapped_pen_pressure();
            let [x, y] = ctrl.doc_to_screen(24. + 272. * t, 48.);
            if i == 0 {
                ctrl.begin_pointer(x, y, p, 0.);
            } else {
                ctrl.move_pointer(x, y, p, 1000. * i as f64 / hz as f64);
            }
        }
        ctrl.end_pointer();
        let after = ctrl.composite_committed_rgba().unwrap();
        let diff = |x: usize| before[(48 * 320 + x) * 4].abs_diff(after[(48 * 320 + x) * 4]);
        assert!((70..250).all(|x| diff(x) > 0), "gap at {hz} Hz");
        assert!(diff(160) > diff(60) && diff(160) > diff(260));
        let stroke = ctrl.trajectory_strokes_for_test().last().unwrap();
        let points = stroke.to_points();
        assert_eq!(points.last().unwrap().pressure, 0.0, "release at {hz} Hz");
        let ink: u64 = before
            .iter()
            .zip(&after)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
        eprintln!(
            "simulated 8192 levels {hz} Hz: samples={} ink={ink} center={} tail={}",
            n + 1,
            diff(160),
            diff(296)
        );
        assert_eq!(diff(296), 0, "unexpected tail at {hz} Hz");
        coverage.push(ink);
        strips.extend_from_slice(&after);
    }
    if let Some(path) = std::env::var_os("SAIER_WACOM_PREVIEW") {
        use std::io::Write;
        let png = saier_mcp::encode_rgba_to_png(&strips, 320, 96 * coverage.len() as u32).unwrap();
        std::fs::File::create_new(path)
            .unwrap()
            .write_all(&png)
            .unwrap();
    }
    let min = *coverage.iter().min().unwrap();
    let max = *coverage.iter().max().unwrap();
    assert!(max - min < min / 20, "coverage spread: {coverage:?}");
}

#[test]
fn wacom_stationary_pressure_tap_loads_once_and_replays() {
    use saier_studio::stylus_backend::normalize_wintab_pressure;
    let tap = |repeats: usize| {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 96,
                height: 96,
            },
            800.,
            600.,
        );
        ctrl.set_gpu_live_stroke_enabled(false);
        ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Watercolor), 800., 600.);
        ctrl.apply_action(StudioAction::SetStabilizerLevel(0), 800., 600.);
        let before = ctrl.composite_committed_rgba().unwrap();
        let [x, y] = ctrl.doc_to_screen(48., 48.);
        ctrl.begin_pointer(x, y, 0., 0.);
        let p = normalize_wintab_pressure(7240, 0, 8191);
        for i in 1..=repeats {
            ctrl.move_pointer(x, y, p, i as f64 * 5.);
        }
        ctrl.move_pointer(x, y, 0., (repeats + 1) as f64 * 5.);
        ctrl.end_pointer();
        let after = ctrl.composite_committed_rgba().unwrap();
        let center = (48 * 96 + 48) * 4;
        assert_ne!(before[center], after[center]);
        let mut rec = saier_timelapse::TrajectoryRecorder::new();
        rec.replace_strokes(ctrl.trajectory_strokes_for_test().to_vec());
        let replay = rec.render_replay_rgba_with_options(
            96,
            96,
            1.,
            saier_timelapse::TrajectoryReplayOptions {
                paper_rgba: before[..4].try_into().unwrap(),
                show_cursor: false,
                include_hover: false,
                ..Default::default()
            },
        );
        assert!(after[center].abs_diff(replay[center]) <= 3);
        after
    };
    assert!(tap(1) == tap(32));
}
