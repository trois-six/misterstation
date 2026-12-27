---
type: Porting Notes
title: "Batocera theme dialect: rendering in the core components"
description: "How MiSTerStation draws what Batocera themes add to EmulationStation's (animations, bindings, templates, effects, videos, menu styles) without a GPU, and what differs from Batocera."
tags: [porting, batocera, theme, components, renderer, effects, storyboards, bindings, grid, menus]
status: draft
sources:
  - { id: batocera-gui-component, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/GuiComponent.cpp", title: "Batocera GuiComponent.cpp" }
  - { id: batocera-components, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components", title: "Batocera es-core/src/components" }
  - { id: batocera-binding-manager, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/BindingManager.cpp", title: "Batocera BindingManager.cpp" }
  - { id: batocera-storyboard, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/anim", title: "Batocera es-core/src/anim (StoryboardAnimator)" }
  - { id: bato43-renderers, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/renderers", title: "Batocera 43.1 es-core/src/renderers (setMatrix, drawRect, createTexture)" }
  - { id: batocera43-texturedata, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/resources/TextureData.cpp", title: "Batocera 43.1 TextureData.cpp (initImageFromMemory, setMaxSize, isMaxSizeValid)" }
  - { id: batocera43-imageio, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/ImageIO.cpp", title: "Batocera 43.1 ImageIO.cpp (loadFromMemoryRGBA32, adjustPictureSize)" }
  - { id: batocera43-rating, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/RatingComponent.cpp", title: "Batocera 43.1 RatingComponent.cpp (updateVertices, updateColors, applyTheme)" }
  - { id: batocera43-helpstyle, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/HelpStyle.cpp", title: "Batocera 43.1 HelpStyle.cpp and HelpComponent.cpp (iconMap, getIconTexture, glow)" }
  - { id: batocera-image, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ImageComponent.cpp", title: "Batocera ImageComponent.cpp" }
  - { id: carbon, resource: "https://github.com/fabricecaruso/es-theme-carbon/tree/b921e1734d88d6bc7b9e8cb97dd8f8b91ba2058a", title: "Batocera's carbon theme" }
  - { id: batocera43-gridtile, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/GridTileComponent.cpp", title: "Batocera 43.1 GridTileComponent.cpp (resize, renderContent, setImage, GridTextProperties)" }
  - { id: batocera43-textlist, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/TextListComponent.h", title: "Batocera 43.1 TextListComponent.h (render, update, applyTheme, onCursorChanged, hitTest, updateCameraOffset, getRowHeight)" }
  - { id: batocera43-scrollbar, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/ScrollbarComponent.cpp", title: "Batocera 43.1 ScrollbarComponent.cpp (fromTheme)" }
  - { id: batocera-text, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/TextComponent.cpp", title: "Batocera TextComponent.cpp" }
  - { id: batocera-ninepatch, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/NinePatchComponent.cpp", title: "Batocera NinePatchComponent.cpp" }
  - { id: batocera-playlists, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/playlists", title: "Batocera es-core/src/playlists (AnimatedGifPlaylist, M3uPlaylist)" }
  - { id: batocera43-random, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/SystemRandomPlaylist.cpp", title: "Batocera 43.1 SystemRandomPlaylist.cpp" }
  - { id: batocera-gridtile, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/GridTileComponent.cpp", title: "Batocera GridTileComponent.cpp" }
  - { id: batocera43-imagegrid, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/ImageGridComponent.h", title: "Batocera 43.1 ImageGridComponent.h (render, applyTheme, loadTile)" }
  - { id: upstream-imagegrid, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/master/es-core/src/components/ImageGridComponent.h", title: "Batocera ImageGridComponent.h (master)" }
  - { id: upstream-list-grouping, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/01b525d3/es-core/src/components/ListGrouping.h", title: "Batocera ListGrouping.h (master)" }
  - { id: batocera-video, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/VideoVlcComponent.cpp", title: "Batocera VideoVlcComponent.cpp" }
  - { id: batocera43-shaders, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/2c29a330e487210a7d51ad2650bb7b280ea44c86/resources/shaders", title: "Batocera 43.1 resources/shaders (shadow, scanlines, border, crt, blur)" }
  - { id: batocera43-gles20, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/renderers/Renderer_GLES20.cpp", title: "Batocera 43.1 Renderer_GLES20.cpp (drawTriangleStrips: outputSize, inverted rendering)" }
  - { id: batocera43-video, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/VideoComponent.cpp", title: "Batocera 43.1 VideoComponent.cpp (applyTheme path, setPlaylist, setProperty, onVideoStarted)" }
  - { id: batocera43-themedata, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/ThemeData.cpp", title: "Batocera 43.1 ThemeData.cpp (createExtraComponent, makeExtras)" }
  - { id: batocera43-vlc, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/components/VideoVlcComponent.cpp", title: "Batocera 43.1 VideoVlcComponent.cpp (handleLooping, startVideo, onShow)" }
  - { id: batocera43-systemview, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/views/SystemView.cpp", title: "Batocera 43.1 SystemView.cpp (loadExtras, activateExtras, updateExtras)" }
  - { id: batocera-theme-data, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/ThemeData.cpp", title: "Batocera ThemeData.cpp (ThemeMenu)" }
  - { id: batocera-component-list, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ComponentList.cpp", title: "Batocera ComponentList.cpp" }
  - { id: batocera-button, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/ButtonComponent.cpp", title: "Batocera ButtonComponent.cpp" }
  - { id: batocera-menu, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/MenuComponent.cpp", title: "Batocera MenuComponent.cpp" }
  - { id: batocera-guis, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis", title: "Batocera es-app/src/guis (GuiGameScraper, GuiSaveState, GuiGameOptions...)" }
  - { id: batocera-popups, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis", title: "Batocera es-core/src/guis (GuiInfoPopup, GuiMsgBox...)" }
  - { id: batocera-renderer, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/renderers/Renderer.cpp", title: "Batocera Renderer.cpp (ScreenSettings::fullScreenMenus)" }
  - { id: batocera-theme-installer, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiThemeInstaller.cpp", title: "Batocera GuiThemeInstaller.cpp (centerWindow)" }
  - { id: batocera-text-edit, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components/TextEditComponent.cpp", title: "Batocera TextEditComponent.cpp (BLINKTIME)" }
  - { id: batocera-text-edit-popup, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/guis/GuiTextEditPopup.cpp", title: "Batocera GuiTextEditPopup.cpp (RESET)" }
  - { id: batocera43-window, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-core/src/Window.cpp", title: "Batocera 43.1 Window.cpp (setHelpPrompts)" }
  - { id: batocera-font, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/resources/Font.cpp", title: "Batocera Font.cpp (menuScaling)" }
  - { id: batocera-gles20, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/renderers/Renderer_GLES20.cpp", title: "Batocera Renderer_GLES20.cpp (postProcessShader)" }
  - { id: batocera-shaders, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/resources/shaders", title: "Batocera resources/shaders" }
---

# Batocera theme dialect: rendering in the core components

`core::theme_data` parses the `batocera` theme dialect
([parsing](batocera-theme.md)); what a theme may contain is in the
[format reference](batocera-theme-format.md). This page covers what the
components do with the parsed data: the properties Batocera adds to every
component[^batocera-gui-component], its new
elements[^batocera-components], bindings[^batocera-binding-manager],
storyboards[^batocera-storyboard], item templates, menu themes and shader
effects. Everything is re-implemented from Batocera's behavior; no code is
copied.

Batocera draws with a GPU at every frame. Here a CPU may have to draw it
all, so the rule is: compute an effect once, keep the result, and draw it
as a plain picture.

## RetroPie themes are untouched

A component themed by a `retropie` theme creates no Batocera state:
`apply_theme` runs ES's code, then the Batocera part only when
`theme.is_batocera()`, and `render`, `update` and `on_show` test one empty
pointer before ES's path. Menus take ES's fonts, colors, images and layout,
videos keep ES's quad, and the renderer keeps ES's rounding and filters.

## Files

| File | Content |
|---|---|
| `src/core/components/theme_ext.rs` | `ThemeExt` (Batocera's `GuiComponent` members), the `Themed` trait, the type registry, themed children, bindings, storyboard control, item templates |
| `src/core/components/storyboard_animator.rs` | playing storyboards |
| `src/core/components/system_status.rs` | battery, network and address, cached 10 s |
| `container_component.rs`, `stack_panel_component.rs`, `rectangle_component.rs`, `clock_component.rs`, `battery_text_component.rs`, `battery_icon_component.rs`, `network_icon_component.rs`, `screen_shader_component.rs` | the new elements |
| `image_component.rs`, `text_component.rs`, `nine_patch_component.rs`, `date_time_component.rs`, `web_image_component.rs` | Batocera's properties on ES's elements |
| `image_playlist.rs`, `src/core/resources/animated_image.rs` | `.m3u` lists; `.gif` and `.apng` animations |
| `image_grid_component.rs`, `image_grid_component/groups.rs`, `list_grouping.rs`, `grid_tile_component/batocera.rs` | item templates, groups, the parts of a tile |
| `src/app/components/text_list_component.rs` | text lists |
| `video_component.rs`, `video_component/batocera.rs`, `picture_shader.rs`, `src/app/system_random_playlist.rs` | video effects, extras and playlists |
| `menu_theme.rs`, `menu_component.rs` | the menu theme given to the controls; the `menuShader` layer |
| `src/core/renderer/effects.rs` | the kernels: baked image effects, glow, blur, screen effects, video pictures |
| `src/core/resources/texture_resource.rs` | baked variants (`TextureResource::baked`), counted in `MaxVRAM` |
| `src/app/views/system_view.rs` | transitions, static backgrounds, the selected system's extras |
| `resources/shaders/*` | the files themes name (`:/shaders/grayscale.glsl`...), written for MiSTerStation so that the paths resolve; the software renderer does the effects itself |

## Component model

| Batocera | MiSTerStation |
|---|---|
| `GuiComponent` members (padding, screen offset, clip rectangle, scale origin, bindings, storyboards, extra children) | `ThemeExt`, boxed in each component that needs one |
| `getProperty` / `setProperty` | `Themed::get_property` / `set_property`, values as `PropValue` |
| `dynamic_cast` on any component | `theme_ext::as_themed`, a registry of the themed types |
| `ThemeData::createExtraComponent` | `theme_ext::create_component(type)` |
| `getTransform` with offset and scale origin | `ThemeExt::pre_transform`, one translation before ES's transform |
| `loadThemedChildren`, `applySelfTheme` | `load_themed_children`, `apply_child` |
| `TextComponent` and `ImageComponent` subclasses | wrappers holding the text or image |

`src/core/gui_component.rs` stays ES's: each Batocera-aware component
renders its own `ThemeExt`.

## Batocera's rendering

Batocera's renderers[^bato43-renderers] differ from ES's in two ways: they
keep sub-pixel positions where ES rounds them, and they filter the textures
created `linear` with `GL_LINEAR` both ways where ES magnifies with
`GL_NEAREST`. Without this, a carousel's logos at half-pixel positions sit
half a pixel off and look harder than on Batocera.

`ViewController::onThemeChanged` calls
`renderer::set_batocera_rendering(theme.is_batocera())` before the views lay
out their vertices.

| Place | ES | With a `batocera` theme |
|---|---|---|
| `setMatrix`, `drawRect` | rounded | not rounded |
| `ImageComponent::resize` | rounded | not rounded; an SVG is rasterized at the rounded size |
| `ImageComponent::updateVertices` | rounded | rounded for an SVG only |
| nine-patches, videos | rounded | not rounded |
| glyphs; `TextComponent` and `TextListComponent` matrix | rounded | rounded |
| text of buttons, sliders, date and text editors | rounded | not rounded |
| ratings, clip rectangles | rounded | rounded |

| Texture | ES | With a `batocera` theme |
|---|---|---|
| images | min `GL_LINEAR`, mag `GL_NEAREST` | the same, or `GL_LINEAR` both ways when `linear` |
| font atlases | `GL_NEAREST` | `GL_LINEAR` |

`linear` images are those with `setIsLinear(true)` or `linearSmooth`: the
system carousel's logos, a game carousel's `image` source, help icons, the
message box's and input configuration's icons, the scraper's thumbnail,
nine-patches, stars and the controller activity icons. Batocera keeps one
texture per path and filter; here the texture is shared and the filter
belongs to the draw (`renderer::set_texture_linear`, `DrawCmd::smooth`).

* **GL and GLES** set the two filter parameters when a texture is drawn the
  other way; **Vulkan** has two more samplers.
* **The software renderer** filters with `GL_LINEAR`'s weights (8 bits, as
  llvmpipe). A quad whose pixel centers fall on texel centers (glyphs,
  images at their size) samples one texel and keeps the plain loops, so
  text and unscaled images cost nothing more. A grid frame takes up to 10 %
  more rasterizer work, a logo about 20 % more per pixel, menus nothing.

An SVG keeps its file's aspect ratio (its size is the requested height and
the width that follows[^batocera43-texturedata]); ES gives it its raster's
whole-pixel size, and the third of a pixel between them moves a line break
in the menus.

Batocera also loads an image larger than its component's maximum size
rescaled with FreeImage's box filter[^batocera43-imageio]. That rescale is
ported byte for byte ([resources](core-resources.md)). Against Batocera 43.1
with the NeoGeo theme at 1280x720, the carousel logo and the stars are
identical; what differs is a header picture at a sub-pixel position and
part of the game list's help panel.

## Properties rendered

| Type | Properties | Notes |
|---|---|---|
| all | `x y w h padding scale scaleOrigin opacity offset offsetX offsetY clipRect clipChildren onclick visible` | `offsetY` is relative to the parent's height; opacity replaces the children's (ES's rule) |
| `image` | `minSize reflexion reflexionOnFrame horizontalAlignment verticalAlignment roundCorners saturation flipX flipY autoFade linearSmooth shared <shader>`; `.gif`, `.apng`, `.m3u` paths | `saturation` may exceed 1 |
| `gridtile` | `selectionMode imageSizeMode reflexion`, the `gridtile.*` elements | [grid tiles](#grid-tiles) |
| `text`, `datetime`, `clock`, `batteryText` | `glowColor glowSize glowOffset verticalAlignment multiLine padding emptyTextDefaults extraTextColor reflexion reflexionOnFrame autoScroll singleLineScroll autoScrollDelay autoScrollSpeed` | |
| `ninepatch` | `color centerColor edgeColor cornerSize padding animateColor animateColorTime` | |
| `video` | `roundCorners saturation minSize linearSmooth <shader>` and those of the [video notes](batocera-screensaver-video.md) | |
| `container`, `stackpanel` | children, `clipChildren`; `orientation reverse separator` | a stack is laid out on theme, size and binding changes only |
| `rectangle` | `color borderColor borderSize roundCorners` | opacity does not fade the fill (as Batocera) |
| `clock` | follows `DrawClock`, `ClockMode12` | changes once a minute: the loop is woken then, there is no timer |
| `batteryText`, `batteryIcon` | `incharge full at75 at50 at25 empty` | follow `ShowBattery`; the icon has no default pictures |
| `networkIcon` | `networkIcon planemodeIcon path` | connected means a default route; plane mode is never reported |
| `screenshader` | `path` and uniforms | [effects](#effects-without-a-gpu) |
| `webimage` | `path` (a URL) | |
| `imagegrid` | `<itemTemplate>`, `<groupTemplate>`, `groupBy`... | |
| `textlist` | `lines opacity glowColor glowSize glowOffset extraTextColor extraTextSelectedColor scrollbarColor scrollbarSize scrollbarCorner scrollbarAlignment <itemTemplate>` | [text lists](#text-lists) |
| `rating` | `unfilledColor horizontalAlignment value` | the unfilled stars take `unfilledColor`, else `color`[^batocera43-rating] |

A `helpsystem` also gives the buttons' pictures (`iconA`, `iconB`,
`iconUpDown`...), looked up before the bundled ones, and a glow around the
labels[^batocera43-helpstyle].

Settings read by these components come from the theme environment's lookup,
which never creates one.

## Bindings

`theme_ext::update_bindings(component, source)` resolves each bound property
with its type and sets it, gives storyboard animations their `enabled`, and
goes through the themed children. A property the element map does not list is
typed by the component, and an image's `<shader>` uniforms are bound as
`shader.*`[^batocera-image]: carbon enables its grayscale shader this way,
only for games tagged as not working[^carbon].

`WithGlobals` answers the `global` namespace (`help`, `clock`,
`architecture`, screen size and ratio, `vertical`, `battery`,
`batteryLevel`, `network`, `ip`) and `settings`, after the view's own
source. `{global:ip}` is an address of a link that is up (IPv4 first, a
link-local one last). The first theme that binds it opens a netlink socket
the main loop watches, where Batocera polls; nothing is opened otherwise.

A view keeps the list of its components that have bindings
(`BoundComponents::collect`), so a cursor change visits only those.
`exists()` uses the process-wide cache.

## Storyboards

The timing is Batocera's: starting values saved at the first update and
restored by `stop`, a missing `from` or `to` read from the component,
`begin`, `repeat`, `autoReverse`, `repeatAt`, frames over 500 ms skipped.
`on_show` starts the storyboard without an event; `play_storyboard` starts
another (`activate`, `deactivate`, `scroll`...). A running one holds the
power saver; an element at rest costs one test per update.

**Infinite storyboards step every 30 ms**, every second refresh at 60 Hz,
where Batocera steps at each frame: they never let the screen rest, and
this halves the drawing. The step is 30 and not 33 because two refreshes,
33.3 ms, are counted as 32 to 34 by the loop's whole milliseconds, and a
33 ms step often waited for a third refresh. A storyboard that ends is not
slowed.

## Item templates

`theme_ext::instantiate_template` builds a `container` with the template's
elements. A grid makes one per tile and binds it again only when the tile
shows another entry; a text list makes one per drawn row.

Selection follows `GridTileComponent::handleStoryBoard`[^batocera43-gridtile]:
the instance and every visible child at any depth play `activate` or
`deactivate`, else their default storyboard, with the first frame applied
at once; a child with neither plays `scroll`. Finished ones keep their last
values. Showing, hiding, menus on top and the screensaver reach the
instances, so the selected tile's video plays only while its list is on
top.

## Text lists

A `batocera` theme's `textlist` has the layout of Batocera's
`TextListComponent`[^batocera43-textlist]. On a Batocera installation every
theme gets it; elsewhere RetroPie themes keep ES's.

* **Rows** start at the top of the box, at `i x rowHeight - camera`. The
  camera centers the cursor's row within the list, so partial rows show at
  both edges (ES scrolls by whole rows). They are clipped at the box, not
  at the margins: a long name reaches the edges.
* **The selector** is under the cursor's row, inside the clip. With `lines`
  the box holds that many rows.
* **`<itemTemplate>`**: a row is made when first drawn, bound by the view
  (the row's name is `{grid:label}`), and dropped when it is more than a
  page away. Batocera keeps one per entry ever shown and walks them all.
  Without a binder the rows stay texts.
* **Glow**: Batocera draws each text `8 x glowSize` more times per frame.
  Here the ring is composited once into a layer when the row appears, then
  drawn as one quad. The layer is the ring of copies, byte for byte.
* **Extra colors**: `(...)` and `[...]` take `extraTextColor`, or
  `extraTextSelectedColor` on the cursor's row.
* **Scrollbar**: enabled by `scrollbarColor`[^batocera43-scrollbar], shown
  1.5 s after a move, then faded in 0.35 s.
* **Opacity** fades the selector, the texts and the glow.

## Text: marquee, reflection, extra color

Batocera's `TextComponent`[^batocera-text], `batocera` themes only.

* **Horizontal marquee** (`autoScroll` `horizontal`, or
  `singleLineScroll`): after `autoScrollDelay` (6 s) and one second, an
  overflowing line scrolls with a copy behind it, then starts over.
* **Vertical marquee**: the wrapped lines go up one pixel every
  `autoScrollSpeed` ms (150), rest 6 s at the end and start over. They fade
  over 4 pixels at both edges, as `vscrolleffect.glsl` does: glyphs are cut
  at the bands' edges and their vertex colors make the ramp, which gives
  the shader's value at each pixel on every renderer.
* A one-line text with a marquee is never cut with "...". A marquee clips
  its text to the box; other texts are not clipped (Batocera clips all).
* Each step asks the main loop for the next one, without a timer, and
  allocates nothing.
* **Reflection** (`reflexion`): the glyphs' coverage is drawn once into an
  alpha texture, then one mirrored quad with a gradient is drawn.
  Batocera recolors and redraws every glyph at each frame.
* **Glow**: the coverage is kept beside the layer (one byte per pixel), so
  a fade bakes a new alpha without drawing the text again: 3 ms a frame
  instead of 10 in a carousel's fade on the DE10-Nano.
* **Extra color**: the font marks the bracketed glyphs when the text is
  built; an element without the property keeps the previous one, as
  Batocera.

## Nine-patches

`animateColor` pulses between that color and the theme's over
`animateColorTime`[^batocera-ninepatch], in steps of 30 ms as infinite
storyboards. Patches are laid out inside the padding; a negative one draws
outside the component (carbon's selection frame).

## Image playlists and `shared`

In a `batocera` theme some image paths are playlists[^batocera-playlists].
A RetroPie theme and a `webimage` show the first frame.

* **`.gif`, `.apng`**: the file is kept in memory and each frame decoded
  when due into one texture, for its own delay. The first frame is read
  with the view, so an animation is never late after a key. A large frame
  takes longer to decode than its delay on the DE10-Nano: it plays slower
  there. Hidden, an animation frees its texture and goes on later from the
  same frame.
* **`.m3u`**: one image per line, relative to the list, with `#RANDOM`,
  `#RESETONSHOW` and `#EXT-X-TARGETDURATION:<ms>` (10,000 by default).
* **`{random}`** extras of the system view: `{random}` and
  `{random:image}`, `thumbnail`, `marquee`, `fanart`, `titleshot` show a
  random game's picture, another every 10 s[^batocera43-random]. The games
  are walked when the system is first shown, not when the view is built.
* A playlist advances only while its image is drawn: a hidden one decodes,
  loads and wakes nothing. Its phase may thus differ from Batocera's when a
  storyboard makes the image appear late.
* **`shared` false** gives the image a texture of its own, shared only with
  the elements of the same name, so that a bound on its size is not merged
  with other uses of the file.

## Grid tiles

Batocera themes the parts of a tile through elements of the grid's
view[^batocera-gridtile]:

| Element | Part |
|---|---|
| `gridtile.background`, ninepatch `gridtile` | the background, its `padding` in pixels (negative grows it) and its pulse |
| `gridtile.image` | the image, placed relative to the image area |
| text `gridtile` or `gridtile.text` | the label; `pos` merges it over the image |
| `gridtile.marquee`, `.favorite`, `.cheevos`, `.overlay` | pictures made only when themed |
| children of the default `gridtile` | drawn by z-index around the image |

Each has a `:selected` variant, mixed in with the selection zoom. The
`gridtile` properties ES has keep ES's rendering.

* **Video in a tile**: with `showVideoAtDelay`, the selected tile plays its
  game's video after the delay, with the `:videoplaying` variants mixed in
  while it fades in. Only the selected tile is given a path, and its player
  is made the first time it is needed: one video decodes at most. Batocera
  makes a player per tile and checks each file.
* **`autoLayout` with a zero axis** computes the missing count from the
  grid's proportions and `cellProportion`; ES ignores such a layout.
* **The grid's `zIndex`** is applied, and the selected tile is drawn inside
  the grid's clip[^batocera43-imagegrid] (ES: last, unclipped).
* **Default pictures** (cartridge, folder) are fitted at 90 % of the area,
  never cropped, with the game's name over them even when the theme hides
  the label.
* `imageSource` `marquee` falls back on the thumbnail. The sources other
  than `image`, `marquee` and `thumbnail` are read as `thumbnail`.

### Groups

`groupBy`, `sortBy`, `groupBands` and their
kin[^upstream-imagegrid][^upstream-list-grouping], `batocera` themes only
(`list_grouping`, `image_grid_component::groups`,
`text_list_component::groups`):

* **Order**: entries with the same value go together, `groupsAtStart`
  first, `groupsAtEnd` last, the others alphabetically. `sortBy` orders
  within a group, or the whole grid: numbers as numbers, text naturally
  (`Game 2` before `Game 10`), missing values last. The cursor follows its
  entry; letters and random game keep the list's order.
* **In a grid**, groups need a vertical one without `centerSelection`; otherwise only
  `sortBy` applies. Each starts a new row under a header (the text
  `gridgroup`, or a `<groupTemplate>`).
* **Bands**: one row per group, scrolled sideways by itself. A mouse drag
  moves a band after 8 px; the wheel moves by rows or bands.
* **In a text list**, each group starts with a header a row tall by default
  (the text `listgroup`, or a `<groupTemplate>`). The camera, the mouse and
  the scrollbar count the headers. A single group has none.
* **The system view's** grid and text list have them too
  ([views](batocera-views.md), "The system view as a grid or a text list").
* **Cost**: one or two properties read per game when the list is filled.
  Tiles are a ring of the rows in view and two on each side; a frame whose
  window stays allocates nothing. A text list finds its first row and
  headers by two binary searches a frame, and keeps the headers in view and
  a box away. Without `groupBy` and `sortBy` a list pays one test.

## Video pictures

The player applies these to each picture where it converts it: FFmpeg on
the decoder thread, libVLC before the upload[^batocera-video]. The
snapshot gets the same effects as an image.

* **A negative `roundCorners`** rounds the corners of the box the picture is
  fitted in: only what reaches them is cut. Images do the same.
* **`saturation`, `roundCorners`** and the shaders `grayscale`, `negative`,
  `pixelate`: about 1 ms for a 320x240 picture.
* **`minSize`**: the video covers the box and its overflow is cut equally.
  The snapshot fits in the box.
* **`linearSmooth`**: pictures are converted to the drawn size even when it
  is larger than the video, so the scaler interpolates.

### Video shaders drawn as geometry

Three of Batocera's shaders[^batocera43-shaders] draw simple shapes, so
`picture_shader.rs` draws them as rectangles with the picture, on every
renderer. Batocera's quad is inverted for a video[^batocera43-gles20],
which decides where the shapes go.

* `shadow`: the picture made smaller, and its shadow as two black
  rectangles at half the alpha, right and below.
* `scanlines`: one rectangle per dark row, following GL's row parity; a
  turned video takes a 1x2 texture instead.
* `border`: outer shadow, border and inner shadow as bands, one rectangle
  per side.

On a snapshot, `shadow` is baked and the two others are not drawn.

### Fade-in and snapshot

As Batocera's `VideoComponent`[^batocera43-video]: a delayed video shows
its snapshot for the whole delay, then fades in over 400 ms with a cubic
curve while the snapshot fades out. The picture follows the component's
opacity. The snapshot plays the element's `snapshot` storyboard. RetroPie
themes keep ES's fade from black over 200 ms.

## Video extras

A `video` with `extra="true"` is a component of its own in any
view[^batocera43-themedata]. ES makes only image and text extras, so
RetroPie themes still skip it.

* **Path**: `path`, else `default`. A bound path plays the bound value when
  the file exists, else the default. `enabled` false stops the video.
* **Start**: without a delay it shows with its first picture; a default
  storyboard waits for the video[^batocera43-vlc].
* **Playlists** (system view[^batocera43-systemview]): `{random}` plays a
  random game's video, a `.m3u` the videos of the list, the next one at
  each end. A playlist without delay or snapshot skips the first 0.7 s of
  its videos, which often fade in.
* **One video decodes**, two during a transition: the extras of the other
  systems are hidden and hold no media. A video pauses under a menu and
  stops under the screensaver. While a held direction moves the carousel
  fast, none starts.

## System view

With a `batocera` theme, and with every theme on a Batocera installation,
the system view moves its extras as Batocera's[^batocera43-systemview];
elsewhere RetroPie themes keep ES's drawing and its fade to black.

* **Transitions**: `TransitionStyle`, where `auto` is the view's
  `extraTransition`, else the carousel's `defaultTransition`, else `slide`.
  `slide` moves the extras with the carousel, `instant` swaps them, `fade`
  cross-fades them, `fade & slide` also moves the new ones by 1/48 of the
  screen. Speed and direction are the theme's.
* **Cross-fade**: the pictures, videos and texts the new system does not
  show fade out; those it shares are drawn once, opaque; backgrounds
  (`background`, `bg-*`, `bg_*`) stay opaque underneath. Other kinds are
  swapped.
* **`extra="static"`** extras stay in place, clipped to their system's part
  of the screen.
* **`staticBackground*`** elements are drawn for every system behind the
  carousel and do not move.
* **`logoPos`** replaces the carousel's logo offsets.

## Menu themes

A `batocera` theme styles every menu, popup and control through its `menu`
view[^batocera-theme-data]. `menu_theme()` returns its values, or ES's
defaults for a RetroPie theme; `themed` says which. It is rebuilt when the
UI theme changes, and its fonts are loaded when the first menu opens.

| Part | Theme values |
|---|---|
| Frames | `menubg` `path`, `color`, `centerColor`, `cornerSize`; the `menuShader` under them |
| Titles | `menutitle` font and color, a background in its `selectorColor` |
| Rows[^batocera-component-list] | `menutext`; the selected row's bar from `selectorColor` to `selectorColorEnd`, its elements in `selectedColor`; `menugroup` headers; `separatorColor` |
| Small text, footer | `menutextsmall`, `menufooter` |
| Grid lines | `menugrid` `separatorColor` |
| Buttons[^batocera-button] | `menubutton` `path`, `filledPath`, `cornerSize` |
| Controls | `menuswitch`, `menuslider`, `menutextedit`; option arrows tinted with the text color |
| Scrollbar, icons | `scrollbarColor`..., `menuIcons` |

The layout is Batocera's too[^batocera-menu][^batocera-guis][^batocera-popups]:

| Part | `batocera` theme | RetroPie theme (ES) |
|---|---|---|
| Button grid | paddings of 2.96 % of the height, 0.52 % of the width | 32 px, 10 px |
| Button text padding | `max(12 px, 1.4 % of the width)` | 12 px |
| Message box padding | 1 % of the width | 20 px |
| Grid lines | under the title, above the buttons | none |
| Full-screen menus | `FullScreenMenu`, or a small output (480 px or less, or `ForceSmallScreen`)[^batocera-renderer] | `FullScreenMenu` only |
| Title picture | beside or instead of the title: the game menu shows the marquee | the game's name |
| Game scraper | 90 % x 85 % of the screen | 95 % x 74.7 % |

The RetroAchievements menus have a title picture with every theme, and the
theme installer keeps Batocera's window
size[^batocera-theme-installer] with every theme: ES has neither.

## Menu behaviors

Some menus open with a move, a zoom and a fade over
350 ms[^batocera-gui-component], unless `TransitionStyle` or
`PowerSaverMode` is `instant`.

| Screen | Animation | When |
|---|---|---|
| Main menu, game list options, quick access | zoom and fade | `batocera` theme, or a Batocera installation |
| Game menu | a panel sliding in from the right edge; with full-screen menus, zoom and fade | the same; else ES's centered menu |
| Navigation bar of the systems | slides in from the left | always |
| On-screen keyboard | zoom and fade | always |
| Save-state picker, viewers | rise from the bottom | always |

"Always" are the screens ES does not have. Also with a `batocera` theme, or
on a Batocera installation:

* the text cursor blinks (shown 500 ms of each second, dimmed when not
  editing[^batocera-text-edit]);
* ES's text popup has a RESET button[^batocera-text-edit-popup];
* the slider is 25 % of the width on a small screen;
* the carousel's text logos use the medium font on a small screen.

**Help bar**: Batocera sorts the prompts by its confirm button where ES has
`a`, and puts cancel just before START and SELECT[^batocera43-window]. On a
Batocera installation, where confirm is `b`, a game list's bar thus reads as
Batocera's.

**`MenuFontScale`** enlarges the fonts the `menu` view sets[^batocera-font]:
the setting when it is above 0 and below 4, else 1.5 below 320 output lines,
1.31 below 720, 1 above. It looks at the output, not at the size drawn: on a
MiSTer the picture may be drawn at 960x540 and shown at 1080p. `FontScale`,
for every other font, applies on a Batocera installation only: elsewhere it
would change ES's rendering on small outputs.

## Menu frames: `menuShader`

Batocera runs the menu theme's `menuShader` once over what lies under a menu
frame, plus 50 pixels around, keeps the result and draws it under the
frame[^batocera-gles20]. `MenuShaderLayer` does the same without reading the
screen back:

* `renderer::rasterize_recorded` draws the frame's commands so far over
  that area, on the CPU and on every backend. Reading a GL frame back would
  stall the GPU, and would give the previous frame.
* The effect runs once and the inside is kept as a texture (341 KB at
  640x360, 1.4 MB at 1280x720) until the frame moves or closes. What changes
  underneath, such as a video, is frozen, as on Batocera.
* A popup that zooms draws the full-scale layer stretched. Batocera
  processes these popups at each frame.
* Under an opaque frame nothing is computed, since none of it shows.
* Recognized: `blur.glsl`, the kawase `.glslp`, `grayscale`, `negative`,
  `scanlines` and a theme's `gaussianblur.glsl` by its file name
  (carbon's). Blurs are three box passes at reduced resolution, of the same
  deviation; carbon's divides 65 samples by 49, and that gain is kept.

At 640x360 a layer costs about 22 M instructions, 36 ms on the DE10-Nano,
once per menu; a small popup 8 to 18 ms. Carbon offers its blur only on
`x86_64` and `windows`, so with it a MiSTer or a Raspberry Pi pays nothing.

## Effects without a GPU

Batocera's effects are GLSL files[^batocera-shaders] run at each draw or
frame.

| Batocera | MiSTerStation | Cost |
|---|---|---|
| image `saturation`, `roundCorners`, `grayscale`, `negative`, `shadow`, `pixelate` | baked once into a variant of the texture, reduced to about the display size, shared, counted in `MaxVRAM` | 3 to 8 ms once for a 600x800 picture on the A9; then a plain draw |
| image `reflexion` | one more quad with a gradient | one draw |
| text glow and reflection | baked once (above) | one draw each |
| video effects | per picture on the decoder thread, or as rectangles | above |
| `screenshader` `grayscale`, `negative`, `scanlines` | applied while the changed rows are copied to the screen | a few operations per changed pixel, nothing on a still screen |
| `fadeShader` blur behind menus | the frame read once, reduced, blurred, kept until the menus close | 5 to 15 ms once at 640x360 |
| `menuShader` | above | above |
| `crt`, region blurs, a theme's own GLSL; `pixelate` as a screen shader | not drawn, as Batocera's GL 2.1 renderer | none |

The [GL](backend-sdl-gl.md), [legacy GL](backend-gl-legacy.md) and
[Vulkan](backend-vulkan.md) backends give the software renderer's pixels for
the screen effects.

## Costs

Estimates for a DE10-Nano unless said otherwise. What a theme does not use
costs nothing.

| Extension | When | Cost |
|---|---|---|
| Batocera element | theme load | a box of about 250 bytes |
| Binding | cursor change | 1 to 10 us per bound property |
| Storyboard | while it runs | the area it redraws; a full-screen turning background 4 to 9 ms per frame at 640x360 |
| Text list row with a template | when it appears | about 12 M instructions with carbon's five elements, 10 to 15 ms |
| Text list glow | when a row appears | 5.9 M instructions for a 700x50 row of size 2 |
| Vertical marquee | per pixel step | 1 to 2 ms for a 600x200 box |
| Nine-patch pulse | per step | 0.5 to 1 ms for a 300x200 tile |
| Animated image | per picture | 2 to 5 ms at 320x240; memory: the file and about three pictures |
| Video extra | per system | about 1 KB and no media until selected |
| `{random}` extras | first time shown | the system's games walked once |
| Menu opening | 350 ms | the menu's area redrawn per frame, 10 to 20 ms at 640x360 |

## Deliberate differences

* **Screen shaders** apply to the final pixels of their region, including
  what is drawn above the element: they run while the frame is copied out.
* **Saturation** is applied before the vertex color.
* **Shapes for shaders**: a shadow's edges are hard, a border's corners
  square; with `minSize` the shapes follow the box; scanlines follow the
  rows before `ScreenRotate`.
* **Grid tiles**: the background zooms as ES's instead of sliding from the
  previous tile.
* **RetroPie themes** keep ES's menus, where Batocera gives every theme its
  layout and animations; a Batocera installation gets Batocera's behaviors.
* **The keyboard's keys** do not fade with it.
* **Lists of games** (`{random}`, `.m3u`) are read when a system is first
  selected, not all at the start.

## Batocera bugs fixed

* `glowSize` had no bound, and a negative one became four billion. It is at
  most 64 (`effects::MAX_GLOW_SIZE`), 16 times the largest value seen in a
  theme: a baked ring of size 900 would freeze the program for minutes.
* A storyboard with a disabled animation never ended.
* A bound color uniform went through a float and overflowed.
* Nine-patches swapped the top and left paddings, and the pulse mixed the
  center color from the mixed edge color.
* A grid label's scrolling depended on uninitialized memory; without
  `singleLineScroll` it wraps.
* A text list's opacity left its texts and selector image opaque; the
  extra color ignored the opacity.
* The vertical marquee subtracted the top padding twice, and its bottom
  fade was misplaced under a scaled parent.
* The area read for a frame's shader could pass the right and bottom edges
  of the screen.
* Every frame of a GIF used the first one's delay; `.apng` files did not
  animate.
* `.m3u` lists were always random; a playlist went on after another path
  was set; `{random}` images were all kept in memory.
* After a return to the system view, the first move had no old system to
  slide or fade out.
* A tile's image in `size` mode was sized twice from the width.
* Grid groups: a held direction drifted over partial rows, and the order of
  mixed numbers and texts was not consistent (all are texts unless all are
  numbers).

## Batocera quirks kept

* A template list's scrollbar is placed from the first row made, two above
  the visible ones. A later element that lacks `<itemTemplate>`, the extra
  colors, the glow's size or the scrollbar keeps the previous ones.
* Carbon sets its glow size to 1 on a PC only, so its lists have the
  default, 2, on a MiSTer.
* A vertical marquee whose box shows one line scrolls by the height of the
  whole wrapped text, so the line leaves the box and comes back.
* The far end of a reflection gets the opacity twice.
* `setAutoScroll` freezes an automatic text size.
* `autoScrollDelay` and `autoScrollSpeed` have no lower bound when a
  storyboard or a binding sets them.
* During `fade & slide` the new system's texts fade in without moving.
* A video that has not started is not compared with the old system's: the
  two cross-fade even when they are the same file.
* Animations and `.m3u` lists turn an image's fade-in off for good, and
  `#EXT-X-TARGETDURATION` is in milliseconds.

## Not drawn, and why

* **`crt` on a video**: it splits each row in two and masks by screen
  column, so pictures would have to be converted at the drawn size: 10 to
  20 ms each in a large box at 1080p, more than the decoder leaves.
* **`blur` on a video**: 3 to 5 ms per 320x240 picture and a second buffer,
  a sixth of the decoding itself, for a shader no theme we tried uses.
* **A theme's own GLSL files** need a GPU.
* Bindings on the default `gridtile`'s children, forced marquees of virtual
  folders, and the `<shader>` of a `:selected` tile image (the default
  one's applies).
* A `.m3u` entry that is itself an animation shows its first frame.

[^batocera-gui-component]: Batocera GuiComponent.cpp
[^batocera-components]: Batocera es-core/src/components
[^batocera-binding-manager]: Batocera BindingManager.cpp
[^batocera-storyboard]: Batocera es-core/src/anim (StoryboardAnimator)
[^bato43-renderers]: Batocera 43.1 es-core/src/renderers (setMatrix, drawRect, createTexture)
[^batocera43-texturedata]: Batocera 43.1 TextureData.cpp (initImageFromMemory, setMaxSize, isMaxSizeValid)
[^batocera43-imageio]: Batocera 43.1 ImageIO.cpp (loadFromMemoryRGBA32, adjustPictureSize)
[^batocera43-rating]: Batocera 43.1 RatingComponent.cpp (updateVertices, updateColors, applyTheme)
[^batocera43-helpstyle]: Batocera 43.1 HelpStyle.cpp and HelpComponent.cpp (iconMap, getIconTexture, glow)
[^batocera-image]: Batocera ImageComponent.cpp
[^carbon]: Batocera's carbon theme
[^batocera43-gridtile]: Batocera 43.1 GridTileComponent.cpp (resize, renderContent, setImage, GridTextProperties)
[^batocera43-textlist]: Batocera 43.1 TextListComponent.h (render, update, applyTheme, onCursorChanged, hitTest, updateCameraOffset, getRowHeight)
[^batocera43-scrollbar]: Batocera 43.1 ScrollbarComponent.cpp (fromTheme)
[^batocera-text]: Batocera TextComponent.cpp
[^batocera-ninepatch]: Batocera NinePatchComponent.cpp
[^batocera-playlists]: Batocera es-core/src/playlists (AnimatedGifPlaylist, M3uPlaylist)
[^batocera43-random]: Batocera 43.1 SystemRandomPlaylist.cpp
[^batocera-gridtile]: Batocera GridTileComponent.cpp
[^batocera43-imagegrid]: Batocera 43.1 ImageGridComponent.h (render, applyTheme, loadTile)
[^upstream-imagegrid]: Batocera ImageGridComponent.h (master)
[^upstream-list-grouping]: Batocera ListGrouping.h (master)
[^batocera-video]: Batocera VideoVlcComponent.cpp
[^batocera43-shaders]: Batocera 43.1 resources/shaders (shadow, scanlines, border, crt, blur)
[^batocera43-gles20]: Batocera 43.1 Renderer_GLES20.cpp (drawTriangleStrips: outputSize, inverted rendering)
[^batocera43-video]: Batocera 43.1 VideoComponent.cpp (applyTheme path, setPlaylist, setProperty, onVideoStarted)
[^batocera43-themedata]: Batocera 43.1 ThemeData.cpp (createExtraComponent, makeExtras)
[^batocera43-vlc]: Batocera 43.1 VideoVlcComponent.cpp (handleLooping, startVideo, onShow)
[^batocera43-systemview]: Batocera 43.1 SystemView.cpp (loadExtras, activateExtras, updateExtras)
[^batocera-theme-data]: Batocera ThemeData.cpp (ThemeMenu)
[^batocera-component-list]: Batocera ComponentList.cpp
[^batocera-button]: Batocera ButtonComponent.cpp
[^batocera-menu]: Batocera MenuComponent.cpp
[^batocera-guis]: Batocera es-app/src/guis (GuiGameScraper, GuiSaveState, GuiGameOptions...)
[^batocera-popups]: Batocera es-core/src/guis (GuiInfoPopup, GuiMsgBox...)
[^batocera-renderer]: Batocera Renderer.cpp (ScreenSettings::fullScreenMenus)
[^batocera-theme-installer]: Batocera GuiThemeInstaller.cpp (centerWindow)
[^batocera-text-edit]: Batocera TextEditComponent.cpp (BLINKTIME)
[^batocera-text-edit-popup]: Batocera GuiTextEditPopup.cpp (RESET)
[^batocera43-window]: Batocera 43.1 Window.cpp (setHelpPrompts)
[^batocera-font]: Batocera Font.cpp (menuScaling)
[^batocera-gles20]: Batocera Renderer_GLES20.cpp (postProcessShader)
[^batocera-shaders]: Batocera resources/shaders
