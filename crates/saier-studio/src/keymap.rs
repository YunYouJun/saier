use serde::{Deserialize, Serialize};

/// UI-framework-independent key identifier for Studio shortcut bindings.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyCodeName {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Num0,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    F5,
    F6,
    LeftBracket,
    RightBracket,
    Tab,
    Enter,
    Escape,
    Backspace,
    Delete,
    Space,
    Equals,
    Minus,
}

impl KeyCodeName {
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
            Self::F => "F",
            Self::G => "G",
            Self::H => "H",
            Self::I => "I",
            Self::J => "J",
            Self::K => "K",
            Self::L => "L",
            Self::M => "M",
            Self::N => "N",
            Self::O => "O",
            Self::P => "P",
            Self::Q => "Q",
            Self::R => "R",
            Self::S => "S",
            Self::T => "T",
            Self::U => "U",
            Self::V => "V",
            Self::W => "W",
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Num0 => "0",
            Self::Num1 => "1",
            Self::Num2 => "2",
            Self::Num3 => "3",
            Self::Num4 => "4",
            Self::Num5 => "5",
            Self::Num6 => "6",
            Self::Num7 => "7",
            Self::Num8 => "8",
            Self::Num9 => "9",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::LeftBracket => "[",
            Self::RightBracket => "]",
            Self::Tab => "Tab",
            Self::Enter => "Enter",
            Self::Escape => "Esc",
            Self::Backspace => "Backspace",
            Self::Delete => "Del",
            Self::Space => "Space",
            Self::Equals => "+",
            Self::Minus => "-",
        }
    }
}

/// Platform-normalized key chord (`cmd_or_ctrl` covers macOS Command and Windows/Linux Ctrl).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyChord {
    pub code: KeyCodeName,
    pub cmd_or_ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl KeyChord {
    #[must_use]
    pub const fn plain(code: KeyCodeName) -> Self {
        Self {
            code,
            cmd_or_ctrl: false,
            shift: false,
            alt: false,
        }
    }

    #[must_use]
    pub const fn cmd(code: KeyCodeName) -> Self {
        Self {
            code,
            cmd_or_ctrl: true,
            shift: false,
            alt: false,
        }
    }

    #[must_use]
    pub const fn cmd_shift(code: KeyCodeName) -> Self {
        Self {
            code,
            cmd_or_ctrl: true,
            shift: true,
            alt: false,
        }
    }

    #[must_use]
    pub fn display_label(&self) -> String {
        let mut s = String::new();
        if self.cmd_or_ctrl {
            s.push_str("⌘/");
        }
        if self.alt {
            s.push('⌥');
        }
        if self.shift {
            s.push('⇧');
        }
        s.push_str(self.code.short_label());
        s
    }
}

/// Built-in migration keymap presets for popular digital painting apps.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeymapPreset {
    #[default]
    SaierDefault,
    Sai2,
    Csp,
    Photoshop,
}

impl KeymapPreset {
    pub const ALL: [Self; 4] = [Self::SaierDefault, Self::Sai2, Self::Csp, Self::Photoshop];

    #[must_use]
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::SaierDefault => "默认 (云绘)",
            Self::Sai2 => "SAI2 习惯",
            Self::Csp => "CSP 习惯",
            Self::Photoshop => "Photoshop 习惯",
        }
    }

    #[must_use]
    pub const fn label_en(self) -> &'static str {
        match self {
            Self::SaierDefault => "Saier Default",
            Self::Sai2 => "SAI2",
            Self::Csp => "CSP",
            Self::Photoshop => "Photoshop",
        }
    }
}

