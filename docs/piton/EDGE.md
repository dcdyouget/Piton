# Piton 单机云端协议

2026-12-06 更新：已在目标 Linux 机器部署 `https://dcdyouget.top:40014` 并完成公网及正式 macOS 引擎验证。下文保留实现与操作说明；实际安装、备份、故障修复和验收边界见仓库中的 `docs/piton/DEPLOYMENT.md`，早期“未部署”描述属于当时验证范围。

## 调用链与范围

客户端启动时先选 local/synced profile；链接验证独立调用 `GET /link/identity`，成功后客户端在受控 engine 重启时选择 synced。云端不读取客户端本地历史。密钥只放 `Authorization: Bearer`，不支持 query token、开发 bearer 或 WorkOS JWT。

`edge/src/piton/index.ts` → SHA-256 密钥摘要验证 → 固定空间身份 → 原版 `forward` / `chatRoute` → SQLite Durable Objects。注册表沿用 `reg1/{orgId}/{userId}`，设备 `d2/{deviceId}`，会话 `chat2/{chatId}`，保留原版行协议、所有者检查、WebSocket 重连与 alarms。一个进程服务一个空间，该空间中的设备是可信同伴。

所有 DO namespace 的稳定 uniqueKey 包含 `SHA256(JSON.stringify([serverId,spaceId,userId]))` 与类名。更换空间/身份不能借已知 chat/device/upload ID 读取其他空间，即使复用同一磁盘目录。不同服务器另有随机 serverId。内部兼容路径和 `x-zeron-*` 头不控制产品名称、文件路径或启动身份。

| 必需对象 | 用途 |
| --- | --- |
| RegistryRoom | 设备、空间及会话索引；原版 registry 行协议 |
| DeviceRoom | 二进制远程控制中继、sidecar、持久 nudge 队列 |
| ChatRoom | chat2 行、检查点、Range 续传、relay、恢复 |
| BlobRoom | SQLite 分块存储、附件与空间私有插件公钥表，替代 R2/账户目录的必要子集 |
| PeerRoom | 终端流与 Provider OAuth 共用 peer 信令；兼容 `/preview/{org}/ws`，仅允许空 catalog，拒绝网页服务发布 |

未导出 SessionRoom、商业云对象、UserDirectory、Workflows；无 WorkOS、公开卡片、Vault、计费、官方安装/发布或远程网页代理路由。旧实现源码留作上游参考/回归，默认入口、构建与 Wrangler 配置均已切到 Piton，`npm run deploy` 拒绝自动发布。保留 MIT 和上游来源。

## 身份及认证契约

认证成功的 `GET /link/identity` 返回：

```json
{"protocolVersion":1,"serverId":"stable-server-id","spaceId":"stable-space-id","identity":{"userId":"stable-trusted-peers-id","orgId":"stable-space-id"}}
```

以上是格式示例，不是默认身份或密钥。ID 均为 1–128 个字母、数字、下划线或连字符。初始化分别随机生成 serverId、spaceId、userId；orgId 等于 spaceId。密钥不参与 ID 或数据路径派生。客户端按 endpoint 和整个稳定身份隔离 profile，不接受静默身份变更。云端只有同空间可信同伴身份，不新建账户系统。

初始化生成独立 `link-key` 与 `admin-key` 私有文件（0600），运行配置仅包含 SHA-256 摘要。加入密钥不可访问管理数据，管理密钥不可加入同步；身份响应不包含任何摘要。服务器只使用高熵随机密钥，不能换成短口令。发放完成后可从运行机移走明文 key 文件；服务只需 identity.json。禁止把密钥放进命令参数、URL、日志或 Git。客户端链接密钥按用户决定保存到 Piton 自有数据根内的私有 JSON 文件；不依赖 Keychain。

密钥配置在进程启动时加载。`self-hosted:rotate-key` 只更新摘要和私有 key 文件，**重启服务后才完成撤销**，同时切断既有 WebSocket；不提供误导性的热撤销承诺。客户端随后用新密钥重连，所有空间与会话身份不变。

## 附件、限流和管理

附件沿用原 `attachment-blobs.ts` 的 user/chat/upload 命名与访问边界；最大 32 MiB，默认每空间 1 GiB / 500 个待取附件。BlobRoom 在 SQLite 事务内再次核对额度，避免并发上传越额；校验 SHA-256、分块存储、元数据、HEAD、GET、DELETE、列表及条件 etag 写。工具 sidecar 保留原单调 revision/CAS 语义。Chat/Registry 自备备份继续写入同一个私有 BlobRoom；外层离线备份覆盖全部 SQLite。

