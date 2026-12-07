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
use saier_studio::{extract_initial_open_file, is_macos_app_bundle_exe, resolve_launch_mode};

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
    assert_eq!(vm.plugins.len(), 2);

    ctrl.apply_action(
        StudioAction::RunPluginAction {
            plugin_id: "saier_studio_pack".to_owned(),
            action_id: "preset_cold_press_watercolor".to_owned(),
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
        resolve_launch_mode(&["unknown-flag".to_owned()], true, true),
        "unknown-flag"
    );

    assert_eq!(
        extract_initial_open_file(&["C:\\art\\demo.saier".to_owned()]),
        Some(Path::new("C:\\art\\demo.saier").to_path_buf())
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
