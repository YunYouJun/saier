import Metal
import os
import QuartzCore
import SwiftUI

private let metalStageLog = Logger(subsystem: "fun.yunle.saier.merch", category: "MetalStage")

#if os(macOS)
import AppKit

/// Native AppKit `NSView` hosting a triple-buffered `CAMetalLayer` paced by ProMotion
/// `CADisplayLink` (up to 120Hz while interacting, paused at 0% CPU when idle).
@MainActor
public final class MerchMetalNSView: NSView {
    private let metalLayer = CAMetalLayer()
    private weak var bridge: MerchEngineBridge?
    private var attached = false
    private var displayLink: CADisplayLink?
    private var frameDirty = false
    private var lastRenderedTheme: MerchTheme?
    private var lastDragPoint: NSPoint?
    private var lastDragTimestamp: TimeInterval = 0
    private var yawVelocity: Float = 0
    private var pitchVelocity: Float = 0
    private var isDragging = false
    private var notifiedInteractionThisDrag = false
    private var wasMotionActive = false
    private var motionGrabCardX: Double = 0
    private var motionGrabCardY: Double = 0
    private var motionDirLocked = false
    private var motionDragAngle: Double = 0.72
    private var motionDragSide: Double = 1.0

    public init(bridge: MerchEngineBridge) {
        self.bridge = bridge
        super.init(frame: .zero)
        wantsLayer = true
        metalLayer.device = MTLCreateSystemDefaultDevice()
        metalLayer.pixelFormat = .bgra8Unorm_srgb
        metalLayer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
        metalLayer.framebufferOnly = true
        metalLayer.isOpaque = true
        metalLayer.maximumDrawableCount = 3
        metalLayer.displaySyncEnabled = true
        layer = metalLayer
        bridge.needsRedraw = { [weak self] in
            self?.requestFrame()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            attachIfNeeded()
            startDisplayLink()
            requestFrame()
        } else {
            stopDisplayLink()
            detachIfNeeded()
        }
    }

    public override func layout() {
        super.layout()
        updateDrawableSize()
        attachIfNeeded()
        renderNow()
    }

    private func updateDrawableSize() {
        let scale = window?.backingScaleFactor ?? 2.0
        metalLayer.contentsScale = scale
        let pw = max(1, UInt32((bounds.width * scale).rounded()))
        let ph = max(1, UInt32((bounds.height * scale).rounded()))
        metalLayer.drawableSize = CGSize(width: CGFloat(pw), height: CGFloat(ph))
        if attached {
            bridge?.resizeViewport(pixelWidth: pw, pixelHeight: ph)
        }
    }

    private func attachIfNeeded() {
        guard !attached, window != nil, bounds.width > 1, bounds.height > 1, let bridge else { return }
        let scale = window?.backingScaleFactor ?? 2.0
        metalLayer.contentsScale = scale
        let pw = max(1, UInt32((bounds.width * scale).rounded()))
        let ph = max(1, UInt32((bounds.height * scale).rounded()))
        metalLayer.drawableSize = CGSize(width: CGFloat(pw), height: CGFloat(ph))
        let ptr = Unmanaged.passUnretained(metalLayer).toOpaque()
        attached = bridge.attachMetalLayer(ptr, pixelWidth: pw, pixelHeight: ph)
        metalStageLog.notice("macOS attach bounds=\(self.bounds.width, privacy: .public)x\(self.bounds.height, privacy: .public) scale=\(scale, privacy: .public) px=\(pw, privacy: .public)x\(ph, privacy: .public) attached=\(self.attached, privacy: .public) presentedFrames=\(bridge.presentedFrames, privacy: .public)")
    }

    public func detachIfNeeded() {
        stopDisplayLink()
        guard attached else { return }
        attached = false
        bridge?.detachSurface()
    }

    public func renderNow() {
        guard attached else { return }
        frameDirty = false
        lastRenderedTheme = bridge?.state.theme
        _ = bridge?.renderFrame()
    }

    /// Synchronously redraws when the theme changed to avoid a 1-frame glass/Metal mismatch.
    public func syncThemeAndRequestFrame() {
        if attached, bridge?.state.theme != lastRenderedTheme {
            renderNow()
        } else {
            requestFrame()
        }
    }

