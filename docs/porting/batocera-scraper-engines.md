---
type: Porting Notes
title: "Batocera scraper engines: ArcadeDB, HfsDB, IGDB and the ScreenScraper additions"
description: "How MiSTerStation adds Batocera's ArcadeDB, HfsDB and IGDB scrapers and its ScreenScraper account, query, region, language and metadata additions, with the shared request layer, the user accounts, their costs, the hooks left to the scraper core and the differences from Batocera."
tags: [batocera, scrapers, arcadedb, hfsdb, igdb, screenscraper, http, json, xml, mister]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-21T08:30:06Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (S5-S9, S12-S14, S30)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: scrapers, resource: /porting/app-scrapers.md, title: "Scrapers porting notes" }
  - { id: data, resource: /porting/batocera-data.md, title: "Batocera reference data (genres, hasher)" }
  - { id: bato-scraper, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/Scraper.cpp, title: "Batocera Scraper.cpp" }
  - { id: bato-arcadedb, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/ArcadeDBJSONScraper.cpp, title: "Batocera ArcadeDBJSONScraper.cpp" }
  - { id: bato-hfsdb, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/HfsDBScraper.cpp, title: "Batocera HfsDBScraper.cpp" }
  - { id: bato-igdb, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/IGDBScraper.cpp, title: "Batocera IGDBScraper.cpp" }
  - { id: bato-ss, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/scrapers/ScreenScraper.cpp, title: "Batocera ScreenScraper.cpp" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Batocera scraper engines

Wave 3b of the Batocera integration[^features]: Batocera's extra scraper
back-ends and its ScreenScraper additions, re-implemented from their
behavior (Batocera's code is not copied; the platform id tables are data).
They plug into the request / search-handle layer of the
[scrapers](app-scrapers.md)[^scrapers]: every engine fills a
`ScraperRequestQueue` and the shared `ScraperResults`, polled through
`ScraperSearchHandle` like ES's own scrapers.

## Files

| Batocera | Rust | Items |
|---|---|---|
| `Scraper.{h,cpp}` (`ScraperHttpRequest`, `ScraperMediaSource`, `ensureToken`)[^bato-scraper] | `src/app/scrapers/scraper_engine.rs` (new) | shared |
| `ArcadeDBJSONScraper.{h,cpp}`[^bato-arcadedb] | `src/app/scrapers/arcade_db_json_scraper.rs` (new) | S12 |
| `HfsDBScraper.{h,cpp}`[^bato-hfsdb] | `src/app/scrapers/hfs_db_scraper.rs` (new) | S13 |
| `IGDBScraper.{h,cpp}`[^bato-igdb] | `src/app/scrapers/igdb_scraper.rs` (new) | S14 |
| `ScreenScraper.{h,cpp}` (account, queries, region, metadata)[^bato-ss] | `src/app/scrapers/screen_scraper_extensions.rs` (new) | S5-S9, S30 hook |
| test answers | `tests/fixtures/scrapers/*.json`, `*.xml` (new) | |

## Shared layer (`scraper_engine.rs`)

* `ScraperEngine`: name, `generate` (an ES `GenerateScraperRequestsFunc`),
  `is_available` (listed or not), `is_supported_platform`,
  `supported_medias` (`MediaSource`, Batocera's `ScraperMediaSource` with
  its values but `Magazine`, which no engine offers), `max_threads`.
  `engines()` returns HfsDB, IGDB, ArcadeDB in the order of Batocera's
  `Scraper::scrapers`.
* `EngineResult` (metadata, engine name, media URLs per metadata key) and
  `push_result`, the one place where an engine's result becomes a search
  result (see "Hooks").
* `EngineHttpRequest<P>`: Batocera's `ScraperHttpRequest` on
  `HttpReq::with_options` (POST bodies, headers): `429` retried after
  `Retry-After` (else 15 s), up to 4 times (upstream e0048caf[^upstream]:
  Batocera retried once after a `Retry-After`); a manual search
  (`ScraperSearchParams::is_manual_scrape`, set by the SCRAPE screen's
  `ScraperSearchComponent::search`, for every engine since upstream
  e0048caf; `EngineHttpRequest::manual`) fails with "Requests limit
  exceeded" (code 429) when the wait is over 2 s (upstream 8daf3899; it
  ended silently after 5 s for HfsDB and IGDB only). The 429 logic is
  `scraper::OverQuota`, shared with ES's `ScraperHttpRequest`. `404`
  (and what the processor's `is_not_found` names: ArcadeDB's `400` for a
  name it does not know, upstream 1917f6e6) and I/O errors end the
  request without result; other HTTP errors fail the search with the
  server's text, tags removed. The retry wait compares an `Instant` when
  polled: no sleep, no thread. Its processor gets the status, the search's results and the
  URL (`ProcessContext`); only the requests that queue others
  (`TokenRequest`, `DeferredRequest`) hold the search's queue.
* `TokenRequest` + `TokenCache`: an access token reused for 30 minutes
  after its last use (Batocera's sliding `mTokenDate`), keyed by the
  credentials (changing the account asks for a new token). Any failure is
  `INVALID CREDENTIALS`. `parse_json_token` reads the token member of a
  JSON answer (HfsDB's `token`, IGDB's `access_token`).
* JSON helpers shared with ES's TheGamesDB scraper: `Value::string_member`
  (`rapid_json.rs`, a member that is a string) and
  `games_db_json_scraper::get_string_or_throw` (ArcadeDB, as Batocera's
  copy of ES's helper).
* `DeferredRequest<T>`: work on a short-lived worker thread (MRA
  reading), whose result then makes the HTTP requests on the polling
  thread.
* `MediaOptions`: `ScrapperImageSrc`, `ScrapperThumbSrc`,
  `ScrapperLogoSrc`, `ScrapeTitleShot`, `ScrapeVideos`, `ScrapeManual`,
  `ScrapeFanart`, `ScrapeBoxBack`, read once per answer.

## Engines

| Engine | Account | Requests | Media | Threads |
|---|---|---|---|---|
| ArcadeDB (S12) | none | one GET over HTTPS, `service_scraper.php?ajax=query_mame&lang=en&use_parent=1&game_name=<name>` | image, thumbnail, marquee, title shot (`.png`), short video | 1 |
| HfsDB (S13) | `HfsDBUser` / `HfsDBPass` (hidden without) | token POST (Basic auth), then one GET per HfsDB platform id (`games?search=...&system=...&limit=25`); arcade: `games?medias__description=<rom>&system_id=29794`, first result | image, thumbnail, marquee, title shot, video, manual, fan art, box back | 1 |
| IGDB (S14) | `IGDBClientID` / `IGDBSecret` (Twitch application; listed without, the search then fails) | Twitch token POST, then one Apicalypse POST per IGDB platform id | screenshot (`image`), cover (`thumbnail`), artwork (`fanart`) | 1 |

Decision: users enter their own accounts[^decisions]. Batocera builds an
HfsDB developer login in; here the user's own HfsDB account is used the same
way (Basic authentication and the login posted to `auth/token`).

The accounts are rows of the SCRAPER menu, after ScreenScraper's: IGDB's
CLIENT ID and CLIENT SECRET (Batocera's ACCOUNTS page), then HFSDB
USERNAME and PASSWORD (MiSTerStation's). Passwords and the client secret
are masked in their rows and typed in password entries.

### MiSTer arcade games (ArcadeDB)

ArcadeDB looks games up by MAME short name. MiSTer's `.mra` files are
named after the long name; for them the MRA's `<setname>` is read (on a
worker thread, at most 1 MiB, usually a few kilobytes) and used as the
query, falling back on the file name. MAME zips keep Batocera's query
(file stem, parentheses, spaces and dots removed).

## ScreenScraper additions (`screen_scraper_extensions.rs`)

* S5: `user_credentials`, `dev_login_query`, `game_search_url`,
  `user_info_url` (account appended as `&ssid=&sspassword=`),
  `process_user_info`, and `ThreadCountRequest`, a non-blocking
  `getThreadCount` (`<maxthreads>`, 1 when absent, -1 and the server's
  message on error).
* S6 + S30: Batocera's `generateRequests` is
  `screen_scraper::screenscraper_generate_scraper_requests`, which works
  from a `ScraperQuery` so that the background scraper's workers can run
  it. A ROM search starts a `ScreenScraperRomRequest`: the folder check,
  `hasher::screen_scraper_rom_query` (size, MD5 up to 128 MiB, cached MD5
  over 1 MiB, first disc of an `.m3u`, see the
  [reference data notes](batocera-data.md)[^data]) on a thread of
  its own, then `romtype=rom`, `md5`, `crc`, `romtaille`; the new MD5 is
  handed back with the results (`ScraperSearchHandle::take_rom_md5`) and
  stored in the game's `md5` metadata on the UI thread. A typed name
  (`game_search_url`) uses `jeuRecherche.php` with `_` and `-` as spaces.
  Host `api.screenscraper.fr` (`API_URL_BASE`). `ensure_url` completes
  media URLs.
* S7: `RegionLanguage` (`region`, `language`, `romlang` from the ROM's
  tags through `LangInfo` and `system.language`, with Batocera's region
  fixes) and its fallback lists for names, synopses and dates.
* S8: `RegionLanguage::media_languages` applies PREFERRED REGION
  (`ScraperRegion`) to media only; `find_media` is Batocera's region
  fallback (language, region, wor, us, eu, jp, ss, cus, none).
* S9: `apply_game_metadata`: id, name, description (`decodeXmlString`),
  genre (principal / secondary in the UI language, else English), genre
  ids from the English names (a sub-genre replaces its parent), `kidgame`
  false for adult games, family, date, developer, publisher, players,
  arcade board (`platform_id::get_arcade_system`), rating (`-1` without
  `ScrapeRatings`).

## Hooks for the scraper core (wave 3a)

Wired by the scraper core (see [scrapers](app-scrapers.md)): the registry `scraper::scrapers()` lists the engines, `push_result` carries every media and the engine name, ScreenScraper uses these helpers, and batch runs use `ThreadCountRequest`.

## Cost

Free when unused: the engines are constant tables, the token caches empty
thread-locals; nothing is read, allocated or spawned until a search runs.
Per game: ArcadeDB one small HTTPS request, plus one MRA read on
MiSTer; HfsDB one HTTPS request per platform id (answers of 25 games, a
few hundred kilobytes parsed at most) and one token request per 30
minutes; IGDB one HTTPS POST per platform id (10 games, tens of
kilobytes) and one token request per 30 minutes; IGDB's images are
originals (larger downloads, resized as every scraped image).
ScreenScraper hashes a ROM once (up to 128 MiB, about 6 s per 128 MB from
an SD card on the DE10-Nano) on a worker thread, then reuses the cached
MD5. One game at a time for the three new engines (their services' rate
limits; `429` is retried without blocking).

## Differences from Batocera

| Batocera | Here |
|---|---|
| tokens fetched with a blocking `HttpReq::wait()` in `generateRequests` | first request of the search, non-blocking |
| ROM hashed and `<maxthreads>` fetched on the calling thread | worker thread / non-blocking request |
| missing or refused credentials: no result in a manual search | the search fails with `INVALID CREDENTIALS` |
| a manual search lists each engine in the busy text (`⚠ engine : error` for a failed one, upstream 8daf3899's format) | the busy text says WORKING...; an engine that fails among several is left out (logged), alone its error is shown in a message box (a gap: the per-engine busy list is not ported) |
| HfsDB: developer login built in | the user's own HfsDB account |
| HfsDB arcade filter (bug): TeknoParrot shares the arcade id, every arcade game was dropped | TeknoParrot treated as arcade |
| HfsDB arcade filter (bug): a platform with several ids (`"82805,84756"`) read as 0 by `toInteger` | each id of the list compared (Batocera's `toInteger` per id) |
| HfsDB media extension from the last `.` of the whole URL (bug) | the file name's extension, the query and fragment ignored (`scraper::url_extension`, shared with the other scrapers) |
| HfsDB login and IGDB secret posted without URL encoding (bug) | URL-encoded |
| IGDB query `fields ...; limit 10; search "x";fields ...; limit 10;` (operator bug) and unescaped `"` | `fields ...; search "x"; limit 10;`, quotes escaped |
| IGDB body sent as a form with a `ContentType` header (typo) | `Content-Type: text/plain` |
| ArcadeDB on `.mra` files: the long file name | the MRA's `<setname>` |
| ArcadeDB queried over plain HTTP (bug: anyone on the path rewrites the metadata and media URLs) | HTTPS (the service answers the same API there, with HTTPS media URLs; checked 2026-11-09; upstream 039a13ec moved to HTTPS too) |
| ArcadeDB's gzip answers (sent though no compression is asked) inflated in `HttpReq::getContent` (upstream 039a13ec) | inflated on the transfer's thread when `Content-Encoding` says gzip and the body starts with gzip's magic, bounded like any body (`http_req::gunzip_unasked`, the `flate2` crate already linked; not checked against the live service: unreachable from the development machine) |
| FastScrap (S33) | not taken |

Quirks kept: ScreenScraper URLs accumulate `&systemeid=` between platforms;
the region fix's `region == "US"` test never matches (lower case); genre
ids are sorted as text; `404` and I/O errors give "no result"; the HfsDB
arcade search stops after the first result even when it is filtered out.

## Verification

Unit tests in each module use recorded fixture answers
(`tests/fixtures/scrapers/`) served by a local HTTP server
(`scraper_engine::test_server`, which records methods, headers and
bodies); no test reaches the network. They cover the request URLs and
bodies, the authentication headers and token reuse, refused accounts,
`429` / `404` / error handling, the non-blocking retry wait, answer
parsing and media selection, MRA set names, the platform tables, the
ScreenScraper region and language rules, the preferred region, the
metadata of a `<jeu>`, the user info and thread count, and the ROM hash
query built off the polling thread.

[^features]: Inventory of Batocera EmulationStation features (S5-S9, S12-S14, S30)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^scrapers]: Scrapers porting notes
[^data]: Batocera reference data (genres, hasher)
[^bato-scraper]: Batocera Scraper.cpp
[^bato-arcadedb]: Batocera ArcadeDBJSONScraper.cpp
[^bato-hfsdb]: Batocera HfsDBScraper.cpp
[^bato-igdb]: Batocera IGDBScraper.cpp
[^bato-ss]: Batocera ScreenScraper.cpp
[^upstream]: Batocera upstream review, December 2026
