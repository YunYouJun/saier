import AppKit
import CoreGraphics
import CSaierStudioFFI
import Foundation
import Observation
import SwiftUI
import UniformTypeIdentifiers

struct MacKeyChord: Codable, Equatable, Hashable, Sendable {
    var code: String
    var cmd: Bool
    var shift: Bool
    var alt: Bool

    func matches(code: String, cmdOrCtrl: Bool, shift: Bool, alt: Bool) -> Bool {
        self.code.caseInsensitiveCompare(code) == .orderedSame
            && cmd == cmdOrCtrl
            && self.shift == shift
            && self.alt == alt
    }

    func conflictsWithMenuShortcut(code: String, key: KeyEquivalent, modifiers: EventModifiers) -> Bool {
        guard cmd else { return false }
        if matches(
            code: code,
            cmdOrCtrl: modifiers.contains(.command),
            shift: modifiers.contains(.shift),
            alt: modifiers.contains(.option)
        ) {
            return true
        }
        if let resolved = swiftUIKeyboardShortcut {
            return resolved == KeyboardShortcut(key, modifiers: modifiers)
        }
        return false
    }

    var swiftUIKeyboardShortcut: KeyboardShortcut? {
        let lower = code.lowercased()
        let key: KeyEquivalent?
        if lower.count == 1, let ch = lower.first, (ch >= "a" && ch <= "z") || (ch >= "0" && ch <= "9") {
            key = KeyEquivalent(ch)
        } else if lower.hasPrefix("f"), let idx = Int(lower.dropFirst()), (1...12).contains(idx),
                  let scalar = UnicodeScalar(NSF1FunctionKey + idx - 1) {
            key = KeyEquivalent(Character(scalar))
        } else {
            switch lower {
            case "left_bracket": key = KeyEquivalent("[")
            case "right_bracket": key = KeyEquivalent("]")
            case "comma": key = KeyEquivalent(",")
            case "equals": key = KeyEquivalent("=")
            case "minus": key = KeyEquivalent("-")
            case "tab": key = .tab
            case "enter": key = .return
            case "escape": key = .escape
            case "backspace": key = .delete
            case "delete": key = .deleteForward
            case "space": key = .space
            default: key = nil
            }
        }
        guard let key else { return nil }
        var modifiers: EventModifiers = []
        if cmd { modifiers.insert(.command) }
        if shift { modifiers.insert(.shift) }
        if alt { modifiers.insert(.option) }
        return KeyboardShortcut(key, modifiers: modifiers)
    }
}

enum SaierMenuShortcuts {
    static func resolvedStaticShortcut(
        code: String,
        key: KeyEquivalent,
        modifiers: EventModifiers,
        exportPsdShortcut: MacKeyChord?
    ) -> KeyboardShortcut? {
        if exportPsdShortcut?.conflictsWithMenuShortcut(code: code, key: key, modifiers: modifiers) == true {
            return nil
        }
        return KeyboardShortcut(key, modifiers: modifiers)
    }

    static func resolvedExportPsdShortcut(_ shortcut: MacKeyChord?) -> KeyboardShortcut? {
        guard let shortcut, shortcut.cmd else { return nil }
        return shortcut.swiftUIKeyboardShortcut
    }
}

struct MacLayerItem: Identifiable, Codable, Equatable, Sendable {
    let id: UInt64
    let parentId: UInt64?
    let name: String
    let kindId: String
    let kind: String
    let visible: Bool
    let opacity: Float
    let blendMode: String
    let clippingMask: Bool
    let lockAlpha: Bool
    let locked: Bool
    let selectionSource: Bool
    let watercolorFringe: Float
    let watercolorFringeRadius: Float
    let paperTextureKind: String?
    let paperTextureStrength: Float
    let paperTextureScale: Float
    let isActive: Bool
    let isSelected: Bool
    let isGroup: Bool
    let isAdjustment: Bool
    let depth: Int
    let hasMask: Bool
    let maskEnabled: Bool
    let editingMask: Bool
    let collapsed: Bool
    let textContent: String?
    let textFontFamily: String?
    let textFontSize: Float?
    let textVertical: Bool
    let textOutlineWidth: Float
    let rulerKind: String?
    let rulerSnapEnabled: Bool
    let rulerSnapVertical: Bool
    let rulerGridDensity: UInt8
    let rulerAngleDeg: Float
    let rulerIsFocused: Bool
    let hasWetMedia: Bool
    let hasImpastoMedia: Bool
    let gradientMapStops: [MacGradientStop]?
    let thumbnailRev: UInt64

    enum CodingKeys: String, CodingKey {
        case id
        case parentId = "parent_id"
        case name
        case kindId = "kind_id"
        case kind
        case visible
        case opacity
        case blendMode = "blend_mode"
        case clippingMask = "clipping_mask"
        case lockAlpha = "lock_alpha"
        case locked
        case selectionSource = "selection_source"
        case watercolorFringe = "watercolor_fringe"
        case watercolorFringeRadius = "watercolor_fringe_radius"
        case paperTextureKind = "paper_texture_kind"
        case paperTextureStrength = "paper_texture_strength"
        case paperTextureScale = "paper_texture_scale"
        case isActive = "is_active"
        case isSelected = "is_selected"
        case isGroup = "is_group"
        case isAdjustment = "is_adjustment"
        case depth
        case hasMask = "has_mask"
        case maskEnabled = "mask_enabled"
        case editingMask = "editing_mask"
        case collapsed
        case textContent = "text_content"
        case textFontFamily = "text_font_family"
        case textFontSize = "text_font_size"
        case textVertical = "text_vertical"
        case textOutlineWidth = "text_outline_width"
        case rulerKind = "ruler_kind"
        case rulerSnapEnabled = "ruler_snap_enabled"
        case rulerSnapVertical = "ruler_snap_vertical"
        case rulerGridDensity = "ruler_grid_density"
        case rulerAngleDeg = "ruler_angle_deg"
        case rulerIsFocused = "ruler_is_focused"
        case hasWetMedia = "has_wet_media"
        case hasImpastoMedia = "has_impasto_media"
        case gradientMapStops = "gradient_map_stops"
        case thumbnailRev = "thumbnail_rev"
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(UInt64.self, forKey: .id)
        parentId = try c.decodeIfPresent(UInt64.self, forKey: .parentId)
        name = try c.decode(String.self, forKey: .name)
        kindId = try c.decode(String.self, forKey: .kindId)
        kind = try c.decode(String.self, forKey: .kind)
        visible = try c.decode(Bool.self, forKey: .visible)
        opacity = try c.decode(Float.self, forKey: .opacity)
        blendMode = try c.decode(String.self, forKey: .blendMode)
        clippingMask = try c.decode(Bool.self, forKey: .clippingMask)
        lockAlpha = try c.decode(Bool.self, forKey: .lockAlpha)
        locked = try c.decode(Bool.self, forKey: .locked)
        selectionSource = try c.decode(Bool.self, forKey: .selectionSource)
        watercolorFringe = try c.decodeIfPresent(Float.self, forKey: .watercolorFringe) ?? 0
        watercolorFringeRadius = try c.decodeIfPresent(Float.self, forKey: .watercolorFringeRadius) ?? 3.0
        paperTextureKind = try c.decodeIfPresent(String.self, forKey: .paperTextureKind)
        paperTextureStrength = try c.decode(Float.self, forKey: .paperTextureStrength)
        paperTextureScale = try c.decodeIfPresent(Float.self, forKey: .paperTextureScale) ?? 1.0
        isActive = try c.decode(Bool.self, forKey: .isActive)
        isSelected = try c.decode(Bool.self, forKey: .isSelected)
        isGroup = try c.decode(Bool.self, forKey: .isGroup)
        isAdjustment = try c.decode(Bool.self, forKey: .isAdjustment)
        depth = try c.decode(Int.self, forKey: .depth)
        hasMask = try c.decode(Bool.self, forKey: .hasMask)
        maskEnabled = try c.decode(Bool.self, forKey: .maskEnabled)
        editingMask = try c.decode(Bool.self, forKey: .editingMask)
        collapsed = try c.decode(Bool.self, forKey: .collapsed)
        textContent = try c.decodeIfPresent(String.self, forKey: .textContent)
        textFontFamily = try c.decodeIfPresent(String.self, forKey: .textFontFamily)
        textFontSize = try c.decodeIfPresent(Float.self, forKey: .textFontSize)
        textVertical = try c.decode(Bool.self, forKey: .textVertical)
        textOutlineWidth = try c.decode(Float.self, forKey: .textOutlineWidth)
        rulerKind = try c.decodeIfPresent(String.self, forKey: .rulerKind)
        rulerSnapEnabled = try c.decode(Bool.self, forKey: .rulerSnapEnabled)
        rulerSnapVertical = try c.decode(Bool.self, forKey: .rulerSnapVertical)
        rulerGridDensity = try c.decode(UInt8.self, forKey: .rulerGridDensity)
        rulerAngleDeg = try c.decode(Float.self, forKey: .rulerAngleDeg)
        rulerIsFocused = try c.decode(Bool.self, forKey: .rulerIsFocused)
        hasWetMedia = try c.decode(Bool.self, forKey: .hasWetMedia)
        hasImpastoMedia = try c.decode(Bool.self, forKey: .hasImpastoMedia)
        gradientMapStops = try c.decodeIfPresent([MacGradientStop].self, forKey: .gradientMapStops)
        thumbnailRev = try c.decodeIfPresent(UInt64.self, forKey: .thumbnailRev) ?? 0
    }
}

struct MacGradientStop: Codable, Equatable, Sendable {
    var position: Float
    var color: [Float]

    var commandPayload: [String: Any] { ["position": position, "color": color] }

    static let neutral: [Self] = [
        Self(position: 0, color: [0, 0, 0, 1]),
        Self(position: 1, color: [1, 1, 1, 1]),
    ]
}

struct MacGradientMapPreset: Identifiable, Codable, Equatable, Sendable {
    let id: String
    let label: String
    let stops: [MacGradientStop]
}

struct MacRulerHandleOverlay: Codable, Equatable, Sendable {
    let kind: String
    let posScreen: [Float]
    let label: String
    let hovered: Bool
    let active: Bool

    enum CodingKeys: String, CodingKey {
        case kind
        case posScreen = "pos_screen"
        case label
        case hovered
        case active
    }
}

struct MacRulerLayerOverlay: Identifiable, Codable, Equatable, Sendable {
    let id: UInt64
    let visible: Bool
    let isActive: Bool
    let isFocused: Bool
    let locked: Bool
    let kind: String
    let angleRad: Float
    let gridDensity: UInt8
    let originScreen: [Float]
    let radiiScreen: [Float]
    let vpAScreen: [Float]
    let vpBScreen: [Float]
    let vpCScreen: [Float]
    let horizonScreen: [[Float]]?
    let raysScreen: [[Float]]
    let handles: [MacRulerHandleOverlay]
    let guideColor: [Float]
    let guideOpacity: Float

    enum CodingKeys: String, CodingKey {
        case id
        case visible
        case isActive = "is_active"
        case isFocused = "is_focused"
        case locked
        case kind
        case angleRad = "angle_rad"
        case gridDensity = "grid_density"
        case originScreen = "origin_screen"
        case radiiScreen = "radii_screen"
        case vpAScreen = "vp_a_screen"
        case vpBScreen = "vp_b_screen"
        case vpCScreen = "vp_c_screen"
        case horizonScreen = "horizon_screen"
        case raysScreen = "rays_screen"
        case handles
        case guideColor = "guide_color"
        case guideOpacity = "guide_opacity"
    }
}

struct MacRecentArtwork: Identifiable, Codable, Equatable, Sendable {
    var id: String { path }
    let path: String
    let title: String
    let formatBadge: String
    let exists: Bool
    let pinned: Bool
    let parentDir: String?
    let parentExists: Bool?

    init(
        path: String,
        title: String,
        formatBadge: String,
        exists: Bool,
        pinned: Bool,
        parentDir: String? = nil,
        parentExists: Bool? = nil
    ) {
        self.path = path
        self.title = title
        self.formatBadge = formatBadge
        self.exists = exists
        self.pinned = pinned
        self.parentDir = parentDir
        self.parentExists = parentExists
    }

    init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        path = try c.decode(String.self, forKey: .path)
        title = try c.decode(String.self, forKey: .title)
        formatBadge = try c.decode(String.self, forKey: .formatBadge)
        exists = try c.decode(Bool.self, forKey: .exists)
        pinned = try c.decode(Bool.self, forKey: .pinned)
        parentDir = try c.decodeIfPresent(String.self, forKey: .parentDir)
        parentExists = try c.decodeIfPresent(Bool.self, forKey: .parentExists)
    }

    enum CodingKeys: String, CodingKey {
        case path
        case title
        case formatBadge = "format_badge"
        case exists
        case pinned
        case parentDir = "parent_dir"
        case parentExists = "parent_exists"
    }
}

struct MacDocumentTab: Identifiable, Codable, Equatable, Sendable {
    let id: UInt64
    let index: Int
    let title: String
    let dirty: Bool
    let active: Bool
    let documentGeneration: UInt64
    var headCommitID: UInt64? = nil

    enum CodingKeys: String, CodingKey {
        case id
        case index
        case title
        case dirty
        case active
        case documentGeneration = "document_generation"
        case headCommitID = "head_commit_id"
    }
}

struct MacReferenceImageView: Codable, Equatable, Sendable {
    var visible: Bool = false
    var loaded: Bool = false
    var width: UInt32 = 0
    var height: UInt32 = 0
    var zoom: Float = 1.0
    var flipH: Bool = false
    var grayscale: Bool = false
    var rev: UInt64 = 0

    enum CodingKeys: String, CodingKey {
        case visible
        case loaded
        case width
        case height
        case zoom
        case flipH = "flip_h"
        case grayscale
        case rev
    }
}

struct MacCustomTextureItem: Identifiable, Codable, Equatable, Sendable {
    let id: String
    let name: String
}

struct MacBrushShelfTab: Identifiable, Codable, Equatable, Sendable {
    let id: String
    let name: String
}

struct MacCustomBrushPreset: Identifiable, Codable, Equatable, Sendable {
    let id: String
    let name: String
    let radius: Float
    let opacity: Float
    let group: String?
    let sortOrder: Int
    let binaryMode: Bool

    enum CodingKeys: String, CodingKey {
        case id
        case name
        case radius
        case opacity
        case group
        case sortOrder = "sort_order"
        case binaryMode = "binary_mode"
    }

    init(
        id: String,
        name: String,
        radius: Float,
        opacity: Float,
        group: String? = nil,
        sortOrder: Int = 0,
        binaryMode: Bool = false
    ) {
        self.id = id
        self.name = name
        self.radius = radius
        self.opacity = opacity
        self.group = group
        self.sortOrder = sortOrder
        self.binaryMode = binaryMode
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        radius = try c.decode(Float.self, forKey: .radius)
        opacity = try c.decode(Float.self, forKey: .opacity)
        group = try c.decodeIfPresent(String.self, forKey: .group)
        sortOrder = try c.decodeIfPresent(Int.self, forKey: .sortOrder) ?? 0
        binaryMode = try c.decodeIfPresent(Bool.self, forKey: .binaryMode) ?? false
    }
}

struct MacAnimationView: Codable, Equatable, Sendable {
    var enabled: Bool = false
    var playing: Bool = false
    var fps: Float = 12.0
    var currentFrame: Int = 0
    var frameCount: Int = 0
    var frameNames: [String] = []
    var onionSkinEnabled: Bool = true
    var onionSkinOpacity: Float = 0.25

    enum CodingKeys: String, CodingKey {
        case enabled
        case playing
        case fps
        case currentFrame = "current_frame"
        case frameCount = "frame_count"
        case frameNames = "frame_names"
        case onionSkinEnabled = "onion_skin_enabled"
        case onionSkinOpacity = "onion_skin_opacity"
    }
}

struct MacSplitPreviewView: Codable, Equatable, Sendable {
    var mode: String = "off"
    var grayscale: Bool = false
    var width: UInt32 = 0
    var height: UInt32 = 0
    var rev: UInt64 = 0
}

struct MacBlenderBridgeView: Codable, Equatable, Sendable {
    var running: Bool = false
    var port: UInt16 = 0
    var syncCount: UInt64 = 0
    var hasDepthPass: Bool = false
    var depthSplitT: Float = 0.50
    var statusNote: String = ""
    var blenderDetected: Bool = false
    var blenderPath: String? = nil
    var blenderVersion: String? = nil
    var blenderSource: String? = nil
    var extensionInstalled: Bool = false
    var installInProgress: Bool = false

    enum CodingKeys: String, CodingKey {
        case running
        case port
        case syncCount = "sync_count"
        case hasDepthPass = "has_depth_pass"
        case depthSplitT = "depth_split_t"
        case statusNote = "status_note"
        case blenderDetected = "blender_detected"
        case blenderPath = "blender_path"
        case blenderVersion = "blender_version"
        case blenderSource = "blender_source"
        case extensionInstalled = "extension_installed"
        case installInProgress = "install_in_progress"
    }
}

struct MacTextEditOverlay: Codable, Equatable, Sendable {
    var layerId: UInt64
    var boxCornersScreen: [[Float]]
    var rotateKnobScreen: [Float]
    var caretScreen: [[Float]]
    var selectionQuadsScreen: [[[Float]]]
    var preeditQuadsScreen: [[[Float]]]
    var imeRectScreen: [Float]
    var hasPreedit: Bool
    var hasSelection: Bool
    var selectedText: String?
    var text: String
    var fontFamily: String
    var fontSize: Float
    var fontWeight: UInt16
    var italic: Bool
    var align: String
    var vertical: Bool
    var letterSpacing: Float
    var lineHeight: Float
    var outlineWidth: Float
    var rotationDeg: Float
    var flipX: Bool
    var flipY: Bool

    enum CodingKeys: String, CodingKey {
        case layerId = "layer_id"
        case boxCornersScreen = "box_corners_screen"
        case rotateKnobScreen = "rotate_knob_screen"
        case caretScreen = "caret_screen"
        case selectionQuadsScreen = "selection_quads_screen"
        case preeditQuadsScreen = "preedit_quads_screen"
        case imeRectScreen = "ime_rect_screen"
        case hasPreedit = "has_preedit"
        case hasSelection = "has_selection"
        case selectedText = "selected_text"
        case text
        case fontFamily = "font_family"
        case fontSize = "font_size"
        case fontWeight = "font_weight"
        case italic
        case align
        case vertical
        case letterSpacing = "letter_spacing"
        case lineHeight = "line_height"
        case outlineWidth = "outline_width"
        case rotationDeg = "rotation_deg"
        case flipX = "flip_x"
        case flipY = "flip_y"
    }
}

struct MacFloatingPanelRect: Codable, Equatable, Sendable {
    var x: Float
    var y: Float
    var width: Float
    var height: Float
}

struct MacPanelState: Identifiable, Codable, Equatable, Sendable {
    var id: String
    var side: String
    var collapsed: Bool
    var floating: Bool
    var hidden: Bool
    var floatingRect: MacFloatingPanelRect?

    enum CodingKeys: String, CodingKey {
        case id
        case side
        case collapsed
        case floating
        case hidden
        case floatingRect = "floating_rect"
    }
}

struct MacWorkspaceLayout: Codable, Equatable, Sendable {
    var preset: String
    var activeCustomWorkspace: String?
    var customWorkspaces: [String]
    var toolStripSide: String
    var showLeftDock: Bool
    var showRightDock: Bool
    var leftDockWidth: Float
    var rightDockWidth: Float
    var leftSplitRatio: Float
    var rightSplitRatio: Float
    var brushShelfHeight: Float? = nil
    var panels: [MacPanelState]

    var resolvedBrushShelfHeight: Float {
        brushShelfHeight ?? 128
    }

    enum CodingKeys: String, CodingKey {
        case preset
        case activeCustomWorkspace = "active_custom_workspace"
        case customWorkspaces = "custom_workspaces"
        case toolStripSide = "tool_strip_side"
        case showLeftDock = "show_left_dock"
        case showRightDock = "show_right_dock"
        case leftDockWidth = "left_dock_width"
        case rightDockWidth = "right_dock_width"
        case leftSplitRatio = "left_split_ratio"
        case rightSplitRatio = "right_split_ratio"
        case brushShelfHeight = "brush_shelf_height"
        case panels
    }

    static let defaultLayout = MacWorkspaceLayout(
        preset: WorkspacePresetID.sai2Classic.rawValue,
        activeCustomWorkspace: nil,
        customWorkspaces: [],
        toolStripSide: "left",
        showLeftDock: true,
        showRightDock: true,
        leftDockWidth: 268,
        rightDockWidth: 276,
        leftSplitRatio: 0.42,
        rightSplitRatio: 0.28,
        brushShelfHeight: 128,
        panels: [
            MacPanelState(id: StudioPanelID.colorWheel.rawValue, side: "left", collapsed: false, floating: false, hidden: false, floatingRect: nil),
            MacPanelState(id: StudioPanelID.brushProps.rawValue, side: "left", collapsed: false, floating: false, hidden: false, floatingRect: nil),
            MacPanelState(id: StudioPanelID.navigator.rawValue, side: "right", collapsed: false, floating: false, hidden: false, floatingRect: nil),
            MacPanelState(id: StudioPanelID.layers.rawValue, side: "right", collapsed: false, floating: false, hidden: false, floatingRect: nil),
        ]
    )
}

enum StudioPanelID: String, CaseIterable, Identifiable, Sendable {
    case colorWheel = "color_wheel"
    case brushProps = "brush_props"
    case navigator = "navigator"
    case layers = "layers"

    var id: String { rawValue }

    func title(isZh: Bool) -> String {
        switch self {
        case .colorWheel: return L10n.pick(isZh, "色彩轮", "Color Wheel")
        case .brushProps: return L10n.pick(isZh, "笔刷与工具", "Brush & Tool")
        case .navigator: return L10n.pick(isZh, "导航器", "Navigator")
        case .layers: return L10n.pick(isZh, "图层", "Layers")
        }
    }

    var symbol: String {
        switch self {
        case .colorWheel: return "paintpalette"
        case .brushProps: return "paintbrush.pointed"
        case .navigator: return "safari"
        case .layers: return "square.3.layers.3d"
        }
    }

    var defaultPanelSize: NSSize {
        switch self {
        case .colorWheel: return NSSize(width: 280, height: 420)
        case .brushProps: return NSSize(width: 288, height: 480)
        case .navigator: return NSSize(width: 268, height: 220)
        case .layers: return NSSize(width: 292, height: 460)
        }
    }

    var minPanelSize: NSSize {
        switch self {
        case .colorWheel: return NSSize(width: 244, height: 320)
        case .brushProps: return NSSize(width: 250, height: 320)
        case .navigator: return NSSize(width: 220, height: 180)
        case .layers: return NSSize(width: 250, height: 280)
        }
    }
}

enum WorkspacePresetID: String, CaseIterable, Identifiable, Sendable {
    case sai2Classic = "sai2_classic"
    case cspDualLeft = "csp_dual_left"
    case leftHanded = "left_handed"
    case minimalFocus = "minimal_focus"

    var id: String { rawValue }

    func title(isZh: Bool) -> String {
        switch self {
        case .sai2Classic: return L10n.pick(isZh, "SAI2 经典双栏", "SAI2 Classic")
        case .cspDualLeft: return L10n.pick(isZh, "CSP 左侧双栏", "CSP Dual Left")
        case .leftHanded: return L10n.pick(isZh, "左手绘画模式", "Left-Handed")
        case .minimalFocus: return L10n.pick(isZh, "极简专注画布", "Minimal Focus")
        }
    }
}

struct MacCustomTipItem: Identifiable, Codable, Equatable, Sendable {
    let id: String
    let name: String
}

struct MacPluginParamOption: Codable, Hashable, Sendable {
    var value: String = ""
    var label: String = ""
}

struct MacPluginParamView: Codable, Hashable, Identifiable, Sendable {
    var id: String = ""
    var label: String = ""
    var description: String = ""
    var kind: String = "number"
    var min: Double? = nil
    var max: Double? = nil
    var step: Double? = nil
    var unit: String? = nil
    var options: [MacPluginParamOption] = []
    var defaultNumber: Double? = nil
    var defaultInt: Int? = nil
    var defaultBool: Bool? = nil
    var defaultString: String? = nil
    var defaultColorRGBA: [Double]? = nil

    enum CodingKeys: String, CodingKey {
        case id, label, description, kind, min, max, step, unit, options
        case defaultValue = "default_value"
    }

    init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(String.self, forKey: .id) ?? ""
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? ""
        description = try c.decodeIfPresent(String.self, forKey: .description) ?? ""
        kind = try c.decodeIfPresent(String.self, forKey: .kind) ?? "number"
        min = try c.decodeIfPresent(Double.self, forKey: .min)
        max = try c.decodeIfPresent(Double.self, forKey: .max)
        step = try c.decodeIfPresent(Double.self, forKey: .step)
        unit = try c.decodeIfPresent(String.self, forKey: .unit)
        options = try c.decodeIfPresent([MacPluginParamOption].self, forKey: .options) ?? []

        if let b = try? c.decode(Bool.self, forKey: .defaultValue) {
            defaultBool = b
        } else if let i = try? c.decode(Int.self, forKey: .defaultValue) {
            defaultInt = i
            defaultNumber = Double(i)
        } else if let d = try? c.decode(Double.self, forKey: .defaultValue) {
            defaultNumber = d
            defaultInt = Int(d.rounded())
        } else if let s = try? c.decode(String.self, forKey: .defaultValue) {
            defaultString = s
        } else if let arr = try? c.decode([Double].self, forKey: .defaultValue), arr.count >= 3 {
            let a = arr.count >= 4 ? arr[3] : 1.0
            defaultColorRGBA = [arr[0], arr[1], arr[2], a]
        }
    }

    func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(label, forKey: .label)
        try c.encode(description, forKey: .description)
        try c.encode(kind, forKey: .kind)
        try c.encodeIfPresent(min, forKey: .min)
        try c.encodeIfPresent(max, forKey: .max)
        try c.encodeIfPresent(step, forKey: .step)
        try c.encodeIfPresent(unit, forKey: .unit)
        try c.encode(options, forKey: .options)
        if let b = defaultBool {
            try c.encode(b, forKey: .defaultValue)
        } else if kind == "int", let i = defaultInt {
            try c.encode(i, forKey: .defaultValue)
        } else if let d = defaultNumber {
            try c.encode(d, forKey: .defaultValue)
        } else if let s = defaultString {
            try c.encode(s, forKey: .defaultValue)
        } else if let rgba = defaultColorRGBA {
            try c.encode(rgba, forKey: .defaultValue)
        }
    }
}

struct MacPluginActionView: Codable, Hashable, Identifiable, Sendable {
    var id: String = ""
    var label: String = ""
    var description: String = ""
    var category: String? = nil
    var params: [MacPluginParamView] = []

    var hasParameters: Bool { !params.isEmpty }

    enum CodingKeys: String, CodingKey {
        case id, label, description, category, params
    }

    init(
        id: String = "",
        label: String = "",
        description: String = "",
        category: String? = nil,
        params: [MacPluginParamView] = []
    ) {
        self.id = id
        self.label = label
        self.description = description
        self.category = category
        self.params = params
    }

    init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(String.self, forKey: .id) ?? ""
        label = try c.decodeIfPresent(String.self, forKey: .label) ?? ""
        description = try c.decodeIfPresent(String.self, forKey: .description) ?? ""
        category = try c.decodeIfPresent(String.self, forKey: .category)
        params = try c.decodeIfPresent([MacPluginParamView].self, forKey: .params) ?? []
    }
}

