---
type: Porting Notes
title: "Batocera game list views: buttons, letters, search, parent folder, breadcrumb, info panel elements, per-game themes, bindings"
description: "How MiSTerStation's game list views add Batocera's button layout with short and long presses, random game, text filter, favorites-only toggle, letter jumps, theme and mouse actions, the parent folder entry, the folder breadcrumb, the folder preview and its thumbnail grid, Batocera's new info panel elements and the detailed view's `md_video`, per-game theme files and the game bindings, with their costs and how each stays free when unused."
tags: [batocera, gamelist, views, buttons, long-press, search, favorites, letters, themes, bindings]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-21T08:21:09Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (N1-N4, N10, F6, F10, M8, M21, M23, U2, V7-V10, V12, G-3)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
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
  - { id: es-isgl, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/ISimpleGameListView.cpp, title: "RetroPie ISimpleGameListView.cpp" }
  - { id: es-basic, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/BasicGameListView.cpp, title: "RetroPie BasicGameListView.cpp" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Batocera game list views

Wave 2 of the Batocera features[^features], "game list views":
re-implemented from Batocera's behavior[^b-isgl][^b-basic][^b-detailed],
Batocera's behavior by default with no switch back to ES's[^decisions].
RetroPie themes render as in ES: the theme-driven additions only exist for
Batocera-dialect themes[^theme].

| Item | Rust |
|---|---|
| N1, N2, M23, U2 buttons | `SimpleGameListView::{simple_input, simple_update_long_presses, simple_get_help_prompts}` (`i_simple_game_list_view.rs`) |
| N4 random game | `move_to_random_game` (long Y) |
| F6 text filter | `show_quick_search` (short Y) |
| F10 favorites only | `toggle_favorites_filter` (long Select) |
| M21 letter jumps, N3 initials | `get_entries_letters`, `move_to_letter`, `move_to_letter_by_offset`, `name_letter` |
| N10 actions | `SimpleGameListView::on_action` |
| V7 parent folder | `ISimpleGameListView::{create_parent_folder_data, shows_parent_folder}`, `basic_populate_list`, `launch_selected_game` |
| V8 breadcrumb | `ISimpleGameListView::{folder_path, update_folder_path}`, `game_binding::bread_crumb_path` |
| M8 media during fast scrolling | `detailed_game_list_view::is_scrolling_without_medias` |
| V9 folder preview | `batocera_details::{folder_preview, folder_thumbnails, FolderGrid}`, `detailed_game_list_view::show_folder_preview` |
| Detailed view `md_video` | `DetailedGameListView::apply_video_theme`, `batocera_details::{detailed_view_has_video, md_video_flags}` |
| V10 per-game theme files | `BatoceraPanel::per_game_theme`, `BatoceraDetails::per_game_theme_file` |
| V12 new elements | `batocera_details::BatoceraDetails` |
| V12 bindings | `game_binding::GameBindingSource`, `SimpleGameListView::update_theme_extras_bindings` |
| G-3 deletion | `basic_remove` / grid `remove`: `FileData::delete_game_files`[^launch] |
| Other modules' services | `gamelist::hooks` |

## Buttons (N1, N2, M23, U2, N4, F6, F10, M21)

| Button | Short press (on release) | Long press (500 ms) |
|---|---|---|
| A | launch; enter a folder; on `. .`, back to the folder above | game menu (`GameOptionsAtNorth`: save states) |
| X | save states (`GameOptionsAtNorth`: game menu) | toggle favorite; kid mode: save states (game menu with `GameOptionsAtNorth`) |
| Y | FILTER GAMES BY TEXT | random entry among the displayed ones |
| Select | game list options (not in kid mode, not during a relevance search) | favorites only / every game |
| B | back (folder, then the system view; a group child goes to its group) | |
| L3 (`leftthumb`) | save states | |
| L2 / R2 (`lefttrigger` / `righttrigger`) | previous / next system; with `QuickJumpLetter`, previous / next letter | |

* Short presses fire on the release (`MultiStateInput`, A10). The press of
  a watched button arms `power_saver::wake_in(HOLD_TIME)`, so the main loop
  runs one frame after 500 ms to fire the long press: no frame is rendered
  while a button is held. `is_button_held()` tells a caller whether the
  view is waiting for one.
* ES's `IGameListView::input` no longer opens the options on `select`: the
  view consumes it first. Ctrl-R (debug reload) is unchanged.
* Kept from ES (features §28): the collection edit mode. While a custom
  collection is being edited (started from the list options), Y adds or
  removes the game as in ES and the Y prompt shows the collection's name.
  Long X uses ES's `toggleGameInCollection` (favorites, ES's double press
  to remove); Batocera passes `"Favorites"` explicitly, so during edit mode
  long X toggles the edited collection here (see "Changes needed
  elsewhere").
* L2/R2 use ES's input names, so `es_input.cfg` stays compatible.
* Help prompts are Batocera's: `left/right` SYSTEM (only for the views
  whose quick select is left/right) and `up/down` CHOOSE above a 1.4
  screen ratio, BACK, A's hold action, OPTIONS, X (SAVESTATES/FAVORITE,
  GAME OPTIONS/FAVORITE or FAVORITE), Y SEARCH/RANDOM. Until the game menu
  (G-1) registers itself, A's prompt is ES's LAUNCH (the hold does nothing
  then). The help bar sorts them by Batocera's order on a Batocera
  installation or with a `batocera` theme (OPTIONS, MENU, BACK,
  SEARCH/RANDOM, X, the confirm button's hold, CHOOSE), by ES's elsewhere
  (`b` then `a`, before CHOOSE): see the
  [theme rendering notes](batocera-theme-rendering.md), "Menu behaviors".
* Letters (M21, N3): the first character upper-cased with the Unicode
  table (F3), the initial consonant of a Hangul syllable, a Hangul
  consonant itself; Hangul vowels have no letter. Batocera bug fixed: it
  took the first byte, so names starting with a non-ASCII letter gave an
  invalid one-byte string. `move_to_letter` keeps Batocera's search (the
  first entry of the last run of the letter, scanning backwards).
