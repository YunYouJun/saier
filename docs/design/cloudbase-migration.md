---
title: CloudBase 退出与迁移计划
---

# CloudBase 退出与迁移计划

## 背景与目标

云乐坊主站（`www.yunle.fun`）与核心后端（`YunLeFun/api`）已逐步迁离腾讯云 CloudBase，统一收敛至：

- **统一认证**：`https://auth.yunle.fun/api/auth`（OAuth 2.1 + PKCE，`@yunlefun/auth`）
- **云存储与配额底座**：`https://storage.yunle.fun`（`YunLeFun/api` 的 `services/storage`，与面向终端用户的云乐盘产品 `drive.yunle.fun` 清晰分层）
- **自建主 API / AI Runtime**：`https://api.yunle.fun`

当前 `saier` 站点（`site/`）正在逐步清理遗留的 CloudBase 调用与仓库内的 `cloudbase/` 目录（旧云函数、实时网关与安全规则）。本计划旨在：

1. 将网页端登录彻底切换为 OAuth 2.1（`@yunlefun/auth`），移除 `@cloudbase/js-sdk` 与 `@yunlefun/sso` 换票链路；
2. 将云端工程、笔刷库以及后续的**自定义水印素材 / 模板**统一收敛到 `storage.yunle.fun`，移除 `user-storage-api` 与 `saier-assets-api`；
3. 将水印分析与共享房间接口切出自建域名 / HTTP Bearer 契约，最终安全删除 `cloudbase/` 与相关清理/E2E 遗留脚本。

## 现状盘点（逐模块与文件映射）

| 耦合域                             | 当前实现与文件                                                                                                                                                                                                                                                                                         | 现网/历史依赖说明                                                                                                                                                                                                                                                                                                |
| ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **身份登录与会话**                 | `site/app/composables/useYunlefunAuth.ts`、`site/app/utils/yunlefunIdentity.ts`、`site/app/pages/auth/callback.vue`、`site/nuxt.config.ts`                                                                                                                                                             | **已完成迁移**：已切换至 `@yunlefun/auth`（OAuth 2.1 + PKCE，`saier-web`），移除 `@cloudbase/js-sdk` 与 `@yunlefun/sso`。                                                                                                                                                                                        |
| **云端工程与个人笔刷库**           | `site/app/composables/useYunlefunCloudFiles.ts`、`site/app/composables/useYunlefunBrushLibrary.ts`、`site/app/composables/useStorageAccount.ts`、`site/app/utils/storageOAuth.ts`、`site/app/utils/storageAccountState.ts`                                                                             | **已完成迁移**：已统一收口至 `storage.yunle.fun`（`saier-storage-web`，`/auth/storage/callback`），彻底移除 `user-storage-api` 云函数与 CloudBase 上传回退。                                                                                                                                                     |
| **水印云端分析与私有素材**         | `site/nuxt.config.ts`、`site/app/features/watermark/private-assets.ts`、`site/app/features/watermark/usePrivateWatermarks.ts`、`site/app/components/watermark/WatermarkLibraryPanel.vue`                                                                                                               | ✅ **已完成（Phase C3）**：`saierWatermarkRuntimeUrl` 默认切换至 `https://api.yunle.fun/ai/v2/apps/saier/watermark`，移除 `saierAssetsApiFunctionName`；私有水印素材改为调用 `useStorageAccount()` 读写 `storage.yunle.fun`（`appId: 'saier', kind: 'asset'`），移除 `getCloudbaseApp()` 与 `saier-assets-api`。 |
| **共享房间 / 你画我猜 / 实时网关** | `site/app/composables/useYunlefunCloudRooms.ts`、`site/app/composables/useYunlefunRoomActivities.ts`、`site/app/utils/roomsApi.ts`                                                                                                                                                                     | ✅ **已完成（Phase C4–C5）**：前端已切至 HTTP Bearer 网关配置 `saierRoomsApi`（`NUXT_PUBLIC_SAIER_ROOMS_API`），仓库内旧 `cloudbase/functions/saier-room-api/`、`cloudbase/run/saier-realtime/` 与 `cloudbase/security-rules/` 已清理移除。                                                                      |
| **配置、脚本与测试资产**           | `e2e/fixtures/yunlefun-browser-session.ts`、`e2e/site-cloud-room-real.pw.ts`、`e2e/site-pictionary-real.pw.ts`、`test/cloudbase-exit-invariants.test.ts`、`test/rooms-api.test.ts`、`test/watermark-storage-assets.test.ts`、`test/yunlefun-cloud-errors.test.ts`、`test/brush-cloud-contract.test.ts` | ✅ **已完成（Phase C5）**：已移除 `@cloudbase/js-sdk`、`@yunlefun/assets`、`cloudbaserc.json`、`config/mcporter.json`、`scripts/cleanup-yunlefun-test-data.mjs` 及强绑定 `cloudbase/` 的旧单元测试；E2E 夹具已切至 OAuth 2.1 浏览器登录，并新增全仓防回流不变量断言。                                            |

