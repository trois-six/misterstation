---
type: Porting Notes
title: Base components, HelpStyle and Window
description: How ES's ImageComponent, NinePatchComponent, TextComponent, AnimatedImageComponent, BusyComponent, ButtonComponent, SwitchComponent, SliderComponent, HelpComponent, HelpStyle and the rendering half of Window map to MiSTerStation's Rust modules, with the quirks kept and the deviations.
tags: [porting, es-core, components, window, help, theme]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-09T10:00:00Z }
sources:
  - { id: es-image, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ImageComponent.cpp, title: ImageComponent.cpp }
  - { id: es-ninepatch, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/NinePatchComponent.cpp, title: NinePatchComponent.cpp }
  - { id: es-text, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/TextComponent.cpp, title: TextComponent.cpp }
  - { id: es-animated, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/AnimatedImageComponent.cpp, title: AnimatedImageComponent.cpp }
  - { id: es-busy, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/BusyComponent.cpp, title: BusyComponent.cpp }
  - { id: es-button, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ButtonComponent.cpp, title: ButtonComponent.cpp }
  - { id: es-switch, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/SwitchComponent.cpp, title: SwitchComponent.cpp }
  - { id: es-slider, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/SliderComponent.cpp, title: SliderComponent.cpp }
  - { id: es-help, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/HelpComponent.cpp, title: HelpComponent.cpp }
  - { id: es-grid, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ComponentGrid.cpp, title: ComponentGrid.cpp }
  - { id: es-help-style, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/HelpStyle.cpp, title: HelpStyle.cpp }
  - { id: es-window, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/Window.cpp, title: Window.cpp }
  - { id: es-texture-data, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/TextureData.cpp, title: TextureData.cpp }
  - { id: batocera-notifications, resource: /porting/batocera-notifications.md, title: Batocera notifications, busy popup, UI-thread queue and splash screens }
  - { id: batocera-theme-rendering, resource: /porting/batocera-theme-rendering.md, title: "Batocera theme dialect: rendering in the core components" }
---

# Base components, HelpStyle and Window: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md).
Every function of each ES file is ported in ES's order with ES's comments;
quirks are kept and marked `// ES quirk:` in the code. Vertex arrays and
text caches are rebuilt only where ES rebuilds them (property changes),
never per frame.

## Module mapping

| ES | Rust |
|---|---|
| `components/ImageComponent` | `core::components::image_component::ImageComponent` |
| `components/NinePatchComponent` | `core::components::nine_patch_component::NinePatchComponent` |
| `components/TextComponent` | `core::components::text_component::TextComponent` |
| `components/AnimatedImageComponent` (+ `AnimationFrame`, `AnimationDef`) | `core::components::animated_image_component` |
| `components/BusyComponent` | `core::components::busy_component::BusyComponent` |
| `components/ButtonComponent` | `core::components::button_component::ButtonComponent` (`PressedFunc = Rc<dyn Fn()>`) |
| `components/SwitchComponent` | `core::components::switch_component::SwitchComponent` |
| `components/SliderComponent` | `core::components::slider_component::SliderComponent` |
| `components/HelpComponent` | `core::components::help_component::HelpComponent` |
| `HelpStyle` | `core::help_style::HelpStyle` |
| `Window` (render/lifecycle half) | `core::window` + `core::window_impl` |

## Public API

Constructors follow ES's overloads (suffix `_ex` for the full form):

* `ImageComponent::new()` / `new_ex(force_load, dynamic)`; `set_image(path,
  tile)`, `set_image_data(&[u8], tile)` (ES `setImage(const char*, size_t,
  bool)`), `set_image_texture(Option<Rc<TextureResource>>)`,
  `set_image_async(path, tile)`, `set_default_image`, `set_resize[_v]`,
  `set_max_size[_v]`, `set_min_size[_v]`, `crop_left/top/right/bot`,
  `crop`, `uncrop`, `set_color_shift`, `set_color_shift_end`,
  `set_color_gradient_horizontal`, `set_flip_x/y`,
  `set_rotate_by_target_size`, `get_texture_size`, `has_image`,
  `get_texture`, `is_async_pending`[^es-image].
