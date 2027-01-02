# 云绘 Saier

[![NPM](https://img.shields.io/npm/v/saier.svg?style=flat-square)](https://www.npmjs.com/package/saier)
[![GitHub Release](https://img.shields.io/github/v/release/YunYouJun/saier?filter=studio-v*&label=Studio&style=flat-square)](https://github.com/YunYouJun/saier/releases)
[![Docs](https://img.shields.io/badge/docs-docs.saier.yunle.fun-2563eb?style=flat-square)](https://docs.saier.yunle.fun)
[![CI](https://img.shields.io/github/actions/workflow/status/YunYouJun/saier/ci.yml?branch=main&label=CI&style=flat-square)](https://github.com/YunYouJun/saier/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MPL--2.0-blue?style=flat-square)](./LICENSE)

[English](./README.md) | **简体中文**

**云绘（Saier）**是一个双路线的开源数字绘画平台：

- **桌面端旗舰 · `Saier Studio`（Rust + `wgpu`）**：约 **9 MB 级** 原生桌面客户端，专注高帧率数位板手绘、60s `.saier` 自动保存、`0.25px` 轨迹视频导出、23 工具 MCP AI 协绘（含可选 AI 清稿与离线矢量化）、Blender 5.2 实时桥接与 3D 烫金印刷样机预览。
- **独立 Web 引擎 & SDK · `Saier Web` & `saier`（TypeScript + PixiJS v8）**：独立的浏览器绘画运行时，专注零安装在线试画、快速水印工作台、OAuth 2.1 云房间互动，以及可嵌入其他 Web 应用的 `@saier/*` 开源 npm SDK。

## Links

|                               | URL                                                                     |
| ----------------------------- | ----------------------------------------------------------------------- |
| 🏠 **Landing / Homepage**     | <https://www.yunle.fun/apps/saier>                                      |
| 🖼️ **Web App / Preview**      | <https://saier.yunle.fun>                                               |
| 🎨 **云打样 YunMerch**        | <https://www.yunle.fun/apps/yunmerch>                                   |
| ✨ **制品工坊（在线试玩）**   | <https://saier.yunle.fun/merch/>                                        |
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

- **轻量原生引擎（零 Electron / 零内置 FFmpeg）**：纯 Rust LTO 编译（macOS `.dmg` 约 **9.6 MB** / 无头 CLI 约 **4.0–4.1 MB** / Blender 桥接约 **10 KB**），Windows 提供自包含 WinUI 3 + DX12 安装包与便携版。延时视频导出采用 `FFmpeg → macOS avconvert / Windows MediaFoundation H.264 MP4 → 内置 QuickTime .mov` 三级平滑回退。
- **原生 MCP（23 个工具）+ 可选 AI 清稿**：内置 `saier-studio mcp-stdio` 直连 Claude Desktop / Cursor / Codex CLI，基于 MVCC `proposal/*` 影子分支隔离作画（绝不锁 `main`）；可选 AI 清稿（Gemini / 本机 Codex CLI，API Key 托管系统钥匙串）提供 120Hz 红蓝 / 叠加 / 卷帘对比、离线线稿矢量化重绘与单步 `Cmd/Ctrl+Z` 撤回。
- **大画布与画意笔刷物理**：Linear 16-bit `256×256` CoW 稀疏瓦片、GPU Tile Atlas、Mipmap 抗锯齿与三级 LZ4 分页（支持 `10,000×10,000+` 多层画布）；内置 6 波段 Kubelka-Munk 光学颜料混色、水彩干湿扩散与吹干图层、非破坏性厚涂浮雕光照、色彩动力学、双笔刷、倾斜角动力学、SAI2 双模防抖（`0–15` / `S-1..S-7`）与 `.myb` / `.abr` / `.saierbrush` 生态。
- **专业工具链、色彩管理与格式互通**：11 种滤镜及液化 / 透视 / 4×4 网格变形实时 GPU 预览、可拖拽透视/椭圆尺手柄、画布直编文字（IME 组合态）、专注模式（`Tab`）自动淡出退出提示；ICC v2/v4 + Display P3 + CMYK 软打样；`.sai2` 只读导入、`.saier` 60s 自动保存、多图层 PSD 互通及 `studio-latest.json` 自动更新。
- **Blender 实时桥接与 3D 烫金样机**：内置 **3D 印刷样机与烫金预览**插件，调用本地 Blender 后台渲染折页、双面小卡与亚克力立牌（烫金/烫银/玫瑰金/镭射与局部 UV），支持导出 `.mp4` / `.png` / `.usdz` / `.blend`；并提供**一键按平台下载安装最新官方 Blender LTS**（优先复用本机已有安装，带多镜像回退与 SHA-256 校验，详见 [`addons/blender-saier-bridge`](./addons/blender-saier-bridge/README.md)）。

### 下载安装（Downloads）

- **网页直链下载页**：<https://saier.yunle.fun/download>（自动识别当前系统并展示版本与 SHA-256 摘要）
- **应用介绍与下载入口**：<https://www.yunle.fun/apps/saier>
- **所有历史版本与安装包**：<https://github.com/YunYouJun/saier/releases>
- **Release Manifest (`app-release-manifest.v1`)**：<https://dl.yunle.fun/saier/studio-latest.json>

| 平台 / 组件                       | 产物格式                                                                     | 参考体积           | 说明                                                                                                                                                                     |
| --------------------------------- | ---------------------------------------------------------------------------- | ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **macOS (Apple Silicon `arm64`)** | `Saier-Native-macos-arm64.dmg` / `.zip`                                      | 约 9.6 MB / 9.4 MB | 原生 SwiftUI + AppKit + Metal `Saier.app`（需 macOS 15+，静态链接 `saier-studio-ffi`）                                                                                   |
| **Windows (`x86_64`)**            | `Saier-Studio-windows-x86_64-setup.exe`<br>`Saier-Studio-windows-x86_64.zip` | 自包含             | 原生 WinUI 3 + DX12 安装包（`setup.exe` 注册 `.saier` / `.saierbrush` / `.psd` / `.sai2` 关联并支持单实例多标签）；便携 `.zip` 请完整解压到同一目录后运行 `SaierWin.exe` |
| **Headless CLI / MCP Server**     | `saier-studio-cli-linux-x86_64.tar.gz` / `windows-x86_64.zip`                | 约 4.1 MB / 4.0 MB | 无头 MCP stdio 服务（`saier-studio mcp-stdio`，23 个原生工具）                                                                                                           |
| **Blender 桥接与 3D 样机**        | `saier-studio-blender-bridge.zip`                                            | 约 10 KB           | 纯 Python 扩展，支持实时相机/通道同步与 3D 烫金印刷样机渲染（客户端内支持一键安装最新 LTS）                                                                              |

[代码签名政策 · Code signing policy](./CODE_SIGNING.md) · [Windows 0.4.0 签名核验记录](https://github.com/YunYouJun/saier/attestations/80811321)

macOS 0.4.0 安装包已签名并通过公证。Windows 0.4.0 提供签名核验记录，暂未嵌入 Authenticode 签名。安装前请先核验下载文件。

---

## Web 在线工作台与 SDK（Web Workspace & SDK）

[制品工坊](./apps/merch/README.md) 可独立部署，支持在电脑或手机上导入插画、选择模板、调整构图、预览 3D 样机与导出印刷文件。工坊和画板共用同一套制品模板。

- **Pixi-agnostic 光栅引擎**：`saier` 为默认绘画运行时，`@saier/core` 提供与渲染器解耦的瓦片光栅、笔刷、图层、锁透明、剪贴蒙版与亮度蒙版引擎，`@saier/pixi` 负责 PixiJS v8 显示与手势视口，`@saier/vue` 提供可复用控件，`@saier/shodo` 为实验性书法笔迹引擎。
- **在线工作台能力**：支持统一轨迹录制回放与重绘（`saier.trajectory.v1` / `.saier.trajectory.json`）、快速水印工作台（`/watermark-lab`）、IndexedDB 本地草稿崩溃恢复，以及基于 OAuth 2.1 的云端工程/笔刷库同步与多人共享房间。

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
  print/          # @saier/print — 跨平台制品几何、排版与刀模
  print-web/      # @saier/print-web — WebGL2 制品样机
  pixi/           # @saier/pixi — PixiJS v8 backends (RenderTexture + tile) & viewport
  vue/            # @saier/vue — Vue UI controls
  shodo/          # @saier/shodo — experimental calligraphy stroke engine
crates/           # Rust native engine (saier-{scene,brush,command,gpu,mcp,storage,timelapse,studio,studio-ffi})
apps/merch/         # 独立响应式制品工坊（在线试玩）
apps/merch-apple/   # 原生 iOS / iPadOS / macOS SwiftUI Liquid Glass + Metal 客户端（云打样 YunMerch）
apps/merch-windows/ # 原生 Windows WinUI 3 + Fluent 2 + DX12 客户端（云打样 YunMerch）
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
- **Architecture roadmap** (for contributors / coding agents): [`docs/design/`](./docs/design/index.md) — Web rewrite phases (`P0–P16`), [`docs/design/native-engine.md`](./docs/design/native-engine.md) (Rust + wgpu + MCP), and [`docs/design/release-engineering.md`](./docs/design/release-engineering.md). See also [`AGENTS.md`](./AGENTS.md).
- **Custom brushes**: [`docs/guide/custom-brushes.md`](./docs/guide/custom-brushes.md) covers runtime custom presets, external engine registration, and `.myb` preset mapping.

## Development

```bash
pnpm i
pnpm dev                        # run the Nuxt site (Web studio + /download)
pnpm dev:vue                    # lightweight Vue example sandbox
pnpm dev:merch                  # 制品工坊，默认端口 5176
pnpm build:merch                # 静态站产物位于 apps/merch/dist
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
