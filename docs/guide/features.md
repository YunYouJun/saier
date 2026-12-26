---
title: 特色功能与亮点
---

# 云绘 / Saier 特色功能与亮点

**云绘（Saier）** 采用双轨架构：既提供零安装即开即用的 **Web 在线工作台**，也提供面向专业长会话创作与 AI 原生协同的 **原生桌面引擎（Saier Studio）**。

## 双端产品矩阵

| 维度                  | Web 在线工作台（`site/` + `@saier/*`）                                 | 原生桌面端 `Saier Studio`（`crates/*` + `apps/macos` + `apps/windows`）                  |
| --------------------- | ---------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| **定位**              | 浏览器即开即画、在线协作、快速水印与 SDK 嵌入                          | 高帧率低延迟数位板手绘、大容量工程与 AI 原生协同                                         |
| **安装包体积**        | 零安装（浏览器打开即用）                                               | macOS `.dmg` ~9.6 MB / Windows 自包含 WinUI 3 + DX12 / CLI ~4 MB（零 Electron）          |
| **核心架构**          | `@saier/core` + PixiJS v8 `@saier/pixi`                                | Rust + `wgpu`（WGSL Compute）+ macOS SwiftUI/Metal & Windows WinUI 3/DX12                |
| **自动保存 / 防丢稿** | IndexedDB 本地草稿防抖落盘、误关守卫与崩溃恢复                         | `.saier` SQLite WAL 增量存盘、60s 自动保存与异常恢复                                     |
| **录屏 / 延时**       | 统一轨迹录制（`saier.trajectory.v1` / `.saier.trajectory.json`）与回放 | Commit 驱动纯净后台录制 + 导出 `30s MP4` / 轨迹 `MP4` / `PNG` / `.saier.trajectory.json` |
| **AI MCP 与 3D 联动** | 云端项目库、账号笔刷库、云端共享房间与你画我猜                         | 内置 `saier-studio mcp-stdio`（23 工具 + MVCC 影子分支）+ Blender 桥接与 3D 样机         |
| **制品模板与校样**    | 21 种内置模板、mm↔DPI 自动换算、SVG 叠层与透明棋盘格、非破坏性预览     | 21 种内置模板（共享 Schema）、实时成品遮罩、CMYK 软打样联动与导出零污染                  |

---

## Web 画板常用操作

- **拖放或粘贴图片**后，可以选择新建文档或置入图层。「导出图片」会预填当前文档名，并根据所选的 PNG 或 JPEG 格式匹配扩展名。
- 在支持 WebGL2 的浏览器中，通过「窗口 → 制品参考线与校样 → 3D 实物样机预览…」**预览实物样机**。拖动可旋转样机，点击「导出 PNG」保存当前视角，按 Esc 退出。
- **添加本地水印**无需登录。在「插件 → 水印 → 素材、布局与 AI 配置 → 我的水印」中选择素材用途，设置是否跟随配色，再点击「添加自定义水印」导入 PNG、JPEG 或 WebP。选择「保存水印工作文件」可保留原图、素材和可编辑布局。

## 核心亮点

1. **极致轻量原生引擎（零 Electron / 零内置 FFmpeg）**
   纯 Rust LTO 编译（macOS `.dmg` 约 **9.6 MB**、无头 MCP CLI 约 **4.0–4.1 MB**、Blender 桥接扩展约 **10 KB**），Windows 提供自包含 WinUI 3 + DX12 安装包与便携版。视频导出按 **FFmpeg → macOS `avconvert` / Windows MediaFoundation H.264 MP4 → 内置 QuickTime `.mov`** 三级平滑回退。
2. **AI 原生协同（23 工具 MCP + MVCC 影子分支）**
   内置无头 `saier-studio mcp-stdio` 直连 Claude Desktop / Cursor / Codex CLI；AI 始终在隔离 `proposal/*` 分支作画，不锁 `main` 主画布，支持红蓝 / 叠加 / 卷帘分屏验收及单步 `Cmd/Ctrl+Z` 撤回（详见 [MCP AI 协绘指南](/guide/mcp-agent)）。
