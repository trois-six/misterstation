---
type: Porting Notes
title: "Batocera system view, view controller and game list views"
description: "What the system view and the game lists take from Batocera: transitions, fast moves and search, the choice of a view, the game carousel and the marks on game names."
tags: [porting, batocera, views, system-view, view-controller, transitions, navigation, carousel, game-names]
status: draft
sources:
  - { id: es-vc, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/views/ViewController.cpp", title: "RetroPie ViewController.cpp" }
  - { id: es-sv, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/views/SystemView.cpp", title: "RetroPie SystemView.cpp" }
  - { id: b-vc, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/ViewController.cpp", title: "Batocera ViewController.cpp" }
  - { id: b-sv, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/SystemView.cpp", title: "Batocera SystemView.cpp" }
  - { id: notifications, resource: "/porting/batocera-notifications.md", title: "Batocera notifications, busy popup, UI-thread queue and splash screens" }
  - { id: launch, resource: "/porting/batocera-launch.md", title: "Batocera file data and launch" }
  - { id: b-options, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGamelistOptions.cpp", title: "Batocera GuiGamelistOptions.cpp" }
  - { id: b-carousel-view, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/gamelist/CarouselGameListView.cpp", title: "Batocera CarouselGameListView.cpp" }
  - { id: b-carousel, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/CarouselComponent.cpp", title: "Batocera CarouselComponent.cpp" }
  - { id: b-details, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/gamelist/DetailedContainer.cpp", title: "Batocera DetailedContainer.cpp" }
  - { id: b-formatter, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/gamelist/GameNameFormatter.cpp", title: "Batocera GameNameFormatter.cpp" }
  - { id: flag-icons, resource: "https://github.com/lipis/flag-icons/tree/ac7e0eb3259eb62aa6100c435607e2fe03896a97", title: "flag-icons 7.6.0 (MIT)" }
  - { id: es-textlist, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/components/TextListComponent.h", title: "RetroPie TextListComponent.h" }
  - { id: b-settings, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Settings.cpp", title: "Batocera Settings.cpp" }
  - { id: b-sv-master, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/master/es-app/src/views/SystemView.cpp", title: "Batocera SystemView.cpp and SystemViewControlWrapper.h (master)" }
---

# Batocera system view, view controller and game list views

What MiSTerStation adds to ES's views[^es-vc][^es-sv] from Batocera's
behavior[^b-vc][^b-sv]: moving through the systems, quick search,
transitions, views made when needed, the choice of a view, the game
carousel and the marks on game names. A RetroPie theme keeps ES's drawing of
the system view and of each transition.

## Files

| File | Content |
|---|---|
| `src/app/views/view_controller.rs` | transitions, start, the views and their choice, launch, reloads, F5, right stick |
| `src/app/views/system_view.rs` | moving through the systems, side bar, quick search, media preload |
| `src/app/views/system_view/control.rs` | the systems in a grid or a text list |
| `src/app/views/ui_mode_controller.rs` | ES's UI modes |
| `src/core/components/carousel_component.rs` | Batocera's `CarouselComponent`, generic over the item |
| `src/app/views/gamelist/carousel_game_list_view.rs` | the `gamecarousel` view |
| `src/app/views/gamelist/game_name_formatter.rs` | the marks and flags on names |
| `src/app/views/gamelist/game_binding.rs` | the `fullName` bindings, the templates' `grid` namespace |
| `resources/flags/*.svg` | the 22 region flags |

## Defaults

| Setting | ES | MiSTerStation (Batocera) |
|---|---|---|
| `TransitionStyle` | `fade` | `auto` |
| `GameTransitionStyle` | (none) | `auto` |
| `StartupSystem` | `""` | `lastsystem` |
| `StartupOnGameList` | (none) | `false` |
| `PreloadUI` | (none: always) | `false` |
| `RightStickVolume` | (none) | `true` |
| `DefaultGridSize`, `<system>.defaultView`, `<system>.gridSize` | (none) | `""` |
| `ShowFlags`, `ShowTags` | (none) | `""` (no flag; tags before the name) |
| `ShowGunIconOnGames`, `ShowWheelIconOnGames`, `ShowTrackballIconOnGames`, `ShowSpinnerIconOnGames`, `ShowCheevosIcon`, `ShowVersionsIcon` | (none) | `true` |
| `ShowSaveStates`, `ShowManualIcon` | (none) | `false` |

The two ES settings whose default changes are in
`settings::BATOCERA_DEFAULTED_KEYS`.

## Transitions

* **Between views**: `TransitionStyle`. `auto` is the theme's
  `defaultTransition` when it has one, else `slide`; `fade & slide` is
  `slide`. Each style plays ES's animation. The `instant` power saver
  forces `instant`.
* **In the system view**: `auto` is the theme's `extraTransition`, else its
  carousel's `defaultTransition`, else `slide`. A RetroPie theme has no
  `fade & slide` and plays ES's fade. How a `batocera` theme moves its
  extras is in the [rendering notes](batocera-theme-rendering.md), "System
  view".
* **At a launch**: `GameTransitionStyle`, whose `auto` follows
  `TransitionStyle` and then means `fast slide`. Durations out and back, in
  ms: `fade` 800/800, `fast fade` 400/800, `slide` 1500/600, `fast slide`
  750/600, `instant` 10/10.

So with a RetroPie theme and the defaults, everything slides: Batocera's
default, drawn by ES's slide.

## Launch

* A file that the emulator or core cannot read asks "WARNING: THE
  EMULATOR/CORE CURRENTLY SET DOES NOT SUPPORT THIS GAME'S FILE FORMAT. DO
  YOU WANT TO LAUNCH IT ANYWAY?" (`FileData::is_extension_compatible()`).
* The fade draws the launch splash instead of black, unless `HideWindow` is
  set[^notifications][^launch].

## Start and last system

* With `StartupSystem` `lastsystem`, the system of `LastSystem` opens in the
  system view, or its game list with `StartupOnGameList`; else the first
  visible system. ES opens the game list of a requested system.
* `save_state()` stores the system shown, only when it changed. Batocera
  does it at exit; here it is also done at each launch, because a MiSTer is
  usually switched off while a core runs.
* A `StartupSystem` that does not exist is cleared (ES).

## Game list views made when needed

* Without `PreloadUI` a view is made when first shown. ES makes them all at
  start: 50 to 150 ms and up to 1 MB for each system.
* The filters of the kid and kiosk modes, which ES sets while preloading,
  are set at start for every system, since the system view depends on them.
* `reload_all` reloads every theme and filter but makes only the view shown
  again, with its cursor and first row; every view with `PreloadUI`.
* At rest only the current view is drawn; ES's clipping loop runs during a
  transition.
* `find_game_list_view(system)` gives a view only if it exists, for callers
  that just notify it.

## Choice of the view

`choose_game_list_view(system)`[^b-options]:

1. `GamelistViewStyle`; with a `batocera` theme, a view the theme lacks
   becomes `automatic`.
2. The system's own style (`<system>.defaultView`) wins when the theme has
   it, with its grid size (`<system>.gridSize`, else `DefaultGridSize`).
3. `automatic` is the theme's `defaultView` when it has that view.
4. A custom view is made from its base view.
5. `detailed` with another `defaultView` goes to ES's rule; `grid`, `video`
   and `gamecarousel` need the view in a `batocera` theme.
6. ES's rule: video when a game has one and the theme a video view,
   detailed when a game has a thumbnail, else basic.

With a RetroPie theme the choice is ES's unless a system has its own style.

## Game carousel view

`CarouselGameListView`[^b-carousel-view]: the games in a carousel drawn like
the system view's[^b-carousel], with the detailed view's information
panel[^b-details]. Only a `batocera` theme can define it. The theme element
is `gamecarousel`; its properties are in the
[format reference](batocera-theme-format.md).

* **An item** is an instance of `<itemTemplate>`, else the game's media of
  `imageSource`, else its name. Items are made when first needed and
  dropped more than 16 places from the cursor; Batocera keeps all.
* **Storyboards**: `activate` on the selected item, `deactivate` on the one
  left, `scroll` on the others. An item whose storyboard sets its scale or
  opacity keeps them.
* **Moves**: up and down on a vertical carousel, left and right on a
  horizontal one, L1 and R1 by ten. The camera takes the short way around.
* **Other systems**: left and right on a vertical carousel, L2 and R2 on a
  horizontal one. The other buttons are the game lists'.
* **The panel** has the detailed view's elements, Batocera's `md_*` ones,
  theme files of one game and the preview of a folder.

## Game name decorations

`GameNameFormatter`[^b-formatter] adds marks to the names in game lists and
to the bindings `fullName`, `fullNameNoFavorite` and `fullNameNoTags`:

* a star before a favorite, a folder icon before a folder;
* the icons of the game's `tags`, before the name or after it (`ShowTags`);
* gun, wheel, trackball and spinner icons, achievements, save states,
  manual, each with its setting and a `<system>.` override;
* the flag of the game's region (`ShowFlags`), read from the file name when
  the metadata has none;
* the value of the sort: `[genre]`, `[times played]`, `[year]`, stars, game
  time, and in collections the system.

Batocera draws flags as glyphs of its font. Here they are pictures from
flag-icons[^flag-icons] (MIT), as tall as the capitals, drawn by the text
list where the glyph was. A code without a flag shows nothing. Grid tiles,
carousel items and bindings are texts, so they have no flag.

**With a RetroPie theme** Batocera's marks would change the lists of a theme
made for ES: a star instead of its heart[^es-textlist], folder icons,
trailing spaces that move centered names. So only the marks Batocera leaves
off by default[^b-settings] work, once turned on:

| Decoration | With a RetroPie theme |
|---|---|
| region flag, save state icon, manual icon | when turned on |
| tag icons | when `ShowTags` is `0` or `1`; empty or `auto` is off, where Batocera shows them |
| achievements, gun, wheel, trackball and spinner icons | never: their rows do nothing |
| star, folder icon, trailing spaces | never: ES's heart is kept |
| value of the sort, system in collections | never: ES's name and its ` [SYSTEM]` |

A game of a [RomM](batocera-romm.md) library that is not downloaded has a
cloud with every theme. Without any mark there is no formatter, and names
are ES's exactly.

## Moving through the systems

* **L2 / R2**: one system back or on.
* **Across the carousel, and L1 / R1** (`QuickSystemSelect`, on): the next
  manufacturer or hardware type when `SortSystems` sorts by it, else ten
  systems.
* **B**: when the systems are sorted by name, manufacturer, hardware or
  date and have metadata, a side bar lists the groups and moves to the one
  chosen. Without metadata B does nothing (ES).
* **Y**: a quick search. It filters the "all games" collection and opens
  it, or picks a random system when that collection is off. Held 500 ms, it
  picks a random system.
* **SELECT**: the quick access menu, which holds the screensaver ES starts
  with this button.
* **X** and **A** are ES's (random system, open); with netplay on, X shows
  its lobby on a Batocera installation.

The help bar has ES's prompts, with "quick access" on SELECT; the added
buttons are not listed. On a Batocera installation it has Batocera's.

A system shown inside a group is reached through its group, a custom
collection through the collections bundle.

## The system view as a grid or a text list

A `batocera` theme's `system` view shows the systems in a `<textlist
name="textlist">`, else in an `<imagegrid name="imagegrid">`, else in the
carousel[^b-sv-master]. The components are the game lists' (`control.rs`).

* **Place**: the carousel's by default, then the element's. The tiles and
  group headers are the `system` view's `gridtile` and `gridgroup`.
* **A tile** shows the system's logo, or the user's picture of the
  [`logos` folder](degauss-small-features.md), else its name.
* **Grid**: the directions, and L1 / R1 by the rows in view. L2 / R2 and
  `QuickSystemSelect` do nothing.
* **Text list**: the moves of a vertical carousel.
* **Groups**: `groupBy`, `groupBands` and `sortBy` change the order shown,
  not the systems'. With `groupBy`, B opens no side bar.
* **Extras** cross-fade over 350 ms unless the view says otherwise.
* **Help**: no CHOOSE prompt, as in Batocera.
* **Mouse**: a click selects, a second one opens, a drag scrolls.
* **Loading**: a fixed pool of tiles loads what it shows, under `MaxVRAM`.

L1 / R1 on the text list do not repeat while held, as on the carousel here;
a menu on top also pauses the control's videos. Batocera does neither.

## Controller and keyboard

* A button of a device without configuration opens the input configuration.
* The right stick changes the system volume by 5 % (`RightStickVolume`)
  and does not move the cursor. On a MiSTer it is Main_MiSTer's master
  volume. Pressing a stick plays the next song.
* **F5** reloads the resources, themes and views. **F9** shows the frame
  rate, unless the keyboard configuration uses the key.
* **Left Alt + Return** switches the SDL window between windowed and full
  screen, for this run only. The window is opened again, where Batocera
  changes it in place. Nothing on a MiSTer's framebuffer.
* ES's code to leave the Kid mode is always listened for: with
  `DisableKidStartMenu` that mode has no menu to unlock from.

## Reloads

* `reload_all_games(update_gamelists)` serves UPDATE GAMELISTS, the web
  API's `/reloadgames` and the reload after a storage change. It drops the
  file caches, closes every GUI, builds the systems again and shows the same
  view without a transition. The old collection manager must go after the
  new controller exists: its end takes its view out of the controller.
* When no system is left (a drive or a share is gone), the start's message
  is shown with QUIT.
* When network shares are mounted at boot, the game lists reload the same
  way (`on_boot_report`).
* `reload_all` installs the theme environment again, since the screen, the
  language or settings may have changed.

## Costs

Estimates for a DE10-Nano.

| Feature | Cost |
|---|---|
| Fast moves in the system view | a metadata lookup per system passed, a few us |
| Quick search | as opening the "all games" list |
| Media of a system newly focused | one background listing per media folder |
| Game carousel | the items in view and 2 to 5 around; no allocation per frame |
| Name marks | 10 to 50 ms for 5,000 games, when a list is filled |
| Region flags | one picture per flag shown, 1 to 2 KB |

## Batocera bugs fixed

* A backward jump of ten could leave a list shorter than ten.
* Names showed the year for the ascending date sort only, and the hours of
  play modulo 24.
* The carousel's `horizontal` gradient was drawn vertical (ES's system
  carousel had the same error).
* A custom view based on `gamecarousel` sized its logos with the screen
  instead of the carousel.
* Entering a folder kept the previous camera until the next move.
* A horizontal carousel's help said "up/down".
* A mapped F3, F5 or F9 also did its own action.

## ES bugs fixed

* `isUIModeFull` was true with `ForceKid`.
* A reload that found no system went to the first of an empty list and
  crashed.
* `reloadAll` in the system view went back to the system the view was
  opened on, with a spurious move; it stays on the one under the cursor.

[^es-vc]: RetroPie ViewController.cpp
[^es-sv]: RetroPie SystemView.cpp
[^b-vc]: Batocera ViewController.cpp
[^b-sv]: Batocera SystemView.cpp
[^notifications]: Batocera notifications, busy popup, UI-thread queue and splash screens
[^launch]: Batocera file data and launch
[^b-options]: Batocera GuiGamelistOptions.cpp
[^b-carousel-view]: Batocera CarouselGameListView.cpp
[^b-carousel]: Batocera CarouselComponent.cpp
[^b-details]: Batocera DetailedContainer.cpp
[^b-formatter]: Batocera GameNameFormatter.cpp
[^flag-icons]: flag-icons 7.6.0 (MIT)
[^es-textlist]: RetroPie TextListComponent.h
[^b-settings]: Batocera Settings.cpp
[^b-sv-master]: Batocera SystemView.cpp and SystemViewControlWrapper.h (master)
