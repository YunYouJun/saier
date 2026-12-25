---
title: Remote Headless Node (saier-studio serve)
---

# Linux 无头远端工作节点（`saier-studio serve`）

> 相关决策见 [D21](./decisions#d21)。

随着 `egui` / `SDL3` 旧桌面壳下线，Saier 形成清晰的四端分工：

- **macOS**：SwiftUI + Metal（`apps/macos`）
- **Windows**：WinUI 3 + DX12（`apps/windows`）
- **Web / Mobile**：Vue + PixiJS v8 + `saier-wasm`（Linux 桌面交互直接走浏览器）
- **Linux / CLI**：纯无头 `saier-studio`（`self-check` / `mcp-stdio` / `bridge-serve` / `serve`）

## 核心原则：本地绘画 + 远端算力

`saier.remote-headless.v1` 采用 **模式 A（远端工作节点）**：

- 数位板压感与笔刷渲染始终在 macOS Metal / Windows DX12 本地运行，保证零网络延迟。
- Linux 主机作为无头服务端承载 AI Agent / MCP 工具调用、Proposal 审阅、`.saier` 工程推拉与轨迹导出。

## 启动无头节点

```bash
# 推荐：仅绑定回环地址，并通过 SSH 端口转发给 Mac / Windows
saier-studio serve --width 2048 --height 2048
# 或使用仓库脚本：
pnpm studio:serve -- --width 2048 --height 2048 --project ./work.saier --autosave

# 在 Mac / Windows 上建立 SSH 隧道
ssh -L 47393:127.0.0.1:47393 user@linux-host
```

如需在局域网非回环地址监听，必须配置 Bearer Token（或显式 `--allow-insecure-no-auth`）：

```bash
SAIER_REMOTE_TOKEN=your-secret saier-studio serve --bind 0.0.0.0:47393
```

### 常用参数

| 参数                       | 默认值            | 说明                                          |
| -------------------------- | ----------------- | --------------------------------------------- |
| `--bind <ip:port>`         | `127.0.0.1:47393` | 监听地址（环境变量 `SAIER_REMOTE_BIND`）      |
| `--port <port>`            | `47393`           | 未显式指定 `--bind` 时覆盖 `127.0.0.1` 端口   |
| `--token <secret>`         | 无                | Bearer 令牌（环境变量 `SAIER_REMOTE_TOKEN`）  |
| `--allow-insecure-no-auth` | `false`           | 显式允许非回环地址无鉴权监听（不推荐）        |
| `--width` / `--height`     | `2048` / `2048`   | 新建画布尺寸（16..=65536）                    |
| `--project <path.saier>`   | 无                | 启动时打开或新建 `.saier` 工程                |
| `--autosave`               | `false`           | 每次变更后自动增量保存到 `--project`          |
| `--timelapse-max-dim <px>` | `1024`            | 延时缩略图最大边长（`--no-timelapse` 可关闭） |
| `--no-trajectory`          | `false`           | 关闭轨迹记录（`--no-hover` 仅关闭悬停轨迹）   |

## HTTP/1.1 API（`saier.remote-headless.v1`）

除 `GET /v1/health` 外，若服务端启用了令牌，其余接口均须携带 `Authorization: Bearer <token>`（服务端使用常量时间比较）。

| 方法 & 路径                 | 鉴权 | 说明                                                                                            |
| --------------------------- | :--: | ----------------------------------------------------------------------------------------------- |
| `GET /v1/health`            |  否  | 探活，返回协议版本、OS/架构、无头 GPU 后端及 `auth_required`                                    |
| `GET /v1/status`            |  是  | 返回画布尺寸、图层数、`revision`、活跃 Proposal、轨迹笔数与工程路径                             |
| `GET /v1/preview`           |  是  | 支持 `max_dim`（64..=2048）、`branch=main\|proposal`、`format=png\|json`；附 `X-Saier-Revision` |
| `GET /v1/project`           |  是  | 下载当前权威 `.saier` SQLite 快照                                                               |
| `POST /v1/project`          |  是  | 上传 `.saier`（上限 128 MiB）替换当前远端会话并递增 `revision`                                  |
| `GET /v1/trajectory`        |  是  | 导出 `saier.trajectory.v1` JSON                                                                 |
| `POST /v1/mcp`              |  是  | 执行单条 MCP JSON-RPC 2.0 请求（与 `mcp-stdio` 共用 `handle_json_rpc_line`）                    |
| `POST /v1/proposal/accept`  |  是  | 采纳活跃 Proposal（或请求体指定 `proposal_id`）并合并到 `main`                                  |
| `POST /v1/proposal/discard` |  是  | 丢弃活跃 Proposal（或请求体指定 `proposal_id`）                                                 |

## 客户端接入

- **macOS 原生版**：打开 **设置 → AI 协同 → Linux 无头远端节点（`saier-studio serve`）**，填入地址（默认 `http://127.0.0.1:47393`）与可选令牌（仅存内存，可由 `SAIER_REMOTE_TOKEN` 预填），支持自动监听预览、推送当前画布、拉取远端工程到新标签页及采纳/丢弃 Proposal。
- **Windows 原生版**：打开 **设置 → Blender 桥接与远端节点 → Linux 无头远端节点（`saier-studio serve`）**，基于零反射 AOT 安全的 `HttpClient`（HTTP/1.1，无 `msquic` 依赖）提供完整连接、预览、推送、拉取与 Proposal 审阅能力。
