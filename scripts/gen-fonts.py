#!/usr/bin/env python3
"""Generates the bundled fallback font subsets of `resources/fonts/`.

ES's fallback chain (`Font.cpp`, `getFallbackFontPaths`) only uses fonts
installed on the system (DejaVuSans, FreeMono, DroidSansFallbackFull under
`/usr/share/fonts`); MiSTer Linux has none of them, so translated menus,
the on-screen keyboard's kana and Hangul, and the UI icons would render as
missing glyphs there. This script cuts openly licensed fonts down to the
code points MiSTerStation needs, sized for the DE10-Nano's SD card and RAM.

Sources (licenses in `LICENSES/`):

* icons.ttf: Font Awesome 4.7.0 `fontawesome-webfont.ttf`, SIL OFL 1.1,
  https://github.com/FortAwesome/Font-Awesome/raw/v4.7.0/fonts/fontawesome-webfont.ttf
  Kept: every private-use code point the code uses (`\\u{Fxxx}` in `src/`,
  tests excluded) plus the ones Batocera's EmulationStation uses
  (`BATOCERA_ICONS`, from `_U("\\uFxxx")` at batocera-emulationstation
  703116c6a), so later features find them.
* latin-greek-cyrillic.ttf: Open Sans Condensed Regular, SIL OFL 1.1 (no
  Reserved Font Name), https://github.com/googlefonts/opensans (Debian
  `fonts-open-sans`, `/usr/share/fonts/truetype/open-sans/OpenSans-CondensedRegular.ttf`).
  Kept: Latin Extended-A/B, combining marks, Greek, Cyrillic, Latin
  Extended Additional (Vietnamese), general punctuation and currency
  signs, minus what ES's menu font (`resources/opensans_hebrew_condensed_regular.ttf`)
  already has. Same design as ES's font.
* cjk.ttf: Droid Sans Fallback (`DroidSansFallbackFull.ttf`), Apache 2.0,
  https://android.googlesource.com/platform/frameworks/base/+/refs/heads/android10-release/data/fonts/DroidSansFallbackFull.ttf
  (Debian `fonts-droid-fallback`). Kept: kana, CJK symbols and
  punctuation, halfwidth and fullwidth forms, and the common ideographs:
  GB2312 level 1, JIS X 0208 level 1, Big5 level 1, plus every ideograph
  of the zh_CN, zh_TW and ja_JP catalogs given with `--catalogs`.
* hangul.ttf: Nanum Gothic Regular, SIL OFL 1.1 (Reserved Font Names
  Nanum, NanumGothic...), https://github.com/google/fonts/raw/main/ofl/nanumgothic/NanumGothic-Regular.ttf
  Kept: Hangul Jamo, Hangul Compatibility Jamo and all 11,172 Hangul
  syllables (the on-screen keyboard composes any syllable; the 2,350
  syllables of KS X 1001 alone would still take 1.2 MB hinted). The
  TrueType hinting is dropped (1.3 MB instead of 1.9 MB): FreeType's
  auto-hinter renders it, like the unhinted Droid Sans Fallback.
* arabic.ttf: Vazirmatn Regular v33.003, SIL OFL 1.1,
  https://github.com/rastikerdar/vazirmatn/raw/v33.003/fonts/ttf/Vazirmatn-Regular.ttf
  Kept: Arabic, Arabic Supplement and the Arabic presentation forms A and
  B (MiSTerStation shapes Arabic into presentation forms itself; FreeType
  alone does no shaping).
* latin.ttf: DejaVu Sans 2.37 (`DejaVuSans.ttf`, Debian
  `fonts-dejavu-core`, `/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf`),
  Bitstream Vera license with DejaVu's public-domain changes,
  https://dejavu-fonts.github.io/
  Kept: Basic Latin and Latin-1 Supplement. ES's first system fallback
  font, for the theme fonts that lack some of those characters (an icon
  font with digits only, whose layout still reads the `S` glyph's
  bearing): it stands in for the system file where that is missing, so
  such text renders and sits where it does on a Debian system.

Each subset is written when its source is given.

Hebrew needs no file: ES's own `opensans_hebrew_condensed_regular.ttf` is
the Hebrew fallback.

The subsets keep outlines, metrics and TrueType hinting (except
hangul.ttf) unchanged (glyph
bitmaps are those of the original fonts); the OpenType layout tables are
dropped (FreeType's `FT_Load_Char` does not use them) and so are glyph
names. Every subset is renamed "MiSTerStation <part>": a subset is a
Modified Version under the OFL, which may not keep a Reserved Font Name.
The output is deterministic for the same inputs.

    python3 scripts/gen-fonts.py \\
        --fontawesome fontawesome-webfont.ttf \\
        --opensans-condensed OpenSans-CondensedRegular.ttf \\
        --droid DroidSansFallbackFull.ttf \\
        --nanum NanumGothic-Regular.ttf \\
        --vazirmatn Vazirmatn-Regular.ttf \\
        --dejavu /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf \\
        --catalogs batocera-emulationstation/locale/lang

Needs fontTools (`pip install fonttools`).
"""

