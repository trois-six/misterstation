#!/usr/bin/env python3
"""Theme sweep: renders popular RetroPie and Batocera themes with
MiSTerStation and with the reference programs, and compares the screens.

RetroPie themes are compared against the reference ES (target/es-reference,
scripts/build-es-reference.sh); Batocera themes against a local build of
Batocera's EmulationStation ($BATOCERA_ES_BIN, the `emulationstation` binary
in its source tree, which holds its `resources`) when one is given, else
MiSTerStation's screens are only collected for review.

Usage (see docs/es-reference.md, "Theme sweep"):

  theme_sweep.py list                       # the pinned themes
  theme_sweep.py fetch [THEME...]           # into target/theme-sweep/themes
  theme_sweep.py run [--apps ms,es,bato] [--jobs N] [THEME...]
  theme_sweep.py report                     # target/theme-sweep/summary.{md,json}
  theme_sweep.py clean                      # deletes target/theme-sweep

  SWEEP_MISTER=HOST theme_sweep.py mister-push | run | mister-report | mister-clean
                                            # the MiSTer pass (below)
  SWEEP_MISTER=HOST theme_sweep.py mister-core-load | mister-core-unload | mister-compare
                                            # its core pass (MiSTerStation's
                                            # menu core, below)

Each theme is fetched at its pinned commit (a shallow, blob-less fetch,
then the blobs of the files kept, in one request), and only the files a
sweep can use are checked out: XML, fonts, shaders, and the images of the
sweep's systems (nes, snes, megadrive, arcade, psx) and of no other
system; videos and sounds are skipped. Nothing is committed.

Each run starts the program headless under its own Xvfb (1280x720, Mesa's
llvmpipe; MiSTerStation with its default renderer, the GL one when built
with `gl`, or `--video sdl --renderer $SWEEP_MS_RENDERER` when set) on a
generated home (5 systems, 12 games each, with image, thumbnail and
marquee; the fixture's settings, input and auto collections), with
`ThemeSet`, `GamelistViewStyle`, `StartupSystem=nes` and
`StartupOnGameList`, plus ES's system order and start-up game list views
(`SortSystems` empty, `PreloadUI`) for RetroPie themes, and sends the
same actions to every program (the fixture's es_input.cfg maps Return =
a, BackSpace = b, F5 = start, space = select; START is F1 for Batocera
themes, and Batocera's ES gets Return and BackSpace swapped, see
BATOCERA_KEYS):

  basic run:   NES game list, space -> OPTIONS, BackSpace, F5 -> main
               menu, BackSpace, BackSpace -> system view (on NES)
  other runs:  the game list in that style (detailed, video, grid: only
               the styles the theme declares)

SWEEP_GPU=N runs every program on EGL device N instead (SDL's offscreen
driver, no display server, tools/es-reference/gpu-offscreen.c preloaded;
MiSTerStation with `--video sdl --renderer $SWEEP_MS_RENDERER`, software
by default, so its binary needs the `sdl` feature), into runs-gpuN and
summary-gpuN. SWEEP_GL_DUMP=1 leaves the GL programs' last frame's draw
calls in each run's gl/ (tools/es-reference/gl-draw-dump.c).
SWEEP_MISTER=HOST runs MiSTerStation on a MiSTer (DE10-Nano, `ssh HOST`)
instead, in MiSTer mode with its software renderer on /dev/fb0, and
captures the framebuffer (the "MiSTer pass" section below), into
runs-mister and summary-mister. SWEEP_RESOLUTION=WxH sets the screen size
(1280x720).
SWEEP_VIDEOS=1 gives every game a generated 640x480 H.264 video
(home-videos) and makes `fetch` add the theme videos the themes' XML
names for the sweep's systems; SWEEP_CPU=SECONDS measures the program's
CPU after each game list and system view capture, SWEEP_WEBCAM=DEVICE
takes a webcam picture of the TV then (MiSTer pass).
SWEEP_STARTUP sets the seconds waited before the first action (8);
SWEEP_SETTINGS="Key=value,..." adds settings to every run (true / false
are booleans), SWEEP_RUNS names the runs folder (runs, runs-gpuN,
runs-mister).

Per run it keeps the screenshots, the program's es_log.txt, its output,
its exit status and (MiSTerStation built with `perf-stats`) the frame log.
`report` compares each MiSTerStation screen with the reference's (the
pixels differing by more than 5 levels, a diff image and a side-by-side
image), lists the log lines of one program only, abnormal exits and
panics, and MiSTerStation's frames above 50 ms of CPU after its first
second.

Needs: xvfb (Xvfb), xdotool, x11-apps (xwd), imagemagick (convert,
compare), git, for SWEEP_GPU a C compiler and libsdl2-dev, and for
SWEEP_MISTER ssh and e2fsprogs (mke2fs, 1.43 or later for `-d`), for
SWEEP_VIDEOS ffmpeg with libx264, for SWEEP_WEBCAM ffmpeg with V4L2, for
mister-compare python3-numpy.
"""

import argparse
import concurrent.futures
import json
import os
import re
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "target" / "theme-sweep"
FIXTURE_HOME = ROOT / "tools" / "es-reference" / "fixtures" / "home"
ES_REF = Path(os.environ.get("ES_REFERENCE_DIR", ROOT / "target" / "es-reference"))
# SWEEP_RESOLUTION=WxH: another screen size (the MiSTer pass's timings)
RESOLUTION = tuple(int(v) for v in os.environ.get("SWEEP_RESOLUTION", "1280x720").split("x"))

# (name, dialect, repository, commit). "retropie": an ES theme, compared
# with the reference ES; "batocera": a Batocera theme, compared with
# Batocera's ES. Picked from RetroPie-Setup's esthemes.sh list and
# Batocera's theme installer index (updates.batocera.org/themes.json):
# popular ones, with basic, detailed, video and grid views between them.
THEMES = [
    ("carbon-2021", "retropie", "RetroPie/es-theme-carbon-2021",
     "15eb13ea28267148c8f8f5f5b15a80b23be29e5a"),
    ("simple", "retropie", "RetroPie/es-theme-simple",
     "5a6c1daf965b9d410398243c232a34911dad8826"),
    ("nbba", "retropie", "RetroPie/es-theme-nbba",
     "77f9519344f67a905d90f71f504ee69173a9b327"),
    ("clean-look", "retropie", "RetroPie/es-theme-clean-look",
     "0b90a7f4542eb6d47e599cfe77eea4a233ff353d"),
    ("pixel-metadata", "retropie", "ehettervik/es-theme-pixel-metadata",
     "dd9d6eb3257acbd2a9dcfbebb7f6eb6617fc2428"),
    ("tft", "retropie", "anthonycaccese/es-theme-tft",
     "ef464f4b90a04181f557884a7eca848e373d5d74"),
    ("cyber", "retropie", "RetroHursty69/es-theme-cyber",
     "edbb3a7d7b3e9e1192729e65bcb38635bcadf6bf"),
    ("ComicBook", "retropie", "TMNTturtleguy/es-theme-ComicBook",
     "9a68f104b609f5bd7c7a782090817ebe48e9a197"),
    ("art-book", "retropie", "anthonycaccese/es-theme-art-book",
     "a4b4321eecd3a14853d53a3f51702a80dc21743c"),
    ("retrorama", "retropie", "lipebello/es-theme-retrorama",
     "4d893204c9931bec905dc0cbec7d819a9118c20a"),
    ("eudora", "retropie", "AmadhiX/es-theme-eudora",
     "a90140a58af19d1117c0a977ecea2fd55c3419c3"),
    ("switch", "retropie", "lilbud/es-theme-switch",
     "7564b29a50a717eb42029db390e181dddd61df02"),
    ("epicnoir", "retropie", "c64-dev/es-theme-epicnoir",
     "105d2bb6b7986a55cb7e9dd073c6e18a3a61595b"),
    # Batocera's default (the profiling harness's pin)
    ("carbon-batocera", "batocera", "fabricecaruso/es-theme-carbon",
     "b921e1734d88d6bc7b9e8cb97dd8f8b91ba2058a"),
    ("ckau-book", "batocera", "CkauNui/ckau-book",
     "0acba45a03e33c3c088289992c5e75a15f49cd62"),
    ("Alekfull-NX", "batocera", "fagnerpc/Alekfull-NX",
     "9b4e7bea2494f0bed7075d13bf6bf1514b9d2d5f"),
    ("Alekfull-ARTFLIX", "batocera", "fagnerpc/Alekfull-ARTFLIX",
     "59d7edc6e9998584c4b28601c864fe1b3bf092ac"),
    ("art-book-next", "batocera", "anthonycaccese/art-book-next-es",
     "9a50ef366e750aabfab29e6915a2867607212971"),
    ("Hypermax-Plus-PixN", "batocera", "PixelNostalgia/Hypermax-Plus-PixN",
     "8856b6522acc1fdb5134a3f7d5a4f79839b90b1b"),
    ("minimal", "batocera", "crcerror/es-theme-minimal",
     "7a9e5c50392015c50e233b66a1bda7a7916fcd52"),
    ("iconic", "batocera", "Delgan/iconic-es",
     "120ed5c4910ff8e77cc634ded8505db97dbb3661"),
    ("knulli", "batocera", "symbuzzer/es-theme-knulli",
     "aad750f1b3dd4f3dce0472e849528765cdb7b9e8"),
    ("canvas", "batocera", "Siddy212/canvas-es",
     "bf010295778b2756310edfc3a61fe5e20d31e5b9"),
]

