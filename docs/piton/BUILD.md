# Piton 三平台构建与打包

当前范围为 macOS arm64、Windows x64 和 Android arm64。[GitHub Actions run 47618274676 / attempt 2](https://github.com/dcdyouget/Piton/actions/runs/47618274676/attempts/2) 的三平台构建、打包、验证和 artifact 已全部成功，源提交 `faf12ba39c37e44e267c7722e7a7a82ae3c402bd`。原 publish 因 OSS 默认域名禁止 APK 下载而失败。用户已改定：4 个 macOS/Windows 文件通过 OSS 交付，Android 从本仓 Actions artifact ZIP 自用下载，登录 GitHub 后解压签名 APK；统一 OSS catalog 保存实际 URL 与 `expiresAt`。[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038) 已全部成功，[统一下载目录](https://buddy-release.oss-cn-beijing.aliyuncs.com/piton/channels/stable.json)与版本清单已在 2026-12-06 09:30 UTC 公开复查为一致的 200 响应。发布流程源码为 `5f32fb3181de994263d09c7aa3a40c14e80d5d4f`，应用产物仍来自原 `faf12ba39`；精确 5 文件下载、大小和哈希见 RELEASE.md。

本页后半保留 2026-12-06 的历史本机 macOS 构建记录。其末尾“链接密钥提示修正”的哈希只覆盖当时本地产物（Rust 二进制为 `00be3228acd9`），不能用于本轮三平台 CI 产物。

## 边界与身份

本轮打包 macOS arm64、Windows x64、Android arm64。各平台打包脚本只构建和制作产物；Windows 安装/卸载烟测是 CI 中独立的已授权步骤，仅操作 GitHub 临时 VM 内的隔离 fixture。OSS 上传由独立发布脚本负责。以下身份表和历史实测主要描述 macOS。正式运行身份由应用源码负责：`~/.piton`、IPC `28654`；开发身份：`~/.piton-staging`、IPC `28871`。首次启动之前仍须完成源码隔离审查及运行验收。

| 对象 | Piton 值 |
| --- | --- |
| Bundle | `Piton.app` / `com.dcdyouget.piton` |
| Bundle 主程序 | `Contents/MacOS/piton` |
| Helper | `Contents/MacOS/Piton Engine` / `com.dcdyouget.piton.engine` |
| URL scheme | `piton` |
| Plist 版本键 | `PitonVersion`、`PitonEngineVersion` |
| Cargo 输出 | `piton-engine`、`piton-zgx`（内部 package 名暂保留） |
| 产物路径 | 当前 checkout 的 `target/`（engine）、`target/piton/{app,package}`（app/包） |
| 构建缓存 | 当前 checkout 的 `.local/cache/{ghostty,zig}` |

`PITON_*` 是应用自有变量。`ZIG`、`ZGX_GHOSTTY_CACHE`、`LUAU_CXXFLAGS` 和 Cargo 的变量是构建依赖要求；其中 `ZGX_GHOSTTY_CACHE` 强制指向本 checkout，避免写入上游说明中的共享 `~/Library/Caches/zgx-ghostty`。不复用旧 checkout 或旧 Zeron 安装包中的 engine。

## 三平台构建入口

| 平台 | 入口与主要依赖 | 本地默认输出 | 验证状态 |
| --- | --- | --- | --- |
| macOS arm64 | `scripts/package-piton-macos.sh`；Rust 1.96.0、Zig 0.16.0、CMake/Xcode 工具 | `target/piton/package/` 的 `.app`、DMG、tar.gz | 正式 CI 包及 release engine 认证测试通过 |
| Windows x64 | `scripts/package-piton-windows.ps1`；PowerShell 7、Rust MSVC、VS 2022 C++/SDK、CMake、LLVM、Inno Setup 6 | `target/piton/windows-package/` 的 setup.exe 和 zip | CI 编译、12 项 Link 测试（含 1 项 ACL）、安装卸载及数据保留烟测通过；GUI 未验收 |
| Android arm64 | `scripts/android/package-release.sh`；JDK 21、SDK 37、NDK 29.0.14206865、cargo-ndk | `target/piton/android-package/` 的签名 APK | 正式签名 APK 与 release 模拟器烟测通过；真机和真实跨设备操作待验收 |

Windows 安装路径为 `%LOCALAPPDATA%\Programs\Piton`，数据根为 `%LOCALAPPDATA%\Piton`，卸载保留用户数据；详见 `dist/windows/README.md`。Android 使用 `com.dcdyouget.piton`（debug 加 `.debug`）和独立应用沙箱，缺少正式签名材料会失败，详见 `apps/android/README.md`。手机端不运行本地 coding agent。

GitHub workflow 使用统一版本与固定提交、三平台独立 GitHub artifact 和最终完整性校验：即使 Android 不再上传 OSS，仍须在发布机本地校验三平台共 5 个文件的版本、源 SHA、大小与 SHA-256。下文 macOS 的本地 `-beta.n` 手工打包选项不改变 CI 的约定：workflow 输入必须完全匹配根 Cargo 版本。

本轮 Windows 本机回执为 `.local/release-setup/windows-ci-receipt.json`。Android 正式 APK 为 **40,183,900 bytes**，SHA-256：`c6152945f602012e8d02f4f4d52c26c7bd33990591873485eb72ea6446a7affe`；模拟器 release 链接、demo、会话、设置与重启烟测通过，回执为 `.local/android-smoke/release-receipt.json`。这些本机回执不包含在公开发布目录中。

## macOS 实际环境检查（2026-12-06）

- Apple Silicon `arm64`，macOS 26.4 (25E246)。
- `rustc 1.96.0 (ac68faa20 2026-05-25)`，`cargo 1.96.0 (30a34c682 2026-05-25)`。
- `xcode-select -p` 为 `/Applications/Xcode.app/Contents/Developer`；macOS SDK 可读取。
- 初始 PATH 无 Zig。源码要求 Zig 0.16，现已安装 `0.16.0` 到本 checkout 的 `.local/tools/zig-aarch64-macos-0.16.0/`。
- 独立桌面 workspace 锁定 zgx `95e8d09ea1d50ac2e2a59e2384d5360168998659`。已读取该 revision 的 `crates/zgx-ghostty-sys/build.rs`，它锁定 Ghostty `9f0e1719dc918368367d368bfe300f59bb68b5a4`，要求 Zig 0.16，并以 `-Dsentry=false` 构建。
- 官方 [Zig 下载索引](https://ziglang.org/download/index.json) 中 `aarch64-macos` 的 Zig 0.16.0 archive SHA-256：`b23d70deaa879b5c2d486ed3316f7eaa53e84acf6fc9cc747de152450d401489`。只有校验一致才解包；镜像须使用同一校验值。
- 已执行 `bash -n` 检查构建、打包、图标与 staging 脚本；通过。
- 已执行 `plutil -lint` 检查 `Info.plist`、`Info-unbundled.plist`、`Piton.entitlements`；通过。
- 已执行 Swift 图标渲染及 `sips`/`iconutil` 的完整 ICNS 生成；通过，并目视检查 1024px 图标。
- 依赖下载、完整编译及包验证状态见文末增量记录。未将脚本语法检查等同于完整应用构建通过。

## 安装构建工具到当前 checkout

已有 Rust 与 Xcode 时，仅需补缺失工具。Zig archive 应从官方索引选择固定 0.16.0，按上文 SHA-256 校验后解包到 `.local/tools/`。CMake 可用以下命令安装到当前目录，不修改系统 Python：

```sh
python3 -m pip install --no-deps --target .local/tools/cmake-python cmake==3.31.6
```

构建入口会自动发现上述本地工具，或使用已经配置的 `ZIG` / 系统 CMake。代理仅按需要在单次命令环境中设置；不把本机代理写入仓库脚本。

## 可审查的本地流程

```sh
# 构建 release engine 和独立 desktop workspace，不启动程序。
scripts/build-piton-macos.sh

# 同时构建并制作本地 ad-hoc 签名 .app、.tar.gz、.dmg。
scripts/package-piton-macos.sh

# 使用同一 checkout 已构建产物重新打包；可跳过 DMG。
PITON_SKIP_BUILD=1 PITON_DMG=0 scripts/package-piton-macos.sh
```

版本默认取根 workspace，可用 `PITON_VERSION=x.y.z-beta.n` 设置同一 core 版本的 beta；构建传入 `PITON_ENGINE_VERSION` 和 `PITON_BETA_VERSION`。默认 `--locked`，不在打包时变更依赖图。app 使用 `beta` feature 以启用打包生命周期；这个历史 feature 名不代表允许任何 Zeron 官方服务。

`PITON_ENGINE_TARGET_DIR` / `PITON_APP_TARGET_DIR` 可指定构建目录；`PITON_ENGINE` / `PITON_APP_BIN` 可指定已审查的 Piton 二进制。打包首先拒绝已知官方 endpoint、WorkOS client ID、旧 bundle 身份以及带 Luau assertions 的二进制，再检查二者 `--version`。用于拒绝旧目录的源码必须保留旧路径字符串，因此打包不把这些保护性字符串视为失败；旧路径安全由共享 guard 测试与运行验收覆盖。此静态门禁只是额外防线，不能代替运行隔离验收。

产物位于 `target/piton/package/`。脚本只覆盖此固定目录下的 Piton 产物。使用系统 `hdiutil` 制作 DMG，不在用户 Python 环境安装 `dmgbuild`。默认 `codesign --sign -`；显式 `PITON_CODESIGN_IDENTITY` 才使用指定 Developer ID。脚本不自动公证、不提交 Apple 凭据、不上传 GitHub、不发布更新源。本机签名不等于可对外分发的已公证安装包。

`dist/macos/About.txt` 保存产品与来源说明；完整上游 MIT、第三方及字体许可证复制到包内。原创 P 图标由 `scripts/piton-icon.swift` 生成，`dist/macos/piton-icon-1024.png` 是打包输入；使用 `swift scripts/piton-icon.swift dist/macos/piton-icon-1024.png` 可重建。旧上游素材暂保留为历史资源，Piton 包不使用它们。

`staging-app.sh` 是明确会启动应用的入口。它使用 Piton staging 数据和端口；在隔离验收前不要运行。构建与打包不会调用此脚本。

## CI 与发布前清单

GitHub Actions 已启用。`.github/workflows/piton-release.yml` 用于新版本三平台构建；新增手动 `.github/workflows/piton-publish-existing.yml` 以 `source_run_id` 和 `version` 复用已有产物。恢复入口只接受本仓 main 的原生三平台 build 全部成功的源 run，避免重编并覆盖不可变版本。原版工作流仍在 `.github/upstream-workflows/*.disabled`。本次源 run `47618274676`、版本 `0.3.24`、源 SHA `faf12ba39c37e44e267c7722e7a7a82ae3c402bd` 的构建结果保持有效；旧 publish 的 APK 下载问题已由[恢复发布 run 47630245038](https://github.com/dcdyouget/Piton/actions/runs/47630245038)恢复，4 个桌面 OSS 文件和统一清单已公开复查通过。全部 5 个文件仍保持原构建 SHA/version；没有重新构建。

后续 Android artifact 保留 90 天，但本次旧 artifact `15975032471` 仍在 `2026-12-13T06:55:52Z`（北京时间 14:55:52）到期。下载入口是需 GitHub 登录的 ZIP，清单内 Android 大小与哈希对应解压 APK。此前 TXT/ICP 问题与 DNS/Caddy 下载路由计划已撤销；自用 Android 下载不再等待域名配置。详见 RELEASE.md。

2026-12-06 云端复查：`https://dcdyouget.top:40014/health` 返回 200（`ok`、`piton`、`protocolVersion: 1`），无密钥 `/link/identity` 返回 401；已部署云端不受 APK 发布阻塞影响。219 发布 runner 访问 GitHub 仍依赖提供局域网代理的 Mac，OSS 直连；本次不改变其网络。macOS 为 ad-hoc/未公证，Windows 未 Authenticode 签名，Android 为正式 release key 签名。

历史本机 macOS engine/app 编译、打包身份静态门禁、隔离本地启动和端口共存检查已完成，详见下文产物与实施记录；这些结果不代替新源码的三平台 CI 结果。对外发布前仍需完成真实桌面深链、Provider 回调、跨机终端、签名升级、公证及干净机器安装/卸载验收，并补足运行时官方更新/遥测不可达检查。当前打包脚本不部署服务器；Linux 服务已完成首次部署，升级、凭据与数据备份由云端工作项处理。Windows CI 安装卸载和 Android 模拟器安装已通过；桌面 GUI、Android 真机与真实跨设备验收仍需分别完成。

## 增量验证记录

- 首次 `cargo fetch --manifest-path apps/zgx/Cargo.toml --locked` 在 GitHub 下载 zgx 时遇到 HTTP/2 framing error；已改用单命令 `GIT_CONFIG_*` HTTP/1.1 重试，不修改全局 Git 配置。
- 直连下载限速且 GitHub fetch 超时后，仅本次命令使用已授权本地 HTTP(S) 代理重试；未修改全局代理、Git 或 shell 配置。
- Zig 0.16.0 官方 archive 已完整下载（52,238,004 字节）、SHA-256 校验通过并解包到 `.local/tools/zig-aarch64-macos-0.16.0/`；实际执行 `zig version` 输出 `0.16.0`。
- 根 workspace 统一使用当前 checkout 的 `target/`，以复用共享 crate 检查；独立 app 使用 `target/piton/app/`。一次在 zsh 中误 source Bash helper 的检查尚在 Cargo cache 锁等待时被停止，外部 target 目录未创建；helper 已加入 Bash 防误用检查。
- `cargo fetch --manifest-path apps/zgx/Cargo.toml` 已通过，并刷新新增 `piton-link` 所需 lockfile；随后继续使用 `--locked`。
- 根 `cargo check --locked -p zeron --tests` 首轮发现 `apps/zeron/build.rs` 仍指向旧 bin 名，修复后通过（51.83 秒；存在现有 unused/dead-code warnings）。
- 独立 app check 首轮发现系统未安装 CMake，导致 `transcribe-cpp-sys` build script 无法执行 `cmake`。已通过 pip `--target` 将固定 CMake 3.31.6 安装到 `.local/tools/cmake-python/`；构建环境直接使用 wheel 内的 native `cmake/data/bin`，不改系统 Python 或 PATH 配置文件。
- `cargo build --locked -p zeron --bin piton-engine` 已通过（2 分 27 秒），`cargo build --locked -p piton-link --example probe` 已通过（0.97 秒）。这些是 debug 验证产物，尚不构成 release 包验收。
- Ghostty 的 Zig 内置下载器访问锁定依赖时出现 HTTP 400 / `HttpConnectionClosing`。使用 curl 获取相同固定 revision 的 archive，再以 Zig `fetch` 计算包 hash 与 `build.zig.zon` 比对；未改变依赖 revision、hash 或第三方源码。后续 app 状态以最终构建记录为准。
- Ghostty 所需依赖预取完成；38 个锁定 archive 全部由 Zig 校验 hash 一致（0 错误），原生 Ghostty 库已成功构建并缓存。保留 `-Dsentry=false`。
- 桌面 `cargo check --locked --features beta --bin piton-zgx --target-dir target/piton/app` 在修复窗口函数改名遗漏后通过（4.01 秒）；存在 154 条 warnings（主要 unused/dead code）及 `block 0.1.6` 的 future-incompat 提示，尚未把这些警告清零。
- 最新根 `cargo check --locked -p zeron --tests` 通过（24.47 秒）。身份组 `zeron-cli` 23、`zeron-launch` 7、`zeron-proto` 140、`zeron-update` 76 项通过（update 另 1 ignored）；7 项 `link_stop` 安全生命周期测试通过。后续新增修改仍以最终回归记录为准。
- debug 桌面完整构建通过（首次 3 分 05 秒，增量 13.26 秒），输出 `target/piton/app/debug/piton-zgx`；root debug engine 后续增量构建通过（46.74 秒）。
- 首次按正式规则打包 debug app 被 Luau assertions 检测正确拒绝。新增显式 `PITON_PACKAGE_KIND=development` 开发验证路径：要求 `PITON_SKIP_BUILD=1`，仅可 ad-hoc 签名，写入 `PitonBuildKind=development` 和 About 标记，输出目录为 `target/piton/development-package/`，压缩包名含 `-development`；正式默认门禁保持不变。
- 开发 `target/piton/development-package/Piton.app` 及 `piton-0.3.24-development-macos-arm64-app.tar.gz` 已制作，`codesign --verify --strict` 通过，未制作开发 DMG、未启动程序、未安装系统位置、未公证或发布。该包用于隔离 GUI smoke，最新 Keychain worker 修复随后仍须重新编入最终产物。

开发验证包命令（不用于发布）：

```sh
PITON_PACKAGE_KIND=development PITON_SKIP_BUILD=1 PITON_DMG=0 \
  PITON_ENGINE="$PWD/target/debug/piton-engine" \
  PITON_APP_BIN="$PWD/target/piton/app/debug/piton-zgx" \
  scripts/package-piton-macos.sh
```
- 统一回归重跑后：Piton 核心 4、模板 1、engine link 4、CLI 二进制隔离 4、WebSocket bearer 的 sync 2 / engine 1 / relay 1 项均通过；`cargo check --locked --tests -p zeron-client --all-targets` 通过。首轮发现的旧 crate/命令名与测试缺参已修复后重跑，不作为最终失败遗留。
- Keychain 最终串行 worker 改动后，再次构建 debug engine 通过（14.13 秒）、probe 已重编；`cargo test --locked -p piton-link --lib` 最终 11 通过 / 1 ignored（不触发默认 login Keychain 的人工交互测试）。真实独立 Keychain E2E 由运行验收文档另记。
- 已读取开发 bundle 的实际 plist / helper 签名：`com.dcdyouget.piton`、主程序 `piton`、scheme `piton`、`PitonBuildKind=development`，helper `com.dcdyouget.piton.engine`，arm64 ad-hoc；无 TeamIdentifier。

## 历史 Keychain 版本产物与固定源码验证（2026-12-06）

历史 Keychain 版本源码提交：`9168110b1b024502cce172fec5287eb1bfb2990a`。本节仅保留该版本的构建记录；下文私有 JSON 文件版本将替代该包，不应把本节校验值用于新的产物。

- `scripts/build-piton-macos.sh` 最终增量 release 构建通过：engine 2 分 14 秒，桌面 app 1 分 41 秒。输出 `target/release/piton-engine` 和 `target/piton/app/release/piton-zgx`。
- 实际执行 `python3 scripts/test-piton-release-auth.py "$PWD/target/release/piton-engine"`：通过。正式 engine 拒绝开发 bearer，固定诊断不回显凭据，不创建 profile/组织目录。
- 默认正式规则打包通过，未使用 development 例外。两个二进制均通过官方 endpoint/client ID/旧 bundle/update 来源及 Luau assertions 静态门禁，版本均为 `0.3.24`。
- `codesign --verify --strict` 通过；`hdiutil verify` 返回 DMG checksum `VALID`。app/helper 经 `lipo -archs` 核对均为 `arm64`。
- 实际 plist：`com.dcdyouget.piton`、主程序 `piton`、scheme `piton`、`PitonBuildKind=release`、`LSMinimumSystemVersion=13.0`，app/engine 版本 `0.3.24`。
- 使用本地 ad-hoc 签名，未使用 Developer ID、未公证、当时未发布或上传、未启用 GitHub Actions，也未部署服务器（历史状态；后续部署与 Actions 启用见本页顶部）。GUI 与真实 Keychain/多节点运行结果见对应运行验收文档；打包和校验本身不表示已通过这些验收。
- 当前桌面编译仍有 120 条 unused/dead-code 等 warnings，且 `block 0.1.6` 有 future-incompat 提示；这些不影响本次编译通过，但尚未清理。

产物均位于 `target/piton/package/`：

| 产物 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `Piton.app` | 目录 | 已验严格代码签名 |
| `piton-0.3.24-macos-arm64.dmg` | 99,302,727 | `6916f3e1a0ef39892956455a7fbe96871138465bd8a4d707b19c0675e7d24c02` |
| `piton-0.3.24-macos-arm64-app.tar.gz` | 87,424,415 | `e25a9269925a42c157659829d2b3011955972578e4a239696438263a840f2cf4` |

该轮产物与校验文件已被下文新包覆盖；以上历史哈希不用于当前文件。


## 私有 JSON 凭据版本验证（2026-12-06）

本轮取消 Piton Link 的 macOS Keychain 存储，改用数据根目录内的私有 JSON 凭据文件；本轮 release 包已替代上文历史 Keychain 包。产品源码固定提交：`6596fd4df3c17c9ecf6ae0b47896a42b4f1b214c`，实际 release engine 构建输出确认 `PITON_GIT_COMMIT=6596fd4df3c1`。后续 `a3155c318` 只调整 E2E runner，不改变产品源码；构建后追加的验收文档也不改变产物对应源码。

- 根与独立桌面 `Cargo.lock` 均只删除 `piton-link` 的原生 Keychain 依赖引用及不再使用的 `security-framework` / `security-framework-sys` 包，未升级依赖。
- `cargo test --locked -p piton-link --lib`：12 通过、0 ignored；包括私有文件重载、轮换、断开、根目录与 Link 隔离、符号链接拒绝及失败回滚。
- `cargo test --locked -p zeron-engine --test piton_link`：4 通过。
- `cargo check --locked -p zeron --tests`：通过（36.73 秒）。
- 独立桌面 `cargo check --locked --features beta --bin piton-zgx --target-dir ../../target/piton/app`：通过。仍有 120 条 warnings 与 `block 0.1.6` future-incompat 提示。
- 本轮命令均通过 Bash source `scripts/piton-build-env.sh` 使用 checkout 本地 Zig/CMake 与缓存；日志为 `.local/piton-file-store-*.log`。
- debug `cargo build --locked -p zeron --bin piton-engine` 与 `cargo build --locked -p piton-link --example probe`：通过（57.71 秒 / 1.09 秒）。
- `scripts/build-piton-macos.sh`：release engine 2 分 49 秒、桌面 app 1 分 50 秒，均通过。
- `python3 scripts/test-piton-release-auth.py "$PWD/target/release/piton-engine"`：通过；拒绝开发 bearer，不回显凭据，也不创建 profile。
- `PITON_SKIP_BUILD=1 scripts/package-piton-macos.sh`：通过默认 release 静态门禁和版本检查，生成并替换正式本地产物；未使用 development 例外。
- `.app` 与 helper 的 `codesign --verify --strict --verbose=2` 均通过，`hdiutil verify` 为 `VALID`，SHA-256 清单复核两项均 `OK`；app/helper 均为 `arm64`。
- 实际 plist：bundle `com.dcdyouget.piton`、helper `com.dcdyouget.piton.engine`、主程序 `piton`、scheme `piton`、`PitonBuildKind=release`、版本 `0.3.24`、最低 macOS `13.0`。本地 ad-hoc 签名，无 TeamIdentifier。
- 包内 app/helper 二进制均核对包含 `link-credentials`，不含旧 `app.piton.link`、`PITON_LINK_TEST_KEYCHAIN`、`PITON_LINK_ENGINE_EXECUTABLE` 标记及旧解锁 Keychain 错误文案。
- 私有 JSON 文件版同机双 engine E2E：13/13 通过，运行目录 `.local/piton-e2e-DM8C5g/`；清理及运行细节见 `E2E.md`。本轮未启动 GUI、未安装到系统位置、未公证、未发布或上传。

该轮历史产物位于 `target/piton/package/`，以下为当时替代 Keychain 包的校验值；现已由下文启动与后台凭据访问修复包再次替代：

| 产物 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `Piton.app` | 目录 | app 与 helper 均已验严格代码签名 |
| `piton-0.3.24-macos-arm64.dmg` | 99,600,799 | `a97ae2292eed3197fefc6f8dbc71abb757869d6ada1cb90e9c4635d35e71bfab` |
| `piton-0.3.24-macos-arm64-app.tar.gz` | 87,370,262 | `829e239290f0d383f826c425233b2a3cbf268f8852beb636422d30f45f7246c2` |

机器可读校验文件仍为 `target/piton/package/piton-0.3.24-macos-arm64-SHA256SUMS.txt`。可在该目录运行 `shasum -a 256 -c piton-0.3.24-macos-arm64-SHA256SUMS.txt` 复核本轮新包。完整打包与复核日志分别为 `.local/piton-file-store-package.log`、`.local/piton-file-store-package-verify.log`。


## 启动与后台凭据访问修复验证（2026-12-06）

前一轮私有 JSON 版本只移除了 Piton Link 的 Keychain 存储，仍遗漏 Provider 列表扫描和后台 GitHub/plugin 更新可能触发系统凭据访问。本轮修复这些启动与后台路径；手动登录、手动 GitHub 操作的交互凭据路径继续保留。本轮最终正式包已完成构建与校验，替代前一轮私有 JSON 包。最终产品源码固定提交：`00be3228acd9877b276ae1b1a2ce911b947181ad`。

- Provider 定向测试 4/4 通过：私有文件账户导入/刷新、列表扫描不调用 `security` 且不导入被 Keychain 覆盖的文件、超时取消终止 fake `security`、手动登录 Keychain 拒绝后的文件回退。测试使用隔离 fake 程序，不读取真实 Keychain。
- 后台 GitHub/plugin 定向测试 4/4 通过：release 更新不启动 `gh` 获取 token、git 更新不运行 credential helper、后台 SSH 禁用 Keychain 与交互认证、无环境凭据的 PR 查询不调用 GitHub。
- `cargo test --locked -p zeron-plugin-guard --lib`：21/21 通过。
- `cargo check --locked -p zeron --tests`：通过（27.43 秒）。
- debug engine：`cargo build --locked -p zeron --bin piton-engine` 通过（50.75 秒），供隔离启动验证使用。
- 本轮命令继续通过 Bash source `scripts/piton-build-env.sh` 使用 checkout 本地工具与缓存，日志为 `.local/piton-passive-*.log`。
- 桌面定向测试 5/5 通过：后台 GitHub 无环境凭据时不执行命令且保留手动路径、SDK 转发非交互凭据标记、恢复 board 页面被动加载、session PR 显示与被动仓库发现、SDK 副本一致。首轮发现的 manifest 夹具兼容问题与模糊命令断言误判已修复并重跑通过。
- 独立桌面 `cargo check --locked --features beta --bin piton-zgx --target-dir ../../target/piton/app`：通过（1.77 秒），仍有现有 120 条 warnings 与 `block 0.1.6` future-incompat 提示。
- root 完成真实隔离启动检查：`.local/piton-passive-smoke-xDKz6x/result.json`；`ListAgentAccounts(false/true)` 保持现有身份且不导入 shadowed 凭据，监控未见 `security` 子进程，`safeStop=true`。
- 最后审查补齐恢复 Plugins/Templates 设置页触发的更新检查 RPC：新增 `update_check_rpcs_are_passive_while_install_and_update_actions_are_interactive` 通过，确认两个检查 RPC 走后台模式、手动安装/更新走交互模式；既有更新 consent/防篡改测试与后台 release/git/SSH 三项也全部重跑通过。根 `cargo check --locked -p zeron --tests` 随后通过（26.52 秒）。
- 中间提交 `d7dfe4da1cab` 曾完成 release 构建和本地包校验，但因随后发现上述设置页 RPC 遗漏而撤回候选，不作为最终交付；未启动该候选包。最终产物以下方补充记录为准。
- 固定源码后仅 touch `crates/engine/build.rs` 更新时间，release engine 构建输出确认 `PITON_GIT_COMMIT=00be3228acd9`。`scripts/build-piton-macos.sh` 通过：engine 2 分 43 秒，桌面 app 使用相同源码的已有缓存增量完成 0.80 秒（该桌面源码此前完整 release 构建 1 分 50 秒）。
- `python3 scripts/test-piton-release-auth.py "$PWD/target/release/piton-engine"` 再次通过：正式 engine 拒绝开发 bearer，不回显凭据、不创建 profile。
- 打包前已只读确认没有运行中的 Piton app/engine，用户原先运行的旧 engine 已由 root 经空闲检查与安全停止 RPC 退出；构建执行者未停止用户进程。随后 `PITON_SKIP_BUILD=1 scripts/package-piton-macos.sh` 通过默认 release 门禁，完成最终包替换。
- app/helper 的 `codesign --verify --strict --verbose=2` 均通过，`hdiutil verify` 为 `VALID`，SHA-256 清单两项均 `OK`。两者均为 `arm64`，bundle/helper 身份、`piton` scheme、版本 `0.3.24`、`PitonBuildKind=release` 与最低 macOS `13.0` 均核对一致。
- 本地 ad-hoc 签名、无 TeamIdentifier；构建与打包过程未启动 GUI、未安装、公证、发布或上传。打包后已恢复用户原数据引擎并通过 CUA 打开真实窗口；认证 IPC、设备身份、local 工作区与账号扫描均核对成功，连续 45 秒 app/engine 子进程观察无 `security`。app 和后台保留运行，证据与验收边界见 `STARTUP.md`。

最终产物位于 `target/piton/package/`；下列校验值替代本页之前所有版本：

| 产物 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `Piton.app` | 目录 | app 与 helper 均已验严格代码签名 |
| `piton-0.3.24-macos-arm64.dmg` | 97,629,728 | `e550d2610cf7c2e27ab8e13de671a43666139cb5d75c63b13a20897125b69210` |
| `piton-0.3.24-macos-arm64-app.tar.gz` | 87,376,182 | `e72dcac1a677bc7f05fbd9936ba203f28a57373266323f713a7b1dfcbf21535c` |

机器可读校验文件：`target/piton/package/piton-0.3.24-macos-arm64-SHA256SUMS.txt`。在该目录运行 `shasum -a 256 -c piton-0.3.24-macos-arm64-SHA256SUMS.txt` 可复核最终包。最终构建、release auth、打包前进程检查、打包与独立校验日志依次为 `.local/piton-passive-release-build.log`、`.local/piton-passive-release-auth.log`、`.local/piton-passive-prepackage-processes.log`、`.local/piton-passive-package.log`、`.local/piton-passive-package-verify.log`。

## 链接密钥提示修正（2026-12-06）

用户指出客户端仍显示“由 macOS 钥匙串保存”。核对确认 Link 存储早已使用私有 JSON，当前运行的正式包也包含该实现；遗漏的是中英文 `settings.link.key_hint` 和 Luau 注释。已改为说明密钥保存在本机、仅当前用户可访问。未更改存储行为、文件权限或 Provider 认证路径。

- 仅更新三个 UI 资源文件，使用 `PITON_SKIP_BUILD=1 scripts/package-piton-macos.sh` 重打包；Rust app/engine 沿用已验证的 `00be3228acd9` 构建，版本仍为 0.3.24。
- JSON 解析、包内中英文资源与源码逐字节一致、严格签名与 DMG 校验通过。实际关闭并重开正式 GUI，进入“设置→链接”，可访问性树确认显示新提示。后台用户 engine PID 28234 未停止，当前本地 profile 未切换。
- 没有读取密钥内容或调用 `security`；本轮只核对存储实现和文件元数据。当前没有在 `/Applications` 或 `~/Applications` 发现另一个 Piton 安装。
- 本地打包日志：`.local/piton-link-copy-package.log`。此前该目录产物的哈希均被下列新值替代。

| 产物 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `piton-0.3.24-macos-arm64.dmg` | 97,622,909 | `150d268e57856aad61fca5127e26f5f43a6b444195a99761e0d3bd80eaa0ad3b` |
| `piton-0.3.24-macos-arm64-app.tar.gz` | 87,376,187 | `34fad867d0c0053c5f1f55921f9c6a9097ba03710496c55ec0c9b8bf3c57b14c` |
