---
type: Porting Notes
title: Core resources, textures, fonts, image decoding and MAME names
description: How ES's ResourceManager, TextureData/TextureDataManager/TextureResource, Font/TextCache, ImageIO and MameNames map to MiSTerStation's Rust modules, with the FreeType, image and SVG choices.
tags: [porting, es-core, resources, textures, fonts, freetype, svg]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-02T18:00:00Z }
sources:
  - { id: es-resource-manager, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/ResourceManager.cpp, title: ResourceManager.cpp }
  - { id: es-resource-manager-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/ResourceManager.h, title: ResourceManager.h }
  - { id: es-texture-data, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/TextureData.cpp, title: TextureData.cpp }
  - { id: es-texture-data-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/TextureData.h, title: TextureData.h }
  - { id: es-texture-data-manager, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/TextureDataManager.cpp, title: TextureDataManager.cpp }
  - { id: es-texture-data-manager-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/TextureDataManager.h, title: TextureDataManager.h }
  - { id: es-texture-resource, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/TextureResource.cpp, title: TextureResource.cpp }
  - { id: es-texture-resource-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/TextureResource.h, title: TextureResource.h }
  - { id: es-font, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/Font.cpp, title: Font.cpp }
  - { id: es-font-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/Font.h, title: Font.h }
  - { id: es-image-io, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/ImageIO.cpp, title: ImageIO.cpp }
  - { id: es-mame-names, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/MameNames.cpp, title: MameNames.cpp }
  - { id: es-image-component, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ImageComponent.cpp, title: ImageComponent.cpp }
  - { id: nanosvg-rast, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/external/nanosvg/nanosvgrast.h, title: nanosvgrast.h (as vendored by ES) }
  - { id: freetype-sys-nopng, resource: https://crates.io/crates/freetype-sys-nopng/0.24.0, title: freetype-sys-nopng 0.24 (bundled FreeType 2.13.2) }
  - { id: es-reference, resource: /es-reference.md, title: Reference comparison against the real EmulationStation }
  - { id: batocera, resource: /research/batocera/report.md, title: "What MiSTerStation could take from Batocera's EmulationStation fork" }
  - { id: batocera-font, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6a/es-core/src/resources/Font.cpp, title: "Batocera's Font.cpp (fallback font list)" }
  - { id: batocera-features, resource: /research/batocera/features.md, title: Batocera feature inventory (T4) }
  - { id: fontawesome, resource: https://github.com/FortAwesome/Font-Awesome/tree/v4.7.0/fonts, title: Font Awesome 4.7.0 (SIL OFL 1.1) }
  - { id: opensans, resource: https://github.com/googlefonts/opensans, title: Open Sans Condensed (SIL OFL 1.1) }
  - { id: droid, resource: https://android.googlesource.com/platform/frameworks/base/, title: Droid Sans Fallback (Apache 2.0) }
  - { id: nanum, resource: https://github.com/google/fonts/tree/main/ofl/nanumgothic, title: Nanum Gothic (SIL OFL 1.1) }
  - { id: vazirmatn, resource: https://github.com/rastikerdar/vazirmatn, title: Vazirmatn v33.003 (SIL OFL 1.1) }
  - { id: unicode-bidi, resource: https://crates.io/crates/unicode-bidi/0.3.18, title: unicode-bidi 0.3.18 }
  - { id: locale, resource: /porting/batocera-locale.md, title: "Batocera UI translation, right-to-left layout and language switching" }
---

# Core resources: porting notes

Part of the line-by-line port described in [the architecture](/ARCHITECTURE.md).
Every function of each ES file is ported in ES's order, with ES's comments;
quirks are kept and marked `// ES quirk:` in the code.

## Module mapping

| ES | Rust | Notes |
|---|---|---|
| `ResourceManager` (singleton) | `core::resources::resource_manager` | free functions; path lookups are thread-safe, the reloadable list is main-thread |
| `ResourceData` | `resource_manager::ResourceData { ptr: Option<Vec<u8>>, length }` | |
| `IReloadable` | `resource_manager::IReloadable` (`unload(&self) -> bool`, `reload(&self)`) | registered as `Weak<dyn IReloadable>` |
| `ImageIO` | `core::image_io` | `image` crate instead of FreeImage |
| `TextureData` | `core::resources::texture_data::{TextureData, TextureDataShared, LoadStatus}` | split main-thread / loader-thread halves |
| `TextureDataManager`, `TextureLoader` | `core::resources::texture_data_manager` | keyed by `TextureKey` (resource id) |
| `TextureResource` | `core::resources::texture_resource::TextureResource` (`Rc`) | statics are thread-locals; `with_manager` exposes `sTextureDataManager` |
| `Font`, `TextCache`, `Alignment`, `FONT_SIZE_*`, `FONT_PATH_*` | `core::resources::font` | `Rc<Font>`; sizes are functions, paths constants |
| `MameNames` (singleton) | `core::mame_names` | `init`, `deinit`, `get_real_name`, `is_bios`, `is_device` |
| Batocera's `Font::processRTLText` | `core::resources::rtl` | Arabic shaping and bidi reordering, right-to-left UI languages only (T3) |

## API mapping details

* `ResourceManager::getInstance()->getResourcePath(p)` →
  `resource_manager::get_resource_path(p)`; `:/x` resolves to the first
  existing of `~/.emulationstation/resources/x`, `<exe dir>/resources/x`,
  `<cwd>/resources/x`, any other path is returned unchanged; likewise
  `get_file_data`, `file_exists`, `add_reloadable`, `unload_all`,
  `reload_all`[^es-resource-manager].
* `ImageIO::loadFromMemoryRGBA32(data, size, w, h)` →
  `image_io::load_from_memory_rgba32(&[u8]) -> (Vec<u8>, usize, usize)`;
  `flipPixelsVert` → `flip_pixels_vert(&mut [u8], w, h)`.
* `TextureResource::get(path, tile, forceLoad, dynamic, block)` →
  `TextureResource::get(path, tile, force_load, dynamic, block) ->
  Rc<TextureResource>` (ES defaults `false, false, true, true`); then
  `init_from_pixels`, `init_from_memory(&[u8])`, `rasterize_at`,
  `get_source_image_size`, `update_texture_size`, `is_initialized`,
  `is_tiled`, `get_size() -> Vec2i`, `bind() -> bool`,
  `TextureResource::get_total_mem_usage()`, `get_total_texture_size()`,
  `next_bind_generation()` (call once per frame from `Window::render`).
* `Font::get(size, path)` → `Font::get(size: i32, path: &str) -> Rc<Font>`.
  Methods take `&self`: `size_text(text, line_spacing)`,
  `size_code_point`, `build_text_cache(text, offset, color, x_len,
  alignment, line_spacing) -> TextCache`, `build_text_cache_at(text, x, y,
  color)` (the 4-argument overload), `render_text_cache(Option<&TextCache>)`,
  `wrap_text`, `size_wrapped_text`, `get_wrapped_text_cursor_offset(text,
  x_len, byte_cursor, line_spacing)`, `get_height(line_spacing)`,
  `get_letter_height`, `get_size`, `get_path`, `Font::get_default_path()`,
  `Font::get_from_theme(&ThemeElement, properties, Option<&Rc<Font>>) ->
  Option<Rc<Font>>`, `get_mem_usage`, `Font::get_total_mem_usage()`.
  ES's default `lineSpacing` is `font::DEFAULT_LINE_SPACING` (1.5).
  `FONT_SIZE_MEDIUM` → `font::font_size_medium()` (and `_mini`, `_small`,
  `_large`), `FONT_PATH_REGULAR` → `font::FONT_PATH_REGULAR`.
* `TextCache::setColor` → `TextCache::set_color(&mut self, color)`;
  `metrics.size` is public as in ES; `vertex_lists()` exposes the vertices
  for tests and tools.
* `Renderer::convertColor` is the identity: renderer vertex colors are ES
  colors (`0xRRGGBBAA`), backends convert.

## Dependencies

* **FreeType**: `freetype-sys-nopng` 0.24 with its `bundled` feature
  compiles the FreeType 2.13.2 sources it ships with `cc`, statically, with
  no system library and without libpng/zlib[^freetype-sys-nopng]. ES's calls
  are made unchanged (`FT_New_Memory_Face`,
  `FT_Set_Pixel_Sizes(face, 0, size)`, `FT_Get_Char_Index`,
  `FT_Load_Char(face, c, FT_LOAD_RENDER)`), so glyph bitmaps, bearings and
  advances are FreeType's own, and so is every layout ES derives from them.
  `freetype-sys` (with libpng) was rejected: its bundled libpng includes a
  `zlib.h` that is missing when cross-compiling. The dependency is not
  behind a feature flag: text layout is not optional and a pure-Rust
  rasterizer cannot reproduce FreeType's hinted metrics; it cross-compiles
  for `armv7-unknown-linux-musleabihf` with `cargo zigbuild` (as `ring`
  does). `fontdue` was removed. Glyph metrics, and so ES's text layout,
  depend on the exact FreeType release, not only on old ones: an ES linked
  against Debian's FreeType 2.14.3 differs from the bundled 2.13.2 on 721 of
  the 1508 font comparisons of the reference tests, mostly by one pixel at
  small sizes (OpenSans Hebrew Condensed Regular at 8 px: `getHeight(1)` 8
  vs 9, `getLetterHeight` 5 vs 7)[^es-reference]. MiSTerStation matches an
  ES built with FreeType 2.13.2 exactly; an ES installation renders like
  whatever FreeType its distribution ships.
* **Right-to-left text**: `unicode-bidi` 0.3 (pure Rust, `hardcoded-data`
  tables, 33 KB in the ARMv7 binary) for the Unicode bidirectional
  algorithm Batocera gets from FriBidi; called only with an Arabic or
  Hebrew UI language[^unicode-bidi].
* **Images**: `image` with `png`, `jpeg`, `gif`, `bmp` plus `webp`, `tga`
  and `ico` (pure Rust, small). FreeImage's other formats (TIFF, PSD, PCX,
  ...) are not supported.
* **SVG**: `resvg`/`usvg` without default features (no text, no raster
  images, like nanosvg, which renders neither).

## Bundled fallback fonts (Batocera T4)

ES's fallback fonts are system files (`/usr/share/fonts/...`) that MiSTer
Linux lacks, so the UI icons, the on-screen keyboard's kana and Hangul and
translated menus would show missing glyphs there. Like Batocera, which
ships `fontawesome-webfont.ttf`, `DroidSansFallbackFull.ttf`, a Korean, an
Arabic and a Hebrew font in `resources/`[^batocera-font], MiSTerStation
bundles fallback fonts, but as subsets sized for the DE10-Nano
(`scripts/gen-fonts.py` documents the sources and regenerates them
deterministically; licenses in `LICENSES/`)[^batocera-features]:

| File (`:/fonts/`) | Source | Code points served | Code points | Size |
|---|---|---|---|---|
| `icons.ttf` | Font Awesome 4.7.0[^fontawesome] | U+F000-F2FF (the icons the code and Batocera use) | 65 | 16 KB |
| `latin-greek-cyrillic.ttf` | Open Sans Condensed[^opensans] | Latin Extended-A/B, combining marks, Greek, Cyrillic, Latin Extended Additional (Vietnamese), punctuation, currency (what ES's menu font lacks) | 611 | 68 KB |
| (`opensans_hebrew_condensed_regular.ttf`) | ES's own menu font | Hebrew, for theme fonts without it | 47 | 0 (already shipped) |
| `arabic.ttf` | Vazirmatn[^vazirmatn] | Arabic, Arabic Supplement, presentation forms A and B | 357 | 26 KB |
| `cjk.ttf` | Droid Sans Fallback[^droid] | kana, CJK symbols, halfwidth/fullwidth forms, GB2312 level 1 + JIS X 0208 level 1 + Big5 level 1 ideographs and those of Batocera's zh_CN/zh_TW/ja_JP catalogs | 7,557 | 1.16 MB |
| `hangul.ttf` | Nanum Gothic[^nanum] | Hangul jamo, compatibility jamo, all 11,172 syllables | 11,265 | 1.27 MB |

* **Chain order**: the font itself; the icon font, for U+F000-F2FF only;
  ES's system fonts (DejaVuSans, FreeMono, DroidSansFallbackFull, when
  present), for every code point as in ES; then the bundled fonts in the
  table's order, each for its code points only. Text the font itself or
  ES's system fonts cover renders exactly as before: on a desktop with
  those fonts, only private-use icons, Hangul syllables and other scripts
  the system fonts lack reach a bundled font.
* **Opened lazily**: the chain is looked up only when the font itself
  lacks a glyph; a bundled font's file is checked once (first lookup), and
  mapped and opened as a FreeType face only when a requested code point is
  in its ranges and no earlier face has it. ASCII text opens nothing.
* **Costs**: 2.5 MB on the SD card. RAM: each file is mapped once
  (`mmap`, private, read-only) for the process lifetime when first needed;
  only the pages FreeType reads become resident, as reclaimable page
  cache, so a few CJK or Hangul glyphs cost a few hundred KB at most, and
  the whole of `cjk.ttf` (1.16 MB) or `hangul.ttf` (1.27 MB) only after
  most of its glyphs were rendered. A FreeType face (a few KB) exists per
  font size while a text build uses it, as in ES.
* **Subsets**: outlines, metrics and TrueType hinting are kept (glyph
  bitmaps are those of the original fonts), except `hangul.ttf`, whose
  hinting would take it to 1.9 MB: it is rendered through FreeType's
  auto-hinter, like the unhinted Droid Sans Fallback. Layout tables and
  glyph names are dropped (`FT_Load_Char` uses neither). The 2,350 KS X
  1001 syllables alone would still take 1.2 MB hinted, and the on-screen
  keyboard composes any syllable, hence full coverage. Every subset is
  renamed "MiSTerStation ..." (an OFL Modified Version may not keep a
  Reserved Font Name). Arabic needs the presentation forms because
  FreeType alone does no shaping: the right-to-left text layer (T3) maps
  Arabic letters to their contextual forms before rendering.
* **Reference tests**: ES, with only the system fallback fonts, draws a
  Hangul syllable as the missing glyph (Droid Sans Fallback has 3 of
  them); MiSTerStation draws it from `hangul.ttf`. The font comparisons
  classify texts with a Hangul syllable as this documented deviation
  (`tests/es_reference_font.rs`, "Bundled fallback fonts (Batocera T4)").

## Right-to-left text (Batocera T3)

With an Arabic or Hebrew UI language (and only then: one atomic load per
text build otherwise), `Font::build_text_cache` puts each line of its text
in display order before laying it out, as Batocera's `buildTextCache`
does: `rtl::visual` shapes Arabic letters into their presentation forms
(isolated, initial, medial, final, lam-alef ligatures; FreeType does no
shaping) and runs the Unicode bidirectional algorithm with the paragraph
direction of the first strong character, mirroring brackets in
right-to-left runs. A line without a right-to-left character is used as
is. Sizes, wrapping and alignment offsets are computed on the logical text
(Batocera's behavior). `Alignment::start()` is the alignment of menu
labels: `Left`, `Right` in a right-to-left UI. The menu side is in the
[locale notes](/porting/batocera-locale.md)[^locale].

## Deliberate differences

* **Texture data split.** ES shares one mutex-guarded `TextureData` with the
  loader thread. Here `TextureDataShared` (`Arc`, `Send + Sync`) holds the
  path, RAM pixels, sizes and status; `TextureData` (`Rc`, main thread)
  holds the renderer texture (ES's `mTextureID`), the tile flag and the
  bind generation. The loader thread only ever touches the shared half.
* **No duplicate pixels after upload.** "VRAM" is a `renderer::Texture`
  holding the pixels in system memory; keeping ES's RAM copy would double
  the memory of every displayed image on the DE10-Nano. `uploadAndBind`
  therefore frees the RAM copy after creating the texture, and an
  `uploaded` flag stands for `mTextureID != 0` so `loadStatus`,
  `getVRAMUsage` and the "already initialised" checks behave as in ES (ES
  only ever releases VRAM and RAM together)[^es-texture-data].
  `createTexture` also binds the new texture, as GL's does.
* **SVG rasterization off the lock.** ES holds the texture mutex during
  `nsvgRasterize`, stalling the main thread's `loadStatus()` polls. Here the
  rasterization runs unlocked and its result is dropped if `releaseRAM` ran
  meanwhile (a generation counter), which is what ES's locking achieved.
* **Loader start-up.** ES's `threadProc` waits on the condition variable
  without checking the queue and could miss a notification sent before its
  first wait; harmless with ES's manager built at program start, but this
  manager is created lazily right before its first load, so the wait loops
  only while the queue is empty[^es-texture-data-manager].
* **Recency list.** ES's `std::list` + iterator map becomes a recency stamp
  per texture with an ordered index: `get()` is `O(log n)`, and eviction
  walks from the least recently used texture exactly like ES's reverse list
  walk. The loader queue is a `VecDeque` with linear removal (short queue).
* **Failed loads are not retried by the size getters.** ES's
  `width()`/`height()`/`sourceWidth()`/`sourceHeight()` call `load()`
  whenever the size is 0, so a missing or corrupt image is read and
  decoded 5 times on the main thread (`TextureResource` asks for the four
  sizes right after the first load; Batocera study, A11[^batocera]). A
  failed load is final (the loader never queues a failed texture again),
  so the getters skip `load()` after a failure: same sizes, one load.
* **Icon font before the system fallback fonts.** For U+F000-F2FF, the
  bundled icon font is tried right after the font itself, before ES's
  system fallback fonts (as Batocera lists `fontawesome-webfont.ttf`
  first[^batocera-font]): a system font mapping private-use code points to
  other glyphs must not replace the UI's icons. A theme font with its own
  icons there still wins. ES itself writes no private-use code points.
* **Fallback font bytes shared and kept (Batocera report B8).** ES reads
  the whole file of every fallback face it opens, and since it clears the
  face cache after each `buildTextCache`, it reads it again (up to the 4
  MB of DroidSansFallbackFull) for every later text build that meets a
  new glyph, once per font size[^batocera]. Fallback files (system and
  bundled) are now mapped once per path on first use and shared by every
  face and font size for the process lifetime (`SHARED_FONT_FILES`); the
  face cache itself keeps ES's semantics (opened lazily, cleared at the
  same points). The font's own file is still read per face as in ES.
  `getMemUsage` keeps counting each cached face's file size, as ES does.
* `renderTextCache` doesn't copy each vertex list per frame (ES's unused
  `auto vertexList = *it;`); no allocation happens while rendering text.
* `MameNames` parses with the pugixml port (`core::utils::pugixml`): same
  accepted documents, multi-root files and error descriptions as ES.
* Format detection: TGA, which has no magic number, is recognized from its
  header like FreeImage's validator. 16-bit PNG channels are reduced by
  rounding (`image`) where FreeImage truncates (`>> 8`).
* SVG sizes come from usvg: same 96 DPI units, but files without
  `width`/`height` and without `viewBox` default to 100x100 instead of
  nanosvg's shape bounds.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| ES | Symptom in ES | Fix |
|---|---|---|
| `initSVGFromMemory` (`TextureData.cpp:63-66`[^es-texture-data]) | allocates `mWidth * mHeight * 4` bytes whatever the SVG's `width`/`height` (or the requested source size): the product overflows or exhausts the memory (Batocera study, A10[^batocera]) | rasters above 4096x4096 pixels (`MAX_SVG_PIXELS`, 64 MiB) are rejected like an unparsable SVG ("Error parsing SVG image.") |
| `loadFromMemoryRGBA32` (`ImageIO.cpp:12-19`[^es-image-io]) | decodes any size: a large image (a 10000x10000 scan is 400 MB of RGBA) exhausts a small board's memory, and the OOM killer may pick Main_MiSTer or ES | decoder allocations and the RGBA result are limited to `MAX_IMAGE_BYTES` (128 MiB on 32-bit targets such as the DE10-Nano, 512 MiB elsewhere); larger images fail like corrupt ones |
| `TextureLoader::threadProc` (`TextureDataManager.cpp:197-216`[^es-texture-data-manager]) | an exception while loading ends the loader thread, and every later asynchronous load with it | a panic marks that texture as failed and the thread goes on (when panics unwind: release builds abort on panic, so this guards debug and test builds; the limits above are the release protection) |
| `TextureData::load` (`TextureData.cpp`[^es-texture-data]) | `substr(size - 4)` throws (crash) on paths shorter than 4 bytes | such paths are not SVGs |
| `wrapText` (`Font.cpp`[^es-font]) | when the first character of a line is wider than the box and is not whitespace, the cut is 0 and the loop never ends | the line is cut after that character |
| null pointers (`Font.cpp`, `TextureResource.cpp`[^es-texture-resource]) | `getGlyph('S')` failing in `buildTextCache`/`getLetterHeight`, `forceLoad` on a non-dynamic texture, `initFromPixels` on a file texture, a null face in `rebuildTextures` are dereferenced | 0 / skipped / logged |

## Preserved quirks

* Images are stored bottom-up (FreeImage scanline order) and SVGs are
  flipped to match; `ImageComponent` samples `v = 1` at the top of the
  quad[^es-image-io][^es-image-component].
* SVG raster size: `sourceHeight` defaults to the SVG height,
  `sourceWidth = sourceHeight * svgW / svgH`, the bitmap is
  `round(sourceWidth) x round(sourceHeight)` (half up), drawn at origin with
  `scale = min(h / svgH, w / svgW)`; straight alpha with nanosvg's
  defringe, including its `x-1 > 0` / `y-1 > 0` neighbour tests[^nanosvg-rast].
* SVGs are never deduplicated (`sTextureMap`), other paths are keyed by
  generic path and tile flag; the map keeps expired weak entries; an empty
  path gives a private texture registered as reloadable[^es-texture-resource].
* Eviction: budget `MaxVRAM` MiB (0 = unlimited), compared with
  `getTotalMemUsage()` (own textures + committed + loaded-but-queued),
  skipping non-loaded textures; pass 1 spares textures bound in the current
  or previous generation, pass 2 doesn't[^es-texture-data-manager].
* `getQueueSize` only counts queued textures that are already loaded;
  `getTotalSize` only loaded ones.
* The blank texture is a 5x5 fully transparent checkerboard.
* `Font::getHeight` is the tallest glyph bitmap seen so far times the line
  spacing (it grows as new glyphs are loaded); ASCII 32-127 is preloaded.
* `sizeText` adds the advance of the `'\n'` glyph (the missing glyph, 12px
  at 32px for the bundled font) to the following line[^es-font].
* `wrapText` keeps the whitespace at the end of the cut line and measures
  with `sizeCodePoint`; a line exactly as wide as the box is not wrapped.
* At most 10 atlases of 2048x512 per font; a glyph that fits nowhere logs
  and leaves an empty new atlas behind.
* `getMemUsage` counts atlases at 4 bytes per texel (they are 1 byte alpha
  textures) plus cached face file sizes; the face cache is cleared after
  construction and after each `buildTextCache`, not after
  `rebuildTextures`.
* Fallback fonts: DejaVuSans, FreeMono, DroidSansFallbackFull, in that
  order, when present (then the bundled fonts, see above); a missing glyph
  falls back to the font's own missing glyph.
* `MameNames` uses binary search over the files' order (they must be sorted
  by `strcmp`), and stops reading at the first missing or invalid
  file[^es-mame-names].
* `TextureData::load` treats any path ending in `.svg` as SVG.

## Verification

* Unit tests: resource lookup order with temporary home / exe / cwd
  folders, empty files, reloadable unload/reload/pruning; bottom-up rows for
  PNG, grey PNG, TGA, corrupt and unknown data, `flipPixelsVert`; SVG size
  math (96 DPI units, requested height, half-up rounding, viewBox scaling),
  row order, straight alpha and defringe; load status transitions, upload /
  release cycle, `setSourceSize`; loader queue front priority, loader thread
  loading and failing; manager recency order, blank fallback, bind
  generation; texture deduplication (path normalization, tile flag, SVGs
  not shared), private textures, `rasterizeAt` with `forceLoad`, async size
  updates, two-pass eviction order with a small budget; FreeType metrics of
  the bundled font at 32px ('S' 11x25, bearing 1/24, advance 13, max height
  33), font sharing and memory usage, `findEmpty` packing, `sizeText`
  newline quirk, `wrapText` edge cases (whitespace cut, no whitespace,
  exact fit, newlines, multi-byte, over-wide character),
  `getWrappedTextCursorOffset`, TextCache vertex positions / texture
  coordinates / colors / metrics, left / center / right alignment per line,
  atlas unload and rebuild followed by existing TextCaches; the fallback
  chain order, each script (icons, kana, ideographs, Hangul, Arabic and
  its presentation forms, Cyrillic, Greek, Latin Extended, Vietnamese,
  Hebrew) resolved to its bundled face on a machine without system
  fonts, no fallback face opened for ASCII and only the serving faces for
  other code points, fallback bytes shared between font sizes and kept
  after the face cache is cleared, icons and kana measured; MameNames
  lookups on the bundled files and the sorted-search quirk.
* `cargo build`, `cargo build --no-default-features`, `cargo test`,
  `cargo clippy --all-targets -- -D warnings` pass.
* `CARGO_ZIGBUILD_ZIG_PATH=python-zig cargo zigbuild --release --target
  armv7-unknown-linux-musleabihf --no-default-features` builds, FreeType
  included.

[^es-resource-manager]: ResourceManager.cpp
[^es-texture-data]: TextureData.cpp
[^es-texture-data-manager]: TextureDataManager.cpp
[^es-texture-resource]: TextureResource.cpp
[^es-font]: Font.cpp
[^es-image-io]: ImageIO.cpp
[^es-image-component]: ImageComponent.cpp
[^es-mame-names]: MameNames.cpp
[^nanosvg-rast]: nanosvgrast.h (as vendored by ES)
[^freetype-sys-nopng]: freetype-sys-nopng 0.24 (bundled FreeType 2.13.2)
[^es-reference]: Reference comparison against the real EmulationStation
[^batocera]: What MiSTerStation could take from Batocera's EmulationStation fork
[^batocera-font]: Batocera's Font.cpp (fallback font list)
[^batocera-features]: Batocera feature inventory (T4)
[^fontawesome]: Font Awesome 4.7.0 (SIL OFL 1.1)
[^opensans]: Open Sans Condensed (SIL OFL 1.1)
[^droid]: Droid Sans Fallback (Apache 2.0)
[^nanum]: Nanum Gothic (SIL OFL 1.1)
[^vazirmatn]: Vazirmatn v33.003 (SIL OFL 1.1)
[^unicode-bidi]: unicode-bidi 0.3.18
[^locale]: Batocera UI translation, right-to-left layout and language switching
