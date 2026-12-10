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

## 工程存储、60s 自动保存与 PSD 互通

- **内容寻址增量 `.saier` 工程**：按 `⌘S` / `Ctrl+S` 保存为 `.saier` 文件（SQLite WAL + `zstd` 压缩）。仅写入变更的 `256×256` 瓦片块，同时完整持久化图层树、历史提交与绘制轨迹。
- **60 秒后台自动保存与异常恢复**：创作过程中每 60 秒自动向系统应用数据目录落盘恢复快照；若程序意外关闭，下次启动时会自动提示按标签页安全恢复未保存草稿。
- **多图层 PSD 导入与导出**：支持保留中文图层名、图层组（Folder）、剪贴蒙版、不透明度及常用混合模式（Normal / Multiply / Screen / Overlay / AddGlow），方便在 SAI2 / CSP / Photoshop 间往返协作。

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
- **单实例标签页打开**：通过 NSIS 安装包安装并关联 `.saier` / `.saierbrush` / `.psd` 后，在资源管理器中双击多个文件会自动路由到已打开窗口的新标签页。

---

## 自动更新与关闭开关

桌面端启动时会通过 `https://dl.yunle.fun/saier/studio-latest.json`（优先官方 CDN，过渡期兼容 jsDelivr / `raw.githubusercontent.com` 镜像回退）静默检查新版本，并在下载后执行纯 Rust SHA-256 摘要校验。

如需关闭启动自动检查：

- 在界面中打开 **Settings → Software Updates** 关闭自动检查（或点击更新提示条上的 **Disable Auto-Check**）；
- 或在启动时设置环境变量 `SAIER_DISABLE_AUTO_UPDATE=1`。关闭后仍可随时手动点击 **Check for Updates**。
