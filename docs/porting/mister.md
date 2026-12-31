---
type: Porting Notes
title: "MiSTer integration (src/app/mister)"
description: "How MiSTerStation starts games as MiSTer cores and takes the screen back from Main_MiSTer, with the light gun setup, the Neo Geo sets and the updates of the systems catalogue."
tags: [porting, mister, launcher, mgl, framebuffer]
status: draft
sources:
  - { id: es-filedata, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/FileData.cpp", title: "EmulationStation FileData.cpp" }
  - { id: es-systemdata, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/SystemData.cpp", title: "EmulationStation SystemData.cpp" }
  - { id: main-input, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp", title: "Main_MiSTer input.cpp" }
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/video.cpp", title: "Main_MiSTer video.cpp" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/menu.cpp", title: "Main_MiSTer menu.cpp" }
  - { id: main-mra-loader, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/arcade/mra_loader.cpp", title: "Main_MiSTer mra_loader.cpp" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/file_io.cpp", title: "Main_MiSTer file_io.cpp" }
  - { id: kernel-fb, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/drivers/video/fbdev/MiSTer_fb.c", title: "MiSTer_fb kernel driver" }
  - { id: sinden-cores, resource: "https://github.com/trois-six/misterstation-sinden-cores/blob/main/README.md", title: "misterstation-sinden-cores README (the Sinden cores database)" }
  - { id: sinden-driver, resource: "https://github.com/MrLightgun/MiSTerSindenDriver", title: "MrLightgun's MiSTerSindenDriver (Sinden MGLs and cores)" }
  - { id: bato-filedata, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/FileData.cpp", title: "Batocera 43.1 FileData.cpp (isLightGunGame)" }
  - { id: main-gun, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/input.cpp", title: "Main_MiSTer input.cpp at ac2e102 (light gun quirks)" }
  - { id: kernel-guncon2, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/2917c67b8d70df39c7b4992543597bdf0ae3340c/drivers/hid/hid-guncon2.c", title: "MiSTer Linux hid-guncon2.c" }
  - { id: kernel-guncon3, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/2917c67b8d70df39c7b4992543597bdf0ae3340c/drivers/hid/hid-guncon3.c", title: "MiSTer Linux hid-guncon3.c" }
  - { id: bato-hotkeys, resource: "https://github.com/batocera-linux/batocera.linux/blob/master/python-src/batocera-launch/resources/hotkeys.keys", title: "Batocera hotkeys.keys (the default HOTKEY combos)" }
  - { id: bato-evmapy, resource: "https://github.com/batocera-linux/batocera.linux/blob/master/python-src/batocera-launch/batocera_launch/devices/evmapy.py", title: "Batocera evmapy.py (how a hotkey combo is armed)" }
  - { id: evmapy-source, resource: "https://github.com/kempniu/evmapy/blob/bd65338c236cd30b4f2d7835733ea5d6b108b75d/evmapy/source.py", title: "evmapy source.py (when a combo fires)" }
  - { id: main-neogeo, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/neogeo/neogeo_loader.cpp", title: "Main_MiSTer neogeo_loader.cpp (neogeo_scan_xml, neogeo_get_altname, neogeo_romset_tx)" }
  - { id: neogeo-core, resource: "https://github.com/MiSTer-devel/NeoGeo_MiSTer/blob/ffaab14cd6cc8683bcf88b710cb7d52934f0ec68/xml.md", title: "NeoGeo_MiSTer xml.md (romsets.xml, romset.xml, zips)" }
  - { id: neogeo-romsets, resource: "https://github.com/MiSTer-devel/NeoGeo_MiSTer/blob/ffaab14cd6cc8683bcf88b710cb7d52934f0ec68/releases/romsets.xml", title: "NeoGeo_MiSTer releases/romsets.xml (the Darksoft catalogue)" }
  - { id: neogeo-sv, resource: "https://github.com/MiSTer-devel/NeoGeo_MiSTer/blob/master/neogeo.sv", title: "NeoGeo_MiSTer neogeo.sv (the OSD's System Type option)" }
  - { id: main-user-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/user_io.cpp", title: "Main_MiSTer user_io.cpp (user_io_init: saved settings, then mgl_apply_options)" }
---

# Scope

`src/app/mister/` is not a port of an ES file. It replaces one step of
`FileData::launchGame`[^es-filedata]: where ES runs a command,
MiSTerStation writes an MGL file and tells Main_MiSTer to load it. The
user's side is in [MiSTerStation on MiSTer](../MISTER.md); the systems
themselves are in [the catalogue notes](mister-systems.md). All the APIs
return `Result<_, MisterError>`.

# API map

| ES / Main concept | Rust |
|---|---|
| `runSystemCommand` in `FileData::launchGame` | `launcher::Launcher::launch` + `wait_until_menu_and_clean` |
| `<command>` expansion (`%ROM%`...) | `spec::MisterSpec::plan` → `spec::LaunchPlan` |
| `SystemData::loadSystem` reading the `<system>` children[^es-systemdata] | `spec::MisterSpec::from_system_node` |
| Main's `CMD_FIFO` handler[^main-input] | `command::{Command, CommandWriter}` |
| Main's `scan_mgl`, `xml_scan_rbf`, setname pre-parse[^main-mra-loader] | `mgl::Mgl::to_xml` |
| Main's `get_rbf`[^main-mra-loader] | `cores::find_rbf`, `cores::resolve_rbf_in`, `cores::resolve_mra_rbf`, `cores::resolve_mgl_rbf` |
| Main's `set_arcade_root`[^main-mra-loader] | `cores::arcade_root` |
| Main's `get_display_name`[^main-file-io] | `cores::split_core_name` |
| Main's core browser (`SCANO_CORES`), `names.txt` | `core_browser` ([cores, MGL files and favorites](mister-mgl.md)) |
| `_@Favorites` (MiSTer's favorites script) | `favorites`, shared with ES's favorite flag ([same notes](mister-mgl.md)) |
| Main's Neo Geo browser (`SCANO_NEOGEO`, `neogeo_scan_xml`, `neogeo_get_altname`)[^main-neogeo] | `romsets::{Scan, FolderSets, Catalogue}` ([Neo Geo ROM sets](#neo-geo-rom-sets)) |
| Main's `findPrefixDir(GAMES_DIR, true)`[^main-file-io] | `game_drives::Storages::roots_for` ([game drives](mister-game-drives.md)) |
| `/proc/self/mounts`, `blkid`'s `UUID` | `mounts`, `fs_probe` |
| `video_cmd` strides and formats[^main-video] | `framebuffer::{expected_stride, FbMode}` |
| `MiSTer_fb`'s `setup_fb_info`[^kernel-fb] | `framebuffer::PixelLayout` |
| F9 / F12, `input_switch`[^main-menu][^main-input] | `framebuffer::{VirtualKeyboard, FbOwner}` |
| `/tmp/CORENAME` | `launcher::CoreNameWatcher` |

# Launching

* **MGL files are written atomically** (temporary file, sync, rename), so
  Main never loads half a file and a power cut leaves none.
* **The MGL is removed when the menu core is back**, not when the game's
  core starts: switching INI files while the core runs restarts Main with
  the same MGL path, and Main parses it again. A wait ended by a signal or
  an error keeps the file; the next launch removes the older ones. Targets
  outside the MGL folder are never removed.
* **Paths are absolute** (`PathStyle::Absolute`), which Main handles.
  `PathStyle::HomeRelative` writes the path relative to the core's games
  folder, for the one case that needs it
  ([Neo Geo set folders](#how-sets-are-listed-and-launched)).
* **Main reads one command per `read()`**, so every write to the FIFO
  checks with `FIONREAD` that the previous one was taken.
* **Once `load_core` is in the FIFO, Main will load the core** whenever it
  reads the line, so a slow read on a busy card is not a failure. The
  launch waits for `/tmp/CORENAME` in steps of 20 s while Main has not
  read the line, 5 minutes at most, then one more step. A core that Main
  was asked for in time and that does not appear fails after 20 s.
* **No core is loaded while a restart is pending**: after an update
  replaced Main or its menu core, Main would cold-reset the board.
  `Launcher::launch_target` returns `MisterError::RebootPending` and the
  user is offered RESTART NOW. While an update runs, launches are refused
  with a message.
* **Zipped games** go through Main's zip path (`<game>.zip/<rom>`), and a
  zipped disc image is unpacked first ([archived games](mister-unpack.md)).
* **`.mgl` files** of a games folder are listed by every system and loaded
  as they are; where systems share a folder one of them lists them
  ([cores, MGL files and favorites](mister-mgl.md)).
* **Wildcard extensions** (`.e??`, `.ct?`) are not in `es_systems.cfg`,
  because ES matches extensions literally. Such a file still starts when
  it is listed some other way.
* **Restart and power-off go through init** (`power.rs`): MiSTer Linux has
  no `shutdown` command, so ES's `sudo shutdown -r/-h now` becomes
  `SIGTERM` / `SIGUSR2` to BusyBox's init.

Quirks of Main that are reproduced:

* `get_rbf` matches a core's prefix without regard to case but takes the
  newest file by a case-sensitive comparison, so `nes_2023.rbf` beats
  `NES_2024.rbf`.
* The date of a core is the text after `_20` (`NES_20240315` →
  `240315`), shown only when at least 6 characters follow it.
* Main's XML reader does not decode entities in element text, so `<rbf>`
  and `<setname>` are written raw, and a `<` in them is refused.

# Taking the screen

Main shows either a core or the Linux framebuffer. `FbOwner` asks for the
framebuffer with F9, sent from a uinput keyboard, then sets the mode with
`fb_cmd1`.

* **Whether the framebuffer is shown is told by a grab probe.** Main
  writes no file that says it (`/tmp/OSD_VISIBLE` exists only with
  `log_file_entry=1`, and follows the OSD). It does grab every input
  device it opened, with `EVIOCGRAB`, exactly while the framebuffer is
  hidden.
* **The virtual keyboard is ready when Main has opened it**, seen in
  `/proc/<pid>/fd`. A fixed delay breaks when Main restarts.
* **F9 is held until Main acted on it**, 150 ms at most: Main debounces
  keys for 20 ms, and a shorter tap would be lost.
* **`fb_cmd1` waits for `res_count`.** Main writes the console's mode from
  another thread, and that write could land after ours. When Main's own
  mode is already the size wanted, and its write was seen, neither
  `fb_cmd1` nor the 100 ms settling delay is needed. If a late write comes
  anyway, `fb_pages::mode_rewritten` takes the screen again.
* **The waits poll every 5 ms**, and the menu core's detection reads its
  frame counter every 2 ms for 100 ms at most.
* **While MiSTerStation runs, the screen is checked once a second**
  (`FbOwner::visibility`). It costs a handful of system calls: Main's pid
  is remembered and checked with one read, and `/tmp/CORENAME` is read
  again only when inotify reports it changed.

`core::sys::input::InputEvent` spells out the kernel's layout, 16 bytes on
ARMv7, because musl's 64-bit `time_t` makes `libc::input_event` wrong
there.

# Light gun games

A light gun game started with a gun plugged in gets its core set up for
the gun: the user neither defines buttons nor changes a core option. A
Sinden finds the screen by a white border, which the official cores do not
draw. The Sinden cores database
([updates](mister-system-update.md))[^sinden-cores] installs the same
cores rebuilt with the border, as `_LightGun/<Core>-Sinden_<date>.rbf`.
Every other gun uses the official cores.

* **Which guns**: those Main gives a light gun quirk[^main-gun]
  (`gun_manager::main_guns`), recognized by their USB ids, since MiSTer
  Linux has no udev rules for them ([input notes](batocera-input.md)).
* **Which games**: Batocera's own rule (`isLightGunGame`)[^bato-filedata]:
  the games with a `<gun/>` element in `resources/gamesdb.xml`, arcade
  sets by MAME name, the others by system and normalized name. MrLightgun's
  driver has no such list: it has one MGL per core and the user picks the
  game in the core's menu[^sinden-driver].
* **Which core**: with a Sinden, the installed `-Sinden` build of the core
  the game would use. With another gun, or a Sinden beside it without that
  build, the official core.
* **What stays a plain launch**: a Sinden alone whose build is not
  installed (logged; nothing is downloaded at that moment, cores only come
  from updates), a core without a gun option, a game loaded directly
  (`.mra`, `.mgl`, `.rbf`), and the game started at boot, before any gun is
  known.
* **Cost**: with no gun, one thread-local read per launch. With one, the
  look-up in `gamesdb.xml` (parsed once, about 60 ms on the DE10-Nano,
  estimated), one small read per gun, one listing of `_LightGun` for a
  Sinden, and the first time the files below (128 bytes per map, 16 per
  `.CFG`).

## What a gun launch writes

`mister::light_gun` prepares, before `load_core`:

* **Settings of its own**: the MGL names the core `<Core>-Sinden` or
  `<Core>-Gun` (`<setname same_dir="1">`). Main uses this name for the
  core's `.CFG` and input maps, and `same_dir` keeps its games
  folder[^main-mra-loader]. The official core's settings never change. All
  guns other than the Sinden share `<Core>-Gun`: the options are the same,
  and the maps carry each gun's USB ids.
* **Main's menu map** of the gun,
  `config/inputs/input_<vid>_<pid>_v3.map`: Main gives a device a player
  only when a pressed button is in that map, and its controller database
  does not know the guns[^main-input].
* **The core's map** of the gun,
  `config/inputs/<setname>_input_<vid>_<pid>_v3.map`.
* **The core's options**, `config/<setname>.CFG` (Main's 16-byte status).
* **The game's gun**, where a core offers several (GunCon or Justifier,
  Super Scope or Justifier...): an MGL `<option>` at each launch, from the
  `<gun type>` in `gamesdb.xml`, else the system's most common gun. It is
  not left to the `.CFG`, which every game of the core shares. An option
  the user chose for the game wins.

An existing file is never replaced, with one exception: the
[OSD combo](#leaving-a-core-with-the-pad). Each write is atomic and
logged (`MiSTer: light gun: wrote ...`); a failure is logged and the
launch goes on.

Each core's fire button carries two codes, the trigger and the trigger
pressed off screen, so a shot off screen reloads. The Sinden's codes are
those of its joystick mode: trigger `0x120`, off screen `0x121`, front
left `0x122`, front right `0x123`, rear left `0x124`, rear right `0x125`,
d-pad `0x126` to `0x129`. In Main's menu: A is the trigger, B rear left, X
front left, Select rear right, Start front right.

| Core | Options | Core map (joystick bit: button) | Chosen per game |
|---|---|---|---|
| NES | Peripheral = Zapper(Joy1), Zapper Trigger = Joystick | 4 A: front left, 5 B: rear left, 6 Select: rear right, 7 Start: front right, 10 Zapper: fire | |
| SNES | Super Scope = Joy1, Super Scope Btn = Joy, Gun Type = Super Scope | 4 Fire: fire, 5 Cursor: front left, 6 Turbo: rear left, 7 Pause: rear right, 11 Start: front right | Super Scope / Justifier |
| Genesis, MegaDrive | Swap Joysticks = Yes, Gun Control = Joy1, Gun Fire = Joy | 4 A: fire, 5 B: front left, 6 C: rear left, 7 Start: front right, 8 Mode: rear right | (the core picks by cartridge) |
| MegaCD | as Genesis, Gun Type = Justifier | as Genesis | Justifier / Menacer |
| SMS | Gun Control = Joy1, Gun Fire = Joy, Gun Port = Port1 | 4 Fire 1: fire, 5 Fire 2: front left, 6 Pause: front right | |
| Atari7800 | Port1 Input = Lightgun, Gun Control = Joy1, Gun Fire = Joy | 4 Fire1: fire, 6 Pause: rear left, 7 Select: rear right, 8 Start: front right | |
| PSX, PSX_DualSDRAM | Pad1 and Pad2 = GunCon, Show Crosshair = On | 4 Triangle: front right, 5 O (Gun Fire): fire, 6 X (Gun B): rear left, 8 Select: rear right, 9 Start (Gun A): front left | GunCon / Justifier, the second port a pad with one gun |
| Saturn, Saturn_DS | Pad 1 and Pad 2 = Virt LGun, XY Ctrl and Buttons = Joy | 4 A: fire, 5 B (reload): front left, 6 C: rear left, 7 Start: front right | the second port a pad with one gun |

The options follow MrLightgun's README[^sinden-driver], and the bits come
from each core's `CONF_STR`. Where these sources disagree: Swap Joysticks
is on for the three Sega cores, so that the gun's buttons do not also act
as the pad of port 1; the MegaCD uses the Justifier, which works better
than the Menacer; the second port is a gun on PSX and Saturn, for a second
gun. InputTest has no gun option and gets the menu map only.

The crosshair is shown in every core that can draw one. Only the PSX core
has it off by default, so only its option is written; turned off in the
core's menu and saved there, it stays off.

With a single gun plugged in, the second port of PSX and Saturn is a pad
(Pad2 = Dualshock, Pad 2 = Digital), set by the MGL at each launch: a
second gun nobody holds would leave its crosshair in the middle of the
screen.

Two options of `MiSTer.ini` change the names of Main's maps and are not
handled: the `_m` maps of controllers with a mode switch, and
`controller_unique_mapping`. Main's own calibration (F10) is left to the
user; it mixes the positions of every gun, so calibrate one at a time.

## The guns' players

Main gives a device its player at its first button after the core loaded,
unless `MiSTer.ini` names a player's controller
(`PLAYER_1_CONTROLLER`...), by a text looked for in the device's id, sysfs
path or map name[^main-input]. Main reads the section of the core's set
name, and a gun launch has its own. So when the user chose an order in
LIGHTGUNS (GUN #1 to GUN #4), `system::gun_players` writes it before
`load_core`:

```ini
[PSX-Sinden]
PLAYER_1_CONTROLLER=/1-1.3/
PLAYER_2_CONTROLLER=/1-1.2/
```

* A gun is named by its USB port, so two guns with the same ids are told
  apart. The ports are read at each launch.
* Only that section changes, in the INI Main reads, comments kept and
  `MiSTer.ini.bak` written, and only when the guns or the order differ
  from the last launch. A section where the user named a controller some
  other way is left alone and logged.
* AUTO, the default, reads and writes nothing. Going back to AUTO removes
  the lines, and the first gun pressed is player 1 again.
* A pad pressed first may share player 1 with GUN #1: Main forces the
  gun's number without looking at the others.
* A game started without MiSTerStation's MGL has the core's own set name,
  so the order does not apply.
* A gun unplugged keeps its place until "Reset player assignment" in
  Main's menu.

## The Sinden's mode

Only the Sinden's **joystick mode** is supported. MiSTerStation starts its
driver with `--set Joystick=1`, which wins over the user's file
([Sinden notes](sinden.md)). In mouse and keyboard mode Main cannot use
the gun, whatever its maps: its mouse buttons go to the PS/2 mouse and its
keys to the keyboard before any map is read, only a button of code 256 or
more gives a player, and the aim reaches a core only for a device that has
a player[^main-gun]. Custom button keys (`Button*`,
`JoystickModeButton*`) are not supported.

## Other light guns

Main sends the aim of every gun it recognizes as the player's joystick
analog, never as a mouse, and their buttons through the joystick
map[^main-gun]. So the options of the table above suit them all.

The maps are written only for the guns whose button codes, as Main
receives them, are known. For the others the user defines the buttons once
in Main's menu, and that map is never replaced.

| Gun | Codes | Maps written |
|---|---|---|
| GunCon 2 | MiSTer Linux's driver[^kernel-guncon2]; the d-pad is a hat, which Main turns into key codes | yes |
| GunCon 3 | MiSTer Linux's driver[^kernel-guncon3]: C1 is Select, C2 Start, stick B the d-pad | yes |
| X-Gunner | mouse buttons; Start, Select and the d-pad are keyboard keys | trigger and A |
| Retro Shooter | mouse buttons; the others are keyboard keys | trigger, A (reload), B |
| GUN4IR, OpenFIRE, Blamcon | depend on the firmware's mode | no |
| GunCon through RetroZord or Reflex Adapt | the adapter's own | no |

Main has no light gun quirk for the AimTrak, the Wiimote (a gun only once
its user toggles it in Main), the AE lightgun, DolphinBar, Fusion, OneHit
and Samco: they are not set up. Neither are the light gun games of 3DO,
Amstrad CPC, Atari 800 and 5200, C64, ColecoVision, MSX, X68000 and
TurboGrafx-16, whose cores have no gun option.

With a Sinden and another gun plugged in, both use the Sinden build when
it is installed. Without it, both get the official core: the Sinden's
buttons work, but it cannot aim.

## Leaving a core with the pad

On Batocera, HOTKEY + START ends the game[^bato-hotkeys], through
`evmapy`, which reads the pad beside the emulator[^bato-evmapy][^evmapy-source].
On a MiSTer this cannot be done: while a core runs, Main holds an
exclusive grab on every input device, so no other program sees a
press[^main-input][^main-video]. Reading the pads first and sending the
events again through uinput was rejected: it doubles every event of a
gun's position on a slow CPU, and changes the device Main sees.

So the combo opens Main's OSD, where System, Reboot (short press) leaves
the game:

* **A pad** configured in MiSTerStation's input screen gets hotkey + Start
  in Main's map ([controller mapping](mister-system-input.md)).
* **A gun** has no hotkey nor guide button, and nothing would open the OSD
  when only a gun is plugged in. `light_gun::fill_osd` writes Select +
  Start in the gun's menu map, only when both OSD entries are empty and
  the map has distinct Select and Start buttons. A map whose OSD entries
  the user set, or a symbolic link, is never touched. The X-Gunner and the
  Retro Shooter have no such buttons.

Main starts again at `load_core` and reads the maps then, so the combo
works from that launch on.

# Neo Geo ROM sets

The NeoGeo core loads three kinds of game: a `.neo` file, a zipped set
(`mslug.zip`) and a set folder in the Darksoft layout (`mslug/` holding
`prom`, `crom0`...)[^neogeo-core]. MiSTerStation lists all three, as
Main's file browser does. A system asks for it with `romsets="1"` on the
`<slot>` that loads them.

## What Main does with a set

* **Listing**[^main-file-io][^main-neogeo]: a zip or a folder is a game
  when the folder's catalogue names it. The catalogue is the folder's own
  `romsets.xml`, else the one of the core's home folder; at most 1000
  entries are kept. `name="burningfh,brningfh"` gives several names,
  matched without case, the first entry of the file winning. The title is
  the entry's `altname`, followed by the name in parentheses when it is
  not the first one. An entry with `hide` is not listed. A folder with a
  `romset.xml` of its own is a game titled by that file. Anything else is
  a folder to enter.
* **Loading** (`neogeo_romset_tx`)[^main-neogeo]: the set's file list
  comes from its `romset.xml`, else the catalogue beside it, else the home
  one, and each file must exist. A folder holding `crom0` and `prom` needs
  no list. Main puts the storage's root before the path when it looks for
  `romset.xml`, so an absolute path in an MGL never finds it.
* **A zip in MAME's or FBNeo's layout needs a catalogue that lists its
  files.** The Darksoft catalogue shipped with the core has only
  names[^neogeo-romsets]: such a zip is then listed, but only the BIOS
  loads.
* **BIOS**: read from the home folder (`uni-bios.rom`, `sp-s2.sp1` or
  `neo-epo.sp1`, `000-lo.lo`, `sfix.sfix`). `neogeo.zip` is not a set.

## How sets are listed and launched

* **Listing** (`romsets::Scan`): Main's rules, from the folder listing the
  scan reads anyway. A set folder is never entered. BIOS and device sets
  are left out, as in ES.
* **Names**: the catalogue's title is the default name, and a gamelist's
  name replaces it. An entry without `altname` keeps ES's name rather than
  Main's "No name". `.neo` files keep ES's name: Main reads each one's
  header for its title, which would cost a file read per game.
* **Gamelist**: entries are matched by path (`./mslug.zip`, `./mslug`).
  With `ParseGamelistOnly` these paths are trusted like the rest of the
  file.
* **Launch**: the zip or folder itself goes through the `romsets="1"`
  slot; nothing is unpacked. A folder with a `romset.xml` is written
  relative to the core's home folder, the only form in which Main finds
  that file.
* **Cost**: nothing for a system without `romsets="1"`. For the others,
  the catalogue (283 sets, 41 KB) is read once per scan, only when a
  folder holds a zip or a folder, and dropped afterwards.

Differences from Main:

* a zip the catalogue does not name is not listed, since zips are not
  browsed as folders ([archived games](mister-unpack.md)), unless SHOW
  MULTI-GAME ZIPS AS FOLDERS is on
  ([library features](degauss-library-features.md));
* a set the catalogue names keeps that title even when its folder has a
  `romset.xml`: telling them apart would cost a `stat` per set;
* a zip holding a `romset.xml` is not a set.

# Neo Geo: console (AES) and arcade (MVS)

The catalogue has two systems, `neogeo` and `neogeomvs`, on the same
folder. They start the same games in the core's two modes.

* **How the mode is set.** The core has an option `System Type`,
  `Console(AES)` or `Arcade(MVS)`[^neogeo-sv]. Main reads it as it loads a
  game, to choose the BIOS. Each system's `<option>` writes it in the MGL
  at every launch; Main applies it after the core's saved settings and
  before the game's file[^main-user-io], and never saves it by itself.
  An option the user chose for the game wins. If the user saves the core's
  settings from the OSD during an MVS game, MVS becomes the core's default
  for games started without an MGL.
* **UniBIOS**: with `uni-bios.rom` in the home folder and selected in the
  core, Main loads it in both modes, and the mode is the one set in
  UniBIOS's own menu.
* **Shared**: both systems list the same files and read the same
  `gamelist.xml` of the games folder. When the folder has none, `neogeo`
  uses its own in `~/.emulationstation/gamelists/`, and the MVS system has
  none until one is written beside the games.
* **Theme and scraper** are the Neo Geo's (`<theme>neogeo</theme>`): no
  theme has a folder for the MVS and ES has no fallback. A theme that
  shows only logos shows the same one twice.
* **Main older than 20261203 ignores `<option>`** and starts the game in
  the saved mode. So a launch from a system that sets options at every
  launch first asks: WARNING: MAIN_MISTER IS TOO OLD TO SET THIS SYSTEM'S
  CORE OPTIONS..., with the options concerned. YES starts the game anyway.
  The version is the date after `$VER:` in `/media/fat/MiSTer`, read at
  the first such launch (at most 1.5 MB, 30 to 60 ms, estimated) and
  remembered while the file does not change. A version that is not a date
  is trusted.
* **Cost**: a second listing of the folder at start, and the MVS system's
  own game entries.

# Catalogue updates without a release

`resources/mister/es_systems.cfg` can be updated without a new
MiSTerStation, only when the user asks. The user's guide is
[Systems catalogue updates](../MISTER.md#systems-catalogue-updates).

| File | Role |
|---|---|
| `mister::catalogue` | the format, the choice at load, `validate` |
| `system::update::systems_catalogue` | the check, the offline file, the installation, the rollbacks |
| `guis::mister::systems_catalogue` | the screen |

* **Format**: an ordinary `es_systems.cfg` whose `<systemList>` carries
  `catalogue-format`, `catalogue-revision` and `min-misterstation`, which
  ES ignores.
* **Source**: the file `mister-catalogue-<revision>.cfg`, with its
  `.sha256`, of MiSTerStation's latest release
  (`MISTERSTATION_RELEASES_URL` can name another server or a file). Without
  a network, the same two files in a `misterstation-offline-update` folder
  on the SD card or a drive; `prepare_offline_update.py --catalogue` puts
  them there.
* **Checked before anything is written**: the SHA-256, the size (4 MiB at
  most), every system (`catalogue::validate`, see
  [the catalogue's checks](mister-systems.md#checks)), the format, the
  minimum version, and a revision newer than the one in use. The checksum
  protects against a damaged file; the releases are not signed.
* **Storage**: `~/.emulationstation/mister-catalogue/`, with the installed
  file and the previous one. RESTORE THE PREVIOUS CATALOGUE swaps them,
  USE THE BUILT-IN CATALOGUE sets the installed one aside. It is not an
  `es_systems_*.cfg` beside ES's file, which would be read as a Batocera
  overlay.
* **Which file is loaded** (`catalogue::choose`):
  `es_systems_custom.cfg` first; else the installed catalogue, when this
  MiSTerStation can read it and its revision is greater than
  `es_systems.cfg`'s; else `es_systems.cfg`. An installed catalogue that
  does not parse is logged and replaced by `es_systems.cfg`: it never
  prevents a start.
* **Network**: only on CHECK FOR A NEWER CATALOGUE. With no address it
  fails at once, and it waits for the clock 10 s at most before HTTPS.
* **Notice**: the automatic check for updates already reads the release's
  list of files, so it also reports `SYSTEMS CATALOGUE REVISION <n>`, with
  no other request. It says nothing when a newer MiSTerStation is
  available, since the catalogue may need it, nor when the systems come
  from a file of the user's.
* **When a release is installed**, an `es_systems.cfg` the user edited is
  kept and the release's is written beside it as `es_systems.cfg.new`; an
  unedited one is replaced. If a catalogue is installed and the release's
  is newer, the release's takes its place and the old one becomes the
  previous one. Otherwise the installed catalogue would hide the
  release's. This is done at installation, not at load, so that a start
  does not read a third file.
* **After a change** the user is asked to reload the systems; else the
  catalogue applies at the next start.
* **Cost**: one `stat` per load of the systems, and only when a catalogue
  is installed the start of both files (4 KB at a time, 64 KB at most).

[^es-filedata]: EmulationStation FileData.cpp
[^es-systemdata]: EmulationStation SystemData.cpp
[^main-input]: Main_MiSTer input.cpp
[^main-video]: Main_MiSTer video.cpp
[^main-menu]: Main_MiSTer menu.cpp
[^main-mra-loader]: Main_MiSTer mra_loader.cpp
[^main-file-io]: Main_MiSTer file_io.cpp
[^kernel-fb]: MiSTer_fb kernel driver
[^sinden-cores]: misterstation-sinden-cores README (the Sinden cores database)
[^sinden-driver]: MrLightgun's MiSTerSindenDriver (Sinden MGLs and cores)
[^bato-filedata]: Batocera 43.1 FileData.cpp (isLightGunGame)
[^main-gun]: Main_MiSTer input.cpp at ac2e102 (light gun quirks)
[^kernel-guncon2]: MiSTer Linux hid-guncon2.c
[^kernel-guncon3]: MiSTer Linux hid-guncon3.c
[^bato-hotkeys]: Batocera hotkeys.keys (the default HOTKEY combos)
[^bato-evmapy]: Batocera evmapy.py (how a hotkey combo is armed)
[^evmapy-source]: evmapy source.py (when a combo fires)
[^main-neogeo]: Main_MiSTer neogeo_loader.cpp (neogeo_scan_xml, neogeo_get_altname, neogeo_romset_tx)
[^neogeo-core]: NeoGeo_MiSTer xml.md (romsets.xml, romset.xml, zips)
[^neogeo-romsets]: NeoGeo_MiSTer releases/romsets.xml (the Darksoft catalogue)
[^neogeo-sv]: NeoGeo_MiSTer neogeo.sv (the OSD's System Type option)
[^main-user-io]: Main_MiSTer user_io.cpp (user_io_init: saved settings, then mgl_apply_options)
