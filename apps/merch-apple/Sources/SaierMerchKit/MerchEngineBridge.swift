import CoreGraphics
import CoreText
import CSaierMerchFFI
import Foundation
import ImageIO
import Observation

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Main-actor bridge owning a single `SaierMerchHandle*` backed by `saier-merch-core` & `saier-merch-render`.
@MainActor
@Observable
public final class MerchEngineBridge {
    private nonisolated let handleBits: UInt
    private var handle: OpaquePointer? { OpaquePointer(bitPattern: handleBits) }
    private let encoder = JSONEncoder()
    private let decoder = JSONDecoder()

    private struct DecodedSample {
        let name: String
        let width: UInt32
        let height: UInt32
        let rgba: [UInt8]
    }

    private enum SampleKind {
        case avatar
        case chibi
        case portrait
    }

    private var demoSamples: [SampleKind: DecodedSample] = [:]
    public private(set) var isDemoMode: Bool = false

    public private(set) var templates: [MerchTemplatePreset] = []
    public private(set) var state: MerchStateSnapshot
    public var lastError: String?
    public let haptics = HapticsEngine()
    public let sound = SoundEngine()

    public var feedbackEnabled: Bool {
        get { sound.isEnabled }
        set {
            sound.isEnabled = newValue
            haptics.isEnabled = newValue
        }
    }

    public var needsRedraw: (() -> Void)?
    public var onOpenAIAssistant: (() -> Void)?
    public var onToggleInspector: (() -> Void)?
    public var onToggleSidebar: (() -> Void)?
    public var onOpenPreflight: (() -> Void)?

    public func openAIAssistant() {
        onOpenAIAssistant?()
    }

    public func toggleInspector() {
        onToggleInspector?()
    }

    public func toggleSidebar() {
        onToggleSidebar?()
    }

    public func openPreflight() {
        onOpenPreflight?()
    }

    public func rawStateJSON() -> String? {
        guard let handle, let ptr = merch_copy_state_json(handle) else { return nil }
        defer { merch_free_string(ptr) }
        return String(cString: ptr)
    }

    public init() {
        let raw = merch_engine_create()
        self.handleBits = raw.map { UInt(bitPattern: $0) } ?? 0
        self.haptics.isEnabled = false

        if let tplPtr = merch_copy_templates_json() {
            defer { merch_free_string(tplPtr) }
            if let data = String(cString: tplPtr).data(using: .utf8),
               let parsed = try? decoder.decode([MerchTemplatePreset].self, from: data) {
                self.templates = parsed
            }
        }

        self.state = MerchEngineBridge.readState(handle: OpaquePointer(bitPattern: handleBits), decoder: decoder)
            ?? MerchEngineBridge.fallbackState()

        loadBundledDemoSamples()
        if !demoSamples.isEmpty {
            isDemoMode = true
            applyDemoArtwork(for: state.spec)
            var p = state.poster
            p.title = "小云的晴天"
            p.author = ""
            setPoster(p)
        } else {
            uploadFallbackGradientArtwork()
        }
    }

    deinit {
        if let raw = OpaquePointer(bitPattern: handleBits) {
            merch_detach_surface(raw)
            merch_engine_destroy(raw)
        }
    }

    private static func readState(handle: OpaquePointer?, decoder: JSONDecoder) -> MerchStateSnapshot? {
        guard let handle, let ptr = merch_copy_state_json(handle) else { return nil }
        defer { merch_free_string(ptr) }
        guard let data = String(cString: ptr).data(using: .utf8) else { return nil }
        return try? decoder.decode(MerchStateSnapshot.self, from: data)
    }

