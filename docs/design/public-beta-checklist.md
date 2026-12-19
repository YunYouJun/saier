---
title: Public Beta Checklist
---

# Public beta 发布前 checklist

> 这份清单是 P9 后的发布收口，不等同于继续扩展引擎功能。目标是让用户第一次打开 site / 安装包时不会踩到明显断点。

## Blocking

- [x] **Mask 状态定稿**：P6-04 API / 像素路径已由 browser 测试覆盖；P6-06 默认用户 UI 已发布 lock alpha / clipping / mask controls。
- [x] **文档同步**：`README`、`docs/guide/`、`site` 文案统一到 `saier` / `@saier/*`，旧 `pixi-painter` 只保留为 legacy alias 说明。
- [x] **自定义笔刷说明**：已补 [Custom Brushes](../guide/custom-brushes)，覆盖 `createCustomPreset()` / `registerPreset()` / `.myb` 映射，并说明当前是运行时自定义，持久化需由宿主保存 preset 数据。
- [x] **发布 alias 策略**：正式发布主包 `saier`；旧 npm 包 `pixi-painter` 仅作为 deprecated compatibility alias 处理。发布步骤：先发布同版本 `saier`，再发布/更新 `pixi-painter` alias 包或执行 `npm deprecate pixi-painter@"<目标版本范围>" "pixi-painter has moved to saier; install saier instead"`；文档与站点不再推荐旧包名。
- [x] **完整 gate**：2026-07-01 已通过 `eslint .`、`tsc --noEmit`、`vitest`、`unbuild`(core / pixi / saier)、Nuxt production build、VitePress build。Codex runtime 的 `pnpm` 包装器会先触发非 TTY dependency purge 并失败；项目门禁用等价本地二进制验证。
- [x] **手动 smoke**：2026-07-01 已用生产构建 + Playwright 覆盖 site 新建画布、画笔、橡皮、图层、工程保存/读取、PNG 预览/下载、触控双指事件、压感事件抽样。
- [x] **YunLeFun 云同步前端 / 存储 API gate**：统一接入 YunLeFun 共享存储底座（`https://storage.yunle.fun/v1/storage` + `@yunlefun/auth` OAuth 2.1）：普通用户 100MiB、会员 1GiB、单文件 200MiB；Saier 上传走 `reserveStorageUpload -> presigned PUT -> finalizeStorageUpload`，删除走 `deleteStorageFile`。
- [x] **YunLeFun 共享存储后端 gate**：云端项目与笔刷库统一走 `storage.yunle.fun` 通用存储动作与 `kind/slotKey` policy：`listStorageFiles` 可按 `kind: 'brush-library'` + `slotKey: 'default'` 过滤，`reserveStorageUpload` 按 app/kind 限制 `brush-library` 为 JSON 且不超过 256KiB，`finalizeStorageUpload` 支持同一 `userId + appId + kind + slotKey` 的 singleton replacement；`getStorageQuota` 并发冲突已读回同步结果兜底；下载走通用 `downloadStorageFile`，后端只校验 owner / active / maxBytes，不解析 Saier 业务格式。
- [x] **YunLeFun 云同步真实账号 smoke**：使用真实普通账号验证 50MiB 上传成功、120MiB 因 100MiB 配额失败；使用真实会员账号验证 150MiB 上传、刷新列表、下载导入、删除；使用绕过前端的请求验证 `>200MiB`、伪造 `storageKey`、伪造 `fileID` 均被后端拒绝。P10 scoped 浏览器 smoke 与大文件/权限 smoke 均已通过，测试文件已清理且 `usedBytes` / `reservedBytes` 回到 0。
- [x] **YunLeFun 测试账号机制**：建立 [YunLeFun Test Accounts](./test-accounts) 规范，固定 `ylf_test_` 用户名前缀、owner/editor/viewer/member 四个槽位、`yunlefun.test-account.v1` marker、E2E secret 环境变量和重置策略。
- [x] **云存储路线定稿**：统一使用 `https://api.yunle.fun/v1/storage`（OAuth `resource` / JWT `aud`：`https://storage.yunle.fun`，PostgreSQL + 对象存储）的后端预留 / 确认 / 删除状态机与 OAuth 2.1 短期存储令牌（已由 `saier-storage-web` 合并入 `saier-web` / `saier-macos` 多资源授权），不直接向浏览器暴露存储凭据；扩容购买以后再做，quota 预留 `addonQuotaBytes`。
- [x] **笔刷云同步路线定稿**：自定义笔刷库作为 `saier.brush-library.v1` JSON 文件进入 YunLeFun shared storage，共用项目文件 quota，单个笔刷库额外限制 256KiB；前端使用通用 storage actions + `kind: 'brush-library'` + `slotKey: 'default'`，项目列表按 `kind: 'project'` 过滤，避免笔刷库混入工程文件列表。

## Should

- [x] **笔刷持久化示例**：site 已提供账号级 localStorage fallback；2026-07-03 真实账号浏览器 smoke 已验证 YunLeFun shared storage 路径：保存自定义笔刷后上传 brush library，清本地缓存刷新可从云端拉回；删除后同步空库，清缓存刷新不再出现。
- [x] **浏览器兼容矩阵**：已补 [Browser compatibility matrix](./browser-compatibility-matrix)，覆盖 Chrome / Edge / Safari / iPadOS Safari 当前可用性、自动化覆盖边界、发布前手动 smoke 要求与已知限制。
- [x] **性能基线截图 / 留档**：2026-07-06 已通过 `pnpm perf:baseline` 生成并提交 `docs/design/performance-baseline/latest.{json,md,png}`，覆盖 1024² / 4096² 下 dab throughput、tile 数、内存估算与长时间绘画稳定性曲线；自动化同时覆盖 4096² 稀疏 tile + 内存估算、tile buffer / GPU texture 内存快照、同帧多 dab 合并上传、5000 dab 下 tile sprite / upload 不随 dab 数线性增长。
- [x] **错误提示**：backend 不支持 sampler 时，涂抹 / 水彩类 preset 会提示需要取色采样 / tile 后端；外部 engine 未加载时提示对应引擎缺失；项目导入失败区分文件读取失败、JSON 无效、非 Saier 工程。

## Experimental

- [ ] 真实 `MyPaintBrushEngineWasm`。
- [ ] `.myb` 像素级 parity。
- [ ] PSD 完整兼容。
- [x] **多人协作 v1 gate**：进入 [P13 cloud rooms](./cloud-rooms)，前端统一通过 `NUXT_PUBLIC_SAIER_ROOMS_API` HTTP Bearer 协议对接房间服务；P13-06 双账号验收已覆盖 snapshot join、committed stroke sync、layer command sync、只读 guard、第三会话 snapshot+ops replay 和 canvas hash。低延迟 ghost preview、owner 管理 UI 和语义 replay 优化作为后续增强。
