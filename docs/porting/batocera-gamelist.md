---
type: Porting Notes
title: "Batocera game list views"
description: "What Batocera adds to the game lists: the buttons and their long presses, search, letter jumps, the parent folder, the game panel's extra pictures, folder previews, themes per game and values bound to the selected game."
tags: [batocera, gamelist, views, buttons, long-press, search, favorites, letters, themes, bindings]
status: draft
sources:
  - { id: theme, resource: /porting/batocera-theme.md, title: "Batocera theme dialect: parsing and parsed-data API" }
  - { id: launch, resource: /porting/batocera-launch.md, title: "Batocera file data and launch" }
  - { id: b-isgl, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/gamelist/ISimpleGameListView.cpp, title: "Batocera ISimpleGameListView.cpp" }
  - { id: b-basic, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/gamelist/BasicGameListView.cpp, title: "Batocera BasicGameListView.cpp" }
  - { id: b-detailed, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/gamelist/DetailedContainer.cpp, title: "Batocera DetailedContainer.cpp" }
  - { id: b43-detailed, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/views/gamelist/DetailedContainer.cpp, title: "Batocera 43.1 DetailedContainer.cpp (initMDValues, the description)" }
  - { id: b43-text, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/TextComponent.cpp, title: "Batocera 43.1 TextComponent.cpp (onTextChanged, update, buildTextCache)" }
  - { id: b-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp" }
  - { id: b-binding, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/BindingManager.cpp, title: "Batocera BindingManager.cpp" }
  - { id: b-ilist, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/IList.h, title: "Batocera IList.h" }
  - { id: es-isgl, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/views/gamelist/ISimpleGameListView.cpp, title: "RetroPie ISimpleGameListView.cpp" }
  - { id: es-basic, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/views/gamelist/BasicGameListView.cpp, title: "RetroPie BasicGameListView.cpp" }
---

# Batocera game list views

ES's game lists launch a game, page through letters and show one panel.
Batocera's do much more with the same buttons, and let a theme show more
about the selected game. MiSTerStation's lists behave as
Batocera's[^b-isgl][^b-basic][^b-detailed]. RetroPie themes still render
as in ES: what a theme drives exists only for themes in Batocera's
dialect[^theme].

| What | Rust |
|---|---|
| Buttons, long presses, help prompts | `SimpleGameListView::{simple_input, simple_update_long_presses, simple_get_help_prompts}` (`i_simple_game_list_view.rs`) |
| Random game, text filter, favorites only | `move_to_random_game`, `show_quick_search`, `toggle_favorites_filter` |
| Letter jumps | `get_entries_letters`, `move_to_letter`, `move_to_letter_by_offset`, `name_letter` |
| Theme and mouse actions | `SimpleGameListView::on_action` |
| Parent folder entry | `ISimpleGameListView::{create_parent_folder_data, shows_parent_folder}`, `basic_populate_list`, `launch_selected_game` |
| Breadcrumb | `ISimpleGameListView::{folder_path, update_folder_path}`, `game_binding::bread_crumb_path` |
| Panel during fast scrolling | `detailed_game_list_view::is_scrolling_without_medias` |
| Folder preview | `batocera_details::{folder_preview, folder_images, FolderGrid}`, `detailed_game_list_view::show_folder_preview` |
| Video of the detailed view | `DetailedGameListView::apply_video_theme`, `batocera_details::{detailed_view_has_video, md_media_flags}` |
| Extra pictures and texts | `batocera_details::BatoceraDetails` |
| Themes per game | `BatoceraPanel::per_game_theme`, `BatoceraDetails::per_game_theme_file` |
| Bindings | `game_binding::GameBindingSource`, `SimpleGameListView::update_theme_extras_bindings` |
| Deletion | `basic_remove`, the grid's `remove`: `FileData::delete_game_files`[^launch] |
| Services of other modules | `gamelist::hooks` |

## Buttons

| Button | Short press (on release) | Long press (500 ms) |
|---|---|---|
| A | launch; enter a folder; on `. .`, back to the folder above | game menu (`GameOptionsAtNorth`: save states) |
| X | save states (`GameOptionsAtNorth`: game menu) | toggle favorite; kid mode: save states (game menu with `GameOptionsAtNorth`) |
| Y | FILTER GAMES BY TEXT | random entry among the displayed ones |
| Select | game list options (not in kid mode, not during a relevance search) | favorites only / every game |
| B | back (folder, then the system view; a group child goes to its group) | |
| L3 (`leftthumb`) | save states | |
| L2 / R2 (`lefttrigger` / `righttrigger`) | previous / next system; with `QuickJumpLetter`, previous / next letter | |

* Short presses act on the release (`MultiStateInput`), or a long press
  could not be told apart; ES launches on the press[^es-isgl]. The press
  of a watched button arms `power_saver::wake_in(HOLD_TIME)`: the main
  loop runs one frame after 500 ms, and none while the button is held.
* The view takes `select` before ES's `IGameListView::input`. Ctrl-R
  (debug reload) works as in ES.
* While a custom collection is being edited, Y adds or removes the game as
  in ES, and its prompt shows the collection's name. Long X always toggles
  the favorites, as in Batocera.
* L2 and R2 have ES's input names, so `es_input.cfg` stays compatible.
* The help prompts are Batocera's in every view[^es-basic]: `left/right`
  SYSTEM (only for the views whose quick select is left/right) and
  `up/down` CHOOSE above a 1.4 screen ratio, BACK, A's hold action,
  OPTIONS, X (SAVESTATES/FAVORITE, GAME OPTIONS/FAVORITE or FAVORITE), Y
  SEARCH/RANDOM. Their order is Batocera's on a Batocera installation or
  with a `batocera` theme, ES's elsewhere (see
  [theme rendering](batocera-theme-rendering.md), "Menu behaviors").
