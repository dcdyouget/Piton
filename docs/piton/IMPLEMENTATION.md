# Piton 首期实施记录

## 基线与顺序

2026-12-06 开始实施。实施开始时 checkout 的 `main` 与 origin/main 一致且无未提交业务改动；该阶段的“仅本地未 push”状态已经结束；0.3.24 的实现与当时的三平台工作流已推送，保留原版历史。未读取、合并或操作旧 Zeron 工作区或数据。实现前已读取 START_PROMPT、PLAN、ARCHITECTURE、ZGX README 和本机交接/服务器预检。

1. 建立产品身份、存储和进程隔离，再启动程序。正式 `.piton` / 开发 `.piton-staging`，IPC 28654 / 28871，bundle `com.dcdyouget.piton`，只接受 `PITON_*` 应用变量。保留内部 Rust crate 名及第三方工具目录。
2. 独立 workerd 入口复用原 RegistryRoom、DeviceRoom、ChatRoom 协议，验证 SQLite 持久化及附件适配。`GET /link/identity` 用 Authorization header 验证随机密钥，返回稳定 server/space/user 身份。
3. 链接密钥按用户最新决定改用本地私有 JSON 文件，非秘密配置保存 endpoint 与稳定身份；不再使用 Keychain。按 engine 启动时的 local/synced 边界切换；不自动导入本地历史。UI 设置入口为“链接”。切换拒绝仍有运行任务或终端的 engine。
4. 从 UI 与后台入口一起裁掉账户、商业 Cloud/Vault、计费、公开卡片、远程网页预览；保留 Provider 登录及本机 MCP、插件、模板、终端和 Git。
5. 本机隔离回归与 macOS 打包。部署前产出独立监听、Caddy 路由、备份和回滚配置；仅在缺少必要认证时提出具体阻塞。原服务器现有服务保持正常；随后按用户授权归档上游工作流并启用独立 Piton Actions，当前状态见下节。

## 1.0.1 起的正式发布范围

正式 CI 仅构建和验收 macOS arm64 与 Android arm64。OSS 提供 macOS 的 DMG 和应用归档（tar.gz），GitHub Actions 的 `android-arm64` artifact 提供一个正式签名 APK。发布和恢复发布均核对两个平台的源提交、版本及三个文件的大小与 SHA-256。

## 0.3.24 三平台发布历史

当时的发布范围为 **macOS arm64、Windows x64、Android arm64**；iOS 与 Linux 桌面仍不在范围内。macOS 本地 release 包与首次 Linux 部署已有下文证据；Windows 和 Android 的产品身份、链接和打包路径已实现。提交 `7f7c773bd` 引入三平台 Actions/OSS 发布，`faf12ba39` 继续补 Android 链接身份约束及 Windows 安装卸载烟测。

