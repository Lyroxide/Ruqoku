#!/usr/bin/env python3
"""End-to-end real-app stress benchmark using Hyprland (like scripts/app).

Measures:
  - Cold app launch to window visible (auto-opening the stress project with 4 heavy tiled panes)
  - VmRSS at launch, 3s and 8s; peak memory at 8s
  - Clean shutdown

Usage:
    scripts/bench-app.py [--project DIR] [--bin PATH] [--runs N]
"""

import argparse
import os
import select
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import hyprland

ROOT = Path(__file__).resolve().parent.parent


def read_mem_mb(pid: int) -> tuple[float, float]:
    try:
        text = Path(f"/proc/{pid}/status").read_text()
    except OSError:
        return (0.0, 0.0)
    rss = hwm = 0
    for line in text.splitlines():
        if line.startswith("VmRSS:"):
            rss = int(line.split()[1])
        elif line.startswith("VmHWM:"):
            hwm = int(line.split()[1])
    return (rss / 1024.0, hwm / 1024.0)


def quit_app(pid: int) -> None:
    # Hyprland, not the benchmark, is the parent of the launched process.
    fd = os.pidfd_open(pid)
    try:
        cmd = f'hl.dsp.send_shortcut({{ mods = "CTRL", key = "q", window = "pid:{pid}" }})'
        try:
            subprocess.run(["hyprctl", "dispatch", cmd], stdout=subprocess.DEVNULL, check=True, timeout=10)
            if not select.select([fd], [], [], 10)[0]:
                raise TimeoutError("Ruqoku did not quit within 10 seconds")
        except BaseException:
            if not select.select([fd], [], [], 0)[0]:
                signal.pidfd_send_signal(fd, signal.SIGKILL)
                select.select([fd], [], [])
            raise
    finally:
        os.close(fd)


def run_once(binary: Path, project: Path, workspace: str, shot_path: Path | None) -> dict:
    ws_file = project / ".ruqoku" / "workspace.json"
    ws_backup = ws_file.read_bytes() if ws_file.exists() else None
    with tempfile.TemporaryDirectory(prefix="ruqoku-bench-") as tmp:
        run_dir = Path(tmp)
        (run_dir / "config").mkdir()
        (run_dir / "state").mkdir()
        try:
            t0 = time.monotonic()
            pid = hyprland.launch(run_dir, binary, project, workspace, documents=project.parent)
            t_window = time.monotonic() - t0
            try:
                rss_win, _ = read_mem_mb(pid)
                time.sleep(3.0)
                rss_3s, _ = read_mem_mb(pid)
                time.sleep(5.0)
                rss_8s, hwm_8s = read_mem_mb(pid)
                if shot_path is not None:
                    hyprland.shot(pid, shot_path)
            finally:
                t_quit0 = time.monotonic()
                quit_app(pid)
                t_quit = time.monotonic() - t_quit0
        finally:
            if ws_backup is None:
                ws_file.unlink(missing_ok=True)
            elif not ws_file.exists() or ws_file.read_bytes() != ws_backup:
                ws_file.write_bytes(ws_backup)

    return {
        "window_ms": t_window * 1000.0,
        "rss_win_mb": rss_win,
        "rss_3s_mb": rss_3s,
        "rss_8s_mb": rss_8s,
        "hwm_8s_mb": hwm_8s,
        "quit_ms": t_quit * 1000.0,
    }


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--project", default="/tmp/ruqoku-stress/project")
    ap.add_argument("--bin", default=str(ROOT / "target/debug/ruqoku"))
    ap.add_argument("--workspace", default=hyprland.WORKSPACE)
    ap.add_argument("--runs", type=int, default=2)
    ap.add_argument("--shot", default=None)
    args = ap.parse_args()

    binary = Path(args.bin)
    project = Path(args.project)
    if not binary.is_file():
        sys.exit(f"binary not found: {binary}")
    if not (project / "project.toml").is_file():
        sys.exit(f"stress project not found: {project}")

    print(f"=== Real App Benchmark: {binary.name} on {project} ({args.runs} runs) ===")
    for i in range(args.runs):
        shot = Path(args.shot) if (args.shot and i == args.runs - 1) else None
        r = run_once(binary, project, args.workspace, shot)
        print(
            f"  run {i + 1}: window={r['window_ms']:7.1f} ms | "
            f"RSS(win/3s/8s)={r['rss_win_mb']:5.1f}/{r['rss_3s_mb']:5.1f}/{r['rss_8s_mb']:5.1f} MB | "
            f"HWM(8s)={r['hwm_8s_mb']:5.1f} MB | quit={r['quit_ms']:5.1f} ms",
            flush=True,
        )


if __name__ == "__main__":
    main()
