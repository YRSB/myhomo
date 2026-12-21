#!/usr/bin/env bash
# 抓取上游最新 Concord Linux 可执行文件，校验 SHA256SUMS 并写入
# resources/bin/concord 与 resources/kernel-release.txt。
#
# 默认按当前架构选择 glibc 动态构建（上游 musl 产物仍依赖 /lib/ld-musl*）；
# Alpine 等 musl 系统可用 TARGET 覆盖，例如：
#   TARGET=x86_64-unknown-linux-musl ./scripts/fetch-concord.sh
set -euo pipefail

REPOSITORY="${REPOSITORY:-concord-net/concord}"

if [[ -z "${TARGET:-}" ]]; then
    case "$(uname -m)" in
        x86_64|amd64) arch=x86_64 ;;
        aarch64|arm64) arch=aarch64 ;;
        *)
            echo "不支持的架构：$(uname -m)（可用 TARGET 指定上游三元组）" >&2
            exit 1
            ;;
    esac
    TARGET="${arch}-unknown-linux-gnu"
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin_dir="$root/resources/bin"
output="$bin_dir/concord"
download="$bin_dir/concord.download"
meta_file="$root/resources/kernel-release.txt"

curl_args=(
    -fsSL
    -H "Accept: application/vnd.github+json"
    -H "X-GitHub-Api-Version: 2022-11-28"
    -H "User-Agent: myhomo-linux-fetch"
)
token="${GITHUB_TOKEN:-${GH_TOKEN:-}}"
if [[ -n "$token" ]]; then
    curl_args+=(-H "Authorization: Bearer $token")
fi

release_json="$(curl "${curl_args[@]}" \
    "https://api.github.com/repos/$REPOSITORY/releases/latest")"

mapfile -t info < <(python3 - "$TARGET" "$release_json" <<'PY'
import json
import sys

release = json.loads(sys.argv[2])
target = sys.argv[1]
tag = release.get("tag_name") or ""
if not tag:
    raise SystemExit("上游发布缺少 tag_name")
assets = release.get("assets", [])
asset_name = next(
    (
        asset["name"]
        for asset in assets
        if asset["name"].startswith("concord-")
        and asset["name"].endswith("-" + target)
        and not asset["name"].endswith((".tar.gz", ".zip"))
    ),
    None,
)
if not asset_name:
    raise SystemExit(f"上游发布 {tag} 中没有 {target} 可执行文件")
asset_url = next(asset["browser_download_url"] for asset in assets if asset["name"] == asset_name)
sums_url = next(
    (asset["browser_download_url"] for asset in assets if asset["name"] == "SHA256SUMS"),
    "",
)
print(tag)
print(asset_name)
print(asset_url)
print(sums_url)
PY
)

if [[ "${#info[@]}" -lt 3 ]]; then
    echo "解析上游发布信息失败" >&2
    exit 1
fi

tag="${info[0]}"
asset_name="${info[1]}"
asset_url="${info[2]}"
sums_url="${info[3]:-}"

if [[ -z "$sums_url" ]]; then
    echo "上游发布 $tag 缺少 SHA256SUMS" >&2
    exit 1
fi

sums_content="$(curl "${curl_args[@]}" "$sums_url")"
expected="$(printf '%s\n' "$sums_content" | awk -v name="$asset_name" '$2 == name { print tolower($1); exit }')"
if [[ -z "$expected" ]]; then
    echo "SHA256SUMS 中未找到 $asset_name" >&2
    exit 1
fi

mkdir -p "$bin_dir"
curl "${curl_args[@]}" "$asset_url" -o "$download"
actual="$(sha256sum "$download" | awk '{ print tolower($1) }')"
if [[ "$actual" != "$expected" ]]; then
    echo "SHA256 校验失败：期望 $expected，实际 $actual" >&2
    exit 1
fi

chmod 755 "$download"
mv "$download" "$output"
printf '%s\n' "$tag" > "$meta_file"

echo "Fetched Concord $tag ($asset_name)"
echo "SHA256: $actual"
echo "Wrote $output"
echo "Wrote $meta_file"
