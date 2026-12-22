---
type: Reference
title: "Batocera theme format extensions: specification against RetroPie ES"
description: "Every theme-format difference between Batocera's EmulationStation and RetroPie ES d9efd746 (parsing, variables, includes, filters, subsets, views, elements, properties, bindings, storyboards, menus, effects), with Batocera's implementation sites, the conflicts with RetroPie semantics and a lean design that keeps RetroPie themes rendering exactly as in ES."
tags: [research, batocera, theme, specification, performance, software-renderer]
status: draft
generated: { by: claude-code/claude-opus-5-6, at: 2026-12-22T11:58:55Z }
sources:
  - id: batocera-es
    resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52
    title: batocera-emulationstation at 703116c6a
  - id: batocera-theme-data
    resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/ThemeData.cpp
    title: Batocera ThemeData.cpp
  - id: batocera-themes-md
    resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/THEMES.md
    title: Batocera THEMES.md
  - id: batocera-bindings-md
    resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/THEMES_BINDINGS.md
    title: Batocera THEMES_BINDINGS.md
  - id: batocera-binding-manager
    resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/BindingManager.cpp
    title: Batocera BindingManager.cpp
  - id: batocera-math-expr
    resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/MathExpr.cpp
    title: Batocera MathExpr.cpp
  - id: batocera-storyboard
    resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/anim
    title: Batocera es-core/src/anim (ThemeStoryboard, ThemeAnimation, StoryboardAnimator)
  - id: batocera-detailed-container
    resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/gamelist/DetailedContainer.cpp
    title: Batocera DetailedContainer.cpp
  - id: batocera-shaders
    resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/resources/shaders
    title: Batocera resources/shaders
  - id: batocera-wiki
    resource: https://wiki.batocera.org/write_themes_for_emulationstation
    title: "Batocera wiki: write themes for EmulationStation"
  - id: batocera-carbon
    resource: https://github.com/fabricecaruso/es-theme-carbon/tree/b921e1734d88d6bc7b9e8cb97dd8f8b91ba2058a
    title: es-theme-carbon (Batocera version) at b921e173
  - id: es
    resource: https://github.com/RetroPie/EmulationStation/tree/d9efd746a983a382d9fe031b5336317455dd0d4d
    title: EmulationStation (RetroPie fork)
  - id: es-theme-data
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/ThemeData.cpp
    title: RetroPie ThemeData.cpp
  - id: es-themes-md
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/THEMES.md
    title: RetroPie THEMES.md
  - id: main-mister
    resource: https://github.com/MiSTer-devel/Main_MiSTer/tree/afb917fce1f3089e3d242331ddae6456ac0da8e4
    title: Main_MiSTer at afb917f
---

# Batocera theme format extensions: specification against RetroPie ES

This document specifies every way Batocera's EmulationStation[^batocera-es]
reads and renders themes differently from RetroPie ES d9efd746[^es], which
MiSTerStation ports. It is the input for re-implementing Batocera's theme
format extensions in MiSTerStation, and for the adapted default theme
described in [carbon-extended](carbon-extended.md).

It replaces the "do not take" entry for theme extensions in
[the fork report](report.md) (section 4) and
[the input/theme/UI notes](input-theme-ui.md): the
extensions are now wanted, but **behind the dialect model below**, so the
reasons they were excluded (diverging semantics) no longer apply to RetroPie
themes.

## 0. Conventions

* **B** is Batocera ES at `703116c6a`, **R** is RetroPie ES at `d9efd746`.
  `B:ThemeData.cpp:1094 parseInclude` means file, line and function in B.
  Unless a path says otherwise, `ThemeData.cpp` is `es-core/src/ThemeData.cpp`.
* "Normalized" means a fraction of the parent's size (the screen when there
  is no parent); "px" means physical pixels of the render surface.
* **All costs are estimates.** They assume a Cortex-A9 at 800 MHz (13.3 M
  cycles per 60 Hz frame), DDR3 shared with the FPGA (300 to 600 MB/s
  effective), and MiSTerStation's render size on MiSTer, 640x360, which the
  FPGA scaler magnifies 2x (720p) or 3x (1080p). 720p figures are given
  where asked. Nothing was measured on hardware.
* B's documentation[^batocera-themes-md][^batocera-bindings-md][^batocera-wiki] states
  intent; where code and documentation disagree, the code is described and
  the disagreement noted.
* B's own bugs are classified like ES bugs in the porting rules: a bug
  (crash, hang, result contradicting B's own intent or docs) is fixed when
  re-implemented, a quirk (behaviour themes may rely on) is kept. Section 15
  lists them.

## 1. Summary and recommendation

B's theme engine is a superset of R's[^es-themes-md] on paper: same file
layout, same views, same element names. In practice it differs from R in three ways:

1. **New format features**: filters on any XML node, subsets, custom views,
   new views (`menu`, `screen`, `splash`, `gamecarousel`), about 25 new
   element types, more than 150 new properties, `{game:*}` bindings and
   expressions, storyboards, item templates, shaders.
2. **Changed parsing rules** for constructs R also has: variables (last
   definition wins, theme can override `system.*`), includes (missing file
   is a warning), unknown elements and properties (warning instead of
   `ThemeException`), paths (a missing file keeps the previous value), no
   `<resolution>`, values parsed differently.
3. **Changed rendering** of properties and views R also has: font size
   scale on small screens, inverted `gradientType`, text wrap threshold,
   text list row layout, video fade and default "bump" zoom, `md_*` flags,
   default z-indexes, system view cross-fade, metadata strings, and more
   (section 16).

Recommended model (details in section 2):

* **Two theme dialects**, chosen per loaded theme file tree:
  * `retropie`: exactly the current port of R's `ThemeData` (strict parse,
    first-wins variables, include errors throw). Every RetroPie theme loads
    in this dialect and renders exactly as in ES, with zero extra cost.
  * `batocera`: B's parse semantics and every B format extension.
* **Rendering of everything R can express stays ES's, in both dialects.**
  B's changes to existing properties (point 3) are not adopted, except a
  short list of cases where B only *enables* a property R ignores, and only
  in the `batocera` dialect (section 16). New properties take, when absent,
  the value that reproduces ES's behaviour.
* Consequences: RetroPie themes are untouched; Batocera themes get all
  extensions with ES's look for shared properties (the look they have in B
  on a 720p+ landscape screen in nearly every case); the adapted carbon can
  be pixel-identical to RetroPie carbon.
* **Cost rule**: a RetroPie theme costs nothing more than today: no extra
  parse pass, no allocation, no per-frame work. Every extension is paid only
  by themes that use it, resolved at load time when possible, otherwise on
  cursor change, and only exceptionally per frame (running storyboards,
  scrolling text, video), always within the dirty-rectangle model of the
  software renderer (section 14).

## 2. Dialects

### 2.1 Detection

| Signal | Dialect | Why |
|---|---|---|
| Setting `ThemeDialect` = `retropie` or `batocera` | forced | Escape hatch for dual themes and theme authors |
| `<formatVersion>` of the root file is 7 or more | `batocera` | B documents 7 as "the current version for batocera-emulationstation" and switches to in-document-order parsing above 6 (`B:ThemeData.cpp:1442 parseTheme`); R's current version is 6 and R never wrote 7 into a theme |
| The strict R parse throws on a construct B accepts (unknown element type or property that is in B's element map, missing include, element without `name`, unparsable color...) | `batocera` (re-parse) | A theme R rejects cannot be a working RetroPie theme |
| A Batocera-only attribute on a node R visits: `subset`, `ifSubset`, `if`, `lang`, `region`, `tinyScreen`, `verticalScreen`, `ifHelpPrompts`, `ifCheevos`, `ifArch`, `ifNotArch`, `appliesTo`, `importProperties`, `defaultView`/`defaultTransition` on `<theme>`, `extraTransition*` on `<view>`, `extra="static"` | `batocera` (re-parse) | R ignores these attributes; such a theme is written for B (R would, for example, apply every colorset at once) |
| Batocera-only *views* (`menu`, `screen`, `splash`, `gamecarousel`) or root elements (`<customView>`, `<subset>`) alone in a file R loads fine | stays `retropie` in `auto` | R ignores unknown views, so "dual" themes render in ES exactly as R draws them; keeping `retropie` keeps that promise (user can force `batocera`). Owner's decision of 2026-11-14: in MiSTer mode they select `batocera`, with the other constructs R ignores (see the [dialect selection](../../porting/batocera-theme.md)) |

`ThemeDialect` defaults to `auto` (the table). The decision is cached per
root theme file path, so a single-root Batocera theme set used by 90 systems
re-parses once, not 90 times.

Cost for a RetroPie theme (estimate): the version is already read; the
attribute check is a walk of the attribute list of nodes the strict parser
already visits (usually 1 or 2 attributes), no allocation: well under
0.1 ms per theme load. A Batocera theme with version < 7 pays one aborted
strict parse, bounded by the position of the first Batocera construct, and
no extra file read once the XML cache (section 3.6) exists.

### 2.2 Scope of each dialect

| Layer | `retropie` | `batocera` |
|---|---|---|
| Parsing (sections 3 to 9) | R, unchanged | B, with B bugs fixed (section 15) |
| New views, elements, properties, bindings, storyboards (sections 7 to 12) | not available (strict parse rejects them, unknown views ignored as in R) | available |
| Rendering of properties and views R has (section 16) | ES | ES, except the "enabled by B" rows of section 16 |
| Defaults of new properties | n/a | value reproducing ES's behaviour when absent |

Theme-set level features (menu theme, `screen` view, subset menu, theme
`resources/` override) come from the "default theme", the theme of the
first system with a theme, as in B (`B:es-app/src/views/ViewController.cpp:1360
onThemeChanged`), and only when that theme is in the `batocera` dialect.

## 3. Loading pipeline

### 3.1 Files and theme sets

| Topic | R | B | Recommendation |
|---|---|---|---|
| System theme lookup | `<rom path>/theme.xml`, `<set>/<theme folder>/theme.xml`, `<set>/theme.xml` | same; rom-folder file only when the start path is non-empty | R (identical in practice) |
| Theme set folders | `/etc/emulationstation/themes`, then `~/.emulationstation/themes` (user wins) | user themes path, system themes path, `~/.emulationstation/themes`, `/etc/emulationstation/themes`; later wins (**`/etc` wins**); dot-folders skipped (`B:ThemeData.cpp:2362 getThemeSets`) | R |
| `<set>/resources/` | not a resource path | searched before ES's own resources for every `:/` path (`B:es-core/src/resources/ResourceManager.cpp:34-73`) | `batocera` dialect only; list the folder once at theme load (one `readdir`), never stat per lookup. **Port status (2026-11-29): not ported**: `resource_manager::get_resource_path` looks in the ES home, the program's and the working folders only, so a theme's `resources/` (and its `resources/fontoverrides/<code>.png` glyph images: carbon, ckau-book and knulli's favorite star) is ignored ([follow-ups](../../porting/follow-ups.md)) |
| `$system`, `$language`, `$country` in paths (not `${}`) | literal | replaced, with folder aliases (sg-1000 to sg1000, msx to msx1, atarilynx to lynx, atarijaguar to jaguar, gameandwatch to gw, amiga/amiga500 to amiga600, auto-favorites to favorites, thomson to to8, prboom to doom) when the path does not exist (`B:ThemeData.cpp:874 resolveSystemVariable`) | `batocera` only |
| Default theme file | `~/.emulationstation/es_theme_default.xml` | same | same |

