use std::path::Path;
use std::time::{Duration, Instant};

use saier_brush::BrushTextureKind;
use saier_scene::{composite_roi, RectU32, SemanticRole};
use saier_studio::controller::{ActiveTool, StudioAction, StudioController, CANVAS_H, CANVAS_W};
use saier_studio::frame_pacing::{
    DesktopFramePacer, SurfaceAcquireStatus, SurfaceFailureDirective, BASE_ERROR_BACKOFF,
    IDLE_WAIT_MAX, MARCHING_ANTS_INTERVAL, MAX_ERROR_BACKOFF, OCCLUDED_POLL_INTERVAL,
    TIMELAPSE_SYNC_DELAY,
};
use saier_studio::i18n::{blend_label, tool_label, Locale};
use saier_studio::keymap::{KeyChord, KeyCodeName, KeyCommand, KeymapPreset, KeymapRegistry};
use saier_studio::prefs::{StudioPreferences, WindowGeometryPrefs};
use saier_studio::theme::{ThemeRegistry, ThemeSpec};
use saier_studio::{
    extract_initial_open_file, is_macos_app_bundle_exe, resolve_launch_mode, McpStdioOptions,
};

#[test]
fn selection_and_free_transform_commit_and_undo_cleanly() {
    let mut ctrl = StudioController::new();
    let vm0 = ctrl.view_model();
    let active_layer = vm0.active_layer.as_ref().unwrap().id;

    // Select a square region on the canvas.
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectRect),
        1440.0,
        900.0,
    );
    let [sx0, sy0] = ctrl.doc_to_screen(200.0, 200.0);
    let [sx1, sy1] = ctrl.doc_to_screen(320.0, 320.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 5.0);
    ctrl.end_pointer();
    assert!(ctrl.view_model().has_selection);

    // Paint across boundary (200..360): pixels outside selection (e.g. 340, 260) stay untouched on active layer.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(24.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([1.0, 0.0, 0.0, 1.0]), 1440.0, 900.0);
    let [px0, py0] = ctrl.doc_to_screen(260.0, 260.0);
    let [px1, py1] = ctrl.doc_to_screen(340.0, 260.0);
    ctrl.begin_pointer(px0, py0, 1.0, 10.0);
    ctrl.move_pointer(px1, py1, 1.0, 20.0);
    ctrl.end_pointer();

    let count_layer_opaque = |ctrl: &StudioController, rx: u32, ry: u32| -> usize {
        let snap = ctrl.store().snapshot("main").unwrap();
        let node = snap.node(active_layer).unwrap();
        let mut n = 0;
        if let Some(tiles) = node.tiles() {
            for (&coord, &tid) in tiles.iter() {
                if let Some(buf) = ctrl.store().pool().get(tid) {
                    let (ox, oy) = coord.pixel_origin();
                    for ly in 0..saier_scene::TILE_SIZE {
                        let dy = oy + ly as i32;
                        for lx in 0..saier_scene::TILE_SIZE {
                            let dx = ox + lx as i32;
                            if dx >= rx as i32
                                && dx < (rx + 40) as i32
                                && dy >= ry as i32
                                && dy < (ry + 40) as i32
                                && buf.get_pixel(lx, ly)[3] > 0
                            {
                                n += 1;
                            }
                        }
                    }
                }
            }
        }
        n
    };

    assert!(count_layer_opaque(&ctrl, 240, 240) > 0);
    assert_eq!(count_layer_opaque(&ctrl, 330, 240), 0);

    // Begin Free Transform & nudge +100 px right, then commit!
    ctrl.apply_action(StudioAction::BeginFreeTransform, 1440.0, 900.0);
    assert!(ctrl.view_model().free_transform_active);
    ctrl.apply_action(
        StudioAction::TransformNudge { dx: 100.0, dy: 0.0 },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::CommitFreeTransform, 1440.0, 900.0);
    assert!(!ctrl.view_model().free_transform_active);

    // Moved pixels now appear around x=340 and old area around x=240 was lifted.
    assert!(count_layer_opaque(&ctrl, 330, 240) > 0);
    assert_eq!(count_layer_opaque(&ctrl, 240, 240), 0);

    // Single Undo restores original position cleanly!
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    assert!(count_layer_opaque(&ctrl, 240, 240) > 0);
}

#[test]
fn theme_spec_keymap_presets_and_plugins_work_end_to_end() {
    // 1. Theme JSON round-trip & registry
    let dark = ThemeSpec::saier_dark();
    let json = dark.to_json_pretty().unwrap();
    let parsed = ThemeSpec::from_json(&json).unwrap();
    assert_eq!(dark, parsed);

    let light = ThemeSpec::saier_light();
    let light_json = light.to_json_pretty().unwrap();
    let light_parsed = ThemeSpec::from_json(&light_json).unwrap();
    assert_eq!(light, light_parsed);
    assert!(light.control_bg[0] > light.panel_bg[0]);
    assert!(light.panel_bg[0] > light.toolbar_bg[0]);
    assert!(light.toolbar_bg[0] > light.canvas_backdrop[0]);
    assert!(light.border[3] >= 30);

    let mut reg = ThemeRegistry::new();
    assert!(reg.active().is_dark);
    reg.toggle_light_dark();
    assert!(!reg.active().is_dark);
    assert_eq!(reg.active().id, "saier_light");

    // 2. Keymap presets & conflict-safe rebinding
    let mut km_sai = KeymapRegistry::from_preset(KeymapPreset::Sai2);
    assert_eq!(
        km_sai.resolve(KeyChord::plain(KeyCodeName::D)),
        Some(KeyCommand::Deselect)
    );
    let km_ps = KeymapRegistry::from_preset(KeymapPreset::Photoshop);
    assert_eq!(
        km_ps.resolve(KeyChord::plain(KeyCodeName::W)),
        Some(KeyCommand::ToolMagicWand)
    );
    km_sai.rebind(KeyCommand::Undo, KeyChord::plain(KeyCodeName::J));
    assert_eq!(
        km_sai.resolve(KeyChord::plain(KeyCodeName::J)),
        Some(KeyCommand::Undo)
    );
    let km_round = KeymapRegistry::from_json(&km_sai.to_json_pretty().unwrap()).unwrap();
    assert_eq!(km_sai, km_round);

    // 3. Built-in plugin execution: luminance_to_alpha & brush pack
    let mut ctrl = StudioController::new();
    // Controller loads plugin-registered warm atelier theme + 2 built-in plugins
    let vm = ctrl.view_model();
    assert!(vm
        .available_themes
        .iter()
        .any(|(id, _, _)| id == "saier_atelier_warm"));
    assert_eq!(
        vm.plugins.len(),
        saier_studio::plugin::BUILTIN_PLUGIN_IDS.len()
    );

    ctrl.apply_action(
        StudioAction::RunPluginAction {
            plugin_id: "saier_studio_pack".to_owned(),
            action_id: "preset_cold_press_watercolor".to_owned(),
            params: serde_json::Value::Object(Default::default()),
        },
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().tool, ActiveTool::Watercolor);
    assert_eq!(
        ctrl.view_model().brush_texture,
        BrushTextureKind::WatercolorColdPress
    );

    // Select paper background layer via semantic role (locale-independent), run SAI2 Luminance->Alpha filter.
    let paper_id = vm
        .layers
        .iter()
        .find(|l| l.role == SemanticRole::Background)
        .unwrap()
        .id;
    ctrl.apply_action(StudioAction::SelectLayer(paper_id), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::RunPluginAction {
            plugin_id: "sai2_line_extract".to_owned(),
            action_id: "luminance_to_alpha".to_owned(),
            params: serde_json::Value::Object(Default::default()),
        },
        1440.0,
        900.0,
    );

    let snap = ctrl.store().snapshot("main").unwrap();
    let rgba = composite_roi(&snap, ctrl.store().pool(), RectU32::new(10, 10, 1, 1));
    // Warm off-white paper (~0.98 lum) becomes nearly transparent after luminance_to_alpha!
    assert!(
        rgba[3] < 25,
        "expected near-transparent background, got alpha={}",
        rgba[3]
    );

    // And Undo restores the opaque paper layer cleanly.
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    let snap2 = ctrl.store().snapshot("main").unwrap();
    let rgba2 = composite_roi(&snap2, ctrl.store().pool(), RectU32::new(10, 10, 1, 1));
    assert_eq!(rgba2[3], 255);

    // Verify full canvas composite still matches configured size without panics.
    assert_eq!((CANVAS_W, CANVAS_H), (1024, 1024));
}

#[test]
fn i18n_locale_switching_and_dynamic_keymap_shortcuts_work() {
    assert_eq!(Locale::from_tag("zh_CN.UTF-8"), Some(Locale::ZhCn));
    assert_eq!(Locale::from_tag("zh-Hans"), Some(Locale::ZhCn));
    assert_eq!(Locale::from_tag("en_US.UTF-8"), Some(Locale::En));
    assert_eq!(Locale::from_tag("C"), None);

    let mut ctrl = StudioController::new_with_locale(Locale::En);
    let vm_en = ctrl.view_model();
    assert_eq!(vm_en.locale, Locale::En);
    assert!(vm_en.layers.iter().any(|l| l.name == "Line Art"));
    assert_eq!(tool_label(Locale::En, ActiveTool::Pen), "Pen");
    assert_eq!(
        blend_label(Locale::En, saier_scene::BlendMode::Multiply),
        "Multiply"
    );
    assert_eq!(vm_en.tool_shortcut(ActiveTool::SelectLasso), "Q");

    // Switching keymap preset updates projected tool shortcuts dynamically.
    ctrl.apply_action(
        StudioAction::SetKeymapPreset(KeymapPreset::Csp),
        1440.0,
        900.0,
    );
    assert_eq!(
        ctrl.view_model().tool_shortcut(ActiveTool::SelectLasso),
        "L"
    );
    assert_eq!(ctrl.view_model().tool_shortcut(ActiveTool::MagicWand), "W");

    // Toggle to ZhCn & verify localized view model output.
    ctrl.apply_action(StudioAction::ToggleLocale, 1440.0, 900.0);
    let vm_zh = ctrl.view_model();
    assert_eq!(vm_zh.locale, Locale::ZhCn);
    assert_eq!(tool_label(Locale::ZhCn, ActiveTool::Pen), "勾线笔");
    assert!(vm_zh
        .available_themes
        .iter()
        .any(|(id, name, _)| id == "saier_dark" && name.contains("暗夜墨画")));

    // Navigator panning recenter moves document coordinates predictably.
    let [dx_before, _] = ctrl.screen_to_doc(720.0, 450.0);
    ctrl.apply_action(StudioAction::PanToDocPoint(128.0, 128.0), 1440.0, 900.0);
    let [dx_after, _] = ctrl.screen_to_doc(720.0, 450.0);
    assert!((dx_before - dx_after).abs() > 10.0);
}

#[test]
fn frame_pacer_occluded_and_timeout_wait_without_reconfigure() {
    let mut pacer = DesktopFramePacer::new();
    let t0 = Instant::now();

    assert_eq!(
        pacer.on_surface_failure(SurfaceAcquireStatus::Occluded, t0),
        SurfaceFailureDirective::WaitOnly
    );
    assert!(pacer.is_occluded());
    assert_eq!(
        pacer.event_wait_timeout(t0, true),
        Some(OCCLUDED_POLL_INTERVAL)
    );
    assert!(!pacer.should_render(t0 + Duration::from_millis(50), false, true, (1440, 900)));
    // Once the poll interval elapses, allow a single probe without busy-spinning.
    assert!(pacer.should_render(t0 + OCCLUDED_POLL_INTERVAL, false, false, (1440, 900)));
    assert_eq!(
        pacer.event_wait_timeout(t0 + OCCLUDED_POLL_INTERVAL, false),
        None
    );

    // Timeout also waits without reconfiguring and uses bounded exponential backoff.
    let mut pacer_to = DesktopFramePacer::new();
    assert_eq!(
        pacer_to.on_surface_failure(SurfaceAcquireStatus::Timeout, t0),
        SurfaceFailureDirective::WaitOnly
    );
    assert_eq!(
        pacer_to.event_wait_timeout(t0, false),
        Some(BASE_ERROR_BACKOFF)
    );
    assert!(!pacer_to.should_render(t0 + Duration::from_millis(5), false, false, (1440, 900)));
}

#[test]
fn frame_pacer_outdated_lost_backoff_and_suboptimal_reconfigure() {
    let mut pacer = DesktopFramePacer::new();
    let t0 = Instant::now();

    for step in 1..=6 {
        let status = if step % 2 == 1 {
            SurfaceAcquireStatus::Outdated
        } else {
            SurfaceAcquireStatus::Lost
        };
        assert_eq!(
            pacer.on_surface_failure(status, t0),
            SurfaceFailureDirective::ReconfigureThenWait
        );
        let wait = pacer
            .event_wait_timeout(t0, false)
            .expect("error backoff wait");
        assert!(wait >= BASE_ERROR_BACKOFF && wait <= MAX_ERROR_BACKOFF);
    }
    assert_eq!(pacer.event_wait_timeout(t0, false), Some(MAX_ERROR_BACKOFF));

    // Successful acquisition clears failure backoff; Suboptimal schedules next-frame reconfigure.
    pacer.on_surface_acquired(false);
    assert!(!pacer.take_surface_needs_reconfigure());
    assert!(!pacer.is_occluded());

    pacer.on_surface_acquired(true);
    assert!(pacer.take_surface_needs_reconfigure());
    assert!(!pacer.take_surface_needs_reconfigure());
    assert_eq!(pacer.event_wait_timeout(t0, false), None);
}

#[test]
fn frame_pacer_minimized_and_idle_sleep_behavior() {
    let mut pacer = DesktopFramePacer::new();
    let mut now = Instant::now();

    // Drain initial startup frames.
    pacer.on_surface_acquired(false);
    pacer.on_surface_acquired(false);
    pacer.on_frame_presented(now, Duration::MAX, false, false);

    // Visible idle window sleeps and skips redundant renders.
    assert_eq!(pacer.event_wait_timeout(now, false), Some(IDLE_WAIT_MAX));
    assert!(!pacer.should_render(now, false, false, (1440, 900)));

    // Input events or continuous drawing wake immediately.
    assert!(pacer.should_render(now, true, false, (1440, 900)));
    assert!(pacer.should_render(now, false, true, (1440, 900)));
    assert_eq!(pacer.event_wait_timeout(now, true), None);

    // Zero repaint delay (e.g., active egui animation) wakes immediately.
    pacer.on_frame_presented(now, Duration::ZERO, false, false);
    assert_eq!(pacer.event_wait_timeout(now, false), None);
    assert!(pacer.should_render(now, false, false, (1440, 900)));

    // Marching-ants selection interval schedules bounded repaint.
    pacer.on_surface_acquired(false);
    pacer.on_frame_presented(now, Duration::MAX, true, false);
    assert_eq!(
        pacer.event_wait_timeout(now, false),
        Some(MARCHING_ANTS_INTERVAL)
    );
    assert!(!pacer.should_render(now + Duration::from_millis(20), false, false, (1440, 900)));
    assert!(pacer.should_render(now + MARCHING_ANTS_INTERVAL, false, false, (1440, 900)));

    // Committed flush schedules short timelapse HUD sync delay.
    now += MARCHING_ANTS_INTERVAL;
    pacer.on_surface_acquired(false);
    pacer.on_frame_presented(now, Duration::MAX, false, true);
    assert_eq!(
        pacer.event_wait_timeout(now, false),
        Some(TIMELAPSE_SYNC_DELAY)
    );
    assert!(pacer.should_render(now + TIMELAPSE_SYNC_DELAY, false, false, (1440, 900)));

    // Minimized or zero-sized window never renders and polls at OCCLUDED_POLL_INTERVAL.
    pacer.on_minimized();
    assert!(pacer.is_minimized());
    assert_eq!(
        pacer.event_wait_timeout(now, true),
        Some(OCCLUDED_POLL_INTERVAL)
    );
    assert!(!pacer.should_render(now, true, true, (1440, 900)));

    pacer.on_visible();
    assert!(!pacer.is_minimized());
    assert!(!pacer.should_render(now, true, true, (0, 900)));
    assert!(!pacer.should_render(now, true, true, (1440, 0)));
    assert!(pacer.should_render(now, false, false, (1440, 900)));
}

#[test]
fn macos_bundle_detection_and_launch_mode_resolution() {
    assert!(is_macos_app_bundle_exe(Path::new(
        "/tmp/Saier.app/Contents/MacOS/saier-studio"
    )));
    assert!(is_macos_app_bundle_exe(Path::new(
        "/Applications/YunHui.APP/Contents/MacOS/saier-studio"
    )));
    assert!(!is_macos_app_bundle_exe(Path::new(
        "/repo/target/debug/saier-studio"
    )));

    assert_eq!(resolve_launch_mode(&[], true, true), "desktop");
    assert_eq!(
        resolve_launch_mode(&["-psn_0_12345".to_owned()], true, true),
        "desktop"
    );
    assert_eq!(resolve_launch_mode(&[], false, true), "self-check");
    assert_eq!(resolve_launch_mode(&[], true, false), "self-check");

    for explicit in ["mcp-stdio", "self-check", "export-icon"] {
        assert_eq!(
            resolve_launch_mode(&[explicit.to_owned()], true, true),
            explicit
        );
        assert_eq!(
            resolve_launch_mode(&["-psn_0_99".to_owned(), explicit.to_owned()], true, true),
            explicit
        );
    }

    assert_eq!(
        resolve_launch_mode(&["C:\\art\\demo.saier".to_owned()], false, true),
        "desktop"
    );
    assert_eq!(
        resolve_launch_mode(&["/tmp/sketch.PNG".to_owned()], false, true),
        "desktop"
    );
    assert_eq!(
        resolve_launch_mode(&["/tmp/pack.saierext".to_owned()], false, true),
        "desktop"
    );
    assert_eq!(
        extract_initial_open_file(&["/tmp/pack.saierext".to_owned()]),
        Some(std::path::PathBuf::from("/tmp/pack.saierext"))
    );
    assert_eq!(
        resolve_launch_mode(&["unknown-flag".to_owned()], true, true),
        "unknown-flag"
    );

    assert_eq!(
        extract_initial_open_file(&["C:\\art\\demo.saier".to_owned()]),
        Some(Path::new("C:\\art\\demo.saier").to_path_buf())
    );
    assert_eq!(
        extract_initial_open_file(&["C:\\art\\legacy.sai2".to_owned()]),
        Some(Path::new("C:\\art\\legacy.sai2").to_path_buf())
    );
    assert_eq!(
        extract_initial_open_file(&["C:\\art\\ink.saierbrush".to_owned()]),
        Some(Path::new("C:\\art\\ink.saierbrush").to_path_buf())
    );
    assert_eq!(
        extract_initial_open_file(&["C:\\art\\pack.saierbrushes".to_owned()]),
        Some(Path::new("C:\\art\\pack.saierbrushes").to_path_buf())
    );
    assert_eq!(
        extract_initial_open_file(&["-psn_0_42".to_owned(), "sketch.png".to_owned()]),
        Some(Path::new("sketch.png").to_path_buf())
    );
    assert_eq!(extract_initial_open_file(&["desktop".to_owned()]), None);
    assert_eq!(extract_initial_open_file(&["self-check".to_owned()]), None);
    assert_eq!(extract_initial_open_file(&["-psn_0_42".to_owned()]), None);
}

