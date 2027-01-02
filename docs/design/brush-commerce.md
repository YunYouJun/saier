---
title: Paid Brush Commerce & Entitlements (RFC)
---

# 站内付费笔刷交易与已购解锁设计（RFC）

> 对应共享任务 `97894d06`（`#saier`「笔刷交易」）第 3 步：**站内付费笔刷定价、下单支付与已购解锁**。
> 当前已落地开源/免费市场（[`brush-ecosystem.md`](./brush-ecosystem.md)）及试画版外链导流（`distribution: 'free' | 'sample'` + `fullPackUrl`）。本文档在写库 DDL 与编码前明确安全边界、支付通道选型、数据模型与待确认业务规则。

## 1. 安全边界：公开目录与付费包隔离

当前 `YunLeFun/api` 的 `services/storage/src/brush-market.ts` 在 `action: 'list'` 中直接执行 `store.getObject(row.object_key)` 并将完整 `package` 内联返回。**该模式不能直接用于付费笔刷**，否则任何匿名请求都可直接拿到完整笔刷包。

付费模式必须拆分两类对象与接口：

| 资源                 | COS 路径                                                  | 可见性                      | 说明                                                              |
| -------------------- | --------------------------------------------------------- | --------------------------- | ----------------------------------------------------------------- |
| 公开元数据与诚实预览 | `file_service.brush_listings.metadata` + 公开缩略图       | 匿名可读                    | 标题、作者公开 ID、分类、标签、定价、能力徽章、标准 S 形预览图    |
| 可选试画版（Sample） | `user-storage/saier-market/<id>.sample.saierbrush`        | 匿名可读                    | 供 Web / 原生端 `?tryBrush=` 免费试画；不含付费完整笔尖/纸纹参数  |
| 完整付费笔刷包       | `user-storage/saier-market-paid/<slug>/v<rev>.saierbrush` | **仅限已购用户 & 作者本人** | 不进入 `list` 响应，仅由校验过 `entitlement` 的下载接口签发或转发 |

- `action: 'list'` 对付费商品**绝不**返回付费 `object_key` 或完整 `package`（仅返回 `pricing`、`owned: boolean`、`previewUrl` 和可选 `samplePackage`）。
- 完整下载走独立 `action: 'download'`：校验 Bearer 令牌 → 确认 `row.owner_uid === uid` 或存在有效 `brush_entitlements(slug, owner_uid, status='active')` → 返回目标版本包（或受限短时签名下载）。
- 保留客户端 `saier.brush-package.v1` 格式与 FNV-1a 内容摘要校验；客户端安装付费包后写入本地受保护目录（说明：离线文件一旦解包仍存在用户侧导出风险，服务端边界确保未购无法获取原包与云端更新）。

## 2. 支付通道方案对比

复用 `YunLeFun/api` 现有能力（`services/finance` 已提供微信支付回调/下单、Apple IAP 校验与 `coin_writer.post_wallet` 点数账本）：

| 方案                                               | 优点                                                                                                                                    | 缺点                                                                           | 适用端             |
| -------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------ | ------------------ |
| **A. 云乐坊点数（Wallet Points）统一结算（推荐）** | 跨 Web / macOS / iOS / Windows 单一套下单与对账逻辑；iOS/macOS 只需维护少量标准化点数充值 SKU（Apple IAP 合规），无需为每款笔刷单独提审 | 首次购买非整数价格时可能有少量余额留存                                         | 全平台             |
| **B. 微信直付（Web）+ Apple IAP 单品**             | 用户无余额概念                                                                                                                          | 每款笔刷定价变更/上架都要维护多端 SKU 映射，Apple IAP 审核成本与手续费管理复杂 | 仅少数官方合集适用 |
| **C. 仅保留外链导流（现状）**                      | 零支付合规与退款/结算成本                                                                                                               | 无法站内一键解锁与自动跨端同步                                                 | 当前阶段           |

**建议路径**：首期采用 **A（云乐坊点数统一结算）**，可选在 Web 端后续补充微信直付自动充值抵扣。所有点数扣减严格走 `coin_writer.post_wallet('consume', ...)`（带唯一 `bizId` 幂等键），禁止直接改余额表。

