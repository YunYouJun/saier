use saier_scene::SemanticRole;
use saier_studio::controller::{
    ActivePopover, ActiveTool, StudioAction, StudioController, NAV_SIZE,
};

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