    /// Coalesce arbitrarily high-rate mouse/SwiftUI events into at most one GPU frame per vsync.
    public func requestFrame() {
        frameDirty = true
        displayLink?.isPaused = false
    }

    private var needsContinuousLoop: Bool {
        guard let bridge else { return false }
        if bridge.state.viewMode == .motion && (bridge.state.motionPlaying || bridge.isMotionActive) {
            return true
        }
        if bridge.state.viewMode == .mockup3d && (bridge.hasActiveCameraTransition || (!isDragging && (bridge.liveTurntablePlaying || abs(yawVelocity) > 0.025 || abs(pitchVelocity) > 0.025))) {
            return true
        }
        return false
    }

    private func startDisplayLink() {
        stopDisplayLink()
        let link = self.displayLink(target: self, selector: #selector(onDisplayLink(_:)))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
        link.add(to: .main, forMode: .common)
        link.isPaused = !(frameDirty || needsContinuousLoop)
        displayLink = link
    }

    private func stopDisplayLink() {
        displayLink?.invalidate()
        displayLink = nil
    }

    @objc private func onDisplayLink(_ link: CADisplayLink) {
        guard let bridge, attached else {
            link.isPaused = true
            return
        }
        let rawDt = link.targetTimestamp - link.timestamp
        let dt = min(1.0 / 20.0, max(1.0 / 240.0, rawDt > 0 ? rawDt : (1.0 / 60.0)))

        if bridge.state.viewMode == .motion {
            if bridge.state.motionPlaying || bridge.isMotionActive {
                bridge.tickMotion(dtSecs: dt)
                wasMotionActive = true
            } else if wasMotionActive {
                wasMotionActive = false
                bridge.commitLiveStageInteraction()
            }
        }

        if bridge.state.viewMode == .mockup3d {
            if bridge.hasActiveCameraTransition {
                bridge.stepCameraTransition(dtSecs: dt)
            } else if !isDragging && bridge.liveTurntablePlaying {
                bridge.tickTurntable(dtSecs: dt)
            } else if !isDragging && (abs(yawVelocity) > 0.025 || abs(pitchVelocity) > 0.025) {
                let decay = Float(exp(-dt * 7.5))
                let nextYaw = bridge.liveCameraYaw + yawVelocity * Float(dt)
                let nextPitch = bridge.liveCameraPitch + pitchVelocity * Float(dt)
                yawVelocity *= decay
                pitchVelocity *= decay
                if abs(nextPitch) >= 1.399 {
                    pitchVelocity = 0
                }
                bridge.setCamera(yawRad: nextYaw, pitchRad: nextPitch, zoom: bridge.liveZoom, live: true)
                if abs(yawVelocity) <= 0.025 && abs(pitchVelocity) <= 0.025 {
                    yawVelocity = 0
                    pitchVelocity = 0
                    bridge.commitLiveStageInteraction()
                }
            }
        }

        if frameDirty {
            frameDirty = false
            _ = bridge.renderFrame()
        }

        if !frameDirty && !needsContinuousLoop {
            link.isPaused = true
        }
    }

    // MARK: - Pointer & Trackpad Gestures

    public override func mouseDown(with event: NSEvent) {
        yawVelocity = 0
        pitchVelocity = 0
        if let bridge {
            bridge.cancelCameraTransition()
            if bridge.state.viewMode == .mockup3d && bridge.liveTurntablePlaying {
                bridge.setTurntablePlaying(false)
            }
            if event.clickCount == 2 {
                switch bridge.state.viewMode {
                case .mockup3d:
                    bridge.notifyStageInteraction()
                    bridge.animateCameraTo(
                        yawRad: -0.45,
                        pitchRad: 0.18,
                        zoom: 1.0,
                        animated: !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
                    )
                    isDragging = false
                    lastDragPoint = nil
                    return
                case .showcase, .booth:
                    bridge.notifyStageInteraction()
                    bridge.setStylingYawLive(0.0)
                    bridge.commitLiveStageInteraction()
                    isDragging = false
                    lastDragPoint = nil
                    return
                case .motion:
                    bridge.notifyStageInteraction()
                    bridge.resetMotion()
                    isDragging = false
                    lastDragPoint = nil
                    return
                case .flat, .compare:
                    break
                }
            }
            if bridge.state.viewMode == .motion {
                bridge.setMotionDragging(true)
                wasMotionActive = true
                displayLink?.isPaused = false
            }
            motionDragAngle = bridge.liveMotionAngle
            motionDragSide = bridge.liveMotionSide
        }
        isDragging = true
        notifiedInteractionThisDrag = false
        let pt = convert(event.locationInWindow, from: nil)
        let w = max(1.0, Double(bounds.width))
        let h = max(1.0, Double(bounds.height))
        let minDim = max(1.0, min(w, h))
        let gx = (Double(pt.x) - w * 0.5) / minDim
        let gy = ((Double(bounds.height) - Double(pt.y)) - h * 0.5) / minDim
        let c = cos(-0.05)
        let s = sin(-0.05)
        motionGrabCardX = gx * c - gy * s
        motionGrabCardY = gx * s + gy * c
        motionDirLocked = false
        lastDragPoint = pt
        lastDragTimestamp = event.timestamp
    }

    public override func mouseDragged(with event: NSEvent) {
        guard let bridge, let prev = lastDragPoint else { return }
        let cur = convert(event.locationInWindow, from: nil)
        let dx = Double(cur.x - prev.x)
        let dy = Double(prev.y - cur.y) // flip Y to top-down sheet space
        let dt = max(1.0 / 240.0, min(0.1, event.timestamp - lastDragTimestamp))
        lastDragPoint = cur
        lastDragTimestamp = event.timestamp

        let w = max(1.0, Double(bounds.width))
        let h = max(1.0, Double(bounds.height))
        if !notifiedInteractionThisDrag {
            notifiedInteractionThisDrag = true
            bridge.notifyStageInteraction()
        }
        switch bridge.state.viewMode {
        case .flat:
            bridge.panArtwork(dxFrac: dx / w * 1.4, dyFrac: dy / h * 1.4)
        case .mockup3d:
            let dYaw = Float(dx / w * 3.4)
            let dPitch = Float(dy / h * 2.4)
            let nextYaw = bridge.liveCameraYaw + dYaw
            let nextPitch = bridge.liveCameraPitch + dPitch
            // Smooth exponential angular velocity estimate for inertial release.
            yawVelocity = yawVelocity * 0.45 + (dYaw / Float(dt)) * 0.55
            pitchVelocity = pitchVelocity * 0.45 + (dPitch / Float(dt)) * 0.55
            bridge.setCamera(yawRad: nextYaw, pitchRad: nextPitch, zoom: bridge.liveZoom, live: true)
        case .showcase, .booth:
            let nextYaw = bridge.liveStylingYaw + dx / w * 90.0
            bridge.setStylingYawLive(nextYaw)
        case .motion:
            let minDim = max(1.0, min(w, h))
            switch bridge.state.motion.action {
            case .peel:
                let c = cos(-0.05)
                let s = sin(-0.05)
                let dxC = (dx * c - dy * s) / minDim
                let dyC = (dx * s + dy * c) / minDim
                if !motionDirLocked && (abs(dxC) > 0.0005 || abs(dyC) > 0.0005) {
                    if bridge.liveMotionAmount < 0.12 {
                        if hypot(motionGrabCardX, motionGrabCardY) >= 0.08 {
                            motionDragAngle = atan2(motionGrabCardY, motionGrabCardX)
                        } else {
                            motionDragAngle = atan2(-dyC, -dxC)
                        }
                        motionDragSide = 1.0
                    }
                    motionDirLocked = true
                }
                let delta = (-dxC * cos(motionDragAngle) * motionDragSide - dyC * sin(motionDragAngle)) * 2.2
                bridge.scrubMotion(
                    amount: max(0, min(1, bridge.liveMotionAmount + delta)),
                    angle: motionDragAngle,
                    side: motionDragSide,
                    live: true
                )
            case .open:
                let delta = bridge.liveMotionAmount < 0.50
                    ? (dx / minDim * 1.8 + dy / minDim * 0.3)
                    : (dx / minDim * 0.5 + dy / minDim * 1.8)
                bridge.scrubMotion(amount: max(0, min(1, bridge.liveMotionAmount + delta)), live: true)
            case .tear:
                let delta = dx / minDim * 1.6 + dy / minDim * 0.9
                bridge.scrubMotion(amount: max(0, min(1, bridge.liveMotionAmount + delta)), live: true)
            case .swing:
                let delta = dx / minDim * 2.2
                bridge.scrubMotion(amount: max(-1, min(1, bridge.liveMotionAmount + delta)), live: true)
            case .shaker:
                let delta = dx / minDim * 2.6
                bridge.scrubMotion(amount: max(-1, min(1, bridge.liveMotionAmount + delta)), live: true)
            }
        case .compare:
            bridge.setCompareTiltLive(bridge.liveCompareTiltDeg - dy / h * 110.0)
        }
    }

    public override var acceptsFirstResponder: Bool { true }

    public override func keyDown(with event: NSEvent) {
        guard let bridge, bridge.state.viewMode == .flat else {
            super.keyDown(with: event)
            return
        }
        let step: Double = event.modifierFlags.contains(.shift) ? 10.0 : 1.0
        switch event.keyCode {
        case 123: bridge.notifyStageInteraction(); bridge.nudgeArtworkPixels(dxPx: -step, dyPx: 0) // Left
        case 124: bridge.notifyStageInteraction(); bridge.nudgeArtworkPixels(dxPx: step, dyPx: 0)  // Right
        case 125: bridge.notifyStageInteraction(); bridge.nudgeArtworkPixels(dxPx: 0, dyPx: step)  // Down
        case 126: bridge.notifyStageInteraction(); bridge.nudgeArtworkPixels(dxPx: 0, dyPx: -step) // Up
        default: super.keyDown(with: event)
        }
    }

    public override func mouseUp(with event: NSEvent) {
        isDragging = false
        lastDragPoint = nil
        guard let bridge else { return }
        if bridge.state.viewMode == .flat {
            bridge.commitGesture()
            return
        }
        if bridge.state.viewMode == .mockup3d {
            let stale = (event.timestamp - lastDragTimestamp) > 0.08
            if stale || (abs(yawVelocity) < 0.12 && abs(pitchVelocity) < 0.12) {
                yawVelocity = 0
                pitchVelocity = 0
                bridge.commitLiveStageInteraction()
            } else {
                yawVelocity = max(-10, min(10, yawVelocity))
                pitchVelocity = max(-6, min(6, pitchVelocity))
                displayLink?.isPaused = false
            }
            return
        }
        if bridge.state.viewMode == .motion {
            bridge.setMotionDragging(false)
            if bridge.isMotionActive {
                displayLink?.isPaused = false
            } else {
                bridge.commitLiveStageInteraction()
            }
            return
        }
        bridge.commitLiveStageInteraction()
    }

    public override func scrollWheel(with event: NSEvent) {
        guard let bridge else { return }
        let factor = exp(Double(event.scrollingDeltaY) * 0.01)
        let isDiscreteWheel = event.phase == [] && event.momentumPhase == []
        let isPhaseEnd = event.phase == .ended || event.phase == .cancelled
        let isMomentumEnd = event.momentumPhase == .ended || event.momentumPhase == .cancelled
        let shouldCommit = isDiscreteWheel || isPhaseEnd || isMomentumEnd
        switch bridge.state.viewMode {
        case .flat:
            bridge.notifyStageInteraction()
            bridge.zoomArtwork(factor: factor)
            if shouldCommit {
                bridge.commitGesture()
            }
        case .mockup3d:
            yawVelocity = 0
            pitchVelocity = 0
            bridge.cancelCameraTransition()
            if bridge.liveTurntablePlaying {
                bridge.setTurntablePlaying(false)
            }
            bridge.notifyStageInteraction()
            bridge.setCamera(
                yawRad: bridge.liveCameraYaw,
                pitchRad: bridge.liveCameraPitch,
                zoom: bridge.liveZoom * Float(factor),
                live: !shouldCommit
            )
            if shouldCommit {
                bridge.commitLiveStageInteraction()
            }
        case .showcase, .booth:
            bridge.notifyStageInteraction()
            bridge.setCamera(
                yawRad: bridge.liveCameraYaw,
                pitchRad: bridge.liveCameraPitch,
                zoom: bridge.liveZoom * Float(factor),
                live: !shouldCommit
            )
            if shouldCommit {
                bridge.commitLiveStageInteraction()
            }
        case .compare, .motion:
            return
        }
    }

    public override func magnify(with event: NSEvent) {
        guard let bridge else { return }
        let factor = max(0.5, min(2.0, 1.0 + Double(event.magnification)))
        let isEnded = event.phase == .ended || event.phase == .cancelled
        switch bridge.state.viewMode {
        case .flat:
            if event.phase == .began {
                bridge.notifyStageInteraction()
            }
            bridge.zoomArtwork(factor: factor)
            if isEnded {
                bridge.commitGesture()
            }
        case .mockup3d:
            if event.phase == .began || bridge.hasActiveCameraTransition || bridge.liveTurntablePlaying {
                yawVelocity = 0
                pitchVelocity = 0
                bridge.cancelCameraTransition()
                if bridge.liveTurntablePlaying {
                    bridge.setTurntablePlaying(false)
                }
                bridge.notifyStageInteraction()
            }
            bridge.setCamera(
                yawRad: bridge.liveCameraYaw,
                pitchRad: bridge.liveCameraPitch,
                zoom: bridge.liveZoom * Float(factor),
                live: !isEnded
            )
            if isEnded {
                bridge.commitLiveStageInteraction()
            }
        case .showcase, .booth:
            if event.phase == .began {
                bridge.notifyStageInteraction()
            }
            bridge.setCamera(
                yawRad: bridge.liveCameraYaw,
                pitchRad: bridge.liveCameraPitch,
                zoom: bridge.liveZoom * Float(factor),
                live: !isEnded
            )
            if isEnded {
                bridge.commitLiveStageInteraction()
            }
        case .compare, .motion:
            return
        }
    }

    public override func rotate(with event: NSEvent) {
        guard let bridge, bridge.state.viewMode == .flat else { return }
        if event.phase == .began {
            bridge.notifyStageInteraction()
        }
        bridge.rotateArtwork(deltaDeg: -Double(event.rotation))
        if event.phase == .ended || event.phase == .cancelled {
            bridge.commitGesture()
        }
    }
}

public struct MetalStageView: NSViewRepresentable {
    public let bridge: MerchEngineBridge

