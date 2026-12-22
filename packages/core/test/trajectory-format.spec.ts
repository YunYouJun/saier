import type { SaierStrokeCommit, SaierTrajectoryDocument } from '../src'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import {
  assertSaierTrajectoryDocument,
  BUILTIN_BRUSH_ENGINE_VERSION,
  isSaierTrajectoryDocument,
  parseSaierTrajectoryJson,
  SAIER_STROKE_SCHEMA,
  SAIER_TRAJECTORY_FILE_EXT,
  SAIER_TRAJECTORY_SCHEMA,
  strokeCommitsToTrajectoryDocument,
  trajectoryDocumentToStrokeCommits,
} from '../src'

describe('saier.trajectory.v1 format', () => {
  it('round-trips web stroke commits with deduplicated brush assets', () => {
    const preset = {
      id: 'pen',
      name: 'Pen',
      engine: 'simple',
      tipId: 'round',
      size: 12,
      opacity: 0.9,
      spacing: 0.25,
      hardness: 0.85,
    }
    const baseCommit: SaierStrokeCommit = {
      schema: SAIER_STROKE_SCHEMA,
      id: 'stroke-1',
      documentId: 'doc-1',
      layerId: 'layer-1',
      paintTarget: 'layer',
      tool: 'brush',
      compositeMode: 'normal',
      brushEngine: { id: 'simple', version: BUILTIN_BRUSH_ENGINE_VERSION },
      brushPresetId: 'pen',
      brushPresetSnapshot: { kind: 'brush', preset, options: {} },
      brushContextSnapshot: {
        color: { r: 20 / 255, g: 30 / 255, b: 180 / 255, a: 1 },
        baseSize: 12,
      },
      inputPipeline: 'resolved-v1',
      events: [
        { kind: 'point', t: 0, x: 10, y: 20, pressure: 0.5 },
        { kind: 'tick', t: 8 },
        { kind: 'point', t: 16, x: 40, y: 50, pressure: 0.8 },
      ],
    }
    const secondCommit: SaierStrokeCommit = {
      ...baseCommit,
      id: 'stroke-2',
      events: [
        { kind: 'point', t: 0, x: 50, y: 60, pressure: 0.7 },
      ],
    }

    const doc = strokeCommitsToTrajectoryDocument([baseCommit, secondCommit], {
      documentId: 'doc-1',
      canvas: { width: 512, height: 512, background: [251, 250, 247, 255] },
      layers: [{ id: 'layer-1', name: 'Ink', z: 0, blendMode: 'normal', opacity: 1 }],
    })

    expect(SAIER_TRAJECTORY_FILE_EXT).toBe('.saier.trajectory.json')
    expect(doc.schema).toBe(SAIER_TRAJECTORY_SCHEMA)
    expect(isSaierTrajectoryDocument(doc)).toBe(true)
    expect(doc.summary).toEqual({
      operationCount: 2,
      strokeCount: 2,
      hoverCount: 0,
      fillCount: 0,
      totalPoints: 3,
    })
    expect(Object.keys(doc.assets?.brushes ?? {})).toHaveLength(1)
    expect(doc.operations[0]?.type).toBe('stroke')
    if (doc.operations[0]?.type === 'stroke') {
      expect(doc.operations[0].color.r).toBeCloseTo(20, 5)
      expect(doc.operations[0].color.g).toBeCloseTo(30, 5)
      expect(doc.operations[0].color.b).toBeCloseTo(180, 5)
      expect(doc.operations[0].color.a).toBe(1)
    }

    const reparsed = parseSaierTrajectoryJson(JSON.stringify(doc))
    const { commits, skippedOperations } = trajectoryDocumentToStrokeCommits(reparsed)
    expect(skippedOperations).toBe(0)
    expect(commits).toHaveLength(2)
    expect(commits[0]).toEqual(baseCommit)
    expect(commits[1]).toEqual(secondCommit)
  })

  it('imports rust-authored trajectory JSON without web extensions and skips unsupported ops', () => {
    const rustDoc: SaierTrajectoryDocument = {
      schema: SAIER_TRAJECTORY_SCHEMA,
      canvas: { width: 256, height: 256, background: [251, 250, 247, 255] },
      source: { app: 'saier-studio', engine: 'rust-native' },
      operations: [
        {
          id: 'op-1',
          type: 'hover',
          points: [{ t: 0, x: 10, y: 10 }, { t: 16, x: 30, y: 40 }],
        },
        {
          id: 'op-2',
          type: 'stroke',
          layerId: '99',
          tool: 'brush',
          presetId: 'pen',
          color: { r: 24, g: 24, b: 28, a: 1 },
          size: 8,
          opacity: 0.9,
          hardness: 0.8,
          events: [
            { kind: 'point', t: 0, x: 30, y: 40, pressure: 0.6 },
            { kind: 'point', t: 16, x: 80, y: 70, pressure: 0.9 },
          ],
        },
        {
          id: 'op-3',
          type: 'layer:dry',
          layerId: '99',
        },
      ],
    }

    const { commits, skippedOperations } = trajectoryDocumentToStrokeCommits(rustDoc, {
      documentId: 'live-doc',
      layerIdFallback: 'fallback-layer',
      resolveLayerExists: () => false,
    })

    expect(skippedOperations).toBe(2)
    expect(commits).toHaveLength(1)
    expect(commits[0]?.layerId).toBe('fallback-layer')
    expect(commits[0]?.documentId).toBe('live-doc')
    expect(commits[0]?.brushContextSnapshot.baseSize).toBe(8)
    expect(commits[0]?.brushContextSnapshot.color.r).toBeCloseTo(24 / 255, 5)
    expect(commits[0]?.brushContextSnapshot.color.g).toBeCloseTo(24 / 255, 5)
    expect(commits[0]?.brushContextSnapshot.color.b).toBeCloseTo(28 / 255, 5)
    expect(commits[0]?.brushContextSnapshot.color.a).toBe(1)
  })

  it('rejects malformed documents and non-finite coordinates', () => {
    expect(isSaierTrajectoryDocument({ schema: 'wrong', canvas: { width: 10, height: 10 }, operations: [] })).toBe(false)
    expect(() => assertSaierTrajectoryDocument({
      schema: SAIER_TRAJECTORY_SCHEMA,
      canvas: { width: 0, height: 10 },
      operations: [],
    })).toThrow()
    expect(() => assertSaierTrajectoryDocument({
      schema: SAIER_TRAJECTORY_SCHEMA,
      canvas: { width: 100, height: 100 },
      operations: [{
        id: 'bad',
        type: 'stroke',
        layerId: 'l1',
        tool: 'brush',
        presetId: 'pen',
        color: { r: 0, g: 0, b: 0, a: 1 },
        size: -2,
        opacity: 1,
        hardness: 1,
        events: [{ kind: 'point', t: 0, x: 0, y: 0, pressure: 1 }],
      }],
    })).toThrow()
  })

  it('matches schemas/trajectory.v1.json contract', () => {
    const here = dirname(fileURLToPath(import.meta.url))
    const schema = JSON.parse(readFileSync(resolve(here, '../../../schemas/trajectory.v1.json'), 'utf8'))
    expect(schema.$id).toBe('https://saier.yunyoujun.cn/schemas/trajectory.v1.json')
    expect(schema.properties.schema.const).toBe(SAIER_TRAJECTORY_SCHEMA)
    expect(schema.$defs.TrajectoryBitmapAsset.properties.encoding.const).toBe('rle-u8-base64')
    const opRefs = schema.$defs.TrajectoryOperation.oneOf.map((entry: { $ref: string }) => entry.$ref.replace('#/$defs/', ''))
    const opTypes = opRefs.map((defName: string) => schema.$defs[defName].properties.type.const)
    expect(opTypes).toEqual([
      'stroke',
      'hover',
      'fill',
      'layer:clear',
      'layer:delete',
      'layer:dry',
      'impasto:lighting',
    ])
  })

  it('normalizes tilt degrees to [-1, 1] on export and restores degrees on import', () => {
    const preset = {
      id: 'pen',
      name: 'Pen',
      engine: 'simple',
      tipId: 'round',
      size: 12,
      opacity: 1,
      spacing: 0.25,
      hardness: 0.85,
    }
    const commit: SaierStrokeCommit = {
      schema: SAIER_STROKE_SCHEMA,
      id: 'tilt-stroke',
      layerId: 'layer-1',
      paintTarget: 'layer',
      tool: 'brush',
      compositeMode: 'normal',
      brushEngine: { id: 'simple', version: BUILTIN_BRUSH_ENGINE_VERSION },
      brushPresetId: 'pen',
      brushPresetSnapshot: { kind: 'brush', preset, options: {} },
      brushContextSnapshot: {
        color: { r: 0, g: 0, b: 0, a: 1 },
        baseSize: 12,
      },
      inputPipeline: 'resolved-v1',
      events: [
        { kind: 'point', t: 0, x: 10, y: 20, pressure: 0.5, tiltX: 45, tiltY: -22.5 },
        { kind: 'point', t: 16, x: 30, y: 40, pressure: 0.8, tiltX: 90, tiltY: -90 },
      ],
    }

    const doc = strokeCommitsToTrajectoryDocument([commit], {
      canvas: { width: 256, height: 256 },
    })
    const exportedOp = doc.operations[0]
    expect(exportedOp?.type).toBe('stroke')
    if (exportedOp?.type === 'stroke') {
      const e0 = exportedOp.events[0]
      const e1 = exportedOp.events[1]
      expect(e0?.kind === 'point' ? e0.tiltX : undefined).toBeCloseTo(0.5, 6)
      expect(e0?.kind === 'point' ? e0.tiltY : undefined).toBeCloseTo(-0.25, 6)
      expect(e1?.kind === 'point' ? e1.tiltX : undefined).toBeCloseTo(1, 6)
      expect(e1?.kind === 'point' ? e1.tiltY : undefined).toBeCloseTo(-1, 6)
    }

    const { commits: roundTripped } = trajectoryDocumentToStrokeCommits(doc)
    const r0 = roundTripped[0]?.events[0]
    const r1 = roundTripped[0]?.events[1]
    expect(r0?.kind === 'point' ? r0.tiltX : undefined).toBeCloseTo(45, 6)
    expect(r0?.kind === 'point' ? r0.tiltY : undefined).toBeCloseTo(-22.5, 6)
    expect(r1?.kind === 'point' ? r1.tiltX : undefined).toBeCloseTo(90, 6)
    expect(r1?.kind === 'point' ? r1.tiltY : undefined).toBeCloseTo(-90, 6)

    // Rust-authored normalized tilt values import as degrees.
    const rustDoc: SaierTrajectoryDocument = {
      schema: SAIER_TRAJECTORY_SCHEMA,
      canvas: { width: 256, height: 256 },
      source: { app: 'saier-studio', engine: 'rust-native' },
      operations: [
        {
          id: 'rust-tilt',
          type: 'stroke',
          layerId: 'l1',
          tool: 'brush',
          presetId: 'pen',
          color: { r: 0, g: 0, b: 0, a: 1 },
          size: 10,
          opacity: 1,
          hardness: 0.8,
          events: [
            { kind: 'point', t: 0, x: 10, y: 10, pressure: 0.6, tiltX: 0.5, tiltY: -0.25 },
          ],
        },
      ],
    }
    const { commits: rustCommits } = trajectoryDocumentToStrokeCommits(rustDoc)
    const rustPt = rustCommits[0]?.events[0]
    expect(rustPt?.kind === 'point' ? rustPt.tiltX : undefined).toBeCloseTo(45, 6)
    expect(rustPt?.kind === 'point' ? rustPt.tiltY : undefined).toBeCloseTo(-22.5, 6)

    // Legacy Web-exported raw degree values (> 1) remain safely clamped as degrees.
    const legacyDoc: SaierTrajectoryDocument = {
      schema: SAIER_TRAJECTORY_SCHEMA,
      canvas: { width: 256, height: 256 },
      operations: [
        {
          id: 'legacy-tilt',
          type: 'stroke',
          layerId: 'l1',
          tool: 'brush',
          presetId: 'pen',
          color: { r: 0, g: 0, b: 0, a: 1 },
          size: 10,
          opacity: 1,
          hardness: 0.8,
          events: [
            { kind: 'point', t: 0, x: 10, y: 10, pressure: 0.6, tiltX: 45, tiltY: -30 },
          ],
        },
      ],
    }
    const { commits: legacyCommits } = trajectoryDocumentToStrokeCommits(legacyDoc)
    const legacyPt = legacyCommits[0]?.events[0]
    expect(legacyPt?.kind === 'point' ? legacyPt.tiltX : undefined).toBeCloseTo(45, 6)
    expect(legacyPt?.kind === 'point' ? legacyPt.tiltY : undefined).toBeCloseTo(-30, 6)
  })
})
