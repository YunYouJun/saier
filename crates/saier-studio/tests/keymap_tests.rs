use std::collections::HashSet;

use saier_studio::controller::{ActivePopover, StudioAction, StudioController};
use saier_studio::keymap::{
    KeyChord, KeyCodeName, KeyCommand, KeymapPreset, KeymapRegistry, CANVAS_GESTURES,
};
use saier_studio::prefs::StudioPreferences;

#[test]
fn keychord_formats_per_os_and_presets_have_no_duplicate_chords() {
    let redo = KeyChord::cmd_shift(KeyCodeName::Z);
    assert_eq!(redo.display_label_for_os(true), "⌘⇧Z");
    assert_eq!(redo.display_label_for_os(false), "Ctrl+Shift+Z");

    let clear = KeyChord::plain(KeyCodeName::Backspace);
    assert_eq!(clear.display_label_for_os(true), "⌫");
    assert_eq!(clear.display_label_for_os(false), "Backspace");

    let alt_cmd = KeyChord::cmd_alt(KeyCodeName::K);
    assert_eq!(alt_cmd.display_label_for_os(true), "⌘⌥K");
    assert_eq!(alt_cmd.display_label_for_os(false), "Ctrl+Alt+K");

    for preset in KeymapPreset::ALL {
        let reg = KeymapRegistry::from_preset(preset);
        let mut seen = HashSet::new();
        for (chord, cmd) in reg.bindings_with_commands() {
            assert!(
                seen.insert(chord.clone()),
                "duplicate shortcut label {chord} in preset {preset:?} (cmd {cmd:?})"
            );
        }
        // Every KeyCommand in KeyCommand::ALL has a valid category and non-empty labels.
        for &cmd in KeyCommand::ALL {
            assert!(!cmd.label_zh().is_empty());
            assert!(!cmd.label_en().is_empty());
            let _ = cmd.category();
        }
    }
}

#[test]
fn rebind_unbind_reset_and_overrides_persist_cleanly() {
    let mut reg = KeymapRegistry::from_preset(KeymapPreset::SaierDefault);
    assert!(!reg.is_customized(KeyCommand::Undo));

    // Rebinding Undo to `B` (default Pen) displaces Pen and clears conflict.
    let displaced = reg.rebind(KeyCommand::Undo, KeyChord::plain(KeyCodeName::B));
    assert_eq!(displaced, Some(KeyCommand::ToolPen));
    assert!(reg.is_customized(KeyCommand::Undo));
    assert_eq!(reg.chord_for(KeyCommand::ToolPen), None);
    assert_eq!(
        reg.resolve(KeyChord::plain(KeyCodeName::B)),
        Some(KeyCommand::Undo)
    );

    // Explicit unbind exports `chord: None`.
    reg.unbind(KeyCommand::Redo);
    assert_eq!(reg.chord_for(KeyCommand::Redo), None);

    let overrides = reg.export_overrides();
    assert!(overrides.iter().any(|o| o.command == KeyCommand::Undo));
    assert!(overrides
        .iter()
        .any(|o| o.command == KeyCommand::ToolPen && o.chord.is_none()));
    assert!(overrides
        .iter()
        .any(|o| o.command == KeyCommand::Redo && o.chord.is_none()));

    // Save & reload through StudioPreferences JSON, including backward compatibility.
    let temp_dir = std::env::temp_dir().join(format!("saier_keymap_prefs_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&temp_dir);
    let prefs_path = temp_dir.join("prefs.json");
    let prefs = StudioPreferences {
        keymap_preset: Some(KeymapPreset::SaierDefault),
        keymap_overrides: overrides,
        ..StudioPreferences::default()
    };
    prefs.save_to_path(&prefs_path).unwrap();
    let loaded = StudioPreferences::load_from_path(&prefs_path);

    let mut restored = KeymapRegistry::from_preset(loaded.keymap_preset.unwrap());
    restored.apply_overrides(&loaded.keymap_overrides);
    assert_eq!(
        restored.resolve(KeyChord::plain(KeyCodeName::B)),
        Some(KeyCommand::Undo)
    );
    assert_eq!(restored.chord_for(KeyCommand::ToolPen), None);
    assert_eq!(restored.chord_for(KeyCommand::Redo), None);

    // Legacy JSON without `keymap_overrides` loads cleanly with empty vec.
    let legacy_path = temp_dir.join("legacy.json");
    std::fs::write(&legacy_path, r#"{"keymap_preset":"Csp"}"#).unwrap();
    let legacy_loaded = StudioPreferences::load_from_path(&legacy_path);
    assert_eq!(legacy_loaded.keymap_preset, Some(KeymapPreset::Csp));
    assert!(legacy_loaded.keymap_overrides.is_empty());

    // Single-command reset and full reset.
    restored.reset_command(KeyCommand::Undo);
    assert!(!restored.is_customized(KeyCommand::Undo));
    restored.reset_all();
    assert_eq!(
        restored,
        KeymapRegistry::from_preset(KeymapPreset::SaierDefault)
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn controller_executes_new_menu_commands_rebinds_and_exposes_gestures() {
    let mut ctrl = StudioController::new();
    let initial_layers = ctrl.view_model().layers.len();
    let initial_tabs = ctrl.view_model().tabs.len();

    // New raster layer + merge down.
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::NewRasterLayer),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().layers.len(), initial_layers + 1);
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::MergeLayerDown),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().layers.len(), initial_layers);

    // New document tab + close tab.
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::NewDocument),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().tabs.len(), initial_tabs + 1);
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::CloseTab),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().tabs.len(), initial_tabs);

    // Toggle grid, reference window, animation timeline, shortcuts modal.
    assert!(!ctrl.view_model().show_grid);
    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::ToggleGrid),
        1440.0,
        900.0,
    );
    assert!(ctrl.view_model().show_grid);

    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::ToggleReferenceWindow),
        1440.0,
        900.0,
    );
    assert!(ctrl.view_model().ref_image.visible);

    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::ToggleAnimationTimeline),
        1440.0,
        900.0,
    );
    assert!(ctrl.view_model().animation.enabled);

    ctrl.apply_action(
        StudioAction::ExecuteKeyCommand(KeyCommand::OpenShortcuts),
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().active_popover, ActivePopover::Shortcuts);

    // Live rebinding via StudioAction updates ViewModel shortcut_for immediately.
    ctrl.apply_action(
        StudioAction::RebindKeyCommand {
            command: KeyCommand::ToggleGrid,
            chord: KeyChord::plain(KeyCodeName::F9),
        },
        1440.0,
        900.0,
    );
    assert_eq!(ctrl.view_model().shortcut_for(KeyCommand::ToggleGrid), "F9");
    assert!(ctrl
        .view_model()
        .is_command_customized(KeyCommand::ToggleGrid));

    ctrl.apply_action(
        StudioAction::ResetKeyCommand(KeyCommand::ToggleGrid),
        1440.0,
        900.0,
    );
    assert!(!ctrl
        .view_model()
        .is_command_customized(KeyCommand::ToggleGrid));

    // Canvas gesture documentation is non-empty and covers key painting gestures.
    assert!(CANVAS_GESTURES.len() >= 5);
    assert!(CANVAS_GESTURES
        .iter()
        .any(|g| g.chord_en.contains("Space") && g.chord_en.contains("Middle")));
    assert!(CANVAS_GESTURES
        .iter()
        .any(|g| g.chord_en.contains("Alt + Space")));
}

