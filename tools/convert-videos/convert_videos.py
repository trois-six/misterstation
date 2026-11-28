#!/usr/bin/env python3
"""Convert videos for MiSTerStation on the MiSTer (DE10-Nano).

Run on a computer (Linux, Windows or macOS) over a MiSTer SD card, a USB
drive or a copy of the media folders. Each video is re-encoded in place
to a format the DE10-Nano decodes cheaply, under the same name and in the
same container, so that gamelist.xml files and themes stay valid:

  * MPEG-2 video (ffmpeg's mpeg2video) at constant quality q5, a key
    frame every 10 seconds, no B-frames;
  * pictures larger than 960x540 scaled down to fit 960x540, keeping the
    aspect, even sizes; smaller ones keep their size (odd sizes rounded
    down to even);
  * the audio copied as it is (re-encoded only when the container
    refuses a copy);
  * .mp4, .m4v, .mov, .mkv and .avi files; a file whose first video
    stream is already MPEG-2 is skipped, so running the tool again only
    converts what is new.

The original is replaced once the new file is written next to it,
verified (a full decode, the same duration) and flushed to the drive. The
change cannot be undone unless --keep-originals moves the originals into
a folder first. An interrupted run (power cut, unplugged drive, Ctrl+C)
is finished or cleaned up by the next run.

Usage:

  convert_videos.py [options] FOLDER...
  convert_videos.py [options] --es-home PATH/.emulationstation [FOLDER...]

  --dry-run             list what would change, change nothing
  --keep-originals DIR  move each original into DIR instead of deleting it
  --jobs N              videos converted at the same time (default: CPUs)
  --es-home PATH        also convert the videos named by the gamelists
                        (<video>) of this .emulationstation folder and
                        those of its themes
  --path-map FROM=TO    read a path of the gamelists or es_systems.cfg
                        starting with FROM (a MiSTer path, /media/usb0)
                        under TO on this computer; /media/fat is found by
                        itself when the home is on the SD card
  --ffmpeg, --ffprobe   the programs to use (default: found on the PATH)

Needs Python 3.8 or newer and FFmpeg 4.0 or newer (ffmpeg and ffprobe).
Nothing is downloaded: the tool never uses the network.

The user guide is docs/video-conversion.md in MiSTerStation's
repository; the format's measurements are in
docs/research/mister-video-reencoding.md.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor, as_completed
from fractions import Fraction

# --- The format (docs/research/decisions.md, "Video re-encoding") ---------

MAX_WIDTH = 960
MAX_HEIGHT = 540
QUALITY = 5  # mpeg2video -q:v
KEYFRAME_SECONDS = 10
DEFAULT_FPS = 30
DURATION_TOLERANCE = 0.5  # seconds
MIN_FFMPEG = (4, 0)

# extension -> (muxer, +faststart, audio codec when a copy is refused)
CONTAINERS = {
    ".mp4": ("mp4", True, "aac"),
    # the ipod muxer refuses MPEG-2: the mp4 muxer under the .m4v name
    ".m4v": ("mp4", True, "aac"),
    ".mov": ("mov", True, "aac"),
    ".mkv": ("matroska", False, "mp2"),
    ".avi": ("avi", False, "mp2"),
}
AUDIO_BITRATE = {"aac": "128k", "mp2": "192k"}
AUDIO_NAME = {"aac": "AAC", "mp2": "MP2"}
# containers that cannot hold MPEG-2 video: left as they are
UNSUPPORTED = (".webm", ".flv", ".ogv")

TMP_SUFFIX = ".mstmp"  # longer than the name: renamed in place on FAT
DONE_CODEC = "mpeg2video"

# folders of the operating systems, never walked
SYSTEM_DIRS = {
    "$RECYCLE.BIN", "System Volume Information", ".Trashes", ".Spotlight-V100",
    ".fseventsd", ".TemporaryItems", ".DocumentRevisions-V100",
}

# --- Small helpers ----------------------------------------------------------

IS_WINDOWS = os.name == "nt"


class Fatal(Exception):
    """An error that stops the run (exit status 2)."""


def human_size(n):
    for unit in ("B", "KB", "MB", "GB"):
        if abs(n) < 1000 or unit == "GB":
            return f"{n:.1f} {unit}" if unit != "B" else f"{n} B"
        n /= 1000.0
    return f"{n:.1f} GB"


def norm_key(path):
    return os.path.normcase(os.path.realpath(path))


def video_ext(path):
    return os.path.splitext(path)[1].lower()


def is_metadata_file(name):
    # macOS writes ._NAME next to files on FAT and exFAT drives
    return name.startswith("._")


# --- FFmpeg -----------------------------------------------------------------


class Tools:
    """The ffmpeg and ffprobe programs, checked once."""

    def __init__(self, ffmpeg, ffprobe):
        self.ffmpeg = ffmpeg
        self.ffprobe = ffprobe
        self.version = None


def parse_version(text):
    """FFmpeg's version from `ffmpeg -version`'s first line, None when it
    is a snapshot build named by a date or a commit."""
    first = text.splitlines()[0] if text else ""
    m = re.search(r"version\s+n?(\d+)\.(\d+)", first)
    if not m:
        return None
    return (int(m.group(1)), int(m.group(2)))


INSTALL_HINT = (
    "Install FFmpeg 4.0 or newer:\n"
    "  Windows:        winget install Gyan.FFmpeg   (then open a new terminal)\n"
    "  macOS:          brew install ffmpeg\n"
    "  Debian, Ubuntu: sudo apt install ffmpeg\n"
    "  Fedora:         sudo dnf install ffmpeg\n"
    "or give the programs with --ffmpeg PATH and --ffprobe PATH."
)


def find_tools(ffmpeg_arg=None, ffprobe_arg=None):
    """Finds and checks ffmpeg and ffprobe; raises Fatal with a clear
    message when one is missing, too old or lacks what the format needs."""
    ffmpeg = ffmpeg_arg or shutil.which("ffmpeg")
    if ffprobe_arg:
        ffprobe = ffprobe_arg
    elif ffmpeg_arg:
        # next to the given ffmpeg, else on the PATH
        base = os.path.join(os.path.dirname(ffmpeg_arg), "ffprobe")
        ffprobe = shutil.which(base) or shutil.which(base + ".exe") or shutil.which("ffprobe")
    else:
        ffprobe = shutil.which("ffprobe")
    for name, prog in (("ffmpeg", ffmpeg), ("ffprobe", ffprobe)):
        if not prog:
            raise Fatal(f"{name} was not found.\n{INSTALL_HINT}")
    tools = Tools(ffmpeg, ffprobe)
    for name, prog in (("ffmpeg", ffmpeg), ("ffprobe", ffprobe)):
        try:
            out = subprocess.run([prog, "-hide_banner", "-version"], check=False,
                                 capture_output=True, text=True, errors="replace", timeout=60)
        except (OSError, subprocess.TimeoutExpired) as e:
            raise Fatal(f"{name} ({prog}) cannot be run: {e}\n{INSTALL_HINT}")
        if out.returncode != 0:
            raise Fatal(f"{name} ({prog}) does not work: {out.stderr.strip()}\n{INSTALL_HINT}")
        version = parse_version(out.stdout)
        if version is not None and version < MIN_FFMPEG:
            raise Fatal(f"{name} {version[0]}.{version[1]} is too old.\n{INSTALL_HINT}")
        if name == "ffmpeg":
            tools.version = version
    # the encoder and the muxers the format writes
    caps = {}
    for kind in ("encoders", "muxers"):
        out = subprocess.run([ffmpeg, "-hide_banner", "-" + kind], check=False,
                             capture_output=True, text=True, errors="replace", timeout=60)
        caps[kind] = set()
        for line in out.stdout.splitlines():
            words = line.split()
            if len(words) >= 2:
                caps[kind].update(words[1].split(","))
    missing = [e for e in ("mpeg2video",) if e not in caps["encoders"]]
    missing += [m for m in ("mp4", "mov", "matroska", "avi") if m not in caps["muxers"]]
    if missing:
        raise Fatal(f"this ffmpeg ({ffmpeg}) lacks {', '.join(missing)}: use a full FFmpeg "
                    f"build.\n{INSTALL_HINT}")
    return tools


def run_process(cmd, registry=None):
    """Runs cmd and returns (returncode, stderr). A registry (Run) can kill
    it when the run is interrupted."""
    proc = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE)
    if registry is not None:
        registry.add(proc)
    try:
        out, err = proc.communicate()
    finally:
        if registry is not None:
            registry.remove(proc)
    return proc.returncode, out.decode("utf-8", "replace"), err.decode("utf-8", "replace")


def probe(tools, path, registry=None):
    """ffprobe's streams and format of path, or raises ValueError."""
    cmd = [tools.ffprobe, "-v", "error", "-of", "json", "-show_streams", "-show_format", path]
    rc, out, err = run_process(cmd, registry)
    if rc != 0:
        raise ValueError(last_line(err) or f"ffprobe failed ({rc})")
    try:
        data = json.loads(out)
    except ValueError:
        raise ValueError("ffprobe's output cannot be read")
    if "format" not in data:
        raise ValueError(last_line(err) or "not a media file")
    return data


