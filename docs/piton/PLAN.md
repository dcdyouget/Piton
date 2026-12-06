# Piton 首期改造计划

## 当前状态

Piton 基于 Zeron，定位仍是本地优先的 coding agent 工作台与多设备协作工具。最初只做 macOS；用户随后明确扩展发布范围为 **macOS arm64、Windows x64 和 Android arm64**，要求由 GitHub Actions 固定提交构建。最新交付为 4 个 macOS/Windows 文件上传 OSS，Android 从本仓 Actions artifact ZIP 自用下载；登录 GitHub 后解压正式签名 APK，统一 OSS catalog 记录其实际 URL 与 `expiresAt`。iOS 和 Linux 桌面端仍留到后续。服务端继续采用已部署的 Linux 单机中转。

2026-12-06 已完成主要实现、本机回归、macOS 打包，以及指定云端 40014 的首次部署。正式 macOS 引擎到真实 Linux 云端的链接、重连、身份稳定和云端重启恢复已验证。Windows x64 的身份隔离、凭据 DACL、安装器和 portable 打包，以及 Android arm64 的品牌/链接/私有凭据和签名 APK 构建路径也已实现；三平台 CI 构建、打包、验证和 artifact 已全部成功；Windows 临时 VM 安装卸载及数据保留、Android release 模拟器烟测已通过。原 publish 的 APK 下载限制已通过[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038)恢复：validate/publish 全部成功，[统一下载目录](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json)及版本清单在 2026-12-06 09:30 UTC 公开复查一致且可读，4 个桌面文件校验元数据与 Android artifact 引用均一致。三平台下载交付已完成，应用源码仍为原 `faf12ba39`，恢复流程源码为 `5f32fb31`。两台真实 Mac、Android 跨设备操作、完整 Provider 与容量验收仍有待完成。此文件保留范围与验收约定，实际结果以 [IMPLEMENTATION.md](IMPLEMENTATION.md)、[DEPLOYMENT.md](DEPLOYMENT.md) 及其链接报告为准。

