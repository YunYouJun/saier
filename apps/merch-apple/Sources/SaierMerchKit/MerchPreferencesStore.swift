import Foundation
import Observation

public extension Notification.Name {
    /// Posted whenever AI credentials or model settings in Keychain are saved or removed.
    static let merchAIConfigDidChange = Notification.Name("fun.yunle.saier.merch.aiConfigDidChange")
}

/// Default framing mode applied when importing a new user artwork image.
public enum MerchImportFitMode: String, CaseIterable, Identifiable, Sendable {
    case cover
    case contain

    public var id: String { rawValue }

    public var labelZh: String {
        switch self {
        case .cover: "铺满画布（推荐）"
        case .contain: "完整适应"
        }
    }
}

/// Default automatic bleed-fill behavior applied when importing a new user artwork image.
public enum MerchDefaultBleedFill: String, CaseIterable, Identifiable, Sendable {
    case none
    case mirror
    case edge

    public var id: String { rawValue }

    public var labelZh: String {
        switch self {
        case .none: "关闭（按原图）"
        case .mirror: "镜像补出血"
        case .edge: "边缘延展"
        }
    }
}

/// Tab identifiers for the native macOS Settings window (and section anchors on iOS).
public enum MerchSettingsTab: String, Hashable, CaseIterable, Identifiable, Sendable {
    case general
    case export
    case ai

    public var id: String { rawValue }

    public var titleZh: String {
        switch self {
        case .general: "通用"
        case .export: "送印与导出"
        case .ai: "AI 助手"
        }
    }

    public var systemImage: String {
        switch self {
        case .general: "gearshape"
        case .export: "printer"
        case .ai: "sparkles"
        }
    }
}

/// Global cross-document user preferences persisted in `UserDefaults`.
@MainActor
@Observable
public final class MerchPreferencesStore {
    private enum Keys {
        /// Kept identical to the pre-`MerchPreferencesStore` key so existing installs keep their choice.
        static let appearanceMode = "fun.yunle.saier.merch.appearanceMode"
        static let settingsTab = "fun.yunle.saier.merch.settingsTab"
        static let soundFeedbackEnabled = "fun.yunle.saier.merch.soundFeedbackEnabled"
        static let hapticsFeedbackEnabled = "fun.yunle.saier.merch.hapticsFeedbackEnabled"
        static let showGestureGuides = "fun.yunle.saier.merch.showGestureGuides"
        static let learnedGuideKeys = "fun.yunle.saier.merch.learnedGuideKeys"
        static let preflightGateOnPrintExport = "fun.yunle.saier.merch.preflightGateOnPrintExport"
        static let defaultImportFitMode = "fun.yunle.saier.merch.defaultImportFitMode"
        static let defaultBleedFillMode = "fun.yunle.saier.merch.defaultBleedFillMode"
        static let includeAudioInVideoExport = "fun.yunle.saier.merch.includeAudioInVideoExport"

        /// Keys cleared by `resetAllToDefaults()` (the last-opened settings tab is UI state, not a preference).
        static let resettable: [String] = [
            appearanceMode,
            soundFeedbackEnabled,
            hapticsFeedbackEnabled,
            showGestureGuides,
            learnedGuideKeys,
            preflightGateOnPrintExport,
            defaultImportFitMode,
            defaultBleedFillMode,
            includeAudioInVideoExport,
        ]
    }

    @ObservationIgnored private let defaults: UserDefaults

    /// App-wide appearance: follow system, or pin to light (雾白) / dark (夜间).
    /// Prefer `MerchEngineBridge.setAppearanceMode(_:)`, which also re-themes the engine + NSApp.
    public var appearanceMode: MerchAppearanceMode {
        didSet { defaults.set(appearanceMode.rawValue, forKey: Keys.appearanceMode) }
    }

    /// Last selected Settings tab; also used to deep-link (e.g. AI assistant → `.ai`).
    public var settingsTab: MerchSettingsTab {
        didSet { defaults.set(settingsTab.rawValue, forKey: Keys.settingsTab) }
    }

