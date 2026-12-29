#!/usr/bin/env python3
"""拆账 target/ 大小。口径 MiB=bytes/1024/1024。用例 python scripts/measure-target-size.py [target_dir] [--json out.json]"""
import argparse
import json
import sys
from collections import defaultdict
from pathlib import Path

CARGO_TOP = {"debug", "release", "doc", "tmp", "package", "CACHEDIR.TAG", ".rustc_info.json"}


def mib(n):
    return n / 1024 / 1024


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("target", nargs="?", default="target")
    ap.add_argument("--json", default="")
    ap.add_argument("--topn", type=int, default=30)
    args = ap.parse_args()

    root = Path(args.target)
    if not root.exists():
        print(f"不存在: {root}", file=sys.stderr)
        return 2

    total = 0
    unique_total = 0
    seen_inode = set()
    count = 0
    by_top = defaultdict(int)
    by_top_count = defaultdict(int)
    by_profile_sub = defaultdict(int)
    by_ext = defaultdict(int)
    by_ext_count = defaultdict(int)
    by_profile_ext = defaultdict(int)
    top_files = []

    for p in root.rglob("*"):
        if not p.is_file():
            continue
        st = p.stat()
        size = st.st_size
        total += size
        inode_key = (st.st_dev, st.st_ino)
        if st.st_nlink <= 1 or inode_key not in seen_inode:
            unique_total += size
            seen_inode.add(inode_key)
        count += 1
        rel = p.relative_to(root)
        parts = rel.parts
        top = parts[0]
        by_top[top] += size
        by_top_count[top] += 1
        profile = top
        sub = parts[1] if len(parts) > 2 else ("(profile 直属文件)" if len(parts) == 2 else "(根目录文件)")
        by_profile_sub[f"{profile}/{sub}"] += size
        ext = p.suffix.lower() if p.suffix else "(无扩展名)"
        by_ext[ext] += size
        by_ext_count[ext] += 1
        by_profile_ext[f"{profile} {ext}"] += size
        top_files.append((size, str(rel).replace("\\", "/")))
    top_files.sort(reverse=True)

    def table(rows, label="MiB", extra=None):
        lines = [f"| 项 | 文件数 | MiB | 占比 |", "|---|---:|---:|---:|"]
        for name, size in rows:
            n = by_top_count.get(name, by_ext_count.get(name, "")) if extra is None else extra.get(name, "")
            lines.append(f"| {name} | {n} | {mib(size):.1f} | {size/total*100:.1f}% |" if total else f"| {name} | {n} | {mib(size):.1f} | - |")
        return "\n".join(lines)

    non_cargo = {k: v for k, v in by_top.items() if k not in CARGO_TOP}
    cargo_bytes = total - sum(non_cargo.values())

    print(f"# target 拆账: {root}")
    print(f"逻辑总量 {mib(total):.1f} MiB ({total} bytes), 文件 {count} 个")
    print(f"实际占用(硬链接去重) {mib(unique_total):.1f} MiB, 硬链接重复计入 {mib(total-unique_total):.1f} MiB")
    print()
    print("## 按顶层")
    rows = sorted(by_top.items(), key=lambda kv: -kv[1])
    print(table(rows))
    print()
    print("## 按 profile/子目录")
    lines = ["| 项 | MiB | 占比 |", "|---|---:|---:|"]
    for name, size in sorted(by_profile_sub.items(), key=lambda kv: -kv[1])[:30]:
        lines.append(f"| {name} | {mib(size):.1f} | {size/total*100:.1f}% |")
    print("\n".join(lines))
    print()
    print("## 按文件类型")
    print(table(sorted(by_ext.items(), key=lambda kv: -kv[1])))
    print()
    print("## Top 大文件")
    lines = ["| MiB | 路径 |", "|---:|---|"]
    for size, rel in top_files[: args.topn]:
        lines.append(f"| {mib(size):.1f} | {rel} |")
    print("\n".join(lines))
    print()
    print("## 非 Cargo 产物")
    lines = ["| 项 | 文件数 | MiB | 占比 |", "|---|---:|---:|---:|"]
    for name, size in sorted(non_cargo.items(), key=lambda kv: -kv[1]):
        lines.append(f"| {name} | {by_top_count[name]} | {mib(size):.1f} | {size/total*100:.1f}% |")
    lines.append(f"| 非 Cargo 合计 | {sum(by_top_count[k] for k in non_cargo)} | {mib(sum(non_cargo.values())):.1f} | {sum(non_cargo.values())/total*100:.1f}% |")
    lines.append(f"| Cargo 产物合计 | {count - sum(by_top_count[k] for k in non_cargo)} | {mib(cargo_bytes):.1f} | {cargo_bytes/total*100:.1f}% |")
    print("\n".join(lines))

    if args.json:
        data = {
            "target": str(root), "total_bytes": total, "total_mib": mib(total), "unique_bytes": unique_total, "unique_mib": mib(unique_total), "file_count": count,
            "by_top": {k: {"bytes": v, "mib": mib(v), "files": by_top_count[k]} for k, v in sorted(by_top.items(), key=lambda kv: -kv[1])},
            "by_profile_sub": {k: {"bytes": v, "mib": mib(v)} for k, v in sorted(by_profile_sub.items(), key=lambda kv: -kv[1])},
            "by_ext": {k: {"bytes": v, "mib": mib(v), "files": by_ext_count[k]} for k, v in sorted(by_ext.items(), key=lambda kv: -kv[1])},
            "by_profile_ext": {k: {"bytes": v, "mib": mib(v)} for k, v in sorted(by_profile_ext.items(), key=lambda kv: -kv[1])},
            "non_cargo": {k: {"bytes": v, "mib": mib(v), "files": by_top_count[k]} for k, v in sorted(non_cargo.items(), key=lambda kv: -kv[1])},
            "top_files": [{"mib": mib(s), "bytes": s, "path": r} for s, r in top_files[: args.topn]],
        }
        Path(args.json).write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")
        print(f"\nJSON 已写 {args.json}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
