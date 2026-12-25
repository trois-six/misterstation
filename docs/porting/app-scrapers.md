---
type: Porting Notes
title: Scrapers (Scraper, TheGamesDB, ScreenScraper, ScraperCmdLine, background scraper)
description: How ES's scraper layer (search handles, registry, media download and resize, the TheGamesDB JSON and ScreenScraper XML scrapers, the command line scraper) maps to MiSTerStation's Rust modules, with Batocera's scraper core and screens (every media type, background scraping, multi-engine search, merge rules) and their costs, the ES bugs fixed, the preserved quirks and deliberate differences.
tags: [porting, es-app, scrapers, thegamesdb, screenscraper, http, json, xml, batocera, threaded-scraper]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-25T10:30:00Z }
sources:
  - { id: es-scraper, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/scrapers/Scraper.cpp, title: Scraper.cpp }
  - { id: es-scraper-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/scrapers/Scraper.h, title: Scraper.h }
  - { id: es-gamesdb, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/scrapers/GamesDBJSONScraper.cpp, title: GamesDBJSONScraper.cpp }
  - { id: es-gamesdb-res, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/scrapers/GamesDBJSONScraperResources.cpp, title: GamesDBJSONScraperResources.cpp }
  - { id: es-screenscraper, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/scrapers/ScreenScraper.cpp, title: ScreenScraper.cpp }
  - { id: es-screenscraper-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/scrapers/ScreenScraper.h, title: ScreenScraper.h }
  - { id: es-cmdline, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/ScraperCmdLine.cpp, title: ScraperCmdLine.cpp }
  - { id: es-search-component, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/components/ScraperSearchComponent.cpp, title: ScraperSearchComponent.cpp }
  - { id: rapidjson, resource: https://github.com/Tencent/rapidjson/blob/v1.1.0/include/rapidjson/reader.h, title: RapidJSON 1.1.0 reader.h }
  - { id: pugixml, resource: https://github.com/zeux/pugixml/blob/ee86beb30e4973f5feffe3ce63bfa4fbadf72f38/src/pugixml.cpp, title: pugixml.cpp (v1.15, ES's submodule) }
  - { id: core-utils, resource: /porting/core-utils.md, title: Core utilities porting notes }
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: engines, resource: /porting/batocera-scraper-engines.md, title: "Batocera scraper engines" }
  - { id: bat-scraper, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/Scraper.cpp, title: "Batocera Scraper.cpp" }
  - { id: bat-screenscraper, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/ScreenScraper.cpp, title: "Batocera ScreenScraper.cpp" }
  - { id: bat43-screenscraper, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/scrapers/ScreenScraper.cpp, title: "Batocera 43.1 ScreenScraper.cpp (screenscraper_platformid_map, getSupportedMedias, sp2kcfg)" }
  - { id: bat-gamesdb, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/GamesDBJSONScraper.cpp, title: "Batocera GamesDBJSONScraper.cpp" }
  - { id: bat-threaded, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/ThreadedScraper.cpp, title: "Batocera ThreadedScraper.cpp" }
  - { id: bat-start, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiScraperStart.cpp, title: "Batocera GuiScraperStart.cpp" }
  - { id: bat-search, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/components/ScraperSearchComponent.cpp, title: "Batocera ScraperSearchComponent.cpp" }
  - { id: bat-metadata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/MetaData.cpp, title: "Batocera MetaData.cpp" }
  - { id: batocera, resource: /research/batocera/report.md, title: "What MiSTerStation could take from Batocera's EmulationStation fork" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Scrapers: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md).
Every function is ported in ES's order with ES's comments and log
messages; quirks are kept and marked `// ES quirk:` in the code. HTTP goes
through `core::http_req::HttpReq` and the handles implement
`core::async_handle::AsyncHandle` (see the
[core utilities notes](core-utils.md)[^core-utils]).

## Files

| ES | Rust |
|---|---|
| `scrapers/Scraper.{h,cpp}`[^es-scraper][^es-scraper-h] | `src/app/scrapers/scraper.rs` |
| `scrapers/GamesDBJSONScraper.{h,cpp}`[^es-gamesdb] | `src/app/scrapers/games_db_json_scraper.rs` |
| `scrapers/GamesDBJSONScraperResources.{h,cpp}`[^es-gamesdb-res] | `src/app/scrapers/games_db_json_scraper_resources.rs` |
| `scrapers/ScreenScraper.{h,cpp}`[^es-screenscraper][^es-screenscraper-h] | `src/app/scrapers/screen_scraper.rs` |
| `ScraperCmdLine.{h,cpp}`[^es-cmdline] | `src/app/scraper_cmd_line.rs` |
| RapidJSON (library) | `src/app/scrapers/rapid_json.rs` (new) |
| Batocera `scrapers/ThreadedScraper.{h,cpp}`[^bat-threaded] | `src/app/scrapers/threaded_scraper.rs` (new) |
| Batocera `MetaDataList::importScrappedMetadata`[^bat-metadata] | `MetaDataList::import_scraped_metadata` (`src/app/meta_data.rs`) |
| Degauss's MiSTer Game Artwork Databases and Libretro sources | `mister_artwork_scraper.rs`, `libretro_scraper.rs`, `libretro_rdb.rs`, `local_db.rs` (new, see [Degauss's artwork sources](degauss-artwork-scrapers.md)) |

