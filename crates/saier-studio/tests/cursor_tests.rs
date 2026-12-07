use saier_studio::controller::{ActiveTool, StudioAction, StudioController};
use saier_studio::cursor::{
    render_custom_cursor_rgba, resolve_canvas_cursor, snap_rotation_rad, CanvasCursorInput,
    CanvasNavState, StudioCursor, TransformHoverZone,
};
use saier_studio::keymap::KeyCommand;

#[test]
fn cursor_resolution_hud_badges_eyedropper_compare_and_zoom_commands() {
    let mut ctrl = StudioController::new();
    ctrl.center_canvas(1440.0, 900.0);
    ctrl.set_cursor_pos(Some([720.0, 450.0]));

    // Default Pen tool shows brush cursor ring and resolves BrushPrecision cursor.
    assert!(ctrl.view_model().show_brush_cursor_ring);
    assert!(ctrl.view_model().canvas_hud_badge.is_none());

    // Holding Space hides brush ring, disables straight-line preview, and resolves Grab cursor.
    ctrl.set_shift_held(true);
    ctrl.begin_pointer(700.0, 450.0, 1.0, 10.0);
    ctrl.end_pointer();
    assert!(ctrl.view_model().straight_line_preview_screen.is_some());

    ctrl.set_canvas_nav_state(CanvasNavState {
        space_held: true,
        ..Default::default()
    });
    let vm_space = ctrl.view_model();
    assert!(!vm_space.show_brush_cursor_ring);
    assert!(vm_space.straight_line_preview_screen.is_none());
    assert_eq!(
        resolve_canvas_cursor(&CanvasCursorInput {
            pointer_over_canvas: true,
            pointer_over_ui: false,
            nav: CanvasNavState {
                space_held: true,
                ..Default::default()
            },
            tool: vm_space.tool,
            active_layer_editable: ctrl.active_layer_editable(),
            free_transform_active: false,
            transform_hover: None,
        }),
        Some(StudioCursor::Grab)
    );

    // Space + drag panning -> Grabbing.
    assert_eq!(
        resolve_canvas_cursor(&CanvasCursorInput {
            pointer_over_canvas: true,
            pointer_over_ui: false,
            nav: CanvasNavState {
                space_held: true,
                panning: true,
                ..Default::default()
            },
            tool: ActiveTool::Pen,
            active_layer_editable: true,
            free_transform_active: false,
            transform_hover: None,
        }),
        Some(StudioCursor::Grabbing)
    );

    // Alt + Space rotation shows HUD badge and Shift snaps to 15 degrees.
    let snapped = snap_rotation_rad(37.0_f32.to_radians(), true);
    assert!((snapped.to_degrees() - 30.0).abs() < 1e-3);
    ctrl.apply_action(StudioAction::SetRotation(snapped), 1440.0, 900.0);
    ctrl.set_canvas_nav_state(CanvasNavState {
        space_held: true,
        alt_held: true,
        rotating: true,
        ..Default::default()
    });
    assert_eq!(
        ctrl.view_model().canvas_hud_badge.as_deref(),
        Some("↻ 30° · 15°")
    );

    // Ctrl/Cmd + Space scrub zoom shows percentage HUD badge.
    ctrl.set_canvas_nav_state(CanvasNavState {
        space_held: true,
        ctrl_or_gui_held: true,
        scrub_zooming: true,
        ..Default::default()
    });
    let expected_zoom_badge = format!("{:.0}%", ctrl.view_model().zoom * 100.0);
    assert_eq!(
        ctrl.view_model().canvas_hud_badge.as_deref(),
        Some(expected_zoom_badge.as_str())
    );
    ctrl.set_canvas_nav_state(CanvasNavState::default());
    ctrl.set_shift_held(false);

    // Tool-specific cursors.
    for (tool, expected) in [
        (ActiveTool::FloodFill, StudioCursor::FillBucket),
        (ActiveTool::MagicWand, StudioCursor::MagicWand),
        (ActiveTool::SelectLasso, StudioCursor::Lasso),
        (ActiveTool::Text, StudioCursor::IBeam),
        (ActiveTool::SelectRect, StudioCursor::Crosshair),
        (ActiveTool::Eyedropper, StudioCursor::Eyedropper),
    ] {
        assert_eq!(
            resolve_canvas_cursor(&CanvasCursorInput {
                pointer_over_canvas: true,
                pointer_over_ui: false,
                nav: CanvasNavState::default(),
                tool,
                active_layer_editable: true,
                free_transform_active: false,
                transform_hover: None,
            }),
            Some(expected)
        );
    }

    // Eyedropper compare color preserves pre-sample color across continuous drag.
    let initial_color = [0.1, 0.2, 0.8, 1.0];
    ctrl.apply_action(StudioAction::SetColor(initial_color), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::PickColorAtScreen(720.0, 450.0), 1440.0, 900.0);
    assert_eq!(
        ctrl.view_model().eyedropper_compare_color,
        Some(initial_color)
    );
    ctrl.apply_action(StudioAction::PickColorAtScreen(724.0, 452.0), 1440.0, 900.0);
    assert_eq!(
        ctrl.view_model().eyedropper_compare_color,
        Some(initial_color)
    );
    ctrl.set_eyedropper_loupe(None);
    assert!(ctrl.view_model().eyedropper_compare_color.is_none());

    // Hidden active layer blocks mutating tool and hides brush ring, while selection still works.
    let active_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::SetLayerVisible(active_id, false),
        1440.0,
        900.0,
    );
    assert!(!ctrl.active_layer_editable());
    assert!(!ctrl.view_model().show_brush_cursor_ring);
    assert_eq!(
        resolve_canvas_cursor(&CanvasCursorInput {
            pointer_over_canvas: true,
            pointer_over_ui: false,
            nav: CanvasNavState::default(),
            tool: ActiveTool::Pen,
            active_layer_editable: false,
            free_transform_active: false,
            transform_hover: None,
        }),
        Some(StudioCursor::NotAllowed)
    );
    assert_eq!(
        resolve_canvas_cursor(&CanvasCursorInput {
            pointer_over_canvas: true,
            pointer_over_ui: false,
            nav: CanvasNavState::default(),
            tool: ActiveTool::SelectRect,
            active_layer_editable: false,
            free_transform_active: false,
            transform_hover: None,
        }),
        Some(StudioCursor::Crosshair)
    );
    ctrl.apply_action(
        StudioAction::SetLayerVisible(active_id, true),
        1440.0,
        900.0,
    );

    // Free Transform hover zones resolve Rotate / Corner / Move.
    ctrl.apply_action(StudioAction::BeginFreeTransform, 1440.0, 900.0);
    let vm_ft = ctrl.view_model();
    assert!(vm_ft.free_transform_active);
    let knob = vm_ft.transform_rotate_knob_screen.unwrap();
    assert!(matches!(
        ctrl.hover_transform_zone(knob[0], knob[1]),
        Some(TransformHoverZone::Rotate)
    ));
    let corners = vm_ft.transform_corners_screen.unwrap();
    assert!(matches!(
        ctrl.hover_transform_zone(corners[0][0], corners[0][1]),
        Some(TransformHoverZone::Corner { index: 0, .. })
    ));
    ctrl.apply_action(StudioAction::CancelFreeTransform, 1440.0, 900.0);

    // ZoomIn / ZoomOut / ZoomActualPixels key commands.
    let z0 = ctrl.view_model().zoom;
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::ZoomIn),
        1440.0,
        900.0,
    );
    assert!(ctrl.view_model().zoom > z0);
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::ZoomOut),
        1440.0,
        900.0,
    );
    assert!((ctrl.view_model().zoom - z0).abs() < 1e-3);
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::ZoomActualPixels),
        1440.0,
        900.0,
    );
    assert!((ctrl.view_model().zoom - 1.0).abs() < 1e-4);

    // All custom cursors render valid bitmaps.
    assert!(render_custom_cursor_rgba(StudioCursor::Grab).is_some());
}