# The sweep's systems: (name, full name, extension of the fake ROMs)
SYSTEMS = [
    ("nes", "Nintendo Entertainment System", ".nes"),
    ("snes", "Super Nintendo", ".sfc"),
    ("megadrive", "Sega Mega Drive", ".md"),
    ("arcade", "Arcade", ".zip"),
    ("psx", "PlayStation", ".cue"),
]
GAMES_PER_SYSTEM = 12

# System names whose theme art is not checked out (path components or
# their "-"/"_"/"." separated words). Ambiguous words (switch, music,
# ports, flash...) are not listed.
OTHER_SYSTEMS = set("""
3do 3ds adam advision amiga amiga1200 amiga500 amiga600 amigacd32 amigacdtv amstradcpc
apfm1000 apple2 apple2gs arcadia archimedes arduboy astrocde atari800 atari2600 atari5200
atari7800 atarijaguar atarijaguarcd atarilynx atarist atomiswave bbc c128 c16 c20 c64
camplynx cannonball cavestory cdi cdtv channelf coco colecovision coleco cplus4 cps1 cps2
cps3 daphne dreamcast dragon32 easyrpg electron fba fbneo fds fm7 fmtowns gamate gameandwatch
gamecom gamecube gamegear gb gba gbc gc genesis gp32 gx4000 intellivision jaguar laserdisc
lcdgames lowresnx lutro lynx macintosh mame mame-libretro mastersystem megacd megaduck model2
model3 moto msx msx1 msx2 msx2plus msxturbor n64 n64dd naomi naomi2 nds neogeo neogeocd ngp
ngpc o2em odyssey2 openbor oricatmos palm pc88 pc98 pcengine pcenginecd pcfx pet pico8
pokemini ps2 ps3 ps4 psp psvita pv1000 samcoupe satellaview saturn scummvm scv sega32x
segacd sg1000 sgb sufami supergrafx supervision thomson ti99 tic80 trs80 tutor uzebox
vectrex vic20 videopac virtualboy wii wiiu wonderswan wswan wswanc x1 x68000 xbox xbox360
zx81 zxspectrum zmachine sms gg md32x pcecd tg16 tg16cd turbografx16 turbografxcd
""".split())
SKIP_EXTENSIONS = {".mp4", ".mkv", ".avi", ".webm", ".mov", ".m4v", ".ogg", ".ogv", ".mp3",
                   ".wav", ".flac", ".opus", ".zip", ".7z", ".psd", ".xcf", ".ai", ".pdf"}

STYLES = ["basic", "detailed", "video", "grid"]
# Runs: style -> steps. ("shot", name), ("key", name), ("wait", s).
STARTUP_WAIT = float(os.environ.get("SWEEP_STARTUP", "8"))
KEY_GAP = 1.0
SETTLE = 2.5


def steps_of(style):
    """Every program starts on NES's game list (`StartupSystem`, plus
    `StartupOnGameList` for Batocera's behavior, where `StartupSystem`
    alone selects the system in the system view)."""
    if style == "basic":
        return [("shot", "gamelist-basic"), ("key", "space"), ("shot", "options"),
                ("key", "BackSpace"), ("key", "F5"), ("shot", "menu"), ("key", "BackSpace"),
                ("key", "BackSpace"), ("shot", "system")]
    return [("shot", f"gamelist-{style}")]


def theme_entry(name):
    for t in THEMES:
        if t[0] == name:
            return t
    raise SystemExit(f"unknown theme {name}")

# ---------------------------------------------------------------------------
# Fetching


def wanted(path):
    p = Path(path)
    if p.suffix.lower() in SKIP_EXTENSIONS:
        return False
    for part in p.parts:
        stem = part.lower()
        if stem in OTHER_SYSTEMS:
            return False
        for word in re.split(r"[-_. ]", stem):
            if word in OTHER_SYSTEMS:
                return False
    return True


def git(*args, **kw):
    return subprocess.run(["git", *args], check=True, **kw)


def fetch(name):
    _, _, repo, commit = theme_entry(name)
    dest = OUT / "themes" / name
    stamp = OUT / "themes" / f".{name}.fetched"
    if stamp.exists() and stamp.read_text() == commit and dest.exists():
        return dest
    if dest.exists():
        shutil.rmtree(dest)
    dest.parent.mkdir(parents=True, exist_ok=True)
    # the pinned commit only, without its files (fetched below for the
    # paths kept)
    git("init", "-q", str(dest))
    git("-C", str(dest), "fetch", "-q", "--depth", "1", "--filter=blob:none",
        f"https://github.com/{repo}", commit)
    # (no `-l`: sizes would fetch the blobs one by one)
    tree = git("-C", str(dest), "ls-tree", "-r", "-z", commit,
               capture_output=True).stdout.decode("utf-8", "surrogateescape")
    paths, oids = [], []
    for entry in tree.split("\0"):
        if not entry:
            continue
        meta, path = entry.split("\t", 1)
        if meta.split()[1] == "blob" and wanted(path):
            paths.append(path)
            oids.append(meta.split()[2])
    # the kept files' blobs in one request (a checkout would fetch them
    # one by one)
    if oids:
        git("-C", str(dest), "fetch", "-q", "--no-tags", "--no-write-fetch-head",
            "--filter=blob:none", "--stdin", f"https://github.com/{repo}",
            input="\n".join(oids).encode())
    listing = OUT / "themes" / f".{name}.paths"
    listing.write_bytes(b"\0".join(p.encode("utf-8", "surrogateescape") for p in paths))
    git("-C", str(dest), "--literal-pathspecs", "checkout", "-q", commit,
        f"--pathspec-from-file={listing}", "--pathspec-file-nul")
    # the theme only: no history kept around
    shutil.rmtree(dest / ".git")
    listing.unlink()
    stamp.write_text(commit)
    size = sum(f.stat().st_size for f in dest.rglob("*") if f.is_file())
    print(f"{name}: {len(paths)} files, {size // 1024} KiB", flush=True)
    return dest


VIDEO_REF = re.compile(r"[^\"<>\s]*\.(?:mp4|mkv|avi|webm|mov|m4v|ogv)\b", re.I)


def fetch_videos(name):
    """With SWEEP_VIDEOS: the theme's own videos its XML names for the
    sweep's systems (`${system.theme}` and `${synonym}` replaced by each
    of them, `${lang}` by en), resolved from the XML file's folder
    (`${themePath}`: the theme's), added to a fetched theme (the fetch
    skips videos)."""
    _, _, repo, commit = theme_entry(name)
    dest = OUT / "themes" / name
    stamp = OUT / "themes" / f".{name}.videos"
    if stamp.exists() and stamp.read_text() == commit:
        return
    refs = set()
    for f in dest.rglob("*.xml"):
        text = f.read_text(errors="replace")
        for ref in set(VIDEO_REF.findall(text)):
            for system, _, _ in SYSTEMS:
                r = (ref.replace("${system.theme}", system).replace("${synonym}", system)
                     .replace("${lang}", "en"))
                if r.startswith("${themePath}"):
                    r, base = r[len("${themePath}"):].lstrip("/"), dest
                else:
                    base = f.parent
                if "$" in r or "{" in r:
                    continue
                path = os.path.normpath(base / r)
                if path.startswith(str(dest) + "/"):
                    refs.add(os.path.relpath(path, dest))
    tmp = Path(tempfile.mkdtemp(prefix=f"videos-{name}-", dir=OUT))
    try:
        git("init", "-q", str(tmp))
        git("-C", str(tmp), "fetch", "-q", "--depth", "1", "--filter=blob:none",
            f"https://github.com/{repo}", commit)
        tree = git("-C", str(tmp), "ls-tree", "-r", "-z", commit,
                   capture_output=True).stdout.decode("utf-8", "surrogateescape")
        found = {}
        for entry in filter(None, tree.split("\0")):
            meta, path = entry.split("\t", 1)
            if path in refs:
                found[path] = meta.split()[2]
        if found:
            git("-C", str(tmp), "fetch", "-q", "--no-tags", "--no-write-fetch-head",
                "--filter=blob:none", "--stdin", f"https://github.com/{repo}",
                input="\n".join(found.values()).encode())
            for path, oid in found.items():
                data = git("-C", str(tmp), "cat-file", "blob", oid, capture_output=True).stdout
                (dest / path).parent.mkdir(parents=True, exist_ok=True)
                (dest / path).write_bytes(data)
        print(f"{name}: {len(found)} videos ({', '.join(sorted(found))})", flush=True)
    finally:
        shutil.rmtree(tmp)
    stamp.write_text(commit)


def declared_styles(theme):
    """The game list styles a theme declares (`<view name="...">`, comma
    lists included); basic is always run."""
    found = {"basic"}
    for f in theme.rglob("*.xml"):
        try:
            text = f.read_text(errors="replace")
        except OSError:
            continue
        for names in re.findall(r'<view\s+name\s*=\s*"([^"]*)"', text):
            for n in re.split(r"[,\s]+", names):
                if n in STYLES:
                    found.add(n)
    return [s for s in STYLES if s in found]

# ---------------------------------------------------------------------------
# Home


def png(path, w, h, rgb, alpha=False):
    """A w x h PNG: a vertical gradient of `rgb` with lighter bands (RGBA
    with a transparent border when `alpha`)."""
    rows = []
    for y in range(h):
        k = 0.5 + 0.5 * y / max(1, h - 1)
        band = 40 if (y // 16) % 4 == 0 else 0
        px = bytes(min(255, int(c * k) + band) for c in rgb)
        if alpha:
            row = b"".join(px + (b"\xff" if 8 <= x < w - 8 and 8 <= y < h - 8 else b"\x00")
                           for x in range(w))
        else:
            row = px * w
        rows.append(b"\x00" + row)
    raw = zlib.compress(b"".join(rows), 6)

    def chunk(tag, data):
        return (struct.pack(">I", len(data)) + tag + data
                + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF))

    path.write_bytes(b"\x89PNG\r\n\x1a\n"
                     + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6 if alpha else 2,
                                                  0, 0, 0))
                     + chunk(b"IDAT", raw) + chunk(b"IEND", b""))


