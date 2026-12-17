---
type: Research
title: "MiSTer scripts, physical discs and analog CRT output without a Main fork"
description: "Feasibility and design of three MiSTer features asked for on 2026-12-14 (running MiSTer scripts from MiSTerStation, physical discs from a USB optical drive, the frontend on an analog CRT with CRT+HDMI together), with stock Main_MiSTer only, from what Degauss does, what stock Main and the menu cores offer, and what MiSTerStation already has."
tags: [research, mister, scripts, tty, physical-disc, cdrom, fuse, crt, analog, 15khz, menu-core, degauss]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-17T21:00:00Z }
sources:
  - { id: main, resource: "https://github.com/MiSTer-devel/Main_MiSTer/tree/ac2e102990fd4e3df83809565873db2d25037ecf", title: "Main_MiSTer at ac2e102 (menu.cpp, video.cpp, user_io.cpp, input.cpp, cfg.cpp, support/psx/psx.cpp, support/megacd/megacdd.cpp)" }
  - { id: main-1337, resource: "https://github.com/MiSTer-devel/Main_MiSTer/commit/756178e", title: "Main_MiSTer #1337, 2026-10-05: terminal sized for VGA without scaler (fb_terminal=2)" }
  - { id: menu, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/tree/fa0127c77c2ddb80e3aaf77fb73fb2c725f2e879", title: "Menu_MiSTer (d83ffe2 #39: rtl/console_out.sv, the Linux framebuffer on the analog output; fa83dc1 #41; releases menu_20261010.rbf, menu_20261203.rbf)" }
  - { id: ms-menu, resource: "https://github.com/trois-six/misterstation-menu/tree/6dbb69e", title: "MiSTerStation menu core at 6dbb69e (menu.sv, sys/sys_top.v, docs/design.md; private)" }
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/tree/f1f0d53", title: "Degauss at f1f0d53 (README.md, src/scripts.rs, src/script_handover.rs, src/physical_disc.rs, src/ini_profile.rs, src/video_preset.rs, support/menu-core/, support/ra-main/README.md); PolyForm Noncommercial, behaviour only" }
  - { id: physdisc, resource: "https://github.com/Anime0t4ku/Main_MiSTer_Physical_Disc/tree/ad2da72", title: "Main_MiSTer_Physical_Disc at ad2da72 (README.md, support/physical_disc/physical_disc.cpp), a Main fork" }
  - { id: ms, resource: "https://github.com/trois-six/misterstation/tree/ad1190cc", title: "MiSTerStation at ad1190cc (src/app/mister/, src/core/sys/, src/app/hasher/cheevos/disc.rs, docs/MISTER.md, docs/porting/mister-fpga.md)" }
  - { id: menus, resource: /porting/mister-system-menus.md, title: "Porting notes: MiSTer system menus (SCRIPTS, DISPLAY)" }
  - { id: crt, resource: /porting/mister-crt.md, title: "Porting notes: MiSTer display rows and CRT output" }
  - { id: board, resource: "ssh mister (DE10-Nano, Linux 6.18.38, read-only, 2026-12-14)", title: "The owner's DE10-Nano: kernel configuration, /media/fat/Scripts, block event polling" }
---

# MiSTer scripts, physical discs and analog CRT output without a Main fork

## Status (2026-12-17)

* **Scripts**: done (SYSTEM SETTINGS > SCRIPTS), see the
  [system menus' notes](../porting/mister-system-menus.md), "SCRIPTS"[^menus].
* **CRT rows**: done (SYSTEM SETTINGS > DISPLAY: SCREEN ROTATION and
  SCREEN OFFSET X/Y), and **CRT phase 1**: done (CRT OUTPUT with the
  official menu core, checked on the DE10-Nano without a CRT), see the
  [display and CRT notes](../porting/mister-crt.md)[^crt].
* **Physical discs**: done (SYSTEM SETTINGS > STORAGE > PHYSICAL DISCS:
  OFF, ASK, AUTO-LAUNCH; LAUNCH and COPY TO LIBRARY), checked on the
  DE10-Nano without an optical drive; the corrections to section 2 are
  in the [physical discs notes](../porting/mister-physical-discs.md)
  ("Corrections to the study": a folder per disc for the PSX memory
  cards, Main's 128-byte cue lines, no `SG_IO`).
* **CRT phase 2** (the analog reader in MiSTerStation's menu core): to
  come.

The owner's answers to the open questions (2026-12-14 to 2026-12-17):

* Scripts: in the MiSTer menus only (no `scripts` system); run at once
  as Main runs them; `LAUNCH_ORIGIN_ID=misterstation`.
* Discs: like Degauss, with an auto-run option off by default; COPY TO
  LIBRARY wanted; the owner has a USB optical drive but no CD games for
  the board tests.
* CRT: 240p by default (15 kHz, like Degauss); phase 1's limits accepted
  for now (the HDMI picture squashed when both outputs are connected,
  possible tearing on the CRT, no FPGA layers while CRT output is on), and
  phase 1 does not load MiSTerStation's menu core while CRT output is on.

The owner's decisions of 2026-12-14, after the comparison with Degauss:
MiSTerStation must (1) run MiSTer scripts (`/media/fat/Scripts/*.sh`)
from its own UI and come back to the same place, (2) play physical discs
from a USB optical drive (detect, identify, launch in the right core),
(3) show itself on an analog CRT (15 kHz 240p/480i, and CRT + HDMI
together), with CRT rows (rotation, screen offset). Constraint: **stock
Main_MiSTer**; our own menu core may change; returning from a running
core is out of scope.

Sizes: **S** a few days of one agent (one module, a few hundred lines),
**M** about a week (several modules, board test), **L** two to four
weeks (new subsystem, or FPGA work with Quartus builds and board
sessions), **XL** more.

## Summary

| Feature | Without a Main fork | Design in one line | Size |
|---|---|---|---|
| 1. MiSTer scripts | **Yes** | MiSTerStation runs the script itself on tty2 exactly as Main's Scripts menu does (`agetty -a root -l <wrapper> tty2`, `VT_ACTIVATE 2`), stays alive, waits on the child and on `CORENAME` (no polling), then `VT_ACTIVATE 1` and takes the screen again: the GUI stack is untouched, so the user is back on the same row | M |
| 2. Physical discs | **Yes**, with one real risk (read latency of USB drives) | The kernel already reports disc changes (block uevents, kernel media polling at 2 s by default on the board); MiSTerStation identifies the disc with the console rules it already has for RetroAchievements hashing, then serves the disc as a virtual `.cue`/`.bin` through a small read-only FUSE server (`/dev/fuse`, built in on the board) that Main opens like any image, launched through the system's existing MGL | L |
| 3. Analog CRT | **Partly today, yes with our menu core** | Stock Main (since 2026-10-05) and the official menu core (since `menu_20261010`) already show the Linux framebuffer on the analog output at native 15/31 kHz with `fb_terminal=2` (640x240/288, 1:1); our fork removed that path. Phase 1: MiSTerStation renders a 640x480 layout and halves it vertically into a 640x240 framebuffer for that stock path. Phase 2: our menu core gets back its analog reader, extended (480i, 240p from 640x480 with a line filter, 288p/576i, tear-free pages, position), HDMI keeps its own mode | rows S; phase 1 M; phase 2 L (FPGA) + M |

Recommended order: CRT rows (S), scripts (M), CRT phase 1 (M), physical
discs (L, detection and identification first), CRT phase 2 (L).

## 1. Running MiSTer scripts

### What Degauss does

* README L404-445: a **Scripts** entry in its main browser lists `.sh`
  files under `Scripts`, folders first, hidden files and its own
  `degauss.sh` excluded; **A** asks for confirmation; executable files run
  directly, others with Bash; after the script, the terminal "keeps the
  result visible and asks for a key to return"; Degauss "reopens at the
  same Scripts folder and selection"; scripts get
  `LAUNCH_ORIGIN_ID=degauss`; a script that loads a core keeps it on
  screen; **Show Scripts Folder** option (on by default)[^degauss].
* With **its Main fork**, Degauss *exits* and Main runs the script
  "through the same native Scripts terminal and launch path as MiSTer's
  OSD" (README L406-413): `src/scripts.rs` writes
  `/tmp/degauss-script-return.sh` and exits with code 42
  (`NATIVE_HANDOVER_EXIT`), and `src/script_handover.rs` asks the forked
  Main, over a FIFO (`fb_degauss <token> script|frontend`), to hand the
  display over and acknowledges through a status file[^degauss].
* With **stock Main** (Degauss started from Main's Scripts menu, so it
  already runs on Main's tty2 session), `src/scripts.rs` replaces itself
  (`exec`) with a Bash wrapper (`HANDOFF`) that takes the terminal
  (`setsid`, `TIOCSCTTY`, `tcsetpgrp`), runs the script in its own
  process group, catches Ctrl-C (TERM then KILL of the group), prints
  "Press any key to return to Degauss...", then `exec`s Degauss again
  with `DEGAUSS_SCRIPTS_RETURN=<script>` so it restores the selection.
  So the userspace path exists and works without the fork; Degauss
  exits because it has no other way to free the screen.

### What stock Main offers

`menu.cpp` at `ac2e102`[^main]:

* **Scripts** (System menu, `MENU_SYSTEM_SUB_SCRIPTS`, 8144-8168): a
  one-time warning (`MENU_SCRIPTS_PRE`, 8299-8343: "Script has control
  over the whole system..."; "Yes, and don't ask again" stores the SD
  card's CID in `config/script_confirm`), then a file picker of `.sh`.
* With `fb_terminal` set (`MENU_SCRIPTS_FB`, 8345-8371): `video_chvt(2)`,
  `video_fb_enable(1)` (the console mode), `vga_nag()`, a wrapper written
  to `/tmp/script`:
  `#!/bin/bash / export LC_ALL=en_US.UTF-8 / export HOME=/root / cd $(dirname <path>) / <path> / echo "Press any key to continue"`,
  then `fork` + `execl("/sbin/agetty", "-a", "root", "-l", "/tmp/script", "--nohostname", "-L", "tty2", "linux")`.
  `MENU_SCRIPTS_FB2` (8373-8395) waits for agetty (`waitpid WNOHANG`),
  then for any key release, hides the framebuffer and goes back to the
  System menu.
* Without `fb_terminal` (`MENU_SCRIPTS`, 8421-8451): `popen` of the
  script, its output shown in the OSD, no input.
* While the framebuffer is shown and Main's own VT is 2, Main ignores its
  global keys (1559-1560: "prevent OSD control while script is executing
  on framebuffer"). Main's VT is a cached static (`video_chvt`,
  `video.cpp` 4282-4298), not the real active VT.
* While the framebuffer is shown, Main turns pad presses into keys
  (arrows, Enter, Esc, Space, Tab, Page Up/Down) on its `MiSTer virtual
  input` uinput device (`input.cpp` 2197-2240), so dialog-based scripts
  (`update_all`, `wifi.sh`) work with a pad.
* `/dev/MiSTer_cmd` has no "run a script" command; scripts that load a
  core use `load_core` like any client.

### Design without a Main fork

MiSTerStation does not need to exit: it already owns the screen while
Main's framebuffer is shown, and ES's `runSystemCommand` path already
exists in MiSTer mode for commands that are not cores
(`SharedPlatform::release(for_core = false)` → `FbOwner::pause_pages`,
then `after_command`/`resume_pages`, `src/app/es_main.rs` 899-924,
`src/app/mister/framebuffer.rs` 1215-1260)[^ms]. The session:

1. **List**: a SCRIPTS screen (MiSTer menus) lists
   `/media/fat/Scripts` (one `readdir` when opened; folders first;
   hidden entries and `misterstation.sh` excluded, as Degauss excludes
   its own). Main's warning is shown once, and "don't ask again" is
   stored in Main's own `config/script_confirm` (the SD CID), so both
   menus agree.
2. **Release** as for a command: drop the display platform (evdev
   closed, textures freed by `window->deinit`, as for a game), the
   compositor table off and Main's console mode back (`pause_pages`),
   the console keyboard unmuted. The framebuffer stays shown, so Main
   keeps every device ungrabbed: the keyboard reaches the active VT, pads
   reach it through Main's uinput keys.
3. **Run** exactly as Main does, so a script sees the same environment
   as from Main's menu: write the same wrapper to a file of our own
   (`/tmp/misterstation/script`, not Main's `/tmp/script`), with a
   `trap : INT` so Ctrl-C stops the script but not the prompt, and the
   prompt read on the tty (`read -n 1`); `VT_ACTIVATE 2` +
   `VT_WAITACTIVE`; spawn `agetty -a root -l <wrapper> --nohostname -L
   tty2 linux` (agetty is on the board: `/usr/sbin/agetty`, and
   `setfont`)[^board]. agetty sets the session, the controlling tty and
   the line, which Degauss had to redo by hand.
4. **Wait, event-driven**: a pidfd of agetty (kernel 6.18) and the
   launcher's existing inotify watch of `/tmp/CORENAME`
   (`CoreNameWatcher`, `launcher.rs`), in one `poll(2)`; no timer.
   * the session ends: `VT_ACTIVATE 1`, then `after_command` (console
     back in graphics mode, our mode and pages back), the platform
     reopened, a full repaint. The GUI stack never left: the SCRIPTS list
     shows the same row (the "same place" Degauss rebuilds from
     `DEGAUSS_SCRIPTS_RETURN`);
   * `CORENAME` changes (the script loaded a core: SAM, mrext tools):
     the existing core path (`release_for_core`, wait for `MENU`,
     `acquire`); the script keeps running in tty2 until it ends.
5. **Edge cases**: F12 during the script (Main's VT is still 1 in its
   cache, so Main hides the framebuffer and opens its OSD; the script goes
   on unseen): on return the normal `acquire` path takes the screen
   again (F9). A script that reboots: as from Main. The automatic update
   check and the native updater must not run while a script runs
   (`update.sh`/`update_all` write Downloader's store, which our updater
   keeps in the same format): one lock, checked at both ends.
   `LAUNCH_ORIGIN_ID=misterstation` is optional (a Degauss convention,
   harmless).

What it reuses: `framebuffer.rs` (`pause_pages`/`resume_pages`, the
console hold and keyboard mute), the launcher's `CORENAME` watch, the
generic ioctl wrappers (`VT_ACTIVATE`/`VT_WAITACTIVE` are value requests:
two entries in `ioctl::ValueRequest`, no new `unsafe`). Our `acquire`
already recognizes Main's own Scripts session on tty2
(`framebuffer.rs` 1075-1098); our session switches back to VT1 before
acquiring, so it is never mistaken for Main's.

Costs: nothing until SCRIPTS opens; one `readdir`; while a script runs,
MiSTerStation sleeps in `poll` with its textures freed (as during a
game).

Risks: scripts that expect the OSD text mode (`fb_terminal=0`: then run
them like Main's `MENU_SCRIPTS`, or refuse; MiSTerStation needs
`fb_terminal` anyway); a script stuck waiting for a key while Main's OSD
has the focus (after F12): the user presses F9 or F12, as with Main.

Size: **M** (list and confirm screen S, session runner S, board test of
`update_all`, `wifi.sh`, a core-loading script, Ctrl-C, F12, reboot).

Batocera: no equivalent (its "ports" are games); this is a MiSTer
addition. Open question: a SCRIPTS entry in the MiSTer menus (as
proposed, like Main's and Degauss's), or also a `scripts` system in
`es_systems.cfg` (themes have no logo for it)?

## 2. Physical discs

### What Degauss does

* README L447-514, option table L1761: **Auto-run Physical Discs**, off
  by default; recognises PlayStation, Saturn, Mega CD, PC Engine CD,
  Neo Geo CD, 3DO, CD-i, MD+, SNES MSU-1; launches the **provider's** MGL
  (`/media/fat/_Physical Disc Cores/` of `MiSTer_Physical-CD`, or
  `MiSTer-disc`); the user must add `[A0CD-*] main=MiSTer_Physical-CD`
  (or `[CD-*] main=MiSTer-disc`) to every INI profile; "Automatic launch
  requires Degauss's bundled `MiSTer_Degauss` Main"[^degauss].
* `src/physical_disc.rs` header: "Main owns the Linux CD-ROM and SCSI
  work. This process only enables that worker while the option is on and
  consumes its atomic launch/error event": Degauss writes
  `/tmp/degauss_physical_disc.pid` and reads
  `/tmp/degauss_physical_disc_event` (`launch <mgl>` / `error <text>`)
  every 100 ms (`POLL_INTERVAL`), a poll, while its Main fork detects and
  identifies the disc.
* So **two** Main forks are involved: Degauss's for detection and
  identification, and the provider's for playback. The provider
  (`Main_MiSTer_Physical_Disc`, README) is "Physical Disc version of
  MiSTer Main"; its `physical_disc.cpp` opens the drive, reads raw sectors
  with `SG_IO` READ CD (`0xBE`, subchannel when the drive allows) with a
  `CDROMREADRAW` fallback, keeps a ring cache filled by a prefetch thread,
  and caps the drive at 4x (`CDROM_SELECT_SPEED`)[^physdisc].

### What stock Main and the cores offer

* No physical drive access anywhere in Main: no `/dev/sr*`, `linux/cdrom.h`
  or `SG_IO` in the tree[^main]. The CD cores' Main side (`support/psx`,
  `saturn`, `megacd`, `pcecd`, `neogeo`, `3do`, `cdi`, `pcfx`) loads
  **`.cue` and `.chd` images** through Main's file layer (`FileOpen`,
  `open(2)` on a path): `psx.cpp` `load_cue` 164-215 and 339-345,
  `megacdd.cpp` 97-234 (`FILE ... BINARY|MOTOROLA|WAVE`, `PREGAP`, a
  `.sub` subchannel file); sectors are read on demand while the core
  runs. PSX looks for LibCrypt data in `PSX/sbi.zip/<game_id>.sbi`
  (767-776), the game id read from the disc.
* The cores themselves read sectors from Main; nothing changes in them
  between an image and a disc. A file Main can `open` and `pread` is all
  they need, and absolute paths (`/tmp/...`) already work through MGL:
  MiSTerStation's unpacker launches extracted discs from `/tmp`
  (`docs/porting/mister-unpack.md`)[^ms].
* The board's kernel[^board]: `CONFIG_CDROM=y`, `CONFIG_BLK_DEV_SR=y`,
  `CONFIG_ISO9660_FS=y`, `CONFIG_UDF_FS=y`, `CONFIG_FUSE_FS=y`,
  `CONFIG_USB_STORAGE=y`, `CONFIG_USB_UAS=y`; no `CHR_DEV_SG` (`SG_IO`
  still works on `/dev/sr0` itself); no `fusermount` (MiSTerStation runs
  as root and can mount FUSE with `mount(2)`);
  `block.events_dfl_poll_msecs` = **2000**: the kernel already polls
  removable media every 2 s and sends a `change` uevent with
  `DISK_MEDIA_CHANGE=1` (or `DISK_EJECT_REQUEST=1`) on `srN`.

### Design without a Main fork

The playback needs one thing Main lacks: a file. MiSTerStation provides
it.

1. **Detection, event-driven**: the block uevent socket MiSTer mode
   already opens for game drives (`src/app/guis/mister/game_drives.rs`,
   `is_disk_added`, registered with `wait_fds`) gets a second filter:
   `SUBSYSTEM=block`, `DEVNAME=sr*`, `ACTION=add` or
   `ACTION=change` + `DISK_MEDIA_CHANGE=1`. No socket of our own, no
   timer; the 2 s media polling is the kernel's default, done whether we
   listen or not. Off: the datagrams are ignored. A disc inserted while a
   game runs is seen when the menu comes back (one `CDROM_DRIVE_STATUS`
   then).
2. **Read the disc** on a short-lived worker: `open("/dev/srN",
   O_RDONLY|O_NONBLOCK)`, `CDROM_DRIVE_STATUS` (`CDS_DISC_OK`),
   `CDROM_DISC_STATUS`, the TOC (`CDROMREADTOCHDR`/`CDROMREADTOCENTRY`),
   then sectors: cooked 2048-byte reads through the block device for
   ISO 9660, raw 2352-byte sectors with `CDROMREADRAW`. These all fit
   the existing generic wrappers (`ioctl::value`, `ioctl::legacy` with a
   2352-byte `Pod` buffer): **no new `unsafe`**. `SG_IO` (multi-sector
   reads, subchannel) needs pointers inside `sg_io_hdr`, hence one new
   wrapper: only if measurement shows `CDROMREADRAW` too slow (unsafe
   policy).
3. **Identify, offline**: `src/app/hasher/cheevos/disc.rs` already
   re-implements rcheevos' console rules over any sector `Source` (cue,
   GDI, CHD, raw): ISO 9660 file lookup, PlayStation executable from
   `SYSTEM.CNF`, PC Engine CD (`pce_track`), the CD headers[^ms]. A
   `Source` over the drive gives: the system (PSX `PLAYSTATION` system
   id / `SYSTEM.CNF`; Saturn `SEGA SEGASATURN`; Mega CD
   `SEGADISCSYSTEM`/`SEGABOOTDISC`; PC Engine CD `PC Engine CD-ROM
   SYSTEM`; Neo Geo CD `IPL.TXT`; 3DO Opera volume; CD-i `CD-I`), the
   serial (PSX `SLUS-00594`, Saturn/Mega CD product number in the
   header) and the RetroAchievements hash. Audio-only and unknown discs
   are ignored, as Degauss does. The title: a local serial → title table
   when one is shipped (licence of the source to decide, see open
   questions), else the scraper when the user asks and a network is
   there, else "<System> disc <serial>".
4. **Serve it**: a read-only FUSE server mounted at
   `/tmp/misterstation/disc` (tmpfs), started only for the launch. It
   exposes `<Name>.cue` and one raw `.bin` per track (Redump layout, the
   layout every MiSTer CD core is tested with), sizes from the TOC. The
   protocol is plain `read`/`write` on `/dev/fuse` (`INIT`, `LOOKUP`,
   `GETATTR`, `OPEN`, `READ`, `READDIR`, `RELEASE`, `FORGET`, `STATFS`;
   headers as `bytemuck` structs) and the mount is `rustix::mount`: no
   `unsafe`, no C dependency, no `fusermount`. Reads go through a bounded
   ring cache (4-8 MB) filled by a prefetch thread, the drive capped with
   `CDROM_SELECT_SPEED` (the provider's 4x), opened with
   `FOPEN_DIRECT_IO` so the kernel's page cache does not grow with the
   disc. The name is stable per disc (serial and title), so Main's saves
   (`saves/PSX/<name>.sav`, memory cards) follow the game across
   sessions, as with an image. A `.sbi` is not generated: Main finds it in
   `sbi.zip` by game id, as for images.
5. **Launch**: the system's existing `<mister>` spec in
   `es_systems.cfg` (`psx`, `saturn`, `segacd`, `pcenginecd`, `neogeocd`,
   `3do`, `cdimono1`, `pcfx` all have one) gives the core and the slot; the
   launcher writes the MGL with the absolute `.cue` path, as for an
   unpacked disc. The FUSE threads live while the core runs (the UI
   thread sleeps on `CORENAME`, as for any game); unmounted when the
   menu core is back, or `EIO` after an eject (a real console with its
   lid open).
6. **UI**: Batocera has nothing similar, so a MiSTer addition: off by
   default (PHYSICAL DISCS: OFF / ASK / AUTO-LAUNCH), a notification
   "PlayStation disc: <title>" with LAUNCH, and optionally "launch at
   start" (the provider's `PHYSICAL_DISC_BOOT`). A COPY TO LIBRARY action
   (rip to the system's folder as cue/bin, progress screen) can come
   later: same reader, no FUSE.

Costs: off, nothing (the uevent filter drops the datagram). On, no
drive: nothing. A disc inserted: one worker for a few hundred sector
reads. While a disc game runs: two threads, the ring (4-8 MB), CPU for
about 350 KB/s of 2x CD data, negligible on the A9.

Risks:

* **Latency**: Main reads sectors synchronously in its loop; a USB drive
  seek takes 100-250 ms. The providers have the same problem and solve it
  with a ring and prefetch, which the FUSE server keeps; FUSE adds a
  context switch per request (tens of microseconds). Must be measured per
  core on the board with a real drive (audio stutters, PSX/Saturn seek
  timing).
* **Track layout**: each core's cue parser has its quirks (pregaps,
  `INDEX 00`, multi-track single files); the Redump per-track layout is
  the safe one but pregap lengths must come from the disc (subchannel Q,
  or the standard 2 s after a data track). Check per core.
* **Multi-disc games**: Main switches discs through its OSD image picker;
  with a physical swap, the FUSE files keep their names but Main keeps
  the old TOC. A "Disc 2" cue appearing in the same folder after a media
  change, picked in the OSD, is the likely answer; to test.
* **Subchannel-dependent discs** (Mega CD `.sub`, LibCrypt without
  `sbi.zip`): need `SG_IO` subchannel reads (one unsafe wrapper).
* **Third-party providers**: a user who installed `MiSTer_Physical-CD`
  can already launch its MGLs from MiSTerStation (a `_Physical Disc
  Cores` system); that is the provider's Main fork, chosen by the user
  per core in their INI, not ours. Whether to offer it is an owner
  decision (our OPTIONAL DATABASES deliberately exclude
  `MultiDatabases/physical-disc`, `docs/porting/mister-system-update.md`).

Size: **L** (detection and identification S-M, FUSE server and cache M,
launch S, per-core board validation with a drive M).

## 3. Analog CRT output

### What Degauss does

* README L577-602 ("CRT-optimised. 352×240 with 1:1 pixel mapping to a
  15 kHz analog output"); L739-875: "Native CRT output requires the
  bundled Degauss Main and Menu"; `[Menu]` INI keys read by its Main:
  `degauss_native_analog=1` (framebuffer at native 15 kHz on analog
  while HDMI keeps `video_mode`), `degauss_crt_only=1` (HDMI off while
  Degauss owns the display), `degauss_analog_video_mode=<modeline>`;
  the "older shared-scaler setup" (`vga_scaler=1` + a 15 kHz
  `video_mode`, both outputs at the same timing); S-Video/composite
  colour fix with a 13.5 MHz mode and `fb_hscale=2`
  (L3290-3306)[^degauss].
* Its private menu core (`support/menu-core/Degauss_Menu.SOURCE.txt`,
  patch on Menu_MiSTer `fa0127c`): "A second hardware reader presents the
  same Linux framebuffer at native Menu timing. HDMI retains the existing
  scaler and its independent mode"; the timing comes from its Main
  ("the original ten-word command must keep its original meaning") in
  Main's 20 MHz pixel units[^degauss].
* Options (L1746, L1775-1779): CRT image smoothing, edge margins, screen
  position, 90° rotation; video effects and INI profile switching go
  through its Main (`src/video_preset.rs`: `fb_preset` on the FIFO;
  `src/ini_profile.rs`: `ini_profiles`, `load_core menu.rbf`).

### What stock Main and the menu cores offer

* **Stock already does native analog for the framebuffer**, since
  October 2026:
  * Main #1337 (2026-10-05)[^main-1337]: `fb_terminal=2` "enabled, sized
    for VGA without scaler (15/31kHz)". `video.cpp` 3691-3696:
    `con_crt = fb_terminal == 2 && !vga_scaler && !video_is_direct()`;
    the console mode becomes 640x240 (`menu_pal`: 288; 
    `forced_scandoubler`: x2, 31 kHz); `fb_write_module_params`
    (3561-3582) loads 8-pixel console fonts on tty1 and tty2;
    `vga_nag()` (`menu.cpp` 981-1009, the "If you see this, then you need
    to modify MiSTer.ini" OSD drawn on VGA only) is skipped in that case.
    `cfg.cpp`:72 accepts 0-2.
  * Menu_MiSTer #39 (`d83ffe2`, released in `menu_20261010.rbf`,
    still in `menu_20261203.rbf`)[^menu]: `rtl/console_out.sv` reads the
    Linux framebuffer from DDR3 (`LFB_BASE/WIDTH/HEIGHT/STRIDE/FMT`, new
    `MENU_CORE` ports of `sys_top`) and shows it **1:1, centred**, on the
    core's own video: 640 visible pixels, 240/288 lines (480/576 with
    `forced_scandoubler`), 12.5 MHz pixel clock, 15.73 kHz / 60 Hz (PAL
    15.63 kHz / 50 Hz), only for 8888 framebuffers that fit.
  * So with the official menu core, `fb_terminal=2`, `vga_scaler=0`,
    `direct_video=0`: the analog port shows the framebuffer at native
    15 kHz while HDMI shows the same framebuffer through the scaler at
    its own `video_mode`. **CRT + HDMI together, stock**, limited to a
    framebuffer of at most 640x240 shown 1:1.
* **Our menu core removed it**: `menu.sv` 483-495, "The Linux console on
  the analog output (console_out, fb_terminal=2) is not kept: the
  compositor reads Main's framebuffer at the HDMI output instead"; the
  analog output shows the menu's noise (`docs/design.md` §9 of the menu
  repository)[^ms-menu]. The compositor sits after `ascal`, at the HDMI
  clock.
* Other routes, unchanged by our core (`sys_top.v`)[^ms-menu]:
  * `vga_scaler=1`: VGA gets the scaler's output after the compositor,
    the shadow mask and the OSD (`vga_scaler_out` fed by `hdmi_*_osd`,
    1526-1540; `vgas_en`, 1569-1578): today's documented route
    (`docs/MISTER.md` "MiSTer.ini"). Both ports share one timing, so a
    15 kHz `video_mode` means a CRT only;
  * `direct_video=1`: while the framebuffer is shown Main sets `vga_fb`
    (`user_io.cpp` 2939-2943, `video_fb_enable` 3651), so HDMI and VGA
    carry the scaler output (1319, 1370-1373); `fb_cmd1` has a "TV
    240P/288P" placement for it (`video.cpp` 4340-4345). Our compositor
    under direct video is an open follow-up (`docs/porting/follow-ups.md`).
* Settings already there in MiSTerStation: `ScreenRotate` and
  `ScreenOffsetX/Y` are applied by the fbdev backend's `Blitter`
  (`src/core/backend/fbdev.rs`); no MiSTer row (follow-up Y22). The INI
  writer accepts `fb_terminal` 0-2 and lists `vga_scaler`,
  `forced_scandoubler`, `direct_video`, `menu_pal`
  (`src/app/mister/system/ini.rs`). Changing the INI takes effect when
  Main restarts, which a menu-core load does (`menu_core.rs`, the
  storage switch).

### Design without a Main fork

**Rows (S)**: MiSTer SYSTEM SETTINGS: SCREEN ROTATION (`ScreenRotate`,
as follow-up Y22 says; Batocera's display rotation row) and SCREEN
OFFSET X/Y (`ScreenOffsetX/Y`), applied when the screen is next taken
(the backend is recreated at each acquisition). Costs nothing at rest.

**Phase 1 (M), stock menu core**: a CRT OUTPUT row (OFF / 15 KHZ / 31
KHZ) that writes `fb_terminal=2`, `vga_scaler=0`, `direct_video=0` and
`forced_scandoubler` in `[Menu]` with the existing INI writer (backup,
read-back), then reloads the official `menu.rbf`. MiSTerStation then:

* does **not** load its own core while CRT output is on (until phase
  2), so the official `console_out` drives the analog port;
* detects the case from what Main wrote (console mode 640x240/288/480,
  and the INI), and switches its resolution policy: the themes are laid
  out at **640x480** (4:3, square pixels: what ES draws at 640x480, so
  RetroPie themes render as in ES at that size; how Batocera's CRT
  setups size ES is not checked here), and the fbdev `Blitter` writes it
  into a **640x240** framebuffer by averaging line pairs (or every other
  line: a row), a cheap pass folded into the dirty-rectangle copy it
  already does. At 31 kHz the 640x480 frame is copied 1:1;
* uses the software path only (no FPGA layers on the official core
  anyway). 640x480 is 59 % of today's 960x540 default on the official
  core: cheaper.

Limits of phase 1: HDMI shows the 640x240 framebuffer integer-scaled
(1920x720 at 1080p), so a 4:3 picture looks squashed on the TV when both
are connected; the analog reader is not synchronized with the HDMI vsync
MiSTer_fb paces to, so scrolling can tear on the CRT; no 480i; the
FPGA's video acceleration is off.

**Phase 2 (L FPGA + M MiSTerStation), our menu core**:

* Merge upstream `menu_20261203` and bring `console_out` back as an
  **analog reader** beside the compositor (its own small DDR3 read port
  or an arbitrated share; about 37 MB/s for 640x240x60, against the
  compositor's hundreds; one 64-bit x 1024 line buffer). The last fit
  used 26 % of the ALMs and 29 % of the RAM blocks[^ms-menu].
* Extend it, configured by **MiSTerStation through the descriptor ABI**
  (a new version: mode word and status bits), never by Main:
  * sources up to 640x480: **480i/576i** (even lines on one field, odd on
    the other, `VGA_F1`, half-line vsync), with an optional 3-tap
    vertical flicker filter; **240p/288p from 640x480** with a 2:1 line
    filter in the FPGA (phase 1's blit moves there, the framebuffer stays
    640x480); 2x horizontal repeat for 320-wide layouts; 1:1 as today;
  * **tear-free**: the reader follows the two-page mode (P1080-1) and
    switches pages at its own vsync; the status block gets an analog
    frame counter that MiSTerStation's pacing waits on when the CRT is
    the master;
  * horizontal/vertical **position** in the timing generator (moves the
    raster, nothing cropped), as a second meaning of SCREEN OFFSET when
    the CRT output is on.
* HDMI keeps its own `video_mode`; Main's `fb_cmd1` window shows the
  640x480 framebuffer at 1280x960 on 1080p (4:3, correct) and the
  compositor's FPGA layers keep working there; on the analog side only
  what is in the framebuffer is seen, so in CRT mode MiSTerStation keeps
  the UI in the framebuffer (software path for videos and backgrounds; at
  640x480 that is affordable).
* Main is unchanged; the user still needs `fb_terminal=2` (else
  `vga_nag` covers the analog picture with its OSD, and the console mode
  is not CRT-sized), which phase 1's row already writes.

Risks: Y/C (S-Video, composite) colour at the menu's 12.5 MHz pixel
clock: Degauss needed a fix for it (its README L3290-3306 and RA Main
notes); `sys/yc_out.sv` and Main's `yc.txt` for `MENU` to check on the
board. 240-line layouts: ES themes at 640x480 halved to 240 lines lose
detail in small text (480i keeps it, with interlace flicker); a true
320x240 layout is an option for CRT-made themes. Direct-video adapters:
the framebuffer goes through the scaler there; to test with the existing
follow-up. FPGA timing closure and board time (Quartus builds, a CRT on
the board's VGA port).

## What MiSTerStation already has

| Need | Existing piece |
|---|---|
| Free the screen for a non-core command and take it back | `SharedPlatform::release`/`reacquire` (`src/app/es_main.rs`), `FbOwner::pause_pages`/`resume_pages` (`src/app/mister/framebuffer.rs`), the console hold and keyboard mute (`fb_pages.rs`) |
| Main's tty2 Scripts session recognized | `framebuffer.rs` 1075-1098 (F9 after `MENU_SCRIPTS_FB2`) |
| Wait for a core or the menu, event-driven | `CoreNameWatcher` (`src/app/mister/launcher.rs`) |
| Block device uevents in the main loop | `game_drives.rs` (`is_disk_added`, `wait_fds::watch`), `system_status::events::uevent_socket` |
| ioctls without new `unsafe` | `src/core/sys/ioctl.rs` (`value`, `legacy`, `read`, `read_write`) |
| CD console identification, ISO 9660, cue/CHD reading | `src/app/hasher/cheevos/disc.rs`, `chd.rs` |
| MGL launch of a disc from `/tmp` | `launcher.rs`, `mgl.rs`, the unpacker's per-launch folders (`docs/porting/mister-unpack.md`) |
| CD systems with a core and slot | `resources/mister/es_systems.cfg` (`psx`, `saturn`, `segacd`, `pcenginecd`, `neogeocd`, `3do`, `cdimono1`, `pcfx`) |
| INI read and safe write, Main restart | `src/app/mister/system/ini.rs` (`FB_TERMINAL` 0-2), `menu_core.rs` and `storage.rs` (`load_core` and the wait) |
| Rotation and offset | fbdev `Blitter` (`ScreenRotate`, `ScreenOffsetX/Y`); follow-up Y22 |
| Menu core and its ABI | `src/app/mister/compositor/`, `menu_core.rs`; `docs/porting/mister-fpga.md` |

## Recommended order

1. CRT rows: SCREEN ROTATION and SCREEN OFFSET (S; closes Y22).
2. Scripts (M): the most asked-for, all in userspace, no FPGA.
3. CRT phase 1 (M): CRT + HDMI with stock Main and the official core,
   at the cost of the squashed HDMI picture and possible tearing.
4. Physical discs (L): detection and identification first (shows the
   disc, no launch), then the FUSE server, then board validation per
   core with a real drive.
5. CRT phase 2 (L): our core's analog reader (merge `menu_20261203`
   first), 480i, the line filter, tear-free pages, position.

## Open questions for the owner

Answered on 2026-12-14 to 2026-12-17: see "Status" at the top.

1. Scripts: a SCRIPTS entry in the MiSTer menus only, or also a
   `scripts` system in `es_systems.cfg`? Keep Main's one-time warning
   (and share its `script_confirm`)? Set `LAUNCH_ORIGIN_ID`?
2. Discs: which serial → title database may be shipped (Redump-derived
   tables and libretro's databases have licences to check), or titles
   only from the scraper when online? AUTO-LAUNCH or ASK by default when
   the option is on? COPY TO LIBRARY wanted? Offer third-party providers'
   MGLs (`_Physical Disc Cores`, a Main fork chosen by the user per
   core)? Is a USB optical drive and a few discs (PSX, Saturn, Mega CD,
   PC Engine CD) available for the board tests?
3. CRT: is phase 1's squashed HDMI picture acceptable until phase 2? The
   default analog mode: 480i (sharp text, flicker) or 240p from 640x480
   (stable, softer)? Is a 320x240 layout wanted for CRT-made themes? Is
   a CRT available on the board's VGA port (and an S-Video/composite
   adapter) for the tests?
4. Phase 1 does not load our core while CRT output is on (the official
   core's `console_out` is the only analog path until phase 2): agreed?

[^degauss]: Degauss at f1f0d53 (README.md, src/scripts.rs, src/script_handover.rs, src/physical_disc.rs, src/ini_profile.rs, src/video_preset.rs, support/menu-core/, support/ra-main/README.md); PolyForm Noncommercial, behaviour only
[^main]: Main_MiSTer at ac2e102 (menu.cpp, video.cpp, user_io.cpp, input.cpp, cfg.cpp, support/psx/psx.cpp, support/megacd/megacdd.cpp)
[^main-1337]: Main_MiSTer #1337, 2026-10-05: terminal sized for VGA without scaler (fb_terminal=2)
[^menu]: Menu_MiSTer (d83ffe2 #39: rtl/console_out.sv; releases menu_20261010.rbf, menu_20261203.rbf)
[^ms-menu]: MiSTerStation menu core at 6dbb69e (menu.sv, sys/sys_top.v, docs/design.md; private)
[^physdisc]: Main_MiSTer_Physical_Disc at ad2da72 (README.md, support/physical_disc/physical_disc.cpp), a Main fork
[^ms]: MiSTerStation at ad1190cc
[^menus]: Porting notes: MiSTer system menus (SCRIPTS, DISPLAY)
[^crt]: Porting notes: MiSTer display rows and CRT output
[^board]: The owner's DE10-Nano, read-only, 2026-12-14
