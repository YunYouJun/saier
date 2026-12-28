use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use saier_brush::GlobalPressureCurve;

use crate::ai_cleanup::AiAssistPrefs;
use crate::i18n::Locale;
use crate::keymap::{KeymapOverride, KeymapPreset};

/// Active geometry style for the docked Color Wheel picker.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorWheelStyle {
    #[default]
    Sai2Square,
    ProcreateDisc,
    Triangle,
}

impl ColorWheelStyle {
    pub const ALL: [Self; 3] = [Self::Sai2Square, Self::ProcreateDisc, Self::Triangle];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sai2Square => "sai2_square",
            Self::ProcreateDisc => "procreate_disc",
            Self::Triangle => "triangle",
        }
    }

    #[must_use]
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sai2_square" | "sai2" | "square" => Some(Self::Sai2Square),
            "procreate_disc" | "disc" | "circle" => Some(Self::ProcreateDisc),
            "triangle" => Some(Self::Triangle),
            _ => None,
        }
    }
}

/// Stylus driver backend preference (for Windows Wintab vs Windows Ink).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StylusBackendPref {
    #[default]
    Auto,
    WindowsInk,
    Wintab,
}

/// Action bound to a tablet stylus barrel side button during canvas interaction.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PenButtonAction {
    #[default]
    Eyedropper,
    PanCanvas,
    ToggleEraser,
    BrushResize,
    Undo,
    None,
}

impl PenButtonAction {
    pub const ALL: [Self; 6] = [
        Self::Eyedropper,
        Self::PanCanvas,
        Self::ToggleEraser,
        Self::BrushResize,
        Self::Undo,
        Self::None,
    ];
}

/// Dock side assignment for collapsible studio panels and the main tool strip.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DockSide {
    #[default]
    Left,
    Right,
}

impl DockSide {
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    #[must_use]
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

/// Dockable studio panel sections in the desktop workspace.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum StudioPanelId {
    ColorWheel,
    BrushProps,
    Navigator,
    Layers,
}

impl StudioPanelId {
    pub const ALL: [Self; 4] = [
        Self::ColorWheel,
        Self::BrushProps,
        Self::Navigator,
        Self::Layers,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ColorWheel => "color_wheel",
            Self::BrushProps => "brush_props",
            Self::Navigator => "navigator",
            Self::Layers => "layers",
        }
    }

    #[must_use]
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "color_wheel" => Some(Self::ColorWheel),
            "brush_props" => Some(Self::BrushProps),
            "navigator" => Some(Self::Navigator),
            "layers" => Some(Self::Layers),
            _ => None,
        }
    }
}

/// Geometry of a detached floating studio panel window in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloatingPanelRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Built-in studio workspace layout presets.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WorkspacePreset {
    #[default]
    Sai2Classic,
    Sai2DualLeft,
    CspDualLeft,
    LeftHanded,
    MinimalFocus,
}

impl WorkspacePreset {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sai2Classic => "sai2_classic",
            Self::Sai2DualLeft => "sai2_dual_left",
            Self::CspDualLeft => "csp_dual_left",
            Self::LeftHanded => "left_handed",
            Self::MinimalFocus => "minimal_focus",
        }
    }

    #[must_use]
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sai2_classic" => Some(Self::Sai2Classic),
            "sai2_dual_left" => Some(Self::Sai2DualLeft),
            "csp_dual_left" => Some(Self::CspDualLeft),
            "left_handed" => Some(Self::LeftHanded),
            "minimal_focus" => Some(Self::MinimalFocus),
            _ => None,
        }
    }
}

/// Side-by-side split view mode docked beside the main canvas.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SplitViewMode {
    #[default]
    Off,
    CanvasPreview,
    CanvasMirror,
    ReferencePane,
}

/// Persistent panel dock side, collapse states, floating states, dock metrics, and split reference pane configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceLayout {
    #[serde(default)]
    pub preset: WorkspacePreset,
    #[serde(default)]
    pub tool_strip_side: DockSide,
    #[serde(default = "default_show_tool_strip")]
    pub show_tool_strip: bool,
    #[serde(default)]
    pub color_side: DockSide,
    #[serde(default)]
    pub brush_side: DockSide,
    #[serde(default = "default_dock_right")]
    pub navigator_side: DockSide,
    #[serde(default = "default_dock_right")]
    pub layers_side: DockSide,
    #[serde(default)]
    pub color_collapsed: bool,
    #[serde(default)]
    pub brush_collapsed: bool,
    #[serde(default)]
    pub navigator_collapsed: bool,
    #[serde(default)]
    pub layers_collapsed: bool,
    #[serde(default)]
    pub color_floating: bool,
    #[serde(default)]
    pub brush_floating: bool,
    #[serde(default)]
    pub navigator_floating: bool,
    #[serde(default)]
    pub layers_floating: bool,
    #[serde(default)]
    pub color_hidden: bool,
    #[serde(default)]
    pub brush_hidden: bool,
    #[serde(default)]
    pub navigator_hidden: bool,
    #[serde(default)]
    pub layers_hidden: bool,
    #[serde(default = "default_left_dock_width")]
    pub left_dock_width: f32,
    #[serde(default = "default_left_outer_dock_width")]
    pub left_outer_dock_width: f32,
    #[serde(default)]
    pub left_dual_columns: bool,
    #[serde(default)]
    pub left_outer_panels: Vec<StudioPanelId>,
    #[serde(default = "default_right_dock_width")]
    pub right_dock_width: f32,
    #[serde(default = "default_left_split_ratio")]
    pub left_split_ratio: f32,
    #[serde(default = "default_right_split_ratio")]
    pub right_split_ratio: f32,
    #[serde(default = "default_brush_shelf_height")]
    pub brush_shelf_height: f32,
    #[serde(default)]
    pub floating_rects: BTreeMap<StudioPanelId, FloatingPanelRect>,
    #[serde(default)]
    pub split_view: SplitViewMode,
    #[serde(default)]
    pub split_grayscale: bool,
}

const fn default_dock_right() -> DockSide {
    DockSide::Right
}

const fn default_show_tool_strip() -> bool {
    false
}

const fn default_left_dock_width() -> f32 {
    256.0
}

const fn default_left_outer_dock_width() -> f32 {
    192.0
}

const fn default_right_dock_width() -> f32 {
    276.0
}

const fn default_left_split_ratio() -> f32 {
    0.42
}

const fn default_right_split_ratio() -> f32 {
    0.28
}

