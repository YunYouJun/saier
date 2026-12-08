# 什么是云绘 / Saier？

**云绘**是云乐坊旗下绘画产品的中文名，英文名与开源项目名仍为 **Saier**。这一命名不改变 `saier` npm 包、`@saier/*` scope、API 或既有工程文件格式。

Saier 采用 **Web + Native 双轨并进** 的开源架构：

1. **Web 在线绘画运行时（`saier` / `@saier/*` + `site/`）**：基于 [PixiJS v8](https://pixijs.com/) 与渲染器解耦的瓦片光栅引擎（`@saier/core`），支持浏览器免安装即开即画、笔迹录制回放、快速水印工作台、OAuth 2.1 云同步（`auth.yunle.fun` + `storage.yunle.fun`）与多人云端房间。
2. **Saier Studio 原生桌面端（`crates/*` + `apps/macos`）**：面向高帧率数位板手绘与 AI 原生协同的 Rust + `wgpu` 引擎，提供预构建跨平台桌面端（`Saier.app` / `saier-studio.exe`）与源码可构建的 macOS 原生 SwiftUI / Metal 壳（`apps/macos`），支持 60 秒 `.saier` 自动保存、纯净后台延时 MP4 导出、无头 MCP stdio Server 与 Blender 5.2 LTS 实时桥接。

## 架构定位

> **`saier` — 兼顾 Web（`@saier/core` + PixiJS v8）与原生桌面（Rust + `wgpu` + MCP）的现代绘画运行时**，融合 SAI、Procreate 与 Krita 的画意手感，而不局限于单一软件的复刻。

在 Web SDK 中，PixiJS 负责视口平移/缩放/旋转、高 DPI 显示、图层合成、GPU 滤镜与选框叠加；画笔运算、稀疏瓦片、混合模式、蒙版与撤销全部收口在与 Pixi 解耦的 `@saier/core` 中。在桌面端，`Saier Studio` 使用 Rust + `wgpu` 原生执行栅格/矢量计算与 MVCC 场景图。

如需深入底层设计或参与贡献，请阅读 [设计总览](/design/) 与 [原生引擎架构](/design/native-engine)。

## 包与原生 Crate 一览

| 包 / 模块                                                                     | 说明                                                                                             |
| ----------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| [`saier`](https://github.com/YunYouJun/saier/tree/main/packages/saier)        | 统一入口库：集成 Painter、画板、笔刷、橡皮、图层与历史记录                                       |
| [`@saier/core`](https://github.com/YunYouJun/saier/tree/main/packages/core)   | 与 Pixi 无关的光栅引擎（笔刷 / 瓦片画布 / 混色 / 文档 / 撤销 / 输入采样）                        |
| [`@saier/pixi`](https://github.com/YunYouJun/saier/tree/main/packages/pixi)   | PixiJS v8 后端（RenderTexture + 瓦片后端）与视口交互                                             |
| [`@saier/vue`](https://github.com/YunYouJun/saier/tree/main/packages/vue)     | Vue 3 工作台 UI 组件（工具栏 / 属性条 / 图层面板 / 笔刷工作室与开源广场）                        |
| [`@saier/shodo`](https://github.com/YunYouJun/saier/tree/main/packages/shodo) | 实验性日系书法笔迹引擎（笔锋动力学实验场）                                                       |
| [`crates/*`](https://github.com/YunYouJun/saier/tree/main/crates)             | Rust 原生引擎工作区（`saier-{scene,brush,command,gpu,mcp,storage,timelapse,studio,studio-ffi}`） |
| [`apps/macos`](https://github.com/YunYouJun/saier/tree/main/apps/macos)       | macOS 原生 SwiftUI + AppKit + Metal 桌面壳                                                       |

## 核心特性

- ⚡ **双端工作台**：既可在浏览器打开即画，也可下载原生 macOS / Windows 客户端
- 📦 **PixiJS v8 + 瓦片光栅核心**：256×256 瓦片撤销、真橡皮、锁透明、剪贴蒙版与亮度蒙版
- 🖌️ **画意手感与混色**：压感曲线、SAI2 双模防抖、水彩湿混色、涂抹、纸纹与 `.myb` / `.abr` / `.saierbrush`
- 🎬 **双模录制与延时**：Web `saier.stroke-log.v1` 独立回放 + 桌面端 Commit 驱动 MP4/MOV 延时导出
- 🤖 **MCP + Blender 5.2 桥接**：JSON-RPC MCP 原语、`proposal/*` 影子分支与 Blender 相机/深度实时联动

## 下一步

- [与 SAI / Procreate / Krita 对比](/guide/comparisons) — 跨平台、~9 MB 极轻体积、macOS 原生适配与 MCP 差异分析
- [客户端下载 (Saier Studio)](/guide/download) — 下载 macOS / Windows 安装包与校验摘要
- [Saier Studio 桌面端指南](/guide/studio-guide) — 快捷键方案、`.saier` 自动保存、PSD 与延时导出
- [MCP AI 协绘接入指南](/guide/mcp-agent) — 在 Claude Desktop / Cursor / Codex CLI 中直控画布
- [特色功能与亮点](/guide/features) — 全量功能与宣传片分镜参考
- [快速上手 (SDK & 源码开发)](/guide/getting-started) — 安装 Web SDK 或本地运行仓库