TITLES = ["Star Quest", "Dragon Legend", "Turbo Racer", "Puzzle Panic", "Mega Fighter",
          "Space Patrol", "Castle Siege", "Ninja Shadow", "Ocean Explorer",
          "The Very Long Title of a Game That Does Not Fit in Most Lists", "Robo Rally",
          "Zombie Night"]
GENRES = ["Platform", "Action", "RPG", "Shooter", "Puzzle", "Racing", "Sports", "Fighting"]
DESC = ("A hero sets out across a strange land to recover what was lost. Explore "
        "dungeons, solve puzzles and defeat the guardians of each region. Collect items, "
        "upgrade your equipment and uncover the secrets hidden in every corner of the "
        "world. ")


# SWEEP_VIDEOS=1: every game also gets a video (home-videos), see gen_video
VIDEOS = bool(os.environ.get("SWEEP_VIDEOS"))
VIDEO_SIZE, VIDEO_RATE, VIDEO_SECONDS = (640, 480), 30, 20


def gen_video(path, hue):
    """A VIDEO_SIZE H.264 4:2:0 test video without sound (FFmpeg's
    testsrc2: moving shapes and a frame counter), its colours turned by
    `hue` degrees: the size and kind of a scraped game video."""
    w, h = VIDEO_SIZE
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i",
                    f"testsrc2=size={w}x{h}:rate={VIDEO_RATE}:duration={VIDEO_SECONDS}",
                    "-vf", f"hue=h={hue}", "-c:v", "libx264", "-preset", "veryfast",
                    "-crf", "26", "-g", str(VIDEO_RATE), "-pix_fmt", "yuv420p",
                    "-movflags", "+faststart", str(path)], check=True)


def gen_home():
    """target/theme-sweep/home (home-videos with SWEEP_VIDEOS): generated
    once (in a folder of its own, renamed when complete: sweeps may run
    side by side)."""
    final = OUT / ("home-videos" if VIDEOS else "home")
    if (final / ".sweep-home").exists():
        return final
    OUT.mkdir(parents=True, exist_ok=True)
    home = Path(tempfile.mkdtemp(prefix="home-", dir=OUT))
    stamp = home / ".sweep-home"
    shutil.copytree(FIXTURE_HOME / ".emulationstation", home / ".emulationstation")
    cfg = ['<?xml version="1.0"?>', "<systemList>"]
    for s, (name, full, ext) in enumerate(SYSTEMS):
        d = home / "roms" / name
        (d / "media").mkdir(parents=True)
        out = ['<?xml version="1.0"?>', "<gameList>"]
        for i, title in enumerate(TITLES[:GAMES_PER_SYSTEM]):
            rom = f"{title}{ext}"
            (d / rom).write_bytes(b"\0" * 16)
            h = (s * 97 + i * 37) % 360
            rgb = (60 + (h * 7) % 190, 60 + (h * 13) % 190, 60 + (h * 3) % 190)
            png(d / "media" / f"{i:02d}-image.png", 320, 240, rgb)
            png(d / "media" / f"{i:02d}-thumb.png", 240, 320, rgb[::-1])
            png(d / "media" / f"{i:02d}-marquee.png", 400, 150, rgb[1:] + rgb[:1], alpha=True)
            if VIDEOS:
                gen_video(d / "media" / f"{i:02d}-video.mp4", h)
            out += ["\t<game>", f"\t\t<path>./{rom}</path>", f"\t\t<name>{title}</name>",
                    f"\t\t<desc>{DESC * (1 + i % 3)}</desc>",
                    f"\t\t<image>./media/{i:02d}-image.png</image>",
                    f"\t\t<thumbnail>./media/{i:02d}-thumb.png</thumbnail>",
                    f"\t\t<marquee>./media/{i:02d}-marquee.png</marquee>",
                    *([f"\t\t<video>./media/{i:02d}-video.mp4</video>"] if VIDEOS else []),
                    f"\t\t<rating>{(i % 10) / 10:.1f}</rating>",
                    f"\t\t<releasedate>{1985 + i % 15}0{1 + i % 9}15T000000</releasedate>",
                    f"\t\t<developer>Studio {i % 5}</developer>",
                    f"\t\t<publisher>Publisher {i % 4}</publisher>",
                    f"\t\t<genre>{GENRES[i % len(GENRES)]}</genre>",
                    f"\t\t<players>{1 + i % 4}</players>"]
            if i % 3 == 0:
                out += [f"\t\t<playcount>{1 + i % 7}</playcount>",
                        "\t\t<lastplayed>20201024T201500</lastplayed>"]
            if i % 4 == 0:
                out.append("\t\t<favorite>true</favorite>")
            out.append("\t</game>")
        out.append("</gameList>")
        (d / "gamelist.xml").write_text("\n".join(out) + "\n")
        cfg += ["\t<system>", f"\t\t<name>{name}</name>", f"\t\t<fullname>{full}</fullname>",
                f"\t\t<path>~/roms/{name}</path>", f"\t\t<extension>{ext}</extension>",
                "\t\t<command>true %ROM%</command>", f"\t\t<platform>{name}</platform>",
                f"\t\t<theme>{name}</theme>", "\t</system>"]
    cfg.append("</systemList>")
    (home / ".emulationstation" / "es_systems.cfg").write_text("\n".join(cfg) + "\n")
    stamp.write_text("1")
    if final.exists() and not (final / ".sweep-home").exists():
        shutil.rmtree(final)
    try:
        home.rename(final)
    except OSError:
        shutil.rmtree(home)  # another sweep made it first
    return final


def set_settings(cfg, values):
    text = cfg.read_text()
    for key, value in values.items():
        kind = "bool" if isinstance(value, bool) else "string"
        v = ("true" if value else "false") if kind == "bool" else str(value)
        line = f'<{kind} name="{key}" value="{v}" />'
        text, n = re.subn(rf'<\w+ name="{re.escape(key)}" value="[^"]*" />', line, text)
        if n == 0:
            text = text.rstrip("\n") + "\n" + line + "\n"
    cfg.write_text(text)


def make_home(theme, dialect, style):
    src = gen_home()
    home = Path(tempfile.mkdtemp(prefix="sweep-home-", dir=OUT / "tmp"))
    for dirpath, _, filenames in os.walk(src):
        rel = Path(dirpath).relative_to(src)
        (home / rel).mkdir(parents=True, exist_ok=True)
        for f in filenames:
            if f == ".sweep-home":
                continue
            s, d = Path(dirpath) / f, home / rel / f
            if f.endswith((".xml", ".cfg")):
                shutil.copyfile(s, d)
            else:
                os.link(s, d)
    themes = home / ".emulationstation" / "themes"
    themes.mkdir(parents=True, exist_ok=True)
    (themes / theme).symlink_to(OUT / "themes" / theme)
    set_settings(home / ".emulationstation" / "es_settings.cfg",
                 run_settings(theme, dialect, style))
    if dialect == "batocera":
        # START on F1: Batocera's ES reloads everything on F5, whatever
        # input it is mapped to (MiSTerStation leaves a mapped F5 to its
        # input)
        cfg = home / ".emulationstation" / "es_input.cfg"
        cfg.write_text(cfg.read_text().replace(f'id="{SDLK_F5}"', f'id="{SDLK_F1}"'))
    return home


def run_settings(theme, dialect, style):
    """The settings of a run, over the fixture's."""
    settings = {"ThemeSet": theme, "GamelistViewStyle": style, "StartupSystem": "nes",
                "StartupOnGameList": True}
    if dialect == "batocera":
        # Batocera's ES plays background music by default
        settings["audio.bgmusic"] = False
    else:
        # ES's system order (Batocera's default sorts by manufacturer), and
        # ES's game list views created at start-up (Batocera creates them
        # when first shown; images sharing a file take each other's size,
        # an ES quirk, so the order changes sizes by a pixel)
        settings["SortSystems"] = ""
        settings["PreloadUI"] = True
    # SWEEP_SETTINGS="Key=value,...": extra settings of every run
    for item in filter(None, os.environ.get("SWEEP_SETTINGS", "").split(",")):
        key, _, value = item.partition("=")
        settings[key] = {"true": True, "false": False}.get(value, value)
    return settings


SDLK_F1, SDLK_F5 = 0x4000003A, 0x4000003E


def key_for(dialect, app, name):
    """The key sent for the fixture's `name`: START is F1 in the Batocera
    themes' homes, and Batocera's ES swaps the confirm and cancel keys."""
    if dialect == "batocera" and name == "F5":
        name = "F1"
    if app == "bato":
        name = BATOCERA_KEYS.get(name, name)
    return name

# ---------------------------------------------------------------------------
# Running


class Xvfb:
    def __enter__(self):
        r, w = os.pipe()
        self.proc = subprocess.Popen(
            ["Xvfb", "-displayfd", str(w), "-screen", "0", f"{RESOLUTION[0]}x{RESOLUTION[1]}x24",
             "-nolisten", "tcp", "-ac"], pass_fds=(w,), stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL)
        os.close(w)
        num = b""
        while not num.endswith(b"\n"):
            c = os.read(r, 1)
            if not c:
                break
            num += c
        os.close(r)
        self.display = ":" + num.decode().strip()
        return self

    def __exit__(self, *a):
        self.proc.terminate()
        self.proc.wait()


def app_bin(app):
    if app == "ms":
        return Path(os.environ.get("MISTERSTATION_BIN",
                                   ROOT / "target" / "release" / "misterstation"))
    if app == "es":
        return ES_REF / "src" / "emulationstation"
    b = os.environ.get("BATOCERA_ES_BIN")
    return Path(b) if b else None


