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

// Server 2022's inbox software driver loses the device during wet-mix and preview
// tests. Select WARP explicitly so a missing adapter cannot silently skip these tests.
fn controller_test_gpu() -> Result<saier_gpu::GpuEngine, saier_gpu::GpuError> {
    #[cfg(windows)]
    if let Some(path) = std::env::var_os("SAIER_TEST_WARP_DLL") {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::LibraryLoader::{
            LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
        };

        static LOAD: std::sync::Once = std::sync::Once::new();
        LOAD.call_once(|| {
            let path = std::path::Path::new(&path);
            assert!(path.is_absolute());
            assert_eq!(path.file_name().unwrap(), "d3d10warp.dll");
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            // SAFETY: the test runner supplies a verified absolute DLL path. Keep the
            // module loaded until process exit, including through device teardown.
            let module = unsafe {
                LoadLibraryExW(
                    wide.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            };
            assert!(
                !module.is_null(),
                "WARP load failed: {}",
                std::io::Error::last_os_error()
            );
        });
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            force_fallback_adapter: true,
            ..Default::default()
        }))
        .expect("DX12 WARP adapter required");
        let info = adapter.get_info();
        assert_eq!(info.device_type, wgpu::DeviceType::Cpu);
        assert_eq!(info.driver, "1.0.23.0", "Unexpected WARP driver: {info:?}");
        return saier_gpu::GpuEngine::from_adapter(adapter);
    }
    saier_gpu::GpuEngine::new_headless(saier_gpu::GpuConfig::default())
}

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
    // must also refresh the adjacent fringe columns (`256 - margin`), without enlarging the selection.
    for (fringe_radius, expected_x) in [(None, 253u32), (Some(6.0_f32), 250u32)] {
        if let Some(radius) = fringe_radius {
            set(
                &mut ctrl,
                A::SetLayerWatercolorFringeRadius {
                    id: group_id,
                    radius,
                },
            );
            set(&mut ctrl, A::ClearLayer(layer_id));
            ctrl.sync_committed_cache_full().unwrap();
            set(&mut ctrl, A::SelectLayer(layer_id));
            set(&mut ctrl, A::SelectTool(ActiveTool::Pen));
            set(&mut ctrl, A::SetRadius(40.));
            let [x, y] = ctrl.doc_to_screen(216., 96.);
            ctrl.begin_pointer(x, y, 1., 10.);
            ctrl.end_pointer();
            ctrl.flush_live_dirty_rects();
            assert!(ctrl.committed_rgba_cache() == ctrl.composite_committed_rgba().unwrap());
        }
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
        assert_eq!(updates[0].0.x, expected_x);
        assert!(ctrl.committed_rgba_cache() == ctrl.composite_committed_rgba().unwrap());
    }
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

    // Switch back to tab 0 -> has both trajectory strokes and timelapse frames -> ToggleReplayMode prefers StrokeTrajectory
    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1440.0, 900.0);
    assert_eq!(ctrl.flush_timelapse_count(), tab0_after_stroke);
    ctrl.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
    let vm_replay = ctrl.view_model();
    assert!(vm_replay.replay_mode);
    assert_eq!(vm_replay.replay_source, ReplaySource::StrokeTrajectory);
    ctrl.apply_action(
        StudioAction::SetReplaySource(ReplaySource::TimelapseFrames),
        1440.0,
        900.0,
    );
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
fn replay_mode_defaults_to_stroke_trajectory_and_falls_back_to_timelapse() {
    let mut ctrl = StudioController::new();
    assert_eq!(
        ctrl.view_model().replay_source,
        ReplaySource::StrokeTrajectory
    );

    // Non-stroke commit creates timelapse frames (>= 2) without any trajectory strokes -> falls back to TimelapseFrames.
    ctrl.apply_action(StudioAction::SelectAll, 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::FillSelection, 1440.0, 900.0);
    let tl_count = ctrl.flush_timelapse_count();
    assert!(
        tl_count >= 2,
        "expected FillSelection to record a second timelapse frame, got {tl_count}"
    );
    assert_eq!(ctrl.view_model().trajectory_strokes, 0);

    ctrl.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
    let vm_fallback = ctrl.view_model();
    assert!(vm_fallback.replay_mode);
    assert!(vm_fallback.replay_playing);
    assert_eq!(vm_fallback.replay_source, ReplaySource::TimelapseFrames);

    // Exit replay, draw a stroke so both trajectory and timelapse exist -> prefers StrokeTrajectory.
    ctrl.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
    ctrl.begin_pointer(720.0, 450.0, 1.0, 0.0);
    ctrl.move_pointer(780.0, 480.0, 1.0, 20.0);
    ctrl.end_pointer();
    assert!(ctrl.flush_timelapse_count() >= 2);
    assert!(ctrl.view_model().trajectory_strokes > 0);

    ctrl.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
    let vm_traj = ctrl.view_model();
    assert!(vm_traj.replay_mode);
    assert!(vm_traj.replay_playing);
    assert_eq!(vm_traj.replay_source, ReplaySource::StrokeTrajectory);
    assert!(vm_traj.replay_show_cursor);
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
fn relocate_missing_recent_artwork_merges_pinned_duplicate() {
    use saier_studio::controller::{StudioAction, StudioController};
    use saier_studio::prefs::StudioPreferences;

    let temp_dir =
        std::env::temp_dir().join(format!("saier_recent_relocate_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();

    let path_a = temp_dir.join("alpha.saier");
    let path_b = temp_dir.join("beta.saier");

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
        StudioAction::TogglePinRecentArtwork(path_b.display().to_string()),
        1440.0,
        900.0,
    );

    // A goes missing; its stale thumbnail key is still cached.
    std::fs::remove_file(&path_a).unwrap();
    let vm = ctrl.view_model();
    assert_eq!(vm.recent_artworks.len(), 2);
    let alpha = vm
        .recent_artworks
        .iter()
        .find(|e| e.title == "alpha")
        .unwrap()
        .clone();
    assert!(!alpha.exists);
    assert!(alpha.parent_exists, "temp dir still exists");
    assert!(ctrl.recent_thumbnails().contains_key(&alpha.thumbnail_key));

    ctrl.apply_action(
        StudioAction::RelocateRecentArtwork {
            old_path: alpha.path.clone(),
            new_path: path_b.clone(),
        },
        1440.0,
        900.0,
    );

    let vm = ctrl.view_model();
    assert_eq!(vm.recent_artworks.len(), 1, "duplicate entry is merged");
    let merged = &vm.recent_artworks[0];
    assert_eq!(merged.path, path_b.display().to_string());
    assert_eq!(merged.title, "beta");
    assert!(merged.pinned, "pinned state of the duplicate survives");
    assert!(merged.exists);
    assert_eq!(vm.recent_files, vec![path_b.display().to_string()]);
    assert_ne!(alpha.thumbnail_key, merged.thumbnail_key);
    assert!(
        !ctrl.recent_thumbnails().contains_key(&alpha.thumbnail_key),
        "stale thumbnail key of the relocated entry is cleaned up"
    );

    // Relocating onto a missing file is rejected and keeps the list intact.
    ctrl.apply_action(
        StudioAction::RelocateRecentArtwork {
            old_path: merged.path.clone(),
            new_path: temp_dir.join("nowhere.saier"),
        },
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().recent_artworks.len(), 1);
    assert_eq!(
        ctrl.view_model().recent_artworks[0].path,
        path_b.display().to_string()
    );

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
                ..Default::default()
            },
            saier_scene::VectorPoint {
                x: 160.0,
                y: 80.0,
                pressure: 1.0,
                tilt_x: 0.7,
                tilt_y: 0.0,
                corner: true,
                ..Default::default()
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
    use saier_gpu::GpuError;
    use std::sync::Arc;

    let engine = match controller_test_gpu() {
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
    use saier_gpu::GpuError;
    use StudioAction as A;
    let engine = match controller_test_gpu() {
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
    use saier_gpu::{GpuError, PresentUniforms};
    use std::sync::Arc;

    let engine = match controller_test_gpu() {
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
    use saier_gpu::GpuError;
    use std::sync::Arc;

    let engine = match controller_test_gpu() {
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
    use saier_gpu::GpuError;
    use std::sync::Arc;

    let engine = match controller_test_gpu() {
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
    use saier_gpu::GpuError;
    use std::sync::Arc;

    let engine = match controller_test_gpu() {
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
    use saier_gpu::GpuError;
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
    if let Ok(engine) = controller_test_gpu().map(Arc::new) {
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
    } else if let Err(err) = controller_test_gpu() {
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
    assert!((legacy.left_outer_dock_width - 192.0).abs() < 1e-3);
    assert!(!legacy.left_dual_columns);
    assert!(legacy.left_outer_panels.is_empty());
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

    // 4. SAI2 Dual-Left preset + outer-left docking + width clamping.
    ctrl.apply_action(
        StudioAction::SetWorkspacePreset(WorkspacePreset::Sai2DualLeft),
        1440.0,
        900.0,
    );
    let vm_dual = ctrl.view_model();
    assert_eq!(
        vm_dual.workspace_layout.preset,
        WorkspacePreset::Sai2DualLeft
    );
    assert!(vm_dual.show_left_dock);
    assert!(!vm_dual.show_right_dock);
    assert!(vm_dual.workspace_layout.left_dual_columns);
    assert_eq!(
        vm_dual.workspace_layout.left_outer_panels,
        vec![StudioPanelId::Navigator, StudioPanelId::Layers]
    );
    assert!(vm_dual
        .workspace_layout
        .is_left_outer(StudioPanelId::Navigator));
    assert!(vm_dual
        .workspace_layout
        .is_left_outer(StudioPanelId::Layers));
    assert!(!vm_dual
        .workspace_layout
        .is_left_outer(StudioPanelId::ColorWheel));
    assert!(!vm_dual
        .workspace_layout
        .is_left_outer(StudioPanelId::BrushProps));
    assert_eq!(
        vm_dual
            .workspace_layout
            .panel_side(StudioPanelId::ColorWheel),
        DockSide::Left
    );

    // Move ColorWheel to outer-left, then move Navigator back to inner-left.
    ctrl.apply_action(
        StudioAction::DockPanelToLeftOuter(StudioPanelId::ColorWheel),
        1440.0,
        900.0,
    );
    assert!(ctrl
        .view_model()
        .workspace_layout
        .is_left_outer(StudioPanelId::ColorWheel));
    ctrl.apply_action(
        StudioAction::DockPanelToSide {
            panel: StudioPanelId::Navigator,
            side: DockSide::Left,
        },
        1440.0,
        900.0,
    );
    assert!(!ctrl
        .view_model()
        .workspace_layout
        .is_left_outer(StudioPanelId::Navigator));

    // Clamp outer-left dock width to 160..=320.
    ctrl.apply_action(StudioAction::SetLeftOuterDockWidth(100.0), 1440.0, 900.0);
    assert!((ctrl.view_model().workspace_layout.left_outer_dock_width - 160.0).abs() < 1e-3);
    ctrl.apply_action(StudioAction::SetLeftOuterDockWidth(500.0), 1440.0, 900.0);
    assert!((ctrl.view_model().workspace_layout.left_outer_dock_width - 320.0).abs() < 1e-3);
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
            ctrl.apply_action(StudioAction::SetBrushPigmentMix(1.0), w, h);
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

#[test]
fn watercolor_fringe_radius_clamps_undos_duplicates_and_refreshes_gpu_wet_mix_dirty_cache() {
    use saier_gpu::GpuError;
    use StudioAction as A;

    let mut ctrl = StudioController::new();
    let set = |c: &mut StudioController, action| c.apply_action(action, 1440.0, 900.0);
    set(
        &mut ctrl,
        A::NewCanvas {
            width: 512,
            height: 384,
        },
    );
    let id = ctrl.view_model().active_layer.unwrap().id;
    assert!(
        (ctrl
            .view_model()
            .active_layer
            .unwrap()
            .watercolor_fringe_radius
            - 3.0)
            .abs()
            < 1e-4
    );

    set(&mut ctrl, A::SetLayerWatercolorFringe { id, fringe: 0.85 });
    set(
        &mut ctrl,
        A::SetLayerWatercolorFringeRadius { id, radius: 40.0 },
    );
    assert!(
        (ctrl
            .view_model()
            .active_layer
            .unwrap()
            .watercolor_fringe_radius
            - 15.0)
            .abs()
            < 1e-4
    );

    set(
        &mut ctrl,
        A::SetLayerWatercolorFringeRadius { id, radius: 8.5 },
    );
    assert!(
        (ctrl
            .view_model()
            .active_layer
            .unwrap()
            .watercolor_fringe_radius
            - 8.5)
            .abs()
            < 1e-4
    );

    set(&mut ctrl, A::DuplicateLayer(id));
    assert!(
        (ctrl
            .view_model()
            .active_layer
            .unwrap()
            .watercolor_fringe_radius
            - 8.5)
            .abs()
            < 1e-4
    );
    set(&mut ctrl, A::Undo); // undo duplicate
    assert_eq!(ctrl.view_model().active_layer.unwrap().id, id);
    set(&mut ctrl, A::Undo); // undo 8.5
    assert!(
        (ctrl
            .view_model()
            .active_layer
            .unwrap()
            .watercolor_fringe_radius
            - 15.0)
            .abs()
            < 1e-4
    );

    let engine = match controller_test_gpu() {
        Ok(e) => std::sync::Arc::new(e),
        Err(GpuError::NoAdapter) => return,
        Err(err) => panic!("unexpected GPU init error: {err}"),
    };
    ctrl.set_gpu_engine(engine.clone());
    ctrl.set_gpu_live_stroke_enabled(true);
    set(
        &mut ctrl,
        A::SetLayerWatercolorFringeRadius { id, radius: 8.0 },
    );
    set(
        &mut ctrl,
        A::SelectBuiltinBrushPreset("sai_watercolor_blend".into()),
    );
    set(&mut ctrl, A::SetRadius(64.0));
    set(&mut ctrl, A::SetColor([0.95, 0.55, 0.45, 1.0]));
    ctrl.sync_committed_cache_full().unwrap();

    let mut renderer = engine
        .create_present_renderer(wgpu::TextureFormat::Bgra8UnormSrgb, 512, 384)
        .unwrap();
    let [x, y] = ctrl.doc_to_screen(252.0, 200.0);
    ctrl.begin_pointer(x, y, 0.9, 0.0);
    assert!(ctrl.is_gpu_wet_mix_active());
    assert!(ctrl.record_gpu_wet_mix_offscreen_for_test(
        &mut renderer,
        &engine.device,
        &engine.queue
    ));
    ctrl.move_pointer(x + 18.0, y + 6.0, 1.0, 10.0);
    ctrl.end_pointer();
    let _ = ctrl.flush_live_dirty_rects();
    let full = ctrl.composite_committed_rgba().unwrap();
    assert!(ctrl.committed_rgba_cache() == full);
}

fn rgba_pixel_at(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * w + x) * 4) as usize;
    [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
}

#[test]
fn m12_02_continuous_drag_flood_fill_and_single_click_wave() {
    use saier_studio::controller::SampleSourceMode;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1024.0,
        768.0,
    );

    // Draw a vertical black barrier line dividing left & right halves on the active LineArt layer.
    let barrier_layer_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::BinaryPen),
        1024.0,
        768.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(4.0), 1024.0, 768.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1024.0, 768.0);
    let [bx0, by0] = ctrl.doc_to_screen(64.0, 0.0);
    let [bx1, by1] = ctrl.doc_to_screen(64.0, 127.0);
    ctrl.begin_pointer(bx0, by0, 1.0, 1.0);
    ctrl.move_pointer(bx1, by1, 1.0, 5.0);
    ctrl.end_pointer();
    ctrl.apply_action(
        StudioAction::SetLayerSelectionSource(barrier_layer_id, true),
        1024.0,
        768.0,
    );

    // Add a separate color layer and fill using the reference LineArt barrier layer.
    ctrl.apply_action(StudioAction::AddRasterLayer, 1024.0, 768.0);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        1024.0,
        768.0,
    );
    ctrl.apply_action(
        StudioAction::SetFillSampleMode(SampleSourceMode::LineArt),
        1024.0,
        768.0,
    );
    ctrl.apply_action(StudioAction::SetFillTolerance(0.15), 1024.0, 768.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.92, 0.12, 0.12, 1.0]),
        1024.0,
        768.0,
    );

    let composite_before = ctrl.composite_committed_rgba().unwrap();
    let barrier_before = rgba_pixel_at(&composite_before, 128, 64, 64);
    assert!(
        barrier_before[0] < 40 && barrier_before[1] < 40 && barrier_before[2] < 40,
        "expected dark barrier at x=64, got {barrier_before:?}"
    );

    // 1. Single-click without intermediate flush preserves animated fill spread wave.
    let [lx, ly] = ctrl.doc_to_screen(32.0, 64.0);
    ctrl.begin_pointer(lx, ly, 1.0, 10.0);
    ctrl.end_pointer();
    assert!(ctrl.has_active_fill_spread());
    assert!(ctrl.tick_fill_spread(1.0));
    let _ = ctrl.flush_live_dirty_rects();
    ctrl.apply_action(StudioAction::Undo, 1024.0, 768.0);
    assert_eq!(ctrl.composite_committed_rgba().unwrap(), composite_before);

    // 2. Continuous drag from left region across the ink barrier into the right region.
    let [mx, my] = ctrl.doc_to_screen(64.0, 64.0);
    let [rx, ry] = ctrl.doc_to_screen(96.0, 64.0);
    ctrl.begin_pointer(lx, ly, 1.0, 20.0);
    let _ = ctrl.flush_live_dirty_rects();
    ctrl.move_pointer(mx, my, 1.0, 30.0);
    ctrl.move_pointer(rx, ry, 1.0, 40.0);
    let live = ctrl.flush_live_dirty_rects();
    assert!(
        !live.is_empty(),
        "continuous drag flood fill should produce live preview dirty rects"
    );
    ctrl.end_pointer();

    let composite_after = ctrl.composite_committed_rgba().unwrap();
    let left_px = rgba_pixel_at(&composite_after, 128, 32, 64);
    let barrier_px = rgba_pixel_at(&composite_after, 128, 64, 64);
    let right_px = rgba_pixel_at(&composite_after, 128, 96, 64);
    assert!(
        left_px[0] > 200 && left_px[1] < 120 && left_px[2] < 120,
        "left region should be filled red, got {left_px:?}"
    );
    assert!(
        right_px[0] > 200 && right_px[1] < 120 && right_px[2] < 120,
        "right region should be filled red, got {right_px:?}"
    );
    assert_eq!(
        barrier_px, barrier_before,
        "drag flood fill must not overwrite barrier ink"
    );

    // Single Undo clears BOTH filled regions atomically.
    ctrl.apply_action(StudioAction::Undo, 1024.0, 768.0);
    assert_eq!(ctrl.composite_committed_rgba().unwrap(), composite_before);

    // 3. Continuous drag in SampleSourceMode::AllVisible also respects visible barrier layers.
    ctrl.apply_action(
        StudioAction::SetFillSampleMode(SampleSourceMode::AllVisible),
        1024.0,
        768.0,
    );
    ctrl.begin_pointer(lx, ly, 1.0, 50.0);
    ctrl.move_pointer(mx, my, 1.0, 60.0);
    ctrl.move_pointer(rx, ry, 1.0, 70.0);
    ctrl.end_pointer();

    let all_vis_after = ctrl.composite_committed_rgba().unwrap();
    let vis_left = rgba_pixel_at(&all_vis_after, 128, 32, 64);
    let vis_barrier = rgba_pixel_at(&all_vis_after, 128, 64, 64);
    let vis_right = rgba_pixel_at(&all_vis_after, 128, 96, 64);
    assert!(
        vis_left[0] > 200 && vis_left[1] < 120 && vis_left[2] < 120,
        "AllVisible left region should be filled red, got {vis_left:?}"
    );
    assert!(
        vis_right[0] > 200 && vis_right[1] < 120 && vis_right[2] < 120,
        "AllVisible right region should be filled red, got {vis_right:?}"
    );
    assert_eq!(
        vis_barrier, barrier_before,
        "AllVisible drag flood fill must not overwrite barrier ink"
    );

    ctrl.apply_action(StudioAction::Undo, 1024.0, 768.0);
    assert_eq!(ctrl.composite_committed_rgba().unwrap(), composite_before);
}

#[test]
fn m12_02_codex_regression_contracted_seed_undo_mid_drag_all_visible_mask_and_captured_color() {
    use saier_studio::controller::SampleSourceMode;

    // A. Contracted fill (expand_px = -4) where seed at top-left edge is eroded out (sx < bx, sy < by)
    // must NOT underflow/panic on combined_mask recording and must emit surviving chunk bounds.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            1024.0,
            768.0,
        );
        // LineArt box from x=18..62, y=18..62; open interior is (20..60, 20..60).
        let barrier_id = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::BinaryPen),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetRadius(2.0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1024.0, 768.0);
        for (a, b) in [
            ((18.0, 18.0), (62.0, 18.0)),
            ((62.0, 18.0), (62.0, 62.0)),
            ((62.0, 62.0), (18.0, 62.0)),
            ((18.0, 62.0), (18.0, 18.0)),
        ] {
            let [x0, y0] = ctrl.doc_to_screen(a.0, a.1);
            let [x1, y1] = ctrl.doc_to_screen(b.0, b.1);
            ctrl.begin_pointer(x0, y0, 1.0, 1.0);
            ctrl.move_pointer(x1, y1, 1.0, 2.0);
            ctrl.end_pointer();
        }
        ctrl.apply_action(
            StudioAction::SetLayerSelectionSource(barrier_id, true),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::AddRasterLayer, 1024.0, 768.0);
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            1024.0,
            768.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::LineArt),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetFillExpand(-4), 1024.0, 768.0);
        ctrl.apply_action(
            StudioAction::SetColor([0.92, 0.15, 0.15, 1.0]),
            1024.0,
            768.0,
        );

        // Seed right at the top-left interior corner (21, 21): -4 erosion moves filled_min > 21.
        let [sx, sy] = ctrl.doc_to_screen(21.0, 21.0);
        ctrl.begin_pointer(sx, sy, 1.0, 10.0);
        let _ = ctrl.flush_live_dirty_rects();
        ctrl.end_pointer();

        let rgba = ctrl.composite_committed_rgba().unwrap();
        let center_px = rgba_pixel_at(&rgba, 128, 40, 40);
        assert!(
            center_px[0] > 200 && center_px[1] < 130,
            "got {center_px:?}"
        );
        assert!(ctrl
            .trajectory_strokes_for_test()
            .last()
            .unwrap()
            .fill
            .is_some());
    }

    // B. Pressing Undo while holding FloodFill drag cancels drag & does NOT resurrect undone marks.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::AddRasterLayer, 1024.0, 768.0);
        let before_mark = ctrl.composite_committed_rgba().unwrap();

        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::BinaryPen),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetRadius(4.0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.1, 0.2, 0.95, 1.0]), 1024.0, 768.0);
        let [mx, my] = ctrl.doc_to_screen(12.0, 12.0);
        ctrl.begin_pointer(mx, my, 1.0, 1.0);
        ctrl.end_pointer();

        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            1024.0,
            768.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::ActiveLayer),
            1024.0,
            768.0,
        );
        ctrl.apply_action(
            StudioAction::SetColor([0.92, 0.12, 0.12, 1.0]),
            1024.0,
            768.0,
        );
        let [fx, fy] = ctrl.doc_to_screen(80.0, 80.0);
        ctrl.begin_pointer(fx, fy, 1.0, 10.0);
        // Undo mid-drag undoes the blue mark at (12, 12) and clears the active fill drag.
        ctrl.apply_action(StudioAction::Undo, 1024.0, 768.0);
        ctrl.end_pointer();
        assert_eq!(ctrl.composite_committed_rgba().unwrap(), before_mark);
    }

    // C. SampleSourceMode::AllVisible samples rendered composite (ignores 0%-opacity barrier layer)
    // AND D. Mid-drag SwapColors records captured pointer-down color instead of swapped color.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            1024.0,
            768.0,
        );
        let barrier_id = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::BinaryPen),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetRadius(4.0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1024.0, 768.0);
        let [bx0, by0] = ctrl.doc_to_screen(64.0, 0.0);
        let [bx1, by1] = ctrl.doc_to_screen(64.0, 127.0);
        ctrl.begin_pointer(bx0, by0, 1.0, 1.0);
        ctrl.move_pointer(bx1, by1, 1.0, 4.0);
        ctrl.end_pointer();
        // Set barrier layer opacity to 0%: invisible on rendered composite!
        ctrl.apply_action(
            StudioAction::SetLayerOpacity(barrier_id, 0.0),
            1024.0,
            768.0,
        );

        ctrl.apply_action(StudioAction::AddRasterLayer, 1024.0, 768.0);
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            1024.0,
            768.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::AllVisible),
            1024.0,
            768.0,
        );
        ctrl.apply_action(
            StudioAction::SetColor([0.92, 0.12, 0.12, 1.0]),
            1024.0,
            768.0,
        );
        ctrl.apply_action(
            StudioAction::SetSecondaryColor([0.12, 0.12, 0.92, 1.0]),
            1024.0,
            768.0,
        );

        let [sx, sy] = ctrl.doc_to_screen(32.0, 64.0);
        ctrl.begin_pointer(sx, sy, 1.0, 10.0);
        ctrl.apply_action(StudioAction::SwapColors, 1024.0, 768.0);
        ctrl.end_pointer();

        let rgba = ctrl.composite_committed_rgba().unwrap();
        let right_px = rgba_pixel_at(&rgba, 128, 96, 64);
        assert!(
            right_px[0] > 200 && right_px[1] < 130,
            "AllVisible single click must ignore 0%-opacity barrier, got {right_px:?}"
        );
        let rec_col = ctrl
            .trajectory_strokes_for_test()
            .last()
            .unwrap()
            .color_srgb;
        assert!(
            rec_col[0] > 200 && rec_col[2] < 140,
            "recorded bucket color should match captured start red, got {rec_col:?}"
        );
    }

    // E. Large (>16,777,216 px) multi-region drag emits chunked trajectory fill ops covering distant regions.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 4400,
                height: 4400,
            },
            1024.0,
            1024.0,
        );
        ctrl.apply_action(StudioAction::AddRasterLayer, 1024.0, 1024.0);
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::BinaryPen),
            1024.0,
            1024.0,
        );
        ctrl.apply_action(StudioAction::SetRadius(8.0), 1024.0, 1024.0);
        ctrl.apply_action(StudioAction::SetColor([0.1, 0.3, 0.9, 1.0]), 1024.0, 1024.0);
        let [p0x, p0y] = ctrl.doc_to_screen(30.0, 30.0);
        ctrl.begin_pointer(p0x, p0y, 1.0, 1.0);
        ctrl.end_pointer();
        let [p1x, p1y] = ctrl.doc_to_screen(4350.0, 4350.0);
        ctrl.begin_pointer(p1x, p1y, 1.0, 2.0);
        ctrl.end_pointer();

        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            1024.0,
            1024.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::ActiveLayer),
            1024.0,
            1024.0,
        );
        ctrl.apply_action(StudioAction::SetFillTolerance(0.05), 1024.0, 1024.0);
        ctrl.apply_action(
            StudioAction::SetColor([0.92, 0.15, 0.15, 1.0]),
            1024.0,
            1024.0,
        );
        ctrl.begin_pointer(p0x, p0y, 1.0, 10.0);
        let _ = ctrl.flush_live_dirty_rects();
        ctrl.move_pointer(p1x, p1y, 1.0, 20.0);
        ctrl.end_pointer();

        let fill_ops: Vec<_> = ctrl
            .trajectory_strokes_for_test()
            .iter()
            .filter_map(|s| s.fill.as_ref())
            .collect();
        assert!(
            fill_ops.len() >= 2,
            "expected distant >16M px drag fill to record >=2 bounded chunks, got {}",
            fill_ops.len()
        );
        assert!(fill_ops.iter().all(|f| f.mask_rle.is_some()));

        // Single Undo removes all chunked fills cleanly.
        ctrl.apply_action(StudioAction::Undo, 1024.0, 1024.0);
        let remaining_fills = ctrl
            .trajectory_strokes_for_test()
            .iter()
            .filter(|s| s.fill.is_some())
            .count();
        assert_eq!(remaining_fills, 0);
    }
}

#[test]
fn m12_02_spring_loaded_transparent_erase_tap_vs_hold() {
    use saier_studio::keymap::{KeyChord, KeyCodeName};

    let mut ctrl = StudioController::new();
    let c_chord = KeyChord::plain(KeyCodeName::C);
    assert!(!ctrl.view_model().transparent_erase_mode);
    assert!(!ctrl.view_model().spring_loaded_active);

    // 1. Quick tap (< 220ms) without drawing keeps transparent erase toggled on (returns false = no revert).
    assert!(ctrl.handle_key_down_chord(c_chord, 100, 1280.0, 800.0));
    assert!(ctrl.view_model().transparent_erase_mode);
    assert!(ctrl.view_model().spring_loaded_active);
    assert!(ctrl.view_model().spring_loaded_label.is_some());
    assert!(!ctrl.handle_key_up_code(KeyCodeName::C, 180));
    assert!(ctrl.view_model().transparent_erase_mode);
    assert!(!ctrl.view_model().spring_loaded_active);

    // Tap again to reset back to false.
    assert!(ctrl.handle_key_down_chord(c_chord, 300, 1280.0, 800.0));
    assert!(!ctrl.handle_key_up_code(KeyCodeName::C, 350));
    assert!(!ctrl.view_model().transparent_erase_mode);

    // 2. Hold (>= 220ms) reverts on key-up even without drawing.
    assert!(ctrl.handle_key_down_chord(c_chord, 500, 1280.0, 800.0));
    assert!(ctrl.view_model().transparent_erase_mode);
    assert!(ctrl.view_model().spring_loaded_active);
    assert!(ctrl.handle_key_up_code(KeyCodeName::C, 800));
    assert!(!ctrl.view_model().transparent_erase_mode);
    assert!(!ctrl.view_model().spring_loaded_active);

    // 3. Brief press (< 220ms) WITH a stroke on canvas reverts on key-up (`used_on_canvas`).
    assert!(ctrl.handle_key_down_chord(c_chord, 1000, 1280.0, 800.0));
    assert!(ctrl.view_model().transparent_erase_mode);
    let [sx, sy] = ctrl.doc_to_screen(200.0, 200.0);
    ctrl.begin_pointer(sx, sy, 1.0, 1010.0);
    ctrl.move_pointer(sx + 10.0, sy, 1.0, 1020.0);
    ctrl.end_pointer();
    assert!(ctrl.handle_key_up_code(KeyCodeName::C, 1060));
    assert!(!ctrl.view_model().transparent_erase_mode);
    assert!(!ctrl.view_model().spring_loaded_active);
}

#[test]
fn m12_02_vector_parity_delete_wide_gamut_and_continuous_erase() {
    use saier_brush::VectorEraseMode;
    use saier_scene::ColorGamut;
    use saier_studio::keymap::KeyCommand;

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

    let draw_line = |ctrl: &mut StudioController, x0: f32, y0: f32, x1: f32, y1: f32, t: f64| {
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::VectorLine),
            1280.0,
            800.0,
        );
        let [sx0, sy0] = ctrl.doc_to_screen(x0, y0);
        let [sx1, sy1] = ctrl.doc_to_screen(x1, y1);
        ctrl.begin_pointer(sx0, sy0, 1.0, t);
        ctrl.end_pointer();
        ctrl.begin_pointer(sx1, sy1, 1.0, t + 5.0);
        ctrl.end_pointer();
        ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 1280.0, 800.0);
    };

    draw_line(&mut ctrl, 100.0, 150.0, 300.0, 150.0, 10.0);
    draw_line(&mut ctrl, 200.0, 80.0, 200.0, 260.0, 30.0);
    draw_line(&mut ctrl, 100.0, 320.0, 300.0, 320.0, 50.0);

    let snap0 = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: s0, .. } = &snap0.node(vec_id).unwrap().content else {
        panic!("expected vector layer");
    };
    assert_eq!(s0.len(), 3);

    // 1. Wide-gamut DisplayP3 recolor converts sRGB input into DisplayP3 working primaries.
    ctrl.apply_action(
        StudioAction::SetDocumentColorGamut {
            gamut: ColorGamut::DisplayP3,
            convert_pixels: false,
        },
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorEdit),
        1280.0,
        800.0,
    );
    let [pick_x, pick_y] = ctrl.doc_to_screen(150.0, 150.0);
    ctrl.begin_pointer(pick_x, pick_y, 1.0, 70.0);
    ctrl.end_pointer();
    assert_eq!(ctrl.view_model().selected_vector_stroke_ids.len(), 1);

    ctrl.apply_action(
        StudioAction::SetSelectedVectorStrokesColor([0.9, 0.2, 0.1, 1.0]),
        1280.0,
        800.0,
    );
    let snap_p3 = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: s_p3, .. } = &snap_p3.node(vec_id).unwrap().content else {
        panic!("expected vector layer");
    };
    assert!(
        (s_p3[0].color[0] - 0.9).abs() > 0.02 && s_p3[0].color[0] < 0.88,
        "expected sRGB red converted into DisplayP3 gamut, got {:?}",
        s_p3[0].color
    );

    // 2. DeleteSelectedVectorStrokes & Undo.
    ctrl.apply_action(StudioAction::DeleteSelectedVectorStrokes, 1280.0, 800.0);
    {
        let snap = ctrl.store().snapshot("main").unwrap();
        let NodeContent::Vector { strokes, .. } = &snap.node(vec_id).unwrap().content else {
            panic!("expected vector layer");
        };
        assert_eq!(strokes.len(), 2);
    }
    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);
    {
        let snap = ctrl.store().snapshot("main").unwrap();
        let NodeContent::Vector { strokes, .. } = &snap.node(vec_id).unwrap().content else {
            panic!("expected vector layer");
        };
        assert_eq!(strokes.len(), 3);
    }

    // 3. KeyCommand::ClearActiveLayer deletes selected strokes first, or clears whole layer when none selected.
    ctrl.begin_pointer(pick_x, pick_y, 1.0, 80.0);
    ctrl.end_pointer();
    assert_eq!(ctrl.view_model().selected_vector_stroke_ids.len(), 1);
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::ClearActiveLayer),
        1280.0,
        800.0,
    );
    {
        let snap = ctrl.store().snapshot("main").unwrap();
        let NodeContent::Vector { strokes, .. } = &snap.node(vec_id).unwrap().content else {
            panic!("expected vector layer");
        };
        assert_eq!(strokes.len(), 2);
    }
    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);

    // Click empty canvas to clear vector stroke selection, then ClearActiveLayer clears the whole layer.
    let [empty_x, empty_y] = ctrl.doc_to_screen(480.0, 480.0);
    ctrl.begin_pointer(empty_x, empty_y, 1.0, 90.0);
    ctrl.end_pointer();
    assert!(ctrl.view_model().selected_vector_stroke_ids.is_empty());
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::ClearActiveLayer),
        1280.0,
        800.0,
    );
    {
        let snap = ctrl.store().snapshot("main").unwrap();
        let NodeContent::Vector { strokes, .. } = &snap.node(vec_id).unwrap().content else {
            panic!("expected vector layer");
        };
        assert!(strokes.is_empty());
    }
    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);

    // 4. Continuous drag VectorIntersectionEraser erases across two arms in a single Undo step.
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorIntersectionEraser),
        1280.0,
        800.0,
    );
    ctrl.apply_action(
        StudioAction::SetVectorEraseMode(VectorEraseMode::UpToIntersection),
        1280.0,
        800.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(16.0), 1280.0, 800.0);
    let before_erase_snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: before_erase,
        ..
    } = &before_erase_snap.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer");
    };
    let [ex0, ey0] = ctrl.doc_to_screen(250.0, 150.0);
    let [ex1, ey1] = ctrl.doc_to_screen(200.0, 110.0);
    let [ex2, ey2] = ctrl.doc_to_screen(200.0, 320.0);
    ctrl.begin_pointer(ex0, ey0, 1.0, 100.0);
    ctrl.move_pointer(ex1, ey1, 1.0, 110.0);
    ctrl.end_pointer();

    let after_erase_snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: after_erase,
        ..
    } = &after_erase_snap.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer");
    };
    assert_ne!(after_erase, before_erase);
    assert_eq!(after_erase.len(), before_erase.len());
    // Horizontal right half and vertical top half were trimmed up to the (200, 150) intersection,
    // while uncrossed left/bottom halves and the third stroke survive.
    assert!(
        after_erase[0].points.iter().all(|p| p.x <= 201.0),
        "expected horizontal right half erased up to x=200, got {:?}",
        after_erase[0].points
    );
    assert!(
        after_erase[1].points.iter().all(|p| p.y >= 149.0),
        "expected vertical top half erased up to y=150, got {:?}",
        after_erase[1].points
    );

    // Single Undo restores all pre-drag strokes atomically.
    ctrl.apply_action(StudioAction::Undo, 1280.0, 800.0);
    let undone_snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: undone_strokes,
        ..
    } = &undone_snap.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer");
    };
    assert_eq!(undone_strokes, before_erase);

    // WholeStroke mode removes the entire bottom separate line in one dab.
    ctrl.apply_action(
        StudioAction::SetVectorEraseMode(VectorEraseMode::WholeStroke),
        1280.0,
        800.0,
    );
    ctrl.begin_pointer(ex2, ey2, 1.0, 120.0);
    ctrl.end_pointer();
    let whole_snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: whole_strokes,
        ..
    } = &whole_snap.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer");
    };
    assert_eq!(whole_strokes.len(), before_erase.len() - 1);
}

