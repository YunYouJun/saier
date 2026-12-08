---
title: 与 SAI / Procreate / Krita 对比
---

# 云绘 Saier vs. SAI / Procreate / Krita

**云绘 Saier** 的初衷并不是去简单复刻某一款既有软件，而是吸收 **SAI 的轻快与防抖手感**、**Procreate 的直觉画感与纯净延时** 以及 **Krita 的开源与开放生态** 之所长，并在以下四个核心方向走出自己的差异化路线：

1. **真跨平台覆盖（Web + macOS + Windows + Linux CLI）** —— 既能在浏览器零安装即开即画，也能离线运行原生桌面客户端；
2. **约 9 MB 极致体积与 Rust + `wgpu` 原生性能** —— 告别动辄数百 MB 的 Electron / 大型框架运行时；
3. **macOS 原生桌面 UI 深度适配** —— 同时提供预构建 Metal GPU 桌面版（`Saier.app`）与基于 SwiftUI + AppKit + `CAMetalLayer` 的原生 macOS 桌面壳（`SaierNative.app`）；
4. **原生 21 工具 MCP AI 协绘 + 0.25px 轨迹录制** —— 无需外接插件即可让 AI 在影子分支作画，并支持零 FFmpeg 捆绑的极小体积纯净延时视频导出。

---

## 全景对比表（核心维度一览）

| 维度                       | 云绘 Saier (`Web + Saier Studio`)                                                                                                                                   | Easy Paint Tool SAI / SAI2                                      | Procreate                                       | Krita                                                             |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------- | ----------------------------------------------- | ----------------------------------------------------------------- |
| **平台覆盖**               | **Web（任意浏览器）+ macOS (`arm64`) + Windows (`x64`) + Linux Headless CLI**                                                                                       | 仅 Windows（macOS 需 Wine / 虚拟机）                            | 仅 iPadOS（无 macOS / Windows / Web 桌面端）    | Windows / macOS / Linux / Android（无浏览器 Web 版）              |
| **安装包体积与冷启动**     | **macOS `.dmg` 约 9.6 MB / Windows `.zip` 约 8.7 MB / MCP CLI 约 4 MB**（零 Electron、零静态 FFmpeg 打包，毫秒级冷启动）                                            | 数 MB 级，同样以极快启动著称                                    | 百 MB 级 App Store 发行（依赖 iPadOS 封闭生态） | 数百 MB 级 Qt + C++ 安装包与依赖树，冷启动相对更重                |
| **macOS 原生 UI 适配**     | **双形态**：预构建自包含 `wgpu` Metal `Saier.app`，以及源码可构建的原生 **SwiftUI + AppKit (`NSApp.mainMenu` / 悬浮 `NSPanel`) + `CAMetalLayer`** `SaierNative.app` | 无原生 macOS 版本                                               | 无 macOS 版本                                   | 基于跨平台 Qt 框架，界面以通用桌面组件为主                        |
| **核心渲染与画意手感**     | Rust + `wgpu`（16-bit 线性稀疏瓦片）+ Web PixiJS v8；内置 **SAI2 双模防抖（`S-1..S-7` 牵引绳）**、水彩湿混色、纸纹与 4 套快捷键预设                                 | 轻量化 CPU 线条与经典的防抖/混色笔感，但缺少跨平台 GPU 计算管线 | 极流畅的 Metal 触控手绘与直观笔刷库             | 极其丰富的 C++ 笔刷引擎与 CMYK/HDR 等专业影视印刷管线             |
| **轨迹录制与视频导出**     | **Commit 驱动纯净后台录制 + `0.25px` 增量轨迹 + `zstd` 压缩**；三级极简导出（FFmpeg → macOS `avconvert` → 内置纯 Rust `.mov`），Web 端支持 `stroke-log.v1` 语义回放 | 无原生延时录像与轨迹导出                                        | 内置无遮挡纯净延时（30s / 完整版）              | 内置 Recorder Docker（导出帧序列，合成视频通常需外部配置 FFmpeg） |
| **原生 AI 协同与 3D 桥接** | **内置无头 `saier-studio mcp-stdio`（21 个原生工具）** + MVCC `proposal/*` 影子分支分屏验收 + 单步 `Cmd/Ctrl+Z` 撤回 + **10 KB Blender 5.2 Bridge**                 | 无原生 AI 协议与 3D 相机桥接                                    | 无原生 MCP 与外部桌面 Agent 协同协议            | 依赖第三方 Python 插件调用外部生成模型，无引擎级 MVCC 影子分支    |
| **开源协议与 Web 嵌入**    | **MPL-2.0 开源**，直接提供 `saier` / `@saier/*` npm SDK 可嵌入任意 Web/Vue/React 应用                                                                               | 闭源商业授权（买断制，核心作者独立维护）                        | 闭源商业 App（一次性买断）                      | GPL-3.0 开源桌面应用（未提供浏览器端独立 JS/TS 运行时 SDK）       |

---

## 分软件深度对比

### 1. 对比 SAI / SAI2：承袭手感，突破单平台边界

**SAI / SAI2** 是无数插画师的“白月光”：启动快、占内存极小、`S-1..S-7` 牵引绳与平滑防抖至今依然是行业标杆。

