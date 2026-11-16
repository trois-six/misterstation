#!/usr/bin/env python3
"""Per-screen measurement harness for MiSTerStation and the reference ES.

Runs scripted scenarios (cold start, carousel and game list scrolling, menus,
dialogs, screensavers, idle, a large collection) headless under Xvfb, with
the same keys for MiSTerStation and the reference EmulationStation, and
collects per scenario and per phase: wall and CPU time, frames, per-frame
allocations and CPU, pixels drawn, RSS, I/O counters, file system syscalls
(strace), heap profile (heaptrack) and instruction counts (callgrind).

Usage (see docs/research/performance-baseline.md):

  profile_screens.py run [--app ms|es|both] [--tool stats|strace|heaptrack|callgrind|all]
                 [--label NAME] [--ms-bin PATH] [--scale K] [--media-size WxH]
                 [--set KEY=VALUE ...] [SCENARIO|all ...]
                 (--set KEY=str:VALUE: a string setting, e.g. FullScreenMenu=str:true)
  profile_screens.py summary LABEL            # writes target/profile/LABEL/summary.{md,json}
  profile_screens.py diff LABEL_BEFORE LABEL_AFTER [--app ms]
  profile_screens.py list                      # scenarios
  profile_screens.py homes                     # (re)generates the media and large homes

Needs: xvfb (Xvfb), xdotool, x11-apps (xwd), imagemagick (convert), strace,
heaptrack, valgrind, a C compiler (the reference ES frame shim). MiSTerStation
must be built with the `perf-stats` feature (scripts/profile-screens.sh does
it: `cargo build --profile profiling --features perf-stats`).
"""

import argparse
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
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "target" / "profile"
FIXTURE_HOME = ROOT / "tools" / "es-reference" / "fixtures" / "home"
ES_REF = Path(os.environ.get("ES_REFERENCE_DIR", ROOT / "target" / "es-reference"))
ES_BIN = ES_REF / "src" / "emulationstation"
THEMES = ES_REF / "themes"
MS_BIN_DEFAULT = ROOT / "target" / "profiling" / "misterstation"
# Batocera's carbon (a `batocera` dialect theme: one root file, 135 XML
# files), fetched on first use into target/profile/themes (XML files and
# fonts only: its images are not needed to measure the theme data)
BATOCERA_CARBON = ("https://github.com/fabricecaruso/es-theme-carbon",
                   "b921e1734d88d6bc7b9e8cb97dd8f8b91ba2058a")
RESOLUTION = tuple(int(v) for v in os.environ.get("PROFILE_RES", "1280x720").split("x"))
HOMES_VERSION = "3"
# Size of the generated game images (`--media-size`): 320x240 by default;
# real scraped media is 640-1000 px wide.
MEDIA_SIZE = (320, 240)
# Extra settings of every run (`--set KEY=VALUE`).
EXTRA_SETTINGS = {}

# ---------------------------------------------------------------------------
# Scenarios
#
# Steps: ("mark", phase) starts a phase (ends the previous one),
# ("wait", s), ("key", name[, count[, gap]]), ("hold", name, s),
# ("shot", name). Key names are xdotool's; the fixture's es_input.cfg maps
# Return = a, BackSpace = b, F5 = start, space = select, Page_Up/Page_Down
# = shoulders, arrows = d-pad. Every scenario starts with the phases
# "startup" (launch to first frame) and "settle" (2 s), and ends with
# "end" (screenshot, SIGTERM, exit).
#
# "apps": where the scenario runs. "ms_steps"/"es_steps" override "steps"
# per application (their menus differ by the Batocera entries).


def menu_walk(entries, open_wait=1.5):
    """Opens and closes each main menu entry in turn (the walk starts on the
    first entry; entries listed as None are skipped with Down)."""
    steps = [("key", "F5"), ("wait", 1.5), ("mark", "menu-idle"), ("wait", 3)]
    for i, name in enumerate(entries):
        if name is not None:
            steps += [
                ("mark", f"open-{name}"),
                ("key", "Return"),
                ("wait", open_wait),
                ("shot", f"menu-{i:02d}-{name}"),
                ("key", "Down", 3, 0.3),
                ("wait", 0.5),
                ("key", "BackSpace"),
                ("wait", 1.0),
            ]
        steps += [("key", "Down"), ("wait", 0.3)]
    steps += [("mark", "close"), ("key", "BackSpace"), ("wait", 1.5)]
    return steps


# Top-level entries of the main menu in full UI mode with the fixture's
# settings (in order; None = entry whose action is not a submenu or is not
# safe to open: a launcher, a quit dialog is covered by "dialogs").
ES_MENU = [
    "scraper", "sound", "ui", "game-collections", "other",
    "configure-input", None,  # QUIT
]
MS_MENU = [
    "scraper", "sound", "ui", "game-settings", "game-collections", "other",
    "configure-input", "controller-settings",
    None,  # UPDATES & DOWNLOADS (fetches the theme list from the network)
    None,  # QUIT
]

def metadata_steps(app):
    """Game list, OPTIONS (select) opened and closed, the metadata editor
    (ES: OPTIONS > EDIT THIS GAME'S METADATA; MiSTerStation, like
    Batocera: the game menu, A held, > EDIT THIS GAME'S METADATA), the NAME
    text entry, then back out."""
    if app == "es":
        open_editor = [("key", "space"), ("wait", 1.5), ("key", "Down", 3, 0.3)]
    else:
        open_editor = [("hold", "Return", 1.5), ("wait", 1.5), ("key", "Down", 6, 0.3)]
    return [
        ("key", "Return"), ("wait", 2.5),
        ("mark", "options"), ("key", "space"), ("wait", 1.5), ("shot", "options"),
        ("key", "BackSpace"), ("wait", 1),
        ("mark", "editor"), *open_editor, ("wait", 0.3), ("key", "Return"),
        ("wait", 2), ("shot", "editor"),
        ("mark", "editor-idle"), ("wait", 3),
        ("mark", "editor-scroll"), ("key", "Down", 8, 0.3), ("key", "Up", 8, 0.3),
        ("mark", "text-entry"), ("key", "Return"), ("wait", 1.5), ("shot", "keyboard"),
        ("key", "Right", 5, 0.3), ("wait", 1),
        ("mark", "close"), ("key", "BackSpace"), ("wait", 1), ("key", "BackSpace"),
        ("wait", 1), ("key", "BackSpace"), ("wait", 1.5),
    ]


# SYSTEM SETTINGS entries in MiSTer mode (None: not opened, they reach the
# host: BLUETOOTH talks to the host's BlueZ, UPDATES downloads).
MISTER_ENTRIES = [
    "information", "network", None, "controllers", "services", "security", "storage",
    "video-audio", "date-time", None,
]

GAMELIST_STEPS = [
    ("key", "Return"), ("wait", 2.5),
    ("mark", "list-idle"), ("wait", 3),
    ("mark", "list-steps"), ("key", "Down", 10, 0.25), ("wait", 1),
    ("mark", "list-hold"), ("hold", "Down", 4), ("wait", 1),
    ("mark", "list-pages"), ("key", "Page_Down", 4, 0.4), ("wait", 1),
    ("shot", "list"),
    ("mark", "list-back"), ("key", "BackSpace"), ("wait", 2),
]

# The `<shader>` of the generated `video-*` themes' `md_video`.
VIDEO_SHADERS = {
    "plain": "",
    "shadow": "<shader><path>:/shaders/shadow.glsl</path></shader>",
    "scanlines": "<shader><path>:/shaders/scanlines.glsl</path></shader>",
    "border": "<shader><path>:/shaders/border.glsl</path><borderSize>6</borderSize>"
              "<borderColor>FFFFFFFF</borderColor><innerShadowSize>8</innerShadowSize>"
              "<innerShadowColor>00000080</innerShadowColor></shader>",
}