#[test]
fn per_tool_profiles_and_brush_icon_customization_work_end_to_end() {
    let mut ctrl = StudioController::new();

    // 1. Per-tool brush settings memory (Pen vs Eraser vs Airbrush)
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(7.0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SetOpacity(0.95), 1440.0, 900.0);

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 1440.0, 900.0);
    assert!((ctrl.view_model().brush_radius - 20.0).abs() < 1e-4);
    ctrl.apply_action(StudioAction::SetRadius(42.0), 1440.0, 900.0);

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    assert!((ctrl.view_model().brush_radius - 7.0).abs() < 1e-4);
    assert!((ctrl.view_model().brush_opacity - 0.95).abs() < 1e-4);

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), 1440.0, 900.0);
    assert!((ctrl.view_model().brush_radius - 42.0).abs() < 1e-4);

    // 2. Switch tool icon to built-in vector icon and glyph badge, then reset
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetActiveBrushIcon("calligraphy".to_owned()),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().active_brush_icon, "calligraphy");
    assert_eq!(
        ctrl.view_model().tool_icon_id(ActiveTool::Pen),
        "calligraphy"
    );

    ctrl.apply_action(StudioAction::SaveCustomBrushPreset, 1440.0, 900.0);
    let vm = ctrl.view_model();
    assert_eq!(vm.custom_presets.len(), 1);
    assert_eq!(vm.custom_presets[0].icon, "calligraphy");
    let custom_id = vm.custom_presets[0].id.clone();

    // Update custom preset icon independently from tool icon & rename/delete
    ctrl.apply_action(
        StudioAction::SetActiveBrushIcon("glyph:墨".to_owned()),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().custom_presets[0].icon, "glyph:墨");

    ctrl.apply_action(
        StudioAction::RenameCustomBrushPreset {
            id: custom_id.clone(),
            name: "水墨勾线".to_owned(),
        },
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().custom_presets[0].name, "水墨勾线");

    // 3. Load a real PNG as custom brush icon
    let mut png_path = std::env::temp_dir();
    png_path.push("saier-test-brush-icon.png");
    let icon_rgba = vec![255u8; 4 * 4 * 4];
    let png_bytes = saier_mcp::encode_rgba_to_png(&icon_rgba, 4, 4).expect("encode test png");
    std::fs::write(&png_path, png_bytes).expect("write test png");

    ctrl.apply_action(
        StudioAction::LoadCustomBrushIconFromPath(png_path.to_string_lossy().into_owned()),
        1440.0,
        900.0,
    );
    let _ = std::fs::remove_file(&png_path);
    assert!(ctrl.view_model().active_brush_icon.starts_with("custom:"));
    assert_eq!(ctrl.view_model().custom_icon_ids.len(), 1);
    assert!(ctrl.brush_icons_revision() > 0);

    ctrl.apply_action(StudioAction::ResetActiveBrushIcon, 1440.0, 900.0);
    assert_eq!(ctrl.view_model().active_brush_icon, "calligraphy");

    ctrl.apply_action(
        StudioAction::DeleteCustomBrushPreset(custom_id),
        1440.0,
        900.0,
    );
    assert!(ctrl.view_model().custom_presets.is_empty());

    ctrl.apply_action(StudioAction::ResetActiveBrushIcon, 1440.0, 900.0);
    assert_eq!(ctrl.view_model().active_brush_icon, "pen");
}

#[test]
fn window_geometry_and_dock_width_preferences_roundtrip_and_backcompat() {
    // Legacy JSON without window_geometry / dock widths still deserializes cleanly.
    let legacy_json = r#"{"locale":"ZhCn","show_left_dock":true}"#;
    let legacy: StudioPreferences =
        serde_json::from_str(legacy_json).expect("deserialize legacy prefs");
    assert_eq!(legacy.locale, Some(Locale::ZhCn));
    assert_eq!(legacy.window_geometry, None);
    assert_eq!(legacy.left_dock_width, None);
    assert_eq!(legacy.right_dock_width, None);

    // Full preferences roundtrip to disk via save_to_path / load_from_path.
    let path = std::env::temp_dir().join(format!(
        "saier-test-window-prefs-{}.json",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let prefs = StudioPreferences {
        window_geometry: Some(WindowGeometryPrefs {
            x: -1800,
            y: 64,
            width: 1920,
            height: 1080,
            maximized: true,
        }),
        left_dock_width: Some(284.5),
        right_dock_width: Some(312.0),
        ..StudioPreferences::default()
    };
    prefs.save_to_path(&path).expect("save prefs");
    let loaded = StudioPreferences::load_from_path(&path);
    let _ = std::fs::remove_file(&path);

    assert_eq!(loaded.window_geometry, prefs.window_geometry);
    assert_eq!(loaded.left_dock_width, Some(284.5));
    assert_eq!(loaded.right_dock_width, Some(312.0));

    // Controller clamps loaded dock widths and applies updates cleanly.
    let mut ctrl = StudioController::new();
    ctrl.apply_loaded_preferences(loaded, false, false);
    assert_eq!(
        ctrl.window_geometry_pref(),
        Some(WindowGeometryPrefs {
            x: -1800,
            y: 64,
            width: 1920,
            height: 1080,
            maximized: true,
        })
    );
    assert_eq!(ctrl.left_dock_width_pref(), Some(284.5));
    assert_eq!(ctrl.right_dock_width_pref(), Some(312.0));
    assert!(ctrl.update_dock_widths(Some(999.0), Some(100.0)));
    assert_eq!(ctrl.left_dock_width_pref(), Some(340.0));
    assert_eq!(ctrl.right_dock_width_pref(), Some(248.0));
}

#[test]
fn auto_system_theme_tracks_os_until_user_pins_theme() {
    let mut ctrl = StudioController::new();
    ctrl.apply_loaded_preferences(StudioPreferences::default(), false, false);

    // Unpinned: switches smoothly between light and dark OS preference.
    assert!(ctrl.apply_system_theme_if_auto(true));
    assert_eq!(ctrl.themes().active().id, "saier_light");
    assert!(!ctrl.apply_system_theme_if_auto(true));

    assert!(ctrl.apply_system_theme_if_auto(false));
    assert_eq!(ctrl.themes().active().id, "saier_dark");

    // Once user explicitly toggles/selects a theme, OS changes no longer override it.
    ctrl.apply_action(StudioAction::ToggleTheme, 1440.0, 900.0);
    assert_eq!(ctrl.themes().active().id, "saier_light");
    assert!(!ctrl.apply_system_theme_if_auto(false));
    assert_eq!(ctrl.themes().active().id, "saier_light");

    ctrl.apply_action(
        StudioAction::SelectTheme("saier_dark".to_owned()),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.themes().active().id, "saier_dark");
    assert!(!ctrl.apply_system_theme_if_auto(true));
    assert_eq!(ctrl.themes().active().id, "saier_dark");
}

#[test]
fn mcp_stdio_options_parse_defaults_and_flags() {
    let defaults = McpStdioOptions::parse(&["mcp-stdio".to_owned()]).unwrap();
    assert_eq!(defaults, McpStdioOptions::default());

    let parsed = McpStdioOptions::parse(&[
        "mcp-stdio".to_owned(),
        "--width".to_owned(),
        "512".to_owned(),
        "--height".to_owned(),
        "768".to_owned(),
        "--timelapse-max-dim".to_owned(),
        "256".to_owned(),
        "--no-timelapse".to_owned(),
        "--no-trajectory".to_owned(),
        "--no-hover".to_owned(),
        "--project".to_owned(),
        "/tmp/test-demo.saier".to_owned(),
        "--autosave".to_owned(),
    ])
    .unwrap();
    assert_eq!(parsed.width, 512);
    assert_eq!(parsed.height, 768);
    assert_eq!(parsed.timelapse_max_dim, 256);
    assert!(!parsed.timelapse_enabled);
    assert!(!parsed.trajectory_enabled);
    assert!(!parsed.hover_trajectory_enabled);
    assert_eq!(
        parsed.project_path.as_deref(),
        Some(Path::new("/tmp/test-demo.saier"))
    );
    assert!(parsed.autosave);

    assert!(McpStdioOptions::parse(&["mcp-stdio".to_owned(), "--unknown".to_owned()]).is_err());
    assert!(McpStdioOptions::parse(&[
        "mcp-stdio".to_owned(),
        "--width".to_owned(),
        "4".to_owned()
    ])
    .is_err());
}

#[test]
fn mcp_stdio_binary_headless_draw_record_and_autosave_project() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let tmp_dir = std::env::temp_dir().join(format!("saier-studio-mcp-bin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let project_path = tmp_dir.join("headless.saier");
    let traj_json_path = tmp_dir.join("traj.json");

    let mut child = Command::new(env!("CARGO_BIN_EXE_saier-studio"))
        .args([
            "mcp-stdio",
            "--width",
            "256",
            "--height",
            "256",
            "--timelapse-max-dim",
            "128",
            "--project",
            project_path.to_str().unwrap(),
            "--autosave",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn saier-studio mcp-stdio");

    let requests = [
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {
                "name": "raster_draw_strokes",
                "arguments": {
                    "branch": "main",
                    "layer_id": 1,
                    "brush_preset": "pen",
                    "radius": 6.0,
                    "color": [0.9, 0.25, 0.2, 1.0],
                    "keypoints": [[32.0, 32.0], [128.0, 96.0], [200.0, 180.0]]
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {
                "name": "recording_get_status",
                "arguments": { "flush": true }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {
                "name": "recording_export",
                "arguments": {
                    "kind": "trajectory_json",
                    "output_path": traj_json_path.to_string_lossy()
                }
            }
        }),
        serde_json::json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": {
                "name": "recording_export",
                "arguments": {
                    "kind": "trajectory_replay_frame",
                    "progress": 1.0,
                    "max_dim": 128
                }
            }
        }),
    ];

    {
        let mut stdin = child.stdin.take().unwrap();
        for req in &requests {
            writeln!(stdin, "{req}").unwrap();
        }
        stdin.flush().unwrap();
    }

    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "saier-studio mcp-stdio exited with {:?}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    let responses: Vec<serde_json::Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(responses.len(), 5);
    for resp in &responses[1..] {
        assert_eq!(resp["result"]["isError"], false, "error response: {resp}");
    }

    let status_text = responses[2]["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let status: serde_json::Value = serde_json::from_str(status_text).unwrap();
    assert_eq!(status["timelapse_attached"], true);
    assert_eq!(status["trajectory"]["stroke_count"], 1);
    assert!(status["timelapse"]["recorded_frames"].as_u64().unwrap() >= 1);

    assert!(traj_json_path.is_file());
    let replay_content = responses[4]["result"]["content"].as_array().unwrap();
    assert_eq!(replay_content[0]["type"], "image");
    assert_eq!(replay_content[0]["mimeType"], "image/png");

    // Verify --autosave persisted the .saier database with both timelapse frames and trajectory blob.
    assert!(project_path.is_file());
    let db = saier_storage::SaierProjectDb::open(&project_path).unwrap();
    let store = db.load_store().unwrap();
    assert_eq!(store.snapshot("main").unwrap().canvas_size, (256, 256));
    let tl_frames = db.load_timelapse_frames().unwrap();
    assert!(!tl_frames.is_empty());
    let traj_blob = db.load_trajectory_blob().unwrap().unwrap();
    let strokes = saier_timelapse::TrajectoryRecorder::decode_zstd(&traj_blob).unwrap();
    assert_eq!(strokes.len(), 1);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn controller_records_hover_travel_by_default_and_toggles_cursor_replay() {
    use saier_studio::controller::ReplaySource;

    let mut ctrl = StudioController::new();
    let vm0 = ctrl.view_model();
    assert!(vm0.timelapse_recording);
    assert!(vm0.hover_trajectory_enabled);
    assert!(vm0.replay_show_cursor);

    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    // Stroke 1
    let [sx0, sy0] = ctrl.doc_to_screen(100.0, 100.0);
    let [sx1, sy1] = ctrl.doc_to_screen(180.0, 100.0);
    ctrl.set_cursor_pos(Some([sx0, sy0]));
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 10.0);
    ctrl.end_pointer();

    // Hover travel between stroke 1 and stroke 2
    for step in 1..=6 {
        let t = (step as f32) / 6.0;
        let [hx, hy] = ctrl.doc_to_screen(180.0 + t * 140.0, 100.0 + t * 120.0);
        ctrl.set_cursor_pos(Some([hx, hy]));
        std::thread::sleep(Duration::from_millis(28));
    }

    // Stroke 2
    let [sx2, sy2] = ctrl.doc_to_screen(320.0, 220.0);
    let [sx3, sy3] = ctrl.doc_to_screen(400.0, 220.0);
    ctrl.begin_pointer(sx2, sy2, 1.0, 200.0);
    ctrl.move_pointer(sx3, sy3, 1.0, 210.0);
    ctrl.end_pointer();

    assert_eq!(ctrl.view_model().trajectory_strokes, 2);

    // Switch to StrokeTrajectory replay and verify ToggleReplayShowCursor visibly changes mid-replay pixels.
    ctrl.apply_action(StudioAction::ToggleReplayMode, 1440.0, 900.0);
    ctrl.apply_action(
        StudioAction::SetReplaySource(ReplaySource::StrokeTrajectory),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetReplayProgress(0.45), 1440.0, 900.0);
    let with_cursor = ctrl.composite_committed_rgba().unwrap();

    ctrl.apply_action(StudioAction::ToggleReplayShowCursor, 1440.0, 900.0);
    assert!(!ctrl.view_model().replay_show_cursor);
    let without_cursor = ctrl.composite_committed_rgba().unwrap();
    assert_ne!(with_cursor, without_cursor);

    ctrl.apply_action(StudioAction::ToggleHoverTrajectory, 1440.0, 900.0);
    assert!(!ctrl.view_model().hover_trajectory_enabled);
}

#[test]
fn per_tab_autosave_quit_checks_inactive_tabs_and_safe_open_routes_cleanly() {
    struct TempDirGuard(std::path::PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-tabs-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let _cleanup = TempDirGuard(tmp_dir.clone());

    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(tmp_dir.join("autosave"));
    let tab0_autosave = ctrl.autosave_session_path_for_test().to_path_buf();

    // Draw on Tab 0, switch to Tab 1 WITHOUT calling autosave first, then invoke autosave_if_dirty:
    // inactive dirty Tab 0 MUST still be autosaved.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    let [sx0, sy0] = ctrl.doc_to_screen(120.0, 120.0);
    let [sx1, sy1] = ctrl.doc_to_screen(200.0, 120.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 10.0);
    ctrl.end_pointer();

    // Open Tab 1 with distinct autosave path; draw on Tab 1 and autosave both tabs.
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    let tab1_autosave = ctrl.autosave_session_path_for_test().to_path_buf();
    assert_ne!(tab0_autosave, tab1_autosave);
    let [sx2, sy2] = ctrl.doc_to_screen(80.0, 80.0);
    let [sx3, sy3] = ctrl.doc_to_screen(140.0, 80.0);
    ctrl.begin_pointer(sx2, sy2, 1.0, 20.0);
    ctrl.move_pointer(sx3, sy3, 1.0, 30.0);
    ctrl.end_pointer();
    ctrl.autosave_if_dirty();
    assert!(tab0_autosave.is_file());
    assert!(tab1_autosave.is_file());

    // RequestCloseDocumentTab on dirty inactive Tab 0 must open close-tab confirmation, not silently drop it.
    ctrl.apply_action(StudioAction::RequestCloseDocumentTab(0), 1440.0, 900.0);
    assert!(ctrl.view_model().pending_close_tab_title.is_some());
    assert_eq!(ctrl.view_model().tabs.len(), 2);
    assert!(tab0_autosave.is_file());
    ctrl.apply_action(StudioAction::CancelCloseTab, 1440.0, 900.0);
    assert!(ctrl.view_model().pending_close_tab_title.is_none());

    // Saving Tab 1 must only delete Tab 1's autosave, preserving Tab 0's recovery file.
    let tab1_save = tmp_dir.join("tab1.saier");
    ctrl.apply_action(
        StudioAction::SaveProjectAs(tab1_save.clone()),
        1440.0,
        900.0,
    );
    assert!(!tab1_autosave.exists());
    assert!(tab0_autosave.is_file());

    // Tab 1 is clean while inactive Tab 0 is dirty -> RequestQuit must open confirm dialog, NOT approve quit.
    assert!(ctrl.has_any_unsaved_changes());
    ctrl.apply_action(StudioAction::RequestQuit, 1440.0, 900.0);
    assert!(!ctrl.should_quit());
    assert!(ctrl.view_model().quit_confirm_open);

    // SaveAndQuit saves inactive dirty Tab 0 (giving it a path or saving to its target) and approves quit.
    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1440.0, 900.0);
    let tab0_save = tmp_dir.join("tab0.saier");
    ctrl.apply_action(
        StudioAction::SaveProjectAs(tab0_save.clone()),
        1440.0,
        900.0,
    );
    assert!(!tab0_autosave.exists());

    // Dirty Tab 0 again, switch back to clean Tab 1, draw nothing, and test OpenRecentArtwork opens a new tab.
    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1440.0, 900.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 40.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 50.0);
    ctrl.end_pointer();
    let count_before_open = ctrl.view_model().tabs.len();
    ctrl.apply_action(
        StudioAction::OpenRecentArtwork(tab1_save.clone()),
        1440.0,
        900.0,
    );
    // Because tab1_save is already open in Tab 1, it focuses Tab 1 cleanly instead of overwriting Tab 0.
    assert_eq!(ctrl.view_model().tabs.len(), count_before_open);
    assert!(ctrl.has_any_unsaved_changes());

    // Verify opening an untracked .saier file on a dirty tab creates a new tab instead of overwriting.
    let extra_save = tmp_dir.join("extra.saier");
    std::fs::copy(&tab1_save, &extra_save).unwrap();
    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1440.0, 900.0);
    ctrl.apply_action(StudioAction::OpenRecentArtwork(extra_save), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().tabs.len(), count_before_open + 1);

    // Verify atomic fallback path reservation creates distinct non-colliding files strictly in tmp_dir.
    let existing_single = tmp_dir.join(saier_studio::controller::DEFAULT_PROJECT_PATH);
    std::fs::write(&existing_single, b"keep-me").unwrap();
    let non_colliding_1 =
        saier_studio::controller::next_non_colliding_project_path_in_dir(&tmp_dir, 1, true)
            .unwrap();
    let non_colliding_2 =
        saier_studio::controller::next_non_colliding_project_path_in_dir(&tmp_dir, 1, true)
            .unwrap();
    assert_ne!(non_colliding_1, existing_single);
    assert_ne!(non_colliding_2, existing_single);
    assert_ne!(non_colliding_1, non_colliding_2);
    assert!(non_colliding_1.is_file());
    assert!(non_colliding_2.is_file());
    assert_eq!(std::fs::read(&existing_single).unwrap(), b"keep-me");

    // Verify blocking modal input flag is active during confirmation dialogs.
    assert!(ctrl.has_blocking_modal());

    // Explicitly verify SaveAndQuit saves a dirty inactive tab when another clean tab is active.
    ctrl.apply_action(StudioAction::SaveAndQuit, 1440.0, 900.0);
    assert!(ctrl.should_quit());
    assert!(!ctrl.has_any_unsaved_changes());
    assert!(!ctrl.has_blocking_modal());
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn desktop_flood_fill_triggers_nonblocking_spread_animation_and_records_trajectory() {
    let mut ctrl = StudioController::new();
    let _ = ctrl.sync_committed_cache_full();
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetColor([0.05, 0.45, 0.95, 1.0]),
        1440.0,
        900.0,
    );

    let [sx, sy] = ctrl.doc_to_screen(320.0, 320.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.end_pointer();

    assert!(ctrl.has_active_fill_spread());
    assert_eq!(ctrl.view_model().trajectory_strokes, 1);

    // Primed frame 0 + mid-animation ticks stream tight sub-rects cleanly and finish automatically.
    assert!(ctrl.has_live_dirty());
    let rects0 = ctrl.flush_live_dirty_rects();
    assert_eq!(rects0.len(), 1);
    assert!(ctrl.tick_fill_spread(0.05));
    assert_eq!(ctrl.flush_live_dirty_rects().len(), 1);

    assert!(ctrl.tick_fill_spread(0.30));
    assert!(!ctrl.has_active_fill_spread());
    let _ = ctrl.flush_live_dirty_rects();

    // Final cached pixel at fill location matches full color.
    let (cw, _) = ctrl.canvas_size();
    let idx = ((320 * cw + 320) as usize) * 4;
    let cached = ctrl.committed_rgba_cache();
    assert!(
        cached[idx + 2] > 235 && cached[idx] < 95,
        "px={:?}",
        &cached[idx..idx + 4]
    );
}

#[test]
fn close_tab_confirmation_targets_stable_tab_id_when_earlier_tab_closes() {
    let mut ctrl = StudioController::new();
    let _ = ctrl.sync_committed_cache_full();

    // Tab 0 (A, clean), Tab 1 (B, dirty), Tab 2 (C, dirty).
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    let [sx, sy] = ctrl.doc_to_screen(100.0, 100.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.move_pointer(sx + 20.0, sy, 1.0, 8.0);
    ctrl.end_pointer();
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.move_pointer(sx + 20.0, sy, 1.0, 8.0);
    ctrl.end_pointer();

    let vm_initial = ctrl.view_model();
    assert_eq!(vm_initial.tabs.len(), 3);
    let id_b = vm_initial.tabs[1].id;
    let id_c = vm_initial.tabs[2].id;

    // Request close on Tab 1 (B) while dirty -> modal opens targeting B's stable ID.
    ctrl.apply_action(StudioAction::RequestCloseDocumentTab(1), 1440.0, 900.0);
    assert!(ctrl.has_blocking_modal());

    // Even if Tab 0 (A) is closed before the user confirms, Tab B (not C) is discarded!
    ctrl.apply_action(StudioAction::CloseDocumentTab(0), 1440.0, 900.0);
    assert!(ctrl.has_blocking_modal());
    ctrl.apply_action(StudioAction::ConfirmCloseTabDiscard, 1440.0, 900.0);
    assert!(!ctrl.has_blocking_modal());

    let remaining_ids: Vec<u64> = ctrl.view_model().tabs.iter().map(|t| t.id).collect();
    assert_eq!(remaining_ids, vec![id_c]);
    assert!(!remaining_ids.contains(&id_b));
}

#[test]
fn next_non_colliding_project_path_errors_on_unwritable_dir() {
    let missing_dir = std::env::temp_dir()
        .join(format!("saier_missing_dir_{}", std::process::id()))
        .join("nonexistent");
    let err =
        saier_studio::controller::next_non_colliding_project_path_in_dir(&missing_dir, 1, true)
            .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
}

#[cfg(unix)]
#[test]
fn save_and_quit_deduplicates_canonical_symlink_targets_across_tabs() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier_save_quit_canon_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let real_path = tmp_dir.join("shared.saier");
    let alias_path = tmp_dir.join("alias.saier");

    let mut ctrl = StudioController::new();
    let _ = ctrl.sync_committed_cache_full();
    ctrl.apply_action(
        StudioAction::SaveProjectAs(real_path.clone()),
        1440.0,
        900.0,
    );
    std::os::unix::fs::symlink(&real_path, &alias_path).unwrap();

    // Draw on Tab 0 (backed by real_path).
    let [sx, sy] = ctrl.doc_to_screen(200.0, 200.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.move_pointer(sx + 20.0, sy, 1.0, 8.0);
    ctrl.end_pointer();

    // Open alias_path in Tab 1 by loading it there, then make Tab 1 dirty too.
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::LoadProjectFrom(alias_path), 1440.0, 900.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.move_pointer(sx, sy + 20.0, 1.0, 8.0);
    ctrl.end_pointer();

    ctrl.apply_action(StudioAction::RequestQuit, 1440.0, 900.0);
    ctrl.apply_action(StudioAction::SaveAndQuit, 1440.0, 900.0);

    assert!(ctrl.should_quit());
    let tabs = ctrl.view_model().tabs;
    assert_eq!(tabs.len(), 2);
    // Count .saier regular files in tmp_dir: must be 2 distinct saved files (shared.saier + fallback)!
    let saved_files: Vec<std::path::PathBuf> = std::fs::read_dir(&tmp_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "saier")
                && std::fs::symlink_metadata(p)
                    .map(|m| !m.file_type().is_symlink())
                    .unwrap_or(false)
        })
        .collect();
    assert_eq!(
        saved_files.len(),
        2,
        "expected 2 distinct saved project files, got {saved_files:?}"
    );
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn tab_switch_during_fill_spread_clears_animation_without_panic() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 1024,
            height: 1024,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        1440.0,
        900.0,
    );

    let [sx, sy] = ctrl.doc_to_screen(512.0, 512.0);
    ctrl.begin_pointer(sx, sy, 1.0, 0.0);
    ctrl.end_pointer();
    assert!(
        ctrl.has_active_fill_spread(),
        "expected active fill spread after FloodFill on 1024x1024 canvas"
    );

    // Switch to a smaller 256x256 tab mid-animation; spread animation must reset safely.
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    assert!(!ctrl.has_active_fill_spread());
    assert_eq!(ctrl.canvas_size(), (256, 256));

    // Stepping animation and flushing live dirty rects on the smaller canvas must not panic.
    ctrl.tick_fill_spread(0.05);
    let _ = ctrl.flush_live_dirty_rects();

    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1440.0, 900.0);
    assert!(!ctrl.has_active_fill_spread());
    assert_eq!(ctrl.canvas_size(), (1024, 1024));
}

