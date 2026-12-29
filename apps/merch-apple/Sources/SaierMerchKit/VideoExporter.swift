import AVFoundation
import CoreMedia
import CoreVideo
import Foundation

/// Native hardware H.264 MP4 exporter driven by `saier-merch-render` offscreen frames,
/// with optional 48 kHz mono AAC soundtrack synthesized by `saier-merch-core::audio`.
/// Works identically on macOS, iPadOS, and iOS via `AVAssetWriter` / VideoToolbox.
@MainActor
public enum MerchVideoExporter {
    public static func exportMotionMP4(
        bridge: MerchEngineBridge,
        to url: URL,
        shape: MerchVideoShape,
        durationSeconds: Double = 6.0,
        fps: Int = 30,
        includeAudio: Bool = false,
        onProgress: ((Double) -> Void)? = nil
    ) async throws {
        let (width, height) = shape.dimensions
        let totalFrames = max(1, Int((durationSeconds * Double(fps)).rounded()))
        let audioSamples: [Float] = includeAudio ? bridge.synthesizeSoundtrackPCM() : []
        try await exportFramesMP4(
            to: url,
            width: width,
            height: height,
            totalFrames: totalFrames,
            durationSeconds: durationSeconds,
            fps: fps,
            audioSamples: audioSamples,
            renderFrame: { frameIdx in
                let t = Double(frameIdx) / Double(fps)
                return bridge.renderMotionFrameRGBA(
                    timeSecs: t,
                    width: UInt32(width),
                    height: UInt32(height)
                )?.0
            },
            onProgress: onProgress
        )
    }

    public static func exportTurntableMP4(
        bridge: MerchEngineBridge,
        to url: URL,
        shape: MerchVideoShape,
        durationSeconds: Double = 6.0,
        fps: Int = 30,
        onProgress: ((Double) -> Void)? = nil
    ) async throws {
        let (width, height) = shape.dimensions
        let totalFrames = max(1, Int((durationSeconds * Double(fps)).rounded()))
        try await exportFramesMP4(
            to: url,
            width: width,
            height: height,
            totalFrames: totalFrames,
            durationSeconds: durationSeconds,
            fps: fps,
            audioSamples: [],
            renderFrame: { frameIdx in
                let phase = Double(frameIdx) / Double(totalFrames)
                return bridge.renderTurntableFrameRGBA(
                    phase: phase,
                    width: UInt32(width),
                    height: UInt32(height)
                )
            },
            onProgress: onProgress
        )
    }

