---
title: P10-02 · Cloud project library polish
---

# P10-02 · 云端项目库增强

- **Phase / ID**: P10-02
- **Depends on**: P10-01、YunLeFun `storage.yunle.fun`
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

### 统一存储 API

画板项目、笔刷库和私有水印素材统一复用 `saier-web` 的存储资源授权（原独立 `saier-storage-web` 已退役）。构建设置 `NUXT_PUBLIC_SAIER_STORAGE_API` 为存储服务的完整 `/v1/storage` 地址（默认 `https://api.yunle.fun/v1/storage`），`NUXT_PUBLIC_SAIER_STORAGE_ISSUER` 为签发器的 `/api/auth` 地址（默认 `https://auth.yunle.fun/api/auth`）。在签发器内置 `saier-web`、资源 `https://storage.yunle.fun`、准确的站点 Origin 和该 Origin 下的 `/auth/storage/callback`，申请的 scope 为 `openid offline_access storage:read storage:write`。正式站回调为 `https://saier.yunle.fun/auth/storage/callback`。

云同步面板使用 S256 PKCE 登录，离开画板前沿用本地草稿保存。浏览器携带服务端签发的预签名上传 URL 直接 PUT 上传，再以原 `reservationId` 确认。上传确认应答丢失时，对象由存储服务的预留和回收流程管理。
