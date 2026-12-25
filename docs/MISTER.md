---
type: Integration Guide
title: MiSTerStation on MiSTer FPGA
description: How MiSTerStation takes over the MiSTer Linux framebuffer, launches cores through MGL and /dev/MiSTer_cmd, and comes back when the user returns to the menu core.
tags: [mister, fpga, framebuffer, mgl, launcher, es_systems]
status: draft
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
  - { id: library-notes, resource: porting/degauss-library-features.md, title: "Degauss's library features porting notes" }
  - { id: navigation-notes, resource: porting/degauss-navigation-features.md, title: "Degauss's navigation features porting notes" }
  - { id: music-notes, resource: /porting/batocera-music-sources.md, title: "Batocera music sources" }
---

# MiSTerStation on MiSTer FPGA

MiSTerStation is a Linux process that runs next to `Main_MiSTer` on the
DE10-Nano. It shows the EmulationStation UI in the Linux framebuffer
(`/dev/fb0`). It never runs emulators: it asks Main to load an FPGA core
with the game. The code is in `src/app/mister/`. The porting notes are in
[MiSTer porting notes](porting/mister.md).

# Installation

To install a release, follow
[Installing MiSTerStation on a MiSTer](install-mister.md). What an
installation consists of:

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
runs when the screen is taken:

