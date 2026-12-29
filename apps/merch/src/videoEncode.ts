export interface Movie {
  file: File
  sound: boolean
}

export interface VideoJob {
  canvas: HTMLCanvasElement
  draw: (time: number) => void
  duration: number
  fps: number
  baseName: string
  demo: boolean
  audioBuffer?: () => AudioBuffer
  progress: (fraction: number) => void
  signal: AbortSignal
}

const unavailable = '当前浏览器无法导出视频。请用新版 Safari 或 Chrome 打开工坊，或在同人摊位导出展示图。'
const unsupported = '视频编码失败，请关闭其他预览后重试，或换用支持视频导出的浏览器。'

function buildMovie(baseName: string, parts: BlobPart[], mp4: boolean, sound: boolean): Movie {
  const ext = mp4 ? 'mp4' : 'webm'
  const file = new File(parts, `${baseName}.${ext}`, { type: `video/${ext}` })
  if (!file.size)
    throw new Error(unsupported)
  return { file, sound }
}

/** Feed the encoder at fixed timestamps, respecting backpressure. */
async function encodeWebCodecs(job: VideoJob): Promise<Movie | undefined> {
  const { canvas, progress, signal, draw, duration, fps, baseName, demo, audioBuffer } = job
  const { AudioBufferSource, BufferTarget, CanvasSource, Mp4OutputFormat, Output, Quality, WebMOutputFormat, canEncodeAudio, canEncodeVideo } = await import('mediabunny')
  const quality = new Quality({ bitrate: 7_500_000 })
  const audio = { numberOfChannels: 1, sampleRate: 48000, quality: new Quality({ bitrate: 96000 }) }

  for (const codec of ['avc', 'vp9', 'vp8'] as const) {
    signal.throwIfAborted()
    if (!await canEncodeVideo(codec, { width: canvas.width, height: canvas.height, frameRate: fps, quality }).catch(() => false))
      continue
    const mp4 = codec === 'avc'
    const target = new BufferTarget()
    const format = mp4 ? new Mp4OutputFormat({ fastStart: 'in-memory' }) : new WebMOutputFormat()
    const output = new Output({ target, format })
    const video = new CanvasSource(canvas, { codec, quality, keyFrameInterval: 1 })
    output.addVideoTrack(video, { frameRate: fps })
    const audioCodec = mp4 ? 'aac' : 'opus'
    const track = audioBuffer && await canEncodeAudio(audioCodec, audio).catch(() => false)
      ? new AudioBufferSource({ codec: audioCodec, quality: audio.quality })
      : undefined
    if (track)
      output.addAudioTrack(track)
    if (demo) {
      output.setMetadataTags({
        artist: 'Ai_Floverse',
        description: 'Xiao Yun illustration commissioned by YunYouJun. Adapted for a merchandise preview. https://github.com/YunYouJun/yun',
        comment: 'Adapted from https://github.com/YunYouJun/yun by Ai_Floverse. CC BY-NC-SA 4.0 https://creativecommons.org/licenses/by-nc-sa/4.0/',
      })
    }
    try {
      await output.start()
      if (track && audioBuffer) {
        await track.add(audioBuffer())
        track.close()
      }
      const count = Math.max(1, Math.round(duration * fps))
      let last = performance.now()
      for (let i = 0; i < count; i++) {
        signal.throwIfAborted()
        draw(i / fps)
        await video.add(i / fps, 1 / fps)
        // Fast encoders may resolve synchronously. Give progress and cancel a chance to paint.
        if (performance.now() - last > 44) {
          progress(i / count)
          await new Promise(resolve => setTimeout(resolve, 0))
          last = performance.now()
        }
      }
      video.close()
      signal.throwIfAborted()
      await output.finalize()
      if (target.buffer?.byteLength)
        return buildMovie(baseName, [target.buffer], mp4, !!track)
    }
    catch {
      signal.throwIfAborted()
      // Some hardware advertises a codec it cannot start at this resolution.
    }
    finally {
      if (output.state === 'started' || output.state === 'pending')
        await output.cancel().catch(() => {})
    }
  }
}

/** Older browsers can still record just the render canvas, without screen or microphone permissions. */
async function recordCanvas(job: VideoJob): Promise<Movie> {
  const { canvas, progress, signal, draw, duration, fps, baseName } = job
  if (typeof MediaRecorder === 'undefined' || !canvas.captureStream)
    throw new Error(unavailable)
  const type = ['video/mp4;codecs=avc1.42E028', 'video/mp4', 'video/webm;codecs=vp8', 'video/webm']
    .find(t => MediaRecorder.isTypeSupported(t))
  if (!type)
    throw new Error(unavailable)
  signal.throwIfAborted()
  const stream = canvas.captureStream(fps)
  let frame = 0
  try {
    const recorder = new MediaRecorder(stream, { mimeType: type, videoBitsPerSecond: 7_500_000 })
    const parts: Blob[] = []
    const result = await new Promise<Movie>((resolve, reject) => {
      function stop(): void {
        cancelAnimationFrame(frame)
        signal.removeEventListener('abort', stop)
        document.removeEventListener('visibilitychange', hide)
        if (recorder.state !== 'inactive')
          recorder.stop()
      }
      function hide(): void {
        if (document.hidden) {
          reject(new Error('录制已中断，请保持工坊在前台并重新导出。'))
          stop()
        }
      }
      recorder.ondataavailable = (e) => {
        if (e.data.size)
          parts.push(e.data)
      }
      recorder.onerror = () => {
        reject(new Error(unsupported))
        stop()
      }
      recorder.onstop = () => {
        stop()
        if (signal.aborted)
          reject(signal.reason)
        else if (!parts.length)
          reject(new Error(unsupported))
        else
          resolve(buildMovie(baseName, parts, (parts[0]!.type || recorder.mimeType || type).startsWith('video/mp4'), false))
      }
      draw(0)
      recorder.start()
      signal.addEventListener('abort', stop, { once: true })
      document.addEventListener('visibilitychange', hide)
      if (document.hidden) {
        hide()
        return
      }
      const start = performance.now()
      function tick(now: number): void {
        const time = Math.min(duration, Math.max(0, (now - start) / 1000))
        try {
          draw(time)
          progress(time / duration)
          if (time < duration)
            frame = requestAnimationFrame(tick)
          else
            stop()
        }
        catch (error) {
          reject(error)
          stop()
        }
      }
      frame = requestAnimationFrame(tick)
    })
    return result
  }
  finally {
    stream.getTracks().forEach(track => track.stop())
  }
}

export async function encodeCanvasVideo(
  createJob: (scale: number) => VideoJob & { dispose: () => void },
): Promise<Movie> {
  if (typeof VideoEncoder !== 'undefined' && typeof VideoFrame !== 'undefined') {
    const job = createJob(1)
    try {
      const result = await encodeWebCodecs(job)
      if (result)
        return result
    }
    catch {
      job.signal.throwIfAborted()
      // A blocked codec module or partial WebCodecs implementation can still record the canvas.
    }
    finally {
      job.dispose()
    }
  }
  const job = createJob(2 / 3)
  job.progress(0)
  try {
    return await recordCanvas(job)
  }
  finally {
    job.dispose()
  }
}
