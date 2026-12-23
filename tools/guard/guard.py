#!/usr/bin/env python3
"""Regression guards: ratchets that only let a measure improve.

Each guard measures something, compares it with its baseline
(`tools/guard/baselines/<guard>.json`) and fails when it got worse. When it
got better, it says so: `--update` writes the new values, which only ever
move the right way (`--force` writes a worse baseline: an owner's decision,
said in the commit). See docs/development.md ("Regression guards").

Usage:

  guard.py list
  guard.py check                  # the baseline files' format (cheap, CI)
  guard.py GUARD [--update] [--force] [options]
  guard.py all [--skip GUARD,...] # the heavy set of `just guard`, summed up

Guards:

  clippy-pedantic  warnings of clippy's pedantic group, per lint
  dead-code        the items scripts/dead-code-probe.sh reports
  alloc            the allocation tests: per frame, the update check's peak
                   heap (feature perf-stats, alone)
  idle             free when unused: threads, descriptors, wakeups, CPU and
                   memory of the idle binary on the fixture home (Xvfb)
  insn             ARMv7 instruction counts of the bench tests under qemu-arm
  coverage         the test suite under cargo-llvm-cov: line coverage floor,
                   failed tests rerun to tell flakes from failures
  flaky            the test suite, failed tests rerun (no coverage)
  fuzz             a short run of every fuzz target (scripts/fuzz.sh)

The measures depend on the compiler (clippy's lints, rustc's dead code
analysis, the code generated for the benches), so the guards build with
the toolchain pinned in `tools/guard/toolchain` (fuzz: nightly), recorded
in each baseline: a baseline taken with another toolchain is not compared
(bump the pin and refresh every baseline in the same commit).

Every guard prints one line `guard <name>: ok|FAILED|SKIPPED ...` last; a
guard skips only for a missing tool, and says which (`GUARD_REQUIRE=all`
or a list of guards makes those skips failures).
"""

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time
import tomllib
from collections import Counter
from datetime import datetime, timezone

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
BASELINES = os.path.join(ROOT, "tools", "guard", "baselines")
WORK = os.path.join(ROOT, "target", "guard")
FORMAT = 1
# The toolchain the measures are taken with (`rustup toolchain install
# <it> -c clippy,llvm-tools -t armv7-unknown-linux-musleabihf`).
with open(os.path.join(ROOT, "tools", "guard", "toolchain")) as _f:
    TOOLCHAIN = _f.read().strip()

ARMV7 = "armv7-unknown-linux-musleabihf"
# The DE10-Nano's features without FFmpeg (no FFmpeg build needed; the
# benches do not decode videos).
ARMV7_FEATURES = "mister-linux-update,music"

# The allocation tests (feature perf-stats, run alone: the counting
# allocator counts every thread): the per-frame ones must allocate nothing,
# the check for updates must stay within its peak heap.
# GUARD_ALLOC_TESTS (comma-separated) replaces the list.
ALLOC_TESTS = os.environ.get("GUARD_ALLOC_TESTS",
                             "animated_frames_allocate_nothing,half_size_frames_allocate_nothing,"
                             "page_frames_allocate_nothing,check_peak_heap_is_bounded").split(",")

