---
type: Research Report
title: "Batocera findings: resources and rendering"
description: "Working notes behind the Batocera fork report for the resources and rendering area, with quotes, commits and the checked-but-not-applicable lists."
tags: [research, batocera]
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

# Batocera ES findings: resources, textures, fonts, SVG, rendering, video

Scope: `es-core/src/resources/*`, `ImageIO.cpp`, `renderers/*`, `Window.cpp`
(render/loading screen), `ImageComponent`, `NinePatchComponent`,
`AnimatedImageComponent`, `Video*Component`, `ImageGridComponent` /
`GridTileComponent`, SVG usage, image-loading views (`SystemView`,
`DetailedGameListView`, `VideoGameListView`).

Method: `git log --no-merges 9d793dbbc..HEAD` on these files in
batocera-emulationstation (about 300 commits), plus a subject grep for
perf/cache/vram/svg/texture/font/glyph. I read the diffs of the candidates
and compared each function with RetroPie `d9efd746` (`ES:` below) and with
the Rust port (`RS:`). RetroPie fixed several of Batocera's bugs after 2019
(nanosvg leaks, VLC stop races, async image loading, failed-load retry
loops, on-screen eviction protection), so those are listed as "already
fixed upstream", not as candidates.

Legend:

* **1:1 risk** is whether a valid input gives a different observable
  result: none, low or high.
* **Status** is *verified* when I read the d9efd746 code path and the Rust
  code path myself. Timing figures for the DE10-Nano are estimates; none of
  them were measured.

## Ranked summary