struct MacPluginView: Codable, Hashable, Identifiable, Sendable {
    var id: String = ""
    var name: String = ""
    var version: String = ""
    var author: String = ""
    var description: String = ""
    var capabilities: [String] = []
    var enabled: Bool = true
    var source: String = "builtin"
    var installPath: String? = nil
    var sha256: String? = nil
    var themeIds: [String] = []
    var brushCount: Int = 0
    var textureCount: Int = 0
    var actions: [MacPluginActionView] = []

    var isUserInstalled: Bool { source == "user_installed" }

    enum CodingKeys: String, CodingKey {
        case id, name, version, author, description, capabilities, enabled, source
        case installPath = "install_path"
        case sha256
        case themeIds = "theme_ids"
        case brushCount = "brush_count"
        case textureCount = "texture_count"
        case actions
    }

    init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(String.self, forKey: .id) ?? ""
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? ""
        version = try c.decodeIfPresent(String.self, forKey: .version) ?? ""
        author = try c.decodeIfPresent(String.self, forKey: .author) ?? ""
        description = try c.decodeIfPresent(String.self, forKey: .description) ?? ""
        capabilities = try c.decodeIfPresent([String].self, forKey: .capabilities) ?? []
        enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? true
        source = try c.decodeIfPresent(String.self, forKey: .source) ?? "builtin"
        installPath = try c.decodeIfPresent(String.self, forKey: .installPath)
        sha256 = try c.decodeIfPresent(String.self, forKey: .sha256)
        themeIds = try c.decodeIfPresent([String].self, forKey: .themeIds) ?? []
        brushCount = try c.decodeIfPresent(Int.self, forKey: .brushCount) ?? 0
        textureCount = try c.decodeIfPresent(Int.self, forKey: .textureCount) ?? 0
        actions = try c.decodeIfPresent([MacPluginActionView].self, forKey: .actions) ?? []
    }
}

struct MacPluginLoadError: Codable, Hashable, Identifiable, Sendable {
    var id: String { "\(path):\(message)" }
    var path: String = ""
    var message: String = ""
}

struct MacComponentView: Codable, Hashable, Identifiable, Sendable {
    var id: String = ""
    var name: String = ""
    var description: String = ""
    var state: String = "not_installed"
    var version: String? = nil
    var previousVersion: String? = nil
    var canRollback: Bool = false
    var resolvedPath: String? = nil
    var managed: Bool = false
    var sha256: String? = nil
    var progressBytes: UInt64? = nil
    var totalBytes: UInt64? = nil
    var error: String? = nil

    enum CodingKeys: String, CodingKey {
        case id, name, description, state, version
        case previousVersion = "previous_version"
        case canRollback = "can_rollback"
        case resolvedPath = "resolved_path"
        case managed, sha256
        case progressBytes = "progress_bytes"
        case totalBytes = "total_bytes"
        case error
    }
}

struct MacThemeItemView: Codable, Hashable, Identifiable, Sendable {
    var id: String = ""
    var name: String = ""
    var isDark: Bool = true

    enum CodingKeys: String, CodingKey {
        case id, name
        case isDark = "is_dark"
    }
}

struct PendingPluginAction: Identifiable, Hashable, Sendable {
    var id: String { "\(plugin.id):\(action.id)" }
    let plugin: MacPluginView
    let action: MacPluginActionView
}

struct MacUpdateView: Codable, Equatable, Sendable {
    var currentVersion: String = "0.1.0"
    var autoCheckUpdates: Bool = true
    var status: String = "idle"
    var latestVersion: String? = nil
    var tag: String? = nil
    var publishedAt: String? = nil
    var releaseUrl: String? = nil
    var assetName: String? = nil
    var assetSizeLabel: String? = nil
    var downloadedBytes: UInt64? = nil
    var downloadTotalBytes: UInt64? = nil
    var installerPath: String? = nil
    var error: String? = nil
    var showBanner: Bool = false

    var isBusy: Bool {
        status == "checking" || isDownloading
    }

    var isDownloading: Bool {
        status == "downloading" || status == "verifying"
    }

    enum CodingKeys: String, CodingKey {
        case currentVersion = "current_version"
        case autoCheckUpdates = "auto_check_updates"
        case status
        case latestVersion = "latest_version"
        case tag
        case publishedAt = "published_at"
        case releaseUrl = "release_url"
        case assetName = "asset_name"
        case assetSizeLabel = "asset_size_label"
        case downloadedBytes = "downloaded_bytes"
        case downloadTotalBytes = "download_total_bytes"
        case installerPath = "installer_path"
        case error
        case showBanner = "show_banner"
    }
}

struct MacBrushPressureMix: Codable, Equatable, Sendable {
    var colorLoad: Float
    var blending: Float
    var dilution: Float
    var strength: Float
    var custom: Bool
}

struct MacRecoveryItem: Codable, Equatable, Identifiable, Sendable {
    let id: String
    let title: String
    let originalPath: String?
    let canvasWidth: UInt32
    let canvasHeight: UInt32
    let savedAtUnixSecs: UInt64

    enum CodingKeys: String, CodingKey {
        case id, title
        case originalPath = "original_path"
        case canvasWidth = "canvas_width"
        case canvasHeight = "canvas_height"
        case savedAtUnixSecs = "saved_at_unix_secs"
    }
}

struct MacStudioSnapshot: Codable, Equatable, Sendable {
    var revision: UInt64 = 0
    var locale: String = "zh-CN"
    var canvasWidth: UInt32 = 1024
    var canvasHeight: UInt32 = 1024
    var canvasDpi: Float = 300.0
    var hasUnsavedChanges: Bool = false
    var currentProjectPath: String? = nil
    var externalConflictPath: String? = nil
    var syncLibraryDir: String? = nil
    var suggestedCloudProvider: String? = nil
    var suggestedCloudLibraryDir: String? = nil
    var syncLibraryStatus: String = ""
    var autosaveAvailable: Bool = false
    var recoveryItemsRaw: [MacRecoveryItem]? = nil
    var recoveryItems: [MacRecoveryItem] { recoveryItemsRaw ?? [] }
    var autosaveInFlightRaw: Bool? = nil
    var autosaveInFlight: Bool { autosaveInFlightRaw ?? false }
    var pendingCrashSummary: String? = nil
    var tool: String = "pen"
    var brushRadius: Float = 8.0
    var brushOpacity: Float = 1.0
    var brushHardness: Float = 0.85
    var brushRoundness: Float = 1.0
    var brushTexture: String = "none"
    var brushTextureStrength: Float = 0.0
    var brushRotation: Float = 0.0
    var brushAngleFollow: Bool = false
    var brushScatter: Float = 0.0
    var brushSizeJitter: Float = 0.0
    var brushAngleJitter: Float = 0.0
    var brushMinSize: Float = 0.05
    var brushMinDensity: Float = 0.65
    var brushBlending: Float = 0.0
    var brushPressureMix: MacBrushPressureMix?
    var brushKeepOpacity: Bool = false
    var brushPigmentMix: Float = 0
    var brushColorMixSpace: String = "linear"
    var brushPigmentLuminancePreserve: Float = 0.85
    var brushWaterAmount: Float = 0
    var brushWaterDiffusion: Float = 0
    var brushGranulation: Float = 0
    var brushBackrunStrength: Float = 0
    var brushImpastoDepth: Float = 0
    var brushImpastoGloss: Float = 0
    var brushHueJitter: Float = 0
    var brushSaturationJitter: Float = 0
    var brushLightnessJitter: Float = 0
    var brushFgBgJitter: Float = 0
    var brushColorPressureShift: Float = 0
    var brushColorVelocityShift: Float = 0
    var brushDualTipId: String? = nil
    var brushDualTipScale: Float = 1
    var brushDualTipScatter: Float = 0
    var brushDualTipRotation: Float = 0
    var brushDualTipStrength: Float = 0
    var brushDualTipBlend: String = "multiply"
    var brushTiltSize: Float = 0.0
    var brushTiltRoundness: Float = 0.0
    var brushTiltAngleFollow: Float = 0.0
    var brushTiltScatter: Float = 0.0
    var brushTiltTextureDensity: Float = 0.0
    var activeTipId: String = "round-hard"
    var customTips: [MacCustomTipItem] = []
    var customTextures: [MacCustomTextureItem]? = nil
    var activeCustomTextureId: String? = nil
    var watercolorDilution: Float = 0.3
    var watercolorPersistence: Float = 0.7
    var watercolorWetEdge: Float = 0.3
    var smudgeSampleAllLayers: Bool = false
    var customPresets: [MacCustomBrushPreset] = []
    var activeCustomPresetId: String? = nil
    var sai2CompactBrushPanel: Bool? = nil
    var brushShelfTabs: [MacBrushShelfTab]? = nil
    var brushShelfSlots: [String: [String?]]? = nil
    var colorWheelStyle: String? = nil
    var pressureCurvePoints: [[Float]] = [[0, 0], [0.33, 0.33], [0.67, 0.67], [1, 1]]
    var keymapPreset: String = "saier"
    var stabilizerLevel: UInt8 = 3
    var stabilizerLabel: String = "3"
    var springLoadedActive: Bool? = nil
    var springLoadedLabel: String? = nil
    var pressureAffectsSize: Bool = true
    var pressureAffectsOpacity: Bool = false
    var color: [Float] = [0.1, 0.12, 0.18, 1.0]
    var secondaryColor: [Float] = [1.0, 1.0, 1.0, 1.0]
    var transparentEraseMode: Bool = false
    var recentColors: [[Float]] = []
    var userSwatches: [[Float]] = []
    var zoom: Float = 1.0
    var rotationDeg: Float = 0.0
    var flipH: Bool = false
    var showGrid: Bool = false
    var darkTheme: Bool = false
    var themeMode: String = "system"
    var activeThemeId: String = "saier_light"
    var statusMessage: String = ""
    var lastSai2ImportDiagnostics: [String] = []
    var psdExportWarnings: [String]? = nil
    var pendingExportPsdPanel: Bool? = nil
    var exportPsdShortcut: MacKeyChord? = nil
    var cursorDocPos: [Float]? = nil
    var fps: Double = 0
    var isDrawing: Bool = false
    var canUndo: Bool = false
    var canRedo: Bool = false
    var hasClipboard: Bool = false
    var activeLayerId: UInt64? = nil
    var layers: [MacLayerItem] = []
    var recentArtworks: [MacRecentArtwork] = []
    var toolShortcuts: [String: String] = [:]
    var thumbnailsRev: UInt64 = 0
    var navigatorRev: UInt64 = 0
    var tabs: [MacDocumentTab] = []
    var activeTabIndex: Int = 0
    var activeProposalId: String? = nil
    var proposalOpacity: Float = 0.85
    var proposalSplitMode: Bool = false
    var proposalSplitX: Float = 0.5
    var aiAssistEnabled: Bool = false
    var aiProvider: String = "gemini"
    var aiGeminiModel: String = "gemini-nano-banana-3"
    var aiGeminiBaseUrl: String = "https://generativelanguage.googleapis.com"
    var aiGeminiImageSize: String = "2K"
    var aiGeminiThinking: Bool = true
    var aiGeminiKeySource: String = "none"
    var aiCodexModel: String = ""
    var aiCodexExecutable: String = ""
    var aiLineStyle: String = "cel_closed"
    var aiAutoAlign: Bool = true
    var aiPrivacyAcknowledged: Bool = false
    var aiShowInkingAnimation: Bool = true
    var aiTimelapseRecordStrokes: Bool = false
    var aiCleanupRunning: Bool = false
    var aiCleanupStage: String? = nil
    var aiCleanupStatusText: String? = nil
    var aiCleanupRoi: [UInt32]? = nil
    var aiCleanupRoiScreen: [[Float]]? = nil
    var aiCleanupError: String? = nil
    var proposalCompareMode: String = "overlay"
    var proposalIsAiCleanup: Bool = false
    var proposalIsVector: Bool = false
    var proposalHadNativeAlpha: Bool = false
    var proposalForceLumaAlpha: Bool = false
    var proposalNudgeX: Int32 = 0
    var proposalNudgeY: Int32 = 0
    var proposalAutoOffset: [Int32] = [0, 0]
    var proposalNotes: String? = nil
    var proposalInkingAnimProgress: Float? = nil
    var proposalVectorStrokeCount: Int = 0
    var timelapseRecording: Bool = true
    var hoverTrajectoryEnabled: Bool = true
    var timelapseFrames: Int = 0
    var timelapseBytes: Int = 0
    var trajectoryStrokes: Int = 0
    var replayMode: Bool = false
    var replayPlaying: Bool = false
    var replayProgress: Float = 0.0
    var replaySource: String = "trajectory"
    var replayShowCursor: Bool = true
    var backgroundJobLabel: String? = nil
    var refImage: MacReferenceImageView = MacReferenceImageView()
    var blenderBridge: MacBlenderBridgeView = MacBlenderBridgeView()
    var symmetryMode: String = "none"
    var symmetryRadialCount: UInt8 = 6
    var symmetryAxisScreen: [Float] = [0, 0]
    var rulerMode: String = "none"
    var hasSelection: Bool = false
    var selectionOp: String? = nil
    var selectionDragActive: Bool? = nil
    var selectionLoopsScreen: [[[Float]]]? = nil
    var selectionSegmentsScreen: [[Float]] = []
    var activeRectPreviewScreen: [[Float]]? = nil
    var activeLassoPreviewScreen: [[Float]]? = nil
    var activeSelectionPreviewClosed: Bool? = nil
    var activeLassoFillMode: Bool? = nil
    var lassoFillFeatherPx: Float? = nil
    var gradientMapPresets: [MacGradientMapPreset]? = nil
    var activeBuiltinPresetId: String? = nil
    var activeSelectionDragOp: String? = nil
    var activeSelectionSizeDoc: [UInt32]? = nil

    var resolvedSelectionOp: String { selectionOp ?? "replace" }
    var isSelectionDragActive: Bool { selectionDragActive ?? false }
    var resolvedSelectionLoopsScreen: [[[Float]]] { selectionLoopsScreen ?? [] }
    var resolvedActiveLassoPreviewScreen: [[Float]] { activeLassoPreviewScreen ?? [] }
    var isActiveSelectionPreviewClosed: Bool { activeSelectionPreviewClosed ?? false }
    var freeTransformActive: Bool = false
    var transformMode: String = "scale_rotate"
    var transformCornersScreen: [[Float]]? = nil
    var transformRotateKnobScreen: [Float]? = nil
    var transformMeshPointsScreen: [[Float]] = []
    var transformSummary: String? = nil
    var straightLinePreviewScreen: [[Float]]? = nil
    var gradientPreviewScreen: [[Float]]? = nil
    var stabilizerGuideScreen: [[Float]]? = nil
    var eyedropperLoupePos: [Float]? = nil
    var eyedropperLoupeColor: [Float]? = nil
    var eyedropperCompareColor: [Float]? = nil
    var vectorControlPointsScreen: [[Float]] = []
    var vectorCurvePreviewScreen: [[Float]] = []
    var hasActiveVectorCurve: Bool? = nil
    var selectedVectorStrokeIds: [UInt64] = []
    var selectedVectorAnchor: [UInt64]? = nil
    var selectedVectorAnchorCorner: Bool? = nil
    var selectedVectorStrokeWidth: Float? = nil
    var selectedVectorStrokePreset: String? = nil
    var vectorEraseModeRaw: String? = nil
    var fillToleranceRaw: Float? = nil
    var fillCloseGapPxRaw: UInt32? = nil
    var fillExpandPxRaw: Int32? = nil
    var fillSampleModeRaw: String? = nil
    var wandToleranceRaw: Float? = nil
    var wandCloseGapPx: UInt32 = 0
    var wandContiguous: Bool = true
    var wandSampleModeRaw: String? = nil
    var liquifyModeRaw: String? = nil
    var liquifyStrengthRaw: Float? = nil
    var gradientRadialRaw: Bool? = nil
    var gradientToTransparentRaw: Bool? = nil
    var transformMeshCols: Int = 4

    var isSpringLoadedActive: Bool { springLoadedActive ?? false }
    var resolvedColorWheelStyle: String { colorWheelStyle ?? "sai2_square" }
    var isPendingExportPsdPanel: Bool { pendingExportPsdPanel ?? false }
    var isVectorCurveActive: Bool { hasActiveVectorCurve ?? false }
    var vectorEraseMode: String { vectorEraseModeRaw ?? "up_to_intersection" }
    var fillTolerance: Float { fillToleranceRaw ?? 0.14 }
    var fillCloseGapPx: UInt32 { fillCloseGapPxRaw ?? 0 }
    var fillExpandPx: Int32 { fillExpandPxRaw ?? 0 }
    var fillSampleMode: String { fillSampleModeRaw ?? "line_art" }
    var wandTolerance: Float { wandToleranceRaw ?? 0.14 }
    var wandSampleMode: String { wandSampleModeRaw ?? "line_art" }
    var liquifyMode: String { liquifyModeRaw ?? "push" }
    var liquifyStrength: Float { liquifyStrengthRaw ?? 0.55 }
    var gradientRadial: Bool { gradientRadialRaw ?? false }
    var gradientToTransparent: Bool { gradientToTransparentRaw ?? false }
    var resolvedPsdExportWarnings: [String] { psdExportWarnings ?? [] }
    var transformMeshRows: Int = 4
    var selectedLayerIds: [UInt64] = []
    var animation: MacAnimationView = MacAnimationView()
    var splitPreview: MacSplitPreviewView = MacSplitPreviewView()
    var stylusBackend: String = "auto"
    var systemFonts: [String] = []
    var rulerLayers: [MacRulerLayerOverlay] = []
    var rulerDragActive: Bool = false
    var rulerHandleHovered: Bool = false
    var focusedRulerLayerId: UInt64? = nil
    var textEditOverlay: MacTextEditOverlay? = nil
    var documentGamut: String = "srgb"
    var softProofProfile: String = "off"
    var softProofGamutWarning: Bool = false
    var softProofSimulatePaperWhite: Bool = false
    var softProofRenderingIntent: String = "relative_colorimetric"
    var impastoLightingEnabled: Bool = true
    var impastoLightingAzimuthDeg: Float = 315.0
    var impastoLightingElevationDeg: Float = 42.0
    var impastoLightingStrength: Float = 1.0
    var impastoLightingSpecular: Float = 0.65
    var hasDryableWetMedia: Bool = false
    private var workspaceLayoutRaw: MacWorkspaceLayout? = nil
    private var pluginsRaw: [MacPluginView]? = nil
    private var pluginErrorsRaw: [MacPluginLoadError]? = nil
    private var pluginsDirRaw: String? = nil
    private var componentsRaw: [MacComponentView]? = nil
    private var componentsDirRaw: String? = nil
    private var availableThemesRaw: [MacThemeItemView]? = nil
    private var activeThemeCanvasBackdropRaw: [UInt8]? = nil
    private var updateRaw: MacUpdateView? = nil
    var printTemplate: MacPrintTemplateSpec? = nil
    var printTemplateOverlay: MacPrintTemplateOverlay? = nil

    var workspaceLayout: MacWorkspaceLayout {
        get { workspaceLayoutRaw ?? .defaultLayout }
        set { workspaceLayoutRaw = newValue }
    }

    var plugins: [MacPluginView] {
        get { pluginsRaw ?? [] }
        set { pluginsRaw = newValue }
    }

    var pluginErrors: [MacPluginLoadError] {
        get { pluginErrorsRaw ?? [] }
        set { pluginErrorsRaw = newValue }
    }

    var pluginsDir: String {
        get { pluginsDirRaw ?? "" }
        set { pluginsDirRaw = newValue }
    }

    var components: [MacComponentView] {
        get { componentsRaw ?? [] }
        set { componentsRaw = newValue }
    }

    var componentsDir: String {
        get { componentsDirRaw ?? "" }
        set { componentsDirRaw = newValue }
    }

    var availableThemes: [MacThemeItemView] {
        get { availableThemesRaw ?? [] }
        set { availableThemesRaw = newValue }
    }

    var activeThemeCanvasBackdrop: [UInt8]? {
        get { activeThemeCanvasBackdropRaw }
        set { activeThemeCanvasBackdropRaw = newValue }
    }

    var update: MacUpdateView {
        get { updateRaw ?? MacUpdateView() }
        set { updateRaw = newValue }
    }

    enum CodingKeys: String, CodingKey {
        case revision
        case locale
        case canvasWidth = "canvas_width"
        case canvasHeight = "canvas_height"
        case canvasDpi = "canvas_dpi"
        case hasUnsavedChanges = "has_unsaved_changes"
        case currentProjectPath = "current_project_path"
        case externalConflictPath = "external_conflict_path"
        case syncLibraryDir = "sync_library_dir"
        case suggestedCloudProvider = "suggested_cloud_provider"
        case suggestedCloudLibraryDir = "suggested_cloud_library_dir"
        case syncLibraryStatus = "sync_library_status"
        case autosaveAvailable = "autosave_available"
        case recoveryItemsRaw = "recovery_items"
        case autosaveInFlightRaw = "autosave_in_flight"
        case pendingCrashSummary = "pending_crash_summary"
        case tool
        case brushRadius = "brush_radius"
        case brushOpacity = "brush_opacity"
        case brushHardness = "brush_hardness"
        case brushRoundness = "brush_roundness"
        case brushTexture = "brush_texture"
        case brushTextureStrength = "brush_texture_strength"
        case brushRotation = "brush_rotation"
        case brushAngleFollow = "brush_angle_follow"
        case brushScatter = "brush_scatter"
        case brushSizeJitter = "brush_size_jitter"
        case brushAngleJitter = "brush_angle_jitter"
        case brushMinSize = "brush_min_size"
        case brushMinDensity = "brush_min_density"
        case brushBlending = "brush_blending"
        case brushPressureMix = "brush_pressure_mix"
        case brushKeepOpacity = "brush_keep_opacity"
        case brushPigmentMix = "brush_pigment_mix"
        case brushColorMixSpace = "brush_color_mix_space"
        case brushPigmentLuminancePreserve = "brush_pigment_luminance_preserve"
        case brushWaterAmount = "brush_water_amount"
        case brushWaterDiffusion = "brush_water_diffusion"
        case brushGranulation = "brush_granulation"
        case brushBackrunStrength = "brush_backrun_strength"
        case brushImpastoDepth = "brush_impasto_depth"
        case brushImpastoGloss = "brush_impasto_gloss"
        case brushHueJitter = "brush_hue_jitter"
        case brushSaturationJitter = "brush_saturation_jitter"
        case brushLightnessJitter = "brush_lightness_jitter"
        case brushFgBgJitter = "brush_fg_bg_jitter"
        case brushColorPressureShift = "brush_color_pressure_shift"
        case brushColorVelocityShift = "brush_color_velocity_shift"
        case brushDualTipId = "brush_dual_tip_id"
        case brushDualTipScale = "brush_dual_tip_scale"
        case brushDualTipScatter = "brush_dual_tip_scatter"
        case brushDualTipRotation = "brush_dual_tip_rotation"
        case brushDualTipStrength = "brush_dual_tip_strength"
        case brushDualTipBlend = "brush_dual_tip_blend"
        case brushTiltSize = "brush_tilt_size"
        case brushTiltRoundness = "brush_tilt_roundness"
        case brushTiltAngleFollow = "brush_tilt_angle_follow"
        case brushTiltScatter = "brush_tilt_scatter"
        case brushTiltTextureDensity = "brush_tilt_texture_density"
        case activeTipId = "active_tip_id"
        case customTips = "custom_tips"
        case customTextures = "custom_textures"
        case activeCustomTextureId = "active_custom_texture_id"
        case watercolorDilution = "watercolor_dilution"
        case watercolorPersistence = "watercolor_persistence"
        case watercolorWetEdge = "watercolor_wet_edge"
        case smudgeSampleAllLayers = "smudge_sample_all_layers"
        case customPresets = "custom_presets"
        case activeCustomPresetId = "active_custom_preset_id"
        case sai2CompactBrushPanel = "sai2_compact_brush_panel"
        case brushShelfTabs = "brush_shelf_tabs"
        case brushShelfSlots = "brush_shelf_slots"
        case colorWheelStyle = "color_wheel_style"
        case pressureCurvePoints = "pressure_curve_points"
        case keymapPreset = "keymap_preset"
        case stabilizerLevel = "stabilizer_level"
        case stabilizerLabel = "stabilizer_label"
        case springLoadedActive = "spring_loaded_active"
        case springLoadedLabel = "spring_loaded_label"
        case pressureAffectsSize = "pressure_affects_size"
        case pressureAffectsOpacity = "pressure_affects_opacity"
        case color
        case secondaryColor = "secondary_color"
        case transparentEraseMode = "transparent_erase_mode"
        case recentColors = "recent_colors"
        case userSwatches = "user_swatches"
        case zoom
        case rotationDeg = "rotation_deg"
        case flipH = "flip_h"
        case showGrid = "show_grid"
        case darkTheme = "dark_theme"
        case themeMode = "theme_mode"
        case activeThemeId = "active_theme_id"
        case statusMessage = "status_message"
        case lastSai2ImportDiagnostics = "last_sai2_import_diagnostics"
        case psdExportWarnings = "psd_export_warnings"
        case pendingExportPsdPanel = "pending_export_psd_panel"
        case exportPsdShortcut = "export_psd_shortcut"
        case cursorDocPos = "cursor_doc_pos"
        case fps
        case isDrawing = "is_drawing"
        case canUndo = "can_undo"
        case canRedo = "can_redo"
        case hasClipboard = "has_clipboard"
        case activeLayerId = "active_layer_id"
        case layers
        case recentArtworks = "recent_artworks"
        case toolShortcuts = "tool_shortcuts"
        case thumbnailsRev = "thumbnails_rev"
        case navigatorRev = "navigator_rev"
        case tabs
        case activeTabIndex = "active_tab_index"
        case activeProposalId = "active_proposal_id"
        case proposalOpacity = "proposal_opacity"
        case proposalSplitMode = "proposal_split_mode"
        case proposalSplitX = "proposal_split_x"
        case aiAssistEnabled = "ai_assist_enabled"
        case aiProvider = "ai_provider"
        case aiGeminiModel = "ai_gemini_model"
        case aiGeminiBaseUrl = "ai_gemini_base_url"
        case aiGeminiImageSize = "ai_gemini_image_size"
        case aiGeminiThinking = "ai_gemini_thinking"
        case aiGeminiKeySource = "ai_gemini_key_source"
        case aiCodexModel = "ai_codex_model"
        case aiCodexExecutable = "ai_codex_executable"
        case aiLineStyle = "ai_line_style"
        case aiAutoAlign = "ai_auto_align"
        case aiPrivacyAcknowledged = "ai_privacy_acknowledged"
        case aiShowInkingAnimation = "ai_show_inking_animation"
        case aiTimelapseRecordStrokes = "ai_timelapse_record_strokes"
        case aiCleanupRunning = "ai_cleanup_running"
        case aiCleanupStage = "ai_cleanup_stage"
        case aiCleanupStatusText = "ai_cleanup_status_text"
        case aiCleanupRoi = "ai_cleanup_roi"
        case aiCleanupRoiScreen = "ai_cleanup_roi_screen"
        case aiCleanupError = "ai_cleanup_error"
        case proposalCompareMode = "proposal_compare_mode"
        case proposalIsAiCleanup = "proposal_is_ai_cleanup"
        case proposalIsVector = "proposal_is_vector"
        case proposalHadNativeAlpha = "proposal_had_native_alpha"
        case proposalForceLumaAlpha = "proposal_force_luma_alpha"
        case proposalNudgeX = "proposal_nudge_x"
        case proposalNudgeY = "proposal_nudge_y"
        case proposalAutoOffset = "proposal_auto_offset"
        case proposalNotes = "proposal_notes"
        case proposalInkingAnimProgress = "proposal_inking_anim_progress"
        case proposalVectorStrokeCount = "proposal_vector_stroke_count"
        case timelapseRecording = "timelapse_recording"
        case hoverTrajectoryEnabled = "hover_trajectory_enabled"
        case timelapseFrames = "timelapse_frames"
        case timelapseBytes = "timelapse_bytes"
        case trajectoryStrokes = "trajectory_strokes"
        case replayMode = "replay_mode"
        case replayPlaying = "replay_playing"
        case replayProgress = "replay_progress"
        case replaySource = "replay_source"
        case replayShowCursor = "replay_show_cursor"
        case backgroundJobLabel = "background_job_label"
        case refImage = "ref_image"
        case blenderBridge = "blender_bridge"
        case symmetryMode = "symmetry_mode"
        case symmetryRadialCount = "symmetry_radial_count"
        case symmetryAxisScreen = "symmetry_axis_screen"
        case rulerMode = "ruler_mode"
        case hasSelection = "has_selection"
        case selectionOp = "selection_op"
        case selectionDragActive = "selection_drag_active"
        case selectionLoopsScreen = "selection_loops_screen"
        case selectionSegmentsScreen = "selection_segments_screen"
        case activeRectPreviewScreen = "active_rect_preview_screen"
        case activeLassoPreviewScreen = "active_lasso_preview_screen"
        case activeSelectionPreviewClosed = "active_selection_preview_closed"
        case activeLassoFillMode = "active_lasso_fill_mode"
        case lassoFillFeatherPx = "lasso_fill_feather_px"
        case gradientMapPresets = "gradient_map_presets"
        case activeBuiltinPresetId = "active_builtin_preset_id"
        case activeSelectionDragOp = "active_selection_drag_op"
        case activeSelectionSizeDoc = "active_selection_size_doc"
        case freeTransformActive = "free_transform_active"
        case transformMode = "transform_mode"
        case transformCornersScreen = "transform_corners_screen"
        case transformRotateKnobScreen = "transform_rotate_knob_screen"
        case transformMeshPointsScreen = "transform_mesh_points_screen"
        case transformSummary = "transform_summary"
        case straightLinePreviewScreen = "straight_line_preview_screen"
        case gradientPreviewScreen = "gradient_preview_screen"
        case stabilizerGuideScreen = "stabilizer_guide_screen"
        case eyedropperLoupePos = "eyedropper_loupe_pos"
        case eyedropperLoupeColor = "eyedropper_loupe_color"
        case eyedropperCompareColor = "eyedropper_compare_color"
        case vectorControlPointsScreen = "vector_control_points_screen"
        case vectorCurvePreviewScreen = "vector_curve_preview_screen"
        case hasActiveVectorCurve = "has_active_vector_curve"
        case selectedVectorStrokeIds = "selected_vector_stroke_ids"
        case selectedVectorAnchor = "selected_vector_anchor"
        case selectedVectorAnchorCorner = "selected_vector_anchor_corner"
        case selectedVectorStrokeWidth = "selected_vector_stroke_width"
        case selectedVectorStrokePreset = "selected_vector_stroke_preset"
        case vectorEraseModeRaw = "vector_erase_mode"
        case fillToleranceRaw = "fill_tolerance"
        case fillCloseGapPxRaw = "fill_close_gap_px"
        case fillExpandPxRaw = "fill_expand_px"
        case fillSampleModeRaw = "fill_sample_mode"
        case wandToleranceRaw = "wand_tolerance"
        case wandCloseGapPx = "wand_close_gap_px"
        case wandContiguous = "wand_contiguous"
        case wandSampleModeRaw = "wand_sample_mode"
        case liquifyModeRaw = "liquify_mode"
        case liquifyStrengthRaw = "liquify_strength"
        case gradientRadialRaw = "gradient_radial"
        case gradientToTransparentRaw = "gradient_to_transparent"
        case transformMeshCols = "transform_mesh_cols"
        case transformMeshRows = "transform_mesh_rows"
        case selectedLayerIds = "selected_layer_ids"
        case animation
        case splitPreview = "split_preview"
        case stylusBackend = "stylus_backend"
        case systemFonts = "system_fonts"
        case rulerLayers = "ruler_layers"
        case rulerDragActive = "ruler_drag_active"
        case rulerHandleHovered = "ruler_handle_hovered"
        case focusedRulerLayerId = "focused_ruler_layer_id"
        case textEditOverlay = "text_edit_overlay"
        case documentGamut = "document_gamut"
        case softProofProfile = "soft_proof_profile"
        case softProofGamutWarning = "soft_proof_gamut_warning"
        case softProofSimulatePaperWhite = "soft_proof_simulate_paper_white"
        case softProofRenderingIntent = "soft_proof_rendering_intent"
        case impastoLightingEnabled = "impasto_lighting_enabled"
        case impastoLightingAzimuthDeg = "impasto_lighting_azimuth_deg"
        case impastoLightingElevationDeg = "impasto_lighting_elevation_deg"
        case impastoLightingStrength = "impasto_lighting_strength"
        case impastoLightingSpecular = "impasto_lighting_specular"
        case hasDryableWetMedia = "has_dryable_wet_media"
        case workspaceLayoutRaw = "workspace_layout"
        case pluginsRaw = "plugins"
        case pluginErrorsRaw = "plugin_errors"
        case pluginsDirRaw = "plugins_dir"
        case componentsRaw = "components"
        case componentsDirRaw = "components_dir"
        case availableThemesRaw = "available_themes"
        case activeThemeCanvasBackdropRaw = "active_theme_canvas_backdrop"
        case updateRaw = "update"
        case printTemplate = "print_template"
        case printTemplateOverlay = "print_template_overlay"
    }
}