# The bench tests counted under qemu-arm: (key, test, environment). The
# count is one frame's: the run with BENCH_N=1 minus the run with
# BENCH_N=0 (the setup alone). A `BENCH_N` in the environment runs that
# many frames instead and divides: a bench whose one frame is small next
# to the run-to-run noise of its setup (copy_from: about 50 k
# instructions a frame, the setup's count moving by up to 2.5 k between
# builds) is counted over ten.
BENCHES = [
    ("spans/system view", "bench_spans", {"BENCH_SPANS_ONLY": "1", "BENCH_SCENE": "system view"}),
    ("spans/game list", "bench_spans", {"BENCH_SPANS_ONLY": "1", "BENCH_SCENE": "game list"}),
    ("spans/batocera game list", "bench_spans", {"BENCH_SPANS_ONLY": "1", "BENCH_SCENE": "batocera game list"}),
    ("spans/game grid", "bench_spans", {"BENCH_SPANS_ONLY": "1", "BENCH_SCENE": "game grid"}),
    ("half/carousel", "bench_half_frame", {}),
    ("half/carbon slide", "bench_half_carbon_slide", {}),
    ("half/carbon slide, layer", "bench_half_carbon_slide_layer", {}),
    ("half/carbon slide, margin", "bench_half_carbon_slide_margin", {}),
    ("half/batocera slide", "bench_half_batocera_slide", {}),
    ("half/batocera slide, layer", "bench_half_batocera_slide_layer", {}),
    ("half/batocera static", "bench_half_batocera_static", {}),
    ("half/batocera static, layer", "bench_half_batocera_static", {"BENCH_BACKGROUND": "1"}),
    ("half/knulli slide", "bench_half_knulli_slide", {}),
    ("half/knulli slide, layer", "bench_half_knulli_slide", {"BENCH_BACKGROUND": "1"}),
    ("half/art-book slide", "bench_half_art_book_slide", {}),
    ("half/art-book tap", "bench_half_art_book_tap", {}),
    ("half/hypermax", "bench_half_hypermax", {}),
    ("motion/batocera native", "bench_motion_batocera_slide", {"BENCH_RUNG": "native"}),
    ("motion/batocera nearest", "bench_motion_batocera_slide", {"BENCH_RUNG": "nearest"}),
    ("motion/batocera columns", "bench_motion_batocera_slide", {"BENCH_RUNG": "columns"}),
    ("motion/art-book native", "bench_motion_art_book_slide", {"BENCH_RUNG": "native"}),
    ("motion/art-book nearest", "bench_motion_art_book_slide", {"BENCH_RUNG": "nearest"}),
    ("motion/art-book columns", "bench_motion_art_book_slide", {"BENCH_RUNG": "columns"}),
    ("motion/carbon columns", "bench_motion_carbon_slide", {"BENCH_RUNG": "columns"}),
    ("sprites/carbon slide", "bench_sprites_carbon_slide", {}),
    ("sprites/carbon slide, none", "bench_sprites_carbon_slide", {"BENCH_SPRITES": "0"}),
    ("menu/carbon", "bench_carbon_menu", {}),
    ("knulli/row", "bench_knulli_row", {}),
    ("glow_alpha", "bench_glow_alpha", {}),
    ("static_frame", "bench_static_frame", {}),
    ("triangles", "bench_triangles", {"BENCH_SPANS_ONLY": "1"}),
    ("raster/rows", "bench_raster_rows", {}),
    ("video_update/rgba", "bench_video_update", {}),
    ("video_update/argb", "bench_video_update", {"BENCH_MODE": "argb"}),
    ("sort_by_name", "bench_sort_by_name", {}),
    ("copy_from", "bench_copy_from", {"BENCH_N": "10"}),
    ("mip/1080p level", "bench_mip_level", {}),
]

# The fuzz targets (fuzz/Cargo.toml) and their run in `guard.py fuzz`.
FUZZ_TARGETS = ["gamelist", "es_systems", "es_settings", "es_input", "theme", "expand_command", "launch_command",
                "sevenz"]

# What the test suite runs with in `just test-host` (justfile).
TEST_ENV = {"ES_REFERENCE_STRICT": "1", "ES_REFERENCE_REQUIRED": "1", "MISTERSTATION_TESTS_REQUIRE": "dbus,7z,cjk"}


class Skip(Exception):
    """A tool is missing: the guard cannot run here."""


class Absent(Exception):
    """What the guard measures is not in this tree (yet): the allocation
    tests before the performance wave's merge. Not a missing tool, so
    `GUARD_REQUIRE` does not turn it into a failure."""


class Failed(Exception):
    """The guard could not measure (a build or a run failed)."""


# --- baselines -------------------------------------------------------------


def baseline_path(guard):
    return os.path.join(BASELINES, guard + ".json")


def load_baseline(guard):
    path = baseline_path(guard)
    if not os.path.exists(path):
        return None
    with open(path) as f:
        return json.load(f)


def git_commit():
    try:
        out = subprocess.run(
            ["git", "-C", ROOT, "rev-parse", "--short=8", "HEAD"], capture_output=True, text=True, check=True
        ).stdout.strip()
        dirty = subprocess.run(["git", "-C", ROOT, "status", "--porcelain", "--untracked-files=no"],
                               capture_output=True, text=True).stdout.strip()
        return out + ("-dirty" if dirty else "")
    except (OSError, subprocess.CalledProcessError):
        return "unknown"


def toolchain_version():
    """`rustc -V` of the pinned toolchain, or None when not installed."""
    p = subprocess.run(["rustup", "run", TOOLCHAIN, "rustc", "-V"], capture_output=True, text=True)
    return p.stdout.strip() if p.returncode == 0 else None


def pinned(**env):
    """The environment running cargo with the pinned toolchain (plus `env`);
    skips when it is not installed."""
    if shutil.which("rustup") is None:
        raise Skip("rustup not found: the guards build with the pinned toolchain")
    if toolchain_version() is None:
        raise Skip(f"toolchain {TOOLCHAIN} not installed (tools/guard/toolchain: rustup toolchain install "
                   f"{TOOLCHAIN} -c clippy,llvm-tools -t {ARMV7})")
    return dict(env, RUSTUP_TOOLCHAIN=TOOLCHAIN)


def save_baseline(guard, spec, values, note):
    os.makedirs(BASELINES, exist_ok=True)
    data = {
        "guard": guard,
        "format": FORMAT,
        "direction": spec["direction"],
        "tolerance": spec.get("tolerance", 0),
        "unit": spec.get("unit", ""),
        "taken": {
            "commit": git_commit(),
            "at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "toolchain": toolchain_version() or TOOLCHAIN,
            "note": note,
        },
        "values": dict(sorted(values.items())),
    }
    with open(baseline_path(guard), "w") as f:
        json.dump(data, f, indent=1, ensure_ascii=False)
        f.write("\n")


