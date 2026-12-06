# Piton 桌面主机改造记录

本文件覆盖 `apps/zgx/build.rs` 与 `apps/zgx/src` 的产品主机部分。认证、启动入口和 engine 管理分别由 `auth.rs`、`link.rs`、`main.rs`、`engine/` 的配套改造负责；本文件不把源码检查等同于安装包或并存运行验收。

## 调用链与保留能力

- `main.rs` 注册 Luau host；会话经 `sessions.rs` → `engine::get().call("Mutate", …)`，普通本机会话与可信设备会话保持原逻辑。
- `agents.rs` 的本机 `StartAgentLogin`、`CompleteAgentLogin`、`AddAgentApiKey`、账户切换等流程保留。托管 Cloud 目标不再接受 target、watch、refresh 或账户切换，Vault API key 写入分支已移除。
- `mcp.rs` 的 Provider/MCP OAuth 浏览器流程保留；终端桥、流式终端、本机服务不因删除网页预览而移除。
- `plugins/mod.rs` 和 `plugins/github.rs` 保留本机插件、GitHub 仓库/PR 工具、模板预览和授权。这里的模板预览与已移除的远程网页预览是不同能力。
- `engine_update.rs` 只检查配置选定的本机 engine 构建与所属关系，允许受约束的重启；不下载更新。

## 已实施的边界

| 对象 | 改造 |
| --- | --- |
| 产品显示 | 主机窗口菜单、日志、错误、模板、终端及开发提示使用 Piton |
| 构建和环境变量 | `PITON_APP_VERSION`、`PITON_VERSION`、`PITON_BETA_VERSION` 与应用自有 `PITON_*` 入口 |
| 临时文件 | `piton-zgx-pasted`、`piton-zgx-appshots`、`piton-zgx-terminals`、`piton-zgx-sound-*` |
| Mermaid 缓存 | 系统缓存根下 `piton-zgx/mermaid` |
| 模板 | 内建 ID `piton` / `piton-v2`，应用镜像 `.piton`，`piton-template.json` / `.piton-template` |
| 插件 | `piton-plugin.json` / `.piton-plugin`；其实际安装根继续来自隔离的 engine 数据目录 |
| 主题 | 查找 `piton-dark` / `piton-light`，内建 catalog ID `piton` |
| 深链 | `piton://`、`piton-chat:`、`piton-invoke:`、`piton-annotation:`、`piton-attachment:`、`piton-file:` |
| 应用更新 | About 只读取 `EngineInfo`，显示版本、构建及手动安装提示；不再创建 Updater、订阅 UpdateStatus、下载/应用更新或退出时安装 |
| 远程应用更新 | `updates.rs` 不注册应用更新 action、不订阅应用 UpdateStatus；Provider harness 仅保留安装状态、版本和更新可用性检查；安装与更新执行入口已移除 |
| 账户设置 | `settings.rs` 删除账户、组织、邀请、公开照片、WorkOS step-up 等 actions 和相应实现 |
| Hosted GitHub | `github.rs` 删除 Cloud/Vault provisioning；独立的 `plugins/github.rs` 仓库能力保留 |
| 云会话 | `sessions.create` 明确拒绝 `cloud=true`，不再创建官方云沙箱 |
| 崩溃与错误 | HTTP 上报、上传队列、网络凭据存储已删除；脱敏报告只写隔离数据根的 `crash-reports`，最多 50 个文件、7 天；只收集 Piton 命名的 macOS IPS |
| 会话定位 | synced/development locator 使用链接 profile ID（由 endpoint/server/space 命名空间生成），不再仅用 user/org；local 使用设备 ID |

`set_bearer` 保留空接口，避免旧调用破坏编译；不会保存或记录传入值。Windows 自动补全安装入口也不再下载上游包，首期并未进行 Windows 专项打包。

内部 `zeron_*` crate 名、Lua SDK 的 `zeron.*` action/token 命名和部分 manifest 兼容字段（`zeron_version`）保留。这些名称本身不参与寻找 Zeron 数据根。上游仓库测试样例和来源引用保留。Ghostty 的 `zgx-ghostty` 是第三方框架构建缓存，未作为 Piton 业务数据目录迁移。

## 验证与未完成事项

- 对 115 个主机 Rust 文件做语法解析检查（`rustfmt --edition 2024 --emit stdout`），全部通过；这不等于类型检查。
- 新增会话 profile 分区测试，以及错误报告仅本机保留、数量上限和不改动相邻 Zeron 目录的测试。
- `cargo check --manifest-path apps/zgx/Cargo.toml --offline --bin piton-zgx` 未能编译：本机缺少 `accesskit_atspi_common` 所需 zgx Git checkout（rev `95e8d09e`），离线模式不能获取。
- 本次没有启动应用或读取旧 Zeron 业务数据。新增测试尚需完整依赖可用后执行；Provider OAuth 回调、GUI/终端、正式与 staging 双安装、链接重启、实际落盘路径仍需集成验收。

桌面持久状态、onboarding 标记与模板信任记录统一使用 `{PITON_DATA_DIR}/desktop/`，不再单独使用 Application Support；测试可只覆盖 Piton 数据根而不改 HOME。开发应用 identifier 明确为 `com.dcdyouget.piton.staging`。
