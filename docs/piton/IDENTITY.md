# Piton 运行身份与路径盘点

本文件先于本轮身份修改创建；下表为源码盘点和实施映射，不代表运行验收已通过。首次启动必须在隔离完成后进行。仅修改当前 checkout，未访问或迁移旧 Zeron 数据。

| 边界 | 已核实定义/调用链 | Piton 目标 |
| --- | --- | --- |
| 根目录 | `cli::paths::data_dir` → CLI/background engine → EngineConfig → profiles/registry/uploads/plugins/agent-accounts；原实现会将 `.comet-native` rename 到 `.zeron` | release `.piton`，debug `.piton-staging`；仅 `PITON_DATA_DIR` 可覆盖；删除迁移分支 |
| 启动与 IPC | `launch::launch` 设置 `ZERON_*`，发现 `Zeron Engine`/`zeron-engine`；CLI 和 MCP 默认 27654 | `PITON_*`，`Piton Engine`/`piton-engine`，release 28654、debug 28871 |
| service/bundle | daemon launchd label `sh.zeron.app`，systemd `zeron.service`；notify 同 bundle | `com.dcdyouget.piton`，`piton.service`；开发 label 独立 |
| 回调 | engine AuthConfig 27641；Provider 和本机 MCP 登录使用独立 listener 或第三方 CLI 自带回调 | 应用控制回调 release 28641、debug 28642；不盲改第三方 OAuth 固定端口 |
| 工作区 | repos 的默认 worktrees；projectless scratch；Git branch `zeron/`；project_actions `zeron.json` | 默认跟随 Piton 数据根、`piton/` branch、`piton.json` |
| 自有环境 | engine/harness/proto/launch/cli/MCP/notification/update 的 `ZERON_*` 字符串 | `PITON_*`，不读取旧变量；内部 Rust crate/type/常量名字可保留 |
| Agent 托管数据 | data_dir 下 agent-accounts；harness adapter/registry/Cursor state 和临时锁 | Piton 根与 Piton 前缀；Provider 原生 `.claude`/`.codex` 等不属于应用品牌目录 |
| 本机 MCP | proto AgentMcp env、harness 注册名、server/tool 名、grant 临时目录 | `piton` 注册名及工具命名空间；凭据仍按本机权限保护 |
| 深链 | proto chat/invoke/annotation/file/image/attachment scheme | 全部 `piton-*:`；应用 scheme `piton://` |
| 插件/模板/主题 | plugins 包名/manifest/SDK，theme 内建 ID；目录均从 data_dir 派生 | Piton 目录/包/manifest/主题 ID；SDK 内部 `zeron` API 可保留以维持内部调用 |
| 日志/更新 | cli logs、update 安装检测/备份/临时路径/launchd重启 | Piton 前缀；不识别 Zeron 安装与服务；未建立发布渠道前拒绝生产更新 feed |
| 官方网络 | CLI 默认 edge.zeron.sh + WorkOS ID；updater releases、crash 上传；hosted model list | 本地默认无官方服务，关闭 WorkOS 默认、自动更新与遥测 |
| 链接凭据 | 原版 engine 将 refresh token 写入 data_dir/session.json（0600）；Provider 的原生凭据逻辑另行保留 | Piton 链接改用自有数据根内私有 JSON 文件，不使用 Keychain，不读取或继承旧 Zeron 凭据 |

## 分工与保留边界

本轮身份任务覆盖 `crates/` 与 `apps/zeron`，但 `engine/profile.rs`、`engine/auth*`、`client/auth*` 由链接任务负责。`apps/zgx`、`dist`、`scripts`、`edge` 由各自任务负责，需使用同一映射。`engine/lib.rs` 与链接任务按函数协调。

保留 MIT/版权/上游来源；保留内部 `zeron_*` Rust crate 名及必要的现有序列化 RPC 字段，不以这些内部名字提供 Zeron 的数据、进程或凭据兼容。第三方 Provider 的原生目录、安装来源与 OAuth 固定回调不得按品牌机械替换。插件 Lua SDK 内部符号可保留，导出的产品路径不能保留。

## 验证记录

待实施后补充；目前仅盘点源码，未启动应用或 engine。

## 本轮已实施的边界

- `cli::paths` 默认目录按构建区分 `.piton` / `.piton-staging`，删除 `.comet-native` 迁移。`PITON_DATA_DIR` 可指定独立自定义目录；旧 `ZERON_DATA_DIR` 不读取。
- `launch::validate_data_dir` 对传入 HOME 和系统账户的实际 home 同时保护 `.zeron`、`.zeron-staging`、`.comet-native` 及子目录；按文件系统顺序解析已有/悬空符号链接与 `..`。拒绝发生在 token、profile、日志或锁文件打开前。不会按任意目录里的项目名 `Zeron` 拒绝项目。
- `validate_ipc_port` 拒绝上游的 27654、27655、27871；Piton 默认正式 28654、debug 28871。CLI 与独立 engine 的入口均在 MCP fast path 前验证；`launch::launch` 再验证配置。显式旧路径/端口也不能连接上游 engine。
- 自有环境变量、helper/CLI、launchd label、通知默认 bundle、日志/临时前缀、worktree/Git branch、项目配置 `piton.json`、安装 shim、托管 adapter/Cursor/Pi 状态、插件/模板包与内建主题均使用 Piton 命名空间。`Piton Engine` / `piton-engine` 不发现旁边的 `Zeron Engine` / `zeron-engine`。
- 正式 launchd/通知 fallback 为 `com.dcdyouget.piton`，debug 为 `com.dcdyouget.piton.staging`。bundle/安装脚本的最终检查由 macOS 打包任务记录。
- 产品账户流程去除后不再需要固定的 WorkOS callback；Provider 自己的固定回调和动态 loopback listener 按原用途保留。没有将第三方 OAuth 的回调端口盲改。
- 本机 MCP 使用 `piton` 注册名、`piton_discover` / `piton_call` 工具和 `PITON_*` run/token 环境。`piton://` 及 chat/invoke/annotation/file/image/attachment 子 scheme 已在共享 Rust 协议改名。
- 产品默认不连接官方 edge/WorkOS。engine/client 遥测禁止启动；hosted commercial model list 不启动。Piton 没有发布信任根，生产更新 feed 全部拒绝，应用不创建周期更新任务，自动更新恒关闭；debug 单元测试允许自己的 loopback fixture。
- 保留内部 `zeron_*` crate/type、Lua SDK `zeron.luau` / `zeron.*`、`zeron_version` manifest 字段以及内部 peer 协议 header/签名域；如 `x-zeron-sha256`、`x-zeron-caller-device` 与 `zeron-device-link:v1`，须与 edge 一致。这些不会选中 Zeron 数据或进程。上游主题来源/MIT 链接保留。

## 针对性验证进度

- 首轮统一测试已执行：CLI 22 个与 launch 5 个全部通过；proto 140 个中 139 个通过，剩余为嵌套 shell 命令测试样例仍写旧 CLI 名。已更正该组样例，待统一重跑。
- 此后新增旧目录 canonical/alias/`..` 拒绝、旧端口拒绝及 CLI/engine fast-path 前验证测试，待统一构建队列执行。端到端测试只使用临时 HOME 与哨兵，拒绝在启动前发生；不对用户现有 Zeron 做重置/卸载试验。
- `git diff --check` 在本轮身份代码范围通过。源码级检查并非真实安装并存验收；实际启动、签名打包、Provider 回调和双设备联测由总体交接记录准确标注。
