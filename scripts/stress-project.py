#!/usr/bin/env python3
"""Generate a realistic heavy Ruqoku stress-test project from an Aozora Bunko EPUB dump.

Usage:
    scripts/stress-project.py [--corpus DIR] [--out DIR] [--layout tiled|continuous|single]

Default corpus: $RUQOKU_CORPUS or /home/daryl/Downloads/青空文庫
Default output: /tmp/ruqoku-stress/project
"""

import argparse
import hashlib
import html
import json
import os
import re
import shutil
import sys
import time
import zipfile
from pathlib import Path

DEFAULT_CORPUS = os.environ.get("RUQOKU_CORPUS") or "/home/daryl/Downloads/青空文庫"
DEFAULT_OUT = "/tmp/ruqoku-stress/project"

DIGITS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"

TAG_RE = re.compile(r"<([^>]+)>")
BODY_RE = re.compile(r"<body[^>]*>", re.IGNORECASE)
TITLE_RE = re.compile(r"<title>(.*?)</title>", re.IGNORECASE | re.DOTALL)
CLASS_RE = re.compile(r'class="([^"]*)"')
XHTML_NUM_RE = re.compile(r"(?:^|/)xhtml/\d+\.xhtml$")


def order_key(idx: int) -> str:
    """Monotonic base-62 order key that never ends in '0' (valid Ruqoku order key)."""
    # Use 4 digits + trailing '1' so keys sort lexicographically for up to 62^4 items.
    chars = []
    n = idx + 1
    for _ in range(4):
        chars.append(DIGITS[n % 62])
        n //= 62
    return "".join(reversed(chars)) + "1"