SCENARIOS = {
    "startup": {
        "desc": "Cold start to the system view (fixture home: 2 systems, 5 games), then 3 s idle",
        "home": "fixture",
        "steps": [("mark", "idle"), ("wait", 3)],
    },
    "idle": {
        "desc": "System view, nothing moving, 10 s",
        "home": "media",
        "steps": [("wait", 2), ("mark", "idle"), ("wait", 10)],
    },
    "system-scroll": {
        "desc": "System carousel: 10 single steps, then held right for 4 s",
        "home": "media",
        "steps": [
            ("mark", "steps"), ("key", "Right", 10, 0.4), ("wait", 1),
            ("mark", "hold"), ("hold", "Right", 4), ("wait", 1),
            ("mark", "after"), ("wait", 2),
        ],
    },
    "gamelist-basic": {
        "desc": "Basic game list (200 games): enter, idle, steps, held down, pages, back",
        "home": "media",
        "settings": {"GamelistViewStyle": "basic"},
        "steps": GAMELIST_STEPS,
    },
    "gamelist-detailed": {
        "desc": "Detailed game list (200 games with images and metadata)",
        "home": "media",
        "settings": {"GamelistViewStyle": "detailed"},
        "steps": GAMELIST_STEPS,
    },
    "gamelist-video": {
        "desc": "Video game list (snapshots, no video files)",
        "home": "media",
        "settings": {"GamelistViewStyle": "video"},
        "steps": GAMELIST_STEPS,
    },
    "gamelist-grid": {
        "desc": "Grid game list (200 games with images)",
        "home": "media",
        "settings": {"GamelistViewStyle": "grid"},
        "steps": GAMELIST_STEPS,
    },
    "menu": {
        "desc": "Main menu: open, then each top-level submenu opened, scrolled and closed",
        "home": "fixture",
        "ms_steps": menu_walk(MS_MENU),
        "es_steps": menu_walk(ES_MENU),
    },
    "metadata-editor": {
        "desc": "Game list options (select), metadata editor, name text entry (on-screen keyboard)",
        "home": "media",
        "settings": {"GamelistViewStyle": "detailed"},
        "es_steps": metadata_steps("es"),
        "ms_steps": metadata_steps("ms"),
    },
    "launch": {
        "desc": "Game list, launch a game (`true %ROM%`), back to the list",
        "home": "media",
        "settings": {"GamelistViewStyle": "detailed"},
        "steps": [
            ("key", "Return"), ("wait", 2.5),
            ("mark", "launch"), ("key", "Return"), ("wait", 4), ("shot", "after-launch"),
            ("mark", "after"), ("wait", 3),
        ],
    },
    "dialogs": {
        "desc": "Message box: QUIT > QUIT EMULATIONSTATION confirmation, cancelled",
        "home": "fixture",
        "steps": [
            ("key", "F5"), ("wait", 1.5),
            ("mark", "quit-menu"), ("key", "Up"), ("wait", 0.3), ("key", "Return"),
            ("wait", 1.5), ("shot", "quit-menu"),
            ("mark", "msgbox"), ("key", "Up"), ("wait", 0.3), ("key", "Return"),
            ("wait", 1.5), ("shot", "msgbox"),
            ("mark", "msgbox-idle"), ("wait", 3),
            ("mark", "close"), ("key", "BackSpace"), ("wait", 1), ("key", "BackSpace"),
            ("wait", 1), ("key", "BackSpace"), ("wait", 1.5),
        ],
    },
    "screensaver-dim": {
        "desc": "Dim screensaver after 3 s, measured 10 s",
        "home": "media",
        "settings": {"ScreenSaverTime": 3000, "ScreenSaverBehavior": "dim"},
        "steps": [("wait", 5), ("mark", "screensaver"), ("wait", 10), ("shot", "saver")],
    },
    "screensaver-black": {
        "desc": "Black screensaver after 3 s, measured 10 s",
        "home": "media",
        "settings": {"ScreenSaverTime": 3000, "ScreenSaverBehavior": "black"},
        "steps": [("wait", 5), ("mark", "screensaver"), ("wait", 10), ("shot", "saver")],
    },
    "screensaver-slideshow": {
        "desc": "Slideshow screensaver (game images, 2 s per image) after 3 s, measured 12 s",
        "home": "media",
        "settings": {
            "ScreenSaverTime": 3000,
            "ScreenSaverBehavior": "slideshow",
            "ScreenSaverSwapMediaTimeout": 2000,
        },
        "steps": [("wait", 5), ("mark", "screensaver"), ("wait", 12), ("shot", "saver")],
    },
    "mister-menus": {
        "desc": "MiSTer mode (fake MiSTer_fb node and /media/fat in a bwrap sandbox): "
                "SYSTEM SETTINGS and its screens opened and closed",
        "home": "fixture",
        "apps": ["ms"],
        "mister": True,
        "steps": [
            ("key", "F5"), ("wait", 1.5), ("key", "Down", 9, 0.25), ("wait", 0.5),
            ("mark", "open-system-settings"), ("key", "Return"), ("wait", 2),
            ("shot", "system-settings"),
            ("mark", "system-idle"), ("wait", 3),
        ] + [
            step
            for i, name in enumerate(MISTER_ENTRIES)
            for step in (
                [("mark", f"open-{name}"), ("key", "Return"), ("wait", 2.5),
                 ("shot", f"mister-{i:02d}-{name}"), ("key", "BackSpace"), ("wait", 1.0)]
                if name else []
            ) + [("key", "Down"), ("wait", 0.3)]
        ] + [("mark", "close"), ("key", "BackSpace"), ("wait", 1), ("key", "BackSpace"),
             ("wait", 1.5)],
    },
    "huge-startup": {
        "desc": "Cold start with 30 systems of 667 games each (20,010 games, all with images), then 3 s idle",
        "home": "huge",
        "steps": [("mark", "idle"), ("wait", 3)],
    },
    "huge-idle": {
        "desc": "huge home: 30 s idle on the system view",
        "home": "huge",
        "steps": [("wait", 3), ("mark", "idle"), ("wait", 30)],
    },
    "huge-saver": {
        "desc": "huge home: dim screensaver after 3 s, measured 30 s",
        "home": "huge",
        "settings": {"ScreenSaverTime": 3000, "ScreenSaverBehavior": "dim"},
        "steps": [("wait", 5), ("mark", "screensaver"), ("wait", 30)],
    },
    "large-startup": {
        "desc": "Cold start with 30 systems (one of 5,000 games, 29 of 100), then 3 s idle",
        "home": "large",
        "steps": [("mark", "idle"), ("wait", 3)],
    },
    "large-startup-batocera": {
        "desc": "large-startup with Batocera's carbon theme (batocera dialect), then 3 s idle",
        "home": "large",
        "theme": "carbon-batocera",
        "settings": {"ThemeSet": "carbon-batocera"},
        "apps": ["ms"],
        "steps": [("mark", "idle"), ("wait", 3)],
    },
    "menus-batocera": {
        "desc": "Batocera's carbon theme: the main menu, UI SETTINGS, the QUIT message box "
                "and the metadata editor's NAME keyboard (menu theming, menuShader)",
        "home": "fixture",
        "theme": "carbon-batocera",
        "settings": {"ThemeSet": "carbon-batocera"},
        "apps": ["ms"],
        "steps": [
            ("mark", "main-menu"), ("key", "F5"), ("wait", 2), ("shot", "main-menu"),
            ("mark", "submenu"), ("key", "Down", 2, 0.3), ("key", "Return"), ("wait", 2),
            ("shot", "submenu"),
            ("key", "Down", 2, 0.3), ("wait", 0.5), ("shot", "submenu-moved"),
            ("key", "BackSpace"), ("wait", 1), ("key", "BackSpace"), ("wait", 1.5),
            ("mark", "option-popup"), ("key", "F5"), ("wait", 1.5), ("key", "Return"),
            ("wait", 1.5), ("key", "Up"), ("wait", 0.3), ("key", "Return"), ("wait", 2),
            ("shot", "option-popup"),
            ("key", "BackSpace"), ("wait", 1), ("key", "BackSpace"), ("wait", 1),
            ("key", "BackSpace"), ("wait", 1.5),
            # QUIT (the last entry) > RESTART EMULATIONSTATION: its confirmation
            ("mark", "msgbox"), ("key", "F5"), ("wait", 1.5), ("key", "Down", 9, 0.3),
            ("wait", 0.3), ("key", "Return"), ("wait", 1.5), ("key", "Return"),
            ("wait", 2), ("shot", "msgbox"),
            ("key", "BackSpace"), ("wait", 1), ("key", "BackSpace"), ("wait", 1),
            ("key", "BackSpace"), ("wait", 1.5),
            ("mark", "text-entry"), ("key", "Return"), ("wait", 2.5),
            ("hold", "Return", 1.5), ("wait", 1.5), ("key", "Down", 6, 0.3), ("wait", 0.3),
            ("key", "Return"), ("wait", 2), ("shot", "editor"),
            ("key", "Return"), ("wait", 2), ("shot", "keyboard"),
            ("mark", "close"), ("key", "BackSpace"), ("wait", 1), ("key", "BackSpace"),
            ("wait", 1), ("key", "BackSpace"), ("wait", 1.5),
        ],
    },
    "gamelist-grid-batocera": {
        "desc": "Grid game list with Batocera's carbon theme (200 games with images, no "
                "video files: its tiles' showVideoAtDelay creates no player)",
        "home": "media",
        "theme": "carbon-batocera",
        "settings": {"ThemeSet": "carbon-batocera", "GamelistViewStyle": "grid"},
        "apps": ["ms"],
        "steps": GAMELIST_STEPS,
    },
    "gamelist-basic-batocera": {
        "desc": "Basic game list with Batocera's carbon theme (200 games: its text list's "
                "itemTemplate rows, scrollbar and lines)",
        "home": "media",
        "theme": "carbon-batocera",
        "settings": {"ThemeSet": "carbon-batocera", "GamelistViewStyle": "basic"},
        "apps": ["ms"],
        "steps": GAMELIST_STEPS,
    },
    "gamelist-detailed-batocera": {
        "desc": "Detailed game list with Batocera's carbon theme (200 games: its text list's "
                "glow, extra text colors, scrollbar and lines)",
        "home": "media",
        "theme": "carbon-batocera",
        "settings": {"ThemeSet": "carbon-batocera", "GamelistViewStyle": "detailed"},
        "apps": ["ms"],
        "steps": GAMELIST_STEPS,
    },
    **{
        f"gamelist-video-{shader}": {
            "desc": f"Detailed game list with a batocera theme's md_video playing a 320x240 "
                    f"H.264 snap{'' if shader == 'plain' else f' through {shader}.glsl'} "
                    f"(needs MS_FEATURES=ffmpeg and ffmpeg)",
            "home": "video",
            "theme": f"video-{shader}",
            "settings": {"ThemeSet": f"video-{shader}", "GamelistViewStyle": "detailed"},
            "apps": ["ms"],
            "steps": [
                ("key", "Return"), ("wait", 2.5),
                ("mark", "video-playing"), ("wait", 6),
                ("shot", "video"),
                ("mark", "video-steps"), ("key", "Down", 5, 1.5), ("wait", 2),
                ("mark", "list-back"), ("key", "BackSpace"), ("wait", 2),
            ],
        }
        for shader in VIDEO_SHADERS
    },
    "large-gamelist": {
        "desc": "30 systems: carousel steps, then the 5,000-game list: enter, held down, pages",
        "home": "large",
        "settings": {"GamelistViewStyle": "detailed"},
        "steps": [
            ("mark", "carousel"), ("key", "Right", 5, 0.4), ("key", "Left", 5, 0.4),
            ("wait", 1),
            ("mark", "enter"), ("key", "Return"), ("wait", 3),
            ("mark", "list-hold"), ("hold", "Down", 4), ("wait", 1),
            ("mark", "list-pages"), ("key", "Page_Down", 6, 0.4), ("wait", 1),
            ("shot", "list"),
            ("mark", "back"), ("key", "BackSpace"), ("wait", 2),
        ],
    },
}