    public init(bridge: MerchEngineBridge) {
        self.bridge = bridge
    }

    public func makeNSView(context: Context) -> MerchMetalNSView {
        MerchMetalNSView(bridge: bridge)
    }

    public func updateNSView(_ nsView: MerchMetalNSView, context: Context) {
        nsView.syncThemeAndRequestFrame()
    }

    public static func dismantleNSView(_ nsView: MerchMetalNSView, coordinator: ()) {
        nsView.detachIfNeeded()
    }
}

#else
import UIKit

/// Native UIKit `UIView` backed by a triple-buffered `CAMetalLayer` with 120Hz ProMotion
/// `CADisplayLink` coalescing and pause-when-idle power efficiency.
@MainActor
public final class MerchMetalUIView: UIView {
    public override class var layerClass: AnyClass { CAMetalLayer.self }
    private var metalLayer: CAMetalLayer { layer as! CAMetalLayer }
    private weak var bridge: MerchEngineBridge?
    private var attached = false
    private var displayLink: CADisplayLink?
    private var frameDirty = false
    private var lastRenderedTheme: MerchTheme?
    private var lastTimestamp: CFTimeInterval = 0
    private var notifiedInteractionThisDrag = false
    private var wasMotionActive = false
    private var motionGrabCardX: Double = 0
    private var motionGrabCardY: Double = 0
    private var motionDirLocked = false
    private var motionDragAngle: Double = 0.72
    private var motionDragSide: Double = 1.0

