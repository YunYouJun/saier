---
title: 主流绘画软件对比
---

# 云绘 Saier vs. SAI / CSP / Photoshop / Krita / Procreate

**云绘 Saier** 的初衷并不是去简单复刻某一款既有软件，而是吸收 **SAI 的轻快与防抖手感**、**Procreate 的直觉画感与纯净延时** 以及 **Krita 的开源与开放生态** 之所长，并在以下四个核心方向走出自己的差异化路线：

1. **真跨平台覆盖（Web + macOS + Windows + Linux CLI）** —— 既能在浏览器零安装即开即画，也能离线运行原生桌面客户端；
2. **约 9 MB 极致体积与 Rust + `wgpu` 原生性能** —— 告别动辄数百 MB 至数 GB 的 Electron / 商业套件运行时；
3. **macOS 原生桌面 UI 深度适配** —— 同时提供预构建 Metal GPU 桌面版（`Saier.app`）与基于 SwiftUI + AppKit + `CAMetalLayer` 的原生 macOS 桌面壳（`SaierNative.app`）；
4. **原生 22 工具 MCP AI 协绘 + 可选 AI 清稿与线稿矢量化 + 0.25px 轨迹录制** —— 无需外接插件即可让 AI 在影子分支作画，提供默认关闭的轻量可选 AI 清稿勾线（Gemini Nano Banana 3 原生透明线稿 / 本机 Codex + GPU 红蓝对比）与纯 Rust 线稿矢量化重绘，并支持零 FFmpeg 捆绑的极小体积纯净延时视频导出。

---

## 全景对比表（核心维度一览）

