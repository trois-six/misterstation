---
type: Porting Notes
title: "Porting notes: MiSTer integration (src/app/mister)"
description: API map, differences from EmulationStation's launch path, Main_MiSTer quirks the MiSTer layer reproduces, and how it was verified.
tags: [porting, mister, launcher, mgl, framebuffer]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-25T10:30:00Z }
sources:
  - { id: es-filedata, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileData.cpp", title: "EmulationStation FileData.cpp" }
  - { id: es-systemdata, resource: "https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp", title: "EmulationStation SystemData.cpp" }
  - { id: main-input, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/input.cpp", title: "Main_MiSTer input.cpp" }
  - { id: main-video, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/video.cpp", title: "Main_MiSTer video.cpp" }
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/menu.cpp", title: "Main_MiSTer menu.cpp" }
  - { id: main-mra-loader, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/support/arcade/mra_loader.cpp", title: "Main_MiSTer mra_loader.cpp" }
  - { id: main-file-io, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/master/file_io.cpp", title: "Main_MiSTer file_io.cpp" }
  - { id: kernel-fb, resource: "https://github.com/MiSTer-devel/Linux-Kernel_MiSTer/blob/MiSTer-v6.18/drivers/video/fbdev/MiSTer_fb.c", title: "MiSTer_fb kernel driver" }
  - { id: zaparoo-catalog, resource: "https://github.com/ZaparooProject/zaparoo-core/blob/main/mister/catalog/catalog.json", title: "Zaparoo MiSTer core catalog" }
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

`src/app/mister/` is not an ES file. It is a platform layer that replaces
the `runSystemCommand(command)` step of `FileData::launchGame`[^es-filedata].
The user-level design is in [MiSTer integration](../MISTER.md). All new APIs
return `Result<_, MisterError>` (porting rule 3, new platform API).

# API map

| ES / Main concept | Rust |
|---|---|
| `FileData::launchGame` `runSystemCommand` | `launcher::Launcher::launch` + `wait_until_menu_and_clean` |
| `<command>` expansion (`%ROM%`, ...) | `spec::MisterSpec::plan` → `spec::LaunchPlan` |
| `SystemData::loadSystem` reading `<system>` children[^es-systemdata] | `spec::MisterSpec::from_system_node(pugixml::XmlNode)` |
| Main `CMD_FIFO` handler[^main-input] | `command::{Command, CommandWriter}` |
| Main `scan_mgl` / `xml_scan_rbf` / setname pre-parse[^main-mra-loader] | `mgl::Mgl::to_xml` |
| Main `get_rbf`[^main-mra-loader] | `cores::find_rbf`, `cores::resolve_rbf_in`, `cores::resolve_mra_rbf` |
| Main `set_arcade_root`[^main-mra-loader] | `cores::arcade_root` |
| Main `get_display_name`[^main-file-io] | `cores::split_core_name` |
| Main core browser (`SCANO_CORES`), `get_display_name`, `names.txt` | `core_browser`, the `mistercores`, `misterfavorites`, `dos` and `windows` systems (`<mister browse="main">`, [cores, MGL files and favorites](mister-mgl.md)) |
| `_@Favorites` (MiSTer's favorites script; `scan_mgl`, `set_arcade_root`) | `favorites`: shared with ES's favorite flag ([cores, MGL files and favorites](mister-mgl.md)) |
| Main `get_rbf` of an MGL[^main-mra-loader] | `cores::resolve_mgl_rbf` |
| Main Neo Geo browser (`SCANO_NEOGEO`), `neogeo_scan_xml`, `neogeo_get_altname`[^main-neogeo] | `romsets::{Scan, FolderSets, Catalogue}`, used by `SystemData::populate_folder_from` ([Neo Geo ROM sets](#neo-geo-rom-sets)) |
| Main `findPrefixDir(GAMES_DIR, true)`[^main-file-io] | `game_drives::Storages::roots_for`: a system's folders on the merged drives and shares, in Main's order ([game drives](mister-game-drives.md)) |
| `/proc/self/mounts` | `mounts::{parse_mounts, is_visible}` (shared with the system menus) |
| `blkid`'s `UUID` | `fs_probe::{identify, probe}` |
| `video_cmd` stride / formats[^main-video] | `framebuffer::{expected_stride, FbMode}` |
| `MiSTer_fb` `setup_fb_info`[^kernel-fb] | `framebuffer::PixelLayout` |
| F9 / F12, `input_switch`[^main-menu][^main-input] | `framebuffer::{VirtualKeyboard, FbOwner}` |
| `/tmp/CORENAME` | `launcher::CoreNameWatcher` |

# Deliberate choices

* **Atomic MGL writes** (`write_file_atomic`: temporary file, sync,
  rename), so Main never loads a half-written MGL, and a power cut never
  leaves a truncated one.
* **MGL removed when the menu core is back**
  (`Launcher::wait_until_menu_and_clean`), not when the core starts: Main
  parses the MGL in `user_io_init` before writing `CORENAME`, but
  `user_io_set_ini` (switching INI files while the core runs) restarts
  Main with the same MGL path, which parses it again; the menu core
  starts without it. A wait ended by a signal or an error keeps it (the
  next launch removes older MGLs); targets outside the MGL folder are
  never removed.
* **Absolute MGL paths** by default (`PathStyle::Absolute`). The Main
  source handles `path[0] == '/'`; Zaparoo still writes
  `../../../../..` + the path, which `PathStyle::HomeRelative` reproduces.
* **Visibility by grab probe**, not by a file. Main writes no file that
  says whether the fb is shown (`/tmp/OSD_VISIBLE` exists only with
  `log_file_entry=1`, and it tracks OSD focus). The `EVIOCGRAB` state of a
  device Main opened follows `video_fb_enable`/`input_switch` exactly.
* **Readiness through `/proc/<pid>/fd`**, not a fixed sleep after
  `UI_DEV_CREATE`. A fixed sleep is fragile across Main restarts.
* **The once-a-second screen check is cheap** (`FbOwner::visibility`,
  startup and memory review, item 11): Main's pid is remembered and
  checked with one `comm` read (a restarted Main has a new pid, which
  scans `/proc` again), and `/tmp/CORENAME` is read again only when an
  inotify watch on `/tmp` (one fd, kept for the process) reports it
  rewritten or the watch overflowed. A grab released while we do not draw
  (about to be acted on as "shown") checks Main's fds again first. Left
  each second: one `read` of the inotify fd, the `comm` read, the two
  grab-probe ioctls and, while shown, the active VT; before, every
  process's `comm` and Main's fds (150 to 400 syscalls on a MiSTer, an
  estimate).
* **Key hold of up to 150 ms**: `menu_key_get` debounces for 20 ms, so a
  tap inside that window would be lost. The screen hand-over's F9 is
  released as soon as Main acted on it (the grab probe sees the grab
  released, polled every 5 ms while the key is down), at the latest after
  150 ms; a key Main does not act on at once (the OSD woken by it, a
  Scripts session that ends on the release) is held the 150 ms as before.
  Main gets the same press and release (F9 has no key repeat in
  `menu_key_get`). Start-up study, lever 1: about 0.1 s less at every
  start and every return from a core (see the
  [start-up study](../research/startup-large-library.md), "Levers
  applied").
* **Wait for `res_count`** before `fb_cmd1`. `fb_write_module_params` runs
  on Main's offload thread and could overwrite our mode after the fact.
  `fb_cmd1` itself is written synchronously by Main (`video_cmd`'s
  `system("echo ... >mode")`). The 100 ms settle after the mode reads
  ours is skipped when no `fb_cmd1` was needed (the console mode Main set
  on F9 already is the size wanted, as with the menu core at its output
  size) and the console-mode write was seen landing (`res_count` moved
  after our F9): a late write could then only be that same mode, which
  the settle's check could not tell from ours, and the poll's
  `fb_pages::mode_rewritten` takes the screen again if one comes. With an
  `fb_cmd1`, or without the write seen, the settle stays.
* **The hand-over's own waits**: the grab, `res_count` and mode waits poll
  every 5 ms (25 ms before), the menu core's detection reads the frame
  counter every 2 ms for up to 100 ms (20 ms steps before: a running core
  is seen about one frame after the first read), and the check of Main's
  fds right after our F9 looks at the remembered Main first (one fd
  listing) instead of scanning every process again. A scan reads each
  process's `comm` with three system calls (`open`, `read`, `close`;
  six before, through musl's `open` and `read_to_string`).
* **Drain check with `FIONREAD`** around every FIFO write. Main reads one
  `read()` per command.
* `es_systems.cfg` extensions exclude wildcard slots (`.e??`, `.ct?`),
  because ES matches extensions literally. Those files can still be
  launched when listed some other way.
* The config ships no Archimedes (Main gives it its own menu, with no
  MGL support). `.mgl` is listed by every system (an MGL of a games
  folder loaded as it is; where systems share a folder one lists them,
  as for zips), by `arcade` (`_Arcade`'s MGLs) and by the systems of
  Main's Cores menu, `mistercores`, `misterfavorites`, `dos` and
  `windows` ([cores, MGL files and favorites](mister-mgl.md)).

* **No core load while a restart is pending**: after a system update
  replaced Main_MiSTer or its menu core (`mister::system::update::
  reboot_pending`), `Launcher::launch_target` returns
  `MisterError::RebootPending` without writing `load_core` (Main would
  cold-reset the board), and the view controller offers RESTART NOW
  instead of launching (see the
  [integration pass](batocera-integration.md)). While an update
  runs, the view controller refuses MiSTer launches with its own message.
* **A written `load_core` is Main's** (`Launcher::launch_target`, quality
  review M14): once the line is in the FIFO, Main loads the core whenever
  it reads it, so a slow read (a busy card) is no failure any more. The
  launch waits for `/tmp/CORENAME` in steps of the start timeout (20 s)
  while Main has not read the line (`SentCommand::read_by_main`,
  `FIONREAD`), at most 5 minutes, then one more step once it has; when
  Main read it in the first step, a missing core still fails after 20 s
  as before. Before, a drain wait of 1 s after the write failed the
  launch and the UI took the screen back while the core loaded.
* **Game drives** (`game_drives.rs`, `fs_probe.rs`): in MiSTer mode a
  system's games are the union of its `<path>` and its `folder=` names
  on the merged USB drives and network shares, scanned in Main's order
  (the first copy wins), each storage with its own `gamelist.xml`; the
  merge choices are kept in `~/.emulationstation/game_drives.cfg`, keyed
  on the file system id. See the
  [game drives notes](mister-game-drives.md).
* **Reboot and power-off through init** (`power.rs`): MiSTer Linux has no
  `shutdown` command, so `platform::set_power_commands` replaces ES's
  `sudo shutdown -r/-h now` with `SIGTERM` / `SIGUSR2` to BusyBox init.

# Light gun games

A light gun game launched with a light gun Main_MiSTer knows plugged in
gets its core set up for the gun, so the user never defines buttons nor
changes a core option. A Sinden light gun finds the screen by a white
border, which Main_MiSTer does not draw; the border has to come from the
core. The Sinden cores database ([updater notes](mister-system-update.md),
"The Sinden cores database"[^sinden-cores]) installs the official cores
rebuilt with the border as `_LightGun/<Core>-Sinden_<date>.rbf`. Every
other gun uses the official core ("Other light guns" below). At a launch
in MiSTer mode (`FileData::mister_launch_choice`, `launcher::plan_with`):

* **When**: a gun Main_MiSTer gives a light gun quirk is plugged in
  (`gun_manager::main_guns`: the guns of the gun manager whose device
  Main_MiSTer's `input.cpp` gives `QUIRK_LIGHTGUN`, `QUIRK_LIGHTGUN_CRT`
  or `QUIRK_LIGHTGUN_MOUSE`[^main-input], found without Batocera's udev
  rules as on MiSTer Linux by their USB ids, see the
  [input notes](batocera-input.md), "Light guns without Batocera's udev
  rules") and the game is a light gun game. Only a Sinden (the guns
  needing the border, `GameChoice::has_sinden`: `16c0` or `16d0` with
  `0f01`/`0f02`/`0f38`/`0f39`) takes a Sinden build.
* **Which games**: Batocera's own decision, `isLightGunGame`
  (`FileData::is_lightgun_game`, already ported for its LIGHTGUN filter,
  gun icon and `lightgun` collection): the games of Batocera's
  `resources/gamesdb.xml` with a `<gun/>` element, an arcade set by its
  MAME name, any other game by the ids of its system that its normalized
  name contains (`nes`: `duckhunt`, `gumshoe`...; `snes`, `megadrive`,
  `mastersystem`, `megacd`, `psx`, `saturn`, `atari7800`...). Batocera 43.1
  decides the same way (its `FileData::isLightGunGame` calls
  `MameNames::isLightgun`; the genre test is commented out); MrLightgun's
  MiSTer driver[^sinden-driver] has no game list (one MGL per core, the
  user picks the game in the core's menu). The bundled `gamesdb.xml`
  names the Sega CD `megacd` where Batocera 43.1's names it `segacd`: an
  ES system named `segacd` finds no light gun game there (the gun table
  follows the bundled file, refreshed with it).
* **What**: with a Sinden, the core the MGL names (the system's, or the
  game's own core choice) is replaced by its Sinden build,
  `_LightGun/<name>-Sinden`, `<name>` being the core's file name without
  folder or date (`_Console/NES`, `_Console/NES_20240101` →
  `_LightGun/NES-Sinden`), when such a file is installed
  (`launcher::sinden_reference`: one listing of `_LightGun`, through
  `mgl::pinned_rbf_reference`); Main's `get_rbf` then loads the newest
  `NES-Sinden_<date>.rbf`. With another gun (and no Sinden build: not
  installed, or no Sinden), the official core of a core with a gun
  option. Otherwise (a Sinden alone whose build is not installed, a core
  without a Sinden build such as `NES_YC`, a core without a gun option,
  no gun, not a light gun game, a game loaded directly as
  `.mra`/`.mgl`/`.rbf`) the MGL is unchanged. MrLightgun's setnames
  (`NES Light Gun`...) and their configuration files are not used.
* **Set up by itself** (`mister::light_gun`, "Sinden cores: the gun set
  up" and "Other light guns" below): the MGL names the core's own light
  gun settings, the guns' maps and the core's gun options are written
  when missing, and the game's gun peripheral is chosen, so the user
  never defines buttons nor changes a core option.
* **Never downloaded at plug-in**: the cores come from the user's
  updates only (the owner's decision); a missing core is logged ("no
  Sinden build of ... installed") and the official core loads.
* **Cost**: nothing at startup or at the scan; at a launch, one
  thread-local read when no gun is plugged; with one, the game's
  gamesdb.xml lookup (the file is parsed once, at the first lookup, ~60 ms
  on the DE10-Nano estimated in the
  [data notes](app-data.md)) and, for a light gun game, one `uevent`
  read per gun and, with a Sinden, one listing of `_LightGun`. The
  startup game (launched at boot, before any gun is known) keeps its
  plain MGL.

## Sinden cores: the gun set up

Checked on the board on 2026-11-23: Time Crisis only worked once Main's
menu map, the core's map and its options had been written by hand. A
light gun launch (`GameChoice::guns`) now does it (`mister::light_gun`,
called by `launcher::plan_with` and `Launcher::prepare_with`):

* **Its own settings**: the MGL gets `<setname
  same_dir="1"><Core>-Sinden</setname>` (`PSX-Sinden`). Main takes the
  setname as the core's name for its `.CFG` and input maps
  (`user_io_name_override`, `user_io_create_config_name`, `get_map_name`)
  and writes it to `/tmp/CORENAME`; `same_dir` keeps the core's games
  folder[^main-mra-loader]. The official core's settings never change.
  The save-state shortcuts (`launcher::state_load_keys`) read a
  `-Sinden` (or `-Gun`) name as its core's.
* **Main's menu map per gun**, `config/inputs/input_<vid>_<pid>_v3.map`
  (`<vid>_<pid>` lowercase, Main's `idstr`): Main gives a device a player
  only when a pressed button matches it (`assign_btn` over
  `mmap[SYS_BTN_RIGHT..START]`), and a Sinden is not in its controller
  database[^main-input]. Without it no core receives anything from the
  gun. The guns' ids are read when the launch asks
  (`gun_manager::main_guns`: one small `uevent` read per gun).
* **The core's map per gun**, `config/inputs/<setname>_input_<vid>_<pid>_v3.map`,
  and **its options**, `config/<setname>.CFG` (Main's 16-byte
  `cur_status`; no Sinden core has a `v,` line, so no version suffix).
* **The game's peripheral**: where a core offers several (PSX GunCon or
  Justifier, SNES Super Scope or Justifier, MegaCD Justifier or
  Menacer), an MGL `<option>` at each launch, from the game's `<gun
  type>` in `gamesdb.xml` (`mame_names::gun_type`: `justifier`), else the
  system's most common gun. The `.CFG` is shared by every game of the
  core, so a setting saved while a Justifier game ran does not carry
  over; a game's own MiSTer options (E6) come after and win.
* **Never the user's files**: each file is written only when nothing is
  at its path (a symbolic link included), atomically (temporary file
  renamed), and logged ("MiSTer: light gun: wrote ..."); a failure is
  logged and the launch goes on. The one change to an existing file is
  the OSD combo of a gun's menu map when both OSD entries are 0 (see
  "Leaving a core with the pad").

The codes are those of a gun in joystick mode with Sinden's default
`JoystickMode` buttons (joystick button `N` = evdev `0x11f + N`): trigger
`0x120`, trigger off screen (and pump) `0x121`, front left `0x122`, front
right `0x123`, rear left `0x124`, rear right `0x125`, d-pad up, down,
left, right `0x126` to `0x129`. The joystick mode is the only mode
MiSTerStation supports: its driver forces it ([Sinden notes](sinden.md)),
see "The Sinden's mode" below. An entry's high 16 bits are a second
code (Main tests `map[i] & 0xFFFF` and `map[i] >> 16`): the fire button
of each core is `0x120 | 0x121 << 16`, so a shot off screen fires too
(the reload of the gun games).

Menu map (`SYS_BTN_*`): right `0x129`, left `0x128`, down `0x127`, up
`0x126`, A the trigger, B rear left, X front left, Select rear right,
Start front right (the board's).

Per core (the official MiSTer-devel sources the Sinden cores database
builds, checked 2026-11-23; values are the choice's position, `o` bits
counted from 32; the gun settings follow MrLightgun's
README[^sinden-driver], Gun Control Joy1 and Gun Fire Joy):

| Core | `.CFG` options (bits = value) | Core map (joystick bit: button) | Peripheral per game (MGL) | `CONF_STR` source |
|---|---|---|---|---|
| NES | Peripheral o[34:32] = 2 Zapper(Joy1); Zapper Trigger O[21] = 1 Joystick | 4 A: front left, 5 B: rear left, 6 Select: rear right, 7 Start: front right, 10 Zapper: fire | | `NES.sv` @ cf7fe6c, lines 114, 117, 143 |
| SNES | Super Scope O[26:25] = 1 Joy1; Super Scope Btn O[27] = 0 Joy; Gun Type o[34] = 0 Super Scope | 4 A (SS Fire): fire, 5 B (Cursor): front left, 6 X (Turbo): rear left, 7 Y (Pause): rear right, 11 Start: front right | Gun Type: Super Scope / Justifier | `SNES.sv` @ 3ac236a, lines 192, 193, 195, 211 |
| Genesis | Swap Joysticks O[4] = 1; Gun Control o[41:40] = 1 Joy1; Gun Fire o[42] = 0 Joy | 4 A: fire, 5 B: front left, 6 C: rear left, 7 Start: front right, 8 Mode: rear right | (the core picks Menacer or Justifier per cartridge) | `Genesis.sv` @ adc0c42, lines 287, 295, 296, 313 |
| MegaDrive | Swap Joysticks O[4] = 1; Gun Control O[41:40] = 1; Gun Fire O[42] = 0 | as Genesis | (per cartridge) | `MegaDrive.sv` @ 8f2716f, lines 115, 124, 125, 133 |
| MegaCD | Swap Joysticks O[4] = 1; Gun Control o[41:40] = 1; Gun Fire o[42] = 0; Gun Type o[45] = 0 Justifier | as Genesis | Gun Type: Justifier | `MegaCD.sv` @ a3a3da8, lines 212, 219, 220, 222, 238 |
| SMS | Swap Joysticks O[1] = 0; Gun Control O[19:18] = 1 Joy1; Gun Fire O[20] = 0; Gun Port O[21] = 0 Port1 | 4 Fire 1: fire, 5 Fire 2: front left, 6 Pause: front right | | `SMS.sv` @ bb77fbd, lines 247, 254-256, 270 |
| Atari7800 | Swap Joysticks O[7] = 0; Port1 Input o[41:38] = 3 Lightgun; Gun Control o[33:32] = 0 Joy1; Gun Fire o[34] = 0 Joy | 4 Fire1: fire, 6 Pause: rear left, 7 Select: rear right, 8 Reset(Start): front right (Fire2 also fires: unmapped) | | `Atari7800.sv` @ 0dc8ad2, lines 125, 127, 136, 137, 160 |
| PSX, PSX_DualSDRAM | Pad1 O[48:45] = 4 GunCon; Pad2 O[52:49] = 4 GunCon | 4 Triangle: front right, 5 O (Gun Fire): fire, 6 X (Gun B): rear left, 8 Select: rear right, 9 Start (Gun A): front left (the board's) | Pad1, Pad2: GunCon / Justifier | `PSX.sv` @ 4708b47, lines 225, 226, 299 |
| Saturn, Saturn_DS | Pad 1 O[18:15] = 1 Virt LGun; Pad 2 O[45:42] = 1; LGun P1/P2 XY Ctrl O[46], O[57] = 0 Joy; Buttons O[47], O[58] = 0 Joy | 4 A: fire, 5 B (reload): front left, 6 C: rear left, 7 Start: front right | | `Saturn.sv` @ 964714a, lines 187, 189, 190, 194, 196, 197, 213 |

InputTest has no gun option: it gets the menu map only (Main then
guesses its core map from it).

Choices made where the sources disagree or say nothing (to check on the
board): Swap Joysticks Yes on Genesis, MegaDrive and MegaCD as
MrLightgun's README says for all three (his MegaDrive and MegaCD `.CFG`
files leave it off; with it, the gun's buttons do not also act as the
port 1 pad, and a pad as player 2 drives port 1); MegaCD's Justifier
(his README: "Justifier works so much better than Menacer"; his `.CFG`
had the Menacer); Pad2 set to the gun on PSX and Saturn for a second gun
(his PSX `.CFG` had Pad2 off; the board's Time Crisis setup had it on);
the side buttons follow one rule (fire on the trigger, Start on the
front right, the core's other gun buttons on the side buttons) where
MrLightgun's files used his driver's own button numbering.

Not handled (Main's options that change the map names): `_m` maps
(controllers with a mode switch) and `controller_unique_mapping` in
`MiSTer.ini` (a hash added to the id).

Lessons from the board (2026-11-23): the first gun pressed after a core
loads becomes player 1 (use the gun's d-pad first, or choose the order:
"The guns' players" below); a gun unplugged keeps
its player slot until "Reset player assignment" in Main's menu; Main's
F10 calibration mixes every gun's positions (calibrate one gun at a
time).

Tests (`mister::light_gun`, `launcher`): the Sinden's codes in joystick
mode (the gun manager's table); every core's three files on a
fake `/media/fat` under both settings names (the `.CFG` bytes computed by
hand from the `CONF_STR` lines, the fire bit of each core for a Sinden
and a GunCon 2), the board's menu and PSX maps, the GunCon 2's, GunCon
3's, X-Gunner's and Retro Shooter's maps, maps only for the guns whose
codes are known (and none of them with an id Main adds `UNIQ` to),
several kinds of guns under one setname, files already there (and a
symbolic link) never replaced, a core without gun data, the setnames,
the setname and peripheral in the MGL (a game's own option wins), a
whole Sinden launch and a whole GunCon 2 + GUN4IR launch writing their
MGL and files while a plain launch writes nothing, a Sinden and another
gun taking the Sinden build, a core without a gun option left alone;
`mame_names` (the `<gun type>` lookup, the bundled file's Justifier
games), `gun_manager` (`main_guns`), `file_data` (the launch choice for
a Sinden, a GunCon 2, and nothing for a gun Main has no quirk for).

Cost: nothing when no gun is plugged or the game is no light gun game;
for a light gun launch, one `uevent` read per gun, one `lstat` per file
and, the first time only, the writes (128 bytes per map, 16 per
`.CFG`). The `<gun type>` entries add a dozen strings to the parsed
`gamesdb.xml`.

### The guns' players

Main gives a device its player at its first button after the core
loaded, in that order, unless `MiSTer.ini` names a player's controller:
`PLAYER_1_CONTROLLER` to `PLAYER_6_CONTROLLER`, a text looked for in the
device's id, its sysfs path or its map name (`input_cb`,
`cfg.player_controller`)[^main-input]. Main parses the file as the core
starts, with the section of the core's set name, and a light gun launch
has its own (`PSX-Sinden`, `PSX-Gun`).

With an order chosen in LIGHTGUNS (GUN #1 to GUN #4, the
[input notes](batocera-input.md)), `system::gun_players` writes it there
before `load_core`:

```ini
[PSX-Sinden]
PLAYER_1_CONTROLLER=/1-1.3/
PLAYER_2_CONTROLLER=/1-1.2/
```

* A gun is named by its USB port (the folder of its device in its sysfs
  path), so two guns with the same USB ids are told apart. The ports are
  read at each launch: a gun moved to another port, or a gun alone, is
  numbered again.
* Only that section changes, in the INI Main reads (the alternative one
  when selected), through the INI editor (comments kept, `MiSTer.ini.bak`
  written), and only when the guns or the order differ from the core's
  last launch. A section where the user named a controller any other way
  is left alone and logged. A failure is logged and the launch goes on.
* Every gun back to AUTO: the lines are removed from every `-Sinden` and
  `-Gun` section, and Main gives the players as before. AUTO is the
  default: nothing is read or written.
* A pad may share player 1 with GUN #1 when it was pressed first: Main
  forces the gun's number without looking at the others.
* Not covered: a game started without MiSTerStation's MGL (its set name
  is the core's), and the Sinden driver's own numbering
  ([Sinden notes](sinden.md), "Open questions").

To check on the board: from Main's sources and unit tests only.

### The Sinden's mode

MiSTerStation supports the Sinden's **joystick mode only** (the owner's
decision of 2026-11-26): its driver is started with `--set Joystick=1`,
which forces the mode for both players over the user's file
([Sinden notes](sinden.md)), and a Sinden's maps are always the
joystick mode's (`light_gun::SINDEN`, the same codes as the gun
manager's `light_guns::SINDEN_JOYSTICK_BUTTONS`, checked by a test),
with Main_MiSTer's menu map's roles (rear left back, front right Start).
The button table is Sinden's default `JoystickModeButton*`: custom
button keys are not supported, MiSTerStation never writes a `Button*` or
`JoystickModeButton*` key.

Why not the mouse and keyboard mode: Main_MiSTer (`input.cpp` @
`ac2e102`)[^main-gun] cannot use the gun in that mode whatever its maps:
a `QUIRK_LIGHTGUN` device's mouse buttons go to the PS/2 mouse before
any map (line 2867), its keyboard keys (codes under 256) to the keyboard
(2880, 3224), a device gets a player only by a button of code 256 or
more found in its menu map (3066-3086), and its aim reaches a core only
as the analog of a device with a player (`joy_analog`, 2259-2264, from
3624-3631). The mouse-mode layout, its switch and the launch warning are
gone with it.

* **Two Sindens**: both in joystick mode; two guns with the same USB ids
  share Main's files.
* Main's gun calibration (`<setname>_gun_cal_<vid>_<pid>_v2.cfg`, F10)
  is left to the user: its Sinden default (0 to 65535 on both axes,
  `input.cpp` 5397-5401) is the joystick mode's range.

To check on hardware with the Sinden (MiSTer, the driver installed by
the updater, a Sinden build installed, `--debug`; delete
`config/inputs/input_16c0_*`, `config/inputs/*-Sinden_input_16c0_*` and
`config/*-Sinden.CFG` first, or the files already there are kept):

* the log says `Sinden driver: started /media/fat/misterstation/sinden-driver`
  and `Sinden gun 1: joystick mode` at the plug, even with
  `<add key="Joystick" value="0" />` in `sinden.config`;
* launch a light gun game (Time Crisis on PSX): `MiSTer: light gun:
  wrote` the menu map, the core map and the `.CFG`; in the core the
  trigger fires where the gun aims, front right is Start, the d-pad
  moves, rear right + front right opens the OSD;
* the driver keeps running during the game (`ps`), and stops (`ps`: no
  `sinden-driver`, no zombie) when the gun is unplugged back in the menu.

## Leaving a core with the pad

Batocera ends the running game with HOTKEY + START. MiSTerStation cannot
do it, and gives the user Main's OSD by a combo instead. Decided by the
owner on 2026-11-25; the research behind it:

* **Batocera's combos**: `hotkeys.keys` binds `["hotkey", "start"]` to
  `KEY_EXIT` (exit the emulator), `["hotkey", "b"]` to `KEY_MENU` (the
  emulator's menu: RetroArch's), `["hotkey", "a"]` to the control center,
  `x` and `y` to the state load and save[^bato-hotkeys]. `evmapy` fires an
  action with several triggers (mode `all`) on the press that completes
  the set, whatever the order, with no hold; releasing the hotkey before
  the second button arms nothing. The pad's `hotkey` input is the
  `es_input.cfg` one; when it shares its code with another input
  (Select as hotkey: the ES configuration's question), the second name is
  an alias of the first, and a trigger that names one code twice is
  dropped[^bato-evmapy][^evmapy-source]. A gun's only default action is
  `left + right + middle` held 2 s.
* **Why the exit cannot be done**: Main grabs every input device while a
  core runs. `input_switch(1)` (`video_fb_enable(0)`, `video.cpp:3628-3647`)
  and the initial `grabbed = 1` (`input.cpp:1589`) put `EVIOCGRAB` on every
  `/dev/input/event*` Main opened (`input.cpp:5478`, `:6414-6431`);
  `input_switch(-1)` keeps it while the OSD is visible
  (`user_io.cpp:3977`); only the menu core with the Linux framebuffer
  shown ungrabs (`input_switch(0)`, `fpga_io.cpp:625`)[^main-input]
  [^main-video]. A grab is exclusive: the other readers of the node get
  nothing, `EVIOCSMASK` or not. Checked on a uinput device: with no grab
  two readers each got both events; with one reader grabbing, the other
  got none. MiSTerStation's own `grabbed_by_other` probe relies on the
  same exclusivity. A watcher on the pads and guns would see no press,
  and there is no other node to read them from (the joystick node is
  blocked the same way; hidraw needs each device's report layout and
  wakes for every report). Only Main sees the presses. Reading them
  through a proxy (grab each device, re-inject through uinput) was
  rejected: it doubles every event of a gun's ABS stream through the
  800 MHz cores and changes the device Main sees.
* **The decision**: no exit watcher, no change to Main, the OSD is not
  the exit. A pad or a gun opens Main's OSD by a combo set in its menu
  map; to leave the game, the user opens the OSD and goes to System,
  Reboot (short press).
* **A pad**: ES configuration saved in MiSTerStation's input screen (or
  Main's map) already gets it: `OsdChoice::HotkeyCombo` puts the OSD on
  hotkey + Start when the hotkey is Select (the conversion is unchanged,
  [input mapping notes](mister-system-input.md)).
* **A gun**: a Sinden's map has no hotkey nor guide button, and Main's
  menu map for it, `config/inputs/input_<vid>_<pid>_v3.map`, has entries
  21 and 22 (`SYS_BTN_OSD_1`, `SYS_BTN_OSD_2`) at 0, so nothing opens the
  OSD and with only a gun plugged the user could not leave a core. Every
  light gun launch (`Launcher::prepare_to`, after `write_missing`)
  calls `light_gun::fill_osd`: for each gun of a known layout whose map
  is a whole regular file with **both** entries at 0 and a Select and a
  Start (each a single code, not the same), it writes those two entries
  with the conversion's own rule for a device without hotkey and guide
  button (`osd::no_hotkey_osd`, shared with `convert`): Select + Start,
  the gun's own codes from the same map (the Sinden's `0x125` + `0x123`).
  Nothing else changes (the file is the same bytes; tested byte for
  byte); the write is atomic (temporary file renamed); a map with either
  entry set (the user's button, a combo, a hold OSD), a symbolic link, a
  short or long file, or a map without Select or Start (the X-Gunner's
  and Retro Shooter's keyboard keys) is never touched. The log line:
  `MiSTer: light gun: wrote the OSD combo of <file>: SELECT + START
  (0x125 + 0x123)`. A new map written by the same launch gets the combo at
  once. Cost: one `lstat` and one 128-byte read per gun and launch, a
  write once.
* **When it takes effect**: before the launch's `load_core`, so for that
  launch. `load_core` makes Main `app_restart` (`fpga_io.cpp:620-647`:
  `input_switch(0)`, fork, `setsid`, `execl` of a new Main), and the new
  Main opens every `/dev/input/event*` with its state zeroed
  (`input.cpp:5106`); it reads a device's system map into `mmap` at the
  device's first event after that (`input_cb`: `has_mmap`, `input.cpp:
  2900-2950`), and the OSD combo (`osd_combo_event`, `input.cpp:2764-2799`)
  uses `mmap[SYS_BTN_OSD_1/2]`: opening the OSD takes both buttons held
  together, either order. The press of Select or Start that is also a
  core button reaches the core too. Not checked on the board yet.

## Other light guns

Every gun Main_MiSTer gives a light gun quirk is set up the same way on
the official core (`launcher::prepare_light_gun`,
`light_gun::gun_setname`), never on a Sinden build (only a Sinden needs
its border):

* **Its own settings**: `<setname same_dir="1"><Core>-Gun</setname>`
  (`PSX-Gun`), for a core of the table above only (a core without a gun
  option keeps its plain MGL: a light gun game of 3DO, Amstrad, Atari800
  / 5200, C64, ColecoVision, MSX, X68000 or TurboGrafx16, whose official
  cores have no gun option, checked on 2026-11-24 in their MiSTer-devel
  sources). One name for every non-Sinden gun of a core: the official
  core's settings never change, the gun options are the same for every
  gun (below), and the maps are per gun already (their file names carry
  the gun's ids), so a GunCon 2 and a GUN4IR share `PSX-Gun` without a
  conflict; a name per family would split the `.CFG` for nothing and
  could not serve two kinds of guns in one MGL. `-Gun` parallels
  `-Sinden` and fits Main's 32-character core name.
* **Its options**: the Sinden table's (Gun Control Joy1, Gun Fire Joy or
  each core's equivalent, the peripheral per game). Main gives every gun
  it recognises the `lightgun` flag, which makes its `ABS_X` / `ABS_Y`
  the player's joystick analog[^main-gun] (`input.cpp` lines 3624-3631),
  never the mouse; its buttons go through the joystick map, a
  `QUIRK_LIGHTGUN_MOUSE` gun's mouse buttons included (line 2867). So
  "Joy1" and "Joy" are right for every quirk.
* **Its maps**: only for a gun whose codes, as Main receives them on
  MiSTer Linux, are in the sources; the others get the options and the
  user defines their buttons once in Main's menu (Main's maps are then
  the user's, never replaced).
* **Mixed guns**: a Sinden with its build installed takes the build for
  every gun (the official core plus the border, under `<Core>-Sinden`,
  every gun's maps written there); without the build, the other guns
  take `<Core>-Gun` (the Sinden's maps are written too: its buttons work,
  it cannot aim without the border); a Sinden alone without its build
  keeps the plain MGL, as before. The first gun pressed after the core
  loads is player 1, as on the board.

| Gun | Main quirk (`input.cpp` @ ac2e102) | How Main delivers it | Codes (source) | Maps |
|---|---|---|---|---|
| Sinden | `QUIRK_LIGHTGUN` (5389-5403) | aim: joystick analog; buttons: joystick (joystick mode, the only one MiSTerStation supports: see "The Sinden's mode") | button `N` = `0x11f + N` (board, 2026-11-23) | joystick mode |
| GunCon 2 | `QUIRK_LIGHTGUN_CRT` (5299-5309: aim held 50 ms off screen, 5966-6018) | aim: joystick analog; buttons: joystick | MiSTer Linux `hid-guncon2.c`[^kernel-guncon2] 116-121: trigger `BTN_X`, A `BTN_A`, B `BTN_B`, C `BTN_Y` (unused), Start `BTN_START`, Select `BTN_SELECT`; d-pad `ABS_HAT0X/Y` (-1..1, 98-113), which Main turns into keys `KEY_EMU + (code << 1) - 1 + edge` (`input.cpp` 6038-6078, `KEY_EMU` = `KEY_MAX + 1`, `input.h`:120): left `0x320`, right `0x321`, up `0x322`, down `0x323` | yes |
| GunCon 3 | `QUIRK_LIGHTGUN` (5311-5321) | aim: joystick analog; buttons: joystick | `hid-guncon3.c`[^kernel-guncon3] 85-91, 214-233: trigger `BTN_A`, A1 `BTN_B`, A2 `BTN_X` (unused), B1 `BTN_Y`, B2 `BTN_START` (unused), C1 `BTN_SELECT` (Select), C2 `BTN_THUMBL` (Start: C1/C2 named Select/Start as in Batocera's `guncon3-add`); stick B as `BTN_TRIGGER_HAPPY1`-`4`: right, left, high Y (down), low Y (up, as `guncon3-add` maps the hat) | yes |
| X-Gunner | `QUIRK_LIGHTGUN_MOUSE` (5323-5333) | aim: joystick analog; mouse buttons: joystick (2867), the trigger alone assigns a player (3066); keys: Main's keyboard | trigger `BTN_LEFT` (`BTN_MOUSE`), `BTN_MIDDLE` (Batocera's `xgunner-lightguns-add`: the raw node's `btn:middle`); Start, Select, d-pad are keys (`1`, `5`, `w a s d`) | yes (trigger and A) |
| Retro Shooter | `QUIRK_LIGHTGUN_MOUSE` (5377-5387) | as X-Gunner | trigger `BTN_LEFT`, reload `BTN_RIGHT`, stick button `BTN_MIDDLE` (Batocera's `retroshooter-guns-add` 46-51); the others are keys | yes (trigger, A reload, B) |
| GUN4IR | `QUIRK_LIGHTGUN` (5335-5345) | aim: joystick analog; buttons: depend on the firmware's mode (mouse buttons would go to the PS/2 mouse, 2867) | not in the sources (closed firmware; Batocera's comments describe its mouse/keyboard mode) | no |
| OpenFIRE | `QUIRK_LIGHTGUN` (5347-5363, its gamepad node) | aim: joystick analog; buttons: its gamepad | the firmware's gamepad report: not determined here | no |
| Blamcon | `QUIRK_LIGHTGUN` (5365-5375) | as GUN4IR | not in the sources | no |
| GunCon via RetroZord / Reflex Adapt | `QUIRK_LIGHTGUN` (5286-5297) | aim: joystick analog; buttons: the adapter's gamepad | the adapters' firmware: not in the sources; Main also adds `UNIQ` to their id (5446-5455) | no |

The `.CFG` is written for every gun of the table, maps or not. Main's
id of the mapped guns is `<vid>_<pid>` (none of their ids is one Main
adds `UNIQ` to, lines 5446-5465, checked by a test).

Not set up (Main has no light gun quirk for them): the AimTrak (Main's
`lightgun` flag only, 5280-5284: aim as joystick analog, trigger as the
PS/2 mouse; `input_has_lightgun` does not count it), the Wiimote
(`QUIRK_WIIMOTE`, a light gun only once its user toggles it in Main),
and the guns Main does not know (AE lightgun, DolphinBar, Fusion,
OneHit, Samco).

To check on hardware (no such gun to test with): the GunCon 3's C1/C2
and stick-B directions, and whether GUN4IR, OpenFIRE and Blamcon guns
fire through the joystick (Gun Fire Joy) in the mode their makers
recommend for MiSTer.

# Neo Geo ROM sets

The NeoGeo core loads three kinds of game: a `.neo` file, a zipped MAME
style set (`mslug.zip`) and a set folder in the Darksoft layout
(`mslug/` holding `prom`, `crom0`...)[^neogeo-core]. MiSTerStation lists
the three, as Main_MiSTer's file browser does. The system opts in with
`romsets="1"` on the `<slot>` that loads them (the shipped `neogeo`
system's `.neo` slot, `f` index 1: the core's `FS1,*,Load ROM set`).

## What Main does

* **Listing** (`ScanDirectory` with `SCANO_NEOGEO`[^main-file-io],
  `neogeo_scan_xml` and `neogeo_get_altname`[^main-neogeo]): the browser
  shows `.neo` files and folders only, a zip counting as a folder. The
  folder's catalogue is its own `romsets.xml`, else the one in the core's
  home folder (`HomeDir()`, the first `games/NEOGEO` in Main's storage
  order); at most 1000 `<romset>` entries are kept. A zip or folder
  whose name (the zip's without `.zip`) is one of an entry's names is a
  game: `name="burningfh,brningfh"` lists several, matched without case,
  the first entry in file order winning. Its title is the entry's
  `altname`, `altname (brningfh)` when found by a later name, "No name"
  without one; an entry with a `hide` attribute is not listed at all.
  Before the catalogue, a folder holding its own `romset.xml` (one entry)
  is a game titled by that entry's `altname`, else its `name`. Anything
  else is a folder to enter (a zip is browsed like one).
* **Loading** (`neogeo_romset_tx`[^main-neogeo], called for the file
  item of an MGL as for the browser's choice[^main-menu]): a `.neo` is
  loaded from its header; a set's file list comes from
  `<root>/<path>/romset.xml`, else the catalogue beside the set, else the
  home one; it is checked (each listed file must exist, in the zip or
  the folder) unless the folder holds `crom0` and `prom` (a Darksoft
  set). Main prefixes the storage root to the set's path for
  `romset.xml`, so an absolute MGL path never finds it; the catalogue
  lookups work with either form.
* **BIOS**: `neogeo.zip` is not a set; the system ROMs are read from the
  home folder (`uni-bios.rom`, `sp-s2.sp1`/`neo-epo.sp1`, `000-lo.lo`,
  `sfix.sfix`).

## What MiSTerStation does

* **Listing** (`romsets::Scan`, `SystemData::populate_folder_from`):
  the same rules, from the folder listing ES's scan reads anyway. A zip
  or folder the catalogue names is a game (a folder set is never
  entered); a hidden set is not listed; a sub-folder whose listing holds
  a `romset.xml` naming it is a game, its content not scanned. The home
  folder is the first of the system's folders that exists, in Main's
  order (`SystemEnvironmentData::roots`, else `<path>`). `.neo` files
  and the rest of ES's rules are unchanged; a BIOS or device set is left
  out as ES leaves out its zip (`isArcadeAsset`).
* **Names**: the catalogue's title is the game's default name, the
  gamelist's name replaces it (ES's rule for the display name); not
  saved unless the entry is written for another change. Without an
  `altname`, the file's ES name (MAME names for the `neogeo` platform)
  instead of Main's "No name". `.neo` files keep ES's name (Main reads
  each one's header to title it: a file read per game).
* **Gamelist**: entries bind by path (`./mslug.zip`, `./mslug`); a set
  the scan listed passes the extension check (a game the scan made always
  did); with `ParseGamelistOnly` (no scan), a zip or a name without
  extension of such a system is trusted like the rest of the gamelist.
* **Launch** (`plan_with`, `unpack::launch_path`): a set goes through the
  `romsets="1"` slot (`MisterSpec::select_slot`'s last fallback), the zip
  itself (it is not opened for a member); a folder holding a
  `romset.xml` is written relative to the core's home folder
  (`PathStyle::HomeRelative`, one `stat` at launch), the only form in
  which Main finds that file. Nothing is ever unpacked (`may_unpack`).

## Costs and limits

* Free when unused: no system other than one with `romsets="1"` reads
  anything; that system reads a catalogue only when a folder holds a zip
  or a folder that is not a game by its extension, once per folder (the
  home catalogue once per scan), and drops it after the scan. The
  shipped catalogue (283 sets, 41 KB)[^neogeo-romsets] is parsed in a
  transient DOM and kept as its names and titles (about 20 KB,
  estimated from the entries' sizes) during the scan. No `stat`
  is added: `romsets.xml` and `romset.xml` are seen in the listing of
  the folder that holds them, which the scan reads anyway.
* Not reproduced: a zip the catalogue does not name is not listed
  (zips are not browsed as folders, see [zipped games](mister-unpack.md)),
  unless SHOW MULTI-GAME ZIPS AS FOLDERS is on: its `.neo` games are
  then listed through the zip, a named zip never opened (see
  [Degauss's library features](degauss-library-features.md));
  a set the catalogue names is titled by it even when its folder holds a
  `romset.xml` (Main's title; telling would cost a `stat` per set; the
  launch still reads the `romset.xml`, see above); a zip holding a
  `romset.xml` is not a set.
* Existing installations keep an `es_systems.cfg` they edited, or one
  installed before releases recorded its SHA-256 (`install.sh` writes the
  new one as `es_systems.cfg.new`); an unedited one is replaced: ROM sets are
  listed once `romsets="1"` is on the `neogeo` slot there.

## Tests

`romsets::tests` (catalogue rules, Main's 1000 entries, `romset.xml`
titles, which catalogue a folder uses, the home folder in Main's order,
nothing read before a lookup), `system_data::tests::neogeo_rom_sets_*`
(the scan, names, gamelist, hidden, BIOS, own catalogues, set folders;
a system without the attribute; `ParseGamelistOnly`) and
`launcher::tests::neogeo_romsets_go_through_the_romset_slot` (the MGLs).

# Neo Geo: console (AES) and arcade (MVS)

The owner's decision of 2026-12-15: besides `neogeo`, the shipped
`es_systems.cfg` has a real "SNK Neo Geo MVS" system (`neogeomvs`) that
starts the games in the core's arcade mode. Degauss's MVS system is a
second entry of the same games that starts them like the first; this one
changes the mode.

## What the core and Main do

* The NeoGeo core's OSD has `O1,System Type,Console(AES),Arcade(MVS);`
  (status bit 1)[^neogeo-sv]. Main reads that bit when it loads a game
  (`neogeo_romset_tx`[^main-neogeo], the same function for a `.neo`, a
  zipped set and a set folder): `system_mvs` picks the BIOS of the core's
  home folder, `sp-s2.sp1` (MVS) or `neo-epo.sp1` (AES). When the home
  folder holds `uni-bios.rom` and the core's BIOS option selects UniBIOS
  (`!(mask & 0x8000)`), Main loads UniBIOS for both modes instead, and
  the mode UniBIOS shows is the one set in UniBIOS's own menu, whatever
  the system.
* An MGL's `<option name value [page] [default="1"]>` (Main's commit
  e8e915a of 2026-10-19, first released in MiSTer_20261203)[^main-mra-loader]:
  `mgl_apply_options` runs in `user_io_init`, right after the core's
  saved settings (`NEOGEO.CFG`) are read and before the MGL's file items
  are loaded[^main-user-io]; it sets the status bits of the option whose
  label matches (case and outer spaces ignored) to the choice whose label
  matches. The game's file is loaded later by the MGL sequence, so
  `neogeo_romset_tx` sees the bit set, for a `.neo` as for a set.
* Main writes the settings back only from its OSD (Save settings, F1 on
  the menu core)[^main-menu]: an MGL option is never saved. Saving
  settings from the OSD while an MVS game runs saves the MVS mode as the
  core's default, which only matters for games started without an MGL.
* A Main older than the option support parses the MGL and ignores the
  `<option>` element: the game starts in the saved mode.

## What MiSTerStation does

* `resources/mister/es_systems.cfg`: `neogeo` gets
  `<option name="System Type" value="Console(AES)"/>`; `neogeomvs` is the
  same system (folder `NEOGEO`, `.neo` slot with `romsets="1"`, the
  catalogue, the core `_Console/NeoGeo`) with
  `<option name="System Type" value="Arcade(MVS)"/>`. Every launch of
  each system writes its option in the MGL (`MisterSpec::plan`, as any
  `<option>` of a `<mister>` element); a game's own option choice
  (Batocera's per-game options, `custom_features::mister_options`)
  replaces it. Nothing is written to `NEOGEO.CFG`.
* Listing: both systems scan the same folder and list the same `.neo`
  files and ROM sets, titled by the catalogue (a scan each, as for any
  two systems on one folder). They read the folder's `gamelist.xml`
  (Batocera's order, `<path>/gamelist.xml` first): one gamelist for both.
  With no gamelist in the folder and one in
  `~/.emulationstation/gamelists/neogeo/`, the MVS system has none of its
  own until one is written next to the games (which `neogeo` then reads
  too).
* Theme and scraping: `<platform>neogeo</platform>` (ScreenScraper 142,
  the same games and media as the Neo Geo) and `<theme>neogeo</theme>`:
  ES and Batocera have no theme fallback (`getThemePath` looks up the
  `<theme>` folder, else the set's default `theme.xml`), RetroPie themes
  have no `neogeomvs` folder and Batocera themes draw `${system.theme}`
  art, so the theme folder `neogeo` is what gives the MVS system the Neo
  Geo's art in every theme. The two systems differ by their full names
  ("SNK Neo Geo", "SNK Neo Geo MVS"); a theme showing only logos shows
  the same logo twice.
* An older Main: before a launch, when the game's system sets options at
  every launch (its `<option>`s without `default="1"`) and the installed
  Main is older than 20261203 (`launcher::options_ignored_by_main` with
  `launcher::installed_main_version`: the `$VER:` date of
  `/media/fat/MiSTer`, read by `system::info::main_version` for the
  information page and cached while the file is unchanged), the launch
  asks first, as Batocera's `checkLaunchOptions` does for a missing BIOS:
  "WARNING: MAIN_MISTER IS TOO OLD TO SET THIS SYSTEM'S CORE OPTIONS...",
  the options it would ignore (`System Type: Arcade(MVS)`), "UPDATE
  MAIN_MISTER (SYSTEM SETTINGS > UPDATES) TO VERSION 20261203 OR NEWER.",
  then YES launches anyway, NO cancels. Both Neo Geo systems ask (an AES
  launch would also start in the saved mode). A version that is not a
  `yymmdd` date (a custom build) is trusted; an unstable build dated
  between the commit and the release that has the support also asks
  (YES launches it as usual).

## Costs

* Nothing for the other systems: the option check reads Main's version
  only for a system with such options, at the launch. The first such
  launch reads `/media/fat/MiSTer` up to its `$VER:` marker (the
  information page's read, at most 1.5 MB in 64 KiB blocks, some 30 to
  60 ms on the SD card, estimated), later ones one `stat`.
* The MVS system costs a second scan of the Neo Geo folder at start (one
  listing and the catalogue, about 20 KB while the scan runs) and its
  games' `FileData`s, as any system.

## Tests

`launcher::tests::neogeo_systems_set_the_system_type_at_every_launch`
(the byte-exact MGLs of both shipped systems for a zipped set, a set
folder, a set folder with its `romset.xml` and a `.neo`; a game's own
option winning), `launcher::tests::an_old_main_ignores_the_system_options`
(the version rule, defaults, direct launches),
`system_data::tests::neogeo_mvs_shares_the_neogeo_folder` (both systems
list the same games and titles, one gamelist, their options),
`view_controller::tests::ignored_mister_options_are_named` (the
warning's text) and `spec::tests::shipped_es_systems_cfg_is_valid`.

## Board test

DE10-Nano, 2026-12-15: Main updated from 261010 to MiSTer_20261203
(Distribution's `MiSTer`, MD5 checked, the old one kept as
`.MiSTer.old`), NeoGeo core `NeoGeo_20260603`, the menu core
`ng-fix1`, a scratch home with gamelist saving off, the BIOS files
(`000-lo.lo`, `sfix.sfix`, `sp-s2.sp1`, `neo-epo.sp1`) and six FBNeo
sets (`bjourney`, `garou`, `kof98`, `mslug`, `mslugx`, `nam1975`
zips) in `games/NEOGEO`, next to the shipped Darksoft `romsets.xml`.
The TV was not visible to the webcam that day; Main's own log (its
`printf`s, which go to `/dev/null` without `DEBUG` in `MiSTer.ini`, sent
to a file by a preloaded shim for the test) gives the evidence:

* Both systems list the six sets titled by the catalogue (the
  `game-start` event's name: "Blue's Journey", "Garou: Mark of the
  Wolves", "King of Fighters '98, The: The Slugfest", "Metal Slug X:
  Super Vehicle-001" before "Metal Slug: Super Vehicle-001",
  "NAM-1975": the list is sorted by those titles).
* Every launch from `neogeo` logged `MGL option: System Type =
  Console(AES) (O1, 0)`, `System MVS: 0` and loaded `neo-epo.sp1`;
  every launch from `neogeomvs` `System Type = Arcade(MVS) (O1, 1)`,
  `System MVS: 1` and `sp-s2.sp1` (bjourney, garou, mslugx in AES;
  bjourney, garou, kof98, mslug, nam1975 in MVS), for zipped sets. The
  screen hand-over, the keyboard and the return from the core worked
  after each of the 14 launches with the new Main.
* The six zips in `games/NEOGEO` do not start a game: the shipped
  catalogue is Darksoft's, its entries have no `<file>` list, so Main
  looks for Darksoft names in the zip (`prom`, `crom0`, `srom`...),
  finds none and loads only the BIOS. MAME/FBNeo zips need a catalogue
  with their file lists (`gog-romsets.xml` has one for `mslug`, none for
  the five others). With such a catalogue in a scratch folder (the GOG
  entry for `mslug`, MAME's layouts for `bjourney` and `nam1975`), the
  three sets loaded their 9 to 13 files in each mode, with the same
  option, `System MVS` and BIOS lines. `garou` (CMC 1, SMA 2 in the
  catalogue: encrypted sprites and program) and `kof98` (encrypted
  program in MAME's set) were not tried with a file list.
* Main 261010 put back for one test: launching from either system
  showed the warning and logged `MiSTer: Main_MiSTer 261010 ignores the
  options of "neogeomvs"`; YES launched, and Main wrote no `MGL option`
  line and started the MVS system's game with `System MVS: 0`
  (`neo-epo.sp1`): the case the warning is for.
* Nothing was written to `config/NEOGEO.CFG`.

# The system catalogue

`resources/mister/es_systems.cfg` has 195 systems (2026-12-25): every
core of the official distribution and of Update_All's databases with a
game library, and the libraries Degauss knows. The diff, the systems
added and corrected, what is left out and why, the platform names and
the costs are in [MiSTer system libraries](../research/mister-system-libraries.md).

* **MGL parameters.** Main matches `<file type index>` against the
  core's `CONF_STR` digit (none is 0); the last matching entry wins. An
  index matching nothing fell back to the menu's first entry until Main
  20261203, which loads nothing (cdae0f9 sets the "not found" value it
  tests): the core starts, on its empty screen. Every slot therefore uses
  the exact digit since catalogue revision 2 (NES, SNES, GBA, 32X, Lynx,
  Jaguar, Atari 5200, Channel F, Arcadia, Astrocade, VC 4000, Game & Watch
  and Adam cartridges relied on the fallback), which every Main accepts.
  `spec::CORRECTED_SLOTS` reads the slots of the earlier catalogues as the
  right ones: an installed `es_systems.cfg` is the user's and is kept.
* **Checked on the board** (2026-12-24, Main 20261203): the menus of the
  installed cores, as Main holds them in memory, for the corrected systems
  and the cores without public sources; an NES game loaded (Main's
  screenshot) with index 0, not with 1.
  A NES save state loaded through `/runningGame/savestates/load`: the game
  started again and showed the text changed in the state's file.
* **ColecoVision cartridges run in the Adam core** (owner's decision,
  2026-12-24). The ColecoVision core has two entries without a digit
  (`F,COLBINROM` and `F,SG`) and the last one wins: with Main 20261203 no
  index reaches the first. `_Computer/ColecoAdam` has the console's BIOS
  built in and one `F,` entry (index 0). Tried on the board: Pitstop in
  the core's default "Computer" mode, Antarctic Adventure and Tarzan in
  "Console". No option is set: the ColecoVision core, which keeps the
  `.sg` games, would show an error for one it does not have. The slots of
  earlier files are redirected as they are read, so the Adam core must be
  installed.
* **Revision 3** (2026-12-25): the PC/AT 286, more disk extensions of the
  Lisa, the IIGS and the N-Gage, the renamed Power Macintosh 7300 core.
  A Lisa or IIGS disk image is mounted in the drive its content asks for
  (`mister::disk_layout`, at the launch: one `stat` and one read of 84
  bytes), see [Degauss 1.3.5 and 1.3.6](../research/mister-system-libraries.md#degauss-135-and-136).
  Not tried on the board.
* **Corrections** (bugs: a file loaded into the wrong slot): the PC-FX
  CD in `S0` (`S2` is the FX-BMP card), the Mac Plus floppies in `S2`
  (`F1` is the ROM loader), the CD32 drive at Minimig index 4 (index 1
  is floppy DF1), the Neo Geo Pocket systems on the official `NGPC`
  core (`games/NGPC`, jotego's builds as `<core>`s).
* **Platforms.** Every system's platform is known
  (`platform_id::MISTERSTATION_NAMES` for the machines ES and Batocera
  do not name, `cdimono1` and `sv328` as aliases), so no system logs
  "Unknown platform" at start.
* **Tests.** `spec::tests::shipped_es_systems_cfg_is_valid`: the
  shipped file passes `catalogue::validate` (one-digit indices, delays
  of 1 to 3 seconds, cores under the distributions' folders, known
  platforms, games folder first in `folder=`, no extension claimed
  twice, every extension plans, the archive systems; the check a
  downloaded catalogue passes too) and holds the expected systems,
  `shipped_zips_are_listed_by_one_system_per_folder` (shared folders),
  `system_info` (a `systems.tsv` row for every system),
  `platform_id::tests::batocera_names` (MiSTerStation's names sorted,
  not shadowing ES's or Batocera's, round-tripping), ScreenScraper's
  ids.

## Catalogue updates without a release

The owner's decision of 2026-12-18 (decision 5 of
[MiSTer system libraries](../research/mister-system-libraries.md)):
the catalogue is updated without a MiSTerStation release, on the user's
request only. Code: `mister::catalogue` (the format, the choice at
load, `validate`), `system::update::systems_catalogue` (the check, the
offline file, the integrity, the install and the rollbacks),
`guis::mister::systems_catalogue` (the screen, UPDATES' row). User
guide: [Systems catalogue updates](../MISTER.md#systems-catalogue-updates).

* **Format.** The catalogue stays an `es_systems.cfg`: `<systemList>`
  carries `catalogue-format` (1), `catalogue-revision` and
  `min-misterstation`, which ES ignores. The shipped file carries them
  (revision 1); `catalogue::tests` keep it valid, of this format and
  loadable by the MiSTerStation shipping it.
* **Where it comes from.** The latest release of MiSTerStation, at the
  address the automatic check for updates asks
  (`update_check::release::url`, `MISTERSTATION_RELEASES_URL` replacing
  it: another server or a file), asset `mister-catalogue-<revision>.cfg`
  with its `.sha256` (the highest revision with both). Only the
  release's description is read when its revision is not newer. Offline:
  the same two files in a `misterstation-offline-update` folder
  (`local::offline_folders`: the SD card, then the mounted drives), the
  highest revision of each folder; `prepare_offline_update.py
  --catalogue` copies them there.
* **Integrity and validity**, before anything is written: the SHA-256 of
  the `.sha256` (required, as for a MiSTerStation release in
  `release.rs`; the releases have no signatures), at most 4 MiB, UTF-8,
  `catalogue::validate` (the whole file parsed, the catalogue
  attributes, every system: unique name, ES's required elements, known
  platforms, a valid `<mister>`, every extension reaching a slot or a
  direct launch, `.zip` only on MGL systems without ROM sets, `.7z` and
  `.gz` only with `.zip`, cores under the distributions' folders without
  `.rbf`, the games folder first in `folder=`, slot indexes 0 to 9,
  delays 1 to 3, lowercase slot extensions claimed once, a system
  listing archives with a slot for each of its extensions, the archives
  of a folder listed by one system that launches every other scanner's
  cartridges), the revision of the name equal to the file's, the format
  and minimum version, a revision newer than the catalogue in use. The
  shipped catalogue's tests (`spec::tests::shipped_*`) keep their
  content checks (counts, the disc systems, the Neo Geo and arcade
  folders, Main's browsers).
* **Storage and rollback.** `~/.emulationstation/mister-catalogue/`
  (not `es_systems_*.cfg` in `~/.emulationstation`, which would be read
  as a Batocera overlay): `es_systems.cfg` and `es_systems.cfg.previous`.
  An install writes the new file beside the installed one (atomic
  writer), renames the installed one to the previous one, then the new
  one into place (the installed one put back if that fails). RESTORE
  THE PREVIOUS CATALOGUE checks the previous one again and swaps the
  two; USE THE BUILT-IN CATALOGUE renames the installed one to the
  previous one.
* **Precedence** (`catalogue::choose`, `SystemData::load_config` and
  `load_system_named`): `es_systems_custom.cfg` first, untouched (and no
  catalogue file read); else the installed catalogue when its header
  parses, its format and minimum version suit this MiSTerStation and its
  revision is greater than `es_systems.cfg`'s (0 without one); else ES's
  file. An installed catalogue whose body does not parse is replaced by
  ES's file at load (`catalogue::loaded_fallback`), logged; the start
  never fails because of it. Overlays apply on top, as before.
* **Network.** Only on CHECK FOR A NEWER CATALOGUE: no network address
  fails at once (`ip_address_connected`), the clock is waited 10 s at
  most before HTTPS (a file or an `http://` server needs none), the
  transfers have Downloader's timeouts and proxy (`NetFetcher`), at most
  256 KB for the release's description, 4 KB for the checksum. Not part
  of the automatic check for updates, which only reports a newer
  catalogue from the release's asset list it already reads (below).
* **Automatic check.** The automatic check for updates reads the latest
  release's description anyway; its asset list names the catalogues
  (`systems_catalogue::latest_asset`, the same choice as CHECK FOR A
  NEWER CATALOGUE), so a newer one is reported, `SYSTEMS CATALOGUE
  REVISION <n>` in the update toast, with no other request and nothing
  downloaded (`auto_check::catalogue_text`). Format and minimum version
  are inside the file: the catalogue is reported only while the release
  is not newer than the running MiSTerStation (a newer release is
  reported instead; a catalogue added to a release needs at most that
  release), and only when the systems load a catalogue (not
  `es_systems_custom.cfg`, nor a file of the user's without a revision).
  The catalogue in use is read only when the release has one.
* **Releases.** The release installer keeps an `es_systems.cfg` the user
  edited and writes the release's as `es_systems.cfg.new` (`install.sh`'s
  rule; an unedited one, its SHA-256 the one recorded in
  `es_systems.cfg.installed.sha256` at the previous install, is replaced;
  the owner's decision of 2026-12-21),
  so the shipped catalogue would never reach the precedence while an
  installed catalogue is there: a user on installed revision N who
  installs a release shipping M > N would go on loading N. So, when a
  catalogue is installed, installing a release (START LOCAL MEDIA UPDATE's
  `release::install`, and `install.sh`) replaces it with the release's
  when M is newer than N (or the installed one has no readable revision),
  the installed one kept as the previous one (`systems_catalogue::install`,
  RESTORE THE PREVIOUS CATALOGUE brings it back); with M <= N the
  installed one stays. Done at install, not at load: the load keeps its
  one `stat` and two headers (a third file there would cost every start),
  and the shipped file has no place of its own besides `es_systems.cfg`.
  Without an installed catalogue nothing changes (the user's
  `es_systems.cfg` and `es_systems.cfg.new`, as before). Cost: at a
  release install with a catalogue installed, the start of two files and
  the release's catalogue (about 90 KB) read and written.
* **Reload.** After a change, the user is asked to reload the systems
  (`gui_menu::update_game_lists(false)`, Batocera's reload: the scraper
  and the hasher stopped first if they run), else the catalogue applies
  at the next start; SYSTEMS CATALOGUE says when the systems loaded come
  from another catalogue than the one the files now give
  (`catalogue::loaded`).
* **Costs.** At each load of the systems: one `stat` of the installed
  catalogue (none with `es_systems_custom.cfg`); only when it exists,
  the start of it and of `es_systems.cfg` (up to their `<systemList>`
  tags, read 4 KB at a time, at most 64 KB each; the shipped one's ends
  at about 5 KB), the
  catalogue then parsed instead of ES's file. UPDATES' overview reads
  the same headers, on the menus' worker. No thread, timer or file
  descriptor otherwise; about 90 KB held during a check or an install.
* **Tests.** `catalogue::tests` (headers, gating, every validation rule
  refused, the shipped file valid, precedence, fallback on a broken or
  unusable file, `es_systems_custom.cfg`), `systems_catalogue::tests`
  (names, checksums, the release's assets, no transfer when not newer,
  offline and no-clock refusals, a release described in a file, the
  offline folder, install, restore, built-in, the state),
  `guis::mister::systems_catalogue::tests` (the screen: check, offline
  failure, install and reload, file picker, an older file refused,
  rollbacks), `prepare_offline_update`'s `--catalogue`,
  `auto_check::tests` (the catalogue reported from the asset list, only
  without a newer release, not for `es_systems_custom.cfg`), the
  release installer's (`a_newer_release_catalogue_replaces_the_installed_one`:
  M > N installed, M <= N kept, a damaged one replaced, none installed
  left alone).

# Zipped games

A zipped cartridge is launched through Main's zip path
(`<game>.zip/<rom>`, `unpack::launch_path` in `plan_with`); a zipped (or
7z) disc image of a CD system is unpacked in place on its first launch
and replaces the archive. Scope, safety, data follow-up, progress screen,
costs and board measurements: [zipped games](mister-unpack.md).

# Preserved quirks

* `get_rbf` matches the prefix without regard to case but chooses the
  "newest" file by case-sensitive `strcmp`, so `nes_2023.rbf` beats
  `NES_2024.rbf` (`cores` test `date_suffix_resolution_like_get_rbf`).
* Main's date code is the text after `_20` (`NES_20240315` →
  `240315`), shown only when at least 6 characters follow it.
* sxmlc does not decode entities in element text, so `<rbf>` and
  `<setname>` are written raw, and `<` there is rejected.

# Verification

* `cargo test --lib mister`: 44 tests. They cover the FIFO, including real
  FIFOs with no reader, a slow reader and a drained reader; byte-exact MGL
  output; spec parsing, slot choice and invalid specs; the shipped
  `es_systems.cfg`, where every listed extension must plan; rbf and arcade
  core lookup on temp trees; the CORENAME watcher with Main-style
  rewrites; a simulated launch and return through a fake Main thread;
  `/proc` fd lookup; and SIGUSR1.
* The uinput and grab probe test runs only where `/dev/uinput` is writable.
  Otherwise it is skipped silently.
* ARM build: `cargo zigbuild --release --target armv7-unknown-linux-musleabihf --no-default-features`.
  `core::sys::input::InputEvent` spells out the kernel layout, 16 bytes
  on ARMv7, because musl's 64-bit `time_t` makes `libc::input_event`
  wrong there.
* No unsafe code in the MiSTer layer: its system calls go through
  `rustix` (inotify, statfs, kill, sync) or the typed wrappers of
  `core::sys` (the uinput, `EVIOCGRAB` and `KDSETMODE` requests, the
  `SIGUSR1` handler, `/dev/mem`); `mister::sys` keeps only constants,
  `open` (std's `OpenOptions` with the same `O_*` flags) and the atomic
  FIFO/uinput write.
* Slot data was cross-checked against the Zaparoo catalog[^zaparoo-catalog]
  and, on 2026-12-18, against each core's `CONF_STR` (see the system
  catalogue above).

[^es-filedata]: EmulationStation FileData.cpp
[^es-systemdata]: EmulationStation SystemData.cpp
[^main-input]: Main_MiSTer input.cpp
[^main-video]: Main_MiSTer video.cpp
[^main-menu]: Main_MiSTer menu.cpp
[^main-mra-loader]: Main_MiSTer mra_loader.cpp
[^main-file-io]: Main_MiSTer file_io.cpp
[^kernel-fb]: MiSTer_fb kernel driver
[^zaparoo-catalog]: Zaparoo MiSTer core catalog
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
