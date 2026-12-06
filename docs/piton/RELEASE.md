# Piton 三平台发布

本仓库唯一的活动发布定义为 `.github/workflows/piton-release.yml`，名称 **Piton release**。它只接受手动 `workflow_dispatch`；prepare 在执行任何自托管任务或构建前验证分支为 `main`。原上游工作流保存在 `.github/upstream-workflows/*.disabled`，不会触发原版云部署。

当前是工作流与发布脚本的实施记录，不能据此认为 GitHub Actions 已启用、三平台构建已通过或正式产物已完成 OSS 发布。仓库外部启用、推送和首次 dispatch 由本次发布的操作者执行并记录实际 run URL。

## 输入与固定源代码

- `version` 可留空，表示使用根 `Cargo.toml` 的 `[workspace.package].version`。填写时必须完全一致；当前是 `0.3.24`，不接受通过输入临时覆盖版本或添加 beta 后缀。
- `publish` 默认 `true`。设为 `false` 时只构建并保留 GitHub artifacts，跳过 OSS 预检和发布；Android 仍使用正式签名，不生成 debug fallback 包。
- 所有 job checkout 同一个 `${{ github.sha }}`。prepare 验证实际 HEAD，后续平台 manifest 写入该完整 SHA 和统一版本。
- 不自动修改版本、创建 tag 或 GitHub Release；不启用应用内更新。OSS `stable.json` 是下载目录，不是应用自动更新源。
- 工作流只授予 `contents: read`，checkout 不保留 Git 凭据。`concurrency: piton-release` 且 `cancel-in-progress: false`，防止两个正在运行的发布交叉更新下载目录。GitHub 的 concurrency 只保留一个 pending run；不要一次排入多个待发布版本。

## Runner 与构建

| Job | Runner | 主要工具/入口 | 产物 |
| --- | --- | --- | --- |
| prepare | GitHub `ubuntu-24.04` | Node 22，解析 Cargo 版本与核对 SHA | version/commit outputs |
| oss_preflight | `[self-hosted, Linux, X64, piton-oss-publisher]` | Node 22，`publish-oss.mjs preflight` | 隔离探针写入、读取验证、删除 |
| macos | GitHub `macos-15` ARM64 | Rust 1.96.0、Zig 0.16.0、CMake；`scripts/package-piton-macos.sh` | DMG、app tar.gz |
| windows | GitHub `windows-2022` x64 | Rust 1.96.0 MSVC、VS 2022 C++/SDK、CMake、LLVM、Inno Setup 6；`scripts/package-piton-windows.ps1` | setup.exe、portable zip |
| android | GitHub `ubuntu-24.04` | Rust 1.96.0、JDK 21、SDK 37、build-tools 37.0.0、NDK 29.0.14206865、cargo-ndk 4.1.2；`scripts/android/package-release.sh` | arm64-v8a 签名 APK |
| publish | 同上专用自托管 runner | 下载本次 run 的三份 artifacts；`publish-oss.mjs publish --root …` | OSS 版本目录与 stable 下载目录 |

macOS job 额外检查 `uname -m == arm64`。GitHub 当前将 `macos-15` 列为 ARM64 标准 runner；名称和体系结构对应关系参见 [GitHub runner 文档](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)。

Rust 的两个桌面 workspace 分开缓存目标目录；没有降低 Windows release 的优化或关闭正常 release LTO。Android 使用 `mobile-dist`，仅构建 arm64。各 GitHub artifact 保存 **7 天**，名称分别为 `macos-arm64`、`windows-x64`、`android-arm64`，包含安装文件与 `manifest.json`。包本身已压缩，因此 artifact 不再额外压缩。

OSS 专用 runner 只接收预检、下载、校验与上传工作；不在小服务器上编译三平台。它使用独立标签，不修改或接管 Buddy runner。构建 job 不接触 OSS 密钥。

## 仓库配置

在 GitHub 仓库 Actions variables 中配置：