## 目标架构（退出后）

- **认证**：统一使用 `@yunlefun/auth`（OAuth 2.1 + PKCE，`https://auth.yunle.fun/api/auth`，客户端 `saier-web`），废弃 `@cloudbase/js-sdk` 与 `sso-ticket` 换票；主账号、云端存储与水印分析共享标准化 OAuth 令牌刷新机制。
- **存储与自定义水印素材**：统一走 `YunLeFun/api/services/storage`（`https://storage.yunle.fun`），由同一个存储底座承接云工程（`project`）、笔刷库（`brush-library`）及后续的**自定义水印素材 / 模板预设**（`watermark-asset` / `watermark-preset`），彻底移除 `user-storage-api` 与 `saier-assets-api`。

### 为什么存储底座使用独立域名 `https://storage.yunle.fun`，且与 `drive.yunle.fun` / `api.yunle.fun` 分层？

1. **`drive.yunle.fun` vs `storage.yunle.fun`**：`drive.yunle.fun`（云乐盘）是面向用户的个人文件与素材中心产品；`storage.yunle.fun`（`YunLeFun/api/services/storage`）是跨应用存储基础设施，统一管理账号存储配额、私有对象预留与上传清理（Drive 本身也是底座的调用方之一）。统一收口为 `storage` 后消除原有 `files` / `storage` 双重命名。
2. **`storage.yunle.fun` vs `api.yunle.fun`（Token 最小权限隔离）**：`saier-web` 拿到的 `https://api.yunle.fun` Token 仅带基础身份 scopes，而 `https://storage.yunle.fun` 是独立的 OAuth Resource（5 分钟短期令牌，仅授权 `storage:read` / `storage:write`），存储令牌不能越权操作账户钱包、支付或安全设置。
3. **数据库与私有桶最小权限**：`services/storage` 单独连接 PostgreSQL 隔离角色（`file_service_api`，启用行级权限 RLS）并持有受限于 `user-storage/` 前缀的私有 COS 临时凭据，不与主 API 混用写权限，也便于按存储流量独立扩缩容。

- **水印分析接口**：`saierWatermarkRuntimeUrl` 切换至自建域名（如 `https://api.yunle.fun/ai/v2/apps/saier/watermark`），请求头直接携带 `@yunlefun/auth` 签发的 Bearer Token。
- **共享房间与实时网关（双方案）**：
  - **方案 A（推荐渐进解耦）**：先在 `site/` 将房间与你画我猜前端传输层重构为标准 HTTP Bearer API + 特性开关（`NUXT_PUBLIC_SAIER_ROOMS_API`），使前端不再依赖 `callFunction`；后端按实际活跃需求决定是否将 `room-core` / `activity-core` 与 `saier-realtime` 迁入 `YunLeFun/api` 自建容器。
  - **方案 B（轻量下线）**：鉴于 `saier-room-api` 与 `saier-assets-api` 在 30 天监控窗口调用量均为 `0`，若短期内不维护实时联机房间，可在前端隐藏/关闭在线房间入口后，直接下线并删除旧 CloudBase 云函数，待后续用新协议重建。

## 分阶段执行计划（Phase C1–C5）

### Phase C1 · 认证迁移（`@yunlefun/auth` 替换 `@cloudbase/js-sdk` + `@yunlefun/sso`）

> 状态：✅ 已完成（网页端登录已切换为 `@yunlefun/auth` OAuth 2.1，新增 `site/app/pages/auth/callback.vue`，移除 `@yunlefun/sso` 与登录链路中的 `@cloudbase/js-sdk`）