| # | Item | Bucket | Batocera | 1:1 risk | Port today | Status |
|---|---|---|---|---|---|---|
| 1 | Loading screen re-reads, re-parses and rasterizes `:/splash.svg` twice on every call | b | [ef6f7f53d](https://github.com/batocera-linux/batocera-emulationstation/commit/ef6f7f53d) | none | same as ES (`window_impl.rs:335-344`) | verified |
| 2 | Every SVG is rasterized first at its intrinsic size and thrown away; SVGs are never shared | b | [206e63867](https://github.com/batocera-linux/batocera-emulationstation/commit/206e63867), [52c9827b6](https://github.com/batocera-linux/batocera-emulationstation/commit/52c9827b6) | none to low | same as ES | verified |
| 3 | A failed texture is reloaded 4 more times, synchronously, by the size getters | a | [52c9827b6](https://github.com/batocera-linux/batocera-emulationstation/commit/52c9827b6) | none | same as ES (`texture_data.rs:192-221`) | verified |
| 4 | Pathological image or SVG sizes crash the app; a panic in the loader thread silently stops all async loading | a | [9c48a461b](https://github.com/batocera-linux/batocera-emulationstation/commit/9c48a461b), [e645b776e](https://github.com/batocera-linux/batocera-emulationstation/commit/e645b776e) | none for valid input | same as ES (abort or dead thread) | verified |
| 5 | Downscale bitmaps at load to the drawn size or the screen size (`OptimizeVRAM`) | b | [206e63867](https://github.com/batocera-linux/batocera-emulationstation/commit/206e63867), [0f9242aee](https://github.com/batocera-linux/batocera-emulationstation/commit/0f9242aee) | low (identical on the software backend if done as below) | done (wave 6, software renderer) | verified |
| 6 | Font file bytes are re-read from disk at every `buildTextCache` that meets a new glyph; faces stay resident after reload | b (+a) | [2812991f4](https://github.com/batocera-linux/batocera-emulationstation/commit/2812991f4), [14f07124a](https://github.com/batocera-linux/batocera-emulationstation/commit/14f07124a) | none | same as ES, kept as a quirk | verified |
| 7 | Eviction recomputes the total memory after every evicted texture (O(n²)) | b | [211530a33](https://github.com/batocera-linux/batocera-emulationstation/commit/211530a33), [84f1e6cf6](https://github.com/batocera-linux/batocera-emulationstation/commit/84f1e6cf6) | none | same as ES (`texture_data_manager.rs:371,411`) | verified |
| 8 | Pixel conversion and a second full-size buffer on the main thread at upload | b | [9aaac46be](https://github.com/batocera-linux/batocera-emulationstation/commit/9aaac46be) (analog) | none | port-specific cost | verified |
| 9 | Font atlases are 2048x512 per `Font`, with at most 10 per font (glyphs dropped past that) | b (+a) | [bc60c1ee9](https://github.com/batocera-linux/batocera-emulationstation/commit/bc60c1ee9) | none (atlas sampling is nearest) | same as ES (`font.rs:76-80`) | verified; measure RSS first |
| 10 | `rasterizeAt` overwrites the source size of a shared texture | a (visible quirk) | [e9869af79](https://github.com/batocera-linux/batocera-emulationstation/commit/e9869af79) | high | kept as a quirk (documented) | verified; **keep** |

The "already avoided" table and buckets c and d follow the detailed items.

---

## 1. Loading-screen splash rasterized twice per call (b)

* **Batocera**:
  [ef6f7f53d](https://github.com/batocera-linux/batocera-emulationstation/commit/ef6f7f53d)
  "Fix splash reloading svg constantly". Files: `Window.cpp/.h`,
  `TextureResource.cpp`, `main.cpp`.
* **ES** `es-core/src/Window.cpp:298-302`:
  ```cpp
  ImageComponent splash(this, true);
  splash.setResize(Renderer::getScreenWidth() * 0.6f, 0.0f);
  splash.setImage(":/splash.svg");
  ```
  SVGs are never put in `sTextureMap` (`TextureResource.cpp:139-144`), so
  each call creates a new `TextureResource`. Its constructor loads with
  `block=true` (`TextureResource.cpp:20-23`), which rasterizes at the
  intrinsic size. `splash.svg` is `width="1280px" height="720px"`, so that
  first raster is 1280x720 (3.6 MB). Then `resize()` → `rasterizeAt(0.6*W, h)`
  → `setSourceSize` releases it, and because of `forceLoad` it reads the
  file, parses it and rasterizes it again (`TextureResource.cpp:160-171`,
  `TextureData.cpp:228-240`). The component is destroyed at the end of the
  function.
* **Call sites**: once per system in `SystemData::loadConfig`
  (`SystemData.cpp:341`), once per system in `ViewController::preload`
  (`ViewController.cpp:509,516`), plus `main.cpp:372,409` and
  `ViewController.cpp:80`. With the thread pool (more than 2 cores), it is
  called every 10 ms while waiting (`SystemData.cpp:356-362`). On the
  DE10-Nano (2 cores, no pool) that is about 2N+3 calls for N systems.
  Each call reads two files, parses twice and does two full-size resvg
  rasterizations. Estimate: several seconds of startup with 30-40
  systems.
* **Batocera**: keeps `std::shared_ptr<TextureResource> mSplash` across
  calls, uses `splash.setImage(mSplash)` and frees it in
  `endRenderLoadingScreen()` when the main loop starts.
* **1:1 risk**: none. The raster size depends only on the screen size,
  which is constant during startup, so the pixels are identical.
* **Port**: does exactly what ES does. `src/core/window_impl.rs:335-344`
  calls `ImageComponent::new_ex(true, true)` and
  `set_image(":/splash.svg")` on every call.
* **Proposal**: in `window_impl.rs`, add a window field
  `loading_splash: Option<Rc<TextureResource>>`. The first
  `render_loading_screen` creates it as ES does (same `ImageComponent` +
  `set_resize` + `set_image`) and keeps the component's texture. Later
  calls reuse it via `set_image_texture` (ES's
  `setImage(shared_ptr<TextureResource>)`) after `set_resize`, so
  `resize()` → `rasterizeAt` sees an unchanged size and does nothing.
  Drop it at the first `Window::render`/`update` of the main loop, or from
  `es_main` after `ViewController::preload`. Document it in
  `docs/porting/core-components-base.md` under "Deliberate differences".
  Add a test: two calls produce one SVG load (count via a
  `ResourceManager` read hook or `TextureResource` stats).

## 2. SVGs rasterized twice (intrinsic, then target) and never shared (b)

* **Batocera**:
  [206e63867](https://github.com/batocera-linux/batocera-emulationstation/commit/206e63867)
  passes `MaxSizeInfo` into `TextureResource::get` → `TextureData::setMaxSize`
  *before* the first load, so the first raster is already at the display
  size.
  [52c9827b6](https://github.com/batocera-linux/batocera-emulationstation/commit/52c9827b6)
  (and later `mScalableMinimumSize`) shares SVGs and rasterizes them only
  at the requested size. HEAD `TextureData.cpp:121-215`.
* **ES**:
  * `TextureData.cpp:57-73`: when `mSourceHeight == 0`, the source size
    becomes `svgImage->height` and the SVG is rasterized at
    `round(svgW) x round(svgH)`.
  * `TextureResource.cpp:20-23,34-38`: dynamic `block=true` (the default
    for `setImage`) and non-dynamic (carousel logos,
    `SystemView.cpp:55`) both load synchronously, then read
    `width()/height()/sourceWidth()/sourceHeight()`.
  * `ImageComponent::resize()` (`ImageComponent.cpp:120`) →
    `rasterizeAt(mSize)` → `setSourceSize` releases RAM/VRAM when the size
    differs (`TextureData.cpp:228-240`). The texture is then reloaded:
    synchronously when `forceLoad` or non-dynamic, otherwise async on the
    next bind.

  The intrinsic-size raster is only used to learn `svgImage->width/height`
  and is discarded at once. Each reload also re-reads the file and
  re-parses it (`TextureData.cpp:129-135`). SVGs are excluded from
  `sTextureMap` (`TextureResource.cpp:139-144`), so every `ImageComponent`
  pays this cost separately: menu arrows, switches, checkboxes,
  `BusyComponent` frames, grid default `:/cartridge.svg` per tile, and
  system logos. Costs on the DE10-Nano:
  * system logos: one wasted, synchronous, intrinsic-size raster per
    system at startup (often 500-1000 px wide);
  * full-screen SVG theme backgrounds: a full-screen raster at
    `setImage` that is thrown away;
  * menus: 2 rasters per SVG row.
* **1:1 risk**: none if done as below.
  * The final raster is the same function of the same `source_height`.
  * `TextureResource::mSize` must keep the intrinsic
    `round(svgW) x round(svgH)`. ES never updates it after `rasterizeAt`,
    and `NinePatchComponent` reads it (`NinePatchComponent.cpp:42-51`).
  * The only side effect is the VRAM accounting between the parse and the
    raster: ES counts `w*h*4` while `mDataRGBA` is set. That can change
    eviction order in rare cases. Low.
* **Port**: same as ES. `texture_resource.rs:77,90` (sync load, then size
  getters); `texture_data.rs:72-104` (`init_svg_from_memory` always
  rasterizes); `texture_data.rs:445-499` (`rasterize_svg` parses and
  rasterizes in one step); `texture_data.rs:392-408` (`set_source_size`
  releases).
* **Proposal** (`src/core/resources/texture_data.rs`):
  1. Split `rasterize_svg` into `parse` (→ `usvg::Tree` + intrinsic size)
     and `rasterize(tree, source_height)`.
  2. In `TextureDataShared::load` for `.svg`, parse once, fill
     `source_width/height`, `width/height` exactly as now, and keep the
     `Arc<usvg::Tree>` (plus the parse generation) instead of pixels.
     Rasterize on the first consumer that needs pixels: `upload_and_bind`,
     or the loader thread when queued. Keep the tree after
     `set_source_size` so a resize only rasterizes and never re-reads or
     re-parses. Free the tree with `release_ram`, or keep a small
     per-path cache.
  3. `load_status` must still say `Loaded` once sizes are known, so that
     `TextureResource` and `ImageComponent` behave as in ES. Add an
     internal `pixels_pending` flag that `upload_and_bind` resolves
     synchronously. That is the same timing as ES's `forceLoad` reload:
     pixels exist before the first draw.
  4. Optional: a raster cache keyed by `(resolved path, raster w, h)` →
     `Rc<Texture>`. The pixels are identical by construction. It removes
     the N copies of `arrow.svg` / `option_arrow.svg` / `on.svg` /
     `off.svg` in menus. VRAM accounting stays per `TextureData`, as in ES
     (it over-counts like ES).

  Document it in `docs/porting/core-resources.md`, "Deliberate
  differences". Tests: one parse and one raster per `setImage` + `setResize`;
  identical pixels against the current two-pass path.

## 3. A failed texture is reloaded by the size getters (a)

* **Batocera**:
  [52c9827b6](https://github.com/batocera-linux/batocera-emulationstation/commit/52c9827b6)
  removed `TextureData::width()/height()/sourceWidth()/sourceHeight()`.
  The size is now a field (`mSize`) that never triggers `load()`.
* **ES** `TextureData.cpp:200-226`:
  ```cpp
  size_t TextureData::width()  { if (mWidth == 0) load(); return mWidth; }
  ... height(), sourceWidth(), sourceHeight() alike
  ```
  `TextureResource.cpp:34-38` calls all four right after the blocking load
  (`if (block || !dynamic)`). For a missing or corrupt file the first
  `load()` fails (`mLoadFailed = true`, `TextureData.cpp:140-144`) and each
  getter calls `load()` again: **5 synchronous loads in total**. Each one
  is a `getResourcePath` + `exists` + full read + full decode attempt. A
  truncated 1920x1080 PNG is decoded 5 times on the main thread.

  RetroPie removed the `fileExists` pre-checks for NAS
  (`ImageComponent.cpp:139-140`: "TextureData::load() handles missing
  files gracefully"). So missing theme images now always take this path,
  and themes that reference missing files are common.

  `TextureDataManager::get` already skips `FAILED` textures
  (`TextureDataManager.cpp:67-71`), but the getters don't.
* **1:1 risk**: none. Failure is permanent in ES too (`loadStatus()` stays
  `FAILED`). A retry could only succeed if the file appeared within
  microseconds.
* **Port**: same. `src/core/resources/texture_data.rs:192-221` (`width()`
  etc. call `self.load()` when the size is 0, without checking
  `load_failed`). Called from `texture_resource.rs:90`.
* **Proposal**: in `TextureDataShared::{width,height,source_width,source_height}`,
  call `load()` only when `!load_failed`. Mark it `// Deviation:` and list
  it in `core-resources.md`. Test: a missing path and a corrupt PNG are
  read exactly once by `TextureResource::get(..., block=true)`.

## 4. Pathological sizes and loader-thread robustness (a)

* **Batocera**:
  * [9c48a461b](https://github.com/batocera-linux/batocera-emulationstation/commit/9c48a461b)
    "never rasterize a svg larger than screen" (HEAD
    `TextureData.cpp:177-185`):
    ```cpp
    if (screenWidth > 0 && screenHeight > 0 && (width > screenWidth || height > screenHeight))
    { ratio = min(sw/width, sh/height); width = max(1, round(width*ratio)); ... }
    ```
  * [e645b776e](https://github.com/batocera-linux/batocera-emulationstation/commit/e645b776e)
    wraps the loader's `textureData->load()` in `try { } catch (...) { }`
    (HEAD `TextureDataManager.cpp:271-272`).
  * HEAD `initImageFromMemory` also caps decoded images at the screen size
    (`TextureData.cpp:226-229`); that part is item 5.
* **ES**:
  * `TextureData.cpp:62-67` takes the size from the file and allocates
    `new unsigned char[mWidth * mHeight * 4]` with no bound. An SVG with
    `width="20000mm"`, or an Inkscape export at high DPI, means `bad_alloc`
    or OOM.
  * `ImageIO.cpp:39,56` and `TextureData.cpp:115` make three or more
    full-size copies of a decoded bitmap.
  * On the loader thread (`TextureDataManager.cpp:216`) any exception
    terminates the process.
* **Port**:
  * `texture_data.rs:468` `vec![0u8; width * height * 4]` overflows,
    panics or aborts on huge SVG sizes.
  * `image_io.rs` uses `image::load_from_memory_with_format` with the
    crate's default limits. As far as I know there are no dimension
    limits and the allocation limit is about 512 MiB (unverified detail),
    which is above the DE10-Nano's free RAM. A large but valid PNG gets
    the process OOM-killed.
  * The loader thread (`texture_data_manager.rs:103-133`) has no
    `catch_unwind`. A panic in `data.load()` kills the thread silently.
    From then on every async texture stays `Loading` forever: blank images
    and endless `mAsyncPending`, but no crash. The mutexes recover from
    poisoning (`texture_data.rs:67-69`), so the main thread survives.
* **1:1 risk**: none for inputs ES can display. It only changes inputs
  that crash ES.
* **Proposal**:
  * In `rasterize_svg`, reject a raster with `checked_mul` overflow or a
    size above a hard cap. Use the screen size × 2 or a fixed 4096x4096
    rather than Batocera's screen cap, which changes output when a
    component is larger than the screen. Log ES's "Error parsing SVG image
    size." and fail.
  * In `image_io::load_from_memory_rgba32`, use `ImageReader` with
    `Limits { max_image_width/height: 16384, max_alloc: e.g. 128 MiB on
    armv7 }`.
  * Wrap `data.load()` in the loader with
    `std::panic::catch_unwind(AssertUnwindSafe(..))`. On a panic, set
    `load_failed` and log.

  Document it in `core-resources.md` "Deliberate differences" (safety,
  like the existing null-pointer deviations).

## 5. Downscale bitmaps at load (`OptimizeVRAM`) (b)

* **Batocera**:
  * [206e63867](https://github.com/batocera-linux/batocera-emulationstation/commit/206e63867)
    "OPTIMIZE IMAGES VRAM USE": `ImageIO::loadFromMemoryRGBA32(...,
    MaxSizeInfo*)` with `FreeImage_Rescale(..., FILTER_BOX)` when the image
    is larger than `maxSize`, plus `adjustPictureSize`, `setMaxSize` and
    `isMaxSizeValid`, which reloads at a larger size if a later requester
    needs it.
  * Follow-ups:
    [75a61ebf7](https://github.com/batocera-linux/batocera-emulationstation/commit/75a61ebf7),
    [609d2bce3](https://github.com/batocera-linux/batocera-emulationstation/commit/609d2bce3),
    [42d1186e3](https://github.com/batocera-linux/batocera-emulationstation/commit/42d1186e3),
    [34d783728](https://github.com/batocera-linux/batocera-emulationstation/commit/34d783728),
    [0f9242aee](https://github.com/batocera-linux/batocera-emulationstation/commit/0f9242aee).
  * HEAD behavior (`TextureData.cpp:226-236`): every bitmap is capped at
    the screen size, always. With `OptimizeVRAM` it is capped at the
    component's max size. `mPhysicalSize` keeps the original size for
    layout.
* **ES**: always decodes at full resolution (`ImageIO.cpp:19-56`) and
  keeps it until eviction. Notable cases:
  * Carousel logos are **non-dynamic** (`SystemView.cpp:55`
    `new ImageComponent(mWindow, false, false)`): loaded synchronously at
    startup, never evicted, and counted in `getTotalMemUsage`
    (`TextureResource.cpp:223-226`). Large PNG logos (themes ship
    800-1920 px wide logos) can by themselves exceed `MaxVRAM` (100 MB).
    Every later load then runs eviction pass 2 and evicts on-screen
    textures, which flicker.
  * Theme backgrounds (often 1920x1080 or 4K), loaded synchronously by
    `setImage` with `block=true`, for every system and every preloaded
    view.
  * Skyscraper "mix"/fanart media (ES's own scraper resizes to 400 px,
    `Settings.cpp:93`, but external scrapers don't).
* **Output pixels**: Batocera's arbitrary-factor box rescale changes
  pixels slightly, on GL (smoother than GL's unmipmapped `GL_LINEAR`) and
  on our software backend.

  However, **our software backend already never samples the base level
  when minifying ≥2x**. `Texture::mip_for` (`renderer/mod.rs:277-311`)
  picks level `floor(log2(texels_per_pixel))` built by iterated 2x2 box
  averages (`downsample`, `renderer/mod.rs:316`). If the load-time
  reduction is the same iterated 2x2 box, to level `k0 =
  floor(log2(min texels_per_pixel of any draw))`, every later mip is
  bit-identical to today's, and so is every drawn pixel. (Dimensions
  must be divisible by `2^k0`; otherwise the edge clamping in `downsample`
  differs on the last row/column. Restrict to that case or replicate the
  clamp.)
* **Side finding (accounting)**: mip levels are not counted. The memory
  counter `Texture::mem_usage` (`renderer/mod.rs:231-234`) and
  `TextureData::get_vram_usage` (`texture_data.rs:365-372`) count the base
  level only, so a minified image really uses up to 4/3 of the accounted
  memory and `MaxVRAM` under-counts by up to 33%. The load-time reduction
  removes most of that too.
* **1:1 risk**:
  * Software backend: none when (a) the reduction is power-of-two box,
    aligned with the mip chain, and (b) it is bounded by the maximum drawn
    footprint. Animations matter: carousel `logoScale`, grid tile zoom,
    storyboard-less ES has only these. When a requester needs more
    (`isMaxSizeValid`), reload at full size.
  * GL/GLES/Vulkan backends: low; output is slightly smoother than
    unmipmapped `GL_LINEAR`.
* **Port**: done in wave 6 for the software renderer, as proposed below
  with these choices: bitmaps whose sides are multiples of `2^k` only
  (the renderer computes the footprint of a reduced texture from its own
  size, which is the whole one's divided by `2^k` exactly only then), the
  mip level taken from the float's exponent, a reload before drawing
  larger, GL/GLES/Vulkan kept whole (no mipmaps there). See
  [core resources](../../porting/core-resources.md).
* **Proposal**:
  * Add an optional `max_draw_size: Option<Vec2>` hint to
    `TextureResource::get` (default `None`, as in ES).
    `ImageComponent::set_max_size` / `set_resize` pass it when the target
    is known before `set_image`: carousel logos (`setMaxSize` before
    `applyTheme`), detailed/video view images (theme size before
    `setImageAsync`), grid tiles. Never pass it for `NinePatchComponent`
    or tiled textures (their `getSize()` is used for geometry).
  * Keep `source_width/height` and `TextureResource::mSize` at the
    original dimensions (read from the header first), so `resize()` and
    the layout are unchanged. Only the stored texel buffer shrinks; vertex
    UVs stay 0..1.
  * Enable it in the software renderer only, as a documented deviation in
    `core-resources.md` + `backend-native.md`. Optionally put it behind
    Batocera's setting name `OptimizeVRAM` (default on for the MiSTer
    build) so the GL builds stay byte-identical to ES.
  * JPEG: `image` 0.25 decodes JPEG with zune-jpeg, which has no DCT
    scaling. The `jpeg-decoder` crate's `Decoder::scale()` decodes at
    1/2, 1/4 or 1/8 in the IDCT, which cuts decode time too. This is not
    bit-identical to a box filter, so only use it for the screen-size cap
    or behind the setting. API detail unverified.

## 6. Font file re-read at every new glyph; faces kept after reload (b, small a)

* **Batocera**:
  * [2812991f4](https://github.com/batocera-linux/batocera-emulationstation/commit/2812991f4)
    "Create TTF cache to avoid reloading ttfs files": a global
    `std::map<std::string, ResourceData>`, enabled on x86/Win32 only
    because of RAM.
  * [14f07124a](https://github.com/batocera-linux/batocera-emulationstation/commit/14f07124a)
    "Font fix": `clearFaceCache()` in `Font::reload()` (after
    `rebuildTextures`) and in `Font::unload()`.
* **ES** `Font.cpp:299-315`: `getFaceForChar` reads the whole file through
  `getFileData(path)` → `FT_New_Memory_Face`, for the font itself (i=0)
  and then for each fallback until one has the glyph. `clearFaceCache()`
  only runs at the end of the constructor (`Font.cpp:90`) and of
  `buildTextCache` (`Font.cpp:701`). So:
  * Every `buildTextCache` that meets a not-yet-cached glyph re-reads the
    main TTF. A character missing from the main font also re-reads every
    fallback before it, up to `DroidSansFallbackFull.ttf` (4 MB) on
    Debian. This is per `Font` object (per size). With a CJK-capable
    theme font (5-16 MB) and Japanese titles, scrolling a gamelist
    re-reads the whole file for many rows.
  * `rebuildTextures()` (`Font.cpp:380-406`, run by `reload()` after every
    game) loads the faces for all cached glyphs and leaves them resident
    until that font's next `buildTextCache`. `unload()`
    (`Font.cpp:110-120`) doesn't free faces loaded by `sizeText`/`wrapText`
    either. These are file-sized buffers per font size, held while a game
    runs.
* **1:1 risk**: none. FreeType output for a face built from the same
  bytes is the same; glyphs are cached in `mGlyphMap` either way. The only
  visible difference: `getMemUsage` counts face-cache bytes, so the
  `DrawFramerate` font-memory figure changes.
* **Port**: same. `font.rs:382-415` (`resource_manager::get_file_data` per
  face), `font.rs:745,897` (clears only in the constructor and
  `build_text_cache`), `font.rs:1069-1088` (unload/reload). The
  `core-resources.md` "Preserved quirks" section lists "the face cache is
  ... not [cleared] after `rebuildTextures`".
* **Proposal**:
  * (a) Call `clear_face_cache()` at the end of `reload()` and in
    `unload()`. This is trivial and only reduces memory.
  * (b) Share font file bytes by resolved path: a thread-local
    `HashMap<String, Weak<[u8]>>` with `Rc<[u8]>` held by each `FontFace`.
    Also keep the main face's bytes (i=0) alive for the `Font`'s
    lifetime, so a new glyph never re-reads the main TTF.
    * Memory: at most one copy per distinct font file, instead of
      transient copies per size.
    * For fallbacks, keep ES's transient behavior (cleared after
      `buildTextCache`) but read the bytes from the shared `Weak` cache
      when some other `Font` holds them.

  Document both in `core-resources.md` (move the quirk to "Deliberate
  differences"). Test: two sizes of the same font plus new glyphs mean one
  file read; the face cache is empty after `unload` and `reload`.

## 7. Eviction recomputes the total after each evicted texture (b)

* **Batocera**:
  [211530a33](https://github.com/batocera-linux/batocera-emulationstation/commit/211530a33)
  /
  [84f1e6cf6](https://github.com/batocera-linux/batocera-emulationstation/commit/84f1e6cf6)
  `cleanupVRAM` (HEAD `TextureDataManager.cpp:135-164`):
  ```cpp
  auto textureSize = tex->getMemoryUsage(MemoryUsageType::Allocated);
  tex->releaseVRAM(); tex->releaseRAM();
  size -= textureSize;
  ```
  The second commit also moved the cleanup to once per frame
  (`Window::update`).
* **ES** `TextureDataManager.cpp:135-167`: `size =
  TextureResource::getTotalMemUsage()` after every eviction, in both
  passes. `getTotalMemUsage` walks `sAllTextures`, every managed texture
  (mutex each) and the loader queue under its mutex
  (`TextureResource.cpp:219-233`). `load()` itself runs from
  `TextureDataManager::get` on **every bind of a still-loading texture,
  every frame** (`TextureDataManager.cpp:70-71`). With many textures (a
  grid with dozens of tiles loading, or a few thousand `TextureData`
  entries kept alive by preloaded views), each frame does k × O(n) walks
  while over budget.
* **1:1 risk**: none.
  * Subtracting the released texture's `getVRAMUsage()` gives the same
    number the recomputation gives, except when the loader thread changes
    the queue concurrently. In that case ES's own result is a race
    anyway.
  * The once-per-frame variant changes *when* eviction happens, so it can
    pick different victims. Don't take that part.
* **Port**: same. `texture_data_manager.rs:371` and `:411`
  (`size = texture_resource::get_total_mem_usage()` inside
  `evict_pass`).
* **Proposal**: in `evict_pass`, read `let freed = data.get_vram_usage()`
  before `release_vram`/`release_ram` and do `size -= freed`. Keep the
  initial `get_total_mem_usage()` call. Document it as a performance-only
  deviation. The existing two-pass eviction tests must still pass.

## 8. Upload conversion and duplicate buffer on the main thread (b, port-specific)

* **Batocera analog**:
  [9aaac46be](https://github.com/batocera-linux/batocera-emulationstation/commit/9aaac46be)
  "[ImageIO] Optimize conversions" (one pass from the decoder's format to
  the texture format, no intermediate 32-bit conversion).
* **ES**: `ImageIO.cpp:23-56` makes three full-size copies (convert, temp,
  vector), then `initFromRGBA` copies again (`TextureData.cpp:115-116`),
  and the RAM copy is kept after upload.
* **Port**: already leaner: one decode, an in-place flip, the `Vec` is
  moved, and RAM is freed after upload. But:
  * `upload_and_bind` (`texture_data.rs:316-349`, main thread, under the
    texture mutex) calls `Texture::new`, which allocates `vec![0u32; n]`
    and converts RGBA bytes to `0xAARRGGBB` (`renderer/mod.rs:161-176`).
  * That is a full-image pass plus a second full-size buffer on the UI
    thread at the moment the image appears: about 8 bytes/pixel of peak
    memory, and an estimated 10-20 ms for 1920x1080 on a Cortex-A9.
* **1:1 risk**: none (same texels).
* **Proposal**:
  * Store loaded pixels in the renderer's native layout in
    `TextureDataShared`.
  * Do the RGBA→`0xAARRGGBB` swizzle in the loader thread, fused with
    `flip_pixels_vert` (one pass).
  * Add `renderer::create_texture_from_native(Vec<u32>, ...)`, which takes
    ownership (zero copy). GL backends already convert or upload from
    `u32` words.

  Document it in `core-resources.md` "Deliberate differences" ("No
  duplicate pixels after upload" already covers the spirit).

## 9. Font atlas size and the 10-atlas limit (b; small a)

* **Batocera**:
  [bc60c1ee9](https://github.com/batocera-linux/batocera-emulationstation/commit/bc60c1ee9)
  (inside "Storyboards..."). HEAD `Font.cpp:239-273`: atlases are
  `min(2048, size*64) x (max(glyphH, size)+2)*1.2`, a single-row atlas
  sized to the font, held in a `std::vector<FontTexture*>` with no count
  limit.
* **ES** `Font.cpp:145-151`: `textureSize = Vector2i(2048, 512)` for every
  `Font` object, whatever its size. `Font.cpp:215-220`: `if(mTextures.size()
  >= mTextures.capacity())` "Glyph too many to create a new texture!" (the
  capacity is 10, a guard against reallocating a vector that `Glyph`
  points into). Past 10 atlases the glyph is dropped (`getGlyph` returns
  NULL → it is skipped). That happens with CJK-heavy lists at large sizes
  (about 2000 glyphs at 64 px). Each `Font` (path, size) has at least one
  atlas, and a theme easily has 15-25 `Font` objects.
* **1:1 risk**: none for the pixels. ES creates atlases with `linear =
  false` (`Font.cpp:191`), so glyph quads sample texels exactly, wherever
  the glyph sits in the atlas. Texture coordinates differ, which no test
  of output can observe.
* **Port**: `font.rs:76-80` (`TEXTURE_SIZE` 2048x512, `MAX_TEXTURES` 10),
  atlas texels are 1 byte (`Pixels::Alpha`). Note that `vec![0u8;
  2048*512]` is a zeroed allocation: with musl/glibc it is mmap-backed and
  untouched pages are not resident. So the real RSS per atlas is only the
  rows glyphs were written to; the GL backends upload the whole thing
  (GPU memory). **Measure RSS on the DE10-Nano before taking this.**
* **Proposal**:
  * If measurement shows a cost: keep ES's packing (positions computed
    against a logical 2048x512) and store only the rows up to the
    high-water mark in `Pixels::Alpha`, growing on demand. That gives
    identical texture coordinates and pixels with no layout change.
  * Separately, lifting `MAX_TEXTURES` is a pure fix (Rust holds glyph
    atlases by `Rc`, so the vector-reallocation hazard ES guards against
    doesn't exist). Document it as a deviation.

## 10. `rasterizeAt` overwrites a shared texture's source size (a, visible) — keep

* **Batocera**:
  [e9869af79](https://github.com/batocera-linux/batocera-emulationstation/commit/e9869af79)
  "fixed a Retropie bug, when a image is referenced multiple times with
  different scaling modes": comments out `mSourceSize = ...` in
  `rasterizeAt`.
* **ES** `TextureResource.cpp:167`: `mSourceSize = Vector2f((float)width,
  (float)height);` on the shared `TextureResource`, so a second
  `ImageComponent` using the same PNG with no target (`setResize(0,0)`)
  sizes itself from the first one's rendered size.
* **1:1 risk**: high. It changes layout in exactly the case where it
  triggers.
* **Port**: kept and documented (`core-components-base.md`, "ES quirks
  kept").
* **Proposal**: don't take it. Keep the quirk, maybe with a link to this
  commit in the porting notes.

## Observation (not a Batocera commit): grid default SVG re-rasterized during zoom

`GridTileComponent::update` calls `resize()` → `mImage->setMaxSize(...)`
every frame (`GridTileComponent.cpp:48-61,251-258`). During the 150 ms
selection zoom, an SVG tile image (the default `:/cartridge.svg` /
`:/folder.svg`, one `TextureResource` per tile because SVGs are not
shared) gets a new `rasterizeAt` size every frame. `setSourceSize`
releases it and the next bind queues an async re-rasterization, so the
tile is blank and then fades back in. That costs loader-thread CPU during
the animation. This is ES's visible behavior. Item 2's "parse once, keep
the tree" makes each re-raster cheaper without changing what is shown.
Don't change the release/fade semantics. Verified on the ES side; the Rust
port caches unchanged tile properties (`grid_tile_component.rs:572-590`)
but still calls `resize()` per frame like ES.

---

## Already fixed upstream or already avoided by the port

| Batocera | Issue | d9efd746 | Rust port |
|---|---|---|---|
| [228ac0e98](https://github.com/batocera-linux/batocera-emulationstation/commit/228ac0e98), [2db06e6a0](https://github.com/batocera-linux/batocera-emulationstation/commit/2db06e6a0) | `nsvgDelete` missing, `delete`/`delete[]` in `setIcon` | fixed (`TextureData.cpp:53,73`; `Renderer.cpp` uses `std::vector rawData`) | resvg, RAII |
| [d78945157](https://github.com/batocera-linux/batocera-emulationstation/commit/d78945157), [6e4c3f941](https://github.com/batocera-linux/batocera-emulationstation/commit/6e4c3f941) | blank texture / bound texture keeps a stale GL name after the context is recreated around a game | present in ES GL builds (`TextureDataManager.cpp:9-18`, `mBlank` never released) | avoided: GL handles are tagged with the backend id and re-uploaded (`backend-sdl-gl.md`, "a handle created by another backend ... is uploaded again"); software textures live in RAM |
| [fd3395b27](https://github.com/batocera-linux/batocera-emulationstation/commit/fd3395b27), [feedf8d2d](https://github.com/batocera-linux/batocera-emulationstation/commit/feedf8d2d) | font atlas created with `glTexImage2D(..., NULL)` (undefined contents → artefacts) | present in ES (`Font.cpp:191`, `data = nullptr`) | avoided: `Texture::new` zero-fills, GL uploads from it (`renderer/mod.rs:161-183`); `UNPACK_ALIGNMENT 1` set (`gl.rs:562`) |
| [1f0538f0a](https://github.com/batocera-linux/batocera-emulationstation/commit/1f0538f0a) | free RAM after upload only if `createTexture` succeeded | ES never frees RAM after upload (2x memory) | avoided: RAM freed after upload (documented) |
| [29d92f994](https://github.com/batocera-linux/batocera-emulationstation/commit/29d92f994) | video starts after the view is hidden | fixed (`VideoVlcComponent::stopVideo` resets `mStartDelayed`, `VideoComponent.cpp:314-347`) | ported |
| [95e2033b5](https://github.com/batocera-linux/batocera-emulationstation/commit/95e2033b5), [f809c8e27](https://github.com/batocera-linux/batocera-emulationstation/commit/f809c8e27) | render a TextCache whose atlas id is 0 | ES `assert` (no-op in release) → untextured quads | same as ES (`font.rs:912-918`, `debug_assert`); only reachable if an atlas is unloaded while caches render, which ES's deinit order prevents; leave |
| [e82fadd06](https://github.com/batocera-linux/batocera-emulationstation/commit/e82fadd06), [d95844ce5](https://github.com/batocera-linux/batocera-emulationstation/commit/d95844ce5) | VLC texture recreated per frame / torn frames | ES: `initFromPixels` per render | avoided (one texture updated in place, read under mutex; `core-video.md`) |
| RetroPie a74c71e57, d609100af, 95f402b08 | failed-load retry loop, eviction cascade, on-screen eviction | fixed upstream | ported |
| [49efd9449](https://github.com/batocera-linux/batocera-emulationstation/commit/49efd9449) | `TextureData` fields (`mSourceWidth`, `mScalable`) written without the mutex | data race in ES | avoided (`TextureDataShared` under `Mutex`) |

## c. Optional features (brief)

* **`OptimizeVRAM`** (item 5): Batocera's setting name; worth adopting as
  the switch.
* **All images async** (`AsyncImages`,
  [10d8b2555](https://github.com/batocera-linux/batocera-emulationstation/commit/10d8b2555),
  [53ab6019d](https://github.com/batocera-linux/batocera-emulationstation/commit/53ab6019d)):
  theme images too, with sizes known later. Visible changes: layout and
  fade-in on first display. It would remove ES's synchronous startup
  decode of every system's background extras. Note that with `MaxVRAM`,
  most of those decodes are evicted again before being shown. Cost:
  medium; behind a setting only.
* **Multi-threaded loader**
  ([231cf5b22](https://github.com/batocera-linux/batocera-emulationstation/commit/231cf5b22),
  `hardware_concurrency()/2`, minimum 2): no gain on 2 cores where the UI
  needs one; PC only.
* **Animated GIF / m3u image playlists** in `ImageComponent`
  ([a81b28100](https://github.com/batocera-linux/batocera-emulationstation/commit/a81b28100),
  [f361a4027](https://github.com/batocera-linux/batocera-emulationstation/commit/f361a4027)):
  theme feature, CPU per frame.
* **Theme attributes** `image.linearSmooth`, `autoFade`, `image.shared`,
  `roundCorners`, reflection, saturation, glow
  ([a99e52c15](https://github.com/batocera-linux/batocera-emulationstation/commit/a99e52c15),
  [662f4983b](https://github.com/batocera-linux/batocera-emulationstation/commit/662f4983b),
  [7bc03cecd](https://github.com/batocera-linux/batocera-emulationstation/commit/7bc03cecd),
  [85b5a8131](https://github.com/batocera-linux/batocera-emulationstation/commit/85b5a8131)):
  not ES theme syntax.
* **Video pause/resume on menu** instead of stop/restart
  ([b9f523038](https://github.com/batocera-linux/batocera-emulationstation/commit/b9f523038)),
  **keep the media player across reloads**
  ([a01b1cc10](https://github.com/batocera-linux/batocera-emulationstation/commit/a01b1cc10)):
  visible change (ES restarts the video with its start delay); setting
  only.
* **FPS overlay shows cached texture RAM**
  ([e645b776e](https://github.com/batocera-linux/batocera-emulationstation/commit/e645b776e)):
  cheap debug aid if the overlay text may differ.
* **GLES3 renderer, post-process shaders, MSAA**
  ([778b0f26d](https://github.com/batocera-linux/batocera-emulationstation/commit/778b0f26d),
  [6dac1d97a](https://github.com/batocera-linux/batocera-emulationstation/commit/6dac1d97a),
  [6abc61d97](https://github.com/batocera-linux/batocera-emulationstation/commit/6abc61d97)):
  GPU only; irrelevant for the DE10-Nano.

## d. Do not take

* **Per-component on-screen culling** (`Renderer::isVisibleOnScreen`,
  [5bc3f06e8](https://github.com/batocera-linux/batocera-emulationstation/commit/5bc3f06e8),
  extended in
  [c7adaeb51](https://github.com/batocera-linux/batocera-emulationstation/commit/c7adaeb51)):
  * ES already culls whole gamelist views (`ViewController.cpp:479-488`),
    and our software backend already rejects offscreen draw commands
    (`software.rs:62-64`).
  * Skipping `render()` changes ES semantics: `ImageComponent::render`
    drives `bind()` (load/LRU/bind-generation protection) and `fadeIn`.
    Culled images would load later and fade on return. The original
    version also ignored scale/rotation. The one real ES waste is
    `getSystemListView()->render()` running every frame while in a
    gamelist (`ViewController.cpp:476`); measure before touching it.
* **Shared SVGs with a grow-only raster** (`mScalableMinimumSize`,
  [52c9827b6](https://github.com/batocera-linux/batocera-emulationstation/commit/52c9827b6)):
  draws smaller components from a larger raster, so the pixels change. Use
  item 2's exact-size raster cache instead.
* **Screen-size cap on final SVG rasters**
  ([9c48a461b](https://github.com/batocera-linux/batocera-emulationstation/commit/9c48a461b)
  as is): changes output for components larger than the screen. Only take
  the overflow/huge-size guard (item 4).
* **Setter early-returns and cached transforms**
  ([c7adaeb51](https://github.com/batocera-linux/batocera-emulationstation/commit/c7adaeb51)):
  skipping `onSizeChanged` and similar when values are equal changes
  side effects (ES's `onSizeChanged` re-runs vertex/rasterize logic);
  little CPU to gain.
* **Once-per-frame `cleanupVRAM`**
  ([84f1e6cf6](https://github.com/batocera-linux/batocera-emulationstation/commit/84f1e6cf6)):
  different eviction timing; take only the running-total part (item 7).
* **`TextureResource::cancelAsync` on `setImage`**
  ([79fae308b](https://github.com/batocera-linux/batocera-emulationstation/commit/79fae308b)):
  in ES the previous `TextureResource` is destroyed when unique and its
  queue entry removed (`~TextureResource` → `remove` →
  `mLoader->remove`), so this is redundant.
* **Batocera GL renderer fixes** (GLES20/GLES30, stencil, `glFinish`,
  `glGenTextures` checks: [3e38db8a0](https://github.com/batocera-linux/batocera-emulationstation/commit/3e38db8a0),
  [c0c610f59](https://github.com/batocera-linux/batocera-emulationstation/commit/c0c610f59),
  [2d7b31a66](https://github.com/batocera-linux/batocera-emulationstation/commit/2d7b31a66),
  [8d9b29c99](https://github.com/batocera-linux/batocera-emulationstation/commit/8d9b29c99)):
  our GL/Vulkan backends are new code; the relevant hazards (stale names,
  uninitialized textures, unpack alignment) are already handled.
* **VLC-specific fixes** (path `exists` before `libvlc_media_new_path`
  [b0a598cda](https://github.com/batocera-linux/batocera-emulationstation/commit/b0a598cda),
  video thumbnail loop
  [6f777ebe9](https://github.com/batocera-linux/batocera-emulationstation/commit/6f777ebe9)):
  Batocera-only code paths, or they add a stat per start.
* **Text wrapping rewrite**
  ([437a59f2a](https://github.com/batocera-linux/batocera-emulationstation/commit/437a59f2a)):
  RetroPie merged its own version (bc4f81b54, f4cae18e3), already in
  d9efd746.
