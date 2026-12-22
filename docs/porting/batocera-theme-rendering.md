---
type: Porting Notes
title: "Batocera theme dialect: rendering in the core components"
description: "How the core components render the batocera theme dialect's parsed data: shared component properties, new element types, bindings, storyboards (infinite ones at 30 Hz), item templates, text marquees (with the vertical fades), reflections and extra colors, nine-patch color pulses, animated, m3u and random image playlists, the system view's transitions, static backgrounds and extras cross-fade, Batocera's load-time image rescale, unshared textures, the grid tile's sub-elements and per-tile video, video picture effects and sizes, the video shaders drawn as geometry (shadow, scanlines, border), Batocera's video fade-in and snapshot storyboard, the menus themed by the menu view with Batocera's layout, opening animations, blinking cursor, RESET button, MenuFontScale and small-screen sizes, and the shader effects re-placed for a CPU without a GPU (baked image effects, present-pass screen effects, menu and popup blurs computed once per place), Batocera's rendering mode (sub-pixel positions and linear filtering in every renderer), with their costs."
tags: [porting, batocera, theme, components, renderer, filtering, effects, storyboards, bindings, playlists, grid, menus]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T16:10:00Z }
sources:
  - { id: batocera-theme-data, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/ThemeData.cpp, title: "Batocera ThemeData.cpp (ThemeMenu)" }
  - { id: batocera-component-list, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ComponentList.cpp, title: Batocera ComponentList.cpp }
  - { id: batocera-button, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ButtonComponent.cpp, title: Batocera ButtonComponent.cpp }
  - { id: theme-format, resource: /research/batocera/theme-format.md, title: "Batocera theme format extensions: specification against RetroPie ES" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: theme-parsing, resource: /porting/batocera-theme.md, title: "Batocera theme dialect: parsing and parsed-data API" }
  - { id: batocera-gui-component, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/GuiComponent.cpp, title: Batocera GuiComponent.cpp }
  - { id: batocera-binding-manager, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/BindingManager.cpp, title: Batocera BindingManager.cpp }
  - { id: batocera-storyboard, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/anim, title: "Batocera es-core/src/anim (StoryboardAnimator)" }
  - { id: batocera-components, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components, title: "Batocera es-core/src/components" }
  - { id: batocera-shaders, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/resources/shaders, title: Batocera resources/shaders }
  - { id: batocera-text, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/TextComponent.cpp, title: Batocera TextComponent.cpp }
  - { id: batocera-ninepatch, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/NinePatchComponent.cpp, title: Batocera NinePatchComponent.cpp }
  - { id: batocera-video, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/VideoVlcComponent.cpp, title: Batocera VideoVlcComponent.cpp }
  - { id: batocera-image, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ImageComponent.cpp, title: Batocera ImageComponent.cpp }
  - { id: batocera-playlists, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/playlists, title: "Batocera es-core/src/playlists (AnimatedGifPlaylist, M3uPlaylist)" }
  - { id: batocera-gridtile, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/GridTileComponent.cpp, title: Batocera GridTileComponent.cpp }
  - { id: batocera43-gridtile, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/GridTileComponent.cpp, title: "Batocera 43.1 GridTileComponent.cpp (resize, renderContent, setImage, GridTextProperties)" }
  - { id: batocera43-imagegrid, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/ImageGridComponent.h, title: "Batocera 43.1 ImageGridComponent.h (render, applyTheme, loadTile)" }
  - { id: upstream-imagegrid, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/master/es-core/src/components/ImageGridComponent.h, title: "Batocera ImageGridComponent.h (master, 2026-12-22)" }
  - { id: batocera43-rating, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/RatingComponent.cpp, title: "Batocera 43.1 RatingComponent.cpp (updateVertices, updateColors, applyTheme)" }
  - { id: batocera43-helpstyle, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/HelpStyle.cpp, title: "Batocera 43.1 HelpStyle.cpp and HelpComponent.cpp (iconMap, getIconTexture, glow)" }
  - { id: batocera43-window, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/Window.cpp, title: "Batocera 43.1 Window.cpp (setHelpPrompts)" }
  - { id: carbon, resource: https://github.com/fabricecaruso/es-theme-carbon/tree/b921e1734d88d6bc7b9e8cb97dd8f8b91ba2058a, title: "Batocera's carbon theme" }
  - { id: batocera-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/MenuComponent.cpp, title: Batocera MenuComponent.cpp }
  - { id: batocera-gles20, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/renderers/Renderer_GLES20.cpp, title: "Batocera Renderer_GLES20.cpp (postProcessShader)" }
  - { id: batocera-video-base, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/VideoComponent.cpp, title: Batocera VideoComponent.cpp }
  - { id: batocera-renderer, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/renderers/Renderer.cpp, title: "Batocera Renderer.cpp (ScreenSettings::fullScreenMenus)" }
  - { id: batocera-guis, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis, title: "Batocera es-app/src/guis (GuiGameScraper, GuiSaveState, GuiGameOptions...)" }
  - { id: batocera-text-edit, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/TextEditComponent.cpp, title: "Batocera TextEditComponent.cpp (BLINKTIME)" }
  - { id: batocera-text-edit-popup, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiTextEditPopup.cpp, title: "Batocera GuiTextEditPopup.cpp (RESET)" }
  - { id: batocera-font, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/resources/Font.cpp, title: "Batocera Font.cpp (menuScaling)" }
  - { id: batocera-theme-installer, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiThemeInstaller.cpp, title: "Batocera GuiThemeInstaller.cpp (centerWindow)" }
  - { id: bato43-renderers, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/renderers, title: "Batocera 43.1 es-core/src/renderers (setMatrix, drawRect, createTexture)" }
  - { id: batocera-popups, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis, title: "Batocera es-core/src/guis (GuiInfoPopup, GuiMsgBox...)" }
  - { id: batocera43-textlist, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/TextListComponent.h, title: "Batocera 43.1 TextListComponent.h (render, update, applyTheme, onCursorChanged, hitTest, updateCameraOffset, getRowHeight)" }
  - { id: batocera43-scrollbar, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/ScrollbarComponent.cpp, title: "Batocera 43.1 ScrollbarComponent.cpp (fromTheme)" }
  - { id: batocera43-systemview, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/views/SystemView.cpp, title: "Batocera 43.1 SystemView.cpp (loadExtras, activateExtras, updateExtras)" }
  - { id: batocera43-video, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/VideoComponent.cpp, title: "Batocera 43.1 VideoComponent.cpp (applyTheme path, setPlaylist, setProperty, onVideoStarted)" }
  - { id: batocera43-vlc, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/VideoVlcComponent.cpp, title: "Batocera 43.1 VideoVlcComponent.cpp (handleLooping, startVideo, onShow)" }
  - { id: batocera43-random, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/SystemRandomPlaylist.cpp, title: "Batocera 43.1 SystemRandomPlaylist.cpp" }
  - { id: batocera43-themedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/ThemeData.cpp, title: "Batocera 43.1 ThemeData.cpp (createExtraComponent, makeExtras)" }
  - { id: batocera43-image, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/ImageComponent.cpp, title: "Batocera 43.1 ImageComponent.cpp (setPlaylist, getMaxSizeInfo, update)" }
  - { id: batocera43-imageio, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/ImageIO.cpp, title: "Batocera 43.1 ImageIO.cpp (loadFromMemoryRGBA32, adjustPictureSize)" }
  - { id: batocera43-texturedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/resources/TextureData.cpp, title: "Batocera 43.1 TextureData.cpp (initImageFromMemory, setMaxSize, isMaxSizeValid)" }
  - { id: batocera43-shaders, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/2c29a330e487210a7d51ad2650bb7b280ea44c86/resources/shaders, title: "Batocera 43.1 resources/shaders (shadow, scanlines, border, crt, blur)" }
  - { id: batocera43-gles20, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/renderers/Renderer_GLES20.cpp, title: "Batocera 43.1 Renderer_GLES20.cpp (drawTriangleStrips: outputSize, inverted rendering)" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Batocera theme dialect: rendering in the core components

The `batocera` theme dialect is parsed by `core::theme_data`
([parsing notes](batocera-theme.md))[^theme-parsing]. This
document covers what the core components do with the parsed data: the
properties Batocera adds to every component[^batocera-gui-component], the
new element types[^batocera-components], bindings[^batocera-binding-manager],
storyboards[^batocera-storyboard], item templates, and the shader effects of
section 13 of the specification[^theme-format], placed as the project owner
decided for a renderer without a GPU[^decisions]. Everything is
re-implemented from Batocera's behavior; no Batocera code is copied.

## RetroPie themes are untouched

* A component themed by a `retropie` theme never creates Batocera state:
  `ImageComponent` and `TextComponent` hold two `None` pointers (`ext`,
  and `bato` for their own properties), `NinePatchComponent` one; `render`,
  `update`, `on_show` test `ext` once and take ES's unchanged code path
  otherwise. `apply_theme` runs ES's code, then the Batocera part only when
  `theme.is_batocera()`.
* The renderer tests one empty list of screen effects per frame
  (`swap_buffers`); `Backend::set_screen_effects` is not even called.
* `TextureResource::get_total_mem_usage` adds the bytes of live baked
  variants, 0 without them.
* A menu or popup built with a RetroPie theme has no `menuShader` layer:
  its `render` tests one `None` and draws ES's frame and content. The
  menu look (`menu_theme()`) is ES's defaults with `themed` false: the
  lists, buttons and controls take ES's code paths, ES's images, fonts
  and colors. Videos keep ES's quad (no crop, `picture_effects()`
  `None`).
* The renderer draws as ES's (positions rounded, ES's texture filters)
  until a `batocera` theme becomes the UI's theme (see "Batocera's
  rendering" below); with a RetroPie theme its added tests are a
  thread-local flag read in `setMatrix`, `drawRect` and
  `set_texture_linear`, and a byte copied and compared per draw.
* Test `retropie_themes_create_no_batocera_state`; the reference runs
  (`tests/es_reference*`) and `scripts/compare-screens.sh` baselines are
  unchanged.

## Batocera's rendering

The project owner decided on 2026-11-07 that `batocera` themes get
Batocera's rendering mode[^decisions]. Batocera 43.1's renderers (ES
2c29a330e[^bato43-renderers]) differ from ES's in two ways: they keep
sub-pixel drawing positions where ES rounds them to whole pixels, and
they filter the textures created `linear` with `GL_LINEAR` both ways
where ES magnifies every texture with `GL_NEAREST`. On a cabinet with the
NeoGeo theme, its carousel logos at half-pixel positions were drawn
0.5 px higher and softer by Batocera than here.

**The switch.** `ViewController::onThemeChanged` (the UI theme, after
every theme load) calls `renderer::set_batocera_rendering(theme.is_batocera())`
before the views lay out their vertices. The flag is a thread-local
`Cell` of its own: with a RetroPie theme the added work is one load in
`setMatrix`, `drawRect` and `set_texture_linear` and a byte per draw
command (`DrawCmd::smooth`, in the command's padding: 56 bytes on 64-bit
targets, 52 on 32-bit ones, as before).

What Batocera rounds and what it doesn't (checked in its sources):

| Place | ES | Batocera 43.1 | Here, Batocera's rendering |
|---|---|---|---|
| `Renderer::setMatrix` (GL 2.1, GLES 1.0, GLES 2.0) | translation rounded | `matrix.round()` commented out | not rounded |
| `Renderer::drawRect` | corners rounded | commented out | not rounded |
| `ImageComponent::resize` | size rounded (height first) | rounding commented out; `rasterizeAt` of the rounded size | not rounded; rasterized at the rounded size |
| `ImageComponent::updateVertices` | vertices rounded | only an SVG's (`isScalable`, "in order to be precisely aligned") | only an SVG's |
| `NinePatchComponent::buildVertices` | vertices rounded | commented out | not rounded |
| `VideoVlcComponent` size and vertices | rounded | commented out | not rounded (both players) |
| text: glyph vertices (`buildTextCache`) | rounded | rounded | rounded |
| text: `TextComponent`, `TextListComponent` matrix | rounded by `setMatrix` | rounded by `renderTextCacheEx` (`trans.round()`, the glow's too) | rounded |
| text drawn with `renderTextCache` after `setMatrix` (buttons, sliders, date and text editors) | rounded by `setMatrix` | not rounded | not rounded |
| `RatingComponent` vertices | rounded | rounded | rounded |
| clip rectangles | integers computed by each component | the same (`getScreenRect` rounds) | unchanged |

Texture filters (`createTexture(type, linear, repeat, ...)`):

| Texture | ES | Batocera | Here, Batocera's rendering |
|---|---|---|---|
| images | min `GL_LINEAR`, mag `GL_NEAREST` | min `GL_LINEAR`, mag `GL_LINEAR` when created `linear`, else `GL_NEAREST`; no mipmaps | the same, per draw |
| font atlases | min and mag `GL_NEAREST` | created `linear`: both `GL_LINEAR` | both `GL_LINEAR` |

The images Batocera creates `linear`: `ImageComponent`s with
`setIsLinear(true)` or a theme's `linearSmooth` (the system carousel's
logos, `CarouselComponent`'s logos of `imageSource` `image`, the help
icons, `GuiMsgBox`'s image, `GuiInputConfig`'s icons, the scraper's
result thumbnail), nine-patches, the rating stars, the controller
activity icons, and a video's texture with `linearSmooth`. Batocera keys
its texture cache on the flag (one texture per path and filter); here the
texture is shared and the filter is a property of the draw:
`renderer::set_texture_linear(true)` after binding the texture marks the
draw (`DrawCmd::smooth`); every `bind_texture` resets it, and it is
ignored with ES's rendering.

Per renderer:

* **GL 2.1 / GLES 2.0** (`backend/gl.rs`): a texture's GL name remembers
  which filters it has (ES's or `GL_LINEAR` both ways); binding it for a
  draw of the other kind sets `GL_TEXTURE_MIN_FILTER` and
  `GL_TEXTURE_MAG_FILTER` (two `glTexParameteri`, only when the kind
  changes: never with ES's rendering). Batches split where the kind
  changes. GPU cost: none measurable (the GPU filters anyway).
* **Legacy GL 1.4 / GLES 1.0** (`backend/gl_legacy.rs`): the same with
  `glTexParameterf`.
* **Vulkan** (`backend/vulkan`): two more samplers (`GL_LINEAR` both ways,
  clamped and repeated); a texture gets a second descriptor set the first
  time it is drawn filtered (none with ES's rendering).
* **Software renderer** (`renderer/software.rs`): positions were already
  sampled at pixel centers with GL's fill rules, so sub-pixel quads land
  where GL puts them. A filtered draw (`cmd.smooth`) of an RGBA texture
  below two texels per pixel, magnified included, takes the `GL_LINEAR`
  path that minification between one and two texels per pixel already
  had (8-bit weights as llvmpipe, the vectorized row and column passes);
  above two, the box-filtered mip levels as before. Font atlases are
  filtered at any scale, by the same arithmetic on alpha bytes (spans:
  `rect_spans`; rotated quads: `triangle`). A quad whose pixel centers
  fall on texel centers (a texture drawn at its size on whole pixels:
  glyphs, most images) samples one texel: it keeps the nearest loops,
  bit for bit, so text and unscaled images cost nothing more.

Costs (software renderer, callgrind on the PC, rasterizer instructions;
DE10-Nano at 600 M instructions per second): measured with the wave 6 harness on
`large-startup-batocera`, `menus-batocera` and `gamelist-grid-batocera`
(Batocera's carbon), before and after, the `renderer::software`
functions' own instructions divided by the pixels they drew (perf-stats)
per phase:

| Scenario / phase | Instructions per drawn pixel |
|---|---|
| `large-startup-batocera` / settle (the system view: carbon's SVG logos at sub-pixel carousel positions, filtered) | 455.5 -> 544.7 |
| `menus-batocera` / main-menu, submenu, option-popup, msgbox, text-entry, close (nine-patch frames and button labels filtered; the rows' text on texel centers) | 385.3 -> 378.3, 320.8 -> 313.5, 299.4 -> 299.6, 317.5 -> 312.4, 293.3 -> 291.8, 288.5 -> 290.7 (unchanged within the runs' noise) |
| `gamelist-grid-batocera` / list-steps, list-hold, list-pages, list-back | 300.9 -> 295.5, 280.5 -> 297.8, 304.3 -> 310.3, 285.2 -> 312.1 |

(These counts include the dirty-rectangle bookkeeping and the frame copy
the profiling build attributes to the rasterizer, so they are larger
than the spans-only figures of the [native backend notes](backend-native.md).)
DE10-Nano estimate (600 M instructions per second): menus unchanged; a
grid frame 0 to 10 % more rasterizer work (at most about 2 ms of a 24 ms
scrolling frame); the system view's start-up phase 7 % more rasterizer
instructions in all (910 M -> 973 M for the same screens), about 20 %
more per drawn pixel where the carousel's logos are redrawn filtered:
the logos' own pixels cost what minified ones already did (the
`bench_spans` system view: 63.8 M instructions per frame sampled
nearest, 70.4 M filtered), so a carousel step costs about 10 % more,
the price of drawing Batocera's filtered, unrounded logos without a
GPU; static screens unchanged (nothing redrawn). The filtering runs only on `smooth` draws off texel
centers; RetroPie themes: unchanged (no `smooth` draw).

Comparison with Batocera 43.1 (a local build of 2c29a330e, GL through
llvmpipe, against the software renderer, NeoGeo theme at 1280x720,
the system view and the game list, regions without video or clock: the
left carousel logo, the help panel image, the top-right header image,
the "select a system" image, the game list's header, list frame, rating
stars and players count). Pixels differing by more than 2 % (ImageMagick
AE, fuzz 2 %), before -> after:

| Region | Software renderer | GL 2.1 (llvmpipe) |
|---|---|---|
| system view, carousel logo (620x200) | 1,651 -> 1,610 | 1,646 -> 1,602 |
| system view, help panel (620x105) | 1,272 -> 1,061 | 1,260 -> 1,047 |
| system view, header (520x125) | 2,220 -> 1,338 | 2,204 -> 1,265 |
| system view, "select a system" (460x75) | 1,366 -> 1,048 | 1,364 -> 1,047 |
| game list, header and list frame | 0 -> 0 (2 -> 2 in the frame) | 0 -> 0 |
| game list, help panel (620x105) | 1,532 -> 1,478 | 1,522 -> 1,466 |
| game list, rating stars (200x70) | 122 -> 0 | 122 -> 0 |
| game list, players count (80x80, text) | 101 -> 101 | 101 -> 101 |

The carousel logo now sits on the same rows as Batocera's (it was half a
pixel lower, rounded) and the stars are identical.

Batocera loads every image larger than its component's maximum size
rescaled to it with a box filter (`ImageIO`, `FreeImage_Rescale(...,
FILTER_BOX)`, the `OptimizeVRAM` of its `TextureData`)[^batocera43-imageio][^batocera43-texturedata],
then filters the rescaled texture. That load-time rescale is ported
(FreeImage's arithmetic, byte for byte: see the [resources
notes](core-resources.md), "Batocera's load-time rescale"); the
same regions, after the rendering mode above -> with the rescale:

| Region | Software renderer | GL 2.1 (llvmpipe) |
|---|---|---|
| system view, carousel logo (620x200) | 1,610 -> 0 | 1,602 -> 0 |
| system view, help panel (620x105) | 1,061 -> 7 | 1,047 -> 0 |
| system view, header (520x125) | 1,339 -> 1,339 | 1,265 -> 1,265 |
| system view, "select a system" (460x75) | 1,048 -> 334 | 1,047 -> 0 |
| game list, help panel (620x105) | 1,478 -> 429 | 1,466 -> 423 |

Remaining differences: the system view's header art (not rescaled:
columns of a sub-pixel position) and part of the game list's help panel;
text layout differences (the players count of the game list) are not
rendering.

Tests: `batocera_rendering_keeps_sub_pixel_positions_and_linear_textures`
(renderer), `smooth_quads_magnify_like_gl_linear` (exact GL weights, RGBA
and alpha, and texel-centered quads drawn exactly),
`smooth_spans_draw_what_the_general_loop_draws` (2,000 random filtered
RGBA and alpha quads, spans against the general loop, bit for bit), the
random quads of the other span tests filtered one time in four,
`batocera_rendering_keeps_fractional_sizes_and_vertices`
(`ImageComponent`), `samplers_cover_filter_and_wrap_combinations`
(Vulkan).

## Files

| File | Content |
|---|---|
| `src/core/components/theme_ext.rs` | `ThemeExt` (Batocera's `GuiComponent` members), the `Themed` trait (`getProperty` / `setProperty` / element application), the type registry, shared properties, themed children, bindings (`update_bindings`, `BoundComponents`, `WithGlobals`), storyboard control, `instantiate_template` |
| `src/core/components/storyboard_animator.rs` | `StoryboardAnimator` / `StoryAnimation` |
| `src/core/components/system_status.rs` | battery (`/sys/class/power_supply`) and network (`/proc/net/route`) state, cached 10 s |
| `container_component.rs`, `stack_panel_component.rs`, `rectangle_component.rs`, `clock_component.rs`, `battery_text_component.rs`, `battery_icon_component.rs`, `network_icon_component.rs`, `screen_shader_component.rs` | the new element types |
| `image_component.rs`, `text_component.rs`, `nine_patch_component.rs`, `date_time_component.rs`, `web_image_component.rs` | Batocera's properties of the existing types |
| `image_grid_component.rs` | `<itemTemplate>` instances replacing the tiles |
| `src/core/renderer/effects.rs` | screen effects, image bake kernels, text glow, blur, `MenuBackgroundShader`, `MenuShaderLayer` (menu frames), `PictureEffects` (video pictures) |
| `src/core/resources/font.rs` | `build_text_cache_ex` / `TextCache::set_colors`: the glyphs of `extraTextColor` |
| `video_component.rs`, `video_vlc_component.rs`, `src/core/video/decoder.rs`, `ffmpeg.rs` | video `roundCorners` / `saturation` / `<shader>` applied to the pictures, `minSize` crop, `linearSmooth` |
| `menu_component.rs` | `MenuFrameShader` (the `menuShader` layer under a menu or popup frame); the themed frame, title, rows and arrow |
| `menu_theme.rs` | the bridge from `theme_data::menu` (`MenuTheme::from_data`, `themed`, `apply_frame`, the themed fonts) |
| `component_list.rs` (`render_themed`), `component_grid.rs`, `button_component.rs`, `switch_component.rs`, `slider_component.rs`, `option_list_component.rs`, `text_edit_component.rs`, `busy_component.rs`, `async_notification_component.rs`; `GuiComponent::set_menu_color` and its overrides (texts, images, controls, description entries, date editors) | the controls' menu look |
| `src/core/guis/` (`gui_msg_box.rs`, `gui_text_edit_popup.rs`, `gui_text_edit_popup_keyboard.rs`, `gui_detect_device.rs`, `gui_input_config.rs`), `src/app/guis/` (`gui_menu.rs`, `gui_meta_data_ed.rs`, `gui_game_scraper.rs`, `gui_save_state.rs`, `gui_info_popup.rs`), `volume_info_component.rs`, `async_notification_component.rs` | themed frames, titles and texts; the `menuShader` layer under the popups, the scrapers, the save-state picker and the metadata editor |
| `src/app/guis/` option menus (`gui_settings.rs`, `gui_menu.rs`, the collection, random collection, screensaver, game list options and filter menus, `gui_scraper_start.rs`, `gui_file_browser.rs`, `gui_game_options.rs`, the RetroAchievements menus), `src/app/components/scraper_search_component.rs`, `option_list_component.rs` | Batocera's layout (`menu_position`, full-screen menus, title images) and the menu theme's fonts and colors |
| `src/core/renderer/mod.rs`, `software.rs` | `push_screen_effect`, `capture_frame`, `record_offscreen` / `record_offscreen_into`, `rasterize_recorded`, `software::rasterize` / `rasterize_area`, the effect-aware present |
| `src/core/backend/fbdev.rs` | `Blitter::set_screen_effects`: effects folded into the framebuffer copy |
| `src/core/resources/texture_resource.rs` | `TextureResource::baked`: cached baked variants counted in `MaxVRAM`; share ids (`shared`); animation frames (`set_frame_pixels`) and their memory |
| `src/core/resources/animated_image.rs` | `.gif` / `.apng` animations decoded frame by frame (`gif` and `png` crates) |
| `src/core/components/image_playlist.rs` | `M3uPlaylist`, the playlist state of an image |
| `src/core/components/grid_tile_component/batocera.rs` | the grid tile's `gridtile.*` sub-elements |
| `src/core/components/video_component/batocera.rs`, `src/core/video/mod.rs` (`create_extra_video_component`), `src/app/system_random_playlist.rs`, `src/app/views/system_view.rs` | `video` extras and themed children, their properties, storyboards and playlists, the system view's selected video |
| `resources/shaders/*` | the shader files themes name (`:/shaders/grayscale.glsl`...), written for MiSTerStation so the paths resolve; the software renderer applies the effects natively |

## Component model

| Batocera | MiSTerStation |
|---|---|
| `GuiComponent` members (`mPadding`, `mScreenOffset`, `mClipRect`, `mClipChildren`, `mScaleOrigin`, `mBindingExpressions`, `mStoryBoards`, `mStoryboardAnimator`, `EXTRACHILDREN` children) | `ThemeExt`, boxed in each component (`Option<Box<ThemeExt>>`) |
| `getProperty` / `setProperty` | `Themed::get_property` / `set_property`, values as `PropValue` (= `AnimationValue`) |
| `dynamic_cast<...>` on any component | `theme_ext::as_themed` (a registry of casters, one per registered type) |
| `ThemeData::createExtraComponent` | `theme_ext::create_component(type)` (`register_kind` also registers the `makeExtras` factory) |
| `getTransform` with screen offset and scale origin | `ThemeExt::pre_transform`: one translation before ES's transform (translations commute) |
| `loadThemedChildren`, `applySelfTheme` | `load_themed_children`, `apply_child` (client rectangle, default `pos 0 0`, `size 1 1`) |
| `TextComponent` subclasses (`ClockComponent`, `BatteryTextComponent`), `ImageComponent` subclasses (`BatteryIconComponent`, `NetworkIconComponent`, `WebImageComponent`) | wrappers holding the text / image; their `ThemeExt` is the inner component's |

`GuiComponent` (`src/core/gui_component.rs`) is unchanged: the shared
properties live in `ThemeExt`, which each Batocera-aware component renders
itself (pre-transform, `clipRect`, children in the client rectangle).

## Properties rendered

| Type | Properties | Notes |
|---|---|---|
| all | `x y w h padding scale scaleOrigin opacity offset offsetX offsetY clipRect clipChildren onclick visible` | `offsetY` relative to the parent's height (Batocera quirk kept); opacity replaces the children's (ES's rule, C27) |
| `image` | `minSize reflexion reflexionOnFrame horizontalAlignment verticalAlignment roundCorners saturation flipX flipY autoFade linearSmooth shared <shader>`; `.gif` / `.apng` / `.m3u` paths | effects baked (below); `saturation` keeps values above 1; bound `path` set by bindings; playlists (below) |
| `gridtile` | `selectionMode imageSizeMode reflexion`, the `gridtile.*` sub-elements | grid tiles (below) |
| `text`, `datetime`, `clock`, `batteryText` | `glowColor glowSize glowOffset verticalAlignment multiLine padding emptyTextDefaults extraTextColor reflexion reflexionOnFrame autoScroll singleLineScroll autoScrollDelay autoScrollSpeed` | glow and reflection baked, marquee and its vertical fades (below) |
| `ninepatch` | `color centerColor edgeColor cornerSize animateColor animateColorTime` | color pulse at 30 Hz (below) |
| `video` | `roundCorners saturation minSize linearSmooth <shader>` (and the properties of the [video notes](batocera-screensaver-video.md)) | applied to each picture by the player (below) |
| `container` | children, `clipChildren` | |
| `stackpanel` | `orientation reverse separator` | layout on theme, size and binding changes only |
| `rectangle` | `color borderColor borderSize roundCorners` | spans built once per size/style; opacity does not modulate the fill (Batocera quirk) |
| `clock` | `ClockMode12`, `DrawClock` | text changes once a minute; the loop is woken at the next minute (`power_saver::wake_in`), no timer |
| `batteryText`, `batteryIcon` | `incharge full at75 at50 at25 empty`, `ShowBattery` | Batocera's default battery icons are not bundled |
| `networkIcon` | `networkIcon planemodeIcon path`, `ShowNetworkIndicator` | connected = a default route |
| `screenshader` | `path` + uniforms | pointwise bundled shaders only |
| `webimage` | `path` (URL) | `WebImageComponent` |
| `imagegrid` | `<itemTemplate>` | one pooled instance per tile, bound by the view's binder |
| `textlist` | `lines opacity glowColor glowSize glowOffset extraTextColor extraTextSelectedColor scrollbarColor scrollbarSize scrollbarCorner scrollbarAlignment <itemTemplate>`; Batocera's row layout | rows from the top, camera scrolling, clipped at the box; templates, glow, extra colors, scrollbar, hover row (below) |

Settings read by these components come from the theme environment's
lookup (`ThemeEnvironment::setting`), which never creates settings.

## Bindings

`theme_ext::update_bindings(comp, source)` is Batocera's
`BindingManager::updateBindings`: built-in elements are skipped, each bound
property is resolved with the type of the `batocera` element map
(`STRING`/`PATH` text, `FLOAT`, `COLOR`, `BOOLEAN`, through
`Binding::resolve_*`) and set with `set_property`; storyboard animations
get their `enabled` expression; themed children follow; a stack panel
re-lays out. `WithGlobals` answers the `global` namespace (`help`,
`clock`, `architecture`, screen size and ratio, `vertical`, `battery`,
`batteryLevel`, `network`, `ip`; `cheevos`, `netplay` are empty at this
layer) and `settings` (the environment's lookup), after the view's source.

`{global:ip}` (upstream 44d7861a[^upstream]): `system_status::ip_address`,
Batocera's `queryIPAddress` as fixed upstream (the links that are up and
running, loopback excluded, whatever their names; IPv4 first, a
configured address before a link-local `169.254/16` one, then a global
IPv6 address), cached 10 s. The first time a theme binds it, the
kernel's network change reports are opened (`theme_ext::global_ip`, a
netlink route socket the main loop's wait watches; Batocera's watcher
thread polls instead); a report reads the address again and, when it
differs, bumps a generation that the system view and the game list
views compare on their update (`BoundComponents::is_stale`, two
thread-local reads, nothing without bound extras) to bind the shown
extras again. Free when unused: nothing is opened for a theme that does
not bind `ip`; once opened, the socket stays open (a theme change does
not close it).

A property the element map does not list is typed by the component's
`get_property`, as Batocera types every binding by `getProperty`: an
image's `<shader>` properties are bound as `shader.*` (`Themed::add_bindings`,
Batocera's `ImageComponent::applyTheme`[^batocera-image]), so carbon's
`Icons` tiles enable their grayscale shader only for games tagged NOT
WORKING, BUGGY or SLOW[^carbon] (unbound, `shader.enabled` kept its default,
true, and every tile was gray). A bound uniform starts empty
(`parseCustomShader`); a color uniform (its name contains "color",
Batocera's `isColorProperty`) is bound and stored as a color.

`BoundComponents::collect(&extras)` keeps the components that have
bindings when a view is themed, so a cursor change visits only those.
File tests in expressions (`exists()`) use the process-wide `exists`
cache.

## Storyboards

`StoryboardAnimator` follows Batocera's timing: initial values saved at
the first update and restored by `stop`, missing `from` / `to` read from
the component, `begin` delays, `repeat`, `autoReverse`, `repeatAt`, frames
over 500 ms skipped. The storyboard of event `""` is selected when the
theme is applied and started by `on_show`; `play_storyboard(comp, event)`
starts another (`activate`, `deactivate`, `open`, `scroll`...). A running
animator holds the power saver (`power_saver::hold`) and releases it when it
ends: an element without a running storyboard costs one `None` test per
update.

Batocera bug fixed: a storyboard containing a disabled animation never
ended (and kept the power saver paused); disabled animations count as
finished.

Infinite storyboards (`repeat="forever"`, or an enabled animation
repeating forever: carbon's rotating backgrounds, animated covers and
`activate` pulses[^carbon]) never let the screen go idle. They advance at
most 30 times per second (`INFINITE_PERIOD_MS`, 30 ms: every second
refresh at 60 Hz; Batocera at every frame): the time of the frames in
between is accumulated and played at once, and those frames leave the
display list unchanged, so the software renderer draws nothing for them.
The step was 33 ms until 2026-12-12: two 60 Hz refreshes are 33.3 ms,
which the main loop's whole-millisecond ticks count as 32 to 34 (its
wake-ups jitter; a loop paced by its 16-ms frame period always counts
32), so a step waited for a third refresh about every other time (on the
MiSTer's menu core, Alekfull-ARTFLIX's animated system view at about 20
steps a second, unevenly; test `infinite_storyboards_step_every_second_refresh`
replays the loop on a paced 60 Hz display, see the [motion frame
study's tenth round](../research/main-thread-motion-frame.md)). The first update (the initial values) is
not delayed, so nothing flashes at its theme value. Storyboards that end
are not capped.

## Item templates

`theme_ext::instantiate_template(theme, template, size)` builds a
`container` holding the template's elements. `ImageGridComponent` creates
one instance per tile when a `batocera` theme's `imagegrid` has an
`<itemTemplate>`, re-binds an instance only when its tile shows another
entry (`set_item_template_binder`: the view binds the entry; the
grid keeps the binder whether its theme has a template or not, since the
view sets it when it is built, before its theme is applied), plays
`activate` / `deactivate` on selection changes, and draws the instances
instead of the tiles (selected last).

The selection storyboards are Batocera's
`GridTileComponent::handleStoryBoard`[^batocera43-gridtile]
(`theme_ext::handle_template_storyboard`): `activate` (or `deactivate`),
else the default storyboard, on the instance and on every visible themed
child at any depth (`enumerateExtraChildrens`: carbon's selection frame is
a nine-patch two containers down, its picture's `color` and its video's
`enabled` / `opacity` / `scale` are animated on the image and the video),
first frame applied (`update(0)`); a child without either replays its
`scroll` storyboard when deactivated, and a tile staying unselected
replays `scroll`. They follow the tiles: on `updateTiles` when the
selected states are updated, and on the cursor change of an animated grid
(the old and new tiles at once, as Batocera's `setSelected`). The grid's
`update` deselects finished storyboards keeping their last values
(`deselectStoryboard(false)`); `on_show` / `on_hide` show and hide the
instances (a selected one plays `activate`, a hidden selected one stops
its storyboards), and the top window and screensaver changes reach them
(a `container` forwards both to its themed children), so the selected
tile's video plays only while the list is shown and on top. Text lists (below) and carousels
live in the application layer. `select_template_storyboard`,
`start_template_storyboard` and `play_template_activation` are
`CarouselItemTemplate`'s storyboard calls (the instance and its themed
children), `template_binds` finds a bound expression in an instance.

## Text lists

`app::components::text_list_component` renders a `batocera` theme's
`textlist` with Batocera's layout (`TextListComponent::render`[^batocera43-textlist],
`render_batocera`), and so does any theme on a Batocera installation
(owner's decision: `installation::is_batocera()`, checked when the theme is
applied); elsewhere RetroPie themes keep ES's render, which shares the row
drawing (text, favorite and entry icons, marquee):

* the rows start at the top of the box: row `i` at `i x rowHeight -
  cameraOffset`, where the camera (`updateCameraOffset`) centers the
  cursor's row, `rowHeight x cursor + (rowHeight - height) / 2`, clamped
  to 0 and to the list's height minus the box's, 0 when the list fits.
  Partial rows show at both edges while scrolling (ES scrolls whole rows,
  `viewportTop`, and centers the rows that fit vertically in the box);
* rows are clipped at the box itself (`getScreenRect(trans, mSize)`,
  rounded), not inside the horizontal margins: a long name reaches the
  box's edges, the margins only place the text (with NeoGeo, names reach
  the frame as in Batocera);
* the selector is drawn under the cursor's row, inside the clip, at the
  row's position plus `selectorOffsetY` (ES: before the clip, from the
  viewport's top);
* `lines` (Batocera's `mLineCount`): the box holds that many rows
  (`rowHeight = height / lines`), the selector is a row tall (set before
  `lineSpacing` and `selectorHeight`, which still override it) and each
  text is centered vertically in its row, truncated to whole pixels;
* the camera is computed for each frame from the cursor (Batocera updates
  it on cursor and size changes: the same value, also right after a font
  or list change); `UseFullscreenPaging` pages by the rows shown.

Cost: a few float operations per frame for the camera instead of
`viewportTop`; the same rows drawn.

The rest of Batocera's `TextListComponent`[^batocera43-textlist], with a
`batocera` theme. Its state is a box (`TextListBatocera`) allocated only
when the element uses `glowColor`, `extraTextColor`,
`extraTextSelectedColor`, `scrollbarColor` or an `<itemTemplate>` (or a
hover row is set): other lists pay one `None` test per row.

* `<itemTemplate>` (carbon's basic view: a rounded selection background
  and name, genre, publisher and stars texts per row): each row is drawn
  as an instance of the template (`theme_ext::instantiate_template`,
  the box's width, a row tall, scale origin 0), without selector, from
  two rows above the visible ones to two below. An instance is made the
  first time its row is drawn, bound by the view's binder
  (`set_item_template_binder`: the game list binds the game with the
  row's name as `{grid:label}`, the favorite mark dropped when the
  template binds `{game:favorite}`, as `CarouselItemTemplate`), given the
  list's opacity and showing state; the cursor's plays `activate` (else
  its default storyboard). On cursor or cursor state changes the new
  cursor's instance plays `activate` and the previous one's `deactivate`
  (`playDefaultActivationStoryboard`); shown instances are updated each
  frame, rows leaving the drawn range are hidden (`onHide`, invisible),
  shown again when they come back; `on_show` / `on_hide` and
  `set_opacity` reach them. Only lists of bindable objects get templates
  (Batocera's `getBindable`): without a binder the rows stay texts.
* Glow (`glowColor`, `glowSize` default 2, `glowOffset`): Batocera draws
  each row's text 8 x `glowSize` more times per frame (4 times at twice
  the alpha for a size of 1 without offset). Here the text's coverage is
  rasterized once when the row is first drawn and the ring of copies
  composited into an alpha layer (`effects::glow_alpha`, as the text
  glow), drawn as one quad under the text (and under the marquee's
  copy) in the glow color, the list's opacity as its alpha. The layers of
  the rows no longer drawn are dropped (the drawn rows' only); a font,
  case or theme change drops them all. The bake moves each covered pixel
  of the text onto the layer through the ring's offsets, one offset after
  the other (`effects::glow_alpha`), instead of every pixel of the layer
  gathering the offsets that reach it: a pixel of the layer gets the same
  compositing steps in the same order, so the same bytes (the test
  `glow_layer_is_the_ring_of_copies_of_the_reference` compares it with the
  gathering version over random coverages, sizes and alphas), for the work
  of the covered pixels, a fifth to a tenth of a row's: 2.15 -> 0.47 ms
  on the PC and 17.1 M -> 5.9 M ARMv7 instructions (qemu) for a 700 x 50
  row of size 2 (`bench_glow_alpha`, insn guard key `glow_alpha`), which the carbon-batocera list pays on the main thread
  for each row entering (15 rows when the list opens) at the DE10-Nano's
  glow size of 2.
* Extra colors (`extraTextColor`, `extraTextSelectedColor` on the
  cursor's row): the texts are built with their `(...)` and `[...]`
  glyphs marked and recolored with `TextCache::set_colors`; without an
  extra color for the row, `setColor`. A row is recolored only when its
  color, its selected state or the list's opacity changed (a byte in the
  entry data's padding: no memory per entry).
* Scrollbar (`scrollbarColor` enables it, `scrollbarSize`,
  `scrollbarCorner`, `scrollbarAlignment`: `ScrollbarComponent`'s
  `apply_theme_element`, Batocera's `fromTheme`[^batocera43-scrollbar]): drawn last, along the
  box (`setContainerBounds` with the list's position), the rows' height
  as its range and the first drawn row's top as its position; it shows on
  cursor changes and `on_show`, stays 1.5 s and fades out in 0.35 s, the
  main loop woken for its steps (`next_change_in`, `power_saver::wake_in`).
  Square ends, as the menus' bar.
* Mouse hover row (`mHotRow`, `set_hot_row`): a row other than the
  cursor's gets the selector's colors at a tenth of their opacity, a row
  tall, at `selectorOffsetY`. Nothing sets it yet: mouse and touch input
  come later; `row_at(parent_trans, x, y)` (Batocera's `hitTest` rows,
  for the visible rows only) gives the row under a screen point for them.
* Opacity (`opacity`, read by Batocera's `GuiComponent::applyTheme`, and
  `set_opacity`): fades the selector rectangle and image, the hover row,
  the texts and extra colors, and the glow; template instances take it.
  ES's render (RetroPie themes elsewhere) ignores it, as ES.

Costs, measured with the profiling harness's `gamelist-basic-batocera`
and `gamelist-detailed-batocera` (carbon at 1280x720, software renderer,
callgrind, against the same build drawing plain rows; see the
[performance baseline](../research/performance-baseline.md)):

* Templates: each row entering the drawn range is made and bound once
  (about 12 M x86-64 instructions with carbon's five-element template,
  its texts' caches included: 10-15 ms on the DE10-Nano); while frames
  run, each drawn row records its instance's elements (an idle frame 323
  k -> 586 k instructions, about 0.4 ms on the A9; with the power saver
  no idle frame runs); a step 47 M more instructions than plain rows.
  Memory: the instances of at most the drawn rows plus a page on each
  side (carbon: about 30); Batocera keeps one per entry ever shown.
* Glow: one bake per row entering (coverage rasterized offscreen, then
  the ring composited: about 10 M instructions for carbon's size 1 at
  720p, a 600x40 alpha layer of 24 KB; size 2 at 360p on the DE10-Nano
  about 15 ms), then one blended quad per row when redrawn (Batocera:
  8 x `glowSize` text draws per row per frame); layers of the drawn rows
  only.
* Extra colors: one flag per glyph when a text is built; recolored on
  color, selection or opacity changes only.
* Scrollbar: one rectangle when shown; a wake-up when its fade starts,
  one per frame while it fades (350 ms).
* Hover row and opacity: a test per row; the opacity a multiplication per
  color.
* Unused: one `None` test per drawn row, no memory (the extra color key
  sits in the entry data's padding).

## Text: marquee, reflection, extra color

Batocera's `TextComponent`[^batocera-text], for `batocera` themes (a
RetroPie text holds `bato: None` and never reaches this code).

* **Marquee** (`autoScroll` `horizontal` / `vertical` / anything else
  none, `singleLineScroll` taking precedence, `autoScrollDelay` default
  6000 ms and at least 0, `autoScrollSpeed` default 150 ms and at least
  10): a new text, `on_show` and `setAutoScroll` restart it at
  `-autoScrollDelay + autoScrollSpeed`.
  * horizontal: the line is kept whole (no "...", no wrapping unless
    `multiLine` is `true`) and aligned to its start when it overflows;
    after Batocera's own 1 s, it scrolls at `0.247 x` the width of the
    alphabet per second by its length plus 1.5 s of gap, a copy following
    it, then starts over;
  * vertical: the wrapped lines scroll up one pixel every
    `autoScrollSpeed` ms after the delay, stay 6 s at the end, then start
    over. The length scrolled is Batocera's `mTextLength`, the whole text
    wrapped at the box's width (measured once per text), even when the
    box shows one line (Batocera quirk: that line then scrolls up out of
    the box, as the Batocera game list description does).
  * A one-line text with a marquee (either way: `multiLine` false, or a
    box too short for two lines) is never abbreviated with "...": its
    first line is kept whole and clipped to the box (Batocera abbreviates
    only texts without a marquee).
  * The text is clipped to its box while a marquee is set (unrotated).
  * Vertical fades (Batocera's `vscrolleffect.glsl`, `s_forcetop` =
    `s_forcebottom` = 4): the alpha of a vertical marquee is multiplied by
    `top / 4` over the 4 px under the top of its text area and by
    `(height - top) / 4` over the 4 px above the box's bottom (`top` the
    text's y less the marquee offset, `height` the box's). Each drawn
    frame, the text (and the glow layer) is recorded in its own
    coordinates into a list the component keeps
    (`renderer::record_offscreen_into`), glyphs outside the box are
    dropped, glyphs crossing a band are cut at the bands' edges with their
    alpha scaled there, and the vertex colors ramp it linearly in between:
    the shader's value at every pixel center. No allocation once the
    buffers have grown; the GPU backends draw the same quads.
    The text width and the speed are taken from the cache and computed once
    per text / font (Batocera measures both every frame); an update with
    nothing to scroll allocates nothing. Each step asks the main loop for
    the frame of the next one (`power_saver::wake_in`), so a marquee keeps
    moving on an idle screen without a timer.
  * Storyboards drive it: `singleLineScroll` (bool), `autoScroll`
    (string, `false` = none), `autoScrollDelay`, `autoScrollSpeed`.
* **Reflection** (`reflexion` near / far alpha, `reflexionOnFrame`): the
  glyphs mirrored around the bottom of the text's line box (of the box with
  `reflexionOnFrame`), their alpha going from `reflexion.x` at the glyphs'
  bottom to `reflexion.y` at the line's top, times the text alpha (and the
  component opacity once more at the far end, as Batocera and the image
  reflection compute it). The glyphs' coverage is rasterized once per text
  into an alpha texture; each frame draws one quad with the gradient in
  its vertex colors (Batocera recolors and redraws every glyph each frame,
  allocating its vertex array).
* **Extra color** (`extraTextColor`): the glyphs of the `(...)` and
  `[...]` segments (brackets included) drawn in it. The font marks them
  when the cache is built (`Font::build_text_cache_ex`, one byte per glyph,
  only for texts with an extra color) and `TextCache::set_colors` recolors
  them on color or opacity changes. Like Batocera, an element without
  `extraTextColor` keeps the previous one.

## Nine-patch color pulse

`animateColor` (default white) and `animateColorTime` (ms)[^batocera-ninepatch]:
the edge and center colors are mixed with `animateColor` by
`|time - t| / time`, `t` going from 0 to `2 x time` and around: the pulse
starts at `animateColor`, reaches the theme colors at `time` and comes
back. `update` recolors the 54 vertices at most every 30 ms (30 Hz, the
infinite storyboards' step;
Batocera recolors them in every `render`) and asks the main loop for the
next step. Carbon pulses the selected grid tile's background this way
(`gridtile.background:selected`, owned by the grid tile's port);
`NinePatchComponent::set_animate_color` / `set_animate_timing` are what it
calls. An `animateColorTime` of 0 stops the pulse.

A theme's nine-patch lays its patches out inside its padding
(`buildVertices`[^batocera-ninepatch]: sizes less the padding, positions
from it), a negative padding drawing them outside the component, and
rebuilds them when the padding changes (`Themed::on_padding_changed`,
from the theme, a storyboard or `setProperty`): carbon's `Icons` selection
frame has a padding of -2, -15 while selected. Without a path (sized
before its theme gives one) it builds nothing and logs nothing.

## Ratings

A `batocera` theme's rating[^batocera43-rating] tints its unfilled stars with
`unfilledColor` (else its `color`; ES colors all ten triangles with
`color`), ends the stars at its right edge with `horizontalAlignment`
`right` (`left` and `center` start them at the left) and takes a fixed
`value`. Carbon's game bar draws the unfilled stars with the filled star's
image in grey[^carbon]: they were yellow, five filled stars for every game.

## Image playlists and `shared`

Batocera's `ImageComponent::setImage`[^batocera-image] turns some paths
into playlists[^batocera-playlists]; here only for images of `batocera`
themes (a theme element of the dialect, or an image its owner gives
Batocera's behavior: `enable_batocera`, the grid tiles' images). A
RetroPie theme's image shows a `.gif`'s first frame, as ES; so does a
`webimage` (Batocera's `allowMultiImagePlaylist` false).

* **Animations** (`.gif`, `.apng`, any case; files of two frames or more):
  `resources::animated_image` keeps the file's bytes and decodes one frame
  when it is due (the `gif` and `png` crates `image` already builds, into
  reused buffers), composited on a canvas (disposals, APNG blending) that
  is copied into one texture (`Texture::update` once uploaded). Each frame
  shows for its own delay (0: 100 ms, as Batocera); the animation loops
  forever; loading is synchronous and the image doesn't fade in
  (Batocera's `setAllowFading(false)`, kept for the image afterwards).
  Setting the same file again keeps the running animation. Hidden
  (`onHide`: the system view's other systems, a closed view), an
  animation releases its texture's pixels and its frame buffer; it keeps
  the canvas, the decoder and the "restore to previous" area, so it goes
  on from the same frame, its texture set again from the canvas at its
  next draw (the same pixels; a copy, not a decode). With Animatics-DX's
  35 GIFs of 16 systems, the animations counted 55.3 MB under `MaxVRAM`
  and their textures 23.6 MB; once their systems were left, 32.0 MB and
  only the shown system's textures.
* **`.m3u` lists**: one image per line, relative to the list's folder,
  kept if it exists; `#RANDOM`, `#RESETONSHOW` (a new image each time the
  image is shown), `#EXT-X-TARGETDURATION:<ms>` (default 10000), `##`,
  `;` and `//` comments. The textures of the images shown are kept by the
  image (Batocera's `mPlaylistCache`), their pixels subject to `MaxVRAM`.
* A playlist advances only while its image is drawn: the draw asks the
  main loop for the frame of the next change (`power_saver::wake_in`), the
  update decodes or loads it; an image that is not drawn (hidden, another
  view) decodes, loads and wakes nothing. `onShow` restarts the time.
* **`shared`** (default true): `false` gives the image textures of its own,
  shared only with the images of the same element name (Batocera's
  `shareId` = tag; themed children and template elements: the element),
  so an `OptimizeVRAM` bound isn't merged with the other images of the
  file. The texture map key carries the share id (0: shared).

### Animated GIFs in the system view: timeline (Animatics-DX, 2026-11-29)

What happens between a key and a system's GIFs animating, measured on
the PC (Xvfb, 1920x1080, software renderer, `MaxVRAM` 128, 16 systems,
the theme's default `wheel-animatics` view and `snap legacy`
background, temporary trace points in the animation, the texture loader
and the system view):

| Step | When (PC) | Whose |
|---|---|---|
| Every system's GIFs read and their first frame decoded | at start-up, when the view is built (35 GIFs: 93-114 ms in all, 21 ms for the 1920x341 `mountain.gif`) | ours, as Batocera (`setImage` decodes frame 0 at once, "Disable async for animated gifs") |
| Key to the cursor change | 4-45 ms (the frame being drawn) | ours |
| The selected system's extras shown, storyboards started | the same frame (`activateExtras`) | Batocera's |
| A GIF's first frame drawn | the next frame (13-44 ms after the key), or when its storyboard makes it visible: `avatar2.gif` (colecovision) at 536 ms (`opacity` to 1 at `begin="500"`), `avatar-hero.gif` (zxspectrum) at 1.5 s, the cow of `pc` at 24.5 s | the theme's |
| Its second frame | after the first frame's own delay (100-400 ms in this theme) | the theme's (the file's) |
| Next frames | each decoded when due, on the main thread: 0.04-3 ms for most, 10-21 ms for the large ones (`mountain.gif`, `avatar-kyo.gif`) | ours |
| The selected system's PNG / JPEG extras (backgrounds, avatars moved by storyboards) | read by the loader thread after their first draw: 27-165 ms after the key (62 ms on average); with the neighbour preloading (see the [resources notes](core-resources.md)), in memory before the key | ours (Batocera preloads 2 systems on each side) |
| The carousel's move | 500 ms (`transitionSpeed`; `instant` extras) | the theme's |

The GIFs themselves never waited for our loading: they are decoded at
start-up and kept. What came late after a key were the selected
system's other images, which Batocera reads ahead for the 2 systems on
each side; with Animatics-DX many of its "animations" are PNGs moved by
storyboards that start when the system is selected, so an image read
after the key missed the start of its own animation. Board estimate
(the PC-to-board ratio of about 7 of the [backend
notes](backend-native.md), decoders likely higher): those reads took
0.2 to 1.2 s after the key, now none; a large GIF's frame takes 70 to
150 ms, close to or above its delay, so such GIFs play slower than
their delays on the board (as on Batocera, which decodes each frame on
the main thread through FreeImage, composing the frames before it).

Board check (to be run; the estimate above is not measured): the
DE10-Nano binary with the frame log (`--features
mister-linux-update,music,ffmpeg,perf-stats`), built once before this
change (`ms-before`) and once with it (`ms-after`), copied with
`tools/theme-sweep/mister_board.py` to `/media/fat/gifcheck`; then, on
the board, with the menu core shown and Animatics-DX set in the
owner's home:

```sh
D=/media/fat/gifcheck
for B in before after; do
  /media/fat/Scripts/misterstation.sh --stop
  mkdir -p $D/$B; rm -f $D/$B/marks
  (setsid python3 $D/mister_board.py keyd $D/$B </dev/null >$D/$B/keyd.log 2>&1 &)
  sleep 1
  MS_DIR=/media/fat/misterstation MS_BIN=$D/ms-$B \
    MS_ARGS='--video fbdev --renderer software --no-splash' \
    MISTERSTATION_PERF_LOG=$D/$B/frames.tsv /media/fat/Scripts/misterstation.sh
  sleep 90   # start-up; on a game list: python3 $D/mister_board.py key $D/$B BackSpace
  for i in 1 2 3 4 5 6 7 8; do
    python3 $D/mister_board.py key $D/$B Down
    sleep 0.3
    python3 $D/mister_board.py shot > $D/$B/shot$i.raw
    sleep 4
  done
  echo quit > $D/$B/keys
done
/media/fat/Scripts/misterstation.sh --stop
```

Each `shotN.raw` is the screen 0.4 s after the Nth key (`fb_png` of
`theme_sweep.py` converts it): with `ms-before` the selected system's
backgrounds and avatars still missing in some, with `ms-after` none;
`frames.tsv` against `marks` gives the frames after each key and the
GIFs' frame rate.

Kept difference: an animation advances only while it is drawn
(Batocera's while its image is shown, drawn or not): a GIF that a
storyboard keeps transparent for its first 500 ms starts on its first
frame here, on its fourth in Batocera. The phase only; nothing is
decoded for an image nobody sees.

## Grid tiles

Batocera's `GridTileComponent`[^batocera-gridtile] themes the parts of a
tile through elements of the grid's view
(`grid_tile_component/batocera.rs`, `batocera` themes only; the tiles
read the grid's view, a custom view's name included, where ES's read
`grid`):

| Element | Part |
|---|---|
| `gridtile.background`, ninepatch `gridtile` (`:selected`) | the background: `path`, `color`, `centerColor`, `edgeColor`, `cornerSize` (px), `padding` (px, negative grows it), `animateColor`, `animateColorTime` |
| `gridtile.image` (`:selected`) | the image: themed (`ALL` but `PATH`), `pos` / `size` / `minSize` / `maxSize` / `origin` relative to the image area, `color`, `colorEnd`, `reflexion`, `roundCorners` |
| text `gridtile` or `gridtile.text` (`gridtile:selected`, `gridtile_selected`, `gridtile.text:selected`) | the label (the entry's name): `pos` (merges it over the image), `size`, `color`, `backgroundColor`, `glowColor`, `glowSize`, `fontPath`, `fontSize`, `singleLineScroll`, `visible` |
| `gridtile.marquee`, `gridtile.favorite`, `gridtile.cheevos`, `gridtile.overlay` (`:selected`) | images created only when themed: the game's marquee, the favorite and achievements flags, an overlay |
| `gridtile` `selectionMode` (`image`), `imageSizeMode`, `reflexion` | the background framing the image, the image's fit, its mirror |
| children of the default `gridtile` | drawn by z-index around the image; `activate` / `deactivate` / `scroll` storyboards follow the selection |

The grid's `showVideoAtDelay` (milliseconds; negative turns it off) gives
the tiles Batocera's per-tile video (`TileVideo`): the selected tile plays
its game's video after that delay, growing from its center (Batocera's
`size` effect), above the image (z-index 11), themed by a `gridtile` or
`gridtile.video` video element (its path aside). With `imageSizeMode
minSize` the video covers the image area (cropped, the image's
`roundCorners`) and the image is no longer drawn once it faded in; else
it fills the image's column. While it fades in, the `:videoplaying`
variants (`gridtile:videoplaying` or `gridtile.text:videoplaying`,
`gridtile.image:videoplaying`, `gridtile.marquee:videoplaying`,
`gridtile.overlay:videoplaying`; the favorite and achievements flags keep
their `:selected` ones, as in Batocera) are mixed in from the selected
ones (a cubic ease in), and used once it faded in. Deselecting the tile
(moving, the fastest scroll tier, a theme change) stops it. One video at
most decodes in the grid: the player is created when a tile with a video
is first selected, and only the selected tile is given its game's path
(`ImageGridObject::video_path`, looked up for that tile only: Batocera
gives every tile its path, checking each file exists); the other tiles
create, open and decode nothing.

The `:selected` values are mixed with the default ones by the selection
zoom. The `gridtile` properties ES has keep ES's rendering (decisions C18
to C20: the selected tile's size and colors, the padding and corner size
scaling, mixed background colors, no name on default images); Batocera's
layout uses them (the padding pair as a rectangle). Carbon's grid uses the
label, the favorite flag, `selectionMode image`, `imageSizeMode minSize`
and the selected background's pulse (`gridtile.background:selected`
`animateColor`, the nine-patch's pulse). The layout is computed when
something changes (selection zoom, image, label, flags), each setter
called only when its value changed; the parts drawn above the image are
ordered in a buffer kept between frames.

The grid's `autoLayout` with a zero axis (decision C17, B-ext):
Batocera computes the missing count from the other, the grid's
proportion (its themed `size`, else the screen's) and the cell's
`cellProportion` (default 1): rows = round(columns / proportion x cell),
columns = round(rows x proportion / cell). Carbon's `Icons` view
(`0 2`, `0.99`, a grid of 0.95 x 0.84 of a 16:9 screen) gets 4 columns of
2 rows, as in Batocera; ES ignores such a layout (the tiles keep the
gridtile's size). `batocera` themes only
(`image_grid_component::batocera_auto_layout`).

The grid itself, with a `batocera` theme, as Batocera's
`ImageGridComponent`[^batocera43-imagegrid]: its `zIndex` places it among
the view's elements (decision C15: ES's second `applyTheme` pass, for the
size, resets the z-index to the default; Batocera's applies the z-index
too and leaves the visibility the first pass set), a hidden grid draws
nothing, and the selected tile is drawn inside the grid's clip rectangle
(ES draws it last, unclipped). Alekfull-ARTFLIX's `CoinOps Details` view
puts its vertical strip of marquees (z-index 8) under the info panel's
bar (an image at 9); with ES's default z-index (20) the strip's tiles
were drawn over the panel.

### Grid groups

Upstream's groups (03b7455a, dcb152c7, df9d7ea1, 3f364cd4,
c61a936c)[^upstream-imagegrid], `batocera` themes only
(`image_grid_component::groups`, `order`):

* **Order**: `groupBy` puts the entries with the same property value
  together: the groups of `groupsAtStart`, the others alphabetically
  (ASCII case ignored), those of `groupsAtEnd`. `sortBy` orders them
  within a group (or the whole grid without `groupBy`): numbers as
  numbers, text naturally (`Game 2` before `Game 10`), missing values
  last in both directions, then the list's own order. The cursor follows
  its entry; the view's list of games (letters, random game) keeps the
  list's order.
* **Groups** need a vertical grid without `centerSelection`; otherwise
  only `sortBy` applies. Each has a header of `groupHeight` (a text
  themed by `<text name="gridgroup">`, or an instance of
  `<groupTemplate>`) and starts a new row, `groupSpacing` below the last
  one. The camera moves just enough to show the selected tile, with the
  header for a group's first row (250 ms).
* **Bands** (`groupBands`): one row per group, scrolled sideways by
  itself (200 ms); up and down keep the visible column; with an
  `autoLayout` its rows are the bands that fill the height, headers
  included, and the tiles keep their shape. The mouse drags a band
  sideways (the direction is decided after 8 px); the wheel moves by
  rows or bands.
* **System view**: its grid has them too ([views
  notes](batocera-views.md), "The system view as a grid or a text list").
* **Themes without them** keep ES's code: one test of a null pointer per
  call, 8 bytes more per grid entry (its rank), nothing per frame.
* **Cost**: ordering reads one or two properties per game when the list
  is filled. The tiles are a ring (the rows and columns of the view, two
  more on each side): scrolling loads those that enter, a frame whose
  window stays costs a few binary searches and allocates nothing;
  headers are made when first drawn and dropped far from the view. Not
  measured on the DE10-Nano.

Batocera bugs fixed: a held up or down repeated an index difference and
drifted over partial rows (each step is a row here); IList wrapped from
the first entry to the last one out of a band; numbers compared with
numbers and with text by two rules, which is no order (all as text
unless all are numbers). Kept from the grid here: tiles hidden at the
highest scroll speed, a vertical drag that moves the cursor by rows.

Default images, as Batocera's `mIsDefaultImage`[^batocera43-gridtile]
(a tile showing `:/cartridge.svg` or `:/folder.svg`, the grid's default
pictures when the theme gives no `gameImage` / `folderImage`): the image
is fitted (`maxSize`), never cropped by `minSize` nor clipped, 90 % of the
image area's width (centered) and square-cornered when `gridtile.image`
is themed; the label is shown whatever the theme says of it, and when the
theme hides it (a `gridtile` text of height 0, like ARTFLIX's strip, or
`visible` false) or has none, the name is drawn in white (glow
`00000010`, 2 px) in the tile's box from 10 % / 20 % of its size, 80 % x
70 % (ARTFLIX's `10-Yard Fight [nes]` over the cartridge). A theme
without a `gridtile` text gets that label only for a tile showing a
default image (made then; Batocera makes one per tile).

A grid of marquees (`imageSource` `marquee`) shows the thumbnail of a
game without a marquee, as Batocera's `GridGameListView::getImagePath`
(ES's shows the default picture). The other image sources of Batocera
(`fanart`, `titleshot`, `boxart`, `cartridge`, `mix`, `marqueeortext`)
are not ported: the grid reads them as `thumbnail`.

## Video pictures

`roundCorners` and `saturation` of a `video` element[^batocera-video]
(Batocera: fragment shader uniforms or a stencil on every draw) are
applied to each picture where the player converts it, as
`effects::PictureEffects`: the saturation mix (Batocera's weights, values
above 1 kept as for images) and the alpha of the four corners multiplied by
the rounded rectangle's coverage (radius: below 1 a fraction of the larger
drawn side, else pixels; scaled to the picture's size). FFmpeg applies them
on the decoder thread after `sws_scale` (the session gets them through
`Session::set_effects` when they change); libVLC before the upload, with
the buffer's mutex held. `roundCorners` also rounds the snapshot image
(Batocera's `mStaticImage.setRoundCorners`). Nothing changes in the
renderer; a RetroPie video's `picture_effects()` is `None` and the decoder
tests one `Option` per picture.

* `<shader>`: the shaders the software renderer bakes into images and
  that apply to a picture alone are applied to each picture with the
  other picture effects: `grayscale` (with `colorize`) and `negative`
  (with `saturation`) through the screen effects' code, `pixelate`
  (`pixelSize` over the drawn size: each texel takes the color of its
  cell's first texel, as the shader samples it; one pass copying whole
  rows, no allocation). The snapshot image gets the video's shader
  (Batocera's `mStaticImage.setCustomShader`,
  `ImageComponent::set_custom_shader`), baked as an image's. `shadow`,
  `scanlines` and `border` are drawn as geometry with the picture (below);
  `crt`, `blur` and theme GLSL files are not rendered on pictures (see
  "Deferred").
* `minSize` (Batocera's `setMinSize`, `batocera` dialect): the video
  covers the box, its overflowing sides cut equally (`crop`). The player
  lays the box out as with `size`; `VideoBase::picture_crop` gives the
  fraction cut on each side from the box and the video's size, and
  `picture_vertices` draws the picture over the box with its texture
  coordinates cropped (Batocera's `mTopLeftCrop` / `mBottomRightCrop`).
  The FFmpeg player converts pictures to the covering size
  (`picture_size`), so the part shown keeps the box's resolution;
  `roundCorners` rounds the part shown. The snapshot fits in the box
  (Batocera's `mStaticImage.setMaxSize`). A box with a zero side is laid
  out as `size` does (Batocera would cut the whole picture).
* `linearSmooth` (Batocera: the video texture's `GL_LINEAR`
  magnification): the players then convert each picture to the drawn
  size even when it is larger than the video (their scalers interpolate:
  bilinear on the A9 FFmpeg build; libVLC is asked for pictures of that
  size, `video::smooth_video_size`), instead of the video's size
  magnified by the renderer with ES's nearest filter.

### Video shaders drawn as geometry

On an opaque picture, three of Batocera's shaders[^batocera43-shaders]
draw simple shapes; `picture_shader.rs` (`VideoBase::draw_picture`) draws
those shapes with the picture, as rectangles every renderer draws, with
nothing done per picture on the decoder thread. Batocera gives a video's
shader `outputSize` = the quad's size with its height negated (the
picture's rows go down: "inverted rendering"[^batocera43-gles20]), which
decides where the shapes go:

* `shadow` (`shadowOffset`, default 6, in the quad's units): the
  picture drawn in the quad's top-left `w - o` by `h * h / (h + o)`, and
  the shadow (the picture's opaque area moved by the offset: `[o - o²/w,
  w - o²/w] x [o h / (h + o), h]`) seen as two black rectangles at half
  the picture's alpha, right of the picture and under it. Pixel centers
  match the shader's evaluated per pixel (`picture_shader` tests); the
  shader's 3-direction blur (two levels of alpha over about two texels of
  the video on each side of the shadow's edges) is not drawn. A negative
  offset puts the shadow under the picture: only the picture moves.
* `scanlines`: every other screen row darkened to half (`rgb / 2`), GL's
  rows (`mod(gl_FragCoord.y, 2.0) < 1.0`: even rows counted from the
  bottom), as the screen effects. Over an axis-aligned picture: one black
  rectangle at half alpha per dark row, in screen space (the renderers'
  flat fill, half the picture's pixels); rotated, the same quad again
  sampling a 1x2 texture (black at half alpha, transparent, made on first
  use) with texture coordinates following the screen rows (affine in the
  screen position: exact for any transform). The shader's `saturation`
  uniform (the theme's, else the element's) goes to the picture effects.
* `border` (`borderSize`, `borderColor`, `innerShadowSize`,
  `innerShadowColor`, `outerShadowSize`, `outerShadowColor`; below 1 a
  fraction of the quad's height): the picture drawn inside the outer
  shadow and the border, sampled through the shader's mapping
  (`x / (1 - 2 d) - d`, `y * (1 + 2 d) - d`, `d` = half the border plus
  the outer shadow over the side), then the bands, one rectangle per
  side: the outer shadow (its color fading out toward the edge), the
  border, the inner shadow (its color fading out inward, over the
  picture). The file was missing from the bundled shaders:
  `resources/shaders/border.glsl` is written for MiSTerStation so that
  the path resolves.

The snapshot image keeps its own handling: `shadow` is baked into it,
`scanlines` and `border` are not drawn on it.

Costs: see "Effects without a GPU" (callgrind counts of
`picture_shader::bench_picture_shaders`). End to end, the harness's
`gamelist-video-plain`, `-shadow`, `-scanlines` and `-border` scenarios
(`MS_FEATURES=ffmpeg scripts/profile-screens.sh --app ms ...`: a
generated `batocera` theme's detailed `md_video`, 589 x 331 at
1280x720, playing a generated 320x240 H.264 snap) draw 49, 51, 215 and
57 commands per frame while the video plays; their CPU times on the
development machine, shared with other builds at the time, varied more
between runs than between shaders (12.7 to 23.9 % of a core while
playing), so the instruction counts are the reference until the
DE10-Nano measures them.

### Fade-in and snapshot (Batocera's `VideoComponent`)

A video of a `batocera` theme follows Batocera 43.1's
`VideoComponent`[^batocera43-video] (RetroPie themes keep ES's fade from
black over 200 ms):

* a delayed video shows its snapshot, opaque, for the whole delay
  (Batocera fades nothing until the video plays); once its first picture
  is ready the picture's opacity goes from 0 to 1 over 400 ms
  (`FADE_TIME_MS`), as `fade^3` (`updateColors`); not drawn at all while
  it is 0. The snapshot is drawn under it, fading out (`1 - fade^3`) and,
  with a start `effect` (`scaleSnapshot`: `effect` other than `none`),
  shrinking with it; the start effects (`bump`, `size`) last the 400 ms;
* the picture's alpha is the `color`'s times the component's opacity
  (Batocera's `updateColors`: the info panel's fades and opacity
  storyboards reach the picture; ES's video ignores its opacity), the
  fade left out while a storyboard animating `opacity` runs, the start
  effect while one animating `scale` runs;
* the snapshot plays the element's `snapshot` storyboard
  (`mStaticImage.applyStoryboard(elem, "snapshot")`), started when the
  video shows (`VideoVlcComponent::onShow`), which then sets its opacity
  and scale itself; a video without one gives its snapshot no Batocera
  state.

## Video extras

A `video` element with `extra="true"` (NeoGeo's `console` in each
system's `system` view, playing `./system.mp4`) is a component of its own,
as Batocera's `createExtraComponent` makes a `VideoVlcComponent` for
it[^batocera43-themedata]. `VideoComponent` implements `Themed` (its
Batocera part in `src/core/components/video_component/batocera.rs`) and is
registered as the `video` kind: theme extras of any view (system, game
lists, `screen`, splash) and themed children get one. RetroPie themes are
unchanged: ES's `makeExtras` makes images and texts only, so their `video`
extras are logged and skipped as before.

* Player: `video::create_extra_video_component` (libVLC, else FFmpeg,
  else the null player; omxplayer builds take the default player, Batocera
  has none). `VideoComponent::new_extra` is Batocera's constructor: no
  title folder, and the subtitle file is not removed when an extra goes.
* Path (under `PATH`)[^batocera43-video]: the element's `path`, else its
  `default`, is the video it plays itself (`mThemedPath`). The parser keeps
  only paths that exist, so it is not checked again. A bound path
  (`{system:...}`, `{game:video}`) plays the bound value if the file
  exists, else the default (`setProperty("path")`, one `stat` per
  binding pass); `enabled` set to false stops and forgets the video, true
  plays the themed path again. `getProperty` / `setProperty` also give
  `size`, `maxSize`, `minSize`, `color`, `roundCorners`, `saturation`.
* Shared properties, bindings and storyboards: as every themed component
  (screen offset, scale origin, `clipRect`, themed children). A video with
  a start delay and a default storyboard starts the storyboard with the
  video, paused until then (`VideoVlcComponent::onShow` /
  `startVideo`)[^batocera43-vlc].
* Start: a video of a `batocera` theme without start delay (or in the
  `instant` power-saver mode) shows at once when its first picture is
  ready (Batocera's `onVideoStarted`); delayed videos fade in over their
  snapshot (above); RetroPie themes keep ES's fade from black.
* Playlists (system view only, Batocera's `loadExtras`)[^batocera43-systemview]:
  a `{random}` path plays a random game video of the system
  (`src/app/system_random_playlist.rs`, Batocera's `SystemRandomPlaylist`[^batocera43-random]:
  every game of the system, a drawn video that is missing is replaced by
  the next existing one), a `.m3u` path the videos of the list (the image
  playlists' `M3uPlaylist`: in order unless `#RANDOM`, `#RESETONSHOW`
  takes a new one at each show). At the end of a video the next one plays;
  an empty list gives the `default` video, else none. A playlist without
  start delay and without snapshot skips the first 0.7 s of its videos
  (`:start-time=0.7`, "most videos have a fader"), at each loop too:
  libVLC gets the option, the FFmpeg decoder decodes and drops the
  pictures and sounds before (`Session::set_start_us`; like libVLC, from
  the key frame before, at the start of the file for most snaps: about
  20 pictures decoded, not converted, before the first one shows: 0.2 to
  0.3 s of one A9 core for a 320x240 snap).
* Which video plays: the system view shows the selected system's extras
  and hides the others at each cursor change (Batocera's `activateExtras`),
  except the system the cursor left, whose extras stay shown until the
  transition ends (they slide or fade out): one video decodes, two during
  a transition; the others hold no media. `top_window`, `on_screen_saver_activate` and
  `on_screen_saver_deactivate` reach every extra (Batocera's
  `updateExtras`): under a menu the video pauses (FFmpeg, libVLC), under
  the screensaver and when the view hides it stops. The video plays its
  sound unless the element says `<audio>false</audio>` (Batocera's
  default), lowering the music, with `VideoAudio`.

## System view

With a `batocera` theme, and on a Batocera installation with every theme
(owner's rule), the system view moves and draws its extras as Batocera
43.1's `SystemView`[^batocera43-systemview] (`SystemView::batocera`);
RetroPie themes elsewhere keep ES's drawing and its fade to black.

* **Transitions**: `TransitionStyle` (`auto`: the view's `extraTransition`,
  else the carousel's `defaultTransition`, else `slide`), `fade & slide`
  included. The extras move over `extraTransitionSpeed` (default: the
  carousel's `transitionSpeed`, 500 ms), horizontally unless
  `extraTransitionDirection` is `vertical` (default: the carousel's
  direction); the carousel moves over its `transitionSpeed`; both with
  Batocera's `easeOutQuint` (towards 1.01, so it lands a little early).
  `slide` moves the extras with the carousel, `instant` swaps them,
  `fade` cross-fades them and `fade & slide` also brings the new ones from
  1/48 of the screen towards the move. The extras of the system left stay
  shown (videos playing, storyboards running) until the transition ends.
* **Cross-fade** (`renderExtras` with `mExtrasFadeOldCursor`): the old
  system's extras whose path (images, videos) or text (texts, dates,
  clocks) the new system doesn't show fade out, those named `background`,
  `bg-*` or `bg_*` staying opaque underneath; the new system's own fade
  in; the ones they share are drawn once, opaque; a tiled image covering
  the screen fades in over the old one. Extras of other kinds (containers,
  rectangles...) are swapped. The comparison runs only during the fade,
  on borrowed paths and texts (no allocation per frame).
* **`extra="static"`** extras are drawn in place while their system's
  extras slide, clipped to the part of the screen their system covers.
* **`staticBackground*`** images and videos of the view (in name order,
  then by z-index; Batocera's `mStaticBackgrounds`) are drawn for every
  system, after the extras below the carousel and the system info and
  before them, and don't move with transitions; they are shown, hidden,
  paused under menus and the screensaver with the view. Created only when
  the theme has them.
* **`logoPos`** of the carousel (Batocera's `mLogoPos`, a pair of the
  screen size, each coordinate used when not negative) replaces the
  logos' x offset (minus the scrolled spacing on a horizontal carousel)
  and y offset (on a vertical one) of `renderCarousel`; ES has no such
  property, so RetroPie themes keep ES's offsets. minimal places its
  logos at the top of its carousel with `<logoPos>-1 0</logoPos>`: until
  2026-11-08 they were centered, 72 pixels lower at 720p (found by the
  theme sweep, see the [reference playbook](../es-reference.md)).
* **`{random...}` image extras** (Batocera's `SystemRandomPlaylist` for
  images[^batocera43-random]): `{random}` and `{random:image}` show a game
  image of the system, `{random:thumbnail}`, `{random:marquee}`,
  `{random:fanart}` (the thumbnails when no game has fan art) and
  `{random:titleshot}` the other media; a random one among the existing
  files, a new one every 10 s while it is drawn (`IPlaylist::getDelay`,
  as the `.m3u` lists: `ImageComponent::set_playlist`, Batocera's
  `setPlaylist`[^batocera43-image]). The games are
  walked when the system's extras first show (Batocera: for every system
  when the view is built), once per media type for a system's extras.

Tests: `system_view.rs`
(`batocera_fade_cross_fades_the_extras_that_differ`,
`batocera_slide_moves_the_extras_with_the_theme_speed`,
`static_backgrounds_stay_behind_the_carousel`,
`random_image_extras_show_game_media_once_selected`,
`batocera_video_extras_play_for_the_selected_system_only`),
`system_random_playlist.rs` (`image_media_types_and_the_fan_art_fallback`).


Batocera styles its menus with the default theme's `menu` view
(`ThemeData::ThemeMenu`, `getMenuTheme`)[^batocera-theme-data]: every
menu, popup and control reads its frame, fonts, colors and images from
it. `theme_data::menu` parses that view ([parsing
notes](batocera-theme.md)); `components::menu_theme` bridges it
to the components:

* `menu_theme()` returns a `MenuTheme` built from
  `theme_data::menu::get_menu_theme()` when the default theme is a
  `batocera` theme (`themed: true`), else ES's defaults (`themed: false`).
  It is rebuilt only when the parsed menu theme changes (one `Rc`
  pointer comparison per lookup); the themed fonts are loaded then
  (Batocera's `Font::getFromTheme`: `fontSize` x screen height, `fontPath`,
  each falling back to ES's default font at the element's default size),
  the other fonts stay `None` until asked for.
* `themed` selects Batocera's drawing where Batocera's default look
  differs from ES's; elsewhere the components read the theme values,
  whose defaults are ES's constants, so a RetroPie theme gives ES's
  frames, fonts and colors exactly (`scripts/compare-screens.sh`
  baselines unchanged).

What a `batocera` theme styles (Batocera's behavior, read from its
`MenuComponent`, `ComponentList`[^batocera-component-list],
`ButtonComponent`[^batocera-button], `SwitchComponent`,
`SliderComponent`, `OptionListComponent`, `TextEditComponent`,
`ComponentGrid`, `GuiMsgBox`, `GuiTextEditPopup(Keyboard)`,
`GuiDetectDevice`, `GuiInputConfig`, `BusyComponent`, `GuiMetaDataEd`,
`GuiMenu`):

| Part | Theme values | Where |
|---|---|---|
| Frames | `menubg` `path`, `color` (edges), `centerColor`, `cornerSize`; the `menuShader` under them | `MenuComponent` (every menu, submenu and option popup), `GuiMsgBox`, ES's text-edit popup, the on-screen keyboard, `GuiDetectDevice`, `GuiInputConfig`, `BusyComponent`, `GuiMetaDataEd` (`MenuTheme::apply_frame`, `MenuFrameShader`) |
| Titles | `menutitle` font and color; a background in its `selectorColor` when it is not the default | the same GUIs |
| Rows | `menutext` font and color; the selected row: a bar from `selectorColor` to `selectorColorEnd` (`selectorGradientType`), drawn under its elements, which take `selectedColor`; group headers in the `menugroup` color; the separators in `separatorColor` (none when transparent, carbon's case) and the group separator below headers | `ComponentList` (`render_themed`): every element of the visible rows is recolored through `GuiComponent::set_menu_color` (Batocera's virtual `setColor`): texts, images (menu icons, arrows, checkboxes), switches, sliders, option lists, description entries, date editors; texts drawn after the other elements |
| Small text, footer | `menutextsmall`, `menufooter` fonts and colors | menu subtitles, the editor's subtitle, the device texts; the main menu's version line |
| Grid lines | `menugrid` `separatorColor`, else `menutext`'s | `ComponentGrid` borders (under titles, above buttons) |
| Buttons | `menubutton` `path`, `filledPath`, `cornerSize` (the box fitted with twice the corner size); the box in the text color (`selectorColor` when focused), the label in the text color (`selectedColor` when focused), the text font | `ButtonComponent`, the keyboard's keys |
| Controls | `menuswitch` `pathOn` / `pathOff` tinted with the text color, 1.1 text lines high; `menuslider` knob tinted, line and value in the text color; option-list arrows tinted, the text font; `menutextedit` `inactive` / `active` images, the text and cursor in the text color | `SwitchComponent`, `SliderComponent`, `OptionListComponent`, `TextEditComponent` |
| Arrows, icons | the arrow tinted with the text color; `menuIcons` | `make_arrow`, the editor's rows; `GuiMenu` (already) |
| Scrollbar, groups | `scrollbarColor`... ; group headers shown when `menugroup` / `menutextsmall` exist | `ScrollbarComponent`, `ComponentList::add_group` (already read from `menu_theme`, now fed) |

With a `batocera` theme the menus also take Batocera's layout
(`MenuComponent`, `makeButtonGrid`, `ButtonComponent`, `GuiMsgBox`, the
GUIs' `centerWindow`[^batocera-menu][^batocera-guis][^batocera-popups]);
RetroPie themes keep ES's exactly:

| Part | `batocera` menu theme (Batocera) | RetroPie theme (ES) |
|---|---|---|
| Button grid | paddings of 2.96 % of the screen height and 0.52 % of its width (32 and 10 px at 1080p) | 32 px, 10 px |
| Buttons | text padding `max(12 px, 1.4 % of the screen width)` | 12 px |
| Message box | text padding of 1 % of the screen width | 20 px |
| Grid lines | under the title (unless tabs follow) and above the buttons, in the grid's separator color | none |
| Full-screen menus | `FullScreenMenu` when set, else a small output (`isSmallScreen`: 480 px or less in either direction, or `ForceSmallScreen`)[^batocera-renderer]: the menus and option popups, the metadata editor, the game and multi scrapers, the file browser, the device and input configuration windows fill the screen, centered (`menu_component::menu_position`); the clock and battery overlays hide under them | `FullScreenMenu` when set; unset: never |
| Title image | `MenuComponent::set_title_image` (Batocera's header grid): beside the title (a column as wide as the title is high, the title and subtitle aligned left with 1.2 % of the screen width of padding, the image fitted in the title's height less 15 % on each side) or in its place (85 % of the menu's width); the game menu shows the game's marquee in place of its name | the game menu shows its name |
| Game scraper | 90 % x 85 % of the screen | 95 % x 74.7 % |
| Texts of the application GUIs | the menu theme's fonts and colors: the collection, random collection and screensaver (general, slideshow, video) options, the game list options and filter, the scraper search (the metadata labels and values in the small text, Batocera's `resizeMetadata`), the game and multi scrapers, the input configuration's mappings, the info popups and notification cards (their frames in the theme's colors, scaled by their opacity), the fast select (what the theme's `fastSelect` view does not style) | ES's hard-coded fonts and colors (the same values as the menu theme's defaults where Batocera's defaults are ES's) |

The RetroAchievements menus (Batocera's) put their user and game pictures
in that header with every theme. Batocera's menu behaviors are described
below ("Menu behaviors").

Free when unused: with a RetroPie theme the bridge holds ES's defaults
(no font, no file), each component tests `themed` or reads a value; the
lists keep ES's render path. The layout costs one `themed` test per menu
built and one setting lookup (`FullScreenMenu`) per menu laid out; the
game menu's marquee is looked for (one `stat`) only with a `batocera`
theme.

Checked with carbon in the `menus-batocera` scenario (1280x720, carbon's
`blurfx` subset; `--set FullScreenMenu=str:true` for the full-screen
menus): the screenshots show the screen-relative button paddings, the
line above the buttons (the one under the title is under the selected
first row), and with full-screen menus the main menu, UI SETTINGS, the
option popup and the metadata editor filling the screen. Per phase, the
UI thread's CPU per frame moves from 2.2 / 1.5 / 1.5 / 1.2 / 1.6 ms
(main menu, UI SETTINGS, option popup, message box, editor and
keyboard) to 3.2 / 1.8 / 1.8 / 1.3 / 1.8 ms with full-screen menus, and
the peak heap from 57.3 to 62.7 MB: the `menuShader` layers then cover
the whole screen (3.6 MB each at 720p), which carbon never sets on the
DE10-Nano and the Raspberry Pi. With a `batocera` theme and no
`menuShader` (the DE10-Nano and the Raspberry Pi with carbon), the cost
is the theme's fonts (loaded when the first menu opens, shared with the
font cache) and, per drawn frame, one `set_menu_color` per element of
the visible rows (a comparison unless the color changes) and a second
walk over the visible rows for the texts; nothing is allocated.

## Menu behaviors

Batocera's `GuiComponent::animateTo(from, to, flags, 350)`[^batocera-gui-component]
opens some menus with a move, a zoom from nothing around the component's
center and a fade in (per `flags`), over 350 ms after a 5 ms delay with a
cubic ease-out, and not at all when `TransitionStyle` or `PowerSaverMode`
is `instant`. Batocera runs it whatever the theme. Here
(`gui_component::AnimateTo`): the existing animation system (a
`LambdaAnimation` in the component's slot 0) records the eased step and
the component applies it in its `update`, where Batocera's lambda runs;
nothing is left once it ends.

| Screen | Batocera's animation | Here |
|---|---|---|
| Main menu (not when rebuilt in a new language) | zoom and fade | `batocera` theme; every theme on a Batocera installation |
| Game list options (SELECT) | zoom and fade, centered | `batocera` theme; every theme on a Batocera installation |
| Quick access menu (SELECT on the systems) | zoom and fade, centered | `batocera` theme; every theme on a Batocera installation |
| Game menu | full-screen menus: BACK button, zoom and fade; else a panel along the right edge (`min(50 %, 33 "S")`, at least a third of the screen, the screen's height plus 2 px) sliding in from it and fading in | `batocera` theme (the panel too), every theme on a Batocera installation; elsewhere RetroPie themes: ES's centered menu, at once |
| Navigation bar (systems) | slides in from the left edge, fading in | every theme (Batocera's own side bar) |
| On-screen keyboard (single line) | zoom and fade | every theme (Batocera's keyboard) |
| Save-state picker | slides up from the bottom edge, fading in | every theme (Batocera's panel) |
| Image and document viewer | rises from the bottom edge with a zoom and a fade | every theme (Batocera's viewer) |

On a Batocera installation these behaviors, the blinking cursor, RESET,
the small-screen slider and the help bar's order below apply with every
theme, RetroPie themes included, as in Batocera (owner's decision;
`menu_theme::batocera_menu_behaviors`), and Batocera's `FontScale`
scales every font but the menu theme's (1.31 below 720 output lines, 1.5
below 320; 1 elsewhere): see the
[installation notes](batocera-installation.md).

The other menus and popups appear at once in Batocera too. While a
menu fades its frame fades with it (Batocera's `NinePatchComponent`
opacity), and with a `batocera` theme its buttons too (ES's buttons
ignore their opacity); the keyboard's key boxes don't fade. A
`menuShader` layer is computed once at the menu's place at rest and
drawn stretched over the zooming or moving frame (as for the zooming
popups), not at every step.

The help bar's order (`Window::setHelpPrompts`[^batocera43-window]):
Batocera sorts the prompts by its confirm button (`BUTTON_OK`) where ES
has `a`, and its cancel button (`BUTTON_BACK`) after the shoulders, just
before START and SELECT (ES: `a`, `b` together). On a Batocera
installation (confirm `b`, cancel `a`) a game list's bar reads OPTIONS,
MENU, BACK, SEARCH/RANDOM, SAVE STATES/FAVORITE, GAME OPTIONS (HOLD),
CHOOSE, as Batocera 43.1 shows it (ES's order put BACK just before
CHOOSE). Only bars with an `a` or `b` prompt read the switch
(`window_impl::set_help_prompts`).

A `batocera` theme's `helpsystem` also gives the buttons' images
(`HelpStyle::iconMap`[^batocera43-helpstyle]: `iconA`, `iconB`, `iconX`,
`iconY`, `iconL`, `iconR`, `iconStart`, `iconSelect`, `iconUpDown`,
`iconLeftRight`, `iconUpDownLeftRight`, `iconF1`), looked up before the
bundled ones (an image that does not exist falls back on them), the
icon cache emptied when another theme's map comes; and a glow around
the labels (`glowColor`, `glowSize`, `glowOffset`). Carbon's default help
subset shows Batocera's `buttons_east.svg`... where ES's letters were
drawn[^carbon].

The SVG sizes (`TextureData::rasterizeAt`, `getPhysicalSize`[^batocera43-texturedata]):
with Batocera's rendering an SVG keeps the file's aspect ratio. Rasterized
larger, its size is the requested height and the width derived from it;
smaller, unchanged (Batocera reloads it only when larger). ES gives it the
whole-pixel raster size, so an option list's arrows (Batocera's
`option_arrow.svg`, 12.158 x 21.913, resized to the letter height) were
13 px wide here and 13.316 on Batocera: a menu description next to an
option value had two thirds of a pixel more, and on the cabinet (NeoGeo
theme, menu font scaled) KEYBOARD VARIANT's description kept "pour" on
its first line, touching the value, where Batocera wraps it.

The text cursor (`TextEditComponent`[^batocera-text-edit], with a
`batocera` theme): it blinks while editing (shown for the first 500 ms of
each second, always while it moves; moving it starts the period again)
and shows at a quarter of the text color's opacity while not editing.
The blink counts with the frame delta and asks the main loop to wake up
at each change (`power_saver::wake_in`): no timer. ES's text-edit popup
(`UseOSK` off) gets Batocera's RESET button between OK and CANCEL
(`GuiTextEditPopup`[^batocera-text-edit-popup]: the callback gets an
empty text, the popup closes). The on-screen keyboard has its own RESET
key with every theme.

`MenuFontScale` (Batocera's `ScreenSettings::menuFontScale`, used by
`Font::get(..., menuScaling)` for the menu theme's fonts[^batocera-font]):
the fonts the `menu` view sets (`fontPath` or `fontSize`) are that many
times larger: the setting when it is a number above 0 and below 4, else
1.5 below 320 pixels in the smaller dimension, 1.31 below 720, 1 above.
Batocera decides on its render size, which is its output; here on the
output, recorded in the theme environment
(`ThemeEnvironment::output_width` / `output_height`, `menu_font_scale`):
on MiSTer the 640x360 surface shown at 720p or 1080p keeps its sizes, at
240p (a CRT) they are 1.5 times larger. The fonts the theme does not set
keep ES's sizes. The size base is the screen's smaller dimension, as in
Batocera.

Batocera's small-screen sizes (`isSmallScreen`, on the output): the
slider is 25 % of the screen wide (15 %) with a `batocera` theme; the
system carousel's text logos (a system without a logo image) use the
medium font with a `batocera` theme (the carousel component already
did); the message box has no icon there and centers its text (already
done).

The theme installer (Batocera's `GuiThemeInstaller`[^batocera-theme-installer],
every theme: ES has none) keeps Batocera's window whatever its rows:
`min(1.125 x the screen height, 90 % of its width)` by 87.5 % of the
height, centered; the whole screen with Batocera's full-screen menus
(`MenuComponent::set_fixed_size`). Its header is the menu's title and
subtitle (Batocera spaces them by 3 % of the window's height plus 5 % of
the screen's; here the menu's subtitle paddings).

Costs: with a RetroPie theme, one `themed` test per menu opened and one
per text field built; the cursor and slider read a flag. Opening an
animated menu: one `Rc` and the animation controller (about 100 bytes)
for 355 ms; each frame meanwhile redraws the union of the menu's
previous and new bounds (the dirty rectangles), about the menu's area
for a zoom; nothing once it ends. Measured with carbon in the
`menus-batocera` scenario (1280x720, carbon's `blurfx` subset: the
`fadeShader` background and the `menuShader` layer under every frame;
`--set TransitionStyle=str:instant` for the same run without
animations; perf-stats frame log, PC):

| Opening | Animation frames | Drawn per frame | UI thread CPU per frame |
|---|---|---|---|
| Main menu (zoom) | 11 | 0.57 to 1.33 M pixels (0.37 to 0.50 M presented) | 14 to 24 ms; the first 700 ms after START: 305 ms of CPU, 62 ms without the animation |
| Game menu (panel sliding in) | 14 | 0.67 to 1.3 M pixels (0.17 to 0.32 M presented) | 7 to 17 ms |
| Keyboard (zoom) | 14 | 1.0 to 2.2 M pixels (0.40 to 0.60 M presented) | 11 to 18 ms |

The menu's `menuShader` layer is computed once per opening, as without
the animation; the heap peak does not change (57.3 MB). DE10-Nano
estimate (the 640x360 surface: a quarter of the pixels; about 35
instructions per drawn pixel, 600 M instructions per second, carbon
without `menuShader` there): 5 to 12 M instructions per animation frame,
10 to 20 ms, so the 350 ms opening runs at 25 to 50 frames per second and
costs 0.2 to 0.35 s of one core per menu opened; nothing afterwards.
`TransitionStyle` `instant` (or `PowerSaverMode` `instant`) removes it.
The cursor's blink:
a 2-pixel-wide rectangle redrawn twice a second while a field is
edited, one wake-up per change. `MenuFontScale`: computed once per theme
environment; a scaled font is rasterized at its size once (the font
cache). The installer: none.

## Menu frames: `menuShader`

Batocera's `MenuComponent` gives its frame (`mBackground`, a
`NinePatchComponent`) the menu theme's `menuShader` as a post-process
shader[^batocera-menu][^batocera-ninepatch]: at the frame's first draw it
reads back from the frame buffer what is drawn under the frame's inside
(the frame's rectangle less half the corner size on each side) plus a
50-pixel margin, runs the shader over it (`postProcessShader`, one pass
into a texture of that size[^batocera-gles20]), keeps the texture and
draws it under the frame, clipped to the inside, modulated by the
frame's opacity. At that moment the frame buffer holds the bottom GUI (or
the `fadeShader` background) and the fade overlay: the window draws only
the bottom and the top GUIs. Batocera sets the same shader on the frames
of `GuiMsgBox`, the text-edit popups and keyboard, `GuiDetectDevice`,
`GuiInputConfig`, `GuiMetaDataEd`, `BusyComponent` and other popups.

* `MenuFrameShader` (`menu_component.rs`) holds a `MenuShaderLayer` when
  the menu theme has a `menuShader` the software renderer renders
  (`FrozenScreenEffect::from_shader`: `blur.glsl`, the kawase `.glslp`,
  the pointwise shaders, and a theme's `gaussianblur.glsl`, carbon's, by
  file name); `None` otherwise (every RetroPie theme: one `None` test per
  draw). `MenuComponent`, `GuiMsgBox`, ES's text-edit popup, the
  on-screen keyboard, `GuiDetectDevice`, `GuiInputConfig`,
  `GuiMetaDataEd`, `BusyComponent`, `GuiGameScraper`, `GuiSaveState`, the volume box, the notification
  cards and the info popups (ES's and Batocera's toasts) hold one; their
  `render` draws the layer first, then their frame and content as ES.
  The theme installer is a menu (it has the menu's).
* Popups that zoom in and out (the toasts, scaled with their opacity;
  the volume box, scaled while it fades out) compute the layer for the
  popup at full scale at its place (`MenuFrameShader::render_scaled`)
  and draw it stretched with the zoomed frame, modulated by the popup's
  opacity: the zoom computes nothing. A toast sliding up when the one
  above it fades out, or a card moving, computes it again at each new
  place; the volume box frees it when it hides (it shows again over
  another screen). Batocera processes these popups' area on every frame
  (their shader is not cacheable).
* The layer is computed at the first draw: `renderer::rasterize_recorded`
  rasterizes the commands recorded so far in this frame (the same pixels
  the frame will show there, on every backend: the display list is
  rasterized on the CPU from the textures' pixels, nothing is read back),
  over the frame's inside plus the margin, clipped to the screen
  (`software::rasterize_area`: the commands moved by whole pixels,
  identical to a full rasterization); the effect processes it once
  (`process_area`: the blur radii follow the screen's height, or for the
  disc the area's share of the screen, as the shader's `resolution` is the
  screen's); the inside is kept as an opaque texture. Next frames draw that
  texture (a plain image draw, only where the frame is dirty); a move or a
  size change computes it again. It is freed with the menu.
* Carbon's `gaussianblur.glsl` sums the center and 16 directions x 4 rings
  out to 32 pixels of a screen-sized texture and divides by 49 instead of
  65[^carbon]: here the same standard deviation (0.48 of the radius) with
  the reduced-resolution triple box blur, then the 65 / 49 gain (clamped).
  As a `fadeShader` it is rendered the same way over the frozen frame.
* While the frame hides the layer entirely (ES's `:/frame.png`, opaque
  over the frame's inside, with opaque colors and opacity: a `batocera`
  theme whose `menu` view keeps ES's frame), nothing is computed or
  drawn: Batocera computes it there too, but none of it shows. A themed
  frame image is not inspected: the layer is computed under it.
* With a `fadeShader` (carbon's `blurfx` subset sets both), what is under
  the frame is the cached `MenuBackgroundShader` frame and the overlay:
  blurring a crop of the cached frame under the overlay color would only
  save the rasterization of those two quads (3.1 M of the 21.9 M
  instructions at 360p, below; the blur dominates either way), so the
  general path is used for both (one code path, exact pixels).

Carbon offers `blurfx` only on `windows` and `x86_64` (`ifArch`): on the
DE10-Nano and the Raspberry Pi it never sets a `menuShader`.

Cost, measured with `software::bench_menu_shader` under callgrind
(`MenuShaderLayer::render` at its first draw: rasterization, blur,
texture; ES's menu size, the screen's height wide and 3/4 of it high;
x86-64 instructions, DE10-Nano estimate at 600 M instructions per
second as in the [performance baseline](../research/performance-baseline.md)):

| Screen | Under the frame | Instructions | DE10-Nano | Texture |
|---|---|---|---|---|
| 640x360 (the DE10-Nano's surface) | carbon's `fadeShader` frame and overlay | 21.9 M (rasterization 3.1 M, blur 18.7 M) | about 36 ms | 341 KB |
| 1280x720 | the same | 40.9 M (9.9 M, 30.6 M) | about 68 ms | 1.4 MB |
| 1280x720 | a game list (background, text rows, selector) | 40.3 M (8.9 M, 31.1 M) | about 67 ms | 1.4 MB |

`blur.glsl` costs the same (the blur's cost does not depend on its
radius). That is once per menu opened (and per menu moved or resized);
the following frames draw the texture where the frame is dirty, an
opaque copy under the translucent frame. A menu opening frame costs 50 to
100 M instructions at 1280x720 without it (performance baseline, group
B): the `menuShader` adds about half an opening frame, once. The first
version of the blur took about 100 M instructions at 1280x720; the
blur now adds and interpolates two channels per integer operation, runs
its box passes on the three channels packed in one integer in memory
order, and upsamples only the frame's inside (the first two also speed
up the `fadeShader`'s `MenuBackgroundShader`).

Measured in the application with Batocera's carbon (`menus-batocera`
scenario of the [profiling harness](../research/performance-baseline.md),
1280x720, carbon's `blurfx` subset: `fadeShader` and `gaussianblur.glsl`
`menuShader`, translucent `242424D0` frames; x86-64 user instructions of
the opening frame, process pinned to performance cores; the same run
without the `menuShader`):

| Frame opened | Without `menuShader` | With | Added | Peak live heap added (frames open) |
|---|---|---|---|---|
| Main menu | 176.5 M | 233.7 M | 57.2 M | 1.1 MB (1 layer) |
| UI SETTINGS (over the main menu) | 126.7 M | 197.4 M | 70.7 M | 2.6 MB (2 layers) |
| SCRAPER, then an option list popup | 172.6 M | 229.8 M | 57.2 M | 3.3 MB (3 layers) |
| QUIT, then the RESTART message box | 172.6 M | 229.8 M | 57.2 M | 2.2 MB (3 layers, the box's small) |
| The game menu, the metadata editor, then the keyboard | 167.7 M | 222.1 M | 54.4 M | 3.4 MB (3 layers) |

The frames that follow cost the same with and without it (0.2 M while
nothing changes). The added instructions are the layer's computation
(about 41 M, above) and its texture drawn under the whole frame on the
opening frame. With 640x360 and carbon's frames the same layer costs
about 22 M instructions (36 ms on the DE10-Nano) per frame opened;
carbon never sets it there (`blurfx` is `x86_64` / `windows` only).

The other frames' layers, estimated from that measurement (the area
processed is the frame's inside plus the 50-pixel margin, clipped to the
screen; about 175 instructions per pixel at 360p, 80 at 720p, the
reduced-resolution blur being 2x at 360 lines and 4x at 720), once per
place:

| Frame (640x360, the DE10-Nano's surface) | Area | Instructions | DE10-Nano |
|---|---|---|---|
| Volume box | about 140 x 195 | about 5 M | about 8 ms per showing |
| Toast (one line) | about 320 x 120 | about 7 M | about 11 ms per toast and place |
| Notification card | about 360 x 170 | about 11 M | about 18 ms per card and place |
| Save-state picker (the screen's width, 40 % of its height) | about 640 x 245 | about 20 M | about 33 ms |
| Game scraper (90 % x 85 %, full screen when small) | about 640 x 360 | about 35 to 40 M | about 60 ms |

Carbon sets no `menuShader` on the DE10-Nano and the Raspberry Pi
(`blurfx` is `x86_64` / `windows` only): there these cost nothing.

On the GL / GLES backends the same CPU path is used: the display list is
rasterized from the textures' pixels, which every backend keeps, and the
result is an ordinary texture. Reading the frame back
(`Backend::capture_shown`) would not give the pixels under the frame: it
draws the whole list on display (the previous frame, without the
overlay), and a `glReadPixels` in the middle of a frame stalls the GPU.

## Effects without a GPU

Batocera's effects are GLSL files[^batocera-shaders] run on every draw or
frame; here:

| Batocera (GL, per draw or frame) | MiSTerStation | Cost |
|---|---|---|
| image `saturation`, `<shader>` `grayscale` / `negative` / `shadow` / `pixelate`, `roundCorners` | baked once into a texture variant (`TextureResource::baked`): keyed by texture, size and effects, shared, counted in `MaxVRAM`; reduced to about the display size when the source is twice as large or more | bake: one pass over the (reduced) image, about 3 to 8 ms once for a 600x800 source on the A9; draw: a plain image draw |
| image `reflexion` | one more quad with a vertex alpha gradient, like Batocera | one image draw when dirty |
| text `reflexion` (every glyph redrawn with gradient colors) | the text's coverage baked once into an alpha texture, one mirrored quad with the gradient in its vertex colors | `w x h` bytes per text; one quad per draw |
| video `saturation`, `roundCorners`, `<shader>` `grayscale` / `negative` / `pixelate` (shader uniforms, stencil) | applied to each picture where the player converts it | FFmpeg: on the decoder thread, about 1 ms per 320x240 picture for the saturation, a few thousand pixels for the corners; nothing on the UI thread |
| `vscrolleffect` (top and bottom 4 px of a vertical marquee fading) | the glyphs crossing the bands cut at their edges, the alpha ramp in the vertex colors | the text recorded twice per drawn frame (once offscreen); glyphs outside the box dropped |
| text glow (1 + 8 x size redraws per frame) | the text rasterized once offscreen (`record_offscreen` + `software::rasterize`), the ring of copies composited into one alpha layer (`1 - prod(1 - a c)`, exact up to rounding) | `(w + 4g)(h + 4g)` bytes; one draw instead of 8g + 1; rebuilt on text, style or opacity change |
| `screenshader` `grayscale` / `negative` / `scanlines` (copy + pass + texture per frame) | recorded per frame (`push_screen_effect`), applied while the dirty rows are copied to the framebuffer (`Blitter`), or to a copy of the dirty area for other surfaces | a few operations per changed pixel; 0 on a static screen; the shadow frame stays clean |
| `fadeShader` blur behind menus (kawase 5/9 passes at full size) | `MenuBackgroundShader`: the frozen frame read back once (`capture_frame`), reduced 2x (360 lines) or 4x (720 lines), three box passes each way, bilinear upsample, cached until the stack is back to one GUI | 360p: about 5 to 15 ms once, 0.9 MB while a menu is open; 0 per frame |
| `menuShader` (post-process shader of the menu frame, e.g. carbon's `gaussianblur.glsl` or `blur.glsl`, each frame on its first draw, cached) | `MenuShaderLayer`: the commands recorded so far rasterized over the frame's inside plus 50 px (`rasterize_recorded`), the same reduced-resolution blur (carbon's disc: same deviation, 65 / 49 gain), the inside kept as a texture until the frame moves; skipped while the frame is opaque | 360p: about 22 M instructions (36 ms) once per menu opened, 341 KB while it is open; 0 per frame |
| video `<shader>` `shadow` / `scanlines` / `border` (a fragment shader over the quad, every frame) | rectangles drawn with the picture (`picture_shader`), on every renderer | software renderer, x86-64 instructions per drawn picture (callgrind on `picture_shader::bench_picture_shaders`: a 320x240 picture at 294x144, the DE10-Nano's default detailed box, / at 640x480; the frame with the plain picture: 2.55 M / 18.3 M): shadow -0.11 M / -0.29 M (the picture is smaller), scanlines +0.31 M / +1.78 M, border (6 px border, 8 px inner shadow) +0.53 M / +1.48 M; on the A9 (about 1.6 ms per million, the ratio of the menu blur's estimate) scanlines about 0.5 ms and border 0.9 ms per picture at 294x144, 1.5 to 3 % of a core at 30 pictures a second (about 3 ms, 9 %, at 640x480); only when a picture changes; nothing on the decoder thread |
| video `<shader>` `crt`, `blur` | not rendered on pictures (see "Deferred") | 0 |
| `crt`, region `blur`, custom GLSL; `pixelate` as a screen shader | not rendered by the software renderer (like Batocera's GL 2.1 renderer) | 0 |

Scanline rows follow GL's row parity (rows counted from the bottom).

## Costs (estimates, DE10-Nano)

| Extension | Theme load | Per cursor change | Per frame |
|---|---|---|---|
| Shared properties, new types | a `ThemeExt` box per Batocera element (about 250 bytes) | 0 | one transform translation when offset or scale origin is set |
| Bindings | binding list copied per component | 1 to 10 us per bound property, bound components only | 0 |
| Storyboards | `Rc` shared with the theme | start animators | only while running: the animated properties and the area they redraw |
| Item templates | one instance per tile | re-bind instances whose entry changed | 0 unless the content changes |
| Text list templates | 0 (instances made when their rows are first drawn) | `activate` / `deactivate` on two instances | the drawn rows' instances recorded and updated; a row entering: one instance made and bound (about 12 M instructions with carbon's) |
| Text list glow | 0 | 0 | a row entering: one bake (coverage and ring, about 10 M instructions at 720p); a glow quad per drawn row |
| Baked effects | 0 | bake on first draw of a new image | 0 |
| Screen effects | 0 | 0 | 0 static; a few ops per dirty pixel |
| Clock, battery, network | 0 | 0 | text once a minute; `/sys`, `/proc` reads at most every 10 s while frames run |
| Text marquee | 0 | the marquee restarts | horizontal: a few float operations, a second text draw while the copy shows, the box's rows redrawn at each pixel step (a 300x30 box: about 0.1 ms); vertical: one pixel step every `autoScrollSpeed` ms (default 150), the box redrawn (a 600x200 box: 1 to 2 ms per step, about 1 % of a core); no allocation |
| Text reflection | 0 | bake on a new text: one offscreen rasterization of the glyphs (a 400x40 title: about 0.3 ms, 16 KB) | one quad, blended over `w x maxY` pixels when dirty |
| `extraTextColor` | 0 | one byte per glyph when the cache is built | 0 (recolored on color or opacity changes only) |
| Nine-patch pulse | 0 | 0 | 54 vertex colors 30 times per second, the nine-patch's area redrawn (a 300x200 tile: 0.5 to 1 ms per step, 2 to 3 % of a core) |
| Infinite storyboards | 0 | 0 | at most 30 updates per second: half the rasterization of a 60 Hz loop (a full-screen rotating background at 360p: 4 to 9 ms per drawn frame) |
| Video pictures | 0 | 0 | see above; 0 for videos without them |
| Video shaders as geometry | 0 | 0 | 2 (shadow), one per dark row (scanlines: 72 at 144 rows) or 4 to 12 (border) more draw commands per drawn frame; nothing on the decoder thread; the 1x2 scanline texture (8 bytes) made only for a rotated video |
| Batocera fade-in | 0 | the snapshot drawn under the video for 400 ms after each start | the video's area redrawn each frame of the 400 ms (it changes every picture anyway); the opacity test per drawn picture |
| Snapshot storyboard | the storyboard list `Rc` shared with the theme | started at each show | the animated properties while it runs; nothing for videos without one |
| Animated images | the file read, the first frame decoded (a 320x240 GIF: about 2 to 5 ms) | 0 | per frame change: one frame decoded and composited (320x240: 2 to 5 ms), the texture updated (`w x h` pixels), the image's area redrawn; memory: the file, the canvas and the frame buffer (about `2 x w x h x 4` bytes) plus the texture, counted in `MaxVRAM`; 0 while not drawn |
| `.m3u` playlists | the list read and its images `stat`ed once | 0 | one texture switch per delay (10 s by default), a load the first time each image shows; 0 while not drawn |
| `shared` false | 0 | 0 | one more texture of the file |
| Grid tile parts | a component per themed part and tile | layout of the changed tiles, setters only on changed values; a theme without `gridtile` text: the name kept in the tile (a string), a label made the first time the tile shows a default image | the parts drawn; labels with glow rasterized once per text |
| Grid `zIndex`, clipped selection, marquee fallback | 0 | a game without a marquee: its thumbnail path looked up (metadata, local art cached) when the list is filled | 0 (the clip rectangle popped after the selected tile instead of before) |
| Help bar order | 0 | per help bar with an `a` or `b` prompt: one flag and two button lookups | 0 |
| Video `minSize`, `<shader>` tint | 0 | 0 | a texture coordinate crop; the tint: one pass over each picture with the other picture effects (FFmpeg: on the decoder thread, about 1 ms per 320x240 picture) |
| Video `linearSmooth` | 0 | 0 | the scaler outputs the drawn size: a 320x240 video in a 640x480 box converts 4 times the pixels on the decoder thread (FFmpeg, bilinear; libVLC: its own threads, a buffer and texture of the drawn size), the renderer copies instead of magnifying |
| Video and image `pixelate` | 0 | images: baked once | videos: one pass per picture with the other picture effects, whole rows copied (`memcpy`) and the first row of each cell read texel by texel (320x240: well under 0.5 ms on the decoder thread) |
| Video extras | a `VideoComponent` per extra and system (about 1.2 KB on x86-64, under 1 KB on armv7, plus its `ThemeExt` box), no media; nothing for themes without them; `.m3u` and `{random}` lists not read | the selected system's video started: the file opened and probed on the decoder thread (FFmpeg) and decoded until the cursor moves; the other systems' extras hidden (a state test each); `{random}`: the first time a system is selected, its games walked once (`getVideoPath`, local art cached) and each drawn file `stat`ed; none while the carousel moves fast | one video decoding at the box's size, as a game list's video (a 320x240 snap in a 912x672 box at 1080p: the scaler's output is the box, see the video notes' performance); 0 for the other systems |
| System view transitions (Batocera's) | 0 | the old system's extras kept shown until the end (one more video decoding during the transition with video extras) | during a `fade`: the old system's extras drawn too, their paths and texts compared with the new one's (a few dozen string comparisons, no allocation); the screen redrawn as for ES's fade; 0 when idle |
| `staticBackground*` | an image or video component per element, nothing for themes without them | 0 | drawn as any image or video, behind the carousel |
| `{random...}` image extras | 0 (the path parsed only) | the first time a system shows: its games walked once per media type (`getImagePath`... local art cached; a list of paths, about 60 bytes per game) | one random image every 10 s while drawn (a `stat` per draw attempt, the texture loaded as any image, none kept by the playlist); 0 while not drawn |
| Grid tile video (`showVideoAtDelay`) | 0: no player until a tile with a video is selected | the selected tile's video path looked up (metadata, local art cached), the path compared; a player created the first time each tile is selected (a `VideoComponent`, about 1 KB; stopped players hold no decoder), the video started after the delay | the selected tile's video only, as a view's video (FFmpeg: decoded at the selected tile's size, `OptimizeVideo`); the tile's layout recomputed while it fades in (200 ms) |
| Vertical marquee fades | 0 | 0 | per drawn frame (one pixel step every `autoScrollSpeed` ms): the text recorded once more offscreen and its visible glyphs copied (a 2,000-glyph description: about 0.1 ms on the A9); no allocation once warm |
| `menuShader` | 0 | per menu or popup frame drawn first or moved: about 22 M instructions at 360p (36 ms), 41 M at 720p (55 to 70 M for the whole opening frame's addition, measured); 341 KB / 1.4 MB per open frame; the small popups less (below) | 0 (the cached texture drawn where the frame is dirty; stretched while a popup zooms) |
| Menu layout | 0 | per menu built: one `themed` test, one `FullScreenMenu` lookup per layout; a title image: one image component, laid out with the header; the game menu's marquee: one `stat` and its texture | 0 |
| Menu behaviors | 0 | per animated opening: an `Rc` and an animation controller for 355 ms; `MenuFontScale` once per theme environment | while opening: the menu's area redrawn per frame (see "Menu behaviors"); a blinking cursor: a 2x0.8-line rectangle twice a second while editing, one wake-up per change; 0 otherwise |
| Menu theming | the `menu` view parsed with the theme | the bridge rebuilt once per theme change, its fonts loaded when the first menu opens | per drawn menu frame: one `set_menu_color` per element of the visible rows (a comparison unless the color changes), the visible rows walked twice; 0 with a RetroPie theme |

## Deviations

* `screenshader` effects apply to the final pixels of their region,
  including what is drawn above the element (Batocera post-processes what
  was drawn before it). Every backend gives the software renderer's
  pixels for them and for the frame read-back: GL 2.1 / GLES 2.0 with
  fragment shaders (see the [SDL / OpenGL notes](backend-sdl-gl.md),
  "Theme shaders"), legacy GL 1.4 / GLES 1 with a CPU pass over a
  read-back (see the [legacy GL notes](backend-gl-legacy.md),
  "Theme shaders"), Vulkan with a copy and a fragment pass (see the
  [Vulkan notes](backend-vulkan.md), "Theme shaders"). Only the
  pointwise bundled shaders are rendered, on every backend: `crt`,
  `pixelate`, region blurs and theme GLSL files are not.
* Saturation is applied to the texture before the vertex color (Batocera
  applies it to the modulated color); grayscale `colorize` multiplies the
  baked texture.
* Kawase blurs are approximated by a reduced-resolution triple box blur of
  similar radius.
* Image `linearSmooth` filters the image with `GL_LINEAR` (see
  "Batocera's rendering"). Video `linearSmooth` also gives pictures
  interpolated by the players' scalers at the drawn size (on every
  backend), drawn filtered.
* Video extras: while the carousel moves fast (a held direction past the
  first scroll tier) no video starts until it stops (Batocera starts the
  video of each system it passes). The `{random}` and `.m3u` lists, and
  the `{random...}` image lists, are read the first time the system is
  selected (Batocera reads every system's when the view is built). A bound or `{random}` path is never
  opened as a file name (Batocera tries to).
* Video shaders as geometry: the `shadow`'s blurred edges (about two
  texels of the video) are hard; the `border`'s bands keep square
  corners (Batocera's follow the distance to the nearest edge, mitered,
  rounded with the shader's `cornerRadius`), the corner squares of the
  outer and inner shadows fade along one axis only; with `minSize` the
  shapes follow the box (Batocera's shader works in the cropped texture
  coordinates); the element's `roundCorners` rounds the picture inside
  the shadow or the border (Batocera clips the whole quad with its
  stencil); the scanlines darken the transparent corners of a rounded
  picture too, and follow the screen's rows before `ScreenRotate` (GL's
  rows are the rotated framebuffer's); the shapes are drawn over a
  picture that is not opaque as over an opaque one (videos are).
* Grid tile video: the player is created when a tile with a video is
  first selected (Batocera creates one per tile with the theme), and the
  existence of the video file is checked by the player opening it
  (Batocera `stat`s every tile's video at each tile update unless
  `PreloadMedias`): the same tile shows the same thing, the image staying
  when the file is missing. A theme change drops the tiles' players (a
  playing video starts again).
* `menuShader`: the processed area is kept until the frame's inside moves
  or changes size, as Batocera keeps it (it drops it on color and size
  changes, and when its opacity changes: here an opacity change only
  modulates it); what is under the frame is not watched (a video playing
  in the bottom GUI is frozen under the menu frame, as in Batocera).
  Carbon's disc of 64 taps is approximated by the reduced-resolution
  triple box blur of the same standard deviation, with its 65 / 49 gain.
  It is drawn for any `ScreenRotate` (Batocera computes it only unrotated,
  and runs the shader directly every frame otherwise). The busy, volume,
  notification and info popups keep their layer while they stay at the
  same place (Batocera processes their area on every frame): what
  changes under them (a game list scrolling under a toast) is not
  followed; while they zoom, the layer computed at full scale is drawn
  stretched.
* Menu theming: Batocera's layout is taken with a `batocera` theme (see
  "Menu theming"); the grid keeps ES's rows (a menu without tabs has no
  hairline tab row) and the subtitle is measured at the menu's width
  (Batocera measures it at 88 % of the screen's). `FullScreenMenu` unset
  on a small output fills the menus only with a `batocera` theme (Batocera
  fills them with any theme: RetroPie themes keep ES's sizes). Batocera
  recolors the elements of the visible rows on every frame (a slider
  rebuilds its value text each time); here only on a color change.
* Menu behaviors: the opening animations of ES's menus, the blinking
  cursor, the RESET button and the small-screen slider come with a
  `batocera` theme only (Batocera has them with every theme: RetroPie
  themes keep ES's menus); `MenuFontScale` is decided on the output
  (Batocera: its render size). The keyboard's key boxes don't fade with
  it.
* Battery icons have no bundled defaults; plane mode is never reported.
* Batocera clips every text extra to its box; here only texts with a
  marquee are clipped.
* Animated images: one texture updated in place (Batocera: a texture per
  frame, each decoded from the whole file); `MaxVRAM` reductions don't
  apply to their frames.
* Grid tiles: the background slides from the previous tile and fades in
  with Batocera; here it zooms as ES's, its colors and corner size mixed
  (C18, C19); the label's font size follows ES's rule (C2).
* Infinite storyboards and nine-patch pulses advance at 30 Hz.
* Text lists: a row's `<itemTemplate>` instance is dropped once the row
  is more than a page (the rows shown) away from the drawn ones, and made
  again (bound, in its theme state) if it comes back; Batocera keeps one
  per entry ever shown (up to the whole list) and walks them all every
  frame. The glow is baked once per drawn row instead of drawing the text
  8 x `glowSize` times, and the scrollbar has square ends (Batocera rounds
  them by `scrollbarCorner`, a fraction of a pixel with carbon's).
  Batocera's `hitTest` walks the rows from the first; `row_at` only the
  visible ones (the same row).
* A video's saturation applies to the picture before the vertex color
  (as for images).
* A text's glow is baked from the text's coverage (the text drawn once
  offscreen) with the glow's alpha, in which the component's opacity is:
  the coverage is kept with the text cache, and the layer is baked again
  the coverage is kept with the text cache (one byte a pixel of the
  text's padded box, beside the glow layer's own, for glowing texts
  only), and the layer is baked again
  from it only for a new alpha (a fade sets the opacity in every frame),
  the same layer (a test bakes each opacity from scratch). On the
  DE10-Nano, carbon-batocera's glowing texts were drawn offscreen again
  in every frame of its carousel's fades (about 10 ms a frame; 3 ms
  with the coverage kept).

## Batocera bugs fixed and quirks kept

* Bug fixed (2026-11-16, SEC-5): a theme's `glowSize` was unbounded.
  Batocera bounds it by nothing either: `Font::renderTextCacheEx` draws
  the text at each of the ring's `8 x glowSize + 1` points every frame
  (`Font.cpp:462-505` of Batocera 43), slow on its GPU but not stuck;
  baked here, a ring costs `w x h x 8 x size` once, on the UI thread, for
  a `(w + 4 x size) x (h + 4 x size)` layer: a `<helpsystem>` with
  `glowSize` 900 froze the frontend at every start (about 1e11 steps and
  13 MB per help label). The size read from a theme (text, text list,
  help system), a storyboard and the grid tiles' labels is at most 64
  (`effects::MAX_GLOW_SIZE`, logged when a theme asks for more): 16 times
  the largest value found in themes (4; Batocera's own uses are 1 and 2).
  A negative size draws no glow, as before (Batocera's `unsigned int`
  makes it about 4 billion, a hang).
* Port bugs fixed (2026-11-11, third cabinet test, carbon's `Icons`
  view): the image's `<shader>` properties were not bound (every tile
  gray); the selection storyboards reached only the template instance's
  root (no selection frame, dim picture, no video in the selected tile);
  a nine-patch ignored its padding (the frame was drawn under the
  picture) and logged "NinePatchComponent missing texture!" once per
  tile when sized before its path; the rating ignored `unfilledColor`
  and `horizontalAlignment`; the help bar ignored the theme's
  `iconA`... images (ES's letters instead of Batocera's
  `buttons_east.svg`...).
* Bug fixed: Batocera gives every `<shader>` uniform to its binding as a
  float, so a bound color (carbon's `colorize`) became a float string its
  renderer cast to an `int`, overflowing for colors of red 0x80 or more;
  a color uniform stays a color.
* Bug fixed: Batocera's `NinePatchComponent::buildVertices` offsets the
  middle column by the top padding and the top row by the left padding;
  each axis takes its own (the same for the symmetric paddings themes
  use).

* Port bug fixed (2026-11-11, second cabinet test): the grid kept the
  item template binder only on the template, and the view sets it before
  its theme brings one, so it was dropped: carbon's `Icons` view (the
  theme's `defaultView`) showed every tile unbound, an empty dark box
  with a favorite star, and the background's `<path>` expression
  (`!{game:folder} && !exists({game:image}) ? ".../defgame.png" : ...`)
  was loaded as a file name ("Could not initialize texture"). The binder
  now stays on the grid.

* Bug fixed: Batocera's grid tile label (`GridTextProperties`[^batocera43-gridtile])
  leaves `autoScroll` uninitialized, so without `singleLineScroll` a label
  scrolls on one line (`singleLineScroll` true) or wraps depending on the
  memory its tile was made in: on the owner's cabinet carbon's grid showed
  the selected `S.C.A.T. : Special Cybernetic Attack Team [nes]` on one
  scrolling line and the other long names on two. Without
  `singleLineScroll` the label does not scroll here: it wraps over two
  lines when its box holds 1.8 lines, selected or not.
* Bug fixed: Batocera's text list fades the selector rectangle and the
  glow with its opacity but not the texts nor the selector image, which
  stayed opaque while the list faded; they fade too.
* Quirk kept: Batocera's text list draws a template list's scrollbar at
  the first row made (two above the visible ones), and keeps
  `<itemTemplate>`, the extra colors, `glowSize`, `glowOffset` and an
  enabled scrollbar when a later element lacks them (`glowColor` goes
  back to none).
* Quirk kept: carbon gives `glowSize` 1 only on PC architectures
  (`ifArch`): elsewhere (the DE10-Nano, a Raspberry Pi) its lists keep
  Batocera's default glow size, 2.
* Bug fixed: Batocera draws the `extraTextColor` segments without the
  component opacity (they stayed opaque while the text faded); they fade
  with the text.
* Bug fixed: Batocera's vertical marquee limit subtracts the top padding
  twice (`mPadding.y() - mPadding.y()`); top and bottom here.
* Quirk kept: a vertical marquee showing one line (a box under 1.8 lines,
  or `multiLine` false) scrolls by the height of its whole text wrapped
  at the box's width, so the line leaves the box and comes back after the
  6 s pause.
* Bug fixed: Batocera's nine-patch `updateColors` mixes the center color
  from the already mixed edge color; both are mixed with `animateColor`
  (what Batocera's `render` shows).
* Bug fixed: the area a frame's post-process shader reads was clamped to
  the screen's left and top edges only (`max(0, ...)`, the width and
  height kept), so near them it read past the right or bottom edge; it is
  the screen's part of the frame's inside plus the margin here.
* Bug fixed: `vscrolleffect.glsl` compares the text's coordinates with
  `s_height`, the box's height on screen: under a scaled parent the bottom
  band was misplaced; both are in the text's units here (the same at
  scale 1).
* Quirk kept: `setAutoScroll` calls `onSizeChanged`, which freezes an
  automatic text size at the current one.
* Quirk kept: the far end of a reflection gets the component opacity twice
  (as Batocera, and as the image reflection here).
* Quirk kept: `autoScrollDelay` / `autoScrollSpeed` set by storyboards or
  bindings have no lower bound (the theme values do).
* Bug fixed: Batocera shows every frame of a GIF for the first frame's
  delay; each frame keeps its own. `.apng` files animate (FreeImage
  decodes only their default image).
* Bug fixed: Batocera's `.m3u` lists always pick their images at random
  (`#RANDOM` had no effect); they go in order unless `#RANDOM` is given.
  An empty list shows nothing (Batocera's random draw is undefined then).
* Bug fixed: a playlist kept running after the image was given another
  path, showing its images over the new one; any other path ends it.
* Bug fixed: a `{random...}` image extra kept the texture of every image
  it showed (`mPlaylistCache`), one more every 10 s among all the system's
  games; random lists keep none (the textures are shared and loaded as any
  image's).
* Bug fixed: after `goToSystem` (each return to the system view) the
  system view's last cursor stayed unset, so the next move had no old
  system: its extras popped instead of sliding or fading out. The system
  shown is the last one.
* Quirk kept: during `fade & slide`, the new system's texts fade in
  without the move its images and videos make.
* Quirk kept: a video's value is empty until it plays (Batocera's
  `getValue`): a new system's video starting with a delay is not compared
  with the old system's playing one, so the two cross-fade even when they
  are the same file.
* Bug fixed: a grid tile image in `size` mode without `gridtile.image`
  was sized from the area's width twice.
* Quirk kept: animations and `.m3u` lists turn the image's fade-in off for
  good (`setAllowFading(false)`); the `.m3u` delay is in milliseconds
  (`#EXT-X-TARGETDURATION` is seconds in HLS); animations loop forever.

## Deferred

* Video `<shader>`s without a cheap equivalent, drawn without their
  effect (the snapshot image gets the shader as images do, only the
  shaders images bake being drawn):
  * `crt`: per screen pixel a sharpened sample of the video
    (`i + 4 f^3`), a low / high curve per half texel row, a square, a
    magenta / green mask on the screen's columns, `pow(c, 0.45)` and a
    saturation mix. The curves fold into four 256-entry tables per
    channel, but the rows split each video row in two and the mask follows
    the screen's columns: the picture would have to be converted at the
    drawn size on the decoder thread (a 320x240 snap in the default
    294x144 box: 42,000 pixels, about 2 ms with the tables; at 1080p a
    912x672 box: 613,000 pixels, the scaler's output four to eight times
    larger than the video's, 10 to 20 ms per picture: 30 to 60 % of an A9
    core at 30 Hz, above the budget left by the decoder) and know the
    picture's screen column parity, which moves with the start effects
    and storyboards;
  * `blur` (`blur` default 3: the center times `int(blur * 1.4)` plus
    `int(blur * 1.4) * (int(blur) - 1)` taps at whole texels of the
    video; 4 + 8 for the default, axis-aligned): a convolution of each
    picture at the video's size on the decoder thread, about 77,000
    pixels x 12 taps x 3 channels for a 320x240 snap: 3 to 5 ms per
    picture on the A9 (10 to 15 % of a core at 30 Hz, a sixth of the
    decoding itself), 3 times that with `blur` 5 (7 directions x 4
    radii), plus a second picture buffer; left out while no theme
    measured on the cabinet needs it;
  * theme GLSL files can't run without a GPU.
* Grid tiles: bindings of the default gridtile's themed children; forced marquees of virtual folders
  (`logoBackgroundImage`); `gridtile.image` shaders of the `:selected`
  variant (the default element's `<shader>` applies).
* `.m3u` items that are themselves animations show their first frame.
* Batocera's `FontScale` (every other font, theme fonts included, 1.31
  times larger below 720 lines and 1.5 times below 320, feature M2):
  applied on a Batocera installation only, with every theme (see "Menu
  behaviors"); elsewhere, with `batocera` themes too, ES's sizes are kept
  (it would change ES's rendering on small outputs).

## Integration (other modules)

Views: done in the [integration pass](batocera-integration.md) (bound extras in every game list and
the system view, extras shown and hidden with the selected system,
item template binder, the UI theme given to the window and the menus).
The list below is kept as written.

* Window (done): `window_impl` keeps the `MenuBackgroundShader`, renders
  it before the GUIs above the bottom one while the stack has more than
  one GUI and the menu theme has a rendered `fadeShader`, skips the
  bottom GUI while it is active, and drops it when the stack is back to
  one GUI, the menu theme changes or the window is deinitialized (see
  [the window notes](core-components-base.md)). It is not reset
  on each push / remove like Batocera's: the frame read back is the one
  on display, which shows the previous menu once one is open.
* Views: keep `BoundComponents::collect(&extras)` when themed and call
  `update(&source)` on cursor changes (system view: the selected system);
  call `on_show` / `on_hide` on extras as today (starts / pauses the `""`
  storyboards); `play_storyboard` for `activate` / `deactivate` of detail
  panels; `ImageGridComponent::set_item_template_binder` in the grid view.
* `RatingComponent` (application layer): `unfilledColor`, `value`,
  `horizontalAlignment`, `padding` and the shared properties can follow
  the same pattern (`Themed`, `register_kind`).
* `screen` view overlay (done in the window): `window::on_theme_changed`
  builds its extras (Batocera themes only) and they are drawn after the
  GUI stack, so their `screenshader`s cover everything (the window
  walks them by index on each update and frame: no copy of the list,
  2026-11-16 performance review, PERF-8). The view
  controller must call `window::on_theme_changed` when the UI theme
  changes (application layer).

## Verification

Unit tests: effect kernels (`renderer::effects`), present-pass effects
(`software`, `fbdev` blitter including rotations), baked variants
(`texture_resource`), animator timing (`storyboard_animator`), the new
element types, bindings, storyboards, baked image effects and text glow
through themes (`theme_ext` tests), grid item templates
(`image_grid_component`), marquee steps, the clipped horizontal marquee,
the reflection quad and the extra color through themes (`text_component`),
bracketed glyphs (`font`), the nine-patch pulse (`nine_patch_component`),
the 30 Hz cap (`storyboard_animator`), video picture effects
(`renderer::effects`, `video_component`), animation decoding, disposals,
APNG blending and memory (`animated_image`), `.m3u` parsing and timing
(`image_playlist`), playlists and `shared` through themes
(`image_component`), the grid tile parts, layout, pulse and storyboards
(`grid_tile_component`), labels and flags fed by the grid
(`image_grid_component`), the vertical marquee fades
(`text_component`: the cuts and ramps, a themed marquee's glyphs), video
`minSize`, `linearSmooth` and `<shader>`, the snapshot's shader
(`video_component`), the shadow against the shader evaluated per pixel,
the scanline rows against GL's parity (rectangles and the turned
textured quad), the border's bands (`picture_shader`), the shapes drawn
with the picture, Batocera's fade-in over the snapshot, the `snapshot`
storyboard, the playlists' start time (`video_component::batocera`
tests), the decoder's start time at each loop (`decoder`), `pixelate` against a per-texel reference
(`renderer::effects`), libVLC's smooth size (`video`), the grid tile's
video: created only when selected, the grid's delay, the `:videoplaying`
mix, the image hidden under the video (`grid_tile_component`), the
selected tile alone given its video (`image_grid_component`), the area
rasterization against the full one and the recorded frame
(`software`), carbon's disc, the box passes and the menu frame layer
(`renderer::effects`, `menu_component`). `software::bench_menu_shader`
(ignored) times the layer. Menu theming: the bridge from a parsed
`menu` view and ES's defaults for RetroPie themes (`menu_theme`), the
themed selector bar, row colors and separators (`component_list`), the
themed buttons (`button_component`), the themed menu frame, title, rows
and arrow with the layer under the translucent frame (`menu_component`),
the message box and text-edit popup with their layers (`gui_msg_box`),
the keyboard's themed keys (`gui_text_edit_popup_keyboard`). Batocera's
layout: the paddings, grid lines, full-screen menus and their place
(`menu_component::batocera_menu_layout`), the title image beside and in
place of the title, the stretched layer of a zooming popup
(`menu_component`), the message box padding (`gui_msg_box`), the
full-screen device window (`gui_detect_device`), the keyboard's
full-screen rule on the output (`gui_text_edit_popup_keyboard`). The
popups' layers and colors: the volume box (`volume_info_component`), the
cards (`async_notification_component`), the toasts and ES's popup
(`gui_info_popup`), the game scraper (`gui_game_scraper`), the save-state picker (`gui_save_state`); the
application GUIs' fonts and colors (`gui_general_screensaver_options`,
`scraper_search_component`).

Checked with Batocera's carbon[^carbon] (the harness's
`large-startup-batocera` checkout): it uses `extraTextColor` (game names),
`singleLineScroll` and `autoScroll` set by `activate` / `deactivate`
storyboards, `autoScrollDelay`, the nine-patch pulse of the selected grid
tile, infinite storyboards, a `fadeShader` and a `menuShader` (the
`blurfx` subset, x86_64 only). The `menus-batocera` scenario (main menu,
UI SETTINGS, an option popup, a message box, the metadata editor and its
keyboard) shows carbon's menu look as Batocera's code draws it: dark
translucent frames over the blurred background, blurred again under each
frame, Cabin fonts, white titles, grey rows with the blue gradient bar
and white text on the selected row, no row separators, faint grid lines
above the buttons and under the titles, the menu icons, the themed
buttons and keyboard keys. Not compared with Batocera itself (no
Batocera build here): the layout differences of "Deviations" are known,
the exact blur and font rendering of Batocera's GL renderer are not
reproduced pixel for pixel. Its `grid`, `Tiles` and
`Boxes` game lists (the full checkout, the harness's media home) show the
tile labels, the favorite flags, `selectionMode image`, `imageSizeMode
minSize` and the selected background's pulse; the idle phases allocate
nothing. RetroPie screens are unchanged (`scripts/compare-screens.sh`).

[^theme-format]: Batocera theme format extensions: specification against RetroPie ES
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^theme-parsing]: Batocera theme dialect: parsing and parsed-data API
[^batocera-gui-component]: Batocera GuiComponent.cpp
[^batocera-binding-manager]: Batocera BindingManager.cpp
[^batocera-storyboard]: Batocera es-core/src/anim (StoryboardAnimator)
[^batocera-components]: Batocera es-core/src/components
[^batocera-shaders]: Batocera resources/shaders
[^batocera-text]: Batocera TextComponent.cpp
[^batocera-ninepatch]: Batocera NinePatchComponent.cpp
[^batocera-video]: Batocera VideoVlcComponent.cpp
[^batocera-image]: Batocera ImageComponent.cpp
[^batocera-playlists]: Batocera es-core/src/playlists (AnimatedGifPlaylist, M3uPlaylist)
[^batocera-gridtile]: Batocera GridTileComponent.cpp
[^carbon]: Batocera's carbon theme
[^batocera-menu]: Batocera MenuComponent.cpp
[^batocera-gles20]: Batocera Renderer_GLES20.cpp (postProcessShader)
[^batocera-theme-data]: Batocera ThemeData.cpp (ThemeMenu)
[^batocera-component-list]: Batocera ComponentList.cpp
[^batocera-button]: Batocera ButtonComponent.cpp
[^batocera-renderer]: Batocera Renderer.cpp (ScreenSettings::fullScreenMenus)
[^batocera-guis]: Batocera es-app/src/guis (GuiGameScraper, GuiSaveState, GuiGameOptions...)
[^batocera-popups]: Batocera es-core/src/guis (GuiInfoPopup, GuiMsgBox...)
[^batocera-text-edit]: Batocera TextEditComponent.cpp (BLINKTIME)
[^batocera-text-edit-popup]: Batocera GuiTextEditPopup.cpp (RESET)
[^batocera-font]: Batocera Font.cpp (menuScaling)
[^batocera-theme-installer]: Batocera GuiThemeInstaller.cpp (centerWindow)
[^batocera43-textlist]: Batocera 43.1 TextListComponent.h (render, update, applyTheme, onCursorChanged, hitTest, updateCameraOffset, getRowHeight)
[^batocera43-scrollbar]: Batocera 43.1 ScrollbarComponent.cpp (fromTheme)
[^bato43-renderers]: Batocera 43.1 es-core/src/renderers (setMatrix, drawRect, createTexture)
[^batocera43-systemview]: Batocera 43.1 SystemView.cpp (loadExtras, activateExtras, updateExtras)
[^batocera43-video]: Batocera 43.1 VideoComponent.cpp (applyTheme path, setPlaylist, setProperty, onVideoStarted)
[^batocera43-vlc]: Batocera 43.1 VideoVlcComponent.cpp (handleLooping, startVideo, onShow)
[^batocera43-random]: Batocera 43.1 SystemRandomPlaylist.cpp
[^batocera43-image]: Batocera 43.1 ImageComponent.cpp (setPlaylist, getMaxSizeInfo, update)
[^batocera43-imageio]: Batocera 43.1 ImageIO.cpp (loadFromMemoryRGBA32, adjustPictureSize)
[^batocera43-texturedata]: Batocera 43.1 TextureData.cpp (initImageFromMemory, setMaxSize, isMaxSizeValid)
[^batocera43-themedata]: Batocera 43.1 ThemeData.cpp (createExtraComponent, makeExtras)
[^batocera43-gridtile]: Batocera 43.1 GridTileComponent.cpp (resize, renderContent, setImage, GridTextProperties)
[^batocera43-imagegrid]: Batocera 43.1 ImageGridComponent.h (render, applyTheme, loadTile)
[^batocera43-rating]: Batocera 43.1 RatingComponent.cpp (updateVertices, updateColors, applyTheme)
[^batocera43-helpstyle]: Batocera 43.1 HelpStyle.cpp and HelpComponent.cpp (iconMap, getIconTexture, glow)
[^batocera43-window]: Batocera 43.1 Window.cpp (setHelpPrompts)
[^upstream]: Batocera upstream review, December 2026
[^upstream-imagegrid]: Batocera ImageGridComponent.h (master, 2026-12-22)