# ---------------------------------------------------------------------------
# Homes


def png(path, w, h, rgb):
    """Writes a w x h PNG: a vertical gradient of `rgb` with a lighter band."""
    rows = []
    for y in range(h):
        k = 0.5 + 0.5 * y / max(1, h - 1)
        band = 40 if (y // 16) % 4 == 0 else 0
        px = bytes(min(255, int(c * k) + band) for c in rgb)
        rows.append(b"\x00" + px * w)
    raw = zlib.compress(b"".join(rows), 6)

    def chunk(tag, data):
        return (struct.pack(">I", len(data)) + tag + data
                + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF))

    path.write_bytes(b"\x89PNG\r\n\x1a\n"
                     + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", raw) + chunk(b"IEND", b""))


LOREM = ("A hero sets out across a strange land to recover what was lost. "
         "Explore dungeons, solve puzzles and defeat the guardians of each "
         "region. Collect items, upgrade your equipment and uncover the "
         "secrets hidden in every corner of the world. ")

GENRES = ["Platform", "Action", "RPG", "Shooter", "Puzzle", "Racing", "Sports", "Fighting"]


def write_system(home, name, fullname, count, images, ext=".rom", video=None):
    d = home / "roms" / name
    (d / "images").mkdir(parents=True, exist_ok=True)
    if video is not None:
        (d / "videos").mkdir(exist_ok=True)
        os.link(video, d / "videos" / "clip.mp4")
    out = ['<?xml version="1.0"?>', "<gameList>"]
    for i in range(count):
        title = f"{fullname} Game {i:05d}"
        rom = f"{title}{ext}"
        (d / rom).write_bytes(b"\0" * 16)
        out.append("\t<game>")
        out.append(f"\t\t<path>./{rom}</path>")
        out.append(f"\t\t<name>{title}</name>")
        out.append(f"\t\t<desc>{LOREM * (1 + i % 3)}</desc>")
        if images:
            img = d / "images" / f"{i:05d}.png"
            h = (i * 37) % 360
            rgb = (60 + (h * 7) % 190, 60 + (h * 13) % 190, 60 + (h * 3) % 190)
            png(img, MEDIA_SIZE[0], MEDIA_SIZE[1], rgb)
            out.append(f"\t\t<image>./images/{i:05d}.png</image>")
        if video is not None:
            out.append("\t\t<video>./videos/clip.mp4</video>")
        out.append(f"\t\t<rating>{(i % 10) / 10:.1f}</rating>")
        out.append(f"\t\t<releasedate>{1985 + i % 30}0{1 + i % 9}15T000000</releasedate>")
        out.append(f"\t\t<developer>Studio {i % 23}</developer>")
        out.append(f"\t\t<publisher>Publisher {i % 11}</publisher>")
        out.append(f"\t\t<genre>{GENRES[i % len(GENRES)]}</genre>")
        out.append(f"\t\t<players>{1 + i % 4}</players>")
        if i % 7 == 0:
            out.append(f"\t\t<playcount>{i % 13}</playcount>")
            out.append("\t\t<lastplayed>20201024T201500</lastplayed>")
        if i % 10 == 0:
            out.append("\t\t<favorite>true</favorite>")
        out.append("\t</game>")
    out.append("</gameList>")
    (d / "gamelist.xml").write_text("\n".join(out) + "\n")


def write_systems_cfg(home, systems, ext=".rom"):
    out = ['<?xml version="1.0"?>', "<systemList>"]
    for name, fullname in systems:
        out += ["\t<system>", f"\t\t<name>{name}</name>", f"\t\t<fullname>{fullname}</fullname>",
                f"\t\t<path>~/roms/{name}</path>", f"\t\t<extension>{ext}</extension>",
                "\t\t<command>true %ROM%</command>", f"\t\t<platform>{name}</platform>",
                f"\t\t<theme>{name}</theme>", "\t</system>"]
    out.append("</systemList>")
    (home / ".emulationstation" / "es_systems.cfg").write_text("\n".join(out) + "\n")


LARGE_SYSTEMS = [
    "nes", "snes", "megadrive", "genesis", "mastersystem", "gamegear", "gb", "gbc", "gba",
    "n64", "psx", "pcengine", "neogeo", "arcade", "atari2600", "atari7800", "atarilynx",
    "c64", "amiga", "msx", "zxspectrum", "amstradcpc", "coleco", "intellivision",
    "vectrex", "wonderswan", "ngp", "segacd", "sega32x", "virtualboy",
]


def home_name(kind):
    """The folder of a generated home: KIND, or KIND-WxH with `--media-size`."""
    if MEDIA_SIZE == (320, 240):
        return kind
    return f"{kind}-{MEDIA_SIZE[0]}x{MEDIA_SIZE[1]}"


def gen_home(kind):
    """Generates target/profile/homes/KIND (cached, versioned)."""
    home = OUT / "homes" / home_name(kind)
    stamp = home / ".homes-version"
    if stamp.exists() and stamp.read_text() == HOMES_VERSION:
        return home
    if home.exists():
        shutil.rmtree(home)
    shutil.copytree(FIXTURE_HOME, home, symlinks=True)
    shutil.rmtree(home / "roms")
    if kind == "media":
        systems = [("nes", "Nintendo Entertainment System"), ("snes", "Super Nintendo"),
                   ("megadrive", "Sega Mega Drive")]
        for name, full in systems:
            write_system(home, name, full, 200, images=True)
    elif kind == "video":
        # the media home with one video for every game: 10 s of
        # `testsrc2`, 320x240 at 30 fps, H.264 with AAC sound (the shape
        # of scraped snaps, see the video notes' performance)
        clip = home / "clip.mp4"
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y",
                        "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=30",
                        "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100",
                        "-t", "10", "-c:v", "libx264", "-preset", "medium",
                        "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "96k",
                        str(clip)], check=True)
        systems = [("nes", "Nintendo Entertainment System"), ("snes", "Super Nintendo"),
                   ("megadrive", "Sega Mega Drive")]
        for name, full in systems:
            write_system(home, name, full, 200, images=True, video=clip)
    elif kind == "huge":
        systems = [(n, n.upper()) for n in LARGE_SYSTEMS]
        for i, (name, full) in enumerate(systems):
            write_system(home, name, full, 667, images=True)
    elif kind == "large":
        systems = [(n, n.upper()) for n in LARGE_SYSTEMS]
        for i, (name, full) in enumerate(systems):
            write_system(home, name, full, 5000 if i == 0 else 100, images=(i == 0))
    else:
        raise SystemExit(f"unknown home {kind}")
    write_systems_cfg(home, systems)
    stamp.write_text(HOMES_VERSION)
    return home


def set_settings(cfg, values):
    text = cfg.read_text()
    for key, value in values.items():
        kind = "bool" if isinstance(value, bool) else "int" if isinstance(value, int) else "string"
        v = ("true" if value else "false") if kind == "bool" else str(value)
        line = f'<{kind} name="{key}" value="{v}" />'
        text, n = re.subn(rf'<\w+ name="{re.escape(key)}" value="[^"]*" />', line, text)
        if n == 0:
            text = text.rstrip("\n") + "\n" + line + "\n"
    cfg.write_text(text)


