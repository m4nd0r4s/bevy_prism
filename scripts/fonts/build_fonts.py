#!/usr/bin/env python3
"""Regenerates the inspector's embedded fonts (prism-az1.2, `docs/spikes/ux.md` (a)).

Outputs, into `crates/prism_inspector/src/fonts/`:

  lucide-subset.ttf        the icons of `icons.txt`, re-mapped to U+E000 + line index   (ISC, MIT)
  Inter-subset.ttf         Inter 4.1 variable (opsz pinned at 14, wght 400..600), Latin subset  (OFL)
  JetBrainsMono-subset.ttf JetBrains Mono 2.304 variable (wght 400..600), Latin subset (OFL)
  icons.rs                 `enum Icon` with the glyph of each icon (generated, do not edit)
  LICENSE-*.txt            the license texts the sources ship (the OFL asks for them next to the fonts)

The sources are pinned by version and SHA-256 and downloaded into `--cache` (default
`$TMPDIR/prism-fonts`); a changed hash aborts. The script is deterministic: running it twice gives
byte-identical files (`--check` rebuilds in memory and compares with what is on disk).

Needs fontTools and brotli (`uv venv v && uv pip install --python v/bin/python fonttools brotli`);
`scripts/fonts/build.sh` does that in a throw-away venv and runs this script.
"""

import argparse
import hashlib
import io
import json
import os
import sys
import tarfile
import tempfile
import urllib.request
import zipfile
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

ROOT = Path(__file__).resolve().parents[2]
ICON_LIST = Path(__file__).with_name("icons.txt")
OUT_DEFAULT = ROOT / "crates/prism_inspector/src/fonts"

SOURCES = {
    "lucide": (
        "https://registry.npmjs.org/lucide-static/-/lucide-static-1.88.0.tgz",
        "991739186ad4cd2835a27e90c0f117b61f18c81eac522e789dade10eaf8c373c",
    ),
    "inter": (
        "https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip",
        "9883fdd4a49d4fb66bd8177ba6625ef9a64aa45899767dde3d36aa425756b11e",
    ),
    "jbm": (
        "https://github.com/JetBrains/JetBrainsMono/releases/download/v2.304/JetBrainsMono-2.304.zip",
        "6f6376c6ed2960ea8a963cd7387ec9d76e3f629125bc33d1fdcd7eb7012f7bbf",
    ),
}

PUA_BASE = 0xE000

# What the UI text needs: Basic Latin, a few Latin-1 signs, typographic punctuation, arrows, math
# signs and the key glyphs of the shortcut pills (command, option, shift, control, backspace,
# return). A code point the font lacks is skipped.
TEXT_UNICODES = (
    list(range(0x20, 0x7F))
    + [0xA0, 0xB0, 0xB1, 0xB5, 0xB7, 0xD7, 0xF7]
    + [0x2013, 0x2014, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2026]
    + [0x2190, 0x2191, 0x2192, 0x2193, 0x2212, 0x2248, 0x2260, 0x2264, 0x2265]
    + [0x2318, 0x2325, 0x21E7, 0x2303, 0x232B, 0x21B5, 0x25B8, 0x25BE, 0x25CF, 0x25CC, 0x2713]
)


def fetch(name: str, cache: Path) -> bytes:
    url, sha = SOURCES[name]
    cache.mkdir(parents=True, exist_ok=True)
    path = cache / url.rsplit("/", 1)[1]
    if not path.exists():
        print(f"downloading {url}")
        with urllib.request.urlopen(url) as r:
            path.write_bytes(r.read())
    data = path.read_bytes()
    got = hashlib.sha256(data).hexdigest()
    if got != sha:
        sys.exit(f"{path}: sha256 {got} != pinned {sha}")
    return data


def read_icon_list():
    icons = []
    for line in ICON_LIST.read_text().splitlines():
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        variant, lucide = line.split()
        icons.append((variant, lucide))
    variants = [v for v, _ in icons]
    names = [n for _, n in icons]
    assert len(set(variants)) == len(variants), "duplicate variant in icons.txt"
    assert len(set(names)) == len(names), "duplicate lucide icon in icons.txt"
    return icons


def save(font: TTFont) -> bytes:
    buf = io.BytesIO()
    font.save(buf)
    return buf.getvalue()


def pin(font: TTFont, axes) -> TTFont:
    """Limits the variable axes, then round-trips through bytes (subsetting the instancer's output
    directly trips over glyph variations that are still lazy)."""
    font = instancer.instantiateVariableFont(font, axes)
    return TTFont(io.BytesIO(save(font)), recalcTimestamp=False)


def subset_options(features):
    o = subset.Options()
    o.layout_features = features
    o.hinting = False
    o.desubroutinize = True
    o.recalc_timestamp = False  # reproducible output
    o.notdef_outline = True
    o.name_IDs = [0, 1, 2, 3, 4, 5, 6, 13, 14, 16, 17]
    o.glyph_names = False
    return o


