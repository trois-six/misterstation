#!/usr/bin/env python3
"""Layer census: stage 0 of the FPGA layered composition
(docs/research/mister-fpga-layered-composition.md, section 7 "Census").

Runs MiSTerStation (a `perf-stats,sdl` build, software renderer,
1920x1080 under Xvfb) on every theme of the theme sweep
(tools/theme-sweep) through a fixed sequence of screens, with the display
list census (`MISTERSTATION_PERF_CENSUS`: every presented frame's whole
display list) and the frame log (`MISTERSTATION_PERF_LOG`), then
classifies each draw command's change from a frame to the next and
models what each stage of the layered composition leaves to the CPU.

Usage:

  layer_census.py run [--jobs N] [--transitions slide,fade] [--pages MS] [--page-abi MINOR] [THEME...]
  layer_census.py analyze [THEME...]   # target/layer-census/results.json
  layer_census.py report               # summary.{json,md}: per theme, screen and stage
  layer_census.py pages [--page-abi MINOR] [THEME...]   # pages.{json,md}: the runs with stage A's pages

`run --pages MS` runs the build with stage A's camera pages
(`MISTERSTATION_PERF_PAGES=MS`: a page layer simulated on the PC, each
upload taking MS milliseconds, 85 for the menu core's `/dev/mem` copy of a
3840x1080 RGB565 page, 170 for an XRGB8888 one) into
target/layer-census/runs-pages; `pages` reports, per theme and screen,
the frames drawn over a page, the pages made and the CPU work the frames
left (the census's board model of what the renderer still drew), next to
the same screens of the runs without pages (results.json) when they were
analyzed. `--page-abi 5` (both commands) simulates the menu core of ABI
1.5 (`MISTERSTATION_PERF_PAGE_ABI`): XRGB8888 pages shown bilinear at
fractions of a pixel, read through the core's second port; its runs go
to runs-pages-1.5 and its report to pages-1.5.{json,md} (the page's
reads counted as 7,680 bytes a line, no RGB565 conversion).

Runs go to target/layer-census/runs/THEME/TRANSITION. The themes are the
sweep's (`theme_sweep.py fetch` first) plus RetroPie's carbon; the home
is the sweep's generated home with `StartupOnGameList` off (the program
starts on the system view, NES selected), `GamelistViewStyle` automatic
(the detailed view where the theme has one), the clock off, and
`TransitionStyle` plus `GameTransitionStyle` set to the run's transition
(slide: the carousel and view slides, the launch zoom; fade: ES's
carousel crossfade, the view fades, the launch fade).

The sequence, every phase bracketed by marks (marks.tsv):

  idle        3 s on the system view
  car_step    Right (Down for vertical carousels) pressed once, 1.5 s
  car_held    the same held 2.4 s (not 2.5: the carousel's 12th move
              falls at 2.5 s, see docs/es-reference.md "Timings"), 1.5 s
  enter       Return: the transition into the game list, 2.5 s
  list_step   Down pressed once, 1.5 s
  list_held   Down held 2.4 s, 1.5 s more
  menu_open   START: the main menu, 2 s
  menu_close  BackSpace, 2 s
  launch      Return: the game launch effect (the command is `true`), 6 s
  back        BackSpace: the transition back to the system view, 2.5 s

The analysis (the study's census section has the rules and their
reasons):

* commands are matched from a frame to the next by what they draw (the
  texture object, its version for images, the texture coordinates, the
  colors without alpha, the shape up to a scale), the nearest instance
  first;
* a matched command is unchanged, translated, scaled, faded (alpha),
  clipped differently or turned; an unmatched one is new content (text, an
  image, a video picture); translations shared by a group (three commands
  or a tenth of the screen) are a camera, and commands entering or leaving
  the screen with it belong to it; invisible commands (alpha 0, off the
  screen) go with any group;
* each stage's layers are filled from the bottom of the list (pages:
  contiguous z-ranges moving rigidly, a camera's members within 2 px;
  sprites: rigid groups that no CPU-drawn command under them overlaps),
  within the ports' 853 MB/s, and the rest is drawn by the CPU into the UI
  layer with the renderer's dirty rectangles;
* pixels become DE10-Nano milliseconds per draw path (`board_ms`).

Needs what the theme sweep needs (xvfb, xdotool, x11-apps, imagemagick)
and python3-numpy.
"""

import argparse
import concurrent.futures
import json
import math
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import numpy as np

os.environ.setdefault("SWEEP_RESOLUTION", "1920x1080")
ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "theme-sweep"))
import theme_sweep as ts  # noqa: E402

# RetroPie's default theme, which the board campaigns measure too: the pin
# of the reference ES's (scripts/build-es-reference.sh)
ts.THEMES.insert(0, ("carbon", "retropie", "RetroPie/es-theme-carbon",
                     "b09973e0b0c589cb11fe772c169a6ff5d588b390"))
OUT = ROOT / "target" / "layer-census"
W, H = ts.RESOLUTION
HOLD = 2.4

SEQUENCE = [
    ("idle", None, 3.0),
    ("car_step", ("key", "CAROUSEL"), 1.5),
    ("car_held", ("hold", "CAROUSEL"), 1.5),
    ("enter", ("key", "Return"), 2.5),
    ("list_step", ("key", "Down"), 1.5),
    ("list_held", ("hold", "Down"), 1.5),
    ("menu_open", ("key", "F5"), 2.0),
    ("menu_close", ("key", "BackSpace"), 2.0),
    ("launch", ("key", "Return"), 6.0),
    ("back", ("key", "BackSpace"), 2.5),
]


# Themes whose system view carousel is vertical (`<type>vertical</type>` or
# `vertical_wheel` in their system view): Down moves it
VERTICAL = {"cyber", "epicnoir", "ckau-book", "Alekfull-ARTFLIX"}


def now_us():
    return time.time_ns() // 1000


def ms_bin():
    return Path(os.environ.get("MISTERSTATION_BIN", ROOT / "target" / "release" / "misterstation"))


def pages_dir(abi):
    """The runs with pages of the core of ABI 1.`abi`."""
    return "runs-pages" if abi < 5 else f"runs-pages-1.{abi}"