#[test]
fn m12_02_codex_round2_eroded_region_cache_feathered_replay_1px_compartment_redo_and_overlapping_shortcuts(
) {
    use saier_studio::controller::{SampleSourceMode, FILL_EXPAND_MAX_PX, FILL_EXPAND_MIN_PX};
    use saier_studio::keymap::{KeyChord, KeyCodeName};
    use saier_timelapse::{TrajectoryRecorder, TrajectoryReplayOptions};

    // 1. Narrow same-color region with negative expand_px caches source evaluation so dragging
    //    along the eroded channel does NOT re-run full flood fills repeatedly.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 256,
                height: 256,
            },
            1024.0,
            768.0,
        );
        let barrier_id = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::BinaryPen),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetRadius(1.0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1024.0, 768.0);
        // Leave an enclosed narrow 4px vertical corridor (x=99..=102, y=22..=218) between walls at x=97 and x=104.
        for (a, b) in [
            ([97.0, 20.0], [97.0, 220.0]),
            ([104.0, 20.0], [104.0, 220.0]),
            ([97.0, 20.0], [104.0, 20.0]),
            ([97.0, 220.0], [104.0, 220.0]),
        ] {
            let [x0, y0] = ctrl.doc_to_screen(a[0], a[1]);
            let [x1, y1] = ctrl.doc_to_screen(b[0], b[1]);
            ctrl.begin_pointer(x0, y0, 1.0, 1.0);
            ctrl.move_pointer(x1, y1, 1.0, 5.0);
            ctrl.end_pointer();
        }
        ctrl.apply_action(
            StudioAction::SetLayerSelectionSource(barrier_id, true),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::AddRasterLayer, 1024.0, 768.0);
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            1024.0,
            768.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::LineArt),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetFillCloseGap(0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetFillExpand(-3), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.9, 0.1, 0.1, 1.0]), 1024.0, 768.0);

        let before = ctrl.composite_committed_rgba().unwrap();
        let [sx0, sy0] = ctrl.doc_to_screen(100.0, 30.0);
        let [sx1, sy1] = ctrl.doc_to_screen(100.0, 190.0);
        ctrl.begin_pointer(sx0, sy0, 1.0, 10.0);
        assert_eq!(ctrl.drag_fill_eval_count_for_test(), 1);
        ctrl.move_pointer(sx1, sy1, 1.0, 20.0);
        assert_eq!(
            ctrl.drag_fill_eval_count_for_test(),
            1,
            "narrow eroded corridor must not re-run flood fill along evaluated source pixels"
        );
        ctrl.end_pointer();
        assert_eq!(ctrl.composite_committed_rgba().unwrap(), before);
    }

    // 2. Feathered selection bucket fill records fractional `mask_alpha_rle` and replays soft edges.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            800.0,
            600.0,
        );
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::SelectRect),
            800.0,
            600.0,
        );
        let [rx0, ry0] = ctrl.doc_to_screen(28.0, 28.0);
        let [rx1, ry1] = ctrl.doc_to_screen(100.0, 100.0);
        ctrl.begin_pointer(rx0, ry0, 1.0, 1.0);
        ctrl.move_pointer(rx1, ry1, 1.0, 5.0);
        ctrl.end_pointer();
        ctrl.apply_action(StudioAction::FeatherSelection(6), 800.0, 600.0);
        assert!(ctrl.view_model().has_selection);

        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            800.0,
            600.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::ActiveLayer),
            800.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::SetFillExpand(0), 800.0, 600.0);
        ctrl.apply_action(StudioAction::SetColor([0.1, 0.2, 0.95, 1.0]), 800.0, 600.0);
        let before = ctrl.composite_committed_rgba().unwrap();
        let [fx, fy] = ctrl.doc_to_screen(64.0, 64.0);
        ctrl.begin_pointer(fx, fy, 1.0, 10.0);
        ctrl.end_pointer();

        let fill_op = ctrl
            .trajectory_strokes_for_test()
            .iter()
            .rev()
            .find_map(|s| s.fill.as_ref())
            .expect("bucket fill should record");
        assert!(
            fill_op.mask_alpha_rle.is_some(),
            "feathered selection bucket fill must record fractional mask_alpha_rle"
        );

        let live = ctrl.composite_committed_rgba().unwrap();
        let mut rec = TrajectoryRecorder::new();
        rec.replace_strokes(ctrl.trajectory_strokes_for_test().to_vec());
        let replay = rec.render_replay_rgba_with_options(
            128,
            128,
            1.0,
            TrajectoryReplayOptions {
                paper_rgba: before[..4].try_into().unwrap(),
                show_cursor: false,
                include_hover: false,
                animate_fills: false,
            },
        );
        let edge_live = rgba_pixel_at(&live, 128, 28, 64);
        let edge_replay = rgba_pixel_at(&replay, 128, 28, 64);
        let center_replay = rgba_pixel_at(&replay, 128, 64, 64);
        let outside_replay = rgba_pixel_at(&replay, 128, 16, 64);
        let center_live = rgba_pixel_at(&live, 128, 64, 64);
        assert!(
            edge_live[2] > center_live[0] + 20 && edge_live[0] > 30 && edge_live[0] < 220,
            "expected feathered edge pixel blend, got {edge_live:?} vs center {center_live:?}"
        );
        assert!(
            edge_replay[0] > center_replay[0] + 40 && edge_replay[0] + 20 < outside_replay[0],
            "feathered bucket replay must preserve intermediate soft edge rather than hard edge: outside={outside_replay:?} edge={edge_replay:?} center={center_replay:?}"
        );
    }

    // 3. Fast single-move drag fill across a 1px-wide enclosed vertical slot does not skip it.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 300,
                height: 128,
            },
            1024.0,
            768.0,
        );
        let barrier_id = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::BinaryPen),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetRadius(1.0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1024.0, 768.0);
        // With radius=1.0 (binary cutoff ~1.245px from pixel centers), walls centered at
        // x=148.5 and x=152.5 paint x={148,149} and x={151,152}, leaving an enclosed 1px-wide
        // open slot strictly at x=150 (y=22..=106).
        let segments = [
            ([148.5, 20.5], [148.5, 108.5]),
            ([152.5, 20.5], [152.5, 108.5]),
            ([148.5, 20.5], [152.5, 20.5]),
            ([148.5, 108.5], [152.5, 108.5]),
        ];
        for (a, b) in segments {
            let [x0, y0] = ctrl.doc_to_screen(a[0], a[1]);
            let [x1, y1] = ctrl.doc_to_screen(b[0], b[1]);
            ctrl.begin_pointer(x0, y0, 1.0, 1.0);
            ctrl.move_pointer(x1, y1, 1.0, 5.0);
            ctrl.end_pointer();
        }
        let pre_slot = ctrl.composite_committed_rgba().unwrap();
        assert!(rgba_pixel_at(&pre_slot, 300, 149, 64)[0] < 40);
        assert!(rgba_pixel_at(&pre_slot, 300, 150, 64)[0] > 200);
        assert!(rgba_pixel_at(&pre_slot, 300, 151, 64)[0] < 40);
        ctrl.apply_action(
            StudioAction::SetLayerSelectionSource(barrier_id, true),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::AddRasterLayer, 1024.0, 768.0);
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            1024.0,
            768.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::LineArt),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetFillCloseGap(0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetFillExpand(0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.95, 0.1, 0.1, 1.0]), 1024.0, 768.0);

        let [x0, y0] = ctrl.doc_to_screen(10.0, 64.0);
        let [x1, y1] = ctrl.doc_to_screen(290.0, 64.0);
        ctrl.begin_pointer(x0, y0, 1.0, 10.0);
        ctrl.move_pointer(x1, y1, 1.0, 20.0);
        ctrl.end_pointer();

        let after = ctrl.composite_committed_rgba().unwrap();
        let slot_px = rgba_pixel_at(&after, 300, 150, 64);
        assert!(
            slot_px[0] > 200 && slot_px[1] < 120 && slot_px[2] < 120,
            "expected 1px slot x=150 to be filled by single continuous drag, got {slot_px:?}"
        );
    }

    // 4. Empty-stack Redo mid-brush-stroke does not drop `drawing_active`; pointer_end still commits.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            800.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
        let before = ctrl.composite_committed_rgba().unwrap();
        let [p0x, p0y] = ctrl.doc_to_screen(20.0, 64.0);
        let [p1x, p1y] = ctrl.doc_to_screen(100.0, 64.0);
        ctrl.begin_pointer(p0x, p0y, 1.0, 10.0);
        ctrl.move_pointer(p1x, p1y, 1.0, 20.0);
        ctrl.apply_action(StudioAction::Redo, 800.0, 600.0);
        assert!(
            ctrl.is_drawing(),
            "Redo with no drag-fill/vector-erase session must not clear brush drawing_active"
        );
        ctrl.end_pointer();
        assert_ne!(ctrl.composite_committed_rgba().unwrap(), before);
    }

    // 5. Overlapping spring-loaded shortcuts: hold E (Eraser), tap C (TransparentColor), release E -> Pen.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1280.0, 800.0);
        assert_eq!(ctrl.view_model().tool, ActiveTool::Pen);
        assert!(!ctrl.view_model().transparent_erase_mode);

        assert!(ctrl.handle_key_down_chord(KeyChord::plain(KeyCodeName::E), 100, 1280.0, 800.0));
        assert_eq!(ctrl.view_model().tool, ActiveTool::Eraser);

        assert!(ctrl.handle_key_down_chord(KeyChord::plain(KeyCodeName::C), 200, 1280.0, 800.0));
        assert!(ctrl.view_model().transparent_erase_mode);
        assert!(!ctrl.handle_key_up_code(KeyCodeName::C, 250));
        assert!(ctrl.view_model().transparent_erase_mode);

        assert!(ctrl.handle_key_up_code(KeyCodeName::E, 500));
        assert_eq!(
            ctrl.view_model().tool,
            ActiveTool::Pen,
            "tapping C while holding E must not lose Pen restoration"
        );
        assert!(ctrl.view_model().transparent_erase_mode);
    }

    // 6. Bucket expand range matches UI slider (-16..=16) and PSD export warns on effect groups.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 64,
                height: 64,
            },
            800.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::SetFillExpand(-16), 800.0, 600.0);
        assert_eq!(ctrl.view_model().fill_expand_px, FILL_EXPAND_MIN_PX);
        ctrl.apply_action(StudioAction::SetFillExpand(16), 800.0, 600.0);
        assert_eq!(ctrl.view_model().fill_expand_px, FILL_EXPAND_MAX_PX);
        ctrl.apply_action(StudioAction::SetFillExpand(99), 800.0, 600.0);
        assert_eq!(ctrl.view_model().fill_expand_px, FILL_EXPAND_MAX_PX);

        ctrl.apply_action(StudioAction::AddGroupLayer, 800.0, 600.0);
        let gid = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(StudioAction::AddRasterLayer, 800.0, 600.0);
        let vis_cid = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(
            StudioAction::MoveLayerIntoGroup {
                layer_id: vis_cid,
                group_id: gid,
            },
            800.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::AddRasterLayer, 800.0, 600.0);
        let hid_cid = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(
            StudioAction::MoveLayerIntoGroup {
                layer_id: hid_cid,
                group_id: gid,
            },
            800.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::SetLayerVisible(hid_cid, false), 800.0, 600.0);
        ctrl.apply_action(
            StudioAction::SetLayerWatercolorFringe {
                id: gid,
                fringe: 0.6,
            },
            800.0,
            600.0,
        );
        let vm = ctrl.view_model();
        assert_eq!(vm.psd_export_warnings.len(), 1);
        let psd_path =
            std::env::temp_dir().join(format!("saier_ctrl_psd_warn_{}.psd", std::process::id()));
        ctrl.apply_action(StudioAction::ExportPsdTo(psd_path.clone()), 800.0, 600.0);
        let _ = std::fs::remove_file(&psd_path);
        let status = ctrl.view_model().status_message;
        assert!(
            status.contains("警告") || status.contains("Warning"),
            "status message should surface lossy flattened-group warning: {status}"
        );
    }
}

#[test]
fn m12_03_import_sai2_applies_fringe_radius_paper_texture_and_standalone_selection_layer() {
    fn build_layr(
        id: u32,
        kind: &[u8; 4],
        tile_w: u32,
        tile_h: u32,
        flags: u32,
        name: &str,
        extra: &[([u8; 4], Vec<u8>)],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"layr");
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&tile_w.to_le_bytes());
        out.extend_from_slice(&tile_h.to_le_bytes());
        out.extend_from_slice(b"norm");
        out.extend_from_slice(&100u32.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        let utf16: Vec<u16> = name.encode_utf16().collect();
        let mut name_val = Vec::with_capacity(2 + utf16.len() * 2);
        name_val.extend_from_slice(&(utf16.len() as u16).to_le_bytes());
        for cu in utf16 {
            name_val.extend_from_slice(&cu.to_le_bytes());
        }
        out.extend_from_slice(b"name");
        out.extend_from_slice(&(name_val.len() as u32).to_le_bytes());
        out.extend_from_slice(&name_val);
        for (tag, val) in extra {
            out.extend_from_slice(tag);
            out.extend_from_slice(&(val.len() as u32).to_le_bytes());
            out.extend_from_slice(val);
        }
        out.extend_from_slice(&0u32.to_le_bytes());
        out
    }

    let solid_4ch_dpcm = |b: u16, g: u16, r: u16, a: u16| -> Vec<u8> {
        let mut row = Vec::from([0xffu8, 0x50u8]);
        for ch in [b, g, r, a] {
            row.extend_from_slice(&ch.to_le_bytes());
        }
        row.extend_from_slice(&[0xffu8, 0xf1u8]);
        let mut out = b"dpcm".to_vec();
        out.extend_from_slice(&(row.len() as u32).to_le_bytes());
        out.extend_from_slice(&row);
        out
    };
    let solid_1ch_dpcm = |density: u16| -> Vec<u8> {
        let mut row = Vec::from([0xffu8, 0x50u8]);
        row.extend_from_slice(&density.to_le_bytes());
        row.extend_from_slice(&[0xffu8, 0xf1u8]);
        let mut out = b"dpcm".to_vec();
        out.extend_from_slice(&(row.len() as u32).to_le_bytes());
        out.extend_from_slice(&row);
        out
    };

    let mut texp = Vec::new();
    texp.extend_from_slice(&120u32.to_le_bytes());
    texp.extend_from_slice(&55u32.to_le_bytes());

    // SAI2 `layr` entries are stored top-to-bottom: put `sel ` ABOVE `Paint`.
    let sel_layr = build_layr(1, b"sel ", 1, 1, 0x0001_0000, "TopSelection", &[]);
    let paint_layr = build_layr(
        2,
        b"norm",
        1,
        1,
        0x0001_0000,
        "PaintLayer",
        &[
            (*b"frng", vec![1, 70, 7]),
            (*b"texn", b"Canvas".to_vec()),
            (*b"texp", texp),
        ],
    );
    let sel_mpix = solid_1ch_dpcm(0x4000);
    let paint_lpix = solid_4ch_dpcm(0, 0, 0x4000, 0x4000);

    let chunks: [([u8; 4], u32, Vec<u8>); 4] = [
        (*b"layr", 1, sel_layr),
        (*b"mpix", 1, sel_mpix),
        (*b"layr", 2, paint_layr),
        (*b"lpix", 2, paint_lpix),
    ];
    let table_len = chunks.len() * 16;
    let mut cur = 64 + table_len;
    let mut offsets = Vec::with_capacity(chunks.len());
    for (_, _, payload) in &chunks {
        offsets.push(cur as u64);
        cur += payload.len();
    }
    let mut sai2 = Vec::with_capacity(cur);
    sai2.extend_from_slice(b"SAI-CANVAS-TYPE0");
    sai2.extend_from_slice(&[0x00, 0x00, 0x03, 0x00]);
    sai2.extend_from_slice(&128u32.to_le_bytes());
    sai2.extend_from_slice(&128u32.to_le_bytes());
    sai2.extend_from_slice(&0u32.to_le_bytes());
    sai2.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    sai2.extend_from_slice(&2u32.to_le_bytes());
    sai2.extend_from_slice(&[0u8; 16]);
    sai2.extend_from_slice(&0xff808080u32.to_le_bytes());
    sai2.extend_from_slice(b"norm");
    for (i, (tag, oid, _)) in chunks.iter().enumerate() {
        sai2.extend_from_slice(tag);
        sai2.extend_from_slice(&oid.to_le_bytes());
        sai2.extend_from_slice(&offsets[i].to_le_bytes());
    }
    for (_, _, payload) in chunks {
        sai2.extend_from_slice(&payload);
    }

    let tmp = std::env::temp_dir().join(format!("saier-m12-03-ctrl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let sai2_path = tmp.join("m12_03_parity.sai2");
    std::fs::write(&sai2_path, &sai2).unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::ImportSai2From(sai2_path), 1440.0, 900.0);
    let _ = std::fs::remove_dir_all(&tmp);

    let vm = ctrl.view_model();
    let active = vm.active_layer.expect("active layer after SAI2 import");
    assert_eq!(active.name, "PaintLayer");
    assert!((active.watercolor_fringe - 0.7).abs() < 1e-4);
    assert!((active.watercolor_fringe_radius - 7.0).abs() < 1e-4);
    assert_eq!(
        active.paper_texture.as_ref().map(|t| t.kind.as_str()),
        Some("canvas")
    );
    assert!(vm.has_selection);
    assert!(vm
        .layers
        .iter()
        .any(|l| l.name == "TopSelection" && !l.visible && l.selection_source));

    let report = ctrl
        .last_sai2_import_report
        .as_ref()
        .expect("SAI2 import report");
    assert_eq!(report.imported_layer_count, 1);
    assert_eq!(report.imported_selection_layer_count, 1);
    assert!(!report.has_warnings());

    // Selection mask from standalone `sel ` layer restricts strokes to `[0..32, 0..32)`.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(4.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 1.0, 0.0, 1.0]), 1440.0, 900.0);
    let [in_x, in_y] = ctrl.doc_to_screen(10.0, 10.0);
    ctrl.begin_pointer(in_x, in_y, 1.0, 10.0);
    ctrl.end_pointer();
    let [out_x, out_y] = ctrl.doc_to_screen(80.0, 80.0);
    ctrl.begin_pointer(out_x, out_y, 1.0, 20.0);
    ctrl.end_pointer();
    let rgba = ctrl.composite_committed_rgba().unwrap();
    let px_in = rgba_pixel_at(&rgba, 128, 10, 10);
    let px_out = rgba_pixel_at(&rgba, 128, 80, 80);
    assert!(
        px_in[1] > 180,
        "stroke inside standalone sel mask [0..32) should paint green, got {px_in:?}"
    );
    assert_eq!(
        px_out[3], 0,
        "stroke outside standalone sel mask should be masked out, got {px_out:?}"
    );
}

#[test]
fn m12_03_codex_round3_feathered_deselect_batched_drag_click_outside_sel_and_badge_clear() {
    use saier_studio::controller::SampleSourceMode;
    use saier_studio::keymap::{KeyChord, KeyCodeName};
    use saier_timelapse::{TrajectoryRecorder, TrajectoryReplayOptions};

    // 1. Feathered selection bucket fill retains soft alpha coverage in trajectory even if Deselect
    //    runs before pointer release.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            800.0,
            600.0,
        );
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::SelectRect),
            800.0,
            600.0,
        );
        let [rx0, ry0] = ctrl.doc_to_screen(28.0, 28.0);
        let [rx1, ry1] = ctrl.doc_to_screen(100.0, 100.0);
        ctrl.begin_pointer(rx0, ry0, 1.0, 1.0);
        ctrl.move_pointer(rx1, ry1, 1.0, 5.0);
        ctrl.end_pointer();
        ctrl.apply_action(StudioAction::FeatherSelection(6), 800.0, 600.0);

        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            800.0,
            600.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::ActiveLayer),
            800.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::SetFillExpand(0), 800.0, 600.0);
        ctrl.apply_action(StudioAction::SetColor([0.1, 0.2, 0.95, 1.0]), 800.0, 600.0);
        let before = ctrl.composite_committed_rgba().unwrap();
        let [fx, fy] = ctrl.doc_to_screen(64.0, 64.0);
        ctrl.begin_pointer(fx, fy, 1.0, 10.0);
        // Deselect BEFORE pointer release!
        ctrl.apply_action(StudioAction::Deselect, 800.0, 600.0);
        assert!(!ctrl.view_model().has_selection);
        ctrl.end_pointer();

        let fill_op = ctrl
            .trajectory_strokes_for_test()
            .iter()
            .rev()
            .find_map(|s| s.fill.as_ref())
            .expect("bucket fill after pre-release deselect should still record");
        assert!(
            fill_op.mask_alpha_rle.is_some(),
            "recorded per-pixel coverage must not read cleared selection at release"
        );
        let mut rec = TrajectoryRecorder::new();
        rec.replace_strokes(ctrl.trajectory_strokes_for_test().to_vec());
        let replay = rec.render_replay_rgba_with_options(
            128,
            128,
            1.0,
            TrajectoryReplayOptions {
                paper_rgba: before[..4].try_into().unwrap(),
                show_cursor: false,
                include_hover: false,
                animate_fills: false,
            },
        );
        let edge_replay = rgba_pixel_at(&replay, 128, 28, 64);
        let center_replay = rgba_pixel_at(&replay, 128, 64, 64);
        let outside_replay = rgba_pixel_at(&replay, 128, 16, 64);
        assert!(
            edge_replay[0] > center_replay[0] + 40 && edge_replay[0] + 20 < outside_replay[0],
            "replay must keep feathered soft edge even after mid-fill deselect: outside={outside_replay:?} edge={edge_replay:?} center={center_replay:?}"
        );
    }

    // 2. Fast drag across 40 disconnected narrow compartments batches into a single flood-fill scan
    //    while filling every crossed compartment cleanly.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 400,
                height: 64,
            },
            1024.0,
            768.0,
        );
        let line_id = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::BinaryPen),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetRadius(0.6), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1024.0, 768.0);
        // Vertical 1px walls every 8px from x=20 to x=340, capped top & bottom.
        for i in 0..=40 {
            let x = 20.5 + (i as f32) * 8.0;
            let [x0, y0] = ctrl.doc_to_screen(x, 8.5);
            let [x1, y1] = ctrl.doc_to_screen(x, 56.5);
            ctrl.begin_pointer(x0, y0, 1.0, (i as f64) * 2.0 + 1.0);
            ctrl.move_pointer(x1, y1, 1.0, (i as f64) * 2.0 + 2.0);
            ctrl.end_pointer();
        }
        for y in [8.5f32, 56.5] {
            let [x0, y0] = ctrl.doc_to_screen(20.5, y);
            let [x1, y1] = ctrl.doc_to_screen(340.5, y);
            ctrl.begin_pointer(x0, y0, 1.0, 200.0);
            ctrl.move_pointer(x1, y1, 1.0, 202.0);
            ctrl.end_pointer();
        }

        ctrl.apply_action(
            StudioAction::SetLayerSelectionSource(line_id, true),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::AddRasterLayer, 1024.0, 768.0);
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            1024.0,
            768.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::LineArt),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetFillCloseGap(0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetFillExpand(0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.95, 0.1, 0.1, 1.0]), 1024.0, 768.0);

        let [sx, sy] = ctrl.doc_to_screen(24.0, 32.0);
        let [ex, ey] = ctrl.doc_to_screen(336.0, 32.0);
        ctrl.begin_pointer(sx, sy, 1.0, 300.0);
        let evals_before_move = ctrl.drag_fill_eval_count_for_test();
        ctrl.move_pointer(ex, ey, 1.0, 310.0);
        let evals_after_move = ctrl.drag_fill_eval_count_for_test();
        ctrl.end_pointer();

        assert_eq!(
            evals_after_move - evals_before_move,
            1,
            "crossing 40 compartments in one move_pointer must batch into 1 flood-fill evaluation"
        );
        let rgba = ctrl.composite_committed_rgba().unwrap();
        for i in 0..40 {
            let cx = 24 + i * 8;
            let px = rgba_pixel_at(&rgba, 400, cx, 32);
            assert!(
                px[0] > 200 && px[1] < 120,
                "compartment {i} (x={cx}) should be red-filled, got {px:?}"
            );
        }
    }

    // 3. Initial bucket click outside an active selection still floods connected regions into the
    //    selection and clips paint strictly to the selection.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            800.0,
            600.0,
        );
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::SelectRect),
            800.0,
            600.0,
        );
        let [rx0, ry0] = ctrl.doc_to_screen(48.0, 48.0);
        let [rx1, ry1] = ctrl.doc_to_screen(80.0, 80.0);
        ctrl.begin_pointer(rx0, ry0, 1.0, 1.0);
        ctrl.move_pointer(rx1, ry1, 1.0, 5.0);
        ctrl.end_pointer();

        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            800.0,
            600.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::ActiveLayer),
            800.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::SetFillExpand(0), 800.0, 600.0);
        ctrl.apply_action(StudioAction::SetColor([0.1, 0.85, 0.2, 1.0]), 800.0, 600.0);

        // Click at (16, 16), well outside the [48..80] selection, in the shared transparent fill.
        let [cx, cy] = ctrl.doc_to_screen(16.0, 16.0);
        ctrl.begin_pointer(cx, cy, 1.0, 20.0);
        ctrl.end_pointer();

        let rgba = ctrl.composite_committed_rgba().unwrap();
        let px_in = rgba_pixel_at(&rgba, 128, 64, 64);
        let px_out = rgba_pixel_at(&rgba, 128, 16, 16);
        assert!(
            px_in[1] > 180 && px_in[0] < 100,
            "initial click outside selection must fill connected pixels inside selection: {px_in:?}"
        );
        assert!(
            px_out[0] > 230 && px_out[1] > 230 && px_out[2] > 230,
            "paint outside selection must remain clipped: {px_out:?}"
        );
    }

    // 4. Quick tap clears spring-loaded badge state even though the active tool doesn't change back.
    {
        let mut ctrl = StudioController::new();
        assert!(ctrl.handle_key_down_chord(KeyChord::plain(KeyCodeName::E), 100, 800.0, 600.0));
        assert!(ctrl.spring_loaded_badge_active());
        let had = ctrl.spring_loaded_badge_active();
        let reverted = ctrl.handle_key_up_code(KeyCodeName::E, 140);
        assert!(!reverted);
        assert!(had && !ctrl.spring_loaded_badge_active());
    }
}

#[test]
fn m12_02_codex_round4_sparse_vector_eraser_drag_hits_thin_stroke() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 1024,
            height: 256,
        },
        1200.0,
        400.0,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, 1200.0, 400.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1200.0, 400.0);
    ctrl.apply_action(StudioAction::SetRadius(1.0), 1200.0, 400.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1200.0, 400.0);

    let [lx0, ly0] = ctrl.doc_to_screen(512.0, 20.0);
    let [lx1, ly1] = ctrl.doc_to_screen(512.0, 220.0);
    ctrl.begin_pointer(lx0, ly0, 1.0, 1.0);
    ctrl.move_pointer(lx1, ly1, 1.0, 5.0);
    ctrl.end_pointer();

    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    let snap_before = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: before_strokes,
        ..
    } = &snap_before.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer");
    };
    assert_eq!(before_strokes.len(), 1);

    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorIntersectionEraser),
        1200.0,
        400.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(1.5), 1200.0, 400.0);
    ctrl.apply_action(
        StudioAction::SetVectorEraseMode(saier_brush::VectorEraseMode::WholeStroke),
        1200.0,
        400.0,
    );

    let [ex0, ey0] = ctrl.doc_to_screen(100.0, 128.0);
    let [ex1, ey1] = ctrl.doc_to_screen(900.0, 128.0);
    ctrl.begin_pointer(ex0, ey0, 1.0, 10.0);
    ctrl.move_pointer(ex1, ey1, 1.0, 12.0);
    ctrl.end_pointer();

    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    let snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &snap.node(vec_id).unwrap().content else {
        panic!("expected vector layer");
    };
    assert!(strokes.is_empty());
}

#[test]
fn free_transform_takes_modal_priority_over_active_vector_curve() {
    use saier_studio::keymap::{KeyChord, KeyCodeName};

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);

    // Draw one committed stroke so Free Transform has content on the vector layer.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    let [sx0, sy0] = ctrl.doc_to_screen(80.0, 80.0);
    let [sx1, sy1] = ctrl.doc_to_screen(180.0, 80.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 1.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 5.0);
    assert!(
        !ctrl.view_model().has_active_vector_curve,
        "freehand vector preview must not set has_active_vector_curve"
    );
    ctrl.end_pointer();

    // Start an unfinished vector curve (2 control points).
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorCurve),
        800.0,
        600.0,
    );
    let [cx0, cy0] = ctrl.doc_to_screen(100.0, 200.0);
    let [cx1, cy1] = ctrl.doc_to_screen(220.0, 200.0);
    ctrl.begin_pointer(cx0, cy0, 1.0, 10.0);
    ctrl.end_pointer();
    ctrl.begin_pointer(cx1, cy1, 1.0, 20.0);
    ctrl.end_pointer();
    assert!(ctrl.view_model().has_active_vector_curve);

    // Activate Free Transform while the unfinished curve is present.
    ctrl.apply_action(StudioAction::BeginFreeTransform, 800.0, 600.0);
    let vm = ctrl.view_model();
    assert!(vm.free_transform_active);
    assert!(vm.has_active_vector_curve);

    // Escape prioritizes Free Transform first and keeps the active vector curve intact.
    assert!(ctrl.handle_key_chord(KeyChord::plain(KeyCodeName::Escape), 800.0, 600.0));
    let vm = ctrl.view_model();
    assert!(!vm.free_transform_active);
    assert!(vm.has_active_vector_curve);

    // Re-enter Free Transform; Enter prioritizes committing Free Transform first.
    ctrl.apply_action(StudioAction::BeginFreeTransform, 800.0, 600.0);
    assert!(ctrl.view_model().free_transform_active);
    assert!(ctrl.handle_key_chord(KeyChord::plain(KeyCodeName::Enter), 800.0, 600.0));
    let vm = ctrl.view_model();
    assert!(!vm.free_transform_active);
    assert!(vm.has_active_vector_curve);

    // Second Enter commits the vector curve now that Free Transform is gone.
    assert!(ctrl.handle_key_chord(KeyChord::plain(KeyCodeName::Enter), 800.0, 600.0));
    assert!(!ctrl.view_model().has_active_vector_curve);
}

#[test]
fn vector_layer_clear_respects_active_pixel_selection() {
    use saier_studio::keymap::{KeyChord, KeyCodeName};

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;

    // Draw two horizontal strokes at y=80 and y=300 using VectorCurve -> Commit so IDs are clean.
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorCurve),
        800.0,
        600.0,
    );
    for y in [80.0_f32, 300.0] {
        let [a0x, a0y] = ctrl.doc_to_screen(60.0, y);
        let [a1x, a1y] = ctrl.doc_to_screen(180.0, y);
        ctrl.begin_pointer(a0x, a0y, 1.0, 1.0);
        ctrl.end_pointer();
        ctrl.begin_pointer(a1x, a1y, 1.0, 2.0);
        ctrl.end_pointer();
        ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 800.0, 600.0);
    }
    ctrl.apply_action(StudioAction::ClearVectorStrokeSelection, 800.0, 600.0);

    // Create a marquee selection covering only stroke 1 (y=40..120), with no vector path selected.
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectRect),
        800.0,
        600.0,
    );
    let [sx0, sy0] = ctrl.doc_to_screen(40.0, 40.0);
    let [sx1, sy1] = ctrl.doc_to_screen(220.0, 120.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 10.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 15.0);
    ctrl.end_pointer();
    assert!(ctrl.view_model().has_selection);

    // Pressing Delete / Backspace with a pixel selection must NOT clear unrelated vector strokes.
    assert!(ctrl.handle_key_chord(KeyChord::plain(KeyCodeName::Delete), 800.0, 600.0));
    let snap_after_sel_del = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &snap_after_sel_del.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer");
    };
    assert_eq!(strokes.len(), 2);

    // After deselecting, ClearLayer clears the vector layer completely.
    ctrl.apply_action(StudioAction::Deselect, 800.0, 600.0);
    assert!(ctrl.handle_key_chord(KeyChord::plain(KeyCodeName::Delete), 800.0, 600.0));
    let snap_after_clear = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &snap_after_clear.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer");
    };
    assert!(strokes.is_empty());
}

#[test]
fn vector_path_selection_is_scoped_to_owning_layer_across_multi_select() {
    use saier_studio::keymap::{KeyChord, KeyCodeName};

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        800.0,
        600.0,
    );

    // Vector Layer A with one stroke (id = 1 in a fresh canvas? Or any id `sid_a`).
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let layer_a = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorCurve),
        800.0,
        600.0,
    );
    let [a0x, a0y] = ctrl.doc_to_screen(50.0, 100.0);
    let [a1x, a1y] = ctrl.doc_to_screen(180.0, 100.0);
    ctrl.begin_pointer(a0x, a0y, 1.0, 1.0);
    ctrl.end_pointer();
    ctrl.begin_pointer(a1x, a1y, 1.0, 2.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 800.0, 600.0);
    let sid_a = match &ctrl
        .store()
        .snapshot("main")
        .unwrap()
        .node(layer_a)
        .unwrap()
        .content
    {
        NodeContent::Vector { strokes, .. } => strokes[0].id,
        _ => panic!("expected vector layer A"),
    };

    // Vector Layer B with one stroke (`sid_b`).
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let layer_b = ctrl.view_model().active_layer.unwrap().id;
    let [b0x, b0y] = ctrl.doc_to_screen(50.0, 220.0);
    let [b1x, b1y] = ctrl.doc_to_screen(180.0, 220.0);
    ctrl.begin_pointer(b0x, b0y, 1.0, 5.0);
    ctrl.end_pointer();
    ctrl.begin_pointer(b1x, b1y, 1.0, 6.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 800.0, 600.0);
    let sid_b = match &ctrl
        .store()
        .snapshot("main")
        .unwrap()
        .node(layer_b)
        .unwrap()
        .content
    {
        NodeContent::Vector { strokes, .. } => strokes[0].id,
        _ => panic!("expected vector layer B"),
    };

    // Select Layer A and select `sid_a`.
    ctrl.apply_action(StudioAction::SelectLayer(layer_a), 800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SelectVectorStroke {
            stroke_id: sid_a,
            additive: false,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().selected_vector_stroke_ids, vec![sid_a]);

    // Shift-click / multi-select Layer B so active_layer becomes Layer B.
    ctrl.apply_action(
        StudioAction::SelectLayerMulti {
            id: layer_b,
            additive: false,
            range: true,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().active_layer.unwrap().id, layer_b);
    assert!(ctrl.view_model().selected_vector_stroke_ids.is_empty());

    // Narrow selection to Layer B, select `sid_b` on B, then Ctrl-click Layer A to add A and switch active layer.
    ctrl.apply_action(StudioAction::SelectLayer(layer_b), 800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SelectVectorStroke {
            stroke_id: sid_b,
            additive: false,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().selected_vector_stroke_ids, vec![sid_b]);
    ctrl.apply_action(
        StudioAction::SelectLayerMulti {
            id: layer_a,
            additive: true,
            range: false,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().active_layer.unwrap().id, layer_a);
    assert!(ctrl.view_model().selected_vector_stroke_ids.is_empty());

    // Select `sid_a` on A, then Ctrl-click A off to switch back to B and verify vector selection clears.
    ctrl.apply_action(
        StudioAction::SelectVectorStroke {
            stroke_id: sid_a,
            additive: false,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().selected_vector_stroke_ids, vec![sid_a]);
    ctrl.apply_action(
        StudioAction::SelectLayerMulti {
            id: layer_a,
            additive: true,
            range: false,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().active_layer.unwrap().id, layer_b);
    assert!(ctrl.view_model().selected_vector_stroke_ids.is_empty());

    // Switch back to Layer A with additive multi-select and verify Delete on A does not touch Layer B's stroke.
    ctrl.apply_action(
        StudioAction::SelectLayerMulti {
            id: layer_a,
            additive: true,
            range: false,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().active_layer.unwrap().id, layer_a);
    assert!(ctrl.view_model().selected_vector_stroke_ids.is_empty());
    assert!(ctrl.handle_key_chord(KeyChord::plain(KeyCodeName::Delete), 800.0, 600.0));
    let snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: sb, .. } = &snap.node(layer_b).unwrap().content else {
        panic!("expected vector layer B");
    };
    assert_eq!(
        sb.len(),
        1,
        "Layer B's stroke must remain untouched when deleting on Layer A"
    );
}

#[test]
fn vector_erase_preview_invalidates_bowed_catmull_rom_curve_tiles() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SetRadius(2.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorCurve),
        800.0,
        600.0,
    );

    // All 4 control anchors sit below y=256 (in tile row ty=1), while the Catmull-Rom belly bows
    // well upward across y=256 into tile (0, 0).
    for (idx, (ax, ay)) in [
        (100.0_f32, 340.0_f32),
        (130.0, 260.0),
        (190.0, 260.0),
        (220.0, 340.0),
    ]
    .into_iter()
    .enumerate()
    {
        let [sx, sy] = ctrl.doc_to_screen(ax, ay);
        ctrl.begin_pointer(sx, sy, 1.0, (idx as f64) + 1.0);
        ctrl.end_pointer();
    }
    ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 800.0, 600.0);

    let snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &snap.node(vec_id).unwrap().content else {
        panic!("expected vector layer");
    };
    let samples = saier_brush::evaluate_vector_stroke_samples(&strokes[0].points, 6);
    let belly_mid = &samples[samples.len() / 2];
    assert!(
        belly_mid.y < 252.0,
        "expected bowed Catmull-Rom belly inside tile (0,0), got y={}",
        belly_mid.y
    );

    let committed = ctrl.composite_committed_rgba().unwrap();
    let bx = belly_mid.x.round() as u32;
    let by = belly_mid.y.round() as u32;
    assert!(
        rgba_pixel_at(&committed, 512, bx, by)[0] < 40,
        "expected bowed curve painted at ({bx}, {by}) inside tile (0,0)"
    );

    // Drain any queued dirty rects, then start a WholeStroke vector erase without ending the stroke.
    let _ = ctrl.flush_live_dirty_rects();
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorIntersectionEraser),
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SetVectorEraseMode(saier_brush::VectorEraseMode::WholeStroke),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(8.0), 800.0, 600.0);
    let [ex, ey] = ctrl.doc_to_screen(belly_mid.x, belly_mid.y);
    ctrl.begin_pointer(ex, ey, 1.0, 20.0);

    let dirty_rects = ctrl.flush_live_dirty_rects();
    let cleared_tile00 = dirty_rects.iter().any(|(rect, rgba)| {
        bx >= rect.x
            && bx < rect.x + rect.width
            && by >= rect.y
            && by < rect.y + rect.height
            && rgba_pixel_at(rgba, rect.width, bx - rect.x, by - rect.y)[0] > 230
    });
    assert!(
        cleared_tile00,
        "live vector erase preview must invalidate and clear bowed belly tile (0,0) before pen-up; dirty_rects={:?}",
        dirty_rects.iter().map(|(r, _)| *r).collect::<Vec<_>>()
    );
    ctrl.end_pointer();
}

