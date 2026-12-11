import Foundation

/// Centralized localization helper for the native macOS shell.
enum L10n {
    @inline(__always)
    static func pick(_ isZh: Bool, _ zh: String, _ en: String) -> String {
        isZh ? zh : en
    }

    static func scrubTooltip(isZh: Bool) -> String {
        pick(isZh, "左右拖拽微调，点击直接输入数值", "Drag horizontally to scrub, or click to type an exact value")
    }

    static func cancel(isZh: Bool) -> String {
        pick(isZh, "取消", "Cancel")
    }

    static func apply(isZh: Bool) -> String {
        pick(isZh, "应用", "Apply")
    }

    static func reset(isZh: Bool) -> String {
        pick(isZh, "重置", "Reset")
    }

    static func close(isZh: Bool) -> String {
        pick(isZh, "关闭", "Close")
    }

    static func save(isZh: Bool) -> String {
        pick(isZh, "保存", "Save")
    }

    static func saveAll(isZh: Bool) -> String {
        pick(isZh, "全部保存", "Save All")
    }

    static func dontSave(isZh: Bool) -> String {
        pick(isZh, "不保存", "Don't Save")
    }

    static func reviewChanges(isZh: Bool) -> String {
        pick(isZh, "检查更改…", "Review Changes…")
    }

    static func discardChanges(isZh: Bool) -> String {
        pick(isZh, "放弃更改", "Discard Changes")
    }

    static func appearanceLabel(isZh: Bool, mode: String) -> String {
        switch mode {
        case "system":
            return pick(isZh, "跟随系统", "System")
        case "light":
            return pick(isZh, "浅色外观", "Light")
        case "dark":
            return pick(isZh, "深色外观", "Dark")
        default:
            return pick(isZh, "跟随系统", "System")
        }
    }
}
