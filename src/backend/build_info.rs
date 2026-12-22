//! Build-time metadata derived from the fetched Concord kernel. Kept free of
//! heavy dependencies so the standalone Helper binary can share it.

use std::path::PathBuf;

/// 当前内置内核的版本（如 `v0.1.1`），由 `build.rs` 根据 fetch 脚本写入的
/// `resources/kernel-release.txt` 生成。
pub const EMBEDDED_KERNEL_VERSION: &str = env!("MYHOMO_KERNEL_VERSION");

/// 上游 release 的完整标签（如 `v0.1.1+3`），用于关于页展示。
pub const EMBEDDED_KERNEL_RELEASE: &str = env!("MYHOMO_KERNEL_RELEASE");

/// 内核的构建指纹，由 `build.rs` 根据 `resources/bin/concord`（Windows 为
/// `concord.exe`）计算。安装包按指纹命名内核旁路文件，避免升级时覆盖
/// 正在运行的旧内核。
pub const EMBEDDED_KERNEL_FINGERPRINT: &str = env!("MYHOMO_KERNEL_FINGERPRINT");

/// 当前构建期望的内核文件大小，用于在启动前校验旁路内核是否完整。
pub fn bundled_kernel_size() -> u64 {
    env!("MYHOMO_KERNEL_SIZE").parse().unwrap_or(0)
}

/// 当前构建的 Helper 程序文件名，由内核指纹与 Helper 源码构建身份生成，
/// 与应用版本无关。安装包直接放置该文件，应用运行时不再复制自身或释放内核；
/// 版本化命名让旧服务在升级期间继续运行且不锁文件。
pub const HELPER_EXE_FILENAME: &str = env!("MYHOMO_HELPER_FILENAME");

/// 当前构建的内核旁路文件名（位于应用目录的 `bin` 子目录）。
pub fn kernel_sidecar_filename() -> String {
    if cfg!(windows) {
        format!("concord-{EMBEDDED_KERNEL_FINGERPRINT}.exe")
    } else {
        format!("concord-{EMBEDDED_KERNEL_FINGERPRINT}")
    }
}

/// Helper 服务的构建标识：由 Helper 源码与内置内核指纹计算，与应用版本无关。
/// 纯应用更新不会改变该标识，也不需要重建服务；内核或 Helper 源码变化时，
/// 安装器在升级阶段按该标识静默同步服务。
pub const HELPER_IDENTITY: &str = env!("MYHOMO_HELPER_IDENTITY");

/// 当前用户配置根目录：Windows 使用 `%APPDATA%`，Linux 优先 `XDG_CONFIG_HOME`
/// 再回退到 `~/.config`。
pub fn config_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata);
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        let xdg = PathBuf::from(xdg);
        if !xdg.as_os_str().is_empty() {
            return xdg;
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config");
    }
    std::env::temp_dir()
}

/// 应用数据目录：配置根目录下的 `myhomo`。
pub fn data_dir() -> PathBuf {
    config_dir().join("myhomo")
}

/// 关于页展示的内核平台标签。
pub fn kernel_platform_label() -> &'static str {
    if cfg!(windows) {
        "Windows x64"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "Linux arm64"
    } else {
        "Linux x64"
    }
}