* Text filter (F6): `GuiTextEditPopup` (the on-screen keyboard with
  `UseOSK`), title FILTER GAMES BY TEXT, initial text the current filter;
  OK sets `set_text_filter(text, false)` on the root system's index and
  reloads the view. Favorites only (F10) sets or clears the favorites
  filter of the system (a group child's group) and reloads.
* Random (N4): among the entries shown (`get_file_data_entries`), so it
  stays in the current folder and respects the filters; ES's X took a
  random game of the whole system.

## Actions (N10)

`on_action(name)`: `back`, `options`, `gameoptions`, `launch`, `search`,
`savestates`, `favorite` (Batocera's: the favorites-only toggle), `random`,
and the media actions `video`, `manual`, `map`, `medias`, `cheevos` given
to the registered media viewer. Returns false for an unknown action. The
caller is the component layer (a theme element's `action` property, a
mouse click), see "Changes needed elsewhere".

## Parent folder entry (V7) and breadcrumb (V8)

* With the system's `ShowParentFolder` (Batocera default on) and inside a
  sub-folder, the list starts with `. .` (folder color), the first game
  selected. The entry is a `Placeholder` with path `..`, so the
  controller's reloads, the list options and `jumpToLetter` treat it like
  ES's placeholder (no parent dereferenced); its description is "Back to
  `<folder or system>`", its images the folder above's, or the system logo
  at the first level. `onFileChanged` with the cursor on it repopulates
  the folder shown (Batocera dereferenced its missing parent). With
  Batocera's `FolderViewMode` default `never`, the root shows no folders,
  so the entry only appears when folders are shown.
* `folderpath` text element: created only when the theme defines it
  (Batocera: a themed element is visible unless `visible` is false); its
  text is `bread_crumb_path` of the folder shown (`A > B > C`), empty at
  the root.

## Info panel (M8, V9, V10, V12)

* `md_thumbnail` in the grid view: Batocera's `DetailedContainer` gives
  every view its themed `md_thumbnail` (`loadIfThemed`: an image element
  with properties, not hidden), set to the game's thumbnail (the image
  without one), a folder's first game having an image; ES's grid view
  has none. Created with the other new elements of a Batocera theme
  (`BatoceraDetails`, `on_grid_theme_changed`: the view is named after a
  custom view, Alekfull-ARTFLIX's `CoinOps Details`), nothing for a
  RetroPie theme.
* `md_genre` (and the `{game:genre}` binding): Batocera's `getGenre()`,
  the game's genres in the UI language (`genres::display_genre`: the ids
  of the free-text genre, else the `genres` read, through
  `genreStringFromIds`), the free-text genre when none is known; with a
  Batocera theme, and on a Batocera installation with every theme. ES's
  free-text genre elsewhere. Cost: the genre table, loaded on the first
  game with a genre (already loaded by the genre filters).

* M8 `ScrollLoadMedias`[^b-ilist] (off by default, ES): when on, the detailed,
  video and grid panels update during fast scrolls. The letter overlay is
  unchanged: Batocera's `IList` fades it in and out with the scroll tier
  whatever `ScrollLoadMedias` says (the setting only makes `isScrolling()`
  false and every cursor change `CURSOR_STOPPED`), and its text list and
  grid draw it unconditionally, as `i_list.rs` does. Since
  `isScrolling()` is false, Batocera's `FileData::setSelectedGame` runs
  for every game the scroll passes, in every view (the basic list's
  extras follow them too): the `game-selected` scripts fire and the
  screen reader speaks each name, each one interrupting the previous one
  (`is_scrolling_without_medias` gates them as it gates the panel). Cost
  without a script or a screen reader, per game passed (at most about 60
  per second at the fastest tier, one per 16 ms): the reader's flag, then
  `scripting::fire_event`'s registry check (the script folders' names
  built, one non-blocking inotify read, a hash lookup), measured at about
  1 us per game on the development machine (about 10 to 20 us estimated
  on the A9: about 0.1 % of a core during the fastest scroll); with a
  `game-selected` script, one process spawned per game passed, as
  Batocera.
