using System.Runtime.InteropServices.WindowsRuntime;
using Windows.Media.Core;
using Windows.Media.MediaProperties;
using Windows.Media.Transcoding;
using Windows.Storage;
using Windows.Storage.Streams;

namespace SaierMerchWin.Services;

/// <summary>
/// Native Windows Media Foundation H.264 MP4 + optional 48 kHz mono AAC soundtrack exporter
/// driven by <c>saier-merch-render</c> offscreen frames and <c>saier-merch-core</c> procedural foley.
/// Mirrors <c>MerchVideoExporter.swift</c> on Apple platforms.
/// </summary>
internal static class MerchVideoExporter
{
    private const uint AudioSampleRate = 48_000;
    private const int AudioChunkSamples = 4_096;

    public static (uint Width, uint Height) ResolveShapeSize(string shape) => shape switch
    {
        "square" => (1080, 1080),
        "story" => (1080, 1920),
        _ => (1080, 1440),
    };

    public static double ResolveTurntableDuration(string speed) => speed switch
    {
        "slow" => 12.0,
        "fast" => 4.0,
        _ => 6.0,
    };

    public static Task ExportMotionMp4Async(
        MerchSession session,
        StorageFile destination,
        string videoShape,
        double durationSeconds = 6.0,
        int fps = 30,
        bool includeAudio = false,
        Action<double>? onProgress = null)
    {
        var (width, height) = ResolveShapeSize(videoShape);
        int totalFrames = Math.Max(1, (int)Math.Round(durationSeconds * fps));
        return ExportFramesMp4Async(
            session,
            destination,
            width,
            height,
            totalFrames,
            durationSeconds,
            fps,
            includeAudio,
            (exportSession, idx) => exportSession.RenderMotionFrameRgba(idx / (double)fps, width, height),
            onProgress);
    }

    public static Task ExportTurntableMp4Async(
        MerchSession session,
        StorageFile destination,
        string videoShape,
        string speed,
        int fps = 30,
        Action<double>? onProgress = null)
    {
        var (width, height) = ResolveShapeSize(videoShape);
        double durationSeconds = ResolveTurntableDuration(speed);
        int totalFrames = Math.Max(1, (int)Math.Round(durationSeconds * fps));
        return ExportFramesMp4Async(
            session,
            destination,
            width,
            height,
            totalFrames,
            durationSeconds,
            fps,
            includeAudio: false,
            (exportSession, idx) => exportSession.RenderTurntableFrameRgba(idx / (double)totalFrames, width, height),
            onProgress);
    }

