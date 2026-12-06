# 首次 Linux 云端部署

2026-12-06 已完成首次实际部署及公网验证，可以开始云端试用；这不等于全部首期验收或容量验证已完成。

## 入口与安装

- 客户端「链接」填写 `https://dcdyouget.top:40014`，使用独立加入密钥。管理页为同一入口的 `/admin`，使用另一份管理密钥；两者不能互换。
- 现有 Caddy 提供 TCP 40014 的 TLS，转发到仅 loopback 监听的 `127.0.0.1:28740`。macOS 正式 IPC 仍为本机 28654，与云端端口无关。
- 使用独立 `piton` 系统用户、`piton.service` 和日志 namespace，服务已启用开机启动。当前运行目录为 `/opt/piton/releases/20261206-a0c3b2cf23ae`，`/opt/piton/edge` 指向该版本。
- `/var/lib/piton` 为 0700，身份与两份密钥文件均为 0600、由 piton 用户拥有。没有重用 Zeron 的身份或目录；SSH 登录密码没有写入部署脚本、配置或交接文件。
- 云端包固定源码：`3d05a0808cadb9e1bfb14c04ee3eb0d85a7f4ef0`。运行时 Node 20.20.2、workerd 1.20260801.1，服务端只安装运行依赖，不编译 Rust/macOS。
- 运行包 `edge/dist/piton-edge-runtime.tar.gz` 为 60,044 字节，SHA-256 `a0c3b2cf23ae7f51bd8d0ea1ff5c093eefd45eb3a185b6d28f5d38aa666e8001`。包内 10 个白名单文件，不含身份、密钥、数据库、macOS AppleDouble 或扩展属性。

私有服务器连接资料、密钥位置与部署过程证据保存在忽略 Git 的 `.local/deploy-40014/`，不复制密钥内容到此文档。

## 实际验证

- 公网 HTTPS 证书校验与 `/health` 通过；未认证和错误加入密钥返回 401，加入/管理密钥双向权限隔离通过，身份重复读取一致。
- 公网 WSS 拒绝缺失或错误凭据；正确凭据完成 registry `hello/state/probe/probe-ok` 和正常 1000 关闭，未留下临时设备行或 presence。证据 `verify-cloud-result.json`。
- 打包好的 macOS 正式 `Piton Engine`（build `00be3228acd9.1796530069`）通过隔离数据根、私有文件凭据和独立 IPC 两次连接真实 Linux 云端。两次均为 synced，云端管理接口确认 hostConnected，重启后设备/空间/profile 身份不变。用户实际 `.piton` 数据和当前本地工作区没有切换。
- 上述 fixture 两次通过 `StopEngine {onlyIfIdle:true}` 停机；本地 Link 配置、凭据与临时数据已清理，所有测试进程退出。远端只对本次生成且核对过所有权的设备行发送一次合法 delete，管理列表不再显示；同步协议保留正常 tombstone，没有删除其他设备、聊天或附件。证据 `release-engine-fixture-SL3haw/result.json`。
- 停止云端 Piton 后备份整个状态目录，再启动：稳定身份指纹、registry sequence、已删除测试设备的 tombstone 均保持，管理列表为空。证据 `cloud-persistence-result.json`。
- 主站、博客、阅读站共 5 项 HTTP/HTTPS 检查的状态码、完整 Location、响应体长度和 SHA-256 与部署前逐值一致；Caddy 仅 reload，主 PID 未变；reader 容器没有重启。证据 `existing-sites-after.json`。

资源限制实际生效：MemoryHigh 256 MiB、MemoryMax 384 MiB、CPUQuota 75%、TasksMax 128。轻量验证期间 cgroup 内存快照约 18–26 MiB，最终服务 active/running、自动重启计数 0。这些是低负载观察，不是并发或容量承诺。

## 部署中发现并修复的问题

1. 初次 Linux 安装时，严格 umask 与安装目录改为 root 所有后，node_modules 缺少 piton 组的读取/遍历权限，workerd 无法执行。修正为 root:piton、组可读取/遍历但不可写后恢复；用户数据目录仍保持 0700。
2. 复用同一域名的另一 HTTPS 端口时，为保留主站 HTTP 跳转，增加显式 80→443 路由。首次 `permanent` 实际产生 301，独立检查发现后改为显式 308，并复核所有原站点结果一致。原配置的全部内容保留。
3. 公网 WSS 正常关闭出现 1006。SSH 隧道直连同样复现，排除 Caddy；相同固定 workerd 的本地对照证明空 close handler 不完成握手。Registry/Chat/Device/Preview（Peer 继承）现显式回应合法 Close 帧，并保留通知/presence 清理。真实回归先失败后通过，涵盖 1000、应用码、空 Close 帧、中文 reason 和断连通知。
4. 管理状态原先包含逻辑删除的设备。现在仅管理列表过滤 deleted，registry tombstone 语义不变；独立真实回归覆盖创建、删除、tombstone 和未删除离线设备。

最终 `npm run typecheck` 与完整 `npm run test:self-hosted` 9/9 通过。没有升级 workerd 或更改兼容日期来绕过故障。

## 备份与回滚

- Caddy 部署前备份：`/root/piton-deploy-20261206/Caddyfile.before-40014`。
- 关闭修复更新前完整状态备份：`/var/backups/piton/before-20261206-a0c3b2cf23ae.tar.gz`。
- 当前首次就绪状态备份：`/var/backups/piton/initial-ready-20261206.tar.gz`。备份目录 0700、文件 0600，包含身份及密钥，应按私有凭据处理。
- 当前 Caddyfile SHA-256：`ddc95aeffe0c3eca0a95c94083755678bc8f1385977b1a04ca30c9f98992c7d2`。撤回路由前先检查是否有后续站点改动；若有，只撤回 Piton 对应变更，不能直接覆盖为旧文件。验证配置后 reload，不停止 Caddy 或现有网站。
- 撤回 Piton 服务只停止/禁用 `piton.service`，保留数据与备份。升级回滚先停止 Piton，再切换对应运行目录和必要的整份状态备份；不要让两个 workerd 同时打开状态目录，不要重新初始化或改变稳定身份。

## 剩余验收

尚未完成两台真实 Mac 的跨机文件/终端完整联测、真实 Provider OAuth 全流程、Linux 压力/容量测试，以及 Developer ID 签名、公证、干净安装卸载。现有 macOS 包是本地 ad-hoc 签名；本次正式引擎到真实云端的验证不能代替这些项目。