def batocera_theme():
    """Batocera's carbon at its pinned commit (sparse checkout: the XML
    files, fonts, small art, the shaders of its subsets (the menu's
    `gaussianblur.glsl`) and the logos of the large home's systems),
    cached under target/profile/themes."""
    url, commit = BATOCERA_CARBON
    dest = OUT / "themes" / "carbon-batocera"
    patterns = ["*.xml", "*.ttf", "*.otf", "/art/*.*", "/art/icons/", "/art/buttons/",
                "/art/battery/", "/art/grid/", "/art/shaders/", "/subsets/*.glsl",
                "/art/logos/auto-allgames.*", "/art/logos/auto-favorites.*"]
    patterns += [f"/art/logos/{name}.*" for name in LARGE_SYSTEMS]
    stamp = dest / ".git" / "profile-sparse"
    wanted = "\n".join([commit] + patterns)
    if stamp.exists() and stamp.read_text() == wanted:
        return dest
    git = ["git", "-C", str(dest)]
    if not (dest / ".git").exists():
        if dest.exists():
            shutil.rmtree(dest)
        dest.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(["git", "clone", "-q", "--filter=blob:none", "--no-checkout", url,
                        str(dest)], check=True)
    subprocess.run(git + ["sparse-checkout", "set", "--no-cone"] + patterns, check=True)
    subprocess.run(git + ["checkout", "-q", commit], check=True)
    stamp.write_text(wanted)
    return dest


def video_theme(shader):
    """A minimal `batocera` dialect theme (generated under
    target/profile/themes/video-SHADER): ES's detailed view with
    Batocera's `md_video` (the snapshot shown 0.5 s, then the video
    fading in) carrying SHADER's `<shader>` (VIDEO_SHADERS)."""
    dest = OUT / "themes" / f"video-{shader}"
    xml = ('<theme><formatVersion>7</formatVersion><view name="detailed">'
           '<video name="md_video"><pos>0.25 0.45</pos><origin>0.5 0.5</origin>'
           '<size>0.46 0.46</size><delay>0.5</delay>'
           '<showSnapshotDelay>true</showSnapshotDelay>'
           f'{VIDEO_SHADERS[shader]}</video></view></theme>\n')
    for name in ("nes", "snes", "megadrive"):
        (dest / name).mkdir(parents=True, exist_ok=True)
        (dest / name / "theme.xml").write_text(xml)
    return dest


def theme_dir(name):
    if name.startswith("video-"):
        return video_theme(name[len("video-"):])
    return batocera_theme() if name == "carbon-batocera" else THEMES / name


def make_home(kind, settings, theme="carbon"):
    """A fresh home for one run: the generated tree hard-linked (ROMs and
    images), the XML and configuration files copied (the programs may write
    them), the carbon theme (and the scenario's theme) linked."""
    src = FIXTURE_HOME if kind == "fixture" else gen_home(kind)
    home = Path(tempfile.mkdtemp(prefix=f"profile-home-{kind}-", dir=OUT / "tmp"))
    for dirpath, dirnames, filenames in os.walk(src):
        rel = Path(dirpath).relative_to(src)
        (home / rel).mkdir(parents=True, exist_ok=True)
        for f in filenames:
            if f == ".homes-version":
                continue
            s, d = Path(dirpath) / f, home / rel / f
            if f.endswith((".xml", ".cfg")):
                shutil.copyfile(s, d)
            else:
                os.link(s, d)
    themes = home / ".emulationstation" / "themes"
    themes.mkdir(parents=True, exist_ok=True)
    (themes / "carbon").symlink_to(THEMES / "carbon")
    if theme != "carbon":
        (themes / theme).symlink_to(theme_dir(theme))
    settings = {**settings, **EXTRA_SETTINGS}
    if settings:
        set_settings(home / ".emulationstation" / "es_settings.cfg", settings)
    return home


def evict(paths):
    """Drops the files' clean pages from the page cache (cold start without
    root: POSIX_FADV_DONTNEED on every file)."""
    n = 0
    for p in paths:
        for dirpath, _, filenames in os.walk(p, followlinks=True):
            for f in filenames:
                try:
                    fd = os.open(os.path.join(dirpath, f), os.O_RDONLY)
                except OSError:
                    continue
                try:
                    os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
                    n += 1
                finally:
                    os.close(fd)
    return n

# ---------------------------------------------------------------------------
# Running


def now_us():
    return time.time_ns() // 1000


def proc_sample(pid):
    s = {}
    try:
        stat = Path(f"/proc/{pid}/stat").read_text()
        fields = stat[stat.rindex(")") + 2:].split()
        tick = os.sysconf("SC_CLK_TCK")
        s["utime_ms"] = int(fields[11]) * 1000 // tick
        s["stime_ms"] = int(fields[12]) * 1000 // tick
        s["threads"] = int(fields[17])
        for line in Path(f"/proc/{pid}/io").read_text().splitlines():
            k, v = line.split(":")
            s[k] = int(v)
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith(("VmRSS", "VmHWM", "RssAnon", "RssFile")):
                k, v = line.split(":")
                s[k] = int(v.split()[0])
    except (OSError, ValueError):
        pass
    return s


def find_app_pid(root_pid, names):
    """The pid of the application under a wrapper (strace, heaptrack...)."""
    deadline = time.time() + 30
    while time.time() < deadline:
        children = defaultdict(list)
        comm = {}
        for d in Path("/proc").iterdir():
            if not d.name.isdigit():
                continue
            try:
                st = (d / "stat").read_text()
            except OSError:
                continue
            comm[int(d.name)] = st[st.index("(") + 1:st.rindex(")")]
            ppid = int(st[st.rindex(")") + 2:].split()[1])
            children[ppid].append(int(d.name))
        todo = [root_pid]
        while todo:
            p = todo.pop()
            if comm.get(p, "") in names:
                return p
            todo += children.get(p, [])
        time.sleep(0.1)
    return root_pid


def frames_in(path):
    """Lines of a frame log (each one or more frames)."""
    try:
        with open(path) as f:
            return sum(1 for line in f if line and line[0].isdigit())
    except OSError:
        return 0


def build_shims():
    OUT.mkdir(parents=True, exist_ok=True)
    for name, extra in (("es-frame-shim.so", []), ("es-frame-shim-nomalloc.so", ["-DNO_MALLOC"])):
        out = OUT / name
        src = ROOT / "tools" / "profile" / "es-frame-shim.c"
        if not out.exists() or out.stat().st_mtime < src.stat().st_mtime:
            subprocess.run(["cc", "-O2", "-shared", "-fPIC", *extra, "-o", str(out), str(src), "-ldl"],
                           check=True)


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


