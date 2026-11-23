---
type: Porting Notes
title: "Porting notes: MiSTer integration (src/app/mister)"
description: API map, differences from EmulationStation's launch path, Main_MiSTer quirks the MiSTer layer reproduces, and how it was verified.
tags: [porting, mister, launcher, mgl, framebuffer]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-23T12:00:00Z }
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
| Main core browser (`SCANO_CORES`) | not ported: no screen lists cores |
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
* **Key hold of 150 ms**: `menu_key_get` debounces for 20 ms, so a tap
  inside that window would be lost.
* **Wait for `res_count`** before `fb_cmd1`. `fb_write_module_params` runs
  on Main's offload thread and could overwrite our mode after the fact.
* **Drain check with `FIONREAD`** around every FIFO write. Main reads one
  `read()` per command.
* `es_systems.cfg` extensions exclude wildcard slots (`.e??`, `.ct?`),
  because ES matches extensions literally. Those files can still be
  launched when listed some other way.
* The config ships no `.zip` or `.mgl` extensions, and no Archimedes
  (Main gives it its own menu, with no MGL support).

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

# Light gun games with a Sinden

A Sinden light gun finds the screen by a white border, which Main_MiSTer
does not draw; the border has to come from the core. The Sinden cores
database ([updater notes](mister-system-update.md), "The Sinden cores
database"[^sinden-cores]) installs the official cores rebuilt with the
border as `_LightGun/<Core>-Sinden_<date>.rbf`. At a launch in MiSTer
mode (`FileData::mister_launch_choice`, `launcher::plan_with`):

* **When**: a Sinden is plugged in (`gun_manager::has_sinden`: udev's
  `ID_INPUT_GUN_NEED_BORDERS`, or, without Batocera's udev rules as on
  MiSTer Linux, a Sinden's USB ids, `16c0` or `16d0` with
  `0f01`/`0f02`/`0f38`/`0f39`, the ids Main_MiSTer's `input.cpp` gives
  its Sinden quirk[^main-input]) and the game is a light gun game.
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
* **What**: the core the MGL names (the system's, or the game's own core
  choice) is replaced by its Sinden build, `_LightGun/<name>-Sinden`,
  `<name>` being the core's file name without folder or date
  (`_Console/NES`, `_Console/NES_20240101` → `_LightGun/NES-Sinden`), when
  such a file is installed (`launcher::sinden_reference`: one listing of
  `_LightGun`, through `mgl::pinned_rbf_reference`); Main's `get_rbf` then
  loads the newest `NES-Sinden_<date>.rbf`. Otherwise (not installed, a
  core without a Sinden build such as `NES_YC`, no Sinden, not a light gun
  game, a game loaded directly as `.mra`/`.mgl`/`.rbf`) the MGL is
  unchanged. Only `<rbf>` changes: the core keeps its own name
  (`CONF_STR`), so its settings, saves and per-core input maps stay the
  official core's; MrLightgun's setnames (`NES Light Gun`...) and their
  configuration files are not used.
* **Never downloaded at plug-in**: the cores come from the user's
  updates only (the owner's decision); a missing core is logged ("no
  Sinden build of ... installed") and the official core loads.
* **Cost**: nothing at startup or at the scan; at a launch, one
  thread-local read when no Sinden is plugged; with one, the game's
  gamesdb.xml lookup (the file is parsed once, at the first lookup, ~60 ms
  on the DE10-Nano estimated in the
  [data notes](app-data.md)) and, for a light gun game, one listing of
  `_LightGun`. The startup game (launched at boot, before any gun is
  known) keeps its plain MGL.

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
* Slot data was cross-checked against the Zaparoo catalog[^zaparoo-catalog].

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