def last_line(text):
    lines = [line.strip() for line in text.splitlines() if line.strip()]
    return lines[-1] if lines else ""


def first_video(info):
    """The first video stream that is not a cover picture, or None."""
    for s in info.get("streams", []):
        if s.get("codec_type") == "video" and not s.get("disposition", {}).get("attached_pic"):
            return s
    return None


def audio_streams(info):
    return [s for s in info.get("streams", []) if s.get("codec_type") == "audio"]


def duration(info):
    """The file's duration in seconds, or None."""
    try:
        d = float(info.get("format", {}).get("duration"))
        if d > 0:
            return d
    except (TypeError, ValueError):
        pass
    best = None
    for s in info.get("streams", []):
        try:
            d = float(s.get("duration"))
        except (TypeError, ValueError):
            continue
        best = d if best is None else max(best, d)
    return best


def rate(text):
    try:
        r = Fraction(text)
    except (TypeError, ValueError, ZeroDivisionError):
        return None
    return r if 0 < r <= 240 else None


def frames_per_second(stream):
    """The stream's frame rate, rounded (the owner's command rounds
    r_frame_rate; avg_frame_rate first, it is the real one)."""
    for key in ("avg_frame_rate", "r_frame_rate"):
        r = rate(stream.get(key))
        if r is not None:
            return max(1, int(r + Fraction(1, 2)))
    return DEFAULT_FPS


