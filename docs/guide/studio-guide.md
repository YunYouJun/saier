---
title: Saier Studio 桌面端使用指南
---

# Saier Studio 桌面端使用指南

**Saier Studio** 是云绘的高性能原生桌面端（Rust + `wgpu`），专为高帧率数位板手绘、大画布创作、离线工程与 AI 原生协同打造。

## 两种桌面形态

| 形态                                                | 适用平台与分发方式                                                  | 技术栈与特点                                                                            |
| --------------------------------------------------- | ------------------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| **跨平台桌面端 (`Saier.app` / `saier-studio.exe`)** | GitHub Releases 预构建 macOS (`arm64`) 与 Windows (`x86_64`) 安装包 | Rust + `SDL3` 原生数位板采集 + `wgpu`（Metal / Vulkan / DX12）+ `egui` 工作台           |
| **macOS 原生壳 (`SaierNative.app`)**                | 源码运行或打包（`apps/macos` + `saier-studio-ffi`）                 | SwiftUI + AppKit 原生 `NSApp.mainMenu`、悬浮 `NSPanel` 工具窗与 `CAMetalLayer` / `wgpu` |

安装方式见 [客户端下载 (Saier Studio)](/guide/download)。

---

## 快捷键方案与常用操作

Saier Studio 支持在设置中一键切换 **4 套快捷键预设**（定义于 `KeymapPreset`），并允许针对单个命令自定义覆盖：

- **Saier 默认 (`SaierDefault`)**
- **SAI2 习惯 (`Sai2`)**（保留经典 `D` 单键取消选区等手势）
- **CSP 习惯 (`Csp`)**
- **Photoshop 习惯 (`Photoshop`)**

### 默认常用快捷键速查

| 动作                                        | 快捷键（macOS / Windows）                         |
| ------------------------------------------- | ------------------------------------------------- |
| 新建画布 / 打开 / 保存                      | `⌘N` / `Ctrl+N`、`⌘O` / `Ctrl+O`、`⌘S` / `Ctrl+S` |
| 撤销 / 重做                                 | `⌘Z` / `Ctrl+Z`、`⌘⇧Z` / `Ctrl+Shift+Z`           |
| 勾线笔 / 铅笔 / 马克笔 / 水彩 / 喷枪 / 涂抹 | `B` / `N` / `M` / `W` / `A` / `S`                 |
| 橡皮 / 矢量交点擦除 / 油漆桶 / 吸管         | `E` / `V` / `G` / `I`                             |
| 缩小 / 放大笔刷                             | `[` / `]`                                         |
| 画布水平镜像预览 / 重置旋转                 | `H` / `R`                                         |
| 自由变换 / 选区全选 / 取消选区              | `⌘T` / `Ctrl+T`、`⌘A` / `Ctrl+A`、`⌘D` / `Ctrl+D` |
| 纯画布沉浸模式（隐藏面板）/ 左右停靠栏      | `Tab` / `F5` · `F6`                               |

---

## 工程存储、60s 自动保存、PSD 与 `.sai2` 只读导入

- **内容寻址增量 `.saier` 工程**：按 `⌘S` / `Ctrl+S` 保存为 `.saier` 文件（SQLite WAL + `zstd` 压缩）。仅写入变更的 `256×256` 瓦片块，同时完整持久化图层树、历史提交与绘制轨迹。底层由 GPU Tile Atlas 与 `CpuResident → CompressedLz4 → Evicted` 三级内存分页驱动，支持 `10000×10000` 及以上多图层大画布与深撤销栈稳定运行。
- **60 秒后台自动保存与异常恢复**：创作过程中每 60 秒自动向系统应用数据目录落盘恢复快照；若程序意外关闭，下次启动时会自动提示按标签页安全恢复未保存草稿。
- **多图层 PSD 导入与导出**：支持保留中文图层名、图层组（Folder）、剪贴蒙版、不透明度及常用混合模式（Normal / Multiply / Screen / Overlay / AddGlow），方便在 SAI2 / CSP / Photoshop 间往返协作。
- **`.sai2` 原生工程只读导入**：支持直接拖放或通过 **文件 → 导入 PaintTool SAI 2 (.sai2)...** / 打开对话框读取 `.sai2` 源文件，解析画布尺寸/DPI、栅格层、图层组、选区/剪贴蒙版、不透明度、锁透明、水彩边缘、21 种混合模式、钢笔矢量线稿（`liwk`，导入后可继续用锚点工具与矢量交点擦除编辑）及透视/椭圆/平行标尺（`pers`），并生成结构化的兼容性诊断报告（`Sai2ImportReport`）避免静默丢层。**注意**：为保护原文件安全，`.sai2` 仅支持**只读导入**（不覆盖写回 `.sai2`），后续编辑统一保存为 `.saier` 或导出为 `.psd`。

