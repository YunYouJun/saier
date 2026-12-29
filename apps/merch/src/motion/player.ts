import type { Action, Pose } from './model'
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { Feedback } from './feedback'
import { actions, clamp, isPendulum, perform, rest, seconds, smooth, spring, springAtRest, swing, swingVelocity } from './model'

interface Drag {
  id: number
  touch: boolean
  x: number
  y: number
  start: Pose
  moved: boolean
  pause: boolean
  caught: boolean
  timeline: boolean
  tick: number
  lastY: number
  depthSpeed: number
  lastX: number
  rect: DOMRect
  velocity: number
}

/** Pointer, keyboard and automatic playback all drive one pose outside document history. */
export function usePlayer(action: () => Action, depthDirection: () => number) {
  const feedback = new Feedback()
  const sound = ref(false)
  const pose = shallowRef(rest())
  const playing = ref(false)
  // Manual gestures change the material's displacement. Playback has a distinct,
  // linear clock even when the sticker rolls back or the charm crosses zero.
  const timeline = shallowRef(false)
  const active = ref(false)
  const reduced = matchMedia('(prefers-reduced-motion: reduce)')
  const pendulum = computed(() => isPendulum(action()))
  const info = computed(() => actions.find(item => item.id === action())!)
  const value = computed(() => {
    const { amount, depth = 0 } = pose.value
    if (!depth || !depthDirection())
      return Math.round(amount * 100)
    // The stronger axis sets the sign on the bipolar slider.
    const direction = Math.abs(amount) >= Math.abs(depth) ? amount : depth
    return Math.round(Math.sign(direction) * Math.hypot(amount, depth) * 100)
  })
  const hint = computed(() => {
    if (playing.value)
      return '正在演示 · 轻点暂停'
    if (timeline.value && pose.value.time > 0 && pose.value.time < seconds)
      return '轻点继续，或拖动进度条'
    if (!pendulum.value && value.value === 100)
      return '轻点还原，或反向拖动'
    if (depthDirection())
      return '拨动立牌，松手回弹 · 可切换转视角'
    if (action() === 'open' && value.value >= 52)
      return '向下拉开包装袋'
    return `轻点播放，或${info.value.hint}`
  })
  let drag: Drag | undefined
  let frame = 0
  let swinging = false

  function mute(): void {
    sound.value = !sound.value
    if (sound.value)
      feedback.enable()
    else
      feedback.close()
  }

  function apply(next: Pose, touch = false): void {
    if (sound.value)
      feedback.play(action(), pose.value, next, touch)
    pose.value = next
  }

  function stop(): void {
    cancelAnimationFrame(frame)
    swinging = false
    playing.value = false
    active.value = false
    drag = undefined
  }

  function reset(): void {
    stop()
    timeline.value = false
    pose.value = rest()
  }

  function seek(percent: number): void {
    stop()
    timeline.value = false
    const next = clamp(percent / 100, pendulum.value ? -1 : 0, 1)
    const { amount, depth = 0 } = pose.value
    const direction = Math.abs(amount) >= Math.abs(depth) ? amount : depth
    const ratio = depthDirection() && depth ? next * Math.sign(direction) / Math.hypot(amount, depth) : 0
    apply({ ...pose.value, depth: depth * ratio, depthSpeed: 0, amount: ratio ? amount * ratio : next, velocity: 0, time: 0 })
  }

  function scrub(time: number): void {
    stop()
    timeline.value = true
    pose.value = perform(action(), clamp(time, 0, seconds), pose.value)
  }

  function play(): void {
    if (playing.value) {
      stop()
      return
    }
    stop()
    if (sound.value)
      feedback.enable()
    playing.value = true
    const direction = pose.value
    const from = timeline.value && direction.time < seconds ? direction.time : 0
    timeline.value = true
    const start = performance.now() - from * 1000
    pose.value = perform(action(), from, direction)
    function step(now: number): void {
      const time = clamp((now - start) / 1000, from, seconds)
      apply(perform(action(), time, direction))
      if (time < seconds) {
        frame = requestAnimationFrame(step)
      }
      else {
        playing.value = false
      }
    }
    frame = requestAnimationFrame(step)
  }

  function settle(goal: number, touch: boolean): void {
    timeline.value = false
    const from = { ...pose.value, time: 0 }
    const start = performance.now()
    const duration = reduced.matches ? 1 : 170 + 530 * Math.abs(from.amount - goal)
    function step(now: number): void {
      const t = clamp((now - start) / duration)
      apply({ ...from, amount: from.amount + (goal - from.amount) * smooth(t), velocity: 0 }, touch)
      if (t < 1)
        frame = requestAnimationFrame(step)
    }
    frame = requestAnimationFrame(step)
  }

  function releaseCharm(touch: boolean): void {
    if (reduced.matches)
      return
    const elastic = action() === 'shaker'
    swinging = true
    let last = performance.now()
    function tick(now: number): void {
      const next = { ...pose.value }
      const elapsed = Math.max(0, (now - last) / 1000)
      if (elastic)
        spring(next, elapsed)
      else
        swing(next, Math.min(elapsed, 0.1))
      last = now
      if (elastic ? springAtRest(next) : Math.abs(next.amount) + Math.abs(next.velocity) < 0.005) {
        swinging = false
        pose.value = rest()
        return
      }
      apply(next, touch)
      frame = requestAnimationFrame(tick)
    }
    frame = requestAnimationFrame(tick)
  }

  function start(e: PointerEvent): void {
    if (!e.isPrimary || e.button !== 0 || drag)
      return
    const pause = playing.value
    const caught = swinging
    stop()
    active.value = true
    const target = e.currentTarget as HTMLCanvasElement
    drag = {
      lastY: e.clientY,
      depthSpeed: 0,
      lastX: e.clientX,
      rect: target.getBoundingClientRect(),
      velocity: 0,
      x: e.clientX,
      y: e.clientY,
      id: e.pointerId,
      start: pose.value,
      touch: e.pointerType === 'touch',
      tick: e.timeStamp,
      moved: false,
      pause,
      caught,
      timeline: timeline.value,
    }
    target.setPointerCapture(e.pointerId)
    if (caught) {
      drag.depthSpeed = pose.value.depthSpeed ?? 0
      drag.velocity = pose.value.velocity
      frame = requestAnimationFrame(hold)
    }
  }

  function move(e: PointerEvent): void {
    if (!drag || e.pointerId !== drag.id)
      return
    const d = drag
    const { rect } = d
    const dx = (e.clientX - d.x) / rect.width
    const dy = (e.clientY - d.y) / rect.width
    if (!d.moved && Math.hypot(dx, dy) * rect.width < 4)
      return
    const next = { ...pose.value, time: 0 }
    if (!d.moved) {
      d.moved = true
      timeline.value = false
      const x = (d.x - rect.left) / rect.width - 0.5
      const y = (d.y - rect.top - rect.height * 0.46) / rect.width
      if (d.start.amount < 0.12) {
        next.side = Math.abs(x) < 0.13 ? (Math.sign(dx) || 1) : -Math.sign(x)
        next.angle = (Math.hypot(x, y) < 0.105 ? Math.atan2(-dy, -dx) : Math.atan2(y, x)) + 0.067
      }
    }
    if (pendulum.value) {
      const x = d.start.amount + dx * 4.4
      const dt = Math.min(100, e.timeStamp - d.tick)
      next.amount = clamp(x, -1, 1)
      if (depthDirection()) {
        const z = (d.start.depth ?? 0) + dy * depthDirection() * 4.4
        const radius = Math.max(1, Math.hypot(x, z))
        next.amount = x / radius
        next.depth = z / radius
        d.lastY = e.clientY
        d.depthSpeed = swingVelocity(d.depthSpeed, next.depth - (pose.value.depth ?? 0), dt)
        next.depthSpeed = d.depthSpeed
      }
      d.lastX = e.clientX
      d.velocity = swingVelocity(d.velocity, next.amount - pose.value.amount, dt)
      next.velocity = d.velocity
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(hold)
    }
    else {
      const axis = next.angle - 0.067
      let distance = -dx * Math.cos(axis) - dy * Math.sin(axis)
      if (action() !== 'peel') {
        distance = next.side * dx + dy * (action() === 'tear' ? 0.91 : d.start.amount >= 0.52 ? 1.22 : -0.35)
      }
      if (d.start.amount > 0.96)
        distance = -Math.hypot(dx, dy)
      next.amount = clamp(d.start.amount + distance * (action() === 'peel' ? 2.1 : 1.61))
    }
    d.tick = e.timeStamp
    apply(next, d.touch)
  }

  // Let the chain relax under a stationary finger without moving the grab point.
  function hold(now: number): void {
    if (!drag)
      return
    const velocity = releaseSpeed(drag, now)
    const depthSpeed = releaseSpeed(drag, now, drag.depthSpeed)
    if (velocity !== pose.value.velocity || depthSpeed !== (pose.value.depthSpeed ?? 0))
      pose.value = { ...pose.value, velocity, depthSpeed }
    if (velocity || depthSpeed)
      frame = requestAnimationFrame(hold)
  }

  function releaseSpeed(d: Drag, now: number, initial = d.velocity): number {
    const speed = initial * Math.exp(-Math.max(0, now - d.tick - 16) / 35)
    return Math.abs(speed) < 0.025 ? 0 : speed
  }

  function end(e: PointerEvent): void {
    if (!drag || e.pointerId !== drag.id)
      return
    const d = drag
    // A short flick can finish before the browser dispatches its last pointermove.
    if (pendulum.value && e.type === 'pointerup' && (e.clientX !== d.lastX || (depthDirection() && e.clientY !== d.lastY)))
      move(e)
    cancelAnimationFrame(frame)
    drag = undefined
    active.value = false
    const t = pose.value.amount
    if (e.type !== 'pointerup') {
      pose.value = d.start
      timeline.value = d.timeline
      if (d.pause)
        play()
      else if (d.caught)
        releaseCharm(d.touch)
    }
    else if (!d.moved && !d.caught) {
      if (!d.pause) {
        if (t === 1 && !pendulum.value && (!timeline.value || pose.value.time === seconds))
          settle(0, d.touch)
        else
          play()
      }
    }
    else if (pendulum.value) {
      pose.value = {
        ...pose.value,
        velocity: reduced.matches ? 0 : releaseSpeed(d, e.timeStamp),
        depthSpeed: reduced.matches ? 0 : releaseSpeed(d, e.timeStamp, d.depthSpeed),
      }
      releaseCharm(d.touch)
    }
    else if (action() === 'open' && t > 0.39 && t < 0.68) {
      settle(0.58, d.touch)
    }
    else if (t < 0.16 || t > 0.62) {
      settle(t > 0.62 ? 1 : 0, d.touch)
    }
  }

  watch(action, reset)
  onBeforeUnmount(() => {
    stop()
    feedback.close()
  })
  return { pose, sound, playing, active, value, timeline, pendulum, hint, info, start, move, end, play, seek, scrub, reset, mute }
}
