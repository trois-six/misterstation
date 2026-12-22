---
type: Porting Notes
title: Main menu and settings menus (GuiMenu, GuiSettings, screensaver and collection options)
description: How ES's GuiMenu, GuiSettings, GuiScreensaverOptions and its general, video and slideshow menus, GuiCollectionSystemsOptions and GuiRandomCollectionOptions map to MiSTerStation's Rust modules, with the ownership design, the branches chosen, the quirks kept, the deliberate differences, and Batocera's main menu additions (entries, gamelist tools, theme configuration, hooks of later features).
tags: [porting, es-app, guis, menu, settings, screensaver, collections, batocera, theme-configuration]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-21T10:58:18Z }
sources:
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp" }
  - { id: b-systemview, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/SystemView.cpp, title: "Batocera SystemView.cpp" }
  - { id: b-log, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Log.cpp, title: "Batocera Log.cpp" }
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: app-data, resource: /porting/app-data.md, title: "Data model porting notes" }
  - { id: batocera-theme, resource: /porting/batocera-theme.md, title: "Batocera theme dialect porting notes" }
  - { id: es-menu, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiMenu.cpp, title: GuiMenu.cpp }
  - { id: es-settings, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiSettings.cpp, title: GuiSettings.cpp }
  - { id: es-ss-options, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiScreensaverOptions.cpp, title: GuiScreensaverOptions.cpp }
  - { id: es-ss-general, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiGeneralScreensaverOptions.cpp, title: GuiGeneralScreensaverOptions.cpp }
  - { id: es-ss-video, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiVideoScreensaverOptions.cpp, title: GuiVideoScreensaverOptions.cpp }
  - { id: es-ss-slideshow, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiSlideshowScreensaverOptions.cpp, title: GuiSlideshowScreensaverOptions.cpp }
  - { id: es-collections, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiCollectionSystemsOptions.cpp, title: GuiCollectionSystemsOptions.cpp }
  - { id: es-random, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiRandomCollectionOptions.cpp, title: GuiRandomCollectionOptions.cpp }
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp, title: main.cpp }
  - { id: core-guis, resource: /porting/core-guis.md, title: Core GUIs porting notes }
  - { id: core-lists, resource: /porting/core-components-lists.md, title: Lists, grids, menus and editors porting notes }
  - { id: batocera-menus, resource: /porting/batocera-menus.md, title: Settings-menu framework and file browser porting notes }
  - { id: b43-guimenu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/guis/GuiMenu.cpp, title: "Batocera 43.1 GuiMenu.cpp (quit menu, SYSTEM SETTINGS > HARDWARE)" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Main menu and settings menus: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md),
building on [the menus and lists](core-components-lists.md) and
[the core dialogs](core-guis.md). Every function of each ES file
is ported in ES's order with ES's comments; quirks are kept and marked
`// ES quirk:` in the code.

## Module mapping

| ES | Rust |
|---|---|
| `guis/GuiMenu` | `app::guis::gui_menu::GuiMenu` |
| `guis/GuiSettings` | `app::guis::gui_settings` (`GuiSettings`, `SaveFuncs`, `delete_gui`, `delete_guis_above_view_controller`) |
| `guis/GuiScreensaverOptions` | `app::guis::gui_screensaver_options::GuiScreensaverOptions` |
| `guis/GuiGeneralScreensaverOptions` | `app::guis::gui_general_screensaver_options::GuiGeneralScreensaverOptions` |
| `guis/GuiVideoScreensaverOptions` | `app::guis::gui_video_screensaver_options::GuiVideoScreensaverOptions` |
| `guis/GuiSlideshowScreensaverOptions` | `app::guis::gui_slideshow_screensaver_options::GuiSlideshowScreensaverOptions` |
| `guis/GuiCollectionSystemsOptions` | `app::guis::gui_collection_systems_options::GuiCollectionSystemsOptions` |
| `guis/GuiRandomCollectionOptions` | `app::guis::gui_random_collection_options` (`GuiRandomCollectionOptions`, `NumberList`, `SystemGames`) |
| Batocera `guis/GuiFileBrowser` | `app::guis::gui_file_browser` (`GuiFileBrowser`, `FileTypes`) |