| Variable | 用途 |
| --- | --- |
| `OSS_BUCKET` | 已有 OSS bucket 名 |
| `OSS_ENDPOINT` | bucket 的 OSS HTTPS endpoint |
| `OSS_PUBLIC_BASE` | 可直接读取产物的 HTTPS 公共地址或域名 |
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

OSS 身份需要 Piton 前缀内的产物写入、读取/校验和 `ci-check` 探针删除权限；无需更改 bucket 策略或访问 Buddy 前缀。公共下载配置由 OSS 管理者预先提供。预检缺少必需配置或读写失败会阻止三平台构建。

Android keystore 仅在签名步骤解码到 runner 临时目录，以 `0600` 等效权限创建，步骤退出和 always-cleanup 都会删除；密码不写入 `$GITHUB_ENV` 或 artifact。`versionCode` 取本工作流的 `github.run_number`，重跑同一个 run 保持相同值。后续若重建工作流或迁移仓库，应先核对已安装版本的 versionCode，避免数字回退。

当前 macOS 包使用 ad-hoc 签名，未配置 Apple Developer ID 或公证；Windows 包未配置 Authenticode 签名。Android 使用专用 release key，并运行 apksigner 验证。三者签名状态必须在发布说明中准确呈现，不能把当前桌面包称为已公证/已正式代码签名。

## 发布布局与完整性

每个平台先在 `target/piton/release-artifacts/<platform>/` 准备文件，再调用 metadata 子命令记录文件名、大小、SHA-256、版本和源提交。最终 job 下载本次 run 的 artifacts，形成相同目录结构。

```text
<OSS_PREFIX>/releases/<version>/
  manifest.json
  macos-arm64/piton-<version>-macos-arm64.dmg
  macos-arm64/piton-<version>-macos-arm64-app.tar.gz
  windows-x64/piton-<version>-windows-x64-setup.exe
  windows-x64/piton-<version>-windows-x64.zip
  android-arm64/piton-<version>-android-arm64.apk
<OSS_PREFIX>/channels/stable.json
```

发布脚本在第一个网络上传前验证三平台齐全、文件类型、所有大小与 SHA-256、版本以及源 SHA 一致。全部文件上传并校验后，写入版本 manifest，再更新 stable 下载目录。run summary 会列出下载地址、大小、SHA-256 和源提交。

相同版本不允许发布不同内容，stable 不允许降级。若首次发布失败但留下部分对象，应检查失败点和已有内容；不要通过手工覆盖已发布版本消除冲突。需要不同产物时先在源码中正式增加版本，再从 main 新建发布 run。构建是正式 release 编译，但并不承诺不同 run 的产物逐字节可复现。

## 首次验证记录

- 工作流 YAML 已解析；prepare 的 Cargo 版本提取在当前 checkout 验证为 `0.3.24`。
- Actionlint 1.7.7 已通过，检查时用临时配置声明 `piton-oss-publisher` 为自定义 runner 标签。YAML 无语法问题。
- prepare 正常 main 输入通过；错误版本、非 main 分支、错误 SHA 三个反例均按预期拒绝。
- `node --test scripts/release/*.test.mjs` 本机运行 15 项通过（含两个 multipart 子测试）。
- 实施阶段已配置仓库 variables/secrets 和 Android 签名材料；由发布操作者完成的真实 OSS 预检已验证 Piton 路径写入、读取与删除。工作流内预检仍会在每次发布前重新执行。
- prepare 会执行 `node --test scripts/release/*.test.mjs`；macOS 打包后执行隔离的 release engine 认证测试；Windows 使用相同 release target 执行 `piton-link` 库测试（含凭据 ACL）。 Windows 打包后、生成 artifact manifest 前运行 `test-piton-windows-package.ps1`，仅在 GitHub 临时 runner 的独立目录验证 silent 安装、版本、资源、CRT、卸载及数据哨兵；不启动 GUI，也不代表 GUI 联测通过。
- 三平台 GitHub 构建、产物安装和正式版本上传尚未记录为通过。
- 首次成功运行后应补充：run URL、源 SHA、版本、三平台产物 SHA-256、实际 OSS 下载目录及安装验证结果。
