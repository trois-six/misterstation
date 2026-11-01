---
type: Porting Notes
title: Main menu and settings menus (GuiMenu, GuiSettings, screensaver and collection options)
description: How ES's GuiMenu, GuiSettings, GuiScreensaverOptions and its general, video and slideshow menus, GuiCollectionSystemsOptions and GuiRandomCollectionOptions map to MiSTerStation's Rust modules, with the ownership design, the branches chosen, the quirks kept and the deliberate differences.
tags: [porting, es-app, guis, menu, settings, screensaver, collections]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T20:00:00Z }
sources:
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
---

# Main menu and settings menus: porting notes

Part of the line-by-line port described in [the architecture](/ARCHITECTURE.md),
building on [the menus and lists](/porting/core-components-lists.md) and
[the core dialogs](/porting/core-guis.md). Every function of each ES file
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
browser is new: see [their notes](/porting/batocera-menus.md)[^batocera-menus].
ES's menus do not use them. B (and BACK) now go through `close()`:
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
| `GuiScreensaverOptions(window, title)` | `GuiScreensaverOptions::new(title)`, same methods plus `add_editable_text_component(&row, label, ed, value)` |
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
  GUIs register their destructor (`register_destructor`) and are deleted
  with `gui_settings::delete_gui(id)`: the destructor runs first, then the
  GUI leaves the stack. B, BACK and the START loop use it; a GUI removed
  any other way still saves when dropped (the destructor runs once).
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
| IGNORE ARTICLES (`GuiMenu.cpp:344`[^es-menu]) | each root folder is re-sorted with `getSortTypeFromString(root->getSortName())`, the system's name: every list becomes "name, ascending" whatever sort the user chose | `getSortDescription()`, the current sort, is applied again |

## ES quirks kept

* START in a settings menu deletes the message boxes its save functions
  push (the UI mode confirmation, the "Random Video" and system sleep
  notes): with START, changing the UI mode does nothing.
* `GuiVideoScreensaverOptions::save()` is never called: the destructor
  that calls `save()` is the base class's, where the virtual call resolves
  to `GuiScreensaverOptions::save`[^es-ss-video].
* An option list whose setting value is not one of its options (other
  than SCRAPE FROM, see above) has nothing selected; saving then fails
  like ES's `getSelected()` (`std::out_of_range`, a panic here). This is
  the same bug class; the general fix belongs to `OptionListComponent`
  (core), see the [follow-ups](/porting/follow-ups.md).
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

[^es-menu]: GuiMenu.cpp
[^es-ss-video]: GuiVideoScreensaverOptions.cpp
[^es-ss-general]: GuiGeneralScreensaverOptions.cpp
[^es-collections]: GuiCollectionSystemsOptions.cpp
[^es-random]: GuiRandomCollectionOptions.cpp
[^es-main]: main.cpp
[^batocera-menus]: Settings-menu framework and file browser porting notes
