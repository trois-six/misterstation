---
type: Porting Notes
title: Scrapers (Scraper, TheGamesDB, ScreenScraper, ScraperCmdLine)
description: How ES's scraper layer (search handles, registry, media download and resize, the TheGamesDB JSON and ScreenScraper XML scrapers, the command line scraper) maps to MiSTerStation's Rust modules, with the ES bugs fixed, the preserved quirks and deliberate differences.
tags: [porting, es-app, scrapers, thegamesdb, screenscraper, http, json, xml]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T14:00:00Z }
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
  - { id: batocera, resource: /research/batocera/report.md, title: "What MiSTerStation could take from Batocera's EmulationStation fork" }
---

# Scrapers: porting notes

Part of the line-by-line port described in [the architecture](/ARCHITECTURE.md).
Every function is ported in ES's order with ES's comments and log
messages; quirks are kept and marked `// ES quirk:` in the code. HTTP goes
through `core::http_req::HttpReq` and the handles implement
`core::async_handle::AsyncHandle` (see the
[core utilities notes](/porting/core-utils.md)[^core-utils]).

## Files

| ES | Rust |
|---|---|
| `scrapers/Scraper.{h,cpp}`[^es-scraper][^es-scraper-h] | `src/app/scrapers/scraper.rs` |
| `scrapers/GamesDBJSONScraper.{h,cpp}`[^es-gamesdb] | `src/app/scrapers/games_db_json_scraper.rs` |
| `scrapers/GamesDBJSONScraperResources.{h,cpp}`[^es-gamesdb-res] | `src/app/scrapers/games_db_json_scraper_resources.rs` |
| `scrapers/ScreenScraper.{h,cpp}`[^es-screenscraper][^es-screenscraper-h] | `src/app/scrapers/screen_scraper.rs` |
| `ScraperCmdLine.{h,cpp}`[^es-cmdline] | `src/app/scraper_cmd_line.rs` |
| RapidJSON (library) | `src/app/scrapers/rapid_json.rs` (new) |

## API for the GUIs

What `ScraperSearchComponent`, `GuiGameScraper`, `GuiScraperMulti`,
`GuiScraperStart`, `GuiMetaDataEd` and `GuiMenu` call[^es-search-component]:

| ES | Rust |
|---|---|
| `ScraperSearchParams { system, game, nameOverride }` | `ScraperSearchParams { system: SystemDataRef, game: FileDataRef, name_override: String }` (`Clone`) |
| `ScraperSearchResult { mdl, imageUrl, thumbnailUrl, imageType }` | same fields in snake_case, `ScraperSearchResult::new()` (game metadata) |
| `MAX_SCRAPER_RESULTS` | `MAX_SCRAPER_RESULTS` |
| `startScraperSearch(params)` | `start_scraper_search(&params) -> Box<ScraperSearchHandle>` |
| `handle->status()`, `getStatusString()` | `AsyncHandle::status()` / `get_status_string()` |
| `handle->getResults()` | `get_results() -> Ref<Vec<ScraperSearchResult>>` (clone it before dropping the handle, like ES copies it) |
| `getScraperList()` | `get_scraper_list() -> Vec<String>` (`["ScreenScraper", "TheGamesDB"]`, `std::map` order) |
| `isValidConfiguredScraper()` | `is_valid_configured_scraper()` |
| `resolveMetaDataAssets(result, search)` | `resolve_meta_data_assets(&result, &search) -> Box<MDResolveHandle>`, then `status()` and `get_result()` |
| `downloadImageAsync(url, saveAs)` | `download_image_async(url, save_as) -> Box<ImageDownloadHandle>` |
| `getSaveAsPath(params, suffix, ext)` | `get_save_as_path(&params, suffix, ext)` |
| `resizeImage(path, w, h)` | `resize_image(path, w, h)`; the size computation alone is `resize_dimensions` |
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

* Requests start when they are created (`HttpReq` constructor); a search
  runs its requests one after the other through `update()`; the first
  error empties the queue and becomes the search's error (shown by
  `ScraperSearchComponent`, see "ES bugs fixed").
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
* Media: `~/.emulationstation/downloaded_images/<system>/<rom stem>-image<ext>`,
  the extension from `imageType`, else from the URL's last dot; resized to
  `ScraperResizeWidth` x `ScraperResizeHeight` with ES's `float`
  arithmetic and `(int)` truncation (0 keeps the aspect ratio, images are
  always rescaled, upscaling included), saved in the format it was read
  in. The download goes through `<stem>.tmp<ext>` next to the image (see
  "ES bugs fixed").
* ScraperCmdLine: the same prompts, answers and output, then
  `ACTUALLY THIS IS STILL TODO` (ES's scraping block is commented out; the
  comment is kept). `std::cin` rules are reproduced by `Cin`.

## ES bugs fixed

Marked `// ES bug fixed:` in the code; the reference tests treat them as
documented deviations. Items A1 and A9 of the Batocera study[^batocera].

