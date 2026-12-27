---
type: Porting Notes
title: "Batocera theme dialect: parsing and parsed-data API"
description: "How MiSTerStation recognizes a Batocera theme, loads it with Batocera's rules, and hands the result to the components."
tags: [porting, batocera, theme, xml, expressions, storyboards]
status: draft
sources:
  - { id: es-theme-data, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/ThemeData.cpp", title: "RetroPie ThemeData.cpp" }
  - { id: batocera-theme-data, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/ThemeData.cpp", title: "Batocera ThemeData.cpp" }
  - { id: theme-format, resource: "/porting/batocera-theme-format.md", title: "Batocera theme format" }
  - { id: batocera-platform, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/Platform.cpp", title: "Batocera Platform.cpp (getArchString)" }
  - { id: batocera-system-config, resource: "https://github.com/batocera-linux/batocera.linux/blob/master/package/batocera/core/batocera-system/Config.in", title: "batocera.linux batocera-system Config.in (BR2_BATOCERA_ARCH)" }
  - { id: batocera-math-expr, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/MathExpr.cpp", title: "Batocera MathExpr.cpp" }
  - { id: batocera-binding-manager, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/BindingManager.cpp", title: "Batocera BindingManager.cpp" }
  - { id: batocera-storyboard, resource: "https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/anim", title: "Batocera es-core/src/anim (ThemeStoryboard, ThemeAnimation, StoryboardAnimator)" }
  - { id: batocera-font, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/resources/Font.cpp", title: "Batocera Font.cpp (getFallbackFontPaths, getFaceForChar)" }
  - { id: batocera-fs-util, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/FileSystemUtil.cpp", title: "Batocera FileSystemUtil.cpp" }
---

# Batocera theme dialect: parsing and parsed-data API

`core::theme_data` reads two dialects, chosen for each root theme file.
`retropie` is ES's strict parser[^es-theme-data], described in
[the ThemeData notes](core-theme.md). `batocera` re-implements Batocera's
loading rules[^batocera-theme-data] from their behavior. What a theme may
contain is in the [format reference](batocera-theme-format.md)[^theme-format];
this page explains how it is parsed and what the components get.
Drawing it is in the [rendering notes](batocera-theme-rendering.md).

## Files

| File | Content |
|---|---|
| `src/core/theme_data.rs` | ES's `ThemeData`, the choice of dialect, the element accessors |
| `src/core/theme_data/batocera.rs` | Batocera's loading: filters, subsets, includes, views, elements, properties |
| `element_map.rs` | the `batocera` element map, supported views and features |
| `environment.rs` | `ThemeEnvironment`: what the dialect reads from outside the theme |
| `expr.rs` | the expression language (`MathExpr`), compiled once |
| `binding.rs` | `{namespace:path}` bindings, compiled at parse time, resolved later |
| `storyboard.rs` | storyboards as data, easing, interpolation |
| `menu.rs` | `MenuTheme` (Batocera's `ThemeMenu`) and the default theme |
| `html_color.rs` | HTML color names and `#RRGGBB[AA]` |
| `model.rs` | `ExtraMode`, `ViewInfo`, `Subset`, `ShaderSpec` |
| `shared.rs` | identical data shared between systems and within a theme |

## Dialect selection

The `ThemeDialect` setting is `auto` by default;
`load_file_with(sys, path, DialectSetting)` forces a dialect.

| What `auto` meets | Dialect |
|---|---|
| `<formatVersion>` 7 or more | `batocera` |
| A Batocera-only attribute on a node ES reads (`subset`, `ifSubset`, `if`, `lang`, `region`, `tinyScreen`, `verticalScreen`, `ifHelpPrompts`, `ifCheevos`, `ifArch`, `ifNotArch`, `appliesTo`, `importProperties`, `defaultView` or `defaultTransition` on `<theme>`, `extraTransition*` on `<view>`, `extra="static"`) | `batocera` |
| Something ES rejects and Batocera accepts: a missing include, an element without `name`, an element or property of Batocera's map, a pair written as one number, an HTML color or a binding in a color | `batocera`, parsed again |
| Something both reject | `retropie`, with ES's error |
| Batocera constructs that ES only ignores | `retropie`; `batocera` on a MiSTer |

**On a MiSTer** (`DialectSetting::AutoAny`) constructs that ES ignores
count too. MiSTer users install Batocera themes, and some of these load in
ES without an error but lose their music and menu colors. Elsewhere such a
"dual" theme renders as in ES, since MiSTerStation replaces it there. The
extra signals are:

* an included file of format version 7 or more;
* a `menu`, `screen`, `splash` or `gamecarousel` view, a `<customView>` or
  `<subset>` at the root, a `gamecarousel` or `manufacturer` feature;
* `<variable name value/>`;
* an undefined `${...}` that only Batocera defines (`lang`, `region`,
  `global.*`, `screen.*`, `subset.*`...), or `$system`, `$language`,
  `$country` in a property or an include;
* a `sound` named `bgsound` or `directory`.

A theme written for ES only stays `retropie` in both modes.

**On a Batocera installation** `auto` is `batocera` for every theme, as
Batocera treats them ([installation](batocera-installation.md)).

Detection runs inside ES's parse and looks at nodes it visits anyway: a
RetroPie theme pays no extra pass, file read or allocation. A Batocera theme
below version 7 pays one parse stopped at its first Batocera construct; the
root file is then remembered for the other systems.

## Environment

`ThemeData` reads neither the settings nor the renderer. The application
builds a `ThemeEnvironment` when it loads the themes and installs it with
`theme_data::set_environment`.

| Field | Source | Used by |
|---|---|---|
| `dialect` | `ThemeDialect` | the choice above |
| `arch` | see below | `ifArch`, `ifNotArch`, `global.architecture` |
| `screen_width`, `screen_height` | the size drawn | `screen.*`, `verticalScreen` |
| `small_screen` | `ForceSmallScreen` and the **output** size, which on a MiSTer may be larger than the size drawn | `tinyScreen` |
| `menu_font_scale`, `font_scale` | `MenuFontScale`, `FontScale`, the output size | fonts |
| `language`, `region` | the UI language, `ThemeRegionName` (`eu`) | `lang`, `region`, `$language`, `$country` |
| `show_help_prompts`, `draw_clock`, `clock_mode_12` | the settings of the same names | `ifHelpPrompts`, `global.*`, `time()` |
| `theme_set` | `ThemeSet` | Batocera's rule for `next-pixel` and `alekfull` |
| `settings` | a lookup that creates nothing | subsets, `settings.<name>` |
| `translate` | the catalogs | expression functions |

**Architecture.** Batocera answers with
`/usr/share/batocera/batocera.arch`[^batocera-platform], which holds the
name of its image[^batocera-system-config]. A Batocera installation reads
that file; a Raspberry Pi gets the name of Batocera's image for it
(`bcm2711` for a Pi 4), from the device tree; a PC `x86_64`; the DE10-Nano
`mister`. No theme lists `mister`, so parts under
`ifArch="windows,x86,x86_64,..."` (carbon's menu blur, for instance) are
dropped there. That is what Batocera does on boards of that class, and what
a renderer without a GPU can afford.

**Threads.** With `ThreadedLoading` the systems' themes load on several
threads. Each first installs the UI thread's environment
(`EnvironmentSeed`): without it a worker would parse in English, without
screen size or subsets.

## Loading rules

`load_file_batocera` follows Batocera's order: system variables, version
checks, ES's `<resolution>`, subset defaults, every `<variables>` block,
then includes, views, custom views and features for format version 6 or
less, or every root child in document order for version 7 or more. Included
files use the root's version.

* **Variables**: the last definition wins, the theme over the built-ins, an
  include over its includer. A value containing `${`, `=`, `<` or `>` is an
  expression. Built-ins are resolved on demand; Batocera inserts every
  setting before each system's parse.
* **Filters** are checked in Batocera's order on every node.
* **Subsets**: the choice comes from `subset.<system>.<name>`, then the
  setting of the known ones (`ThemeColorSet`, `ThemeIconSet`, `ThemeMenu`,
  `ThemeSystemView`, `ThemeGamelistView`) or `subset.<name>`, else the
  first entry.
* **Includes**: Batocera's folder aliases and its `default` fallback for
  `$system`, `$language`, `$country`. A missing file is a warning, a
  malformed one is skipped.
* **Views**: insertion order is kept; a custom view copies its ancestors'
  elements, and later blocks on a view also patch the custom views based on
  it.
* **Elements**: an unknown type or property is a warning.
* **Values**: one number fills a pair; 1, 2 or 4 numbers a rectangle. A
  path to a missing file is **not stored**, so several `<path>` make a
  chain of fallbacks.
* **Types**: ES's properties keep ES's types in both dialects. `pos`,
  `size`, `maxSize`, `minSize` and `fontSize` use ES's resolution types
  everywhere.

### Expressions

`expr.rs` compiles an expression once, with Batocera's precedences and
unary operators written `0 op x`[^batocera-math-expr]; so `3 * -2` is `-2`,
as in Batocera. In an `if`, `name`, `${name}` and `{name}` all read the
theme's variables; in a component's property `{key}` is a binding.
Identifiers may hold digits, and a `-` after another operator is accepted.
Some odd forms that Batocera's text rewriting accepts by accident are not;
an invalid expression fails as Batocera's does (no value, `if` false, plain
substitution for a variable).

## Parsed-data API for components

The extension data are `Option<Box<...>>` that stay `None` in a `retropie`
theme.

| API | Meaning |
|---|---|
| `ThemeData::dialect()`, `is_batocera()` | the dialect used |
| `view_info(view)`, `is_custom_view`, `get_custom_view_base_type`, `get_view_display_name`, `get_views_of_theme()` | custom views, their base and names, transitions |
| `default_view()`, `default_transition()` | the attributes of `<theme>` |
| `subsets()`, `get_sub_set_names(view)`, `get_default_sub_set_value(name)` | the theme configuration menu |
| `system_theme_folder()` | `default` after a `$system` fallback |
| `get_variable_with_builtins(name)` | Batocera's `getVariable` |
| `append_file(path, per_game)`, `clone_view(view)` | theme files of one game |
| `ThemeElement::extra_mode()` | `None`, `Normal`, `Static`, `PerGame`, `Template` |
| `ThemeElement::bindings()`, `storyboards()`, `children()`, `item_template()` | the element's extensions |
| `ThemeElement::dyn_properties()`, `shader(type)` | free properties (shader uniforms, menu icons) |
| `Binding::resolve_*`, `text(source, show_defaults)` | Batocera's `updateBindings`[^batocera-binding-manager], through a `BindingSource` |
| `Storyboard`, `Animation`, `Easing` | timing data and curves[^batocera-storyboard] |
| `menu::get_menu_theme()` | the menu styling |
| `ThemeData::make_extras(theme, view)` | extras of any registered type |

`screen` and `splash` are ordinary views. Splash files load with
`system.theme` set to `splash`.

`menu::set_default_theme`, called when the UI theme changes, also picks the
fallback fonts: Batocera's chain for a `batocera` theme, ES's for the
others[^batocera-font] ([resources](core-resources.md)).

## Costs

| What | When | Cost |
|---|---|---|
| Detection | load, RetroPie theme | under 0.1 ms per theme |
| `if` conditions | load | 1 to 5 us each on the DE10-Nano |
| A Batocera carbon system | load | 3 to 13 ms on a PC |
| Memory | per system of carbon | 178 KB with shared data, 744 KB without |

Four things keep the load short, all freed when it ends or shared by
reference (`FileCacheScope`, `shared.rs`; see
[ThemeData's notes](core-theme.md)):

* each file is parsed once for all the systems;
* the systems share identical property lists, a theme its identical
  storyboards and bindings;
* a condition is compiled and evaluated once per node;
* canonical paths are cached.

### Canonical theme paths

Batocera makes `./..`, `././` and `~/` paths canonical; carbon has about
340 per system. Batocera does it on the text alone[^batocera-fs-util]. Here
links must be followed as ES does, because texture keys and existence checks
use the target, and that costs an `lstat` per folder of each path. During a
load, `theme_canonical_path` therefore remembers each path and each folder's
answer (at most 4,096 of each). With 32 systems, carbon's load makes 41,000
system calls instead of 404,000. The caches assume that the theme's folders
do not change meanwhile.

## Templates

`<template>` and `<import>` (`batocera/templates.rs`) are expanded while the
theme is read: an import is built as a small document, parsed like the
theme's own elements, then dropped. A template is a reference into its
parsed file, which then stays loaded for the per-game themes that may
import it; a theme without templates keeps and costs nothing. All the
systems of a loading pass share those files.

## Batocera bugs fixed

| Batocera | Here |
|---|---|
| `#RRGGBB` gets alpha 0 | alpha `FF` |
| numbers with tabs or exponents read as 0 | `strtod` |
| XML errors ignored | a malformed root fails as in ES, a malformed include is skipped |
| `repeatAt` forces an infinite storyboard | it only sets the restart time |
| `lang="fr_fr"` never matches | compared in lower case |
| `clamp()` has its arguments in the wrong order | `clamp(x, min, max)` |
| `translatelist()` translates the whole list for each item | each item |
| colors in expressions overflow above red 0x7F | 64 bits |
| `kiloBytesToString` reads past its units | empty unit |
| include cycles overflow the stack | a depth guard |
| nested double includes multiply without end | at most 2,000 includes per load |
| `${v}${v}` doubles a variable up to gigabytes | 64 KiB per variable |
| deep nesting of elements overflows the stack | at most 32 levels |
| templates each importing the next one twice multiply without end | at most 100,000 nodes made by imports per load |
| long or deep expressions overflow the stack | at most 1,024 tokens and 128 parentheses (carbon's longest has about 20 tokens) |

Each limit is logged when it cuts something.

## Batocera quirks kept

* An import given as a child to a template may not name that same template,
  though the result would be finite.
* `region` filters register `region` subset entries.
* A text variable containing `${` is an expression: `${a}-${b}` with text
  values gives `0.000000`, a copied boolean `1.000000`.
* A path binding alone is false as a boolean; `exists({game:image})` is the
  documented form.
* The items of `ifArch` are not trimmed: `"rpi4, mister"` does not match
  `mister`.
* `extra="false"` does not reset an extra; `importProperties` looks its
  source up in lower case.
* The transition rule for the `next-pixel` and `alekfull` themes.

## Deliberate differences

* A custom view copies its ancestors' elements; only storyboards and
  bindings are shared.
* Recalbox's `/recalbox/share_init/...` paths are not rewritten.

[^es-theme-data]: RetroPie ThemeData.cpp
[^batocera-theme-data]: Batocera ThemeData.cpp
[^theme-format]: Batocera theme format
[^batocera-platform]: Batocera Platform.cpp (getArchString)
[^batocera-system-config]: batocera.linux batocera-system Config.in (BR2_BATOCERA_ARCH)
[^batocera-math-expr]: Batocera MathExpr.cpp
[^batocera-binding-manager]: Batocera BindingManager.cpp
[^batocera-storyboard]: Batocera es-core/src/anim (ThemeStoryboard, ThemeAnimation, StoryboardAnimator)
[^batocera-font]: Batocera Font.cpp (getFallbackFontPaths, getFaceForChar)
[^batocera-fs-util]: Batocera FileSystemUtil.cpp
