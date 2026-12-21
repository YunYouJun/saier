---
title: MCP AI 协绘接入指南
---

# MCP AI 协绘接入指南

Saier Studio 内置无头 JSON-RPC 2.0 MCP Server（`saier-studio mcp-stdio`），让 Claude Desktop、Cursor、Codex CLI 等 AI 工具可以直接感知画布结构、截取带坐标系标尺的高清视图，并在独立的 **MVCC 影子分支（`proposal/*`）** 上绘制线稿、智能封闭填色与阴影提案。

## 一、准备 `saier-studio` 可执行文件

任选以下一种方式：

1. **下载预构建 Headless CLI**：前往 [客户端下载页](/guide/download) 下载对应平台的 `saier-studio-cli-linux-x86_64.tar.gz` 或 `saier-studio-cli-windows-x86_64.zip`，解压后将 `saier-studio` 加入 `PATH`。
2. **直接使用已安装的桌面客户端**（macOS 示例）：`/Applications/Saier.app/Contents/MacOS/saier-studio`。
3. **从仓库源码运行**：`cargo run -p saier-studio -- mcp-stdio`。

---

## 二、配置 MCP 客户端

### Claude Desktop / Cursor (`mcpServers`)

```json
{
  "mcpServers": {
    "saier-studio": {
      "command": "saier-studio",
      "args": ["mcp-stdio"]
    }
  }
}
```

### Codex CLI (`~/.codex/config.toml`)

```toml
[mcp_servers.saier_studio]
command = "saier-studio"
args = [ "mcp-stdio" ]
```

---

## 三、21 个原生 MCP 工具速查

契约定义于 [`schemas/mcp-tools.v1.json`](https://github.com/YunYouJun/saier/blob/main/schemas/mcp-tools.v1.json)，分为四类核心原语：

| 类别                      | 工具名                                                                                                                                                                       | 作用                                                                                                                                   |
| ------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| **Inspect（结构感知）**   | `scene_get_outline` / `scene_query_point`                                                                                                                                    | 读取图层树、语义角色（`LineArt` / `BaseColor` / `Shadow` 等）与像素归属                                                                |
| **Observe（视觉自检）**   | `canvas_capture_view`                                                                                                                                                        | 返回画布或局部 ROI 截图，支持叠加坐标系网格与标尺                                                                                      |
| **Branch（提案隔离）**    | `proposal_begin` / `proposal_commit` / `proposal_discard`                                                                                                                    | 在隔离的 `proposal/*` 分支作画，支持冲突策略（`FailOnConflict` / `PreferProposal` / `PreferTarget` / `ForkConflictingLayerToAiDraft`） |
| **Act（绘画与工程操作）** | `layer_mutate` / `vector_draw_strokes` / `vector_erase_intersection` / `smart_flood_fill` / `raster_draw_strokes` / `raster_fill_shape` / `raster_apply_patch`               | 建层、矢量/栅格落笔（含起收笔压感包络 `PressureEnvelope`）、矢量交点擦除、参考线稿自动闭口填色                                         |
| **Session & Recording**   | `pointer_move` / `project_io` / `history_undo` / `history_redo` / `recording_get_status` / `recording_configure` / `recording_export` / `recording_import` / `batch_execute` | 工程存取、撤销重做、延时与统一 `.saier.trajectory.json`（`saier.trajectory.v1`）导出/导入重绘与批量事务执行                            |

---

## 四、MVCC 影子分支协同工作流

1. **AI 在影子分支作画**：AI 调用 `proposal_begin` 创建 `proposal/<id>` 分支，人类的 `main` 主画布保持零锁、零抢占。
2. **桌面端可视化验收**：提案提交后，画师可在 Saier Studio 中切换 **半透明叠加对比** 或 **分屏卷帘对比** 实时审阅效果。
3. **无损合并或回滚**：
   - 点击 **采纳（Enter）**：将提案作为单条语义事务合并到 `main`；若后续后悔，只需按一次 `⌘Z` / `Ctrl+Z` 即可整包撤回。
   - 发生同瓦片编辑冲突时，支持自动分叉为旁路 `AiDraft` 图层，绝不静默覆盖人类笔迹。
   - 点击 **放弃（Esc）**：彻底丢弃提案并回收孤立瓦片，且不会污染延时录制回放。

更多底层机制见 [原生引擎架构 (Rust + wgpu + MCP)](/design/native-engine)。