| ES | Symptom in ES | Fix |
|---|---|---|
| `ImageDownloadHandle::update` (`Scraper.cpp:220-242`[^es-scraper]) | the image is truncated before the response is checked: an error page, a `NOMEDIA` text, an empty body or a short write destroys an image `gamelist.xml` still references, or leaves a corrupt orphan | written and resized in `<stem>.tmp<ext>` (extension last, the type detection falls back on it), synced, renamed over the image on success, removed on failure; a successful download gives ES's file |
| same, `stream.bad()` after opening | a failed open only sets failbit, so "Failed to open image path to write. Permission error? Disk full?" is never reported (the resize fails with another message, or a 0 x 0 target "succeeds" without a file) | the open failure is reported with that message |
| `ScraperSearchHandle::update` (`Scraper.cpp:60`[^es-scraper]) | only `ASYNC_DONE` returns early; `ScraperSearchComponent::update` calls `status()` twice, so a failed search turns done: network, quota and credential errors show as "NO GAMES FOUND" | `ASYNC_ERROR` returns early too: `onSearchError` shows the error (RETRY / SKIP / CANCEL) |
| `ScreenScraperRequest::process` (`ScreenScraper.cpp:183-200`[^es-screenscraper]) | ScreenScraper answers an unknown game with a 404 and plain text, parsed as XML: "Error parsing XML", and the error empties the queue, so the other platforms are never tried | a 404 (`HttpReq::get_response_code`) is a request done without result |
| `processGame` boxart (`GamesDBJSONScraper.cpp:341-347`[^es-gamesdb]) | an empty boxart list gives `base_url + "/"` image URLs, whose download fails and blocks accepting the result | no image URL |
| `writeResource` (`GamesDBJSONScraperResources.cpp:147`[^es-gamesdb-res]) | written in place: an interrupted write leaves a resource that fails to load | `write_file_atomic` |
| ScraperCmdLine filter and platform loops (`ScraperCmdLine.cpp:50-52, 94-113`[^es-cmdline]) | a closed terminal after an invalid filter number or a platform name loops forever (the failed stream keeps the old value) | a failed stream ends the question |

## ES quirks preserved

| Quirk | Where |
|---|---|
| ScreenScraper: `path` is not reset between platforms, the second request carries `&systemeid=A&systemeid=B` (the server takes the last one) | `screenscraper_generate_scraper_requests` |
| ScreenScraper: every platform without id adds one request without `systemeid`; no platform at all gives no request (search done, no result) | same |
| ScreenScraper answers other errors (quota, credentials, closed API) with plain text too: the search fails with `ScreenScraperRequest - Error parsing XML.\nNo document element found`, now shown to the user | `ScreenScraperRequest::process` |
| ScreenScraper: a missing `joueurs` sets players to `""` | `process_game` |
| TheGamesDB: `&filter%5Bplatform%5D=` is added even when no platform maps | `thegamesdb_generate_json_scraper_requests` |
| TheGamesDB: a non-int id in `developers` / `publishers` / `genres` (or a boxart entry without `side`) drops the whole game | `process_game` |
| TheGamesDB: the warnings / errors keep their trailing `"\n"` | `process`, `load_resource`, `ensure_resources` |
| The image extension falls back to the URL's last dot, query included (`.php?gameid=...`) | `MDResolveHandle::new` |
| A finished `ImageDownloadHandle` writes and resizes again on every further `status()` (unreachable: `MDResolveHandle` drops its handles once done) | `ImageDownloadHandle::update` |
| An HTTP error page is a successful download; with `ScraperResizeWidth` = `ScraperResizeHeight` = 0 nothing validates it | same |
| FreeImage cannot save a rescaled GIF (palettized images become 24/32 bits, the GIF plugin refuses them): GIF downloads fail | `save_image` |
| `handle_interrupt_signal` sleeps 50 **seconds** before saving and exiting | `scraper_cmd_line` |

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
* **`PROGRAM_VERSION_STRING`** (`EmulationStation.h`, not ported yet) is a
  constant of `screen_scraper.rs`.
* `ScreenScraperRequest::configuration`, a static member ES declares but
  never defines nor uses, is not ported; `processList` (unused in ES) is
  ported as `process_list`.
* ES leaves ScraperCmdLine's `filter_choice` uninitialized (read when the
  terminal is closed before any number); it starts at 0 here.
* Tests: the API base URLs can be redirected to a local server in test
  builds only (`test_api_url::set`); no test reaches the internet. Fixtures
  are crafted from the APIs' documented response formats.

## Credentials

ES ships TheGamesDB's API key in clear and ScreenScraper's developer id
and password scrambled with a XOR key, identified as softname
`Emulationstation 2.12.0rp-dev`. They are ported unchanged (strict port);
whether MiSTerStation may use them, or needs its own keys and softname,
is a decision for the project owner.

## Verification

`cargo test` runs the characterization tests of every module: JSON
grammar and error texts, request URLs (encoding, platform ids, API key,
credentials, accumulation quirk), response parsing for crafted fixtures
(multiple games, missing fields, region and language fallbacks, rating),
resource caching, media path naming, resize dimensions and formats, the
async state transitions, the registry and its setting, and the command
line flow with scripted input.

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