3. **画意笔刷与 SAI2 / CSP 级手感**
   原生笔压与倾斜角（macOS `NSEvent` / Metal，Windows Ink + `wintab32.dll` 双栈热切换）、**SAI2 双模防抖**（`0–15` + `S-1..S-7` 牵引绳）、6 波段 Kubelka-Munk 光学颜料混色、水彩干湿扩散与吹干图层、非破坏性厚涂浮雕光照、色彩动力学、双笔刷与 `.saierbrush` / `.myb` / `.abr` 导入（详见 [自定义笔刷](/guide/custom-brushes)）。
4. **双模纯净录制与延时成片**
   Web 与桌面端统一支持 `saier.trajectory.v1`（`.saier.trajectory.json`）跨端导出、隔离回放与重绘到画布；桌面端采用 Commit 驱动后台录制，自动剔除缩放抖动、UI 遮挡与被丢弃的 AI 试错（详见 [笔迹录制与回放](/guide/stroke-recording)）。
5. **增量 `.saier` 工程、`.sai2` 只读导入与商业 PSD 互通**
   内容寻址 `256×256` 瓦片 SQLite WAL + `zstd` 存盘、60s 自动保存与崩溃恢复；支持 `.sai2` 只读导入（含 `liwk` 钢笔层与 `pers` 标尺诊断报告）与多图层 PSD 导入导出；全链路 ICC v2/v4、Display P3 与 CMYK 软打样。
6. **Blender 实时桥接与 3D 烫金印刷样机（`studio-v0.5.5+`）**
   内置 **`3D 印刷样机与烫金预览`** 插件，通过本地 Blender 后台渲染对折折页、双面小卡、亚克力立牌、**圆形/心形马口铁吧唧**与**带书脊同人本封面**（烫金/烫银/玫瑰金/镭射与局部 UV），支持导出 `.mp4` / `.png` / `.usdz` / `.blend`；并提供**一键按平台下载安装最新官方 Blender LTS**（优先复用已有安装，详见 [Blender 联动与 3D 样机指南](/guide/blender-bridge)）。
7. **专业效率工具与沉浸式画布**
   参考线稿封闭填色、CSP 风格矢量交点擦除、11 种滤镜与液化/网格变形 GPU 预览、画布直编文字、可拖拽透视/椭圆尺、一键切换 `Saier` / `SAI2` / `CSP` / `Photoshop` 快捷键，以及支持自动淡出与悬停唤出的专注模式（`Tab`）。
8. **云同步、共享房间与快速水印工作台**
   Web 端基于 `auth.yunle.fun` + `storage.yunle.fun` 提供 OAuth 2.1 云端项目/笔刷库同步、带权限分层的共享房间（含你画我猜）以及与主画板共享内核的快速水印工作台。
9. **21 种全端统一同人 / 商稿制品模板**
   覆盖 **吧唧徽章**（58/75mm 圆、65×40 长方、57×52 心形）、**本子印刷**（B5 彩页/600 DPI 漫画页、A5/A4/16开及带**可调书脊**的封面展开）、**亚克力立牌/挂件**（默认透明底 + 底部插槽/顶部打孔）与**纸品票根**（明信片、色纸、拍立得宽白边、圆角透卡、镭射票）。按物理 `mm × DPI` 自动建布，提供非破坏性出血/裁切/安全/折线参考线、**成品外围遮罩预览**与 CMYK 软打样联动，导出 PNG/JPEG/PSD 时默认绝不写入辅助线。

## 延伸阅读

- [客户端下载 (Saier Studio)](/guide/download)
- [Saier Studio 桌面端指南](/guide/studio-guide)
- [Blender 联动与 3D 样机指南](/guide/blender-bridge)
- [MCP AI 协绘指南](/guide/mcp-agent)
- [自定义笔刷](/guide/custom-brushes) · [笔迹录制与回放](/guide/stroke-recording)
