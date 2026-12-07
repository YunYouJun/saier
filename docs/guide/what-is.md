# What is 云绘 / Saier?

**云绘**是云乐坊旗下在线绘画产品的中文名，英文名与开源项目名仍为 **Saier**。这次命名不改变 `saier` npm 包、`@saier/*` scope、API 或已有文件格式。

Saier is an **elegant online painting runtime** built on
[PixiJS](https://pixijs.com/). It provides the building blocks of a drawing application — a
pannable / zoomable board, pressure-aware brush and eraser, image import with transform
handles, selection, and undo / redo.

## Where it is heading

The project is being repositioned from **"a PixiJS brush library"** into:

> **`saier` — an elegant online painting runtime powered by PixiJS,** recreating the painterly feel of tools like SAI / Procreate / Krita on the web (SAI is one reference among several, not a clone).

PixiJS stays responsible for what it is great at — viewport, zoom / pan / rotate,
high-DPI display, layer compositing, GPU filters, cursor and selection overlays. The
actual painting data, brushes, layers and undo move into a **Pixi-agnostic raster engine**
(`core`), so the ceiling of the drawing experience is no longer bound by PixiJS
`Graphics`.

If you want to understand the architecture or contribute to the rewrite, start with the
[Design Overview](/design/).

## Packages

| Package                                                                     | Description                                                                 |
| --------------------------------------------------------------------------- | --------------------------------------------------------------------------- |
| [`saier`](https://github.com/YunYouJun/saier/tree/main/packages/saier)      | Umbrella library: painter, board, brush, eraser, layers, history            |
| [`@saier/core`](https://github.com/YunYouJun/saier/tree/main/packages/core) | Pixi-agnostic raster engine (brush / surface / document / undo / input)     |
| [`@saier/pixi`](https://github.com/YunYouJun/saier/tree/main/packages/pixi) | Pixi backends (RenderTexture + tile) and viewport                           |
| `@saier/vue`                                                                | Vue UI controls (toolbar / options / layer panel / preset picker)           |
| `@saier/shodo`                                                              | Experimental Japanese-calligraphy stroke engine (brush dynamics playground) |

## Features

- 📦 **PixiJS v8** rendering and event system
- 🖌️ Brush & eraser with pointer **pressure** support
- 🧰 Runtime custom brush presets and external brush-engine slots
- 🧱 Layer & transform handles (scale / rotate / move) for imported images
- ↩️ Undo / redo history
- 🖼️ Image drag-and-drop import
- ⌨️ Keyboard shortcuts

## Next Steps

- [特色功能与亮点](/guide/features) — 录屏绘制、自动保存、云同步、AI 协同与宣传视频参考分镜
- [Getting Started](/guide/getting-started) — install and run
- [Custom Brushes](/guide/custom-brushes) — runtime presets, external engines, and `.myb` mapping
- [Design Overview](/design/) — current architecture, target architecture, and why
- [Roadmap](/design/roadmap) — the phased execution plan
