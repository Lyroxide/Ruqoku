#!/usr/bin/env python3
"""Checks the licences of the crates in the app and writes their notices.

    scripts/licenses.py --check                       fail on a licence GPL-3.0 can't take
    scripts/licenses.py --output FILE [--target T]... also write the notices for FILE

It reads `cargo metadata` and follows only the crates linked into the `ruqoku`
binary on the given targets (the host if none), not build scripts, tests or
benchmarks. Each crate's own licence files are copied, so the copyright lines
that MIT, BSD and ISC require travel with the app. Crates that ship no file
get the standard text of their licence. Run it with `python3 -I`.
"""
import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Licences that can be combined with GPL-3.0-or-later.
ALLOWED = {
    "0BSD", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause",
    "BSL-1.0", "CC0-1.0", "CDLA-Permissive-2.0", "ISC", "MIT", "MIT-0", "MPL-2.0", "NCSA",
    "OFL-1.1", "Unicode-3.0", "Unicode-DFS-2016", "Unlicense", "Zlib", "GPL-3.0-or-later",
    "LGPL-2.1-or-later",
}

FILE_NAMES = re.compile(r"^(licen[sc]e|copying|copyright|notice|unlicense)([-_.].*)?$", re.I)


def host():
    out = subprocess.run(["rustc", "-vV"], check=True, capture_output=True, encoding="utf-8").stdout
    return next(line.split()[1] for line in out.splitlines() if line.startswith("host:"))


def metadata(target):
    args = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target]
    return json.loads(subprocess.run(args, cwd=ROOT, check=True, capture_output=True, encoding="utf-8").stdout)


def shipped(meta):
    """The packages the app binary links, by id."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    packages = {p["id"]: p for p in meta["packages"]}
    start = next(p["id"] for p in meta["packages"] if p["name"] == "ruqoku" and p["source"] is None)
    seen, todo = set(), [start]
    while todo:
        pid = todo.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    return [packages[i] for i in seen]


def tokens(expr):
    return re.findall(r"[A-Za-z0-9.+\-]+|\S", expr)


def satisfiable(expr):
    """Whether an SPDX expression can be met using only allowed licences."""
    expr = expr.replace("/", " OR ")
    toks = tokens(expr)
    pos = 0

    def take():
        nonlocal pos
        if pos == len(toks):
            raise ValueError("incomplete licence expression")
        pos += 1
        return toks[pos - 1]

    def identifier(token):
        if token in ("(", ")", "WITH", "AND", "OR"):
            raise ValueError("expected licence or exception")
        return token

    def atom():
        token = take()
        if token == "(":
            ok = disjunction()
            if take() != ")":
                raise ValueError("unclosed group")
            return ok
        name = identifier(token)
        if pos < len(toks) and toks[pos] == "WITH":
            take()
            name = f"{name} WITH {identifier(take())}"
        return name in ALLOWED

    def conjunction():
        nonlocal pos
        ok = atom()
        while pos < len(toks) and toks[pos] == "AND":
            pos += 1
            ok = atom() and ok
        return ok

    def disjunction():
        nonlocal pos
        ok = conjunction()
        while pos < len(toks) and toks[pos] == "OR":
            pos += 1
            ok = conjunction() or ok
        return ok

    try:
        return disjunction() and pos == len(toks)
    except ValueError:
        return False


def licence_of(p):
    return p.get("license") or ""


def files_of(p):
    """The crate's own licence files, read from its source folder."""
    folder = Path(p["manifest_path"]).parent
    named = []
    if p.get("license_file"):
        named.append(folder / p["license_file"])
    named += sorted(f for f in folder.iterdir() if f.is_file() and FILE_NAMES.match(f.name))
    # Hayro embeds the standard fonts and CMaps under their own notices.
    if p["name"] == "hayro-font":
        named.extend([folder / "assets/README.md", folder / "assets/LICENSE_FOXIT"])
    if p["name"] == "hayro-cmap":
        named.append(folder / "assets/LICENSE.txt")
    out, seen = [], set()
    for f in named:
        if f.resolve() in seen or not f.is_file():
            continue
        seen.add(f.resolve())
        out.append((f.name, f.read_text(encoding="utf-8", errors="replace").strip()))
    return out


