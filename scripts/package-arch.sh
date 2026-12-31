#!/usr/bin/env bash
# 使用当前仓库的 release 构建产物生成 Arch Linux 软件包。
#
# 前置条件：
#   cargo build --release --locked
#   ./scripts/fetch-concord.sh
#
# 用法：
#   ./scripts/package-arch.sh
#   MYHOMO_VERSION=0.1.11 ./scripts/package-arch.sh
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version="${MYHOMO_VERSION:-}"
if [[ -z "$version" ]]; then
    version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$root/Cargo.toml" | head -n1)"
fi
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "无效的版本号：$version" >&2
    exit 1
fi

binary="$root/target/release/myhomo"
kernel="$root/resources/bin/concord"
template="$root/packaging/arch/PKGBUILD"

for path in "$binary" "$kernel" "$template" \
    "$root/packaging/arch/myhomo.install" \
    "$root/packaging/arch/myhomo.desktop" \
    "$root/packaging/arch/myhomo.svg"; do
    if [[ ! -f "$path" ]]; then
        echo "缺少打包文件：$path" >&2
        exit 1
    fi
done

hicolor_sizes=(16 22 24 32 48 64 128 256 512)
for size in "${hicolor_sizes[@]}"; do
    png="$root/packaging/arch/hicolor/${size}x${size}/apps/myhomo.png"
    if [[ ! -f "$png" ]]; then
        echo "缺少 hicolor 图标：$png" >&2
        exit 1
    fi
done

if [[ "$(id -u)" -eq 0 ]]; then
    echo "makepkg 不能以 root 运行，请使用普通用户执行本脚本" >&2
    exit 1
fi

fingerprint="$(python3 - "$kernel" <<'PY'
import sys

h = 14695981039346656037
with open(sys.argv[1], "rb") as stream:
    while True:
        chunk = stream.read(1 << 20)
        if not chunk:
            break
        for byte in chunk:
            h ^= byte
            h = (h * 1099511628211) & 0xffffffffffffffff
print(f"{h:016x}")
PY
)"

work="$(mktemp -d /tmp/myhomo-archpkg.XXXXXX)"
sed \
    -e "s/^pkgver=.*/pkgver=$version/" \
    -e "s/^_kernel_fingerprint=.*/_kernel_fingerprint=$fingerprint/" \
    "$template" > "$work/PKGBUILD"
cp "$binary" "$work/myhomo"
cp "$kernel" "$work/concord"
cp "$root/packaging/arch/myhomo.install" "$work/myhomo.install"
cp "$root/packaging/arch/myhomo.desktop" "$work/myhomo.desktop"
cp "$root/packaging/arch/myhomo.svg" "$work/myhomo.svg"
for size in "${hicolor_sizes[@]}"; do
    cp "$root/packaging/arch/hicolor/${size}x${size}/apps/myhomo.png" "$work/myhomo-${size}.png"
done

(
    cd "$work"
    PKGDEST="$work" makepkg --force --noconfirm
)

pkg="$(find "$work" -maxdepth 1 -type f -name "myhomo-${version}-*.pkg.tar.zst" -print -quit)"
if [[ -z "$pkg" ]]; then
    echo "未找到 makepkg 生成的软件包（$work）" >&2
    exit 1
fi

dist="$root/dist"
mkdir -p "$dist"
pkg_name="$(basename "$pkg")"
cp "$pkg" "$dist/$pkg_name"
hash="$(sha256sum "$dist/$pkg_name" | awk '{ print $1 }')"
printf '%s  %s\n' "$hash" "$pkg_name" > "$dist/$pkg_name.sha256"

echo "Built $dist/$pkg_name"
echo "SHA256: $hash"
