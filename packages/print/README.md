# @saier/print

跨平台的制品模板、物理尺寸、图片排版和自动刀模。包内无运行时依赖，源码在只含 ES2022 类型的环境下独立检查。内置模板与 [saier.print-template.v1](../../schemas/print-template.v1.json) 保持一致。

```ts
import type { PrintDrawingContext, PrintSize } from '@saier/print'
import {
  buildPrintTemplateGeometry,
  BUILTIN_PRINT_TEMPLATES,
  drawPrintArtwork,
  fitPrintArtwork,
  printTemplatePixelSize,
} from '@saier/print'

export function drawBadge<Image>(ctx: PrintDrawingContext<Image>, image: Image, source: PrintSize) {
  const { spec } = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === 'badge_58_circle')!
  const sheet = printTemplatePixelSize(spec) // 58 mm + 2 × 6 mm, 350 DPI → 965 × 965 px
  const placement = fitPrintArtwork(sheet, source, 'cover')
  drawPrintArtwork(ctx, image, source, sheet, placement)
  return buildPrintTemplateGeometry(spec, sheet)
}
```

## 接入小程序或其他画布

1. 宿主负责选择和解码本地图片，提供图片对象、原始宽高以及支持 `save`、`restore`、`translate`、`rotate`、`drawImage` 的二维绘图上下文。图片类型由宿主决定。
2. 以包含出血的完整纸张为坐标系。偏移采用纸张宽高的比例，旋转为顺时针角度，缩放以未旋转时铺满为 1。预览时按视图尺寸在外层缩放上下文，导出时按目标像素直接绘制。
3. 预览参考线遍历 `geometry.guides` 的 `points_doc` 和 `closed`，使用平台路径 API 描边。支持 SVG 的平台也可调用 `buildPrintTemplateSvgData`。制作印刷稿时只绘制底色和图片。
4. 透明图的 RGBA 数据可传给 `extractDieCutContour(rgba, width, height, printTemplateDieCutOptions(spec, 'sheet'))`。平面模式将插脚对齐模板插槽，默认模式沿用 3D 底座的插脚参数。无有效轮廓时返回 `null`。
5. 平台负责像素上限检查、PNG 编码、保存和分享。`printTemplatePixelSize` 返回实际所需像素，`resolvePrintTemplateCanvasSize` 保留原画板的尺寸上限。可用 `setPrintPngDpi(bytes, spec.dpi)` 写入 PNG 物理分辨率。

浏览器 3D 渲染单独位于 [@saier/print-web](../print-web/README.md)。本包不访问 DOM、WebGL、文件系统或微信 API。
