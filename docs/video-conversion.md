---
type: User Guide
title: Converting videos for the MiSTer
description: How to convert the game and theme videos of a MiSTer SD card or USB drive on a computer (Linux, Windows or macOS) with tools/convert_videos.py, so that the DE10-Nano plays them with less CPU, what the tool changes, how much space it takes and how it recovers from an interruption.
tags: [mister, de10-nano, video, ffmpeg, mpeg2, tools, user-guide]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-28T23:55:00Z }
sources:
  - { id: decisions, resource: research/decisions.md, title: "Owner's decisions: \"Video re-encoding\" (2026-11-28: converted on another computer, MPEG-2 q5, the settings confirmed on the board)" }
  - { id: study, resource: research/mister-video-reencoding.md, title: "Re-encoding videos on the MiSTer: a measurement study (formats, decode costs, sizes, the replace on exFAT and FAT32)" }
  - { id: tool, resource: ../tools/convert-videos/convert_videos.py, title: "MiSTerStation tools/convert-videos/convert_videos.py" }
---

# Converting videos for the MiSTer

The DE10-Nano has no GPU: MiSTerStation decodes the videos of game lists,
themes and the screensaver on its CPU. The usual H.264 videos cost it a
lot, and a 1080p one cannot play in real time. Converted to MPEG-2, the
same videos take about half the CPU at 640x480, and 88 % less from
1080p[^study].

The conversion runs on a computer, never on the MiSTer[^decisions]. The
tool is `convert_videos.py`. It ships in the MiSTer release (`tools/` in
the archive), and `install.sh` copies it to
`/media/fat/misterstation/tools/convert_videos.py`. On a computer reading
the SD card, that is `misterstation/tools/convert_videos.py` on the card.

# What it does

Each video is re-encoded in place:

| | |
|---|---|
| Video | MPEG-2 at constant quality q5, a key frame every 10 seconds, no B-frames |
| Size | larger than 960x540 in either dimension: scaled down to fit 960x540, keeping the aspect (1920x1080 and 1280x720 become 960x540); smaller: kept, never upscaled (an odd size is rounded down to even) |
| Audio | copied as it is; re-encoded (AAC in `.mp4`, `.m4v` and `.mov`, MP2 in `.mkv` and `.avi`) only when the container refuses a copy, and the summary says so |
| Name and container | kept: `gamelist.xml` files and themes keep working |
| Files | `.mp4`, `.m4v`, `.mov`, `.mkv`, `.avi` |

These are the settings the owner confirmed on the board: the NeoGeo
theme's 157 videos converted on a PC in 39 s, their decoding from 71 % to
42 % of a core[^decisions].

Files it leaves alone:

* a file whose first video stream is already MPEG-2: running the tool
  again only converts the new videos (there is no index file);
* `.webm`, `.flv` and `.ogv` files: these containers cannot hold MPEG-2.
  The summary lists them; convert them by hand to `.mp4` if you want them
  cheaper, and update the gamelists that name them;
* files with no video stream, and macOS's `._` files.

**The originals are replaced and cannot be recovered**, unless you give
`--keep-originals DIR`: each original is then moved into `DIR` (keeping
its folders) instead of being deleted. Run `--dry-run` first to see what
would change.

# Space

MPEG-2 needs more space than H.264 for the same picture. Small videos grow
the most:

| Source | Size after |
|---|---|
| H.264 at 640x480 (most theme and game videos) | 3 to 7 times larger (the NeoGeo theme: 243.5 MB to 801 MB) |
| H.264 at 1920x1080, scaled to 960x540 | about the same (0.84 times) |

These multiples come from the study[^study]. Check the free space of the
card first. If the drive fills up, the tool stops, keeps the originals
it has not replaced, and says so. A FAT32 drive cannot hold a file over
4 GB: such a video fails and keeps its original.

# Install FFmpeg and Python

The tool needs **Python 3.8 or newer** and **FFmpeg 4.0 or newer**
(`ffmpeg` and `ffprobe`). It uses nothing else and never uses the
network.