### 3.2 `loadFile` order

R (`R:ThemeData.cpp loadFile`)[^es-theme-data]: version check, `<resolution>`, then
`parseVariables`, `parseIncludes`, `parseViews`, `parseFeatures`. Each
include recursively applies the same four steps.

B (`B:ThemeData.cpp:745 loadFile`)[^batocera-theme-data]:

1. Pre-insert variables: the system map (section 4.2), `lang`,
   `global.language`, `currentPath`, `themePath`, `root`, `region`, and
   `settings.<name>` for **every setting** without a dot in its name.
2. Version check (same messages and minimum 3 as R). No `<resolution>`.
3. `parseSubsetsDefaults`, `parseVariables`, `parseTheme`.
4. `parseTheme` (`:1442`): reads `defaultView` and `defaultTransition`
   attributes of `<theme>`; then
   * **version <= 6**: all `<include>`, then all `<view>`, then all
     `<customView>`, then all `<feature>` (R's order plus custom views);
     `<subset>` elements are **not processed** (only their defaults);
   * **version >= 7**: every child in **document order**, each through the
     filter attributes (section 5): `include`, `view`, `customView`,
     `subset`, `feature`.
   Included files (`appendFile`, `:2779`) run `parseVariables` then
   `parseTheme` with the root's version (the included file's own
   `formatVersion` is not used for ordering).
5. Theme-name hack: if the `ThemeSet` name contains `next-pixel` or
   `alekfull`, `systemcarousel.defaultTransition` becomes `fade & slide`
   when absent or `instant` (`:835-848`).
6. Unless the system is `splash`, `imageviewer` or `default`, this theme
   becomes the "default theme" and the menu theme cache is reset.

Recommendation: implement the B order exactly in the `batocera` dialect
(the hack in point 5 included: it is part of how those two themes render in
B, costs one string search per load, and is harmless otherwise). Replace
point 1's pre-insertion by a lazy resolver (section 4.4).

### 3.3 Format version

| | R | B |
|---|---|---|
| Minimum | 3 (`ThemeException` below) | 3 |
| Current | 6 (only used in the "missing tag" message) | 6 in code; THEMES.md says 7 |
| Effect of the version | none | > 6 switches `parseTheme` to document order and enables `<subset>` elements |

### 3.4 XML errors

* R: a parse error in the root or an include throws `ThemeException` with
  pugixml's description; the system's theme falls back to empty.
* B: `ThemeFileCache` reads the text and `load_buffer`'s result is
  **ignored** (`B:ThemeData.cpp:714 getXmlDocument`, `:745`, `:2779`), so a
  malformed file is used as far as pugixml got. A missing `<theme>` is a
  `ThemeException` at the root and a warning in an include.