/// Bindable commands dispatched from keyboard input into [`crate::controller::StudioController`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyCommand {
    ToolPen,
    ToolBinaryPen,
    ToolPencil,
    ToolMarker,
    ToolWatercolor,
    ToolAirbrush,
    ToolSmudge,
    ToolLiquify,
    ToolEraser,
    ToolFloodFill,
    ToolVectorEraser,
    ToolVectorCurve,
    ToolVectorEdit,
    ToolVectorPressure,
    ToolGradient,
    ToolText,
    ToolEyedropper,
    ToolSelectRect,
    ToolSelectLasso,
    ToolMagicWand,
    ToolSelectionPen,
    ToolSelectionEraser,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    DuplicateLayer,
    ClearActiveLayer,
    SaveProject,
    LoadProject,
    ExportPsd,
    ResetView,
    ToggleFlipHorizontal,
    ResetRotation,
    SwapColors,
    ToggleTransparentColor,
    BrushSizeDown,
    BrushSizeUp,
    ToggleImmersive,
    ToggleLeftDock,
    ToggleRightDock,
    SelectAll,
    Deselect,
    InvertSelection,
    FreeTransform,
    ConfirmModal,
    CancelModal,
    ToggleTheme,
}

impl KeyCommand {
    #[must_use]
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::ToolPen => "工具: 勾线笔",
            Self::ToolBinaryPen => "工具: 二值笔",
            Self::ToolPencil => "工具: 铅笔",
            Self::ToolMarker => "工具: 马克笔",
            Self::ToolWatercolor => "工具: 水彩笔",
            Self::ToolAirbrush => "工具: 喷枪",
            Self::ToolSmudge => "工具: 涂抹",
            Self::ToolLiquify => "工具: 液化",
            Self::ToolEraser => "工具: 橡皮",
            Self::ToolFloodFill => "工具: 油漆桶",
            Self::ToolVectorEraser => "工具: 矢擦",
            Self::ToolVectorCurve => "工具: 矢量曲线",
            Self::ToolVectorEdit => "工具: 锚点编辑",
            Self::ToolVectorPressure => "工具: 矢量笔压",
            Self::ToolGradient => "工具: 渐变",
            Self::ToolText => "工具: 文字",
            Self::ToolEyedropper => "工具: 吸管",
            Self::ToolSelectRect => "工具: 矩形选区",
            Self::ToolSelectLasso => "工具: 套索",
            Self::ToolMagicWand => "工具: 魔棒",
            Self::ToolSelectionPen => "工具: 选区笔",
            Self::ToolSelectionEraser => "工具: 选区擦",
            Self::Undo => "撤回",
            Self::Redo => "重做",
            Self::Copy => "复制选区/图层",
            Self::Cut => "剪切选区",
            Self::Paste => "粘贴为新图层",
            Self::DuplicateLayer => "复制当前图层",
            Self::ClearActiveLayer => "清除当前图层/选区",
            Self::SaveProject => "保存工程 (.saier)",
            Self::LoadProject => "打开工程 (.saier)",
            Self::ExportPsd => "导出 PSD",
            Self::ResetView => "视图复位",
            Self::ToggleFlipHorizontal => "画布水平镜像",
            Self::ResetRotation => "画布旋转归零",
            Self::SwapColors => "交换前/背景色",
            Self::ToggleTransparentColor => "透明色/画笔切换",
            Self::BrushSizeDown => "减小笔径",
            Self::BrushSizeUp => "增大笔径",
            Self::ToggleImmersive => "纯净模式",
            Self::ToggleLeftDock => "折叠/展开左栏",
            Self::ToggleRightDock => "折叠/展开右栏",
            Self::SelectAll => "全选",
            Self::Deselect => "取消选区",
            Self::InvertSelection => "反选",
            Self::FreeTransform => "自由变换",
            Self::ConfirmModal => "确认变换/提案",
            Self::CancelModal => "取消变换/选区/弹窗",
            Self::ToggleTheme => "切换亮/暗主题",
        }
    }

    #[must_use]
    pub const fn label_en(self) -> &'static str {
        match self {
            Self::ToolPen => "Tool: Pen",
            Self::ToolBinaryPen => "Tool: Binary Pen",
            Self::ToolPencil => "Tool: Pencil",
            Self::ToolMarker => "Tool: Marker",
            Self::ToolWatercolor => "Tool: Watercolor",
            Self::ToolAirbrush => "Tool: Airbrush",
            Self::ToolSmudge => "Tool: Smudge",
            Self::ToolLiquify => "Tool: Liquify",
            Self::ToolEraser => "Tool: Eraser",
            Self::ToolFloodFill => "Tool: Paint Bucket",
            Self::ToolVectorEraser => "Tool: Vector Eraser",
            Self::ToolVectorCurve => "Tool: Vector Curve",
            Self::ToolVectorEdit => "Tool: Vector Anchor Edit",
            Self::ToolVectorPressure => "Tool: Vector Weight Edit",
            Self::ToolGradient => "Tool: Gradient",
            Self::ToolText => "Tool: Text",
            Self::ToolEyedropper => "Tool: Eyedropper",
            Self::ToolSelectRect => "Tool: Rect Select",
            Self::ToolSelectLasso => "Tool: Lasso Select",
            Self::ToolMagicWand => "Tool: Magic Wand",
            Self::ToolSelectionPen => "Tool: Selection Pen",
            Self::ToolSelectionEraser => "Tool: Selection Eraser",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Copy => "Copy Selection / Layer",
            Self::Cut => "Cut Selection",
            Self::Paste => "Paste as New Layer",
            Self::DuplicateLayer => "Duplicate Active Layer",
            Self::ClearActiveLayer => "Clear Layer / Selection",
            Self::SaveProject => "Save Project (.saier)",
            Self::LoadProject => "Open Project (.saier)",
            Self::ExportPsd => "Export PSD",
            Self::ResetView => "Reset View",
            Self::ToggleFlipHorizontal => "Flip Canvas Horizontal",
            Self::ResetRotation => "Reset Canvas Rotation",
            Self::SwapColors => "Swap FG / BG Colors",
            Self::ToggleTransparentColor => "Transparent Color Erase",
            Self::BrushSizeDown => "Decrease Brush Size",
            Self::BrushSizeUp => "Increase Brush Size",
            Self::ToggleImmersive => "Immersive Canvas Mode",
            Self::ToggleLeftDock => "Toggle Left Dock",
            Self::ToggleRightDock => "Toggle Right Dock",
            Self::SelectAll => "Select All",
            Self::Deselect => "Deselect",
            Self::InvertSelection => "Invert Selection",
            Self::FreeTransform => "Free Transform",
            Self::ConfirmModal => "Confirm Transform / Proposal",
            Self::CancelModal => "Cancel Transform / Selection / Popover",
            Self::ToggleTheme => "Toggle Light / Dark Theme",
        }
    }
}