def run_one(theme, transition, pages=None, abi=4):
    _, dialect, _, _ = ts.theme_entry(theme)
    out = OUT / (pages_dir(abi) if pages is not None else "runs") / theme / transition
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    (ts.OUT / "tmp").mkdir(parents=True, exist_ok=True)
    home = ts.make_home(theme, dialect, "basic")
    ts.set_settings(home / ".emulationstation" / "es_settings.cfg", {
        "StartupOnGameList": False, "GamelistViewStyle": "automatic", "DrawClock": False,
        "TransitionStyle": transition, "GameTransitionStyle": transition})
    runtime = tempfile.mkdtemp(prefix="census-xdg-", dir=ts.OUT / "tmp")
    env = {k: v for k, v in os.environ.items()
           if k not in ("WAYLAND_DISPLAY", "EGL_PLATFORM", "LD_PRELOAD")}
    env.update(SDL_VIDEODRIVER="x11", SDL_AUDIODRIVER="dummy", XDG_RUNTIME_DIR=runtime,
               XMODIFIERS="@im=none", HOME=str(home), LANG="C.UTF-8", LANGUAGE="",
               LC_ALL="C.UTF-8", MISTERSTATION_PERF_LOG=str(out / "frames.tsv"),
               MISTERSTATION_PERF_TIMERS="1", MISTERSTATION_PERF_CENSUS=str(out / "census.tsv"))
    if pages is not None:
        env["MISTERSTATION_PERF_PAGES"] = str(pages)
        env["MISTERSTATION_PERF_PAGE_ABI"] = str(abi)
    cmd = [str(ms_bin()), "--home", str(home), "--windowed", "--resolution", str(W), str(H),
           "--no-splash", "--video", "sdl", "--renderer", "software"]
    marks = []

    def mark(m):
        marks.append((now_us(), m))

    status = None
    with ts.X11Driver(env, runtime) as drv:
        with open(out / "stdout.txt", "w") as logf:
            proc = subprocess.Popen(cmd, env=env, stdout=logf, stderr=subprocess.STDOUT,
                                    cwd=str(ROOT))
            time.sleep(float(os.environ.get("CENSUS_STARTUP", "12")))
            for name, action, wait in SEQUENCE:
                if proc.poll() is not None:
                    break
                mark(f"phase:{name}")
                if action:
                    kind, key = action
                    if key == "CAROUSEL":
                        key = "Down" if theme in VERTICAL else "Right"
                    key = ts.key_for(dialect, "ms", key)
                    if kind == "key":
                        mark(f"key:{key}")
                        subprocess.run(["xdotool", "key", key], env=env, check=False)
                    else:
                        mark(f"keydown:{key}")
                        subprocess.run(["xdotool", "keydown", key], env=env, check=False)
                        time.sleep(HOLD)
                        subprocess.run(["xdotool", "keyup", key], env=env, check=False)
                        mark(f"keyup:{key}")
                time.sleep(wait)
                mark(f"end:{name}")
            drv.shot(out / "last.png")
            if proc.poll() is None:
                proc.send_signal(signal.SIGTERM)
                try:
                    proc.wait(timeout=30)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
                    status = "killed"
            status = proc.returncode if status is None else status
    (out / "marks.tsv").write_text("".join(f"{t}\t{m}\n" for t, m in marks))
    log = home / ".emulationstation" / "es_log.txt"
    if log.exists():
        shutil.copyfile(log, out / "es_log.txt")
    (out / "run.json").write_text(json.dumps({"theme": theme, "transition": transition,
                                              "status": status}))
    shutil.rmtree(home, ignore_errors=True)
    shutil.rmtree(runtime, ignore_errors=True)
    print(f"{theme} {transition}: status {status}", flush=True)


def cmd_run(args):
    names = args.themes or [t[0] for t in ts.THEMES]
    if not ms_bin().exists():
        raise SystemExit(f"missing {ms_bin()} (cargo build --release --features perf-stats,sdl)")
    for n in names:
        ts.fetch(n)
    ts.gen_home()
    jobs = [(n, tr, args.pages, args.page_abi) for n in names for tr in args.transitions.split(",")]
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for f in [pool.submit(run_one, *j) for j in jobs]:
            f.result()


# ---------------------------------------------------------------------------
# Loading


class Cmd:
    __slots__ = ("i", "prim", "tex", "ver", "tw", "th", "kind", "lin", "rep", "smooth", "src",
                 "dst", "clip", "bounds", "nv", "x0", "y0", "x1", "y1", "shape", "nshape",
                 "texh", "rgb", "amin", "amax", "angle", "u0", "v0", "u1", "v1", "key", "video",
                 "path", "scale", "opaque")

    def area(self):
        """Pixels of its bounds inside its clip (what the renderer covers);
        none for an invisible command."""
        return 0 if self.path == "none" else rect_area(self.vis())

    def vis(self):
        """Its bounds inside its clip and the screen."""
        return rect_inter(rect_inter(self.bounds, self.clip), (0, 0, W, H))


def rect_inter(a, b):
    x0, y0 = max(a[0], b[0]), max(a[1], b[1])
    x1, y1 = min(a[0] + a[2], b[0] + b[2]), min(a[1] + a[3], b[1] + b[3])
    return (x0, y0, max(0, x1 - x0), max(0, y1 - y0))


def rect_area(r):
    return r[2] * r[3]


def turned(angle):
    """Whether a quad's top edge is off the axes."""
    a = abs(angle) % 90
    return min(a, 90 - a) > 0.05


def draw_path(c):
    """The software renderer's pixel loop for the command, as the board's
    costs per pixel tell them apart: solid fills, glyphs, images at one
    texel a pixel (and tiled ones), filtered images (scaled, or
    Batocera's `linear` off the texel grid), turned quads."""
    if c.video:
        return "video"
    if c.amax == 0 and c.src == "SrcAlpha":
        # a fully transparent color blended over: draws nothing (Batocera
        # draws such full-screen rectangles)
        return "none"
    if rect_area(c.vis()) == 0:
        # off the screen or clipped away (a neighbouring view a camera
        # will bring in): nothing shows this frame
        return "none"
    if c.tex == 0:
        return "solid"
    if turned(c.angle):
        return "rotate"
    if c.kind == "A":
        return "glyph"
    w, h = max(c.x1 - c.x0, 1e-3), max(c.y1 - c.y0, 1e-3)
    sx = c.tw * abs(c.u1 - c.u0) / w
    sy = c.th * abs(c.v1 - c.v0) / h
    c.scale = max(sx, sy)
    if abs(sx - 1) < 0.02 and abs(sy - 1) < 0.02:
        return "image"
    return "linear"


def cost_path(c):
    """The path with the texture's opacity (opaque images at one texel a
    pixel are copied, not blended)."""
    if c.path == "image" and c.opaque and c.amin == 255:
        return "image_opaque"
    return c.path