## 3. 拟议数据模型与接口契约（草案，未执行 DDL）

### 3.1 PostgreSQL 表结构草案（`file_service` / `commerce`）

1. **`brush_products`**（与 `file_service.brush_listings.slug` 1:1 关联）
   - `slug TEXT PRIMARY KEY`
   - `seller_uid TEXT NOT NULL`
   - `sale_mode TEXT NOT NULL CHECK (sale_mode IN ('free', 'paid'))`
   - `price_points BIGINT NOT NULL CHECK (price_points >= 0)`（0 表示免费，付费 > 0）
   - `paid_object_key TEXT`（仅 `paid` 必填）
   - `paid_size_bytes INTEGER`
   - `current_revision INTEGER NOT NULL`
   - `status TEXT NOT NULL CHECK (status IN ('draft', 'pending_review', 'active', 'suspended'))`
   - `updated_at TIMESTAMPTZ NOT NULL DEFAULT now()`

2. **`brush_orders`**（幂等订单）
   - `order_id UUID PRIMARY KEY`
   - `idempotency_key TEXT NOT NULL UNIQUE`（`(buyer_uid, client_key)`）
   - `buyer_uid TEXT NOT NULL`
   - `seller_uid TEXT NOT NULL`
   - `slug TEXT NOT NULL`
   - `revision INTEGER NOT NULL`
   - `price_points BIGINT NOT NULL`（下单时价格快照）
   - `platform_fee_points BIGINT NOT NULL`
   - `seller_net_points BIGINT NOT NULL`
   - `wallet_biz_id TEXT NOT NULL UNIQUE`（对应 `coin_writer.post_wallet`）
   - `status TEXT NOT NULL CHECK (status IN ('pending', 'paid', 'refunded', 'failed'))`
   - `created_at TIMESTAMPTZ NOT NULL DEFAULT now()`

3. **`brush_entitlements`**（已购权益）
   - `buyer_uid TEXT NOT NULL`
   - `slug TEXT NOT NULL`
   - `order_id UUID NOT NULL REFERENCES brush_orders(order_id)`
   - `purchased_revision INTEGER NOT NULL`
   - `status TEXT NOT NULL CHECK (status IN ('active', 'revoked'))`
   - `granted_at TIMESTAMPTZ NOT NULL DEFAULT now()`
   - `PRIMARY KEY (buyer_uid, slug)`
   - 说明：购买后永久保留当时 `purchased_revision` 及后续兼容小版本免费更新（作者下架后已购用户是否仍可下载需在下方确认）。

4. **`brush_creator_ledger`**（第 4 步创作者分成流水预留）
   - `entry_id UUID PRIMARY KEY`
   - `seller_uid TEXT NOT NULL`
   - `order_id UUID NOT NULL REFERENCES brush_orders(order_id)`
   - `kind TEXT NOT NULL CHECK (kind IN ('sale', 'refund_reversal', 'payout'))`
   - `amount_points BIGINT NOT NULL`
   - `settle_after TIMESTAMPTZ NOT NULL`（冻结/退款窗口期后方可结算）

### 3.2 `/v1/storage/brush-market` 新增动作草案

- `action: 'purchase'`（需登录 + `idempotencyKey`）
  - 服务端在事务中：校验商品 `status='active'` 且非本人商品 → 校验客户端展示价 `expectedPricePoints === row.price_points`（防止改价瞬间的误扣）→ 调用 `coin_writer.post_wallet('consume', ...)` 幂等扣点 → 写入 `brush_orders`、`brush_entitlements` 与冻结状态 `brush_creator_ledger`。
  - 已存在有效权益时返回 `409 already_owned`，不重复扣点。
- `action: 'download'`（需登录）
  - 校验作者本人或 `brush_entitlements.status='active'` → 从私有 `paid_object_key` 返回完整笔刷包。
- `action: 'my_purchases'`（需登录）
  - 分页返回当前账号已购 `slug`、`purchasedRevision`、`orderId`、`grantedAt`，支持跨端一键恢复安装。

## 4. Stage 1 已确认落地策略（2027-01-02）

