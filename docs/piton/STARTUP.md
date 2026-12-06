# 启动时的钥匙串申请修复

## 问题与来源

2026-12-06，用户报告打开 Piton 就出现 `security` 请求使用登录钥匙串。此前只把 Piton 链接密钥改成私有 JSON 文件，未处理保留下来的 Provider 和 GitHub 后台凭据访问，因此不能据此声称启动不访问钥匙串。

核对用户实际运行的 `target/piton/package/Piton.app/Contents/MacOS/Piton Engine`：PID 21485、IPC 28654、build `6596fd4df3c1.1796525027`、local profile。源码存在以下启动可达路径：

- 账号列表与用量刷新 → Claude 自动检测 → `/usr/bin/security find-generic-password`；Antigravity 的自动检测也可能查询钥匙串。原 `security` 调用超时后没有终止子进程，可能留下等待授权的孤儿请求。
- GitHub 插件会话轮询、PR 标记订阅、恢复 Board/Viewer 页面、Git 历史装饰 → `gh` → 系统凭据存储。
- 插件/模板自动更新，以及恢复设置页后自动发出的检查更新 RPC → `gh auth token` 或 Git credential helper；只有关闭终端 prompt 不足以禁止系统钥匙串提示。

原 Zeron 后台也独立存在同类调用，但它不能解释或排除 Piton 的上述缺陷。本轮只修复 Piton。

## 当前行为

- 账号列表和自动刷新不读取 Claude/Antigravity 的系统钥匙串。保留能从非敏感配置确认的 Claude 账号身份；不把可能被钥匙串覆盖的旧凭据文件当成可靠登录，也不据此刷新未知的活动凭据。
- 纯文件配置的 Provider 凭据继续按原方式导入和刷新。用户主动登录、切换、退出 Provider 的原有流程保留；这些明确操作仍可能触发 Provider 的系统授权。
- 需要运行的 `security` 子进程设置 `kill_on_drop(true)`，取消或超时后不继续挂起。
- GitHub 被动查询只使用明确提供的 `GH_TOKEN` / `GITHUB_TOKEN`，缺失时不启动 `gh`，保留缓存或返回认证不可用。后台仓库识别只读本地 Git remote；被动 GraphQL 限定 github.com。用户主动刷新、切换查询或执行 GitHub 操作保留原认证方式。
- 自动更新和纯检查更新的 release 请求使用环境 token、进程内已缓存 token 或匿名 HTTP，不自行运行 `gh auth token`；后台 Git 禁用 credential helper、askpass 和 SSH Keychain。设置页恢复时的检查采用同一限制；手动安装与实际更新仍可使用原认证。
- `nonInteractiveCredentials` 是内部命令选项，不新增用户授权开关；canonical SDK 与各副本一致，打包复制 SDK 后仍保留该选项。

代价是仅存在于系统钥匙串中的外部 Provider 登录不再被自动导入；缺少环境 token 时 GitHub 后台数据不会自动刷新。CLI 本身及用户主动操作仍可使用其原有认证。

引擎启动还会运行第三方 Provider CLI 的版本检查。本次复审未在仓库内发现这些版本检查通向 `security` 的调用链，但不对第三方二进制内部行为作未验证的保证。

## 运行验证

定向回归覆盖自动账号列表/强制刷新不调用伪 `security`、保留身份但不导入陈旧凭据、文件登录继续正常、取消终止子进程、后台 gh/helper/SSH 限制，以及手动命令仍执行。桌面回归覆盖 SDK 透传和 GitHub 恢复页面。完整命令与最终结果见 BUILD.md。

真实 debug engine 隔离检查：`.local/piton-passive-smoke-xDKz6x/result.json`。fixture 提供模拟的 Claude 身份和陈旧凭据文件，调用 `ListAgentAccounts` 的 `forceUsage=false/true`，均保留账号身份且不导入凭据；启动和两次扫描期间未观察到该 engine 的 `security` 子进程。测试 engine 使用 IPC 58533、临时数据根，最后通过 `StopEngine {onlyIfIdle:true}` 停止。该证据不冒充真实窗口截图或每个第三方 CLI 的行为。

用户旧 Piton 窗口未运行；确认 `QuitCheck.working=0` 后，仅向其认证 IPC 请求 `StopEngine {onlyIfIdle:true}`，成功退出 PID 21485 并释放 28654，再进行安装包更新。没有终止原 Zeron PID 46226，也没有解锁钥匙串、修改其条目或更改用户 Git/SSH 配置。

## 最终正式包的用户环境复测