def parse_census(path):
    frames = []
    cur = None
    with open(path, errors="replace") as f:
        for line in f:
            if line.startswith("#"):
                continue
            v = line.rstrip("\n").split("\t")
            if v[0] == "F":
                # (census v2: the page shown under the frame, the pixels of
                # a page made in it)
                cur = {"n": int(v[1]), "t": int(v[2]), "key": int(v[4]), "cmds": [],
                       "page": len(v) > 6 and v[6] != "-",
                       "made": int(v[7]) if len(v) > 7 else 0}
                frames.append(cur)
                continue
            if cur is None or len(v) < 30:
                continue
            c = Cmd()
            c.i = int(v[0])
            c.prim = v[1]
            c.tex = int(v[2])
            c.ver = int(v[3])
            c.tw, c.th = int(v[4]), int(v[5])
            c.kind = v[6]
            c.lin, c.rep, c.smooth = v[7] == "1", v[8] == "1", v[9] == "1"
            c.src, c.dst = v[10], v[11]
            c.clip = tuple(int(x) for x in v[12].split(","))
            c.bounds = tuple(int(x) for x in v[13].split(","))
            c.nv = int(v[14])
            c.x0, c.y0, c.x1, c.y1 = (float(x) for x in v[15:19])
            c.shape, c.nshape, c.texh, c.rgb = v[19:23]
            c.amin, c.amax = int(v[23]), int(v[24])
            c.angle = float(v[25])
            c.u0, c.v0, c.u1, c.v1 = (float(x) for x in v[26:30])
            c.video = c.i == cur["key"]
            c.opaque = len(v) > 30 and v[30] == "1"
            c.scale = 1.0
            c.path = draw_path(c)
            # what the command draws, whatever its place, size and alpha: the
            # texture object (and for images its version: a video's new
            # picture is new content), the texture coordinates, the colors
            # and the shape up to a scale (not for a turned quad: its shape
            # relative to its bounds changes with its angle)
            c.key = (c.prim, c.tex, c.ver if c.kind == "R" else 0, c.nv, c.texh, c.rgb,
                     "turned" if turned(c.angle) else c.nshape, c.src, c.dst)
            cur["cmds"].append(c)
    return frames


def parse_marks(path):
    out = []
    for line in open(path):
        t, m = line.rstrip("\n").split("\t", 1)
        out.append((int(t), m))
    return out


def parse_frames_log(path):
    cols, rows = None, []
    for line in open(path):
        if line.startswith("# columns"):
            cols = line.split()[2:]
            continue
        if line.startswith("#") or not line.strip():
            continue
        v = line.rstrip("\n").split("\t")
        rows.append({c: int(x or 0) for c, x in zip(cols, v)})
    return rows


# ---------------------------------------------------------------------------
# Classification
#
# Classes of a command's change from the previous presented frame:
#   static     the same pixels at the same place
#   camera     a translation shared by a group (several commands, or a tenth
#              of the screen), within a pixel (ES rounds each element's
#              translation on its own); commands entering or leaving the
#              screen while a camera moves belong to it
#   transform  only its position (alone), scale, alpha or clip changed
#   rotate     its angle changed (or it is turned and moved)
#   content    nothing in the previous frame draws it: new text, a new
#              image, a new picture of a video


def match(prev, cur):
    """For each command of `cur`, the index of the command of `prev` it is,
    or None: a command with the same key (what it draws); among several
    (a tile drawn by two systems' extras), the nearest one not taken."""
    pos = {}
    for j, c in enumerate(prev):
        pos.setdefault(c.key, []).append(j)
    taken = set()
    out = []
    for c in cur:
        lst = [j for j in pos.get(c.key, ()) if j not in taken]
        if not lst:
            out.append(None)
            continue
        j = min(lst, key=lambda j: abs(prev[j].x0 - c.x0) + abs(prev[j].y0 - c.y0))
        taken.add(j)
        out.append(j)
    return out


def change(p, c):
    dx, dy = c.x0 - p.x0, c.y0 - p.y0
    pw, ph = p.x1 - p.x0, p.y1 - p.y0
    cw, chh = c.x1 - c.x0, c.y1 - c.y0
    scaled = abs(cw - pw) > 0.01 or abs(chh - ph) > 0.01
    faded = (p.amin, p.amax) != (c.amin, c.amax)
    moved = abs(dx) > 0.01 or abs(dy) > 0.01
    rotated = abs(((c.angle - p.angle) + 180) % 360 - 180) > 0.01 or \
        (turned(c.angle) and (scaled or moved))
    clipped = p.clip != c.clip
    if rotated:
        kind = "rotate"
    elif scaled or faded:
        kind = "transform"
    elif moved:
        kind = "translate"
    elif clipped:
        kind = "clip"
    else:
        kind = "unchanged"
    return {"kind": kind, "dx": dx, "dy": dy, "faded": faded, "scaled": scaled,
            "sx": (cw / pw) if pw > 0.01 else 1.0, "sy": (chh / ph) if ph > 0.01 else 1.0,
            "aratio": (c.amax + 1) / (p.amax + 1)}


def near(a, b, tol=1.01):
    return abs(a[0] - b[0]) <= tol and abs(a[1] - b[1]) <= tol