def compare(spec, base, current):
    """(regressions, improvements): lists of text lines.

    `direction` "down": lower is better (a missing key counts as 0, so a new
    lint or a new dead item is a regression, unless `new_ok`: a key the
    baseline does not have is then new); "up": higher is better (a
    floor). `tolerance` is relative (0.01: 1 %); `slack` an absolute
    difference below which nothing counts (the jitter of small measures)."""
    slack = spec.get("slack", 0)
    worse, better = [], []
    for key in sorted(set(base) | set(current)):
        # `key_tolerance`: a wider tolerance for the measures that move with
        # the code's layout alone
        tol = spec.get("key_tolerance", {}).get(key, spec.get("tolerance", 0))
        b, c = base.get(key), current.get(key)
        if spec["direction"] == "down":
            if b is None and spec.get("new_ok") and c is not None:
                # a measure the baseline does not have yet (a new bench):
                # reported, taken by the next --update
                better.append(f"{key}: new, {fmt(c)}")
                continue
            b = b if b is not None else 0
            c = c if c is not None else 0
            if c > b * (1 + tol) and c - b > slack:
                worse.append(f"{key}: {fmt(b)} -> {fmt(c)}")
            elif c < b and (tol == 0 or c < b * (1 - tol)) and b - c > slack:
                better.append(f"{key}: {fmt(b)} -> {fmt(c)}")
        else:
            if b is None:
                if c is not None:
                    better.append(f"{key}: new, {fmt(c)}")
                continue
            if c is None or c < b * (1 - tol) - 1e-9:
                worse.append(f"{key}: {fmt(b)} -> {fmt(c)}")
            elif c > b and (tol == 0 or c > b * (1 + tol)):
                better.append(f"{key}: {fmt(b)} -> {fmt(c)}")
    return worse, better


def fmt(v):
    if v is None:
        return "none"
    if isinstance(v, float):
        return f"{v:.2f}"
    return f"{v:,}"


def ratchet(guard, spec, current, args, note=""):
    """Compares `current` with the baseline, or writes it (`--update`)."""
    base = load_baseline(guard)
    if args.update:
        if base is not None and not args.force:
            worse, _ = compare(spec, base["values"], current)
            if worse:
                print(f"{guard}: refusing to write a worse baseline (--force to override):")
                for line in worse[:50]:
                    print("  " + line)
                return "FAILED", "baseline not updated: worse"
        save_baseline(guard, spec, current, note or args.note)
        return "ok", f"baseline written ({len(current)} values)"
    if base is not None and not args.update:
        taken_with = base["taken"].get("toolchain", "")
        measured_with = toolchain_version() or TOOLCHAIN
        if taken_with != measured_with:
            print(f"{guard}: baseline taken with {taken_with or 'an unrecorded toolchain'}, measured with "
                  f"{measured_with}: "
                  "refresh every baseline with the pin (--update --force)")
            return "FAILED", "baseline of another toolchain"
    if base is None:
        print(f"{guard}: no baseline ({os.path.relpath(baseline_path(guard), ROOT)}): run with --update")
        return "FAILED", "no baseline"
    worse, better = compare(spec, base["values"], current)
    for line in worse[:100]:
        print("  worse:  " + line)
    for line in better[:100]:
        print("  better: " + line)
    if worse:
        return "FAILED", f"{len(worse)} regressions"
    if better:
        return "ok", f"{len(better)} improvements: lower the baseline (--update)"
    return "ok", "as the baseline"


# --- helpers ---------------------------------------------------------------


def need(tool, what=None):
    if shutil.which(tool) is None:
        raise Skip(f"{tool} not found{': ' + what if what else ''}")


def run(cmd, env=None, cwd=ROOT, log=None, check=True, capture=True):
    """Runs `cmd`; its output (also appended to `log`)."""
    full_env = dict(os.environ, **(env or {}))
    print("$ " + " ".join(cmd), file=sys.stderr, flush=True)
    p = subprocess.run(cmd, cwd=cwd, env=full_env, stdout=subprocess.PIPE if capture else None,
                       stderr=subprocess.STDOUT if capture else None, text=True, errors="replace")
    out = p.stdout or ""
    if log:
        with open(log, "a") as f:
            f.write(out)
    if check and p.returncode != 0:
        sys.stderr.write(out[-6000:])
        raise Failed(f"{cmd[0]} {' '.join(cmd[1:3])}... exited with {p.returncode}")
    return out, p.returncode


def cargo_messages(out):
    for line in out.splitlines():
        if line.startswith("{"):
            try:
                yield json.loads(line)
            except ValueError:
                continue