def rotation(stream):
    """The display rotation in degrees (ffmpeg rotates the pictures)."""
    for side in stream.get("side_data_list", []) or []:
        if "rotation" in side:
            try:
                return int(float(side["rotation"])) % 360
            except (TypeError, ValueError):
                pass
    try:
        return int(stream.get("tags", {}).get("rotate", 0)) % 360
    except (TypeError, ValueError):
        return 0


def target_size(width, height):
    """The output size: larger than 960x540 in either dimension scaled
    down to fit 960x540, keeping the aspect; otherwise kept; even sizes."""
    if width > MAX_WIDTH or height > MAX_HEIGHT:
        factor = min(Fraction(MAX_WIDTH, width), Fraction(MAX_HEIGHT, height))
        w = int(width * factor / 2) * 2
        h = int(height * factor / 2) * 2
    else:
        w, h = width - width % 2, height - height % 2
    return max(2, w), max(2, h)


def display_size(stream):
    w, h = int(stream.get("width") or 0), int(stream.get("height") or 0)
    if rotation(stream) in (90, 270):
        w, h = h, w
    return w, h


def encode_command(tools, src, dst, ext, stream, info, threads, audio=None):
    """The ffmpeg command converting src into dst (the owner's command:
    `-map 0:v:0 -map 0:a? -vf scale=... -c:v mpeg2video -q:v 5 -g 300
    -bf 0 -c:a copy -movflags +faststart`). audio: None copies the audio,
    else the codec it is re-encoded to."""
    muxer, faststart, _ = CONTAINERS[ext]
    w, h = display_size(stream)
    tw, th = target_size(w, h)
    fps = frames_per_second(stream)
    cmd = [tools.ffmpeg, "-nostdin", "-hide_banner", "-v", "error", "-y",
           "-threads", str(threads), "-i", src,
           "-map", f"0:{stream['index']}", "-map", "0:a?"]
    if (tw, th) != (w, h):
        cmd += ["-vf", f"scale={tw}:{th}"]
    cmd += ["-c:v", "mpeg2video", "-q:v", str(QUALITY), "-g", str(fps * KEYFRAME_SECONDS),
            "-bf", "0", "-pix_fmt", "yuv420p", "-threads", str(threads)]
    if audio is None:
        cmd += ["-c:a", "copy"]
    else:
        cmd += ["-c:a", audio, "-b:a", AUDIO_BITRATE[audio]]
    if faststart:
        cmd += ["-movflags", "+faststart"]
    cmd += ["-f", muxer, dst]
    return cmd, (tw, th)


# --- Files on the drive -----------------------------------------------------


def fsync_file(path):
    # os.fsync needs a handle open for writing on Windows
    with open(path, "r+b") as f:
        f.flush()
        try:
            import fcntl  # macOS: F_FULLFSYNC reaches the drive itself
            if hasattr(fcntl, "F_FULLFSYNC"):
                fcntl.fcntl(f.fileno(), fcntl.F_FULLFSYNC)
                return
        except (ImportError, OSError):
            pass
        os.fsync(f.fileno())


def fsync_dir(path):
    if IS_WINDOWS:
        return  # directories cannot be opened for a flush there
    try:
        fd = os.open(path or ".", os.O_RDONLY)
    except OSError:
        return
    try:
        os.fsync(fd)
    except OSError:
        pass
    finally:
        os.close(fd)


def retry(op, *args):
    """op(*args), retried for about 15 s on Windows while another program
    (an antivirus, Explorer's thumbnails, a player) holds the file."""
    delay = 0.1
    for attempt in range(12):
        try:
            return op(*args)
        except PermissionError:
            if not IS_WINDOWS or attempt == 11:
                raise
            time.sleep(delay)
            delay = min(delay * 2, 2.0)
    return None


# both exist for the tests, which simulate a cut between the two steps
def _remove(path):
    os.remove(path)


def _rename(src, dst):
    os.replace(src, dst)


def move_aside(path, dest):
    """Moves the original to dest (--keep-originals): a rename on the same
    drive, else a copy flushed to its drive before the original goes."""
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    try:
        retry(os.rename, path, dest)
    except OSError as e:
        if isinstance(e, PermissionError) or not os.path.exists(path):
            raise
        shutil.copy2(path, dest)
        fsync_file(dest)
        retry(_remove, path)
    fsync_dir(os.path.dirname(dest))


