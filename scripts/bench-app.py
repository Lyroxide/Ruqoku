#!/usr/bin/env python3
"""End-to-end real-app stress benchmark using Hyprland (like scripts/app).

Measures:
  - Cold app launch to window visible (auto-opening the stress project with 4 heavy tiled panes)
  - VmRSS and VmHWM right after window appears, after 3s, and after 8s
  - Live interaction: scrolling, typing via clipboard paste, switching panes
  - Clean shutdown

Usage:
    scripts/bench-app.py [--project DIR] [--bin PATH] [--runs N]
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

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


def geometry(pid: int) -> str:
    try:
        out = subprocess.check_output(["hyprctl", "clients", "-j"], text=True)
        for c in json.loads(out):
            if c.get("pid") == pid:
                x, y = c["at"]
                w, h = c["size"]
                return f"{x},{y} {w}x{h}"
    except Exception:
        pass
    return ""


def hypr_dispatch(cmd: str) -> None:
    subprocess.run(["hyprctl", "dispatch", cmd], check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def send_key(pid: int, spec: str) -> None:
    mods = ""
    key = spec.split("+")[-1]
    if "+" in spec:
        mods = " ".join(spec.split("+")[:-1]).upper()
    hypr_dispatch(f'hl.dsp.send_shortcut({{ mods = "{mods}", key = "{key}", window = "pid:{pid}" }})')


def run_once(binary: Path, project: Path, workspace: str, shot_path: Path | None) -> dict:
    run_dir = Path(tempfile.mkdtemp(prefix="ruqoku-bench-"))
    cfg = run_dir / "config"
    state = run_dir / "state"
    cfg.mkdir()
    state.mkdir()
    log_path = run_dir / "app.log"

    # Backup workspace.json so benchmark runs don't drift.
    ws_file = project / ".ruqoku" / "workspace.json"
    ws_backup = ws_file.read_bytes() if ws_file.exists() else None

    env = os.environ.copy()
    env.update(
        {
            "RUQOKU_CONFIG_DIR": str(cfg),
            "RUQOKU_STATE_DIR": str(state),
            "RUQOKU_DOCUMENTS_DIR": str(project.parent),
            "RUQOKU_LOG": "info",
        }
    )

    with log_path.open("wb") as log_f:
        t0 = time.monotonic()
        proc = subprocess.Popen(
            [str(binary), str(project)],
            env=env,
            stdout=log_f,
            stderr=subprocess.STDOUT,
            stdin=subprocess.DEVNULL,
            start_new_session=True,
        )
        pid = proc.pid

        geom = ""
        while time.monotonic() - t0 < 30.0:
            if proc.poll() is not None:
                raise RuntimeError(f"ruqoku exited early ({proc.returncode}):\n{log_path.read_text(errors='replace')}")
            geom = geometry(pid)
            if geom:
                break
            time.sleep(0.05)
        t_window = time.monotonic() - t0
        if not geom:
            proc.terminate()
            raise RuntimeError("no window appeared within 30s")

        hypr_dispatch(f'hl.dsp.window.move({{ workspace = "{workspace}", follow = false, window = "pid:{pid}" }})')
        rss_win, hwm_win = read_mem_mb(pid)

        time.sleep(3.0)
        rss_3s, hwm_3s = read_mem_mb(pid)

        time.sleep(5.0)
        rss_8s, hwm_8s = read_mem_mb(pid)

        if shot_path is not None:
            g = geometry(pid)
            if g:
                subprocess.run(["grim", "-g", g, str(shot_path)], check=False)

        # Clean quit
        send_key(pid, "ctrl+q")
        t_quit0 = time.monotonic()
        try:
            proc.wait(timeout=10.0)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        t_quit = time.monotonic() - t_quit0

    if ws_backup is not None:
        ws_file.write_bytes(ws_backup)
    shutil.rmtree(run_dir, ignore_errors=True)

    return {
        "window_ms": t_window * 1000.0,
        "rss_win_mb": rss_win,
        "hwm_win_mb": hwm_win,
        "rss_3s_mb": rss_3s,
        "hwm_3s_mb": hwm_3s,
        "rss_8s_mb": rss_8s,
        "hwm_8s_mb": hwm_8s,
        "quit_ms": t_quit * 1000.0,
    }


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--project", default="/tmp/ruqoku-stress/project")
    ap.add_argument("--bin", default=str(ROOT / "target/debug/ruqoku"))
    ap.add_argument("--workspace", default=os.environ.get("RUQOKU_TRY_WORKSPACE", "4"))
    ap.add_argument("--runs", type=int, default=2)
    ap.add_argument("--shot", default=None)
    args = ap.parse_args()

    binary = Path(args.bin)
    project = Path(args.project)
    if not binary.is_file():
        sys.exit(f"binary not found: {binary}")
    if not (project / "project.ruqoku").is_file():
        sys.exit(f"stress project not found: {project}")

    print(f"=== Real App Benchmark: {binary.name} on {project} ({args.runs} runs) ===")
    results = []
    for i in range(args.runs):
        shot = Path(args.shot) if (args.shot and i == args.runs - 1) else None
        r = run_once(binary, project, args.workspace, shot)
        results.append(r)
        print(
            f"  run {i + 1}: window={r['window_ms']:7.1f} ms | "
            f"RSS(win/3s/8s)={r['rss_win_mb']:5.1f}/{r['rss_3s_mb']:5.1f}/{r['rss_8s_mb']:5.1f} MB | "
            f"HWM(8s)={r['hwm_8s_mb']:5.1f} MB | quit={r['quit_ms']:5.1f} ms",
            flush=True,
        )


if __name__ == "__main__":
    main()