def test_executables(out, kind=None):
    """The test binaries of a `--message-format=json` build."""
    exes = []
    for m in cargo_messages(out):
        if m.get("reason") == "compiler-artifact" and m.get("executable") and m["profile"]["test"]:
            if kind is None or kind in m["target"]["kind"]:
                exes.append(m["executable"])
    return exes


def full_test_name(exe, short, env=None, wrapper=()):
    """The path of test `short` (`a::b::short`) in `exe`, or None."""
    out = subprocess.run(list(wrapper) + [exe, "--list", "--include-ignored"], capture_output=True, text=True,
                         env=dict(os.environ, **(env or {}))).stdout
    names = [line.split(": test")[0] for line in out.splitlines() if line.endswith(": test")]
    found = [n for n in names if n == short or n.endswith("::" + short)]
    return found[0] if found else None


# --- clippy-pedantic -------------------------------------------------------


def guard_clippy_pedantic(args):
    need("cargo")
    out, _ = run(["cargo", "clippy", "--all-targets", "--message-format=json", "--", "-W", "clippy::pedantic"],
                 env=pinned(CARGO_TARGET_DIR=os.path.join(WORK, "clippy")))
    seen = set()
    counts = Counter()
    for m in cargo_messages(out):
        if m.get("reason") != "compiler-message":
            continue
        msg = m["message"]
        code = (msg.get("code") or {}).get("code") or ""
        if msg.get("level") != "warning" or not code.startswith("clippy::"):
            continue
        span = next((s for s in msg["spans"] if s["is_primary"]), None)
        where = (span["file_name"], span["line_start"], span["column_start"]) if span else None
        if (code, where) in seen:  # the lib and its test build report it twice
            continue
        seen.add((code, where))
        counts[code] += 1
    print(f"clippy-pedantic: {sum(counts.values())} warnings, {len(counts)} lints")
    return ratchet("clippy-pedantic", {"direction": "down", "unit": "warnings"}, dict(counts), args)


# --- dead-code -------------------------------------------------------------


def guard_dead_code(args):
    need("cargo")
    need("rsync", "scripts/dead-code-probe.sh copies the crate with it")
    out, _ = run(["sh", "-c", "scripts/dead-code-probe.sh 2>/dev/null"], env=pinned())
    items = Counter()
    for line in out.splitlines():
        m = re.match(r"^(\S+):\d+ (.*)$", line)
        if m:
            # (without the line: an edit above an item does not move it)
            items[f"{m.group(1)} {m.group(2)}"] += 1
    print(f"dead-code: {sum(items.values())} items")
    return ratchet("dead-code", {"direction": "down", "unit": "items"}, dict(items), args)


# --- alloc -----------------------------------------------------------------


def guard_alloc(args):
    need("cargo")
    # (no build for tests that are not in the tree)
    src = subprocess.run(["grep", "-rhoE", r"fn (" + "|".join(ALLOC_TESTS) + r")\(", os.path.join(ROOT, "src")],
                         capture_output=True, text=True).stdout
    if not src:
        raise Absent(f"not in this tree: {', '.join(ALLOC_TESTS)}")
    env = pinned(CARGO_TARGET_DIR=os.path.join(WORK, "perf-stats"))
    out, _ = run(["cargo", "test", "--lib", "--features", "perf-stats", "--no-run",
                  "--message-format=json"], env=env)
    exes = test_executables(out, "lib")
    if not exes:
        raise Failed("no library test binary")
    exe = exes[0]
    missing, ran = [], []
    for short in ALLOC_TESTS:
        name = full_test_name(exe, short)
        if name is None:
            missing.append(short)
            continue
        # alone: the counting allocator sees every thread of the process
        res, code = run([exe, "--exact", name, "--include-ignored", "--test-threads=1"], check=False)
        if code != 0 or "1 passed" not in res:
            sys.stderr.write(res[-4000:])
            return "FAILED", f"{short} allocates (or failed)"
        ran.append(short)
    if missing and not ran:
        raise Absent(f"not in this tree: {', '.join(missing)}")
    note = f"; not in this tree: {', '.join(missing)}" if missing else ""
    return "ok", f"{len(ran)} tests allocate nothing{note}"


# --- idle (free when unused) -----------------------------------------------


def proc_sample(pid):
    with open(f"/proc/{pid}/status") as f:
        status = dict(line.split(":", 1) for line in f if ":" in line)
    with open(f"/proc/{pid}/stat") as f:
        fields = f.read().rsplit(")", 1)[1].split()
    ticks = int(fields[11]) + int(fields[12])  # utime + stime
    ctxt = 0
    for task in os.listdir(f"/proc/{pid}/task"):
        try:
            with open(f"/proc/{pid}/task/{task}/status") as f:
                for line in f:
                    if line.startswith(("voluntary_ctxt_switches", "nonvoluntary_ctxt_switches")):
                        ctxt += int(line.split(":")[1])
        except OSError:
            pass
    return {
        "threads": int(status["Threads"]),
        "fds": len(os.listdir(f"/proc/{pid}/fd")),
        "rss_kb": int(status["VmRSS"].split()[0]),
        "ticks": ticks,
        "ctxt": ctxt,
    }