def gl_dump_shim():
    so = OUT / "gl-draw-dump.so"
    src = ROOT / "tools" / "es-reference" / "gl-draw-dump.c"
    if not so.exists() or so.stat().st_mtime < src.stat().st_mtime:
        subprocess.run(["cc", "-O1", "-shared", "-fPIC", "-o", str(so), str(src), "-ldl"],
                       check=True)
    return so


def gpu_shim():
    so = OUT / "gpu-offscreen.so"
    src = ROOT / "tools" / "es-reference" / "gpu-offscreen.c"
    if not so.exists() or so.stat().st_mtime < src.stat().st_mtime:
        cflags = subprocess.run(["pkg-config", "--cflags", "sdl2"], capture_output=True,
                                text=True, check=True).stdout.split()
        subprocess.run(["cc", "-O1", "-shared", "-fPIC", *cflags, "-o", str(so), str(src),
                        "-ldl", "-lpthread"], check=True)
    return so


class X11Driver:
    """Xvfb, keys through xdotool, screenshots of the X screen."""

    def __init__(self, env, _runtime):
        self.env = env

    def __enter__(self):
        self.x = Xvfb().__enter__()
        self.env["DISPLAY"] = self.x.display
        return self

    def __exit__(self, *a):
        self.x.__exit__(*a)

    def started(self):
        pass

    def stopping(self):
        pass

    def key(self, name):
        subprocess.run(["xdotool", "key", name], env=self.env, check=False)

    def shot(self, path):
        subprocess.run(f"xwd -root -silent | convert xwd:- png:'{path}'", shell=True,
                       env=self.env, check=False)


class GpuDriver:
    """SDL's offscreen driver on EGL device $SWEEP_GPU, no display server:
    tools/es-reference/gpu-offscreen.c (preloaded) keeps the last frame
    and reads `key NAME` / `shot PATH` from a FIFO (see
    tools/es-reference/run-gpu-offscreen.sh)."""

    def __init__(self, env, runtime):
        self.env, self.runtime = env, Path(runtime)
        self.fifo = self.runtime / "commands"
        self.done = self.runtime / "done"
        for k in ("DISPLAY", "LIBGL_ALWAYS_SOFTWARE"):
            env.pop(k, None)
        os.mkfifo(self.fifo)
        self.done.write_text("")
        preload = [str(gpu_shim())] + env.get("LD_PRELOAD", "").split()
        env.update(SDL_VIDEODRIVER="offscreen", SDL_VIDEO_DRIVER="offscreen",
                   SDL_HINT_EGL_DEVICE=GPU, GPU_OFFSCREEN_FIFO=str(self.fifo),
                   GPU_OFFSCREEN_LOG=str(self.done),
                   GPU_OFFSCREEN_INFO=str(self.runtime / "gl-info"),
                   LD_PRELOAD=" ".join(reversed(preload)))
        self.w = None

    def __enter__(self):
        return self

    def __exit__(self, *a):
        self.stopping()

    def started(self):
        self.w = open(self.fifo, "w")

    def stopping(self):
        # the shim's reader ends with the FIFO, before the program is stopped
        if self.w:
            self.w.close()
            self.w = None

    def send(self, cmd):
        def answers():
            lines = self.done.read_text().splitlines()
            return lines.count(f"done {cmd}") + lines.count(f"failed {cmd}")

        before = answers()
        self.w.write(cmd + "\n")
        self.w.flush()
        deadline = time.time() + 10
        while time.time() < deadline and answers() == before:
            time.sleep(0.1)

    def key(self, name):
        self.send(f"key {name}")

    def shot(self, path):
        ppm = self.runtime / "shot.ppm"
        self.send(f"shot {ppm}")
        subprocess.run(["convert", str(ppm), f"png:{path}"], check=False)


# SWEEP_GPU=N: every program on EGL device N (a real GPU) instead of Xvfb
# and llvmpipe; MiSTerStation with `--video sdl --renderer
# $SWEEP_MS_RENDERER` (software by default; its binary needs the `sdl`
# feature, and `gl` for the GL renderer). Runs go to runs-gpuN.
GPU = os.environ.get("SWEEP_GPU")
# Batocera's ES confirms with "b" and cancels with "a" (`BUTTON_OK` /
# `BUTTON_BACK` of a build without INVERTEDINPUTCONFIG); MiSTerStation keeps
# ES's "a" / "b" outside a Batocera installation (owner's decision, see
# docs/porting/core-input.md): the fixture's Return (a) and BackSpace (b)
# are swapped for Batocera's ES so every program gets the same actions.
BATOCERA_KEYS = {"Return": "BackSpace", "BackSpace": "Return"}
# SWEEP_MISTER=HOST: the MiSTer pass, on the board HOST (ssh), see
# "MiSTer pass" below. Runs go to runs-mister (runs-mister-WxH at another
# SWEEP_RESOLUTION).
MISTER = os.environ.get("SWEEP_MISTER")


def default_runs():
    if MISTER:
        size = "" if RESOLUTION == (1280, 720) else f"-{RESOLUTION[0]}x{RESOLUTION[1]}"
        return f"runs-mister{size}"
    return f"runs-gpu{GPU}" if GPU else "runs"


RUNS = OUT / os.environ.get("SWEEP_RUNS", default_runs())


def run_one(theme, dialect, app, style):
    if MISTER:
        return run_one_mister(theme, dialect, style)
    out = RUNS / theme / f"{app}-{style}"
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    (OUT / "tmp").mkdir(parents=True, exist_ok=True)
    home = make_home(theme, dialect, style)
    runtime = tempfile.mkdtemp(prefix="sweep-xdg-", dir=OUT / "tmp")
    binary = app_bin(app)
    env = {k: v for k, v in os.environ.items()
           if k not in ("WAYLAND_DISPLAY", "EGL_PLATFORM", "LD_PRELOAD")}
    env.update(SDL_VIDEODRIVER="x11", SDL_AUDIODRIVER="dummy", LIBGL_ALWAYS_SOFTWARE="1",
               XDG_RUNTIME_DIR=runtime, XMODIFIERS="@im=none", HOME=str(home),
               # Batocera's ES takes its language from the locale
               LANG="C.UTF-8", LANGUAGE="", LC_ALL="C.UTF-8")
    if app == "ms":
        env["MISTERSTATION_PERF_LOG"] = str(out / "frames.tsv")
    if os.environ.get("SWEEP_GL_DUMP"):
        # the draw calls of the last frame, see tools/es-reference/gl-draw-dump.c
        # (MiSTerStation's with its GL renderer only: SWEEP_MS_RENDERER=gl)
        env["LD_PRELOAD"] = str(gl_dump_shim())
        env["ES_GL_DUMP"] = str(out / "gl")
        (out / "gl").mkdir()
    cmd = [str(binary), "--home", str(home), "--windowed", "--resolution",
           str(RESOLUTION[0]), str(RESOLUTION[1]), "--no-splash"]
    if app == "ms" and (GPU or os.environ.get("SWEEP_MS_RENDERER")):
        cmd += ["--video", "sdl", "--renderer", os.environ.get("SWEEP_MS_RENDERER", "software")]
    shots = []
    status = None
    with (GpuDriver if GPU else X11Driver)(env, runtime) as drv:
        with open(out / "stdout.txt", "w") as logf:
            proc = subprocess.Popen(cmd, env=env, stdout=logf, stderr=subprocess.STDOUT,
                                    # resources/ is found next to the
                                    # binary or in the current directory
                                    cwd=str(ROOT if app == "ms" else binary.parent))
            time.sleep(STARTUP_WAIT)
            if proc.poll() is None:
                drv.started()
            for kind, arg in steps_of(style):
                if proc.poll() is not None:
                    break
                if kind == "key":
                    drv.key(key_for(dialect, app, arg))
                    time.sleep(KEY_GAP)
                elif kind == "shot":
                    time.sleep(SETTLE)
                    drv.shot(out / f"{arg}.png")
                    shots.append(arg)
            drv.stopping()
            if proc.poll() is None:
                proc.send_signal(signal.SIGTERM)
                try:
                    proc.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
                    status = "killed"
            status = proc.returncode if status is None else status
    log = home / ".emulationstation" / "es_log.txt"
    if log.exists():
        shutil.copyfile(log, out / "es_log.txt")
    (out / "run.json").write_text(json.dumps({"theme": theme, "app": app, "style": style,
                                              "status": status, "shots": shots}))
    shutil.rmtree(home, ignore_errors=True)
    shutil.rmtree(runtime, ignore_errors=True)
    print(f"{theme} {app}-{style}: status {status}, shots {' '.join(shots)}", flush=True)


def cmd_run(args):
    names = args.themes or [t[0] for t in THEMES]
    apps = args.apps.split(",")
    if MISTER:
        # MiSTerStation only, one run at a time on the board
        apps, args.jobs = ["ms"], 1
    jobs = []
    for name in names:
        _, dialect, _, _ = theme_entry(name)
        theme = fetch(name)
        for style in declared_styles(theme):
            for app in apps:
                if app == "es" and dialect != "retropie":
                    continue
                if app == "bato" and (dialect != "batocera" or app_bin("bato") is None):
                    continue
                b = app_bin(app)
                if MISTER:
                    b = mister_bin()
                if not b.exists():
                    raise SystemExit(f"missing {b}")
                jobs.append((name, dialect, app, style))
    gen_home()
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for f in [pool.submit(run_one, *j) for j in jobs]:
            f.result()


