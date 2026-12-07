---
title: YunLeFun Test Accounts
---

# YunLeFun 测试账号机制

> **迁移状态（Phase C5）**：云乐坊已退出腾讯云 CloudBase，账号与会话由 `https://auth.yunle.fun`（OAuth 2.1）签发，个人存储与配额由 `https://storage.yunle.fun`（PostgreSQL + COS）托管。下文保留的历史 CloudBase 环境 ID（`yunlefun-8g7ybcxc7345c490`）与 `mcporter` / `pnpm cleanup:yunlefun-test-data` 清理脚本均已在仓库 Phase C5 下线移除，E2E 夹具 `e2e/fixtures/yunlefun-browser-session.ts` 已切换为 OAuth 2.1 登录流程。

这份规范定义 `www.yunle.fun` 生产环境里的正式测试账号。它服务于 Saier 云同步、云端房间、权限和 quota smoke，不用于普通手工体验账号。

## 固定前缀

所有新建正式测试账号的用户名必须使用：

```text
ylf_test_
```

Saier 约定 4 个固定槽位：

| Slot   | Username                | UID                   | Member | 用途                                      |
| ------ | ----------------------- | --------------------- | ------ | ----------------------------------------- |
| owner  | `ylf_test_saier_owner`  | `2074792729263353858` | no     | 创建房间、上传 snapshot、普通 quota smoke |
| editor | `ylf_test_saier_editor` | `2074792750494920705` | no     | editor 权限、多人编辑提交                 |
| viewer | `ylf_test_saier_viewer` | `2074792769235202049` | no     | 只读加入、权限拒绝                        |
| member | `ylf_test_saier_member` | `2074792789766057985` | yes    | 会员 quota、150 MiB 级文件 smoke          |

历史账号 `ylfmembertest` 只作为 legacy 会员 smoke 账号保留。新测试必须迁到 `ylf_test_` 前缀。

## Marker

账号创建后必须同时写入账号资料或后台 registry marker。marker 的最小结构如下：

```json
{
  "schema": "yunlefun.test-account.v1",
  "isTestAccount": true,
  "namespace": "saier",
  "usernamePrefix": "ylf_test_",
  "slot": "owner",
  "owner": "saier",
  "resetPolicy": "delete-owned-test-data",
  "purpose": ["saier-cloud-room-owner", "saier-cloud-storage-normal"]
}
```

生产环境使用 `yunlefun_test_accounts` 作为管理态 registry，集合权限必须是 client-deny。真实账号资料表也可以冗余写入 `isTestAccount: true` 与同名 `testAccount` marker，便于 `account-api` / `user-storage-api` / 后台页面过滤。

## Production Status（历史记录，已迁离 CloudBase）

2026-07-08 曾于历史 CloudBase 环境 `yunlefun-8g7ybcxc7345c490` 初始化：

- 曾创建 `yunlefun_test_accounts`、`ylf_test_saier_owner` / `ylf_test_saier_editor` / `ylf_test_saier_viewer` / `ylf_test_saier_member` 等测试账号及 registry 文档；现网认证与账号资料已统一迁至 `auth.yunle.fun` 与自建主后端 `YunLeFun/api`。
- 历史成员态 `ylf_test_saier_member` 与 `ylfmembertest` 的存储配额现由 `storage.yunle.fun`（`services/storage`）管理。
- 未在文档或仓库中记录任何密码。当前本机密码存放在 macOS Keychain service `saier-yunlefun-e2e`。

## 凭据

密码不得写入仓库、文档、数据库或聊天记录。E2E 只从本地或 CI secret 读取：

```text
SAIER_E2E_YUNLEFUN_OWNER_USERNAME
SAIER_E2E_YUNLEFUN_OWNER_PASSWORD
SAIER_E2E_YUNLEFUN_EDITOR_USERNAME
SAIER_E2E_YUNLEFUN_EDITOR_PASSWORD
SAIER_E2E_YUNLEFUN_VIEWER_USERNAME
SAIER_E2E_YUNLEFUN_VIEWER_PASSWORD
SAIER_E2E_YUNLEFUN_MEMBER_USERNAME
SAIER_E2E_YUNLEFUN_MEMBER_PASSWORD
```

本地可放在 `.env.e2e.local` 或 shell secret manager；该文件已被 `.gitignore` 覆盖，不得提交。CI 使用仓库 secret 或环境级 secret。

本机已把当前密码写入 macOS Keychain，可按需导出到 shell：

```bash
export SAIER_E2E_YUNLEFUN_OWNER_USERNAME=ylf_test_saier_owner
export SAIER_E2E_YUNLEFUN_OWNER_PASSWORD="$(security find-generic-password -s saier-yunlefun-e2e -a ylf_test_saier_owner -w)"
export SAIER_E2E_YUNLEFUN_EDITOR_USERNAME=ylf_test_saier_editor
export SAIER_E2E_YUNLEFUN_EDITOR_PASSWORD="$(security find-generic-password -s saier-yunlefun-e2e -a ylf_test_saier_editor -w)"
export SAIER_E2E_YUNLEFUN_VIEWER_USERNAME=ylf_test_saier_viewer
export SAIER_E2E_YUNLEFUN_VIEWER_PASSWORD="$(security find-generic-password -s saier-yunlefun-e2e -a ylf_test_saier_viewer -w)"
export SAIER_E2E_YUNLEFUN_MEMBER_USERNAME=ylf_test_saier_member
export SAIER_E2E_YUNLEFUN_MEMBER_PASSWORD="$(security find-generic-password -s saier-yunlefun-e2e -a ylf_test_saier_member -w)"
```

`.env.e2e.example` 只记录变量名和用户名，密码字段必须留空。

## 创建与重置流程（当前架构）

1. 在 `auth.yunle.fun` / `YunLeFun/api` 统一身份中心创建或维护带 `ylf_test_` 前缀的测试账号，密码仅写入本地 Keychain 或 CI Secret。
2. E2E 登录通过 `e2e/fixtures/yunlefun-browser-session.ts` 走标准 `auth.yunle.fun` OAuth 2.1 页面交互流程。
3. 云存储数据与配额通过 `storage.yunle.fun` 管理态接口或对应应用 API 按测试账号 UID 隔离清理；原依赖 CloudBase `mcporter` 的 `scripts/cleanup-yunlefun-test-data.mjs` 与 `pnpm cleanup:yunlefun-test-data` 脚本已在 Phase C5 移除。

## 验收使用

P13-06 双客户端协作验收必须使用 `owner` + `viewer` 或 `owner` + `editor` 两套真实 YunLeFun auth session。P10 云同步 quota smoke 使用 `owner` 覆盖普通 quota，使用 `member` 覆盖会员 quota。

Saier 仓库里的 `e2e/fixtures/yunlefun-test-accounts.ts` 是可执行的 fixture source of truth；文档、后台 registry 和 Playwright 环境变量必须与它保持一致。

云房间真实 smoke 用例在 `e2e/site-cloud-room-real.pw.ts`。默认跳过，必须显式设置 `SAIER_E2E_YUNLEFUN_REAL=1` 并注入 owner/viewer 凭据。2026-07-08 已跑通生产环境 owner 创建房间、viewer 通过 invite link 只读加入、committed stroke 同步、layer command 同步、只读 stroke / layer guard、第三会话 snapshot+ops replay 和 canvas hash 一致；运行后应按本页重置流程清理 `Saier smoke ...` 房间数据和 `room-storage/saier/` 对象。
