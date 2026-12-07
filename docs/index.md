---
layout: home

hero:
  name: "云绘"
  text: "Saier · 优雅的在线画板"
  tagline: 云乐坊旗下的在线绘画工作台 —— 融合 SAI / Procreate / Krita 之长，把画意手感搬到 web（PixiJS 显示 + 可脱离 Pixi 的 raster 引擎）
  image:
    src: https://yunlefun-cos-1253292018.cos.ap-shanghai.myqcloud.com/desktop/app-icons/v1/pixi-painter.webp
    alt: 云绘 Saier
  actions:
    - theme: brand
      text: Get Started
      link: /guide/getting-started
    - theme: alt
      text: Roadmap →
      link: /design/roadmap
    - theme: alt
      text: View on GitHub
      link: https://github.com/YunYouJun/saier

features:
  - icon: 🎨
    title: PixiJS-powered
    details: Viewport, zoom / pan / rotate, layer compositing and GPU rendering on top of PixiJS v8.
  - icon: 🖌️
    title: Brush · Eraser · Layers
    details: Pressure-aware tools, selection & transform handles, image import, undo / redo.
  - icon: 🧱
    title: Raster-first core
    details: Brush, undo, layer and file operations run on a swappable raster / tile engine — see the Design section.
  - icon: 📐
    title: Pixi-agnostic engine
    details: Brush, surface, document and undo live in core; PixiJS is just one display backend.
---

## Quick Start

**云绘**是产品的中文名，英文名与开源项目名仍为 **Saier**。`saier` 与 `@saier/*` 包名、API 及文件格式标识保持不变。

```bash
pnpm add saier
```

```ts
import { createPainter } from 'saier'

const painter = createPainter({
  view: document.querySelector('#canvas') as HTMLCanvasElement,
  size: { width: 768, height: 768 },
})

await painter.init()
painter.useTool('brush')
```

## Status

Saier is under active architectural evolution — from a PixiJS brush demo into a
**elegant, multi-inspiration web painting runtime** (synthesizing SAI / Procreate / Krita). The full plan lives in the [Design](/design/) section,
written to be executed phase-by-phase by humans or coding agents.

- ✨ [特色功能与亮点（含宣传视频分镜参考）](/guide/features) — 录屏绘制、自动保存、云同步、AI 协同与双端能力全景
- 🗺️ [Roadmap (P0–P14)](/design/roadmap) — the ordered execution plan
- 🖌️ [Custom Brushes](/guide/custom-brushes) — runtime custom presets, external engines, and `.myb` mapping
- 🧩 [Core Interfaces](/design/interfaces) — the contracts between `core` and the Pixi adapter
- 🧭 [Decisions (ADR)](/design/decisions) — key architectural calls and why
