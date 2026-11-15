---
type: Porting Notes
title: "Batocera theme dialect: parsing and parsed-data API"
description: "How MiSTerStation parses Batocera's theme format extensions (dialect detection, variables, filters, subsets, includes, custom views, new views, elements and properties, bindings, storyboards, menu theming) in core::theme_data, the data model and API components read, the costs, and the Batocera bugs fixed or quirks kept."
tags: [porting, batocera, theme, xml, expressions, storyboards]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-15T20:00:00Z }
sources:
  - { id: theme-format, resource: /research/batocera/theme-format.md, title: "Batocera theme format extensions: specification against RetroPie ES" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: batocera-theme-data, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/ThemeData.cpp, title: Batocera ThemeData.cpp }
  - { id: batocera-fs-util, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/FileSystemUtil.cpp, title: Batocera FileSystemUtil.cpp }
  - { id: batocera-math-expr, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/MathExpr.cpp, title: Batocera MathExpr.cpp }
  - { id: batocera-binding-manager, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/BindingManager.cpp, title: Batocera BindingManager.cpp }
  - { id: batocera-storyboard, resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/anim, title: "Batocera es-core/src/anim (ThemeStoryboard, ThemeAnimation, StoryboardAnimator)" }
  - { id: es-theme-data, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/ThemeData.cpp, title: RetroPie ThemeData.cpp }
  - { id: es-reference, resource: /es-reference.md, title: Reference comparison (theme sweep, MiSTer pass) }
  - { id: batocera-platform, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/Platform.cpp, title: Batocera Platform.cpp (getArchString) }
  - { id: batocera-system-config, resource: https://github.com/batocera-linux/batocera.linux/blob/master/package/batocera/core/batocera-system/Config.in, title: "batocera.linux batocera-system Config.in (BR2_BATOCERA_ARCH)" }
  - { id: batocera-font, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/resources/Font.cpp, title: "Batocera Font.cpp (getFallbackFontPaths, getFaceForChar)" }
---

# Batocera theme dialect: parsing and parsed-data API

MiSTerStation reads Batocera's theme format[^theme-format] as a second
**dialect** of `core::theme_data`, chosen per root theme file, as decided
by the project owner[^decisions]. The `retropie` dialect is the strict port
of ES's `ThemeData`[^es-theme-data] described in
[the ThemeData notes](core-theme.md), unchanged. The `batocera`
dialect re-implements Batocera's loading rules[^batocera-theme-data] from
their behavior. This document covers **parsing** only: components read the
parsed data in a later wave (rendering, binding evaluation on cursor
changes, storyboard playback).

## Files

| File | Content |
|---|---|
| `src/core/theme_data.rs` | ES's `ThemeData` (the `retropie` dialect), dialect dispatch and `auto` detection, the element accessors |
| `src/core/theme_data/batocera.rs` | Batocera's `loadFile`, `parseTheme`, filters, subsets, includes, views, custom views, elements, properties; the theme-level API |
| `src/core/theme_data/element_map.rs` | the `batocera` element map, supported views and features, base classes, auto-extra types |
| `src/core/theme_data/environment.rs` | `ThemeEnvironment`: what the dialect reads from outside the theme |
| `src/core/theme_data/expr.rs` | the expression language (`MathExpr`), compiled once |
| `src/core/theme_data/binding.rs` | `{namespace:path}` bindings, compiled at parse time, resolved later |
| `src/core/theme_data/storyboard.rs` | storyboards and animations as data, easing, interpolation |
| `src/core/theme_data/menu.rs` | `MenuTheme` (Batocera's `ThemeMenu`) and the default-theme cache |
| `src/core/theme_data/html_color.rs` | HTML color names and `#RRGGBB[AA]` |
| `src/core/theme_data/model.rs` | `ExtraMode`, `ViewInfo`, `Subset`, `ShaderSpec` and the extension structs |
| `src/core/theme_data/shared.rs` | hash-consing: element property lists shared across the systems of a loading pass, identical storyboards and bindings shared within a theme (both dialects) |

## Dialect selection

`ThemeData::load_file` uses the `dialect` of the current
`ThemeEnvironment` (`ThemeDialect` setting, `auto` by default);
`load_file_with(sys, path, DialectSetting)` forces one.

| Signal (`auto`) | Dialect |
|---|---|
| `<formatVersion>` 7 or more | `batocera` |
| A Batocera-only attribute on a node ES reads (`subset`, `ifSubset`, `if`, `lang`, `region`, `tinyScreen`, `verticalScreen`, `ifHelpPrompts`, `ifCheevos`, `ifArch`, `ifNotArch`, `appliesTo`, `importProperties`, `defaultView` / `defaultTransition` on `<theme>`, `extraTransition*` on `<view>`, `extra="static"`) | `batocera` |
| ES rejects a construct Batocera accepts: missing include, element without `name`, element type or property of Batocera's map (storyboard, item template, shader, child element included), pair written as one number, HTML color or binding in a COLOR | `batocera` (re-parse) |
| ES rejects anything else (unknown type or property Batocera does not know either, bad color, XML error...) | `retropie`: ES's error |
| Batocera-only constructs ES silently ignores (next table) alone | `retropie` (ES ignores them: "dual" themes render as in ES); **`batocera` in MiSTer mode** |

In MiSTer mode (the MiSTer FPGA frontend, `mister::framebuffer::is_mister`)
`auto` becomes `DialectSetting::AutoAny` (`DialectSetting::on_mister`,
applied by `es_main::install_theme_environment`): owner's decision of
2026-11-14, "in MiSTer mode we must be compatible with, and detect,
whether a theme is a Batocera theme or a plain ES theme". MiSTer users
install Batocera themes, and a Batocera theme whose Batocera parts ES
merely ignores must behave as on Batocera. The owner's NeoGeo cabinet
theme (format version 4 system files including a common file of format
version 7, which includes a file theming the `menu` view, with
`./art/sounds/$system.mp3` theme music) loses its theme music and its
`menu` view in the strict parse. NeoGeo's system files also give their
`video` extras a `path`, a property ES rejects, which `auto` detects
everywhere; a dual theme without such a construct is only caught by the
MiSTer-mode signals. Every signal of the first table counts, plus the
constructs ES ignores:

| Signal (MiSTer mode only) | Where the strict parse meets it |
|---|---|
| An included file of `<formatVersion>` 7 or more (ES reads only the root file's) | `parseIncludes`, after loading the include |
| A Batocera-only view: `menu`, `screen`, `splash`, `gamecarousel` (Batocera's `sSupportedViews`) | `parseViews`, a view name ES skips |
| A root element `<customView>` or `<subset>` | `parseViews`' walk of the root's children |
| A Batocera-only feature: `gamecarousel`, `manufacturer` | `parseFeatures`, a feature ES skips |
| `<variable name="..." value="..."/>` in `<variables>` | `parseVariables` |
| An undefined `${...}` variable only Batocera defines: `lang`, `region`, `currentPath`, `themePath`, `root`, `cheevos.username`, `global.*`, `screen.*`, `settings.*`, `subset.*`, `system.*` other than ES's `system.name`, `system.theme`, `system.fullName` | `resolvePlaceholders`, on a miss only |
| Batocera's `resolveSystemVariable` forms `$system`, `$language`, `$country` in a property or include path | `parseElement`, `parseIncludes`, after `${}` substitution |
| A `sound` element named `bgsound` or `directory` (the system view's theme music, which only Batocera plays; ES reads `launch`, `back`, `menuOpen`) | `parseView` |

Outside MiSTer mode `auto` is unchanged: on a RetroPie or plain ES
installation (ES-replacement mode) every theme ES loads keeps ES's parse,
dual themes included; on a Batocera installation `auto` is `batocera` (next
paragraph). The owner confirmed on 2026-11-14 that the extended
detection stays MiSTer-only. Pure ES themes stay `retropie` in MiSTer mode: RetroPie's
carbon and the reference test's crafted and random themes give the same
result with `AutoAny` as with ES (`tests/es_reference_theme.rs`), and
ES's own variables, an undefined variable of another name, ES's sounds,
unknown views and features do not count.

Detection runs inside the strict parse: it only checks the attribute list
of the nodes ES visits anyway and classifies ES's own errors, so a
RetroPie theme pays no extra pass and no allocation. The MiSTer-mode
signals are tested where ES's parse already is (the root's children ES
walks to find its views, the view and feature names it skips, the
`${...}` misses, the property text it has just substituted): a few string
comparisons, no allocation and no extra file read, and none of them is
evaluated outside MiSTer mode. A Batocera theme below version 7 pays one
strict parse aborted at its first Batocera construct; the root file is then
remembered (`clear_dialect_cache`, also called by `set_environment`) so the
other systems sharing it skip that parse.

On a Batocera installation `auto` is `batocera` for every theme
(`DialectSetting::on_installation`, owner's decision: Batocera's behavior
there with every theme), see the
[installation notes](batocera-installation.md).

## Environment

`ThemeData` never reads the settings or the renderer (its tests and the
`retropie` dialect stay free of global state). The application builds a
`ThemeEnvironment` when it (re)loads the themes and installs it with
`theme_data::set_environment` (thread-local, UI thread);
`ThemeEnvironment::from_settings(arch, screen_w, screen_h, output_w,
output_h)` builds it from the settings without creating missing ones:

| Field | Source | Used by |
|---|---|---|
| `dialect` | `ThemeDialect` setting (`DialectSetting::from_setting`) | dialect choice |
| `arch` | `mister` on the DE10-Nano; elsewhere the content of `/usr/share/batocera/batocera.arch` when there is one (a Batocera installation, as `getArchString()` reads it), else on a Raspberry Pi the name of Batocera's image for it (`arch_from_device_tree_model` of `/proc/device-tree/model`: `bcm2835`, `bcm2836`, `bcm2837`, `bcm2711`, `bcm2712`), else `default_arch()` (`x86_64` on a PC); read once | `ifArch`, `ifNotArch`, `global.architecture` |
| `screen_width`, `screen_height` | render surface | `screen.*`, `verticalScreen` |
| `small_screen` | `is_small_screen(ForceSmallScreen, output_w, output_h)` on the **output** mode (720p or 1080p on MiSTer, not the 640x360 surface) | `tinyScreen` |
| `language` | the new language setting (`fr_FR`) | `lang`, `lang` / `global.language` variables, `$language` |
| `region` | `ThemeRegionName` (default `eu`) | `region`, `$country` |
| `show_help_prompts`, `draw_clock`, `clock_mode_12` | `ShowHelpPrompts`, `DrawClock`, `ClockMode12` | `ifHelpPrompts`, `global.*`, `time()` |
| `theme_set` | `ThemeSet` | Batocera's `next-pixel` / `alekfull` transition rule |
| `settings` | a lookup that must not create settings | subset selections, `settings.<name>` |
| `translate` | `_()` | expression functions |

The architecture, checked against Batocera's sources (2026-11-15, after
the theme sweep's MiSTer pass[^es-reference]): `getArchString()` returns
the content of `/usr/share/batocera/batocera.arch`, which every Batocera
image writes (`BR2_BATOCERA_ARCH`, the image's name: `bcm2711` on a
Raspberry Pi 4, `odroidxu4`, `rk3288` or `h3` on ARMv7 boards, `x86_64`
on a PC)[^batocera-platform][^batocera-system-config]; the compile-time
names after it (`rpi4`...) only answer without that file, never on
Batocera. A Raspberry Pi outside Batocera therefore gets the name of
Batocera's image for it, and a Batocera installation its own file, read
as Batocera reads it (untrimmed). The DE10-Nano has no Batocera image:
`mister` matches no theme's list, like the ARMv7 boards those lists leave
out, so a theme's `ifArch="windows,x86,x86_64,odroidc4,odroidxu4"` parts
(carbon-batocera's and ckau-book's menu blur, text glow sizes, system
backgrounds) are dropped there as on those boards, and its `ifNotArch`
parts kept: what Batocera would do on a board of its class, and what its
CPU-only renderer can afford. Before, a Raspberry Pi got `rpi1` to `rpi5`
and `rpizero2`, which no Batocera installation reports. Test
`theme_architecture`, `ratios_and_boards`.

The environment is a thread-local of the UI thread. With
`ThreadedLoading` (Batocera's default) the system themes load on
`ThreadPool` workers: each work item installs the UI thread's
environment first (`EnvironmentSeed`: the environment without its
closures, the settings lookup rebuilt on the worker; one clone of a few
strings per system). The environment's closures are `Arc<dyn Fn + Send +
Sync>` and the thread-local holds an `Arc<ThemeEnvironment>`, so the seed
is `Send` by construction (checked at compile time; it was an `unsafe
impl Send`, unsafe-code review S9) and a loaded theme's environment can
cross threads with its system. Before this, the workers parsed the game systems'
themes in the default environment (English, no screen size, no output
font scales, no subset selections or `ThemeDialect`) while the
collections, loaded on the UI thread, had the right one: carbon's
`${lang}` logos were the English ones on a French cabinet.

## Loading rules (`batocera` dialect)

`load_file_batocera` follows Batocera's `loadFile`: system variables, version
checks (ES's messages), ES's `<resolution>` (kept in both dialects),
`parseSubsetsDefaults`, every `<variables>` block, then `parseTheme`:
includes, views, custom views, features for version 6 or less, every root
child in document order (filtered) for version 7 or more. Included files
use the root's version.

* **Variables**: both `<name>value</name>` and
  `<variable name value/>` forms; the last definition wins, the theme
  overrides built-ins and system variables, an included file wins over its
  includer, an empty value is defined, an undefined `${x}` is replaced by
  nothing and not defined. A text value containing `${`, `=`, `<` or `>` is
  an expression (a number is stored as `%f`, a string as is; an expression
  error falls back to `${}` substitution). Built-ins (`lang`,
  `global.language`, `currentPath`, `themePath`, `root`, `region`,
  `screen.*`, `global.help` / `clock` / `architecture`, `settings.<name>`)
  are resolved on demand instead of Batocera's insertion of every setting
  before each system's parse.
* **Filters** on every node Batocera visits, in Batocera's order
  (`region`, `lang`, `if`, `tinyScreen`, `verticalScreen`,
  `ifHelpPrompts`, `ifCheevos`, `ifArch`, `ifNotArch`, `ifSubset`); a node
  without attributes costs one test.
* **Subsets**: `subset` attributes on includes and `<subset>` elements
  (version 7), `appliesTo`, `displayName`, `subSetDisplayName`; selection
  from `subset.<system>.<name>`, then `ThemeColorSet`, `ThemeIconSet`,
  `ThemeMenu`, `ThemeSystemView`, `ThemeGamelistView` or `subset.<name>`,
  else the first entry; the selection is exported as `subset.<name>`.
  Settings are read once per load.
* **Includes**: filters, subset, `$system` / `$language` / `$country` with
  Batocera's folder aliases and the `default` fallback; a missing file is a
  warning (debug level when the path uses `${}`), a malformed one is
  skipped; the include depth guard of the `retropie` dialect applies.
* **Views**: Batocera's supported views (`gamecarousel`, `menu`, `screen`,
  `splash` added), `extraTransition*` attributes, `<theme defaultView
  defaultTransition>`, custom views (`inherits` copies the ancestors'
  elements, the base type is the root ancestor, later `<view>` blocks also
  patch the custom views based on them, `name="a, b"` without `inherits`
  patches existing views), insertion order kept.
* **Elements**: unknown types or properties and missing names are warnings;
  properties as attributes; `extra` only changed when the attribute is
  present (`true`, `static`, per-game); auto-extra types; `importProperties`;
  `<control>`; child elements; `<text>` inside `<text>`; `<itemTemplate>`;
  `<shader>` (and `<menuShader>` / `<fadeShader>` in `menuBackground`);
  free-form `menuIcons`; storyboards.
* **Values**: `${}` then `$system`-style substitution; bindings for STRING,
  FLOAT, COLOR, BOOLEAN and PATH (a BOOLEAN binding also stores `true`, a
  PATH binding the raw text); one number fills a pair, 1, 2 or 4 numbers a
  rect; HTML colors; FLOAT with `strtod`; PATH: `none` removes, a missing
  file is **not stored** (so several `<path>` form a fallback chain), a
  missing `./` or `~` path is retried next to the root file, `{random...}`
  only on system view image / video extras; Batocera's relative paths (a
  bare name is not prefixed with the theme folder).
* **Element map**: ES's properties keep ES's types in both dialects;
  Batocera's new properties keep Batocera's types, except `pos`, `size`,
  `maxSize`, `minSize` and `fontSize`, typed with ES's resolution types
  everywhere. `imagegrid`'s `centerSelection` stays ES's BOOLEAN and also
  keeps its text (`partial`) in the string slot.

## Parsed-data API for components

Nothing below allocates for a `retropie` theme: the extension data of
themes, views and elements are `Option<Box<...>>` that stay `None`
(one null pointer per element and view).

| API | Meaning |
|---|---|
| `ThemeData::dialect()`, `is_batocera()` | the dialect the theme was parsed in |
| `ThemeData::view_info(view) -> Option<&ViewInfo>` | `display_name`, `base_type`, `base_types`, `is_custom`, `extra_transition`, `extra_transition_direction`, `extra_transition_speed`; `ViewInfo::is_of_type` |
| `is_custom_view`, `get_custom_view_base_type`, `get_view_display_name(view, translate)`, `get_views_of_theme()` | custom views and the view style menu |
| `default_view()`, `default_transition()` | `<theme>` attributes |
| `subsets()`, `has_subsets()`, `get_sub_set_names(view)`, `get_default_sub_set_value(name)`, `ThemeData::get_sub_set(subsets, name)` | theme options for the theme configuration menu |
| `system_theme_folder()` | `default` after a `$system` fallback |
| `get_element_names(view, type)` | e.g. every `gameextras` of a view |
| `get_variable_with_builtins(name)` | Batocera's `getVariable` (built-ins included) |
| `append_file(path, per_game)`, `clone_view(view)` | per-game theme files (`gameextras`): extras of the appended file are `ExtraMode::PerGame` |
| `ThemeElement::extra_mode()` | `None`, `Normal`, `Static`, `PerGame`, `Template` (`extra` stays the ES flag) |
| `ThemeElement::binding(prop)`, `bindings()`, `has_bindings()` | compiled `Binding`s (Batocera's `<prop>_binding`) |
| `ThemeElement::storyboard(event)`, `storyboards()` | `Rc<Storyboard>` per event |
| `ThemeElement::children()`, `item_template()` | child elements, `<itemTemplate>` (a `control` tree), shader children |
| `ThemeElement::dyn_properties()` | free-form properties (shader uniforms, menu icons); `get_property` / `has` find them too |
| `ThemeElement::shader(type) -> Option<ShaderSpec>` | Batocera's `parseCustomShader`: path, string uniforms, bound uniforms |
| `Binding::resolve_string / resolve_float / resolve_uint / resolve_bool(source)`, `text(source, show_defaults)` | Batocera's `updateBindings` per property type, through a `BindingSource` (`game`, `system`, `global`, `settings` namespaces) |
| `Storyboard { event, repeat, repeat_at, animations }`, `Animation { property, kind, from, to, begin, duration, repeat, auto_reverse, easing, enabled, enabled_binding }`, `Easing::apply`, `Animation::interpolate` | storyboard data and Batocera's timing curves |
| `menu::MenuTheme::from_theme(theme, language)`, `menu::set_default_theme`, `menu::get_menu_theme()` | menu styling (ES's look for `retropie` themes); fonts as `FontSpec` |
| `expr::Expr::compile / evaluate`, `expr::Scope` | the expression language for other users |
| `ThemeData::make_extras(theme, view)` | in the `batocera` dialect, extras of any type use the factory registered for their type (`register_extra_factory("rectangle", ...)`); types without one yet are skipped with a debug log |

`screen` and `splash` are ordinary views: the `screen` overlay reads
`get_element("screen", ...)` and `make_extras`-style element lists; the
splash files (`<set>/splash.xml`, `<set>/gamesplash.xml`) load with
`load_file` and `system.theme` = `splash` (Batocera then does not make
them the default theme).

## Expression language

`expr.rs` compiles an expression once into a tree built with Batocera's
shunting-yard rules (same precedences, left associativity, unary operators
as `0 op x`, so `3 * -2` is `-2` as in Batocera), with ternaries, function
calls and `x.f()` methods[^batocera-math-expr]. Evaluation allocates only
for string results. Differences from Batocera's text-rewriting evaluator:
identifiers may contain digits, a `-` after another operator is accepted
(`a > -1`), and odd forms Batocera's rewriting accepts by accident may be
rejected; an invalid expression falls back exactly like Batocera's (no
value, `if` false, `${}` substitution for variables).

In a theme's `if` conditions, `name`, `${name}` and `{name}` all read the
theme's variables, as Batocera's `MathExpr::toRPN` does with
`mEvaluatorVariables` (themes write `if="{screen.ratio} == '16/9'"`,
`if="{system.collection}"`); in components' expressions `{key}` is a
binding to the game or system. Until 2026-11-08 a theme's `{name}` was
looked up as a binding, found nothing, and the node was dropped with an
error (art-book-next's automatic aspect ratio includes, carbon's
collection elements, canvas, ckau-book; found by the theme sweep, see the
[reference playbook](../es-reference.md)).

## Costs (estimates)

| Extension | Load time | Per cursor change | Per frame |
|---|---|---|---|
| Detection (RetroPie theme) | attribute-list checks on visited nodes, < 0.1 ms per theme | 0 | 0 |
| Batocera theme below version 7 | one aborted strict parse, once per root file | 0 | 0 |
| Variables, filters, subsets | map insertions, one comparison per filter, `if` compiled and evaluated once per node (about 1 to 5 us on the A9) | 0 | 0 |
| Custom views | a copy of the ancestors' elements per custom view and system | 0 | 0 |
| Bindings | one expression compile per bound property | evaluated by the components | 0 |
| Storyboards | parsed into `Rc` data shared by copies; identical ones of a theme share one `Rc` | started by the components | only while running |
| Shared element data | at the end of each load: identical property lists shared with the other systems of the pass, identical storyboards and bindings within the theme (see [ThemeData's performance notes](core-theme.md)) | 0 | 0 |
| Menu theme | once per theme change | 0 | 0 |
| File cache (`FileCacheScope`) | each file parsed once per theme loading pass (shared by every thread while a scope is alive, see [ThemeData's performance notes](core-theme.md)) instead of once per system; freed with the last scope | 0 | 0 |
| Canonical paths (`theme_canonical_path`) | during a pass, each `./..`, `././` or `~/` path canonicalized once and each folder's link check (`lstat`, `readlink`) asked once, instead of an `lstat` per path component for every property (below) | 0 | 0 |

Measured on a PC (release build, busy machine): Batocera's carbon (one
root file, 135 files, about 430 elements in 12 views, 81 subset entries)
loads in 3 to 13 ms per system, 15 to 20 % less with the file cache;
expect about ten times more on the DE10-Nano's A9. Memory: each system's
copy of that theme took 744 KB of heap (properties: about 1 KB per
element, ES's six-slot `Property`; storyboards: 764 per system, 370 KB);
with the specification's hash-consing (identical property lists shared
across the systems of a loading pass, identical storyboards and bindings
shared within a theme) a system adds 178 KB: 23.8 MB -> 5.7 MB for 32
systems (see [ThemeData's performance notes](core-theme.md)).

### Canonical theme paths

Batocera's `resolveRelativePath` canonicalizes `./..`, `././` and `~/`
paths (includes and every PATH property: carbon has 240 `./../` paths in
its XML files, about 340 canonicalizations per system once its includes
and subsets are expanded). The port's `getCanonicalPath` is ES's: a
`getcwd` (and an `exists`), then an `lstat` per path component, and a
`readlink` and a new scan from the start for each symbolic link on the
way (a themes folder linked elsewhere doubles the scan). The resolved
paths must stay these (a linked theme folder resolves to its target,
which texture keys and existence checks then use), so they are not
computed lexically as Batocera's own `getCanonicalPath` does[^batocera-fs-util];
instead:

* `getCanonicalPath` of an absolute path no longer asks `exists` and
  `getcwd`, which cannot change it (see the
  [utilities notes](core-utils.md));
* during a theme loading pass (`FileCacheScope`), `theme_canonical_path`
  keeps each canonical path by path, and each folder's link answer
  (`lstat`, `readlink`) for the other paths through it. Outside a pass
  (a per-game theme file appended later) the path is canonicalized as
  before. The caches are shared by the pass's threads, hold at most
  4,096 entries each (started over when full) and are freed with the
  pass; like the pass's other caches, they assume the theme's folders
  don't change while it loads.

Measured with the harness (strace up to the end of the scenario, callgrind
to the first frame; the harness's theme folder is a symbolic link in a
home 15 folders deep):

| Scenario | Metric | Before | After |
|---|---|---|---|
| `large-startup-batocera` (32 systems) | `lstat` / `statx` | 360,621 | 10,563 |
| | `readlink` | 10,746 | 3 |
| | `getcwd` | 11,593 | 3,399 |
| | system calls in all | 404,284 | 41,423 |
| | `Ir` to the first frame | 3,429 M | 2,969 M |
| | Batocera's `resolveRelativePath` (inclusive) | 527 M | 70 M |
| `menus-batocera` (fixture home) | `lstat` / `statx` | 69,579 | 1,426 |
| | `readlink` | 2,100 | 5 |
| | system calls in all | 210,003 | 138,623 |
| | `Ir` to the first frame | 737 M | 661 M |

Same resolved paths, log lines and frames (the scenarios' screenshots are
pixel-identical; tests compare `theme_canonical_path` and
`get_canonical_path_with` with ES's function on links, cycles, dangling
links, `.`, `..` and relative paths). Peak heap unchanged (69.05 ->
68.98 MB); the caches hold a few hundred paths during a pass (tens of
KB). On the DE10-Nano (`/media/fat/...` paths, about 7 components,
usually no link) a system's theme costs about 340 x 8 system calls less
(about 90 k with 32 systems: 0.2 to 0.3 s of system time at 2 to 3 us
each on the A9) and, scaled to the shorter paths, about 0.2 to 0.4 s of
user CPU (600 M instructions per second) with 32 systems, 60 to 120 ms
for the fixture home. A cold SD card reads each folder once either way.

## Batocera bugs fixed

| Batocera | Fix |
|---|---|
| `#RRGGBB` gets alpha 0 | alpha `FF` |
| FLOAT parser returns 0 on tabs, exponents | `strtod` |
| XML errors ignored (partial documents) | a malformed root fails as in ES, a malformed include is skipped with a warning |
| `repeatAt` forces an infinite storyboard | it only sets the restart time |
| `lang="fr_fr"` never matches (case) | the full language is compared lower-cased |
| `Math::clamp` arguments in the wrong order (only the lower bound) in `clamp()` | `clamp(x, min, max)` |
| `translatelist()` translates the whole list per item | each item |
| color expressions converted through `int` (overflow for red >= 0x80) | converted through 64 bits |
| `kiloBytesToString` reads past its unit list for huge sizes | empty unit |
| include cycles recurse until the stack overflows | depth guard, warning |
| every include is followed, however many times (2^n visits for n files each including the next twice: a hang at every start) | at most `MAX_INCLUDES` (2000) per load, then a warning per include left out |
| `${v}${v}` (or the expression `${v}+${v}`) doubles a variable: gigabytes after 30 lines | a substitution that would make the result longer than `MAX_VARIABLE_SIZE` (64 KiB) is left out, a longer variable is not defined (logged) |
| nested elements (children, item templates) recurse without limit: a deep nesting overflows the stack | at most `MAX_ELEMENT_DEPTH` (32) levels below a view's element, deeper ones skipped with a warning |
| expressions are parsed and evaluated recursively: a long or deep `if` (`((((...`, `1+1+...`, `.lower().lower()...`) overflows the stack | at most `MAX_TOKENS` (1024) tokens and `MAX_NESTING` (128) parentheses, else the expression fails ("Expression too long." / "Expression nested too deeply."); carbon's longest has about 20 tokens |
| `menuTextSmall` `selectedColor` / `selectorColor` read into the `menutext` style | dead code in Batocera (not in its element map), not ported |

## Batocera quirks kept

* `region` filters register `region` subset entries.
* A text variable containing `${` is an expression: `${a}-${b}` with
  string values gives `0.000000`, a copied boolean gives `1.000000`.
* A single path binding is false as a boolean (`exists({game:image})` is
  the documented form).
* `ifArch` list items are not trimmed (`"rpi4, mister"` does not match
  `mister`).
* `extra="false"` does not reset an extra; `importProperties` looks the
  source element up lower-cased.
* The `next-pixel` / `alekfull` carousel transition rule.

## Deviations from the specification

* `<variable name value>` values are evaluated like text values when, after
  `${}` substitution, they contain `=`, `<` or `>` (Batocera's code; the
  specification says never).
* Custom views copy their ancestors' elements (`Rc` sharing of storyboards
  and bindings only), not a copy-on-write tree.
* The `/recalbox/share_init/...` path rewrite is not reproduced.

## Integration (other modules)

All done: `es_main` installs `ThemeEnvironment::from_settings(...)` with
`set_environment` before the systems load, and a `FileCacheScope` is held
while the themes load (`SystemData::load_config`, theme reloads in
`view_controller`); `ThemeDialect` (`auto`) is a settings default;
`SystemData`'s theme map has Batocera's `system.*` values
(`manufacturer`, `releaseYear`, `hardwareType`...); the view controller
calls `menu::set_default_theme` on theme changes and picks custom views
and `default_view` (see the [integration pass](batocera-integration.md)).
The same call switches the fallback fonts: while the UI theme (the first
system's) is a `batocera` one, the text uses Batocera's fallback font
chain (Font Awesome 4.3, Droid Sans Fallback, Pyeojin Gothic, Vazirmatn,
Rubik), owner's decision of 2026-11-15; a `retropie` theme keeps ES's
chain (see the [resources notes](core-resources.md), "Batocera's fallback
chain"[^batocera-font]).

## Verification

`cargo test` runs the dialect's characterization tests
(`theme_data/batocera/tests.rs` and each module's tests: expression
language with Batocera's own self-tests, bindings, storyboards, colors,
environment; `mister_mode_detects_dual_batocera_themes` with a synthetic
theme laid out like the NeoGeo theme, whose license forbids sharing it,
and each MiSTer-mode signal alone). The reference test
(`tests/es_reference_theme.rs`) compares the strict dialect with ES on
carbon, crafted and random themes, and checks that `auto`, and `auto` in
MiSTer mode, keep every theme ES loads in the `retropie` dialect with the
same result; only themes ES rejects for a Batocera construct, and the
fixtures written for Batocera (`batocera-*.xml`), switch dialect, as
documented deviations. With `BATOCERA_CARBON_DIR` set to a checkout of
Batocera's carbon theme (not in the repository: it is CC BY-NC-SA),
`batocera_carbon_smoke` loads it for a few systems and prints the times.

[^theme-format]: Batocera theme format extensions: specification against RetroPie ES
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^batocera-theme-data]: Batocera ThemeData.cpp
[^batocera-math-expr]: Batocera MathExpr.cpp
[^batocera-fs-util]: Batocera FileSystemUtil.cpp
[^batocera-binding-manager]: Batocera BindingManager.cpp
[^batocera-storyboard]: Batocera es-core/src/anim (ThemeStoryboard, ThemeAnimation, StoryboardAnimator)
[^es-theme-data]: RetroPie ThemeData.cpp
[^es-reference]: Reference comparison (theme sweep, MiSTer pass)
[^batocera-platform]: Batocera Platform.cpp (getArchString)
[^batocera-system-config]: batocera.linux batocera-system Config.in (BR2_BATOCERA_ARCH)
[^batocera-font]: Batocera Font.cpp (getFallbackFontPaths, getFaceForChar)
