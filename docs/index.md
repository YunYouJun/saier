---
layout: home

hero:
  name: "云绘"
  text: "Saier · 原生绘画工作台"
  tagline: 约 9 MB 纯 Rust 原生客户端（零 Electron）+ 原生 21 工具 MCP AI 协绘 + Blender 5.2 实时桥接（另提供轻量 Web 体验版）
  image:
    src: https://yunlefun-cos-1253292018.cos.ap-shanghai.myqcloud.com/desktop/app-icons/v1/pixi-painter.webp
    alt: 云绘 Saier
  actions:
    - theme: brand
      text: 下载客户端 (Studio)
      link: /guide/download
    - theme: alt
      text: 快速上手
      link: /guide/getting-started
    - theme: alt
      text: Web 体验版 (Preview)
      link: https://saier.yunle.fun
    - theme: alt
      text: GitHub
      link: https://github.com/YunYouJun/saier

features:
  - icon: 🪶
    title: 约 9 MB 极致轻量体积
    details: macOS .dmg 仅约 9.6 MB、Windows .zip 约 8.7 MB、无头 CLI 约 4 MB；纯 Rust + wgpu，零 Electron/Chromium 臃肿与内置 FFmpeg，毫秒级冷启动。
  - icon: 🤖
    title: 原生 MCP 协议 · AI 协同作画
    details: 内置 saier-studio mcp-stdio，开放 21 个原生 JSON-RPC 2.0 工具直连 Claude / Cursor / Codex，支持 MVCC 影子分支分屏验收与单步 Cmd/Ctrl+Z 撤回。
  - icon: ⚡
    title: Rust + wgpu 高刷原生引擎
    details: Linear 16-bit 稀疏瓦片池、SDL3 原生压感直采、60s SQLite .saier 自动保存、多图层 PSD 互通，以及 0.25px 增量轨迹录制与极小体积纯画布 MP4/MOV 导出。
  - icon: 🖌️
    title: 画意手感与开放笔刷生态
    details: SAI2 双模牵引绳防抖（S-1..S-7）、水彩湿混色、涂抹与纸纹颗粒，支持 .saierbrush / .myb / .abr 导入及 SAI2 / CSP / PS 快捷键。
  - icon: 🎨
    title: PixiJS v8 Web 体验版（持续完善中）
    details: 零安装浏览器在线试玩与 @saier/* 前端 SDK 演示，涵盖基础绘制、快速水印工作台、IndexedDB 草稿恢复与云端共享房间；完整主力绘画体验请使用桌面客户端。
  - icon: 🧊
    title: Blender 5.2 LTS 实时桥接
    details: 约 10 KB 纯 Python 标准库扩展插件，实时同步 3D 相机透视尺与视口 / Freestyle / 深度遮罩通道。
---

<div class="saier-home-showcase">
  <ClientOnly>
    <SaierHeroShowcase />
  </ClientOnly>
</div>

## 桌面客户端 vs Web 版

::: tip 推荐优先使用桌面客户端
当前核心研发重心在 **原生桌面客户端（Saier Studio）**，面向完整专业绘画、AI 原生协绘与 3D 联动；Web 版（[`saier.yunle.fun`](https://saier.yunle.fun)）定位为零安装体验版与 `@saier/*` 前端引擎演示，功能仍在持续完善中。
:::

| 维度               | 桌面客户端（Saier Studio · 主力推荐）                                                                                              | Web 版（Preview · 持续完善中）                                            |
| ------------------ | ---------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| **定位与状态**     | 主力原生绘画工作台，功能完整、持续高频迭代                                                                                         | 零安装浏览器轻量体验版 & `@saier/*` 前端 SDK 演示，部分能力仍在补齐       |
| **引擎与分发**     | 纯 Rust + `wgpu`（macOS 原生 SwiftUI / 跨平台 SDL3），约 9 MB 安装包，零 Electron                                                  | PixiJS v8 + `@saier/core` / `@saier/pixi`，打开浏览器即用                 |
| **绘画核心能力**   | 原生数位板压感、Linear 16-bit 稀疏瓦片、SAI2 双模防抖（`S-1..S-7`）、水彩湿混色、涂抹、纸纹及 `.saierbrush` / `.myb` / `.abr` 导入 | 基础笔刷族、实验性书法引擎（`/shodo`）、视口缩放/旋转手势与自定义笔刷映射 |
| **AI 与 3D 生态**  | 内置 `saier-studio mcp-stdio`（21 个原生工具 + MVCC 影子分支对比验收）与 Blender 5.2 LTS 实时桥接                                  | 暂不含本地原生 MCP 与 Blender 实时桥接                                    |
| **工程与特色功能** | `.saier` SQLite 增量存盘、60s 自动保存、多图层 PSD 导入导出、纯净画布延时 MP4/MOV 导出                                             | IndexedDB 本地草稿防丢恢复、OAuth 2.1 云同步、共享房间与快速水印工作台    |
| **直达入口**       | [下载客户端 (Saier Studio)](/guide/download) · [桌面端指南](/guide/studio-guide)                                                   | [打开 Web 体验版](https://saier.yunle.fun)                                |

[查看完整双端功能矩阵 →](/guide/features)

## Web SDK 快速集成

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

## 导航与文档入口

- 💻 [客户端下载 (Saier Studio)](/guide/download) — macOS / Windows 安装包、Headless CLI/MCP 与 Blender 5.2 桥接插件
- 🖥️ [Saier Studio 桌面端指南](/guide/studio-guide) — SAI2/CSP/PS 快捷键预设、`.saier` 自动保存、PSD 互通与延时视频导出
- 🤖 [MCP AI 协绘接入指南](/guide/mcp-agent) — 接入 Claude Desktop / Cursor / Codex CLI 与 MVCC 影子分支验收
- 🧊 [Blender 5.2 实时桥接指南](/guide/blender-bridge) — 扩展安装、视口/Freestyle 通道与透视尺对齐
- ✨ [特色功能与亮点（含宣传视频分镜）](/guide/features) — 双端能力全景对比
- ⚖️ [与 SAI / Procreate / Krita 对比](/guide/comparisons) — 跨平台、极轻体积性能、macOS 原生 UI 与 MCP 差异分析
- 🗺️ [架构演进路线图 (P0–P15)](/design/roadmap) · [原生引擎架构](/design/native-engine) · [跨平台发版规范](/design/release-engineering)