公开 `/health` 只返回配置有效性/服务名/协议版本。`/admin` 是不含数据的管理壳，输入管理密钥后请求 `/admin/status`，显示有限数量设备及实际 hostConnected 状态；浏览器不持久保存密钥。管理接口不接受加入密钥。

无效认证每来源每分钟最多 120 次，之后 429；记录在有限容量内存表中，重启重置。Caddy 必须覆盖 `X-Real-IP`，直接 workerd 仅监听 loopback。原 Chat/Registry/Peer 的帧大小、写入与消息预算仍有效。这是单机基础限流，不声称提供完整抗 DDoS。

`POST /admin/cleanup`（管理密钥）每次最多删除 1,000 个超过 30 天的待取附件，返回 removed、retentionDays、morePossible；不会删除会话、检查点、工具 sidecar 或备份。客户端正常取走后仍用 DELETE 清理。没有自动删除历史的 cron。DO 原有 alarms 继续负责其自身维护和 nudge；提供独立 journald namespace 示例（64 MiB/7 天），只作用于 Piton 日志；先确认目标 systemd 支持 LogNamespace，再安装 `journald-piton.conf`，不改其他服务日志策略。管理清理属于显式运维动作，应先检查是否仍有离线设备等待旧附件。

插件保留受加入密钥保护的 `/plugin-keys` 注册/列表和 `/plugin-keys/{key}` 查询/撤销。只保存 Ed25519 公钥、固定 deviceId、指纹和撤销时间，不保存私钥或 Provider 凭据。注册需 `piton-plugin-key:v1:` 持钥签名；每空间每日最多 20 个新公钥；同公钥不可改绑设备，撤销后不可复活。返回 `mine:true, username:null, verified:false`，不会伪造公开作者认证。设备连接仅在五分钟时间窗、目标/连接绑定签名与空间公钥绑定均有效时附带原协议 fromDevice；无效/撤销证明不会变成 verified peer，原插件审批安全边界由客户端继续执行。

## 本机与 Linux 启动

源码开发环境：

```sh
cd edge
npm ci
npm run typecheck
npm run self-hosted:init -- --state-dir /absolute/private/piton-state
npm run self-hosted:start -- --state-dir /absolute/private/piton-state --port 28740
```

初始化不覆盖已有 identity.json，不打印密钥。默认状态目录仅为 `edge/.piton-server/`，已忽略 Git；部署使用独立 `/var/lib/piton`。状态目录包含 identity.json、私有初始 key 文件、生成的 workerd.capnp/worker.js 和 sqlite/。SQLite namespace 不能改名；不要用旧 Zeron 目录或配置。workerd 仅绑定 `127.0.0.1:28740`，外部通过 Caddy TLS。

锁定运行时为 npm `workerd@1.20260801.1`。使用该版本明确支持的 Cap'n Proto `enableSql`、`durableObjectStorage.localDisk`，不依赖新近实验性的分布式集群、R2/D1 模拟或 Workflows。

制作无需在服务器编译的独立包：

```sh
npm run self-hosted:package
# 输出 edge/dist/piton-edge-runtime.tar.gz
```

包内只含预编译 Worker、启动/运维文件、README 与仅依赖固定 workerd 版本的 npm lockfile，不包含身份、密钥、数据库或 macOS node_modules。Linux 机器解压后运行 `npm ci --omit=dev`，按目标 Linux 架构安装 workerd 二进制（Node.js >=20.20.2）；这一步需要 npm 下载网络。用 `npm run init -- --state-dir /var/lib/piton` 初始化一次，`npm start -- --state-dir /var/lib/piton --port 28740` 运行预编译包。

`edge/self-hosted/piton.service` 作为非 root 独立用户 piton 运行，安装目录示例 `/opt/piton/edge`，持久目录 `/var/lib/piton`。`Caddyfile.example` 是向**现有 Caddy 配置追加独立端口站点块**的示例，不替换现有 Caddyfile，也不启动另一个争用 80/443 的 Caddy 实例。外部 HTTPS 端口可以是 `40014`，内部仍使用 `127.0.0.1:28740`；不要为了外部端口修改 workerd 监听地址或 Caddy 全局 `http_port` / `https_port`。合并配置后先 `caddy validate`，再由运维安全 reload，并确认主站内容及原 HTTP 重定向仍指向预期地址。systemd/Caddy 文件只已生成供审查，尚未在目标 Linux 服务器安装或验证 TLS。