- **目标**：网页端登录不再加载 `@cloudbase/js-sdk`，也不再调用 `sso-ticket`。
- **涉及文件**：
  - `site/package.json`：引入 `@yunlefun/auth`（移除 `@cloudbase/js-sdk` 与 `@yunlefun/sso` 的直接登录依赖）。
  - `site/app/composables/useYunlefunAuth.ts`、`site/app/pages/auth/`、`site/nuxt.config.ts`：对齐 `auth.yunle.fun` 的 `saier-web` OAuth 2.1 回调与静默/交互式登录；`getRuntimeAccessToken` 直接返回 OAuth access token。
  - `site/app/utils/yunlefunIdentity.ts`：保留跨账号切换协调逻辑，移除 CloudBase `currentUser` / `getLoginState` 适配字段。
- **验收标准**：
  - 在 `saier.yunle.fun`（及本地 `pnpm dev`）完成登录、刷新保持登录态、切号与登出。
  - `useYunlefunAuth.ts` 不再出现 `@cloudbase/js-sdk` 动态导入或 `getCloudbaseApp`。

### Phase C2 · 云工程与笔刷库切至 `storage.yunle.fun`，移除 `user-storage-api` 回退

> 状态：✅ 已完成（已将 `files` 命名统一收口为 `storage`，`useYunlefunCloudFiles.ts` / `useYunlefunBrushLibrary.ts` / `storageUpload.ts` 已全面切换至 `https://storage.yunle.fun/v1/storage` 与 `saier-storage-web`，并移除 `user-storage-api` 与 CloudBase 上传回退）

- **目标**：`useYunlefunCloudFiles.ts` 与 `useYunlefunBrushLibrary.ts` 仅走 `useStorageAccount` / `https://storage.yunle.fun/v1/storage` HTTP API，不再回退调用 CloudBase 云函数或 `uploadFile` / `getTempFileURL`。
- **涉及文件**：
  - `site/nuxt.config.ts`：默认配置 `saierStorageApi`（`https://storage.yunle.fun/v1/storage`）与 `saierStorageIssuer`，移除依赖 `user-storage-api` 的假设。
  - `site/app/composables/useStorageAccount.ts`、`site/app/utils/storageOAuth.ts`、`site/app/utils/storageAccountState.ts`、`site/app/pages/auth/storage/callback.vue`：统一使用 `saier-storage-web` 与 `storage:read` / `storage:write`。
  - `site/app/composables/useYunlefunCloudFiles.ts`、`useYunlefunBrushLibrary.ts`、`site/app/utils/storageUpload.ts`：删除 `getCloudbaseApp()` 分支、`USER_STORAGE_API_FUNCTION_NAME` 常量及 CloudBase 上传/下载适配代码。
- **验收标准**：
  - 上传、列举、下载、重命名、删除云端 `.saier.project.json` 工程与个人笔刷库 `brush-library.saier.brushes.json` 全链路走 HTTP Bearer API 通过。

### Phase C3 · 水印接口切域名 + 自定义水印素材迁至 `storage.yunle.fun`（✅ 已完成）

- **目标**：水印分析不再默认请求 `*.sh.run.tcloudbase.com`，私有水印素材与后续自定义水印预设统一走 `storage.yunle.fun`，移除 `saier-assets-api`。
- **涉及文件**：
  - `site/nuxt.config.ts`：已将 `saierWatermarkRuntimeUrl` 默认值更新为 `https://api.yunle.fun/ai/v2/apps/saier/watermark`，并移除 `saierAssetsApiFunctionName`。
  - `site/app/features/watermark/private-assets.ts`、`site/app/features/watermark/usePrivateWatermarks.ts`：已迁移至 `POST /v1/storage`（`appId: 'saier', kind: 'asset'`），支持分页列表、MIME/扩展名规范化上传、`finalizeStorageUpload` 重试、带大小校验的下载及删除。
  - `site/app/components/watermark/WatermarkLibraryPanel.vue`：已改为调用 `useStorageAccount()`，彻底移除 `useYunlefunAuth()` 与 `auth.getCloudbaseApp()`。
- **验收标准**：
  - `/watermark-lab` 与工作台水印面板在无 CloudBase SDK 环境下可正常通过自建网关分析布局，并通过 `storage.yunle.fun` 管理自定义水印素材。

### Phase C4 · 共享房间 / 实时协作解耦与迁移决策落地（✅ 已完成）

