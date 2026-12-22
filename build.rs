use std::env;
use std::fs;
use std::path::PathBuf;

/// Fallback for local builds where resources/kernel-release.txt has not been
/// written by scripts/fetch-concord.ps1.
const DEFAULT_KERNEL_RELEASE: &str = "v0.1.0+3";

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Helper 的构建输入：独立 Helper 二进制实际编译的全部源码。与应用版本解耦，
/// 只有 Helper 自身或内置内核变化时才改变服务身份，避免纯应用更新要求
/// 重新注册 Helper 服务。
const HELPER_SOURCES: [&str; 3] = [
    "src/bin/myhomo-helper.rs",
    "src/backend/helper.rs",
    "src/backend/build_info.rs",
];

fn hash_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn helper_source_hash(kernel_fingerprint: &str, manifest: &PathBuf) -> String {
    let mut hash = hash_bytes(FNV_OFFSET, kernel_fingerprint.as_bytes());
    hash = hash_bytes(hash, &[0]);
    for relative in HELPER_SOURCES {
        let path = manifest.join(relative);
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = fs::read(&path).unwrap_or_else(|error| {
            panic!("读取 Helper 源文件 {} 失败：{error}", path.display())
        });
        hash = hash_bytes(hash, &bytes);
        hash = hash_bytes(hash, &[0]);
    }
    format!("{hash:016x}")
}

/// FNV-1a 64-bit of the bundled Concord executable, plus its size and a
/// Helper filename derived from the Helper sources and the kernel fingerprint.
/// The app and Helper identify the sidecar kernel placed by the installer,
/// and the fetch script's release tag lets the UI report which upstream
/// release is bundled.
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
    let fingerprint = format!("{:016x}", hash_bytes(FNV_OFFSET, &bytes));
    println!("cargo:rustc-env=MYHOMO_KERNEL_FINGERPRINT={fingerprint}");
    println!("cargo:rustc-env=MYHOMO_KERNEL_SIZE={}", bytes.len());
    let fingerprint_short = &fingerprint[..12];
    let helper_ext = if target_os == "windows" { ".exe" } else { "" };
    let helper_hash = helper_source_hash(&fingerprint, &manifest);
    let helper_short = &helper_hash[..12];
    let helper_filename = format!("myhomo-helper-{fingerprint_short}-{helper_short}{helper_ext}");
    println!("cargo:rustc-env=MYHOMO_HELPER_IDENTITY={helper_hash}/{fingerprint}");
    println!("cargo:rustc-env=MYHOMO_HELPER_FILENAME={helper_filename}");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let profile = env::var("PROFILE").unwrap_or_default();
    if let Some(profile_dir) = out_dir
        .ancestors()
        .find(|dir| dir.file_name().and_then(|name| name.to_str()) == Some(profile.as_str()))
    {
        if let Err(error) = fs::write(profile_dir.join("myhomo-helper-filename.txt"), &helper_filename) {
            println!("cargo:warning=写入 Helper 文件名失败：{error}");
        }
    }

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
