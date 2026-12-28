import Metal
import os
import QuartzCore
import SwiftUI

private let metalStageLog = Logger(subsystem: "fun.yunle.saier.merch", category: "MetalStage")

#if os(macOS)
import AppKit

/// Native AppKit `NSView` hosting a `CAMetalLayer` attached directly to `saier-merch-render`.
@MainActor
public final class MerchMetalNSView: NSView {
    private let metalLayer = CAMetalLayer()
    private weak var bridge: MerchEngineBridge?
    private var attached = false
    private var timer: Timer?
    private var lastDragPoint: NSPoint?

    public init(bridge: MerchEngineBridge) {
        self.bridge = bridge
        super.init(frame: .zero)
        wantsLayer = true
        metalLayer.device = MTLCreateSystemDefaultDevice()
        metalLayer.pixelFormat = .bgra8Unorm_srgb
        metalLayer.framebufferOnly = true
        metalLayer.isOpaque = true
        layer = metalLayer
        bridge.needsRedraw = { [weak self] in
            self?.renderNow()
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
            startMotionLoop()
        } else {
            stopMotionLoop()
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
        guard attached else { return }
        attached = false
        bridge?.detachSurface()
    }

    public func renderNow() {
        guard attached else { return }
        _ = bridge?.renderFrame()
    }

    private func startMotionLoop() {
        stopMotionLoop()
        timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 60.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, let bridge = self.bridge else { return }
                if bridge.state.viewMode == .motion && (bridge.state.motionPlaying || bridge.state.motion.action == .swing) {
                    bridge.tickMotion(dtSecs: 1.0 / 60.0)
                }
            }
        }
    }

    private func stopMotionLoop() {
        timer?.invalidate()
        timer = nil
    }

    // MARK: - Pointer & Trackpad Gestures

    public override func mouseDown(with event: NSEvent) {
        lastDragPoint = convert(event.locationInWindow, from: nil)
    }

    public override func mouseDragged(with event: NSEvent) {
        guard let bridge, let prev = lastDragPoint else { return }
        let cur = convert(event.locationInWindow, from: nil)
        let dx = Double(cur.x - prev.x)
        let dy = Double(prev.y - cur.y) // flip Y to top-down sheet space
        lastDragPoint = cur

        let w = max(1.0, Double(bounds.width))
        let h = max(1.0, Double(bounds.height))
        switch bridge.state.viewMode {
        case .flat:
            bridge.panArtwork(dxFrac: dx / w * 1.4, dyFrac: dy / h * 1.4)
        case .mockup3d:
            let nextYaw = bridge.state.cameraYaw + Float(dx / w * 3.2)
            let nextPitch = bridge.state.cameraPitch + Float(dy / h * 2.2)
            bridge.setCamera(yawRad: nextYaw, pitchRad: nextPitch, zoom: bridge.state.zoom)
        case .showcase, .booth:
            var styling = bridge.state.styling
            styling.yaw = min(45, max(-45, styling.yaw + dx / w * 90))
            bridge.setStyling(styling)
        case .motion:
            let delta = dx / w * 1.6
            if bridge.state.motion.action == .swing {
                bridge.scrubMotion(amount: max(-1, min(1, bridge.state.motionPose.amount + delta)))
            } else {
                bridge.scrubMotion(amount: max(0, min(1, bridge.state.motionPose.amount + delta)))
            }
        case .compare:
            let curTilt = Double(bridge.state.compareTiltDeg ?? 60)
            bridge.setCompareTilt(degrees: curTilt - dy / h * 110.0)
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
        case 123: bridge.nudgeArtworkPixels(dxPx: -step, dyPx: 0) // Left
        case 124: bridge.nudgeArtworkPixels(dxPx: step, dyPx: 0)  // Right
        case 125: bridge.nudgeArtworkPixels(dxPx: 0, dyPx: step)  // Down
        case 126: bridge.nudgeArtworkPixels(dxPx: 0, dyPx: -step) // Up
        default: super.keyDown(with: event)
        }
    }

    public override func mouseUp(with event: NSEvent) {
        lastDragPoint = nil
        if bridge?.state.viewMode == .flat {
            bridge?.commitGesture()
        }
    }

    public override func scrollWheel(with event: NSEvent) {
        guard let bridge else { return }
        let factor = exp(Double(event.scrollingDeltaY) * 0.01)
        if bridge.state.viewMode == .flat {
            bridge.zoomArtwork(factor: factor)
            bridge.commitGesture()
        } else {
            bridge.setCamera(
                yawRad: bridge.state.cameraYaw,
                pitchRad: bridge.state.cameraPitch,
                zoom: bridge.state.zoom * Float(factor)
            )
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
        nsView.renderNow()
    }

    public static func dismantleNSView(_ nsView: MerchMetalNSView, coordinator: ()) {
        nsView.detachIfNeeded()
    }
}

#else
import UIKit

/// Native UIKit `UIView` backed by `CAMetalLayer` with 120Hz ProMotion `CADisplayLink` support.
@MainActor
public final class MerchMetalUIView: UIView {
    public override class var layerClass: AnyClass { CAMetalLayer.self }
    private var metalLayer: CAMetalLayer { layer as! CAMetalLayer }
    private weak var bridge: MerchEngineBridge?
    private var attached = false
    private var displayLink: CADisplayLink?
    private var lastTimestamp: CFTimeInterval = 0

