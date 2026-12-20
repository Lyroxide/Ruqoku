"""Hyprland window handling shared by scripts/app and bench-app.py."""

import json
import os
import re
import shlex
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path


WORKSPACE = os.environ.get("RUQOKU_TRY_WORKSPACE") or "special:ruqoku-test"


def client(pid: int) -> dict | None:
    clients = json.loads(subprocess.check_output(["hyprctl", "clients", "-j"]))
    return next((c for c in clients if c["pid"] == pid and c["mapped"]), None)


def shot(pid: int, path: Path) -> None:
    window = client(pid)
    if not window or not window.get("stableId"):
        sys.exit("The app has no window to capture")
    capture = ["grim", "-T", window["stableId"]]
    # A hidden window may not receive a frame callback until the first
    # capture. Advance both the pending layout and its entrance animation.
    for _ in range(2):
        subprocess.run([*capture, "-t", "ppm", "/dev/null"], check=True)
        time.sleep(0.25)
    subprocess.run([*capture, path], check=True)


def launch_monitor(workspace: str) -> dict:
    if not re.fullmatch(r"[1-9][0-9]*|(?:special|name):[\w.-]+", workspace):
        sys.exit(f"Expected a workspace number, name:NAME or special:NAME, got {workspace!r}")
    monitors = json.loads(subprocess.check_output(["hyprctl", "monitors", "-j"]))
    for monitor in monitors:
        for ws in (monitor["activeWorkspace"], monitor["specialWorkspace"]):
            if workspace in (ws["address"], str(ws.get("id"))) or workspace.removeprefix("name:") == ws["name"]:
                sys.exit(f"Refusing to launch on visible workspace {workspace}")
    if not monitors:
        sys.exit("No active Hyprland monitor")

    def logical_size(monitor: dict) -> tuple[float, float]:
        width, height = monitor["width"], monitor["height"]
        if monitor["transform"] % 2:
            width, height = height, width
        return width / monitor["scale"], height / monitor["scale"]

    return max(monitors, key=logical_size)


def launch(
    run_dir: Path, binary: Path, project: Path | None, workspace: str,
    *, size: str | None = None, documents: Path | None = None,
) -> int:
    monitor = launch_monitor(workspace)
    run_dir = run_dir.resolve()
    # Hyprland runs this command in its own environment. Pass only the
    # scratch app settings, and exec in place so its PID-based rules apply.
    args = [
        "env",
        f"RUQOKU_CONFIG_DIR={run_dir / 'config'}",
        f"RUQOKU_STATE_DIR={run_dir / 'state'}",
        f"RUQOKU_DOCUMENTS_DIR={documents.resolve() if documents else run_dir / 'projects'}",
        f"RUQOKU_LOG={os.environ.get('RUQOKU_LOG', 'info')}",
        str(binary.resolve()),
    ]
    if project:
        args.append(str(project.resolve()))
    rules = f'workspace = "{workspace} silent", no_initial_focus = true, suppress_event = "activate activatefocus"'
    rules += f', monitor = {json.dumps(monitor["name"])}'
    if size:
        width, height = map(int, size.split("x"))
        rules += f", float = true, size = {{ {width}, {height} }}"
    pid = spawn(run_dir, args, rules)
    try:
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            if not Path(f"/proc/{pid}").exists():
                sys.exit(f"Ruqoku exited during startup. See {run_dir / 'app.log'}")
            window = client(pid)
            if window:
                actual = window["workspace"]
                if workspace not in (actual["address"], str(actual.get("id"))):
                    sys.exit(f"Expected workspace {workspace}, got {actual['address']}")
                if window["monitor"] != monitor["id"]:
                    sys.exit(f"Expected monitor {monitor['name']} ({monitor['id']}), got {window['monitor']}")
                return pid
            time.sleep(0.05)
        sys.exit("No Ruqoku window appeared within 30 seconds")
    except BaseException:
        try:
            os.kill(pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        raise


def spawn(run_dir: Path, args: list[str], rules: str) -> int:
    # The dispatcher returns "ok", not the PID. Have its shell report
    # the PID before exec, using a fresh path so a stale PID can't win.
    with tempfile.TemporaryDirectory(dir=run_dir) as tmp:
        pid_file = Path(tmp) / "pid"
        shell = (
            f"echo $$ > {shlex.quote(str(pid_file))} && "
            f"exec {shlex.join(args)} > {shlex.quote(str(run_dir / 'app.log'))} 2>&1 </dev/null"
        )
        dispatch = f"hl.dsp.exec_cmd({json.dumps(shell, ensure_ascii=False)}, {{ {rules} }})"
        reply = subprocess.check_output(["hyprctl", "dispatch", dispatch], text=True)
        if reply.strip() != "ok":
            sys.exit(f"Hyprland launch failed: {reply.strip()}")
        for _ in range(100):
            if pid_file.exists() and (value := pid_file.read_text().strip()).isdigit():
                return int(value)
            time.sleep(0.02)
        sys.exit("Hyprland did not report a launch PID")


if __name__ == "__main__":
    if sys.argv[1] == "shot":
        shot(int(sys.argv[2]), Path(sys.argv[3]))
    else:
        _, _, run, binary, size, project = sys.argv
        print(launch(Path(run), Path(binary), Path(project) if project else None, WORKSPACE, size=size))
