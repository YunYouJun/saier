import type { Context } from '../showcase/drawing'
import type { Styling } from '../showcase/settings'
import type { Design } from '../workshop'
import type { Action, Pose } from './model'
import type { MotionPoster } from './paper'
import { isDieCutSticker, specAllowsAlphaDieCut } from '@saier/print'
import { fill, linear, rad, star } from '../showcase/drawing'
import { prepareProduct, releaseProduct } from '../showcase/product'
import { backing, perforation, ticket } from './card'
import { attachment, createCharm, hanger } from './charm'
import { seconds, smooth } from './model'
import { cast, Paper, tabletop } from './paper'
import { adhesive, castSticker, createPeel, sticker } from './peel'
import { createShaker, gallery } from './shaker'
import { rip, wrapper } from './wrapper'

export interface Composition {
  design: Design
  mask: HTMLImageElement | null
  action: Action
  cutout: boolean
  poster: MotionPoster
  styling: Styling
  thickness: number
}

export interface MotionScene {
  spatial: boolean
  draw: (g: Context, pose: Pose) => void
  dispose: () => void
}

function print(input: Composition, density: number) {
  const { cutout, action, design, mask } = input
  // Mechanical extras are specific to the physical product. Never edit the actual template.
  const spec = {
    ...design.spec,
    standee_slot_mm: null,
    punch_hole_mm: action === 'swing' ? design.spec.punch_hole_mm : null,
  }
  const trace = Boolean(cutout && design.artwork?.hasTransparency)
  const useProductionAlpha = cutout && specAllowsAlphaDieCut(design.spec) && design.dieCut
  const product = prepareProduct({
    ...design,
    spec: (trace && !useProductionAlpha)
      ? {
          ...spec,
          cut_policy: {
            default_mode: 'alpha',
            allow_alpha: true,
            margin_mm: spec.cut_policy?.margin_mm ?? 2,
          },
        }
      : spec,
    dieCut: trace || useProductionAlpha,
  }, mask, Math.min(1280, Math.ceil(398 * density)))
  // A motion-only alpha trace changes the path, not the physical stock or margin.
  if (trace && !useProductionAlpha) {
    product.spec = spec
    product.hasProductionContour = false
  }
  // The badge dome would darken everything outside its circle on a flat cutout.
  if (action === 'peel' && design.spec.category === 'badge')
    product.spec = { ...product.spec, category: 'paper' }
  if (action === 'shaker' || (action === 'swing' && !isDieCutSticker(design.spec)))
    product.spec = { ...product.spec, category: 'acrylic' }
  return product
}

