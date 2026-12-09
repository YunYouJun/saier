---
title: Painting Benchmark
---

# Saier Painting Benchmark (`avatar-chibi-v1`)

让多模态大模型通过 Saier Headless MCP（`saier-studio mcp-stdio`）**从零手写笔刷轨迹、形状填充与图层剪贴蒙版**临摹 768×768 插画，验证代理式绘图（Agentic Painting）在空间定位、结构控制、工程回放一致性与成本效率上的表现。

> [!NOTE]
> 当前单图单次测试（`1 task × N=1`）定位为 **Pilot / Showcase（`N=1`）**，重点在于公平展示不同模型通过 MCP 真实作画的能力与轨迹效果；不同 CLI/Harness 轮次会在汇总表中明确标注来源，避免跨 Harness 过度解读。

## 公平性规则与校验

1. **禁止图像生成与贴图捷径**：禁用文生图模型，禁止在作画脚本（`paint.ts`，兼容历史 `paint.py`）中直接或嵌套（包括 `batch_execute` 内部）调用 `raster_apply_patch`。
2. **禁止像素采样与轮廓提取**：禁止用 `sharp`/`canvas` 或 `PIL`/`cv2` 等库读取 `ref.jpg` / `ref-grid.png` 像素生成坐标；只能通过视觉读图定位并手写坐标与笔刷参数。新轮次统一编写 `paint.ts`（直接复用 `scripts/painting-benchmark/mcp-client.ts`，由 Node 原生 ESM 执行）。
3. **统一预算与产出**：768×768 画布、12 分钟（720s）限时、Two-Pass 线稿 + 剪贴蒙版规范；要求输出可编辑的 `.saier` 工程、`final-canvas.png`、`replay-100.png`、`trajectory-replay.mp4`、`timelapse.mp4`、`recording-status.json` 与 `meta.json`。
4. **工程一致性校验**：`pnpm bench:paint:audit`（`scripts/painting-benchmark/audit.ts`）自动检查必备产物、对 `paint.ts` / `paint.py` 做静态审计（含嵌套 `batch_execute` 拦截），并对比 `final-canvas.png` 与 `replay-100.png` 的全图 MAE 与前景区域 MAE（排除白色背景干扰）。

## 统一费用与多币种展示口径

所有成本统计以 `pricing.v1.json` 中记录的 **公开 API 美元单价（USD / 1M tokens）** 为单一基准，分 4 个不重叠计费桶核算：

`est_cost_usd = (input * r_in + cache_read * r_cr + cache_write * r_cw + output * r_out) / 1e6`

- 底层 `latest.json` 保存未舍入的 `est_cost_usd`、完整 token 分项及 `pricing_date`。
- **X / 海外展示（16:9）**：直接展示美元估算成本（如 `~$0.05`）。
- **国内平台展示（抖音 / B站 9:16）**：按 `pricing.v1.json` 声明的固定汇率 `1 USD = 7.00 CNY` 换算为人民币展示（如 `~¥0.35`）。
- **缺失数据原则**：对于未记录分项 token 的历史订阅 CLI 轮次（如 Round 1 Codex 仅记总 token、`agy` 未落盘 token）或暂未公布公开 API 单价的模型，`est_cost_usd` 一律保留 `null` 并写明 `cost_basis` / `missing_reason`，不伪造估值。

## 仓库目录与常用命令

- 任务冻结输入：[tasks/avatar-chibi-v1/](./tasks/avatar-chibi-v1/PROMPT.md)（`ref.jpg`、`PROMPT.md`）
- 公开费率快照：[pricing.v1.json](./pricing.v1.json)
- 汇总数据集与报告：[latest.json](./latest.json) · [latest.md](./latest.md)
- TypeScript ESM 工具链：`scripts/painting-benchmark/{mcp-client,pricing,audit,run,compose}.ts`（原始 `.saier`、视频与日志存放在 scratch 目录，不提交进 Git）

## 运行前置条件与性能基准说明

- **基准脚本依赖**：运行 `bench:paint` / `bench:paint:audit` / `bench:paint:compose` 需保证 `ffmpeg` 与 `ffprobe` 在 `PATH` 中（可通过 `FFMPEG_BIN` / `FFPROBE_BIN` 环境变量覆盖），以及 `saier-studio`（可通过 `SAIER_STUDIO_BIN` 指定）与目标 Runner CLI（`dsh` / `codex` / `agy`）；`compose.ts` 在 macOS 下还会调用 `swift` 生成高清标题条。
- **GPU 性能严格预算断言**：常规 `cargo test` 会运行 4096×4096 `250px` GPU 湿画性能基准并打印耗时指标，但仅在显式设置 `SAIER_PERF_STRICT=1` 时启用 `< 16.6ms` 硬件帧率门槛断言（避免不同 CI 硬件/软件渲染器抖动）。
- **历史批次说明**：`latest.json` 中已录得的 Round 1 / Round 2 结果带有一并标注的历史审计作用域与超时标记（`timed_out`）。

```bash
# 1. 运行单个模型（默认通过 dsh headless + Magpie，输出到指定 scratch 目录）
pnpm bench:paint -- \
  --runner dsh \
  --id deepseek-v4.1-flash \
  --model workbuddy/deepseek-v4.1-flash \
  --label "DeepSeek-V4.1-Flash" \
  --effort max \
  --out-dir /tmp/saier-bench/runs/deepseek-v4.1-flash

# 2. 审计单个运行目录（公平性 + 8项文件 + Live/Replay 像素一致性）
pnpm bench:paint:audit -- --run-dir /tmp/saier-bench/runs/deepseek-v4.1-flash

# 3. 合成 X 16:9（美元）或 抖音 9:16（人民币）对比图与视频
pnpm bench:paint:compose -- \
  --manifest /tmp/saier-bench/cohort.json \
  --layout 2x4 --currency usd --out-dir /tmp/saier-bench/out-x
pnpm bench:paint:compose -- \
  --manifest /tmp/saier-bench/cohort.json \
  --layout douyin-9x16 --currency cny --out-dir /tmp/saier-bench/out-dy
```
