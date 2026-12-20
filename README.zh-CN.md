# 云绘 Saier

[![NPM](https://img.shields.io/npm/v/saier.svg?style=flat-square)](https://www.npmjs.com/package/saier)
[![GitHub Release](https://img.shields.io/github/v/release/YunYouJun/saier?filter=studio-v*&label=Studio&style=flat-square)](https://github.com/YunYouJun/saier/releases)
[![Docs](https://img.shields.io/badge/docs-docs.saier.yunle.fun-2563eb?style=flat-square)](https://docs.saier.yunle.fun)
[![CI](https://img.shields.io/github/actions/workflow/status/YunYouJun/saier/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/YunYouJun/saier/actions/workflows/ci.yml)
[![Rust CI](https://img.shields.io/github/actions/workflow/status/YunYouJun/saier/rust.yml?branch=main&label=Rust&style=flat-square)](https://github.com/YunYouJun/saier/actions/workflows/rust.yml)
[![License](https://img.shields.io/badge/license-MPL--2.0-blue?style=flat-square)](./LICENSE)

[English](./README.md) | **简体中文**

**云绘（Saier）**是一个双路线的开源数字绘画平台：

- **桌面端旗舰 · `Saier Studio`（Rust + `wgpu`）**：约 **9 MB 级** 原生桌面客户端，专为高帧率数位板手绘、60s `.saier` 自动保存、`0.25px` 轨迹录制、22 工具 MCP AI 协绘（含可选 AI 清稿勾线与离线线稿矢量化）与 Blender 5.2 实时桥接打造。
- **独立 Web 引擎 & SDK · `Saier Web` & `saier`（TypeScript + PixiJS v8）**：独立的浏览器绘画运行时，专注零安装在线试画、快速水印工作台、OAuth 2.1 云房间互动，以及可嵌入其他 Web 应用的 `@saier/*` 开源 npm SDK。

## Links

|                               | URL                                                                     |
| ----------------------------- | ----------------------------------------------------------------------- |
| 🏠 **Landing / Homepage**     | <https://www.yunle.fun/apps/saier>                                      |
| 🖼️ **Web App / Preview**      | <https://saier.yunle.fun>                                               |
| 💻 **Native Client Download** | <https://saier.yunle.fun/download>                                      |
| 📦 **GitHub Releases**        | <https://github.com/YunYouJun/saier/releases>                           |
| 📖 **Docs**                   | <https://docs.saier.yunle.fun> (mirror: <https://saier-docs.pages.dev>) |
| 📦 **npm**                    | <https://www.npmjs.com/package/saier>                                   |

> The production Nuxt app (`site/`) is deployed on EdgeOne Pages.
> Cloudflare Pages hosts the VitePress docs (`docs/`) and the app mirror at <https://saier.pages.dev>.
> These deployments follow this repository's `main` branch. The app mirror has separate feature configuration.

---

## Saier Studio 原生桌面客户端（Native Desktop Client）

面向专业插画长会话创作与 AI 原生协同的桌面客户端，基于 Rust + `wgpu`（Metal / Vulkan / DX12）构建：

### 原生桌面形态

- **macOS 旗舰（`apps/macos` + `crates/saier-studio-ffi` → `Saier.app`）**：原生 SwiftUI + AppKit（`NSApp.mainMenu` 与悬浮 `NSPanel` 工具窗）+ `CAMetalLayer` / `wgpu`（Apple Silicon · macOS 15+）。
- **Windows 旗舰（`apps/windows` + `crates/saier-studio-ffi` → `SaierWin.exe`）**：自包含原生 WinUI 3 + Fluent 2 + DX12 `SwapChainPanel`，支持 240Hz+ `CoreIndependentInputSource` 独立输入线程与 Wintab 回退。
- **Linux / 跨平台源码壳（`crates/saier-studio`）**：Rust + `SDL3` + `wgpu` + `egui` 工作台与无头 MCP CLI（`saier-studio mcp-stdio`）。

### 原生端核心特性

- **轻量原生引擎（零 Electron / 零内置 FFmpeg）**：基于纯 Rust LTO 编译（`macOS .dmg` 约 **9.6 MB** / 无头 MCP CLI 约 **4.0–4.1 MB** / Blender 桥接仅 **10 KB**），Windows 提供零前置依赖的**自包含 WinUI 3 安装包与便携版**；不打包 Electron/Chromium 或静态 FFmpeg（延时导出采用 `FFmpeg → macOS avconvert / Windows MediaFoundation 原生硬件 H.264 MP4 → 内置 QuickTime .mov` 三级回退），冷启动极快。
- **原生 MCP 协议 · 22 个工具直控画布 + 可选 AI 清稿与线稿矢量化**：内置无头 JSON-RPC 2.0 MCP Server（`saier-studio mcp-stdio`，含 `raster_vectorize_to_layer`），直连 Claude Desktop / Cursor / Codex CLI；同时提供默认关闭、零模型权重的**可选 AI 清稿勾线**（统一接入 Gemini Nano Banana 3 原生透明线稿与本机 Codex CLI，API Key 托管系统钥匙串），配合 **120Hz GPU 红蓝对比 / 叠加 / 分屏卷帘**、防漂移对齐、**纯 Rust 确定性线稿矢量化与当前笔刷重绘 / 逐笔勾线演示**、单步 `Cmd/Ctrl+Z` 整包撤回与纯净延时过滤，不锁 `main` 主画布、绝不覆盖原草稿。
- **GPU Tile Atlas、Mipmap 抗锯齿与三级 LZ4 换出**：Linear 16-bit `256×256` CoW 稀疏瓦片池配合 GPU Tile Atlas 与 `CpuResident → CompressedLz4 → Evicted` 三级内存分页（支持 10,000×10,000+ 多图层画布突破单纹理上限），并内置增量 Mipmap 金字塔抗锯齿，缩小或旋转画布时细线稿依然锐利无摩尔纹。
- **光学颜料混色、真实水彩扩散、厚涂浮雕（Impasto）与色彩动力学 / 双笔刷**：CPU 与 GPU 同构的 **6 波段光谱 Kubelka-Munk 光学颜料混色**（零专有 LUT，黄+蓝自然混绿）、纸纹驱动的**真实水彩干湿毛细扩散 / 凹谷沉淀 / 水痕回流与一键吹干图层**、非破坏性 3D 法线**厚涂油画与刮刀浮雕光照**、确定性**色彩动力学（随机/压感/速度/前背景色混色抖动）与 CPU/GPU 双笔刷（4 种混合模式 + `.saierbrush` 往返）**，配合完整笔锋倾斜角（Tilt / Azimuth）动力学、SAI2 双模防抖（`0–15` + `S-1..S-7` 牵引绳）、GPU Compute 加速的纹理/200px+ 湿画混色笔刷及 `.myb` / `.abr` / `.saierbrush` 生态。
- **专业绘画工具链与画布直编**：11 种滤镜与液化 / 透视 / 4×4 网格变形实时 GPU 预览；透视尺 / 椭圆尺画布直接拖拽手柄；画布内直接编辑文字（系统 IME Preedit、可变字重、旋转缩放手柄）；参考图浮窗、逐帧动画洋葱皮、封闭填色与矢量交点擦除。
- **全链路色彩管理与 CMYK 软打样**：支持 PNG / JPEG / PSD 的 ICC v2/v4 Profile 导入读取与导出嵌入，支持 `sRGB` / `Display P3` / `Adobe RGB` / `Rec.2020` 工作色域、原生 Display P3 渲染与实时 CMYK 软打样（`Japan Color 2001`、`FOGRA39`、`SWOP v2`、`Uncoated Newsprint`，含色域溢出警告与纸白模拟）。
- **`.sai2` 原生只读导入、工程管理与 3D 桥接**：支持 `.sai2` 原生工程**只读导入**（栅格层、分组、蒙版、21 种混合模式、`liwk` 矢量钢笔线稿与 `pers` 透视尺及兼容性诊断报告；后续保存为 `.saier` 或导出 `.psd`），SQLite WAL 增量 `.saier` 60 秒后台自动保存/崩溃恢复、多图层 PSD 读写互通、Commit 驱动纯净延时导出、Blender 5.2 LTS 实时桥接（[`addons/blender-saier-bridge`](./addons/blender-saier-bridge/README.md)）及 `studio-latest.json` 自动更新。

### 下载安装（Downloads）

- **网页直链下载页**：<https://saier.yunle.fun/download>（自动识别当前系统并展示版本与 SHA-256 摘要）
- **应用介绍与下载入口**：<https://www.yunle.fun/apps/saier>
- **所有历史版本与安装包**：<https://github.com/YunYouJun/saier/releases>
- **Release Manifest (`app-release-manifest.v1`)**：<https://dl.yunle.fun/saier/studio-latest.json>

| 平台 / 组件                       | 产物格式                                                                     | 参考体积           | 说明                                                                                                                                                                     |
| --------------------------------- | ---------------------------------------------------------------------------- | ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **macOS (Apple Silicon `arm64`)** | `Saier-Native-macos-arm64.dmg` / `.zip`                                      | 约 9.6 MB / 9.4 MB | 原生 SwiftUI + AppKit + Metal `Saier.app`（需 macOS 15+，静态链接 `saier-studio-ffi`）                                                                                   |
| **Windows (`x86_64`)**            | `Saier-Studio-windows-x86_64-setup.exe`<br>`Saier-Studio-windows-x86_64.zip` | 自包含             | 原生 WinUI 3 + DX12 安装包（`setup.exe` 注册 `.saier` / `.saierbrush` / `.psd` / `.sai2` 关联并支持单实例多标签）；便携 `.zip` 请完整解压到同一目录后运行 `SaierWin.exe` |
| **Headless CLI / MCP Server**     | `saier-studio-cli-linux-x86_64.tar.gz` / `windows-x86_64.zip`                | 约 4.1 MB / 4.0 MB | 无头 MCP stdio 服务（`saier-studio mcp-stdio`，22 个原生工具）                                                                                                           |
| **Blender 5.2 LTS Bridge**        | `saier-studio-blender-bridge.zip`                                            | 约 10 KB           | 纯 Python 标准库扩展插件，配合桌面端实时同步白模相机与深度/遮罩通道                                                                                                      |

[代码签名政策 · Code signing policy](./CODE_SIGNING.md) · [Windows 0.4.0 签名核验记录](https://github.com/YunYouJun/saier/attestations/80811321)

macOS 0.4.0 安装包已签名并通过公证。Windows 0.4.0 提供签名核验记录，暂未嵌入 Authenticode 签名。安装前请先核验下载文件。

---

## Web 在线工作台与 SDK（Web Workspace & SDK）

- **Pixi-agnostic 光栅引擎**：`saier` 为默认绘画运行时，`@saier/core` 提供与渲染器解耦的瓦片光栅、笔刷、图层、锁透明、剪贴蒙版与亮度蒙版引擎，`@saier/pixi` 负责 PixiJS v8 显示与手势视口，`@saier/vue` 提供可复用控件，`@saier/shodo` 为实验性书法笔迹引擎。
- **在线工作台能力**：支持语义笔迹录制回放（`saier.stroke-log.v1`）、快速水印工作台（`/watermark-lab`）、IndexedDB 本地草稿崩溃恢复，以及基于 OAuth 2.1 的云端工程/笔刷库同步与多人共享房间。

### Usage

```bash
pnpm add saier
```

```ts
import { createPainter } from 'saier'

const painter = createPainter({
  // PIXI.Application view
  view: document.querySelector('#canvas') as HTMLCanvasElement,
  size: { width: 800, height: 600 },
})

await painter.init()
painter.useTool('brush')
```

### Legacy package name

`pixi-painter` is the previous npm package name. New integrations should install `saier`; the release plan keeps `pixi-painter` only as a deprecated compatibility alias.

---

## Monorepo Layout

```text
packages/
  saier/          # umbrella library (painter, board, brush, eraser, layers, history; re-exports core + pixi)
  core/           # @saier/core — Pixi-agnostic raster engine
  pixi/           # @saier/pixi — PixiJS v8 backends (RenderTexture + tile) & viewport
  vue/            # @saier/vue — Vue UI controls
  shodo/          # @saier/shodo — experimental calligraphy stroke engine
crates/           # Rust native engine (saier-{scene,brush,command,gpu,mcp,storage,timelapse,studio,studio-ffi})
apps/macos/       # Native macOS SwiftUI + AppKit + Metal desktop shell (links saier-studio-ffi)
addons/           # Blender 5.2 LTS live bridge extension (addons/blender-saier-bridge)
schemas/          # Shared TS <-> Rust JSON schemas (MCP, presets, project, release manifest)
site/             # Nuxt 4 web studio & /download page (see site/README.md)
docs/             # VitePress documentation (guide + design/roadmap)
examples/         # Vue / React integration examples
```

## Documentation

- **Guide & Design docs**: <https://docs.saier.yunle.fun> — or run `pnpm docs:dev` (VitePress site under [`docs/`](./docs))
- **Client Downloads Guide**: [`docs/guide/download.md`](./docs/guide/download.md) — direct installers, SHA-256 verification, and building native clients from source.
- **Saier Studio Desktop Guide**: [`docs/guide/studio-guide.md`](./docs/guide/studio-guide.md) — shortcut presets (`Saier` / `SAI2` / `CSP` / `Photoshop`), `.saier` autosave, PSD I/O, and timelapse MP4 export.
- **MCP AI Collaboration Guide**: [`docs/guide/mcp-agent.md`](./docs/guide/mcp-agent.md) — connecting `saier-studio mcp-stdio` to Claude Desktop / Cursor / Codex CLI and MVCC shadow-branch review.
- **Blender 5.2 Live Bridge Guide**: [`docs/guide/blender-bridge.md`](./docs/guide/blender-bridge.md) — extension setup, live viewport/Freestyle passes, and perspective sync.
- **Features & Showcase**: [`docs/guide/features.md`](./docs/guide/features.md) — dual-track Web + Studio capabilities overview.
- **Architecture roadmap** (for contributors / coding agents): [`docs/design/`](./docs/design/index.md) — Web rewrite phases (`P0–P15`), [`docs/design/native-engine.md`](./docs/design/native-engine.md) (Rust + wgpu + MCP), and [`docs/design/release-engineering.md`](./docs/design/release-engineering.md). See also [`AGENTS.md`](./AGENTS.md).
- **Custom brushes**: [`docs/guide/custom-brushes.md`](./docs/guide/custom-brushes.md) covers runtime custom presets, external engine registration, and `.myb` preset mapping.

## Development

```bash
pnpm i
pnpm dev                        # run the Nuxt site (Web studio + /download)
pnpm dev:vue                    # lightweight Vue example sandbox
pnpm docs:dev                   # VitePress docs site
pnpm rust:check                 # cargo fmt + clippy + test --workspace
pnpm studio:desktop             # run native SDL3 + wgpu + egui desktop studio
pnpm studio:macos:bundle        # bundle native SwiftUI + Metal macOS SaierNative.app
pnpm studio:macos:native        # build FFI & run native macOS SwiftUI app
pnpm studio:macos:native:bundle # alias of studio:macos:bundle
pnpm studio:mcp                 # run headless native MCP stdio server
```

## License

MPL-2.0 ❤ [YunYouJun](https://github.com/YunYouJun)
