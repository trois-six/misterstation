---
type: Porting Notes
title: Gamelist and scraper GUIs (game menu, options, filter, metadata editor, scrapers)
description: "The screens opened from a game list (game menu, list options, filters, metadata editor, scraping): what comes from ES, what Batocera adds, and the bugs fixed."
tags: [porting, es-app, guis, gamelist, metadata, filter, scraper, batocera, collections, options]
status: draft
sources:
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

# Game list and scraper screens

The game menu, the list options, the filter menu, the metadata editor and
the scraper screens. ES's are ported function by function on top of
[the core GUIs](core-guis.md)[^core-guis] and
[the scrapers](app-scrapers.md)[^app-scrapers]; Batocera's entries are
added to them. The menus keep ES's look: its fonts, colors and centered
place. Batocera's group headers show only with a theme that styles them
([menus](batocera-menus.md))[^menus].

## Files

| Origin | Rust, in `src/app/` |
|---|---|
| ES and Batocera `GuiGamelistOptions`[^es-options][^b-options] | `guis/gui_gamelist_options.rs` |
| ES and Batocera `GuiGamelistFilter`[^es-filter][^b-filter] | `guis/gui_gamelist_filter.rs` |
| ES and Batocera `GuiMetaDataEd`[^es-mded][^b-mded] | `guis/gui_meta_data_ed.rs` |
| Batocera `GuiGameOptions`[^b-gameoptions] | `guis/gui_game_options.rs` |
| ES `GuiGameScraper`[^es-gamescraper] | `guis/gui_game_scraper.rs` |
| ES `GuiScraperStart`[^es-start] | `guis/gui_scraper_start.rs` |
| ES `ScraperSearchComponent`[^es-search] | `components/scraper_search_component.rs` |

Not ported: `GuiScraperMulti`[^es-multi] and the automatic modes that
served it, replaced by Batocera's background scraper; `GuiFastSelect` and
`AsyncReqComponent`[^es-fastselect][^es-asyncreq], which ES compiles and
never uses.

## Ownership and re-entrancy

* **Destructors.** ES applies a menu's changes when it deletes the menu.
  Here they are window close hooks (`window::set_close_hook`), which
  `remove_gui` runs at once, while the views and systems still exist. A
  Rust destructor would run after the event, when a full reload may have
  destroyed them.
* What ES's handlers reach through `this` lives in a shared state. A
  callback owned by one of its members holds a `Weak`, so that nothing
  keeps itself alive.
* The scraper's result list calls back while it is borrowed: the work is
  done right after, in ES's order.
* "Close everything" loops stop at the bottom GUI, the view controller,
  which `main` pushes first[^es-main].
* `GuiGamelistOptions::new` reads the game list view: a view opens it
  through `window::defer`.

In the unit tests, a private `ext` module replaces the view controller and
the collections, and the scrapers talk to local servers.

## Game menu

Batocera's menu for the game or folder under the cursor (long A in a game
list):

| Group | Entries |
|---|---|
| GAME | LAUNCH, or OPEN for an image; FIND SIMILAR GAMES...; DELETE GAME |
| COLLECTIONS | ADD TO or REMOVE FROM FAVORITES and each custom collection, in a list when there are several; DELETE COLLECTION on a collection's folder |
| OPTIONS | SCRAPE; ADVANCED GAME OPTIONS; EDIT THIS GAME'S METADATA |

GAME MEDIA, SAVESTATES, achievements and ZAPAROO entries show when the
game has them, netplay and pad-to-key entries on a Batocera installation
only. DELETE, COLLECTIONS and OPTIONS need the full UI mode. X opens the
advanced options.

* DELETE GAME deletes the game a collection entry stands for, with ES's
  rule for media that another game shares.