* V9 folder preview, in every dialect: a folder without description shows
  "This folder contains N game(s), including:" and its first six
  displayed entries. When one of its games has an image
  (`updateDetailsForFolder`[^b43-detailed]): a `md_video` showing
  snapshots (`showSnapshotNoVideo`, or `showSnapshotDelay` with a delay)
  plays nothing and shows the thumbnail grid in its box (the first game's
  snapshot when no game has a thumbnail); without one, a folder without
  an image shows the grid in place of its image (the square the image
  takes for Batocera's 8x8 `:/blank.png`, or its resized box); next to a
  video showing snapshots, the image of the first game (the detailed,
  grid and carousel views; the video view's image stays the folder's).
  The grid (`FolderGrid`, Batocera's `createFolderGrid`) is up to six
  thumbnails of the folder's games in 3 columns of 2 rows, filled column
  by column, each fitted in its cell less 0.4 % of the screen height on
  each side, at its cell's top-left corner, sampled smoothly; one
  component per view, made for the first folder shown, a child of the
  view at its host's top-left corner and depth, faded with the panel,
  hidden on games. Cost: the folder's display list (one pointer per
  entry), one image path lookup per game until one is found and six
  thumbnail lookups (Batocera looks up every game's thumbnail), on
  cursor moves onto a folder only; six image components (about 3 KB) and
  their textures (six thumbnails, counted in `MaxVRAM`) once a folder was
  shown.
* V12 elements (`BatoceraDetails`, Batocera themes only): `md_marquee`
  (Batocera's info panel has no other marquee: with a Batocera theme the
  detailed, video and grid views hide ES's marquee and no longer load its
  image, so `md_marquee` is drawn once), `md_fanart`, `md_titleshot`, `md_boxart`, `md_wheel`, `md_cartridge`,
  `md_boxback`, `md_mix` (with Batocera's fallbacks) and their `_only`
  forms; `md_flag` (`:/flags/<flag>.svg` of `lang_parser::get_flag`,
  flag-icons' SVGs where Batocera ships PNGs, the language detected on
  first use; port bug fixed: a game with a region and no language, as
  scrapers write them (`<region>jp</region>`), got the empty flag code
  and no flag, where Batocera's `getFlag` splits an empty language list
  into nothing and shows the region's flag); images shown by a property:
  `md_kidgame`, `md_gungame`, `md_wheelgame`, `md_trackballgame`,
  `md_spinnergame`, `md_cheevos`, `md_netplay`, `md_favorite`,
  `md_hidden`, `md_manual`, `md_map`, `md_savestate` and their
  `not`/`no` forms; texts `md_gametime` (Batocera's `secondsToString`:
  `1 h 2 mn`) and `md_favorite` (YES / NO) with their `md_lbl_*` labels.
  Only elements the theme defines get a component; they are not faded with
  ES's panel (Batocera animates them with storyboards, which the component
  layer plays).
* Description with a Batocera theme (`DetailedContainer::onThemeChanged`[^b-detailed]):
  * the default layout of the labels and values is computed before the
    theme is applied, on Batocera's five rows (its ten components: ES's
    eight, the game time and the favorite), so a description the theme
    does not place stays in its default box at the bottom left
    (`0.01 w`, under the default fifth row, down to the bottom of the
    screen) even when the theme moves the labels away. ES places the
    values next to the themed labels before computing the description's
    box, so a theme hiding the labels at `2 2` (the NeoGeo theme) pushes
    the description off the screen: RetroPie themes keep that (ES quirk);
  * the values in that layout are Batocera's (`initMDValues`[^b43-detailed]): one line
    tall even when empty (Batocera's `TextComponent` sizes an empty text
    to one line[^b43-text], ES's to 0) and at their label's top (Batocera quirk: its
    `heightDiff` subtracts the label's height from itself), so the box
    starts at `0.675 h + 5` lines of `FONT_SIZE_SMALL`: with NeoGeo on the
    Batocera 43.1 cabinet (1920x1080, a 54 px line), at `(19.2, 999)`,
    921.6 x 81, as Batocera draws it (the description's 48 px line: one
    line). ES's empty values counted 0 px and pushed the box 13.5 px up,
    tall enough for two lines;
  * Batocera's description is a vertically scrolling text of the box's
    size: a box at most 1.8 lines tall (its height truncated, `int sy`)
    shows the first line of the description, whole and clipped to the box
    (no "..."), and that line scrolls up out of the box as the whole text
    would (see the vertical marquee in [the rendering notes](batocera-theme-rendering.md)).
    Taller boxes keep ES's scrolling container.
  * the 54 px line is Batocera's default font, `ubuntu_condensed.ttf`,
    which a Batocera installation loads for ES's default font paths
    ([resources notes](core-resources.md)); with ES's OpenSans
    (57 px at 37 px) the box would sit 15 px lower (y 1014, 66 px tall).
    Elsewhere the default font, and so the box, stays ES's.
  Cost: one font height compared per theme change; none per frame.
* `md_video`'s snapshot with a Batocera theme (video, grid and game
  carousel views): Batocera's `DetailedContainer` gives the video the
  game's image (`setSnapshotSource(IMAGE)`[^b43-detailed], or the theme's
  `snapshotSource`), shown during the start delay and without a video or
  a player; ES shows the thumbnail, a black box for a game without one.
  `batocera_details::video_snapshot_path` follows Batocera's order:
  `titleshot`, `boxart`, `fanart`, `cartridge` and `mix` when their file
  exists, the marquee, thumbnail or image when set, `boxart` falling back
  to the thumbnail, the others to the image, then the thumbnail
  (Batocera quirk kept: `boxback` has no case and shows the image).
  RetroPie themes get it too on a Batocera installation (owner's
  decision; they can't set `snapshotSource`: the image); elsewhere they
  keep the thumbnail. Cost: none for the default source
  (image paths already read for the panel); one `stat` per cursor change
  for the sources whose file must exist. With a Batocera theme every view
  themes its `md_video` with Batocera's `ALL ^ PATH` (ES's views pass
  their position, size, depth, rotation, visibility and delay only), so
  its `color`, `saturation`, `roundCorners`, `<shader>`, `audio`,
  `effect`, storyboards and the snapshot's `snapshot` storyboard apply.
* The detailed view's `md_video` (`DetailedContainer::createVideo`[^b43-detailed]):
  with a Batocera theme (and on a Batocera installation with any theme)
  whose detailed view defines a visible `md_video`, the view gets a
  video: by default at the image's place (`0.25 w`, `0.4 h`, origin at
  its center, `0.48 w` by `0.4 h`), a 2 s delay, depth 31, the game's
  image as its snapshot, then themed with `ALL ^ PATH`. Next to it ES's
  image is hidden unless the theme defines `md_image` (Batocera makes it
  only then); the launch animation starts from the video's center. After
  a theme change the new video gets the selected game's media at once
  (Batocera updates the panel then). A theme without one hides it
  (stopped, no media). RetroPie themes outside a Batocera installation
  keep ES's detailed view. Cost: nothing without `md_video`; with it,
  one video component (about 1.2 KB) and what a game list video costs
  (see [the video notes](core-video.md)).
* Grid view media with a Batocera theme: Batocera's grid has no default
  `md_marquee`, `md_image` or `md_video`; `DetailedContainer` creates
  them only when the view defines them as elements of their own type (an
  `image` with properties, a `video`) not hidden[^b-detailed]. The grid
  view keeps ES's three components (hidden off screen at (2, 2), the
  screen as their maximum size) and, with a Batocera theme, hides each
  one its theme does not define that way after `applyTheme`. Without
  this, a `<control>` of that name (storyboards and a clip rectangle,
  like carbon's animated info bar on `grid`, `Tiles` and `Boxes`) made
  ES's `applyTheme` show the selected game's image at the top-left
  corner, about 480x360 at 1280x720. RetroPie themes are unchanged (any
  element shows them, as in ES). Cost: three element lookups per theme
  change.
* Grid view description with a Batocera theme: Batocera's grid removes
  the description when the view has no `md_description` text element
  (`DetailedContainer::onThemeChanged`, grid only)[^b-detailed]; the grid
  view hides ES's description box then (a `<control>` of that name is not
  a text, a themed one follows its `visible`). RetroPie themes keep ES's
  default box. Cost: one element lookup per theme change.