## API for the GUIs

What `ScraperSearchComponent`, `GuiGameScraper`,
`GuiScraperStart`, `GuiMetaDataEd` and `GuiMenu` call[^es-search-component]:

| ES | Rust |
|---|---|
| `ScraperSearchParams { system, game, nameOverride }` | `ScraperSearchParams { system: SystemDataRef, game: FileDataRef, name_override: String }` (`Clone`) |
| `ScraperSearchResult { mdl, imageUrl, thumbnailUrl, imageType }` | same fields in snake_case, `ScraperSearchResult::new()` (game metadata); Batocera's `scraper` and `urls` (the other media by metadata key: `set_url`, `media_url`, `has_media`) |
| `MAX_SCRAPER_RESULTS` | `MAX_SCRAPER_RESULTS` |
| `startScraperSearch(params)` | `start_scraper_search(&params) -> Box<ScraperSearchHandle>` |
| `handle->status()`, `getStatusString()` | `AsyncHandle::status()` / `get_status_string()` |
| `handle->getResults()` | `get_results() -> Ref<Vec<ScraperSearchResult>>` (clone it before dropping the handle, like ES copies it) |
| `getScraperList()` | `get_scraper_list() -> Vec<String>` (`["ScreenScraper", "TheGamesDB"]`, `std::map` order) |
| `isValidConfiguredScraper()` | `is_valid_configured_scraper()` |
| `resolveMetaDataAssets(result, search)` | `resolve_meta_data_assets(&result, &search) -> Box<MDResolveHandle>`, then `status()` and `get_result()` |
| `downloadImageAsync(url, saveAs)` | `download_image_async(url, save_as) -> Box<ImageDownloadHandle>` |
| `getSaveAsPath(params, suffix, ext)` | Batocera's `get_save_as_path(&query, &MediaKind, ext)` |
| `resizeImage(path, w, h)` | `resize_image(path, w, h)`, `resize_image_data(bytes, name, w, h)` (from memory); the size computation alone is `resize_dimensions` |
| Batocera `Scraper::getScraper(name)`, `isSupportedPlatform`, `isMediaSupported`, `hasMissingMedia`, `hasAnyMedia`, `search`, `getThreadCount` | `Scraper::get(name)` (`""`: the configured one), methods of the same names (`wanted_media` lists the media the settings ask for) |
| Batocera `ThreadedScraper::start/stop/isRunning` | `threaded_scraper::{start, stop, is_running}` |
| `run_scraper_cmdline()` | `scraper_cmd_line::run_scraper_cmdline()` (and `run_scraper_cmdline_io(input, output, install_signal_handler)`) |

The thumbnail shown while browsing results is not part of this layer: ES's
`ScraperSearchComponent` fetches `thumbnailUrl` (or `imageUrl`) itself
with an `HttpReq`. ES at this commit has no `startMediaURLsFetch` and only
downloads the `image` asset.

## Ownership

| ES | Rust |
|---|---|
| `std::vector<ScraperSearchResult>& mResults` in every request | `ScraperResults = Rc<RefCell<Vec<ScraperSearchResult>>>`, shared by the handle and its requests |
| `std::queue<std::unique_ptr<ScraperRequest>>` | `ScraperRequestQueue = Rc<RefCell<VecDeque<Box<dyn ScraperRequest>>>>` |
| `mRequestQueue` pointer of a list request | `Weak` link (the queue owns the requests: no cycle) |
| `class ScraperRequest : AsyncHandle` | `trait ScraperRequest: AsyncHandle` |
| `ScraperHttpRequest` + virtual `process` | `ScraperHttpRequest<P: ScraperHttpProcess>`; `TheGamesDBJSONRequest` and `ScreenScraperRequest` are the `P` (`new_list_request` / `new_game_request` build the whole request) |
| `setError` from `process` | `process` receives the request's `&mut AsyncHandleBase` |
| `MDResolveHandle::mFuncs` (handle + lambda capturing `this`) | `Vec<(Box<dyn AsyncHandle>, Box<dyn FnMut(&mut ScraperSearchResult)>)>` |
| file-scope `resources` of `GamesDBJSONScraper.cpp` | thread-local, `games_db_json_scraper::with_resources(f)` |
| C++ exceptions of the `get*OrThrow` helpers | `Result<_, String>` (the `what()` text) |

`ScraperSearchHandle::update` takes the front request out of the queue
while updating it (ES holds a reference into the queue) so that the
request may push more requests; it goes back to the front while in
progress.

## Behavior kept from ES

* A search runs its requests one after the other through `update()`;
  the first error empties the queue and becomes the search's error
  (shown by `ScraperSearchComponent`, see "ES bugs fixed").
