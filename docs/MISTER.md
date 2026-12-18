---
type: Integration Guide
title: MiSTerStation on MiSTer FPGA
description: How MiSTerStation takes over the MiSTer Linux framebuffer, launches cores through MGL and /dev/MiSTer_cmd, and comes back when the user returns to the menu core.
tags: [mister, fpga, framebuffer, mgl, launcher, es_systems]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-18T12:00:00Z }
sources:
  - { id: main-input, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp", title: "Main_MiSTer input.cpp (command FIFO, uinput, EVIOCGRAB, input_switch)" }
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/video.cpp", title: "Main_MiSTer video.cpp (video_fb_enable, video_cmd, fb_write_module_params, video_chvt)" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/menu.cpp", title: "Main_MiSTer menu.cpp (F9/F12, Scripts, MGL state machine, menu_key_get)" }
  - { id: main-user-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/user_io.cpp", title: "Main_MiSTer user_io.cpp (user_io_init, CORENAME, user_io_kbd, HomeDir)" }
  - { id: main-fpga-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/fpga_io.cpp", title: "Main_MiSTer fpga_io.cpp (fpga_load_rbf, app_restart)" }
  - { id: main-mra-loader, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/arcade/mra_loader.cpp", title: "Main_MiSTer mra_loader.cpp (xml_load, get_rbf, scan_mgl, setname)" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/file_io.cpp", title: "Main_MiSTer file_io.cpp (findPrefixDir, getRootDir, get_display_name, isXmlName)" }
  - { id: main-cfg, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/cfg.cpp", title: "Main_MiSTer cfg.cpp (MiSTer.ini options and defaults)" }
  - { id: main-osd, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/osd.cpp", title: "Main_MiSTer osd.cpp (OsdEnable/OsdDisable keyboard focus)" }
  - { id: main-sxmlc, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/sxmlc.c", title: "Main_MiSTer sxmlc.c (XML parser: entity decoding)" }
  - { id: main-st, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/st/st_tos.cpp", title: "Main_MiSTer st_tos.cpp (tos_mgl_load)" }
  - { id: main-audio, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/audio.cpp", title: "Main_MiSTer audio.cpp (set_volume)" }
  - { id: kernel-fb, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/drivers/video/fbdev/MiSTer_fb.c", title: "MiSTer_fb kernel framebuffer driver" }
  - { id: es-filedata, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileData.cpp", title: "EmulationStation FileData::launchGame" }
  - { id: es-systemdata, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp", title: "EmulationStation SystemData::loadSystem" }
  - { id: es-systems-md, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/SYSTEMS.md", title: "EmulationStation SYSTEMS.md" }
  - { id: zaparoo-catalog, resource: "https://github.com/ZaparooProject/zaparoo-core/blob/main/mister/catalog/catalog.json", title: "Zaparoo MiSTer core catalog (rbf, folders, MGL slots)" }
  - { id: zaparoo-mgl, resource: "https://github.com/ZaparooProject/zaparoo-core/blob/main/mister/mgl/mgl.go", title: "Zaparoo MGL generator" }
  - { id: mrext-systems, resource: "https://github.com/wizzomafizzo/mrext/blob/main/pkg/games/systems.go", title: "mrext system table" }
  - { id: fpga-notes, resource: porting/mister-fpga.md, title: "MiSTer FPGA compositor porting notes" }
  - { id: crt-notes, resource: porting/mister-crt.md, title: "MiSTer display rows and CRT output porting notes" }
  - { id: discs-notes, resource: porting/mister-physical-discs.md, title: "Physical discs on MiSTer porting notes" }
---

# MiSTerStation on MiSTer FPGA

MiSTerStation is a Linux process that runs next to `Main_MiSTer` on the
DE10-Nano. It shows the EmulationStation UI in the Linux framebuffer
(`/dev/fb0`). It never runs emulators: it asks Main to load an FPGA core
with the game. The code is in `src/app/mister/`. The porting notes are in
[MiSTer porting notes](porting/mister.md).

# Installation

| File | Installed as |
|---|---|
| `misterstation` (built for `armv7-unknown-linux-musleabihf`) | `/media/fat/misterstation/misterstation` |
| `resources/` | `/media/fat/misterstation/resources/` |
| `resources/mister/es_systems.cfg` | `/media/fat/misterstation/.emulationstation/es_systems.cfg` |
| `resources/mister/misterstation.sh` | `/media/fat/Scripts/misterstation.sh` |
| `tools/convert-videos/convert_videos.py`, the video conversion tool run on a computer ([guide](video-conversion.md)) | `/media/fat/misterstation/tools/convert_videos.py` |
| `tools/offline-update/prepare_offline_update.py`, the offline update folder's tool run on a computer ([below](#offline-updates)) | `/media/fat/misterstation/tools/prepare_offline_update.py` |
| MiSTerStation's menu core (optional, built from its own repository) | `/media/fat/misterstation/misterstation-menu.rbf` |

`resources/mister/install.sh [--autostart]` does all of the above. It
checks `MiSTer.ini` but never edits it. `--autostart` adds
`/media/fat/Scripts/misterstation.sh --boot &` to
`/media/fat/linux/user-startup.sh`.

## MiSTer.ini

| Option | Value | Why |
|---|---|---|
| `fb_terminal` | `1` (the default[^main-cfg]) | F9 only shows the Linux framebuffer when it is set[^main-menu]. |
| `vga_scaler` | `1` with the analog VGA output to a monitor | Otherwise Main shows an "If you see this, then you need to modify MiSTer.ini" OSD on VGA (`vga_nag`)[^main-menu]. For a CRT, use CRT OUTPUT instead ([below](#the-analog-output-crt-output)). |
| `fb_size` | `0` (auto) | Sets the console size MiSTerStation divides from. `fb_cmd1` picks the real size anyway. |
| `log_file_entry` | optional | Main then also writes `/tmp/OSD_VISIBLE`, `/tmp/FULLPATH`, `/tmp/STARTPATH`[^main-user-io]. |
| `bootcore` | unset | Otherwise a core loads at boot before the UI shows. |

## Starting and stopping

* From Main's **Scripts** menu, run `misterstation`. If it is already
  running, the script sends it `SIGUSR1` and it takes the screen back. This
  is the way back for gamepad-only users, who have no F9.
* At boot: `misterstation.sh --boot`, from `user-startup.sh`.
* `misterstation.sh --stop` sends `SIGTERM`. MiSTerStation then gives the
  console back and presses F12 to show Main's menu.

The quit menu's **Restart system** and **Shutdown system** signal BusyBox
init (`SIGTERM` reboots, `SIGUSR2` powers off, which halts the
DE10-Nano: it cannot cut its own power), since MiSTer Linux has no
`shutdown` command for ES's `sudo shutdown` (`power.rs`).

`HOME` is `/media/fat/misterstation`, so ES's `~/.emulationstation` (settings,
gamelists, themes) lives on the SD card.

The script reads three variables, for trying another build or another
home without touching the install: `MS_DIR` (the home folder, default
`/media/fat/misterstation`), `MS_BIN` (the binary, default
`$MS_DIR/misterstation`) and `MS_ARGS` (default `--video fbdev --renderer
software`). It passes `--home "$MS_DIR"` as well as setting `HOME`: like
ES, MiSTerStation takes the binary's folder as its home, before `HOME`,
when that folder holds `.emulationstation/es_systems.cfg`, so an `MS_BIN`
from the install with another `MS_DIR` ran on the install's home.

# Owning the screen

## What Main does

* `/dev/fb0` is the `MiSTer_fb` driver. Its memory is shown only when Main
  points the scaler at it: `video_fb_enable(1, 0)`[^main-video].
* On the menu core with `fb_terminal=1`, **F9** toggles it, but only while
  the OSD has keyboard focus. It also calls `video_chvt(1)`[^main-menu].
  While the fb is shown, F9 goes to the core, not the menu. **F12** (or a
  pad's menu button, mapped to `KEY_MENU`) hides it and opens the OSD[^main-menu][^main-user-io].
* `video_fb_enable(1, 0)` writes the console mode
  (`8888 1 <w> <h> <w*4>`) to `/sys/module/MiSTer_fb/parameters/mode`. It
  does this on Main's offload thread, so the write is asynchronous. It then
  calls `input_switch(0)`[^main-video].
* `input_switch(g)` sets `EVIOCGRAB` to `grabbed | osd_visible` on every
  evdev device Main opened. Main opens every `/dev/input/event*` except its
  own `MiSTer virtual input`. It reopens all of them whenever `/dev/input`
  changes[^main-input].
* After F9, the menu state goes to `MENU_NONE1`, then `vga_nag()`, then
  `OsdDisable()`. This drops the OSD focus, so all devices end up
  **ungrabbed** while the fb is shown[^main-menu][^main-osd].
* Menu keys are debounced: `menu_key_get` only returns a key that stayed
  stable for 20 ms[^main-menu].
* While the fb is shown, Main also turns pad presses into arrow, Enter, Esc
  and Space keys on its own uinput device ("MiSTer virtual input")[^main-input].

## What MiSTerStation does (`framebuffer.rs`)

1. **Virtual keyboard.** At startup it creates a uinput keyboard,
   "MiSTerStation virtual keyboard", with key codes 1..255. It keeps the
   keyboard for the life of the process, because Main rescans every device
   each time one appears or disappears. Each key is held for 150 ms, which
   beats the 20 ms debounce; the F9 that shows the framebuffer is released
   as soon as Main ungrabs the devices (it acted on the key).
2. **Main ready.** It waits until `/tmp/CORENAME` reads `MENU`, and until a
   `MiSTer` process has our `/dev/input/eventN` open (checked through
   `/proc/<pid>/fd`).
3. **Visibility probe.** Main grabs or ungrabs every device it opened, ours
   included. So `EVIOCGRAB(1)` on our own node gives the state: `EBUSY`
   means Main holds the grab (fb hidden, or the OSD has focus). Success,
   which we release at once, means the fb is shown.
4. **Show.** When hidden, it sends F9 and waits for the ungrab. If tty2 is
   active and the fb is shown, a Scripts session has finished and Main is
   waiting for a key release. A key tap dismisses it, and the next F9 shows
   the fb on VT1[^main-menu].
5. **Resolution.** It waits until `res_count` changes, which means the
   console-mode write has landed. It reads the console size from `mode`,
   chooses a size, and sends `fb_cmd1 8888 1 <w> <h>`. Then it waits until
   `mode` reads `8888 1 <w> <h> <stride>`, and checks again after 100 ms
   that the value held. When the console mode already is that size and
   its write was seen landing, no `fb_cmd1` is sent and there is nothing
   to settle.
6. **Console.** It sets `KD_GRAPHICS` on the active VT, so fbcon stops
   drawing the tty1 login prompt over the UI. It restores the previous mode
   when it lets go of the screen.

`FbOwner::poll()` (about once a second) watches CORENAME and runs the probe.
It reports `Hidden` (the user pressed F12), `Shown` (the user pressed F9
again, so the mode is re-applied), or `CoreRunning` (a core was loaded from
the OSD).

## Resolution and pixel layout

`fb_cmd1 <fmt> <rb> <w> <h>` is only honored while the fb is shown on the
menu core. A width or height below 120, or above the output size, falls
back to the output size. Main scales by the largest integer factor that
fits, and centers the result. The stride is `(w * bpp + 15) & ~15`[^main-video].
The default policy, `Resolution::ByCore`, depends on the menu core that
runs when the screen is taken (the owner's decision of 2026-11-15, see
the [FPGA acceleration study](research/mister-fpga-acceleration.md)):

* with MiSTerStation's menu core, `Auto { 1920, 1080 }`: the output's own
  size up to 1080p, and 1920x1080 on 2160p. Its FPGA layers make that
  size smooth (a video view takes about 60 % of a core at 1920x1080);
* on the official menu core, where the software renderer draws every
  pixel, `Auto { 960, 540 }`: 1080p gives 960x540, 720p gives 640x360,
  and 1024x768 gives 512x384 (carousel at 56 frames per second at
  960x540, below 12 at 1920x1080). It was `{ 640, 480 }` (1080p at
  640x360, scale 3) before the NEON and two-core renderer.

`Auto` takes the largest `console / n` that fits, so the result is
always an exact integer scale. `--resolution W H` sets another size on
either core.

The driver's `setup_fb_info` with `8888` places red, green and blue at bits
0, 8 and 16. `rb = 1` swaps red and blue. With MiSTerStation's `rb = 1`,
each pixel is a little-endian `u32 0x00RRGGBB` (bytes B, G, R, X). That is
ARGB8888 with the top byte unused; Main's own background drawing writes
`0x888888`. A mode change clears the buffer and bumps `res_count`[^kernel-fb].
After every `acquire()`, the display backend must therefore reopen
`/dev/fb0`, re-read `FBIOGET_FSCREENINFO`/`VSCREENINFO`, and repaint
everything.

## Screen rotation and offsets

SYSTEM SETTINGS > DISPLAY has SCREEN ROTATION (AUTO, then 0, 90, 180 or
270 degrees clockwise) and SCREEN OFFSET X / Y (-100 to 100 pixels). They
are ES's `--screenrotate` and `--screenoffset`, kept across restarts in
`es_settings.cfg` (`SavedScreenRotate`, `SavedScreenOffsetX/Y`), and
applied when the menu closes: MiSTerStation takes the screen again with
them. A quarter turn gives a portrait screen (a monitor turned for
vertical games); the menus then close and the views are rebuilt for the
new size. The command-line options still win at startup.

* AUTO, the default, turns the screen as Main_MiSTer turns its own menu:
  `osd_rotate=1` in `MiSTer.ini` (rotate right, a monitor turned
  clockwise) gives 270 degrees, `osd_rotate=2` (rotate left) 90 degrees,
  anything else 0. It is read again each time MiSTerStation takes the
  screen (at start, after a game), so a change of `osd_rotate` or of the
  INI selected in Main's menu is followed.
* A new rotation is tried first: once the screen has turned,
  MiSTerStation asks whether to keep it. KEEP saves it; REVERT, back, or
  15 seconds without an answer bring the previous rotation back (an
  unreadable screen fixes itself). Folders keep their own rotation
  (GAMELIST OPTIONS > FOLDER SCREEN ROTATION), tried the same way.

## The analog output (CRT OUTPUT)

SYSTEM SETTINGS > DISPLAY > CRT OUTPUT shows MiSTerStation on a CRT
connected to the analog output, with stock Main and the official menu
core (phase 1; details in the [display and CRT notes](porting/mister-crt.md)[^crt-notes]):

| Choice | What the CRT gets | `MiSTer.ini` `[Menu]` |
|---|---|---|
| OFF (default) | Main's usual analog output | as it was before |
| 15 KHZ | 240p (288p with `menu_pal`), 15.7 kHz | `fb_terminal=2`, `vga_scaler=0`, `direct_video=0`, `forced_scandoubler=0` |
| 31 KHZ | 480p (576p), 31 kHz | the same with `forced_scandoubler=1` |

* Choosing 15 KHZ or 31 KHZ asks first, writes those four options in the
  menu core's own section (the games keep the user's `[MiSTer]` options;
  the previous file goes to `MiSTer.ini.bak`), then Main restarts its
  menu core to read them. MiSTerStation comes back laid out at 640x480,
  each pair of rows averaged into Main's 640x240 console at 15 kHz, or
  drawn 1:1 at 31 kHz.
* OFF puts the four options back as they were (the original file byte
  for byte when nothing else changed in it; what MiSTerStation recorded
  is in `misterstation/crt-output.txt` and `crt-output.ini` on the SD
  card until then), and Main restarts its menu core again.
* While it is on, MiSTerStation does not load its own menu core
  (`misterstation-menu.rbf`, below): only the official one shows the
  console on the analog output for now. So videos and backgrounds are
  drawn by the CPU, as without the core.
* With HDMI connected too, the TV shows the same picture scaled by Main:
  at 15 kHz it looks squashed (1920x720 on 1080p). Scrolling can tear on
  the CRT (its timing is not the HDMI one MiSTerStation waits for).
  480i, a tear-free CRT picture and HDMI at its own aspect come with
  MiSTerStation's menu core later (phase 2).
* Setting the options by hand in `MiSTer.ini` works the same:
  MiSTerStation recognizes Main's CRT console at each start and return
  from a game.

## MiSTerStation's menu core (FPGA compositor)

MiSTerStation's own menu core is a fork of the menu core that composes
layers at the HDMI output (see the [FPGA acceleration study](research/mister-fpga-acceleration.md)).
To use it, put it as `misterstation-menu.rbf` into MiSTerStation's
folder, next to the `misterstation` binary:
`/media/fat/misterstation/misterstation-menu.rbf`. `install.sh` does it
when the release directory holds `misterstation-menu.rbf` (a release
without it keeps the installed one). Nothing is to configure, whatever
the resolution:

* each time MiSTerStation takes the screen (at startup, back from a
  game, F9 from Main's menu) on the official menu, it asks Main to load
  that file (`load_core`), waits for Main to restart, and takes the
  screen again: about a second more than without the core (estimated);
* it finds the core by its status block in DDR, with a frame counter
  that moves; the official `menu.rbf` is never replaced or written, so
  the updaters keep it and it stays the fallback;
* a file that does not bring the core up (a corrupt or older copy,
  another core) is not loaded again until it is replaced: MiSTerStation
  logs a warning and goes on with the official menu, drawing everything
  itself as always. Without the file nothing changes.

Do not copy a file you are not sure of: a bitstream that fails to
configure the FPGA makes Main quit, as it would from its own menu, and
the board must then be restarted.

With the core:

* the UI is drawn into `/dev/fb0` as before and looks the same;
* videos played with the FFmpeg build go to the FPGA's video layer: the
  CPU no longer converts, scales or redraws them, and they are scaled
  bilinearly to the TV's resolution (smoother than before);
* what a theme draws over a video (bezels, texts, subtitles, menus) is
  drawn as before, over it;
* a video with a rounded-corner, saturation or tint effect, a rotated
  video, a screen with a `screenshader`, or a second video at the same
  time, is drawn by the CPU as before.

Launching a game or quitting MiSTerStation turns the core's table off,
so the core shows Main's framebuffer as the official menu does; the core
stays loaded after `misterstation.sh --stop` and works as the menu. A
game returns to the official menu, from which MiSTerStation loads its
core again. The
details, differences and costs are in the [compositor notes](porting/mister-fpga.md)[^fpga-notes].

## Input

* Never `EVIOCGRAB` devices from the evdev backend. Main must keep seeing
  F12 and the pad menu button, and the visibility probe depends on Main
  being the only grabber.
* Ignore the devices named `MiSTer virtual input` (Main's pad-to-keys
  device) and `MiSTerStation virtual keyboard`. Otherwise one pad press
  arrives twice.
* While the fb is shown, Main still acts on F12 (or the menu key): it
  hides the fb. The other keys of `menu.cpp`'s global switch (F1 changes
  the menu background, F7, F9 to F11) only reach it while the OSD is
  visible: `user_io_kbd` passes a key to the menu only then, and
  otherwise to the core[^main-user-io][^main-menu]. With MiSTerStation
  shown the OSD is hidden, so F1 can be one of its keys (checked on the
  board: no `MENU.CFG` written in `/media/fat/config`).

# The command FIFO (`command.rs`)

Main deletes and recreates `/dev/MiSTer_cmd` at startup and opens it
`O_RDWR | O_NONBLOCK`. On each `POLLIN` it does **one** `read()` of up to
1023 bytes, then strips one trailing newline[^main-input]:

| Command | Effect |
|---|---|
| `load_core <path>` | `.mra`/`.mgl` go to `xml_load`, anything else to `fpga_load_rbf`. A relative path is resolved against the root dir. `menu.rbf` loads the menu core[^main-fpga-io]. |
| `fb_cmd0 <fmt> <rb> <div>` | fb of `output/div` (1..4), and sets the kernel mode. |
| `fb_cmd1 <fmt> <rb> <w> <h>` | fb of `w x h`, and sets the kernel mode. |
| `fb_cmd2 <fmt> <rb> <div>` | like `fb_cmd0`, but scaler only. |
| `video_mode <modeline>` | custom modeline only. |
| `screenshot [scaled] [name]` | screenshot request. |
| `volume mute\|unmute\|0..7` | `7` is the loudest (attenuation `~(0x40+n) & 7`)[^main-audio]. |

`CommandWriter::send` opens the FIFO `O_WRONLY | O_NONBLOCK`, which fails
with `ENXIO` (`NoReader`) while Main is not running. It never blocks. It
makes one `write()` (atomic, under `PIPE_BUF`) and uses `FIONREAD` to wait
until Main has drained the pipe, before and after writing. Two commands in
the pipe would otherwise be read as one line.

# Launching a game

## MGL (`mgl.rs`)

```xml
<mistergamedescription>
	<rbf>_Console/NES</rbf>
	<setname same_dir="1">FDS</setname>
	<file delay="2" type="f" index="1" path="/media/fat/games/NES/Game.fds"/>
	<reset delay="1" hold="1"/>
	<option name="Region" value="NTSC" default="1"/>
</mistergamedescription>
```

* `<rbf>` is relative to the root dir, without date or extension.
  `get_rbf` keeps the greatest name (by `strcmp`) that starts with it,
  ignoring case, followed by `.` or `_`[^main-mra-loader].
* `<setname>` renames the core (config, games folder). `same_dir="1"`
  keeps the original games folder[^main-mra-loader].
* A `<file>` counts only when it has all four of `delay`, `type` (`f`/`s`),
  `index` and `path`. At most 6 items and 16 options[^main-mra-loader].
* Path resolution: an item path starting with `/` is used as is. Any other
  path is joined to `HomeDir()`, the core's games folder found by
  `findPrefixDir`[^main-menu]. MiSTerStation writes absolute paths, which
  work for `/media/fat`, `/media/usbN`, cifs and network shares.
  `PathStyle::HomeRelative` (`../../../../..` plus the absolute path, as
  Zaparoo writes it[^zaparoo-mgl]) exists for old Main builds. It needs the
  games folder to exist, because the kernel resolves the `..` through it.
* sxmlc decodes `&amp; &lt; &gt; &quot; &apos;` in attribute values only,
  not in element text[^main-sxmlc]. So `path` is escaped and `<rbf>` is
  written raw.
* Arcade `.mra` files (and any `.mgl` or `.rbf`) go straight to
  `load_core`. Main finds the core in `<arcade root>/cores` as
  `Arcade-<rbf>` or `<rbf>`[^main-mra-loader].

## Lifecycle (`launcher.rs`)

| Step | ES `launchGame`[^es-filedata] | MiSTerStation |
|---|---|---|
| 1 | deinit audio, volume, input; `window->deinit()` | same, then drop the display platform and call `FbOwner::release_for_core()` (console back to text) |
| 2 | expand `%ROM%` etc. in `<command>` | `MisterSpec::plan(rom)` picks a slot and builds the MGL. `Launcher::prepare` checks the core is installed and writes `/tmp/misterstation/<rom>.mgl` |
| 3 | `game-start` event | same |
| 4 | `runSystemCommand` | `Launcher::launch`: set up the inotify watch on `/tmp`, send `load_core <mgl>`, wait (20 s) for the next `CORENAME` write. Returns `Started { core }` |
| 5 | (emulator runs) | `Launcher::wait_until_menu_and_clean`: `poll(2)` on inotify until `CORENAME` is `MENU`, then the MGL of step 2 is removed. No CPU use; the caller has freed textures in `deinit` |
| 6 | `game-end` event | same |
| 7 | `window->init()`, input and volume init | `FbOwner::acquire()` (F9, MiSTerStation's menu core loaded first when its file is there, `fb_cmd1`, `KD_GRAPHICS`), recreate the platform, init |
| 8 | `playcount`, `lastplayed`, save point | same, when the core started |

What happens on the MiSTer side:

* `load_core` leads to `fpga_load_rbf`, which loads the bitstream and calls
  `app_restart`. `app_restart` forks twice, calls `setsid`, and `execl`s a
  new Main with `argv = [rbf, mgl]`[^main-fpga-io].
* MiSTerStation is not a child of Main, so it survives. The new Main starts
  with the fb disabled. In `user_io_init` it parses the MGL and only
  then writes `/tmp/CORENAME` through `SetUARTMode`[^main-user-io].
* While the core runs, switching INI files (`user_io_set_ini`: the OSD,
  or the keyboard shortcuts) restarts Main with the same MGL path
  (`core_path`), which parses the file again[^main-user-io]. The menu
  core is loaded without it (`fpga_load_rbf("menu.rbf")`). So the MGL
  must stay in `/tmp` until the menu core is back, and MiSTerStation
  removes it then (not after a wait ended by a signal or an error: the
  next launch removes older MGLs). A `.mra`, the user's own `.mgl` and
  the startup game's lasting MGL are never removed.
* If the core is missing, Main shows "No rbf found!" and does not restart.
  `launch` then times out, and the caller reacquires the screen. Checking
  `rbf` beforehand (`check_installed`) catches this earlier.
* The user returns to the menu with a cold reset (Ctrl+Alt+Del or the USER
  button) or a menu-core load. Either way Main runs `fpga_load_rbf("menu.rbf")`,
  restarts, and writes `CORENAME=MENU`[^main-user-io][^main-menu].

## Physical discs

A game disc in a USB optical drive is played by its system's core, or
copied to the library, with stock Main_MiSTer (details in the
[physical discs notes](porting/mister-physical-discs.md)[^discs-notes]).
SYSTEM SETTINGS > STORAGE > PHYSICAL DISCS:

| Choice | A game disc inserted |
|---|---|
| OFF (default) | nothing: the drive is not looked at |
| ASK | a box with the disc's name: LAUNCH, COPY TO LIBRARY, CANCEL |
| AUTO-LAUNCH | launched at once (also a disc already there when MiSTerStation starts) |

* Discs recognized: PlayStation, Saturn, Mega CD, PC Engine CD, PC-FX,
  Neo Geo CD, 3DO, CD-i, played by the systems `psx`, `saturn`,
  `segacd`, `pcenginecd`, `pcfx`, `neogeocd`, `3do`, `cdimono1` of
  `es_systems.cfg` (with the system's core and core build choices). Audio
  CDs and other discs are ignored. Everything works offline: the console,
  serial and title come from the disc itself; the name shown is the
  game of the system's list with the same RetroAchievements hash, else
  "PlayStation disc SLUS-00594".
* A disc is offered once while it stays in the drive. Take it out and
  put it back to be asked again.
* LAUNCH: MiSTerStation reads the disc and shows it to Main as
  `/tmp/misterstation/disc/<serial>/<serial>.cue` with one `.bin` per
  track (a read-only FUSE file system, gone when the core quits). The
  saves follow the disc: `saves/PSX/<serial>.sav` and the like.
  Ejecting the disc while the game runs is like opening the console's
  lid (the reads fail); a different disc is not played as the first.
* COPY TO LIBRARY: the disc is written to the system's games folder as
  `<name>/<name>.cue` and its tracks (about 700 MB for a full disc; the
  time is the drive's). It never replaces anything, checks the free
  space first, can be cancelled with B, and stops at the first sector
  that cannot be read.
* Not supported: subchannel data (Mega CD `.sub` files, LibCrypt
  PlayStation discs without their `.sbi` in `PSX/sbi.zip`), multi-session
  discs, and switching discs of a multi-disc game from Main's OSD.
* Cost: nothing while OFF. While a disc game runs: two threads and
  4.6 MiB of cache, the drive capped at 4x.

# es_systems.cfg

The `<mister>` child of `<system>` is documented in `src/app/mister/spec.rs`.
ES ignores unknown elements, and `SystemData::loadSystem` still needs
`name`, `path`, `extension` and `command`[^es-systemdata][^es-systems-md].
So every system keeps a placeholder `<command>mister</command>`.

```xml
<system>
	<name>gbc</name>
	<fullname>Game Boy Color</fullname>
	<path>/media/fat/games/GAMEBOY</path>
	<extension>.gbc .GBC</extension>
	<command>mister</command>
	<platform>gbc</platform>
	<theme>gbc</theme>
	<mister rbf="_Console/Gameboy" setname="GBC" folder="GAMEBOY,GBC">
		<slot ext=".gbc" type="f" index="1" delay="2"/>
	</mister>
</system>
```

| Attribute | Meaning |
|---|---|
| `mister@rbf` | `<rbf>` reference (required in MGL mode) |
| `mister@mode` | `mgl` (default) or `direct` (`load_core` the file: arcade, cores, MGLs) |
| `mister@browse` | `main`: listed as Main's Cores menu lists it (only `_` folders, no menu core, Main's names and `names.txt`); its gamelist stays in `~/.emulationstation/gamelists`; its `folder=` names other top `_` folders of Main's root it lists too |
| `mister@setname`, `@same_dir` | `<setname>` |
| `mister@folder` | games folder names (comma separated): the system also shows these folders on the merged USB drives and network shares (game drives) |
| `mister@type/index/delay/reset_delay/reset_hold` | default slot (one-slot shorthand) |
| `slot@ext` | extensions (case-insensitive, `?` wildcard); the longest match wins |
| `slot@type/index/delay` | `<file>` attributes |
| `slot@reset_delay/reset_hold` | adds `<reset>` (Jaguar) |
| `slot@rbf/setname/same_dir` | per-slot overrides; a slot with its own `rbf` keeps that core whatever core build is chosen (the MSX1 tapes and hard disks: the unified MSX core) |
| `slot@minbuild` | `YYYYMMDD`: an older installed build of the core cannot load these files; the launch fails before Main is asked (CORE IS MISSING) |
| `<core rbf label setname same_dir minbuild>` | another core running the system's games (unified MSX, Neo Geo Turbo, N64 Turbo, PSX 2X CPU), offered in CORE VERSION; its own `<slot>`s replace the system's; an older build than `minbuild` is not offered |
| `slot@romsets` | `1`: the slot also loads the core's ROM sets, the zips and folders its `romsets.xml` names, listed as games (Neo Geo) |
| `<option name value page default>` | MGL options, written at every launch (`default="1"`: only while the core has no saved settings); Main 20261203 or later applies them, an older Main ignores them and the launch asks first |

The shipped `resources/mister/es_systems.cfg` has 99 systems: consoles,
handhelds, computers, and arcade via `.mra` in `/media/fat/_Arcade`. It
uses RetroPie names, platforms and themes (`nes`, `megadrive`,
`pcengine`, `c64`, `arcade`, ...), so themes such as carbon apply. Slots
come from the Zaparoo catalog[^zaparoo-catalog][^mrext-systems]. Atari ST
uses Main's own `tos_mgl_load` slots (`s0` floppy A, `s2` ACSI)[^main-st].

Main's Cores menu is more systems, so that its menu is never needed
(see [cores, MGL files and favorites](porting/mister-mgl.md)):
**MiSTer Cores** (`mistercores`, Main's root: the installed cores of
`_Console`, `_Computer`, `_Other`, `_Utility`, `_Unstable`..., the
`_Console` MGL profiles and the user's own `_` folders of MGLs, the
folders of the other systems left to them), **MiSTer Favorites**
(`misterfavorites`, Main's `_@Favorites`, each entry shown with the
name and artwork of the game it names), and the ao486 MGL collections
as game systems with Batocera's theme folders: **MS-DOS** (`dos`,
`_DOS Games`, scraped as PC (DOS) games) and **Windows** (`windows`,
`_Win 3.1 Games`, `_Win 95 Games` and `_W95 Games` in one list, scraped
as Windows 3.x and Windows games: platforms `windows` and `windows3x`).
They
load the chosen `.rbf`, `.mra` or `.mgl` itself, as Main's menu does;
the cores and favorites use `ignore` as their platform (no scraping).

## Core builds and RetroAchievements

The other builds of a system's core that Update_All's databases install
(RetroAchievements in `_RA_Cores/Cores`, unstable nightlies in
`_Unstable`, Dual SDRAM in `_Console (Dual SDRAM)` or `*_DualSDRAM_*`,
Y/C in `_YCConsole`, LLAPI in `_LLAPI`) and the `<core>`s of a system
are found when a menu needs them (MAIN MENU > EMULATOR SETTINGS, a
game's ADVANCED GAME OPTIONS: CORE VERSION) or a game is launched. CORE
PREFERENCE (EMULATOR SETTINGS) chooses what AUTO launches: STANDARD
FIRST or RETROACHIEVEMENTS FIRST, the other build when the preferred one
is missing, never an unstable build. A build chosen and then removed
fails the launch (CORE IS MISSING) instead of starting another one.

RetroAchievements on MiSTer needs odelot's RetroAchievements Main_MiSTer
as `MiSTer_RA` and `[RA_*] main=MiSTer_RA` in `MiSTer.ini`: either
OPTIONAL DATABASES > RETROACHIEVEMENTS CORES (Update_All's database,
then START UPDATE), or RETROACHIEVEMENT SETTINGS > MAIN_MISTER WITH
RETROACHIEVEMENTS (release v1.18.0 and its cores, from the network or
from `misterstation-offline-update/retroachievements/` on the SD card or
a USB drive: `Main_Mister-v1.18.0.zip` and the cores' `.rbf` files, or
`prepare_offline_update.py --retroachievements`; ROLL BACK puts the
previous Main back). Then enter the account in RETROACHIEVEMENT
SETTINGS (written to `/media/fat/retroachievements.cfg`) and choose the
RETROACHIEVEMENTS build or preference. Details:
[core builds notes](porting/mister-core-variants.md).
Every system also lists the `.mgl` files of its games folder (one system
per shared folder, as for zips), loaded as they are.

Favorites are shared with Main: favoriting a game in MiSTer mode (the
favorite button, the game menu, the metadata editor, the web API) writes
its entry in Main's `_@Favorites` (the game's MGL, or a link to an
`.mra`, `.mgl` or `.rbf` with the arcade cores' `cores` link), so that
Main's menu lists it; when `_@Favorites` has `_` folders, a menu asks
which one gets it (`_@Favorites` itself by default, as Degauss asks); un-favoriting it removes the entries naming it,
and the games Main's favorites name are favorites here. A game Main
cannot start from where it is (a 7z, a zipped disc image) stays a
favorite of MiSTerStation only.

Themes: RetroPie themes and Batocera themes both work. With the
`ThemeDialect` setting at `auto` (the default), a theme showing any
Batocera-only construct, including the ones ES silently ignores (a `menu`
view, `<customView>`, an included file of format version 7, `$system`
theme music...), is parsed as a Batocera theme on MiSTer, and a plain ES
theme such as carbon keeps ES's parse; forcing `ThemeDialect` to
`batocera` is not needed (see the
[dialect selection](porting/batocera-theme.md)).

Theme speed on the DE10-Nano (theme sweep's MiSTer pass of 2026-11-15,
[reference comparison](es-reference.md), "MiSTer pass"; at 1280x720 with
the software renderer; 960x540, the default on the official menu core,
draws 44 % fewer pixels):

* **Smooth** (carousel 20 to 53 frames per second, game lists drawn in
  under 25 ms per frame): simple, clean-look, nbba, pixel-metadata,
  retrorama, carbon-2021, minimal, art-book, eudora, switch, canvas, and
  for their game lists cyber, epicnoir and ckau-book (vertical carousels
  and a text list, not measured).
* **Slow carousel** (9 to 19 frames per second): ComicBook, carbon
  (Batocera's), Alekfull-NX, iconic, tft, art-book-next; Alekfull-ARTFLIX
  has a fast carousel but an animated system background at 13 frames per
  second and a grid drawn in 64 ms per frame.
* **Too heavy for the DE10-Nano**: Hypermax-Plus-PixN (system view at 5
  frames per second, 190 ms per frame, its game lists animate
  continuously at 40 to 50 ms per frame) and knulli (a 0.4 s frame at
  every screen change, 70 ms per frame while a game list scrolls). Both
  have faster loops since (rotated images and full-screen gradients,
  the same pixels), measured on the board at 1280x720 on 2026-11-15
  with the themes' videos playing: Hypermax's system view 199 ms per
  frame instead of 355 (about 5 frames per second: its 1920x1080
  background video is decoded meanwhile), knulli's screen changes 85 to
  105 ms instead of 420 to 430, its carousel 30 ms per frame instead of
  286 and its list scrolling 10 ms instead of 68.
  Hypermax's own "Animation off" subset stops its system view's
  continuous animations.
* At 1920x1080 every theme measured is below 12 frames per second on the
  carousel (carbon-2021 11, art-book-next 10, carbon 7, Hypermax 2.4) and
  knulli's screen changes take about a second.

On the menu core, while MiSTerStation is shown, Main reacts only to F12
(and the menu key): it hides the framebuffer and opens the OSD. F1, F7
and F9 to F11 reach Main's menu only while the OSD is visible
(`user_io_kbd`)[^main-user-io][^main-menu], so a keyboard mapping may use
them; F12 should stay free.

Game drives (Batocera's merged drives): a system's games are those of its
`<path>` and of its `folder=` names on the merged USB drives and the
network shares, in Main's `findPrefixDir` order: `/media/usbN/<f>`,
`/media/usbN/games/<f>`, `/media/network[/games]/<f>`,
`/media/fat/cifs[/games]/<f>`, then `<path>` (the SD card)[^main-file-io].
The first copy of a game wins (the one the core's file browser opens),
each storage keeps its own `gamelist.xml`, and a USB drive is merged when
the user says YES to Batocera's GAME DRIVE DETECTED box (a blank drive
gets NEW DRIVE DETECTED and can be formatted as exFAT). See the
[game drives notes](porting/mister-game-drives.md).

Archived games: the console, handheld and CD systems list `.zip`, `.7z`
and `.gz` (one file: `Game.nes.gz`). Main loads a cartridge from a zip
itself (the MGL names `<game>.zip/<rom>`), and CHD images as they are.
Anything else Main cannot read (a 7z, a gzip) or cannot read at a usable
speed (a zipped disc image) is extracted: a game of at most 64 MiB to
`/tmp` at each launch (a progress popup; the archive is never changed,
and the copy is removed once the game is over), a larger one in place on
its first launch (a progress popup, cancellable), into a folder of the
archive's name that replaces the archive, its metadata, collections,
options and PSX/CD-i memory card following it. RAR is not supported.
The Neo Geo and arcade systems never list archives as such: the Neo
Geo lists its ROM sets, zipped (MAME) or as folders (Darksoft), that the
core's `romsets.xml` names, titled by it, as Main's file browser does
(see [Neo Geo ROM sets](porting/mister.md#neo-geo-rom-sets)).
Two systems share that folder, its games and its gamelist: "SNK Neo
Geo" (`neogeo`) starts every game as a console (AES BIOS), "SNK Neo Geo
MVS" (`neogeomvs`) as an arcade board (MVS BIOS), through the core's
`System Type` option in the MGL; the core's saved settings are not
changed, and `uni-bios.rom` in the folder, with UniBIOS chosen in the
core's menu, replaces both BIOSes (see
[AES and MVS](porting/mister.md#neo-geo-console-aes-and-arcade-mvs)).
The core's `romsets.xml` (Darksoft's catalogue, replaced by every core
update) has no file lists: Main loads a set it names from a Darksoft
folder, but a MAME or FBNeo zip it names (the sets Batocera and RetroPie
use) loads the BIOS alone and the game never starts, in Main's own menu as
from MiSTerStation, whose launch goes through the same loader. Use
Darksoft sets or `.neo` files built from the zips; or keep the zips in a
folder of their own (for example `games/NeoGeo/MAME`) with a
`romsets.xml` that lists each set's files in MAME's layout, which Main
reads first for that folder. Encrypted sets (CMC sprites, encrypted
program ROMs: Garou, The King of Fighters '98 and later, Metal Slug 3...)
need their decrypted Darksoft or `.neo` form. MiSTerStation lists these
zips as Main does and ships no such catalogue (owner's decision,
2026-12-15); found on the board with six FBNeo zips (only the BIOS
loaded with the core's catalogue; Metal Slug, Blue's Journey and NAM-1975
started in both modes with file lists written for the test).
Where other systems share a folder, one of them lists its zips (Game Boy for
Game Boy Color and Mega Duck, NES for FDS...; on a merged drive, the
system whose folder it is); Jaguar CD discs are not unpacked. See the
[archived games notes](porting/mister-unpack.md).

# Scraping from local databases

Besides ScreenScraper and the other online scrapers, two sources need no
account (see [Degauss's artwork sources](porting/degauss-artwork-scrapers.md)):

* **MiSTer Artwork** (SCRAPER > SCRAPE FROM): the MiSTer Game Artwork
  Databases, read from `docs/` on the SD card or a USB drive (or the
  folder SCRAPER > MISTER ARTWORK > DATABASE FOLDER names), with no
  network. Install or update them from UPDATES > OPTIONAL DATABASES >
  GAME ARTWORK DATABASES (one row per system: boxes in 2D, 3D or with a
  screenshot, screenshots, title screens), then START UPDATE; or copy a
  `docs` folder from a computer to the card or a drive.
* **Libretro**: libretro's databases and thumbnails. A system's database
  is downloaded the first time a scrape needs it, SCRAPER > LIBRETRO >
  UPDATE THE DATABASES downloads the saved ones again; LOCAL MIRROR (a
  folder with `rdb/` and the thumbnails' folders) needs no network.

When SCRAPE NOW ends, each gamelist it changed is written once, checked
first, the previous one kept next to it as
`gamelist.xml.<number>-<date>.bak` (the three latest).

# System integration (`mister-system`)

The Batocera-style system menus (network, Wi-Fi, Bluetooth, services,
storage, updates, `MiSTer.ini`, information) manage MiSTer Linux from
MiSTerStation itself, without scripts. The design is in the
[system integration study](research/mister-system.md); the code is in
`src/app/mister/system/`, with
[porting notes](porting/mister-system.md).

* Build: the cargo feature `mister-system`, enabled for the DE10-Nano
  (`cargo zigbuild --release --target armv7-unknown-linux-musleabihf
  --no-default-features --features mister-system`). Desktop builds do not
  contain it.
* Run time: always shown in MiSTer mode, with no setting to turn them off
  (Batocera's behavior: the user never needs Main's menu or scripts for
  the system side). Outside MiSTer mode, and in builds without the
  feature, the main menu has no SYSTEM SETTINGS. The `MiSTerSystemMenus`
  setting of earlier versions is ignored when `es_settings.cfg` still
  holds it, and left out of the next save.
* Cost: nothing runs until a system menu opens. An open menu has at most
  one worker thread that sleeps until the kernel or a daemon reports an
  event (NETWORK SETTINGS: the Wi-Fi worker, which also keeps the network
  status from its netlink socket), plus the busy popup's thread while an
  operation (a load, a write) runs; no timer, no polling, no SD writes
  until the user applies a change. A closed Wi-Fi menu's worker lives on
  until it has saved and detached from `wpa_supplicant` (bounded
  requests).
* Done (wave 1, read-only): system information, the `MiSTer.ini` parser
  (Main's exact rules and option table, alternative INIs), network status
  with netlink change events, the worker, the read-write remount of the
  root and the atomic writer.

# Offline updates

A MiSTer without the network updates from a folder on its SD card or on
a USB drive: SYSTEM SETTINGS > UPDATES (or UPDATES & DOWNLOADS) > START
LOCAL MEDIA UPDATE. It installs the same files START UPDATE downloads
(the cores, Main_MiSTer, the other files of the databases of
`downloader.ini`), and offers the Linux image afterwards, the same way;
it can also install a MiSTerStation release. Nothing is read from the
network and the clock does not matter. The details are in the
[updater notes](porting/mister-system-update.md#start-local-media-update).

## The folder

```text
misterstation-offline-update/              at the root of the SD card or a USB drive
  mirror/<host>/<path>                     the files, by their download address
  misterstation-<version>-mister.tar.gz    optional: a MiSTerStation release
  misterstation-<version>-mister.tar.gz.sha256
  update_all.pyz                           optional: the list of optional databases
  <name>.json, <name>.json.zip             optional: databases of your own
```

Each file of `mirror/` is at the path of the address it is downloaded
from: `https://raw.githubusercontent.com/MiSTer-devel/Distribution_MiSTer/main/db.json.zip`
is `mirror/raw.githubusercontent.com/MiSTer-devel/Distribution_MiSTer/main/db.json.zip`.
Only the databases of `downloader.ini` found in the folder are updated;
the others stay as they are (the screen names them). A missing or
damaged file is reported and not installed, the other files are.

## Preparing it on a computer

On a computer with the network and Python 3.9 or later (Windows, macOS
or Linux: nothing else to install), with
`prepare_offline_update.py` (in the release's `tools/` folder, installed
as `/media/fat/misterstation/tools/prepare_offline_update.py`, so it is
on the SD card too):

1. Copy the MiSTer's `/media/fat/downloader.ini` to the computer (the
   SD card in a card reader, or over the network once). Without it, the
   tool prepares MiSTer Distribution alone.
2. Run, with the USB drive (or the SD card) mounted on the computer:

   ```sh
   python3 prepare_offline_update.py /path/to/USBDRIVE --ini downloader.ini
   ```

   Options: `--misterstation misterstation-<version>-mister.tar.gz` adds a
   MiSTerStation release (its `.sha256` is copied too, or computed);
   `--sinden-driver` adds the Sinden light gun driver;
   `--retroachievements` adds odelot's RetroAchievements Main_MiSTer and
   its cores (RETROACHIEVEMENT SETTINGS > MAIN_MISTER WITH
   RETROACHIEVEMENTS installs them); `--update-all` adds
   Update_All's `update_all.pyz`, from which OPTIONAL DATABASES > LOAD THE
   LIST FROM A FILE reads the latest list of optional databases;
   `--no-linux` leaves out the Linux image (about 130 MB); `--db ID=URL`
   adds a database. Each file is checked against its MD5 and size. Run it
   again later: only what changed is downloaded.
3. Plug the drive into the MiSTer (or put the card back), then START
   LOCAL MEDIA UPDATE, pick the drive (SD CARD, USB DRIVE USB0...) and
   answer YES to REALLY UPDATE FROM LOCAL MEDIA?.
4. When Main_MiSTer, its menu or MiSTerStation was updated, MiSTer
   offers to restart; a new Linux image is offered as with START UPDATE.

OPTIONAL DATABASES (UPDATES) also reads the folder, without the network:
LOAD THE LIST FROM A FILE takes its `update_all.pyz` (or the one
Update_All keeps on the SD card), ADD A DATABASE offers the database
files (`.json`, `.json.zip`) at its top, added to `downloader.ini` at
their path on the card or the drive. The details are in the
[updater notes](porting/mister-system-update.md#optional-databases).

The folder holds every file of each database (filters are applied on the
MiSTer), so plan for the size of the whole databases (MiSTer
Distribution's cores, arcade files and Linux image, plus each optional
database). On a Batocera installation,
START LOCAL MEDIA UPDATE is Batocera's: a `boot.tar.xz` at the root of a
drive (or in its `batocera/` folder).

# Testing on the device

Unit tests cover everything that does not need hardware: FIFO syntax and
behaviour, byte-exact MGL output, spec parsing and slot choice, rbf date
resolution, the CORENAME watcher, and the shipped config. Still to check
on a MiSTer:

* that F9 from the uinput keyboard shows the fb, including after the menu's
  `osd_timeout` swallowed the first key (`acquire` retries);
* the `EVIOCGRAB` probe and its race with Main's own `input_switch`;
* the `res_count` / offload ordering before `fb_cmd1`;
* `KD_GRAPHICS` on tty1 against MiSTer's getty;
* absolute MGL paths on the installed Main version;
* the Scripts-menu dismissal sequence on tty2;
* slot indexes for less common cores.

Without a keyboard or pad on the board, `scripts/mister-ssh-keyboard.py`
types into the MiSTer over SSH. It creates a uinput keyboard and sends
the keys typed in the terminal to whoever owns the screen (MiSTerStation,
or Main's menu and OSD), with Ctrl-T to hold the next key for
EmulationStation's "hold a button" prompts:

```sh
scp scripts/mister-ssh-keyboard.py root@mister:/media/fat/misterstation/
ssh -t root@mister python3 /media/fat/misterstation/mister-ssh-keyboard.py
```
* switching INI files in a core launched through an MGL (Main reloads
  the MGL), and `/tmp/misterstation` empty once the menu core is back.

[^fpga-notes]: MiSTer FPGA compositor porting notes
[^crt-notes]: MiSTer display rows and CRT output porting notes
[^discs-notes]: Physical discs on MiSTer porting notes
[^main-input]: Main_MiSTer input.cpp
[^main-video]: Main_MiSTer video.cpp
[^main-menu]: Main_MiSTer menu.cpp
[^main-user-io]: Main_MiSTer user_io.cpp
[^main-fpga-io]: Main_MiSTer fpga_io.cpp
[^main-mra-loader]: Main_MiSTer support/arcade/mra_loader.cpp
[^main-file-io]: Main_MiSTer file_io.cpp
[^main-cfg]: Main_MiSTer cfg.cpp
[^main-osd]: Main_MiSTer osd.cpp
[^main-sxmlc]: Main_MiSTer sxmlc.c
[^main-st]: Main_MiSTer support/st/st_tos.cpp
[^main-audio]: Main_MiSTer audio.cpp
[^kernel-fb]: MiSTer_fb kernel driver
[^es-filedata]: EmulationStation FileData.cpp
[^es-systemdata]: EmulationStation SystemData.cpp
[^es-systems-md]: EmulationStation SYSTEMS.md
[^zaparoo-catalog]: Zaparoo MiSTer core catalog
[^zaparoo-mgl]: Zaparoo MGL generator
[^mrext-systems]: mrext systems.go