- 用户仓库：`https://github.com/dcdyouget/Piton`，沿用原有空仓库。
- 上游：`https://github.com/zeronsh/zeron`，本地 remote 为 `upstream`。
- 导入基线：`7ff659a123caef9a19a737b3aa3e34ba5dbab7ab`，2026-12-03。
- 保留基线及其完整祖先历史；它在 GitHub 上是独立仓库，不显示 fork 关系。
- 原版 GitHub Actions 已归档到 `.github/upstream-workflows/*.disabled`；仓库 Actions 已启用，新构建使用手动 `piton-release.yml`，恢复发布新增手动 `piton-publish-existing.yml`（`source_run_id` + `version`），仅复用本仓 main 原生三平台 build 均成功的源 run，不重编覆盖不可变版本。[GitHub Actions run 47618274676 / attempt 2](https://github.com/dcdyouget/Piton/actions/runs/47618274676/attempts/2) 三平台 job 均成功，源提交 `faf12ba39`；旧 publish job `145997463107` 曾失败于 APK 公共下载限制，现已由[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038)成功恢复，不再是当前阻塞。

- 新版交付仍在发布机本地校验三平台全部 5 个文件的同一 SHA/version、大小与哈希。后续 Android artifact 保留 90 天；现有 `15975032471` 仍在 `2026-12-13T06:55:52Z`（北京时间 14:55:52）到期，不追溯延长。
- 用户已撤销 Android 域名分发、所有权 TXT/ICP 问题和 DNS/Caddy 下载路由计划；不把这些作为后续任务。云端 40014 已部署，2026-12-06 `/health` 200（`ok`、`piton`、`protocolVersion: 1`）、未带密钥 `/link/identity` 401，与 APK 交付问题无关。
- 219 发布 runner 访问 GitHub 仍依赖 Mac 提供的局域网代理，OSS 直连。macOS ad-hoc/未公证、Windows 未 Authenticode 签名、Android 正式 release key 的边界保持不变。

## 确定的产品范围

| 项目 | 首期要求 |
| --- | --- |
| 名称与隔离 | 软件中的产品名称统一为 Piton；所有由应用创建的自身路径和运行身份使用独立 Piton 命名空间，与 Zeron 数据完全分开；保留上游许可证、版权及来源说明 |
| 本地使用 | 桌面保留原版无需登录的本地流程，不额外设计一个“本地模式”入口；Android 作为已链接桌面网络的控制客户端，不托管本地 agent |
| 网络入口 | 设置中叫 **“链接”**，输入服务器域名和密钥即可加入对应网络 |
| 网络行为 | 沿用原版可信节点、设备发现、同步会话可见性及远程控制逻辑 |
| 自有账户 | 移除 Zeron/WorkOS 登录、注册、组织选择、公开个人卡片和账户专属界面 |
| Agent 认证 | 保留 Claude、Codex 等 Provider 的登录、OAuth、凭据和相关设置 |
| 主体能力 | 保留会话、agent、终端、文件、Git、MCP、插件、模板等现有能力 |
| 商业云功能 | 移除官方自动创建云沙箱、CloudAccount/CloudIndex、Workflows、计费及商业云 Vault 依赖 |
| 远程网页预览 | 移除相关 UI、代理与信令路径；保留其他能力依赖的本机服务 |
| 基础管理 | 保留精简管理页、健康状态、节点连接情况、必要日志、清理任务和基础限流 |
| 发布平台 | macOS arm64、Windows x64、Android arm64，分别验证构建、身份隔离和自托管链接；iOS/Linux 桌面不在本轮范围 |

### 数据与信任边界

1. **继续沿用 local/synced 隔离。** 本地历史不因“链接”而自动上传、合并或删除。链接空间中的新会话按原版同步逻辑工作；断开后仍能打开原本地 profile。保留现有显式导入语义，不新增自动迁移。
2. 同一链接空间内的设备是可信同伴，可按原版规则查看和操作远程工作区，包括原版允许访问的文件。设备互见不等于把所有未链接的本地历史公开。
3. 密钥用于验证加入资格，不能直接作为 user/org ID、profile 路径或数据主键。服务端提供稳定空间身份；不同服务器的数据必须隔离；轮换密钥不能切换会话归属。每台设备保持稳定且唯一的 device ID。
4. 按用户最新决定，链接密钥沿用原版桌面凭据的本地私有 JSON 文件方式，保存在 Piton 自有数据根的独立凭据目录（Unix 目录 0700、文件 0600，Windows 用仅当前用户 DACL），不使用 Keychain；Android 密钥保存在自身 `noBackupFilesDir` 的 0600 文件，关闭应用备份；普通链接配置只保存 endpoint、稳定空间标识等非敏感信息。域名输入需规范化并使用 TLS，不能将密钥放入 URL、日志或错误提示。
5. 切换链接状态要遵守 engine 的启动时 profile 边界，审查重启与在运行任务的处理，不在已打开的存储上热切换身份或悄悄终止任务。
6. 现有开发 bearer 绕过认证的机制不能直接作为生产服务端认证方案。

### 全面改名与客户端数据隔离（强制要求）

软件内的产品名称统一改为 **Piton**，覆盖窗口、菜单、设置、引导、通知、错误提示、CLI 帮助、图标/About、安装包和卸载提示。同时修改创建路径及运行身份，不能只改界面名称。Piton 与 Zeron 必须能够同时安装和运行，各自使用自己的数据、凭据和后台服务。

| 隔离对象 | 实施要求 |
| --- | --- |
| 主数据目录 | macOS 正式环境 `~/.zeron` 改为 `~/.piton`，开发/staging 环境 `~/.zeron-staging` 改为 `~/.piton-staging`；审查所有旧目录别名、迁移和 fallback 路径，不能回落到 Zeron 数据 |
| 应用管理的数据 | 配置、SQLite/其他存储、profile、会话、device ID、注册表、附件、索引、应用管理的 Agent 账号资料全部落在 Piton 自有空间；不继承 Zeron 的身份或凭据 |
| 派生路径 | 缓存、日志、临时文件、PID/锁文件、socket、下载、更新暂存、备份和崩溃记录使用 Piton 路径或前缀；如使用 macOS Application Support/Caches/Logs/Preferences/Saved Application State，也使用 Piton 对应目录或标识 |
| 工作区与扩展 | Piton 自动创建的 worktree、工作区辅助目录、仓库级应用元数据、插件/模板/主题安装目录及其配置缓存全部隔离；检查自有 MCP 服务注册名、工具命名空间和内建主题 ID；用户主动打开的项目仓库保持原位置，不对其做全局重命名 |
| 系统身份 | 使用独立 bundle ID、代码签名 identifier/entitlements、URL scheme、私有凭据路径、通知与偏好标识；涉及 launchd/login item/helper 时也要独立命名和注册；深链不能遗漏 `zeron://`、`zeron-chat:`、`zeron-invoke:`、`zeron-annotation:` 等分支 |
| 进程与 IPC | 应用、CLI、engine/helper 使用 Piton 产品名称；IPC 端口/socket、单实例锁和服务发现独立，不能连接、重启或退出现有 Zeron engine |
| 配置入口 | 应用自有环境变量、路径覆盖参数、启动脚本和测试配置改为 Piton 命名，防止继承 `ZERON_*` 后连接旧进程或读写旧目录 |
| 安装与更新 | `Piton.app`、CLI/helper 安装目标、包名、更新源及清理逻辑均属于 Piton；升级、重置、清理和卸载只能影响 Piton 的资源 |

不自动读取、复制、合并、迁移或删除旧 Zeron 数据，不通过软链接或兼容 fallback 复用它。已有 Zeron 数据、账号和 device ID 保持原样。第三方 CLI 自己的原生目录和用户项目并非应用品牌路径，不盲目重命名；但 Piton 自己创建或托管的账号、会话、缓存等必须隔离，不能借用 Zeron 的托管目录。

正式包及开发包都要检查官方 endpoint、登录 client ID、更新下载地址、签名来源和遥测配置。从 1.0.0 起，桌面客户端使用内置的 Piton OSS 稳定版目录。更新包的身份、平台、版本、大小及 SHA-256 必须与该目录匹配。用户自己配置的 Provider/插件外部服务仍应正常工作。改名按语义逐项处理；保留许可证、版权和上游来源中的 Zeron。内部 crate 或兼容协议标识仅在不影响产品显示、应用自建路径及运行隔离时才可保留，不能以此为由保留旧的数据路径。

## 云端实现方向

优先验证开源 **workerd + SQLite**：尽量复用原有 Worker/Durable Object 业务逻辑，在单机运行时提供对象隔离、状态持久化和 WebSocket 协调。SQLite 负责持久化，不能独自替代 Durable Objects 的路由、执行生命周期与连接管理。

该技术方向现已完成单机实现与首次 Linux 部署验证（见 EDGE.md、DEPLOYMENT.md），但仍需后续容量和多设备验收。现有 Cloudflare 配置不能假定可原样部署。以下能力继续按实际验证结果维护：

- ChatRoom、DeviceRoom、RegistryRoom 等必需对象，以及 SQLite、事务、alarms 和重启恢复。
- WebSocket、设备注册、在线状态、跨设备会话同步和控制路径。
- R2 附件、D1 等绑定的实际用途；采用运行时本地支持或小型存储适配层，保留访问边界。
- 静态管理页面、Cron/系统定时器、限流及日志清理。
- Caddy 反向代理、TLS、持久目录、备份恢复、健康检查和服务开机启动。

先在本机/隔离测试环境跑通核心协议，再形成单机部署包。若关键能力不能由 workerd 稳定承接，记录差异与替代方案后调整；不要因为“有 SQLite”就绕过同步、恢复或认证语义。

服务器的资源、现有服务与网络检测仅记录在未跟踪的 `.local/SERVER_PREFLIGHT.md`，不将服务器凭据写进公开仓库。现有网站和容器必须继续运行；初次部署采用独立本机监听端口和独立 Caddy 路由，主域名已有用途，不直接覆盖。2 核小内存服务器先作为轻量原型目标，实际容量需要联测与资源测量，构建工作放在开发机或 CI。

现有 `apps/admin-web` 主要是错误管理界面，设备/连接健康页面仍需核实和补充，不能视作已有完整控制台。去账户后管理接口仍须受保护，不能公开免密管理。

## 源码起点

以当前 checkout 实际内容为准，开始修改前重新核对调用链。

| 位置 | 重点 |
| --- | --- |
| `ARCHITECTURE.md` | local-first profiles、身份和远程工作区信任边界 |
| `apps/zgx/README.md` | 当前桌面框架 ZGX、独立 Cargo workspace、macOS Zig/Ghostty 构建要求 |
| `apps/zgx/src/auth.rs`、`link.rs`、`crates/link/` | 本地入口、稳定链接身份、私有凭据与 engine 生命周期 |
| `apps/zgx/src/engine/manager.rs` | engine 启动、配置传递、切换与重启 |
| `apps/zgx/src/main.rs`、`apps/zgx/ui/screens/` | onboarding、Profile、设置、“链接”入口、云功能与预览入口 |
| `crates/launch/src/lib.rs`、`dist/macos/Info.plist`、`apps/zgx/src/chat.rs` | 应用/helper 身份、启动与安装路径、环境变量、bundle 配置及会话深链 |
| `crates/engine/src/lib.rs`、`profile.rs` | WorkspaceScope、稳定身份、存储分区、LocalImporter、PreviewService |
| `edge/src/`、`edge/wrangler.jsonc` | auth、路由、DO、绑定、云沙箱与存储依赖 |
| `apps/admin-web/` | 精简管理页及健康/设备信息补充 |
| `scripts/package-piton-macos.sh`、`scripts/package-piton-windows.ps1`、`scripts/android/package-release.sh`、`dist/` | 三平台应用身份、helper、包名与签名 |
| `apps/android/`、`crates/mobile/`、`crates/client/src/auth.rs` | Android 链接、私有凭据、稳定 profile 与远程操作 |
| `.github/workflows/piton-release.yml`、`piton-publish-existing.yml`、`scripts/release/` | 固定提交三平台构建、5 文件校验、已有产物恢复、4 桌面文件 OSS 与 Android artifact 统一目录 |

**不要直接删除整个 PreviewService。** 它还承担终端流和 Provider OAuth 回调等用途；只移除远程网页预览及相应的远程信令路径，并验证保留用途。

**区分本机登录与云端共享凭据。** `crates/engine/src/agent_accounts.rs` 的本机 Provider 登录需要保留；`crates/client/src/provider_login.rs` 的 Cloud/Vault 账户路径需要移除或替换。`crates/engine/src/mcp_servers/mod.rs` 的同步 MCP 配置也涉及 Vault。移除 Vault 时须逐项处理这些依赖，保留本机 MCP 使用能力；如保留同步凭据功能，需明确其受保护的存储方案，不能直接改为明文广播。

## 分阶段推进

1. **盘点与可运行基线**：读取架构和构建说明，确认依赖、当前测试状态；写出调用链及删除/保留清单，设计稳定空间身份与数据路径。列出产品名称、路径、凭据及进程标识的完整映射；先完成 Piton 运行身份和存储隔离，再首次启动，避免碰到正在运行的 Zeron。
2. **核心协议小切片**：验证 workerd 的必需对象和持久化，完成最小服务端密钥验证及稳定空间映射，让隔离客户端能够注册设备、连接并重连。先解决关键兼容性，不先大面积删 UI。
3. **桌面与 Android“链接”**：域名/密钥、本地私有凭据文件、连接状态、断开/重连和 engine 生命周期；完成去账户启动，保留本地历史与 Provider 登录。
4. **功能删减与改名收尾**：逐项裁掉商业云、账户 UI、公开卡片和远程网页预览；完善 Piton 应用/包信息和基本管理页，清理无用依赖。
5. **部署、回归与打包**：先完成可审查的配置、回滚及备份方案，再接入目标服务器；测量资源，做端到端联测，产出 macOS arm64、Windows x64 和 Android arm64 安装产物与使用文档；以 CI 和安装验收的实际结果确认发布。

按小提交推进。常规实现和可逆验证可以直接继续；需要额外凭据或会影响现有服务时，先完成可审查的方案再处理具体阻塞。不要把未执行的构建、测试、部署或双设备联测写成已通过。

## 首期验收

- macOS arm64 和 Windows x64 包可安装启动，无 Piton 账号也可使用本机会话与 agent；Android arm64 签名 APK 可安装并通过自有服务器链接桌面网络。应用、CLI、安装包和用户可见的产品名称均为 Piton。
- 在已有 Zeron 安装和测试数据的环境验证两者并存：Piton 创建独立目录、配置、数据库、device ID、私有凭据文件及进程/IPC；启动、会话操作、链接、更新、重置和卸载不会读写、迁移或清理 Zeron 的自有数据，也不会连接或控制其 engine。正式和开发配置都要检查；具有破坏性的重置/卸载回归使用隔离测试环境，不对用户现有 Zeron 做试验。
- 记录实际创建的文件路径和运行端点，并检查路径解析、旧别名/fallback、环境变量及重启恢复分支；源码字符串替换通过不等于隔离验收通过。
- 正确 endpoint/密钥能链接，错误或撤销的密钥被拒绝；断线重连、程序重启及密钥轮换行为正确。
- 两台真实桌面设备进入同一空间后设备/同步会话可见，原版远程会话、终端、文件能力可用；Android 到桌面网络的会话与远程操作须单独验收。只有单机多实例测试时必须明确说明覆盖范围。
- 原本地历史不被自动上传；断开后历史仍在；两个服务器的同步数据隔离，密钥不出现在路径、URL、日志或仓库中。
- Provider 登录回调、终端流、Git、MCP、插件/模板保持可用；移除功能的按钮与后台调用均不可达。
- 云端重启后需持久化的数据可恢复；管理界面、TLS、清理、限流及备份恢复经过实际检查，并记录内存/CPU/磁盘占用。
- 按改动运行相关 Rust 与 edge 检查、关键回归及三平台构建/打包。Windows 安装卸载烟测与 Android 签名校验不可用 macOS 结果代替。UI 可逆文案改动不机械添加测试；认证、数据隔离、恢复与生命周期变化需要有针对性的验证。
- 文档区分已完成、未完成与环境阻塞；保留 MIT 许可证和上游版权。
