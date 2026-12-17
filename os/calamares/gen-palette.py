#!/usr/bin/env python3
"""palette.toml -> palette.js (QML `import "palette.js" as P`). usage: gen-palette.py PALETTE.toml OUT.js
Once SP1 Task 8's tokens.css is on the branch, this reads the generated copy of it instead."""
import json
import sys
import tomllib

p = tomllib.load(open(sys.argv[1], "rb"))
with open(sys.argv[2], "w", encoding="utf-8") as f:
    f.write(".pragma library\n")
    for k, v in p["colors"].items():
        f.write(f"var {k} = {json.dumps(v)};\n")
    for k, v in p["fonts"].items():
        f.write(f"var font_{k} = {json.dumps(v)};\n")