- **云绘继承了什么**：同样追求极致轻快（`Windows .zip` 仅 **约 8.7 MB**、冷启动零负担），在原生端和 Web 端都内置了 **SAI2 双模抖动修正（`0–15` 加权平滑 + `S-1..S-7` 牵引绳）**、SAI2 习惯快捷键预设（如经典 `D` 取消选区），以及“亮度转透明”等老画师高频工作流。
- **云绘补齐了什么**：
  1. **原生跨越 macOS 与 Web**：不需要再在 Mac 上折腾虚拟机或转译层，Apple Silicon Mac 与浏览器开箱即用；
  2. **原生延时与轨迹录制**：画完即可导出纯净无遮挡的 30s / 逐笔轨迹视频，不再依赖 OBS 录屏软件；
  3. **现代工程安全与 AI 协同**：支持 SQLite WAL `.saier` 60 秒后台自动保存、`.myb` / `.abr` / `.saierbrush` 导入、多图层 PSD 互通，以及原生 21 工具 MCP AI 协同。

### 2. 对比 Procreate：走出单一平板生态，把“纯画布体验”带到全桌面与浏览器

**Procreate** 定义了移动时代直观的手绘与无遮挡延时摄影体验，但受限于硬件生态，始终只运行在 iPadOS 上。

- **云绘相似的追求**：
  1. 桌面端同样主打 **Commit 驱动、画布零遮挡的纯净后台延时** —— 240Hz 落笔过程几乎零截图开销，成片自动过滤缩放旋转抖动、UI 面板和被否决的废稿；
  2. 强调直观的画布直觉（`Tab` 一键沉浸全屏画布、`H` 水平镜像预览、参考图浮窗、逐帧动画洋葱皮）。
- **云绘带来的延伸**：
  1. **跨端与开放文件体系**：支持 macOS、Windows 数位屏/数位板与任何现代浏览器，工程以内容寻址 SQLite `.saier` 与多图层 PSD 开放存储；
  2. **极轻桌面分体与可编程 MCP**：无需平板设备即可享受 **约 9.6 MB** 的桌面端体量，并能通过标准 MCP 协议让外部 AI 助手在隔离分支上参与打光、线稿修整与局部填色。

### 3. 对比 Krita：不拼“大而全”，专注轻量性能、macOS 原生感与 AI 原生工作流

**Krita** 是极其令人敬佩的老牌开源绘画全能工具，在印刷级 **CMYK 色彩管理、复杂滤镜堆栈、Python 脚本扩展与长年沉淀的完整生态** 上拥有明显优势。相比之下，云绘的工程取舍完全聚焦于另一侧：

- **安装包与运行时体积差距明显**：Krita 依托庞大的 C++ / Qt 跨平台框架体系，桌面安装包通常达到数百 MB；而 `Saier Studio` 全量采用 **纯 Rust + `wgpu` + 最小 `SDL3` 依赖**，且不随包携带几十 MB 的静态 FFmpeg，将 macOS `.dmg` 控制在 **约 9.6 MB**、Windows `.zip` 控制在 **约 8.7 MB**、无头 MCP CLI 仅 **约 4 MB**。
- **macOS 原生桌面 UI 体验**：跨平台桌面软件在 macOS 上常有快捷键、窗口层级或菜单栏割裂感。云绘专门构建了 [`apps/macos`](https://github.com/YunYouJun/saier/blob/main/apps/macos/README.md)（`SaierNative.app`），直接结合 **SwiftUI + AppKit（系统级 `NSApp.mainMenu`、原生悬浮 `NSPanel` 工具面板）与 Metal `CAMetalLayer`**（可从源码运行 `pnpm studio:macos:native`），把画布计算交给 Rust `wgpu`，把桌面交互交还给原生 Cocoa。
- **Web 在线运行时与 SDK**：如果需要在网页、设计社区或在线白板里直接嵌入绘画引擎，Krita 无法直接运行在浏览器中，而云绘的 `saier` / `@saier/*` 本就是为 Web（PixiJS v8 + 瓦片光栅引擎）与原生桌面双轨设计的。
- **引擎原生级 AI MVCC 分支**：云绘把 MCP 协议与 MVCC 影子分支（`proposal/*`）做进了底层指令栈，AI 作画不会锁定你的鼠标，也无需在第三方插件界面里“整图重绘后再手动抠图”。

---

::: tip 如何理性选择？

- 如果你需要 **成熟的印刷级 CMYK 管线、海量的现成专业特效滤镜或多年打磨的出版级工作流**，**Krita** 与 **CSP / Photoshop** 依然是当前更稳妥的选择；
- 如果你重度依赖 **iPad 便携移动手绘**，**Procreate** 依旧无可替代；
- 如果你希望拥有一款 **不到 10 MB、纯 Rust 高刷低延迟、兼容 SAI2 牵引绳与快捷键习惯、支持浏览器随开随画、自带纯净轨迹录像、深度适配 macOS 原生界面，并且能直接通过 MCP 与 AI 安全协同创作** 的现代工作台 —— 欢迎体验 **云绘 Saier**：
  - [客户端下载 (Saier Studio)](/guide/download)
  - [打开 Web 在线预览工作台](https://saier.yunle.fun)
  - [SaierNative.app (SwiftUI + Metal) 源码运行指南](/guide/studio-guide)
    :::