| 维度                         | 云绘 Saier (`Web + Saier Studio`)                                                                                                                                                                                                                                                                                                                                                               | Easy Paint Tool SAI / SAI2                                   | Clip Studio Paint (CSP)                                  | Adobe Photoshop                                                   | Krita                                                             | Procreate                                                        |
| ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------ | -------------------------------------------------------- | ----------------------------------------------------------------- | ----------------------------------------------------------------- | ---------------------------------------------------------------- |
| **平台覆盖**                 | **Web（任意浏览器）+ macOS (`arm64`) + Windows (`x64`) + Linux Headless CLI**                                                                                                                                                                                                                                                                                                                   | 仅 Windows（macOS 需 Wine / 虚拟机）                         | Windows / macOS / iPadOS / Android（无浏览器端完整引擎） | Windows / macOS / iPadOS（Photoshop Web 功能裁剪较多）            | Windows / macOS / Linux / Android（无浏览器 Web 版）              | 仅 iPadOS（无 macOS / Windows / Web 桌面端）                     |
| **安装包体积与冷启动**       | **macOS `.dmg` 约 9.6 MB / Windows `.zip` 约 8.7 MB / MCP CLI 约 4 MB**（零 Electron、零静态 FFmpeg 打包，毫秒级冷启动）                                                                                                                                                                                                                                                                        | 数 MB 级，同样以极快启动著称                                 | ~400–600 MB（含素材库与多模块运行时）                    | ~2–4 GB（叠加 Creative Cloud 后台服务），冷启动较重               | 数百 MB 级 Qt + C++ 安装包与依赖树，冷启动相对更重                | ~300–500 MB App Store 发行（依赖 iPadOS）                        |
| **内存占用参考（社区量级）** | Web `@saier/core` 4K 引擎实测 **52.0 MiB**（含 25 步撤销上限）；桌面端待实测（[见下方 Benchmark](#内存占用参考与可复现-benchmark)）                                                                                                                                                                                                                                                             | 约 30–80 MiB（空白 4K）/ 150–450 MiB（多图层）               | 约 250–500 MiB（空白 4K）/ 600–1800 MiB（多图层）        | 约 800–1800 MiB（空白 4K）/ 1500–4500+ MiB（多图层与历史缓存）    | 约 350–700 MiB（空白 4K）/ 800–2500 MiB（多图层）                 | 约 100–250 MiB（空白 4K）/ 200–700 MiB（受 iPadOS 内存上限约束） |
| **macOS 原生 UI 适配**       | **双形态**：预构建自包含 `wgpu` Metal `Saier.app`，以及源码可构建的原生 **SwiftUI + AppKit (`NSApp.mainMenu` / 悬浮 `NSPanel`) + `CAMetalLayer`** `SaierNative.app`                                                                                                                                                                                                                             | 无原生 macOS 版本                                            | 原生桌面适配成熟，但多窗口面板与素材管理偏重             | 成熟桌面 UI，包含大量 UXP / CEF Web 面板组件                      | 基于跨平台 Qt 框架，界面以通用桌面组件为主                        | 无 macOS 版本                                                    |
| **核心渲染与画意手感**       | Rust + `wgpu`（16-bit 线性稀疏瓦片 + **GPU Tile Atlas + 三级 LZ4 换出** + **Mipmap 细线稿抗锯齿**）+ Web PixiJS v8；内置 **SAI2 双模防抖（`S-1..S-7` 牵引绳）**、**6 波段光谱 Kubelka-Munk 光学颜料混色**、**真实水彩干湿纸面扩散与厚涂法线浮雕（Impasto）**、**色彩动力学（随机/压感/速度/前背景抖动）与 CPU/GPU 双笔刷**、Tilt/Azimuth 侧锋动力学、GPU 加速 200px+ 湿画与纸纹、4 套快捷键预设 | 轻量化 CPU 线条与经典的防抖/混色笔感                         | 漫画网点、矢量图层擦除、3D 人偶与庞大笔刷/素材市场       | 行业标准的商业影像后期、智能对象、CMYK 印前与海量非破坏性滤镜     | 极其丰富的 C++ 笔刷引擎与 CMYK/HDR 等专业影视印刷管线             | 极流畅的 Metal 触控手绘与直观笔刷库                              |
| **色彩管理与工程迁移**       | **ICC v2/v4（PNG/JPEG/PSD）导入导出 + 原生 Display P3 + 实时 CMYK 软打样/色域警告**；支持 **`.sai2` 原生只读导入**（栅格/分组/蒙版/21 混合模式/`liwk` 矢量线稿/`pers` 透视尺）、多图层 PSD 读写、画布直编文字与透视/椭圆尺手柄；底层仍为线性 RGB（非原生 CMYK 通道编辑）                                                                                                                        | 仅支持有限 sRGB / 基础 PSD，无原生 Display P3 与 CMYK 软打样 | 支持 ICC / CMYK 预览，工程为专有 `.clip`                 | 完整 ICC 与原生 CMYK 分色、多风格富文本排版                       | 完整 ICC、原生 CMYK/LAB 与 HDR 管线                               | 支持 Display P3 / CMYK 新建画布，跨平台导出受 iPadOS 限制        |
| **轨迹录制与视频导出**       | **Commit 驱动纯净后台录制 + `0.25px` 增量轨迹 + `zstd` 压缩**；三级极简导出（FFmpeg → macOS `avconvert` / Windows MediaFoundation H.264 MP4 → 内置纯 Rust `.mov`），Web 端支持 `stroke-log.v1` 语义回放                                                                                                                                                                                         | 无原生延时录像与轨迹导出                                     | 内置缩时摄影（文件体积随长会话显著增大）                 | 依赖外部录屏或时间轴视频帧导出，无轻量级画师延时                  | 内置 Recorder Docker（导出帧序列，合成视频通常需外部配置 FFmpeg） | 内置无遮挡纯净延时（30s / 完整版）                               |
| **原生 AI 协同与 3D 桥接**   | **内置无头 `saier-studio mcp-stdio`（22 个原生工具，含 `raster_vectorize_to_layer`）** + MVCC `proposal/*` 影子分支（**120Hz GPU 红蓝对比 / 叠加 / 分屏卷帘**）+ 默认关闭的可选 AI 清稿（Gemini Nano Banana 3 / 本机 Codex）与纯 Rust 线稿矢量化重绘/逐笔演示 + 单步 `Cmd/Ctrl+Z` 撤回 + **10 KB Blender 5.2 Bridge**                                                                           | 无原生 AI 协议与 3D 相机桥接                                 | 内置 3D 人偶/场景素材库，无引擎级原生 MCP 协议           | 集成云端 Firefly 生成式填充，无面向本地 Agent 的开放 MCP 影子分支 | 依赖第三方 Python 插件调用外部生成模型，无引擎级 MVCC 影子分支    | 无原生 MCP 与外部桌面 Agent 协同协议                             |
| **授权与 Web 嵌入**          | **MPL-2.0 开源**，直接提供 `saier` / `@saier/*` npm SDK 可嵌入任意 Web/Vue/React 应用                                                                                                                                                                                                                                                                                                           | 闭源商业授权（买断制，核心作者独立维护）                     | 闭源商业授权（买断版与订阅制并行，大版本升级需付费）     | 闭源订阅制商业软件（Creative Cloud 持续订阅）                     | GPL-3.0 开源桌面应用（未提供浏览器端独立 JS/TS 运行时 SDK）       | 闭源商业 App（一次性买断）                                       |

---

## 分软件深度对比

### 1. 对比 SAI / SAI2：承袭手感，突破单平台与架构天花板

**SAI / SAI2** 是无数插画师的“白月光”：启动快、占内存极小、`S-1..S-7` 牵引绳与平滑防抖至今依然是行业标杆。

- **云绘继承了什么**：同样追求极致轻快（`Windows .zip` 仅 **约 8.7 MB**、冷启动零负担），在原生端和 Web 端都内置了 **SAI2 双模抖动修正（`0–15` 加权平滑 + `S-1..S-7` 牵引绳）**、SAI2 习惯快捷键预设（如经典 `D` 取消选区），以及“亮度转透明”等老画师高频工作流。
- **云绘补齐并超越了什么**：
  1. **`.sai2` 原生工程只读直开，零迁移成本**：支持直接拖放或打开 `.sai2` 源文件，解析栅格图层、分组、蒙版、不透明度、锁透明、水彩边缘、21 种混合模式、钢笔矢量线稿（`liwk`）与透视/椭圆/平行尺规（`pers`）并附带结构化兼容性报告（为保护原工程安全保持只读导入，不写回覆盖 `.sai2`，后续可保存为 `.saier` 或导出 `.psd`）；
  2. **原生跨越 macOS 与 Web + 原生延时**：Apple Silicon Mac 与现代浏览器开箱即用，告别虚拟机；内置 Commit 驱动无遮挡延时与零 FFmpeg 硬件 MP4 导出；
  3. **画布视觉、大画布 GPU 架构与次世代物理媒介质感**：引入 **Mipmap 金字塔** 解决缩小/旋转下细线稿锯齿闪烁，支持**画布内直接拖拽透视/椭圆尺手柄**与单步撤回、完整 **Tilt/Azimuth 倾斜角侧锋动力学**、**色彩动力学（随机/压感/速度/前背景色混色抖动）与 CPU/GPU 同构双笔刷（4 种混合模式 + `.saierbrush` 自定义副笔尖往返）**、CPU/GPU 同构 **6 波段光谱 Kubelka-Munk 光学混色**（黄+蓝自然混绿）、**真实水彩干湿纸面毛细扩散/凹谷沉淀/水痕回流（含一键吹干图层）与非破坏性厚涂法线浮雕光照（含油画与刮刀预设）**、**GPU Tile Atlas + 三级 LZ4 压缩换出**（10,000×10,000+ 多层大画布不触单纹理上限）、**画布直编文字（IME Preedit / 旋转缩放手柄）** 以及 **ICC v2/v4 / Display P3 / CMYK 软打样**；
  4. **现代 Windows 原生体验与工程安全**：支持 `wintab32.dll` + Windows Ink 高频双栈切换、Win32 COM 原生文件对话框、全透明 PNG/`CF_DIBV5` 系统剪贴板互贴（告别跨软件复制丢 Alpha 变黑/白底）、单实例标签页打开、SQLite WAL `.saier` 60 秒后台自动保存、`.myb` / `.abr` / `.saierbrush` 导入、纯 Rust 离线栅格线稿矢量化重绘，以及 22 工具 MCP AI 协同与可选 AI 清稿勾线。

### 2. 对比 Procreate：走出单一平板生态，把“纯画布体验”带到全桌面与浏览器

**Procreate** 定义了移动时代直观的手绘与无遮挡延时摄影体验，但受限于硬件生态，始终只运行在 iPadOS 上。

- **云绘相似的追求**：
  1. 桌面端同样主打 **Commit 驱动、画布零遮挡的纯净后台延时** —— 240Hz 落笔过程几乎零截图开销，成片自动过滤缩放旋转抖动、UI 面板和被否决的废稿；
  2. 强调直观的画布直觉（`Tab` 一键沉浸全屏画布、`H` 水平镜像预览、参考图浮窗、逐帧动画洋葱皮、画布直拽透视与椭圆尺手柄）。
- **云绘带来的延伸**：
  1. **跨端与开放文件体系**：支持 macOS、Windows 数位屏/数位板与任何现代浏览器，支持 `.saier` 内容寻址增量工程、多图层 PSD、`.sai2` 只读导入以及 Display P3 / ICC v2/v4 色彩链路；
  2. **极轻桌面分体与可编程 MCP**：无需平板设备即可享受 **约 9.6 MB** 的桌面端体量，并能通过标准 MCP 协议让外部 AI 助手在隔离分支上参与打光、线稿修整与局部填色。

### 3. 对比 Krita：不拼“大而全”，专注轻量性能、光学混色与 AI 原生工作流

**Krita** 是极其令人敬佩的老牌开源绘画全能工具，在**原生 CMYK/HDR 通道编辑、丰富滤镜堆栈、Python 脚本扩展与长年沉淀的完整生态**上拥有明显优势。相比之下，云绘的工程取舍聚焦于轻快、现代 GPU 分页与 AI 原生协绘：

- **安装包与运行时体积差距明显**：Krita 依托庞大的 C++ / Qt 跨平台框架体系，桌面安装包通常达到数百 MB；而 `Saier Studio` 全量采用 **纯 Rust + `wgpu` + 最小 `SDL3` 依赖**，且不随包携带几十 MB 的静态 FFmpeg，将 macOS `.dmg` 控制在 **约 9.6 MB**、Windows `.zip` 控制在 **约 8.7 MB**、无头 MCP CLI 仅 **约 4 MB**。
- **GPU Tile Atlas 分页与高频笔刷/滤镜预览**：针对 4K–10K 多层与 200px+ 湿画笔刷场景，云绘结合 **GPU Tile Atlas + 三级 LZ4 压缩换出** 与 **WGSL Compute 湿画/纹理/滤镜/液化/4×4 网格变形实时预览**，同时内置自主公共领域物理公式的 **6 波段光谱 Kubelka-Munk 光学混色**（CPU 与 GPU 同构）以及常规印刷所需的 **ICC v2/v4 + Display P3 + 实时 CMYK 软打样**。
- **macOS 原生桌面 UI 体验**：跨平台桌面软件在 macOS 上常有快捷键、窗口层级或菜单栏割裂感。云绘专门构建了 [`apps/macos`](https://github.com/YunYouJun/saier/blob/main/apps/macos/README.md)（`SaierNative.app`），直接结合 **SwiftUI + AppKit（系统级 `NSApp.mainMenu`、原生悬浮 `NSPanel` 工具面板）与 Metal `CAMetalLayer`**（可从源码运行 `pnpm studio:macos:native`），把画布计算交给 Rust `wgpu`，把桌面交互交还给原生 Cocoa。
- **Web 在线运行时与引擎级 AI MVCC 分支**：`saier` / `@saier/*` 可直接嵌入任意浏览器应用；桌面端则将 MCP 协议与 MVCC 影子分支（`proposal/*`）做进底层指令栈，AI 作画不锁鼠标且支持单步撤回。

### 4. 对比 Clip Studio Paint (CSP)：不做重型漫画素材套件，专注轻快画布与开放生态

**Clip Studio Paint (CSP)** 是商业漫画与日式插画工业流程中的绝对主力，在 **矢量线稿橡皮、网点纸/分镜框、内置 3D 素体人偶以及海量的官方 Assets 素材库** 上积累了难以替代的壁垒。

- **何时继续留在 CSP**：如果你每天高度依赖商业漫画排版（对页管理、网点纸）或官方商店购买的海量笔刷与材质包，CSP 依然是更成熟的一站式选择。
- **云绘的差异化定位**：
  1. **极致轻量化与零订阅开放协议**：`Saier Studio` 只有约 **9 MB** 体量，采用 **MPL-2.0 开源协议**，没有版本升级买断/订阅门槛；同时同样内置了 **矢量线稿交点擦除**、**画布直拽透视/椭圆尺手柄**、**画布内直编文字**、**6 波段光谱 Kubelka-Munk 光学混色** 与 **GPU Tile Atlas + 200px+ 湿画/液化/网格变形实时预览**；
  2. **低阻力日常迁徙**：桌面端内置 **CSP 快捷键预设**、`.abr` / `.myb` 笔刷导入、`.sai2` 原生只读导入以及 **多图层 PSD + ICC/Display P3 + CMYK 软打样** —— 你可以用云绘快速完成草图、线稿或纯净延时录制，再无缝导入 CSP 贴网点或排版；
  3. **轻巧开放的 3D 辅助**：云绘用 **~10 KB 的 Blender 5.2 实时桥接插件**直接把专业 3D 相机、地平线与深度图同步到画布，不把庞大 3D 渲染器塞进安装包；
  4. **浏览器可嵌入 + 原生 MCP**：提供零安装 Web 端与开源 npm SDK，并在底层内置不抢鼠标的 22 工具 MCP AI 协绘与离线纯 Rust 线稿矢量化重绘。

### 5. 对比 Adobe Photoshop：剥离印前与影像后期包袱，回归纯粹手绘与 AI 原生协绘

**Adobe Photoshop** 是数字影像处理、平面设计与商业印前修图的行业基石，在 **照片精修、复杂智能对象、原生 CMYK 分色通道编辑、多风格富文本/路径文字排版与丰富商业滤镜** 上无可替代。但对纯绘画创作者来说，它也带来了明显的体量与订阅负担。

- **云绘剥离了什么包袱**：
  1. **从 GB 级套件回到 ~9 MB 纯手绘引擎**：没有 Creative Cloud 常驻后台、没有庞大的 UXP/CEF 面板运行时，依托 **GPU Tile Atlas + 三级 LZ4 内存分页** 与 **GPU 实时滤镜/液化/网格变形预览**，让 4K–10K 手绘场景轻快打开、按需分配内存；
  2. **无需持续订阅**：个人画师、开源社区和前端团队都能自由使用、自编译或嵌入自有工作流。
- **云绘保留了哪些衔接**：
  1. 内置 **Photoshop 快捷键预设**、`.abr` 笔刷导入、**画布直编文字（IME Preedit / 旋转缩放手柄）**、**PNG/JPEG/PSD ICC v2/v4 导入导出 + Display P3 + 实时 CMYK 软打样（含色域警告与纸白模拟）** 与 **多图层 PSD 读写互通** —— 需要原生 CMYK 通道分色、复杂多风格文字排版或商业后期合成时，导出 PSD 交给 Photoshop 即可；
  2. 在 AI 协作方式上，不同于云端闭源生成式填充，云绘将 **MCP + MVCC `proposal/*` 影子分支**开放给本地或自选的 AI Agent（如 Claude Desktop / Cursor / Codex CLI），所有改动都支持分屏对比验收与单步撤回。

---

## 内存占用参考与可复现 Benchmark

许多画师非常关心多软件在 4K 画布下的内存开销。需要**坦诚说明**的是：下方第三方软件的数值均为**社区公开反馈的典型参考量级（`community-estimate`）**，而非在同一台机器上的精确同场跑分 —— 实际内存会受操作系统（macOS 统一内存 vs. Windows Working Set）、色彩位深（8-bit vs. 16-bit）、历史记录步数、开启的扩展面板以及是否启用延时录制影响。

<SaierMemoryPlayground />

| 软件 / 引擎                           | 平台                    | 安装包体量            | 场景 S1：空白 4K（4096²）待机                                                | 场景 S2：4K 多图层绘制（10 层 / 25 步撤销）                                                                      | 场景 S3：高负载 4K（20 层 + 录制）     | 数据来源类型                                                             |
| ------------------------------------- | ----------------------- | --------------------- | ---------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- | -------------------------------------- | ------------------------------------------------------------------------ |
| **云绘 Web (`@saier/core` 瓦片引擎)** | 浏览器 (Chromium)       | 零安装（按需加载）    | 稀疏瓦片按落笔分配（未触碰瓦片不占位）                                       | **引擎缓冲 52.0 MiB**（Surface `2.00 MiB` + 25 步撤销上限 `50.0 MiB`，`0 B` 泄漏；浏览器外壳另计约 `87.45 MiB`） | 随活跃脏瓦片与 Undo 上限线性封顶       | [`latest.json`](/design/performance-baseline/latest) 实测（engine-only） |
| **Saier Studio (`Rust + wgpu`)**      | macOS / Windows         | **~9.6 MB / ~8.7 MB** | 稀疏 `256×256` RGBA16F（GPU Tile Atlas + 三级 LZ4 压缩换出）· **待本机实测** | **待实测**（可通过下方 `pnpm perf:memory` 采集）                                                                 | **待实测**                             | 架构设计与可复现工具已就绪                                               |
| **Easy Paint Tool SAI / SAI2**        | Windows                 | ~3–10 MB              | ~30–80 MiB                                                                   | ~150–450 MiB                                                                                                     | ~250–600 MiB                           | 社区参考量级（非同机精确跑分）                                           |
| **Procreate**                         | iPadOS                  | ~300–500 MB           | ~100–250 MiB                                                                 | ~200–700 MiB                                                                                                     | ~350–900 MiB（受 iPadOS 图层上限约束） | 社区参考量级（非同机精确跑分）                                           |
| **Clip Studio Paint (CSP)**           | macOS / Windows         | ~400–600 MB           | ~250–500 MiB                                                                 | ~600–1800 MiB                                                                                                    | ~900–2400+ MiB（含 3D/缩时）           | 社区参考量级（非同机精确跑分）                                           |
| **Krita**                             | macOS / Windows / Linux | ~250–450 MB           | ~350–700 MiB                                                                 | ~800–2500 MiB                                                                                                    | ~1200–3200+ MiB                        | 社区参考量级（非同机精确跑分）                                           |
| **Adobe Photoshop**                   | macOS / Windows         | ~2–4 GB (+ CC)        | ~800–1800 MiB                                                                | ~1500–4500+ MiB                                                                                                  | ~2500–6000+ MiB（含历史与暂存）        | 社区参考量级（非同机精确跑分）                                           |

### 如何在本机跑同机对比 Benchmark

仓库已内置零外部依赖的内存对比脚本 [`scripts/memory-benchmark.mjs`](https://github.com/YunYouJun/saier/blob/main/scripts/memory-benchmark.mjs)，可在你的本机按统一场景采集任意在运行绘画软件的进程 RSS / Working Set，并自动生成报告：

```bash
# 1. 根据结构化数据生成内存对比报告（docs/design/performance-baseline/memory-report.md）
pnpm perf:memory --report

# 2. 对在运行的软件进程采样 10 秒 RSS 并写入对比报告
pnpm perf:memory --sample-process saier-studio --app "Saier Studio" --scenario S1-idle-4k --duration 10 --save
pnpm perf:memory --sample-process "Clip Studio Paint" --app "CSP" --scenario S2-active-4k-10layers --duration 10 --save

# 3. 测量 Saier Studio 无头 self-check 峰值 RSS / Working Set（macOS / Linux / Windows）
pnpm perf:memory --run-saier-self-check --save
```

详细测试基线与结构化记录见 [性能基线说明](/design/performance-baseline/README) 与 [内存对比 Benchmark 报告](/design/performance-baseline/memory-report)。

---

::: tip 如何理性选择？

- 如果你需要 **成熟的商业漫画网点、分镜框与海量官方 Assets 素材库**，**Clip Studio Paint (CSP)** 依然是当前最省心的主力；
- 如果你需要 **照片精修、复杂智能对象、印刷级 CMYK 分色与影视级滤镜生态**，**Adobe Photoshop** 或 **Krita** 仍是更稳妥的终点站；
- 如果你重度依赖 **iPad 便携移动手绘**，**Procreate** 依旧无可替代；
- 如果你希望拥有一款 **不到 10 MB、纯 Rust 高刷低延迟、兼容 SAI2 牵引绳与 SAI2/CSP/PS 快捷键、支持浏览器随开随画、自带纯净轨迹录像、深度适配 macOS 原生界面，并且能直接通过 MCP 与 AI 安全协同创作** 的现代工作台（并通过多图层 PSD 与 CSP/PS 互补衔接）—— 欢迎体验 **云绘 Saier**：
  - [客户端下载 (Saier Studio)](/guide/download)
  - [打开 Web 在线预览工作台](https://saier.yunle.fun)
  - [SaierNative.app (SwiftUI + Metal) 源码运行指南](/guide/studio-guide)
    :::
