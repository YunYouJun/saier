import type { BrushPreset, StrokePatch } from '../src'
import { describe, expect, it, vi } from 'vitest'
import {
  createBrushEngineFromPreset,
  createBrushPackage,
  Document,
  isSmudgeBrushEngine,
  isSyncableBrushPreset,
  PainterController,
  parseBrushPackage,
  resolvePresetMixingDefaults,
  UndoManager,
} from '../src'

const PATCH: StrokePatch = {
  layerId: 'layer-1',
  rect: { x: 0, y: 0, width: 1, height: 1 },
  before: new Uint8Array([0]),
  after: new Uint8Array([1]),
}

const PEN_PRESET: BrushPreset = {
  id: 'pen',
  name: 'Pen',
  engine: 'simple',
  tipId: 'round-hard',
  size: 10,
  opacity: 1,
  spacing: 0.22,
  hardness: 0,
}

describe('painterController', () => {
  it('updates brush size and emits brush:change', () => {
    const document = new Document({ width: 100, height: 100 })
    const controller = new PainterController({ document })
    const spy = vi.fn()
    controller.on('brush:change', spy)

    controller.brush.setSize(24)

    expect(controller.getState().brush.size).toBe(24)
    expect(spy).toHaveBeenCalledOnce()
    expect(spy).toHaveBeenCalledWith(expect.objectContaining({
      presetId: 'pen',
      size: 24,
      color: { r: 0, g: 0, b: 0, a: 1 },
      opacity: 1,
    }))
  })

  it('updates brush preset and adjustable parameters through the controller surface', () => {
    const document = new Document({ width: 100, height: 100 })
    const controller = new PainterController({ document })
    const spy = vi.fn()
    controller.on('brush:change', spy)

    controller.brush.setPreset('airbrush')
    controller.brush.setSpacing(0.4)
    controller.brush.setHardness(0.75)
    controller.brush.setFlow(42)
    controller.brush.setOpacity(0.5)

    expect(controller.getState().brush).toMatchObject({
      presetId: 'airbrush',
      spacing: 0.4,
      hardness: 0.75,
      flow: 42,
      opacity: 0.5,
    })
    expect(controller.getState().brush.presets.map(preset => preset.id))
      .toEqual([
        'pen',
        'pencil',
        'marker',
        'airbrush',
        'calligraphy',
        'smudge',
        'blender',
        'watercolor',
        'flat-oil',
        'charcoal',
        'foliage-scatter',
      ])
    expect(spy).toHaveBeenCalled()
  })

  it('normalizes P7 brush parameters from presets', () => {
    const document = new Document({ width: 100, height: 100 })
    const controller = new PainterController({
      document,
      brushPresets: [
        PEN_PRESET,
        {
          id: 'wet-mix',
          name: 'Wet Mix',
          engine: 'smudge',
          tipId: 'round-soft',
          size: 18,
          opacity: 1,
          spacing: 0.25,
          hardness: 0.35,
          smudge: 1.4,
          colorAmount: -0.5,
          dilution: 0.45,
          persistence: 2,
          wetEdge: 0.6,
          density: -0.2,
          paperTextureId: 'cold-press',
          paperTextureStrength: 1.5,
        },
      ],
    })

    controller.brush.setPreset('wet-mix')

    expect(controller.getState().brush).toMatchObject({
      presetId: 'wet-mix',
      smudge: 1,
      colorAmount: 0,
      dilution: 0.45,
      persistence: 1,
      wetEdge: 0.6,
      density: 0,
      paperTextureId: 'cold-press',
      paperTextureStrength: 1,
    })
  })

  it('creates and removes custom brush presets from the current brush state', () => {
    const document = new Document({ width: 100, height: 100 })
    const controller = new PainterController({ document })

    controller.brush.setPreset('watercolor')
    controller.brush.setSize(42)
    controller.brush.setOpacity(0.62)
    controller.brush.setSpacing(0.33)
    controller.brush.setDensity(0.44)

    const custom = controller.brush.createCustomPreset({
      name: 'Line Wash',
      group: 'Custom',
      select: true,
    })

    expect(custom).toMatchObject({
      id: 'custom-line-wash',
      name: 'Line Wash',
      group: 'Custom',
      source: 'custom',
      custom: true,
      engine: 'smudge',
      size: 42,
      opacity: 0.62,
      spacing: 0.33,
      density: 0.44,
    })
    expect(controller.getState().brush).toMatchObject({
      presetId: 'custom-line-wash',
      size: 42,
      opacity: 0.62,
    })
    expect(controller.getState().brush.presets.find(preset => preset.id === custom.id))
      .toMatchObject({ custom: true, group: 'Custom' })

    expect(controller.brush.removePreset(custom.id)).toBe(true)
    expect(controller.getState().brush.presetId).toBe('pen')
    expect(controller.getState().brush.presets.some(preset => preset.id === custom.id)).toBe(false)
  })

  it('lists brush presets defensively for cloud sync', () => {
    const document = new Document({ width: 100, height: 100 })
    const controller = new PainterController({ document })

    const mypaint = controller.brush.registerPreset({
      ...PEN_PRESET,
      id: 'custom-myb-wash',
      name: 'MyPaint Wash',
      group: 'Imported',
      source: 'mypaint',
      custom: true,
      size: 18,
    })
    controller.brush.createCustomPreset({
      name: 'Line Wash',
      group: 'Custom',
      select: true,
    })

    const presets = controller.brush.listPresets()
    const syncable = presets.filter(isSyncableBrushPreset)

    expect(syncable.map(preset => preset.id)).toEqual([
      mypaint.id,
      'custom-line-wash',
    ])
    expect(syncable.every(preset => preset.custom)).toBe(true)
    expect(syncable.some(preset => preset.source === 'builtin')).toBe(false)

    const listedCustom = presets.find(preset => preset.id === 'custom-line-wash')
    if (!listedCustom)
      throw new Error('expected custom preset')
    listedCustom.size = 999

    expect(controller.brush.listPresets().find(preset => preset.id === 'custom-line-wash')?.size)
      .toBe(10)
  })

  it('updates P7 brush parameters and emits brush:change snapshots', () => {
    const document = new Document({ width: 100, height: 100 })
    const controller = new PainterController({
      document,
      brush: {
        smudge: -1,
        colorAmount: 2,
        dilution: 0.25,
        persistence: 0.5,
        wetEdge: 2,
        density: -0.5,
        paperTextureId: 'warm-press',
        paperTextureStrength: 1.5,
      },
    })
    const spy = vi.fn()
    controller.on('brush:change', spy)

    expect(controller.getState().brush).toMatchObject({
      smudge: 0,
      colorAmount: 1,
      dilution: 0.25,
      persistence: 0.5,
      wetEdge: 1,
      density: 0,
      paperTextureId: 'warm-press',
      paperTextureStrength: 1,
    })

    controller.brush.setSmudge(0.2)
    controller.brush.setColorAmount(0.8)
    controller.brush.setDilution(1.5)
    controller.brush.setPersistence(-0.5)
    controller.brush.setWetEdge(0.6)
    controller.brush.setDensity(2)
    controller.brush.setPaperTextureId('cold-press')
    controller.brush.setPaperTextureStrength(-0.5)

    expect(controller.getState().brush).toMatchObject({
      smudge: 0.2,
      colorAmount: 0.8,
      dilution: 1,
      persistence: 0,
      wetEdge: 0.6,
      density: 1,
      paperTextureId: 'cold-press',
      paperTextureStrength: 0,
    })
    expect(spy).toHaveBeenCalledTimes(8)
    expect(spy).toHaveBeenLastCalledWith(expect.objectContaining({
      smudge: 0.2,
      colorAmount: 0.8,
      dilution: 1,
      persistence: 0,
      wetEdge: 0.6,
      density: 1,
      paperTextureId: 'cold-press',
      paperTextureStrength: 0,
    }))
  })

  it('returns defensive snapshots for brush and layer state', () => {
    const document = new Document({ width: 100, height: 100 })
    const group = document.addGroup({ id: 'group', label: 'Group' })
    document.addLayer({ id: 'ink', label: 'Ink', parentId: group.id })
    const controller = new PainterController({ document })

    const state = controller.getState()
    state.brush.color.r = 1
    state.brush.smudge = 1
    state.brush.paperTextureId = 'mutated-paper'
    state.brush.paperTextureStrength = 1
    state.brush.presets[0].name = 'Mutated'
    state.layers[0].label = 'Mutated'
    state.layerTree[0].label = 'Mutated Group'
    if (state.layerTree[0].type === 'group')
      state.layerTree[0].children[0].label = 'Mutated Child'

    expect(controller.getState().brush.color.r).toBe(0)
    expect(controller.getState().brush.smudge).toBe(0)
    expect(controller.getState().brush.paperTextureId).toBeUndefined()
    expect(controller.getState().brush.paperTextureStrength).toBe(0)
    expect(controller.getState().brush.presets[0].name).toBe('Pen')
    expect(controller.getState().layers[0].label).toBe('Ink')
    expect(controller.getState().layerTree[0]).toMatchObject({
      type: 'group',
      label: 'Group',
      children: [expect.objectContaining({ label: 'Ink' })],
    })
  })

  it('emits tool and layer changes from core setters', () => {
    const document = new Document({ width: 100, height: 100 })
    const first = document.addLayer({ id: 'first' })
    document.addLayer({ id: 'second' })
    const controller = new PainterController({ document })
    const toolSpy = vi.fn()
    const layersSpy = vi.fn()
    controller.on('tool:change', toolSpy)
    controller.on('layers:change', layersSpy)

    controller.setTool('eraser')
    controller.setActiveLayer(first.id)

    expect(controller.getState()).toMatchObject({
      tool: 'eraser',
      activeLayerId: 'first',
    })
    expect(toolSpy).toHaveBeenCalledWith('eraser')
    expect(layersSpy).toHaveBeenCalledWith(expect.objectContaining({
      activeLayerId: 'first',
      layers: expect.arrayContaining([
        expect.objectContaining({ id: 'first' }),
        expect.objectContaining({ id: 'second' }),
      ]),
      layerTree: expect.arrayContaining([
        expect.objectContaining({ id: 'first' }),
        expect.objectContaining({ id: 'second' }),
      ]),
    }))
  })

  it('updates layer stack through the controller surface', () => {
    const document = new Document({ width: 100, height: 100 })
    const controller = new PainterController({ document })
    const layersSpy = vi.fn()
    controller.on('layers:change', layersSpy)

    const paper = controller.layer.add({ id: 'paper', label: 'Paper' })
    const ink = controller.layer.add({ id: 'ink', label: 'Ink', opacity: 1.5 })
    controller.layer.setOpacity(ink.id, 0.35)
    controller.layer.setVisible(ink.id, false)
    controller.layer.setBlendMode(ink.id, 'multiply')
    controller.layer.setLabel(ink.id, 'Ink 1')
    controller.layer.move(ink.id, 0)
    controller.layer.setActive(paper.id)
    controller.layer.remove(paper.id)

    expect(controller.getState()).toMatchObject({
      activeLayerId: 'ink',
      layers: [
        {
          id: 'ink',
          label: 'Ink 1',
          visible: false,
          opacity: 0.35,
          blendMode: 'multiply',
        },
      ],
    })
    expect(ink.opacity).toBe(1)
    expect(layersSpy).toHaveBeenCalled()
  })

  it('updates layer groups through the controller surface', () => {
    const document = new Document({ width: 100, height: 100 })
    const controller = new PainterController({ document })
    const group = controller.layer.addGroup({ id: 'group', label: 'Group' })
    const ink = controller.layer.add({ id: 'ink', parentId: group.id, label: 'Ink' })

    controller.layer.setVisible(group.id, false)
    controller.layer.setGroupCollapsed(group.id, true)
    controller.layer.moveNode(ink.id, { parentId: null, index: 0 })
    controller.layer.ungroup(group.id)

    expect(controller.getState()).toMatchObject({
      activeLayerId: 'ink',
      layers: [expect.objectContaining({ id: 'ink' })],
      layerTree: [expect.objectContaining({ id: 'ink' })],
    })
  })

  it('mirrors history changes from UndoManager', () => {
    const document = new Document({ width: 100, height: 100 })
    const history = new UndoManager()
    const controller = new PainterController({ document, history })
    const spy = vi.fn()
    controller.on('history:change', spy)

    history.record(PATCH)

    expect(controller.getState().history).toEqual({ canUndo: true, canRedo: false })
    expect(spy).toHaveBeenCalledWith({ canUndo: true, canRedo: false })
  })

  it('stops forwarding document and history events after dispose', () => {
    const document = new Document({ width: 100, height: 100 })
    const history = new UndoManager()
    const controller = new PainterController({ document, history })
    const layersSpy = vi.fn()
    const historySpy = vi.fn()
    controller.on('layers:change', layersSpy)
    controller.on('history:change', historySpy)

    controller.dispose()
    document.addLayer({ id: 'ink' })
    history.record(PATCH)

    expect(layersSpy).not.toHaveBeenCalled()
    expect(historySpy).not.toHaveBeenCalled()
  })

  it('resolves Studio blur and watercolor blending presets into controller brush state and engine options', () => {
    const document = new Document({ width: 100, height: 100 })
    const studioBlur: BrushPreset = {
      id: 'studio-blur',
      name: 'Studio Blur',
      toolHint: 'blur',
      engine: 'smudge',
      tipId: 'round-soft',
      size: 20,
      opacity: 0.8,
      spacing: 0.2,
      hardness: 0.8,
      blending: 0,
    }
    const studioWatercolor: BrushPreset = {
      id: 'studio-watercolor',
      name: 'Studio Watercolor',
      toolHint: 'watercolor',
      engine: 'smudge',
      tipId: 'round-soft',
      size: 24,
      opacity: 0.9,
      spacing: 0.18,
      hardness: 0.6,
      blending: 0.72,
      colorAmount: 0.35,
      persistence: 0.64,
      density: 0.82,
      dilution: 0.3,
    }
    const controller = new PainterController({
      document,
      brushPresets: [PEN_PRESET, studioBlur, studioWatercolor],
    })

    // Selecting Studio Blur resolves blur fallback defaults instead of smudging with foreground paint.
    controller.brush.setPreset('studio-blur')
    const blurState = controller.getState().brush
    expect(blurState).toMatchObject({
      presetId: 'studio-blur',
      smudge: 0.85,
      colorAmount: 0,
      persistence: 0.55,
      density: 0.7,
      dilution: 0.15,
    })

    // Even when PainterBrush passes explicit controller brush options, engine blurs red into blue without painting black.
    const blurEngine = createBrushEngineFromPreset(studioBlur, {
      opacity: blurState.opacity,
      spacing: blurState.spacing,
      hardness: blurState.hardness,
      baseSize: blurState.size,
      smudge: blurState.smudge,
      colorAmount: blurState.colorAmount,
      dilution: blurState.dilution,
      persistence: blurState.persistence,
      density: blurState.density,
    })
    if (!isSmudgeBrushEngine(blurEngine))
      throw new Error('expected SmudgeBrushEngine')

    blurEngine.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: blurState.size })
    const [d0] = blurEngine.addPoint({ x: 10, y: 10, pressure: 1, time: 0 })
    const picked = blurEngine.prepareDab(d0!, { r: 1, g: 0, b: 0, a: 1 })
    expect(picked.color.r).toBeGreaterThan(0.9)
    expect(picked.color.g).toBeLessThan(0.05)

    // Selecting Studio Watercolor preserves `blending` when `smudge` is absent.
    controller.brush.setPreset('studio-watercolor')
    const wcState = controller.getState().brush
    expect(wcState).toMatchObject({
      presetId: 'studio-watercolor',
      smudge: 0.72,
      colorAmount: 0.35,
      persistence: 0.64,
      density: 0.82,
      dilution: 0.3,
    })

    // Editing smudge and saving a custom preset updates `blending` so it never shadows `smudge`.
    controller.brush.setSmudge(0.25)
    const customWc = controller.brush.createCustomPreset({ name: 'Custom WC', select: true })
    expect(customWc.smudge).toBe(0.25)
    expect(customWc.blending).toBe(0.25)

    // Initial normalizeBrushState also honors mixing defaults when `brush.presetId` is supplied directly.
    const directBlurController = new PainterController({
      document,
      brushPresets: [PEN_PRESET, studioBlur],
      brush: { presetId: 'studio-blur' },
    })
    expect(directBlurController.getState().brush).toMatchObject({
      presetId: 'studio-blur',
      smudge: 0.85,
      colorAmount: 0,
      persistence: 0.55,
    })

    // Lowering smudge to <= 0.05 on a saved web blur preset preserves low blending & custom colorAmount.
    controller.brush.setPreset('studio-blur')
    controller.brush.setSmudge(0.03)
    controller.brush.setColorAmount(0.25)
    const lowBlendBlur = controller.brush.createCustomPreset({ name: 'Low Blend Blur', select: true })
    expect(lowBlendBlur.smudge).toBe(0.03)
    expect(lowBlendBlur.blending).toBe(0.03)

    controller.brush.setPreset('pen')
    controller.brush.setPreset(lowBlendBlur.id)
    expect(controller.getState().brush).toMatchObject({
      presetId: lowBlendBlur.id,
      smudge: 0.03,
      colorAmount: 0.25,
    })

    controller.brush.setSmudge(0)
    controller.brush.setColorAmount(0.4)
    const zeroBlendBlur = controller.brush.createCustomPreset({ name: 'Zero Blend Blur', select: true })
    const reimported = parseBrushPackage(createBrushPackage([zeroBlendBlur], { name: 'Custom Blur Pack' }))
    expect(resolvePresetMixingDefaults(reimported.presets[0]!)).toMatchObject({
      smudge: 0,
      colorAmount: 0.4,
    })
  })
})