def install(tmp, dst, keep_dest=None):
    """Puts the verified tmp in place of dst, as the study's replace on
    exFAT and FAT32: the original removed (or moved aside), then tmp
    renamed over a name that no longer exists, so that every step leaves a
    state the next run recognizes (`recover`). A rename over an existing
    file is two writes on these file systems; a cut between them leaves
    two entries for one name (exFAT) or two names for one file (FAT32).
    tmp was flushed to the drive before its verification."""
    if keep_dest is not None:
        move_aside(dst, keep_dest)
    else:
        retry(_remove, dst)
    # from here the original is gone: tmp is the only copy
    retry(_rename, tmp, dst)
    fsync_dir(os.path.dirname(dst))


def unique_path(path):
    if not os.path.exists(path):
        return path
    stem, ext = os.path.splitext(path)
    n = 2
    while os.path.exists(f"{stem} ({n}){ext}"):
        n += 1
    return f"{stem} ({n}){ext}"


# --- Finding the videos ------------------------------------------------------


class Found:
    """The videos to look at, the leftovers of an interrupted run, and what
    was left out."""

    def __init__(self):
        self.videos = {}  # key -> (path, root)
        self.leftovers = {}  # key of the video -> (video path, root)
        self.unsupported = []  # (.webm, .flv, .ogv) paths
        self.missing = []  # referenced by a gamelist, not found
        self.warnings = []

    def add_video(self, path, root):
        key = norm_key(path)
        if key not in self.videos:
            self.videos[key] = (path, root)

    def add_unsupported(self, path):
        if path not in self.unsupported:
            self.unsupported.append(path)

    def add_candidate(self, path, root):
        """A path of a video file (walked or referenced)."""
        name = os.path.basename(path)
        if is_metadata_file(name):
            return
        ext = video_ext(path)
        if ext in CONTAINERS:
            self.add_video(path, root)
        elif ext in UNSUPPORTED:
            self.add_unsupported(path)

    def add_leftover(self, tmp, root):
        video = tmp[: -len(TMP_SUFFIX)]
        if video_ext(video) in CONTAINERS and not is_metadata_file(os.path.basename(video)):
            self.leftovers.setdefault(norm_key(video), (video, root))


def walk_folder(found, root, exclude):
    """Every video file under root (recursively)."""
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(
            d for d in dirnames
            if d not in SYSTEM_DIRS and norm_key(os.path.join(dirpath, d)) not in exclude
        )
        for name in sorted(filenames):
            path = os.path.join(dirpath, name)
            if name.endswith(TMP_SUFFIX):
                found.add_leftover(path, root)
            else:
                found.add_candidate(path, root)


def find_sd_root(es_home):
    """The folder of the SD card's /media/fat when the home is on it (it
    holds the MiSTer program), else None."""
    d = os.path.abspath(es_home)
    for _ in range(6):
        if any(os.path.isfile(os.path.join(d, n)) for n in ("MiSTer", "MiSTer.ini")):
            return d
        parent = os.path.dirname(d)
        if parent == d:
            break
        d = parent
    return None


class PathResolver:
    """Paths of the gamelists and es_systems.cfg, written for the MiSTer
    (or the machine running MiSTerStation), resolved on this computer."""

    def __init__(self, home, maps):
        self.home = home  # ES's `~`: the folder holding .emulationstation
        self.maps = sorted(maps, key=lambda m: len(m[0]), reverse=True)

    def local(self, path, relative_to=None):
        path = path.strip()
        if not path:
            return None
        if path == "~" or path.startswith(("~/", "~\\")):
            return os.path.normpath(os.path.join(self.home, path[2:]))
        unix = path.replace("\\", "/")
        for prefix, target in self.maps:
            p = prefix.rstrip("/")
            if unix == p or unix.startswith(p + "/"):
                return os.path.normpath(os.path.join(target, unix[len(p):].lstrip("/")))
        if unix.startswith("./") or not (unix.startswith("/") or re.match(r"^[A-Za-z]:", unix)):
            if relative_to is None:
                return None
            rel = unix[2:] if unix.startswith("./") else unix  # 3.8: no removeprefix
            return os.path.normpath(os.path.join(relative_to, rel))
        return os.path.normpath(path)


def parse_xml(path, found):
    try:
        return ET.parse(path).getroot()
    except (ET.ParseError, OSError) as e:
        found.warnings.append(f"{path}: cannot be read ({e})")
        return None


def read_systems(es_home, resolver, found):
    """name -> local ROM folder, from es_systems.cfg (and Batocera's
    es_systems_*.cfg) of the home."""
    systems = {}
    names = sorted(os.listdir(es_home)) if os.path.isdir(es_home) else []
    for name in names:
        batocera = name.startswith("es_systems_") and name.endswith(".cfg")
        if not (name == "es_systems.cfg" or batocera):
            continue
        root = parse_xml(os.path.join(es_home, name), found)
        if root is None:
            continue
        for system in root.iter("system"):
            sname = (system.findtext("name") or "").strip()
            spath = system.findtext("path") or ""
            local = resolver.local(spath)
            if sname and local and sname not in systems:
                systems[sname] = local
    return systems