* TheGamesDB: URL `https://api.thegamesdb.net/v1/Games/ByGameName` (or
  `ByGameID` for a name override `id:<n>`), ES's API key and field list,
  `&filter%5Bplatform%5D=` with the mapped platforms (table copied
  exactly, 76 entries), clean name by default; developer, publisher and
  genre names come from `~/.emulationstation/scrapers/gamesdb_{developers,publishers,genres}.json`,
  downloaded from `/Developers`, `/Publishers`, `/Genres` when missing or
  unreadable. `process` blocks (up to 90 s, polling every 500 ms) until
  those downloads finish, as in ES. Release date `%Y-%m-%d`, players as an
  int, boxart: front side first, else the first image. The rating is not
  scraped by ES.
* ScreenScraper: `https://www.screenscraper.fr/api2/jeuInfos.php` with the
  scrambled dev id / password (`Utils::String::scramble` with ES's key,
  applied at run time), softname `Emulationstation 2.12.0rp-dev`,
  `output=xml`, `romnom` = the file name (not the clean name); platform
  table copied exactly (84 entries); region `us`, language `en`, media
  `box-2D`, ES's fallback lists for names, synopsis, genre, dates and media;
  `&nbsp;` replaced by spaces; rating `note / 20` printed like
  `std::stringstream << float` when `ScrapeRatings` is on; image type from
  the media's `format`; thumbnail `imageUrl + "&maxheight=250"`.
* Media sizes: `ScraperResizeWidth` x `ScraperResizeHeight` with ES's
  `float` arithmetic and `(int)` truncation (0 keeps the aspect ratio),
  saved in the format the picture was read in. Where they are saved and
  which ones: see "Batocera's scraper core".