| System | FFmpeg | Python |
|---|---|---|
| Windows 10 and 11 | `winget install Gyan.FFmpeg`, then open a new terminal | `winget install Python.Python.3.13` (or python.org's installer) |
| macOS | `brew install ffmpeg` ([Homebrew](https://brew.sh)) | `xcode-select --install`, or `brew install python` |
| Debian, Ubuntu, Raspberry Pi OS | `sudo apt install ffmpeg` | already installed (`python3`) |
| Fedora | `sudo dnf install ffmpeg` (RPM Fusion's full build) | already installed |
| Arch | `sudo pacman -S ffmpeg` | `sudo pacman -S python` |

`ffmpeg -version` checks the install. Without a package manager, unpack
an FFmpeg build anywhere and give its programs with `--ffmpeg PATH` and
`--ffprobe PATH`. On a computer with no network, copy the installers or
the FFmpeg archive from another one.

If ffmpeg is missing, too old or lacks the MPEG-2 encoder, the tool stops
at once with a message saying what to install.

# Running it

Put the SD card (or the USB drive) in the computer, or copy the media
folders to it. Close MiSTerStation on the MiSTer first if you convert
over its network share.

Windows, the card as `E:`:

```
py E:\misterstation\tools\convert_videos.py --dry-run E:\misterstation\.emulationstation\themes
py E:\misterstation\tools\convert_videos.py E:\misterstation\.emulationstation\themes E:\games
```

macOS, the card as `/Volumes/MiSTer`:

```
python3 /Volumes/MiSTer/misterstation/tools/convert_videos.py --es-home /Volumes/MiSTer/misterstation/.emulationstation
```

Linux:

```
python3 convert_videos.py --keep-originals ~/video-originals /media/$USER/MiSTer/games/NeoGeo/media
```

| Option | |
|---|---|
| `FOLDER...` | folders to convert, walked recursively |
| `--es-home PATH` | a `.emulationstation` folder: also converts the videos its gamelists name (`<video>`) and the videos of its themes |
| `--path-map FROM=TO` | reads the gamelists' and `es_systems.cfg`'s paths starting with `FROM` under `TO` on this computer, e.g. `--path-map /media/usb0=F:\`; `/media/fat` is found by itself when the home is on the SD card |
| `--dry-run` | lists what would change, changes nothing |
| `--keep-originals DIR` | moves each original into `DIR` instead of deleting it (a `DIR` inside a converted folder is not converted) |
| `--jobs N` | videos converted at the same time; default: the number of CPUs |
| `--ffmpeg PATH`, `--ffprobe PATH` | the programs to use; default: found on the `PATH` |

Each converted video prints one line (`[12/157] converted
castlevania/system.mp4 (640x480, 1.2 MB -> 4.0 MB, 3.1 s)`). The summary
at the end counts the videos converted (with the size before and after),
skipped (and why), and failed (and why). The exit status is 0 when
nothing failed, 1 when a video failed or needs a look, 2 when the tool
could not start, and 130 after Ctrl+C.

# Safety

Each video goes through these steps:

1. The new file is written next to the original, as `NAME.mstmp`, and
   flushed to the drive.
2. It is checked: ffprobe reads it, a full decode finds no error, and its
   duration is within 0.5 s of the original's. A file that fails keeps
   its original.
3. The original is deleted (or moved to `--keep-originals`), then
   `NAME.mstmp` is renamed to `NAME`.

On exFAT and FAT32, the file systems of SD cards and USB drives, renaming
a file over another one is two writes. A cut between them can leave two
entries for one name. Deleting first and then renaming over a name that
is gone leaves a state the next run recognizes at every step[^study].
On Windows, a file held by another program (an antivirus, Explorer's
thumbnails, a player) is retried for about 15 seconds before the video
fails.

If the run stops (Ctrl+C, a power cut, an unplugged drive), run the tool
again on the same folders. Before converting, it looks at every
`NAME.mstmp` left next to a video:

| What it finds | What it does |
|---|---|
| `NAME.mstmp`, no `NAME` | the cut fell between the deletion and the rename: the file was already checked; it is checked again and renamed to `NAME` |
| `NAME.mstmp` and an unconverted `NAME` | the new file was not finished: deleted, then `NAME` is converted |
| `NAME.mstmp` and a converted `NAME` | a rename cut on FAT32, where both names may point to the same data: neither is deleted; check the drive (Windows `chkdsk /f`, macOS Disk Utility's First Aid, Linux `fsck.vfat`) before deleting `NAME.mstmp` |
| `NAME.mstmp` that is not a complete video, no `NAME` | left as it is and reported: it is the only copy |

Ctrl+C stops the conversions in progress, deletes their unfinished files
and keeps their originals. A replace already started is finished first.

# Notes

* The tool converts what it finds. With `--es-home`, that is the videos
  the gamelists name and every video under the home's `themes/` folder.
  Other videos (a theme installed elsewhere, ROM folders' unlisted
  videos) need their folder on the command line.
* Paths the gamelists name that do not exist on this computer are listed
  at the end. Paths on a USB drive or a network share need
  `--path-map`.
* With `--jobs` at its default, each conversion uses one thread. A single
  large video converts faster with `--jobs 1`, which gives it every CPU.

[^decisions]: Owner's decisions, "Video re-encoding"
[^study]: Re-encoding videos on the MiSTer: a measurement study