    private static func exportFramesMP4(
        to url: URL,
        width: Int,
        height: Int,
        totalFrames: Int,
        durationSeconds: Double,
        fps: Int,
        audioSamples: [Float],
        renderFrame: @MainActor (Int) -> Data?,
        onProgress: ((Double) -> Void)?
    ) async throws {
        let fm = FileManager.default
        if fm.fileExists(atPath: url.path) {
            try fm.removeItem(at: url)
        }

        let writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
        let videoSettings: [String: Any] = [
            AVVideoCodecKey: AVVideoCodecType.h264,
            AVVideoWidthKey: width,
            AVVideoHeightKey: height,
        ]
        let videoInput = AVAssetWriterInput(mediaType: .video, outputSettings: videoSettings)
        videoInput.expectsMediaDataInRealTime = false

        let attrs: [String: Any] = [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
            kCVPixelBufferWidthKey as String: width,
            kCVPixelBufferHeightKey as String: height,
        ]
        let adaptor = AVAssetWriterInputPixelBufferAdaptor(
            assetWriterInput: videoInput,
            sourcePixelBufferAttributes: attrs
        )
        writer.add(videoInput)

        let audioInput: AVAssetWriterInput?
        if !audioSamples.isEmpty {
            let aSettings: [String: Any] = [
                AVFormatIDKey: kAudioFormatMPEG4AAC,
                AVSampleRateKey: 48_000,
                AVNumberOfChannelsKey: 1,
                AVEncoderBitRateKey: 128_000,
            ]
            let aInput = AVAssetWriterInput(mediaType: .audio, outputSettings: aSettings)
            aInput.expectsMediaDataInRealTime = false
            if writer.canAdd(aInput) {
                writer.add(aInput)
                audioInput = aInput
            } else {
                audioInput = nil
            }
        } else {
            audioInput = nil
        }

        writer.startWriting()
        writer.startSession(atSourceTime: .zero)

        for frameIdx in 0..<totalFrames {
            while !videoInput.isReadyForMoreMediaData {
                try await Task.sleep(nanoseconds: 2_000_000)
            }
            guard let rgba = renderFrame(frameIdx) else {
                throw NSError(domain: "SaierMerchVideo", code: 1, userInfo: [NSLocalizedDescriptionKey: "离屏帧渲染失败。"])
            }

            var pbOpt: CVPixelBuffer?
            CVPixelBufferCreate(
                kCFAllocatorDefault,
                width,
                height,
                kCVPixelFormatType_32BGRA,
                attrs as CFDictionary,
                &pbOpt
            )
            guard let pb = pbOpt else {
                throw NSError(domain: "SaierMerchVideo", code: 2, userInfo: [NSLocalizedDescriptionKey: "无法分配视频帧缓冲。"])
            }

            CVPixelBufferLockBaseAddress(pb, [])
            if let dstBase = CVPixelBufferGetBaseAddress(pb)?.assumingMemoryBound(to: UInt8.self) {
                let dstStride = CVPixelBufferGetBytesPerRow(pb)
                rgba.withUnsafeBytes { raw in
                    guard let src = raw.bindMemory(to: UInt8.self).baseAddress else { return }
                    let srcStride = width * 4
                    for y in 0..<height {
                        let sRow = src.advanced(by: y * srcStride)
                        let dRow = dstBase.advanced(by: y * dstStride)
                        for x in 0..<width {
                            let sx = x * 4
                            dRow[sx] = sRow[sx + 2]
                            dRow[sx + 1] = sRow[sx + 1]
                            dRow[sx + 2] = sRow[sx]
                            dRow[sx + 3] = sRow[sx + 3]
                        }
                    }
                }
            }
            CVPixelBufferUnlockBaseAddress(pb, [])

            let pts = CMTime(value: Int64(frameIdx), timescale: Int32(fps))
            adaptor.append(pb, withPresentationTime: pts)
            onProgress?(Double(frameIdx + 1) / Double(totalFrames))
        }
        videoInput.markAsFinished()

        if let audioInput {
            let sampleRate = 48_000
            let targetSamples = min(audioSamples.count, Int((durationSeconds * Double(sampleRate)).rounded()))
            let chunkSize = 4096
            let asbd = AudioStreamBasicDescription(
                mSampleRate: Double(sampleRate),
                mFormatID: kAudioFormatLinearPCM,
                mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
                mBytesPerPacket: 4,
                mFramesPerPacket: 1,
                mBytesPerFrame: 4,
                mChannelsPerFrame: 1,
                mBitsPerChannel: 32,
                mReserved: 0
            )
            var fmtOpt: CMAudioFormatDescription?
            var asbdCopy = asbd
            CMAudioFormatDescriptionCreate(
                allocator: kCFAllocatorDefault,
                asbd: &asbdCopy,
                layoutSize: 0,
                layout: nil,
                magicCookieSize: 0,
                magicCookie: nil,
                extensions: nil,
                formatDescriptionOut: &fmtOpt
            )

            if let fmt = fmtOpt {
                var offset = 0
                while offset < targetSamples {
                    while !audioInput.isReadyForMoreMediaData {
                        try await Task.sleep(nanoseconds: 2_000_000)
                    }
                    let count = min(chunkSize, targetSamples - offset)
                    let byteCount = count * 4
                    var blockOpt: CMBlockBuffer?
                    CMBlockBufferCreateWithMemoryBlock(
                        allocator: kCFAllocatorDefault,
                        memoryBlock: nil,
                        blockLength: byteCount,
                        blockAllocator: kCFAllocatorDefault,
                        customBlockSource: nil,
                        offsetToData: 0,
                        dataLength: byteCount,
                        flags: 0,
                        blockBufferOut: &blockOpt
                    )
                    if let block = blockOpt {
                        audioSamples.withUnsafeBytes { raw in
                            if let base = raw.baseAddress {
                                CMBlockBufferReplaceDataBytes(
                                    with: base.advanced(by: offset * 4),
                                    blockBuffer: block,
                                    offsetIntoDestination: 0,
                                    dataLength: byteCount
                                )
                            }
                        }
                        var sampleBufOpt: CMSampleBuffer?
                        let pts = CMTime(value: Int64(offset), timescale: CMTimeScale(sampleRate))
                        CMAudioSampleBufferCreateReadyWithPacketDescriptions(
                            allocator: kCFAllocatorDefault,
                            dataBuffer: block,
                            formatDescription: fmt,
                            sampleCount: count,
                            presentationTimeStamp: pts,
                            packetDescriptions: nil,
                            sampleBufferOut: &sampleBufOpt
                        )
                        if let sampleBuf = sampleBufOpt {
                            audioInput.append(sampleBuf)
                        }
                    }
                    offset += count
                }
            }
            audioInput.markAsFinished()
        }

        await writer.finishWriting()
        if writer.status != .completed {
            throw writer.error ?? NSError(domain: "SaierMerchVideo", code: 3, userInfo: [NSLocalizedDescriptionKey: "MP4 编码未完成。"])
        }
    }
}
