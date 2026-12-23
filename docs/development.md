# 开发与构建

## 环境要求

Rust 1.100+（edition 2024）。提供 Windows x64 与 Linux x64 构建；Windows 下以 GUI 子系统构建，启动时不显示控制台窗口。

Linux 桌面依赖：编译器（如 `gcc`/`clang`）、`pkg-config`、`libxkbcommon`、`libxkbcommon-x11`、`libwayland-client`、`libx11`、`libxcb`、`fontconfig`、`freetype2`、`openssl`、`zlib`、`zstd`、`brotli`；图形初始化需要 Wayland 或 X11（含 XWayland）以及可用的 Vulkan/OpenGL 驱动。Arch 可安装 `base-devel rust libxkbcommon libxkbcommon-x11 wayland libx11 libxcb fontconfig freetype2 openssl zlib zstd brotli vulkan-icd-loader`。仓库通过 `[patch.crates-io]` 引用 `vendor/gpui-platform-linux`（Wayland 关闭到托盘的隐藏/重映射逻辑）与 `vendor/gpui-kit-material`（`NavigationRail` 支持按窗口圆角绘制容器背景）。

## 获取 Concord 内核

源码仓库不跟踪 `resources/bin/concord(.exe)` 与 `resources/kernel-release.txt`。推荐先运行抓取脚本自动抓取上游最新 Concord 对应平台可执行文件、校验 `SHA256SUMS` 并写入版本标签；`build.rs` 会据此生成内核指纹、旁路文件名与关于页版本文案：

- Windows：`scripts/fetch-concord.ps1` → `resources/bin/concord.exe`
- Linux：`scripts/fetch-concord.sh` → `resources/bin/concord`（默认抓取 `x86_64-unknown-linux-gnu` glibc 构建；Alpine 等 musl 系统可设 `TARGET=x86_64-unknown-linux-musl`）

调试构建保留内嵌内核回退，方便直接运行：

```bash
cargo build
# Windows
./target/debug/myhomo.exe
# Linux
./target/debug/myhomo
```

正式构建不内嵌内核，`cargo build --release` 会生成 GUI `target/release/myhomo.exe`（Linux 为 `target/release/myhomo`）与独立的小型 `target/release/myhomo-helper.exe`（仅 Windows）。Windows 安装包会携带 `bin/concord-<指纹>.exe`，Linux Arch 包会携带 `/opt/myhomo/bin/concord-<指纹>` 旁路文件；直接运行构建产物时需要把它放到可执行文件旁的 `bin/` 中，因此日常测试请使用 `cargo run`（调试构建）或运行安装包/Arch 包。

## 升级 Concord 内核

- 本地开发：运行以下脚本即可从上游最新 release 下载 Windows x64 内核（资产名形如 `concord-v<版本>-x86_64-pc-windows-msvc.exe`）到 `resources/bin/concord.exe`，校验 `SHA256SUMS`，并把 release 标签写入 `resources/kernel-release.txt`（两者均不提交）：

  ```powershell
  pwsh -NoProfile -File ./scripts/fetch-concord.ps1
  ```

  Linux 上运行：

  ```bash
  ./scripts/fetch-concord.sh
  ```

  可通过 `TARGET=x86_64-unknown-linux-musl` 等覆盖上游三元组（上游 musl 产物是动态链接到 `/lib/ld-musl`，glibc 发行版请使用默认的 gnu 构建）。`build.rs` 会自动计算内核指纹并生成关于页版本号，无需再手动修改源码中的版本文案；随后运行 `cargo test` / `cargo build --release`。

## 发布 CI

`.github/workflows/release.yml` 在推送 `v*` 标签时并行构建 Windows x64 与 Linux Arch x64 Release。Windows 用 Inno Setup 生成安装包；Linux 任务在 `archlinux:base-devel` 容器中运行测试和 `cargo build --release --locked`，再用 `packaging/arch/PKGBUILD` 通过 `makepkg` 生成 Arch Linux 软件包，并在 `publish` 任务中合并 `latest.json`。发布资产包含 Windows 安装包 `myhomo-setup-<版本>-windows-x64.exe`、Arch Linux 安装包 `myhomo-<版本>-1-x86_64.pkg.tar.zst`（安装 `/usr/bin/myhomo`、`/opt/myhomo/myhomo`、`/opt/myhomo/bin/concord-<指纹>`、桌面入口与图标）、各自的 SHA256 文件以及供应用内检查更新使用的 `latest.json` 清单；`workflow_dispatch` 可手动触发构建并上传 artifact（不发布 Release）。本地打包可先运行 `scripts/fetch-concord.sh` 与 `cargo build --release --locked`，再执行 `./scripts/package-arch.sh`。发布示例：`git tag v0.1.6 && git push origin main && git push origin v0.1.6`。

## 安装包

使用 Inno Setup，默认安装到 `C:\Program Files\myhomo`，直接安装 `myhomo.exe`、按 Helper 构建身份命名的 Helper 程序与 `bin/concord-<指纹>.exe` 旁路内核，创建开始菜单快捷方式与可选桌面快捷方式，并提供标准卸载器；安装/升级时会关闭正在运行的旧进程；按构建身份命名的文件名避免升级时被运行中的旧 Helper/内核锁定。安装结束时以已提权的安装器调用 `myhomo.exe --sync-helper-service` 静默同步已有 Helper 服务注册（未安装时跳过，已指向当前 Helper 时直接返回），并清理旧旁路文件。卸载时会自动执行 `myhomo.exe --uninstall-helper` 停止并移除 Helper 服务，再删除应用、Helper 与内核文件。