* V10 per-game theme files: with a `gameextras` element (`path` or a
  `{game:...}` binding), on a cursor change the view looks for
  `<rom>.xml`, `<crc32>.xml`, `<rom>/theme.xml`, `<crc32>/theme.xml` in
  that folder (a `.xml` path is the file itself), clones the view's theme,
  `append_file(path, per_game = true)` and applies it; a game without one
  goes back to the view's theme. Lean: the file applied is remembered, so
  moving between games without a file, or onto the same file, parses
  nothing; `exists` answers are cached by `file_system_util`.

## Bindings (V12)

`GameBindingSource` answers the parsed-data API's `BindingSource` with
Batocera's bindables[^b-filedata][^b-binding]:

| Namespace | Values |
|---|---|
| `game` | Batocera's `FileData::getProperty`: `name`, `rom`, `stem`, `path`, `image`, `thumbnail`, `video`, `marquee`, `favorite`, `hidden`, `kidGame`, `cheevos`, `genre`, `systemName`, `fullName`, `nameShort`, `nameExtra`, `collection`, `system`, `directory`, `type`, `stars`, `folder`, `virtualfolder`, `placeholder`, `playerCount`, `hasManual`, `hasSaveState`, `releaseYear`, then any metadata typed by its declaration (path, int, rating as float, bool, dates as `%Y%m%d`); `system:x` and `collection:x` chains |
| `system` | the game's (source) system: `SystemData::get_property` |
| `global` | `help`, `clock`, `architecture` (theme environment), `cheevos`, `cheevosUser`, `netplay` (whether netplay is enabled), `screenWidth`, `screenHeight`, `screenRatio`, `vertical` |
| `settings` | the theme environment's setting lookup (`true` / `false` as booleans) |

