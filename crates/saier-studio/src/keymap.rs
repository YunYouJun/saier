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
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    LeftBracket,
    RightBracket,
    Comma,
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
            Self::F1 => "F1",
            Self::F2 => "F2",
            Self::F3 => "F3",
            Self::F4 => "F4",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::F7 => "F7",
            Self::F8 => "F8",
            Self::F9 => "F9",
            Self::F10 => "F10",
            Self::F11 => "F11",
            Self::F12 => "F12",
            Self::LeftBracket => "[",
            Self::RightBracket => "]",
            Self::Comma => ",",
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
    pub const fn cmd_alt(code: KeyCodeName) -> Self {
        Self {
            code,
            cmd_or_ctrl: true,
            shift: false,
            alt: true,
        }
    }

    #[must_use]
    pub const fn alt(code: KeyCodeName) -> Self {
        Self {
            code,
            cmd_or_ctrl: false,
            shift: false,
            alt: true,
        }
    }

    #[must_use]
    pub const fn shift(code: KeyCodeName) -> Self {
        Self {
            code,
            cmd_or_ctrl: false,
            shift: true,
            alt: false,
        }
    }

    #[must_use]
    pub fn display_label_for_os(&self, is_macos: bool) -> String {
        let mut s = String::new();
        if is_macos {
            if self.cmd_or_ctrl {
                s.push('⌘');
            }
            if self.alt {
                s.push('⌥');
            }
            if self.shift {
                s.push('⇧');
            }
            let key = match self.code {
                KeyCodeName::Backspace => "⌫",
                KeyCodeName::Delete => "⌦",
                KeyCodeName::Enter => "⏎",
                _ => self.code.short_label(),
            };
            s.push_str(key);
        } else {
            if self.cmd_or_ctrl {
                s.push_str("Ctrl+");
            }
            if self.alt {
                s.push_str("Alt+");
            }
            if self.shift {
                s.push_str("Shift+");
            }
            s.push_str(self.code.short_label());
        }
        s
    }

    #[must_use]
    pub fn display_label(&self) -> String {
        self.display_label_for_os(cfg!(target_os = "macos"))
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

/// Logical category grouping for shortcut browsing and menu organization.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyCommandCategory {
    File,
    Edit,
    Layer,
    Selection,
    View,
    Tools,
    Workspace,
}

impl KeyCommandCategory {
    pub const ALL: [Self; 7] = [
        Self::File,
        Self::Edit,
        Self::Layer,
        Self::Selection,
        Self::View,
        Self::Tools,
        Self::Workspace,
    ];

    #[must_use]
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::File => "文件",
            Self::Edit => "编辑与颜色",
            Self::Layer => "图层",
            Self::Selection => "选区与滤镜",
            Self::View => "视图",
            Self::Tools => "绘图工具",
            Self::Workspace => "工作区",
        }
    }

    #[must_use]
    pub const fn label_en(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit & Color",
            Self::Layer => "Layer",
            Self::Selection => "Selection & Filter",
            Self::View => "View",
            Self::Tools => "Tools",
            Self::Workspace => "Workspace",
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
    ToolBlur,
    ToolLiquify,
    ToolEraser,
    ToolFloodFill,
    ToolLassoFill,
    ToolVectorEraser,
    ToolVectorCurve,
    ToolVectorLine,
    ToolVectorEdit,
    ToolVectorPressure,
    ToolGradient,
    ToolText,
    ToolEyedropper,
    ToolSelectRect,
    ToolSelectEllipse,
    ToolSelectLasso,
    ToolMagicWand,
    ToolSelectionPen,
    ToolSelectionEraser,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    NewRasterLayer,
    DuplicateLayer,
    MergeLayerDown,
    ClearActiveLayer,
    NewDocument,
    CloseTab,
    SaveProject,
    LoadProject,
    ExportPsd,
    ResetView,
    ZoomIn,
    ZoomOut,
    ZoomActualPixels,
    ToggleFlipHorizontal,
    ResetRotation,
    ToggleGrid,
    SwapColors,
    ToggleTransparentColor,
    BrushSizeDown,
    BrushSizeUp,
    ToggleImmersive,
    ToggleLeftDock,
    ToggleRightDock,
    ToggleReferenceWindow,
    ToggleAnimationTimeline,
    OpenShortcuts,
    SelectAll,
    Deselect,
    InvertSelection,
    InvertColors,
    FreeTransform,
    ConfirmModal,
    CancelModal,
    ToggleTheme,
}

