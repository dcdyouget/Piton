# 新会话启动 Prompt

在 `/Users/gongshaojie/Project/piton` 启动新的编码会话，复制下面的内容。服务器检测和旧工作区备份详情保存在当前机器的 `.local/`；这些文件不入 Git，也不包含登录密码。

---

请在当前 Piton 仓库继续首期实现。先阅读 `docs/piton/PLAN.md`、`ARCHITECTURE.md`、`apps/zgx/README.md`，以及存在时的 `.local/HANDOFF.md` 和 `.local/SERVER_PREFLIGHT.md`，再核对当前源码、Git 状态和依赖。

这是基于 Zeron 的个人衍生项目。首期实现已开始，核心切片与多项回归已完成；继续前先读 `docs/piton/IMPLEMENTATION.md`、`BUILD.md`、`E2E.md`、`STARTUP.md`、`RELEASE.md` 和 Git 状态，严格区分已完成、待验收与外部阻塞，避免重做或覆盖现有实现。用户决定直接使用原有空的 `dcdyouget/Piton` 仓库，保留 Zeron 的完整基线历史；`origin` 指向自己的仓库，`upstream` 指向原项目。1.0.1 起，正式发布和 CI 验收仅覆盖 macOS arm64 和 Android arm64。Linux 云端中转已部署。

产品要求：

1. 保留现有无需登录的本地使用流程，不重新设计“本地模式”。移除 Zeron/WorkOS 账户、注册、组织等流程；保留 Claude、Codex 等 Provider 自己的登录与 OAuth。
2. 设置中的网络入口叫“链接”。填写自有服务器域名和密钥即可加入网络，显示连接状态，并可断开、重连、更换密钥。同一链接空间的可信节点沿用原版可见性与远程控制逻辑。
3. 严格保留 local/synced 数据隔离：链接不自动上传、合并或删除本地历史；断开回到原本地 profile。密钥仅用于认证，不作 user/org ID 或 profile 主键；稳定空间身份、不同服务器隔离及唯一 device ID 必须明确，密钥轮换不能改变会话归属。按用户最新决定，密钥沿用原版桌面的本地私有 JSON 文件方式，保存到 Piton 数据根的独立凭据目录（Unix 目录 0700、文件 0600；Windows 使用仅当前用户的 DACL），不使用 Keychain，不进入 URL、日志或 Git。不要把开发 bearer 绕过验证作为生产认证。
4. 保留 agent、会话、终端、文件、Git、本机 MCP、插件和模板等核心能力。裁掉官方自动云沙箱、计费、云 Vault、公开卡片和远程网页预览。本机 Provider 登录与 Cloud/Vault 共享账户是不同路径；同步 MCP 凭据也涉及 Vault，需逐项移除或替换依赖，不能误删本机能力或改成明文共享。不要整体删除 PreviewService，它仍用于终端流与 Provider 登录回调。
5. 云端采用独立 workerd + SQLite 入口，已在本机验证必需 DO、WebSocket、持久化/恢复、附件、管理接口、清理与基础限流，证据见 EDGE.md；目标 Linux、TLS 和正式引擎到云端的首次验证已完成，见 DEPLOYMENT.md，继续剩余压力/容量与跨机验收。保留精简管理界面并保护管理接口，不增加用户账户系统。
6. **全面改名与数据隔离是强制要求。** 软件内的产品名称统一改为 Piton，覆盖界面、通知、CLI、helper、图标/About 和安装包；所有由应用创建的自身路径使用 Piton 命名空间。macOS 正式数据根目录使用 `~/.piton`，开发/staging 使用 `~/.piton-staging`；Windows 正式数据根使用 `%LOCALAPPDATA%\Piton`，Android 使用独立 application ID 的应用沙箱。配置、数据库、profile、会话、device ID、托管凭据、缓存、日志、临时文件、附件、worktree 辅助目录、插件/模板目录、更新和备份均与 Zeron 分开。bundle ID、scheme、私有凭据路径、IPC 端口/socket、锁文件、服务发现、后台服务及环境变量也要独立。禁止 fallback、软链接或自动迁移到 Zeron 数据，不能复用或控制 Zeron engine。第三方 CLI 原生目录和用户主动打开的项目不做无差别重命名。保留 MIT/版权和上游来源说明；内部兼容标识不得造成显示或路径仍沿用 Zeron。不要让 Piton 自更新到官方 Zeron 包。