struct MacPunchHoleSpec: Codable, Equatable {
    var offsetTopMm: Float
    var diameterMm: Float

    enum CodingKeys: String, CodingKey {
        case offsetTopMm = "offset_top_mm"
        case diameterMm = "diameter_mm"
    }
}

struct MacStandeeSlotSpec: Codable, Equatable {
    var widthMm: Float
    var heightMm: Float

    enum CodingKeys: String, CodingKey {
        case widthMm = "width_mm"
        case heightMm = "height_mm"
    }
}

struct MacPrintTemplateSpec: Codable, Equatable {
    var schema: String
    var id: String
    var nameZh: String
    var nameEn: String
    var noteZh: String?
    var noteEn: String?
    var category: String
    var shape: String
    var trimWidthMm: Float
    var trimHeightMm: Float
    var bleedMm: Float
    var safeMarginMm: Float
    var safeMarginBottomMm: Float?
    var cornerRadiusMm: Float
    var spineWidthMm: Float?
    var punchHoleMm: MacPunchHoleSpec?
    var standeeSlotMm: MacStandeeSlotSpec?
    var dpi: Float
    var transparentBackground: Bool
    var recommendedSoftProof: String
    var visible: Bool
    var showTrimMask: Bool
    var maskOpacity: Float

    var totalWidthMm: Float {
        let base = (spineWidthMm ?? 0) > 0 ? (trimWidthMm * 2 + (spineWidthMm ?? 0)) : trimWidthMm
        return base + bleedMm * 2
    }

    var totalHeightMm: Float {
        trimHeightMm + bleedMm * 2
    }

    static let fallbackBadge58 = MacPrintTemplateSpec(
        schema: "saier.print-template.v1",
        id: "badge_58_circle",
        nameZh: "58mm 圆形吧唧",
        nameEn: "58mm Round Badge",
        noteZh: "含 6mm 卷边出血与 5mm 安全区",
        noteEn: "6mm wrap bleed + 5mm inner safe zone",
        category: "badge",
        shape: "circle",
        trimWidthMm: 58,
        trimHeightMm: 58,
        bleedMm: 6,
        safeMarginMm: 5,
        safeMarginBottomMm: nil,
        cornerRadiusMm: 0,
        spineWidthMm: nil,
        punchHoleMm: nil,
        standeeSlotMm: nil,
        dpi: 350,
        transparentBackground: false,
        recommendedSoftProof: "japan_color_2001_coated",
        visible: true,
        showTrimMask: true,
        maskOpacity: 0.42
    )

    enum CodingKeys: String, CodingKey {
        case schema
        case id
        case nameZh = "name_zh"
        case nameEn = "name_en"
        case noteZh = "note_zh"
        case noteEn = "note_en"
        case category
        case shape
        case trimWidthMm = "trim_width_mm"
        case trimHeightMm = "trim_height_mm"
        case bleedMm = "bleed_mm"
        case safeMarginMm = "safe_margin_mm"
        case safeMarginBottomMm = "safe_margin_bottom_mm"
        case cornerRadiusMm = "corner_radius_mm"
        case spineWidthMm = "spine_width_mm"
        case punchHoleMm = "punch_hole_mm"
        case standeeSlotMm = "standee_slot_mm"
        case dpi
        case transparentBackground = "transparent_background"
        case recommendedSoftProof = "recommended_soft_proof"
        case visible
        case showTrimMask = "show_trim_mask"
        case maskOpacity = "mask_opacity"
    }
}

struct MacPrintTemplatePreset: Codable, Equatable {
    var spec: MacPrintTemplateSpec
    var recommendedWidthPx: UInt32
    var recommendedHeightPx: UInt32

    enum CodingKeys: String, CodingKey {
        case spec
        case recommendedWidthPx = "recommended_width_px"
        case recommendedHeightPx = "recommended_height_px"
    }
}

struct MacPrintGuideOverlayPath: Codable, Equatable {
    var role: String
    var closed: Bool
    var pointsScreen: [[Float]]

    enum CodingKeys: String, CodingKey {
        case role
        case closed
        case pointsScreen = "points_screen"
    }
}

struct MacPrintTemplateOverlay: Codable, Equatable {
    var visible: Bool
    var showTrimMask: Bool
    var maskOpacity: Float
    var canvasQuadScreen: [[Float]]
    var trimMaskScreen: [[Float]]
    var guides: [MacPrintGuideOverlayPath]

    enum CodingKeys: String, CodingKey {
        case visible
        case showTrimMask = "show_trim_mask"
        case maskOpacity = "mask_opacity"
        case canvasQuadScreen = "canvas_quad_screen"
        case trimMaskScreen = "trim_mask_screen"
        case guides
    }
}

enum StabilizerDisplay {
    static let quickLevels: [UInt8] = [0, 5, 10, 15, 18, 20, 22]

    static func label(for level: UInt8) -> String {
        let clamped = min(level, 22)
        if clamped >= 16 {
            return "S-\(clamped - 15)"
        }
        return "\(clamped)"
    }

    static func modeLabel(for level: UInt8, isZh: Bool) -> String {
        let clamped = min(level, 22)
        if clamped == 0 {
            return L10n.pick(isZh, "关闭", "Off")
        }
        if clamped >= 16 {
            return L10n.pick(isZh, "牵引绳", "Pull-String")
        }
        return L10n.pick(isZh, "平滑", "Smooth")
    }
}

struct ToolDescriptor: Identifiable, Hashable {
    let id: String
    let nameZh: String
    let nameEn: String
    let symbol: String
    let shortcut: String
    let section: Int

    func label(isZh: Bool) -> String { isZh ? nameZh : nameEn }

    static let railTools: [ToolDescriptor] = [
        // Section 0: Brush & Eraser family (9 tools)
        ToolDescriptor(id: "pen", nameZh: "勾线笔", nameEn: "Pen", symbol: "pencil.tip", shortcut: "B", section: 0),
        ToolDescriptor(id: "binary_pen", nameZh: "二值笔", nameEn: "Binary Pen", symbol: "dot.square", shortcut: "⇧B", section: 0),
        ToolDescriptor(id: "pencil", nameZh: "铅笔", nameEn: "Pencil", symbol: "pencil", shortcut: "N", section: 0),
        ToolDescriptor(id: "marker", nameZh: "马克笔", nameEn: "Marker", symbol: "highlighter", shortcut: "M", section: 0),
        ToolDescriptor(id: "watercolor", nameZh: "水彩笔", nameEn: "Watercolor", symbol: "paintbrush.pointed", shortcut: "W", section: 0),
        ToolDescriptor(id: "airbrush", nameZh: "喷枪", nameEn: "Airbrush", symbol: "sparkles", shortcut: "A", section: 0),
        ToolDescriptor(id: "smudge", nameZh: "涂抹", nameEn: "Smudge", symbol: "hand.draw", shortcut: "S", section: 0),
        ToolDescriptor(id: "blur", nameZh: "模糊笔", nameEn: "Blur", symbol: "drop.halffull", shortcut: "⇧R", section: 0),
        ToolDescriptor(id: "eraser", nameZh: "橡皮", nameEn: "Eraser", symbol: "eraser", shortcut: "E", section: 0),
        // Section 1: Fill, Gradient, Text & Eyedropper (5 tools)
        ToolDescriptor(id: "flood_fill", nameZh: "油漆桶", nameEn: "Fill", symbol: "drop.fill", shortcut: "G", section: 1),
        ToolDescriptor(id: "lasso_fill", nameZh: "套索填色", nameEn: "Lasso Fill", symbol: "lasso.badge.sparkles", shortcut: "⇧G", section: 1),
        ToolDescriptor(id: "gradient", nameZh: "渐变", nameEn: "Gradient", symbol: "circle.lefthalf.filled", shortcut: "J", section: 1),
        ToolDescriptor(id: "text", nameZh: "文字", nameEn: "Text", symbol: "textformat", shortcut: "T", section: 1),
        ToolDescriptor(id: "eyedropper", nameZh: "吸管", nameEn: "Eyedropper", symbol: "eyedropper", shortcut: "I", section: 1),
        // Section 2: Liquify (1 tool)
        ToolDescriptor(id: "liquify", nameZh: "液化", nameEn: "Liquify", symbol: "wind", shortcut: "⇧L", section: 2),
        // Section 3: Selection tools (6 tools)
        ToolDescriptor(id: "select_rect", nameZh: "矩形选区", nameEn: "Rect Select", symbol: "rectangle.dashed", shortcut: "U", section: 3),
        ToolDescriptor(id: "select_ellipse", nameZh: "椭圆选区", nameEn: "Ellipse Select", symbol: "circle.dashed", shortcut: "⇧U", section: 3),
        ToolDescriptor(id: "select_lasso", nameZh: "套索", nameEn: "Lasso", symbol: "lasso", shortcut: "Q", section: 3),
        ToolDescriptor(id: "magic_wand", nameZh: "魔棒", nameEn: "Magic Wand", symbol: "wand.and.stars", shortcut: "F", section: 3),
        ToolDescriptor(id: "selection_pen", nameZh: "选区笔", nameEn: "Selection Pen", symbol: "highlighter", shortcut: "Y", section: 3),
        ToolDescriptor(id: "selection_eraser", nameZh: "选区擦", nameEn: "Selection Eraser", symbol: "eraser.line.dashed", shortcut: "Z", section: 3),
        // Section 4: Vector tools (5 tools)
        ToolDescriptor(id: "vector_curve", nameZh: "矢量曲线", nameEn: "Curve", symbol: "point.topleft.down.to.point.bottomright.curvepath", shortcut: "O", section: 4),
        ToolDescriptor(id: "vector_line", nameZh: "矢量折线", nameEn: "Polyline", symbol: "scribble.variable", shortcut: "⇧O", section: 4),
        ToolDescriptor(id: "vector_edit", nameZh: "节点编辑", nameEn: "Anchor Edit", symbol: "cursorarrow.click.2", shortcut: "K", section: 4),
        ToolDescriptor(id: "vector_pressure", nameZh: "矢量笔压", nameEn: "Stroke Weight", symbol: "lineweight", shortcut: "P", section: 4),
        ToolDescriptor(id: "vector_eraser", nameZh: "矢量擦", nameEn: "Vector Eraser", symbol: "scissors", shortcut: "V", section: 4),
    ]

    static let brushFamilyTools: [ToolDescriptor] = railTools.filter { $0.section == 0 }

    static func byId(_ id: String) -> ToolDescriptor? {
        railTools.first { $0.id == id }
    }
}

struct BlendModeOption: Identifiable, Hashable {
    let id: String
    let nameZh: String
    let nameEn: String

    func label(isZh: Bool) -> String { isZh ? nameZh : nameEn }

    static let all: [BlendModeOption] = [
        BlendModeOption(id: "normal", nameZh: "正常", nameEn: "Normal"),
        BlendModeOption(id: "pass_through", nameZh: "穿透", nameEn: "Pass Through"),
        BlendModeOption(id: "multiply", nameZh: "正片叠底", nameEn: "Multiply"),
        BlendModeOption(id: "screen", nameZh: "滤色", nameEn: "Screen"),
        BlendModeOption(id: "overlay", nameZh: "叠加", nameEn: "Overlay"),
        BlendModeOption(id: "add_glow", nameZh: "发光/线性减淡", nameEn: "Add (Glow)"),
        BlendModeOption(id: "shade_shine", nameZh: "明暗对比", nameEn: "Shade/Shine"),
        BlendModeOption(id: "shade", nameZh: "阴影(Shade)", nameEn: "Shade"),
        BlendModeOption(id: "shine", nameZh: "高光(Shine)", nameEn: "Shine"),
        BlendModeOption(id: "binary_color", nameZh: "二值色彩", nameEn: "Binary Color"),
        BlendModeOption(id: "darken", nameZh: "变暗", nameEn: "Darken"),
        BlendModeOption(id: "lighten", nameZh: "变亮", nameEn: "Lighten"),
        BlendModeOption(id: "color_dodge", nameZh: "颜色减淡", nameEn: "Color Dodge"),
        BlendModeOption(id: "color_burn", nameZh: "颜色加深", nameEn: "Color Burn"),
        BlendModeOption(id: "linear_burn", nameZh: "线性加深", nameEn: "Linear Burn"),
        BlendModeOption(id: "soft_light", nameZh: "柔光", nameEn: "Soft Light"),
        BlendModeOption(id: "hard_light", nameZh: "强光", nameEn: "Hard Light"),
        BlendModeOption(id: "hue", nameZh: "色相", nameEn: "Hue"),
        BlendModeOption(id: "saturation", nameZh: "饱和度", nameEn: "Saturation"),
        BlendModeOption(id: "color", nameZh: "颜色", nameEn: "Color"),
        BlendModeOption(id: "luminosity", nameZh: "明度", nameEn: "Luminosity"),
    ]
}

private final class StudioHandleBox {
    private(set) var pointer: OpaquePointer?

    init() {
        self.pointer = saier_studio_create()
    }

    func invalidate() {
        guard let ptr = pointer else { return }
        pointer = nil
        saier_studio_detach_metal_layer(ptr)
        saier_studio_destroy(ptr)
    }

    deinit {
        invalidate()
    }
}

private final class CloudWatcherBox {
    var activeDocumentTransfers: [UUID: CloudCoordinateCancellable] = [:]
    var activeLibraryRequestID: UUID?
    var activeLibraryDirPath: String?
    var activeLibraryCancellable: CloudCoordinateCancellable?
    var watchedProjectPath: String?
    var projectPresenter: (any CloudFilePresenterToken)?
    var watchedLibraryPath: String?
    var libraryPresenter: (any CloudFilePresenterToken)?

    func cancelAllDocumentTransfers() {
        let items = Array(activeDocumentTransfers.values)
        activeDocumentTransfers.removeAll()
        for item in items {
            item.cancel()
        }
    }

    func invalidate() {
        cancelAllDocumentTransfers()
        activeLibraryRequestID = nil
        activeLibraryDirPath = nil
        activeLibraryCancellable?.cancel()
        activeLibraryCancellable = nil
        projectPresenter?.stop()
        projectPresenter = nil
        watchedProjectPath = nil
        libraryPresenter?.stop()
        libraryPresenter = nil
        watchedLibraryPath = nil
    }

    deinit {
        invalidate()
    }
}

struct MacSelectionOverlayPayload: Codable, Equatable, Sendable {
    var overlayRevision: UInt64 = 0
    var hasSelection: Bool = false
    var selectionDragActive: Bool = false
    var selectionLoopsScreen: [[[Float]]] = []
    var activeRectPreviewScreen: [[Float]]? = nil
    var activeLassoPreviewScreen: [[Float]] = []
    var activeSelectionPreviewClosed: Bool = false
    var activeLassoFillMode: Bool? = nil
    var activeSelectionDragOp: String? = nil
    var activeSelectionSizeDoc: [UInt32]? = nil
    var stabilizerGuideScreen: [[Float]]? = nil

    enum CodingKeys: String, CodingKey {
        case overlayRevision = "overlay_revision"
        case hasSelection = "has_selection"
        case selectionDragActive = "selection_drag_active"
        case selectionLoopsScreen = "selection_loops_screen"
        case activeRectPreviewScreen = "active_rect_preview_screen"
        case activeLassoPreviewScreen = "active_lasso_preview_screen"
        case activeSelectionPreviewClosed = "active_selection_preview_closed"
        case activeLassoFillMode = "active_lasso_fill_mode"
        case activeSelectionDragOp = "active_selection_drag_op"
        case activeSelectionSizeDoc = "active_selection_size_doc"
        case stabilizerGuideScreen = "stabilizer_guide_screen"
    }
}

@MainActor
@Observable
final class SelectionOverlayState {
    var hasSelection: Bool = false
    var selectionDragActive: Bool = false
    var committedCGPath: CGPath = CGMutablePath()
    var activeRectPreviewScreen: [[Float]]? = nil
    var activeLassoPreviewScreen: [[Float]] = []
    var activeSelectionPreviewClosed: Bool = false
    var activeLassoFillMode: Bool = false
    var activeSelectionDragOp: String? = nil
    var activeSelectionSizeDoc: [UInt32]? = nil
    var stabilizerGuideScreen: [[Float]]? = nil
    /// Monotonic counter incremented on every geometry update so the overlay redraws immediately.
    var geometryTick: UInt64 = 0

    @ObservationIgnored private var lastLoopsKey: [[[Float]]] = []
    @ObservationIgnored private var lastSegmentsKey: [[Float]] = []

    var hasCommittedPath: Bool { !committedCGPath.isEmpty }
    var hasActivePreview: Bool {
        activeRectPreviewScreen != nil || activeLassoPreviewScreen.count >= 2
    }

    func apply(payload: MacSelectionOverlayPayload) {
        if hasSelection != payload.hasSelection {
            hasSelection = payload.hasSelection
        }
        if selectionDragActive != payload.selectionDragActive {
            selectionDragActive = payload.selectionDragActive
        }
        if payload.selectionLoopsScreen != lastLoopsKey || !lastSegmentsKey.isEmpty {
            lastLoopsKey = payload.selectionLoopsScreen
            lastSegmentsKey = []
            committedCGPath = Self.buildCGPath(loops: payload.selectionLoopsScreen, segments: [])
        }
        activeRectPreviewScreen = payload.activeRectPreviewScreen
        activeLassoPreviewScreen = payload.activeLassoPreviewScreen
        activeSelectionPreviewClosed = payload.activeSelectionPreviewClosed
        activeLassoFillMode = payload.activeLassoFillMode ?? false
        activeSelectionDragOp = payload.activeSelectionDragOp
        activeSelectionSizeDoc = payload.activeSelectionSizeDoc
        stabilizerGuideScreen = payload.stabilizerGuideScreen
        geometryTick &+= 1
    }

    func apply(snapshot snap: MacStudioSnapshot) {
        let loops = snap.resolvedSelectionLoopsScreen
        let segments = loops.isEmpty ? snap.selectionSegmentsScreen : []
        if hasSelection != snap.hasSelection {
            hasSelection = snap.hasSelection
        }
        if selectionDragActive != snap.isSelectionDragActive {
            selectionDragActive = snap.isSelectionDragActive
        }
        if loops != lastLoopsKey || segments != lastSegmentsKey {
            lastLoopsKey = loops
            lastSegmentsKey = segments
            committedCGPath = Self.buildCGPath(loops: loops, segments: segments)
        }
        activeRectPreviewScreen = snap.activeRectPreviewScreen
        activeLassoPreviewScreen = snap.resolvedActiveLassoPreviewScreen
        activeSelectionPreviewClosed = snap.isActiveSelectionPreviewClosed
        activeLassoFillMode = snap.activeLassoFillMode ?? false
        activeSelectionDragOp = snap.activeSelectionDragOp
        activeSelectionSizeDoc = snap.activeSelectionSizeDoc
        stabilizerGuideScreen = snap.stabilizerGuideScreen
        geometryTick &+= 1
    }

    private static func buildCGPath(loops: [[[Float]]], segments: [[Float]]) -> CGPath {
        let path = CGMutablePath()
        if !loops.isEmpty {
            for loop in loops where loop.count >= 3 {
                var started = false
                for pt in loop where pt.count == 2 {
                    let cgPt = CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
                    if !started {
                        path.move(to: cgPt)
                        started = true
                    } else {
                        path.addLine(to: cgPt)
                    }
                }
                if started {
                    path.closeSubpath()
                }
            }
        } else if !segments.isEmpty {
            for seg in segments where seg.count == 4 {
                path.move(to: CGPoint(x: CGFloat(seg[0]), y: CGFloat(seg[1])))
                path.addLine(to: CGPoint(x: CGFloat(seg[2]), y: CGFloat(seg[3])))
            }
        }
        return path
    }
}

@MainActor
@Observable
final class ViewportHudState {
    var zoom: Float = 1.0
    var rotationDeg: Float = 0.0
    var panX: Float = 0.0
    var panY: Float = 0.0
    var flipH: Bool = false

    var zoomPercent: Int {
        guard zoom.isFinite else { return 100 }
        return max(1, Int((zoom * 100.0).rounded()))
    }

    var rotationWholeDeg: Int {
        guard rotationDeg.isFinite else { return 0 }
        return Int(rotationDeg.rounded())
    }

    func update(zoom: Float, rotationDeg: Float, panX: Float, panY: Float, flipH: Bool) {
        let safeZoom = zoom.isFinite && zoom > 0 ? zoom : 1.0
        let safeRot = rotationDeg.isFinite ? rotationDeg : 0.0
        let safePanX = panX.isFinite ? panX : 0.0
        let safePanY = panY.isFinite ? panY : 0.0
        if self.zoom != safeZoom { self.zoom = safeZoom }
        if self.rotationDeg != safeRot { self.rotationDeg = safeRot }
        if self.panX != safePanX { self.panX = safePanX }
        if self.panY != safePanY { self.panY = safePanY }
        if self.flipH != flipH { self.flipH = flipH }
    }
}

/// Isolated observable state slice for the native layer outline so unrelated studio snapshot
/// changes (brush params, color wheel, cursor hover, selection overlays) never trigger layer list updates.
@MainActor
@Observable
final class LayerListState {
    private var allLayers: [MacLayerItem] = []
    var layers: [MacLayerItem] = []
    var thumbnails: [UInt64: CGImage] = [:]
    var thumbnailRevs: [UInt64: UInt64] = [:]
    var isZh: Bool = true
    var filterQuery: String = ""
    var updateGeneration: UInt64 = 0

    private static func filter(_ items: [MacLayerItem], query: String) -> [MacLayerItem] {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return items }
        let lowered = trimmed.lowercased()
        return items.filter { $0.name.lowercased().contains(lowered) }
    }

    func syncLayers(_ nextLayers: [MacLayerItem], isZh nextIsZh: Bool) {
        let filtered = Self.filter(nextLayers, query: filterQuery)
        guard allLayers != nextLayers || layers != filtered || isZh != nextIsZh else { return }
        allLayers = nextLayers
        layers = filtered
        isZh = nextIsZh
        updateGeneration &+= 1
    }

    func syncFilter(_ nextQuery: String) {
        guard filterQuery != nextQuery else { return }
        filterQuery = nextQuery
        let filtered = Self.filter(allLayers, query: nextQuery)
        if layers != filtered {
            layers = filtered
            updateGeneration &+= 1
        }
    }

    func updateThumbnails(_ nextThumbnails: [UInt64: CGImage], revs: [UInt64: UInt64]) {
        thumbnails = nextThumbnails
        thumbnailRevs = revs
        updateGeneration &+= 1
    }

    func clearThumbnails() {
        guard !thumbnails.isEmpty || !thumbnailRevs.isEmpty else { return }
        thumbnails = [:]
        thumbnailRevs = [:]
        updateGeneration &+= 1
    }
}

