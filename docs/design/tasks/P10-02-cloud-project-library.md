---
title: P10-02 · Cloud project library polish
---

# P10-02 · 云端项目库增强

- **Phase / ID**: P10-02
- **Depends on**: P10-01、YunLeFun `user-storage-api`
- **Files**: `site/app/composables/useYunlefunCloudFiles.ts`、`site/app/components/SiteCloudSyncDialog.vue`、`site/app/pages/index.vue`
- **Effort**: M

## Context

P10-01 打通了共享云空间和笔刷库同步。项目库还需要补齐 beta 日常使用中的基础管理能力：最近文件、重命名、删除确认和导入失败提示。

## Acceptance

- [x] 项目列表请求明确使用 `kind: 'project'`，并继续过滤掉 `kind: 'brush-library'`。
- [x] 云同步弹窗以最近更新时间倒序展示项目，并标注为最近文件。
- [x] 云端项目支持通过 generic `renameStorageFile` 重命名，不新增 Saier 专用 action。
- [x] 删除云端项目需要二次确认。
- [x] 本地工程导入和云端工程导入失败时给用户提示，不只写 console。

## Out of scope

- 后端跨文件夹移动或复制。
- 工程内容差异合并。

### 自托管文件 API

画板项目和笔刷库可以共用一个独立的文件 OAuth 客户端。预发构建设置 `NUXT_PUBLIC_SAIER_FILES_API` 为文件服务的完整 `/v1/storage` 地址，`NUXT_PUBLIC_SAIER_FILES_ISSUER` 为签发器的 `/api/auth` 地址。在签发器登记 `saier-files-web`、资源 `https://files.yunle.fun`、准确的站点 Origin 和该 Origin 下的 `/auth/files/callback`。申请的 scope 为 `openid offline_access files:read files:write`。文件 API 的 Origin 白名单需包含同一画板站点。正式站的回调为 `https://saier.yunle.fun/auth/files/callback`。

文件面板使用 S256 PKCE 登录，离开画板前沿用本地草稿保存。文件权限来自该资源的令牌。使用自托管文件 API 时，浏览器携带服务端指定的请求头直接上传，再以原 reservationId 确认。上传确认应答丢失时，对象由文件服务的预留和回收流程管理。停用文件 API 配置后，画板再次使用原服务入口。协作房间与 AI 的身份迁移独立推进。