def build_lucide(tgz: bytes, icons):
    with tarfile.open(fileobj=io.BytesIO(tgz), mode="r:gz") as t:
        ttf = t.extractfile("package/font/lucide.ttf").read()
        codepoints = json.load(t.extractfile("package/font/codepoints.json"))
        lic = t.extractfile("package/LICENSE").read()
    font = TTFont(io.BytesIO(ttf), recalcTimestamp=False)
    # Lucide's GSUB (one ligature per icon name, so CSS can say `ligature`) does not parse; icons
    # are drawn by code point, so the layout tables go.
    for tag in ("GSUB", "GPOS", "GDEF"):
        if tag in font:
            del font[tag]
    best = font.getBestCmap()
    chosen = []  # (new code point, glyph name)
    for i, (variant, lucide) in enumerate(icons):
        if lucide not in codepoints:
            sys.exit(f"icons.txt: `{lucide}` ({variant}) is not in this Lucide release")
        glyph = best[codepoints[lucide]]
        chosen.append((PUA_BASE + i, glyph, codepoints[lucide]))
    sub = subset.Subsetter(subset_options([]))
    sub.populate(unicodes=[c[2] for c in chosen])
    sub.subset(font)
    cmap = font["cmap"]
    new_map = {cp: glyph for cp, glyph, _ in chosen}
    tables = []
    for t in cmap.tables:
        if t.format in (4, 12) and t.isUnicode():
            t.cmap = dict(new_map)
            tables.append(t)
    cmap.tables = tables
    font["post"].formatType = 3.0
    for rec in font["name"].names:
        if rec.nameID in (1, 16):
            rec.string = "Prism Icons"
        elif rec.nameID == 4:
            rec.string = "Prism Icons Regular"
        elif rec.nameID == 6:
            rec.string = "PrismIcons-Regular"
    return save(font), lic


def build_inter(zipped: bytes):
    with zipfile.ZipFile(io.BytesIO(zipped)) as z:
        var = z.read("InterVariable.ttf")
        lic = z.read("LICENSE.txt")
    font = TTFont(io.BytesIO(var), recalcTimestamp=False)
    font = pin(font, {"opsz": 14, "wght": (400, 600)})
    sub = subset.Subsetter(subset_options(["kern", "tnum", "zero", "case"]))
    sub.populate(unicodes=TEXT_UNICODES)
    sub.subset(font)
    return save(font), lic


def build_jbm(zipped: bytes):
    with zipfile.ZipFile(io.BytesIO(zipped)) as z:
        var = z.read("fonts/variable/JetBrainsMono[wght].ttf")
        lic = z.read("OFL.txt")
    font = TTFont(io.BytesIO(var), recalcTimestamp=False)
    font = pin(font, {"wght": (400, 600)})
    sub = subset.Subsetter(subset_options(["kern", "zero"]))
    sub.populate(unicodes=TEXT_UNICODES)
    sub.subset(font)
    return save(font), lic


def icons_rs(icons) -> str:
    n = len(icons)
    out = [
        "//! GENERATED by `scripts/fonts/build_fonts.py` from `scripts/fonts/icons.txt`; do not edit.",
        "//!",
        "//! One variant per icon of the embedded Lucide subset (`lucide-subset.ttf`). The glyph of the",
        f"//! Nth icon is the private-use code point U+E000 + N, so the list only grows at its end.",
        "",
        "#![allow(missing_docs)]",
        "",
        "/// An icon of the embedded icon font; draw it as text in the `Prism Icons` family.",
        "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]",
        "pub enum Icon {",
    ]
    out += [f"    {v}," for v, _ in icons]
    out += [
        "}",
        "",
        "impl Icon {",
        f"    /// Every icon, in the order of the list.",
        f"    pub const ALL: [Icon; {n}] = [",
    ]
    out += [f"        Icon::{v}," for v, _ in icons]
    out += [
        "    ];",
        "",
        "    /// The icon's glyph: a private-use character of the `Prism Icons` font.",
        "    pub const fn glyph(self) -> char {",
        "        match self {",
    ]
    out += [f"            Icon::{v} => '\\u{{{PUA_BASE + i:X}}}'," for i, (v, _) in enumerate(icons)]
    out += [
        "        }",
        "    }",
        "",
        "    /// The name of the icon in Lucide (<https://lucide.dev/icons>).",
        "    pub const fn lucide_name(self) -> &'static str {",
        "        match self {",
    ]
    out += [f'            Icon::{v} => "{lucide}",' for v, lucide in icons]
    out += ["        }", "    }", "}", ""]
    return "\n".join(out)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    ap.add_argument("--cache", type=Path, default=Path(os.environ.get("TMPDIR", tempfile.gettempdir())) / "prism-fonts")
    ap.add_argument("--out", type=Path, default=OUT_DEFAULT)
    ap.add_argument("--check", action="store_true", help="compare with the files on disk instead of writing")
    args = ap.parse_args()

    icons = read_icon_list()
    lucide, lucide_lic = build_lucide(fetch("lucide", args.cache), icons)
    inter, inter_lic = build_inter(fetch("inter", args.cache))
    jbm, jbm_lic = build_jbm(fetch("jbm", args.cache))
    files = {
        "lucide-subset.ttf": lucide,
        "Inter-subset.ttf": inter,
        "JetBrainsMono-subset.ttf": jbm,
        "icons.rs": icons_rs(icons).encode(),
        "LICENSE-Lucide.txt": lucide_lic,
        "LICENSE-Inter.txt": inter_lic,
        "LICENSE-JetBrainsMono.txt": jbm_lic,
    }
    bad = False
    for name, data in files.items():
        path = args.out / name
        if args.check:
            same = path.exists() and path.read_bytes() == data
            print(f"{'ok     ' if same else 'DIFFERS'} {name}")
            bad |= not same
        else:
            args.out.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
            print(f"wrote {path.relative_to(ROOT) if path.is_relative_to(ROOT) else path}: {len(data):,} bytes")
    if args.check and bad:
        sys.exit(1)


if __name__ == "__main__":
    main()