def fnv1a(data: bytes) -> int:
    h = 0xCBF29CE484222325
    for b in data:
        h = ((h ^ b) * 0x0100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def is_japanese_char(ch: str) -> bool:
    cp = ord(ch)
    return (
        0x3040 <= cp <= 0x309F  # Hiragana
        or 0x30A0 <= cp <= 0x30FF  # Katakana
        or 0x4E00 <= cp <= 0x9FFF  # CJK Unified
        or 0x3400 <= cp <= 0x4DBF  # CJK Ext A
    )


def escape_plain(s: str) -> str:
    # Escape bare 《 so Ruqoku notation does not treat literal brackets as ruby.
    if "《" in s:
        s = s.replace("《", "｜《")
    return s


def extract_epub(path: Path) -> tuple[str, list[str], int, int, int] | None:
    """Return (title, notation_paragraphs, char_count, ruby_count, emphasis_count)."""
    try:
        with zipfile.ZipFile(path) as zf:
            names = [n for n in zf.namelist() if XHTML_NUM_RE.search(n)]
            if not names:
                return None
            names.sort()
            title = None
            paras: list[str] = []
            ruby_count = 0
            emph_count = 0

            for name in names:
                raw = zf.read(name).decode("utf-8", errors="replace")
                if title is None:
                    m = TITLE_RE.search(raw)
                    if m:
                        title = html.unescape(m.group(1)).strip()
                bm = BODY_RE.search(raw)
                if not bm:
                    continue
                body = raw[bm.end():]

                # Simple streaming parser converting <ruby>/<rt> and sesame emphasis to Ruqoku notation.
                buf: list[str] = []
                in_ruby = False
                ruby_base: list[str] = []
                in_rt = False
                rt_buf: list[str] = []
                hidden = 0
                emph_stack: list[bool] = []
                in_emph = 0

                def flush_para(always: bool) -> None:
                    text = "".join(buf)
                    buf.clear()
                    if not text or all(c in " \t\r\n" for c in text):
                        if always:
                            paras.append("")
                        return
                    paras.append(text)

                pos = 0
                for tm in TAG_RE.finditer(body):
                    chunk = body[pos:tm.start()]
                    pos = tm.end()
                    if chunk and hidden == 0:
                        txt = html.unescape(chunk).replace("\n", "").replace("\r", "").replace("\t", "")
                        if txt:
                            if in_rt:
                                rt_buf.append(txt)
                            elif in_ruby:
                                ruby_base.append(txt)
                            else:
                                buf.append(escape_plain(txt))

                    tag = tm.group(1).strip()
                    close = tag.startswith("/")
                    if close:
                        tag = tag[1:]
                    empty = tag.endswith("/")
                    tname = tag.split(None, 1)[0].rstrip("/").lower() if tag else ""

                    if tname == "p" and close:
                        if in_emph > 0:
                            buf.append("》》")
                        flush_para(True)
                        if in_emph > 0:
                            buf.append("《《")
                    elif tname in ("p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "li", "td", "th", "table", "body", "br"):
                        if in_emph > 0:
                            buf.append("》》")
                        flush_para(False)
                        if in_emph > 0:
                            buf.append("《《")
                    elif tname == "ruby":
                        if not close:
                            in_ruby = True
                            ruby_base.clear()
                        else:
                            if ruby_base:
                                buf.append(escape_plain("".join(ruby_base)))
                                ruby_base.clear()
                            in_ruby = False
                            in_rt = False
                    elif tname == "rt":
                        if not close:
                            in_rt = True
                            rt_buf.clear()
                        else:
                            in_rt = False
                            base = "".join(ruby_base)
                            reading = "".join(rt_buf)
                            ruby_base.clear()
                            rt_buf.clear()
                            if base and reading and "《" not in reading and "》" not in reading:
                                buf.append(f"｜{base}《{reading}》")
                                ruby_count += 1
                            elif base:
                                buf.append(escape_plain(base))
                    elif tname == "rp":
                        if not close and not empty:
                            hidden += 1
                        elif close and hidden > 0:
                            hidden -= 1
                    elif tname in ("span", "em"):
                        if not close and not empty:
                            cm = CLASS_RE.search(tag)
                            is_em = bool(cm and ("sesame" in cm.group(1) or "dot" in cm.group(1)))
                            emph_stack.append(is_em)
                            if is_em:
                                if in_emph == 0:
                                    buf.append("《《")
                                    emph_count += 1
                                in_emph += 1
                        elif close and emph_stack:
                            if emph_stack.pop():
                                in_emph = max(0, in_emph - 1)
                                if in_emph == 0:
                                    buf.append("》》")

                flush_para(False)
    except Exception:
        return None

    # Trim colophon (底本：) and trailing blank lines.
    for i, p in enumerate(paras):
        if p.startswith("底本："):
            paras = paras[:i]
            break
    while paras and not paras[-1]:
        paras.pop()

    if not paras or not title:
        return None

    # Check Japanese prose ratio on a sample of characters.
    ja = 0
    total_non_ws = 0
    char_count = 0
    for p in paras:
        char_count += len(p)
        if total_non_ws < 4000:
            for c in p:
                if not c.isspace():
                    total_non_ws += 1
                    if is_japanese_char(c):
                        ja += 1
    if total_non_ws == 0 or ja * 2 < total_non_ws:
        return None

    return title, paras, char_count, ruby_count, emph_count


def toml_escape(s: str) -> str:
    return (
        s.replace("\\", "\\\\")
        .replace('"', '\\"')
        .replace("\n", "\\n")
        .replace("\r", "\\r")
        .replace("\t", "\\t")
    )


def write_item(
    root: Path,
    paths: dict[str, Path],
    item_id: str,
    kind: str,
    title: str,
    parent: str | None,
    order: str,
    body: str | None = None,
    synopsis: str | None = None,
) -> None:
    folder = root if parent is None else paths[parent]
    stem = re.sub(r'[<>:"/\\|?*\x00-\x1f]', "_", title).strip(" .")[:50] or "Document"
    ext = ".txt" if kind == "text" else ""
    path = folder / (stem + ext)
    suffix = 1
    while path.exists():
        suffix += 1
        path = folder / f"{stem} ({suffix}){ext}"
    paths[item_id] = path
    lines = [
        "", "[[items]]",
        f'id = "{item_id}"',
        f'path = "{toml_escape(path.relative_to(root).as_posix())}"',
        f'kind = "{kind}"',
        f'title = "{toml_escape(title)}"',
    ]
    if parent is not None:
        lines.append(f'parent = "{parent}"')
    lines.append(f'order = "{order}"')
    lines.append('created = 2026-12-14T00:00:00Z')
    lines.append('modified = 2026-12-14T00:00:00Z')
    with (root / "project.toml").open("a", encoding="utf-8") as index:
        index.write("\n".join(lines) + "\n")
    if kind == "text":
        path.write_text(body or "", encoding="utf-8")
    else:
        path.mkdir()
    if synopsis is not None:
        d = root / ".ruqoku" / "data" / "attachments" / item_id
        d.mkdir(parents=True, exist_ok=True)
        (d / "synopsis.txt").write_text(synopsis, encoding="utf-8")


def write_manifest(root: Path, title: str) -> None:
    content = f"""# Ruqoku project
format = 2
id = "stress-aozora-project"
title = "{toml_escape(title)}"
author = "青空文庫ストレステスト"
created = 2026-12-14T00:00:00Z
app_version = "0.1.0"

[writing]
default_mode = "vertical"

[posting]
keep_explicit_marks = false
narou_emphasis = "・"

[export]
separator_blank_lines = 1
separator_line = ""

[assists]
use_app_defaults = true

[fields]
label_title = "ラベル"
status_title = "状態"

[roots]
manuscript = "root_manuscript"
research = "root_research"
trash = "root_trash"
"""
    (root / "project.toml").write_text(content, encoding="utf-8")


def main() -> None:
    ap = argparse.ArgumentParser(description="Build a heavy Aozora Bunko stress-test project for Ruqoku.")
    ap.add_argument("--corpus", default=DEFAULT_CORPUS, help="Directory of Aozora Bunko EPUB files")
    ap.add_argument("--out", default=DEFAULT_OUT, help="Output project directory")
    ap.add_argument("--layout", choices=["tiled", "continuous", "single"], default="tiled")
    ap.add_argument("--mega-a", type=int, default=3_000_000, help="Target chars for 長編A")
    ap.add_argument("--mega-b", type=int, default=2_000_000, help="Target chars for 長編B")
    ap.add_argument("--mega-c", type=int, default=1_000_000, help="Target chars for 長編C")
    ap.add_argument("--chapters", type=int, default=500, help="Number of chapters in 連作短編集 (continuous)")
    ap.add_argument("--chapter-chars", type=int, default=4_000, help="Approx chars per chapter in 連作短編集")
    ap.add_argument("--research", type=int, default=500, help="Number of research items")
    args = ap.parse_args()

    t0 = time.monotonic()
    corpus = Path(args.corpus)
    if not corpus.is_dir():
        sys.exit(f"corpus directory not found: {corpus}")

    epubs = [p for p in corpus.iterdir() if p.suffix == ".epub" and p.is_file()]
    # Deterministic order: biggest files first for huge novels, hashed order for short works.
    by_size = sorted(epubs, key=lambda p: (-p.stat().st_size, p.name))
    by_hash = sorted(epubs, key=lambda p: fnv1a(p.name.encode("utf-8")))

    out = Path(args.out)
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    paths: dict[str, Path] = {}
    (out / ".ruqoku").mkdir()

    write_manifest(out, "青空文庫ストレステスト")
    write_item(out, paths, "root_manuscript", "root", "原稿", None, order_key(0))
    write_item(out, paths, "root_research", "root", "資料", None, order_key(1))
    write_item(out, paths, "root_trash", "root", "ゴミ箱", None, order_key(2))

    # Extract enough large real Japanese works for mega-docs A, B, C + continuous chapters.
    need_mega = args.mega_a + args.mega_b + args.mega_c + 100_000
    print(f"Scanning large EPUBs from {corpus} (need ~{need_mega:,} chars for mega docs)...", flush=True)

    mega_pool: list[tuple[str, list[str], int, int, int]] = []
    mega_total = 0
    used_files: set[str] = set()
    # Focus on text-heavy EPUBs (100KB..4MB epubs tend to be pure long novels, skipping huge picture books).
    candidates = [p for p in by_size if 80_000 <= p.stat().st_size <= 3_500_000]
    for p in candidates:
        if mega_total >= need_mega:
            break
        res = extract_epub(p)
        if res is None:
            continue
        title, paras, chars, ruby, emph = res
        if chars >= 15_000:
            mega_pool.append(res)
            mega_total += chars
            used_files.add(p.name)

    if mega_total < need_mega:
        # Cycle through pool if corpus is smaller than requested.
        orig = list(mega_pool)
        while mega_total < need_mega and orig:
            for item in orig:
                mega_pool.append(item)
                mega_total += item[2]
                if mega_total >= need_mega:
                    break

    print(
        f"Loaded {len(mega_pool)} long novels ({mega_total:,} chars, "
        f"{sum(x[3] for x in mega_pool):,} rubies, {sum(x[4] for x in mega_pool):,} emphasis) "
        f"in {time.monotonic() - t0:.1f}s",
        flush=True,
    )

    # Assemble mega documents from the pool.
    pool_idx = 0

    def take_doc(target_chars: int) -> tuple[str, int, int, int, int]:
        nonlocal pool_idx
        paras: list[str] = []
        chars = 0
        rubies = 0
        emphs = 0
        while chars < target_chars and pool_idx < len(mega_pool):
            title, wp, wc, wr, we = mega_pool[pool_idx]
            pool_idx += 1
            paras.append(f"―― {title} ――")
            paras.extend(wp)
            paras.append("")
            chars += wc
            rubies += wr
            emphs += we
        return "\n".join(paras), chars, len(paras), rubies, emphs

    doc_a_id = "mega_doc_a"
    doc_b_id = "mega_doc_b"
    doc_c_id = "mega_doc_c"
    long_para_id = "mega_long_para"
    cont_folder_id = "folder_continuous"

    body_a, chars_a, paras_a, rub_a, emp_a = take_doc(args.mega_a)
    write_item(out, paths, doc_a_id, "text", f"長編A（{chars_a // 10000}万字）", "root_manuscript", order_key(0), body_a, "300万字級の超長編テスト文書")

    body_b, chars_b, paras_b, rub_b, emp_b = take_doc(args.mega_b)
    write_item(out, paths, doc_b_id, "text", f"長編B（{chars_b // 10000}万字）", "root_manuscript", order_key(1), body_b, "200万字級の超長編テスト文書")

    body_c, chars_c, paras_c, rub_c, emp_c = take_doc(args.mega_c)
    write_item(out, paths, doc_c_id, "text", f"長編C（{chars_c // 10000}万字）", "root_manuscript", order_key(2), body_c, "100万字級の超長編テスト文書")

    # One single huge paragraph (~50k chars) for worst-case single-paragraph editing/layout.
    long_para_pieces = []
    lp_chars = 0
    for _, wp, _, _, _ in mega_pool:
        for p in wp:
            if p:
                long_para_pieces.append(p)
                lp_chars += len(p)
            if lp_chars >= 50_000:
                break
        if lp_chars >= 50_000:
            break
    long_para_body = "　単一段落ストレス文書。\n" + "".join(long_para_pieces) + "\n　結びの段落。"
    write_item(out, paths, long_para_id, "text", f"超長段落（{lp_chars // 1000}千字単一段落）", "root_manuscript", order_key(3), long_para_body)

    # Continuous multi-chapter folder: args.chapters documents across sub-folders of 20 each.
    write_item(out, paths, cont_folder_id, "folder", "連作短編集", "root_manuscript", order_key(4))
    cont_need = args.chapters * args.chapter_chars
    short_paras: list[tuple[str, list[str]]] = []
    short_total = 0
    research_works: list[tuple[str, list[str]]] = []

    print(f"Scanning medium/short EPUBs for {args.chapters} chapters + {args.research} research items...", flush=True)
    for p in by_hash:
        if short_total >= cont_need and len(research_works) >= args.research:
            break
        sz = p.stat().st_size
        if sz > 400_000 or sz < 4_000 or p.name in used_files:
            continue
        res = extract_epub(p)
        if res is None:
            continue
        title, paras, chars, _, _ = res
        if short_total < cont_need and chars >= 2_000:
            short_paras.append((title, paras))
            short_total += chars
        elif len(research_works) < args.research and 500 <= chars <= 30_000:
            research_works.append((title, paras))

    # Slice short_paras cleanly into args.chapters chapters.
    flat_paras: list[str] = []
    for title, wp in short_paras:
        flat_paras.append(f"【{title}】")
        flat_paras.extend(wp)

    per_folder = 20
    p_cursor = 0
    cont_chars_total = 0
    first_cont_doc_id = None
    for i in range(args.chapters):
        if i % per_folder == 0:
            part_no = i // per_folder + 1
            part_id = f"cont_part_{part_no:03d}"
            write_item(out, paths, part_id, "folder", f"第{part_no}部", cont_folder_id, order_key(part_no - 1))
        ch_id = f"cont_ch_{i + 1:04d}"
        if first_cont_doc_id is None:
            first_cont_doc_id = ch_id
        ch_paras: list[str] = []
        ch_chars = 0
        while ch_chars < args.chapter_chars and flat_paras:
            para = flat_paras[p_cursor % len(flat_paras)]
            p_cursor += 1
            ch_paras.append(para)
            ch_chars += len(para)
        cont_chars_total += ch_chars
        synopsis = ch_paras[0][:80] if ch_paras else ""
        write_item(out, paths, ch_id, "text", f"第{i + 1}話", part_id, order_key(i % per_folder), "\n".join(ch_paras), synopsis)

    # Research archive folder.
    res_folder_id = "folder_research_archive"
    write_item(out, paths, res_folder_id, "folder", "青空資料集", "root_research", order_key(0))
    for i in range(args.research):
        if not research_works:
            break
        title, wp = research_works[i % len(research_works)]
        rid = f"res_{i + 1:04d}"
        write_item(out, paths, rid, "text", f"{title} ({i + 1})", res_folder_id, order_key(i), "\n".join(wp))

    # Build workspace.json according to requested layout.
    pane_a = {"item": doc_a_id, "view": "editor", "subject": [doc_a_id], "mode": "vertical", "zoom": 1.0, "carets": {}}
    pane_b = {"item": doc_b_id, "view": "editor", "subject": [doc_b_id], "mode": "horizontal", "zoom": 1.0, "carets": {}}
    pane_cont = {
        "item": first_cont_doc_id,
        "view": "continuous",
        "subject": [cont_folder_id],
        "continuous": [cont_folder_id],
        "mode": "vertical",
        "zoom": 1.0,
        "carets": {},
    }
    pane_c = {"item": doc_c_id, "view": "editor", "subject": [doc_c_id], "mode": "vertical", "zoom": 1.0, "carets": {}}

    if args.layout == "tiled":
        layout = {
            "split": {
                "axis": "row",
                "ratio": 0.5,
                "first": {
                    "split": {
                        "axis": "column",
                        "ratio": 0.5,
                        "first": {"pane": pane_a},
                        "second": {"pane": pane_cont},
                    }
                },
                "second": {
                    "split": {
                        "axis": "column",
                        "ratio": 0.5,
                        "first": {"pane": pane_b},
                        "second": {"pane": pane_c},
                    }
                },
            }
        }
    elif args.layout == "continuous":
        layout = {"pane": pane_cont}
    else:
        layout = {"pane": pane_a}

    ws = {
        "tree_visible": True,
        "tree_width": 240.0,
        "expanded": ["root_manuscript", cont_folder_id],
        "layout": layout,
        "active_pane": 0,
        "window": {"x": 80.0, "y": 60.0, "width": 1600.0, "height": 960.0, "maximized": False},
        "inspector_visible": True,
        "inspector_width": 300.0,
        "inspector_tab": "details",
    }
    (out / ".ruqoku" / "workspace.json").write_text(json.dumps(ws, ensure_ascii=False, indent=2), encoding="utf-8")

    meta = {
        "project": str(out),
        "layout": args.layout,
        "docs": {
            "mega_a": {"id": doc_a_id, "chars": chars_a, "paras": paras_a, "ruby": rub_a, "emphasis": emp_a},
            "mega_b": {"id": doc_b_id, "chars": chars_b, "paras": paras_b, "ruby": rub_b, "emphasis": emp_b},
            "mega_c": {"id": doc_c_id, "chars": chars_c, "paras": paras_c, "ruby": rub_c, "emphasis": emp_c},
            "long_para": {"id": long_para_id, "chars": lp_chars},
            "continuous_folder": {"id": cont_folder_id, "docs": args.chapters, "chars": cont_chars_total},
            "research_items": args.research,
        },
        "total_manuscript_chars": chars_a + chars_b + chars_c + lp_chars + cont_chars_total,
        "total_items": 3 + 4 + 1 + ((args.chapters + per_folder - 1) // per_folder) + args.chapters + 1 + args.research,
    }
    meta_path = out.parent / "meta.json"
    meta_path.write_text(json.dumps(meta, ensure_ascii=False, indent=2), encoding="utf-8")

    elapsed = time.monotonic() - t0
    print(f"\nCreated stress project at {out} in {elapsed:.1f}s:")
    print(f"  長編A: {chars_a:,} chars, {paras_a:,} paras ({rub_a:,} rubies, {emp_a:,} emphasis)")
    print(f"  長編B: {chars_b:,} chars, {paras_b:,} paras ({rub_b:,} rubies, {emp_b:,} emphasis)")
    print(f"  長編C: {chars_c:,} chars, {paras_c:,} paras ({rub_c:,} rubies, {emp_c:,} emphasis)")
    print(f"  超長段落: {lp_chars:,} chars in 1 paragraph")
    print(f"  連作短編集 (continuous): {args.chapters} docs, {cont_chars_total:,} chars")
    print(f"  青空資料集 (research): {args.research} docs")
    print(f"  Total items: {meta['total_items']:,}, Total manuscript chars: {meta['total_manuscript_chars']:,}")
    print(f"  Layout: {args.layout} (workspace.json ready)")
    print(f"  Meta: {meta_path}")


if __name__ == "__main__":
    main()