* Recommendation (`batocera`): B bug, fixed: a malformed root throws as in
  R; a malformed include is skipped with a warning (B's intent for includes).

### 3.5 Resolution

R's `<resolution>W H</resolution>` divides `RESOLUTION_PAIR`,
`RESOLUTION_RECT` and `RESOLUTION_FLOAT` properties (`pos`, `size`,
`maxSize`, `margin`, `padding`, `fontSize`, `selectorHeight`,
`selectorOffsetY`, `horizontalMargin`, `backgroundCornerSize`...) by the
theme resolution (`R:ThemeData.cpp:443-481`). B has no `<resolution>` and
types these properties `NORMALIZED_*`/`FLOAT`. Recommendation: keep R's
resolution handling in both dialects (B themes never use `<resolution>`, so
it is invisible to them).

### 3.6 Caches (cost)

B caches each XML file's text per path during a load
(`ThemeFileCache`). The port's rank-4 item of
[the fork report](report.md) already plans a parsed-DOM
cache cleared after `loadConfig`/`reloadAll`. It is essential for B themes:
B's carbon has one root `theme.xml` that every system loads, plus about 130
included files[^batocera-carbon], all re-walked per system. With the DOM cache each file is
read and parsed once per theme reload, as are R carbon's 93 copies of
`carbon.xml` (today: 93 reads and parses).

## 4. Variables

### 4.1 Syntax

| Form | R | B |
|---|---|---|
| `<variables><name>value</name></variables>` | yes, **first** `<variables>` block of each file only | yes, **every** `<variables>` block, each subject to filter attributes |
| `<variables><variable name="n" value="v"/></variables>` | no (would define a variable called `variable`) | yes ([3541bc012](https://github.com/batocera-linux/batocera-emulationstation/commit/3541bc012)) |
| Filter attributes on `<variables>` and on each child | ignored | yes (section 5) |
| Reference `${name}` anywhere in a value | yes | yes |
| Unterminated `${` | kept verbatim | same |

### 4.2 Built-in variables

R: `system.name`, `system.theme`, `system.fullName`
(`R:es-app/src/SystemData.cpp loadTheme`).

B (`B:es-app/src/SystemData.cpp:1580-1660`, `B:ThemeData.cpp:757-801`),
values are strings; `true`/`false` and numbers are typed for expressions:

| Name | Value |
|---|---|
| `system.<key>` | every key of the system property map: `name`, `fullName`, `manufacturer`, `theme`, `releaseYear`, `hardwareType`, `command`, `group`, `collection`, `showManual`, `showSaveStates`, `showCheevos`, `showFlags`, `showFavorites`, `showGun`, `showWheel`, `showTrackball`, `showSpinner`, `showParentFolder`, `hasKeyboardMapping`, `isCheevosSupported`, `isNetplaySupported`, `hasfilter`, `filter` |
| `system.cheevos`, `system.netplay`, `system.savestates` | `true`/`false` |
| `system.sortedBy` | hardware type or manufacturer |
| `system.showSystemName`, `system.releaseYearOrNull`, `system.releaseYear` (`Unknown` when 0) | |
| `global.help`, `global.clock`, `global.cheevos`, `global.netplay` | `true`/`false` from settings |
| `global.architecture` | `getArchString()` (section 5.3) |
| `global.cheevos.username`, `global.netplay.username`, `cheevos.username` | |
| `global.language`, `lang` | `system.language` (e.g. `fr_FR`) and its lower-cased 2-letter prefix; default `en` |
| `region` | setting `ThemeRegionName`, default `eu` |
| `screen.width`, `screen.height` (numbers), `screen.ratio` (e.g. `16/9`), `screen.vertical` | render surface |
| `themePath`, `root` | folder of the root theme file |
| `currentPath` | folder of the file being parsed (updated by includes) |
| `settings.<Name>` | every ES setting without a dot in its name |
| `subset.<name>` | selected entry of each subset (section 6) |

MiSTerStation values to define (open questions in section 17):
`system.manufacturer`/`releaseYear`/`hardwareType` need data R's
`es_systems.cfg` does not carry; `lang` needs a language setting;
`screen.*` should be the render surface (640x360 on MiSTer), see 5.3 for
`tinyScreen`.

### 4.3 Semantics and conflicts

| Rule | R | B |
|---|---|---|
| Duplicate definition | **first wins** (`insert`) | **last wins** (`mVariables[key] = val`, [50bce3c1c](https://github.com/batocera-linux/batocera-emulationstation/commit/50bce3c1c8ae6b2f5b592ca37da63d8c5f1b21c7)) |
| Theme variable named like a built-in | built-in wins | theme wins |
| Included file's variable vs including file's | including file wins (parsed first, first wins) | **included file wins** (parsed later), the basis of B's colorset includes |
| Empty value | ignored (not inserted) | inserted as empty |
| Reference to an undefined variable | replaced by empty **and** inserts an empty variable, so a later definition is ignored (kept R quirk) | replaced by empty, nothing inserted |
| Value containing `${`, `=`, `<` or `>` (text form) | `${}` substituted | evaluated as an **expression** (section 10.5) with the typed variables; a string result is stored as is, a number as `std::to_string` (`1.000000`); on a syntax error, plain `${}` substitution (`B:ThemeData.cpp:1181 parseVariable`) |
| `<variable value="...">` | n/a | `${}` substitution only, never evaluated |

The expression rule changes some R-valid values: `<a>${b}</a>` where `b` is
`true` gives `1.000000` in B and `true` in R. Recommendation: B semantics in
the `batocera` dialect (B themes depend on last-wins and on expressions); R
semantics untouched in `retropie`.

### 4.4 Lean design

* Theme variables in a small map with interned keys; built-ins (`system.*`,
  `global.*`, `screen.*`, `settings.*`, `lang`, `region`, paths) resolved
  **lazily** on lookup miss instead of B's pre-insertion of every setting
  for every system (B inserts about 200 strings per system load). Lookup
  order "theme map, then built-in" reproduces B's "theme overrides
  pre-inserted" result.
* Expression variables keep a typed value (number, string) next to the
  string, computed once at definition.
* Load-time only: zero per-frame and per-cursor cost.

## 5. Filter (conditional) attributes

### 5.1 Attributes

Evaluated by `B:ThemeData.cpp:1283 parseFilterAttributes` in this order; the
first failing test drops the node:

| Attribute | Value | Test |
|---|---|---|
| `region` | list (space, tab, CR, LF, comma) | lower-cased; empty or `default` passes; also **registers** a `region` subset entry for each value (side effect, before the test); passes if one item equals `region` (`:1730 parseRegion`) |
| `lang` | list | lower-cased; empty or `default` passes; passes if one item equals the short language (`fr`) or the full one (`fr_fr`) (`:1705 parseLanguage`) |
| `if` | expression | evaluated with the typed variables (section 10.5); 0 fails; a syntax error logs an error and fails |
| `tinyScreen` | `true`/`false` | compared with `isSmallScreen()`: setting `ForceSmallScreen` if set, else width <= 480 or height <= 480 (`B:es-core/src/renderers/Renderer.cpp:1174`) |
| `verticalScreen` | `true`/`false` | compared with height > width |
| `ifHelpPrompts` | `true`/`false` | compared with setting `ShowHelpPrompts` |
| `ifCheevos` | `true`/`false` | compared with variable `system.cheevos` |
| `ifArch` | list split on `,` or `\|` | lower-cased; passes if one equals `getArchString()`; an empty arch string passes |
| `ifNotArch` | list | fails if one equals the arch |
| `ifSubset` | `subset:value1\|value2, other:value` | for each `subset:values` pair: selected value = per-system setting `subset.<folder>.<subset>`, else the global one (`ThemeSystemView`, `ThemeGamelistView`, `ThemeIconSet`, `ThemeColorSet` or `subset.<subset>`), else the subset default (section 6.3); **an empty selection passes the whole attribute**; otherwise fails unless the selection is in the `\|` list |

There is **no `ifNotSubset`** (nor `ifNotLang`...): negation is written with
`if` or by listing the other values. Values other than exactly `true` or
`false` make `tinyScreen`/`verticalScreen`/`ifHelpPrompts`/`ifCheevos`
pass. THEMES.md's example `ifSubset="systemview:...,  iconview=standard"`
uses `=`, which the code does not parse (pairs without `:` are ignored).

### 5.2 Where filters apply

Every node B visits during parsing: root children (version 7), `<include>`,
`<feature>`, `<variables>` and each variable, `<view>` (in `parseView`),
`<customView>`, `<subset>` and its includes, every element in a view, every
property node inside an element, nested child elements, `<storyboard>`
nodes, and the includes scanned for subset defaults. Not on `<theme>`,
`<formatVersion>`, or on properties given as attributes (section 9.1).

### 5.3 MiSTerStation values

* `getArchString()`: B reads `/usr/share/batocera/batocera.arch`, else a
  compile-time name (`x86_64`, `rpi1`...`rpi5`, `rpizero2`...). Proposal:
  `mister` on the DE10-Nano (MiSTer mode), the Batocera board names on
  Raspberry Pi (from `/proc/device-tree/model`, read once at startup) and
  `x86_64`/`x86` on PCs. Open question: B themes list low-power boards in
  `ifArch` to pick lighter variants; `mister` matches none of them.
  Settled on 2026-11-15 (see the
  [theme dialect notes](../../porting/batocera-theme.md), "Environment"):
  every Batocera image writes that file (its SoC name: `bcm2711` on a
  Raspberry Pi 4), so a Pi gets those names and a Batocera installation
  its file; the themes' lists name the PCs and the strongest ARM boards,
  and `mister` falls with the other ARMv7 boards.
* `tinyScreen`: on MiSTer the render surface is 640x360 but the display is
  720p or 1080p; B's rule would select GPi-case (320x240) layouts. Proposal:
  evaluate it on the **output** mode size on MiSTer (render size elsewhere),
  `ForceSmallScreen` overriding. Same reasoning as section 16 (no font
  up-scaling).

### 5.4 Cost

Load time only. Lean design: compile each `if` expression once per XML node
(cached with the DOM, section 3.6) to a small postfix program; evaluate per
system with variable lookups (estimate 0.2 to 2 us per evaluation on the
A9, versus B's string-based evaluator at several us). Resolve per load, not
per node, the settings each filter reads (`ShowHelpPrompts`, subset
selections, arch, screen class). A RetroPie theme never reaches this code.

## 6. Subsets

### 6.1 Declaring

Two forms:

```xml
<!-- any version: attributes on an include -->
<include subset="colorset" name="red" displayName="Red">./colors/red.xml</include>
<include subset="colorset" name="blue">./colors/blue.xml</include>

<!-- version >= 7 only: <subset> element -->
<subset name="systemview" displayName="System view" appliesTo="system">
  <include name="horizontal" displayName="Horizontal">./sv/horizontal.xml</include>
  <include name="vertical">./sv/vertical.xml</include>
</subset>
```

* `B:ThemeData.cpp:1522 parseSubsetElement` rewrites each child include's
  attributes (`subset`, `appliesTo`, `subSetDisplayName` = the subset's
  `displayName`) and calls `parseInclude`.
* `B:ThemeData.cpp:943 parseSubset` (called by `parseInclude` after the
  filters): attributes `subset`, `name`, `displayName` (default `name`),
  `subSetDisplayName` (default variable `subset.<subset>` if defined),
  `appliesTo` (list of view names, split on comma and space). The
  (subset, name) pair is registered once, in encounter order, in
  `mSubsets`. The include is processed only if `name` is the selected entry.
* `region="..."` on any node also registers entries of the `region` subset.

### 6.2 Selection

| Subset | Global setting | Per-system setting |
|---|---|---|
| `colorset` | `ThemeColorSet` | `subset.<folder>.colorset` |
| `iconset` | `ThemeIconSet` | `subset.<folder>.iconset` |
| `menu` | `ThemeMenu` | none |
| `systemview` | `ThemeSystemView` | none |
| `gamelistview` | `ThemeGamelistView` | `subset.<folder>.gamelistview` |
| `region` | `ThemeRegionName` (default `eu`) | none |
| any other `X` | `subset.X` | `subset.<folder>.X` |

`<folder>` is the system's theme folder. When the setting is empty, the
**first registered** entry of the subset is selected (`isFirstSubset`).
Selected names are exported as variable `subset.<subset>`.

### 6.3 Defaults for `ifSubset`

`parseSubsetsDefaults` (`:1491`) scans `<subset>` elements: default = the
`name` of the first child include passing its filters; a `<subset>` failing
its own filters gets the default `undefined`. Used only by `ifSubset` when
no setting selects a value.

### 6.4 UI and persistence (B)

* UI SETTINGS > THEME CONFIGURATION (shown when the theme has subsets or a
  grid view): GAMELIST VIEW STYLE, DEFAULT GRID SIZE, then one option list
  per subset (`getSubSetNames(view)`; subsets with `appliesTo` grouped under
  "gamelist theme options"; label `subSetDisplayName` or `THEME <SUBSET>`;
  entries' `displayName`; `displayName="-"` with one entry renders a
  separator). Per system: gamelist options > VIEW CUSTOMIZATION writes the
  per-system keys (`B:es-app/src/guis/GuiMenu.cpp:3377 openThemeConfiguration`).
* Values are saved per theme set in
  `~/.emulationstation/themesettings/<ThemeSet>.cfg` when switching away
  and restored when switching back.
* Changing a subset reloads the themes.

### 6.5 Conflicts and recommendation

R ignores `subset`/`name` attributes and includes every file: a theme using
subsets renders with all variants stacked in R. Not a RetroPie theme
(detection, section 2.1). Recommendation: implement as specified in the
`batocera` dialect; store the settings under B's key names in
`es_settings.cfg` (R ES preserves unknown keys when it rewrites the file),
and B's per-theme `.cfg` files. Cost: resolved at load; the
selection-per-subset map is built once per system load (not one settings
lookup with string concatenation per include node, as in B).

## 7. Includes

| Topic | R | B (`B:ThemeData.cpp:1094 parseInclude`, `:2779 appendFile`) |
|---|---|---|
| Path | `${}` resolved, relative to the including file | same, plus `$system`/`$language`/`$country` and folder aliases (3.1) |
| Filters and subset | none | filters, then subset selection |
| Empty path | resolved to the folder, then "not found" | skipped silently |
| Missing file | **`ThemeException`**: the system's whole theme is replaced by an empty one | **warning** and skip; for a `$system` path, retries with `default` as the folder, and if the root include resolves that way the system's theme folder becomes `default` |
| Parse error | `ThemeException` | used as far as parsed (3.4) |
| Error message chain | R accumulates `from included file` lines (kept quirk) | warning per file |
| Recursion guard | none (stack overflow, kept quirk; port caps at `MAX_INCLUDE_DEPTH`) | none |
| `currentPath` variable | n/a | updated while the include is parsed |

The missing-include rule is what lets B themes write
`<include>./layouts/${system.theme}.xml</include>` for optional per-system
files. Recommendation: B semantics in `batocera`; the warning should be at
debug level when the path contains `${`, since such includes are optional
by design (B logs one warning per system without a layout file).

## 8. Views

### 8.1 View names

| View | R | B |
|---|---|---|
| `system`, `basic`, `detailed`, `video`, `grid` | yes | yes |
| `gamecarousel` | no (ignored) | gamelist view with a `carousel` of games (`B:es-app/src/views/gamelist/CarouselGameListView.cpp`) |
| `menu` | no | menu theme (section 12) |
| `screen` | no | overlay drawn over everything (section 12.3) |
| `splash` | no | boot and game-launch splash (section 12.4) |

Supported features (`<feature supported>`): R `video`, `carousel`,
`z-index`, `visible`; B adds `gamecarousel` and `manufacturer` (skipped
unless `system.manufacturer` is non-empty). Features accept filters in B.

B's `system` view also takes an `imagegrid` in place of the carousel (the
system view as an image grid: canvas's default layout, found by the theme
sweep). **Port status (2026-11-29): not ported**: the system view reads
no `imagegrid` and draws its carousel (a text carousel for canvas); see
the [follow-ups](../../porting/follow-ups.md).

### 8.2 `<view>` attributes

`extraTransition` (`fade`, `slide`, `fade & slide`, `instant`),
`extraTransitionSpeed` (ms), `extraTransitionDirection` (`horizontal`,
`vertical`): override the system view's extras transition (section 11.1).
Stored per view (`B:ThemeData.cpp:1640 parseView`).

### 8.3 `<theme>` attributes

* `defaultView="name"`: gamelist view used when the user's style is
  `automatic` and that view exists (custom views included).
* `defaultTransition="fade|slide|instant|fade & slide|auto"`: view
  transition used when the user's `TransitionStyle` is `auto`.

### 8.4 Custom views

```xml
<customView name="Boxes" inherits="grid" displayName="Boxes">
  <imagegrid name="gamegrid"><autoLayout>5 3</autoLayout></imagegrid>
</customView>
```

`B:ThemeData.cpp:1594 parseCustomView`, `:1562 parseCustomViewBaseClass`:

* `name` is the view key; `displayName` (default `name`) is shown in the
  view-style menu.
* `inherits`: an existing view (standard or custom) whose elements are
  **copied** into the new view at that moment (recursively, depth first,
  with a cycle guard); `baseType` ends up as the **root** ancestor. A
  custom view without `inherits` has an empty base and behaves as `basic`.
* Later `<view name="X">` blocks are also applied to every custom view
  whose `baseType` is `X` (`B:ThemeData.cpp:1247 parseViewElement`).
* `<customView name="a, b">` without `inherits`: patches the existing views
  `a` and `b` (any of them, standard ones included) without marking them
  custom. B's carbon uses this to style the help of every view at once.
* View selection (`B:es-app/src/views/ViewController.cpp:718-880`): a custom
  view is instantiated as its base type's class, but every element lookup
  uses the custom name.
* Views keep insertion order (B's `UnsortedViewMap`), R sorts them
  (`std::map`); only the menu listing order depends on it.

Lean design: copy-on-write elements (`Rc` shared until patched) instead of
deep copies of every base element per custom view and per system.

### 8.5 View selection and menu (conflicts)

| Topic | R | B | Recommendation |
|---|---|---|---|
| Forced `GamelistViewStyle` missing from the theme | uses the forced view with ES defaults | falls back to automatic (C-VC1) | R |
| `automatic` | video if the theme has `video` and a game has a video, else detailed if a thumbnail exists, else basic | theme `defaultView` first, per-system `<system>.defaultView` setting, then the same scan with a "never upgrade to video" twist | R scan; `defaultView` and per-system override only in `batocera` |
| View style menu | fixed list automatic/basic/detailed/video/grid | automatic + the theme's views, custom ones by `displayName` (C-UI1) | R list, plus custom views appended in `batocera` |
| `DefaultGridSize`, `<system>.gridSize` | none | grid size override | `batocera` only |

## 9. Elements

### 9.1 Parsing rules

| Rule | R | B (`B:ThemeData.cpp:1937 parseElement`, `:1766 processElement`) |
|---|---|---|
| Unknown element type in a view | `ThemeException` | warning, skipped |
| Element without `name` | `ThemeException` | warning, skipped |
| Unknown property | `ThemeException` | warning, skipped |
| Properties as XML attributes (`<image name="x" pos="0 0">`) | ignored | accepted when the attribute is a property of the type (`extra`, `name` and filter attributes excluded) |
| Element redefined with another type | type overwritten, old properties kept | same, except that a `control` element keeps the type of the element it overrides |
| `extra` | re-read at **every** definition: a redefinition without `extra="true"` turns the extra back into a normal element | only changed when the attribute is present; values `true` (1), `static` (2, system view: not sliding), per-game override (3); types `stackpanel`, `container`, `screenshader`, `clock`, `networkIcon`, `webimage`, `batteryText`, `batteryIcon`, `rectangle` are extras without the attribute |
| `importProperties="other"` | n/a | copies the properties (those valid for this type) and storyboards of element `other` of the same view first |
| Child elements inside an element | `ThemeException` (unknown property) | become themed **children** (any element type; `name` attribute or the type as key) laid out in the parent's client rect, default `pos 0 0`, `size 1 1` |
| `<control>` | n/a | generic override element: properties of whatever element it targets |
| Base classes | n/a | `clock` and `batteryText` inherit `text`, `batteryIcon`, `networkIcon` and `webimage` inherit `image` |
| `<text>` inside `<text>` | property | property if it has no element children, otherwise a child text element |
| `<storyboard>` | `ThemeException` | storyboard (section 11) |
| `<itemTemplate>` in `imagegrid`, `carousel`, `gamecarousel`, `textlist` | `ThemeException` | template parsed as a `control` tree (section 10.6) |
| `<shader>` in any element; `<menuShader>`, `<fadeShader>` in `menuBackground` | n/a | shader children: `path` plus any child as a string uniform (section 13) |
| `imagegrid` `<animate>` | BOOLEAN (disables animations) | renamed to `animateSelection` but stored under the old name: ignored (B bug, fixed: map to `animateSelection`) |

### 9.2 Values

| Type | R | B |
|---|---|---|
| `${}` | substituted | substituted, then `$system`-style substitution if a `$` remains |
| Binding detection | n/a | for STRING, FLOAT, COLOR, BOOLEAN, PATH: a value containing `{`, `:` and `}` anywhere is stored as `<name>_binding` (BOOLEAN also stores `true`, PATH also stores the raw text) |
| NORMALIZED_PAIR | two numbers split at the first space; one number: `ThemeException` "invalid normalized pair" | one number gives both coordinates |
| NORMALIZED_RECT | 2 or 4 numbers, other counts zero | 1, 2 or 4 numbers (1 fills all four) |
| FLOAT | `strtod` (accepts exponents, trailing whitespace) | custom parser: digits and one `.` only, anything else (tab, newline, `e`) returns **0** (B bug, fixed: `strtod`) |
| COLOR | 6 or 8 hex digits, `std::hex` extraction, other lengths throw | HTML color names (lower-case first letter), `transparent`, `#RRGGBB`/`#RRGGBBAA`, bare hex; wrong length: warning and 0. `#RRGGBB` gets **alpha 0** (length test after the `#`; B bug, fixed: alpha FF) |
| BOOLEAN | first character in `1tTyY` | same |
| PATH, file exists | stored | stored |
| PATH, file missing | **stored anyway** (warning) | **not stored**: previous value kept; retried relative to the root theme file for `./` and `~` paths; logged at debug level only |
| PATH `none` | literal path | removes the property |
| Several `<path>` in one element | last wins | last **existing** wins, so a list of candidates works as a fallback chain |
| PATH `{random}`, `{random:image\|thumbnail\|marquee\|fanart\|titleshot}` | n/a | image and video extras of the `system` view only: a random game media of the system (video: `{random}` only) |

The PATH rule is the most consequential parsing conflict: in R an element
whose file is missing has a path and draws nothing; in B it keeps an
earlier path or has none. Code consuming paths must then test `has("path")`
(R's `SystemView::populate` calls `get<std::string>("path")` unguarded on
the `logo` element, an `std::out_of_range` in B semantics).

### 9.3 Element map: new element types

| Type | Properties (type) | Component | Notes |
|---|---|---|---|
| `container` | `pos size x y w h origin visible scale opacity clipChildren scaleOrigin padding zIndex` | `GuiComponent` | auto extra; children in its client rect |
| `control` | `pos size x y w h scale scaleOrigin rotation rotationOrigin opacity zIndex visible offset offsetX offsetY clipChildren clipRect` | (override) | targets an existing element |
| `stackpanel` | `pos size x y w h orientation(str) reverse(bool) separator(float) opacity visible clipChildren zIndex` | `StackPanelComponent` | children laid out in sequence; `separator` < 1 is a fraction of the cross size, else px; `clipChildren` default true |
| `rectangle` | `pos size x y w h color borderColor borderSize(px) roundCorners(px) opacity visible padding clipChildren zIndex` | `RectangleComponent` | fill and border; `opacity` does not modulate the fill (B quirk) |
| `screenshader` | `path pos size visible clipRect zIndex` + any string uniform | `PostProcessShaderComponent` | per-frame post-process (section 13) |
| `shader` | `path` + any string uniform | child of image, video, ninepatch, gridtile | section 13 |
| `clock` | text properties | `ClockComponent` | `%H:%M` or `%I:%M %p` (`ClockMode12`); visibility from `DrawClock` |
| `batteryText` | text properties | `BatteryTextComponent` | battery percentage |
| `batteryIcon` | `incharge full at75 at50 at25 empty` (path) + image | `BatteryIconComponent` | hidden without battery |
| `networkIcon` | `networkIcon planemodeIcon` (path) + image | `NetworkIconComponent` | |
| `webimage` | `path` (URL string) + image | `WebImageComponent` | downloaded to a cache |
| `controllerActivity`, `batteryIndicator` | `pos size itemSpacing horizontalAlignment imagePath gunPath wheelPath color activityColor hotkeyColor networkIcon planemodeIcon incharge full at75 at50 at25 empty visible zIndex` | `ControllerActivityComponent` | `screen` view; element name equals type |
| `gamecarousel` | carousel properties + `imageSource` | `CarouselComponent` | `gamecarousel` view |
| `gameextras` | `path` | `DetailedContainer` | per-game theme overrides (section 10.7) |
| `splash` | `backgroundColor` | `Splash` | `splash` view |
| `menuText`, `menuTextSmall`, `menuGroup`, `menuBackground`, `menuIcons`, `menuGrid`, `menuSwitch`, `menuTextEdit`, `menuSlider`, `menuButton` | section 12.1 | `ThemeMenu` | `menu` view |

### 9.4 Element map: new properties on existing types

Shared by most components (`B:es-core/src/GuiComponent.cpp:775
applyTheme`):

| Property | Type | Flag | Default | Semantics |
|---|---|---|---|---|
| `x`, `y` | float | POSITION | | override one coordinate of `pos` (normalized) |
| `w`, `h` | float | SIZE | | override one dimension of `size` |
| `padding` | rect (l t r b) | always | 0 | all four < 1: normalized to the parent; else px. Shrinks the client rect of children and the content of image, video, text, rating, ninepatch |
| `scale` | float | ROTATION | 1 | scale around `scaleOrigin` |
| `scaleOrigin` | pair | ROTATION | 0.5 0.5 (image, video: 0 0) | |
| `opacity` | float 0..1 | always | 1 | multiplied down the tree (B "ambient opacity") |
| `offset` | pair | POSITION | 0 0 | extra translation, normalized to the **screen** |
| `offsetX`, `offsetY` | float | POSITION | | `offsetX` times screen width; `offsetY` times **parent client height** (B quirk; the getters/setters use the screen) |
| `clipRect` | rect (x y w h) | POSITION | none (reset when absent) | absolute clip in screen fractions |
| `clipChildren` | bool | always | false | clip children to own rect |
| `onclick` | string | always | "" | action on click: gamelist `back options gameoptions launch search savestates favorite random video manual map medias cheevos none`, system view `netplay navigationbar back search launch open random prev next cheevos` |
| `visible` | bool | VISIBLE | | bindable (section 10) |

Per type (B line references in `B:es-core/src/components/`):

* **image** (`ImageComponent.cpp:847 applyTheme`): `minSize` (pair: cover
  and crop), `reflexion` (pair: top and bottom alpha of a mirror below the
  image, French spelling), `reflexionOnFrame` (bool: mirror under the target
  box), `horizontalAlignment` / `verticalAlignment` (left/center/right,
  top/center/bottom: fitted image inside the `maxSize` box; default center),
  `roundCorners` (float: < 1 fraction of max(w,h), else px; ALIGNMENT flag),
  `saturation` (float, default 1; B clamps only the lower bound), `flipX`,
  `flipY` (bool), `autoFade` (bool, default true: fade-in of async loads),
  `linearSmooth` (bool: bilinear magnification), `shared` (bool, default
  true: false gives the element its own texture), `<shader>`. `path`
  extensions: `.gif`/`.apng` animated (synchronous load, no fade), `.m3u`
  image playlist; `{binding}` paths. `default` is also used when the file is
  missing (R: only when the path is empty).
* **text** (`TextComponent.cpp:584`): `glowColor` (reset when absent),
  `glowSize` (px, default 2), `glowOffset` (px pair), `reflexion`,
  `reflexionOnFrame`, `extraTextColor` (color of `[...]` and `(...)`
  segments), `verticalAlignment` (top/center/bottom, default center),
  `multiLine` (`true`/`false`/`auto`), `autoScroll`
  (`horizontal`/`vertical`/`none`), `singleLineScroll` (bool, takes
  precedence over `autoScroll`), `autoScrollDelay` (ms, default 6000),
  `autoScrollSpeed` (ms per px, default 150, minimum 10; the horizontal
  marquee speed ignores it), `emptyTextDefaults` (bool: `Unknown`/`None`
  for empty bound values), `padding`.
* **datetime**: shared properties only; text semantics as text.
* **video** (`VideoComponent.cpp:248`, `VideoVlcComponent.cpp:932`):
  `minSize`, `path` (extras: `{binding}` or file, else `default`),
  `effect` (`bump`, `size`, `slideRight`, `none`; B default **bump**; only
  when `delay` > 0), `roundCorners`, `color`, `linearSmooth`, `saturation`,
  `<shader>`, `snapshotSource` (`image thumbnail marquee fanart titleshot
  boxart cartridge boxback mix`; B default image), `defaultSnapshot`
  (path), `loops` (extra plays then stop; default -1 = forever), `audio`
  (bool, default true), `enabled` (bool, default true).
* **textlist** (`TextListComponent.h:670`): `lines` (fixed row count: row
  height = size.y / lines), `glowColor`, `glowSize`, `glowOffset`,
  `extraTextColor`, `extraTextSelectedColor`, `scrollbarColor`,
  `scrollbarSize` (fraction of screen width, default 0.008),
  `scrollbarCorner` (fraction of bar thickness, default 0.01),
  `scrollbarAlignment` (contains `left`/`top`/`reversed`, `outer`),
  `rotation`, `rotationOrigin`, `<itemTemplate>`. B **drops** R's
  `favoriteIconPath` and `favoriteIconColor`.
* **imagegrid** (`ImageGridComponent.h:798`): `cellProportion` (float,
  default 1), `animateSelection` (bool, default true), `logoBackgroundImage`
  (path), `showVideoAtDelay` (ms: per-tile video), scrollbar properties,
  `imageSource` extended (`image marquee marqueeortext fanart titleshot
  boxart cartridge boxback mix thumbnail`), `scrollDirection` adds
  `horizontalCenter`/`verticalCenter`, `centerSelection` becomes a
  **string** (`true` full, `partial`, else never), `autoLayout` computes a
  zero axis from `cellProportion`, `margin`/`padding` >= 1 are px,
  `<itemTemplate>`. Upstream after 703116c6: `groupBy`, `sortBy` (a
  property name, as in `{game:...}` without the namespace),
  `sortDescending`, `groupBands` (bool), `groupHeight`, `groupSpacing`
  (part of the screen height below 1, else px), `groupsAtStart`,
  `groupsAtEnd` (labels separated by `;`), the text `gridgroup` and
  `<groupTemplate>` (`{group:name}`, `{group:count}`), see the
  [rendering notes](../../porting/batocera-theme-rendering.md).
* **gridtile** (`GridTileComponent.cpp:551`): `selectionMode`
  (`full`/`image`), `imageSizeMode` (`maxSize`/`minSize`/`size`),
  `reflexion`, `padding` becomes a rect; sub-elements addressed by name in
  the grid's view: `gridtile.image`, `gridtile.marquee`, `gridtile.favorite`,
  `gridtile.cheevos`, `gridtile.overlay`, `gridtile.text` (also text
  `gridtile`), `gridtile.background` (also ninepatch `gridtile`),
  `gridtile.video` (also video `gridtile`), each with `:selected` and
  `:videoplaying` state variants mixed linearly with the selection zoom.
* **carousel** (system) and **gamecarousel** (`CarouselComponent.cpp:549`):
  `logoPos` (pair, absolute logo row position), `minLogoOpacity` (float,
  default 0.5), `scaledLogoSpacing` (float), `transitionSpeed` (ms, default
  500), `defaultTransition` (`auto instant fade slide "fade & slide"`),
  `systemInfoDelay` (ms), `systemInfoCountOnly` (bool), `imageSource`
  (gamecarousel), `<itemTemplate>`, `visible`.
* **rating** (`RatingComponent.cpp:199`): `unfilledColor`, `value`
  (0..1, default 0.5), `horizontalAlignment` (only `right` differs from
  left), `padding`, shared properties.
* **ninepatch**: `color`, `centerColor`, `edgeColor`, `cornerSize` (px,
  default 16 16), `animateColor`, `animateColorTime`, `padding`, shared
  properties (R themes only the path).
* **helpsystem** (`HelpStyle.cpp`): `glowColor`, `glowSize`, `glowOffset`,
  icon overrides `iconUpDown iconLeftRight iconUpDownLeftRight iconA iconB
  iconX iconY iconL iconR iconStart iconSelect iconF1`.
* **sound**: B loads with SDL_mixer (any format it decodes); R `SDL_LoadWAV`.

### 9.5 Lean design

* New properties live in an optional per-component extension struct
  (`Option<Box<...>>`) allocated only when the theme sets one: a component
  themed by a RetroPie theme grows by one pointer and pays one `None` test
  per draw.
* Element and property names stay `&'static str` keys of an extended
  element map selected by dialect; the `retropie` map is the current one,
  byte for byte, so strict parsing is unchanged.
* Shared elements across systems: in the `batocera` dialect, hash-cons
  identical `ThemeElement`s after each system load (estimate: a B theme
  defining about 15 views with 50 elements of 10 properties is 300 to
  500 KB per system, 27 to 45 MB for 90 systems without sharing, about
  1 to 2 MB with it).

## 10. Bindings and expressions (dynamic variables)

### 10.1 Syntax

`{namespace:path}` inside a STRING, FLOAT, COLOR, BOOLEAN or PATH property
(section 9.2). Paths can be chained through objects (`{game:system:name}`).
A property is either a bare binding (`{game:image}`) or an expression
mixing text, bindings and operators (`{game:rating} > 0.5 ? 'FF0000' :
'00FF00'`).

### 10.2 Namespaces (`B:es-core/src/BindingManager.cpp`)

Resolution order for a game: `game`, its system, `global`, `settings`[^batocera-binding-manager].

| Namespace | Keys |
|---|---|
| `game` (`B:es-app/src/FileData.cpp:1881 getProperty`) | `name rom stem path image thumbnail video marquee favorite hidden kidGame gunGame wheelGame trackballGame spinnerGame cheevos genre hasKeyboardMapping systemName fullName fullNameNoFavorite fullNameNoTags nameShort nameExtra collection system directory type stars folder isFolder virtualfolder placeholder playerCount hasManual hasSaveState releaseYear` and every metadata key (typed: path, int, float rating, bool, date `%Y%m%d`, time `%Y%m%dT%H%M%S`) |
| `system` (`B:es-app/src/SystemData.cpp:2223`) | the system map of section 4.2, `ascollection`, `random` (object: `image thumbnail marquee fanart titleshot video`), `image`/`logo` (this system's logo path), `subSystems`, `total`, `played`, `favorites`, `hidden`, `gamesPlayed`, `mostPlayed`, `gameTime`, `lastPlayedDate` |
| `binding` | alias of `system` |
| `collection` | rewritten to `game:collection` |
| `global` | `help clock architecture cheevos cheevosUser netplay netplay.username ip network battery batteryLevel screenWidth width screenHeight height screenRatio ratio vertical` |
| `settings` | any setting by name (undocumented) |
| `grid` and element tags | inside item templates: `label`, `h`, `y`, and the properties of named template children (`{tag:prop}`) |

Unresolved namespaces stay verbatim in the text.

### 10.3 Evaluation

* Only **extras** (and their children, item templates and the splash) are
  bound; built-in elements (`md_*`, `logo`, `gamelist`) never are, even if
  their value contains `{...}` (`BindingManager::updateBindings` returns
  for BUILTIN).
* Triggers: gamelist cursor change (basic, detailed, grid, gamecarousel
  views; **not the video view**, a B bug, fixed), system view cursor change
  (selected system only), carousel logo creation, textlist template rows
  (lazily, once per entry), grid tile load, game splash creation, per-game
  extras. **Never per frame.**
* Assignment by property type: strings are evaluated as expressions unless
  the value is a single binding; numbers and colors likewise; booleans:
  `1`/`0`, else evaluated; a single path binding as a boolean is **false**
  (`<visible>{game:image}</visible>` never shows; THEMES_BINDINGS.md
  recommends `exists({game:image})`: kept quirk, documented).
* Display substitution: strings raw; booleans `YES`/`NO` (translated);
  floats `std::to_string` (`0.500000`); with `emptyTextDefaults`, empty
  becomes `Unknown` and `0` becomes `None`.

### 10.4 `visible` and `enabled`

`visible` is a bindable BOOLEAN. Storyboard animations take
`enabled="expression"`, re-evaluated at each binding pass.

### 10.5 Expression language (`B:es-core/src/utils/MathExpr.cpp`)

Used[^batocera-math-expr] by bindings, `if` attributes and expression variables:

* Literals: numbers, `'...'`/`"..."` strings (no escapes), `true`/`false`,
  bare HTML colors for color properties.
* Variables: `name.with.dots`, `${name}`, `{ns:path}` (bindings substitute
  values before evaluation).
* Operators by precedence: `||`/`or`, `&&`/`and`, comparisons
  `> >= < <= == !=` (string comparison when the left operand is a string),
  `<< >>`, `+ -` (`+` concatenates strings), `* /` (division by 0 gives 0),
  `^` (power), unary `! - +`; ternary `c ? a : b` (nestable; a string
  condition is false).
* Functions, callable as `f(x)` or `x.f()`: files `exists isdirectory
  getextension filename stem directory filesize filesizekb filesizemb
  firstfile` (each **stats** the file system); strings `empty lower upper
  trim proper tointeger toboolean translate contains startswith endswith
  inlist translatelist default`; math `min max clamp tostring`; dates `year
  month day date elapsed time expandseconds formatseconds`.

### 10.6 Item templates

`<itemTemplate>` in `textlist`, `imagegrid`, `carousel`, `gamecarousel`:
a `control` tree instantiated per visible item, bound to the item (game or
system), with `activate`/`deactivate` storyboards. Replaces the built-in
row, tile or logo drawing.

### 10.7 Per-game extras

`<gameextras name="..."><path>folder or {expression}</path></gameextras>`
in a gamelist view: on each selection, `<path>` itself if it is an `.xml`,
else `<path>/<stem>.xml`, `<path>/<crc32>.xml`, `<path>/<stem>/theme.xml`,
`<path>/<crc32>/theme.xml`; the view's theme is cloned and the file appended
with its extras marked per-game (`B:DetailedContainer.cpp:786
loadThemedExtras`)[^batocera-detailed-container].

### 10.8 Lean design and cost

* Compile each binding expression once at `applyTheme` (tokens, binding
  references resolved to property ids); keep a per-view list of bound
  components so a cursor change visits only those (B walks every extra).
* Per cursor change: evaluation cost estimate 1 to 10 us per bound property,
  plus memoized file tests: `exists()`/`filesize()` results cached per path
  for the duration of one binding pass, `{game:hasManual}` from the
  gamelist data when possible; `{global:ip}`, battery and network values
  cached with a time-to-live (B queries them at every evaluation).
* Per-game extras: list each `gameextras` folder **once** when the view is
  themed (one `readdir`) and test membership in memory: zero stats per
  cursor move instead of B's up to four; parse with the DOM cache, LRU of a
  few files.
* Item templates: instantiate only visible rows and recycle them when
  scrolling (pool), bind once per entry: no allocation per frame.
* Per frame: nothing. A bound value that does not change produces the same
  display list, so the software renderer redraws nothing.

## 11. Storyboards and animations

### 11.1 Syntax (`B:es-core/src/anim/ThemeStoryboard.cpp:72 fromXmlNode`)[^batocera-storyboard]

```xml
<storyboard event="activate" repeat="forever" repeatAt="1000">
  <animation property="opacity" from="0" to="1" begin="0" duration="350"
             mode="easeOut" repeat="1" autoReverse="false" enabled="true"/>
  <sound path="./select.wav" begin="0"/>
</storyboard>
```

* Allowed in any element. One storyboard per event per element; a later one
  replaces it; an empty `<storyboard event="x"/>` deletes an inherited one.
* Storyboard attributes (`${}` resolved): `event` (default ""), `repeat`
  (`forever`/`infinite` = 0 = forever, `none`/empty = 1, else a count),
  `repeatAt` (ms). B bug: any `repeatAt` forces infinite repeat (an
  assignment in a condition); fixed: `repeatAt` only sets the restart time.
* `<animation>`: `property` (any property of the element type; `shader.*`
  for uniforms), `from`, `to` (`${}` resolved, parsed with the property's
  type; missing ones are read from the component when the animation starts),
  `begin` and `duration` (ms), `repeat`, `autoReverse`, `mode` or
  `easingMode`, `enabled` (expression allowed).
* `<sound>`: `path`, `begin`/`at`, `duration`, `repeat`, `autoReverse`.
* Interpolation: float lerp; color mix; pair and rect per component;
  string, path, bool and sound switch at the end (THEMES.md says strings
  and booleans can't be animated; the code can).
* Easing: `linear`, `easeIn` (t^2), `easeInCubic`, `easeInQuint`,
  `easeOut`, `easeOutCubic`, `easeOutQuint`, `easeInOut`, `bump`
  (sin(pi t/2) + sin(pi t)/2, overshoots); unknown names are linear.
* Timing (`StoryboardAnimator.cpp`): frames with an elapsed time above
  500 ms are ignored; at the start, initial values of animated properties
  are saved and restored on stop. B bug: a storyboard containing a disabled
  animation never ends (keeps the power saver paused); fixed: disabled
  animations count as finished.

### 11.2 Events

| Event | Where | When |
|---|---|---|
| `""` (no event) | any element | at theme application, restarted on every `onShow` (system view: every cursor change) |
| `activate` / `deactivate` | carousel logos, grid tiles, textlist templates, detail panel components | cursor arrives / leaves |
| `activateNext`, `activatePrev`, `deactivateNext`, `deactivatePrev` | detail panel components | direction of the move |
| `open` | detail panel components | first display of the panel |
| `scroll` | carousel logos and tile children not activated | each move |
| `snapshot` (THEMES.md: `staticImage`) | video snapshot image | B bug: never started; fixed: run it, accept both names |

With activation storyboards, B builds a new detail panel per selection
and keeps up to five alive during transitions
(`B:DetailedContainer.cpp:1393-1415`).

### 11.3 Lean design and cost

* Animators live in a per-window "active" list; an element without a
  running storyboard costs nothing. When the list is empty the frame is
  idle again (the software renderer presents nothing).
* While running, cost = redraw of the animated area each frame. Estimate at
  640x360: a 200x100 logo fading is about 20,000 px x 20 cycles = 0.4 M
  cycles, 0.5 ms per frame; a full-screen scale-in is a full redraw (4 to
  9 ms).
* Infinite storyboards defeat idle forever (B keeps the power saver paused).
  Proposal: run them, but let the software renderer cap their update rate
  (30 Hz) and offer a setting to disable infinite storyboards; B's carbon
  itself exposes a `storyboards` subset for that purpose.
* Detail-panel duplication: recycle panels from a pool of B's maximum size
  instead of allocating one per selection.

## 12. Menu, screen and splash theming

### 12.1 `<view name="menu">` (`B:ThemeData.cpp:2436 ThemeMenu`)

Built lazily from the default theme, reset on theme change. Defaults equal
R's hard-coded menu look, so a theme without a `menu` view looks like ES.

| Element (type) | Properties | Default (R's constant) |
|---|---|---|
| `menubg` (menuBackground) | `path` (frame), `fadePath` (full-screen overlay), `color`, `centerColor`, `cornerSize`, `scrollbarColor`, `scrollbarSize`, `scrollbarCorner`, `scrollbarAlignment`, `<fadeShader>`, `<menuShader>` | `:/frame.png`, `:/scroll_gradient.png`, FFFFFFFF, 16 16, no scrollbar |
| `menutitle` (menuText) | `fontPath`, `fontSize`, `color`, `selectorColor` | large font, 555555FF |
| `menufooter` (menuText) | font, `color`, `selectorColor` | small font, C6C6C6FF |
| `menutext` (menuText) | font, `color`, `separatorColor`, `selectedColor`, `selectorColor`, `selectorColorEnd`, `selectorGradientType` | medium font, 777777FF, C6C7C6FF, FFFFFFFF, 878787FF |
| `menutextsmall` (menuTextSmall) | font, `color` (B also writes `selectedColor`/`selectorColor` into the *text* fields: B bug, fixed) | small font, 777777FF |
| `menugroup` (menuGroup) | font, `color`, `backgroundColor`, `separatorColor`, `lineSpacing`, `visible`, `alignment` | group headers hidden unless themed |
| `menugrid` (menuGrid) | `separatorColor` | |
| `menubutton` (menuButton) | `path`, `filledPath`, `cornerSize` | `:/button.png`, `:/button_filled.png` |
| `menutextedit` (menuTextEdit) | `active`, `inactive` | ES ninepatches |
| `menuswitch` (menuSwitch) | `pathOn`, `pathOff` | `:/on.svg`, `:/off.svg` |
| `menuslider` (menuSlider) | `path` (knob) | `:/slider_knob.svg` |
| `menuicons` (menuIcons) | `iconSystem iconUpdates iconControllers iconGames iconUI iconSound iconNetwork iconScraper iconAdvanced iconQuit` and any other name | no icons |

A `helpsystem` in the `menu` view is documented but not read by B; menus use
the default theme's `system` help (C-HS1). Recommendation: honour it (B
bug, fixed) and otherwise keep R's help rules.

Cost: computed once per theme change; zero per frame.

### 12.2 Help

`helpsystem` extensions of 9.4. Recommendation: R's choice of which
theme's help applies (C-HS1 not adopted).

### 12.3 `<view name="screen">` (`B:es-core/src/Window.cpp:1275 onThemeChanged`)

Extras drawn over everything (after the GUI stack and notifications, hidden
during the screen saver), updated every frame; plus `text clock` (default
small font 777777FF at the top right, or the `system` help colors),
`controllerActivity` and `batteryIndicator`; `menubg fadePath` as a
full-screen overlay. Lean design: the clock changes text once a minute (B
re-renders every second); an unchanged overlay leaves the display list
unchanged, so the dirty-rect renderer redraws nothing.

### 12.4 Splash

`<set>/splash.xml` (boot) and `<set>/gamesplash.xml` (launch), fallback to
resources, loaded with `loadFile("splash")`: `splash splash`
(`backgroundColor`), `image background` (bindable for the launched game),
`text label`, `image progressbar`, `image progressbar:active`, extras.
R draws a fixed loading screen. `batocera` only; load time only.

## 13. Shaders and effects on the software renderer

### 13.1 What Batocera has

Shader files ship in `resources/shaders/`[^batocera-shaders] as
RetroArch-style GLSL, uniforms set by name from theme properties:

| File | Effect | Taps per pixel | Passes |
|---|---|---|---|
| `blur.glsl` | circular blur, `blur` radius | 1 + int(1.4 b)(int(b) - 1): 9 (default), 29 (b=5), 127 (b=10) | 1 |
| `kawase_blur_5pass.glslp`, `kawase_blur_9pass.glslp` (+ `kawase/kawase0..7.glsl`) | dual-filter Kawase blur | 4 bilinear (16 texels) | 5 or 9, all at full size |
| `grayscale.glsl` | luma, optional `colorize` tint | 1 | 1 |
| `negative.glsl` | 1 - rgb, optional `saturation` | 1 | 1 |
| `scanlines.glsl` | every other output row at half brightness | 1 | 1 |
| `pixelate.glsl` | snap to a `pixelSize` grid | 1 | 1 |
| `crt.glsl` | crt-pi style: coordinate warp, scanlines, shadow mask, gamma | 1 bilinear + math (`pow`) | 1 |
| `shadow.glsl` | drop shadow of an image's alpha | 8 | 1 |
| `border.glsl` | rounded-rectangle distance field: border, inner and outer shadow | 3 to 7 | 1 |
| `vscrolleffect.glsl` | alpha fade at the top and bottom 4 px of vertically scrolling text | 1 | 1 |

Theme hooks (`B:ThemeData.cpp:2090-2130`, `:2843 parseCustomShader`):
`screenshader` elements, `<shader>` children of image/video/ninepatch/
gridtile, `<menuShader>` and `<fadeShader>` in `menubg`. Themes can ship
**any** GLSL file. Built-in uses: `vscrolleffect` (scrolling text),
`border` (rectangle). Effects implemented outside shader files: image
`saturation` and `roundCorners` (default fragment shader uniforms, or a
stencil for corners), `reflexion` (second quad), text `glowColor` (the text
redrawn 1 + 8 x glowSize times at integer offsets), `linearSmooth`
(texture filter).

When they run in B (GL):

| Effect | Runs |
|---|---|
| `screenshader` (`PostProcessShaderComponent.cpp:10`) | **every frame**: copy region, passes, create and destroy a texture |
| `fadeShader` (`Window.cpp:631`) | **once** per menu opening on the whole screen; the GUI below the menu is then not rendered (frozen) |
| `menuShader` on menu frames (`NinePatchComponent.cpp:147`) | once per frame instance; **every frame** for popups (info, volume, busy, notifications) |
| image `<shader>`, saturation, round corners, reflection, glow, vscrolleffect | every draw |

On its GL 2.1 and GLES 1.0 renderers B silently drops custom shaders,
screenshaders, menu blur and saturation, and uses a stencil for corners:
precedent for degradation.

### 13.2 MiSTerStation facts that shape the design

* Software renderer (`src/core/renderer/software.rs`): display list
  compared with the previous frame, **one union dirty rectangle**, replay
  of every command clipped to it, then present; an unchanged frame presents
  nothing (idle is about 0 CPU). Scalar fixed-point rasterizer,
  single-threaded (textures are `Rc`/`RefCell`).
* Present (`src/core/backend/fbdev.rs` `Blitter::blit`): on MiSTer the
  framebuffer is XRGB8888 (`fb_cmd1 8888`), so the present of each dirty
  row is a memcpy (`Converter::Copy32`). Every dirty pixel already streams
  through the CPU once, from the shadow frame to the framebuffer.
* Render size on MiSTer: 640x360, scaled 2x/3x by the FPGA
  (`src/app/mister/framebuffer.rs`). The "lower internal resolution" option
  is already the default: every per-pixel cost below is a quarter of the
  720p figure.
* **NEON is not enabled today**: `.cargo/config.toml` relies on
  `target-cpu=cortex-a9`, but the `armv7-unknown-linux-musleabihf` target
  spec contains `-neon`, which wins; loops compile scalar, and auto-vectorize
  only with `-C target-feature=+neon` (an "unstable feature" warning on
  stable) or the `thumbv7neon-unknown-linux-musleabihf` target (tier 3).
  `core::arch::arm` NEON intrinsics are unstable. Stable routes: `+neon`
  auto-vectorization, `asm!`, or a small C kernel behind a feature flag
  (like the FFmpeg build). This affects the whole renderer, not only
  effects.
* MaxVRAM (100 MB default) counts each texture's base level; mip levels
  (up to +33 %) are not counted today.
* MiSTer FPGA scaler (Main_MiSTer[^main-mister]): `/dev/MiSTer_cmd` accepts
  `fb_cmd0/1/2`, `video_mode`, `load_core`, `screenshot`, `volume`, **no
  filter, scanline or shadow-mask command**; the menu core's OSD has no
  video-processing page. Filters and masks for the menu core come from
  `MENU_scaler.cfg`/`MENU_shmask.cfg` or `MiSTer.ini` (`[MENU]` section:
  `vfilter_default`, `vfilter_vertical_default`, `vfilter_scanlines_default`,
  `shmask_default`, `shmask_mode_default`, `preset_default`), read when the
  menu core starts. They are programmed for the menu core like any core and
  the Linux framebuffer is scanned out through the scaler, so they very
  likely apply to MiSTerStation's image: **to be confirmed on hardware**
  (whether the menu core enables the dedicated scanline filter slot is also
  unknown). They are a user setting, not a per-theme runtime switch.
* Main_MiSTer pins itself to core 1; MiSTerStation started from Scripts
  inherits both cores.

### 13.3 Techniques

1. **Fuse into the present**: pointwise effects `fb[x,y] = f(frame[x,y],
   x, y)` (scanlines, grayscale, negative, tint, saturation, brightness or
   gamma lookup table, vignette from separable `fx[x] * fy[y]` tables,
   mask patterns) applied in `Converter::convert_row` on the dirty rows
   only. No extra memory pass, the shadow frame stays clean (dirty-rect
   replay stays correct), idle stays 0. A region-limited effect is a
   per-row rectangle list checked in the same loop.
2. **NEON fixed-point kernels** (after enabling NEON): u8/u16 lanes, 0.5 to
   2 cycles per pixel; they speed compute-bound kernels 4 to 8x but do not
   help passes that stream a whole frame through DDR, hence 1.
3. **Separable running-sum box blur at 1/4 resolution**: downsample,
   3 x (horizontal + vertical) box passes (cost independent of radius; three
   boxes approximate a gaussian, and the result approximates Kawase),
   bilinear upsample; computed **once** on a frozen frame and cached.
4. **Two cores for one-off passes**: horizontal passes split by rows,
   vertical by columns (`std::thread::scope` on plain slices): 1.8 to 2x on
   compute-bound work, 1.1 to 1.5x on DDR-bound work. Not per frame.
5. **Lower internal resolution plus FPGA upscale**: already the default on
   MiSTer; FPGA filters and shadow masks give scanline and CRT looks at
   output resolution for 0 CPU (user setting).
6. **Graceful degradation**: map B's bundled shader paths (`:/shaders/...`)
   to native kernels; ignore any other GLSL on the software renderer (B's
   own GL 2.1 behaviour); an effect that can't fit the frame budget is
   skipped (rendered without it), never allowed to slow the UI. Order of
   preference: bake or cache, fuse into present, per-dirty-region kernel,
   skip.

### 13.4 Per-effect costs and design (estimates, one A9 core)

"Naive" = B's GL semantics ported literally, every frame, at 1280x720
(921,600 px); 640x360 is about a quarter. Arithmetic in the research notes
behind this section: full read+write pass over a 720p RGBA frame = 7.4 MB =
12 to 25 ms; 60 Hz budget 16.7 ms.

| Effect | What it does | Naive, per frame, 720p | Lean design | Lean cost | Technique |
|---|---|---|---|---|---|
| `screenshader` grayscale / negative / tint (full screen) | per-pixel color transform | about 29 ms | fused into present | +1.7 ms per full-screen dirty frame with NEON (+14 ms scalar); 360p +0.4 ms (+3.5 ms); idle 0 | 1, 2 |
| `screenshader` scanlines | half brightness on alternate rows | 12 to 25 ms (memory-bound) | software: fused into present (rows of the 360p surface become 2 or 3 output rows thick); preferred on MiSTer: FPGA scanline/vertical filter (`[MENU]` ini), effect skipped by MiSTerStation | fused: about +0.1 ms (360p, NEON); FPGA: 0 | 1, 5 |
| `screenshader` crt | warp + scanlines + mask + gamma | about 350 ms (3 fps) | warp is not pointwise: **unsupported on the software renderer** (drawn without it); suggest FPGA shadow mask + scanlines; mask+gamma part could be fused (LUT) if wanted | 0 | 5, 6 |
| `screenshader` pixelate | snap to a block grid | about 17 ms | fused into present, reading the block's representative pixel from the shadow frame; dirty rect expanded to block boundaries | about +1 ms (360p) when dirty | 1 |
| `screenshader` blur (region, per frame) | blur behind a panel | 0.7 to 0.8 s | per-region post-process command: recomputed only when what is drawn under the region (plus radius) changed, else cached; 1/4-res running-sum blur | popup 400x120 at 720p: 0.5 to 1.5 ms, only when invalidated | 3, 6 |
| `fadeShader` menu background blur (kawase 5/9 pass) | blurred frozen screen behind menus | 0.37 / 0.66 s per frame if per frame | once at menu opening on the frozen frame: downsample to 320x180, box blur, upsample to a cached texture (counted in MaxVRAM); B's "GUI below frozen" behaviour kept | 360p: 5 to 15 ms once (one frame); 720p: 15 to 46 ms once (10 to 30 ms on two cores); 0 per frame after; cache 0.92 MB (360p) | 3, 4 |
| `menuShader` on menu frames | blurred area behind a menu frame | 0.37 s per frame for popups | once per frame instance, cached; popups too (B recomputes popups every frame): recompute only when invalidated (3rd row) and skip under budget pressure | as above | 3, 6 |
| image `saturation` | luma mix | 1.2 ms per draw (300x400) | baked once into a texture variant at **display size**, keyed (path, saturation), counted in MaxVRAM; per-draw path only when a storyboard animates it | bake: about 6 ms once for 600x800 source, 120 KB at display size; 0 per draw | 2 (bake) |
| image `roundCorners`, rectangle `roundCorners`/`borderSize` (`border.glsl`) | rounded mask, border bands | 6 ms per 400x300 draw (distance field) | per-row span table for the r corner rows, analytic coverage of 1 or 2 edge pixels; border bands and shadow falloff from 1D tables | about 0 extra per draw, 0 memory | draw-time |
| image/text `reflexion` | mirrored copy with alpha gradient | 3 ms per 300x400 draw | one extra quad as in B, drawn only when dirty; compute the vertical-only gradient per row instead of per pixel | 1 image draw, only when dirty | draw-time |
| text `glowColor` | outline from 1 + 8g text redraws | about 4 ms per 400x40 text (g=2) | baked once into an alpha layer ((w+2g)(h+2g) bytes; "over" compositing of the copies is associative, so the result is exact up to rounding), invalidated on text or style change | 18 KB, 1 draw instead of 17 (about 0.2 ms vs 3 to 4 ms) | bake |
| `shadow.glsl` on an image | blurred alpha shadow | 12 ms per 300x400 draw | baked alpha mask | 124 KB, one tinted draw | bake |
| `vscrolleffect` | top/bottom fade of scrolling text | about 0.1 ms | per-row alpha factor on glyph quads near the clip edges | about 0 | draw-time |
| `linearSmooth` | bilinear magnification | 35 ms vs 14 ms (full-screen magnify) | bilinear in `rect()` for flagged textures, only when dirty (minification already uses box-filtered mips); nearest if over budget | 2 to 3x a nearest draw, only when dirty | 2, 6 |
| custom theme GLSL (`<shader>`, unknown `screenshader`) | arbitrary | n/a | ignored on the software renderer | 0 | 6 |
| animated GIF / APNG / `.m3u` image playlists | frame sequence | decode per frame | decode frames lazily, keep current + next only, frames counted in MaxVRAM; timer-driven, dirty only on frame change | per frame change: one image draw | draw-time |
| system view cross-fade (`fade` transition in auto mode) | blend two layers | full-screen per frame | inherent to any fade (ES's fade-through-black also redraws the screen); only during the transition | 4 to 9 ms per frame at 360p for 350 to 500 ms | n/a |

Rules: never a per-frame full-screen pass on the software renderer; never a
change that makes a static screen dirty; every cache counted in MaxVRAM
(mips included once fixed).

### 13.5 GL and GLES (Raspberry Pi)

The `gl` backend already compiles GLSL programs, so B's shader files run as
they are. Keep B's "once" cases cached, and replace B's per-frame texture
and FBO creation (`PostProcessShaderComponent::render`, multi-pass
`postProcessShader`) by persistent targets. Bound the cost: Kawase passes at
half resolution, at most 5; screenshaders only on regions that changed when
the backend can tell (static screens stay unredrawn). Without FBO support,
degrade like B (no post-process).

### 13.6 Carbon

RetroPie carbon uses none of these effects, so
[carbon-extended](carbon-extended.md) uses none either:
its rendering must stay identical.

## 14. Cost model per extension

Guarantee for RetroPie themes: same parse passes, same allocations, same
per-frame work as today; new code is reached only through the `batocera`
dialect or through optional extension structs that stay `None`.

| Extension | Parse time (per system load) | Per cursor change | Per frame | Leanest design |
|---|---|---|---|---|
| Dialect detection | version already read; attribute-list check per visited node (< 0.1 ms) | 0 | 0 | cached per root file |
| Variables, built-ins | map insertions; lazy built-ins | 0 | 0 | 4.4 |
| Expression variables, `if` | compile once per node, evaluate per system (0.2 to 2 us each) | 0 | 0 | 5.4 |
| Filters (`lang`, `region`, `ifArch`, `tinyScreen`, `ifHelpPrompts`, `ifCheevos`, `verticalScreen`) | one comparison against values computed once per load | 0 | 0 | 5.4 |
| Subsets, `ifSubset` | selection map built once per load | 0 | 0 | 6.5 |
| Includes (optional, missing) | one stat per include (as R) | 0 | 0 | DOM cache (3.6) |
| Custom views | copy-on-write elements | 0 | 0 | 8.4 |
| New views (`menu`, `screen`, `splash`, `gamecarousel`) | parse | 0 | `screen`: only when its content changes | 12 |
| New element types and properties | parse into extension structs | 0 | a `None` test per draw when unused | 9.5 |
| Bindings and expressions | compile at apply | 1 to 10 us per bound property, memoized file tests | 0 | 10.8 |
| Item templates | parse | bind on reuse of a pooled row | 0 unless visible content changes | 10.8 |
| Per-game extras | `readdir` once per folder | in-memory lookup, parse on hit (cached) | 0 | 10.8 |
| Storyboards | parse | start animators | only while running, cost of the animated area | 11.3 |
| Menu theme | once per theme change | 0 | 0 | 12.1 |
| Scrollbars | parse | show | fade frames only (1.5 s visible, 0.35 s fade) | dirty only during fade |
| Clock, battery, network indicators | parse | 0 | text change once a minute; battery and network polled every few seconds off the UI thread | 12.3 |
| Theme music (`sound directory`/`bgsound`) | parse | playlist change | audio decode (estimate several % of one A9 core for MP3/OGG) | default off on MiSTer |
| `webimage` | parse | download once, cached | 0 | async |
| `{random}` system extras | list games with media once per system (cached) | pick | 0 | cache |
| Shaders and effects | parse | 0 | section 13 | section 13 |

## 15. Batocera bugs and quirks: what to keep

| B behaviour | Class | Decision |
|---|---|---|
| `#RRGGBB` gets alpha 0 | bug (B's own length test) | fix: alpha FF |
| FLOAT parser returns 0 on tab, newline, exponent | bug | fix: `strtod` |
| XML parse errors ignored (partial document) | bug | fix (3.4) |
| imagegrid `animate` silently ignored | bug | fix: map to `animateSelection` |
| `repeatAt` forces infinite repeat | bug | fix (ask if a theme relies on it: B's carbon must be checked) |
| storyboard with a disabled animation never ends | bug (hang of the power saver) | fix |
| `snapshot`/`staticImage` storyboard never runs | bug (docs vs code) | fix, accept both names |
| video view extras not re-bound on cursor change | bug | fix |
| `menutextsmall` `selectorColor` written into the text fields | bug | fix |
| `menu` view `helpsystem` documented but unread | bug | fix |
| gridtile normalized `padding` multiplied by a no-op operator | bug | fix |
| `Math::clamp` enforcing only the lower bound (saturation > 1, `autoScrollDelay`) | bug or quirk (over-saturation might be used) | open question |
| `offsetY` relative to parent height while `offset`/`offsetX` use the screen | quirk (themes are tuned to it) | keep |
| `<visible>{game:x}</visible>` always false for a single path binding | quirk (documented workaround `exists()`) | keep |
| `{system:random:*}` sticks to the first media type asked | quirk | keep |
| `{global:netplay}` is a string | quirk | keep |
| `next-pixel`/`alekfull` theme-name hack | quirk | keep (`batocera` only) |
| `region` filter registering subset entries as a side effect | quirk (feeds the region menu) | keep |

## 16. Conflicts with RetroPie semantics

Recommendation codes: **R** = ES behaviour in both dialects; **B-ext** =
B's behaviour in the `batocera` dialect only, because it only enables
something R ignores or is a new element; **dialect** = parse rule switched
by dialect.

### 16.1 Parsing

| # | Topic | R | B | Rec. |
|---|---|---|---|---|
| P1 | Variable redefinition | first wins | last wins | dialect |
| P2 | Theme variable vs built-in | built-in wins | theme wins | dialect |
| P3 | Included file's variables | lose against the includer | win | dialect |
| P4 | Empty variable | ignored | defined empty | dialect |
| P5 | Undefined reference | inserts empty, blocks later definition | no insertion | dialect |
| P6 | Variable text with `${`, `=`, `<`, `>` | substitution | expression | dialect |
| P7 | Several `<variables>` blocks | first only | all | dialect |
| P8 | Missing include | `ThemeException` | warning | dialect |
| P9 | XML error | `ThemeException` | ignored | dialect (B bug fixed) |
| P10 | Unknown element/property, missing `name` | `ThemeException` | warning | dialect |
| P11 | Missing PATH file | stored | previous value kept | dialect |
| P12 | Several `<path>` | last | last existing | dialect |
| P13 | `extra` on redefinition | reset unless repeated | kept | dialect |
| P14 | Feature order | after views | after views (v <= 6), document order (v >= 7) | dialect |
| P15 | `<resolution>` | supported | absent | R (both) |
| P16 | Value parsers (pair, rect, float, color) | 9.2 | 9.2 | dialect, B bugs fixed |
| P17 | Attributes as properties | ignored | used | dialect |
| P18 | Theme set precedence | user wins | `/etc` wins, dot-folders skipped | R (both) |
| P19 | Theme `resources/` override | no | yes | B-ext |

### 16.2 Rendering of properties R has

| # | Topic | R | B | Rec. |
|---|---|---|---|---|
| C1 | `gradientType`/`selectorGradientType` | `horizontal` = top to bottom | `horizontal` = left to right | R |
| C2 | Font size | `fontSize x screen height` | `x min(w,h)`, then x1.31 below 720 px, x1.5 below 320 px | R (on MiSTer the 360p surface is shown at 720p+, where B uses 1.0) |
| C3 | Text wrap | wraps when taller than one line | wraps above 1.8 lines, else one ellipsized line | R; `multiLine` explicit values honoured (B-ext) |
| C4 | Transparent text color | background still drawn | nothing drawn | R |
| C5 | Video start | plain fade | `effect` default `bump` when `delay` > 0 | R: `effect` absent = none |
| C6 | Video fade | 200 ms from black | 400 ms cubic from transparent | R |
| C7 | `md_video` `default` | used | ignored (PATH flag) | R |
| C8 | Video snapshot | thumbnail | image | R: `snapshotSource` absent = thumbnail |
| C9 | Image `default` | empty path only | also missing file | R |
| C10 | Flags of `md_image`/`md_thumbnail`/`md_marquee`/`md_video` | geometry, z, rotation, visible (+delay) | all but PATH (color, opacity, storyboards...) | B-ext |
| C11 | Default z | thumbnail/marquee 35, video 30 | 30, 31 | R |
| C12 | Default size of `md_thumbnail`/`md_marquee` | screen | 0.48w x 0.4h | R |
| C13 | imagegrid `centerSelection` | bool; false = keep centred | string; default never (page scrolling) | R semantics for absent/bool values; `partial` (B-ext) |
| C14 | imagegrid `animate` | honoured | ignored | R (and B bug fixed) |
| C15 | imagegrid `zIndex`/`visible` | ignored | honoured | B-ext |
| C16 | imagegrid `margin`/`padding` >= 1 | x screen | px | R |
| C17 | imagegrid `autoLayout` with a zero axis | ignored | computed | B-ext |
| C18 | gridtile selected tile | default size x1.2, own colors | copies the default tile | R |
| C19 | gridtile colors, padding, corner size | R defaults and scaling | different defaults, px, no-op scaling | R |
| C20 | Tile without image | default image only | game name drawn | R |
| C21 | textlist rows | whole rows centred | pixel camera from the top, partial rows | R |
| C22 | textlist clipping | text inside the margins, selector unclipped | everything clipped | R |
| C23 | textlist `favoriteIconPath`/`Color` | supported | removed | R |
| C24 | Carousel min logo opacity, draw order | 128, index order | 127, selected on top | R |
| C25 | `origin` forced for image/video with position/size flags | yes | no | R |
| C26 | `visible` without the VISIBLE flag | forced true | untouched | R |
| C27 | Opacity propagation | replaces children's | multiplies | R |
| C28 | Image fade-in speed | 255/15 per frame | 255/10 | R |
| C29 | Rounding of positions, sizes, vertices | rounded | sub-pixel | R |
| C30 | `md_description` | scroll container, origin/rotation ignored, 1 px/50 ms after 5 s | text with `autoScroll`, 1 px/150 ms after 6 s, fade | R |
| C31 | Datetime strings | `unknown`, `never`, English | localized `Unknown` | R |
| C32 | Rating colors and filtering | one color, nearest | `unfilledColor`, linear | R; `unfilledColor` B-ext |
| C33 | Extras other than image/text | crash | created | B-ext (ES crash already fixed in the port) |

### 16.3 Views

| # | Topic | R | B | Rec. |
|---|---|---|---|---|
| V1 | Theme defining the system view layout | first theme **with** a `system` view | first theme | R |
| V2 | Logo color/text style | each system's theme | the carousel's theme for all | R |
| V3 | systemInfo text | `N GAMES AVAILABLE` | `N GAMES`, collection/item variants | R (B's count-only via `systemInfoCountOnly`: B-ext) |
| V4 | System transition `fade` | through black | cross-fade, theme speed/direction, quint easing; setting default `auto` | R; theme transitions only when the user picks a new `auto` value (default stays `fade`) |
| V5 | View transitions | setting | `auto` uses `<theme defaultTransition>` | R; same `auto` rule |
| V6 | Help theming of popups | unthemed | default theme's | R |
| V7 | Empty developer/publisher/genre/players | empty | `Unknown` | R |
| V8 | Folder details | as metadata | generated description and mosaic | R |
| V9 | Default value vertical offset | centred on label | 0 (B typo) | R |
| V10 | Grid view metadata | shown at detailed defaults | hidden unless themed | R |
| V11 | `md_video` in `detailed`, `md_thumbnail` in `grid` | ignored | honoured | B-ext |
| V12 | Video view without `md_video` | default video | none | R |
| V13 | Video view `md_image` without `md_thumbnail` | image | thumbnail | R |
| V14 | Launch zoom target | R order | B order | R |
| V15 | Forced view missing from theme | used | automatic | R |
| V16 | New `md_*` elements (`md_fanart`, `md_favorite`, flags...), `folderpath`, `staticBackground*`, `sound bgsound`/`directory` | not read | read | B-ext |

V16 matters for RetroPie themes too: RetroPie carbon defines
`md_hidden`, `md_kidgame` and `md_favorite` images, which R never draws and
B does. They stay undrawn in the `retropie` dialect.

## 17. Open questions

1. Dialect `auto` rules (section 2.1): is a theme that loads in RetroPie ES
   but carries Batocera filter or subset attributes a Batocera theme? The
   proposal says yes; the alternative is formatVersion 7 and R-rejected
   themes only.
2. Rendering policy: is "ES rendering for shared properties, Batocera
   extensions on top" (section 16) acceptable for Batocera themes, or should
   an optional full "Batocera rendering profile" follow later?
3. `getArchString()` value on the DE10-Nano (`mister`?) and whether
   `tinyScreen` should use the output mode on MiSTer.
4. Sources for `system.manufacturer`, `releaseYear`, `hardwareType`
   (Batocera's `es_systems.cfg` extensions) and for `lang` (no language
   setting in R).
5. `Math::clamp` lower-bound-only behaviour (saturation above 1): bug or
   quirk?
6. Enabling NEON for the ARM build (`+neon` or another target) is a
   prerequisite for several estimates; it is a renderer-wide change.
7. Whether the FPGA scaler's filters and shadow masks apply to the Linux
   framebuffer under the menu core must be checked on a DE10-Nano.

[^batocera-es]: batocera-emulationstation at 703116c6a
[^batocera-theme-data]: Batocera ThemeData.cpp
[^batocera-themes-md]: Batocera THEMES.md
[^batocera-bindings-md]: Batocera THEMES_BINDINGS.md
[^batocera-binding-manager]: Batocera BindingManager.cpp
[^batocera-math-expr]: Batocera MathExpr.cpp
[^batocera-storyboard]: Batocera es-core/src/anim (ThemeStoryboard, ThemeAnimation, StoryboardAnimator)
[^batocera-detailed-container]: Batocera DetailedContainer.cpp
[^batocera-shaders]: Batocera resources/shaders
[^batocera-wiki]: Batocera wiki: write themes for EmulationStation
[^batocera-carbon]: es-theme-carbon (Batocera version) at b921e173
[^es]: EmulationStation (RetroPie fork)
[^es-theme-data]: RetroPie ThemeData.cpp
[^es-themes-md]: RetroPie THEMES.md
[^main-mister]: Main_MiSTer at afb917f
