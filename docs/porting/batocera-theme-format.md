---
type: Reference
title: "Batocera theme format: what MiSTerStation accepts"
description: "Reference of the Batocera theme format as MiSTerStation accepts it: elements, properties, variables, expressions, bindings and storyboards, and what has no effect."
tags: [batocera, theme, xml, reference, variables, expressions, bindings, storyboards]
status: draft
sources:
  - { id: es-themes, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/THEMES.md", title: "EmulationStation THEMES.md (the base format)" }
  - { id: es-theme-data, resource: "https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-core/src/ThemeData.cpp", title: "EmulationStation ThemeData.cpp" }
  - { id: bato-themes, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/THEMES.md", title: "Batocera THEMES.md" }
  - { id: bato-templates, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/01b525d3/es-core/src/ThemeData.cpp", title: "Batocera ThemeData.cpp: templates and imports" }
  - { id: bato-bindings, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/THEMES_BINDINGS.md", title: "Batocera THEMES_BINDINGS.md" }
  - { id: bato-theme-data, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/ThemeData.cpp", title: "Batocera ThemeData.cpp" }
  - { id: bato-math-expr, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/utils/MathExpr.cpp", title: "Batocera MathExpr.cpp" }
  - { id: bato-details, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/views/gamelist/DetailedContainer.cpp", title: "Batocera DetailedContainer.cpp (md_* elements)" }
  - { id: carbon, resource: "https://github.com/RetroPie/es-theme-carbon/tree/b09973e0b0c589cb11fe772c169a6ff5d588b390", title: "RetroPie carbon theme" }
---

# Batocera theme format

Batocera extends EmulationStation's theme format[^es-themes][^bato-themes].
MiSTerStation reads both. This page lists what its parser accepts on top
of ES's format, for theme authors and maintainers. ES's own elements and
properties are in ES's `THEMES.md` and are not repeated here.

How it is implemented is elsewhere: [parsing](batocera-theme.md),
[rendering](batocera-theme-rendering.md), [views](batocera-views.md) and
[ES's parser](core-theme.md). The code is `src/core/theme_data/`; the
complete property list is `element_map.rs`.

## Dialects

A theme is read in one of two dialects:

* `retropie`: ES's strict parser. An unknown element or property is an
  error, as in ES[^es-theme-data].
* `batocera`: everything on this page. An unknown element or property is
  a warning and is skipped[^bato-theme-data].

The `ThemeDialect` setting forces one (`retropie`, `batocera`); any other
value is `auto`. With `auto`, a theme is `batocera` when one of these is
true:

* its `<formatVersion>` is 7 or more;
* it has a Batocera attribute: `subset`, `ifSubset`, `if`, `lang`,
  `region`, `tinyScreen`, `verticalScreen`, `ifHelpPrompts`, `ifCheevos`,
  `ifArch`, `ifNotArch`, `appliesTo`, `importProperties`, `defaultView`,
  `defaultTransition`, `extraTransition*`, `extra="static"`;
* ES rejects something that Batocera accepts (a missing include, a
  Batocera property, an HTML color...).

On a MiSTer, `auto` also counts the Batocera constructs that ES silently
ignores, such as a `menu` view or a `bgsound` sound. On a Batocera
installation, `auto` is always `batocera`. The exact signals and the
reasons are in the [parsing notes](batocera-theme.md). A theme author who
wants no guessing writes `<formatVersion>7</formatVersion>`.

## Load order

1. System variables, then the version check: 3 at least, a missing
   `<formatVersion>` is an error.
2. `<resolution>`, as in ES.
3. The default entry of each subset.
4. Every `<variables>` block of the file.
5. Version 6 or less: includes, then views, custom views and features.
   Version 7 or more: the [templates](#templates), then the root's
   children in document order.

An included file uses the version of the root file and goes through steps
4 and 5 itself. Because variables come first, a value cannot depend on
the place of its `<variables>` block in the file.

A malformed root file is an error. A malformed or missing include is
skipped with a warning (a debug message when its path contains `${`).

| Limit | Value |
|---|---|
| Includes in one load | 2,000 |
| Length of a variable | 64 KiB |
| Nested elements | 32 |
| Nodes made by imports in one load | 100,000 |
| Expression | 1,024 tokens, 128 nested parentheses |

## Variables

```xml
<variables>
  <gap>0.02</gap>
  <variable name="accent" value="FF8800" />
  <columns if="${screen.width} > 1000">5</columns>
  <half>${gap} / 2</half>
</variables>
```

* The last definition wins. An included file wins over the file that
  includes it, and a theme can redefine the built-in variables.
* An undefined `${x}` is replaced by nothing.
* `true` and `false` are kept as they are. Any other value that contains
  `${`, `=`, `<` or `>` is evaluated as an [expression](#expressions). A
  number is stored with six decimals. When the evaluation fails, `${}` is
  simply substituted.
* `<variable value="...">` is substituted first, then evaluated by the
  same rule.

Two results surprise: `${a}-${b}` is a subtraction (two words joined that
way give `0.000000`), and a copied boolean gives `1.000000`. Batocera does
the same.

### Built-in variables

| Variable | Value |
|---|---|
| `lang` | two-letter language, `en` by default |
| `global.language` | full language (`fr_FR`) |
| `region` | the REGION theme option, `eu` by default |
| `currentPath`, `themePath`, `root` | folder of the current file, of the theme file, of the theme set |
| `screen.width`, `screen.height` | size in pixels |
| `screen.ratio` | the nearest known ratio, as `16/9`, `4/3`, `3/4`... |
| `screen.vertical` | the screen is taller than wide |
| `global.help`, `global.clock` | help prompts, clock shown |
| `global.architecture` | see `ifArch` below |
| `global.cheevos`, `global.cheevos.username`, `cheevos.username` | RetroAchievements |
| `global.netplay`, `global.netplay.username` | netplay |
| `settings.<name>` | a setting whose name has no dot |
| `subset.<name>` | the entry selected in a subset |

| `system.` variable | Value |
|---|---|
| `name`, `fullName`, `theme` | as in ES |
| `command`, `group` | the launch command, the parent group |
| `manufacturer`, `hardwareType` | the system's description |
| `releaseYear` | the year, `Unknown` when there is none |
| `releaseYearOrNull` | the year, undefined when there is none |
| `sortedBy` | hardware type or manufacturer, by the systems' sort order |
| `collection` | the system is a collection |
| `cheevos`, `isCheevosSupported`, `netplay`, `isNetplaySupported`, `savestates`, `hasKeyboardMapping` | what the system supports |
| `showManual`, `showSaveStates`, `showCheevos`, `showFlags`, `showFavorites`, `showGun`, `showWheel`, `showTrackball`, `showSpinner`, `showParentFolder`, `showSystemName` | the matching options |
| `hasfilter`, `filter` | a filter is active, its text |

## Filters

These attributes drop a node when their test fails. They are tested in
this order:

| Attribute | Passes when |
|---|---|
| `region="us,eu"` | the region is in the list, or the attribute is empty |
| `lang="fr,en_US"` | the language is in the list, short or full, in any case |
| `if="expression"` | the result is neither `false` nor 0. An invalid expression drops the node and is logged. `name`, `${name}` and `{name}` all read a variable |
| `tinyScreen="true"` | the output is 480 pixels or less in width or height, or `ForceSmallScreen` says so |
| `verticalScreen="true"` | the screen is taller than wide |
| `ifHelpPrompts="true"` | the help prompts are shown |
| `ifCheevos="true"` | the system supports RetroAchievements |
| `ifArch="mister\|bcm2711"` | the architecture is in the list (`,` or `\|`, no spaces) |
| `ifNotArch="x86_64"` | the architecture is not in the list |
| `ifSubset="colorset:dark\|black, iconset:flat"` | every named subset has one of the listed entries selected. A subset without a selection passes the whole attribute |

`true` and `false` must be written exactly; any other value of a boolean
filter passes.

Filters work on includes, features, `<variables>` and each variable,
views, custom views, `<subset>` and its includes, elements, property
nodes, child elements and storyboard nodes, and on every child of the root
in version 7. They do not work on `<theme>`, on `<formatVersion>` or on a
property written as an attribute.

Architectures: `mister` on the DE10-Nano; the content of
`batocera.arch` on a Batocera installation; `bcm2835`, `bcm2836`,
`bcm2837`, `bcm2711` or `bcm2712` on a Raspberry Pi; `x86_64` or `x86` on a
PC.

## Expressions

Used by variables, `if`, bindings and the `enabled` attribute of
animations[^bato-math-expr].

| Operators, lowest precedence first | Notes |
|---|---|
| `a ? b : c` | |
| `\|\|` `\|` `or` | |
| `&&` `&` `and` | write `&amp;` in XML |
| `>` `>=` `<` `<=` `==` `!=` | write `&lt;` in XML |
| `<<` `>>` | |
| `+` `-` | `+` joins strings |
| `*` `/` | a division by zero gives 0 |
| `^` | power |
| `!` `-` `+` before a value | computed as `0 op x`: `3 * -2` is `-2`; write `3 * (0 - 2)` |

Values are numbers, `'text'` or `"text"`, `true` and `false`. A string
used as a condition is false. Color properties also accept bare HTML color
names. Functions ignore case and are called `f(x)` or `x.f()`:

| Group | Functions |
|---|---|
| Files | `exists` `isdirectory` `getextension` `filename` `stem` `directory` `filesize` `filesizekb` `filesizemb` `firstfile(a, b, ...)` |
| Text | `empty` `lower` `upper` `trim` `proper` `contains` `startswith` `endswith` `inlist` `translate` `translatelist` `default` |
| Numbers | `min` `max` `clamp(x, min, max)` `tointeger` `toboolean` `tostring` |
| Dates | `year` `month` `day` `date` `time` `elapsed` `expandseconds` `formatseconds` |

## Subsets

A subset is a theme option the user picks in the theme configuration
menu.

```xml
<!-- any version -->
<include subset="colorset" name="dark" displayName="Dark"
         subSetDisplayName="Colors">./colors/dark.xml</include>

<!-- version 7 -->
<subset name="iconset" displayName="Icons" appliesTo="grid">
  <include name="flat" displayName="Flat">./icons/flat.xml</include>
</subset>
```

`displayName` defaults to `name`, and the subset's title to the variable
`subset.<name>`. `appliesTo` lists the views the option is for.

| Subset | Setting |
|---|---|
| `colorset` | `ThemeColorSet` |
| `iconset` | `ThemeIconSet` |
| `menu` | `ThemeMenu` |
| `systemview` | `ThemeSystemView` |
| `gamelistview` | `ThemeGamelistView` |
| any other `x` | `subset.x` |

A choice made for one system is stored as `subset.<system folder>.<name>`
and comes first (`menu` and `systemview` have no choice per system).
Without a choice the first registered entry is used. The values
of a `region` filter also become the entries of a `region` option. The
options are saved for each theme set in
`~/.emulationstation/themesettings/<set>.cfg`.

## Includes and paths

A path is resolved in this order: `${}`, then the first `$country`,
`$language` and `$system`, then `./`, `~/` or `.`. A bare file name is not
prefixed with the theme's folder.

* When the path with `$system` does not exist, Batocera's folder aliases
  are tried (`sg-1000` as `sg1000`, `gameandwatch` as `gw`, `prboom` as
  `doom`, `thomson` as `to8`...), then the folder `default`.
* A property path that does not exist is not stored. Several `<path>` in a
  row are therefore a fallback chain: the last one that exists wins.
* `none` removes the path.
* A missing `./` or `~` path is tried again next to the root theme file.
* In the system view, an image extra accepts `{random}`,
  `{random:image}`, `{random:thumbnail}`, `{random:marquee}`,
  `{random:fanart}` and `{random:titleshot}`, and a video extra
  `{random}`: a random game of the system.

## Views

| View | Use |
|---|---|
| `system`, `basic`, `detailed`, `video`, `grid` | as in ES |
| `gamecarousel` | a game list as a carousel |
| `menu` | the look of the menus ([below](#menu-view)) |
| `screen` | drawn over every screen ([below](#screen-and-splash)) |
| `splash` | the loading screens ([below](#screen-and-splash)) |
| `controlcenter` | the card of Batocera's control center; not on a MiSTer |

Features (`<feature supported="...">`): ES's `video`, `carousel`,
`z-index` and `visible`, plus `gamecarousel` and `manufacturer`. The last
one is on only for systems whose manufacturer is known.

| Attribute | On | Values |
|---|---|---|
| `defaultView` | `<theme>` | the game list view used by default |
| `defaultTransition` | `<theme>` | the transition used by default |
| `extraTransition` | `<view>` | `fade`, `slide`, `fade & slide`, `instant` |
| `extraTransitionSpeed` | `<view>` | milliseconds |
| `extraTransitionDirection` | `<view>` | `horizontal`, `vertical` |

### Custom views

```xml
<customView name="Boxes" inherits="grid" displayName="Box art">
  <image name="md_image"><visible>false</visible></image>
</customView>
```

A custom view copies the elements of the view it `inherits`, which may be
custom too, and appears in the user's choice of views. Without `inherits`
it is a `basic` view, but when `name` lists existing views (`name="grid,
Boxes"`), it patches them. A later `<view>` for the base view also patches
the custom views made from it.

### System view as a list or a grid

In the `system` view, a `<textlist name="textlist">` or an
`<imagegrid name="imagegrid">` replaces the carousel. See the
[views notes](batocera-views.md).

## Elements

Rules that differ from ES:

* A property can be an attribute: `<image name="a" path="./a.png"/>`.
* `extra="static"` keeps an extra still during transitions. Once an
  element is an extra, `extra="false"` does not change it back.
* `stackpanel`, `container`, `screenshader`, `clock`, `networkIcon`,
  `webimage`, `batteryText`, `batteryIcon` and `rectangle` are always
  extras.
* `importProperties="other"` copies the properties and storyboards of
  another element of the view.
* `<control name="x">` changes an element whatever its type.
* Any element can hold child elements. They are placed relative to the
  parent (`pos` 0 0 and `size` 1 1 by default). A `<text>` inside a
  `<text>` is a child when it has element children, else the property.

### Values

| Type | Accepted |
|---|---|
| Boolean | true when the first character is `1`, `t`, `T`, `y` or `Y` |
| Number | the number at the start of the text |
| Pair | two numbers; one number fills both |
| Rectangle | four numbers; one fills the four, `a b` is `a b a b`, three give zero |
| Color | `RRGGBB`, `RRGGBBAA`, with or without `#`, an HTML color name, `transparent`; another length gives 0 |
| Path | see [Includes and paths](#includes-and-paths) |

Texts, numbers, colors, booleans and paths also accept
[bindings](#bindings); pairs and rectangles do not.

### Common properties

| Property | Meaning |
|---|---|
| `x` `y` `w` `h` | one coordinate of `pos` or `size` |
| `offset` `offsetX` `offsetY` | a shift, as a part of the screen (`offsetY`: of the parent's height) |
| `scale` `scaleOrigin` | zoom and its center, `0.5 0.5` by default, `0 0` for a video |
| `opacity` | 0 to 1 |
| `padding` | inner margins; below 1, a part of the screen, else pixels |
| `clipRect` | clipping rectangle, as parts of the screen |
| `clipChildren` | clip the children to the element |
| `onclick` | an action for the mouse or a touch ([below](#onclick)) |

Which types have them:

| Type | `x y w h`, `scale`, `scaleOrigin`, `opacity` | `offset*` | `padding` | `clipRect` | `onclick` |
|---|---|---|---|---|---|
| `image`, `video`, `text` | yes | yes | yes | yes | yes |
| `rating` | yes | yes | yes | yes | |
| `control` | yes | yes | | yes | |
| `ninepatch`, `container` | yes | | yes | | |
| `textlist`, `datetime`, `imagegrid` | yes | | | | |
| `stackpanel`, `rectangle` | no scale | | `rectangle` | | |

### New elements

| Element | Properties |
|---|---|
| `rectangle` | `color`, `borderColor`, `borderSize`, `roundCorners`, `visible`, `clipChildren`, `zIndex` |
| `stackpanel` | lays its children in a row or a column: `orientation`, `reverse`, `separator`, `visible`, `clipChildren`, `zIndex` |
| `clock`, `batteryText` | those of `text` |
| `networkIcon` | those of `image`, `networkIcon`, `planemodeIcon` |
| `batteryIcon` | those of `image`, `incharge`, `full`, `at75`, `at50`, `at25`, `empty` |
| `webimage` | those of `image`, with a URL as `path` |
| `screenshader` | `path`, `pos`, `size`, `clipRect`, `visible`, `zIndex` and the shader's uniforms: an effect over what is under it |
| `controllerActivity` | `pos`, `size`, `itemSpacing`, `horizontalAlignment`, `imagePath`, `gunPath`, `wheelPath`, `color`, `activityColor`, `hotkeyColor`, the icons of `networkIcon` and `batteryIcon`, `visible`, `zIndex` |
| `batteryIndicator` | the same without `gunPath` and `wheelPath` |
| `gameextras` | `path`: a theme file for each game ([below](#extras-for-one-game)) |
| `gamecarousel` | those of `carousel`, `imageSource` |

`rectangle`, `stackpanel` and `container` also have the common properties
of the table above.

### Added properties

| Element | Property | Values and default |
|---|---|---|
| `image` | `minSize` | fill this size and crop |
| | `horizontalAlignment`, `verticalAlignment` | place of the picture in its box |
| | `roundCorners`, `saturation`, `flipX`, `flipY`, `linearSmooth`, `autoFade` | |
| | negative `roundCorners` | round the corners of the box a `maxSize` picture is fitted in, not the picture's; also for `video` |
| | `reflexion`, `reflexionOnFrame` | opacity at the top and bottom of the reflection |
| | `shared` | extras of several systems share one animated picture |
| `text` | `verticalAlignment` | `top`, `center`, `bottom` |
| | `multiLine` | `true`, `false`, `auto` |
| | `singleLineScroll` | scroll a long line; wins over `autoScroll` |
| | `autoScroll` | `horizontal`, `vertical`, else none |
| | `autoScrollDelay` | 6000 ms |
| | `autoScrollSpeed` | 150 ms for a pixel, 10 at least |
| | `glowColor`, `glowSize`, `glowOffset` | size 2, at most 64 |
| | `extraTextColor` | color of the text between brackets or parentheses |
| | `emptyTextDefaults` | show `Unknown` or `None` for an empty binding |
| | `reflexion`, `reflexionOnFrame` | as for images |
| `textlist` | `lines` | number of rows |
| | `rotation`, `rotationOrigin`, `glow*` | |
| | `extraTextColor`, `extraTextSelectedColor` | |
| | `groupBy`, `groupHeight`, `groupSpacing`, `groupsAtStart`, `groupsAtEnd`, `sortBy`, `sortDescending` | [groups](#groups) |
| | `scrollbar*` | see below |
| `imagegrid` | `centerSelection` | `true`, `false`, `partial` |
| | `cellProportion` | 1; used when one axis of `autoLayout` is 0 |
| | `showVideoAtDelay` | ms; negative: no video |
| | `scrollbar*` | see below |
| | `groupBy`, `groupHeight`, `groupSpacing`, `groupBands`, `groupsAtStart`, `groupsAtEnd`, `sortBy`, `sortDescending` | [groups](#groups) |
| `gridtile` | `selectionMode` | `image`: the selector frames the picture, else the tile |
| | `imageSizeMode` | `maxSize`, `minSize`, `size` |
| | `reflexion` | |
| `video` | `path`, `enabled`, `minSize`, `color`, `saturation`, `roundCorners`, `linearSmooth` | `enabled` is true |
| | `effect` | `bump` (default), `size`, `slideRight`; another value: none |
| | `loops` | -1, forever |
| | `audio` | true |
| | `snapshotSource` | `image` (default), `thumbnail`, `marquee`, `fanart`, `titleshot`, `boxart`, `cartridge`, `boxback`, `mix` |
| | `defaultSnapshot` | picture used when the game has none |
| `carousel` | `logoPos` | position of the selected logo |
| | `transitionSpeed` | 500 ms |
| | `defaultTransition`, `minLogoOpacity`, `scaledLogoSpacing` | |
| `gamecarousel` | `imageSource` | `text`, or a value of `snapshotSource` |
| `ninepatch` | `color`, `centerColor`, `edgeColor`, `cornerSize` | |
| | `animateColor`, `animateColorTime` | pulse between two colors; white |
| `rating` | `value`, `unfilledColor`, `horizontalAlignment` | |
| `helpsystem` | `glow*`, `iconUpDown`, `iconLeftRight`, `iconUpDownLeftRight`, `iconA`, `iconB`, `iconX`, `iconY`, `iconL`, `iconR`, `iconStart`, `iconSelect`, `iconF1` | |

A scrollbar appears when `scrollbarColor` is set. `scrollbarSize` is
0.008 and `scrollbarCorner` 0.01 by default. `scrollbarAlignment` holds
any of the words `left`, `top`, `outer` and `reversed`.

An `imagegrid`'s `imageSource` is ES's: `image`, `marquee`, else the
thumbnail. A grid's tile can be themed by parts, named `gridtile.<part>`:
`background`, `image`, `text`, `marquee`, `favorite`, `cheevos`, `overlay`,
`video`, with `:selected` and `:videoplaying` after a part for these
states.

When a theme set's folder name contains `next-pixel` or `alekfull`, a
missing or `instant` transition of its system carousel becomes `fade &
slide`, as in Batocera.

### Accepted without effect

| Element | Properties |
|---|---|
| `imagegrid` | `animateSelection`, `logoBackgroundImage` |
| `carousel` | `systemInfoDelay`, `systemInfoCountOnly` |

They are read without a warning, and nothing uses them.

### onclick

| Where | Actions |
|---|---|
| Game lists | `back` `options` `gameoptions` `launch` `search` `savestates` `favorite` `random` `video` `manual` `map` `medias` `cheevos` |
| System view | `open` `launch` `back` `prev` `next` `search` `random` `cheevos` `navigationbar`, and `netplay` when it is available |

### Metadata elements

Beside ES's `md_*` elements[^bato-details]:

| Kind | Names |
|---|---|
| Shown when the game has the property, or does not | `md_kidgame` / `md_notkidgame`, `md_gungame` / `md_notgungame`, `md_wheelgame` / `md_notwheelgame`, `md_trackballgame` / `md_nottrackballgame`, `md_spinnergame` / `md_notspinnergame`, `md_cheevos` / `md_notcheevos`, `md_netplay` / `md_notnetplay`, `md_favorite` / `md_notfavorite`, `md_manual` / `md_nomanual`, `md_map` / `md_nomap`, `md_savestate` / `md_nosavestate`, `md_hidden` |
| Pictures with a substitute | `md_marquee` (then wheel), `md_wheel` (then marquee), `md_fanart` (then title shot, image), `md_titleshot` (then image), `md_boxart` (then thumbnail), `md_mix` (then image, thumbnail), `md_cartridge`, `md_boxback` |
| Pictures without one | `md_image_only`, `md_thumbnail_only`, `md_marquee_only`, `md_wheel_only`, `md_fanart_only`, `md_titleshot_only`, `md_boxart_only`, `md_boxback_only`, `md_cartridge_only`, `md_mix_only` |
| Texts | `md_gametime`, `md_favorite` and their labels `md_lbl_gametime`, `md_lbl_favorite`; `folderpath` |

The system view also reads `staticBackground*` images and videos, which
stay still while the carousel moves, and two sounds: `bgsound` (the
system's music) and `directory` (a folder of music).

### Extras for one game

A `<gameextras name="gameextras">` in a game list view names a folder in
`path`, usually by a binding. For the selected game, the first of these
files that exists adds its extras to the view: `<stem>.xml`,
`<crc32>.xml`, `<stem>/theme.xml`, `<crc32>/theme.xml`. A `path` ending
with `.xml` is the file itself.

## Bindings

A binding shows a value of the current game or system, and follows the
cursor[^bato-bindings]:

```xml
<text name="info" extra="true">
  <text>{game:name} ({game:releaseYear})</text>
  <visible>{game:playerCount} > 1</visible>
</text>
```

They work in extras, their children and item templates. In a text
property an expression is evaluated; a text that is not a valid expression
is shown with its values replaced. An unknown binding stays as written,
and without a current game the values are empty.

| Namespace | Keys |
|---|---|
| `game` | `name` `rom` `stem` `path` `image` `thumbnail` `video` `marquee` `genre` `fullName` `fullNameNoFavorite` `fullNameNoTags` `nameShort` `nameExtra` `type` `stars` `folder` `isFolder` `virtualfolder` `placeholder` `favorite` `hidden` `kidGame` `gunGame` `wheelGame` `trackballGame` `spinnerGame` `cheevos` `hasKeyboardMapping` `hasManual` `hasSaveState` `playerCount` `releaseYear` `systemName` `collection` `system` `directory`, and every `gamelist.xml` metadata key |
| | `remote`: a RomM game that is not downloaded (only in MiSTerStation) |
| | `game:system:<key>` and `game:collection:<key>` read the system |
| `system` | the `system.` variables above, `image` / `logo`, `subSystems`, `total`, `played`, `favorites`, `hidden`, `gamesPlayed`, `mostPlayed`, `gameTime`, `lastPlayedDate`, `lastPlayedDateTime` |
| `global` | `help` `clock` `architecture` `ip` `network` `battery` `batteryLevel` `screenWidth` `screenHeight` `screenRatio` `vertical` |
| `settings` | a setting |
| `grid` | in item templates: `label`, `h`, `y` |
| `group` | in a grid's group template: `name`, `count` |

`{binding:x}` is the same as `{system:x}`, and `{collection:x}` as
`{game:collection:x}`.

* A boolean shows as `YES` or `NO`.
* A boolean property bound to a single value is true only for a boolean
  or the number 1. To test a path, write `exists({game:image})`.
* `{global:cheevos}` is always false and `{global:cheevosUser}` empty in
  extras. `{system:random}` and `{system:ascollection}` do not exist here.

## Item templates and groups

An `<itemTemplate>` in an `imagegrid`, `carousel`, `gamecarousel` or
`textlist` replaces the drawing of each entry by its own elements, bound
to that entry:

```xml
<imagegrid name="gamegrid">
  <itemTemplate>
    <image name="art"><path>{game:thumbnail}</path></image>
    <text name="label"><text>{grid:label}</text></text>
  </itemTemplate>
</imagegrid>
```

### Groups

A `textlist`, or a vertical `imagegrid` without `centerSelection`, can
split its entries:

```xml
<textlist name="gamelist">
  <groupBy>genre</groupBy>
  <sortBy>name</sortBy>
  <groupsAtEnd>Sports;Other</groupsAtEnd>
  <groupTemplate>
    <text name="title"><text>{group:name} ({group:count})</text></text>
  </groupTemplate>
</textlist>
```

* `groupBy` is a property (`genre`), a binding (`{game:system:name}`) or an
  expression. `sortBy` is a property.
* `groupHeight` and `groupSpacing` are parts of the screen's height, or
  pixels from 1 up. In a text list a heading is a row tall by default.
* `groupsAtStart` and `groupsAtEnd` list group names separated by `;`.
* The heading is the text element `gridgroup` (grids) or `listgroup` (text
  lists), or the `<groupTemplate>`.
* A text list with a single group shows no heading.

## Templates

A template is a piece of a theme written once and used in several
places[^bato-templates] (format version 7 or more):

```xml
<template name="badge" type="image">
  <size>0.04 0.04</size>
  <origin>0.5 0.5</origin>
</template>

<view name="detailed">
  <import template="badge" name="favorite" extra="true">
    <path>./favorite.svg</path>
  </import>
</view>
```

* An `<import>` stands for one element, in a view or inside another
  element, an `<itemTemplate>` or a `<groupTemplate>` included. Its type is
  the template's `type`, `container` without one; its name is the import's,
  else the template's.
* The import's attributes replace the template's, and its children come
  after the template's: a property given again wins.
* A template may import others. An import that would contain itself is
  skipped with a warning, as is an unknown template.
* Every template of a file is known before its views are read. A file
  included later replaces the templates of the same name.
* `template="..."` may hold `${variables}`. The filter attributes (`if`,
  `ifSubset`...) work on both.
* Relative paths start from the file that imports, not from the one that
  holds the template.

## Storyboards

```xml
<image name="logo" extra="true">
  <path>./logo.png</path>
  <storyboard event="activate" repeat="forever">
    <animation property="scale" from="1" to="1.1" duration="400"
               autoReverse="true" mode="easeInOut" />
    <sound path="./tick.wav" at="0" />
  </storyboard>
</image>
```

| Node | Attributes |
|---|---|
| `<storyboard>` | `event`; `repeat`: a count, `forever` or `infinite`, 1 by default; `repeatAt`: ms |
| `<animation>` | `property`, `from`, `to`, `begin`, `duration` (ms), `repeat`, `autoReverse`, `mode` or `easingMode`, `enabled` (an expression) |
| `<sound>` | `path`, `begin` or `at`, `duration`, `repeat="forever"`, `autoReverse` |

* A missing `from` or `to` is the element's own value. A text, a path or a
  boolean changes at the end of the animation. `shader.<uniform>` animates
  a shader.
* Curves: `linear`, `easeIn`, `easeInCubic`, `easeInQuint`, `easeOut`,
  `easeOutCubic`, `easeOutQuint`, `easeInOut`, `bump`.
* A second storyboard for the same event replaces the first; an empty one
  removes it.
* Endless storyboards advance at most 30 times a second, to spare the
  processor.

| Event | Played |
|---|---|
| none | when the element is shown |
| `activate`, `deactivate` | the entry is selected, or no longer |
| `scroll` | the cursor moves |
| `snapshot` | a video shows its snapshot |

`open`, `staticImage`, `activateNext`, `activatePrev`, `deactivateNext`
and `deactivatePrev` are accepted and never played.

## Shaders

`<shader>` in an element holds a path, or a `<path>` and its uniforms.
`:/shaders/` has `blur`, `border`, `crt`, `grayscale`, `negative`,
`pixelate`, `scanlines`, `shadow` and `vscrolleffect` (`.glsl`),
`kawase_blur_5pass` and `kawase_blur_9pass` (`.glslp`).

MiSTerStation runs no GLSL from themes: it draws the known effects in its
own way, because the DE10-Nano has no GPU.

| Where | Effects drawn |
|---|---|
| `image` | `grayscale`, `negative`, `shadow`, `pixelate` |
| `video` | `grayscale`, `negative`, `pixelate`, `shadow`, `scanlines`, `border` |
| `screenshader` | `grayscale`, `negative`, `scanlines` |
| Menus (`menuShader`, `fadeShader`) | blurs |

Any other shader is accepted and draws nothing. The methods and costs are
in the [rendering notes](batocera-theme-rendering.md).

## Menu view

| Element | Name | Properties and defaults |
|---|---|---|
| `menuBackground` | `menubg` | `path` `:/frame.png`, `fadePath` `:/scroll_gradient.png`, `color` and `centerColor` `FFFFFFFF`, `cornerSize` `16 16`, `scrollbarColor` none, `scrollbarSize` 0.0025, `scrollbarCorner` 0.01, `scrollbarAlignment` `innerright`, `<menuShader>`, `<fadeShader>` |
| `menuText` | `menutitle` | `color` `555555FF` |
| `menuText` | `menufooter` | `color` `C6C6C6FF` |
| `menuText` | `menutext` | `color` `777777FF`, `selectedColor` `FFFFFFFF`, `selectorColor` `878787FF`, `separatorColor` `C6C7C6FF`, `selectorColorEnd`, `selectorGradientType` |
| `menuTextSmall` | `menutextsmall` | `color` `777777FF`; also the font and color of the groups |
| `menuGroup` | `menugroup` | `color` `777777FF`, `backgroundColor` `00000010`, `separatorColor` `C6C7C6FF`, `lineSpacing` 2.0, `alignment` `left`, `visible` |
| `menuGrid` | `menugrid` | `separatorColor` |
| `menuButton` | `menubutton` | `path` `:/button.png`, `filledPath` `:/button_filled.png`, `cornerSize` `16 16` |
| `menuTextEdit` | `menutextedit` | `active`, `inactive` |
| `menuSwitch` | `menuswitch` | `pathOn` `:/on.svg`, `pathOff` `:/off.svg` |
| `menuSlider` | `menuslider` | `path` `:/slider_knob.svg` |
| `menuIcons` | `menuicons` | `iconSystem` `iconUpdates` `iconControllers` `iconGames` `iconUI` `iconSound` `iconNetwork` `iconScraper` `iconAdvanced` `iconQuit`, and any other icon name |

The texts also have `fontPath` and `fontSize`. Group headings are shown
once the theme has a `menugroup` or a `menutextsmall`.

## Screen and splash

The `screen` view draws its extras over everything. It also themes the
clock (text `clock`, else the look of the system view's help bar), the
`controllerActivity` and the `batteryIndicator`.

The loading screens are two files at the root of the theme set:
`splash.xml` at the start and `gamesplash.xml` at a game launch. Their
`splash` view reads the `splash` element (`backgroundColor`), the image
`background`, the text `label`, the images `progressbar` and
`progressbar:active`, and extras. An extra is drawn under the picture with
a `zIndex` below 5, and over everything from 10. Glow, round corners,
linear smoothing and `{game:...}` bindings are not drawn there.

## Not supported

* A `resources/` folder in a theme set, which replaces the program's own
  images and glyphs in Batocera.
* Batocera's rewriting of `/recalbox/share_init` paths.
* Theme sets in `/etc/emulationstation` winning over the user's: here the
  user's folder wins, as in ES.

## The carbon theme

MiSTerStation ships no theme. RetroPie's carbon[^carbon] has no Batocera
construct: it is read in the `retropie` dialect and shown as in ES. The
tests fetch it at a pinned commit and it stays out of the repository,
because its license (CC BY-NC-SA 4.0) forbids commercial use and does not
fit this project's MIT license.

[^es-themes]: EmulationStation THEMES.md (the base format)
[^es-theme-data]: EmulationStation ThemeData.cpp
[^bato-themes]: Batocera THEMES.md
[^bato-templates]: Batocera ThemeData.cpp: templates and imports
[^bato-bindings]: Batocera THEMES_BINDINGS.md
[^bato-theme-data]: Batocera ThemeData.cpp
[^bato-math-expr]: Batocera MathExpr.cpp
[^bato-details]: Batocera DetailedContainer.cpp (md_* elements)
[^carbon]: RetroPie carbon theme