    public init(bridge: MerchEngineBridge) {
        self.bridge = bridge
        super.init(frame: .zero)
        metalLayer.device = MTLCreateSystemDefaultDevice()
        metalLayer.pixelFormat = .bgra8Unorm_srgb
        metalLayer.framebufferOnly = true
        metalLayer.isOpaque = true
        setupGestures()
        bridge.needsRedraw = { [weak self] in
            self?.renderNow()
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
        } else {
            stopDisplayLink()
            detachIfNeeded()
        }
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        let scale = window?.screen.scale ?? traitCollection.displayScale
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
        }
        renderNow()
    }

    private func attachIfNeeded() {
        guard !attached, window != nil, bounds.width > 1, bounds.height > 1, let bridge else { return }
        let scale = window?.screen.scale ?? traitCollection.displayScale
        metalLayer.contentsScale = scale
        let pw = max(1, UInt32((bounds.width * scale).rounded()))
        let ph = max(1, UInt32((bounds.height * scale).rounded()))
        metalLayer.drawableSize = CGSize(width: CGFloat(pw), height: CGFloat(ph))
        let ptr = Unmanaged.passUnretained(metalLayer).toOpaque()
        attached = bridge.attachMetalLayer(ptr, pixelWidth: pw, pixelHeight: ph)
        metalStageLog.notice("iOS attach bounds=\(self.bounds.width, privacy: .public)x\(self.bounds.height, privacy: .public) scale=\(scale, privacy: .public) px=\(pw, privacy: .public)x\(ph, privacy: .public) attached=\(self.attached, privacy: .public) presentedFrames=\(bridge.presentedFrames, privacy: .public)")
    }

    public func detachIfNeeded() {
        guard attached else { return }
        attached = false
        bridge?.detachSurface()
    }

    public func renderNow() {
        guard attached else { return }
        _ = bridge?.renderFrame()
    }

    private func startDisplayLink() {
        stopDisplayLink()
        let link = CADisplayLink(target: self, selector: #selector(onTick(_:)))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
        link.add(to: .main, forMode: .common)
        displayLink = link
    }

    private func stopDisplayLink() {
        displayLink?.invalidate()
        displayLink = nil
        lastTimestamp = 0
    }

    @objc private func onTick(_ link: CADisplayLink) {
        guard let bridge else { return }
        let dt = lastTimestamp > 0 ? min(0.1, link.timestamp - lastTimestamp) : 1.0 / 60.0
        lastTimestamp = link.timestamp
        if bridge.state.viewMode == .motion && (bridge.state.motionPlaying || bridge.state.motion.action == .swing) {
            bridge.tickMotion(dtSecs: dt)
        }
    }

    @objc private func handlePan(_ gr: UIPanGestureRecognizer) {
        guard let bridge else { return }
        let t = gr.translation(in: self)
        gr.setTranslation(.zero, in: self)
        let w = max(1.0, Double(bounds.width))
        let h = max(1.0, Double(bounds.height))
        switch bridge.state.viewMode {
        case .flat:
            bridge.panArtwork(dxFrac: Double(t.x) / w * 1.4, dyFrac: Double(t.y) / h * 1.4)
            if gr.state == .ended || gr.state == .cancelled {
                bridge.commitGesture()
            }
        case .mockup3d:
            bridge.setCamera(
                yawRad: bridge.state.cameraYaw + Float(Double(t.x) / w * 3.2),
                pitchRad: bridge.state.cameraPitch + Float(Double(t.y) / h * 2.2),
                zoom: bridge.state.zoom
            )
        case .showcase, .booth:
            var styling = bridge.state.styling
            styling.yaw = min(45, max(-45, styling.yaw + Double(t.x) / w * 90))
            bridge.setStyling(styling)
        case .motion:
            let delta = Double(t.x) / w * 1.6
            if bridge.state.motion.action == .swing {
                bridge.scrubMotion(amount: max(-1, min(1, bridge.state.motionPose.amount + delta)))
            } else {
                bridge.scrubMotion(amount: max(0, min(1, bridge.state.motionPose.amount + delta)))
            }
        case .compare:
            let curTilt = Double(bridge.state.compareTiltDeg ?? 60)
            bridge.setCompareTilt(degrees: curTilt + Double(t.y) / h * 110.0)
        }
    }

    @objc private func handlePinch(_ gr: UIPinchGestureRecognizer) {
        guard let bridge else { return }
        let factor = Double(gr.scale)
        gr.scale = 1.0
        if bridge.state.viewMode == .flat {
            bridge.zoomArtwork(factor: factor)
            if gr.state == .ended || gr.state == .cancelled {
                bridge.commitGesture()
            }
        } else {
            bridge.setCamera(
                yawRad: bridge.state.cameraYaw,
                pitchRad: bridge.state.cameraPitch,
                zoom: bridge.state.zoom * Float(factor)
            )
        }
    }

    @objc private func handleRotate(_ gr: UIRotationGestureRecognizer) {
        guard let bridge, bridge.state.viewMode == .flat else { return }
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
