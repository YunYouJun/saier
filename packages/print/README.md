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

## 印前检查

`printResolution(spec, source, transform.scale)` 只依赖原始像素和排版参数，适合显示实时有效 PPI。`preflightPrint` 额外检查出血覆盖、安全区与裁切轮廓，返回分组问题码，文案及导出确认流程由宿主处理。

```ts
import type { PrintArtworkTransform, PrintSheetSample, PrintSize, PrintTemplateSpec } from '@saier/print'
import { extractDieCutContour, preflightPrint, printTemplateDieCutOptions } from '@saier/print'

export function checkSheet(spec: PrintTemplateSpec, source: PrintSize, transform: PrintArtworkTransform, sample: PrintSheetSample, automatic: boolean) {
  const contour = automatic && spec.category === 'acrylic'
    ? extractDieCutContour(sample.data, sample.width, sample.height, printTemplateDieCutOptions(spec, 'sheet'))
    : undefined
  return preflightPrint({ spec, source, transform, sample, contour })
}
```

传入的 `sample` 是整张含出血稿件按比例映射到采样网格后的 RGBA（工坊使用 192 × 192）。先按导出坐标系变换，再采样。不要加入白底、遮罩或参考线。使用模板裁切时省略 `contour`，自动提取失败时传 `null`，成功时传用于导出的同一轮廓。透明像素只能辅助识别图案边界，不能判断哪些内容最重要。
