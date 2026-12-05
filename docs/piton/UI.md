# Piton macOS UI 首期

## 已实现

- `screens/settings/link.luau` 注册「链接」设置页，复用现有 Settings、TextField、Button 和颜色/间距 tokens。中英文文案完整。
- 输入服务器域名和 masked 密钥；提供链接、更换密钥并链接、重连、断开，显示状态、当前 endpoint、稳定 space 和 host 脱敏错误。按钮在 host busy 或提交过程中不可重复提交；网络重连状态仍可断开或更换密钥。
- 密钥只存在当前表单的 `ui.use_state` 中，不进入 `ui.persist`、全局共享状态、日志或 URL；提交时立即清空，销毁表单时再次清空。失败回调不直接展示异常对象。页面设置 `private = true`。
- 设置不再导入/注册 Account、Members、Cloud、Billing，也不再执行它们的全局加载 effects。侧栏个人入口进入「链接」，本地历史开关移除；链接/断开成为唯一显式网络身份切换入口。
- Onboarding 首屏为本机 Providers，保留原有本机 CLI 检测、安装、OAuth、API key 和账户切换；顺序为 Providers → Appearance → Done。账号、组织、公开个人卡不在路由中，onboarding action 不再发送账户 RPC。
- 原 commercial cloud 模块替换为空能力兼容层；无 host 请求、轮询和订阅。旧模板即使直接调用这些方法也只能获得 unavailable，不能创建商业云机器。Add project 删除 cloud page 和 cloud device 入口，Providers 不再加载商业云状态。
- Panel 首页删除网页服务端口列表与 watch；Browser 删除 previews watch。预览 UI 模块仅保留无订阅的空返回兼容接口。终端、常规浏览器和 Provider OAuth 未删除。
- About 只读版本/构建信息和手动更新说明，无 check/apply；更新列表排除应用自身更新，保留 Provider 更新。
- 用户可见产品文案改为 Piton，内置模板目录/ID 为 `piton-v2`/`piton`，内置主题 `piton-dark`/`piton-light`。深链包含 `piton://`、`piton-chat:`、`piton-file:`、`piton-invoke:`、`piton-annotation:`；browser profile 使用 `piton-local`/`piton-{user.id}`。模板/插件导入扩展名为 `piton-template`/`piton-plugin`。
- `$zeron.*` 内部设计 token 和兼容 SDK 字段（如 `zeron_version`）保留；它们不是文件目录或系统身份。`demos/files_snapshot.luau` 是历史源码展示数据，原样保留，避免重写快照中的上游路径和版权。

## Host 契约

共享状态 `piton_link`：

```text
{ status, busy?, endpoint?, space?, error? }
status = disconnected | connecting | connected | error | offline | restarting
```

动作使用异步 `ui.call`：

```text
link.connect({ endpoint: string, key: string })
link.disconnect()
link.reconnect()
```

Host 必须规范化 endpoint、TLS 校验、Keychain 写入、提供不含密钥的错误、保持稳定空间身份，并在实际 profile 边界切换/重启 engine。UI 不推导身份，不尝试热切换数据库。连接成功后 host 应发布规范化 endpoint 和稳定 space。

## 必须由后台一同切断的路径

UI 删除不代替后台授权：macOS host 应取消 WorkOS/account actions、commercial cloud/billing actions、remote preview watch/proxy/signalling 和官方自动更新；engine 仍须保留终端流及 Provider OAuth callback。SDK、插件签名与同步 MCP 凭据应按本地可信能力审查，不能因删除商业 Vault 改成明文广播。

原账户/Cloud/Billing页面源文件和旧 gallery fixtures 仍可存在于仓库，但主程序不导入或注册这些页面。历史功能测试的原账户/商业云预期不再代表 Piton 产品行为；不得用旧 feature suite 的失败伪称本地 Provider 回归。

## 验证

- 修改后的 locale JSON 可解析，既有翻译 key 保留，新链接页 key 中英文一致。
- `git diff --check -- apps/zgx/ui` 无空白错误。
- 使用临时构建的官方 Luau 0.703 compiler 对全部 686 个 Luau 模块执行语法编译：全部通过。
- 对真实 `link.luau` 源码运行 mock UI/host harness：masked 属性、提交立即清空、失败不回填、重复提交阻止、更换密钥标签、重连/断开参数、unmount 清空、host busy 禁用和网络重连时仍能断开/换密钥均通过。这是行为单测，不等同于实际窗口或 Keychain 验证。
- 当前没有可用 `zgx` CLI，未声称通过真实窗口截图、ZGX node identity 测试或 UI→host→engine 端到端验证。实际发布前需要跑本机 Providers 初始化、密钥失败/清空/轮换、重连/断开、活动任务阻止切换以及两台设备的回归。

## 产品图标

- 产品 SVG 统一为 `piton-logo`/`piton-mark`，P 轮廓直接转换自 `scripts/piton-icon.swift`，与 macOS 包图标一致；用 `currentColor` 适配现有主题。About 添加 P 标，onboarding gallery、更新标记和 favicon 引用同步。Provider 图标未改。
- SVG XML 与内嵌 icon cache 一致性校验通过；Quick Look 渲染检查了 P 标和孔洞。favicon 与 macOS 源 PNG 字节一致。除历史源码快照外，不再存在旧产品标志 asset 引用。
