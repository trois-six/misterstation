#!/usr/bin/env python3
"""Theme cost sweep: where the software renderer's time goes, per theme,
per screen and per pixel loop (docs/research/theme-cost-sweep.md).

  cost_sweep.py run [--jobs N] [THEME...]   # target/theme-sweep/cost/THEME/
  cost_sweep.py report                      # cost.json in the runs' folder

Runs a `perf-stats` build ($MISTERSTATION_BIN, `--video sdl --renderer
software`, the `sdl` feature) under Xvfb at $SWEEP_RESOLUTION (1920x1080
by default here) on the theme sweep's generated home
(tools/theme-sweep/theme_sweep.py, its fetched themes;
THEME=DIR:NAME:DIALECT:STYLE runs a theme folder outside the sweep),
with MISTERSTATION_PERF_TIMERS=1 and MISTERSTATION_PERF_DUMP=1: every draw
command is logged with its pixel loop and its time (report: per phase,
loop time and pixels by loop and by drawing pattern). COST_DUMP=0: the
timers alone, into target/theme-sweep/cost-timers (report: per phase,
the frame log's loop timers, which the dump's log writes inflate).
COST_CAROUSEL_KEY=Down for the vertical carousels. Phases (local time
marks, 2 s of rest between them): still system view, carousel (Right
held 2.5 s), main menu opening and closing, the game list entered, list
(Down held 2.5 s).
"""
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
os.environ.setdefault("SWEEP_RESOLUTION", "1920x1080")
import theme_sweep as ts  # noqa: E402

# COST_DUMP=0: the timers alone (frames.tsv), no per-command log (whose
# writes the frame timers would count)
DUMP = os.environ.get("COST_DUMP", "1") != "0"
OUT = ts.OUT / ("cost" if DUMP else "cost-timers")
HOLD = 2.5
REST = 2.0
CMD = re.compile(r"(\d\d):(\d\d):(\d\d) .*perf-dump (\w+) (\d+)us clip=Rect \{ x: (-?\d+), y: (-?\d+), "
                 r"w: (\d+), h: (\d+) \} bounds=Rect \{ x: (-?\d+), y: (-?\d+), w: (\d+), h: (\d+) \}"
                 r".*?col=([0-9a-f]{8}) .*?tex=(None|Some\(\((\d+), (\d+), (\w+), (\w+), (\w+), (\w+)\)\))"
                 r" v0=\(Vec2 \{ x: ([-\d.e]+), y: ([-\d.e]+) \}, Vec2 \{ x: ([-\d.e]+), y: ([-\d.e]+) \}\)"
                 r" v3=(?:Some\(\(Vec2 \{ x: ([-\d.e]+), y: ([-\d.e]+) \}, Vec2 \{ x: ([-\d.e]+), y: ([-\d.e]+) \}\)\)|None)")
END = re.compile(r"(\d\d):(\d\d):(\d\d) .*perf-dump end of frame")


def sec(h, m, s):
    return int(h) * 3600 + int(m) * 60 + int(s)


def now_sec():
    t = time.localtime()
    return t.tm_hour * 3600 + t.tm_min * 60 + t.tm_sec


def entry(arg):
    if ":" in arg:
        d, name, dialect, style = arg.split(":")
        return name, dialect, style, Path(d)
    _, dialect, _, _ = ts.theme_entry(arg) if arg != "carbon" else (0, "retropie", 0, 0)
    styles = ts.declared_styles(ts.OUT / "themes" / arg)
    style = "detailed" if "detailed" in styles else "basic"
    return arg, dialect, style, ts.OUT / "themes" / arg