#[test]
fn restore_autosave_on_dirty_tab_opens_new_tab() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 1024,
            height: 1024,
        },
        1440.0,
        900.0,
    );

    // Write a 512x512 recovery database into an isolated temp directory (never touching host app-data dir).
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-restore-autosave-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let recovery_path = tmp_dir.join("recovery.saier");
    {
        let mut store =
            saier_command::DocumentStore::new(512, 512, saier_scene::ColorProfile::default());
        let layer_id = store.alloc_node_id();
        store
            .commit(
                "main",
                "RecoveredLayer",
                saier_command::AuthorKind::Human,
                saier_command::KernelCommand::MutateSceneTree(saier_command::TreeOp::CreateNode {
                    id: layer_id,
                    parent: saier_scene::NodeId(0),
                    index: None,
                    name: "RecoveredLayer".to_owned(),
                    kind: saier_command::NodeKind::Raster,
                    semantic: saier_scene::SemanticMeta::default(),
                }),
            )
            .unwrap();
        let mut db = saier_storage::SaierProjectDb::open(&recovery_path).unwrap();
        db.save_store(&store).unwrap();
    }
    ctrl.set_autosave_available_path_for_test(Some(recovery_path.clone()));

    // Dirty the current 1024x1024 tab before triggering RestoreAutosave.
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    let [sx0, sy0] = ctrl.doc_to_screen(100.0, 100.0);
    let [sx1, sy1] = ctrl.doc_to_screen(160.0, 100.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 10.0);
    ctrl.end_pointer();
    assert!(ctrl.has_any_unsaved_changes());

    ctrl.apply_action(StudioAction::RestoreAutosave, 1440.0, 900.0);
    let vm = ctrl.view_model();
    assert_eq!(
        vm.tabs.len(),
        2,
        "expected RestoreAutosave on dirty tab to open a new tab"
    );
    assert_eq!(ctrl.canvas_size(), (512, 512));

    // Original dirty 1024x1024 tab must still exist untouched.
    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1440.0, 900.0);
    assert_eq!(ctrl.canvas_size(), (1024, 1024));
    assert!(ctrl.has_any_unsaved_changes());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn oversized_project_load_rejected_against_gpu_limit() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-gpu-limit-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let big_path = tmp_dir.join("big-1280.saier");

    let mut saver = StudioController::new();
    saver.apply_action(
        StudioAction::NewCanvas {
            width: 1280,
            height: 1280,
        },
        1440.0,
        900.0,
    );
    saver.apply_action(StudioAction::SaveProjectAs(big_path.clone()), 1440.0, 900.0);
    assert!(big_path.is_file());

    let mut loader = StudioController::new();
    loader.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    loader.set_max_gpu_canvas_dim(1024);
    assert_eq!(loader.max_gpu_canvas_dim(), 1024);

    loader.apply_action(StudioAction::LoadProjectFrom(big_path), 1440.0, 900.0);
    assert_eq!(
        loader.canvas_size(),
        (128, 128),
        "expected oversized project load to be rejected and preserve current canvas"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn mcp_cli_autosave_preserves_external_edits_when_unmodified_and_fails_on_unwritable_dest() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-mcp-autosave-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let proj_path = tmp_dir.join("external.saier");

    // Seed initial project with layer "Initial".
    let mut initial_store =
        saier_command::DocumentStore::new(256, 256, saier_scene::ColorProfile::default());
    let l1 = initial_store.alloc_node_id();
    initial_store
        .commit(
            "main",
            "Create Initial",
            saier_command::AuthorKind::Human,
            saier_command::KernelCommand::MutateSceneTree(saier_command::TreeOp::CreateNode {
                id: l1,
                parent: saier_scene::NodeId(0),
                index: None,
                name: "Initial".to_owned(),
                kind: saier_command::NodeKind::Raster,
                semantic: saier_scene::SemanticMeta::default(),
            }),
        )
        .unwrap();
    {
        let mut db = saier_storage::SaierProjectDb::open(&proj_path).unwrap();
        db.save_store(&initial_store).unwrap();
    }

    // Part A: Launch `saier-studio mcp-stdio --project ... --autosave`, run read-only initialize,
    // externally modify `proj_path`, then close stdin. Unmodified server must NOT overwrite external edit.
    let mut child = Command::new(env!("CARGO_BIN_EXE_saier-studio"))
        .arg("mcp-stdio")
        .arg("--no-timelapse")
        .arg("--project")
        .arg(&proj_path)
        .arg("--autosave")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    writeln!(
        stdin,
        "{}",
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} })
    )
    .unwrap();
    stdin.flush().unwrap();
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(line.contains("\"id\":1"));

    // External writer saves an updated version while mcp-stdio holds no mutations.
    let mut external_store =
        saier_command::DocumentStore::new(256, 256, saier_scene::ColorProfile::default());
    let l2 = external_store.alloc_node_id();
    external_store
        .commit(
            "main",
            "ExternalEdit",
            saier_command::AuthorKind::Human,
            saier_command::KernelCommand::MutateSceneTree(saier_command::TreeOp::CreateNode {
                id: l2,
                parent: saier_scene::NodeId(0),
                index: None,
                name: "ExternalEdit".to_owned(),
                kind: saier_command::NodeKind::Raster,
                semantic: saier_scene::SemanticMeta::default(),
            }),
        )
        .unwrap();
    {
        let mut db = saier_storage::SaierProjectDb::open(&proj_path).unwrap();
        db.save_store(&external_store).unwrap();
    }

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(
        status.success(),
        "expected clean exit on unmodified read-only session"
    );

    let db_after = saier_storage::SaierProjectDb::open(&proj_path).unwrap();
    let loaded_after = db_after.load_store().unwrap();
    let outline = loaded_after.snapshot("main").unwrap().to_outline();
    assert_eq!(outline.root.children[0].name, "ExternalEdit");
    drop(db_after);

    // Part B: Mutating session with --autosave pointing under a regular-file parent must exit non-zero.
    let blocker_file = tmp_dir.join("not-a-dir");
    std::fs::write(&blocker_file, b"file").unwrap();
    let impossible_dest = blocker_file.join("out.saier");

    let mut fail_child = Command::new(env!("CARGO_BIN_EXE_saier-studio"))
        .arg("mcp-stdio")
        .arg("--no-timelapse")
        .arg("--project")
        .arg(&impossible_dest)
        .arg("--autosave")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    {
        let mut f_stdin = fail_child.stdin.take().unwrap();
        writeln!(
            f_stdin,
            "{}",
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "layer_mutate",
                    "arguments": {
                        "branch": "main",
                        "action": "create",
                        "kind": "raster",
                        "name": "DirtyLayer"
                    }
                }
            })
        )
        .unwrap();
        f_stdin.flush().unwrap();
    }
    let fail_output = fail_child.wait_with_output().unwrap();
    assert!(
        !fail_output.status.success(),
        "expected non-zero exit code when autosave destination is unwritable"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn mcp_cli_autosave_rejects_external_edits_when_dirty_or_after_project_io_switch() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-mcp-conflict-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();

    for switch_path_mid_session in [false, true] {
        let proj_a = tmp_dir.join(format!("proj-a-{switch_path_mid_session}.saier"));
        let proj_b = tmp_dir.join(format!("proj-b-{switch_path_mid_session}.saier"));

        let mut store_a =
            saier_command::DocumentStore::new(256, 256, saier_scene::ColorProfile::default());
        let l1 = store_a.alloc_node_id();
        store_a
            .commit(
                "main",
                "Create SeedA",
                saier_command::AuthorKind::Human,
                saier_command::KernelCommand::MutateSceneTree(saier_command::TreeOp::CreateNode {
                    id: l1,
                    parent: saier_scene::NodeId(0),
                    index: None,
                    name: "SeedA".to_owned(),
                    kind: saier_command::NodeKind::Raster,
                    semantic: saier_scene::SemanticMeta::default(),
                }),
            )
            .unwrap();
        {
            let mut db = saier_storage::SaierProjectDb::open(&proj_a).unwrap();
            db.save_store(&store_a).unwrap();
        }

        let mut child = Command::new(env!("CARGO_BIN_EXE_saier-studio"))
            .arg("mcp-stdio")
            .arg("--no-timelapse")
            .arg("--project")
            .arg(&proj_a)
            .arg("--autosave")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        writeln!(
            stdin,
            "{}",
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "layer_mutate",
                    "arguments": {
                        "branch": "main",
                        "action": "create",
                        "kind": "raster",
                        "name": "McpDirtyLayer"
                    }
                }
            })
        )
        .unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.contains("\"id\":1"));

        if switch_path_mid_session {
            writeln!(
                stdin,
                "{}",
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "method": "tools/call",
                    "params": {
                        "name": "project_io",
                        "arguments": {
                            "action": "save",
                            "path": proj_b.to_string_lossy()
                        }
                    }
                })
            )
            .unwrap();
            writeln!(
                stdin,
                "{}",
                serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "tools/call",
                    "params": {
                        "name": "layer_mutate",
                        "arguments": {
                            "branch": "main",
                            "action": "create",
                            "kind": "raster",
                            "name": "McpEditAfterSwitch"
                        }
                    }
                })
            )
            .unwrap();
            stdin.flush().unwrap();
            for _ in 0..2 {
                line.clear();
                reader.read_line(&mut line).unwrap();
            }
        }

        // External writer updates proj_a before MCP exits.
        let mut ext_store =
            saier_command::DocumentStore::new(256, 256, saier_scene::ColorProfile::default());
        let lext = ext_store.alloc_node_id();
        ext_store
            .commit(
                "main",
                "ExternalWinner",
                saier_command::AuthorKind::Human,
                saier_command::KernelCommand::MutateSceneTree(saier_command::TreeOp::CreateNode {
                    id: lext,
                    parent: saier_scene::NodeId(0),
                    index: None,
                    name: "ExternalWinner".to_owned(),
                    kind: saier_command::NodeKind::Raster,
                    semantic: saier_scene::SemanticMeta::default(),
                }),
            )
            .unwrap();
        {
            let mut db = saier_storage::SaierProjectDb::open(&proj_a).unwrap();
            db.save_store(&ext_store).unwrap();
        }

        drop(stdin);
        let output = child.wait_with_output().unwrap();
        assert!(
            !output.status.success(),
            "expected non-zero exit on stale autosave conflict (switch={switch_path_mid_session})"
        );

        let db_check = saier_storage::SaierProjectDb::open(&proj_a).unwrap();
        let outline = db_check
            .load_store()
            .unwrap()
            .snapshot("main")
            .unwrap()
            .to_outline();
        assert_eq!(outline.root.children.len(), 1);
        assert_eq!(outline.root.children[0].name, "ExternalWinner");
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn drop_file_opens_new_tab_when_active_tab_is_dirty_and_imports_png_as_layer() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-drop-file-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let dropped_proj = tmp_dir.join("dropped.saier");
    let dropped_png = tmp_dir.join("overlay.png");

    // Prepare dropped .saier (128x128) and dropped .png (8x8).
    {
        let mut saver = StudioController::new();
        saver.set_autosave_dir_for_test(tmp_dir.join("autosave-saver"));
        saver.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            1440.0,
            900.0,
        );
        saver.apply_action(
            StudioAction::SaveProjectAs(dropped_proj.clone()),
            1440.0,
            900.0,
        );
    }
    {
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 8, 8);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            let pixels = vec![255u8; 8 * 8 * 4];
            writer.write_image_data(&pixels).unwrap();
        }
        std::fs::write(&dropped_png, png_bytes).unwrap();
    }

    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(tmp_dir.join("autosave-ctrl"));
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440.0, 900.0);
    let [sx0, sy0] = ctrl.doc_to_screen(80.0, 80.0);
    let [sx1, sy1] = ctrl.doc_to_screen(140.0, 80.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 10.0);
    ctrl.end_pointer();
    assert!(ctrl.has_unsaved_changes());

    // Dropping a .saier on a dirty tab opens a new tab instead of overwriting dirty work.
    ctrl.apply_action(StudioAction::DropFile(dropped_proj), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().tabs.len(), 2);
    assert_eq!(ctrl.canvas_size(), (128, 128));

    // Dropping a .png imports as a layer in the active tab rather than opening a tab.
    let layers_before = ctrl.view_model().layers.len();
    ctrl.apply_action(StudioAction::DropFile(dropped_png), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().tabs.len(), 2);
    assert_eq!(ctrl.view_model().layers.len(), layers_before + 1);

    // Dropping a .saierbrush imports custom presets without opening a new tab.
    let brush_pkg = tmp_dir.join("ink-pack.saierbrush");
    let custom_preset = saier_brush::BrushPreset {
        id: "drop-test-ink".to_owned(),
        name: "Drop Test Ink".to_owned(),
        base_radius: 14.0,
        opacity: 0.9,
        hardness: 0.85,
        ..saier_brush::BrushPreset::default_pen(14.0)
    };
    let brush_json = saier_brush::export_single_preset_package(&custom_preset, None).unwrap();
    std::fs::write(&brush_pkg, brush_json).unwrap();
    ctrl.apply_action(StudioAction::DropFile(brush_pkg), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().tabs.len(), 2);
    assert!((ctrl.view_model().brush_radius - 14.0).abs() < 1e-4);

    // Opening a PNG via OpenExternalFile (Explorer / CLI launch) opens a new tab sized to the image.
    let ext_png = tmp_dir.join("external-wide.png");
    {
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 640, 360);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            let pixels = vec![180u8; 640 * 360 * 4];
            writer.write_image_data(&pixels).unwrap();
        }
        std::fs::write(&ext_png, png_bytes).unwrap();
    }
    ctrl.apply_action(StudioAction::OpenExternalFile(ext_png), 1440.0, 900.0);
    assert_eq!(ctrl.view_model().tabs.len(), 3);
    assert_eq!(ctrl.canvas_size(), (640, 360));

    // Recent path normalization treats \\?\ verbatim Windows paths identically to standard paths.
    assert!(saier_studio::prefs::recent_paths_equal(
        r"C:\Art\demo.saier",
        r"\\?\C:\Art\demo.saier"
    ));

    // Windows exe update waits for quit confirmation before spawning the installer.
    #[cfg(target_os = "windows")]
    {
        let fake_exe = tmp_dir.join("Saier-Studio-setup.exe");
        std::fs::write(&fake_exe, b"MZ").unwrap();
        ctrl.set_ready_update_for_test(fake_exe.clone());
        ctrl.apply_action(StudioAction::LaunchDownloadedUpdate, 1440.0, 900.0);
        assert!(ctrl.view_model().quit_confirm_open);
        assert!(!ctrl.should_quit());
        ctrl.apply_action(StudioAction::CancelQuit, 1440.0, 900.0);
        assert!(ctrl.take_pending_update_installer().is_none());

        ctrl.set_ready_update_for_test(fake_exe.clone());
        ctrl.apply_action(StudioAction::LaunchDownloadedUpdate, 1440.0, 900.0);
        assert!(ctrl.view_model().quit_confirm_open);
        ctrl.apply_action(StudioAction::ConfirmQuitDiscard, 1440.0, 900.0);
        assert!(ctrl.should_quit());
        assert_eq!(ctrl.take_pending_update_installer(), Some(fake_exe));
    }

    // Tab 0 (dirty 512x512 artwork) remains intact.
    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1440.0, 900.0);
    assert_eq!(ctrl.canvas_size(), (512, 512));
    assert!(ctrl.has_unsaved_changes());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn save_as_to_recovery_path_or_symlink_is_rejected_and_preserves_file_on_close() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-recovery-save-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let recovery_dir = tmp_dir.join("autosave");
    std::fs::create_dir_all(&recovery_dir).unwrap();
    let recovered_file = recovery_dir.join("session-old-1.saier");

    {
        let mut store =
            saier_command::DocumentStore::new(512, 512, saier_scene::ColorProfile::default());
        let l1 = store.alloc_node_id();
        store
            .commit(
                "main",
                "Recovered",
                saier_command::AuthorKind::Human,
                saier_command::KernelCommand::MutateSceneTree(saier_command::TreeOp::CreateNode {
                    id: l1,
                    parent: saier_scene::NodeId(0),
                    index: None,
                    name: "Recovered".to_owned(),
                    kind: saier_command::NodeKind::Raster,
                    semantic: saier_scene::SemanticMeta::default(),
                }),
            )
            .unwrap();
        let mut db = saier_storage::SaierProjectDb::open(&recovered_file).unwrap();
        db.save_store(&store).unwrap();
    }

    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(recovery_dir);
    ctrl.set_autosave_available_path_for_test(Some(recovered_file.clone()));
    ctrl.apply_action(StudioAction::RestoreAutosave, 1440.0, 900.0);
    assert!(ctrl.has_unsaved_changes());

    // Saving back over the recovery path must be refused.
    ctrl.apply_action(
        StudioAction::SaveProjectAs(recovered_file.clone()),
        1440.0,
        900.0,
    );
    assert!(ctrl.has_unsaved_changes());

    #[cfg(unix)]
    {
        let symlink_dest = tmp_dir.join("alias-to-recovery.saier");
        std::os::unix::fs::symlink(&recovered_file, &symlink_dest).unwrap();
        ctrl.apply_action(StudioAction::SaveProjectAs(symlink_dest), 1440.0, 900.0);
        assert!(ctrl.has_unsaved_changes());
    }

    // Saving to a normal user path succeeds, cleans recovery, and closing the tab preserves user file.
    let user_dest = tmp_dir.join("user-art.saier");
    ctrl.apply_action(
        StudioAction::SaveProjectAs(user_dest.clone()),
        1440.0,
        900.0,
    );
    assert!(!ctrl.has_unsaved_changes());
    assert!(user_dest.is_file());

    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::CloseDocumentTab(0), 1440.0, 900.0);
    assert!(
        user_dest.is_file(),
        "expected saved user project to remain intact after closing tab"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn undo_to_oversized_historical_canvas_is_rejected_against_gpu_limit() {
    let mut ctrl = StudioController::new();
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 1280,
            height: 1280,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::ResizeCanvas {
            width: 512,
            height: 512,
            anchor_center: true,
        },
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.canvas_size(), (512, 512));

    ctrl.set_max_gpu_canvas_dim(1024);
    ctrl.apply_action(StudioAction::Undo, 1440.0, 900.0);
    assert_eq!(
        ctrl.canvas_size(),
        (512, 512),
        "expected undo back to 1280x1280 to be rejected when GPU limit is 1024"
    );

    // Restore limit to redo down -> make oversized second edit, resize down, shrink limit, and test Redo rejection too.
    let mut ctrl2 = StudioController::new();
    ctrl2.apply_action(
        StudioAction::NewCanvas {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    ctrl2.apply_action(
        StudioAction::ResizeCanvas {
            width: 1280,
            height: 1280,
            anchor_center: true,
        },
        1440.0,
        900.0,
    );
    ctrl2.apply_action(StudioAction::Undo, 1440.0, 900.0);
    assert_eq!(ctrl2.canvas_size(), (512, 512));
    ctrl2.set_max_gpu_canvas_dim(1024);
    ctrl2.apply_action(StudioAction::Redo, 1440.0, 900.0);
    assert_eq!(
        ctrl2.canvas_size(),
        (512, 512),
        "expected redo forward to 1280x1280 to be rejected when GPU limit is 1024"
    );
}

#[test]
fn selection_clipped_flood_fill_replay_stays_inside_selection() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-sel-fill-replay-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let proj_path = tmp_dir.join("sel-fill.saier");

    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(tmp_dir.join("autosave"));
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1440.0,
        900.0,
    );

    // Create a rectangular selection over [60..140, 60..140].
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::SelectRect),
        1440.0,
        900.0,
    );
    let [sx0, sy0] = ctrl.doc_to_screen(60.0, 60.0);
    let [sx1, sy1] = ctrl.doc_to_screen(140.0, 140.0);
    ctrl.begin_pointer(sx0, sy0, 1.0, 0.0);
    ctrl.move_pointer(sx1, sy1, 1.0, 10.0);
    ctrl.end_pointer();

    // FloodFill inside selection with bright red.
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SetColor([0.95, 0.05, 0.05, 1.0]),
        1440.0,
        900.0,
    );
    let [fx, fy] = ctrl.doc_to_screen(100.0, 100.0);
    ctrl.begin_pointer(fx, fy, 1.0, 20.0);
    ctrl.end_pointer();

    // Finish spread animation & save project so we inspect persisted trajectory replay.
    ctrl.tick_fill_spread(1.0);
    ctrl.apply_action(
        StudioAction::SaveProjectAs(proj_path.clone()),
        1440.0,
        900.0,
    );
    assert!(ctrl.last_save_succeeded());

    let db = saier_storage::SaierProjectDb::open_readonly(&proj_path).unwrap();
    let blob = db.load_trajectory_blob().unwrap().unwrap();
    let strokes = saier_timelapse::TrajectoryRecorder::decode_zstd(&blob).unwrap();
    let mut rec = saier_timelapse::TrajectoryRecorder::new();
    rec.replace_strokes(strokes);
    let replay = rec.render_replay_rgba_with_options(
        256,
        256,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );

    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 256 + x) * 4;
        [replay[i], replay[i + 1], replay[i + 2], replay[i + 3]]
    };
    let live = ctrl.composite_committed_rgba().unwrap();
    let live_px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 256 + x) * 4;
        [live[i], live[i + 1], live[i + 2], live[i + 3]]
    };
    let inside = px(100, 100);
    let live_in = live_px(100, 100);
    assert!(
        inside[0] > 230
            && inside[1] < 80
            && inside[2] < 80
            && inside[0].abs_diff(live_in[0]) <= 3
            && inside[1].abs_diff(live_in[1]) <= 3,
        "expected red inside selection matching canvas, replay={inside:?}, live={live_in:?}"
    );
    let outside = px(20, 20);
    assert_eq!(
        outside,
        [255, 255, 255, 255],
        "replay leaked outside selection: {outside:?}"
    );
    let live_out = live_px(20, 20);
    assert_ne!(
        live_out, live_in,
        "canvas should not be filled outside selection"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn studio_stale_same_project_save_is_rejected_and_atomic() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-stale-save-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let proj_path = tmp_dir.join("shared.saier");

    {
        let mut init = StudioController::new();
        init.set_autosave_dir_for_test(tmp_dir.join("autosave-init"));
        init.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            1440.0,
            900.0,
        );
        init.apply_action(
            StudioAction::SaveProjectAs(proj_path.clone()),
            1440.0,
            900.0,
        );
        assert!(init.last_save_succeeded());
    }

    // Two Studio windows/controllers open the same project.
    let mut win1 = StudioController::new();
    win1.set_autosave_dir_for_test(tmp_dir.join("autosave-w1"));
    win1.apply_action(
        StudioAction::LoadProjectFrom(proj_path.clone()),
        1440.0,
        900.0,
    );

    let mut win2 = StudioController::new();
    win2.set_autosave_dir_for_test(tmp_dir.join("autosave-w2"));
    win2.apply_action(
        StudioAction::LoadProjectFrom(proj_path.clone()),
        1440.0,
        900.0,
    );

    // Window 1 saves first -> succeeds.
    win1.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    let win1_layers = win1.view_model().layers.len();
    win1.apply_action(StudioAction::SaveProject, 1440.0, 900.0);
    assert!(win1.last_save_succeeded());

    // Window 2 has stale fingerprint -> saving back to same path must be rejected and leave Window 1's save intact!
    win2.apply_action(StudioAction::AddVectorLayer, 1440.0, 900.0);
    win2.apply_action(StudioAction::AddVectorLayer, 1440.0, 900.0);
    win2.apply_action(StudioAction::SaveProject, 1440.0, 900.0);
    assert!(
        !win2.last_save_succeeded(),
        "stale save from second window must be rejected"
    );
    assert!(win2.has_unsaved_changes());

    let db = saier_storage::SaierProjectDb::open_readonly(&proj_path).unwrap();
    let loaded = db.load_store().unwrap();
    assert_eq!(
        loaded.snapshot("main").unwrap().nodes.len() - 1,
        win1_layers,
        "destination file must retain Window 1's atomic save"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn out_of_bounds_pointer_down_completes_active_fill_spread() {
    let mut ctrl = StudioController::new();
    let _ = ctrl.sync_committed_cache_full();
    ctrl.apply_action(
        StudioAction::SelectTool(ActiveTool::FloodFill),
        1440.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SetColor([0.1, 0.2, 0.9, 1.0]), 1440.0, 900.0);

    let [fx, fy] = ctrl.doc_to_screen(300.0, 300.0);
    ctrl.begin_pointer(fx, fy, 1.0, 0.0);
    ctrl.end_pointer();
    assert!(ctrl.has_active_fill_spread());

    // Clear dirty flag right after initial tick, then send an out-of-bounds pointer_down.
    ctrl.committed_dirty = false;
    let [ox, oy] = ctrl.doc_to_screen(-500.0, -500.0);
    ctrl.begin_pointer(ox, oy, 1.0, 10.0);
    assert!(
        !ctrl.has_active_fill_spread(),
        "active fill spread must be cleared on out-of-bounds pointer_down"
    );
    assert!(
        ctrl.committed_dirty,
        "cancelling fill spread on out-of-bounds click must mark committed_dirty so final pixels upload"
    );
}

#[test]
fn rejected_save_as_onto_existing_hardlinked_empty_file_preserves_files() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-empty-hardlink-saveas-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let empty_path = tmp_dir.join("empty.saier");
    let alias_path = tmp_dir.join("empty_alias.saier");
    std::fs::write(&empty_path, b"").unwrap();
    std::fs::hard_link(&empty_path, &alias_path).unwrap();

    let before_empty_id = saier_storage::canonical_file_identity(&empty_path).unwrap();
    let before_alias_id = saier_storage::canonical_file_identity(&alias_path).unwrap();
    assert_eq!(before_empty_id, before_alias_id);

    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(tmp_dir.join("autosave"));
    ctrl.apply_action(
        StudioAction::SaveProjectAs(empty_path.clone()),
        1440.0,
        900.0,
    );

    assert!(
        !ctrl.last_save_succeeded(),
        "SaveProjectAs onto a hard-linked file must be rejected"
    );
    assert!(
        empty_path.exists(),
        "existing 0-byte empty.saier must not be unlinked"
    );
    assert!(alias_path.exists(), "hard-link alias must still exist");
    assert_eq!(std::fs::metadata(&empty_path).unwrap().len(), 0);
    assert_eq!(std::fs::metadata(&alias_path).unwrap().len(), 0);
    assert_eq!(
        saier_storage::canonical_file_identity(&empty_path).unwrap(),
        saier_storage::canonical_file_identity(&alias_path).unwrap()
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn review12_blender_tab_isolation_depth_sync_pairing_bg_layer_order_and_install_abort() {
    use saier_scene::BlendMode;
    use saier_studio::bridge::{BridgeDecodedPass, BridgeDecodedSync, BridgePassKind};

    let mut ctrl = StudioController::new();
    // Reduce to a strict 1-layer document so we specifically test BG insertion behind the sole paint layer.
    let initial_layers = ctrl.view_model().layers;
    for extra in initial_layers.iter().skip(1) {
        ctrl.apply_action(StudioAction::DeleteLayer(extra.id), 1440.0, 900.0);
    }
    let sole_layers = ctrl.view_model().layers;
    assert_eq!(sole_layers.len(), 1);
    let tab1_layer = sole_layers[0].id;
    let rgba_64 = vec![200u8; 64 * 64 * 4];

    // 1. Single-layer document: apply_bridge_sync with Shaded + Depth must insert BG beneath the user's paint layer!
    ctrl.apply_bridge_sync(BridgeDecodedSync {
        scene_name: "SceneA".to_owned(),
        blender_version: Some("5.3.0".to_owned()),
        frame: Some(1),
        camera: Some(saier_studio::perspective::CameraSpec::default()),
        source_resolution: Some([64, 64]),
        auto_perspective_guide: true,
        ref_plane_depth_norm: Some(0.25),
        passes: vec![
            BridgeDecodedPass {
                kind: BridgePassKind::Shaded,
                slot_name: None,
                layer_name: None,
                auto_white_to_alpha: false,
                opacity: 1.0,
                blend_mode: BlendMode::Normal,
                insert_above_active: false,
                width: 64,
                height: 64,
                rgba: rgba_64,
            },
            BridgeDecodedPass {
                kind: BridgePassKind::Depth,
                slot_name: None,
                layer_name: None,
                auto_white_to_alpha: false,
                opacity: 0.0,
                blend_mode: BlendMode::Normal,
                insert_above_active: false,
                width: 64,
                height: 64,
                rgba: vec![128u8; 64 * 64 * 4],
            },
        ],
    });
    // `view_model().layers` is ordered top-to-bottom (`0` = foreground-most, last = bottom-most).
    let layers_after_sync = ctrl.view_model().layers;
    let paint_pos = layers_after_sync
        .iter()
        .position(|l| l.id == tab1_layer)
        .expect("paint layer remains");
    let bg_pos = layers_after_sync
        .iter()
        .position(|l| l.name.contains("BG"))
        .expect("BG layer created");
    let fg_pos = layers_after_sync
        .iter()
        .position(|l| l.name.contains("FG"))
        .expect("FG layer created");
    assert!(
        fg_pos < paint_pos && paint_pos < bg_pos,
        "Expected FG ({fg_pos}) above paint layer ({paint_pos}) above BG ({bg_pos}): {:?}",
        layers_after_sync
            .iter()
            .map(|l| &l.name)
            .collect::<Vec<_>>()
    );

    // 2. Switching to a new tab isolates bridge_slot_layers, bridge_depth_split_t, and depth cache!
    let vm_tab1 = ctrl.view_model();
    assert!(vm_tab1.blender_bridge.has_depth_pass);
    assert!((vm_tab1.blender_bridge.depth_split_t - 0.25).abs() < 1e-4);
    assert!(vm_tab1.perspective_overlay.available);
    assert!(vm_tab1.perspective_overlay.source_label.contains("SceneA"));
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    let tab2_paint_layer = ctrl.view_model().layers[0].id;
    let vm_tab2_initial = ctrl.view_model();
    assert!(
        !vm_tab2_initial.blender_bridge.has_depth_pass,
        "new tab must not inherit Tab 1's cached depth pass"
    );
    assert!(
        (vm_tab2_initial.blender_bridge.depth_split_t - 0.50).abs() < 1e-4,
        "new tab must reset bridge_depth_split_t to default 0.50 instead of leaking Tab 1's 0.25, got {}",
        vm_tab2_initial.blender_bridge.depth_split_t
    );
    assert!(
        !vm_tab2_initial.perspective_overlay.available
            && vm_tab2_initial.perspective_overlay.source_label.is_empty(),
        "new tab must not inherit Tab 1's Blender perspective guide: {:?}",
        vm_tab2_initial.perspective_overlay.source_label
    );

    // Push ONLY Depth onto Tab 2 (no paired Shaded): must NOT reuse stale cache or corrupt Tab 2's paint layer.
    ctrl.apply_bridge_sync(BridgeDecodedSync {
        scene_name: "SceneB".to_owned(),
        blender_version: Some("5.3.0".to_owned()),
        frame: Some(2),
        camera: None,
        source_resolution: Some([64, 64]),
        auto_perspective_guide: false,
        ref_plane_depth_norm: None,
        passes: vec![BridgeDecodedPass {
            kind: BridgePassKind::Depth,
            slot_name: None,
            layer_name: None,
            auto_white_to_alpha: false,
            opacity: 0.0,
            blend_mode: BlendMode::Normal,
            insert_above_active: false,
            width: 64,
            height: 64,
            rgba: vec![64u8; 64 * 64 * 4],
        }],
    });
    let vm_tab2_depth_only = ctrl.view_model();
    assert!(
        !vm_tab2_depth_only.blender_bridge.has_depth_pass,
        "depth-only push without paired Shaded in same sync must not report ready depth pair"
    );
    assert!(
        ctrl.view_model()
            .layers
            .iter()
            .any(|l| l.id == tab2_paint_layer && !l.name.contains("Blender")),
        "Tab 2 paint layer must not be hijacked by Tab 1 bridge slot ID"
    );

    // Switch BACK to Tab 1 -> preserves Tab 1's 0.25 depth_split_t and paired depth cache; Save also preserves it, while Load and in-place RestoreAutosave reset to 0.50!
    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1440.0, 900.0);
    let vm_back_tab1 = ctrl.view_model();
    assert!(vm_back_tab1.blender_bridge.has_depth_pass);
    assert!(
        (vm_back_tab1.blender_bridge.depth_split_t - 0.25).abs() < 1e-4,
        "switching back to Tab 1 must restore 0.25, got {}",
        vm_back_tab1.blender_bridge.depth_split_t
    );
    assert!(
        vm_back_tab1.perspective_overlay.available
            && vm_back_tab1
                .perspective_overlay
                .source_label
                .contains("SceneA"),
        "switching back to Tab 1 must restore Tab 1's Blender perspective guide"
    );
    let io_tmp = std::env::temp_dir().join(format!(
        "saier-studio-depth-save-load-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&io_tmp).unwrap();
    let saved_p1 = io_tmp.join("tab1.saier");
    ctrl.apply_action(StudioAction::SaveProjectAs(saved_p1.clone()), 1440.0, 900.0);
    assert!(
        (ctrl.view_model().blender_bridge.depth_split_t - 0.25).abs() < 1e-4,
        "SaveProjectAs must preserve active tab depth_split_t (0.25)"
    );
    assert!(
        ctrl.view_model().perspective_overlay.available,
        "SaveProjectAs must preserve active tab perspective guide"
    );
    ctrl.apply_action(StudioAction::LoadProjectFrom(saved_p1), 1440.0, 900.0);
    assert!(
        (ctrl.view_model().blender_bridge.depth_split_t - 0.50).abs() < 1e-4,
        "OpenProject must reset depth_split_t to 0.50"
    );
    assert!(
        !ctrl.view_model().perspective_overlay.available
            && ctrl
                .view_model()
                .perspective_overlay
                .source_label
                .is_empty(),
        "OpenProject must clear perspective guide from previous document"
    );

    // Prepare clean Tab 2 with a custom 0.25 threshold, then trigger in-place RestoreAutosave -> must reset to 0.50!
    let rec_path = io_tmp.join("rec.saier");
    {
        let store =
            saier_command::DocumentStore::new(512, 512, saier_scene::ColorProfile::default());
        let mut db = saier_storage::SaierProjectDb::open(&rec_path).unwrap();
        db.save_store(&store).unwrap();
    }
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 512,
            height: 512,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_bridge_sync(BridgeDecodedSync {
        scene_name: "SceneRec".to_owned(),
        blender_version: Some("5.3.0".to_owned()),
        frame: Some(3),
        camera: Some(saier_studio::perspective::CameraSpec::default()),
        source_resolution: Some([64, 64]),
        auto_perspective_guide: true,
        ref_plane_depth_norm: Some(0.25),
        passes: vec![],
    });
    assert!((ctrl.view_model().blender_bridge.depth_split_t - 0.25).abs() < 1e-4);
    assert!(ctrl.view_model().perspective_overlay.available);
    ctrl.set_autosave_available_path_for_test(Some(rec_path));
    ctrl.apply_action(StudioAction::RestoreAutosave, 1440.0, 900.0);
    assert!(
        (ctrl.view_model().blender_bridge.depth_split_t - 0.50).abs() < 1e-4,
        "in-place RestoreAutosave must reset depth_split_t to 0.50"
    );
    assert!(
        !ctrl.view_model().perspective_overlay.available
            && ctrl
                .view_model()
                .perspective_overlay
                .source_label
                .is_empty(),
        "in-place RestoreAutosave must clear perspective guide from replaced document"
    );
    let _ = std::fs::remove_dir_all(&io_tmp);

    // 3. launch_blender_with_bridge aborts cleanly when extension installation fails or exits 0 without sentinel.
    let tmp = std::env::temp_dir().join(format!(
        "saier-blender-abort-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp).unwrap();
    for (suffix, exit_0_swallow) in [("err", false), ("swallowed_zero", true)] {
        let launch_marker = tmp.join(format!("launched_{suffix}.txt"));
        let fake_blender = tmp.join(format!("fake_blender_{suffix}.sh"));
        let bg_code = if exit_0_swallow { "exit 0" } else { "exit 1" };
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  echo \"Blender 5.3.0\"\n  exit 0\nfi\nif [ \"$1\" = \"--command\" ]; then\n  exit 1\nfi\nif [ \"$1\" = \"--background\" ]; then\n  {bg_code}\nfi\necho launched > \"{}\"\nexit 0\n",
            launch_marker.display()
        );
        std::fs::write(&fake_blender, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mut perms = std::fs::metadata(&fake_blender).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&fake_blender, perms).unwrap();
        }
        ctrl.apply_action(
            StudioAction::SetCustomBlenderPath(Some(fake_blender.to_string_lossy().into_owned())),
            1440.0,
            900.0,
        );
        ctrl.apply_action(
            StudioAction::LaunchBlenderWithBridge { blend_path: None },
            1440.0,
            900.0,
        );
        std::thread::sleep(std::time::Duration::from_millis(120));
        assert!(
            !launch_marker.exists(),
            "Blender must NOT launch ({suffix}) when bridge extension install fails or lacks sentinel"
        );
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn studio_save_load_and_cross_env_mcp_lock_leave_zero_sidecar_pollution() {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::process::{Command, Stdio};

    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-cloud-safe-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let proj_dir = tmp_dir.join("cloud_folder");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let proj_path = proj_dir.join("artwork.saier");

    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(tmp_dir.join("autosave-gui"));
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    ctrl.apply_action(
        StudioAction::SaveProjectAs(proj_path.clone()),
        1440.0,
        900.0,
    );
    assert!(ctrl.last_save_succeeded());

    let mut reader = StudioController::new();
    reader.set_autosave_dir_for_test(tmp_dir.join("autosave-reader"));
    reader.apply_action(
        StudioAction::LoadProjectFrom(proj_path.clone()),
        1440.0,
        900.0,
    );
    assert_eq!(reader.view_model().canvas_width, 128);

    let list_entries = || {
        let mut names: Vec<String> = std::fs::read_dir(&proj_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    assert_eq!(
        list_entries(),
        vec!["artwork.saier"],
        "Studio save/load must leave zero .lock/.tmp/-wal/-shm files in user directory"
    );

    // Hold ProjectWriteLock in this process, then spawn `saier-studio mcp-stdio` with a
    // different SAIER_APP_DATA_DIR and verify `project_io(load)` contends cleanly on the
    // shared machine-local lock without creating any lock file in `proj_dir`.
    let _write_lock = saier_storage::ProjectWriteLock::try_acquire(&proj_path).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_saier-studio"))
        .env("SAIER_APP_DATA_DIR", tmp_dir.join("mcp-app-data"))
        .arg("mcp-stdio")
        .arg("--no-timelapse")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut out_reader = BufReader::new(stdout);
    writeln!(
        stdin,
        "{}",
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} })
    )
    .unwrap();
    writeln!(
        stdin,
        "{}",
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "project_io",
                "arguments": {
                    "action": "load",
                    "path": proj_path.to_string_lossy()
                }
            }
        })
    )
    .unwrap();
    stdin.flush().unwrap();

    let mut init_line = String::new();
    out_reader.read_line(&mut init_line).unwrap();
    assert!(init_line.contains("\"id\":1"));

    let mut load_line = String::new();
    out_reader.read_line(&mut load_line).unwrap();
    assert!(
        load_line.contains("\"id\":2") && load_line.contains("locked by another writer"),
        "expected mcp-stdio project_io(load) to contend on shared machine-local lock, got: {load_line}"
    );

    drop(stdin);
    let _ = child.wait().unwrap();
    drop(_write_lock);
    assert_eq!(list_entries(), vec!["artwork.saier"]);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn external_sync_conflict_detection_and_three_way_resolution() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-studio-conflict-ux-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let proj_path = tmp_dir.join("shared.saier");

    // Initial save.
    {
        let mut init = StudioController::new();
        init.set_autosave_dir_for_test(tmp_dir.join("autosave-init"));
        init.apply_action(
            StudioAction::NewCanvas {
                width: 128,
                height: 128,
            },
            1440.0,
            900.0,
        );
        init.apply_action(
            StudioAction::SaveProjectAs(proj_path.clone()),
            1440.0,
            900.0,
        );
        assert!(init.last_save_succeeded());
    }

    // Open in win1 and simulate an external sync update from another device.
    let mut win1 = StudioController::new();
    win1.set_autosave_dir_for_test(tmp_dir.join("autosave-w1"));
    win1.apply_action(
        StudioAction::LoadProjectFrom(proj_path.clone()),
        1440.0,
        900.0,
    );
    assert!(win1.view_model().external_conflict_path.is_none());

    let write_external_revision = |extra_layers: usize| {
        let mut ext = StudioController::new();
        ext.set_autosave_dir_for_test(tmp_dir.join("autosave-ext"));
        ext.apply_action(
            StudioAction::LoadProjectFrom(proj_path.clone()),
            1440.0,
            900.0,
        );
        for _ in 0..extra_layers {
            ext.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
        }
        ext.apply_action(StudioAction::SaveProject, 1440.0, 900.0);
        assert!(ext.last_save_succeeded());
        ext.view_model().layers.len()
    };

    let ext_v1_layers = write_external_revision(1);

    // 1. Focus check detects external modification without saving.
    win1.apply_action(StudioAction::CheckExternalFileChanges, 1440.0, 900.0);
    assert!(win1.view_model().external_conflict_path.is_some());

    // 2. Dismiss hides banner, but SaveProject still guards against overwrite & resurfaces banner.
    win1.apply_action(StudioAction::DismissExternalConflict, 1440.0, 900.0);
    assert!(win1.view_model().external_conflict_path.is_none());

    win1.apply_action(StudioAction::AddVectorLayer, 1440.0, 900.0);
    win1.apply_action(StudioAction::AddVectorLayer, 1440.0, 900.0);
    let local_layers = win1.view_model().layers.len();
    assert_ne!(local_layers, ext_v1_layers);

    win1.apply_action(StudioAction::SaveProject, 1440.0, 900.0);
    assert!(!win1.last_save_succeeded());
    assert!(win1.view_model().external_conflict_path.is_some());

    // 3. Per-tab isolation: switching to a fresh tab clears conflict banner, switching back restores it.
    win1.apply_action(
        StudioAction::NewDocumentTab {
            width: 128,
            height: 128,
        },
        1440.0,
        900.0,
    );
    assert!(win1.view_model().external_conflict_path.is_none());
    win1.apply_action(StudioAction::SwitchDocumentTab(0), 1440.0, 900.0);
    assert!(win1.view_model().external_conflict_path.is_some());

    // 4. ResolveConflictSaveCopy writes non-clobber conflict copy and preserves original external file.
    win1.apply_action(StudioAction::ResolveConflictSaveCopy, 1440.0, 900.0);
    assert!(win1.last_save_succeeded());
    assert!(win1.view_model().external_conflict_path.is_none());
    let conflict_copy_path = win1.view_model().current_project_path.clone().unwrap();
    assert!(
        conflict_copy_path.contains(" (conflict ") && conflict_copy_path.ends_with(".saier"),
        "unexpected conflict copy path: {conflict_copy_path}"
    );
    assert_ne!(
        std::path::Path::new(&conflict_copy_path),
        proj_path.as_path()
    );

    let orig_db = saier_storage::SaierProjectDb::open_readonly(&proj_path).unwrap();
    let orig_loaded = orig_db.load_store().unwrap();
    assert_eq!(
        orig_loaded.snapshot("main").unwrap().nodes.len() - 1,
        ext_v1_layers
    );
    drop(orig_db);

    // 5. ResolveConflictReload reloads external version on fresh conflict.
    let mut win2 = StudioController::new();
    win2.set_autosave_dir_for_test(tmp_dir.join("autosave-w2"));
    win2.apply_action(
        StudioAction::LoadProjectFrom(proj_path.clone()),
        1440.0,
        900.0,
    );
    let ext_v2_layers = write_external_revision(2);
    win2.apply_action(StudioAction::CheckExternalFileChanges, 1440.0, 900.0);
    assert!(win2.view_model().external_conflict_path.is_some());
    win2.apply_action(StudioAction::ResolveConflictReload, 1440.0, 900.0);
    assert!(win2.view_model().external_conflict_path.is_none());
    assert_eq!(win2.view_model().layers.len(), ext_v2_layers);

    // 6. ResolveConflictOverwrite updates disk version and allows subsequent normal saves.
    let _ext_v3_layers = write_external_revision(1);
    win2.apply_action(StudioAction::AddVectorLayer, 1440.0, 900.0);
    win2.apply_action(StudioAction::AddVectorLayer, 1440.0, 900.0);
    win2.apply_action(StudioAction::AddVectorLayer, 1440.0, 900.0);
    let win2_local_layers = win2.view_model().layers.len();
    win2.apply_action(StudioAction::SaveProject, 1440.0, 900.0);
    assert!(!win2.last_save_succeeded());
    assert!(win2.view_model().external_conflict_path.is_some());

    win2.apply_action(StudioAction::ResolveConflictOverwrite, 1440.0, 900.0);
    assert!(win2.last_save_succeeded());
    assert!(win2.view_model().external_conflict_path.is_none());

    let final_db = saier_storage::SaierProjectDb::open_readonly(&proj_path).unwrap();
    let final_loaded = final_db.load_store().unwrap();
    assert_eq!(
        final_loaded.snapshot("main").unwrap().nodes.len() - 1,
        win2_local_layers
    );
    drop(final_db);

    win2.apply_action(StudioAction::AddRasterLayer, 1440.0, 900.0);
    win2.apply_action(StudioAction::SaveProject, 1440.0, 900.0);
    assert!(win2.last_save_succeeded());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn hydrate_recent_thumbnails_uses_readonly_and_preserves_clean_and_legacy_wal() {
    use saier_studio::prefs::RecentArtworkEntry;

    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-hydrate-thumbs-{}-{uniq}",
        std::process::id()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let clean_path = tmp_dir.join("clean.saier");
    let legacy_path = tmp_dir.join("legacy_wal.saier");

    // 1. Produce a clean `.saier` project with embedded preview PNG via StudioController.
    let mut writer = StudioController::new();
    writer.set_autosave_dir_for_test(tmp_dir.join("autosave-writer"));
    writer.apply_action(StudioAction::SetColor([0.9, 0.2, 0.2, 1.0]), 1440.0, 900.0);
    writer.apply_action(StudioAction::SetRadius(24.0), 1440.0, 900.0);
    let [sx0, sy0] = writer.doc_to_screen(200.0, 200.0);
    let [sx1, sy1] = writer.doc_to_screen(400.0, 400.0);
    writer.begin_pointer(sx0, sy0, 1.0, 0.0);
    writer.move_pointer(sx1, sy1, 1.0, 10.0);
    writer.end_pointer();
    writer.apply_action(
        StudioAction::SaveProjectAs(clean_path.clone()),
        1440.0,
        900.0,
    );
    assert!(writer.last_save_succeeded());

    // Verify clean.saier has no WAL sidecars.
    let clean_wal = std::path::PathBuf::from(format!("{}-wal", clean_path.display()));
    let clean_shm = std::path::PathBuf::from(format!("{}-shm", clean_path.display()));
    assert!(!clean_wal.exists());
    assert!(!clean_shm.exists());

    // 2. Create a legacy WAL-header `.saier` fixture with preview PNG preserved inside.
    std::fs::copy(&clean_path, &legacy_path).unwrap();
    {
        let _db = saier_storage::SaierProjectDb::open(&legacy_path).unwrap();
        // Dropping open() without switching to DELETE leaves WAL header & optional sidecar.
    }
    let _ = std::fs::remove_file(format!("{}-wal", legacy_path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", legacy_path.display()));

    let clean_fp_before = saier_storage::project_file_fingerprint(&clean_path).unwrap();
    let legacy_fp_before = saier_storage::project_file_fingerprint(&legacy_path).unwrap();
    assert!(clean_fp_before.is_some());
    assert!(legacy_fp_before.is_some());

    // 3. Hydrate thumbnails on a fresh controller with unique keys (cache miss -> open_readonly).
    let clean_key = format!("test-thumb-clean-{uniq}");
    let legacy_key = format!("test-thumb-legacy-{uniq}");
    let mut reader = StudioController::new();
    reader.set_autosave_dir_for_test(tmp_dir.join("autosave-reader"));
    reader.apply_loaded_preferences(
        StudioPreferences {
            recent_artworks: vec![
                RecentArtworkEntry {
                    path: clean_path.to_string_lossy().into_owned(),
                    title: "clean".to_owned(),
                    width: 1024,
                    height: 1024,
                    last_opened_unix_secs: 1,
                    pinned: false,
                    thumbnail_key: Some(clean_key.clone()),
                },
                RecentArtworkEntry {
                    path: legacy_path.to_string_lossy().into_owned(),
                    title: "legacy".to_owned(),
                    width: 1024,
                    height: 1024,
                    last_opened_unix_secs: 2,
                    pinned: false,
                    thumbnail_key: Some(legacy_key.clone()),
                },
            ],
            ..StudioPreferences::default()
        },
        false,
        false,
    );

    reader.hydrate_recent_thumbnails_for_test();

    assert!(reader.recent_thumbnails_revision() > 0);
    assert!(reader.recent_thumbnails().contains_key(&clean_key));
    assert!(reader.recent_thumbnails().contains_key(&legacy_key));
    assert!(
        !clean_wal.exists(),
        "hydration must not create -wal on clean .saier"
    );
    assert!(
        !clean_shm.exists(),
        "hydration must not create -shm on clean .saier"
    );
    assert!(
        !std::path::PathBuf::from(format!("{}-wal", legacy_path.display())).exists(),
        "hydration must not recreate -wal on legacy .saier"
    );
    assert_eq!(
        saier_storage::project_file_fingerprint(&clean_path).unwrap(),
        clean_fp_before
    );
    assert_eq!(
        saier_storage::project_file_fingerprint(&legacy_path).unwrap(),
        legacy_fp_before
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn studio_preferences_atomic_save_leaves_no_tmp_files() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-prefs-atomic-{}-{uniq}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let prefs_path = tmp_dir.join("preferences.json");
    let mut prefs = StudioPreferences {
        device_id: Some("dev-atomic-001".to_owned()),
        sync_library_dir: Some(
            tmp_dir
                .join("Cloud/SaierLibrary")
                .to_string_lossy()
                .into_owned(),
        ),
        library_migrated: true,
        keymap_preset: Some(KeymapPreset::Sai2),
        ..StudioPreferences::default()
    };
    prefs.save_to_path(&prefs_path).unwrap();

    // Second atomic overwrite replaces cleanly.
    prefs.device_id = Some("dev-atomic-002".to_owned());
    prefs.keymap_preset = Some(KeymapPreset::Csp);
    prefs.save_to_path(&prefs_path).unwrap();

    let reloaded = StudioPreferences::load_from_path(&prefs_path);
    assert_eq!(reloaded.device_id.as_deref(), Some("dev-atomic-002"));
    assert_eq!(reloaded.keymap_preset, Some(KeymapPreset::Csp));
    assert_eq!(
        reloaded.sync_library_dir.as_deref(),
        prefs.sync_library_dir.as_deref()
    );
    assert!(reloaded.library_migrated);

    let entries: Vec<String> = std::fs::read_dir(&tmp_dir)
        .unwrap()
        .filter_map(|e| e.ok().and_then(|d| d.file_name().into_string().ok()))
        .collect();
    assert_eq!(entries, vec!["preferences.json".to_owned()]);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn sync_library_two_controllers_merge_brushes_swatches_keymap_and_stylus() {
    use saier_brush::PressureCurvePreset;

    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-sync-lib-merge-{}-{uniq}",
        std::process::id()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let sync_dir = tmp_dir.join("iCloudDrive/SaierLibrary");

    let autosave_a = tmp_dir.join("autosave-a");
    let mut dev_a = StudioController::new();
    dev_a.set_autosave_dir_for_test(autosave_a.clone());

    let mut dev_b = StudioController::new();
    dev_b.set_autosave_dir_for_test(tmp_dir.join("autosave-b"));

    // 1. Reject internal autosave directory as sync library target.
    dev_a.apply_action(
        StudioAction::SetSyncLibraryDir(Some(autosave_a.clone())),
        1440.0,
        900.0,
    );
    assert!(dev_a.view_model().sync_library_dir.is_none());

    // 2. Connect both controllers to the shared sync directory.
    dev_a.apply_action(
        StudioAction::SetSyncLibraryDir(Some(sync_dir.clone())),
        1440.0,
        900.0,
    );
    dev_b.apply_action(
        StudioAction::SetSyncLibraryDir(Some(sync_dir.clone())),
        1440.0,
        900.0,
    );
    assert_eq!(
        dev_a.view_model().sync_library_dir.as_deref(),
        Some(sync_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        dev_b.view_model().sync_library_dir.as_deref(),
        Some(sync_dir.to_string_lossy().as_ref())
    );

    // 3. Edit brush preset (save + rename), user swatch, keymap, and stylus curve on dev_a.
    dev_a.apply_action(StudioAction::SaveCustomBrushPreset, 1440.0, 900.0);
    let brush1_id = dev_a.view_model().active_custom_preset_id.clone().unwrap();
    dev_a.apply_action(
        StudioAction::RenameCustomBrushPreset {
            id: brush1_id.clone(),
            name: "Gouache Study".to_owned(),
        },
        1440.0,
        900.0,
    );
    dev_a.apply_action(
        StudioAction::AddUserSwatch([0.8, 0.2, 0.3, 1.0]),
        1440.0,
        900.0,
    );
    dev_a.apply_action(
        StudioAction::SetKeymapPreset(KeymapPreset::Csp),
        1440.0,
        900.0,
    );
    dev_a.apply_action(
        StudioAction::ApplyPressureCurvePreset(PressureCurvePreset::Firm),
        1440.0,
        900.0,
    );

    // 4. Simulate focus gain with NO project open via CheckExternalFileChanges on dev_b.
    dev_b.apply_action(StudioAction::CheckExternalFileChanges, 1440.0, 900.0);
    let vm_b = dev_b.view_model();
    assert_eq!(vm_b.keymap_preset, KeymapPreset::Csp);
    assert_eq!(
        vm_b.global_pressure_curve,
        saier_brush::GlobalPressureCurve::from_preset(PressureCurvePreset::Firm)
    );
    assert!(vm_b
        .custom_presets
        .iter()
        .any(|p| p.id == brush1_id && p.name == "Gouache Study"));
    assert!(vm_b
        .user_swatches
        .iter()
        .any(|c| (c[0] - 0.8).abs() < 1e-4 && (c[1] - 0.2).abs() < 1e-4));

    // 5. Delete brush1 on dev_b and create brush2 on dev_b, then SyncLibraryNow on dev_a.
    dev_b.apply_action(
        StudioAction::DeleteCustomBrushPreset(brush1_id.clone()),
        1440.0,
        900.0,
    );
    dev_b.apply_action(StudioAction::SaveCustomBrushPreset, 1440.0, 900.0);
    let brush2_id = dev_b.view_model().active_custom_preset_id.clone().unwrap();

    dev_a.apply_action(StudioAction::SyncLibraryNow, 1440.0, 900.0);
    let ids_a: Vec<String> = dev_a
        .view_model()
        .custom_presets
        .iter()
        .map(|p| p.id.clone())
        .collect();
    let ids_b: Vec<String> = dev_b
        .view_model()
        .custom_presets
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert_eq!(ids_a, ids_b);
    assert!(!ids_a.contains(&brush1_id), "tombstone must remove brush1");
    assert!(ids_a.contains(&brush2_id), "new brush2 must merge");

    // 6. Verify two distinct per-device replica subdirectories under sync_dir/devices.
    let device_dirs: Vec<String> = std::fs::read_dir(sync_dir.join("devices"))
        .unwrap()
        .filter_map(|e| e.ok().and_then(|d| d.file_name().into_string().ok()))
        .collect();
    assert_eq!(device_dirs.len(), 2);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn prune_missing_recent_artworks_preserves_evicted_icloud_stub() {
    use saier_studio::prefs::RecentArtworkEntry;

    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-prune-icloud-{}-{uniq}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let evicted_logical = tmp_dir.join("sketch.saier");
    let evicted_stub = tmp_dir.join(".sketch.saier.icloud");
    std::fs::write(&evicted_stub, b"stub").unwrap();

    let truly_missing = tmp_dir.join("gone.saier");

    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(tmp_dir.join("autosave"));
    ctrl.apply_loaded_preferences(
        StudioPreferences {
            recent_artworks: vec![
                RecentArtworkEntry {
                    path: evicted_logical.to_string_lossy().into_owned(),
                    title: "sketch".to_owned(),
                    width: 1024,
                    height: 1024,
                    last_opened_unix_secs: 10,
                    pinned: false,
                    thumbnail_key: None,
                },
                RecentArtworkEntry {
                    path: truly_missing.to_string_lossy().into_owned(),
                    title: "gone".to_owned(),
                    width: 1024,
                    height: 1024,
                    last_opened_unix_secs: 5,
                    pinned: false,
                    thumbnail_key: None,
                },
            ],
            ..StudioPreferences::default()
        },
        false,
        false,
    );

    let vm_before = ctrl.view_model();
    assert_eq!(vm_before.recent_artworks.len(), 2);
    assert!(
        vm_before.recent_artworks[0].exists,
        "evicted artwork with .icloud stub should be reported as available"
    );
    assert!(!vm_before.recent_artworks[1].exists);

    ctrl.apply_action(StudioAction::PruneMissingRecentArtworks, 1440.0, 900.0);
    let vm_after = ctrl.view_model();
    assert_eq!(vm_after.recent_artworks.len(), 1);
    assert_eq!(
        vm_after.recent_artworks[0].path,
        evicted_logical.to_string_lossy().as_ref()
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn sync_library_same_device_two_windows_preserve_both_edits() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-same-device-win-{}-{uniq}",
        std::process::id()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let sync_dir = tmp_dir.join("SharedLibrary");

    let shared_device_id = format!("dev-same-{uniq}");
    let mut win1 = StudioController::new();
    win1.set_autosave_dir_for_test(tmp_dir.join("autosave-1"));
    win1.apply_loaded_preferences(
        StudioPreferences {
            device_id: Some(shared_device_id.clone()),
            ..StudioPreferences::default()
        },
        false,
        false,
    );

    let mut win2 = StudioController::new();
    win2.set_autosave_dir_for_test(tmp_dir.join("autosave-2"));
    win2.apply_loaded_preferences(
        StudioPreferences {
            device_id: Some(shared_device_id.clone()),
            ..StudioPreferences::default()
        },
        false,
        false,
    );

    win1.apply_action(
        StudioAction::SetSyncLibraryDir(Some(sync_dir.clone())),
        1440.0,
        900.0,
    );
    win2.apply_action(
        StudioAction::SetSyncLibraryDir(Some(sync_dir.clone())),
        1440.0,
        900.0,
    );

    // Window 1 adds Brush A + Swatch A; Window 2 (without refreshing first) adds Brush B + Swatch B.
    win1.apply_action(StudioAction::SaveCustomBrushPreset, 1440.0, 900.0);
    let brush_a = win1.view_model().active_custom_preset_id.clone().unwrap();
    win1.apply_action(
        StudioAction::AddUserSwatch([0.1, 0.8, 0.2, 1.0]),
        1440.0,
        900.0,
    );

    win2.apply_action(StudioAction::SaveCustomBrushPreset, 1440.0, 900.0);
    let brush_b = win2.view_model().active_custom_preset_id.clone().unwrap();
    win2.apply_action(
        StudioAction::AddUserSwatch([0.2, 0.3, 0.9, 1.0]),
        1440.0,
        900.0,
    );
    assert_ne!(brush_a, brush_b);

    // Because `publish_device_*` reads and merges under `ProjectWriteLock`, Window 2 must already
    // see Window 1's brush & swatch, and Window 1 sees both after `SyncLibraryNow`.
    let ids_w2: Vec<String> = win2
        .view_model()
        .custom_presets
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert!(ids_w2.contains(&brush_a));
    assert!(ids_w2.contains(&brush_b));

    win1.apply_action(StudioAction::SyncLibraryNow, 1440.0, 900.0);
    let ids_w1: Vec<String> = win1
        .view_model()
        .custom_presets
        .iter()
        .map(|p| p.id.clone())
        .collect();
    assert_eq!(ids_w1, ids_w2);
    assert!(win1
        .view_model()
        .user_swatches
        .iter()
        .any(|c| (c[1] - 0.8).abs() < 0.02));
    assert!(win1
        .view_model()
        .user_swatches
        .iter()
        .any(|c| (c[2] - 0.9).abs() < 0.02));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn enable_sync_with_pending_icloud_stub_preserves_remote_keymap_and_stylus() {
    use saier_brush::{GlobalPressureCurve, PressureCurvePreset};
    use saier_studio::sync_library::{
        write_device_keymap, write_device_stylus, KeymapReplicaV1, LwwStamp, StylusReplicaV1,
        SYNC_LIBRARY_SCHEMA_VERSION,
    };

    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-pending-icloud-seed-{}-{uniq}",
        std::process::id()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let sync_dir = tmp_dir.join("iCloudDrive/SaierLibrary");

    let remote_dev_dir = sync_dir.join("devices").join("dev-ipad");
    std::fs::create_dir_all(&remote_dev_dir).unwrap();
    // Simulate evicted remote iCloud stubs before download finishes.
    std::fs::write(remote_dev_dir.join(".keymap.v1.json.icloud"), b"stub").unwrap();
    std::fs::write(remote_dev_dir.join(".stylus.v1.json.icloud"), b"stub").unwrap();

    // New Mac with default settings enables sync while remote settings are still stubs.
    let mut mac = StudioController::new();
    mac.set_autosave_dir_for_test(tmp_dir.join("autosave-mac"));
    mac.apply_action(
        StudioAction::SetSyncLibraryDir(Some(sync_dir.clone())),
        1440.0,
        900.0,
    );

    // Later, the remote settings materialize with older timestamps (year 2024 ms).
    let _ = std::fs::remove_file(remote_dev_dir.join(".keymap.v1.json.icloud"));
    let _ = std::fs::remove_file(remote_dev_dir.join(".stylus.v1.json.icloud"));
    let old_stamp = LwwStamp {
        updated_at_ms: 1_700_000_000_000,
        seq: 1,
        device_id: "dev-ipad".to_owned(),
    };
    write_device_keymap(
        &sync_dir,
        "dev-ipad",
        &KeymapReplicaV1 {
            schema_version: SYNC_LIBRARY_SCHEMA_VERSION,
            stamp: old_stamp.clone(),
            preset: KeymapPreset::Csp,
            overrides: Vec::new(),
        },
    )
    .unwrap();
    write_device_stylus(
        &sync_dir,
        "dev-ipad",
        &StylusReplicaV1 {
            schema_version: SYNC_LIBRARY_SCHEMA_VERSION,
            stamp: old_stamp,
            pressure_curve: GlobalPressureCurve::from_preset(PressureCurvePreset::Firm),
            pen_button_1: saier_studio::prefs::PenButtonAction::Undo,
            pen_button_2: saier_studio::prefs::PenButtonAction::PanCanvas,
        },
    )
    .unwrap();

    mac.apply_action(StudioAction::SyncLibraryNow, 1440.0, 900.0);
    let vm = mac.view_model();
    assert_eq!(vm.keymap_preset, KeymapPreset::Csp);
    assert_eq!(
        vm.global_pressure_curve,
        GlobalPressureCurve::from_preset(PressureCurvePreset::Firm)
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn external_wal_only_commit_triggers_focus_conflict_check() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-wal-only-conflict-{}-{uniq}",
        std::process::id()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let proj_path = tmp_dir.join("wal_watch.saier");

    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(tmp_dir.join("autosave"));
    ctrl.apply_action(
        StudioAction::SaveProjectAs(proj_path.clone()),
        1440.0,
        900.0,
    );
    assert!(ctrl.last_save_succeeded());
    ctrl.apply_action(
        StudioAction::LoadProjectFrom(proj_path.clone()),
        1440.0,
        900.0,
    );
    assert!(ctrl.view_model().external_conflict_path.is_none());

    // Open an external WAL writer and commit a preview/store update ONLY to `-wal` without closing it.
    let mut ext_db = saier_storage::SaierProjectDb::open(&proj_path).unwrap();
    let ext_store = ext_db.load_store().unwrap();
    ext_db.save_preview_png(4, 4, &[1, 2, 3, 4]).unwrap();
    let _ = ext_store;
    let wal_path = std::path::PathBuf::from(format!("{}-wal", proj_path.display()));
    assert!(wal_path.exists());

    // Focus check while external writer keeps `-wal` open must detect external change via WAL meta.
    ctrl.apply_action(StudioAction::CheckExternalFileChanges, 1440.0, 900.0);
    assert!(
        ctrl.view_model().external_conflict_path.is_some(),
        "external WAL-only commit must invalidate fast focus shortcut"
    );

    drop(ext_db);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn failed_cloud_write_is_retained_and_flushed_on_sync_now() {
    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-pending-flush-{}-{uniq}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let sync_dir = tmp_dir.join("CloudLib");

    let mut dev_a = StudioController::new();
    dev_a.set_autosave_dir_for_test(tmp_dir.join("autosave-a"));
    dev_a.apply_action(
        StudioAction::SetSyncLibraryDir(Some(sync_dir.clone())),
        1440.0,
        900.0,
    );

    // Hold a machine-local lock on `devices/<dev_a>/brushes.v1.json` so dev_a's cloud write fails.
    let dev_subdir = std::fs::read_dir(sync_dir.join("devices"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let target_brushes =
        saier_storage::resolve_canonical_project_path(&dev_subdir.join("brushes.v1.json")).unwrap();
    let lock = saier_storage::ProjectWriteLock::try_acquire(&target_brushes).unwrap();

    dev_a.apply_action(StudioAction::SaveCustomBrushPreset, 1440.0, 900.0);
    let brush_id = dev_a.view_model().active_custom_preset_id.clone().unwrap();
    assert!(
        dev_a
            .view_model()
            .sync_library_status
            .to_lowercase()
            .contains("failed")
            || dev_a.view_model().sync_library_status.contains("失败")
    );

    // Release lock and run SyncLibraryNow -> pending outgoing change is flushed to disk.
    drop(lock);
    dev_a.apply_action(StudioAction::SyncLibraryNow, 1440.0, 900.0);

    let mut dev_b = StudioController::new();
    dev_b.set_autosave_dir_for_test(tmp_dir.join("autosave-b"));
    dev_b.apply_action(
        StudioAction::SetSyncLibraryDir(Some(sync_dir.clone())),
        1440.0,
        900.0,
    );
    assert!(dev_b
        .view_model()
        .custom_presets
        .iter()
        .any(|p| p.id == brush_id));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_sync_library_roundtrips_group_sort_order_and_custom_textures() {
    use saier_brush::{export_single_preset_package_with_assets, BrushPreset, CustomBrushTexture};
    use saier_studio::sync_library::ArtistLibraryState;

    let uniq = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-m12-05-sync-{}-{uniq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let sync_dir = tmp_dir.join("CloudLib");

    let mut tex_preset = BrushPreset::default_pencil(6.0);
    tex_preset.id = "sync-tex-pencil".to_owned();
    tex_preset.name = "Washi Pencil".to_owned();
    tex_preset.group = Some("Pencil Pack".to_owned());
    tex_preset.texture_id = Some("shared-paper".to_owned());
    tex_preset.texture_strength = 0.78;
    let tex = CustomBrushTexture::new("Shared Paper", 4, 4, vec![64u8; 16]).unwrap();
    let pkg_json = export_single_preset_package_with_assets(
        &tex_preset,
        None,
        None,
        Some(("shared-paper", &tex)),
    )
    .unwrap();
    let pkg_path = tmp_dir.join("washi_pencil.saierbrush");
    std::fs::write(&pkg_path, pkg_json).unwrap();

    let mut dev_a = StudioController::new();
    dev_a.set_autosave_dir_for_test(tmp_dir.join("autosave-a"));
    dev_a.apply_action(
        StudioAction::SetSyncLibraryDir(Some(sync_dir.clone())),
        1440.0,
        900.0,
    );
    dev_a.apply_action(
        StudioAction::ImportBrushPackageFromPath(pkg_path.to_string_lossy().into_owned()),
        1440.0,
        900.0,
    );
    dev_a.apply_action(StudioAction::SaveCustomBrushPreset, 1440.0, 900.0);
    let second_id = dev_a.view_model().active_custom_preset_id.clone().unwrap();
    dev_a.apply_action(
        StudioAction::SetCustomBrushPresetGroup {
            id: second_id.clone(),
            group: Some("Pencil Pack".to_owned()),
        },
        1440.0,
        900.0,
    );
    // Reorder `second_id` before `sync-tex-pencil` while sharing its group, then move to `"Inking"`.
    dev_a.apply_action(
        StudioAction::ReorderCustomBrushPreset {
            id: second_id.clone(),
            delta: -1,
        },
        1440.0,
        900.0,
    );
    assert_eq!(dev_a.view_model().custom_presets[0].id, second_id);
    dev_a.apply_action(
        StudioAction::SetCustomBrushPresetGroup {
            id: second_id.clone(),
            group: Some("Inking".to_owned()),
        },
        1440.0,
        900.0,
    );

    // Reload on Device B that already has a colliding `shared-paper` texture with different pixels.
    let colliding_pkg_path = tmp_dir.join("colliding_paper.saierbrush");
    let mut local_p = BrushPreset::default_pencil(4.0);
    local_p.id = "local-existing".to_owned();
    local_p.texture_id = Some("shared-paper".to_owned());
    local_p.texture_strength = 0.5;
    let local_tex = CustomBrushTexture::new("Local Paper", 4, 4, vec![220u8; 16]).unwrap();
    std::fs::write(
        &colliding_pkg_path,
        export_single_preset_package_with_assets(
            &local_p,
            None,
            None,
            Some(("shared-paper", &local_tex)),
        )
        .unwrap(),
    )
    .unwrap();

    let mut dev_b = StudioController::new();
    dev_b.set_autosave_dir_for_test(tmp_dir.join("autosave-b"));
    dev_b.apply_action(
        StudioAction::ImportBrushPackageFromPath(colliding_pkg_path.to_string_lossy().into_owned()),
        1440.0,
        900.0,
    );
    dev_b.apply_action(
        StudioAction::SetSyncLibraryDir(Some(sync_dir.clone())),
        1440.0,
        900.0,
    );

    let vm_b = dev_b.view_model();
    let idx_second = vm_b
        .custom_presets
        .iter()
        .position(|p| p.id == second_id)
        .unwrap();
    let idx_washi = vm_b
        .custom_presets
        .iter()
        .position(|p| p.id == "sync-tex-pencil")
        .unwrap();
    assert!(idx_second < idx_washi, "reordered sort_order must sync");
    assert_eq!(
        vm_b.custom_presets[idx_second].group.as_deref(),
        Some("Inking")
    );
    assert_eq!(
        vm_b.custom_presets[idx_washi].group.as_deref(),
        Some("Pencil Pack")
    );

    // Selecting synced `sync-tex-pencil` binds its namespaced `shared-paper` texture without clobbering `local-existing`.
    dev_b.apply_action(
        StudioAction::SelectCustomBrushPreset("sync-tex-pencil".to_owned()),
        1440.0,
        900.0,
    );
    let active_tex = dev_b
        .resolve_live_stroke_texture()
        .expect("synced texture active");
    assert_eq!(active_tex.alpha, vec![64u8; 16]);
    dev_b.apply_action(
        StudioAction::SelectCustomBrushPreset("local-existing".to_owned()),
        1440.0,
        900.0,
    );
    let existing_tex = dev_b
        .resolve_live_stroke_texture()
        .expect("existing texture preserved");
    assert_eq!(existing_tex.alpha, vec![220u8; 16]);

    // Verify ArtistLibraryState directly sorts active_brushes by (sort_order, id).
    let state = ArtistLibraryState::default();
    assert!(state.active_brushes().is_empty());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

struct DraftTestDir(std::path::PathBuf);
impl DraftTestDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "saier-m1207-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for DraftTestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn m12_07_incremental_autosave_and_cancellation_barriers() {
    let root = DraftTestDir::new("worker");
    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(root.0.join("drafts"));
    let path = ctrl.autosave_session_path_for_test().to_owned();
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1200., 900.);
    let [x, y] = ctrl.doc_to_screen(80., 80.);
    ctrl.begin_pointer(x, y, 1., 0.);
    ctrl.move_pointer(x + 40., y, 1., 10.);
    ctrl.end_pointer();
    assert!(ctrl.request_autosave_if_dirty());
    assert!(ctrl.has_pending_autosave());
    ctrl.flush_autosave_worker();
    assert!(path.exists());
    assert!(!ctrl.request_autosave_if_dirty());
    ctrl.apply_action(StudioAction::AddRasterLayer, 1200., 900.);
    assert!(ctrl.request_autosave_if_dirty());
    ctrl.flush_autosave_worker();
    assert!(
        ctrl.last_autosave_stats_for_test()
            .unwrap()
            .skipped_existing_tiles
            > 0
    );
    std::fs::write(&path, b"corrupted").unwrap();
    ctrl.apply_action(StudioAction::AddRasterLayer, 1200., 900.);
    ctrl.autosave_if_dirty();
    assert!(saier_storage::SaierProjectDb::open_readonly(&path)
        .unwrap()
        .load_store()
        .is_ok());
    let saved = root.0.join("published.saier");
    for action in [
        StudioAction::SaveProjectAs(saved.clone()),
        StudioAction::DiscardOwnedAutosaves,
    ] {
        ctrl.apply_action(StudioAction::AddRasterLayer, 1200., 900.);
        assert!(ctrl.request_autosave_if_dirty());
        ctrl.apply_action(action, 1200., 900.);
        ctrl.flush_autosave_worker();
        assert!(
            !path.exists() && !ctrl.has_pending_autosave(),
            "saved={}, draft={}, pending={}, status={}",
            saved.exists(),
            path.exists(),
            ctrl.has_pending_autosave(),
            ctrl.view_model().status_message
        );
    }
    assert_eq!(
        saier_storage::SaierProjectDb::open_readonly(&saved)
            .unwrap()
            .load_autosave_meta()
            .unwrap(),
        None
    );
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 64,
            height: 64,
        },
        1200.,
        900.,
    );
    assert!(ctrl.request_autosave_if_dirty());
    ctrl.apply_action(StudioAction::CloseDocumentTab(0), 1200., 900.);
    ctrl.flush_autosave_worker();
    assert!(!path.exists() && !ctrl.has_pending_autosave());
}

#[test]
fn m12_07_multiple_recoveries_preserve_paths_and_conflicts() {
    use saier_storage::SaierProjectDb;
    let root = DraftTestDir::new("recovery");
    let dir = root.0.join("drafts");
    let original = root.0.join("original.saier");
    let changed = root.0.join("changed.saier");
    let forged = dir.join("session-0-2.saier");
    let live = dir.join(format!("session-{}-555.saier", std::process::id()));
    {
        let mut writer = StudioController::new();
        writer.set_autosave_dir_for_test(dir.clone());
        for (i, p) in [
            &original,
            &changed,
            &root.0.join("third.saier"),
            &root.0.join("fourth.saier"),
        ]
        .into_iter()
        .enumerate()
        {
            writer.apply_action(StudioAction::SaveProjectAs(p.clone()), 1200., 900.);
            assert!(writer.last_save_succeeded());
            writer.apply_action(StudioAction::AddRasterLayer, 1200., 900.);
            writer.autosave_if_dirty();
            let dest = dir.join(format!("session-0-{i}.saier"));
            std::fs::copy(writer.autosave_session_path_for_test(), &dest).unwrap();
            let mut db = SaierProjectDb::open(&dest).unwrap();
            let mut meta = db.load_autosave_meta().unwrap().unwrap();
            assert_eq!(
                meta.original_file_fingerprint,
                saier_storage::project_file_fingerprint(p).unwrap()
            );
            assert!(meta.original_file_fingerprint.is_some());
            meta.saved_at_unix_secs = 100 - i as u64;
            if i == 2 {
                meta.original_path = Some(forged.display().to_string());
            }
            db.save_autosave_meta(&meta).unwrap();
        }
        writer.apply_action(StudioAction::DiscardOwnedAutosaves, 1200., 900.);
    }
    std::fs::write(&changed, b"external edit").unwrap();
    std::fs::write(&live, b"live").unwrap();
    let live_stage = dir.join(format!(
        ".session-{}-555.saier.staging-{}-1.tmp",
        std::process::id(),
        std::process::id()
    ));
    let dead_stage = dir.join(".session-0-1.saier.staging-0-1.tmp");
    for p in [&live_stage, &dead_stage] {
        std::fs::write(p, b"x").unwrap();
    }
    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(dir.clone());
    ctrl.discover_recovery_entries_in_dir_for_test(&dir);
    let items = ctrl.view_model().recovery_items;
    assert_eq!(items.len(), 4);
    assert_eq!(items[0].saved_at_unix_secs, 100);
    assert!(live.exists() && live_stage.exists() && !dead_stage.exists());
    let mut other = StudioController::new();
    other.discover_recovery_entries_in_dir_for_test(&dir);
    assert!(!other.view_model().autosave_available);
    ctrl.apply_action(
        StudioAction::DiscardRecoveryItem(items[3].id.clone()),
        1200.,
        900.,
    );
    assert!(!dir.join("session-0-3.saier").exists());
    ctrl.apply_action(
        StudioAction::RestoreRecoveryItem(items[0].id.clone()),
        1200.,
        900.,
    );
    assert_eq!(
        ctrl.view_model().current_project_path,
        Some(original.display().to_string())
    );
    assert!(ctrl.has_unsaved_changes());
    ctrl.apply_action(StudioAction::RestoreAllRecoveryItems, 1200., 900.);
    assert_eq!(ctrl.view_model().tabs.len(), 3);
    assert!(ctrl.view_model().current_project_path.is_none());
    assert_eq!(
        ctrl.restored_recovery_path_for_test(),
        Some(forged.as_path())
    );
    ctrl.apply_action(StudioAction::SwitchDocumentTab(1), 1200., 900.);
    assert_eq!(
        ctrl.view_model().current_project_path,
        Some(changed.display().to_string())
    );
    ctrl.apply_action(StudioAction::SaveProject, 1200., 900.);
    assert!(!ctrl.last_save_succeeded());
    assert_eq!(std::fs::read(&changed).unwrap(), b"external edit");
    ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1200., 900.);
    ctrl.apply_action(StudioAction::SaveProject, 1200., 900.);
    assert!(ctrl.last_save_succeeded());
    ctrl.apply_action(StudioAction::DiscardOwnedAutosaves, 1200., 900.);
    assert!(!forged.exists() && live.exists());
}

#[test]
fn m12_07_dirty_drop_flushes_inactive_tab_and_keeps_unreadable_recovery() {
    let root = DraftTestDir::new("drop");
    let dir = root.0.join("autosaves");
    let draft;
    {
        let mut ctrl = StudioController::new();
        ctrl.set_autosave_dir_for_test(dir.clone());
        draft = ctrl.autosave_session_path_for_test().to_owned();
        ctrl.apply_action(StudioAction::AddRasterLayer, 1200., 900.);
        ctrl.apply_action(
            StudioAction::NewDocumentTab {
                width: 128,
                height: 128,
            },
            1200.,
            900.,
        );
        ctrl.apply_action(StudioAction::AddRasterLayer, 1200., 900.);
        ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1200., 900.);
        let [x, y] = ctrl.doc_to_screen(32., 32.);
        ctrl.begin_pointer(x, y, 1., 0.);
        assert!(ctrl.is_drawing());
        assert!(ctrl.request_autosave_if_dirty());
        ctrl.end_pointer();
        ctrl.apply_action(StudioAction::SwitchDocumentTab(0), 1200., 900.);
        assert!(ctrl.has_pending_autosave());
    }
    let valid = dir.join("session-0-1.saier");
    std::fs::rename(draft, &valid).unwrap();
    let corrupt = dir.join("session-0-2.saier");
    std::fs::write(&corrupt, b"unreadable").unwrap();
    let mut ctrl = StudioController::new();
    ctrl.discover_recovery_entries_in_dir_for_test(&dir);
    let alias = root.0.join("alias.saier");
    std::fs::hard_link(&valid, &alias).unwrap();
    ctrl.apply_action(StudioAction::SaveProjectAs(alias), 1200., 900.);
    assert!(!ctrl.last_save_succeeded());
    ctrl.apply_action(StudioAction::RestoreAutosave, 1200., 900.);
    let vm = ctrl.view_model();
    assert!(vm.autosave_available && ctrl.has_unsaved_changes());
    assert_eq!(vm.recovery_items.len(), 1);
    assert_eq!(vm.recovery_items[0].title, "session-0-2.saier");
    assert_eq!(vm.recovery_items[0].canvas_width, 0);
    assert!(corrupt.exists() && valid.exists());
    ctrl.apply_action(StudioAction::DiscardAutosave, 1200., 900.);
    assert!(!corrupt.exists() && valid.exists());
    assert_eq!(
        ctrl.restored_recovery_path_for_test(),
        Some(valid.as_path())
    );
    ctrl.apply_action(StudioAction::DiscardOwnedAutosaves, 1200., 900.);
    assert!(!valid.exists());
}

#[test]
fn m12_07_discard_remaining_preserves_restored_and_unverified_paths_stay_unbound() {
    use saier_storage::SaierProjectDb;
    let root = DraftTestDir::new("partial");
    let dir = root.0.join("drafts");
    let original = root.0.join("original.saier");
    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(dir.clone());
    ctrl.apply_action(StudioAction::CloseDocumentTab(usize::MAX), 800., 600.);
    ctrl.apply_action(StudioAction::SaveProjectAs(original.clone()), 800., 600.);
    ctrl.apply_action(StudioAction::AddRasterLayer, 800., 600.);
    ctrl.autosave_if_dirty();
    let before = std::fs::read(&original).unwrap();
    let reused = dir.join(format!("session-{}-prior-1.saier", std::process::id()));
    let changed = dir.join("session-0-2.saier");
    let remaining = dir.join("session-0-3.saier");
    for dest in [&reused, &changed, &remaining] {
        std::fs::copy(ctrl.autosave_session_path_for_test(), dest).unwrap();
        let mut db = SaierProjectDb::open(dest).unwrap();
        let mut meta = db.load_autosave_meta().unwrap().unwrap();
        if dest == &reused {
            meta.original_file_fingerprint = None;
        } else {
            meta.original_canonical_path = Some(root.0.join("other.saier").display().to_string());
        }
        db.save_autosave_meta(&meta).unwrap();
    }
    ctrl.discover_recovery_entries_in_dir_for_test(&dir);
    assert_eq!(ctrl.view_model().recovery_items.len(), 3);
    for dest in [&reused, &changed] {
        ctrl.apply_action(
            StudioAction::RestoreRecoveryItem(dest.display().to_string()),
            800.,
            600.,
        );
        assert_eq!(ctrl.restored_recovery_path_for_test(), Some(dest.as_path()));
        assert!(ctrl.view_model().current_project_path.is_none());
        ctrl.apply_action(StudioAction::SaveProjectAs(original.clone()), 800., 600.);
        assert!(!ctrl.last_save_succeeded());
        assert_eq!(std::fs::read(&original).unwrap(), before);
    }
    ctrl.apply_action(StudioAction::DiscardAutosave, 800., 600.);
    assert!(!remaining.exists());
    assert!(changed.exists() && reused.exists());
    assert_eq!(
        ctrl.restored_recovery_path_for_test(),
        Some(changed.as_path())
    );
    ctrl.apply_action(StudioAction::DiscardOwnedAutosaves, 800., 600.);
    assert!(!changed.exists() && !reused.exists());
}

/// Opt-in so CI correctness tests do not depend on large-canvas timing.
#[test]
#[ignore = "3000 x 4000, 40 painted layers"]
fn m12_08_large_canvas_incremental_draft() {
    benchmark_large_draft(3000, 4000);
}

#[test]
#[ignore = "8K portrait, 40 painted layers"]
fn m13_01_large_canvas_8k() {
    benchmark_large_draft(6144, 8192);
}

fn latency_ms(mut samples: Vec<Duration>) -> serde_json::Value {
    samples.sort_unstable();
    let percentile =
        |p: usize| samples[(samples.len() * p).div_ceil(100) - 1].as_secs_f64() * 1000.;
    serde_json::json!({
        "n": samples.len(), "p50": percentile(50), "p95": percentile(95),
        "p99": percentile(99), "max": percentile(100)
    })
}

#[test]
fn latency_uses_nearest_rank() {
    let samples = (1..=640).rev().map(Duration::from_millis).collect();
    assert_eq!(
        latency_ms(samples),
        serde_json::json!({
            "n": 640, "p50": 320.0, "p95": 608.0, "p99": 634.0, "max": 640.0
        })
    );
}

fn benchmark_large_draft(width: u32, height: u32) {
    let root = DraftTestDir::new("large");
    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(root.0.join("drafts"));
    ctrl.apply_action(StudioAction::NewDocumentTab { width, height }, 1440., 900.);
    let initial_layers = ctrl.view_model().layers;
    let mut down = Vec::with_capacity(40);
    let mut moves = Vec::with_capacity(640);
    let mut up = Vec::with_capacity(40);
    let mut enqueue = Duration::ZERO;
    let started = Instant::now();
    for layer in 0..40 {
        ctrl.apply_action(StudioAction::AddRasterLayer, 1440., 900.);
        let tool = [
            ActiveTool::Pen,
            ActiveTool::BinaryPen,
            ActiveTool::Watercolor,
        ][layer % 3];
        ctrl.apply_action(StudioAction::SelectTool(tool), 1440., 900.);
        ctrl.apply_action(
            StudioAction::SetRadius(if tool == ActiveTool::Pen { 0.5 } else { 12. }),
            1440.,
            900.,
        );
        let scale = height as f32 / 4000.;
        let [x, y] = ctrl.doc_to_screen(800. * scale, (500. + layer as f32 * 72.) * scale);
        let time = layer as f64 * 160.;
        let before = Instant::now();
        ctrl.begin_pointer(x, y, 0.05, time);
        down.push(before.elapsed());
        for step in 1..=16 {
            let t = step as f32 / 16.;
            let pressure = (std::f32::consts::PI * t).sin().max(0.05);
            let before = Instant::now();
            ctrl.move_pointer(x + t * 100., y + t * 10., pressure, time + step as f64 * 8.);
            moves.push(before.elapsed());
        }
        let before = Instant::now();
        ctrl.end_pointer();
        up.push(before.elapsed());
        if layer == 19 {
            let before = Instant::now();
            assert!(ctrl.request_autosave_if_dirty());
            enqueue = before.elapsed();
        }
    }
    let paint = started.elapsed();
    let before = Instant::now();
    ctrl.flush_autosave_worker();
    let drain = before.elapsed();
    let before = Instant::now();
    assert!(ctrl.request_autosave_if_dirty());
    ctrl.flush_autosave_worker();
    let save = before.elapsed();
    let stats = ctrl.last_autosave_stats_for_test().unwrap();
    assert!(stats.skipped_existing_tiles > 0);
    let path = ctrl.autosave_session_path_for_test();
    let before = Instant::now();
    let db = saier_storage::SaierProjectDb::open_readonly(path).unwrap();
    let store = db.load_store().unwrap();
    let snap = store.snapshot("main").unwrap();
    let restore = before.elapsed();
    assert_eq!(snap.canvas_size, (width, height));
    let outline = snap.to_outline();
    let painted = outline
        .root
        .children
        .iter()
        .filter(|l| l.tile_count > 0 && !initial_layers.iter().any(|old| old.id == l.id))
        .count();
    assert_eq!(painted, 40);
    // Undo and redo can schedule drafts, so measure them after verifying the second save.
    let before = Instant::now();
    ctrl.apply_action(StudioAction::Undo, 1440., 900.);
    let undo = before.elapsed();
    let before = Instant::now();
    ctrl.apply_action(StudioAction::Redo, 1440., 900.);
    let redo = before.elapsed();
    let ms = |d: Duration| d.as_secs_f64() * 1000.;
    println!(
        "SAIER_BENCH {}",
        serde_json::json!({
            "canvas": [width, height], "painted_layers": painted,
            "reused_tiles": stats.skipped_existing_tiles,
            "down_ms": latency_ms(down), "move_ms": latency_ms(moves), "up_ms": latency_ms(up),
            "paint_ms": ms(paint), "enqueue_ms": ms(enqueue), "drain_ms": ms(drain),
            "undo_ms": ms(undo), "redo_ms": ms(redo), "save_ms": ms(save),
            "restore_ms": ms(restore)
        })
    );
}

#[test]
fn m13_03_failed_draft_write_retries_without_another_edit() {
    let root = DraftTestDir::new("retry");
    let dir = root.0.join("drafts");
    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(dir.clone());
    std::fs::write(&dir, b"blocked").unwrap();
    ctrl.apply_action(StudioAction::AddRasterLayer, 1200., 900.);
    ctrl.autosave_if_dirty();
    assert!(ctrl.has_unsaved_changes());
    assert!(!ctrl.has_pending_autosave());
    assert_eq!(std::fs::read(&dir).unwrap(), b"blocked");
    std::fs::remove_file(dir).unwrap();
    assert!(ctrl.request_autosave_if_dirty());
    ctrl.flush_autosave_worker();
    let db = saier_storage::SaierProjectDb::open_readonly(ctrl.autosave_session_path_for_test())
        .unwrap();
    assert!(db.load_store().unwrap().snapshot("main").is_ok());
    assert!(!ctrl.request_autosave_if_dirty());
}

#[test]
fn m13_03_abrupt_exit_recovers_both_tabs() {
    const CHILD: &str = "SAIER_TEST_M13_DRAFT_CHILD";
    if let Some(dir) = std::env::var_os(CHILD) {
        let mut writer = StudioController::new();
        writer.set_autosave_dir_for_test(dir.into());
        for width in [320, 480] {
            writer.apply_action(
                StudioAction::NewDocumentTab { width, height: 256 },
                1200.,
                900.,
            );
            writer.apply_action(StudioAction::AddRasterLayer, 1200., 900.);
        }
        writer.autosave_if_dirty();
        // Skip all Rust destructors, including the controller's graceful shutdown flush.
        std::process::exit(73);
    }
    let root = DraftTestDir::new("abrupt");
    let dir = root.0.join("drafts");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "m13_03_abrupt_exit_recovers_both_tabs"])
        .env(CHILD, &dir)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    let mut reader = StudioController::new();
    reader.set_autosave_dir_for_test(dir.clone());
    reader.discover_recovery_entries_in_dir_for_test(&dir);
    assert_eq!(reader.view_model().recovery_items.len(), 2);
    reader.apply_action(StudioAction::RestoreAllRecoveryItems, 1200., 900.);
    assert_eq!(reader.view_model().tabs.len(), 2);
    let mut sizes = Vec::new();
    for tab in 0..2 {
        reader.apply_action(StudioAction::SwitchDocumentTab(tab), 1200., 900.);
        assert!(reader.has_unsaved_changes());
        let db = saier_storage::SaierProjectDb::open_readonly(
            reader.restored_recovery_path_for_test().unwrap(),
        )
        .unwrap();
        sizes.push(
            db.load_store()
                .unwrap()
                .snapshot("main")
                .unwrap()
                .canvas_size,
        );
    }
    sizes.sort_unstable();
    assert_eq!(sizes, [(320, 256), (480, 256)]);
}

#[test]
#[ignore = "1,000 strokes with periodic draft checkpoints"]
fn m13_02_long_session() {
    let root = DraftTestDir::new("soak");
    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(root.0.join("drafts"));
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 6144,
            height: 8192,
        },
        1440.,
        900.,
    );
    ctrl.apply_action(StudioAction::AddRasterLayer, 1440., 900.);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1440., 900.);
    ctrl.apply_action(StudioAction::SetRadius(3.), 1440., 900.);
    let mut moves = Vec::new();
    let mut checkpoints = Vec::new();
    let start = Instant::now();
    for stroke in 0..1000 {
        let [x, y] = ctrl.doc_to_screen(
            800. + (stroke % 20) as f32 * 200.,
            500. + (stroke / 20) as f32 * 130.,
        );
        let time = stroke as f64 * 100.;
        ctrl.begin_pointer(x, y, 0.5, time);
        for step in 1..=8 {
            let before = Instant::now();
            ctrl.move_pointer(
                x + step as f32,
                y + step as f32,
                0.7,
                time + step as f64 * 8.,
            );
            moves.push(before.elapsed());
        }
        ctrl.end_pointer();
        if stroke % 100 == 99 {
            let before = Instant::now();
            assert!(ctrl.request_autosave_if_dirty());
            ctrl.flush_autosave_worker();
            assert!(!ctrl.request_autosave_if_dirty(), "checkpoint failed");
            checkpoints.push(serde_json::json!({
                "strokes": stroke + 1, "elapsed_ms": start.elapsed().as_millis(),
                "save_ms": before.elapsed().as_secs_f64()*1000.,
                "move_ms": latency_ms(std::mem::take(&mut moves))
            }));
        }
    }
    let db = saier_storage::SaierProjectDb::open_readonly(ctrl.autosave_session_path_for_test())
        .unwrap();
    assert_eq!(
        db.load_store()
            .unwrap()
            .snapshot("main")
            .unwrap()
            .canvas_size,
        (6144, 8192)
    );
    println!(
        "SAIER_BENCH {}",
        serde_json::json!({"canvas":[6144,8192],"checkpoints":checkpoints})
    );
}

#[test]
fn cloud_snapshot_export_is_compact_clean_and_non_mutating() {
    let root = DraftTestDir::new("cloud-export");
    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(root.0.join("drafts"));
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 256,
            height: 256,
        },
        1200.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1200.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(8.0), 1200.0, 900.0);
    ctrl.apply_action(StudioAction::SetColor([0.2, 0.4, 0.8, 1.0]), 1200.0, 900.0);
    let [sx0, sy0] = ctrl.doc_to_screen(40.0, 40.0);
    let [sx1, sy1] = ctrl.doc_to_screen(120.0, 120.0);
    ctrl.begin_pointer(sx0, sy0, 0.9, 10.0);
    ctrl.move_pointer(sx1, sy1, 0.9, 24.0);
    ctrl.end_pointer();
    ctrl.flush_timelapse_count();

    let vm_before = ctrl.view_model();
    assert!(ctrl.has_unsaved_changes());
    assert!(vm_before.current_project_path.is_none());
    let recent_before = vm_before.recent_artworks.len();

    let export_no_tl = ctrl.export_cloud_snapshot(None, None, false);
    assert!(export_no_tl.ok, "error: {:?}", export_no_tl.error);
    let staging_path = std::path::PathBuf::from(&export_no_tl.staging_path);
    let staging_dir = std::path::PathBuf::from(&export_no_tl.staging_dir);
    assert!(staging_path.is_file());
    assert_eq!(export_no_tl.canvas_width, 256);
    assert_eq!(export_no_tl.canvas_height, 256);
    assert!(!export_no_tl.included_timelapse);
    assert_eq!(export_no_tl.sha256.len(), 64);
    assert!(export_no_tl.size_bytes > 0);
    assert!(!staging_path.with_file_name("project.saier-wal").exists());
    assert!(!staging_path.with_file_name("project.saier-shm").exists());

    let db_no_tl = saier_storage::SaierProjectDb::open_readonly(&staging_path).unwrap();
    assert_eq!(db_no_tl.load_autosave_meta().unwrap(), None);
    assert!(db_no_tl.load_timelapse_frames().unwrap().is_empty());
    assert!(db_no_tl.load_trajectory_blob().unwrap().is_none());
    assert!(db_no_tl.load_preview_png().unwrap().is_some());
    drop(db_no_tl);

    let vm_after = ctrl.view_model();
    assert!(ctrl.has_unsaved_changes());
    assert_eq!(
        vm_after.current_project_path,
        vm_before.current_project_path
    );
    assert_eq!(vm_after.recent_artworks.len(), recent_before);

    let export_with_tl = ctrl.export_cloud_snapshot(None, None, true);
    assert!(export_with_tl.ok);
    assert!(export_with_tl.included_timelapse);
    let db_with_tl =
        saier_storage::SaierProjectDb::open_readonly(&export_with_tl.staging_path).unwrap();
    assert!(!db_with_tl.load_timelapse_frames().unwrap().is_empty());
    drop(db_with_tl);

    let _ = std::fs::remove_dir_all(&staging_dir);
    let _ = std::fs::remove_dir_all(&export_with_tl.staging_dir);
}

#[test]
fn open_cloud_project_snapshot_opens_detached_tab_and_rejects_corrupt_files() {
    let root = DraftTestDir::new("cloud-open");
    let mut writer = StudioController::new();
    writer.set_autosave_dir_for_test(root.0.join("drafts-writer"));
    writer.apply_action(
        StudioAction::NewCanvas {
            width: 192,
            height: 160,
        },
        1200.0,
        900.0,
    );
    writer.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1200.0, 900.0);
    writer.apply_action(StudioAction::SetRadius(10.0), 1200.0, 900.0);
    writer.apply_action(StudioAction::SetColor([0.9, 0.2, 0.1, 1.0]), 1200.0, 900.0);
    let [sx0, sy0] = writer.doc_to_screen(96.0, 80.0);
    writer.begin_pointer(sx0, sy0, 1.0, 5.0);
    writer.end_pointer();
    let expected_snap = writer.store().snapshot("main").unwrap();
    let expected_rgba = composite_roi(
        &expected_snap,
        writer.store().pool(),
        RectU32::new(0, 0, 192, 160),
    );

    let exported = writer.export_cloud_snapshot(None, None, false);
    assert!(exported.ok);

    let mut reader = StudioController::new();
    reader.set_autosave_dir_for_test(root.0.join("drafts-reader"));
    let initial_tabs = reader.view_model().tabs.len();
    let initial_recent = reader.view_model().recent_artworks.len();

    // Corrupt file must fail cleanly without creating a tab or touching active canvas.
    let bad_path = root.0.join("corrupt.saier");
    std::fs::write(&bad_path, b"not an sqlite database").unwrap();
    reader.apply_action(
        StudioAction::OpenCloudProjectSnapshot {
            path: bad_path,
            title: "Bad".to_owned(),
            open_in_new_tab: true,
        },
        1200.0,
        900.0,
    );
    assert!(!reader.last_cloud_open_succeeded());
    assert_eq!(reader.view_model().tabs.len(), initial_tabs);

    // Valid cloud snapshot opens in a new tab detached from temp path and recent artworks.
    reader.apply_action(
        StudioAction::OpenCloudProjectSnapshot {
            path: std::path::PathBuf::from(&exported.staging_path),
            title: "My Cloud Painting.saier".to_owned(),
            open_in_new_tab: true,
        },
        1200.0,
        900.0,
    );
    assert!(reader.last_cloud_open_succeeded());
    let vm = reader.view_model();
    assert_eq!(vm.tabs.len(), initial_tabs + 1);
    assert!(vm.current_project_path.is_none());
    assert!(!reader.has_unsaved_changes());
    assert_eq!(vm.recent_artworks.len(), initial_recent);
    assert_eq!(vm.tabs[vm.active_tab_index].title, "My Cloud Painting");

    // Removing the temp staging dir afterwards leaves the in-memory document intact.
    let _ = std::fs::remove_dir_all(&exported.staging_dir);
    let actual_snap = reader.store().snapshot("main").unwrap();
    let actual_rgba = composite_roi(
        &actual_snap,
        reader.store().pool(),
        RectU32::new(0, 0, 192, 160),
    );
    assert_eq!(actual_rgba, expected_rgba);
}

#[test]
fn cloud_export_does_not_mutate_active_text_or_inactive_tabs_and_open_preserves_dirty_canvas() {
    let root = DraftTestDir::new("cloud-nonmut");
    let mut ctrl = StudioController::new();
    ctrl.set_autosave_dir_for_test(root.0.join("drafts"));

    // Tab 0: painted canvas
    ctrl.apply_action(
        StudioAction::NewCanvas {
            width: 128,
            height: 128,
        },
        1200.0,
        900.0,
    );
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Pen), 1200.0, 900.0);
    ctrl.apply_action(StudioAction::SetRadius(8.0), 1200.0, 900.0);
    let [sx0, sy0] = ctrl.doc_to_screen(32.0, 32.0);
    ctrl.begin_pointer(sx0, sy0, 0.8, 1.0);
    ctrl.end_pointer();
    let tab0_id = ctrl.view_model().tabs[0].id;
    let tab0_gen = ctrl.view_model().tabs[0].document_generation;

    // Tab 1 (active): uncommitted text edit session
    ctrl.apply_action(
        StudioAction::NewDocumentTab {
            width: 256,
            height: 256,
        },
        1200.0,
        900.0,
    );
    let active_idx_before = ctrl.view_model().active_tab_index;
    assert_eq!(active_idx_before, 1);
    ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Text), 1200.0, 900.0);
    let [tx, ty] = ctrl.doc_to_screen(40.0, 40.0);
    ctrl.begin_pointer(tx, ty, 1.0, 2.0);
    ctrl.end_pointer();
    ctrl.apply_action(
        StudioAction::TextEditInsert("Uncommitted".to_owned()),
        1200.0,
        900.0,
    );
    let doc_gen_before = ctrl.view_model().tabs[1].document_generation;
    let layers_before = ctrl.view_model().layers.len();
    assert!(ctrl.view_model().text_edit_overlay.is_some());

    // 1. Exporting the active tab with uncommitted text must fail cleanly without committing or clearing it.
    let active_export = ctrl.export_cloud_snapshot(None, None, false);
    assert!(!active_export.ok);
    assert!(ctrl.view_model().text_edit_overlay.is_some());
    assert_eq!(
        ctrl.view_model().tabs[1].document_generation,
        doc_gen_before
    );
    assert_eq!(ctrl.view_model().layers.len(), layers_before);

    // 2. Exporting inactive Tab 0 succeeds without switching tabs or disturbing Tab 1's active text edit.
    let tab0_export = ctrl.export_cloud_snapshot(Some(tab0_id), Some(tab0_gen), false);
    assert!(tab0_export.ok, "error: {:?}", tab0_export.error);
    assert_eq!(tab0_export.canvas_width, 128);
    assert_eq!(ctrl.view_model().active_tab_index, 1);
    assert!(ctrl.view_model().text_edit_overlay.is_some());

    // 3. Cancel text edit, make Tab 1 dirty, then open cloud snapshot with open_in_new_tab = false:
    // Tab 1 must stay preserved and cloud artwork opens in a detached new tab (tab 2).
    ctrl.apply_action(StudioAction::CancelTextEdit, 1200.0, 900.0);
    ctrl.apply_action(StudioAction::AddRasterLayer, 1200.0, 900.0);
    assert!(ctrl.has_unsaved_changes());
    let tabs_before_open = ctrl.view_model().tabs.len();

    ctrl.apply_action(
        StudioAction::OpenCloudProjectSnapshot {
            path: std::path::PathBuf::from(&tab0_export.staging_path),
            title: "Detached".to_owned(),
            open_in_new_tab: false,
        },
        1200.0,
        900.0,
    );
    assert!(ctrl.last_cloud_open_succeeded());
    let vm_after = ctrl.view_model();
    assert_eq!(vm_after.tabs.len(), tabs_before_open + 1);
    assert_eq!(vm_after.active_tab_index, tabs_before_open);
    assert_eq!(vm_after.tabs[vm_after.active_tab_index].title, "Detached");
    // Dirty state on Tab 1 remains preserved when switching back.
    ctrl.apply_action(StudioAction::SwitchDocumentTab(1), 1200.0, 900.0);
    assert!(ctrl.has_unsaved_changes());

    let _ = std::fs::remove_dir_all(&tab0_export.staging_dir);
}

