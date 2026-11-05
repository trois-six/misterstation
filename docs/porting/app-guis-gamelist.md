---
type: Porting Notes
title: Gamelist and scraper GUIs (game menu, options, filter, metadata editor, fast select, scrapers)
description: How ES's GuiGamelistOptions, GuiGamelistFilter, GuiMetaDataEd, GuiFastSelect, GuiGameScraper, GuiScraperMulti, GuiScraperStart, ScraperSearchComponent and AsyncReqComponent map to MiSTerStation's Rust modules, and how Batocera's game menu, list options, filter menu, metadata editor rows, dynamic collection editor and per-game options are added to them, with the ownership and re-entrancy design, the costs, the quirks kept and the deliberate differences.
tags: [porting, es-app, guis, gamelist, metadata, filter, scraper, batocera, collections, options]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-05T12:00:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (G-1, G-2, G-4, G-7, C5, C7, F8, F11, N3, N4)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: menus, resource: /porting/batocera-menus.md, title: "Settings-menu framework and file browser" }
  - { id: sort-filter, resource: /porting/batocera-sort-filter.md, title: "Batocera sorting, filters, search and dynamic collections" }
  - { id: options, resource: /porting/batocera-options.md, title: "Batocera options engine" }
  - { id: data, resource: /porting/batocera-data.md, title: "Batocera reference data" }
  - { id: b-gameoptions, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGameOptions.cpp, title: "Batocera GuiGameOptions.cpp" }
  - { id: b-options, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGamelistOptions.cpp, title: "Batocera GuiGamelistOptions.cpp" }
  - { id: b-filter, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiGamelistFilter.cpp, title: "Batocera GuiGamelistFilter.cpp" }
  - { id: b-mded, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMetaDataEd.cpp, title: "Batocera GuiMetaDataEd.cpp" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp (popSpecificConfigurationGui, addFeatures, addFeatureItem)" }
  - { id: es-options, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiGamelistOptions.cpp, title: GuiGamelistOptions.cpp }
  - { id: es-filter, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiGamelistFilter.cpp, title: GuiGamelistFilter.cpp }
  - { id: es-mded, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiMetaDataEd.cpp, title: GuiMetaDataEd.cpp }
  - { id: es-fastselect, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiFastSelect.cpp, title: GuiFastSelect.cpp }
  - { id: es-gamescraper, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiGameScraper.cpp, title: GuiGameScraper.cpp }
  - { id: es-multi, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiScraperMulti.cpp, title: GuiScraperMulti.cpp }
  - { id: es-start, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/guis/GuiScraperStart.cpp, title: GuiScraperStart.cpp }
  - { id: es-search, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/components/ScraperSearchComponent.cpp, title: ScraperSearchComponent.cpp }
  - { id: es-asyncreq, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/components/AsyncReqComponent.cpp, title: AsyncReqComponent.cpp }
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp, title: main.cpp }
  - { id: core-guis, resource: /porting/core-guis.md, title: Core GUIs porting notes }
  - { id: app-scrapers, resource: /porting/app-scrapers.md, title: Scrapers porting notes }
---

# Gamelist and scraper GUIs: porting notes

Part of the line-by-line port described in [the architecture](/ARCHITECTURE.md),
building on [the core GUIs](/porting/core-guis.md)[^core-guis] and
[the scrapers](/porting/app-scrapers.md)[^app-scrapers]. Every function of
each ES file is ported in ES's order with ES's comments and log messages;
quirks are kept and marked `// ES quirk:` in the code.

## Module mapping

| ES | Rust |
|---|---|
| `guis/GuiGamelistOptions`[^es-options] | `app::guis::gui_gamelist_options::GuiGamelistOptions` |
| `guis/GuiGamelistFilter`[^es-filter] | `app::guis::gui_gamelist_filter::GuiGamelistFilter` |
| `guis/GuiMetaDataEd`[^es-mded] | `app::guis::gui_meta_data_ed` (`GuiMetaDataEd`, `Callback`) |
| `guis/GuiFastSelect`[^es-fastselect] | `app::guis::gui_fast_select::GuiFastSelect` |
| Batocera `guis/GuiGameOptions`[^b-gameoptions] | `app::guis::gui_game_options::GuiGameOptions` (new) |
| `guis/GuiGameScraper`[^es-gamescraper] | `app::guis::gui_game_scraper` (`GuiGameScraper`, `DoneFunc`) |
| `guis/GuiScraperMulti`[^es-multi] | `app::guis::gui_scraper_multi::GuiScraperMulti` |
| `guis/GuiScraperStart`[^es-start] | `app::guis::gui_scraper_start` (`GuiScraperStart`, `GameFilterFunc`) |
| `components/ScraperSearchComponent`[^es-search] | `app::components::scraper_search_component` (`ScraperSearchComponent`, `SearchType`, `AcceptCallback`, `Callback`) |
| `components/AsyncReqComponent`[^es-asyncreq] | `app::components::async_req_component` (`AsyncReqComponent`, `SuccessFunc`, `CancelFunc`) |

