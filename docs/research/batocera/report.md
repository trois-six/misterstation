---
type: Research Report
title: "What MiSTerStation could take from Batocera's EmulationStation fork"
description: "Lineage of Batocera's ES fork and the ranked bug fixes, performance changes and optional features MiSTerStation could adopt from it, verified against RetroPie ES d9efd746."
tags: [research, batocera, fixes, performance]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-05T12:00:00Z }
sources:
  - id: batocera-es
    resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6a
    title: batocera-emulationstation at 703116c6a
  - id: es
    resource: https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d
    title: EmulationStation (RetroPie fork)
---

# What MiSTerStation could take from Batocera's EmulationStation fork

* Subject: [batocera-linux/batocera-emulationstation](https://github.com/batocera-linux/batocera-emulationstation), HEAD `703116c6a` (2026-10-28).
* Baseline: RetroPie ES [`d9efd746`](https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d) (2026-10-18). This is what MiSTerStation ports.
* Port: MiSTerStation working tree. Rust paths below are relative to the repository root.
* Commit links use `https://github.com/batocera-linux/batocera-emulationstation/commit/<hash>`.
* ES `file:line` references are at d9efd746.
* **Verified** means the d9efd746 code path was read and the defect confirmed. One item (A2) was also run. Nothing was tested on hardware or against live servers, and every DE10-Nano timing is an estimate.

Per-area working notes, with more quotes and the full "checked, not applicable" lists:

* [data and utilities](/research/batocera/data-utils.md)
* [resources and rendering](/research/batocera/resources-render.md)
* [input, themes and UI](/research/batocera/input-theme-ui.md)
* [scrapers and HTTP](/research/batocera/scrapers-http.md)

All four are in this folder.

---

## 1. Lineage

| Fact | Evidence |
|---|---|
| Batocera ES started as Recalbox's ES (Aloshi lineage) | `recalbox-buildroot` merges in 2015-2016 (`444d283da`, `0c427e75c`, `74c8e111c`) |
| It merged RetroPie master **once**, at [`9d793dbb`](https://github.com/RetroPie/EmulationStation/commit/9d793dbbc40f0aa700cc77eb58c0f3fc72a25415) (2019-04-16, "Merge pull request #559 from 5schatten/cross_compiling") | `git merge-base batocera/HEAD d9efd746` = `9d793dbb`; merged into Batocera's `newes2` branch by `f5405d00f` (2019-04-27) |
| It then cherry-picked about 18 RetroPie commits, all by Fabrice Caruso in Sept 2019 (PRs #134, #137 and #139, "retropie-changes"). Examples: the triangle-strip renderer rewrite, color gradients, the `visible` theme property, nanosvg update, rounding fixes | Subject match: 18 of the 479 RetroPie commits between `9d793dbb` and `d9efd746` |
| No RetroPie merge since. The 2026 "Merge upstream/master" commits merge Batocera into contributor forks | `6950c0173^2`, `655e3ed7d^2` are not RetroPie ancestors |
| Size of the divergence: about 6,090 Batocera commits against 479 RetroPie commits since the fork point (7,484 commits in all) | `git rev-list --count` |

**Consequence.** Batocera is a hard fork, now 7 years old.

* Almost all of its "fix crash" commits fix code RetroPie never had: subsets, storyboards, `DetailedContainer`, the carousel rewrite, long-press input, `ApiSystem`, the threaded scraper, the HTTP server.
* RetroPie fixed several of the shared bugs independently after 2019:
  * nanosvg leaks;
  * the failed-load retry loop;
  * on-screen texture eviction;
  * the stopped-video start delay;
  * screensaver sleep-timer reset;
  * text wrapping.

  Those are listed as not applicable.
* About 300 to 1,400 commits were scanned per area. Of those, **12 bug fixes (bucket a) and 14 performance changes (bucket b) apply to d9efd746 behavior that the port still has**, or will have once the remaining files are ported.

---

## 2. Ranked recommendations

The ranking is by value to MiSTerStation (DE10-Nano, SD card, ES-compatible files) against 1:1 risk.

* **1:1 risk** is whether valid inputs give a different observable result: *none*, *low*, or *setting* (strict ES is kept by default).
* **Port** says whether `src/` has the problem today.

### 2.1 Bucket a: bug fixes

| # | Bug (present at d9efd746) | Batocera | 1:1 risk | Port today | Status |
|---|---|---|---|---|---|
| A1 | A scraped image download truncates the existing image **before** validating the response. An HTML error page, `NOMEDIA` text or an empty body destroys a good image and leaves a corrupt or orphan file | [2e32e7f43](https://github.com/batocera-linux/batocera-emulationstation/commit/2e32e7f43), [63975c155](https://github.com/batocera-linux/batocera-emulationstation/commit/63975c155), [2659deafc](https://github.com/batocera-linux/batocera-emulationstation/commit/2659deafc) (0-byte part only) | none for successes; only failure paths change | **has the bug** (`src/app/scrapers/scraper.rs:471-515`) | verified |
| A2 | `getAbsolutePath` recurses forever when `getcwd` fails (cwd deleted, or 512 bytes or longer), giving SIGSEGV at startup through `setExePath` | [4f2b7f9f8](https://github.com/batocera-linux/batocera-emulationstation/commit/4f2b7f9f8) (buggy; later rewritten) | none (crash paths only) | **has the bug** (`src/core/utils/file_system_util.rs:137-150, 330-344`) | verified, reproduced with ES's file |
| A3 | `SliderComponent` returns `true` for hat/axis **releases**. A d-pad-as-hat release on a slider row never reaches `ComponentList`, so the menu keeps scrolling to the end, and the PowerSaver stays off | [1f764d893](https://github.com/batocera-linux/batocera-emulationstation/commit/1f764d8930eb2a30137a1640585ed46827284360) | low (only releases change hands) | **has the bug** (`src/core/components/slider_component.rs:146-172`) | verified (code path) |
| A4 | When a gamelist entry is rewritten (any launch: `playcount`/`lastplayed`), every unknown child element and attribute is dropped. This loses Skraper/Skyscraper `<md5>`, `<region>`, `<fanart>`, `<manual>`, `id=`... | [057bc34fe](https://github.com/batocera-linux/batocera-emulationstation/commit/057bc34fe) | low (ES-only gamelists give identical output) | **has the bug** (`src/app/gamelist.rs` `update_gamelist` / `add_file_data_node`) | verified |
| A5 | Batch scraping does `game->metadata = result.mdl`, which resets favorite, hidden, kidgame, playcount, lastplayed, sortname, video, marquee and thumbnail | [a1b4823c9](https://github.com/batocera-linux/batocera-emulationstation/commit/a1b4823c9) | setting (the persisted gamelist differs from ES) | GUI not ported (`gui_scraper_multi.rs` stub). A strict port reproduces it | verified (`GuiScraperMulti.cpp:116`) |
| A6 | A custom collection `.cfg` with CRLF line endings matches nothing (`getline` keeps `\r`). The next save rewrites the file from the empty collection, so **all entries are lost** | [7e04660e4](https://github.com/batocera-linux/batocera-emulationstation/commit/7e04660e4) | low | not ported (`collection_system_manager.rs` stub) | verified (`CollectionSystemManager.cpp:1028-1030`) |
| A7 | No read timeout on HTTP: a stalled transfer stays `IN_PROGRESS` forever. **Port-specific worse case**: a dropped `HttpReq` leaks its thread, socket and buffer for good | [6329a2ae8](https://github.com/batocera-linux/batocera-emulationstation/commit/6329a2ae8) (connect timeout only) | low | **leaks** (`src/core/http_req.rs:69-81, 145-171, 288-293`) | verified |
| A8 | SDL 2.26+ puts a CRC16 of the name in GUID bytes 2-3 and renames many pads. An `es_input.cfg` from an older RetroPie matches neither GUID nor name, so the pad shows as unconfigured. The `filterTrigger` hard-coded GUIDs are stale too | [608760a61](https://github.com/batocera-linux/batocera-emulationstation/commit/608760a61985580f5293fc8e307015931cbcc836), [c0acf4c0e](https://github.com/batocera-linux/batocera-emulationstation/commit/c0acf4c0e) | low (last-resort fallback only) | **not handled** (`src/core/input_manager.rs:424-455`, `src/core/guis/gui_input_config.rs:683-685`) | ES side verified; SDL format from SDL commit `c1e0873` via Batocera, not tested |
| A9 | Scraper error handling, two linked bugs. (1) The HTTP status is ignored, so a ScreenScraper 404 plain-text body becomes an XML parse error, and the first error **empties the request queue**: other platforms are never tried. (2) `ScraperSearchHandle::update` flips ERROR to DONE on the second `status()` call, so every network, quota or credential error shows as "NO GAMES FOUND" | [1aeacd94a](https://github.com/batocera-linux/batocera-emulationstation/commit/1aeacd94a), [3a997b651](https://github.com/batocera-linux/batocera-emulationstation/commit/3a997b651), [07a4362e7](https://github.com/batocera-linux/batocera-emulationstation/commit/07a4362e7) | low for "404 = no result"; setting for surfacing errors | quirks kept on purpose (`screen_scraper.rs:720-728`, `scraper.rs:245-279`, `http_req.rs:73-74`) | verified (`Scraper.cpp:58-97`, `ScraperSearchComponent.cpp:396-412`) |
| A10 | Pathological sizes crash. A huge SVG `width`/`height` makes an unbounded `w*h*4` allocation. A large PNG can OOM the DE10-Nano. A panic in the loader thread silently stops **all** async image loading | [9c48a461b](https://github.com/batocera-linux/batocera-emulationstation/commit/9c48a461b) (guard part), [e645b776e](https://github.com/batocera-linux/batocera-emulationstation/commit/e645b776e) | none for anything ES can display | same (`texture_data.rs:468`, `image_io.rs`, `texture_data_manager.rs:103-133`) | verified |
| A11 | A missing or corrupt texture is loaded **5 times** synchronously: the first `load()`, then each of the 4 size getters re-calls `load()` because the size is still 0. Missing theme images are common since RetroPie dropped the `fileExists` pre-checks | [52c9827b6](https://github.com/batocera-linux/batocera-emulationstation/commit/52c9827b6) | none (failure is permanent anyway) | same (`src/core/resources/texture_data.rs:192-221`) | verified (`TextureData.cpp:200-226`, `TextureResource.cpp:34-38`) |
| A12 | A list keeps scrolling after its view is hidden. Holding down then pressing A loses the release (`mLockInput` during the launch animation, InputManager deinit during the game), so the gamelist scrolls by itself after return | [cf47387bb](https://github.com/batocera-linux/batocera-emulationstation/commit/cf47387bb4791ec9951a8797b30ae70fc1f841a9) | low | views not ported (wave 4b); `i_list.rs` has no `on_hide` | verified (code reading) |

#### Adoption details, top a-items

**A1 + B12: atomic, validated media download.**

* What ES does (`Scraper.cpp:220-242`): `std::ofstream stream(mSavePath, ...)` truncates the target, writes the body, then calls `resizeImage`. On failure the handle errors, but the old image is already gone and `gamelist.xml` still points at the broken file.
* Changes in `ImageDownloadHandle::update` (`src/app/scrapers/scraper.rs:471`):
  * Write to `<dir>/<stem>.tmp<ext>`. Keep the real extension last, because `detect_file_type` falls back on it.
  * Better still (B12): resize straight from `self.req.get_content()` bytes. Split `resize_image` into `resize_image_bytes(data, name_hint, out)` and keep the ES signature as a wrapper. This saves one SD read and one write per image.
  * `rename` over `save_path` only on success. On error, delete the temp file and keep the ES error strings.
* Successful downloads give byte-identical files.
* Update the test at `scraper.rs:1067`, which asserts that a 404 page is written and then fails to resize.
* Document it in `docs/porting/app-scrapers.md` under "Deliberate differences": "failed media downloads leave existing files untouched".
* Do **not** copy Batocera's `removeFile(outputFilename)` at download start.

**A2: getcwd recursion.**

* What ES does: `FileSystemUtil.cpp:405-411` resolves `base` before checking whether `path` is absolute. `getAbsolutePath("")` defaults `_base` to `getCWDPath()`, which is `""` again: unbounded recursion.
* In `get_absolute_path`, when `base` is not absolute **and** `get_cwd_path()` returns `""`, use `"/"` instead of recursing.
* Optionally size the `getcwd` buffer to `PATH_MAX`.
* Record it next to the existing `remove_common_path(p, p)` safety deviation in `docs/porting/core-utils.md` and `follow-ups.md`.
* MiSTer relevance: the binary may be started from scripts whose cwd lives on removable media.

**A3: slider and hat release.**

* `InputConfig::isMappedTo` returns `input.value == 0 || input.value & comp.value` for hats (`InputConfig.cpp:91-94`), so a hat-down release also "is" left and right.
* `SliderComponent::input` (`SliderComponent.cpp:22-43`) returns `true` from both branches, and `ComponentList::input` (`ComponentList.cpp:61-73`) then never runs `listInput(0)`.
* Fix: in `slider_component.rs`, return `input.value != 0` from both branches, after the `move_rate`/`move_accumulator` updates.
* Test: hat-down onto a slider row, then a hat release, must leave the `ComponentList` scroll velocity at 0.
* Document it in `core-components-base.md` as "ES bug fixed".
* Every other ES component already returns `false` on `value == 0`.

**A4: non-destructive gamelist rewrite.**

* What ES does: `updateGamelist` removes the changed node (`Gamelist.cpp:318`) and rebuilds it from `MetaDataList`.
* The port already holds the re-read old node there, so this needs no per-game RAM (Batocera stores unknown elements per game; don't copy that).
* When replacing a changed node, copy over:
  * its attributes;
  * its child elements whose name is not a declared metadata key, appended after the metadata.
* Gamelists containing only ES tags give byte-identical output.
* Deviation note in `app-data.md`. Possibly behind a setting if strict file identity is wanted, but the data loss argues for default-on.

**A5: batch scrape keeps user state.**

* When `GuiScraperMulti::accept_result` is ported, keep ES's assignment, then restore from the previous metadata:
  * `favorite`, `hidden`, `kidgame`;
  * the `is_statistic` keys (`playcount`, `lastplayed`).
* Put it behind a setting such as `ScraperKeepUserMetadata`. Recommended default on; off gives strict ES.
* Decide this before the GUI wave, so the deviation is written once.

**A6: CRLF collections.** When porting `populate_custom_collection`, strip one trailing `\r` per line. Do not use a full `trim`: ES's trim and Batocera's both change keys that have real leading or trailing spaces.

**A7: HTTP read timeout.**

* Add `.timeout_per_read(Some(Duration::from_secs(60)))` to `AGENT` in `src/core/http_req.rs`. ureq 3.5 supports it; it is a per-read idle timeout, like curl's `LOW_SPEED_TIME`.
* Keep ES's 300 s connect timeout.
* A timeout yields the already-mapped `CURLE_OPERATION_TIMEDOUT` text.
* This is the only item that fixes a leak introduced by the port itself. It matters on ~500 MB, because `ScraperSearchComponent` recreates thumbnail requests on every cursor move.

**A8: GUID retro-compatibility.**

* In `load_input_config`, after ES's GUID and name lookups (`InputManager.cpp:313-317`), add a third lookup that compares `deviceGUID` with hex chars 4..7 zeroed on **both** sides.
* Batocera's version also requires a name match, so it does not cover the renamed-pad case (`Microsoft X-Box 360 pad` versus `Xbox 360 Controller`).
* Use the same comparison for the `filterTrigger` GUIDs.
* Test with an ES-written cfg holding an SDL 2.0.10 GUID.
* Document it in `core-input.md`.

**A9: scraper errors.**

* Two changes:
  * Add `HttpReq::get_response_code()` (additive).
  * In `ScreenScraperRequest::process`, treat 404 as "done, no result". The remaining platform requests then run. This is low risk on its own.
* Surfacing real errors means changing the guard to `queue.is_empty() && status != Error`. Ship that only together with the 404 change, otherwise every unknown game raises a popup. Use a setting, or a documented deviation.
* Never take Batocera's 15 s `sleep_for` retry on the UI thread.

**A10 and A11: texture robustness.**

* In `texture_data.rs`:
  * The size getters call `load()` only when `!load_failed`.
  * `rasterize_svg` rejects `checked_mul` overflow and sizes above a fixed cap (for example 4096², not Batocera's screen-size cap, which changes output).
* `image_io` decodes through `ImageReader` with `Limits` (max dimension and max allocation, sized for armv7).
* The loader thread wraps `data.load()` in `catch_unwind` and sets `load_failed` on panic.
* All of these are safety deviations in `core-resources.md`.

**A12: stop scrolling on hide.** Wave 4b, in `text_list_component.rs` and `image_grid_component.rs`:

* Override `on_hide` to call `stop_scrolling` when `scroll_velocity != 0`, **before** propagating to children.
* Batocera's `isScrolling()` also requires `tier > 0`, which misses holds shorter than 500 ms.
* Not for `SystemView`, which already stops on A.

### 2.2 Bucket b: performance and resource changes

| # | Change (no visible change unless noted) | Batocera | Where the cost is (d9efd746) | Port today | 1:1 risk | Status |
|---|---|---|---|---|---|---|
| B1 | Collect dirty files **before** reading and parsing `gamelist.xml`; return if none | [cdfaed6d1](https://github.com/batocera-linux/batocera-emulationstation/commit/cdfaed6d1) | `Gamelist.cpp:228-244` parses every system's gamelist at every exit (the "on exit" mode is the default), and only then checks `wasChanged` (`:259-278`) | same (`gamelist.rs:263-277` before `:287-307`) | none (only exit-time logs for broken files differ) | verified |
| B2 | Keep the loading-screen splash texture across calls | [ef6f7f53d](https://github.com/batocera-linux/batocera-emulationstation/commit/ef6f7f53d) | `Window.cpp:298-302` builds a new `ImageComponent` with `:/splash.svg` on every call, about 2N+3 times for N systems. Each call reads the file, parses it, rasterizes at 1280x720, then rasterizes again at 0.6×screen | same (`src/core/window_impl.rs:335-344`) | none | verified |
| B3 | Use `readdir`'s `d_type` instead of a `stat` per non-ROM entry while scanning | [69ad4218f](https://github.com/batocera-linux/batocera-emulationstation/commit/69ad4218f), [d1625289a](https://github.com/batocera-linux/batocera-emulationstation/commit/d1625289a) | `SystemData.cpp:97-137`: `isDirectory` (a stat) for every media file under `roms/<sys>/images/`... | same (`system_data.rs:305`, `get_dir_content` drops `file_type()`) | none, if `DT_LNK` and `DT_UNKNOWN` still fall back to a stat (Batocera gets both wrong) | verified, gain not measured |
| B4 | SVG: parse once to get the size, rasterize only at the target size. Optional exact-size raster cache for menu icons | [206e63867](https://github.com/batocera-linux/batocera-emulationstation/commit/206e63867), [52c9827b6](https://github.com/batocera-linux/batocera-emulationstation/commit/52c9827b6) | `TextureData.cpp:57-73` rasterizes at the intrinsic size, then `rasterizeAt` re-reads, re-parses and re-rasterizes. SVGs are never shared (`TextureResource.cpp:139-144`) | same (`texture_data.rs:72-104, 445-499`) | none if `TextureResource::mSize` keeps the intrinsic size (`NinePatchComponent` reads it) | verified |
| B5 | Cache theme file bytes and existence checks during theme load only | [6c6a6d660](https://github.com/batocera-linux/batocera-emulationstation/commit/6c6a6d660da8243e9986772ed6095a8541c36924), [69ad4218f](https://github.com/batocera-linux/batocera-emulationstation/commit/69ad4218f) | `ThemeData.cpp:292-317`: each system re-reads and re-parses shared includes (carbon-style themes: N reads of the same file) | same (`src/core/theme_data.rs:707-733, 934-978`) | none (scoped to the load) | verified |
| B6 | Downscale bitmaps at load to the largest drawn size (`OptimizeVRAM`); count mip levels in VRAM usage | [206e63867](https://github.com/batocera-linux/batocera-emulationstation/commit/206e63867), [0f9242aee](https://github.com/batocera-linux/batocera-emulationstation/commit/0f9242aee) | Full-resolution decode, always. Carousel logos are non-dynamic: never evicted, but counted, so they can exceed `MaxVRAM` alone | done (wave 6, software renderer, image sides multiples of 2^k: `texture_data::reduce`, see [core resources](/porting/core-resources.md)); mip levels now counted in `MaxVRAM` | software backend: **none** if done as power-of-two box steps aligned with the existing mip chain (`Texture::mip_for`, `renderer/mod.rs:277-316`); GL: low, so behind a setting | verified |
| B7 | Skip the `es_settings.cfg` write when the serialized bytes are unchanged, but still fire `config-changed` / `settings-changed` | [665f8288a](https://github.com/batocera-linux/batocera-emulationstation/commit/665f8288a) (not its "don't save defaults" part) | `GuiSettings::save` → `Settings::saveFile` (`Settings.cpp:210-247`) writes on **every** menu close | same (`settings.rs:474-481`) | none (mtime only) | verified |
| B8 | Share font file bytes per path; clear the face cache in `reload()`/`unload()` | [2812991f4](https://github.com/batocera-linux/batocera-emulationstation/commit/2812991f4), [14f07124a](https://github.com/batocera-linux/batocera-emulationstation/commit/14f07124a) | `Font.cpp:299-315` re-reads the whole TTF (and fallbacks, up to a 4 MB CJK font) whenever `buildTextCache` meets a new glyph. Faces stay resident during a game | same for the main font, kept as a quirk (`font.rs:382-415, 1069-1088`); fallback font files are mapped once per path and shared (`font.rs`) | none | partial (fallback fonts done) |
| B9 | `parseGamelist`: answer `exists()` from the just-scanned tree for regular files and directories; stat otherwise | [2c8f20594](https://github.com/batocera-linux/batocera-emulationstation/commit/2c8f20594) (Batocera drops the check entirely: don't) | `Gamelist.cpp:154`: one stat per entry with a cold cache | same (`gamelist.rs:161`) | none (same answers, same cache contents) | verified, not measured |
| B10 | Collection entries share metadata values (`Rc<str>`) instead of deep copies | [2e7fe3ef9](https://github.com/batocera-linux/batocera-emulationstation/commit/2e7fe3ef9) (Batocera shares the whole list: breaks ES's filter-index snapshot) | `FileData.cpp:330-362`: "All games" or custom collections double metadata RAM | same (`file_data.rs:184, 503-508`; `meta_data.rs:148`) | none | verified; savings estimated (tens of MB at 20k scraped games) |
| B11 | Eviction keeps a running total instead of recomputing the total after each eviction | [211530a33](https://github.com/batocera-linux/batocera-emulationstation/commit/211530a33) (not the once-per-frame part of [84f1e6cf6](https://github.com/batocera-linux/batocera-emulationstation/commit/84f1e6cf6)) | `TextureDataManager.cpp:135-167` is O(k·n) per `load()`, and runs every frame while over budget | same (`texture_data_manager.rs:371, 411`) | none | verified |
| B12 | Scraper media: resize from memory (with A1), and ask ScreenScraper for `&maxwidth=W` (or `maxheight`) | [717e7d8c3](https://github.com/batocera-linux/batocera-emulationstation/commit/717e7d8c3) (not the square variant [86840baa6](https://github.com/batocera-linux/batocera-emulationstation/commit/86840baa6)) | Full-size 1-2k px downloads decoded on the A9. ES already uses `&maxheight=250` for thumbnails (`ScreenScraper.cpp:316`) | not done (`scraper.rs:579-626`) | none (from memory); low (±1 px height, resampler) for `maxwidth` | ES side verified; server behavior unverified |
| B13 | Port-specific: do the RGBA→`0xAARRGGBB` swizzle and the flip in the loader thread, and hand the buffer over without copying | [9aaac46be](https://github.com/batocera-linux/batocera-emulationstation/commit/9aaac46be) (analogous) | n/a | `upload_and_bind` converts on the UI thread into a second full-size buffer (`texture_data.rs:316-349`, `renderer/mod.rs:161-176`) | none | verified |
| B14 | Font atlases: 2048x512 per `Font` (theme × size); glyphs beyond 10 atlases are dropped | [bc60c1ee9](https://github.com/batocera-linux/batocera-emulationstation/commit/bc60c1ee9) | `Font.cpp:145-151, 215-220` | same (`font.rs:76-80`) | none | **measure RSS first**: zeroed allocations may be lazily mapped already |

#### Adoption details, top b-items

* **B1**:
  * In `update_gamelist`, run the `get_files_recursive` / `was_changed` scan and the root-folder check first, and return early when both change lists are empty.
  * One deviation line in `app-data.md`.
  * Biggest win: exit and power-off on large scraped collections.
* **B2**:
  * Add a `loading_splash: Option<Rc<TextureResource>>` field in `window_impl.rs`, reused through `set_image_texture`. Because the size is unchanged, `rasterizeAt` is a no-op.
  * Drop it when the main loop starts.
  * Startup on the DE10-Nano currently pays about 2N+3 full resvg rasterizations: estimated at seconds for 30-40 systems.
* **B3 and B9**:
  * Add `get_dir_content_typed() -> Vec<(String, Option<bool>)>`, same byte-wise sort.
  * `Some` only for `DT_DIR` and `DT_REG`. `DT_LNK` and `DT_UNKNOWN` take ES's stat path.
  * `populate_folder` stats only the `None` entries. B9 reuses the same knowledge to seed the `exists` cache.
  * Measure on an exFAT SD and on a CIFS share.
* **B4**:
  * Split `rasterize_svg` into `parse` (to a `usvg::Tree` plus the intrinsic size) and `rasterize(tree, h)`.
  * `load()` for `.svg` parses only, and reports `Loaded` once the sizes are known.
  * Pixels are produced on first use, either in `upload_and_bind` (synchronous, same timing as ES's forced reload) or in the loader thread.
  * Keep the tree so a resize never re-reads the file.
  * It also removes the per-frame re-parse during the grid tile zoom on `:/cartridge.svg`.
* **B5**:
  * Add a thread-local `HashMap<String, Rc<str>>` of theme file bytes (roxmltree borrows its text, so cache bytes, not DOMs).
  * Enable it around `SystemData::load_config` / `ViewController::reload_all` and clear it right after.
* **B6**:
  * Add an optional `max_draw_size` hint to `TextureResource::get`, passed by:
    * carousel logos;
    * detailed and video view images;
    * grid tiles.
  * Never pass it for nine-patch or tiled textures.
  * Keep `source_width/height` and `mSize` at the original values, so layout is unchanged.
  * Reduce only by whole 2x box steps aligned with the mip chain. Software-renderer pixels are then bit-identical, for dimensions divisible by 2^k.
  * Gate it behind Batocera's setting name `OptimizeVRAM`: default on for the MiSTer build, off for GL builds.
  * Separately, counting mip levels in `mem_usage` corrects a `MaxVRAM` under-count that already exists in the port.
* **B7**: keep the last written bytes in `settings.rs`. If the new serialization is equal, skip `fs::write` but fire both events. This saves SD wear on every menu close.
* **B8**:
  * Call `clear_face_cache()` in `reload()` and `unload()`. This is trivial.
  * Add a `HashMap<String, Weak<[u8]>>` byte cache, and keep the main face's bytes for the `Font`'s lifetime.
  * Move the "face cache" entry in `core-resources.md` from "Preserved quirks" to "Deliberate differences".

### 2.3 Combined priority

| Order | Items | Why first |
|---|---|---|
| 1 | A1+B12, A2, A3, A7, A11, B1, B2, B7, B11 | Small, local changes in already-ported code; zero or low 1:1 risk; real data-loss, crash, leak or startup/exit costs |
| 2 | A4, A8, A10, B3, B4, B5, B9 | Moderate code (typed dir listing, SVG split, theme cache, GUID fallback, decode limits); still invisible for valid inputs |
| 3 | A5, A6, A9, A12, B10 | Belong to unported or GUI-wave code (CollectionSystemManager, GuiScraperMulti, ScraperSearchComponent, views). Write the deviation into the port when the file is ported |
| 4 | B6, B8, B13, B14 | Bigger or measurement-dependent; do them after profiling on the DE10-Nano |

### 2.4 Related findings not fixed by Batocera either

* **No atomic writes.** `gamelist.xml`, `es_settings.cfg` and collection `.cfg` files are truncated in place (pugixml `save_file`, `ofstream`, Rust `fs::write`).
  * A power cut during a save leaves a truncated file.
  * ES then refuses to update it forever (`Gamelist.cpp:233-237`).
  * Suggested deviation: write `path.tmp`, `fsync`, `rename`.
  * This is high value on MiSTer, where users switch power off.
* **Async gamelist writes can race.** `AsyncFileIO` with "always" saves can start two writers on the same path. The longer, older content landing last leaves trailing garbage. Fix: serialize writes per path, which comes for free with the atomic-rename change. Reasoned from the code, not reproduced.
* **Self-including theme overflows the stack.** Kept as a quirk in `core-theme.md`; Batocera has no cycle guard either.
* **`deleteCollectionFiles` sets `needsSave` on a copy** (`CollectionSystemManager.cpp:326-338`). Keep this ES quirk and document it when porting.

---

## 3. Bucket c: optional features worth offering (outside the 1:1 core)

Only the most valuable ones. Each would be behind a setting, with default = ES behavior unless noted.

| Feature | Batocera | Value for MiSTerStation | Cost |
|---|---|---|---|
| **Hide multi-disc members** (show the `.m3u`, hide the `.cue`/`.chd` it references) | `SystemData::removeMultiDiskContent` (fix history: [706d1c807](https://github.com/batocera-linux/batocera-emulationstation/commit/706d1c807), [39fde1086](https://github.com/batocera-linux/batocera-emulationstation/commit/39fde1086)) | High for PSX, Saturn and Mega CD on MiSTer | Reads every `.m3u` (and, in Batocera, `.cue`/`.gdi`) at scan time: extra I/O. Batocera needed several crash fixes |
| **Gamelist recovery journal** (one small XML per changed game, merged at load) | [db629c7a8](https://github.com/batocera-linux/batocera-emulationstation/commit/db629c7a8), [3d0d128bf](https://github.com/batocera-linux/batocera-emulationstation/commit/3d0d128bf) | Protects "on exit" mode against power cuts | One small write per change, plus a directory listing per system. Atomic writes plus "always" mode may be enough |
| **ScreenScraper ROM hash and size in queries** (`md5`, `crc`, `romtaille`) | [5bebc91d0](https://github.com/batocera-linux/batocera-emulationstation/commit/5bebc91d0), [e2cab5d6e](https://github.com/batocera-linux/batocera-emulationstation/commit/e2cab5d6e), [86840baa6](https://github.com/batocera-linux/batocera-emulationstation/commit/86840baa6) | Much better matches | Hashing ROMs on SD with an A9. Batocera caps hashing at 128 MB and caches the result in a new metadata key. Needs a pure-Rust hash crate |
| **ScreenScraper user login** (`ssid`/`sspassword`) | [940e574fa](https://github.com/batocera-linux/batocera-emulationstation/commit/940e574fa) era | Quota and threads | Two settings and a URL suffix |
| **More media types** (video, marquee, thumbnail/fanart) | [406890f94](https://github.com/batocera-linux/batocera-emulationstation/commit/406890f94), [717e7d8c3](https://github.com/batocera-linux/batocera-emulationstation/commit/717e7d8c3) | ES already has `video`/`marquee`/`thumbnail` keys that themes use | Videos must stream to disk, not RAM; more settings |
| **ArcadeDB scraper** | [0ca31334f](https://github.com/batocera-linux/batocera-emulationstation/commit/0ca31334f) | Good fit for MiSTer arcade (MRA names are MAME names) | New scraper module, single-threaded by API rules |
| **`OptimizeVRAM`** | see B6 | Default on for the MiSTer build | see B6 |
| **Hide or group systems from the UI** (`HiddenSystems`) | Batocera `Settings.cpp:66-70`, `CollectionSystemManager.cpp:983` | MiSTer users often have dozens of empty or unused cores | UI plus a settings key; touches system list building |
| **Theme reload progress bar** | [f675a2239](https://github.com/batocera-linux/batocera-emulationstation/commit/f675a2239c71facb86baba6736db8f21c793174a) (ViewController part) | `reloadAll` is slow on the DE10-Nano | Low |
| **Unicode-aware sort and search folding** | [bb38cbe46](https://github.com/batocera-linux/batocera-emulationstation/commit/bb38cbe46) | Japanese and accented libraries | Changes sort order, so setting only |
| **ALSA mixer fallback** (first element with playback volume) | [a05325132](https://github.com/batocera-linux/batocera-emulationstation/commit/a0532513237d05e37e4e8110acc23f0d7bddb3eb) | PCs with USB DACs; not MiSTer | One loop at init |

Considered and left out for the constrained target:

* the multi-threaded texture loader (no gain on 2 cores);
* all-async theme images (changes layout timing);
* threaded scraping (large flow change);
* GIF/m3u image playlists and video pause-on-menu (visible changes, CPU).

---

## 4. Bucket d: do not take

* **Batocera system integration**:
  * `ApiSystem` and the `batocera-*` scripts;
  * `batocera.conf` / SystemConf;
  * `es_features.cfg` per-game emulator and core options;
  * netplay, RetroAchievements login flows;
  * updates, Wi-Fi, Bluetooth, Kodi;
  * pad2key, gun and wheel `gamesdb.xml`, `es_savestates.cfg` repository;
  * the embedded HTTP server and web API (`httplib`, `/addgames`);
  * watchers and battery/network threads;
  * translations of Batocera-only menus.
* **Theme format extensions that diverge from RetroPie themes**:
  * subsets (`subset`, `ifSubset`, `appliesTo`);
  * storyboards;
  * `{game:*}` / `{binding:*}` bindings;
  * `<variable name= value=>` ([3541bc012](https://github.com/batocera-linux/batocera-emulationstation/commit/3541bc012));
  * `ifArch` / `tinyScreen` / `lang` filters, `<menu>` theming, `customView` inheritance, carousel and grid extensions.
* **Theme semantics changes**:
  * "last variable definition wins" ([50bce3c1c](https://github.com/batocera-linux/batocera-emulationstation/commit/50bce3c1c8ae6b2f5b592ca37da63d8c5f1b21c7)). RetroPie's first-wins rule is a kept quirk.
  * A missing include as a warning instead of a `ThemeException`.
* **Changes that alter persisted files or semantics**:
  * Saving a gamelist that failed to parse ([3278cefcd](https://github.com/batocera-linux/batocera-emulationstation/commit/3278cefcd)). It would wipe every entry after the parse error.
  * Not saving default-valued settings (part of 665f8288a).
  * Canonical-path matching in `updateGamelist` (part of cdfaed6d1).
  * Skipping `images/` and `videos/` and dot folders during the scan.
  * Dropping `exists()` for gamelist entries the scan missed.
* **Security and network**:
  * Disabling TLS peer verification ([2659deafc](https://github.com/batocera-linux/batocera-emulationstation/commit/2659deafc)). On MiSTer the real issue is the clock before NTP sync.
  * Batocera's credentials, softname, cookies and User-Agent.
  * The 15 s UI-thread retry sleep.
* **Rendering**:
  * Per-component off-screen culling ([5bc3f06e8](https://github.com/batocera-linux/batocera-emulationstation/commit/5bc3f06e8)). It ignores rotation and scale, and changes when images bind, load and fade. ES already culls views, and the software renderer drops off-screen draws.
  * Grow-only shared SVG rasters, which change pixels.
  * The screen-size cap on SVG rasters, which changes output for larger components.
  * Once-per-frame VRAM cleanup, which changes eviction timing.
  * Setter early-returns, which skip `onSizeChanged` side effects.
  * Batocera's GL and GLES fixes (our backends are new code).
  * [e9869af79](https://github.com/batocera-linux/batocera-emulationstation/commit/e9869af79), the shared-texture source-size fix. It is a visible change; the quirk is documented as kept.
* **Input and UI**:
  * The `isMappedLike` rewrite;
  * long-press buttons, A/B swap, the non-skippable hotkey row;
  * ComponentGrid navigation changes;
  * ScrollableContainer timing;
  * help prompt reordering;
  * the SDL_mixer and PulseAudio audio stack replacement.

---

## 5. Already avoided by the port (no action; don't re-import)

| Batocera fix | ES d9efd746 problem | Port |
|---|---|---|
| [9b496b3d1](https://github.com/batocera-linux/batocera-emulationstation/commit/9b496b3d16dea97f7598d4c5a7d469d9b446486f) hotplug crash / null config | unchecked `find()` derefs, leak on duplicate add (`InputManager.cpp:91-139`) | map `remove`/`insert`, unknown devices ignored (`input_manager.rs:153-212`) |
| [d262fe863](https://github.com/batocera-linux/batocera-emulationstation/commit/d262fe863a964f73b95b8bed1ad70f941b547c20) animation slot | `delete` before clearing the slot (`GuiComponent.cpp:320-321, 351-352`) | `take()` first (`gui_component.rs:209-233`) |
| [84f206fde](https://github.com/batocera-linux/batocera-emulationstation/commit/84f206fde9b8e32a4e142fbde64e7f16401df0ec) empty OptionList | `mEntries.at(0)` throws | input ignored (`option_list_component.rs:475-477`) |
| [f809c8e27](https://github.com/batocera-linux/batocera-emulationstation/commit/f809c8e27bfddbf4270f7887ecacaf1138710e34) CJK overlay | `substr(0,2)` splits UTF-8 (`IList.h:278`) | lossy decode (`i_list.rs:458-463`) |
| [9dbd4b9bf](https://github.com/batocera-linux/batocera-emulationstation/commit/9dbd4b9bfea5998d07b829ce40cd3895ee2cfc9e) help null grid | `HelpComponent.cpp:130` | guarded (`help_component.rs:206-207`) |
| [a05325132](https://github.com/batocera-linux/batocera-emulationstation/commit/a0532513237d05e37e4e8110acc23f0d7bddb3eb) mixer name pointer | `c_str()` of a settings temporary (`VolumeControl.cpp:90-91`) | owned `String` |
| [7085f54b7](https://github.com/batocera-linux/batocera-emulationstation/commit/7085f54b7) threaded logging crash | unsynchronized log stream | `Mutex<BufWriter>` |
| [d78945157](https://github.com/batocera-linux/batocera-emulationstation/commit/d78945157), [6e4c3f941](https://github.com/batocera-linux/batocera-emulationstation/commit/6e4c3f941) stale GL names after a game | `mBlank` / bound texture keep dead GL ids | handles tagged per backend and re-uploaded |
| [fd3395b27](https://github.com/batocera-linux/batocera-emulationstation/commit/fd3395b27) font atlas garbage | `glTexImage2D(..., NULL)` | zero-filled atlas, `UNPACK_ALIGNMENT 1` |
| [49efd9449](https://github.com/batocera-linux/batocera-emulationstation/commit/49efd9449) TextureData field race | fields written without the mutex | `TextureDataShared` under `Mutex` |
| [67c9e3dd8](https://github.com/batocera-linux/batocera-emulationstation/commit/67c9e3dd8) double write and resize of each image | `MDResolveHandle::update` polls `status()` twice (`Scraper.cpp:176-190`) | polls once (`scraper.rs:416`); add a note to `app-scrapers.md` |
| [2e7fe3ef9](https://github.com/batocera-linux/batocera-emulationstation/commit/2e7fe3ef9) `MameNames::find` by-value vector | copies about 4,000 strings per call (`MameNames.cpp:142`) | borrowed slice (`mame_names.rs:199`) |
