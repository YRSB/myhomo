use std::env;
use std::fs;
use std::path::PathBuf;

/// Fallback for local builds where resources/kernel-release.txt has not been
/// written by scripts/fetch-concord.ps1.
const DEFAULT_KERNEL_RELEASE: &str = "v0.1.0+3";

/// FNV-1a 64-bit of the bundled Concord executable, plus its size and a
/// versioned Helper filename derived from it. The app and Helper identify the
/// sidecar kernel placed by the installer or portable archive, and the fetch
/// script's release tag lets the UI report which upstream release is bundled.
fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let kernel_name = if target_os == "windows" {
        "concord.exe"
    } else if target_os == "linux" {
        "concord"
    } else {
        panic!("myhomo 仅支持 Windows 与 Linux 目标（当前：{target_os}）");
    };
    let path = manifest.join("resources").join("bin").join(kernel_name);
    println!("cargo:rerun-if-changed={}", path.display());
    let bytes = fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "读取内核 {} 失败：{error}（Windows 请运行 scripts/fetch-concord.ps1，Linux 请运行 scripts/fetch-concord.sh）",
            path.display()
        )
    });
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in &bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let fingerprint = format!("{hash:016x}");
    println!("cargo:rustc-env=MYHOMO_KERNEL_FINGERPRINT={fingerprint}");
    println!("cargo:rustc-env=MYHOMO_KERNEL_SIZE={}", bytes.len());
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let fingerprint_short = &fingerprint[..12];
    let helper_ext = if target_os == "windows" { ".exe" } else { "" };
    println!("cargo:rustc-env=MYHOMO_HELPER_FILENAME=myhomo-helper-{version}-{fingerprint_short}{helper_ext}");

    let release_path = manifest.join("resources").join("kernel-release.txt");
    println!("cargo:rerun-if-changed={}", release_path.display());
    let release = fs::read_to_string(&release_path)
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .or_else(|| env::var("MYHOMO_KERNEL_RELEASE").ok().filter(|text| !text.trim().is_empty()))
        .unwrap_or_else(|| DEFAULT_KERNEL_RELEASE.to_string());
    let base_version = release.split('+').next().unwrap_or(release.as_str()).to_string();
    println!("cargo:rustc-env=MYHOMO_KERNEL_VERSION={base_version}");
    println!("cargo:rustc-env=MYHOMO_KERNEL_RELEASE={release}");
}