struct CloudSnapshotExportDTO: Decodable, Sendable {
    let ok: Bool
    let error: String?
    let stagingDir: String
    let stagingPath: String
    let suggestedTitle: String
    let canvasWidth: UInt32
    let canvasHeight: UInt32
    let sizeBytes: UInt64
    let sha256: String
    let includedTimelapse: Bool
    let writtenTiles: Int

    enum CodingKeys: String, CodingKey {
        case ok, error, sha256
        case stagingDir = "staging_dir"
        case stagingPath = "staging_path"
        case suggestedTitle = "suggested_title"
        case canvasWidth = "canvas_width"
        case canvasHeight = "canvas_height"
        case sizeBytes = "size_bytes"
        case includedTimelapse = "included_timelapse"
        case writtenTiles = "written_tiles"
    }

    init(
        ok: Bool = true,
        error: String? = nil,
        stagingDir: String,
        stagingPath: String,
        suggestedTitle: String = "Untitled",
        canvasWidth: UInt32 = 1024,
        canvasHeight: UInt32 = 1024,
        sizeBytes: UInt64,
        sha256: String = "",
        includedTimelapse: Bool = false,
        writtenTiles: Int = 0
    ) {
        self.ok = ok
        self.error = error
        self.stagingDir = stagingDir
        self.stagingPath = stagingPath
        self.suggestedTitle = suggestedTitle
        self.canvasWidth = canvasWidth
        self.canvasHeight = canvasHeight
        self.sizeBytes = sizeBytes
        self.sha256 = sha256
        self.includedTimelapse = includedTimelapse
        self.writtenTiles = writtenTiles
    }
}

@MainActor
@Observable
final class StudioModel {
    private struct DocumentImageCacheKey: Equatable {
        let tabId: UInt64
        let generation: UInt64
    }

    private struct PanelSyncSignature: Equatable {
        let isImmersive: Bool
        let isZh: Bool
        let themeMode: String
        let refVisible: Bool
        let splitMode: String
        let showFilterPanel: Bool
        let workspaceLayout: MacWorkspaceLayout
    }

    private let handleBox = StudioHandleBox()
    var snapshot = MacStudioSnapshot()
    let viewportHud = ViewportHudState()
    let selectionOverlay = SelectionOverlayState()
    let layerListState = LayerListState()
    var layerThumbnails: [UInt64: CGImage] = [:]
    var navigatorImage: CGImage? = nil
    var referenceImage: CGImage? = nil
    var splitPreviewImage: CGImage? = nil
    var cloudTransferStatus: CloudTransferStatus? = nil
    var cloudTransferError: String? = nil
    var autosaveRecoveryError: String? = nil
    var isImmersive: Bool = false {
        didSet { notifyPanelSyncIfNeeded() }
    }
    var isCanvasPointerActive: Bool = false
    var hasModalSheetOrPopoverOpen: Bool {
        showResizeSheet || showBlenderPopover || showQuickAccessMenu || showOperationAssistant
            || showSaveWorkspaceSheet || showAiCleanupSheet || showCloudArtworksSheet
            || showWelcomeHubSheet || showShortcutsSheet || showFeedbackSheet
            || showNewCanvasTemplateSheet || showBrushMarketplaceSheet || showPrintMockup3DSheet
            || pendingPluginAction != nil
    }
    var showFilterPanel: Bool = false {
        didSet { notifyPanelSyncIfNeeded() }
    }
    var showResizeSheet: Bool = false
    var showBlenderPopover: Bool = false
    var showQuickAccessMenu: Bool = false
    var showOperationAssistant: Bool = false
    @ObservationIgnored var operationIndex: OperationIndex?
    @ObservationIgnored var pendingOperation: OperationMenu?
    var showSaveWorkspaceSheet: Bool = false
    var showAiCleanupSheet: Bool = false
    var showCloudArtworksSheet: Bool = false
    var showWelcomeHubSheet: Bool = false
    var showNewCanvasTemplateSheet: Bool = false
    var showPrintMockup3DSheet: Bool = false
    var showBrushMarketplaceSheet: Bool = false
    private var cachedPrintTemplates: [MacPrintTemplatePreset]? = nil

    var printTemplatePresets: [MacPrintTemplatePreset] {
        if let cachedPrintTemplates {
            return cachedPrintTemplates
        }
        guard let cPtr = saier_studio_print_templates_json() else {
            return []
        }
        defer { saier_studio_free_string(cPtr) }
        let json = String(cString: cPtr)
        let decoded = (try? JSONDecoder().decode([MacPrintTemplatePreset].self, from: Data(json.utf8))) ?? []
        cachedPrintTemplates = decoded
        return decoded
    }
    var showShortcutsSheet: Bool = false
    var showFeedbackSheet: Bool = false
    var feedbackPresetCrash: Bool = false
    var pendingPluginAction: PendingPluginAction? = nil
    var layerSearchQuery: String = "" {
        didSet { layerListState.syncFilter(layerSearchQuery) }
    }

    @ObservationIgnored weak var hostWindow: NSWindow?
    @ObservationIgnored var cloudCoordinator: any CloudDocumentCoordinating = LiveCloudDocumentCoordinator()
    @ObservationIgnored private let cloudWatcherBox = CloudWatcherBox()
    @ObservationIgnored private let snapshotDecoder = JSONDecoder()
    @ObservationIgnored var panelPresenter: ((() -> NSSavePanel, @escaping @MainActor () -> Void, @escaping @MainActor (URL) -> Void) -> Void)?
    @ObservationIgnored var onRequestRender: (() -> Void)?
    @ObservationIgnored var onStateChanged: (() -> Void)?
    @ObservationIgnored var onFocusFloatingPanel: ((StudioPanelID) -> Void)?
    @ObservationIgnored var onExportPsdPanelRequested: (() -> Void)? = nil
    @ObservationIgnored var onBeforeShutdown: (() -> Void)?
    @ObservationIgnored private var syncedRevision: UInt64 = 0
    @ObservationIgnored private var syncedViewportRevision: UInt64 = 0
    @ObservationIgnored private var syncedSelectionOverlayRevision: UInt64 = 0
    @ObservationIgnored private var syncedImageDocKey: DocumentImageCacheKey? = nil
    @ObservationIgnored private var syncedThumbsRev: UInt64? = nil
    @ObservationIgnored private var syncedLayerThumbRevs: [UInt64: UInt64] = [:]
    @ObservationIgnored private var syncedNavRev: UInt64? = nil
    @ObservationIgnored private var syncedRefImgRev: UInt64? = nil
    @ObservationIgnored private var syncedSplitRev: UInt64? = nil
    @ObservationIgnored private var cachedSystemFonts: [String] = []
    @ObservationIgnored private var lastPanelSyncSignature: PanelSyncSignature? = nil
    @ObservationIgnored var hadViewportOverlays: Bool = false
    @ObservationIgnored var debugSnapshotDecodeCount: Int = 0
    @ObservationIgnored var debugImageRefreshCount: Int = 0
    @ObservationIgnored var debugLayerThumbnailCopyCount: Int = 0
    @ObservationIgnored private var appearanceObserver: NSKeyValueObservation?
    @ObservationIgnored private var bgPollTimer: Timer?
    @ObservationIgnored private var detachedUpdateCompletion: ((MacUpdateView) -> Void)?
    @ObservationIgnored private var didDiscardOwnedAutosaves = false
    @ObservationIgnored private var pendingAutosavePoll = false
    @ObservationIgnored private var autosaveTimer: Timer?
    @ObservationIgnored private var isDestroyed = false

    var activeHandle: OpaquePointer? {
        isDestroyed ? nil : handleBox.pointer
    }

    var hasAnyUnsavedChanges: Bool {
        snapshot.hasUnsavedChanges || snapshot.tabs.contains(where: { $0.dirty })
    }

    var dirtyTabCount: Int {
        let count = snapshot.tabs.filter(\.dirty).count
        if count > 0 { return count }
        return snapshot.hasUnsavedChanges ? 1 : 0
    }

    static func resolvedNSAppearance(for themeMode: String) -> NSAppearance? {
        switch themeMode {
        case "dark":
            return NSAppearance(named: .darkAqua)
        case "light":
            return NSAppearance(named: .aqua)
        default:
            return nil
        }
    }

    static func syncAppAppearance(for themeMode: String) {
        guard let app = NSApp else { return }
        let target = resolvedNSAppearance(for: themeMode)
        if app.appearance?.name != target?.name {
            app.appearance = target
        }
    }

    var isZh: Bool {
        snapshot.locale.lowercased().hasPrefix("zh")
    }

    var resolvedSystemFonts: [String] {
        if !snapshot.systemFonts.isEmpty {
            return snapshot.systemFonts
        }
        return cachedSystemFonts
    }

    var preferredColorScheme: ColorScheme? {
        switch snapshot.themeMode {
        case "dark": return .dark
        case "light": return .light
        default: return nil
        }
    }

    var documentTitle: String {
        if let activeTab = snapshot.tabs.first(where: { $0.active }), !activeTab.title.isEmpty {
            return activeTab.title
        }
        if let path = snapshot.currentProjectPath, !path.isEmpty {
            return URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent
        }
        return L10n.pick(isZh, "未命名画布", "Untitled")
    }

    var documentSubtitle: String {
        "\(snapshot.canvasWidth)×\(snapshot.canvasHeight) · \(Int((snapshot.zoom * 100.0).rounded()))%"
    }

    func shortcutLabel(for tool: ToolDescriptor) -> String {
        snapshot.toolShortcuts[tool.id] ?? tool.shortcut
    }

    func matchesExportPsdShortcut(code: String, cmdOrCtrl: Bool, shift: Bool, alt: Bool) -> Bool {
        snapshot.exportPsdShortcut?.matches(code: code, cmdOrCtrl: cmdOrCtrl, shift: shift, alt: alt) ?? false
    }

    var primaryColor: Color {
        let c = snapshot.color
        guard c.count >= 3 else { return .black }
        return Color(.sRGB, red: Double(c[0]), green: Double(c[1]), blue: Double(c[2]), opacity: 1.0)
    }

    var secondaryColor: Color {
        let c = snapshot.secondaryColor
        guard c.count >= 3 else { return .white }
        return Color(.sRGB, red: Double(c[0]), green: Double(c[1]), blue: Double(c[2]), opacity: 1.0)
    }

    init() {
        syncFromEngine(force: true)
    }

    func startAppearanceObservation() {
        guard !isDestroyed else { return }
        if appearanceObserver == nil {
            syncSystemAppearance()
            appearanceObserver = NSApplication.shared.observe(\.effectiveAppearance, options: [.new]) { [weak self] _, _ in
                Task { @MainActor [weak self] in
                    self?.syncSystemAppearance()
                }
            }
        }
        startBackgroundPolling()
        if autosaveTimer == nil {
            autosaveTimer = Timer.scheduledTimer(withTimeInterval: 30.0, repeats: true) { [weak self] _ in
                Task { @MainActor [weak self] in
                    self?.autosaveTick()
                }
            }
        }
    }

    private func autosaveTick() {
        requestAutosaveIfDirty()
    }

    func requestAutosaveIfDirty() {
        guard !didDiscardOwnedAutosaves, hasAnyUnsavedChanges, let handle = activeHandle else { return }
        if saier_studio_request_autosave_if_dirty(handle) {
            pendingAutosavePoll = true
            startBackgroundPolling()
        } else if pendingAutosavePoll || snapshot.autosaveInFlight {
            // The request itself may have consumed the last completion.
            syncFromEngine(force: true, refreshImages: false)
        }
    }

    func flushAutosaveSync() {
        guard !didDiscardOwnedAutosaves, hasAnyUnsavedChanges, let handle = activeHandle else { return }
        saier_studio_autosave_if_dirty(handle)
        syncFromEngine(force: true, refreshImages: false)
    }