/// Minimum user-resizable height of the scrollable brush shelf grid (logical px).
pub const BRUSH_SHELF_HEIGHT_MIN: f32 = 76.0;
/// Maximum user-resizable height of the scrollable brush shelf grid (logical px).
pub const BRUSH_SHELF_HEIGHT_MAX: f32 = 420.0;
/// Default height of the scrollable brush shelf grid (logical px).
pub const BRUSH_SHELF_HEIGHT_DEFAULT: f32 = 128.0;
/// Maximum number of sparse slots retained per brush shelf tab.
pub const BRUSH_SHELF_MAX_SLOTS: usize = 256;
/// Maximum number of brush shelf tabs allowed in the bar.
pub const BRUSH_SHELF_MAX_TABS: usize = 16;
/// Canonical brush shelf tab identifier for custom presets.
pub const BRUSH_SHELF_TAB_CUSTOM: &str = "custom";
/// Canonical ordered list of all default brush shelf tab identifiers.
pub const BRUSH_SHELF_TABS: &[&str] = &[
    "classic",
    "sketch",
    "watercolor",
    "impasto",
    "effects",
    BRUSH_SHELF_TAB_CUSTOM,
];

/// Persistent descriptor for a customizable brush shelf tab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrushShelfTabSpec {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builtin_key: Option<String>,
}

/// Parsed reference stored inside a mixed brush shelf slot.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BrushSlotRef<'a> {
    Builtin(&'a str),
    Custom(&'a str),
}

/// Returns the default ordered set of brush shelf tabs.
#[must_use]
pub fn default_brush_shelf_tabs() -> Vec<BrushShelfTabSpec> {
    BRUSH_SHELF_TABS
        .iter()
        .map(|&id| BrushShelfTabSpec {
            id: id.to_owned(),
            name: String::new(),
            builtin_key: Some(id.to_owned()),
        })
        .collect()
}

/// Returns the localized default display label for a built-in brush shelf tab key.
#[must_use]
pub fn default_brush_tab_label(key: &str, loc: Locale) -> &'static str {
    match key {
        "classic" => loc.pick("经典", "Classic"),
        "sketch" => loc.pick("线稿", "Sketch"),
        "watercolor" => loc.pick("水彩", "Water"),
        "impasto" => loc.pick("厚涂", "Paint"),
        "effects" => loc.pick("特效", "FX"),
        BRUSH_SHELF_TAB_CUSTOM => loc.pick("自定", "Custom"),
        _ => loc.pick("标签", "Tab"),
    }
}

/// Returns `true` when `id` is a known built-in preset ID across any built-in brush shelf tab.
#[must_use]
pub fn is_known_builtin_brush_id(id: &str) -> bool {
    BRUSH_SHELF_TABS
        .iter()
        .filter(|&&tab| tab != BRUSH_SHELF_TAB_CUSTOM)
        .any(|&tab| builtin_brush_tab_preset_ids(tab).contains(&id))
}

/// Parses a slot entry string into a [`BrushSlotRef`].
///
/// Explicit `"builtin:<id>"` and `"custom:<id>"` prefixes are always honored; unprefixed
/// legacy strings are interpreted based on `tab_id` and known built-in IDs.
#[must_use]
pub fn parse_brush_slot_ref<'a>(tab_id: &str, raw: &'a str) -> BrushSlotRef<'a> {
    if let Some(id) = raw.strip_prefix("builtin:") {
        BrushSlotRef::Builtin(id)
    } else if let Some(id) = raw.strip_prefix("custom:") {
        BrushSlotRef::Custom(id)
    } else if tab_id == BRUSH_SHELF_TAB_CUSTOM {
        BrushSlotRef::Custom(raw)
    } else if is_known_builtin_brush_id(raw) {
        BrushSlotRef::Builtin(raw)
    } else {
        BrushSlotRef::Custom(raw)
    }
}

/// Returns the canonical prefixed key (`"builtin:<id>"` or `"custom:<id>"`) for deduplication.
#[must_use]
pub fn canonical_brush_ref_key(tab_id: &str, raw: &str) -> String {
    match parse_brush_slot_ref(tab_id, raw) {
        BrushSlotRef::Builtin(id) => format!("builtin:{id}"),
        BrushSlotRef::Custom(id) => format!("custom:{id}"),
    }
}

const BRUSH_SHELF_MIN_CELL_W: f32 = 58.0;
const BRUSH_SHELF_GAP: f32 = 3.0;

const fn default_brush_shelf_height() -> f32 {
    BRUSH_SHELF_HEIGHT_DEFAULT
}

/// Returns `true` when `tab` is one of the canonical brush shelf tab keys.
#[must_use]
pub fn is_valid_brush_shelf_tab(tab: &str) -> bool {
    BRUSH_SHELF_TABS.contains(&tab)
}

/// Returns the canonical built-in preset IDs belonging to `tab`.
#[must_use]
pub fn builtin_brush_tab_preset_ids(tab: &str) -> &'static [&'static str] {
    match tab {
        "classic" => &[
            "sai_gpen",
            "sai2_pencil",
            "sai2_watercolor",
            "sai_watercolor_blend",
            "sai2_marker",
            "sai2_airbrush",
            "sai2_blur",
            "binary_pen",
        ],
        "sketch" => &["sketch_pencil", "sai_gpen", "charcoal", "crayon"],
        "watercolor" => &[
            "sai2_watercolor",
            "sai_watercolor_blend",
            "watercolor",
            "pigment_watercolor",
            "wet_watercolor",
        ],
        "impasto" => &[
            "square_gouache",
            "pigment_oil",
            "impasto_oil",
            "palette_knife",
            "bristle",
            "flat_bristle",
        ],
        "effects" => &["dry_ink_brush", "dual_chalk", "foliage_dynamics"],
        _ => &[],
    }
}

/// Computes the adaptive column count (`2..=6`) for a brush shelf of `avail_width` logical px.
#[must_use]
pub fn compute_brush_grid_columns(avail_width: f32) -> usize {
    if !avail_width.is_finite() || avail_width <= 0.0 {
        return 2;
    }
    let raw =
        ((avail_width + BRUSH_SHELF_GAP) / (BRUSH_SHELF_MIN_CELL_W + BRUSH_SHELF_GAP)).floor();
    (raw as isize).clamp(2, 6) as usize
}

/// Computes the number of grid cells (including trailing empty rows) to render in the brush shelf.
#[must_use]
pub fn compute_brush_display_slot_count(
    resolved_len: usize,
    cols: usize,
    shelf_height: f32,
    cell_height: f32,
    row_gap: f32,
) -> usize {
    let cols = cols.max(1);
    let occupied_rows = if resolved_len == 0 {
        1
    } else {
        resolved_len.div_ceil(cols)
    };
    let step = (cell_height + row_gap).max(1.0);
    let visible_rows = if shelf_height.is_finite() && shelf_height > 0.0 {
        ((shelf_height + row_gap) / step).ceil().max(1.0) as usize
    } else {
        1
    };
    let total_rows = (occupied_rows + 1).max(visible_rows).max(3);
    total_rows.saturating_mul(cols).min(BRUSH_SHELF_MAX_SLOTS)
}

/// Removes trailing `None` entries from a sparse brush slot list.
pub fn trim_trailing_empty_brush_slots(slots: &mut Vec<Option<String>>) {
    while slots.last().is_some_and(Option::is_none) {
        slots.pop();
    }
}

