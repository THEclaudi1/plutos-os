#!/usr/bin/env python3
"""Copy lint (plan Task 30, global style rule): none of GPT ESP LUKS subvolume initramfs grub fsck
may appear in any value of the installer's copy files. Whole words, any capitals.
usage: lint-copy.py [FILE.toml ...]   (default: every copy/*.toml next to this script's parent)"""
import pathlib
import re
import sys
import tomllib

JARGON = ["GPT", "ESP", "LUKS", "subvolume", "initramfs", "grub", "fsck"]
RX = re.compile(r"\b(" + "|".join(JARGON) + r")\b", re.I)


def values(node, path=""):
    if isinstance(node, dict):
        for k, v in node.items():
            yield from values(v, f"{path}.{k}" if path else k)
    elif isinstance(node, list):
        for i, v in enumerate(node):
            yield from values(v, f"{path}[{i}]")
    elif isinstance(node, str):
        yield path, node


def lint(files):
    bad = []
    for f in files:
        data = tomllib.loads(pathlib.Path(f).read_text(encoding="utf-8"))
        for path, text in values(data):
            m = RX.search(text)
            if m:
                bad.append(f"{pathlib.Path(f).name}: {path}: jargon '{m.group(1)}'")
    return bad


if __name__ == "__main__":
    args = sys.argv[1:] or sorted(str(p) for p in (pathlib.Path(__file__).resolve().parent.parent / "copy").glob("*.toml"))
    problems = lint(args)
    for p in problems:
        print("FAIL", p)
    print(f"lint-copy: {len(args)} file(s), {len(problems)} problem(s)")
    sys.exit(1 if problems else 0)
