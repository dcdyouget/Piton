# Piton 首期功能边界

本清单基于 2026-12-06 checkout 的调用链盘点。实施与验证状态见末尾；未执行的检查不代表通过。

| 能力 | 原调用链 | 首期处理 |
| --- | --- | --- |
| 商业 Cloud、计费、Vault Provider 共享 | client/cloud.rs → Cloud/Vault HTTP；engine RPC → cloud_client.rs / cloud_accounts.rs | 客户端商业 HTTP 请求拒绝；生产 CloudClient 不创建目标；RPC 在转发前拒绝商业方法及 cloud 目标 |
| Cloud Provider 登录 | client/provider_login.rs → OAuth 回调 → put_credential → Vault | 移除 OAuth/Vault 流程，API 返回不支持；引导到本机 Provider 登录 |
| 本机 Provider 登录 | engine/agent_accounts.rs → PreviewService callback_routes | 保留，禁止误删 |
| MCP 本机配置/登录 | engine/mcp_servers → LocalStore/OAuth/stdio/HTTP | 保留，链接 profile 内仍为本机配置 |
| MCP 同步凭据 | McpServers::new/attach_auth → VaultClient | 不实例化、不附加 Vault；不把秘密转换为明文同步 |
| 远程网页预览 | WATCH_PREVIEWS → catalog；PreviewService scanner/proxy；LocalConnector 网页端口；signaling catalog | 拒绝 RPC，移除启动扫描及代理、拒绝网页流；不发布或接受网页目录 |
| 终端与 Provider 回调的设备直连 | PreviewService serve_streams/callback_routes → peer/mux/signaling | 保留。共享信令不能整段删除，否则终端和远端 Provider 登录损坏 |
| 本机 Git/GitHub CLI | engine/source_control.rs / GitHubCli | 保留，本机 source_control/GitHubCli 原调用不变；LIST_CLOUD_BRANCHES 原本访问 Vault，随商业路径禁用 |
| 插件、模板、会话、文件 | 原 engine RPC/本机存储 | 保留 |
| Workflows、CloudAccount/CloudIndex 服务端 | edge 路由与后台任务 | 由 edge 切片处理，不能只隐藏桌面按钮 |

## 凭据边界

MCP 的 LocalStore 保存在当前 Piton profile 的本机文件中，链接不自动上传这些配置。旧 Vault 代码可暂时保留为不被生产构造器创建的兼容类型和测试夹具；生产入口不能借此重新启用 Vault。Provider 本机账户仍由 AgentAccounts 管理，不复用 Cloud Provider 登录流程。

## 实施与验证

源头实现已完成：生产 CloudClient 不建立商业目标；client 商业 HTTP 入口拒绝；旧 Cloud Provider OAuth 流程移除；RPC 在转发前拒绝商业能力、云目标和网页预览；生产 MCP 不创建 Vault 客户端；PreviewService 不启动网页代理与扫描，并拒绝网页流。共享 peer 信令保留，仅传空 catalog 和 peer 协商。

新增回归覆盖生产商业客户端拒绝、链接 profile MCP 本机保存与重开、终端流/Provider 回调保持与网页流拒绝、引擎 RPC 拒绝发生在转发前。插件回归覆盖 local/linked 启动后的本机签名、篡改检测、第三方作者不提升信任和模板创建/签名导出。

`git diff --check`（本切片文件）通过。`cargo check -p zeron-preview -p zeron-engine -p zeron-client --offline` 未能进入编译：缺少 `bincode v1.3.3`；Preview 定向测试等待共享 Cargo 缓存锁后主动让位于统一构建队列，不能写为已通过。最终测试由构建队列统一执行。真实双设备终端、Provider OAuth、MCP 与打包回归尚未执行。

## 插件与模板

`Auth::new_piton` 不启用 WorkOS。本地 profile 不创建线上 KeyDirectory；链接 profile 只向已验证自有 endpoint 的 `/plugin-keys` 注册本机设备公钥，服务端验证注册 proof 并为设备连接验证 `callerProof` 后才附加 `fromDevice`。这保留了原本跨设备插件审查的可信调用来源边界；无已认证设备来源的远端审批仍拒绝。

注册记录和作者缓存的 account 标识取自完整链接身份的 profile_id（包含 endpoint/服务器/空间），不同自托管服务器即使发出相同 userId 也不会复用注册状态。

本机 Ed25519 私钥仍保存在 Piton 自有数据目录，不上传。目录只登记公钥与撤销状态，不伪造公开作者：返回 `verified:false`、无 username 的空间内其他设备公钥继续显示未知作者，包签名/文件摘要验证和原明确许可流程保持不变。本机签名校验成功且公钥匹配本机才识别为“你”。新增回归检查 local 无目录、linked 有目录并注册、本机篡改检测、空间公钥不提升作者信任、无设备身份拒绝 review 与已认证设备可取得绑定 review；真实双设备端到端审批仍待联测。