#[test]
fn disabled_timelapse_skips_flood_fill_recording_while_preserving_wave() {
    use saier_studio::controller::SampleSourceMode;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        800.0,
        600.0,
    );
    assert!(ctrl.view_model().timelapse_recording);
    ctrl.apply_action(StudioAction::ToggleTimelapseRecording, 800.0, 600.0);
    assert!(!ctrl.view_model().timelapse_recording);

    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SetFillSampleMode(SampleSourceMode::ActiveLayer),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetColor([0.1, 0.4, 0.9, 1.0]), 800.0, 600.0);

    // 1. Single click still starts the live fill wave even with timelapse disabled.
    let [fx, fy] = ctrl.doc_to_screen(64.0, 64.0);
    ctrl.begin_pointer(fx, fy, 1.0, 10.0);
    ctrl.end_pointer();
    assert!(
        ctrl.has_active_fill_spread(),
        "single-click flood fill wave must stay independent of timelapse toggle"
    );
    assert!(ctrl.trajectory_strokes_for_test().is_empty());

    // 2. Feathered drag fill with timelapse disabled commits cleanly with 0 trajectory events.
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectRect),
        800.0,
        600.0,
    );
    let [sx0, sy0] = ctrl.doc_to_screen(16.0, 16.0);
    let [sx1, sy1] = ctrl.doc_to_screen(112.0, 112.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 15.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 18.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::FeatherSelection(4), 800.0, 600.0);

    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetColor([0.9, 0.02, 0.02, 1.0]), 800.0, 600.0);
    let [dx0, dy0] = ctrl.doc_to_screen(24.0, 24.0);
    let [dx1, dy1] = ctrl.doc_to_screen(100.0, 100.0);
    ctrl.begin_pointer(dx0, dy0, 1.0, 20.0);
    ctrl.move_pointer(dx1, dy1, 1.0, 30.0);
    ctrl.end_pointer();

    assert!(ctrl.trajectory_strokes_for_test().is_empty());
    let rgba = ctrl.composite_committed_rgba().unwrap();
    let px = rgba_pixel_at(&rgba, 128, 64, 64);
    assert!(
        px[0] > 200 && px[2] < 80,
        "expected red fill committed: {px:?}"
    );
}

#[test]
fn empty_redo_preserves_in_progress_cpu_wet_stroke() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Watercolor),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(16.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([0.05, 0.25, 0.9, 1.0]), 800.0, 600.0);
    let [s0x, s0y] = ctrl.doc_to_screen(24.0, 64.0);
    let [s1x, s1y] = ctrl.doc_to_screen(56.0, 64.0);
    let [s2x, s2y] = ctrl.doc_to_screen(96.0, 64.0);
    ctrl.begin_pointer(s0x, s0y, 0.9, 0.0);
    ctrl.move_pointer(s1x, s1y, 0.9, 12.0);
    assert!(ctrl.has_live_dirty());

    // Redo with empty stack must not wipe active wet buffers or drawing state.
    ctrl.apply_action(StudioAction::Redo, 800.0, 600.0);
    ctrl.move_pointer(s2x, s2y, 0.9, 24.0);
    ctrl.end_pointer();

    let rgba = ctrl.composite_committed_rgba().unwrap();
    let px_mid = rgba_pixel_at(&rgba, 128, 56, 64);
    let px_end = rgba_pixel_at(&rgba, 128, 92, 64);
    assert!(
        px_mid[2] > 200 && u16::from(px_mid[0]) + 60 < u16::from(px_mid[2]),
        "expected mid-stroke watercolor pixel preserved after empty Redo: {px_mid:?}"
    );
    assert!(
        px_end[2] > 200 && u16::from(px_end[0]) + 60 < u16::from(px_end[2]),
        "expected continued watercolor stroke committed after empty Redo: {px_end:?}"
    );
}

#[test]
fn vector_binary_pen_preset_renders_strictly_binary_pixels() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SetRadius(2.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorCurve),
        800.0,
        600.0,
    );

    let [p0x, p0y] = ctrl.doc_to_screen(20.0, 20.0);
    let [p1x, p1y] = ctrl.doc_to_screen(100.0, 88.0);
    ctrl.begin_pointer(p0x, p0y, 0.9, 1.0);
    ctrl.end_pointer();
    ctrl.begin_pointer(p1x, p1y, 0.9, 2.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 800.0, 600.0);

    let sid = match &ctrl
        .store()
        .snapshot("main")
        .unwrap()
        .node(vec_id)
        .unwrap()
        .content
    {
        NodeContent::Vector { strokes, .. } => strokes[0].id,
        _ => panic!("expected vector layer"),
    };
    ctrl.apply_action(
        StudioAction::SelectVectorStroke {
            stroke_id: sid,
            additive: false,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SetSelectedVectorStrokesBrushPreset("binary_pen".to_owned()),
        800.0,
        600.0,
    );
    assert_eq!(
        ctrl.view_model().selected_vector_stroke_preset.as_deref(),
        Some("binary_pen")
    );

    let snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { cached_tiles, .. } = &snap.node(vec_id).unwrap().content else {
        panic!("expected vector layer");
    };
    let mut painted_pixels = 0usize;
    for &tid in cached_tiles.values() {
        let tile = ctrl.store().pool().get(tid).unwrap();
        for &px in tile.as_pixels() {
            assert!(
                px[3] == 0 || px[3] == u16::MAX,
                "binary_pen vector stroke must emit zero anti-aliasing; got alpha {}",
                px[3]
            );
            if px[3] == u16::MAX {
                painted_pixels += 1;
            }
        }
    }
    assert!(
        painted_pixels > 0,
        "expected painted pixels on binary_pen vector stroke"
    );
}

#[test]
fn clear_active_layer_or_selection_deletes_only_selected_vector_strokes() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorCurve),
        800.0,
        600.0,
    );

    let [a0x, a0y] = ctrl.doc_to_screen(30.0, 40.0);
    let [a1x, a1y] = ctrl.doc_to_screen(120.0, 40.0);
    ctrl.begin_pointer(a0x, a0y, 1.0, 1.0);
    ctrl.end_pointer();
    ctrl.begin_pointer(a1x, a1y, 1.0, 2.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 800.0, 600.0);

    let [b0x, b0y] = ctrl.doc_to_screen(30.0, 160.0);
    let [b1x, b1y] = ctrl.doc_to_screen(120.0, 160.0);
    ctrl.begin_pointer(b0x, b0y, 1.0, 3.0);
    ctrl.end_pointer();
    ctrl.begin_pointer(b1x, b1y, 1.0, 4.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 800.0, 600.0);

    let snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &snap.node(vec_id).unwrap().content else {
        panic!("expected vector layer");
    };
    assert_eq!(strokes.len(), 2);
    let first_id = strokes[0].id;
    let second_id = strokes[1].id;

    ctrl.apply_action(
        StudioAction::SelectVectorStroke {
            stroke_id: first_id,
            additive: false,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::ClearActiveLayerOrSelection, 800.0, 600.0);

    let after_sel_clear = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes: rem, .. } = &after_sel_clear.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer");
    };
    assert_eq!(rem.len(), 1);
    assert_eq!(rem[0].id, second_id);

    // Explicit ClearLayer on the vector layer (with no pixel selection) still clears the full layer.
    ctrl.apply_action(StudioAction::ClearLayer(vec_id), 800.0, 600.0);
    let after_full_clear = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: empty_after,
        ..
    } = &after_full_clear.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer");
    };
    assert!(empty_after.is_empty());
}

#[test]
fn vector_erase_commit_failure_restores_preview_and_selection() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SetRadius(4.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorCurve),
        800.0,
        600.0,
    );

    let [p0x, p0y] = ctrl.doc_to_screen(20.0, 64.0);
    let [p1x, p1y] = ctrl.doc_to_screen(108.0, 64.0);
    ctrl.begin_pointer(p0x, p0y, 1.0, 1.0);
    ctrl.end_pointer();
    ctrl.begin_pointer(p1x, p1y, 1.0, 2.0);
    ctrl.end_pointer();
    ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 800.0, 600.0);

    let sid = match &ctrl
        .store()
        .snapshot("main")
        .unwrap()
        .node(vec_id)
        .unwrap()
        .content
    {
        NodeContent::Vector { strokes, .. } => strokes[0].id,
        _ => panic!("expected vector layer"),
    };
    ctrl.apply_action(
        StudioAction::SelectVectorStroke {
            stroke_id: sid,
            additive: false,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().selected_vector_stroke_ids, vec![sid]);
    let before_rgba = ctrl.composite_committed_rgba().unwrap();

    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorIntersectionEraser),
        800.0,
        600.0,
    );
    let [e0x, e0y] = ctrl.doc_to_screen(64.0, 56.0);
    let [e1x, e1y] = ctrl.doc_to_screen(64.0, 72.0);
    ctrl.begin_pointer(e0x, e0y, 1.0, 10.0);
    ctrl.move_pointer(e1x, e1y, 1.0, 20.0);
    assert!(
        ctrl.has_live_dirty(),
        "expected vector erase live preview to dirty tile before pen-up"
    );

    // Lock the layer mid-drag so commit on pointer-up must not mutate the document.
    ctrl.apply_action(StudioAction::SetLayerLocked(vec_id, true), 800.0, 600.0);
    ctrl.end_pointer();

    assert!(!ctrl.has_live_dirty());
    assert_eq!(ctrl.view_model().selected_vector_stroke_ids, vec![sid]);
    let after_rgba = ctrl.composite_committed_rgba().unwrap();
    assert_eq!(
        after_rgba, before_rgba,
        "failed vector erase commit must restore pre-erase committed canvas pixels"
    );
}

#[test]
fn vector_alt_delete_anchor_clears_or_rebases_selected_anchor() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorCurve),
        800.0,
        600.0,
    );

    for (idx, (ax, ay)) in [
        (30.0_f32, 60.0_f32),
        (90.0, 60.0),
        (150.0, 60.0),
        (210.0, 60.0),
    ]
    .into_iter()
    .enumerate()
    {
        let [sx, sy] = ctrl.doc_to_screen(ax, ay);
        ctrl.begin_pointer(sx, sy, 1.0, (idx + 1) as f64);
        ctrl.end_pointer();
    }
    ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 800.0, 600.0);

    let sid = match &ctrl
        .store()
        .snapshot("main")
        .unwrap()
        .node(vec_id)
        .unwrap()
        .content
    {
        NodeContent::Vector { strokes, .. } => strokes[0].id,
        _ => panic!("expected vector layer"),
    };

    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorEdit),
        800.0,
        600.0,
    );
    // Select anchor index 1.
    let [a1x, a1y] = ctrl.doc_to_screen(90.0, 60.0);
    ctrl.begin_pointer(a1x, a1y, 1.0, 10.0);
    ctrl.end_pointer();
    assert_eq!(ctrl.view_model().selected_vector_anchor, Some((sid, 1)));

    // Alt-click anchor 1 -> deletes anchor 1 and must clear `selected_vector_anchor`.
    ctrl.set_alt_held(true);
    ctrl.begin_pointer(a1x, a1y, 1.0, 12.0);
    ctrl.end_pointer();
    ctrl.set_alt_held(false);
    assert_eq!(ctrl.view_model().selected_vector_anchor, None);

    // Remaining anchors are at indices 0=(30,60), 1=(150,60), 2=(210,60).
    // Select anchor index 2, then Alt-click anchor 0 -> must rebase selected index from 2 to 1.
    let [a2x, a2y] = ctrl.doc_to_screen(210.0, 60.0);
    ctrl.begin_pointer(a2x, a2y, 1.0, 14.0);
    ctrl.end_pointer();
    assert_eq!(ctrl.view_model().selected_vector_anchor, Some((sid, 2)));

    let [a0x, a0y] = ctrl.doc_to_screen(30.0, 60.0);
    ctrl.set_alt_held(true);
    ctrl.begin_pointer(a0x, a0y, 1.0, 16.0);
    ctrl.end_pointer();
    ctrl.set_alt_held(false);
    assert_eq!(ctrl.view_model().selected_vector_anchor, Some((sid, 1)));
}

#[test]
fn drag_fill_negative_expand_across_working_windows_leaves_no_seam() {
    use saier_studio::controller::SampleSourceMode;

    for mode in [SampleSourceMode::ActiveLayer, SampleSourceMode::AllVisible] {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 3000,
                height: 128,
            },
            3000.0,
            600.0,
        );
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            3000.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::SetFillSampleMode(mode), 3000.0, 600.0);
        ctrl.apply_action(StudioAction::SetFillExpand(-16), 3000.0, 600.0);
        ctrl.apply_action(
            StudioAction::SetColor([0.9, 0.02, 0.02, 1.0]),
            3000.0,
            600.0,
        );

        let [s0x, s0y] = ctrl.doc_to_screen(100.0, 64.0);
        let [s1x, s1y] = ctrl.doc_to_screen(2500.0, 64.0);
        ctrl.begin_pointer(s0x, s0y, 1.0, 10.0);
        ctrl.move_pointer(s1x, s1y, 1.0, 20.0);
        ctrl.end_pointer();

        let rgba = ctrl.composite_committed_rgba().unwrap();
        for x in 2000..=2100u32 {
            let px = rgba_pixel_at(&rgba, 3000, x, 64);
            assert!(
                px[0] > 200 && px[2] < 80,
                "mode {mode:?} left unpainted seam pixel at x={x}: {px:?}"
            );
        }
    }
}

#[test]
fn drag_fill_negative_expand_respects_contrasting_boundary_just_outside_working_window() {
    use saier_studio::controller::SampleSourceMode;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 2400,
            height: 128,
        },
        2400.0,
        600.0,
    );
    // Paint a black vertical barrier wall at x=2050..2052 (2px outside the 2048px working window [0..2048)).
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::BinaryPen),
        2400.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(2.0), 2400.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 2400.0, 600.0);
    let [w0x, w0y] = ctrl.doc_to_screen(2051.0, 0.0);
    let [w1x, w1y] = ctrl.doc_to_screen(2051.0, 127.0);
    ctrl.begin_pointer(w0x, w0y, 1.0, 1.0);
    ctrl.move_pointer(w1x, w1y, 1.0, 2.0);
    ctrl.end_pointer();

    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        2400.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SetFillSampleMode(SampleSourceMode::ActiveLayer),
        2400.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetFillExpand(-6), 2400.0, 600.0);
    ctrl.apply_action(
        StudioAction::SetColor([0.9, 0.02, 0.02, 1.0]),
        2400.0,
        600.0,
    );

    let [sx, sy] = ctrl.doc_to_screen(100.0, 64.0);
    ctrl.begin_pointer(sx, sy, 1.0, 10.0);
    ctrl.end_pointer();

    let rgba = ctrl.composite_committed_rgba().unwrap();
    for x in [2044u32, 2045, 2046, 2047] {
        let px = rgba_pixel_at(&rgba, 2400, x, 64);
        assert!(
            px[0] > 235 && px[1] > 235 && px[2] > 235,
            "expected contracted fill near wall x=2050 to stay unfilled at x={x}, got {px:?}"
        );
    }
    let interior = rgba_pixel_at(&rgba, 2400, 2040, 64);
    assert!(
        interior[0] > 200 && interior[2] < 80,
        "expected interior x=2040 (>6px from wall) to be filled, got {interior:?}"
    );
}

#[test]
fn m12_04_controller_true_1px_binary_low_opacity_blur_smudge_pressure_and_sai2_pack() {
    use saier_studio::keymap::KeyCommand;

    // 1. Radius 0.5px, opacity 1%, and `[` key decrement down to 0.5px.
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 160,
            height: 160,
        },
        800.0,
        600.0,
    );
    ctrl.set_gpu_live_stroke_enabled(false);
    ctrl.apply_action(StudioAction::SetRadius(0.5), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetOpacity(0.01), 800.0, 600.0);
    assert!((ctrl.view_model().brush_radius - 0.5).abs() < 1e-4);
    assert!((ctrl.view_model().brush_opacity - 0.01).abs() < 1e-4);

    ctrl.apply_action(StudioAction::SetRadius(1.5), 800.0, 600.0);
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::BrushSizeDown),
        800.0,
        600.0,
    );
    assert!((ctrl.view_model().brush_radius - 1.0).abs() < 1e-4);
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::BrushSizeDown),
        800.0,
        600.0,
    );
    assert!((ctrl.view_model().brush_radius - 0.5).abs() < 1e-4);

    // 2. BinaryPen at 25% opacity and 1px diameter renders crisp ~25% alpha with zero AA fringe.
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::BinaryPen),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(0.5), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetOpacity(0.25), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
    let [bx, by] = ctrl.doc_to_screen(32.5, 32.5);
    ctrl.begin_pointer(bx, by, 1.0, 0.0);
    ctrl.end_pointer();
    let layer_id = ctrl.view_model().active_layer.unwrap().id;
    let snap = ctrl.store().snapshot("main").unwrap();
    let tid = snap
        .node(layer_id)
        .unwrap()
        .tiles()
        .unwrap()
        .get(&saier_scene::TileCoord { x: 0, y: 0 })
        .copied()
        .unwrap();
    let tile = ctrl.store().pool().get(tid).unwrap();
    let center_a = tile.get_pixel(32, 32)[3];
    let expected_a = saier_scene::f32_to_u16(0.25);
    assert!(
        (i32::from(center_a) - i32::from(expected_a)).abs() <= 64,
        "expected ~25% binary pixel alpha ({expected_a}), got {center_a}"
    );
    assert_eq!(tile.get_pixel(31, 32)[3], 0);
    assert_eq!(tile.get_pixel(33, 32)[3], 0);

    // 3. Blur pressure response: light pressure softens a sharp edge strictly less than firm pressure.
    let measure_blur_at_pressure = |pressure: f32| -> u16 {
        let mut c = StudioController::new();
        c.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            800.0,
            600.0,
        );
        c.set_gpu_live_stroke_enabled(false);
        c.apply_action(
            StudioAction::SelectTool(ActiveTool::BinaryPen),
            800.0,
            600.0,
        );
        c.apply_action(StudioAction::SetRadius(20.0), 800.0, 600.0);
        c.apply_action(StudioAction::SetOpacity(1.0), 800.0, 600.0);
        c.apply_action(StudioAction::SetColor([0.9, 0.05, 0.05, 1.0]), 800.0, 600.0);
        let [px0, py0] = c.doc_to_screen(44.0, 64.0);
        c.begin_pointer(px0, py0, 1.0, 0.0);
        c.end_pointer();

        c.apply_action(StudioAction::SelectTool(ActiveTool::Blur), 800.0, 600.0);
        c.apply_action(StudioAction::SetRadius(12.0), 800.0, 600.0);
        c.apply_action(StudioAction::SetOpacity(0.95), 800.0, 600.0);
        let [blx, bly] = c.doc_to_screen(64.5, 64.5);
        c.begin_pointer(blx, bly, pressure, 10.0);
        c.move_pointer(blx + 1.0, bly, pressure, 20.0);
        c.end_pointer();
        let lid = c.view_model().active_layer.unwrap().id;
        let sn = c.store().snapshot("main").unwrap();
        let tile_id = *sn
            .node(lid)
            .unwrap()
            .tiles()
            .unwrap()
            .values()
            .next()
            .unwrap();
        c.store().pool().get(tile_id).unwrap().get_pixel(64, 64)[3]
    };
    let blur_light = measure_blur_at_pressure(0.15);
    let blur_firm = measure_blur_at_pressure(1.0);
    assert!(
        blur_light > 0 && blur_firm > blur_light + 2000,
        "expected firm blur ({blur_firm}) to soften strictly more than light blur ({blur_light})"
    );

    // 4. Smudge pressure response: firm pressure drags more pigment than light pressure.
    let measure_smudge_at_pressure = |pressure: f32| -> u16 {
        let mut c = StudioController::new();
        c.apply_action(
            StudioAction::NewCanvas {
                width: 160,
                height: 128,
            },
            800.0,
            600.0,
        );
        c.set_gpu_live_stroke_enabled(false);
        c.apply_action(
            StudioAction::SelectTool(ActiveTool::BinaryPen),
            800.0,
            600.0,
        );
        c.apply_action(StudioAction::SetRadius(16.0), 800.0, 600.0);
        c.apply_action(StudioAction::SetOpacity(1.0), 800.0, 600.0);
        c.apply_action(StudioAction::SetColor([0.9, 0.05, 0.05, 1.0]), 800.0, 600.0);
        let [px0, py0] = c.doc_to_screen(48.0, 64.0);
        c.begin_pointer(px0, py0, 1.0, 0.0);
        c.end_pointer();

        c.apply_action(StudioAction::SelectTool(ActiveTool::Smudge), 800.0, 600.0);
        c.apply_action(StudioAction::SetRadius(10.0), 800.0, 600.0);
        c.apply_action(StudioAction::SetOpacity(0.85), 800.0, 600.0);
        let [s0x, s0y] = c.doc_to_screen(48.0, 64.0);
        let [s1x, s1y] = c.doc_to_screen(96.0, 64.0);
        c.begin_pointer(s0x, s0y, pressure, 10.0);
        c.move_pointer(s1x, s1y, pressure, 30.0);
        c.end_pointer();
        let lid = c.view_model().active_layer.unwrap().id;
        let sn = c.store().snapshot("main").unwrap();
        let tile_id = *sn
            .node(lid)
            .unwrap()
            .tiles()
            .unwrap()
            .values()
            .next()
            .unwrap();
        c.store().pool().get(tile_id).unwrap().get_pixel(80, 64)[3]
    };
    let smudge_light = measure_smudge_at_pressure(0.15);
    let smudge_firm = measure_smudge_at_pressure(1.0);
    assert!(
        smudge_firm > smudge_light + 2000,
        "expected firm smudge ({smudge_firm}) to drag strictly more pigment than light smudge ({smudge_light})"
    );

    // 5. All 8 SAI2 Classic Pack presets switch to their calibrated ActiveTool.
    for (id, expected_tool) in [
        ("sai_gpen", ActiveTool::Pen),
        ("sai2_pencil", ActiveTool::Pencil),
        ("sai2_watercolor", ActiveTool::Watercolor),
        ("sai_watercolor_blend", ActiveTool::Watercolor),
        ("sai2_marker", ActiveTool::Marker),
        ("sai2_airbrush", ActiveTool::Airbrush),
        ("sai2_blur", ActiveTool::Blur),
        ("binary_pen", ActiveTool::BinaryPen),
    ] {
        ctrl.apply_action(
            StudioAction::SelectBuiltinBrushPreset(id.to_owned()),
            800.0,
            600.0,
        );
        assert_eq!(ctrl.view_model().tool, expected_tool, "preset {id}");
        assert_eq!(
            ctrl.view_model().active_builtin_preset_id.as_deref(),
            Some(id)
        );
    }
}

#[test]
fn m12_04_codex_round10_vector_eraser_remaps_or_clears_selected_anchor() {
    let setup_layer = || -> (StudioController, saier_scene::NodeId, u64) {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 256,
                height: 256,
            },
            800.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
        let vec_id = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::VectorCurve),
            800.0,
            600.0,
        );

        // Horizontal polyline with 4 vertices crossed by a vertical stroke at x=120.
        for (idx, (ax, ay)) in [
            (30.0_f32, 80.0_f32),
            (60.0, 80.0),
            (160.0, 80.0),
            (220.0, 80.0),
        ]
        .into_iter()
        .enumerate()
        {
            let [sx, sy] = ctrl.doc_to_screen(ax, ay);
            ctrl.begin_pointer(sx, sy, 1.0, (idx + 1) as f64);
            ctrl.end_pointer();
        }
        ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 800.0, 600.0);

        for (idx, (ax, ay)) in [(120.0_f32, 20.0_f32), (120.0, 140.0)]
            .into_iter()
            .enumerate()
        {
            let [sx, sy] = ctrl.doc_to_screen(ax, ay);
            ctrl.begin_pointer(sx, sy, 1.0, (10 + idx) as f64);
            ctrl.end_pointer();
        }
        ctrl.apply_action(StudioAction::CommitActiveVectorCurve, 800.0, 600.0);

        let sid_h = match &ctrl
            .store()
            .snapshot("main")
            .unwrap()
            .node(vec_id)
            .unwrap()
            .content
        {
            NodeContent::Vector { strokes, .. } => strokes[0].id,
            _ => panic!("expected vector layer"),
        };
        (ctrl, vec_id, sid_h)
    };

    // Case 1: Erasing the start span that contained the selected anchor clears selected_vector_anchor.
    {
        let (mut ctrl, _vec_id, sid_h) = setup_layer();
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::VectorEdit),
            800.0,
            600.0,
        );
        let [a0x, a0y] = ctrl.doc_to_screen(30.0, 80.0);
        ctrl.begin_pointer(a0x, a0y, 1.0, 20.0);
        ctrl.end_pointer();
        assert_eq!(ctrl.view_model().selected_vector_anchor, Some((sid_h, 0)));

        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::VectorIntersectionEraser),
            800.0,
            600.0,
        );
        let [ex, ey] = ctrl.doc_to_screen(45.0, 80.0);
        ctrl.begin_pointer(ex, ey, 1.0, 25.0);
        ctrl.end_pointer();
        assert_eq!(ctrl.view_model().selected_vector_anchor, None);
    }

    // Case 2: Erasing an earlier span shifts surviving vertex indices -> selected anchor remaps accurately.
    {
        let (mut ctrl, vec_id, sid_h) = setup_layer();
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::VectorEdit),
            800.0,
            600.0,
        );
        let [a2x, a2y] = ctrl.doc_to_screen(160.0, 80.0);
        ctrl.begin_pointer(a2x, a2y, 1.0, 20.0);
        ctrl.end_pointer();
        assert_eq!(ctrl.view_model().selected_vector_anchor, Some((sid_h, 2)));

        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::VectorIntersectionEraser),
            800.0,
            600.0,
        );
        let [ex, ey] = ctrl.doc_to_screen(45.0, 80.0);
        ctrl.begin_pointer(ex, ey, 1.0, 25.0);
        ctrl.end_pointer();

        // Remaining points are (120,80), (160,80), (220,80) -> old index 2 is now index 1.
        assert_eq!(ctrl.view_model().selected_vector_anchor, Some((sid_h, 1)));

        let before_corner = match &ctrl
            .store()
            .snapshot("main")
            .unwrap()
            .node(vec_id)
            .unwrap()
            .content
        {
            NodeContent::Vector { strokes, .. } => {
                let st = strokes.iter().find(|s| s.id == sid_h).unwrap();
                (st.points[1].corner, st.points[2].corner)
            }
            _ => panic!("expected vector layer"),
        };
        ctrl.apply_action(StudioAction::ToggleSelectedVectorAnchorCorner, 800.0, 600.0);
        let after_corner = match &ctrl
            .store()
            .snapshot("main")
            .unwrap()
            .node(vec_id)
            .unwrap()
            .content
        {
            NodeContent::Vector { strokes, .. } => {
                let st = strokes.iter().find(|s| s.id == sid_h).unwrap();
                (st.points[1].corner, st.points[2].corner)
            }
            _ => panic!("expected vector layer"),
        };
        assert_ne!(
            after_corner.0, before_corner.0,
            "remapped anchor at (160,80) must toggle corner"
        );
        assert_eq!(
            after_corner.1, before_corner.1,
            "trailing vertex (220,80) must remain untouched"
        );
    }
}

#[test]
fn m12_05_codex_round11_importing_binary_saierbrush_activates_binary_pen_on_first_stroke() {
    use saier_brush::{export_single_preset_package, BrushPreset};

    let tmp_dir = std::env::temp_dir().join(format!(
        "saier_r11_bin_import_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let pkg_path = tmp_dir.join("custom_binary.saierbrush");
    let custom_bin = BrushPreset {
        id: "r11-custom-bin".to_owned(),
        name: "R11 Binary".to_owned(),
        base_radius: 4.0,
        opacity: 0.4,
        hardness: 1.0,
        binary_mode: true,
        ..BrushPreset::default_pen(4.0)
    };
    let json = export_single_preset_package(&custom_bin, None).unwrap();
    std::fs::write(&pkg_path, json).unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 96,
            height: 96,
        },
        800.0,
        600.0,
    );
    ctrl.set_gpu_live_stroke_enabled(false);
    ctrl.set_brush_package_path_for_test(pkg_path);
    assert_eq!(ctrl.view_model().tool, ActiveTool::Pen);

    ctrl.apply_action(StudioAction::ImportBrushPackage, 800.0, 600.0);
    assert_eq!(ctrl.view_model().tool, ActiveTool::Pen);
    assert!(ctrl.current_preset_for_test().binary_mode);

    // Very first stroke after import must paint crisp zero-AA 40%-alpha pixels.
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
    let [sx, sy] = ctrl.doc_to_screen(48.5, 48.5);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.end_pointer();

    let lid = ctrl.view_model().active_layer.unwrap().id;
    let snap = ctrl.store().snapshot("main").unwrap();
    let tid = snap
        .node(lid)
        .unwrap()
        .tiles()
        .unwrap()
        .values()
        .next()
        .copied()
        .unwrap();
    let tile = ctrl.store().pool().get(tid).unwrap();
    let expected = saier_scene::f32_to_u16(0.4);
    let mut painted = 0usize;
    for y in 40..58 {
        for x in 40..58 {
            let a = tile.get_pixel(x, y)[3];
            if a != 0 {
                assert!(
                    (i32::from(a) - i32::from(expected)).abs() <= 64,
                    "first stroke after importing binary .saierbrush must have uniform alpha ~{expected}, got {a} at ({x},{y})"
                );
                painted += 1;
            }
        }
    }
    assert!(painted > 10);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_multi_preset_saierbrush_custom_texture_renders_and_exports() {
    use saier_brush::{
        export_brush_package_with_assets, parse_brush_package_json, BrushPreset, CustomBrushTexture,
    };

    let tmp_dir =
        std::env::temp_dir().join(format!("saier-m12-05-tex-stroke-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let pkg_path = tmp_dir.join("multi_tex.saierbrush");
    let export_path = tmp_dir.join("exported.saierbrush");

    // 4x4 high-contrast paper grain (alternating 0 and 255).
    let mut checker = Vec::with_capacity(16);
    for y in 0..4 {
        for x in 0..4 {
            checker.push(if (x + y) % 2 == 0 { 255 } else { 0 });
        }
    }
    let tex = CustomBrushTexture::new("Checker Grain", 4, 4, checker.clone()).unwrap();

    let mut p1 = BrushPreset::default_pen(4.0);
    p1.id = "pack-tex-brush".to_owned();
    p1.name = "Textured Ink".to_owned();
    p1.group = Some("Pack A".to_owned());
    p1.sort_order = 0;
    p1.opacity = 0.9;
    p1.texture_id = Some("checker-tex".to_owned());
    p1.texture_strength = 0.95;

    let mut p2 = BrushPreset::default_pen(3.0);
    p2.id = "pack-plain-brush".to_owned();
    p2.name = "Plain Ink".to_owned();
    p2.group = Some("Pack A".to_owned());
    p2.sort_order = 1;

    let json =
        export_brush_package_with_assets("M12 Pack", &[p1, p2], &[], &[("checker-tex", &tex)])
            .unwrap();
    std::fs::write(&pkg_path, json).unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 96,
            height: 96,
        },
        800.0,
        600.0,
    );
    ctrl.set_gpu_live_stroke_enabled(false);
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );

    let vm = ctrl.view_model();
    assert_eq!(vm.custom_presets.len(), 2);
    assert_eq!(
        vm.active_custom_preset_id.as_deref(),
        Some("pack-tex-brush")
    );
    assert_eq!(vm.custom_textures.len(), 1);
    assert_eq!(vm.active_custom_texture_id.as_deref(), Some("checker-tex"));

    // Paint with custom texture active -> stroke pixels on the active layer must be modulated.
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
    let [sx0, sy0] = ctrl.doc_to_screen(20.0, 48.0);
    let [sx1, sy1] = ctrl.doc_to_screen(72.0, 48.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 16.0);
    ctrl.end_pointer();

    let lid = ctrl.view_model().active_layer.unwrap().id;
    let snap = ctrl.store().snapshot("main").unwrap();
    let tid = snap
        .node(lid)
        .unwrap()
        .tiles()
        .unwrap()
        .values()
        .next()
        .copied()
        .unwrap();
    let tile = ctrl.store().pool().get(tid).unwrap();
    let mut min_nz_alpha = u16::MAX;
    let mut max_alpha = 0u16;
    for y in 47..=49 {
        for x in 28..=64 {
            let a = tile.get_pixel(x, y)[3];
            if a > 0 {
                min_nz_alpha = min_nz_alpha.min(a);
                max_alpha = max_alpha.max(a);
            }
        }
    }
    assert!(
        max_alpha > 45_000 && min_nz_alpha < max_alpha / 2,
        "custom paper texture must modulate stroke coverage: min={min_nz_alpha} max={max_alpha}"
    );

    // Export package to path -> preserves custom texture asset.
    ctrl.apply_action(
        StudioAction::ExportBrushPackageToPath(export_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let redecoded =
        parse_brush_package_json(&std::fs::read_to_string(&export_path).unwrap()).unwrap();
    assert_eq!(redecoded.textures.len(), 1);
    assert_eq!(redecoded.textures[0].alpha, checker);

    // Clearing custom texture removes modulation.
    ctrl.apply_action(StudioAction::SelectCustomBrushTexture(None), 800.0, 600.0);
    assert_eq!(ctrl.view_model().active_custom_texture_id, None);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_abr_and_sai2_folder_import_with_custom_paper_texture() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-m12-05-abr-sai2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // Helper: 24-bit BMP writer.
    fn make_bmp(w: usize, h: usize, fill: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let stride = (w * 3).div_ceil(4) * 4;
        let mut bmp = vec![0u8; 54 + h * stride];
        bmp[0..2].copy_from_slice(b"BM");
        let bmp_len = (bmp.len() as u32).to_le_bytes();
        bmp[2..6].copy_from_slice(&bmp_len);
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&(w as i32).to_le_bytes());
        bmp[22..26].copy_from_slice(&(h as i32).to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        for y in 0..h {
            for x in 0..w {
                let v = fill(x, h - 1 - y);
                let off = 54 + y * stride + x * 3;
                bmp[off..off + 3].copy_from_slice(&[v, v, v]);
            }
        }
        bmp
    }

    // 1. Minimal ABR v1 file.
    let abr_path = tmp_dir.join("test_set.abr");
    let mut abr = Vec::new();
    abr.extend_from_slice(&1u16.to_be_bytes());
    abr.extend_from_slice(&1u16.to_be_bytes());
    abr.extend_from_slice(&2u16.to_be_bytes());
    let mut body = vec![0u8; 10];
    for v in [0i32, 0, 4, 4] {
        body.extend_from_slice(&v.to_be_bytes());
    }
    body.extend_from_slice(&8i16.to_be_bytes());
    body.push(0);
    body.extend_from_slice(&[255u8; 16]);
    abr.extend_from_slice(&(body.len() as u32).to_be_bytes());
    abr.extend_from_slice(&body);
    std::fs::write(&abr_path, abr).unwrap();

    // 2. SAI2 asset folder structure.
    let sai2_dir = tmp_dir.join("SAI2Pack");
    std::fs::create_dir_all(sai2_dir.join("brushf")).unwrap();
    std::fs::create_dir_all(sai2_dir.join("elemap")).unwrap();
    std::fs::create_dir_all(sai2_dir.join("papertex")).unwrap();
    std::fs::write(
        sai2_dir.join("brushf/soft_water.ini"),
        "name = Soft Water\nsize = 16\ndensity = 85\nelemap = soft_dot\npapertex = rough_grain\ntexture_depth = 80%\n",
    )
    .unwrap();
    std::fs::write(
        sai2_dir.join("elemap/soft_dot.bmp"),
        make_bmp(8, 8, |x, y| {
            if (2..6).contains(&x) && (2..6).contains(&y) {
                0
            } else {
                255
            }
        }),
    )
    .unwrap();
    std::fs::write(
        sai2_dir.join("papertex/rough_grain.bmp"),
        make_bmp(4, 4, |x, _| if x % 2 == 0 { 240 } else { 20 }),
    )
    .unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 64,
            height: 64,
        },
        800.0,
        600.0,
    );
    ctrl.set_gpu_live_stroke_enabled(false);

    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(abr_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert!(ctrl
        .view_model()
        .custom_presets
        .iter()
        .any(|p| p.group.as_deref() == Some("Imported · ABR")));

    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(sai2_dir.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let vm = ctrl.view_model();
    assert!(
        vm.custom_presets.iter().any(|p| p.name == "Soft Water"),
        "SAI2 .ini preset must be imported"
    );
    assert!(
        vm.custom_textures.iter().any(|t| t.name == "rough_grain"),
        "SAI2 papertex BMP must register in custom_textures"
    );
    assert!(vm.active_custom_texture_id.is_some());
    assert!(
        vm.custom_tips.iter().any(|t| t.name == "soft_dot"),
        "SAI2 elemap tip BMP must register in custom_tips"
    );

    // Draw stroke with imported SAI2 brush & verify pixels land on canvas.
    let [sx, sy] = ctrl.doc_to_screen(32.0, 32.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.end_pointer();
    let img = ctrl.sync_committed_cache_full().unwrap().to_vec();
    assert!(img.as_chunks::<4>().0.iter().any(|px| px[3] > 0));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_brush_organization_reset_and_compact_panel_prefs() {
    use saier_studio::prefs::StudioPreferences;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::SetRadius(8.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 800.0, 600.0);
    let id1 = ctrl.view_model().active_custom_preset_id.clone().unwrap();

    ctrl.apply_action(
        StudioAction::SetCustomBrushPresetGroup {
            id: id1.clone(),
            group: Some("Lineart".to_owned()),
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::DuplicateCustomBrushPreset(id1.clone()),
        800.0,
        600.0,
    );
    let id2 = ctrl.view_model().active_custom_preset_id.clone().unwrap();
    assert_ne!(id1, id2);
    assert_eq!(ctrl.view_model().custom_presets.len(), 2);
    assert_eq!(
        ctrl.view_model().custom_presets[1].group.as_deref(),
        Some("Lineart")
    );

    // Reorder duplicate up -> index 0, then back down -> index 1.
    ctrl.apply_action(
        StudioAction::ReorderCustomBrushPreset {
            id: id2.clone(),
            delta: -1,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().custom_presets[0].id, id2);
    assert_eq!(ctrl.view_model().custom_presets[0].sort_order, 0);
    assert_eq!(ctrl.view_model().custom_presets[1].sort_order, 1);

    // Tweak radius & opacity then ResetActiveBrushToDefault -> restores saved custom preset values (radius 8.0).
    ctrl.apply_action(StudioAction::SetRadius(42.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::ResetActiveBrushToDefault, 800.0, 600.0);
    assert!((ctrl.view_model().brush_radius - 8.0).abs() < 1e-4);

    // Switch to built-in/tool Pen, tweak radius, reset -> restores default tool radius.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetRadius(40.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::ResetActiveBrushToDefault, 800.0, 600.0);
    assert!((ctrl.view_model().brush_radius - 6.0).abs() < 1e-4);

    // Toggle SAI2 compact brush panel and verify StudioPreferences JSON backcompat + roundtrip.
    assert!(!ctrl.view_model().sai2_compact_brush_panel);
    ctrl.apply_action(StudioAction::SetSai2CompactBrushPanel(true), 800.0, 600.0);
    assert!(ctrl.view_model().sai2_compact_brush_panel);

    let legacy_prefs: StudioPreferences = serde_json::from_str("{}").unwrap();
    assert!(!legacy_prefs.sai2_compact_brush_panel);
    let prefs = StudioPreferences {
        sai2_compact_brush_panel: true,
        ..StudioPreferences::default()
    };
    let json = serde_json::to_string(&prefs).unwrap();
    let roundtrip: StudioPreferences = serde_json::from_str(&json).unwrap();
    assert!(roundtrip.sai2_compact_brush_panel);
    ctrl.apply_loaded_preferences(roundtrip, true, false);
    assert!(ctrl.view_model().sai2_compact_brush_panel);
}

#[test]
fn color_wheel_style_defaults_to_sai2_square_and_persists() {
    use saier_studio::prefs::ColorWheelStyle;

    let mut ctrl = StudioController::new();
    assert_eq!(
        ctrl.view_model().color_wheel_style,
        ColorWheelStyle::Sai2Square
    );

    // Legacy preferences JSON without color_wheel_style defaults to Sai2Square.
    let legacy_prefs: StudioPreferences = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy_prefs.color_wheel_style, ColorWheelStyle::Sai2Square);

    // Switching styles updates view model and serializes/deserializes cleanly.
    ctrl.apply_action(
        StudioAction::SetColorWheelStyle(ColorWheelStyle::ProcreateDisc),
        800.0,
        600.0,
    );
    assert_eq!(
        ctrl.view_model().color_wheel_style,
        ColorWheelStyle::ProcreateDisc
    );
    ctrl.apply_action(
        StudioAction::SetColorWheelStyle(ColorWheelStyle::Triangle),
        800.0,
        600.0,
    );
    assert_eq!(
        ctrl.view_model().color_wheel_style,
        ColorWheelStyle::Triangle
    );

    let prefs = StudioPreferences {
        color_wheel_style: ColorWheelStyle::Triangle,
        ..StudioPreferences::default()
    };
    let json = serde_json::to_string(&prefs).unwrap();
    let roundtrip: StudioPreferences = serde_json::from_str(&json).unwrap();
    assert_eq!(roundtrip.color_wheel_style, ColorWheelStyle::Triangle);
    ctrl.apply_loaded_preferences(roundtrip, true, false);
    assert_eq!(
        ctrl.view_model().color_wheel_style,
        ColorWheelStyle::Triangle
    );

    assert_eq!(
        ColorWheelStyle::from_str("sai2"),
        Some(ColorWheelStyle::Sai2Square)
    );
    assert_eq!(
        ColorWheelStyle::from_str("disc"),
        Some(ColorWheelStyle::ProcreateDisc)
    );
    assert_eq!(
        ColorWheelStyle::from_str("triangle"),
        Some(ColorWheelStyle::Triangle)
    );
}

#[test]
fn m12_05_codex_round12_drag_fill_external_ref_keeps_multiple_transparent_seeds() {
    use saier_studio::controller::SampleSourceMode;

    // Part 1: External LineArt reference layer with two transparent pockets split by a vertical ink wall.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 96,
            },
            1024.0,
            768.0,
        );
        let barrier_id = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetRadius(2.0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1024.0, 768.0);
        let [bx0, by0] = ctrl.doc_to_screen(64.0, 0.0);
        let [bx1, by1] = ctrl.doc_to_screen(64.0, 95.0);
        ctrl.begin_pointer(bx0, by0, 1.0, 0.0);
        ctrl.move_pointer(bx1, by1, 1.0, 5.0);
        ctrl.end_pointer();
        ctrl.apply_action(
            StudioAction::SetLayerSelectionSource(barrier_id, true),
            1024.0,
            768.0,
        );

        ctrl.apply_action(StudioAction::AddRasterLayer, 1024.0, 768.0);
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            1024.0,
            768.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::LineArt),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetFillCloseGap(0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetFillExpand(0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetFillTolerance(0.10), 1024.0, 768.0);
        ctrl.apply_action(
            StudioAction::SetColor([0.92, 0.12, 0.12, 1.0]),
            1024.0,
            768.0,
        );

        let [lx, ly] = ctrl.doc_to_screen(32.0, 48.0);
        let [rx, ry] = ctrl.doc_to_screen(96.0, 48.0);
        ctrl.begin_pointer(lx, ly, 1.0, 10.0);
        // Single move from x=32 across x=64 wall to x=96 generates many transparent seeds in pocket 2.
        ctrl.move_pointer(rx, ry, 1.0, 20.0);
        ctrl.end_pointer();

        let rgba = ctrl.composite_committed_rgba().unwrap();
        let p1 = rgba_pixel_at(&rgba, 128, 20, 20);
        let wall = rgba_pixel_at(&rgba, 128, 64, 48);
        let p2 = rgba_pixel_at(&rgba, 128, 100, 20);
        assert!(
            p1[0] > 200 && p1[1] < 120 && p1[2] < 120,
            "pocket 1 filled, got {p1:?}"
        );
        assert!(wall[0] < 40 && wall[1] < 40, "wall intact, got {wall:?}");
        assert!(
            p2[0] > 200 && p2[1] < 120 && p2[2] < 120,
            "pocket 2 must fill from multi-seed transparent drag move, got {p2:?}"
        );
    }

    // Part 2: Semi-transparent reference wash matching drag_source_color across both pockets.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 96,
            },
            1024.0,
            768.0,
        );
        let ref_id = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetRadius(40.0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetOpacity(0.15), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.0, 0.8, 0.2, 1.0]), 1024.0, 768.0);
        let [wx0, wy0] = ctrl.doc_to_screen(32.0, 48.0);
        let [wx1, wy1] = ctrl.doc_to_screen(96.0, 48.0);
        ctrl.begin_pointer(wx0, wy0, 1.0, 0.0);
        ctrl.move_pointer(wx1, wy1, 1.0, 4.0);
        ctrl.end_pointer();
        // Opaque dark barrier at x=64 dividing the semi-transparent pockets.
        ctrl.apply_action(StudioAction::SetRadius(2.0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetOpacity(1.0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1024.0, 768.0);
        let [bx0, by0] = ctrl.doc_to_screen(64.0, 0.0);
        let [bx1, by1] = ctrl.doc_to_screen(64.0, 95.0);
        ctrl.begin_pointer(bx0, by0, 1.0, 6.0);
        ctrl.move_pointer(bx1, by1, 1.0, 10.0);
        ctrl.end_pointer();
        ctrl.apply_action(
            StudioAction::SetLayerSelectionSource(ref_id, true),
            1024.0,
            768.0,
        );

        ctrl.apply_action(StudioAction::AddRasterLayer, 1024.0, 768.0);
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            1024.0,
            768.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::LineArt),
            1024.0,
            768.0,
        );
        ctrl.apply_action(StudioAction::SetFillCloseGap(0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetFillExpand(0), 1024.0, 768.0);
        ctrl.apply_action(StudioAction::SetFillTolerance(0.25), 1024.0, 768.0);
        ctrl.apply_action(
            StudioAction::SetColor([0.1, 0.25, 0.95, 1.0]),
            1024.0,
            768.0,
        );
        let [lx, ly] = ctrl.doc_to_screen(32.0, 48.0);
        let [rx, ry] = ctrl.doc_to_screen(96.0, 48.0);
        ctrl.begin_pointer(lx, ly, 1.0, 12.0);
        ctrl.move_pointer(rx, ry, 1.0, 16.0);
        ctrl.end_pointer();

        let rgba = ctrl.composite_committed_rgba().unwrap();
        let p1 = rgba_pixel_at(&rgba, 128, 32, 48);
        let p2 = rgba_pixel_at(&rgba, 128, 96, 48);
        assert!(p1[2] > 200 && p1[0] < 120, "wash pocket 1 filled: {p1:?}");
        assert!(p2[2] > 200 && p2[0] < 120, "wash pocket 2 filled: {p2:?}");
    }
}

