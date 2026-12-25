---
type: User Guide
title: Converting videos for the MiSTer
description: How to convert the game and theme videos of a MiSTer SD card or USB drive on a computer (Linux, Windows or macOS) with tools/convert_videos.py, so that the DE10-Nano plays them with less CPU, what the tool changes and why it chose MPEG-2, how much space it takes and how it recovers from an interruption.
tags: [mister, de10-nano, video, ffmpeg, mpeg2, tools, user-guide]
status: draft
sources:
  - { id: tool, resource: ../tools/convert-videos/convert_videos.py, title: "MiSTerStation tools/convert-videos/convert_videos.py" }
  - { id: exfat-rename, resource: "https://github.com/torvalds/linux/blob/v6.18/fs/exfat/namei.c", title: "Linux 6.18 fs/exfat/namei.c (__exfat_rename)" }
  - { id: vfat-rename, resource: "https://github.com/torvalds/linux/blob/v6.18/fs/fat/namei_vfat.c", title: "Linux 6.18 fs/fat/namei_vfat.c (vfat_rename)" }
  - { id: fpga-notes, resource: porting/mister-fpga.md, title: "MiSTer FPGA compositor porting notes" }
---

# Converting videos for the MiSTer

The DE10-Nano has no GPU: MiSTerStation decodes the videos of game lists,
themes and the screensaver on its CPU. The usual H.264 videos cost it a
lot, and a 1080p one cannot play in real time. Converted to MPEG-2, the
same videos take about half the CPU at 640x480, and 88 % less from
1080p ([measurements](#why-mpeg-2)).

The conversion runs on a computer, never on the MiSTer
([why](#why-not-on-the-mister)). The tool is `convert_videos.py`. It ships in the MiSTer release (`tools/` in
the archive), and `install.sh` copies it to
`/media/fat/misterstation/tools/convert_videos.py`. On a computer reading
the SD card, that is `misterstation/tools/convert_videos.py` on the card.

# What it does

Each video is re-encoded in place[^tool]:

| | |
|---|---|
| Video | MPEG-2 at constant quality q5, a key frame every 10 seconds, no B-frames |
| Size | larger than 960x540 in either dimension: scaled down to fit 960x540, keeping the aspect (1920x1080 and 1280x720 become 960x540); smaller: kept, never upscaled (an odd size is rounded down to even) |
| Audio | copied as it is; re-encoded (AAC in `.mp4`, `.m4v` and `.mov`, MP2 in `.mkv` and `.avi`) only when the container refuses a copy, and the summary says so |
| Name and container | kept: `gamelist.xml` files and themes keep working |
| Files | `.mp4`, `.m4v`, `.mov`, `.mkv`, `.avi` |

As an example, the 157 videos of the NeoGeo theme take 39 s to convert on
a PC, and decoding them on the board goes from 71 % to 42 % of a core.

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
| H.264 at 640x480 (most theme and game videos) | 3 to 6 times larger (the NeoGeo theme: 243.5 MB to 801 MB) |
| H.264 at 1280x720, scaled to 960x540 | larger, less than 1.5 times |
| H.264 at 1920x1080, scaled to 960x540 | about the same (0.84 times) |

Check the free space of the card first. If the drive fills up, the tool stops, keeps the originals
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
is gone leaves a state the next run recognizes at every
step[^exfat-rename][^vfat-rename].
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

# Why MPEG-2

The cost of a video on the DE10-Nano is its decoding. The table gives it in
cores (1.0: one of the two Cortex-A9 fully busy), for 30 frames per second,
with the player's own settings (two decoder threads, H.264's loop filter
skipped) while Main_MiSTer runs on the other CPU:

| Source | H.264 as it is | MPEG-2 q5 | MPEG-4 Part 2 q4 | H.264, x264 `superfast` |
|---|---|---|---|---|
| 640x480, typical | 0.35 | **0.17** | 0.20 | 0.33 |
| 640x480, high bitrate | 0.49 | **0.30** | 0.33 | 0.46 |
| 1280x720, size kept | 1.01 | **0.38** | 0.49 | 0.96 |
| 1920x1080, scaled to 960x540 | 2.25 | **0.28** | 0.35 | 0.67 |

* **MPEG-2** is the cheapest at the same size and quality. MPEG-4 Part 2
  costs 8 to 28 % more to decode.
* **H.264 with fast settings** gains little: what makes it fast to decode
  is mostly the absence of the loop filter, which the player already
  skips.
* **q5** is a middle ground: q4 costs 4 to 10 % more CPU and more space, q6
  saves 4 to 5 %. At q5 the picture stays close to the source (38 to 46 dB
  of PSNR).
* **A key frame every 10 seconds** rather than FFmpeg's usual 12 frames:
  the files would be about 40 % larger.
* **960x540** is a quarter of 1080p's pixels. The original 1080p video
  decodes at half of real time; at 960x540 in MPEG-2, almost four times
  faster than real time.
* **The audio is copied**: AAC and MP2 cost the same to decode, about 4 %
  of a core.

The table leaves out the step after the decoder. With MiSTerStation's menu
core, a picture of at most about 349,000 pixels (640x480 included) goes to
the FPGA as it is; a 960x540 one is first reduced by the CPU, which costs
about another half of a core[^fpga-notes]. So a 640x480 video remains the
cheapest to play.

# Why not on the MiSTer

* It is slow. One core encodes a 640x480 video at about half of real time
  (54 s for a 30 s video), and a 1080p one, scaled to 960x540, at about a
  tenth (more than 4 minutes for 30 s). The NeoGeo theme would take about 3
  hours, against 39 s on a PC.
* It would disturb the games. Large writes to the SD card delay the reads
  of a running core by up to 48 ms, whatever the priority of the writer,
  and a CD game reads its disc image all the time.
* The FFmpeg in MiSTerStation has only decoders, which keeps the program
  small.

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

[^tool]: tools/convert-videos/convert_videos.py
[^exfat-rename]: Linux 6.18 fs/exfat/namei.c
[^vfat-rename]: Linux 6.18 fs/fat/namei_vfat.c
[^fpga-notes]: MiSTer FPGA compositor porting notes
