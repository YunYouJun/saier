# @saier/print-web

浏览器的 WebGL2 制品样机，依赖 [@saier/print](../print/README.md)。仅在创建渲染器时需要画布。原有 `@saier/core` 入口继续转出相同的渲染器和类型。

```ts
import type { PrintTemplateSpec } from '@saier/print'
import { createPrintMockup3DRenderer, resolvePrintMockupPreset } from '@saier/print-web'

export function preview(canvas: HTMLCanvasElement, texture: HTMLCanvasElement, template: PrintTemplateSpec) {
  const renderer = createPrintMockup3DRenderer(canvas)
  if (!renderer)
    return null
  renderer.resize(canvas.clientWidth, canvas.clientHeight, Math.min(devicePixelRatio, 2))
  renderer.render({
    preset: resolvePrintMockupPreset(template),
    template,
    artworkSource: texture,
    artworkVersion: 1,
    finish: 'glossy',
    yaw: -0.45,
    pitch: 0.18,
    spineMm: template.spine_width_mm ?? 0,
    softProof: false,
    isDark: false,
    timeSec: 0,
  })
  return renderer
}
```

传入 `template` 时使用按成品范围裁切、归一化到正方形的纹理，模型恢复宽高比例。省略它可沿用经典圆形徽章、心形徽章、书封和立牌四种样机。支持本地图片、画布与 ImageBitmap，也可提供独立工艺遮罩。像素变化时递增 `artworkVersion`，仅视角变化时可复用纹理。

创建失败返回 `null`，调用方可回退到平面预览。使用 `capturePngDataUrl()` 获取当前画面，卸载时调用 `dispose()` 释放显存和事件监听。完整示例见[制品工坊样机视图](../../apps/merch/src/components/MockupView.vue)。