#[test]
fn m12_05_codex_round12_sai2_blur_ini_activates_blur_and_texture_scale_paints_and_replays() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-m12-05-r12-blur-tex-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let sync_dir = tmp_dir.join("sync_lib");
    let sai2_dir = tmp_dir.join("SAI2");
    std::fs::create_dir_all(&sync_dir).unwrap();
    std::fs::create_dir_all(sai2_dir.join("brushf")).unwrap();
    std::fs::create_dir_all(sai2_dir.join("papertex")).unwrap();

    // 1. SAI2 `type=blur` INI activates ActiveTool::Blur instead of depositing pigment, even when Pen was active.
    let blur_ini = sai2_dir.join("brushf/SoftBlur.ini");
    std::fs::write(
        &blur_ini,
        "name = Soft Blur\ntype = blur\nsize = 16\ndensity = 90\nhardness = 30\n",
    )
    .unwrap();
    let blur_pkg_export = tmp_dir.join("soft_blur.saierbrush");

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir.clone())),
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 64,
            height: 64,
        },
        800.0,
        600.0,
    );
    ctrl.set_gpu_live_stroke_enabled(false);
    // Paint left half red with Pen before importing blur preset.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetRadius(12.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
    let [rx0, ry0] = ctrl.doc_to_screen(20.0, 8.0);
    let [rx1, ry1] = ctrl.doc_to_screen(20.0, 56.0);
    ctrl.begin_pointer(rx0, ry0, 1.0, 0.0);
    ctrl.move_pointer(rx1, ry1, 1.0, 10.0);
    ctrl.end_pointer();

    // Switch foreground color to pure blue while on Pen; importing SoftBlur.ini must activate Blur.
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 1.0, 1.0]), 800.0, 600.0);
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(blur_ini.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::Blur);
    let blur_preset_id = ctrl.view_model().active_custom_preset_id.clone().unwrap();

    let before_blur = ctrl.composite_committed_rgba().unwrap();
    let [bx0, by0] = ctrl.doc_to_screen(31.0, 20.0);
    let [bx1, by1] = ctrl.doc_to_screen(31.0, 44.0);
    ctrl.begin_pointer(bx0, by0, 1.0, 20.0);
    ctrl.move_pointer(bx1, by1, 1.0, 30.0);
    ctrl.end_pointer();
    let after_blur = ctrl.composite_committed_rgba().unwrap();
    assert_ne!(after_blur, before_blur, "blur preset must soften edge");
    assert!(
        after_blur
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| px[2] <= px[1].saturating_add(4)),
        "blur preset must not deposit blue foreground pigment (b must stay <= g)"
    );

    // Export -> re-import into a fresh controller & sync_library reload both preserve tool_hint = "blur".
    ctrl.apply_action(
        StudioAction::ExportBrushPackageToPath(blur_pkg_export.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let mut pkg_ctrl = StudioController::new();
    pkg_ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(tmp_dir.join("pkg_blur_lib"))),
        800.0,
        600.0,
    );
    pkg_ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    pkg_ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(blur_pkg_export.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(pkg_ctrl.view_model().tool, ActiveTool::Blur);
    pkg_ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    let exported_blur_id = pkg_ctrl.view_model().custom_presets[0].id.clone();
    pkg_ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset(exported_blur_id),
        800.0,
        600.0,
    );
    assert_eq!(pkg_ctrl.view_model().tool, ActiveTool::Blur);

    let mut reloaded_ctrl = StudioController::new();
    reloaded_ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir.clone())),
        800.0,
        600.0,
    );
    let reloaded_blur_id = reloaded_ctrl
        .view_model()
        .custom_presets
        .iter()
        .find(|p| p.id == blur_preset_id)
        .unwrap()
        .id
        .clone();
    reloaded_ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset(reloaded_blur_id),
        800.0,
        600.0,
    );
    assert_eq!(reloaded_ctrl.view_model().tool, ActiveTool::Blur);

    // 2. SAI2 paper texture + non-default texture_scale (2.5) carries into live canvas AND timelapse replay.
    let stride = (16 * 3usize).div_ceil(4) * 4;
    let mut bmp = vec![0u8; 54 + 16 * stride];
    let bmp_len = (bmp.len() as u32).to_le_bytes();
    bmp[0..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&bmp_len);
    bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&16i32.to_le_bytes());
    bmp[22..26].copy_from_slice(&16i32.to_le_bytes());
    bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
    bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
    for y in 0..16 {
        for x in 0..16 {
            let v = if ((x / 8) + (y / 8)) % 2 == 0 {
                250
            } else {
                20
            };
            let off = 54 + y * stride + x * 3;
            bmp[off..off + 3].copy_from_slice(&[v, v, v]);
        }
    }
    std::fs::write(sai2_dir.join("papertex/checker.bmp"), bmp).unwrap();
    let tex_ini_25 = sai2_dir.join("brushf/TexScale25.ini");
    std::fs::write(
        &tex_ini_25,
        "name = Scaled Tex 25\ntype = pen\nsize = 24\ndensity = 100\npapertex = checker\ntexture_depth = 85%\ntexture_scale = 2.5\n",
    )
    .unwrap();
    let tex_ini_10 = sai2_dir.join("brushf/TexScale10.ini");
    std::fs::write(
        &tex_ini_10,
        "name = Scaled Tex 10\ntype = pen\nsize = 24\ndensity = 100\npapertex = checker\ntexture_depth = 85%\ntexture_scale = 1.0\n",
    )
    .unwrap();

    let run_tex_paint = |ini: &std::path::Path, lib_name: &str| -> (Vec<u8>, Vec<u8>, f32) {
        let mut c = StudioController::new();
        let lib = tmp_dir.join(lib_name);
        std::fs::create_dir_all(&lib).unwrap();
        c.apply_action(
            StudioAction::SetSyncLibraryDirWithoutPersist(Some(lib)),
            800.0,
            600.0,
        );
        c.apply_action(
            StudioAction::NewCanvas {
                width: 64,
                height: 64,
            },
            800.0,
            600.0,
        );
        c.set_gpu_live_stroke_enabled(false);
        c.apply_action(StudioAction::SetStabilizerLevel(0), 800.0, 600.0);
        c.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
        c.apply_action(
            StudioAction::ImportBrushPackageFromPath(ini.to_string_lossy().into_owned()),
            800.0,
            600.0,
        );
        let scale = c.current_preset_for_test().texture_scale;
        let before = c.composite_committed_rgba().unwrap();
        let [sx0, sy0] = c.doc_to_screen(16.0, 32.0);
        let [sx1, sy1] = c.doc_to_screen(48.0, 32.0);
        c.begin_pointer(sx0, sy0, 1.0, 0.0);
        c.move_pointer(sx1, sy1, 1.0, 20.0);
        c.end_pointer();
        let live = c.composite_committed_rgba().unwrap();
        let mut rec = saier_timelapse::TrajectoryRecorder::new();
        rec.replace_strokes(c.trajectory_strokes_for_test().to_vec());
        let replay = rec.render_replay_rgba_with_options(
            64,
            64,
            1.0,
            saier_timelapse::TrajectoryReplayOptions {
                paper_rgba: before[..4].try_into().unwrap(),
                show_cursor: false,
                include_hover: false,
                animate_fills: false,
            },
        );
        (live, replay, scale)
    };

    let (live_25, replay_25, scale_25) = run_tex_paint(&tex_ini_25, "lib_25");
    let (live_10, replay_10, scale_10) = run_tex_paint(&tex_ini_10, "lib_10");
    assert!((scale_25 - 2.5).abs() < 1e-4);
    assert!((scale_10 - 1.0).abs() < 1e-4);
    assert_ne!(
        live_25, live_10,
        "2.5x paper texture scale must render differently from 1.0x"
    );
    assert_ne!(
        replay_25, replay_10,
        "timelapse replay must preserve imported paper texture scale difference"
    );
    let distinct_mid_grays: std::collections::BTreeSet<u8> = replay_25
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| px[0])
        .filter(|&v| v > 10 && v < 245)
        .collect();
    assert!(
        distinct_mid_grays.len() >= 2,
        "expected distinct textured mid-gray modulation in replay, got {distinct_mid_grays:?}"
    );
    let max_alpha_diff = (0..64 * 64)
        .map(|i| {
            let live_cov = ((1.0 - saier_scene::srgb_u8_to_linear(live_25[i * 4])) * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8;
            let replay_cov = 255u8.saturating_sub(replay_25[i * 4]);
            live_cov.abs_diff(replay_cov)
        })
        .max()
        .unwrap_or(0);
    assert!(
        max_alpha_diff <= 4,
        "custom paper texture replay coverage must match live canvas within 8-bit sRGB quantization (max_alpha_diff={max_alpha_diff})"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round12_package_import_collision_remap_sort_order_and_group_reorder() {
    use saier_brush::{
        export_brush_package_with_assets, export_single_preset_package_with_assets, BrushPreset,
        CustomBrushTexture,
    };

    let tmp_dir =
        std::env::temp_dir().join(format!("saier-m12-05-r12-pkg-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let pkg_dir = tmp_dir.join("packs");
    let sync_seq = tmp_dir.join("sync_seq");
    let sync_folder = tmp_dir.join("sync_folder");
    let sync_sort = tmp_dir.join("sync_sort");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    std::fs::create_dir_all(&sync_seq).unwrap();
    std::fs::create_dir_all(&sync_folder).unwrap();
    std::fs::create_dir_all(&sync_sort).unwrap();

    // 1. Two packages sharing texture ID "shared-paper" with distinct bitmaps do not overwrite each other.
    let tex1 = CustomBrushTexture::new("Paper 1", 4, 4, vec![32u8; 16]).unwrap();
    let tex2 = CustomBrushTexture::new("Paper 2", 4, 4, vec![220u8; 16]).unwrap();
    let mut p1 = BrushPreset::default_pen(4.0);
    p1.id = "pkg1-brush".to_owned();
    p1.name = "Pkg1 Brush".to_owned();
    p1.texture_id = Some("shared-paper".to_owned());
    p1.texture_strength = 0.7;
    let mut p2 = BrushPreset::default_pen(4.0);
    p2.id = "pkg2-brush".to_owned();
    p2.name = "Pkg2 Brush".to_owned();
    p2.texture_id = Some("shared-paper".to_owned());
    p2.texture_strength = 0.7;

    let path1 = pkg_dir.join("01_first.saierbrush");
    let path2 = pkg_dir.join("02_second.saierbrush");
    std::fs::write(
        &path1,
        export_single_preset_package_with_assets(&p1, None, None, Some(("shared-paper", &tex1)))
            .unwrap(),
    )
    .unwrap();
    std::fs::write(
        &path2,
        export_single_preset_package_with_assets(&p2, None, None, Some(("shared-paper", &tex2)))
            .unwrap(),
    )
    .unwrap();

    let assert_distinct_textures = |c: &mut StudioController| {
        assert_eq!(c.view_model().custom_textures.len(), 2);
        c.apply_action(
            StudioAction::SelectCustomBrushPreset("pkg1-brush".to_owned()),
            800.0,
            600.0,
        );
        let t1 = c.resolve_live_stroke_texture().expect("pkg1 texture");
        assert_eq!(t1.alpha, vec![32u8; 16]);
        c.apply_action(
            StudioAction::SelectCustomBrushPreset("pkg2-brush".to_owned()),
            800.0,
            600.0,
        );
        let t2 = c.resolve_live_stroke_texture().expect("pkg2 texture");
        assert_eq!(t2.alpha, vec![220u8; 16]);
    };

    let mut ctrl_seq = StudioController::new();
    ctrl_seq.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_seq)),
        800.0,
        600.0,
    );
    ctrl_seq.apply_action(
        StudioAction::ImportBrushPackageFromPath(path1.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    ctrl_seq.apply_action(
        StudioAction::ImportBrushPackageFromPath(path2.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_distinct_textures(&mut ctrl_seq);

    let mut ctrl_dir = StudioController::new();
    ctrl_dir.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_folder)),
        800.0,
        600.0,
    );
    ctrl_dir.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_dir.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_distinct_textures(&mut ctrl_dir);

    // 2. Multi-preset package declared `sortOrder` [B(2), A(0), C(1)] installs in [A, C, B] order.
    let mut pb = BrushPreset::default_pen(3.0);
    pb.id = "ord-b".to_owned();
    pb.name = "B".to_owned();
    pb.group = Some("GroupA".to_owned());
    pb.sort_order = 2;
    let mut pa = BrushPreset::default_pen(3.0);
    pa.id = "ord-a".to_owned();
    pa.name = "A".to_owned();
    pa.group = Some("GroupA".to_owned());
    pa.sort_order = 0;
    let mut pc = BrushPreset::default_pen(3.0);
    pc.id = "ord-c".to_owned();
    pc.name = "C".to_owned();
    pc.group = Some("GroupB".to_owned());
    pc.sort_order = 1;
    let multi_path = tmp_dir.join("multi_sorted.saierbrush");
    std::fs::write(
        &multi_path,
        export_brush_package_with_assets("Multi", &[pb, pa, pc], &[], &[]).unwrap(),
    )
    .unwrap();

    let mut ctrl_ord = StudioController::new();
    ctrl_ord.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_sort)),
        800.0,
        600.0,
    );
    ctrl_ord.apply_action(
        StudioAction::ImportBrushPackageFromPath(multi_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let installed_ids: Vec<String> = ctrl_ord
        .view_model()
        .custom_presets
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert_eq!(installed_ids, vec!["ord-a", "ord-c", "ord-b"]);

    // 3. Interleaved groups [A1(GroupA), B1(GroupB), A2(GroupA)]: moving A2 up swaps within GroupA only!
    ctrl_ord.apply_action(
        StudioAction::SetCustomBrushPresetGroup {
            id: "ord-b".to_owned(),
            group: Some("GroupA".to_owned()),
        },
        800.0,
        600.0,
    );
    ctrl_ord.apply_action(
        StudioAction::ReorderCustomBrushPreset {
            id: "ord-b".to_owned(),
            delta: -1,
        },
        800.0,
        600.0,
    );
    let after_up: Vec<String> = ctrl_ord
        .view_model()
        .custom_presets
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert_eq!(after_up, vec!["ord-b", "ord-c", "ord-a"]);

    // Repeating move up at GroupA boundary is a no-op (does not disturb GroupB).
    ctrl_ord.apply_action(
        StudioAction::ReorderCustomBrushPreset {
            id: "ord-b".to_owned(),
            delta: -1,
        },
        800.0,
        600.0,
    );
    let after_noop: Vec<String> = ctrl_ord
        .view_model()
        .custom_presets
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert_eq!(after_noop, vec!["ord-b", "ord-c", "ord-a"]);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round13_watercolor_export_role_sai2_asset_id_warnings_and_abr_truncation() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-m12-05-r13-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    fn make_24bpp_bmp(w: usize, h: usize, fill: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let stride = (w * 3).div_ceil(4) * 4;
        let mut bmp = vec![0u8; 54 + h * stride];
        bmp[0..2].copy_from_slice(b"BM");
        let len_u32 = (bmp.len() as u32).to_le_bytes();
        bmp[2..6].copy_from_slice(&len_u32);
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&(w as i32).to_le_bytes());
        bmp[22..26].copy_from_slice(&(h as i32).to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        for y in 0..h {
            for x in 0..w {
                let v = fill(x, h - 1 - y);
                let off = 54 + y * stride + x * 3;
                bmp[off..off + 3].copy_from_slice(&[v, v, v]);
            }
        }
        bmp
    }

    // 1. Exporting an active Watercolor brush retains `tool_hint = "watercolor"` across .saierbrush.
    let wc_ini = tmp_dir.join("wc_role.ini");
    std::fs::write(
        &wc_ini,
        "name = WC Role\ntype = watercolor\nsize = 24\nwet_edge = 65\ndilution = 40\n",
    )
    .unwrap();
    let wc_pkg = tmp_dir.join("wc_role.saierbrush");

    let mut ctrl_wc = StudioController::new();
    ctrl_wc.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(tmp_dir.join("sync_wc"))),
        800.0,
        600.0,
    );
    ctrl_wc.apply_action(
        StudioAction::ImportBrushPackageFromPath(wc_ini.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl_wc.view_model().tool, ActiveTool::Watercolor);
    ctrl_wc.apply_action(
        StudioAction::ExportBrushPackageToPath(wc_pkg.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );

    let mut ctrl_reimport = StudioController::new();
    ctrl_reimport.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(tmp_dir.join("sync_reimport"))),
        800.0,
        600.0,
    );
    ctrl_reimport.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    ctrl_reimport.apply_action(
        StudioAction::ImportBrushPackageFromPath(wc_pkg.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl_reimport.view_model().tool, ActiveTool::Watercolor);
    let reimported_wc = ctrl_reimport.current_preset_for_test();
    assert_eq!(reimported_wc.tool_hint.as_deref(), Some("watercolor"));
    assert!((reimported_wc.wet_edge - 0.65).abs() < 1e-4);

    // 2. Two SAI2 brush folders with identical `brush.ini` but distinct `tip.bmp` pixels yield distinct IDs;
    //    exact re-import deduplicates without creating a third preset.
    let shared_ini = "name = Shared\ntype = pen\ntip = tip.bmp\n";
    let dir_a = tmp_dir.join("sai2_folder_a");
    let dir_b = tmp_dir.join("sai2_folder_b");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();
    std::fs::write(dir_a.join("brush.ini"), shared_ini).unwrap();
    std::fs::write(dir_b.join("brush.ini"), shared_ini).unwrap();
    // Dark center on white background -> normalize_sai2_tip_alpha yields distinct tip patterns.
    std::fs::write(
        dir_a.join("tip.bmp"),
        make_24bpp_bmp(8, 8, |x, y| {
            if (2..6).contains(&x) && (2..6).contains(&y) {
                0
            } else {
                255
            }
        }),
    )
    .unwrap();
    std::fs::write(
        dir_b.join("tip.bmp"),
        make_24bpp_bmp(8, 8, |x, _y| if x < 4 { 0 } else { 255 }),
    )
    .unwrap();

    let mut ctrl_assets = StudioController::new();
    ctrl_assets.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(tmp_dir.join("sync_assets"))),
        800.0,
        600.0,
    );
    ctrl_assets.apply_action(
        StudioAction::ImportBrushPackageFromPath(dir_a.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl_assets.view_model().custom_presets.len(), 1);
    ctrl_assets.apply_action(
        StudioAction::ImportBrushPackageFromPath(dir_b.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(
        ctrl_assets.view_model().custom_presets.len(),
        2,
        "identical INI with different tip bitmaps must produce distinct preset IDs"
    );
    let id_a = ctrl_assets.view_model().custom_presets[0].id.clone();
    let id_b = ctrl_assets.view_model().custom_presets[1].id.clone();
    assert_ne!(id_a, id_b);
    ctrl_assets.apply_action(StudioAction::SelectCustomBrushPreset(id_a), 800.0, 600.0);
    let tip_a = ctrl_assets.current_preset_for_test().tip_id;
    ctrl_assets.apply_action(StudioAction::SelectCustomBrushPreset(id_b), 800.0, 600.0);
    let tip_b = ctrl_assets.current_preset_for_test().tip_id;
    assert_ne!(tip_a, tip_b);
    ctrl_assets.apply_action(
        StudioAction::ImportBrushPackageFromPath(dir_a.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(
        ctrl_assets.view_model().custom_presets.len(),
        2,
        "re-importing exact same SAI2 brush folder must deduplicate cleanly"
    );

    // 3. Missing tip/paper assets are disclosed in status_message for both `.ini` and folder imports.
    let missing_dir = tmp_dir.join("sai2_missing");
    std::fs::create_dir_all(&missing_dir).unwrap();
    let missing_ini = missing_dir.join("missing.ini");
    std::fs::write(
        &missing_ini,
        "name = Missing Assets\nsize = 12\ntip = missing_tip.bmp\ntexture = missing_paper.bmp\n",
    )
    .unwrap();
    ctrl_assets.apply_action(
        StudioAction::ImportBrushPackageFromPath(missing_ini.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl_assets.view_model().custom_presets.len(), 3);
    let ini_status = ctrl_assets.view_model().status_message.clone();
    assert!(
        ini_status.contains("missing_tip.bmp") && ini_status.contains("missing_paper.bmp"),
        "single-INI import must disclose missing assets: {ini_status}"
    );
    ctrl_assets.apply_action(
        StudioAction::ImportBrushPackageFromPath(missing_dir.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let dir_status = ctrl_assets.view_model().status_message.clone();
    assert!(
        dir_status.contains("missing_tip.bmp") && dir_status.contains("missing_paper.bmp"),
        "folder import must disclose missing assets: {dir_status}"
    );

    // 4. Single `.abr` file with 35 tips discloses truncation at 32 tips.
    let mut abr_path_35 = tmp_dir.join("thirty_five.abr");
    if abr_path_35.exists() {
        abr_path_35 = tmp_dir.join("thirty_five_alt.abr");
    }
    let mut abr_v1 = Vec::new();
    abr_v1.extend_from_slice(&1u16.to_be_bytes());
    abr_v1.extend_from_slice(&35u16.to_be_bytes());
    for i in 0..35u8 {
        let mut body = vec![0u8; 10];
        for v in [0i32, 0, 4, 4] {
            body.extend_from_slice(&v.to_be_bytes());
        }
        body.extend_from_slice(&8i16.to_be_bytes());
        body.push(0);
        body.extend_from_slice(&[140u8.wrapping_add(i); 16]);
        abr_v1.extend_from_slice(&2u16.to_be_bytes());
        abr_v1.extend_from_slice(&(body.len() as u32).to_be_bytes());
        abr_v1.extend_from_slice(&body);
    }
    std::fs::write(&abr_path_35, abr_v1).unwrap();
    ctrl_assets.apply_action(
        StudioAction::ImportBrushPackageFromPath(abr_path_35.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl_assets.view_model().custom_presets.len(), 3 + 32);
    let abr_status = ctrl_assets.view_model().status_message.clone();
    assert!(
        abr_status.contains("truncated") && abr_status.contains("3 additional sample"),
        "ABR import must disclose skipped samples past max_tips: {abr_status}"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round14_custom_export_identity_standalone_texture_persist_and_pressure_curves() {
    use saier_brush::{export_single_preset_package, BrushPreset};

    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-m12-05-r14-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    fn make_bmp(w: usize, h: usize, fill: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let stride = (w * 3).div_ceil(4) * 4;
        let mut bmp = vec![0u8; 54 + h * stride];
        bmp[0..2].copy_from_slice(b"BM");
        let len_u32 = (bmp.len() as u32).to_le_bytes();
        bmp[2..6].copy_from_slice(&len_u32);
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&(w as i32).to_le_bytes());
        bmp[22..26].copy_from_slice(&(h as i32).to_le_bytes());
        bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        for y in 0..h {
            for x in 0..w {
                let v = fill(x, h - 1 - y);
                let off = 54 + y * stride + x * 3;
                bmp[off..off + 3].copy_from_slice(&[v, v, v]);
            }
        }
        bmp
    }

    // 1. Exporting two custom pencils preserves distinct IDs, names, groups, and sort_orders.
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(tmp_dir.join("sync_id"))),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pencil), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetRadius(5.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 800.0, 600.0);
    let pencil_a_id = ctrl.view_model().active_custom_preset_id.clone().unwrap();
    ctrl.apply_action(
        StudioAction::RenameCustomBrushPreset {
            id: pencil_a_id.clone(),
            name: "Pencil Alpha".to_owned(),
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SetCustomBrushPresetGroup {
            id: pencil_a_id.clone(),
            group: Some("SketchA".to_owned()),
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset(pencil_a_id.clone()),
        800.0,
        600.0,
    );
    let pkg_a = tmp_dir.join("pencil_a.saierbrush");
    ctrl.apply_action(
        StudioAction::ExportBrushPackageToPath(pkg_a.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );

    ctrl.apply_action(StudioAction::SetRadius(9.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 800.0, 600.0);
    let pencil_b_id = ctrl.view_model().active_custom_preset_id.clone().unwrap();
    ctrl.apply_action(
        StudioAction::RenameCustomBrushPreset {
            id: pencil_b_id.clone(),
            name: "Pencil Beta".to_owned(),
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SetCustomBrushPresetGroup {
            id: pencil_b_id.clone(),
            group: Some("SketchB".to_owned()),
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset(pencil_b_id.clone()),
        800.0,
        600.0,
    );
    let pkg_b = tmp_dir.join("pencil_b.saierbrush");
    ctrl.apply_action(
        StudioAction::ExportBrushPackageToPath(pkg_b.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );

    let mut fresh = StudioController::new();
    fresh.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(tmp_dir.join("sync_fresh"))),
        800.0,
        600.0,
    );
    fresh.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_a.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    fresh.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_b.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(fresh.view_model().custom_presets.len(), 2);
    assert_eq!(fresh.view_model().custom_presets[0].id, pencil_a_id);
    assert_eq!(fresh.view_model().custom_presets[0].name, "Pencil Alpha");
    assert_eq!(
        fresh.view_model().custom_presets[0].group.as_deref(),
        Some("SketchA")
    );
    assert_eq!(fresh.view_model().custom_presets[1].id, pencil_b_id);
    assert_eq!(fresh.view_model().custom_presets[1].name, "Pencil Beta");
    assert_eq!(
        fresh.view_model().custom_presets[1].group.as_deref(),
        Some("SketchB")
    );

    // 2. Standalone textures imported without any brush preset (single file AND folder) persist across restart.
    let sync_tex_dir = tmp_dir.join("sync_textures");
    let tex_pack_single = tmp_dir.join("pack_single/papertex");
    std::fs::create_dir_all(&tex_pack_single).unwrap();
    let single_tex = tex_pack_single.join("washi_single.bmp");
    std::fs::write(&single_tex, make_bmp(8, 8, |x, _| (x as u8) * 32)).unwrap();

    let tex_pack_dir = tmp_dir.join("pack_folder");
    std::fs::create_dir_all(tex_pack_dir.join("textures")).unwrap();
    std::fs::write(
        tex_pack_dir.join("textures/cotton_folder.bmp"),
        make_bmp(8, 8, |_, y| (y as u8) * 32),
    )
    .unwrap();

    let mut tex_dev_a = StudioController::new();
    tex_dev_a.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_tex_dir.clone())),
        800.0,
        600.0,
    );
    tex_dev_a.apply_action(
        StudioAction::ImportBrushPackageFromPath(single_tex.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    tex_dev_a.apply_action(
        StudioAction::ImportBrushPackageFromPath(tex_pack_dir.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(tex_dev_a.view_model().custom_textures.len(), 2);

    let mut tex_dev_b = StudioController::new();
    tex_dev_b.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_tex_dir)),
        800.0,
        600.0,
    );
    assert_eq!(tex_dev_b.view_model().custom_textures.len(), 2);
    let restored_names: Vec<String> = tex_dev_b
        .view_model()
        .custom_textures
        .iter()
        .map(|t| t.name.clone())
        .collect();
    assert!(restored_names.contains(&"washi_single".to_owned()));
    assert!(restored_names.contains(&"cotton_folder".to_owned()));

    // 3. Imported SAI2 Airbrush retains 1.25 opacity gamma (scaled by tablet gamma) and
    //    .saierbrush retains max_size_ratio / max_opacity across tool switches.
    let air_ini = tmp_dir.join("air_curve.ini");
    std::fs::write(
        &air_ini,
        "name = Calibrated Air\ntype = airbrush\nsize = 24\n",
    )
    .unwrap();
    fresh.apply_action(
        StudioAction::ImportBrushPackageFromPath(air_ini.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(fresh.view_model().tool, ActiveTool::Airbrush);
    assert!(
        (fresh.current_preset_for_test().pressure_opacity.gamma - 1.25).abs() < 1e-4,
        "imported SAI2 Airbrush must preserve calibrated 1.25 opacity gamma"
    );
    fresh.apply_action(StudioAction::SetPressureGamma(1.4), 800.0, 600.0);
    assert!((fresh.current_preset_for_test().pressure_opacity.gamma - (1.25 * 1.4)).abs() < 1e-4);
    fresh.apply_action(StudioAction::SetPressureGamma(1.0), 800.0, 600.0);

    let mut max_curve_preset = BrushPreset::default_pen(10.0);
    max_curve_preset.id = "custom-max-curves".to_owned();
    max_curve_preset.name = "Max Curves".to_owned();
    max_curve_preset.pressure_size.max = 1.6;
    max_curve_preset.pressure_opacity.max = 0.8;
    let max_pkg = tmp_dir.join("max_curves.saierbrush");
    std::fs::write(
        &max_pkg,
        export_single_preset_package(&max_curve_preset, None).unwrap(),
    )
    .unwrap();
    fresh.apply_action(
        StudioAction::ImportBrushPackageFromPath(max_pkg.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    fresh.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 800.0, 600.0);
    fresh.apply_action(StudioAction::SelectTool(ActiveTool::Airbrush), 800.0, 600.0);
    assert!((fresh.current_preset_for_test().pressure_size.max - 1.6).abs() < 1e-4);
    assert!((fresh.current_preset_for_test().pressure_opacity.max - 0.8).abs() < 1e-4);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round15_indexed_png_ini_import_attaches_tip_and_texture() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier_r15_indexed_ini_{}_{}",
        std::process::id(),
        line!()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(tmp_dir.join("elemap")).unwrap();
    std::fs::create_dir_all(tmp_dir.join("papertex")).unwrap();

    // Write 4x4 indexed PLTE+tRNS tip bitmap.
    let tip_path = tmp_dir.join("elemap").join("pal_tip.png");
    {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 4, 4);
            enc.set_color(png::ColorType::Indexed);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_palette(vec![0, 0, 0, 255, 255, 255]);
            enc.set_trns(vec![0, 255]);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[0, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 0])
                .unwrap();
        }
        std::fs::write(&tip_path, bytes).unwrap();
    }

    // Write 4x4 indexed PLTE texture bitmap without tRNS.
    let tex_path = tmp_dir.join("papertex").join("pal_tex.png");
    {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 4, 4);
            enc.set_color(png::ColorType::Indexed);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_palette(vec![32, 32, 32, 224, 224, 224]);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[0, 1, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 0])
                .unwrap();
        }
        std::fs::write(&tex_path, bytes).unwrap();
    }

    let ini_path = tmp_dir.join("pal_brush.ini");
    std::fs::write(
        &ini_path,
        "name = PaletteBrush\ntype = pen\nsize = 12\ntip = pal_tip.png\ntexture = pal_tex.png\n",
    )
    .unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(tmp_dir.join("sync"))),
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(ini_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );

    let vm = ctrl.view_model();
    assert!(
        !vm.status_message.contains("not found")
            && !vm.status_message.contains("unsupported")
            && !vm.status_message.contains("warning"),
        "unexpected decode warning in status: {}",
        vm.status_message
    );
    let imported_id = vm
        .custom_presets
        .iter()
        .find(|p| p.name == "PaletteBrush")
        .expect("PaletteBrush preset imported")
        .id
        .clone();
    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset(imported_id),
        800.0,
        600.0,
    );
    let active_preset = ctrl.current_preset_for_test();
    assert!(
        active_preset.tip_id.starts_with("sai2-tip-"),
        "expected indexed PNG tip attached, got tip_id={}",
        active_preset.tip_id
    );
    assert!(
        active_preset
            .texture_id
            .as_deref()
            .is_some_and(|id| id.starts_with("sai2-tex-")),
        "expected indexed PNG texture attached, got {:?}",
        active_preset.texture_id
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round15_large_canvas_negative_expand_fill_blocks_halo_bypass() {
    use saier_scene::{NodeId, TileCoord, TILE_SIZE};
    use saier_studio::controller::SampleSourceMode;

    // 2200x2200 (> 4,194,304 px) forces an implicit 2048x2048 working ROI centered around (1000, 1100):
    // roi = [0..2048, 76..2124), leaving >= 2px exterior halo rows above y=76 and below y=2124.
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 2200,
            height: 2200,
        },
        2200.0,
        2200.0,
    );
    ctrl.set_gpu_live_stroke_enabled(false);
    ctrl.apply_action(StudioAction::SetStabilizerLevel(0), 2200.0, 2200.0);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::BinaryPen),
        2200.0,
        2200.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(0.5), 2200.0, 2200.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 2200.0, 2200.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 2200.0, 2200.0);

    // Draw a 1px vertical barrier along x=1100 strictly within ROI rows y=76..=2123,
    // leaving exterior halo rows y=74..76 and y=2124..2126 completely open.
    let [bx0, by0] = ctrl.doc_to_screen(1100.5, 76.5);
    let [bx1, by1] = ctrl.doc_to_screen(1100.5, 2123.5);
    ctrl.begin_pointer(bx0, by0, 1.0, 0.0);
    ctrl.move_pointer(bx0, by1, 1.0, 10.0);
    let _ = bx1;
    ctrl.end_pointer();

    let layer_id = ctrl.view_model().active_layer.unwrap().id;
    let sample_wall_alpha =
        |c: &StudioController, snap: &saier_scene::DocumentSnapshot, x: u32, y: u32| -> u16 {
            let coord = TileCoord {
                x: (x / TILE_SIZE) as i32,
                y: (y / TILE_SIZE) as i32,
            };
            let Some(tid) = snap
                .node(NodeId(layer_id.0))
                .and_then(|n| n.tiles())
                .and_then(|t| t.get(&coord))
            else {
                return 0;
            };
            c.store()
                .pool()
                .get(*tid)
                .map_or(0, |buf| buf.get_pixel(x % TILE_SIZE, y % TILE_SIZE)[3])
        };
    {
        let snap_wall = ctrl.store().snapshot("main").unwrap();
        assert_eq!(sample_wall_alpha(&ctrl, &snap_wall, 1100, 75), 0);
        assert_eq!(sample_wall_alpha(&ctrl, &snap_wall, 1100, 2124), 0);
        for y in 76..2124u32 {
            assert!(
                sample_wall_alpha(&ctrl, &snap_wall, 1100, y) > 0,
                "missing barrier pixel at (1100, {y})"
            );
        }
    }

    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        2200.0,
        2200.0,
    );
    ctrl.apply_action(
        StudioAction::SetFillSampleMode(SampleSourceMode::ActiveLayer),
        2200.0,
        2200.0,
    );
    ctrl.apply_action(StudioAction::SetFillCloseGap(0), 2200.0, 2200.0);
    ctrl.apply_action(StudioAction::SetFillExpand(-2), 2200.0, 2200.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.2, 0.9, 1.0]), 2200.0, 2200.0);
    let [sx, sy] = ctrl.doc_to_screen(1000.5, 1100.5);
    ctrl.begin_pointer(sx, sy, 1.0, 20.0);
    ctrl.end_pointer();

    let snap_after = ctrl.store().snapshot("main").unwrap();
    assert!(
        sample_wall_alpha(&ctrl, &snap_after, 1000, 1100) > 60000,
        "left side of barrier inside ROI must be filled"
    );
    assert_eq!(
        sample_wall_alpha(&ctrl, &snap_after, 1200, 1100),
        0,
        "right side of ROI-spanning barrier must not be filled via exterior contraction halo"
    );
}