    private static func fallbackState() -> MerchStateSnapshot {
        MerchStateSnapshot(
            stateRevision: 0,
            spec: MerchTemplateSpec(
                schema: "saier.print-template.v1",
                id: "badge_58_circle",
                name_zh: "58mm 圆形吧唧",
                name_en: "58mm Round Badge",
                category: .badge,
                shape: "circle",
                trim_width_mm: 58,
                trim_height_mm: 58,
                bleed_mm: 6,
                safe_margin_mm: 5,
                corner_radius_mm: 0,
                dpi: 350,
                transparent_background: false,
                recommended_soft_proof: "japan_color_2001_coated",
                visible: true,
                show_trim_mask: true,
                mask_opacity: 0.42
            ),
            pixelSize: [965, 965],
            transform: MerchArtworkTransform(offsetX: 0, offsetY: 0, scale: 1, rotation: 0),
            hiddenGuides: [],
            dieCutEnabled: true,
            canUndo: false,
            canRedo: false,
            hasArtwork: false,
            artworkName: "",
            artworkSize: [0, 0],
            artworkHasTransparency: false,
            hasFoilMask: false,
            hasTextOverlay: false,
            thicknessMm: 3,
            exampleThickness: true,
            viewMode: .flat,
            theme: .light,
            styling: MerchStyling(finish: .gloss, foil: .none, shadow: true, ring: true, yaw: -12, gloss: 68),
            poster: MerchPosterSettings(scene: .card, palette: .sakura, shape: .portrait, title: "", author: ""),
            motion: MerchMotionPrefs(action: .peel, cutout: true, videoShape: .portrait),
            motionPlaying: false,
            motionPose: MerchMotionPose(amount: 0, velocity: 0, angle: 0.72, side: 1, time: 0),
            compareRef: .coin2019,
            compareAngle: .tilted,
            compareTiltDeg: 60,
            softProof: false,
            cameraYaw: -0.45,
            cameraPitch: 0.18,
            zoom: 1,
            preflight: nil
        )
    }

    // MARK: - Demo Art (matching apps/merch/src/workshop.ts)

    private static func findResourceURL(name: String, ext: String) -> URL? {
        #if SWIFT_PACKAGE
        if let url = Bundle.module.url(forResource: name, withExtension: ext, subdirectory: "DemoArt") {
            return url
        }
        if let url = Bundle.module.url(forResource: name, withExtension: ext) {
            return url
        }
        #endif
        if let url = Bundle.main.url(forResource: name, withExtension: ext, subdirectory: "DemoArt") {
            return url
        }
        return Bundle.main.url(forResource: name, withExtension: ext)
    }

    private func loadBundledDemoSamples() {
        let specs: [(SampleKind, String, String, String)] = [
            (.avatar, "yun-good-with-bg", "jpg", "云游君头像.jpg"),
            (.chibi, "yun-good-alpha-compressed", "png", "小云点赞.png"),
            (.portrait, "yun-alpha-compressed", "webp", "小云立绘.webp"),
        ]
        for (kind, base, ext, displayName) in specs {
            guard let url = Self.findResourceURL(name: base, ext: ext),
                  let data = try? Data(contentsOf: url),
                  let decoded = decodeImageDataToStraightRGBA(data)
            else { continue }
            demoSamples[kind] = DecodedSample(
                name: displayName,
                width: decoded.width,
                height: decoded.height,
                rgba: decoded.bytes
            )
        }
    }

    private func sampleKind(for spec: MerchTemplateSpec) -> SampleKind {
        if spec.standee_slot_mm != nil || spec.spine_width_mm != nil || spec.id == "paper_laser_ticket" {
            return .portrait
        }
        return spec.category == .acrylic ? .chibi : .avatar
    }