* **Letters**: the first character in upper case, in any alphabet; the
  initial consonant of a Hangul syllable, a Hangul consonant itself (the
  vowels have no letter). `move_to_letter` keeps Batocera's search: the
  first entry of the last run of the letter, scanning backwards.
* **Text filter**: `GuiTextEditPopup` (the on-screen keyboard with
  `UseOSK`) starts with the current filter; OK sets it on the root
  system's index and reloads the view. Favorites only sets or clears the
  favorites filter of the system (a group child's group) the same way.
* **Random game**: among the entries shown, so it stays in the folder and
  respects the filters. ES's X takes any game of the system.

## Actions

`on_action(name)` is what a theme element's `onclick` action or a mouse
click runs ([input notes](batocera-input.md)): `back`, `options`,
`gameoptions`, `launch`, `search`, `savestates`, `favorite` (the
favorites-only toggle), `random`, and `video`, `manual`, `map`, `medias`,
`cheevos`, given to the registered media viewer. It returns false for an
unknown action.

## Parent folder entry and breadcrumb

* With the system's `ShowParentFolder` (on by default) and inside a
  folder, the list starts with `. .` (folder color), the first game being
  selected. The entry is a `Placeholder` with path `..`, so everything
  treats it like ES's placeholder. Its description is "Back to
  `<folder or system>`", its images are the folder above's, or the system
  logo at the first level. Folders are shown only when `FolderViewMode`
  is not `never`, Batocera's default.
* A `folderpath` text element exists only when the theme defines it. It
  shows the folder's path (`A > B > C`), empty at the root.

## The panel of the selected game

### While scrolling

`ScrollLoadMedias`[^b-ilist] (off by default, as ES) keeps the detailed,
video and grid panels up to date during a fast scroll. The letter overlay
does not change. The cursor then counts as stopped on each game, so the
`game-selected` scripts run and the screen reader speaks for every game
passed, as in Batocera. Without a script or the reader this costs about
1 us per game on a PC (10 to 20 us estimated on the Cortex-A9, at most 60
games a second); with a script, one process per game.

### Pictures and texts of a Batocera theme

Only the elements the theme defines get a component (`BatoceraDetails`):

* `md_marquee`, `md_fanart`, `md_titleshot`, `md_boxart`, `md_wheel`,
  `md_cartridge`, `md_boxback`, `md_mix`, with Batocera's fallbacks, and
  their `_only` forms. ES's own marquee is hidden and not loaded, so
  `md_marquee` is drawn once;
* `md_flag`: `:/flags/<flag>.svg`, flag-icons' SVGs where Batocera ships
  PNGs, from the game's language and region (`lang_parser::get_flag`); a
  game with a region and no language, as scrapers write them, shows the
  region's flag;
* pictures shown by a property: `md_kidgame`, `md_gungame`,
  `md_wheelgame`, `md_trackballgame`, `md_spinnergame`, `md_cheevos`,
  `md_netplay`, `md_favorite`, `md_hidden`, `md_manual`, `md_map`,
  `md_savestate`, and their `not` / `no` forms;
* the texts `md_gametime` (`1 h 2 mn`) and `md_favorite` (YES / NO) with
  their `md_lbl_*` labels;
* `md_thumbnail` in the grid view, where ES has none: the thumbnail, else
  the image, of the game, or of the first game with an image of a folder.

They do not fade with ES's panel: storyboards animate them.

`md_genre` and `{game:genre}` show the game's genres in the language of
the interface (`genres::display_genre`), or the free text when none is
known, with a Batocera theme and on a Batocera installation; ES's free text
elsewhere.

### The description of a Batocera theme

ES places the values next to the labels the theme moved, then computes the
box of the description from them: a theme that hides the labels at `2 2`
(NeoGeo) pushes an unplaced description off the screen. That is an ES
quirk, kept for RetroPie themes. With a Batocera
theme (`DetailedContainer::onThemeChanged`[^b-detailed]):

* the default layout is computed before the theme applies, on Batocera's
  five rows, so an unplaced description stays at the bottom left (`0.01 w`,
  from under the fifth row to the bottom of the screen);
* the values are Batocera's (`initMDValues`[^b43-detailed]): one line tall
  even when empty (an empty text is one line high in Batocera[^b43-text],
  0 in ES) and at the top of their label (Batocera quirk: its `heightDiff`
  subtracts the label's height from itself). The box starts at `0.675 h`
  plus 5 lines of `FONT_SIZE_SMALL`: with NeoGeo at 1920x1080, `(19.2,
  999)`, 921.6 x 81;
* a box at most 1.8 lines tall shows the first line of the description,
  clipped to the box with no "...", and scrolls it upwards (the vertical
  marquee of [theme rendering](batocera-theme-rendering.md)). Taller boxes
  keep ES's scrolling container;
* the line height depends on the font: Batocera installations use
  `ubuntu_condensed.ttf` for ES's default font ([resources
  notes](core-resources.md)), 54 px here; with ES's OpenSans (57 px) the
  box sits 15 px lower.