    public init(bridge: MerchEngineBridge) {
        self.bridge = bridge
        super.init(frame: .zero)
        metalLayer.device = MTLCreateSystemDefaultDevice()
        metalLayer.pixelFormat = .bgra8Unorm_srgb
        metalLayer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
        metalLayer.framebufferOnly = true
        metalLayer.isOpaque = true
        metalLayer.maximumDrawableCount = 3
        setupGestures()
        bridge.needsRedraw = { [weak self] in
            self?.requestFrame()
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    private func setupGestures() {
        let pan = UIPanGestureRecognizer(target: self, action: #selector(handlePan(_:)))
        let pinch = UIPinchGestureRecognizer(target: self, action: #selector(handlePinch(_:)))
        let rotate = UIRotationGestureRecognizer(target: self, action: #selector(handleRotate(_:)))
        addGestureRecognizer(pan)
        addGestureRecognizer(pinch)
        addGestureRecognizer(rotate)
    }

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil {
            attachIfNeeded()
            startDisplayLink()
            requestFrame()
        } else {
            stopDisplayLink()
            detachIfNeeded()
        }
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        let scale = min(window?.screen.scale ?? traitCollection.displayScale, 2.0)
        metalLayer.contentsScale = scale
        let pw = max(1, UInt32((bounds.width * scale).rounded()))
        let ph = max(1, UInt32((bounds.height * scale).rounded()))
        metalLayer.drawableSize = CGSize(width: CGFloat(pw), height: CGFloat(ph))
        if attached {
            bridge?.resizeViewport(pixelWidth: pw, pixelHeight: ph)
        } else if window != nil && bounds.width > 1 && bounds.height > 1 {
            attachIfNeeded()
        }
        renderNow()
    }

    public func ensureAttachedAndRender() {
        if window != nil && !attached && bounds.width > 1 && bounds.height > 1 {
            attachIfNeeded()
            renderNow()
            return
        }
        requestFrame()
    }

    private func attachIfNeeded() {
        guard !attached, window != nil, bounds.width > 1, bounds.height > 1, let bridge else { return }
        let scale = min(window?.screen.scale ?? traitCollection.displayScale, 2.0)
        metalLayer.contentsScale = scale
        let pw = max(1, UInt32((bounds.width * scale).rounded()))
        let ph = max(1, UInt32((bounds.height * scale).rounded()))
        metalLayer.drawableSize = CGSize(width: CGFloat(pw), height: CGFloat(ph))
        let ptr = Unmanaged.passUnretained(metalLayer).toOpaque()
        attached = bridge.attachMetalLayer(ptr, pixelWidth: pw, pixelHeight: ph)
        metalStageLog.notice("iOS attach bounds=\(self.bounds.width, privacy: .public)x\(self.bounds.height, privacy: .public) scale=\(scale, privacy: .public) px=\(pw, privacy: .public)x\(ph, privacy: .public) attached=\(self.attached, privacy: .public) presentedFrames=\(bridge.presentedFrames, privacy: .public)")
    }

    public func detachIfNeeded() {
        stopDisplayLink()
        guard attached else { return }
        attached = false
        bridge?.detachSurface()
    }

    public func renderNow() {
        guard attached else { return }
        frameDirty = false
        lastRenderedTheme = bridge?.state.theme
        _ = bridge?.renderFrame()
    }

    /// Synchronously redraws when the theme changed to avoid a 1-frame glass/Metal mismatch.
    public func syncThemeAndRequestFrame() {
        if attached, bridge?.state.theme != lastRenderedTheme {
            renderNow()
        } else {
            requestFrame()
        }
    }

    public func requestFrame() {
        frameDirty = true
        displayLink?.isPaused = false
    }

    private var needsContinuousLoop: Bool {
        guard let bridge else { return false }
        if bridge.state.viewMode == .motion && (bridge.state.motionPlaying || bridge.isMotionActive) {
            return true
        }
        if bridge.state.viewMode == .mockup3d && (bridge.hasActiveCameraTransition || bridge.liveTurntablePlaying) {
            return true
        }
        return false
    }

    private func startDisplayLink() {
        stopDisplayLink()
        let link = CADisplayLink(target: self, selector: #selector(onTick(_:)))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
        link.add(to: .main, forMode: .common)
        link.isPaused = !(frameDirty || needsContinuousLoop)
        displayLink = link
    }

    private func stopDisplayLink() {
        displayLink?.invalidate()
        displayLink = nil
        lastTimestamp = 0
    }

    @objc private func onTick(_ link: CADisplayLink) {
        guard let bridge, attached else {
            link.isPaused = true
            return
        }
        let dt = lastTimestamp > 0 ? min(0.1, link.timestamp - lastTimestamp) : 1.0 / 60.0
        lastTimestamp = link.timestamp
        if bridge.state.viewMode == .motion {
            if bridge.state.motionPlaying || bridge.isMotionActive {
                bridge.tickMotion(dtSecs: dt)
                wasMotionActive = true
            } else if wasMotionActive {
                wasMotionActive = false
                bridge.commitLiveStageInteraction()
            }
        } else if bridge.state.viewMode == .mockup3d {
            if bridge.hasActiveCameraTransition {
                bridge.stepCameraTransition(dtSecs: dt)
            } else if bridge.liveTurntablePlaying {
                bridge.tickTurntable(dtSecs: dt)
            }
        }
        if frameDirty {
            frameDirty = false
            _ = bridge.renderFrame()
        }
        if !frameDirty && !needsContinuousLoop {
            link.isPaused = true
        }
    }

    @objc private func handlePan(_ gr: UIPanGestureRecognizer) {
        guard let bridge else { return }
        if gr.state == .began {
            notifiedInteractionThisDrag = false
            bridge.cancelCameraTransition()
            if bridge.state.viewMode == .mockup3d && bridge.liveTurntablePlaying {
                bridge.setTurntablePlaying(false)
            }
            if bridge.state.viewMode == .motion {
                bridge.setMotionDragging(true)
                wasMotionActive = true
                displayLink?.isPaused = false
            }
            let pt = gr.location(in: self)
            let bw = max(1.0, Double(bounds.width))
            let bh = max(1.0, Double(bounds.height))
            let minDim = max(1.0, min(bw, bh))
            let gx = (Double(pt.x) - bw * 0.5) / minDim
            let gy = (Double(pt.y) - bh * 0.5) / minDim
            let c = cos(-0.05)
            let s = sin(-0.05)
            motionGrabCardX = gx * c - gy * s
            motionGrabCardY = gx * s + gy * c
            motionDirLocked = false
            motionDragAngle = bridge.liveMotionAngle
            motionDragSide = bridge.liveMotionSide
        }
        let t = gr.translation(in: self)
        gr.setTranslation(.zero, in: self)
        let w = max(1.0, Double(bounds.width))
        let h = max(1.0, Double(bounds.height))
        if !notifiedInteractionThisDrag {
            notifiedInteractionThisDrag = true
            bridge.notifyStageInteraction()
        }
        switch bridge.state.viewMode {
        case .flat:
            bridge.panArtwork(dxFrac: Double(t.x) / w * 1.4, dyFrac: Double(t.y) / h * 1.4)
            if gr.state == .ended || gr.state == .cancelled {
                bridge.commitGesture()
            }
        case .mockup3d:
            bridge.setCamera(
                yawRad: bridge.liveCameraYaw + Float(Double(t.x) / w * 3.4),
                pitchRad: bridge.liveCameraPitch + Float(Double(t.y) / h * 2.4),
                zoom: bridge.liveZoom,
                live: true
            )
            if gr.state == .ended || gr.state == .cancelled {
                bridge.commitLiveStageInteraction()
            }
        case .showcase, .booth:
            bridge.setStylingYawLive(bridge.liveStylingYaw + Double(t.x) / w * 90.0)
            if gr.state == .ended || gr.state == .cancelled {
                bridge.commitLiveStageInteraction()
            }
        case .motion:
            let dx = Double(t.x)
            let dy = Double(t.y)
            let minDim = max(1.0, min(w, h))
            switch bridge.state.motion.action {
            case .peel:
                let c = cos(-0.05)
                let s = sin(-0.05)
                let dxC = (dx * c - dy * s) / minDim
                let dyC = (dx * s + dy * c) / minDim
                if !motionDirLocked && (abs(dxC) > 0.0005 || abs(dyC) > 0.0005) {
                    if bridge.liveMotionAmount < 0.12 {
                        if hypot(motionGrabCardX, motionGrabCardY) >= 0.08 {
                            motionDragAngle = atan2(motionGrabCardY, motionGrabCardX)
                        } else {
                            motionDragAngle = atan2(-dyC, -dxC)
                        }
                        motionDragSide = 1.0
                    }
                    motionDirLocked = true
                }
                let delta = (-dxC * cos(motionDragAngle) * motionDragSide - dyC * sin(motionDragAngle)) * 2.2
                bridge.scrubMotion(
                    amount: max(0, min(1, bridge.liveMotionAmount + delta)),
                    angle: motionDragAngle,
                    side: motionDragSide,
                    live: true
                )
            case .open:
                let delta = bridge.liveMotionAmount < 0.50
                    ? (dx / minDim * 1.8 + dy / minDim * 0.3)
                    : (dx / minDim * 0.5 + dy / minDim * 1.8)
                bridge.scrubMotion(amount: max(0, min(1, bridge.liveMotionAmount + delta)), live: true)
            case .tear:
                let delta = dx / minDim * 1.6 + dy / minDim * 0.9
                bridge.scrubMotion(amount: max(0, min(1, bridge.liveMotionAmount + delta)), live: true)
            case .swing:
                let delta = dx / minDim * 2.2
                bridge.scrubMotion(amount: max(-1, min(1, bridge.liveMotionAmount + delta)), live: true)
            case .shaker:
                let delta = dx / minDim * 2.6
                bridge.scrubMotion(amount: max(-1, min(1, bridge.liveMotionAmount + delta)), live: true)
            }
            if gr.state == .ended || gr.state == .cancelled {
                bridge.setMotionDragging(false)
                if bridge.isMotionActive {
                    displayLink?.isPaused = false
                } else {
                    bridge.commitLiveStageInteraction()
                }
            }
        case .compare:
            bridge.setCompareTiltLive(bridge.liveCompareTiltDeg + Double(t.y) / h * 110.0)
            if gr.state == .ended || gr.state == .cancelled {
                bridge.commitLiveStageInteraction()
            }
        }
    }

    @objc private func handlePinch(_ gr: UIPinchGestureRecognizer) {
        guard let bridge else { return }
        bridge.notifyStageInteraction()
        let factor = Double(gr.scale)
        gr.scale = 1.0
        if bridge.state.viewMode == .flat {
            bridge.zoomArtwork(factor: factor)
            if gr.state == .ended || gr.state == .cancelled {
                bridge.commitGesture()
            }
        } else {
            bridge.setCamera(
                yawRad: bridge.liveCameraYaw,
                pitchRad: bridge.liveCameraPitch,
                zoom: bridge.liveZoom * Float(factor),
                live: true
            )
            if gr.state == .ended || gr.state == .cancelled {
                bridge.commitLiveStageInteraction()
            }
        }
    }

    @objc private func handleRotate(_ gr: UIRotationGestureRecognizer) {
        guard let bridge, bridge.state.viewMode == .flat else { return }
        bridge.notifyStageInteraction()
        bridge.rotateArtwork(deltaDeg: Double(gr.rotation) * 180.0 / .pi)
        gr.rotation = 0
        if gr.state == .ended || gr.state == .cancelled {
            bridge.commitGesture()
        }
    }
}

public struct MetalStageView: UIViewRepresentable {
    public let bridge: MerchEngineBridge

    public init(bridge: MerchEngineBridge) {
        self.bridge = bridge
    }

    public func makeUIView(context: Context) -> MerchMetalUIView {
        MerchMetalUIView(bridge: bridge)
    }

    public func updateUIView(_ uiView: MerchMetalUIView, context: Context) {
        uiView.ensureAttachedAndRender()
    }

    public static func dismantleUIView(_ uiView: MerchMetalUIView, coordinator: ()) {
        uiView.detachIfNeeded()
    }
}
#endif