    private func startBackgroundPolling() {
        guard bgPollTimer == nil else { return }
        bgPollTimer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.pollBackgroundIfActive()
            }
        }
    }

    private func pollBackgroundIfActive() {
        guard let handle = activeHandle else { return }
        if let completion = detachedUpdateCompletion {
            if snapshot.update.isBusy || pendingAutosavePoll || snapshot.autosaveInFlight,
               saier_studio_poll_background(handle) {
                syncFromEngine(force: true, refreshImages: false)
            }
            if !snapshot.update.isBusy {
                detachedUpdateCompletion = nil
                completion(snapshot.update)
            }
            return
        }
        guard pendingAutosavePoll || snapshot.autosaveInFlight
            || snapshot.backgroundJobLabel != nil
            || snapshot.aiCleanupRunning
            || snapshot.proposalInkingAnimProgress != nil
            || snapshot.blenderBridge.running
            || snapshot.blenderBridge.installInProgress
            || snapshot.components.contains(where: { $0.state == "installing" })
            || snapshot.update.isBusy else { return }
        if saier_studio_poll_background(handle) {
            syncFromEngine(force: true)
            onRequestRender?()
        }
    }

    func finishUpdateAfterWindowCloses(_ completion: @escaping (MacUpdateView) -> Void) {
        onBeforeShutdown?()
        onBeforeShutdown = nil
        onRequestRender = nil
        onStateChanged = nil
        onFocusFloatingPanel = nil
        autosaveTimer?.invalidate()
        cloudWatcherBox.invalidate()
        dispatch(["type": "release_untitled_canvas_numbers"])
        detachedUpdateCompletion = completion
        startBackgroundPolling()
    }

    func shutdown() {
        guard !isDestroyed else { return }
        onBeforeShutdown?()
        onBeforeShutdown = nil
        onRequestRender = nil
        onStateChanged = nil
        onFocusFloatingPanel = nil
        detachedUpdateCompletion = nil
        isDestroyed = true
        cloudWatcherBox.invalidate()
        cloudTransferStatus = nil
        cloudTransferError = nil
        autosaveTimer?.invalidate()
        autosaveTimer = nil
        bgPollTimer?.invalidate()
        bgPollTimer = nil
        appearanceObserver?.invalidate()
        appearanceObserver = nil
        handleBox.invalidate()
    }

    func syncSystemAppearance() {
        guard activeHandle != nil else { return }
        Self.syncAppAppearance(for: snapshot.themeMode)
        guard NSApp?.appearance == nil else { return }
        let match = NSApplication.shared.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua])
        let prefersLight = match != .darkAqua
        dispatch(["type": "set_system_appearance", "prefers_light": prefersLight])
    }

    private func notifyPanelSyncIfNeeded(force: Bool = false) {
        let sig = PanelSyncSignature(
            isImmersive: isImmersive,
            isZh: isZh,
            themeMode: snapshot.themeMode,
            refVisible: snapshot.refImage.visible,
            splitMode: snapshot.splitPreview.mode,
            showFilterPanel: showFilterPanel,
            workspaceLayout: snapshot.workspaceLayout
        )
        if force || sig != lastPanelSyncSignature {
            let themeChanged = force || sig.themeMode != lastPanelSyncSignature?.themeMode
            lastPanelSyncSignature = sig
            if themeChanged {
                Self.syncAppAppearance(for: sig.themeMode)
            }
            onStateChanged?()
        }
    }

    @discardableResult
    func syncSelectionOverlayFromEngine(force: Bool = false) -> Bool {
        guard let handle = activeHandle else { return false }
        let rev = saier_studio_get_selection_overlay_revision(handle)
        if !force && rev == syncedSelectionOverlayRevision {
            return false
        }
        guard let cStr = saier_studio_copy_selection_overlay_json(handle) else { return false }
        defer { saier_studio_free_string(cStr) }
        let data = Data(String(cString: cStr).utf8)
        guard let decoded = try? snapshotDecoder.decode(MacSelectionOverlayPayload.self, from: data) else {
            return false
        }
        syncedSelectionOverlayRevision = decoded.overlayRevision
        selectionOverlay.apply(payload: decoded)
        return true
    }

    @discardableResult
    func syncViewportFromEngine(force: Bool = false) -> (changed: Bool, hasOverlays: Bool) {
        guard let handle = activeHandle else { return (false, false) }
        var state = SaierViewportState()
        guard saier_studio_get_viewport_state(handle, &state) else { return (false, false) }
        let changed = force || state.viewport_revision != syncedViewportRevision
        if changed {
            syncedViewportRevision = state.viewport_revision
            viewportHud.update(
                zoom: state.zoom,
                rotationDeg: state.rotation_deg,
                panX: state.pan_x,
                panY: state.pan_y,
                flipH: state.flip_h
            )
        }
        return (changed, state.has_viewport_overlays)
    }

    private func hasPendingImageRefreshes(for snap: MacStudioSnapshot) -> Bool {
        let docKey = activeDocumentImageCacheKey(for: snap)
        if docKey != syncedImageDocKey {
            return true
        }
        return syncedThumbsRev != snap.thumbnailsRev
            || syncedNavRev != snap.navigatorRev
            || syncedRefImgRev != snap.refImage.rev
            || syncedSplitRev != snap.splitPreview.rev
    }

    private func activeDocumentImageCacheKey(for snap: MacStudioSnapshot) -> DocumentImageCacheKey? {
        snap.tabs.first(where: { $0.active }).map {
            DocumentImageCacheKey(tabId: $0.id, generation: $0.documentGeneration)
        }
    }

    private func invalidateDocumentImageCaches(for docKey: DocumentImageCacheKey?) {
        syncedImageDocKey = docKey
        syncedThumbsRev = nil
        syncedLayerThumbRevs = [:]
        syncedNavRev = nil
        syncedSplitRev = nil
        layerThumbnails = [:]
        layerListState.clearThumbnails()
        navigatorImage = nil
        splitPreviewImage = nil
    }

    private func syncImagesIfNeeded(for snap: MacStudioSnapshot) {
        let docKey = activeDocumentImageCacheKey(for: snap)
        if docKey != syncedImageDocKey {
            invalidateDocumentImageCaches(for: docKey)
        }

        if syncedThumbsRev != snap.thumbnailsRev {
            if refreshLayerThumbnails(for: snap.layers) {
                syncedThumbsRev = snap.thumbnailsRev
                debugImageRefreshCount += 1
            }
        }
        if syncedNavRev != snap.navigatorRev {
            if refreshNavigatorImage() {
                syncedNavRev = snap.navigatorRev
                debugImageRefreshCount += 1
            }
        }
        if !snap.refImage.loaded {
            if referenceImage != nil {
                referenceImage = nil
            }
            syncedRefImgRev = snap.refImage.rev
        } else if syncedRefImgRev != snap.refImage.rev {
            if refreshReferenceImage() {
                syncedRefImgRev = snap.refImage.rev
                debugImageRefreshCount += 1
            }
        }
        if snap.splitPreview.mode == "off" {
            if splitPreviewImage != nil {
                splitPreviewImage = nil
            }
            syncedSplitRev = snap.splitPreview.rev
        } else if syncedSplitRev != snap.splitPreview.rev {
            if refreshSplitPreviewImage() {
                syncedSplitRev = snap.splitPreview.rev
                debugImageRefreshCount += 1
            }
        }
    }

    @discardableResult
    func syncFromEngine(force: Bool = false, refreshImages: Bool = true) -> Bool {
        guard let handle = activeHandle else { return false }
        let rev = saier_studio_get_state_revision(handle)
        let pendingImages = refreshImages && hasPendingImageRefreshes(for: snapshot)
        if !force && rev == syncedRevision {
            if pendingImages {
                syncImagesIfNeeded(for: snapshot)
            }
            return false
        }
        guard let cStr = saier_studio_copy_state_json(handle) else { return false }
        defer { saier_studio_free_string(cStr) }
        let jsonString = String(cString: cStr)
        guard let data = jsonString.data(using: .utf8),
              let decoded = try? snapshotDecoder.decode(MacStudioSnapshot.self, from: data) else {
            return false
        }
        if !decoded.systemFonts.isEmpty {
            cachedSystemFonts = decoded.systemFonts
        }
        if didDiscardOwnedAutosaves && (
            decoded.activeTabIndex != snapshot.activeTabIndex
                || decoded.tabs.map(\.id) != snapshot.tabs.map(\.id)
                || zip(decoded.tabs, snapshot.tabs).contains { tab, previous in
                    tab.documentGeneration != previous.documentGeneration
                        || tab.headCommitID != previous.headCommitID
                }
        ) {
            didDiscardOwnedAutosaves = false
        }
        pendingAutosavePoll = decoded.autosaveInFlight
        snapshot = decoded
        syncedRevision = rev
        debugSnapshotDecodeCount += 1
        syncedSelectionOverlayRevision = saier_studio_get_selection_overlay_revision(handle)
        selectionOverlay.apply(snapshot: decoded)
        layerListState.syncLayers(decoded.layers, isZh: decoded.locale.lowercased().hasPrefix("zh"))

        var vpState = SaierViewportState()
        if saier_studio_get_viewport_state(handle, &vpState) {
            syncedViewportRevision = vpState.viewport_revision
            hadViewportOverlays = vpState.has_viewport_overlays
            viewportHud.update(
                zoom: vpState.zoom,
                rotationDeg: vpState.rotation_deg,
                panX: vpState.pan_x,
                panY: vpState.pan_y,
                flipH: vpState.flip_h
            )
        } else {
            viewportHud.update(
                zoom: decoded.zoom,
                rotationDeg: decoded.rotationDeg,
                panX: viewportHud.panX,
                panY: viewportHud.panY,
                flipH: decoded.flipH
            )
        }

        if refreshImages {
            syncImagesIfNeeded(for: decoded)
        } else if activeDocumentImageCacheKey(for: decoded) != syncedImageDocKey {
            invalidateDocumentImageCaches(for: activeDocumentImageCacheKey(for: decoded))
        }
        syncCloudWatchers(for: decoded)
        notifyPanelSyncIfNeeded()
        return true
    }

    @discardableResult
    private func refreshSplitPreviewImage() -> Bool {
        guard let handle = activeHandle else { return false }
        var w: UInt32 = 0
        var h: UInt32 = 0
        guard saier_studio_get_split_preview_size(handle, &w, &h), w > 0, h > 0 else {
            splitPreviewImage = nil
            return snapshot.splitPreview.mode == "off"
        }
        var buffer = [UInt8](repeating: 0, count: Int(w) * Int(h) * 4)
        var outW: UInt32 = 0
        var outH: UInt32 = 0
        let ok = buffer.withUnsafeMutableBytes { raw in
            guard let base = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return false }
            return saier_studio_copy_split_preview_rgba(handle, base, raw.count, &outW, &outH)
        }
        if ok, outW > 0, outH > 0, let img = Self.makeCGImage(rgba: buffer, width: Int(outW), height: Int(outH)) {
            splitPreviewImage = img
            return true
        }
        return false
    }

    @discardableResult
    private func refreshReferenceImage() -> Bool {
        guard let handle = activeHandle else { return false }
        var w: UInt32 = 0
        var h: UInt32 = 0
        guard saier_studio_get_reference_image_size(handle, &w, &h), w > 0, h > 0 else {
            referenceImage = nil
            return !snapshot.refImage.loaded
        }
        var buffer = [UInt8](repeating: 0, count: Int(w) * Int(h) * 4)
        var outW: UInt32 = 0
        var outH: UInt32 = 0
        let ok = buffer.withUnsafeMutableBytes { raw in
            guard let base = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return false }
            return saier_studio_copy_reference_image_rgba(handle, base, raw.count, &outW, &outH)
        }
        if ok, outW > 0, outH > 0, let img = Self.makeCGImage(rgba: buffer, width: Int(outW), height: Int(outH)) {
            referenceImage = img
            return true
        }
        return false
    }

    @discardableResult
    private func refreshLayerThumbnails(for layers: [MacLayerItem]) -> Bool {
        guard let handle = activeHandle else { return false }
        let side = 48
        var buffer = [UInt8](repeating: 0, count: side * side * 4)
        var next = layerThumbnails
        var nextRevs = syncedLayerThumbRevs
        var expectedIds = Set<UInt64>()
        expectedIds.reserveCapacity(layers.count)
        var outW: UInt32 = 0
        var outH: UInt32 = 0
        var allExpectedSucceeded = true
        var mutated = false

        for layer in layers {
            let expectsThumbnail = !layer.isGroup && !layer.isAdjustment && layer.kindId != "ruler"
            guard expectsThumbnail else { continue }
            expectedIds.insert(layer.id)

            // Incremental O(1) thumbnail sync: skip unchanged layers when their per-layer revision matches.
            let rev = layer.thumbnailRev
            if rev > 0, nextRevs[layer.id] == rev, next[layer.id] != nil {
                continue
            }

            let ok = buffer.withUnsafeMutableBytes { raw in
                guard let base = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return false }
                return saier_studio_copy_layer_thumbnail_rgba(handle, layer.id, base, raw.count, &outW, &outH)
            }
            if ok, outW > 0, outH > 0, let img = Self.makeCGImage(rgba: buffer, width: Int(outW), height: Int(outH)) {
                next[layer.id] = img
                nextRevs[layer.id] = rev > 0 ? rev : (nextRevs[layer.id] ?? 0) &+ 1
                debugLayerThumbnailCopyCount += 1
                mutated = true
            } else {
                allExpectedSucceeded = false
            }
        }

        // Evict deleted or non-thumbnail layers without touching surviving entries.
        let staleIds = next.keys.filter { !expectedIds.contains($0) }
        if !staleIds.isEmpty {
            for id in staleIds {
                next.removeValue(forKey: id)
                nextRevs.removeValue(forKey: id)
            }
            mutated = true
        }

        syncedLayerThumbRevs = nextRevs
        if mutated || layerThumbnails.isEmpty != next.isEmpty {
            layerThumbnails = next
            layerListState.updateThumbnails(next, revs: nextRevs)
        }
        return allExpectedSucceeded
    }

    @discardableResult
    private func refreshNavigatorImage() -> Bool {
        guard let handle = activeHandle else { return false }
        let side = 256
        var buffer = [UInt8](repeating: 0, count: side * side * 4)
        var outW: UInt32 = 0
        var outH: UInt32 = 0
        let ok = buffer.withUnsafeMutableBytes { raw in
            guard let base = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return false }
            return saier_studio_copy_navigator_rgba(handle, base, raw.count, &outW, &outH)
        }
        if ok, outW > 0, outH > 0, let img = Self.makeCGImage(rgba: buffer, width: Int(outW), height: Int(outH)) {
            navigatorImage = img
            return true
        }
        return false
    }

    private static func makeCGImage(rgba: [UInt8], width: Int, height: Int) -> CGImage? {
        let byteCount = width * height * 4
        guard byteCount > 0, rgba.count >= byteCount else { return nil }
        // Convert straight RGBA8 to premultiplied RGBA8 once up front so CoreAnimation/Metal
        // composites thumbnails directly without per-frame software premultiplication.
        var premul = Data(count: byteCount)
        premul.withUnsafeMutableBytes { dstRaw in
            rgba.withUnsafeBytes { srcRaw in
                guard let dst = dstRaw.bindMemory(to: UInt8.self).baseAddress,
                      let src = srcRaw.bindMemory(to: UInt8.self).baseAddress else { return }
                var i = 0
                while i < byteCount {
                    let a = UInt16(src[i + 3])
                    if a == 255 {
                        dst[i] = src[i]
                        dst[i + 1] = src[i + 1]
                        dst[i + 2] = src[i + 2]
                        dst[i + 3] = 255
                    } else if a == 0 {
                        dst[i] = 0
                        dst[i + 1] = 0
                        dst[i + 2] = 0
                        dst[i + 3] = 0
                    } else {
                        dst[i] = UInt8((UInt16(src[i]) * a + 127) / 255)
                        dst[i + 1] = UInt8((UInt16(src[i + 1]) * a + 127) / 255)
                        dst[i + 2] = UInt8((UInt16(src[i + 2]) * a + 127) / 255)
                        dst[i + 3] = UInt8(a)
                    }
                    i += 4
                }
            }
        }
        guard let provider = CGDataProvider(data: premul as CFData) else { return nil }
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue)
        return CGImage(
            width: width,
            height: height,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: width * 4,
            space: colorSpace,
            bitmapInfo: bitmapInfo,
            provider: provider,
            decode: nil,
            shouldInterpolate: true,
            intent: .defaultIntent
        )
    }

    @discardableResult
    func dispatch(_ payload: [String: Any], refreshOnFailure: Bool = true) -> Bool {
        guard let handle = activeHandle,
              let data = try? JSONSerialization.data(withJSONObject: payload),
              let json = String(data: data, encoding: .utf8) else {
            return false
        }
        let ok = json.withCString { cStr in
            saier_studio_dispatch_command_json(handle, cStr)
        }
        if ok || refreshOnFailure {
            syncFromEngine(force: true)
        }
        if ok {
            onRequestRender?()
        }
        return ok
    }

    // MARK: - High-level Intent Helpers

    @discardableResult func selectTool(_ tool: String) -> Bool { dispatch(["type": "select_tool", "tool": tool]) }
    func setLassoFillFeather(_ px: Float) { dispatch(["type": "set_lasso_fill_feather", "px": px]) }
    func setBrushRadius(_ value: Float) { dispatch(["type": "set_brush_radius", "value": value]) }
    func setBrushOpacity(_ value: Float) { dispatch(["type": "set_brush_opacity", "value": value]) }
    func setBrushHardness(_ value: Float) { dispatch(["type": "set_brush_hardness", "value": value]) }
    func setStabilizerLevel(_ level: UInt8) { dispatch(["type": "set_stabilizer_level", "level": Int(level)]) }
    func setPressureAffectsSize(_ enabled: Bool) { dispatch(["type": "set_pressure_affects_size", "enabled": enabled]) }
    func setPressureAffectsOpacity(_ enabled: Bool) { dispatch(["type": "set_pressure_affects_opacity", "enabled": enabled]) }

    func setColorRGBA(_ rgba: [Float]) {
        dispatch(["type": "set_color", "rgba": rgba.map { Double($0) }])
    }

    func setColor(_ swiftColor: Color) {
        guard let ns = NSColor(swiftColor).usingColorSpace(.sRGB) else { return }
        setColorRGBA([Float(ns.redComponent), Float(ns.greenComponent), Float(ns.blueComponent), 1.0])
    }

    func swapColors() { dispatch(["type": "swap_colors"]) }
    func toggleTransparentErase() { dispatch(["type": "toggle_transparent_color"]) }
    func addCurrentColorSwatch() {
        dispatch(["type": "add_user_swatch", "rgba": snapshot.color.map { Double($0) }])
    }

    func undo() { dispatch(["type": "undo"]) }
    func redo() { dispatch(["type": "redo"]) }
    @discardableResult func resetView() -> Bool { dispatch(["type": "reset_view"]) }
    func zoomBy(_ factor: Float) { dispatch(["type": "zoom_by", "factor": factor]) }
    @discardableResult func zoomActualPixels() -> Bool { dispatch(["type": "zoom_actual_pixels"]) }
    @discardableResult func toggleFlipHorizontal() -> Bool { dispatch(["type": "toggle_flip_horizontal"]) }
    func rotateByDeg(_ deg: Float) { dispatch(["type": "rotate_by_deg", "deg": deg]) }
    @discardableResult func resetRotation() -> Bool { dispatch(["type": "reset_rotation"]) }
    @discardableResult func toggleGrid() -> Bool { dispatch(["type": "toggle_grid"]) }
    func toggleTheme() { dispatch(["type": "toggle_theme"]) }
    func setThemeMode(_ mode: String) {
        Self.syncAppAppearance(for: mode)
        let match = NSApplication.shared.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua])
        let prefersLight = match != .darkAqua
        dispatch(["type": "set_theme_mode", "mode": mode, "prefers_light": prefersLight])
    }
    func toggleImmersive() {
        isImmersive.toggle()
    }
    func setShowFilterPanel(_ show: Bool) {
        showFilterPanel = show
    }
    func setLocale(_ tag: String) { dispatch(["type": "set_locale", "locale": tag]) }

    // MARK: - Workspace Layout & Dock Management

    var workspaceLayout: MacWorkspaceLayout {
        snapshot.workspaceLayout
    }

    func panelState(_ id: StudioPanelID) -> MacPanelState {
        workspaceLayout.panels.first(where: { $0.id == id.rawValue })
            ?? MacPanelState(id: id.rawValue, side: "left", collapsed: false, floating: false, hidden: false, floatingRect: nil)
    }

    func dockedPanels(on side: String) -> [MacPanelState] {
        workspaceLayout.panels.filter { !$0.hidden && !$0.floating && $0.side == side }
    }

    var floatingPanels: [MacPanelState] {
        workspaceLayout.panels.filter { !$0.hidden && $0.floating }
    }

    func setWorkspacePreset(_ preset: WorkspacePresetID) {
        if isImmersive { isImmersive = false }
        dispatch(["type": "set_workspace_preset", "preset": preset.rawValue])
    }

    func toggleLeftDock() {
        if isImmersive {
            isImmersive = false
            if !workspaceLayout.showLeftDock {
                setDockVisibility(left: true, right: nil)
            }
            return
        }
        dispatch(["type": "toggle_left_dock"])
    }

    func toggleRightDock() {
        if isImmersive {
            isImmersive = false
            if !workspaceLayout.showRightDock {
                setDockVisibility(left: nil, right: true)
            }
            return
        }
        dispatch(["type": "toggle_right_dock"])
    }

    func setDockVisibility(left: Bool? = nil, right: Bool? = nil) {
        if isImmersive && (left == true || right == true) {
            isImmersive = false
        }
        var cmd: [String: Any] = ["type": "set_dock_visibility"]
        if let left { cmd["left"] = left }
        if let right { cmd["right"] = right }
        dispatch(cmd)
    }

    func togglePanelSide(_ id: StudioPanelID) {
        dispatch(["type": "toggle_panel_side", "panel": id.rawValue])
    }

    func dockPanel(_ id: StudioPanelID, to side: String) {
        dispatch(["type": "dock_panel_to_side", "panel": id.rawValue, "side": side])
    }

    func togglePanelCollapsed(_ id: StudioPanelID) {
        dispatch(["type": "toggle_panel_collapsed", "panel": id.rawValue])
    }

    func setPanelFloating(_ id: StudioPanelID, floating: Bool) {
        dispatch(["type": "set_panel_floating", "panel": id.rawValue, "floating": floating])
    }

    func togglePanelFloating(_ id: StudioPanelID) {
        dispatch(["type": "toggle_panel_floating", "panel": id.rawValue])
    }

    func setPanelHidden(_ id: StudioPanelID, hidden: Bool) {
        if isImmersive && !hidden {
            isImmersive = false
        }
        dispatch(["type": "set_panel_hidden", "panel": id.rawValue, "hidden": hidden])
    }

    func togglePanelHidden(_ id: StudioPanelID) {
        dispatch(["type": "toggle_panel_hidden", "panel": id.rawValue])
    }

    func setDockMetrics(
        leftWidth: Float? = nil,
        rightWidth: Float? = nil,
        leftSplitRatio: Float? = nil,
        rightSplitRatio: Float? = nil
    ) {
        var cmd: [String: Any] = ["type": "set_dock_metrics"]
        if let leftWidth { cmd["left_width"] = leftWidth }
        if let rightWidth { cmd["right_width"] = rightWidth }
        if let leftSplitRatio { cmd["left_split_ratio"] = leftSplitRatio }
        if let rightSplitRatio { cmd["right_split_ratio"] = rightSplitRatio }
        dispatch(cmd)
    }

    func setFloatingPanelRect(_ id: StudioPanelID, x: Float, y: Float, width: Float, height: Float) {
        dispatch([
            "type": "set_floating_panel_rect",
            "panel": id.rawValue,
            "x": x,
            "y": y,
            "width": width,
            "height": height,
        ])
    }

    func saveCustomWorkspace(name: String) {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        dispatch(["type": "save_custom_workspace", "name": trimmed])
    }

    func applyCustomWorkspace(name: String) {
        if isImmersive { isImmersive = false }
        dispatch(["type": "apply_custom_workspace", "name": name])
    }

    func deleteCustomWorkspace(name: String) {
        dispatch(["type": "delete_custom_workspace", "name": name])
    }

    func resetWorkspaceLayout() {
        if isImmersive { isImmersive = false }
        dispatch(["type": "reset_workspace_layout"])
    }

    func focusPanel(_ id: StudioPanelID) {
        if isImmersive { isImmersive = false }
        let state = panelState(id)
        if state.hidden {
            setPanelHidden(id, hidden: false)
        }
        let updated = panelState(id)
        if updated.collapsed {
            togglePanelCollapsed(id)
        }
        if updated.floating {
            notifyPanelSyncIfNeeded(force: true)
            onFocusFloatingPanel?(id)
        } else {
            if updated.side == "left", !workspaceLayout.showLeftDock {
                setDockVisibility(left: true, right: nil)
            } else if updated.side == "right", !workspaceLayout.showRightDock {
                setDockVisibility(left: nil, right: true)
            }
        }
    }

    func addRasterLayer() { dispatch(["type": "add_raster_layer"]) }
    func addVectorLayer() { dispatch(["type": "add_vector_layer"]) }
    func addGroupLayer() { dispatch(["type": "add_group_layer"]) }
    func addAdjustmentLayer(kind: String) { dispatch(["type": "add_adjustment_layer", "kind": kind]) }
    func selectLayer(_ id: UInt64) { dispatch(["type": "select_layer", "id": id]) }
    func deleteLayer(_ id: UInt64) { dispatch(["type": "delete_layer", "id": id]) }
    func duplicateLayer(_ id: UInt64) { dispatch(["type": "duplicate_layer", "id": id]) }
    func clearLayer(_ id: UInt64) { dispatch(["type": "clear_layer", "id": id]) }
    func clearActiveLayerOrSelection() { dispatch(["type": "clear_active_layer_or_selection"]) }
    func mergeLayerDown(_ id: UInt64) { dispatch(["type": "merge_layer_down", "id": id]) }
    func moveLayerUp(_ id: UInt64) { dispatch(["type": "move_layer_up", "id": id]) }
    func moveLayerDown(_ id: UInt64) { dispatch(["type": "move_layer_down", "id": id]) }
    func reorderLayer(draggedId: UInt64, targetId: UInt64, placeAbove: Bool) -> Bool {
        dispatch([
            "type": "reorder_layer",
            "dragged_id": draggedId,
            "target_id": targetId,
            "place_above": placeAbove,
        ])
    }
    func moveLayerIntoGroup(layerId: UInt64, groupId: UInt64) -> Bool {
        dispatch([
            "type": "move_layer_into_group",
            "layer_id": layerId,
            "group_id": groupId,
        ])
    }
    func moveLayerOutOfGroup(_ id: UInt64) -> Bool {
        dispatch([
            "type": "move_layer_out_of_group",
            "id": id,
        ])
    }
    func toggleGroupCollapsed(_ id: UInt64) { dispatch(["type": "toggle_group_collapsed", "id": id]) }
    func setLayerVisible(_ id: UInt64, visible: Bool) { dispatch(["type": "set_layer_visible", "id": id, "visible": visible]) }
    func setLayerWatercolorFringe(_ id: UInt64, fringe: Float) {
        dispatch(["type": "set_layer_watercolor_fringe", "id": id, "fringe": fringe])
    }
    func setLayerWatercolorFringeRadius(_ id: UInt64, radius: Float) {
        dispatch(["type": "set_layer_watercolor_fringe_radius", "id": id, "radius": radius])
    }
    func setLayerOpacity(_ id: UInt64, opacity: Float) { dispatch(["type": "set_layer_opacity", "id": id, "opacity": opacity]) }
    func setLayerBlendMode(_ id: UInt64, mode: String) { dispatch(["type": "set_layer_blend_mode", "id": id, "blend_mode": mode]) }
    func setLayerLockAlpha(_ id: UInt64, locked: Bool) { dispatch(["type": "set_layer_lock_alpha", "id": id, "locked": locked]) }
    func setLayerClipping(_ id: UInt64, clipping: Bool) { dispatch(["type": "set_layer_clipping", "id": id, "clipping": clipping]) }
    func renameLayer(_ id: UInt64, name: String) { dispatch(["type": "rename_layer", "id": id, "name": name]) }
    func commitActiveVectorCurve() { dispatch(["type": "commit_active_vector_curve"]) }
    func cancelActiveVectorCurve() { dispatch(["type": "cancel_active_vector_curve"]) }
    func rasterizeVectorLayer(_ id: UInt64) { dispatch(["type": "rasterize_vector_layer", "id": id]) }
    func recolorActiveVectorLayer(color: [Float]) { dispatch(["type": "recolor_active_vector_layer", "color": color]) }
    func setSelectedVectorStrokesWidth(_ width: Float) { dispatch(["type": "set_selected_vector_strokes_width", "width": width]) }
    func setSelectedVectorStrokesColor(_ color: [Float]) { dispatch(["type": "set_selected_vector_strokes_color", "color": color]) }
    func setSelectedVectorStrokesBrushPreset(_ presetId: String) { dispatch(["type": "set_selected_vector_strokes_brush_preset", "preset_id": presetId]) }
    func deleteSelectedVectorStrokes() { dispatch(["type": "delete_selected_vector_strokes"]) }
    func setVectorEraseMode(_ mode: String) { dispatch(["type": "set_vector_erase_mode", "mode": mode]) }
    func toggleSelectedVectorAnchorCorner() { dispatch(["type": "toggle_selected_vector_anchor_corner"]) }
    func splitSelectedVectorStroke() { dispatch(["type": "split_selected_vector_stroke"]) }
    func joinSelectedVectorStrokes() { dispatch(["type": "join_selected_vector_strokes"]) }
    func setLayerLocked(_ id: UInt64, locked: Bool) { dispatch(["type": "set_layer_locked", "id": id, "locked": locked]) }
    func selectLayerMulti(_ id: UInt64, additive: Bool, range: Bool) {
        dispatch(["type": "select_layer_multi", "id": id, "additive": additive, "range": range])
    }
    func setLayerSelectionSource(_ id: UInt64, selectionSource: Bool) { dispatch(["type": "set_layer_selection_source", "id": id, "selection_source": selectionSource]) }
    func setLayerPaperTexture(_ id: UInt64, kind: String?, strength: Float, scale: Float? = nil) {
        var cmd: [String: Any] = ["type": "set_layer_paper_texture", "id": id, "strength": strength]
        if let kind { cmd["kind"] = kind }
        if let scale { cmd["scale"] = scale }
        dispatch(cmd)
    }
    func setFillTolerance(_ tolerance: Float) { dispatch(["type": "set_fill_tolerance", "tolerance": tolerance]) }
    func setFillCloseGap(_ px: UInt32) { dispatch(["type": "set_fill_close_gap", "px": px]) }
    func setFillExpand(_ px: Int32) { dispatch(["type": "set_fill_expand", "px": px]) }
    func setFillSampleMode(_ mode: String) { dispatch(["type": "set_fill_sample_mode", "mode": mode]) }
    func setWandTolerance(_ tolerance: Float) { dispatch(["type": "set_wand_tolerance", "tolerance": tolerance]) }
    func setWandCloseGap(_ px: UInt32) { dispatch(["type": "set_wand_close_gap", "px": px]) }
    func setWandContiguous(_ contiguous: Bool) { dispatch(["type": "set_wand_contiguous", "contiguous": contiguous]) }
    func setWandSampleMode(_ mode: String) { dispatch(["type": "set_wand_sample_mode", "mode": mode]) }
    func setLiquifyMode(_ mode: String) { dispatch(["type": "set_liquify_mode", "mode": mode]) }
    func setLiquifyStrength(_ strength: Float) { dispatch(["type": "set_liquify_strength", "strength": strength]) }
    func setGradientRadial(_ radial: Bool) { dispatch(["type": "set_gradient_radial", "radial": radial]) }
    func setGradientToTransparent(_ toTransparent: Bool) { dispatch(["type": "set_gradient_to_transparent", "to_transparent": toTransparent]) }
    func fillSelection() { dispatch(["type": "fill_selection"]) }
    func strokeSelection(widthPx: Float = 2.0) { dispatch(["type": "stroke_selection", "width_px": widthPx]) }
    func setCanvasDpi(_ dpi: Float) { dispatch(["type": "set_canvas_dpi", "dpi": dpi]) }
    func setTransformMeshGrid(cols: Int, rows: Int) { dispatch(["type": "set_transform_mesh_grid", "cols": cols, "rows": rows]) }
    func addTextLayer(text: String = "Saier", fontSize: Float = 42.0) {
        dispatch(["type": "add_text_layer", "text": text, "font_size": fontSize])
    }
    func updateTextLayer(_ id: UInt64, text: String, fontFamily: String, fontSize: Float, vertical: Bool, outlineWidth: Float) {
        dispatch([
            "type": "update_text_layer",
            "id": id,
            "text": text,
            "font_family": fontFamily,
            "font_size": fontSize,
            "vertical": vertical,
            "outline_width": outlineWidth,
        ])
    }
    func rasterizeTextLayer(_ id: UInt64) { dispatch(["type": "rasterize_text_layer", "id": id]) }
    func addRulerLayer(kind: String = "perspective_2p") {
        dispatch(["type": "add_ruler_layer", "kind": kind])
    }
    func focusRulerLayer(_ id: UInt64) {
        dispatch(["type": "focus_ruler_layer", "id": id])
    }
    func updateRulerLayer(
        _ id: UInt64,
        kind: String,
        snapEnabled: Bool,
        snapVertical: Bool,
        gridDensity: UInt8? = nil,
        angleDeg: Float? = nil,
        levelHorizon: Bool = false,
        previewOnly: Bool = false
    ) {
        var cmd: [String: Any] = [
            "type": "update_ruler_layer",
            "id": id,
            "kind": kind,
            "snap_enabled": snapEnabled,
            "snap_vertical": snapVertical,
        ]
        if let gridDensity {
            cmd["grid_density"] = Int(gridDensity)
        }
        if let angleDeg {
            cmd["angle_deg"] = angleDeg
        }
        if levelHorizon {
            cmd["level_horizon"] = true
        }
        if previewOnly {
            cmd["preview_only"] = true
        }
        dispatch(cmd)
    }
    func setStylusBackend(_ backend: String) {
        dispatch(["type": "set_stylus_backend", "backend": backend])
    }

    func setDocumentColorGamut(_ gamut: String, convertPixels: Bool) {
        dispatch(["type": "set_document_color_gamut", "gamut": gamut, "convert_pixels": convertPixels])
    }

    func setSoftProofProfile(_ profile: String) {
        dispatch(["type": "set_soft_proof_profile", "profile": profile])
    }

    func toggleSoftProof() {
        dispatch(["type": "toggle_soft_proof"])
    }

    func toggleGamutWarning() {
        dispatch(["type": "toggle_gamut_warning"])
    }

    func toggleSimulatePaperWhite() {
        dispatch(["type": "toggle_simulate_paper_white"])
    }

    func setProofRenderingIntent(_ intent: String) {
        dispatch(["type": "set_proof_rendering_intent", "intent": intent])
    }

    // MARK: - Native File Panels (Non-Blocking Sheet Modals)

    private func presentPanel(
        _ makePanel: @autoclosure () -> NSSavePanel,
        onCancel: (@MainActor () -> Void)? = nil,
        onComplete: @escaping @MainActor (URL) -> Void
    ) {
        if let panelPresenter {
            panelPresenter(makePanel, { onCancel?() }, onComplete)
            return
        }
        let panel = makePanel()
        if let window = hostWindow ?? NSApp.keyWindow {
            panel.beginSheetModal(for: window) { response in
                Task { @MainActor in
                    if response == .OK, let url = panel.url {
                        onComplete(url)
                    } else {
                        onCancel?()
                    }
                }
            }
        } else if panel.runModal() == .OK, let url = panel.url {
            onComplete(url)
        } else {
            onCancel?()
        }
    }

    func newCanvas(width: UInt32 = 2048, height: UInt32 = 2048) {
        dispatch(["type": "new_canvas", "width": Int(width), "height": Int(height)])
    }

    func newCanvasSafely(width: UInt32 = 2048, height: UInt32 = 2048) {
        guard snapshot.hasUnsavedChanges else {
            newCanvas(width: width, height: height)
            return
        }
        let targetWindow = hostWindow ?? NSApp.keyWindow
        guard targetWindow?.attachedSheet == nil else { return }

        let targetTab = snapshot.tabs.first(where: { $0.active })
        let targetTabId = targetTab?.id
        let targetDocGen = targetTab?.documentGeneration

        UnsavedChangesPrompt.present(
            context: .replaceForNewCanvas(title: documentTitle),
            isZh: isZh,
            window: targetWindow
        ) { [weak self] action in
            guard let self else { return }
            let activateTarget: @MainActor (Bool) -> Bool = { requireClean in
                guard let targetTabId else {
                    return !requireClean || !self.snapshot.hasUnsavedChanges
                }
                guard let idx = self.snapshot.tabs.firstIndex(where: { $0.id == targetTabId }) else {
                    return false
                }
                let tab = self.snapshot.tabs[idx]
                if requireClean && (tab.dirty || (targetDocGen != nil && tab.documentGeneration != targetDocGen)) {
                    return false
                }
                if !tab.active {
                    self.switchDocumentTab(idx)
                }
                return true
            }
            switch action {
            case .save:
                self.saveProject(tabId: targetTabId) { [weak self] saved in
                    guard let self, saved, activateTarget(true) else { return }
                    self.newCanvas(width: width, height: height)
                }
            case .dontSave:
                guard activateTarget(false) else { return }
                self.newCanvas(width: width, height: height)
            case .cancel:
                break
            }
        }
    }

    private static let projectContainerExtensions: Set<String> = ["saier", "sqlite", "db"]
    private static let documentReplacingExtensions = projectContainerExtensions.union(["psd", "sai2"])
    private static let imageDocumentExtensions: Set<String> = ["png", "jpg", "jpeg", "webp", "bmp"]

    static func canonicalPathKey(_ path: String) -> String {
        let fm = FileManager.default
        var cur = URL(fileURLWithPath: path)
        var hops = 0
        while hops < 40 {
            if let attrs = try? fm.attributesOfItem(atPath: cur.path),
               (attrs[.type] as? FileAttributeType) == .typeSymbolicLink,
               let target = try? fm.destinationOfSymbolicLink(atPath: cur.path)
            {
                let next = target.hasPrefix("/")
                    ? URL(fileURLWithPath: target)
                    : cur.deletingLastPathComponent().appendingPathComponent(target)
                cur = next.standardizedFileURL
                hops += 1
            } else {
                break
            }
        }
        return cur.resolvingSymlinksInPath().standardizedFileURL.path
    }

    static func canonicalDestinationKeys(_ path: String) -> Set<String> {
        let canonPath = canonicalPathKey(path)
        var keys: Set<String> = ["path:\(canonPath)"]
        if let attrs = try? FileManager.default.attributesOfItem(atPath: canonPath),
           let dev = attrs[.systemNumber] as? NSNumber,
           let ino = attrs[.systemFileNumber] as? NSNumber
        {
            keys.insert("inode:\(dev.uint64Value):\(ino.uint64Value)")
        }
        return keys
    }

    static func isHardLinkedFile(_ path: String) -> Bool {
        let canonPath = canonicalPathKey(path)
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: canonPath),
              (attrs[.type] as? FileAttributeType) == .typeRegular,
              let links = attrs[.referenceCount] as? NSNumber
        else {
            return false
        }
        return links.intValue > 1
    }

    private func dispatchOpenDocument(displayPath: String, stagedPath: String?) {
        if let stagedPath {
            dispatch([
                "type": "load_project_from_staged",
                "display_path": displayPath,
                "staged_path": stagedPath,
            ])
            return
        }
        let ext = URL(fileURLWithPath: displayPath).pathExtension.lowercased()
        if Self.projectContainerExtensions.contains(ext) {
            dispatch(["type": "load_project_from", "path": displayPath])
        } else {
            dispatch(["type": "open_external_file", "path": displayPath])
        }
    }

    private func loadOrHydrateDocument(
        path: String,
        openInNewTab: Bool = false,
        replacingActiveTab: Bool = false
    ) {
        let url = URL(fileURLWithPath: path)
        let state = cloudCoordinator.inspect(url)
        if case let .local(localURL) = state {
            if replacingActiveTab {
                dispatchOpenDocument(displayPath: localURL.path, stagedPath: nil)
            } else {
                dispatch(["type": "open_external_file", "path": localURL.path])
            }
            return
        }

        let inNewTab = openInNewTab || (!replacingActiveTab
            && (snapshot.hasUnsavedChanges || snapshot.currentProjectPath != nil))
        if !inNewTab {
            cloudWatcherBox.cancelAllDocumentTransfers()
        }
        let requestID = UUID()
        let activeTabBefore = snapshot.tabs.first(where: { $0.active })
        let expectedTabId = activeTabBefore?.id
        let expectedDocGen = activeTabBefore?.documentGeneration

        cloudTransferError = nil
        cloudTransferStatus = CloudTransferStatus(
            requestID: requestID,
            displayName: state.logicalURL.lastPathComponent,
            kind: state.isEvicted ? .downloadingDocument : .coordinatingDocument
        )

        let token = cloudCoordinator.coordinateRead(for: state) { [weak self] result in
            Task { @MainActor [weak self] in
                let cleanupStaged: () -> Void = {
                    if case let .success(payload) = result, let staged = payload.stagedURL {
                        try? FileManager.default.removeItem(at: staged.deletingLastPathComponent())
                    }
                }
                guard let self, !self.isDestroyed else {
                    cleanupStaged()
                    return
                }
                guard self.cloudWatcherBox.activeDocumentTransfers.removeValue(forKey: requestID) != nil else {
                    cleanupStaged()
                    return
                }
                if self.cloudTransferStatus?.requestID == requestID {
                    self.cloudTransferStatus = nil
                }

                switch result {
                case let .success(payload):
                    defer {
                        if let staged = payload.stagedURL {
                            try? FileManager.default.removeItem(at: staged.deletingLastPathComponent())
                        }
                    }
                    if inNewTab {
                        self.newDocumentTab()
                    } else if let expectedTabId {
                        let currentTab = self.snapshot.tabs.first(where: { $0.id == expectedTabId })
                        let activeNow = self.snapshot.tabs.first(where: { $0.active })
                        let becameDirty = currentTab?.dirty ?? self.snapshot.hasUnsavedChanges
                        let tabChanged = currentTab == nil
                            || (expectedDocGen != nil && currentTab?.documentGeneration != expectedDocGen)
                            || activeNow?.id != expectedTabId
                        if becameDirty || tabChanged {
                            self.newDocumentTab()
                        }
                    } else if self.snapshot.hasUnsavedChanges {
                        self.newDocumentTab()
                    }
                    self.dispatchOpenDocument(
                        displayPath: payload.logicalURL.path,
                        stagedPath: payload.stagedURL?.path
                    )

                case let .failure(error):
                    if error is CancellationError {
                        return
                    }
                    let nsErr = error as NSError
                    if nsErr.domain == NSCocoaErrorDomain && nsErr.code == NSUserCancelledError {
                        return
                    }
                    self.cloudTransferError = L10n.pick(
                        self.isZh,
                        "无法从云端加载「\(state.logicalURL.lastPathComponent)」：\(error.localizedDescription)",
                        "Could not download \"\(state.logicalURL.lastPathComponent)\": \(error.localizedDescription)"
                    )
                }
            }
        }
        cloudWatcherBox.activeDocumentTransfers[requestID] = token
    }

    func cancelCloudTransfer() {
        cloudWatcherBox.cancelAllDocumentTransfers()
        cloudWatcherBox.activeLibraryRequestID = nil
        cloudWatcherBox.activeLibraryDirPath = nil
        cloudWatcherBox.activeLibraryCancellable?.cancel()
        cloudWatcherBox.activeLibraryCancellable = nil
        cloudTransferStatus = nil
    }

    func dismissCloudTransferError() {
        cloudTransferError = nil
    }

    private func syncCloudWatchers(for decoded: MacStudioSnapshot) {
        guard detachedUpdateCompletion == nil else { return }
        if cloudWatcherBox.watchedProjectPath != decoded.currentProjectPath {
            cloudWatcherBox.projectPresenter?.stop()
            cloudWatcherBox.projectPresenter = nil
            cloudWatcherBox.watchedProjectPath = decoded.currentProjectPath

            if let projPath = decoded.currentProjectPath, !projPath.isEmpty {
                let url = URL(fileURLWithPath: projPath)
                if cloudCoordinator.inspect(url).requiresCoordination {
                    cloudWatcherBox.projectPresenter = cloudCoordinator.makeFilePresenter(
                        for: url,
                        watchSubitems: false
                    ) { [weak self] in
                        Task { @MainActor [weak self] in
                            guard let self, !self.isDestroyed else { return }
                            self.checkExternalFileChanges()
                        }
                    }
                }
            }
        }

        if cloudWatcherBox.watchedLibraryPath != decoded.syncLibraryDir {
            cloudWatcherBox.libraryPresenter?.stop()
            cloudWatcherBox.libraryPresenter = nil
            cloudWatcherBox.watchedLibraryPath = decoded.syncLibraryDir
            cloudWatcherBox.activeLibraryRequestID = nil
            cloudWatcherBox.activeLibraryDirPath = nil
            cloudWatcherBox.activeLibraryCancellable?.cancel()
            cloudWatcherBox.activeLibraryCancellable = nil

            if let libPath = decoded.syncLibraryDir, !libPath.isEmpty {
                let url = URL(fileURLWithPath: libPath, isDirectory: true)
                cloudWatcherBox.libraryPresenter = cloudCoordinator.makeFilePresenter(
                    for: url,
                    watchSubitems: true
                ) { [weak self] in
                    Task { @MainActor [weak self] in
                        guard let self, !self.isDestroyed else { return }
                        self.hydrateCloudLibrary(in: libPath, refreshEvenIfZero: true)
                    }
                }
                hydrateCloudLibrary(in: libPath, refreshEvenIfZero: false)
            }
        }
    }

    private func hydrateCloudLibrary(in directoryPath: String, refreshEvenIfZero: Bool) {
        cloudWatcherBox.activeLibraryCancellable?.cancel()
        let requestID = UUID()
        cloudWatcherBox.activeLibraryRequestID = requestID
        cloudWatcherBox.activeLibraryDirPath = directoryPath
        let dirURL = URL(fileURLWithPath: directoryPath, isDirectory: true)
        cloudWatcherBox.activeLibraryCancellable = cloudCoordinator.hydrateUbiquitousLibrary(in: dirURL) { [weak self] hydratedCount in
            Task { @MainActor [weak self] in
                guard let self, !self.isDestroyed else { return }
                guard self.cloudWatcherBox.activeLibraryRequestID == requestID,
                      self.cloudWatcherBox.activeLibraryDirPath == directoryPath else {
                    return
                }
                self.cloudWatcherBox.activeLibraryCancellable = nil
                self.cloudWatcherBox.activeLibraryRequestID = nil
                if hydratedCount > 0 || refreshEvenIfZero {
                    self.dispatch(["type": "sync_library_now"])
                }
            }
        }
    }

    func openDocumentURLs(_ urls: [URL]) {
        for (index, url) in urls.enumerated() {
            let ext = cloudCoordinator.logicalExtension(for: url)
            if ext == "saierext" {
                promptAndInstallExtension(at: url)
                continue
            }
            if Self.documentReplacingExtensions.contains(ext) || Self.imageDocumentExtensions.contains(ext) {
                loadOrHydrateDocument(path: url.path, openInNewTab: index > 0)
            } else {
                dispatch(["type": "open_external_file", "path": url.path])
            }
        }
    }

    private func promptAndInstallExtension(at url: URL) {
        let isZh = self.isZh
        let alert = NSAlert()
        alert.alertStyle = .informational
        alert.messageText = L10n.pick(isZh, "安装声明式扩展插件？", "Install Declarative Extension?")
        alert.informativeText = L10n.pick(
            isZh,
            "将验证并安装「\(url.lastPathComponent)」到本地扩展目录。该扩展仅包含声明式滤镜、宏、笔刷与皮肤，不含可执行代码。",
            "Verifies and installs \"\(url.lastPathComponent)\" into your extensions folder. Declarative packages contain no executable code."
        )
        alert.addButton(withTitle: L10n.pick(isZh, "安装", "Install"))
        alert.addButton(withTitle: L10n.pick(isZh, "取消", "Cancel"))
        if alert.runModal() == .alertFirstButtonReturn {
            installPluginFromPath(url.path)
            WorkspaceRegistry.shared.reloadPluginsAll()
        }
    }

    func openProjectPanel() {
        var types: [UTType] = [.png, .jpeg]
        if let saierType = UTType(filenameExtension: "saier") { types.insert(saierType, at: 0) }
        if let psdType = UTType(filenameExtension: "psd") { types.append(psdType) }
        if let sai2Type = UTType(filenameExtension: "sai2") { types.append(sai2Type) }
        openProjectPanel(allowedContentTypes: types)
    }

    func importSai2Panel() {
        let sai2Type = UTType(filenameExtension: "sai2")
            ?? UTType(importedAs: "jp.systemax.sai2", conformingTo: .data)
        openProjectPanel(allowedContentTypes: [sai2Type])
    }

    private func openProjectPanel(allowedContentTypes: [UTType]) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        panel.allowedContentTypes = allowedContentTypes
        presentPanel(panel) { [weak self] url in
            self?.openDocumentURLs(panel.urls.isEmpty ? [url] : panel.urls)
        }
    }

    func importImageAsLayerPanel() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowedContentTypes = [.png, .jpeg]
        presentPanel(panel) { [weak self] url in
            self?.dispatch(["type": "import_image_as_layer", "path": url.path])
        }
    }

    func exportCloudSnapshot(tabId: UInt64? = nil, includeTimelapse: Bool = false) -> CloudSnapshotExportDTO? {
        guard let handle = activeHandle else { return nil }
        let targetTab: MacDocumentTab?
        if let tabId {
            guard let explicit = snapshot.tabs.first(where: { $0.id == tabId }) else {
                return CloudSnapshotExportDTO(
                    ok: false,
                    error: L10n.pick(isZh, "目标标签页不存在。", "Target tab no longer exists."),
                    stagingDir: "",
                    stagingPath: "",
                    sizeBytes: 0
                )
            }
            targetTab = explicit
        } else {
            targetTab = snapshot.tabs.first(where: { $0.active })
        }
        var reqObj: [String: Any] = ["include_timelapse": includeTimelapse]
        if let targetTab {
            reqObj["tab_id"] = Int(targetTab.id)
            reqObj["expected_generation"] = targetTab.documentGeneration
        }
        guard let reqData = try? JSONSerialization.data(withJSONObject: reqObj),
              let reqStr = String(data: reqData, encoding: .utf8),
              let outPtr = reqStr.withCString({ saier_studio_export_cloud_snapshot_json(handle, $0) })
        else {
            return nil
        }
        defer { saier_studio_free_string(outPtr) }
        let jsonStr = String(cString: outPtr)
        return jsonStr.data(using: .utf8)
            .flatMap { try? JSONDecoder().decode(CloudSnapshotExportDTO.self, from: $0) }
    }

    @discardableResult
    func openCloudProjectSnapshot(at fileURL: URL, title: String, openInNewTab: Bool = true) -> Bool {
        dispatch([
            "type": "open_cloud_project_snapshot",
            "path": fileURL.path,
            "title": title,
            "open_in_new_tab": openInNewTab,
        ])
    }

    private struct CoordinatedSavePrepDTO: Decodable {
        let ok: Bool
        let error: String?
        let saveId: UInt64
        let stagingPath: String
        let destPath: String
        let expectedFpMode: String
        let expectedFpLen: UInt64?
        let expectedFpHash: UInt64?

        enum CodingKeys: String, CodingKey {
            case ok, error
            case saveId = "save_id"
            case stagingPath = "staging_path"
            case destPath = "dest_path"
            case expectedFpMode = "expected_fp_mode"
            case expectedFpLen = "expected_fp_len"
            case expectedFpHash = "expected_fp_hash"
        }
    }

    private struct CoordinatedPublishResDTO: Decodable {
        let outcome: String
        let newFpLen: UInt64?
        let newFpHash: UInt64?
        let message: String?

        enum CodingKeys: String, CodingKey {
            case outcome
            case newFpLen = "new_fp_len"
            case newFpHash = "new_fp_hash"
            case message
        }
    }

    private func shouldCoordinateSave(to path: String) -> Bool {
        let url = URL(fileURLWithPath: path)
        if cloudCoordinator.inspect(url).requiresCoordination
            || cloudCoordinator.inspect(url.deletingLastPathComponent()).requiresCoordination
        {
            return true
        }
        return cloudWatcherBox.projectPresenter != nil && cloudWatcherBox.watchedProjectPath == path
    }

    private func performCoordinatedSave(
        explicitPath: String?,
        targetPath: String,
        tabId: UInt64?,
        expectedGeneration: UInt64?,
        forceOverwrite: Bool,
        noClobber: Bool = false,
        completion: @escaping @MainActor (Bool) -> Void
    ) {
        guard let handle = activeHandle else {
            completion(false)
            return
        }
        var reqObj: [String: Any] = [
            "force_overwrite": forceOverwrite,
            "no_clobber": noClobber,
        ]
        if let explicitPath { reqObj["path"] = explicitPath }
        if let tabId { reqObj["tab_id"] = Int(tabId) }
        if let expectedGeneration { reqObj["expected_generation"] = expectedGeneration }

        guard let reqData = try? JSONSerialization.data(withJSONObject: reqObj),
              let reqStr = String(data: reqData, encoding: .utf8),
              let prepPtr = reqStr.withCString({ saier_studio_prepare_coordinated_save_json(handle, $0) })
        else {
            completion(false)
            return
        }
        defer { saier_studio_free_string(prepPtr) }
        let prepJson = String(cString: prepPtr)
        guard let prepData = prepJson.data(using: .utf8),
              let prep = try? JSONDecoder().decode(CoordinatedSavePrepDTO.self, from: prepData)
        else {
            completion(false)
            return
        }
        guard prep.ok else {
            syncFromEngine(force: true)
            onRequestRender?()
            completion(false)
            return
        }

        let requestID = UUID()
        let destURL = URL(fileURLWithPath: prep.destPath)
        let stagingPath = prep.stagingPath
        let fpMode = prep.expectedFpMode
        let fpLen = prep.expectedFpLen
        let fpHash = prep.expectedFpHash

        cloudTransferError = nil
        cloudTransferStatus = CloudTransferStatus(
            requestID: requestID,
            displayName: URL(fileURLWithPath: targetPath).lastPathComponent,
            kind: .coordinatingSave
        )

        let token = cloudCoordinator.coordinateWrite(
            to: destURL,
            presenter: cloudWatcherBox.projectPresenter,
            writer: { coordinatedURL in
                var pubReq: [String: Any] = [
                    "staging_path": stagingPath,
                    "dest_path": coordinatedURL.path,
                    "expected_fp_mode": fpMode,
                ]
                if let fpLen { pubReq["expected_fp_len"] = fpLen }
                if let fpHash { pubReq["expected_fp_hash"] = fpHash }
                guard let reqBytes = try? JSONSerialization.data(withJSONObject: pubReq),
                      let reqStr = String(data: reqBytes, encoding: .utf8),
                      let outPtr = reqStr.withCString({ saier_studio_publish_staged_project_json($0) })
                else {
                    return .failure(CocoaError(.fileWriteUnknown))
                }
                defer { saier_studio_free_string(outPtr) }
                let outStr = String(cString: outPtr)
                guard let data = outStr.data(using: .utf8) else {
                    return .failure(CocoaError(.fileWriteUnknown))
                }
                return .success(data)
            },
            completion: { [weak self] result in
                Task { @MainActor [weak self] in
                    guard let self, !self.isDestroyed, let activeHandle = self.activeHandle else {
                        completion(false)
                        return
                    }
                    let wasActive = self.cloudWatcherBox.activeDocumentTransfers.removeValue(forKey: requestID) != nil
                    if !wasActive {
                        // If cancel happened after disk publish already succeeded, still finalize so
                        // `last_loaded_file_fingerprint` stays accurate.
                        if case let .success(data) = result,
                           let parsed = try? JSONDecoder().decode(CoordinatedPublishResDTO.self, from: data),
                           parsed.outcome == "ok"
                        {
                            var okFin: [String: Any] = ["save_id": prep.saveId, "outcome": "ok"]
                            if let len = parsed.newFpLen { okFin["new_fp_len"] = len }
                            if let hash = parsed.newFpHash { okFin["new_fp_hash"] = hash }
                            var didFinalize = false
                            if let finData = try? JSONSerialization.data(withJSONObject: okFin),
                               let finStr = String(data: finData, encoding: .utf8)
                            {
                                didFinalize = finStr.withCString { saier_studio_finalize_coordinated_save_json(activeHandle, $0) }
                            }
                            self.syncFromEngine(force: true)
                            self.onRequestRender?()
                            completion(didFinalize)
                            return
                        }
                        let finReq: [String: Any] = [
                            "save_id": prep.saveId,
                            "outcome": "error",
                            "error_message": "Cancelled",
                        ]
                        if let finData = try? JSONSerialization.data(withJSONObject: finReq),
                           let finStr = String(data: finData, encoding: .utf8)
                        {
                            _ = finStr.withCString { saier_studio_finalize_coordinated_save_json(activeHandle, $0) }
                        }
                        completion(false)
                        return
                    }
                    if self.cloudTransferStatus?.requestID == requestID {
                        self.cloudTransferStatus = nil
                    }

                    var finReq: [String: Any] = ["save_id": prep.saveId]
                    switch result {
                    case let .success(data):
                        if let parsed = try? JSONDecoder().decode(CoordinatedPublishResDTO.self, from: data) {
                            finReq["outcome"] = parsed.outcome
                            if let len = parsed.newFpLen { finReq["new_fp_len"] = len }
                            if let hash = parsed.newFpHash { finReq["new_fp_hash"] = hash }
                            if let msg = parsed.message { finReq["error_message"] = msg }
                        } else {
                            finReq["outcome"] = "error"
                            finReq["error_message"] = "Invalid publish response"
                        }
                    case let .failure(error):
                        finReq["outcome"] = "error"
                        finReq["error_message"] = error.localizedDescription
                        if !(error is CancellationError) {
                            let nsErr = error as NSError
                            if !(nsErr.domain == NSCocoaErrorDomain && nsErr.code == NSUserCancelledError) {
                                self.cloudTransferError = error.localizedDescription
                            }
                        }
                    }

                    var ok = false
                    if let finData = try? JSONSerialization.data(withJSONObject: finReq),
                       let finStr = String(data: finData, encoding: .utf8)
                    {
                        ok = finStr.withCString { saier_studio_finalize_coordinated_save_json(activeHandle, $0) }
                    }
                    self.syncFromEngine(force: true)
                    self.onRequestRender?()
                    completion(ok)
                }
            }
        )
        cloudWatcherBox.activeDocumentTransfers[requestID] = token
    }

    func saveProject(tabId: UInt64? = nil, completion: (@MainActor (Bool) -> Void)? = nil) {
        let resolvedTabId = tabId ?? snapshot.tabs.first(where: { $0.active })?.id
        if let targetId = resolvedTabId {
            guard let targetTab = snapshot.tabs.first(where: { $0.id == targetId }) else {
                completion?(false)
                return
            }
            let targetDocGen = targetTab.documentGeneration
            if !targetTab.active {
                switchDocumentTab(targetTab.index)
            }
            if let existingPath = snapshot.currentProjectPath {
                if shouldCoordinateSave(to: existingPath) {
                    performCoordinatedSave(
                        explicitPath: nil,
                        targetPath: existingPath,
                        tabId: targetId,
                        expectedGeneration: targetDocGen,
                        forceOverwrite: false
                    ) { ok in
                        completion?(ok)
                    }
                    return
                }
                let ok = dispatch([
                    "type": "save_project",
                    "tab_id": Int(targetId),
                    "expected_generation": targetDocGen,
                ])
                completion?(ok)
            } else {
                saveProjectAsPanel(tabId: targetId, avoidingDestinations: []) { ok, _ in
                    completion?(ok)
                }
            }
        } else if let existingPath = snapshot.currentProjectPath {
            if shouldCoordinateSave(to: existingPath) {
                performCoordinatedSave(
                    explicitPath: nil,
                    targetPath: existingPath,
                    tabId: nil,
                    expectedGeneration: nil,
                    forceOverwrite: false
                ) { ok in
                    completion?(ok)
                }
                return
            }
            let ok = dispatch(["type": "save_project"])
            completion?(ok)
        } else {
            saveProjectAsPanel(completion: completion)
        }
    }

    func saveProjectAsPanel(tabId: UInt64? = nil, completion: (@MainActor (Bool) -> Void)? = nil) {
        saveProjectAsPanel(tabId: tabId, avoidingDestinations: []) { ok, _ in
            completion?(ok)
        }
    }

    func saveProjectAsPanel(
        tabId: UInt64? = nil,
        avoidingDestinations: Set<String>,
        completion: @escaping @MainActor (Bool, Set<String>) -> Void
    ) {
        let targetTab = tabId.flatMap { id in snapshot.tabs.first(where: { $0.id == id }) }
            ?? snapshot.tabs.first(where: { $0.active })
        if tabId != nil && targetTab == nil {
            completion(false, [])
            return
        }
        let targetTabId = targetTab?.id
        let targetDocGen = targetTab?.documentGeneration
        let tabTitle = targetTab?.title
        // An injected presenter can complete a save without opening an AppKit service.
        func makeProjectPanel() -> NSSavePanel {
            let panel = NSSavePanel()
            let baseName = (tabTitle?.isEmpty == false ? tabTitle : nil) ?? (documentTitle.isEmpty ? "Untitled" : documentTitle)
            panel.nameFieldStringValue = "\(baseName).saier"
            if let saierType = UTType(filenameExtension: "saier") {
                panel.allowedContentTypes = [saierType]
            }
            return panel
        }
        presentPanel(
            makeProjectPanel(),
            onCancel: {
                completion(false, [])
            },
            onComplete: { [weak self] url in
                guard let self else {
                    completion(false, [])
                    return
                }
                if let targetTabId {
                    guard let currentTab = self.snapshot.tabs.first(where: { $0.id == targetTabId }),
                          targetDocGen == nil || currentTab.documentGeneration == targetDocGen
                    else {
                        completion(false, [])
                        return
                    }
                }
                let candidateKeys = Self.canonicalDestinationKeys(url.path)
                let isDuplicate = !avoidingDestinations.isDisjoint(with: candidateKeys)
                let isHardLinked = Self.isHardLinkedFile(url.path)
                if isDuplicate || isHardLinked {
                    let dupAlert = NSAlert()
                    dupAlert.alertStyle = .warning
                    dupAlert.messageText = isHardLinked
                        ? L10n.pick(
                            self.isZh,
                            "拒绝覆盖存在多个硬链接的项目文件",
                            "Cannot save in place to a hard-linked project file"
                        )
                        : L10n.pick(
                            self.isZh,
                            "目标文件已用于本次保存中的其他标签页",
                            "Destination already used by another tab in this save batch"
                        )
                    dupAlert.informativeText = L10n.pick(
                        self.isZh,
                        "为避免覆盖其他标签页或共享硬链接副本，请选择一个全新的文件名再试。",
                        "Choose a separate file name to avoid overwriting another tab or hard-linked copy."
                    )
                    dupAlert.addButton(withTitle: L10n.pick(self.isZh, "好", "OK"))
                    if let window = self.hostWindow ?? NSApp.keyWindow {
                        dupAlert.beginSheetModal(for: window) { _ in
                            Task { @MainActor in
                                completion(false, [])
                            }
                        }
                    } else {
                        dupAlert.runModal()
                        completion(false, [])
                    }
                    return
                }
                if self.shouldCoordinateSave(to: url.path) {
                    self.performCoordinatedSave(
                        explicitPath: url.path,
                        targetPath: url.path,
                        tabId: targetTabId,
                        expectedGeneration: targetDocGen,
                        forceOverwrite: false
                    ) { ok in
                        completion(ok, ok ? Self.canonicalDestinationKeys(url.path) : [])
                    }
                    return
                }
                var cmd: [String: Any] = ["type": "save_project_as", "path": url.path]
                if let targetTabId {
                    cmd["tab_id"] = Int(targetTabId)
                }
                if let targetDocGen {
                    cmd["expected_generation"] = targetDocGen
                }
                let ok = self.dispatch(cmd)
                completion(ok, ok ? Self.canonicalDestinationKeys(url.path) : [])
            }
        )
    }

    func saveAllDirtyTabs(completion: @escaping @MainActor (Bool) -> Void) {
        saveAllDirtyTabs(usedDestinations: []) { saved, _ in
            completion(saved)
        }
    }

    func saveAllDirtyTabs(
        usedDestinations: Set<String>,
        completion: @escaping @MainActor (Bool, Set<String>) -> Void
    ) {
        let dirtyTabIds = snapshot.tabs.filter(\.dirty).map(\.id)
        if dirtyTabIds.isEmpty {
            if snapshot.hasUnsavedChanges {
                let activeTabId = snapshot.tabs.first(where: { $0.active })?.id
                if let existing = snapshot.currentProjectPath, !Self.isHardLinkedFile(existing) {
                    let keys = Self.canonicalDestinationKeys(existing)
                    if usedDestinations.isDisjoint(with: keys) {
                        var nextSet = usedDestinations
                        saveProject(tabId: activeTabId) { saved in
                            if saved { nextSet.formUnion(Self.canonicalDestinationKeys(existing)) }
                            completion(saved, nextSet)
                        }
                        return
                    }
                }
                saveProjectAsPanel(tabId: activeTabId, avoidingDestinations: usedDestinations) { ok, savedKeys in
                    var nextSet = usedDestinations
                    nextSet.formUnion(savedKeys)
                    completion(ok, nextSet)
                }
            } else {
                completion(true, usedDestinations)
            }
            return
        }
        let originalActiveTabId = snapshot.tabs.first(where: { $0.active })?.id
        func saveNext(_ remainingIds: [UInt64], _ destinations: Set<String>) {
            guard let nextTabId = remainingIds.first else {
                if let origId = originalActiveTabId,
                   let origIdx = snapshot.tabs.firstIndex(where: { $0.id == origId })
                {
                    switchDocumentTab(origIdx)
                }
                completion(!hasAnyUnsavedChanges, destinations)
                return
            }
            guard let resolvedIdx = snapshot.tabs.firstIndex(where: { $0.id == nextTabId }) else {
                saveNext(Array(remainingIds.dropFirst()), destinations)
                return
            }
            guard snapshot.tabs[resolvedIdx].dirty else {
                saveNext(Array(remainingIds.dropFirst()), destinations)
                return
            }
            if !snapshot.tabs[resolvedIdx].active {
                switchDocumentTab(resolvedIdx)
            }
            if let existing = snapshot.currentProjectPath, !Self.isHardLinkedFile(existing) {
                let keys = Self.canonicalDestinationKeys(existing)
                if destinations.isDisjoint(with: keys) {
                    saveProject(tabId: nextTabId) { saved in
                        guard saved else {
                            completion(false, destinations)
                            return
                        }
                        var updated = destinations
                        updated.formUnion(Self.canonicalDestinationKeys(existing))
                        saveNext(Array(remainingIds.dropFirst()), updated)
                    }
                    return
                }
            }
            saveProjectAsPanel(tabId: nextTabId, avoidingDestinations: destinations) { saved, savedKeys in
                guard saved else {
                    completion(false, destinations)
                    return
                }
                var updated = destinations
                updated.formUnion(savedKeys)
                saveNext(Array(remainingIds.dropFirst()), updated)
            }
        }
        saveNext(dirtyTabIds, usedDestinations)
    }

    func exportPngPanel() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "Artwork.png"
        panel.allowedContentTypes = [.png]
        presentPanel(panel) { [weak self] url in
            self?.dispatch(["type": "export_png_to", "path": url.path])
        }
    }

    func makePsdExportWarningAlert(warnings: [String]) -> NSAlert {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = L10n.pick(isZh, "导出 PSD 兼容性提示", "PSD Export Compatibility Notice")
        alert.informativeText = L10n.pick(
            isZh,
            "以下可编辑图层组在导出 PSD 时将被栅格化合并（隐藏子图层无法保留），确定继续导出吗？",
            "The following editable groups will be flattened into a single raster layer on PSD export (hidden child layers cannot be recovered). Continue?"
        )
        let boxHeight = min(240.0, max(76.0, CGFloat(warnings.count) * 20.0 + 16.0))
        let boxWidth: CGFloat = 420.0
        let scrollView = NSScrollView(frame: NSRect(x: 0, y: 0, width: boxWidth, height: boxHeight))
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.borderType = .bezelBorder

        let contentWidth = max(240.0, scrollView.contentSize.width)
        let textView = NSTextView(frame: NSRect(x: 0, y: 0, width: contentWidth, height: boxHeight))
        textView.isEditable = false
        textView.isSelectable = true
        textView.drawsBackground = true
        textView.backgroundColor = .textBackgroundColor
        textView.textContainerInset = NSSize(width: 6, height: 6)
        textView.font = .systemFont(ofSize: NSFont.smallSystemFontSize)
        textView.textColor = .labelColor
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.textContainer?.containerSize = NSSize(width: contentWidth, height: .greatestFiniteMagnitude)
        textView.textContainer?.widthTracksTextView = true
        textView.string = warnings.map { "• \($0)" }.joined(separator: "\n")
        textView.sizeToFit()
        scrollView.documentView = textView

        alert.accessoryView = scrollView
        alert.addButton(withTitle: L10n.pick(isZh, "继续导出 PSD", "Export PSD"))
        alert.addButton(withTitle: L10n.pick(isZh, "取消", "Cancel"))
        return alert
    }

    func exportPsdPanel() {
        let warnings = snapshot.resolvedPsdExportWarnings
        if !warnings.isEmpty {
            let alert = makePsdExportWarningAlert(warnings: warnings)
            if alert.runModal() != .alertFirstButtonReturn {
                return
            }
        }
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "Artwork.psd"
        if let psdType = UTType(filenameExtension: "psd") {
            panel.allowedContentTypes = [psdType]
        }
        presentPanel(panel) { [weak self] url in
            self?.dispatch(["type": "export_psd_to", "path": url.path])
        }
    }

    // MARK: - M3 Tabs, Proposal, Timelapse, Reference, 3D, Guides & Filters

    func newDocumentTab(width: UInt32 = 2048, height: UInt32 = 2048) {
        dispatch(["type": "new_document_tab", "width": Int(width), "height": Int(height)])
    }

    func newDocumentTabWithTemplate(
        width: UInt32,
        height: UInt32,
        dpi: Float,
        transparentBg: Bool,
        printTemplate: MacPrintTemplateSpec,
        enableSoftProof: Bool,
        title: String?
    ) {
        guard let tplData = try? JSONEncoder().encode(printTemplate),
              let tplObj = try? JSONSerialization.jsonObject(with: tplData) else {
            newDocumentTab(width: width, height: height)
            return
        }
        var payload: [String: Any] = [
            "type": "new_document_tab_with_template",
            "width": Int(width),
            "height": Int(height),
            "dpi": dpi,
            "transparent_bg": transparentBg,
            "print_template": tplObj,
            "enable_soft_proof": enableSoftProof,
        ]
        if let title, !title.isEmpty {
            payload["title"] = title
        }
        dispatch(payload)
    }

    func togglePrintTemplateGuides() {
        dispatch(["type": "toggle_print_template_guides"])
    }

    func togglePrintTemplateMask() {
        dispatch(["type": "toggle_print_template_mask"])
    }

    func clearPrintTemplate() {
        dispatch(["type": "set_print_template", "template": NSNull()])
    }

    func switchDocumentTab(_ index: Int) {
        dispatch(["type": "switch_document_tab", "index": index])
    }

    func closeDocumentTab(_ index: Int) {
        dispatch(["type": "close_document_tab", "index": index])
    }

    func closeDocumentTabWithConfirmation(_ index: Int) {
        guard snapshot.tabs.indices.contains(index) else { return }
        guard snapshot.tabs.count > 1 else {
            closeCurrentWindowWithConfirmation()
            return
        }
        let tab = snapshot.tabs[index]
        guard tab.dirty else {
            closeDocumentTab(index)
            return
        }
        let targetWindow = hostWindow ?? NSApp.keyWindow
        guard targetWindow?.attachedSheet == nil else { return }

        switchDocumentTab(index)
        let targetTabId = tab.id

        UnsavedChangesPrompt.present(
            context: .closeTab(title: tab.title),
            isZh: isZh,
            window: targetWindow
        ) { [weak self] action in
            guard let self else { return }
            guard let resolvedIndex = self.snapshot.tabs.firstIndex(where: { $0.id == targetTabId }) else {
                return
            }
            switch action {
            case .save:
                if !self.snapshot.tabs[resolvedIndex].active {
                    self.switchDocumentTab(resolvedIndex)
                }
                self.saveProject(tabId: targetTabId) { [weak self] saved in
                    guard let self, saved else { return }
                    guard let closeIdx = self.snapshot.tabs.firstIndex(where: { $0.id == targetTabId }),
                          !self.snapshot.tabs[closeIdx].dirty
                    else {
                        return
                    }
                    self.closeDocumentTab(closeIdx)
                }
            case .dontSave:
                self.closeDocumentTab(resolvedIndex)
            case .cancel:
                break
            }
        }
    }

    func closeCurrentWindowWithConfirmation() {
        guard let window = hostWindow ?? NSApp.keyWindow else { return }
        guard hasAnyUnsavedChanges else {
            window.close()
            return
        }
        guard window.attachedSheet == nil else { return }

        UnsavedChangesPrompt.present(
            context: .closeWindow(title: documentTitle, dirtyTabCount: dirtyTabCount),
            isZh: isZh,
            window: window
        ) { [weak self, weak window] action in
            guard let self, let window else { return }
            switch action {
            case .save:
                self.saveAllDirtyTabs { saved in
                    if saved {
                        window.close()
                    }
                }
            case .dontSave:
                self.discardOwnedAutosaves()
                window.close()
            case .cancel:
                break
            }
        }
    }

    func triggerDemoAiProposal() { dispatch(["type": "trigger_demo_ai_proposal"]) }
    func setProposalOpacity(_ value: Float) { dispatch(["type": "proposal_set_opacity", "value": value]) }
    func setProposalSplitMode(_ enabled: Bool) { dispatch(["type": "proposal_set_split_mode", "enabled": enabled]) }
    func setProposalSplitX(_ value: Float) { dispatch(["type": "proposal_set_split_x", "value": value]) }
    func acceptProposal() { dispatch(["type": "proposal_accept"]) }
    func forkProposal() { dispatch(["type": "proposal_fork"]) }
    func rejectProposal() { dispatch(["type": "proposal_reject"]) }

    // MARK: - M10 AI Lineart Cleanup & Vectorization

    func setAiAssistEnabled(_ enabled: Bool) { dispatch(["type": "set_ai_assist_enabled", "enabled": enabled]) }
    func setAiCleanupProvider(_ provider: String) { dispatch(["type": "set_ai_cleanup_provider", "provider": provider]) }
    func setAiGeminiModel(_ model: String) { dispatch(["type": "set_ai_gemini_model", "model": model]) }
    func setAiGeminiBaseUrl(_ baseUrl: String) { dispatch(["type": "set_ai_gemini_base_url", "base_url": baseUrl]) }
    func setAiGeminiImageSize(_ size: String) { dispatch(["type": "set_ai_gemini_image_size", "size": size]) }
    func setAiGeminiThinking(_ enabled: Bool) { dispatch(["type": "set_ai_gemini_thinking", "enabled": enabled]) }
    func setAiCodexModel(_ model: String) { dispatch(["type": "set_ai_codex_model", "model": model]) }
    func setAiCodexExecutable(_ path: String) { dispatch(["type": "set_ai_codex_executable", "path": path]) }
    func setAiLineStyle(_ style: String) { dispatch(["type": "set_ai_line_style", "style": style]) }
    func setAiAutoAlign(_ enabled: Bool) { dispatch(["type": "set_ai_auto_align", "enabled": enabled]) }
    func setAiShowInkingAnimation(_ enabled: Bool) { dispatch(["type": "set_ai_show_inking_animation", "enabled": enabled]) }
    func setAiTimelapseRecordStrokes(_ enabled: Bool) { dispatch(["type": "set_ai_timelapse_record_strokes", "enabled": enabled]) }
    func acknowledgeAiPrivacy() { dispatch(["type": "acknowledge_ai_privacy"]) }
    func saveGeminiApiKey(_ apiKey: String) { dispatch(["type": "save_gemini_api_key", "api_key": apiKey]) }
    func deleteGeminiApiKey() { dispatch(["type": "delete_gemini_api_key"]) }
    func refreshAiCredentialStatus() { dispatch(["type": "refresh_ai_credential_status"]) }

    func startAiLineartCleanup(prompt: String, style: String? = nil, provider: String? = nil) {
        var payload: [String: Any] = ["type": "start_ai_lineart_cleanup", "prompt": prompt]
        if let style { payload["style"] = style }
        if let provider { payload["provider"] = provider }
        if dispatch(payload) {
            onRequestRender?()
        }
    }

    func cancelAiLineartCleanup() { dispatch(["type": "cancel_ai_lineart_cleanup"]) }
    func setProposalCompareMode(_ mode: String) { dispatch(["type": "proposal_set_compare_mode", "mode": mode]) }
    func nudgeProposalOffset(dx: Int32, dy: Int32) {
        dispatch(["type": "proposal_nudge_offset", "dx": Int(dx), "dy": Int(dy)])
    }
    func resetProposalOffset() { dispatch(["type": "proposal_reset_offset"]) }
    func setProposalForceLumaAlpha(_ enabled: Bool) {
        dispatch(["type": "proposal_set_force_luma_alpha", "enabled": enabled])
    }
    func vectorizeProposalWithCurrentBrush() {
        if dispatch(["type": "proposal_vectorize_with_current_brush"]) {
            onRequestRender?()
        }
    }
    func replayProposalInkingAnimation() {
        if dispatch(["type": "proposal_replay_inking_animation"]) {
            onRequestRender?()
        }
    }
    func skipProposalInkingAnimation() { dispatch(["type": "proposal_skip_inking_animation"]) }
    func vectorizeActiveLayer() { dispatch(["type": "vectorize_active_layer"]) }

    func toggleTimelapseRecording() { dispatch(["type": "toggle_timelapse_recording"]) }
    func toggleHoverTrajectory() { dispatch(["type": "toggle_hover_trajectory"]) }
    func clearTimelapseRecording() { dispatch(["type": "clear_timelapse_recording"]) }
    func toggleReplayMode() { dispatch(["type": "toggle_replay_mode"]) }
    func setReplaySource(_ source: String) { dispatch(["type": "set_replay_source", "source": source]) }
    func toggleReplayShowCursor() { dispatch(["type": "toggle_replay_show_cursor"]) }
    func toggleReplayPlaying() { dispatch(["type": "toggle_replay_playing"]) }
    func setReplayProgress(_ progress: Float) { dispatch(["type": "set_replay_progress", "progress": progress]) }

    func exportTimelapseMp4Panel(targetSecs: UInt32?) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = targetSecs == 30 ? "Timelapse-30s.mp4" : "Timelapse.mp4"
        panel.allowedContentTypes = [.mpeg4Movie]
        presentPanel(panel) { [weak self] url in
            var payload: [String: Any] = ["type": "export_timelapse_mp4_to", "path": url.path]
            if let secs = targetSecs {
                payload["target_secs"] = Int(secs)
            }
            self?.dispatch(payload)
        }
    }

    func exportTrajectoryMp4Panel() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "StrokeReplay.mp4"
        panel.allowedContentTypes = [.mpeg4Movie]
        presentPanel(panel) { [weak self] url in
            self?.dispatch(["type": "export_trajectory_mp4_to", "path": url.path])
        }
    }

    func exportTrajectoryJsonPanel() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "artwork.saier.trajectory.json"
        panel.allowedContentTypes = [.json]
        presentPanel(panel) { [weak self] url in
            self?.dispatch(["type": "export_trajectory_json_to", "path": url.path])
        }
    }

    func importTrajectoryJsonForReplayPanel() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.allowedContentTypes = [.json]
        presentPanel(panel) { [weak self] url in
            self?.dispatch(["type": "import_trajectory_json_for_replay", "path": url.path])
        }
    }

    func importTrajectoryJsonRedrawPanel() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.allowedContentTypes = [.json]
        presentPanel(panel) { [weak self] url in
            self?.dispatch(["type": "import_trajectory_json_redraw", "path": url.path])
        }
    }

    func toggleReferenceWindow() { dispatch(["type": "toggle_reference_window"]) }
    func clearReferenceImage() { dispatch(["type": "clear_reference_image"]) }
    func toggleReferenceFlipH() { dispatch(["type": "toggle_reference_flip_h"]) }
    func toggleReferenceGrayscale() { dispatch(["type": "toggle_reference_grayscale"]) }
    func setReferenceZoom(_ zoom: Float) { dispatch(["type": "set_reference_zoom", "zoom": zoom]) }
    func pickReferenceColor(x: UInt32, y: UInt32) {
        dispatch(["type": "pick_reference_color", "x": Int(x), "y": Int(y)])
    }

    func loadReferenceImagePanel() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.allowedContentTypes = [.png, .jpeg]
        presentPanel(panel) { [weak self] url in
            self?.dispatch(["type": "load_reference_image", "path": url.path])
        }
    }

    func toggleBridgeServer() { dispatch(["type": "toggle_bridge_server"]) }
    func freezeBlenderLayers() { dispatch(["type": "freeze_blender_layers"]) }
    func clearBlenderLayers() { dispatch(["type": "clear_blender_layers"]) }
    func splitBlenderByDepth(_ threshold: Float) {
        dispatch(["type": "split_blender_by_depth", "threshold": threshold])
    }
    func applyPosterGradientMapPreset(_ preset: String) {
        dispatch(["type": "apply_poster_gradient_map_preset", "preset": preset])
    }
    func refreshBlenderDetection() { dispatch(["type": "refresh_blender_detection"]) }
    func installBlenderOnDemand() { dispatch(["type": "install_blender_on_demand"]) }
    func installBlenderBridgeExtension() { dispatch(["type": "install_blender_bridge_extension"]) }
    func setCustomBlenderPath(_ path: String?) {
        if let path {
            dispatch(["type": "set_custom_blender_path", "path": path])
        } else {
            dispatch(["type": "set_custom_blender_path"])
        }
    }
    func launchBlenderWithBridge(blendPath: String? = nil) {
        if let blendPath {
            dispatch(["type": "launch_blender_with_bridge", "blend_path": blendPath])
        } else {
            dispatch(["type": "launch_blender_with_bridge"])
        }
    }

    func chooseCustomBlenderPathPanel() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.treatsFilePackagesAsDirectories = false
        var types: [UTType] = [.application]
        if let exe = UTType(filenameExtension: "") {
            types.append(exe)
        }
        panel.allowedContentTypes = types
        presentPanel(panel) { [weak self] url in
            self?.setCustomBlenderPath(url.path)
        }
    }

    func openBlendSceneWithBridgePanel() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if let blendType = UTType(filenameExtension: "blend") {
            panel.allowedContentTypes = [blendType]
        }
        presentPanel(panel) { [weak self] url in
            self?.launchBlenderWithBridge(blendPath: url.path)
        }
    }

    func setSymmetryMode(_ mode: String) { dispatch(["type": "set_symmetry_mode", "mode": mode]) }
    func setSymmetryRadialCount(_ count: UInt8) { dispatch(["type": "set_symmetry_radial_count", "count": Int(count)]) }
    func setRulerMode(_ mode: String) { dispatch(["type": "set_ruler_mode", "mode": mode]) }

    func maybeStartStartupUpdateCheck() { dispatch(["type": "maybe_start_startup_update_check"]) }
    func setAutoCheckUpdates(_ enabled: Bool, persist: Bool = true) {
        dispatch(["type": "set_auto_check_updates", "enabled": enabled, "persist": persist])
    }
    func checkForUpdates() { dispatch(["type": "check_for_updates"]) }
    func downloadUpdate() { dispatch(["type": "download_update"]) }
    func dismissUpdateBanner() { dispatch(["type": "dismiss_update_banner"]) }
    func skipUpdateVersion(_ version: String, persist: Bool = true) {
        dispatch(["type": "skip_update_version", "version": version, "persist": persist])
    }

    func triggerPluginAction(plugin: MacPluginView, action: MacPluginActionView) {
        if action.hasParameters {
            pendingPluginAction = PendingPluginAction(plugin: plugin, action: action)
        } else {
            runPluginAction(pluginId: plugin.id, actionId: action.id)
        }
    }

    func runPluginAction(pluginId: String, actionId: String, params: [String: Any] = [:]) {
        dispatch([
            "type": "run_plugin_action",
            "plugin_id": pluginId,
            "action_id": actionId,
            "params": params,
        ])
    }

    func togglePluginEnabled(_ pluginId: String) {
        dispatch(["type": "toggle_plugin_enabled", "plugin_id": pluginId])
    }

    func installPluginFromPath(_ path: String) {
        dispatch(["type": "install_plugin", "path": path])
    }

    func installPluginPanel() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        var types: [UTType] = [.json, .zip]
        if let extType = UTType(filenameExtension: "saierext") {
            types.insert(extType, at: 0)
        }
        panel.allowedContentTypes = types
        presentPanel(panel) { [weak self] url in
            guard let self else { return }
            self.installPluginFromPath(url.path)
            WorkspaceRegistry.shared.reloadPluginsAll()
        }
    }

    func uninstallPlugin(_ pluginId: String) {
        dispatch(["type": "uninstall_plugin", "plugin_id": pluginId])
    }

    func reloadPlugins() {
        dispatch(["type": "reload_plugins"])
    }

    func exportStarterPlugin(to path: String) {
        dispatch(["type": "export_starter_plugin", "path": path])
    }

    func exportStarterPluginPanel() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "starter-pack.saierext"
        if let extType = UTType(filenameExtension: "saierext") {
            panel.allowedContentTypes = [extType]
        }
        presentPanel(panel) { [weak self] url in
            self?.exportStarterPlugin(to: url.path)
        }
    }

    func revealPluginsDir() {
        dispatch(["type": "reveal_plugins_dir"])
    }

    func selectTheme(_ themeId: String) {
        dispatch(["type": "select_theme", "theme_id": themeId])
    }

    func refreshComponents() {
        dispatch(["type": "refresh_components"])
    }

    func installComponentFromPath(
        componentId: String,
        path: String,
        version: String,
        sha256: String? = nil
    ) {
        var payload: [String: Any] = [
            "type": "install_component_from_path",
            "component_id": componentId,
            "path": path,
            "version": version,
        ]
        if let sha256 { payload["sha256"] = sha256 }
        dispatch(payload)
    }

    func installComponentFromPathPanel(componentId: String) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        presentPanel(panel) { [weak self] url in
            self?.installComponentFromPath(
                componentId: componentId,
                path: url.path,
                version: "local"
            )
        }
    }

    func rollbackComponent(_ componentId: String) {
        dispatch(["type": "rollback_component", "component_id": componentId])
    }

    func uninstallComponent(_ componentId: String) {
        dispatch(["type": "uninstall_component", "component_id": componentId])
    }

    func cancelComponentJob() {
        dispatch(["type": "cancel_component_job"])
    }

    func revealComponentsDir() {
        dispatch(["type": "reveal_components_dir"])
    }

    func setSecondaryColor(r: Float, g: Float, b: Float, a: Float = 1.0) {
        dispatch(["type": "set_secondary_color", "r": r, "g": g, "b": b, "a": a])
    }

    func setToolStripSide(_ side: String) {
        dispatch(["type": "set_tool_strip_side", "side": side])
    }

    func panToDocPoint(x: Float, y: Float) {
        dispatch(["type": "pan_to_doc_point", "x": x, "y": y])
    }

    func setSelectionOp(_ op: String) { dispatch(["type": "set_selection_op", "op": op]) }
    func selectAll() { dispatch(["type": "select_all"]) }
    func deselect() { dispatch(["type": "deselect"]) }
    func cancelSelectionDrag() { dispatch(["type": "cancel_selection_drag"]) }
    func invertSelection() { dispatch(["type": "invert_selection"]) }

    func addLayerMask(_ id: UInt64) { dispatch(["type": "add_layer_mask", "id": id]) }
    func deleteLayerMask(_ id: UInt64) { dispatch(["type": "delete_layer_mask", "id": id]) }
    func toggleLayerMaskEnabled(_ id: UInt64) { dispatch(["type": "toggle_layer_mask_enabled", "id": id]) }
    func toggleEditLayerMask(_ id: UInt64) { dispatch(["type": "toggle_edit_layer_mask", "id": id]) }

    func applyHueSaturation(hueDeg: Float, satDelta: Float, lightDelta: Float) {
        dispatch([
            "type": "apply_hue_saturation",
            "hue_deg": hueDeg,
            "sat_delta": satDelta,
            "light_delta": lightDelta,
        ])
    }

    func previewHueSaturation(hueDeg: Float, satDelta: Float, lightDelta: Float) {
        dispatch([
            "type": "preview_hue_saturation",
            "hue_deg": hueDeg,
            "sat_delta": satDelta,
            "light_delta": lightDelta,
        ])
    }

    func applyBrightnessContrast(brightness: Float, contrast: Float) {
        dispatch([
            "type": "apply_brightness_contrast",
            "brightness": brightness,
            "contrast": contrast,
        ])
    }

    func previewBrightnessContrast(brightness: Float, contrast: Float) {
        dispatch([
            "type": "preview_brightness_contrast",
            "brightness": brightness,
            "contrast": contrast,
        ])
    }

    func applyGaussianBlur(radius: Float) {
        dispatch(["type": "apply_gaussian_blur", "radius": radius])
    }

    func previewGaussianBlur(radius: Float) {
        dispatch(["type": "preview_gaussian_blur", "radius": radius])
    }

    func applyInvertColors() {
        dispatch(["type": "apply_invert_colors"])
    }

    func previewInvertColors() {
        dispatch(["type": "preview_invert_colors"])
    }

    func clearFilterPreview() {
        dispatch(["type": "clear_filter_preview"])
    }

    func applyGradientMap(_ stops: [MacGradientStop]) {
        dispatch(["type": "apply_gradient_map", "stops": stops.map(\.commandPayload)])
    }

    func previewGradientMap(_ stops: [MacGradientStop]) {
        dispatch(["type": "preview_gradient_map", "stops": stops.map(\.commandPayload)])
    }

    func addGradientMapLayer(_ stops: [MacGradientStop]) {
        dispatch(["type": "add_gradient_map_layer", "stops": stops.map(\.commandPayload)])
    }

    func updateGradientMapLayer(_ id: UInt64, stops: [MacGradientStop]) {
        dispatch(["type": "update_gradient_map_layer", "id": id, "stops": stops.map(\.commandPayload)])
    }

    func previewGradientMapLayer(_ id: UInt64, stops: [MacGradientStop]) {
        dispatch(["type": "preview_gradient_map_layer", "id": id, "stops": stops.map(\.commandPayload)])
    }

    func flipCanvasDocumentHorizontal() { dispatch(["type": "flip_canvas_document_horizontal"]) }
    func flipCanvasDocumentVertical() { dispatch(["type": "flip_canvas_document_vertical"]) }
    func rotateCanvasDocument90Cw() { dispatch(["type": "rotate_canvas_document_90_cw"]) }
    func resizeCanvas(width: UInt32, height: UInt32, anchorCenter: Bool) {
        dispatch([
            "type": "resize_canvas",
            "width": Int(width),
            "height": Int(height),
            "anchor_center": anchorCenter,
        ])
    }

    // MARK: - P0/P1 Recovery, Transform, Brush Dynamics, Curve, Animation & Split Preview

    func restoreAutosave() {
        restoreDrafts(["type": "restore_autosave"])
    }

    func restoreAllRecoveryItems() {
        restoreDrafts(["type": "restore_all_recovery_items"])
    }

    func restoreRecoveryItem(id: String) {
        restoreDrafts(["type": "restore_recovery_item", "id": id], id: id)
    }

    func discardRecoveryItem(id: String) {
        dispatch(["type": "discard_recovery_item", "id": id])
        autosaveRecoveryError = nil
    }

    private func restoreDrafts(_ command: [String: Any], id: String? = nil) {
        let dispatched = dispatch(command)
        let failed = id.map { requested in snapshot.recoveryItems.contains { $0.id == requested } }
            ?? snapshot.autosaveAvailable
        guard failed else {
            autosaveRecoveryError = nil
            return
        }
        autosaveRecoveryError = dispatched && !snapshot.statusMessage.isEmpty
            ? snapshot.statusMessage
            : L10n.pick(isZh, "无法恢复自动保存的工程。", "Could not restore the autosaved project.")
    }

    func discardAutosave() {
        dispatch(["type": "discard_autosave"])
        autosaveRecoveryError = nil
    }
    func discardOwnedAutosaves() {
        if dispatch(["type": "discard_owned_autosaves"]) {
            didDiscardOwnedAutosaves = true
        }
    }
    func dismissCrashNotice() { dispatch(["type": "dismiss_crash_notice"]) }

    func openFeedbackSheet(isCrash: Bool = false) {
        feedbackPresetCrash = isCrash
        showFeedbackSheet = true
    }

    func recordLog(level: String, source: String, message: String) {
        level.withCString { lvl in
            source.withCString { src in
                message.withCString { msg in
                    saier_studio_record_log(lvl, src, msg)
                }
            }
        }
    }

    func collectDiagnosticsV2Json(version: String) -> String {
        guard let handle = activeHandle else { return "" }
        #if arch(arm64)
        let platform = "macos-arm64"
        #else
        let platform = "macos-x86_64"
        #endif
        return platform.withCString { plat in
            version.withCString { bld in
                guard let ptr = saier_studio_collect_diagnostics_v2_json(handle, plat, bld) else { return "" }
                defer { saier_studio_free_string(ptr) }
                return String(cString: ptr)
            }
        }
    }

    @discardableResult
    func exportDiagnostics(to url: URL) -> Bool {
        guard let handle = activeHandle else { return false }
        return url.path.withCString { pathPtr in
            saier_studio_export_diagnostics_file(handle, pathPtr)
        }
    }

    func exportDiagnosticsWithPanel() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "saier-diagnostics-\(Int(Date().timeIntervalSince1970)).json"
        panel.allowedContentTypes = [.json, .plainText]
        panel.begin { [weak self] response in
            guard response == .OK, let url = panel.url else { return }
            Task { @MainActor in
                self?.exportDiagnostics(to: url)
            }
        }
    }
    func checkExternalFileChanges() { dispatch(["type": "check_external_file_changes"]) }
    private static func buildConflictCopyURL(for originalPath: String) -> URL {
        let original = URL(fileURLWithPath: originalPath)
        let parent = original.deletingLastPathComponent()
        let ext = original.pathExtension.isEmpty ? "saier" : original.pathExtension
        let stemBase = original.deletingPathExtension().lastPathComponent
        let stem = stemBase.isEmpty ? "project" : stemBase
        let fmt = DateFormatter()
        fmt.locale = Locale(identifier: "en_US_POSIX")
        fmt.timeZone = TimeZone(secondsFromGMT: 0)
        fmt.dateFormat = "yyyy-MM-dd HH-mm-ss"
        let stamp = fmt.string(from: Date())

        let first = parent.appendingPathComponent("\(stem) (conflict \(stamp)).\(ext)")
        if !FileManager.default.fileExists(atPath: first.path) {
            return first
        }
        for n in 2...999 {
            let candidate = parent.appendingPathComponent("\(stem) (conflict \(stamp)-\(n)).\(ext)")
            if !FileManager.default.fileExists(atPath: candidate.path) {
                return candidate
            }
        }
        return parent.appendingPathComponent("\(stem) (conflict \(stamp)-\(ProcessInfo.processInfo.processIdentifier)).\(ext)")
    }

    func resolveConflictSaveCopy() {
        if let conflictPath = snapshot.externalConflictPath ?? snapshot.currentProjectPath,
           shouldCoordinateSave(to: conflictPath)
        {
            let copyURL = Self.buildConflictCopyURL(for: conflictPath)
            performCoordinatedSave(
                explicitPath: copyURL.path,
                targetPath: copyURL.path,
                tabId: nil,
                expectedGeneration: nil,
                forceOverwrite: false,
                noClobber: true,
                completion: { _ in }
            )
            return
        }
        dispatch(["type": "resolve_conflict_save_copy"])
    }
    func resolveConflictReload() {
        if let target = snapshot.externalConflictPath ?? snapshot.currentProjectPath,
           cloudCoordinator.inspect(URL(fileURLWithPath: target)).requiresCoordination
        {
            loadOrHydrateDocument(path: target, replacingActiveTab: true)
            return
        }
        dispatch(["type": "resolve_conflict_reload"])
    }
    func resolveConflictOverwrite() {
        if let conflictPath = snapshot.externalConflictPath ?? snapshot.currentProjectPath,
           shouldCoordinateSave(to: conflictPath)
        {
            performCoordinatedSave(
                explicitPath: conflictPath,
                targetPath: conflictPath,
                tabId: nil,
                expectedGeneration: nil,
                forceOverwrite: true,
                completion: { _ in }
            )
            return
        }
        dispatch(["type": "resolve_conflict_overwrite"])
    }
    func dismissExternalConflict() { dispatch(["type": "dismiss_external_conflict"]) }
    func setSyncLibraryDir(_ path: String?, persistPrefs: Bool = true) {
        var cmd: [String: Any] = [
            "type": "set_sync_library_dir",
            "persist_prefs": persistPrefs,
        ]
        if let path {
            cmd["path"] = path
        }
        dispatch(cmd)
    }
    func syncLibraryNow() {
        dispatch(["type": "sync_library_now"])
        if let libPath = snapshot.syncLibraryDir, !libPath.isEmpty {
            hydrateCloudLibrary(in: libPath, refreshEvenIfZero: false)
        }
    }
    func revealSyncLibraryDir() { dispatch(["type": "reveal_sync_library_dir"]) }
    func chooseSyncLibraryFolderPanel(onSelected: @escaping @MainActor (String) -> Void) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.message = L10n.pick(
            isZh,
            "选择用于多设备同步的资源库目录（推荐 iCloud Drive / OneDrive / Dropbox 中的 SaierLibrary 文件夹）",
            "Choose a folder to sync your artist library (e.g. a SaierLibrary folder inside iCloud Drive / OneDrive / Dropbox)"
        )
        panel.prompt = L10n.pick(isZh, "选择目录", "Choose Folder")
        if let current = snapshot.syncLibraryDir, !current.isEmpty {
            panel.directoryURL = URL(fileURLWithPath: current)
        }
        presentPanel(
            panel,
            onCancel: {},
            onComplete: { url in
                onSelected(url.path)
            }
        )
    }

    func handleDroppedURLs(_ urls: [URL]) {
        var documentURLs: [URL] = []
        for url in urls {
            let ext = cloudCoordinator.logicalExtension(for: url)
            if Self.documentReplacingExtensions.contains(ext) {
                documentURLs.append(url)
            } else {
                dispatch(["type": "drop_file", "path": url.path])
            }
        }
        openDocumentURLs(documentURLs)
    }

    func beginFreeTransform() { dispatch(["type": "begin_free_transform"]) }
    func commitFreeTransform() { dispatch(["type": "commit_free_transform"]) }
    func cancelFreeTransform() { dispatch(["type": "cancel_free_transform"]) }
    func setTransformMode(_ mode: String) { dispatch(["type": "set_transform_mode", "mode": mode]) }
    func flipTransformHorizontal() { dispatch(["type": "flip_transform_horizontal"]) }
    func flipTransformVertical() { dispatch(["type": "flip_transform_vertical"]) }
    func transformRotateByDeg(_ deg: Float) { dispatch(["type": "transform_rotate_by_deg", "deg": deg]) }
    func transformScaleBy(_ factor: Float) { dispatch(["type": "transform_scale_by", "factor": factor]) }

    func setBrushTexture(_ texture: String) { dispatch(["type": "set_brush_texture", "texture": texture]) }
    func setBrushTextureStrength(_ value: Float) { dispatch(["type": "set_brush_texture_strength", "value": value]) }
    func setBrushRoundness(_ value: Float) { dispatch(["type": "set_brush_roundness", "value": value]) }
    func setBrushRotation(_ value: Float) { dispatch(["type": "set_brush_rotation", "value": value]) }
    func setBrushAngleFollow(_ enabled: Bool) { dispatch(["type": "set_brush_angle_follow", "enabled": enabled]) }
    func setBrushScatter(_ value: Float) { dispatch(["type": "set_brush_scatter", "value": value]) }
    func setBrushSizeJitter(_ value: Float) { dispatch(["type": "set_brush_size_jitter", "value": value]) }
    func setBrushAngleJitter(_ value: Float) { dispatch(["type": "set_brush_angle_jitter", "value": value]) }
    func setBrushMinSize(_ value: Float) { dispatch(["type": "set_brush_min_size", "value": value]) }
    func setBrushMinDensity(_ value: Float) { dispatch(["type": "set_brush_min_density", "value": value]) }
    func setBrushBlending(_ value: Float) { dispatch(["type": "set_brush_blending", "value": value]) }
    func setBrushPressureMixSimple(_ value: Float) {
        dispatch(["type": "set_brush_pressure_mix_simple", "value": value])
    }
    func setBrushPressureMix(colorLoad: Float, blending: Float, dilution: Float) {
        dispatch([
            "type": "set_brush_pressure_mix",
            "color_load": colorLoad, "blending": blending, "dilution": dilution,
        ])
    }
    func setBrushKeepOpacity(_ enabled: Bool) { dispatch(["type": "set_brush_keep_opacity", "enabled": enabled]) }
    func setBrushPigmentMix(_ value: Float) { dispatch(["type": "set_brush_pigment_mix", "value": value]) }
    func setBrushColorMixSpace(_ value: String) { dispatch(["type": "set_brush_color_mix_space", "value": value]) }
    func setBrushPigmentLuminancePreserve(_ value: Float) { dispatch(["type": "set_brush_pigment_luminance_preserve", "value": value]) }
    func setBrushWaterAmount(_ value: Float) { dispatch(["type": "set_brush_water_amount", "value": value]) }
    func setBrushWaterDiffusion(_ value: Float) { dispatch(["type": "set_brush_water_diffusion", "value": value]) }
    func setBrushGranulation(_ value: Float) { dispatch(["type": "set_brush_granulation", "value": value]) }
    func setBrushBackrunStrength(_ value: Float) { dispatch(["type": "set_brush_backrun_strength", "value": value]) }
    func setBrushImpastoDepth(_ value: Float) { dispatch(["type": "set_brush_impasto_depth", "value": value]) }
    func setBrushImpastoGloss(_ value: Float) { dispatch(["type": "set_brush_impasto_gloss", "value": value]) }
    func setBrushHueJitter(_ value: Float) { dispatch(["type": "set_brush_hue_jitter", "value": value]) }
    func setBrushSaturationJitter(_ value: Float) { dispatch(["type": "set_brush_saturation_jitter", "value": value]) }
    func setBrushLightnessJitter(_ value: Float) { dispatch(["type": "set_brush_lightness_jitter", "value": value]) }
    func setBrushFgBgJitter(_ value: Float) { dispatch(["type": "set_brush_fg_bg_jitter", "value": value]) }
    func setBrushColorPressureShift(_ value: Float) { dispatch(["type": "set_brush_color_pressure_shift", "value": value]) }
    func setBrushColorVelocityShift(_ value: Float) { dispatch(["type": "set_brush_color_velocity_shift", "value": value]) }
    func setBrushDualTipId(_ id: String?) {
        if let id, !id.isEmpty {
            dispatch(["type": "set_brush_dual_tip_id", "id": id])
        } else {
            dispatch(["type": "set_brush_dual_tip_id", "id": NSNull()])
        }
    }
    func setBrushDualTipScale(_ value: Float) { dispatch(["type": "set_brush_dual_tip_scale", "value": value]) }
    func setBrushDualTipScatter(_ value: Float) { dispatch(["type": "set_brush_dual_tip_scatter", "value": value]) }
    func setBrushDualTipRotation(_ value: Float) { dispatch(["type": "set_brush_dual_tip_rotation", "value": value]) }
    func setBrushDualTipStrength(_ value: Float) { dispatch(["type": "set_brush_dual_tip_strength", "value": value]) }
    func setBrushDualTipBlend(_ blend: String) { dispatch(["type": "set_brush_dual_tip_blend", "blend": blend]) }
    func selectBuiltinBrushPreset(_ id: String) { dispatch(["type": "select_builtin_brush_preset", "id": id]) }
    func dryActiveLayer() { dispatch(["type": "dry_active_layer"]) }
    func dryAllLayers() { dispatch(["type": "dry_all_layers"]) }
    func previewImpastoLighting(enabled: Bool, azimuthDeg: Float, elevationDeg: Float, strength: Float, specular: Float) {
        dispatch([
            "type": "preview_impasto_lighting",
            "enabled": enabled,
            "azimuth_deg": azimuthDeg,
            "elevation_deg": elevationDeg,
            "strength": strength,
            "specular": specular,
        ])
    }
    func setImpastoLighting(enabled: Bool, azimuthDeg: Float, elevationDeg: Float, strength: Float, specular: Float) {
        dispatch([
            "type": "set_impasto_lighting",
            "enabled": enabled,
            "azimuth_deg": azimuthDeg,
            "elevation_deg": elevationDeg,
            "strength": strength,
            "specular": specular,
        ])
    }
    func setBrushTiltSize(_ value: Float) { dispatch(["type": "set_brush_tilt_size", "value": value]) }
    func setBrushTiltRoundness(_ value: Float) { dispatch(["type": "set_brush_tilt_roundness", "value": value]) }
    func setBrushTiltAngleFollow(_ value: Float) { dispatch(["type": "set_brush_tilt_angle_follow", "value": value]) }
    func setBrushTiltScatter(_ value: Float) { dispatch(["type": "set_brush_tilt_scatter", "value": value]) }
    func setBrushTiltTextureDensity(_ value: Float) { dispatch(["type": "set_brush_tilt_texture_density", "value": value]) }
    func selectBuiltinBrushTip(_ tipId: String) { dispatch(["type": "select_builtin_brush_tip", "tip_id": tipId]) }
    func setWatercolorDilution(_ value: Float) { dispatch(["type": "set_watercolor_dilution", "value": value]) }
    func setWatercolorPersistence(_ value: Float) { dispatch(["type": "set_watercolor_persistence", "value": value]) }
    func setWatercolorWetEdge(_ value: Float) { dispatch(["type": "set_watercolor_wet_edge", "value": value]) }
    func setSmudgeSampleAllLayers(_ enabled: Bool) { dispatch(["type": "set_smudge_sample_all_layers", "enabled": enabled]) }

    func saveCustomBrushPreset() { dispatch(["type": "save_custom_brush_preset"]) }
    func selectCustomBrushPreset(_ id: String) { dispatch(["type": "select_custom_brush_preset", "id": id]) }
    func deleteCustomBrushPreset(_ id: String) { dispatch(["type": "delete_custom_brush_preset", "id": id]) }
    func duplicateCustomBrushPreset(_ id: String) { dispatch(["type": "duplicate_custom_brush_preset", "id": id]) }
    func renameCustomBrushPreset(_ id: String, name: String) {
        dispatch(["type": "rename_custom_brush_preset", "id": id, "name": name])
    }
    func setCustomBrushPresetGroup(_ id: String, group: String?) {
        var payload: [String: Any] = ["type": "set_custom_brush_preset_group", "id": id]
        payload["group"] = group ?? NSNull()
        dispatch(payload)
    }
    func reorderCustomBrushPreset(_ id: String, delta: Int32) {
        dispatch(["type": "reorder_custom_brush_preset", "id": id, "delta": Int(delta)])
    }
    func setBrushShelfHeight(_ height: Float) {
        dispatch(["type": "set_brush_shelf_height", "height": height])
    }
    func moveBrushShelfSlot(tab: String, fromSlot: Int, toSlot: Int) {
        dispatch([
            "type": "move_brush_shelf_slot",
            "tab": tab,
            "from_slot": fromSlot,
            "to_slot": toSlot,
        ])
    }
    func insertBrushShelfBlankSlot(tab: String, slot: Int) {
        dispatch([
            "type": "insert_brush_shelf_blank_slot",
            "tab": tab,
            "slot": slot,
        ])
    }
    func removeBrushShelfBlankSlot(tab: String, slot: Int) {
        dispatch([
            "type": "remove_brush_shelf_blank_slot",
            "tab": tab,
            "slot": slot,
        ])
    }
    func compactBrushShelfTab(_ tab: String) {
        dispatch(["type": "compact_brush_shelf_tab", "tab": tab])
    }
    func resetBrushShelfTab(_ tab: String) {
        dispatch(["type": "reset_brush_shelf_tab", "tab": tab])
    }
    func saveCustomBrushPresetAtSlot(_ slot: Int, tab: String? = nil) {
        var payload: [String: Any] = ["type": "save_custom_brush_preset_at_slot", "slot": slot]
        if let tab {
            payload["tab"] = tab
        }
        dispatch(payload)
    }
    func createBrushShelfTab(_ name: String) {
        dispatch(["type": "create_brush_shelf_tab", "name": name])
    }
    func renameBrushShelfTab(_ tab: String, name: String) {
        dispatch(["type": "rename_brush_shelf_tab", "tab": tab, "name": name])
    }
    func deleteBrushShelfTab(_ tab: String) {
        dispatch(["type": "delete_brush_shelf_tab", "tab": tab])
    }
    func reorderBrushShelfTab(_ tab: String, delta: Int32) {
        dispatch(["type": "reorder_brush_shelf_tab", "tab": tab, "delta": Int(delta)])
    }
    func resetAllBrushShelfTabs() {
        dispatch(["type": "reset_all_brush_shelf_tabs"])
    }
    func addBrushToShelfTab(tab: String, brushRef: String, slot: Int? = nil) {
        var payload: [String: Any] = [
            "type": "add_brush_to_shelf_tab",
            "tab": tab,
            "brush_ref": brushRef,
        ]
        if let slot {
            payload["slot"] = slot
        }
        dispatch(payload)
    }
    func removeBrushFromShelfTab(tab: String, slot: Int) {
        dispatch([
            "type": "remove_brush_from_shelf_tab",
            "tab": tab,
            "slot": slot,
        ])
    }
    func resetActiveBrushToDefault() { dispatch(["type": "reset_active_brush_to_default"]) }
    func selectCustomBrushTexture(_ id: String?) {
        var payload: [String: Any] = ["type": "select_custom_brush_texture"]
        payload["id"] = id ?? NSNull()
        dispatch(payload)
    }
    func setSai2CompactBrushPanel(_ enabled: Bool) {
        dispatch(["type": "set_sai2_compact_brush_panel", "enabled": enabled])
    }
    func setColorWheelStyle(_ style: String) {
        dispatch(["type": "set_color_wheel_style", "style": style])
    }
    func exportBrushPackage() { dispatch(["type": "export_brush_package"]) }
    func importBrushPackage() { dispatch(["type": "import_brush_package"]) }
    func importBrushPackageFromPath(_ path: String) {
        dispatch(["type": "import_brush_package_from_path", "path": path])
    }
    func importBrushPackageJson(_ json: String) {
        dispatch(["type": "import_brush_package_json", "json": json])
    }
    func tryBrushPackageJson(_ json: String) {
        dispatch(["type": "try_brush_package_json", "json": json])
    }
    nonisolated static func loadCuratedBrushMarketplace() -> MacBrushMarketplaceResponse {
        guard let cPtr = saier_studio_brush_marketplace_curated_json() else {
            return MacBrushMarketplaceResponse(entries: [], offline: true, needsLogin: false, error: nil)
        }
        defer { saier_studio_free_string(cPtr) }
        let json = String(cString: cPtr)
        return (try? JSONDecoder().decode(MacBrushMarketplaceResponse.self, from: Data(json.utf8)))
            ?? MacBrushMarketplaceResponse(entries: [], offline: true, needsLogin: false, error: "decode_error")
    }
    nonisolated static func fetchBrushMarketplace(bearerToken: String?, expectedUID: String?) -> MacBrushMarketplaceResponse {
        let cPtr: UnsafeMutablePointer<CChar>? = bearerToken.map { tok in
            tok.withCString { tPtr in
                (expectedUID ?? "").withCString { uPtr in
                    saier_studio_brush_marketplace_fetch_json(tPtr, uPtr)
                }
            }
        } ?? saier_studio_brush_marketplace_fetch_json(nil, nil)
        guard let ptr = cPtr else {
            return loadCuratedBrushMarketplace()
        }
        defer { saier_studio_free_string(ptr) }
        let json = String(cString: ptr)
        return (try? JSONDecoder().decode(MacBrushMarketplaceResponse.self, from: Data(json.utf8)))
            ?? loadCuratedBrushMarketplace()
    }
    func renderPrintMockup3DImage(
        preset: String,
        finish: String,
        yaw: Float,
        pitch: Float,
        spineMm: Float,
        softProof: Bool,
        darkMode: Bool,
        acrylicDieCut: Bool = true,
        acrylicPrintMode: UInt32 = 0,
        acrylicGlare: Bool = true,
        acrylicMarginMm: Float = 3.5,
        width: UInt32 = 960,
        height: UInt32 = 540
    ) -> CGImage? {
        guard let handle = activeHandle else { return nil }
        let byteCount = Int(width) * Int(height) * 4
        var buffer = [UInt8](repeating: 0, count: byteCount)
        let ok = preset.withCString { presetPtr in
            finish.withCString { finishPtr in
                buffer.withUnsafeMutableBufferPointer { dst in
                    saier_studio_render_print_mockup_3d_rgba_v2(
                        handle,
                        presetPtr,
                        finishPtr,
                        yaw,
                        pitch,
                        spineMm,
                        softProof,
                        darkMode,
                        Float(CACurrentMediaTime().truncatingRemainder(dividingBy: 3600.0)),
                        acrylicDieCut,
                        acrylicPrintMode,
                        acrylicGlare,
                        acrylicMarginMm,
                        width,
                        height,
                        dst.baseAddress,
                        dst.count
                    )
                }
            }
        }
        guard ok else { return nil }
        let data = Data(buffer)
        guard let provider = CGDataProvider(data: data as CFData) else { return nil }
        return CGImage(
            width: Int(width),
            height: Int(height),
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: Int(width) * 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue),
            provider: provider,
            decode: nil,
            shouldInterpolate: true,
            intent: .defaultIntent
        )
    }

    nonisolated static func renderBrushPackagePreviewImage(
        packageJson: String,
        width: UInt32,
        height: UInt32,
        darkMode: Bool
    ) -> CGImage? {
        let byteCount = Int(width) * Int(height) * 4
        var buffer = [UInt8](repeating: 0, count: byteCount)
        let ok = packageJson.withCString { jsonPtr in
            buffer.withUnsafeMutableBufferPointer { dst in
                saier_studio_render_brush_package_preview_rgba(
                    jsonPtr,
                    width,
                    height,
                    darkMode,
                    dst.baseAddress,
                    dst.count
                )
            }
        }
        guard ok else { return nil }
        let data = Data(buffer)
        guard let provider = CGDataProvider(data: data as CFData) else { return nil }
        return CGImage(
            width: Int(width),
            height: Int(height),
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: Int(width) * 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue),
            provider: provider,
            decode: nil,
            shouldInterpolate: true,
            intent: .defaultIntent
        )
    }
    func exportBrushPackageToPath(_ path: String) {
        dispatch(["type": "export_brush_package_to_path", "path": path])
    }

    func presentImportBrushPanel() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        var types: [UTType] = [.png, .bmp]
        for ext in ["saierbrush", "saierbrushes", "abr", "ini"] {
            if let ut = UTType(filenameExtension: ext) {
                types.append(ut)
            }
        }
        panel.allowedContentTypes = types
        presentPanel(panel) { [weak self] url in
            self?.importBrushPackageFromPath(url.path)
        }
    }

    func presentImportSai2FolderPanel() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        presentPanel(panel) { [weak self] url in
            self?.importBrushPackageFromPath(url.path)
        }
    }

    func presentExportBrushPanel() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "brush.saierbrush"
        if let ut = UTType(filenameExtension: "saierbrush") {
            panel.allowedContentTypes = [ut]
        }
        presentPanel(panel) { [weak self] url in
            self?.exportBrushPackageToPath(url.path)
        }
    }

    func applyPressureCurvePreset(_ preset: String) { dispatch(["type": "apply_pressure_curve_preset", "preset": preset]) }
    func setGlobalPressureCurve(_ points: [[Float]]) {
        dispatch(["type": "set_global_pressure_curve", "points": points.map { $0.map { Double($0) } }])
    }
    func setKeymapPreset(_ preset: String) { dispatch(["type": "set_keymap_preset", "preset": preset]) }

    func toggleAnimationTimeline() { dispatch(["type": "toggle_animation_timeline"]) }
    func addAnimationFrame() { dispatch(["type": "add_animation_frame"]) }
    func duplicateAnimationFrame() { dispatch(["type": "duplicate_animation_frame"]) }
    func deleteAnimationFrame() { dispatch(["type": "delete_animation_frame"]) }
    func selectAnimationFrame(_ index: Int) { dispatch(["type": "select_animation_frame", "index": index]) }
    func toggleAnimationPlayback() { dispatch(["type": "toggle_animation_playback"]) }
    func setAnimationFps(_ fps: Float) { dispatch(["type": "set_animation_fps", "fps": fps]) }
    func toggleOnionSkin() { dispatch(["type": "toggle_onion_skin"]) }
    func setOnionSkinOpacity(_ value: Float) { dispatch(["type": "set_onion_skin_opacity", "value": value]) }

    func applyToneCurves(_ rgb: [[Float]]) {
        dispatch(["type": "apply_tone_curves", "rgb": rgb.map { $0.map { Double($0) } }])
    }
    func previewToneCurves(_ rgb: [[Float]]) {
        dispatch(["type": "preview_tone_curves", "rgb": rgb.map { $0.map { Double($0) } }])
    }
    func applyLevels(black: Float, gamma: Float, white: Float) {
        dispatch(["type": "apply_levels", "black": black, "gamma": gamma, "white": white])
    }
    func previewLevels(black: Float, gamma: Float, white: Float) {
        dispatch(["type": "preview_levels", "black": black, "gamma": gamma, "white": white])
    }
    func applyOutlineStroke(widthPx: Float, color: Color) {
        guard let ns = NSColor(color).usingColorSpace(.sRGB) else { return }
        dispatch([
            "type": "apply_outline_stroke",
            "width_px": widthPx,
            "color": [ns.redComponent, ns.greenComponent, ns.blueComponent, 1.0],
        ])
    }
    func previewOutlineStroke(widthPx: Float, color: Color) {
        guard let ns = NSColor(color).usingColorSpace(.sRGB) else { return }
        dispatch([
            "type": "preview_outline_stroke",
            "width_px": widthPx,
            "color": [ns.redComponent, ns.greenComponent, ns.blueComponent, 1.0],
        ])
    }
    func applyDropShadow(offsetX: Float, offsetY: Float, blurRadius: Float, color: Color) {
        guard let ns = NSColor(color).usingColorSpace(.sRGB) else { return }
        dispatch([
            "type": "apply_drop_shadow",
            "offset_x": offsetX,
            "offset_y": offsetY,
            "blur_radius": blurRadius,
            "color": [ns.redComponent, ns.greenComponent, ns.blueComponent, 0.78],
        ])
    }
    func previewDropShadow(offsetX: Float, offsetY: Float, blurRadius: Float, color: Color) {
        guard let ns = NSColor(color).usingColorSpace(.sRGB) else { return }
        dispatch([
            "type": "preview_drop_shadow",
            "offset_x": offsetX,
            "offset_y": offsetY,
            "blur_radius": blurRadius,
            "color": [ns.redComponent, ns.greenComponent, ns.blueComponent, 0.78],
        ])
    }
    func applyFilmGrain(amount: Float, monochrome: Bool, seed: UInt32 = 42) {
        dispatch(["type": "apply_film_grain", "amount": amount, "monochrome": monochrome, "seed": Int(seed)])
    }
    func previewFilmGrain(amount: Float, monochrome: Bool, seed: UInt32 = 42) {
        dispatch(["type": "preview_film_grain", "amount": amount, "monochrome": monochrome, "seed": Int(seed)])
    }
    func applyChromaticAberration(shiftPx: Float, radial: Bool) {
        dispatch(["type": "apply_chromatic_aberration", "shift_px": shiftPx, "radial": radial])
    }
    func previewChromaticAberration(shiftPx: Float, radial: Bool) {
        dispatch(["type": "preview_chromatic_aberration", "shift_px": shiftPx, "radial": radial])
    }
    func applyHalftoneDots(cellSize: Float, contrast: Float, angleDeg: Float) {
        dispatch(["type": "apply_halftone_dots", "cell_size": cellSize, "contrast": contrast, "angle_deg": angleDeg])
    }
    func previewHalftoneDots(cellSize: Float, contrast: Float, angleDeg: Float) {
        dispatch(["type": "preview_halftone_dots", "cell_size": cellSize, "contrast": contrast, "angle_deg": angleDeg])
    }

    func setSplitViewMode(_ mode: String) { dispatch(["type": "set_split_view_mode", "mode": mode]) }
    func toggleSplitGrayscale() { dispatch(["type": "toggle_split_grayscale"]) }

    // MARK: - Edit, Selection, Recent & Keymap Dispatch

    func cutSelection() { dispatch(["type": "cut_selection"]) }
    func copySelection() { dispatch(["type": "copy_selection"]) }
    func pasteClipboard() { dispatch(["type": "paste_clipboard"]) }

    func expandSelection(px: UInt32 = 2) { dispatch(["type": "expand_selection", "px": Int(px)]) }
    func contractSelection(px: UInt32 = 2) { dispatch(["type": "contract_selection", "px": Int(px)]) }
    func featherSelection(px: UInt32 = 4) { dispatch(["type": "feather_selection", "px": Int(px)]) }
    func selectLayerOpacity(_ id: UInt64) { dispatch(["type": "select_layer_opacity", "id": id]) }
    func cropToSelection() { dispatch(["type": "crop_to_selection"]) }

    func openRecentArtwork(path: String) {
        openDocumentURLs([URL(fileURLWithPath: path)])
    }

    func saveProject(to path: String) {
        dispatch(["type": "save_project_as", "path": path])
    }

    func relocateRecentArtwork(oldPath: String, newPath: String) {
        dispatch([
            "type": "relocate_recent_artwork",
            "old_path": oldPath,
            "new_path": newPath,
        ])
    }

    func relocateRecentArtworkPanel(entry: MacRecentArtwork) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if let parentDir = entry.parentDir, entry.parentExists == true {
            panel.directoryURL = URL(fileURLWithPath: parentDir)
        }
        presentPanel(panel) { [weak self] url in
            self?.relocateRecentArtwork(oldPath: entry.path, newPath: url.path)
        }
    }

    func clearRecentArtworks() { dispatch(["type": "clear_recent_artworks"]) }
    func pruneMissingRecentArtworks() { dispatch(["type": "prune_missing_recent_artworks"]) }

    func beginTextEdit(_ id: UInt64) { dispatch(["type": "begin_text_edit", "id": id]) }
    func commitTextEdit() { dispatch(["type": "commit_text_edit"]) }
    func cancelTextEdit() { dispatch(["type": "cancel_text_edit"]) }
    func textEditInsert(_ text: String) { dispatch(["type": "text_edit_insert", "text": text]) }
    func textEditPreedit(_ text: String, start: Int, length: Int) {
        dispatch(["type": "text_edit_preedit", "text": text, "start": start, "length": length])
    }
    func textEditKey(_ key: String, extend: Bool = false) {
        dispatch(["type": "text_edit_key", "key": key, "extend": extend])
    }
    func updateActiveTextEditSpec(
        fontWeight: UInt16? = nil,
        italic: Bool? = nil,
        align: String? = nil,
        vertical: Bool? = nil
    ) {
        var payload: [String: Any] = ["type": "update_active_text_edit_spec"]
        if let fontWeight { payload["font_weight"] = Int(fontWeight) }
        if let italic { payload["italic"] = italic }
        if let align { payload["align"] = align }
        if let vertical { payload["vertical"] = vertical }
        dispatch(payload)
    }

    @discardableResult
    func triggerKeyChord(
        code: String,
        cmd: Bool = false,
        shift: Bool = false,
        alt: Bool = false,
        timestampMs: UInt64? = nil
    ) -> Bool {
        var payload: [String: Any] = [
            "type": "trigger_key_chord",
            "code": code,
            "cmd": cmd,
            "shift": shift,
            "alt": alt,
        ]
        if let timestampMs { payload["timestamp_ms"] = timestampMs }
        let handled = dispatch(payload, refreshOnFailure: false)
        if handled && snapshot.isPendingExportPsdPanel {
            _ = dispatch(["type": "clear_pending_export_psd_panel"], refreshOnFailure: false)
            if let hook = onExportPsdPanelRequested {
                hook()
            } else {
                exportPsdPanel()
            }
        }
        return handled
    }

    @discardableResult
    func keyUpCode(_ code: String, timestampMs: UInt64) -> Bool {
        dispatch(
            ["type": "key_up_code", "code": code, "timestamp_ms": timestampMs],
            refreshOnFailure: snapshot.isSpringLoadedActive || snapshot.springLoadedLabel != nil
        )
    }

    @discardableResult
    func releaseSpringTool() -> Bool {
        dispatch(
            ["type": "release_spring_tool"],
            refreshOnFailure: snapshot.isSpringLoadedActive || snapshot.springLoadedLabel != nil
        )
    }
}