* with MiSTerStation's menu core, `Auto { 1920, 1080 }`: the output's own
  size up to 1080p, and 1920x1080 on 2160p. The core makes that size
  smooth ([below](#misterstations-menu-core-fpga-compositor));
* on the official menu core, where the software renderer draws every
  pixel, `Auto { 960, 540 }`: 1080p gives 960x540, 720p gives 640x360,
  and 1024x768 gives 512x384 (carousel at 56 frames per second at
  960x540, below 12 at 1920x1080).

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
core (details in the [display and CRT notes](porting/mister-crt.md)[^crt-notes]):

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
  480i, a tear-free CRT picture and HDMI at its own aspect are not
  available.
* Setting the options by hand in `MiSTer.ini` works the same:
  MiSTerStation recognizes Main's CRT console at each start and return
  from a game.

## MiSTerStation's menu core (FPGA compositor)

MiSTerStation's own menu core is a fork of the menu core. It composes
the UI, the videos and large pictures as layers at the HDMI output, and
draws the frames of an animation in place of the CPU: that is what makes
1920x1080 smooth on the DE10-Nano.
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

* a still screen looks the same as without it, pixel for pixel;
* while the whole screen moves (a carousel slide, a transition), frames
  are drawn at half the size, by the core when it can, and shown 2x: the
  picture is softer until the motion ends;
* videos played with the FFmpeg build go to the core's video layer: the
  CPU no longer converts, scales or redraws them, and they are scaled
  bilinearly to the TV's resolution (smoother than before);
* what a theme draws over a video (bezels, texts, subtitles, menus) stays
  over it;
* a theme's large backgrounds are shown by the core while they move,
  cross-fade or slide;
* a video with a tint effect, a rotated video, a screen with a
  `screenshader`, or a second video at the same time, is drawn by the
  CPU, as without the core.

Launching a game or quitting MiSTerStation turns the core's layers off,
so the core shows Main's framebuffer as the official menu does. The core
stays loaded after `misterstation.sh --stop` and works as the menu. A
game returns to the official menu, from which MiSTerStation loads its
core again. How it works, the visible differences and the costs are in
the [compositor notes](porting/mister-fpga.md)[^fpga-notes].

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

## Sinden light guns

MiSTerStation runs the `sinden-driver` program while a Sinden is plugged
(`/media/fat/misterstation/sinden-driver`, installed and updated by START
UPDATE from sinden-ui's releases, or fetched once when a Sinden is
plugged and it is missing; see the [Sinden notes](porting/sinden.md)).
It needs nothing from the kernel but usbfs: since driver 0.4.0 the gun's
camera is captured in userspace over `/dev/bus/usb/BBB/DDD`, so the
official MiSTer kernel, which has no media support, serves it as it is,
with no kernel module (two guns need driver 0.4.1 or later). On a kernel
that has `uvcvideo` (a custom one), the driver detaches it from the gun's
camera while it runs. The camera's kernel modules earlier versions
fetched for the stock kernel (`linux_modules/`, the
`misterstation_kernel_modules` database) are no longer used.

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
	<file delay="2" type="f" index="0" path="/media/fat/games/NES/Game.fds"/>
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

## Multi-game zips and arcade ROMs

Two switches of UI SETTINGS > GAMELIST OPTIONS, shown on a MiSTer and
off by default, change what the game lists show; the lists reload when
the menu closes (details in the
[library features notes](porting/degauss-library-features.md)[^library-notes]):

* **SHOW MULTI-GAME ZIPS AS FOLDERS**: a zip holding several games of
  the system (`Pack.zip` with `Alex Kidd.sms` and `Hand/Sonic.gg`) opens
  as a folder of those games, its own folders included; each game is
  launched through the zip (`Pack.zip/Hand/Sonic.gg`), as Main's own file
  browser does, nothing extracted. A zip holding one game is listed as
  that game, by its name inside the zip (`Game.zip` holding `Game (USA).sms`
  shows `Game (USA)`), launched the same way. It applies to the cartridge
  systems listing zips and to the
  Neo Geo for the zips its `romsets.xml` does not name (a named zip stays
  a ROM set); not to the CD systems, whose zipped discs are unpacked.
  Members Main cannot open (encrypted, an unusual compression, a zip in
  the zip, names that are not UTF-8 or differ only by case...) are left
  out and named in the log. The games keep their gamelist entries by
  their full path (`./Pack.zip/Hand/Sonic.gg`) and can be scraped; DELETE
  GAME is not offered for them. A one-game zip's game uses the zip's
  gamelist entry (name, pictures, favorite) until it is changed, played
  or scraped: it then gets an entry of its own
  (`./Game.zip/Game (USA).sms`), and the zip's entry is left as it was.
  Custom collections naming the zip show its game. The game's own
  options (ADVANCED GAME OPTIONS) set for the zip do not follow.
  Turning the switch off lists the zips again with their own entries.
* **HIDE ARCADE GAMES WITHOUT ROMS**: an `.mra` at the top of `_Arcade`
  is hidden when none of the ROM zips one of its parts needs is where
  Main looks for it (`games/mame`, `games/hbmame` and the other places
  Main searches, on the SD card, USB drives and shares). MRAs in
  sub-folders (`_Alternatives`...), MRAs carrying their ROMs and MRAs
  that cannot be read stay visible. Nothing is deleted and no zip is
  opened; turning it off shows every game again.

Both read files when the lists are built (each zip's directory, each
MRA). The library index keeps the result, so the next starts read
nothing more; adding or removing games or ROM zips is seen at the next
start, a zip or MRA replaced under the same name after UPDATE GAMELISTS
(or any other change of that folder).

## Personal folders, folder options and controllers

These options are off until you turn them on, and work on every
installation (details in the
[navigation features notes](porting/degauss-navigation-features.md)[^navigation-notes]):

* **Your own folders** (GAME COLLECTION SETTINGS > PERSONAL HOME): turn it
  on, then in any game list press SELECT and choose ADD TO A PERSONAL
  FOLDER to add the game, the folder or the system. The folders show in
  the system view. EDIT HOME orders, hides, renames and removes; SAVE
  applies it. Your games and gamelists are not touched, and turning the
  option off keeps your folders for later.
* **Folder pictures** (GAMELIST OPTIONS > FOLDER ARTWORK FROM A SINGLE
  GAME): a folder without a picture shows its game's, when its games have
  only one.
* **Names and folders of one list** (SELECT > VIEW OPTIONS): FOLDER
  POSITION puts the folders before or after the games, GAME NAME DISPLAY
  hides the `(USA)` and `[!]` tags or keeps only the region or the disc.
  The choice is for the folder open; GAMELIST OPTIONS has the one for all.
* **Test a controller** (CONTROLLER SETTINGS > TEST CONTROLLERS): shows
  what every controller sends. Hold B or START for two seconds to leave,
  or press Escape.
* **A worn button pressing twice**: OTHER SETTINGS > IGNORE DUPLICATE
  PRESSES.
* **The game launched at startup**: ASK BEFORE THE STARTUP GAME, under
  STOP LAUNCHING THIS GAME AT STARTUP, leaves three seconds to cancel.
* **Faster pictures** (UI SETTINGS > PREPARE NEARBY ARTWORK, on by
  default): reads the next games' pictures while the list is at rest. Turn
  it off to save about 10 MB of memory.

## Menu music from the network

The menu music can come from an internet radio, Audius, or your own Plex
or Jellyfin server (SOUND SETTINGS > MUSIC SOURCE; details in the
[music sources notes](porting/batocera-music-sources.md)[^music-notes]).
Nothing uses the network until you choose a source. The music stops when
a core starts and comes back with the menu.

* **Internet radio and Audius** need no account: choose the source, then
  a PLAYLIST.
* **Plex**: open the address shown on a phone or a computer and enter the
  code. After that the music plays without the internet.
* **Jellyfin**: the server is searched on your network, or type its
  address. Approve the code in Jellyfin (Quick Connect), or sign in with
  a password. If your server uses `https` with its own certificate, turn
  ACCEPT ANY CERTIFICATE on.
* **MUSIC PLAYER** (SOUND SETTINGS or QUICK ACCESS) shows what plays, with
  pause, next, previous, the source and the volume.

If the source does not answer, a message says so and the local music
plays. Choose the source again, or press PLAY in MUSIC PLAYER, to retry.
"THE DATE AND TIME MUST BE SET" means the MiSTer has no correct clock,
which `https` addresses need.

**Your own stations** work without the directory, and without the
internet for a station of your network. Create
`.emulationstation/music-sources/stations.m3u` and choose the playlist
MY STATIONS:

```text
#EXTM3U
#EXTINF:-1,My station
http://192.168.1.10:8000/stream.mp3
#EXTINF:-1,Another one
https://example.org/radio.ogg
```

MP3, AAC, Ogg Vorbis, Opus and FLAC streams play; HLS (`.m3u8`) does not.

Accounts are kept in `music-sources/` too. The SD card has no file
permissions, so remove them (UNLINK ACCOUNT) before giving the card away.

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
| `mister@alias` | other names of the `<path>` folder (comma separated), listed beside it when they exist, on the SD card too (`games/LISA`) |
| `mister@type/index/delay/reset_delay/reset_hold` | default slot (one-slot shorthand) |
| `slot@ext` | extensions (case-insensitive, `?` wildcard); the longest match wins |
| `slot@type/index/delay` | `<file>` attributes |
| `slot@reset_delay/reset_hold` | adds `<reset>` (Jaguar) |
| `slot@rbf/setname/same_dir` | per-slot overrides; a slot with its own `rbf` keeps that core whatever core build is chosen (the MSX1 tapes and hard disks: the unified MSX core) |
| `slot@minbuild` | `YYYYMMDD`: an older installed build of the core cannot load these files; the launch fails before Main is asked (CORE IS MISSING) |
| `<core rbf label setname same_dir minbuild>` | another core running the system's games (unified MSX, Neo Geo Turbo, N64 Turbo, PSX 2X CPU), offered in CORE VERSION; its own `<slot>`s replace the system's; an older build than `minbuild` is not offered |
| `slot@romsets` | `1`: the slot also loads the core's ROM sets, the zips and folders its `romsets.xml` names, listed as games (Neo Geo) |
| `<option name value page default>` | MGL options, written at every launch (`default="1"`: only while the core has no saved settings); Main 20261203 or later applies them, an older Main ignores them and the launch asks first |

The shipped `resources/mister/es_systems.cfg` has 195 systems: consoles,
handhelds, computers, engines, and arcade via `.mra` in `/media/fat/_Arcade`:
every core of the official distribution and of Update_All's databases
that has a game library, and the libraries Degauss knows (see
[MiSTer system libraries](research/mister-system-libraries.md) for the
diff, what is left out and why). A system appears only when its games
folder exists. It uses RetroPie names, platforms and themes (`nes`,
`megadrive`, `pcengine`, `c64`, `arcade`, ...), so themes such as carbon
apply, Batocera's names for the machines RetroPie lacks (`atom`, `bk`,
`camplynx`, `fm7`, `fmtowns`, `ngage`, `x1`...), and MiSTerStation's
names for the others (`jupace`, `pc6001`, `sgiindy`...). Slots were
checked against each core's `CONF_STR` and the Zaparoo
catalog[^zaparoo-catalog][^mrext-systems]. Atari ST
uses Main's own `tos_mgl_load` slots (`s0` floppy A, `s2` ACSI)[^main-st].

The systems, their games folders (under `/media/fat`, also searched
on merged USB drives and network shares) and their cores:

| System | Name | Folder | Core |
|---|---|---|---|
| Nintendo Entertainment System | `nes` | `games/NES` | `_Console/NES` |
| Famicom Disk System | `fds` | `games/NES` | `_Console/NES` |
| Super Nintendo Entertainment System | `snes` | `games/SNES` | `_Console/SNES` |
| Nintendo 64 | `n64` | `games/N64` | `_Console/N64` |
| Game Boy | `gb` | `games/GAMEBOY` | `_Console/Gameboy` |
| Game Boy Color | `gbc` | `games/GAMEBOY` | `_Console/Gameboy` |
| Super Game Boy | `sgb` | `games/SGB` | `_Console/SGB` |
| Game Boy Advance | `gba` | `games/GBA` | `_Console/GBA` |
| Nintendo DS | `nds` | `games/NDS` | `_Console/NDS` |
| Nintendo Virtual Boy | `virtualboy` | `games/VirtualBoy` | `_Console/VirtualBoy` |
| Nintendo Pokemon Mini | `pokemini` | `games/PokemonMini` | `_Console/PokemonMini` |
| Nintendo Game and Watch | `gameandwatch` | `games/GameNWatch` | `_Console/GnW` |
| Sega Mega Drive / Genesis | `megadrive` | `games/MegaDrive` | `_Console/MegaDrive` |
| Sega Master System | `mastersystem` | `games/SMS` | `_Console/SMS` |
| Sega Game Gear | `gamegear` | `games/SMS` | `_Console/SMS` |
| Sega SG-1000 | `sg-1000` | `games/SG1000` | `_Console/ColecoVision` |
| Sega CD / Mega-CD | `segacd` | `games/MegaCD` | `_Console/MegaCD` |
| Sega 32X | `sega32x` | `games/S32X` | `_Console/S32X` |
| Sega Saturn | `saturn` | `games/Saturn` | `_Console/Saturn` |
| Sony PlayStation | `psx` | `games/PSX` | `_Console/PSX` |
| PC Engine / TurboGrafx-16 | `pcengine` | `games/TGFX16` | `_Console/TurboGrafx16` |
| PC Engine SuperGrafx | `supergrafx` | `games/TGFX16` | `_Console/TurboGrafx16` |
| PC Engine CD / TurboGrafx-CD | `pcenginecd` | `games/TGFX16-CD` | `_Console/TurboGrafx16` |
| NEC PC-FX | `pcfx` | `games/PCFX` | `_Console/PCFX` |
| SNK Neo Geo | `neogeo` | `games/NEOGEO` | `_Console/NeoGeo` |
| SNK Neo Geo MVS | `neogeomvs` | `games/NEOGEO` | `_Console/NeoGeo` |
| SNK Neo Geo CD | `neogeocd` | `games/NeoGeo-CD` | `_Console/NeoGeo` |
| SNK Neo Geo Pocket | `ngp` | `games/NGPC` | `_Console/NGPC` |
| SNK Neo Geo Pocket Color | `ngpc` | `games/NGPC` | `_Console/NGPC` |
| Atari 2600 | `atari2600` | `games/ATARI7800` | `_Console/Atari7800` |
| Atari 5200 | `atari5200` | `games/ATARI5200` | `_Console/Atari5200` |
| Atari 7800 ProSystem | `atari7800` | `games/ATARI7800` | `_Console/Atari7800` |
| Atari Lynx | `atarilynx` | `games/AtariLynx` | `_Console/AtariLynx` |
| Atari Jaguar | `atarijaguar` | `games/Jaguar` | `_Console/Jaguar` |
| Atari Jaguar CD | `atarijaguarcd` | `games/Jaguar` | `_Console/Jaguar` |
| ColecoVision | `colecovision` | `games/Coleco` | `_Computer/ColecoAdam` |
| Mattel Intellivision | `intellivision` | `games/Intellivision` | `_Console/Intellivision` |
| GCE Vectrex | `vectrex` | `games/VECTREX` | `_Console/Vectrex` |
| Magnavox Odyssey 2 / Videopac | `videopac` | `games/ODYSSEY2` | `_Console/Odyssey2` |
| Fairchild Channel F | `channelf` | `games/ChannelF` | `_Console/ChannelF` |
| Bandai WonderSwan | `wonderswan` | `games/WonderSwan` | `_Console/WonderSwan` |
| Bandai WonderSwan Color | `wonderswancolor` | `games/WonderSwan` | `_Console/WonderSwan` |
| 3DO Interactive Multiplayer | `3do` | `games/3DO` | `_Console/3DO` |
| Philips CD-i | `cdimono1` | `games/CD-i` | `_Console/CDi` |
| Emerson Arcadia 2001 | `arcadia` | `games/Arcadia` | `_Console/Arcadia` |
| Bally Astrocade | `astrocade` | `games/Astrocade` | `_Console/Astrocade` |
| VTech CreatiVision | `creativision` | `games/CreatiVision` | `_Console/CreatiVision` |
| Bit Corporation Gamate | `gamate` | `games/Gamate` | `_Console/Gamate` |
| Tiger Game.com | `gamecom` | `games/GameCom` | `_Console/GameCom` |
| Creatronic Mega Duck | `megaduck` | `games/GAMEBOY` | `_Console/Gameboy` |
| Epoch Super Cassette Vision | `scv` | `games/SCV` | `_Console/SCV` |
| Watara Supervision | `supervision` | `games/SuperVision` | `_Console/SuperVision` |
| Casio PV-1000 | `pv1000` | `games/Casio_PV-1000` | `_Console/Casio_PV-1000` |
| Entex Adventure Vision | `advision` | `games/AVision` | `_Console/AdventureVision` |
| Interton VC 4000 | `vc4000` | `games/VC4000` | `_Console/VC4000` |
| Benesse Pocket Challenge V2 | `pocketchallengev2` | `games/WonderSwan` | `_Console/WonderSwan` |
| Sega Game Gear (2 players) | `gamegear2players` | `games/GameGear2P` | `_Console/GameGear2P` |
| Nintendo Game Boy (2 players) | `gb2players` | `games/GAMEBOY2P` | `_Console/Gameboy2P` |
| Nintendo Game Boy Advance (2 players) | `gba2players` | `games/GBA2P` | `_Console/GBA2P` |
| Nintendo Game and Watch (GNW) | `gnw` | `games/Game And Watch` | `_Console/GameAndWatch` |
| TimeTop GameKing | `gameking` | `games/GameKing` | `_Console/GameKing` |
| Sony PocketStation | `pocketstation` | `games/PocketStation` | `_Console/PocketStation` |
| Nokia N-Gage | `ngage` | `games/NGage` | `_Console/NGage` |
| BBC Bridge Companion | `bbcbridge` | `games/BBCBridgeCompanion` | `_Console/BBCBridgeCompanion` |
| Casio Loopy | `loopy` | `games/Loopy` | `_Console/Loopy` |
| Nichibutsu My Vision | `myvision` | `games/MyVision` | `_Console/MyVision` |
| RCA Studio II | `studio2` | `games/Studio-II` | `_Console/Studio-II` |
| Funtech Super A'Can | `supracan` | `games/SuperAcan` | `_Console/SuperAcan` |
| Bandai Super Vision 8000 | `sv8000` | `games/SuperVision8000` | `_Console/Super_Vision_8000` |
| Bandai Pippin | `pippin` | `games/Pippin` | `_Console/BandaiPippin` |
| FM Towns Marty | `fmtowns` | `games/Marty` | `_Console/Marty` |
| Nintendo NES Music (NSF) | `nesmusic` | `games/NES` | `_Console/NES` |
| Nintendo SNES Music (SPC) | `snesmusic` | `games/SNES` | `_Console/SNES` |
| Commodore 64 | `c64` | `games/C64` | `_Computer/C64` |
| Commodore 128 | `c128` | `games/C128` | `_Computer/C128` |
| Commodore VIC-20 | `vic20` | `games/VIC20` | `_Computer/VIC20` |
| Commodore 16 / Plus/4 | `c16` | `games/C16` | `_Computer/C16` |
| Commodore PET | `pet` | `games/PET2001` | `_Computer/PET2001` |
| Commodore Amiga | `amiga` | `games/Amiga` | `_Computer/Minimig` |
| Commodore Amiga CD32 | `amigacd32` | `games/AmigaCD32` | `_Computer/Minimig` |
| Amstrad CPC | `amstradcpc` | `games/Amstrad` | `_Computer/Amstrad` |
| Apple II | `apple2` | `games/Apple-II` | `_Computer/Apple-II` |
| Apple IIGS | `apple2gs` | `games/Apple-IIgs` | `_Computer/Apple-IIgs` |
| Apple Macintosh Plus | `macintosh` | `games/MACPLUS` | `_Computer/MacPlus` |
| Atari 800 / XL / XE | `atari800` | `games/ATARI800` | `_Computer/Atari800` |
| Atari ST / STE | `atarist` | `games/AtariST` | `_Computer/AtariST` |
| BBC Micro | `bbcmicro` | `games/BBCMicro` | `_Computer/BBCMicro` |
| MSX | `msx` | `games/MSX1` | `_Computer/MSX1` |
| MSX2+ (MSX core, VHD) | `msx2` | `games/MSX` | `_Computer/MSX` |
| Sharp X68000 | `x68000` | `games/X68000` | `_Computer/X68000` |
| ZX Spectrum | `zxspectrum` | `games/Spectrum` | `_Computer/ZX-Spectrum` |
| ZX Spectrum Next | `zxnext` | `games/ZXNext` | `_Computer/ZXNext` |
| Sinclair ZX81 | `zx81` | `games/ZX81` | `_Computer/ZX81` |
| SAM Coupe | `samcoupe` | `games/SAMCOUPE` | `_Computer/SAMCoupe` |
| PC (ao486) | `pc` | `games/AO486` | `_Computer/ao486` |
| MS-DOS (ao486) | `dos` | `_DOS Games` | `(direct)` |
| Windows (ao486) | `windows` | `_Win 3.1 Games` | `(direct)` |
| IBM PC/XT | `pcxt` | `games/PCXT` | `_Computer/PCXT` |
| IBM PC/AT 286 | `pcat286` | `games/PCAT-286` | `_Computer/PCAT-286` |
| NEC PC-8801 | `pc88` | `games/PC8801` | `_Computer/PC88` |
| Tandy Color Computer 2 | `coco` | `games/CoCo2` | `_Computer/CoCo2` |
| Tandy Color Computer 3 | `coco3` | `games/COCO3` | `_Computer/CoCo3` |
| Tandy TRS-80 | `trs-80` | `games/TRS-80` | `_Computer/TRS-80` |
| Texas Instruments TI-99/4A | `ti99` | `games/TI-99_4A` | `_Computer/Ti994a` |
| Thomson MO/TO | `moto` | `games/TOMO` | `_Computer/Thomson-TOMO` |
| Oric | `oric` | `games/Oric` | `_Computer/Oric` |
| Mattel Aquarius | `aquarius` | `games/AQUARIUS` | `_Computer/Aquarius` |
| Coleco Adam | `adam` | `games/Adam` | `_Computer/ColecoAdam` |
| Spectravideo SV-328 | `sv328` | `games/SVI328` | `_Computer/Svi328` |
| Enterprise 64/128 | `enterprise` | `games/Enterprise` | `_Computer/Enterprise` |
| Acorn Electron | `electron` | `games/AcornElectron` | `_Computer/AcornElectron` |
| AT&T UNIX PC (3B1) | `3b1` | `games/3B1` | `_Computer/3B1` |
| Acorn Atom | `atom` | `games/AcornAtom` | `_Computer/AcornAtom` |
| Tandy MC-10 / Matra Alice | `mc10` | `games/AliceMC10` | `_Computer/AliceMC10` |
| MITS Altair 8800 | `altair8800` | `games/Altair8800` | `_Computer/Altair8800` |
| Amstrad PCW | `amstradpcw` | `games/Amstrad PCW` | `_Computer/Amstrad-PCW` |
| Apogee BK-01 | `apogee` | `games/APOGEE` | `_Computer/Apogee` |
| Apple I | `apple1` | `games/Apple-I` | `_Computer/Apple-I` |
| Apple III | `apple3` | `games/Apple-III` | `_Computer/Apple-III` |
| Apple Lisa | `lisa` | `games/Apple-Lisa`, `games/LISA` | `_Computer/Apple-Lisa` |
| Elektronika BK-0011M | `bk` | `games/BK0011M` | `_Computer/BK0011M` |
| Hitachi Basic Master Jr. | `bmjr` | `games/BasicMasterJr` | `_Computer/BasicMasterJr` |
| Hitachi Basic Master Level 3 / MB-S1 | `bml3` | `games/BasicMasterL3` | `_Computer/BasicMasterL3` |
| Commodore CBM-II | `cbm2` | `games/CBM-II` | `_Computer/CBM-II` |
| Casio PV-2000 | `pv2000` | `games/Casio_PV-2000` | `_Computer/Casio_PV-2000` |
| DEC AlphaStation 200 | `alphastation` | `games/DecAlphaStation200` | `_Computer/DECAlphaStation200` |
| EDSAC | `edsac` | `games/EDSAC` | `_Computer/EDSAC` |
| Exelvision EXL 100 | `exl100` | `games/EXL100` | `_Computer/EXL100` |
| Fujitsu FM-7 | `fm7` | `games/FM-7` | `_Computer/FM-7` |
| Galaksija | `galaksija` | `games/Galaksija` | `_Computer/Galaksija` |
| HP 9000 Model 385 | `hp9k385` | `games/HP9K385` | `_Computer/HP9K385` |
| HP 9000 Model 715/64 | `hp9k715` | `games/HP9K715` | `_Computer/HP9K715` |
| Homelab | `homelab` | `games/Homelab` | `_Computer/Homelab` |
| IBM RS/6000 7248 | `rs6000` | `games/IBMRS6K7248` | `_Computer/IBMRS6K7248_90MHz` |
| IQ 151 | `iq151` | `games/IQ151` | `_Computer/IQ151` |
| Interact Home Computer | `interact` | `games/Interact` | `_Computer/Interact` |
| Panasonic JR-100 | `jr100` | `games/JR100` | `_Computer/JR100` |
| Jupiter Ace | `jupace` | `games/Jupiter` | `_Computer/Jupiter` |
| VTech Laser 310 | `laser310` | `games/Laser` | `_Computer/Laser310` |
| VTech Laser 350/500/700 | `laser500` | `games/LASER500` | `_Computer/Laser500` |
| Camputers Lynx | `camplynx` | `games/Lynx48` | `_Computer/Lynx48` |
| Memotech MTX | `mtx` | `games/MTX512` | `_Computer/MTX512` |
| Apple Macintosh LC | `maclc` | `games/MacLC` | `_Computer/MacLC` |
| Apple Macintosh SE/30 | `macse30` | `games/MACSE30` | `_Computer/MacSE30` |
| Apple Macintosh IIci | `maciici` | `games/MACIICI` | `_Computer/MacIIci` |
| Apple Macintosh IIcx | `maciicx` | `games/MACIICX` | `_Computer/MacIIcx` |
| Apple Macintosh Quadra 800 | `macquadra` | `games/MacQuadra800` | `_Computer/MacQuadra800` |
| Apple Power Macintosh 7300 | `macppc` | `games/MacPPC7300` | `_Computer/MacPPC7300OC` |
| MultiComp | `multicomp` | `games/MultiComp` | `_Computer/MultiComp` |
| NeXT Computer | `next` | `games/NeXT` | `_Computer/NeXT` |
| NeXTstation Color | `nextcolor` | `games/NeXT-Color` | `_Computer/NeXT-Color` |
| Soyuz-Neon PK-11/16 | `neon` | `games/Neon` | `_Computer/Neon` |
| Orao | `orao` | `games/ORAO` | `_Computer/ORAO` |
| Osborne 1 | `osborne` | `games/Osborne` | `_Computer/Osborne` |
| Philips P2000T | `p2000t` | `games/P2000T` | `_Computer/P2000T` |
| NEC PC-6001 | `pc6001` | `games/PC6001` | `_Computer/PC6001` |
| NEC PC-8001 | `pc8001` | `games/PC8001` | `_Computer/PC8001` |
| IBM PCjr | `pcjr` | `games/PCjr` | `_Computer/PCjr` |
| DEC PDP-1 | `pdp1` | `games/PDP1` | `_Computer/PDP1` |
| Tesla PMD 85 | `pmd85` | `games/PMD85` | `_Computer/PMD85` |
| Toshiba Pasopia 7 | `pasopia7` | `games/Pasopia7` | `_Computer/Pasopia7` |
| Sinclair QL | `ql` | `games/QL` | `_Computer/QL` |
| Bandai RX-78 Gundam | `rx78` | `games/RX78` | `_Computer/RX78` |
| Sega SC-3000 / SF-7000 | `sc3000` | `games/SC3000` | `_Computer/SC3000` |
| SGI Indy | `sgiindy` | `games/SGIIndy` | `_Computer/SGIIndy` |
| Sharp MZ | `sharpmz` | `games/SharpMZ` | `_Computer/SharpMZ` |
| Sharp MZ-2500 | `mz2500` | `games/SharpMZ2500` | `_Computer/SharpMZ2500` |
| Sharp X1 | `x1` | `games/SharpX1` | `_Computer/SharpX1` |
| Sony SMC-777 | `smc777` | `games/SonySMC777` | `_Computer/SonySMC777` |
| Sord M5 | `sordm5` | `games/Sord M5` | `_Computer/SordM5` |
| Specialist / MX | `specialist` | `games/SPMX` | `_Computer/Specialist` |
| Sun-2 | `sun2` | `games/Sun-2` | `_Computer/Sun-2` |
| Sun-3 | `sun3` | `games/Sun-3` | `_Computer/Sun-3` |
| Sun SPARCstation 20 | `sparcstation` | `games/SunSparcStation` | `_Computer/SunSparcStation20_60mhz` |
| Microdigital TK2000 | `tk2000` | `games/TK2000` | `_Computer/TK2000` |
| TS-Config | `tsconf` | `games/TSConf` | `_Computer/TSConf` |
| Tandy 1000 | `tandy1000` | `games/Tandy1000` | `_Computer/Tandy1000` |
| Tatung Einstein | `einstein` | `games/TatungEinstein` | `_Computer/TatungEinstein` |
| Tomy Tutor | `tutor` | `games/TomyTutor` | `_Computer/TomyTutor` |
| Compukit UK101 | `uk101` | `games/UK101` | `_Computer/UK101` |
| Elektronika MS-0511 (UKNC) | `uknc` | `games/UKNC` | `_Computer/UKNC` |
| Philips VG5000 | `vg5000` | `games/VG5000` | `_Computer/VG5000` |
| Vector-06C | `vector06c` | `games/VECTOR06` | `_Computer/Vector-06C` |
| VideoBrain Family Computer | `videobrain` | `games/VideoBrain` | `_Computer/VideoBrain` |
| Symbolics XL1200 | `xl1200` | `games/XL1200` | `_Computer/XL1200` |
| EACA Colour Genie EG2000 | `cgenie` | `games/eg2000` | `_Computer/eg2000` |
| Arduboy | `arduboy` | `games/Arduboy` | `_Other/Arduboy` |
| CHIP-8 | `chip8` | `games/Chip8` | `_Other/Chip8` |
| Bandai Tamagotchi | `tamagotchi` | `games/Tamagotchi` | `_Other/Tamagotchi` |
| OpenBOR | `openbor` | `games/OpenBOR` | `_Other/OpenBOR_4086` |
| PICO-8 | `pico8` | `games/PICO-8` | `_Other/PICO-8` |
| Mega VGM Drive (VGM music) | `vgmplay` | `games/MegaVGMDrive` | `_Custom Cores/Cores/MegaVGMdrive_MiSTer` |
| Arcade | `arcade` | `_Arcade` | `(direct)` |
| MiSTer Favorites | `misterfavorites` | `_@Favorites` | `(direct)` |
| MiSTer Cores | `mistercores` | `/media/fat` | `(direct)` |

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

## Systems catalogue updates

The systems MiSTerStation knows (the catalogue above) can be updated
without a MiSTerStation release: SYSTEM SETTINGS > UPDATES (or UPDATES
& DOWNLOADS) > SYSTEMS CATALOGUE. Its row shows the catalogue in use:
REVISION 3 (INSTALLED), REVISION 1 (BUILT IN), YOUR ES_SYSTEMS.CFG (a
file without a revision) or ES_SYSTEMS_CUSTOM.CFG.

* **CHECK FOR A NEWER CATALOGUE** asks MiSTerStation's latest release
  (where the automatic check for updates asks, or
  `MISTERSTATION_RELEASES_URL`) for its `mister-catalogue-<revision>.cfg`.
  Nothing is downloaded when its revision is not newer than the one in
  use. It runs only when selected: never at start or while idle. Without
  a network it fails at once with a message; with an unset clock it
  waits 10 seconds at most.
* The automatic check for updates (CHECK FOR UPDATES AUTOMATICALLY)
  tells you about a newer catalogue too (UPDATE AVAILABLE: SYSTEMS
  CATALOGUE REVISION 4), from the release description it already reads:
  no other request, nothing downloaded. It is told while your
  MiSTerStation is the latest release (otherwise the newer release is
  told instead) and while the systems come from a catalogue (not from an
  `es_systems_custom.cfg` or your own `es_systems.cfg` without a
  revision). Install it from SYSTEMS CATALOGUE.
* **INSTALL FROM A FILE**: the same file and its `.sha256`, copied to a
  `misterstation-offline-update` folder at the root of the SD card or of
  a USB drive (see [Offline updates](#offline-updates)); no network.
* Before anything is written, the file's SHA-256 must be the one of its
  `.sha256` (as for a MiSTerStation release: releases are not signed),
  the whole file must parse, every system must pass the checks the
  shipped catalogue's tests run (unique names, ES's required elements,
  known platforms, a valid `<mister>` whose every extension reaches a
  slot, slot numbers Main can match, delays of 1 to 3 seconds, cores in
  the distributions' folders, the archives of a folder listed by one
  system), its `catalogue-format` must be one this MiSTerStation reads,
  its `min-misterstation` not newer than it, and its revision newer than
  the catalogue in use. The question before installing names the
  systems it adds and those it no longer lists.
* After installing, MiSTerStation offers to reload the systems now;
  otherwise the new catalogue is used from the next start.
* **RESTORE THE PREVIOUS CATALOGUE** puts back the catalogue the
  installed one replaced (and keeps the installed one as the previous
  one); **USE THE BUILT-IN CATALOGUE** sets the installed one aside
  (RESTORE THE PREVIOUS CATALOGUE brings it back).

The installed catalogue is
`/media/fat/misterstation/.emulationstation/mister-catalogue/es_systems.cfg`,
the previous one `es_systems.cfg.previous` beside it. When the systems
load, it is used instead of `.emulationstation/es_systems.cfg` (the
built-in catalogue, or your own file) only while it is newer than that
file and this MiSTerStation can read it: a newer `es_systems.cfg` takes
over by itself. Installing a MiSTerStation release (START LOCAL MEDIA
UPDATE or `install.sh`) replaces `es_systems.cfg` when it is still the
one a release installed (its SHA-256 is recorded in
`es_systems.cfg.installed.sha256` beside it), and keeps it when you edited
it (or it predates that record: the release's is then written as
`es_systems.cfg.new`); it also replaces an installed catalogue
with the release's when the release's revision is newer (the installed
one becomes the previous one); an installed catalogue as new or newer
than the release's stays. A damaged installed catalogue
never stops MiSTerStation: `es_systems.cfg` is loaded instead and the
reason is written to the log (and shown in SYSTEMS CATALOGUE).
Batocera's `es_systems_custom.cfg`, when you have one, replaces every
catalogue as before, and the `es_systems_*.cfg` overlays apply on top of
the catalogue in use: keep your own systems and changes in an overlay
(`es_systems_mine.cfg`) so that catalogue updates leave them alone.

The file is an ordinary `es_systems.cfg` whose `<systemList>` carries
three attributes ES ignores:

```xml
<systemList catalogue-format="1" catalogue-revision="3" min-misterstation="0.2.0">
```

`catalogue-format` changes only when an older MiSTerStation would
misread the file; `catalogue-revision` grows by one at every published
change; `min-misterstation` is the oldest MiSTerStation that runs it.
How a revision is published: [development notes](development.md#release-packaging).

Cost: one `stat` of the installed catalogue each time the systems load;
when there is one, the start of it and of `es_systems.cfg` (their
`<systemList>` tags), and the catalogue is parsed instead of
`es_systems.cfg`. Nothing else is read, polled or kept.

## RomM

The games of a [RomM](https://romm.app) server at home appear in the lists
with a cloud and are downloaded when launched: SYSTEM SETTINGS > ENABLE
ROMM INTEGRATION, then ROMM in the main menu for the address and the
pairing. It works on a local network without internet, over `http` or
`https`. Nothing is asked of the network until a server is paired. The
files go where the cores expect them, never over a file of yours. Saves
are not synchronized on a MiSTer. Once paired, the list of games is
refreshed at each start, in the background; ROMM > SYNCHRONIZE AT START
turns it off. See the [porting notes](porting/batocera-romm.md).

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
RETROACHIEVEMENTS (release v1.19.0 and its cores, from the network or
from `misterstation-offline-update/retroachievements/` on the SD card or
a USB drive: `Main_Mister-v1.19.0.zip` and the cores' `.rbf` files, or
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
  `docs` folder from a computer to the card or a drive. They are kept
  where Update_All keeps them (`downloader_chipster6502_artworkdb.ini`
  next to `downloader.ini`): a database enabled in Update_All shows
  INSTALLED here and can be removed, one added here shows enabled in
  Update_All. Removing one also turns off Update_All's *Select All* of
  that kind, which would add it back at Update_All's next run. The BIOS
  and arcade ROMs databases of OPTIONAL DATABASES are kept in Update_All's
  files too (`downloader_bios_db.ini`, `downloader_arcade_roms_db.ini`).
* **Libretro**: libretro's databases and thumbnails. A system's database
  is downloaded the first time a scrape needs it, SCRAPER > LIBRETRO >
  UPDATE THE DATABASES downloads the saved ones again; LOCAL MIRROR (a
  folder with `rdb/` and the thumbnails' folders) needs no network. A
  manual search (A on a game, SCRAPE) asks Libretro only when it is the
  selected source or ticked in SCRAPER > INCLUDED SCRAPERS; MiSTer
  Artwork is asked by default.

On MiSTer, ScreenScraper uses Batocera's list of its systems: the
Gamate, Mega Duck, Super Cassette Vision, Atom, FM-7, N-Gage, CD-i and
the other systems ES's list lacks (28 of the catalogue) are searched
among their own system's games.

When SCRAPE NOW ends, each gamelist it changed is written once, checked
first, the previous one kept next to it as
`gamelist.xml.<number>-<date>.bak` (the three latest).

# INI profiles

SYSTEM SETTINGS > VIDEO & AUDIO > PROFILE IN USE switches between
`MiSTer.ini` and its alternatives (`MiSTer_*.ini` next to it and, since
Main 20261203, the files of the `INI` folder), for instance one for the
television and one for a CRT. MiSTer's menu restarts with the profile and
the cores launched next use it. If the picture is lost, wait: without an
answer the previous profile comes back after 15 seconds. The files are not
changed, and as in Main's own menu the choice lasts until the power is
turned off. [Details](porting/degauss-system-features.md#ini-profiles).

# What changed in the cores

UPDATES > CORE UPDATES shows the cores START UPDATE installed and the
builds they replaced, without a network. REFRESH (network) reads the
databases of `downloader.ini` and installs nothing: NEW OR CHANGED
LISTINGS then compares with the last list you saw, UPDATES AVAILABLE lists
the cores with another build than yours, and ALL CORES all of them.
[Details](porting/degauss-system-features.md#core-updates).

# Checking an installation over SSH

These commands print and exit. They write nothing and can run while
MiSTerStation or a game runs:

```sh
cd /media/fat/misterstation
./misterstation --check-install     # what is missing or broken
./misterstation --list-systems      # the systems, their folders and cores
./misterstation --audit             # every system: games, images, problems
./misterstation --report --system nes
./misterstation --dry-run-launch --system nes --game "Zelda"
./misterstation --version
```

`--dry-run-launch` prints the MGL a game's launch would write, or why it
would not start. No password or key is printed.
[Details](porting/degauss-system-features.md#command-line-diagnostics).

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
  mister-catalogue-<revision>.cfg          optional: a systems catalogue (SYSTEMS CATALOGUE)
  mister-catalogue-<revision>.cfg.sha256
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
   `--catalogue mister-catalogue-<revision>.cfg` adds a systems
   catalogue (its `.sha256` is copied too, or computed; UPDATES >
   SYSTEMS CATALOGUE > INSTALL FROM A FILE installs it);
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
[^library-notes]: Degauss's library features porting notes
[^music-notes]: Batocera music sources
[^navigation-notes]: Degauss's navigation features porting notes