## Public API

Constructors return the GUI by value; push it with
`window::push_gui(gui_component::make(gui))`. ES's `std::function`s are
`Rc<dyn Fn...>`, `nullptr` is `None`.

| ES | Rust |
|---|---|
| `GuiGamelistOptions(window, system)` | `GuiGamelistOptions::new(&system)`; accessors `menu`, `jump_to_letter_list`, `list_sort` |
| `GuiGamelistFilter(window, system)` | `GuiGamelistFilter::new(&system)`; `menu`, `filter_options` |
| `GuiMetaDataEd(window, md, mdd, params, header, savedCallback, deleteFunc)` | `GuiMetaDataEd::new(&md_file, mdd, params, header, saved, delete)`: `md` (ES `&file->metadata`) is the file whose `metadata` is edited; `editors`, `list`, `button_grid`, `subtitle`, `has_changes` |
| `GuiFastSelect(window, gamelist)` | `GuiFastSelect::new(&IGameListViewRef)`; `texts` |
| Batocera `GuiGameOptions(window, game)` | `GuiGameOptions::new(&FileDataRef)`; `menu`, `has_advanced_game_options` |
| Batocera `GuiGamelistFilter(window, filterIndex)` | `GuiGamelistFilter::new_collection(Rc<RefCell<CollectionFilter>>)`, `set_on_finalize` |
| Batocera `GuiMenu::popGameConfigurationGui` / `popSystemConfigurationGui` | `gui_game_options::open_configuration(title, config_name, &system, Option<&game>)` |
| `GuiGameScraper(window, params, doneFunc)` | `GuiGameScraper::new(params, done)`; `search`, `search_params`, `grid`, `titles` |
| `GuiScraperMulti(window, searches, approveResults)` | `GuiScraperMulti::new(&VecDeque<ScraperSearchParams>, approve)`; `search_comp`, `progress_texts`, `totals`, `grid` |
| `GuiScraperStart(window)` | `GuiScraperStart::new()`; `menu`, `systems`, `approve_results` |
| `ScraperSearchComponent(window, type)` | `ScraperSearchComponent::new(SearchType) -> Rc<RefCell<_>>` (ES always `make_shared`s it); `search`, `stop`, `open_input_screen(&Rc<RefCell<ScraperSearchParams>>)`, `get_search_type`, `set_accept_callback`, `set_skip_callback`, `set_cancel_callback`, read accessors for tests |
| `AsyncReqComponent(window, req, onSuccess, onCancel)` | `AsyncReqComponent::new(Rc<RefCell<HttpReq>>, success, cancel)` |

## Ownership and re-entrancy

* `delete this` is `window::remove_gui(id)`; the GUI is dropped once the
  current event has been handled, and ES's destructors
  (`~GuiGamelistOptions`: apply the sort, refresh the view after filter or
  metadata changes; `~GuiScraperMulti`: reload every gamelist view) are
  `Drop` implementations. They run at that point, after the event, never
  while another GUI is borrowed.
* The members ES's lambdas reach through `this` live in a private shared
  `State` (`Inner` for the metadata editor) captured by the row, button and
  message box callbacks: the system, flags as `Cell`s, the option lists,
  the editors, the search queue. Callbacks owned by a component the state
  owns hold a `Weak` (no cycle).
* `ScraperSearchComponent`: the result list's cursor callback
  (`updateInfoPane()`) and the result rows' accept handlers
  (`returnResult(...)`) fire while the component is being dispatched to.
  They set shared cells, and the component runs the work right after the
  list call returns (after `mResultList->clear()`, after its children's
  `input` / `update`): the same order of effects as ES's inline calls.
  Its own msgbox buttons (RETRY) and the search popup reach it through a
  weak self reference.
* The accept / skip / cancel callbacks are called inline like ES.
  `GuiScraperMulti`'s accept and skip start the next search on the same
  (borrowed) component, so they run once the current event is handled
  (`window::defer`), before anything else.
* `mGrid.resetCursor()` after the INPUT / SKIP buttons runs after the
  button press (the grid is dispatching it).