import argparse
import os
import re
import sys

from fontTools import subset
from fontTools.ttLib import TTFont

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

# `_U("\uFxxx")` code points of batocera-emulationstation 703116c6a that
# Font Awesome 4.7 has (its F3xx ones are Batocera's image substitutions).
BATOCERA_ICONS = [
    0xF002, 0xF005, 0xF006, 0xF007, 0xF011, 0xF013, 0xF014, 0xF019, 0xF023,
    0xF028, 0xF02D, 0xF031, 0xF03D, 0xF03E, 0xF046, 0xF04B, 0xF04C, 0xF057,
    0xF058, 0xF059, 0xF05A, 0xF05B, 0xF05E, 0xF06A, 0xF06E, 0xF070, 0xF071,
    0xF073, 0xF079, 0xF07C, 0xF07E, 0xF085, 0xF087, 0xF088, 0xF091, 0xF096,
    0xF0A0, 0xF0AC, 0xF0C5, 0xF0C7, 0xF0E8, 0xF108, 0xF10C, 0xF111, 0xF114,
    0xF11B, 0xF11C, 0xF11E, 0xF124, 0xF127, 0xF141, 0xF144, 0xF149, 0xF15D,
    0xF15E, 0xF160, 0xF161, 0xF162, 0xF163, 0xF164, 0xF165, 0xF176, 0xF177,
    0xF1B9, 0xF1DE,
]


def ranges(*pairs):
    out = set()
    for a, b in pairs:
        out.update(range(a, b + 1))
    return out


def source_icons():
    """Private-use code points written as `\\u{Fxxx}` in src/ (tests excluded)."""
    found = set()
    pattern = re.compile(r"\\u\{([Ff][0-9A-Fa-f]{3})\}")
    for dirpath, dirnames, filenames in os.walk(os.path.join(ROOT, "src")):
        dirnames.sort()
        for name in sorted(filenames):
            if not name.endswith(".rs") or name == "tests.rs":
                continue
            with open(os.path.join(dirpath, name), encoding="utf-8") as f:
                text = f.read()
            # unit tests live at the end of the file
            text = text.split("#[cfg(test)]")[0]
            for m in pattern.finditer(text):
                cp = int(m.group(1), 16)
                if 0xF000 <= cp <= 0xF8FF:
                    found.add(cp)
    return found


def decode_table(codec, lead, trail):
    """Characters of a double-byte charset over a lead/trail byte grid."""
    out = set()
    for hi in range(lead[0], lead[1] + 1):
        for lo in range(trail[0], trail[1] + 1):
            try:
                s = bytes([hi, lo]).decode(codec)
            except UnicodeDecodeError:
                continue
            if len(s) == 1:
                out.add(ord(s))
    return out


def common_ideographs():
    gb2312_l1 = decode_table("gb2312", (0xB0, 0xD7), (0xA1, 0xFE))
    jis_l1 = decode_table("euc_jp", (0xB0, 0xCF), (0xA1, 0xFE))
    big5_l1 = set()
    for hi in range(0xA4, 0xC7):
        for lo in list(range(0x40, 0x7F)) + list(range(0xA1, 0xFF)):
            if (hi, lo) > (0xC6, 0x7E):
                break
            try:
                s = bytes([hi, lo]).decode("big5")
            except UnicodeDecodeError:
                continue
            if len(s) == 1:
                big5_l1.add(ord(s))
    is_han = lambda c: 0x4E00 <= c <= 0x9FFF or 0x3400 <= c <= 0x4DBF
    return {c for c in gb2312_l1 | jis_l1 | big5_l1 if is_han(c)}


def catalog_characters(catalog_dirs, languages):
    out = set()
    for d in catalog_dirs:
        for lang in languages:
            for sub in ("LC_MESSAGES/emulationstation2.po", "misterstation.po"):
                path = os.path.join(d, lang, sub)
                if not os.path.exists(path):
                    continue
                with open(path, encoding="utf-8") as f:
                    for line in f:
                        if line.startswith("msgstr") or line.startswith('"'):
                            out.update(ord(c) for c in line)
    return out


def cmap_of(path):
    return set(TTFont(path).getBestCmap())