    private func demoInitialTransform(for spec: MerchTemplateSpec, kind: SampleKind) -> MerchArtworkTransform {
        if kind == .avatar && spec.category == .badge && spec.shape != "circle" {
            return MerchArtworkTransform(offsetX: 0, offsetY: spec.shape == "heart" ? -0.11 : -0.16, scale: 1, rotation: 0)
        }
        if kind == .portrait && spec.id == "paper_laser_ticket" {
            return MerchArtworkTransform(offsetX: -0.01, offsetY: 0, scale: 0.78, rotation: 0)
        }
        if kind == .portrait && spec.spine_width_mm != nil {
            return MerchArtworkTransform(offsetX: 0.25, offsetY: 0, scale: 0.9, rotation: 0)
        }
        if kind == .portrait && spec.standee_slot_mm != nil {
            return MerchArtworkTransform(offsetX: 0, offsetY: -0.015, scale: 0.9, rotation: 0)
        }
        if spec.category == .acrylic {
            return MerchArtworkTransform(offsetX: 0, offsetY: spec.standee_slot_mm != nil ? 0.12 : 0, scale: 0.82, rotation: 0)
        }
        return MerchArtworkTransform(offsetX: 0, offsetY: 0, scale: 1, rotation: 0)
    }

    private func applyDemoArtwork(for spec: MerchTemplateSpec) {
        let preferred = sampleKind(for: spec)
        let sample = demoSamples[preferred]
            ?? demoSamples[.avatar]
            ?? demoSamples[.chibi]
            ?? demoSamples[.portrait]
        guard let sample else { return }
        _ = setArtworkRGBAInternal(sample.rgba, width: sample.width, height: sample.height, name: sample.name, markUserImport: false)
        let t = demoInitialTransform(for: spec, kind: preferred)
        dispatch([
            "cmd": "set_transform",
            "transform": [
                "offsetX": t.offsetX,
                "offsetY": t.offsetY,
                "scale": t.scale,
                "rotation": t.rotation,
            ],
            "live": false,
        ])
    }

    private func uploadFallbackGradientArtwork() {
        let w = 256
        let h = 256
        var rgba = [UInt8](repeating: 0, count: w * h * 4)
        for y in 0..<h {
            for x in 0..<w {
                let fx = Double(x) / Double(w - 1)
                let fy = Double(y) / Double(h - 1)
                var r = 0.56 * (1 - fy) + 0.96 * fy
                var g = 0.78 * (1 - fy) + 0.78 * fy
                var b = 0.96 * (1 - fy) + 0.86 * fy
                let dx = fx - 0.5
                let dy = fy - 0.48
                if sqrt(dx * dx + dy * dy) < 0.24 {
                    r = r * 0.35 + 0.65
                    g = g * 0.35 + 0.98 * 0.65
                    b = b * 0.35 + 0.99 * 0.65
                }
                let off = (y * w + x) * 4
                rgba[off] = UInt8((min(1, max(0, r)) * 255).rounded())
                rgba[off + 1] = UInt8((min(1, max(0, g)) * 255).rounded())
                rgba[off + 2] = UInt8((min(1, max(0, b)) * 255).rounded())
                rgba[off + 3] = 255
            }
        }
        _ = setArtworkRGBAInternal(rgba, width: UInt32(w), height: UInt32(h), name: "saier-demo.png", markUserImport: false)
    }

    // MARK: - Surface Attachment

    public func attachMetalLayer(_ layerPtr: UnsafeMutableRawPointer, pixelWidth: UInt32, pixelHeight: UInt32) -> Bool {
        guard let handle else { return false }
        let ok = merch_attach_metal_layer(handle, layerPtr, pixelWidth, pixelHeight)
        if ok {
            uploadPosterTextOverlay()
            _ = renderFrame()
        }
        return ok
    }

    public func detachSurface() {
        guard let handle else { return }
        merch_detach_surface(handle)
    }

    public func resizeViewport(pixelWidth: UInt32, pixelHeight: UInt32) {
        guard let handle else { return }
        merch_resize_viewport(handle, pixelWidth, pixelHeight)
    }

    @discardableResult
    public func renderFrame() -> Bool {
        guard let handle else { return false }
        return merch_render_frame(handle)
    }

    public var presentedFrames: UInt64 {
        guard let handle else { return 0 }
        return merch_get_presented_frames(handle)
    }

    // MARK: - Commands

