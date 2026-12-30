#!/usr/bin/env python3
"""Linux harness for the verify-myhomo skill.

Launches the GPUI app in an isolated XDG data tree and network namespace,
drives it through the AT-SPI accessibility tree, captures evidence under
target-aux/verify-runs/<run>/artifacts/, and cleans up the recorded process.

Subcommands: preflight, launch, doctor, inspect, drive, wait-for, screenshot,
capture, seal, stop. Matches the Windows helper's intent; Windows Sandbox,
winapp and PowerShell files are untouched.
"""

from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time
import warnings
from datetime import datetime
from pathlib import Path

REPO = Path(__file__).resolve().parents[4]
DEFAULT_EXE = REPO / "target" / "debug" / "myhomo"
RUNS_ROOT = REPO / "target-aux" / "verify-runs"
SEED_SETTINGS = {
    "auto_start": False,
    "check_updates_on_startup": False,
    "auto_launch": False,
    "silent_launch": False,
    "hotkeys_enabled": False,
    "system_proxy": False,
    "tun": False,
    "close_to_tray": False,
    "follow_system": False,
    "dark": False,
    "pure_black": False,
    "theme": 0,
    "rail_expanded": False,
    "mixed_port": 38910,
    "controller_port": 38911,
    "secret": "verify-secret",
    "selected_profile": None,
}
SEED_MIXED_PORT = 38910
SEED_CONTROLLER_PORT = 38911
HOST_DEFAULT_PORTS = {7890, 19090}
ATSPI_POLL_SECONDS = 0.15


def die(message: str, code: int = 1) -> None:
    print(f"FAIL: {message}", file=sys.stderr)
    raise SystemExit(code)


def info(message: str) -> None:
    print(message)


def now_iso() -> str:
    return datetime.now().astimezone().isoformat(timespec="seconds")


def json_sha(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def run(cmd: list[str], timeout: float = 30, cwd: Path | None = None) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        cmd,
        cwd=str(cwd) if cwd else None,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        timeout=timeout,
    )


def which(name: str) -> str | None:
    return shutil.which(name)


def gdbus(args: list[str]) -> subprocess.CompletedProcess[str]:
    return run(["gdbus", *args], timeout=10)


def a11y_get_enabled() -> bool | None:
    result = gdbus(
        [
            "call", "--session", "--dest", "org.a11y.Bus", "--object-path", "/org/a11y/bus",
            "--method", "org.freedesktop.DBus.Properties.Get", "org.a11y.Status", "IsEnabled",
        ]
    )
    if result.returncode != 0:
        return None
    text = result.stdout.strip()
    if "<true>" in text:
        return True
    if "<false>" in text:
        return False
    return None


def a11y_set_enabled(enabled: bool) -> None:
    value = "<true>" if enabled else "<false>"
    result = gdbus(
        [
            "call", "--session", "--dest", "org.a11y.Bus", "--object-path", "/org/a11y/bus",
            "--method", "org.freedesktop.DBus.Properties.Set", "org.a11y.Status", "IsEnabled", value,
        ]
    )
    if result.returncode != 0:
        die(f"cannot set org.a11y.Status IsEnabled={enabled}: {result.stderr.strip()}")


def load_atspi():
    try:
        import gi

        gi.require_version("Atspi", "2.0")
        from gi.repository import Atspi

        return Atspi
    except Exception as exc:  # pragma: no cover - host prerequisite
        die(f"python3 gi Atspi unavailable: {exc}")


def proc_stat(pid: int) -> tuple[str, int] | None:
    """Return (comm, starttime) from /proc/<pid>/stat, or None if gone."""
    try:
        raw = Path(f"/proc/{pid}/stat").read_text()
    except OSError:
        return None
    close = raw.rfind(")")
    if close < 0:
        return None
    comm = raw[raw.find("(") + 1:close]
    fields = raw[close + 2:].split()
    try:
        return comm, int(fields[19])
    except (IndexError, ValueError):
        return None


def proc_cmdline(pid: int) -> str:
    try:
        return Path(f"/proc/{pid}/cmdline").read_bytes().replace(b"\0", b" ").decode(errors="replace").strip()
    except OSError:
        return ""


def proc_children(ppid: int) -> list[tuple[int, str, int]]:
    children: list[tuple[int, str, int]] = []
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        pid = int(entry.name)
        try:
            raw = (entry / "stat").read_text()
        except OSError:
            continue
        close = raw.rfind(")")
        if close < 0:
            continue
        comm = raw[raw.find("(") + 1:close]
        fields = raw[close + 2:].split()
        try:
            if int(fields[1]) == ppid:
                children.append((pid, comm, int(fields[19])))
        except (IndexError, ValueError):
            continue
    return children


def pid_alive(pid: int, starttime: int | None = None) -> bool:
    stat = proc_stat(pid)
    if stat is None:
        return False
    if starttime is not None and stat[1] != starttime:
        return False
    return True


def read_run(run_dir: Path) -> dict:
    path = run_dir / "run.json"
    if not path.exists():
        die(f"run.json not found under {run_dir}")
    try:
        return json.loads(path.read_text())
    except Exception as exc:
        die(f"invalid run.json: {exc}")
        raise


def write_json(path: Path, payload: dict) -> None:
    tmp = path.with_suffix(path.suffix + ".tmp")
    tmp.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n")
    tmp.replace(path)


def relative_under(base: Path, name: str, label: str) -> Path:
    rel = Path(name)
    if rel.is_absolute() or ".." in rel.parts:
        die(f"{label} must be a relative path without '..': {name}")
    target = (base / rel).resolve()
    base_resolved = base.resolve()
    if target != base_resolved and base_resolved not in target.parents:
        die(f"{label} escapes {base}: {name}")
    return target


