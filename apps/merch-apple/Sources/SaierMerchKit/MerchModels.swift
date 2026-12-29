import Foundation

public enum MerchCategory: String, Codable, CaseIterable, Identifiable, Sendable {
    case badge
    case book
    case acrylic
    case paper

    public var id: String { rawValue }

    public var labelZh: String {
        switch self {
        case .badge: "吧唧徽章"
        case .book: "本子 / 封面"
        case .acrylic: "亚克力立牌 / 挂件"
        case .paper: "纸品 / 票根"
        }
    }

    public var shortLabelZh: String {
        switch self {
        case .badge: "吧唧"
        case .book: "装帧"
        case .acrylic: "亚克力"
        case .paper: "纸品"
        }
    }
}

public enum MerchViewMode: String, Codable, CaseIterable, Identifiable, Sendable {
    case flat
    case showcase
    case mockup3d
    case booth
    case compare
    case motion

    public var id: String { rawValue }

    public var labelZh: String {
        switch self {
        case .flat: "平面设计"
        case .showcase: "实物预览"
        case .mockup3d: "3D 样机"
        case .booth: "同人摊位"
        case .compare: "尺寸对比"
        case .motion: "互动试玩"
        }
    }

    public var shortLabelZh: String {
        switch self {
        case .flat: "平面"
        case .showcase: "实物"
        case .mockup3d: "3D"
        case .booth: "摊位"
        case .compare: "对比"
        case .motion: "试玩"
        }
    }

    public var symbolName: String {
        switch self {
        case .flat: "square.grid.2x2"
        case .showcase: "sparkles"
        case .mockup3d: "cube"
        case .booth: "storefront"
        case .compare: "ruler"
        case .motion: "hand.tap"
        }
    }
}

public enum MerchTheme: String, Codable, CaseIterable, Identifiable, Sendable {
    case light
    case dark

    public var id: String { rawValue }
    public var labelZh: String { self == .light ? "雾白" : "夜间" }
}

public enum MerchAppearanceMode: String, Codable, CaseIterable, Identifiable, Sendable {
    case system
    case light
    case dark

    public var id: String { rawValue }

    public var labelZh: String {
        switch self {
        case .system: "跟随系统"
        case .light: "浅色（雾白）"
        case .dark: "深色（夜间）"
        }
    }

    public var shortLabelZh: String {
        switch self {
        case .system: "跟随系统"
        case .light: "浅色"
        case .dark: "深色"
        }
    }

    public var symbolName: String {
        switch self {
        case .system: "circle.lefthalf.filled"
        case .light: "sun.max"
        case .dark: "moon"
        }
    }
}

public enum MerchFinish: String, Codable, CaseIterable, Identifiable, Sendable {
    case gloss
    case matte
    case holo

    public var id: String { rawValue }
    public var labelZh: String {
        switch self {
        case .gloss: "亮面"
        case .matte: "磨砂"
        case .holo: "幻彩"
        }
    }
}

public enum MerchFoil: String, Codable, CaseIterable, Identifiable, Sendable {
    case none
    case gold
    case silver
    case rose

    public var id: String { rawValue }
    public var labelZh: String {
        switch self {
        case .none: "无"
        case .gold: "烫金"
        case .silver: "烫银"
        case .rose: "玫瑰金"
        }
    }
}

public enum MerchPalette: String, Codable, CaseIterable, Identifiable, Sendable {
    case sakura
    case sky
    case oat

    public var id: String { rawValue }
    public var labelZh: String {
        switch self {
        case .sakura: "樱花粉"
        case .sky: "晴空蓝"
        case .oat: "燕麦杏"
        }
    }
}

public enum MerchPosterScene: String, Codable, CaseIterable, Identifiable, Sendable {
    case card
    case bag

    public var id: String { rawValue }
    public var labelZh: String { self == .card ? "背卡陈列" : "帆布包" }
}

public enum MerchPosterShape: String, Codable, CaseIterable, Identifiable, Sendable {
    case portrait
    case square

    public var id: String { rawValue }
    public var labelZh: String { self == .portrait ? "竖版" : "方图" }
}

public enum MerchMotionAction: String, Codable, CaseIterable, Identifiable, Sendable {
    case peel
    case open
    case tear
    case swing
    case shaker

    public var id: String { rawValue }
    public var labelZh: String {
        switch self {
        case .peel: "揭贴纸"
        case .open: "拆包装"
        case .tear: "撕卡片"
        case .swing: "摇挂件"
        case .shaker: "摇摇乐"
        }
    }