# ---------------------------------------------------------------------------
# MiSTer pass
#
# SWEEP_MISTER=HOST runs MiSTerStation on a MiSTer (DE10-Nano) reached by
# `ssh HOST` as root, in MiSTer mode (software renderer on /dev/fb0, the
# board's ARMv7 build), on the same themes, home, settings and screens, and
# captures the framebuffer itself. Everything the pass writes on the board
# is in $SWEEP_MISTER_DIR (/media/fat/misterstation-sweep) and /tmp:
#
#   mister-push   the ARMv7 binary ($MISTERSTATION_BIN, the armv7 musl
#                 release build by default) and resources/, mister_board.py,
#                 and the
#                 themes (those named, else all) plus the generated home in
#                 an ext4 image
#                 (/media/fat is exFAT: no symbolic or hard links), mounted
#                 on $SWEEP_MISTER_DIR/mnt; starts the uinput keyboard
#   run           as on the PC (MiSTerStation only, one run at a time)
#   mister-report runs-mister compared with the PC pass's runs
#                 ($SWEEP_PC_RUNS, `runs`) and the frame timings per screen
#   mister-clean  stops the sweep's MiSTerStation and keyboard, unmounts and
#                 deletes $SWEEP_MISTER_DIR
#
# MiSTerStation is stopped and started only through Main's launcher
# (/media/fat/Scripts/misterstation.sh) and only while the menu core runs
# (/tmp/CORENAME is MENU; otherwise the pass waits). The launcher's
# `--stop` stops whichever MiSTerStation runs, the owner's included:
# mister-clean does not restart it. Keys: the fixture's es_input.cfg as is
# for every theme (START on F5: on the menu core Main changes and saves its
# background on F1, see mister_board.py). Every run also holds Down on its
# game list for 2.5 s after its screens, and the basic run Right on the
# system view, for the frame timings (mister-report).

MISTER_DIR = os.environ.get("SWEEP_MISTER_DIR", "/media/fat/misterstation-sweep")
MISTER_MNT = f"{MISTER_DIR}/mnt"
MISTER_LAUNCHER = "/media/fat/Scripts/misterstation.sh"
MISTER_STARTUP = float(os.environ.get("SWEEP_MISTER_STARTUP", "240"))
# Not 2.5 s: the system view's carousel (ES's slow scroll tiers) moves at
# 0, 500 ms, then every 200 ms, its 12th move at exactly 2.5 s, which a
# 2.5 s hold made or not depending on where the frames fell: two builds
# that only rendered at a different speed entered different systems, then
# held Down on different game lists (see the backend notes, "Kept box
# averages of still images"). 2.4 s is 100 ms from the moves on each
# side: 11 moves for any frame up to 100 ms.
HOLD = 2.4


def mister_bin():
    return Path(os.environ.get("MISTERSTATION_BIN", ROOT / "target"
                               / "armv7-unknown-linux-musleabihf" / "release"
                               / "misterstation"))


def ssh(cmd, data=None, check=True, timeout=600):
    """Runs `cmd` on the board (one shared connection); returns stdout."""
    ctl = Path(tempfile.gettempdir()) / "sweep-ssh-%C"
    r = subprocess.run(["ssh", "-o", "ControlMaster=auto", "-o", f"ControlPath={ctl}",
                        "-o", "ControlPersist=600", "-o", "LogLevel=ERROR", MISTER, cmd],
                       input=data, capture_output=True, timeout=timeout)
    if check and r.returncode != 0:
        raise RuntimeError(f"ssh {cmd[:80]!r}: {r.returncode} "
                           f"{r.stderr.decode(errors='replace').strip()}")
    return r.stdout


def board(*args):
    return ssh("python3 " + " ".join([f"{MISTER_DIR}/mister_board.py", *args])).decode()


def mister_menu_core():
    """Waits until the menu core runs (the owner may be playing)."""
    while True:
        if ssh("cat /tmp/CORENAME", check=False).decode().strip() == "MENU":
            return
        print("MiSTer: a core runs, waiting", flush=True)
        time.sleep(60)


def mister_stop():
    mister_menu_core()
    ssh(f"{MISTER_LAUNCHER} --stop >/dev/null; "
        "for i in $(seq 100); do pidof misterstation >/dev/null || exit 0; sleep 0.2; done; "
        "exit 1")


def cmd_mister_push(args):
    binary = mister_bin()
    if not binary.exists():
        raise SystemExit(f"missing {binary}")
    # the themes named (a re-check of a few), else every theme
    names = args.themes or [t[0] for t in THEMES]
    for name in names:
        fetch(name)
    home = gen_home()
    # the image's tree: hard links of the themes and the home
    stage = OUT / "mister-stage"
    shutil.rmtree(stage, ignore_errors=True)
    for name in names:
        shutil.copytree(OUT / "themes" / name, stage / "themes" / name, copy_function=os.link,
                        symlinks=True)
    shutil.copytree(home, stage / "home", copy_function=os.link, symlinks=True,
                    ignore=shutil.ignore_patterns(".sweep-home"))
    size = sum(f.stat().st_size for f in stage.rglob("*") if f.is_file())
    blocks = size // 4096 + sum(1 for _ in stage.rglob("*")) + 65536
    image = OUT / "mister.img"
    image.unlink(missing_ok=True)
    subprocess.run(["mke2fs", "-q", "-t", "ext4", "-b", "4096", "-L", "sweep", "-m", "0",
                    "-E", "root_owner=0:0", "-d", str(stage), str(image),
                    str(int(blocks * 1.1))], check=True)
    shutil.rmtree(stage)
    ssh(f"mkdir -p {MISTER_DIR}/mnt")
    ssh(f"cat > {MISTER_DIR}/misterstation && chmod +x {MISTER_DIR}/misterstation",
        data=binary.read_bytes())
    ssh(f"cat > {MISTER_DIR}/mister_board.py",
        data=(Path(__file__).parent / "mister_board.py").read_bytes())
    # resources/ next to the binary (as installed), the MiSTer files left out
    tar = subprocess.run(["tar", "-C", str(ROOT), "--exclude=resources/mister", "-cf", "-",
                          "resources"], capture_output=True, check=True).stdout
    ssh(f"rm -rf {MISTER_DIR}/resources && tar -C {MISTER_DIR} --no-same-owner -xf -", data=tar)
    ssh(f"umount {MISTER_MNT} 2>/dev/null; true")
    print(f"sending {image.stat().st_size // 2**20} MiB", flush=True)
    with open(image, "rb") as f:
        r = subprocess.run(["ssh", "-o", "LogLevel=ERROR", MISTER,
                            f"dd of={MISTER_DIR}/sweep.img bs=4M iflag=fullblock 2>/dev/null"],
                           stdin=f)
    if r.returncode:
        raise SystemExit("copy failed")
    ssh(f"mount -o loop,noatime {MISTER_DIR}/sweep.img {MISTER_MNT}")
    mister_keyd()


def mister_keyd():
    tmp = f"{MISTER_MNT}/tmp"
    ssh(f"mkdir -p {tmp}; [ -f {tmp}/keyd.pid ] && [ -d /proc/$(cat {tmp}/keyd.pid) ] || "
        f"(setsid python3 {MISTER_DIR}/mister_board.py keyd {tmp} </dev/null "
        f">{tmp}/keyd.log 2>&1 &); sleep 1")


def cmd_mister_clean(_args):
    tmp = f"{MISTER_MNT}/tmp"
    ssh(f"[ -p {tmp}/keys ] && echo quit > {tmp}/keys; true", check=False, timeout=20)
    running = ssh("head -n1 /tmp/misterstation.pid 2>/dev/null", check=False).decode().strip()
    if running and MISTER_DIR in ssh(f"cat /proc/{running}/cmdline 2>/dev/null | tr '\\0' ' '",
                                     check=False).decode():
        mister_stop()
    ssh(f"umount {MISTER_MNT} 2>/dev/null; rm -rf {MISTER_DIR}")


# The core pass: MiSTerStation's own menu core (misterstation-menu,
# output_files/menu.rbf) loaded in place of the official menu, so the
# compositor path runs (docs/porting/mister-fpga.md). mister-core-load
# copies the core ($SWEEP_MISTER_CORE) to MISTER_CORE and its board tool
# ($SWEEP_MSTCTL, `make -C tools`: build/tools/mstctl) next to the sweep's
# files, stops MiSTerStation, clears the descriptor and loads the core;
# mister-core-unload stops MiSTerStation, clears the descriptor and the
# test regions, loads the official /media/fat/menu.rbf and deletes
# /media/fat/_Test. Both only while the menu core runs (/tmp/CORENAME).
MISTER_CORE = "/media/fat/_Test/misterstation-menu.rbf"
MISTER_OFFICIAL_MENU = "/media/fat/menu.rbf"


def mister_frame_moving():
    """Whether the compositor's status block counts frames (our core runs:
    the official menu leaves it frozen)."""
    out = ssh(f"{MISTER_DIR}/mstctl status; sleep 0.2; {MISTER_DIR}/mstctl status",
              check=False).decode().split("\n")
    frames = [re.search(r"frame (\d+)", line) for line in out[:2]]
    return all(frames) and frames[0].group(1) != frames[1].group(1)


def mister_no_program():
    if ssh("pidof misterstation", check=False).strip():
        raise SystemExit("a MiSTerStation process remains")


def mister_load(core):
    """Loads `core` once the menu core runs; waits until Main shows the
    menu again."""
    mister_menu_core()
    ssh(f"echo 'load_core {core}' > /dev/MiSTer_cmd")
    time.sleep(5)
    for _ in range(60):
        if ssh("cat /tmp/CORENAME", check=False).decode().strip() == "MENU":
            return
        time.sleep(1)
    raise SystemExit("the menu did not come back")


