---
type: Porting Notes
title: "Batocera theme dialect: rendering in the core components"
description: "How the core components render the batocera theme dialect's parsed data: shared component properties, new element types, bindings, storyboards, item templates and the shader effects re-placed for a CPU without a GPU (baked image effects, present-pass screen effects, a menu blur computed once), with their costs."
tags: [porting, batocera, theme, components, renderer, effects, storyboards, bindings]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-05T20:37:00Z }
sources:
  - { id: theme-format, resource: /research/batocera/theme-format.md, title: "Batocera theme format extensions: specification against RetroPie ES" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: theme-parsing, resource: /porting/batocera-theme.md, title: "Batocera theme dialect: parsing and parsed-data API" }
  - { id: batocera-gui-component, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/GuiComponent.cpp, title: Batocera GuiComponent.cpp }
  - { id: batocera-binding-manager, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/BindingManager.cpp, title: Batocera BindingManager.cpp }
  - { id: batocera-storyboard, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/anim, title: "Batocera es-core/src/anim (StoryboardAnimator)" }
  - { id: batocera-components, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/components, title: "Batocera es-core/src/components" }
  - { id: batocera-shaders, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/resources/shaders, title: Batocera resources/shaders }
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
| `src/core/renderer/effects.rs` | screen effects, image bake kernels, text glow, blur, `MenuBackgroundShader` |
| `src/core/renderer/mod.rs`, `software.rs` | `push_screen_effect`, `capture_frame`, `record_offscreen`, `software::rasterize`, the effect-aware present |
| `src/core/backend/fbdev.rs` | `Blitter::set_screen_effects`: effects folded into the framebuffer copy |
| `src/core/resources/texture_resource.rs` | `TextureResource::baked`: cached baked variants counted in `MaxVRAM` |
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
| `image` | `minSize reflexion reflexionOnFrame horizontalAlignment verticalAlignment roundCorners saturation flipX flipY autoFade linearSmooth <shader>` | effects baked (below); `saturation` keeps values above 1; bound `path` set by bindings |
| `text`, `datetime`, `clock`, `batteryText` | `glowColor glowSize glowOffset verticalAlignment multiLine padding emptyTextDefaults` | glow baked (below) |
| `ninepatch` | `color centerColor edgeColor cornerSize` | |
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

## Item templates

`theme_ext::instantiate_template(theme, template, size)` builds a
`container` holding the template's elements. `ImageGridComponent` creates
one instance per tile when a `batocera` theme's `imagegrid` has an
`<itemTemplate>`, re-binds an instance only when its tile shows another
entry (`set_item_template_binder`: the view binds the entry), plays
`activate` / `deactivate` on selection changes, and draws the instances
instead of the tiles (selected last). Text lists and carousels live in the
application layer (other modules).

## Effects without a GPU

Batocera's effects are GLSL files[^batocera-shaders] run on every draw or
frame; here:

| Batocera (GL, per draw or frame) | MiSTerStation | Cost |
|---|---|---|
| image `saturation`, `<shader>` `grayscale` / `negative` / `shadow`, `roundCorners` | baked once into a texture variant (`TextureResource::baked`): keyed by texture, size and effects, shared, counted in `MaxVRAM`; reduced to about the display size when the source is twice as large or more | bake: one pass over the (reduced) image, about 3 to 8 ms once for a 600x800 source on the A9; draw: a plain image draw |
| image `reflexion` | one more quad with a vertex alpha gradient, like Batocera | one image draw when dirty |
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

## Deviations

* `screenshader` effects apply to the final pixels of their region,
  including what is drawn above the element (Batocera post-processes what
  was drawn before it).
* Saturation is applied to the texture before the vertex color (Batocera
  applies it to the modulated color); grayscale `colorize` multiplies the
  baked texture.
* Kawase blurs are approximated by a reduced-resolution triple box blur of
  similar radius.
* `linearSmooth` is stored; the software renderer magnifies with nearest
  sampling as for every ES texture.
* Battery icons have no bundled defaults; plane mode is never reported.

## Deferred

* Text `reflexion`, `extraTextColor`, `autoScroll` / `singleLineScroll`
  marquee; image `.gif` / `.apng` / `.m3u` playlists and `shared`; video
  `roundCorners`, `saturation` and `<shader>` (they would need a
  per-frame bake of video frames on the software renderer), `minSize`
  and `linearSmooth` (the start `effect` is done, see the video notes);
  nine-patch `animateColor`.
* The 30 Hz cap for infinite storyboards proposed by the specification.
* `menuShader` on menu frames (a blurred area behind each menu frame and
  popup): `MenuComponent` draws its frame without it.
* Screen effects and the frame read-back on the legacy GL (1.4 / GLES 1)
  and Vulkan backends (they ignore `set_screen_effects` and
  `capture_frame`). The GL 2.1 / GLES 2.0 backend renders both with the
  software renderer's results (see the
  [SDL / OpenGL notes](/porting/backend-sdl-gl.md), "Theme shaders"); like
  the software renderer, it does not run `crt`, `pixelate`, region blurs
  or theme GLSL files.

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
(`image_grid_component`).

[^theme-format]: Batocera theme format extensions: specification against RetroPie ES
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^theme-parsing]: Batocera theme dialect: parsing and parsed-data API
[^batocera-gui-component]: Batocera GuiComponent.cpp
[^batocera-binding-manager]: Batocera BindingManager.cpp
[^batocera-storyboard]: Batocera es-core/src/anim (StoryboardAnimator)
[^batocera-components]: Batocera es-core/src/components
[^batocera-shaders]: Batocera resources/shaders
