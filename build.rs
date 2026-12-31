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

    if target_os == "windows" {
        embed_windows_app_icon(&manifest, &out_dir);
    }
}

/// 将 `resources/icons/myhomo.ico` 编译为标准 Win32 `.res` 文件并链接到 `myhomo.exe`，
/// 无需额外安装 `rc.exe` 或第三方构建依赖。
fn embed_windows_app_icon(manifest: &std::path::Path, out_dir: &std::path::Path) {
    let ico_path = manifest.join("resources").join("icons").join("myhomo.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());
    let ico = fs::read(&ico_path)
        .unwrap_or_else(|error| panic!("读取应用图标 {} 失败：{error}", ico_path.display()));
    let res_bytes = build_icon_res(&ico)
        .unwrap_or_else(|error| panic!("解析图标 {} 失败：{error}", ico_path.display()));
    let res_path = out_dir.join("myhomo-icon.res");
    fs::write(&res_path, res_bytes)
        .unwrap_or_else(|error| panic!("写入资源文件 {} 失败：{error}", res_path.display()));
    println!("cargo:rustc-link-arg-bin=myhomo={}", res_path.display());
}

fn push_res_entry(out: &mut Vec<u8>, res_type: u16, res_id: u16, data: &[u8]) {
    let data_size = u32::try_from(data.len()).expect("icon resource size fits u32");
    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&0xffffu16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    out.extend_from_slice(&0xffffu16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&0x1010u16.to_le_bytes()); // MemoryFlags: MOVEABLE | PURE
    out.extend_from_slice(&0x0409u16.to_le_bytes()); // LanguageId: en-US
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn build_icon_res(ico: &[u8]) -> Result<Vec<u8>, String> {
    if ico.len() < 6 {
        return Err("ICO 文件头过短".into());
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    if reserved != 0 || ico_type != 1 || count == 0 {
        return Err("无效的 ICO 文件头".into());
    }
    let dir_len = 6 + usize::from(count) * 16;
    if ico.len() < dir_len {
        return Err("ICO 目录表越界".into());
    }

    // Standard Win32 32-byte empty resource header
    let mut res = Vec::with_capacity(ico.len() + 256);
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    res.extend_from_slice(&[0xff, 0xff, 0x00, 0x00, 0xff, 0xff, 0x00, 0x00]);
    res.extend_from_slice(&[0u8; 16]);

    let mut group_data = Vec::with_capacity(6 + usize::from(count) * 14);
    group_data.extend_from_slice(&ico[..6]);

    for idx in 0..usize::from(count) {
        let entry = &ico[6 + idx * 16..6 + (idx + 1) * 16];
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let end = offset
            .checked_add(size)
            .ok_or_else(|| "ICO 图像偏移溢出".to_string())?;
        if end > ico.len() {
            return Err("ICO 图像数据越界".into());
        }
        let icon_id = u16::try_from(idx + 1).map_err(|_| "ICO 帧数过多".to_string())?;
        // RT_ICON = 3
        push_res_entry(&mut res, 3, icon_id, &ico[offset..end]);
        // GRPICONDIRENTRY: first 12 bytes of ICONDIRENTRY + 2-byte nID
        group_data.extend_from_slice(&entry[..12]);
        group_data.extend_from_slice(&icon_id.to_le_bytes());
    }

    // RT_GROUP_ICON = 14, group ID = 1
    push_res_entry(&mut res, 14, 1, &group_data);
    Ok(res)
}
