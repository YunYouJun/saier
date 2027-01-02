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

::: info 云打样（YunMerch）独立制品客户端
面向同人周边与 3D 样机的独立客户端 **云打样（YunMerch）** 使用独立官网下载页：<https://www.yunle.fun/apps/yunmerch>（网页在线试玩：<https://saier.yunle.fun/merch/>）。
:::

## 安装包与配套组件说明

在目标 `studio-v*` 版本的资产列表中，按系统选择下列安装包。macOS 仅发布旗舰原生版 `Saier.app`（Apple Silicon · macOS 15+）。

| 平台 / 组件                       | 产物文件名                                                                  | 说明                                                                                                                                                                                          |
| --------------------------------- | --------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **macOS 原生版（Apple Silicon）** | `Saier-Native-macos-arm64.dmg` / `.zip`                                     | macOS 15 或更新版本，SwiftUI + AppKit + Metal。源码构建的 App 名为 `SaierNative.app`。                                                                                                        |
| **Windows (`x86_64`)**            | `Saier-Studio-windows-x86_64-setup.exe` / `Saier-Studio-windows-x86_64.zip` | 原生自包含 WinUI 3 + DX12（`SaierWin.exe` + `saier_studio_ffi.dll`）。NSIS 安装包注册 `.saier` / `.saierbrush` / `.psd` / `.sai2` 文件关联。便携版请完整解压到同一目录后运行 `SaierWin.exe`。 |
| **Linux 无头 CLI / MCP**          | `saier-studio-cli-linux-x86_64.tar.gz`                                      | 命令行引擎，运行 `saier-studio mcp-stdio` 可使用 23 个原生 MCP 工具。                                                                                                                         |
| **Windows 无头 CLI / MCP**        | `saier-studio-cli-windows-x86_64.zip`                                       | Windows 命令行引擎与无头 MCP 服务。                                                                                                                                                           |
| **Blender 桥接与 3D 样机**        | `saier-studio-blender-bridge.zip`                                           | 约 10 KB 纯 Python 扩展（相机/通道实时同步 + 3D 烫金印刷样机渲染）。客户端内置一键按平台安装最新 Blender LTS，亦支持手动安装。                                                                |

桌面安装包均使用 Rust 绘画引擎，不打包 Electron 或静态 FFmpeg。各版本的大小和校验值以下载页与发行清单为准。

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

## 安装与首次启动

- **macOS**：打开与所选版本对应的 `.dmg`，将 `Saier.app` 拖到「应用程序」，再双击打开。已签名并公证的发行包按系统提示确认即可。若你收到维护者提供的未公证内测包，先核对来源和 SHA-256。尝试打开后，可在「系统设置 → 隐私与安全性」中选择「仍要打开」，只为该 App 添加例外。遇到提示文件损坏或被识别为恶意软件时，请从可信入口重新获取安装包。[Apple 的首次启动说明](https://support.apple.com/zh-cn/102445)
- **Windows** 0.4.0 暂未嵌入 Authenticode 签名。安装前请按[代码签名政策（Code signing policy）](https://github.com/YunYouJun/saier/blob/main/CODE_SIGNING.md)核对[下载文件的签名记录](https://github.com/YunYouJun/saier/attestations/80811321)。使用便携版时请将整个 ZIP 解压到同一目录。若核验失败，请停止安装。

## 从源码构建与运行

```bash
# 1. Windows 原生 WinUI 3 源码运行或打包自包含便携 .zip + NSIS setup.exe：
pnpm studio:win:desktop
pnpm studio:win:bundle

# 2. 在 macOS 上运行原生 SwiftUI + Metal 壳（apps/macos + saier-studio-ffi）
pnpm studio:macos:native

# 3. 打包本地原生 macOS SwiftUI + Metal App（SaierNative.app）
pnpm studio:macos:bundle        # 或使用别名 pnpm studio:macos:native:bundle

# 4. 启动无头 MCP Server（Linux / macOS / Windows 通用）
pnpm studio:mcp
```

更多发布规范与自动更新机制见 [Cross-Platform Release Engineering](/design/release-engineering) 与 [原生引擎架构](/design/native-engine)。
