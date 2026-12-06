# Piton engine + workerd 回归

此项为 **同一台 macOS 上两个隔离 engine 实例**的真实传输回归，不是两台设备联测，也不替代桌面 UI、正式 TLS 或外部 Provider 的验收。

## 运行方法

在当前 checkout 先安装 edge 的锁定依赖并构建 debug 二进制，再运行：

```sh
cargo build --locked -p zeron --bin piton-engine
cargo build --locked -p piton-link --example probe
node scripts/test-piton-e2e.mjs
```

脚本不自行运行 Cargo，便于与统一构建队列串行安排。仅 debug 构建通过 `PITON_LINK_ALLOW_LOOPBACK_HTTP=1` 使用 `127.0.0.1` 的临时 HTTP 端口；不放宽正式构建的 HTTPS 限制。

## 隔离与清理

- 所有 engine、Provider fixture、Git fixture、workerd SQLite 和日志存放在当前 checkout 的 `.local/piton-e2e-<随机后缀>/`。保留 `result.json` 和日志作为运行证据；`.local/` 被 Git 忽略。
- 每个 engine 使用独立 `PITON_DATA_DIR`、随机 IPC 端口及独立 IPC token。启动环境移除继承的 `ZERON_*` 和 `PITON_*`，随后只加入本次测试配置。不连接或停止任何既有 Zeron/Piton engine。
- 使用真实 `piton-link` helper 验证服务器身份并写入各实例 `link-credentials/<hash>.json`。目录 0700、文件 0600，JSON 只含 `key`；`link.json` 保持不含密钥。probe 保存后退出，独立 engine 进程从文件读取；轮换复用同一路径。脚本不使用 Keychain、Swift helper 或测试专用凭据后端。
- 随机链接密钥经 stdin 或 Authorization header 传递，客户端仅在指定私有凭据 JSON 中落盘，不进入参数、URL 或普通链接配置。服务端初始化密钥文件读入内存后立即删除；服务端持久配置只保存摘要。
- 切换配置前调用 `StopEngine {onlyIfIdle:true}` 并等进程退出。`finally` 只清理脚本持有的子进程和每个实例的链接配置/凭据文件，断言凭据目录为空；不按进程名终止其他实例。
- Agent 行为使用内置 mock harness；不向真实 Provider 发起对话，不进行付费模型调用。

## 覆盖范围

脚本依次断言本地 mock 完整转录、profile/device ID/IPC 隔离、本地历史私有、错误密钥拒绝、真实私有文件凭据的权限/隔离/跨进程读取、设备注册表互见、空间与会话索引同步、远程文件 RPC、远程终端、远程 mock 会话转录与 idle 状态同步、workerd 重启重连、密钥撤销及轮换后稳定 profile、断开恢复原本地转录、重新链接恢复原同步历史，以及日志不泄漏密钥。

终端测试由 B 向 A 发出 `OpenTerminal`，在测试工作区执行拆分拼接的固定 marker 和 `pwd`，通过 `SubscribeTerminal` 收取真实输出，再 `CloseTerminal`。命令输入本身不包含完整 marker，避免把输入回显误判为执行结果。fixture shell 禁用个人启动文件，历史路径也在测试目录。终端打开期间还验证 `StopEngine {onlyIfIdle:true}` 返回 `link_busy` 且 A 继续响应。测试采用正常远程终端 RPC 路由，没有独立断言内部自动选择的是 direct 还是 relay。

结果以实际生成的 `result.json` 为准。尚未执行成功的步骤不能因脚本中存在对应断言就视为通过。

## 当前文件凭据版本

**2026-12-06 10:40（Asia/Shanghai）：文件凭据版完整回归通过，退出码 0，13 组断言通过。** 证据为 `.local/piton-e2e-DM8C5g/result.json`，运行 checkout 为 `a3155c318137bd840342d6b0946e6262ab052295`；产品源码为 `6596fd4df`，之后的提交仅调整测试等待时序。

