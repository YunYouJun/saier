import AppKit
import CSaierStudioFFI
import Metal
import QuartzCore
import SwiftUI

struct MetalCanvasView: NSViewRepresentable {
    var model: StudioModel

    func makeNSView(context: Context) -> MetalCanvasNSView {
        let view = MetalCanvasNSView(model: model)
        model.onRequestRender = { [weak view] in
            view?.requestRender()
        }
        model.onBeforeShutdown = { [weak view] in
            view?.detach()
        }
        return view
    }

    func updateNSView(_ nsView: MetalCanvasNSView, context: Context) {
        nsView.updateModel(model)
    }

    static func dismantleNSView(_ nsView: MetalCanvasNSView, coordinator: ()) {
        nsView.detach()
    }
}

@MainActor
final class MetalCanvasNSView: NSView, @preconcurrency NSTextInputClient {
    private var model: StudioModel
    private var metalLayer: CAMetalLayer?
    private var displayLink: CADisplayLink?
    private var attached = false
    private var trackingArea: NSTrackingArea?
    private var occlusionObserver: NSObjectProtocol?
    private var lastMetrics: (pixelW: UInt32, pixelH: UInt32, logicalW: Float, logicalH: Float)?
    private var lastObservedTabKey: (UInt64, UInt64)?
    private var viewportSettleTimer: Timer?
    private var viewportSettleToken: UInt64 = 0
    private var lastPublishedImeRect: [Float]?
    private var isPointerInsideCanvas = false
    private var isScrollZoomActive = false
    private var lastCursorPoint: CGPoint = .zero
    private var pressedShortcutCodes: [UInt16: String] = [:]

    private var markedTextLen: Int = 0
    private var markedRangeInternal: NSRange = NSRange(location: NSNotFound, length: 0)
    private var selectedRangeInternal: NSRange = NSRange(location: 0, length: 0)