function paperScene(paper: Paper, input: Composition, skin: HTMLCanvasElement): MotionScene['draw'] {
  const { action, styling: style } = input
  const peel = action === 'peel' ? createPeel(paper, skin, style) : undefined
  const film = action === 'open' ? wrapper(paper) : undefined
  const scratch = peel ? undefined : paper.layer(406, 224)
  const liner = peel && adhesive(paper, skin)
  const card = backing(paper, liner)
  const stub = ticket(paper)
  const polish = paper.layer(300, 300)
  const shade = style.shadow
  const story = paper.poster.shape === 'story'
  // Keep the resting cast and contact shadows in card coordinates. Blurring a full-size
  // ticket several times per frame otherwise dominates both dragging and recording.
  const base = paper.layer(396, 470)
  base.translate(198, 235)
  if (shade) {
    cast(base, 19, 8, 16, '#3f214d4e')
    base.drawImage(card, -150, -184, 300, 302)
    if (action !== 'tear')
      base.drawImage(stub, -150, 110, 300, 74)
    cast(base, 3.6, 1.2, 2.4, '#39234348')
  }
  base.drawImage(card, -150, -184, 300, 302)
  if (action !== 'tear') {
    base.drawImage(stub, -150, 110, 300, 74)
    base.shadowColor = 'transparent'
    perforation(base, 0, 1, paper.color.ink)
    stub.width = stub.height = 1
  }
  card.width = card.height = 1
  if (liner)
    liner.width = liner.height = 1

  return (g, pose) => {
    const { amount, side, time } = pose
    const split = action === 'tear' ? amount : 0
    const fly = peel ? smooth(amount, 0.63, 1) : 0
    const slip = film ? smooth(amount, 0.58, 1) : 0
    const wave = Math.sin(time * Math.PI / seconds)
    const progress = amount * 0.86 + wave * 0.14
    const flutter = Math.sin(2 * Math.PI * time / seconds)
    const scale = (film ? 0.9 + slip * 0.1 : 1) - fly * 0.34 + wave * 0.025
    g.save()
    g.translate(-48 * fly, -fly * (story ? 136 : 90) - 27 * smooth(split) + (film ? 9 * (1 - slip) * amount : 0))
    g.rotate(-0.067 + (film ? 0.092 * (1 - slip) : 0) - fly * 0.072 + flutter * 0.023)
    g.scale(scale, scale)
    g.drawImage(base.canvas, -198, -235, 396, 470)
    if (action === 'tear' && scratch) {
      rip(g, scratch, stub, split, side, false, shade)
      perforation(g, Math.min(1, split / 0.77), side, paper.color.ink)
    }

    g.save()
    g.translate(fly * (story ? 82 : 113), -16 + fly * (story ? 424 : 284))
    g.rotate(rad(16) * fly)
    const lift = 1 + fly * 0.59
    g.scale(lift, lift)
    if (peel && amount > 0.002 && amount < 0.84) {
      peel(g, amount, pose.angle)
    }
    else {
      if (shade && peel)
        castSticker(g, amount >= 0.84 ? 1 : 0)
      else if (shade)
        cast(g, 2.4, 1.1, 2, '#32193960')
      const surface = style.finish === 'matte' || !style.gloss ? undefined : polish
      if (surface) {
        surface.save()
        surface.clearRect(0, 0, 300, 300)
        surface.drawImage(skin, 0, 0, 300, 300)
        surface.globalCompositeOperation = 'source-atop'
        surface.globalAlpha = style.gloss / 100
        const x = progress * 430 + style.yaw * 1.1 - 98
        surface.fillStyle = linear(surface, x - 30, 150, x + 30, 188, [
          [0, '#fff0'],
          [0.37, '#fffa'],
          [0.39, '#fff4'],
          [0.67, '#fff3'],
          [0.72, '#fff7'],
          [1, '#fff0'],
        ])
        surface.fillRect(0, 0, 300, 300)
        surface.restore()
      }
      g.drawImage(surface?.canvas ?? skin, -150, -150, 300, 300)
    }
    g.restore()
    if (film && scratch && slip < 1) {
      g.save()
      g.translate(-side * slip * 46, slip * 480)
      g.rotate(-side * slip * 0.12)
      g.globalAlpha = 1 - smooth(slip, 0.77, 1)
      if (shade)
        cast(g, 8, 4, 9, '#30103935')
      g.drawImage(film.sleeve, -169, -191, 338, 406)
      g.restore()
      rip(g, scratch, film.seal, amount, side, true, shade)
    }
    g.restore()
    // Twinkles travel with the release, away from the printed subject.
    const shine = smooth(amount, 0.66, 0.82) * (1 - smooth(amount, 0.89, 1))
    if (shine && style.gloss) {
      for (const [x, y, size] of [[135, -94, 16], [148, -114, 7], [-124, 106, 10]])
        fill(g, star(x, y - amount * 22, size * shine * style.gloss / 80), '#fffe')
    }
  }
}

/** Preview and encoding use separate instances, so a new import cannot change an in-flight film. */
export function createScene(input: Composition, density: number, preview = false): MotionScene {
  const paper = new Paper(input.poster, density)
  const product = print(input, density)
  let dispose3D: (() => void) | undefined
  function dispose(): void {
    dispose3D?.()
    releaseProduct(product)
    paper.dispose()
  }
  try {
    const desk = input.action === 'shaker' ? gallery(paper) : tabletop(paper)
    const { width, height } = paper
    let render: MotionScene['draw']
    if (input.action === 'swing') {
      const g = desk.getContext('2d')!
      const pin = attachment(g, product)
      g.translate(width / 2, height / 2)
      hanger(g, paper, input.styling.shadow)
      render = createCharm(paper, product, input.styling, input.thickness, pin, desk, preview)
    }
    else if (input.action === 'shaker') {
      const shaker = createShaker(paper, product, input.styling, input.thickness)
      render = shaker.draw
      dispose3D = shaker.dispose
      releaseProduct(product)
    }
    else {
      const skin = sticker(paper, product, input.styling, input.thickness)
      releaseProduct(product)
      render = paperScene(paper, input, skin)
    }
    return {
      spatial: !!dispose3D,
      draw(g, pose) {
        g.save()
        // Text and artwork are already rasterized at the destination density.
        g.imageSmoothingQuality = 'low'
        g.scale(g.canvas.width / width, g.canvas.height / height)
        g.drawImage(desk, 0, 0, width, height)
        g.translate(width / 2, height / 2)
        render(g, pose)
        g.restore()
      },
      dispose,
    }
  }
  catch (error) {
    dispose()
    throw error
  }
}