def run_one(app, tool, scenario_name, label, ms_bin, scale, cold, ms_name="ms", ms_args=()):
    sc = SCENARIOS[scenario_name]
    steps = sc.get(f"{app}_steps", sc.get("steps", []))
    name = ms_name if app == "ms" else app
    out = OUT / label / f"{name}-{tool}" / scenario_name
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    (OUT / "tmp").mkdir(parents=True, exist_ok=True)
    theme = sc.get("theme", "carbon")
    home = make_home(sc["home"], sc.get("settings", {}), theme)
    runtime = tempfile.mkdtemp(prefix="profile-xdg-", dir=OUT / "tmp")
    frames_log = out / "frames.tsv"
    bin_path = Path(ms_bin).resolve() if app == "ms" else ES_BIN
    if not bin_path.exists():
        raise SystemExit(f"missing {bin_path}")
    if cold:
        evict([home, theme_dir(theme), bin_path])

    env = dict(os.environ)
    for k in ("WAYLAND_DISPLAY", "EGL_PLATFORM", "LD_PRELOAD"):
        env.pop(k, None)
    # LP_NUM_THREADS=0: llvmpipe (ES, MiSTerStation's GL variant)
    # rasterizes on the program's own thread, like the software renderer
    # (no worker threads hiding the cost)
    env.update(SDL_VIDEODRIVER="x11", SDL_AUDIODRIVER="dummy", LIBGL_ALWAYS_SOFTWARE="1",
               XDG_RUNTIME_DIR=runtime, XMODIFIERS="@im=none", LP_NUM_THREADS="0")
    if app == "ms":
        env["MISTERSTATION_PERF_LOG"] = str(frames_log)
    else:
        env["ES_PERF_LOG"] = str(frames_log)
        shim = "es-frame-shim.so" if tool == "stats" else "es-frame-shim-nomalloc.so"
        env["LD_PRELOAD"] = str(OUT / shim)

    cmd = [str(bin_path), "--home", str(home), "--windowed", "--resolution",
           str(RESOLUTION[0]), str(RESOLUTION[1]), "--no-splash"]
    if app == "ms":
        cmd += list(ms_args)
    if sc.get("mister"):
        # MiSTer mode on a PC: the MiSTer_fb driver's mode node and an
        # empty SD card, in a mount namespace; the desktop window stays
        fat = OUT / "mister-fat"
        fat.mkdir(parents=True, exist_ok=True)
        (fat / "MiSTer.ini").write_text("[MiSTer]\nvideo_mode=0\nvsync_adjust=0\n")
        (OUT / "fb_mode").write_text("1 0 640 480 2560\n")
        cmd = ["bwrap", "--dev-bind", "/", "/", "--tmpfs", "/sys/module",
               "--dir", "/sys/module/MiSTer_fb/parameters",
               "--ro-bind", str(OUT / "fb_mode"), "/sys/module/MiSTer_fb/parameters/mode",
               "--tmpfs", "/media", "--bind", str(fat), "/media/fat"] + cmd + [
               "--video", "desktop"]
    if tool == "strace":
        cmd = ["strace", "-f", "-qq", "-y", "-C", "-o", str(out / "strace.txt")] + cmd
    elif tool == "heaptrack":
        cmd = ["heaptrack", "-o", str(out / "heaptrack")] + cmd
    elif tool == "callgrind":
        cmd = ["valgrind", "--tool=callgrind", f"--callgrind-out-file={out}/callgrind.out",
               "--separate-threads=no", "--vgdb=yes", "--compress-strings=no",
               "--compress-pos=no"] + cmd
    marks = []
    shots = []
    with Xvfb() as x:
        env["DISPLAY"] = x.display
        launch = now_us()
        logf = open(out / "stdout.txt", "w")
        proc = subprocess.Popen(cmd, env=env, stdout=logf, stderr=subprocess.STDOUT,
                                cwd=str(ROOT))
        names = {"misterstation", "emulationstatio", "memcheck-amd64-", "callgrind-amd64-"}
        wrapped = tool in ("strace", "heaptrack") or sc.get("mister")
        pid = find_app_pid(proc.pid, names) if wrapped else proc.pid

        def mark(name):
            marks.append({"t_us": now_us(), "phase": name, "proc": proc_sample(pid)})
            if tool == "callgrind" and len(marks) > 1:
                subprocess.run(["callgrind_control", f"--dump={marks[-2]['phase']}", str(pid)],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

        def xdo(*args):
            subprocess.run(["xdotool", *args], env=env, check=False)

        marks.append({"t_us": launch, "phase": "startup", "proc": {}})
        deadline = time.time() + (600 if tool in ("callgrind", "heaptrack") else 120)
        # ES swaps once while creating its window, before loading anything:
        # its first real frame is the second
        first_line = 1 if app == "ms" else 2
        while frames_in(frames_log) < first_line:
            if proc.poll() is not None:
                raise SystemExit(f"{app} exited early, see {out / 'stdout.txt'}")
            if time.time() > deadline:
                proc.kill()
                raise SystemExit(f"{app}: no frame after the timeout")
            time.sleep(0.02)
        mark("settle")
        time.sleep(2 * scale)
        for step in steps:
            kind = step[0]
            if kind == "mark":
                mark(step[1])
            elif kind == "wait":
                time.sleep(step[1] * scale)
            elif kind == "key":
                count = step[2] if len(step) > 2 else 1
                gap = step[3] if len(step) > 3 else 0.3
                for i in range(count):
                    xdo("key", "--delay", "0", step[1])
                    if i + 1 < count:
                        time.sleep(gap * scale)
                time.sleep(0.1 * scale)
            elif kind == "hold":
                xdo("keydown", step[1])
                time.sleep(step[2] * scale)
                xdo("keyup", step[1])
            elif kind == "shot":
                p = out / f"{step[1]}.png"
                subprocess.run(f"xwd -root -silent | convert xwd:- png:{p}", shell=True, env=env)
                shots.append(p.name)
        mark("end")
        p = out / "final.png"
        subprocess.run(f"xwd -root -silent | convert xwd:- png:{p}", shell=True, env=env)
        shots.append(p.name)
        try:
            os.kill(pid, signal.SIGTERM)
        except ProcessLookupError:
            pass  # crashed (status in run.json)
        try:
            proc.wait(timeout=600 if tool == "callgrind" else 60)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
        marks.append({"t_us": now_us(), "phase": "exited", "proc": {}})
        logf.close()
    for log_name in ("es_log.txt",):
        f = home / ".emulationstation" / log_name
        if f.exists():
            shutil.copyfile(f, out / log_name)
    meta = {"app": app, "tool": tool, "scenario": scenario_name, "scale": scale, "cold": cold,
            "bin": str(bin_path), "home": sc["home"], "settings": sc.get("settings", {}),
            "status": proc.returncode, "marks": marks, "shots": shots}
    (out / "run.json").write_text(json.dumps(meta, indent=1))
    shutil.rmtree(home, ignore_errors=True)
    shutil.rmtree(runtime, ignore_errors=True)
    if tool == "heaptrack":
        files = sorted(out.glob("heaptrack*.zst")) + sorted(out.glob("heaptrack*.gz"))
        if files:
            with open(out / "heaptrack.txt", "w") as f:
                subprocess.run(["heaptrack_print", "-f", str(files[-1]), "-a", "1", "-T", "1",
                                "-p", "1", "-n", "15", "-s", "3"], stdout=f, stderr=subprocess.STDOUT)
    if tool == "callgrind":
        for dump in sorted(out.glob("callgrind.out*")):
            annotate(dump)
    print(f"{label}/{name}-{tool}/{scenario_name}: status {proc.returncode}, "
          f"{frames_in(frames_log)} frame-log lines", flush=True)

# ---------------------------------------------------------------------------
# Analysis


def read_frames(path):
    rows, start = [], None
    try:
        lines = Path(path).read_text().splitlines()
    except OSError:
        return [], None
    for line in lines:
        if line.startswith("# start_us"):
            start = int(line.split()[2])
        elif line and line[0].isdigit():
            f = line.split("\t")
            rows.append([int(v) if v not in ("-", "") else None for v in f])
    return rows, start


def phases_of(meta):
    m = meta["marks"]
    return [(m[i]["phase"], m[i]["t_us"], m[i + 1]["t_us"], m[i]["proc"], m[i + 1]["proc"])
            for i in range(len(m) - 1)]


def pct(values, q):
    if not values:
        return None
    v = sorted(values)
    return v[min(len(v) - 1, int(q * len(v)))]


def nframes(row):
    """Frames summed in a frame-log line (last column, 1 when absent)."""
    return row[18] if len(row) > 18 and row[18] else 1


def mean(values):
    return sum(values) / len(values) if values else None


def summarize_stats(d):
    meta = json.loads((d / "run.json").read_text())
    rows, start = read_frames(d / "frames.tsv")
    res = {"status": meta["status"], "frames": sum(nframes(r) for r in rows)}
    if rows and start:
        # ES's first swap comes from window creation, before the load
        first = rows[1] if meta["app"] == "es" and len(rows) > 1 else rows[0]
        res["first_frame_ms"] = (first[0] - start) / 1000
        res["launch_to_first_frame_ms"] = (first[0] - meta["marks"][0]["t_us"]) / 1000
        res["allocs_to_first_frame"] = sum(r[4] or 0 for r in rows[: rows.index(first) + 1])
        res["cpu_ms_to_first_frame"] = sum(r[2] or 0 for r in rows[: rows.index(first) + 1]) // 1000
        res["peak_heap_kb"] = max((r[8] or 0) for r in rows) // 1024
        last = rows[-1]
        if last[14] is not None:
            res["tex_vram_kb"] = last[14] // 1024
            res["font_vram_kb"] = last[15] // 1024
            res["tex_total_kb"] = last[16] // 1024
            res["texel_kb"] = last[17] // 1024
    end = meta["marks"][-2]["proc"] if len(meta["marks"]) > 1 else {}
    res["rss_hwm_kb"] = end.get("VmHWM")
    res["rss_end_kb"] = end.get("VmRSS")
    phases = {}
    for name, t0, t1, p0, p1 in phases_of(meta):
        fr = [r for r in rows if t0 <= r[0] < t1]
        n = sum(nframes(r) for r in fr)
        dur = (t1 - t0) / 1e6
        ph = {"seconds": round(dur, 2), "frames": n}
        if p0 and p1:
            cpu = (p1.get("utime_ms", 0) + p1.get("stime_ms", 0)
                   - p0.get("utime_ms", 0) - p0.get("stime_ms", 0))
            ph["cpu_ms"] = cpu
            ph["cpu_pct"] = round(100 * cpu / 1000 / dur, 1) if dur else None
            for k in ("rchar", "wchar", "syscr", "syscw", "read_bytes"):
                if k in p1 and k in p0:
                    ph[k] = p1[k] - p0[k]
            ph["rss_kb"] = p1.get("VmRSS")
        if name == "startup":
            ph["cpu_ms"] = None
            if p1:
                ph["cpu_ms"] = p1.get("utime_ms", 0) + p1.get("stime_ms", 0)
                for k in ("rchar", "syscr", "read_bytes"):
                    ph[k] = p1.get(k)
        if n:
            def per_frame(col, digits=0):
                return round(sum(r[col] or 0 for r in fr) / n, digits or None)
            ph["fps"] = round(n / dur, 1) if dur else None
            ph["thread_cpu_us_per_frame"] = per_frame(1, 1)
            ph["proc_cpu_us_per_frame"] = per_frame(2, 1)
            if any(r[3] for r in fr):
                ph["instr_per_frame"] = per_frame(3)
            ph["allocs_per_frame"] = per_frame(4, 1)
            ph["alloc_bytes_per_frame"] = per_frame(5)
            shown = [r for r in fr if r[13] is None or (r[13] and nframes(r) == 1)]
            if shown:
                ph["thread_cpu_us_p95"] = pct([r[1] for r in shown], 0.95)
            if fr[0][9] is not None:
                ph["cmds_per_frame"] = per_frame(9, 1)
                ph["drawn_px_per_frame"] = per_frame(12)
                ph["presented_px_per_frame"] = per_frame(13)
                ph["frames_presenting"] = sum(1 for r in fr if r[13])
                if shown:
                    ph["render_us_per_presented_frame"] = round(mean([r[1] for r in shown]))
        phases[name] = ph
    res["phases"] = phases
    return res


FILE_CALLS = {"open", "openat", "openat2", "creat", "stat", "lstat", "fstatat", "newfstatat",
              "statx", "access", "faccessat", "faccessat2", "readlink", "readlinkat",
              "getdents64", "getdents", "execve", "chdir", "mkdir", "unlink", "rename",
              "renameat", "renameat2", "inotify_add_watch"}
SYSCALL_RE = re.compile(r"^(\d+)\s+(?:<\.\.\. )?(\w+)(?:\(| resumed>)(.*)$")
PATH_RE = re.compile(r'"((?:[^"\\]|\\.)*)"')
FD_RE = re.compile(r"^(-?\d+)<([^>]*)>")


def path_class(p, home_markers):
    if p.startswith("socket:"):
        return "socket"
    if p.startswith(("pipe:", "anon_inode:")):
        return "pipe/anon"
    if "/themes/carbon" in p or "/es-reference/themes" in p:
        return "theme"
    if any(m in p for m in home_markers):
        if "/roms/" in p:
            return "roms"
        return "home-config"
    if "frames.tsv" in p:
        return "harness"
    if p.startswith((str(ROOT / "resources"), str(ES_REF.resolve() / "src" / "resources"))):
        return "resources"
    if p in ("/", "/sys", "/proc", "/dev"):
        return "system"
    for prefix, cls in (("/usr/share/fonts", "system-fonts"), ("/usr/", "system"),
                        ("/lib", "system"), ("/etc/", "system"), ("/proc/", "proc"),
                        ("/sys/", "sys"), ("/dev/", "dev"), ("/tmp/", "tmp"),
                        (str(Path.home()), "user-home (X11, toolkit)")):
        if p.startswith(prefix):
            return cls
    return "other"


def short_path(p):
    p = re.sub(r"^.*/profile-home-[^/]*", "~", p)
    p = re.sub(r"^.*/themes/carbon", "carbon:", p)
    return p


STAT_CALLS = ("newfstatat", "statx", "stat", "lstat", "access", "faccessat", "faccessat2",
              "readlink", "readlinkat")


def summarize_strace(d):
    text = (d / "strace.txt").read_text(errors="replace")
    calls = Counter()
    per_path = defaultdict(Counter)
    read_bytes = Counter()
    summary_lines = []
    pending = {}
    in_summary = False
    for line in text.splitlines():
        if line.startswith("% time"):
            in_summary = True
        if in_summary:
            summary_lines.append(line)
            continue
        m = SYSCALL_RE.match(line)
        if not m:
            continue
        pid, name, rest = m.group(1), m.group(2), m.group(3)
        if line.startswith(f"{pid} <... "):
            # second half of an interrupted call: its result
            first = pending.pop((pid, name), None)
            if first is None:
                continue
            rest = first + rest
        elif rest.endswith("<unfinished ...>"):
            calls[name] += 1
            pending[(pid, name)] = rest[: -len("<unfinished ...>")]
            continue
        else:
            calls[name] += 1
        failed = " = -1 " in rest
        if name in FILE_CALLS:
            fm = FD_RE.match(rest)
            pm = PATH_RE.search(rest)
            p = pm.group(1) if pm else ""
            if p and not p.startswith("/") and fm:
                p = fm.group(2).rstrip("/") + "/" + p  # openat(dirfd, relative)
            if p == "" and fm:
                # statx(fd, "", AT_EMPTY_PATH) / getdents64(fd): the fd's file
                p = fm.group(2)
                kind = "getdents64" if name.startswith("getdents") else "fstat"
            else:
                kind = name
            if name in ("openat", "open") and "O_DIRECTORY" in rest:
                kind = "opendir"
            if p:
                per_path[p][kind] += 1
                if failed:
                    per_path[p]["failed"] += 1
        elif name in ("read", "pread64", "readv"):
            fm = FD_RE.match(rest)
            if fm:
                r = rest.rsplit("= ", 1)
                try:
                    n = int(r[1].split()[0])
                except (IndexError, ValueError):
                    n = 0
                if n > 0:
                    read_bytes[fm.group(2)] += n
                per_path[fm.group(2)]["read"] += 1
        elif name in ("fstat", "lseek"):
            fm = FD_RE.match(rest)
            if fm:
                per_path[fm.group(2)][name] += 1
    markers = ["/profile-home-"]
    by_class = defaultdict(Counter)
    for p, c in per_path.items():
        cls = path_class(p, markers)
        for k, v in c.items():
            by_class[cls][k] += v
    repeated = []
    for p, c in per_path.items():
        cls = path_class(p, markers)
        if cls in ("system", "proc", "sys", "dev", "socket", "pipe/anon", "harness",
                   "user-home (X11, toolkit)"):
            continue
        opens = c["openat"] + c["open"]
        stats = sum(c[k] for k in STAT_CALLS)
        if opens > 1 or stats > 1 or c["getdents64"] > 2 or c["opendir"] > 1 or c["fstat"] > 2:
            repeated.append({"path": short_path(p), "class": cls, "opens": opens,
                             "opendirs": c["opendir"], "stats": stats, "fstats": c["fstat"],
                             "failed": c["failed"], "readdir": c["getdents64"],
                             "reads": c["read"], "read_bytes": read_bytes[p]})
    repeated.sort(key=lambda x: -(x["opens"] + x["stats"] + x["opendirs"] + x["fstats"]))
    rb_class = Counter()
    for p, n in read_bytes.items():
        rb_class[path_class(p, markers)] += n
    return {
        "syscalls": sum(calls.values()),
        "top_syscalls": calls.most_common(15),
        "file_ops_by_class": {k: dict(v) for k, v in by_class.items()},
        "read_bytes_by_class": dict(rb_class),
        "unique_paths": len(per_path),
        "repeated_paths": len(repeated),
        "repeated": repeated[:60],
        "strace_summary": summary_lines[:40],
    }


def summarize_heaptrack(d):
    f = d / "heaptrack.txt"
    if not f.exists():
        return {}
    text = f.read_text(errors="replace")
    res = {}
    for key, pat in (("alloc_calls", r"calls to allocation functions: (\d+)"),
                     ("temporary", r"temporary memory allocations: (\d+)"),
                     ("peak_heap", r"peak heap memory consumption: (\S+)"),
                     ("peak_rss", r"peak RSS \(including heaptrack overhead\): (\S+)"),
                     ("leaked", r"total memory leaked: (\S+)"),
                     ("runtime", r"total runtime: (\S+)")):
        m = re.search(pat, text)
        if m:
            res[key] = m.group(1)
    # the top allocation sites: per backtrace, the first frames in the
    # program's own sources (MiSTerStation's src/, ES's es-core/es-app)
    for section, key in (("MOST CALLS TO ALLOCATION FUNCTIONS", "top_allocators"),
                         ("MOST TEMPORARY ALLOCATIONS", "top_temporary")):
        start = text.find(section)
        if start < 0:
            continue
        end = min([i for i in (text.find("\nPEAK MEMORY", start + 1),
                               text.find("\nMOST ", start + 1)) if i > 0] or [len(text)])
        res[key] = heaptrack_sites(text[start:end])
    return res


def heaptrack_sites(section):
    """[[calls, "frame <- caller <- ..."], ...] of a heaptrack_print section,
    each backtrace reduced to its first frames in the program itself:
    MiSTerStation's src/ (file:line, without the counting allocator) or the
    functions of ES's binary (no line tables in the reference build)."""
    own_src = str(ROOT / "src") + "/"
    # entries: a location header ("N calls to allocation functions ...
    # from", "N temporary allocations of ... from") followed either by its
    # one backtrace or by its distinct backtraces ("N ... from:")
    entries = []
    for line in section.splitlines():
        top = re.match(r"^(\d+) [^\n]*from$", line)
        sub = re.match(r"^\s*(\d+) [^\n]*from:$", line)
        if top:
            entries.append({"n": int(top.group(1)), "lines": [], "subs": []})
        elif sub and entries:
            entries[-1]["subs"].append({"n": int(sub.group(1)), "lines": []})
        elif entries:
            target = entries[-1]["subs"][-1] if entries[-1]["subs"] else entries[-1]
            target["lines"].append(line.strip())
    sites = Counter()
    for e in entries:
        for bt in e["subs"] or [e]:
            own = []
            lines = bt["lines"]
            for j, line in enumerate(lines):
                loc = None
                if line.startswith("at " + own_src):
                    loc = "src/" + line[3 + len(own_src):]
                    if loc.startswith(("src/core/perf_stats.rs", "src/lib.rs")):
                        loc = None
                elif (line.startswith("in ") and line.endswith("emulationstation") and j > 0
                      and not lines[j - 1].startswith(("0x", "at "))):
                    loc = lines[j - 1].split("(")[0]
                if loc and loc not in own:
                    own.append(loc)
                if len(own) == 4:
                    break
            sites[" <- ".join(own) or "(outside the program: libraries)"] += bt["n"]
    return [[n, site] for site, n in sites.most_common(20)]


# main's and the threads' callers, listed by callgrind_annotate with their
# inclusive costs
CALLER_ROWS = re.compile(r"^(__libc_start_main.*|\(below main\)|main|start_thread|clone|clone3"
                         r"|0x[0-9a-f]+|misterstation::main|misterstation::app::es_main::main"
                         r"|std::sys::backtrace::__rust_begin_short_backtrace.*"
                         r"|<std::thread::lifecycle::spawn_unchecked.*|<std::sys::thread::.*thread_start)$")


def annotate(dump):
    """Writes the per-function costs of a callgrind dump next to it
    (`--threshold=100`: every function, `--inclusive=no`: own costs)."""
    with open(str(dump) + ".txt", "w") as f:
        subprocess.run(["callgrind_annotate", "--inclusive=no", "--threshold=100", "--auto=no",
                        str(dump)], stdout=f, stderr=subprocess.DEVNULL)


def summarize_callgrind(d):
    meta = json.loads((d / "run.json").read_text())
    rows, _ = read_frames(d / "frames.tsv")
    spans = {name: (t0, t1) for name, t0, t1, _, _ in phases_of(meta)}
    res = {}
    for dump in sorted(d.glob("callgrind.out*")):
        if dump.suffix == ".txt":
            continue
        head = dump.read_text(errors="replace")
        trig = re.search(r"^desc: Trigger: (.*)$", head, re.M)
        tot = re.search(r"^(?:summary|totals): (\d+)", head, re.M)
        phase = "end"
        if trig and trig.group(1).startswith("dump "):
            phase = trig.group(1)[5:].strip()
        ir = int(tot.group(1)) if tot else 0
        ent = {"ir": ir}
        if phase in spans:
            t0, t1 = spans[phase]
            n = sum(nframes(r) for r in rows if t0 <= r[0] < t1)
            ent["frames"] = n
            if n:
                ent["ir_per_frame"] = ir // n
        txt = Path(str(dump) + ".txt")
        if not txt.exists():
            annotate(dump)
        if txt.exists():
            # "file:function [object]" rows; the same function appears once
            # per source file inlined into it: summed per function. Rows at
            # the phase total are main's callers (callgrind_annotate lists
            # them even without --inclusive).
            funcs, objs = Counter(), Counter()
            for line in txt.read_text(errors="replace").splitlines():
                m = re.match(r"^\s*([\d,]+) \(\s*[\d.]+%\)\s+(\S*?):(.*?)(?: \[(.*)\])?$", line)
                if not m or "PROGRAM TOTALS" in line:
                    continue
                n = int(m.group(1).replace(",", ""))
                if (ir and n >= 0.99 * ir) or CALLER_ROWS.search(m.group(3)):
                    continue
                # rows without an object are code inlined from library
                # sources (rustlib, crates) into the program
                obj = Path(m.group(4)).name if m.group(4) else "program (inlined)"
                if obj in ("misterstation", "emulationstation"):
                    obj = "program"
                elif obj == "program (inlined)":
                    obj = "program"
                funcs[m.group(3)] += n
                objs[obj] += n
            ent["top"] = [[n, f[:200]] for f, n in funcs.most_common(15)]
            ent["by_object"] = objs.most_common(8)
        res[phase] = ent
    return res


def summarize(label):
    base = OUT / label
    result = {}
    for d in sorted(base.glob("*-*/*")):
        if not (d / "run.json").exists():
            continue
        app_tool, scenario = d.parent.name, d.name
        app, tool = app_tool.rsplit("-", 1)
        try:
            data = {"stats": summarize_stats, "strace": summarize_strace,
                    "heaptrack": summarize_heaptrack, "callgrind": summarize_callgrind}[tool](d)
        except Exception as e:  # keep the other results
            data = {"error": repr(e)}
        result.setdefault(scenario, {}).setdefault(app, {})[tool] = data
    (base / "summary.json").write_text(json.dumps(result, indent=1))
    (base / "summary.md").write_text(render_md(result))
    print(f"{base / 'summary.md'}")
    return result


def fmt(v):
    if v is None:
        return "-"
    if isinstance(v, float):
        return f"{v:,.1f}"
    if isinstance(v, int):
        return f"{v:,}"
    return str(v)


PHASE_COLS = ["seconds", "frames", "fps", "cpu_pct", "thread_cpu_us_per_frame", "thread_cpu_us_p95",
              "render_us_per_presented_frame",
              "allocs_per_frame", "alloc_bytes_per_frame", "drawn_px_per_frame",
              "presented_px_per_frame", "frames_presenting", "cmds_per_frame", "rchar", "syscr"]


APP_FILE_CLASSES = ("home-config", "roms", "theme", "resources", "system-fonts")


def app_file_ops(st):
    """Opens, stats (incl. fstat) and directory reads on the files the
    program itself uses (home, ROMs, theme, resources, fonts)."""
    tot = Counter()
    for cls in APP_FILE_CLASSES:
        for k, v in st.get("file_ops_by_class", {}).get(cls, {}).items():
            if k in ("openat", "open", "opendir"):
                tot["opens"] += v
            elif k in STAT_CALLS or k == "fstat":
                tot["stats"] += v
            elif k == "getdents64":
                tot["readdir"] += v
    tot["bytes"] = sum(st.get("read_bytes_by_class", {}).get(c, 0) for c in APP_FILE_CLASSES)
    return tot


def per_second(ph, key):
    v, fps = ph.get(key), ph.get("fps")
    return round(v * fps) if v is not None and fps else None


def frame_ms(ph):
    """CPU ms of a frame that changed the screen: MiSTerStation's presented
    frames (its loop also runs frames that draw nothing), every ES frame."""
    v = ph.get("render_us_per_presented_frame")
    if v is None and "frames_presenting" not in ph:
        v = ph.get("thread_cpu_us_per_frame")
    return round(v / 1000, 2) if v is not None else None


def overview(result):
    """One row per scenario and program: the headline numbers. Rates are
    per second: the programs loop at different rates."""
    rows = []
    for scenario, apps in result.items():
        for a, tools in apps.items():
            st = tools.get("stats", {})
            ph = st.get("phases", {})
            steady = [p for n, p in ph.items() if n not in ("startup", "settle", "end")]
            busiest = max(steady, key=lambda p: frame_ms(p) or 0, default={})
            idle = [p for n, p in ph.items() if "idle" in n or n == "screensaver"]
            idle = idle[0] if idle else {}
            fo = app_file_ops(tools.get("strace", {})) if tools.get("strace") else {}
            ht = tools.get("heaptrack", {})
            rows.append([
                scenario, a, fmt(st.get("status")), fmt(st.get("first_frame_ms")),
                fmt(st.get("rss_hwm_kb")), fmt(st.get("peak_heap_kb")),
                fmt(idle.get("cpu_pct")), fmt(per_second(idle, "allocs_per_frame")),
                fmt(per_second(idle, "presented_px_per_frame")),
                fmt(busiest.get("cpu_pct")), fmt(frame_ms(busiest)),
                fmt(per_second(busiest, "allocs_per_frame")),
                fmt(fo.get("opens")), fmt(fo.get("stats")), fmt(fo.get("readdir")),
                fmt(fo.get("bytes")), fmt(ht.get("alloc_calls")), fmt(ht.get("peak_heap")),
            ])
    return table(["scenario", "app", "status", "first frame ms", "RSS peak KB", "peak heap KB",
                  "idle CPU %", "idle allocs/s", "idle px/s", "busiest CPU %",
                  "busiest ms/drawn frame", "busiest allocs/s", "app opens", "app stats",
                  "app readdirs", "app bytes read", "heaptrack allocs", "heaptrack peak"], rows)


def render_md(result):
    out = ["# Profile summary", "", "## Overview", ""] + overview(result) + [""]
    for scenario, apps in result.items():
        out += [f"## {scenario}", "", SCENARIOS.get(scenario, {}).get("desc", ""), ""]
        heads = ["metric"] + list(apps)
        rows = []
        for key in ("first_frame_ms", "launch_to_first_frame_ms", "rss_hwm_kb", "peak_heap_kb",
                    "tex_vram_kb", "font_vram_kb", "tex_total_kb", "texel_kb"):
            rows.append([key] + [fmt(apps[a].get("stats", {}).get(key)) for a in apps])
        for key in ("alloc_calls", "temporary", "peak_heap", "peak_rss"):
            rows.append([f"heaptrack {key}"] + [fmt(apps[a].get("heaptrack", {}).get(key))
                                                for a in apps])
        for key in ("syscalls", "unique_paths", "repeated_paths"):
            rows.append([f"strace {key}"] + [fmt(apps[a].get("strace", {}).get(key)) for a in apps])
        out += table(heads, rows) + [""]
        for a in apps:
            ph = apps[a].get("stats", {}).get("phases", {})
            if ph:
                out += [f"### {a}: phases", ""]
                out += table(["phase"] + PHASE_COLS,
                             [[n] + [fmt(p.get(c)) for c in PHASE_COLS] for n, p in ph.items()])
                out.append("")
            cg = apps[a].get("callgrind", {})
            if cg:
                out += [f"### {a}: callgrind", ""]
                out += table(["phase", "Ir", "frames", "Ir/frame", "top function"],
                             [[n, fmt(p.get("ir")), fmt(p.get("frames")), fmt(p.get("ir_per_frame")),
                               (p.get("top") or [[0, ""]])[0][1][:80]] for n, p in cg.items()])
                out.append("")
            st = apps[a].get("strace", {})
            if st.get("file_ops_by_class"):
                out += [f"### {a}: file syscalls by class", ""]
                cols = ["openat", "opendir", "newfstatat", "statx", "fstat", "access", "readlink",
                        "getdents64", "read", "failed"]
                out += table(["class"] + cols + ["read bytes"],
                             [[c] + [fmt(v.get(k, 0)) for k in cols]
                              + [fmt(st["read_bytes_by_class"].get(c, 0))]
                              for c, v in sorted(st["file_ops_by_class"].items())])
                out.append("")
                if st.get("repeated"):
                    out += [f"### {a}: repeated paths (top 15)", ""]
                    out += table(["path", "opens", "opendirs", "stats", "fstats", "failed",
                                  "readdir", "reads", "bytes"],
                                 [[r["path"][-90:], fmt(r["opens"]), fmt(r["opendirs"]),
                                   fmt(r["stats"]), fmt(r["fstats"]), fmt(r["failed"]),
                                   fmt(r["readdir"]), fmt(r["reads"]), fmt(r["read_bytes"])]
                                  for r in st["repeated"][:15]])
                    out.append("")
    return "\n".join(out) + "\n"


def table(heads, rows):
    out = ["| " + " | ".join(heads) + " |", "|" + "---|" * len(heads)]
    for r in rows:
        out.append("| " + " | ".join(str(c) for c in r) + " |")
    return out


DIFF_KEYS = ["first_frame_ms", "cpu_ms_to_first_frame", "allocs_to_first_frame", "rss_hwm_kb",
             "peak_heap_kb", "tex_vram_kb", "texel_kb"]
DIFF_PHASE_KEYS = ["cpu_pct", "fps", "thread_cpu_us_per_frame", "render_us_per_presented_frame",
                   "allocs_per_frame", "alloc_bytes_per_frame", "drawn_px_per_frame",
                   "presented_px_per_frame", "frames_presenting", "rchar", "syscr"]


def diff(before, after, app):
    a = json.loads((OUT / before / "summary.json").read_text())
    b = json.loads((OUT / after / "summary.json").read_text())
    out = [f"# {before} -> {after} ({app})", "",
           "| scenario | metric | before | after | change |", "|---|---|---|---|---|"]

    def row(sc, name, x, y):
        if x is None and y is None:
            return
        ch = "-"
        if isinstance(x, (int, float)) and isinstance(y, (int, float)) and x:
            ch = f"{100 * (y - x) / x:+.1f}%"
        out.append(f"| {sc} | {name} | {fmt(x)} | {fmt(y)} | {ch} |")

    # the scenarios both labels ran for this program
    for sc in sorted(x for x in set(a) & set(b) if app in a[x] and app in b[x]):
        sa, sb = a[sc][app], b[sc][app]
        for k in DIFF_KEYS:
            row(sc, k, sa.get("stats", {}).get(k), sb.get("stats", {}).get(k))
        pa, pb = sa.get("stats", {}).get("phases", {}), sb.get("stats", {}).get("phases", {})
        for ph in pa:
            if ph in pb:
                for k in DIFF_PHASE_KEYS:
                    row(sc, f"{ph}.{k}", pa[ph].get(k), pb[ph].get(k))
        ca, cb = sa.get("callgrind", {}), sb.get("callgrind", {})
        for ph in ca:
            if ph in cb:
                row(sc, f"{ph}.Ir", ca[ph].get("ir"), cb[ph].get("ir"))
                row(sc, f"{ph}.Ir/frame", ca[ph].get("ir_per_frame"), cb[ph].get("ir_per_frame"))
        for k in ("syscalls", "unique_paths", "repeated_paths"):
            row(sc, f"strace.{k}", sa.get("strace", {}).get(k), sb.get("strace", {}).get(k))
        for k in ("alloc_calls", "temporary"):
            x, y = sa.get("heaptrack", {}).get(k), sb.get("heaptrack", {}).get(k)
            row(sc, f"heaptrack.{k}", int(x) if x else None, int(y) if y else None)
    text = "\n".join(out) + "\n"
    (OUT / after / f"diff-{before}.md").write_text(text)
    print(text)


def valgrind_smoke(ms_bin):
    """A one-second `valgrind --tool=none` start of MiSTerStation's binary
    (`--help`, with the frame log on): a binary that crashes under
    valgrind fails here, with valgrind's report, instead of every
    callgrind scenario failing with "exited early" (rustix's vDSO parser
    in the perf-stats clocks did, 2026-11-09 to 2026-11-16)."""
    if shutil.which("valgrind") is None:
        return
    with tempfile.TemporaryDirectory() as tmp:
        env = dict(os.environ, MISTERSTATION_PERF_LOG=os.path.join(tmp, "frames.log"))
        r = subprocess.run(["valgrind", "--tool=none", "--error-exitcode=99", ms_bin, "--help"],
                           env=env, capture_output=True, text=True, timeout=300)
    if r.returncode != 0:
        raise SystemExit(f"{ms_bin} fails under valgrind (status {r.returncode}):\n"
                         + r.stderr[-3000:])


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--app", default="both", choices=["ms", "es", "both"])
    r.add_argument("--tool", default="stats",
                   help="stats, strace, heaptrack, callgrind, all, or a comma list")
    r.add_argument("--label", default="baseline")
    r.add_argument("--ms-bin", default=str(MS_BIN_DEFAULT))
    r.add_argument("--scale", type=float, default=None,
                   help="time scale of the waits (default: 1, 4 under callgrind)")
    r.add_argument("--warm", action="store_true", help="keep the page cache (no eviction)")
    r.add_argument("--ms-name", default="ms",
                   help="name of the MiSTerStation variant in the results (e.g. msgl)")
    r.add_argument("--ms-args", default="",
                   help="extra MiSTerStation arguments, e.g. '--video sdl --renderer gl'")
    r.add_argument("--media-size", default=None, metavar="WxH",
                   help="size of the generated game images (default 320x240), e.g. 640x480")
    r.add_argument("--set", action="append", default=[], metavar="KEY=VALUE",
                   help="extra setting of every run (true/false, integer or string), "
                        "e.g. MaxVRAM=32 or OptimizeVRAM=false")
    r.add_argument("scenarios", nargs="*", default=["all"])
    s = sub.add_parser("summary")
    s.add_argument("label")
    d = sub.add_parser("diff")
    d.add_argument("before")
    d.add_argument("after")
    d.add_argument("--app", default="ms")
    sub.add_parser("list")
    sub.add_parser("homes")
    a = ap.parse_args()
    if a.cmd == "list":
        for k, v in SCENARIOS.items():
            print(f"{k:24} {v['desc']}")
    elif a.cmd == "homes":
        for kind in ("media", "large", "huge"):
            print(gen_home(kind))
    elif a.cmd == "summary":
        summarize(a.label)
    elif a.cmd == "diff":
        diff(a.before, a.after, a.app)
    else:
        global MEDIA_SIZE
        if a.media_size:
            w, h = a.media_size.lower().split("x")
            MEDIA_SIZE = (int(w), int(h))
        for kv in a.set:
            key, _, value = kv.partition("=")
            # `str:` keeps a string setting's value as it is (`FullScreenMenu=str:true`)
            EXTRA_SETTINGS[key] = (value[4:] if value.startswith("str:")
                                   else value == "true" if value in ("true", "false")
                                   else int(value) if value.lstrip("-").isdigit() else value)
        build_shims()
        names = list(SCENARIOS) if "all" in a.scenarios else a.scenarios
        for n in names:
            if n not in SCENARIOS:
                raise SystemExit(f"unknown scenario {n} (profile.py list)")
        tools = (["stats", "strace", "heaptrack", "callgrind"] if a.tool == "all"
                 else a.tool.split(","))
        apps = ["ms", "es"] if a.app == "both" else [a.app]
        if "ms" in apps and ({"callgrind", "heaptrack"} & set(tools)):
            valgrind_smoke(a.ms_bin)
        for n in names:
            for tool in tools:
                for app in apps:
                    if app not in SCENARIOS[n].get("apps", ["ms", "es"]):
                        continue
                    scale = a.scale if a.scale is not None else (4.0 if tool == "callgrind" else 1.0)
                    try:
                        run_one(app, tool, n, a.label, a.ms_bin, scale, not a.warm,
                                a.ms_name, a.ms_args.split())
                    except SystemExit as e:
                        print(f"{a.label}/{app}-{tool}/{n}: FAILED: {e}", file=sys.stderr)
        summarize(a.label)


if __name__ == "__main__":
    main()