# --- AT-SPI tree ---------------------------------------------------------


def atspi_apps(atspi):
    desktop = atspi.get_desktop(0)
    apps = []
    try:
        count = desktop.get_child_count()
    except Exception:
        return apps
    for index in range(count):
        try:
            app = desktop.get_child_at_index(index)
        except Exception:
            continue
        if app is not None:
            apps.append(app)
    return apps


def find_app(atspi, pid: int, timeout: float = 0.0):
    deadline = time.monotonic() + timeout
    while True:
        for app in atspi_apps(atspi):
            try:
                if app.get_process_id() == pid:
                    return app
            except Exception:
                continue
        if time.monotonic() >= deadline:
            return None
        time.sleep(ATSPI_POLL_SECONDS)


def node_actions(node) -> list[str]:
    actions: list[str] = []
    try:
        iface = node.get_action_iface()
    except Exception:
        return actions
    if iface is None:
        return actions
    try:
        count = iface.get_n_actions()
    except Exception:
        return actions
    for index in range(count):
        try:
            actions.append(iface.get_action_name(index))
        except Exception:
            pass
    return actions


STATE_NAMES = ("selected", "checked", "focused", "enabled", "visible", "showing", "pressed", "expanded", "disabled")


def node_states(atspi, node) -> list[str]:
    states: list[str] = []
    try:
        state_set = node.get_state_set()
    except Exception:
        return states
    for name in STATE_NAMES:
        try:
            state = getattr(atspi.StateType, name.upper())
            if state_set.contains(state):
                states.append(name)
        except Exception:
            continue
    return states


def node_extents(atspi, node) -> dict | None:
    try:
        rect = node.get_extents(atspi.CoordType.SCREEN)
        return {"x": rect.x, "y": rect.y, "width": rect.width, "height": rect.height}
    except Exception:
        return None


def walk_tree(atspi, node, depth: int = 0, out: list | None = None, max_depth: int = 40, max_nodes: int = 8000) -> list:
    if out is None:
        out = []
    if len(out) >= max_nodes:
        return out
    try:
        role = node.get_role_name()
        name = node.get_name() or ""
    except Exception:
        return out
    out.append(
        {
            "depth": depth,
            "role": role,
            "name": name,
            "actions": node_actions(node),
            "states": node_states(atspi, node),
            "extents": node_extents(atspi, node),
        }
    )
    if depth >= max_depth:
        return out
    try:
        count = node.get_child_count()
    except Exception:
        return out
    for index in range(count):
        if len(out) >= max_nodes:
            break
        try:
            child = node.get_child_at_index(index)
        except Exception:
            continue
        if child is not None:
            walk_tree(atspi, child, depth + 1, out, max_depth, max_nodes)
    return out


def tree_for_pid(atspi, pid: int) -> dict:
    app = find_app(atspi, pid, timeout=0.0)
    if app is None:
        die(f"no AT-SPI application with pid {pid}; run doctor --run-dir <runDir>")
    nodes = walk_tree(atspi, app)
    frames = [n["name"] for n in nodes if n["role"] == "frame"]
    return {
        "capturedAt": now_iso(),
        "pid": pid,
        "application": app.get_name(),
        "frames": frames,
        "nodeCount": len(nodes),
        "nodes": nodes,
    }


def role_matches(role: str, wanted: str | None) -> bool:
    return wanted is None or role.strip().lower() == wanted.strip().lower()


def find_matches(nodes: list[dict], selector: str, role: str | None) -> list[dict]:
    return [n for n in nodes if n["name"] == selector and role_matches(n["role"], role)]


def near_candidates(nodes: list[dict], selector: str, limit: int = 12) -> str:
    found = []
    needle = selector.lower()
    for node in nodes:
        if needle in node["name"].lower():
            found.append(f"{node['role']}: {node['name']!r}")
        if len(found) >= limit:
            break
    if not found:
        return "no node name contains the selector"
    return "near matches: " + "; ".join(found)


def describe_match(node: dict) -> str:
    return f"role={node['role']!r} name={node['name']!r} actions={node['actions']} states={node['states']}"


def resolve_unique(atspi, pid: int, selector: str, role: str | None, timeout: float):
    deadline = time.monotonic() + timeout
    last_nodes: list[dict] = []
    while True:
        tree = tree_for_pid(atspi, pid)
        last_nodes = tree["nodes"]
        matches = find_matches(last_nodes, selector, role)
        if len(matches) == 1:
            return matches[0], last_nodes
        if len(matches) > 1:
            lines = "\n  ".join(describe_match(node) for node in matches[:10])
            die(f"selector {selector!r} is ambiguous ({len(matches)} matches):\n  {lines}")
        if time.monotonic() >= deadline:
            die(f"selector {selector!r} (role={role!r}) not found; {near_candidates(last_nodes, selector)}")
        time.sleep(ATSPI_POLL_SECONDS)


def wait_for_name(atspi, pid: int, selector: str, role: str | None, timeout: float) -> dict:
    deadline = time.monotonic() + timeout
    last_nodes: list[dict] = []
    while True:
        tree = tree_for_pid(atspi, pid)
        last_nodes = tree["nodes"]
        matches = find_matches(last_nodes, selector, role)
        if matches:
            return {"selector": selector, "role": role, "count": len(matches), "first": matches[0]}
        if time.monotonic() >= deadline:
            die(f"timed out waiting for {selector!r} (role={role!r}); {near_candidates(last_nodes, selector)}")
        time.sleep(ATSPI_POLL_SECONDS)


# --- X11 geometry and screenshots ---------------------------------------