调用链和名称/路径/运行身份映射、存储及进程隔离、最小端到端切片、主要删减改名、本机 macOS 打包及首次云端部署已完成，详见实施记录。0.3.24 的三平台 CI 构建与下载发布已成功；复核当前状态后继续尚未完成的真实桌面/Android/跨机/Provider、压力/容量验收；修改后按影响范围回归。目标是可实际使用的首期版本，不能把已有切片和安装包等同于全部验收。

工作边界：

- 只修改当前 Piton checkout。旧 `/Users/gongshaojie/Project/zeron` 有未提交的代理/Antigravity 改动，已另存备份，不要复制、合并或提交进来；如确实需要移植，先独立评估并说明。
- 从 1.0.1 起，GitHub Actions 从同一提交构建 macOS 和 Android，再由局域网 219 的 Piton runner 校验版本、源提交及三个文件的大小和 SHA-256。OSS 提供 macOS 的 DMG 和应用归档（tar.gz）。Android 用户登录 GitHub 后下载本仓 `android-arm64` Actions artifact ZIP，解压即可取得一个正式签名 APK。统一 OSS catalog 保存 Android 的实际 URL 与 `expiresAt`，其大小/哈希指 ZIP 内 APK。只用 Piton 工作流，原版工作流归档且不得启用。恢复发布通过手动 `piton-publish-existing.yml`（`source_run_id`、`version`）复用本仓 main 双平台构建均成功的原产物。
- **0.3.24 历史记录。** 源 run `47618274676` attempt 2 的三平台构建、验证和 artifacts 已全部成功，源 SHA 为 `faf12ba39c37e44e267c7722e7a7a82ae3c402bd`、版本 `0.3.24`；Windows 安装卸载/数据保留及 Android release 模拟器烟测已通过。旧 publish 的 OSS APK 下载限制已由[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038)恢复，validate/publish 全 success；发布流程源码 `5f32fb3181de994263d09c7aa3a40c14e80d5d4f`，应用仍使用原 `faf12ba39` 产物。[统一下载目录](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json)与版本 manifest 在 2026-12-06 09:30 UTC GET 均 200 且一致；4 个 OSS 文件大小/哈希元数据及 Android URL/expiry/APK 校验值均复核一致。当时的恢复工作流核验了本仓 main 的三个原生 build job，并复用原产物。精确 5 文件 URL/大小/哈希见 RELEASE.md，本机最终回执为 `.local/release-setup/public-release-receipt.json`。不要再次触发构建或发布来重做本次已完成交付。旧“Android 不在范围”“Actions 暂停”的交接已失效。
- 用户明确 Android 仅自用，已撤销所有权 TXT/ICP 问题、域名分发与 DNS/Caddy 下载路由计划，不再为 APK 更改 DNS、Caddy 或现有网站。后续 Android artifact retention 为 90 天；0.3.24 的旧 artifact `15975032471` 的实际到期时间仍为 `2026-12-13T06:55:52Z`（北京时间 14:55:52），不能宣称已延长。219 runner 的 GitHub 访问仍依赖 Mac 的局域网代理，OSS 直连；不要称为完全独立网络出口。macOS 使用 ad-hoc 签名，尚未经公证。Android 使用正式 release key。0.3.24 的 Windows 包未使用 Authenticode 签名。
- 服务器已完成首次 Piton 部署，入口 `https://dcdyouget.top:40014`；2026-12-06 复查 `/health` 为 200（`ok`、`piton`、`protocolVersion: 1`），无密钥 `/link/identity` 为 401。已部署云端不受 APK 发布问题影响，详情先读 DEPLOYMENT.md 与本机报告；不要重复初始化已有身份。现有网站、Caddy 和容器必须继续运行，升级前保留备份与回滚路径。需要认证时使用安全交互，不把服务器密码写入文档、代码、命令历史或 prompt。
- 修改运行中的 profile/engine 时处理好现有任务；不操作原 Zeron 的进程或数据。不要为了方便在运行时热换已打开存储的身份。
- 验证要覆盖本地启动、错误密钥、链接/断开/重连、稳定身份与隔离、Provider 回调、核心远程操作、云端恢复，以及 macOS arm64 安装包和 Android arm64 签名 APK。Android 是控制已链接桌面设备的客户端，不在手机上运行本地 coding agent。专门验证与 Zeron 并存，记录实际创建路径与运行端点，确认启动/更新/清理流程不触碰 Zeron 的自有数据和 engine；重置/卸载测试用隔离环境。实际执行什么就报告什么；单机模拟不冒充两台设备联测。

现在从阅读上述文件与检查当前状态开始，复核已完成的切片并推进尚未验收的项目；只在缺少必需凭据或出现会影响现有服务的具体阻塞时提出明确问题。
