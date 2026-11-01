---
type: Research Report
title: "Batocera findings: scrapers and HTTP"
description: "Working notes behind the Batocera fork report for the scrapers and HTTP area, with quotes, commits and the checked-but-not-applicable lists."
tags: [research, batocera]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T09:00:00Z }
sources:
  - id: batocera-es
    resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6a
    title: batocera-emulationstation at 703116c6a
  - id: es
    resource: https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d
    title: EmulationStation (RetroPie fork)
---

# Batocera ES fixes for HTTP and scrapers, checked against RetroPie ES d9efd746

Scope: `es-core/src/HttpReq.cpp`, `es-app/src/scrapers/*`, `GuiScraperMulti`,
`GuiGameScraper`, `GuiScraperStart`, `ScraperSearchComponent`, `MameNames`,
`PlatformId`, `resizeImage`.

Method: `git log --no-merges 9d793dbbc..HEAD` on those files in batocera-es
(309 commits, about 110 matched the keyword filter), then diffs read and
compared with `git show d9efd746:<path>`. Between the 2019 merge base and
d9efd746, RetroPie only touched these files for platform tables, curl
redirect options, pugixml includes and `nameOverride` in ScreenScraper
(`d3917391a`). So every behavior bug below is still present at d9efd746.

State of the port: `src/core/http_req.rs` and `src/app/scrapers/*` are
ported. `src/app/guis/gui_scraper_multi.rs`, `gui_game_scraper.rs`,
`gui_meta_data_ed.rs` and `src/app/components/scraper_search_component.rs`
are still 1-line stubs, so the GUI-side proposals apply to the coming wave.

"verified" means I read the d9efd746 code path and confirmed the behavior
by reasoning over it. Nothing was run against live servers.

---

## Ranking (value / risk)

| # | Item | Bucket | Batocera | 1:1 risk | Port status | Status |
|---|---|---|---|---|---|---|
| 1 | Search errors are turned into "no games found" (ERROR flips to DONE on the second `status()`) | a | 07a4362e7 | high alone, low if paired with #2 | quirk kept (`scraper.rs:245-279`) | verified |
| 2 | HTTP status ignored: ScreenScraper 404/4xx go to the XML parser and kill the remaining platform requests | a | 1aeacd94a, 3a997b651, 0c68809f4, 940e574fa, 76019e741 | low (404 part), medium (error texts) | quirk kept (`screen_scraper.rs:720-728`, `http_req.rs:73-74`) | verified (SS status codes from the API docs, not tested live) |
| 3 | Media download overwrites the existing image before validating it (corrupt or destroyed images, orphan junk files) | a + b | 2e32e7f43, 63975c155, 67c9e3dd8, 2659deafc | low (failure paths only) | same as ES (`scraper.rs:471-515`, test at `:1067`) | verified |
| 4 | Batch scraping replaces the whole metadata: favorite, hidden, kidgame, playcount, lastplayed, sortname, video, marquee, thumbnail are reset | a | a1b4823c9 | high (persisted data differs) | GUI not ported yet | verified |
| 5 | Stalled transfers never time out. In Rust, a dropped `HttpReq` also leaks its thread and socket | a/b (Rust-specific leak) | 6329a2ae8 (connect timeout only) | low | not avoided (`http_req.rs:69-81`, `:145-171`, `:288-293`) | verified |
| 6 | ES writes and resizes each image twice (two `status()` calls in `MDResolveHandle::update`) | b | 67c9e3dd8 | none | already avoided (`scraper.rs:416`) | verified |
| 7 | Have ScreenScraper downscale media on the server (`&maxwidth=`) instead of downloading full size and resizing on the A9 | b | 717e7d8c3 (later 86840baa6) | low (±1 px height, resampler) | not done | ES side verified, server behavior unverified |
| 8 | Resize from the downloaded bytes instead of writing, re-reading and rewriting the file | b | (direction of 67c9e3dd8 / 2e32e7f43) | none | not done (`scraper.rs:585`) | verified |
| 9 | Media failure throws away the whole game's scraped text and blocks the batch with a popup | a (design) | 3a997b651, 63975c155 | medium-high | GUI not ported yet | verified |
| 10 | `MameNames::find` copies the bios/device vector by value on every call | b | 2e7fe3ef9 | none | already avoided (`mame_names.rs:199`) | verified |

---

## a / b items in detail

### 1. Search errors silently become "NO GAMES FOUND" (or a silent skip in batch mode)