- **目标**：移除前端对 `saier-room-api` CloudBase `callFunction` 的直接依赖。
- **涉及文件**：
  - `site/app/utils/roomsApi.ts`：新增标准 HTTP Fetch + Bearer Token 房间网关辅助模块（`normalizeRoomsApiEndpoint`、`callRoomsApi`、`resolveRoomRemoteFileUrl`）。
  - `site/app/composables/useYunlefunCloudRooms.ts`、`site/app/composables/useYunlefunRoomActivities.ts`、`site/app/utils/yunlefunCloudErrors.ts`、`site/app/composables/useSiteI18n.ts`：移除 `getCloudbaseApp()`、`callFunction` 与 `uploadFile` 回退，改用 `saierRoomsApi` HTTP Bearer API 与 `uploadReservedFile`。
  - `site/app/composables/useYunlefunAuth.ts`、`site/nuxt.config.ts`：彻底移除 `@deprecated` CloudBase 类型声明、`getCloudbaseApp` 存根、`saierCloudRoomApiFunctionName` 与 `yunlefunCloudbaseEnv`，新增 `saierRoomsApi`（`NUXT_PUBLIC_SAIER_ROOMS_API`）。
- **验收标准**：
  - `site/` 全目录零 `callFunction`、`getCloudbaseApp`、`YunlefunCloudbase*` 与 `yunlefunCloudbaseEnv` 引用。

### Phase C5 · 彻底删除 `cloudbase/`、依赖与旧脚本，添加防回流断言（✅ 已完成）

- **目标**：从依赖树、构建配置、仓库目录与测试中清除全部 CloudBase 残留。
- **涉及文件与清理动作**：
  - 已删除 `cloudbase/` 目录（`functions/saier-assets-api`、`functions/saier-room-api`、`run/saier-realtime`、`security-rules/`）及根目录 `cloudbaserc.json`。
  - 已从 `site/package.json`、`site/nuxt.config.ts` 的 `vite.optimizeDeps.include` 与 `pnpm-lock.yaml` 中移除 `@cloudbase/js-sdk` 与 `@yunlefun/assets`。
  - 已移除 `config/mcporter.json`、`scripts/cleanup-yunlefun-test-data.mjs` 以及根 `package.json` 中的 `check:cloudbase` / `cleanup:yunlefun-test-data` 脚本。
  - 已将 `e2e/fixtures/yunlefun-browser-session.ts`、`e2e/site-cloud-room-real.pw.ts`、`e2e/site-pictionary-real.pw.ts` 迁移至 OAuth 2.1 登录流程；已移除强绑定 `cloudbase/` CJS 源码与规则的旧单元测试，并保留更新后的 `test/brush-cloud-contract.test.ts` 与 `test/yunlefun-cloud-errors.test.ts`。
  - 已新增 `test/cloudbase-exit-invariants.test.ts` 作为仓库防回流不变量断言，并同步更新 `docs/design/test-accounts.md` 与 `docs/design/cloud-rooms.md`。
- **验收标准**：
  - `pnpm --filter saier-app typecheck`、`pnpm typecheck`、`pnpm lint`、`pnpm --filter saier-app build` 与 `pnpm vitest run --project node` 全绿，且 `site/` 无 CloudBase 业务引用。

## 清理清单与上线前置核对

在执行最终清理与线上切流前，需逐项核对以下前置条件：

1. **OAuth 客户端注册确认**：确认 `YunLeFun/api`（`services/auth`）与 `https://auth.yunle.fun` 已注册 `saier-web` 与 `saier-storage-web` 的生产/本地回调地址与所需 scopes（含存储、水印资源权限）。
2. **生产环境变量就绪**：EdgeOne / Cloudflare Pages 构建环境变量已配置 `NUXT_PUBLIC_SAIER_STORAGE_API` 与自建水印接口域名，不再依赖旧 `*.tcloudbase.com` 默认值。
3. **历史数据核对**：确认 `saier` 相关的历史用户云工程与笔刷数据是否已完成向独立 COS + PG（`storage.yunle.fun`）的对象复制与元数据校验；`saier-assets-api` 与 `saier-room-api` 若确认无线上存量活跃数据再执行函数下线。
4. **文档同步**：C5 完成后更新 [YunLeFun Test Accounts](./test-accounts) 与 [Cloud Rooms](./cloud-rooms) 中的 CloudBase 历史描述。
