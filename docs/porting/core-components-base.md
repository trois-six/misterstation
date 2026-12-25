---
type: Porting Notes
title: Base components, HelpStyle and Window
description: "The components every screen is made of (images, texts, buttons, switches, sliders, help bar) and the window that draws them."
tags: [porting, es-core, components, window, help, theme]
status: draft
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
---

# Base components and Window

The components every screen is made of, and `Window`, which draws them.
Positions, colors and texts are computed where ES computes them, when a
property changes, never at each frame.

| ES | Rust (`core::`) |
|---|---|
| `ImageComponent` | `components::image_component` |
| `NinePatchComponent` | `components::nine_patch_component` |
| `TextComponent` | `components::text_component` |
| `AnimatedImageComponent` | `components::animated_image_component` |
| `BusyComponent` | `components::busy_component` |
| `ButtonComponent` | `components::button_component` |
| `SwitchComponent` | `components::switch_component` |
| `SliderComponent` | `components::slider_component` |
| `HelpComponent` | `components::help_component` |
| `HelpStyle`[^es-help-style] | `help_style` |
| `Window`[^es-window] | `window`, `window_impl` |

Methods have ES's names in snake case. A constructor with a suffix `_ex`
takes all of ES's arguments; `set_resize_v` and the like take a vector.

# Window

* **The display belongs to the platform layer**: it starts the renderer
  before `window::init` and stops it after `window::deinit`, where ES's
  `Window` does both.
* `init` loads the resources again, the default fonts and the background
  shown under menus, and registers the components themes can create.
* `input` handles the screensaver and the debug keys (Ctrl-G, Ctrl-T, Ctrl-I),
  then gives the input to the top screen.
* `render` draws the bottom screen, the dimmed background and the top one,
  the help bar, the frame rate, the notifications, the screensaver.
* `renderLoadingScreen` draws ES's logo, or Batocera's splash when the theme
  has a `splash.xml` or `AlternateSplashScreen` is set.

Batocera adds notifications, progress cards and work posted by other threads
([notifications](batocera-notifications.md)). Its themes also give `Window`:

* **A menu background** (`fadeShader`): the picture on display is processed
  once when a menu opens and kept while menus are open. Batocera does it
  again for each menu.
* **Extras of the `screen` view**, drawn above everything except the
  screensaver. See [theme rendering](batocera-theme-rendering.md).

# Deliberate differences

| Item | ES | Here, and why |
|---|---|---|
| ES's loading screen | loads its logo again and draws the whole screen every 10 ms | the logo is kept and an identical screen is not drawn again: it took about 70 % of a core while the systems load |
| help bar | built again at each move of a list | kept when nothing in it changed: a step of the carousel spent 12 to 30 ms on it on the DE10-Nano |
| button's color | set at each frame | only when it changes |
| `onTextChanged` overridden by derived classes | | a function the date component gives (`set_text_provider`) |

# ES bugs fixed

| ES | Problem | Fix |
|---|---|---|
| `SliderComponent::input`[^es-slider] | takes the release of a direction, so the menu keeps scrolling to its end | only presses |
| `SliderComponent::onValueChanged`[^es-slider] | with a minimum above 0 the knob never reaches the left and passes the right end | placed between minimum and maximum |
| `NinePatchComponent::updateColors`[^es-ninepatch] | the center color is never applied, though themes can set it | applied |
| nine-patch, help bar | null pointers without an image, a grid or a font | nothing is done |
| `renderLoadingScreen` before `init` | crash | logged |
| `TextComponent`[^es-text] | opacities uninitialized | those of the initial colors |

# Quirks kept

* `applyTheme` of an image turns `SIZE` *on* when it was not
  asked for[^es-image].
* An image without a size takes the size its file was last drawn at by
  another image ([resources](core-resources.md), "Quirks kept").
* An image made from pixels has no source size, so it never sizes itself
  from them[^es-texture-data].
* Cropping does not update the picture by itself; an image's opacity does
  not reach its children.
* A text uses its component's opacity, not the alpha of its color.
* An animation subtracts the duration of the frame it goes *to*, and ignores
  visibility[^es-animated].
* A switch starts with the "off" picture whatever its state[^es-switch].
* The help bar is sorted the other way round from what ES's comment says. A
  directional prompt merges with another of the same action, but up/down and
  left/right do not merge.

[^es-help-style]: HelpStyle.cpp[^es-window]:
 Window.cpp[^es-slider]:
 SliderComponent.cpp[^es-ninepatch]:
 NinePatchComponent.cpp[^es-text]:
 TextComponent.cpp[^es-image]:
 ImageComponent.cpp[^es-texture-data]:
 TextureData.cpp[^es-animated]:
 AnimatedImageComponent.cpp[^es-switch]:
 SwitchComponent.cpp