/// Configurable shortcut registry supporting preset migration & per-command rebinding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeymapRegistry {
    preset: KeymapPreset,
    bindings: Vec<(KeyChord, KeyCommand)>,
}

impl Default for KeymapRegistry {
    fn default() -> Self {
        Self::from_preset(KeymapPreset::SaierDefault)
    }
}

impl KeymapRegistry {
    #[must_use]
    pub const fn preset(&self) -> KeymapPreset {
        self.preset
    }

    #[must_use]
    pub fn from_preset(preset: KeymapPreset) -> Self {
        let mut bindings = vec![
            // Shared editing & view chords
            (KeyChord::cmd(KeyCodeName::Z), KeyCommand::Undo),
            (KeyChord::cmd_shift(KeyCodeName::Z), KeyCommand::Redo),
            (KeyChord::cmd(KeyCodeName::Y), KeyCommand::Redo),
            (KeyChord::cmd(KeyCodeName::C), KeyCommand::Copy),
            (KeyChord::cmd(KeyCodeName::X), KeyCommand::Cut),
            (KeyChord::cmd(KeyCodeName::V), KeyCommand::Paste),
            (KeyChord::cmd(KeyCodeName::J), KeyCommand::DuplicateLayer),
            (KeyChord::cmd(KeyCodeName::S), KeyCommand::SaveProject),
            (KeyChord::cmd(KeyCodeName::O), KeyCommand::LoadProject),
            (KeyChord::cmd(KeyCodeName::Num0), KeyCommand::ResetView),
            (KeyChord::cmd(KeyCodeName::A), KeyCommand::SelectAll),
            (KeyChord::cmd(KeyCodeName::D), KeyCommand::Deselect),
            (
                KeyChord::cmd_shift(KeyCodeName::I),
                KeyCommand::InvertSelection,
            ),
            (KeyChord::cmd(KeyCodeName::T), KeyCommand::FreeTransform),
            (
                KeyChord::plain(KeyCodeName::Delete),
                KeyCommand::ClearActiveLayer,
            ),
            (
                KeyChord::plain(KeyCodeName::Backspace),
                KeyCommand::ClearActiveLayer,
            ),
            (
                KeyChord::plain(KeyCodeName::Enter),
                KeyCommand::ConfirmModal,
            ),
            (
                KeyChord::plain(KeyCodeName::Escape),
                KeyCommand::CancelModal,
            ),
            (
                KeyChord::plain(KeyCodeName::Tab),
                KeyCommand::ToggleImmersive,
            ),
            (KeyChord::plain(KeyCodeName::F5), KeyCommand::ToggleLeftDock),
            (
                KeyChord::plain(KeyCodeName::F6),
                KeyCommand::ToggleRightDock,
            ),
            (
                KeyChord::plain(KeyCodeName::LeftBracket),
                KeyCommand::BrushSizeDown,
            ),
            (
                KeyChord::plain(KeyCodeName::RightBracket),
                KeyCommand::BrushSizeUp,
            ),
            (
                KeyChord::plain(KeyCodeName::H),
                KeyCommand::ToggleFlipHorizontal,
            ),
            (KeyChord::plain(KeyCodeName::R), KeyCommand::ResetRotation),
            (KeyChord::plain(KeyCodeName::X), KeyCommand::SwapColors),
            (
                KeyChord::plain(KeyCodeName::C),
                KeyCommand::ToggleTransparentColor,
            ),
        ];

        match preset {
            KeymapPreset::SaierDefault => {
                bindings.extend([
                    (KeyChord::plain(KeyCodeName::B), KeyCommand::ToolPen),
                    (KeyChord::plain(KeyCodeName::N), KeyCommand::ToolPencil),
                    (KeyChord::plain(KeyCodeName::M), KeyCommand::ToolMarker),
                    (KeyChord::plain(KeyCodeName::W), KeyCommand::ToolWatercolor),
                    (KeyChord::plain(KeyCodeName::A), KeyCommand::ToolAirbrush),
                    (KeyChord::plain(KeyCodeName::S), KeyCommand::ToolSmudge),
                    (KeyChord::plain(KeyCodeName::E), KeyCommand::ToolEraser),
                    (KeyChord::plain(KeyCodeName::G), KeyCommand::ToolFloodFill),
                    (
                        KeyChord::plain(KeyCodeName::V),
                        KeyCommand::ToolVectorEraser,
                    ),
                    (KeyChord::plain(KeyCodeName::O), KeyCommand::ToolVectorCurve),
                    (KeyChord::plain(KeyCodeName::K), KeyCommand::ToolVectorEdit),
                    (
                        KeyChord::plain(KeyCodeName::P),
                        KeyCommand::ToolVectorPressure,
                    ),
                    (KeyChord::plain(KeyCodeName::T), KeyCommand::ToolText),
                    (KeyChord::plain(KeyCodeName::I), KeyCommand::ToolEyedropper),
                    (KeyChord::plain(KeyCodeName::U), KeyCommand::ToolSelectRect),
                    (KeyChord::plain(KeyCodeName::Q), KeyCommand::ToolSelectLasso),
                    (KeyChord::plain(KeyCodeName::F), KeyCommand::ToolMagicWand),
                    (KeyChord::plain(KeyCodeName::L), KeyCommand::ToggleRightDock),
                ]);
            }
            KeymapPreset::Sai2 => {
                bindings.extend([
                    (KeyChord::plain(KeyCodeName::B), KeyCommand::ToolPen),
                    (KeyChord::plain(KeyCodeName::N), KeyCommand::ToolPencil),
                    (KeyChord::plain(KeyCodeName::V), KeyCommand::ToolMarker),
                    (KeyChord::plain(KeyCodeName::W), KeyCommand::ToolWatercolor),
                    (KeyChord::plain(KeyCodeName::A), KeyCommand::ToolAirbrush),
                    (KeyChord::plain(KeyCodeName::S), KeyCommand::ToolSmudge),
                    (KeyChord::plain(KeyCodeName::E), KeyCommand::ToolEraser),
                    (KeyChord::plain(KeyCodeName::G), KeyCommand::ToolFloodFill),
                    (KeyChord::plain(KeyCodeName::I), KeyCommand::ToolEyedropper),
                    (KeyChord::plain(KeyCodeName::M), KeyCommand::ToolSelectRect),
                    (KeyChord::plain(KeyCodeName::L), KeyCommand::ToolSelectLasso),
                    (KeyChord::plain(KeyCodeName::F), KeyCommand::ToolMagicWand),
                    // Famous SAI single-key Deselect (`D`)
                    (KeyChord::plain(KeyCodeName::D), KeyCommand::Deselect),
                ]);
            }
            KeymapPreset::Csp => {
                bindings.extend([
                    (KeyChord::plain(KeyCodeName::P), KeyCommand::ToolPen),
                    (KeyChord::plain(KeyCodeName::N), KeyCommand::ToolPencil),
                    (KeyChord::plain(KeyCodeName::B), KeyCommand::ToolWatercolor),
                    (KeyChord::plain(KeyCodeName::J), KeyCommand::ToolSmudge),
                    (KeyChord::plain(KeyCodeName::E), KeyCommand::ToolEraser),
                    (KeyChord::plain(KeyCodeName::G), KeyCommand::ToolFloodFill),
                    (KeyChord::plain(KeyCodeName::I), KeyCommand::ToolEyedropper),
                    (KeyChord::plain(KeyCodeName::M), KeyCommand::ToolSelectRect),
                    (KeyChord::plain(KeyCodeName::L), KeyCommand::ToolSelectLasso),
                    (KeyChord::plain(KeyCodeName::W), KeyCommand::ToolMagicWand),
                ]);
            }
            KeymapPreset::Photoshop => {
                bindings.extend([
                    (KeyChord::plain(KeyCodeName::B), KeyCommand::ToolPen),
                    (KeyChord::plain(KeyCodeName::E), KeyCommand::ToolEraser),
                    (KeyChord::plain(KeyCodeName::G), KeyCommand::ToolFloodFill),
                    (KeyChord::plain(KeyCodeName::I), KeyCommand::ToolEyedropper),
                    (KeyChord::plain(KeyCodeName::M), KeyCommand::ToolSelectRect),
                    (KeyChord::plain(KeyCodeName::L), KeyCommand::ToolSelectLasso),
                    (KeyChord::plain(KeyCodeName::W), KeyCommand::ToolMagicWand),
                ]);
            }
        }

        Self { preset, bindings }
    }