    /// SF Symbol shown on the motion action selector cards.
    public var symbolName: String {
        switch self {
        case .peel: "hand.point.up.left"
        case .open: "shippingbox"
        case .tear: "scissors"
        case .swing: "wind"
        case .shaker: "sparkles"
        }
    }

    /// Whether this action is driven by the live spring simulation (scrub range `[-1, 1]`,
    /// continuous stage ticking) instead of a one-way `[0, 1]` progress timeline.
    public var isSpringPhysics: Bool { self == .swing || self == .shaker }
}

public enum MerchVideoShape: String, Codable, CaseIterable, Identifiable, Sendable {
    case portrait
    case square
    case story

    public var id: String { rawValue }
    public var labelZh: String {
        switch self {
        case .portrait: "3:4 竖版"
        case .square: "1:1 方图"
        case .story: "9:16 全屏"
        }
    }

    public var dimensions: (width: Int, height: Int) {
        switch self {
        case .portrait: (1080, 1440)
        case .square: (1080, 1080)
        case .story: (1080, 1920)
        }
    }
}

public enum MerchTurntablePreset: String, Codable, CaseIterable, Identifiable, Sendable {
    case turntable
    case shimmer
    case flip
    case orbit

    public var id: String { rawValue }

    public var labelZh: String {
        switch self {
        case .turntable: "360° 转盘"
        case .shimmer: "光影微摆"
        case .flip: "正反翻面"
        case .orbit: "立体环绕"
        }
    }

    public var shortLabelZh: String {
        switch self {
        case .turntable: "转盘"
        case .shimmer: "微摆"
        case .flip: "翻面"
        case .orbit: "环绕"
        }
    }

    public var symbolName: String {
        switch self {
        case .turntable: "arrow.triangle.2.circlepath"
        case .shimmer: "sparkles"
        case .flip: "rectangle.portrait.rotate"
        case .orbit: "rotate.3d"
        }
    }
}

public enum MerchTurntableSpeed: String, Codable, CaseIterable, Identifiable, Sendable {
    case slow
    case medium
    case fast

    public var id: String { rawValue }

    public var labelZh: String {
        switch self {
        case .slow: "慢速 0.5×"
        case .medium: "标准 1×"
        case .fast: "快速 1.5×"
        }
    }

    public var shortLabelZh: String {
        switch self {
        case .slow: "慢速"
        case .medium: "标准"
        case .fast: "快速"
        }
    }

    public var durationSeconds: Double {
        switch self {
        case .slow: 12.0
        case .medium: 6.0
        case .fast: 4.0
        }
    }
}

public struct MerchTurntablePrefs: Codable, Equatable, Sendable {
    public var preset: MerchTurntablePreset
    public var speed: MerchTurntableSpeed
    public var videoShape: MerchVideoShape
}

public enum MerchCompareReference: String, Codable, CaseIterable, Identifiable, Sendable {
    case coin2019
    case coin1999
    case bank_card

    public var id: String { rawValue }
    public var labelZh: String {
        switch self {
        case .coin2019: "2019 版一元硬币"
        case .coin1999: "1999 版一元硬币"
        case .bank_card: "银行卡 (ID-1)"
        }
    }
}

public enum MerchCompareAngle: String, Codable, CaseIterable, Identifiable, Sendable {
    case front
    case tilted
    case side

    public var id: String { rawValue }
    public var labelZh: String {
        switch self {
        case .front: "正面"
        case .tilted: "斜视 60°"
        case .side: "侧面 90°"
        }
    }
}

public struct MerchPunchHole: Codable, Equatable, Sendable {
    public var offset_top_mm: Double
    public var diameter_mm: Double
}

public struct MerchStandeeSlot: Codable, Equatable, Sendable {
    public var width_mm: Double
    public var height_mm: Double
}

public struct MerchCutPolicy: Codable, Equatable, Sendable {
    public var default_mode: String
    public var allow_alpha: Bool
    public var margin_mm: Double?
}

public struct MerchTemplateSpec: Codable, Equatable, Identifiable, Sendable {
    public var schema: String
    public var id: String
    public var name_zh: String
    public var name_en: String
    public var note_zh: String?
    public var note_en: String?
    public var category: MerchCategory
    public var shape: String
    public var trim_width_mm: Double
    public var trim_height_mm: Double
    public var bleed_mm: Double
    public var safe_margin_mm: Double
    public var safe_margin_bottom_mm: Double?
    public var corner_radius_mm: Double
    public var spine_width_mm: Double?
    public var punch_hole_mm: MerchPunchHole?
    public var standee_slot_mm: MerchStandeeSlot?
    public var cut_policy: MerchCutPolicy?
    public var dpi: Double
    public var transparent_background: Bool
    public var recommended_soft_proof: String
    public var visible: Bool
    public var show_trim_mask: Bool
    public var mask_opacity: Double