impl KeyCommand {
    pub const ALL: &'static [Self] = &[
        // File
        Self::NewDocument,
        Self::LoadProject,
        Self::SaveProject,
        Self::ExportPsd,
        Self::CloseTab,
        // Edit & Color
        Self::Undo,
        Self::Redo,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::ClearActiveLayer,
        Self::FreeTransform,
        Self::SwapColors,
        Self::ToggleTransparentColor,
        Self::BrushSizeDown,
        Self::BrushSizeUp,
        // Layer
        Self::NewRasterLayer,
        Self::DuplicateLayer,
        Self::MergeLayerDown,
        // Selection & Filter
        Self::SelectAll,
        Self::Deselect,
        Self::InvertSelection,
        Self::InvertColors,
        // View
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ZoomActualPixels,
        Self::ResetView,
        Self::ToggleFlipHorizontal,
        Self::ResetRotation,
        Self::ToggleGrid,
        // Workspace
        Self::ToggleImmersive,
        Self::ToggleLeftDock,
        Self::ToggleRightDock,
        Self::ToggleReferenceWindow,
        Self::ToggleAnimationTimeline,
        Self::OpenShortcuts,
        Self::ToggleTheme,
        Self::ConfirmModal,
        Self::CancelModal,
        // Tools
        Self::ToolPen,
        Self::ToolBinaryPen,
        Self::ToolPencil,
        Self::ToolMarker,
        Self::ToolWatercolor,
        Self::ToolAirbrush,
        Self::ToolSmudge,
        Self::ToolBlur,
        Self::ToolLiquify,
        Self::ToolEraser,
        Self::ToolFloodFill,
        Self::ToolLassoFill,
        Self::ToolVectorEraser,
        Self::ToolVectorCurve,
        Self::ToolVectorLine,
        Self::ToolVectorEdit,
        Self::ToolVectorPressure,
        Self::ToolGradient,
        Self::ToolText,
        Self::ToolEyedropper,
        Self::ToolSelectRect,
        Self::ToolSelectEllipse,
        Self::ToolSelectLasso,
        Self::ToolMagicWand,
        Self::ToolSelectionPen,
        Self::ToolSelectionEraser,
    ];

    #[must_use]
    pub const fn category(self) -> KeyCommandCategory {
        match self {
            Self::NewDocument
            | Self::LoadProject
            | Self::SaveProject
            | Self::ExportPsd
            | Self::CloseTab => KeyCommandCategory::File,
            Self::Undo
            | Self::Redo
            | Self::Copy
            | Self::Cut
            | Self::Paste
            | Self::ClearActiveLayer
            | Self::FreeTransform
            | Self::SwapColors
            | Self::ToggleTransparentColor
            | Self::BrushSizeDown
            | Self::BrushSizeUp => KeyCommandCategory::Edit,
            Self::NewRasterLayer | Self::DuplicateLayer | Self::MergeLayerDown => {
                KeyCommandCategory::Layer
            }
            Self::SelectAll | Self::Deselect | Self::InvertSelection | Self::InvertColors => {
                KeyCommandCategory::Selection
            }
            Self::ResetView
            | Self::ZoomIn
            | Self::ZoomOut
            | Self::ZoomActualPixels
            | Self::ToggleFlipHorizontal
            | Self::ResetRotation
            | Self::ToggleGrid => KeyCommandCategory::View,
            Self::ToggleImmersive
            | Self::ToggleLeftDock
            | Self::ToggleRightDock
            | Self::ToggleReferenceWindow
            | Self::ToggleAnimationTimeline
            | Self::OpenShortcuts
            | Self::ToggleTheme
            | Self::ConfirmModal
            | Self::CancelModal => KeyCommandCategory::Workspace,
            Self::ToolPen
            | Self::ToolBinaryPen
            | Self::ToolPencil
            | Self::ToolMarker
            | Self::ToolWatercolor
            | Self::ToolAirbrush
            | Self::ToolSmudge
            | Self::ToolBlur
            | Self::ToolLiquify
            | Self::ToolEraser
            | Self::ToolFloodFill
            | Self::ToolLassoFill
            | Self::ToolVectorEraser
            | Self::ToolVectorCurve
            | Self::ToolVectorLine
            | Self::ToolVectorEdit
            | Self::ToolVectorPressure
            | Self::ToolGradient
            | Self::ToolText
            | Self::ToolEyedropper
            | Self::ToolSelectRect
            | Self::ToolSelectEllipse
            | Self::ToolSelectLasso
            | Self::ToolMagicWand
            | Self::ToolSelectionPen
            | Self::ToolSelectionEraser => KeyCommandCategory::Tools,
        }
    }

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
            Self::ToolBlur => "工具: 模糊笔",
            Self::ToolLiquify => "工具: 液化",
            Self::ToolEraser => "工具: 橡皮",
            Self::ToolFloodFill => "工具: 油漆桶",
            Self::ToolLassoFill => "工具: 套索填色",
            Self::ToolVectorEraser => "工具: 矢擦",
            Self::ToolVectorCurve => "工具: 矢量曲线",
            Self::ToolVectorLine => "工具: 矢量折线",
            Self::ToolVectorEdit => "工具: 锚点编辑",
            Self::ToolVectorPressure => "工具: 矢量笔压",
            Self::ToolGradient => "工具: 渐变",
            Self::ToolText => "工具: 文字",
            Self::ToolEyedropper => "工具: 吸管",
            Self::ToolSelectRect => "工具: 矩形选区",
            Self::ToolSelectEllipse => "工具: 椭圆选区",
            Self::ToolSelectLasso => "工具: 套索",
            Self::ToolMagicWand => "工具: 魔棒",
            Self::ToolSelectionPen => "工具: 选区笔",
            Self::ToolSelectionEraser => "工具: 选区擦",
            Self::Undo => "撤回",
            Self::Redo => "重做",
            Self::Copy => "复制选区/图层",
            Self::Cut => "剪切选区",
            Self::Paste => "粘贴为新图层",
            Self::NewRasterLayer => "新建栅格图层",
            Self::DuplicateLayer => "复制当前图层",
            Self::MergeLayerDown => "向下合并图层",
            Self::ClearActiveLayer => "清除当前图层/选区",
            Self::NewDocument => "新建画布标签页",
            Self::CloseTab => "关闭当前标签页",
            Self::SaveProject => "保存工程 (.saier)",
            Self::LoadProject => "打开工程 (.saier)",
            Self::ExportPsd => "导出 PSD",
            Self::ResetView => "视图复位",
            Self::ZoomIn => "放大视图",
            Self::ZoomOut => "缩小视图",
            Self::ZoomActualPixels => "100% 实际像素",
            Self::ToggleFlipHorizontal => "画布水平镜像",
            Self::ResetRotation => "画布旋转归零",
            Self::ToggleGrid => "切换参考网格",
            Self::SwapColors => "交换前/背景色",
            Self::ToggleTransparentColor => "透明色/画笔切换",
            Self::BrushSizeDown => "减小笔径",
            Self::BrushSizeUp => "增大笔径",
            Self::ToggleImmersive => "纯净模式",
            Self::ToggleLeftDock => "折叠/展开左栏",
            Self::ToggleRightDock => "折叠/展开右栏",
            Self::ToggleReferenceWindow => "参考图浮窗",
            Self::ToggleAnimationTimeline => "逐帧动画时间轴",
            Self::OpenShortcuts => "键盘快捷键设置",
            Self::SelectAll => "全选",
            Self::Deselect => "取消选区",
            Self::InvertSelection => "反选",
            Self::InvertColors => "滤镜: 图像反相",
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
            Self::ToolBlur => "Tool: Blur",
            Self::ToolLiquify => "Tool: Liquify",
            Self::ToolEraser => "Tool: Eraser",
            Self::ToolFloodFill => "Tool: Paint Bucket",
            Self::ToolLassoFill => "Tool: Lasso Fill",
            Self::ToolVectorEraser => "Tool: Vector Eraser",
            Self::ToolVectorCurve => "Tool: Vector Curve",
            Self::ToolVectorLine => "Tool: Vector Line",
            Self::ToolVectorEdit => "Tool: Vector Anchor Edit",
            Self::ToolVectorPressure => "Tool: Vector Weight Edit",
            Self::ToolGradient => "Tool: Gradient",
            Self::ToolText => "Tool: Text",
            Self::ToolEyedropper => "Tool: Eyedropper",
            Self::ToolSelectRect => "Tool: Rect Select",
            Self::ToolSelectEllipse => "Tool: Ellipse Select",
            Self::ToolSelectLasso => "Tool: Lasso Select",
            Self::ToolMagicWand => "Tool: Magic Wand",
            Self::ToolSelectionPen => "Tool: Selection Pen",
            Self::ToolSelectionEraser => "Tool: Selection Eraser",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Copy => "Copy Selection / Layer",
            Self::Cut => "Cut Selection",
            Self::Paste => "Paste as New Layer",
            Self::NewRasterLayer => "New Raster Layer",
            Self::DuplicateLayer => "Duplicate Active Layer",
            Self::MergeLayerDown => "Merge Layer Down",
            Self::ClearActiveLayer => "Clear Layer / Selection",
            Self::NewDocument => "New Canvas Tab",
            Self::CloseTab => "Close Active Tab",
            Self::SaveProject => "Save Project (.saier)",
            Self::LoadProject => "Open Project (.saier)",
            Self::ExportPsd => "Export PSD",
            Self::ResetView => "Reset View",
            Self::ZoomIn => "Zoom In",
            Self::ZoomOut => "Zoom Out",
            Self::ZoomActualPixels => "Actual Pixels (100%)",
            Self::ToggleFlipHorizontal => "Flip Canvas Horizontal",
            Self::ResetRotation => "Reset Canvas Rotation",
            Self::ToggleGrid => "Toggle Reference Grid",
            Self::SwapColors => "Swap FG / BG Colors",
            Self::ToggleTransparentColor => "Transparent Color Erase",
            Self::BrushSizeDown => "Decrease Brush Size",
            Self::BrushSizeUp => "Increase Brush Size",
            Self::ToggleImmersive => "Immersive Canvas Mode",
            Self::ToggleLeftDock => "Toggle Left Dock",
            Self::ToggleRightDock => "Toggle Right Dock",
            Self::ToggleReferenceWindow => "Reference Image Window",
            Self::ToggleAnimationTimeline => "Animation Timeline",
            Self::OpenShortcuts => "Keyboard Shortcuts",
            Self::SelectAll => "Select All",
            Self::Deselect => "Deselect",
            Self::InvertSelection => "Invert Selection",
            Self::InvertColors => "Filter: Invert Colors",
            Self::FreeTransform => "Free Transform",
            Self::ConfirmModal => "Confirm Transform / Proposal",
            Self::CancelModal => "Cancel Transform / Selection / Popover",
            Self::ToggleTheme => "Toggle Light / Dark Theme",
        }
    }

    /// Returns `true` for tool-switching commands eligible for spring-loaded hold-and-release.
    #[must_use]
    pub const fn is_tool_switch(self) -> bool {
        matches!(self.category(), KeyCommandCategory::Tools)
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
            (
                KeyChord::cmd_shift(KeyCodeName::N),
                KeyCommand::NewRasterLayer,
            ),
            (KeyChord::cmd(KeyCodeName::J), KeyCommand::DuplicateLayer),
            (KeyChord::cmd(KeyCodeName::E), KeyCommand::MergeLayerDown),
            (KeyChord::cmd(KeyCodeName::N), KeyCommand::NewDocument),
            (KeyChord::cmd(KeyCodeName::W), KeyCommand::CloseTab),
            (KeyChord::cmd(KeyCodeName::S), KeyCommand::SaveProject),
            (KeyChord::cmd(KeyCodeName::O), KeyCommand::LoadProject),
            (KeyChord::cmd(KeyCodeName::Num0), KeyCommand::ResetView),
            (KeyChord::cmd(KeyCodeName::Equals), KeyCommand::ZoomIn),
            (KeyChord::cmd(KeyCodeName::Minus), KeyCommand::ZoomOut),
            (
                KeyChord::cmd(KeyCodeName::Num1),
                KeyCommand::ZoomActualPixels,
            ),
            (KeyChord::cmd_shift(KeyCodeName::G), KeyCommand::ToggleGrid),
            (
                KeyChord::cmd_shift(KeyCodeName::R),
                KeyCommand::ToggleReferenceWindow,
            ),
            (KeyChord::cmd(KeyCodeName::K), KeyCommand::OpenShortcuts),
            (KeyChord::plain(KeyCodeName::F1), KeyCommand::OpenShortcuts),
            (KeyChord::cmd(KeyCodeName::A), KeyCommand::SelectAll),
            (KeyChord::cmd(KeyCodeName::D), KeyCommand::Deselect),
            (
                KeyChord::cmd_shift(KeyCodeName::I),
                KeyCommand::InvertSelection,
            ),
            (KeyChord::cmd(KeyCodeName::I), KeyCommand::InvertColors),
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
                    (KeyChord::shift(KeyCodeName::B), KeyCommand::ToolBinaryPen),
                    (KeyChord::plain(KeyCodeName::N), KeyCommand::ToolPencil),
                    (KeyChord::plain(KeyCodeName::M), KeyCommand::ToolMarker),
                    (KeyChord::plain(KeyCodeName::W), KeyCommand::ToolWatercolor),
                    (KeyChord::plain(KeyCodeName::A), KeyCommand::ToolAirbrush),
                    (KeyChord::plain(KeyCodeName::S), KeyCommand::ToolSmudge),
                    (KeyChord::shift(KeyCodeName::R), KeyCommand::ToolBlur),
                    (KeyChord::shift(KeyCodeName::L), KeyCommand::ToolLiquify),
                    (KeyChord::plain(KeyCodeName::E), KeyCommand::ToolEraser),
                    (KeyChord::plain(KeyCodeName::G), KeyCommand::ToolFloodFill),
                    (KeyChord::shift(KeyCodeName::G), KeyCommand::ToolLassoFill),
                    (KeyChord::plain(KeyCodeName::J), KeyCommand::ToolGradient),
                    (
                        KeyChord::plain(KeyCodeName::V),
                        KeyCommand::ToolVectorEraser,
                    ),
                    (KeyChord::plain(KeyCodeName::O), KeyCommand::ToolVectorCurve),
                    (KeyChord::shift(KeyCodeName::O), KeyCommand::ToolVectorLine),
                    (KeyChord::plain(KeyCodeName::K), KeyCommand::ToolVectorEdit),
                    (
                        KeyChord::plain(KeyCodeName::P),
                        KeyCommand::ToolVectorPressure,
                    ),
                    (KeyChord::plain(KeyCodeName::T), KeyCommand::ToolText),
                    (KeyChord::plain(KeyCodeName::I), KeyCommand::ToolEyedropper),
                    (KeyChord::plain(KeyCodeName::U), KeyCommand::ToolSelectRect),
                    (
                        KeyChord::shift(KeyCodeName::U),
                        KeyCommand::ToolSelectEllipse,
                    ),
                    (KeyChord::plain(KeyCodeName::Q), KeyCommand::ToolSelectLasso),
                    (KeyChord::plain(KeyCodeName::F), KeyCommand::ToolMagicWand),
                    (
                        KeyChord::plain(KeyCodeName::Y),
                        KeyCommand::ToolSelectionPen,
                    ),
                    (
                        KeyChord::plain(KeyCodeName::Z),
                        KeyCommand::ToolSelectionEraser,
                    ),
                    (KeyChord::plain(KeyCodeName::L), KeyCommand::ToggleRightDock),
                ]);
            }
            KeymapPreset::Sai2 => {
                bindings.extend([
                    (KeyChord::plain(KeyCodeName::B), KeyCommand::ToolPen),
                    (KeyChord::shift(KeyCodeName::B), KeyCommand::ToolBinaryPen),
                    (KeyChord::plain(KeyCodeName::N), KeyCommand::ToolPencil),
                    (KeyChord::plain(KeyCodeName::V), KeyCommand::ToolMarker),
                    (KeyChord::plain(KeyCodeName::W), KeyCommand::ToolWatercolor),
                    (KeyChord::plain(KeyCodeName::A), KeyCommand::ToolAirbrush),
                    (KeyChord::plain(KeyCodeName::S), KeyCommand::ToolSmudge),
                    (KeyChord::shift(KeyCodeName::R), KeyCommand::ToolBlur),
                    (KeyChord::shift(KeyCodeName::L), KeyCommand::ToolLiquify),
                    (KeyChord::plain(KeyCodeName::E), KeyCommand::ToolEraser),
                    (KeyChord::plain(KeyCodeName::G), KeyCommand::ToolFloodFill),
                    (KeyChord::shift(KeyCodeName::G), KeyCommand::ToolLassoFill),
                    (KeyChord::plain(KeyCodeName::J), KeyCommand::ToolGradient),
                    (
                        KeyChord::shift(KeyCodeName::V),
                        KeyCommand::ToolVectorEraser,
                    ),
                    (KeyChord::plain(KeyCodeName::O), KeyCommand::ToolVectorCurve),
                    (KeyChord::shift(KeyCodeName::O), KeyCommand::ToolVectorLine),
                    (KeyChord::plain(KeyCodeName::K), KeyCommand::ToolVectorEdit),
                    (
                        KeyChord::plain(KeyCodeName::P),
                        KeyCommand::ToolVectorPressure,
                    ),
                    (KeyChord::plain(KeyCodeName::T), KeyCommand::ToolText),
                    (KeyChord::plain(KeyCodeName::I), KeyCommand::ToolEyedropper),
                    (KeyChord::plain(KeyCodeName::M), KeyCommand::ToolSelectRect),
                    (
                        KeyChord::shift(KeyCodeName::M),
                        KeyCommand::ToolSelectEllipse,
                    ),
                    (KeyChord::plain(KeyCodeName::L), KeyCommand::ToolSelectLasso),
                    (KeyChord::plain(KeyCodeName::F), KeyCommand::ToolMagicWand),
                    (
                        KeyChord::plain(KeyCodeName::Y),
                        KeyCommand::ToolSelectionPen,
                    ),
                    (
                        KeyChord::plain(KeyCodeName::Z),
                        KeyCommand::ToolSelectionEraser,
                    ),
                    // Famous SAI single-key Deselect (`D`)
                    (KeyChord::plain(KeyCodeName::D), KeyCommand::Deselect),
                ]);
            }
            KeymapPreset::Csp => {
                bindings.extend([
                    (KeyChord::plain(KeyCodeName::P), KeyCommand::ToolPen),
                    (KeyChord::shift(KeyCodeName::P), KeyCommand::ToolBinaryPen),
                    (KeyChord::plain(KeyCodeName::N), KeyCommand::ToolPencil),
                    (KeyChord::shift(KeyCodeName::M), KeyCommand::ToolMarker),
                    (KeyChord::plain(KeyCodeName::B), KeyCommand::ToolWatercolor),
                    (KeyChord::plain(KeyCodeName::A), KeyCommand::ToolAirbrush),
                    (KeyChord::plain(KeyCodeName::J), KeyCommand::ToolSmudge),
                    (KeyChord::shift(KeyCodeName::R), KeyCommand::ToolBlur),
                    (KeyChord::shift(KeyCodeName::L), KeyCommand::ToolLiquify),
                    (KeyChord::plain(KeyCodeName::E), KeyCommand::ToolEraser),
                    (KeyChord::plain(KeyCodeName::G), KeyCommand::ToolFloodFill),
                    (KeyChord::shift(KeyCodeName::G), KeyCommand::ToolLassoFill),
                    (KeyChord::shift(KeyCodeName::J), KeyCommand::ToolGradient),
                    (
                        KeyChord::plain(KeyCodeName::V),
                        KeyCommand::ToolVectorEraser,
                    ),
                    (KeyChord::plain(KeyCodeName::O), KeyCommand::ToolVectorCurve),
                    (KeyChord::shift(KeyCodeName::O), KeyCommand::ToolVectorLine),
                    (KeyChord::plain(KeyCodeName::K), KeyCommand::ToolVectorEdit),
                    (
                        KeyChord::shift(KeyCodeName::K),
                        KeyCommand::ToolVectorPressure,
                    ),
                    (KeyChord::plain(KeyCodeName::T), KeyCommand::ToolText),
                    (KeyChord::plain(KeyCodeName::I), KeyCommand::ToolEyedropper),
                    (KeyChord::plain(KeyCodeName::M), KeyCommand::ToolSelectRect),
                    (
                        KeyChord::plain(KeyCodeName::U),
                        KeyCommand::ToolSelectEllipse,
                    ),
                    (KeyChord::plain(KeyCodeName::L), KeyCommand::ToolSelectLasso),
                    (KeyChord::plain(KeyCodeName::W), KeyCommand::ToolMagicWand),
                    (
                        KeyChord::plain(KeyCodeName::Y),
                        KeyCommand::ToolSelectionPen,
                    ),
                    (
                        KeyChord::plain(KeyCodeName::Z),
                        KeyCommand::ToolSelectionEraser,
                    ),
                ]);
            }
            KeymapPreset::Photoshop => {
                bindings.extend([
                    (KeyChord::plain(KeyCodeName::B), KeyCommand::ToolPen),
                    (KeyChord::shift(KeyCodeName::B), KeyCommand::ToolBinaryPen),
                    (KeyChord::plain(KeyCodeName::N), KeyCommand::ToolPencil),
                    (KeyChord::shift(KeyCodeName::N), KeyCommand::ToolMarker),
                    (KeyChord::shift(KeyCodeName::W), KeyCommand::ToolWatercolor),
                    (KeyChord::plain(KeyCodeName::A), KeyCommand::ToolAirbrush),
                    (KeyChord::plain(KeyCodeName::S), KeyCommand::ToolSmudge),
                    (KeyChord::shift(KeyCodeName::R), KeyCommand::ToolBlur),
                    (KeyChord::shift(KeyCodeName::L), KeyCommand::ToolLiquify),
                    (KeyChord::plain(KeyCodeName::E), KeyCommand::ToolEraser),
                    (KeyChord::plain(KeyCodeName::G), KeyCommand::ToolFloodFill),
                    (KeyChord::shift(KeyCodeName::G), KeyCommand::ToolLassoFill),
                    (KeyChord::plain(KeyCodeName::J), KeyCommand::ToolGradient),
                    (
                        KeyChord::plain(KeyCodeName::V),
                        KeyCommand::ToolVectorEraser,
                    ),
                    (KeyChord::plain(KeyCodeName::O), KeyCommand::ToolVectorCurve),
                    (KeyChord::shift(KeyCodeName::O), KeyCommand::ToolVectorLine),
                    (KeyChord::plain(KeyCodeName::K), KeyCommand::ToolVectorEdit),
                    (
                        KeyChord::plain(KeyCodeName::P),
                        KeyCommand::ToolVectorPressure,
                    ),
                    (KeyChord::plain(KeyCodeName::T), KeyCommand::ToolText),
                    (KeyChord::plain(KeyCodeName::I), KeyCommand::ToolEyedropper),
                    (KeyChord::plain(KeyCodeName::M), KeyCommand::ToolSelectRect),
                    (
                        KeyChord::shift(KeyCodeName::M),
                        KeyCommand::ToolSelectEllipse,
                    ),
                    (KeyChord::plain(KeyCodeName::L), KeyCommand::ToolSelectLasso),
                    (KeyChord::plain(KeyCodeName::W), KeyCommand::ToolMagicWand),
                    (
                        KeyChord::plain(KeyCodeName::Y),
                        KeyCommand::ToolSelectionPen,
                    ),
                    (
                        KeyChord::plain(KeyCodeName::Z),
                        KeyCommand::ToolSelectionEraser,
                    ),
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
    pub fn chord_for(&self, cmd: KeyCommand) -> Option<KeyChord> {
        self.bindings
            .iter()
            .find(|(_, c)| *c == cmd)
            .map(|(chord, _)| *chord)
    }

    #[must_use]
    pub fn shortcut_for(&self, cmd: KeyCommand) -> Option<String> {
        self.chord_for(cmd).map(|chord| chord.display_label())
    }

    /// Rebinds `cmd` to `chord`, removing conflicting bindings for either side and
    /// returning any command previously bound to `chord`.
    pub fn rebind(&mut self, cmd: KeyCommand, chord: KeyChord) -> Option<KeyCommand> {
        let displaced = self
            .bindings
            .iter()
            .find(|(existing_chord, existing_cmd)| *existing_chord == chord && *existing_cmd != cmd)
            .map(|(_, existing_cmd)| *existing_cmd);
        self.bindings.retain(|(existing_chord, existing_cmd)| {
            *existing_chord != chord && *existing_cmd != cmd
        });
        self.bindings.push((chord, cmd));
        displaced
    }

    /// Removes all key bindings assigned to `cmd`.
    pub fn unbind(&mut self, cmd: KeyCommand) {
        self.bindings
            .retain(|(_, existing_cmd)| *existing_cmd != cmd);
    }

    /// Restores `cmd` to its default binding(s) in the active preset.
    pub fn reset_command(&mut self, cmd: KeyCommand) {
        self.unbind(cmd);
        let defaults = Self::from_preset(self.preset);
        for (chord, default_cmd) in defaults.bindings {
            if default_cmd == cmd {
                self.bindings
                    .retain(|(existing_chord, _)| *existing_chord != chord);
                self.bindings.push((chord, cmd));
            }
        }
    }

    /// Resets all bindings to the active preset defaults.
    pub fn reset_all(&mut self) {
        self.bindings = Self::from_preset(self.preset).bindings;
    }

    /// Returns `true` when `cmd`'s primary binding differs from the active preset default.
    #[must_use]
    pub fn is_customized(&self, cmd: KeyCommand) -> bool {
        self.chord_for(cmd) != Self::from_preset(self.preset).chord_for(cmd)
    }

    /// Exports only bindings that differ from the active preset for preference persistence.
    #[must_use]
    pub fn export_overrides(&self) -> Vec<KeymapOverride> {
        let defaults = Self::from_preset(self.preset);
        KeyCommand::ALL
            .iter()
            .filter_map(|&cmd| {
                let current = self.chord_for(cmd);
                let default_chord = defaults.chord_for(cmd);
                (current != default_chord).then_some(KeymapOverride {
                    command: cmd,
                    chord: current,
                })
            })
            .collect()
    }

    /// Applies persisted custom binding overrides on top of the active preset.
    pub fn apply_overrides(&mut self, overrides: &[KeymapOverride]) {
        for ov in overrides {
            match ov.chord {
                Some(chord) => {
                    self.rebind(ov.command, chord);
                }
                None => {
                    self.unbind(ov.command);
                }
            }
        }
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

/// Serializable user override relative to the active [`KeymapPreset`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeymapOverride {
    pub command: KeyCommand,
    pub chord: Option<KeyChord>,
}

/// Documentation entry for fixed canvas mouse/pen + modifier navigation gestures.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CanvasGestureDoc {
    pub chord_zh: &'static str,
    pub chord_en: &'static str,
    pub desc_zh: &'static str,
    pub desc_en: &'static str,
}

/// Industry-standard canvas navigation & brush gestures built into Saier Studio.
pub const CANVAS_GESTURES: &[CanvasGestureDoc] = &[
    CanvasGestureDoc {
        chord_zh: "按住 Space + 拖拽 / 鼠标中键拖拽",
        chord_en: "Hold Space + Drag / Middle Mouse Drag",
        desc_zh: "抓手平移画布",
        desc_en: "Pan Canvas (Hand)",
    },
    CanvasGestureDoc {
        chord_zh: "Alt + Space + 拖拽 (加 Shift 15° 吸附)",
        chord_en: "Alt + Space + Drag (Shift snaps 15°)",
        desc_zh: "自由旋转画布视图",
        desc_en: "Rotate Canvas View",
    },
    CanvasGestureDoc {
        chord_zh: "Ctrl/Cmd + Space + 左右拖拽",
        chord_en: "Ctrl/Cmd + Space + Drag",
        desc_zh: "平滑实时缩放画布",
        desc_en: "Scrub Zoom Canvas",
    },
    CanvasGestureDoc {
        chord_zh: "Ctrl/Cmd + Alt + 左右拖拽",
        chord_en: "Ctrl/Cmd + Alt + Drag",
        desc_zh: "实时调节当前笔径",
        desc_en: "Interactive Brush Size",
    },
    CanvasGestureDoc {
        chord_zh: "按住 Alt + 点击/拖拽 / 鼠标右键",
        chord_en: "Hold Alt + Click/Drag / Right-Click",
        desc_zh: "临时吸管取色（带对比放大镜）",
        desc_en: "Temporary Eyedropper with Compare Loupe",
    },
    CanvasGestureDoc {
        chord_zh: "按住 Shift + 点击",
        chord_en: "Hold Shift + Click",
        desc_zh: "连接上一笔端点绘制直线",
        desc_en: "Draw Straight Line from Last Stroke",
    },
    CanvasGestureDoc {
        chord_zh: "滚轮 / Shift + 滚轮",
        chord_en: "Mouse Wheel / Shift + Wheel",
        desc_zh: "定点缩放画布 / 水平滚动",
        desc_en: "Zoom at Cursor / Horizontal Pan",
    },
    CanvasGestureDoc {
        chord_zh: "长按工具键 (如 E / G / L / I)",
        chord_en: "Hold Tool Key (e.g. E / G / L / I)",
        desc_zh: "临时切换工具，松开自动切回原工具",
        desc_en: "Spring-Loaded Temporary Tool Switch",
    },
];
