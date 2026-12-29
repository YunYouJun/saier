import Foundation

/// Grouped product family row containing one or more preset variants.
public struct MerchTemplateFamily: Identifiable, Equatable, Sendable {
    public var familyId: String
    public var category: MerchCategory
    public var familyNameZh: String
    public var familyNameEn: String
    public var defaultPreset: MerchTemplatePreset
    public var variants: [MerchTemplatePreset]
    public var sortOrder: Int

    public var id: String { familyId }
}

/// Search match paired with deterministic score and optional non-redundant matched tag explanation.
public struct MerchTemplateSearchMatch: Identifiable, Equatable, Sendable {
    public var preset: MerchTemplatePreset
    public var score: Int
    public var matchedTag: String?

    public var id: String { preset.id }
}

/// Contextual shortcut into interactive motion preview triggered by search terms like 摇摇乐 / 贴纸.
public struct MerchTemplateMotionHint: Equatable, Sendable {
    public var action: MerchMotionAction
    public var labelZh: String
    public var hintZh: String
}

/// Shared catalog normalization, family grouping, search ranking, and motion hint helpers
/// mirroring `packages/print/src/printCatalog.ts`.
public enum MerchTemplateCatalogHelper {
    public static func normalize(_ raw: String) -> String {
        let compat = raw.precomposedStringWithCompatibilityMapping.lowercased()
        let replaced = compat
            .replacingOccurrences(of: "×", with: "x")
            .replacingOccurrences(of: "*", with: "x")
            .replacingOccurrences(of: "✕", with: "x")
            .replacingOccurrences(of: "✖", with: "x")
        return replaced
            .split(whereSeparator: { $0.isWhitespace })
            .joined(separator: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public static func tokenize(_ raw: String) -> [String] {
        let norm = normalize(raw)
        if norm.isEmpty { return [] }
        // Compact dimensions like `5 x 6 cm` -> `5x6cm`, `50 x 60 mm` -> `50x60mm`.
        var compact = norm
        if let pairRegex = try? NSRegularExpression(pattern: #"(\d+(?:\.\d+)?)\s*x\s*(\d+(?:\.\d+)?)\s*(cm|mm)?"#) {
            let ns = NSRange(compact.startIndex..<compact.endIndex, in: compact)
            compact = pairRegex.stringByReplacingMatches(in: compact, range: ns, withTemplate: "$1x$2$3")
        }
        if let unitRegex = try? NSRegularExpression(pattern: #"(\d+(?:\.\d+)?)\s+(cm|mm|dpi|k|开)\b"#) {
            let ns = NSRange(compact.startIndex..<compact.endIndex, in: compact)
            compact = unitRegex.stringByReplacingMatches(in: compact, range: ns, withTemplate: "$1$2")
        }
        guard let splitRegex = try? NSRegularExpression(
            pattern: #"\d+(?:\.\d+)?x\d+(?:\.\d+)?(?:cm|mm)?|[ab][45](?!\d)|\d+(?:\.\d+)?(?:cm|mm|dpi|k|开)?|[\u4e00-\u9fff]+|[a-z]+"#
        ) else {
            return compact.split(separator: " ").map(String.init)
        }
        var out: [String] = []
        for part in compact.split(separator: " ").map(String.init) {
            let ns = NSRange(part.startIndex..<part.endIndex, in: part)
            let matches = splitRegex.matches(in: part, range: ns)
            if matches.isEmpty {
                out.append(part)
            } else {
                for m in matches {
                    if let r = Range(m.range, in: part) {
                        out.append(String(part[r]))
                    }
                }
            }
        }
        return out
    }

    private static let shortCjkSynonyms: [(String, String)] = [
        ("方", "方形"),
        ("圆", "圆形"),
        ("心", "心形"),
    ]

    private static func hasNumericBoundary(in haystack: String, needle: String) -> Bool {
        let chars = Array(haystack)
        let nChars = Array(needle)
        guard !nChars.isEmpty, nChars.count <= chars.count else { return false }
        let startsDigit = nChars[0].isASCII && nChars[0].isNumber
        let endsDigit = nChars[nChars.count - 1].isASCII && nChars[nChars.count - 1].isNumber
        var searchStart = haystack.startIndex
        while let range = haystack.range(of: needle, range: searchStart..<haystack.endIndex) {
            let prevOk: Bool = {
                guard startsDigit, range.lowerBound > haystack.startIndex else { return true }
                let prev = haystack[haystack.index(before: range.lowerBound)]
                return !(prev.isASCII && prev.isNumber)
            }()
            let nextOk: Bool = {
                guard endsDigit, range.upperBound < haystack.endIndex else { return true }
                let next = haystack[range.upperBound]
                return !(next.isASCII && next.isNumber)
            }()
            if prevOk && nextOk { return true }
            searchStart = haystack.index(after: range.lowerBound)
        }
        return false
    }

    private static func safeRoundedInt(_ value: Double) -> Int? {
        guard value.isFinite, value >= 0, value <= 1_000_000 else { return nil }
        return Int(value.rounded())
    }

    private static func expandDimensionToken(_ token: String) -> [String] {
        var candidates = [token]
        if let rx = try? NSRegularExpression(pattern: #"^(\d+(?:\.\d+)?)x(\d+(?:\.\d+)?)cm$"#),
           let m = rx.firstMatch(in: token, range: NSRange(token.startIndex..<token.endIndex, in: token)),
           let r1 = Range(m.range(at: 1), in: token),
           let r2 = Range(m.range(at: 2), in: token),
           let d1 = Double(token[r1]),
           let d2 = Double(token[r2]) {
            if let w = safeRoundedInt(d1 * 10), let h = safeRoundedInt(d2 * 10) {
                candidates.append("\(w)x\(h)")
                candidates.append("\(w)x\(h)mm")
            }
            return candidates
        }
        if let rx = try? NSRegularExpression(pattern: #"^(\d+(?:\.\d+)?)cm$"#),
           let m = rx.firstMatch(in: token, range: NSRange(token.startIndex..<token.endIndex, in: token)),
           let r1 = Range(m.range(at: 1), in: token),
           let d1 = Double(token[r1]) {
            if let mm = safeRoundedInt(d1 * 10) {
                candidates.append("\(mm)mm")
            }
            return candidates
        }
        if let rx = try? NSRegularExpression(pattern: #"^(\d+(?:\.\d+)?)mm$"#),
           let m = rx.firstMatch(in: token, range: NSRange(token.startIndex..<token.endIndex, in: token)),
           let r1 = Range(m.range(at: 1), in: token),
           let n = Double(token[r1]),
           n.isFinite, n >= 10, n <= 1_000_000, n.truncatingRemainder(dividingBy: 10) == 0,
           let cm = safeRoundedInt(n / 10) {
            candidates.append("\(cm)cm")
            return candidates
        }
        if let rx = try? NSRegularExpression(pattern: #"^(\d+(?:\.\d+)?)x(\d+(?:\.\d+)?)mm$"#),
           let m = rx.firstMatch(in: token, range: NSRange(token.startIndex..<token.endIndex, in: token)),
           let r1 = Range(m.range(at: 1), in: token),
           let r2 = Range(m.range(at: 2), in: token) {
            candidates.append("\(token[r1])x\(token[r2])")
        }
        return candidates
    }

    private static func matchesField(_ field: String, token: String) -> Bool {
        if field.isEmpty { return false }
        for v in expandDimensionToken(token) {
            if v.contains(where: { $0.isASCII && $0.isNumber }) {
                if hasNumericBoundary(in: field, needle: v) { return true }
            } else if field.contains(v) {
                return true
            }
        }
        for (shortForm, fullForm) in shortCjkSynonyms {
            if token == shortForm && field.contains(fullForm) { return true }
        }
        return false
    }

    public static func groupByFamily(
        _ presets: [MerchTemplatePreset],
        category: MerchCategory? = nil
    ) -> [MerchTemplateFamily] {
        var buckets: [String: [MerchTemplatePreset]] = [:]
        for preset in presets {
            if let category, preset.spec.category != category { continue }
            let fid = preset.catalog?.family_id ?? preset.id
            buckets[fid, default: []].append(preset)
        }
        var families: [MerchTemplateFamily] = []
        for (fid, list) in buckets {
            let variants = list.sorted { ($0.catalog?.sort_order ?? 999) < ($1.catalog?.sort_order ?? 999) }
            let def = variants.first(where: { $0.catalog?.is_family_default == true }) ?? variants[0]
            let minSort = variants.map { $0.catalog?.sort_order ?? 999 }.min() ?? 999
            families.append(
                MerchTemplateFamily(
                    familyId: fid,
                    category: def.spec.category,
                    familyNameZh: def.catalog?.family_name_zh ?? def.spec.name_zh,
                    familyNameEn: def.catalog?.family_name_en ?? def.spec.name_en,
                    defaultPreset: def,
                    variants: variants,
                    sortOrder: minSort
                )
            )
        }
        return families.sorted { $0.sortOrder < $1.sortOrder }
    }

    public static func search(
        _ presets: [MerchTemplatePreset],
        query: String,
        category: MerchCategory? = nil
    ) -> [MerchTemplateSearchMatch] {
        let normQuery = normalize(query)
        let tokens = tokenize(query)
        let scoped = category.map { cat in presets.filter { $0.spec.category == cat } } ?? presets
        if tokens.isEmpty {
            return scoped.enumerated().map { MerchTemplateSearchMatch(preset: $0.element, score: 1000 - $0.offset) }
        }

        var results: [MerchTemplateSearchMatch] = []
        for preset in scoped {
            let s = preset.spec
            let meta = preset.catalog
            let idNorm = normalize(s.id)
            let nameZh = normalize(s.name_zh)
            let nameEn = normalize(s.name_en)
            let familyZh = normalize(meta?.family_name_zh ?? "")
            let familyEn = normalize(meta?.family_name_en ?? "")
            let variantZh = normalize(meta?.variant_label_zh ?? "")
            let variantEn = normalize(meta?.variant_label_en ?? "")
            let noteZh = normalize(s.note_zh ?? "")
            let noteEn = normalize(s.note_en ?? "")
            let tw = Int(s.trim_width_mm.rounded())
            let th = Int(s.trim_height_mm.rounded())
            let dpi = Int(s.dpi.rounded())
            let dims = "\(tw)x\(th) \(tw)x\(th)mm \(dpi)dpi"
            let tags = meta?.tags ?? []
            let tagsNorm = tags.map { normalize($0) }

            var score = 0
            var matchedAll = true
            var matchedTag: String?

            if idNorm == normQuery {
                score += 1000
            } else if nameZh == normQuery || nameEn == normQuery {
                score += 800
            }

            for token in tokens {
                var tokenScore = 0
                if matchesField(nameZh, token: token) || matchesField(nameEn, token: token) {
                    tokenScore = 100
                } else if matchesField(variantZh, token: token) || matchesField(variantEn, token: token) {
                    tokenScore = 90
                } else if matchesField(dims, token: token) {
                    tokenScore = 85
                } else if matchesField(familyZh, token: token) || matchesField(familyEn, token: token) {
                    tokenScore = 75
                } else if let idx = tagsNorm.firstIndex(where: { matchesField($0, token: token) }) {
                    tokenScore = 60
                    let rawTag = tags[idx]
                    let normTag = normalize(rawTag)
                    if matchedTag == nil && !nameZh.contains(normTag) && !familyZh.contains(normTag) {
                        matchedTag = rawTag
                    }
                } else if matchesField(idNorm, token: token) {
                    tokenScore = 40
                } else if matchesField(noteZh, token: token) || matchesField(noteEn, token: token) {
                    tokenScore = 15
                }

                if tokenScore == 0 {
                    matchedAll = false
                    break
                }
                score += tokenScore
            }

            if matchedAll {
                results.append(MerchTemplateSearchMatch(preset: preset, score: score, matchedTag: matchedTag))
            }
        }

        return results.sorted {
            if $0.score != $1.score { return $0.score > $1.score }
            return ($0.preset.catalog?.sort_order ?? 999) < ($1.preset.catalog?.sort_order ?? 999)
        }
    }

    public static func motionHint(for query: String) -> MerchTemplateMotionHint? {
        let norm = normalize(query)
        if norm.isEmpty { return nil }
        if norm.contains("摇摇乐") || norm.contains("流沙") || norm.contains("shaker") {
            return MerchTemplateMotionHint(
                action: .shaker,
                labelZh: "进入互动试玩 · 水晶心形摇摇乐",
                hintZh: "当前为互动展示效果，可倾斜摇晃体验珠粒碰撞"
            )
        }
        if norm.contains("揭贴纸") || norm.contains("撕贴纸") || norm.contains("贴纸") || norm.contains("sticker") {
            return MerchTemplateMotionHint(
                action: .peel,
                labelZh: "直接体验「揭贴纸」互动试玩",
                hintZh: "选中上方模切贴纸模板后，可拖动体验揭起卷边效果"
            )
        }
        return nil
    }

    public static func motionAction(from raw: String?) -> MerchMotionAction? {
        guard let raw else { return nil }
        return MerchMotionAction(rawValue: raw)
    }

    /// True when the active spec differs from its built-in template defaults on key print fields.
    public static func isSpecCustomized(_ spec: MerchTemplateSpec, comparedTo preset: MerchTemplatePreset?) -> Bool {
        guard let b = preset?.spec else { return false }
        return abs(spec.trim_width_mm - b.trim_width_mm) > 0.01
            || abs(spec.trim_height_mm - b.trim_height_mm) > 0.01
            || abs(spec.bleed_mm - b.bleed_mm) > 0.01
            || abs(spec.safe_margin_mm - b.safe_margin_mm) > 0.01
            || abs((spec.safe_margin_bottom_mm ?? -1) - (b.safe_margin_bottom_mm ?? -1)) > 0.01
            || abs(spec.corner_radius_mm - b.corner_radius_mm) > 0.01
            || abs((spec.spine_width_mm ?? -1) - (b.spine_width_mm ?? -1)) > 0.01
            || abs(spec.dpi - b.dpi) > 0.1
            || spec.transparent_background != b.transparent_background
            || spec.punch_hole_mm != b.punch_hole_mm
            || spec.standee_slot_mm != b.standee_slot_mm
            || spec.cut_policy != b.cut_policy
    }
}