    @discardableResult
    public func dispatch(_ payload: [String: Any]) -> Bool {
        guard let handle,
              let jsonData = try? JSONSerialization.data(withJSONObject: payload),
              let jsonStr = String(data: jsonData, encoding: .utf8)
        else {
            lastError = "无法序列化引擎指令。"
            return false
        }

        let resPtr = jsonStr.withCString { merch_dispatch_command_json(handle, $0) }
        guard let resPtr else {
            lastError = "引擎指令执行失败。"
            return false
        }
        defer { merch_free_string(resPtr) }

        let resStr = String(cString: resPtr)
        guard let resData = resStr.data(using: .utf8) else { return false }
        if let decoded = try? decoder.decode(MerchStateSnapshot.self, from: resData) {
            self.state = decoded
            self.lastError = nil
            needsRedraw?()
            return true
        }
        if let errObj = try? JSONSerialization.jsonObject(with: resData) as? [String: Any],
           let errMsg = errObj["error"] as? String {
            self.lastError = errMsg
        }
        return false
    }

    public func selectTemplate(id: String) {
        guard dispatch(["cmd": "select_template", "id": id]) else { return }
        if isDemoMode {
            applyDemoArtwork(for: state.spec)
        }
    }

    public func updateSpec(_ patch: [String: Any]) {
        dispatch(["cmd": "update_spec", "patch": patch])
    }

    public func resetSpec() {
        dispatch(["cmd": "reset_spec"])
    }

    public func setTransform(_ transform: MerchArtworkTransform, live: Bool = false) {
        dispatch([
            "cmd": "set_transform",
            "transform": [
                "offsetX": transform.offsetX,
                "offsetY": transform.offsetY,
                "scale": transform.scale,
                "rotation": transform.rotation,
            ],
            "live": live,
        ])
    }

    public func fitArtwork(mode: String) {
        if mode == "reset" && isDemoMode {
            applyDemoArtwork(for: state.spec)
            return
        }
        dispatch(["cmd": "fit_artwork", "mode": mode])
    }

    public func toggleGuide(_ role: String) {
        dispatch(["cmd": "toggle_guide", "role": role])
    }

    public func setDieCut(enabled: Bool) {
        dispatch(["cmd": "set_die_cut", "enabled": enabled])
    }

    public func undo() {
        dispatch(["cmd": "undo"])
    }

    public func redo() {
        dispatch(["cmd": "redo"])
    }

    public func setViewMode(_ mode: MerchViewMode) {
        dispatch(["cmd": "set_view_mode", "mode": mode.rawValue])
        if mode == .booth {
            uploadPosterTextOverlay()
        }
    }

    public func setTheme(_ theme: MerchTheme) {
        dispatch(["cmd": "set_theme", "theme": theme.rawValue])
    }

    public func setThickness(mm: Double) {
        dispatch(["cmd": "set_thickness", "mm": mm])
    }

    public func resetThickness() {
        dispatch(["cmd": "reset_thickness"])
    }

    public func setSoftProof(enabled: Bool) {
        dispatch(["cmd": "set_soft_proof", "enabled": enabled])
    }

    public func setStyling(_ styling: MerchStyling) {
        if let data = try? encoder.encode(styling),
           let obj = try? JSONSerialization.jsonObject(with: data) {
            dispatch(["cmd": "set_styling", "styling": obj])
        }
    }

    public func resetStyling() {
        dispatch(["cmd": "reset_styling"])
    }

    public func setPoster(_ poster: MerchPosterSettings) {
        if let data = try? encoder.encode(poster),
           let obj = try? JSONSerialization.jsonObject(with: data) {
            dispatch(["cmd": "set_poster", "poster": obj])
            uploadPosterTextOverlay()
        }
    }

    public func setMotion(_ motion: MerchMotionPrefs) {
        if let data = try? encoder.encode(motion),
           let obj = try? JSONSerialization.jsonObject(with: data) {
            dispatch(["cmd": "set_motion", "motion": obj])
        }
    }

