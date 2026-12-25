---
type: Porting Notes
title: "Porting notes: MiSTer display rows and CRT output (phase 1)"
description: How MiSTerStation's SYSTEM SETTINGS > DISPLAY turns and moves its screen on MiSTer (SCREEN ROTATION, AUTO from Main's osd_rotate by default, previewed; SCREEN OFFSET X/Y) and shows it on an analog CRT through stock Main_MiSTer and the official menu core (CRT OUTPUT, phase 1), with the INI writes and their rollback, the detection, the 640x480 layout paired into 640x240, the costs, the limits and what was checked on the DE10-Nano.
tags: [porting, mister, display, rotation, crt, analog, 15khz, 240p, mister-ini, menu-core]
status: draft
sources:
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/video.cpp", title: "Main_MiSTer video.cpp at ac2e102 (video_fb_config: con_crt, fb_write_module_params, video_cmd)" }
  - { id: main-cfg, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/cfg.cpp", title: "Main_MiSTer cfg.cpp at ac2e102 (ini_get_section, fb_terminal 0-2)" }
  - { id: menu, resource: "https://github.com/MiSTer-devel/Menu_MiSTer/tree/fa0127c77c2ddb80e3aaf77fb73fb2c725f2e879", title: "Menu_MiSTer (rtl/console_out.sv, menu_20261010.rbf and later)" }
  - { id: batocera, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp (SCREEN ROTATION, display.rotate)" }
  - { id: es-renderer, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/renderers/Renderer.cpp", title: "EmulationStation Renderer::createWindow (ScreenRotate, ScreenOffsetX/Y)" }
  - { id: menus, resource: /porting/mister-system-menus.md, title: "Porting notes: MiSTer system menus" }
  - { id: main-osd, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/osd.cpp", title: "Main_MiSTer osd.cpp at ac2e102 (OsdGetRotation, osd_enable)" }
  - { id: main-ini, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/MiSTer.ini", title: "Main_MiSTer MiSTer.ini at ac2e102 (osd_rotate)" }
  - { id: degauss, resource: /porting/degauss-small-features.md, title: "Porting notes: Degauss's small features" }
  - { id: main-nag, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/menu.cpp", title: "Main_MiSTer menu.cpp at ac2e102 (vga_nag)" }
---

# Scope

The display rows (S) and the CRT output's phase 1 (M), with stock
Main_MiSTer and the official menu core. Phase 2 (an analog reader in
MiSTerStation's own menu core: 480i, tear-free pages, FPGA layers with
a CRT) is a later task. The owner's decisions: 240p (15 kHz) by default,
like Degauss; phase 1's limits accepted for now (below).

Code: `src/app/guis/mister/display.rs` (the screen),
`src/app/mister/system/crt.rs` (the INI writes and the rollback),
`src/app/mister/crt.rs` (the detection at each acquisition),
`src/app/mister/framebuffer.rs` and `menu_core.rs` (the acquisition),
`src/core/backend/fbdev.rs` (the paired rows), `src/app/es_main.rs` (the
saved values, the placement request, the views rebuilt after a size
change), `src/app/file_data.rs` (`run_core_session`).

# SYSTEM SETTINGS > DISPLAY

An entry of SYSTEM SETTINGS (MiSTer mode), after VIDEO & AUDIO, opened
like the other system screens (`Loaded`: the INI read on the background
worker under the busy popup); see the [system menus' notes](mister-system-menus.md)[^menus].

| Row | Values | Stored in |
|---|---|---|
| SCREEN ROTATION | AUTO (default), 0, 90, 180, 270 DEGREES (Batocera's labels) | `ScreenRotate`, kept in `SavedScreenRotate` (absent: AUTO) |
| SCREEN OFFSET X | -100 to 100 px | `ScreenOffsetX`, kept in `SavedScreenOffsetX` |
| SCREEN OFFSET Y | -100 to 100 px | `ScreenOffsetY`, kept in `SavedScreenOffsetY` |
| CRT OUTPUT | OFF, 15 KHZ, 31 KHZ | `MiSTer.ini` `[Menu]` (below) |

## Rotation and offsets

* ES takes `ScreenRotate` and `ScreenOffsetX/Y` from its command line only
  (`--screenrotate`, `--screenoffset`) and never saves them[^es-renderer].
  The rows keep their values under added keys, as the VSYNC row keeps
  `SavedVSync`: `apply_saved_screen` applies them at startup unless the
  option was given. Left at their defaults (AUTO, 0) they are not
  written, so `es_settings.cfg` stays ES's.
* AUTO (the owner's decision of 2026-12-17, the default) is
  `SavedScreenRotate` absent (its default, `-1`,
  `settings::SCREEN_ROTATE_AUTO`); an explicit 0, 90, 180 or 270 is
  written as `0` to `3`, so values saved before AUTO existed (1 to 3)
  keep working. An explicit 0 saved before was not written (it was the
  default then): it reads as AUTO now, which is 0 unless `MiSTer.ini`
  sets `osd_rotate`. `--screenrotate` still wins (AUTO off for the run).
* AUTO follows Main_MiSTer's `osd_rotate` in the INI Main reads (the
  menu core's sections, Main's section rules: `ParseContext::menu`):
  Main's `OsdGetRotation` gives the menu `osd_rotate`, except `3` (the
  arcade game's direction), which is 0 on HDMI and for a core that is
  not an arcade one[^main-osd]. Main's `1` is "rotate right (+90°)"[^main-ini],
  for a monitor turned clockwise: Main draws its menu a quarter turn
  counterclockwise in the framebuffer (the FPGA OSD gets `3`, the menu
  background's logo is turned `imlib_image_orientate(3)`, 270 degrees
  clockwise, and laid out in the framebuffer's bottom-left corner, the
  turned screen's top-left). ES's `ScreenRotate` 1 turns the screen
  clockwise (its top-left corner lands in the top-right one)[^es-renderer].
  So `1` is ES's 3 (270 DEGREES) and `2` ("rotate left") ES's 1 (90
  DEGREES); `0`, `3` and no value are 0 (`es_main::auto_screen_rotate`).
  Outside MiSTer (no screen owner, no INI) AUTO is 0.
* AUTO is resolved when the display opens (`PlatformState::open`, with
  the screen owner's `osd_rotate`), at startup and after each
  acquisition, so an INI changed meanwhile (an alternative INI selected
  in Main's OSD, `osd_rotate` edited) is followed; a new value is applied
  as a DISPLAY row's change is (a folder's rotation in effect dropped,
  the views rebuilt for a new size). The INI is the one the acquisition
  reads anyway (`framebuffer::MainIni`, shared with the CRT console's
  check and direct video: read at most once per acquisition); when the
  acquisition did not need it (a direct-video or one-page setup), AUTO
  reads it once.
* Applied when the menu closes (one save function after the rows): the
  live settings and the saved keys set, then
  `es_main::request_screen_placement` and `framebuffer::request_reclaim`:
  the main loop takes the screen again as `SIGUSR1` does, and
  `PlatformState::open` puts the new rotation and offsets in the display
  configuration. That is the study's "applied when the screen is next
  taken" (the display is recreated at each acquisition), done at once.
* A new SCREEN ROTATION is previewed like Degauss's folder rotation (the
  owner's decision of 2026-12-17; see the [Degauss notes](degauss-small-features.md)[^degauss]):
  `SavedScreenRotate` is written only when KEEP is chosen on the question
  shown once the screen turned; REVERT, back or 15 seconds ask for the
  previous rotation again (offsets kept). A choice that does not turn
  the screen (AUTO resolving to the rotation shown) is saved at once.
  A turned screen can be unreadable on the monitor at hand: doing nothing
  brings the previous one back. The offsets are saved at once (a wrong
  offset leaves the screen readable).
* A quarter turn turns the screen's size (`VideoConfig::turn_screen_size`,
  read by `fbdev::geometry_for` when `ScreenWidth/Height` are not set):
  a portrait screen in the landscape window, as Batocera's display
  rotation gives ES a turned display[^batocera]. ES's `--screenrotate`
  keeps the window's size (its quirk, kept for the option: the flag is
  off when the option is given).
* The screen size changed (a quarter turn, the CRT output): the next
  main loop step closes the GUIs above the view controller (they were laid
  out for the old size) and rebuilds the views with their themes
  (`rebuild_for_new_screen_size`); Batocera restarts or reboots after such
  a change. A folder's own rotation (Degauss's folder option) keeps its
  own rebuild, the folder kept open; the new global rotation becomes its
  base.
* Outside MiSTer mode nothing changes: the rows exist only there, the
  saved keys keep their defaults, and AUTO is 0.

## CRT OUTPUT

What stock Main and the official menu core do (checked against Main at
`ac2e102`, the study's line numbers still right): `video_fb_config`
computes `con_crt = fb_terminal == 2 && !vga_scaler && !video_is_direct()`
and then sizes the console 640 x (`menu_pal` ? 288 : 240), twice the rows
with `forced_scandoubler`; `fb_write_module_params` writes that mode to
`MiSTer_fb` and loads 8-pixel console fonts[^main-video]. The official
menu core's `console_out` (since `menu_20261010.rbf`) shows that
framebuffer 1:1 on the analog output at the menu's own timing (15.7 kHz,
or 31 kHz), while HDMI shows it through the scaler[^menu]. Main matches
the `[Menu]` section without case against the core name `MENU`[^main-cfg].

### The INI (`mister::system::crt`)

| Option, in `[Menu]` | 15 KHZ | 31 KHZ |
|---|---|---|
| `fb_terminal` | 2 | 2 |
| `vga_scaler` | 0 | 0 |
| `direct_video` | 0 | 0 |
| `forced_scandoubler` | 0 | 1 |

* Only the menu core's section: the cores keep the user's `[MiSTer]`
  options (a `vga_scaler=1` for the games stays).
* The INI Main reads: `MiSTer.ini`, or the alternative selected in Main's
  OSD (`ini::main_ini_path`, shared with `main_config`).
* Written with the existing editor (`IniFile`: the conflict check,
  `MiSTer.ini.bak`, atomic replacement), then read back with Main's
  parser in the menu core's context: the output Main will read must be
  the one asked for (a later `[MiSTer]` block overriding `[Menu]` is
  refused, the change undone).
* Rollback, as the RetroAchievements Main installer keeps its own:
  the first change records, under the SD card's `misterstation/`,
  `crt-output.txt` (the INI's path, whether it existed, the `[Menu]`
  values of the four options) and `crt-output.ini` (the INI's bytes).
  OFF puts the file back byte for byte when it still holds the original
  with only these four lines changed (for either rate); otherwise each
  option gets its recorded value back, or its line is removed when it
  had none (the user's other edits since are kept). A file created from
  `MiSTer_example.ini` is removed again. Without a record (the options
  set by hand), OFF writes `fb_terminal=1` (Main's default) in `[Menu]`.
  A record left for another INI (an alternative selected since) is
  rolled back before a new change: one CRT state at a time.
* Then Main reloads its menu core (`menu_core::reload_official_menu`:
  `load_core menu.rbf` and the wait for `CORENAME`, bounded), with the UI
  released as for a core (`file_data::run_core_session`), and the screen
  is taken again: Main has read the INI and sized its console.

### The acquisition (`mister::crt`, `FbOwner::acquire`)

* After Main shows the framebuffer, its console mode is read (the
  driver's `mode`) and `crt::detect` checks it: 640 x 240 or 288 (15 kHz),
  640 x 480 or 576 (31 kHz). Only for these sizes is the INI read to
  confirm `con_crt` (an HDMI output gives them only with a 640x480 or
  640x576 mode at `fb_size` 1).
* With a CRT console, `MenuCore::after_probe` does not load
  MiSTerStation's menu core (its compositor has no analog reader yet:
  the analog output would show the menu's noise); if that core runs
  (loaded before the INI changed), the official `menu.rbf` is loaded
  once per process and the screen taken again.
* `apply_mode` keeps Main's console size (`Resolution::Native`), whatever
  the policy or `--resolution`: the analog output shows the framebuffer
  1:1.
* `crt::set_console` tells the display: at 15 kHz, `fbdev::create` lays
  the screen out at 640x480 (twice the rows; `WindowWidth/Height`
  ignored), and `Blitter` writes each framebuffer row as the average of
  its two window rows (`blit_pairs`: per channel, rounded down), inside
  its dirty-rectangle copy. Rotation, offsets and screen effects work as
  without pairs (they apply in the 640x480 window). At 31 kHz the
  640x480 frame is copied 1:1. Software path only: no two pages, no
  rasterizer, no FPGA layers on the official core.

## Limits of phase 1 (accepted by the owner)

S-Video and composite use the same path; their colour, and what phase 2
needs for it, are in
[Degauss's system features](degauss-system-features.md#s-video-and-composite-colour).

* HDMI shows the 640x240 framebuffer integer-scaled (1920x720 on a 1080p
  output): a 4:3 picture looks squashed on the TV when both outputs are
  connected. At 31 kHz, 640x480 is shown 1280x960 (correct).
* The analog reader is not synchronized with the HDMI vertical blank the
  frames wait for: scrolling can tear on the CRT.
* No 480i; small text loses detail at 240 lines.
* No FPGA layers (videos and backgrounds drawn by the CPU, at 640x480:
  59 % of the official core's default 960x540).

## The other analog routes

Main has two more ways to get a picture on the analog port. CRT OUTPUT
uses neither:

* `vga_scaler=1` sends the scaler's output to both ports. They then share
  one timing: a 15 kHz `video_mode` suits the CRT and leaves the TV without
  a picture. It is the right choice for a VGA monitor;
* `direct_video=1` is for an HDMI to VGA adapter: the HDMI port then
  carries the picture of the analog screen, not one for a TV.

`fb_terminal=2` changes only the menu core, and both screens work. Main
also skips the "If you see this, then you need to modify MiSTer.ini"
box in that case (`vga_nag`)[^main-nag], which would otherwise cover the
analog picture.

# Costs

* CRT output OFF, HDMI only: per acquisition, one more read of the
  driver's `mode` (sysfs, a few bytes); nothing per frame (one `bool`
  tested per blit, the copy itself unchanged: the reference tests and the
  existing blitter tests are pixel-identical). Nothing allocated: the
  pair's row buffer stays empty.
* CRT output ON: per acquisition, one INI read and parse (about 20 KB);
  per frame, the dirty rows paired: two gathers and one average per
  framebuffer pixel instead of one copy (estimated about 1.5x the copy of
  the same dirty rows; 640x480 is 59 % of the default 960x540, so a full
  frame costs about as much as today's); one more 2.5 KB row buffer.
* SCREEN ROTATION's AUTO (the default): no read of its own where the
  acquisition reads the INI (MiSTerStation's menu core with two pages,
  or a CRT console size); otherwise one INI read and parse (about 20 KB)
  per acquisition. Nothing per frame. The preview: one cell read per main
  loop step while none is pending; a question updated once a second for
  at most 15 seconds.
* DISPLAY screen: nothing until opened; then one INI read on the
  background worker. A rotation or offset change takes the screen again
  once; a CRT OUTPUT change writes the INI and its backup (two atomic
  writes of about 20 KB, plus the record the first time) and restarts
  Main's menu core (about the cost of a game's end).

# Deviations

* From ES: none in ES's own behaviour. The saved keys and the turned
  screen size apply only to the MiSTer rows; `--screenrotate` and
  `--screenoffset` still win at startup and keep ES's quirk.
* From Batocera: SCREEN ROTATION's AUTO follows Main's `osd_rotate`
  (Batocera's is the display's own default), and a change applies when
  the menu closes, previewed, instead of after a reboot. SCREEN OFFSET and CRT OUTPUT are MiSTer
  additions (Degauss has a screen position and native CRT output, with
  its own Main).

# Tests

* `system::crt::tests`: Main's `con_crt` from the INI (sections, the
  menu's own section winning, a core's section ignored); ON then OFF
  byte-identical (CRLF file, no `[Menu]`), the 15 to 31 kHz switch, a
  `[Menu]` with placeholders and values; OFF after another edit (values
  back, the edit kept); a later section refused and undone; a missing
  INI created from the example and removed; OFF without a record; a
  record for another INI rolled back first; the record's text.
* `mister::crt::tests`: the console sizes, the INI check, the line pairs.
* `framebuffer::tests::main_s_ini_read_once_per_acquisition`: direct
  video and `osd_rotate` from one read, the menu's own section winning,
  an unreadable INI.
* `es_main::tests`: `auto_rotation_of_main_s_osd_rotate` (the mapping),
  `auto_rotation_follows_the_screen_owner` (each opening, a folder's
  rotation kept while `osd_rotate` does not change, the row's AUTO, the
  preview's question once turned or kept at once),
  `screen_menu_values_apply_unless_given_on_the_command_line` (AUTO by
  default, an explicit 0 kept, the command line winning).
* `menu_core::tests`: with a CRT console the core is not loaded, the
  official menu replaces it once, the core loads again once the output
  is OFF; `reload_official_menu` waits for the restart and gives up.
* `fbdev` tests: the paired rows (averages, a dirty row, the rotation, an
  offset with black rows) and the rounding of the average; the portrait
  screen size.
* `display::tests`: the rows and values (AUTO), a rotation applied at the
  close and saved when kept, AUTO reverted to the previous rotation
  unsaved, an offset saved at once (and nothing for an unchanged close),
  CRT OUTPUT asked,
  written and the menu core restarted (ON and OFF), a failure reported,
  an unreadable INI.

# On the DE10-Nano (2026-12-17)

MiSTerStation built from this change (armv7,
`mister-linux-update,music,ffmpeg`), run from a scratch home under `/tmp`,
`MiSTer.ini` backed up first; HDMI TV at 1080p, no CRT connected, screens
read from Main's framebuffer page through `/dev/mem`:

* CRT OUTPUT 15 KHZ from HDMI with MiSTerStation's menu core running:
  `[Menu]` written (four lines appended, `MiSTer.ini.bak` the original),
  `load_core menu.rbf`, Main restarted with the official core and set
  its console to `8888 1 640 240 2560` (the driver's `mode`), detected as
  a 15 kHz CRT console, MiSTerStation's core not loaded, the screen laid
  out at 640x480 with rows paired, the menus closed and the views rebuilt
  (about 2 s from the confirmation to the new screen).
* 31 KHZ: `forced_scandoubler=1`, Main's console `640 480`, drawn 1:1;
  back to 15 KHZ: the record of the first change kept.
* MiSTerStation restarted with the CRT output on: the official core kept,
  640x480 at once.
* SCREEN ROTATION 90 degrees and back, SCREEN OFFSET X 5 and 10 (on the
  CRT layout and on HDMI): applied at the menu's close, the portrait
  screen 480x640 laid out and paired, `SavedScreen*` written only when
  not 0.
* OFF: `MiSTer.ini` back to its original bytes (MD5 checked), the record
  removed, Main restarted, MiSTerStation's core loaded again, 1920x1080
  with two pages as before.

A second MiSTerStation started by mistake while the first ran (a wrong
pid in the test harness) made both take the screen in turn ("the
framebuffer mode was rewritten" every second, each one dividing the
other's size): a harness error, not reproduced with one instance; two
instances are not a supported setup.

The board was left as found: the official `menu.rbf` running,
MiSTerStation stopped, `MiSTer.ini` byte-identical, no `MiSTer.ini.bak`
or record left. The analog picture itself (geometry, colours through Y/C
adapters, tearing) is still to check with a CRT on the analog output.

[^main-video]: Main_MiSTer video.cpp at ac2e102 (video_fb_config: con_crt, fb_write_module_params, video_cmd)
[^main-cfg]: Main_MiSTer cfg.cpp at ac2e102 (ini_get_section, fb_terminal 0-2)
[^menu]: Menu_MiSTer (rtl/console_out.sv, menu_20261010.rbf and later)
[^batocera]: Batocera GuiMenu.cpp (SCREEN ROTATION, display.rotate)
[^es-renderer]: EmulationStation Renderer::createWindow (ScreenRotate, ScreenOffsetX/Y)
[^menus]: Porting notes: MiSTer system menus
[^main-osd]: Main_MiSTer osd.cpp at ac2e102 (OsdGetRotation, osd_enable)
[^main-ini]: Main_MiSTer MiSTer.ini at ac2e102 (osd_rotate)
[^degauss]: Porting notes: Degauss's small features
[^main-nag]: Main_MiSTer menu.cpp at ac2e102
