#!/usr/bin/env python3
"""Build data/places.bin for Plutos Photos from GeoNames (CC BY 4.0).

Run by a person with network access, never at runtime:
  build_places.py                      downloads cities15000.zip and admin1CodesASCII.txt
  build_places.py --from-tsv F.tsv     reads tab-separated: name, region, country, lat, lon
Output (little endian), see src/places.rs:
  "PKPL" u32 version=1, u32 n_cells, u32 n_records, u32 strings_len
  n_cells x (u32 cell, u32 first_record)      sorted by cell, cell = (floor(lat)+90)*360 + floor(lon)+180
  n_records x (f32 lat, f32 lon, u32 name_off, u32 region_off, u8 cc[2], u8 pad[2])   sorted by cell
  strings: UTF-8, each NUL terminated
"""
import argparse, hashlib, io, math, struct, sys, urllib.request, zipfile

BASE = "https://download.geonames.org/export/dump/"


def fetch(name):
    req = urllib.request.Request(BASE + name, headers={"User-Agent": "pikko-places-builder"})
    with urllib.request.urlopen(req, timeout=120) as r:
        return r.read()


def from_geonames():
    z = zipfile.ZipFile(io.BytesIO(fetch("cities15000.zip")))
    admin = {}
    for line in fetch("admin1CodesASCII.txt").decode("utf-8").splitlines():
        p = line.split("\t")
        if len(p) >= 2:
            admin[p[0]] = p[1]
    rows = []
    for line in z.read("cities15000.txt").decode("utf-8").splitlines():
        p = line.split("\t")
        if len(p) < 11:
            continue
        name, lat, lon, cc, a1 = p[2] or p[1], float(p[4]), float(p[5]), p[8], p[10]
        rows.append((name, admin.get(f"{cc}.{a1}", ""), cc, lat, lon))
    return rows


def from_tsv(path):
    rows = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.rstrip("\n")
            if not line or line.startswith("#"):
                continue
            n, r, c, la, lo = line.split("\t")
            rows.append((n, r, c, float(la), float(lo)))
    return rows


def cell(lat, lon):
    return (min(179, max(0, math.floor(lat) + 90))) * 360 + min(359, max(0, math.floor(lon) + 180))


def build(rows):
    rows = sorted(rows, key=lambda r: (cell(r[3], r[4]), r[0]))
    strings = bytearray()
    offs = {}

    def intern(s):
        if s not in offs:
            offs[s] = len(strings)
            strings.extend(s.encode("utf-8") + b"\0")
        return offs[s]

    recs, cells = bytearray(), []
    for i, (n, r, c, la, lo) in enumerate(rows):
        k = cell(la, lo)
        if not cells or cells[-1][0] != k:
            cells.append((k, i))
        cc = (c.encode("ascii") + b"??")[:2]
        recs += struct.pack("<ffII2s2x", la, lo, intern(n), intern(r), cc)
    out = bytearray(b"PKPL")
    out += struct.pack("<IIII", 1, len(cells), len(rows), len(strings))
    for k, first in cells:
        out += struct.pack("<II", k, first)
    out += recs + strings
    return bytes(out)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--from-tsv")
    ap.add_argument("--out", default="data/places.bin")
    a = ap.parse_args()
    data = build(from_tsv(a.from_tsv) if a.from_tsv else from_geonames())
    with open(a.out, "wb") as f:
        f.write(data)
    print(f"{a.out}: {len(data)} bytes, sha256 {hashlib.sha256(data).hexdigest()}")


if __name__ == "__main__":
    sys.exit(main())
