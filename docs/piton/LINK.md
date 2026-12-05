# Piton 链接核心

## 调用链和边界

桌面设置 → `piton_link::verify(endpoint, key)` → HTTPS `GET /link/identity`，Authorization Bearer → 服务端稳定身份 → `LinkConfig::save(data_dir, key)` → 等待运行任务/终端安全退出后重启 engine。断开调用 `piton_link::disconnect(data_dir)`，同样只能在 engine 安全停止后切换 profile。链接动作不调用 LocalImporter。

Engine 启动 → `Engine::build_auth` 读取 link.json → `initial_workspace_scope` 固定 Local/Synced → `resolve_profile` → `EngineProfile::linked` → 原有 DocsStore、Registry、DeviceRoom、ChatRoom、RPC 传输。Provider OAuth 与本机终端回调保留。

- 契约：`{protocolVersion:1, serverId, spaceId, identity:{orgId,userId}}`。服务端必须持久化身份；随机密钥只作加入资格，不派生任何身份。空间内共用 userId 以复用原 per-user room 权限。
- 域名规范化为 HTTPS origin；拒绝用户名/密码、路径、query、fragment、非 TLS，HTTP 重定向不跟随。显式 `PITON_LINK_ALLOW_LOOPBACK_HTTP=1` 仅 debug build 可启用字面 loopback 的隔离开发 HTTP。
- `link.json` 只存 endpoint 和上述身份；Keychain service 为 `app.piton.link`，account 按规范数据根及稳定profile标识哈希，开发/正式互相隔离。无明文密钥 fallback，非 macOS 保存返回不支持。
- 同一 endpoint/server/space/org/user 哈希到同一 `profiles/linked/<sha256>`；不同 endpoint 即使服务端复用相同 ID 也隔离。密钥轮换不影响路径。local 仍为 `profiles/local`，device-id 仍为数据根的持久随机 ID。
- 已保存链接离线启动仍打开原 synced profile。Keychain 缺失/锁定或撤销凭据导致网络不可用，不回落本地或新建身份。损坏 link.json 启动报错，不静默切换 profile。删除链接配置后下次启动回到原本地 profile。
- 旧账户导入标记仅按 org/user 分区，不能在 linked profile 复用；linked 的显式导入标记保存到其 server 隔离的 profile 根，附件读根授权仅查询该标记。原 LocalImporter 手动入口与来源保留，不自动执行。

## 验证

核心单元测试使用内存安全存储替身及本地 HTTP 测试服务；不接触用户 Keychain 或任何 Zeron 目录。真实 Keychain 授权、完整 engine 构建及双设备测试结果在实施完成后另行记录。

## 已执行结果（2026-12-06）

- `cargo test -p piton-link --offline`：8 个核心测试通过，真实 Keychain 测试默认忽略。
- `cargo test -p piton-link --offline macos_keychain_round_trip_and_disconnect -- --ignored`：通过。仅在随机临时数据根对应的 Keychain account 写入随机测试值，验证读回与断开删除，并确认条目已不存在。没有访问任何 Zeron Keychain 项。
- `cargo test -p zeron-engine --test piton_link --offline`：首次尝试因本机未缓存 `bincode 1.3.3` 未能开始，已交统一构建队列下载依赖后执行；此处不声称 engine 生命周期测试已通过。
- 服务端密钥配置在 workerd 启动时载入；轮换/撤销须重启 workerd，重启关闭已有 WebSocket。客户端新连接最多缓存已验证凭据 60 秒，但每次服务端认证仍拒绝撤销密钥。不是服务端动态热轮换。

`disconnect` 先原子移开非敏感配置，再删除 Keychain 条目；Keychain 拒绝时恢复原配置。成功后清理 metadata tombstone。CLI 的旧 `login` 不再启动 WorkOS，提示设置中的“链接”；`logout` 在 engine 独占锁保护下断开链接，`status` 展示保存身份但不谎称网络已在线。

损坏配置恢复：`LinkConfig::load` 区分内容/协议校验失败 (`InvalidConfiguration`) 与文件 I/O 失败 (`Configuration`)。断开遇到前者时，将 `link.json` 原子归档为 `link.invalid.<uuid>.json` 后选回 Local，不猜测或操作任何未知 Keychain 项；后者仍报错并保持原文件。调用者必须已安全停止 engine 并持有其独占锁，恢复不热切换任何运行中的存储。

## Keychain 跨可执行文件访问（2026-12-06 追加）

初版同一个 Rust 测试可执行文件的 Keychain 回环通过，不等于 UI→helper 共享权限验证。进一步诊断发现用户 login Keychain 已锁定（`SecKeychainGetStatus` flags=2），跨 exe 读的 -25293 不能单独归因为 ACL。已向主流程报告，真实 login Keychain 的集成验证须用户解锁后继续，不绕过锁。

现实现通过 `SecAccessCreate` 为新条目建立明确且非空的可信程序列表：正式 `Piton.app/Contents/MacOS/piton` 与同目录 `Piton Engine`；检查普通可执行文件并拒绝 symlink，使用 Security framework 绑定程序身份，不使用 allow-all ACL。开发 build 可通过 `PITON_LINK_ENGINE_EXECUTABLE` 指定本 checkout target 目录中的 `piton-engine`，其他文件名或仓库外路径拒绝。账户前缀升级为 `v2:`，初版开发条目不会作为 fallback 读取；需重新输入密钥建立新条目。

轮换只更新密钥，不重置 ACL。ad-hoc 二进制重建后代码身份可能改变，需要断开重建条目；正式稳定签名身份及升级后的 ACL 行为仍需签名包回归，不能以路径检查代替发布签名验证。所有 SecItem 请求包含 `kSecUseAuthenticationUIFail`。隔离实测发现经典 Keychain 的 ACL prompt 忽略该选项及 `LAContext.interactionNotAllowed`，因此原生 Keychain 调用集中到唯一串行 `piton-keychain` 工作线程，调用前保存并禁用本进程交互设置，返回前 RAII 恢复原值。当前仓库其他 Provider Keychain 调用均在独立 CLI 子进程，不受该进程设置影响；将来新增进程内原生 Keychain API 必须接入同一串行机制，不能并发绕过。

隔离 Swift 验证已执行：独立临时 Keychain，密码及测试 key 仅内存/stdin；显式授权的第二个程序在创建和轮换后读取成功，未授权程序均返回 -25293；最后 `SecKeychainDelete` 成功。未调用设置默认 Keychain 或 search list 的接口，未解锁用户 login Keychain。Rust 对应访问名单单测及集成编译由统一队列运行。

debug-only `PITON_LINK_TEST_KEYCHAIN` 允许集成夹具选择系统临时目录内已创建、已解锁的 `piton-test.keychain-db`。库只显式选择该 Keychain，不创建、解锁或修改默认配置；release 忽略此变量。此测试机制不能冒充正式 login Keychain 的双进程验收。

正式构建禁止开发 bearer：`Auth::new_piton` 在 `debug_assertions=false` 且收到非空 `PITON_EDGE_TOKEN` 时立即记录通用 startup error，清空临时开发身份，不加载链接身份也不解析/创建 profile；错误引导移除变量并使用设置中的“链接”，不回显凭据。debug 旧协议夹具仍允许显式开发身份。`scripts/test-piton-release-auth.py <release piton-engine>` 使用一次性随机测试 bearer、隔离数据目录验证失败、无凭据回显及无 profile 创建，密钥仅通过子进程环境传递，不进入命令行或文件。
