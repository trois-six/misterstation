---
type: Porting Notes
title: Core resources, textures, fonts, image decoding and MAME names
description: "How MiSTerStation finds resources, decodes images and SVGs, keeps textures within a memory budget, and draws text with its fallback fonts."
tags: [porting, es-core, resources, textures, fonts, freetype, svg, nanosvg]
status: draft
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
  - { id: batocera-font, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6a/es-core/src/resources/Font.cpp, title: "Batocera's Font.cpp (fallback font list)" }
  - { id: fontawesome, resource: https://github.com/FortAwesome/Font-Awesome/tree/v4.7.0/fonts, title: Font Awesome 4.7.0 (SIL OFL 1.1) }
  - { id: opensans, resource: https://github.com/googlefonts/opensans, title: Open Sans Condensed (SIL OFL 1.1) }
  - { id: droid, resource: https://android.googlesource.com/platform/frameworks/base/, title: Droid Sans Fallback (Apache 2.0) }
  - { id: nanum, resource: https://github.com/google/fonts/tree/main/ofl/nanumgothic, title: Nanum Gothic (SIL OFL 1.1) }
  - { id: vazirmatn, resource: https://github.com/rastikerdar/vazirmatn, title: Vazirmatn v33.003 (SIL OFL 1.1) }
  - { id: dejavu, resource: https://dejavu-fonts.github.io/, title: DejaVu Sans 2.37 (Bitstream Vera license, public-domain changes) }
  - { id: artflix, resource: https://github.com/fagnerpc/Alekfull-ARTFLIX/blob/59d7edc6e9998584c4b28601c864fe1b3bf092ac/theme.xml, title: Alekfull-ARTFLIX theme.xml (md_players) }
  - { id: unicode-bidi, resource: https://crates.io/crates/unicode-bidi/0.3.18, title: unicode-bidi 0.3.18 }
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

# Core resources

This page covers how files become pixels: finding a resource, decoding an
image or an SVG, keeping textures within a memory budget, and drawing text.
The code follows ES's functions; what differs from ES is listed here with
its reason. The code marks quirks `// ES quirk:` and fixes
`// ES bug fixed:`.

## Module map

| ES | Rust | Notes |
|---|---|---|
| `ResourceManager` | `core::resources::resource_manager` | free functions; path lookups work from any thread, the list of reloadable objects belongs to the main thread |
| `IReloadable` | `resource_manager::IReloadable` | registered as `Weak<dyn IReloadable>` |
| `ImageIO` | `core::image_io` | the `image` crate instead of FreeImage |
| `external/nanosvg` | `core::utils::{nanosvg, nanosvgrast}` | ported line by line |
| `TextureData` | `core::resources::texture_data` | split in two: the half shared with the loader thread, and the main thread's |
| `TextureDataManager`, `TextureLoader` | `core::resources::texture_data_manager` | |
| `TextureResource` | `core::resources::texture_resource` | `Rc`; ES's statics are thread-local |
| `Font`, `TextCache` | `core::resources::font` | `Rc<Font>`; FreeType's calls are in `font::ft` |
| `MameNames` | `core::mame_names` | reads its files with the [pugixml port](core-utils.md) |
| Batocera's `Font::processRTLText` | `core::resources::rtl` | |
| Batocera's animated images | `core::resources::animated_image` | GIF and APNG |

A path `:/x` is the first that exists of `~/.emulationstation/resources/x`,
`<program's folder>/resources/x` and `<current folder>/resources/x`; any
other path is used as is[^es-resource-manager].

## Libraries

* **FreeType 2.13.2**, compiled from `third_party/freetype` and linked
  statically, without libpng or zlib. ES's calls are made unchanged, so
  glyph bitmaps, bearings and advances are FreeType's own, and so is every
  layout ES derives from them. It is not behind a feature flag because no
  pure-Rust rasterizer gives FreeType's hinted metrics. The exact version
  matters: an ES linked with FreeType 2.14.3 differs on 721 of 1,508 font
  comparisons, mostly by one pixel at small sizes[^es-reference]. The
  sources are those of `freetype-sys-nopng` 0.24[^freetype-sys-nopng] with
  two security fixes ([development guide](../development.md), "Bundled C
  sources").
* **`image`** decodes PNG, JPEG, GIF, BMP, WebP, TGA and ICO. FreeImage's
  other formats (TIFF, PSD, PCX...) are not supported. TGA has no magic
  number and is recognized from its header, as FreeImage does. 16-bit PNG
  channels are rounded to 8 bits, where FreeImage truncates them.
* **`unicode-bidi`** gives the bidirectional algorithm Batocera takes from
  FriBidi[^unicode-bidi].

# SVG

SVG files go through a port of nanosvg, the library ES
vendors[^nanosvg][^nanosvg-rast]. A general library (resvg) was tried: its
pixels differ from ES's, it was slower and the DE10-Nano's binary was 677 KB
larger with it.

* **Same pixels.** Functions, order of the float operations, tokenizer and
  fixed buffers are nanosvg's. Curves use the C library's `sinf`, `pow`...
  as ES's do: with glibc every raster equals ES's; with musl, on the
  DE10-Nano, 3 of 1,932 test rasters differ by 1 to 3 pixels.
* **C's undefined corners are given ES's usual result**: float to integer
  conversions saturate as on ARM, integers wrap as on x86, and the edge sort
  is stable like glibc's `qsort`.
* **Shortcuts that change no pixel**: a curve whose four points coincide is
  not subdivided (nanosvg makes 2,047 calls that add no point, half of the
  work on carbon's logos); uncovered and fully covered opaque pixels skip
  the blending arithmetic. Carbon's 233 SVGs at a height of 216 pixels take
  3.96 G instructions, against 10.9 G without the shortcuts.
* **Memory** besides the output: 56 KB on average and 558 KB at most on
  those files, reused between the shapes of an image.

## nanosvg bugs fixed

| nanosvg | Problem | Fix |
|---|---|---|
| `nsvg__parseTransform` | a first `matrix(...)` without six values uses an uninitialized matrix | the matrix starts as the identity |
| `nsvg__parseTranslate`, `Scale`, `SkewX`, `SkewY`, `Rotate` | missing arguments are read uninitialized | they are 0 |
| `nsvg__createGradients` | a transform without inverse leaves an uninitialized one, so the gradient's box is garbage | the inverse starts as the identity |
| `nsvg__parseGradient` | an empty `xlink:href` is read past its end | it references nothing |
| `nsvg__flattenShapeStroke` | the last piece of a dashed stroke uses directions left by earlier shapes | it is prepared like the other pieces |
| `nsvg__scanlineSolid` | a NaN gradient coordinate indexes the color table out of bounds | the first color |
| `nsvg__curveDivs` | a huge stroke width gives billions of segments | at most 1,024 per half circle |
| `nsvg__addEdge`, `nsvg__flattenShapeStroke` | edges and dash steps without limit: out of memory or an endless loop | at most `MAX_EDGES` (2^20, 24 MiB) per fill or stroke; the shape is then incomplete |

# Fonts

`Font::get(size, path)` shares one font per path, size and fallback chain.
Glyphs are rendered when first used (ASCII is preloaded) into atlases, and a
`TextCache` keeps a text's vertices.

* **Atlases.** ES makes each atlas 2048x512. Here it starts 64 rows high and
  doubles when a glyph is placed below its rows (`FontInner::grow_atlas`).
  Glyphs are placed where ES places them and texture coordinates scale by
  powers of two, so the pixels are ES's. Batocera's smaller
  atlases[^batocera-font-43] would change the rounding of those coordinates.
* **Font files.** Bundled and fallback fonts are opened once per path and
  shared by every size (`SHARED_FONT_FILES`), where ES reads each fallback
  again (up to 4 MB) for every text that meets a new glyph. Files up to
  512 KB are read into memory; larger ones are memory-mapped, so only the
  pages FreeType reads take memory. The limit exists because a mapped file
  that is cut short ends the program. Theme fonts are read each time as in
  ES, not kept open: they may be on a removable drive.
* **Font paths** are canonicalized once and remembered (64 at most), which
  saves an `lstat` per path component for every text. A symbolic link
  changed while the program runs may therefore not be seen.

## Default font

ES's menu font is OpenSans Hebrew Condensed. On a Batocera installation it
is Ubuntu Condensed, as in Batocera's Linux build[^batocera43-font-h], for
every default path and every theme text without `fontPath`; a font named by
a theme is always the one loaded. The file is Batocera's own, unmodified, so
layouts have Batocera's metrics (254 KB, opened only there).

## Fallback chains

A character the font lacks is looked up in other fonts, in order. ES uses
system files (`/usr/share/fonts/...`) that MiSTer Linux does not have, so
its menus would show missing glyphs there. MiSTerStation bundles subsets,
made by `scripts/gen-fonts.py` (their licenses are in `LICENSES/`).

There are two chains, because RetroPie themes must look as in ES and
Batocera themes as in Batocera:

* **ES's chain**, with a RetroPie theme outside a Batocera installation:
  the bundled icon font, for U+F000 to F2FF only; ES's system fonts when
  present (DejaVuSans, FreeMono, DroidSansFallbackFull); then the bundled
  fonts below, each for its own characters.
* **Batocera's chain**[^batocera-font], with a Batocera theme, and with
  every theme on a Batocera installation: Font Awesome, Droid Sans
  Fallback, Pyeojin Gothic, Vazirmatn and Rubik. It reads the system's
  Droid Sans Fallback only for ideographs the bundled file lacks.

`ViewController::on_theme_changed` chooses it
(`font::set_batocera_theme_fonts`). A font keeps the chain it was created
with, so no text ever points at glyphs of the other one; an open menu keeps
its text until it is opened again.

ES's chain:

| File (`:/fonts/`) | Source | Characters | Size |
|---|---|---|---|
| `icons.ttf` | Font Awesome 4.7.0[^fontawesome] | the UI's icons | 16 KB |
| `latin.ttf` | DejaVu Sans 2.37[^dejavu] | Basic Latin and Latin-1, only where the system has no DejaVu Sans | 31 KB |
| `latin-greek-cyrillic.ttf` | Open Sans Condensed[^opensans] | Latin Extended, Greek, Cyrillic, Vietnamese, punctuation, currency | 68 KB |
| (ES's menu font) | | Hebrew | |
| `arabic.ttf` | Vazirmatn[^vazirmatn] | Arabic and its presentation forms | 26 KB |
| `cjk.ttf` | Droid Sans Fallback[^droid] | kana, 7,557 common ideographs and symbols | 1.16 MB |
| `hangul.ttf` | Nanum Gothic[^nanum] | all Hangul syllables (the on-screen keyboard composes any) | 1.27 MB |

Batocera's chain:

| Batocera's file | Bundled as | Size |
|---|---|---|
| Font Awesome 4.3.0[^fontawesome43] | `fontawesome-webfont.ttf`, whole | 122 KB |
| `DroidSansFallbackFull.ttf` | `cjk.ttf` (shared) and `droid-extra.ttf` | 33 KB |
| `PyeojinGothic-Medium.ttf`[^pyeojin] | `pyeojin-latin.ttf`, `pyeojin.ttf`, `pyeojin-hangul.ttf` | 23 KB, 189 KB, 2.04 MB |
| `Vazirmatn-Regular.ttf` | `arabic.ttf` (shared) and `vazirmatn-extra.ttf` | 3 KB |
| `Rubik-Regular.ttf`[^rubik] | whole, for Hebrew | 130 KB |

* **Free when unused**: a file is opened only when a text needs a character
  in its ranges. ASCII text opens none.
* **Why `latin.ttf`**: ES places a line of text from the bearing of its `S`,
  taken from a fallback font when the theme's has none. Alekfull-ARTFLIX's
  players icon is such a font[^artflix]: without a Latin fallback it was
  drawn 8 pixels too high on the DE10-Nano. With Batocera's chain that `S`
  is Pyeojin Gothic's.
* **The icon font comes first** in ES's chain, unlike ES: a system font that
  uses the private range for something else must not replace the UI's icons.
  A theme's font still wins.
* **Subsets keep outlines, metrics and hinting**, so a glyph equals the
  original font's. `hangul.ttf` alone drops its hinting, to save 600 KB, and
  uses FreeType's automatic one. Pyeojin Gothic has none either: its subsets
  keep the reference characters the automatic hinting
  measures[^freetype-autofit]. `gen-fonts.py --verify` compares every glyph at 9
  sizes, with a FreeType built without HarfBuzz as Batocera's
  is[^buildroot-freetype].
* **Batocera quirk kept**: Droid Sans Fallback is skipped for Korean
  characters, as Batocera's `isKorean` defines them[^batocera-string-util].
* **Left out**: 20,610 rare ideographs (3 MB). They show the missing glyph
  where the system has no Droid Sans Fallback.
* Unlike ES with only system fonts, all Hangul syllables are drawn: ES's
  Droid Sans Fallback has 3 of them.

## Right-to-left text

With an Arabic or Hebrew UI language, and only then, `build_text_cache` puts
each line in display order before laying it out, as Batocera does:
`rtl::visual` replaces Arabic letters by their contextual forms (FreeType
does no shaping), then applies the bidirectional algorithm. Sizes, wrapping
and alignment use the logical text. `Alignment::start()` is the side menu
labels start from. The menus' side is in the
[locale notes](batocera-locale.md).

# Textures

`TextureResource` is what a component holds; `TextureDataManager` keeps the
textures by recency and evicts the oldest when their total passes `MaxVRAM`;
the `TextureLoader` thread reads and decodes in the background. "VRAM" with
the software renderer is ordinary memory.

* **Two halves.** ES guards the whole `TextureData` with a mutex.
  `TextureDataShared` holds what the loader touches (path, pixels, sizes,
  status), `TextureData` the renderer's texture. SVGs are rasterized outside
  the lock, so the main thread never waits for one.
* **One copy of the pixels.** ES keeps the decoded image beside the uploaded
  texture. With the software renderer the texture *is* the pixels, so the
  copy is handed over. The loader thread also converts the image to the
  renderer's format: done in the frame that first draws it, that took 40 to
  75 ms for each of carbon's 1920x1080 pictures on the DE10-Nano.
* **On a GPU** the texels leave RAM once uploaded, as in
  Batocera[^batocera-texture-data], for images read from a file and font
  atlases. When something needs them on the CPU (a glow, a reflection, a
  menu shader) the file is read again, or the glyphs rendered again, and
  they then stay. Textures given in memory keep their copy: nothing could
  rebuild them. In a grid of game images this saves 44 MB of heap.
* **One texture per file.** ES keys textures by their path as written, and
  RetroPie carbon names its shared images through each system's folder: one
  decode per system. The key drops the `folder/..` pairs whose folder is
  real (not a link). With 30 systems, 93 fewer files are decoded at start.
* **SVG textures are never shared**, as in ES, because each may have its own
  size. But the *rasters* of the bundled SVGs (`:/...`) are kept, 512 KiB at
  most, by path and height: a menu otherwise reads and rasterizes the same
  arrow or switch for every row. They count in `MaxVRAM` and are the first
  thing dropped.
* **An SVG loaded at its own size is only parsed.** ES rasterizes it to
  learn its size, then again at the size drawn. Here the pixels are made
  when first needed. With 30 systems on the software renderer this removes
  about a third of the instructions before the first frame.
* **A failed load is final.** ES reads a missing image again each time its
  size is asked, 5 times in a row.
* **Recency list**: a linked list over recycled nodes. Marking a texture as
  used, at each draw, allocates nothing.
* **The loader thread checks its queue before it waits**, because the
  manager is created right before the first load, not at program start.
* **Uploads ahead to the menu core.** On a MiSTer whose core draws the
  motions, the idle loader thread writes the large decoded images (1 MiB or
  more) into the core's memory before a motion needs them. It works in
  chunks and stops as soon as a load is queued. See the
  [compositor notes](mister-fpga.md).

## Loading only what is drawn

ES decodes every image when its component is created. Batocera's ASYNC IMAGE
LOADING (`AsyncImages`) reads it when it is first
needed[^batocera-texture-resource][^b43-image-component]. It is on by
default with a Batocera theme and on a Batocera installation. With a
RetroPie theme it is off, because images would appear a frame or more later
than in ES and carbon draws all it loads anyway. A value the user chose wins
everywhere.

* It applies to images set from a file: theme extras, the game lists'
  pictures, video snapshots, grid tiles. Bundled resources, animated GIFs
  and images asked with `forceLoad` are loaded at once.
* The load is queued at the image's first draw. Nothing is drawn meanwhile,
  children included; an image that does not fade keeps its previous picture.
  An image hidden before it loaded leaves the queue. The loader wakes the
  main loop after each load.
* **Neighbours are preloaded.** With a Batocera theme the image extras of
  the two systems on each side are queued, the selected system's first
  (`SystemView::preload_extra_neighbours`). Unlike Batocera, not while the
  cursor moves fast: a long scroll would queue seconds of decoding for
  systems already left. The five systems' textures are first marked as
  recently used, or the eviction would drop what the screen shows. Two
  Batocera bugs are fixed there: children of an image already loaded were
  skipped, and the walk stopped at a child without a texture.
* **Differences**: the system view's logos have their own loading (below);
  textures used directly by components (frames, stars, help icons) load at
  once, since their layout needs the size; one loader thread instead of two
  or more, because the DE10-Nano has two cores.

With 30 systems and a Batocera carbon that has a picture per system
(software renderer, `MaxVRAM` 128), the textures at start take 30 MB instead
of 130 and the first frame needs 2,971 M instructions instead of 4,531 M.
Preloading has a price, bounded by `MaxVRAM`: at 1920x1080 on the DE10-Nano,
Hypermax-Plus-PixN's textures go from 29 to 98 MB, Alekfull-ARTFLIX's from
26 to 57 and carbon-batocera's from 14 to 30. A smaller `MaxVRAM` keeps
fewer of them.

## Deferred images

The system view's logos and extras, and the game lists' images, are not read
when the view is built, with any theme. Unlike `AsyncImages`, a deferred
image is never seen missing: if it is drawn first, it is loaded at once,
exactly as ES would have loaded it. Only the moment changes.

* `ImageComponent::set_deferred` keeps the path;
  `TextureResource::get_deferred` makes the texture without reading
  anything.
* `render` first asks `renderer::may_show`: an image outside the screen or
  the clip rectangle is not loaded for it.
* The others are loaded in steps by the loader thread (`advance_deferred`):
  the file, then, once laid out, the SVG's raster.
* While a view transition moves the camera, after its first frame, images
  not loaded are skipped instead of stopping the motion
  (`set_deferred_loads_wait`).
* When a game starts they leave the queue: nothing loads while it runs.

Which images, and in which order: [views notes](app-views.md).

## Textures reloaded after a game

ES reloads every non-dynamic texture before the first frame that follows a
game[^es-texture-resource]. Here a texture read from a file is only marked
(`reload_pending`): the first frame loads what it shows, then the loader
thread takes the others, those around the selected system first. Starting
another game takes them out of the queue. The pixels are the same, and the
return from a core is 0.3 s faster on the DE10-Nano. Fonts are rebuilt at
once, as in ES.

## `OptimizeVRAM`

Batocera's OPTIMIZE IMAGES VRAM USE decodes an image at the size it is
drawn. A scraped picture 640 to 1,000 pixels wide shown at 200 otherwise
takes 4 to 16 times the memory it needs. On by default, in two forms.

**RetroPie themes: halving steps, the same pixels.** The software renderer
shrinks an image from levels halved repeatedly. An image stored as level `k`
of that chain gives the same later levels, so a draw at least `2^k` times
smaller picks the same texels (`texture_data::reduce`).

* Requesters tell the largest box they draw in
  (`TextureResource::get_bounded`); a texture serves the union of its
  requesters. Images at their natural size, cropped, tiled, turned or with
  baked effects are kept whole.
* Drawn larger later, the image is read again before the draw. Bounds only
  grow, so this happens at most once per step.
* Grid tiles ask for their selected size at once, so the selection zoom
  reloads nothing.
* Software renderer only: GPUs have no such levels, and would draw a reduced
  image differently. The menu row is shown only there.
* The halving costs no division, slow on a Cortex-A9. A grid of 640x480
  images takes 23 MB of textures instead of 75.

**Batocera themes and installations: Batocera's rescale**, with every
renderer. An image larger than its component (or than the screen) is
rescaled when it is decoded, with FreeImage's box
filter[^freeimage][^batocera-imageio-43] byte for byte
(`image_io::rescale_box`), so its pixels are Batocera's. If its component
grows it is decoded again. Without `OptimizeVRAM` only images larger than the
screen are rescaled. A 1920x1080 picture fitted into 1280x720 costs about
18 M multiply-adds, on the loader thread for a background load, and 17.5 MB
for a moment. Differences: SVGs keep their own path, and the new decode
happens at the next draw.

# ES bugs fixed

| ES | Problem | Fix |
|---|---|---|
| `initSVGFromMemory`[^es-texture-data] | allocates whatever size the SVG states | above 4096x4096 pixels the SVG is refused |
| `loadFromMemoryRGBA32`[^es-image-io] | decodes any size: a 10000x10000 scan takes 400 MB | limited to `MAX_IMAGE_BYTES` (128 MiB on 32 bits, 512 MiB elsewhere) |
| `TextureLoader::threadProc`[^es-texture-data-manager] | an exception ends the loader thread | the texture is marked as failed. Release builds stop on a panic, so there the size limits are the protection |
| `TextureData::load` | crashes on a path shorter than 4 characters | not an SVG |
| `TextureDataManager::load`[^es-texture-data-manager] | `MaxVRAM` of 4096 or more wraps to a tiny budget on 32 bits | saturates |
| `wrapText`[^es-font] | never ends when a line's first character is wider than the box | cut after that character |
| `ResourceManager::addReloadable`[^es-resource-manager], `sTextureMap`[^es-texture-resource] | keep an entry for every texture ever created | expired entries are dropped when the list is full |
| `TextureResource::rasterizeAt`[^es-texture-resource] | a tiled image without a size sets the source size of all images of that file to 0 | a 0x0 raster keeps the source size |
| `ImageComponent::render`[^es-image-component] | an image that finished loading outside `update` is drawn with its previous vertices | laid out first |
| `TextureResource::get`[^es-texture-resource] | a blocking request for a file still loading gets a texture without a size | loaded at once |
| `Font.cpp`, `TextureResource.cpp` | null pointers used when a glyph or face is missing | 0, skipped or logged |

Batocera's animated images are bounded too: the canvas, and each GIF frame,
whose size comes from its own header (up to 17 GB of RGBA). A frame that is
too large ends the animation like a corrupt one.

# Quirks kept

* Images are stored bottom-up, as FreeImage does, and SVGs are flipped to
  match[^es-image-io].
* An SVG is rasterized at `round(width) x round(height)`, its width deduced
  from the height; nanosvg's defringe ignores the first
  columns[^nanosvg-rast]. Any path ending in `.svg` is an SVG.
* `rasterizeAt` sets the source size of a bitmap too, for every image that
  shows the file. pixel-metadata's game lists rely on it: their background
  has no size and takes the one of the view's own background. The result
  depends on the order the images are sized in. With Batocera's rendering a
  bitmap keeps its file's size, as in Batocera.
* Eviction has two passes: the first spares the textures drawn in this frame
  and the last one, the second does not. `MaxVRAM` 0 means no limit. The
  total counts loaded textures still in the queue[^es-texture-data-manager].
* The texture shown for a missing file is a transparent 5x5 one.
* `Font::getHeight` is the tallest glyph seen so far, so it can grow.
* `sizeText` adds the width of the newline's glyph to the next line;
  `wrapText` keeps the spaces at the end of a cut line; a line exactly as
  wide as the box is not wrapped[^es-font].
* A font has at most 10 atlases. A glyph that fits nowhere is logged and
  leaves an empty atlas.
* `getMemUsage` counts an atlas as 2048x512 at 4 bytes a texel, though it
  holds one.
* `MameNames` searches by bisection, so its files must be sorted, and it
  stops at the first missing or invalid file[^es-mame-names].

# Logos

ES's logos are replaced under ES's file names, so ES's code finds them:

| File | Shown by |
|---|---|
| `resources/window_icon_256.png` | the window's icon, the web interface's `/favicon.png` |
| `resources/splash.svg` | the loading screen, the default picture of Batocera's splash |

`splash.svg` is made by `scripts/gen-splash.py` from `assets/brand/` and
holds only what nanosvg draws: no nested `<svg>`, `<text>` or `clipPath`. Its
gradients use percentages, because nanosvg reads unitless box coordinates as
pixels. It costs as much to draw as ES's logo.

[^es-resource-manager]: ResourceManager.cpp
[^es-reference]: Reference comparison against the real EmulationStation
[^freetype-sys-nopng]: freetype-sys-nopng 0.24 (bundled FreeType 2.13.2)
[^unicode-bidi]: unicode-bidi 0.3.18
[^nanosvg]: nanosvg.h (as vendored by ES)
[^nanosvg-rast]: nanosvgrast.h (as vendored by ES)
[^batocera-font-43]: Batocera 43.1 Font.cpp (atlas sizes, getFallbackFontPaths)
[^batocera43-font-h]: Batocera 43.1 Font.h (FONT_PATH_REGULAR, FONT_PATH_LIGHT)
[^batocera-font]: Batocera's Font.cpp (fallback font list)
[^fontawesome]: Font Awesome 4.7.0 (SIL OFL 1.1)
[^dejavu]: DejaVu Sans 2.37 (Bitstream Vera license, public-domain changes)
[^opensans]: Open Sans Condensed (SIL OFL 1.1)
[^vazirmatn]: Vazirmatn v33.003 (SIL OFL 1.1)
[^droid]: Droid Sans Fallback (Apache 2.0)
[^nanum]: Nanum Gothic (SIL OFL 1.1)
[^fontawesome43]: Font Awesome 4.3.0 as Batocera ships it (SIL OFL 1.1)
[^pyeojin]: Pyeojin Gothic Medium 1.309 as Batocera ships it (SIL OFL 1.1)
[^rubik]: Rubik 2.000 (SIL OFL 1.1)
[^artflix]: Alekfull-ARTFLIX theme.xml (md_players)
[^freetype-autofit]: FreeType 2.13.2 auto-hinter blue strings (afblue.dat)
[^buildroot-freetype]: Buildroot's FreeType package (freetype.mk)
[^batocera-string-util]: Batocera's StringUtil.cpp (isKorean)
[^batocera-texture-data]: Batocera 43.1 TextureData.cpp (uploadAndBind, initImageFromMemory, setMaxSize)
[^batocera-texture-resource]: Batocera 43.1 TextureResource.cpp (AsyncImages)
[^b43-image-component]: Batocera 43.1 ImageComponent.cpp (setImage, render, watchTextureLoading, onShow, onHide)
[^es-texture-resource]: TextureResource.cpp
[^freeimage]: FreeImage 3.18 (FreeImage_Rescale, FILTER_BOX)
[^batocera-imageio-43]: Batocera 43.1 ImageIO.cpp (loadFromMemoryRGBA32, adjustPictureSize)
[^es-texture-data]: TextureData.cpp
[^es-image-io]: ImageIO.cpp
[^es-texture-data-manager]: TextureDataManager.cpp
[^es-font]: Font.cpp
[^es-image-component]: ImageComponent.cpp
[^es-mame-names]: MameNames.cpp