    public func setMotionPlaying(_ playing: Bool) {
        dispatch(["cmd": "set_motion_playing", "playing": playing])
    }

    public func resetMotion() {
        dispatch(["cmd": "reset_motion"])
    }

    public func setCompare(reference: MerchCompareReference, angle: MerchCompareAngle) {
        dispatch(["cmd": "set_compare", "reference": reference.rawValue, "angle": angle.rawValue])
    }

    public func setCompareTilt(degrees: Double) {
        dispatch(["cmd": "set_compare_tilt", "degrees": max(0, min(90, degrees))])
    }

    // MARK: - Hot-path Gestures & Nudge

    public func panArtwork(dxFrac: Double, dyFrac: Double) {
        guard let handle else { return }
        merch_pan_artwork(handle, dxFrac, dyFrac)
        needsRedraw?()
    }

    public func nudgeArtworkPixels(dxPx: Double, dyPx: Double) {
        let w = max(1.0, Double(state.pixelSize.first ?? 1000))
        let h = max(1.0, Double(state.pixelSize.last ?? 1000))
        panArtwork(dxFrac: dxPx / w, dyFrac: dyPx / h)
        commitGesture()
    }

    public func zoomArtwork(factor: Double) {
        guard let handle else { return }
        merch_zoom_artwork(handle, factor)
        needsRedraw?()
    }

    public func rotateArtwork(deltaDeg: Double) {
        guard let handle else { return }
        merch_rotate_artwork(handle, deltaDeg)
        needsRedraw?()
    }