---

## 色彩管理与 CMYK 软打样

跨平台桌面端（`Saier Studio`）与 macOS 原生壳（`SaierNative.app`）均内置完整的线性色彩管理与印刷软打样工作流：

- **工作色域切换**：在 **视图 → 色彩管理与校样** 中支持 **转换工作色域** 或 **指定配置文件（不改像素）**，可选 `sRGB IEC61966-2.1`、`Display P3`、`Adobe RGB (1998)` 与 `ITU-R BT.2020`。
- **ICC v2/v4 导入导出与 Display P3 原生呈现**：导入或导出 PNG（`iCCP`）、JPEG（`APP2`）与 PSD（`0x040F`）时自动识别与嵌入 ICC Profile 并精确转换像素；在支持广色域的显示器上可直接以原生 `Display P3` 呈现高饱和色彩。
- **实时 CMYK 软打样（Soft Proofing）**：可通过 **视图 → 色彩管理与校样** 或底部状态栏快捷开关实时预览印刷效果（不破坏原始 RGB 像素与导出文件）：
  - 支持 `Japan Color 2001 Coated`、`FOGRA39 (ISO Coated v2)`、`US Web Coated (SWOP v2)` 与 **未涂布新闻纸（Uncoated Newsprint）**；
  - 支持 **色域溢出警告（Gamut Warning）** 高亮超出色域的高饱和区域、**模拟纸白（Simulate Paper White）** 以及 **相对色度 / 感知（Relative Colorimetric / Perceptual）** 渲染意图切换。

---

## 画布直编文字、交互尺规与光学颜料混色

- **画布内直接编辑文字**：使用文字工具点击画布上的文字图层即可直接进入编辑态，支持闪烁光标、鼠标拖拽/双击选词/三击全选、系统 IME 组合态（Preedit）实时上屏预览、左/中/右对齐、可变字重与字距/行距调节；四周控制手柄支持直接拖拽缩放文本框（按 `Shift` 等比缩放字号）与旋转角度（按 `Shift` 15° 吸附），全程支持单步 `⌘Z` / `Ctrl+Z` 撤回。
- **透视尺 / 椭圆尺画布直接交互手柄**：开启透视尺或椭圆尺后，可在画布上直接拖拽 **VP1 / VP2 / VP3 消失点**（按 `Shift` 锁定角度）、**拖动或旋转地平线**，以及调节**椭圆尺中心、长短轴与倾角**，所有调整均纳入撤回/重做历史。
- **6 波段光谱 Kubelka-Munk 光学颜料混色、水彩干湿扩散、厚涂浮雕（Impasto）与色彩动力学 / 双笔刷**：在笔刷属性面板调节 **光学颜料混色 (KM)**、**水彩物理（含水量 / 纸面扩散 / 纸纹沉淀 / 水痕回流）**、**厚涂堆积（堆积厚度 / 表面光泽）**、**色彩动力学（色相/饱和度/明度/前背景色抖动与压感/速度色彩偏移）** 与 **双笔刷（副笔尖 / 4 种混合模式 / 缩放 / 散射 / 旋转 / 强度）**，或直接选用内置 `pigment_watercolor`、`wet_watercolor`、`pigment_oil`、`impasto_oil`、`palette_knife`、`foliage_dynamics`、`dual_chalk` 预设，即可获得黄+蓝自然混绿、纸纹凹谷毛细晕染、干湿交界水痕回流、非破坏性 3D 法线凹凸浮雕高光，以及确定性多色叶片与双笔尖纹理裁剪（CPU 与 GPU 管线同构支持，且可完整保存至 `.saierbrush` 笔刷包）——水彩干湿扩散同时支持 CPU 与 GPU Compute 双管线（大面积湿画区域自动切换 GPU 分块加速），厚涂浮雕光照在实时合成器中非破坏性渲染（并在 `saier-gpu` 中提供同构 WGSL Compute 管线）。图层面板支持一键 **吹干图层（Dry Layer）**（可撤回）并可在视图/图层面板实时拖拽预览与调整全局 **厚涂光照（方位角 / 仰角 / 浮雕强度 / 高光强度）**；配合数位笔 **Tilt / Azimuth 倾斜方位角**、Mipmap 细线稿抗锯齿与 GPU 加速滤镜/液化预览，日常线条、水彩、厚涂与概念肌理均可保持流畅手感。
- **可选 AI 清稿勾线与离线纯 Rust 线稿矢量化重绘**：在 **偏好设置 → AI 协同（可选，默认关闭）** 开启后，支持统一接入 **Gemini API（`gemini-nano-banana-3` 原生 RGBA 透明线稿 / `gemini-nano-banana-2.1` / 自定义 Base URL，API Key 托管在系统钥匙串或环境变量，不写入配置文件与工程）** 与 **本机 Codex CLI（只读隔离沙箱输出矢量笔触）**。触发清稿时按选区 ROI 或草稿包围盒自动外扩上下文、无畸变比例填充并在后台线程异步执行（不阻塞 240Hz 手绘，随时可取消），结果落入隔离 `proposal/*` 影子分支，支持 **120Hz GPU 红蓝对比（青蓝草稿 + 朱红新线稿）/ 叠加 / 卷帘分屏**、±1px 偏移微调、自动 Sobel 防漂移对齐、一键 **转为原生矢量层并用当前笔刷重绘** 及可跳过的 **逐笔勾线演示动画**；普通栅格线稿图层也可直接通过 **图层 → 矢量化栅格图层（当前笔刷重绘）** 完全离线转换为可锚点编辑与交点擦除的 `Vector` 图层（同步暴露为 MCP `raster_vectorize_to_layer` 原语）。

