import type { Context } from '../showcase/drawing'
import type { Product } from '../showcase/product'
import type { Pose, springMount } from './model'
import type { Paper } from './paper'
import { triangulateSimplePolygon2D } from '@saier/print'
import { fill, oval } from '../showcase/drawing'

export const homeView = { yaw: -0.14, pitch: 0.38 }

// Distances are in poster units. Y points up, Z toward the viewer. The two spring
// axes are camera-relative so a rightward flick still moves right from the back.
const vertex = `#version 300 es
layout(location=0) in vec3 point;
layout(location=1) in vec3 normal;
layout(location=2) in vec2 uv;
layout(location=3) in float part;
uniform vec2 camera, pull, size;
uniform float floorY, lengthY, maxTilt;
out vec3 N;
out vec2 tex;
flat out int material;
mat2 rotate(float a) {
  return mat2(cos(a), sin(a), -sin(a), cos(a));
}
void main() {
  material = int(part);
  tex = uv;
  vec3 p = point;
  N = normal;
  p.xz = rotate(camera.x) * p.xz;
  N.xz = rotate(camera.x) * N.xz;
  if (material >= 3) {
    // Bend the spring around a circular arc, preserving its centreline length.
    float t = material == 3 ? uv.x : 1.;
    float angle = length(pull) * maxTilt;
    vec2 bend = pull / max(length(pull), .00001);
    vec3 axis = vec3(bend.y,0.,-bend.x);
    float s = sin(t * angle);
    float c = cos(t * angle);
    p = c*p + s*cross(axis,p) + (1.-c)*axis*dot(axis,p);
    N = c*N + s*cross(axis,N) + (1.-c)*axis*dot(axis,N);
    float radius = lengthY / max(angle, .0001);
    float halfSin = sin(.5 * t * angle);
    p.xz += bend * radius * 2. * halfSin * halfSin;
    p.y += angle < .0001 ? lengthY*t : radius*s;
  }
  p.y -= floorY;
  p.yz = rotate(camera.y) * p.yz;
  N.yz = rotate(camera.y) * N.yz;
  gl_Position = vec4(2. * p.xy / size, -p.z / 512., 1.);
}`

const fragment = `#version 300 es
precision highp float;
in vec3 N;
in vec2 tex;
flat in int material;
uniform sampler2D artwork;
uniform float gloss;
out vec4 color;
void main() {
  vec3 n = normalize(N);
  if(n.z < 0.) n = -n;
  vec3 light = normalize(vec3(-.42,.65,1.));
  float spec = pow(max(0.,dot(n, normalize(light + vec3(0.,0.,1.)))),32.);
  if (material == 4) {
    vec4 ink = texture(artwork,tex);
    ink.rgb = mix(vec3(.82,.91,.99), ink.rgb, ink.a);
    color = vec4(ink.rgb * (.91 + .1*n.z) + gloss*.17*spec, 1.);
  } else if (material == 6) {
    float edge = smoothstep(.43,.5,length(tex-.5));
    float gleam = .5+.5*cos(12.*n.x + 5.*n.z);
    float alpha = .28 + .25*edge + .16*gleam;
    vec3 glass = mix(vec3(.58,.71,.79), vec3(1.), gleam + spec);
    color = vec4(glass * alpha, alpha);
  } else {
    float stripe = .5 + .5*cos(10.*n.x + 5.*n.y + 2.*n.z);
    if(material == 0)
      stripe = .5 + .36*cos(8.*tex.x - 4.*tex.y) + .12*cos(80.*length(tex-.5));
    float rim = pow(1.-n.z, 2.);
    vec3 metal = mix(vec3(.25,.19,.15),vec3(1.,.98,.90), .15 + .59*stripe + .17*n.y);
    if(material == 5)
      metal = mix(vec3(.56,.68,.75),vec3(1.,.99,.98),.48 + .33*stripe + .18*n.y);
    color = vec4(metal + spec*.55 + rim*.22,1.);
  }
}`

