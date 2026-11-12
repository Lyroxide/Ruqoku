#!/usr/bin/env python3
"""Claude Code PreToolUse hook (Bash): keep Ruqoku's cargo builds warm and one at a time.

A cold GPUI build takes 15+ minutes and saturates the machine. This hook blocks
a command that runs cargo build, check, test, clippy, run (and the like) when:

  1. another cargo is already building or testing this repo;
  2. the command points cargo at another target dir (CARGO_TARGET_DIR,
     --target-dir, build.target-dir), which starts empty;
  3. the command runs cargo outside the main checkout, in a linked git worktree
     or a copy, whose own target dir starts empty.

Rules 2 and 3 let through GPUI-free builds that select only ruqoku-core or
ruqoku-text with -p, since those are cheap even from cold. AGENTS.md has the
rest of the build rules.

Exit 2 blocks the call and hands stderr to the agent. If this script itself
fails, it exits 1, which shows a warning and lets the command run.
"""

import fcntl
import glob
import json
import os
import re
import subprocess
import sys

LIGHT = {"ruqoku-core", "ruqoku-text"}
BUILDS = "build|b|check|c|test|t|clippy|run|r|bench|doc|d|nextest|rustc|fix|llvm-cov|miri"
BUILD_SET = set(BUILDS.split("|"))
# Global cargo flags that take a value, so the value isn't read as the subcommand.
VALUED = {"-C", "--config", "-Z", "--color", "--manifest-path"}

HEREDOC = re.compile(r"(?<!<)<<-?[ \t]*(['\"]?)(\w+)\1([^\n]*)\n.*?^\s*\2\s*$", re.S | re.M)
QUOTED = re.compile(r"'[^']*'|\"(?:[^\"\\]|\\.)*\"")
HELD = re.compile(r"\x00(\d+)\x00")
CARGO = re.compile(
    r"(?:^|(?<=[\s;&|(`{]))(?:[^\s;&|()`]*/)?cargo"
    r"(?:\s+\+\S+)?"
    r"(?P<pre>(?:\s+-[^\s;&|)]*(?:\s+[^-\s;&|)][^\s;&|)]*)?)*?)"
    rf"\s+(?P<sub>{BUILDS})(?=[\s;&|)`]|$)"
    r"(?P<args>[^;&|\n)`]*)",
    re.M,
)
CD = re.compile(r"(?:^|(?<=[\s;&|(`{]))(?:cd|pushd)(?=[\s;&|)]|$)(?:[ \t]+(?P<dir>[^\s;&|)`]+))?", re.M)
TARGET_DIR = re.compile(r"CARGO_(?:BUILD_)?(?:TARGET|BUILD)_DIR\s*=|--(?:target|build|artifact)-dir\b")
TARGET_DIR_CONFIG = re.compile(r"build\.(?:target|build)-dir")


def scrub(cmd):
    """Drop heredoc bodies and hold quoted strings aside.

    Quoted text is data (commit messages, grep patterns), not commands, so cargo
    is only looked for outside it. Each string becomes a \\x00N\\x00 placeholder,
    so a quoted path after cd or -p can be put back.
    """
    strings = []

    def hold(m):
        strings.append(m.group(0)[1:-1])
        return f"\x00{len(strings) - 1}\x00"

    cmd = cmd.replace("\\\n", " ")
    cmd = HEREDOC.sub(lambda m: m.group(3), cmd)
    return QUOTED.sub(hold, cmd), strings


def restore(text, strings):
    return HELD.sub(lambda m: strings[int(m.group(1))], text)


def git(cwd, *args):
    try:
        r = subprocess.run(["git", "-C", cwd, *args], capture_output=True, text=True, timeout=5)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return r.stdout.strip() if r.returncode == 0 else None


def resolve(base, path):
    """Where `cd path` from `base` lands; None when the shell would decide (variables, cd -)."""
    if path is None:
        return os.path.expanduser("~")
    if path == "":
        return base
    if "$" in path or "`" in path or path == "-":
        return None
    path = os.path.expanduser(path)
    if os.path.isabs(path):
        return os.path.normpath(path)
    return None if base is None else os.path.normpath(os.path.join(base, path))


def cargo_dir(code, strings, call, cwd):
    """The directory the cargo in `call` builds from, following cd, -C and --manifest-path."""
    here = cwd
    for cd in CD.finditer(code, 0, call.start()):
        d = cd.group("dir")
        here = resolve(here, None if d is None else restore(d, strings))
    pre = restore(call.group("pre"), strings)
    args = restore(call.group("args"), strings)
    m = re.search(r"(?:^|\s)-C\s*(\S+)", pre)
    if m:
        here = resolve(here, m.group(1))
    m = re.search(r"--manifest-path(?:=|\s+)(\S+)", pre + " " + args)
    if m:
        manifest = resolve(here, m.group(1))
        here = None if manifest is None else os.path.dirname(manifest)
    return here


def light(args):
    """Whether these cargo arguments select only GPUI-free crates."""
    packages = re.findall(r"(?:^|\s)(?:-p|--package)(?:=|\s+)(\S+)", args)
    whole = re.search(r"(?:^|\s)--(?:workspace|all)\b", args)
    return bool(packages) and not whole and all(p in LIGHT for p in packages)