    private var spacePressed = false
    private var isPanning = false
    private var isScrubZooming = false
    private var isRotatingCanvas = false
    private var gestureAnchorPoint: CGPoint = .zero
    private var gestureStartRotationRad: Float = 0.0
    private var isEyedropperSampling = false
    private var isResizingBrush = false
    private var resizeStartPoint: CGPoint = .zero
    private var resizeStartRadius: Float = 8.0
    private var lastPanPoint: CGPoint = .zero
    private var isTabletEraserInProximity = false
    private var lastCursorRadiusKey: Int = -1
    private var cachedBrushCursor: NSCursor?
    private var eraserEndOverridePrevTool: String?

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    init(model: StudioModel) {
        self.model = model
        super.init(frame: .zero)
        wantsLayer = true
        registerForDraggedTypes([.fileURL])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func updateModel(_ next: StudioModel) {
        let modelChanged = (self.model !== next)
        if modelChanged {
            detach()
            self.model.onRequestRender = nil
            self.model.onBeforeShutdown = nil
            self.model = next
        }
        next.onRequestRender = { [weak self] in
            self?.requestRender()
        }
        next.onBeforeShutdown = { [weak self] in
            self?.detach()
        }
        let currentTabKey = next.snapshot.tabs.first(where: { $0.active }).map { ($0.id, $0.documentGeneration) }
        if let currentTabKey, let prevTabKey = lastObservedTabKey, currentTabKey != prevTabKey {
            cancelPendingViewportWork()
        }
        lastObservedTabKey = currentTabKey
        if window != nil {
            ensureOcclusionObserver()
        }
        if window != nil && !attached {
            syncLayerMetricsAndAttach(renderImmediately: true)
        } else if modelChanged || next.snapshot.aiCleanupRunning || next.snapshot.proposalInkingAnimProgress != nil {
            requestRender()
        }
        syncImeCoordinatesIfNeeded()
    }

    override func makeBackingLayer() -> CALayer {
        let layer = CAMetalLayer()
        layer.device = MTLCreateSystemDefaultDevice()
        layer.pixelFormat = .bgra8Unorm
        layer.framebufferOnly = true
        layer.isOpaque = true
        layer.maximumDrawableCount = 2
        layer.allowsNextDrawableTimeout = true
        self.metalLayer = layer
        return layer
    }

    private func ensureOcclusionObserver() {
        guard occlusionObserver == nil, let window else { return }
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(canvasWindowDidResignKey(_:)),
            name: NSWindow.didResignKeyNotification,
            object: window
        )
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(canvasWindowDidBecomeKey(_:)),
            name: NSWindow.didBecomeKeyNotification,
            object: window
        )
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(canvasWindowDidChangeScreen(_:)),
            name: NSWindow.didChangeScreenNotification,
            object: window
        )
        occlusionObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.didChangeOcclusionStateNotification,
            object: window,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, let win = self.window else { return }
                if win.occlusionState.contains(.visible) {
                    self.requestRender()
                }
            }
        }
    }

    private func removeWindowObservers() {
        NotificationCenter.default.removeObserver(self, name: NSWindow.didResignKeyNotification, object: nil)
        NotificationCenter.default.removeObserver(self, name: NSWindow.didBecomeKeyNotification, object: nil)
        NotificationCenter.default.removeObserver(self, name: NSWindow.didChangeScreenNotification, object: nil)
        if let observer = occlusionObserver {
            NotificationCenter.default.removeObserver(observer)
            occlusionObserver = nil
        }
    }

    @objc private func canvasWindowDidBecomeKey(_ notification: Notification) {
        if attached {
            requestRender()
        }
    }

    @objc private func canvasWindowDidChangeScreen(_ notification: Notification) {
        displayLink?.invalidate()
        displayLink = nil
        if attached {
            syncLayerMetricsAndAttach(renderImmediately: true)
            requestRender()
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        cancelPendingViewportWork()
        removeWindowObservers()
        if window != nil {
            ensureOcclusionObserver()
            ensureDisplayLink()
            syncLayerMetricsAndAttach(renderImmediately: true)
        } else {
            model.isCanvasPointerActive = false
            detach()
        }
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        syncLayerMetricsAndAttach(renderImmediately: true)
    }

    override func layout() {
        super.layout()
        syncLayerMetricsAndAttach(renderImmediately: false)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let existing = trackingArea {
            removeTrackingArea(existing)
        }
        let area = NSTrackingArea(
            rect: .zero,
            options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    private func ensureDisplayLink() {
        guard displayLink == nil else { return }
        let link = self.displayLink(target: self, selector: #selector(handleDisplayLink(_:)))
        link.add(to: .main, forMode: .common)
        link.isPaused = true
        self.displayLink = link
    }

    func requestRender() {
        guard attached, window != nil else { return }
        ensureDisplayLink()
        displayLink?.isPaused = false
    }

    @objc private func handleDisplayLink(_ sender: CADisplayLink) {
        let keepRunning = renderNow()
        if !keepRunning {
            sender.isPaused = true
        }
    }

    private func syncLayerMetricsAndAttach(renderImmediately: Bool) {
        guard let window else { return }
        guard let metalLayer = self.metalLayer ?? (self.layer as? CAMetalLayer) else { return }
        self.metalLayer = metalLayer

        let boundsSize = bounds.size
        guard boundsSize.width > 1, boundsSize.height > 1 else { return }

        let scale = max(window.backingScaleFactor, 1.0)
        metalLayer.contentsScale = scale
        let pixelW = max(UInt32((boundsSize.width * scale).rounded()), 1)
        let pixelH = max(UInt32((boundsSize.height * scale).rounded()), 1)
        let targetDrawable = CGSize(width: CGFloat(pixelW), height: CGFloat(pixelH))
        if metalLayer.drawableSize != targetDrawable {
            metalLayer.drawableSize = targetDrawable
        }

        let logicalW = Float(boundsSize.width)
        let logicalH = Float(boundsSize.height)

        guard let handle = model.activeHandle else { return }
        let nextMetrics = (pixelW: pixelW, pixelH: pixelH, logicalW: logicalW, logicalH: logicalH)
        if attached,
           let prev = lastMetrics,
           prev.pixelW == nextMetrics.pixelW,
           prev.pixelH == nextMetrics.pixelH,
           abs(prev.logicalW - nextMetrics.logicalW) < 0.01,
           abs(prev.logicalH - nextMetrics.logicalH) < 0.01 {
            return
        }

        var justAttached = false
        if !attached {
            let ptr = Unmanaged.passUnretained(metalLayer).toOpaque()
            attached = saier_studio_attach_metal_layer(
                handle,
                ptr,
                pixelW,
                pixelH,
                logicalW,
                logicalH
            )
            if attached {
                justAttached = true
                lastMetrics = nextMetrics
                model.syncFromEngine(force: true)
            }
        } else {
            lastMetrics = nextMetrics
            saier_studio_resize_viewport(handle, pixelW, pixelH, logicalW, logicalH)
        }

        if renderImmediately || justAttached {
            if renderNow() || justAttached {
                requestRender()
            }
        } else {
            requestRender()
        }
    }

    private func syncImeCoordinatesIfNeeded() {
        let nextRect = model.snapshot.textEditOverlay?.imeRectScreen
        if nextRect != lastPublishedImeRect {
            lastPublishedImeRect = nextRect
            if nextRect != nil {
                inputContext?.invalidateCharacterCoordinates()
            }
        }
    }

    @discardableResult
    private func renderNow() -> Bool {
        guard attached, let handle = model.activeHandle else { return false }
        let more = saier_studio_render_frame(handle)
        let vp = model.syncViewportFromEngine(force: false)
        // Always keep the ultra-lightweight selection overlay (~0.05ms) locked to pan/zoom/rotate
        // without rebuilding MacStudioSnapshot or triggering WorkspaceView/NSMenu updates.
        model.syncSelectionOverlayFromEngine(force: false)
        let overlayNeedsSync = vp.changed && (vp.hasOverlays || model.hadViewportOverlays)
        let syncedNormal = !model.snapshot.isDrawing && model.syncFromEngine(force: false)
        if overlayNeedsSync && !syncedNormal {
            model.syncFromEngine(force: true, refreshImages: false)
        }
        model.hadViewportOverlays = vp.hasOverlays
        syncImeCoordinatesIfNeeded()
        return more
    }

    private func cancelPendingViewportWork() {
        viewportSettleToken &+= 1
        viewportSettleTimer?.invalidate()
        viewportSettleTimer = nil
        isScrollZoomActive = false
    }

    private func scheduleViewportSettle(delay: TimeInterval = 0.14) {
        viewportSettleToken &+= 1
        let token = viewportSettleToken
        viewportSettleTimer?.invalidate()
        viewportSettleTimer = Timer.scheduledTimer(withTimeInterval: delay, repeats: false) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.attached, self.viewportSettleToken == token else { return }
                self.finishViewportSettle()
            }
        }
    }

    private func finishViewportSettle() {
        cancelPendingViewportWork()
        guard attached, let handle = model.activeHandle else { return }
        if isPointerInsideCanvas {
            saier_studio_pointer_hover(handle, Float(lastCursorPoint.x), Float(lastCursorPoint.y))
        }
        model.syncFromEngine(force: true, refreshImages: false)
        syncImeCoordinatesIfNeeded()
        if isPointerInsideCanvas {
            updateCanvasCursor(at: lastCursorPoint)
        }
    }

    func detach() {
        releaseHeldShortcuts()
        cancelPendingViewportWork()
        lastMetrics = nil
        lastPublishedImeRect = nil
        isPointerInsideCanvas = false
        removeWindowObservers()
        displayLink?.invalidate()
        displayLink = nil
        guard attached else { return }
        attached = false
        if let handle = model.activeHandle {
            saier_studio_detach_metal_layer(handle)
        }
    }

    // MARK: - Pointer & Tablet Events

    private func localPoint(from event: NSEvent) -> CGPoint {
        convert(event.locationInWindow, from: nil)
    }

    private func effectivePressure(from event: NSEvent) -> Float {
        if event.subtype == .tabletPoint {
            return saier_studio_map_pen_pressure(model.activeHandle, event.pressure)
        }
        return 0.85
    }

    private func updateTiltIfTablet(_ event: NSEvent) {
        guard let handle = model.activeHandle else { return }
        if event.subtype == .tabletPoint {
            let tilt = event.tilt
            saier_studio_set_pen_tilt(handle, Float(tilt.x * 60.0), Float(-tilt.y * 60.0))
        } else {
            saier_studio_set_pen_tilt(handle, 0.0, 0.0)
        }
    }

    private func usesSelectionGeometry(_ tool: String) -> Bool {
        ["select_rect", "select_ellipse", "select_lasso", "magic_wand", "lasso_fill"].contains(tool)
    }

    private func isInteractiveSelectionTool(_ tool: String) -> Bool {
        usesSelectionGeometry(tool) || tool == "selection_pen" || tool == "selection_eraser"
    }

    private static let brushFamilyToolIDs: Set<String> = Set(ToolDescriptor.brushFamilyTools.map(\.id))

    private func snapRotationRad(_ rad: Float, shift: Bool) -> Float {
        let twoPi = Float.pi * 2.0
        var wrapped = (rad + Float.pi).truncatingRemainder(dividingBy: twoPi)
        if wrapped < 0 {
            wrapped += twoPi
        }
        let norm = wrapped - Float.pi
        guard shift else { return norm }
        let step = Float.pi / 12.0
        return (norm / step).rounded() * step
    }

    private func syncModifiers(_ flags: NSEvent.ModifierFlags) {
        guard let handle = model.activeHandle else { return }
        saier_studio_set_modifiers(
            handle,
            flags.contains(.shift),
            flags.contains(.option),
            flags.contains(.control),
            flags.contains(.command),
            spacePressed
        )
    }

    private func applyStylusEraserState(isEraserEnd: Bool) {
        if isEraserEnd {
            if eraserEndOverridePrevTool == nil && model.snapshot.tool != "eraser" {
                eraserEndOverridePrevTool = model.snapshot.tool
                model.selectTool("eraser")
            }
        } else if let prev = eraserEndOverridePrevTool {
            eraserEndOverridePrevTool = nil
            if model.snapshot.tool == "eraser" {
                model.selectTool(prev)
            }
        }
    }

    override func tabletProximity(with event: NSEvent) {
        if event.isEnteringProximity {
            isTabletEraserInProximity = (event.pointingDeviceType == .eraser)
            applyStylusEraserState(isEraserEnd: isTabletEraserInProximity)
        } else {
            isTabletEraserInProximity = false
            applyStylusEraserState(isEraserEnd: false)
            if let handle = model.activeHandle {
                saier_studio_set_pen_tilt(handle, 0.0, 0.0)
            }
        }
        super.tabletProximity(with: event)
    }

    override func resignFirstResponder() -> Bool {
        guard super.resignFirstResponder() else { return false }
        releaseHeldShortcuts()
        return true
    }

    @objc private func canvasWindowDidResignKey(_ notification: Notification) {
        if model.selectionOverlay.activeLassoFillMode {
            model.cancelSelectionDrag()
        }
        releaseHeldShortcuts()
    }

    private func releaseHeldShortcuts() {
        if spacePressed {
            spacePressed = false
            isPanning = false
            isScrubZooming = false
            isRotatingCanvas = false
            syncModifiers(NSEvent.modifierFlags)
        }
        guard !pressedShortcutCodes.isEmpty else { return }
        pressedShortcutCodes.removeAll()
        if model.releaseSpringTool() {
            updateCanvasCursor(at: lastCursorPoint)
        }
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        guard let handle = model.activeHandle else { return }
        model.isCanvasPointerActive = true
        if spacePressed && !CGEventSource.keyState(.combinedSessionState, key: 49) {
            spacePressed = false
            isPanning = false
        }
        if event.subtype == .tabletPoint {
            applyStylusEraserState(isEraserEnd: isTabletEraserInProximity)
        } else if event.subtype != .tabletProximity {
            applyStylusEraserState(isEraserEnd: false)
        }
        let pt = localPoint(from: event)
        syncModifiers(event.modifierFlags)

        if spacePressed {
            if event.modifierFlags.contains(.command) || event.modifierFlags.contains(.control) {
                isScrubZooming = true
                gestureAnchorPoint = pt
                lastPanPoint = pt
                NSCursor.closedHand.set()
                return
            }
            if event.modifierFlags.contains(.option) {
                isRotatingCanvas = true
                gestureAnchorPoint = pt
                lastPanPoint = pt
                var vp = SaierViewportState()
                let startDeg = saier_studio_get_viewport_state(handle, &vp) ? vp.rotation_deg : model.snapshot.rotationDeg
                gestureStartRotationRad = startDeg * Float.pi / 180.0
                NSCursor.closedHand.set()
                return
            }
            isPanning = true
            lastPanPoint = pt
            NSCursor.closedHand.set()
            return
        }

        if event.modifierFlags.contains(.option) && event.modifierFlags.contains(.control) {
            isResizingBrush = true
            resizeStartPoint = pt
            resizeStartRadius = model.snapshot.brushRadius
            return
        }

        let isSelectionGesture = usesSelectionGeometry(model.snapshot.tool)

        if !isSelectionGesture
            && event.modifierFlags.contains(.option)
            && model.snapshot.tool != "eyedropper"
            && model.snapshot.tool != "vector_edit" {
            isEyedropperSampling = true
            sampleEyedropper(at: pt)
            return
        }

        if event.modifierFlags.contains(.shift)
            && Self.brushFamilyToolIDs.contains(model.snapshot.tool)
            && !model.snapshot.freeTransformActive
            && model.snapshot.textEditOverlay == nil
            && !saier_studio_hit_test_ruler_handle(handle, Float(pt.x), Float(pt.y)) {
            let ts = event.timestamp * 1000.0
            saier_studio_draw_straight_line_to(
                handle,
                Float(pt.x),
                Float(pt.y),
                effectivePressure(from: event),
                ts
            )
            model.syncFromEngine(force: true)
            requestRender()
            return
        }

        updateTiltIfTablet(event)
        let ts = event.timestamp * 1000.0
        saier_studio_pointer_begin(handle, Float(pt.x), Float(pt.y), effectivePressure(from: event), ts)
        if model.snapshot.freeTransformActive {
            model.syncFromEngine(force: true)
            requestRender()
        } else if isInteractiveSelectionTool(model.snapshot.tool) {
            // Fast path: update ONLY the lightweight SelectionOverlayState (~0.1ms) without
            // rebuilding full MacStudioSnapshot or triggering Metal re-render on marquee start.
            model.syncSelectionOverlayFromEngine(force: false)
            if !model.selectionOverlay.selectionDragActive {
                model.syncFromEngine(force: false, refreshImages: false)
            }
        } else {
            if !model.snapshot.rulerLayers.isEmpty
                || Self.shouldSyncSnapshotOnMouseDown(tool: model.snapshot.tool)
            {
                model.syncFromEngine(force: false)
            }
            requestRender()
        }
        updateCanvasCursor(at: pt)
    }

    override func mouseDragged(with event: NSEvent) {
        guard let handle = model.activeHandle else { return }
        let pt = localPoint(from: event)
        if isScrubZooming {
            let dx = Float(pt.x - lastPanPoint.x)
            lastPanPoint = pt
            let factor = min(1.18, max(0.85, 1.0 + dx * 0.008))
            saier_studio_zoom_at(handle, Float(gestureAnchorPoint.x), Float(gestureAnchorPoint.y), factor)
            requestRender()
            return
        }
        if isRotatingCanvas {
            lastPanPoint = pt
            let raw = gestureStartRotationRad + Float(pt.x - gestureAnchorPoint.x) * 0.006
            let snapped = snapRotationRad(raw, shift: event.modifierFlags.contains(.shift))
            saier_studio_set_rotation(handle, snapped)
            requestRender()
            return
        }
        if isPanning {
            let dx = Float(pt.x - lastPanPoint.x)
            let dy = Float(pt.y - lastPanPoint.y)
            lastPanPoint = pt
            saier_studio_pan_by(handle, dx, dy)
            requestRender()
            return
        }

        if isResizingBrush {
            let dx = Float(pt.x - resizeStartPoint.x)
            let nextRadius = max(0.5, min(256.0, resizeStartRadius + dx * 0.25))
            model.setBrushRadius(nextRadius)
            updateCanvasCursor(at: pt)
            return
        }

        if isEyedropperSampling {
            sampleEyedropper(at: pt)
            return
        }

        updateTiltIfTablet(event)
        syncModifiers(event.modifierFlags)
        let ts = event.timestamp * 1000.0
        saier_studio_pointer_move(handle, Float(pt.x), Float(pt.y), effectivePressure(from: event), ts)
        let tool = model.snapshot.tool
        if model.snapshot.freeTransformActive || model.snapshot.rulerDragActive {
            model.syncFromEngine(force: true)
            requestRender()
        } else if model.selectionOverlay.selectionDragActive || usesSelectionGeometry(tool) {
            // Ultra-fast 120Hz selection drag path: only updates SelectionOverlayCanvas with
            // zero MacStudioSnapshot decode, zero NSMenu rebuild, and zero Metal re-render!
            model.syncSelectionOverlayFromEngine(force: false)
            if tool == "lasso_fill" {
                requestRender()
            }
        } else {
            if tool == "selection_pen"
                || tool == "selection_eraser"
                || model.snapshot.stabilizerLevel >= 16
                || model.selectionOverlay.stabilizerGuideScreen != nil
            {
                model.syncSelectionOverlayFromEngine(force: false)
            }
            if tool == "eyedropper" {
                model.syncFromEngine(force: true, refreshImages: false)
            } else if Self.shouldSyncSnapshotOnDrag(tool: tool) {
                model.syncFromEngine(force: false, refreshImages: false)
            }
            requestRender()
        }
    }

    static func shouldSyncSnapshotOnMouseDown(tool: String) -> Bool {
        ["eyedropper", "gradient", "vector_edit", "vector_pressure", "vector_curve", "vector_line"]
            .contains(tool)
    }

    static func shouldSyncSnapshotOnDrag(tool: String) -> Bool {
        ["vector_edit", "vector_pressure", "vector_curve", "vector_line", "gradient"]
            .contains(tool)
    }

    override func mouseUp(with event: NSEvent) {
        model.isCanvasPointerActive = false
        if isScrubZooming {
            isScrubZooming = false
            finishViewportSettle()
            updateCanvasCursor(at: localPoint(from: event))
            return
        }
        if isRotatingCanvas {
            isRotatingCanvas = false
            finishViewportSettle()
            updateCanvasCursor(at: localPoint(from: event))
            return
        }
        if isPanning {
            isPanning = false
            updateCanvasCursor(at: localPoint(from: event))
            return
        }
        if isResizingBrush {
            isResizingBrush = false
            updateCanvasCursor(at: localPoint(from: event))
            return
        }
        guard let handle = model.activeHandle else { return }
        if isEyedropperSampling {
            isEyedropperSampling = false
            saier_studio_set_eyedropper_loupe(handle, false, 0, 0, 0, 0, 0, 0)
            model.syncFromEngine(force: true)
            updateCanvasCursor(at: localPoint(from: event))
            return
        }
        saier_studio_pointer_end(handle)
        model.syncSelectionOverlayFromEngine(force: true)
        model.syncFromEngine(force: true)
        updateCanvasCursor(at: localPoint(from: event))
        requestRender()
    }

    override func rightMouseDown(with event: NSEvent) {
        isEyedropperSampling = true
        sampleEyedropper(at: localPoint(from: event))
    }

    override func rightMouseDragged(with event: NSEvent) {
        sampleEyedropper(at: localPoint(from: event))
    }

    override func rightMouseUp(with event: NSEvent) {
        isEyedropperSampling = false
        guard let handle = model.activeHandle else { return }
        saier_studio_set_eyedropper_loupe(handle, false, 0, 0, 0, 0, 0, 0)
        model.syncFromEngine(force: true)
    }

    private func sampleEyedropper(at pt: CGPoint) {
        guard let handle = model.activeHandle else { return }
        var rgba = [Float](repeating: 0, count: 4)
        if saier_studio_sample_color_at(handle, Float(pt.x), Float(pt.y), &rgba) {
            saier_studio_set_eyedropper_loupe(
                handle,
                true,
                Float(pt.x),
                Float(pt.y),
                rgba[0],
                rgba[1],
                rgba[2],
                rgba[3]
            )
            model.syncFromEngine(force: true)
        }
    }

    override func otherMouseDown(with event: NSEvent) {
        isPanning = true
        lastPanPoint = localPoint(from: event)
        NSCursor.closedHand.set()
    }

    override func otherMouseDragged(with event: NSEvent) {
        guard let handle = model.activeHandle else { return }
        let pt = localPoint(from: event)
        let dx = Float(pt.x - lastPanPoint.x)
        let dy = Float(pt.y - lastPanPoint.y)
        lastPanPoint = pt
        saier_studio_pan_by(handle, dx, dy)
        requestRender()
    }

    override func otherMouseUp(with event: NSEvent) {
        isPanning = false
        updateCanvasCursor(at: localPoint(from: event))
    }

    override func mouseEntered(with event: NSEvent) {
        isPointerInsideCanvas = true
        let pt = localPoint(from: event)
        lastCursorPoint = pt
        updateCanvasCursor(at: pt)
    }

    override func mouseMoved(with event: NSEvent) {
        guard let handle = model.activeHandle else { return }
        isPointerInsideCanvas = true
        let pt = localPoint(from: event)
        lastCursorPoint = pt
        syncModifiers(event.modifierFlags)
        saier_studio_pointer_hover(handle, Float(pt.x), Float(pt.y))
        if event.modifierFlags.contains(.shift) || !model.snapshot.rulerLayers.isEmpty {
            model.syncFromEngine(force: false)
        }
        updateCanvasCursor(at: pt)
    }

    // MARK: - Drag & Drop Files

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        let canRead = sender.draggingPasteboard.canReadObject(
            forClasses: [NSURL.self],
            options: [.urlReadingFileURLsOnly: true]
        )
        return canRead ? .copy : []
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        guard let urls = sender.draggingPasteboard.readObjects(
            forClasses: [NSURL.self],
            options: [.urlReadingFileURLsOnly: true]
        ) as? [URL], !urls.isEmpty else {
            return false
        }
        model.handleDroppedURLs(urls)
        return true
    }

    override func mouseExited(with event: NSEvent) {
        isPointerInsideCanvas = false
        if let handle = model.activeHandle {
            saier_studio_pointer_leave(handle)
            model.syncFromEngine(force: false)
        }
        NSCursor.arrow.set()
    }

    // MARK: - Trackpad & Scroll Navigation

    override func magnify(with event: NSEvent) {
        guard let handle = model.activeHandle else { return }
        let pt = localPoint(from: event)
        lastCursorPoint = pt
        let factor = max(0.5, min(1.8, Float(1.0 + event.magnification)))
        saier_studio_zoom_at(handle, Float(pt.x), Float(pt.y), factor)
        requestRender()
        if event.phase == .ended || event.phase == .cancelled {
            finishViewportSettle()
        } else if event.phase.isEmpty {
            scheduleViewportSettle()
        } else {
            viewportSettleTimer?.invalidate()
            viewportSettleTimer = nil
        }
    }

    override func rotate(with event: NSEvent) {
        guard let handle = model.activeHandle else { return }
        let deltaRad = Float(-event.rotation * .pi / 180.0)
        saier_studio_rotate_by(handle, deltaRad)
        requestRender()
        if event.phase == .ended || event.phase == .cancelled {
            finishViewportSettle()
        } else if event.phase.isEmpty {
            scheduleViewportSettle()
        } else {
            viewportSettleTimer?.invalidate()
            viewportSettleTimer = nil
        }
    }

    override func scrollWheel(with event: NSEvent) {
        guard let handle = model.activeHandle else { return }
        let pt = localPoint(from: event)
        lastCursorPoint = pt
        if event.modifierFlags.contains(.option) || event.modifierFlags.contains(.command) {
            isScrollZoomActive = true
            let delta = event.hasPreciseScrollingDeltas ? event.scrollingDeltaY * 0.008 : event.scrollingDeltaY * 0.08
            let factor = Float(exp(delta))
            saier_studio_zoom_at(handle, Float(pt.x), Float(pt.y), factor)
            requestRender()
            if event.phase == .ended || event.phase == .cancelled
                || event.momentumPhase == .ended || event.momentumPhase == .cancelled {
                finishViewportSettle()
            } else if event.phase.isEmpty && event.momentumPhase.isEmpty {
                scheduleViewportSettle()
            } else {
                viewportSettleTimer?.invalidate()
                viewportSettleTimer = nil
            }
        } else {
            let mul: CGFloat = event.hasPreciseScrollingDeltas ? 1.0 : 14.0
            saier_studio_pan_by(
                handle,
                Float(event.scrollingDeltaX * mul),
                Float(event.scrollingDeltaY * mul)
            )
            requestRender()
            if isScrollZoomActive {
                isScrollZoomActive = false
                scheduleViewportSettle()
            }
        }
    }

    // MARK: - Keyboard Shortcuts & Hardware Brush Cursor

    override func flagsChanged(with event: NSEvent) {
        syncModifiers(event.modifierFlags)
        if isRotatingCanvas, let handle = model.activeHandle {
            let raw = gestureStartRotationRad + Float(lastPanPoint.x - gestureAnchorPoint.x) * 0.006
            let snapped = snapRotationRad(raw, shift: event.modifierFlags.contains(.shift))
            saier_studio_set_rotation(handle, snapped)
            requestRender()
        } else if model.selectionOverlay.selectionDragActive {
            model.syncSelectionOverlayFromEngine(force: false)
        } else if event.modifierFlags.contains(.shift) || model.snapshot.straightLinePreviewScreen != nil {
            model.syncFromEngine(force: true)
        }
        updateCanvasCursor(at: .zero)
    }

    func handleConfiguredExportPsdShortcutEvent(_ event: NSEvent) -> Bool {
        guard !event.isARepeat, !hasMarkedText(), model.snapshot.textEditOverlay == nil else {
            return false
        }
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let cmdOrCtrl = flags.contains(.command) || flags.contains(.control)
        let shift = flags.contains(.shift)
        let alt = flags.contains(.option)
        guard let code = Self.keyCodeName(from: event) else {
            return false
        }
        guard model.matchesExportPsdShortcut(code: code, cmdOrCtrl: cmdOrCtrl, shift: shift, alt: alt) else {
            return false
        }
        return model.triggerKeyChord(code: code, cmd: cmdOrCtrl, shift: shift, alt: alt, timestampMs: nil)
    }

    func handleModifiedExportPsdShortcutEvent(_ event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        guard flags.contains(.command) || flags.contains(.control) else {
            return false
        }
        return handleConfiguredExportPsdShortcutEvent(event)
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if window?.firstResponder === self, handleModifiedExportPsdShortcutEvent(event) {
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    override func keyDown(with event: NSEvent) {
        let shift = event.modifierFlags.contains(.shift)
        let cmd = event.modifierFlags.contains(.command)
        let ctrl = event.modifierFlags.contains(.control)

        if let textOverlay = model.snapshot.textEditOverlay {
            if !hasMarkedText() {
                if event.keyCode == 53 || (cmd && (event.keyCode == 36 || event.keyCode == 76)) {
                    model.commitTextEdit()
                    requestRender()
                    return
                }
                if cmd && !ctrl {
                    switch event.charactersIgnoringModifiers?.lowercased() {
                    case "a":
                        model.textEditKey("select_all")
                        requestRender()
                        return
                    case "c":
                        if let sel = textOverlay.selectedText, !sel.isEmpty {
                            let pb = NSPasteboard.general
                            pb.clearContents()
                            pb.setString(sel, forType: .string)
                        }
                        return
                    case "x":
                        if let sel = textOverlay.selectedText, !sel.isEmpty {
                            let pb = NSPasteboard.general
                            pb.clearContents()
                            pb.setString(sel, forType: .string)
                            model.textEditKey("backspace")
                            requestRender()
                        }
                        return
                    case "v":
                        if let clip = NSPasteboard.general.string(forType: .string), !clip.isEmpty {
                            model.textEditInsert(clip)
                            requestRender()
                        }
                        return
                    default:
                        super.keyDown(with: event)
                        return
                    }
                }
                switch event.keyCode {
                case 51:
                    model.textEditKey("backspace")
                    requestRender()
                    return
                case 117:
                    model.textEditKey("delete")
                    requestRender()
                    return
                case 36, 76:
                    model.textEditKey("enter")
                    requestRender()
                    return
                case 123:
                    model.textEditKey("left", extend: shift)
                    requestRender()
                    return
                case 124:
                    model.textEditKey("right", extend: shift)
                    requestRender()
                    return
                case 125:
                    model.textEditKey("down", extend: shift)
                    requestRender()
                    return
                case 126:
                    model.textEditKey("up", extend: shift)
                    requestRender()
                    return
                case 115:
                    model.textEditKey("home", extend: shift)
                    requestRender()
                    return
                case 119:
                    model.textEditKey("end", extend: shift)
                    requestRender()
                    return
                default:
                    break
                }
            }
            interpretKeyEvents([event])
            requestRender()
            return
        }

        if handleConfiguredExportPsdShortcutEvent(event) {
            return
        }

        if event.keyCode == 53 { // Escape
            if model.selectionOverlay.selectionDragActive {
                model.cancelSelectionDrag()
                model.syncSelectionOverlayFromEngine(force: true)
            } else if model.snapshot.freeTransformActive {
                model.cancelFreeTransform()
            } else if model.snapshot.isVectorCurveActive {
                model.cancelActiveVectorCurve()
                requestRender()
            } else if model.snapshot.hasSelection || model.selectionOverlay.hasSelection {
                model.deselect()
            } else if model.isImmersive {
                model.toggleImmersive()
            }
            return
        }
        if event.keyCode == 36 || event.keyCode == 76 { // Return / Enter
            if model.snapshot.freeTransformActive {
                model.commitFreeTransform()
                return
            }
            if model.snapshot.isVectorCurveActive {
                model.commitActiveVectorCurve()
                requestRender()
                return
            }
        }
        if event.keyCode == 49 { // Space
            if !spacePressed {
                spacePressed = true
                syncModifiers(event.modifierFlags)
                NSCursor.openHand.set()
            }
            return
        }
        if event.keyCode == 48 { // Tab
            if !event.isARepeat {
                model.toggleImmersive()
            }
            return
        }
        if cmd || ctrl {
            super.keyDown(with: event)
            return
        }

        let alt = event.modifierFlags.contains(.option)

        if !event.isARepeat, !hasMarkedText(), let code = Self.keyCodeName(from: event) {
            let timestampMs = UInt64(event.timestamp * 1000.0)
            if model.triggerKeyChord(code: code, shift: shift, alt: alt, timestampMs: alt ? nil : timestampMs) {
                if !alt {
                    pressedShortcutCodes[event.keyCode] = code
                }
                updateCanvasCursor(at: lastCursorPoint)
                return
            }
        } else if pressedShortcutCodes[event.keyCode] != nil {
            return
        }

        super.keyDown(with: event)
    }

    // MARK: - NSTextInputClient (On-Canvas IME & Text Entry)

    func insertText(_ string: Any, replacementRange: NSRange) {
        let plain: String = if let attr = string as? NSAttributedString {
            attr.string
        } else if let s = string as? String {
            s
        } else {
            ""
        }
        markedTextLen = 0
        markedRangeInternal = NSRange(location: NSNotFound, length: 0)
        if model.snapshot.textEditOverlay != nil && !plain.isEmpty {
            model.textEditInsert(plain)
            requestRender()
        }
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        let plain: String = if let attr = string as? NSAttributedString {
            attr.string
        } else if let s = string as? String {
            s
        } else {
            ""
        }
        markedTextLen = plain.count
        if plain.isEmpty {
            markedRangeInternal = NSRange(location: NSNotFound, length: 0)
        } else {
            markedRangeInternal = NSRange(location: 0, length: (plain as NSString).length)
            selectedRangeInternal = selectedRange
        }
        if model.snapshot.textEditOverlay != nil {
            let start = max(0, selectedRange.location == NSNotFound ? markedTextLen : selectedRange.location)
            let len = selectedRange.location == NSNotFound ? 0 : selectedRange.length
            model.textEditPreedit(plain, start: start, length: len)
            requestRender()
        }
    }

    func unmarkText() {
        markedTextLen = 0
        markedRangeInternal = NSRange(location: NSNotFound, length: 0)
        if model.snapshot.textEditOverlay?.hasPreedit == true {
            model.textEditPreedit("", start: 0, length: 0)
            requestRender()
        }
    }

    func selectedRange() -> NSRange {
        selectedRangeInternal
    }

    func markedRange() -> NSRange {
        markedRangeInternal
    }

    func hasMarkedText() -> Bool {
        markedRangeInternal.location != NSNotFound && markedRangeInternal.length > 0
    }

    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        nil
    }

    func validAttributesForMarkedText() -> [NSAttributedString.Key] {
        []
    }

    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let win = window,
              let rect = model.snapshot.textEditOverlay?.imeRectScreen,
              rect.count == 4 else {
            return .zero
        }
        let localRect = NSRect(
            x: CGFloat(rect[0]),
            y: CGFloat(rect[1]),
            width: max(CGFloat(rect[2]), 4.0),
            height: max(CGFloat(rect[3]), 16.0)
        )
        let winRect = convert(localRect, to: nil)
        return win.convertToScreen(winRect)
    }

    func characterIndex(for point: NSPoint) -> Int {
        NSNotFound
    }

    private static func keyCodeName(from event: NSEvent) -> String? {
        switch event.keyCode {
        case 33: return "left_bracket"
        case 30: return "right_bracket"
        case 43: return "comma"
        case 24: return "equals"
        case 27: return "minus"
        case 51: return "backspace"
        case 117: return "delete"
        case 48: return "tab"
        case 36, 76: return "enter"
        case 53: return "escape"
        case 49: return "space"
        case 122: return "f1"
        case 120: return "f2"
        case 99: return "f3"
        case 118: return "f4"
        case 96: return "f5"
        case 97: return "f6"
        case 98: return "f7"
        case 100: return "f8"
        case 101: return "f9"
        case 109: return "f10"
        case 103: return "f11"
        case 111: return "f12"
        default:
            break
        }
        if let scalar = event.charactersIgnoringModifiers?.unicodeScalars.first,
           event.charactersIgnoringModifiers?.unicodeScalars.count == 1,
           (UInt32(NSF1FunctionKey)...UInt32(NSF12FunctionKey)).contains(scalar.value) {
            return "f\(scalar.value - UInt32(NSF1FunctionKey) + 1)"
        }
        guard let chars = event.charactersIgnoringModifiers?.lowercased(), chars.count == 1 else {
            return nil
        }
        let ch = chars[chars.startIndex]
        if (ch >= "a" && ch <= "z") || (ch >= "0" && ch <= "9") {
            return String(ch)
        }
        switch ch {
        case "[": return "left_bracket"
        case "]": return "right_bracket"
        case ",": return "comma"
        case "=", "+": return "equals"
        case "-": return "minus"
        default: return nil
        }
    }

    override func keyUp(with event: NSEvent) {
        if let code = pressedShortcutCodes.removeValue(forKey: event.keyCode) {
            if model.keyUpCode(code, timestampMs: UInt64(event.timestamp * 1000.0)) {
                updateCanvasCursor(at: lastCursorPoint)
            }
            return
        }
        if event.keyCode == 49 {
            spacePressed = false
            syncModifiers(event.modifierFlags)
            updateCanvasCursor(at: .zero)
            return
        }
        super.keyUp(with: event)
    }

    private func updateCanvasCursor(at _: CGPoint) {
        let isNavDragging = isPanning || isScrubZooming || isRotatingCanvas
        guard isPointerInsideCanvas || isNavDragging else { return }
        if spacePressed {
            (isNavDragging ? NSCursor.closedHand : NSCursor.openHand).set()
            return
        }
        if model.snapshot.rulerDragActive {
            NSCursor.closedHand.set()
            return
        }
        if model.snapshot.rulerHandleHovered {
            NSCursor.openHand.set()
            return
        }
        let tool = model.snapshot.tool
        if usesSelectionGeometry(tool) || tool == "flood_fill" {
            NSCursor.crosshair.set()
            return
        }
        if tool == "eyedropper" || (NSEvent.modifierFlags.contains(.option) && tool != "vector_edit") {
            NSCursor.crosshair.set()
            return
        }

        guard let handle = model.activeHandle else {
            NSCursor.arrow.set()
            return
        }
        let radiusPt = CGFloat(max(3.0, min(128.0, saier_studio_get_brush_cursor_radius_px(handle))))
        let key = Int((radiusPt * 2.0).rounded())
        if key != lastCursorRadiusKey || cachedBrushCursor == nil {
            lastCursorRadiusKey = key
            cachedBrushCursor = Self.makeBrushRingCursor(radius: radiusPt)
        }
        cachedBrushCursor?.set()
    }

    private static func makeBrushRingCursor(radius: CGFloat) -> NSCursor {
        let side = max(16.0, ceil(radius * 2.0 + 8.0))
        let size = NSSize(width: side, height: side)
        let image = NSImage(size: size)
        image.lockFocus()
        let rect = NSRect(
            x: side * 0.5 - radius,
            y: side * 0.5 - radius,
            width: radius * 2.0,
            height: radius * 2.0
        )
        let outerPath = NSBezierPath(ovalIn: rect.insetBy(dx: -0.5, dy: -0.5))
        outerPath.lineWidth = 1.25
        NSColor.black.withAlphaComponent(0.75).setStroke()
        outerPath.stroke()

        let innerPath = NSBezierPath(ovalIn: rect.insetBy(dx: 0.5, dy: 0.5))
        innerPath.lineWidth = 1.0
        NSColor.white.withAlphaComponent(0.92).setStroke()
        innerPath.stroke()

        // Tiny center dot when brush is large
        if radius >= 10.0 {
            let dot = NSBezierPath(ovalIn: NSRect(x: side * 0.5 - 1.0, y: side * 0.5 - 1.0, width: 2.0, height: 2.0))
            NSColor.black.withAlphaComponent(0.55).setFill()
            dot.fill()
        }
        image.unlockFocus()
        return NSCursor(image: image, hotSpot: NSPoint(x: side * 0.5, y: side * 0.5))
    }

    // MARK: - Standard AppKit Responder Pasteboard Actions

    @objc func cut(_ sender: Any?) {
        if let textOverlay = model.snapshot.textEditOverlay {
            if let sel = textOverlay.selectedText, !sel.isEmpty {
                let pb = NSPasteboard.general
                pb.clearContents()
                pb.setString(sel, forType: .string)
                model.textEditKey("backspace")
                requestRender()
            }
            return
        }
        model.cutSelection()
        requestRender()
    }

    @objc func copy(_ sender: Any?) {
        if let textOverlay = model.snapshot.textEditOverlay {
            if let sel = textOverlay.selectedText, !sel.isEmpty {
                let pb = NSPasteboard.general
                pb.clearContents()
                pb.setString(sel, forType: .string)
            }
            return
        }
        model.copySelection()
    }

    @objc func paste(_ sender: Any?) {
        if model.snapshot.textEditOverlay != nil {
            if let clip = NSPasteboard.general.string(forType: .string), !clip.isEmpty {
                model.textEditInsert(clip)
                requestRender()
            }
            return
        }
        model.pasteClipboard()
        requestRender()
    }

    // MARK: - Accessibility

    override func isAccessibilityElement() -> Bool {
        true
    }

    override func accessibilityRole() -> NSAccessibility.Role? {
        .group
    }

    override func accessibilityLabel() -> String? {
        L10n.pick(model.isZh, "云绘主画布", "Saier Drawing Canvas")
    }

    override func accessibilityValue() -> Any? {
        let isZh = model.isZh
        let snap = model.snapshot
        let toolName = ToolDescriptor.byId(snap.tool)?.label(isZh: isZh) ?? snap.tool
        let layerName = snap.layers.first(where: { $0.isActive })?.name ?? ""
        return L10n.pick(
            isZh,
            "画布 \(snap.canvasWidth)×\(snap.canvasHeight)，缩放 \(model.viewportHud.zoomPercent)%，当前工具 \(toolName)，当前图层 \(layerName)",
            "Canvas \(snap.canvasWidth)×\(snap.canvasHeight), Zoom \(model.viewportHud.zoomPercent)%, Tool \(toolName), Layer \(layerName)"
        )
    }
}