* "LAUNCH SYSTEM SCREENSAVER": `Window::startScreenSaver` tells every GUI
  of the stack, the options GUI included (borrowed while it handles the
  press); start, render and `delete this` run together right after the
  press, in ES's order.
* `ScraperSearchComponent::openInputScreen(params&)` writes the entered
  name into the caller's params (`GuiGameScraper::mSearchParams`, the front
  of `GuiScraperMulti`'s queue) before searching: those params are
  `Rc<RefCell<ScraperSearchParams>>`.
* `while(window->peekGui() != ViewController::get()) delete
  window->peekGui();` (metadata editor's START, `GuiScraperStart`'s START):
  `main` pushes the `ViewController` first[^es-main], so everything above
  the bottom GUI of the stack is removed.
* `GuiGamelistOptions::new` and `GuiFastSelect::new` borrow the gamelist
  view (`getGamelist()->getCursor()`): a view opening them from its own
  input must defer the push. `GuiGameOptions::new` reads no view.

### Test seams

`ViewController` and `CollectionSystemManager` are ported separately (stub
contracts at the time of this port), and `FileData::getChildrenListToDisplay`
goes through `CollectionSystemManager`. Each GUI reaches them through a
private `ext` module (the real calls); test builds swap it for
`app::guis::test_util::ext`, which logs the calls and serves fake gamelist
views. Nothing else is faked: scraping runs against local HTTP servers
through `screen_scraper::test_api_url`.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| ES | Symptom in ES | Fix |
|---|---|---|
| `GuiScraperMulti::acceptResult` (`GuiScraperMulti.cpp:116`[^es-multi]) | `game->metadata = result.mdl` resets favorite, hidden, kidgame, sortname, playcount and lastplayed, and saves the gamelist at once (Batocera study, A5) | the user's flags, the sort name and the statistics are restored from the previous metadata (the single game scraper keeps the statistics too); the media paths are the result's, as in ES |
| `ScraperSearchComponent::update` with `ScraperSearchHandle::update` (`ScraperSearchComponent.cpp:396-412`[^es-search]) | the second `status()` turns a failed search done: every network, quota or credential error shows "NO GAMES FOUND" | a failed search stays failed: `onSearchError` shows it with RETRY / SKIP / CANCEL (see [scrapers](/porting/app-scrapers.md), with the ScreenScraper 404 handled as no result) |
| `GuiGamelistOptions::jumpToLetter` on a game with an empty name | `continue` without changing the bounds: endless loop | skipped (Batocera's search, which replaces the binary search) |
| `GuiMetaDataEd::hasChanges` / `save` with an unset release date | `not-a-date-time` reads back from the date editor as a date: closing always asks "SAVE CHANGES?", and saving writes that date (1970) into the gamelist | a date editor holding the stored date read back is no change, and is not written; the editor shows an unset date empty (see [lists and editors](/porting/core-components-lists.md)) |
| `GuiFastSelect` scrolling up from "A" | `size_t` wraps, `substr` throws, ES terminates | goes to "Z" |
| Accept / skip callback unset | `std::bad_function_call` | nothing happens (the GUIs always set them) |

## ES quirks kept

* `ScraperSearchComponent::search`: clearing the list runs
  `updateInfoPane()` with the previous results, which starts a thumbnail
  request for the previous result, dropped right after.
* `ScraperSearchComponent::updateViewStyle` removes `mResultDesc` (inside
  the container) instead of `mDescContainer`; `resizeMetadata` compares
  label widths with the previous maximum plus its 6 px padding;
  `render` ignores visibility.
* `ALWAYS_ACCEPT_MATCHING_CRC` (GuiScraperStart's "User decides on
  conflicts", on by default) is a `// TODO` in ES: nothing is accepted
  automatically.
* An HTTP error status is a successful download (curl without
  `FAILONERROR`): the thumbnail / image is whatever the server answered.
* `GuiGameScraper` pauses the power saver; only B resumes it (CANCEL and
  accepting don't).
* `GuiScraperMulti::acceptResult` still replaces the rest of the metadata
  (video, marquee, thumbnail, an edited name...) with the result's (the
  owner's decision of 2026-11-04 for the media paths).
* `GuiGamelistFilter`: the last one (not full) or two (kid) filter
  declarations are skipped by position; every type gets an option list
  (and a `setFilter` on BACK) even when it has no key and no row; B applies
  the filters and still returns false.
* `GuiMetaDataEd`: ratings are compared as floats (`"0.0"` equals `"0"`),
  logging a warning for each string that isn't a complete number (empty
  ratings); `header` is unused; the `MD_TIME` editor is never built (the
  only time field is a statistic).
* `GuiGamelistOptions`: "EDIT THIS ...'S METADATA" edits the source file
  of a collection entry. (ES's jump-to letters, from the sort name between
  `!` and `_` under the name sort only, are replaced by Batocera's, see
  below.)
* `GuiFastSelect` (never opened by ES): the initial letter is the
  case-sensitive first byte of the name (lowercase names start at "A"),
  the cursor search uses names (not sort names), an empty name counts as
  "A".
* `AsyncReqComponent` (never used by ES): `render` ignores the parent
  transform, visibility and children; every input is consumed.

## Deliberate differences

| Item | ES | Rust | Why |
|---|---|---|---|
| Re-entrant callbacks | inline | right after the event (see above) | the component is borrowed; same order of effects |
| Jump-to letters | `getChildrenListToDisplay()` re-filtered for each of the 63 letters | Batocera's initials, computed once | Batocera's behavior (N3) |
| `ViewController::get()` on the stack | pointer comparison | the bottom GUI | `main` pushes it first |
| Entries, labels, sorts and editors of the list options, filter menu and metadata editor | ES's | ES's kept, Batocera's added (see below) | Batocera's behavior by default (decision) |

## Follow-ups

| Gap | Fix |
|---|---|
| The gamelist views must open `GuiGamelistOptions` with a deferred push (they are borrowed during their input) | port of `IGameListView::input` |
| The `ext` modules call the `ViewController` / `CollectionSystemManager` contracts | none once those ports land; the fakes stay for the unit tests |

## Batocera features (game menu, editor, list options, filters)

Wave 2d of the Batocera inventory[^features]: G-1, G-2, G-4, G-7, the C5
editor, C7, the F8 entry, F11, N3, N4, plus the sort, filter, genre and
options wiring left by the earlier waves. Re-implemented from Batocera's
behavior[^b-gameoptions][^b-options][^b-filter][^b-mded], Batocera's
behavior by default without a switch[^decisions]. The menus keep ES's
look (the menu decision): ES's fonts, colors, sizes and centered
placement, no title image, no side panel; Batocera's group headers are
added with the menu framework and only show with a theme styling them
([menus](/porting/batocera-menus.md)[^menus]).

| Item | Where |
|---|---|
| G-1 game menu | `app::guis::gui_game_options::GuiGameOptions` (new) |
| G-7 SCRAPE in the game menu | `GuiGameOptions` (`State::scrape`) |
| C7 favorites and custom collections from the game menu | `GuiGameOptions` (`toggle_favorite`, `toggle_in_custom_collection`) |
| F8 FIND SIMILAR GAMES entry | `gui_game_options::{find_similar_games, MAX_SIMILAR_GAMES}` |
| E5 subset: ADVANCED GAME / SYSTEM OPTIONS | `gui_game_options::{open_configuration, configuration_gui, add_features, add_feature_item, emulator_choices, has_configuration}` |
| G-4, F2, F11, N3, N4, C5 entries | `app::guis::gui_gamelist_options` (`initial_letter`, `entries_letters`, `is_dynamic_collection`) |
| F9 menu, C5 editor | `app::guis::gui_gamelist_filter` (`GuiGamelistFilter::new_collection`, `set_on_finalize`) |
| G-2 | `app::guis::gui_meta_data_ed` (`editor_keys`) |
| F1, F2 in the fast select | `app::guis::gui_fast_select` |

### Game menu (G-1, G-7, C7, F8)

`GuiGameOptions::new(game)` builds Batocera's menu for the game or folder
under the cursor, titled with its name:

| Group | Entries |
|---|---|
| GAME (games) | LAUNCH (OPEN in an image viewer system), FIND SIMILAR GAMES... (not for image viewers), DELETE GAME / DELETE ITEM (full UI mode, after ES's confirmation) |
| COLLECTIONS (full UI mode) | ADD TO / REMOVE FROM FAVORITES and each enabled static custom collection, for a game of a game or group system; with more than one collection to add to, one ADD TO CUSTOM COLLECTION... entry opens their list; DELETE COLLECTION on a custom collection's folder |
| OPTIONS (full UI mode, not a placeholder, an image viewer or a collection folder) | SCRAPE, ADVANCED GAME OPTIONS (games of a system with options), EDIT THIS GAME'S METADATA / EDIT FOLDER METADATA |

B and SELECT close it; X opens ADVANCED GAME OPTIONS when offered (help
prompts `close`, `advanced game options`). The constructor reads no view,
so a view may push it from its own input. Opening it is up to the views
(N1, N2, wave 2a).

* LAUNCH: `ViewController::launch` after the menu is closed (deferred).
* DELETE GAME: the source game, ES's deletion (collection files, then the
  view's `remove(game, true, true)`, ES's shared-media check kept).
* Favorites: Batocera's direct toggle (no double press), the filter index
  updated, the game journaled for the gamelist recovery, the collections
  refreshed, a toast (`Added 'X' to 'FAVORITES'`).
* A custom collection: ES's edit mode is entered quietly for one toggle
  (`set_edit_mode(name, quiet)`, `toggle_game_in_collection`), then the
  previous edit mode comes back (leaving it saves the collection file);
  `DoublePressRemovesFromFavs` is off for that toggle. The manager does
  the bookkeeping and shows ES's popup. Dynamic collections (a `.xcc`
  file) are not offered.
* DELETE COLLECTION: Batocera's confirmation, `delete_custom_collection`,
  then the enabled list, the systems list and the views are reloaded.
* SCRAPE (G-7): `GuiGameScraper` on the source game; the result is
  merged at once (the game's favorite, hidden, kid game flags, tags and
  statistics kept, and the media the result has none of; the scraper's
  game id taken), the scrape date set, languages and region detected
  again, the filter index updated, the game journaled and the views told.
* FIND SIMILAR GAMES (F8): Batocera's relevance search
  (`FileFilterIndex::set_text_filter(name, true)`, `show_file_score`) over
  the displayed games of every game system, ordered by
  `file_sorts::sort_by_relevance`, at most 100; a menu lists them
  (`NAME [SYSTEM]`) and picking one shows it in its system's game list.
  NO GAMES FOUND otherwise.

### Options engine menus (E4/E5 subset)

`open_configuration(title, config_name, system, game)` is Batocera's
`popSpecificConfigurationGui`[^b-menu] on the
[options engine](/porting/batocera-options.md)[^options], used by ADVANCED GAME OPTIONS
(`<system>["<rom>"]`) and ADVANCED SYSTEM OPTIONS (`<system>`):

* EMULATOR (systems with a choice): AUTO, then each emulator, or
  `emulator: core` per core (Batocera's labels); picking one stores
  `emulator` / `core` (`FileData::set_emulator` / `set_core`, or the
  system keys) and reopens the menu with that emulator's options.
* The options of `es_features.cfg` for the resolved emulator and core
  (`features_for`) that are available (`is_available`) and offered in the
  current mode (`is_offered(mister_mode)`: no RetroArch option in MiSTer
  mode, MGL options only there; MiSTer mode is a `<mister>` spec and the
  MiSTer framebuffer driver, as at launch), grouped by `group` (groups
  sorted by name, ungrouped first), the options of a `submenu` behind an
  entry listing the values set.
* Editors per preset: lists (AUTO, then the available choices), the
  switch kinds (their stored values), `switchauto` as AUTO / ON / OFF, the
  sliders, text and password rows, the file browsers; "Current setting :
  X" under an option inheriting a system or global value.

### Gamelist options (G-4, F2, F11, N3, N4, C5)

Batocera's grouping with ES's entries kept, ES's title (OPTIONS):

| Group | Entries |
|---|---|
| NAVIGATION | RESET FILTERS (when the list is filtered), FILTER GAMES BY TEXT (the text shown, the popup filters at once), FILTER GAMELIST (ES's entry; the active filters under it, F11), SELECT RANDOM GAME (N4), JUMP TO ... (N3), LAUNCH SYSTEM SCREENSAVER (ES), SORT GAMES BY |
| COLLECTION (full UI mode) | ES's ADD/REMOVE GAMES TO THIS GAME COLLECTION, FINISH EDITING, GET NEW RANDOM GAMES; in a dynamic collection EDIT DYNAMIC COLLECTION FILTERS (its filters under it) and DELETE COLLECTION; in another custom collection DELETE COLLECTION; in a filtered game system (or "all") CREATE NEW DYNAMIC COLLECTION |
| OPTIONS (full UI mode) | ADVANCED SYSTEM OPTIONS (systems with options; a collection or group shows the game's system's), ES's EDIT THIS GAME'S / FOLDER'S METADATA |

* SORT GAMES BY lists `file_sorts::get_sort_types()` (28, with
  Batocera's icons), the root's sort selected. Closing with another sort
  stores it (`set_system_sort_id`, settings written) and sorts the root.
* JUMP TO ... is offered under any sort (N3): the initials of the games
  displayed in the cursor's folder (display names), the cursor's
  selected; jumping under another sort sorts by name first (remembered),
  then the cursor goes to Batocera's entry of that letter. Initials are
  the first character upper-cased with the Unicode table (F3), the
  initial consonant of a Hangul syllable (Batocera's chosung search),
  none for a Hangul vowel.
* SELECT RANDOM GAME: a random entry of the list displayed (`sURNG`).
* CREATE NEW DYNAMIC COLLECTION: the name popup (the text filter as
  default), then `CollectionFilter::create_from_system` writes
  `<name>.xcc`, the name joins `CollectionSystemsCustom` (settings
  written), the collection is added, the menus close and the views are
  reloaded on its system view.
* EDIT DYNAMIC COLLECTION FILTERS opens the filter menu on the
  collection's `CollectionFilter`; leaving it saves the file and reloads
  the collections.

### Filter menu (F9, C5 editor)

* Every dimension of `get_all_filter_data_decls()` with keys, in
  Batocera's order ([sorting and filters](/porting/batocera-sort-filter.md)[^sort-filter]); Batocera's dimensions are indexed when the menu opens
  (`ensure_extended_index(root)`: one pass over the system's games, once),
  so their yes / no and media keys show.
* Labels: YES / NO for `TRUE` / `FALSE`, `Unknown`, a tag after its icon,
  a sub-genre key (`PARENT / CHILD` with `PARENT` a key too) indented
  under its parent. Genre keys are ES's genre texts, as the index keeps
  them.
* `new_collection(filter)`: FIND GAMES (text) and SYSTEMS (the game
  systems; none or all selected means every system) first, the keys of
  every game system offered (their extended index built once), leaving
  applies the text, systems and filters and saves the `.xcc`, then runs
  `set_on_finalize`'s function.

### Metadata editor (G-2)

* ES's rows, in ES's order and look, then Batocera's: TAGS (the nine user
  tags with their icons, multi-select), FAN ART, TITLE SHOT, MANUAL,
  MAGAZINE, MAP, BEZEL (16:9), BOX BACKSIDE, GAME FAMILY, GENRES (the
  genre tree, sub-genres indented, multi-select), ARCADE SYSTEM,
  LANGUAGES, REGION. A folder gets HIDDEN, TAGS and the media rows
  (Batocera's folder rows).
* Media paths (ES's and Batocera's) are file browser rows: the value is
  shown relative to the system's folder (`./images/x.png`, `~/...`), the
  browser opens in the file's folder (manuals, magazines and maps also
  list documents, videos only videos), and the path is stored absolute as
  ES stores paths.
* Saving with a path picked outside the system's folder asks Batocera's
  question (YES copies the file to
  `<system folder>/<images|videos|manuals|magazines>/<rom>-<kind><ext>`,
  NO keeps the path, CANCEL keeps the editor open).
* The genre ids are computed from the genre text when the editor opens
  ([reference data](/porting/batocera-data.md)[^data],
  `convert_genre_to_genre_ids`; `genres` is kept in memory, so the game
  is not marked changed). Changing GENRES rewrites the genre text from
  the ids (`genre_string_from_ids(ids, false)`); changing the genre text
  (ES's row or a scrape) computes the ids again.
* Scraping into the editor keeps the favorite, hidden and kid game flags,
  a rating the result does not give, and the media it has none of.
* The emulator and core are chosen in ADVANCED GAME OPTIONS (stored as
  options, as on Batocera Linux), not in the editor.

### Fast select

The sorts are Batocera's 28 with their icons; the sort applied on
release is remembered for the system (settings written when it changed).

### Cost on the DE10-Nano (estimates)

| Feature | When used | When unused |
|---|---|---|
| Game menu | one menu (~10 rows) per opening; one membership check per enabled custom collection (each populated on its first check, as Batocera); one `stat` per custom collection for its `.xcc`; `es_features.cfg` read once per run when the system has emulators (the engine's cache) | nothing: built only when opened |
| FIND SIMILAR GAMES | one pass over the displayed games of every game system: per game a lower-cased copy and a few comparisons, a Jaro-Winkler on short buffers when needed (~50-100 ms for 20,000 games, once); at most 100 rows built | nothing |
| Favorites / custom collection toggle | one index update, one recovery journal write (favorites) or the collection file written when the quiet edit ends | nothing |
| Options menus | one row per option offered; values written to `es_settings.cfg` when the menu closes, only when set (untouched sliders store nothing) | nothing |
| Gamelist options | the initials of the displayed list (one pass, no allocation per game but the initial); 28 sort names; one `stat` for a custom collection's `.xcc` | nothing |
| Remembered sort | one setting written when the sort changes | no key stored |
| Filter menu | Batocera's dimensions indexed once per system (one pass over its games, ~10 map updates per game), then kept up to date; a dynamic collection's editor indexes every game system once | nothing at load |
| Metadata editor | 13 more rows for a game (9 for a folder); the genre table (38 KB, parsed once per run, ~60 KB resident) when a game is edited; the GENRES list holds ~150 short names while the editor is open | nothing until a game is edited |

### Batocera bugs fixed

| Batocera | Symptom | Fix |
|---|---|---|
| `GuiGamelistFilter::addFiltersToMenu` | skips the last one (kiosk) or two (kid) declarations by position, as ES does with ES's list; Batocera's list ends with TRACKBALL, SPINNER, PUBLISHER / DEVELOPER, which kiosk and kid modes lost instead of HIDDEN and KIDGAME | HIDDEN (kiosk, kid) and KIDGAME (kid) are left out by type |
| `ISimpleGameListView::getEntriesLetters`, `GuiGamelistOptions::jumpToLetter` | the letter is the first byte of the name, upper-cased: a name starting with a non-ASCII letter gives an invalid one-byte letter | the first character, upper-cased with the Unicode table |
| `GuiGamelistOptions` | CREATE NEW DYNAMIC COLLECTION and DELETE COLLECTION offered in kiosk and kid modes | full UI mode only, like ES's collection entries |
| `GuiMetaDataEd::fetchDone` | the kid game flag is replaced by the scraper's default | kept, like favorite and hidden |

### Deliberate differences from Batocera

| Item | Batocera | Rust | Why |
|---|---|---|---|
| Menu look | side panel sliding from the right (game menu), marquee as the title image, BACK buttons, 85 % max height | ES's centered menus, the game's name as title, no buttons | ES's menu look (decision) |
| Gamelist options title, filter entry | VIEW OPTIONS, OTHER FILTERS, JUMP TO GAME BEGINNING WITH THE LETTER | ES's OPTIONS, FILTER GAMELIST, JUMP TO ... | ES's entries kept, translations keyed on ES's strings |
| Text filter icon | a search icon of the menu theme | ES's arrow | no search icon in the resources |
| FIND SIMILAR GAMES | a temporary "all games" list view ordered by relevance | a menu of the 100 most relevant games, picking one shows it in its list | no temporary list view in the view controller yet (see integration); no "all games" collection built |
| Custom collection toggle | its own `toggleGameInCollection(game, name)` | ES's edit mode for one toggle; ES's popup | the manager's API (see integration) |
| GAME MEDIA, save states, netplay, NFC / Zaparoo, pad-to-key entries | shown when available | not shown | their features are not there yet (waves 3 and 4) |
| GAMELIST VIEW STYLE, VIEW CUSTOMIZATION | VIEW OPTIONS group | not shown | per-system view mode and theme configuration belong to the view controller and main menu agents |
| `switchauto` | a switch with an AUTO state | an AUTO / ON / OFF list | `SwitchComponent` has no AUTO state |
| Sliders | write their value at every close | write only when moved | no default written to `es_settings.cfg` |
| Metadata editor rows | Batocera's order, no genre text row, emulator and core rows on Windows | ES's rows in ES's order, then Batocera's; ES's genre row kept | ES's rows kept |
| Metadata editor subtitle | the path relative to the system | ES's `GAME: FILE.EXT` | ES's look |
| Tag and sort icons | the icon font | the glyphs, drawn once the icon font is bundled (name decorations, V4) | the font comes with V4 |

### Integration (other modules)

Done in the [integration pass](/porting/batocera-integration.md): the game menu opened from the game list (long
A), the named collection toggle, dynamic collections edited through the
manager's filter, the view style per system, VIEW CUSTOMIZATION, the
options menus of `gui_system_options` in place of `open_configuration`.
The list below is kept as written.

* Views (wave 2a): open `GuiGameOptions::new(&cursor)` from the game list
  (long A, Batocera's layout), with a deferred push like the options
  menu.
* Collection manager: a `toggle_game_in_collection(file, name)` for a
  named collection (no edit mode, no double press, a toast) can replace
  `toggle_in_custom_collection`; dynamic collections must be loaded
  (`<name>.xcc` listed with the custom collections, populated with
  `CollectionFilter::load` and `show_file` over the selected systems, not
  saved as `custom-<name>.cfg`), with a `reload_collection(name)` for
  EDIT DYNAMIC COLLECTION FILTERS; until then a new dynamic collection is
  created empty.
* View controller (wave 2b): a temporary game list ordered by relevance
  (Batocera's `getGameListView(all, true, exitFunc)`) for FIND SIMILAR
  GAMES; the per-system view mode (V2) for GAMELIST VIEW STYLE.
* Main and system menus (waves 2e, 2f): VIEW CUSTOMIZATION (theme
  configuration); `open_configuration` can serve, or be replaced by, the
  system options menu.
* Scrapers (wave 3a): `MetaDataList::importScrappedMetadata` with the
  scrape settings can replace `import_scraped_metadata`.
* Waves 3 and 4: GAME MEDIA (viewers, video), SAVESTATES, achievements,
  netplay, NFC / Zaparoo entries in `GuiGameOptions::new`.

## Verification

Characterization tests drive each GUI through `window::input` /
`window::update` on ROM tree fixtures with a keyboard config: the options
rows for every case (sorted by name or not, placeholders, kiosk, filters
disabled, collections bundle on a folder or a game, collection being
edited, random collection, retropie, screensaver behaviors), the jump-to
letters, the sort applied on close, filter and
metadata refreshes, launching the screensaver; the filter rows per UI
mode, popup selection, reset and apply; the metadata editor's rows,
editors, text popups, switch, save (index, collections, gamelist
written), close prompts (B, START, NO / YES), delete and scrape; the fast
select's letter repeat timing, sorts and cursor; the scraper flows
against local servers (search, info pane, thumbnail, image download and
accept, failed search shown with RETRY / CANCEL, failed download with
SKIP, input screen
and name override, automatic mode, approve mode with SKIP / STOP, the
summary messages, gamelist saving with the user's flags and statistics
kept, the start screen's filters, systems and
platform warning); `AsyncReqComponent` success and cancel. Batocera's additions: the game
menu's rows per game, folder and UI mode, launching and closing, the
favorites and custom collection toggles (quiet edit mode, list of
collections), deleting a game, FIND SIMILAR GAMES (relevance order, the
list, showing a game), the scraped metadata merge, the option editors
(inherited values, submenus, switches stored on close); the list
options' rows, Batocera's sorts with icons remembered per system, the
jump under another sort, Unicode and Hangul initials, the random game,
the text filter, the filter summary and RESET FILTERS, the dynamic
collection entries (editing, deleting, creating from the filters); the
filter menu's Batocera dimensions (indexed on open, labels, UI modes by
type) and the dynamic collection editor (text, systems, saved file,
finalize); the metadata editor's Batocera rows, tags and genres (ids
computed in memory, genre text rewritten), media paths (relative display,
copy of an outside file), the unset release date and the scrape keeping
the user's flags and media; the fast select's sorts and remembered sort.
`cargo fmt
--check`, `cargo build`, `cargo build --no-default-features`, `cargo
test`, `cargo clippy --all-targets -- -D warnings`, the ARMv7 `cargo
zigbuild` and `scripts/test-arm.sh` pass.

[^features]: Inventory of Batocera EmulationStation features (G-1, G-2, G-4, G-7, C5, C7, F8, F11, N3, N4)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^menus]: Settings-menu framework and file browser
[^b-gameoptions]: Batocera GuiGameOptions.cpp
[^b-options]: Batocera GuiGamelistOptions.cpp
[^b-filter]: Batocera GuiGamelistFilter.cpp
[^b-mded]: Batocera GuiMetaDataEd.cpp
[^b-menu]: Batocera GuiMenu.cpp (popSpecificConfigurationGui, addFeatures, addFeatureItem)
[^options]: Batocera options engine
[^sort-filter]: Batocera sorting, filters, search and dynamic collections
[^data]: Batocera reference data
[^es-options]: GuiGamelistOptions.cpp
[^es-filter]: GuiGamelistFilter.cpp
[^es-mded]: GuiMetaDataEd.cpp
[^es-fastselect]: GuiFastSelect.cpp
[^es-gamescraper]: GuiGameScraper.cpp
[^es-multi]: GuiScraperMulti.cpp
[^es-start]: GuiScraperStart.cpp
[^es-search]: ScraperSearchComponent.cpp
[^es-asyncreq]: AsyncReqComponent.cpp
[^es-main]: main.cpp
[^core-guis]: Core GUIs porting notes
[^app-scrapers]: Scrapers porting notes