* `fullName`, `fullNameNoFavorite` and `fullNameNoTags` are the name
  formatter's (V4) decorated names; `gunGame`, `wheelGame`,
  `trackballGame` and `spinnerGame` come from the arcade and controller
  tables (D34, `game_has_trait`).
* `global`: the theme environment's `global_value`
  (`core/components/theme_ext.rs`) answers first, with `network`,
  `battery` and `batteryLevel` from `system_status`, and `ip` (the
  address Batocera's `queryIPAddress` picks, IPv4 first, refreshed when
  the network changes: upstream 44d7861a[^upstream], see the [theme
  rendering notes](batocera-theme-rendering.md)); it also answers
  `cheevos` (always false) and `cheevosUser` (always empty), which hides
  this source's `cheevos` / `cheevosUser` (an open gap, V12 in the
  [follow-ups](follow-ups.md)).
* The extras of a Batocera theme are bound on every cursor change (basic
  view: its own cursor flag; detailed, video, grid: their info panel
  update) through the registered bindings updater; nothing happens for a
  RetroPie theme (`extras_have_bindings` false) or before the component
  layer registers its updater.

## Hooks (`gamelist::hooks`)

Thread-local `Option<Rc<...>>` slots, read only when their button or
action is used: `set_game_options` (G-1 game menu), `set_save_states`
(`SaveStates`: `is_enabled`, `show`, `launch`, `has_save_states`),
`set_media_viewer` (`MediaAction`), `set_bindings_updater`. Without a
registration the matching buttons do nothing, as Batocera does without
save states.