def gamelist_videos(found, gamelist, rom_path, resolver, sd_root):
    root = parse_xml(gamelist, found)
    if root is None:
        return
    for node in root:
        text = node.findtext("video")
        if not text or not text.strip():
            continue
        path = resolver.local(text, rom_path)
        if path is None:
            found.warnings.append(f"{gamelist}: cannot resolve {text.strip()!r}")
            continue
        if os.path.exists(path):
            found.add_candidate(path, sd_root or rom_path or os.path.dirname(gamelist))
            if os.path.exists(path + TMP_SUFFIX):
                found.add_leftover(path + TMP_SUFFIX, sd_root or rom_path)
        elif os.path.exists(path + TMP_SUFFIX):
            # the cut of an earlier run, between the removal and the rename
            found.add_leftover(path + TMP_SUFFIX, sd_root or rom_path)
        else:
            found.missing.append(text.strip())


def walk_es_home(found, es_home, maps, exclude):
    """The videos named by the home's gamelists (<video>) and the video
    files of its themes."""
    es_home = os.path.abspath(es_home)
    if not os.path.isdir(es_home):
        raise Fatal(f"{es_home} is not a folder")
    home = os.path.dirname(es_home)
    sd_root = find_sd_root(es_home)
    maps = list(maps)
    if sd_root and not any(m[0].rstrip("/") == "/media/fat" for m in maps):
        maps.append(("/media/fat", sd_root))
    resolver = PathResolver(home, maps)
    systems = read_systems(es_home, resolver, found)
    seen = set()
    # ES reads <ROM folder>/gamelist.xml, else gamelists/<system>/gamelist.xml
    for name, rom_path in sorted(systems.items()):
        for gl in (os.path.join(rom_path, "gamelist.xml"),
                   os.path.join(es_home, "gamelists", name, "gamelist.xml")):
            if os.path.isfile(gl) and norm_key(gl) not in seen:
                seen.add(norm_key(gl))
                gamelist_videos(found, gl, rom_path, resolver, sd_root)
    gamelists = os.path.join(es_home, "gamelists")
    if os.path.isdir(gamelists):
        for name in sorted(os.listdir(gamelists)):
            gl = os.path.join(gamelists, name, "gamelist.xml")
            if os.path.isfile(gl) and norm_key(gl) not in seen:
                # a system es_systems.cfg does not list: relative paths
                # cannot be resolved
                seen.add(norm_key(gl))
                gamelist_videos(found, gl, None, resolver, sd_root)
    themes = os.path.join(es_home, "themes")
    if os.path.isdir(themes):
        walk_folder(found, themes, exclude)
    return sd_root


# --- Recovery of an interrupted run -----------------------------------------


def recover(tools, video, dry_run, run):
    """The study's recovery rules for VIDEO.mstmp, left by a run that
    stopped: returns (action, message)."""
    tmp = video + TMP_SUFFIX
    if not os.path.exists(video):
        # the cut fell between the removal of the original and the rename:
        # the temporary file was verified before the removal
        ok, why = check_converted(tools, tmp, None, run)
        if not ok:
            return "kept", (f"{tmp} is the only copy of {os.path.basename(video)} but is not a "
                            f"complete video ({why}): left as it is")
        if dry_run:
            return "recovered", f"would rename {tmp} to {os.path.basename(video)}"
        retry(_rename, tmp, video)
        fsync_dir(os.path.dirname(video))
        return "recovered", f"finished the interrupted replace of {video}"
    try:
        done = is_done(probe(tools, video, run))
    except ValueError:
        done = False
    if not done:
        # the original is there: the temporary file was incomplete or not
        # verified yet
        if dry_run:
            return "removed", f"would delete the unfinished {tmp}"
        retry(_remove, tmp)
        return "removed", f"deleted the unfinished {tmp}"
    # converted and a temporary file: a rename cut on FAT32, where both
    # names may point to the same data; deleting one would free the other's
    return "kept", (f"{video} is converted and {os.path.basename(tmp)} is still next to it: on a "
                    f"FAT32 drive both names may share the same data, so neither is deleted. "
                    f"Check the drive (Windows: chkdsk /f, macOS: Disk Utility's First Aid, "
                    f"Linux: fsck.vfat) before deleting {os.path.basename(tmp)}")


# --- Converting one file ----------------------------------------------------


def is_done(info):
    v = first_video(info)
    return v is not None and v.get("codec_name") == DONE_CODEC