def outside(path, root, common):
    """Why building in `path` starts from cold, or None for the main checkout or an unknown path."""
    if path is None:
        return None
    if not os.path.isdir(path):
        return f"{path}, which does not exist yet"
    top = git(path, "rev-parse", "--show-toplevel")
    if top and os.path.realpath(top) == root:
        return None
    if top and git(path, "rev-parse", "--path-format=absolute", "--git-common-dir") == common:
        return f"{top}, a linked git worktree of this repo"
    return f"{path}, outside the main checkout"


def subcommand(argv):
    skip = False
    for a in argv[1:]:
        if skip:
            skip = False
        elif a in VALUED:
            skip = True
        elif not a.startswith(("-", "+")):
            return a
    return None


def age(pid):
    try:
        with open(f"/proc/{pid}/stat") as f:
            start = int(f.read().rsplit(")", 1)[1].split()[19]) / os.sysconf("SC_CLK_TCK")
        with open("/proc/uptime") as f:
            secs = int(float(f.read().split()[0]) - start)
    except (OSError, ValueError, IndexError):
        return ""
    return f", running {secs // 60}m{secs % 60:02d}s"


def running(root):
    """Lines describing cargo builds already running in this repo or its worktrees."""
    busy = []
    for lock in sorted(glob.glob(os.path.join(root, "target", "*", ".cargo*lock"))):
        try:
            fd = os.open(lock, os.O_RDONLY)
        except OSError:
            continue
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            busy.append(f"{os.path.relpath(lock, root)} is held by a build in progress")
        finally:
            os.close(fd)

    listing = git(root, "worktree", "list", "--porcelain") or ""
    roots = {root} | {os.path.realpath(l[9:]) for l in listing.splitlines() if l.startswith("worktree ")}
    for pid in os.listdir("/proc"):
        if not pid.isdigit() or int(pid) == os.getpid():
            continue
        try:
            with open(f"/proc/{pid}/comm") as f:
                if f.read().strip() != "cargo":
                    continue
            with open(f"/proc/{pid}/cmdline", "rb") as f:
                argv = [a.decode(errors="replace") for a in f.read().split(b"\0") if a]
            cwd = os.readlink(f"/proc/{pid}/cwd")
        except OSError:
            continue
        sub = subcommand(argv)
        # `cargo run` stays alive while the app runs; its compile is covered by the lock.
        if sub not in BUILD_SET or sub in ("run", "r"):
            continue
        if any(cwd == r or cwd.startswith(r + "/") for r in roots):
            busy.append(f"pid {pid} `{' '.join(argv)}` in {cwd}{age(pid)}")
    return busy


def main():
    data = json.load(sys.stdin)
    cmd = (data.get("tool_input") or {}).get("command") or ""
    if "cargo" not in cmd:
        return 0
    code, strings = scrub(cmd)
    calls = list(CARGO.finditer(code))
    if not calls:
        return 0

    common = git(os.path.dirname(os.path.abspath(__file__)), "rev-parse", "--path-format=absolute", "--git-common-dir")
    if not common:
        return 0
    root = os.path.realpath(os.path.dirname(common))
    cwd = data.get("cwd") or os.getcwd()

    problems = []
    busy = running(root)
    if busy:
        problems.append(
            "Another cargo is already running in this repo:\n"
            + "".join(f"    {b}\n" for b in busy)
            + "  Don't start a second one, not even to wait for it. If it's yours, wait for its result "
            "(the background-task notification, or t3_background_wait). Otherwise ask the user."
        )
    for call in calls:
        if light(restore(call.group("args"), strings)):
            continue
        if TARGET_DIR.search(code) or TARGET_DIR_CONFIG.search(cmd):
            problems.append(
                "This command points cargo at another target dir. Use the default target/: "
                "a fresh target dir builds GPUI from nothing."
            )
        where = outside(cargo_dir(code, strings, call, cwd), root, common)
        if where:
            problems.append(
                f"This command runs cargo in {where}. Its target dir is empty, so GPUI would build "
                f"from cold. Build in the main checkout ({root}), reason from the code instead, "
                "or ask the user. That includes building an old commit to show a test used to fail."
            )
    if not problems:
        return 0

    cold = len(problems) > bool(busy)
    problems = list(dict.fromkeys(problems))
    print(
        "Blocked by .claude/hooks/cargo-guard.py. A cold GPUI build takes 15+ minutes and hogs "
        "the machine (AGENTS.md, \"Building and testing\").\n"
        + "".join(f"- {p}\n" for p in problems)
        + (
            "GPUI-free builds that select only ruqoku-core or ruqoku-text with -p are exempt "
            "from the target-dir and checkout rules."
            if cold
            else ""
        ),
        file=sys.stderr,
    )
    return 2


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as e:  # A broken guard warns; it never blocks by accident.
        print(f"cargo-guard.py failed, so the command was not checked: {e!r}", file=sys.stderr)
        sys.exit(1)
