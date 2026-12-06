# Piton 链接核心

## 调用链和边界

桌面设置 → `piton_link::verify(endpoint, key)` → HTTPS `GET /link/identity`，Authorization Bearer → 服务端稳定身份 → 拒绝忙碌切换，安全停止 engine 并取得独占锁 → `LinkConfig::save(data_dir, key)` → 重启 engine。断开调用 `piton_link::disconnect(data_dir)`，同样只能在 engine 安全停止后切换 profile。链接动作不调用 LocalImporter。

Engine 启动 → `Engine::build_auth` 读取 link.json → `initial_workspace_scope` 固定 Local/Synced → `resolve_profile` → `EngineProfile::linked` → 原有 DocsStore、Registry、DeviceRoom、ChatRoom、RPC 传输。Provider OAuth 与本机终端回调保留。

- 契约：`{protocolVersion:1, serverId, spaceId, identity:{orgId,userId}}`。服务端必须持久化身份；随机密钥只作加入资格，不派生任何身份。空间内共用 userId 以复用原 per-user room 权限。
- 域名规范化为 HTTPS origin；拒绝用户名/密码、路径、query、fragment、非 TLS，HTTP 重定向不跟随。显式 `PITON_LINK_ALLOW_LOOPBACK_HTTP=1` 仅 debug build 可启用字面 loopback 的隔离开发 HTTP。
- `link.json` 只存 endpoint 和上述身份；链接密钥单独保存到数据根内的 `link-credentials/<hash>.json` 私有文件（内容为 `{"key":"…"}`），文件名由规范数据根与稳定 profile 的账户标识哈希生成，按数据根及 profile 隔离，目录权限 0700、文件权限 0600。正式和开发数据根独立，不读写 Keychain。
- 同一 endpoint/server/space/org/user 哈希到同一 `profiles/linked/<sha256>`；不同 endpoint 即使服务端复用相同 ID 也隔离。密钥轮换不影响路径。local 仍为 `profiles/local`，device-id 仍为数据根的持久随机 ID。
- 已保存链接离线启动仍打开原 synced profile。凭据文件缺失、无法读取或密钥被撤销时网络不可用，不回落本地或新建身份。损坏 link.json 启动报错，不静默切换 profile。删除链接配置后下次启动回到原本地 profile。
- 旧账户导入标记仅按 org/user 分区，不能在 linked profile 复用；linked 的显式导入标记保存到其 server 隔离的 profile 根，附件读根授权仅查询该标记。原 LocalImporter 手动入口与来源保留，不自动执行。

## 原版方式与本次变更（2026-12-06）

按用户要求取消链接 Keychain。已核对上游基线 `7ff659a123caef9a19a737b3aa3e34ba5dbab7ab` 的 `crates/engine/src/auth.rs`：`StoredSession` 包含 refresh token、用户及组织信息，`session_file()` 选择 `<data_dir>/session.json`；`write_private()` 在 Unix/macOS 上创建并设置 0600 文件。它使用未加密的本地 JSON，短期 access token 保存在内存中；这条桌面产品认证路径不使用 Keychain。Provider 自己的原生登录凭据是另一条路径，继续保留。

Piton 沿用本地私有 JSON 文件方式保存自有服务器链接密钥，不复用 WorkOS 的 session 格式，也不读取原 Zeron 的 session 文件。凭据目录位于 Piton 数据根中，不属于任何同步 profile；凭据不进入 URL、日志、错误、普通配置或 Git。更新通过同目录临时文件和原子 rename，文件内容不作为身份或 profile 主键。

此前 Keychain 版的 `link.json` 和历史仍有效，但新版本不读取或自动迁移旧 Keychain 条目。缺少本地凭据文件时提示在“链接”设置重新输入密钥；不自动打开本地 profile，也不删除旧历史。Keychain 解锁、ACL 或代码签名身份不再是链接凭据读取的条件。

## 生命周期与失败处理

`save` 必须在 engine 安全停止并持有独占锁后执行；先暂存非敏感配置，再写入凭据。配置提交失败时恢复原凭据，避免选中未成功保存的链接。

`disconnect` 先原子移开非敏感配置，再删除对应凭据文件；删除失败时恢复原配置。成功后清理 metadata tombstone。CLI 的旧 `login` 不再启动 WorkOS，提示设置中的“链接”；`logout` 在 engine 独占锁保护下断开链接，`status` 展示保存身份但不谎称网络已在线。

损坏配置恢复：`LinkConfig::load` 区分内容/协议校验失败 (`InvalidConfiguration`) 与文件 I/O 失败 (`Configuration`)。断开遇到前者时，将 `link.json` 原子归档为 `link.invalid.<uuid>.json` 后选回 Local，不猜测或删除未知凭据；后者仍报错并保持原文件。调用者必须已安全停止 engine 并持有其独占锁，恢复不热切换任何运行中的存储。

服务端密钥配置在 workerd 启动时载入；轮换/撤销须重启 workerd，重启关闭已有 WebSocket。客户端新连接最多缓存已验证凭据 60 秒，但每次服务端认证仍拒绝撤销密钥。不是服务端动态热轮换。

## 验证边界

核心测试使用临时数据根、真实私有凭据文件、内存故障替身及本地 HTTP 服务。双 engine/workerd 集成测试读写真实本地凭据，检查跨进程重启读取、权限、换钥、断开清理及日志无密钥；执行结果见 E2E.md 和 BUILD.md。

此前 Keychain 版的临时钥匙串、ACL 和双进程测试仅为历史实现记录（见 Git 历史及 E2E.md 旧轮次），不代表当前文件存储版本的验收。当前测试不操作用户钥匙串或 Zeron 目录。

正式构建禁止开发 bearer：`Auth::new_piton` 在 `debug_assertions=false` 且收到非空 `PITON_EDGE_TOKEN` 时立即记录通用 startup error，清空临时开发身份，不加载链接身份也不解析/创建 profile；错误引导移除变量并使用设置中的“链接”，不回显凭据。debug 旧协议夹具仍允许显式开发身份。`scripts/test-piton-release-auth.py <release piton-engine>` 使用一次性随机测试 bearer、隔离数据目录验证失败、无凭据回显及无 profile 创建，密钥仅通过子进程环境传递，不进入命令行或文件。