def check_converted(tools, path, expect, run):
    """Verifies a converted file: ffprobe, a full decode with no error, and
    (with expect = (size, audio count, duration)) the planned size, the
    audio streams and the duration within DURATION_TOLERANCE."""
    try:
        info = probe(tools, path, run)
    except ValueError as e:
        return False, str(e)
    v = first_video(info)
    if v is None or v.get("codec_name") != DONE_CODEC:
        return False, "no MPEG-2 video stream"
    if expect is not None:
        size, audio_count, src_duration = expect
        got = (int(v.get("width") or 0), int(v.get("height") or 0))
        if got != size:
            return False, f"size {got[0]}x{got[1]}, expected {size[0]}x{size[1]}"
        if len(audio_streams(info)) != audio_count:
            return False, "audio streams missing"
        d = duration(info)
        if src_duration is not None and (d is None or abs(d - src_duration) > DURATION_TOLERANCE):
            got = "?" if d is None else f"{d:.2f}"
            return False, f"duration {got} s instead of {src_duration:.2f} s"
    rc, _, err = run_process([tools.ffmpeg, "-nostdin", "-hide_banner", "-v", "error", "-xerror",
                              "-threads", str(run.threads if run else 0), "-i", path,
                              "-map", "0:v", "-map", "0:a?", "-f", "null", "-"], run)
    if rc != 0:
        return False, f"does not decode: {last_line(err) or rc}"
    return True, ""


class Job:
    def __init__(self, path, root, info):
        self.path = path
        self.root = root
        self.info = info
        self.stream = first_video(info)
        self.src_size = 0
        self.out_size = 0
        self.size = None
        self.note = None
        self.error = None
        self.seconds = 0.0


class Run:
    """The state shared by the workers: settings, the running processes
    (killed on Ctrl+C) and the stop flag."""

    def __init__(self, tools, threads, keep_dir, roots, dry_run=False):
        self.tools = tools
        self.threads = threads
        self.keep_dir = keep_dir
        self.roots = roots
        self.dry_run = dry_run
        self.stop = threading.Event()
        self.stop_reason = None
        self._procs = set()
        self._lock = threading.Lock()

    def add(self, proc):
        with self._lock:
            self._procs.add(proc)
            if self.stop.is_set():
                proc.kill()

    def remove(self, proc):
        with self._lock:
            self._procs.discard(proc)

    def kill_all(self, reason):
        with self._lock:
            if self.stop_reason is None:
                self.stop_reason = reason
            self.stop.set()
            for p in self._procs:
                try:
                    p.kill()
                except OSError:
                    pass

    def keep_dest(self, path):
        """Where --keep-originals puts path: under DIR, the path below its
        input folder (prefixed by that folder's name), or the whole path."""
        if self.keep_dir is None:
            return None
        ap = os.path.abspath(path)
        for root in sorted(self.roots, key=len, reverse=True):
            r = os.path.abspath(root)
            try:
                if os.path.commonpath([r, ap]) == r:
                    rel = os.path.relpath(ap, r)
                    name = os.path.basename(r.rstrip("\\/"))
                    return unique_path(os.path.join(self.keep_dir, name, rel))
            except ValueError:  # another drive on Windows
                continue
        drive, rest = os.path.splitdrive(ap)
        return unique_path(os.path.join(self.keep_dir, drive.replace(":", ""), rest.lstrip("\\/")))


def convert(job, run):
    """Converts job.path in place. Sets job.error on failure; the original
    is then untouched and no temporary file is left."""
    start = time.monotonic()
    src, tmp = job.path, job.path + TMP_SUFFIX
    ext = video_ext(src)
    job.src_size = os.path.getsize(src)
    audio_count = len(audio_streams(job.info))
    src_duration = duration(job.info)
    try:
        attempts = [None]
        if audio_count:
            attempts.append(CONTAINERS[ext][2])
        err = ""
        for audio in attempts:
            if run.stop.is_set():
                raise Interrupted()
            cmd, job.size = encode_command(run.tools, src, tmp, ext, job.stream, job.info,
                                           run.threads, audio)
            rc, _, err = run_process(cmd, run)
            if rc == 0:
                if audio is not None:
                    job.note = (f"audio re-encoded to {AUDIO_NAME[audio]} "
                                f"(the container refused a copy)")
                break
            if run.stop.is_set():
                raise Interrupted()
            if "No space left" in err:
                run.kill_all("the drive is full")
                raise Failure("the drive is full")
            silent_remove(tmp)
        else:
            raise Failure(f"ffmpeg failed: {last_line(err) or 'error'}")
        if src_duration is None:
            raise Failure("the original's duration is unknown: cannot verify the result")
        fsync_file(tmp)
        ok, why = check_converted(run.tools, tmp, (job.size, audio_count, src_duration), run)
        if run.stop.is_set():
            raise Interrupted()
        if not ok:
            raise Failure(f"verification failed: {why}")
        job.out_size = os.path.getsize(tmp)
        try:
            install(tmp, src, run.keep_dest(src))
        except OSError as e:
            if os.path.exists(src):
                raise Failure(f"cannot replace the original (in use by another program or "
                              f"read-only?): {e}")
            # the original is gone: tmp is the only copy, finished by the
            # next run's recovery
            job.error = (f"the converted video is left as {os.path.basename(tmp)} ({e}); "
                         f"run the tool again to finish")
            return job
    except Interrupted:
        silent_remove(tmp)
        job.error = "interrupted"
    except Failure as e:
        silent_remove(tmp)
        job.error = str(e)
    except OSError as e:
        silent_remove(tmp)
        job.error = str(e)
    job.seconds = time.monotonic() - start
    return job


class Failure(Exception):
    pass