* `NinePatchComponent::new(path)` / `new_ex(path, edge, center)`;
  `fit_to(size, position, padding)`, `set_image_path`, `set_edge_color`,
  `set_center_color`, `get/set_corner_size` (`set_corner_size_v` truncates
  a `Vec2` like ES's inline overload)[^es-ninepatch].
* `TextComponent::new()` / `new_ex(text, font, color, align, pos, size,
  bgcolor)` / `with_text(text, font, color, align)`; `set_font`,
  `set_uppercase`, `set_text`, `set_color`, `set_horizontal_alignment`,
  `set_vertical_alignment`, `set_line_spacing`, `set_background_color`,
  `set_render_background`, `get_font`, `on_text_changed`[^es-text].
* `AnimatedImageComponent::new()`, `load(&AnimationDef)`, `reset()`.
* `BusyComponent::new()`, `reset()`.
* `ButtonComponent::new(text, help_text, Option<PressedFunc>)`;
  `set_pressed_func`, `set_enabled`, `set_text(text, help_text)`,
  `get_text`, `get_pressed_func`[^es-button].
* `SwitchComponent::new(state)`; `get_state`, `set_state`, trait
  `get_value`/`set_value` (`"true"`/`"false"`).
* `SliderComponent::new(min, max, increment, suffix)`; inherent
  `set_value(f32)` / `get_value() -> f32`, which hide the trait's string
  `getValue`/`setValue` exactly like ES's overloads hide the virtual ones.
* `HelpComponent::new()`, `clear_prompts`, `set_prompts`, `set_style`.
* `HelpStyle::new()`, `apply_theme(theme, view)`[^es-help-style].

## Theme extras

`ThemeData::makeExtras` creates `ImageComponent` / `TextComponent`
directly in ES. Here `image_component::register_theme_extra()` and
`text_component::register_theme_extra()` register the factories with
`theme_data::register_extra_factory`; `components::register_theme_extras()`
calls both, and `window::init()` calls it, so any startup that initialises
the window before loading themes (ES's order) is wired. Code that themes
without `window::init()` (tools, tests) calls
`components::register_theme_extras()` itself.

## Window

* **Renderer split**: ES's `Window::init` starts with `Renderer::init()`
  and `deinit` ends with `Renderer::deinit()`. The platform layer owns the
  display here: it calls `renderer::init(geometry, backend)` before
  `window::init()` (which logs `Renderer failed to initialize!` and returns
  false when no backend is installed) and `renderer::deinit()` after
  `window::deinit()`[^es-window].
* `init`: `resource_manager::reload_all()`, default fonts (small, medium,
  large), theme extras, background overlay `:/scroll_gradient.png` resized
  to the screen, then the top GUI's help prompts are refreshed.
* `input`: screensaver controls, wake-up, `cancelScreenSaver` on a press,
  `Debug` keyboard toggles (Ctrl-G `DebugGrid`, Ctrl-T `DebugText`, Ctrl-I
  `DebugImage`, left Ctrl through `input_manager::get_mod_state()`), then
  the top GUI.
* `update`: `normalizeNextUpdate`, average delta time over 500 ms windows,
  the `DrawFramerate` text (fps, frame time, font/texture memory), time
  since last input, top GUI, screensaver.
* `render`: bottom GUI, background overlay + top GUI when different, help
  prompts (unless rendered early), framerate text, screensaver start,
  screensaver render, info popup, sleep, then
  `TextureResource::next_bind_generation()`.
* `render_loading_screen(text, percent, opacity)` (ES defaults `-1.0, 255`),
  `render_help_prompts_early`, `set_help_prompts` (dedup / merge / sort in
  `merge_help_prompts`), `start_screen_saver`, `cancel_screen_saver`,
  `render_screen_saver`, sleep / wake with the `sleep`, `wake`,
  `screensaver-start`, `screensaver-stop` script events.
* `mHelp` and `mBackgroundOverlay`, created in ES's constructor, are
  created on first use.

### Batocera additions

Detailed in [the Batocera notifications notes](batocera-notifications.md)[^batocera-notifications]:

* `window::UiThread` (`ui_thread`, `post`, `post_for`,
  `display_notification_message`, `create_async_notification`) for other
  threads; `update` takes their work first, reading one atomic flag when
  there is none.
* Stacked toasts (`GuiInfoPopup::new_notification`) and progress cards
  (`AsyncNotificationComponent`), updated after the screensaver and drawn
  before it, holding the power saver only while they animate.
* `render_loading_screen` becomes Batocera's splash (`core::splash`) when
  the theme set has a `splash.xml` or `AlternateSplashScreen` is set, and
  stays ES's otherwise; the launch splash (`set_custom_splash_screen`,
  `render_splash_screen`, `close_splash_screen`); `reboot_required`.

Theme additions, detailed in [the theme rendering notes](batocera-theme-rendering.md)[^batocera-theme-rendering]:

* The menu background (`renderMenuBackgroundShader` /
  `resetMenuBackgroundShader`): while the stack has more than one GUI
  and the menu theme has a `fadeShader` the software renderer runs, a
  `MenuBackgroundShader` processes the frame on display once and draws
  it instead of the bottom GUI. It is dropped when the stack is back to
  one GUI, when the menu theme changes (the `Rc<MenuTheme>` it was made
  for is kept and compared), and in `deinit`. Batocera resets it on
  every `pushGui` / `removeGui`, reading back the frame it is drawing;
  here the frame read back is the one on display, which already shows
  the previous menu, so it is kept across pushes and removals.
  RetroPie themes have no menu theme: one lookup per frame with a menu
  open, ES's rendering.
* `on_theme_changed(theme)` (`Window::onThemeChanged`): the `screen`
  view's extras of a Batocera theme (none otherwise), sorted by z-index,
  updated after the top GUI, drawn after the screensaver call when the
  screensaver is not running, told of screensaver start / stop and
  hidden by `deinit`; the background overlay takes the menu theme's
  `fadePath` (`:/scroll_gradient.png` by default, ES's); the processed
  menu background is dropped. The view controller calls it when the UI
  theme changes.

## Deliberate differences

| Item | ES | Rust | Why |
|---|---|---|---|
| `ButtonComponent::render` | `mTextCache->setColor` every frame | only when the color changed | same output, no per-frame vertex loop |
| `NinePatchComponent` vertices | `new Vertex[54]` per rebuild | inline array | no allocation |
| `TextComponent` derived classes | virtual `onTextChanged` | `set_text_provider` hook run first by `on_text_changed` | lets `DateTimeComponent` keep its override |
| `Window::renderLoadingScreen` (ES's own screen, `SplashState::Es`) | makes an `ImageComponent` of `:/splash.svg` at each call (read, parsed and rasterized again: its weak texture expires) and draws and swaps the whole screen, every 10 ms while the systems load | the logo kept for the loading sequence (made again for another screen size, `EsLoadingScreen`), and a screen identical to the last one drawn (same text, percent, opacity and size) not drawn again | same pixels; the systems' loading asks every 10 ms and the screen changes once per system: the UI core spent about 70 % of its time on an unchanged picture (20-25 ms per call at 640x360, about 50 ms at 720p on the DE10-Nano, estimated), competing with the single loader worker for the L2 and the memory. Batocera's themed splash is still drawn at each call (every 50 ms on Batocera), its images may load asynchronously |
| `Window::setHelpPrompts` (`HelpComponent::show`) | `clearPrompts`, `setStyle` and `setPrompts`: a new grid, a new image and text per prompt, at every move of a list or of the carousel | the same calls, unless the bar would be the one shown: the same merged prompts, an equal style (the same font object, colors, places, glow and icons) and the same `ShowHelpPrompts` setting, language and direction; a direct call of the three (or a new layout) lays it out again | same picture; a carousel step on the DE10-Nano laid it out in 12 to 30 ms and some 3,700 allocations (carbon-batocera, art-book-next), the largest part of the step's update. `perf-stats` builds: `MISTERSTATION_PERF_OFF=help` lays it out every time |
| `Window::setHelpPrompts` (`HelpComponent::show`) | `clearPrompts`, `setStyle` and `setPrompts`: a new grid, a new image and text per prompt, at every move of a list or of the carousel | the same calls, unless the bar would be the one shown: the same merged prompts, an equal style (the same font object, colors, places, glow and icons) and the same `ShowHelpPrompts` setting, language and direction; a direct call of the three (or a new layout) lays it out again | same picture; a carousel step on the DE10-Nano laid it out in 12 to 30 ms and some 3,700 allocations (carbon-batocera, art-book-next), the largest part of the step's update. |
| Per-frame settings reads (`DebugImage` in `ImageComponent::render`, `DebugText` in `TextComponent::render`, `DebugGrid` in `ComponentGrid::render`, `DrawFramerate`, `ScreenSaverTime` and `SystemSleepTime` in `Window::render`) | a `std::map` lookup each | the same calls, answered by the settings' per-thread lookup cache (see the [core utilities notes](core-utils.md), "Performance: the lookup cache") | same values; 85 instructions per read instead of 540: the settings went from 12 % to 2 % of an idle iteration of the system view (10,971 to 1,670 instructions) |

## ES bugs fixed

| ES | Symptom | Fix |
|---|---|---|
| `SliderComponent::input` (`SliderComponent.cpp:22-43`) | returns `true` for left/right **releases** too; a hat release "is" every direction of the hat (`InputConfig::isMappedTo`), so a d-pad hat release on a slider row never reached `ComponentList`, which kept scrolling to the end of the menu (and the power saver stayed off)[^es-slider] | return `input.value != 0`, after the repeat state is reset |
| `SliderComponent::onValueChanged` (`SliderComponent.cpp:134`) | the knob is placed at `(mValue + mMin) / mMax` of the line: with a minimum above 0 (video screensaver swap 10-1000 s, omxplayer font size 1-64, slideshow 1-60 s) it never reaches the far left and goes past the end of the line at the maximum[^es-slider] | `(value - min) / (max - min)`, as the constructor documents (minimum far left, maximum far right); sliders starting at 0 are unchanged |
| `NinePatchComponent::updateColors` (`NinePatchComponent.cpp:31-32`) | `for(int i = 6*4; i < 6; ++i)` never runs, so the center slice keeps the edge color: `setCenterColor`, and the gridtile `backgroundCenterColor` documented in THEMES.md, do nothing[^es-ninepatch] | color the 6 vertices of the center (5th) slice with the center color; nine-patches whose two colors are equal (every ES GUI) are unchanged |
| `NinePatchComponent::updateColors` without vertices, `HelpComponent::setOpacity` without grid, `HelpComponent::updateGrid` without font | null dereferences (crash) | no-ops (a log for the missing font); the visible result is the same as the normal path |
| `Window::renderLoadingScreen` before `init` | `std::out_of_range` from `mDefaultFonts.at(1)` (crash) | logs and skips the text |
| `TextComponent(window)` | `mColorOpacity` / `mBgColorOpacity` uninitialized (undefined behavior) | `0xFF` / `0x00`, the alphas of the initial colors, so `setOpacity` before any `setColor` keeps the text visible[^es-text] |
| `AnimationFrame::path` | a `const char*` that may be `NULL` (undefined behavior) | `&'static str` |
| `ImageComponent::resize` through `TextureResource::rasterizeAt` | a tiled image with no target rasterized at 0x0, which zeroed the source size of its shared texture and stopped later resizes | a 0x0 raster keeps the source size (the overwrite itself is a quirk kept, below) |

## ES quirks kept

* `ImageComponent::applyTheme` passes `properties ^ SIZE` to the base:
  without `SIZE` in `properties`, `SIZE` is turned *on* for the base
  `<size>`[^es-image].
* `rasterizeAt` overwrites the source size of shared (cached) textures,
  so a second component using the same PNG sizes itself from the first
  one's rendered size. Themes rely on it: pixel-metadata's game lists draw
  their `background` extra (no `<size>`) full screen, the size of the
  view's built-in background showing the same file. Fixed from 2026-11-05
  to 2026-11-08, until the theme sweep found that difference (see the
  [core resources notes](core-resources.md)); with Batocera's
  rendering (Batocera themes) the file's size is kept, as Batocera's
  images size themselves from `getPhysicalSize`.
* Textures created with `initFromPixels` have no source size
  (`TextureData::initFromRGBA` doesn't set it), so an `ImageComponent`
  never sizes itself from them[^es-texture-data].
* Crop setters don't rebuild the vertices; a `setMinSize` crop stays after
  switching back to `setResize`.
* `ImageComponent::setOpacity` doesn't propagate to children.
* `TextComponent::onTextChanged` builds the cache with the component
  opacity as alpha, not the color's alpha[^es-text].
* `AnimatedImageComponent::update` subtracts the duration of the frame it
  switches *to*; `render` uses `getTransform() * trans` (swapped operands),
  ignores visibility and children; `update` doesn't call the base[^es-animated].
* `SwitchComponent` always starts with `:/off.svg`, whatever the initial
  state[^es-switch].
* `Window::setHelpPrompts` sorts with `aVal > bVal` (the reverse of its
  comment: select, start, r, l, y, x, b, a, left/right, up/down, dpad),
  unknown buttons rank 0; a dpad prompt whose action matches a non-dpad
  prompt turns that prompt into `up/down/left/right`, while up/down and
  left/right with the same action are not merged. libstdc++'s `std::sort`
  is an insertion sort (stable) for the few prompts of a screen; the Rust
  sort is stable too[^es-window].
* `renderLoadingScreen` uses integer halves of the screen width.

## Follow-ups

None open.

## Verification

Characterization tests cover: image resize / maxSize / minSize / crop /
flip / tile vertex and texture coordinates, colors, gradient, opacity and
fade-in, render geometry and `DebugImage`, theming and the extras factory;
text autosize, wrapping, abbreviation, uppercase, alignment offsets,
`DebugText`, opacity and theming; nine-patch layout through the button;
button, switch and slider input; animation frame timing; busy and help
grid layout; help-prompt merge/sort; window input routing, sleep, wake,
screensaver, debug toggles, update timing, render layering and the loading
screen layout. `cargo build`, `cargo build --no-default-features`,
`cargo test`, `cargo clippy --all-targets -- -D warnings` and the ARMv7
`cargo zigbuild` pass.

[^es-image]: ImageComponent.cpp
[^es-ninepatch]: NinePatchComponent.cpp
[^es-text]: TextComponent.cpp
[^es-animated]: AnimatedImageComponent.cpp
[^es-button]: ButtonComponent.cpp
[^es-switch]: SwitchComponent.cpp
[^es-slider]: SliderComponent.cpp
[^es-grid]: ComponentGrid.cpp
[^es-help-style]: HelpStyle.cpp
[^es-window]: Window.cpp
[^es-texture-data]: TextureData.cpp
[^batocera-notifications]: Batocera notifications, busy popup, UI-thread queue and splash screens
[^batocera-theme-rendering]: Batocera theme dialect: rendering in the core components