最终产品源码 `00be3228acd9877b276ae1b1a2ce911b947181ad` 已重新构建、打包并完成签名与 DMG 校验。恢复原数据根 `/Users/gongshaojie/.piton`、IPC 28654 的后台引擎，PID 28234、build `00be3228acd9.1796530069`。认证 IPC 确认 `workspaceScope=local`，设备 ID 与停止前的 SHA-256 完全一致；普通与强制账号扫描均完成，启动和扫描期间未观察到该引擎的 `security` 子进程。`QuitCheck` 为 `keepRunning=true, working=0`，引擎保留运行。证据：`.local/piton-passive/restored-runtime-result.json`。

随后通过 CUA 实际打开包内 `Piton.app`，主进程 PID 29630。此次成功读取真实窗口可访问性树，账号引导页正常显示，不再遇到之前的 `cgWindowNotFound`。连续 45 秒观察 app/engine 及其子进程，未观察到 `security`，证据：`.local/piton-passive/app-startup-observation.json`。窗口和后台均保留给用户使用；没有点击登录/新增账号或改变其 Provider 配置。这验证了本机实际启动，不代表完整设置页点击、云端链接输入或跨机验收已经完成。

复测结束时，系统中另有原版 `/Applications/Zeron.app` 的 engine PID 46226、GUI PID 51717（经 `gh`）发起的 `security` 请求，以及父进程已退出、无法可靠归属的遗留请求。它们不能计入本轮 Piton 启动观察结果；本轮未停止、修改或解锁这些请求。

## 后续追问：为何原版过去没有弹窗

用户明确指出原版过去没有这种情况。进程父子关系只能证明当前由谁读取，不能证明谁改变了钥匙串状态，也不能据此断言本次开发测试与现象无关。

- 已在上游基线 `7ff659a123caef9a19a737b3aa3e34ba5dbab7ab` 核对：原版 `agent_accounts.rs` 的账号列表即会调用 Claude Keychain 读取，失败仅缓存 10 秒；桌面设备账号视图约每 5 分钟刷新。原版 `Command.output` 的 15 秒超时没有终止 `security` 子进程，因而拒绝后仍可能重试和积压。这些是原有路径，不是本次才加入的 Provider 调用。
- 本次只读元数据检查确认当前默认钥匙串为 `login.keychain-db`，`SecKeychainGetStatus` 返回 flags=2，未置 unlocked 位。禁止当前诊断进程交互后，`SecKeychainCopySettings` 返回 -25293，无法确认自动锁定设置；没有为此解锁或修改设置。当前锁定可以解释为何读取要求密码，但没有历史状态证据证明最初何时、由谁锁定。
- **更正早期测试范围**：`.local/keychain-diagnostic/check.py` 没有显式指定独立测试钥匙串；没有外部测试变量覆盖时，旧 Link probe 会走默认钥匙串的 `SecItemAdd` / `SecItemDelete`。01:16:39 保存的 `result.json` 记录 `writerExit=0`、`cleanupExit=0`，读取测试返回 -25293，说明测试项写入与清理成功。但脚本继承父进程环境，当时环境和目标路径未保存，严格说无法排除继承过测试覆盖变量，也无法重建目标的具体路径。能确定的是测试没有主动隔离；不能继续保证整个实施过程“完全没有碰过用户钥匙串”，也不能把 -25293 单独当作锁定证据。
- 在目前保留的诊断脚本和相关源码历史中，没有找到主动锁定登录钥匙串、修改其密码或更改锁定设置的操作证据。这不等于拥有完整系统操作审计，不能据此断言本次测试与状态变化绝对无关。后续临时钥匙串测试的范围和早期默认库诊断必须分开描述。

后续保留的临时测试明确向 `SecKeychainCreate` / `Unlock` / `Delete` 传入临时对象。API 本身并非无副作用：删除会移除目标的搜索列表条目；Apple 当前实现中私有钥匙串的创建不自动加入搜索列表，login/System 有特殊处理。不能仅以未调用 `SetSearchList` 就声称完全没有搜索列表相关操作。参考：<https://github.com/apple-oss-distributions/Security/blob/main/OSX/libsecurity_keychain/lib/StorageManager.cpp>。

苹果对重复密码提示的说明包含钥匙串自动锁定、账户密码与钥匙串密码不同步等可能性，但这些不是本机已验证的诱因：<https://support.apple.com/en-gb/guide/keychain-access/kyca1242/mac>。

后续对 00:30–01:30 的限定系统日志调查没有找到明确的钥匙串锁定动作或调用方；其中一条 loginwindow 解锁日志没有指向 login 钥匙串，不能用于归因。没有为调查扩大日志扫描范围、读取凭据或更改钥匙串状态。