/// Resolves a saved sparse slot list against the currently valid preset IDs for a tab.
///
/// Internal `None` slots are preserved as intentional gaps. Unseen valid IDs are appended
/// after the trimmed saved slots (capped at [`BRUSH_SHELF_MAX_SLOTS`]).
#[must_use]
pub fn resolve_brush_tab_slots(
    saved: Option<&[Option<String>]>,
    valid_ids: &[String],
) -> Vec<Option<String>> {
    let Some(saved) = saved else {
        return valid_ids
            .iter()
            .take(BRUSH_SHELF_MAX_SLOTS)
            .cloned()
            .map(Some)
            .collect();
    };

    let mut valid_set = std::collections::BTreeSet::new();
    for id in valid_ids {
        valid_set.insert(id.as_str());
    }

    let mut seen = std::collections::BTreeSet::new();
    let mut resolved = Vec::with_capacity(saved.len().min(BRUSH_SHELF_MAX_SLOTS));
    for slot in saved.iter().take(BRUSH_SHELF_MAX_SLOTS) {
        match slot {
            Some(id) if valid_set.contains(id.as_str()) && seen.insert(id.as_str()) => {
                resolved.push(Some(id.clone()));
            }
            _ => resolved.push(None),
        }
    }
    trim_trailing_empty_brush_slots(&mut resolved);

    for id in valid_ids {
        if resolved.len() >= BRUSH_SHELF_MAX_SLOTS {
            break;
        }
        if seen.insert(id.as_str()) {
            resolved.push(Some(id.clone()));
        }
    }
    resolved
}

/// Moves an occupied brush slot to `to_slot` (leaving `None` behind) or swaps two occupied slots.
pub fn move_brush_shelf_slot(
    slots: &mut Vec<Option<String>>,
    from_slot: usize,
    to_slot: usize,
) -> bool {
    if from_slot >= slots.len()
        || to_slot >= BRUSH_SHELF_MAX_SLOTS
        || from_slot == to_slot
        || slots[from_slot].is_none()
    {
        return false;
    }
    if to_slot >= slots.len() {
        slots.resize(to_slot + 1, None);
    }
    slots.swap(from_slot, to_slot);
    trim_trailing_empty_brush_slots(slots);
    true
}

/// Inserts an empty slot (`None`) at `at_slot`, shifting subsequent entries down by one.
pub fn insert_blank_brush_slot(slots: &mut Vec<Option<String>>, at_slot: usize) -> bool {
    if at_slot >= BRUSH_SHELF_MAX_SLOTS {
        return false;
    }
    if at_slot >= slots.len() {
        return false;
    }
    slots.insert(at_slot, None);
    if slots.len() > BRUSH_SHELF_MAX_SLOTS {
        slots.truncate(BRUSH_SHELF_MAX_SLOTS);
    }
    trim_trailing_empty_brush_slots(slots);
    true
}

/// Removes an empty slot (`None`) at `at_slot`, shifting subsequent entries up by one.
pub fn remove_blank_brush_slot(slots: &mut Vec<Option<String>>, at_slot: usize) -> bool {
    if at_slot >= slots.len() || slots[at_slot].is_some() {
        return false;
    }
    slots.remove(at_slot);
    trim_trailing_empty_brush_slots(slots);
    true
}

/// Places `preset_id` into `target_slot`. If `target_slot` is occupied, appends the displaced ID
/// at the end (or first free slot if at capacity).
pub fn place_preset_in_brush_slot(
    slots: &mut Vec<Option<String>>,
    preset_id: String,
    target_slot: usize,
) -> bool {
    if target_slot >= BRUSH_SHELF_MAX_SLOTS {
        return false;
    }
    for entry in slots.iter_mut() {
        if entry.as_deref() == Some(preset_id.as_str()) {
            *entry = None;
        }
    }
    if target_slot >= slots.len() {
        slots.resize(target_slot + 1, None);
    }
    let displaced = slots[target_slot].replace(preset_id);
    if let Some(prev) = displaced {
        if slots.len() < BRUSH_SHELF_MAX_SLOTS {
            slots.push(Some(prev));
        } else if let Some(empty) = slots.iter_mut().find(|entry| entry.is_none()) {
            *empty = Some(prev);
        }
    }
    trim_trailing_empty_brush_slots(slots);
    true
}

/// Removes all internal empty (`None`) slots while preserving relative order of occupied slots.
pub fn compact_brush_slots(slots: &mut Vec<Option<String>>) -> bool {
    let had_gap = slots.iter().any(Option::is_none);
    if !had_gap {
        return false;
    }
    slots.retain(Option::is_some);
    true
}

/// Resolves a sparse slot list for a mixed tab that may contain both built-in and custom brushes.
#[must_use]
pub fn resolve_mixed_brush_tab_slots(
    tab_id: &str,
    saved: Option<&[Option<String>]>,
    default_ids: &[String],
    valid_custom_ids: &std::collections::BTreeSet<&str>,
    auto_append_missing: bool,
) -> Vec<Option<String>> {
    let Some(saved) = saved else {
        return default_ids
            .iter()
            .take(BRUSH_SHELF_MAX_SLOTS)
            .cloned()
            .map(Some)
            .collect();
    };

    let mut seen = std::collections::BTreeSet::new();
    let mut resolved = Vec::with_capacity(saved.len().min(BRUSH_SHELF_MAX_SLOTS));
    for slot in saved.iter().take(BRUSH_SHELF_MAX_SLOTS) {
        match slot {
            Some(raw) => {
                let parsed = parse_brush_slot_ref(tab_id, raw);
                let is_valid = match parsed {
                    BrushSlotRef::Builtin(id) => is_known_builtin_brush_id(id),
                    BrushSlotRef::Custom(id) => valid_custom_ids.contains(id),
                };
                if is_valid {
                    let key = canonical_brush_ref_key(tab_id, raw);
                    if seen.insert(key) {
                        resolved.push(Some(raw.clone()));
                    } else {
                        resolved.push(None);
                    }
                } else {
                    resolved.push(None);
                }
            }
            None => resolved.push(None),
        }
    }
    trim_trailing_empty_brush_slots(&mut resolved);

    if auto_append_missing {
        for raw in default_ids {
            if resolved.len() >= BRUSH_SHELF_MAX_SLOTS {
                break;
            }
            let key = canonical_brush_ref_key(tab_id, raw);
            if seen.insert(key) {
                resolved.push(Some(raw.clone()));
            }
        }
    }
    resolved
}

