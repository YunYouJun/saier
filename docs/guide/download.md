---
title: 客户端下载 (Saier Studio)
---

# 下载 Saier Studio 原生客户端

**云绘（Saier）** 同时提供免安装即开即用的 [Web 在线预览版](https://saier.yunle.fun) 与面向专业插画创作的 **Saier Studio 原生桌面客户端**。

## 官方下载入口

| 入口                  | 地址                                            | 说明                                                                                                           |
| --------------------- | ----------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| **Web 客户端下载页**  | <https://saier.yunle.fun/download>              | 自动检测系统并展示当前版本的直链下载、文件大小与 SHA-256 摘要                                                  |
| **云乐坊应用主页**    | <https://www.yunle.fun/apps/saier>              | 产品介绍、更新亮点与推荐安装包入口                                                                             |
| **自动更新清单 JSON** | `https://dl.yunle.fun/saier/studio-latest.json` | `app-release-manifest.v1` 主分发清单（Cloudflare R2 CDN 直连，并附各版本 `SHA256SUMS.txt` 与 GitHub 镜像回退） |
| **GitHub Releases**   | <https://github.com/YunYouJun/saier/releases>   | 查看所有 `studio-v*` 正式/预览版本、Release Notes 与完整备用资产列表                                           |

::: tip 提示
本仓库同时发布 npm 库（tag `v*`）与原生桌面端（tag `studio-v*`），请通过上方的下载页、Release Manifest 或 `studio-v*` 标签页获取桌面安装包，避免直接使用 `/releases/latest` 被 npm 发版覆盖。
:::

## 安装包与配套组件说明

| 平台 / 组件                       | 产物文件名                                                                   | 参考体积           | 说明                                                                                                                                                                                                               |
| --------------------------------- | ---------------------------------------------------------------------------- | ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **macOS (Apple Silicon `arm64`)** | `Saier-Studio-macos-arm64.dmg`<br>`Saier-Studio-macos-arm64.zip`             | 约 9.6 MB / 9.4 MB | 预构建自包含 `Saier.app`（Rust + `wgpu` Metal + `egui` + 已捆绑 `libSDL3.0.dylib`，无需 Homebrew）；`.dmg` 为推荐磁盘镜像。原生 SwiftUI + Metal 壳（`apps/macos` → `SaierNative.app`）可通过下方源码命令运行与打包 |
| **Windows (`x86_64`)**            | `Saier-Studio-windows-x86_64-setup.exe`<br>`Saier-Studio-windows-x86_64.zip` | 约 4.5 MB / 8.7 MB | `setup.exe` 为 NSIS 安装包（自动注册 `.saier` / `.saierbrush` / `.psd` / `.sai2` 关联）；`.zip` 为便携压缩包，解压后保持 `saier-studio.exe` 与 `SDL3.dll` 在同一目录即可运行                                       |
| **Linux Headless CLI / MCP**      | `saier-studio-cli-linux-x86_64.tar.gz`                                       | 约 4.1 MB          | 无窗口纯引擎二进制，提供 `saier-studio mcp-stdio` 等 21 个原生 MCP 工具                                                                                                                                            |
| **Windows Headless CLI / MCP**    | `saier-studio-cli-windows-x86_64.zip`                                        | 约 4.0 MB          | Windows 命令行与无头 MCP stdio Server                                                                                                                                                                              |
| **Blender 5.2 LTS Bridge**        | `saier-studio-blender-bridge.zip`                                            | 约 10 KB           | 安装到 Blender 5.2+ 的纯 Python 标准库扩展，用于实时同步相机透视与渲染深度/遮罩通道                                                                                                                                |

::: info 为什么原生客户端只有 ~9 MB？
Saier Studio 全量基于纯 Rust LTO 编译（`wgpu` + `SDL3` + `egui`），不打包 Electron / Chromium 运行时，也不内置数十 MB 的静态 FFmpeg 二进制（延时导出采用 **本机 FFmpeg → macOS `avconvert` / Windows MediaFoundation 原生硬件 MP4 → 内置 QuickTime `.mov`** 三级回退），因此在提供硬件级压感、免 FFmpeg 硬件 MP4 直出与 16-bit GPU 瓦片计算的同时保持了毫秒级冷启动与极小安装包体积。
:::

## 校验安装包完整性（SHA-256）

每次发布都会生成统一的 `SHA256SUMS.txt`，可在终端核对下载文件哈希：

```bash
# macOS / Linux
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

```powershell
# Windows PowerShell
Get-FileHash .\Saier-Studio-windows-x86_64.zip -Algorithm SHA256
```

## 首次启动说明（未签名 MVP 构建）

在正式启用 Apple Developer ID 与 Windows Authenticode 代码签名前，系统安全提示可按以下方式放行：

- **macOS Gatekeeper**：
  1. 将 `Saier.app` 拖入 `/Applications`；
  2. 右键 `Saier.app` → **打开**，或在 **系统设置 → 隐私与安全性** 中点击 **仍要打开**；
  3. 或在终端执行：`xattr -cr /Applications/Saier.app`。
- **Windows SmartScreen**：
  1. 推荐直接运行 `Saier-Studio-windows-x86_64-setup.exe` 安装；若使用便携版 `Saier-Studio-windows-x86_64.zip`，请完整解压到普通目录（**不要**直接在压缩包预览窗口中双击 `.exe`，须确保 `saier-studio.exe` 与 `SDL3.dll` 位于同一文件夹）；
  2. 若弹出 SmartScreen 拦截，点击 **更多信息 → 仍要运行**。

## 从源码构建与运行

```bash
# 1. 运行跨平台桌面版（Rust + SDL3 + wgpu + egui）
pnpm studio:desktop
# Windows 源码运行或打包便携 .zip + NSIS setup.exe：
pnpm studio:win:desktop
pnpm studio:win:bundle

# 2. 在 macOS 上运行原生 SwiftUI + Metal 壳（apps/macos + saier-studio-ffi）
pnpm studio:macos:native

# 3. 打包本地 macOS .app / .dmg
pnpm studio:macos:bundle        # SDL3 + egui 版 Saier.app
pnpm studio:macos:native:bundle # SwiftUI + Metal 版 SaierNative.app

# 4. 启动无头 MCP Server
pnpm studio:mcp
```

更多发布规范与自动更新机制见 [Cross-Platform Release Engineering](/design/release-engineering) 与 [原生引擎架构](/design/native-engine)。
