---
type: Porting Notes
title: "Batocera theme dialect: rendering in the core components"
description: "How the core components render the batocera theme dialect's parsed data: shared component properties, new element types, bindings, storyboards (infinite ones at 30 Hz), item templates, text marquees, reflections and extra colors, nine-patch color pulses, animated and m3u image playlists, unshared textures, the grid tile's sub-elements, video picture effects and the shader effects re-placed for a CPU without a GPU (baked image effects, present-pass screen effects, a menu blur computed once), with their costs."
tags: [porting, batocera, theme, components, renderer, effects, storyboards, bindings, playlists, grid]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-06T10:48:48Z }
sources:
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
  - { id: carbon, resource: https://github.com/fabricecaruso/es-theme-carbon/tree/b921e1734d88d6bc7b9e8cb97dd8f8b91ba2058a, title: "Batocera's carbon theme" }
---

# Batocera theme dialect: rendering in the core components

The `batocera` theme dialect is parsed by `core::theme_data`
([parsing notes](/porting/batocera-theme.md))[^theme-parsing]. This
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
* Test `retropie_themes_create_no_batocera_state`; the reference runs
  (`tests/es_reference*`) and `scripts/compare-screens.sh` baselines are
  unchanged.

## Files

| File | Content |
|---|---|
| `src/core/components/theme_ext.rs` | `ThemeExt` (Batocera's `GuiComponent` members), the `Themed` trait (`getProperty` / `setProperty` / element application), the type registry, shared properties, themed children, bindings (`update_bindings`, `BoundComponents`, `WithGlobals`), storyboard control, `instantiate_template` |
| `src/core/components/storyboard_animator.rs` | `StoryboardAnimator` / `StoryAnimation` |
| `src/core/components/system_status.rs` | battery (`/sys/class/power_supply`) and network (`/proc/net/route`) state, cached 10 s |
| `container_component.rs`, `stack_panel_component.rs`, `rectangle_component.rs`, `clock_component.rs`, `battery_text_component.rs`, `battery_icon_component.rs`, `network_icon_component.rs`, `screen_shader_component.rs` | the new element types |
| `image_component.rs`, `text_component.rs`, `nine_patch_component.rs`, `date_time_component.rs`, `web_image_component.rs` | Batocera's properties of the existing types |
| `image_grid_component.rs` | `<itemTemplate>` instances replacing the tiles |
| `src/core/renderer/effects.rs` | screen effects, image bake kernels, text glow, blur, `MenuBackgroundShader`, `PictureEffects` (video pictures) |
| `src/core/resources/font.rs` | `build_text_cache_ex` / `TextCache::set_colors`: the glyphs of `extraTextColor` |
| `video_component.rs`, `video_vlc_component.rs`, `src/core/video/decoder.rs`, `ffmpeg.rs` | video `roundCorners` / `saturation` applied to the pictures |
| `src/core/renderer/mod.rs`, `software.rs` | `push_screen_effect`, `capture_frame`, `record_offscreen`, `software::rasterize`, the effect-aware present |
| `src/core/backend/fbdev.rs` | `Blitter::set_screen_effects`: effects folded into the framebuffer copy |
| `src/core/resources/texture_resource.rs` | `TextureResource::baked`: cached baked variants counted in `MaxVRAM`; share ids (`shared`); animation frames (`set_frame_pixels`) and their memory |
| `src/core/resources/animated_image.rs` | `.gif` / `.apng` animations decoded frame by frame (`gif` and `png` crates) |
| `src/core/components/image_playlist.rs` | `M3uPlaylist`, the playlist state of an image |
| `src/core/components/grid_tile_component/batocera.rs` | the grid tile's `gridtile.*` sub-elements |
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
| `text`, `datetime`, `clock`, `batteryText` | `glowColor glowSize glowOffset verticalAlignment multiLine padding emptyTextDefaults extraTextColor reflexion reflexionOnFrame autoScroll singleLineScroll autoScrollDelay autoScrollSpeed` | glow and reflection baked, marquee (below) |
| `ninepatch` | `color centerColor edgeColor cornerSize animateColor animateColorTime` | color pulse at 30 Hz (below) |
| `video` | `roundCorners saturation` (and the properties of the [video notes](/porting/batocera-screensaver-video.md)) | applied to each picture by the player (below) |
| `container` | children, `clipChildren` | |
| `stackpanel` | `orientation reverse separator` | layout on theme, size and binding changes only |
| `rectangle` | `color borderColor borderSize roundCorners` | spans built once per size/style; opacity does not modulate the fill (Batocera quirk) |
| `clock` | `ClockMode12`, `DrawClock` | text changes once a minute; the loop is woken at the next minute (`power_saver::wake_in`), no timer |
| `batteryText`, `batteryIcon` | `incharge full at75 at50 at25 empty`, `ShowBattery` | Batocera's default battery icons are not bundled |
| `networkIcon` | `networkIcon planemodeIcon path`, `ShowNetworkIndicator` | connected = a default route |
| `screenshader` | `path` + uniforms | pointwise bundled shaders only |
| `webimage` | `path` (URL) | `WebImageComponent` |
| `imagegrid` | `<itemTemplate>` | one pooled instance per tile, bound by the view's binder |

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
`batteryLevel`, `network`; `cheevos`, `ip`, `netplay` are empty at this
layer) and `settings` (the environment's lookup), after the view's source.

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
most 30 times per second (`INFINITE_PERIOD_MS`, 33 ms; Batocera at every
frame): the time of the frames in between is accumulated and played at
once, and those frames leave the display list unchanged, so the software
renderer draws nothing for them. The first update (the initial values) is
not delayed, so nothing flashes at its theme value. Storyboards that end
are not capped.

## Item templates

`theme_ext::instantiate_template(theme, template, size)` builds a
`container` holding the template's elements. `ImageGridComponent` creates
one instance per tile when a `batocera` theme's `imagegrid` has an
`<itemTemplate>`, re-binds an instance only when its tile shows another
entry (`set_item_template_binder`: the view binds the entry), plays
`activate` / `deactivate` on selection changes, and draws the instances
instead of the tiles (selected last). Text lists and carousels live in the
application layer (other modules).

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
    over.
  * The text is clipped to its box while a marquee is set (unrotated).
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
back. `update` recolors the 54 vertices at most every 33 ms (30 Hz;
Batocera recolors them in every `render`) and asks the main loop for the
next step. Carbon pulses the selected grid tile's background this way
(`gridtile.background:selected`, owned by the grid tile's port);
`NinePatchComponent::set_animate_color` / `set_animate_timing` are what it
calls. An `animateColorTime` of 0 stops the pulse.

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
  Setting the same file again keeps the running animation.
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

## Effects without a GPU

Batocera's effects are GLSL files[^batocera-shaders] run on every draw or
frame; here:

| Batocera (GL, per draw or frame) | MiSTerStation | Cost |
|---|---|---|
| image `saturation`, `<shader>` `grayscale` / `negative` / `shadow`, `roundCorners` | baked once into a texture variant (`TextureResource::baked`): keyed by texture, size and effects, shared, counted in `MaxVRAM`; reduced to about the display size when the source is twice as large or more | bake: one pass over the (reduced) image, about 3 to 8 ms once for a 600x800 source on the A9; draw: a plain image draw |
| image `reflexion` | one more quad with a vertex alpha gradient, like Batocera | one image draw when dirty |
| text `reflexion` (every glyph redrawn with gradient colors) | the text's coverage baked once into an alpha texture, one mirrored quad with the gradient in its vertex colors | `w x h` bytes per text; one quad per draw |
| video `saturation`, `roundCorners` (shader uniforms, stencil) | applied to each picture where the player converts it | FFmpeg: on the decoder thread, about 1 ms per 320x240 picture for the saturation, a few thousand pixels for the corners; nothing on the UI thread |
| `vscrolleffect` (top and bottom 4 px of a vertical marquee fading) | not drawn: the marquee is clipped to its box | 0 |
| text glow (1 + 8 x size redraws per frame) | the text rasterized once offscreen (`record_offscreen` + `software::rasterize`), the ring of copies composited into one alpha layer (`1 - prod(1 - a c)`, exact up to rounding) | `(w + 4g)(h + 4g)` bytes; one draw instead of 8g + 1; rebuilt on text, style or opacity change |
| `screenshader` `grayscale` / `negative` / `scanlines` (copy + pass + texture per frame) | recorded per frame (`push_screen_effect`), applied while the dirty rows are copied to the framebuffer (`Blitter`), or to a copy of the dirty area for other surfaces | a few operations per changed pixel; 0 on a static screen; the shadow frame stays clean |
| `fadeShader` blur behind menus (kawase 5/9 passes at full size) | `MenuBackgroundShader`: the frozen frame read back once (`capture_frame`), reduced 2x (360 lines) or 4x (720 lines), three box passes each way, bilinear upsample, cached until the stack is back to one GUI | 360p: about 5 to 15 ms once, 0.9 MB while a menu is open; 0 per frame |
| `crt`, `pixelate`, region `blur`, custom GLSL | not rendered by the software renderer (like Batocera's GL 2.1 renderer) | 0 |

Scanline rows follow GL's row parity (rows counted from the bottom).

## Costs (estimates, DE10-Nano)

| Extension | Theme load | Per cursor change | Per frame |
|---|---|---|---|
| Shared properties, new types | a `ThemeExt` box per Batocera element (about 250 bytes) | 0 | one transform translation when offset or scale origin is set |
| Bindings | binding list copied per component | 1 to 10 us per bound property, bound components only | 0 |
| Storyboards | `Rc` shared with the theme | start animators | only while running: the animated properties and the area they redraw |
| Item templates | one instance per tile | re-bind instances whose entry changed | 0 unless the content changes |
| Baked effects | 0 | bake on first draw of a new image | 0 |
| Screen effects | 0 | 0 | 0 static; a few ops per dirty pixel |
| Clock, battery, network | 0 | 0 | text once a minute; `/sys`, `/proc` reads at most every 10 s while frames run |
| Text marquee | 0 | the marquee restarts | horizontal: a few float operations, a second text draw while the copy shows, the box's rows redrawn at each pixel step (a 300x30 box: about 0.1 ms); vertical: one pixel step every `autoScrollSpeed` ms (default 150), the box redrawn (a 600x200 box: 1 to 2 ms per step, about 1 % of a core); no allocation |
| Text reflection | 0 | bake on a new text: one offscreen rasterization of the glyphs (a 400x40 title: about 0.3 ms, 16 KB) | one quad, blended over `w x maxY` pixels when dirty |
| `extraTextColor` | 0 | one byte per glyph when the cache is built | 0 (recolored on color or opacity changes only) |
| Nine-patch pulse | 0 | 0 | 54 vertex colors 30 times per second, the nine-patch's area redrawn (a 300x200 tile: 0.5 to 1 ms per step, 2 to 3 % of a core) |
| Infinite storyboards | 0 | 0 | at most 30 updates per second: half the rasterization of a 60 Hz loop (a full-screen rotating background at 360p: 4 to 9 ms per drawn frame) |
| Video pictures | 0 | 0 | see above; 0 for videos without them |
| Animated images | the file read, the first frame decoded (a 320x240 GIF: about 2 to 5 ms) | 0 | per frame change: one frame decoded and composited (320x240: 2 to 5 ms), the texture updated (`w x h` pixels), the image's area redrawn; memory: the file, the canvas and the frame buffer (about `2 x w x h x 4` bytes) plus the texture, counted in `MaxVRAM`; 0 while not drawn |
| `.m3u` playlists | the list read and its images `stat`ed once | 0 | one texture switch per delay (10 s by default), a load the first time each image shows; 0 while not drawn |
| `shared` false | 0 | 0 | one more texture of the file |
| Grid tile parts | a component per themed part and tile | layout of the changed tiles, setters only on changed values | the parts drawn; labels with glow rasterized once per text |

## Deviations

* `screenshader` effects apply to the final pixels of their region,
  including what is drawn above the element (Batocera post-processes what
  was drawn before it). Every backend gives the software renderer's
  pixels for them and for the frame read-back: GL 2.1 / GLES 2.0 with
  fragment shaders (see the [SDL / OpenGL notes](/porting/backend-sdl-gl.md),
  "Theme shaders"), legacy GL 1.4 / GLES 1 with a CPU pass over a
  read-back (see the [legacy GL notes](/porting/backend-gl-legacy.md),
  "Theme shaders"), Vulkan with a copy and a fragment pass (see the
  [Vulkan notes](/porting/backend-vulkan.md), "Theme shaders"). Only the
  pointwise bundled shaders are rendered, on every backend: `crt`,
  `pixelate`, region blurs and theme GLSL files are not.
* Saturation is applied to the texture before the vertex color (Batocera
  applies it to the modulated color); grayscale `colorize` multiplies the
  baked texture.
* Kawase blurs are approximated by a reduced-resolution triple box blur of
  similar radius.
* `linearSmooth` is stored; the software renderer magnifies with nearest
  sampling as for every ES texture.
* Battery icons have no bundled defaults; plane mode is never reported.
* A vertical marquee is clipped to its box without the 4 px fades of
  Batocera's `vscrolleffect` shader (a per-row alpha would need a renderer
  change; 4 px).
* Batocera clips every text extra to its box; here only texts with a
  marquee are clipped.
* Animated images: one texture updated in place (Batocera: a texture per
  frame, each decoded from the whole file); `MaxVRAM` reductions don't
  apply to their frames.
* Grid tiles: the background slides from the previous tile and fades in
  with Batocera; here it zooms as ES's, its colors and corner size mixed
  (C18, C19); the label's font size follows ES's rule (C2).
* Infinite storyboards and nine-patch pulses advance at 30 Hz.
* A video's saturation applies to the picture before the vertex color
  (as for images).

## Batocera bugs fixed and quirks kept

* Bug fixed: Batocera draws the `extraTextColor` segments without the
  component opacity (they stayed opaque while the text faded); they fade
  with the text.
* Bug fixed: Batocera's vertical marquee limit subtracts the top padding
  twice (`mPadding.y() - mPadding.y()`); top and bottom here.
* Bug fixed: Batocera's nine-patch `updateColors` mixes the center color
  from the already mixed edge color; both are mixed with `animateColor`
  (what Batocera's `render` shows).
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
* Bug fixed: a grid tile image in `size` mode without `gridtile.image`
  was sized from the area's width twice.
* Quirk kept: animations and `.m3u` lists turn the image's fade-in off for
  good (`setAllowFading(false)`); the `.m3u` delay is in milliseconds
  (`#EXT-X-TARGETDURATION` is seconds in HLS); animations loop forever.

## Deferred

* Video `<shader>` (a per-frame bake of video frames on the software
  renderer), `minSize` and `linearSmooth` (the start `effect`,
  `roundCorners` and `saturation` are done, see the video notes).
* Grid tiles: the per-tile video (`gridtile.video`, the grid's
  `showVideoAtDelay`) and the `:videoplaying` variants (the video
  components are another work package); bindings of the default
  gridtile's themed children; forced marquees of virtual folders
  (`logoBackgroundImage`); `gridtile.image` shaders of the `:selected`
  variant (the default element's `<shader>` applies).
* `.m3u` items that are themselves animations show their first frame.
* `menuShader` on menu frames (a blurred area behind each menu frame and
  popup): `MenuComponent` draws its frame without it. Batocera blurs what
  is drawn under the frame at that moment (only the bottom GUI or the
  `fadeShader` background, and the fade overlay: Batocera draws only the
  bottom and top GUIs). The software renderer cannot read the frame being
  drawn, and the frame on display differs from it (it shows the parent
  menu under a submenu, and the fade overlay is missing under the first
  menu), so neither the present-pass effects nor `capture_frame` give the
  right pixels. It needs a renderer function rasterizing the current
  display list into a rectangle (one full-screen rasterization at the
  first draw of each menu frame, then a cached blurred crop, as
  `MenuBackgroundShader` does) or, with a `fadeShader`, a blur of the
  cached `MenuBackgroundShader` frame under the overlay color. Carbon's
  default `menuShader` is its own GLSL file (`gaussianblur.glsl`), not
  rendered by the software renderer anyway[^carbon].

## Integration (other modules)

Views: done in the [integration pass](/porting/batocera-integration.md) (bound extras in every game list and
the system view, extras shown and hidden with the selected system,
item template binder, the UI theme given to the window and the menus).
The list below is kept as written.

* Window (done): `window_impl` keeps the `MenuBackgroundShader`, renders
  it before the GUIs above the bottom one while the stack has more than
  one GUI and the menu theme has a rendered `fadeShader`, skips the
  bottom GUI while it is active, and drops it when the stack is back to
  one GUI, the menu theme changes or the window is deinitialized (see
  [the window notes](/porting/core-components-base.md)). It is not reset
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
  GUI stack, so their `screenshader`s cover everything. The view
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
(`image_grid_component`).

Checked with Batocera's carbon[^carbon] (the harness's
`large-startup-batocera` checkout): it uses `extraTextColor` (game names),
`singleLineScroll` and `autoScroll` set by `activate` / `deactivate`
storyboards, `autoScrollDelay`, the nine-patch pulse of the selected grid
tile, infinite storyboards and a `menuShader`. Its `grid`, `Tiles` and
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