class XWindowAttributes(ctypes.Structure):
    _fields_ = [
        ("x", ctypes.c_int), ("y", ctypes.c_int), ("width", ctypes.c_int), ("height", ctypes.c_int),
        ("border_width", ctypes.c_int), ("depth", ctypes.c_int), ("visual", ctypes.c_void_p),
        ("root", ctypes.c_ulong), ("class_", ctypes.c_int), ("bit_gravity", ctypes.c_int),
        ("win_gravity", ctypes.c_int), ("backing_store", ctypes.c_int), ("backing_planes", ctypes.c_ulong),
        ("backing_pixel", ctypes.c_ulong), ("save_under", ctypes.c_int), ("colormap", ctypes.c_ulong),
        ("map_installed", ctypes.c_int), ("map_state", ctypes.c_int), ("all_event_masks", ctypes.c_long),
        ("your_event_mask", ctypes.c_long), ("do_not_propagate_mask", ctypes.c_long),
        ("override_redirect", ctypes.c_int), ("screen", ctypes.c_void_p),
    ]


def x11_geometry(window_id: int) -> dict | None:
    lib = ctypes.CDLL("libX11.so.6")
    lib.XOpenDisplay.restype = ctypes.c_void_p
    lib.XOpenDisplay.argtypes = [ctypes.c_char_p]
    display = lib.XOpenDisplay(None)
    if not display:
        return None
    try:
        attrs = XWindowAttributes()
        lib.XGetWindowAttributes.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(XWindowAttributes)]
        if not lib.XGetWindowAttributes(display, window_id, ctypes.byref(attrs)):
            return None
        root_x = ctypes.c_int()
        root_y = ctypes.c_int()
        child = ctypes.c_ulong()
        lib.XTranslateCoordinates.argtypes = [
            ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_int, ctypes.c_int,
            ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_ulong),
        ]
        if not lib.XTranslateCoordinates(
            display, window_id, attrs.root, 0, 0,
            ctypes.byref(root_x), ctypes.byref(root_y), ctypes.byref(child),
        ):
            return None
        return {"x": root_x.value, "y": root_y.value, "width": attrs.width, "height": attrs.height}
    finally:
        lib.XCloseDisplay.argtypes = [ctypes.c_void_p]
        lib.XCloseDisplay(display)


def x11_windows_for_pid(pid: int) -> list[tuple[int, dict]]:
    if not which("xprop"):
        return []
    root = run(["xprop", "-root", "_NET_CLIENT_LIST"])
    if root.returncode != 0:
        return []
    ids = [int(token, 16) for token in re.findall(r"0x[0-9a-fA-F]+", root.stdout)]
    windows: list[tuple[int, dict]] = []
    for wid in ids:
        prop = run(["xprop", "-id", hex(wid), "_NET_WM_PID"])
        if prop.returncode != 0:
            continue
        match = re.search(r"=\s*(\d+)", prop.stdout)
        if not match or int(match.group(1)) != pid:
            continue
        geometry = x11_geometry(wid)
        if geometry:
            windows.append((wid, geometry))
    windows.sort(key=lambda item: item[1]["width"] * item[1]["height"], reverse=True)
    return windows


def main_window_rect(pid: int) -> tuple[int, dict]:
    windows = x11_windows_for_pid(pid)
    if not windows:
        die(f"no X11 window with _NET_WM_PID={pid}; is DISPLAY/XWayland available?")
    return windows[0]


def take_screenshot(run_meta: dict, out_rel: str) -> tuple[Path, dict]:
    artifacts = Path(run_meta["artifacts"])
    destination = relative_under(artifacts, out_rel, "Out")
    destination.parent.mkdir(parents=True, exist_ok=True)
    wid, rect = main_window_rect(int(run_meta["pid"]))
    spectacle = which("spectacle")
    if not spectacle:
        die("spectacle not found; install it or extend the Linux harness screenshot path")
    crop_tool = which("magick") or which("convert")
    if not crop_tool:
        die("ImageMagick (magick/convert) not found")
    full = artifacts / f".screenshot-full-{os.getpid()}.png"
    try:
        result = run([spectacle, "-b", "-n", "-f", "-o", str(full)], timeout=30)
        if result.returncode != 0 or not full.exists():
            die(f"spectacle failed: {result.stderr.strip() or result.stdout.strip()}")
        x = max(0, rect["x"])
        y = max(0, rect["y"])
        crop = f"{rect['width']}x{rect['height']}+{x}+{y}"
        crop_result = run([crop_tool, str(full), "-crop", crop, "+repage", str(destination)], timeout=30)
        if crop_result.returncode != 0 or not destination.exists():
            die(f"crop failed: {crop_result.stderr.strip()}")
    finally:
        full.unlink(missing_ok=True)
    return destination, {"window": hex(wid), **rect}


# --- Proof assessment ----------------------------------------------------


def assess_proof(run_dir: Path) -> dict:
    artifacts = run_dir / "artifacts"
    pngs = sorted(p for p in artifacts.glob("*.png") if p.is_file()) if artifacts.is_dir() else []
    a11y = sorted(p for p in artifacts.glob("*.a11y.json") if p.is_file()) if artifacts.is_dir() else []
    captures = (
        sorted(p for p in artifacts.glob("*.json") if p.is_file() and not p.name.endswith(".a11y.json"))
        if artifacts.is_dir()
        else []
    )
    missing: list[str] = []
    if not pngs:
        missing.append("a screenshot (*.png)")
    if not a11y:
        missing.append("an accessibility tree snapshot (*.a11y.json)")
    if not captures:
        missing.append("a captured JSON file (*.json, not *.a11y.json)")
    return {
        "complete": not missing,
        "missing": missing,
        "counts": {"png": len(pngs), "a11y": len(a11y), "captureJson": len(captures)},
        "inventory": [p.relative_to(artifacts).as_posix() for p in [*pngs, *a11y, *captures]],
    }