    private static async Task ExportFramesMp4Async(
        MerchSession session,
        StorageFile destination,
        uint width,
        uint height,
        int totalFrames,
        double durationSeconds,
        int fps,
        bool includeAudio,
        Func<MerchSession, int, byte[]?> renderFrame,
        Action<double>? onProgress)
    {
        var frameDuration = TimeSpan.FromTicks(TimeSpan.TicksPerSecond / fps);
        var totalDuration = TimeSpan.FromTicks(frameDuration.Ticks * totalFrames);

        using var exportSession = session.CreateHeadlessCloneForExport();
        object exportLock = new();

        var videoProps = VideoEncodingProperties.CreateUncompressed(MediaEncodingSubtypes.Bgra8, width, height);
        videoProps.FrameRate.Numerator = (uint)fps;
        videoProps.FrameRate.Denominator = 1;
        var videoDescriptor = new VideoStreamDescriptor(videoProps);

        float[] audioPcm = includeAudio ? exportSession.SynthesizeSoundtrackPcm() : [];
        int targetAudioSamples = Math.Min(audioPcm.Length, (int)Math.Round(durationSeconds * AudioSampleRate));
        bool hasAudio = targetAudioSamples > 0;

        MediaStreamSource mss;
        AudioStreamDescriptor? audioDescriptor = null;
        if (hasAudio)
        {
            var pcmProps = AudioEncodingProperties.CreatePcm(AudioSampleRate, 1, 16);
            audioDescriptor = new AudioStreamDescriptor(pcmProps);
            mss = new MediaStreamSource(videoDescriptor, audioDescriptor);
        }
        else
        {
            mss = new MediaStreamSource(videoDescriptor);
        }

        mss.BufferTime = TimeSpan.Zero;
        mss.Duration = totalDuration;
        mss.CanSeek = false;

        int frameIndex = 0;
        int audioOffset = 0;

        mss.SampleRequested += (_, args) =>
        {
            if (audioDescriptor is not null && ReferenceEquals(args.Request.StreamDescriptor, audioDescriptor))
            {
                if (audioOffset >= targetAudioSamples)
                {
                    args.Request.Sample = null;
                    return;
                }
                int count = Math.Min(AudioChunkSamples, targetAudioSamples - audioOffset);
                var bytes = new byte[count * 2];
                for (int i = 0; i < count; i++)
                {
                    float s = Math.Clamp(audioPcm[audioOffset + i], -1.0f, 1.0f);
                    short pcm16 = (short)Math.Round(s * 32767.0f);
                    bytes[i * 2] = (byte)(pcm16 & 0xFF);
                    bytes[i * 2 + 1] = (byte)((pcm16 >> 8) & 0xFF);
                }
                var timestamp = TimeSpan.FromTicks((long)audioOffset * TimeSpan.TicksPerSecond / AudioSampleRate);
                var duration = TimeSpan.FromTicks((long)count * TimeSpan.TicksPerSecond / AudioSampleRate);
                var sample = MediaStreamSample.CreateFromBuffer(bytes.AsBuffer(), timestamp);
                sample.Duration = duration;
                args.Request.Sample = sample;
                audioOffset += count;
                return;
            }

            if (frameIndex >= totalFrames)
            {
                args.Request.Sample = null;
                return;
            }
            byte[]? rgba;
            lock (exportLock)
            {
                rgba = renderFrame(exportSession, frameIndex);
            }
            if (rgba is null || rgba.Length != width * height * 4)
            {
                args.Request.Sample = null;
                return;
            }

            // Swizzle straight RGBA8 -> BGRA8 and flip vertically for Media Foundation bottom-up DIB uncompressed input.
            int stride = (int)width * 4;
            var bgra = new byte[rgba.Length];
            for (int y = 0; y < (int)height; y++)
            {
                int srcRow = ((int)height - 1 - y) * stride;
                int dstRow = y * stride;
                for (int x = 0; x < stride; x += 4)
                {
                    bgra[dstRow + x] = rgba[srcRow + x + 2];
                    bgra[dstRow + x + 1] = rgba[srcRow + x + 1];
                    bgra[dstRow + x + 2] = rgba[srcRow + x];
                    bgra[dstRow + x + 3] = rgba[srcRow + x + 3];
                }
            }

            var vSample = MediaStreamSample.CreateFromBuffer(
                bgra.AsBuffer(),
                TimeSpan.FromTicks(frameDuration.Ticks * frameIndex));
            vSample.Duration = frameDuration;
            vSample.KeyFrame = true;
            args.Request.Sample = vSample;
            frameIndex++;
            onProgress?.Invoke(frameIndex / (double)totalFrames);
        };

        var profile = MediaEncodingProfile.CreateMp4(VideoEncodingQuality.HD1080p);
        profile.Video.Width = width;
        profile.Video.Height = height;
        profile.Video.FrameRate.Numerator = (uint)fps;
        profile.Video.FrameRate.Denominator = 1;
        profile.Audio = hasAudio
            ? AudioEncodingProperties.CreateAac(AudioSampleRate, 1, 128_000)
            : null;

        using IRandomAccessStream outStream = await destination.OpenAsync(FileAccessMode.ReadWrite);
        var transcoder = new MediaTranscoder();
        var prep = await transcoder.PrepareMediaStreamSourceTranscodeAsync(mss, outStream, profile);
        if (!prep.CanTranscode)
        {
            throw new InvalidOperationException($"Media Foundation 无法转码：{prep.FailureReason}");
        }
        await prep.TranscodeAsync();
    }
}
