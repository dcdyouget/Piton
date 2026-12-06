# Piton 三平台发布

## 1.0.1 更新内容

- 桌面版可在「设置 → 关于与更新」下载并校验 Piton 新版。运行中的会话、命令和终端结束后，可以重启安装。
- Android 设置可检查新版，打开有效的 GitHub Actions 下载链接。登录 GitHub、下载 ZIP 并解压签名 APK 后，在手机上确认安装。
- 提供商 CLI 由用户通过各自的安装工具管理。Piton 可检测本机版本、显示安装步骤和升级提醒。之前保存的「空闲时自动更新」设置会转换为通知。
- 改进 Antigravity 可执行文件的发现和代理支持，包括从 Finder 启动时的路径查找与 macOS 系统代理。
- `piton tool` 不再提供内置聊天与会话管理命令。并行任务可使用提供商的原生子智能体，外部 MCP 工具仍可使用。

运行 0.3.24 的设备可直接手动安装 1.0.1。已安装 1.0.0 的 Mac 或 Windows 电脑可在应用内更新。正式产物和校验值见[稳定版下载目录](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json)。

本仓库保留两个手动发布入口：`.github/workflows/piton-release.yml`（**Piton release**）构建新版本，`.github/workflows/piton-publish-existing.yml`（**Piton publish existing**）复用已有构建恢复发布。两者只接受 `workflow_dispatch`，先校验 `main`；恢复入口另行核验源 run 的仓库、分支及原生三平台构建结果。原上游工作流保存在 `.github/upstream-workflows/*.disabled`，不会触发原版云部署。