* SCRAPE merges its result at once and writes the gamelist
  ([merge rules](app-scrapers.md#media)).
* FIND SIMILAR GAMES compares the name with every game shown in the game
  systems and lists the 100 closest; choosing one shows it in its system.
  Batocera shows them in a temporary list view, which needs its "all
  games" collection.

ADVANCED GAME OPTIONS and ADVANCED SYSTEM OPTIONS show the emulator and
core, then the options of `es_features.cfg` that apply to them
([options engine](batocera-options.md))[^options][^b-menu]. On a MiSTer they
are the core's options, never RetroArch's. An option left on AUTO shows
the value it inherits.

## List options

| Group | Entries |
|---|---|
| NAVIGATION | RESET FILTERS; FILTER GAMES BY TEXT; FILTER GAMELIST, with the active filters under it; SELECT RANDOM GAME; JUMP TO ...; LAUNCH SYSTEM SCREENSAVER; SORT GAMES BY |
| COLLECTION | ES's entries for a custom or random collection; EDIT DYNAMIC COLLECTION FILTERS; DELETE COLLECTION; CREATE NEW DYNAMIC COLLECTION from a filtered list |
| OPTIONS | GAMELIST VIEW STYLE, VIEW CUSTOMIZATION, ADVANCED SYSTEM OPTIONS, EDIT THIS GAME'S METADATA |

* SORT GAMES BY offers Batocera's 28 sorts and remembers the choice for
  the system.
* JUMP TO ... works under any sort, where ES offers it by name only: it
  lists the first letters of the games shown, and jumping sorts them by
  name first. A Hangul syllable counts by its first consonant.
* CREATE NEW DYNAMIC COLLECTION saves the filters in use as a
  [dynamic collection](app-collections.md#dynamic-collections).

## Filter menu

It lists each filter that has values, in Batocera's order
([sorts and filters](batocera-sort-filter.md))[^sort-filter]. Batocera's own
filters are counted when the menu first opens for a system, in one pass
over its games. Genres are Batocera's normalized ones: a sub-genre is
indented under its parent and counts for it, and a genre with no known
name is not listed.

For a dynamic collection, the menu also has FIND GAMES and SYSTEMS, and
leaving it saves the `.xcc` file.

## Metadata editor

ES's rows, then Batocera's: TAGS, FAN ART, TITLE SHOT, MANUAL, MAGAZINE,
MAP, BEZEL, BOX BACKSIDE, GAME FAMILY, GENRES, ARCADE SYSTEM, LANGUAGES,
REGION. A folder has HIDDEN, TAGS and the media.

* Media are chosen in a file browser and shown relative to the system's
  folder. For a file outside it, the editor offers to copy it into the
  system's media folder.
* GENRES and ES's genre text follow each other: changing one rewrites the
  other ([reference data](batocera-data.md))[^data].
* A scrape keeps the user's flags, and the rating and media the result
  does not have.
* The emulator is chosen in ADVANCED GAME OPTIONS.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| Where | In ES | Here |
|---|---|---|
| `ScraperSearchComponent::update`[^es-search] | network, quota and login errors show as "NO GAMES FOUND" | the error, with RETRY, SKIP and CANCEL |
| `jumpToLetter` on a game without a name | loops forever | skipped |
| metadata editor with no release date | always asks "SAVE CHANGES?" and saves 1970 | an unset date is empty, and is no change |
| accepting without a callback ("NO GAMES FOUND - SKIP") | crash | nothing |

Batocera bugs fixed:

| Where | In Batocera | Here |
|---|---|---|
| filter menu in kiosk and kid modes | leaves out the last filters by position: PUBLISHER instead of HIDDEN | by type |
| JUMP TO letters | the first byte of the name: a broken letter for `É` | the first character |
| list options in kiosk and kid modes | may create and delete collections | full mode only |
| DELETE COLLECTION | the closing menu then saves its sort for the deleted collection and builds its view | forgotten first |
| a scrape in the editor | resets the kid game flag | kept |

## Differences from Batocera

| Batocera | MiSTerStation | Why |
|---|---|---|
| side panel, logo as the title, BACK buttons | ES's centered menu | ES's look |
| VIEW OPTIONS, OTHER FILTERS, JUMP TO GAME BEGINNING WITH THE LETTER | OPTIONS, FILTER GAMELIST, JUMP TO ... | ES's texts and translations |
| a slider saves its value at each close | only when moved | nothing is written for nothing |
| a switch with a third, automatic state | a list AUTO, ON, OFF | the switch component has two states |
| its order of rows in the editor, without the genre text | ES's rows, then Batocera's | ES's rows are kept |

## ES quirks kept

* A new search first clears the list, which starts a thumbnail request for
  the previous result, dropped at once.
* An HTTP error counts as a downloaded picture for the thumbnail.
* `GuiGameScraper` pauses the power saver, and only B resumes it.
* `GuiGamelistFilter`: B applies the filters and still says it did nothing.
* `GuiMetaDataEd` compares ratings as numbers, and logs a warning for an
  empty one.
* EDIT THIS GAME'S METADATA edits the source game of a collection entry.

## Cost

Nothing is read or built before a menu opens.

| Screen | When it opens |
|---|---|
| Game menu | about ten rows, one membership test per custom collection |
| FIND SIMILAR GAMES | one pass over the games: an estimated 50 to 100 ms at 20,000 games on the DE10-Nano |
| List options | one pass over the names shown, 28 sort names |
| Filter menu | one pass over the system's games, once; over every system's for a dynamic collection |
| Metadata editor | the table of genres, 38 KB, read once |

[^menus]: Settings-menu framework and file browser
[^sort-filter]: Batocera sorting, filters, search and dynamic collections
[^options]: Batocera options engine
[^b-gameoptions]: Batocera GuiGameOptions.cpp
[^b-options]: Batocera GuiGamelistOptions.cpp
[^b-filter]: Batocera GuiGamelistFilter.cpp
[^b-mded]: Batocera GuiMetaDataEd.cpp
[^b-menu]: Batocera GuiMenu.cpp (popSpecificConfigurationGui, addFeatures, addFeatureItem)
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