`GuiSettings` also carries Batocera's settings-menu helpers (setting-bound
switches, option lists, sliders, text and file rows, submenus, groups,
description rows, tabs, finalize function, close button) and the file
browser is new: see [their notes](batocera-menus.md)[^batocera-menus].
ES's menus use the setting-bound switch (`add_switch`) for their plain
bool rows (a switch showing the setting, the setting set from it when the
menu saves, in the same save order as ES's hand-written rows); the
screensaver menus use `add_setting_switch`, and the slideshow menu its own
`add_bool_setting` (its `addWithLabel(row, ...)` upper-cases the label).
Their submenu rows (ES's `addEntry(name, color, true, func)` of the
collection menus, SCREENSAVER SETTINGS, SCRAPE NOW, the screensaver
submenus, EDIT THIS GAME'S METADATA) are `menu_component::entry_row` /
`add_entry_row`, which `GuiSettings::add_sub_menu` uses too.
B (and BACK) now go through `close()`:
save, then the finalize function (none in ES's menus), then removal, the
same sequence as ES's `delete this`.

## Public API

Constructors return the GUI by value; push it with
`window::push_gui(gui_component::make(gui))`.

| ES | Rust |
|---|---|
| `GuiMenu(window)` | `GuiMenu::new()`; accessors `menu`, `version` |
| `GuiSettings(window, title)` | `GuiSettings::new(title)` |
| `save`, `addRow(row)`, `addWithLabel(label, comp)`, `addSaveFunc(func)` | `save`, `add_row(&row)`, `add_with_label(label, comp)`, `add_save_func(impl Fn())`; `save_handle()` is the `GuiSettings*` a lambda keeps to call `save()`; `menu()` |
| `GuiScreensaverOptions(window, title)` | `GuiScreensaverOptions::new(title)`: ES's class repeats `GuiSettings`, so it wraps a `GuiSettings` and dereferences to it (constructor, destructor, `save`, `addRow`, `addWithLabel`, `addSaveFunc`, input, help: `gui_settings`' code), plus `add_editable_text_component(&row, label, ed, value)` |
| `GuiGeneralScreensaverOptions(window, title)` and the video / slideshow menus | `::new(title)`; they wrap a `GuiScreensaverOptions` and dereference to it (the inherited members) |
| `GuiCollectionSystemsOptions(window)` | `GuiCollectionSystemsOptions::new()` |
| `GuiRandomCollectionOptions(window)` | `GuiRandomCollectionOptions::new()` |

## Ownership and destructors

* `mMenu` members are `Rc<RefCell<MenuComponent>>` children. Row handlers
  run while the GUI, its menu, grid and list are being dispatched to, so
  GuiMenu's `open*` methods (which only use `mWindow`) are free functions,
  and the members the collection menus' lambdas use (option lists,
  switches, `mNeedsCollectionRefresh`, the include lists) live in a
  private `State` behind an `Rc`, reached through a `Weak`.
* **Destructors run at deletion, like ES.** `~GuiSettings` and
  `~GuiScreensaverOptions` call `save()`, whose functions may push message
  boxes. In ES the "close everything" loop (`delete window->peekGui()`
  until the view controller) then deletes those boxes as well. Here
  `window::remove_gui` drops a GUI only after the current event, so these
  GUIs register their destructor (`register_destructor`, a window close
  hook) and `window::remove_gui` (`gui_settings::delete_gui(id)`) runs it
  first, then the GUI leaves the stack. A GUI dropped without being
  removed still saves when dropped (the destructor runs once).
* **The view controller is the bottom GUI.** `main.cpp` pushes it first
  and never removes it[^es-main], so `while(peekGui() != ViewController::get())`
  is `delete_guis_above_view_controller()`, which deletes the top GUI while
  the stack holds more than one.
* `GuiRandomCollectionOptions::selectEntries` calls `setSize` on itself
  while it is being dispatched to: the call is deferred with
  `window::defer` (nothing reads that size in between).
* What the collection menus show comes from the collection manager: it is
  read once before building (`ManagerData`, the custom systems map), which
  is what ES's getters return while it builds.

## Branches chosen

* `#if defined(__linux__)` (AUDIO CARD and AUDIO DEVICE rows) is
  `#[cfg(target_os = "linux")]`: present on every MiSTerStation target.
* `#ifdef _OMX_` (OMX audio device, "USE OMX PLAYER (HW ACCELERATED)", the
  video screensaver OMX rows and warning) is the `omxplayer` feature.
* The rows are exactly those of `d9efd746`[^es-menu]: this revision has
  no VSync row, and SHOW HIDDEN FILES is in OTHER SETTINGS.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| ES | Symptom in ES | Fix |
|---|---|---|
| "SCRAPE FROM" (`GuiMenu.cpp:56-62`[^es-menu]) | a `Scraper` setting no longer offered (left by an older ES: `TheArchive`, `Mamedb`) selects nothing, and closing the menu aborts on `getSelected()` (`std::out_of_range`), although ES's comment promises the first entry | the first scraper is selected |
| Any other option list whose setting value is not one of its options | nothing selected; closing the menu aborts on `getSelected()` | the first entry is shown and saved (fixed in `OptionListComponent`, see [lists and editors](core-components-lists.md)) |
| IGNORE ARTICLES (`GuiMenu.cpp:344`[^es-menu]) | each root folder is re-sorted with `getSortTypeFromString(root->getSortName())`, the system's name: every list becomes "name, ascending" whatever sort the user chose | `getSortDescription()`, the current sort, is applied again |

## ES quirks kept

* START in a settings menu deletes the message boxes its save functions
  push (the UI mode confirmation, the "Random Video" and system sleep
  notes): with START, changing the UI mode does nothing.
* `GuiVideoScreensaverOptions::save()` is never called: the destructor
  that calls `save()` is the base class's, where the virtual call resolves
  to `GuiScreensaverOptions::save`[^es-ss-video]. The port has no such
  override (nor its OMX player warning): the save functions run when the
  menu closes, as in the base class.
* `GuiCollectionSystemsOptions::input` and
  `GuiRandomCollectionOptions::input` return `false` after B applied the
  settings and deleted the menu.
* `GuiCollectionSystemsOptions::applySettings` saves
  `DefaultScreenSaverCollection`, `DoublePressRemovesFromFavs` and
  `CollectionsShowParenthesisData` always, and only writes the file
  (`saveFile`) itself when nothing needs a refresh[^es-collections].
* "SELECT THEME FOLDER": an unused multi-select `OptionListComponent` is
  created; theme folders are listed in the small font.
* `GuiRandomCollectionOptions::selectEntries` compares the settings map
  with the values it shows, so stale entries (collections that are gone)
  and clamped outliers force a refresh and are dropped from the
  map[^es-random].
* CANCEL in the random collection menu closes it without saving, but the
  include lists already saved their map when their submenu closed.
* The sleep time adjustment message is built with integer minutes
  (`steps * stepw` truncated)[^es-ss-general].
* The "PARSE GAMESLISTS ONLY" typo and the duplicated "// hidden files"
  comment are ES's.

## Deliberate differences

| Item | ES | Rust | Why |
|---|---|---|---|
| `mListSort` (GuiMenu), `mSystem` (collection menus) | declared, never set nor used | not ported | dead members |
| `CollectionSystemDecl` built by `selectSystems` | type and `isCustom` uninitialized | `AutoAllGames`, `false` (never read) | undefined values |
| `recreateCollection(getRandomCollection())` | null pointer crashes | skipped when there is no random collection | safety |
| Help style (`ViewController::get()->getState()...`) in unit tests | n/a | default `HelpStyle` (`cfg!(test)`) | tests run without a view controller |
| `quitES` in unit tests | n/a | recorded, not performed | tests must not quit, reboot or shut down |
| QUIT menu: RESTART EMULATIONSTATION, QUIT EMULATIONSTATION | ES's name | RESTART MISTERSTATION, QUIT MISTERSTATION (and Batocera's HIDE MISTERSTATION WHEN RUNNING A GAME, SWITCH CONFIRM & CANCEL BUTTONS IN MISTERSTATION, CONTROL MISTERSTATION WITH FIRST JOYSTICK ONLY), translated in every language ([translation notes](batocera-locale.md), "MiSTerStation's name") | the owner's decision: what the user reads names MiSTerStation |
| SOUND SETTINGS' AUDIO CARD and AUDIO DEVICE save functions | each re-opens the volume control (`deinit`, `init`) at every close | once, after AUDIO DEVICE's save, only when one of the two changed (marked `// Lean:`) | the re-opens re-read the mixer (on a MiSTer, `device.bin` and `Volume.dat`) twice for nothing; the only effect lost is a volume changed by another program meanwhile being read again on close |