- Windows：独立安装身份与数据根、当前用户私有 DACL、portable zip 和 Inno Setup 安装器、随包 CRT。CI 的 12 项 Link 测试（含 1 项 ACL）和临时 Windows VM 安装、版本、资源、CRT、卸载及数据保留烟测已通过，本机回执 `.local/release-setup/windows-ci-receipt.json`。未启动 GUI，尚不能据此认定真实桌面交互通过。
- Android：独立 application ID、链接入口、应用私有凭据文件、server/space profile 隔离、身份重新验证、离线缓存与换钥边界；提供正式签名 arm64 APK 构建入口。它控制已链接桌面的 agent，不在手机托管本地 coding agent。正式 APK 已构建并通过签名验证；release APK 的模拟器链接、demo、会话、设置及重启烟测通过，本机回执 `.local/android-smoke/release-receipt.json`。真机安装、真实跨设备会话和终端仍需另行验收。
- Actions 已启用，原工作流已归档，Piton 使用固定源提交构建三平台并由专用 runner 上传 OSS。仓库配置、签名材料和真实 OSS 写读删预检已完成；[GitHub Actions run 47618274676 / attempt 2](https://github.com/dcdyouget/Piton/actions/runs/47618274676/attempts/2) 三平台构建、打包、验证与 artifact 均已成功，macOS 正式包与 release engine 认证测试通过；源提交为 `faf12ba39c37e44e267c7722e7a7a82ae3c402bd`。旧 publish job `145997463107` 曾因 OSS 默认域禁止 APK 下载失败；现已由[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038)成功恢复，validate/publish 全 success。恢复工作流源码为 `5f32fb3181de994263d09c7aa3a40c14e80d5d4f`，没有重新构建应用。
- 0.3.24 的 Android 包仅自用：4 个 macOS/Windows 文件由 OSS 交付；Android 使用本仓 `android-arm64` Actions artifact ZIP，登录 GitHub 下载并解压正式签名 APK。统一 OSS catalog 保存实际 artifact URL 与 `expiresAt`，Android 大小/哈希描述解压后的 APK。三平台全部 5 个文件均在当时的发布机本地核对同一 SHA/version、大小与 SHA-256。
- 当时的恢复入口为手动 `piton-publish-existing.yml`，输入 `source_run_id` 和 `version`，只接受本仓 main 原生三平台 build 均 success 的源 run；复用本次 `47618274676` 的原产物，避免重编覆盖 immutable 版本。恢复已完成，[统一下载目录](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json)及版本 manifest 在 2026-12-06 09:30 UTC 独立 GET 200 且一致；4 个桌面文件 HEAD 大小/哈希元数据及 Android URL/expiry/APK 大小/哈希均与原构建一致。发布 job 已完成 5 个本地文件和 4 个桌面公网文件字节 SHA-256 校验；本机证据 `.local/release-setup/public-release-receipt.json`，精确产物表见 RELEASE.md。
- 后续 Android artifact 保留 90 天；本次旧 artifact `15975032471` 仍于 `2026-12-13T06:55:52Z`（北京时间 14:55:52）到期。此前所有权 TXT、ICP 备案问题、域名绑定和 DNS/Caddy 下载路由候选方案均已撤销，不再作为发布前置条件或待办。
- Ghostty/Zig 和失败 Rust cache 改进只影响后续运行，不改变本轮 `faf12ba39` 产物；后续新增的按 3 个精确 artifact ID 并行下载配置也不属于本次成功 run（本次仍为串行）；旧 APK 公共下载预检（当时 19/19 回归通过）属于已撤销的 OSS APK 交付方案。219 专用 runner 访问 GitHub 仍依赖 Mac 局域网代理，OSS 直连。macOS ad-hoc/未公证、Windows 未 Authenticode 签名、Android 正式 release key 的边界保持不变，详见 RELEASE.md。

## 分工与详细映射

- `IDENTITY.md`：存储、运行身份和路径映射。
- `LINK.md`：Rust 链接核心、身份与 profile。
- `EDGE.md`：最小云端及兼容性实测。
- `UI.md` / `HOST.md`：macOS 设置、产品显示和宿主调用。
- `FEATURES.md`：保留/删除依赖图，尤其 PreviewService 与 Vault。
- `BUILD.md`：构建入口与历史 macOS 打包实测；`RELEASE.md`：Actions、OSS 和当前发布记录。

以上文件随实现更新；未执行项目不能算作验收通过。单机多实例测试不等于两台 macOS 联测。

## 当前已验证

最小端到端切片已跑通，并继续完成了后端裁剪、产品改名、独立云端运行包与 macOS 打包流程。首期仍未全部验收；首次 Linux 部署与 0.3.24 的三平台 CI 下载发布已完成，真实设备和生产签名限制见下文。

- 最初 Keychain 版本的同机两个真实 engine + workerd + 独立临时 Keychain **12 组端到端断言全部通过**（历史记录，当前本地文件版本须另行验证）：本地完整历史隔离、设备互见、远程文件、远程终端、远程任务与转录同步、云端重启、密钥撤销与轮换、断开回本地及重新链接。详见 E2E.md。

- 根 Rust workspace `cargo check -p zeron --tests` 与 macOS 独立 workspace `cargo check --features beta --bin piton-zgx` 通过；debug engine、测试 probe 与桌面程序已实际构建。
- 修复第一轮发现的测试 fixture/内部符号遗漏后，身份路径、CLI 入口、safe-stop、linked profile、显式导入、插件/模板、Preview 保留边界及 client 编译回归通过。完整命令和数量见 BUILD.md。
- WebSocket 认证已从旧 query token 改为敏感 Authorization 请求头，sync/engine/实际 HostRelay+LinkCache 本机 WS 测试通过；服务端继续拒绝 query token。
- workerd 的真实单机协议、持久化、强制重启、备份恢复、附件、空间隔离、密钥轮换及公钥证明验证通过，详见 EDGE.md；后续 Linux 首次部署已完成，见 DEPLOYMENT.md。
- 2026-12-06 原型 `.app` 实际启动：数据根 `<checkout>/.local/gui-smoke/data`、IPC `127.0.0.1:65418`，EngineInfo 返回 local。原 Zeron engine 同时继续监听 `127.0.0.1:27654`；未向该端口发送控制请求，未读写其数据。
- 本次 GUI fixture 的 app 日志无 Luau 运行错误，存在原有 lint 警告；创建的 engine 数据、device ID、profile、凭据目录及日志都在隔离根下。最后仅终止本次 app，并通过自己的认证 IPC 执行 `StopEngine {onlyIfIdle:true}` 成功。
- 固定源码 `9168110b1b024502cce172fec5287eb1bfb2990a` 的最终 release engine/app 均已构建，正式 `.app`、DMG 和 tar.gz 已生成。正式 engine 实测拒绝开发 bearer；严格代码签名、DMG checksum 和 arm64 架构校验通过。产物路径和 SHA-256 见 BUILD.md；目前为本地 ad-hoc 签名，未公证。
- 最终正式 `.app` 也已隔离启动：数据根 `<checkout>/.local/release-smoke/data`、IPC `127.0.0.1:51900`，内置 engine 返回 `workspaceScope: local`，应用日志确认连接且无错误。原 Zeron 的 `27654` 监听保持运行。随后仅停止此次 app，通过自己的认证 IPC 发出 `StopEngine {onlyIfIdle:true}`，engine 日志记录停止请求，两个测试进程和监听端口均已退出。CUA 对正式包仍返回 `cgWindowNotFound`。

## 用户决定后的文件凭据版本

用户明确取消链接 Keychain，已按原版桌面 `session.json` 的本地私有 JSON 方式改造，产品源码提交为 `6596fd4df`。密钥单独保存在数据根的 `link-credentials/<hash>.json`（目录 0700、文件 0600），`link.json` 仍只保存非敏感身份。删去链接 Keychain 实现、直接依赖、测试选择器和 Swift helper；不访问或迁移旧 Keychain 条目。密钥、空间与历史的身份关系保持不变。

本轮 `piton-link` 单测 12/12、engine link 集成 4/4、根和桌面 check 全部通过。新文件凭据版本的同机双 engine/workerd **13 组 E2E 全部通过**，证据 `.local/piton-e2e-DM8C5g/result.json`；覆盖文件权限、根目录隔离、跨进程恢复、换钥、断开清理与原有远程能力。首次关闭时遇到正在排空的 RPC，测试 runner 增加有界重试后通过，未修改产品 busy 保护（runner 提交 `a3155c318`）。本轮最终安装包及校验结果见 BUILD.md，替代上文旧 Keychain 版本产物。

## 启动凭据申请修复

用户随后确认打开 Piton 仍出现 `security` 登录钥匙串申请。原因包括保留的 Provider 自动扫描和 GitHub 后台请求；此前仅移除链接 Keychain 未覆盖这些路径。现改为被动扫描不访问系统凭据，用户主动 Provider/GitHub 操作保留原认证，并修复超时后的 `security` 孤儿进程。详见 STARTUP.md；最终验证和重新打包记录见 BUILD.md。原 Zeron 的后台进程不在本轮修改范围。

最终源码 `00be3228acd9` 还补齐插件/模板设置页自动检查更新的 RPC。正式包已更新，并用用户原有 `.piton` 数据恢复后台：设备 ID 不变、local 工作区不变，账号扫描与真实窗口启动期间未观察到 Piton 的 `security` 子进程。真实窗口可访问性树已成功读取；app 和 engine 保留运行。

## 验收限制与外部条件

- 早期 CUA 窗口检查曾受 `cgWindowNotFound` 阻塞；本轮最终包已实际打开并读取账号引导页可访问性树。完整界面视觉、设置点击与桌面密钥输入仍未完成验收，不能把启动检查等同于完整 UI 验收。
- 用户已决定取消链接 Keychain，改用原版桌面的本地私有 JSON 凭据方式。登录 Keychain 解锁不再是链接验收或部署的前置条件；不迁移、读取或删除此前 Keychain 条目，已有旧版链接需重新输入密钥一次。Provider 自己的原生登录凭据流程保持原样。
- 用户随后授权密码 SSH 登录，并指定公网 40014。已部署独立 Linux 服务及 `https://dcdyouget.top:40014`，复用现有 Caddy TLS，原网站/容器保持正常；公网认证、WSS、正式 macOS 引擎两次连接和云端重启恢复均通过。完整范围、运行包、备份与剩余项目见 [DEPLOYMENT.md](DEPLOYMENT.md)。不再依赖新子域名 DNS；服务器登录密码未保存。2026-12-06 再次只读复查 `/health` 返回 200（`ok`、`piton`、`protocolVersion: 1`），未带密钥的 `/link/identity` 返回 401；云端已部署且不受 APK 发布问题影响，本轮不为下载修改 DNS/Caddy。
- 两台真实 Mac（含跨机交互终端）、Android 真机安装与跨设备操作、真实 Provider OAuth、Linux 压力/容量测试、签名升级及安装/卸载并存验收仍需完成。现有同机双 engine 的远程 PTY 测试已通过，但不冒充跨设备网络验收。
