#!/usr/bin/env python3
"""Generates `resources/splash.svg`, MiSTerStation's loading screen logo.

The picture is the repository's icon (`assets/brand/misterstation.svg`)
next to the "MiSTerStation" title, laid out like
`assets/brand/social-preview.svg` (title only), on a transparent
background, in ES's 1280x720 viewBox: the loading screen draws it at 60 %
of the screen width.

SVGs are rasterized by the port of ES's nanosvg, which renders no
`<text>`, no nested `<svg>`, no `clipPath`, no filter and no `<image>`, so
the file holds only shapes, paths and gradients:

* the title is DejaVu Sans Bold (Bitstream Vera licence, see
  `LICENSES/DejaVu.txt`) turned into paths by Inkscape
  (`--export-text-to-path`), moved and rounded to 0.1 unit here;
* the icon is inlined with a transform; the parts its `crt` clip path cut
  (the first and last scanlines, the two side panels) are redrawn already
  clipped, with arcs of the screen's rounded corners;
* gradient coordinates are percentages: nanosvg reads unitless
  `objectBoundingBox` values as user units (`y2="1"` is one pixel).

Usage: scripts/gen-splash.py [output] (default resources/splash.svg);
needs `inkscape` and the DejaVu fonts (Debian `inkscape fonts-dejavu-core`).
"""

import os
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

SVG_NS = "{http://www.w3.org/2000/svg}"

W, H, CY = 1280.0, 720.0, 360.0  # ES's viewBox and the logo's center line
ICON_SCALE = 0.42  # the icon's 1024 units; its pins span 112..912
FONT_SIZE = 100.0
GAP = 90.0  # between the icon's pins and the title

TITLE = (
    '<text x="0" y="0" font-family="DejaVu Sans" font-size="100" '
    'font-weight="bold"><tspan>MiSTer</tspan><tspan>Station</tspan></text>'
)


def title_paths():
    """The title's two paths ("MiSTer", "Station") at size 100, origin 0,
    and the bounding box Inkscape reports for the whole title."""
    with tempfile.TemporaryDirectory() as tmp:
        src = os.path.join(tmp, "title.svg")
        out = os.path.join(tmp, "paths.svg")
        with open(src, "w") as f:
            f.write(
                '<svg xmlns="http://www.w3.org/2000/svg" width="1280" '
                f'height="720">{TITLE}</svg>'
            )
        subprocess.run(
            [
                "inkscape",
                "--export-text-to-path",
                "--export-plain-svg",
                f"--export-filename={out}",
                src,
            ],
            check=True,
            capture_output=True,
        )
        query = subprocess.run(
            ["inkscape", "--query-all", out],
            check=True,
            capture_output=True,
            text=True,
        ).stdout.splitlines()
        root = ET.parse(out).getroot()
    paths = [p.get("d") for p in root.iter(f"{SVG_NS}path")]
    assert len(paths) == 2, paths
    # the root's line: id,x,y,width,height
    x, y, w, h = (float(v) for v in query[0].split(",")[1:])
    return paths, (x, y, w, h)


def fmt(v):
    s = f"{v:.1f}"
    if s.endswith(".0"):
        s = s[:-2]
    return "0" if s == "-0" else s


def place_path(d, ox, oy, k):
    """`d` (Inkscape's M/L/H/V/C/Q/Z, absolute or relative) scaled by `k`,
    moved by (`ox`, `oy`), in absolute rounded coordinates."""
    toks = re.findall(r"[A-Za-z]|-?(?:\d+\.?\d*|\.\d+)(?:e-?\d+)?", d)
    i = 0
    cmd = None
    cur = start = (0.0, 0.0)
    parts = []
    last = None

    def num():
        nonlocal i
        i += 1
        return float(toks[i - 1])

    def pt(x, y):
        return f"{fmt(ox + x * k)},{fmt(oy + y * k)}"

    def emit(letter, text):
        nonlocal last
        # a repeated command letter is implied
        parts.append(("" if last == letter and letter in "LCQ" else letter) + text)
        last = letter

    while i < len(toks):
        if toks[i].isalpha():
            cmd = toks[i]
            i += 1
            if cmd in "Zz":
                emit("Z", "")
                cur = start
                continue
        elif cmd in "Mm":
            # coordinates after a moveto are linetos
            cmd = "L" if cmd == "M" else "l"
        rel = cmd.islower()
        up = cmd.upper()
        if up in "ML":
            x, y = num(), num()
            if rel:
                x, y = cur[0] + x, cur[1] + y
            cur = (x, y)
            if up == "M":
                start = cur
            emit(up, pt(x, y))
        elif up == "H":
            x = num() + (cur[0] if rel else 0.0)
            cur = (x, cur[1])
            emit("H", fmt(ox + x * k))
        elif up == "V":
            y = num() + (cur[1] if rel else 0.0)
            cur = (cur[0], y)
            emit("V", fmt(oy + y * k))
        elif up in "CQ":
            n = 6 if up == "C" else 4
            v = [num() for _ in range(n)]
            if rel:
                v = [v[j] + cur[j % 2] for j in range(n)]
            cur = (v[-2], v[-1])
            emit(up, " ".join(pt(v[j], v[j + 1]) for j in range(0, n, 2)))
        else:
            raise SystemExit(f"unsupported path command {cmd}")

    s = ""
    for part in parts:
        if s and part[0] not in "MLHVCQZ":
            s += " "
        s += part
    return s