* Batocera: [07a4362e7](https://github.com/batocera-linux/batocera-emulationstation/commit/07a4362e7)
  ("Show error message when request failed").
* Files: `es-app/src/scrapers/Scraper.cpp`, `es-app/src/components/ScraperSearchComponent.cpp`.
* d9efd746:
  * `Scraper.cpp:58-97`, `ScraperSearchHandle::update`:
    ```cpp
    if(mStatus == ASYNC_DONE)
        return;
    ...
    if(status == ASYNC_ERROR) { setError(req.getStatusString()); /* empty queue */ return; }
    ...
    // we finished without any errors!
    if(mRequestQueue.empty()) { setStatus(ASYNC_DONE); return; }
    ```
  * `AsyncHandle.h:24`: `status() { update(); return mStatus; }`.
  * `ScraperSearchComponent.cpp:396-412`:
    ```cpp
    if(mSearchHandle && mSearchHandle->status() != ASYNC_IN_PROGRESS)   // call 1 -> ASYNC_ERROR
    {
        auto status = mSearchHandle->status();                           // call 2 -> update() -> queue empty -> ASYNC_DONE
        auto results = mSearchHandle->getResults();
        ...
        if(status == ASYNC_DONE) onSearchDone(results);
        else if(status == ASYNC_ERROR) onSearchError(statusString);    // unreachable for search errors
    ```
  * What happens: every search error turns into `onSearchDone(empty)`. That
    includes DNS failures, connection refused, TLS errors, ScreenScraper
    quota, ban and bad credentials, and XML/JSON parse errors.
    * Interactive mode shows "NO GAMES FOUND - SKIP".
    * `ALWAYS_ACCEPT_FIRST_RESULT` (batch without approval) calls
      `mSkipCallback()`. With no network, a batch walks through every game
      and ends with "NO GAMES WERE SCRAPED." and no reason given.
    * `onSearchError` is only reachable from the `MDResolveHandle`
      (image download) path.
* Batocera change: `if(mRequestQueue.empty() && mStatus != ASYNC_ERROR) setStatus(ASYNC_DONE);`
  It also prefixes the popup with "AN ERROR HAS OCCURED".
* Rust: kept on purpose. `scraper.rs:245-279` documents "ES quirk: ... turns it
  into ASYNC_DONE", tested at `scraper.rs:892`, and listed in
  `docs/porting/app-scrapers.md` (quirk table, first row). The GUI is not
  ported yet. Once `scraper_search_component.rs` copies ES's double
  `status()` call, the quirk becomes visible.
* 1:1 risk: **high if adopted alone**. In ES, a ScreenScraper "game not
  found" is a parse error (see #2), and this quirk is what makes it look
  like "no result". Fixing #1 without #2 would raise an error popup for
  every unknown game in a batch.
* Proposal: adopt only together with #2, as one documented deviation
  ("scraper errors are reported").
  * Change the guard in `ScraperSearchHandle::update` to
    `if queue.is_empty() && status != Error`.
  * Update the quirk row in `app-scrapers.md` and the test at `scraper.rs:892`.
  * Alternative that stays 1:1 by default: a setting
    (`ScraperReportErrors`, default off) read in `ScraperSearchHandle::update`.
* Status: **verified**.

### 2. HTTP status codes ignored: ScreenScraper "not found" and API errors are XML parse errors

* Batocera:
  * [1aeacd94a](https://github.com/batocera-linux/batocera-emulationstation/commit/1aeacd94a):
    non-2xx becomes an error, "HTTP status N".
  * [3a997b651](https://github.com/batocera-linux/batocera-emulationstation/commit/3a997b651):
    404 counts as done (no result), 429 is retried.
  * [0c68809f4](https://github.com/batocera-linux/batocera-emulationstation/commit/0c68809f4):
    400 quota message.
  * [940e574fa](https://github.com/batocera-linux/batocera-emulationstation/commit/940e574fa):
    426 blacklisted.
  * [76019e741](https://github.com/batocera-linux/batocera-emulationstation/commit/76019e741):
    empty body.
  * Current `ScreenScraperRequest::process` (batocera `ScreenScraper.cpp:343-372`):
    a parse failure is logged as a warning and treated as "no result";
    `<html` bodies become the error text.
  * Current `HttpReq::status` (batocera `HttpReq.cpp:414-455`): the 4xx
    body (HTML tags stripped) becomes the error message.
* Files: `es-core/src/HttpReq.cpp`, `es-app/src/scrapers/Scraper.cpp`, `ScreenScraper.cpp`.
* d9efd746:
  * `HttpReq.cpp:166-172`: `if(msg->data.result == CURLE_OK) req->mStatus = REQ_SUCCESS;`.
    No `CURLOPT_FAILONERROR` and no `CURLINFO_RESPONSE_CODE` check, so a
    404 or 430 page counts as `REQ_SUCCESS`.
  * `ScreenScraper.cpp:183-200`: `doc.load_string(...)`, and on failure
    `setError("ScreenScraperRequest - Error parsing XML.\n" + description)`.
  * ScreenScraper (API docs) answers plain text with an HTTP code for every
    non-result:
    * 404: "Erreur : Rom/Iso/Dossier non trouvée !"
    * 401 / 403 / 423: API closed or login error.
    * 426: software blacklisted.
    * 429: thread limit.
    * 430 / 431: quota.
  * All of these become "No document element found".
  * `Scraper.cpp:70-79`: the first error **empties the request queue**.
    `screenscraper_generate_scraper_requests` (`ScreenScraper.cpp:155-179`)
    queues one request per unmapped platform, then one per mapped id. A 404
    on the first request drops the later ones, which could have matched on
    another platform.
* Batocera change: see the bullets above. Not found becomes no result; real
  errors carry the HTTP code and the server text.
* Rust:
  * Same as ES. `http_req.rs:73-74` sets `.http_status_as_error(false)`
    ("no CURLOPT_FAILONERROR"), tested at `http_req.rs:374-377`.
  * `screen_scraper.rs:720-728` reproduces the parse error, and the quirk
    is documented in `app-scrapers.md` ("ScreenScraper answers plain text
    for unknown games...").
* 1:1 risk:
  * **Low** for "404 means request done, no result". With quirk #1 in
    place, ES already shows "no result" for an unknown game. The only
    visible change is that the remaining platform requests now run and may
    find the game.
  * **Medium** for replacing the error text with the server's message;
    this only matters once #1 is fixed.
* Proposal:
  * Add an additive accessor to `HttpReq`: `get_response_code() -> u16`.
    `perform` already has the `ureq` response, so return `(code, body)`
    through the channel. `Status` and its semantics stay as in ES.
  * In `ScreenScraperRequest::process`: if the code is 404, return with no
    result and the status still Done.
  * If #1 is adopted: for other non-2xx codes, use as error text
    `"ScreenScraperRequest - HTTP <code>\n" + first line of body`.
  * Document it as a deviation in `app-scrapers.md`. Do not port
    Batocera's retry loop that sleeps 15 s on the UI thread (3a997b651).
* Status: **verified** for the ES code path. The ScreenScraper status codes
  come from its API documentation and were not tested live.

### 3. Image download overwrites the target before validating it

* Batocera:
  * [2e32e7f43](https://github.com/batocera-linux/batocera-emulationstation/commit/2e32e7f43):
    download into `<file>.tmp` in the destination folder, rename on success.
  * [63975c155](https://github.com/batocera-linux/batocera-emulationstation/commit/63975c155):
    reject small bodies containing `NOMEDIA` / `ERREUR` / `ERROR`, later
    also `<!DOCTYPE HTML` (e915ef84e).
  * [67c9e3dd8](https://github.com/batocera-linux/batocera-emulationstation/commit/67c9e3dd8):
    temp file plus `mStatus == ASYNC_IN_PROGRESS` guard.
  * [2659deafc](https://github.com/batocera-linux/batocera-emulationstation/commit/2659deafc):
    do not import 0-byte media.
* Files: `es-app/src/scrapers/Scraper.cpp`, `es-core/src/HttpReq.cpp`.
* d9efd746, `Scraper.cpp:220-242`:
  ```cpp
  std::ofstream stream(mSavePath, std::ios_base::out | std::ios_base::binary); // truncates the existing image
  ...
  stream.write(content.data(), content.length());   // HTML 404 page / "NOMEDIA" text / 0 bytes
  ...
  if(!resizeImage(mSavePath, mMaxWidth, mMaxHeight)) { setError("Error saving resized image. ..."); return; }
  ```
  * Re-scraping a game whose image already exists at
    `downloaded_images/<sys>/<rom>-image<ext>` truncates the good image as
    soon as the response arrives.
  * If the body is not an image (error page, `NOMEDIA`, empty), the resize
    fails. The handle errors, but the old image is already destroyed and
    `gamelist.xml` still points to the now-corrupt file.
  * On a first scrape, the garbage file is left on disk as an orphan.
  * A disk-full short write leaves a truncated image the same way.
  * With `ScraperResizeWidth = ScraperResizeHeight = 0`, the error page is
    accepted as a successful image.
* Batocera change: stream to `<path>.tmp` and rename only on 2xx and
  completion. Small bodies with error markers count as invalid, and
  0-byte files are not referenced. Batocera also deletes the old target
  when the download starts (`removeFile(outputFilename)`); do not copy
  that part.
* Rust: same as ES. `scraper.rs:471-515` writes the target, then resizes in
  place. The test at `scraper.rs:1067` asserts that a 404 page is
  downloaded and then fails to resize.
* 1:1 risk: **low**. For a valid image, the output file is byte-identical
  to today's. Only failure paths change: the old file is kept and no
  orphan is left. The error strings stay ES's.
* Proposal: in `ImageDownloadHandle::update` (`scraper.rs:471`):
  * Write the content to `<dir>/<stem>.tmp<ext>`. The extension must stay
    last, because `detect_file_type` falls back on it, as FreeImage does
    (needed for TGA).
  * Resize the temp file, or better, the bytes (#8), then `rename` it over
    `save_path` on success.
  * On any error, remove the temp file and keep the target unchanged.
  * Keep the ES messages and the "open failure is never reported" quirk
    (the temp-file open failure maps to the same path).
  * Document it as a deviation ("failed media downloads leave existing
    files untouched").
* Status: **verified**.

### 4. Batch scraping wipes user metadata

* Batocera: [a1b4823c9](https://github.com/batocera-linux/batocera-emulationstation/commit/a1b4823c9)
  ("Threaded Scraping"). `GuiScraperMulti::acceptResult` now calls
  `search.game->metadata.importScrappedMetadata(result.mdl)`, which skips
  `favorite`, `playcount` and `lastplayed`. Later versions skip every
  `isStatistic`, plus `kidgame` and `tags`, and media that were not scraped.
* Files: `es-app/src/guis/GuiScraperMulti.cpp`, `es-app/src/MetaData.cpp`.
* d9efd746:
  * `GuiScraperMulti.cpp:116`: `search.game->metadata = result.mdl;`
  * `Scraper.h:29`: `ScraperSearchResult() : mdl(GAME_METADATA) {};`.
    `mdl` is fresh and holds the defaults from `MetaData.cpp:10-27`.
  * The scrapers only `set` name, desc, genre, releasedate, developer,
    publisher, players, rating, and image (through `MDResolveHandle`).
  * Every batch-scraped game therefore loses:
    * `favorite`, `hidden`, `kidgame` (reset to "false");
    * `playcount` and `lastplayed` (statistics);
    * `sortname`;
    * user-set `video`, `marquee`, `thumbnail`;
    * `image` when the result has none.
  * The single-game path (`GuiMetaDataEd::fetchDone`, `GuiMetaDataEd.cpp:229-241`)
    skips statistics but resets the favorite/hidden/kidgame editors. The
    user still sees them before saving.
* Rust: the GUI is not ported (`gui_scraper_multi.rs` is a stub). A strict
  port would reproduce the data loss.
* 1:1 risk: **high** in strict terms, because the persisted `gamelist.xml`
  differs from ES. But it is data loss, not a presentation quirk.
* Proposal:
  * When porting `GuiScraperMulti::accept_result`, keep ES's assignment
    and then restore the user-state keys from the previous metadata:
    `favorite`, `hidden`, `kidgame`, and the `is_statistic` keys
    (`playcount`, `lastplayed`).
  * Leave the scraped fields' ES semantics (reset when not scraped)
    unchanged.
  * Ship it either as a documented deviation, or behind a setting
    (`ScraperKeepUserMetadata`, default on is my recommendation; off
    restores strict ES).
  * Mark it `// ES quirk` either way.
* Status: **verified**.

### 5. No transfer timeout; Rust leaks a thread per stalled transfer

* Batocera: [6329a2ae8](https://github.com/batocera-linux/batocera-emulationstation/commit/6329a2ae8)
  adds `CURLOPT_CONNECTTIMEOUT 10` (now `CONNECTTIMEOUT_MS`, default 10 000).
  Batocera has no low-speed or read timeout either.
* File: `es-core/src/HttpReq.cpp`.
* d9efd746, `HttpReq.cpp:40-122`: no `CURLOPT_TIMEOUT`, `CONNECTTIMEOUT` or
  `LOW_SPEED_*`. libcurl defaults apply: 300 s connect, no limit after.
  * A TCP connection that stalls mid-body (Wi-Fi drop, NAT timeout, server
    hang) keeps the request `REQ_IN_PROGRESS` forever. The busy spinner
    never stops, and only STOP/SKIP gets out.
  * ES then frees the handle: `~HttpReq` calls `curl_multi_remove_handle`
    and `curl_easy_cleanup`.
* Rust, not avoided and worse:
  * `http_req.rs:69-81` sets only `timeout_connect(300 s)`.
  * `perform` (`:145-171`) runs on a dedicated OS thread and checks
    `cancel` only between `read()` calls.
  * `Drop` (`:288-293`) only sets the flag.
  * A stalled read therefore keeps the thread, the socket, the TLS state
    and the partial buffer alive **forever** after the `HttpReq` is
    dropped. Thumbnail requests are recreated on every cursor move in
    `ScraperSearchComponent::updateInfoPane`, so leaks can pile up on a
    flaky link. This matters on a ~500 MB DE10-Nano.
* 1:1 risk: **low**. Only transfers that make no progress for N seconds
  change behavior. ES would wait forever; here they fail with
  "Timeout was reached", the `CURLE_OPERATION_TIMEDOUT` text already
  mapped in `curl_strerror`.
* Proposal:
  * Add `.timeout_per_read(Some(Duration::from_secs(60)))` to `AGENT`.
    `ureq` 3.5 supports it; it is a per-read idle timeout, close to curl's
    `CURLOPT_LOW_SPEED_TIME`.
  * Keep the 300 s connect timeout (ES default). Optionally add
    `timeout_resolve`.
  * Document it as a resource-safety deviation in `core-utils.md` /
    `app-scrapers.md`.
  * Do not take Batocera's 10 s connect timeout as-is: it is a behavior
    change with no resource benefit beyond what the read timeout gives.
* Status: **verified**: ES code read, Rust code read, `ureq` 3.5
  `ConfigBuilder::timeout_per_read` checked in the registry source.

### 6. ES writes and resizes every downloaded image twice

* Batocera: [67c9e3dd8](https://github.com/batocera-linux/batocera-emulationstation/commit/67c9e3dd8)
  guards the work with `if (mStatus == ASYNC_IN_PROGRESS)`.
* d9efd746, `Scraper.cpp:176-190`:
  ```cpp
  if(it->first->status() == ASYNC_ERROR) {...}          // update(): write + resize -> DONE
  else if(it->first->status() == ASYNC_DONE) {...}      // update() again: rewrite original bytes + resize again
  ```
  * `ImageDownloadHandle::update` (`:207-245`) has no "already done" guard.
    Each image is written twice and decoded, rescaled and encoded twice.
  * The final file is identical, because the second pass rewrites the
    original bytes first.
  * Cost: 2x SD writes and 2x CPU per image, which is significant on a
    Cortex-A9.
* Rust: **already avoided**. `MDResolveHandle::update` (`scraper.rs:416`)
  calls `status()` once per iteration, so the download is processed once.
  The output is identical to ES's.
* Proposal: none in code. Add a line under "Deliberate differences" in
  `app-scrapers.md`: "MDResolveHandle polls each download once per update;
  ES polls twice and processes a finished download twice (same file)".
  The quirk note at `scraper.rs:468` stays true for the handle in
  isolation.
* Status: **verified**.

### 7. Let ScreenScraper downscale media on the server

* Batocera: [717e7d8c3](https://github.com/batocera-linux/batocera-emulationstation/commit/717e7d8c3)
  appends `&maxwidth=<ScraperResizeWidth>`, or `&maxheight=<H>` when the
  width is 0, to ScreenScraper `.jpg` / `.png` media URLs in the
  `ImageDownloadHandle` constructor.
  [86840baa6](https://github.com/batocera-linux/batocera-emulationstation/commit/86840baa6)
  later sets **both** to the same value (a square box). Do not take that
  variant: it changes the final dimensions.
* d9efd746:
  * `Scraper.cpp:161-163, 202-205` download `result.imageUrl` at full size.
    A ScreenScraper `box-2D` is often 1000-2000 px.
  * `resizeImage` (`:248-303`) then decodes and rescales it to 400 px wide
    (`ScraperResizeWidth` default 400, height 0).
  * ES already relies on the server-side parameter for thumbnails:
    `ScreenScraper.cpp:316`, `thumbnailUrl = imageUrl + "&maxheight=250"`.
* Rust: not done. `scraper.rs:579-626` decodes the full image with the
  `image` crate. `resize_exact` with Triangle builds a float intermediate
  of `src_w x dst_h x 16 B` (about 11 MB for 1200x1700 to 400x566) on top
  of the RGBA source (8 MB) and the raw bytes.
* 1:1 risk: **low**.
  * When the source is wider than the target, ScreenScraper returns
    `W x round(h*W/w)`. ES's rescale then targets `W x (int)(W/W*h')`, so
    the final size is identical or off by 1 px of height (rounding vs
    truncation).
  * Pixels differ only by resampler, which is already a documented
    deviation (`image` crate vs FreeImage).
  * Smaller sources come back unchanged, so the result is identical.
  * When both settings are non-zero, ES stretches to `W x H` anyway.
* Proposal:
  * In `download_image_async` / `ImageDownloadHandle::new`: when the URL
    host contains `screenscraper` and the extension is `.jpg` / `.png`,
    append `&maxwidth=W` if `W > 0`, else `&maxheight=H` if `H > 0`.
  * Gate it behind a setting (`ScraperServerResize`, default on for
    MiSTer builds) or document it as a performance deviation.
* Status: ES side **verified**. That ScreenScraper honors `maxwidth` on
  `jeuInfos` media URLs is **unverified** live; ES's own
  `&maxheight=250` suggests it does.

### 8. Resize from memory instead of a write, read and rewrite round trip (Rust)

* Batocera: no direct equivalent. Batocera moved the other way, streaming
  to disk ([67c9e3dd8](https://github.com/batocera-linux/batocera-emulationstation/commit/67c9e3dd8),
  [2e32e7f43](https://github.com/batocera-linux/batocera-emulationstation/commit/2e32e7f43)),
  because it downloads videos and manuals. ES only downloads images of a
  few MB, so keeping them in memory is fine.
* d9efd746, `Scraper.cpp:221-238`: write the bytes to the SD card,
  `FreeImage_Load` reads them back, `FreeImage_Save` rewrites them.
* Rust:
  * `HttpReq` already holds the bytes (`get_content()`).
  * `ImageDownloadHandle::update` writes them (`scraper.rs:493-499`), then
    `resize_image` re-reads the file (`scraper.rs:585`,
    `std::fs::read(path)`) and writes again.
  * Extra cost: one full read plus one extra write on the SD card and a
    second copy in RAM.
  * Also, `perform` grows the `Vec` from 0 with a 16 KiB buffer
    (`http_req.rs:156-168`); it could reserve the `Content-Length`.
* 1:1 risk: **none**, provided the resized output is the same. When
  `max_width == max_height == 0`, write the raw bytes as ES does.
* Proposal:
  * Split `resize_image` into `resize_image_bytes(data, path_for_format, out_path)`,
    using the same detection order (content, then file name), and keep the
    ES signature as a wrapper.
  * Implement it together with #3: decode from memory, write once to the
    temp file, rename.
  * Optionally `Vec::with_capacity(content_length.min(cap))` in `perform`.
* Status: **verified**.

### 9. A failed media download discards the game's scraped metadata and blocks the batch

* Batocera:
  * [3a997b651](https://github.com/batocera-linux/batocera-emulationstation/commit/3a997b651):
    a 404 counts as done.
  * [63975c155](https://github.com/batocera-linux/batocera-emulationstation/commit/63975c155):
    resize failures are ignored.
  * Current `ImageDownloadHandle::update` (batocera `Scraper.cpp:583-689`):
    `if (status == REQ_404_NOTFOUND || status == REQ_IO_ERROR) { setStatus(ASYNC_DONE); return; }`.
  * [2659deafc](https://github.com/batocera-linux/batocera-emulationstation/commit/2659deafc):
    the metadata path is set only if the file size is above 0.
* d9efd746:
  * `Scraper.cpp:179-182`: any download error is an `MDResolveHandle` error.
  * `ScraperSearchComponent.cpp:424-428`: that error goes to `onSearchError`,
    a RETRY / SKIP / CANCEL popup. This is the only reachable error popup
    (see #1).
  * In a batch, one missing or unavailable image stops the batch until the
    user answers. SKIP throws away the game's already-scraped text metadata.
* Rust: the GUI is not ported. The `MDResolveHandle` logic in
  `scraper.rs:408-431` matches ES.
* 1:1 risk: **medium-high**. The game ends up saved without an image where
  ES saved nothing, and no popup appears.
* Proposal: optional only.
  * Add a setting (`ScraperIgnoreMediaErrors`, default off = ES).
  * When on, a download error in `MDResolveHandle::update` logs the error,
    drops the pair without setting `image`, and continues.
  * Lower priority than #1 to #4.
* Status: **verified**.

### 10. `MameNames::find` copies the whole vector on every call

* Batocera: [2e7fe3ef9](https://github.com/batocera-linux/batocera-emulationstation/commit/2e7fe3ef9)
  switches to `std::unordered_set`.
* d9efd746: `MameNames.cpp:142`
  `const bool MameNames::find(std::vector<std::string> devices, const std::string& name)`
  takes the vector **by value**. Every `isBios` / `isDevice` call
  (`FileData.cpp:208`) copies 92 bios strings or about 4 000 device strings.
* Rust: **already avoided**. `mame_names.rs:199` is
  `fn find(devices: &[String], name: &str)`, the same binary search over a
  borrowed slice. Results are identical, including ES's sortedness
  assumption.
* Proposal: none. Do not switch to a hash set: binary search over an
  unsorted file is an ES quirk the port keeps.
* Status: **verified**.

---

## c. Optional features (brief, with cost)

* **ROM hash in ScreenScraper queries** (`&md5=`, `&crc=`, `&romtaille=`, `&romtype=rom`):
  [5bebc91d0](https://github.com/batocera-linux/batocera-emulationstation/commit/5bebc91d0),
  [e2cab5d6e](https://github.com/batocera-linux/batocera-emulationstation/commit/e2cab5d6e)
  (streamed MD5),
  [86840baa6](https://github.com/batocera-linux/batocera-emulationstation/commit/86840baa6),
  [17d41546d](https://github.com/batocera-linux/batocera-emulationstation/commit/17d41546d).
  * Gain: much better matches.
  * Cost: hashing full ROMs on an SD card with a Cortex-A9. Batocera caps
    it at 128 MB and caches the result in metadata (`Md5` key, which ES
    doesn't have). It also needs a hash crate (pure Rust, fine for ARMv7).
  * 17d41546d (`getFileSize` truncated at 8 GB) only matters with this
    feature; Rust's `metadata().len()` is `u64`.
  * Put it behind a setting, off by default.
* **More media types** (video, marquee, thumbnail, fanart, box back,
  titleshot...): [406890f94](https://github.com/batocera-linux/batocera-emulationstation/commit/406890f94),
  [717e7d8c3](https://github.com/batocera-linux/batocera-emulationstation/commit/717e7d8c3),
  [6b3fe9263](https://github.com/batocera-linux/batocera-emulationstation/commit/6b3fe9263).
  * Cost: new settings, larger downloads, and videos would need streaming
    to disk (the 67c9e3dd8 design).
  * ES's metadata already has `video`, `marquee` and `thumbnail` keys,
    which helps.
* **429 / "maximum threads per minute" retry** with `Retry-After`: current
  batocera `ImageDownloadHandle::update` and `ScraperHttpRequest`.
  * Cost: small, once #2 exposes status codes.
  * Use a non-blocking timer, never the 15 s UI-thread sleep from 3a997b651.
* **Multi-threaded scraping** (`ThreadedScraper`, [a1b4823c9](https://github.com/batocera-linux/batocera-emulationstation/commit/a1b4823c9);
  thread count from ScreenScraper `maxthreads`).
  * Large UI and flow change (background scraping with notifications)
    that departs from ES's GuiScraperMulti.
  * Only worth it with user ScreenScraper accounts (1 thread for
    anonymous dev keys).
* **ScreenScraper user login** (`ssid` / `sspassword`): needed for quota
  and threads. Small: two settings and a URL suffix.
* **Other backends** (ArcadeDB, HFSDB, IGDB): ArcadeDB is cheap and useful
  for MiSTer arcade (MRA). The others need user keys.
* **Skip upscaling / skip resizing small images**
  ([dab576f59](https://github.com/batocera-linux/batocera-emulationstation/commit/dab576f59)):
  saves a decode and encode per small image, but changes the output
  dimensions. Setting only.
* **Extension from `Content-Type`**
  ([cb21570fc](https://github.com/batocera-linux/batocera-emulationstation/commit/cb21570fc),
  [9b26ceb9e](https://github.com/batocera-linux/batocera-emulationstation/commit/9b26ceb9e)):
  in ES this only matters when ScreenScraper omits `format`. That case is
  the ES quirk where the URL's last dot is used, query included. Low value.
* **`#screenscraperserveur#` placeholder in media URLs**
  ([e915ef84e](https://github.com/batocera-linux/batocera-emulationstation/commit/e915ef84e)):
  a 2019 server glitch; whether ScreenScraper still sends it is unverified.
  A one-line `replace` if it is ever seen.
* **Non-blocking TheGamesDB resource fetch**: ES's
  `TheGamesDBJSONRequestResources::ensureResources`
  (`GamesDBJSONScraperResources.cpp:82-119`) blocks the UI thread for up
  to 90 s on the first TheGamesDB search. Batocera did not fix this for
  that path (its 71ff744d8 only covers its own `Games/Images` calls). A
  port-side fix would turn it into a queued request. Medium cost.

## d. Do not take

* **Disabling TLS peer verification**
  ([2659deafc](https://github.com/batocera-linux/batocera-emulationstation/commit/2659deafc),
  `CURLOPT_SSL_VERIFYPEER 0`): a security regression. The real MiSTer
  concern is a wrong clock (no RTC before NTP sync), which makes rustls
  reject certificates as "not yet valid". Handle that by documenting NTP,
  or with a narrowly scoped opt-in setting, not by turning verification
  off globally. Also note that the bundled Mozilla roots need a rebuild if
  a ScreenScraper or TheGamesDB CA changes, whereas ES uses the system
  bundle.
* **Batocera credentials, softname, cookies, User-Agent**
  ([940e574fa](https://github.com/batocera-linux/batocera-emulationstation/commit/940e574fa),
  [1d922ccd8](https://github.com/batocera-linux/batocera-emulationstation/commit/1d922ccd8),
  [20368dec7](https://github.com/batocera-linux/batocera-emulationstation/commit/20368dec7)):
  Batocera's identity, and ES's credentials are kept by maintainer
  decision. Cookies only serve Batocera's session flows.
* [5733a3c03](https://github.com/batocera-linux/batocera-emulationstation/commit/5733a3c03)
  (httplib segfault at exit): Batocera's embedded HTTP server, absent in ES.
* [3f268837b](https://github.com/batocera-linux/batocera-emulationstation/commit/3f268837b)
  (path metadata duplication): Batocera's MetaData rework, not in ES.
* [4f41397b3](https://github.com/batocera-linux/batocera-emulationstation/commit/4f41397b3)
  (jp title language): depends on Batocera's ROM language and region
  detection. ES uses fixed `us` / `en`.
* [88eeb60ee](https://github.com/batocera-linux/batocera-emulationstation/commit/88eeb60ee),
  [76019e741](https://github.com/batocera-linux/batocera-emulationstation/commit/76019e741)
  (ThreadedScraper part), [32718e3da](https://github.com/batocera-linux/batocera-emulationstation/commit/32718e3da),
  [52710803c](https://github.com/batocera-linux/batocera-emulationstation/commit/52710803c),
  [95a647603](https://github.com/batocera-linux/batocera-emulationstation/commit/95a647603),
  [8cfb394fa](https://github.com/batocera-linux/batocera-emulationstation/commit/8cfb394fa)
  (curl buffer size): these fix Batocera-only code (early-exit logic,
  ArcadeDB, RTL layout, `ImageIO::loadImageSize`) or curl tuning with no
  Rust equivalent.
* Platform table edits
  ([1e12d31f0](https://github.com/batocera-linux/batocera-emulationstation/commit/1e12d31f0),
  [1943e86c4](https://github.com/batocera-linux/batocera-emulationstation/commit/1943e86c4),
  [4ec939f43](https://github.com/batocera-linux/batocera-emulationstation/commit/4ec939f43),
  [f39dcda77](https://github.com/batocera-linux/batocera-emulationstation/commit/f39dcda77),
  [9ae446dae](https://github.com/batocera-linux/batocera-emulationstation/commit/9ae446dae),
  [2b5a747d0](https://github.com/batocera-linux/batocera-emulationstation/commit/2b5a747d0)):
  * They target Batocera's own platform enum and names (`supergrafx`,
    `odyssey2`, `xegs`, a "Daphnee" cheevos typo).
  * ES d9efd746 has its own tables, which RetroPie maintained
    independently: `DAPHNE "23"`, `VIDEOPAC_ODYSSEY2`, Atari XE fixed in
    `b264b50b9`.
  * Copy them only for a specific missing platform, as data.
* The 15 s `sleep_for` retry on the UI thread
  ([3a997b651](https://github.com/batocera-linux/batocera-emulationstation/commit/3a997b651)):
  blocks rendering.
* Batocera's square `maxwidth = maxheight` variant
  ([86840baa6](https://github.com/batocera-linux/batocera-emulationstation/commit/86840baa6)):
  changes the final image size. Use the 717e7d8c3 form (#7).

## Notes for the integrator

* #1 and #2 must land together, or not at all. #3 and #8 are one change in
  `ImageDownloadHandle::update` / `resize_image`.
* #5 is the only item that fixes a resource leak introduced by the port
  itself. It is cheap: one `ureq` config line plus a test with a server
  that stalls mid-body.
* #4 and #9 belong to the GUI wave (GuiScraperMulti / ScraperSearchComponent).
  Decide them before porting so the deviation is written once.
