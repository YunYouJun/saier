export {
  Document,
  type DocumentEvents,
  type DocumentLayersChangeEvent,
  type DocumentMetadataChangeEvent,
  type DocumentOptions,
  type LayerNodeMoveTarget,
} from './Document'

export {
  type BlendMode,
  createLayerGroup,
  type CreateLayerGroupOptions,
  type CreateLayerOptions,
  createRasterLayer,
  type LayerGroup,
  type LayerMaskRef,
  type LayerNode,
  type RasterLayer,
} from './RasterLayer'

export {
  UndoManager,
  type UndoManagerEvents,
  type UndoManagerOptions,
} from './UndoManager'

// Keep the original public entry points for projects using @saier/core.
export {
  buildDieCutSvgPath,
  buildPrintTemplateGeometry,
  buildPrintTemplateSvgData,
  BUILTIN_PRINT_TEMPLATES,
  type DieCutContourOptions,
  type DieCutContourResult,
  type DieCutPunchHole,
  downsampleAlphaCoverage,
  extractDieCutContour,
  extractDieCutContourFromAlpha,
  MM_PER_INCH,
  mmToPx,
  pointsToSvgPath,
  polygonHasSelfIntersection,
  PRINT_TEMPLATE_SCHEMA,
  type PrintGuidePath,
  type PrintGuideRole,
  type PrintSoftProofProfile,
  type PrintTemplateCategory,
  type PrintTemplateGeometry,
  type PrintTemplatePreset,
  type PrintTemplateShape,
  type PrintTemplateSpec,
  printTemplateTotalHeightMm,
  printTemplateTotalWidthMm,
  type PunchHoleSpec,
  resolvePrintTemplateCanvasSize,
  sanitizePrintTemplateSpec,
  STANDEE_PLUG_HALF_W,
  STANDEE_PLUG_TARGET_BOTTOM_Y,
  STANDEE_SOCKET_FLOOR_Y,
  STANDEE_SOCKET_HALF_W,
  STANDEE_SOCKET_TOP_Y,
  STANDEE_TAB_MAX_CENTER_X,
  type StandeeSlotSpec,
  triangulateSimplePolygon2D,
  validateTriangulation,
} from '@saier/print'

export {
  type AcrylicPrintMode,
  createPrintMockup3DRenderer,
  type PrintCraftFinish,
  type PrintMockup3DRenderer,
  type PrintMockup3DRenderParams,
  type PrintMockupArtworkSource,
  type PrintPresetId,
  resolvePrintMockupPreset,
} from '@saier/print-web'
