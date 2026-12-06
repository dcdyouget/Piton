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