* ScraperCmdLine: the same prompts, answers and output (the header
  names MiSTerStation, `MiSTerStation scraper` underlined to its length,
  where ES's names itself), then
  `ACTUALLY THIS IS STILL TODO` (ES's scraping block is commented out; the
  comment is kept). `std::cin` rules are reproduced by `Cin`.

## ES bugs fixed

Marked `// ES bug fixed:` in the code; the reference tests treat them as
documented deviations. Items A1 and A9 of the Batocera study[^batocera].

| ES | Symptom in ES | Fix |
|---|---|---|
| `ImageDownloadHandle::update` (`Scraper.cpp:220-242`[^es-scraper]) | the image is truncated before the response is checked: an error page, a `NOMEDIA` text, an empty body or a short write destroys an image `gamelist.xml` still references, or leaves a corrupt orphan | written and resized in `<stem>.tmp<ext>` (extension last, the type detection falls back on it), synced, renamed over the image on success, removed on failure; a successful download gives ES's file. The resize and the write run on the download's thread (`HttpReq::with_options_then`), never in the UI's update: a manual scrape no longer waits on the card for each image (quality review L16) |
| same, `stream.bad()` after opening | a failed open only sets failbit, so "Failed to open image path to write. Permission error? Disk full?" is never reported (the resize fails with another message, or a 0 x 0 target "succeeds" without a file) | the open failure is reported with that message |
| `ScraperSearchHandle::update` (`Scraper.cpp:60`[^es-scraper]) | only `ASYNC_DONE` returns early; `ScraperSearchComponent::update` calls `status()` twice, so a failed search turns done: network, quota and credential errors show as "NO GAMES FOUND" | `ASYNC_ERROR` returns early too: `onSearchError` shows the error (RETRY / SKIP / CANCEL) |
| `ScreenScraperRequest::process` (`ScreenScraper.cpp:183-200`[^es-screenscraper]) | ScreenScraper answers an unknown game with a 404 and plain text, parsed as XML: "Error parsing XML", and the error empties the queue, so the other platforms are never tried | a 404 is a request done without result (Batocera) |
| `ScreenScraperRequest::processGame` (`ScreenScraper.cpp`[^es-screenscraper]) | a game ScreenScraper names, dates or illustrates only in regions outside the fallback lists (`br`, `kr`, `asi`, `au`...) gets an empty name, which replaces its name in the gamelist, and no date or media | the first name, date and media of each type given are taken after the lists (see [Degauss's small features](degauss-small-features.md)) |
| `processGame` boxart (`GamesDBJSONScraper.cpp:341-347`[^es-gamesdb]) | an empty boxart list gives `base_url + "/"` image URLs, whose download fails and blocks accepting the result | no image URL |
| `ensureResources` (`GamesDBJSONScraperResources.cpp:82-110`[^es-gamesdb-res]), called by `TheGamesDBJSONRequest::process` (`GamesDBJSONScraper.cpp:394`[^es-gamesdb]) | sleeps in a loop until the developer, publisher and genre downloads end: during a manual search the UI thread freezes, up to 90 s on a slow server | the answer waits for them without blocking (`ScraperHttpProcess::is_ready`, the request stays in progress and is polled), still at most 90 s, then is processed without them ("Timed out while waiting for resources") |
| `writeResource` (`GamesDBJSONScraperResources.cpp:147`[^es-gamesdb-res]) | written in place: an interrupted write leaves a resource that fails to load | `write_file_atomic` |
| ScraperCmdLine filter and platform loops (`ScraperCmdLine.cpp:50-52, 94-113`[^es-cmdline]) | a closed terminal after an invalid filter number or a platform name loops forever (the failed stream keeps the old value) | a failed stream ends the question |
| `MDResolveHandle` (`Scraper.cpp:151-153`[^es-scraper]) | the server's media format (ScreenScraper's `<media format=...>`) is the file extension as is: `png/../../x` makes the file name a path out of the media folder | only `.` and 1 to 8 ASCII letters or digits are taken, anything else falls back on the URL's extension |
| ScraperCmdLine `handle_interrupt_signal` (`ScraperCmdLine.cpp:18`[^es-cmdline]) | `sleep(50)` takes seconds: Ctrl+C hangs 50 s before saving and exiting | no sleep: it saves and exits at once |
| ScraperCmdLine `handle_interrupt_signal` (`ScraperCmdLine.cpp:18-29`[^es-cmdline]) | logs, deletes the systems (writing the gamelists) and exits inside the signal handler: a deadlock or a corrupted heap when the signal lands in the allocator or the log's lock, and no gamelist saved when it lands on another thread (its own, empty, system vector) | the handler only records the signal and forwards it to the reading thread (`tgkill`), installed without `SA_RESTART` so the terminal read fails with `EINTR`; that thread logs, saves and exits. A Ctrl+C landing between the check and the read is seen at the next one |

## ES quirks preserved

| Quirk | Where |
|---|---|
| ScreenScraper: `path` is not reset between platforms, the second request carries `&systemeid=A&systemeid=B` (the server takes the last one) | `screenscraper_generate_scraper_requests` |
| ScreenScraper: every platform without id adds one request without `systemeid`; no platform at all gives no request (search done, no result) | same |
| ScreenScraper: a missing `joueurs` sets players to `""` | `process_game` |
| TheGamesDB: `&filter%5Bplatform%5D=` is added even when no platform maps | `thegamesdb_generate_json_scraper_requests` |
| TheGamesDB: a non-int id in `developers` / `publishers` / `genres` (or a boxart entry without `side`) drops the whole game | `process_game` |
| TheGamesDB: the warnings / errors keep their trailing `"\n"` | `process`, `load_resource`, `ensure_resources` |
| FreeImage cannot save a rescaled GIF (palettized images become 24/32 bits, the GIF plugin refuses them): GIF downloads fail | `save_image` |

## Batocera's scraper core

Features S1-S4, S10, S11, S15-S23, S27, S28 of the Batocera
inventory[^features], re-implemented from Batocera's behavior, with
Batocera's behavior by default and no switch back to ES's[^decisions].

| Item | Behavior |
|---|---|
| S1 engine registry | `scraper::scrapers()`[^bat-scraper]: ScreenScraper and TheGamesDB, then the [engines](batocera-scraper-engines.md)[^engines] of `scraper_engine::engines()` (HfsDB, IGDB, ArcadeDB) whose `is_available()` holds, each a `Scraper` with its media, platform check and thread count (`max_threads`). ScreenScraper and TheGamesDB search from a `ScraperQuery` (any thread); the other engines from the game itself (`ScraperGenerate::Params`, UI thread). MiSTerStation's MiSTer Artwork and Libretro (`LOCAL_SCRAPERS`, [Degauss's artwork sources](degauss-artwork-scrapers.md)) come last and search from a `ScraperQuery`; only their results' `file://` media are read (`reads_local_files`); `ScraperQuery::unattended` (the background scraper) makes them give only the results they are sure of |
| S2 media capabilities | `Scraper::is_media_supported` drives the SCRAPER menu rows and the "missing media" filters (`wanted_media`) |
| S3 first platform with results | `ScraperSearchHandle::update` drops the requests left once one gave results. MiSTerStation: a request starts when it reaches the front of the queue (ES and Batocera start them all at once), so the dropped ones are never sent: fewer requests against the ScreenScraper quota |
| S4 rate limiting | HTTP 429: retried after 15 s, or after `Retry-After` when given (an HTTP date counts too), 5 tries (upstream e0048caf[^upstream]: Batocera retried once after a `Retry-After`); a manual search (the SCRAPE screen, `ScraperSearchParams::is_manual_scrape`) fails with "Requests limit exceeded" when the wait is over 2 s (upstream 8daf3899); 404 is no result. The wait is a deadline checked when the request is updated: never a sleep on the UI thread (a background worker sleeps until the deadline, or until its run is stopped). A `Retry-After` over 5 minutes (`MAX_RETRY_AFTER`) gives up the request (see below). Other HTTP errors fail the search with the server's text and its status (`error_code`) |
| S5 (part) account | `ScreenScraperUser` / `ScreenScraperPass` (typed in the SCRAPER menu) sent as `ssid` / `sspassword` (`screen_scraper_extensions`); ES's developer credentials kept; `<maxthreads>` of `ssuserInfos.php` (`ThreadCountRequest`, non-blocking, waited for by the first worker) gives the background scraper's thread count; anonymous: one, without asking |
| S6-S9 (wiring) | ScreenScraper uses `screen_scraper_extensions`: `api.screenscraper.fr`, `jeuRecherche.php` for typed names, `RegionLanguage` (ROM tags, UI language), `apply_game_metadata`, `media_languages` + `find_media` + `ensure_url`. The requests are built from a `ScraperQuery` (`screenscraper_generate_scraper_requests`), not from the game's `FileData` (UI thread), so that workers can search |
| S10 media fallbacks | Batocera's rip lists[^bat-screenscraper] (screenshot then title screen, mix v1/v2, 2D then 3D box, wheel then HD wheel, steel, carbon, marquee, normalized video then video...), region order language, region, world, US, Europe, Japan, ScreenScraper, custom, none; PREFERED REGION (`ScraperRegion`) first for media; `#screenscraperserveur#` replaced |
| S11 TheGamesDB media | screenshot, title screen, clear logo, fan art (large), back box from `/v1/Games/Images`, only when a setting asks for one of them[^bat-gamesdb]. Lean: one request for all the games of the answer (`games_id=1,2,3`; Batocera one per game). Rating `-1` (kept); a result without description nor media is dropped |
| S15 location | `<system folder>/images/<rom>-<suffix>.<ext>` (`image`, `thumb`, `marquee`, `fanart`, `titleshot`, `map`, `bezel`, `cartridge`, `box`, `boxback`, `wheel`), `videos/`, `manuals/`, `magazines/`; the scanner skips these folders (D30); `gamelist.xml` stores them as `./images/...` as ES does for local art |
| S16 videos | `ScrapeVideos`; streamed to `<file>.tmp` through the HTTP client's 64 KiB buffer, renamed when complete: never in memory; videos, manuals, magazines and maps stop at 1 GiB (Batocera has no limit: an endless answer filled the card) |
| S17 extra media | fan art, bezel, box back, map, manual, title shot, cartridge switches. Lean: fan art, bezel and box back are shrunk to fit the screen (Batocera keeps them full size: a 1080p fan art is 8 MB of texture); maps are kept (the viewer zooms) |
| S18-S20 sources | IMAGE SOURCE (`ScrapperImageSrc`), BOX SOURCE (`ScrapperThumbSrc`), LOGO SOURCE (`ScrapperLogoSrc`) |
| S21 sequential media | `MDResolveHandle` downloads the media one after the other; `get_current_item`; the manual search's busy text says "DOWNLOADING VIDEO" |
| S22 Content-Type | the extension of `image/*` / `video/*` answers replaces the expected one (`.jpeg` -> `.jpg`, `svg+xml` -> `.svg`, `quicktime` -> `.mov`) |
| S23 OVERWRITE MEDIAS | `ScrapeOverWrite` off (or the "missing any media" filter): an existing file (the game's, or the target) is kept, 1-2 cached `stat`s per media |
| S27, S28 merge | `MetaDataList::import_scraped_metadata`: names and descriptions kept when OVERWRITE NAMES / DESCRIPTIONS are off, the user's flags (favorite, hidden, kid game), tags, region, languages and statistics kept (the scraper's `id` taken), media the result lacks or the ScreenScraper settings exclude kept, a negative rating ignored, `ZZZ(notgame)` hidden; per-engine `<scrap name date>`. The game menu's SCRAPE uses it |
| S30 (hook) ROM hash | a ScreenScraper search by file name sends `romtype=rom`, the MD5 and the size (`hasher::screen_scraper_rom_query`, on a thread of its own: `ScreenScraperRomRequest`), the MD5 kept in the game's `md5` |
| B12 | pictures are resized in memory (never read back from the SD card), not enlarged (Batocera), decoded with a 64 MiB limit; ScreenScraper scales them first (`&maxwidth=W` or `&maxheight=H`, both for full-screen media; not maps) |