def run(arg):
    name, dialect, style, src = entry(arg)
    out = OUT / name
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    (ts.OUT / "tmp").mkdir(parents=True, exist_ok=True)
    home = ts.make_home("carbon-2021", dialect, style)  # a fetched theme, replaced below
    link = home / ".emulationstation" / "themes" / "carbon-2021"
    link.unlink()
    (home / ".emulationstation" / "themes" / name).symlink_to(src)
    ts.set_settings(home / ".emulationstation" / "es_settings.cfg",
                    {"ThemeSet": name, "StartupOnGameList": False})
    runtime = tempfile.mkdtemp(prefix="cost-xdg-", dir=ts.OUT / "tmp")
    env = {k: v for k, v in os.environ.items()
           if k not in ("WAYLAND_DISPLAY", "EGL_PLATFORM", "LD_PRELOAD")}
    env.update(SDL_VIDEODRIVER="x11", SDL_AUDIODRIVER="dummy", XDG_RUNTIME_DIR=runtime,
               HOME=str(home), LANG="C.UTF-8", LC_ALL="C.UTF-8",
               MISTERSTATION_PERF_LOG=str(out / "frames.tsv"), MISTERSTATION_PERF_TIMERS="1",
               MISTERSTATION_PERF_DUMP="1" if DUMP else "0")
    cmd = [str(ts.app_bin("ms")), "--home", str(home), "--windowed", "--resolution",
           str(ts.RESOLUTION[0]), str(ts.RESOLUTION[1]), "--no-splash",
           "--video", "sdl", "--renderer", "software"]
    marks = []
    with ts.X11Driver(env, runtime) as drv:
        with open(out / "stdout.txt", "w") as logf:
            proc = subprocess.Popen(cmd, env=env, stdout=logf, stderr=subprocess.STDOUT,
                                    cwd=str(ts.ROOT))

            def phase(label, action):
                t0 = now_sec()
                action()
                time.sleep(REST)
                marks.append((label, t0, now_sec() - 1))

            def hold(key):
                subprocess.run(["xdotool", "keydown", key], env=env, check=False)
                time.sleep(HOLD)
                subprocess.run(["xdotool", "keyup", key], env=env, check=False)

            def tap(key):
                return lambda: drv.key(ts.key_for(dialect, "ms", key))

            time.sleep(ts.STARTUP_WAIT)
            time.sleep(REST)
            phase("still", lambda: time.sleep(1))
            # (COST_CAROUSEL_KEY=Down for the vertical carousels)
            phase("carousel", lambda: hold(os.environ.get("COST_CAROUSEL_KEY", "Right")))
            phase("menu", tap("F5"))
            phase("menuclose", tap("BackSpace"))
            phase("enter", tap("Return"))
            phase("list", lambda: hold("Down"))
            proc.send_signal(signal.SIGTERM)
            try:
                proc.wait(timeout=20)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
    log = home / ".emulationstation" / "es_log.txt"
    if log.exists():
        shutil.copyfile(log, out / "es_log.txt")
    (out / "run.json").write_text(json.dumps({"theme": name, "dialect": dialect, "style": style,
                                              "marks": marks}))
    shutil.rmtree(home, ignore_errors=True)
    shutil.rmtree(runtime, ignore_errors=True)
    print(f"{name}: {style}, status {proc.returncode}", flush=True)


def classify(g):
    """Drawing pattern of a command (the groups of CMD): (pattern,
    texels per pixel)."""
    bw, bh = int(g[11]), int(g[12])
    alpha = int(g[13][6:], 16)
    full = bw * bh >= ts.RESOLUTION[0] * ts.RESOLUTION[1] * 0.5
    if g[14] == "None":
        kind = "solid" + (", full-screen" if full else "")
        return kind + (", translucent" if alpha < 255 else ""), None
    tw, th, is_alpha, repeat = int(g[15]), int(g[16]), g[17] == "true", g[18] == "true"
    opaque = g[20] == "true"
    if is_alpha:
        return "text (alpha texture)", None
    if g[25] is None:
        return "image (lines)", None
    x0, y0, u0, v0 = (float(v) for v in g[21:25])
    x1, y1, u1, v1 = (float(v) for v in g[25:29])
    dw, dh = abs(x1 - x0) or 1, abs(y1 - y0) or 1
    ratio = max(tw * abs(u1 - u0) / dw, th * abs(v1 - v0) / dh)
    if repeat and (abs(u1 - u0) > 1.01 or abs(v1 - v0) > 1.01):
        kind = "tiled"
    elif ratio >= 1.8:
        kind = "downscaled >=1.8"
    elif ratio > 1.05:
        kind = "downscaled 1.05-1.8"
    elif ratio < 0.95:
        kind = "upscaled"
    else:
        kind = "1:1"
    if full:
        kind += ", full-screen"
    kind += ", opaque" if opaque and alpha == 255 else ", blended"
    return kind, ratio


