---
title: 笔迹录制与回放
---

# 笔迹录制与回放

Saier 的工程文件保存最终像素，统一绘制轨迹（`saier.trajectory.v1`，后缀 **`.saier.trajectory.json`**）则记录“怎样画出来”：文档空间浮点坐标、压感、倾角、时间、笔刷/位图去重资源池、抬笔悬停、填充与图层操作。需要可靠恢复作品时保存 `.saier` 工程文件；需要跨端回放、问题复现、AI 脚本生成或重绘演示时保存 `.saier.trajectory.json`。

## 在在线画板中使用

1. 点击工具栏中的录制按钮，按钮提示从“开始笔迹录制”变为“停止笔迹录制”。
2. 正常绘制。只有开启录制后完成的笔迹会进入当前日志，工具栏会显示已记录数量。
3. 点击停止录制，避免把后续编辑继续写入同一段日志。
4. 点击回放控制条的“回到开头”，再点击“播放”；也可以拖动位置、逐笔前进或调整速度。
5. 回放会覆盖显示一个独立预览，并按每个 point / tick 的原始时间播放，不会给当前工程增加像素或撤销记录。点击“关闭回放预览”返回编辑画布。

控制条没有笔迹时会提示“先开启录制，再绘制笔迹即可回放”。直接在未清空的原画布上重复绘制相同笔迹通常看不出变化，因此回放必须从录制开始时捕获的基线快照，在临时 Painter 中重建。

录制关闭期间发生的绘制、图层增删或滤镜操作不会进入 stroke log。若中途做了这类编辑，请先清空上一段录制，再重新开启录制，让界面以最新工程建立新的基线；仅暂停观看、未修改工程时可以继续沿用当前录制段。

## 导出与导入（统一 `.saier.trajectory.json`）

Saier 跨端（Web 在线画板、macOS / Windows / egui 桌面端与 MCP）统一使用 `saier.trajectory.v1` 格式（文件后缀 **`.saier.trajectory.json`**）：

- **导出轨迹 JSON**：保存画布尺寸、纸色、图层属性、去重后的笔刷/笔尖资源池以及完整操作流（笔刷、橡皮、抬笔移动、填充、清层/删层、干湿烘干等）。独立 JSON 轨迹可读且便于 AI / 脚本生成或版本对比。
- **双模式导入**：
  - **载入回放（`replay_only`）**：仅载入录制缓存并进入隔离的逐笔回放预览，**不会**改动当前画布像素或撤销历史。
  - **重绘到画布（`redraw_to_canvas`）**：将轨迹完整重绘为图层并作为单次可撤销操作提交到当前画布（空画布下桌面端与 MCP 支持同步调整画布尺寸）。
- **MCP 原语**：`recording_export(kind = "trajectory_json")` 导出统一格式；`recording_import(path | trajectory, mode = "replay_only" | "redraw_to_canvas", append, resize_canvas)` 支持无头导入与重绘。
- **桌面端快捷入口**：macOS / Windows / egui 菜单与录制弹出层均提供导出/载入回放/重绘到画布；直接将 `.saier.trajectory.json` 拖放或打开到窗口默认走安全的「载入回放」模式，不会修改当前画布。
- **Web 跨端导入提示**：在 Web 端导入包含原生专用操作（如 `hover`、`fill`、`layer:dry`）的轨迹时，会保留全部标准笔迹并明确提示跳过的操作数量；直接将 `.saier.trajectory.json` 拖放进主画板即可自动开启隔离回放预览。
- **独立复现预览页（`/replay`）**：可在主菜单「文件 → 轨迹复现预览…」打开独立预览页，支持拖放文件、`?url=` 远程加载与内置示例，在浏览器中纯前端逐笔复现多图层混合模式、剪贴蒙版、闭口填充、抬笔悬停轨迹/笔尖圆环，并支持导出当前帧 PNG。

轨迹 JSON 不包含基线像素；需要可靠恢复最终作品时，仍请保存 `.saier` 工程文件。

## 运行时 API

### 笔数统计与笔迹提交事件

运行时按文档维护本次编辑 session 中成功提交的本地笔迹数。画笔和橡皮都会计数，取消或没有产生像素的笔迹不会计数；undo / redo 不改变这个累计值，清空画布会将它归零：

```ts
const count = painter.getStrokeCount()
const anotherDocumentCount = painter.getStrokeCount(documentId)
```

只做统计、埋点或轻量插件通知时订阅 summary。它不会单独触发逐点录制、patch hash 或完整 commit 构造：

```ts
const dispose = painter.onStrokeCommitted((event) => {
  console.log(event.strokeNumber, event.tool, event.dirtyRect)
}, { detail: 'summary' })

// 插件卸载时释放订阅
dispose()
```

协作、回放或需要像素 patch 的插件使用完整事件。省略第二个参数仍默认为 `full`，以兼容已有调用方：

```ts
const dispose = painter.onStrokeCommitted(({ commit, patch }) => {
  persistStroke(commit, patch)
}, { detail: 'full' })
```

完整事件的 canonical point capture 是按需启用的；回调发生在 surface、文档 dirty state 和 undo history 已提交之后。插件应避免在同步回调里执行耗时计算。

录制是 opt-in 的：

```ts
const painter = createPainter({ view: canvas, backend: 'tiled' })
await painter.init()

painter.strokeRecording.setEnabled(true)
// 用户在这里绘制；runtime 会记录 stabilizer 之后的 canonical events。
painter.strokeRecording.setEnabled(false)

const trajectory = painter.strokeRecording.exportTrajectory()
const parsed = parseSaierTrajectoryJson(JSON.stringify(trajectory))
const { importedStrokes, skippedOperations } = previewPainter.strokeRecording.importTrajectory(parsed, { replace: true })
```

恢复或测试可同步重绘到画布（默认写入撤销历史）；有可见动画的预览应使用独立 Painter 和 timed API：

```ts
previewPainter.strokeRecording.redrawToCanvas()

await previewPainter.strokeRecording.replayStrokeTimed(stroke, {
  speed: 1,
  recordHistory: false,
  signal: abortController.signal,
})
```

不要把 replay 写回正在编辑的 Painter。正确的 timelapse 流程是“导入基线工程到临时 Painter → 按 revision 应用已完成操作 → 按事件时间播放当前笔迹 → 丢弃临时 Painter”。协议、确定性边界和协作 fallback 详见[笔迹录制与回放设计](/design/stroke-recording)。
