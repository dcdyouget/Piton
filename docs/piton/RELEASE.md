# Piton 发布与下载

从 1.0.1 起，正式客户端只发布 **macOS arm64（Apple Silicon）** 和 **Android arm64**。Linux 可运行自托管中转。Windows x64 的 0.3.24 安装程序和便携 ZIP 保留在[历史下载表](#0324-最终产物)。

## 1.0.1 更新内容

- macOS 版可在「设置 → 关于与更新」下载并校验 Piton 新版。运行中的会话、命令和终端结束后，可以重启安装。
- Android 设置可检查新版，打开有效的 GitHub Actions 下载链接。登录 GitHub、下载 ZIP 并解压签名 APK 后，在手机上确认安装。
- 提供商 CLI 由用户通过各自的安装工具管理。Piton 可检测本机版本、显示安装步骤和升级提醒。之前保存的「空闲时自动更新」设置会转换为通知。
- 改进 Antigravity 可执行文件的发现和代理支持，包括从 Finder 启动时的路径查找与 macOS 系统代理。
- `piton tool` 不再提供内置聊天与会话管理命令。并行任务可使用提供商的原生子智能体，外部 MCP 工具仍可使用。

## 下载与升级

以[稳定版下载目录](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json)中的版本号、安装包地址、大小和 SHA-256 为准。

| 平台 | 首次安装或从 0.3.24 升级 | 已支持应用内检查的版本 |
| --- | --- | --- |
| Apple Silicon Mac | 下载 DMG，打开后将 Piton 拖入「应用程序」 | 从 1.0.0 起可在「设置 → 关于与更新」下载并核验 app 归档，待会话、命令和终端结束后重启安装 |
| Android arm64 | 登录 GitHub，从目录中的链接下载 artifact ZIP，解压并在手机上打开签名 APK | 在「设置 → 关于 → 检查更新」进入对应版本下载页，解压后确认安装 |

Android 条目的大小和哈希对应 ZIP 中的 APK。下载链接的有效期见目录中的 `expiresAt`。macOS 包使用 ad-hoc 签名，未经 Apple 公证。Android 使用专用 release key，并通过 apksigner 验证。

## 新版本发布流程

1. 更新根 `Cargo.toml` 的 `[workspace.package].version`、相应锁文件及发布说明后，将修改推送到 `main`。
2. 在 GitHub **Actions → Piton release → Run workflow** 选择 `main`。可将 `version` 留空，或填写与 Cargo 完全一致的 `x.y.z`。`publish=true` 执行 OSS 预检并发布。`publish=false` 只构建并保留 GitHub artifacts，Android 仍使用正式签名。命令行也可在已认证的环境执行以下命令，将示例版本号替换为本次版本。

   ```sh
   gh workflow run piton-release.yml --repo dcdyouget/Piton --ref main -f version=1.0.1 -f publish=true
   ```

3. 等待 `macos`、`android` 和 `publish` 成功。在 run summary 和稳定版目录中核对版本、源提交、两个 Mac 下载链接及 Android 的链接和到期时间。推送提交本身不会触发发布。

### 构建与交付

| Job | Runner | 工作与产物 |
| --- | --- | --- |
| `prepare` | GitHub `ubuntu-24.04` | 核对 main、版本和源提交，运行发布脚本测试 |
| `oss_preflight` | 自托管 `piton-oss-publisher` | 验证 Piton 专用前缀的探针可写、可公开读取、可删除 |
| `macos` | GitHub `macos-15` ARM64 | 运行 `scripts/package-piton-macos.sh`，检查升级流程与 release engine 认证，生成 DMG 和 app.tar.gz |
| `android` | GitHub `ubuntu-24.04` | 运行 `scripts/android/package-release.sh`，生成 arm64-v8a 签名 APK，测试更新发现及下载链接 |
| `publish` | 自托管 `piton-oss-publisher` | 按核验后的 artifact ID 下载两份构建，校验三个文件，发布 Mac 文件与下载目录 |

构建 job 均 checkout 同一个 `${{ github.sha }}`。每个平台的 `manifest.json` 记录产品版本、源 SHA、文件大小及 SHA-256。`macos-arm64` GitHub artifact 保留 7 天，`android-arm64` 保留 90 天，实际到期时间以 GitHub 的 `expires_at` 为准。构建机使用 Rust 1.96.0，macOS 另用 Zig 0.16.0 及 CMake。Android 使用 JDK 21、SDK 37、NDK 29.0.14206865 及 cargo-ndk 4.1.2。

发布机先核验两个平台清单和三个本地文件，再上传两个 Mac 文件到 OSS，并对公网下载验证大小和 SHA-256。Android 保留原签名 APK，通过同一构建 run 的 GitHub Actions artifact ZIP 下载，目录记录 `delivery: "github-actions-artifact"`、`downloadFormat: "zip"`、实际 URL 和到期时间。完成校验后先发布版本清单，再更新稳定版目录。

```text
<OSS_PREFIX>/releases/<version>/
  manifest.json
  macos-arm64/piton-<version>-macos-arm64.dmg
  macos-arm64/piton-<version>-macos-arm64-app.tar.gz
<OSS_PREFIX>/channels/stable.json
```

工作流只在 GitHub 原生 runner 编译。OSS 专用 runner 负责预检、校验和上传，使用现有局域网代理访问 GitHub、直连 OSS。工作流默认只有 `contents: read` 权限，读取 artifact 的 job 另有 `actions: read`，checkout 不保留凭据。两个工作流共享 `concurrency: piton-release`，同一时间只发布一个版本。

### 恢复已有构建

若两个构建 job 均成功而发布失败，可从 **Actions → Piton publish existing → Run workflow** 选择 `main`，填写原始 `source_run_id` 和精确 `version`。恢复流程核验源仓库、分支、workflow、触发事件、最新 attempt 的构建结果，以及两份 artifact 的唯一性、有效期、run ID 和源 SHA，再用原始文件和 Android 链接重试。原 artifact 的到期时间不会延长。

版本清单一旦写入就固定，稳定目录只向前更新。需要重新构建不同内容或替换已过期 Android 下载时，应提升版本并重新发布。[发布脚本约定](../../scripts/release/README.md)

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

OSS 身份需要 Piton 前缀内的产物写入、读取/校验和 `ci-check` 探针删除权限；无需更改 bucket 策略或访问 Buddy 前缀。桌面产物使用现有 OSS 公共读取配置，Android 交付不要求 OSS APK 公共下载或域名变更。预检缺少必需配置或读写失败会阻止两个平台的构建。

Android keystore 仅在签名步骤解码到 runner 临时目录，以 `0600` 等效权限创建，步骤退出和 always-cleanup 都会删除；密码不写入 `$GITHUB_ENV` 或 artifact。`versionCode` 取本工作流的 `github.run_number`，重跑同一个 run 保持相同值。后续若重建工作流或迁移仓库，应先核对已安装版本的 versionCode，避免数字回退。

## 0.3.24 三平台历史发布记录

**0.3.24 已发布成功。** [恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038) 的 validate 与 publish 全部 success，发布流程源码为 `5f32fb3181de994263d09c7aa3a40c14e80d5d4f`。它复用了 [原构建 run 47618274676 / attempt 2](https://github.com/dcdyouget/Piton/actions/runs/47618274676/attempts/2) 的全部产物，应用构建源码仍为 `faf12ba39c37e44e267c7722e7a7a82ae3c402bd`，没有重编或覆盖同版本字节。[统一下载目录](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json)与[0.3.24 版本清单](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/manifest.json)已生效：4 个桌面文件由 OSS 交付，Android 从本仓 GitHub Actions artifact ZIP 自用下载。

### 交付与验证

- 2026-12-06 **09:30 UTC** 独立公开 GET 确认 stable 与版本 manifest 均为 200、内容一致；4 个桌面文件 HEAD 的大小和 SHA-256 元数据与清单一致，Android URL、到期时间、APK 大小/哈希与原构建一致。本机回执为 `.local/release-setup/public-release-receipt.json`，完整目录副本为 `public-catalog.json`。发布 job 另已对全部 5 个本地文件及 4 个桌面公网下载字节完成 SHA-256 校验。
- 历史：原 publish job `145997463107` 因 OSS 默认域的 `ApkDownloadForbidden` 失败，当时没有生成清单；改用 Android Actions artifact 后，[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038) 已完成恢复。旧 OSS APK 对象不作为下载入口。
- Android 正式 APK 大小 **40,183,900 bytes**，SHA-256 为 `c6152945f602012e8d02f4f4d52c26c7bd33990591873485eb72ea6446a7affe`。模拟器 release 链接、demo、会话、设置与重启均通过，本机回执 `.local/android-smoke/release-receipt.json`；真实手机与跨设备会话仍待验收。
- Windows 的 12 项 Link 测试（含 1 项 ACL）、安装卸载和数据保留烟测均通过，本机回执 `.local/release-setup/windows-ci-receipt.json`。烟测不启动 GUI，不代表真实桌面交互或并存安装已验收。
- 0.3.24 的交付约定为：macOS/Windows 的 4 个文件继续通过 OSS 下载；Android 使用本仓 `android-arm64` GitHub Actions artifact ZIP，登录 GitHub 后下载、解压并安装其中的正式签名 APK。统一 OSS catalog 记录 Android 实际 artifact URL 和 `expiresAt`，APK 大小与 SHA-256 描述解压后的 APK，不是外层 ZIP。
- 后续 Android artifact 配置保留 **90 天**；这不会延长已存在的 artifact。本次源 run 的 Android artifact ID 为 `15975032471`，到期时间仍为 **2026-12-13T06:55:52Z（北京时间 14:55:52）**。应在到期前下载保存；过期后不能把目录中的旧链接视为可用。
- 此前要求添加所有权 TXT、确认 ICP 备案，以及域名绑定、DNS/Caddy 下载路由方案均已撤销，不是后续待办或发布前置条件。本轮不继续更改 DNS、Caddy 或已有网站。
- 云端中转已部署且不受 APK 发布问题影响：2026-12-06 复查 `https://dcdyouget.top:40014/health` 返回 200（`ok`、`piton`、`protocolVersion: 1`），未携带密钥访问 `/link/identity` 返回 401。

### 0.3.24 恢复流程

本次恢复使用手动 `piton-publish-existing.yml`，输入 `source_run_id=47618274676` 与 `version=0.3.24`。当时的入口只接受本仓 `main` 的原生构建 run，要求 macOS、Windows、Android 三个 build job 均成功，版本及所有 artifact 的源 SHA 一致；旧 publish 失败可以恢复。它不执行原生构建、不签出其他仓库产物、不改写原 artifact，也不重新签名。通过验证后复用原 5 个文件，上传/校验 4 个桌面文件并写统一 catalog。本次已由[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038)完成并经独立公开复查确认成功。

恢复验证在 GitHub `ubuntu-24.04` 执行：源 run 必须已结束、来自同一仓库及 head repository、分支为 main、事件为 `workflow_dispatch`、workflow 路径精确为原 `piton-release.yml`；该版源 run 的最新 attempt 中三个命名 build job 各有且仅有一个并均为 success。三份命名 artifact 也必须唯一、未过期、到期时间在未来，且其 run ID/head SHA 与源 run 一致。随后专用 219 runner 按 API 返回的实际 artifact ID 下载。发布脚本来自当前受信任 main，`RELEASE_COMMIT` 仍记录原 source SHA。本次成功 run 串行下载三份 artifacts；当时的后续优化为按三个已核验的 artifact ID 并行下载，不改变 0.3.24 的产物。

### 0.3.24 构建与缓存记录

该版使用 `macos-15` ARM64、`windows-2022` x64 和 `ubuntu-24.04` 分别构建三个客户端。Windows 使用 Rust MSVC、VS 2022、CMake、LLVM 和 Inno Setup 6，保持正常 release 优化与 LTO。Android 使用 `mobile-dist` 构建 arm64。三个 GitHub artifact 的名称为 `macos-arm64`、`windows-x64` 和 `android-arm64`。

当时检查的 Ghostty release rlib 含 native archive 的全部 226 个成员。源构建后为 Rust cache 配置了 `cache-on-failure: true`，为 macOS 增加 Ghostty 与 Zig 原生缓存。缓存键包含 runner OS 与架构、Zig 0.16.0、`apps/zgx/Cargo.lock` 和 `scripts/piton-build-env.sh`。这些改进应用于后续构建，0.3.24 下载文件仍来自 `faf12ba39`。

### 0.3.24 首次验证记录

- 工作流 YAML 已解析；prepare 的 Cargo 版本提取在该次构建的 checkout 验证为 `0.3.24`。
- Actionlint 1.7.7 已通过，检查时用临时配置声明 `piton-oss-publisher` 为自定义 runner 标签。YAML 无语法问题。
- prepare 正常 main 输入通过；错误版本、非 main 分支、错误 SHA 三个反例均按预期拒绝。
- `node --test scripts/release/*.test.mjs` 本机运行 15 项通过（含两个 multipart 子测试）。
- 实施阶段已配置仓库 variables/secrets 和 Android 签名材料；由发布操作者完成的真实 OSS 预检已验证 Piton 路径写入、读取与删除。工作流内预检仍会在每次发布前重新执行。
- prepare 会执行 `node --test scripts/release/*.test.mjs`；macOS 打包后执行隔离的 release engine 认证测试；Windows 使用相同 release target 执行 `piton-link` 库测试（含凭据 ACL）。 Windows 打包后、生成 artifact manifest 前运行 `test-piton-windows-package.ps1`，仅在 GitHub 临时 runner 的独立目录验证 silent 安装、版本、资源、CRT、卸载及数据哨兵；不启动 GUI，也不代表 GUI 联测通过。
- [GitHub Actions run 47618274676 / attempt 2](https://github.com/dcdyouget/Piton/actions/runs/47618274676/attempts/2) 的三平台 job 均成功；macOS 正式打包和 release engine 认证通过，Windows 12 项 Link 测试（含 1 项 ACL）、安装卸载及数据保留通过，Android release APK 构建/签名与模拟器烟测通过。旧 publish 的下载限制已通过[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038)恢复，当时的统一目录已通过公开读取验证。
- 曾为旧 OSS APK 方案增加公共下载预检与相关回归（当时 19/19 通过）；用户最新决定已将 Android 交付改为 Actions artifact，不再以 OSS APK 探针、TXT 或域名配置作为发布前提。缓存及发布流程后续改动不改变本轮 `faf12ba39` 原生产物。
- [恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038) 的 validate/publish 全部成功；2026-12-06 09:30 UTC 的独立复查确认目录与桌面公共读取正常，Android 引用与原构建一致。精确产物如下。

## 0.3.24 最终产物

[0.3.24 版本清单](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/manifest.json)记录的应用源码为 `faf12ba39c37e44e267c7722e7a7a82ae3c402bd`。Android 链接下载的是需 GitHub 登录的 ZIP，以下字节数和 SHA-256 对应解压后的签名 APK。

| 文件与下载入口 | 字节 | SHA-256 |
| --- | ---: | --- |
| [piton-0.3.24-macos-arm64.dmg](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/macos-arm64/piton-0.3.24-macos-arm64.dmg) | 101,586,706 | `6f01b67b889ffb32dae0f3d30fea2b3c123c9f40df2df8000457d5bd019b155b` |
| [piton-0.3.24-macos-arm64-app.tar.gz](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/macos-arm64/piton-0.3.24-macos-arm64-app.tar.gz) | 88,143,802 | `ce48969de2763c21ca58598e29aedf512124b48e9704f0e5bbb6357a734deed9` |
| [piton-0.3.24-windows-x64-setup.exe](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/windows-x64/piton-0.3.24-windows-x64-setup.exe) | 59,784,590 | `65e872840428f0422236d28077f1b53cfa0bf86e30c75508a5cfe8a39d0e8bb9` |
| [piton-0.3.24-windows-x64.zip](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/releases/0.3.24/windows-x64/piton-0.3.24-windows-x64.zip) | 87,693,441 | `14aa6aed10ce35756e97883216d078e1afd7312fc464876d3a9ca22609bbb38a` |
| [piton-0.3.24-android-arm64.apk](https://github.com/dcdyouget/Piton/actions/runs/47618274676/artifacts/15975032471) | 40,183,900 | `c6152945f602012e8d02f4f4d52c26c7bd33990591873485eb72ea6446a7affe` |

Android artifact `15975032471` 于 **2026-12-13T06:55:52Z（北京时间 14:55:52）**到期；本次没有延长它。后续新 Android artifact 使用 90 天保留设置。该版 macOS 包使用 ad-hoc 签名且未经公证，Windows 包未配置 Authenticode 签名。