### Batocera bugs fixed and differences

| Batocera | Here |
|---|---|
| Network (I/O) errors are ignored: "no games found" | reported, as ES (manual search: RETRY / SKIP / CANCEL; background: the game is skipped) |
| A media whose answer is not a picture is saved as is | dropped (no file, no metadata), the other media go on |
| `importScrappedMetadata` copies `bezel` and `magazine` even when the result has none, clearing the user's | every path key is kept when the result has none |
| A media URL's extension is taken from the whole URL (query included) | from its path |
| Any `Retry-After` is waited for (up to 68 years, or any date): a background worker answered `Retry-After: 86400` sleeps a day, and STOP cannot end the run | a delay over 5 minutes gives up the request (no result); the background workers' waits end as soon as the run is stopped |
| TheGamesDB box from the `thumb` size | the `large` size (ES's) |
| Cookie jar, FastScrap (S33), pad-to-key (S34) | not taken |

### A game by its ScreenScraper number

MiSTerStation (Degauss 1.3.5 and 1.3.6 have it): `id:114416` typed as the
name of a manual search is that ScreenScraper game, in one `jeuInfos.php`
request with `gameid` (and the `systemeid` of the system's first known
platform). The answer is taken whatever its system: an arcade game is
listed under a sub-system of MAME's. `id:` is read without case, blanks
around it are ignored, and anything but a positive number after it stays
a name. ES's TheGamesDB scraper already took its own numbers that way.
The answer to a number of another system was not checked against the
real server (no request was sent).

## Background scraping (S26)

`threaded_scraper` (Batocera's `ThreadedScraper`[^bat-threaded]): SCRAPE
NOW scrapes in the background with the configured scraper, first result
accepted, a progress card ("SCRAPING n/total", the game), then the toast
"SCRAPING FINISHED. UPDATE GAMELISTS TO APPLY CHANGES.". A 401, 403, 423,
426, 430, 431 answer or a full disk stops the run ("SCRAPE FAILED : ...");
other errors skip the game. A game without result gets its scrape date
only. `menu_stubs::scraper_is_running` / `stop_scraper` answer the menus
that are disabled while it runs (UPDATE GAMELISTS, collections).

* Engines searching from the game itself (HfsDB, IGDB, ArcadeDB, one
  game at a time as their `max_threads` say) run on the UI thread: each
  step polls the game's search or media and posts itself again (no
  thread; Batocera's coordinator thread polls in a busy loop). A step
  that finds its request still in progress posts itself without waking
  the main loop (`UiThread::post_quiet`): the loop may wait for events
  between two looks instead of running frames for the whole run. The
  scrapers' requests made on the UI thread wake it when they end
  (`wake_ui_when_done`, `scraper::wakes_ui`; a background worker's,
  which it blocks on, do not), so do the ROM preparations
  (`DeferredRequest`); a wake-up within 2 s (`UI_POLL_MS`,
  `power_saver::wake_in`) remains as a safety net, which only a 429
  retry deadline relies on. A step that made progress (a new search, the
  media, the next game) wakes it.
* Threads: none until a run; then as many workers as the account's
  `<maxthreads>` (one anonymous or with TheGamesDB), at most 8. Each worker
  blocks on its requests (`ScraperSearchHandle::wait`,
  `MDResolveHandle::wait`); Batocera's coordinator polls them in a busy
  loop (a core at 100 %). Results reach the UI thread through
  `window::UiThread::post` (eventfd wake-up): the games' metadata is only
  touched there (index updated, metadata merged, languages and regions
  detected again, recovery journal written).
* MiSTerStation (Degauss parity): when the run ends (finished, stopped
  or failed), the gamelist of each system it scraped is written once,
  read back and checked first, the previous one kept as a numbered,
  dated backup (three kept); see
  [Degauss's artwork sources](degauss-artwork-scrapers.md), "One checked
  gamelist write per run". ES's GuiScraperMulti wrote it after each
  game; Batocera's run only journals the games.
* Memory: per worker, its stack, the current answer and media (a picture
  decoded in memory, at most 64 MiB; videos and manuals stream to disk);
  on the UI thread, a `ScraperQuery` copy per queued game (a few hundred
  bytes).
* ES's modal GuiScraperMulti is not ported: SCRAPE NOW scrapes in the
  background instead (see [the gamelist GUIs](app-guis-gamelist.md)).

## Scraper screens (S24, S25, S29, S31)

* SCRAPER menu (`menu_stubs::scraper_settings_rows`,
  `gui_scraper_start::add_scraper_settings_rows`): after ES's SCRAPE FROM
  and SCRAPE RATINGS (Batocera's COMMUNITY RATING), Batocera's OPTIONS
  (IMAGE / BOX / LOGO SOURCE, PREFERED REGION, OVERWRITE NAMES /
  DESCRIPTIONS / MEDIAS, SCRAPE FOR: video, fan art, bezel, box back, map,
  manual), MANUAL SCRAPE > INCLUDED SCRAPERS (`DisabledManualScrapers`)
  and the SCREENSCRAPER account (USERNAME, PASSWORD), in ES's look (one
  list; Batocera's SCRAPE / OPTIONS / ACCOUNTS tabs). The rows follow the
  scraper configured when the menu opens. As Batocera, BOX SOURCE leaves
  out the picture IMAGE SOURCE takes (BOX 2D or BOX 3D), and gets it back
  when the image source changes again.
* On a Batocera installation, SCRAPER opens Batocera 43.1's tabbed screen
  instead (`gui_scraper_start::open_batocera`: SCRAPE with SCRAPE FROM and
  the filters below, OPTIONS with COMMUNITY RATING and FANART, ACCOUNTS;
  see [the Batocera installation notes](batocera-installation.md)).
* On a Batocera installation ScreenScraper uses Batocera 43.1's platform
  map[^bat43-screenscraper] (154 platforms; ES's 86 elsewhere): Amiga CD32,
  Amiga CDTV, EasyRPG, GX4000, MSX2, SuperGrafx (and through it SYSTEMS
  INCLUDED) were left out, 53 systems selected on the cabinet where
  Batocera 43.1 selects 59 (OD-Commander, unknown to both, is the 60th).
* **On a MiSTer** too (the owner's decision of 2026-12-18), with the
  Atari XE kept from ES's map (`MISTER_ES_PLATFORMS`); ES's map stays
  elsewhere (ES-replacement mode off MiSTer, off Batocera). The maps
  differ only by entries one of them lacks, never by an id:
  * only in ES's: `atarixe` (43, ScreenScraper's Atari 8-bit, the Atari
    800's: kept on MiSTer; Batocera's map notes it as missing) and
    `zmachine` (21, the Game Gear's id: an ES mistake, dropped on MiSTer,
    a Z-machine game being then searched without a system id instead of
    among the Game Gear's; no MiSTer core uses it);
  * only in Batocera's: 69 platforms, of which the MiSTer catalogue's
    systems `advision`, `adam`, `amigacd32`, `apple2gs`, `arcadia`,
    `arduboy`, `astrocade`, `atom`, `bk`, `camplynx`, `cdimono1`,
    `creativision`, `electron`, `fm7`, `gamate`, `gamecom`, `loopy`,
    `megaduck`, `ngage`, `oric`, `pet`, `pv1000`, `scv`, `supervision`,
    `supracan`, `sv328`, `vc4000` and `vic20` (28) are now searched with
    their system id (before, one request without `systemeid`, which
    finds a game of any system of that name) and offered in SYSTEMS
    INCLUDED; no system of the catalogue loses its id. The twelve ids
    of MiSTer's machines ScreenScraper has (`mc10`, `cgenie`, `sordm5`...,
    from Zaparoo's map, see `platform_id.rs`) are in both maps.
* **The Windows platforms** (not ES's, the owner's decision of
  2026-12-15): `windows` (ScreenScraper's "PC Windows", 138, the id
  Batocera's `windows` reaches through Moonlight) and `windows3x` ("PC
  Win3.xx", 136) are in both ScreenScraper maps; IGDB and HFSDB map them
  as Batocera maps Moonlight ("13,6", "82805,84756"), TheGamesDB as ES's
  `pc` ("1"). The MiSTer `windows` system (the ao486 Windows collections)
  lists both: its games are looked for under Win3.xx, then PC Windows
  (one request per platform, as ES). See
  [MiSTer cores, MGL files and Main's favorites](mister-mgl.md).
* PADTOKEY SETTINGS (`ScrapePadToKey`, an added setting, true): on a
  Batocera installation ScreenScraper supports the pad-to-key profiles as
  Batocera 43.1; a game's `sp2kcfg` is the result's `p2k`, written as the
  game's `.p2k.cfg` (its `.keys` file removed) by the background scraper,
  the game options' SCRAPE and the metadata editor's save
  (`keyboard_mapping::game_import_p2k`, Batocera's `FileData::importP2k`).
  Off a Batocera installation the switch is not shown and nothing is
  written (the key mappings are Batocera's `batocera-evmapy`'s).
* INCLUDED SCRAPERS lists 4 engines on the cabinet where Batocera 43.1
  lists 5: Batocera's build has HfsDB's developer login, MiSTerStation
  uses the user's own HfsDB account (ACCOUNTS' HFSDB group) and lists the
  engine only once one is set (see the [engines' notes](batocera-scraper-engines.md)).
* SCRAPE NOW (`GuiScraperStart`[^bat-start]): GAMES TO SCRAPE FOR (all, missing any
  media, missing all media; `ScraperMediaFilter`), IGNORE RECENTLY SCRAPED
  GAMES (no, a day ... a year; `RecentlyScrappedFilter`), SYSTEMS INCLUDED
  (the systems the scraper knows; the one being browsed only, from a game
  list). The list of games is built behind the busy popup: the date
  filter in memory, the media filter on its worker after one `readdir`
  per media folder. "SCRAPING IS RUNNING. DO YOU WANT TO STOP IT?" while a
  run goes.
* Manual search (`ScraperSearchComponent`[^bat-search]): every included (listed) engine knowing
  the system searches at once; results listed as each answers, grouped
  under the engine's name when the menu theme shows groups, A refused
  until all answered; BACK while several search keeps what was found; a
  failing engine among several is left out. Batocera's media icons on the
  rows wait for the icon font (T4).

## Costs

| Feature | Unused | In use |
|---|---|---|
| Engine registry, media kinds | static tables | — |
| 429 handling | nothing | one `Instant` per waiting request |
| ROM hash | nothing | one short thread per search by file name; reads the ROM (up to 128 MiB, ~6 s from SD) unless its MD5 is cached |
| Media downloads | nothing | one request at a time; pictures in memory (decoded, resized and written once by the request's thread), videos and documents streamed |
| TheGamesDB images | nothing (only the box asked) | one extra request per search |
| Background scraper | nothing (no thread, no timer) | 1-8 workers blocked on I/O, a progress card |
| Multi-engine search | one engine | one search per included engine while the screen is open |
| SCRAPE NOW filters | nothing | one `readdir` per media folder of the chosen systems, off the UI thread |

## Deliberate differences

* **JSON**: ES links RapidJSON. `rapid_json.rs` is a small reader with
  RapidJSON 1.1.0's default-flag grammar[^rapidjson]: same error codes and
  `GetParseError_En` texts (shown to the user through the search error),
  `IsInt` only for integer literals in the `int` range, duplicate members
  kept with first-match lookup, strings as C strings (`\u0000` ends them),
  input ending at the first NUL, no encoding validation (strings are
  decoded lossily when stored). `HasMember` on a value that is not an
  object answers false where RapidJSON asserts (undefined behavior in
  release builds); a number is "too big" when it does not fit a finite
  `double` (RapidJSON's overflow test differs only at the `DBL_MAX` edge).
  ES bug fixed: RapidJSON's default reader recurses once per nesting
  level, so a few kilobytes of `[[[[...` (a scraper server, the web API's
  game import) overflowed the stack; arrays and objects nested deeper
  than 256 levels (`MAX_DEPTH`) fail with `kParseErrorTermination`
  ("Terminate parsing due to Handler error.").
* **XML**: pugixml's `load_string` is the pugixml port's
  (`core::utils::pugixml`: UTF-8, up to the first NUL, `parse_default`),
  read through an `xml_writer::Document`; the parse error is pugixml's own
  `description()`[^pugixml]. XPath queries
  are tree walks: `//name` (`find_node_by_name_re`, unused in ES) takes
  the document because `//` is absolute.
* **Images**: FreeImage is the `image` crate: detection by content then
  file name, same target size, bilinear (triangle) filter, JPEG quality 75
  (FreeImage's default), PNG / BMP / TGA / ICO / WebP (lossless) saved in
  their format. Pixel values differ slightly from FreeImage's resampler;
  formats outside the crate's enabled features (TIFF, ...) fail with
  "file format reading not supported" where FreeImage would read them.
* **`PROGRAM_VERSION_STRING`** (`EmulationStation.h`) comes from
  `src/app/emulation_station.rs`.
* `ScreenScraperRequest::configuration`, a static member ES declares but
  never defines nor uses, is not ported; `processList` (unused in ES) is
  ported as `process_list`.
* ES leaves ScraperCmdLine's `filter_choice` uninitialized (read when the
  terminal is closed before any number); it starts at 0 here.
* Tests: the API base URLs can be redirected to a local server in test
  builds only (`test_api_url::set`, copied to the background workers); no
  test reaches the internet. Fixtures are crafted from the APIs'
  documented response formats.

## Credentials

ES ships TheGamesDB's API key in clear and ScreenScraper's developer id
and password scrambled with a XOR key, identified as softname
`Emulationstation 2.12.0rp-dev`. They are ported unchanged (strict port);
whether MiSTerStation may use them, or needs its own keys and softname,
is a decision for the project owner.

Security fix (not in ES or Batocera): ScreenScraper's media URLs carry
the developer and user logins in their query (`devid`, `devpassword`,
`ssid`, `sspassword`), and ES logs the URL of each download
(`downloadImageAsync : <url> -> <path>`) and Batocera the URL of a
failed one. Every log line or error message printing a URL (the media
downloads, the MiSTer updater's and Sinden driver's transfers) passes it
through `core::utils::redact::url`: the user information of its
authority and the values of `ssid`, `sspassword`, `devid`,
`devpassword`, `apikey`, `api_key`, `token`, `client_secret` and
`password` are written `<redacted>`.

## Verification

`cargo test` runs the characterization tests of every module: JSON
grammar and error texts, request URLs (encoding, platform ids, API key,
credentials, accumulation quirk), response parsing for crafted fixtures
(multiple games, missing fields, region and language fallbacks, rating),
resource caching, media path naming, resize dimensions and formats, the
async state transitions, the registry and its setting, and the command
line flow with scripted input. Batocera's additions: rip lists and
regions, account parameters and thread count, ROM hash in the URL, 429
retries, first-platform stop, TheGamesDB images, media paths, folders,
Content-Type extensions, overwrite rules, in-memory and fitted resizes,
streamed videos, merge rules, the background scraper (results applied on
the UI thread, fatal and skipped errors, stop), the SCRAPE NOW filters and
the SCRAPER menu rows, and the multi-engine search.

# Credentials decision

ES's TheGamesDB API key and ScreenScraper developer credentials (identifying as `Emulationstation 2.12.0rp-dev`) are kept as in ES, by decision of the maintainer (2026-11-01).

[^es-scraper]: Scraper.cpp
[^es-scraper-h]: Scraper.h
[^es-gamesdb]: GamesDBJSONScraper.cpp
[^es-gamesdb-res]: GamesDBJSONScraperResources.cpp
[^batocera]: What MiSTerStation could take from Batocera's EmulationStation fork
[^es-screenscraper]: ScreenScraper.cpp
[^es-screenscraper-h]: ScreenScraper.h
[^es-cmdline]: ScraperCmdLine.cpp
[^es-search-component]: ScraperSearchComponent.cpp
[^rapidjson]: RapidJSON 1.1.0 reader.h
[^pugixml]: pugixml.cpp (v1.15, ES's submodule)
[^core-utils]: Core utilities porting notes
[^features]: Inventory of Batocera EmulationStation features
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^engines]: Batocera scraper engines
[^bat-scraper]: Batocera Scraper.cpp
[^bat-screenscraper]: Batocera ScreenScraper.cpp
[^bat43-screenscraper]: Batocera 43.1 ScreenScraper.cpp (screenscraper_platformid_map, getSupportedMedias, sp2kcfg)
[^bat-gamesdb]: Batocera GamesDBJSONScraper.cpp
[^bat-threaded]: Batocera ThreadedScraper.cpp
[^bat-start]: Batocera GuiScraperStart.cpp
[^bat-search]: Batocera ScraperSearchComponent.cpp
[^bat-metadata]: Batocera MetaData.cpp
