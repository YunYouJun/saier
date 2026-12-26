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
pnpm studio:serve --width 2048 --height 2048 --project ./work.saier --autosave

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
| `--autosave`               | `false`           | 配合 `--project`，将变更原子写回绑定的工程    |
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
| `POST /v1/proposal/accept`  |  是  | 将指定的 `proposal_id` 合并到 `main`，支持 `expected_revision` 校验                             |
| `POST /v1/proposal/discard` |  是  | 丢弃指定的 `proposal_id`，支持 `expected_revision` 校验                                         |

### 工程替换与自动保存

使用 `--project ./work.saier --autosave` 时，节点先完整读取并校验上传的工程，再检查目标文件是否被外部修改。成功写盘后才替换内存中的会话并递增版本。此后，绘制、采纳和丢弃提案都会写回同一文件。未启用自动保存时，上传只替换内存会话。

- 上传无效工程返回 `400`，目标文件出现外部变更返回 `409`。上传失败时会话和版本保持原样。
- 如果一次 MCP 编辑或提案操作已生效，但自动保存失败，响应会明确提示 `Change applied in memory but autosave failed`。外部修改冲突返回 `409`，其他保存错误返回 `500`。先通过 `GET /v1/project` 下载当前会话，再处理磁盘冲突，避免重复执行操作或重启丢失内存中的修改。
- 下载快照不改变自动保存绑定。用 MCP 的 `project_io(load)` 打开另一份文件会暂停对原路径的自动保存，避免覆盖原工程。

### 按预览审阅提案

1. 从 `GET /v1/status` 读取 `active_proposal_id` 与 `revision`。节点每次启动都会重新选取初始版本号，随后按变更递增。请使用返回值，避免把版本号当作操作次数。存在多个提案时，状态与 `branch=proposal` 均按分支名排序选第一项。
2. 获取 `GET /v1/preview?branch=proposal`。仅在图片解码成功且响应头 `X-Saier-Revision` 与状态版本一致时启用审阅操作。
3. 向 `/v1/proposal/accept` 或 `/v1/proposal/discard` 提交与预览对应的 JSON。例如，审阅 `proposal/alpha` 的第 17 版时发送以下内容。

```json
{ "proposal_id": "proposal/alpha", "expected_revision": 17 }
```

`proposal_id` 必填，空请求、`{}` 或空白 ID 返回 `400`。只传 ID 的旧调用仍可用，但无法检测同名提案的内容变动。两个桌面客户端都传入 `expected_revision`。提案已移除或版本已改变时，节点返回 `409` 并保留现场。请刷新预览后重新审阅。切换节点或令牌也需要重新加载预览。

## 客户端接入

- **macOS 原生版**：打开 **设置 → AI 协同 → Linux 无头远端节点（`saier-studio serve`）**，填入地址（默认 `http://127.0.0.1:47393`）与可选令牌（仅存内存，可由 `SAIER_REMOTE_TOKEN` 预填），支持自动监听预览、推送当前画布、拉取远端工程到新标签页及采纳/丢弃 Proposal。
- **Windows 原生版**：打开 **设置 → Blender 桥接与远端节点 → Linux 无头远端节点（`saier-studio serve`）**，基于零反射 AOT 安全的 `HttpClient`（HTTP/1.1，无 `msquic` 依赖）提供完整连接、预览、推送、拉取与 Proposal 审阅能力。