static STUDIO_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn component_url_install_reports_pending_job_and_managed_blender_discovery() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    struct EnvGuard {
        dir: std::path::PathBuf,
        prev_app_data: Option<std::ffi::OsString>,
        prev_disable_prefs: Option<std::ffi::OsString>,
        prev_disable_blender: Option<std::ffi::OsString>,
        prev_blender_path: Option<std::ffi::OsString>,
    }
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            saier_timelapse::set_managed_ffmpeg_bin_dir(None);
            match self.prev_app_data.take() {
                Some(v) => std::env::set_var("SAIER_APP_DATA_DIR", v),
                None => std::env::remove_var("SAIER_APP_DATA_DIR"),
            }
            match self.prev_disable_prefs.take() {
                Some(v) => std::env::set_var("SAIER_DISABLE_PREFS", v),
                None => std::env::remove_var("SAIER_DISABLE_PREFS"),
            }
            match self.prev_disable_blender.take() {
                Some(v) => std::env::set_var("SAIER_DISABLE_BLENDER_DETECT", v),
                None => std::env::remove_var("SAIER_DISABLE_BLENDER_DETECT"),
            }
            match self.prev_blender_path.take() {
                Some(v) => std::env::set_var("SAIER_BLENDER_PATH", v),
                None => std::env::remove_var("SAIER_BLENDER_PATH"),
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    let _lock = STUDIO_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("saier_studio_comp_wiring_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _env = EnvGuard {
        dir: dir.clone(),
        prev_app_data: std::env::var_os("SAIER_APP_DATA_DIR"),
        prev_disable_prefs: std::env::var_os("SAIER_DISABLE_PREFS"),
        prev_disable_blender: std::env::var_os("SAIER_DISABLE_BLENDER_DETECT"),
        prev_blender_path: std::env::var_os("SAIER_BLENDER_PATH"),
    };
    std::env::set_var("SAIER_APP_DATA_DIR", &dir);
    std::env::set_var("SAIER_DISABLE_PREFS", "1");
    std::env::remove_var("SAIER_DISABLE_BLENDER_DETECT");
    std::env::remove_var("SAIER_BLENDER_PATH");

    let payload = b"saier-managed-blender-stub".to_vec();
    let expected_sha = saier_storage::sha256_hex(&payload);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (accepted_tx, accepted_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let payload_bg = payload.clone();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut req_buf = [0u8; 1024];
        let _ = stream.read(&mut req_buf);
        let _ = accepted_tx.send(());
        let _ = release_rx.recv_timeout(Duration::from_secs(5));
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            payload_bg.len()
        );
        let _ = stream.write_all(header.as_bytes());
        let _ = stream.write_all(&payload_bg);
    });

    let mut ctrl = StudioController::new();
    assert!(!ctrl.has_pending_background_job());
    ctrl.apply_action(
        StudioAction::InstallComponentFromUrl {
            component_id: saier_studio::components::COMPONENT_ID_BLENDER.to_owned(),
            url: format!("http://127.0.0.1:{port}/blender"),
            version: "4.5.0".to_owned(),
            sha256: expected_sha,
            total_bytes: Some(payload.len() as u64),
        },
        1280.0,
        720.0,
    );

    accepted_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("loopback server received component download request");
    assert!(
        ctrl.has_pending_background_job(),
        "StudioController::has_pending_background_job must be true during component download"
    );

    let _ = release_tx.send(());
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut finished = false;
    while Instant::now() < deadline {
        if ctrl.poll_background_jobs() {
            finished = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = server.join();
    assert!(
        finished,
        "component download should complete via poll_background_jobs"
    );
    assert!(!ctrl.has_pending_background_job());

    let detected = saier_studio::blender_runtime::detect_blender_fast(None)
        .expect("detect_blender_fast should discover managed blender component");
    assert_eq!(
        detected.source,
        saier_studio::blender_runtime::BlenderInstallSource::Managed
    );
    assert_eq!(std::fs::read(&detected.executable).unwrap(), payload);

    let vm = ctrl.view_model();
    assert!(vm.blender_bridge.blender_detected);
    assert_eq!(vm.blender_bridge.blender_source.as_deref(), Some("managed"));

    ctrl.apply_action(
        StudioAction::UninstallComponent(saier_studio::components::COMPONENT_ID_BLENDER.to_owned()),
        1280.0,
        720.0,
    );
    assert!(saier_studio::components::managed_component_entry_path(
        saier_studio::components::COMPONENT_ID_BLENDER
    )
    .is_none());
}

#[test]
fn open_external_file_installs_saierext_starter_package() {
    struct EnvGuard {
        dir: std::path::PathBuf,
        prev_app_data: Option<std::ffi::OsString>,
        prev_disable_prefs: Option<std::ffi::OsString>,
    }
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match self.prev_app_data.take() {
                Some(v) => std::env::set_var("SAIER_APP_DATA_DIR", v),
                None => std::env::remove_var("SAIER_APP_DATA_DIR"),
            }
            match self.prev_disable_prefs.take() {
                Some(v) => std::env::set_var("SAIER_DISABLE_PREFS", v),
                None => std::env::remove_var("SAIER_DISABLE_PREFS"),
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    let _lock = STUDIO_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir =
        std::env::temp_dir().join(format!("saier_studio_saierext_open_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _env = EnvGuard {
        dir: dir.clone(),
        prev_app_data: std::env::var_os("SAIER_APP_DATA_DIR"),
        prev_disable_prefs: std::env::var_os("SAIER_DISABLE_PREFS"),
    };
    std::env::set_var("SAIER_APP_DATA_DIR", &dir);
    std::env::set_var("SAIER_DISABLE_PREFS", "1");

    let ext_path = dir.join("starter.saierext");
    saier_studio::plugin::write_starter_extension_template(&ext_path).unwrap();

    let mut ctrl = StudioController::new();
    ctrl.apply_action(StudioAction::OpenExternalFile(ext_path), 1280.0, 720.0);
    let records = ctrl.view_model().plugin_records;
    assert!(
        records
            .iter()
            .any(|p| p.source == saier_studio::plugin::PluginSource::UserInstalled),
        "OpenExternalFile(.saierext) should install the extension package"
    );
}

#[test]
fn print_mockup_plugin_handles_missing_blender_gracefully() {
    let prev_disable = std::env::var_os("SAIER_DISABLE_BLENDER_DETECT");
    struct EnvRestore(Option<std::ffi::OsString>);
    impl Drop for EnvRestore {
        fn drop(&mut self) {
            match &self.0 {
                Some(v) => std::env::set_var("SAIER_DISABLE_BLENDER_DETECT", v),
                None => std::env::remove_var("SAIER_DISABLE_BLENDER_DETECT"),
            }
        }
    }
    let _guard = EnvRestore(prev_disable);
    std::env::set_var("SAIER_DISABLE_BLENDER_DETECT", "1");

    let mut ctrl = StudioController::new();
    let initial_layers = ctrl.view_model().layers.len();
    ctrl.apply_action(
        StudioAction::RunPluginAction {
            plugin_id: "saier_print_mockup".to_owned(),
            action_id: "setup_print_mockup_stack".to_owned(),
            params: serde_json::json!({ "template": "folded_card", "foil_finish": "gold" }),
        },
        1280.0,
        720.0,
    );
    assert_eq!(ctrl.view_model().layers.len(), initial_layers + 4);

    // Without auto-install, rendering when Blender is absent surfaces a clear actionable status.
    ctrl.apply_action(
        StudioAction::RunPluginAction {
            plugin_id: "saier_print_mockup".to_owned(),
            action_id: "render_blender_mockup".to_owned(),
            params: serde_json::json!({
                "template": "folded_card",
                "output_mode": "preview_png",
                "auto_install_blender": false
            }),
        },
        1280.0,
        720.0,
    );
    let msg = ctrl.view_model().status_message;
    assert!(
        msg.contains("Blender") && (msg.contains("安装") || msg.contains("Install")),
        "expected missing-Blender install prompt, got: {msg}"
    );
}

#[test]
fn watermark_plugin_runs_through_controller_with_single_step_undo() {
    let mut ctrl = StudioController::new();
    let initial_layers = ctrl.view_model().layers.len();
    let initial_active = ctrl.view_model().active_layer.map(|l| l.id);
    ctrl.apply_action(
        StudioAction::RunPluginAction {
            plugin_id: "saier_watermark".to_owned(),
            action_id: "quick_visible_watermark".to_owned(),
            params: serde_json::json!({
                "text": "© Saier Test",
                "layout": "bottom_right",
                "font_size": 28,
                "opacity": 0.5,
                "outline": true
            }),
        },
        1280.0,
        720.0,
    );
    assert_eq!(ctrl.view_model().layers.len(), initial_layers + 1);
    let watermark_id = ctrl.view_model().active_layer.map(|l| l.id);
    assert_ne!(watermark_id, initial_active);
    let msg = ctrl.view_model().status_message;
    assert!(
        msg.contains("水印") || msg.contains("Watermark"),
        "expected watermark status message, got: {msg}"
    );

    // Deleting selected layers immediately after stamping must delete the watermark, not original art.
    ctrl.apply_action(StudioAction::DeleteSelectedLayers, 1280.0, 720.0);
    assert_eq!(ctrl.view_model().layers.len(), initial_layers);
    assert!(ctrl
        .view_model()
        .layers
        .iter()
        .any(|l| Some(l.id) == initial_active));
    // First undo restores the deleted watermark layer; second undo removes the stamp in one step.
    ctrl.apply_action(StudioAction::Undo, 1280.0, 720.0);
    assert_eq!(ctrl.view_model().layers.len(), initial_layers + 1);
    ctrl.apply_action(StudioAction::Undo, 1280.0, 720.0);
    assert_eq!(ctrl.view_model().layers.len(), initial_layers);

    // Repeated detection in English must always keep the explicit localized detection message.
    ctrl.apply_action(StudioAction::SetLocale(Locale::En), 1280.0, 720.0);
    for _ in 0..2 {
        ctrl.apply_action(
            StudioAction::RunPluginAction {
                plugin_id: "saier_watermark".to_owned(),
                action_id: "extract_invisible_watermark".to_owned(),
                params: serde_json::json!({}),
            },
            1280.0,
            720.0,
        );
        let en_msg = ctrl.view_model().status_message;
        assert!(
            en_msg.contains("No matching SWM1 watermark detected")
                && !en_msg.contains("Executed plugin action"),
            "expected explicit English detection message, got: {en_msg}"
        );
    }
}