### Pictures and video in the grid

ES's grid view has a marquee, an image, a video and a description of its
own, and any element of the same name shows them. Batocera's grid creates
them only when the view defines them as elements of their own type and
does not hide them[^b-detailed]. With a Batocera theme the grid view
therefore hides each one the theme does not define that way: otherwise a
`<control>` of that name (carbon's animated info bar) would show the
game's image in the top-left corner. RetroPie themes keep ES's rule.

### Video

* **Snapshot.** With a Batocera theme, and on a Batocera installation with
  any theme, `md_video` shows the game's image
  (`setSnapshotSource(IMAGE)`[^b43-detailed]), or the theme's
  `snapshotSource`, during the start delay and without a video. ES shows
  the thumbnail: a black box for a game without one.
  `video_snapshot_path` follows Batocera's order: `titleshot`, `boxart`,
  `fanart`, `cartridge` and `mix` when their file exists, the marquee,
  thumbnail or image when set, `boxart` falling back to the thumbnail, the
  others to the image, then the thumbnail (Batocera quirk kept: `boxback`
  has no case and shows the image).
* **Properties.** With a Batocera theme every view applies all of
  `md_video`'s properties but its path (`ALL ^ PATH`): `color`,
  `saturation`, `roundCorners`, `<shader>`, `audio`, `effect` and the
  storyboards included, where ES's views take the position, size, depth,
  rotation, visibility and delay.
* **In the detailed view** (`DetailedContainer::createVideo`[^b43-detailed]),
  under the same condition, a theme that defines a visible `md_video` gets
  one: by default at the image's place (`0.25 w`, `0.4 h`, centered,
  `0.48 w` by `0.4 h`), a 2 s delay, depth 31. ES's image is then hidden
  unless the theme defines `md_image`, and the launch animation starts from
  the video. What a video costs is in the [video notes](core-video.md).