def classify(prev, cur):
    """Classes of `cur`'s commands against `prev`: (changes, camera
    deltas, removed commands of `prev` (those not leaving with a camera),
    the match)."""
    m = match(prev, cur)
    ch = []
    for c, j in zip(cur, m):
        if j is None:
            ch.append({"kind": "content", "prev": None})
        else:
            x = change(prev[j], c)
            x["prev"] = j
            ch.append(x)
    # cameras: translations shared by several commands or a large area,
    # clustered within a pixel
    clusters = []  # [center, n, area]
    for c, x in sorted(zip(cur, ch), key=lambda t: -t[0].area()):
        if x["kind"] in ("translate", "clip", "transform") and not x.get("scaled"):
            d = (x["dx"], x["dy"])
            if abs(d[0]) <= 0.01 and abs(d[1]) <= 0.01:
                continue
            for cl in clusters:
                if near(cl[0], d):
                    cl[1] += 1
                    cl[2] += c.area()
                    break
            else:
                clusters.append([d, 1, c.area()])
    cams = [cl for cl in clusters if cl[1] >= 3 or cl[2] >= W * H // 10]
    main_cam = max(cams, key=lambda cl: cl[2])[0] if cams else None
    for c, x in zip(cur, ch):
        if c.path == "none":
            x["none"] = True
        k = x["kind"]
        cam = None
        if k in ("translate", "clip", "transform") and not x.get("scaled"):
            cam = next((cl[0] for cl in cams if near(cl[0], (x["dx"], x["dy"]))), None)
        if c.video:
            cls = "video"
        elif cam is not None:
            cls = "camera"
            x["cam"] = cam
        elif k == "unchanged":
            cls = "static"
        elif k in ("translate", "clip", "transform"):
            cls = "transform"
        elif k == "rotate":
            cls = "rotate"
        elif main_cam is not None and off_screen(c):
            # an image entering with the camera (the next system's extras,
            # the next view): part of the page the camera moves over
            cls = "camera"
            x["entering"] = True
            x["dx"], x["dy"] = main_cam
            x["cam"] = main_cam
        else:
            cls = "content"
        x["cls"] = cls
    kept = set(v for v in m if v is not None)
    removed = [prev[j] for j in range(len(prev))
               if j not in kept and not (main_cam is not None and off_screen(prev[j]))]
    return ch, [cl[0] for cl in cams], removed, m


def off_screen(c):
    """Whether the command's vertices reach out of the screen (a camera
    moves it in or out)."""
    return c.x0 < -0.5 or c.y0 < -0.5 or c.x1 > W + 0.5 or c.y1 > H + 0.5


# ---------------------------------------------------------------------------
# Dirty-rectangle model (the software renderer's: the union of the old and
# new bounds of what changed, every command redrawn inside it)

BLOCK = 8


class Mask:
    """A coverage mask of the screen in 8x8 blocks."""

    def __init__(self):
        self.m = np.zeros(((H + BLOCK - 1) // BLOCK, (W + BLOCK - 1) // BLOCK), dtype=bool)

    @staticmethod
    def span(r):
        x0, y0 = max(0, r[0]), max(0, r[1])
        x1, y1 = min(W, r[0] + r[2]), min(H, r[1] + r[3])
        if x1 <= x0 or y1 <= y0:
            return None
        return x0, y0, x1, y1

    def add(self, r):
        s = self.span(r)
        if s:
            x0, y0, x1, y1 = s
            self.m[y0 // BLOCK:(y1 + BLOCK - 1) // BLOCK,
                   x0 // BLOCK:(x1 + BLOCK - 1) // BLOCK] = True

    def area(self):
        return int(self.m.sum()) * BLOCK * BLOCK

    def area_in(self, r):
        s = self.span(r)
        if not s:
            return 0
        x0, y0, x1, y1 = s
        sub = self.m[y0 // BLOCK:(y1 + BLOCK - 1) // BLOCK, x0 // BLOCK:(x1 + BLOCK - 1) // BLOCK]
        return int(sub.mean() * (x1 - x0) * (y1 - y0)) if sub.size else 0

    def empty(self):
        return not self.m.any()


def cpu_pixels(cur, ch, cpu_set, prev, removed):
    """The software renderer's pixels for the commands `cpu_set` (indices
    of `cur` drawn by the CPU into its layer): the dirty area (the old and
    new bounds of every CPU command that changed, the old bounds of the
    removed ones) and, per draw path, each CPU command's pixels inside it.
    Returns (pixels per path, dirty pixels)."""
    mask = Mask()
    for i in cpu_set:
        x = ch[i]
        if x["cls"] != "static" and cur[i].path != "none":
            mask.add(cur[i].vis())
            if x.get("prev") is not None:
                mask.add(prev[x["prev"]].vis())
    for p in removed:
        mask.add(p.vis())
    if mask.empty():
        return {}, 0
    drawn = {}
    for i in cpu_set:
        if cur[i].path == "none":
            continue
        a = mask.area_in(cur[i].vis())
        if a:
            p = cost_path(cur[i])
            drawn[p] = drawn.get(p, 0) + a
    return drawn, mask.area()


# ---------------------------------------------------------------------------
# Stages
#
# today  everything drawn by the CPU (native 1080p, ES's dirty rectangles)
# A      ABI 1.2: one page in the background layer (RGB565, nearest, whole
#        pixel moves: a translation only), the UI layer (XRGB8888, full
#        width) on top, the video layer; a fade over a frozen frame is the
#        UI layer's opacity
# B      ABI 1.3: page 1 on the second port (XRGB8888, bilinear: moves,
#        scales, opacity), page 2 on the third (nearest) plane (moves,
#        opacity), the master fade, the UI layer's occupancy map (64x8
#        blocks: only those holding CPU-drawn pixels are fetched)
# C      B plus a sprite layer: up to 64 sprites, 8 a line, each moved,
#        scaled and faded on its own; a sprite holds one command that no
#        CPU-drawn command under it overlaps
# D      C plus affine sprites (turned commands)


def motion(x):
    """The rigid motion of a command, to group commands into a page:
    (kind, value, alpha ratio); None when it cannot be in a page."""
    cls = x["cls"]
    if x.get("none"):
        return "any"
    if cls in ("content", "rotate", "video"):
        return None
    a = round(x.get("aratio", 1.0), 2) if x.get("faded") else 1.0
    if x.get("scaled"):
        return ("s", (round(x["sx"], 3), round(x["sy"], 3)), a)
    if cls == "static":
        return ("t", (0.0, 0.0), a)
    return ("t", (x.get("dx", 0.0), x.get("dy", 0.0)), a)


def same_motion(m, n):
    if m[0] != n[0] or abs(m[2] - n[2]) > 0.02:
        return False
    if m[0] == "s":
        return abs(m[1][0] - n[1][0]) <= 0.005 and abs(m[1][1] - n[1][1]) <= 0.005
    # each element's translation is rounded on its own (ES), so the members
    # of one camera group move by the camera's delta plus or minus a pixel
    return near(m[1], n[1], 2.01)


def rigid_range(ch, start, allow_scale, allow_alpha, stop=None):
    """The longest run of commands from `start` moving together (one
    translation within a pixel, or one scale; one alpha ratio), static
    included. Returns (end, motion)."""
    mo = None
    i = start
    stop = len(ch) if stop is None else stop
    while i < stop:
        m = motion(ch[i])
        if m == "any":
            i += 1
            continue
        if m is None or (m[0] == "s" and not allow_scale) or (m[2] != 1.0 and not allow_alpha):
            break
        if mo is None:
            mo = m
        elif not same_motion(mo, m):
            break
        i += 1
    return i, mo


def find_fade(cur, ch):
    """ES's fade rectangle: the topmost full-screen black rectangle, with
    nothing but unchanged commands above it (ES draws the help prompts
    over its fades). Its index, or None."""
    for k in range(len(cur) - 1, -1, -1):
        if is_fade_rect(cur[k]):
            return k
        if ch[k]["cls"] != "static" and not ch[k].get("none"):
            return None
    return None


def is_fade_rect(c):
    """ES's fade: a full-screen untextured black rectangle."""
    return (c.tex == 0 and c.x0 <= 0.5 and c.y0 <= 0.5 and c.x1 >= W - 0.5 and c.y1 >= H - 0.5
            and c.rgb == FNV_BLACK.get(c.nv))


def fnv_black(nv):
    h = 0xcbf29ce484222325
    for _ in range(nv * 4):
        h = (h * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return f"{h:016x}"


FNV_BLACK = {n: fnv_black(n) for n in (4, 6)}
UI_LINE = 7680
PAGE565_LINE = 3840
VIDEO_LINE = 2880  # I420, 640x480 shown 1440x1080 (a game video): about 2,880 B a line


def ui_line_bytes(cur, cpu):
    """The UI layer's worst line with the occupancy map: 64x8 blocks
    holding a CPU-drawn pixel."""
    occ = Mask()
    for i in cpu:
        occ.add(cur[i].vis())
    m = occ.m
    cols = m.shape[1] // 8 * 8
    o64 = m[:, :cols].reshape(m.shape[0], -1, 8).any(axis=2)
    return int(o64.sum(axis=1).max()) * 64 * 4 if o64.size else 0


def union_span(cur, idx):
    spans = [s for s in (Mask.span(cur[i].vis()) for i in idx) if s]
    if not spans:
        return None
    return (min(s[0] for s in spans), min(s[1] for s in spans),
            max(s[2] for s in spans), max(s[3] for s in spans))


def runs_above(ch, start, stop, stage):
    """The rigid runs of commands from `start`: (first, end, motion), a
    turned command (D) or new content alone in its run."""
    out = []
    i = start
    while i < stop:
        end, mo = rigid_range(ch, i, True, True, stop)
        if end == i:
            out.append((i, i + 1, None))
            i += 1
        else:
            out.append((i, end, mo))
            i = end
    return out


def moving(mo):
    return mo is not None and (mo[0] == "s" or mo[2] != 1.0 or mo[1] != (0.0, 0.0))


def pick_sprites(cur, ch, start, stop, stage, budget):
    """The sprites, bottom to top: each a rigid run of commands moving,
    scaling or fading together (rendered once into the sprite's image; D:
    a turned command too), that no CPU-drawn command under it overlaps,
    64 at most, 8 a line, within `budget` bytes a line. Returns (indices
    of the commands in sprites, sprite rectangles with their bytes a
    pixel)."""
    used = np.zeros((H + BLOCK - 1) // BLOCK, dtype=np.int64)
    cpu_below = Mask()
    spans = {}
    sprites, rects = set(), []
    for a, b, mo in runs_above(ch, start, stop, stage):
        idx = [i for i in range(a, b)
               if not cur[i].video and not ch[i].get("fade") and cur[i].path != "none"]
        if not idx:
            continue
        turned_one = b - a == 1 and ch[a]["cls"] == "rotate"
        ok = (moving(mo) or (stage == "D" and turned_one)) and len(rects) < 64
        s = union_span(cur, idx) if ok else None
        if ok and s is None:
            sprites.update(idx)  # off screen: nothing to show either way
            continue
        if ok and any(cpu_below.area_in(cur[i].vis()) > 0 for i in idx):
            ok = False
        if ok:
            rows = range(s[1] // BLOCK, (s[3] + BLOCK - 1) // BLOCK)
            f = 6 if turned_one else 4
            nb = (s[2] - s[0]) * f
            if (any(spans.get(y, 0) >= 8 for y in rows)
                    or used[rows.start:rows.stop].max() + nb > budget):
                ok = False
            else:
                for y in rows:
                    spans[y] = spans.get(y, 0) + 1
                used[rows.start:rows.stop] += nb
                rects.append((s, f))
        if ok:
            sprites.update(idx)
        else:
            for i in idx:
                cpu_below.add(cur[i].vis())
    return sprites, rects


def sprite_lines(rects):
    lines = np.zeros((H + BLOCK - 1) // BLOCK, dtype=np.int64)
    for (x0, y0, x1, y1), f in rects:
        lines[y0 // BLOCK:(y1 + BLOCK - 1) // BLOCK] += (x1 - x0) * f
    return int(lines.max()) if rects else 0


def page_extent(cur, a, b):
    """The page's size: the union of its visible commands' vertex bounds
    (unclipped: what a camera can bring on screen), at least the screen."""
    vis = [cur[i] for i in range(a, b) if cur[i].path != "none"]
    if not vis:
        return (W, H)
    x0 = min(min(c.x0 for c in vis), 0)
    y0 = min(min(c.y0 for c in vis), 0)
    x1 = max(max(c.x1 for c in vis), W)
    y1 = max(max(c.y1 for c in vis), H)
    return (round(x1 - x0), round(y1 - y0))


def evaluate(cur, ch, prev, removed, stage, pages, fade_free, use_sprites, page_fade=None):
    """The frame with `pages` (z-ranges (first, end, motion)) composed by
    the core: `fade_free`, the top full-screen black rectangle is the
    master fade; `page_fade`, a full-screen black rectangle right above
    the pages is their opacity; `use_sprites`, C and D's sprites. The rest
    is drawn by the CPU into the UI layer."""
    n = len(cur)
    start = pages[-1][1] if pages else 0
    in_page = set(i for a, b, _ in pages for i in range(a, b))
    fade = set()
    if fade_free and n and is_fade_rect(cur[-1]):
        fade.add(n - 1)
        ch[n - 1]["fade"] = True
    if page_fade is not None:
        fade.add(page_fade)
        start = page_fade + 1
    video = any(c.video for c in cur)
    # the sprites' share of the two ports (C's sprite fetcher reads from
    # either): what the pages, the video and a quarter of a UI line leave
    budget = (2 * cap(stage) - (UI_LINE if pages else 0) - (UI_LINE if len(pages) > 1 else 0)
              - (VIDEO_LINE if video else 0) - UI_LINE // 4)
    stop = n - 1 if (n - 1) in fade else n
    sprites, rects = (pick_sprites(cur, ch, start, stop, stage, budget) if use_sprites
                      else (set(), []))
    cpu = [i for i in range(n)
           if i not in in_page and i not in sprites and i not in fade and not cur[i].video]
    drawn, dirty = cpu_pixels(cur, ch, cpu, prev, removed)
    if stage == "today":
        ports = {"port1": UI_LINE + (VIDEO_LINE if video else 0)}
    elif stage == "A":
        ports = {"port1": UI_LINE + (PAGE565_LINE if pages else 0) + (VIDEO_LINE if video else 0)}
    else:
        ports = {"port1": ui_line_bytes(cur, cpu) + (UI_LINE if len(pages) > 1 else 0)
                 + (VIDEO_LINE if video else 0),
                 "port2": UI_LINE if pages else 0}
        if rects:
            ports["sprites"] = sprite_lines(rects)
    return {"drawn": drawn, "cpu_drawn": sum(drawn.values()), "cpu_dirty": dirty,
            "line_bytes": ports, "pages": [(a, b) for a, b, _ in pages],
            "page_motion": [str(m) for _, _, m in pages],
            "page_area": [sum(cur[i].area() for i in range(a, b)) for a, b, _ in pages],
            "page_ext": [page_extent(cur, a, b) for a, b, _ in pages],
            "sprites": len(rects), "sprite_px": sum(cur[i].area() for i in sprites),
            "fade": bool(fade)}


def stage_model(cur, ch, prev, removed, stage):
    """What `stage` does with this frame: the layer set, the CPU's pixels
    and the bytes a line on each port."""
    n = len(cur)
    if stage == "today":
        return evaluate(cur, ch, prev, removed, stage, [], False, False)
    k = find_fade(cur, ch)
    top_fade = k is not None and k == n - 1
    if k is not None and cur[k].amin == 255:
        # black: the new view is drawn once while nothing shows (what is
        # above the fade is unchanged)
        r = evaluate(cur, ch, prev, removed, stage, [], top_fade, False)
        r.update({"drawn": {}, "cpu_drawn": 0, "cpu_dirty": 0, "fade": True})
        return r
    if stage == "A":
        # the UI layer's opacity over black: the frame under the fade must
        # be frozen (or hidden: the new view drawn while black)
        if top_fade and (cur[-1].amin == 255 or all(x["cls"] == "static" for x in ch[:-1])):
            r = evaluate(cur, ch, prev, removed, stage, [], True, False)
            r.update({"drawn": {}, "cpu_drawn": 0, "cpu_dirty": 0, "fade": True})
            return r
        end, mo = rigid_range(ch, 0, False, False)
        pages = [(0, end, mo)] if end > 0 else []
        return evaluate(cur, ch, prev, removed, stage, pages, False, False)
    # B and later: the master fade takes the top fade rectangle; pages from
    # the bottom (under the fade); a black rectangle fading right above
    # the pages is their opacity (over the black background)
    stop = k if k is not None else n
    end1, mo1 = rigid_range(ch, 0, True, True, stop)
    options = [([], None)]
    if end1 > 0:
        p1 = [(0, end1, mo1)]
        options.append((p1, None))
        if end1 < stop and is_fade_rect(cur[end1]):
            options.append((p1, end1))
        end2, mo2 = rigid_range(ch, end1, False, True, stop)
        if end2 > end1:
            p2 = p1 + [(end1, end2, mo2)]
            options.append((p2, None))
            if end2 < stop and is_fade_rect(cur[end2]):
                options.append((p2, end2))
    best = None
    for pages, pf in options:
        for spr in ((False, True) if stage in ("C", "D", "Cx") else (False,)):
            r = evaluate(cur, ch, prev, removed, stage, pages, True, spr, pf)
            over = overage(r["line_bytes"], cap(stage))
            rank = (over, r["cpu_drawn"] + r["cpu_dirty"])
            if best is None or rank < best[0]:
                best = (rank, r)
    return best[1]




# ---------------------------------------------------------------------------
# Analysis


PHASES = [s[0] for s in SEQUENCE]
# Cx: C without the bandwidth cap (what C would give with more bandwidth
# than one 853 MB/s port for the sprites)
STAGES = ("today", "A", "B", "C", "D", "Cx")


def overage(ports, limit=None):
    """Bytes a line over the ports' caps: port 1 (the UI, page 2, the
    video), port 2 (page 1), and the sprites in what both leave."""
    limit = LINE_CAP if limit is None else limit
    p1, p2, sp = ports.get("port1", 0), ports.get("port2", 0), ports.get("sprites", 0)
    return max(0, p1 - limit) + max(0, p2 - limit) + max(0, p1 + p2 + sp - 2 * limit)


def cap(stage):
    return 10 ** 9 if stage == "Cx" else LINE_CAP


def phase_windows(marks):
    out = {}
    for name in PHASES:
        try:
            ta = next(t for t, m in marks if m == f"phase:{name}")
            tb = next(t for t, m in marks if m == f"end:{name}" and t > ta)
        except StopIteration:
            continue
        out[name] = (ta, tb)
    return out


def analyze_run(d):
    frames = parse_census(d / "census.tsv")
    marks = parse_marks(d / "marks.tsv")
    log = parse_frames_log(d / "frames.tsv") if (d / "frames.tsv").exists() else []
    wins = phase_windows(marks)
    # every pair of presented frames, classified
    pairs = [None]
    for k in range(1, len(frames)):
        pairs.append(classify(frames[k - 1]["cmds"], frames[k]["cmds"]))
    # look-ahead: new content that the next frame's camera moves was drawn
    # into the page (a view entering the screen)
    for k in range(1, len(frames) - 1):
        ch, cams, _, _ = pairs[k]
        nch, ncams, _, nm = pairs[k + 1]
        if not ncams:
            continue
        nxt = {j: x for j, x in zip(nm, nch) if j is not None}
        cam = cams[0] if cams else ncams[0]
        for i, x in enumerate(ch):
            if x["cls"] == "content" and nxt.get(i, {}).get("cls") == "camera":
                x["cls"] = "camera"
                x["entering"] = True
                x["dx"], x["dy"] = cam
                x["cam"] = cam
    res = {}
    for name, (ta, tb) in wins.items():
        per = []
        for k in range(1, len(frames)):
            if not ta <= frames[k]["t"] < tb:
                continue
            prev, cur = frames[k - 1]["cmds"], frames[k]["cmds"]
            ch, cams, removed, _ = pairs[k]
            areas, counts, paths = {}, {}, {}
            for c, x in zip(cur, ch):
                areas[x["cls"]] = areas.get(x["cls"], 0) + c.area()
                counts[x["cls"]] = counts.get(x["cls"], 0) + 1
                paths[c.path] = paths.get(c.path, 0) + c.area()
            st = {s: stage_model(cur, ch, prev, removed, s) for s in STAGES}
            per.append({"t": frames[k]["t"], "page": frames[k]["page"],
                        "page_prev": frames[k - 1]["page"], "made": frames[k]["made"],
                        "cmds": len(cur), "counts": counts, "areas": areas,
                        "paths": paths, "cams": [list(c) for c in cams],
                        "removed": len(removed), "stages": st})
        res[name] = {"frames": per, "log": [
            {"t": r["t_us"], "drawn": r["drawn_px"], "presented": r["presented_px"],
             "cleared": r["cleared_px"], "frame_us": r["frame_us"], "vsync_us": r["vsync_us"],
             "blit_us": r["blit_us"], "cmds": r["cmds"]}
            for r in log if ta <= r["t_us"] < tb and r["presented_px"] > 0]}
    return res


def cmd_analyze(args):
    names = args.themes or [t[0] for t in ts.THEMES]
    out = {}
    if (OUT / "results.json").exists() and args.themes:
        out = json.loads((OUT / "results.json").read_text())
    for n in names:
        for tr in ("slide", "fade"):
            d = OUT / "runs" / n / tr
            if not (d / "census.tsv").exists():
                continue
            print(f"analyzing {n} {tr}", flush=True)
            out.setdefault(n, {})[tr] = analyze_run(d)
    (OUT / "results.json").write_text(json.dumps(out))
    print(f"wrote {OUT / 'results.json'}")


# ---------------------------------------------------------------------------
# Report: pixels to DE10-Nano milliseconds
#
# Board costs per pixel of each pixel loop, one thread, from the backend
# notes' board measurements (docs/porting/backend-native.md): solid fills
# `over_const` 5.6 ns, glyph runs 10 ns, images at one texel a pixel 10.2
# ns (translucent chunks of `bench_over`), 5.2 when the texels and the
# color are opaque, `GL_LINEAR` images 25 to 30 ns with the NEON loop
# (P1080-2's target; 54 to 87 interleaved), turned quads 75 to 125 ns
# (Hypermax's `triangle`: 100), clearing 2 ns; two threads draw a frame
# (THREADS: their gain, memory bound); the copy of the presented pixels
# 7.0 ms a million (the 1080p campaign's median, 6.3 to 9.4 on every
# theme); the per-frame constant 3.5 ms (1 M instructions). The scale
# THREADS is fitted on the two native 1080p carousel frames measured on
# the board (2026-11-20: carbon 51.5 ms, art-book-next 140 ms), see the
# study's census section. Those runs read the 1080p UI layer at 498 MB/s
# (step 0: renderer 14 % slower); another FPGA read rate scales the
# pixel work by (1 + 3.7 % per 100 MB/s) / 1.14.

NS_PER_PX = {"solid": 5.6, "glyph": 10.0, "image": 10.2, "image_opaque": 5.2, "linear": 30.0,
             "rotate": 100.0, "video": 0.0, "none": 0.0}
CLEAR_NS = 2.0
THREADS = float(os.environ.get("CENSUS_THREADS", "1.6"))
FRAME_MS = 3.5
COPY_MS_PER_MPX = 7.0
LINE_CAP = 12630  # 853 MB/s at 14.81 us a line
REFRESH_MS = 1000 / 60


def mbps(line_bytes):
    return line_bytes * 1080 * 60 / 1e6


def board_ms(drawn, dirty, read_mbps, copy=True):
    slow = (1 + 0.037 * read_mbps / 100) / 1.14
    px = sum(NS_PER_PX[p] * v for p, v in drawn.items()) + CLEAR_NS * dirty
    return FRAME_MS + (px / 1e6 / THREADS) * slow + (COPY_MS_PER_MPX * dirty / 1e6 if copy else 0)


def fps_of(ms):
    """Paced frame rate: a frame every ceil(ms / refresh) refreshes."""
    return round(60 / max(1, math.ceil(ms / REFRESH_MS - 1e-9)), 1)


def pct(v, p):
    v = sorted(v)
    return v[min(len(v) - 1, int(p * len(v)))] if v else 0


def changed(f):
    a = f["areas"]
    return (a.get("camera", 0) + a.get("transform", 0) + a.get("rotate", 0)
            + a.get("content", 0))


def motion_frames(ph, name):
    """The frames of the phase's main motion: those whose changed area
    (moved, transformed, turned or new) is a tenth of the screen or more
    for the slides, fades and zooms (an animation's tail, a help icon
    fading after a slide, is left out), 1 % for list steps and menus; a
    still screen's phase keeps all its frames."""
    if name == "idle":
        return ph["frames"]
    frames = ph["frames"]
    if name == "launch" and len(frames) > 1:
        # the launch effect up to the game (the longest pause between two
        # frames: the command runs); the way back (textures loaded again
        # fading in) is the PC's: on the MiSTer a core replaces the menu
        # core
        gaps = [frames[i + 1]["t"] - frames[i]["t"] for i in range(len(frames) - 1)]
        frames = frames[:gaps.index(max(gaps)) + 1]
    share = 0.01 if name.startswith(("list", "menu")) else 0.1
    return [f for f in frames if changed(f) >= W * H * share]



def summarize(ph, name):
    fr = motion_frames(ph, name)
    res = {"n": len(fr), "presented": len(ph["frames"])}
    if not fr:
        return res
    for cls in ("static", "camera", "transform", "rotate", "content", "video"):
        res[f"n_{cls}"] = pct([f["counts"].get(cls, 0) for f in fr], 0.5)
        res[f"mpx_{cls}"] = round(pct([f["areas"].get(cls, 0) for f in fr], 0.5) / 1e6, 2)
    for p in NS_PER_PX:
        res[f"path_{p}"] = round(pct([f["paths"].get(p, 0) for f in fr], 0.5) / 1e6, 2)
    res["cmds"] = pct([f["cmds"] for f in fr], 0.5)
    logs = ph["log"]
    if logs:
        res["pc_drawn_p50"] = pct([r["drawn"] for r in logs], 0.5)
        res["pc_presented_p50"] = pct([r["presented"] for r in logs], 0.5)
    for s in STAGES:
        rs = [f["stages"][s] for f in fr]
        ports = {}
        for r in rs:
            for k, v in r["line_bytes"].items():
                ports[k] = max(ports.get(k, 0), v)
        ms = [board_ms(r["drawn"], r["cpu_dirty"], mbps(sum(r["line_bytes"].values())))
              for r in rs]
        by_path = {}
        for r in rs:
            for p, v in r["drawn"].items():
                by_path.setdefault(p, []).append(v)
        res[s] = {
            "drawn_p50": pct([r["cpu_drawn"] for r in rs], 0.5),
            "drawn_p90": pct([r["cpu_drawn"] for r in rs], 0.9),
            "dirty_p50": pct([r["cpu_dirty"] for r in rs], 0.5),
            "by_path_p50": {p: pct(v + [0] * (len(rs) - len(v)), 0.5) for p, v in by_path.items()},
            "ms_p50": round(pct(ms, 0.5), 1), "ms_p90": round(pct(ms, 0.9), 1),
            "ms_max": round(max(ms), 1), "ms_first": round(ms[0], 1),
            "fps": fps_of(pct(ms, 0.5)), "fps_p90": fps_of(pct(ms, 0.9)),
            "ports": ports, "over_cap": overage(ports) > 0,
            "over_frames": sum(1 for r in rs if overage(r["line_bytes"]) > 0),
            "pages_max": max(len(r["pages"]) for r in rs),
            "sprites_max": max(r["sprites"] for r in rs),
            "fade_frames": sum(1 for r in rs if r["fade"]),
            "page_mpx_p50": round(pct([sum(r["page_area"]) for r in rs], 0.5) / 1e6, 2),
            "page1_ext_max": max((r["page_ext"][0] for r in rs if r.get("page_ext")),
                                 key=lambda e: e[0] * e[1], default=None),
            "page2_ext_max": max((r["page_ext"][1] for r in rs if len(r.get("page_ext", [])) > 1),
                                 key=lambda e: e[0] * e[1], default=None),
        }
    return res


def cmd_report(args):
    data = json.loads((OUT / "results.json").read_text())
    summary = {}
    for theme, trs in data.items():
        for tr, phases in trs.items():
            for name, ph in phases.items():
                summary.setdefault(theme, {}).setdefault(tr, {})[name] = summarize(ph, name)
    (OUT / "summary.json").write_text(json.dumps(summary, indent=1))
    lines = []
    for theme, trs in summary.items():
        for tr, phases in trs.items():
            for name, s in phases.items():
                if not s.get("n"):
                    lines.append(f"| {theme} | {tr} | {name} | 0 | | | | | | | |")
                    continue
                cells = [theme, tr, name, str(s["n"]),
                         f"{s['n_camera']}/{s['n_transform']}/{s['n_rotate']}/{s['n_content']}",
                         f"{s['mpx_camera']}/{s['mpx_transform']}/{s['mpx_rotate']}/"
                         f"{s['mpx_content']}"]
                for st in STAGES:
                    x = s[st]
                    cells.append(f"{x['drawn_p50'] / 1e6:.2f} {x['ms_p50']} ({x['fps']:g})"
                                 + (" !bw" if x["over_cap"] else ""))
                lines.append("| " + " | ".join(cells) + " |")
    hdr = ("| Theme | Tr. | Screen | Frames | Cmds cam/tr/rot/new | Mpx cam/tr/rot/new | "
           "Today Mpx ms (fps) | A | B | C | D | C uncapped |\n|" + "---|" * 12)
    (OUT / "summary.md").write_text(hdr + "\n" + "\n".join(lines) + "\n")
    print(f"wrote {OUT / 'summary.md'}")


# A page made in a frame: its pixels drawn by the frame's loops (an image a
# pixel, two threads) and turned into RGB565 (2 ns a pixel, one thread);
# ABI 1.5's XRGB8888 page is the frame's own pixels (no conversion).
PAGE_NS_PER_PX = NS_PER_PX["image"] / THREADS + 2.0
PAGE8888_NS_PER_PX = NS_PER_PX["image"] / THREADS
UI565_LINE = UI_LINE + PAGE565_LINE
# ABI 1.5: the XRGB8888 page on the second port (the DDR3's reads, which
# slow the CPU down, are both ports' together)
UI8888_LINE = UI_LINE + 2 * PAGE565_LINE


def pages_ms(f, abi=4):
    """The board milliseconds of a frame of a run with pages: what the
    renderer drew (the census's model of its list, which lacks the
    commands a page showed), the whole screen when the page came or went
    (the alpha changes everywhere), and a page made in it."""
    r = f["stages"]["today"]
    drawn, dirty = r["drawn"], r["cpu_dirty"]
    if f["page"] != f["page_prev"]:
        drawn = dict(f["paths"])
        dirty = W * H
    page_line, make_ns = (UI565_LINE, PAGE_NS_PER_PX) if abi < 5 else (UI8888_LINE, PAGE8888_NS_PER_PX)
    read = mbps(page_line if f["page"] else UI_LINE)
    return board_ms(drawn, dirty, read) + f["made"] * make_ns / 1e6


def summarize_pages(ph, name, abi=4):
    moving = {id(f) for f in motion_frames(ph, name)}
    fr = [f for f in ph["frames"] if id(f) in moving or f["page"] or f["made"]]
    if not fr:
        return {"n": 0}
    ms = [pages_ms(f, abi) for f in fr]
    # the frames over a page, the switch to it left out
    over = [pages_ms(f, abi) for f in fr if f["page"] and f["page_prev"]]
    drawn = [f["stages"]["today"]["cpu_drawn"] for f in fr if f["page"] and f["page_prev"]]
    return {"n": len(fr), "paged": sum(1 for f in fr if f["page"]),
            "made": sum(1 for f in fr if f["made"]),
            "ms_p50": round(pct(ms, 0.5), 1), "ms_p90": round(pct(ms, 0.9), 1),
            "fps_p90": fps_of(pct(ms, 0.9)),
            "over_ms_p50": round(pct(over, 0.5), 1) if over else None,
            "over_ms_p90": round(pct(over, 0.9), 1) if over else None,
            "over_fps_p90": fps_of(pct(over, 0.9)) if over else None,
            "over_drawn_p50": pct(drawn, 0.5) if drawn else None}


def cmd_pages(args):
    names = args.themes or [t[0] for t in ts.THEMES]
    before = json.loads((OUT / "summary.json").read_text()) if (OUT / "summary.json").exists() else {}
    out, lines = {}, []
    for n in names:
        for tr in ("slide", "fade"):
            d = OUT / pages_dir(args.page_abi) / n / tr
            if not (d / "census.tsv").exists():
                continue
            print(f"analyzing {n} {tr} (pages)", flush=True)
            for name, ph in analyze_run(d).items():
                s = summarize_pages(ph, name, args.page_abi)
                out.setdefault(n, {}).setdefault(tr, {})[name] = s
                b = before.get(n, {}).get(tr, {}).get(name, {})
                today = b.get("today", {})
                a = b.get("A", {})
                was = f"{today['ms_p90']} ({today['fps_p90']:g})" if today else "-"
                model = f"{a['ms_p90']} ({a['fps_p90']:g})" if a else "-"
                if not s["n"]:
                    lines.append(f"| {n} | {tr} | {name} | 0 | | | | {was} | {model} |")
                    continue
                ov = (f"{s['over_drawn_p50'] / 1e6:.2f} Mpx, {s['over_ms_p50']} / {s['over_ms_p90']} "
                      f"({s['over_fps_p90']:g})" if s["over_ms_p50"] is not None else "-")
                lines.append(f"| {n} | {tr} | {name} | {s['n']} | {s['paged']} | {s['made']} | "
                             f"{ov} | {s['ms_p50']} / {s['ms_p90']} ({s['fps_p90']:g}) | "
                             f"{was} | {model} |")
    report = "pages" if args.page_abi < 5 else f"pages-1.{args.page_abi}"
    (OUT / f"{report}.json").write_text(json.dumps(out, indent=1))
    hdr = ("| Theme | Tr. | Screen | Frames | Over a page | Pages made | "
           "Frames over a page: CPU Mpx p50, ms p50 / p90 (fps) | All frames: ms p50 / p90 (fps) | "
           "Without pages: ms p90 (fps) | Census A model: ms p90 (fps) |\n|" + "---|" * 10)
    (OUT / f"{report}.md").write_text(hdr + "\n" + "\n".join(lines) + "\n")
    print(f"wrote {OUT / (report + '.md')}")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("report")
    r = sub.add_parser("run")
    r.add_argument("--jobs", type=int, default=2)
    r.add_argument("--transitions", default="slide,fade")
    r.add_argument("--pages", type=int, default=None,
                   help="stage A's pages, simulated: an upload's milliseconds")
    r.add_argument("--page-abi", type=int, default=4,
                   help="the menu core's minor ABI version the pages simulate (5: XRGB8888, bilinear)")
    r.add_argument("themes", nargs="*")
    pg = sub.add_parser("pages")
    pg.add_argument("--page-abi", type=int, default=4,
                    help="report the runs of `run --page-abi` (5: runs-pages-1.5)")
    pg.add_argument("themes", nargs="*")
    a = sub.add_parser("analyze")
    a.add_argument("themes", nargs="*")
    args = ap.parse_args()
    {"run": cmd_run, "analyze": cmd_analyze, "report": cmd_report,
     "pages": cmd_pages}[args.cmd](args)


if __name__ == "__main__":
    main()
