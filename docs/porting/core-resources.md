---
type: Porting Notes
title: Core resources, textures, fonts, image decoding and MAME names
description: How ES's ResourceManager, TextureData/TextureDataManager/TextureResource, Font/TextCache, ImageIO and MameNames map to MiSTerStation's Rust modules, with the FreeType, image and SVG choices.
tags: [porting, es-core, resources, textures, fonts, freetype, svg, nanosvg]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-15T11:00:00Z }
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
  - { id: nanosvg, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/external/nanosvg/nanosvg.h, title: nanosvg.h (as vendored by ES) }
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
  - { id: dejavu, resource: https://dejavu-fonts.github.io/, title: DejaVu Sans 2.37 (Bitstream Vera license, public-domain changes) }
  - { id: artflix, resource: https://github.com/fagnerpc/Alekfull-ARTFLIX/blob/59d7edc6e9998584c4b28601c864fe1b3bf092ac/theme.xml, title: Alekfull-ARTFLIX theme.xml (md_players) }
  - { id: es-reference-sweep, resource: /es-reference.md, title: Reference comparison (theme sweep, MiSTer pass) }
  - { id: unicode-bidi, resource: https://crates.io/crates/unicode-bidi/0.3.18, title: unicode-bidi 0.3.18 }
  - { id: locale, resource: /porting/batocera-locale.md, title: "Batocera UI translation, right-to-left layout and language switching" }
  - { id: perf-baseline, resource: /research/performance-baseline.md, title: "Performance baseline (wave 6, phase A)" }
  - { id: b43-image-component, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/ImageComponent.cpp, title: "Batocera 43.1 ImageComponent.cpp (setImage, render, watchTextureLoading, onShow, onHide)" }
  - { id: rubik, resource: https://github.com/googlefonts/rubik, title: Rubik 2.000 (SIL OFL 1.1) }
  - { id: batocera-string-util, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6a/es-core/src/utils/StringUtil.cpp, title: "Batocera's StringUtil.cpp (isKorean)" }
  - { id: fontawesome43, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6a/resources/fontawesome-webfont.ttf, title: "Font Awesome 4.3.0 as Batocera ships it (SIL OFL 1.1)" }
  - { id: pyeojin, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6a/resources/PyeojinGothic-Medium.ttf, title: "Pyeojin Gothic Medium 1.309 as Batocera ships it (SIL OFL 1.1)" }
  - { id: buildroot-freetype, resource: https://gitlab.com/buildroot.org/buildroot/-/blob/master/package/freetype/freetype.mk, title: "Buildroot's FreeType package (freetype.mk)" }
  - { id: freetype-autofit, resource: https://gitlab.freedesktop.org/freetype/freetype/-/blob/VER-2-13-2/src/autofit/afblue.dat, title: "FreeType 2.13.2 auto-hinter blue strings (afblue.dat)" }
  - { id: batocera43-font-h, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/resources/Font.h, title: "Batocera 43.1 Font.h (FONT_PATH_REGULAR, FONT_PATH_LIGHT)" }
  - { id: batocera-texture-data, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/resources/TextureData.cpp, title: "Batocera 43.1 TextureData.cpp (uploadAndBind, initImageFromMemory, setMaxSize)" }
  - { id: batocera-texture-resource, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/resources/TextureResource.cpp, title: "Batocera 43.1 TextureResource.cpp (AsyncImages)" }
  - { id: batocera-font-43, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/resources/Font.cpp, title: "Batocera 43.1 Font.cpp (atlas sizes, getFallbackFontPaths)" }
  - { id: batocera-imageio-43, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/ImageIO.cpp, title: "Batocera 43.1 ImageIO.cpp (loadFromMemoryRGBA32, adjustPictureSize)" }
  - { id: freeimage, resource: https://freeimage.sourceforge.io/, title: "FreeImage 3.18 (FreeImage_Rescale, FILTER_BOX)" }
---

# Core resources: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md).
Every function of each ES file is ported in ES's order, with ES's comments;
quirks are kept and marked `// ES quirk:` in the code.

## Module mapping

| ES | Rust | Notes |
|---|---|---|
| `ResourceManager` (singleton) | `core::resources::resource_manager` | free functions; path lookups are thread-safe, the reloadable list is main-thread |
| `ResourceData` | `resource_manager::ResourceData { ptr: Option<Vec<u8>>, length }` | |
| `IReloadable` | `resource_manager::IReloadable` (`unload(&self) -> bool`, `reload(&self)`) | registered as `Weak<dyn IReloadable>` |
| `ImageIO` | `core::image_io` | `image` crate instead of FreeImage |
| `external/nanosvg` (`nanosvg.h`, `nanosvgrast.h`) | `core::utils::nanosvg`, `core::utils::nanosvgrast` | line-by-line port, see below |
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

* **FreeType**: the FreeType 2.13.2 sources vendored in `third_party/freetype`
  (the tree `freetype-sys-nopng` 0.24 bundled[^freetype-sys-nopng], with the
  fixes of CVE-2026-23865 and CVE-2026-95512 backported; see
  [the development guide](../development.md), "Bundled C sources") are
  compiled with `cc`, statically, with no system library and without
  libpng or a system zlib. ES's calls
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
  tables, 44 KB in the ARMv7 binary) for the Unicode bidirectional
  algorithm Batocera gets from FriBidi; called only with an Arabic or
  Hebrew UI language[^unicode-bidi].
* **Images**: `image` with `png`, `jpeg`, `gif`, `bmp` plus `webp`, `tga`
  and `ico` (pure Rust, small). FreeImage's other formats (TIFF, PSD, PCX,
  ...) are not supported.
* **SVG**: nanosvg, the parser and rasterizer ES vendors
  (`external/nanosvg`, zlib license, `LICENSES/nanosvg.txt`), ported line
  by line to `core::utils::nanosvg` (`nanosvg.h`) and
  `core::utils::nanosvgrast` (`nanosvgrast.h`)[^nanosvg][^nanosvg-rast]:
  SVG textures are pixel identical to ES's (see below). resvg, which the
  port used before, is gone: nothing else (Batocera features, theme
  extensions) rasterizes SVG.

## nanosvg port

* **Fidelity**: every function in nanosvg's order with its comments; the
  same float and double operations in the same order (`nsvg__atof`'s
  `strtoll` digits and `pow(10, n)`, the bezier bounds and the matrix
  inverse in double, `nsvg__roundf`'s `x + 0.5` in double), the in-place
  XML tokenizer (`>` inside a value ends the tag, `<g/>` is a tag named
  `g/`), glibc's `sscanf` for `#%2x%2x%2x` / `#%1x%1x%1x` /
  `rgb(%u, %u, %u)` (whitespace skipping, signs, `0x` prefixes), C string
  terminators (`nsvg__isspace` is true for the NUL, which the style
  trimming reads), the fixed buffers (63-byte ids and numbers, 62-byte
  gradient references, 511-byte style names and values), the union of a
  gradient's linear and radial coordinates (`cx` on a linear gradient is
  its `x1`), the parser's lists (paths newest first, gradients searched
  newest first), the edge sort (glibc's `qsort` is a stable merge sort:
  ported as such, so equal and NaN keys order like ES's), and the
  fixed-point scanline coverage, 5 subsamples, `div255` blending and
  defringe of the rasterizer.
* **Platform**: out-of-range float to integer conversions (undefined in
  C) saturate, as ES's do on ARM; integer overflows wrap, as on x86.
  `sinf`, `cosf`, `tanf`, `acosf`, `atan2f`, `fmodf` and `pow` are the C
  library's, like ES's: the port matches ES built with the same C library
  (glibc on x86-64: every raster of the reference test); built with musl
  for the DE10-Nano, 3 of those 1,932 rasters differ from the glibc
  reference by 1 to 3 pixels (an arc in `flags/pt.svg`, carbon's PC-FX
  controller).
* **Exact shortcuts** (not in nanosvg, same pixels, marked in the
  code): a curve whose four points coincide (the closing line of a path
  that already ends where it starts) is not subdivided (nanosvg makes
  2,047 calls that add no point: half of the instructions of carbon's
  logos); a pixel without coverage keeps its value and a fully covered
  opaque color is written as is (`div255(255 * v) == v`); opaque pixels
  skip the unpremultiply divisions; the defringe reads the rows above and
  below as slices.
* **Costs** (callgrind, x86-64, `rasterize_svg` on the same files, resvg
  before the port, then the port): carbon's 233 SVGs at a height of
  216 px (the size of its system-view logos), 5.07 G instructions with
  resvg, 3.96 G with the port (-22 %; 10.9 G without its shortcuts, the
  work ES's nanosvg does: the C build takes as long as the port did
  then); the 89 SVGs of the resources at 32 px (menu and help icons),
  115 M with resvg, 68 M (-41 %). Heap besides the output pixels, mean
  and largest raster: 56 KB and 558 KB on carbon at 216 px (resvg: 58 KB
  and 808 KB), 20 KB and 862 KB on the resources at 32 px (resvg: 22 KB
  and 654 KB): the parsed paths, one scanline, the edges and the
  flattened points, reused between the shapes of an image. Without resvg
  (and usvg, tiny-skia and 15 other crates) the ARMv7 release binary of
  the DE10-Nano is 677 KB smaller (12.27 MB to 11.59 MB, measured), the
  x86-64 one 725 KB (12.89 MB to 12.17 MB).

### nanosvg bugs fixed

Undefined behavior of nanosvg (ES's copy), marked `// ES bug fixed:`.

| nanosvg | Symptom in ES | Fix |
|---|---|---|
| `nsvg__parseTransform` | a first `matrix(...)` without six values premultiplies the shape by an uninitialized matrix | the matrix starts as the identity: such a `matrix` is ignored |
| `nsvg__parseTranslate`, `Scale`, `SkewX`, `SkewY`, `Rotate` | missing arguments (`translate()`, `rotate` without parentheses) are read uninitialized | they are 0 |
| `nsvg__createGradients` | a shape with a non-invertible transform gets an uninitialized inverse (`nsvg__xformInverse` resets its input, not its output), so its gradient's bounding box is garbage | the inverse starts as the identity |
| `nsvg__parseGradient` | an empty `xlink:href` is read from past its terminator | it references nothing |
| `nsvg__flattenShapeStroke` | the last piece of a dashed stroke is expanded without `nsvg__prepareStroke`, from the directions and extrusions earlier pieces or shapes left in the point buffer (uninitialized memory the first time) | the last piece is prepared like the others |
| `nsvg__scanlineSolid` | a NaN gradient coordinate indexes the color table with `(int)NaN`, out of bounds on x86 | the first color |
| `nsvg__curveDivs` | a stroke half-width of about 1e7 or more makes `acosf` 0 and `(int)INFINITY` undefined (`INT_MAX` on ARM): billions of segments per round join or cap (out of memory or a hang) | at most 1024 segments per half circle (a half-width of 200,000 pixels) |
| `nsvg__addEdge`, `nsvg__flattenShapeStroke` | edges are added without limit, and tiny dashes on a long path loop for ages (forever once a dash is below the coordinates' float precision) | at most `MAX_EDGES` (2^20, 24 MiB) edges per shape fill or stroke, the others dropped (the shape draws incomplete), and at most as many dash steps per path |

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
| `latin.ttf` | DejaVu Sans 2.37[^dejavu] | Basic Latin and Latin-1, only where the system has no DejaVu Sans (below) | 191 | 31 KB |
| `latin-greek-cyrillic.ttf` | Open Sans Condensed[^opensans] | Latin Extended-A/B, combining marks, Greek, Cyrillic, Latin Extended Additional (Vietnamese), punctuation, currency (what ES's menu font lacks) | 611 | 68 KB |
| (`opensans_hebrew_condensed_regular.ttf`) | ES's own menu font | Hebrew, for theme fonts without it | 47 | 0 (already shipped) |
| `arabic.ttf` | Vazirmatn[^vazirmatn] | Arabic, Arabic Supplement, presentation forms A and B | 357 | 26 KB |
| `cjk.ttf` | Droid Sans Fallback[^droid] | kana, CJK symbols, halfwidth/fullwidth forms, GB2312 level 1 + JIS X 0208 level 1 + Big5 level 1 ideographs and those of Batocera's zh_CN/zh_TW/ja_JP catalogs | 7,557 | 1.16 MB |
| `hangul.ttf` | Nanum Gothic[^nanum] | Hangul jamo, compatibility jamo, all 11,172 syllables | 11,265 | 1.27 MB |

* **Chain order** (ES's chain: RetroPie themes outside a Batocera
  installation; Batocera-format themes use Batocera's, see "Batocera's
  fallback chain" below): the font itself; the icon font, for U+F000-F2FF only;
  ES's system fonts (DejaVuSans, FreeMono, DroidSansFallbackFull, when
  present), for every code point as in ES, `latin.ttf` standing in for a
  missing DejaVuSans; then the other bundled fonts in the
  table's order, each for its code points only. Text the font itself or
  ES's system fonts cover renders exactly as before: on a desktop with
  those fonts, only private-use icons, Hangul syllables and other scripts
  the system fonts lack reach a bundled font.
* **Opened lazily**: the chain is looked up only when the font itself
  lacks a glyph; a bundled font's file is checked once (first lookup), and
  mapped and opened as a FreeType face only when a requested code point is
  in its ranges and no earlier face has it. ASCII text opens nothing.
* **Costs**: 2.5 MB on the SD card. RAM: each file is opened once for
  the process lifetime when first needed (`core::sys::mmap::FileBytes`):
  the files over 512 KB (`cjk.ttf`, `hangul.ttf`, a system
  `DroidSansFallbackFull.ttf`) are mapped (private, read-only), so only
  the pages FreeType reads become resident, as reclaimable page cache, so a few CJK or Hangul glyphs cost a few hundred KB at most, and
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
* **ES's first system font where the system lacks it** (`latin.ttf`,
  2026-11-15): a theme font without some ASCII characters takes them
  from DejaVu Sans on a Debian system, and from nothing on MiSTer Linux,
  which also moves its text: ES places a line's baseline from the `S`
  glyph's bearing, from the fallback when the font has no `S`.
  Alekfull-ARTFLIX's players icon (`players.ttf`: space, `+`, `-`, digits
  and a few letters, no `S`)[^artflix] was drawn 8 pixels higher on the
  DE10-Nano than on the PC (the theme sweep's MiSTer pass[^es-reference-sweep]);
  the PC renders the board's frame to the pixel with
  `/usr/share/fonts/truetype` hidden (a mount namespace). Where the system
  has no `DejaVuSans.ttf`, the chain holds `latin.ttf` at its place, for
  Basic Latin and Latin-1 only: the same outlines, metrics and hinting,
  so such text renders and sits as on the PC (with the system fonts hidden,
  the PC's frame is again identical to its frame with them). Elsewhere the
  chain is unchanged. Cost: 31 KB on the SD card, opened only when a font
  lacks one of those characters. Test `bundled_chain_order`,
  `bundled_fonts_serve_their_scripts` (the icon font's `S` comes from
  `latin.ttf`).
* **Reference tests**: ES, with only the system fallback fonts, draws a
  Hangul syllable as the missing glyph (Droid Sans Fallback has 3 of
  them); MiSTerStation draws it from `hangul.ttf`. The font comparisons
  classify texts with a Hangul syllable as this documented deviation
  (`tests/es_reference_font.rs`, "Bundled fallback fonts (Batocera T4)").

## Batocera's default font (on a Batocera installation)

Batocera's Linux build defines `FONT_PATH_REGULAR` and `FONT_PATH_LIGHT`
as `:/ubuntu_condensed.ttf` (ES's OpenSans Hebrew Condensed stays the
Windows default)[^batocera43-font-h]. On a Batocera installation
(`core::installation`, owner's decision), MiSTerStation does the same:

* `resources/ubuntu_condensed.ttf` is Ubuntu Condensed Regular 0.83
  (Ubuntu Font Licence 1.0, `LICENSES/UbuntuFont.txt`), byte for byte the
  file Batocera 43.1 ships (same SHA-256 as the cabinet's
  `/usr/share/emulationstation/resources/ubuntu_condensed.ttf`), so its
  glyph metrics, and every layout derived from them, are Batocera's. It
  is not subset.
* `Font::get` and `Font::get_unscaled` load `FONT_PATH_BATOCERA` for
  either default path (the regular and light fonts become one font, as in
  Batocera) and for an empty path, when the theme environment's
  `batocera_fonts` is set (`ThemeEnvironment::from_settings`:
  `installation::is_batocera()`). That covers every default font: menus
  and the menu theme's fonts, help bar, clock and overlays, popups,
  default texts and lists, the loading screen (the environment is
  installed before `window::init` creates the window's default fonts),
  and a theme element without `fontPath`. A theme element naming a file
  in `fontPath` gets that file, ES's `:/opensans...` included
  (`Font::get_from_theme`), as Batocera loads what the theme names.
* Fallback chain: Batocera's, with every theme (next section; until
  2026-11-15 ES's chain with Rubik for Hebrew). Ubuntu Condensed covers
  Latin, Latin Extended, Greek and Cyrillic itself (as in Batocera);
  Hebrew, which it lacks, comes from Batocera's Rubik[^rubik]
  (`resources/Rubik-Regular.ttf`, Rubik Regular 2.000, SIL OFL 1.1,
  `LICENSES/Rubik.txt`, byte for byte the file Batocera 43.1 ships, same
  SHA-256 as the cabinet's
  `/usr/share/emulationstation/resources/Rubik-Regular.ttf`, not subset);
  the cabinet has none of ES's system fallback paths.
* Elsewhere (RetroPie / ES files, MiSTer) the default font is ES's: the
  flag is false and Ubuntu Condensed is never opened.
* Cost: 254 KB on the storage (not in the binary: resources are files).
  On a Batocera installation the file is read once like the other
  bundled UI fonts (254 KB of memory, against 64 KB for ES's two fonts,
  which are then no longer opened). One flag read per `Font::get`
  (the environment was already read there for `FontScale`). Rubik: 130
  KB on the storage, read only when a text has a Hebrew letter (the
  chain is only consulted for a glyph the font lacks), 130 KB of memory.
* Result: with NeoGeo on the Batocera 43.1 cabinet (1920x1080), the
  `FONT_SIZE_SMALL` line is 54 px (OpenSans: 57), so the game list
  description box lands at y 999 as Batocera draws it.

## Batocera's fallback chain (Batocera-format themes)

Owner's decision of 2026-11-15: **Batocera-format themes use Batocera's
fallback font chain; RetroPie themes keep ES's chain exactly** (they must
render as in ES). Batocera's ES tries, after the font itself, five files
of its `resources/` for every code point, each kept when it exists
(`getFallbackFontPaths`, `getFaceForChar`)[^batocera-font]:
`:/fontawesome-webfont.ttf`, `:/DroidSansFallbackFull.ttf`,
`:/PyeojinGothic-Medium.ttf`, `:/Vazirmatn-Regular.ttf`,
`:/Rubik-Regular.ttf`; no system font. 43.1 has the same list and the
same files[^batocera-font-43].

* **Which chain**: `font::set_batocera_theme_fonts`, called by
  `ViewController::on_theme_changed` with the UI theme's dialect (the
  first system's theme, the one that already decides the renderers'
  Batocera mode), at startup and on every theme reload. On a Batocera
  installation (`ThemeEnvironment::batocera_fonts`) the chain is
  Batocera's with every theme, as Batocera's ES knows no other; this
  replaces the earlier swap of ES's Hebrew entry for Rubik there.
  Elsewhere, with a RetroPie theme, the chain is ES's for the whole run
  and nothing of this section is ever looked up or opened.
* **Switching**: a font keeps the chain it was created with (its glyphs,
  atlases and faces); fonts are shared per path, size **and chain**
  (`FONT_MAP`). The fonts got after a switch use the new chain; a
  component built before keeps a consistent font until it is built again
  (a theme reload rebuilds the views; `window::on_theme_changed` gets the
  window's default fonts again when their chain is no longer the current
  one; an open menu keeps its text until reopened). Nothing is rebuilt in
  place, so no text cache ever points at glyphs of the other chain. Cost
  of a switch: the second chain's fonts while both are alive.
* **Files** (`scripts/gen-fonts.py --batocera`, from Batocera's
  `resources/`; Batocera's DroidSansFallbackFull.ttf is byte for byte
  Debian's (`fonts-droid-fallback` 1:8.1.0r7), the source of `cjk.ttf`, and its Vazirmatn the source of
  `arabic.ttf`, checked glyph by glyph; its Rubik is the bundled
  `resources/Rubik-Regular.ttf`). Each font is cut to the code points it
  serves in Batocera's chain (those the fonts before it lack), split where
  that keeps the file a text needs small:

| Batocera's file | Bundled as (`:/fonts/`, in chain order) | Code points | Size |
|---|---|---|---|
| `fontawesome-webfont.ttf` (Font Awesome 4.3.0[^fontawesome43]) | `fontawesome-webfont.ttf`, unmodified | all 554 (icons, and its space, no-break space, `©`, `®`, `™`... served before any other fallback) | 122,092 |
| `DroidSansFallbackFull.ttf` (Droid Sans Fallback[^droid]) | `cjk.ttf` (ES chain's file) | kana, common ideographs, full-width forms | 0 (shared) |
| | `droid-extra.ttf` | the rest but the rare ideographs: Hangul Jamo, CJK compatibility, small and vertical forms... | 379 / 33,412 |
| | (system `DroidSansFallbackFull.ttf`, when present) | the ideographs the subsets lack | 0 |
| `PyeojinGothic-Medium.ttf` (Pyeojin Gothic Medium 1.309[^pyeojin]) | `pyeojin-latin.ttf` | Basic Latin and Latin-1 | 283 / 23,160 |
| | `pyeojin.ttf` | the rest outside Korean (Latin Extended, Greek, Cyrillic, symbols, half-width Hangul...) | 2,535 / 188,748 |
| | `pyeojin-hangul.ttf` | Batocera's Korean (`isKorean`: compatibility jamo, all 11,172 syllables) | 11,223 / 2,042,840 |
| `Vazirmatn-Regular.ttf` (Vazirmatn v33.003[^vazirmatn]) | `arabic.ttf` (ES chain's file) | Arabic, presentation forms | 0 (shared) |
| | `vazirmatn-extra.ttf` | `ŉ`, the `fi` ligatures, direction marks... | 13 / 2,636 |
| `Rubik-Regular.ttf` (Rubik 2.000[^rubik]) | `resources/Rubik-Regular.ttf`, whole | Hebrew | 0 (already shipped) |

* **The `S` of a font without it**: Droid Sans Fallback has no Latin
  letter and Font Awesome only a space and a few Latin-1 symbols, so
  Batocera draws a theme font's missing Latin letters from **Pyeojin
  Gothic** (its Latin comes from Inter). The text layout places every
  line from the `S` glyph's bearing, so with a Batocera theme the `S`,
  and the line, are Pyeojin Gothic's (`pyeojin-latin.ttf`), with a
  RetroPie theme DejaVu Sans' as before. A font without a space takes
  Font Awesome's.
* **Batocera quirk kept**: Droid Sans Fallback is skipped for Korean
  code points ("this font has a bug when handling Korean characters":
  index 2 of the chain with `Utils::String::isKorean`, ㄱ to ㅣ and 가 to
  힣)[^batocera-string-util]. Its three parts here carry the skip
  (`FallbackFont::skip_korean`), so Korean comes from Pyeojin Gothic.
  The skip is narrower than Hangul: Droid Sans Fallback still serves the
  Hangul Jamo (U+1100) and the other compatibility letters (U+3164 to
  U+318E), as in Batocera.
* **Same glyphs, same metrics**: the subsets keep outlines, advances and
  hinting. Pyeojin Gothic has no hinting: FreeType's auto-hinter hints it
  from reference characters of each script (`afblue.dat`'s blue
  strings, the standard characters, the digits)[^freetype-autofit], and
  a glyph's script is the first of the code points sharing it, so the
  Pyeojin subsets keep those characters and every code point sharing a
  kept glyph (`autohint_closure`; they are reachable only through the
  part that serves them). `gen-fonts.py --verify` renders every glyph of
  every subset, at 9 sizes from 9 to 64 pixels, with
  `FT_Load_Char(FT_LOAD_RENDER)` from the subset and from Batocera's
  file: no difference in bitmap or metrics, with a FreeType 2.13.2 built
  without HarfBuzz, as MiSTerStation's and as Batocera's (Buildroot
  builds FreeType `--without-harfbuzz`[^buildroot-freetype]). (A
  FreeType with HarfBuzz, such
  as freetype-py's wheel, also reads the layout tables the subsets drop,
  and hints a few digits and superscripts differently.)
* **Lazy**: each part is opened only for the code points it can serve
  (its ranges, a superset of its file's: Batocera opens every face up to
  the one having the glyph). The ASCII text of a font with all of ASCII
  opens nothing; Alekfull-ARTFLIX's players icon opens
  `pyeojin-latin.ttf` (23 KB, read once) and nothing else.
  `pyeojin-hangul.ttf` is mapped (over 512 KB), only for Korean text.
* **Deviation (size)**: Droid Sans Fallback's 20,610 rare ideographs
  beyond `cjk.ttf` (3 MB) are not bundled: they come from the system's
  Droid Sans Fallback where it exists (the same file in that Debian package), else
  show the missing glyph, as with ES's chain on MiSTer Linux. The UI's
  icons all exist in Font Awesome 4.3; `icons.ttf` ends the chain for
  any later one (code points Batocera would draw as missing).
* **Result** (theme sweep, Alekfull-ARTFLIX, a `batocera` theme through
  its `subset` includes, PC, 1280x720): the players icon (`players.ttf`
  at 23 px, whose `S` is now Pyeojin Gothic's: bearing 16, advance 14,
  against DejaVu Sans' 17 and 15) lands at (833, 641)-(856, 664) on the
  basic and detailed lists, where the PC drew it with DejaVu Sans' `S`;
  with `/usr/share/fonts/truetype` hidden (a mount namespace) every
  screen is identical (Batocera's chain reads no system font), so the
  DE10-Nano draws it there too (the board's frame before `latin.ttf` had
  it at y 633). Batocera's ES places a line from the `S` glyph as ES
  does (`buildTextCache`)[^batocera-font-43] and renders the same
  Pyeojin Gothic glyph, so this is where Batocera draws it, as far as
  its FreeType hints Pyeojin Gothic as MiSTerStation's does (not compared
  with a Batocera build: this machine lacks `libsdl2-mixer-dev` to build
  it).
* **Costs**: 2,412,988 bytes on the storage (not in the binary). RAM and
  CPU: nothing with a RetroPie theme outside Batocera; with a Batocera
  theme, only the parts a text needs, once (shared by every font size).
  One flag read per `Font::get` (the environment was already read there).
* **Tests**: `batocera_chain_order` (order, the Korean skip, the system
  Droid's place), `batocera_chain_ranges_cover_the_files` (every code
  point of every part reachable), `batocera_chain_draws_batocera_glyphs`
  (which part serves `S`, space, `©`, kana, Hangul, Arabic, Hebrew...,
  the faces opened, the `S`'s metrics equal to Pyeojin Gothic's),
  `es_chain_draws_the_s_from_dejavu_sans`,
  `the_chain_follows_the_theme_format` (fonts per chain, the installation),
  `default_fonts_follow_the_fallback_chain` (window),
  `the_ui_theme_format_picks_the_fallback_fonts` (view controller),
  `korean_code_points` (`string_util::is_korean`).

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
[locale notes](batocera-locale.md)[^locale].

## Logo images

ES's logo images are replaced by MiSTerStation's (the owner's decision,
[decisions](../research/decisions.md)), under ES's file names so ES's code
reads them unchanged:

| File | Shown by | Content |
|---|---|---|
| `resources/window_icon_256.png` | the SDL window icon (`setIcon`), the web API's `/favicon.png` | `assets/brand/misterstation.png`, the repository's 256x256 RGBA icon, copied as is |
| `resources/splash.svg` | the loading screen (60 % of the screen width, ES's layout), the default picture of Batocera's splash | the icon and the "MiSTerStation" title (white and orange, as `assets/brand/social-preview.svg` without its subtitle), transparent background, ES's 1280x720 viewBox |

* The brand assets (`assets/brand/`: the icon as SVG and PNG, a 64 px
  PNG, the social preview banner) are the project's own, under its MIT
  licence. The title of `splash.svg` is DejaVu Sans Bold 2.37, as glyph
  outlines (no font file is bundled; Bitstream Vera licence,
  `LICENSES/DejaVu.txt`).
* `splash.svg` is generated by `scripts/gen-splash.py` (Inkscape's
  `--export-text-to-path`, Debian `inkscape fonts-dejavu-core`) and only
  holds what nanosvg renders: shapes, paths and linear gradients. The
  icon is inlined with a transform (no nested `<svg>`), the parts its
  `crt` clip path cut (the first and last scanlines, the two side panels)
  are redrawn already clipped (no `clipPath`), the title is two paths (no
  `<text>`).
* nanosvg reads unitless `objectBoundingBox` gradient coordinates as user
  units (`y2="1"` is one pixel past the shape's origin, not its height):
  the icon's gradients, `0`/`1` in `misterstation.svg`, are written as
  percentages, which nanosvg scales to the shape. The raster matches
  Inkscape's rendering of the original icon within 2 levels.
* Cost: 7,761 bytes (ES's `splash.svg`: 19,024). `rasterize_svg`
  (callgrind, x86-64 release, per raster): 73.6 M instructions at
  1280x720 (ES's file: 74.3 M), 31.6 M at 768x432, the loading screen at
  1280x720 (31.2 M), 11.2 M at 384x216, the DE10-Nano's 640x360 (11.6 M):
  the same as ES's logo. The window icon is 12,029 bytes (ES's: 4,870),
  read once when the window opens.

## Deliberate differences

* **Textures reloaded after a game, visible first** (owner's decision of
  2026-12-15): ES's `TextureResource::reload` loads every non-dynamic
  texture again before the first frame after a game; here those read
  from a file are loaded when first drawn or on the loader thread after
  the first frame (see "Textures reloaded after a game"). The same
  pixels; the return from a core 0.3 s sooner on the DE10-Nano.
* **A decoded image becomes texels on the loader thread.** ES keeps
  `mDataRGBA` as RGBA bytes and `uploadAndBind` (the main thread, in the
  frame that first draws the image) converts them into the texture. Here
  `initFromRGBA` with the pixels (`init_from_rgba_vec`, the decode and
  the `OptimizeVRAM` / Batocera rescale paths) converts them at once
  into the renderer's `0xAARRGGBB` texels with their opacity
  (`RamPixels::Texels`, `renderer::ArgbTexels`), on the thread that
  decoded them, and `uploadAndBind` hands them to the texture without a
  copy (`renderer::create_texture_from`). The same texels and opacity
  as `Texture::new` (a test compares them, a short buffer padded with
  transparent texels as before); the same memory (4 bytes a texel
  either way). A GPU backend's reload (`reload_texels`) gets the RGBA
  bytes back. On the DE10-Nano, carbon-batocera's 1920 x 1080 system
  pictures took 40 to 75 ms of the main thread in the carousel step
  that first drew them.
* **A large decode is made resident in MiSTer's menu core ahead.** Not
  in ES: on a menu core whose rasterizer draws the motions, the loader
  thread hands each decode of a file kept whole (not reduced, not
  rescaled, not an SVG's raster: what a texture made from it is named
  by, `Texture::source`) of 1 MiB of texels or more, once it is held as
  texels, to the compositor (`texture_data::upload_ahead`,
  `mister::compositor::upload_ahead`), and the loader's thread, once its
  queue is empty, writes the decodes handed over into the core's memory
  while the core draws no frame (`write_ahead_jobs`), reading the texels
  a chunk at a time under the texture's lock (`AheadTexels`: nothing is
  copied in RAM, the decode is held only while a chunk of it is read; a
  decode made into a
  texture or released meanwhile is left there, the frame then writes
  what is left), and stops as soon as a load is queued (taken up again
  where it stopped). When the rasterizer first answers, the decodes
  held as texels then (decoded before that first motion) are handed over
  too, the most recently used first, and the loader woken
  (`TextureDataManager::upload_held_ahead`); the
  loader's idle wait writes the decodes handed over before it sleeps. The
  decodes, their order and the texels are unchanged; without that core,
  one atomic load per decode and per idle wait. The decode is named by
  the file as it was read (`ResourceData::stamp`: the open file's inode,
  size, modification and change times, from the `fstat` the read takes
  anyway; `renderer::decode_name`), so that a file written again is never
  taken for the one read before.
* **Canonical font paths remembered.** `Font::get` canonicalizes a path
  once (`canonical_font_path`, at most 64 paths) where ES does it on
  every call: a symlink in a font's path changed while the frontend runs
  is not seen until 64 other font paths were asked for. The result is
  ES's `getCanonicalPath` otherwise (see "Performance (wave 6)").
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
* **No RAM copy on a GPU.** With a GPU renderer (GL 2.1 / GLES 2, GL 1.4
  / GLES 1, Vulkan) the renderer texture of a file's image and the font
  atlases drop their texels from RAM once uploaded, where ES keeps
  `mDataRGBA` next to the GL texture; Batocera deletes it in
  `uploadAndBind`[^batocera-texture-data], and ES's atlases never had a
  RAM copy. See "GPU memory" below. The software renderer is unchanged:
  its RAM copy is the texture.
* **SVG rasterization off the lock.** ES holds the texture mutex during
  `nsvgRasterize`, stalling the main thread's `loadStatus()` polls. Here the
  rasterization runs unlocked and its result is dropped if `releaseRAM` ran
  meanwhile (a generation counter), which is what ES's locking achieved.
* **Loader start-up.** ES's `threadProc` waits on the condition variable
  without checking the queue and could miss a notification sent before its
  first wait; harmless with ES's manager built at program start, but this
  manager is created lazily right before its first load, so the wait loops
  only while the queue is empty[^es-texture-data-manager].
* **Recency list.** ES's `std::list` + iterator map becomes an intrusive
  doubly linked list over a slab of recycled nodes, looked up by texture id
  with a multiplicative hasher: moving a texture to the front (every
  `bind`) is `O(1)` and allocates nothing (the former stamp index
  allocated on every bind: 0.56 M allocations in the idle baseline run),
  and eviction walks the list from the back exactly like ES's reverse list
  walk. The slab and the lookup only grow when more textures are alive
  than ever before. The loader queue is a `VecDeque` with linear removal
  (short queue).
* **Resource SVG rasters shared (wave 6).** ES never shares SVG textures
  ("2 svgs might be rasterized at different sizes"), so every menu row,
  switch, slider, busy animation frame, help icon and grid placeholder
  reads, parses and rasterizes its SVG again, twice (at its native size
  when the texture is created, then at its display size after
  `rasterizeAt`)[^es-texture-resource]. A raster depends only on the file
  and the requested height, so the rasters of the built-in resource SVGs
  (`:/...`, which don't change while the program runs) are kept in a
  resident cache (`texture_data::svg_cache`) keyed by (path, height) and
  handed, shared, to every texture asking for the same raster: same
  pixels and sizes, no file read, no parse, no rasterization. Textures are
  still not deduplicated (ES's `sTextureMap` rule is kept), each one still
  uploads its own copy. Bounds: 512 KiB of pixels, rasters of at most 64
  KiB (a 128x128 icon), least recently used dropped first (the menu walk
  and the MiSTer screens keep about 236 KiB: each raster is made once). The
  cache counts in `MaxVRAM` (`getTotalMemUsage`); when the manager must
  make room it is dropped first, then ES's two eviction passes run on
  ES's total; it is dropped too by `unloadAll` (game launch). Theme and game SVGs are not cached (a
  theme may be edited and reloaded). It is shared with the loader thread
  (a mutex taken only around loads).
* **SVGs not rasterized at their own size (wave 6, phase B).** ES loads a
  new SVG texture at once, which rasterizes it at the SVG's own size
  (carbon's `controller.svg` is 598x350), only for `TextureResource` to
  read its width and height; nearly every image then calls `rasterizeAt`
  with its display size, which drops that raster unseen and makes
  another[^es-texture-resource]. An SVG loaded at its own size (no
  source size set yet) is now parsed and sized, not rasterized: its
  pixels are made when the texture is first uploaded (on the main
  thread, synchronously, so no frame shows it blank) or read back, from
  the parsed image kept until then, with the same sizes and pixels
  (`texture_data::RamPixels::PendingSvg`). Until then it counts as the
  raster ES holds (load status, `MaxVRAM` accounting), and a built-in
  resource raster small enough for the resident cache is still made at
  once and shared. A texture loaded by the loader thread and never
  resized is therefore rasterized on the main thread at its first draw
  instead of on the loader thread.
* **Textures keyed by the file, not by its spelling (wave 6).** ES keys
  `sTextureMap` by generic path, so a file named through different
  folders gets one texture per spelling. RetroPie carbon's system themes
  include the shared `carbon.xml` as `./../carbon.xml`, so its images
  are resolved as `.../carbon/<system>/../art/...`: one load of
  `carbon_fiber.png`, `centerfade.png` and `bottom.png` per system (96
  opens, reads and decodes with 30 systems)[^perf-baseline]. The map key
  drops the `folder/..` pairs whose folder is a real folder (not a
  symbolic link, so the key names the same file; the rule of the theme
  loader's file cache), each folder checked once with an `lstat` (one
  per system folder, cached for the program's life in a map bounded by
  those folders); any other path (a link or a missing folder before
  `..`, `.` or empty components, relative paths, `:/` resources) keys
  as before. The texture still loads from its first requester's path,
  as ES's would; SVGs are still never shared.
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
  bundled) are now opened once per path on first use and shared by every
  face and font size for the process lifetime (`SHARED_FONT_FILES`); the
  face cache itself keeps ES's semantics (opened lazily, cleared at the
  same points). The font's own file is still read per face as in ES,
  except for the bundled fonts (`:/...`, wave 6): they don't change while
  the program runs, so they are opened once and shared the same way
  (the menu walk read the light font 8 times). Theme fonts are read per
  face as in ES: a theme may sit on removable storage, where a mapping
  would fault once the device is gone.
  A shared file of at most 512 KB (every UI font: OpenSans Hebrew 32 KB
  each, `icons.ttf` 16 KB, `latin-greek-cyrillic.ttf` 66 KB, `arabic.ttf`
  25 KB, Ubuntu Condensed 254 KB, Rubik 130 KB) is read into memory, a
  larger one (the CJK and Hangul fallbacks, a system fallback font) is
  mapped (unsafe-code review, S12): a file truncated or rewritten in place
  under a mapping faults the next glyph load (`SIGBUS`), which a read
  file cannot. Cost: the UI fonts a session opens move from page cache to
  the heap, about 80 KB with ES's fonts (two OpenSans Hebrew files and
  the icons) and at most about 550 KB with every small font opened; the
  large fallbacks keep their page-cache cost.
  `getMemUsage` keeps counting each cached face's file size, as ES does.
* `renderTextCache` doesn't copy each vertex list per frame (ES's unused
  `auto vertexList = *it;`); no allocation happens while rendering text.
* `MameNames` parses with the pugixml port (`core::utils::pugixml`): same
  accepted documents, multi-root files and error descriptions as ES.
* Format detection: TGA, which has no magic number, is recognized from its
  header like FreeImage's validator. 16-bit PNG channels are reduced by
  rounding (`image`) where FreeImage truncates (`>> 8`).

## Performance (wave 6)

Hot spots #4 (texture cache part), #6 and #8 of the performance
baseline[^perf-baseline], measured with `scripts/profile-screens.sh`
(labels `E-before` / `E-after`, x86-64 PC under load: counts are exact,
times are not; DE10-Nano estimates at 600 M instructions per second).

| Change | Scenario | Before | After | DE10-Nano estimate |
|---|---|---|---|---|
| Resource SVG rasters shared | `menu` (main menu walk) | 542 file opens, 661 stats, 5.07 MB read; `option_arrow.svg` opened 213 times, `off.svg` 113, `arrow.svg` 71, `on.svg` 42 | 96 opens, 215 stats, 4.42 MB read; each SVG opened once or twice (native size, then display size, the first time) | texture loads 0.15-6.0 M instructions per menu opening -> about 10 k (first-time rasters aside): 27.6 M -> 2.7 M over the walk, 3-10 ms and 10-60 SD card reads saved per menu opening |
| Resource SVG rasters shared | `mister-menus` | 317 opens, 413 stats; `option_arrow.svg` 114 opens, `arrow.svg` 81, `busy_*.svg` 13-16 each | 78 opens, 174 stats; `option_arrow.svg` 2, `busy_*.svg` 7 at most (one raster per busy indicator size met) | same per screen |
| Resource SVG rasters shared | `gamelist-grid` | `star_filled.svg` and `star_unfilled.svg` opened 10 times each | 2 each | the rating stars of every view built from one raster |
| Resource SVG rasters shared | all | - | `MaxVRAM` accounting +236 KiB in these walks (the resident rasters, 512 KiB at most); real texels and RSS unchanged | bounded RAM cost: 512 KiB at most |
| Allocation-free recency list | `menu` / `menu-idle` | LRU + bind 813 instructions per loop, 98.9 allocations per loop | 182 instructions, 97.0 allocations | about 1 us and 2 allocations per frame |
| Allocation-free recency list | `gamelist-grid` / `list-idle` | 2,123 instructions per loop, 114 allocations | 462 instructions, 109 allocations | about 3 us and 5 allocations per frame |
| SVGs not rasterized at their own size (phase B) | `huge-startup` (30 systems, 640x360, callgrind to the first frame) | 2,657.6 M instructions, 1,425.5 M on the main thread (`SystemView::populate` 1,125.6 M, `rasterize_svg` 1,145.4 M in all); 234 opens | 1,781.0 M, 550.0 M on the main thread (`SystemView::populate` 242.7 M); 231 opens; 44 screenshots of 11 scenarios pixel-identical, logs identical | about 1.45 s of CPU and of the serial path to the first frame with 30 systems; about 60 transient 0.8 MB rasters no longer allocated |
| Bundled font files mapped | `menu` | light font read 8 times (32 KB each) | mapped once | a few file reads per menu |
| Glyph map hashed with `FxHasher` (2026-11-16 performance review, PERF-9) | `system-scroll` hold (callgrind) | glyph lookup about 152 instructions (SipHash about 91 of them) | about 57 instructions, hash included | 95 fewer instructions per character of each text built (the 11-09 profile found 2 % of the menu openings' frames in that hash) |

Rendered frames are unchanged: every harness screenshot of the five
scenarios matches the same step of a run before the change, except for
live data (Wi-Fi signal, uptime, free space, clock) and for transient
fades caught mid-way (screenshots of two runs of the same build differ
the same way).

Texture loading (wave 6, WP1), measured the same way (labels
`WP1-before` / `WP1-after`, `WP1-before-odd` / `WP1-after-odd` with
`--media-size 640x479`):

| Change | Scenario | Before | After | DE10-Nano estimate |
|---|---|---|---|---|
| Textures keyed by the file | `large-startup` (30 systems, RetroPie carbon) | theme files: 230 opens, 230 fstats, 425 reads, 156 stats, 1.82 MB read; `carbon_fiber.png`, `centerfade.png`, `bottom.png` opened 32 times each | 137 opens, 137 fstats, 239 reads, 187 stats (one `lstat` per system folder, once), 1.79 MB; each opened once; textures 6.2 -> 5.9 MB | 93 fewer opens and decodes, about 340 fewer system calls: 10-20 ms of start-up on a cold SD card, 260 KB of textures |
| Textures keyed by the file | `startup` (fixture, 4 system themes) | theme files: 38 opens, 68 reads | 29 opens, 49 reads | a few ms |
| `OptimizeVRAM` for odd sizes | `gamelist-grid`, 640x479 media | textures (`getTotalMemUsage`) 87.6 MB, texels 89.7 MB; RSS peak 123 MB, heap peak 105 MB | 25.0 MB, 27.0 MB; 60 MB, 45 MB | about 63 MB of RAM in a grid of real box art (same gain as even sizes now), fewer reloads under `MaxVRAM` |
| Expired `sTextureMap` entries dropped | long scrolls | one entry (the path and a weak pointer, about 100 bytes) per file ever shown | at most about twice the live textures | about 1 MB less after 10,000 images met, amortized cost of a few instructions per texture |

Rendered frames: with `OptimizeVRAM` on and off, the same build draws
identical grid screens of the 640x479 home (three key sequences,
deterministic screenshots); the harness's own `list.png` steps differ
between runs because the held keys scroll by a timing-dependent number
of rows. Between the builds, the grid tiles differ by one column of
pixels on some tiles: that was the `rasterizeAt` fix, whose
result depended on the order in which the tile and the hidden
`md_image` sharing its texture were sized (the same build, before,
drew the tiles differently from run to run); with the fix, runs were
identical. The fix was withdrawn on 2026-11-08 (ES quirk kept, see
"Preserved quirks").

Font paths (wave 6, labels `leftovers-before` / `leftovers-after`):
`Font::get` canonicalized its path on every call, one `lstat` per path
component, and a theme's texts and every menu row ask for their font
again and again. `font::canonical_font_path` keeps the canonical path of
each path it was given, at most 64 paths (the cache starts over when
full; a theme names a handful of font files): a few KB.

| Change | Scenario | Before | After | DE10-Nano estimate |
|---|---|---|---|---|
| Canonical font paths kept | `menus-batocera` (carbon, batocera dialect) | 71,937 `lstat` / `statx` calls; `Cabin-Regular.ttf` itself stat'ed 422 times | 69,592 (-2,345: about 150 canonicalizations of a 16-component path); 347 | with `/media/fat/...` paths (about 6 components), about 900 fewer `lstat` calls over the scenario: 2-4 ms of system calls |

The rest of the theme's `lstat` traffic in that scenario comes from the
Batocera theme path resolution (`theme_data::batocera`, `~/` and `./`
paths canonicalized per property), not from fonts. With RetroPie themes
the menus use the bundled `:/` fonts, which were never canonicalized.

Looked at and left as is:

* **`OptimizeVRAM` with the harness's 320x240 images.** They are drawn at
  about 168x126 in the grid (selected: 211x158): a footprint below 2, so
  nothing can be reduced without changing pixels; the 21 MB of textures
  there are the 14 tiles of each of the 5 grid views kept alive by the
  view controller, as in ES. With real-sized media it applies (next
  section).
* **Font atlases.** ES makes each atlas 2048x512 (1 MiB of alpha) per
  font size, filled top-down. Its zeroed pages are only committed when
  glyph rows reach them (a `calloc` of a fresh mapping) with the
  software renderer, but the whole texture is allocated on the GPU and
  counted by the heap. Since wave 6 phase B an atlas starts 64 rows high
  and doubles, up to ES's 512, when a glyph is placed below its rows
  (`FontTexture::height`, `FontInner::grow_atlas`): the glyphs are still
  placed where ES places them (`findEmpty` runs on ES's 2048x512), the
  texture is made again at the new height with its glyphs rendered into
  it again, and the texture coordinates, relative to the real height,
  are scaled exactly (powers of two): the glyphs' at once, the text
  caches' at their next draw (`VertexList::follow_atlas`), so the texels
  sampled, and the pixels, are ES's. One row more than the glyphs is
  kept, blank, for a filtered sample of the last glyph row, as ES's
  atlas has it. ES's 4-bytes-per-texel accounting (`getMemUsage`) keeps
  counting 2048x512.
  Port bug fixed (2026-11-14): when a new glyph made its atlas grow, the
  glyphs rendered again went through the same FreeType face, whose glyph
  slot the new glyph's bitmap pointer pointed into: the new glyph was
  uploaded with the bitmap of the last glyph rendered again (any glyph:
  the order is the glyph map's), at the new glyph's size. At 1920x1080
  the carousel's text logos drew their "a" as a "7", or as a sheared copy
  of a glyph of another width (the glyphs of large fonts reach the
  second row, below the first 64, at once). Since 2026-11-18 the new
  glyph is uploaded first and the atlas's other glyphs rendered into it
  again afterwards (`FontInner::get_glyph`): FreeType's bitmap is a
  borrow of its face (`font::ft`, the font code's only `unsafe`), which
  the compiler keeps from outliving the next load. One `FT_Load_Char`
  fewer per growth than the earlier fix, which rendered the glyph again;
  `a_glyph_growing_its_atlas_keeps_its_bitmap` checks every atlas
  against its glyphs rendered from scratch after each new glyph.
* **Texture decoding off the main thread (Batocera report B13).** The
  RGBA -> `0xAARRGGBB` conversion at upload costs under 0.4 M
  instructions in the grid's busiest phase: not worth the change.

## GPU memory (wave 6, `gpumem`)

On the Batocera cabinet (Raspberry Pi 4, GLES, NeoGeo theme, 16,103
games, `MaxVRAM` 216), MiSTerStation's private memory was about 65 MB
above Batocera ES 43.1's. A `renderer::Texture` kept its texels in RAM
after a GPU backend had uploaded them: every image drawn and every font
atlas existed twice, once in the heap and once in the GPU's memory
(35 MB of texels in the heap on the cabinet). ES keeps `mDataRGBA` next
to the GL texture too, but Batocera deletes it in `uploadAndBind`, and
ES's font atlases never had a RAM copy (`updateTexture` of each glyph).

What changed (GPU renderers only):

* `Texture::set_release_after_upload` / `release_after_upload_with`: the
  owner allows a GPU backend to drop the RAM copy once it holds every
  texel. The GL 2.1 / GLES 2, GL 1.4 / GLES 1 and Vulkan backends call
  `Texture::on_uploaded` after a whole upload; the software renderer
  never does.
* Allowed for the textures their owner rebuilds after an unload
  (`Window::deinit` before a game): a file's image
  (`TextureData::upload_and_bind`, the file is read again on reload) and
  the font atlases (`FontTexture::init_texture`, the glyphs are rendered
  again by `rebuildTextures`). Textures given in memory
  (`initFromPixels`, `initFromMemory`, animation frames, video frames),
  the manager's blank texture, baked effects, glows and captured frames
  keep their RAM copy: they can't be rebuilt.
* Updates of a released texture (glyphs added to an atlas) are kept as
  packed rectangles (`Texture::take_pending`) until the backend uploads
  them, one `glTexSubImage2D` each as ES's `updateTexture`; an update
  covering an earlier one replaces it.
* CPU readers get the texels back from the texture's restorer
  (`Texture::ensure_texels`): the file read and decoded again
  (`TextureDataShared::reload_texels`, same size and `OptimizeVRAM`
  reduction or nothing), or the atlas's glyphs rendered again
  (`FontInner::atlas_texels`, the faces opened for it closed again).
  The readers are the offscreen rasterizer (`software::rasterize`, text
  glows and reflections; `rasterize_area`, the `menuShader` of batocera
  themes) and baked effects (`TextureData::texture_with_texels`). The
  texels then stay in RAM: a font drawn with a glow keeps its atlases
  (a glow is computed for every new text), and the images under the
  first frame of a `menuShader` keep theirs (each one read again once).
  A texture that is baked from when it is first bound is never
  released.
* Accounting: `Texture::mem_usage` (`getVRAMUsage`, `MaxVRAM`,
  `Font::getMemUsage`) still counts the GPU's copy, as ES counts
  `mTextureID`; `Texture::total_mem_usage` (the harness's `texel_bytes`)
  counts the texels held in RAM, pending updates included.

Measured with the harness, GL build (`MS_FEATURES=sdl,gl`, `--video sdl
--renderer gl`, Xvfb and llvmpipe), `--set MaxVRAM=216`, labels
`gpumem-gl-before` / `gpumem-gl-after`, figures at the end of each run:

| Scenario | Metric | Before | After |
|---|---|---|---|
| `gamelist-grid-batocera` | live heap | 74.4 MB | 30.7 MB |
| | texels in RAM | 63.2 MB | 19.4 MB |
| | RSS (`VmRSS`) | 261.1 MB | 227.3 MB |
| | `getTotalMemUsage` / font VRAM | 47.3 / 75.5 MB | 47.3 / 75.5 MB |
| `large-startup-batocera` | live heap | 51.5 MB | 40.7 MB |
| | texels in RAM | 21.7 MB | 11.0 MB |
| | RSS | 228.7 MB | 218.5 MB |
| | `getTotalMemUsage` / font VRAM | 14.4 / 50.3 MB | 14.4 / 50.3 MB |

Under llvmpipe the GL textures themselves are in the process's memory,
which is why RSS falls less than the heap; on a Raspberry Pi they are
in the GPU driver's buffers (CMA), outside the private memory. What
stays in RAM there: carbon's glowing texts (their fonts' atlases are
read back for each glow), the glow and reflection layers, the SVG
rasters of the resident cache and the textures given in memory.
Screenshots of both scenarios are identical before and after (the grid's
`list.png` steps by a timing-dependent number of rows, as between two
runs of the same build). CPU: one decode per image the first time a CPU
reader needs a released one, one rendering of an atlas's glyphs the
first time a glow uses it; nothing per frame. The software renderer is
unchanged: same texels, heap and screenshots (`gpumem-sw-before` /
`gpumem-sw-after`).

Looked at and left as is:

* **Images loaded but never drawn.** ES loads every image when its
  component is created (`TextureResource::get(..., block = true)`), and
  keeps up to `MaxVRAM` of them in RAM; Batocera, with its "ASYNC IMAGE
  LOADING" (`AsyncImages`, on by default), only records the path and
  loads a dynamic image when it is first drawn[^batocera-texture-resource].
  On the cabinet the accounting is 224 MB while about 25 MB of images
  were drawn: up to about 190 MB of decoded images that Batocera would
  not have loaded. Since wired (owner's decision), see "Asynchronous
  image loading" below.
* **Font atlas sizes.** ES's atlases are 2048x512 for every font size;
  Batocera sizes them by the font size (one row of glyphs,
  `min(2048, size * 64)` wide)[^batocera-font-43]. With the RAM copy gone
  this is GPU memory only; a smaller atlas would change texture
  coordinates and their rounding (software renderer included), so ES's
  size is kept.

## `OptimizeVRAM` (Batocera B6)

Batocera's "OPTIMIZE IMAGES VRAM USE" (`OptimizeVRAM`, on by default)
decodes a bitmap at the size it is drawn at, not at its own
size[^batocera]. ES keeps every image whole: scraped media of 640-1000
px shown at 150-250 px in a grid takes 4-16 times the memory it needs.
Here it is done so that the software renderer draws the same pixels.

* **Why it is exact.** The software renderer minifies from box-filtered
  half-size mip levels (`renderer::Texture::mip_for`): a draw `f`
  texels per screen pixel wide samples level `floor(log2(f))`, built by
  repeated 2x2 averages (premultiplied alpha). A bitmap kept as level `k`
  of that chain (`texture_data::reduce`, the same arithmetic on the RGBA
  bytes, proven equal by a test) has the same later levels, so every draw
  at least `2^k` times smaller samples the same texels. When both sides
  are multiples of `2^k`, the renderer's footprint of the reduced texture
  (computed from its own size) is exactly the whole one's divided by
  `2^k` (a power of two scales a float exactly), and the level is taken
  from the float's exponent rather than `log2().floor()`, so it picks
  level `l - k` of its chain, the texels of level `l`. Other sizes are
  kept whole: with a truncated side, the footprint differs near the level
  thresholds. Wave 6 (WP1) lifts that limit: the renderer texture is
  told the image's size and the steps
  (`renderer::Texture::set_reduction`), the software renderer computes a
  draw's footprint from the image's size (`software::rect`, `triangle`)
  and `mip_for` returns level `l - k` of the reduced chain where the
  whole image takes level `l`. Each step of both chains halves a side
  rounding down (an odd side drops its last row or column, a side of 1
  stays 1: `reduce::reduced_side`), so sides of any parity are reduced
  and drawn bit for bit (much real box art has an odd height: a 640x479
  image drawn in a grid tile was kept whole before). No step goes past
  the chain's 1x1 end.
* **Draw bounds.** `TextureResource::get_bounded` takes the largest box
  the requester draws the image in; the texture data keeps the union of
  all its requesters' boxes and reduces by the steps that box allows
  (footprint at least `2^k` with a 1/1024 margin; 12 steps and sides
  under 8192 at most, the renderer's chain). `ImageComponent` passes its
  target box plus one pixel of vertex rounding (`setMaxSize`, `setResize`,
  one axis set: that axis only); a natural-size image, `setMinSize`
  (cropped) and tiled images, and Batocera images with baked effects
  (saturation, round corners, shaders, baked from the texels) ask for the
  whole image. `GridTileComponent` passes the larger of the default and
  selected tile sizes minus their paddings, so the selection zoom, which
  resizes the image every frame, never reloads it. A requester's bound
  sizes a texture it creates; an existing texture is told at the
  requester's next draw, so images that are never drawn (the grid view's
  hidden `md_image` and `md_video` snapshot, the detailed view's hidden
  thumbnail, all sharing the selected game's texture) don't make it
  reload.
* **Drawn larger later.** Before each draw, `ImageComponent` compares its
  size under the current transform with its bound (a few float operations
  per image; nothing when the image is whole). A transform scaling it
  beyond (Batocera's `scale` and storyboards) widens the bound and a
  rotated one (drawn as triangles, which sample the base level) asks for
  the whole image: the pixels are reloaded at once, blocking, before the
  draw. A larger request from another requester does the same. Bounds
  only grow, so a texture is reloaded at most once per step it loses (two
  for 640x480 media in a grid). Sizes, source sizes and layout never
  change: only the stored texels shrink.
* **Where.** The software renderer only, with the screen unrotated (a
  90/270 degree `ScreenRotate` draws everything as triangles).
  GL, GLES and Vulkan sample the base level (ES's `GL_LINEAR`, no
  mipmaps), so a reduced texture would be drawn differently: images stay
  whole there, whatever the setting. With a `batocera` theme or on a
  Batocera installation, Batocera's own rescale replaces these steps, on
  every renderer (see "Batocera's load-time rescale"). The menu switch (OTHER SETTINGS >
  "OPTIMIZE IMAGES VRAM USE") is only shown with the software renderer
  (wave 6, WP1), where it does something. Carbon's own images are SVGs rasterized at their
  drawn size or small tiled PNGs: nothing to reduce; PNG logos and 4K
  backgrounds of other themes are reduced when drawn at half size or less.
  Video snapshots and marquees are `ImageComponent`s sized by the theme:
  reduced like game images.
* **`MaxVRAM`.** A texture's memory is the bytes really held: the reduced
  texels plus the mip levels the software renderer built (ES counts
  `width * height * 4`; the levels, up to a third more, were not counted).
  `Texture::mem_usage` counts them too, and `getQueueSize` and
  `getTotalTextureSize` count the reduced size.
* **Renderer fix on the way.** `mip_for` returned the deepest level built
  so far instead of the wanted one, so an image drawn small once was then
  drawn blurred at larger sizes (and a reduced texture, which never built
  the finer levels, would have differed). It returns the wanted level
  now; frames where no image was drawn smaller first are unchanged.
* **Cost.** The reduction runs where the image is decoded (the loader
  thread for asynchronous loads), from the decoded pixels: the levels it
  computes are the ones the renderer built at draw time before, so the
  work moves from drawing to loading, without divisions (the Cortex-A9
  has no divide instruction; the renderer's `downsample` does three per
  texel): opaque texels are averaged two channels at a time with a shift
  (exact: `sum(c * 255) / 1020 = sum(c) / 4`), the others divide through
  a table of reciprocals (4 KiB, exact for every sum, tested
  exhaustively). A grown request costs one more decode. RAM: none (the
  decoded image is freed right after).

Measured with `scripts/profile-screens.sh --media-size 640x480` (labels
`E8-before` on main, `E8-after`; x86-64 PC under load: counts are exact,
times are not; DE10-Nano estimates at 600 M instructions per second):

| Scenario | Metric | Before | After | DE10-Nano estimate |
|---|---|---|---|---|
| `gamelist-grid` | textures (`getTotalMemUsage`) | 75.5 MB | 23.3 MB (mip levels now counted) | 52 MB less of the 500 MB shared with Main_MiSTer |
| `gamelist-grid` | RSS peak / heap peak | 121 MB / 106 MB | 60 MB / 45 MB | same |
| `gamelist-grid` | per decoded game image: decode, mip levels (load or draw time), upload | 10.0 M + 7.2 M (draw time, with divisions) + 2.5 M = 19.7 M instructions | 10.0 M + 4.6 M (load time) + 0.2 M + 1.0 M = 15.8 M | about 7 ms less per image on x86 counts; more on the A9, where each of the renderer's divisions is a library call |
| `gamelist-grid`, `MaxVRAM` 24 | game image reloads after an eviction | 77 (254 opens for 156 images, plus 21 tile re-requests) | none (210 opens for 188 images: the 22 re-requests only) | one decode (10-20 ms) saved per avoided reload while scrolling |
| `gamelist-grid`, `MaxVRAM` 24 | RSS peak | 83 MB | 60 MB | |
| `gamelist-detailed` | everything | carbon draws `md_image` at 384x288: a footprint below 2, nothing reduced | unchanged (no reload, 17 opens for 17 images) | |
| `system-scroll` | everything | carbon's logos are SVGs rasterized at their size, its backgrounds small tiled PNGs | unchanged | |

Rendered frames: the harness screenshots of the game lists (`list.png`)
are identical before and after, and with the option on and off (same
build); the `final.png` differences (a few hundred pixels of the system
view's info bar) are a fade caught mid-way, as between two runs of the
same build.

## Batocera's load-time rescale

With a `batocera` theme, and on a Batocera installation with every theme
(owner's rule; `texture_resource::batocera_loading`), bitmaps load as
Batocera's `TextureData::initImageFromMemory` and
`ImageIO::loadFromMemoryRGBA32` load them[^batocera-texture-data][^batocera-imageio-43],
in place of the 2x steps above; RetroPie themes elsewhere are unchanged.

* **What.** A bitmap larger than its bound either way is rescaled when
  it is decoded (the loader thread for asynchronous loads): the bound is
  the screen, or the texture's `mMaxSize` when it is smaller both ways;
  the size is `adjustPictureSize` (fitted, truncated; covering for a
  `minSize` image), fitted into the screen again. Without `OptimizeVRAM`
  only images larger than the screen are rescaled. The texture's size is
  then the rescaled one, its source size the image's: layout is
  unchanged, the renderer samples fewer texels. Every renderer (Batocera
  does it on its GL ones too); SVGs keep their rasterization.
* **The filter.** `image_io::rescale_box` is FreeImage 3.18's
  `FreeImage_Rescale(..., FILTER_BOX)`[^freeimage]: weight tables of a box
  half a texel wide scaled by the factor, normalized, trailing zeros
  dropped; horizontal pass then vertical when the width shrinks (else the
  reverse), each pass rounded to bytes, straight alpha, on FreeImage's
  bottom-up rows (the textures' order here). Checked against
  `libfreeimage` 3.18 on 60 random 32-bit bitmaps (up to 400x400, and
  1920x1080 to 1280x720), magnified ones included: identical bytes; two
  of them are the unit test's goldens.
* **`mMaxSize`** (`OptimizeVRAM`, on by default): what the requesters
  tell (`DrawBound::Max`): `ImageComponent`'s `getMaxSizeInfo` (its target
  size, else its size, minus its padding, fitted into the screen, more
  than 32 pixels both ways; the grid tiles' selected size, as Batocera's
  tiles pass it). Before the first load the last requester's size is
  kept; afterwards a size giving the image more pixels either way
  replaces it and, when the loaded pixels are smaller than it allows
  (`isMaxSizeValid`), they are loaded again at once (Batocera's
  `setMaxSize`). Drawing an image scaled by a transform doesn't reload it
  (as Batocera).
* **Pixels.** Against a local build of Batocera 2c29a330e on the NeoGeo
  theme at 1280x720 (software renderer, ImageMagick AE with 2 % fuzz,
  before -> after): system view carousel logo 1,610 -> 0, help panel
  1,061 -> 7, "select a system" 1,048 -> 334, header 1,339 -> 1,339 (its
  art is not rescaled: sub-pixel columns); game list help panel
  1,478 -> 429, header, list, stars unchanged at 0 to 2.
* **Memory** (`scripts/profile-screens.sh --tool stats`, labels
  `box-before2` / `box-after2`, the software renderer):

| Scenario | Metric | Before (2x steps) | After |
|---|---|---|---|
| `gamelist-grid-batocera` | textures (`getTotalMemUsage`) | 41.3 MB | 27.3 MB |
| `gamelist-grid-batocera` | texels if all loaded (`getTotalTextureSize`) | 58.8 MB | 44.8 MB |
| `gamelist-grid-batocera` | RSS peak / heap peak | 92.0 MB / 78.6 MB | 74.0 MB / 64.6 MB |
| `large-startup-batocera` | textures / texels | 12.0 MB / 21.2 MB | 7.5 MB / 16.7 MB |
| `large-startup-batocera` | RSS peak / heap peak | 96.9-98.8 MB / 67.2 MB | 100.8-101.3 MB / 68.2 MB |

  The start-up heap peak is the gamelists' parsing; the 1 MB more there
  is a large background decoded, rescaled through a temporary image and
  stored at once (decoded image, intermediate pass and result: for a
  1920x1080 PNG fitted into 1280x720, 8.3 + 5.5 + 3.7 MB, freed right
  after). With the GL renderers the saving is larger (the 2x steps don't
  apply there).
* **Cost.** Per rescaled image: two passes of `f64` multiply-adds, about
  `(dst_w x src_h + dst_w x dst_h) x taps x 4` (a 640x480 snap to a
  186x140 tile: about 1.5 M, a few milliseconds on the Cortex-A9 with
  VFP; a 1920x1080 background to 1280x720: about 18 M, around 100 ms,
  once per load, on the loader thread for asynchronous loads), two weight
  tables and the intermediate image allocated per load. The rescaled
  texture is smaller to upload and to sample. A larger requester costs
  one more decode. Nothing for RetroPie themes outside a Batocera
  installation.
* **Deviations.** SVGs are rasterized as before (Batocera's `OptimizeVRAM`
  also sizes their rasterization). Batocera's `rasterizeAt` reload of a
  bitmap whose component grew is the requester's next draw here (its
  `MaxSizeInfo` told then).

Tests: `image_io` (`box_rescale_is_freeimage_s`,
`picture_sizes_fit_or_cover`,
`batocera_rescales_bitmaps_larger_than_drawn_or_than_the_screen`),
`image_component` (`batocera_loading_rescales_bitmaps_as_batocera`: the
texels, growth, cover, the screen bound without `OptimizeVRAM`, ES's
rendering, a Batocera installation).

## Deferred images (the system view's assets)

Owner's decision of 2026-12-14 (see the
[start-up study](../research/startup-large-library.md), "Owner's
decisions of 2026-12-14"): the system view's carousel logos and image
extras are not read when the view is built. Not in ES, which reads
them all (the logos are non-dynamic textures, loaded at once); not
Batocera's `AsyncImages` either, which draws nothing until an image is
loaded. Here an image is never drawn before it is loaded as ES would have
loaded it, so what shows is ES's, pixel for pixel; only when it is loaded
changes.

* **The texture.** `TextureResource::get_deferred(path, tile, dynamic,
  bound, share)` makes the texture an image asks for without reading
  anything, dynamic (managed by `TextureDataManager`) or not (its own
  data, as ES's non-dynamic textures). A deferred texture is loaded only
  by its image: `load_now` (at once, a dynamic one through
  `TextureDataManager::load(block)`, room made under `MaxVRAM`) or
  `load_in_background` (queued at the front of ES's `TextureLoader`
  thread; the manager's `queue` for a non-dynamic one, which makes no
  room, as ES never evicts those). While deferred, `rasterizeAt` does not
  load it and `reload` (after a game) leaves it alone; `unload` (a game
  launched) takes it out of the loader's queue so that nothing loads
  while a core runs (its image queues it again). Once its image is
  loaded, `end_deferral` makes it ES's texture. A texture found in
  `sTextureMap` already loaded is shared as usual; a deferred texture
  found by a request of ES's (another image) is loaded for it at once.
* **The image.** `ImageComponent::set_deferred` before the file is set:
  the image keeps its path and no size. `load_deferred_now` does what
  ES's `setImage` does, in ES's order: the texture read (an SVG parsed
  at its own size, a bitmap decoded), the image laid out (`resize`, which
  asks for the SVG's raster at the size laid out), then a non-dynamic
  texture loaded (the raster made); a dynamic one is then left to ES's
  own load at its first bind, as when ES sets its file. `render` calls it
  first: an image is never drawn deferred. `advance_deferred` does the
  same in steps on the loader thread: the texture queued, the image laid
  out on the main thread once the loader read it, the raster queued, done
  once loaded (each step waits for the loader, which wakes the main loop
  when it finishes a load: no polling). `hurry_deferred` puts the next
  step back at the front of the queue.
* **Cost.** Nothing per frame once the images are loaded (a flag test in
  `render`); while loading, one walk of the pending images per update.
  Memory as ES's once everything is loaded (the same textures);
  bounded by `MaxVRAM` as before for the dynamic ones.
* **Off the screen, or moving (owner's decision of 2026-12-15).** The
  game list views defer their images too (see the
  [views notes](app-views.md), "Game list images loaded visible first").
  `render` of a deferred image first asks whether it can show:
  `renderer::may_show` (its area once laid out, or before the area of its
  target size, transformed, against the clip rectangle and the screen;
  true while a camera group records a page, which reaches past the
  screen, and for offscreen lists; unbounded along an axis the target
  size leaves free). One that cannot show is not drawn (it
  would put no pixel), nor one met while `set_deferred_loads_wait` is set
  (the view controller sets it while a view transition moves the camera,
  after the transition's first frame): the image is marked met, and each
  of its updates takes a step of `advance_deferred` on the loader thread
  until it is loaded. An image keeps deferring the files set before its
  first draw (`Deferral::Wanted` stays when a file set finds its texture
  loaded, or none): ES's later sets (a cursor move) are loaded at once,
  as ES's.

## Textures reloaded after a game (owner's decision of 2026-12-15)

ES's `Window::init` after a game calls `ResourceManager::reloadAll`, whose
`TextureResource::reload` loads every non-dynamic texture again (the
system view's carousel logos, each SVG rasterized again, the game lists'
non-dynamic images, the bundled icons) before the first frame; dynamic
textures are left to their first bind, as ES leaves them[^es-texture-resource].
Here `reload` loads at once only a texture without a file (its pixels
given in memory); one read from a file is marked `reload_pending` and
its key kept (`RELOADS`):

* **First frame.** `bind` loads a pending texture at once before it is
  drawn (out of the loader's queue first): the view returned to draws
  what it shows as ES's would, the same pixels (the size and source size
  did not change: `rasterizeAt` and the layouts saw them before the
  game). `rasterizeAt` and a new request of ES's load it at once as
  before. An `ImageComponent` whose texture is pending draws it only when
  it can show (`renderer::may_show`, and not while
  `set_deferred_loads_wait` is set), as a deferred image: during the
  return effect the view controller draws the system view too, off the
  screen, and its logos would otherwise all be loaded by their binds.
* **Background.** After the view controller's first frame since the
  return (`texture_resource::reloads_waiting`, one borrow per frame),
  `queue_reloads` puts the others on ES's `TextureLoader` thread, the
  first left for later loaded last (the queue takes the newest request
  first), then the system view puts its logos and extras at the front,
  the farthest from the selected system first (`SystemView::hurry_reloads`),
  so that those around the selected system load first. The loader wakes
  the main loop after each load and waits on its condition variable after
  the last: nothing runs once everything is loaded.
* **Another game before the end.** `unload` takes a pending texture out of
  the loader's queue and reports it (so the next `reload` leaves it for
  later again): nothing loads while a core runs.
* **Fonts.** Unchanged: `Font::reload` rebuilds the glyph textures of every
  font at once, as ES does.

Tests: `owned_textures_reload_when_bound_or_in_the_background` (the first
bound loaded at once, the others after the frame on the loader, a
pending one through a second game, the pixels those of before).

## Asynchronous image loading (`AsyncImages`, Batocera)

Batocera's ASYNC IMAGE LOADING (`AsyncImages`, on by default,
SYSTEM SETTINGS > FRONTEND DEVELOPER OPTIONS > OPTIMIZATIONS; here in
OTHER SETTINGS with Batocera's other developer rows) reads an image's
file when the image is first needed on screen instead of when it is
created. ES (and the port before) decodes every image at creation and
keeps up to `MaxVRAM` of them: the theme extras of every system's
system and game list views, all built at start-up, most never drawn.
On the owner's Batocera cabinet (Pi 4, NeoGeo theme, 16,103 games) the
texture accounting reached 224 MB, of which about 25 MB was ever drawn.

Batocera's behavior, from Batocera 43.1's
source[^batocera-texture-resource][^b43-image-component]:

* **Which images.** `TextureResource(path, tile, linear, dynamic,
  allowAsync = !forceLoad)` leaves a dynamic texture of a file unloaded
  (only `setScalable(isSVG)`), loads every other at once; internal
  resources (`:/`) are never dynamic. So every `ImageComponent(window,
  forceLoad = false, dynamic = true)` is asynchronous: the theme extras
  (`createExtraComponent(..., forceLoad = false)`), the game lists'
  `md_*` images and header, the video's snapshot (`AllImagesAsync`), the
  carousels' logos (Batocera 43's system view uses the generic
  `CarouselComponent`, `ImageComponent(window, false, true)`), the grid
  tiles' images. Not: the splash, menu icons and screensaver images
  (`forceLoad`), the image viewer, animated GIFs ("Disable async for
  animated gifs"), and the textures components get with `forceLoad`
  (help icons). With every theme: there is no theme check.
* **When loading starts.** The texture is queued for the loader threads
  (`TextureDataManager::get(STANDARD)`, a non-blocking `load`) at the
  first of: `setImage` while the image is shown, its `onShow` (its view
  shown), its first `render` (`bind()` of a texture not loaded), the
  system view's `activateExtras` (the selected system's extras and those
  of the 2 systems on each side, `preloadExtraNeighbours`) and its
  `populate` (every logo).
* **Meanwhile.** `render` returns before drawing anything, the image's
  children included; once loaded the image is laid out
  (`watchTextureLoading`, in `update` and `render`) and appears without
  fading. An image that does not fade (`autoFade` false, playlists)
  keeps drawing its previous image until the next one is loaded
  (`mLoadingTexture`). An image hidden before its texture loaded takes
  it out of the queue when no other image uses it (`onHide`,
  `cancelAsync`).
* **Memory.** The textures are dynamic: counted and evicted under
  `MaxVRAM` like any other (the eviction runs before each load), and
  `OptimizeVRAM`'s reduction applies when they load. Batocera runs
  `hardware_concurrency() / 2` loader threads, at least 2.

In the port (`ImageComponent::set_file_image`,
`TextureResource::get_on_draw`, `request_load`, `cancel_load`):

* The same images: `ImageComponent::new()` images given a file path
  (`setImage`, and `setImageAsync` while ES's `AsyncFileIO` is off), not
  `:/` resources, not forced, not `new_ex(_, false)`.
* The load is queued at the image's first draw (`render`, before the
  transform, which depends on the size). ES's views draw an image from
  the frame they are shown in: the game list being entered from the
  first frame of its transition, and ES's system view draws, clipped,
  the extras of the 2 systems on each side of the selected one (its
  texture loading buffers, `logoBuffersLeft` / `logoBuffersRight`, 5
  while scrolling fast). Those are the images Batocera's `onShow`
  queues, in the same frame.
* Batocera's system view (a `batocera` theme) draws only the selected
  system's extras (and the neighbour sliding in or out), so
  `preloadExtraNeighbours` is ported
  (`SystemView::preload_extra_neighbours`, `ImageComponent::preload_texture`,
  `TextureResource::preload`): each time the selected system's extras
  are shown, the textures of the image extras (and their themed
  children) of the systems at distances -2, 2, -1, 1 and 0 that are not
  in memory (never loaded, or evicted) are queued, the selected
  system's last so that they come first in the loader thread's queue and
  last in the eviction order. A preloaded image's first draw still
  requests its texture (Batocera's `bind()`), and an image hidden without
  having shown keeps its texture queued (Batocera's `onHide` cancels only
  the loads of an image that showed). Not in Batocera: the textures of
  the five systems first become the most recently used, then the loads
  are queued. The eviction runs before each load here (ES's
  `TextureDataManager::load`; Batocera's `cleanupVRAM` runs in
  `Window::update` and spares the images shown): without that first
  pass the first loads queued evicted the selected system's own
  textures, drawn up to a few seconds earlier and so among the oldest,
  which were loaded again right after. Batocera bugs fixed: its
  `ensureTexture` skipped the children of an image whose texture was
  loaded, and stopped at a child without a texture. The logos are
  decoded when the view is built (below), so they are not preloaded.
  Not in Batocera (performance): nothing is preloaded while the cursor
  moves fast (a held direction past the first scroll tier, the moves
  whose videos already wait), only once it settles (and at each step of
  slow moves, as before). Batocera queued the extras of the five systems
  around each system passed: a held scroll across N systems queued about
  N + 4 systems' images, mostly of systems already left when the loader
  decodes them (a 1080p PNG layer: 150-300 ms on the A9, several per
  system with themes like Animatics-DX; seconds of decoding per long
  scroll, estimated), delaying the images of the system the cursor
  stops on and slowing the carousel (the loader shares the second core
  with the software renderer's helper). The selected system's own images
  still load at their first draw. Queued loads of systems that left the
  window are not cancelled (their images never showed, see above). To
  measure on the board: frame times holding a direction for 3 s with a
  heavy Batocera theme, before and after; the test
  `batocera_neighbour_extras_are_preloaded_once_the_cursor_settles`
  counts the preload passes.
  Measured on the PC (Animatics-DX, 16 systems, 1920x1080, software
  renderer, `MaxVRAM` 128): one step down the wheel showed the selected
  system's images 27 to 165 ms after the key (62 ms on average, the
  loader thread reading them after the first draw); with the preload
  they are in memory before the key in every step. The loader thread
  reads about twice as much (the system entering the window at distance
  2, and the textures `MaxVRAM` evicts again with that theme's 1920x1080
  layers), in the background.
  Its memory on the DE10-Nano (2026-12-05, 1920x1080, software renderer,
  `MaxVRAM` 128, the system view at rest; a build with the preload
  turned off for the measure): the textures of the four neighbours'
  extras stay loaded, within `MaxVRAM` as every texture. Hypermax-Plus-PixN
  (1920x1080 layers per system) 28.6 MB of textures without it, 97.6 MB
  with it (RSS 84.5 -> 125 MB, VmHWM 130 -> 182 MB once the game list
  is entered: `MaxVRAM` reached, the eviction then making the room);
  Alekfull-ARTFLIX 25.7 -> 57.3 MB of textures; carbon-batocera 14.4 ->
  30.0 MB. Themes without image extras (carbon, knulli) are unchanged.
  It is Batocera's behavior, bounded by `MaxVRAM` like every texture: a
  smaller `MaxVRAM` keeps fewer of them.
* Nothing is drawn until the texture is loaded (with the `batocera`
  dialect, not the children either), then the image is laid out and
  drawn as when loaded at once: a test compares the pixels. Images that
  do not fade keep their previous image (`loading_texture`, Batocera's
  quirk kept: a next image that fails to load leaves it drawn). Hidden,
  a texture no other image uses leaves the queue; it is queued again at
  the next draw (Batocera queued only `mTexture` again on `onShow`, so a
  next image cancelled this way waited for the one after it).
* Not in Batocera: the loader thread wakes the main loop after each load
  (`PowerSaver::pushRefreshEvent`, one atomic swap when nothing waits),
  so an image loaded while the power saver waits for events is drawn at
  once.

Deliberate differences:

* **System view logos** stay ES's non-dynamic images, decoded when the
  view is built (`ImageComponent::new_ex(false, false)`): Batocera 43
  queues every logo at `populate` anyway, so the memory is the same; only
  the frame each logo first appears in differs.
* **Textures components get directly** (`NinePatchComponent`, help
  icons, rating stars, controller icons: `TextureResource::get`) stay
  loaded at once: their layout code is ES's, which needs the size at
  creation, and they are small (theme frames and icons of a few KB to a
  few hundred KB). Batocera loads the nine-patches, stars and controller
  icons of theme paths asynchronously.
* **One loader thread** (ES's), not Batocera's 2 or more: on the
  DE10-Nano's 2 cores, the UI keeps one.

Default (owner's decision, [decisions](../research/decisions.md), "Running
on a Batocera installation"): `texture_resource::async_images` is on with
a `batocera` theme and on a Batocera installation (Batocera's default),
off with RetroPie themes elsewhere (ES's synchronous loading, the screen
comparisons and reference tests unchanged); a value the user stored wins
everywhere. The switch shows what applies and stores only a change:
turned on where the default is off, `AsyncImages` is stored true and
saved although true is the table's default (`ADDED_SAVED_AT_DEFAULT`);
set back to the current default, the key is removed.

Measured with `scripts/profile-screens.sh`, the same build with
`--set AsyncImages=false` and with its default (labels `async-full-off`
/ `async-full-on`, `async-gl-full-*`, callgrind `async-cg-*`), x86-64
PC under load: counts exact, times not; DE10-Nano estimates at 600 M
instructions per second. The harness's Batocera carbon is a sparse
checkout without the theme's per-system images; for these runs its
`art/background/<system>.jpg` (1280x720) and `art/consoles/<system>.png`
(424x238) of the 30 systems were added, as installed themes have them.

| Scenario | Metric | Off (ES's loading) | On (Batocera's) | Estimate |
|---|---|---|---|---|
| `large-startup-batocera` (30 systems), software | textures (`MaxVRAM` accounting) | 130.1 MB (the 128 MB `MaxVRAM` reached) | 30.0 MB | about 100 MB of RAM |
| same | heap peak / RSS peak | 185 MB / 224 MB | 81 MB / 126 MB | |
| same | instructions to the first frame (callgrind) | 4,531 M | 2,971 M | first frame 2.6 s earlier on the DE10-Nano |
| same | to the end of the settle phase (the drawn images loaded) | 5,014 M | 3,773 M | 2.1 s of CPU less |
| same | bytes read at start-up | 18.9 MB | 16.5 MB | 2.4 MB less from the SD card |
| same, GL | textures / heap peak / RSS peak | 130.1 / 174 / 350 MB | 30.0 / 73 / 263 MB | Raspberry Pi: about 100 MB |
| `gamelist-grid-batocera`, software | textures / heap peak | 60.7 / 98.5 MB | 58.7 / 96.2 MB | |
| same | RSS peak (two runs each) | 105.4-105.5 MB | 108.4-112.4 MB | glibc only: the decodes run on the loader thread, whose arena keeps freed pages (musl has none) |

Real texels (the images drawn) are the same both ways (39.2 MB at
start-up, 76.3 MB in the grid): only images never drawn are skipped.
On the owner's cabinet (NeoGeo theme, 16,103 games) about 190 MB of the
224 MB accounted were such images.

With RetroPie carbon (the DE10-Nano case, `--set AsyncImages=true`
against the default; `large-startup`, `gamelist-detailed`,
`gamelist-grid`, `large-gamelist`, `system-scroll`): textures, real
texels and bytes read are identical (0.8 / 1.4 / 19.7 / 1.1 / 0.8 MB of
textures): carbon's system logos are ES's non-dynamic images and its
other images are all drawn. Instructions to the first frame 769 M -> 751
M, to the end of the settle phase 1,086 M -> 1,112 M (the same work,
after the first frame). Nothing is gained there, and images would
appear a frame or more later: the owner's rule keeps ES's loading.

Rendered frames: `scripts/compare-screens.sh` is unchanged (system
2478, game list 2971, menu 5965), and with `AsyncImages` turned on the
same three MiSTerStation screenshots are identical to those with it
off. The harness screenshots after settling are identical between off
and on, the software and GL renderers alike, except the grid's
selected tile (1-6 levels out of 255 on a few thousand pixels), which
differs as much between two runs with `AsyncImages` off: its background
pulses (`animateColor`, 750 ms), and with `OptimizeVRAM` off the two
modes give identical screenshots.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| ES | Symptom in ES | Fix |
|---|---|---|
| `initSVGFromMemory` (`TextureData.cpp:63-66`[^es-texture-data]) | allocates `mWidth * mHeight * 4` bytes whatever the SVG's `width`/`height` (or the requested source size): the product overflows or exhausts the memory (Batocera study, A10[^batocera]) | rasters above 4096x4096 pixels (`MAX_SVG_PIXELS`, 64 MiB) are rejected like an unparsable SVG ("Error parsing SVG image.") |
| `loadFromMemoryRGBA32` (`ImageIO.cpp:12-19`[^es-image-io]) | decodes any size: a large image (a 10000x10000 scan is 400 MB of RGBA) exhausts a small board's memory, and the OOM killer may pick Main_MiSTer or ES | decoder allocations and the RGBA result are limited to `MAX_IMAGE_BYTES` (128 MiB on 32-bit targets such as the DE10-Nano, 512 MiB elsewhere); larger images fail like corrupt ones |
| `TextureLoader::threadProc` (`TextureDataManager.cpp:197-216`[^es-texture-data-manager]) | an exception while loading ends the loader thread, and every later asynchronous load with it | a panic marks that texture as failed and the thread goes on (when panics unwind: release builds abort on panic, so this guards debug and test builds; the limits above are the release protection) |
| `TextureData::load` (`TextureData.cpp`[^es-texture-data]) | `substr(size - 4)` throws (crash) on paths shorter than 4 bytes | such paths are not SVGs |
| `TextureDataManager::load` (`TextureDataManager.cpp:123`[^es-texture-data-manager]) | `(size_t)MaxVRAM * 1024 * 1024` wraps on 32-bit targets (the DE10-Nano) from 4096: `--max-vram 4096` gives a 0-byte budget (every texture evicted at once), 4100 gives 4 MiB | the product saturates at the address space (`max_vram_bytes`, Q-9) |
| `wrapText` (`Font.cpp`[^es-font]) | when the first character of a line is wider than the box and is not whitespace, the cut is 0 and the loop never ends | the line is cut after that character |
| `ResourceManager::addReloadable` (`ResourceManager.cpp`[^es-resource-manager]) | the reloadable list only drops the entries of destroyed resources in `unloadAll` / `reloadAll` (game launches): it grows by one entry per texture or font ever created (every menu opening, every grid scroll) for as long as no game is launched | the expired entries are dropped when the list is full, before it grows (not while `unloadAll` / `reloadAll` walk it): at most twice the live resources, same order, amortized constant cost |
| `TextureResource::rasterizeAt` (`TextureResource.cpp`[^es-texture-resource]) | a tiled image without a size rasterizes its texture at 0x0, which zeroed the source size of every image showing the file (a later resize was ignored) | a 0x0 raster keeps the source size; the overwrite by other sizes is a quirk kept (below) |
| `sTextureMap` (`TextureResource.cpp`[^es-texture-resource]) | keeps the weak entry of every dropped texture: one per file ever shown (every game image met while scrolling) | expired entries are dropped when the map is full, before it grows: at most about twice the textures alive at once, amortized constant cost |
| `ImageComponent::render` (`ImageComponent.cpp:417-424`[^es-image-component]) | clears `mAsyncPending` when the texture is ready, as its comment says for failed loads, but without `resize()` for a loaded one: an image not updated (in a view sliding in) was drawn with its previous image's vertices, or none | laid out (`resize()`) before its transform is computed, then drawn in the same frame |
| `TextureResource::get` (`TextureResource.cpp`[^es-texture-resource]) | a blocking requester (`setImage`) of a file whose texture another image was still loading in the background (`setImageAsync`) got a texture without size: its image was never laid out | such a texture is loaded at once for a blocking requester (queued for an asynchronous one); the same for a texture left for its first draw (`AsyncImages`) |
| null pointers (`Font.cpp`, `TextureResource.cpp`[^es-texture-resource]) | `getGlyph('S')` failing in `buildTextCache`/`getLetterHeight`, `forceLoad` on a non-dynamic texture, `initFromPixels` on a file texture, a null face in `rebuildTextures` are dereferenced | 0 / skipped / logged |

Batocera's animated images (`animated_image.rs`, `.gif` and `.apng`) are
bounded like the other images: the canvas by `MAX_IMAGE_BYTES` (it was
256 MiB, twice the 32-bit limit), and each GIF frame too, before its
buffer is sized. A GIF frame's size comes from its own header, up to
65535x65535 whatever the canvas: 17 GB of RGBA, which a 64-bit build
allocated and the `gif` crate's size computation panics on with 32-bit
targets (an abort, and a boot loop when the image shows at startup). A
frame larger than an image may be ends the animation like a corrupt one:
it starts over from its first frame (a first frame that large makes the
file an ordinary image, refused by `image_io`'s own limits).

## Preserved quirks

* Images are stored bottom-up (FreeImage scanline order) and SVGs are
  flipped to match; `ImageComponent` samples `v = 1` at the top of the
  quad[^es-image-io][^es-image-component].
* SVG raster size: `sourceHeight` defaults to the SVG height,
  `sourceWidth = sourceHeight * svgW / svgH`, the bitmap is
  `round(sourceWidth) x round(sourceHeight)` (half up), drawn at origin with
  `scale = min(h / svgH, w / svgW)`; straight alpha with nanosvg's
  defringe, including its `x-1 > 0` / `y-1 > 0` neighbour tests[^nanosvg-rast].
* SVG textures are never deduplicated (`sTextureMap`; only the rasters of
  the resource SVGs are shared, see above), other paths are keyed by
  generic path (`folder/..` pairs removed, see above) and tile flag; an
  empty path gives a private texture registered as
  reloadable[^es-texture-resource].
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
* `rasterizeAt` sets the source size of any texture, a bitmap shared by
  every image showing the file included: an image sized after another one
  takes that image's size as the file's. Fixed on 2026-11-05 because the
  carbon comparisons did not change, it was restored on 2026-11-08 (owner's
  decision: fixed only if the screens stay identical): pixel-metadata's
  game lists draw their `background` extra, which has no `<size>`, at the
  full screen size of the view's built-in background showing the same
  file; fixed, it was drawn at the file's 480x272 (see the
  [reference playbook](../es-reference.md), "Theme sweep"). The result
  depends on the order in which the images sharing a file are sized (ES
  creates every game list view at start-up; the theme sweep turns
  `PreloadUI` on for RetroPie themes to get ES's order), and with
  asynchronous loading on that order can change between runs, as in ES.
  With Batocera's rendering (Batocera themes) a bitmap keeps the file's
  size, as Batocera's images size themselves from `getPhysicalSize`.

## Verification

* Unit tests: resource lookup order with temporary home / exe / cwd
  folders, empty files, reloadable unload/reload/pruning, expired
  reloadables dropped before the list grows (not while it is walked); bottom-up rows for
  PNG, grey PNG, TGA, corrupt and unknown data, `flipPixelsVert`; SVG size
  math (96 DPI units, requested height, half-up rounding, viewBox scaling),
  row order, straight alpha and defringe; load status transitions, upload /
  release cycle, `setSourceSize`; loader queue front priority, loader thread
  loading and failing; manager recency order, blank fallback, bind
  generation, the intrusive recency list against a plain list model over a
  random walk, no reallocation when moving to the front; resource SVG
  rasters shared by (path, height) with the pixels and sizes of an
  uncached load, other SVGs and missing resources not cached, the cache
  bound and LRU order, counted in `getTotalMemUsage` and dropped before
  any texture is evicted; texture deduplication (path normalization, tile flag, SVGs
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
  other code points, bundled font bytes shared between sizes (the bytes ES
  reads), fallback bytes shared between font sizes and kept
  after the face cache is cleared, icons and kana measured; MameNames
  lookups on the bundled files and the sorted-search quirk.
* `OptimizeVRAM`: the RGBA reduction equals the renderer's mip levels
  (odd sizes, transparent and translucent texels); reduction steps from
  the bound (thresholds and margin, unbounded axes, sides multiples of
  `2^k`, the 8192 limit); decoded images kept reduced with their sizes
  unchanged, larger and unbounded requests asking for a reload; the
  rasterized frames of a 640x480 image with and without the option for
  24 draw sizes around the 2x, 4x, 8x and 16x thresholds (max size and
  stretched, one axis set), under parent scales of 0.5, 1.5 and 3 (one
  reload), shared with a larger requester, hidden then shown, and the
  grid tile's selection and deselection zoom frame by frame: all
  identical; GL renderer, setting off, odd sizes, tiled and natural-size
  images kept whole; rotation and baked effects reloading whole; the mip
  level from the exponent (`log2().floor()` rounding up below 8 and 16),
  independent of the levels built before, and counted until the next
  update.
* nanosvg: unit tests of the parser (`atof` and `strtoll` saturation,
  numbers, colors in every syntax, units at 96 DPI, size from the
  viewBox or the shapes, `preserveAspectRatio`, the incomplete viewBox
  quirk, path commands and arcs, styles, groups, `display`, transforms,
  basic shapes, gradients and references, the union quirk, ids, the XML
  tokenizer quirks, dash arrays) and of the rasterizer (coverage, blending,
  fill rules, strokes, caps, joins and dashes, gradients, `roundf`'s
  double rounding, the edge sort's order with equal and NaN keys, the
  defringe quirk, degenerate inputs); six rasters (dashes, round joins,
  arcs with bevels, radial gradients with opacity, rotated and skewed
  groups, even-odd polygons, miter limits) equal ES's nanosvg compiled as
  ES compiles it (FNV-1a hashes). The reference test `svg_pixels`
  (`tests/es_reference_font.rs`) compares `initSVGFromMemory`'s pixels with
  ES's, byte for byte, for the 322 SVG files of the resources and of the
  carbon theme at their own height and at heights 7, 21.6, 37.5, 48 and
  300: all identical[^es-reference].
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
[^nanosvg]: nanosvg.h (as vendored by ES)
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
[^dejavu]: DejaVu Sans 2.37 (Bitstream Vera license, public-domain changes)
[^artflix]: Alekfull-ARTFLIX theme.xml (md_players)
[^es-reference-sweep]: Reference comparison (theme sweep, MiSTer pass)
[^unicode-bidi]: unicode-bidi 0.3.18
[^locale]: Batocera UI translation, right-to-left layout and language switching
[^perf-baseline]: Performance baseline (wave 6, phase A)
[^batocera43-font-h]: Batocera 43.1 Font.h (FONT_PATH_REGULAR, FONT_PATH_LIGHT)
[^batocera-texture-data]: Batocera 43.1 TextureData.cpp (uploadAndBind, initImageFromMemory, setMaxSize)
[^batocera-texture-resource]: Batocera 43.1 TextureResource.cpp (AsyncImages)
[^batocera-imageio-43]: Batocera 43.1 ImageIO.cpp (loadFromMemoryRGBA32, adjustPictureSize)
[^freeimage]: FreeImage 3.18 (FreeImage_Rescale, FILTER_BOX)
[^batocera-font-43]: Batocera 43.1 Font.cpp (atlas sizes, getFallbackFontPaths)
[^b43-image-component]: Batocera 43.1 ImageComponent.cpp (setImage, render, watchTextureLoading, onShow, onHide)
[^rubik]: Rubik 2.000 (SIL OFL 1.1)
[^batocera-string-util]: Batocera's StringUtil.cpp (isKorean)
[^fontawesome43]: Font Awesome 4.3.0 as Batocera ships it (SIL OFL 1.1)
[^pyeojin]: Pyeojin Gothic Medium 1.309 as Batocera ships it (SIL OFL 1.1)
[^buildroot-freetype]: Buildroot's FreeType package (freetype.mk)
[^freetype-autofit]: FreeType 2.13.2 auto-hinter blue strings (afblue.dat)
