---
type: Porting Notes
title: "MiSTer display: rotation, offsets and CRT output"
description: "How SYSTEM SETTINGS > DISPLAY turns and moves MiSTerStation's screen and shows it on an analog CRT with the stock Main_MiSTer, and the limits of that output."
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

SYSTEM SETTINGS > DISPLAY turns MiSTerStation's screen, moves it, and shows
it on an analog CRT. The CRT output works with the stock Main_MiSTer and the
official menu core.

| File | Role |
|---|---|
| `src/app/guis/mister/display.rs` | the screen |
| `src/app/mister/system/crt.rs` | the changes of `MiSTer.ini` and their rollback |
| `src/app/mister/crt.rs` | the detection of a CRT console when the screen is taken |
| `src/app/mister/framebuffer.rs`, `menu_core.rs` | taking the screen, choosing the menu core |
| `src/core/backend/fbdev.rs` | the paired rows of 240p |
| `src/app/es_main.rs` | the saved values, the views rebuilt for a new screen size |

# SYSTEM SETTINGS > DISPLAY

| Row | Values | Stored in |
|---|---|---|
| SCREEN ROTATION | AUTO (default), 0, 90, 180, 270 DEGREES | `SavedScreenRotate` (absent: AUTO) |
| SCREEN OFFSET X, Y | -100 to 100 px | `SavedScreenOffsetX`, `SavedScreenOffsetY` |
| CRT OUTPUT | OFF, 15 KHZ, 31 KHZ | `MiSTer.ini`, section `[Menu]` |

The page is opened like the other
[system screens](mister-system-menus.md)[^menus].

## Rotation and offsets

ES takes them from its command line only (`--screenrotate`,
`--screenoffset`) and never saves them[^es-renderer]. The rows save theirs
under keys of their own, which are not written while they have their default,
and the command line wins over them.

**AUTO** follows Main_MiSTer's `osd_rotate`, so a turned monitor already set
up for Main needs nothing here:

| `osd_rotate` | Main's meaning[^main-ini] | SCREEN ROTATION |
|---|---|---|
| 0, or none | not turned | 0 |
| 1 | rotate right, for a monitor turned clockwise | 270 DEGREES |
| 2 | rotate left | 90 DEGREES |
| 3 | the arcade game's direction, which the menu does not follow[^main-osd] | 0 |

The angles differ because Main's value names how the monitor is turned and
ES's how the picture is, which is the other way. AUTO is resolved each
time the screen is taken, from the INI Main reads, so a change made in Main's
menu is followed. Outside a MiSTer AUTO is 0.

**Preview.** A change applies when the menu closes. If the screen turns, a
question asks to keep it; without an answer the previous rotation comes back
after 15 seconds, since a turned screen may be unreadable on the monitor at
hand. A folder's rotation has the same preview
([small features](degauss-small-features.md)[^degauss]). An offset is saved
at once: the screen stays readable.

**A quarter turn gives a portrait screen**, the width and height exchanged,
as Batocera's display rotation does[^batocera]. ES's `--screenrotate` keeps
the window's size; that quirk is kept for the option. When the size changes,
the menus close and the views are built again with their themes.

## CRT OUTPUT

With `fb_terminal=2`, and neither `vga_scaler` nor `direct_video`, Main sizes
its console 640x240 (288 in PAL), or twice the rows with
`forced_scandoubler`[^main-video]. The official menu core
(`menu_20261010.rbf` and later) shows that framebuffer 1:1 on the analog
output, at 15.7 or 31 kHz, while HDMI shows it through the scaler[^menu].

CRT OUTPUT writes these options, in `[Menu]` only, so the cores keep the
user's own settings. Main matches the section with the core name
`MENU`[^main-cfg]:

| Option | 15 KHZ | 31 KHZ |
|---|---|---|
| `fb_terminal` | 2 | 2 |
| `vga_scaler` | 0 | 0 |
| `direct_video` | 0 | 0 |
| `forced_scandoubler` | 0 | 1 |

* The file changed is the one Main reads, the alternative INI selected in its
  menu included. It is read back with Main's rules afterwards: if another
  section would override the values, the change is undone and refused.
* **OFF restores the file.** The first change keeps a copy of the INI and the
  previous values in the SD card's `misterstation/` folder
  (`crt-output.ini`, `crt-output.txt`). If only these lines changed, the
  original comes back byte for byte; otherwise each option gets its previous
  value and the user's other edits stay. Without a copy, for options set by
  hand, OFF writes `fb_terminal=1`, Main's default.
* Main then loads its menu core again, with MiSTerStation off the screen as
  for a game, and the screen is taken again.

**When the screen is taken**, a console of one of these sizes is recognized
as a CRT's and confirmed in the INI. MiSTerStation's own menu core is then
not loaded, since it has no analog output, and the official one is loaded if
needed. At 15 kHz the interface is laid out at 640x480 and each line shown is
the average of two. At 31 kHz the 640x480 picture is copied as it is.

### Limits

* No FPGA layers or two pages: videos and backgrounds are drawn by the CPU,
  at 640x480.
* HDMI shows the 640x240 picture enlarged by whole factors (1920x720 on a
  1080p output): it looks squashed on a TV connected at the same time. At 31
  kHz it is right (1280x960).
* The analog output is not synchronized with the frames: scrolling can tear.
* No 480i. Small text loses detail at 240 lines.
* S-Video and composite use the same path; their colour is in
  [Degauss's system features](degauss-system-features.md#s-video-and-composite-colour).

### The other analog routes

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

* **CRT output off**: one more read of a few bytes each time the screen is
  taken; nothing per frame.
* **CRT output on**: one read of the INI (about 20 KB) each time the screen
  is taken, and the averaging of the changed lines at each frame. 640x480 is
  59 % of the pixels of the official core's usual 960x540.
* **AUTO**: no read of its own where taking the screen already reads the INI,
  otherwise one read each time.
* **A change of CRT OUTPUT** writes the INI and its backup and restarts Main's
  menu core, about 2 s before the new screen.

# Deviations

* From ES: none in its own behavior. The rows exist only on a MiSTer.
* From Batocera: AUTO follows Main's `osd_rotate`, and a change is previewed
  and applied when the menu closes instead of after a reboot. SCREEN OFFSET
  and CRT OUTPUT are additions.

[^main-video]: Main_MiSTer video.cpp at ac2e102 (video_fb_config: con_crt, fb_write_module_params, video_cmd)
[^main-cfg]: Main_MiSTer cfg.cpp at ac2e102 (ini_get_section, fb_terminal 0-2)
[^menu]: Menu_MiSTer (rtl/console_out.sv, menu_20261010.rbf and later)
[^batocera]: Batocera GuiMenu.cpp (SCREEN ROTATION, display.rotate)
[^es-renderer]: EmulationStation Renderer::createWindow (ScreenRotate, ScreenOffsetX/Y)
[^menus]: Porting notes: MiSTer system menus
[^main-osd]: Main_MiSTer osd.cpp at ac2e102 (OsdGetRotation, osd_enable)
[^main-ini]: Main_MiSTer MiSTer.ini at ac2e102 (osd_rotate)
[^degauss]: Porting notes: Degauss's small features
[^main-nag]: Main_MiSTer menu.cpp at ac2e102 (vga_nag)
