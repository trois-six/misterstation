---
type: Porting Notes
title: "Batocera emulator and option menus"
description: "The menus that choose an emulator or core and set its options, for all systems, one system or one game: what they show on a MiSTer and elsewhere, where the values are stored and what differs from Batocera."
tags: [batocera, porting, menus, options, emulators, mister, guis]
status: draft
sources:
  - { id: b43-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiMenu.cpp, title: "Batocera 43.1 GuiMenu.cpp (addFeatureItem videomodes, createVideoResolutionModeOptionList)" }
  - { id: options, resource: /porting/batocera-options.md, title: "Batocera options engine" }
  - { id: menus, resource: /porting/batocera-menus.md, title: "Settings-menu framework and file browser" }
  - { id: launch, resource: /porting/batocera-launch.md, title: "Batocera file data and launch" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp (openEmulatorSettings, openSystemEmulatorSettings, openGamesSettings, addFeatureItem, addFeatures, popSpecificConfigurationGui)" }
  - { id: b-system, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: "Batocera SystemData.cpp (hasFeatures, hasEmulatorSelection)" }
---

# Batocera emulator and option menus

These menus choose the emulator and core of a system or a game, and set
the options the [options engine](batocera-options.md)[^options] knows for
them. They behave as Batocera's[^b-menu] and keep ES's look: they are
built with the `GuiSettings` framework[^menus], and a theme without group
styles hides the group headers.

| Batocera | Rust |
|---|---|
| `GuiMenu::openEmulatorSettings` | `gui_emulator_settings::{open_emulator_settings, build_emulator_settings, systems_with_choice}` |
| `GuiMenu::openSystemEmulatorSettings` | `gui_emulator_settings::{open_system_emulator_settings, GuiSystemEmulatorSettings}` |
| `popSystemConfigurationGui` (ADVANCED SYSTEM OPTIONS) | `gui_system_options::{open_system_options, GuiSystemOptions::for_system}` |
| `popGameConfigurationGui` (ADVANCED GAME OPTIONS) | `gui_system_options::{open_game_options, GuiSystemOptions::for_game}` |
| `openGamesSettings`: DEFAULT GLOBAL SETTINGS, AUTOCONFIGURE CONTROLLERS, PER SYSTEM ADVANCED CONFIGURATION | `gui_system_options::{add_game_settings_options, add_global_options, open_per_system_configuration, systems_with_options}` |
| `addFeatures`, `addFeatureItem`, `getFeatureMenuDescription` | `gui_system_options::{add_features, add_feature_item}` (private description helper) |
| `SystemData::hasFeatures() \|\| hasEmulatorSelection()`[^b-system] | `gui_system_options::has_options` |

# Values

All values are system configuration keys (`core::system_conf`, kept in
`es_settings.cfg`, only when set; AUTO removes the key)[^options]:

| Menu | Keys |
|---|---|
| EMULATOR SETTINGS, ADVANCED SYSTEM OPTIONS | `<system>.emulator`, `<system>.core`, `<system>.<option>` |
| ADVANCED GAME OPTIONS | `<system>["<file>"].emulator` / `.core` (`FileData::set_emulator` / `set_core`), `<system>["<file>"].<option>` |
| GAME SETTINGS | `global.<option>` (an option whose value starts with `global.` is stored under it) |

Batocera keeps EMULATOR SETTINGS in `es_settings.cfg` and the options in
`batocera.conf`; here both are in the store `SystemData::get_emulator` and
`get_core` read.

# EMULATOR SETTINGS

* Lists the game systems with a choice: more than one emulator, or more
  than one core in all (`has_emulator_selection`; Batocera's rule, which
  also leaves out collections).
* A system's menu (its full name): EMULATOR (AUTO, then each emulator)
  and CORE (AUTO, then the cores of the emulator selected; AUTO alone for
  AUTO). The stored choice is selected, AUTO when it is not offered.
  Saved when the menu closes.
* MiSTer mode: a single CORE list (AUTO, then every core of the system's
  `<emulators>`), stored as the emulator and core pair. The core goes
  into the MGL (`Mgl::set_core`)[^launch].

# Option menus

## ADVANCED SYSTEM OPTIONS and ADVANCED GAME OPTIONS

In Batocera's order:

1. The game's menu shows its system's full name as a subtitle.
2. EMULATOR (when the system has a choice): AUTO, then each emulator
   without cores, or each `emulator: core` (the core's `_` shown as
   spaces; the emulator alone when both have the same name), stored as
   `emulator/core`. MiSTer mode: CORE, with the core names.
3. Emulator mode: the rows of the legacy `features` flags of the
   emulator, core or system (`gui_menu::batocera::legacy`), in
   Batocera's order: GAME ASPECT RATIO (`.ratio`), VIDEO MODE
   (`.videomode`, `batocera-resolution listModes`), SMOOTH GAMES
   (`.smooth`), REWIND (`.rewind`), AUTO SAVE/LOAD ON GAME LAUNCH
   (`.autosave`, unless the catalog has an `autosave` feature), SHADER
   SET (`.shaderset`) and VIDEO FILTER (`.videofilter`, Batocera's key,
   `global.videofilters` in GAME SETTINGS) when something is installed,
   INTEGER SCALING (`.integerscale`), DECORATIONS when the system has
   decoration sets (a submenu: DECORATION SET, STRETCH BEZELS, SHOW
   CONTROLLER OVERLAYS, OVERLAY CORNER, CUSTOM .PNG IMAGE PATH, Batocera's
   labels for a system), LATENCY REDUCTION (the GAME SETTINGS submenu
   under the system's or game's keys), COLORIZATION
   (`-renderer.colorization`, Gambatte's 126 palettes), FULL BOOT,
   EMULATED WIIMOTES, CHANGE SCREEN LAYOUT (`.layout_option`: LARGE
   SCREEN `2`, SIDE BY SIDE `3`) and INTERNAL RESOLUTION. A shared
   feature of the same name stands for its flag (Batocera 43.1's catalog
   gives these options as shared features, so its menus show none of
   these rows); Batocera shows them all without a catalog, here there
   are no options then.
4. The options of the emulator and core in use (the game's, else the
   system's, else the defaults; `custom_features::features_for`), by
   group, the first group without a header and the others without a
   group under SETTINGS.
5. AUTOCONFIGURE CONTROLLERS (AUTO, ON stores `0`, OFF `1`, in
   `.disableautocontrollers`) when the emulator or core has the
   `autocontrollers` flag.
6. In a game's menu: LAUNCH THIS GAME AT STARTUP
   (`FileData::set_startup_game`, changed only when switched).

Choosing another emulator stores it at once, saves the other rows and
rebuilds the menu for the new emulator (Batocera reopens the menu from
the list's change callback). ES's `OptionListComponent` has no change
callback, so the menu compares the list's value after each input it
handles and when it comes back on top of the stack (its popup closed):
event-driven, nothing runs while the menu is idle.

## GAME SETTINGS (for the main menu)

`add_game_settings_options(&mut GuiSettings)` adds the catalog's global
features under DEFAULT GLOBAL SETTINGS, the global AUTOCONFIGURE
CONTROLLERS switch (`global.disableautocontrollers`: `""` on, `1` off;
when the catalog has no global feature of that name and a core of a
system has the flag), then SYSTEM SETTINGS with PER SYSTEM ADVANCED
CONFIGURATION, which saves the menu first (so that the per-system menus
show the new global values as inherited) and lists the systems with
options (`has_options`: a game system, not ignored, with a choice of
emulators or options in the catalog).

## Rows (`addFeatureItem`)

| Preset | Row | Stored |
|---|---|---|
| list (default), `shaders`, `videofilters`, `decorations`, `videomodes`, `runners` | AUTO, then the available choices (`requires`); a stored value not offered selects AUTO | the choice's value; AUTO removes the key |
| `switch`, `switchon`, `switchoff` | a switch | `Preset::switch_value` (`1`/`""`, `""`/`0`, `""`/`1`) |
| `switchauto` | AUTO, ON, OFF | `""`, `1`, `0` |
| `slider` | a slider (`from to step default suffix`) | `"%f"`, only when moved |
| `sliderauto` | AUTO, then each value from `from` to `to` | the value |
| `input`, `password` | a text row (masked) | the text |
| `image`, `video`, `folder`, `document`, `files` | a file browser row | the path |
| `hidden` | none | |

* A feature whose `requires` key is unset is not shown
  (`Feature::is_available`).
* A list shows the value the option inherits under its description:
  "Current setting : X" (the system's for a game, else the global one,
  when set and different).
* Features with a `submenu` are behind one entry per submenu, with the
  options set in it as its description ("NAME : VALUE", one per line),
  refreshed when the submenu closes.

## VIDEO MODE lists

On a Batocera installation, a `videomodes` / `videomode` option of a
system or a game, the legacy VIDEO MODE row (`videomode` flag) and the
global one of GAME SETTINGS offer AUTO then `batocera-resolution
listModes`' modes (`<mode>:<name>` lines: the name shown, translated, the
mode stored), as Batocera's `addFeatureItem` and
`createVideoResolutionModeOptionList` do[^b43-menu]. The same lists of
SYSTEM SETTINGS (`es.resolution`, each screen's `--screen <output>`) are
filled the same way.

* The modes are listed on another thread (`gui_menu::fill_video_modes`)
  and reach the list through the UI thread's queue: the menu opens at
  once, showing AUTO and the stored mode until they come (one script
  run, a few hundred ms on a Pi). Batocera 43.1 runs the script before
  the menu opens; the list is the same once filled.
* Once the modes are there, the selection is the one made meanwhile
  when offered, else AUTO, as Batocera for a mode the script does not list. The
  system and game options keep such a stored mode as an entry (see
  [Batocera bugs fixed](#batocera-bugs-fixed)); the legacy and global
  rows select AUTO.
* A menu closed before the modes come drops them (the list is held
  weakly).
* The "Current setting" line of a `videomodes` option shows the
  inherited mode only when it is AUTO (the modes are not known yet when
  the description is written).
* Elsewhere (no `batocera-resolution`), the catalog's choices, as for
  the other system lists.
* Cost: one thread and one `batocera-resolution` run per list when a
  menu with one opens; nothing otherwise.

## Modes

| Mode | Options shown | Emulator row |
|---|---|---|
| Emulator mode | every option but the `mister.` ones | EMULATOR |
| MiSTer mode (`<mister>` launch on a MiSTer) | the MGL options only (`mister.` keys) | CORE |

* MiSTer mode shows neither RetroArch options (no RetroArch runs there) nor
  command options (`%OPTION:<key>%`, which a MiSTer launch does not
  use), nor AUTOCONFIGURE CONTROLLERS.
* A MiSTer system without `<emulators>` takes the options of the
  catalog's `mister` emulator (`<emulator name="mister"><systems><system
  name="nes">...`, the example of the options engine[^options]).
* GAME SETTINGS uses MiSTer mode on a MiSTer.

## Without a catalog

Without `es_features.cfg` there are no options[^options]: the file is what
turns them on. The menus keep the emulator choice and the startup game; GAME SETTINGS gets
no rows; a system without a choice of emulators has no options menu.
Batocera shows its built-in RetroArch options there.

# Cost on the DE10-Nano (estimates)

| Item | When used | When unused |
|---|---|---|
| EMULATOR SETTINGS | one pass over the systems; per system two lists of a few entries | nothing |
| Option menus | the catalog read once (`custom_features::get`, cached until the systems reload; a few KB for the RetroArch example); one row per option (a text cache or two each); a submenu built when opened | nothing: no catalog read, no row |
| PER SYSTEM ADVANCED CONFIGURATION | one catalog lookup per system | nothing |
| Emulator change check | one string compare per input event the menu handles and per return on top | none (no polling, no timer) |
| MiSTer mode test | one `stat` of the MiSTer framebuffer driver per menu | none |

# Deviations

| Batocera | MiSTerStation | Why |
|---|---|---|
| Menus restyled | ES's look, group headers hidden without theme styles | one look for every menu |
| Built-in RetroArch rows (ratio, smooth, rewind, shaders, decorations, latency reduction, colorization, ...) for every system without a catalog | shown for the catalog's legacy flags only (no catalog, no options) | outside Batocera, nothing says that RetroArch is what runs the games[^options] |
| `shaders`, `videofilters`, `decorations`, `runners` filled from Batocera's system scripts | the choices the catalog declares; a stored value stays offered (on a Batocera installation: the shader sets, video filters and decoration sets installed) | no such scripts; nothing is lost on save |
| `videomodes` filled from `batocera-resolution` before the menu opens | on a Batocera installation, filled while the menu is open; elsewhere the catalog's choices | the menu does not wait for the script |
| `switchauto`: a switch with an AUTO state; `sliderauto`: a slider with AUTO | AUTO / ON / OFF and AUTO / values lists (a slider without AUTO above 256 values) | ES's switch and slider have no AUTO state |
| Change callbacks on the emulator lists | check after input and on return on top | ES's option lists have no callback |
| Description lines joined with `\r\n` | `\n` | the text renderer breaks lines on `\n` |
| A two-line description in a single-line entry | multi-line entry when the description has two lines | the "Current setting" line stays visible |

# Batocera bugs fixed

| Batocera | Symptom | Fix |
|---|---|---|
| `addFeatureItem`, `slider` | every slider was stored when the menu closed, moved or not: opening a system's or game's options set each slider's default at that level, hiding the global value | stored only when moved |
| `getFeatureMenuDescription` | read `<configName>.<value>`: a global option whose value starts with `global.` was read from `global.global.<key>` and its submenu description stayed empty | reads the key the option is stored under (`storage_name`) |
| list rows | a stored value of a system-filled list (shaders...) that the list does not offer was replaced by AUTO when the menu closed | kept as an entry |

[^options]: Batocera options engine
[^menus]: Settings-menu framework and file browser
[^launch]: Batocera file data and launch
[^b-menu]: Batocera GuiMenu.cpp (openEmulatorSettings, openSystemEmulatorSettings, openGamesSettings, addFeatureItem, addFeatures, popSpecificConfigurationGui)
[^b-system]: Batocera SystemData.cpp (hasFeatures, hasEmulatorSelection)
[^b43-menu]: Batocera 43.1 GuiMenu.cpp (addFeatureItem videomodes, createVideoResolutionModeOptionList)