/// Adds or places a brush reference (`"builtin:<id>"`, `"custom:<id>"`, or raw ID) into `slots`.
///
/// When `target_slot` is `Some(idx)`, any existing duplicate is cleared in-place to `None`
/// (preserving neighbor positions) and displaced occupants are appended at the end.
/// When `target_slot` is `None`, appends if not already present.
pub fn add_brush_ref_to_slots(
    tab_id: &str,
    slots: &mut Vec<Option<String>>,
    brush_ref: String,
    target_slot: Option<usize>,
) -> bool {
    let target_key = canonical_brush_ref_key(tab_id, &brush_ref);
    match target_slot {
        Some(idx) => {
            if idx >= BRUSH_SHELF_MAX_SLOTS {
                return false;
            }
            for entry in slots.iter_mut() {
                if let Some(existing) = entry.as_deref() {
                    if canonical_brush_ref_key(tab_id, existing) == target_key {
                        *entry = None;
                    }
                }
            }
            if idx >= slots.len() {
                slots.resize(idx + 1, None);
            }
            let displaced = slots[idx].replace(brush_ref);
            if let Some(prev) = displaced {
                if slots.len() < BRUSH_SHELF_MAX_SLOTS {
                    slots.push(Some(prev));
                } else if let Some(empty) = slots.iter_mut().find(|e| e.is_none()) {
                    *empty = Some(prev);
                }
            }
            trim_trailing_empty_brush_slots(slots);
            true
        }
        None => {
            let exists = slots
                .iter()
                .flatten()
                .any(|existing| canonical_brush_ref_key(tab_id, existing) == target_key);
            if exists || slots.len() >= BRUSH_SHELF_MAX_SLOTS {
                return false;
            }
            slots.push(Some(brush_ref));
            true
        }
    }
}

/// Clears the occupied brush at `slot` (leaving an intentional blank gap) and trims trailing gaps.
pub fn remove_brush_from_slots(slots: &mut Vec<Option<String>>, slot: usize) -> bool {
    if slot >= slots.len() || slots[slot].is_none() {
        return false;
    }
    slots[slot] = None;
    trim_trailing_empty_brush_slots(slots);
    true
}

impl Default for WorkspaceLayout {
    fn default() -> Self {
        Self::from_preset(WorkspacePreset::Sai2Classic).0
    }
}

impl WorkspaceLayout {
    /// Returns the layout configuration and `(show_left_dock, show_right_dock)` visibility for `preset`.
    #[must_use]
    pub fn from_preset(preset: WorkspacePreset) -> (Self, bool, bool) {
        let base = Self {
            preset,
            tool_strip_side: DockSide::Left,
            show_tool_strip: false,
            color_side: DockSide::Left,
            brush_side: DockSide::Left,
            navigator_side: DockSide::Right,
            layers_side: DockSide::Right,
            color_collapsed: false,
            brush_collapsed: false,
            navigator_collapsed: false,
            layers_collapsed: false,
            color_floating: false,
            brush_floating: false,
            navigator_floating: false,
            layers_floating: false,
            color_hidden: false,
            brush_hidden: false,
            navigator_hidden: false,
            layers_hidden: false,
            left_dock_width: default_left_dock_width(),
            left_outer_dock_width: default_left_outer_dock_width(),
            left_dual_columns: false,
            left_outer_panels: Vec::new(),
            right_dock_width: default_right_dock_width(),
            left_split_ratio: default_left_split_ratio(),
            right_split_ratio: default_right_split_ratio(),
            brush_shelf_height: default_brush_shelf_height(),
            floating_rects: BTreeMap::new(),
            split_view: SplitViewMode::Off,
            split_grayscale: false,
        };
        match preset {
            WorkspacePreset::Sai2Classic => (base, true, true),
            WorkspacePreset::Sai2DualLeft => (
                Self {
                    tool_strip_side: DockSide::Left,
                    color_side: DockSide::Left,
                    brush_side: DockSide::Left,
                    navigator_side: DockSide::Left,
                    layers_side: DockSide::Left,
                    left_dock_width: 236.0,
                    left_outer_dock_width: default_left_outer_dock_width(),
                    left_dual_columns: true,
                    left_outer_panels: vec![StudioPanelId::Navigator, StudioPanelId::Layers],
                    left_split_ratio: 0.34,
                    right_split_ratio: 0.26,
                    ..base
                },
                true,
                false,
            ),
            WorkspacePreset::CspDualLeft => (
                Self {
                    show_tool_strip: true,
                    layers_side: DockSide::Left,
                    ..base
                },
                true,
                false,
            ),
            WorkspacePreset::LeftHanded => (
                Self {
                    tool_strip_side: DockSide::Right,
                    show_tool_strip: true,
                    color_side: DockSide::Right,
                    brush_side: DockSide::Right,
                    navigator_side: DockSide::Left,
                    layers_side: DockSide::Left,
                    ..base
                },
                true,
                true,
            ),
            WorkspacePreset::MinimalFocus => (
                Self {
                    show_tool_strip: true,
                    ..base
                },
                false,
                false,
            ),
        }
    }

