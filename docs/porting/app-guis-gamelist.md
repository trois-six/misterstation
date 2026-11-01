---
type: Porting Notes
title: Gamelist and scraper GUIs (options, filter, metadata editor, fast select, scrapers)
description: How ES's GuiGamelistOptions, GuiGamelistFilter, GuiMetaDataEd, GuiFastSelect, GuiGameScraper, GuiScraperMulti, GuiScraperStart, ScraperSearchComponent and AsyncReqComponent map to MiSTerStation's Rust modules, with the ownership and re-entrancy design, the quirks kept and the deliberate differences.
tags: [porting, es-app, guis, gamelist, metadata, filter, scraper]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T14:00:00Z }
sources:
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
  input must defer the push.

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
| `GuiScraperMulti::acceptResult` (`GuiScraperMulti.cpp:116`[^es-multi]) | `game->metadata = result.mdl` resets favorite, hidden, kidgame, playcount and lastplayed, and saves the gamelist at once (Batocera study, A5) | the user's flags and the statistics are restored from the previous metadata (the single game scraper keeps the statistics too) |
| `ScraperSearchComponent::update` with `ScraperSearchHandle::update` (`ScraperSearchComponent.cpp:396-412`[^es-search]) | the second `status()` turns a failed search done: every network, quota or credential error shows "NO GAMES FOUND" | a failed search stays failed: `onSearchError` shows it with RETRY / SKIP / CANCEL (see [scrapers](/porting/app-scrapers.md), with the ScreenScraper 404 handled as no result) |
| `GuiGamelistOptions::jumpToLetter` on a game with an empty name | `continue` without changing the bounds: endless loop | stops on that game |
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
  (sortname, video, marquee, thumbnail, an edited name...) with the
  result's.
* `GuiGamelistFilter`: the last one (not full) or two (kid) filter
  declarations are skipped by position; every type gets an option list
  (and a `setFilter` on BACK) even when it has no key and no row; B applies
  the filters and still returns false.
* `GuiMetaDataEd`: an unset release date (`not-a-date-time`) reads back
  from the date editor as a date, so closing asks "SAVE CHANGES?" even
  without edits; ratings are compared as floats (`"0.0"` equals `"0"`),
  logging a warning for each string that isn't a complete number (empty
  ratings); `header` is unused; the `MD_TIME` editor is never built (the
  only time field is a statistic).
* `GuiGamelistOptions`: letters are C `char`s, signed on x86 and unsigned
  on ARM, so non-ASCII initials sort before or after the range depending on
  the target (`std::ffi::c_char` reproduces it); the jump-to letters come
  from the sort name, upper-cased, between `!` and `_`; jumping forces the
  "name, ascending" sort on close; "EDIT THIS ...'S METADATA" edits the
  source file of a collection entry.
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
| Jump-to letters | `getChildrenListToDisplay()` re-filtered for each of the 63 letters | computed once | same list, less work |
| `ViewController::get()` on the stack | pointer comparison | the bottom GUI | `main` pushes it first |

## Follow-ups

| Gap | Fix |
|---|---|
| The gamelist views must open `GuiGamelistOptions` with a deferred push (they are borrowed during their input) | port of `IGameListView::input` |
| The `ext` modules call the `ViewController` / `CollectionSystemManager` contracts | none once those ports land; the fakes stay for the unit tests |

## Verification

Characterization tests drive each GUI through `window::input` /
`window::update` on ROM tree fixtures with a keyboard config: the options
rows for every case (sorted by name or not, placeholders, kiosk, filters
disabled, collections bundle on a folder or a game, collection being
edited, random collection, retropie, screensaver behaviors), the jump-to
letters and the binary search, the sort applied on close, filter and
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
platform warning); `AsyncReqComponent` success and cancel. `cargo fmt
--check`, `cargo build`, `cargo build --no-default-features`, `cargo
test`, `cargo clippy --all-targets -- -D warnings`, the ARMv7 `cargo
zigbuild` and `scripts/test-arm.sh` pass.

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