type Mount = ReturnType<typeof springMount>

type Point = [number, number, number]

/** Build stationary hardware, wound steel and extruded print as one static vertex buffer. */
function mesh(product: Product, mount: Mount, depth: number, gap: number): { vertices: Float32Array, opaque: number } {
  const data: number[] = []
  const put = (p: Point, n: Point, part: number, u = 0, v = 0) => data.push(...p, ...n, u, v, part)
  const turn = Math.PI * 2
  function cylinder(radius: number, low: number, high: number, wall: number, cap: number): void {
    for (let i = 0; i < 96; i++) {
      const a = i * turn / 96
      const b = (i + 1) * turn / 96
      for (const [angle, y] of [[a, low], [b, low], [a, high], [a, high], [b, low], [b, high]]) {
        const x = Math.cos(angle)
        const z = Math.sin(angle)
        put([radius * x, y, radius * z], [x, 0, z], wall)
      }
      for (const y of [low, high]) {
        const n: Point = [0, y === low ? -1 : 1, 0]
        put([0, y, 0], n, cap, 0.5, 0.5)
        for (const angle of [a, b]) {
          const x = Math.cos(angle)
          const z = Math.sin(angle)
          put([radius * x, y, radius * z], n, cap, 0.5 + x / 2, 0.5 + z / 2)
        }
      }
    }
  }
  cylinder(34, -7, -2, 1, 0)
  cylinder(21, -2, 2, 2, 0)
  cylinder(23, -5, 0, 7, 7)

  function coil(i: number, j: number): void {
    const t = i / 288
    const angle = turn * 12 * t
    const q = turn * j / 8
    const x = Math.cos(angle)
    const z = Math.sin(angle)
    const r = 17.5 + 2.2 * Math.cos(q)
    put([r * x, 2.2 * Math.sin(q), r * z], [x * Math.cos(q), Math.sin(q), z * Math.cos(q)], 3, t)
  }
  for (let i = 0; i < 288; i++) {
    for (let j = 0; j < 8; j++) {
      coil(i, j)
      coil(i + 1, j)
      coil(i, j + 1)
      coil(i, j + 1)
      coil(i + 1, j)
      coil(i + 1, j + 1)
    }
  }

  const [l, top, r, bottom] = product.bounds
  const { center, scale } = mount
  const platePoint = (x: number, y: number, z: number): Point => [(x - center) * scale, 7 + (bottom - y) * scale, z]
  const outline = product.outline
  const triangles = triangulateSimplePolygon2D(outline)
  if (!triangles.length)
    throw new Error('Invalid standee outline')
  for (const sign of [-1, 1]) {
    for (const index of triangles) {
      const [x, y] = outline[index]
      const u = (x - l) / (r - l)
      const v = (y - top) / (bottom - top)
      put(platePoint(x, y, sign * depth), [0, 0, sign], 4, u, v)
    }
  }
  for (let i = 0; i < outline.length; i++) {
    const a = outline[i]
    const b = outline[(i + 1) % outline.length]
    const n: Point = [a[1] - b[1], a[0] - b[0], 0]
    for (const [point, z] of [[a, depth], [b, depth], [a, -depth], [a, -depth], [b, depth], [b, -depth]] as const)
      put(platePoint(point[0], point[1], z), n, 5)
  }
  // Insert the rectangular acrylic tongue into the clear upper disc. Draw the
  // transparent parts last so the socket and the wire remain visible behind them.
  const opaque = data.length / 9
  const lip = depth + 2
  for (const side of [-1, 1]) {
    for (const [x, y] of [[-15, 1], [15, 1], [15, gap + 9], [-15, 1], [15, gap + 9], [-15, gap + 9]])
      put([x, y, side * lip], [0, 0, side], 6, x / 30 + 0.5, y / (gap + 9))
  }
  cylinder(36, 0, 7, 6, 6)
  return { vertices: new Float32Array(data), opaque }
}