    /// Clamps dock widths and split ratios to valid finite ranges.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.left_dock_width = if self.left_dock_width.is_finite() {
            self.left_dock_width.clamp(220.0, 360.0)
        } else {
            default_left_dock_width()
        };
        self.left_outer_dock_width = if self.left_outer_dock_width.is_finite() {
            self.left_outer_dock_width.clamp(160.0, 320.0)
        } else {
            default_left_outer_dock_width()
        };
        let mut deduped = Vec::with_capacity(self.left_outer_panels.len());
        for panel in std::mem::take(&mut self.left_outer_panels) {
            if self.panel_side(panel) == DockSide::Left && !deduped.contains(&panel) {
                deduped.push(panel);
            }
        }
        self.left_outer_panels = deduped;
        self.right_dock_width = if self.right_dock_width.is_finite() {
            self.right_dock_width.clamp(240.0, 380.0)
        } else {
            default_right_dock_width()
        };
        self.left_split_ratio = if self.left_split_ratio.is_finite() {
            self.left_split_ratio.clamp(0.18, 0.82)
        } else {
            default_left_split_ratio()
        };
        self.right_split_ratio = if self.right_split_ratio.is_finite() {
            self.right_split_ratio.clamp(0.16, 0.78)
        } else {
            default_right_split_ratio()
        };
        self.brush_shelf_height = if self.brush_shelf_height.is_finite() {
            self.brush_shelf_height
                .clamp(BRUSH_SHELF_HEIGHT_MIN, BRUSH_SHELF_HEIGHT_MAX)
        } else {
            default_brush_shelf_height()
        };
        self
    }

    #[must_use]
    pub const fn panel_side(&self, panel: StudioPanelId) -> DockSide {
        match panel {
            StudioPanelId::ColorWheel => self.color_side,
            StudioPanelId::BrushProps => self.brush_side,
            StudioPanelId::Navigator => self.navigator_side,
            StudioPanelId::Layers => self.layers_side,
        }
    }

    pub fn set_panel_side(&mut self, panel: StudioPanelId, side: DockSide) {
        match panel {
            StudioPanelId::ColorWheel => self.color_side = side,
            StudioPanelId::BrushProps => self.brush_side = side,
            StudioPanelId::Navigator => self.navigator_side = side,
            StudioPanelId::Layers => self.layers_side = side,
        }
    }

    /// Moves `panel` to the opposite dock and returns its new [`DockSide`].
    pub fn toggle_panel_side(&mut self, panel: StudioPanelId) -> DockSide {
        let next = self.panel_side(panel).opposite();
        self.set_panel_side(panel, next);
        next
    }

    #[must_use]
    pub const fn is_collapsed(&self, panel: StudioPanelId) -> bool {
        match panel {
            StudioPanelId::ColorWheel => self.color_collapsed,
            StudioPanelId::BrushProps => self.brush_collapsed,
            StudioPanelId::Navigator => self.navigator_collapsed,
            StudioPanelId::Layers => self.layers_collapsed,
        }
    }

    pub fn set_collapsed(&mut self, panel: StudioPanelId, collapsed: bool) {
        match panel {
            StudioPanelId::ColorWheel => self.color_collapsed = collapsed,
            StudioPanelId::BrushProps => self.brush_collapsed = collapsed,
            StudioPanelId::Navigator => self.navigator_collapsed = collapsed,
            StudioPanelId::Layers => self.layers_collapsed = collapsed,
        }
    }

    pub fn toggle_collapsed(&mut self, panel: StudioPanelId) {
        let next = !self.is_collapsed(panel);
        self.set_collapsed(panel, next);
    }

    #[must_use]
    pub const fn is_floating(&self, panel: StudioPanelId) -> bool {
        match panel {
            StudioPanelId::ColorWheel => self.color_floating,
            StudioPanelId::BrushProps => self.brush_floating,
            StudioPanelId::Navigator => self.navigator_floating,
            StudioPanelId::Layers => self.layers_floating,
        }
    }

    pub fn set_floating(&mut self, panel: StudioPanelId, floating: bool) {
        match panel {
            StudioPanelId::ColorWheel => self.color_floating = floating,
            StudioPanelId::BrushProps => self.brush_floating = floating,
            StudioPanelId::Navigator => self.navigator_floating = floating,
            StudioPanelId::Layers => self.layers_floating = floating,
        }
    }

    pub fn toggle_floating(&mut self, panel: StudioPanelId) -> bool {
        let next = !self.is_floating(panel);
        self.set_floating(panel, next);
        next
    }

    #[must_use]
    pub const fn is_hidden(&self, panel: StudioPanelId) -> bool {
        match panel {
            StudioPanelId::ColorWheel => self.color_hidden,
            StudioPanelId::BrushProps => self.brush_hidden,
            StudioPanelId::Navigator => self.navigator_hidden,
            StudioPanelId::Layers => self.layers_hidden,
        }
    }

    pub fn set_hidden(&mut self, panel: StudioPanelId, hidden: bool) {
        match panel {
            StudioPanelId::ColorWheel => self.color_hidden = hidden,
            StudioPanelId::BrushProps => self.brush_hidden = hidden,
            StudioPanelId::Navigator => self.navigator_hidden = hidden,
            StudioPanelId::Layers => self.layers_hidden = hidden,
        }
    }

    pub fn toggle_hidden(&mut self, panel: StudioPanelId) -> bool {
        let next = !self.is_hidden(panel);
        self.set_hidden(panel, next);
        next
    }

    #[must_use]
    pub fn panels_for_side(&self, side: DockSide) -> Vec<StudioPanelId> {
        StudioPanelId::ALL
            .into_iter()
            .filter(|&p| self.panel_side(p) == side && !self.is_floating(p) && !self.is_hidden(p))
            .collect()
    }

    #[must_use]
    pub fn floating_panels(&self) -> Vec<StudioPanelId> {
        StudioPanelId::ALL
            .into_iter()
            .filter(|&p| self.is_floating(p) && !self.is_hidden(p))
            .collect()
    }

    pub fn dock_panel(&mut self, panel: StudioPanelId, side: DockSide) {
        self.set_panel_side(panel, side);
        self.left_outer_panels.retain(|&p| p != panel);
        self.set_floating(panel, false);
        self.set_hidden(panel, false);
        self.set_collapsed(panel, false);
    }

    #[must_use]
    pub fn is_left_outer(&self, panel: StudioPanelId) -> bool {
        self.panel_side(panel) == DockSide::Left && self.left_outer_panels.contains(&panel)
    }

    pub fn dock_panel_left_outer(&mut self, panel: StudioPanelId) {
        self.set_panel_side(panel, DockSide::Left);
        self.set_floating(panel, false);
        self.set_hidden(panel, false);
        self.set_collapsed(panel, false);
        if !self.left_outer_panels.contains(&panel) {
            self.left_outer_panels.push(panel);
        }
        self.left_dual_columns = true;
    }

    #[must_use]
    pub fn floating_rect(&self, panel: StudioPanelId) -> Option<FloatingPanelRect> {
        self.floating_rects.get(&panel).copied()
    }

    pub fn set_floating_rect(&mut self, panel: StudioPanelId, rect: FloatingPanelRect) {
        if rect.x.is_finite()
            && rect.y.is_finite()
            && rect.width.is_finite()
            && rect.height.is_finite()
        {
            self.floating_rects.insert(
                panel,
                FloatingPanelRect {
                    x: rect.x,
                    y: rect.y,
                    width: rect.width.max(160.0),
                    height: rect.height.max(120.0),
                },
            );
        }
    }

    pub fn set_dock_metrics(
        &mut self,
        left_width: Option<f32>,
        right_width: Option<f32>,
        left_split_ratio: Option<f32>,
        right_split_ratio: Option<f32>,
    ) {
        if let Some(w) = left_width.filter(|v| v.is_finite()) {
            self.left_dock_width = w.clamp(220.0, 360.0);
        }
        if let Some(w) = right_width.filter(|v| v.is_finite()) {
            self.right_dock_width = w.clamp(240.0, 380.0);
        }
        if let Some(r) = left_split_ratio.filter(|v| v.is_finite()) {
            self.left_split_ratio = r.clamp(0.18, 0.82);
        }
        if let Some(r) = right_split_ratio.filter(|v| v.is_finite()) {
            self.right_split_ratio = r.clamp(0.16, 0.78);
        }
    }
}

/// User-saved named workspace layout snapshot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomWorkspacePreset {
    pub name: String,
    pub layout: WorkspaceLayout,
    #[serde(default = "default_true")]
    pub show_left_dock: bool,
    #[serde(default = "default_true")]
    pub show_right_dock: bool,
}

const fn default_pen_button_1() -> PenButtonAction {
    PenButtonAction::Eyedropper
}

const fn default_pen_button_2() -> PenButtonAction {
    PenButtonAction::PanCanvas
}

/// Returns the user-writable configuration & recovery directory for Saier Studio.
#[must_use]
pub fn app_data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("SAIER_APP_DATA_DIR") {
        let p = PathBuf::from(custom);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    #[cfg(target_vendor = "apple")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Saier");
    }
    #[cfg(target_os = "windows")]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("Saier");
    }
    #[cfg(not(any(target_vendor = "apple", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return PathBuf::from(xdg).join("saier");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config").join("saier");
        }
    }
    PathBuf::from(".saier-config")
}

/// Location of the legacy single-file crash-recovery autosave `.saier` project container.
#[must_use]
pub fn autosave_project_path() -> PathBuf {
    app_data_dir().join("autosave.saier")
}

/// Directory storing per-window isolated crash-recovery `.saier` project containers.
#[must_use]
pub fn autosave_dir() -> PathBuf {
    app_data_dir().join("autosaves")
}

