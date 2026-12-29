import type { Action, Pose } from './model'
import type { ShakerClink } from './shakerPhysics'
import { fps, perform, seconds, starDrop } from './model'
import { restBeads, ShakerSim, simulateShakerAtTime } from './shakerPhysics'

const sampleRate = 48000
type Cue = 'link' | 'paper' | 'film' | 'glue' | 'snap' | 'clink'

/** Trigger on crossings, so holding the pointer still never repeats a sound. */
function crossing(action: Action, before: Pose, after: Pose): Cue | undefined {
  const a = before.amount
  const b = after.amount
  if (action === 'shaker')
    return
  if (action === 'swing') {
    if (Math.abs(after.velocity) > 0.62 && starDrop(after).touching && !starDrop(before).touching)
      return 'link'
    return
  }
  const limit = action === 'tear' ? 0.77 : action === 'open' ? 0.52 : 0.84
  if ((a < limit && b >= limit) || (action === 'peel' && a > 0.025 && b <= 0.025))
    return 'snap'
  const steps = action === 'tear' ? 33 : 21
  if (Math.floor(a * steps) === Math.floor(b * steps) || Math.min(a, b) > limit)
    return
  return action === 'peel' ? 'glue' : action === 'open' ? 'film' : 'paper'
}

function duration(cue: Cue): number {
  return cue === 'link' ? 0.19 : cue === 'clink' ? 0.14 : 0.095
}

// Short filtered noise bursts and inharmonic metal transients. No microphone or audio assets.
function writeCue(samples: Float32Array, offset: number, cue: Cue, amount: number): void {
  const metal = cue === 'link'
  const end = Math.min(samples.length - offset, Math.floor(sampleRate * duration(cue)))
  let seed = 4531 + Math.round(amount * 439)
  let low = 0
  const speed = cue === 'glue' ? 26 : cue === 'snap' ? 71 : 48
  const gain = cue === 'glue' ? 0.079 : cue === 'snap' ? 0.34 : 0.15
  // Acrylic beads rattle against acrylic: bright, short partials, louder for harder impacts.
  const level = cue === 'clink' ? 0.05 + 0.07 * Math.min(1, amount) : 0
  const tau = 2 * Math.PI
  for (let i = 0; i < end; i++) {
    const t = i / sampleRate
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
    const noise = seed / 2147483648 - 1
    low += (noise - low) * (cue === 'film' ? 0.45 : 0.16)
    const air = low + (noise - low) * (cue === 'paper' ? 0.32 : 0.09)
    let sample: number
    if (cue === 'clink') {
      sample = level * (
        Math.sin(tau * 2400 * t) * Math.exp(-48 * t)
        + 0.62 * Math.sin(tau * 5180 * t + 0.7) * Math.exp(-74 * t)
        + 0.34 * Math.sin(tau * 9400 * t + 1.9) * Math.exp(-130 * t)
        + 0.9 * (noise - low) * Math.exp(-900 * t)
      )
    }
    else if (metal) {
      sample = (Math.sin(9880 * t) + 0.48 * Math.sin(21360 * t) + 0.35 * noise) * 0.067 * Math.exp(-35 * t)
    }
    else {
      sample = air * gain * Math.exp(-speed * t)
    }
    samples[offset + i] += sample * Math.min(1, i / (cue === 'clink' ? 6 : 30), (end - i) / 60)
  }
}

/** Normalize an impact speed to a 0..1 loudness. */
function loudness(clink: ShakerClink): number {
  return Math.min(1, (clink.strength - 0.28) / 0.5 + 0.25)
}

/** Replay the same sound cues at exact film timestamps. */
export function soundtrack(action: Action): AudioBuffer {
  const buffer = new AudioBuffer({ sampleRate, length: sampleRate * seconds, numberOfChannels: 1 })
  const channel = buffer.getChannelData(0)
  if (action === 'shaker') {
    let last = -1
    for (const clink of simulateShakerAtTime(seconds).clinks) {
      // Merge near-simultaneous contacts of a settling heap into a single rattle.
      if (clink.time - last < 0.024)
        continue
      last = clink.time
      writeCue(channel, Math.round(clink.time * sampleRate), 'clink', loudness(clink))
    }
    return buffer
  }
  let previous = perform(action, 0)
  for (let i = 1; i < fps * seconds; i++) {
    const pose = perform(action, i / fps)
    const cue = crossing(action, previous, pose)
    if (cue)
      writeCue(channel, i * sampleRate / fps, cue, pose.amount)
    previous = pose
  }
  return buffer
}

export class Feedback {
  private context?: AudioContext
  /** Hand-driven shaker audio follows its own copy of the bead solver. */
  private shaker?: ShakerSim
  private clock = 0

  enable(): void {
    if (typeof AudioContext === 'undefined')
      return
    try {
      this.context ??= new AudioContext()
      void this.context.resume().catch(() => {})
    }
    catch {
      // Audio sessions can be unavailable even though exporting an offline track works.
      this.context = undefined
    }
  }

  private clinks(before: Pose, after: Pose): ShakerClink[] {
    if (after.time > 0 && after.time > before.time) {
      this.shaker = undefined
      return simulateShakerAtTime(after.time).clinks.filter(clink => clink.time > before.time)
    }
    if (after.time > 0)
      return []
    const now = performance.now()
    if (!this.shaker || now - this.clock > 250) {
      this.shaker = new ShakerSim(restBeads(), false)
      this.shaker.step(0, before.amount)
      this.clock = now
    }
    const events = this.shaker.step(Math.min(0.05, (now - this.clock) / 1000), after.amount)
    this.clock = now
    return events
  }

  play(action: Action, before: Pose, after: Pose, touch: boolean): void {
    let cue = crossing(action, before, after)
    let amount = after.amount
    if (action === 'shaker') {
      const hits = this.clinks(before, after)
      if (!hits.length)
        return
      cue = 'clink'
      amount = Math.max(...hits.map(loudness))
    }
    if (!cue)
      return
    if (touch && (cue === 'link' || cue === 'snap' || cue === 'clink'))
      navigator.vibrate?.(cue === 'clink' ? 5 : 9)
    const context = this.context
    if (!context || context.state !== 'running')
      return
    const source = context.createBufferSource()
    source.buffer = context.createBuffer(1, 9600, sampleRate)
    writeCue(source.buffer.getChannelData(0), 0, cue, amount)
    source.connect(context.destination)
    source.start()
  }

  close(): void {
    void this.context?.close().catch(() => {})
    this.context = undefined
    this.shaker = undefined
  }
}