## Costs (DE10-Nano, estimates)

| Feature | Cost when used | When unused |
|---|---|---|
| Long presses | four 8-byte states per view; one wake-up 500 ms after a press | one bool test per watched button per frame |
| Letters | one copy of the displayed entries and two passes over them per L2/R2 press (a `BTreeSet` of first letters, then the letter's run): each name read in place (`FileData::with_name`), the letter written into one buffer (`name_letter_into`: no allocation for an ASCII initial), one allocation per distinct letter, `ShowFilenames` read once per system (`ShowFilenamesMemo`). Batocera copies the entries twice and allocates the name and the letter per game: 30-90 ms per press or JUMP TO at 20,000 games, estimated; now one copy and no allocation per game | nothing |
| Random, favorites only, text filter | one pass / one filter apply and view reload per press | nothing |
| `. .` entry | one small `FileData` per populate inside a folder | nothing at the root |
| Breadcrumb | one `TextComponent` and a walk to the root per populate | not created |
| Folder preview | the folder's display list and up to six thumbnail lookups per cursor move onto a folder; the grid's six images once a folder was shown | nothing on games; no grid before a folder |
| Detailed `md_video` | one video component; the selected game's video decoding as in the video view | nothing without `md_video` (RetroPie themes) |
| V12 elements | one component per themed element; a few cached `exists` per cursor change | `None` (RetroPie themes) |
| Per-game themes | up to 4 cached `exists` per cursor change; one parse when the file changes | nothing without `gameextras` |
| Bindings | lookups only for bound properties, per cursor change | not called |

## Differences from ES and screen comparisons

* The game list buttons and help prompts are Batocera's (decision: no
  switch back). `scripts/compare-screens.sh gamelist` therefore differs
  from the recorded baseline in the help bar only (the prompt texts and
  icons); the list, header and panel pixels of carbon are unchanged. The
  system view is not touched.
* A launches on the release of the button (ES: on the press)[^es-isgl].
* The basic view's prompts were ES's own list[^es-basic]; every view now
  shows `ISimpleGameListView`'s.
* ES's X random game is now the long Y, among the displayed entries.
* `ShowParentFolder` adds `. .` inside folders (only reachable with
  `FolderViewMode` other than `never`).

## Changes needed elsewhere

Done in the [integration pass](batocera-integration.md): the named collection toggle (long X), the
public `game_has_trait` with the arcade and controller traits, the game
menu registered with `set_game_options`, the bindings through
`theme_ext::BoundComponents` (the `set_bindings_updater` hook is gone).
Done since: the save states and media viewers registered
(`save_states::register`, `es_main::register_save_states_and_viewers`),
JUMP TO and SELECT RANDOM GAME in the list options
(`gui_gamelist_options.rs`), the theme elements' `onclick` actions and the mouse (I8: `on_action` and the help prompts' actions of every game list view, see the [input notes](batocera-input.md)). Still open:

| File (owner) | Change |
|---|---|
| Main loop / view controller | optional: keep frames coming with `is_button_held()` if `wake_in` is not enough on a platform |

## Verification

* `cargo test --lib views::gamelist`: prompts with and without the game
  menu, A on release entering folders, the cursor stack, `. .` entries
  ("Back to" texts, colors, first game selected, A going back, file
  changes on it), deletion through `delete_game_files`, long Y random,
  long A game menu, long Select favorites filter on and off, long X
  favorite, short Y text filter popup, X without save states, letter
  jumps with wrap-around, Unicode and Hangul letters, bindings (game,
  system, chains, metadata types, global), breadcrumbs, game time texts,
  the folder preview and its thumbnail grid (made for the first folder,
  six of eight thumbnails column by column, hidden on games), the
  detailed view's `md_video` (Batocera themes only, placed and shaded by
  the theme, the image hidden next to it, none with a RetroPie theme), a Batocera theme's new elements (created only when
  themed, favorite toggles, game time) and per-game theme files applied
  and removed; the grid view's media shown only when a Batocera theme
  defines them as elements of their own type (not for a `<control>`),
  and for any element with a RetroPie theme.

[^features]: Inventory of Batocera EmulationStation features (N1-N4, N10, F6, F10, M8, M21, M23, U2, V7-V10, V12, G-3)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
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
[^upstream]: Batocera upstream review, December 2026