1. **支付通道**：不额外引入第三方分账 SaaS。社区普通作者继续使用免费/试画版 + 外部链接（爱发电/BOOTH/Gumroad/Ko-fi）；官方与签约精选画师采用 **云乐坊云点统一结算**（复用 `coin_writer.post_wallet('consume', ...)`，通过 `main-api` 独立作用域接口 `/v1/service/saier/coins/deductions` 调用），并在扣点不足时返回 `402 insufficient_coins` + `{ requiredCoins, balance, deficitCoins }`，支撑 Web/Windows 端「精准补差充值」体验。
2. **准入与抽成**：首期通过 `SAIER_MARKET_PAID_PUBLISHERS` 白名单开放站内付费投稿；默认平台服务费 `15%`（`SAIER_MARKET_PLATFORM_FEE_BPS=1500`，允许配置 `0..3000`），签约画师按月走正规稿酬/采购协议结算，避开 C2C 二清。
3. **定价区间、退款与下架**：定价范围 `1..100000` 云点；数字商品未下载 7 天内可退、已下载原则上不退；作者更新或主动撤下商品后，**若仍有有效 `brush_entitlements` 引用原 `paid_object_key`，服务端不入队回收该对象**，确保已购用户保留历史版本重下载权。
4. **第二阶段演进触发条件**：当活跃付费画师 > 30 人且月交易量稳定时，国内 Web 端接入微信支付「电商收付通」，海外创作者保留外链或评估 Stripe Connect；App Store 端维持云点解锁 + 跨端已购同步。

## 5. 本地实现清单与待上线项

- `YunLeFun/api`：
  - `postgres/storage/brush-commerce.sql`（幂等增量迁移，**尚未在生产库执行**）
  - `services/main-api/src/account/service-v1.ts`：新增 `/v1/service/saier/coins/deductions`（独立凭证 `SAIER_BRUSH_COMMERCE_SERVICE_TOKEN`）
  - `services/storage/src/brush-market.ts` & `server.ts`：白名单付费发布、公开试画包与私有完整包隔离、`purchase` / `download` / `my_purchases`、下架保留已购对象
- `YunYouJun/saier`：
  - `@saier/core`：扩展 `BrushSaleMode`、`BrushPurchaseResult`、`BrushPurchaseEntitlement` 与过滤逻辑
  - `site/app/utils/brushMarketplace.ts` & `BrushMarketplaceDialog.vue`：对接购买/下载接口、已购筛选与 `deficitCoins` 补差事件

## 6. Step 4 创作者分成结算、订单管理与风控审核（本地实现）

- `YunLeFun/api`：
  - `postgres/storage/brush-commerce-settlement.sql`（幂等增量迁移，**尚未在生产库执行**）：新增 `brush_entitlements.first_downloaded_at`、`brush_listings.review_status / risk_reason`、`brush_creator_ledger`（`sale` / `refund_reversal` / `payout`）。
  - `services/storage/src/brush-market.ts`：
    - 成交写入 7 天冻结期的 `sale` 流水，首次下载（非作者）锁定 `first_downloaded_at`；
    - 新增 `my_orders`（含 7 天未下载 `refundable` 判定）、`creator_dashboard`（汇总毛收入、平台服务费、净收益、7 天冻结、可结算余额与已结算金额）、`refund`（买家 7 天未下载自助退款 / 审核员强退，未配置 `refundCoins` 时失败关闭 `503`）、`set_review_status`（审核员下架/暂停并隐藏商品）、`record_payout`（审核员按可结算余额登记打款）。
- `YunYouJun/saier`：
  - `@saier/core` 与 `site/app/utils/brushMarketplace.ts`：补齐 `listMyOrders`、`getCreatorDashboard`、`requestRefund`、`setReviewStatus` 契约与调用。
  - `BrushMarketplaceDialog.vue`：新增「订单与收益」页签，展示买家订单与 7 天未下载退款入口、创作者收益概览卡片及分成流水。
- **待上线前置**：审批执行生产 `brush-commerce-settlement.sql`，并在 `main-api` / `storage` 接入授权退款打点凭证（`refundCoins`）后上线验收。