### Folder preview

In every dialect, a folder without a description shows "This folder
contains N game(s), including:" and its first six displayed entries. When
one of its games has an image (`updateDetailsForFolder`[^b43-detailed]):

* an `md_video` that shows snapshots (`showSnapshotNoVideo`, or
  `showSnapshotDelay` with a delay) plays nothing and shows a grid of
  its games' images in its box; the image next to it is the first game's (the video view keeps
  the folder's);
* without such a video, a folder without an image shows the grid in the
  image's place.

The grid (`FolderGrid`) is up to six images, 3 columns of 2 rows,
filled column by column, each fitted in its cell less 0.4 % of the screen
height on each side, in the middle of the cell.

### Pictures and extras

With a Batocera theme, `md_image`, `md_thumbnail`, `md_marquee` and
`md_video` take every property of their element but the path (`color`,
`roundCorners`, `saturation`, alignment...); with a RetroPie theme, ES's
position, size, rotation and visibility only. The panel and the extras are
bound to the selected game when the view is shown and after a theme change,
then at each cursor move.

### Themes per game

With a `gameextras` element (`path` or a `{game:...}` binding), the view
looks in that folder for `<rom>.xml`, `<crc32>.xml`, `<rom>/theme.xml`,
`<crc32>/theme.xml` (a `.xml` path is the file itself), and applies it over
a clone of the view's theme (`append_file(path, per_game = true)`). A game
without one goes back to the view's theme. The file applied is remembered,
so moving between games without a file parses nothing.

## Bindings

`GameBindingSource` answers the parsed-data API's `BindingSource` with
Batocera's bindables[^b-filedata][^b-binding]:

| Namespace | Values |
|---|---|
| `game` | Batocera's `FileData::getProperty`: `name`, `rom`, `stem`, `path`, `image`, `thumbnail`, `video`, `marquee`, `favorite`, `hidden`, `kidGame`, `cheevos`, `genre`, `systemName`, `fullName`, `nameShort`, `nameExtra`, `collection`, `system`, `directory`, `type`, `stars`, `folder`, `virtualfolder`, `placeholder`, `playerCount`, `hasManual`, `hasSaveState`, `releaseYear`, then any metadata typed by its declaration (path, int, rating as float, bool, dates as `%Y%m%d`); `system:x` and `collection:x` chains |
| `system` | the game's (source) system: `SystemData::get_property` |
| `global` | `help`, `clock`, `architecture` (theme environment), `cheevos`, `cheevosUser`, `netplay` (whether netplay is enabled), `screenWidth`, `screenHeight`, `screenRatio`, `vertical` |
| `settings` | the theme environment's setting lookup (`true` / `false` as booleans) |

* `fullName`, `fullNameNoFavorite` and `fullNameNoTags` are the name
  formatter's decorated names; `gunGame`, `wheelGame`,
  `trackballGame` and `spinnerGame` come from the arcade and controller
  tables (`game_has_trait`).
* `global`: the theme environment's `global_value`
  (`core/components/theme_ext.rs`) answers first, with `network`,
  `battery` and `batteryLevel` from `system_status`, and `ip` (the
  address Batocera's `queryIPAddress` picks, IPv4 first, refreshed when
  the network changes, see the [theme
  rendering notes](batocera-theme-rendering.md)); it also answers
  `cheevos` (always false) and `cheevosUser` (always empty), which hides
  this source's `cheevos` / `cheevosUser` (a [known limit](follow-ups.md)).
* The extras of a Batocera theme are bound on every cursor change (basic
  view: its own cursor flag; detailed, video, grid: their info panel
  update) through `theme_ext::BoundComponents`; nothing happens for a
  RetroPie theme (`extras_have_bindings` false).

## Hooks (`gamelist::hooks`)

The game menu, the save states and the media viewers live in other
modules. They register at startup in thread-local slots, read only when
their button or action is used: `set_game_options`, `set_save_states`
(`SaveStates`: `is_enabled`, `show`, `launch`, `has_save_states`) and
`set_media_viewer` (`MediaAction`). Without a registration the buttons do
nothing.

## Costs (DE10-Nano, estimates)

| Feature | Cost when used | When unused |
|---|---|---|
| Long presses | four 8-byte states per view; one wake-up 500 ms after a press | one bool test per watched button per frame |
| Letters | one copy of the displayed entries and two passes over them per L2/R2 press (a `BTreeSet` of first letters, then the letter's run): each name read in place (`FileData::with_name`), the letter written into one buffer (`name_letter_into`: no allocation for an ASCII initial), one allocation per distinct letter, `ShowFilenames` read once per system (`ShowFilenamesMemo`). Batocera copies the entries twice and allocates the name and the letter of each game, which would be 30-90 ms per press with 20,000 games | nothing |
| Random, favorites only, text filter | one pass / one filter apply and view reload per press | nothing |
| `. .` entry | one small `FileData` per populate inside a folder | nothing at the root |
| Breadcrumb | one `TextComponent` and a walk to the root per populate | not created |
| Folder preview | the folder's display list and up to six thumbnail lookups per cursor move onto a folder; the grid's six images once a folder was shown | nothing on games; no grid before a folder |
| Detailed `md_video` | one video component; the selected game's video decoding as in the video view | nothing without `md_video` (RetroPie themes) |
| Extra pictures and texts | one component per themed element; a few cached `exists` per cursor change | `None` (RetroPie themes) |
| Per-game themes | up to 4 cached `exists` per cursor change; one parse when the file changes | nothing without `gameextras` |
| Bindings | lookups only for bound properties, per cursor change | not called |

## Batocera bugs fixed

* The letter of a name is its first byte, so a name that starts with a
  non-ASCII letter gives an invalid one-byte string; here it is the first
  character.
* `onFileChanged` with the cursor on `. .` dereferences the entry's missing
  parent; here it fills the folder shown again.

[^theme]: Batocera theme dialect: parsing and parsed-data API
[^launch]: Batocera file data and launch
[^b-isgl]: Batocera ISimpleGameListView.cpp
[^b-basic]: Batocera BasicGameListView.cpp
[^b-detailed]: Batocera DetailedContainer.cpp
[^b43-detailed]: Batocera 43.1 DetailedContainer.cpp (initMDValues, the description)
[^b43-text]: Batocera 43.1 TextComponent.cpp (onTextChanged, update, buildTextCache)
[^b-filedata]: Batocera FileData.cpp
[^b-binding]: Batocera BindingManager.cpp
[^b-ilist]: Batocera IList.h
[^es-isgl]: RetroPie ISimpleGameListView.cpp
[^es-basic]: RetroPie BasicGameListView.cpp