def write_proof(run_dir: Path, run: dict) -> dict:
    assessment = assess_proof(run_dir)
    artifacts = run_dir / "artifacts"
    entries = []
    if artifacts.is_dir():
        for path in sorted(p for p in artifacts.rglob("*") if p.is_file()):
            entries.append(
                {
                    "path": path.relative_to(artifacts).as_posix(),
                    "bytes": path.stat().st_size,
                    "sha256": json_sha(path),
                }
            )
    capabilities = None
    cap_path = run_dir / "capabilities.json"
    if cap_path.exists():
        try:
            capabilities = json.loads(cap_path.read_text())
        except Exception:
            capabilities = None
    proof = {
        "sealedAt": now_iso(),
        "complete": assessment["complete"],
        "missing": assessment["missing"],
        "counts": assessment["counts"],
        "inputMode": (capabilities or {}).get("inputMode"),
        "capabilities": capabilities,
        "artifacts": entries,
    }
    write_json(run_dir / "proof.json", proof)
    return proof


# --- Commands ------------------------------------------------------------


def cmd_preflight(_args) -> int:
    failures: list[str] = []

    def check(label: str, action) -> None:
        try:
            detail = action()
        except Exception as exc:
            failures.append(f"{label}: {exc}")
            info(f"[FAIL] {label}: {exc}")
            return
        info(f"[ OK ] {label}{': ' + str(detail) if detail else ''}")

    if not sys.platform.startswith("linux"):
        failures.append("not Linux")
        info("[FAIL] platform: not Linux")
    else:
        info("[ OK ] platform: Linux")

    def check_display():
        if not os.environ.get("DISPLAY"):
            raise RuntimeError("DISPLAY is empty; the app needs X11/XWayland")
        return os.environ["DISPLAY"]

    check("DISPLAY", check_display)

    def check_unshare():
        exe = which("unshare")
        if not exe:
            raise RuntimeError("unshare not found")
        result = run([exe, f"--map-user={os.getuid()}", f"--map-group={os.getgid()}", "-n", "true"], timeout=10)
        if result.returncode != 0:
            raise RuntimeError(result.stderr.strip() or "unprivileged user+network namespace refused")
        return "user+network namespace"

    check("unshare netns", check_unshare)

    def check_atspi():
        atspi = load_atspi()
        return type(atspi).__name__

    check("python3 gi Atspi", check_atspi)

    def check_a11y_bus():
        gdb = which("gdbus")
        if not gdb:
            raise RuntimeError("gdbus not found")
        result = gdbus(
            [
                "call", "--session", "--dest", "org.a11y.Bus", "--object-path", "/org/a11y/bus",
                "--method", "org.a11y.Bus.GetAddress",
            ]
        )
        if result.returncode != 0:
            raise RuntimeError(result.stderr.strip())
        return result.stdout.strip()

    check("org.a11y.Bus", check_a11y_bus)

    for tool in ("xprop", "spectacle", "cargo"):
        def check_tool(name=tool):
            path = which(name)
            if not path:
                raise RuntimeError("not found on PATH")
            return path

        check(tool, check_tool)

    def check_crop():
        path = which("magick") or which("convert")
        if not path:
            raise RuntimeError("ImageMagick magick/convert not found")
        return path

    check("image crop tool", check_crop)

    def check_x11():
        lib = ctypes.CDLL("libX11.so.6")
        lib.XOpenDisplay.restype = ctypes.c_void_p
        lib.XOpenDisplay.argtypes = [ctypes.c_char_p]
        display = lib.XOpenDisplay(None)
        if not display:
            raise RuntimeError("XOpenDisplay failed")
        lib.XCloseDisplay.argtypes = [ctypes.c_void_p]
        lib.XCloseDisplay(display)
        return "X11 query ok"

    check("libX11", check_x11)

    enabled = a11y_get_enabled()
    info(f"[INFO] org.a11y.Status IsEnabled={enabled}")
    if failures:
        info(f"PREFLIGHT FAILED: {len(failures)} check(s) failed")
        return 1
    info("PREFLIGHT OK")
    return 0