def guard_idle(args):
    need("cargo")
    need("xvfb-run", "Debian package xvfb")
    out, _ = run(["cargo", "build", "--message-format=json"], env=pinned())
    exe = next((m["executable"] for m in cargo_messages(out)
                if m.get("reason") == "compiler-artifact" and m.get("executable")
                and m["target"]["name"] == "misterstation" and "bin" in m["target"]["kind"]), None)
    if exe is None:
        raise Failed("no binary built")
    home = os.path.join(WORK, "idle-home")
    shutil.rmtree(home, ignore_errors=True)
    shutil.copytree(os.path.join(ROOT, "tools", "es-reference", "fixtures", "home"), home)
    runtime = os.path.join(WORK, "idle-runtime")
    os.makedirs(runtime, exist_ok=True)
    env = dict(os.environ, XDG_RUNTIME_DIR=runtime, XMODIFIERS="@im=none", SDL_AUDIODRIVER="dummy",
               LIBGL_ALWAYS_SOFTWARE="1")
    env.pop("WAYLAND_DISPLAY", None)
    pidfile = os.path.join(WORK, "idle.pid")
    if os.path.exists(pidfile):
        os.remove(pidfile)
    inner = '"$@" & echo $! >"$PIDFILE"; wait'
    env["PIDFILE"] = pidfile
    proc = subprocess.Popen(["xvfb-run", "-a", "-s", "-screen 0 1280x720x24", "sh", "-c", inner, "sh",
                             exe, "--home", home, "--windowed", "--resolution", "1280", "720", "--no-splash"],
                            cwd=ROOT, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                            start_new_session=True)
    try:
        deadline = time.time() + 30
        while not os.path.exists(pidfile) and time.time() < deadline:
            time.sleep(0.1)
        time.sleep(0.2)
        with open(pidfile) as f:
            pid = int(f.read().strip())
        # started, systems loaded, the first transitions over: idle
        time.sleep(args.settle)
        if proc.poll() is not None:
            raise Failed("misterstation exited early")
        a = proc_sample(pid)
        time.sleep(args.window)
        b = proc_sample(pid)
    finally:
        try:
            os.killpg(proc.pid, signal.SIGTERM)
        except OSError:
            pass
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
    hz = os.sysconf("SC_CLK_TCK")
    values = {
        "threads": b["threads"],
        "fds": b["fds"],
        "rss_kb": b["rss_kb"],
        "wakeups_per_s": round((b["ctxt"] - a["ctxt"]) / args.window, 1),
        "cpu_ms_per_s": round((b["ticks"] - a["ticks"]) * 1000 / hz / args.window, 1),
    }
    print("idle: " + ", ".join(f"{k} {v}" for k, v in values.items()))
    # The counts are exact; the rates and the memory vary from run to run
    # and from machine to machine (25 %): on a CI runner (`CI` set), whose
    # machine is not the baseline's, they are only shown.
    spec = {"direction": "down", "tolerance": 0.25, "unit": "idle process"}
    base = load_baseline("idle")
    exact = {k: values[k] for k in ("threads", "fds")}
    loose = {k: v for k, v in values.items() if k not in exact}
    if not args.update and base is not None:
        worse, _ = compare({"direction": "down"}, {k: base["values"].get(k, 0) for k in exact}, exact)
        if worse:
            for line in worse:
                print("  worse:  " + line)
            return "FAILED", f"{len(worse)} regressions (threads, descriptors)"
        loose_worse = compare(spec, {k: base["values"].get(k, 0) for k in loose}, loose)[0]
        if os.environ.get("CI"):
            for line in loose_worse:
                print("  worse (not checked on CI):  " + line)
            return "ok", "threads and descriptors as the baseline (rates not checked on CI)"
        if loose_worse and args.retries > 0:
            # a busy machine: measure again before failing
            args.retries -= 1
            return guard_idle(args)
    return ratchet("idle", spec, values, args)


# --- insn (qemu-arm instruction counts) ------------------------------------


# Two builds of the same code differ by up to 0.5 %, and two runs of the
# same binary by up to ~2,000 instructions (allocator and hash state): 1 %
# and 1,000 instructions.
# `video_update/argb` (about 170,000 instructions, its loop a few dozen
# instructions a pixel) moves by up to 2 % with the layout of code it does
# not use (2026-11-21 to 11-28: 171,880, 175,131, 171,970, 169,314, 172,059
# with no video code changed): 3 % for it (owner's decision, 2026-11-28).
# A bench new to `BENCHES` is reported as new until the baseline is
# refreshed on the integrator's machine (counts compare only from the same
# qemu).
INSN_SPEC = {"direction": "down", "tolerance": 0.01, "slack": 1000, "unit": "ARMv7 instructions per frame",
             "new_ok": True, "key_tolerance": {"video_update/argb": 0.03}}


