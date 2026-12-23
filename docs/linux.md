# Linux 适配

- 窗口与托盘：Linux 默认使用 X11（通常是 XWayland）后端，以便保存并恢复窗口位置和大小；若当前会话没有 `DISPLAY` 会回退到原生 Wayland，也可设置 `MYHOMO_BACKEND=wayland` 强制使用原生 Wayland（原生 Wayland 的 `xdg-shell` 不允许客户端恢复窗口位置，只能恢复尺寸）。自绘标题栏在客户端装饰下显示 Linux 圆角按钮；窗口圆角半径由 `gpui-component` 的 `window_radius` 控制，根容器、标题栏与左侧导航栏都会按 `window_corner_radii` 圆角，避免在窗口边缘出现直角缺口。托盘通过 StatusNotifierItem（D-Bus）实现，需要桌面提供托盘宿主（如 KDE 面板或 GNOME 的 AppIndicator 扩展）；没有托盘时关闭按钮直接退出，`--silent` 也不会隐藏窗口。关闭到托盘在 Linux 上通过 `vendor/gpui-platform-linux` 补丁实现：X11/XWayland 使用最小化 + 托盘激活恢复；Wayland 的 xdg-shell 没有 unminimize 请求，因此关闭到托盘时解除 surface 绑定（attach NULL + commit）隐藏窗口并停止渲染，托盘点击时通过新的 configure 周期重新 attach 缓冲恢复显示（避免 xdg_toplevel.set_minimized 后无法从托盘恢复）。标题栏的最小化按钮仍调用 xdg_toplevel.set_minimized，不受此补丁影响。
- 文件对话框：优先通过 xdg-desktop-portal 的 FileChooser 接口打开，失败时回退 `zenity` / `kdialog`。
- 开机自启动：写入 `$XDG_CONFIG_HOME/autostart/myhomo.desktop`（未设置时 `~/.config/autostart/myhomo.desktop`），关闭时删除该文件。
- 系统代理：GNOME 系使用 `gsettings`（`org.gnome.system.proxy`），KDE 使用 `kwriteconfig6`/`kwriteconfig5`（`kioslaverc` 的 `Proxy Settings`）；需要安装对应工具，退出应用时若由本应用开启会自动关闭。
- 全局快捷键：Linux 仅支持 X11/XWayland（`global-hotkey` 的 XGrabKey）；纯 Wayland 会话会提示暂不支持。
- TUN：应用仍以普通权限运行；在「设置 → 系统设置 → TUN 权限」通过 `pkexec setcap cap_net_admin,cap_net_raw+ep` 给旁路内核授予文件能力，需要安装 `polkit`（`pkexec`）与 `libcap`（`setcap`），且 `/dev/net/tun` 可用。升级或移动内核文件后需要重新授权；撤销授权同样通过 `pkexec setcap -r`。没有 Helper 服务。
- 内核进程：Linux 下直接启动旁路内核，并通过 `PR_SET_PDEATHSIG` 让内核随应用退出（正常停止仍发送终止信号）。
