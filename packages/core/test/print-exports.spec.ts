import * as print from '@saier/print'
import * as web from '@saier/print-web'
import { expect, it } from 'vitest'
import * as core from '../src'

it('exposes the same print implementations through the legacy core entry', () => {
  expect(core.BUILTIN_PRINT_TEMPLATES).toBe(print.BUILTIN_PRINT_TEMPLATES)
  expect(core.buildPrintTemplateSvgData).toBe(print.buildPrintTemplateSvgData)
  expect(core.extractDieCutContour).toBe(print.extractDieCutContour)
  expect(core.createPrintMockup3DRenderer).toBe(web.createPrintMockup3DRenderer)
  expect(core.resolvePrintMockupPreset).toBe(web.resolvePrintMockupPreset)
  const presets = print.BUILTIN_PRINT_TEMPLATES.map(({ spec }) => web.resolvePrintMockupPreset(spec))
  expect(new Set(presets).size).toBe(4)
})
