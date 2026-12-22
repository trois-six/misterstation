---
type: Porting Notes
title: "Batocera save states and media viewers"
description: "How MiSTerStation adds Batocera's save states (es_savestates.cfg layouts, the per-system repository, the SAVESTATE MANAGER, launches from a state through command placeholders, MiSTer's own states with a load-state shortcut at launch) and its media viewers (pictures, game media, CBZ and optional PDF manuals, full-screen video, user manual), with their costs and what is left to other files."
tags: [batocera, save-states, mister, image-viewer, pdf, cbz, video, manuals]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T11:50:38Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (K1-K6, J1-J6)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: menus, resource: /porting/batocera-menus.md, title: "Batocera menus" }
  - { id: gamelist, resource: /porting/batocera-gamelist.md, title: "Batocera game list views" }
  - { id: launch, resource: /porting/batocera-launch.md, title: "Batocera launch" }
  - { id: b-ssconfig, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SaveStateConfigFile.cpp, title: "Batocera SaveStateConfigFile.cpp" }
  - { id: b-ssrepo, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SaveStateRepository.cpp, title: "Batocera SaveStateRepository.cpp" }
  - { id: b-ss, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SaveState.cpp, title: "Batocera SaveState.cpp" }
  - { id: b-guiss, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiSaveState.cpp, title: "Batocera GuiSaveState.cpp" }
  - { id: b-viewer, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiImageViewer.cpp, title: "Batocera GuiImageViewer.cpp (and GuiVideoViewer)" }
  - { id: b-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGameOptions.cpp, title: "Batocera GuiGameOptions.cpp (GAME MEDIA, SAVESTATES)" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp (SAVESTATES rows, VIEW USER MANUAL)" }
  - { id: b-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp (getFileMedias, launch)" }
  - { id: b-vc, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/ViewController.cpp, title: "Batocera ViewController.cpp (image viewer system)" }
  - { id: b43-ss, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/SaveState.cpp, title: "Batocera 43.1 SaveState.cpp (setupSaveState, onGameEnded)" }
  - { id: b43-ssconfig, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/SaveStateConfigFile.cpp, title: "Batocera 43.1 SaveStateConfigFile.cpp (Default, getSaveStateConfigs)" }
  - { id: b43-linux, resource: https://github.com/batocera-linux/batocera.linux/blob/batocera-43.1/package/batocera/emulationstation/batocera-emulationstation/batocera-emulationstation.mk, title: "batocera.linux 43.1 batocera-emulationstation.mk (installs es_savestates.cfg)" }
  - { id: main-fileio, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/file_io.cpp, title: "Main_MiSTer file_io.cpp (FileGenerateSavestatePath)" }
  - { id: main-userio, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/master/user_io.cpp, title: "Main_MiSTer user_io.cpp (process_ss)" }
  - { id: hayro, resource: https://github.com/LaurenzV/hayro, title: "hayro, a pure-Rust PDF rasterizer" }
---

# Batocera save states and media viewers

Wave 3i of the Batocera features[^features]: K1-K5 (save states) and
J1-J6 (media viewers), re-implemented from Batocera's
behavior[^b-ssconfig][^b-ssrepo][^b-ss][^b-guiss][^b-viewer], with the
owner's decisions[^decisions]: save states as Batocera in emulator mode;
on a MiSTer list, view, delete and copy, and a slot loaded at launch
through the core's load-state shortcut; PDF manuals only behind a build
feature for PC and Raspberry Pi.

| Item | Rust |
|---|---|
| K1 `es_savestates.cfg` layouts, MiSTer layout | `app::save_states::config` (`SaveStateConfig`, `SaveStateConfigFile`, `Pattern`) |
| K2 repository, next free slot, renumbering | `app::save_states::repository` (`SaveStateRepository`), `app::save_states::state` (`SaveState`) |
| K3 SAVESTATE MANAGER | `app::guis::gui_save_state` |
| K3 launch from a state, end of game, command placeholders | `app::save_states` (`launch_from`, `LaunchPlaceholders`, `on_game_ended`) |
| K3 MiSTer: slot loaded at launch | `app::mister::launcher` (`set_pending_state_load`, `STATE_LOAD_KEYS`) |
| K4 picker before launch, game list service | `app::save_states` (`Service`, `register`) |
| K4 menu rows | `app::save_states::add_menu_rows`, hook `menu_stubs::save_states_rows` |
| J1 PDF (feature `pdf`) | `app::guis::gui_image_viewer::pdf` |
| J2 CBZ | `app::guis::gui_image_viewer::cbz` |
| J1-J4 viewer, zoom, page thread | `app::guis::gui_image_viewer` (`GuiImageViewer`, `ZoomableImage`), `gui_image_viewer::pages` |
| J5 video | `app::guis::gui_video_viewer` |
| J6 VIEW USER MANUAL | `gui_image_viewer::user_manual`, hook `menu_stubs::user_manual` |
| Game list media actions | `gui_image_viewer::register` (`hooks::set_media_viewer`) |

# Save states

## Layouts (K1)

`es_savestates.cfg` (`~/.emulationstation`, else next to the binary)
describes, per `<emulator>` (and per `<core>`), the folder of the states
(`{{system}}`, `{{emulator}}`, `{{core}}`; relative to the `saves`
folder of `core::paths`), the file names (`{{romfilename}}`, `{{slot}}`,
`{{slot0}}`, `{{slot00}}`, `{{slot2d}}`), screenshots, the first slot, the
auto save and incremental slots[^b-ssconfig]. Every value may be an
attribute or a child element. The layouts of a system are those of its
`<emulators>` (Batocera's E1), one per core when the folder depends on
the core, `defaultCoreDirectory` for the default core.

Gate-file: without the file there are no save states. Batocera falls back
to a built-in RetroArch layout and copies states around launches
(`racommands`)[^b43-ssconfig]; MiSTerStation does so **on a Batocera
installation only** (the owner's decision of 2026-11-21, "RetroArch
layout" below), never on a MiSTer nor in plain ES mode (decision K1).

On a MiSTer the layout is Main_MiSTer's own[^main-fileio][^main-userio]:
`/media/fat/savestates/<core>/<rom stem>_<1..4>.ss`, slot 1 read from
`<rom stem>.ss` when `_1` is missing, no screenshots, no auto save, four
fixed slots. `<core>` is the core's name (`CoreName2`), taken from the
game's MGL plan: the `.rbf` name without its date (`_Console/SNES` →
`SNES`), or the game's core choice. Games loaded directly (`.mra`, `.mgl`,
`.rbf`, `mode="direct"`) have no save states: their core is not known
before it runs.

## Repository (K2)

The states of a system, listed from each layout's folder (one `readdir`)
and grouped by ROM name (the file stem with `nofileextension`, the
default). A state's screenshot is `<state>.png` or the layout's `image`
name. `getNextFreeSlot` is the slot after the highest one; on MiSTer's
fixed slots, the first gap once the last slot is used, none when all four
are. `renumberSlots` moves a layout's states to consecutive slots after a
delete and after a game on an incremental layout; MiSTer's slots are not
renumbered.

On a MiSTer, a game's states are those of its core, whose name comes
from planning its launch (`save_states::mister_core`: a 7z or gzip
archive's members listed, a zip's directory read). Not in Batocera, whose
answer is a lookup in memory: the core is planned once per game and core
choice for the session (`MISTER_CORES`, keyed by the game's path, with
its system and core choice), and the repository is looked up by it
before any layout is made. Before, every question planned the launch
again: the list's save-state icon (SAVE STATES ICON) at each populate
(two per favorite toggle), each cursor stop with a Batocera theme's
`md_savestate` or `{game:hasSaveState}`, and the help prompts, so a
2,000-game zipped set opened every zip at each populate (seconds on the
SD card, 0.3-0.6 s warm, estimated) and each archived game cost 2-6
opens per stop (10-30 ms cold). Now: one plan per game and session, and
a zip open reads 22 bytes and the directory (see the [zip
reader](core-utils.md#zip-archives)). The cache keeps one entry per game
asked (path, system, core choice and core: about 150 bytes); a game
whose archive is replaced during the session keeps its first core.

## SAVESTATE MANAGER (K3)

A panel over the lower 40 % of the screen in the menu's colors: START NEW
GAME, START NEW AUTO SAVE (AUTO SAVE/LOAD on and no auto save), then each
state with its screenshot and a label (`SLOT n` or `AUTO SAVE`, the date
`%x %R` in the environment's locale as Batocera's, see the
[systems notes](batocera-systems.md), and `emulator: core` when not the game's current ones). The
game's current emulator's states come first, then the newest first
(incremental) or by slot[^b-guiss]. A launches, Y deletes after a
confirmation (then renumbers), X copies to the next free slot, B or L3
closes, left / right move (no wrapping). About six tiles show on 16:9
(`6 x aspect / 1.77` columns); only the visible tiles hold textures.

## Launching from a state

Emulator mode: Batocera appends `-state_slot`, `-state_file` and
`-autosave` to every command (its `emulatorlauncher`) and switches
`-emulator` / `-core` to a state's own[^b-ss]. On a Batocera
installation the arguments are appended likewise (K6), after
` -monitor N` when there is one, unless the template places them itself
with a placeholder below ([launch notes](batocera-launch.md)). Elsewhere
ES commands are never changed (E7), so the same values are `<command>`
placeholders, expanded only when the command holds them:

| Placeholder | Value |
|---|---|
| `%STATE_SLOT%` | the slot the emulator loads from or saves into (`-state_slot`), `""` when none |
| `%STATE_FILE%` | the state file to load, escaped for the shell (`-state_file`), `""` when none |
| `%AUTOSAVE%` | `1` (load the auto save), `0` (new game without it), `""` |
| `%STATE_ARGS%` | Batocera's arguments as one string: `-state_slot 2 -state_file "..."` |

Which state: the one picked in the manager; else, with AUTO SAVE/LOAD
(`autosave` game setting `1`), the auto save of the game's emulator and
core; else none (a plain launch still gets the next free slot when the
layout is incremental and INCREMENTAL SAVESTATES is not DO NOT
INCREMENT). A state of another emulator or core launches with that
emulator's command (`LaunchPlaceholders::emulator_core`). After the game
(`on_game_ended`) an incremental layout is renumbered and the folders
listed again, if they were listed before.

While a game runs, the web API lists its states and launches it again
from one (`running_states`, `POST /runningGame/savestates/load`, see the
[web API notes](batocera-web-api.md)).

## RetroArch layout (Batocera installation)

The owner's decision (2026-11-21): on a Batocera installation, Batocera
43.1's RetroArch save-state file handling[^b43-ss]. It belongs to
Batocera's built-in layout (`SaveStateConfig::Default()`,
`SaveStateConfig::retroarch` here: `<saves>/<system>/<rom>.state<n>`
and `.png`, auto save `<rom>.state.auto`, incremental slots,
`racommands`), which serves every system when `es_savestates.cfg` is
missing. Batocera 43.1 installs its own `es_savestates.cfg` in
`/usr/share/emulationstation`[^b43-linux] (its `libretro` layout has no
`racommands`), so, as in Batocera, the copies only run on an
installation whose file was removed.

* Arguments (`SaveState::setup_save_state`): RetroArch loads its auto
  state, so a state of this layout never gets `-state_file`: the auto
  save `-autosave 1 -state_slot <next>`; a slot `-state_slot <next>`
  (incremental) or `-state_slot <slot>`, then ` -autosave 1` when the
  state has a file (Batocera's order); no `-emulator` / `-core` switch.
* Files, right before the command runs (`save_states::prepare_launch`,
  `SaveState::setup_retroarch_files`): the backups a game interrupted
  left behind put back (SEC-14 below), `<rom>.state.auto` and its `.png`
  renamed `.bak`, the chosen state copied over `<rom>.state.auto`; with
  incremental slots, also copied to the next free slot (unless it is the
  slot right after the chosen one) and its MD5 kept.
* After the game (`save_states::on_game_ended`,
  `RetroArchFiles::on_game_ended`): the next slot's copy removed when its
  MD5 did not change (the player did not save), the auto state and its
  `.png` replaced by their `.bak` (removed when there is none to put
  back, as Batocera does); then the incremental slots renumbered as for
  every layout.
* Batocera bug fixed: the backup was made for any state but the auto
  save while the restoration skips negative slots, so a START NEW GAME of
  this layout would have lost the auto state; the copies are made for
  real slots only (Batocera's pseudo states never carry the layout, so
  nothing observable changes).
* **No save is ever lost** (SEC-14). Batocera's copies could lose the
  player's own files, so:
  * *An interrupted game* (a crash, a power cut, the box switched off)
    left `<rom>.state.auto` holding the copy of the state the launch
    loaded and `<rom>.state.auto.bak` holding the player's own auto
    state; the next launch's backup removed that `.bak` first, losing it
    for good. A `.bak` found before a launch is put back first
    (`SaveState::restore_interrupted`, what the end of a game does),
    whatever this launch loads: for a plain launch the game's auto state
    says where the files are (they are already in memory, so no folder is
    listed for it). Logged: `SaveState - a game was interrupted: "..."
    put back`.
  * *A copy is never written over its destination*: it goes to
    `<destination>.tmp`, is flushed to the device (`fsync`) and renamed
    over the destination in one step (`copy_over`), so the destination
    holds either its own bytes or all of the new ones — where Batocera's
    `copyFile` left a truncated state when the device filled up or the
    power went, and left nothing flushed.
  * *Nothing is removed to make room*: Batocera removed the file in the
    next free slot before copying into it, so a copy that could not be
    made lost it; the copy replaces it or the slot keeps its file. The
    MD5 is kept only when the copy was made, so the end of the game
    removes only a copy it made itself.
  * *Renames replace*: the backup is renamed over the file instead of
    Batocera's remove-then-rename, which left neither file when it was
    interrupted between the two.
  * *Errors are logged* (`SaveState - "..." could not be copied to
    "...": ...`) where Batocera ignored every one of them.
  * A state without a file (never one of the repository) is left alone:
    its folder is unknown, so the `.auto` path would be made up.
* Cost: on a Batocera installation without `es_savestates.cfg`, a launch
  from a state copies the state file (once, twice with incremental
  slots), flushes each copy, renames two files, and reads two MD5s after
  the game; every launch of the layout also stats two `.bak` files.
  Elsewhere `prepare_launch` returns after one flag test (no file read).
* Tests (`save_states/tests.rs`): `retroarch_layout_arguments`,
  `batocera_retroarch_layout_copies_states_around_a_launch` (plain ES
  mode: nothing; the copies, the unchanged new slot removed, a saved one
  kept, the auto state and its screenshot restored, non-incremental
  slots, a plain launch, `es_savestates.cfg` present: no copies),
  `batocera_retroarch_layout_puts_back_what_an_interrupted_game_left`,
  `batocera_retroarch_layout_copies_lose_nothing` (an unreadable source,
  a temporary file that cannot be written: the destination keeps its
  bytes, nothing left behind),
  `batocera_retroarch_layout_without_an_auto_state`.

MiSTer: MGL cannot load a state. Main maps the game's `.ss` files into the
core's memory when the game loads (`process_ss`[^main-userio]); the
console cores load slot n on F1 to F4 (Alt+F1 to F4 save). Picking a slot
sets `mister::launcher::set_pending_state_load`; once Main reports the
core started, the launcher creates a virtual keyboard (Main opens new
input devices as they appear), waits for the core's delay and types the
key. The per-core table (`STATE_LOAD_KEYS`: NES, SNES, SMS, MegaDrive,
Genesis, TGFX16, GAMEBOY, GBA, MegaCD, S32X, PSX, N64, Saturn) is **to
verify on the device, core by core** (shortcut, delay, that Main forwards
the key with its OSD closed). Unknown cores start without the state.

## Picker before launch, menu rows (K4)

The game lists ask the registered service (`hooks::SaveStates`): `is_enabled`
(X / L3 / `savestates` action and the help prompt), `show`, `launch` (SHOW
SAVESTATE MANAGER: always `1`, or if not empty `2`, read with the game,
system, global lookup) and `has_save_states` (`md_savestate`,
`{game:hasSaveState}`). On a MiSTer a game has save states when its core
is in the shortcut table or its folder exists.

SAVESTATES rows (OTHER SETTINGS, `save_states_rows`)[^b-menu]: AUTO
SAVE/LOAD (`global.autosave`, `1` or unset) and INCREMENTAL SAVESTATES
(`global.incrementalsavestates`: INCREMENT PER SAVE unset, INCREMENT SLOT
`0`, DO NOT INCREMENT `2`) with `es_savestates.cfg`; SHOW SAVESTATE
MANAGER (`global.savestates`: NO `auto`, ALWAYS `1`, IF NOT EMPTY `2`)
also on a MiSTer. No rows without save states.

`system.savestates` (K5) was already a system variable; the list's
save-state icon is drawn by the game name formatter (V4,
`game_name_formatter.rs`) under `ShowSaveStates`.

# Media viewers

* VIEW GAME MANUAL / MAGAZINE: the document's pages (`show_document`,
  Batocera's `showPdf`): a CBZ archive, a PDF with the `pdf` feature, or a
  picture.
* VIEW GAME MAP: the map zoomed (a document opens as one).
* VIEW FULLSCREEN VIDEO: the game's video, once, with sound, closed at its
  end or on A / B; the game lists' video player.
* VIEW GAME MEDIA: a slideshow of the game's pictures
  (`getFileMedias`[^b-filedata]: every path metadata but the video, manual
  and magazine, existing pictures only, each once).
* The image viewer system (`imageviewer`)[^b-vc]: a video plays, a
  document opens, a picture shows among its folder's pictures, music
  nothing (`open_item`).
* QUICK ACCESS > VIEW USER MANUAL: the `manual` path of `core::paths`
  (`~/.emulationstation/notice.pdf`), when it exists and this build can
  show it.

One picture or page fills the screen on black; left / right turn the pages
(wrapping), A zooms, B closes. The zoom (`ZoomableImageComponent`) fits
the screen, then zooms to its width in 350 ms (a tall page shows its top);
L / R zoom out / in, the d-pad pans, A or B closes[^b-viewer].

## Documents without temporary files

Batocera extracts every CBZ page and renders every PDF page (poppler's
`pdftoppm`) to a temporary folder up front, on a thread pool. On a MiSTer
`/tmp` is RAM, so MiSTerStation never writes pages anywhere:

* one thread lives while a document is open; it renders the page shown and
  its two neighbours, to the screen's size, in memory (a request for a
  page the reader already left is dropped);
* the viewer keeps at most three page textures (about 3 x 3.7 MB at
  1280x720); the others are released as the pages turn;
* a CBZ page is read from the archive into memory (the central directory
  only is kept), decoded (bounded by `ImageIO`'s limit) and shrunk with a
  box filter;
* zooming renders the page larger (the image's size up to 4096 pixels; a
  PDF at Batocera's 300 dpi, same bound) on a one-shot thread, shown when
  ready over the screen-size page;
* the threads end when the viewer closes; nothing remains.

## PDF renderer (feature `pdf`)

`hayro` 0.8[^hayro], a pure-Rust PDF rasterizer (Apache-2.0 / MIT, no C
library, no external tool, `forbid(unsafe_code)`), renders the pages in
memory. A file of at most 16 MB is read into memory (freed when the
viewer closes), a larger one is memory-mapped, so a large magazine costs
page cache, not RAM (`core::sys::mmap::FileBytes`; a manual on removable
storage or a network share truncated or gone while a mapping is open
faults the next page render, `SIGBUS`, which a read file cannot:
unsafe-code review, S12). Reasons over the alternatives: poppler (`pdftoppm`, Batocera's)
writes files and needs the tools installed; PDFium needs a C++ library per
target; MuPDF is AGPL. Measured on the armv7 musl release build
(`--no-default-features --features mister-linux-update`): 10 273 960
bytes, 14 167 864 with `pdf`, so **+3.7 MiB** (hayro's default features:
the 14 standard PDF fonts and the CJK CMaps are embedded, so manuals
without embedded fonts and Japanese manuals render). The DE10-Nano build
never enables it (decision).

# Cost

| Item | When used | When unused |
|---|---|---|
| Registration (`register` x 2) | | two pointers, at startup |
| `es_savestates.cfg` | parsed once per run (DOM, a few KB), layouts once per system | one failed `stat` per folder, once per run, when a game list first asks |
| Repository | one `readdir` per layout folder when a system is first asked (picker, `md_savestate`, `{game:hasSaveState}`), one `stat` per state for its date; again after a game, a delete or a copy | nothing |
| `is_enabled` (help prompts) | layouts cached per system; MiSTer: one MGL plan (no I/O) and one cached `stat` of the core folder | |
| Picker | about six screenshot textures (small PNGs), the tile texts | nothing |
| Placeholders | the repository (above) when the command holds one | nothing (ES commands have none) |
| MiSTer state load | one uinput device for a few seconds, one key | nothing |
| Image viewer | one texture per picture shown (texture cache) | nothing |
| Document viewer | one thread while open; three page textures; one page decode or render per turn (CBZ JPEG ~150 ms at 1080p on the A9, estimate) | nothing |
| PDF feature | +3.7 MiB of binary on armv7 (PC / Pi builds only); a page render takes the page's pixels plus hayro's caches, freed with the page | not built (DE10-Nano) |
| Video viewer | the game lists' video player while it plays | nothing |

# Deviations

| Batocera | MiSTerStation | Why |
|---|---|---|
| Built-in RetroArch layout without `es_savestates.cfg`, state files copied over RetroArch's auto state, MD5 checks | as Batocera on a Batocera installation; elsewhere no layout without the file and nothing copied | decision K1; the owner's decision of 2026-11-21 |
| Arguments appended to every command | appended on a Batocera installation (K6); elsewhere `%STATE_SLOT%`, `%STATE_FILE%`, `%AUTOSAVE%`, `%STATE_ARGS%` placeholders | ES commands are never changed (E7) |
| States in temporary files, pages extracted to `/tmp` | pages rendered in memory, three at most | RAM on a MiSTer |
| PDF through poppler's tools | `hayro`, feature `pdf` | decision: PC / Pi only; no external tool |
| Picker and viewer slide in, grid scrolls | appear and turn at once | ES's menus appear at once; the software renderer |
| Viewer over the view | on black | readability; a static screen for the dirty rectangles |
| Fixed slots renumbered after a delete | not on a MiSTer | the slots are what the core's keys load |

# Batocera bugs fixed

* `es_savestates.cfg` file names were compiled as regular expressions with
  only `.` and `\` escaped: other metacharacters matched other files or
  shifted the groups. Names are literal except their placeholders.
* A relative folder was under the `saves` folder, empty on generic builds
  (relative to the working folder then): it falls back to `<root>/saves`.
* With an auto save and no numbered state, `getNextFreeSlot` found no slot
  (copying the auto save did nothing): the first slot is free.
* Y asked to delete START NEW GAME (nothing was deleted): only states
  can be deleted, as the help prompts say.
* CBZ pages were the `.jpg` entries only: every picture type is a page.
* A zooms on every picture but the ZOOM prompt showed for documents only.
* The RetroArch layout backed RetroArch's auto state up for a START NEW
  GAME but restored it for real slots only: the copies are made for real
  slots only.

# Wiring

Where the save states and viewers reach the application:

| Where | What |
|---|---|
| `es_main::register_save_states_and_viewers`, next to `register_game_options` | `save_states::register` and `gui_image_viewer::register`: two pointers at startup |
| `FileData::launch_command_in` | `LaunchPlaceholders`: a picked state of another emulator or core launches with that one's command (`emulator_core`, a test of the picked state only); `%STATE_SLOT%`, `%STATE_FILE%`, `%AUTOSAVE%`, `%STATE_ARGS%` expanded when the command holds them (listed in `expand_command`'s table), and on a Batocera installation a ` %STATE_ARGS%` appended to a template without them when the launch has arguments (`LaunchPlaceholders::has_arguments`); empty in the stored startup command (LAUNCH THIS GAME AT STARTUP), whose Batocera counterpart has no save-state arguments |
| `FileData::launch_game` | `prepare_launch` once the command is built (Batocera installation, RetroArch layout: the state copies); `on_game_ended` after the game, before `game-end`, for commands and MiSTer cores alike (Batocera's order) |
| `ViewController::launch_ex`, after the "isn't a game" check | an image viewer system's item opens (`open_item`) instead of launching |
| `GuiGameOptions` | a GAME MEDIA group first (`game_media_entries`: each entry opens its viewer, then the menu closes); in GAME, SAVESTATES instead of LAUNCH when the game keeps save states (the SAVESTATE MANAGER, then the menu closes)[^b-options] |
| `gui_image_viewer::cbz` | reads the archive with the shared zip reader (`core::utils::zip`, [core utilities](core-utils.md)): only the central directory is kept, pages (entry indexes) are read one at a time, checked against their CRC and size, at most one byte past the declared size is inflated, a page over 64 MiB is refused unread |

Without `es_savestates.cfg` and no viewer open, the wiring costs a
pointer test per launch (`emulator_core`), one cached `stat` of
`es_savestates.cfg` per run at the end of the first game, and, when the
game menu opens, Batocera's media checks (one `stat` per media path the
game has).

# Left to other files

* The media hook: done (`es_main::register_save_states_and_viewers`
  sends `MediaAction::Cheevos` to the achievements screen and the other
  actions to the viewers).
* The list's save-state icon (K5, `ShowSaveStates`): done with the game
  name formatter (V4, `game_name_formatter.rs`).

# Verification

* `save_states` tests: file name patterns (Batocera's regex order, literal
  metacharacters, group order), `es_savestates.cfg` layouts per emulator
  and core, folders, state copy / remove / names, launch arguments in each
  case, the repository (screenshots, auto save, next free slot, renumber),
  MiSTer's four slots and legacy slot 1, the settings, emulator games end
  to end (placeholders, chosen state, end of game, copy, delete), no file
  no states, MiSTer games, the picker before launch, the menu rows; K6:
  the arguments appended on a Batocera installation (plain launch, auto
  save, START NEW GAME, a chosen slot, a template placing them, none
  elsewhere), a `$` in the state file given ES's backslash, and
  ` -monitor N` before them.
* `gui_save_state` tests: labels and order, moving, copy, delete, launch,
  close, layout.
* `gui_image_viewer` tests: media types, CBZ pages (order, filters,
  stored and deflated), shrinking, neighbours, the picture viewer and zoom,
  the document viewer's three pages and zoom thread, game media and menu
  entries, the media actions, image viewer system items, the user manual;
  with `pdf`, a page rendered in memory.
* `gui_video_viewer`, `mister::launcher` (shortcut table, pending state)
  tests.
* Wiring tests: the registration (`es_main`), the placeholders, the other
  emulator's command and the end of a game (`file_data`), an image viewer
  item opening instead of launching (`view_controller`), the GAME MEDIA
  rows and SAVESTATES replacing LAUNCH (`gui_game_options`); the CBZ
  tests run on the shared zip reader.

[^features]: Inventory of Batocera EmulationStation features (K1-K6, J1-J6)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^b-ssconfig]: Batocera SaveStateConfigFile.cpp
[^b-ssrepo]: Batocera SaveStateRepository.cpp
[^b-ss]: Batocera SaveState.cpp
[^b-guiss]: Batocera GuiSaveState.cpp
[^b-viewer]: Batocera GuiImageViewer.cpp (and GuiVideoViewer)
[^b-menu]: Batocera GuiMenu.cpp (SAVESTATES rows, VIEW USER MANUAL)
[^b-filedata]: Batocera FileData.cpp (getFileMedias, launch)
[^b-vc]: Batocera ViewController.cpp (image viewer system)
[^main-fileio]: Main_MiSTer file_io.cpp (FileGenerateSavestatePath)
[^main-userio]: Main_MiSTer user_io.cpp (process_ss)
[^hayro]: hayro, a pure-Rust PDF rasterizer
[^b-options]: Batocera GuiGameOptions.cpp (GAME MEDIA, SAVESTATES)
[^b43-ss]: Batocera 43.1 SaveState.cpp (setupSaveState, onGameEnded)
[^b43-ssconfig]: Batocera 43.1 SaveStateConfigFile.cpp (Default, getSaveStateConfigs)
[^b43-linux]: batocera.linux 43.1 batocera-emulationstation.mk (installs es_savestates.cfg)
