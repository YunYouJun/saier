# Shared Schemas (`schemas/`)

本目录存放 TypeScript（`packages/*`）与 Rust（`crates/*`）共享的协议、预设与文件格式 Schema，确保 Web 端与原生引擎在数据结构演进时保持单一事实来源。

## 文件清单

- [`mcp-tools.v1.json`](./mcp-tools.v1.json)：Saier Native MCP Server v1 工具原语的输入参数契约。
- [`brush-preset.v2.json`](./brush-preset.v2.json)：跨端共享的笔刷预设 v2 契约（动力学、自定义位图笔尖/纸纹、混色参数与开源署名元数据）。
- [`brush-package.v1.json`](./brush-package.v1.json)：自包含的 `.saierbrush` / `.saierbrushes` 便携笔刷资源包格式契约（含灰度资产、确定性预览与完整性摘要）。
- [`blender-bridge.v1.json`](./blender-bridge.v1.json)：Blender 5.2 LTS 实时桥接插件与 Saier Studio 之间通信的数据契约。
- [`app-release-manifest.v1.json`](./app-release-manifest.v1.json)：跨端桌面客户端分发清单 v1 契约（主分发源为 `https://dl.yunle.fun/saier/studio-latest.json` 等对象存储 CDN 通道，过渡期兼容 `release-meta` 分支镜像，供落地页下载指引、`/download` 与桌面客户端检查更新统一消费）。
- [`studio-cloud-sync.v1.json`](./studio-cloud-sync.v1.json)：桌面端（macOS 首发，后续 Win/Linux 复用）云乐坊账号与云端 `.saier` 画稿同步契约（复用单 `saier-macos` 多资源授权、遵循通用云乐坊会员 `quota.singleFileLimitBytes`、支持云乐坊 COS 默认空间与会员专属 Google Drive 抽象提供方，以及 Rust 单文件紧凑快照导出/只读载入边界）。
- [`extension-package.v1.json`](./extension-package.v1.json)：声明式扩展包 `.saierext` v1 契约（主题皮肤、纸纹贴图、笔刷预设、参数化栅格滤镜管线与单步可撤销原子命令宏，ADR D20 / M11-04）。
- [`component-catalog.v1.json`](./component-catalog.v1.json)：第一方按需进程外组件目录 v1 契约（SHA-256 校验、`current/` ↔ `previous/` 原子激活与回滚，覆盖 FFmpeg / Blender 等重型运行时，ADR D20 / M11-03）。
- [`trajectory.v1.json`](./trajectory.v1.json)：跨端统一的绘制轨迹 JSON 格式 v1 契约（`.saier.trajectory.json`），对齐 Web 可读操作流与 Rust 原生全量回放能力（画布上下文、去重资源池、浮点运笔、抬笔轨迹、填充、图层操作及无损扩展）。
- [`print-template.v1.json`](./print-template.v1.json)：跨端统一的同人/商稿制品模板契约 v1（吧唧徽章、本子单页/封面书脊、立牌/挂件、明信片/色纸/拍立得/透卡/票根），包含物理毫米尺寸、出血/裁切/安全/折线/打孔/插槽参考线参数与非破坏性预览开关。
- [`golden/brush-algorithms.v1.json`](./golden/brush-algorithms.v1.json)：跨端笔刷核心算法黄金测试夹具（SAI2 23 档防抖器、向心 Catmull-Rom 细分、Dab 间距/半径包络）。其中 Rust `BrushPreset::spacing` 以**直径**为基准，而 TS `SimpleBrushEngine` `spacingRatio` 以**半径**为基准，单位换算遵循 `tsSpacingRatio = 2 * rustSpacing`（各自平台保留独立的下限与压感取样策略：Rust 最小间距 `0.5px` 且取段平均压感，TS 最小间距 `1.0px` 且每段首步取上一段终点压感、段内后续步取上一 Dab 压感）。