class Interrupted(Exception):
    pass


def silent_remove(path):
    try:
        if os.path.exists(path):
            retry(_remove, path)
    except OSError:
        pass


# --- The run ----------------------------------------------------------------


def shown(path, root):
    try:
        rel = os.path.relpath(path, root) if root else path
    except ValueError:
        return path
    return path if rel.startswith("..") else rel


def parse_args(argv):
    p = argparse.ArgumentParser(
        prog="convert_videos.py",
        description="Convert videos in place to MPEG-2 for MiSTerStation on the MiSTer "
                    "(DE10-Nano): constant quality q5, a key frame every 10 s, no B-frames, "
                    "the audio copied, the same name and container; pictures larger than "
                    "960x540 scaled down to fit it. Files already in MPEG-2 are skipped. "
                    "The originals are replaced: this cannot be undone without "
                    "--keep-originals.",
        epilog="Example: convert_videos.py E:\\misterstation\\.emulationstation\\themes "
               "(Windows) or convert_videos.py --es-home /Volumes/MiSTer/misterstation/"
               ".emulationstation (macOS). Never uses the network.")
    p.add_argument("folders", nargs="*", metavar="FOLDER",
                   help="folders to convert, walked recursively")
    p.add_argument("--es-home", metavar="PATH",
                   help="a .emulationstation folder: also convert the videos its gamelists "
                        "(<video>) and its themes use")
    p.add_argument("--path-map", action="append", default=[], metavar="FROM=TO",
                   help="read paths of the gamelists starting with FROM under TO (e.g. "
                        "/media/usb0=F:\\); /media/fat is found by itself when the home is "
                        "on the SD card. Repeatable")
    p.add_argument("--dry-run", action="store_true", help="list what would change; change nothing")
    p.add_argument("--keep-originals", metavar="DIR",
                   help="move each original into DIR (keeping its folders) instead of deleting it")
    p.add_argument("--jobs", "-j", type=int, default=0, metavar="N",
                   help="videos converted at the same time (default: the number of CPUs)")
    p.add_argument("--ffmpeg", metavar="PATH", help="the ffmpeg program")
    p.add_argument("--ffprobe", metavar="PATH", help="the ffprobe program")
    args = p.parse_args(argv)
    if not args.folders and not args.es_home:
        p.error("give at least one FOLDER or --es-home")
    maps = []
    for m in args.path_map:
        if "=" not in m:
            p.error(f"--path-map {m!r}: expected FROM=TO")
        a, b = m.split("=", 1)
        maps.append((a.replace("\\", "/"), b))
    args.maps = maps
    if args.jobs < 0:
        p.error("--jobs must be positive")
    return args


class Printer:
    def __init__(self, stream=None):
        self.stream = stream or sys.stdout
        self.lock = threading.Lock()

    def __call__(self, text=""):
        with self.lock:
            print(text, file=self.stream, flush=True)


def main(argv=None, out=None):
    args = parse_args(sys.argv[1:] if argv is None else argv)
    say = Printer(out)
    try:
        return run_main(args, say)
    except Fatal as e:
        say(f"error: {e}")
        return 2