## Verification

Characterization tests drive the menus through `window::input` with a
keyboard configuration, a temporary home folder and a stand-in view
controller at the bottom of the stack:

* GuiSettings / GuiScreensaverOptions: layout, help prompts, B and BACK
  saving once, no file written without save functions, drop saving,
  START closing everything with each GUI saved during the loop and the
  boxes pushed by save functions deleted, editable text rows through the
  text edit popup;
* GuiMenu: Full / Kid / forced Kiosk entries, version text with and
  without `Debug`, layout, B / START, scraper, sound (Linux and omxplayer
  rows, custom audio card appended), UI (options, START ON SYSTEM without
  "retropie", screensaver submenu), other settings, the UI mode
  confirmation (YES saves, START drops it), input configuration
  confirmation, the quit menu with and without ConfirmQuit / ShowExit,
  checking the quit mode requested;
* screensaver menus: rows, "Random Video" warning, system sleep
  adjustment with the one-time hint, video and slideshow saves;
* collection menus: rows (editing or not, theme folders), apply without
  refresh, theme folder menu and name popup, random collection rows, CANCEL,
  B without changes, include lists with clamping, stale entries and the
  random collection left out.

The paths calling the view controller and collection manager (ported in
parallel) are not exercised. `cargo fmt --check`, `cargo build`, `cargo
build --no-default-features`, `cargo test` (also with `--features
omxplayer` for these modules), `cargo clippy --all-targets -- -D warnings`,
the armv7 musl `cargo zigbuild` and `scripts/test-arm.sh` pass.

## Batocera's main menu additions

Batocera features M1-M5, M9, M10, M13-M15, M17-M20, M22, M26, M27,
D20-D22, F12, U1, U3, AU8, T5 and the gamelist tools[^features],
re-implemented from Batocera's behavior[^b-menu], with Batocera's behavior
by default[^decisions]. ES's menus keep their look, their entries and their
order: Batocera's entries are added next to ES's, never moved, and built
with the GuiSettings framework[^batocera-menus].

### Where each addition is

