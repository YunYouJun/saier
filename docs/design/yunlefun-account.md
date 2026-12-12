---
title: 云乐坊统一账号与客户端登录
---

# 云乐坊统一账号与客户端登录

> **macOS 原生版接入中**。认证服务已在源码中登记客户端。云绘已接入 Swift SDK，提供设置入口、会话恢复与本机退出。正式开放前还需部署认证服务和网站，用带关联域名的签名包完成真机验收。云文件、会员权益和其他桌面端另行推进。

画师用同一个云乐坊账号登录各端。登录时可以复用系统浏览器里的云乐坊会话，每个应用单独拿到自己的授权。画师可以一直以游客身份绘画、保存本地工程、导出和使用离线操作助手。

## 已有能力与缺口 {#baseline}

2026-12-12 只读核对了[认证元数据](https://auth.yunle.fun/api/auth/.well-known/openid-configuration)和[公开客户端目录](https://auth.yunle.fun/v1/auth/clients)。目录已有 `augma-todo-macos`、`life-ios`、`life-android` 等原生客户端。云绘在这份目录中仅见 `saier-web`。目录是登记信息，实际授权还需在对应环境验证。

| 范围           | 现状                                                                                           | 建议                                                         |
| -------------- | ---------------------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| 云乐坊认证中心 | 支持公共客户端、授权码、PKCE S256、刷新和回调 `iss`                                            | 复用统一登录、注册、账号选择、找回与安全设置页面             |
| 云绘 Web       | `useYunlefunAuth` 已用 `@yunlefun/auth`，`storageOAuth.ts` 单独管理文件授权                    | 保留现有回调和用户数据。核实目标环境的存储登记及资源服务准入 |
| macOS 原生版   | macOS 15 起，包名 `fun.yunle.saier.native`，SwiftPM 锁定 `ylf 0.5.0`，原生包可单独嵌入描述文件 | 验收系统认证窗口、回调、钥匙串、恢复、切换和退出             |
| SDL3 桌面版    | 覆盖 Windows、Linux 与另一套 macOS 壳。云乐坊公共仓库的 `packages/rs` 是 CLI                   | 先确认登录需求，届时补 Rust 认证包，独立登记各端             |
| 云端 AI        | Web 水印分析已有专用入口。macOS 操作助手原型由用户自配 DeepSeek Key                            | 会员托管服务单独评测、授权和计费，保留原型与托管服务的边界   |

## SDK 应该统一什么 {#sdk}

在 [YunLeFun/ylf](https://github.com/YunLeFun/ylf) 维护一套行为契约、各语言的实现和同一批合规测试。云绘只负责把账号状态接到自己的界面和业务。这样其他云乐坊应用接入时，换客户端登记和业务策略即可复用。

| 层级         | 复用或新增                                                                                                     | 责任                                                                                      |
| ------------ | -------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| 跨端协议     | 扩展 [auth-conformance](https://github.com/YunLeFun/ylf/tree/v0.5.0/packages/auth-conformance)                 | 现有 PKCE、回调、URL 和 UserInfo 用例。新增刷新并发、撤销、切号、跨资源隔离和统一错误语义 |
| Web 与服务端 | [@yunlefun/auth](https://github.com/YunLeFun/ylf/tree/v0.5.0/packages/auth)                                    | 浏览器会话和服务端验签分入口。服务端代码和凭据不进浏览器包                                |
| macOS 与 iOS | [YunleAuth、YunleAuthBrowser、YunleAccountUI](https://github.com/YunLeFun/ylf/tree/v0.5.0/packages/apple-auth) | 由 SwiftPM 引入。复用登录状态机、系统认证窗口、钥匙串和可选的账号界面                     |
| Android      | [fun.yunle:auth](https://github.com/YunLeFun/ylf/tree/v0.5.0/packages/android-auth)                            | 复用系统浏览器、已验证的 App Links 和 Keystore。云绘有 Android 客户端时再登记             |
| Rust 桌面    | 建议在 `ylf` 增加 `yunle-auth`，独立于 CLI                                                                     | 用成熟 OAuth 库和平台凭据存储实现相同契约，浏览器、回调接收、存储、时钟与传输均可注入     |
| 云绘宿主     | 已接入应用级 `SaierAccountStore`，后续增加按资源划分的业务客户端                                               | 所有窗口共享同一登录状态。绘画内核、工程文件、插件、MCP 和 FFI 快照不接触令牌             |

### 给业务代码的最小接口

以下描述语义，具体命名沿用各语言的 SDK。先在云绘宿主组合现有 API，共性缺口再回补 `ylf`。

| 操作                                        | 契约                                                                                   |
| ------------------------------------------- | -------------------------------------------------------------------------------------- |
| `initialize` / `snapshots`                  | 异步恢复并订阅游客、已登录、需重新认证等状态。界面只接收显示资料、状态和不透明会话标识 |
| `signIn` / `switchAccount` / `cancelSignIn` | 每次生成独立事务。取消只影响对应尝试，旧回调不能覆盖新会话                             |
| `connectStorage` / `disconnectStorage`      | 独立申请或移除文件授权，保留平台登录。存储账号必须与当前平台账号一致                   |
| `refreshEntitlements`                       | 查询带有效期和更新时间的权益快照。未知、无权益、已到期、额度用尽分别呈现               |
| `signOut`                                   | 清除本机各资源授权，报告本地清理和远端撤销各自的结果                                   |

各业务客户端在内部获取对应资源的短期令牌，只向预设服务发送请求，不向界面提供可附带令牌访问任意 URL 的接口。SDK 不依赖绘画、会员定价或模型供应商。各平台独立发版并锁定依赖，升级前用同版测试向量和前一版本的会话数据做兼容测试。

**新应用复用流程**。在 `ylf` 维护按平台划分的最小示例和接入清单。产品方提交应用标识、环境、平台、回调归属证明、资源与最小权限。认证中心审查登记，资源服务单独准入。客户端只配置这些公开参数、系统浏览器和凭据存储。CI 比对登记与构建配置，再跑共享用例和签名包登录测试。禁止客户端自行注册生产回调。

## 客户端登记与资源隔离 {#registration}

生产 OAuth issuer 为 `https://auth.yunle.fun/api/auth`。验证回调时使用该精确值，不能用公开目录返回的站点根地址替代。平台资源为 `https://api.yunle.fun`，文件资源为 `https://storage.yunle.fun`。客户端 ID 标识应用，资源标识令牌可访问的服务。

| 客户端 ID             | 用途                                     | 回调                                                  | 范围                                                                 |
| --------------------- | ---------------------------------------- | ----------------------------------------------------- | -------------------------------------------------------------------- |
| `saier-web`           | 现有平台登录                             | `https://saier.yunle.fun/auth/callback`               | `openid profile email offline_access`                                |
| `saier-storage-web`   | 已有文件接入代码和登记模板，需按环境核对 | `https://saier.yunle.fun/auth/storage/callback`       | `openid offline_access storage:read storage:write`                   |
| `saier-macos`         | 已在 Auth 源码登记，待部署               | `https://saier.yunle.fun/auth/macos/callback`         | `openid profile offline_access`                                      |
| `saier-storage-macos` | 拟新增原生文件授权                       | `https://saier.yunle.fun/auth/macos/storage/callback` | `openid offline_access storage:read`，启用上传再申请 `storage:write` |

- 在云乐坊 API 的 `services/auth/src/registry.ts` 或环境登记中选择一个来源。原生应用设置 `applicationType=native`、公共客户端、无客户端密钥，每个 ID 一个精确回调。核对 `client-catalog.ts` 中的平台与存储客户端均归属 `appId=saier`，同步账号生命周期准入和各资源服务的客户端白名单。
- 当前注册表要求文件客户端只绑定存储资源。授权、换票和刷新都携带相同的 `resource`。跨资源只关联经验证的同一账号，禁止拿平台令牌访问文件服务或拿文件令牌调用 AI。参见 [RFC 8707](https://www.rfc-editor.org/rfc/rfc8707.html)。
- 本地、预发、生产隔离 issuer、客户端登记、回调、凭据命名空间和数据。Web 沿用[本地 SSO](../guide/local-sso-development)。原生调试包另配测试域名与签名，不能把本地回调加到生产客户端。

### 各端如何接收回调

- **macOS 原生版**用 `ASWebAuthenticationSession` 的 [HTTPS 回调](https://developer.apple.com/documentation/authenticationservices/aswebauthenticationsession/callback/https%28host%3Apath%3A%29)。为原生包单独配置 [Associated Domains](https://developer.apple.com/documentation/xcode/supporting-associated-domains) 的 `webcredentials:saier.yunle.fun`、匹配的签名描述文件和站点 `/.well-known/apple-app-site-association`。用实际签名的应用标识核对 AASA，避免给 `fun.yunle.saier` 兼容壳附加同一权限。回调页不加载统计或第三方资源，禁缓存、禁外发 Referer，边缘日志移除查询串。
- **Windows、Linux 及兼容壳**按平台分配 ID。能验证应用归属时优先使用受系统保护的 HTTPS 回调。其他桌面环境建议系统浏览器加临时回环端口。当前签发器精确匹配完整回调，尚不能直接使用动态端口。先在授权与换票两端落实 [RFC 8252 §7.3](https://www.rfc-editor.org/rfc/rfc8252.html#section-7.3)，仅对登记的回环 IP 允许端口变化，换票时精确匹配本次 URI。只监听回环地址，完成、取消或超时即关闭。
- **兼容方案**可为无法关联域名的平台另行登记反向域名私有 scheme，要求明确同意和 PKCE。任何回调失败都不自动换协议。现有 `/desktop-auth` 是独立设备授权和 DPoP 通道，不能互换令牌。仅在无合适浏览器或输入受限时另评估[设备授权](https://www.rfc-editor.org/rfc/rfc8628.html)和 [DPoP](https://www.rfc-editor.org/rfc/rfc9449.html)。

## 登录与会话生命周期 {#session}

1. **启动**。先显示本地工作区。macOS 在应用级创建 `YunleAuthClient(config: config, loadOnInit: false)`，异步 `initialize()`。窗口观察同一个 `SaierAccountStore`，由它在各操作完成时读取 SDK 快照。钥匙串锁定或断网时提示稍后重试，保留本地工程，不自动弹登录窗。
2. **登录**。用户从「设置 → 账号与同步」发起，用 `beginSignIn`、`YunleWebAuthSession.authenticate` 和 `completeCallback` 完成授权码流程。由系统认证页处理凭据与验证方式，禁止内嵌 WebView 采集密码或验证码。默认允许浏览器复用已有会话，切换账号显式要求重新选择。参见 [RFC 8252](https://www.rfc-editor.org/rfc/rfc8252.html)。
3. **校验**。每次生成独立随机 `state`、PKCE verifier 和 `nonce`，使用 S256。绑定事务、回调、issuer、客户端和资源。成功与失败回调都检查 [`iss`](https://www.rfc-editor.org/rfc/rfc9207.html)、`state` 和地址，拒绝重复参数、混合 code/error、过期或已消费的事务。换票后从可信 UserInfo 获取 `sub`。如消费 ID Token，按 [OIDC Core](https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation) 验签并核对签发者、受众、有效期、nonce 和 UserInfo 主体。
4. **恢复与刷新**。原生访问令牌驻内存，轮换刷新令牌和未完成的 PKCE 事务放入应用私有安全存储。Apple SDK 当前要求返回刷新令牌，持久登录需要 `offline_access`。macOS 显式开启 Data Protection Keychain，Windows 使用系统凭据库，Linux 使用 Secret Service。存储不可用时不得降级明文。
5. **并发**。每个环境、客户端和资源只有一个刷新写入者，多个窗口复用同一刷新任务。多进程共享凭据前须有互斥和版本校验。新令牌安全写入后才能继续轮换。刷新结果不明时禁止循环重放旧令牌。明确失效时重新授权。按 [RFC 9700 §4.14](https://www.rfc-editor.org/rfc/rfc9700.html#section-4.14) 验证服务端轮换和重放处置。
6. **切换账号**。以 `(issuer, sub)` 标识身份，用独立会话版本隔离请求和缓存。切换期间暂停云任务，取消后恢复原账号。成功后使旧请求失效，清除旧的存储会话、缩略图缓存、权益和同步队列。保留未上传的本地修改并标明归属，禁止把 A 的草稿自动传给 B。
7. **退出**。立即停止云任务，清理本机平台与存储凭据和待处理回调。钥匙串清理失败要提示并阻止旧会话自动恢复。当前公开元数据未声明撤销端点，Apple SDK 也需显式配置该端点。先准确提供「退出本机」，待 [RFC 7009](https://www.rfc-editor.org/rfc/rfc7009.html) 撤销能力联调通过后再报告远端结果。浏览器 SSO 与其他设备的会话由账号中心单独管理。
8. **账号安全与注销**。换绑、密码和通行密钥交由账号中心处理。注销明确说明对全部云乐坊应用的影响、云数据处理与可撤回状态。本地作品由用户自行管理。若接入原生 `YunleAccountClient` 注销流程，另行登记删除权限，核对当前 UID，写操作要求新鲜登录、短期授权且不申请 `offline_access`。

同团队 Apple 应用可选用 `YunleSharedAccountHint` 提示「继续使用此账号」。默认关闭，启用时仅共享经用户允许的最少提示资料，避免邮箱或手机号作为昵称回退。提示不能建立会话或授予会员权益，应用间不共享刷新令牌。

### macOS 首次接入示例

下面的配置以 [ylf v0.5.0](https://github.com/YunLeFun/ylf/blob/v0.5.0/Package.swift) 为基线，依赖前述生产登记和签名。工作区窗口共用一个平台客户端。将来接入存储时，以独立配置和不同的 `storageNamespace` 创建文件客户端，使用 `subjectValidator` 先核对文件服务返回的账号，再保存授权。

```swift
import Foundation
import YunleAuth

let config = YunleAuthConfig(
    clientID: "saier-macos",
    redirect: .https(URL(string: "https://saier.yunle.fun/auth/macos/callback")!),
    resource: "https://api.yunle.fun",
    scopes: ["openid", "profile", "offline_access"],
    storageNamespace: "saier.production.macos.platform",
    useDataProtectionKeychain: true
)
let client = YunleAuthClient(config: config, loadOnInit: false)
```

## 云功能与会员权益 {#entitlements}

| 用户动作        | 客户端行为                                                                                                                    | 服务端裁决                                                                 |
| --------------- | ----------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| 本地绘画与 `⌘K` | 游客即可使用，不弹登录                                                                                                        | 无网络依赖                                                                 |
| 首次打开云文件  | 按需发起文件授权，先读配额并核对 `userId` 与平台 UID。不同则丢弃新授权并提示重新选择                                          | 检查存储受众、客户端、读写范围、账号状态、对象归属、额度和文件大小         |
| 查看会员状态    | 先验证现有 `GET /v1/account/membership` 对新客户端的准入和响应。显示状态与更新时间                                            | 使用云乐坊有效权益判定，包含订阅延展。账号失效、会员到期和查询故障分开处理 |
| 请求会员助手    | 按[助手路线图](./studio-pro-roadmap#member-operation-assistant)验证收益。主动点击才发送，显示本地目录中的结果，执行需再次确认 | 校验账号、会员、功能准入和预算，托管供应商密钥。会员失效只关闭相关权益     |

**服务端约束**

- 资源服务复用 `@yunlefun/auth/server` 或等价校验，固定可信 issuer 与 JWKS，校验签名、令牌类型、有效期、`sub`、目标 `aud`、`azp` 与 `client_id` 一致性、非空客户端白名单和操作范围。按服务核对账号停用、封禁及注销状态。忽略客户端自报的 UID、会员标志或剩余额度。
- 助手若立项，建议在 AI Runtime 新增独立操作，使用平台资源的访问令牌并按客户端授予调用权限。若需要专用 OAuth scope，须先扩展资源和客户端登记后增量授权。设备通道的 `membership:read` 不能直接用于平台 OAuth。文件配额、会员摘要、Web 水印扣点均不作为助手授权凭据。
- 试点按账号分配会员内含额度，另设请求频率和全站预算上限。服务端以账号、操作和请求 ID 做幂等去重，校验请求内容一致，原子预留后结算或释放。上游结果未明时先对账。禁止静默扣 AI 点或改用个人 Key。
- 401 只在凭据失效时尝试刷新一次，重试仅限可安全重放的操作。403 按具体原因提示权限或权益问题，429 遵循服务端等待时间，网络或校验服务故障保留本地功能并暂停受保护操作。日志只记录必要的请求 ID、阶段、错误类别与耗时，排除凭据、回调参数、用户问题和作品内容。

## 分阶段交付与验收 {#rollout}

**macOS 开放前检查**

1. 在目标环境核对 Auth 的 `saier-macos` 登记和账号生命周期准入，确认回调、资源与权限同上表。登录成功不代表有权访问存储或会员接口。
2. 发布网站，在真实域名验证 AASA 返回 200、无跳转且类型为 JSON。检查原生回调直接返回静态页，响应包含 `no-store` 和 `no-referrer`，生产访问日志不含回调查询参数。保留两个 Web 登录回调。
3. 按[发布说明](./release-engineering#native-login)配置 Developer ID 描述文件。应用只有读到自身签名内的 `webcredentials:saier.yunle.fun` 才启用登录。无关联域名的构建保留游客功能。
4. `SaierAccountStoreTests` 用真实 SDK、内存存储和模拟网络验证会话逻辑。签名包另用[受管测试账号](./test-accounts)验证首次同意、浏览器取消、重启恢复、切号、断网退出和真实钥匙串清理。确认浏览器 SSO 和其他应用仍可使用。

| 阶段              | 负责范围                     | 通过条件                                                                                                                        |
| ----------------- | ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| 1. 登记与协议     | 云乐坊 Auth、ylf、域名与签名 | 核对 issuer、客户端、单回调和资源，签名包能返回当前窗口。错误 issuer、回调、state、重复参数及事务重放均被拒绝。明确远端撤销能力 |
| 2. macOS 登录     | 云绘原生壳                   | 游客可画。登录、取消、重启恢复、多窗口并发刷新、切号、离线退出与重新认证通过。钥匙串故障无明文回退，迟到请求不会复活旧账号      |
| 3. 文件与会员展示 | 云绘、存储、账号服务         | A/B 两个账号交叉授权被拒，平台与文件令牌混用被拒。普通、有效、到期、停用、注销中和状态未知均有验证，Web 登录及存量文件无回归    |
| 4. 其他桌面端     | ylf 与 SDL3 壳               | Rust 通过共享测试向量，回调接收、凭据隔离、卸载或升级后的会话处理在目标系统真机通过                                             |
| 5. 可选会员助手   | AI Runtime 与云绘            | 独立达到立项条件后再试点。非会员、到期、预算不足和权限服务不可用时均不调用模型。重复请求不重复计费                              |

**回退**。分别控制新登录、文件同步和会员助手。异常时先停受影响的云操作，保留退出、本地保存和导出。撤回客户端登记前处理在途任务、已发授权及刷新令牌，资源端同步收紧准入。记录脱敏结果、构建版本和回退演练，核对测试数据与配额已恢复。
