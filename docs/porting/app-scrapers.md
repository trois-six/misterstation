---
type: Porting Notes
title: Scrapers (Scraper, TheGamesDB, ScreenScraper, ScraperCmdLine, background scraper)
description: "How scraping works: ES's TheGamesDB and ScreenScraper scrapers in Rust, Batocera's media types, background runs and screens, the platform maps used on a MiSTer, and the ES bugs fixed."
tags: [porting, es-app, scrapers, thegamesdb, screenscraper, http, json, xml, batocera, threaded-scraper]
status: draft
sources:
  - { id: es-scraper, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/scrapers/Scraper.cpp, title: Scraper.cpp }
  - { id: es-scraper-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/scrapers/Scraper.h, title: Scraper.h }
  - { id: es-gamesdb, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/scrapers/GamesDBJSONScraper.cpp, title: GamesDBJSONScraper.cpp }
  - { id: es-gamesdb-res, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/scrapers/GamesDBJSONScraperResources.cpp, title: GamesDBJSONScraperResources.cpp }
  - { id: es-screenscraper, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/scrapers/ScreenScraper.cpp, title: ScreenScraper.cpp }
  - { id: es-screenscraper-h, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/scrapers/ScreenScraper.h, title: ScreenScraper.h }
  - { id: es-cmdline, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/ScraperCmdLine.cpp, title: ScraperCmdLine.cpp }
  - { id: es-search-component, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/components/ScraperSearchComponent.cpp, title: ScraperSearchComponent.cpp }
  - { id: rapidjson, resource: https://github.com/Tencent/rapidjson/blob/v1.1.0/include/rapidjson/reader.h, title: RapidJSON 1.1.0 reader.h }
  - { id: pugixml, resource: https://github.com/zeux/pugixml/blob/ee86beb30e4973f5feffe3ce63bfa4fbadf72f38/src/pugixml.cpp, title: pugixml.cpp (v1.15, ES's submodule) }
  - { id: core-utils, resource: /porting/core-utils.md, title: Core utilities porting notes }
  - { id: engines, resource: /porting/batocera-scraper-engines.md, title: "Batocera scraper engines" }
  - { id: bat-scraper, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/Scraper.cpp, title: "Batocera Scraper.cpp" }
  - { id: bat-screenscraper, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/ScreenScraper.cpp, title: "Batocera ScreenScraper.cpp" }
  - { id: bat43-screenscraper, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/scrapers/ScreenScraper.cpp, title: "Batocera 43.1 ScreenScraper.cpp (screenscraper_platformid_map, getSupportedMedias, sp2kcfg)" }
  - { id: bat-gamesdb, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/GamesDBJSONScraper.cpp, title: "Batocera GamesDBJSONScraper.cpp" }
  - { id: bat-threaded, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/ThreadedScraper.cpp, title: "Batocera ThreadedScraper.cpp" }
  - { id: bat-start, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiScraperStart.cpp, title: "Batocera GuiScraperStart.cpp" }
  - { id: bat-search, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/components/ScraperSearchComponent.cpp, title: "Batocera ScraperSearchComponent.cpp" }
  - { id: bat-metadata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/MetaData.cpp, title: "Batocera MetaData.cpp" }
---

# Scrapers

ES's scraper layer, ported function by function, with Batocera's media
types, merge rules, background scraping and screens. Requests go through
`core::http_req::HttpReq`, and every handle is a
`core::async_handle::AsyncHandle` polled by the UI
([core utilities](core-utils.md))[^core-utils].

## Files

| Origin | Rust |
|---|---|
| ES `scrapers/Scraper.{h,cpp}`[^es-scraper][^es-scraper-h] | `src/app/scrapers/scraper.rs` |
| ES `GamesDBJSONScraper`, `GamesDBJSONScraperResources`[^es-gamesdb][^es-gamesdb-res] | `games_db_json_scraper.rs`, `games_db_json_scraper_resources.rs` |
| ES `ScreenScraper`[^es-screenscraper][^es-screenscraper-h] | `screen_scraper.rs`, with Batocera's parts in `screen_scraper_extensions` |
| ES `ScraperCmdLine`[^es-cmdline] | `src/app/scraper_cmd_line.rs` |
| RapidJSON | `rapid_json.rs` |
| Batocera `ThreadedScraper`[^bat-threaded] | `threaded_scraper.rs` |
| Batocera `MetaDataList::importScrappedMetadata`[^bat-metadata] | `MetaDataList::import_scraped_metadata` |
| HfsDB, IGDB, ArcadeDB | [Batocera's engines](batocera-scraper-engines.md)[^engines] |
| MiSTer Game Artwork Databases, Libretro | [artwork sources](degauss-artwork-scrapers.md) |

`ScraperSearchHandle` owns a queue of requests and the shared list of
results. It takes a request out of the queue to update it, because the
request may add others. ES's exceptions are `Result<_, String>` with the
same text.

## How a search works

* The configured scraper (`Scraper::get`)[^bat-scraper] says which platforms and media it
  supports. Its requests run one after the other; the first platform that
  gives results ends the search. A request starts when its turn comes,
  where ES and Batocera send them all at once: fewer requests count
  against the ScreenScraper quota.
* **TheGamesDB**: ES's request, key and table of platforms. The names of
  developers, publishers and genres come from
  `~/.emulationstation/scrapers/gamesdb_*.json`, downloaded when missing.
  Batocera's other pictures (screenshot, title, logo, fan art, box back)
  cost one more request for all the results, only when a setting asks for
  one[^bat-gamesdb].
* **ScreenScraper**: ES's request, with Batocera's additions: the user's
  account, the language and region of the game or of the UI, and the MD5
  and size of the ROM (computed on a thread, then kept in the game's
  `md5`). A typed name searches by text.
* **HTTP 429**: tried again after `Retry-After`, or 15 s, five times. A
  manual search gives up when the wait is over 2 s, and any search when it
  is over 5 minutes: Batocera would wait any delay a server gives. A 404
  means no result. Other errors are shown with the server's text.
* `id:114416` typed as a name asks for that ScreenScraper game, or
  TheGamesDB game as in ES, whatever its system: an arcade game is listed
  under one of MAME's sub-systems.

### Credentials

ES's TheGamesDB key and ScreenScraper developer login, with the software
name `Emulationstation 2.12.0rp-dev`, are kept as they are. ScreenScraper puts logins in its media URLs, which ES and
Batocera log. Here every URL written to the log or to a message goes
through `core::utils::redact::url`, which hides passwords, keys and
tokens.

### ScreenScraper's platforms

There are two maps from platforms to ScreenScraper's systems: ES's, and
Batocera 43.1's[^bat43-screenscraper], which knows 69 more platforms. The
second is used on a Batocera installation and on a MiSTer, where 28
systems of the catalogue need it: without an id, a search by name finds a
game of any system. They differ only by missing entries, never by an id,
except that ES gives the Z-machine the Game Gear's.

On a MiSTer the Atari XE keeps ES's id (43, Atari 8-bit), which Batocera's
map lacks. Both maps have MiSTer's own machines
([catalogue](mister-systems.md#platforms-scrapers-and-themes)) and Windows:
`windows` (138) and `windows3x` (136). The MiSTer `windows` system asks for
both, since ao486's collections mix them
([MGL files](mister-mgl.md)).

## Media

| Rule | Detail |
|---|---|
| Kinds | image, thumbnail (box), marquee (logo), video, fan art, title screen, bezel, box back, map, manual, cartridge, magazine; each has its switch or its source setting |
| Choice | Batocera's lists of fallbacks[^bat-screenscraper] (screenshot, then title screen; 2D box, then 3D...), then the region: PREFERED REGION, the language's, world, US, Europe, Japan |
| Location | `<system folder>/images/<rom>-<suffix>.<ext>`, `videos/`, `manuals/`, `magazines/`; the gamelist stores `./images/...` |
| Pictures | resized in memory to `ScraperResizeWidth` x `ScraperResizeHeight` with ES's arithmetic, never enlarged, decoded within 64 MB; ScreenScraper scales them first |
| Fan art, bezel, box back | fit to the screen: a 1080p fan art kept whole is 8 MB of texture. Maps stay whole, for zooming |
| Videos, manuals, maps | written as they arrive, 1 GB at most: an endless answer would fill the card |
| Extension | from the answer's `Content-Type` |
| OVERWRITE MEDIAS off | a file already there is kept |
| Merge | the user's flags, tags and statistics are kept; so are names and descriptions, unless the user asks to overwrite them, and any media the result does not have |

Media are downloaded one after the other. The resize and the write happen
on the download's thread, so the UI never waits for the card.

## Background scraping

SCRAPE NOW[^bat-start] asks which games (all, or those missing media), how
recent a scrape to skip, and which systems. It then scrapes in the
background, takes the first result, and shows a progress card. ES's modal
screen, `GuiScraperMulti`, is not ported. A 401, 403, 423, 426, 430 or 431
answer, or a full disk, stops the run; other errors skip the game.

* **Threads**: none until a run, then as many as the ScreenScraper account
  allows, one without an account, eight at most. They sleep while they
  wait; Batocera's coordinator polls them in a loop that keeps a core
  busy.
* **HfsDB, IGDB and ArcadeDB** search from the game itself, which belongs
  to the UI thread. They run there, one game at a time, and wake the main
  loop only when a request ends.
* Metadata is changed on the UI thread only. The gamelists are written once
  per system when the run ends
  ([one checked write per run](degauss-artwork-scrapers.md)).
* UPDATE GAMELISTS and GAME COLLECTION SETTINGS are held while it runs.

## Screens

* **SCRAPER menu**: after ES's rows, Batocera's sources (IMAGE, BOX, LOGO),
  region, overwrite switches, media switches, INCLUDED SCRAPERS and
  accounts, in one list. BOX SOURCE leaves out the picture IMAGE SOURCE
  already takes. A Batocera installation shows Batocera 43.1's tabbed
  screen instead ([installation notes](batocera-installation.md)).
* **Manual search**[^es-search-component][^bat-search]: every included
  scraper that knows the system searches at the same time, and results
  appear as each answers. A accepts one once all have answered; BACK stops
  the wait and keeps what was found.
* **PADTOKEY SETTINGS** (`ScrapePadToKey`), on a Batocera installation
  only: ScreenScraper's key profile becomes the game's `.p2k.cfg`, read by
  `batocera-evmapy`.
* **HfsDB** needs the user's own account, where Batocera's builds carry a
  developer login: it is listed once the account is set.
* **Command line**: ES's prompts and answers. Like ES's, it does not
  scrape: that part is commented out there.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| Where | In ES | Here |
|---|---|---|
| `ImageDownloadHandle`[^es-scraper] | the old image is truncated before the answer is checked: an error page destroys it | written to a temporary file, renamed on success |
| the same | a file that cannot be opened is never reported | ES's message is shown |
| `ScraperSearchHandle` | a failed search becomes "done": network and quota errors show as "NO GAMES FOUND" | the error is shown, with RETRY, SKIP and CANCEL |
| `ScreenScraperRequest`[^es-screenscraper] | "game not found" is a 404 with plain text, reported as an XML error that ends the search | no result; the next platform is tried |
| `processGame`, ScreenScraper | a game known only in a region outside ES's lists gets an empty name, which replaces its own | the first name, date and media there are |
| `processGame`, TheGamesDB[^es-gamesdb] | an empty box list gives a URL that fails and blocks the result | no image |
| `ensureResources`[^es-gamesdb-res] | sleeps until its downloads end: the UI freezes, up to 90 s | the request waits, the UI runs |
| `writeResource` | written in place | atomic |
| `MDResolveHandle` | the server's format is the file's extension as is: `png/../../x` leaves the media folder | 1 to 8 letters or digits, else the URL's |
| `ScraperCmdLine`[^es-cmdline] | a closed terminal loops forever; Ctrl+C waits 50 s, then saves inside the signal handler, which may deadlock | the question ends; the handler only records the signal, and the main thread saves and exits |
| RapidJSON | recurses at each level: a small `[[[[...` overflows the stack | 256 levels at most |

Batocera bugs fixed: network errors were ignored and shown as "no games
found"; an answer that is not a picture was saved as one; a result without
a bezel or magazine cleared the user's; the extension of a media came from
the whole URL, its query included.

## Deliberate differences

* **JSON**: `rapid_json.rs` accepts the grammar of RapidJSON
  1.1.0[^rapidjson] and gives its error texts, which the user sees.
* **XML** is read by the port of pugixml[^pugixml]; ES's XPath queries are
  tree walks.
* **Pictures** are read and resized by the `image` crate, with a bilinear
  filter and FreeImage's JPEG quality (75). Pixels differ slightly, and
  rarer formats (TIFF...) are refused with FreeImage's message.
* TheGamesDB's box is ES's `large` size, not Batocera's `thumb`.
* Batocera's cookie jar and FastScrap are not included.

## ES quirks kept

* ScreenScraper: the second platform's request carries both `systemeid`
  (the server takes the last one). A platform without an id gives a
  request without `systemeid`; a system without a platform gives none.
* A missing `joueurs` sets players to an empty text.
* TheGamesDB: the platform filter is sent even when empty. An identifier
  that is not a number, or a box without `side`, drops the whole game.
* TheGamesDB's messages keep their final line break.
* A GIF that must be resized fails: FreeImage cannot write one.

## Cost

| Feature | Unused | Used |
|---|---|---|
| Registry, media kinds, filters | static tables | one listing per media folder when SCRAPE NOW filters |
| ROM hash | nothing | one short thread per search by file name; reads up to 128 MB, about 6 s from an SD card, once per game |
| Background scraper | no thread, no timer | 1 to 8 waiting threads, each with one picture in memory at most |
| Multi-engine search | one engine | one search per included engine |

[^es-scraper]: Scraper.cpp
[^es-scraper-h]: Scraper.h
[^es-gamesdb]: GamesDBJSONScraper.cpp
[^es-gamesdb-res]: GamesDBJSONScraperResources.cpp
[^es-screenscraper]: ScreenScraper.cpp
[^es-screenscraper-h]: ScreenScraper.h
[^es-cmdline]: ScraperCmdLine.cpp
[^es-search-component]: ScraperSearchComponent.cpp
[^rapidjson]: RapidJSON 1.1.0 reader.h
[^pugixml]: pugixml.cpp (v1.15, ES's submodule)
[^core-utils]: Core utilities porting notes
[^engines]: Batocera scraper engines
[^bat-scraper]: Batocera Scraper.cpp
[^bat-screenscraper]: Batocera ScreenScraper.cpp
[^bat43-screenscraper]: Batocera 43.1 ScreenScraper.cpp (screenscraper_platformid_map, getSupportedMedias, sp2kcfg)
[^bat-gamesdb]: Batocera GamesDBJSONScraper.cpp
[^bat-threaded]: Batocera ThreadedScraper.cpp
[^bat-start]: Batocera GuiScraperStart.cpp
[^bat-search]: Batocera ScraperSearchComponent.cpp
[^bat-metadata]: Batocera MetaData.cpp