def count_qemu(cmd, env):
    """Guest instructions of `cmd` under qemu-arm: each translated block's
    instructions (`-d in_asm`) times its executions (`-d exec`, chaining
    off so that every execution is logged)."""
    p = subprocess.Popen(["qemu-arm", "-d", "in_asm,exec,nochain", "-D", "/dev/stdout"] + cmd,
                         stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=dict(os.environ, **env), cwd=ROOT)
    insns, execs = {}, Counter()
    cur, n = None, 0
    for raw in p.stdout:
        if raw.startswith(b"Trace"):
            # Trace 0: 0x7f... [00000480/0000000000381700/00000000/00000200]
            try:
                execs[int(raw.split(b"/", 2)[1], 16)] += 1
            except (IndexError, ValueError):
                pass
            continue
        if raw.startswith(b"IN:"):
            if cur is not None:
                insns[cur] = n
            cur, n = None, 0
            continue
        if raw.startswith(b"0x"):
            if cur is None:
                cur = int(raw[2:raw.index(b":")], 16)
            n += 1
    if cur is not None:
        insns[cur] = n
    if p.wait() != 0:
        raise Failed(f"{' '.join(cmd)} failed under qemu-arm")
    return sum(insns.get(pc, 0) * c for pc, c in execs.items())


def guard_insn(args):
    need("qemu-arm", "Debian package qemu-user")
    zigbuild = shutil.which("cargo-zigbuild") or os.path.expanduser("~/.cargo/bin/cargo-zigbuild")
    if not os.path.exists(zigbuild):
        raise Skip("cargo-zigbuild not found")
    zig = os.environ.get("CARGO_ZIGBUILD_ZIG_PATH", "python-zig")
    need(zig.split()[0], "zig for cargo-zigbuild")
    env = pinned(CARGO_TARGET_DIR=os.path.join(WORK, "armv7"), CARGO_ZIGBUILD_ZIG_PATH=zig)
    targets = subprocess.run(["rustup", "target", "list", "--installed", "--toolchain", TOOLCHAIN],
                             capture_output=True, text=True).stdout
    if ARMV7 not in targets.split():
        raise Skip(f"Rust target {ARMV7} not installed for {TOOLCHAIN}")
    # The repository's flags for the target (.cargo/config.toml) plus
    # `+neon`: rustc 1.97 does not enable NEON for the inline assembly of a
    # test build from `target-cpu=cortex-a9` alone (binaries are fine; the
    # code generated is the same, see the config's comment). The variable
    # replaces the config's flags, hence the copy.
    with open(os.path.join(ROOT, ".cargo", "config.toml"), "rb") as f:
        flags = tomllib.load(f)["target"][ARMV7]["rustflags"]
    env["CARGO_TARGET_" + ARMV7.upper().replace("-", "_") + "_RUSTFLAGS"] = " ".join(
        flags + ["-C", "target-feature=+neon"])
    out, _ = run([zigbuild, "zigbuild", "--release", "--lib", "--tests", "--target", ARMV7, "--no-default-features",
                  "--features", ARMV7_FEATURES, "--message-format=json"],
                 env=env)
    exes = test_executables(out, "lib")
    if not exes:
        raise Failed("no armv7 library test binary")
    exe = exes[0]
    wrapper = ("qemu-arm",)
    values, missing = {}, []
    for key, short, env in BENCHES:
        if args.only and not any(o in key for o in args.only.split(",")):
            continue
        name = full_test_name(exe, short, wrapper=wrapper)
        if name is None:
            missing.append(short)
            continue
        cmd = [exe, "--ignored", "--exact", name, "--test-threads=1", "--nocapture"]
        frames = int(env.get("BENCH_N", "1"))
        setup = count_qemu(cmd, dict(env, BENCH_N="0"))
        total = count_qemu(cmd, dict(env, BENCH_N=str(frames)))
        values[key] = (total - setup) // frames
        print(f"insn: {key}: {values[key]:,} instructions", flush=True)
    if missing:
        print(f"insn: benches not in this tree: {', '.join(sorted(set(missing)))}")
    if args.only and not args.update:
        base = (load_baseline("insn") or {"values": {}})["values"]
        base = {k: v for k, v in base.items() if k in values}
        worse, better = compare(INSN_SPEC, base, values)
        for line in worse + better:
            print("  " + line)
        return ("FAILED" if worse else "ok"), f"{len(values)} benches (--only)"
    return ratchet("insn", INSN_SPEC, values, args)


# --- tests: coverage and flaky reruns --------------------------------------


def failed_tests(out):
    """[(binary, test)] of a libtest run's output (cargo's "Running" lines
    name the binary)."""
    failed, binary = [], None
    for line in out.splitlines():
        m = re.match(r"^\s+Running (?:unittests )?\S+ \((.+)\)$", line)
        if m:
            binary = m.group(1)
            continue
        m = re.match(r"^test (\S+) \.\.\. FAILED$", line)
        if m and binary:
            failed.append((binary, m.group(1)))
    return failed