def cmd_mister_core_load(_args):
    core = Path(os.environ.get("SWEEP_MISTER_CORE", ""))
    tool = Path(os.environ.get("SWEEP_MSTCTL", ""))
    if not core.is_file() or not tool.is_file():
        raise SystemExit("SWEEP_MISTER_CORE and SWEEP_MSTCTL name the core and mstctl")
    ssh(f"mkdir -p {MISTER_DIR} /media/fat/_Test")
    ssh(f"cat > {MISTER_DIR}/mstctl && chmod +x {MISTER_DIR}/mstctl", data=tool.read_bytes())
    ssh(f"cat > {MISTER_CORE}", data=core.read_bytes())
    mister_stop()
    mister_no_program()
    ssh(f"{MISTER_DIR}/mstctl clear")
    mister_load(MISTER_CORE)
    for _ in range(10):
        if mister_frame_moving():
            print(ssh(f"{MISTER_DIR}/mstctl status").decode().strip())
            return
        time.sleep(1)
    raise SystemExit("the core's frame counter does not move")


def cmd_mister_core_unload(_args):
    mister_stop()
    mister_no_program()
    ssh(f"{MISTER_DIR}/mstctl clear && {MISTER_DIR}/mstctl wipe")
    mister_load(MISTER_OFFICIAL_MENU)
    if mister_frame_moving():
        raise SystemExit("the status block still moves after loading the official menu")
    ssh("rm -rf /media/fat/_Test")


def fb_png(raw, path):
    """The `shot` output (the mode and the red and blue bit offsets, then
    32-bit pixels) as a PNG."""
    mode, _, data = raw.partition(b"\n")
    fmt, _, w, h, _, red, blue = mode.split()
    if fmt != b"8888":
        raise RuntimeError(f"framebuffer mode {mode!r}")
    order = {(b"0", b"16"): "rgba", (b"16", b"0"): "bgra"}[(red, blue)]
    subprocess.run(["convert", "-size", f"{int(w)}x{int(h)}", "-depth", "8", f"{order}:-",
                    "-alpha", "off", f"png:{path}"], input=data, check=True)
    return int(w), int(h)


def run_one_mister(theme, dialect, style):
    out = RUNS / theme / f"ms-{style}"
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    home = f"{MISTER_MNT}/run"
    es = f"{home}/.emulationstation"
    cfg = Path(tempfile.mkdtemp(prefix="sweep-cfg-", dir=OUT))
    shutil.copyfile(gen_home() / ".emulationstation" / "es_settings.cfg", cfg / "s")
    set_settings(cfg / "s", run_settings(theme, dialect, style))
    settings = (cfg / "s").read_bytes()
    shutil.rmtree(cfg)
    mister_stop()
    tmp = f"{MISTER_MNT}/tmp"
    # hard links of the home, but its files the program may write copied
    ssh(f"rm -rf {home} {tmp}/marks && cp -al {MISTER_MNT}/home {home} && "
        f"find {home} -name '*.xml' -o -name '*.cfg' | while read f; do "
        f"cp \"$f\" \"$f.new\" && mv \"$f.new\" \"$f\"; done && "
        f"cat > {es}/es_settings.cfg && "
        f"mkdir -p {es}/themes && ln -s {MISTER_MNT}/themes/{theme} {es}/themes/{theme}",
        data=settings)
    mister_keyd()
    w, h = RESOLUTION
    mister_menu_core()
    ssh(f"MS_DIR={home} MS_BIN={MISTER_DIR}/misterstation "
        f"MS_ARGS='--video fbdev --renderer software --resolution {w} {h} --no-splash' "
        f"MISTERSTATION_PERF_LOG={home}/frames.tsv MISTERSTATION_PERF_TIMERS=1 "
        f"{MISTER_LAUNCHER} >/dev/null")
    started = time.time()
    pid = None
    shots, status, cpu = [], None, {}
    # ready: our screen size shown and a first frame drawn
    while time.time() - started < MISTER_STARTUP:
        r = ssh(f"head -n1 /tmp/misterstation.pid; cut -d' ' -f3,4 "
                f"/sys/module/MiSTer_fb/parameters/mode; grep -c '^[0-9]' {home}/frames.tsv",
                check=False).decode().split()
        if len(r) >= 4 and r[1:3] == [str(w), str(h)] and int(r[3]) > 0:
            pid = r[0]
            break
        if r and not ssh(f"[ -d /proc/{r[0]} ] && echo y", check=False).strip():
            status = "exited"
            break
        time.sleep(2)
    if pid:
        board("mark", tmp, "ready")
        # the first screen after its loading
        board("idle", pid, str(STARTUP_WAIT), "120")
        for kind, arg in steps_of(style) + timing_steps(style):
            if not ssh(f"[ -d /proc/{pid} ] && echo y", check=False).strip():
                status = "exited"
                break
            mister_menu_core()
            if kind == "key":
                board("key", tmp, arg)
                time.sleep(KEY_GAP)
            elif kind == "hold":
                board("mark", tmp, f"phase:{arg[0]}")
                board("key", tmp, arg[1], str(HOLD))
                board("idle", pid, "0.5", "10")
                board("mark", tmp, f"end:{arg[0]}")
            elif kind == "shot":
                board("idle", pid, str(SETTLE), "15")
                board("mark", tmp, f"shot:{arg}")
                fb_png(ssh(f"python3 {MISTER_DIR}/mister_board.py shot"), out / f"{arg}.png")
                # the compositor's table and status at the capture (the
                # official menu: a stale or empty block)
                (out / f"{arg}.desc.json").write_text(board("desc"))
                shots.append(arg)
                if arg.startswith(("gamelist", "system")):
                    if WEBCAM:
                        webcam(out / f"{arg}-cam.jpg")
                    if CPU_SECONDS:
                        cpu[arg] = float(board("cpu", pid, str(CPU_SECONDS)))
                        # the core's frame and applied sequence moved on?
                        (out / f"{arg}.desc-after.json").write_text(board("desc"))
    elif status is None:
        status = "not ready"
    mister_stop()
    if status is None:
        status = 0
    for name in ("es_log.txt",):
        data = ssh(f"cat {es}/{name}", check=False)
        if data:
            (out / name).write_bytes(data)
    for remote, local in ((f"{home}/frames.tsv", "frames.tsv"), (f"{tmp}/marks", "marks.tsv"),
                          ("/tmp/misterstation.log", "stdout.txt")):
        (out / local).write_bytes(ssh(f"cat {remote}", check=False))
    (out / "run.json").write_text(json.dumps({"theme": theme, "app": "ms", "style": style,
                                              "status": status, "shots": shots,
                                              "resolution": [w, h], "cpu": cpu}))
    print(f"{theme} mister-{style}: status {status}, shots {' '.join(shots)}", flush=True)


# SWEEP_WEBCAM=DEVICE: a picture of the TV (a webcam facing it, V4L2,
# MJPEG 1920x1080) after each game list and system view capture, into
# <screen>-cam.jpg: the composed picture, which the framebuffer does not
# hold when the menu core composes a video
WEBCAM = os.environ.get("SWEEP_WEBCAM")
# SWEEP_CPU=SECONDS: the program's CPU time (every thread) over SECONDS
# after each game list and system view capture, in run.json's "cpu"
CPU_SECONDS = float(os.environ.get("SWEEP_CPU", "0"))


def webcam(path):
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "v4l2", "-input_format", "mjpeg",
                    "-video_size", "1920x1080", "-i", WEBCAM, "-vf", "select=gte(n\\,15)",
                    "-frames:v", "1", str(path)], check=False, timeout=60)


def timing_steps(style):
    """After the screens: Down held on a game list (the basic run's: the
    system's after Right held on the system view)."""
    if style == "basic":
        return [("hold", ("carousel", "Right")), ("key", "Return"),
                ("hold", ("list", "Down"))]
    return [("hold", ("list", "Down"))]


def read_frames(path):
    """The frame log's presented frames: dicts of the columns."""
    if not path.exists():
        return []
    cols, rows = None, []
    for line in path.read_text().splitlines():
        if line.startswith("# columns "):
            cols = line[len("# columns "):].split()
        elif line and line[0].isdigit() and cols:
            v = [int(x or 0) for x in line.split("\t")]
            row = dict(zip(cols, v))
            if row.get("presented_px", 0) > 0:
                rows.append(row)
    return rows


def read_marks(path):
    marks = []
    if path.exists():
        for line in path.read_text().splitlines():
            t, _, name = line.partition("\t")
            marks.append((int(t), name))
    return marks