def run_main(args, say):
    for f in args.folders:
        if not os.path.isdir(f):
            raise Fatal(f"{f} is not a folder")
    tools = find_tools(args.ffmpeg, args.ffprobe)
    cpus = os.cpu_count() or 1
    jobs = args.jobs or cpus
    threads = max(1, cpus // jobs)
    keep_dir = os.path.abspath(args.keep_originals) if args.keep_originals else None
    exclude = {norm_key(keep_dir)} if keep_dir else set()
    if keep_dir and not args.dry_run:
        os.makedirs(keep_dir, exist_ok=True)

    found = Found()
    roots = [os.path.abspath(f) for f in args.folders]
    for f in roots:
        walk_folder(found, f, exclude)
    if args.es_home:
        sd_root = walk_es_home(found, args.es_home, args.maps, exclude)
        roots.append(sd_root or os.path.dirname(os.path.abspath(args.es_home)))
    run = Run(tools, threads, keep_dir, roots, args.dry_run)
    for w in found.warnings:
        say(f"warning: {w}")

    # 1. what an interrupted run left
    recovered, kept_tmp = [], []
    for key, (video, _root) in sorted(found.leftovers.items()):
        action, message = recover(tools, video, args.dry_run, run)
        say(message)
        if action == "kept":
            kept_tmp.append(message)
        elif action == "recovered":
            recovered.append(video)
            if not args.dry_run:
                found.add_video(video, _root)

    # 2. what each video is
    items = sorted(found.videos.values(), key=lambda v: v[0])
    say(f"Looking at {len(items)} video{'s' if len(items) != 1 else ''}...")
    skipped, failed, todo = {}, [], []

    def classify(item):
        path, root = item
        try:
            info = probe(tools, path, run)
        except ValueError as e:
            return ("failed", path, root, f"cannot be read: {e}")
        v = first_video(info)
        if v is None:
            return ("skip", path, root, "no video stream")
        if v.get("codec_name") == DONE_CODEC:
            return ("skip", path, root, "already MPEG-2")
        w, h = display_size(v)
        if w <= 0 or h <= 0:
            return ("failed", path, root, "unknown picture size")
        return ("convert", path, root, info)

    interrupted = False
    try:
        with ThreadPoolExecutor(max_workers=max(1, min(jobs * 2, 32))) as pool:
            for kind, path, root, extra in pool.map(classify, items):
                if kind == "skip":
                    skipped.setdefault(extra, []).append(path)
                elif kind == "failed":
                    failed.append((path, root, extra))
                else:
                    todo.append(Job(path, root, extra))
    except KeyboardInterrupt:
        run.kill_all("interrupted")
        interrupted = True
    if found.unsupported:
        skipped["container cannot hold MPEG-2 (.webm, .flv, .ogv)"] = list(found.unsupported)

    done = []
    if args.dry_run and not interrupted:
        for job in todo:
            w, h = display_size(job.stream)
            tw, th = target_size(w, h)
            size = f"{w}x{h}" + (f" -> {tw}x{th}" if (tw, th) != (w, h) else "")
            say(f"would convert {shown(job.path, job.root)} "
                f"({job.stream.get('codec_name', '?')} {size})")
    elif todo and not interrupted:
        say(f"Converting {len(todo)} video{'s' if len(todo) != 1 else ''} "
            f"({jobs} at a time)...")
        pool = ThreadPoolExecutor(max_workers=jobs)
        futures = [pool.submit(convert, job, run) for job in todo]
        count = 0
        try:
            for fut in as_completed(futures):
                job = fut.result()
                count += 1
                name = shown(job.path, job.root)
                if job.error:
                    if job.error != "interrupted":
                        failed.append((job.path, job.root, job.error))
                        say(f"[{count}/{len(todo)}] FAILED {name}: {job.error}")
                else:
                    done.append(job)
                    w, h = display_size(job.stream)
                    size = f"{w}x{h}" + (f" -> {job.size[0]}x{job.size[1]}"
                                         if tuple(job.size) != (w, h) else "")
                    say(f"[{count}/{len(todo)}] converted {name} ({size}, "
                        f"{human_size(job.src_size)} -> {human_size(job.out_size)}, "
                        f"{job.seconds:.1f} s)" + (f"; {job.note}" if job.note else ""))
        except KeyboardInterrupt:
            interrupted = True
            say("Interrupted: stopping (the originals of unfinished videos are kept)...")
            run.kill_all("interrupted")
            for fut in futures:
                fut.cancel()
            for fut in futures:
                if not fut.cancelled():
                    job = fut.result()
                    if not job.error and job not in done:
                        done.append(job)
                    elif job.error and job.error != "interrupted" and \
                            all(job.path != f[0] for f in failed):
                        failed.append((job.path, job.root, job.error))
        finally:
            pool.shutdown(wait=True)

    # 3. the summary
    say("")
    say("Summary" + (" (dry run: nothing was changed)" if args.dry_run else ""))
    if args.dry_run:
        say(f"  to convert: {len(todo)}")
    else:
        before = sum(j.src_size for j in done)
        after = sum(j.out_size for j in done)
        growth = f", {'+' if after >= before else ''}{human_size(after - before)}" if done else ""
        say(f"  converted:  {len(done)}" +
            (f" ({human_size(before)} -> {human_size(after)}{growth})" if done else ""))
        notes = [j for j in done if j.note]
        for j in notes:
            say(f"    {shown(j.path, j.root)}: {j.note}")
    total_skipped = sum(len(v) for v in skipped.values())
    say(f"  skipped:    {total_skipped}")
    for reason, paths in sorted(skipped.items()):
        say(f"    {reason}: {len(paths)}")
        if reason.startswith("container"):
            for path in paths:
                say(f"      {path}")
    say(f"  failed:     {len(failed)}")
    for path, root, why in failed:
        say(f"    {shown(path, root)}: {why}")
    if recovered:
        say(f"  {'to finish' if args.dry_run else 'finished'} from an interrupted run: "
            f"{len(recovered)}")
    if kept_tmp:
        say(f"  temporary files left for a check: {len(kept_tmp)} (see above)")
    if found.missing:
        say(f"  referenced by a gamelist but not found: {len(found.missing)}")
        for m in found.missing[:10]:
            say(f"    {m}")
        if len(found.missing) > 10:
            say(f"    ... and {len(found.missing) - 10} more")
        if any(m.startswith("/media/") for m in found.missing):
            say("    (paths of a USB drive or a share: give their folder with "
                "--path-map /media/usb0=FOLDER)")
    if interrupted:
        say(f"  stopped: {run.stop_reason or 'interrupted'}; run the tool again to go on")
        return 130
    if run.stop_reason:
        say(f"  stopped: {run.stop_reason}")
    return 1 if failed or kept_tmp or run.stop_reason else 0


if __name__ == "__main__":
    try:
        sys.stdout.reconfigure(errors="replace")
    except AttributeError:  # pragma: no cover
        pass
    sys.exit(main())