def write(path, packages):
    rule = "=" * 78
    groups: dict[str, list] = {}  # normalised text -> [text, users]
    missing = []
    for p in packages:
        files = files_of(p)
        # This subcrate's tarball omits the licence at the repository root.
        if not files and p["name"] == "alloc-stdlib":
            files = files_of(next(q for q in packages if q["name"] == "alloc-no-stdlib"))
        if not files:
            missing.append(p)
            continue
        for name, text in files:
            # The same licence often differs only in wrapping or blank lines.
            key = " ".join(text.split())
            groups.setdefault(key, [text, []])[1].append(f"{p['name']} {p['version']}")
    lines = [
        "Ruqoku third-party notices",
        "",
        "Ruqoku is free software under the GNU General Public License, version 3",
        "or later (LICENSE). It is built from the following open-source crates,",
        "whose licences are reproduced below, along with notices for the Japanese",
        "word segmenter model and the PDF reader's fonts and character maps.",
        "The fonts in assets/fonts are under the SIL Open Font License 1.1;",
        "each font's licence is in its folder.",
        "",
        "Crates and their licences:",
        "",
    ]
    for p in packages:
        lines.append(f"  {p['name']} {p['version']}  {licence_of(p)}")
    model = ROOT / "crates/ruqoku-proofread/data/segmenter"
    lines += ["", rule, "Vaporetto BCCWJ short-unit model (bccwj-suw_c1.0)", rule]
    for name in ["LICENSE", "LICENSE-MIT"]:
        lines += ["", (model / name).read_text(encoding="utf-8").strip()]
    for text, users in sorted(groups.values(), key=lambda g: sorted(g[1])[0]):
        lines += ["", rule, "Used by: " + ", ".join(sorted(set(users))), rule, "", text]
    # A crate without a file gets the standard text of the licence it is used under.
    standard: dict[str, list] = {}
    for p in missing:
        expr = licence_of(p).replace("/", " OR ")
        chosen = "MIT" if "MIT" in tokens(expr) else expr
        if chosen not in STANDARD:
            raise SystemExit(f"{p['name']}: no licence file and no standard text for {chosen!r}")
        standard.setdefault(chosen, []).append(f"{p['name']} {p['version']}")
    for chosen, users in sorted(standard.items()):
        lines += ["", rule, f"{chosen}, used by: " + ", ".join(sorted(set(users))), rule, "", STANDARD[chosen]]
    Path(path).write_text("\n".join(lines) + "\n", encoding="utf-8")


STANDARD_MIT = """MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""

STANDARD = {
    "MIT": STANDARD_MIT,
    "Apache-2.0": (ROOT / "packaging/licenses/Apache-2.0.txt").read_text(encoding="utf-8").strip(),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--output")
    ap.add_argument("--target", action="append", default=[])
    args = ap.parse_args()
    # Traversing a combined graph can follow a Linux-only dependency into
    # its Windows-only dependencies. Combine the results, not the graphs.
    by_id = {}
    for target in args.target or [host()]:
        meta = metadata(target)
        for p in shipped(meta):
            if p["id"] not in meta["workspace_members"]:
                by_id[p["id"]] = p
    packages = sorted(by_id.values(), key=lambda p: (p["name"], p["version"]))
    bad = [p for p in packages if not satisfiable(licence_of(p))]
    for p in bad:
        print(f"{p['name']} {p['version']}: licence {licence_of(p)!r} is not allowed", file=sys.stderr)
    if args.output:
        write(args.output, packages)
    if args.check:
        print(f"{len(packages)} crates checked, {len(bad)} with a licence that is not allowed")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