/// Default machine-local artist library directory storing custom brushes, swatches, keymap,
/// and stylus settings when no external sync folder is configured.
#[must_use]
pub fn default_local_library_dir() -> PathBuf {
    app_data_dir().join("library")
}

/// Location of the serialized user preferences file.
#[must_use]
pub fn preferences_file_path() -> PathBuf {
    app_data_dir().join("preferences.json")
}

/// Directory where cached PNG thumbnails for recent artworks are stored.
#[must_use]
pub fn recent_thumbnails_dir() -> PathBuf {
    app_data_dir().join("recent_thumbs")
}

/// Directory where downloaded update installers and archives are staged and verified.
#[must_use]
pub fn updates_cache_dir() -> PathBuf {
    app_data_dir().join("updates")
}

/// Directory where on-demand managed Blender installs and bundled bridge zips are stored.
#[must_use]
pub fn blender_install_dir() -> PathBuf {
    app_data_dir().join("blender")
}

/// Directory where user-installed declarative `.saierext` extension packages live.
#[must_use]
pub fn plugins_dir() -> PathBuf {
    app_data_dir().join("plugins")
}

/// Directory where verified first-party on-demand components (e.g. FFmpeg) are installed.
#[must_use]
pub fn components_dir() -> PathBuf {
    app_data_dir().join("components")
}

/// Directory where user custom theme JSON skins live.
#[must_use]
pub fn themes_dir() -> PathBuf {
    app_data_dir().join("themes")
}

fn normalize_recent_path_key(path: &str) -> String {
    let trimmed = path.trim();
    let unprefixed = if let Some(unc) = trimmed
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| trimmed.strip_prefix("//?/UNC/"))
    {
        format!(r"\\{unc}")
    } else if let Some(rest) = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix("//?/"))
    {
        rest.to_owned()
    } else {
        trimmed.to_owned()
    };
    let normalized = unprefixed.replace('\\', "/");
    #[cfg(target_os = "windows")]
    {
        normalized.to_ascii_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        normalized
    }
}

/// Computes a deterministic, filesystem-safe 64-bit FNV-1a hex thumbnail cache key for `path`.
#[must_use]
pub fn recent_thumbnail_key(path: &str) -> String {
    let normalized = normalize_recent_path_key(path);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in normalized.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Returns `true` when two recent artwork path strings refer to the same normalized path.
#[must_use]
pub fn recent_paths_equal(a: &str, b: &str) -> bool {
    normalize_recent_path_key(a) == normalize_recent_path_key(b)
}

/// Metadata for one recently opened or saved artwork displayed in the Welcome Hub & Open Recent menu.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentArtworkEntry {
    pub path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub last_opened_unix_secs: u64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub thumbnail_key: Option<String>,
}

pub(crate) fn fallback_title_from_path(path: &str) -> String {
    let p = Path::new(path);
    p.file_stem()
        .or_else(|| p.file_name())
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_owned()
}

fn prefs_disabled() -> bool {
    std::env::var_os("SAIER_DISABLE_PREFS").is_some()
}

const fn default_true() -> bool {
    true
}

/// Persistent desktop window geometry and maximized state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometryPrefs {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

/// Persistent desktop user preferences (locale, theme, keymap, custom swatches, recent files).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StudioPreferences {
    #[serde(default)]
    pub locale: Option<Locale>,
    #[serde(default)]
    pub theme_id: Option<String>,
    #[serde(default)]
    pub keymap_preset: Option<KeymapPreset>,
    #[serde(default)]
    pub keymap_overrides: Vec<KeymapOverride>,
    #[serde(default)]
    pub user_swatches: Vec<[f32; 4]>,
    #[serde(default)]
    pub recent_files: Vec<String>,
    #[serde(default)]
    pub recent_artworks: Vec<RecentArtworkEntry>,
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default = "default_true")]
    pub show_welcome_on_startup: bool,
    #[serde(default = "default_true")]
    pub show_left_dock: bool,
    #[serde(default = "default_true")]
    pub show_right_dock: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub skipped_update_version: Option<String>,
    #[serde(default)]
    pub pressure_curve: GlobalPressureCurve,
    #[serde(default = "default_pen_button_1")]
    pub pen_button_1: PenButtonAction,
    #[serde(default = "default_pen_button_2")]
    pub pen_button_2: PenButtonAction,
    #[serde(default)]
    pub workspace_layout: WorkspaceLayout,
    #[serde(default)]
    pub custom_workspaces: Vec<CustomWorkspacePreset>,
    #[serde(default)]
    pub active_custom_workspace: Option<String>,
    #[serde(default)]
    pub window_geometry: Option<WindowGeometryPrefs>,
    #[serde(default)]
    pub left_dock_width: Option<f32>,
    #[serde(default)]
    pub right_dock_width: Option<f32>,
    #[serde(default)]
    pub blender_executable_path: Option<String>,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub sync_library_dir: Option<String>,
    #[serde(default)]
    pub library_migrated: bool,
    #[serde(default)]
    pub stylus_backend: StylusBackendPref,
    #[serde(default)]
    pub sai2_compact_brush_panel: bool,
    #[serde(default)]
    pub brush_shelf_tabs: Option<Vec<BrushShelfTabSpec>>,
    #[serde(default)]
    pub brush_shelf_slots: BTreeMap<String, Vec<Option<String>>>,
    #[serde(default)]
    pub color_wheel_style: ColorWheelStyle,
    #[serde(default)]
    pub disabled_plugins: Vec<String>,
    #[serde(default)]
    pub ai_assist: AiAssistPrefs,
}

impl Default for StudioPreferences {
    fn default() -> Self {
        Self {
            locale: None,
            theme_id: None,
            keymap_preset: None,
            keymap_overrides: Vec::new(),
            user_swatches: Vec::new(),
            recent_files: Vec::new(),
            recent_artworks: Vec::new(),
            onboarding_completed: false,
            show_welcome_on_startup: true,
            show_left_dock: true,
            show_right_dock: true,
            auto_check_updates: true,
            skipped_update_version: None,
            pressure_curve: GlobalPressureCurve::default(),
            pen_button_1: PenButtonAction::Eyedropper,
            pen_button_2: PenButtonAction::PanCanvas,
            workspace_layout: WorkspaceLayout::default(),
            custom_workspaces: Vec::new(),
            active_custom_workspace: None,
            window_geometry: None,
            left_dock_width: None,
            right_dock_width: None,
            blender_executable_path: None,
            device_id: None,
            sync_library_dir: None,
            library_migrated: false,
            stylus_backend: StylusBackendPref::Auto,
            sai2_compact_brush_panel: false,
            brush_shelf_tabs: None,
            brush_shelf_slots: BTreeMap::new(),
            color_wheel_style: ColorWheelStyle::default(),
            disabled_plugins: Vec::new(),
            ai_assist: AiAssistPrefs::default(),
        }
    }
}