#[test]
fn m12_05_codex_round15_rejected_undo_clears_drag_fill_preview_buffers() {
    // Case A: empty redo stack (Redo is a no-op / rejected against store history).
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetColor([0.9, 0.1, 0.1, 1.0]), 800.0, 600.0);
    let (_, _, baseline_a) = ctrl.composite_tile_rgba(0, 0).unwrap();
    // Stationary bucket press + rejected Redo + end_pointer cancels the pending fill cleanly.
    let [fx, fy] = ctrl.doc_to_screen(64.0, 64.0);
    ctrl.begin_pointer(fx, fy, 1.0, 5.0);
    ctrl.apply_action(StudioAction::Redo, 800.0, 600.0);
    ctrl.end_pointer();
    assert_eq!(ctrl.composite_committed_rgba().unwrap(), baseline_a);

    let [fx2, fy2] = ctrl.doc_to_screen(72.0, 64.0);
    ctrl.begin_pointer(fx, fy, 1.0, 10.0);
    ctrl.move_pointer(fx2, fy2, 1.0, 15.0);
    assert!(ctrl.has_live_dirty());
    let (_, _, preview_a) = ctrl.composite_tile_rgba(0, 0).unwrap();
    let pre_px_a = rgba_pixel_at(&preview_a, 128, 64, 64);
    assert!(
        pre_px_a[0] > 200 && pre_px_a[2] < 120,
        "expected red drag-fill preview before Redo, got {pre_px_a:?}"
    );

    ctrl.apply_action(StudioAction::Redo, 800.0, 600.0);
    assert!(
        !ctrl.has_live_dirty(),
        "empty-stack Redo must clear active drag-fill live buffers"
    );
    let (_, _, after_redo_a) = ctrl.composite_tile_rgba(0, 0).unwrap();
    assert_eq!(after_redo_a, baseline_a);
    ctrl.end_pointer();
    let committed_a = ctrl.composite_committed_rgba().unwrap();
    assert_eq!(committed_a, baseline_a);

    // Case B: Undo rejected because historical snapshot exceeds current GPU texture dimension limit.
    let mut gpu_ctrl = StudioController::new();
    gpu_ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 2048,
            height: 2048,
        },
        800.0,
        600.0,
    );
    gpu_ctrl.apply_action(
        StudioAction::ResizeCanvas {
            width: 128,
            height: 128,
            anchor_center: false,
        },
        800.0,
        600.0,
    );
    gpu_ctrl.set_max_gpu_canvas_dim(1024);
    gpu_ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        800.0,
        600.0,
    );
    gpu_ctrl.apply_action(StudioAction::SetColor([0.9, 0.1, 0.1, 1.0]), 800.0, 600.0);
    let (_, _, baseline_b) = gpu_ctrl.composite_tile_rgba(0, 0).unwrap();
    let [gx, gy] = gpu_ctrl.doc_to_screen(64.0, 64.0);
    let [gx2, gy2] = gpu_ctrl.doc_to_screen(72.0, 64.0);
    gpu_ctrl.begin_pointer(gx, gy, 1.0, 10.0);
    gpu_ctrl.move_pointer(gx2, gy2, 1.0, 15.0);
    let (_, _, preview_b) = gpu_ctrl.composite_tile_rgba(0, 0).unwrap();
    let pre_px_b = rgba_pixel_at(&preview_b, 128, 64, 64);
    assert!(
        pre_px_b[0] > 200 && pre_px_b[2] < 120,
        "expected red drag-fill preview before GPU-rejected Undo, got {pre_px_b:?}"
    );

    gpu_ctrl.apply_action(StudioAction::Undo, 800.0, 600.0);
    assert!(
        !gpu_ctrl.has_live_dirty(),
        "GPU-rejected Undo must clear canceled drag-fill preview buffers"
    );
    let (_, _, after_undo_b) = gpu_ctrl.composite_tile_rgba(0, 0).unwrap();
    assert_eq!(after_undo_b, baseline_b);
    gpu_ctrl.end_pointer();
    let committed_b = gpu_ctrl.composite_committed_rgba().unwrap();
    assert_eq!(committed_b, baseline_b);
}

#[test]
fn m12_05_codex_round15_binary_pen_shift_click_draws_binary_straight_line() {
    use saier_scene::TileCoord;

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        800.0,
        600.0,
    );
    ctrl.set_gpu_live_stroke_enabled(false);
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::BinaryPen),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(1.5), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);

    let [sx0, sy0] = ctrl.doc_to_screen(20.5, 64.5);
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    ctrl.end_pointer();

    let [sx1, sy1] = ctrl.doc_to_screen(100.5, 64.5);
    ctrl.draw_straight_line_to(sx1, sy1, 1.0, 30.0);

    let layer_id = ctrl.view_model().active_layer.unwrap().id;
    let snap1 = ctrl.store().snapshot("main").unwrap();
    let tid1 = snap1
        .node(layer_id)
        .unwrap()
        .tiles()
        .unwrap()
        .get(&TileCoord { x: 0, y: 0 })
        .copied()
        .unwrap();
    let tile1 = ctrl.store().pool().get(tid1).unwrap();
    assert_eq!(
        tile1.get_pixel(60, 64)[3],
        65535,
        "BinaryPen Shift-click must connect to midpoint (60, 64)"
    );
    for y in 60..=68 {
        for x in 20..=100 {
            let a = tile1.get_pixel(x, y)[3];
            assert!(
                a == 0 || a == 65535,
                "BinaryPen straight line must have strictly binary alpha at ({x}, {y}), got {a}"
            );
        }
    }

    // Chained Shift-click continues from (100.5, 64.5) to (100.5, 96.5).
    let [sx2, sy2] = ctrl.doc_to_screen(100.5, 96.5);
    ctrl.draw_straight_line_to(sx2, sy2, 1.0, 60.0);
    let snap2 = ctrl.store().snapshot("main").unwrap();
    let tid2 = snap2
        .node(layer_id)
        .unwrap()
        .tiles()
        .unwrap()
        .get(&TileCoord { x: 0, y: 0 })
        .copied()
        .unwrap();
    let tile2 = ctrl.store().pool().get(tid2).unwrap();
    assert_eq!(
        tile2.get_pixel(100, 80)[3],
        65535,
        "chained BinaryPen Shift-click must advance last_stroke_end_doc and paint vertical segment"
    );
}

#[test]
fn m12_05_codex_round16_vector_erase_scatter_preview_and_custom_brush_commits_text_edit() {
    // 1. Vector eraser live preview bbox includes scatter offset so pixels scattered into
    // adjacent tile (1, 0) clear during live preview without leaving stale remnants until pen-up.
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 256,
        },
        512.0,
        256.0,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, 512.0, 256.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SetStabilizerLevel(0), 512.0, 256.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 512.0, 256.0);
    ctrl.apply_action(StudioAction::SetRadius(12.0), 512.0, 256.0);
    ctrl.apply_action(StudioAction::SetOpacity(1.0), 512.0, 256.0);
    ctrl.apply_action(StudioAction::SetBrushScatter(4.0), 512.0, 256.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.9, 1.0]), 512.0, 256.0);

    // Spine along x=228 (un-scattered padded bbox reaches ~252 < 256), while scatter=4.0 at r=12
    // throws dabs well past x=256 into tile (1, 0).
    let [vx0, vy0] = ctrl.doc_to_screen(228.0, 40.0);
    let [vx1, vy1] = ctrl.doc_to_screen(228.0, 140.0);
    let [vx2, vy2] = ctrl.doc_to_screen(228.0, 220.0);
    ctrl.begin_pointer(vx0, vy0, 1.0, 0.0);
    ctrl.move_pointer(vx1, vy1, 1.0, 10.0);
    ctrl.move_pointer(vx2, vy2, 1.0, 20.0);
    ctrl.end_pointer();

    let (_, _, before_tile1) = ctrl.composite_tile_rgba(1, 0).unwrap();
    let has_blue_in_tile1 = before_tile1
        .as_chunks::<4>()
        .0
        .iter()
        .any(|px| px[2] > 200 && px[0] < 120);
    assert!(
        has_blue_in_tile1,
        "expected scattered vector dabs to paint into tile (1, 0) past x=256"
    );

    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::VectorIntersectionEraser),
        512.0,
        256.0,
    );
    ctrl.apply_action(
        StudioAction::SetVectorEraseMode(saier_brush::VectorEraseMode::WholeStroke),
        512.0,
        256.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(16.0), 512.0, 256.0);
    let [ex, ey] = ctrl.doc_to_screen(228.0, 140.0);
    ctrl.begin_pointer(ex, ey, 1.0, 30.0);
    // Live preview BEFORE end_pointer() must clear scattered pixels in tile (1, 0).
    let (_, _, preview_tile1) = ctrl.composite_tile_rgba(1, 0).unwrap();
    let live_blue_remaining = preview_tile1
        .as_chunks::<4>()
        .0
        .iter()
        .any(|px| px[2] > 200 && px[0] < 120);
    assert!(
        !live_blue_remaining,
        "live vector erase preview left stale scattered pixels in tile (1, 0)"
    );
    ctrl.end_pointer();
    let snap_vec = ctrl.store().snapshot("main").unwrap();
    if let NodeContent::Vector { strokes, .. } = &snap_vec.node(vec_id).unwrap().content {
        assert!(strokes.is_empty());
    } else {
        panic!("expected vector layer");
    }

    // 2. Activating or importing a custom brush while on-canvas text edit is open commits the
    // text edit cleanly instead of leaving it active over the next brush stroke.
    let mut text_ctrl = StudioController::new();
    text_ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        800.0,
        600.0,
    );
    text_ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(None),
        800.0,
        600.0,
    );
    text_ctrl.apply_action(StudioAction::SetRadius(6.0), 800.0, 600.0);
    text_ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 800.0, 600.0);
    let custom_id = text_ctrl.view_model().custom_presets[0].id.clone();

    text_ctrl.apply_action(
        StudioAction::SetTextToolContent("ABC".to_owned()),
        800.0,
        600.0,
    );
    text_ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Text), 800.0, 600.0);
    let [tx, ty] = text_ctrl.doc_to_screen(48.0, 48.0);
    text_ctrl.begin_pointer(tx, ty, 1.0, 0.0);
    text_ctrl.end_pointer();
    assert!(text_ctrl.is_text_editing());

    let layers_before = text_ctrl.view_model().layers.len();
    text_ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset(custom_id),
        800.0,
        600.0,
    );
    assert!(
        !text_ctrl.is_text_editing(),
        "selecting a custom brush must commit & close open on-canvas text edit"
    );
    assert_eq!(text_ctrl.view_model().tool, ActiveTool::Pen);
    assert_eq!(text_ctrl.view_model().layers.len(), layers_before + 1);

    // Subsequent canvas click starts a brush stroke on the raster layer instead of text editing.
    text_ctrl.set_gpu_live_stroke_enabled(false);
    text_ctrl.apply_action(
        StudioAction::SelectLayer(text_ctrl.view_model().layers[1].id),
        800.0,
        600.0,
    );
    text_ctrl.apply_action(StudioAction::SetColor([0.9, 0.05, 0.05, 1.0]), 800.0, 600.0);
    let [bx, by] = text_ctrl.doc_to_screen(128.0, 128.0);
    text_ctrl.begin_pointer(bx, by, 1.0, 10.0);
    text_ctrl.end_pointer();
    assert!(!text_ctrl.is_text_editing());
    let drawn = text_ctrl.composite_committed_rgba().unwrap();
    let px = rgba_pixel_at(&drawn, 256, 128, 128);
    assert!(
        px[0] > 200 && px[2] < 120,
        "expected red stroke after closing text edit, got {px:?}"
    );
}

