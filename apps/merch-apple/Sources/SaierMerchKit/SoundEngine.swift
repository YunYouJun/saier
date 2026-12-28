import AVFoundation
import CSaierMerchFFI
import Foundation

/// Low-latency procedural audio player backed by `saier-merch-core::audio` (48 kHz mono `f32` PCM).
/// Disabled by default to match Web's opt-in "音效与触感默认关闭" preference.
@MainActor
public final class SoundEngine {
    public var isEnabled: Bool = false

    private var engine: AVAudioEngine?
    private var player: AVAudioPlayerNode?
    private let format = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 1)!

    public init() {}

    private func ensureRunning() -> AVAudioPlayerNode? {
        if engine == nil {
            let eng = AVAudioEngine()
            let node = AVAudioPlayerNode()
            eng.attach(node)
            eng.connect(node, to: eng.mainMixerNode, format: format)
            self.engine = eng
            self.player = node
        }
        guard let engine, let player else { return nil }
        if !engine.isRunning {
            do {
                try engine.start()
            } catch {
                return nil
            }
        }
        if !player.isPlaying {
            player.play()
        }
        return player
    }

    /// Play a discrete foley cue (`1=link, 2=paper, 3=film, 4=glue, 5=snap`) synthesized in Rust.
    public func playCue(_ cueId: Int32, amount: Double) {
        guard isEnabled, cueId > 0 else { return }
        var ptr: UnsafeMutablePointer<Float>?
        var len: Int = 0
        guard merch_synthesize_cue_pcm(cueId, amount, &ptr, &len), let ptr, len > 0 else { return }
        defer { merch_free_f32(ptr, len) }

        guard let node = ensureRunning(),
              let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(len)),
              let dst = buffer.floatChannelData?[0]
        else { return }
        buffer.frameLength = AVAudioFrameCount(len)
        dst.update(from: ptr, count: len)
        node.scheduleBuffer(buffer, at: nil, options: [], completionHandler: nil)
    }

    public func stop() {
        player?.stop()
        engine?.stop()
    }
}
