# Piton

Piton 是基于 [Zeron](https://github.com/zeronsh/zeron) 的个人衍生项目，保留上游历史和 MIT 许可证。客户端支持 Apple Silicon Mac、Windows x64 和 Android arm64，可使用自托管 Linux 中转。使用本机 agent 工作台无需注册 Piton 账户。

在设置的「链接」中输入自己的服务器域名和密钥，即可让可信设备进入同一空间，沿用原版会话同步与远程工作区控制。Claude、Codex 等 Provider 的登录仍独立保留。

## 数据与运行边界

- 正式数据目录为 `~/.piton`，开发目录为 `~/.piton-staging`。
- 本地历史留在 local profile；链接不自动上传、合并或删除。断开后重新打开原本地 profile。
- 链接 profile 按 endpoint 与稳定服务器/空间/用户身份隔离；密钥轮换不改变归属。
- 密钥沿用原版桌面凭据的本地私有 JSON 文件方式，保存在 Piton 数据目录中；普通链接配置只保存域名与稳定身份。
- 链接切换需要停止并重启 engine；运行中的会话、后台命令、终端或 Provider 登录会阻止切换。
- 应用名称、bundle、CLI、环境变量、IPC、插件/模板和更新路径与 Zeron 分离。不会迁移或复用 Zeron 数据，也不会控制其 engine。

原版账户、商业云沙箱、计费、Cloud/Vault、公开卡片与远程网页预览已裁剪。保留本机 Provider、终端流、OAuth 回调、文件、Git、本机 MCP、插件和模板。

## 当前状态与使用

**1.0.0** 开始支持在应用内检查更新，补丁版本从 **1.0.1** 起。已发布版本与对应安装包见[稳定版下载目录](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json)。

```sh
cargo build -p zeron --bin piton-engine
bash scripts/build-piton-macos.sh
bash scripts/package-piton-macos.sh
```

从 0.3.24 升级时，可直接手动安装 1.0.1。后续桌面版可在「设置 → 关于与更新」检查新版，下载校验后重启安装。Android 可在设置中检查新版并打开对应的 GitHub 下载页，登录后下载 ZIP、解压 APK，在手机上确认安装。详见[发版说明](docs/piton/RELEASE.md)。

云端采用 workerd 与 SQLite Durable Objects，独立认证入口复用原版同步与控制协议。生产链接要求 HTTPS，加入密钥和管理密钥分开。部署、备份与回滚见[自托管说明](docs/piton/EDGE.md)。

项目范围与验收见 [PLAN.md](docs/piton/PLAN.md)，路径映射见 [IDENTITY.md](docs/piton/IDENTITY.md)，链接生命周期见 [LINK.md](docs/piton/LINK.md)，删减依赖见 [FEATURES.md](docs/piton/FEATURES.md)。

这是独立衍生项目，并非 Zeron 官方版本。保留[许可证](LICENSE)、上游版权及 Git 历史；不影响产品显示或数据隔离的内部 crate 名和兼容协议标识可继续沿用。