def write_subset(src, out_name, unicodes, family, hinting=True):
    available = cmap_of(src)
    keep = sorted(c for c in unicodes if c in available)
    options = subset.Options()
    options.layout_features = []
    options.layout_closure = False
    options.drop_tables += ["GSUB", "GPOS", "GDEF", "kern", "DSIG", "FFTM", "BASE", "JSTF", "MATH"]
    options.hinting = hinting
    options.glyph_names = False
    options.name_IDs = [0, 1, 2, 3, 4, 5, 6]
    options.name_languages = [0x409]
    options.notdef_outline = True
    options.recalc_timestamp = False
    options.prune_unicode_ranges = True
    font = subset.load_font(src, options)
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=keep)
    subsetter.subset(font)
    # A subset is a Modified Version under the OFL: rename it.
    name = font["name"]
    full = f"MiSTerStation {family}"
    ps = full.replace(" ", "")
    for rec in list(name.names):
        if rec.nameID in (1, 16):
            rec.string = full
        elif rec.nameID in (4, 18):
            rec.string = full
        elif rec.nameID == 6:
            rec.string = ps
        elif rec.nameID == 3:
            rec.string = f"{ps};subset"
        elif rec.nameID == 17:
            rec.string = "Regular"
    name.names = [r for r in name.names if r.nameID not in (16, 17, 18)]
    out = os.path.join(ROOT, "resources", "fonts", out_name)
    os.makedirs(os.path.dirname(out), exist_ok=True)
    subset.save_font(font, out, options)
    print(f"{out_name}: {len(keep)} code points, {os.path.getsize(out)} bytes")


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("--fontawesome")
    p.add_argument("--opensans-condensed")
    p.add_argument("--droid")
    p.add_argument("--nanum")
    p.add_argument("--vazirmatn")
    p.add_argument("--dejavu")
    p.add_argument("--catalogs", action="append", default=[],
                   help="locale directory holding <lang>/LC_MESSAGES/*.po or <lang>/misterstation.po")
    args = p.parse_args()

    if args.fontawesome:
        icons = source_icons() | set(BATOCERA_ICONS)
        missing = sorted(c for c in icons if c not in cmap_of(args.fontawesome))
        if missing:
            print("icons missing from Font Awesome: " + " ".join(f"U+{c:04X}" for c in missing),
                  file=sys.stderr)
        write_subset(args.fontawesome, "icons.ttf", icons, "Icons")

    if args.opensans_condensed:
        main_font = cmap_of(os.path.join(ROOT, "resources",
                                         "opensans_hebrew_condensed_regular.ttf"))
        latin = ranges((0x0100, 0x024F), (0x0300, 0x036F), (0x0370, 0x03FF), (0x0400, 0x04FF),
                       (0x1E00, 0x1EFF), (0x2000, 0x206F), (0x20A0, 0x20CF)) - main_font
        write_subset(args.opensans_condensed, "latin-greek-cyrillic.ttf", latin,
                     "Latin Greek Cyrillic")

    if args.droid:
        catalogs = list(args.catalogs)
        own = os.path.join(ROOT, "resources", "locale")
        if os.path.isdir(own):
            catalogs.append(own)
        kana = ranges((0x3000, 0x303F), (0x3040, 0x30FF), (0x31F0, 0x31FF), (0xFF00, 0xFFEF))
        cjk = kana | common_ideographs()
        cjk |= {c for c in catalog_characters(catalogs, ["zh_CN", "zh_TW", "ja_JP", "ja", "zh"])
                if c >= 0x2E80}
        write_subset(args.droid, "cjk.ttf", cjk, "CJK")

    if args.nanum:
        hangul = ranges((0x1100, 0x11FF), (0x3130, 0x318F), (0xAC00, 0xD7A3))
        # Nanum Gothic's TrueType hinting would make the file 1.9 MB instead
        # of 1.3 MB; unhinted, FreeType's auto-hinter renders it, as it does
        # the (unhinted) Droid Sans Fallback.
        write_subset(args.nanum, "hangul.ttf", hangul, "Hangul", hinting=False)

    if args.vazirmatn:
        arabic = ranges((0x0600, 0x06FF), (0x0750, 0x077F), (0xFB50, 0xFDFF), (0xFE70, 0xFEFF))
        write_subset(args.vazirmatn, "arabic.ttf", arabic, "Arabic")

    if args.dejavu:
        # ES's first system fallback font, where the system lacks it (see
        # `latin.ttf` above)
        write_subset(args.dejavu, "latin.ttf", ranges((0x0020, 0x007E), (0x00A0, 0x00FF)),
                     "Latin")


if __name__ == "__main__":
    main()