    #[must_use]
    pub fn resolve(&self, chord: KeyChord) -> Option<KeyCommand> {
        self.bindings
            .iter()
            .rev()
            .find(|(c, _)| *c == chord)
            .map(|(_, cmd)| *cmd)
    }

    #[must_use]
    pub fn shortcut_for(&self, cmd: KeyCommand) -> Option<String> {
        self.bindings
            .iter()
            .find(|(_, c)| *c == cmd)
            .map(|(chord, _)| chord.display_label())
    }

    /// Rebinds `cmd` to `chord`, removing conflicting bindings for either side.
    pub fn rebind(&mut self, cmd: KeyCommand, chord: KeyChord) {
        self.bindings.retain(|(existing_chord, existing_cmd)| {
            *existing_chord != chord && *existing_cmd != cmd
        });
        self.bindings.push((chord, cmd));
    }

    /// Returns human-readable `(shortcut_badge, command_label)` pairs for UI inspection.
    #[must_use]
    pub fn bindings_summary(&self) -> Vec<(String, &'static str)> {
        self.bindings
            .iter()
            .map(|(chord, cmd)| (chord.display_label(), cmd.label_zh()))
            .collect()
    }

    /// Returns `(shortcut_badge, KeyCommand)` pairs for localized UI rendering.
    #[must_use]
    pub fn bindings_with_commands(&self) -> Vec<(String, KeyCommand)> {
        self.bindings
            .iter()
            .map(|(chord, cmd)| (chord.display_label(), *cmd))
            .collect()
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}
