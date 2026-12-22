---
type: Porting Notes
title: "Batocera system view, view controller and game list views (N5-N9, F7, C12, D19, E3, I5, M6, M7, M16, V1-V4)"
description: "How Batocera's system view navigation, quick search, transitions, startup system, lazy gamelist views, view choice, game carousel view, game name decorations, launch effects, UPDATE GAMELISTS reload, F5 reload, unconfigured pad and right-stick volume are re-implemented in the system view, the view controller, the game list views and the UI mode controller, with their costs on the DE10-Nano and the differences from ES and Batocera."
tags: [porting, batocera, views, system-view, view-controller, transitions, navigation, carousel, game-names]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T16:10:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: b-vc, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/ViewController.cpp, title: "Batocera ViewController.cpp" }
  - { id: b-sv, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/SystemView.cpp, title: "Batocera SystemView.cpp" }
  - { id: b-sv-master, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/master/es-app/src/views/SystemView.cpp, title: "Batocera SystemView.cpp and SystemViewControlWrapper.h (master, 2026-12-22)" }
  - { id: b-ui, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/UIModeController.cpp, title: "Batocera UIModeController.cpp" }
  - { id: b-settings, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/Settings.cpp, title: "Batocera Settings.cpp" }
  - { id: b-system, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: "Batocera SystemData.cpp" }
  - { id: b-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGamelistOptions.cpp, title: "Batocera GuiGamelistOptions.cpp" }
  - { id: es-vc, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/ViewController.cpp, title: "RetroPie ViewController.cpp" }
  - { id: es-sv, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/SystemView.cpp, title: "RetroPie SystemView.cpp" }
  - { id: es-ui, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/UIModeController.cpp, title: "RetroPie UIModeController.cpp" }
  - { id: b-carousel-view, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/gamelist/CarouselGameListView.cpp, title: "Batocera CarouselGameListView.cpp" }
  - { id: b-carousel, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/CarouselComponent.cpp, title: "Batocera CarouselComponent.cpp" }
  - { id: b-details, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/gamelist/DetailedContainer.cpp, title: "Batocera DetailedContainer.cpp" }
  - { id: b-formatter, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/gamelist/GameNameFormatter.cpp, title: "Batocera GameNameFormatter.cpp" }
  - { id: es-textlist, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/components/TextListComponent.h, title: "RetroPie TextListComponent.h" }
  - { id: flag-icons, resource: https://github.com/lipis/flag-icons/tree/ac7e0eb3259eb62aa6100c435607e2fe03896a97, title: "flag-icons 7.6.0 (MIT)" }
  - { id: resources, resource: /porting/core-resources.md, title: "Core resources porting notes" }
  - { id: notifications, resource: /porting/batocera-notifications.md, title: "Batocera notifications, busy popup, UI-thread queue and splash screens" }
  - { id: launch, resource: /porting/batocera-launch.md, title: "Batocera file data and launch" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Batocera system view, view controller and game list views

Wave 2b of the Batocera inventory[^features]: the system view's
navigation and quick search, the view controller's transitions, start,
gamelist views, launch and reloads; then the game carousel view (V1) and
the game name decorations (V4). Re-implemented from Batocera's
behavior[^b-vc][^b-sv], Batocera's behavior by default with no switch to
ES's[^decisions], on top of the ES port[^es-vc][^es-sv]. A RetroPie theme
keeps ES's rendering of the system view and of each transition style.

## Files

| File | Content |
|---|---|
| `src/app/views/view_controller.rs` | transitions, start, lazy views, view choice, launch, reloads, F5, unconfigured pad, right stick |
| `src/app/views/system_view.rs` | system view transitions, N5 navigation and side bar, F7 quick search, media preload |
| `src/app/views/system_view/control.rs` | the systems in a grid or a text list instead of the carousel |
| `src/app/views/ui_mode_controller.rs` | ES bug fixed in `is_ui_mode_full`, per-frame check without a copy |
| `src/core/settings.rs` | `TransitionStyle` and `StartupSystem` defaults |
| `src/core/components/carousel_component.rs` | V1: Batocera's `CarouselComponent`, generic over the item |
| `src/app/views/gamelist/carousel_game_list_view.rs` | V1: the `gamecarousel` view |
| `src/app/views/gamelist/game_name_formatter.rs` | V4: `GameNameFormatter`, the region flags |
| `src/app/views/gamelist/basic_game_list_view.rs`, `grid_game_list_view.rs` | V4: decorated names (all decorations with a `batocera` theme, the opt-in ones with a RetroPie theme) |
| `src/app/guis/gui_theme_configuration.rs` | V4: SHOW TAGS ICONS's default value with a RetroPie theme |
| `src/app/components/text_list_component.rs` | V4: an entry's image (the region flag) drawn with its text |
| `src/app/views/gamelist/game_binding.rs` | V4: `fullName` bindings; V1: the item templates' `grid` namespace |
| `resources/flags/*.svg` | the 22 region flags (flag-icons, MIT, `LICENSES/flag-icons.txt`) |

## What Batocera does by default

| Setting | ES | Batocera (MiSTerStation) |
|---|---|---|
| `TransitionStyle` | `fade` | `auto` |
| `GameTransitionStyle` | (none) | `auto` |
| `StartupSystem` | `""` | `lastsystem` |
| `StartupOnGameList` | (none) | `false` |
| `PreloadUI` | (none: ES always preloads) | `false` |
| `RightStickVolume` | (none) | `true` |
| `DefaultGridSize`, `<system>.defaultView`, `<system>.gridSize` | (none) | `""` |
| `ShowFlags`, `ShowTags` | (none) | `""` (no flag; tags before the name) |
| `ShowGunIconOnGames`, `ShowWheelIconOnGames`, `ShowTrackballIconOnGames`, `ShowSpinnerIconOnGames`, `ShowCheevosIcon` | (none) | `true` |
| `ShowSaveStates`, `ShowManualIcon` | (none) | `false` |

The two ES keys whose default changes are in
`settings::BATOCERA_DEFAULTED_KEYS`: the reference test compares the rest
of the settings logic with ES's defaults and records these as documented
deviations (`tests/es_reference_settings.rs`).

## Transitions (M6, M7)

* View transitions (`view_transition_style`)[^b-vc]: `TransitionStyle`;
  `auto` or empty is the theme's `<theme defaultTransition>` when set
  (Batocera dialect only), else `slide`; `fade & slide` is `slide`; the
  `instant` power saver forces `instant`. Each style then plays ES's
  animation unchanged.
* System view (`system_view_transition_style`)[^b-sv]: `auto` is the
  theme's system view transition (`<view name="system"
  extraTransition>`, else the carousel's `<defaultTransition>`) when it is
  `instant`, `fade`, `slide` or `fade & slide`, else `slide`. ES's system
  view has no `fade & slide`: with a RetroPie theme it plays ES's fade.
  With a `batocera` theme, and on a Batocera installation, the styles
  play as Batocera's: theme speeds and direction, the extras
  cross-fading (`fade`, `fade & slide`), the old system's extras kept
  until the end (see the [theme rendering notes](batocera-theme-rendering.md),
  "System view"). The `instant` power saver stops the carousel from
  moving (Batocera).
* Game launch (`game_transition_style`): `GameTransitionStyle`, `auto`
  following `TransitionStyle`, whose `auto` is `fast slide`. Durations
  (out, back): `fade` 800/800, `fast fade` 400/800, `slide` 1500/600,
  `fast slide` 750/600, `instant` 10/10, with ES's fade and zoom
  animations.
* With a RetroPie theme and `auto`, everything slides: that is Batocera's
  default behavior, rendered by ES's slide.

## Launch (E3, E13 wiring)

* E3: before the effect, `FileData::is_extension_compatible()` (one string
  compare per launch); a file the emulator or core cannot read asks
  "WARNING: THE EMULATOR/CORE CURRENTLY SET DOES NOT SUPPORT THIS GAME'S
  FILE FORMAT. DO YOU WANT TO LAUNCH IT ANYWAY?" (YES launches without the
  check).
* The launch splash: `game.show_launch_splash()` before the effect; while
  the input is locked for the launch, the fade draws
  `window::render_splash_screen(fade, false)` instead of black (black with
  `HideWindow`); `window::close_splash_screen()` at the end of the return
  effect[^notifications][^launch].
* `window::stop_notification_popups()` where ES calls
  `stopInfoPopup()` (the window has no ES popup slot: see the
  [notifications](batocera-notifications.md)).

## Start and last system (C12)

* `go_to_start`: `StartupSystem` `lastsystem` reads `LastSystem`; a found
  system (not shown inside a group) opens in the system view, or its
  gamelist with `StartupOnGameList`; else the first visible system, the
  same way. ES opened the requested system's gamelist and the first
  system's view.
* `save_state()` (Batocera's `ViewController::saveState`): with
  `lastsystem`, the system shown (the system view's cursor, or the
  gamelist's system) goes to `LastSystem`, and the settings are saved
  only when it changed. Batocera calls it at exit; MiSTerStation also
  calls it at each launch, since a MiSTer is usually switched off while a
  core runs.
* A missing explicit `StartupSystem` is still cleared (ES); `lastsystem`
  is kept.

## Lazy gamelist views (M16)

* `preload()` makes every view only with `PreloadUI` (skipping the systems
  the system view does not show); otherwise it only resets every system's
  filters (the kid / kiosk filters the system view's visibility depends
  on, which ES set while preloading). A view is made when first shown.
* `reload_all` reloads every system's theme and filters (what ES did for
  its preloaded views) but makes again only the gamelist shown (with its
  cursor and first visible row); with `PreloadUI`, every view made before.
* ES's slide rollover placed the view after the last one using the number
  of views (one per system once preloaded): it now uses the number of
  systems, the same value.
* `render`: without a transition only the current view is drawn
  (Batocera); the others are off screen (at most touching its edges), so
  the pixels are ES's. During a transition ES's clipping loop runs.
* `find_game_list_view(system)`: the view if made (Batocera's
  `getGameListView(system, false)`), for callers that only notify a view.

## View choice (V2, V3)

`choose_game_list_view(system)`[^b-vc][^b-options]:

1. `GamelistViewStyle`; with a Batocera theme, a view the theme lacks is
   `automatic` (a RetroPie theme gets the view asked for, as in ES).
2. The system's own style (`<system>.defaultView`) wins when the theme has
   that view; its grid size is `<system>.gridSize`, else `DefaultGridSize`
   unless the system style differs from the global one.
3. `automatic` is the theme's `defaultView` when it has that view.
4. A custom view is made from its base view (`custom_view` names it).
5. `detailed` with another `defaultView` falls back to the media
   heuristic; `grid` / `video` need the view in a Batocera theme.
6. ES's heuristic otherwise: video view when a game has a video and the
   theme a video view, detailed when a game has a thumbnail, else basic
   (stopping at the first thumbnail when the theme has no video view).

`system_view_mode`, `system_grid_size_override` and
`set_system_view_mode` read and write the per-system settings (the
gamelist options menu stores them; `automatic` and a zero size are stored
empty). With a RetroPie theme the choice equals ES's unless a per-system
style is set.

`gamecarousel` (V1) is chosen like `grid` and `video` in a Batocera
theme: only when the theme has that view[^b-vc] (a RetroPie theme cannot
define it, so it never gets it). GAMELIST VIEW STYLE offers it when the
theme has it.

## Game carousel view (V1)

`CarouselGameListView`[^b-carousel-view] is a game list whose games are a
carousel drawn like the system view's (`CarouselComponent`[^b-carousel]),
with the detailed view's info panel (Batocera's `DetailedContainer` in
its detailed mode[^b-details]).

* The carousel: element `gamecarousel` of the view (default at 20% of
  the height, full width, 80% high; z-index 20). Properties: `type`
  (`horizontal`, `vertical`, `vertical_wheel`, `horizontal_wheel`;
  default vertical), `logoSize` and `logoPos` (relative to the
  carousel), `logoScale` (1.2), `logoRotation` (7.5) and
  `logoRotationOrigin` (-5 0.5) of the wheels, `logoAlignment`,
  `maxLogoCount` (3), `color` / `colorEnd` / `gradientType`,
  `minLogoOpacity` (0.5), `scaledLogoSpacing` (horizontal: the items
  beside the selected one move away by that share of its growth),
  `transitionSpeed` (500 ms), `defaultTransition`, `scrollSound`,
  `imageSource` (`thumbnail` by default; `image`, `marquee`, `fanart`,
  `titleshot`, `boxart`, `cartridge`, `boxback`, `mix`, or `text`).
* An item shows an instance of the carousel's `<itemTemplate>` when it
  has one (bound to the game, with `{grid:label}` the decorated name,
  `{grid:h}` / `{grid:y}` the item's ratios; a template binding
  `{game:favorite}` gets the name without its star), else the game's
  media of `imageSource` (element `gamecarouselLogo`: color, alignment,
  visibility) when the file exists, else its name (element
  `gamecarouselLogoText`; large font, medium on small screens).
* Storyboards: the selected item plays `activate`, the one left
  `deactivate`, the others `scroll`; when the view is shown, `activate`
  (or the default one) on the selected item and `scroll` (or the default
  one) on the others. Items with a scale or opacity storyboard keep
  their own values (the carousel does not scale or fade them then).
* Moves: up / down on vertical carousels, left / right on horizontal
  ones, L2 / R2 when the game list does not take them, L1 / R1 by ten
  (wrapping, nothing on ten items or less); the camera slides the short
  way around with Batocera's ease (`easeOutQuint`) during
  `transitionSpeed`, or jumps (`instant` with `MoveCarousel` off or the
  `instant` power saver). `TransitionStyle` `auto` is the carousel's
  `defaultTransition` when it is one of the four styles, else `slide`.
* Quick system select: left / right on a vertical carousel, L2 / R2 on a
  horizontal one (left / right move it). The other buttons are the game
  lists' (Batocera's A, B, X, Y, Select).
* The info panel: `md_image` (made by default, at the detailed view's
  place), `md_thumbnail`, `md_marquee`, the labels and values, `md_name`,
  `md_description`, Batocera's `md_*` elements, per-game theme files and
  folder preview (V9, V10, V12), with the detailed view's fades;
  `md_video` only when the theme has a visible one. The launch effect
  starts from the video, else the image, else the thumbnail.
* The names are the formatter's (V4) without the region flag (an item
  is a text or an image).

## Game name decorations (V4)

`GameNameFormatter`[^b-formatter] decorates the names of the game lists
(text list, grid tiles, game carousel) and the `fullName`,
`fullNameNoFavorite`, `fullNameNoTags` bindings:

* favorites (outside the favorites and recent collections) start with a
  star (U+F006), folders with a folder (U+F07C); a game's name ends with
  two spaces then its icons;
* `ShowTags` (`0` or empty: before the name, `1`: after, `2`: none): the
  icons of the game's `tags` (Batocera's metadata);
* gun, wheel, trackball and spinner icons (D34 tables; not in the system
  of the same name), achievements (with RetroAchievements on, a system
  supporting them, a game with a `cheevosId`), save states
  (`ShowSaveStates`), manual or magazine (`ShowManualIcon`), each with
  its `<system>.` override;
* `ShowFlags` (`1`: before everything, `2`: after the icons): the flag of
  the game's languages and region (`LangInfo::getFlag`, detected from the
  file name when the metadata has none, D8);
* the value of the sort: `[genre]`, `[times played]`, `[developer]`,
  `[publisher]`, `[players]` before the name, rating stars after it,
  `[year]` (`[????]` without a date) for the release date sorts,
  `[hh:mm:ss]` / `[mm:ss]` of game time after it, and the system (`[nes]`
  before or after) in collections with `CollectionShowSystemInfo`
  (replacing ES's ` [NES]`). ES's metadata defaults are values
  (`unknown` genre, developer, publisher): Batocera's "Unknown" shows only
  for an empty value.

Region flags: Batocera draws them as glyphs of its font. Here they are
the 22 flags of Batocera's set taken from flag-icons[^flag-icons] (MIT,
unmodified, `resources/flags/<code>.svg` under Batocera's codes: `uk` is
`gb`, `sw` is `se`, `wr` is the United Nations' flag), drawn by the text
list as an image at the height of the font's capital letters (4:3) where
the glyph was, scrolling with the marquee; resource SVGs go through the
SVG raster cache[^resources]. A code without a flag shows nothing (like
Batocera's missing glyph). `md_flag` uses the same files. Texts without
images (grid tiles, carousel items, bindings) have no flag.

**RetroPie themes: only the opt-in decorations.** Batocera's defaults
would change a RetroPie game list: ES draws a favorite with no mark
unless the theme sets `favoriteIconVisible` (then a heart
image)[^es-textlist], where Batocera writes a star before the name;
folders get an icon; names get two trailing spaces (which move centered
and right-aligned names); arcade gun, wheel, trackball and spinner games
get icons. The owner decided[^decisions] that with a RetroPie theme only
the decorations Batocera leaves off by default[^b-settings] apply, once
the user turns them on, so nothing changes by default and the RetroPie
game list renders as in ES (screen comparisons and strict reference tests
unchanged); a `batocera` theme keeps all of Batocera's behavior.

| Decoration (row) | Batocera's default | With a RetroPie theme |
|---|---|---|
| region flag (SHOW REGION FLAG, `ShowFlags`) | off | applies when set (before or after the name) |
| save state icon (SHOW SAVESTATE ICON, `ShowSaveStates`) | off | applies when set |
| manual icon (SHOW MANUAL ICON, `ShowManualIcon`) | off | applies when set |
| tag icons (SHOW TAGS ICONS, `ShowTags`) | on: an empty `ShowTags` (Batocera's `auto`) is "before the name" | applies only when set by hand: `0` (the per-system BEFORE NAME) or `1` (AFTER NAME); empty or `auto` is off, and the row's default value reads NO |
| achievements icon (SHOW RETROACHIEVEMENTS ICON, `ShowCheevosIcon`) | on (with RetroAchievements on) | never: the row does nothing |
| gun, wheel, trackball, spinner icons (SHOW GUN / WHEEL / TRACKBALL / SPINNER ICON) | on | never: the rows do nothing |
| favorite star, folder icon, two trailing spaces | always | never: ES's heart (`favoriteIconVisible`) is kept |
| the sort's value (`[genre]`, `[year]`, rating stars, game time...), the system's place in collections (`CollectionShowSystemInfo`) | always | never: ES's name, with its ` [SYSTEM]` suffix in collections |

With a RetroPie theme the spaces Batocera keeps around a flag and before
the icons appear only with a flag or an icon: a name without any
decoration is ES's exactly (Batocera keeps a space for a code without a
flag, and the two trailing spaces always). The tag rule is the one
departure from "the rows Batocera leaves off": tags are on by default in
Batocera, so with a RetroPie theme they follow the decision's list
(opt-in) and Batocera's global "before the name" value, which is its
default, cannot be told apart from "unset"; a per-system BEFORE NAME
(`<system>.ShowTags` = `0`) or AFTER NAME turns them on.

`GameNameFormatter::for_list` gives no formatter with a RetroPie theme
and the opt-in decorations off: the list takes ES's names directly (no
cost per entry). Grid tiles and carousel items have no flag (a text has
no image); the `fullName` bindings exist only in `batocera` themes and
always get all of Batocera's decorations (`GameNameFormatter::batocera`).

## System view navigation (N5) and quick search (F7)

* L2 / R2 (`lefttrigger` / `righttrigger`): one system back / on.
* With `QuickSystemSelect` (ES's default: on), down / up on a horizontal
  carousel (right / left on a vertical one), and L1 / R1 (`leftshoulder` /
  `rightshoulder`, ES's `pagedown` / `pageup`): the first system of the
  next / previous manufacturer when `SortSystems` is `manufacturer`, of
  the next / previous hardware type for `hardware` / `hardware-year`
  (only when `es_systems.cfg` has system metadata), else ten systems.
* B: with system metadata and `SortSystems` `alpha`, `manufacturer` /
  `subgroup`, `hardware` / `hardware-year` or `releaseDate`, a side bar
  (a `GuiSettings` without buttons on the left, a third to a half of the
  screen wide, full height) lists the groups (GO TO LETTER /
  MANUFACTURER / HARDWARE / DECADE), each with its systems as description,
  the current one selected; choosing one moves to its first system and
  closes the bar. Without metadata B does nothing (ES).
* Y: a quick search (`GuiTextEditPopup`: the on-screen keyboard with
  `UseOSK`) filtering the "all games" collection by the text, then opening
  its gamelist; when that collection is off, a random system. A long press
  (500 ms) picks a random system; the press wakes the main loop once after
  the hold time (`power_saver::wake_in`), nothing runs while Y is up.
* ES's X (random system), A, Ctrl-R and Select (screensaver) are kept;
  Batocera's Select quick access menu is not taken (ES's screensaver
  control stays, inventory section 28).
* The help bar keeps ES's prompts (the new buttons are not listed) so the
  system view renders as in ES.

## The system view as a grid or a text list

A `batocera` theme's `system` view may show the systems without the
carousel[^b-sv-master]: in a text list when it has a `<textlist
name="textlist">`, else in an image grid when it has an `<imagegrid
name="imagegrid">` (canvas's default layout); no other layout exists in
Batocera. RetroPie themes and themes with neither keep the carousel, at
the cost of one test per call. The code is `system_view/control.rs`; the
two components are the game lists' (text list and image grid, see the
[rendering notes](batocera-theme-rendering.md), "Grid groups").

* **Place**: the carousel's by default (z-index 40), then the element's
  properties. The grid's tiles, and its group headers, are the `system`
  view's `gridtile` and `gridgroup` elements. A tile shows the system's
  `image` (the theme's `logo` path, or the user's picture of the
  [`logos` folder](degauss-small-features.md)), and its name over the
  default picture without one. `<itemTemplate>`s read `{grid:label}` and `{system:...}`.
* **Grid**: the directions, held or not; L1 / R1 by the rows in view (the
  columns of a horizontal grid), which stop at the ends while one tile
  wraps. L2 / R2 and `QuickSystemSelect` do nothing.
* **Text list**: a vertical carousel: up / down and L2 / R2 by one,
  right / left (`QuickSystemSelect`) and R1 / L1 to the next or previous
  manufacturer or hardware type, else by ten.
* **Groups** (upstream 03b7455a): `groupBy` with a system property
  (`manufacturer`, `hardwareType`, `releaseYear`...), `groupBands` and
  `sortBy` change the order shown; the systems keep theirs (the extras,
  the side bar's groups). With `groupBy` set, B opens no navigation bar
  and its help prompt is left out (cc7327e3).
* **Extras**: they cross-fade over 350 ms unless the view's
  `extraTransition*` say otherwise; bindings, storyboards, videos, info
  bar and `system-selected` are the carousel's.
* **Help**: no CHOOSE prompt, as in Batocera (only its carousel has one).
* **Mouse**: a click selects, a second one opens, a drag scrolls, the
  wheel moves by a row, as in the game lists.
* **Loading**: no logo is made; the grid's fixed pool of tiles (the rows
  in view and two on each side) loads what it shows, under `MaxVRAM`, on
  the loader thread with `AsyncImages`, else the tiles in view first.
  After a game, the visible tiles' pictures come back first.

Differences from Batocera: L1 / R1 on the text list and the `prev` /
`next` actions do not repeat while held (as on the carousel here); the
screensaver and a menu on top pause the control's videos too; the groups'
own differences are in the rendering notes. Not measured on the
DE10-Nano.

## Controller input (N7, N9, I5)

* I5: a button or hat of a device without configuration (or any key of an
  unconfigured keyboard) opens the input configuration
  (`GuiDetectDevice`, not first run).
* N7: F5 unloads and reloads the resources, then reloads the themes and
  views (`reload_all(true)`), after the current event.
* N9: with `RightStickVolume`, right stick up / down (`rightanalogup` /
  `rightanalogdown`) changes the system volume by 5 % (clamped, stored as
  `audio.volume`); the stick no longer moves the cursor. On a MiSTer the
  volume is Main_MiSTer's master volume. L3 / R3 (next song) waits for the
  music service (wave 3).
* ES's passkey listening is kept in the controller (Batocera only listens
  in its unlock popup): with ES's `DisableKidStartMenu` the Kid mode has
  no menu to unlock from.
* Alt+Return (upstream 9f961039[^upstream]): with the left Alt key held
  (`alt_pressed`, set and cleared by its keyboard events), Return toggles
  the SDL window between windowed and full screen (a window becomes a
  borderless window as large as the desktop, SDL's
  `FULLSCREEN_DESKTOP`; a full screen becomes a window of its size; the
  next toggle gives the configuration back). The input is consumed. The
  main loop opens the window again in the other mode and rebuilds the
  views when the screen size changed (`es_main::request_full_screen_toggle`,
  `PlatformState::toggle_full_screen`); Batocera changes the window's
  mode in place and lays the views out again on the resizable window's
  `SDL_WINDOWEVENT_RESIZED`. Nothing on the framebuffer (MiSTer) or the
  development window. Not saved: the next start uses `Windowed` again,
  as Batocera.
* F9 (upstream 9f961039): shows or hides the frame rate (`DrawFramerate`,
  not saved), unless the keyboard configuration maps F9 (as F3 and F5
  here: Batocera bug fixed, a mapped key also did its ES input).

## Reloads (D19, F5, boot)

* `reload_all_games(update_gamelists)` (UPDATE GAMELISTS): after the
  current event, `file_system_util::reset_exists_cache()` and the listing
  cache, then (with `update_gamelists`) `gamelist::UpdateGamelists::begin()`
  held over the whole reload; every GUI closed, the controller, the
  collection manager and the systems rebuilt (`SystemData::load_config`),
  then the same system and view (system view or gamelist) shown without a
  transition. Batocera's order: the old controller deleted, the new one
  made, then the old collection manager deleted (its destructor takes the
  custom collections bundle's view out of `ViewController::get()`, the
  new controller) and a new one made. The web API's `/reloadgames`, the
  menus' UPDATE GAMELISTS and the reload after a storage merge or format
  all go through it. Port bug fixed: the collection manager was deleted
  before the new controller existed, so every such reload panicked
  ("ViewController::init not called") once the bundle was loaded (found
  on the Batocera cabinet). When no system is left (the drive or the share is gone),
  start-up's error ("WE CAN'T FIND ANY SYSTEMS!", or the invalid
  `es_systems.cfg` one) is shown with QUIT (`es_main::reload_system_config_file`),
  as is done when the collection options rebuild the systems.
* `reload_all` installs the theme environment again
  (`es_main::install_theme_environment()`: screen, language and settings
  may have changed) and parses the theme files once for all systems
  (`theme_data::FileCacheScope`).
* `on_boot_report(report)` (feature `mister-system`): when the MiSTer boot
  tasks mounted network shares (`BootReport::shares_mounted()`), the game
  lists are reloaded the same way (without the gamelist update).

## Navigation into groups and the collections bundle (N8)

`go_to_system_view` selects a system shown inside its group through the
group system, and a collection that is not in the system list through the
custom collections bundle. Reopening a collection folder inside the bundle
from `go_to_game_list` needs a "move to folder" on the gamelist views
(see Integration).

## Batocera bugs fixed

* `_moveCursorInRange`: a backward jump of ten could leave the range on
  lists shorter than ten (only forward jumps were guarded); jumps of the
  list's size or more do nothing either way.
* `GameNameFormatter`: the year was shown for the ascending release date
  sort only (`RELEASEDATE_ASCENDING` listed twice, the descending one
  never); both show it.
* `GameNameFormatter`: the game time took the hours modulo 24 (25 hours
  of play showed `[01:00:00]`); the hours are the total.
* `CarouselComponent`: `gradientType` `horizontal` drew a vertical
  gradient (inverted string compare); as ES's system carousel.
* `CarouselComponent`: a custom view based on `gamecarousel` sized
  `logoSize` / `logoPos` with the screen instead of the carousel.
* `CarouselComponent`: a cleared list (a folder entered or left) kept the
  camera of the previous list, so the new one was drawn around that place
  instead of its cursor until the next move; the camera starts at the
  first item.
* `CarouselGameListView`: a horizontal carousel's help said "up/down:
  choose"; it says "left/right".

## ES bugs fixed

* `isUIModeFull` was also true with `ForceKid` (Batocera's fix).
* A reload of the systems that found none (Batocera's `reloadAllGames`,
  the collection options' `reloadSystems`) went to the first system of
  an empty list (a crash), and the menus' help style read a null system;
  the error of start-up is shown with QUIT, and the help style is the
  default one without a system.
* `reloadAll` in the system view returned to the system the view was
  opened on, not the one under the cursor, and moved the camera to the
  first system's place (a spurious transition); it now keeps the system
  under the cursor and its place (Batocera's `getSelectedSystem`).

## Differences from ES

* Defaults above; lazy views; start in the system view; launch splash;
  the right stick changes the volume; F5 reloads; an unconfigured pad
  opens the configuration; B, Y, L1/R1, L2/R2 and up/down act in the
  system view.
* `monitor_ui_mode` compares the setting in place instead of copying it
  every frame.
* With a `batocera` theme: the `gamecarousel` view and Batocera's
  decorated names (with a RetroPie theme, ES's names).

## Cost on the DE10-Nano (estimates)

| Feature | When used | When unused |
|---|---|---|
| Lazy views | startup: no gamelist view built (ES: one per system, about 50-150 ms and 0.2-1 MB per system with media); a view is built on first entry | n/a |
| `reload_all` | one view made again instead of all | n/a |
| Render of the current view only | saves the system view's and neighbors' draw calls per frame | n/a |
| Transition resolution | three settings reads per transition | nothing per frame |
| N5 fast moves / side bar | one metadata lookup per system per press (a few µs); the side bar is a menu of tens of rows | one bool test per input |
| F7 quick search | the "all games" gamelist rebuilt with the filter (like opening it) | a `MultiStateInput` (two fields); one `wake_in` per Y press |
| E3 | one string compare per launch | n/a |
| C12 `save_state` | one settings save per launch when the system changed | one settings read |
| N9 volume | one mixer write (or one `MiSTer_cmd` line) per stick push | two input tests per input |
| I5 | one GUI | one bool test per input |
| D19 / boot reload | a full system load (as startup) | nothing |
| Media listings (V14) | one background `readdir` per media folder of a newly focused system | nothing |
| Game carousel (V1) | the items around the cursor made when first needed: the visible ones plus a buffer of 2 to 5 (an image component, a text or a template instance: a few hundred bytes to a few KB each); images loaded in the background, one cached `exists` per item made; items further than 16 from the cursor dropped (Batocera keeps every item shown), so memory stays bounded; per frame the drawn items (3 + 4 to 6) and the live items' update, no allocation | not built (only Batocera themes have it) |
| Name formatter (V4) | one formatter (about 15 setting reads) per list populate, then per name a few concatenations (a few µs; 10-50 ms for 5,000 games on the A9, at populate only); the gun / wheel tables loaded once (D34) and cached per game; save states and flags looked up only when their setting is on; with a RetroPie theme only the opt-in decorations (no gun / wheel lookup) | a RetroPie theme with the opt-in decorations off: about 6 setting reads per populate, no formatter, ES's names |
| Region flags (V4) | one image per flag shown, rasterized once per text height (1-2 KB of pixels each, shared through the SVG raster cache); 126 KB of SVG on the SD card | nothing loaded |
| `fullName` bindings (V4) | one formatter per bound game, per cursor change | none |

## Integration (other modules)

Done in the [integration pass](batocera-integration.md): `save_state` at exit, `on_boot_report`,
UPDATE GAMELISTS and START ON SYSTEM in the main menu, the per-system
view style, `custom_view` (`set_theme_name`), the collection manager
notifying only the views made, SELECT's QUICK ACCESS. Done since: the
grid size (`GridGameListView::set_grid_size_override`), N8's
`move_to_folder`, and the TRANSITION STYLE, GAME LAUNCH TRANSITION and
PRELOAD UI ELEMENTS ON BOOT rows (`gui_menu.rs`).

Done since: the game carousel view (V1) and the name decorations (V4),
with the opt-in decorations on RetroPie themes (see "Game name
decorations"). The mouse on the game carousel (Batocera's click, drag and wheel) came with I8 (see the [input notes](batocera-input.md)).

## Tests

`view_controller.rs` and `system_view.rs` tests: transition resolution
(view, system view, launch), fast launch effects and the splash, E3
warning, last system start and save, group / collection redirects, grid
sizes and per-system styles, the view choice with Batocera and RetroPie
themes, unconfigured pads, the right stick, F5, lazy views and
`reload_all`, the slide rollover with lazy views, UPDATE GAMELISTS, L2/R2,
fast moves with and without metadata, the side bar, Y quick search and
random, the reload of every game with the collections calling the real
controller (`collection_system_manager::use_real_view_controller`);
`ui_mode_controller.rs`: `ForceKid` is not full.

V1 and V4: `carousel_component.rs` (theme properties, input per
orientation and page moves, the camera's short way, lazy items and their
bounded window, item templates bound with their label),
`carousel_game_list_view.rs` (decorated names, moves, quick system
select, prompts, folders, removal), `game_name_formatter.rs` (marks,
trailing spaces, sort annotations, flags, tags and icons with a Batocera
theme; with a RetroPie theme ES's names by default, the on-by-default
decorations off even when their rows are set, and the opt-in flags,
tags, manual and save state icons), `basic_game_list_view.rs` (Batocera
names and flags; RetroPie names unchanged by default, the region flag
when turned on, ES's heart kept), `gui_theme_configuration.rs` (SHOW
TAGS ICONS's default value per theme dialect), `text_list_component.rs` (flags before and after the
text), `game_binding.rs` (`fullName`, the `grid` namespace),
`view_controller.rs` (the `gamecarousel` choice).

[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^b-vc]: Batocera ViewController.cpp
[^b-sv]: Batocera SystemView.cpp
[^b-sv-master]: Batocera SystemView.cpp and SystemViewControlWrapper.h (master)
[^b-options]: Batocera GuiGamelistOptions.cpp
[^es-vc]: RetroPie ViewController.cpp
[^es-sv]: RetroPie SystemView.cpp
[^b-carousel-view]: Batocera CarouselGameListView.cpp
[^b-carousel]: Batocera CarouselComponent.cpp
[^b-details]: Batocera DetailedContainer.cpp
[^b-formatter]: Batocera GameNameFormatter.cpp
[^b-settings]: Batocera Settings.cpp
[^es-textlist]: RetroPie TextListComponent.h
[^flag-icons]: flag-icons 7.6.0 (MIT)
[^resources]: Core resources porting notes
[^notifications]: Batocera notifications, busy popup, UI-thread queue and splash screens
[^launch]: Batocera file data and launch
[^upstream]: Batocera upstream review, December 2026
