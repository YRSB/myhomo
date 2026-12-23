# myhomo

基于 Concord 内核的桌面代理控制台，使用 GPUI 原生渲染，支持 Windows 与 Linux。

## Feature

- **Concord 内核**：随安装包提供官方 Concord，运行时不复制或释放可执行文件；启动前校验内核并执行配置预检。
- **原生 GPUI 界面**：Material 3 Expressive 布局，无 WebView 依赖。
- **按需 Helper 服务（Windows）**：应用始终以普通权限运行。首次开启 TUN 时一次 UAC 注册按需服务，服务仅在内核或 TUN 运行期间存在；升级由安装器静默同步，不重复请求授权，原 TUN 配置开箱即用。
- **Linux 原生适配**：X11/Wayland 窗口与托盘、xdg-desktop-portal 文件对话框、pkexec 授予 TUN 权限，提供 Arch 安装包。

## 安装

从 [Releases](https://github.com/YRSB/myhomo/releases) 下载：

- Windows：`myhomo-setup-<版本>-windows-x64.exe`
- Arch Linux：`myhomo-<版本>-1-x86_64.pkg.tar.zst`

## 文档

- [功能说明](docs/features.md)
- [架构与注意事项](docs/architecture.md)
- [Linux 适配](docs/linux.md)
- [开发与构建](docs/development.md)