impl StudioPreferences {
    /// Loads preferences from the OS config directory, returning `Default` if absent or unreadable.
    #[must_use]
    pub fn load() -> Self {
        if prefs_disabled() {
            return Self::default();
        }
        Self::load_from_path(&preferences_file_path())
    }

    /// Loads preferences from an explicit JSON file path (used in tests and recovery).
    #[must_use]
    pub fn load_from_path(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    /// Resolves rich recent artwork entries, migrating legacy `recent_files` when needed.
    #[must_use]
    pub fn resolved_recent_artworks(&self) -> Vec<RecentArtworkEntry> {
        if !self.recent_artworks.is_empty() {
            return self
                .recent_artworks
                .iter()
                .filter(|entry| !entry.path.trim().is_empty())
                .map(|entry| {
                    let mut out = entry.clone();
                    if out.title.trim().is_empty() {
                        out.title = fallback_title_from_path(&out.path);
                    }
                    if out
                        .thumbnail_key
                        .as_deref()
                        .is_none_or(|k| k.trim().is_empty())
                    {
                        out.thumbnail_key = Some(recent_thumbnail_key(&out.path));
                    }
                    out
                })
                .collect();
        }

        self.recent_files
            .iter()
            .filter(|path| !path.trim().is_empty())
            .map(|path| {
                let last_opened_unix_secs = fs::metadata(path)
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                RecentArtworkEntry {
                    path: path.clone(),
                    title: fallback_title_from_path(path),
                    width: 0,
                    height: 0,
                    last_opened_unix_secs,
                    pinned: false,
                    thumbnail_key: Some(recent_thumbnail_key(path)),
                }
            })
            .collect()
    }

    /// Persists preferences to the OS config directory unless `SAIER_DISABLE_PREFS` is set,
    /// returning any I/O error.
    pub fn save_checked(&self) -> std::io::Result<()> {
        if prefs_disabled() {
            return Ok(());
        }
        self.save_to_path(&preferences_file_path())
    }

    /// Persists preferences to the OS config directory unless `SAIER_DISABLE_PREFS` is set.
    pub fn save(&self) {
        let _ = self.save_checked();
    }

    /// Persists preferences atomically to an explicit JSON file path.
    pub fn save_to_path(&self, path: &Path) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        atomic_write_bytes(path, json.as_bytes())
    }
}

struct AtomicTempGuard {
    path: PathBuf,
    armed: bool,
}

impl Drop for AtomicTempGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn same_unix_device(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        match (fs::metadata(a), fs::metadata(b)) {
            (Ok(ma), Ok(mb)) => ma.dev() == mb.dev(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        false
    }
}

fn rename_atomic_with_retry(src: &Path, dest: &Path) -> std::io::Result<()> {
    if !cfg!(windows) {
        return fs::rename(src, dest);
    }
    const BACKOFF_MS: [u64; 5] = [20, 40, 80, 160, 320];
    let mut attempt = 0usize;
    loop {
        match fs::rename(src, dest) {
            Ok(()) => return Ok(()),
            Err(err)
                if attempt < BACKOFF_MS.len() && matches!(err.raw_os_error(), Some(32 | 33)) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(BACKOFF_MS[attempt]));
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

fn sync_parent_dir_best_effort(dir: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = fs::File::open(dir) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Atomically publishes `bytes` to `dest_path` using a machine-local lock and staging directory
/// (same-volume rename on Unix with `CrossesDevices` / Windows sibling copy-swap fallback).
pub(crate) fn atomic_write_bytes(dest_path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let canonical_dest = saier_storage::resolve_canonical_project_path(dest_path)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let dest_parent = canonical_dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dest_parent)?;

    let _write_lock = saier_storage::ProjectWriteLock::try_acquire(&canonical_dest)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    atomic_write_bytes_locked(&canonical_dest, bytes)
}

/// Atomically publishes `bytes` to an already-canonical `canonical_dest` while the caller holds
/// `ProjectWriteLock` on `canonical_dest`.
pub(crate) fn atomic_write_bytes_locked(
    canonical_dest: &Path,
    bytes: &[u8],
) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    let dest_parent = canonical_dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dest_parent)?;

    let existing_perms = fs::metadata(canonical_dest).ok().map(|m| m.permissions());

    let staging_dir = saier_storage::StagedProjectDir::create()
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let stage_file = staging_dir.path().join("payload.tmp");
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&stage_file)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }

    if !cfg!(windows) && same_unix_device(staging_dir.path(), dest_parent) {
        if let Some(ref perms) = existing_perms {
            let _ = fs::set_permissions(&stage_file, perms.clone());
        }
        match fs::rename(&stage_file, canonical_dest) {
            Ok(()) => {
                sync_parent_dir_best_effort(dest_parent);
                return Ok(());
            }
            Err(err) if err.kind() == std::io::ErrorKind::CrossesDevices => {}
            Err(err) => return Err(err),
        }
    }

    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut guard = None;
    let mut swap_file = None;
    for _ in 0..1024 {
        let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = dest_parent.join(format!(".saier-tmp-{pid}-{nanos}-{seq}.tmp"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(f) => {
                guard = Some(AtomicTempGuard {
                    path: candidate,
                    armed: true,
                });
                swap_file = Some(f);
                break;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    let mut guard = guard.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "failed to allocate exclusive atomic swap file",
        )
    })?;
    let mut file = swap_file.expect("swap_file populated with guard");
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);

    if let Some(ref perms) = existing_perms {
        let _ = fs::set_permissions(&guard.path, perms.clone());
    }
    rename_atomic_with_retry(&guard.path, canonical_dest)?;
    guard.armed = false;
    sync_parent_dir_best_effort(dest_parent);
    Ok(())
}

#[cfg(test)]
mod brush_shelf_tests {
    use super::*;

    #[test]
    fn adaptive_columns_and_display_slot_counts() {
        assert_eq!(compute_brush_grid_columns(-10.0), 2);
        assert_eq!(compute_brush_grid_columns(115.0), 2);
        assert_eq!(compute_brush_grid_columns(180.0), 3);
        assert_eq!(compute_brush_grid_columns(216.0), 3);
        assert_eq!(compute_brush_grid_columns(241.0), 4);
        assert_eq!(compute_brush_grid_columns(302.0), 5);
        assert_eq!(compute_brush_grid_columns(363.0), 6);
        assert_eq!(compute_brush_grid_columns(900.0), 6);

        // 0 occupied -> at least 3 rows
        assert_eq!(compute_brush_display_slot_count(0, 3, 128.0, 44.0, 3.0), 9);
        // 8 occupied in 3 cols -> 3 occupied rows + 1 trailing empty row = 4 rows * 3 = 12
        assert_eq!(compute_brush_display_slot_count(8, 3, 128.0, 44.0, 3.0), 12);
        // Large shelf height forces enough empty rows to fill viewport
        assert_eq!(compute_brush_display_slot_count(2, 4, 240.0, 44.0, 3.0), 24);
    }

    #[test]
    fn sparse_slot_resolution_and_operations() {
        let valid = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];