#[test]
fn all_presets_bind_all_26_tools_and_sai2_keeps_deselect() {
    let required_tools = [
        KeyCommand::ToolPen,
        KeyCommand::ToolBinaryPen,
        KeyCommand::ToolPencil,
        KeyCommand::ToolMarker,
        KeyCommand::ToolWatercolor,
        KeyCommand::ToolAirbrush,
        KeyCommand::ToolSmudge,
        KeyCommand::ToolBlur,
        KeyCommand::ToolLiquify,
        KeyCommand::ToolEraser,
        KeyCommand::ToolFloodFill,
        KeyCommand::ToolLassoFill,
        KeyCommand::ToolVectorEraser,
        KeyCommand::ToolVectorCurve,
        KeyCommand::ToolVectorLine,
        KeyCommand::ToolVectorEdit,
        KeyCommand::ToolVectorPressure,
        KeyCommand::ToolGradient,
        KeyCommand::ToolText,
        KeyCommand::ToolEyedropper,
        KeyCommand::ToolSelectRect,
        KeyCommand::ToolSelectEllipse,
        KeyCommand::ToolSelectLasso,
        KeyCommand::ToolMagicWand,
        KeyCommand::ToolSelectionPen,
        KeyCommand::ToolSelectionEraser,
    ];
    assert_eq!(required_tools.len(), 26);

    for preset in KeymapPreset::ALL {
        let reg = KeymapRegistry::from_preset(preset);
        let bound_cmds: HashSet<KeyCommand> = reg
            .bindings_with_commands()
            .into_iter()
            .map(|(_, cmd)| cmd)
            .collect();
        for cmd in required_tools {
            assert!(
                bound_cmds.contains(&cmd),
                "preset {preset:?} is missing binding for {cmd:?}"
            );
        }
        assert!(
            bound_cmds.contains(&KeyCommand::Deselect),
            "preset {preset:?} is missing Deselect binding"
        );
    }

    let sai2 = KeymapRegistry::from_preset(KeymapPreset::Sai2);
    assert_eq!(
        sai2.resolve(KeyChord::plain(KeyCodeName::D)),
        Some(KeyCommand::Deselect)
    );
}