#[test]
fn m12_05_codex_round17_dedup_vector_reink_non_binary_and_standalone_texture_sync() {
    use saier_brush::{export_brush_package_with_assets, BrushPreset, CustomBrushTexture};
    use saier_scene::NodeContent;

    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-m12-r17-ctrl-{}-{uniq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let sync_dir = tmp_dir.join("sync");
    std::fs::create_dir_all(&sync_dir).unwrap();

    // 1. Standalone texture sync persistence when importing .saierbrush with an unreferenced paper texture.
    let mut plain_preset = BrushPreset::default_pen(8.0);
    plain_preset.id = "r17-plain-brush".to_owned();
    plain_preset.name = "Plain Synced".to_owned();
    plain_preset.texture_id = None;
    let standalone_alpha: Vec<u8> = (0..(16 * 16))
        .map(|i| if (i / 16 + i % 16) % 2 == 0 { 255 } else { 20 })
        .collect();
    let standalone_tex =
        CustomBrushTexture::new("Standalone Washi", 16, 16, standalone_alpha).unwrap();
    let pack_json = export_brush_package_with_assets(
        "StandaloneTexPack",
        std::slice::from_ref(&plain_preset),
        &[],
        &[("standalone-washi", &standalone_tex)],
    )
    .unwrap();
    let pack_path = tmp_dir.join("standalone_tex.saierbrush");
    std::fs::write(&pack_path, pack_json).unwrap();

    let mut ctrl_a = StudioController::new();
    ctrl_a.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        800.0,
        600.0,
    );
    ctrl_a.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir.clone())),
        800.0,
        600.0,
    );
    ctrl_a.apply_action(
        StudioAction::ImportBrushPackageFromPath(pack_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert!(
        ctrl_a
            .view_model()
            .custom_textures
            .iter()
            .any(|t| t.id == "standalone-washi"),
        "imported package texture must register on device A"
    );

    let mut ctrl_b = StudioController::new();
    ctrl_b.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir.clone())),
        800.0,
        600.0,
    );
    assert!(
        ctrl_b
            .view_model()
            .custom_textures
            .iter()
            .any(|t| t.name == "Standalone Washi"),
        "standalone package paper texture must persist across brush library sync"
    );

    // 2. Controller trajectory deduplication across repeated textured strokes + texture_strength_u8 retention.
    ctrl_a.apply_action(
        StudioAction::SelectCustomBrushTexture(Some("standalone-washi".to_owned())),
        800.0,
        600.0,
    );
    ctrl_a.apply_action(StudioAction::SetBrushTextureStrength(0.85), 800.0, 600.0);
    ctrl_a.apply_action(StudioAction::SetRadius(8.0), 800.0, 600.0);
    ctrl_a.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);

    for i in 0..5 {
        let y = 24.0 + (i as f32) * 18.0;
        let [sx0, sy0] = ctrl_a.doc_to_screen(16.0, y);
        let [sx1, sy1] = ctrl_a.doc_to_screen(96.0, y);
        ctrl_a.begin_pointer(sx0, sy0, 1.0, (i as f64) * 40.0);
        ctrl_a.move_pointer(sx1, sy1, 1.0, (i as f64) * 40.0 + 16.0);
        ctrl_a.end_pointer();
    }
    let paint_strokes: Vec<_> = ctrl_a
        .trajectory_strokes_for_test()
        .iter()
        .filter(|s| {
            !s.hover
                && s.brush_overrides
                    .as_ref()
                    .is_some_and(|ov| ov.texture_strength_u8.is_some())
        })
        .collect();
    assert_eq!(paint_strokes.len(), 5);
    assert!(paint_strokes[0]
        .brush_overrides
        .as_ref()
        .unwrap()
        .custom_texture
        .is_some());
    assert!(paint_strokes[0]
        .brush_overrides
        .as_ref()
        .unwrap()
        .custom_texture_ref
        .is_none());
    for later in &paint_strokes[1..] {
        let ov = later.brush_overrides.as_ref().unwrap();
        assert!(ov.custom_texture.is_none());
        assert!(ov.custom_texture_ref.is_some());
        assert!(ov.texture_strength_u8.is_some());
    }

    // 3. Raster-to-vector re-inking preserves active custom paper texture on resulting VectorStrokes.
    ctrl_a.apply_action(StudioAction::VectorizeActiveLayer, 800.0, 600.0);
    let vec_layer_id = ctrl_a.view_model().active_layer.unwrap().id;
    let snap = ctrl_a.store().snapshot("main").unwrap();
    let vec_node = snap.node(vec_layer_id).unwrap();
    let NodeContent::Vector { strokes, .. } = &vec_node.content else {
        panic!(
            "expected vector layer created by VectorizeActiveLayer, got {:?} ({})",
            vec_node.content,
            ctrl_a.view_model().status_message
        );
    };
    assert!(!strokes.is_empty());
    let st_style = strokes[0]
        .style
        .as_ref()
        .expect("re-inked vector stroke style");
    assert!(
        st_style.custom_texture.is_some(),
        "re-inked vector stroke must retain active custom paper texture"
    );
    assert!(st_style.texture_strength.is_some());

    // 4. Explicit `binary_mode: false` overrides legacy `binary_pen` tool_hint on activation.
    let mut non_binary_hint = BrushPreset::default_pen(5.0);
    non_binary_hint.id = "non-binary-hint-brush".to_owned();
    non_binary_hint.name = "Soft Binary Hint".to_owned();
    non_binary_hint.tool_hint = Some("binary_pen".to_owned());
    non_binary_hint.binary_mode = false;
    let nb_json = export_brush_package_with_assets(
        "NonBinaryHintPack",
        std::slice::from_ref(&non_binary_hint),
        &[],
        &[],
    )
    .unwrap();
    let nb_path = tmp_dir.join("non_binary_hint.saierbrush");
    std::fs::write(&nb_path, nb_json).unwrap();
    ctrl_a.apply_action(
        StudioAction::ImportBrushPackageFromPath(nb_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_ne!(
        ctrl_a.view_model().tool,
        ActiveTool::BinaryPen,
        "explicit binary_mode: false must not activate BinaryPen"
    );
    assert!(!ctrl_a.current_preset_for_test().binary_mode);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round18_tablet_gamma_save_reselect_and_bitmap_dim_ids_and_png_bounds() {
    use saier_brush::parse_brush_package_json;

    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-m12-r18-ctrl-{}-{uniq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // 1. Saving & reselecting a custom brush with non-default tablet pressure_gamma must not
    // double-multiply gamma, and export must write unmultiplied brush gamma.
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 64,
            height: 64,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(None),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetPressureGamma(2.0), 800.0, 600.0);
    let baseline_effective_gamma = ctrl.current_preset_for_test().pressure_size.gamma;
    assert!(
        (baseline_effective_gamma - 2.0).abs() < 1e-4,
        "expected effective gamma 2.0, got {baseline_effective_gamma}"
    );

    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 800.0, 600.0);
    let saved_id = ctrl.view_model().custom_presets[0].id.clone();
    let export_path = tmp_dir.join("exported_gamma.saierbrush");
    ctrl.apply_action(
        StudioAction::ExportBrushPackageToPath(export_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset(saved_id),
        800.0,
        600.0,
    );
    let reselected_gamma = ctrl.current_preset_for_test().pressure_size.gamma;
    assert!(
        (reselected_gamma - 2.0).abs() < 1e-4,
        "reselected brush must keep effective gamma 2.0 (not 4.0), got {reselected_gamma}"
    );
    let exported_json = std::fs::read_to_string(&export_path).unwrap();
    let exported_pkg = parse_brush_package_json(&exported_json).unwrap();
    assert!(
        (exported_pkg.presets[0].pressure_size.gamma - 1.0).abs() < 1e-4,
        "exported brush preset must retain brush gamma 1.0 without tablet multiplier, got {}",
        exported_pkg.presets[0].pressure_size.gamma
    );

    // 2. Two PNG tips with different dimensions (4x2 vs 2x4) and identical flattened alpha
    // produce distinct preset IDs on both direct import and folder import.
    let write_solid_png = |path: &std::path::Path, w: u32, h: u32| {
        let mut enc = png::Encoder::new(std::fs::File::create(path).unwrap(), w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let data = vec![255u8; (w as usize) * (h as usize) * 4];
        writer.write_image_data(&data).unwrap();
    };
    let direct_wide = tmp_dir.join("DirectWide.png");
    let direct_tall = tmp_dir.join("DirectTall.png");
    write_solid_png(&direct_wide, 4, 2);
    write_solid_png(&direct_tall, 2, 4);
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(direct_wide.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(direct_tall.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert!(
        ctrl.view_model()
            .custom_presets
            .iter()
            .any(|p| p.name == "DirectWide"),
        "expected DirectWide preset"
    );
    assert!(
        ctrl.view_model()
            .custom_presets
            .iter()
            .any(|p| p.name == "DirectTall"),
        "expected DirectTall preset (must not overwrite DirectWide)"
    );

    let folder_dir = tmp_dir.join("folder_dims");
    let elemap_dir = folder_dir.join("elemap");
    std::fs::create_dir_all(&elemap_dir).unwrap();
    write_solid_png(&elemap_dir.join("FolderWide.png"), 6, 2);
    write_solid_png(&elemap_dir.join("FolderTall.png"), 2, 6);
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(folder_dir.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert!(ctrl
        .view_model()
        .custom_presets
        .iter()
        .any(|p| p.name == "FolderWide"));
    assert!(ctrl
        .view_model()
        .custom_presets
        .iter()
        .any(|p| p.name == "FolderTall"));

    // 3. Oversized compressed PNG (5000x5000) is rejected before decoded allocation.
    let before_presets = ctrl.view_model().custom_presets.len();
    let bomb_png = tmp_dir.join("OversizedTip.png");
    {
        let mut enc = png::Encoder::new(std::fs::File::create(&bomb_png).unwrap(), 5000, 5000);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::One);
        let mut writer = enc.write_header().unwrap();
        let row = vec![0u8; 5000usize.div_ceil(8)];
        let mut sw = writer.stream_writer().unwrap();
        use std::io::Write as _;
        for _ in 0..5000 {
            sw.write_all(&row).unwrap();
        }
        sw.finish().unwrap();
    }
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(bomb_png.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().custom_presets.len(), before_presets);
    assert!(
        ctrl.view_model().status_message.contains("exceed")
            || ctrl.view_model().status_message.contains("failed"),
        "expected failure status for oversized PNG import, got: {}",
        ctrl.view_model().status_message
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round19_scurve_studio_persistence_and_saierbrushes_import() {
    use saier_brush::parse_brush_package_json;

    let tmp_dir = std::env::temp_dir().join(format!("saier_round19_studio_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(None),
        800.0,
        600.0,
    );

    // 1. Drop a `.saierbrushes` file with named S-curve size/opacity curves.
    let drop_path = tmp_dir.join("artist_set.saierbrushes");
    let drop_json = r#"{
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "scurve-brushes",
        "name": "SCurve Brushes",
        "license": "CC0-1.0",
        "presets": [{
            "id": "scurve-ink",
            "name": "SCurve Ink",
            "engine": "simple",
            "tipId": "round-hard",
            "size": 14,
            "opacity": 1.0,
            "spacing": 0.12,
            "hardness": 0.9,
            "toolHint": "pen",
            "minSizeRatio": 0.1,
            "maxSizeRatio": 1.0,
            "minOpacity": 0.2,
            "maxOpacity": 1.0,
            "sizeCurve": "s-curve",
            "opacityCurve": "ease-in-out"
        }]
    }"#;
    std::fs::write(&drop_path, drop_json).unwrap();
    ctrl.apply_action(StudioAction::DropFile(drop_path), 800.0, 600.0);

    let active = ctrl.current_preset_for_test();
    assert!(active.pressure_size.s_curve, "imported size s_curve lost");
    assert!(
        active.pressure_opacity.s_curve,
        "imported opacity s_curve lost"
    );

    // Switch away to Eraser and back to Pen: tool profile must preserve s_curve flags.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 800.0, 600.0);
    assert!(!ctrl.current_preset_for_test().pressure_size.s_curve);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    assert!(
        ctrl.current_preset_for_test().pressure_size.s_curve,
        "tool switch dropped brush_size_s_curve"
    );

    // Save custom preset + export .saierbrush and verify "s-curve" survives export.
    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 800.0, 600.0);
    let export_path = tmp_dir.join("reexported_scurve.saierbrush");
    ctrl.apply_action(
        StudioAction::ExportBrushPackageToPath(export_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let exported =
        parse_brush_package_json(&std::fs::read_to_string(&export_path).unwrap()).unwrap();
    assert!(exported.presets[0].pressure_size.s_curve);
    assert!(exported.presets[0].pressure_opacity.s_curve);

    // 2. OpenExternalFile accepts `.saierbrushes`.
    let ext_path = tmp_dir.join("ext_open.saierbrushes");
    let ext_json = drop_json
        .replace("\"scurve-ink\"", "\"ext-brushes-ink\"")
        .replace("\"SCurve Ink\"", "\"Ext Brushes Ink\"");
    std::fs::write(&ext_path, &ext_json).unwrap();
    ctrl.apply_action(StudioAction::OpenExternalFile(ext_path), 800.0, 600.0);
    assert!(ctrl
        .view_model()
        .custom_presets
        .iter()
        .any(|p| p.id == "ext-brushes-ink"));

    // 3. Directory scan accepts `.saierbrushes`.
    let scan_dir = tmp_dir.join("scan_pack_dir");
    std::fs::create_dir_all(&scan_dir).unwrap();
    let dir_json = drop_json
        .replace("\"scurve-ink\"", "\"dir-brushes-ink\"")
        .replace("\"SCurve Ink\"", "\"Dir Brushes Ink\"");
    std::fs::write(scan_dir.join("pack.saierbrushes"), &dir_json).unwrap();
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(scan_dir.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert!(ctrl
        .view_model()
        .custom_presets
        .iter()
        .any(|p| p.id == "dir-brushes-ink"));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round20_peaked_point_curve_and_abr_custom_license() {
    use saier_brush::parse_brush_package_json;

    let tmp_dir = std::env::temp_dir().join(format!("saier_round20_studio_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(None),
        800.0,
        600.0,
    );

    // 1. Peaked Points curve survives import -> tool switch -> save -> export.
    let pkg_path = tmp_dir.join("tent.saierbrush");
    let tent_json = r#"{
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "tent-pack",
        "name": "Tent Pack",
        "license": "CC-BY-4.0",
        "presets": [{
            "id": "tent-brush",
            "name": "Tent Brush",
            "engine": "simple",
            "tipId": "round-hard",
            "size": 12,
            "opacity": 1.0,
            "spacing": 0.12,
            "hardness": 0.9,
            "toolHint": "pen",
            "opacityCurve": [
                { "x": 0.0, "y": 0.0 },
                { "x": 0.5, "y": 1.0 },
                { "x": 1.0, "y": 0.0 }
            ]
        }]
    }"#;
    std::fs::write(&pkg_path, tent_json).unwrap();
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert!(
        (ctrl
            .current_preset_for_test()
            .pressure_opacity
            .evaluate(0.5)
            - 1.0)
            .abs()
            < 1e-4,
        "mid-pressure peak must be preserved on import"
    );

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    assert!(
        (ctrl
            .current_preset_for_test()
            .pressure_opacity
            .evaluate(0.5)
            - 1.0)
            .abs()
            < 1e-4,
        "mid-pressure peak must survive tool switches"
    );

    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 800.0, 600.0);
    let export_tent = tmp_dir.join("tent_export.saierbrush");
    ctrl.apply_action(
        StudioAction::ExportBrushPackageToPath(export_tent.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let parsed_tent =
        parse_brush_package_json(&std::fs::read_to_string(&export_tent).unwrap()).unwrap();
    assert!((parsed_tent.presets[0].pressure_opacity.evaluate(0.5) - 1.0).abs() < 1e-4);
    assert!((parsed_tent.presets[0].pressure_opacity.evaluate(1.0) - 0.0).abs() < 1e-4);

    // 2. Imported ABR exports as "custom" license rather than fabricating "CC0-1.0".
    let abr_path = tmp_dir.join("sample.abr");
    let mut v1_abr = Vec::new();
    v1_abr.extend_from_slice(&1u16.to_be_bytes());
    v1_abr.extend_from_slice(&1u16.to_be_bytes());
    v1_abr.extend_from_slice(&2u16.to_be_bytes());
    let mut body = vec![0u8; 10];
    body.extend_from_slice(&0i32.to_be_bytes());
    body.extend_from_slice(&0i32.to_be_bytes());
    body.extend_from_slice(&2i32.to_be_bytes());
    body.extend_from_slice(&2i32.to_be_bytes());
    body.extend_from_slice(&8i16.to_be_bytes());
    body.push(0);
    body.extend_from_slice(&[255, 200, 200, 255]);
    v1_abr.extend_from_slice(&(body.len() as u32).to_be_bytes());
    v1_abr.extend_from_slice(&body);
    std::fs::write(&abr_path, &v1_abr).unwrap();

    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(abr_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let abr_export = tmp_dir.join("abr_reexport.saierbrush");
    ctrl.apply_action(
        StudioAction::ExportBrushPackageToPath(abr_export.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let abr_pkg = parse_brush_package_json(&std::fs::read_to_string(&abr_export).unwrap()).unwrap();
    assert_eq!(abr_pkg.package.license, "custom");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round21_folder_budget_legacy_roles_and_binary_vector_texture() {
    use saier_brush::{
        export_brush_package_with_assets, BrushPreset, CustomBrushTexture, CustomBrushTip,
    };
    use saier_scene::VectorStrokeTexture;

    let tmp_dir = std::env::temp_dir().join(format!(
        "saier_round21_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let folder_dir = tmp_dir.join("folder_budget");
    let full_reject_dir = tmp_dir.join("full_reject");
    std::fs::create_dir_all(&folder_dir).unwrap();
    std::fs::create_dir_all(&full_reject_dir).unwrap();

    // 1. Folder import enforces cumulative decoded-asset memory budget atomically per package,
    // deduplicating exact repeats without double-counting and warning when assets are skipped.
    let tip_a =
        CustomBrushTip::new("budget-tip-a", "Budget Tip A", 32, 32, vec![220u8; 1024]).unwrap();
    let tip_a_dup = CustomBrushTip::new(
        "budget-tip-a",
        "Budget Tip A Dup",
        32,
        32,
        vec![220u8; 1024],
    )
    .unwrap();
    let tip_b =
        CustomBrushTip::new("budget-tip-b", "Budget Tip B", 32, 32, vec![160u8; 1024]).unwrap();
    let tip_c =
        CustomBrushTip::new("budget-tip-c", "Budget Tip C", 32, 32, vec![90u8; 1024]).unwrap();

    let mut p_a = BrushPreset::default_pen(12.0);
    p_a.id = "budget-brush-a".to_owned();
    p_a.name = "Budget Brush A".to_owned();
    p_a.tip_id = tip_a.id.clone();

    let mut p_dup = BrushPreset::default_pen(12.0);
    p_dup.id = "budget-brush-dup".to_owned();
    p_dup.name = "Budget Brush Dup".to_owned();
    p_dup.tip_id = tip_a_dup.id.clone();

    let mut p_big = BrushPreset::default_pen(12.0);
    p_big.id = "budget-brush-big".to_owned();
    p_big.name = "Budget Brush Big".to_owned();
    p_big.tip_id = tip_b.id.clone();
    p_big.dual_tip_id = Some(tip_c.id.clone());

    std::fs::write(
        folder_dir.join("01_a.saierbrush"),
        export_brush_package_with_assets("PackA", &[p_a], &[&tip_a], &[]).unwrap(),
    )
    .unwrap();
    std::fs::write(
        folder_dir.join("02_dup.saierbrush"),
        export_brush_package_with_assets("PackDup", &[p_dup], &[&tip_a_dup], &[]).unwrap(),
    )
    .unwrap();
    std::fs::write(
        folder_dir.join("03_big.saierbrush"),
        export_brush_package_with_assets("PackBig", &[p_big.clone()], &[&tip_b, &tip_c], &[])
            .unwrap(),
    )
    .unwrap();
    std::fs::write(
        full_reject_dir.join("too_big.saierbrush"),
        export_brush_package_with_assets("TooBig", &[p_big], &[&tip_b, &tip_c], &[]).unwrap(),
    )
    .unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        800.0,
        600.0,
    );
    let base_bytes = ctrl.total_custom_asset_bytes_for_test();
    ctrl.import_brush_directory_with_asset_budget_for_test(&folder_dir, 1500);
    assert!(
        ctrl.total_custom_asset_bytes_for_test()
            .saturating_sub(base_bytes)
            <= 1500,
        "cumulative decoded asset bytes must stay within budget"
    );
    let vm = ctrl.view_model();
    assert!(vm.custom_presets.iter().any(|p| p.id == "budget-brush-a"));
    assert!(vm.custom_presets.iter().any(|p| p.id == "budget-brush-dup"));
    assert!(
        !vm.custom_presets.iter().any(|p| p.id == "budget-brush-big"),
        "over-budget package must be skipped atomically without leaving dangling presets"
    );
    assert!(
        vm.status_message.contains("skipped remaining assets")
            || vm.status_message.contains("跳过剩余资产"),
        "unexpected status message: {}",
        vm.status_message
    );

    let mut ctrl_reject = StudioController::new();
    ctrl_reject.import_brush_directory_with_asset_budget_for_test(&full_reject_dir, 512);
    let reject_status = ctrl_reject.view_model().status_message;
    assert!(
        reject_status.contains("skipped remaining assets")
            || reject_status.contains("跳过剩余资产"),
        "expected budget warning even when all files exceed cap, got: {reject_status}"
    );

    // 2. Legacy packages without `toolHint` derive Studio active tool from `engine`.
    let role_cases = [
        (
            "role-air.saierbrush",
            "airbrush",
            0.0,
            0.0,
            ActiveTool::Airbrush,
        ),
        (
            "role-smudge.saierbrush",
            "smudge",
            0.0,
            0.0,
            ActiveTool::Smudge,
        ),
        (
            "role-wc.saierbrush",
            "smudge",
            0.4,
            0.7,
            ActiveTool::Watercolor,
        ),
        (
            "role-cal.saierbrush",
            "calligraphy",
            0.0,
            0.0,
            ActiveTool::Pen,
        ),
    ];
    for (file, engine, color_amount, wet_edge, expected_tool) in role_cases {
        if expected_tool == ActiveTool::Pen {
            ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Airbrush), 800.0, 600.0);
        }
        let path = tmp_dir.join(file);
        let json = format!(
            r#"{{
                "format": "saier.brush-package.v1",
                "version": 1,
                "packageId": "{engine}-pkg",
                "name": "{engine} Pkg",
                "presets": [{{
                    "id": "{file}-id",
                    "name": "{file}",
                    "engine": "{engine}",
                    "tipId": "round-soft",
                    "size": 16,
                    "opacity": 0.85,
                    "spacing": 0.2,
                    "hardness": 0.6,
                    "colorAmount": {color_amount},
                    "wetEdge": {wet_edge}
                }}]
            }}"#
        );
        std::fs::write(&path, json).unwrap();
        ctrl.apply_action(
            StudioAction::ImportBrushPackageFromPath(path.to_string_lossy().into_owned()),
            800.0,
            600.0,
        );
        assert_eq!(
            ctrl.view_model().tool,
            expected_tool,
            "engine `{engine}` (colorAmount={color_amount}) should activate {expected_tool:?}"
        );
    }

    // 3. BinaryPen freehand vector stroke retains custom paper texture and renders strictly binary pixels.
    let checker: Vec<u8> = (0..(4 * 4))
        .map(|i| if ((i % 4) + (i / 4)) % 2 == 0 { 255 } else { 0 })
        .collect();
    let tex = CustomBrushTexture::new("Binary Checker", 4, 4, checker).unwrap();
    let mut dummy = BrushPreset::default_pen(12.0);
    dummy.id = "tex-carrier".to_owned();
    let tex_pkg =
        export_brush_package_with_assets("BinaryTex", &[dummy], &[], &[("bin-checker", &tex)])
            .unwrap();
    let tex_path = tmp_dir.join("bin_tex.saierbrush");
    std::fs::write(&tex_path, tex_pkg).unwrap();
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(tex_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::BinaryPen),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetRadius(8.0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SelectCustomBrushTexture(Some("bin-checker".to_owned())),
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetBrushTextureStrength(0.95), 800.0, 600.0);

    let [p0x, p0y] = ctrl.doc_to_screen(24.0, 48.0);
    let [p1x, p1y] = ctrl.doc_to_screen(64.0, 48.0);
    ctrl.begin_pointer(p0x, p0y, 1.0, 1.0);
    ctrl.move_pointer(p1x, p1y, 1.0, 2.0);
    ctrl.end_pointer();

    let snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes,
        cached_tiles,
        ..
    } = &snap.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer");
    };
    assert_eq!(strokes.len(), 1);
    let custom_tex: Option<&VectorStrokeTexture> = strokes[0]
        .style
        .as_ref()
        .and_then(|s| s.custom_texture.as_ref());
    assert!(
        custom_tex.is_some(),
        "BinaryPen vector stroke must keep custom paper texture in VectorStrokeStyle"
    );
    let mut holes_in_core = 0usize;
    let mut painted_in_core = 0usize;
    for &tid in cached_tiles.values() {
        let tile = ctrl.store().pool().get(tid).unwrap();
        for (idx, &px) in tile.as_pixels().iter().enumerate() {
            assert!(
                px[3] == 0 || px[3] == u16::MAX,
                "binary vector stroke must remain strictly binary; got {}",
                px[3]
            );
            let x = (idx % 256) as i32;
            let y = (idx / 256) as i32;
            if (32..=56).contains(&x) && (44..=52).contains(&y) {
                if px[3] == 0 {
                    holes_in_core += 1;
                } else {
                    painted_in_core += 1;
                }
            }
        }
    }
    assert!(painted_in_core > 0 && holes_in_core > 0);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round22_smudge_ini_blending_dilution_and_ease_out_tool_switch() {
    let tmp_dir = std::env::temp_dir().join(format!("saier_round22_ctrl_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // 1. Imported SAI2 `.ini` with `type = smudge`, non-default blending & dilution honors both in `active_smudge_config`.
    let ini_path = tmp_dir.join("custom_smudge.ini");
    std::fs::write(
        &ini_path,
        "name = Custom Soft Smudge\ntype = smudge\nsize = 20\ndensity = 80\nblending = 40\ndilution = 35\npersistence = 60\n",
    )
    .unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(ini_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::Smudge);
    let cfg = ctrl.active_smudge_config_for_test();
    assert!(
        (cfg.blending - 0.40).abs() < 1e-3,
        "imported Smudge blending should be 0.40, got {}",
        cfg.blending
    );
    assert!(
        (cfg.dilution - 0.35).abs() < 1e-3,
        "imported Smudge dilution should be 0.35, got {}",
        cfg.dilution
    );

    // Built-in default Smudge profile retains blending = 1.0, dilution = 0.0.
    let mut fresh = StudioController::new();
    fresh.apply_action(StudioAction::SelectTool(ActiveTool::Smudge), 800.0, 600.0);
    let def_cfg = fresh.active_smudge_config_for_test();
    assert!((def_cfg.blending - 1.0).abs() < 1e-4);
    assert!(def_cfg.dilution.abs() < 1e-4);

    // 2. Imported `.saierbrush` with `ease-out` survives tool switches without collapsing to gamma.
    let ease_path = tmp_dir.join("ease_out.saierbrush");
    std::fs::write(
        &ease_path,
        r#"{
            "format": "saier.brush-package.v1",
            "version": 1,
            "packageId": "ease-out-ctrl",
            "name": "Ease Out Ctrl",
            "presets": [{
                "id": "ease-out-pen",
                "name": "Ease Out Pen",
                "engine": "simple",
                "tipId": "round-hard",
                "size": 12,
                "opacity": 1.0,
                "spacing": 0.15,
                "hardness": 0.9,
                "toolHint": "pen",
                "sizeCurve": "ease-out",
                "minSizeRatio": 0.0,
                "maxSizeRatio": 1.0
            }]
        }"#,
    )
    .unwrap();
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(ease_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert!(ctrl.current_preset_for_test().pressure_size.ease_out);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 800.0, 600.0);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 800.0, 600.0);
    let restored = ctrl.current_preset_for_test();
    assert!(restored.pressure_size.ease_out);
    assert!((restored.pressure_size.evaluate(0.25) - 0.4375).abs() < 1e-4);
    assert!((restored.pressure_size.evaluate(0.5) - 0.75).abs() < 1e-4);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round23_binary_vector_1px_opacity_drag_fill_batch_and_binary_blur_role() {
    use saier_studio::controller::SampleSourceMode;

    // 1. Binary Pen freehand stroke on vector layer preserves 1 px width (`pressure_size_max = 1.0`) and opacity.
    let mut ctrl_vec = StudioController::new();
    ctrl_vec.apply_action(
        StudioAction::NewCanvas {
            width: 96,
            height: 96,
        },
        800.0,
        600.0,
    );
    ctrl_vec.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl_vec.view_model().active_layer.unwrap().id;
    ctrl_vec.apply_action(
        StudioAction::SelectTool(ActiveTool::BinaryPen),
        800.0,
        600.0,
    );
    ctrl_vec.apply_action(StudioAction::SetRadius(0.5), 800.0, 600.0);
    ctrl_vec.apply_action(StudioAction::SetOpacity(0.4), 800.0, 600.0);
    ctrl_vec.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);

    let [vx0, vy0] = ctrl_vec.doc_to_screen(20.5, 48.5);
    let [vx1, vy1] = ctrl_vec.doc_to_screen(40.5, 48.5);
    ctrl_vec.begin_pointer(vx0, vy0, 1.0, 0.0);
    ctrl_vec.move_pointer(vx1, vy1, 1.0, 16.0);
    ctrl_vec.end_pointer();

    let vec_snap = ctrl_vec.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes,
        cached_tiles,
        ..
    } = &vec_snap.node(vec_id).unwrap().content
    else {
        panic!("expected vector layer");
    };
    assert_eq!(strokes.len(), 1);
    assert_eq!(strokes[0].opacity, Some(0.4));
    assert_eq!(
        strokes[0].style.as_ref().and_then(|s| s.pressure_size_max),
        Some(1.0)
    );
    let expected_alpha = (0.4 * f32::from(u16::MAX)).round() as u16;
    let mut min_y = usize::MAX;
    let mut max_y = 0usize;
    let mut painted = 0usize;
    for (&coord, &tid) in cached_tiles.iter() {
        let (_, oy) = coord.pixel_origin();
        let tile = ctrl_vec.store().pool().get(tid).unwrap();
        for (idx, &px) in tile.as_pixels().iter().enumerate() {
            if px[3] != 0 {
                let matches_stepped_binary = (1..=4).any(|k| {
                    let a = (1.0 - 0.6_f32.powi(k)) * f32::from(u16::MAX);
                    (f32::from(px[3]) - a).abs() <= 2.0
                });
                assert!(
                    px[3] >= expected_alpha.saturating_sub(2)
                        && px[3] < u16::MAX
                        && matches_stepped_binary,
                    "1px BinaryPen vector stroke must step non-AA 40% opacity (never opaque or AA fringe); got {}",
                    px[3]
                );
                let py = (oy + (idx / 256) as i32) as usize;
                min_y = min_y.min(py);
                max_y = max_y.max(py);
                painted += 1;
            }
        }
    }
    assert!(painted >= 15);
    assert_eq!(
        max_y - min_y + 1,
        1,
        "1px BinaryPen full-pressure vector stroke must stay 1px tall, got rows {min_y}..={max_y}"
    );

    // 2. Drag-fill across disconnected pockets produces identical pixels whether batched or split across events.
    let run_drag_fill = |split_events: bool| -> Vec<u8> {
        let mut c = StudioController::new();
        c.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 64,
            },
            1024.0,
            768.0,
        );
        c.set_gpu_live_stroke_enabled(false);
        let ref_layer_id = c.view_model().active_layer.unwrap().id;
        c.apply_action(
            StudioAction::SelectTool(ActiveTool::BinaryPen),
            1024.0,
            768.0,
        );
        c.apply_action(StudioAction::SetRadius(24.0), 1024.0, 768.0);
        c.apply_action(StudioAction::SetStabilizer(0.0), 1024.0, 768.0);

        let paint_bar = |ctrl: &mut StudioController, x0: f32, x1: f32, rgb: [f32; 3], t: f64| {
            ctrl.apply_action(
                StudioAction::SetColor([rgb[0], rgb[1], rgb[2], 1.0]),
                1024.0,
                768.0,
            );
            let [sx0, sy0] = ctrl.doc_to_screen(x0, 32.0);
            let [sx1, sy1] = ctrl.doc_to_screen(x1, 32.0);
            ctrl.begin_pointer(sx0, sy0, 1.0, t);
            ctrl.move_pointer(sx1, sy1, 1.0, t + 5.0);
            ctrl.end_pointer();
        };
        // Region 0 (gray 102)
        paint_bar(&mut c, 12.0, 26.0, [102.0 / 255.0; 3], 1.0);
        // Pocket A (gray 110)
        paint_bar(&mut c, 46.0, 56.0, [110.0 / 255.0; 3], 10.0);
        // Pocket B right half (gray 128) and left half (gray 95)
        paint_bar(&mut c, 84.0, 96.0, [128.0 / 255.0; 3], 20.0);
        paint_bar(&mut c, 70.0, 82.0, [95.0 / 255.0; 3], 30.0);

        // Black divider walls separating Region 0 | Pocket A | Pocket B
        c.apply_action(StudioAction::SetRadius(1.5), 1024.0, 768.0);
        c.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 1024.0, 768.0);
        for (idx, wx) in [36.0f32, 64.0, 108.0].into_iter().enumerate() {
            let [wx0, wy0] = c.doc_to_screen(wx, 4.0);
            let [wx1, wy1] = c.doc_to_screen(wx, 60.0);
            c.begin_pointer(wx0, wy0, 1.0, 40.0 + (idx as f64) * 10.0);
            c.move_pointer(wx1, wy1, 1.0, 45.0 + (idx as f64) * 10.0);
            c.end_pointer();
        }

        c.apply_action(
            StudioAction::SetLayerSelectionSource(ref_layer_id, true),
            1024.0,
            768.0,
        );
        c.apply_action(StudioAction::AddRasterLayer, 1024.0, 768.0);
        c.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            1024.0,
            768.0,
        );
        c.apply_action(
            StudioAction::SetFillSampleMode(SampleSourceMode::LineArt),
            1024.0,
            768.0,
        );
        c.apply_action(StudioAction::SetFillTolerance(20.0 / 255.0), 1024.0, 768.0);
        c.apply_action(StudioAction::SetFillCloseGap(0), 1024.0, 768.0);
        c.apply_action(StudioAction::SetFillExpand(0), 1024.0, 768.0);
        c.apply_action(StudioAction::SetColor([0.9, 0.1, 0.1, 1.0]), 1024.0, 768.0);

        let [s0x, s0y] = c.doc_to_screen(18.0, 32.0);
        let [s1x, s1y] = c.doc_to_screen(50.0, 32.0);
        let [s2x, s2y] = c.doc_to_screen(74.0, 32.0);
        c.begin_pointer(s0x, s0y, 1.0, 100.0);
        if split_events {
            c.move_pointer(s1x, s1y, 1.0, 110.0);
            c.move_pointer(s2x, s2y, 1.0, 120.0);
        } else {
            c.move_pointer(s2x, s2y, 1.0, 110.0);
        }
        c.end_pointer();
        c.composite_committed_rgba().unwrap()
    };
    let batched_fill = run_drag_fill(false);
    let split_fill = run_drag_fill(true);
    assert_eq!(
        batched_fill, split_fill,
        "drag-fill output must be invariant to pointer event batching"
    );

    // 3. Importing a brush with `toolHint: "blur", binaryMode: true` keeps ActiveTool::Blur (does not paint FG green).
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier_round23_ctrl_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let blur_bin_path = tmp_dir.join("binary_blur.saierbrush");
    std::fs::write(
        &blur_bin_path,
        r#"{
            "format": "saier.brush-package.v1",
            "version": 1,
            "packageId": "bin-blur",
            "name": "Binary Blur",
            "presets": [{
                "id": "bin-blur-id",
                "name": "Binary Blur",
                "engine": "smudge",
                "toolHint": "blur",
                "binaryMode": true,
                "tipId": "round-hard",
                "size": 16,
                "opacity": 0.9,
                "spacing": 0.15,
                "hardness": 0.5
            }]
        }"#,
    )
    .unwrap();

    let mut ctrl_role = StudioController::new();
    ctrl_role.apply_action(
        StudioAction::NewCanvas {
            width: 64,
            height: 64,
        },
        800.0,
        600.0,
    );
    ctrl_role.set_gpu_live_stroke_enabled(false);
    // Paint left half red, right half blue.
    ctrl_role.apply_action(
        StudioAction::SelectTool(ActiveTool::BinaryPen),
        800.0,
        600.0,
    );
    ctrl_role.apply_action(StudioAction::SetRadius(24.0), 800.0, 600.0);
    ctrl_role.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
    let [lx0, ly0] = ctrl_role.doc_to_screen(12.0, 32.0);
    let [lx1, ly1] = ctrl_role.doc_to_screen(18.0, 32.0);
    ctrl_role.begin_pointer(lx0, ly0, 1.0, 1.0);
    ctrl_role.move_pointer(lx1, ly1, 1.0, 2.0);
    ctrl_role.end_pointer();
    ctrl_role.apply_action(StudioAction::SetColor([0.0, 0.0, 1.0, 1.0]), 800.0, 600.0);
    let [rx0, ry0] = ctrl_role.doc_to_screen(46.0, 32.0);
    let [rx1, ry1] = ctrl_role.doc_to_screen(52.0, 32.0);
    ctrl_role.begin_pointer(rx0, ry0, 1.0, 5.0);
    ctrl_role.move_pointer(rx1, ry1, 1.0, 6.0);
    ctrl_role.end_pointer();

    ctrl_role.apply_action(
        StudioAction::ImportBrushPackageFromPath(blur_bin_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl_role.view_model().tool, ActiveTool::Blur);
    assert!(ctrl_role.current_preset_for_test().binary_mode);

    ctrl_role.apply_action(StudioAction::SetColor([0.0, 1.0, 0.0, 1.0]), 800.0, 600.0);
    let [bx0, by0] = ctrl_role.doc_to_screen(28.0, 32.0);
    let [bx1, by1] = ctrl_role.doc_to_screen(36.0, 32.0);
    ctrl_role.begin_pointer(bx0, by0, 1.0, 10.0);
    ctrl_role.move_pointer(bx1, by1, 1.0, 20.0);
    ctrl_role.end_pointer();
    let blurred_rgba = ctrl_role.composite_committed_rgba().unwrap();
    let center_px = &blurred_rgba[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4];
    assert!(
        center_px[1] < 20,
        "Blur brush with binaryMode must soften existing pixels without depositing foreground green; got {:?}",
        center_px
    );

    // Importing `toolHint: "airbrush", binaryMode: true` activates Airbrush while emitting strictly binary dabs.
    let air_bin_path = tmp_dir.join("binary_airbrush.saierbrush");
    std::fs::write(
        &air_bin_path,
        r#"{
            "format": "saier.brush-package.v1",
            "version": 1,
            "packageId": "bin-air",
            "name": "Binary Airbrush",
            "presets": [{
                "id": "bin-air-id",
                "name": "Binary Airbrush",
                "engine": "airbrush",
                "toolHint": "airbrush",
                "binaryMode": true,
                "tipId": "round-soft",
                "size": 12,
                "opacity": 1.0,
                "spacing": 0.2,
                "hardness": 0.4
            }]
        }"#,
    )
    .unwrap();
    ctrl_role.apply_action(StudioAction::AddRasterLayer, 800.0, 600.0);
    ctrl_role.apply_action(
        StudioAction::ImportBrushPackageFromPath(air_bin_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl_role.view_model().tool, ActiveTool::Airbrush);
    assert!(ctrl_role.current_preset_for_test().binary_mode);
    let air_layer = ctrl_role.view_model().active_layer.unwrap().id;
    let [ax0, ay0] = ctrl_role.doc_to_screen(24.0, 32.0);
    ctrl_role.begin_pointer(ax0, ay0, 1.0, 30.0);
    ctrl_role.end_pointer();
    let snap_air = ctrl_role.store().snapshot("main").unwrap();
    let mut air_opaque = 0usize;
    for &tid in snap_air.node(air_layer).unwrap().tiles().unwrap().values() {
        let tile = ctrl_role.store().pool().get(tid).unwrap();
        for &px in tile.as_pixels() {
            assert!(
                px[3] == 0 || px[3] == u16::MAX,
                "Airbrush + binaryMode must paint zero anti-aliasing; got {}",
                px[3]
            );
            if px[3] == u16::MAX {
                air_opaque += 1;
            }
        }
    }
    assert!(air_opaque > 0);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round24_binary_vector_preset_and_abr_activates_pen() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-round24-vec-abr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // 1. Imported preset whose id collides with `"pen"` while setting `binaryMode: true`
    // retains strictly binary vector pixels across live commit and `.saier` reload.
    let bin_pen_path = tmp_dir.join("binary_id_pen.saierbrush");
    std::fs::write(
        &bin_pen_path,
        r#"{
            "format": "saier.brush-package.v1",
            "version": 1,
            "packageId": "bin-id-pen-pkg",
            "name": "Binary ID Pen",
            "presets": [{
                "id": "pen",
                "name": "Binary ID Pen",
                "engine": "simple",
                "toolHint": "pen",
                "binaryMode": true,
                "tipId": "round-soft",
                "size": 10,
                "opacity": 1.0,
                "spacing": 0.2,
                "hardness": 0.25
            }]
        }"#,
    )
    .unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 96,
            height: 64,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetStabilizerLevel(0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(bin_pen_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::Pen);
    assert!(ctrl.current_preset_for_test().binary_mode);

    let [sx0, sy0] = ctrl.doc_to_screen(20.0, 32.0);
    let [sx1, sy1] = ctrl.doc_to_screen(64.0, 32.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 16.0);
    ctrl.end_pointer();

    let snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes,
        cached_tiles,
        ..
    } = &snap.node(vec_id).unwrap().content
    else {
        panic!("expected Vector layer");
    };
    assert_eq!(strokes.len(), 1);
    assert_eq!(
        strokes[0].style.as_ref().and_then(|s| s.binary_mode),
        Some(true),
        "vector stroke must record binary_mode override even when id resolves to pen"
    );
    let mut opaque_count = 0usize;
    for &tid in cached_tiles.values() {
        let tile = ctrl.store().pool().get(tid).unwrap();
        for &px in tile.as_pixels() {
            assert!(
                px[3] == 0 || px[3] == u16::MAX,
                "binary preset on vector layer must have zero anti-aliasing, got {}",
                px[3]
            );
            if px[3] == u16::MAX {
                opaque_count += 1;
            }
        }
    }
    assert!(opaque_count > 0);

    // Save/load `.saier` preserves `binary_mode` and re-rasterization stays strictly binary.
    let project_path = tmp_dir.join("binary_vec.saier");
    {
        let mut db = saier_storage::SaierProjectDb::open(&project_path).unwrap();
        db.save_store(ctrl.store()).unwrap();
        db.checkpoint_and_close().unwrap();
    }
    let reloaded = saier_storage::SaierProjectDb::open_readonly(&project_path)
        .unwrap()
        .load_store()
        .unwrap();
    let rs = reloaded.snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: reloaded_strokes,
        ..
    } = &rs.node(vec_id).unwrap().content
    else {
        panic!("expected reloaded Vector layer");
    };
    assert_eq!(
        reloaded_strokes[0]
            .style
            .as_ref()
            .and_then(|s| s.binary_mode),
        Some(true)
    );
    let rerast = saier_brush::rasterize_vector_strokes_to_tiles_bounded(
        reloaded_strokes,
        false,
        saier_brush::VectorRasterLimits::for_lineart_conversion(96, 64),
    )
    .unwrap();
    for tile in rerast.values() {
        for &px in tile.as_pixels() {
            assert!(
                px[3] == 0 || px[3] == u16::MAX,
                "re-rasterized reloaded binary vector stroke must stay binary, got {}",
                px[3]
            );
        }
    }

    // Reassigning selected vector stroke to `"pencil"` clears `binary_mode`.
    ctrl.apply_action(
        StudioAction::SelectVectorStroke {
            stroke_id: strokes[0].id,
            additive: false,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SetSelectedVectorStrokesBrushPreset("pencil".to_owned()),
        800.0,
        600.0,
    );
    let snap_pencil = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: pencil_strokes,
        ..
    } = &snap_pencil.node(vec_id).unwrap().content
    else {
        panic!("expected Vector layer");
    };
    assert_eq!(
        pencil_strokes[0].style.as_ref().and_then(|s| s.binary_mode),
        None,
        "switching selected vector stroke to pencil must clear binary_mode override"
    );

    // 2. Activating an imported `.abr` while Watercolor is active switches to ActiveTool::Pen.
    let abr_path = tmp_dir.join("pen_role.abr");
    let mut abr = Vec::new();
    abr.extend_from_slice(&1u16.to_be_bytes());
    abr.extend_from_slice(&1u16.to_be_bytes());
    abr.extend_from_slice(&2u16.to_be_bytes());
    let mut body = vec![0u8; 10];
    for v in [0i32, 0, 4, 4] {
        body.extend_from_slice(&v.to_be_bytes());
    }
    body.extend_from_slice(&8i16.to_be_bytes());
    body.push(0);
    body.extend_from_slice(&[255u8; 16]);
    abr.extend_from_slice(&(body.len() as u32).to_be_bytes());
    abr.extend_from_slice(&body);
    std::fs::write(&abr_path, abr).unwrap();

    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Watercolor),
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::Watercolor);
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(abr_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(
        ctrl.view_model().tool,
        ActiveTool::Pen,
        "imported ABR preset must switch tool from Watercolor to Pen"
    );
    assert_eq!(
        ctrl.current_preset_for_test().tool_hint.as_deref(),
        Some("pen")
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round26_vector_stroke_preserves_imported_pressure_curves() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier_round26_vec_curves_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // Custom pen preset with piecewise `sizeCurve` (boosting p=0.5 -> 0.9) and S-curve `opacityCurve`
    // (`min=0.1, max=0.8` -> p=0.25 yields low opacity ~0.1875).
    let curved_path = tmp_dir.join("curved_vec_pen.saierbrush");
    std::fs::write(
        &curved_path,
        r#"{
            "format": "saier.brush-package.v1",
            "version": 1,
            "packageId": "curved-vec-pen-pkg",
            "name": "Curved Vector Pen",
            "presets": [{
                "id": "pen-curved-vec",
                "name": "Curved Vector Pen",
                "engine": "simple",
                "toolHint": "pen",
                "tipId": "round-hard",
                "size": 24,
                "opacity": 1.0,
                "spacing": 0.25,
                "hardness": 1.0,
                "sizeCurve": [
                    {"x": 0.0, "y": 0.1},
                    {"x": 0.5, "y": 0.9},
                    {"x": 1.0, "y": 1.0}
                ],
                "opacityCurve": {
                    "kind": "s-curve",
                    "gamma": 1.0,
                    "min": 0.1,
                    "max": 0.8
                }
            }]
        }"#,
    )
    .unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 96,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetStabilizerLevel(0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(curved_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );

    // Draw stroke 0: mid-pressure (0.5) horizontal line where piecewise size curve lifts radius to 0.9x.
    let [sx0, sy0] = ctrl.doc_to_screen(24.0, 32.0);
    let [sx1, sy1] = ctrl.doc_to_screen(92.0, 32.0);
    ctrl.begin_pointer(sx0, sy0, 0.5, 0.0);
    ctrl.move_pointer(sx1, sy1, 0.5, 16.0);
    ctrl.end_pointer();

    // Draw stroke 1: single light-pressure (0.25) tap where S-curve opacity limits alpha well below opaque.
    let [tx, ty] = ctrl.doc_to_screen(40.0, 72.0);
    ctrl.begin_pointer(tx, ty, 0.25, 0.0);
    ctrl.end_pointer();

    let snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &snap.node(vec_id).unwrap().content else {
        panic!("expected Vector layer");
    };
    assert_eq!(strokes.len(), 2);

    let style0 = strokes[0]
        .style
        .as_ref()
        .expect("vector stroke style must preserve pressure curves");
    let size_curve = style0
        .pressure_size
        .as_ref()
        .expect("pressure_size curve must be preserved");
    assert_eq!(
        size_curve.points.as_deref(),
        Some(&[[0.0, 0.1], [0.5, 0.9], [1.0, 1.0]][..])
    );
    let op_curve = style0
        .pressure_opacity
        .as_ref()
        .expect("pressure_opacity curve must be preserved");
    assert!(op_curve.s_curve);
    assert!((op_curve.min - 0.1).abs() < 1e-4);
    assert!((op_curve.max - 0.8).abs() < 1e-4);

    // Verify rasterized output honors BOTH custom pressure curves:
    // 1) Stroke 0 vertical span at x=56 is taller than if the piecewise sizeCurve were stripped.
    let limits = saier_brush::VectorRasterLimits::for_lineart_conversion(128, 96);
    let curved_line_tiles =
        saier_brush::rasterize_vector_strokes_to_tiles_bounded(&strokes[0..1], false, limits)
            .unwrap();
    let mut stripped_line = strokes[0].clone();
    if let Some(ref mut s) = stripped_line.style {
        s.pressure_size = None;
        s.pressure_opacity = None;
    }
    let plain_line_tiles =
        saier_brush::rasterize_vector_strokes_to_tiles_bounded(&[stripped_line], false, limits)
            .unwrap();
    let count_col_y =
        |tiles: &std::collections::HashMap<saier_scene::TileCoord, saier_scene::TileBuffer>| {
            let mut ys = 0usize;
            for y in 0..96u32 {
                let tc = saier_scene::TileCoord { x: 0, y: 0 };
                if let Some(tile) = tiles.get(&tc) {
                    if tile.get_pixel(56, y)[3] > 0 {
                        ys += 1;
                    }
                }
            }
            ys
        };
    let curved_height = count_col_y(&curved_line_tiles);
    let plain_height = count_col_y(&plain_line_tiles);
    assert!(
        curved_height > plain_height + 3,
        "piecewise sizeCurve must widen vector stroke at p=0.5: curved={curved_height}, plain={plain_height}"
    );

    // 2) Stroke 1 single light-pressure tap keeps soft opacity (~0.1875) vs full opaque without opacityCurve.
    let tap_tiles =
        saier_brush::rasterize_vector_strokes_to_tiles_bounded(&strokes[1..2], false, limits)
            .unwrap();
    let max_tap_alpha = tap_tiles
        .values()
        .flat_map(|t| t.as_pixels().iter().map(|p| p[3]))
        .max()
        .unwrap_or(0);
    assert!(
        max_tap_alpha > 0 && max_tap_alpha < (u16::MAX / 2),
        "S-curve opacityCurve must attenuate light-pressure tap alpha, got {max_tap_alpha}"
    );

    // Save/load `.saier` preserves both curves and rasterization matches bit-for-bit.
    let project_path = tmp_dir.join("curved_vec.saier");
    {
        let mut db = saier_storage::SaierProjectDb::open(&project_path).unwrap();
        db.save_store(ctrl.store()).unwrap();
        db.checkpoint_and_close().unwrap();
    }
    let reloaded = saier_storage::SaierProjectDb::open_readonly(&project_path)
        .unwrap()
        .load_store()
        .unwrap();
    let rs = reloaded.snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: reloaded_strokes,
        ..
    } = &rs.node(vec_id).unwrap().content
    else {
        panic!("expected reloaded Vector layer");
    };
    assert_eq!(reloaded_strokes[0].style, strokes[0].style);
    let reloaded_tap_tiles = saier_brush::rasterize_vector_strokes_to_tiles_bounded(
        &reloaded_strokes[1..2],
        false,
        limits,
    )
    .unwrap();
    let reloaded_max_tap_alpha = reloaded_tap_tiles
        .values()
        .flat_map(|t| t.as_pixels().iter().map(|p| p[3]))
        .max()
        .unwrap_or(0);
    assert_eq!(reloaded_max_tap_alpha, max_tap_alpha);

    // Reassigning selected stroke to `"pencil"` clears both imported pressure curve overrides.
    ctrl.apply_action(
        StudioAction::SelectVectorStroke {
            stroke_id: strokes[0].id,
            additive: false,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SetSelectedVectorStrokesBrushPreset("pencil".to_owned()),
        800.0,
        600.0,
    );
    let snap_pencil = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector {
        strokes: pencil_strokes,
        ..
    } = &snap_pencil.node(vec_id).unwrap().content
    else {
        panic!("expected Vector layer");
    };
    let updated_style = pencil_strokes[0].style.as_ref().unwrap();
    assert_eq!(updated_style.pressure_size, None);
    assert_eq!(updated_style.pressure_opacity, None);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round27_drag_fill_expand_bitmap_tool_hint_and_folder_scan_candidates() {
    assert!((saier_scene::MIN_LAYER_PAPER_SCALE - 0.1).abs() < 1e-6);
    assert!((saier_scene::MAX_LAYER_PAPER_SCALE - 10.0).abs() < 1e-6);

    // 1. Positive-expand drag fill must still flood an adjacent region entered through the
    //    expanded border strip without double-blending the overlap.
    {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 64,
                height: 64,
            },
            800.0,
            600.0,
        );
        let line_id = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::BinaryPen),
            800.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::SetRadius(0.6), 800.0, 600.0);
        ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
        for x in [8.5f32, 24.5, 48.5] {
            let [x0, y0] = ctrl.doc_to_screen(x, 8.5);
            let [x1, y1] = ctrl.doc_to_screen(x, 56.5);
            ctrl.begin_pointer(x0, y0, 1.0, 1.0);
            ctrl.move_pointer(x1, y1, 1.0, 2.0);
            ctrl.end_pointer();
        }
        for y in [8.5f32, 56.5] {
            let [x0, y0] = ctrl.doc_to_screen(8.5, y);
            let [x1, y1] = ctrl.doc_to_screen(48.5, y);
            ctrl.begin_pointer(x0, y0, 1.0, 3.0);
            ctrl.move_pointer(x1, y1, 1.0, 4.0);
            ctrl.end_pointer();
        }
        ctrl.apply_action(
            StudioAction::SetLayerSelectionSource(line_id, true),
            800.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::AddRasterLayer, 800.0, 600.0);
        let fill_id = ctrl.view_model().active_layer.unwrap().id;

        ctrl.apply_action(
            StudioAction::SelectTool(ActiveTool::FloodFill),
            800.0,
            600.0,
        );
        ctrl.apply_action(
            StudioAction::SetFillSampleMode(saier_studio::controller::SampleSourceMode::LineArt),
            800.0,
            600.0,
        );
        ctrl.apply_action(StudioAction::SetFillCloseGap(0), 800.0, 600.0);
        ctrl.apply_action(StudioAction::SetFillExpand(3), 800.0, 600.0);
        ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 0.5]), 800.0, 600.0);

        // Start inside Region A (x=9..23). Expand=3 dilates over wall x=24 into x=25..27.
        // Drag ends at x=26 (inside the dilated strip, never reaching x>=28).
        let [sx, sy] = ctrl.doc_to_screen(16.5, 32.5);
        let [ex, ey] = ctrl.doc_to_screen(26.5, 32.5);
        ctrl.begin_pointer(sx, sy, 1.0, 10.0);
        ctrl.move_pointer(ex, ey, 1.0, 20.0);
        ctrl.end_pointer();

        let snap = ctrl.store().snapshot("main").unwrap();
        let tile_id = *snap
            .node(fill_id)
            .unwrap()
            .tiles()
            .unwrap()
            .get(&saier_scene::TileCoord { x: 0, y: 0 })
            .unwrap();
        let tile = ctrl.store().pool().get(tile_id).unwrap();
        let px_a = tile.get_pixel(16, 32);
        let px_strip = tile.get_pixel(26, 32);
        let px_b_far = tile.get_pixel(36, 32);
        assert!(
            px_a[3] > 28_000 && px_a[3] < 40_000,
            "expected ~50% semi-transparent fill in region A, got {px_a:?}"
        );
        assert_eq!(
            px_b_far, px_a,
            "region B far interior must fill when drag seed lands inside expanded border strip"
        );
        assert_eq!(
            px_strip[3], px_a[3],
            "overlapping expanded border strip must not double-blend"
        );
    }

    // 2. Standalone PNG brush import + folder elemap import assign `tool_hint = "pen"`, and
    //    300 unrelated files in the root folder must not exhaust the 256-file import budget.
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier_round27_bitmap_folder_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let encode_gray_rgba_png = |path: &std::path::Path, w: u32, h: u32, v: u8| {
        let mut raw = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut raw, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            let mut rgba = vec![0u8; (w * h * 4) as usize];
            for px in rgba.as_chunks_mut::<4>().0 {
                px.copy_from_slice(&[v, v, v, 255]);
            }
            writer.write_image_data(&rgba).unwrap();
        }
        std::fs::write(path, raw).unwrap();
    };

    let standalone_png = tmp_dir.join("leaf_stamp.png");
    encode_gray_rgba_png(&standalone_png, 8, 8, 220);

    let folder_root = tmp_dir.join("sai2_folder");
    std::fs::create_dir_all(folder_root.join("brushf")).unwrap();
    std::fs::create_dir_all(folder_root.join("elemap")).unwrap();
    std::fs::create_dir_all(folder_root.join("papertex")).unwrap();
    for i in 0..300 {
        std::fs::write(folder_root.join(format!("junk_{i:03}.txt")), b"ignore").unwrap();
    }
    std::fs::write(
        folder_root.join("brushf/ink_line.ini"),
        "name = Folder Ink\ntype = pen\nsize = 14\nhardness = 90\n",
    )
    .unwrap();
    encode_gray_rgba_png(&folder_root.join("elemap/star_tip.png"), 8, 8, 180);
    encode_gray_rgba_png(&folder_root.join("papertex/grain.png"), 8, 8, 140);

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::Watercolor),
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(standalone_png.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::Pen);
    assert_eq!(
        ctrl.current_preset_for_test().tool_hint.as_deref(),
        Some("pen")
    );

    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(folder_root.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let vm = ctrl.view_model();
    assert!(
        vm.custom_presets.iter().any(|p| p.name == "Folder Ink"),
        "brushf/ink_line.ini must still be imported after 300 unrelated root files"
    );
    assert!(
        !vm.custom_textures.is_empty(),
        "papertex/grain.png must still be imported after 300 unrelated root files"
    );
    let star_tip_id = vm
        .custom_presets
        .iter()
        .find(|p| p.name == "star_tip")
        .expect("elemap/star_tip.png must create preset")
        .id
        .clone();
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Airbrush), 800.0, 600.0);
    assert_eq!(ctrl.view_model().tool, ActiveTool::Airbrush);
    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset(star_tip_id),
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::Pen);
    assert_eq!(
        ctrl.current_preset_for_test().tool_hint.as_deref(),
        Some("pen")
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round28_reimport_preserves_org_binary_vector_texture_and_bucket_wave() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier_round28_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // 1. Re-importing the exact same .ini or .abr preserves renamed brush names, custom groups, and sort order.
    let sync_dir = tmp_dir.join("sync_lib");
    let ini_path = tmp_dir.join("org_ink.ini");
    std::fs::write(&ini_path, "name = Source Ink\ntype = pen\nsize = 12\n").unwrap();

    let abr_path = tmp_dir.join("org_stamp.abr");
    let mut abr = Vec::new();
    abr.extend_from_slice(&1u16.to_be_bytes());
    abr.extend_from_slice(&1u16.to_be_bytes());
    abr.extend_from_slice(&2u16.to_be_bytes());
    let mut body = vec![0u8; 10];
    for v in [0i32, 0, 4, 4] {
        body.extend_from_slice(&v.to_be_bytes());
    }
    body.extend_from_slice(&8i16.to_be_bytes());
    body.push(0);
    body.extend_from_slice(&[255u8; 16]);
    abr.extend_from_slice(&(body.len() as u32).to_be_bytes());
    abr.extend_from_slice(&body);
    std::fs::write(&abr_path, abr).unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir.clone())),
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(ini_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(abr_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let ini_id = ctrl
        .view_model()
        .custom_presets
        .iter()
        .find(|p| p.name == "Source Ink")
        .unwrap()
        .id
        .clone();
    let abr_id = ctrl
        .view_model()
        .custom_presets
        .iter()
        .find(|p| p.id != ini_id)
        .unwrap()
        .id
        .clone();

    ctrl.apply_action(
        StudioAction::RenameCustomBrushPreset {
            id: ini_id.clone(),
            name: "Renamed SAI Ink".to_owned(),
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SetCustomBrushPresetGroup {
            id: ini_id.clone(),
            group: Some("My Lineart".to_owned()),
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::RenameCustomBrushPreset {
            id: abr_id.clone(),
            name: "Renamed ABR Tip".to_owned(),
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::SetCustomBrushPresetGroup {
            id: abr_id.clone(),
            group: Some("My Stamps".to_owned()),
        },
        800.0,
        600.0,
    );
    let ini_sort_before = ctrl
        .view_model()
        .custom_presets
        .iter()
        .find(|p| p.id == ini_id)
        .unwrap()
        .sort_order;
    let abr_sort_before = ctrl
        .view_model()
        .custom_presets
        .iter()
        .find(|p| p.id == abr_id)
        .unwrap()
        .sort_order;

    // Re-import exact same .ini and .abr files.
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(ini_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(abr_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );

    let vm_after = ctrl.view_model();
    assert_eq!(vm_after.custom_presets.len(), 2);
    let ini_after = vm_after
        .custom_presets
        .iter()
        .find(|p| p.id == ini_id)
        .unwrap();
    let abr_after = vm_after
        .custom_presets
        .iter()
        .find(|p| p.id == abr_id)
        .unwrap();
    assert_eq!(ini_after.name, "Renamed SAI Ink");
    assert_eq!(ini_after.group.as_deref(), Some("My Lineart"));
    assert_eq!(ini_after.sort_order, ini_sort_before);
    assert_eq!(abr_after.name, "Renamed ABR Tip");
    assert_eq!(abr_after.group.as_deref(), Some("My Stamps"));
    assert_eq!(abr_after.sort_order, abr_sort_before);

    let mut reloaded = StudioController::new();
    reloaded.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir)),
        800.0,
        600.0,
    );
    let reloaded_vm = reloaded.view_model();
    let ini_reloaded = reloaded_vm
        .custom_presets
        .iter()
        .find(|p| p.id == ini_id)
        .unwrap();
    assert_eq!(ini_reloaded.name, "Renamed SAI Ink");
    assert_eq!(ini_reloaded.group.as_deref(), Some("My Lineart"));

    // 2. Non-BinaryPen preset with binaryMode: true retains hardness & procedural texture on vector layer.
    let bin_pencil_path = tmp_dir.join("binary_pencil.saierbrush");
    std::fs::write(
        &bin_pencil_path,
        r#"{
            "format": "saier.brush-package.v1",
            "version": 1,
            "packageId": "bin-pencil-pkg",
            "name": "Binary Textured Pencil",
            "presets": [{
                "id": "binary-textured-pencil",
                "name": "Binary Textured Pencil",
                "engine": "simple",
                "toolHint": "pencil",
                "binaryMode": true,
                "tipId": "round-hard",
                "size": 18,
                "opacity": 1.0,
                "minOpacity": 1.0,
                "spacing": 0.25,
                "hardness": 0.35,
                "paperTextureId": "paper_grain",
                "paperTextureStrength": 0.85
            }]
        }"#,
    )
    .unwrap();

    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 96,
            height: 64,
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(StudioAction::SetStabilizerLevel(0), 800.0, 600.0);
    ctrl.apply_action(StudioAction::AddVectorLayer, 800.0, 600.0);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(bin_pencil_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::Pencil);
    let [vx0, vy0] = ctrl.doc_to_screen(20.0, 32.0);
    let [vx1, vy1] = ctrl.doc_to_screen(72.0, 32.0);
    ctrl.begin_pointer(vx0, vy0, 1.0, 0.0);
    ctrl.move_pointer(vx1, vy1, 1.0, 16.0);
    ctrl.end_pointer();

    let snap_vec = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &snap_vec.node(vec_id).unwrap().content else {
        panic!("expected Vector layer");
    };
    assert_eq!(strokes.len(), 1);
    let reconstructed = saier_brush::preset_for_vector_stroke(&strokes[0]);
    assert!(reconstructed.binary_mode);
    assert!((reconstructed.hardness - 0.35).abs() < 1e-4);
    assert_eq!(reconstructed.texture_kind.id(), "paper_grain");
    assert!((reconstructed.texture_strength - 0.85).abs() < 1e-4);

    let limits = saier_brush::VectorRasterLimits::for_lineart_conversion(96, 64);
    let textured_tiles =
        saier_brush::rasterize_vector_strokes_to_tiles_bounded(strokes, false, limits).unwrap();
    for tile in textured_tiles.values() {
        for &px in tile.as_pixels() {
            assert!(
                px[3] == 0 || px[3] == u16::MAX,
                "binary textured pencil must stay binary, got {}",
                px[3]
            );
        }
    }
    let mut untextured = strokes[0].clone();
    if let Some(ref mut st) = untextured.style {
        st.texture_kind = Some("none".to_owned());
        st.texture_strength = Some(0.0);
    }
    let plain_tiles =
        saier_brush::rasterize_vector_strokes_to_tiles_bounded(&[untextured], false, limits)
            .unwrap();
    assert_ne!(
        textured_tiles, plain_tiles,
        "paper texture grain must modulate binary vector silhouette"
    );

    // 3. Stationary bucket click preserves spread wave even if live dirty flush runs between down and up,
    //    while dragging >= 1px flushes live preview immediately.
    let mut bucket_ctrl = StudioController::new();
    bucket_ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 64,
            height: 64,
        },
        800.0,
        600.0,
    );
    bucket_ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        800.0,
        600.0,
    );
    bucket_ctrl.apply_action(StudioAction::SetColor([0.9, 0.2, 0.1, 1.0]), 800.0, 600.0);
    let [bx, by] = bucket_ctrl.doc_to_screen(32.0, 32.0);
    bucket_ctrl.begin_pointer(bx, by, 1.0, 1.0);
    assert!(
        bucket_ctrl.flush_live_dirty_rects().is_empty(),
        "stationary bucket click must defer live flush until drag starts or release"
    );
    assert!(bucket_ctrl.flush_live_dirty_rect().is_none());
    bucket_ctrl.end_pointer();
    assert!(
        bucket_ctrl.has_active_fill_spread(),
        "stationary bucket click spanning a frame flush must still start fill spread animation"
    );

    let mut drag_ctrl = StudioController::new();
    drag_ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 64,
            height: 64,
        },
        800.0,
        600.0,
    );
    drag_ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        800.0,
        600.0,
    );
    drag_ctrl.apply_action(StudioAction::SetColor([0.1, 0.7, 0.3, 1.0]), 800.0, 600.0);
    let [dx0, dy0] = drag_ctrl.doc_to_screen(20.0, 32.0);
    let [dx1, dy1] = drag_ctrl.doc_to_screen(28.0, 32.0);
    drag_ctrl.begin_pointer(dx0, dy0, 1.0, 1.0);
    drag_ctrl.move_pointer(dx1, dy1, 1.0, 16.0);
    assert!(
        !drag_ctrl.flush_live_dirty_rects().is_empty(),
        "dragging flood fill pointer must flush live preview immediately"
    );
    drag_ctrl.end_pointer();
    assert!(!drag_ctrl.has_active_fill_spread());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round29_persist_new_textures_when_presets_unchanged_and_abr_truncation_warning() {
    use saier_brush::{export_brush_package_with_assets, BrushPreset, CustomBrushTexture};

    let tmp_dir = std::env::temp_dir().join(format!("saier-m12-05-round29-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let sync_dir = tmp_dir.join("sync_library");
    let sai2_dir = tmp_dir.join("sai2_folder");
    let papertex_dir = sai2_dir.join("papertex");
    std::fs::create_dir_all(&sync_dir).unwrap();
    std::fs::create_dir_all(&papertex_dir).unwrap();

    // 1. Package #1 installs unchanged preset P1.
    let mut p1 = BrushPreset::default_pen(10.0);
    p1.id = "unchanged-pen".to_owned();
    p1.name = "Unchanged Pen".to_owned();
    let pack1_json =
        export_brush_package_with_assets("Pack1", std::slice::from_ref(&p1), &[], &[]).unwrap();
    let pack1_path = tmp_dir.join("pack1.saierbrush");
    std::fs::write(&pack1_path, &pack1_json).unwrap();

    // Package #2 contains the exact same unchanged preset P1 plus a new standalone texture T1.
    let tex1 = CustomBrushTexture::new(
        "Extra Paper",
        4,
        4,
        vec![
            255, 64, 255, 64, 64, 255, 64, 255, 255, 64, 255, 64, 64, 255, 64, 255,
        ],
    )
    .unwrap();
    let pack2_json = export_brush_package_with_assets(
        "Pack2",
        std::slice::from_ref(&p1),
        &[],
        &[("extra-paper-tex", &tex1)],
    )
    .unwrap();
    let pack2_path = tmp_dir.join("pack2.saierbrush");
    std::fs::write(&pack2_path, pack2_json).unwrap();

    let mut ctrl_a = StudioController::new();
    ctrl_a.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir.clone())),
        800.0,
        600.0,
    );
    ctrl_a.apply_action(
        StudioAction::ImportBrushPackageFromPath(pack1_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl_a.view_model().custom_presets.len(), 1);
    assert!(ctrl_a.view_model().custom_textures.is_empty());

    ctrl_a.apply_action(
        StudioAction::ImportBrushPackageFromPath(pack2_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert_eq!(ctrl_a.view_model().custom_textures.len(), 1);

    let mut ctrl_b = StudioController::new();
    ctrl_b.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir.clone())),
        800.0,
        600.0,
    );
    assert!(
        ctrl_b
            .view_model()
            .custom_textures
            .iter()
            .any(|t| t.id == "extra-paper-tex"),
        "new texture imported alongside unchanged preset must persist to sync library, got {:?}",
        ctrl_b.view_model().custom_textures
    );

    // 2. Folder import containing unchanged preset P1 plus a new papertex PNG also persists the texture.
    std::fs::write(sai2_dir.join("pack1.saierbrush"), &pack1_json).unwrap();
    {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 4, 4);
            enc.set_color(png::ColorType::Grayscale);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            let mut px = Vec::with_capacity(16);
            for y in 0..4 {
                for x in 0..4 {
                    px.push(if (x + y) % 2 == 0 { 240 } else { 40 });
                }
            }
            w.write_image_data(&px).unwrap();
        }
        std::fs::write(papertex_dir.join("folder_grain.png"), bytes).unwrap();
    }

    ctrl_a.apply_action(
        StudioAction::ImportBrushPackageFromPath(sai2_dir.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    assert!(
        ctrl_a
            .view_model()
            .custom_textures
            .iter()
            .any(|t| t.name == "folder_grain"),
        "folder texture must load into ctrl_a"
    );

    let mut ctrl_c = StudioController::new();
    ctrl_c.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir)),
        800.0,
        600.0,
    );
    assert!(
        ctrl_c
            .view_model()
            .custom_textures
            .iter()
            .any(|t| t.name == "folder_grain"),
        "new folder texture imported alongside unchanged preset must persist to sync library, got {:?}",
        ctrl_c.view_model().custom_textures
    );

    // 3. Partial ABR with truncated trailing sample surfaces diagnostic warning in Studio status.
    let mut entry = vec![0u8; 47];
    for v in [0i32, 0, 4, 4] {
        entry.extend_from_slice(&v.to_be_bytes());
    }
    entry.extend_from_slice(&8i16.to_be_bytes());
    entry.push(0);
    entry.extend_from_slice(&[200u8; 16]);
    let mut samp_section = Vec::new();
    samp_section.extend_from_slice(&(entry.len() as u32).to_be_bytes());
    samp_section.extend_from_slice(&entry);
    while samp_section.len() % 4 != 0 {
        samp_section.push(0);
    }
    samp_section.extend_from_slice(&200u32.to_be_bytes());
    samp_section.extend_from_slice(&[9u8; 8]);
    let mut abr = Vec::new();
    abr.extend_from_slice(&6u16.to_be_bytes());
    abr.extend_from_slice(&2u16.to_be_bytes());
    abr.extend_from_slice(b"8BIMsamp");
    abr.extend_from_slice(&(samp_section.len() as u32).to_be_bytes());
    abr.extend_from_slice(&samp_section);
    let abr_path = tmp_dir.join("partial_trunc.abr");
    std::fs::write(&abr_path, abr).unwrap();

    ctrl_a.apply_action(
        StudioAction::ImportBrushPackageFromPath(abr_path.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let status = &ctrl_a.view_model().status_message;
    assert!(
        status.contains("truncated sample #2")
            && (status.contains("Warning") || status.contains("警告")),
        "expected truncated ABR warning in status_message, got: {status}"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round31_package_id_collision_and_subpixel_bucket_drag() {
    use saier_brush::{export_brush_package_with_assets, BrushPreset};

    let tmp_dir = std::env::temp_dir().join(format!("saier-m12-05-round31-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let sync_seq = tmp_dir.join("sync_seq");
    let sync_dir = tmp_dir.join("sync_dir");
    let pkg_dir = tmp_dir.join("packages");
    std::fs::create_dir_all(&sync_seq).unwrap();
    std::fs::create_dir_all(&sync_dir).unwrap();
    std::fs::create_dir_all(&pkg_dir).unwrap();

    // 1. Cross-package non-first preset ID collision preserves both distinct brushes
    //    both across sequential `.saierbrush` imports and combined folder imports, while
    //    re-importing an unchanged package deduplicates cleanly.
    let mut pa_first = BrushPreset::default_pen(3.0);
    pa_first.id = "pack-a-main".to_owned();
    pa_first.name = "Pack A Main".to_owned();
    pa_first.sort_order = 0;

    let mut pa_shared = BrushPreset::default_pen(4.0);
    pa_shared.id = "shared-brush".to_owned();
    pa_shared.name = "Shared Alpha".to_owned();
    pa_shared.sort_order = 1;

    let mut pb_first = BrushPreset::default_pen(5.0);
    pb_first.id = "pack-b-main".to_owned();
    pb_first.name = "Pack B Main".to_owned();
    pb_first.sort_order = 0;

    let mut pb_shared = BrushPreset::default_pencil(20.0);
    pb_shared.id = "shared-brush".to_owned();
    pb_shared.name = "Shared Beta".to_owned();
    pb_shared.sort_order = 1;

    let pack_a_json = serde_json::json!({
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "pack-alpha",
        "name": "Pack Alpha",
        "license": "custom",
        "presets": [
            serde_json::from_str::<serde_json::Value>(
                &export_brush_package_with_assets("A", &[pa_first, pa_shared], &[], &[]).unwrap()
            ).unwrap()["presets"][0].clone(),
            serde_json::from_str::<serde_json::Value>(
                &export_brush_package_with_assets("A", &[BrushPreset { id: "shared-brush".to_owned(), name: "Shared Alpha".to_owned(), sort_order: 1, ..BrushPreset::default_pen(4.0) }], &[], &[]).unwrap()
            ).unwrap()["presets"][0].clone()
        ]
    });
    let pack_b_json = serde_json::json!({
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "pack-beta",
        "name": "Pack Beta",
        "license": "custom",
        "presets": [
            serde_json::from_str::<serde_json::Value>(
                &export_brush_package_with_assets("B", &[pb_first], &[], &[]).unwrap()
            ).unwrap()["presets"][0].clone(),
            serde_json::from_str::<serde_json::Value>(
                &export_brush_package_with_assets("B", &[pb_shared], &[], &[]).unwrap()
            ).unwrap()["presets"][0].clone()
        ]
    });
    let path_a = pkg_dir.join("01_pack_alpha.saierbrush");
    let path_b = pkg_dir.join("02_pack_beta.saierbrush");
    std::fs::write(&path_a, serde_json::to_string_pretty(&pack_a_json).unwrap()).unwrap();
    std::fs::write(&path_b, serde_json::to_string_pretty(&pack_b_json).unwrap()).unwrap();

    let mut ctrl_seq = StudioController::new();
    ctrl_seq.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_seq)),
        800.0,
        600.0,
    );
    ctrl_seq.apply_action(
        StudioAction::ImportBrushPackageFromPath(path_a.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    ctrl_seq.apply_action(
        StudioAction::ImportBrushPackageFromPath(path_b.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );

    let vm_seq = ctrl_seq.view_model();
    assert_eq!(vm_seq.custom_presets.len(), 4);
    assert!(
        vm_seq.custom_presets.iter().any(|p| p.id == "shared-brush"
            && p.name == "Shared Alpha"
            && (p.radius - 4.0).abs() < 1e-4),
        "Pack A's shared-brush must remain intact, got {:?}",
        vm_seq.custom_presets
    );
    assert!(
        vm_seq
            .custom_presets
            .iter()
            .any(|p| p.id == "pack-beta::shared-brush"
                && p.name == "Shared Beta"
                && (p.radius - 20.0).abs() < 1e-4),
        "Pack B's colliding shared-brush must be package-scoped and preserved, got {:?}",
        vm_seq.custom_presets
    );

    // Rename the scoped preset locally and re-import Pack B -> deduplicates without overwriting or duplicating.
    ctrl_seq.apply_action(
        StudioAction::RenameCustomBrushPreset {
            id: "pack-beta::shared-brush".to_owned(),
            name: "Renamed Beta Shared".to_owned(),
        },
        800.0,
        600.0,
    );
    ctrl_seq.apply_action(
        StudioAction::ImportBrushPackageFromPath(path_b.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let vm_reimport = ctrl_seq.view_model();
    assert_eq!(vm_reimport.custom_presets.len(), 4);
    assert!(
        vm_reimport
            .custom_presets
            .iter()
            .any(|p| p.id == "pack-beta::shared-brush" && p.name == "Renamed Beta Shared"),
        "re-importing Pack B must deduplicate and preserve local rename"
    );

    // Folder import of both colliding packages installs all 4 brushes instead of dropping Pack B's collision.
    let mut ctrl_folder = StudioController::new();
    ctrl_folder.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir)),
        800.0,
        600.0,
    );
    ctrl_folder.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_dir.to_string_lossy().into_owned()),
        800.0,
        600.0,
    );
    let vm_folder = ctrl_folder.view_model();
    assert_eq!(vm_folder.custom_presets.len(), 4);
    assert!(vm_folder
        .custom_presets
        .iter()
        .any(|p| p.id == "shared-brush" && (p.radius - 4.0).abs() < 1e-4));
    assert!(vm_folder
        .custom_presets
        .iter()
        .any(|p| p.id == "pack-beta::shared-brush" && (p.radius - 20.0).abs() < 1e-4));

    // 2. Bucket drag from (0.9, 0.1) to (3.9, 3.1) traverses (2, 1) and never touches (1, 2).
    let mut drag_ctrl = StudioController::new();
    drag_ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 6,
            height: 6,
        },
        800.0,
        600.0,
    );
    let lid = drag_ctrl.view_model().active_layer.unwrap().id;
    drag_ctrl.apply_action(StudioAction::SetStabilizerLevel(0), 800.0, 600.0);
    drag_ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::BinaryPen),
        800.0,
        600.0,
    );
    drag_ctrl.apply_action(StudioAction::SetRadius(0.6), 800.0, 600.0);
    drag_ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), 800.0, 600.0);
    // Isolate transparent (0, 0), (2, 1), and (1, 2) with single-pixel black walls around each.
    for (wx, wy) in [
        (1, 0),
        (0, 1),
        (1, 1),
        (2, 0),
        (3, 1),
        (2, 2),
        (0, 2),
        (1, 3),
    ] {
        let [sx, sy] = drag_ctrl.doc_to_screen(wx as f32 + 0.5, wy as f32 + 0.5);
        drag_ctrl.begin_pointer(sx, sy, 1.0, 1.0);
        drag_ctrl.end_pointer();
    }

    drag_ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        800.0,
        600.0,
    );
    drag_ctrl.apply_action(StudioAction::SetFillExpand(0), 800.0, 600.0);
    drag_ctrl.apply_action(StudioAction::SetFillCloseGap(0), 800.0, 600.0);
    drag_ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), 800.0, 600.0);

    let [dx0, dy0] = drag_ctrl.doc_to_screen(0.9, 0.1);
    let [dx1, dy1] = drag_ctrl.doc_to_screen(3.9, 3.1);
    drag_ctrl.begin_pointer(dx0, dy0, 1.0, 10.0);
    drag_ctrl.move_pointer(dx1, dy1, 1.0, 20.0);
    drag_ctrl.end_pointer();

    let snap = drag_ctrl.store().snapshot("main").unwrap();
    let tid = *snap
        .node(lid)
        .unwrap()
        .tiles()
        .unwrap()
        .get(&saier_scene::TileCoord { x: 0, y: 0 })
        .unwrap();
    let tile = drag_ctrl.store().pool().get(tid).unwrap();
    assert!(
        tile.get_pixel(0, 0)[0] > 60_000 && tile.get_pixel(0, 0)[3] == u16::MAX,
        "start cell (0, 0) must fill"
    );
    assert!(
        tile.get_pixel(2, 1)[0] > 60_000 && tile.get_pixel(2, 1)[3] == u16::MAX,
        "subpixel drag (0.9, 0.1)->(3.9, 3.1) must traverse and fill (2, 1), got {:?}",
        tile.get_pixel(2, 1)
    );
    assert_eq!(
        tile.get_pixel(1, 2)[3],
        0,
        "subpixel drag (0.9, 0.1)->(3.9, 3.1) must not touch (1, 2), got {:?}",
        tile.get_pixel(1, 2)
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round32_imported_smudge_preset_applies_pressure_blending() {
    let dir = std::env::temp_dir().join(format!(
        "saier_round32_smudge_pblend_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let pkg_for = |preset_id: &str, pressure_blending: f32| {
        serde_json::json!({
            "format": "saier.brush-package.v1",
            "version": 1,
            "packageId": format!("pkg-{preset_id}-{pressure_blending}"),
            "name": "Smudge Pressure Pkg",
            "license": "CC0-1.0",
            "presets": [{
                "id": preset_id,
                "name": "Pressure Smudge",
                "engine": "smudge",
                "tipId": "round-soft",
                "size": 24.0,
                "opacity": 1.0,
                "spacing": 0.25,
                "hardness": 0.6,
                "blending": 0.0,
                "colorAmount": 0.0,
                "persistence": 0.0,
                "dilution": 0.0,
                "pressureBlending": pressure_blending,
                "pressureDilution": 0.25
            }]
        })
        .to_string()
    };

    let paint_smudge_case = |pressure_blending: f32| -> [u16; 4] {
        let case_tag = if pressure_blending > 0.0 {
            "active"
        } else {
            "zero"
        };
        let sync_dir = dir.join(format!("sync-{case_tag}"));
        let pkg_path = dir.join(format!("{case_tag}.saierbrush"));
        std::fs::write(&pkg_path, pkg_for("smudge-pblend", pressure_blending)).unwrap();

        let mut ctrl = StudioController::new();
        let (w, h) = (800.0, 600.0);
        ctrl.apply_action(
            StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir)),
            w,
            h,
        );
        ctrl.apply_action(
            StudioAction::NewCanvas {
                width: 96,
                height: 64,
            },
            w,
            h,
        );
        let lid = ctrl.view_model().active_layer.unwrap().id;
        ctrl.set_gpu_live_stroke_enabled(false);

        // Paint disjoint blue dot at x=16 and red dot at x=48 on the active transparent layer.
        ctrl.apply_action(StudioAction::SelectTool(ActiveTool::BinaryPen), w, h);
        ctrl.apply_action(StudioAction::SetRadius(12.0), w, h);
        ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 1.0, 1.0]), w, h);
        let [bx, by] = ctrl.doc_to_screen(16.0, 32.0);
        ctrl.begin_pointer(bx, by, 1.0, 0.0);
        ctrl.end_pointer();
        ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), w, h);
        let [rx, ry] = ctrl.doc_to_screen(48.0, 32.0);
        ctrl.begin_pointer(rx, ry, 1.0, 1.0);
        ctrl.end_pointer();

        ctrl.apply_action(
            StudioAction::ImportBrushPackageFromPath(pkg_path.to_string_lossy().into_owned()),
            w,
            h,
        );
        ctrl.apply_action(
            StudioAction::SelectCustomBrushPreset("smudge-pblend".to_owned()),
            w,
            h,
        );
        ctrl.apply_action(StudioAction::SetColor([0.0, 1.0, 0.0, 1.0]), w, h);

        let vm = ctrl.view_model();
        assert_eq!(vm.tool, ActiveTool::Smudge);
        let cfg = ctrl.active_smudge_config_for_test();
        assert_eq!(cfg.paint_load, [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(cfg.pressure_color_load, 0.0);
        assert!(
            (cfg.pressure_blending - pressure_blending).abs() < 1e-4,
            "expected pressure_blending={pressure_blending}, got {}",
            cfg.pressure_blending
        );
        if pressure_blending > 0.0 {
            assert!((cfg.pressure_dilution - 0.25).abs() < 1e-4);
        }

        // Drag at light pressure (0.15) from blue (x=16) across red (x=48) onto blank (x=78).
        // `blending = 0` alone never updates the bucket after dab 0 (stays blue);
        // `pressure_blending` picks up red at x=48 and carries it to x=78.
        ctrl.apply_action(StudioAction::SetStabilizerLevel(0), w, h);
        let [sx, sy] = ctrl.doc_to_screen(16.0, 32.0);
        ctrl.begin_pointer(sx, sy, 0.15, 10.0);
        for step in 1..=8 {
            let [mx, my] = ctrl.doc_to_screen(16.0 + step as f32 * 8.0, 32.0);
            ctrl.move_pointer(mx, my, 0.15, 10.0 + step as f64 * 4.0);
        }
        ctrl.end_pointer();

        let snap = ctrl.store().snapshot("main").unwrap();
        let coord = saier_scene::TileCoord::from_pixel(78, 32);
        let (ox, oy) = coord.pixel_origin();
        let tid = *snap
            .node(lid)
            .unwrap()
            .tiles()
            .unwrap()
            .get(&coord)
            .unwrap();
        ctrl.store()
            .pool()
            .get(tid)
            .unwrap()
            .get_pixel((78 - ox) as u32, (32 - oy) as u32)
    };

    let px_zero = paint_smudge_case(0.0);
    let px_pblend = paint_smudge_case(0.85);
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(
        px_zero[0], 0,
        "blending=0 with pressure_blending=0 must keep dab-0 blue without picking up red: {px_zero:?}"
    );
    assert!(
        px_zero[2] > 30_000,
        "blending=0 must still carry dab-0 blue across the canvas: {px_zero:?}"
    );
    assert!(
        px_pblend[0] >= 2_500 && px_pblend[0] > px_pblend[2].saturating_mul(10),
        "pressure_blending must pick up red canvas paint at light pressure and dominate blue: pblend={px_pblend:?}, zero={px_zero:?}"
    );
    assert!(
        px_pblend[1] <= 512,
        "smudge paint_load must remain zero (no green foreground pigment): {px_pblend:?}"
    );
}