---

## 纯净后台延时录制与 MP4 / MOV 导出

桌面端采用 **Commit 驱动** 的无遮挡录制机制（`saier-timelapse`）：

1. 落笔过程中零屏幕截图开销，仅在抬笔提交或图层变动时记录只读快照与 `0.25px` 增量轨迹。
2. 输出画面自动去除界面面板、画布缩放与旋转抖动，并自动过滤被 `Discard` 的 AI 影子分支试错。
3. 在底部回放条可即时拖动进度预览逐笔演变，导出时按三级优先级自动适配：
   - **Tier 1（FFmpeg）**：优先调用系统 `PATH` 或 `<app_data_dir>/bin` 中按需安装的独立 `ffmpeg`，导出 **30s 精华延时 MP4** 或 **逐笔轨迹 MP4**。
   - **Tier 2（macOS / Windows 系统原生硬件编码）**：无 FFmpeg 时，macOS 自动调用 `/usr/bin/avconvert`，Windows 自动调用零依赖系统 **MediaFoundation (`IMFSinkWriter`)** 直出 `+faststart` H.264 MP4。
   - **Tier 3（纯 Rust 内置封装）**：离线兜底直出 QuickTime Photo-JPEG `.mov` 与 `PNG` 帧序列，确保导出永不失败。

---

## Windows 原生数位板、透明剪贴板与单实例体验

在 Windows 桌面端（`Saier Studio`）中：

- **Wintab32 + Windows Ink 双栈热切换**：内置零依赖 `wintab32.dll` + Windows Ink 高频历史点采集（可随时在设置切换），自动抑制长按右键圆圈与按压水波纹干扰；
- **毫秒级 COM 原生文件对话框**：打开/保存/选目录直接调用 Win32 COM `IFileOpenDialog` / `IFileSaveDialog` 并模态挂靠主窗口，无命令行子进程闪烁；
- **全透明 Alpha 系统剪贴板互通**：复制与粘贴自动读写 `"PNG"` 与 `CF_DIBV5`（32-bit BGRA Alpha），与浏览器、微信/QQ、PureRef、PS / CSP 互贴可完整保留半透明抗锯齿边缘，不再出现黑/白底问题；
- **单实例标签页打开**：通过 NSIS 安装包安装并关联 `.saier` / `.saierbrush` / `.psd` / `.sai2` 后，在资源管理器中双击多个文件会自动路由到已打开窗口的新标签页。

---

## 自动更新与关闭开关

桌面端启动时会通过 `https://dl.yunle.fun/saier/studio-latest.json`（优先官方 CDN，过渡期兼容 jsDelivr / `raw.githubusercontent.com` 镜像回退）静默检查新版本，并在下载后执行纯 Rust SHA-256 摘要校验。

如需关闭启动自动检查：

- 在界面中打开 **Settings → Software Updates** 关闭自动检查（或点击更新提示条上的 **Disable Auto-Check**）；
- 或在启动时设置环境变量 `SAIER_DISABLE_AUTO_UPDATE=1`。关闭后仍可随时手动点击 **Check for Updates**。
