---
title: 自定义笔刷
---

# 自定义笔刷

Saier 支持在运行时创建与注册自定义笔刷预设。预设本身是一份纯数据描述：包含引擎 ID、笔尖 ID、尺寸、不透明度、间距、硬度、混色参数、标签与展示元数据；宿主应用可自行决定持久化方式。

## 保存当前笔刷参数

调用 `painter.brush.createCustomPreset()` 可将当前面板参数快照为一条自定义预设，并立即选中：

```ts
import { createPainter } from 'saier'

const painter = createPainter({
  view: document.querySelector('canvas') as HTMLCanvasElement,
  size: { width: 1024, height: 1024 },
})

await painter.init()

painter.brush.setSize(18)
painter.brush.setOpacity(0.72)

const preset = painter.brush.createCustomPreset({
  name: '柔和草稿笔',
  group: 'Custom',
})

console.log(preset.id)
```

自定义预设在当前 Painter 实例生命周期内可用，也可手动移除：

```ts
painter.brush.removePreset(preset.id)
```

## 注册已有预设数据

当应用从 `localStorage`、工程元数据或云端存储加载了预设 JSON 时，可通过 `painter.brush.registerPreset()` 注册：

```ts
import type { BrushPreset } from '@saier/core'

const savedPreset: BrushPreset = {
  id: 'custom-soft-sketch',
  name: 'Soft sketch',
  group: 'Custom',
  source: 'custom',
  custom: true,
  engine: 'simple',
  tipId: 'round-soft',
  size: 18,
  opacity: 0.72,
  spacing: 0.22,
  hardness: 0.2,
  tags: ['custom'],
}

painter.brush.registerPreset(savedPreset, { select: true })
```

Saier 核心库本身不会自动落盘笔刷；宿主应用可在启动时把保存的 `BrushPreset` 重新调用 `registerPreset()` 注册进运行时。

## 接入外部笔刷引擎

外部笔刷引擎通过注册 `engine id + factory` 接入。在该引擎尚未就绪时，指向它的预设会在 UI 列表中自动置灰：

```ts
import type { BrushEngineRegistration, BrushPreset } from '@saier/core'
import { createPainter } from 'saier'

const engine: BrushEngineRegistration = {
  id: 'my-engine',
  label: 'My Engine',
  experimental: true,
  create: ({ preset }) => createMyBrushEngine(preset),
}

const preset: BrushPreset = {
  id: 'my-engine-soft',
  name: 'My engine soft',
  group: 'Experimental',
  source: 'external',
  engine: 'my-engine',
  tipId: 'round-soft',
  size: 24,
  opacity: 0.8,
  spacing: 0.18,
  hardness: 0.4,
}

const painter = createPainter({
  view: document.querySelector('canvas') as HTMLCanvasElement,
  size: { width: 1024, height: 1024 },
  brushEngines: [engine],
  brushPresets: [preset],
})
```

真实的 WASM 或第三方笔刷引擎在完成加载状态、后端依赖与像素确定性校验前，建议标记为 `experimental`。

## 导入 `.myb`（MyPaint）预设

`parseMyPaintBrushPreset()` 可将 MyPaint 风格的 `.myb` 配置映射为 Saier `BrushPreset` 草稿，覆盖半径、不透明度、硬度、间距、涂抹强度与滞留长度等核心参数（定位为参数迁移桥梁，而非与 `libmypaint` 像素级一致）：

```ts
import { parseMyPaintBrushPreset } from '@saier/core'

const mybText = await file.text()
const preset = parseMyPaintBrushPreset(mybText, {
  id: 'mypaint-soft-pencil',
  name: 'Soft Pencil',
})

painter.brush.registerPreset(preset, { select: true })
```

## 便携 `.saierbrush` 资源包与 `.abr` 笔尖提取

Saier v2 提供自包含的 `saier.brush-package.v1` 格式（`.saierbrush` / `.saierbrushes.json`），可打包自定义灰度位图笔尖、无缝纸纹、作者与开源协议署名以及二改来源（`remixedFrom`）：

```ts
import {
  createBrushPackage,
  extractAbrBrushTips,
  installBrushPackage,
  parseBrushPackage,
  serializeBrushPackage,
} from '@saier/core'

// 导出包含自定义笔尖与纹理的笔刷包
const pkg = createBrushPackage([preset], {
  name: 'Ink Studio Pack',
  license: 'CC-BY-4.0',
  author: { name: 'Saier Artist' },
})
const json = serializeBrushPackage(pkg)

// 解析并安装到工作台
const parsed = parseBrushPackage(json)
installBrushPackage(parsed, { controller: painter.controller, selectFirst: true })

// 提取 Photoshop .abr (v6/v10) 灰度采样笔尖
const abrResult = extractAbrBrushTips(await abrFile.arrayBuffer())
```

## 笔刷工作室、标准缩略图与开源广场

- **笔刷工作室（`BrushStudioDialog`）**：可视化编辑笔尖形状（支持上传自定义灰度图）、圆度、随笔锋旋转、散布、抖动、纸纹颗粒与混色参数，并内置 `@saier/core` 实时试画板。
- **标准缩略图渲染（`renderBrushPreview`）**：每张笔刷卡片均在离屏 `TiledSurface` 上真实绘制 S 型压感曲线（涂抹笔刷支持双色混涂预览）。
- **开源笔刷广场与分享卡**：浏览 `CC0-1.0` / `CC-BY-4.0` 笔刷，支持在线试画、一键二改保留署名，或导出带二维码与 `saier-brush-package` 元数据块的 PNG 分享卡。