#[test]
fn m12_05_codex_round33_selected_1px_diameter_preserved_in_current_preset_and_export() {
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

    for tool in [ActiveTool::Blur, ActiveTool::Smudge, ActiveTool::Airbrush] {
        ctrl.apply_action(StudioAction::SelectTool(tool), w, h);
        ctrl.apply_action(StudioAction::SetRadius(0.5), w, h);
        let preset = ctrl.current_preset_for_test();
        assert!(
            (preset.base_radius - 0.5).abs() < 1e-6,
            "tool {tool:?} must preserve 0.5px radius (1px diameter), got {}",
            preset.base_radius
        );
        let json = saier_brush::export_single_preset_package(&preset, None).unwrap();
        let val: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            val["presets"][0]["size"].as_f64(),
            Some(1.0),
            "exported size must be 1.0px for {tool:?}"
        );
    }

    for builtin_id in ["sai2_blur", "sai2_smudge"] {
        ctrl.apply_action(
            StudioAction::SelectBuiltinBrushPreset(builtin_id.to_owned()),
            w,
            h,
        );
        ctrl.apply_action(StudioAction::SetRadius(0.5), w, h);
        let preset = ctrl.current_preset_for_test();
        assert!(
            (preset.base_radius - 0.5).abs() < 1e-6,
            "builtin {builtin_id} must preserve 0.5px radius, got {}",
            preset.base_radius
        );
        let json = saier_brush::export_single_preset_package(&preset, None).unwrap();
        let val: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(val["presets"][0]["size"].as_f64(), Some(1.0));
    }
}