def phase_stats(frames, t0, t1):
    """Frames presented in [t0, t1): count, per second (from the first to
    the last), render time (frame minus the wait for the vertical blank:
    p50, max) and process CPU time per frame (p50), in milliseconds."""
    sel = [f for f in frames if t0 <= f["t_us"] < t1]
    if not sel:
        return None
    render = sorted((f.get("frame_us", 0) - f.get("vsync_us", 0)) / 1000 for f in sel)
    cpu = sorted(f["proc_cpu_us"] / 1000 for f in sel)
    span = (sel[-1]["t_us"] - sel[0]["t_us"]) / 1e6
    return {"frames": len(sel), "fps": round((len(sel) - 1) / span, 1) if span > 0 else None,
            "render_p50": round(render[len(render) // 2], 1), "render_max": round(render[-1], 1),
            "cpu_p50": round(cpu[len(cpu) // 2], 1)}


def run_timings(run):
    """Per screen: the frames from the action showing it (the first
    screen: from the start, loading included) to its capture; per held
    key: the frames while it is held (scrolling) and until the screen is
    still."""
    frames = read_frames(run / "frames.tsv")
    marks = read_marks(run / "marks.tsv")
    res = {}
    prev = 0
    for i, (t, name) in enumerate(marks):
        if name.startswith("shot:"):
            if prev is not None:
                res[name[5:]] = phase_stats(frames, prev, t)
        elif name.startswith("phase:"):
            end = next((u for u, n in marks[i:] if n == f"end:{name[6:]}"), None)
            if end:
                res[name[6:]] = phase_stats(frames, t, end)
        if name.startswith("key:"):
            prev = t
    return res


def cmd_mister_report(_args):
    """runs-mister against the PC pass: per screen the pixels differing
    from PC MiSTerStation (exactly), from the reference (by more than 2 %
    above the help bar, as the PC tables), and the timings."""
    pc = OUT / os.environ.get("SWEEP_PC_RUNS", "runs")
    w, h = RESOLUTION
    help_top = round(h * 670 / 720)
    summary = {}
    lines = ["# Theme sweep, MiSTer pass", "",
             "vs PC: pixels differing from PC MiSTerStation's screen (exact); vs ref: pixels "
             "differing by more than 5 levels from the reference's above the help bar; render: "
             "p50 / max ms per frame (without the vertical blank wait); scroll: frames per "
             "second while the key is held.", "",
             "| Theme | Run | Screen | vs PC | vs ref | frames | render p50 / max | cpu p50 |",
             "|---|---|---|---|---|---|---|---|"]
    for name, dialect, _, _ in THEMES:
        d = RUNS / name
        if not d.exists():
            continue
        ref = "es" if dialect == "retropie" else "bato"
        res = summary.setdefault(name, {"dialect": dialect, "runs": {}})
        for run in sorted(d.iterdir()):
            if not (run / "run.json").exists():
                continue
            meta = json.loads((run / "run.json").read_text())
            style = meta["style"]
            timings = run_timings(run)
            rr = res["runs"][style] = {"status": meta["status"], "screens": {},
                                       "timings": timings}
            text = (run / "stdout.txt").read_text(errors="replace") \
                if (run / "stdout.txt").exists() else ""
            if "panicked" in text:
                rr["status"] = f"PANIC {meta['status']}"
            for shot in meta["shots"]:
                mine = run / f"{shot}.png"
                vs_pc = vs_ref = None
                other = pc / name / f"ms-{style}" / f"{shot}.png"
                if other.exists() and RESOLUTION == (1280, 720):
                    vs_pc = pixel_diff(other, mine, run / f"{shot}-diff-pc.png", levels=0)
                    subprocess.run(["convert", str(other), str(mine), "+append", "-resize", "50%",
                                    str(run / f"{shot}-pair-pc.png")], check=False)
                refshot = pc / name / f"{ref}-{style}" / f"{shot}.png"
                if refshot.exists() and RESOLUTION == (1280, 720):
                    vs_ref = pixel_diff(refshot, mine, levels=5, rows=help_top)
                rr["screens"][shot] = {"vs_pc": vs_pc, "vs_ref": vs_ref}
            for key, t in list(rr["screens"].items()) + [(k, None) for k in timings
                                                        if k not in rr["screens"]]:
                st = timings.get(key)
                sc = rr["screens"].get(key, {})
                lines.append(
                    f"| {name} | {style} | {key} | {fmt(sc.get('vs_pc'))} | "
                    f"{fmt(sc.get('vs_ref'))} | "
                    + (f"{st['frames']} ({st['fps']}/s) | {st['render_p50']} / "
                       f"{st['render_max']} | {st['cpu_p50']} |" if st else "| | |"))
            if rr["status"] not in (0, None):
                lines.append(f"| {name} | {style} | status {rr['status']} | | | | | |")
    base = OUT / RUNS.name.replace("runs", "summary")
    base.with_suffix(".json").write_text(json.dumps(summary, indent=1))
    base.with_suffix(".md").write_text("\n".join(lines) + "\n")
    print(base.with_suffix(".md"))


def video_rect(desc):
    """The video layer's rectangle in framebuffer pixels (x0, y0, x1, y1)
    from a capture's descriptor dump, or None when the layer is off: the
    output rectangle mapped back through Main's window (the largest
    integer scale fitting both ways, centred)."""
    if not desc or desc["status"]["magic"] != "5354534d":
        return None
    v = desc["desc"]["video"]
    if not (desc["desc"]["flags"] & 1 and v["en"]):
        return None
    (ow, oh), (fw, fh) = desc["status"]["out"], desc["status"]["lfb"]
    if not (ow and oh and fw and fh):
        return None
    k = 1
    while fw * (k + 1) <= ow and fh * (k + 1) <= oh:
        k += 1
    wx, wy = (ow - fw * k) // 2, (oh - fh * k) // 2
    (x, y), (w, h) = v["dst_pos"], v["dst_size"]
    return ((x - wx) / k, (y - wy) / k, (x + w - wx) / k, (y + h - wy) / k)


def load_desc(path):
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError):
        return None


def screen_diff(a, b, rect=None, diff=None):
    """Exact comparison of two captures: differing pixels, those outside
    `rect` (grown by 2 pixels), their bounding box; with `diff`, an image
    of them (red over `b` faded, the rectangle in blue)."""
    import numpy as np
    wa, ha, da = rgb(a)
    wb, hb, db = rgb(b)
    if (wa, ha) != (wb, hb):
        return None
    pa = np.frombuffer(da, np.uint8).reshape(ha, wa, 3)
    pb = np.frombuffer(db, np.uint8).reshape(hb, wb, 3)
    mask = (pa != pb).any(axis=2)
    outside = mask.copy()
    if rect:
        x0, y0, x1, y1 = (int(rect[0]) - 2, int(rect[1]) - 2, int(rect[2] + 0.999) + 2,
                          int(rect[3] + 0.999) + 2)
        outside[max(0, y0):max(0, y1), max(0, x0):max(0, x1)] = False
    res = {"all": int(mask.sum()), "outside": int(outside.sum()), "bbox": None}
    if mask.any():
        ys, xs = np.nonzero(mask)
        res["bbox"] = [int(xs.min()), int(ys.min()), int(xs.max()) + 1, int(ys.max()) + 1]
    if diff:
        out = (128 + pb // 2).astype(np.uint8)
        out[mask] = (255, 0, 0)
        if rect:
            x0, y0 = max(0, int(rect[0])), max(0, int(rect[1]))
            x1, y1 = min(wa, int(rect[2])) - 1, min(ha, int(rect[3])) - 1
            out[y0:y1 + 1, [x0, x1]] = (0, 0, 255)
            out[[y0, y1], x0:x1 + 1] = (0, 0, 255)
        subprocess.run(["convert", "-size", f"{wa}x{ha}", "-depth", "8", "rgb:-",
                        f"png:{diff}"], input=out.tobytes(), check=True)
    return res


def cmd_mister_compare(_args):
    """The core pass (RUNS, SWEEP_RUNS) against the official menu pass
    ($SWEEP_BASE_RUNS) of the same binary and home: per screen the pixels
    differing (exactly), those outside the video layer's rectangle, the
    video layer and the core's status at the capture; per screen and held
    key the frame timings of both; the CPU over SWEEP_CPU seconds."""
    base = OUT / os.environ.get("SWEEP_BASE_RUNS", "runs-mister-video")
    summary = {}
    lines = [f"# Theme sweep, core pass ({RUNS.name}) against the official menu ({base.name})",
             "", "diff: pixels differing from the official menu's capture (exactly); outside: "
             "of them, outside the video layer's rectangle (2 pixels around); video: the layer "
             "in framebuffer pixels (x0,y0-x1,y1) or off; tables / frames, underruns: "
             "tables the core applied, frames it showed and lines it showed black over the CPU "
             "measure; render: frames presented: "
             "p50 / max ms per frame (official -> core); cpu: process CPU % of one core over the measure (official "
             "-> core).", "",
             "| Theme | Run | Screen | diff | outside | bbox | video | tables / frames "
             "| underruns | render | cpu |",
             "|---|---|---|---|---|---|---|---|---|---|---|"]
    for name, _, _, _ in THEMES:
        d = RUNS / name
        if not d.exists():
            continue
        res = summary.setdefault(name, {})
        for run in sorted(d.iterdir()):
            if not (run / "run.json").exists():
                continue
            meta = json.loads((run / "run.json").read_text())
            other = base / name / run.name
            ometa = json.loads((other / "run.json").read_text()) \
                if (other / "run.json").exists() else {}
            t_core, t_off = run_timings(run), run_timings(other) if ometa else {}
            rr = res[meta["style"]] = {"status": meta["status"], "screens": {}}
            keys = list(meta["shots"]) + [k for k in t_core if k not in meta["shots"]]
            for shot in keys:
                desc = load_desc(run / f"{shot}.desc.json")
                rect = video_rect(desc)
                sc = {"video": rect, "timing": [t_off.get(shot), t_core.get(shot)],
                      "cpu": [ometa.get("cpu", {}).get(shot), meta.get("cpu", {}).get(shot)]}
                if desc:
                    sc["state"] = desc["status"]["state"]
                after = load_desc(run / f"{shot}.desc-after.json")
                if desc and after:
                    # tables applied and frames shown over the CPU measure
                    st0, st1 = desc["status"], after["status"]
                    sc["tables"] = [(st1["applied_seq"] - st0["applied_seq"]) // 2,
                                    st1["frame"] - st0["frame"]]
                    sc["underruns"] = st1["underruns"] - st0["underruns"]
                if shot in meta["shots"] and (other / f"{shot}.png").exists():
                    sc["diff"] = screen_diff(other / f"{shot}.png", run / f"{shot}.png", rect,
                                             run / f"{shot}-diff-official.png")
                rr["screens"][shot] = sc
                df = sc.get("diff") or {}
                vid = ("off" if rect is None else
                       "{:.0f},{:.0f}-{:.0f},{:.0f}".format(*rect)) if desc else ""
                tm = " -> ".join(f"{t['frames']}: {t['render_p50']} / {t['render_max']}"
                                 if t else "-" for t in sc["timing"])
                cpu = " -> ".join("-" if c is None else f"{c}" for c in sc["cpu"])
                lines.append(f"| {name} | {meta['style']} | {shot} | {fmt(df.get('all'))} | "
                             f"{fmt(df.get('outside'))} | {df.get('bbox') or ''} | {vid} | "
                             f"{'/'.join(map(str, sc.get('tables', [])))} | "
                             f"{sc.get('underruns', '')} | {tm} | {cpu} |")
    out = OUT / RUNS.name.replace("runs", "summary")
    out.with_suffix(".json").write_text(json.dumps(summary, indent=1))
    out.with_suffix(".md").write_text("\n".join(lines) + "\n")
    print(out.with_suffix(".md"))


def fmt(v):
    return "n/a" if v is None else f"{v:,}"

# ---------------------------------------------------------------------------
# Report


def rgb(path):
    """(width, height, RGB bytes) of an image."""
    w, h = (int(v) for v in subprocess.run(
        ["identify", "-format", "%w %h", str(path)], capture_output=True, text=True,
        check=True).stdout.split())
    data = subprocess.run(["convert", str(path), "-alpha", "off", "-depth", "8", "rgb:-"],
                          capture_output=True, check=True).stdout
    return w, h, data


def pixel_diff(a, b, diff=None, levels=5, rows=None):
    """The pixels of `a` and `b` whose largest channel difference exceeds
    `levels` (0: every differing pixel), in their first `rows` rows; with
    `diff`, an image of them (red over `b` faded). None when the sizes
    differ. (ImageMagick 7.1.2's `compare -metric AE` no longer counts
    pixels: it reports fractions of a pixel, smaller than the count.)"""
    wa, ha, da = rgb(a)
    wb, hb, db = rgb(b)
    if (wa, ha) != (wb, hb):
        return None
    stride = wa * 3
    count = 0
    marks = bytearray(wa * ha) if diff else None
    for y in range(min(ha, rows or ha)):
        ra = da[y * stride:(y + 1) * stride]
        rb = db[y * stride:(y + 1) * stride]
        if ra == rb:
            continue
        for x in range(wa):
            i = x * 3
            if (abs(ra[i] - rb[i]) > levels or abs(ra[i + 1] - rb[i + 1]) > levels
                    or abs(ra[i + 2] - rb[i + 2]) > levels):
                count += 1
                if marks is not None:
                    marks[y * wa + x] = 255
    if diff:
        faded = bytes(128 + c // 2 for c in db)
        out = bytearray(faded)
        for i, m in enumerate(marks):
            if m:
                out[i * 3:i * 3 + 3] = b"\xff\x00\x00"
        subprocess.run(["convert", "-size", f"{wa}x{ha}", "-depth", "8", "rgb:-",
                        f"png:{diff}"], input=bytes(out), check=True)
    return count


def ae(a, b, diff):
    """Pixels differing by more than 5 levels (the 2 % fuzz of the
    tables)."""
    return pixel_diff(a, b, diff, levels=5)


LOG_LEVELS = re.compile(r"\b(ERROR|WARNING|Warning|Error|lvlError|lvlWarning)\b|lvl[01]:")


def log_issues(path):
    """Distinct warning and error lines of a log (timestamps stripped)."""
    if not path.exists():
        return []
    seen = []
    for line in path.read_text(errors="replace").splitlines():
        if LOG_LEVELS.search(line):
            text = re.sub(r"^.*?(ERROR|WARNING|Warning|Error|lvl\d:)", "", line).strip()
            # the run's home, then the sweep's folder
            text = re.sub(r"\S*/sweep-home-[^/\s\"]+", "~", text)
            text = text.replace(str(OUT) + "/", "")
            if text not in seen:
                seen.append(text)
    return seen


# Messages of the headless environment (no sound card, no VSync)
ENV_NOISE = re.compile(r"VolumeControl::init|Tried to enable vsync")


def frame_outliers(path, limit_us=50_000):
    """Presented frames (after the first second) whose thread CPU time
    exceeds `limit_us`: (count, max ms)."""
    frames = read_frames(path)
    if not frames:
        return None
    t0 = frames[0]["t_us"]
    late = [f["thread_cpu_us"] for f in frames
            if f["t_us"] - t0 > 1_000_000 and f.get("frames", 1) == 1]
    big = [c for c in late if c > limit_us]
    return {"frames": len(late), "over_50ms": len(big),
            "max_ms": round(max(late) / 1000, 1) if late else None}


def cmd_report(_args):
    summary = {}
    lines = ["# Theme sweep", "",
             ("AE: the pixels of MiSTerStation's screen differing by more than 5 levels "
             "from the reference program's (ES for RetroPie themes, Batocera's ES for Batocera "
             "themes)."), ""]
    for name, dialect, _, _ in THEMES:
        d = RUNS / name
        if not d.exists():
            continue
        ref = "es" if dialect == "retropie" else "bato"
        res = {"dialect": dialect, "screens": {}, "logs": {}, "status": {}, "perf": {}}
        for run in sorted(d.iterdir()):
            if not (run / "run.json").exists():
                continue
            meta = json.loads((run / "run.json").read_text())
            res["status"][run.name] = meta["status"]
            res["logs"][run.name] = log_issues(run / "es_log.txt")
            if meta["app"] == "ms":
                res["perf"][run.name] = frame_outliers(run / "frames.tsv")
                text = (run / "stdout.txt").read_text(errors="replace")
                if "panicked" in text:
                    res["status"][run.name] = f"PANIC {meta['status']}"
                for shot in meta["shots"]:
                    other = d / f"{ref}-{meta['style']}" / f"{shot}.png"
                    if other.exists():
                        diff = run / f"{shot}-diff.png"
                        res["screens"][shot] = ae(other, run / f"{shot}.png", diff)
                        # reference | MiSTerStation, half size, to review
                        subprocess.run(["convert", str(other), str(run / f"{shot}.png"),
                                        "+append", "-resize", "50%",
                                        str(run / f"{shot}-pair.png")], check=False)
                    else:
                        res["screens"].setdefault(shot, None)
        summary[name] = res
        lines.append(f"## {name} ({dialect})")
        lines.append("")
        lines.append("| Screen | AE |")
        lines.append("|---|---|")
        for shot, v in res["screens"].items():
            lines.append(f"| {shot} | {v if v is not None else 'n/a'} |")
        lines.append("")
        for run, st in res["status"].items():
            if st not in (0, None):
                lines.append(f"* {run}: exit status {st}")
        for run, perf in res["perf"].items():
            if perf and perf["over_50ms"]:
                lines.append(f"* {run}: {perf['over_50ms']} frames over 50 ms "
                             f"(max {perf['max_ms']} ms)")
        # log lines of one program only (theme warnings both print are
        # not listed)
        by_app = {}
        for run, issues in res["logs"].items():
            app = run.split("-")[0]
            for issue in issues:
                if not ENV_NOISE.search(issue) and issue not in by_app.setdefault(app, []):
                    by_app[app].append(issue)
        for app, issues in by_app.items():
            others = {i for a, v in by_app.items() if a != app for i in v}
            only = [i for i in issues if i not in others]
            res.setdefault("log_only", {})[app] = only
            for issue in only[:20]:
                lines.append(f"* {app} only, log: `{issue[:220]}`")
            if len(only) > 20:
                lines.append(f"* {app} only, log: ... {len(only) - 20} more")
        lines.append("")
    # summary.{md,json}, or summary-gpuN with SWEEP_GPU
    base = OUT / RUNS.name.replace("runs", "summary")
    base.with_suffix(".json").write_text(json.dumps(summary, indent=1))
    base.with_suffix(".md").write_text("\n".join(lines) + "\n")
    print(base.with_suffix(".md"))


def main():
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("list")
    f = sub.add_parser("fetch")
    f.add_argument("themes", nargs="*")
    r = sub.add_parser("run")
    r.add_argument("--apps", default="ms,es,bato")
    r.add_argument("--jobs", type=int, default=4)
    r.add_argument("themes", nargs="*")
    sub.add_parser("report")
    sub.add_parser("clean")
    p = sub.add_parser("mister-push")
    p.add_argument("themes", nargs="*")
    sub.add_parser("mister-report")
    sub.add_parser("mister-clean")
    sub.add_parser("mister-core-load")
    sub.add_parser("mister-core-unload")
    sub.add_parser("mister-compare")
    args = ap.parse_args()
    if args.cmd == "list":
        for name, dialect, repo, commit in THEMES:
            print(f"{name:20} {dialect:9} {repo}@{commit[:9]}")
    elif args.cmd == "fetch":
        for name in args.themes or [t[0] for t in THEMES]:
            fetch(name)
            if VIDEOS:
                fetch_videos(name)
    elif args.cmd == "run":
        cmd_run(args)
    elif args.cmd == "report":
        cmd_report(args)
    elif args.cmd == "clean":
        shutil.rmtree(OUT, ignore_errors=True)
    elif args.cmd.startswith("mister-"):
        if not MISTER:
            raise SystemExit("SWEEP_MISTER names the board (ssh host)")
        {"mister-push": cmd_mister_push, "mister-report": cmd_mister_report,
         "mister-clean": cmd_mister_clean, "mister-core-load": cmd_mister_core_load,
         "mister-core-unload": cmd_mister_core_unload,
         "mister-compare": cmd_mister_compare}[args.cmd](args)


if __name__ == "__main__":
    sys.exit(main())
