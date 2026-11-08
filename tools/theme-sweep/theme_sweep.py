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
SWEEP_STARTUP sets the seconds waited before the first action (8);
SWEEP_SETTINGS="Key=value,..." adds settings to every run (true / false
are booleans), SWEEP_RUNS names the runs folder (runs, runs-gpuN).

Per run it keeps the screenshots, the program's es_log.txt, its output,
its exit status and (MiSTerStation built with `perf-stats`) the frame log.
`report` compares each MiSTerStation screen with the reference's (AE with
a 2% fuzz, a diff image and a side-by-side image), lists the log lines of
one program only, abnormal exits and panics, and MiSTerStation's frames
above 50 ms of CPU after its first second.

Needs: xvfb (Xvfb), xdotool, x11-apps (xwd), imagemagick (convert,
compare), git, and for SWEEP_GPU a C compiler and libsdl2-dev.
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
RESOLUTION = (1280, 720)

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


def gen_home():
    """target/theme-sweep/home: generated once (in a folder of its own,
    renamed when complete: sweeps may run side by side)."""
    final = OUT / "home"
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
            out += ["\t<game>", f"\t\t<path>./{rom}</path>", f"\t\t<name>{title}</name>",
                    f"\t\t<desc>{DESC * (1 + i % 3)}</desc>",
                    f"\t\t<image>./media/{i:02d}-image.png</image>",
                    f"\t\t<thumbnail>./media/{i:02d}-thumb.png</thumbnail>",
                    f"\t\t<marquee>./media/{i:02d}-marquee.png</marquee>",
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
    set_settings(home / ".emulationstation" / "es_settings.cfg", settings)
    if dialect == "batocera":
        # START on F1: Batocera's ES reloads everything on F5, whatever
        # input it is mapped to (MiSTerStation leaves a mapped F5 to its
        # input)
        cfg = home / ".emulationstation" / "es_input.cfg"
        cfg.write_text(cfg.read_text().replace(f'id="{SDLK_F5}"', f'id="{SDLK_F1}"'))
    return home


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
RUNS = OUT / os.environ.get("SWEEP_RUNS", f"runs-gpu{GPU}" if GPU else "runs")


def run_one(theme, dialect, app, style):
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
                if not b.exists():
                    raise SystemExit(f"missing {b}")
                jobs.append((name, dialect, app, style))
    gen_home()
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for f in [pool.submit(run_one, *j) for j in jobs]:
            f.result()

# ---------------------------------------------------------------------------
# Report


def ae(a, b, diff):
    r = subprocess.run(["compare", "-metric", "AE", "-fuzz", "2%", "-highlight-color", "red",
                        str(a), str(b), str(diff)], capture_output=True, text=True)
    m = re.match(r"\s*([0-9.e+]+)", r.stderr)
    return round(float(m.group(1))) if m else None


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
    """Frames (after the first second) whose thread CPU time exceeds
    `limit_us`: (count, max ms)."""
    if not path.exists():
        return None
    rows = []
    for line in path.read_text().splitlines():
        if line and line[0].isdigit():
            f = line.split("\t")
            rows.append((int(f[0]), int(f[1]), int(f[-1] or 1)))
    if not rows:
        return None
    t0 = rows[0][0]
    late = [cpu for t, cpu, n in rows if t - t0 > 1_000_000 and n == 1]
    big = [c for c in late if c > limit_us]
    return {"frames": len(late), "over_50ms": len(big),
            "max_ms": round(max(late) / 1000, 1) if late else None}


def cmd_report(_args):
    summary = {}
    lines = ["# Theme sweep", "",
             ("AE: ImageMagick `compare -metric AE -fuzz 2%` of MiSTerStation's screen with "
             "the reference program's (ES for RetroPie themes, Batocera's ES for Batocera "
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
    args = ap.parse_args()
    if args.cmd == "list":
        for name, dialect, repo, commit in THEMES:
            print(f"{name:20} {dialect:9} {repo}@{commit[:9]}")
    elif args.cmd == "fetch":
        for name in args.themes or [t[0] for t in THEMES]:
            fetch(name)
    elif args.cmd == "run":
        cmd_run(args)
    elif args.cmd == "report":
        cmd_report(args)
    elif args.cmd == "clean":
        shutil.rmtree(OUT, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