例如，已有主域名 `dcdyouget.top` 由同一 Caddy 在 80/443 提供网站及 TLS 时，可以追加以下片段，保留原主站块与全局选项。通用模板中的 `example.com` 替换为该域名即可，无须另建子域名：

```caddyfile
https://dcdyouget.top:40014 {
  reverse_proxy 127.0.0.1:28740 {
    header_up X-Real-IP {remote_host}
  }
  header {
    X-Content-Type-Options nosniff
    Referrer-Policy no-referrer
  }
}
```

客户端填写 `https://dcdyouget.top:40014`，不附加路径或密钥；公开检查地址为 `https://dcdyouget.top:40014/health`。Link 的 endpoint 规范化保留非默认端口，身份验证在该 origin 下请求 `/link/identity`；同步 WebSocket 只把 `https` 换成 `wss`，继续使用 `40014`。同域不同端口是不同 origin，已有 endpoint 的端口变更也会改变客户端 profile 隔离标识。

部署前确认该域名的 A/AAAA 指向预期入口，40014 未被其他进程占用，并允许外部 TCP 40014 到达 Caddy；不对公网开放 28740。已有域名若经过 CDN/代理，还需确认它允许该端口转发。**服务端口与证书验证端口独立**：HTTPS 可以在 40014 提供服务，但 ACME HTTP-01 仍从公网 80 验证，TLS-ALPN-01 仍从公网 443 验证；DNS challenge 是另一种已配置时可用的方式。保留现有 Caddy 的证书存储、TLS 策略及续期路径，让同域证书用于新监听端口。只开放 40014 并不保证证书能签发或续期。片段不设置 HSTS，因为同域 HSTS 会影响其他端口，应由主站统一管理。

服务单元使用原型起始限制：`MemoryHigh=256M`、`MemoryMax=384M`、`TasksMax=128`、`CPUQuota=75%`、`LimitNOFILE=8192`。这些仅作用于 Piton 服务及其子进程，不修改系统全局配置或现有网站。预检约 714 MiB 可用内存只是当时观测，部署前必须重新检查。这些限制尚未在 Linux 实测：MemoryHigh 和 CPUQuota 主要触发回收/限速；若达到内存硬上限并发生 OOM，`OOMPolicy=kill` 终止整个 Piton 服务组，`Restart=on-failure` 尝试重启，连接会中断。需要观察 `systemctl status piton`、`journalctl -u piton` 及独立日志 namespace 中的 OOM/重启记录，核对实际内存、CPU、任务和文件描述符使用；持续超限可能导致重启循环或触发 systemd 启动速率限制，不能把自动重启视为容量保障。

早先拟用 `piton.dcdyouget.top`，交接预检时该子域名没有 A 记录；这不阻碍使用已有主域名加独立端口的方案。目标示例为 `https://dcdyouget.top:40014`，部署前仍需重新确认主域名解析、端口、已有 Caddy 配置与证书条件。本节配置准备未连接或修改目标服务器；远端检查与实际部署状态应以当次执行记录为准。

轮换加入密钥（默认撤销全部旧加入密钥），或管理密钥：

```sh
npm run self-hosted:rotate-key -- --state-dir /var/lib/piton
npm run self-hosted:rotate-key -- --state-dir /var/lib/piton --admin
# 分发新私有文件后，systemctl restart piton 使撤销生效
```

独立包中的同名脚本为 `npm run rotate-key`。多密钥过渡可在私有 identity.json 的摘要列表中配置，最多八个；加入摘要与管理摘要不得重叠。不要重新初始化来轮换密钥。

## 备份、恢复、升级与回滚

备份前停止独立 Piton 服务；确认进程退出后复制**整个** `/var/lib/piton`（包括 SQLite 的 WAL/SHM 和 identity.json）到受保护、带时间戳的备份目录，另存所用运行包及版本。不要在线只拷贝 `.sqlite` 文件，也不要排除身份配置。备份含敏感会话，应限制访问；明文 key 文件若仍存在也会在备份中。

