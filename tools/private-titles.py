#!/usr/bin/env python3
"""Writes core/pikko-agent/src/computer/private_titles/words.rs: what browsers put in
the title of a private window, in every language they ship. Copied from the
browsers' own translations, never typed by hand. Run on a Mac with Safari:

  tools/private-titles.py SRC >core/pikko-agent/src/computer/private_titles/words.rs

SRC holds (get them with a blobless, sparse clone; nothing in them is run):
  firefox*/    github.com/mozilla-l10n/firefox-l10n, one checkout for each
               revision wanted (a release's is in its l10n-changesets.json)
               <locale>/browser/browser/browser.ftl
  chromium*/   chrome/app/resources/generated_resources_<locale>.xtb
  brave*/      github.com/brave/brave-core
               app/resources/generated_resources_<locale>.xtb
  opera*/      the localization/*.pak files of opera-stable's .deb

Titles the words "private" and "incognito" already find are left out
(rules.rs looks for those anywhere in a title). Microsoft Edge needs nothing
here: its .deb (159.0.4402.55) keeps "InPrivate" in all its 84 languages.
"""

import glob
import os
import plistlib
import re
import struct
import sys

HOLE = "\0"
SAFARI = "/System/Cryptexes/OS/System/Library/PrivateFrameworks/Safari.framework/Versions/A/Resources"
# grit's ids of IDS_ACCESSIBLE_INCOGNITO_WINDOW_TITLE_FORMAT: "$1 (Incognito)"
# in Chromium, "$1 (Private)" in Brave.
CHROMIUM_IDS = {"6751344591405861699", "6827869674836193263"}
FTL_MESSAGES = (
    "browser-main-private-window-title",
    "browser-main-private-suffix-for-content",
    # Firefox ESR 140 and older: the attributes named "...private...".
    "browser-main-window-titles",
    "browser-main-window-mac-titles",
    "browser-main-window-window-titles",
    "browser-main-window-mac-window-titles",
)


def firefox(src):
    for path in sorted(glob.glob(src + "/*/browser/browser/browser.ftl")):
        with open(path, encoding="utf-8") as f:
            text = f.read()
        for m in re.finditer(r"^([\w-]+) =(.*(?:\n(?:[ \t}].*)?)*)", text, re.M):
            if m.group(1) not in FTL_MESSAGES:
                continue
            attrs = re.split(r"^\s+\.([\w-]+) =", m.group(2), flags=re.M)
            values = [attrs[0]] + [v for k, v in zip(attrs[1::2], attrs[2::2]) if "private" in k]
            for value in values:
                if "->" in value:
                    found = re.findall(r"^\s*\*?\[[\w-]+\][ \t]*(\S.*)$", value, re.M)
                    found = [v for v in found if "->" not in v]
                else:
                    found = [" ".join(value.split())] if value.strip() else []
                for v in found:
                    yield re.sub(r"\{[^{}]*\}", HOLE, v)


def xtb(src):
    for path in sorted(glob.glob(src + "/**/generated_resources_*.xtb", recursive=True)):
        with open(path, encoding="utf-8") as f:
            for m in re.finditer(r'<translation id="(\d+)">(.*?)</translation>', f.read(), re.S):
                if m.group(1) in CHROMIUM_IDS:
                    yield re.sub(r"<ph [^>]*/>", HOLE, m.group(2))


def pak(path):
    """A Chromium resource pack (version 5) as {id: text}."""
    with open(path, "rb") as f:
        d = f.read()
    version, encoding, count, aliases = struct.unpack_from("<IB3xHH", d)
    if version != 5 or encoding != 1:
        raise SystemExit(f"{path}: not a version 5 UTF-8 pack")
    at = [struct.unpack_from("<HI", d, 12 + 6 * i) for i in range(count + 1)]
    out = {a[0]: d[a[1] : b[1]] for a, b in zip(at, at[1:])}
    for i in range(aliases):
        new, old = struct.unpack_from("<HH", d, 12 + 6 * (count + 1) + 4 * i)
        out[new] = out[at[old][0]]
    return {k: v.decode("utf-8", "replace") for k, v in out.items()}


def opera(src):
    (english,) = glob.glob(src + "/**/en-US.pak", recursive=True)
    (key,) = [k for k, v in pak(english).items() if v == "$1 (Private)"]
    for path in sorted(glob.glob(os.path.dirname(english) + "/*.pak")):
        yield pak(path)[key].replace("$1", HOLE)


def safari():
    for path in sorted(glob.glob(SAFARI + "/*.lproj/Localizable.strings")):
        with open(path, "rb") as f:
            d = plistlib.load(f)
        yield re.sub(r"%(\[\w+\])?@", HOLE, d["%@, Private Browsing"])
        yield d["Private Browsing (window title)"]


def clean(s):
    """As `clean` in private_titles.rs: small letters, no marks for writing
    direction, single spaces."""
    s = re.sub("[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]", "", s)
    return re.sub(r"\s+", " ", s).lower()


def words(s):
    return any(c.isalpha() for c in s)


def start(s):
    """`s` from its first letter or opening bracket."""
    return re.sub(r"^[^\w(（]+", "", s)


def main(src):
    tails, heads, openings = set(), set(), set()

    def add(template, safari_one=False):
        parts = [clean(p) for p in template.split(HOLE)]
        if words(parts[-1]):
            tails.add(start(parts[-1]).rstrip())
            return
        part = next(p for p in reversed(parts[:-1]) if words(p))
        (openings if safari_one else heads).add(start(part))

    for d in sorted(os.listdir(src)):
        read = {"firefox": firefox, "chromium": xtb, "brave": xtb, "opera": opera}[
            re.match("[a-z]+", d).group()
        ]
        found = list(read(os.path.join(src, d)))
        if len(found) < 40:
            raise SystemExit(f"{d}: only {len(found)} titles found")
        for t in found:
            add(t)
    for t in safari():
        add(t, True)

    def needed(found):
        return sorted(w for w in found if "private" not in w and "incognito" not in w)

    print("//! Written by tools/private-titles.py from the browsers' own translations")
    print("//! (Firefox, Chromium, Brave, Opera, Safari). Don't edit by hand.")
    for name, doc, found in (
        ("TAILS", "How a private window's title ends.", tails),
        ("HEADS", "What comes just before the browser's name, which ends the title.", heads),
        ("OPENINGS", "How a private window's title starts, before the page's title.", openings),
    ):
        print(f"\n/// {doc}\n#[rustfmt::skip]\npub(super) const {name}: &[&str] = &[")
        for w in needed(found):
            print(f'    "{w}",')
        print("];")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    main(sys.argv[1])