def cmd_launch(args) -> int:
    if not sys.platform.startswith("linux"):
        die("launch is for Linux; use verify-myhomo.ps1 on Windows")
    if not os.environ.get("DISPLAY"):
        die("DISPLAY is empty; launch needs an X11/XWayland display")

    exe = Path(args.exe).resolve() if args.exe else DEFAULT_EXE
    if not args.exe and not args.skip_build:
        info(f"building {exe} with cargo build --locked --bin myhomo")
        result = run(["cargo", "build", "--locked", "--bin", "myhomo"], timeout=1800, cwd=REPO)
        if result.returncode != 0:
            sys.stderr.write(result.stdout[-4000:] + result.stderr[-4000:])
            die("cargo build --locked --bin myhomo failed")
    if not exe.exists():
        die(f"binary not found: {exe}")

    if args.run_dir:
        run_dir = Path(args.run_dir).resolve()
    else:
        stamp = datetime.now().strftime("%Y%m%d-%H%M%S")
        run_dir = RUNS_ROOT / stamp
        suffix = 2
        while run_dir.exists():
            run_dir = RUNS_ROOT / f"{stamp}-{suffix}"
            suffix += 1
    if (run_dir / "run.json").exists():
        die(f"run dir already holds a run: {run_dir}")

    xdg_root = run_dir / "xdg"
    xdg_config = xdg_root / "config"
    xdg_cache = xdg_root / "cache"
    xdg_data = xdg_root / "data"
    data_dir = xdg_config / "myhomo"
    artifacts = run_dir / "artifacts"
    for directory in (data_dir, xdg_cache, xdg_data, artifacts, run_dir / "seed" / "myhomo"):
        directory.mkdir(parents=True, exist_ok=True)
    seed_text = json.dumps(SEED_SETTINGS, ensure_ascii=False, indent=2) + "\n"
    (run_dir / "seed" / "myhomo" / "settings.json").write_text(seed_text)
    (data_dir / "settings.json").write_text(seed_text)

    was_enabled = a11y_get_enabled()
    if was_enabled is None:
        die("cannot query org.a11y.Status IsEnabled; run preflight")
    changed_a11y = False
    if not was_enabled:
        a11y_set_enabled(True)
        changed_a11y = True
        deadline = time.monotonic() + 5
        while a11y_get_enabled() is not True and time.monotonic() < deadline:
            time.sleep(0.1)
        if a11y_get_enabled() is not True:
            die("org.a11y.Status IsEnabled did not flip to true")

    env_args = [
        f"XDG_CONFIG_HOME={xdg_config}",
        f"XDG_CACHE_HOME={xdg_cache}",
        f"XDG_DATA_HOME={xdg_data}",
        "MYHOMO_BACKEND=x11",
    ]
    cmd = [
        "unshare",
        f"--map-user={os.getuid()}",
        f"--map-group={os.getgid()}",
        "-n",
        "env",
        *env_args,
        str(exe),
    ]
    log_path = run_dir / "app.log"
    with log_path.open("wb") as log_handle:
        proc = subprocess.Popen(
            cmd,
            cwd=str(REPO),
            stdin=subprocess.DEVNULL,
            stdout=log_handle,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
    pid = proc.pid
    (run_dir / "pid.txt").write_text(f"{pid}\n")

    def fail_launch(message: str) -> None:
        if pid_alive(pid):
            try:
                os.kill(pid, signal.SIGTERM)
            except OSError:
                pass
            deadline = time.monotonic() + 3
            while pid_alive(pid) and time.monotonic() < deadline:
                time.sleep(0.1)
            if pid_alive(pid):
                try:
                    os.kill(pid, signal.SIGKILL)
                except OSError:
                    pass
        if changed_a11y:
            a11y_set_enabled(False)
        tail = ""
        try:
            tail = log_path.read_text(errors="replace")[-2000:]
        except OSError:
            pass
        die(f"{message}\napp.log:\n{tail}")

    stat = proc_stat(pid)
    starttime = stat[1] if stat else None
    git_head = ""
    try:
        git_head = run(["git", "rev-parse", "HEAD"], cwd=REPO, timeout=10).stdout.strip()
    except Exception:
        pass
    run_meta = {
        "platform": "linux",
        "createdAt": now_iso(),
        "runDir": str(run_dir),
        "artifacts": str(artifacts),
        "exe": str(exe),
        "exeSha256": json_sha(exe),
        "gitHead": git_head,
        "backend": "x11",
        "pid": pid,
        "pidStartTime": starttime,
        "xdgRoot": str(xdg_root),
        "xdgConfigHome": str(xdg_config),
        "dataDir": str(data_dir),
        "seedDir": str(run_dir / "seed" / "myhomo"),
        "unshareNetns": True,
        "a11yWasEnabled": was_enabled,
        "a11yEnabledByLaunch": changed_a11y,
    }
    write_json(run_dir / "run.json", run_meta)

    atspi = load_atspi()
    app = find_app(atspi, pid, timeout=20.0)
    if app is None:
        fail_launch(f"AT-SPI application with pid {pid} did not appear within 20s")
    if not pid_alive(pid, starttime):
        fail_launch(f"app process {pid} exited before the main window appeared")

    info(f"RUN_DIR={run_dir}")
    info(f"PID={pid}")
    info(f"ARTIFACTS={artifacts}")
    info(f"DATA_DIR={data_dir}")
    info(f"A11Y_APP_PID={pid}")
    info("UI_TARGET=atspi:pid")
    return 0


def cmd_doctor(args) -> int:
    run_dir = Path(args.run_dir).resolve()
    run = read_run(run_dir)
    if run.get("platform") != "linux":
        die(f"not a Linux run: {run_dir}")
    failures: list[str] = []

    def fail(message: str) -> None:
        failures.append(message)
        info(f"FAIL: {message}")

    artifacts = Path(run.get("artifacts", ""))
    if not artifacts.is_dir():
        fail(f"artifact directory missing: {artifacts}")

    xdg_root = Path(run.get("xdgRoot", "")).resolve()
    data_dir = Path(run.get("dataDir", "")).resolve()
    if xdg_root != run_dir and run_dir.resolve() not in xdg_root.parents:
        fail(f"isolated xdg root escapes run dir: {xdg_root}")
    if data_dir.name != "myhomo" or (xdg_root not in data_dir.parents):
        fail(f"data dir is not the isolated xdg data dir: {data_dir}")

    exe = Path(run.get("exe", ""))
    if not exe.exists():
        fail(f"recorded executable missing: {exe}")
    elif json_sha(exe) != run.get("exeSha256"):
        fail(f"executable hash changed since launch: {exe}")

    pid = int(run.get("pid", 0))
    starttime = run.get("pidStartTime")
    if not pid_alive(pid, starttime):
        fail(f"recorded pid {pid} is not running (or pid was reused)")
    else:
        cmdline = proc_cmdline(pid)
        if str(exe) not in cmdline:
            fail(f"running pid {pid} cmdline does not match recorded exe: {cmdline!r}")

    settings_path = data_dir / "settings.json"
    settings: dict = {}
    if not settings_path.exists():
        fail(f"settings.json missing in isolated data dir: {settings_path}")
    else:
        try:
            settings = json.loads(settings_path.read_text())
        except Exception as exc:
            fail(f"settings.json is not valid JSON: {exc}")
    if settings:
        mixed = settings.get("mixed_port")
        controller = settings.get("controller_port")
        if mixed in HOST_DEFAULT_PORTS:
            fail(f"mixed_port {mixed!r} matches host default; state leaked from real profile")
        if controller in HOST_DEFAULT_PORTS:
            fail(f"controller_port {controller!r} matches host default; state leaked from real profile")
        if mixed != SEED_MIXED_PORT or controller != SEED_CONTROLLER_PORT:
            fail(f"seeded ports changed: mixed_port={mixed!r}, controller_port={controller!r}")

    atspi = load_atspi()
    app = find_app(atspi, pid, timeout=0.0) if pid_alive(pid, starttime) else None
    node_count = 0
    actionable = 0
    frames: list[str] = []
    window_rect = None
    if app is None:
        fail(f"AT-SPI application with pid {pid} not found")
    else:
        nodes = walk_tree(atspi, app)
        node_count = len(nodes)
        actionable = sum(1 for node in nodes if "click" in node["actions"])
        frames = [node["name"] for node in nodes if node["role"] == "frame"]
        if not frames:
            fail("no frame node in the AT-SPI tree")
        if actionable == 0:
            fail("AT-SPI tree exposes no click actions")
    try:
        wid, window_rect = main_window_rect(pid)
        info(f"WINDOW={hex(wid)} rect={window_rect}")
    except SystemExit:
        fail(f"no X11 window found for pid {pid}")
    screenshot_ok = False
    if artifacts.is_dir() and pid_alive(pid, starttime):
        try:
            shot, _ = take_screenshot(run, "doctor-probe.png")
            screenshot_ok = shot.exists() and shot.stat().st_size > 0
            if not screenshot_ok:
                fail("screenshot probe produced an empty file")
        except SystemExit:
            fail("screenshot probe failed")

    capabilities = {
        "checkedAt": now_iso(),
        "inputMode": "atspi-actions",
        "a11yTree": app is not None,
        "screenshot": screenshot_ok,
        "actions": actionable > 0,
        "actionableNodes": actionable,
        "nodeCount": node_count,
        "frames": frames,
        "windowRect": window_rect,
    }
    write_json(run_dir / "capabilities.json", capabilities)

    if failures:
        info(f"DOCTOR FAILED: {len(failures)} check(s) failed")
        return 1
    info(f"DOCTOR OK capabilities={run_dir / 'capabilities.json'}")
    info(f"CAPABILITIES=a11yTree={capabilities['a11yTree']} screenshot={screenshot_ok} actions={capabilities['actions']}")
    return 0


def cmd_inspect(args) -> int:
    run_dir = Path(args.run_dir).resolve()
    run = read_run(run_dir)
    pid = int(run["pid"])
    if not pid_alive(pid, run.get("pidStartTime")):
        die(f"recorded pid {pid} is not running")
    atspi = load_atspi()
    tree = tree_for_pid(atspi, pid)
    if args.out:
        destination = relative_under(Path(run["artifacts"]), args.out, "Out")
        destination.parent.mkdir(parents=True, exist_ok=True)
        write_json(destination, tree)
        info(f"INSPECT ok nodes={tree['nodeCount']} frames={tree['frames']} out={destination}")
    else:
        print(json.dumps(tree, ensure_ascii=False, indent=2))
    return 0


def cmd_drive(args) -> int:
    run_dir = Path(args.run_dir).resolve()
    run = read_run(run_dir)
    pid = int(run["pid"])
    if not pid_alive(pid, run.get("pidStartTime")):
        die(f"recorded pid {pid} is not running")
    atspi = load_atspi()
    node, _ = resolve_unique(atspi, pid, args.selector, args.role, args.timeout_ms / 1000.0)
    if args.resolve_only:
        info("DRIVE_RESULT=" + json.dumps({"selector": args.selector, "role": args.role, "mode": "resolve", "resolved": node}, ensure_ascii=False))
        return 0
    if not node["actions"]:
        die(f"selector {args.selector!r} has no AT-SPI action ({describe_match(node)}); it may already be selected or disabled")
    wanted_action = (args.action or "").strip().lower()
    action_names = [name.strip().lower() for name in node["actions"]]
    if wanted_action:
        if wanted_action not in action_names:
            die(f"selector {args.selector!r} has no action {wanted_action!r}; available={node['actions']}")
        action_index = action_names.index(wanted_action)
    elif "click" in action_names:
        action_index = action_names.index("click")
    else:
        action_index = 0
    action_name = node["actions"][action_index]
    app = find_app(atspi, pid, timeout=0.0)

    def find_accessible(current, target_name: str, target_role: str):
        try:
            role = current.get_role_name()
            name = current.get_name() or ""
        except Exception:
            return None
        if name == target_name and role == target_role:
            return current
        try:
            count = current.get_child_count()
        except Exception:
            return None
        for index in range(count):
            try:
                child = current.get_child_at_index(index)
            except Exception:
                continue
            if child is not None:
                found = find_accessible(child, target_name, target_role)
                if found is not None:
                    return found
        return None

    target = find_accessible(app, node["name"], node["role"]) if app is not None else None
    if target is None:
        die(f"selector {args.selector!r} disappeared before acting; re-run inspect")
    iface = target.get_action_iface()
    if iface is None:
        die(f"selector {args.selector!r} has no action interface")
    if args.action and args.action.strip().lower() != action_name.lower():
        die("action interface changed between resolve and act")
    try:
        acted = iface.do_action(action_index)
    except Exception as exc:
        die(f"AT-SPI action {action_name!r} failed: {exc}")
    time.sleep(0.3)
    expectation = None
    if args.expect_text:
        expectation = wait_for_name(atspi, pid, args.expect_text, args.expect_role, args.timeout_ms / 1000.0)
    result = {
        "selector": args.selector,
        "role": node["role"],
        "name": node["name"],
        "action": action_name,
        "actionReturned": bool(acted),
        "mode": "atspi-action",
        "expectText": expectation,
    }
    info("DRIVE_RESULT=" + json.dumps(result, ensure_ascii=False))
    return 0


def cmd_wait_for(args) -> int:
    run_dir = Path(args.run_dir).resolve()
    run = read_run(run_dir)
    pid = int(run["pid"])
    if not pid_alive(pid, run.get("pidStartTime")):
        die(f"recorded pid {pid} is not running")
    atspi = load_atspi()
    found = wait_for_name(atspi, pid, args.selector, args.role, args.timeout_ms / 1000.0)
    info("WAIT_FOR_RESULT=" + json.dumps(found, ensure_ascii=False))
    return 0


def cmd_screenshot(args) -> int:
    run_dir = Path(args.run_dir).resolve()
    run = read_run(run_dir)
    pid = int(run["pid"])
    if not pid_alive(pid, run.get("pidStartTime")):
        die(f"recorded pid {pid} is not running")
    shot, rect = take_screenshot(run, args.out)
    info("SCREENSHOT_RESULT=" + json.dumps({"out": str(shot), "bytes": shot.stat().st_size, **rect}, ensure_ascii=False))
    return 0


def cmd_capture(args) -> int:
    run_dir = Path(args.run_dir).resolve()
    run = read_run(run_dir)
    data_dir = Path(run["dataDir"])
    source = relative_under(data_dir, args.file, "File")
    out_name = args.out or args.file
    destination = relative_under(Path(run["artifacts"]), out_name, "Out")
    if not source.exists():
        die(f"file not found in isolated data dir: {source}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    if source.is_dir():
        shutil.copytree(source, destination, dirs_exist_ok=True)
        files = [p for p in destination.rglob("*") if p.is_file()]
        info(
            "CAPTURE_RESULT="
            + json.dumps({"source": str(source), "out": str(destination), "kind": "directory", "files": len(files)}, ensure_ascii=False)
        )
    else:
        shutil.copy2(source, destination)
        info(
            "CAPTURE_RESULT="
            + json.dumps(
                {
                    "source": str(source),
                    "out": str(destination),
                    "kind": "file",
                    "bytes": destination.stat().st_size,
                    "sha256": json_sha(destination),
                },
                ensure_ascii=False,
            )
        )
    return 0


def cmd_seal(args) -> int:
    run_dir = Path(args.run_dir).resolve()
    run = read_run(run_dir)
    proof = write_proof(run_dir, run)
    if not proof["complete"]:
        info("SEAL FAIL missing: " + "; ".join(proof["missing"]))
        return 1
    info(f"SEAL OK artifacts={len(proof['artifacts'])} proof={run_dir / 'proof.json'}")
    return 0


def remove_scratch_tree(path: Path) -> bool:
    """Remove the isolated xdg tree without shelling out to recursive rm."""
    if not path.exists():
        return False
    resolved = path.resolve()
    run_root = resolved.parent
    if resolved.name != "xdg" or not (run_root / "run.json").exists():
        raise RuntimeError(f"refusing to remove unexpected path: {resolved}")
    for root, dirs, files in os.walk(resolved, topdown=False):
        root_path = Path(root)
        for name in files:
            (root_path / name).unlink(missing_ok=True)
        for name in dirs:
            (root_path / name).rmdir()
    resolved.rmdir()
    return True


def cmd_stop(args) -> int:
    run_dir = Path(args.run_dir).resolve()
    run = read_run(run_dir)
    pid = int(run.get("pid", 0))
    starttime = run.get("pidStartTime")
    already_stopped = bool(run.get("stoppedAt"))

    stop_method = "already-stopped"
    killed_children: list[int] = []
    other_children: list[tuple[int, str]] = []
    if pid_alive(pid, starttime):
        children = proc_children(pid)
        for child_pid, comm, child_start in children:
            if comm.startswith("concord"):
                try:
                    os.kill(child_pid, signal.SIGTERM)
                    killed_children.append(child_pid)
                except OSError:
                    pass
        try:
            os.kill(pid, signal.SIGTERM)
            stop_method = "sigterm"
        except OSError:
            stop_method = "already-gone"
        deadline = time.monotonic() + 6
        while pid_alive(pid, starttime) and time.monotonic() < deadline:
            time.sleep(0.1)
        if pid_alive(pid, starttime):
            try:
                os.kill(pid, signal.SIGKILL)
                stop_method = "sigkill"
            except OSError:
                pass
            deadline = time.monotonic() + 3
            while pid_alive(pid, starttime) and time.monotonic() < deadline:
                time.sleep(0.1)
        for child_pid, comm, child_start in children:
            if child_pid in killed_children and pid_alive(child_pid, child_start):
                try:
                    os.kill(child_pid, signal.SIGKILL)
                except OSError:
                    pass
            elif not comm.startswith("concord") and pid_alive(child_pid, child_start):
                other_children.append((child_pid, comm))
    elif not already_stopped:
        stop_method = "already-gone"

    scratch_removed = False
    scratch_error = None
    xdg_root = Path(run.get("xdgRoot", run_dir / "xdg"))
    if xdg_root.exists():
        try:
            scratch_removed = remove_scratch_tree(xdg_root)
        except Exception as exc:
            scratch_error = str(exc)
            info(f"WARN: scratch cleanup failed: {exc}")

    a11y_restored = False
    if run.get("a11yEnabledByLaunch"):
        try:
            a11y_set_enabled(bool(run.get("a11yWasEnabled", False)))
            a11y_restored = True
        except SystemExit:
            info("WARN: could not restore org.a11y.Status IsEnabled")

    assessment = assess_proof(run_dir)
    run["stoppedAt"] = now_iso()
    run["stopMethod"] = stop_method
    run["killedLeftoverChildren"] = killed_children
    run["childWarnings"] = [f"pid={child_pid} comm={comm}" for child_pid, comm in other_children]
    run["scratchRemoved"] = scratch_removed
    if scratch_error:
        run["scratchError"] = scratch_error
    run["a11yRestored"] = a11y_restored
    run["proofComplete"] = assessment["complete"]
    run["proofMissing"] = assessment["missing"]
    write_json(run_dir / "run.json", run)

    info(
        "STOP_RESULT="
        + json.dumps(
            {
                "pid": pid,
                "aliveAfterStop": pid_alive(pid, starttime),
                "stopMethod": stop_method,
                "killedLeftoverChildren": killed_children,
                "otherChildren": run["childWarnings"],
                "scratchRemoved": scratch_removed,
                "a11yRestored": a11y_restored,
                "proofComplete": assessment["complete"],
                "proofMissing": assessment["missing"],
                "artifacts": str(run_dir / "artifacts"),
            },
            ensure_ascii=False,
        )
    )
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Linux verification harness for myhomo (AT-SPI + X11/XWayland)")
    sub = parser.add_subparsers(dest="command", required=True)

    pre = sub.add_parser("preflight", help="check host prerequisites (read-only)")
    pre.set_defaults(func=cmd_preflight)

    launch = sub.add_parser("launch", help="build and launch an isolated instance")
    launch.add_argument("-RunDir", "--run-dir", dest="run_dir")
    launch.add_argument("-Exe", "--exe", dest="exe")
    launch.add_argument("-SkipBuild", "--skip-build", dest="skip_build", action="store_true")
    launch.set_defaults(func=cmd_launch)

    doctor = sub.add_parser("doctor", help="verify the instance is worth driving")
    doctor.add_argument("-RunDir", "--run-dir", dest="run_dir", required=True)
    doctor.set_defaults(func=cmd_doctor)

    inspect = sub.add_parser("inspect", help="dump the AT-SPI tree as JSON")
    inspect.add_argument("-RunDir", "--run-dir", dest="run_dir", required=True)
    inspect.add_argument("-Out", "--out", dest="out")
    inspect.set_defaults(func=cmd_inspect)

    drive = sub.add_parser("drive", help="resolve a selector and invoke its AT-SPI action")
    drive.add_argument("-RunDir", "--run-dir", dest="run_dir", required=True)
    drive.add_argument("-Selector", "--selector", dest="selector", required=True)
    drive.add_argument("-Role", "--role", dest="role")
    drive.add_argument("-Action", "--action", dest="action")
    drive.add_argument("-ExpectText", "--expect-text", dest="expect_text")
    drive.add_argument("-ExpectRole", "--expect-role", dest="expect_role")
    drive.add_argument("-ResolveOnly", "--resolve-only", dest="resolve_only", action="store_true")
    drive.add_argument("-TimeoutMs", "--timeout-ms", dest="timeout_ms", type=int, default=5000)
    drive.set_defaults(func=cmd_drive)

    wait_for = sub.add_parser("wait-for", help="wait until a named node exists in the AT-SPI tree")
    wait_for.add_argument("-RunDir", "--run-dir", dest="run_dir", required=True)
    wait_for.add_argument("-Selector", "--selector", dest="selector", required=True)
    wait_for.add_argument("-Role", "--role", dest="role")
    wait_for.add_argument("-TimeoutMs", "--timeout-ms", dest="timeout_ms", type=int, default=5000)
    wait_for.set_defaults(func=cmd_wait_for)

    screenshot = sub.add_parser("screenshot", help="capture the app window into artifacts/")
    screenshot.add_argument("-RunDir", "--run-dir", dest="run_dir", required=True)
    screenshot.add_argument("-Out", "--out", dest="out", required=True)
    screenshot.set_defaults(func=cmd_screenshot)

    capture = sub.add_parser("capture", help="copy a file from the isolated data dir into artifacts/")
    capture.add_argument("-RunDir", "--run-dir", dest="run_dir", required=True)
    capture.add_argument("-File", "--file", dest="file", default="settings.json")
    capture.add_argument("-Out", "--out", dest="out")
    capture.set_defaults(func=cmd_capture)

    seal = sub.add_parser("seal", help="check proof completeness and write proof.json")
    seal.add_argument("-RunDir", "--run-dir", dest="run_dir", required=True)
    seal.set_defaults(func=cmd_seal)

    stop = sub.add_parser("stop", help="stop the recorded process and clean scratch state")
    stop.add_argument("-RunDir", "--run-dir", dest="run_dir", required=True)
    stop.set_defaults(func=cmd_stop)

    return parser


def main() -> int:
    warnings.filterwarnings("ignore", category=DeprecationWarning)
    parser = build_parser()
    args = parser.parse_args()
    return int(args.func(args) or 0)


if __name__ == "__main__":
    raise SystemExit(main())