恢复时停止服务，把备份恢复到一个新的私有目录，保留权限，以该目录启动；先本机检查 health、带管理认证的状态和已有会话/附件，再切换独立反代。恢复必须保持 identity.json 的 serverId/spaceId/userId；若恢复旧密钥摘要，先离线换成当前授权摘要，避免意外恢复已撤销凭据。

升级前离线备份并保留旧运行包。将新包解压到新版本目录，目标平台 `npm ci`，确认端口/目录及身份不变后切换 systemd 的路径并启动。失败时停止新版本，再恢复旧包与对应整份状态备份；不要让两个 workerd 同时打开同一 sqlite/ 目录。workerd 的 localDisk schema 在该版本标为实验性，升级运行时必须先在备份副本上验证，不能承诺跨版本无条件降级。

## 已实际验证与未完成项

在 macOS 本机真实 standalone workerd + SQLite（非 Cloudflare 部署）执行：

- 错误密钥/开发 bearer/未认证请求拒绝；HTTP 及 WS upgrade 认证；query token 拒绝。
- 固定身份返回；加入密钥不能读管理状态，管理页认证；配置格式失败关闭。
- registry WS 注册、关闭重连、其他设备读取；DeviceRoom 二进制双向中继、ping/pong、sidecar。
- chat2 WS hello、持久行、检查点与 Range 续传。
- 2,000,001 字节附件跨 SQLite 分块、SHA-256、HEAD/GET/DELETE、错误 checksum 拒绝、不同 chat 隔离；工具 sidecar 单调 revision。
- SIGKILL 后新进程恢复 registry seq、chat head/行、sidecar、附件；离线 nudge 恢复投递。
- 整目录离线复制到新位置后恢复；密钥轮换旧 key 拒绝且身份/数据保留。
- 同 server/user 改 space 后旧附件/设备不可见、会话为空；恢复原 space 后原附件恢复。
- 终端/OAuth peer 信令可转发，非空网页 catalog 被断开。
- 插件公钥签名注册、重复改绑拒绝、跨空间隔离和重启持久；有效 callerProof 附带 fromDevice，伪造连接签名及撤销密钥不附带；未返回虚假作者 Verified。
- 30 天附件清理只删过期附件、保留新附件和工具数据；错误认证超过预算返回 429，正确密钥仍能使用。
- 独立包已在本机解压，重新 npm ci（仅 workerd），初始化私有状态，以预编译 bundle 启动并通过 health。另用固定 Node v20.20.2 重做安装、初始化、启动、identity、独立管理认证和密钥轮换验证全部通过；没有改变系统 Node。目标服务器已有 Node20 可沿用，不需全局升级。这些仍非 Linux 验证。

单机多连接模拟不等于两台 macOS 设备联测，也不等于真实 Provider OAuth、终端端到端或 Linux 生产容量验收。尚未部署服务器、安装 systemd、申请/验证 TLS、测量目标 2 核服务器负载；持久 alarms 已随 nudge/原 DO 回归覆盖，但跨版本迁移未验证。空闲单进程在本机曾观测约 24 MiB RSS、0% CPU，仅供开发参考，不代表 Linux 负载容量。

开发测试运行在 Node24；其中离线清理回归使用 `node:sqlite`，需要 Node22+，不属于生产运行包依赖。验证命令：`npm run test:self-hosted`、`npm run test:unit`、`npm run typecheck`；另执行原版保留能力的 attachment/chat-relay/registry/device-nudges/preview workerd 回归。具体通过数由本次交接报告列出，不把未跑的完整历史测试写为通过。

## 官方依据

- [workerd 官方仓库](https://github.com/cloudflare/workerd)
- [配置 schema](https://github.com/cloudflare/workerd/blob/main/src/workerd/server/workerd.capnp)
- [SQLite Durable Object 存储](https://developers.cloudflare.com/durable-objects/api/sqlite-storage-api/)
- [systemd 服务资源控制](https://www.freedesktop.org/software/systemd/man/latest/systemd.resource-control.html)
- [systemd 服务重启与 OOM 策略](https://www.freedesktop.org/software/systemd/man/latest/systemd.service.html)
- [Caddy 自动 HTTPS 与 ACME 验证端口](https://caddyserver.com/docs/automatic-https)
- [Caddy 站点地址与非标准 HTTPS 端口](https://caddyserver.com/docs/caddyfile/concepts#addresses)

实现时已查阅官方资料，并以锁文件中实际运行时 schema 为准。