| Feature | Menu | Entry | Setting / action |
|---|---|---|---|
| M1 | every main menu entry | the theme's `menuIcons` icon before the label (`iconScraper`, `iconSound`, `iconUI`, `iconAdvanced`, `iconSystem`, `iconControllers`, `iconQuit`...) | none with RetroPie themes |
| M3, U1 | main menu, Kid and Kiosk modes | INFORMATION (hook), UNLOCK USER INTERFACE MODE after ES's SOUND SETTINGS; no UNLOCK row under `--force-kiosk` / `--force-kid` (upstream 2a275584[^upstream]) | passkey box |
| M4 | `gui_menu::open_quick_access_menu()` (SELECT on the system view[^b-systemview]) | QUICK ACCESS: music rows (hook), LAUNCH SCREENSAVER, VIEW USER MANUAL (hook), then the quit entries | SELECT closes |
| M5 | QUIT (and QUICK ACCESS) | FAST SHUTDOWN SYSTEM, "REALLY SHUTDOWN WITHOUT SAVING METADATA?" | `IgnoreGamelist` then shutdown |
| M6, M8, M16, M21, M23 | UI SETTINGS, after ES's rows | GAME LAUNCH TRANSITION, GAME MEDIAS DURING FAST SCROLLING, PRELOAD UI ELEMENTS ON BOOT, QUICK JUMP LETTER, ACCESS GAME OPTIONS WITH NORTH BUTTON | `GameTransitionStyle`, `ScrollLoadMedias`, `PreloadUI`, `QuickJumpLetter`, `GameOptionsAtNorth` (read by the views, agents 2a/2b) |
| M7 | UI SETTINGS > TRANSITION STYLE | adds "fade & slide" and "auto" after ES's values | `TransitionStyle` |
| M9 | OTHER SETTINGS | VSYNC | `VSync`, reboot required |
| M10 | OTHER SETTINGS (GPU renderers) | ANTI-ALIASING (MSAA): DISABLED, 2X, 4X | `AntiAliasing`, reboot required |
| M13 | OTHER SETTINGS | LOG LEVEL: default, disabled, warning, error, debug | `LogLevel` (`""` for default), applied at once |
| M14 | OTHER SETTINGS | CLEAR CACHES | empties `<user>/tmp` and `<user>/pdftmp`, reloads the games |
| M15 | OTHER SETTINGS > VRAM LIMIT | ES's slider, 40 to 1000 Mb (ES: 0) | `MaxVRAM` |
| M17-M20 | OTHER SETTINGS, optimizations | PRELOAD METADATA MEDIA ON BOOT, DIRECTORY DEPTH TO INDEX (UNLIMITED, 1-10), THREADED LOADING, ASYNC IMAGE LOADING, OPTIMIZE IMAGES VRAM USE, OPTIMIZE VIDEO VRAM USAGE, USE FILESYSTEM CACHE | `PreloadMedias`, `IndexDirectoryDepth` (reloads the games), `ThreadedLoading`, `AsyncImages` (the switch shows what applies: its default follows the theme and the installation, see the [resources notes](core-resources.md); stored only when changed), `OptimizeVRAM`, `OptimizeVideo`, `UseFileCache` (resets the caches) |
| M22 | OTHER SETTINGS (not on a MiSTer, where the frame buffer goes to the core) | HIDE MISTERSTATION WHEN RUNNING A GAME (Batocera's HIDE EMULATIONSTATION...) | `HideWindow` |
| M26 | UI SETTINGS > GAMELIST VIEW STYLE | ES's values, or "automatic" and the theme's views (custom views with their display names) when the theme has custom views | `GamelistViewStyle` |
| M27 | UI SETTINGS, after THEME SET (themes with options or a grid view) | THEME CONFIGURATION | see below |
| D20, D22, F12 | OTHER SETTINGS, UI SETTINGS | ES's PARSE GAMESLISTS ONLY, SAVE METADATA (on exit / always / never) and ENABLE FILTERS rows | unchanged |
| D21, tools | OTHER SETTINGS, tools | UPDATE GAMELISTS, CLEAN GAMELISTS & REMOVE UNUSED MEDIA, RESET GAMELISTS USAGE DATA, RESET FILE EXTENSIONS, REDETECT ALL GAMES' LANG/REGION | see below |
| E10 | OTHER SETTINGS, tools (when set); `gui_menu::add_startup_game_switch` for game menus | STOP LAUNCHING THIS GAME AT STARTUP (`<game> [<folder>]`); LAUNCH THIS GAME AT STARTUP | `file_data::clear_startup_game` / `set_startup_game`, settings file saved |
| AU8 | SOUND SETTINGS > SYSTEM VOLUME | the volume follows the slider while it moves | `audio.volume` (system configuration) saved on close |
| T5 | UI SETTINGS | LANGUAGE (REGION): native names | `system.language` (`Language`), views reloaded |
| F4, F5, V4 to V7 | UI SETTINGS, last (after the display rows), under the GAMELIST OPTIONS and ICONS headers | SHOW FAVORITES ON TOP, SHOW FOLDERS, SHOW FOLDERS FIRST, SHOW '..' PARENT FOLDER, SHOW FILENAMES INSTEAD; SHOW TAGS ICONS, SHOW REGION FLAG, SHOW SAVESTATE ICON, SHOW MANUAL ICON, SHOW RETROACHIEVEMENTS ICON, SHOW GUN / WHEEL / TRACKBALL / SPINNER ICON | `FavoritesFirst`, `FolderViewMode`, `ShowFoldersFirst`, `ShowParentFolder`, `ShowFilenames`, `ShowTags`, `ShowFlags`, `ShowSaveStates`, `ShowManualIcon`, `ShowCheevosIcon`, `Show{Gun,Wheel,Trackball,Spinner}IconOnGames`; see below |
| U3 | | "Basic" UI mode | not added (decision) |

OTHER SETTINGS is ES's counterpart of Batocera's FRONTEND DEVELOPER
OPTIONS: Batocera's rows follow ES's, under the group headers VIDEO
OPTIONS, TOOLS, USER INTERFACE and OPTIMIZATIONS (invisible with RetroPie
themes, which do not style groups).
Its loading rows (THREADED LOADING to USE FILESYSTEM CACHE, with OPTIMIZE
IMAGES VRAM USE on the software renderer only), ENABLE FILTERS and the UI
mode's confirmation are built by the same functions as the Batocera
installation's FRONTEND DEVELOPER OPTIONS and SYSTEM SETTINGS
(`add_loading_rows`, `add_enable_filters_row`,
`confirm_restricted_ui_mode`): the Batocera copies had drifted (see
[the installation notes](batocera-installation.md)).

### Global game list rows (F4, F5, V4 to V7)

Batocera's USER INTERFACE SETTINGS ends with the groups GAMELIST OPTIONS
and ICONS[^b-menu]: the global values of the rows VIEW CUSTOMIZATION
overrides per system. They are built by one function,
`gui_menu::batocera::add_gamelist_option_groups`, for a Batocera
installation's USER INTERFACE SETTINGS and for ES's UI SETTINGS in
every other mode (RetroPie / ES files, MiSTer), where they come last,
after the display rows, as in Batocera's menu:

* Order, wording and values are Batocera's: SHOW FAVORITES ON TOP, SHOW
  FOLDERS (always, never, having multiple games), SHOW FOLDERS FIRST, SHOW
  '..' PARENT FOLDER, SHOW FILENAMES INSTEAD; SHOW TAGS ICONS, SHOW REGION
  FLAG (NO, BEFORE NAME, AFTER NAME), then the save state, manual,
  RetroAchievements, gun, wheel, trackball and spinner switches. SHOW
  FOLDERS FIRST has only this global row (Batocera has no per-system one).
* In ES's UI SETTINGS, Batocera's SHOW HIDDEN FILES and IGNORE LEADING
  ARTICLES WHEN SORTING are left out: ES's own rows of the same settings
  stay where ES has them (OTHER SETTINGS > SHOW HIDDEN FILES, UI SETTINGS
  > IGNORE ARTICLES (NAME SORT ONLY)).
* The keys and their defaults are unchanged (`settings::ADDED_DEFAULTS`,
  Batocera's in every mode: `FolderViewMode` `never`, `ShowFoldersFirst`
  and `ShowParentFolder` on, `FavoritesFirst` and `ShowFilenames` off).
  ES has no such settings ("no favorites first sorting in ES at this
  commit", [data model notes](app-data.md)), and a row is stored only when
  its value changes, a value at its default not being written: a home that
  never touches the rows reads and writes exactly what it did before.
* A change reloads the views when the menu closes (Batocera's
  `reloadAll`); SHOW FILENAMES INSTEAD also updates the collections first
  (`reloadCollections`). The per-system rows of VIEW CUSTOMIZATION
  (`<system>.<key>`, A2) still win over the global value, and the game's
  own value over the system's where one exists (game, system, global).
* SHOW TAGS ICONS with a RetroPie theme, outside a Batocera installation:
  tags are an opt-in decoration there (V4, the owner's decision on the
  name decorations, [views notes](batocera-views.md)), so an empty or
  `auto` `ShowTags` (Batocera's BEFORE NAME) draws no tag; the row shows
  what applies, NO, and its BEFORE NAME stores `0` (before the name for
  Batocera too), as VIEW CUSTOMIZATION's row does. With a `batocera`
  theme, and on a Batocera installation, the row is Batocera's (BEFORE
  NAME `auto`, AFTER NAME `1`, NO `2`). The gun, wheel, trackball, spinner
  and RetroAchievements switches do nothing with a RetroPie theme (same
  decision); they are shown, as in VIEW CUSTOMIZATION.
* Cost: fourteen rows built when UI SETTINGS opens; nothing else.

### Hooks of later features (`menu_stubs`)

`app::guis::menu_stubs` holds one function per entry of a later feature
(Batocera waves 3 and 4, MiSTer system menus); `gui_menu.rs` gives each
its place, label and order and asks the hook when building the menu. A
feature fills in its hooks there and never edits `gui_menu.rs` (or its
tests, which derive the expected entries from the hooks).

| Kind | Signature | Empty (default) | Filled |
|---|---|---|---|
| Entry | `fn() -> Option<MenuAction>` (`MenuAction = fn()`) | `None`: entry hidden | `Some(open)`: entry shown, A runs `open` |
| Rows | `fn(&mut GuiSettings, &MenuFlagsRef)` | adds nothing | adds rows (and save functions) at the reserved place; sets `MenuFlags` (`reboot`, `exit_reboot`, `reload_all`, `reload_games`) for the menu to act on when it closes |
| State | `fn() -> bool`, `fn()` | "not running", nothing | the feature's answer |

| Hook | Place | Feature (wave) |
|---|---|---|
| `retro_achievements` | main menu, first, every UI mode | RetroAchievements (3j) |
| `game_settings` | main menu, after UI SETTINGS | emulators and options (2f) |
| `controllers_settings` | main menu, after CONFIGURE INPUT | input (3f) |
| `updates_and_downloads` | main menu, before QUIT | content (3l) |
| `system_information` | Kid / Kiosk main menu, SYSTEM SETTINGS | system information (4) |
| `scraper_settings_rows` | SCRAPER, before SCRAPE NOW | scrapers (3a, 3c) |
| `sound_settings_rows` | SOUND SETTINGS, last | music (3d) |
| `ui_display_rows` | UI SETTINGS, last | overlays (3e) |
| `video_options_rows` | OTHER SETTINGS, video options | overlays (3e: FPS LIMIT...) |
| `web_api_rows` | OTHER SETTINGS, tools | web API (3k: ENABLE PUBLIC WEB API ACCESS) |
| `find_achievement_games` | OTHER SETTINGS, tools | RetroAchievements (3j) |
| `scripting_rows` | OTHER SETTINGS, tools | scripting (3h) |
| `input_options_rows` | OTHER SETTINGS, user interface | input (3f) |
| `screensaver_video_rows` | OTHER SETTINGS, user interface | screensaver and video (3g) |
| `save_states_rows` | OTHER SETTINGS, user interface | save states (3i) |
| `quick_access_music_rows` | QUICK ACCESS, first | music (3d) |
| `user_manual` | QUICK ACCESS | viewers (3i) |
| `scraper_is_running`, `stop_scraper` | UPDATE GAMELISTS, GAME COLLECTION SETTINGS | threaded scraper (3c) |
| `mister_network`, `mister_bluetooth`, `mister_controllers`, `mister_services`, `mister_security`, `mister_storage`, `mister_video_audio`, `mister_date_time`, `mister_updates` (`MISTER_SYSTEM_ENTRIES`) | SYSTEM SETTINGS | MiSTer system menus (4) |

SYSTEM SETTINGS (main menu, before QUIT) is shown when
`mister::system::enabled()` (MiSTer mode, no setting to turn it off;
feature `mister-system`, always false without the feature) and one of its
entries is filled in, and in plain ES mode when a backlight can be set
(below).

### Plain ES mode: suspend and brightness

The owner's decision (2026-11-21): in plain ES mode on generic Linux
(neither a Batocera installation nor a MiSTer,
`api_system::is_plain_es_mode`), Batocera's SUSPEND SYSTEM and
BRIGHTNESS[^b43-guimenu], where the system has them; ES's quit menu is
otherwise unchanged.

* **SUSPEND SYSTEM**: in the QUIT menu (and QUICK ACCESS) after RESTART
  SYSTEM, as Batocera places it; A asks "REALLY SUSPEND ?" (always, as
  Batocera), YES closes the menu and suspends. Shown when
  `is_scripting_supported(SUSPEND)`: Batocera's `pm-is-supported
  --suspend` test, else `api_system::es_suspend_command`: the kernel can
  sleep (`mem`, `standby` or `freeze` in `/sys/power/state`, logind's own
  test), a suspend tool (`systemctl suspend` with a running systemd,
  `/run/systemd/system`; else elogind's `loginctl suspend`), and, when
  `busctl` exists, logind's `CanSuspend` answers `yes` (`challenge`
  would need a password prompt the frontend does not have). Found once
  per run, the first time a menu asks; nothing polls. The suspend runs
  that command (else `pm-suspend`). ES bug fixed (the earlier port's): the
  "suspend" screensaver ran Batocera's `batocera-shutdown gui` in plain
  ES mode too, missing there.
* **BRIGHTNESS**: SYSTEM SETTINGS > HARDWARE > BRIGHTNESS (one slider per
  backlight, `BRIGHTNESS 2`... after the first, `display.brightness[n]`
  saved as Batocera does) when `/sys/class/backlight` has a device with a
  non-zero `max_brightness` (`api_system::has_backlight`: looked up once
  per run, the first time the main menu is built). The slider writes the
  device's `brightness` file at once (a user without write access to it,
  no `video` group or udev rule, gets a log line and no change). SHOW
  OVERLAY WHEN BRIGHTNESS CHANGES follows (`BrightnessPopup`, upstream
  7f5010e5[^upstream], see the [overlays notes](batocera-overlays.md)).
* Cost: one read of `/sys/power/state`, a few `stat`s and at most one
  `busctl` run per process for suspend; one `readdir` of
  `/sys/class/backlight` and two small reads per device per process for
  brightness. Nothing on a MiSTer or a Batocera installation (Batocera's
  own menus).
* Tests: `gui_menu::tests::plain_es_mode_suspend_and_brightness`,
  `api_system::tests::plain_es_mode_suspend`, the screensaver's
  `suspend_suspends_then_ends_or_is_black`.

### Closing a menu: reboot and reloads

Each menu with Batocera rows registers a last save function acting on its
`MenuFlags` (Batocera's `onFinalize` reading the menu variables). It runs
when the menu closes with B, BACK or START (ES's destructor path), after
every row saved: `window::reboot_required(exit_reboot)` (the "REBOOT
REQUIRED" toast, or quitting with `--exit-on-reboot-required`), then the
games reloaded (`reload_games`) or the views (`reload_all`). The flags are
cleared once acted on, so SCRAPE NOW (which saves early) does not act
twice.

ES's "Files sorted" info popup (IGNORE ARTICLES) is now a toast
(`window::display_notification_message`, 4 s), stacked with the others.

### Gamelist tools

Built on `gamelist`'s tools[^app-data]:

* UPDATE GAMELISTS (`gui_menu::update_game_lists(confirm)`, also for the
  collection menu): while the background scraper runs, "SCRAPER IS
  RUNNING. DO YOU WANT TO STOP IT?" (YES stops it), while the hasher runs,
  "GAME HASHING IS RUNNING. DO YOU WANT TO STOP IT?"; otherwise "REALLY
  UPDATE GAMELISTS?", then the `update-gamelists` event and every game
  reloaded with the gamelists checked (`reload_all_games(true)`).
* CLEAN GAMELISTS & REMOVE UNUSED MEDIA ("ARE YOU SURE?"): each game
  system cleaned (`gamelist::cleanup_gamelist`) under a "Cleaning:
  <system>" progress screen.
* RESET GAMELISTS USAGE DATA ("ARE YOU SURE?"): same progress, then the
  games reloaded.
* RESET FILE EXTENSIONS: every `<system>.HiddenExt` removed, settings
  saved, games reloaded.
* REDETECT ALL GAMES' LANG/REGION: a "PLEASE WAIT" `GuiLoading`. The games
  live on the UI thread (`Rc`), so the popup's background call hands the
  systems one at a time to the UI thread (`UiThread::post`), which
  redetects one system per frame while the popup animates; each system's
  gamelist is saved by the tool.
* GAME COLLECTION SETTINGS opens "THIS FUNCTION IS DISABLED WHILE THE
  SCRAPER IS RUNNING" while the scraper or the hasher runs.

The games reload (`ViewController::reloadAllGames`) is the view
controller's (wave 2b); until it exists, `gui_menu::ext::reload_all_games`
rebuilds the views from the games in memory.

### Theme configuration (`gui_theme_configuration`)

Built on the theme dialect's subsets and custom views[^batocera-theme].


* THEME CONFIGURATION (`open_theme_configuration(theme_set)`): refused
  with "YOU MUST APPLY THE THEME BEFORE EDITING ITS CONFIGURATION" when
  the THEME SET row is not the applied theme. DEFAULT GRID SIZE (themes
  with a grid view), the theme's options (theme-wide ones first, then
  those applying to views, described with the views' names), RESET
  CUSTOMIZATIONS. A value equal to the option's first entry is not stored.
  Changes update the systems list and reload every view.
* VIEW CUSTOMIZATION (`open_view_customization(system, view)`, for the
  game list options menu): the options applying to the view (stored as
  `subset.<theme folder>.<option>`, empty when equal to the global
  choice), the grid size (`<system>.gridSize`), then per-system overrides
  (AUTO, YES / NO...) of SHOW FAVORITES ON TOP, SHOW HIDDEN FILES,
  DIRECTORY DEPTH TO INDEX, SHOW FOLDERS, SHOW '..' PARENT FOLDER, the
  icons, SHOW FILENAMES INSTEAD (described with the global value), and
  FILE EXTENSIONS. Changes reload the system's view, or the games when the
  files shown changed.
* Theme switch (THEME SET): the old theme's choices are written to
  `<user>/themesettings/<theme>.cfg` (`name=value` records ended by `\r`,
  Batocera's format), the choices reset (theme options, `subset.*`,
  `DefaultGridSize`, `GamelistViewStyle`, each system's `defaultView` and
  `gridSize`), and the new theme's file read back.
* Grid sizes are stored like Batocera's `Vector2f::toString` without
  decimals (`"5 3"`).

### Cost on the DE10-Nano (estimates)

| Item | When used | When unused |
|---|---|---|
| Hooks | one call each when a menu is built (< 1 us) | nothing loaded |
| Menu icons | one image per entry with a Batocera theme defining `menuIcons` | one lookup in the menu theme (built once per theme) |
| SYSTEM SETTINGS check | one setting read and the MiSTer check, once per main menu | idem |
| Live volume | one mixer write per slider step | none |
| Menu flags | one cell per flag per menu | none |
| Gamelist tools | see `gamelist`'s costs; REDETECT: one system per frame on the UI thread | nothing |
| CLEAR CACHES | one directory walk and removals | nothing |
| Theme memory | one small file written and one read per theme switch | nothing |
| Theme configuration | the menu's rows, built when opened | nothing |

### Main menu screen comparison

With the default settings and a RetroPie theme (carbon), the main menu is
ES's: no hook is filled in, RetroPie themes have no menu icons, and
SYSTEM SETTINGS needs the MiSTer mode and its option. The recorded
baseline of `scripts/compare-screens.sh menu` (`ES_KEYS=F5`) holds: 73
pixels differ by more than 2 % (SVG edges), PSNR 52.6 dB, against 85 and
52.1 dB recorded before. Expected differences
with ES, by design: the Kid and Kiosk main menus (UNLOCK USER INTERFACE
MODE, INFORMATION once filled in), the entries of filled-in hooks, menu
icons of Batocera themes, the QUIT menu's FAST SHUTDOWN SYSTEM row, and
the rows added to the submenus.

The main menu's footer shows MiSTerStation's version, not ES's: `MISTERSTATION V<crate version>-<commit>` (`MISTERSTATION_VERSION_STRING`, the commit from `build.rs`, `unknown` outside a git checkout), at the owner's request. ES's version strings stay where other programs read them (the ScreenScraper software name, the web API's `caps`); the log and `--help` name MiSTerStation with its version too ([main program notes](app-main.md)). The footer text puts the menu screen comparison at 6649 (built from `e1aa5a8`; 6680 from `946a6d0`): its commit digits move the figure by a few tens ([reference comparison](../es-reference.md)).

### Deliberate differences with Batocera

| Item | Batocera | Rust | Why |
|---|---|---|---|
| Main menu structure | GAME SETTINGS, CONTROLLER & BLUETOOTH, USER INTERFACE, SOUND, NETWORK, SCRAPER, UPDATES, SYSTEM SETTINGS | ES's entries, Batocera's added next to them | ES's menus are kept |
| Kid / Kiosk main menu | INFORMATION, UNLOCK, QUIT | ES's SOUND SETTINGS kept before them | additions only |
| Developer options | FRONTEND DEVELOPER OPTIONS in SYSTEM SETTINGS | appended to ES's OTHER SETTINGS | ES has no system settings menu |
| Main menu footer | the version in the button area, product name | ES's place under the menu, with MiSTerStation's name and version ("MISTERSTATION V...") | ES's look (M1) |
| LOG LEVEL "default" | errors only[^b-log] | ES's level (info, debug with `--debug`) | the startup level is ES's |
| VSYNC | applied at once (`setSwapInterval`) | reboot required | the renderers set the swap interval at startup |
| GAMELIST VIEW STYLE with a theme configuration | only in THEME CONFIGURATION | always in UI SETTINGS (not in THEME CONFIGURATION) | ES's row kept; one row per setting |
| UI SETTINGS rows untouched | saved again | GAMELIST VIEW STYLE saved only when changed | THEME CONFIGURATION's reset is not undone |
| Theme switch | stores an empty `GamelistViewStyle` | `automatic` | ES's default, no empty value written |
| Reopening the main menu after a theme or language change | `delete GuiMenu; new GuiMenu` | not done | the icons are read when the menu opens next |
| VIEW CUSTOMIZATION reload | system theme, filters, system view theme, game list view | game list view with its theme | the system view theme belongs to the view controller |
| RTL language names | shaped by `Font::processRTLText` | shown as stored | no bidirectional layout |
| CLEAR CACHES | creates the folders it empties | skips missing folders | no work when unused |
| Gamelist tools | every system, collections included | game systems only | collections have no gamelist |
| LAUNCH SCREENSAVER | `postToUiThread` | deferred after the menu closes | same timing |
| Plane mode, support file, disk format, overscan, PS3 controllers | ApiSystem scripts | on a Batocera installation only, through Batocera's scripts (QUICK ACCESS's plane mode, SYSTEM SETTINGS' CREATE A SUPPORT FILE, FORMAT A DISK, OVERSCAN, ENABLE PS3 CONTROLLER SUPPORT); none on MiSTer (plane mode and the support file are open gaps, Y7 and Y31 in the [follow-ups](follow-ups.md)) | Batocera system scripts |
| RetroArch menu driver, Kodi | ApiSystem scripts | not added | RetroArch only (M29); no Kodi on MiSTer nor in Batocera 43.1's build (Y37) |

### Batocera bugs fixed

| Batocera | Symptom | Fix |
|---|---|---|
| LANGUAGE (REGION) with a value not in the list | nothing selected; saving reads an empty selection | the value is added and selected |
| `loadSubsetSettings` | only `\r` ends a record (a file edited by hand with new lines is one record) | `\r` and new lines |
| REDETECT ALL GAMES' LANG/REGION | the game data is changed from a background thread | changed on the UI thread, one system per frame |
| FRONTEND DEVELOPER OPTIONS > ENABLE GAME FILTERING | the views are not reloaded: the lists keep (or lack) the UI mode's filters until the next start, where ES's ENABLE FILTERS reloads them | reloaded when the value changed, through ES's row (`add_enable_filters_row`) |

### Changes needed outside these files

All done in the [integration pass](batocera-integration.md):
`VSync` kept under `SavedVSync`, the volume restored at startup, LOG
LEVEL applied at startup, UPDATE GAMELISTS through
`view_controller::reload_all_games`, the view style per system, SELECT's
QUICK ACCESS, VIEW CUSTOMIZATION, the startup game switch in the game
options, UPDATE GAMELISTS in the collection settings (without GAME
SETTINGS, Batocera's rule), START ON SYSTEM's RESTORE LAST SELECTED and
START ON GAMELIST, GAME SETTINGS and EMULATOR SETTINGS.

### Verification

Unit tests (`gui_menu.rs`, `gui_menu/batocera_tests.rs`,
`gui_theme_configuration/tests.rs`) cover: the main menu entries in each
mode derived from the hooks, the unlock box (passkey, B kept for the
passkey, BACK), FAST SHUTDOWN, QUICK ACCESS (rows, centering, LAUNCH
SCREENSAVER), the live and persisted volume, the reboot and reload flags,
LOG LEVEL, UPDATE GAMELISTS' confirmation, RESET FILE EXTENSIONS, CLEAN and
RESET USAGE progress, REDETECT in its loading popup, CLEAR CACHES, the
startup game entries, SYSTEM SETTINGS, the "Files sorted" toast, the view
style values, grid sizes, the per-theme memory file and reset, and the
THEME CONFIGURATION and VIEW CUSTOMIZATION menus with a Batocera theme.
`gui_menu/gamelist_options_tests.rs` covers the global game list rows
outside a Batocera installation: their place and Batocera's defaults in
RetroPie and MiSTer modes, nothing saved or reloaded when untouched, each
key saved and the views (and for SHOW FILENAMES INSTEAD the collections)
reloaded, the values back at their defaults leaving the settings file,
SHOW TAGS ICONS with a RetroPie and a `batocera` theme, and the game
list following each row (favorites and folders first, folder modes, the
parent folder entry, file names, region flags, tags, the save state
icon) with the per-system overrides winning.

[^es-menu]: GuiMenu.cpp
[^es-ss-video]: GuiVideoScreensaverOptions.cpp
[^es-ss-general]: GuiGeneralScreensaverOptions.cpp
[^es-collections]: GuiCollectionSystemsOptions.cpp
[^es-random]: GuiRandomCollectionOptions.cpp
[^es-main]: main.cpp
[^batocera-menus]: Settings-menu framework and file browser porting notes
[^b-menu]: Batocera GuiMenu.cpp
[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^app-data]: Data model porting notes
[^b-systemview]: Batocera SystemView.cpp
[^b-log]: Batocera Log.cpp
[^batocera-theme]: Batocera theme dialect porting notes
[^b43-guimenu]: Batocera 43.1 GuiMenu.cpp (quit menu, SYSTEM SETTINGS > HARDWARE)
[^upstream]: Batocera upstream review, December 2026