def rerun(failed, times, env):
    """Splits the failed tests into flakes (a rerun passed) and failures."""
    flakes, failures = [], []
    for binary, name in failed:
        exe = binary if os.path.isabs(binary) else os.path.join(ROOT, binary)
        passes = 0
        for _ in range(times):
            p = subprocess.run([exe, "--exact", name], cwd=ROOT, env=dict(os.environ, **env),
                               capture_output=True, text=True)
            passes += p.returncode == 0 and "1 passed" in p.stdout
        (flakes if passes else failures).append(f"{name} ({os.path.basename(exe)}): passed {passes}/{times} reruns")
    return flakes, failures


def report_tests(failed, flakes, failures):
    path = os.path.join(WORK, "flaky.txt")
    with open(path, "a") as f:
        stamp = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        for line in flakes:
            f.write(f"{stamp} {git_commit()} {line}\n")
    for line in flakes:
        print("  flaky:   " + line)
    for line in failures:
        print("  failure: " + line)


def guard_flaky(args):
    need("cargo")
    log = os.path.join(WORK, "flaky-tests.log")
    if os.path.exists(log):
        os.remove(log)
    out, _ = run(["cargo", "test", "--no-fail-fast"], env=pinned(**TEST_ENV), check=False, log=log)
    failed = failed_tests(out)
    if not failed and "test result: FAILED" in out:
        raise Failed("the test build or a doctest failed")
    flakes, failures = rerun(failed, args.reruns, TEST_ENV)
    report_tests(failed, flakes, failures)
    if failures:
        return "FAILED", f"{len(failures)} failures, {len(flakes)} flaky"
    return "ok", f"no failure, {len(flakes)} flaky (target/guard/flaky.txt)" if flakes else "no failure"


def guard_coverage(args):
    need("cargo")
    env = pinned(**TEST_ENV)
    if subprocess.run(["cargo", "llvm-cov", "--version"], capture_output=True,
                      env=dict(os.environ, **env)).returncode != 0:
        raise Skip("cargo-llvm-cov not found (cargo install cargo-llvm-cov)")
    llvm_tools = subprocess.run(["rustup", "component", "list", "--installed", "--toolchain", TOOLCHAIN],
                                capture_output=True, text=True).stdout
    if "llvm-tools" not in llvm_tools:
        raise Skip(f"llvm-tools not installed for {TOOLCHAIN} (rustup component add llvm-tools --toolchain "
                   f"{TOOLCHAIN})")
    # what earlier runs left would be measured with this one: their profiles,
    # and their programs when a change of the dependencies renamed them
    run(["cargo", "llvm-cov", "clean", "--workspace"], env=env)
    log = os.path.join(WORK, "coverage-tests.log")
    if os.path.exists(log):
        os.remove(log)
    out, _ = run(["cargo", "llvm-cov", "--no-report", "--no-fail-fast"], env=env, check=False, log=log)
    passed = sum(int(n) for n in re.findall(r"^test result: \w+\. (\d+) passed", out, re.M))
    print(f"coverage: {passed} tests passed (output in {os.path.relpath(log, ROOT)})")
    failed = failed_tests(out)
    if not failed and "test result: FAILED" in out:
        raise Failed("the test build or a doctest failed")
    # (the reruns write their profiles aside: not counted)
    flakes, failures = rerun(failed, args.reruns,
                             dict(env, LLVM_PROFILE_FILE=os.path.join(WORK, "rerun-%p.profraw")))
    report_tests(failed, flakes, failures)
    rep, _ = run(["cargo", "llvm-cov", "report", "--json", "--summary-only"], env=env)
    start = rep.index("{")
    totals = json.loads(rep[start:])["data"][0]["totals"]
    values = {k: round(totals[k]["percent"], 2) for k in ("lines", "functions", "regions")}
    print("coverage: " + ", ".join(f"{k} {v} %" for k, v in values.items()))
    if failures:
        return "FAILED", f"{len(failures)} failures, {len(flakes)} flaky"
    # (a floor: 0.2 point of noise from the timing-dependent paths)
    status, detail = ratchet("coverage", {"direction": "up", "tolerance": 0.003, "unit": "percent"}, values, args)
    if flakes:
        detail += f"; {len(flakes)} flaky (target/guard/flaky.txt)"
    return status, detail


# --- fuzz ------------------------------------------------------------------


def guard_fuzz(args):
    if subprocess.run(["cargo", "+nightly", "fuzz", "--version"], capture_output=True).returncode != 0:
        raise Skip("cargo-fuzz or the nightly toolchain not found (cargo install cargo-fuzz)")
    bad = []
    for target in FUZZ_TARGETS:
        _, code = run([os.path.join(ROOT, "scripts", "fuzz.sh"), target, str(args.seconds)], check=False,
                      capture=False)
        if code != 0:
            bad.append(target)
    if bad:
        return "FAILED", f"crashes in {', '.join(bad)} (target/fuzz/artifacts)"
    return "ok", f"{len(FUZZ_TARGETS)} targets, {args.seconds} s each"