        // Default (no saved layout)
        assert_eq!(
            resolve_brush_tab_slots(None, &valid),
            vec![
                Some("a".to_owned()),
                Some("b".to_owned()),
                Some("c".to_owned())
            ]
        );

        // Preserves internal gaps, clears stale/dup IDs, appends unseen IDs
        let saved = vec![
            Some("b".to_owned()),
            None,
            Some("stale".to_owned()),
            Some("b".to_owned()),
            Some("a".to_owned()),
            None,
            None,
        ];
        assert_eq!(
            resolve_brush_tab_slots(Some(&saved), &valid),
            vec![
                Some("b".to_owned()),
                None,
                None,
                None,
                Some("a".to_owned()),
                Some("c".to_owned()),
            ]
        );

        // Move to empty slot leaves gap; swap occupied swaps in place
        let mut slots = resolve_brush_tab_slots(None, &valid);
        assert!(move_brush_shelf_slot(&mut slots, 0, 5));
        assert_eq!(
            slots,
            vec![
                None,
                Some("b".to_owned()),
                Some("c".to_owned()),
                None,
                None,
                Some("a".to_owned()),
            ]
        );
        assert!(move_brush_shelf_slot(&mut slots, 1, 5));
        assert_eq!(slots[1].as_deref(), Some("a"));
        assert_eq!(slots[5].as_deref(), Some("b"));

        // Insert & remove blank slot
        assert!(insert_blank_brush_slot(&mut slots, 1));
        assert_eq!(slots[1], None);
        assert_eq!(slots[2].as_deref(), Some("a"));
        assert!(remove_blank_brush_slot(&mut slots, 1));
        assert_eq!(slots[1].as_deref(), Some("a"));
        assert!(!remove_blank_brush_slot(&mut slots, 1));

        // Place preset in-place does not shift neighboring slots
        assert!(place_preset_in_brush_slot(&mut slots, "a".to_owned(), 0));
        assert_eq!(slots[0].as_deref(), Some("a"));
        assert_eq!(slots[1], None);
        assert_eq!(slots[2].as_deref(), Some("c"));

        // Compact removes all internal None gaps
        assert!(compact_brush_slots(&mut slots));
        assert_eq!(
            slots,
            vec![
                Some("a".to_owned()),
                Some("c".to_owned()),
                Some("b".to_owned()),
            ]
        );
        assert!(!compact_brush_slots(&mut slots));
    }

    #[test]
    fn preferences_legacy_and_roundtrip_brush_shelf() {
        let legacy: StudioPreferences = serde_json::from_str("{}").unwrap();
        assert!(
            (legacy.workspace_layout.brush_shelf_height - BRUSH_SHELF_HEIGHT_DEFAULT).abs() < 1e-3
        );
        assert!(legacy.brush_shelf_slots.is_empty());

        let mut prefs = StudioPreferences::default();
        prefs.workspace_layout.brush_shelf_height = 999.0;
        assert!(
            (prefs
                .workspace_layout
                .clone()
                .sanitized()
                .brush_shelf_height
                - BRUSH_SHELF_HEIGHT_MAX)
                .abs()
                < 1e-3
        );
        prefs.workspace_layout.brush_shelf_height = 200.0;
        prefs.brush_shelf_slots.insert(
            "classic".to_owned(),
            vec![
                Some("sai_gpen".to_owned()),
                None,
                Some("binary_pen".to_owned()),
            ],
        );
        let json = serde_json::to_string(&prefs).unwrap();
        let loaded: StudioPreferences = serde_json::from_str(&json).unwrap();
        assert!((loaded.workspace_layout.brush_shelf_height - 200.0).abs() < 1e-3);
        assert_eq!(
            loaded.brush_shelf_slots.get("classic"),
            Some(&vec![
                Some("sai_gpen".to_owned()),
                None,
                Some("binary_pen".to_owned())
            ])
        );
        assert!(legacy.brush_shelf_tabs.is_none());
    }

    #[test]
    fn mixed_brush_slot_refs_and_helpers() {
        assert_eq!(
            parse_brush_slot_ref("custom", "abc-123"),
            BrushSlotRef::Custom("abc-123")
        );
        assert_eq!(
            parse_brush_slot_ref("classic", "sai_gpen"),
            BrushSlotRef::Builtin("sai_gpen")
        );
        assert_eq!(
            parse_brush_slot_ref("tab-7", "builtin:sai_gpen"),
            BrushSlotRef::Builtin("sai_gpen")
        );
        assert_eq!(
            parse_brush_slot_ref("classic", "custom:abc-123"),
            BrushSlotRef::Custom("abc-123")
        );
        assert_eq!(
            parse_brush_slot_ref("tab-7", "unknown-custom-id"),
            BrushSlotRef::Custom("unknown-custom-id")
        );
        assert_eq!(
            canonical_brush_ref_key("classic", "sai_gpen"),
            "builtin:sai_gpen"
        );
        assert_eq!(
            canonical_brush_ref_key("custom", "abc-123"),
            "custom:abc-123"
        );

        let valid_custom: std::collections::BTreeSet<&str> = ["c1", "c2"].into_iter().collect();
        let saved = vec![
            Some("builtin:sai_gpen".to_owned()),
            None,
            Some("custom:c1".to_owned()),
            Some("custom:missing".to_owned()),
            Some("builtin:nonexistent".to_owned()),
        ];
        let resolved =
            resolve_mixed_brush_tab_slots("tab-7", Some(&saved), &[], &valid_custom, false);
        assert_eq!(
            resolved,
            vec![
                Some("builtin:sai_gpen".to_owned()),
                None,
                Some("custom:c1".to_owned()),
            ]
        );

        let mut slots = vec![Some("builtin:sai_gpen".to_owned()), None];
        // Append preserves intentional blank gaps and pushes at the end
        assert!(add_brush_ref_to_slots(
            "tab-7",
            &mut slots,
            "custom:c1".to_owned(),
            None
        ));
        assert_eq!(slots[1], None);
        assert_eq!(slots[2].as_deref(), Some("custom:c1"));
        // Duplicate append is a no-op
        assert!(!add_brush_ref_to_slots(
            "tab-7",
            &mut slots,
            "custom:c1".to_owned(),
            None
        ));
        // Explicit placement at blank slot
        assert!(add_brush_ref_to_slots(
            "tab-7",
            &mut slots,
            "builtin:binary_pen".to_owned(),
            Some(4)
        ));
        assert_eq!(slots[1], None);
        assert_eq!(slots[3], None);
        assert_eq!(slots[4].as_deref(), Some("builtin:binary_pen"));

        // Remove leaves blank and trims trailing Nones
        assert!(remove_brush_from_slots(&mut slots, 2));
        assert_eq!(slots[2], None);
        assert!(remove_brush_from_slots(&mut slots, 4));
        assert_eq!(slots, vec![Some("builtin:sai_gpen".to_owned())]);
        assert!(!remove_brush_from_slots(&mut slots, 5));
        assert!(remove_brush_from_slots(&mut slots, 0));
        assert!(slots.is_empty());
    }
}