def analyze(d):
    info = json.loads((d / "run.json").read_text())
    marks = info["marks"]
    phases = {p: {"us": defaultdict(int), "px": defaultdict(int), "pat": defaultdict(int),
                  "frames": 0} for p, _, _ in marks}

    def phase_of(t):
        for p, a, b in marks:
            if a <= t <= b:
                return p
        return None

    drew = set()  # phases with commands in the current frame
    # A run of flat commands (`software.rs`, `flat::draw`) is timed once
    # and each of its commands logged with the time since the run's
    # start: the time of a line following a line of the same clip (the
    # same band) and the same path, not smaller, is the run's, already
    # counted.
    last = {}
    with open(d / "es_log.txt", errors="replace") as f:
        for line in f:
            if "perf-dump" not in line:
                continue
            m = CMD.search(line)
            if m:
                t = sec(*m.groups()[:3])
                p = phase_of(t)
                if p is None:
                    continue
                g = m.groups()
                us = int(g[4])
                path = g[3]
                key = (path, g[5], g[6], g[7], g[8])
                prev = last.get(key)
                last[key] = us
                if prev is not None and us >= prev and path == "Solid":
                    us = 0
                cw, ch = int(g[7]), int(g[8])
                bx, by, bw, bh = (int(v) for v in g[9:13])
                ix = max(0, min(int(g[5]) + cw, bx + bw) - max(int(g[5]), bx))
                iy = max(0, min(int(g[6]) + ch, by + bh) - max(int(g[6]), by))
                if ix * iy == 0:
                    us = 0  # (nothing drawn: only a run's time logged again)
                ph = phases[p]
                ph["us"][path] += us
                drew.add(p)
                ph["px"][path] += ix * iy
                kind, _ = classify(g)
                ph["pat"][f"{path} | {kind}"] += us
                continue
            m = END.search(line)
            if m:
                # frames that drew something
                for p in drew:
                    phases[p]["frames"] += 1
                drew.clear()
                last.clear()
    return info, phases


TIMER_COLS = ["clear_us", "solid_us", "solid_blend_us", "glyph_us", "image_us",
              "image_linear_us", "general_us", "triangle_us", "blit_us"]


def analyze_timers(d):
    """Per phase, from frames.tsv: frames that drew, the loop timers
    (us, both threads summed), drawn and cleared pixels, summed."""
    info = json.loads((d / "run.json").read_text())
    cols = None
    keys = TIMER_COLS + ["frame_us", "drawn_px", "cleared_px"]
    res = {p: {"frames": 0, **{c: 0 for c in keys}} for p, _, _ in info["marks"]}
    for line in open(d / "frames.tsv"):
        if line.startswith("# columns"):
            cols = line.split()[2:]
            continue
        if line.startswith("#") or not cols:
            continue
        v = dict(zip(cols, map(int, line.split())))
        if not v.get("drawn_px") and not v.get("cleared_px"):
            continue
        lt = time.localtime(v["t_us"] / 1e6)
        t = lt.tm_hour * 3600 + lt.tm_min * 60 + lt.tm_sec
        for p, a, b in info["marks"]:
            if a <= t <= b:
                r = res[p]
                r["frames"] += v["frames"]
                for c in keys:
                    r[c] += v.get(c, 0)
    return info, res


def cmd_report():
    if not DUMP:
        out = {d.name: analyze_timers(d) for d in sorted(OUT.iterdir())
               if (d / "frames.tsv").exists() and (d / "run.json").exists()}
        (OUT / "cost.json").write_text(json.dumps(out, indent=1))
        print(f"wrote {OUT / 'cost.json'}")
        return
    res = {}
    for d in sorted(OUT.iterdir()):
        if (d / "run.json").exists() and (d / "es_log.txt").exists():
            res[d.name] = analyze(d)
    (OUT / "cost.json").write_text(json.dumps(
        {k: {"info": i, "phases": {p: {"us": dict(v["us"]), "px": dict(v["px"]),
                                        "pat": dict(v["pat"]), "frames": v["frames"]}
                                    for p, v in ph.items()}} for k, (i, ph) in res.items()},
        indent=1))
    print(f"wrote {OUT / 'cost.json'}")


def main():
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    if sys.argv[1] == "run":
        args = sys.argv[2:]
        jobs = 1
        if args[:1] == ["--jobs"]:
            jobs, args = int(args[1]), args[2:]
        with ThreadPoolExecutor(jobs) as ex:
            list(ex.map(run, args))
    elif sys.argv[1] == "report":
        cmd_report()
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