    public var soundFeedbackEnabled: Bool {
        didSet { defaults.set(soundFeedbackEnabled, forKey: Keys.soundFeedbackEnabled) }
    }

    public var hapticsFeedbackEnabled: Bool {
        didSet { defaults.set(hapticsFeedbackEnabled, forKey: Keys.hapticsFeedbackEnabled) }
    }

    public var showGestureGuides: Bool {
        didSet { defaults.set(showGestureGuides, forKey: Keys.showGestureGuides) }
    }

    public var learnedGuideKeys: Set<String> {
        didSet { defaults.set(Array(learnedGuideKeys).sorted(), forKey: Keys.learnedGuideKeys) }
    }

    public var preflightGateOnPrintExport: Bool {
        didSet { defaults.set(preflightGateOnPrintExport, forKey: Keys.preflightGateOnPrintExport) }
    }

    public var defaultImportFitMode: MerchImportFitMode {
        didSet { defaults.set(defaultImportFitMode.rawValue, forKey: Keys.defaultImportFitMode) }
    }

    public var defaultBleedFillMode: MerchDefaultBleedFill {
        didSet { defaults.set(defaultBleedFillMode.rawValue, forKey: Keys.defaultBleedFillMode) }
    }

    public var includeAudioInVideoExport: Bool {
        didSet { defaults.set(includeAudioInVideoExport, forKey: Keys.includeAudioInVideoExport) }
    }

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.appearanceMode = defaults.string(forKey: Keys.appearanceMode)
            .flatMap(MerchAppearanceMode.init(rawValue:)) ?? .system
        self.settingsTab = defaults.string(forKey: Keys.settingsTab)
            .flatMap(MerchSettingsTab.init(rawValue:)) ?? .general
        self.soundFeedbackEnabled = defaults.object(forKey: Keys.soundFeedbackEnabled) as? Bool ?? false
        self.hapticsFeedbackEnabled = defaults.object(forKey: Keys.hapticsFeedbackEnabled) as? Bool ?? false
        self.showGestureGuides = defaults.object(forKey: Keys.showGestureGuides) as? Bool ?? true
        if let savedKeys = defaults.array(forKey: Keys.learnedGuideKeys) as? [String] {
            self.learnedGuideKeys = Set(savedKeys)
        } else {
            self.learnedGuideKeys = []
        }
        self.preflightGateOnPrintExport = defaults.object(forKey: Keys.preflightGateOnPrintExport) as? Bool ?? true
        if let rawFit = defaults.string(forKey: Keys.defaultImportFitMode),
           let fit = MerchImportFitMode(rawValue: rawFit) {
            self.defaultImportFitMode = fit
        } else {
            self.defaultImportFitMode = .cover
        }
        if let rawBleed = defaults.string(forKey: Keys.defaultBleedFillMode),
           let bleed = MerchDefaultBleedFill(rawValue: rawBleed) {
            self.defaultBleedFillMode = bleed
        } else {
            self.defaultBleedFillMode = .none
        }
        self.includeAudioInVideoExport = defaults.object(forKey: Keys.includeAudioInVideoExport) as? Bool ?? true
    }

    public func markGuideLearned(_ key: String) {
        guard !learnedGuideKeys.contains(key) else { return }
        learnedGuideKeys.insert(key)
    }

    public func resetGuides() {
        learnedGuideKeys = []
        showGestureGuides = true
    }

    /// Restores every preference to its factory default (engine side effects are applied by
    /// `MerchEngineBridge.resetPreferencesToDefaults()`).
    public func resetAllToDefaults() {
        appearanceMode = .system
        soundFeedbackEnabled = false
        hapticsFeedbackEnabled = false
        showGestureGuides = true
        learnedGuideKeys = []
        preflightGateOnPrintExport = true
        defaultImportFitMode = .cover
        defaultBleedFillMode = .none
        includeAudioInVideoExport = true
        for key in Keys.resettable {
            defaults.removeObject(forKey: key)
        }
    }
}
