---
title: P13-01 · Room snapshot viewer
---

# P13-01 · 房间快照加入与只读观看

- **Phase / ID**: P13-01
- **Depends on**: P13-00 collaboration protocol、P12-00 platform adapter contract、房间 HTTP API gate
- **Files**: `site/app/composables/useYunlefunCloudRooms.ts`、`site/app/utils/roomsApi.ts`、`site/app/components/SiteCloudRoomDialog.vue`、`site/app/pages/index.vue`
- **Effort**: M

## Context

第一批功能不做多人同时绘制，只做房间创建、分享链接、加入后加载当前 snapshot。这样可以验证房间 HTTP 服务、权限和项目导入路径，而不会马上引入实时绘制冲突。Web / Electron / mobile 的分享和导入导出能力统一走 P12 `SitePlatformAdapter`。

## Acceptance

- [x] 登录用户可以从当前工程创建房间并上传初始 snapshot。Frontend 已接 `createRoomSnapshotUpload -> uploadReservedFile -> finalizeRoomSnapshotUpload`。
- [x] 房间链接加入者可以拉取 snapshot 并以只读模式打开画布。Frontend 已接 `joinRoom` 和 snapshot 导入。
- [x] 未授权用户只能按房间 visibility / invite token 访问。
- [x] 只读加入者不能提交 stroke / layer / document command；页面命令、文件 tab、图层面板事件和画布输入都已做只读 guard，P13-06 真实 e2e 覆盖 read-only stroke / layer 拒绝。
- [x] 房间 UI 能显示房主、在线成员、只读状态和错误提示。
- [x] Real-account gate：已用 `ylf_test_saier_owner` + `ylf_test_saier_viewer` 真实 YunLeFun 双账号验证创建 / 上传 / finalize / join，并在 P13-06 扩展到 stroke、layer、只读 guard 和 snapshot replay。

## Implementation Notes

- 新增 `useYunlefunCloudRooms()` 与 `site/app/utils/roomsApi.ts`，通过 `NUXT_PUBLIC_SAIER_ROOMS_API` HTTP Bearer 接口调用房间动作，不直接让前端跨用户读写数据库或对象存储。
- 新增 `SiteCloudRoomDialog`，提供创建房间、加入链接、显示成员、只读状态、分享链接和 backend-gated 错误。
- `/` 页面新增 `file:cloud-room` 命令，菜单/toolbar 可打开房间 UI；`?room=` 链接会自动打开房间弹窗，已登录时尝试加入。
- 分享走 P12 `SitePlatformAdapter.share()`，失败时回退 clipboard。
- 后续 P13 真实矩阵记录在 [P13-06](./P13-06-verify-collaboration)。

## Out of scope

- 实时 stroke 广播。
- 多人编辑。
- snapshot 增量压缩。