# --- check (the baselines' format: cheap) ----------------------------------


def guard_check(args):
    problems = []
    names = set(GUARDS)
    for name in sorted(os.listdir(BASELINES)) if os.path.isdir(BASELINES) else []:
        path = os.path.join(BASELINES, name)
        try:
            with open(path) as f:
                data = json.load(f)
        except ValueError as e:
            problems.append(f"{name}: not JSON ({e})")
            continue
        guard = name[:-5] if name.endswith(".json") else name
        if guard not in names:
            problems.append(f"{name}: no such guard")
        if data.get("guard") != guard or data.get("format") != FORMAT:
            problems.append(f"{name}: guard or format field wrong")
        if data.get("direction") not in ("down", "up"):
            problems.append(f"{name}: direction")
        if not isinstance(data.get("values"), dict) or not all(
                isinstance(v, (int, float)) for v in data["values"].values()):
            problems.append(f"{name}: values must map names to numbers")
        taken = data.get("taken") or {}
        if not re.match(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$", taken.get("at", "")) or not taken.get("commit"):
            problems.append(f"{name}: taken.at (UTC) and taken.commit required")
        if not taken.get("toolchain"):
            problems.append(f"{name}: taken.toolchain required (the toolchain the measure was taken with)")
    for p in problems:
        print("  " + p)
    return ("FAILED", f"{len(problems)} problems") if problems else ("ok", "baseline files well formed")


GUARDS = {
    "clippy-pedantic": guard_clippy_pedantic,
    "dead-code": guard_dead_code,
    "alloc": guard_alloc,
    "idle": guard_idle,
    "insn": guard_insn,
    "coverage": guard_coverage,
    "flaky": guard_flaky,
    "fuzz": guard_fuzz,
}
# `guard.py all`: flaky is part of coverage's run
ALL = ["clippy-pedantic", "dead-code", "alloc", "idle", "insn", "coverage", "fuzz"]


def required(name):
    req = os.environ.get("GUARD_REQUIRE", "")
    return req == "all" or name in req.split(",")


def run_guard(name, args):
    start = time.time()
    try:
        status, detail = (guard_check if name == "check" else GUARDS[name])(args)
    except Skip as e:
        status, detail = ("FAILED" if required(name) else "SKIPPED"), str(e)
    except Absent as e:
        status, detail = "SKIPPED", str(e)
    except Failed as e:
        status, detail = "FAILED", str(e)
    line = f"guard {name}: {status} ({detail}, {time.time() - start:.0f} s)"
    print(line, flush=True)
    return status, line


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("guard", choices=["list", "check", "all"] + list(GUARDS))
    p.add_argument("--update", action="store_true", help="write the measured values as the baseline")
    p.add_argument("--force", action="store_true", help="with --update: write a worse baseline too")
    p.add_argument("--note", default="", help="with --update: a note kept in the baseline")
    p.add_argument("--skip", default="", help="all: guards left out, comma-separated")
    p.add_argument("--only", default="", help="insn: the benches whose key holds one of these")
    p.add_argument("--reruns", type=int, default=3, help="coverage, flaky: reruns of a failed test")
    p.add_argument("--seconds", type=int, default=20, help="fuzz: seconds per target")
    p.add_argument("--settle", type=float, default=8, help="idle: seconds before measuring")
    p.add_argument("--window", type=float, default=5, help="idle: seconds measured")
    p.add_argument("--retries", type=int, default=1, help="idle: measures again before failing")
    args = p.parse_args()
    os.makedirs(WORK, exist_ok=True)
    # as the justfile sets them (run directly too): a new commit alone
    # recompiles nothing
    for key, value in (("MISTERSTATION_GIT_SHA", "verify"), ("CARGO_INCREMENTAL", "0"),
                       ("CARGO_ZIGBUILD_ZIG_PATH", "python-zig")):
        os.environ.setdefault(key, value)
    if args.guard == "list":
        for name in GUARDS:
            base = load_baseline(name)
            if name in ("alloc", "flaky", "fuzz"):
                taken = "pass or fail, no baseline"
            else:
                taken = f"baseline {base['taken']['commit']} {base['taken']['at']}" if base else "no baseline yet"
            print(f"{name:16} {taken}")
        return 0
    if args.guard != "all":
        status, _ = run_guard(args.guard, args)
        return 1 if status == "FAILED" else 0
    skip = set(filter(None, args.skip.split(",")))
    lines, status = [], 0
    for name in ALL:
        if name in skip:
            lines.append(f"guard {name}: SKIPPED (--skip)")
            continue
        s, line = run_guard(name, args)
        lines.append(line)
        status |= s == "FAILED"
    print("== guards")
    print("\n".join(lines))
    return status


if __name__ == "__main__":
    sys.exit(main())