    public func commitGesture() {
        guard let handle else { return }
        merch_commit_gesture(handle)
        if let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.state = updated
        }
        needsRedraw?()
    }

    public func setCamera(yawRad: Float, pitchRad: Float, zoom: Float) {
        guard let handle else { return }
        merch_set_camera(handle, yawRad, pitchRad, zoom)
        needsRedraw?()
    }

    public func scrubMotion(amount: Double, angle: Double = 0.72, side: Double = 1.0) {
        guard let handle else { return }
        let ev = merch_motion_scrub(handle, amount, angle, side)
        handleMotionEvents(ev)
        needsRedraw?()
    }

    public func tickMotion(dtSecs: Double) {
        guard let handle else { return }
        let ev = merch_motion_tick(handle, dtSecs)
        handleMotionEvents(ev)
        needsRedraw?()
    }

    private func handleMotionEvents(_ ev: SaierMerchFrameEvents) {
        if ev.audio_cue > 0 {
            sound.playCue(ev.audio_cue, amount: ev.pose_amount)
        }
        if ev.star_impact_triggered {
            haptics.playStarImpact()
        } else if state.motion.action != .swing && ev.peel_delta > 0.008 {
            haptics.playProgressTick(delta: ev.peel_delta, action: state.motion.action)
        }
    }

    // MARK: - Image, Foil Mask & CoreText Overlay Uploads

    private func setArtworkRGBAInternal(
        _ bytes: [UInt8],
        width: UInt32,
        height: UInt32,
        name: String,
        markUserImport: Bool
    ) -> Bool {
        guard let handle else { return false }
        let ok = bytes.withUnsafeBufferPointer { buf in
            name.withCString { cName in
                merch_set_artwork_rgba(handle, buf.baseAddress, width, height, cName)
            }
        }
        if ok, let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.state = updated
            self.lastError = nil
            if markUserImport {
                self.isDemoMode = false
                var p = updated.poster
                p.title = ""
                p.author = ""
                setPoster(p)
            }
            needsRedraw?()
        }
        return ok
    }

    public func setArtworkRGBA(_ bytes: [UInt8], width: UInt32, height: UInt32, name: String) -> Bool {
        setArtworkRGBAInternal(bytes, width: width, height: height, name: name, markUserImport: true)
    }

    public func importImageData(_ data: Data, name: String) -> Bool {
        guard let rgba = decodeImageDataToStraightRGBA(data) else {
            lastError = "无法解码所选图片。"
            return false
        }
        return setArtworkRGBA(rgba.bytes, width: rgba.width, height: rgba.height, name: name)
    }

    public func importFoilMaskData(_ data: Data) -> Bool {
        guard let handle, let rgba = decodeImageDataToStraightRGBA(data) else {
            lastError = "无法解码局部烫印图层。"
            return false
        }
        let ok = rgba.bytes.withUnsafeBufferPointer { buf in
            merch_set_foil_mask_rgba(handle, buf.baseAddress, rgba.width, rgba.height)
        }
        if ok, let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.state = updated
            self.lastError = nil
            needsRedraw?()
        }
        return ok
    }

    public func clearFoilMask() {
        guard let handle else { return }
        merch_clear_foil_mask(handle)
        if let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.state = updated
            needsRedraw?()
        }
    }

    public func importFileURL(_ url: URL) -> Bool {
        let accessed = url.startAccessingSecurityScopedResource()
        defer { if accessed { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url) else {
            lastError = "无法读取文件：\(url.lastPathComponent)"
            return false
        }
        if url.pathExtension.lowercased() == "saiermerch" {
            return loadProjectData(data)
        }
        return importImageData(data, name: url.lastPathComponent)
    }

    private func decodeImageDataToStraightRGBA(_ data: Data) -> (bytes: [UInt8], width: UInt32, height: UInt32)? {
        guard let src = CGImageSourceCreateWithData(data as CFData, nil),
              let cgImage = CGImageSourceCreateImageAtIndex(src, 0, nil)
        else { return nil }
        return decodeCGImageToStraightRGBA(cgImage)
    }

    private func decodeCGImageToStraightRGBA(_ cgImage: CGImage) -> (bytes: [UInt8], width: UInt32, height: UInt32)? {
        let w = cgImage.width
        let h = cgImage.height
        guard w > 0, h > 0 else { return nil }
        var rgba = [UInt8](repeating: 0, count: w * h * 4)
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        guard let ctx = CGContext(
            data: &rgba,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: w * 4,
            space: colorSpace,
            bitmapInfo: bitmapInfo
        ) else { return nil }
        ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: w, height: h))
        for i in stride(from: 0, to: rgba.count, by: 4) {
            let a = Int(rgba[i + 3])
            if a > 0 && a < 255 {
                rgba[i] = UInt8(min(255, (Int(rgba[i]) * 255 + a / 2) / a))
                rgba[i + 1] = UInt8(min(255, (Int(rgba[i + 1]) * 255 + a / 2) / a))
                rgba[i + 2] = UInt8(min(255, (Int(rgba[i + 2]) * 255 + a / 2) / a))
            }
        }
        return (rgba, UInt32(w), UInt32(h))
    }

    /// Rasterize booth poster title & signature with native CoreText (full CJK & system font support).
    public func uploadPosterTextOverlay() {
        guard let handle else { return }
        let title = state.poster.title.trimmingCharacters(in: .whitespacesAndNewlines)
        let author = state.poster.author.trimmingCharacters(in: .whitespacesAndNewlines)
        if title.isEmpty && author.isEmpty {
            merch_clear_text_overlay(handle)
            if let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
                self.state = updated
            }
            return
        }

        let w = 960
        let h = 240
        var rgba = [UInt8](repeating: 0, count: w * h * 4)
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        guard let ctx = CGContext(
            data: &rgba,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: w * 4,
            space: colorSpace,
            bitmapInfo: bitmapInfo
        ) else { return }

        ctx.clear(CGRect(x: 0, y: 0, width: w, height: h))
        ctx.textMatrix = .identity

        let drawCentered: (String, CGFloat, CGFloat, CGFloat) -> Void = { text, fontSize, yPos, alpha in
            guard !text.isEmpty else { return }
            let font = CTFontCreateWithName("PingFangSC-Semibold" as CFString, fontSize, nil)
            let color = CGColor(colorSpace: colorSpace, components: [0.16, 0.18, 0.22, alpha])!
            let attrs: [NSAttributedString.Key: Any] = [
                NSAttributedString.Key(kCTFontAttributeName as String): font,
                NSAttributedString.Key(kCTForegroundColorAttributeName as String): color,
            ]
            let attrStr = NSAttributedString(string: text, attributes: attrs)
            let line = CTLineCreateWithAttributedString(attrStr)
            let bounds = CTLineGetBoundsWithOptions(line, .useOpticalBounds)
            let xPos = (CGFloat(w) - bounds.width) * 0.5
            ctx.textPosition = CGPoint(x: xPos, y: yPos)
            CTLineDraw(line, ctx)
        }

        drawCentered(title, 56, 122, 0.92)
        drawCentered(author, 30, 62, 0.68)

        _ = rgba.withUnsafeBufferPointer { buf in
            merch_set_text_overlay_rgba(handle, buf.baseAddress, UInt32(w), UInt32(h))
        }
        if let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.state = updated
        }
        needsRedraw?()
    }

    // MARK: - Exports, Audio Synthesis & Project Persistence

    public func exportSheetPNG(kind: String) -> Data? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        let ok = kind.withCString { merch_export_sheet_png(handle, $0, &ptr, &len) }
        guard ok, let ptr else {
            lastError = "PNG 导出失败。"
            return nil
        }
        defer { merch_free_bytes(ptr, len) }
        return Data(bytes: ptr, count: len)
    }

    public func exportStagePNG(mode: String, width: UInt32, height: UInt32) -> Data? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        let ok = mode.withCString { merch_export_stage_png(handle, $0, width, height, &ptr, &len) }
        guard ok, let ptr else {
            lastError = "舞台图片导出失败。"
            return nil
        }
        defer { merch_free_bytes(ptr, len) }
        return Data(bytes: ptr, count: len)
    }

    public func exportGuideSVG() -> String? {
        guard let handle, let ptr = merch_export_guide_svg(handle) else { return nil }
        defer { merch_free_string(ptr) }
        return String(cString: ptr)
    }

    public func synthesizeSoundtrackPCM() -> [Float] {
        guard let handle else { return [] }
        var ptr: UnsafeMutablePointer<Float>?
        var len: Int = 0
        guard merch_synthesize_soundtrack_pcm(handle, &ptr, &len), let ptr, len > 0 else { return [] }
        defer { merch_free_f32(ptr, len) }
        return Array(UnsafeBufferPointer(start: ptr, count: len))
    }

    public func saveProjectData() -> Data? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        let ok = merch_save_project_bytes(handle, &ptr, &len)
        guard ok, let ptr else {
            lastError = "工程保存失败。"
            return nil
        }
        defer { merch_free_bytes(ptr, len) }
        return Data(bytes: ptr, count: len)
    }

    public func loadProjectData(_ data: Data) -> Bool {
        guard let handle else { return false }
        let ok = data.withUnsafeBytes { raw in
            guard let base = raw.bindMemory(to: UInt8.self).baseAddress else { return false }
            return merch_load_project_bytes(handle, base, data.count)
        }
        if ok, let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.isDemoMode = false
            self.state = updated
            uploadPosterTextOverlay()
            needsRedraw?()
        } else {
            lastError = "工程文件损坏或格式不兼容。"
        }
        return ok
    }

    public func renderMotionFrameRGBA(timeSecs: Double, width: UInt32, height: UInt32) -> (Data, SaierMerchFrameEvents)? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        var ev = SaierMerchFrameEvents()
        let ok = merch_render_motion_frame_rgba(handle, timeSecs, width, height, &ptr, &len, &ev)
        guard ok, let ptr else { return nil }
        defer { merch_free_bytes(ptr, len) }
        return (Data(bytes: ptr, count: len), ev)
    }
}