export interface Standee {
  draw: (g: Context, pose: Pose) => void
  dispose: () => void
}

/** Render to an isolated transparent surface for both the live canvas and movie encoder. */
export function standee3D(paper: Paper, product: Product, face: HTMLCanvasElement, mount: Mount, thickness: number, gap: number, gloss: number, shade: boolean): Standee | undefined {
  const canvas = document.createElement('canvas')
  const gl = canvas.getContext('webgl2', { alpha: true, antialias: true })
  if (!gl)
    return
  const dispose = (): void => {
    gl.getExtension('WEBGL_lose_context')?.loseContext()
    canvas.width = canvas.height = 1
  }
  try {
    const program = gl.createProgram()!
    for (const [type, code] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]] as const) {
      const shader = gl.createShader(type)!
      gl.shaderSource(shader, code)
      gl.compileShader(shader)
      gl.attachShader(program, shader)
      gl.deleteShader(shader)
    }
    gl.linkProgram(program)
    if (!gl.getProgramParameter(program, gl.LINK_STATUS))
      throw new Error(gl.getProgramInfoLog(program) ?? 'WebGL shader error')
    gl.useProgram(program)
    gl.enable(gl.DEPTH_TEST)
    const { vertices, opaque } = mesh(product, mount, Math.min(10, Math.max(2, thickness * product.unit * mount.scale / 2)), gap)
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer())
    gl.bufferData(gl.ARRAY_BUFFER, vertices, gl.STATIC_DRAW)
    for (const [index, width, offset] of [[0, 3, 0], [1, 3, 3], [2, 2, 6], [3, 1, 8]]) {
      gl.enableVertexAttribArray(index)
      gl.vertexAttribPointer(index, width, gl.FLOAT, false, 36, offset * 4)
    }
    const location = (name: string) => gl.getUniformLocation(program, name)
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture())
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, face)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
    gl.generateMipmap(gl.TEXTURE_2D)
    const { width, height } = paper
    const floor = Math.min(161, height * 0.29)
    gl.uniform2f(location('size'), width, height)
    gl.uniform1f(location('lengthY'), mount.length)
    gl.uniform1f(location('maxTilt'), mount.angle)
    gl.uniform1f(location('floorY'), floor)
    gl.uniform1f(location('gloss'), gloss)
    const camera = location('camera')
    const pull = location('pull')
    return {
      dispose,
      draw(g, pose) {
        if (canvas.width !== g.canvas.width || canvas.height !== g.canvas.height) {
          canvas.width = g.canvas.width
          canvas.height = g.canvas.height
          gl.viewport(0, 0, canvas.width, canvas.height)
        }
        const { yaw, pitch } = pose.camera ?? homeView
        gl.uniform2f(camera, yaw, pitch)
        gl.uniform2f(pull, pose.amount, pose.depth ?? 0)
        gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT)
        gl.drawArrays(gl.TRIANGLES, 0, opaque)
        gl.enable(gl.BLEND)
        gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
        gl.depthMask(false)
        gl.drawArrays(gl.TRIANGLES, opaque, vertices.length / 9 - opaque)
        gl.depthMask(true)
        gl.disable(gl.BLEND)
        if (shade && pitch > 0) {
          g.save()
          g.translate(4, (floor + 7) * Math.cos(pitch))
          g.scale(1, Math.max(0.1, Math.sin(pitch)))
          const shadow = g.createRadialGradient(0, 0, 24, 0, 0, 46)
          shadow.addColorStop(0, `${paper.color.ink}57`)
          shadow.addColorStop(1, `${paper.color.ink}00`)
          fill(g, oval(0, 0, 46), shadow)
          g.restore()
        }
        g.drawImage(canvas, -width / 2, -height / 2, width, height)
      },
    }
  }
  catch {
    dispose()
    return undefined
  }
}