- 真实 probe 将密钥写入 0700 目录内的 0600 JSON；独立真实 engine 进程读取并完成链接。普通 `link.json` 无密钥，不同数据根使用不同凭据文件名，换钥不改凭据文件名或 profile，断开后凭据目录为空。
- 原有本地完整历史、远程文件/PTY/任务同步、忙碌停止拒绝、云端重启、撤销/轮换、断开恢复本地及重新链接恢复同步历史均通过；Agent 生成仍使用 mock harness。
- 复核 `success=true`、13 项检查、`cleanedInstances=["A","B"]`、无 cleanupError；全部本轮 engine PID 已退出，两实例的 `link.json` 和凭据文件均已清理，递归日志密钥检查通过。workerd 端口为 54304，运行资源均在上述隔离目录内。
- 实际 debug engine build ID 为 `0bef8d5920f6.1796524715`。其中 Git 前缀沿用此前缓存的 build script 输出；这次 debug 构建已包含本地文件代码，并由实际文件/权限/跨进程测试验证。正式构建重新触发 build script 记录固定产品提交；具体包与 build ID 见 BUILD.md。完整 13 组测试未冒充正式 release/TLS 验收。
- 首轮 `.local/piton-e2e-Xu6kOQ/` 在 9 项通过后因仍有在途 RPC，`StopEngine` 正确返回 `link_busy`。两实例已清理。测试脚本在关闭阶段加入最多 15 秒的 busy 重试，再次运行全部通过；产品安全停止门禁未改变。

`node --check scripts/test-piton-e2e.mjs` 通过。当前脚本已移除 Swift helper、Keychain fixture 和对应测试环境变量。

## 历史：已替换的 Keychain 版本

**2026-12-06 01:34（Asia/Shanghai）：当时的 Keychain 版本完整回归通过，退出码 0，12 组断言通过。** 历史证据为 `.local/piton-e2e-0eQSeg/result.json`，engine build ID 为 `592eec2aee7a.1796491865`。真实 engine、真实 workerd SQLite、真实隔离临时 Keychain、真实 PTY 终端参与测试；Agent 生成使用 mock harness。

这 12 组为上述 debug 构建的验证。后续固定源码 `9168110b1` 的最终 release 已完成构建、开发 bearer 拒绝测试、打包校验和隔离启动 smoke；未对该 release 包重跑这套完整 E2E。两者的验证范围不可互换。

| 本轮实际资源 | 位置/端点 |
| --- | --- |
| 运行根目录 | `.local/piton-e2e-0eQSeg/` |
| workerd | `http://127.0.0.1:50486`，`edge/sqlite/` |
| A / B IPC | `127.0.0.1:50490` / `127.0.0.1:50491` |
| 本地存储 | `device-A/profiles/local/`、`device-B/profiles/local/` |
| 同步存储 | 各自 `profiles/linked/ce0b1114a1b69552ae31c347c153e0dab52b24fde3b8094d89866cbc80fbeeb1/` |
| 完整日志 | `engine-A.log`、`engine-B.log`、`edge.log`，以及各自 `device-*/logs/` |

结果中的 `cleanedInstances=["A","B"]`、`temporaryKeychainDeleted=true` 已复核：所有本轮 engine PID 均退出，两个 `link.json` 和临时 Keychain 文件均不存在。链接密钥和临时 Keychain 密码的递归日志检查通过。没有解锁用户登录 Keychain、扩大现有凭据授权或使用明文 fallback。

当时 `node --check` 和 Swift helper 类型检查通过；该 Swift helper 和 Keychain 测试选择器现已删除。

此前运行保留供故障追溯，不能代替最终通过证据：

| 运行目录后缀 | 实际结果 |
| --- | --- |
| `DiceoQ` | 本地隔离等通过，registry 超时；发现登录 Keychain 锁定与 WS query-token 协议缺口，随后修复 |
| `NWld72` | 本地 mock、临时 Keychain 创建/删除通过，但旧 probe 未重编；新增旧二进制能力检查 |
| `ACCAoc` | 设备互见、文件 RPC、远程 mock 同步通过；fixture 重复创建同路径空间导致失败，改为复用已有 space ID |
| `0qI3sr` | 含重连、轮换、断开恢复、relink 的完整回归通过；当轮尚未添加真实终端断言 |
| `0eQSeg` | 加入真实远程终端和终端阻止安全停止后，全部 12 组断言通过 |

## 尚未覆盖

两台 macOS 的跨机网络、桌面“链接”交互、真实 Provider OAuth/生成、独立 P2P direct 终端路径与跨网 NAT、生产 TLS、独立服务器之间的 profile 隔离、服务端资源容量，以及已有 Zeron 安装的完整并存安装/卸载验收。链接已不再依赖 Keychain，默认钥匙串访问不属于当前版本验收项。