# The icon of assets/brand/misterstation.svg in its own 1024 units, the
# `crt` clip path (rect 276,300 472x356 rx 44) applied by hand.
ICON = """<g fill="#f5a524">
{pins}</g>
<rect x="192" y="192" width="640" height="640" rx="72" fill="url(#body)"/>
<rect x="216" y="216" width="592" height="592" rx="54" fill="none" stroke="#3d4863" stroke-width="6"/>
<circle cx="262" cy="262" r="16" fill="#f5a524"/>
<rect x="276" y="300" width="472" height="356" rx="44" fill="url(#screen)"/>
<g fill="#fff" opacity="0.06">
<path d="M284.5,318H739.5A44,44 0 0 1 743.19,324H280.81A44,44 0 0 1 284.5,318Z"/>
{scanlines}<path d="M276.41,618H747.59A44,44 0 0 1 746.33,624H277.67A44,44 0 0 1 276.41,618Z"/>
</g>
<g fill="#9cc6e8" opacity="0.55">
<path d="M276,410H322A18,18 0 0 1 340,428V528A18,18 0 0 1 322,546H276Z"/>
<path d="M748,410H702A18,18 0 0 0 684,428V528A18,18 0 0 0 702,546H748Z"/>
</g>
<rect x="410" y="372" width="204" height="212" rx="26" fill="url(#hero)"/>
<g fill="#fff">
<rect x="438" y="461" width="76" height="26" rx="6"/>
<rect x="463" y="436" width="26" height="76" rx="6"/>
<circle cx="566" cy="456" r="17"/>
<circle cx="545" cy="498" r="17"/>
</g>
<g fill="#f5a524">
<rect x="430" y="700" width="164" height="20" rx="10"/>
<circle cx="470" cy="760" r="14"/><circle cx="512" cy="760" r="14" fill="#fff"/><circle cx="554" cy="760" r="14"/>
</g>
"""


def icon():
    pins = ""
    for n in range(7):
        p = 254 + 80 * n
        pins += (
            f'<rect x="{p}" y="112" width="36" height="96" rx="10"/>'
            f'<rect x="{p}" y="816" width="36" height="96" rx="10"/>\n'
            f'<rect x="112" y="{p}" width="96" height="36" rx="10"/>'
            f'<rect x="816" y="{p}" width="96" height="36" rx="10"/>\n'
        )
    # the scanlines inside the screen's straight edges (the first and the
    # last one, which the corners cut, are paths)
    scanlines = ""
    for n in range(1, 10):
        scanlines += f'<rect x="276" y="{318 + 30 * n}" width="472" height="6"/>'
        if n % 3 == 0:
            scanlines += "\n"
    return ICON.format(pins=pins, scanlines=scanlines)


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "resources/splash.svg"
    (white, orange), (tx, _, tw, _) = title_paths()
    cap = 72.900391  # DejaVu Sans Bold's "M" height at size 100

    k = FONT_SIZE / 100.0
    icon_w = 800.0 * ICON_SCALE
    left = (W - (icon_w + GAP + tw * k)) / 2.0
    ix, iy = left - 112.0 * ICON_SCALE, CY - 512.0 * ICON_SCALE
    # the title's capitals centered on the icon
    ox = left + icon_w + GAP - tx * k
    oy = CY + cap * k / 2.0

    gradient = (
        '<linearGradient id="{}" x1="0%" y1="0%" x2="0%" y2="100%">'
        '<stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/>'
        "</linearGradient>\n"
    )
    svg = (
        '<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="720" '
        'viewBox="0 0 1280 720">\n'
        "<!-- Generated by scripts/gen-splash.py: assets/brand/misterstation.svg"
        " and the title in DejaVu Sans Bold, as paths -->\n<defs>\n"
        + gradient.format("body", "#2b3448", "#171c28")
        + gradient.format("screen", "#1d6fb0", "#0e2f57")
        + gradient.format("hero", "#ff7a45", "#e8452c")
        + "</defs>\n"
        f'<g transform="translate({fmt(ix)},{fmt(iy)}) scale({ICON_SCALE})">\n'
        + icon()
        + "</g>\n"
        f'<path fill="#fff" d="{place_path(white, ox, oy, k)}"/>\n'
        f'<path fill="#f5a524" d="{place_path(orange, ox, oy, k)}"/>\n'
        "</svg>\n"
    )
    with open(out, "w") as f:
        f.write(svg)
    print(f"{out}: {len(svg)} bytes")


if __name__ == "__main__":
    main()