    public var allowsAlphaDieCut: Bool {
        cut_policy?.allow_alpha ?? (category == .acrylic)
    }

    public var isDieCutSticker: Bool {
        category == .paper && allowsAlphaDieCut
    }
}

public struct MerchTemplateCatalogMeta: Codable, Equatable, Sendable {
    public var family_id: String
    public var family_name_zh: String
    public var family_name_en: String
    public var variant_label_zh: String
    public var variant_label_en: String
    public var tags: [String]
    public var sort_order: Int
    public var is_family_default: Bool?
    public var recommended_motion: String?
}

public struct MerchTemplatePreset: Codable, Equatable, Identifiable, Sendable {
    public var spec: MerchTemplateSpec
    public var recommended_width_px: Int
    public var recommended_height_px: Int
    public var catalog: MerchTemplateCatalogMeta?

    public var id: String { spec.id }
}

public struct MerchArtworkTransform: Codable, Equatable, Sendable {
    public var offsetX: Double
    public var offsetY: Double
    public var scale: Double
    public var rotation: Double
}

public struct MerchStyling: Codable, Equatable, Sendable {
    public var finish: MerchFinish
    public var foil: MerchFoil
    public var shadow: Bool
    public var ring: Bool
    public var yaw: Double
    public var gloss: Double
}

public struct MerchPosterSettings: Codable, Equatable, Sendable {
    public var scene: MerchPosterScene
    public var palette: MerchPalette
    public var shape: MerchPosterShape
    public var title: String
    public var author: String
}

public struct MerchMotionPrefs: Codable, Equatable, Sendable {
    public var action: MerchMotionAction
    public var cutout: Bool
    public var videoShape: MerchVideoShape
}

public struct MerchMotionPose: Codable, Equatable, Sendable {
    public var amount: Double
    public var velocity: Double
    public var angle: Double
    public var side: Double
    public var time: Double
}

public struct MerchResolutionReport: Codable, Equatable, Sendable {
    public var effectivePpi: Double
    public var targetDpi: Double
    public var recommendedDpi: Double
    public var requiredPixels: [Int]
    public var issues: [String]
}

public struct MerchBleedReport: Codable, Equatable, Sendable {
    public var mm: Double
    public var recommendedMm: Double
    public var fullBleed: Bool
    public var issues: [String]
}

public struct MerchSafeReport: Codable, Equatable, Sendable {
    public var mm: Double
    public var bottomMm: Double
    public var recommendedMm: Double
    public var recommendedBottomMm: Double
    public var checkedSilhouette: Bool
    public var issues: [String]
}

public struct MerchCutReport: Codable, Equatable, Sendable {
    public var kind: String
    public var tabWidthMm: Double?
    public var issues: [String]
}

public struct MerchPreflightReport: Codable, Equatable, Sendable {
    public var resolution: MerchResolutionReport
    public var bleed: MerchBleedReport
    public var safe: MerchSafeReport
    public var cut: MerchCutReport

    public var totalIssueCount: Int {
        resolution.issues.count + bleed.issues.count + safe.issues.count + cut.issues.count
    }
}

public struct MerchStateSnapshot: Codable, Equatable, Sendable {
    public var stateRevision: UInt64
    public var spec: MerchTemplateSpec
    public var pixelSize: [Int]
    public var transform: MerchArtworkTransform
    public var hiddenGuides: [String]
    public var dieCutEnabled: Bool
    public var bleedFill: String?
    public var canUndo: Bool
    public var canRedo: Bool
    public var hasArtwork: Bool
    public var artworkName: String
    public var artworkSize: [Int]
    public var artworkHasTransparency: Bool
    public var hasFoilMask: Bool
    public var hasTextOverlay: Bool
    public var thicknessMm: Double
    public var exampleThickness: Bool?
    public var viewMode: MerchViewMode
    public var theme: MerchTheme
    public var styling: MerchStyling
    public var poster: MerchPosterSettings
    public var motion: MerchMotionPrefs
    public var motionPlaying: Bool
    public var motionPose: MerchMotionPose
    public var turntable: MerchTurntablePrefs
    public var turntablePlaying: Bool
    public var turntablePhase: Double
    public var compareRef: MerchCompareReference
    public var compareAngle: MerchCompareAngle
    public var compareTiltDeg: Float?
    public var softProof: Bool
    public var cameraYaw: Float
    public var cameraPitch: Float
    public var zoom: Float
    public var preflight: MerchPreflightReport?
}
