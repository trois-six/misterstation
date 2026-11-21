---
type: Porting Notes
title: "Batocera emulator and option menus (E2, E5)"
description: "How MiSTerStation re-implements Batocera's EMULATOR SETTINGS, ADVANCED SYSTEM OPTIONS, ADVANCED GAME OPTIONS and the global defaults of GAME SETTINGS from the options engine, in ES's menu look, with MiSTer mode offering the core choice and the MGL options only, their costs and the Batocera bugs fixed."
tags: [batocera, porting, menus, options, emulators, mister, guis]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-21T12:00:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (E2, E5)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: b43-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiMenu.cpp, title: "Batocera 43.1 GuiMenu.cpp (addFeatureItem videomodes, createVideoResolutionModeOptionList)" }
  - { id: options, resource: /porting/batocera-options.md, title: "Batocera options engine" }
  - { id: menus, resource: /porting/batocera-menus.md, title: "Settings-menu framework and file browser" }
  - { id: launch, resource: /porting/batocera-launch.md, title: "Batocera file data and launch" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp (openEmulatorSettings, openSystemEmulatorSettings, openGamesSettings, addFeatureItem, addFeatures, popSpecificConfigurationGui)" }
  - { id: b-system, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: "Batocera SystemData.cpp (hasFeatures, hasEmulatorSelection)" }
---

# Batocera emulator and option menus

Wave 2f of the Batocera features[^features]: E2 (the emulator and core
of a system, and of a game, D9) and E5 (the menus generated from the
options engine[^options]), re-implemented from Batocera's
behavior[^b-menu], not copied. As decided for every Batocera menu, ES's
menu look is kept: the menus are built with the `GuiSettings`
framework[^menus][^decisions], and a theme without group styles hides the
group headers.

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

Batocera wrote EMULATOR SETTINGS to `es_settings.cfg` and its option menus
to `batocera.conf`: both are the same store here, the one
`SystemData::get_emulator` / `get_core` read.

# E2: EMULATOR SETTINGS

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

# E5: option menus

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
6. In a game's menu: LAUNCH THIS GAME AT STARTUP (E10,
   `FileData::set_startup_game`, changed only when switched).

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

## VIDEO MODE lists (L2)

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
  when offered, else AUTO (Batocera's selection of a mode the script no
  longer lists). The system and game options keep a stored mode the
  script does not list as an entry (the system lists' fix below); the
  legacy and global rows select AUTO, as Batocera.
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

* MiSTer mode shows neither RetroArch options (decision) nor command
  options (`%OPTION:<key>%`, which a MiSTer launch does not
  use)[^decisions], nor AUTOCONFIGURE CONTROLLERS.
* A MiSTer system without `<emulators>` takes the options of the
  catalog's `mister` emulator (`<emulator name="mister"><systems><system
  name="nes">...`, the example of the options engine[^options]).
* GAME SETTINGS uses MiSTer mode on a MiSTer.

## Without a catalog

No `es_features.cfg`: no options (decision E4, gate-file)[^options]. The
menus keep the emulator choice and the startup game; GAME SETTINGS gets
no rows; a system without a choice of emulators has no options menu.
Batocera showed its built-in RetroArch options there.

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
| Menus restyled | ES's look, group headers hidden without theme styles | menu look decision[^decisions] |
| Built-in RetroArch rows (ratio, smooth, rewind, shaders, decorations, latency reduction, colorization, ...) for every system without a catalog | shown for the catalog's legacy flags only (no catalog, no options) | gate-file decision E4[^options] |
| `shaders`, `videofilters`, `decorations`, `runners` filled from Batocera's system scripts | the choices the catalog declares; a stored value stays offered (on a Batocera installation: the shader sets, video filters and decoration sets installed) | no such scripts; nothing is lost on save |
| `videomodes` filled from `batocera-resolution` before the menu opens | on a Batocera installation, filled while the menu is open (L2); elsewhere the catalog's choices | the menu does not wait for the script |
| `switchauto`: a switch with an AUTO state; `sliderauto`: a slider with AUTO | AUTO / ON / OFF and AUTO / values lists (a slider without AUTO above 256 values) | ES's switch and slider have no AUTO state |
| Change callbacks on the emulator lists | check after input and on return on top | ES's option lists have no callback |
| Description lines joined with `\r\n` | `\n` | the text renderer breaks lines on `\n` |
| A two-line description in a single-line entry | multi-line entry when the description has two lines | the "Current setting" line stays visible |
| PADTOKEY profiles, netplay, BIOS check | not here | other features (input, netplay, system integration) |
| Translations (`pgettext("game_options", ...)`) | English | translations come with T-features |

# Batocera bugs fixed

| Batocera | Symptom | Fix |
|---|---|---|
| `addFeatureItem`, `slider` | every slider was stored when the menu closed, moved or not: opening a system's or game's options set each slider's default at that level, hiding the global value | stored only when moved |
| `getFeatureMenuDescription` | read `<configName>.<value>`: a global option whose value starts with `global.` was read from `global.global.<key>` and its submenu description stayed empty | reads the key the option is stored under (`storage_name`) |
| list rows | a stored value of a system-filled list (shaders...) that the list does not offer was replaced by AUTO when the menu closed | kept as an entry |

# Integration (other agents' files)

All done in the [integration pass](batocera-integration.md):
GAME SETTINGS (with a catalog) calls
`gui_system_options::add_game_settings_options`, EMULATOR SETTINGS is
shown when `gui_emulator_settings::systems_with_choice()` is not empty,
ADVANCED SYSTEM OPTIONS in the list options and ADVANCED GAME OPTIONS in
the game menu (the game menu's own copy of the options menus is gone).

# Verification

Unit tests (`src/app/guis/gui_system_options/tests.rs`,
`src/app/guis/gui_emulator_settings/tests.rs`) load systems with
`<emulators>` and a catalog and check: the rows generated (groups,
hidden and unavailable options, submenus), the values stored for lists,
switches, `switchauto`, untouched sliders, the inherited value of a
system and of a game, a submenu's description before and after editing,
the emulator choice storing and rebuilding the menu (and AUTO removing
the keys), a game's own emulator, MiSTer mode (cores, MGL options only,
the `mister` emulator of a system without emulators), GAME SETTINGS
(global options, autoconfiguration switch, values saved before the
per-system list, which lists the systems with options), no catalog,
the legacy flag rows (order, choices, keys, a catalog `autosave`
feature hiding AUTO SAVE/LOAD, no row without its flag);
EMULATOR SETTINGS (systems with a choice, emulator then cores, stored
choice reselected, MiSTer cores); VIDEO MODE lists (L2,
`video_modes_of_a_batocera_installation`, `gui_menu::batocera` tests
`video_modes_come_while_the_menu_is_open` and `game_settings_rows`): the
catalog's choices elsewhere, AUTO and the stored mode before the modes
come, then the modes, the selection kept or AUTO, a kept stored mode,
a closed list, another screen's modes.

[^features]: Inventory of Batocera EmulationStation features (E2, E5)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^options]: Batocera options engine
[^menus]: Settings-menu framework and file browser
[^launch]: Batocera file data and launch
[^b-menu]: Batocera GuiMenu.cpp (openEmulatorSettings, openSystemEmulatorSettings, openGamesSettings, addFeatureItem, addFeatures, popSpecificConfigurationGui)
[^b-system]: Batocera SystemData.cpp (hasFeatures, hasEmulatorSelection)
[^b43-menu]: Batocera 43.1 GuiMenu.cpp (addFeatureItem videomodes, createVideoResolutionModeOptionList)