**0.3.24 已发布成功。** [恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038) 的 validate 与 publish 全部 success，发布流程源码为 `5f32fb3181de994263d09c7aa3a40c14e80d5d4f`。它复用了 [原构建 run 47618274676 / attempt 2](https://github.com/dcdyouget/Piton/actions/runs/47618274676/attempts/2) 的全部产物，应用构建源码仍为 `faf12ba39c37e44e267c7722e7a7a82ae3c402bd`，没有重编或覆盖同版本字节。[统一下载目录](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json)与[0.3.24 版本清单](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/manifest.json)已生效：4 个桌面文件由 OSS 交付，Android 从本仓 GitHub Actions artifact ZIP 自用下载。

## 当前结果与交付方式

- 2026-12-06 **09:30 UTC** 独立公开 GET 确认 stable 与版本 manifest 均为 200、内容一致；4 个桌面文件 HEAD 的大小和 SHA-256 元数据与清单一致，Android URL、到期时间、APK 大小/哈希与原构建一致。本机回执为 `.local/release-setup/public-release-receipt.json`，完整目录副本为 `public-catalog.json`。发布 job 另已对全部 5 个本地文件及 4 个桌面公网下载字节完成 SHA-256 校验。
- 历史：原 publish job `145997463107` 因 OSS 默认域的 `ApkDownloadForbidden` 失败，当时没有生成清单；改用 Android Actions artifact 后，[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038) 已完成恢复。旧 OSS APK 对象不作为下载入口。
- Android 正式 APK 大小 **40,183,900 bytes**，SHA-256 为 `c6152945f602012e8d02f4f4d52c26c7bd33990591873485eb72ea6446a7affe`。模拟器 release 链接、demo、会话、设置与重启均通过，本机回执 `.local/android-smoke/release-receipt.json`；真实手机与跨设备会话仍待验收。
- Windows 的 12 项 Link 测试（含 1 项 ACL）、安装卸载和数据保留烟测均通过，本机回执 `.local/release-setup/windows-ci-receipt.json`。烟测不启动 GUI，不代表真实桌面交互或并存安装已验收。
- 最新交付约定：macOS/Windows 的 4 个文件继续通过 OSS 下载；Android 使用本仓 `android-arm64` GitHub Actions artifact ZIP，登录 GitHub 后下载、解压并安装其中的正式签名 APK。统一 OSS catalog 记录 Android 实际 artifact URL 和 `expiresAt`，APK 大小与 SHA-256 描述解压后的 APK，不是外层 ZIP。
- 后续 Android artifact 配置保留 **90 天**；这不会延长已存在的 artifact。本次源 run 的 Android artifact ID 为 `15975032471`，到期时间仍为 **2026-12-13T06:55:52Z（北京时间 14:55:52）**。应在到期前下载保存；过期后不能把目录中的旧链接视为可用。
- 此前要求添加所有权 TXT、确认 ICP 备案，以及域名绑定、DNS/Caddy 下载路由方案均已撤销，不是后续待办或发布前置条件。本轮不继续更改 DNS、Caddy 或已有网站。
- 云端中转已部署且不受 APK 发布问题影响：2026-12-06 复查 `https://dcdyouget.top:40014/health` 返回 200（`ok`、`piton`、`protocolVersion: 1`），未携带密钥访问 `/link/identity` 返回 401。

## 输入与固定源代码

- `version` 可留空，表示使用根 `Cargo.toml` 的 `[workspace.package].version`。填写时必须完全一致；当前是 `0.3.24`，不接受通过输入临时覆盖版本或添加 beta 后缀。
- `publish` 默认 `true`。设为 `false` 时只构建并保留 GitHub artifacts，跳过 OSS 预检和发布；Android 仍使用正式签名，不生成 debug fallback 包。
- 新版本的所有构建 job checkout 同一个 `${{ github.sha }}`，prepare 核对实际 HEAD；三平台 manifest 写入该完整 SHA 和统一版本。恢复发布的脚本可来自更新后的 main，但只接受原 source run 的 5 个文件，并保持它们的原始构建 SHA/version。
- 版本由仓库维护。工作流发布 OSS `stable.json` 供客户端发现更新，Git 标签可独立创建。
- 全局权限为 `contents: read`，调用 Actions API/下载 artifact 的 job 额外授予 `actions: read`，使用短期 `github.token`；checkout 不保留 Git 凭据。两个工作流共享 `concurrency: piton-release` 且 `cancel-in-progress: false`，防止正在运行的发布交叉更新下载目录。GitHub 的 concurrency 只保留一个 pending run；不要一次排入多个待发布版本。

## Runner 与构建

| Job | Runner | 主要工具/入口 | 产物 |
| --- | --- | --- | --- |
| prepare | GitHub `ubuntu-24.04` | Node 22，解析 Cargo 版本与核对 SHA | version/commit outputs |
| oss_preflight | `[self-hosted, Linux, X64, piton-oss-publisher]` | Node 22，`publish-oss.mjs preflight` | 隔离探针写入、读取验证、删除 |
| macos | GitHub `macos-15` ARM64 | Rust 1.96.0、Zig 0.16.0、CMake；`scripts/package-piton-macos.sh` | DMG、app tar.gz |
| windows | GitHub `windows-2022` x64 | Rust 1.96.0 MSVC、VS 2022 C++/SDK、CMake、LLVM、Inno Setup 6；`scripts/package-piton-windows.ps1` | setup.exe、portable zip |
| android | GitHub `ubuntu-24.04` | Rust 1.96.0、JDK 21、SDK 37、build-tools 37.0.0、NDK 29.0.14206865、cargo-ndk 4.1.2；`scripts/android/package-release.sh` | arm64-v8a 签名 APK |
| publish | 同上专用自托管 runner | 下载并校验源 run 的三份 artifacts；`publish-oss.mjs publish --root …` | 4 个桌面 OSS 文件及含 Android artifact 链接的统一目录 |

macOS job 额外检查 `uname -m == arm64`。GitHub 当前将 `macos-15` 列为 ARM64 标准 runner；名称和体系结构对应关系参见 [GitHub runner 文档](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)。

Rust 的两个桌面 workspace 分开缓存目标目录。后续工作流改进为三个平台的 Rust cache 启用 `cache-on-failure: true`，让主分支手动发布在后续步骤失败时仍可保留已编译依赖。同一改进还为 macOS 缓存 `.local/cache/ghostty` 和 `.local/cache/zig`；独立缓存键包含 runner OS/架构、Zig 0.16.0 以及 `apps/zgx/Cargo.lock`、`scripts/piton-build-env.sh` 的联合哈希，使用精确匹配，不跨锁文件或工具版本回退。独立 native cache 在成功 job 结束后保存。这项缓存改进仅影响包含该工作流改动的后续 run，不改变本轮 `faf12ba39` 产物。

Ghostty 的静态库已由 `zgx-ghostty-sys` 打包进 rlib；检查当前 release rlib 证实 native archive 的全部 226 个成员都已包含。完整 Rust cache 命中而 native cache 缺失时不额外 `cargo clean`；需要重跑 native build 时由原 build.rs 检测 `.a` 并生成，避免每次缓存缺失都强制重编。没有降低 Windows release 的优化或关闭正常 release LTO。Android 使用 `mobile-dist`，仅构建 arm64。GitHub artifact 名称分别为 `macos-arm64`、`windows-x64`、`android-arm64`，包含安装文件与 `manifest.json`。后续桌面 artifact 仍保存 7 天，Android artifact 改为 90 天；实际到期时间以 API 的 `expires_at` 为准，恢复入口不会重新上传 artifact 或延长原 artifact 保留期。包本身已压缩，因此 artifact 不再额外压缩。

OSS 专用 runner 只接收预检、下载、校验与上传工作；不在小服务器上编译三平台。它使用独立标签，不修改或接管 Buddy runner。构建 job 不接触 OSS 密钥。

当前专用 runner 访问 GitHub 仍沿用现有局域网代理，代理服务需要保持在线；OSS 直连。已核对无代理网络：部分 API/Actions 域可达，但 `github.com` 超时，因此不能把当前发布链路称为完全独立于提供代理的 Mac。独立网络出口需另行配置和验证，本轮不改变正在使用的代理或宿主网络。

## 后续发版

1. 完成代码修改，将根 `Cargo.toml` 的 `[workspace.package].version` 增加到新的 `x.y.z`，同步必要的锁文件和版本记录，提交并推送到 `main`。
2. 在 GitHub 的 **Actions → Piton release → Run workflow** 选择 `main`，`version` 留空或填写该精确版本，保持 `publish=true`。也可在已认证的 CLI 执行 `gh workflow run piton-release.yml --repo dcdyouget/Piton --ref main -f version=<版本> -f publish=true`。
3. 等待三平台构建、检查和最终 `publish` 全部成功，再从 run summary 或 `piton/channels/stable.json` 获取下载链接。桌面链接直接下载 OSS 文件；Android 链接需登录 GitHub 下载 artifact ZIP，解压后核对 APK。以目录中的源 SHA、大小、SHA-256 和 Android `expiresAt` 确认本次交付。

单纯推送代码不会触发发布。已经写入 OSS 的版本不能用不同字节重新覆盖；不要为了修复发布脚本而重编同一版本。

本次恢复使用手动 `piton-publish-existing.yml`，输入 `source_run_id=47618274676` 与 `version=0.3.24`。入口只接受本仓 `main` 的原生构建 run，要求 macOS、Windows、Android 三个 build job 均成功，版本及所有 artifact 的源 SHA 一致；旧 publish 失败可以恢复。它不执行原生构建、不签出其他仓库产物、不改写原 artifact，也不重新签名。通过验证后复用原 5 个文件，上传/校验 4 个桌面文件并写统一 catalog。本次已由[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038)完成并经独立公开复查确认成功。

恢复验证在 GitHub `ubuntu-24.04` 执行：源 run 必须已结束、来自同一仓库及 head repository、分支为 main、事件为 `workflow_dispatch`、workflow 路径精确为原 `piton-release.yml`；最新 attempt 中三个命名 build job 各有且仅有一个并均为 success。三份命名 artifact 也必须唯一、未过期、到期时间在未来，且其 run ID/head SHA 与源 run 一致。随后专用 219 runner 按 API 返回的实际 artifact ID 下载。发布脚本来自当前受信任 main，`RELEASE_COMMIT` 仍记录原 source SHA。本次成功 run 串行下载三份 artifacts；后续工作流配置改为按 3 个已核验的精确 artifact ID 并行下载，这项改进尚未由本次 run 实测，不改变已有产物。

## 仓库配置

在 GitHub 仓库 Actions variables 中配置：

| Variable | 用途 |
| --- | --- |
| `OSS_BUCKET` | 已有 OSS bucket 名 |
| `OSS_ENDPOINT` | bucket 的 OSS HTTPS endpoint |
| `OSS_PUBLIC_BASE` | 可直接读取桌面产物与 catalog 的 OSS HTTPS 公共地址 |
| `OSS_PREFIX` | 默认 `piton`；发布脚本限定在 Piton 命名空间内 |

在 Actions secrets 中配置：

| Secret | 用途 |
| --- | --- |
| `OSS_ACCESS_KEY_ID` | OSS 发布身份 |
| `OSS_ACCESS_KEY_SECRET` | 对应密钥，仅传入预检/上传步骤 |
| `PITON_ANDROID_KEYSTORE_BASE64` | Android release keystore 的 base64 内容 |
| `PITON_ANDROID_KEYSTORE_PASSWORD` | keystore 密码 |
| `PITON_ANDROID_KEY_ALIAS` | 签名别名 |
| `PITON_ANDROID_KEY_PASSWORD` | 签名私钥密码 |

OSS 身份需要 Piton 前缀内的产物写入、读取/校验和 `ci-check` 探针删除权限；无需更改 bucket 策略或访问 Buddy 前缀。桌面产物使用现有 OSS 公共读取配置，Android 交付不要求 OSS APK 公共下载或域名变更。预检缺少必需配置或读写失败会阻止三平台构建。

Android keystore 仅在签名步骤解码到 runner 临时目录，以 `0600` 等效权限创建，步骤退出和 always-cleanup 都会删除；密码不写入 `$GITHUB_ENV` 或 artifact。`versionCode` 取本工作流的 `github.run_number`，重跑同一个 run 保持相同值。后续若重建工作流或迁移仓库，应先核对已安装版本的 versionCode，避免数字回退。

当前 macOS 包使用 ad-hoc 签名，未配置 Apple Developer ID 或公证；Windows 包未配置 Authenticode 签名。Android 使用专用 release key，并运行 apksigner 验证。三者签名状态必须在发布说明中准确呈现，不能把当前桌面包称为已公证/已正式代码签名。

## 发布布局与完整性

每个平台先在 `target/piton/release-artifacts/<platform>/` 准备文件，再调用 metadata 子命令记录文件名、大小、SHA-256、版本和源提交。最终 job 下载源 run 的三份 artifacts，形成相同目录结构；恢复发布也必须下载并校验 Android APK，不能只凭 URL 跳过第五个文件。

```text
<OSS_PREFIX>/releases/<version>/
  manifest.json
  macos-arm64/piton-<version>-macos-arm64.dmg
  macos-arm64/piton-<version>-macos-arm64-app.tar.gz
  windows-x64/piton-<version>-windows-x64-setup.exe
  windows-x64/piton-<version>-windows-x64.zip
<OSS_PREFIX>/channels/stable.json
```

发布脚本在第一个网络上传前验证三平台共 5 个文件齐全、文件类型、所有大小与 SHA-256、版本以及源 SHA 一致。仅上传并公网校验 4 个桌面文件；Android 仍保留原签名 APK，在 catalog 中标记 `delivery: "github-actions-artifact"`、`downloadFormat: "zip"`，保存从同一源 run 的 GitHub API 取得的实际 `url` 与 `expiresAt`。其 `file`、`size`、`sha256` 均对应 ZIP 内的 APK。桌面条目标记 `delivery: "oss"`。完成检查后先写版本 manifest，再更新 stable；run summary 展示三平台链接与校验值。

GitHub artifact URL 是需登录的自用下载入口，不是永久公共 APK URL。恢复应保持同一源 artifact URL/到期时间，避免改变不可覆盖版本的 manifest；artifact 过期后需按新版本重新交付，不能静默修改旧 catalog。

相同版本不允许发布不同内容，stable 不允许降级。若首次发布失败但留下部分对象，应检查失败点和已有内容；不要通过手工覆盖已发布版本消除冲突。需要不同产物时先在源码中正式增加版本，再从 main 新建发布 run。构建是正式 release 编译，但并不承诺不同 run 的产物逐字节可复现。

## 首次验证记录

- 工作流 YAML 已解析；prepare 的 Cargo 版本提取在当前 checkout 验证为 `0.3.24`。
- Actionlint 1.7.7 已通过，检查时用临时配置声明 `piton-oss-publisher` 为自定义 runner 标签。YAML 无语法问题。
- prepare 正常 main 输入通过；错误版本、非 main 分支、错误 SHA 三个反例均按预期拒绝。
- `node --test scripts/release/*.test.mjs` 本机运行 15 项通过（含两个 multipart 子测试）。
- 实施阶段已配置仓库 variables/secrets 和 Android 签名材料；由发布操作者完成的真实 OSS 预检已验证 Piton 路径写入、读取与删除。工作流内预检仍会在每次发布前重新执行。
- prepare 会执行 `node --test scripts/release/*.test.mjs`；macOS 打包后执行隔离的 release engine 认证测试；Windows 使用相同 release target 执行 `piton-link` 库测试（含凭据 ACL）。 Windows 打包后、生成 artifact manifest 前运行 `test-piton-windows-package.ps1`，仅在 GitHub 临时 runner 的独立目录验证 silent 安装、版本、资源、CRT、卸载及数据哨兵；不启动 GUI，也不代表 GUI 联测通过。
- [GitHub Actions run 47618274676 / attempt 2](https://github.com/dcdyouget/Piton/actions/runs/47618274676/attempts/2) 的三平台 job 均成功；macOS 正式打包和 release engine 认证通过，Windows 12 项 Link 测试（含 1 项 ACL）、安装卸载及数据保留通过，Android release APK 构建/签名与模拟器烟测通过。旧 publish 的下载限制已通过[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038)恢复，当前统一目录有效。
- 曾为旧 OSS APK 方案增加公共下载预检与相关回归（当时 19/19 通过）；用户最新决定已将 Android 交付改为 Actions artifact，不再以 OSS APK 探针、TXT 或域名配置作为发布前提。缓存及发布流程后续改动不改变本轮 `faf12ba39` 原生产物。
- [恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038) 的 validate/publish 全部成功；2026-12-06 09:30 UTC 的独立复查确认目录与桌面公共读取正常，Android 引用与原构建一致。精确产物如下。

## 0.3.24 最终产物

权威机器可读记录为[统一下载目录](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json)和[0.3.24 版本清单](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/manifest.json)；两者中的应用源码均为 `faf12ba39c37e44e267c7722e7a7a82ae3c402bd`。Android 链接下载的是需 GitHub 登录的 ZIP，以下字节数和 SHA-256 对应解压后的签名 APK。

| 文件与下载入口 | 字节 | SHA-256 |
| --- | ---: | --- |
| [piton-0.3.24-macos-arm64.dmg](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/macos-arm64/piton-0.3.24-macos-arm64.dmg) | 101,586,706 | `6f01b67b889ffb32dae0f3d30fea2b3c123c9f40df2df8000457d5bd019b155b` |
| [piton-0.3.24-macos-arm64-app.tar.gz](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/macos-arm64/piton-0.3.24-macos-arm64-app.tar.gz) | 88,143,802 | `ce48969de2763c21ca58598e29aedf512124b48e9704f0e5bbb6357a734deed9` |
| [piton-0.3.24-windows-x64-setup.exe](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/windows-x64/piton-0.3.24-windows-x64-setup.exe) | 59,784,590 | `65e872840428f0422236d28077f1b53cfa0bf86e30c75508a5cfe8a39d0e8bb9` |
| [piton-0.3.24-windows-x64.zip](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/windows-x64/piton-0.3.24-windows-x64.zip) | 87,693,441 | `14aa6aed10ce35756e97883216d078e1afd7312fc464876d3a9ca22609bbb38a` |
| [piton-0.3.24-android-arm64.apk](https://github.com/dcdyouget/Piton/actions/runs/47618274676/artifacts/15975032471) | 40,183,900 | `c6152945f602012e8d02f4f4d52c26c7bd33990591873485eb72ea6446a7affe` |

Android artifact `15975032471` 于 **2026-12-13T06:55:52Z（北京时间 14:55:52）**到期；本次没有延长它。后续新 Android artifact 使用 90 天保留设置。桌面包签名边界与上文一致，发布成功不代表新增了公证、Authenticode 或真实设备 GUI 验收。