#[test]
fn m12_05_codex_round34_calligraphy_preset_preserves_engine_on_save_and_export() {
    let dir = std::env::temp_dir().join(format!(
        "saier_calligraphy_roundtrip_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sync_dir = dir.join("sync");
    let pkg_in = dir.join("calligraphy.saierbrush");
    let pkg_out = dir.join("calligraphy_exported.saierbrush");

    let input_pkg = serde_json::json!({
        "format": "saier.brush-package.v1",
        "version": 1,
        "packageId": "pkg-calligraphy-test",
        "name": "Calligraphy Pack",
        "license": "CC0-1.0",
        "presets": [{
            "id": "calligraphy-nib",
            "name": "Flat Calligraphy Nib",
            "engine": "calligraphy",
            "tipId": "round-hard",
            "size": 16.0,
            "opacity": 0.95,
            "spacing": 0.12,
            "hardness": 0.9,
            "roundness": 0.25,
            "rotation": 35.0
        }]
    });
    std::fs::write(&pkg_in, serde_json::to_string_pretty(&input_pkg).unwrap()).unwrap();

    let mut ctrl = StudioController::new();
    let (w, h) = (800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir)),
        w,
        h,
    );
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_in.to_string_lossy().into_owned()),
        w,
        h,
    );
    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset("calligraphy-nib".to_owned()),
        w,
        h,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::Pen);
    assert_eq!(
        ctrl.current_preset_for_test().tool_hint.as_deref(),
        Some("calligraphy")
    );

    ctrl.apply_action(
        StudioAction::ExportBrushPackageToPath(pkg_out.to_string_lossy().into_owned()),
        w,
        h,
    );
    let exported_json = std::fs::read_to_string(&pkg_out).unwrap();
    let exported: serde_json::Value = serde_json::from_str(&exported_json).unwrap();
    assert_eq!(
        exported["presets"][0]["engine"].as_str(),
        Some("calligraphy")
    );
    assert_eq!(
        exported["presets"][0]["toolHint"].as_str(),
        Some("calligraphy")
    );

    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, w, h);
    let saved_id = ctrl
        .view_model()
        .active_custom_preset_id
        .expect("saved custom brush becomes active");
    assert!(
        ctrl.view_model()
            .custom_presets
            .iter()
            .any(|p| p.id == saved_id),
        "saved preset present in view_model"
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Marker), w, h);
    ctrl.apply_action(StudioAction::SelectCustomBrushPreset(saved_id), w, h);
    assert_eq!(ctrl.view_model().tool, ActiveTool::Pen);
    assert_eq!(
        ctrl.current_preset_for_test().tool_hint.as_deref(),
        Some("calligraphy")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn m12_05_codex_round35_binary_preset_without_tool_hint_preserves_hardness_and_texture() {
    let dir = std::env::temp_dir().join(format!("saier_r35_binary_tex_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sync_dir = dir.join("sync");
    let pkg_no_hint = dir.join("binary_no_hint.saierbrush");
    let pkg_bin_hint = dir.join("binary_with_hint.saierbrush");

    std::fs::write(
        &pkg_no_hint,
        r#"{
            "format": "saier.brush-package.v1",
            "version": 1,
            "packageId": "pkg-r35-bin-no-hint",
            "name": "Textured Binary Pen",
            "presets": [{
                "id": "textured-binary-no-hint",
                "name": "Textured Binary",
                "engine": "simple",
                "binaryMode": true,
                "tipId": "round-hard",
                "size": 12.0,
                "opacity": 0.4,
                "minOpacity": 0.4,
                "spacing": 0.25,
                "hardness": 0.35,
                "paperTextureId": "paper_grain",
                "paperTextureStrength": 0.8
            }]
        }"#,
    )
    .unwrap();
    std::fs::write(
        &pkg_bin_hint,
        r#"{
            "format": "saier.brush-package.v1",
            "version": 1,
            "packageId": "pkg-r35-bin-hint",
            "name": "True Binary Pen",
            "presets": [{
                "id": "explicit-binary-pen",
                "name": "Explicit Binary Pen",
                "engine": "simple",
                "toolHint": "binary_pen",
                "binaryMode": true,
                "tipId": "round-hard",
                "size": 8.0,
                "opacity": 1.0,
                "spacing": 0.25,
                "hardness": 1.0
            }]
        }"#,
    )
    .unwrap();

    let mut ctrl = StudioController::new();
    let (w, h) = (800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir)),
        w,
        h,
    );
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 64,
            height: 64,
        },
        w,
        h,
    );
    ctrl.set_gpu_live_stroke_enabled(false);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), w, h);

    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_no_hint.to_string_lossy().into_owned()),
        w,
        h,
    );
    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset("textured-binary-no-hint".to_owned()),
        w,
        h,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::Pen);
    let preset = ctrl.current_preset_for_test();
    assert!(preset.binary_mode);
    assert!((preset.hardness - 0.35).abs() < 1e-4);
    assert_eq!(
        preset.texture_kind,
        saier_brush::BrushTextureKind::PaperGrain
    );
    assert!((preset.texture_strength - 0.8).abs() < 1e-4);

    let [sx, sy] = ctrl.doc_to_screen(32.0, 32.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.end_pointer();
    let lid = ctrl.view_model().active_layer.unwrap().id;
    let snap = ctrl.store().snapshot("main").unwrap();
    let tid = *snap
        .node(lid)
        .unwrap()
        .tiles()
        .unwrap()
        .values()
        .next()
        .unwrap();
    let tile = ctrl.store().pool().get(tid).unwrap();
    let expected = saier_scene::f32_to_u16(0.4);
    let mut hit = 0usize;
    for y in 20..44 {
        for x in 20..44 {
            let a = tile.get_pixel(x, y)[3];
            if a > 0 {
                // With PaperGrain modulation and binary AA cutoff, alpha is binary step with texture.
                assert!(a <= expected + 64, "unexpected alpha {a} > {expected}");
                hit += 1;
            }
        }
    }
    assert!(hit > 10);

    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_bin_hint.to_string_lossy().into_owned()),
        w,
        h,
    );
    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset("explicit-binary-pen".to_owned()),
        w,
        h,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::BinaryPen);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn m12_05_codex_round36_drag_fill_traces_fractional_start_and_binary_hint_activates_tool() {
    let dir = std::env::temp_dir().join(format!(
        "saier_r36_ctrl_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sync_dir = dir.join("sync");
    let pkg_path = dir.join("binary_hint_no_field.saierbrush");
    let ini_dir = dir.join("ini_dir");
    std::fs::create_dir_all(&ini_dir).unwrap();

    // 1. Drag-fill traces from fractional start (0.9, 0.1) to (3.2, 3.6):
    // True segment visits (2, 1) and never visits (1, 2); truncated (0.0, 0.0) would hit (1, 2).
    let mut ctrl = StudioController::new();
    let (w, h) = (800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(sync_dir)),
        w,
        h,
    );
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 8,
            height: 8,
        },
        w,
        h,
    );
    let lid = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SetStabilizerLevel(0), w, h);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::BinaryPen), w, h);
    ctrl.apply_action(StudioAction::SetRadius(0.5), w, h);
    ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 0.0, 1.0]), w, h);
    for (wx, wy) in [
        (1, 0),
        (0, 1),
        (1, 1),
        (2, 0),
        (3, 0),
        (3, 1),
        (2, 2),
        (0, 2),
        (1, 3),
        (3, 2),
        (2, 3),
        (4, 3),
        (3, 4),
    ] {
        let [sx, sy] = ctrl.doc_to_screen(wx as f32 + 0.5, wy as f32 + 0.5);
        ctrl.begin_pointer(sx, sy, 1.0, 1.0);
        ctrl.end_pointer();
    }

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::FloodFill), w, h);
    ctrl.apply_action(StudioAction::SetFillExpand(0), w, h);
    ctrl.apply_action(StudioAction::SetFillCloseGap(0), w, h);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), w, h);
    let [dx0, dy0] = ctrl.doc_to_screen(0.9, 0.1);
    let [dx1, dy1] = ctrl.doc_to_screen(3.2, 3.6);
    ctrl.begin_pointer(dx0, dy0, 1.0, 10.0);
    ctrl.move_pointer(dx1, dy1, 1.0, 20.0);
    ctrl.end_pointer();

    let snap = ctrl.store().snapshot("main").unwrap();
    let tid = *snap
        .node(lid)
        .unwrap()
        .tiles()
        .unwrap()
        .get(&saier_scene::TileCoord { x: 0, y: 0 })
        .unwrap();
    let tile = ctrl.store().pool().get(tid).unwrap();
    assert_eq!(tile.get_pixel(0, 0)[3], u16::MAX, "(0, 0) must fill");
    assert_eq!(
        tile.get_pixel(3, 3)[3],
        u16::MAX,
        "end pixel (3, 3) must fill"
    );
    assert_eq!(
        tile.get_pixel(2, 1)[3],
        u16::MAX,
        "fractional drag (0.9,0.1)->(3.2,3.6) must traverse (2, 1)"
    );
    assert_eq!(
        tile.get_pixel(1, 2)[3],
        0,
        "fractional drag (0.9,0.1)->(3.2,3.6) must NOT fill isolated (1, 2)"
    );

    // 2. Preset with custom ID, `toolHint: "binary_pen"`, omitted `binaryMode` activates BinaryPen.
    std::fs::write(
        &pkg_path,
        r#"{
            "format": "saier.brush-package.v1",
            "version": 1,
            "packageId": "pkg-r36-bin-hint",
            "name": "Binary Hint Only",
            "presets": [{
                "id": "custom-dot",
                "name": "Custom Dot",
                "engine": "simple",
                "toolHint": "binary_pen",
                "tipId": "round-hard",
                "size": 4.0,
                "opacity": 1.0,
                "spacing": 0.25,
                "hardness": 1.0
            }]
        }"#,
    )
    .unwrap();
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_path.to_string_lossy().into_owned()),
        w,
        h,
    );
    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset("custom-dot".to_owned()),
        w,
        h,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::BinaryPen);
    assert!(ctrl.current_preset_for_test().binary_mode);

    // 3. Brush directory import ignores unrelated `.ini` files while importing valid brush `.ini`.
    std::fs::write(
        ini_dir.join("app.ini"),
        "[Application]\nName=NotABrush\nGroup=Misc\nType=Desktop\n",
    )
    .unwrap();
    std::fs::write(
        ini_dir.join("real_pen.ini"),
        "Name=ValidSAI2Pen\nType=Pen\nSize=8\n",
    )
    .unwrap();
    ctrl.import_brush_directory_with_asset_budget_for_test(&ini_dir, 64 * 1024);
    let vm = ctrl.view_model();
    assert!(
        vm.custom_presets.iter().any(|p| p.name == "ValidSAI2Pen"),
        "valid brush ini should be imported"
    );
    assert!(
        !vm.custom_presets.iter().any(|p| p.name == "NotABrush"),
        "unrelated application ini must be rejected"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn m12_05_codex_round37_vector_strokes_share_custom_tip_and_texture_arcs() {
    use saier_brush::{
        export_brush_package_with_assets, BrushPreset, CustomBrushTexture, CustomBrushTip,
    };
    use saier_scene::{NodeContent, VectorStrokeTip};
    use std::sync::Arc;

    let mut preset = BrushPreset::default_pen(6.0);
    preset.id = "r37-shared-arc-pen".to_owned();
    preset.name = "Shared Arc Pen".to_owned();
    preset.tip_id = "r37-tip".to_owned();
    preset.texture_id = Some("r37-tex".to_owned());
    preset.texture_strength = 0.75;

    let tip = CustomBrushTip {
        id: "r37-tip".to_owned(),
        name: "R37 Tip".to_owned(),
        width: 8,
        height: 8,
        alpha: vec![255u8; 64],
    };
    let tex = CustomBrushTexture {
        name: "R37 Texture".to_owned(),
        width: 16,
        height: 16,
        alpha: (0..256).map(|i| ((i * 17) & 255) as u8).collect(),
    };
    let json =
        export_brush_package_with_assets("SharedArcs", &[preset], &[&tip], &[("r37-tex", &tex)])
            .unwrap();

    let dir = std::env::temp_dir().join(format!(
        "saier_r37_shared_arcs_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pkg_path = dir.join("shared_arcs.saierbrush");
    std::fs::write(&pkg_path, json).unwrap();

    let mut ctrl = StudioController::new();
    let (w, h) = (800.0, 600.0);
    ctrl.apply_action(
        StudioAction::SetSyncLibraryDirWithoutPersist(Some(dir.join("sync"))),
        w,
        h,
    );
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        w,
        h,
    );
    ctrl.apply_action(StudioAction::AddVectorLayer, w, h);
    let vec_id = ctrl.view_model().active_layer.unwrap().id;
    ctrl.apply_action(StudioAction::SetStabilizerLevel(0), w, h);
    ctrl.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_path.to_string_lossy().into_owned()),
        w,
        h,
    );
    ctrl.apply_action(
        StudioAction::SelectCustomBrushPreset("r37-shared-arc-pen".to_owned()),
        w,
        h,
    );

    for y in [32.0_f32, 64.0_f32] {
        let [x0, y0] = ctrl.doc_to_screen(20.0, y);
        let [x1, y1] = ctrl.doc_to_screen(80.0, y);
        ctrl.begin_pointer(x0, y0, 1.0, 0.0);
        ctrl.move_pointer(x1, y1, 1.0, 12.0);
        ctrl.end_pointer();
    }

    let snap = ctrl.store().snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &snap.node(vec_id).unwrap().content else {
        panic!("expected vector layer");
    };
    assert_eq!(strokes.len(), 2);
    let style0 = strokes[0].style.as_ref().expect("stroke 0 style");
    let style1 = strokes[1].style.as_ref().expect("stroke 1 style");
    let tex0 = style0
        .custom_texture
        .as_ref()
        .expect("stroke 0 custom_texture");
    let tex1 = style1
        .custom_texture
        .as_ref()
        .expect("stroke 1 custom_texture");
    assert!(
        Arc::ptr_eq(&tex0.alpha, &tex1.alpha),
        "vector strokes using same custom texture must share Arc buffer"
    );
    let (
        Some(VectorStrokeTip::Bitmap { alpha: tip0, .. }),
        Some(VectorStrokeTip::Bitmap { alpha: tip1, .. }),
    ) = (&style0.tip, &style1.tip)
    else {
        panic!("expected bitmap vector tips");
    };
    assert!(
        Arc::ptr_eq(tip0, tip1),
        "vector strokes using same custom tip must share Arc buffer"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn color_mix_space_persists_per_tool_differs_from_linear_and_replays() {
    use saier_brush::ColorMixSpace;
    use saier_timelapse::{TrajectoryRecorder, TrajectoryReplayOptions};

    let run = |space: ColorMixSpace| -> ([u8; 4], [u8; 4]) {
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
        ctrl.apply_action(StudioAction::SetRadius(80.0), w, h);
        ctrl.apply_action(StudioAction::SetHardness(1.0), w, h);
        ctrl.apply_action(StudioAction::SetOpacity(1.0), w, h);
        ctrl.apply_action(StudioAction::SetColor([1.0, 1.0, 0.0, 1.0]), w, h);
        let [cx, cy] = ctrl.doc_to_screen(64.0, 64.0);
        ctrl.begin_pointer(cx, cy, 1.0, 0.0);
        ctrl.end_pointer();

        ctrl.apply_action(
            StudioAction::SelectBuiltinBrushPreset("sai2_watercolor".into()),
            w,
            h,
        );
        assert_eq!(ctrl.view_model().brush_color_mix_space, ColorMixSpace::Srgb);
        ctrl.apply_action(StudioAction::SetBrushColorMixSpace(space), w, h);
        ctrl.apply_action(StudioAction::SetBrushPigmentMix(0.0), w, h);
        ctrl.apply_action(StudioAction::SetBrushBlending(0.0), w, h);
        ctrl.apply_action(StudioAction::SetBrushColorAmount(1.0), w, h);
        ctrl.apply_action(StudioAction::SetWatercolorDilution(0.0), w, h);
        ctrl.apply_action(StudioAction::SetOpacity(0.5), w, h);
        ctrl.apply_action(StudioAction::SetHardness(1.0), w, h);
        ctrl.apply_action(StudioAction::SetRadius(24.0), w, h);
        ctrl.apply_action(StudioAction::SetColor([0.0, 0.0, 1.0, 1.0]), w, h);

        // Verify per-tool profile persistence across tool switch.
        ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), w, h);
        assert_eq!(
            ctrl.view_model().brush_color_mix_space,
            ColorMixSpace::Linear
        );
        ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Watercolor), w, h);
        assert_eq!(ctrl.view_model().brush_color_mix_space, space);

        ctrl.begin_pointer(cx, cy, 1.0, 10.0);
        ctrl.end_pointer();

        let live = ctrl.composite_committed_rgba().unwrap();
        let mut rec = TrajectoryRecorder::new();
        rec.replace_strokes(ctrl.trajectory_strokes_for_test().to_vec());
        let replay = rec.render_replay_rgba_with_options(
            128,
            128,
            1.0,
            TrajectoryReplayOptions {
                paper_rgba: [255, 255, 255, 255],
                show_cursor: false,
                include_hover: false,
                animate_fills: false,
            },
        );
        (
            rgba_pixel_at(&live, 128, 64, 64),
            rgba_pixel_at(&replay, 128, 64, 64),
        )
    };

    let (srgb_live, srgb_replay) = run(ColorMixSpace::Srgb);
    let (lin_live, lin_replay) = run(ColorMixSpace::Linear);

    // Neither mode should shift blue+yellow toward green.
    assert!(!(srgb_live[1] > srgb_live[0] + 4 && srgb_live[1] > srgb_live[2] + 4));
    assert!(!(lin_live[1] > lin_live[0] + 4 && lin_live[1] > lin_live[2] + 4));

    // sRGB (SAI2) mixing differs noticeably from linear light mixing.
    let diff = srgb_live[0].abs_diff(lin_live[0]);
    assert!(
        diff >= 15,
        "expected visible difference between sRGB and linear mix: srgb={srgb_live:?}, lin={lin_live:?}"
    );

    // Timelapse replay matches live canvas within quantization tolerance.
    for ch in 0..3 {
        assert!(
            srgb_live[ch].abs_diff(srgb_replay[ch]) <= 4,
            "sRGB replay mismatch: live={srgb_live:?}, replay={srgb_replay:?}"
        );
        assert!(
            lin_live[ch].abs_diff(lin_replay[ch]) <= 4,
            "linear replay mismatch: live={lin_live:?}, replay={lin_replay:?}"
        );
    }
}

#[test]
fn watercolor_mix_modes_visual_comparison() {
    use saier_brush::ColorMixSpace;
    use saier_scene::srgb_to_linear_f32;

    let srgb_to_lin = |r: u8, g: u8, b: u8| -> [f32; 4] {
        [
            srgb_to_linear_f32(f32::from(r) / 255.0),
            srgb_to_linear_f32(f32::from(g) / 255.0),
            srgb_to_linear_f32(f32::from(b) / 255.0),
            1.0,
        ]
    };

    #[derive(Clone, Copy)]
    struct PanelCfg {
        name: &'static str,
        preset_id: &'static str,
        space: ColorMixSpace,
        pigment_mix: f32,
    }

    let panels = [
        PanelCfg {
            name: "sai2_srgb_calibrated",
            preset_id: "sai2_watercolor",
            space: ColorMixSpace::Srgb,
            pigment_mix: 0.0,
        },
        PanelCfg {
            name: "linear_default",
            preset_id: "sai2_watercolor",
            space: ColorMixSpace::Linear,
            pigment_mix: 0.0,
        },
        PanelCfg {
            name: "optical_km_1.0",
            preset_id: "sai2_watercolor",
            space: ColorMixSpace::Linear,
            pigment_mix: 1.0,
        },
        PanelCfg {
            name: "sai_watercolor_blend",
            preset_id: "sai_watercolor_blend",
            space: ColorMixSpace::Srgb,
            pigment_mix: 0.0,
        },
    ];

    let stroke = |ctrl: &mut StudioController, pts: &[(f32, f32, f32)], t_base: f64| {
        for (i, &(dx, dy, p)) in pts.iter().enumerate() {
            let [sx, sy] = ctrl.doc_to_screen(dx, dy);
            let t = t_base + (i as f64) * 16.0;
            if i == 0 {
                ctrl.begin_pointer(sx, sy, p, t);
            } else {
                ctrl.move_pointer(sx, sy, p, t);
            }
        }
        ctrl.end_pointer();
    };

    let setup_wc = |ctrl: &mut StudioController, cfg: PanelCfg, radius: f32| {
        let (vw, vh) = (800.0, 600.0);
        ctrl.apply_action(
            StudioAction::SelectBuiltinBrushPreset(cfg.preset_id.into()),
            vw,
            vh,
        );
        ctrl.apply_action(StudioAction::SetBrushColorMixSpace(cfg.space), vw, vh);
        ctrl.apply_action(StudioAction::SetBrushPigmentMix(cfg.pigment_mix), vw, vh);
        ctrl.apply_action(StudioAction::SetRadius(radius), vw, vh);
        ctrl.apply_action(StudioAction::SetStabilizerLevel(0), vw, vh);
    };

    let pw = 320u32;
    let ph_top = 320u32;
    let ph_bot = 160u32;
    let total_w = pw * panels.len() as u32;
    let total_h = ph_top + ph_bot;
    let mut sheet = vec![255u8; (total_w * total_h * 4) as usize];

    let mut sat_overlaps = Vec::new();

    for (pi, &cfg) in panels.iter().enumerate() {
        // Row 1: pastel blue + cream yellow overlapping composition matching reference image.
        let mut c1 = StudioController::new();
        c1.apply_action(
            StudioAction::NewCanvas {
                width: pw,
                height: ph_top,
            },
            800.0,
            600.0,
        );
        c1.set_gpu_live_stroke_enabled(false);
        setup_wc(&mut c1, cfg, 48.0);
        c1.apply_action(
            StudioAction::SetColor(srgb_to_lin(120, 190, 255)),
            800.0,
            600.0,
        );
        stroke(
            &mut c1,
            &[
                (105.0, 58.0, 0.55),
                (96.0, 132.0, 0.62),
                (112.0, 200.0, 0.52),
            ],
            0.0,
        );
        stroke(
            &mut c1,
            &[
                (132.0, 96.0, 0.48),
                (156.0, 152.0, 0.56),
                (144.0, 212.0, 0.50),
            ],
            120.0,
        );
        c1.apply_action(
            StudioAction::SetColor(srgb_to_lin(255, 232, 175)),
            800.0,
            600.0,
        );
        stroke(
            &mut c1,
            &[
                (228.0, 256.0, 0.55),
                (212.0, 180.0, 0.60),
                (192.0, 138.0, 0.50),
            ],
            260.0,
        );
        stroke(
            &mut c1,
            &[
                (198.0, 224.0, 0.46),
                (168.0, 174.0, 0.50),
                (148.0, 132.0, 0.45),
            ],
            380.0,
        );
        let top_rgba = c1.composite_committed_rgba().unwrap();
        let px_blue = rgba_pixel_at(&top_rgba, pw, 96, 132);
        let px_mix = rgba_pixel_at(&top_rgba, pw, 156, 168);
        let px_yellow = rgba_pixel_at(&top_rgba, pw, 220, 220);

        for y in 0..ph_top {
            for x in 0..pw {
                let src_i = ((y * pw + x) * 4) as usize;
                let dst_i = ((y * total_w + (pi as u32 * pw + x)) * 4) as usize;
                sheet[dst_i..dst_i + 4].copy_from_slice(&top_rgba[src_i..src_i + 4]);
            }
        }

        // Row 2: saturated yellow base + saturated blue sweep diagnostic strip.
        let mut c2 = StudioController::new();
        c2.apply_action(
            StudioAction::NewCanvas {
                width: pw,
                height: ph_bot,
            },
            800.0,
            600.0,
        );
        c2.set_gpu_live_stroke_enabled(false);
        c2.apply_action(StudioAction::SetRadius(52.0), 800.0, 600.0);
        c2.apply_action(StudioAction::SetHardness(0.95), 800.0, 600.0);
        c2.apply_action(StudioAction::SetOpacity(1.0), 800.0, 600.0);
        c2.apply_action(
            StudioAction::SetColor(srgb_to_lin(255, 230, 0)),
            800.0,
            600.0,
        );
        stroke(&mut c2, &[(88.0, 80.0, 1.0), (168.0, 80.0, 1.0)], 0.0);

        setup_wc(&mut c2, cfg, 36.0);
        c2.apply_action(
            StudioAction::SetColor(srgb_to_lin(0, 32, 255)),
            800.0,
            600.0,
        );
        stroke(
            &mut c2,
            &[
                (236.0, 80.0, 0.85),
                (186.0, 80.0, 0.70),
                (144.0, 80.0, 0.60),
            ],
            120.0,
        );
        let bot_rgba = c2.composite_committed_rgba().unwrap();
        let px_sat_mix = rgba_pixel_at(&bot_rgba, pw, 152, 80);
        sat_overlaps.push(px_sat_mix);

        for y in 0..ph_bot {
            for x in 0..pw {
                let src_i = ((y * pw + x) * 4) as usize;
                let dst_i = (((ph_top + y) * total_w + (pi as u32 * pw + x)) * 4) as usize;
                sheet[dst_i..dst_i + 4].copy_from_slice(&bot_rgba[src_i..src_i + 4]);
            }
        }

        eprintln!(
            "[wc_compare] {:22} | pastel blue={:?} mix={:?} yellow={:?} | sat_mix={:?}",
            cfg.name, px_blue, px_mix, px_yellow, px_sat_mix
        );
    }

    // Draw subtle vertical dividers between panels and horizontal divider between rows.
    for x in (pw..total_w).step_by(pw as usize) {
        for y in 0..total_h {
            let i = ((y * total_w + x) * 4) as usize;
            sheet[i..i + 4].copy_from_slice(&[225, 225, 230, 255]);
        }
    }
    for x in 0..total_w {
        let i = ((ph_top * total_w + x) * 4) as usize;
        sheet[i..i + 4].copy_from_slice(&[225, 225, 230, 255]);
    }

    if let Some(out_path) = std::env::var_os("SAIER_WC_COMPARE_OUT") {
        let png = saier_mcp::encode_rgba_to_png(&sheet, total_w, total_h).unwrap();
        if let Some(parent) = std::path::Path::new(&out_path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&out_path, png).unwrap();
    }

    // Numerical invariants:
    let (srgb_sat, lin_sat, km_sat) = (sat_overlaps[0], sat_overlaps[1], sat_overlaps[2]);
    assert!(
        !(srgb_sat[1] > srgb_sat[0].saturating_add(12)
            && srgb_sat[1] > srgb_sat[2].saturating_add(12)),
        "SAI2 sRGB saturated overlap must not be green-dominant: {srgb_sat:?}"
    );
    assert!(
        !(lin_sat[1] > lin_sat[0].saturating_add(12) && lin_sat[1] > lin_sat[2].saturating_add(12)),
        "Linear saturated overlap must not be green-dominant: {lin_sat:?}"
    );
    assert!(
        km_sat[1] > km_sat[0].saturating_add(40)
            && km_sat[1] > km_sat[2].saturating_add(40)
            && km_sat[1] > srgb_sat[1].saturating_add(15),
        "Optical KM saturated overlap must be strongly green-dominant: km={km_sat:?} vs srgb={srgb_sat:?}"
    );
    let luma =
        |px: [u8; 4]| u32::from(px[0]) * 213 + u32::from(px[1]) * 715 + u32::from(px[2]) * 72;
    assert!(
        luma(srgb_sat) < luma(lin_sat),
        "SAI2 sRGB saturated mix ({srgb_sat:?}) should be darker/softer than Linear ({lin_sat:?})"
    );
}

#[test]
fn brush_shelf_actions_and_delete_preserves_blank_slot() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::SetBrushShelfHeight(210.0), 800.0, 600.0);
    assert!((ctrl.view_model().workspace_layout.brush_shelf_height - 210.0).abs() < 1e-3);

    ctrl.apply_action(StudioAction::SetBrushShelfHeight(12.0), 800.0, 600.0);
    assert!((ctrl.view_model().workspace_layout.brush_shelf_height - 76.0).abs() < 1e-3);

    // Move first built-in classic brush to slot 9 leaving slot 0 blank
    let classic0 = ctrl.view_model().brush_shelf_slots["classic"][0]
        .clone()
        .unwrap();
    let classic1 = ctrl.view_model().brush_shelf_slots["classic"][1]
        .clone()
        .unwrap();
    ctrl.apply_action(
        StudioAction::MoveBrushShelfSlot {
            tab: "classic".to_owned(),
            from_slot: 0,
            to_slot: 9,
        },
        800.0,
        600.0,
    );
    let vm = ctrl.view_model();
    assert_eq!(vm.brush_shelf_slots["classic"][0], None);
    assert_eq!(
        vm.brush_shelf_slots["classic"][9].as_deref(),
        Some(classic0.as_str())
    );

    // Swap slot 1 and slot 9
    ctrl.apply_action(
        StudioAction::MoveBrushShelfSlot {
            tab: "classic".to_owned(),
            from_slot: 1,
            to_slot: 9,
        },
        800.0,
        600.0,
    );
    let vm = ctrl.view_model();
    assert_eq!(
        vm.brush_shelf_slots["classic"][1].as_deref(),
        Some(classic0.as_str())
    );
    assert_eq!(
        vm.brush_shelf_slots["classic"][9].as_deref(),
        Some(classic1.as_str())
    );

    // Insert & remove blank slot
    ctrl.apply_action(
        StudioAction::InsertBrushShelfBlankSlot {
            tab: "classic".to_owned(),
            slot: 1,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().brush_shelf_slots["classic"][1], None);
    assert_eq!(
        ctrl.view_model().brush_shelf_slots["classic"][2].as_deref(),
        Some(classic0.as_str())
    );
    ctrl.apply_action(
        StudioAction::RemoveBrushShelfBlankSlot {
            tab: "classic".to_owned(),
            slot: 1,
        },
        800.0,
        600.0,
    );
    assert_eq!(
        ctrl.view_model().brush_shelf_slots["classic"][1].as_deref(),
        Some(classic0.as_str())
    );

    // Compact & reset
    ctrl.apply_action(
        StudioAction::CompactBrushShelfTab("classic".to_owned()),
        800.0,
        600.0,
    );
    assert!(ctrl.view_model().brush_shelf_slots["classic"]
        .iter()
        .all(Option::is_some));
    ctrl.apply_action(
        StudioAction::ResetBrushShelfTab("classic".to_owned()),
        800.0,
        600.0,
    );
    assert_eq!(
        ctrl.view_model().brush_shelf_slots["classic"][0].as_deref(),
        Some(classic0.as_str())
    );

    // Save custom presets at specific slots and confirm deleting leaves a blank slot
    ctrl.apply_action(
        StudioAction::SaveCustomBrushPresetAtSlot { slot: 2, tab: None },
        800.0,
        600.0,
    );
    let id_a = ctrl.view_model().active_custom_preset_id.clone().unwrap();
    ctrl.apply_action(
        StudioAction::SaveCustomBrushPresetAtSlot { slot: 5, tab: None },
        800.0,
        600.0,
    );
    let id_b = ctrl.view_model().active_custom_preset_id.clone().unwrap();
    let custom_slots = &ctrl.view_model().brush_shelf_slots["custom"];
    assert_eq!(custom_slots[0], None);
    assert_eq!(custom_slots[1], None);
    assert_eq!(custom_slots[2].as_deref(), Some(id_a.as_str()));
    assert_eq!(custom_slots[5].as_deref(), Some(id_b.as_str()));

    ctrl.apply_action(StudioAction::DeleteCustomBrushPreset(id_a), 800.0, 600.0);
    let after_del = &ctrl.view_model().brush_shelf_slots["custom"];
    assert_eq!(after_del[2], None);
    assert_eq!(after_del[5].as_deref(), Some(id_b.as_str()));
}

#[test]
fn brush_shelf_dynamic_tabs_quick_add_delete_and_reset_all() {
    let mut ctrl = StudioController::new();
    let initial_tabs = ctrl.view_model().brush_shelf_tabs.clone();
    assert_eq!(initial_tabs.len(), 6);

    // Create a custom tab
    ctrl.apply_action(
        StudioAction::CreateBrushShelfTab {
            name: "Favorites".to_owned(),
        },
        800.0,
        600.0,
    );
    let tabs_after_create = ctrl.view_model().brush_shelf_tabs.clone();
    assert_eq!(tabs_after_create.len(), 7);
    let fav_id = tabs_after_create.last().unwrap().id.clone();
    assert_eq!(tabs_after_create.last().unwrap().name, "Favorites");

    // Rename & reorder
    ctrl.apply_action(
        StudioAction::RenameBrushShelfTab {
            tab: fav_id.clone(),
            name: "Lineart Favs".to_owned(),
        },
        800.0,
        600.0,
    );
    assert_eq!(
        ctrl.view_model()
            .brush_shelf_tabs
            .iter()
            .find(|t| t.id == fav_id)
            .unwrap()
            .name,
        "Lineart Favs"
    );
    ctrl.apply_action(
        StudioAction::ReorderBrushShelfTab {
            tab: fav_id.clone(),
            delta: -1,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().brush_shelf_tabs[5].id, fav_id);

    // Save a custom preset directly into the custom tab at slot 2
    ctrl.apply_action(
        StudioAction::SaveCustomBrushPresetAtSlot {
            slot: 2,
            tab: Some(fav_id.clone()),
        },
        800.0,
        600.0,
    );
    let custom_id = ctrl.view_model().active_custom_preset_id.clone().unwrap();
    let custom_ref = format!("custom:{custom_id}");
    assert_eq!(
        ctrl.view_model().brush_shelf_slots[&fav_id][2].as_deref(),
        Some(custom_ref.as_str())
    );

    // Quick-add a built-in brush (append preserves intentional blank gaps and pushes at end)
    ctrl.apply_action(
        StudioAction::AddBrushToShelfTab {
            tab: fav_id.clone(),
            brush_ref: "builtin:sai_gpen".to_owned(),
            slot: None,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().brush_shelf_slots[&fav_id][0], None);
    assert_eq!(
        ctrl.view_model().brush_shelf_slots[&fav_id][3].as_deref(),
        Some("builtin:sai_gpen")
    );

    // Also add the custom preset to classic tab to verify cross-tab deletion cleanup
    ctrl.apply_action(
        StudioAction::AddBrushToShelfTab {
            tab: "classic".to_owned(),
            brush_ref: custom_ref.clone(),
            slot: Some(12),
        },
        800.0,
        600.0,
    );
    assert_eq!(
        ctrl.view_model().brush_shelf_slots["classic"][12].as_deref(),
        Some(custom_ref.as_str())
    );

    // Removing from tab leaves a blank slot (and trims trailing blanks) while preserving the preset itself
    ctrl.apply_action(
        StudioAction::RemoveBrushFromShelfTab {
            tab: fav_id.clone(),
            slot: 3,
        },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().brush_shelf_slots[&fav_id].len(), 3);
    assert_eq!(
        ctrl.view_model().brush_shelf_slots[&fav_id][2].as_deref(),
        Some(custom_ref.as_str())
    );
    assert!(ctrl
        .view_model()
        .custom_presets
        .iter()
        .any(|p| p.id == custom_id));

    // Delete tab preserves custom presets
    ctrl.apply_action(
        StudioAction::DeleteBrushShelfTab {
            tab: fav_id.clone(),
        },
        800.0,
        600.0,
    );
    assert!(!ctrl
        .view_model()
        .brush_shelf_tabs
        .iter()
        .any(|t| t.id == fav_id));
    assert!(ctrl
        .view_model()
        .custom_presets
        .iter()
        .any(|p| p.id == custom_id));

    // Last-tab delete guard (>= 1 tab always remains)
    while ctrl.view_model().brush_shelf_tabs.len() > 1 {
        let drop_id = ctrl
            .view_model()
            .brush_shelf_tabs
            .last()
            .unwrap()
            .id
            .clone();
        ctrl.apply_action(
            StudioAction::DeleteBrushShelfTab { tab: drop_id },
            800.0,
            600.0,
        );
    }
    let sole_id = ctrl.view_model().brush_shelf_tabs[0].id.clone();
    ctrl.apply_action(
        StudioAction::DeleteBrushShelfTab { tab: sole_id },
        800.0,
        600.0,
    );
    assert_eq!(ctrl.view_model().brush_shelf_tabs.len(), 1);

    // Deleting a custom preset clears references across all remaining tabs
    ctrl.apply_action(StudioAction::ResetAllBrushShelfTabs, 800.0, 600.0);
    assert_eq!(ctrl.view_model().brush_shelf_tabs.len(), 6);
    assert!(ctrl
        .view_model()
        .custom_presets
        .iter()
        .any(|p| p.id == custom_id));
    ctrl.apply_action(
        StudioAction::AddBrushToShelfTab {
            tab: "classic".to_owned(),
            brush_ref: custom_ref.clone(),
            slot: Some(10),
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::AddBrushToShelfTab {
            tab: "sketch".to_owned(),
            brush_ref: custom_ref.clone(),
            slot: Some(6),
        },
        800.0,
        600.0,
    );
    ctrl.apply_action(
        StudioAction::DeleteCustomBrushPreset(custom_id.clone()),
        800.0,
        600.0,
    );
    assert!(ctrl.view_model().brush_shelf_slots["classic"]
        .iter()
        .all(|s| s.as_deref() != Some(custom_ref.as_str())));
    assert!(ctrl.view_model().brush_shelf_slots["sketch"]
        .iter()
        .all(|s| s.as_deref() != Some(custom_ref.as_str())));
}

#[test]
fn controller_exports_and_imports_unified_trajectory_json_both_modes() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    let p0 = ctrl.doc_to_screen(20.0, 20.0);
    let p1 = ctrl.doc_to_screen(90.0, 80.0);
    ctrl.begin_pointer(p0[0], p0[1], 0.8, 0.0);
    ctrl.move_pointer(p1[0], p1[1], 0.9, 16.0);
    ctrl.end_pointer();
    assert_eq!(ctrl.trajectory_strokes_for_test().len(), 1);

    let tmp_path = std::env::temp_dir().join(format!(
        "saier-studio-traj-{}.saier.trajectory.json",
        std::process::id()
    ));
    ctrl.apply_action(
        StudioAction::ExportTrajectoryJsonTo(tmp_path.clone()),
        1440.0,
        900.0,
    );
    assert!(tmp_path.is_file());
    let text = std::fs::read_to_string(&tmp_path).unwrap();
    let doc = saier_timelapse::TrajectoryDocument::parse_json(&text).unwrap();
    assert_eq!(doc.schema, saier_timelapse::SAIER_TRAJECTORY_SCHEMA);

    // Import for replay on a fresh controller does not alter live canvas or layer count.
    let mut replay_ctrl = StudioController::new();
    replay_ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 64,
            height: 64,
        },
        1440.0,
        900.0,
    );
    let layers_before = replay_ctrl.view_model().layers.len();
    replay_ctrl.apply_action(
        StudioAction::ImportTrajectoryJsonForReplay(tmp_path.clone()),
        1440.0,
        900.0,
    );
    let vm_replay = replay_ctrl.view_model();
    assert!(vm_replay.replay_mode);
    assert_eq!(vm_replay.replay_source, ReplaySource::StrokeTrajectory);
    assert_eq!(vm_replay.trajectory_strokes, 1);
    assert_eq!(vm_replay.layers.len(), layers_before);

    // Import and redraw to canvas creates layer(s), resizes blank canvas, and can undo.
    let mut draw_ctrl = StudioController::new();
    draw_ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 64,
            height: 64,
        },
        1440.0,
        900.0,
    );
    let initial_layers = draw_ctrl.view_model().layers.len();
    draw_ctrl.apply_action(
        StudioAction::ImportTrajectoryJsonRedrawToCanvas(tmp_path.clone()),
        1440.0,
        900.0,
    );
    let _ = std::fs::remove_file(&tmp_path);
    let vm_drawn = draw_ctrl.view_model();
    assert!(!vm_drawn.replay_mode);
    assert_eq!(vm_drawn.canvas_width, 128);
    assert_eq!(vm_drawn.canvas_height, 128);
    assert!(vm_drawn.layers.len() > initial_layers);
    assert_eq!(vm_drawn.trajectory_strokes, 1);

    // Single undo reverts the import, canvas size, and trajectory entries.
    draw_ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    let vm_undone = draw_ctrl.view_model();
    assert_eq!(vm_undone.layers.len(), initial_layers);
    assert_eq!(vm_undone.canvas_width, 64);
    assert_eq!(vm_undone.canvas_height, 64);
    assert_eq!(vm_undone.trajectory_strokes, 0);

    // Dropping a .saier.trajectory.json file loads it non-destructively into replay mode.
    let drop_path = std::env::temp_dir().join(format!(
        "saier-studio-traj-drop-{}.saier.trajectory.json",
        std::process::id()
    ));
    std::fs::write(&drop_path, &text).unwrap();
    let mut drop_ctrl = StudioController::new();
    let drop_layers_before = drop_ctrl.view_model().layers.len();
    drop_ctrl.apply_action(StudioAction::DropFile(drop_path.clone()), 1440.0, 900.0);
    let _ = std::fs::remove_file(&drop_path);
    let vm_drop = drop_ctrl.view_model();
    assert!(vm_drop.replay_mode);
    assert_eq!(vm_drop.replay_source, ReplaySource::StrokeTrajectory);
    assert_eq!(vm_drop.trajectory_strokes, 1);
    assert_eq!(vm_drop.layers.len(), drop_layers_before);
}

#[test]
fn immersive_mode_exits_via_escape_and_layout_actions() {
    use saier_studio::keymap::{KeyChord, KeyCodeName};
    use saier_studio::prefs::WorkspacePreset;

    let mut ctrl = StudioController::new();
    let vw = 1280.0;
    let vh = 800.0;

    // Entering immersive mode sets flag.
    ctrl.apply_action(StudioAction::ToggleImmersive, vw, vh);
    assert!(ctrl.view_model().immersive_mode);

    // Esc exits immersive mode when no selection is active.
    assert!(ctrl.handle_key_chord(KeyChord::plain(KeyCodeName::Escape), vw, vh));
    assert!(!ctrl.view_model().immersive_mode);

    // When a selection is active, first Esc deselects, second Esc exits immersive mode.
    ctrl.apply_action(StudioAction::SelectAll, vw, vh);
    assert!(ctrl.view_model().has_selection);
    ctrl.apply_action(StudioAction::ToggleImmersive, vw, vh);
    assert!(ctrl.view_model().immersive_mode);

    assert!(ctrl.handle_key_chord(KeyChord::plain(KeyCodeName::Escape), vw, vh));
    assert!(!ctrl.view_model().has_selection);
    assert!(ctrl.view_model().immersive_mode);

    assert!(ctrl.handle_key_chord(KeyChord::plain(KeyCodeName::Escape), vw, vh));
    assert!(!ctrl.view_model().immersive_mode);

    // ToggleLeftDock exits immersive mode and ensures left dock is visible.
    ctrl.apply_action(StudioAction::ToggleImmersive, vw, vh);
    assert!(ctrl.view_model().immersive_mode);
    ctrl.apply_action(StudioAction::ToggleLeftDock, vw, vh);
    assert!(!ctrl.view_model().immersive_mode);
    assert!(ctrl.view_model().show_left_dock);

    // ToggleRightDock exits immersive mode and ensures right dock is visible.
    ctrl.apply_action(StudioAction::ToggleImmersive, vw, vh);
    assert!(ctrl.view_model().immersive_mode);
    ctrl.apply_action(StudioAction::ToggleRightDock, vw, vh);
    assert!(!ctrl.view_model().immersive_mode);
    assert!(ctrl.view_model().show_right_dock);

    // SetWorkspacePreset exits immersive mode.
    ctrl.apply_action(StudioAction::ToggleImmersive, vw, vh);
    assert!(ctrl.view_model().immersive_mode);
    ctrl.apply_action(
        StudioAction::SetWorkspacePreset(WorkspacePreset::Sai2Classic),
        vw,
        vh,
    );
    assert!(!ctrl.view_model().immersive_mode);
    assert!(ctrl.view_model().show_left_dock);
    assert!(ctrl.view_model().show_right_dock);

    // ResetWorkspaceLayout exits immersive mode.
    ctrl.apply_action(StudioAction::ToggleImmersive, vw, vh);
    assert!(ctrl.view_model().immersive_mode);
    ctrl.apply_action(StudioAction::ResetWorkspaceLayout, vw, vh);
    assert!(!ctrl.view_model().immersive_mode);
    assert!(ctrl.view_model().show_left_dock);
    assert!(ctrl.view_model().show_right_dock);
}

#[test]
fn new_document_tab_with_print_template_configures_dpi_transparency_soft_proof_and_overlay() {
    use saier_scene::{builtin_print_templates, SoftProofProfile};

    let mut ctrl = StudioController::new();
    let acrylic = builtin_print_templates()
        .iter()
        .find(|p| p.spec.id == "acrylic_standee_15cm")
        .unwrap();

    ctrl.apply_action(
        StudioAction::NewDocumentTabWithTemplate {
            width: acrylic.recommended_width_px.min(512),
            height: acrylic.recommended_height_px.min(512),
            dpi: Some(350.0),
            transparent_bg: true,
            print_template: Some(acrylic.spec.clone()),
            enable_soft_proof: true,
            title: Some("Test Standee".to_owned()),
        },
        1280.0,
        800.0,
    );

    let vm = ctrl.view_model();
    assert!((vm.canvas_dpi - 350.0).abs() < 1e-3);
    assert_eq!(
        vm.soft_proof.profile,
        SoftProofProfile::JapanColor2001Coated
    );
    assert!(ctrl.has_non_selection_viewport_overlays());
    assert_eq!(
        vm.print_template.as_ref().map(|t| t.id.as_str()),
        Some("acrylic_standee_15cm")
    );
    let ov = vm.print_template_overlay.as_ref().expect("overlay view");
    assert!(ov.visible);
    assert!(ov.guides.len() >= 4);

    // Paper background layer should be initialized hidden for transparent_bg templates.
    let snap = ctrl.store().snapshot("main").unwrap();
    let paper = snap
        .nodes
        .values()
        .find(|n| n.semantic.role == saier_scene::SemanticRole::Background)
        .expect("paper layer");
    assert!(!paper.visible);

    // Toggling guides off hides the overlay and releases viewport overlay tracking.
    ctrl.apply_action(StudioAction::TogglePrintTemplateGuides, 1280.0, 800.0);
    assert!(!ctrl.view_model().print_template.as_ref().unwrap().visible);
    assert!(!ctrl.has_non_selection_viewport_overlays());

    // Toggling trim mask flips state independently.
    ctrl.apply_action(StudioAction::TogglePrintTemplateMask, 1280.0, 800.0);
    assert!(
        ctrl.view_model()
            .print_template
            .as_ref()
            .unwrap()
            .show_trim_mask
    );

    // Clearing print template removes it from snapshot.
    ctrl.apply_action(StudioAction::SetPrintTemplate(None), 1280.0, 800.0);
    assert!(ctrl.view_model().print_template.is_none());
}
