---
type: Research Report
title: "carbon-extended: adapting RetroPie carbon to the Batocera theme format with identical rendering"
description: "Plan for rewriting RetroPie's carbon theme with Batocera format extensions (single root file, system variables, filtered variables and includes, optional subsets) so that it renders pixel-identically to carbon, how to verify it, its licensing and where it should live."
tags: [research, batocera, theme, carbon, licensing, verification]
status: deprecated
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-01T17:30:00Z }
sources:
  - id: carbon
    resource: https://github.com/RetroPie/es-theme-carbon/tree/b09973e0b0c589cb11fe772c169a6ff5d588b390
    title: RetroPie es-theme-carbon at b09973e
  - id: carbon-readme
    resource: https://github.com/RetroPie/es-theme-carbon/blob/b09973e0b0c589cb11fe772c169a6ff5d588b390/readme.txt
    title: carbon readme.txt (license and credits)
  - id: carbon-xml
    resource: https://github.com/RetroPie/es-theme-carbon/blob/b09973e0b0c589cb11fe772c169a6ff5d588b390/carbon.xml
    title: carbon.xml
  - id: batocera-carbon
    resource: https://github.com/fabricecaruso/es-theme-carbon/tree/b921e1734d88d6bc7b9e8cb97dd8f8b91ba2058a
    title: es-theme-carbon (Batocera version) at b921e173
  - id: batocera-es
    resource: https://github.com/batocera-linux/batocera-emulationstation/tree/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52
    title: batocera-emulationstation at 703116c6a
  - id: es-theme-data
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/ThemeData.cpp
    title: RetroPie ThemeData.cpp
  - id: es-system-view
    resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/SystemView.cpp
    title: RetroPie SystemView.cpp
  - id: cc-by-nc-sa
    resource: https://creativecommons.org/licenses/by-nc-sa/4.0/legalcode
    title: Creative Commons Attribution-NonCommercial-ShareAlike 4.0 International
  - id: ofl
    resource: https://openfontlicense.org/open-font-license-official-text/
    title: SIL Open Font License 1.1
---

# carbon-extended: carbon in the Batocera format, rendered identically

> **Deprecated (2026-11-01):** the default theme stays RetroPie's carbon,
> unchanged; see [the decisions](/research/decisions.md).

RetroPie's carbon[^carbon], pinned at `b09973e` (still RetroPie's master), is
MiSTerStation's default theme. The goal is a version written with the
Batocera format extensions specified in
[the theme format reference](/research/batocera/theme-format.md) that
renders **identically** to carbon. This document is the plan; nothing is
implemented yet.

Two facts frame it:

* RetroPie ES cannot load a theme that uses Batocera-only constructs
  (unknown element types and properties throw[^es-theme-data]), so the reference for
  "identical" is RetroPie carbon in ES, and carbon in MiSTerStation; the
  adapted theme only runs in MiSTerStation (in the `batocera` dialect), and
  in Batocera ES[^batocera-es] it would not look identical either (B changes
  font scaling, text list layout and video start, among others).
* Batocera's own carbon[^batocera-carbon] is not a starting point: it is a
  different design (blue by default, icon grid, restyled menus and help),
  about 179 MiB against carbon's 4.7 MiB, and shares only 5 files with it.

## 1. What carbon is made of

| Item | Count / size |
|---|---|
| Files | 339, 4,954,307 bytes |
| System folders | 91, plus `art/` (shared assets) and `misc/` |
| XML | root `theme.xml` (fallback, format 4), `carbon.xml` (shared, format 3), 93 `*/theme.xml` (84,636 bytes, 4,322 lines) |
| SVG | 233 (226 per-system: about 93 % of the bytes) |
| Other | 5 PNG, `Cabin-Bold.ttf`, 2 WAV (`scroll-old.wav` unused), `readme.txt` |

* **87 of the 93 per-system `theme.xml` are byte-identical** (a 46-line
  template: include `carbon.xml`; system view `ControllerOverlay` and
  `logo`; gamelist `logo` and the `logo2` controller extra). Six deviate:

  | System | Deviation |
  |---|---|
  | `astrocade`, `moto`, `x68000` | gamelist logos only in `basic, detailed` (not `video`): the video view shows ES's unthemed header text and no controller |
  | `moto`, `x68000`, `gameandwatch` | gamelist logo `system_dark.svg`, `system2.svg`, `system3.svg` |
  | `ports`, `retropie` (identical) | detailed view override: `md_image` position and size, several labels moved off-screen, `md_description` size and font |

* The root `theme.xml` serves systems without a folder (37 of the 94 systems
  of MiSTerStation's MiSTer `es_systems.cfg`). Its paths
  `./art/logo/${system.theme}.svg` and `./art/controller/...` do not exist,
  so those systems show carbon's red Cabin `logoText` instead of a logo
  (ES falls back to text when the logo file does not exist[^es-system-view]).
* `gc`, `ps2` and `wii` have no `controller.svg`: no controller is drawn.
* `carbon.xml`[^carbon-xml] has no variables: its header lists eight colors
  to "search and replace" (red `8b0000` used as `8b0000`, `8b000050`,
  `8b0000c0`).
* ES quirks carbon depends on: the basic view draws the background twice
  (the extra and the built-in, `getElement` ignores `extra`); `md_rating`,
  `md_name`, the system carousel, `systemInfo` and the grid view are left
  at ES defaults; `md_hidden`, `md_kidgame`, `md_favorite` are themed but
  never drawn by ES.
* Element order matters only for extras (drawn in `orderedKeys` order):
  system view `background`, `CenterFade`, `BottomBar`, `ControllerOverlay`;
  basic `background`, `bottom`, `top`, `logo2`; detailed and video
  `bottom`, `top`, `logo2`.

## 2. Mapping: carbon construct to extension

| carbon construct | carbon-extended | Extension used | Rendering effect |
|---|---|---|---|
| 93 per-system `theme.xml` (87 copies) | deleted; one root `theme.xml` for every system | single-root theme set (ES's root fallback, as in B's carbon) | none |
| `./art/system.svg`, `./art/controller.svg` relative to each folder | `./${system.theme}/art/system.svg`, `./${system.theme}/art/controller.svg` | `${system.theme}` (R has it too) plus B's PATH rule: a missing file leaves no path | none: no path and a path to a missing file both draw nothing and make ES fall back to `logoText` |
| Fallback root `theme.xml` (folderless systems) | its `logoText` styling and paths gated by `if` on the presence of the system's art | `if` filter with `exists()` | none (see 3.2) |
| `moto`, `x68000`, `gameandwatch` gamelist logo | variable `gamelistLogo` = `system.svg`, overridden by filtered `<variables>` blocks | several `<variables>` blocks, filters, last-wins | none |
| `astrocade`, `moto`, `x68000` without video logos | `<view name="video" if="...">` | `if` on a view | none |
| `ports`, `retropie` detailed override | `<include if="...">./layouts/ports.xml</include>` (one shared file instead of two copies) | `if` on an include | none |
| Literal `8b0000` colors | `${carbonColor}`, `${carbonColor}50`, `${carbonColor}c0` with `carbonColor` = `8b0000` | `<variables>` | none |
| (optional, phase 2) carbon's documented color table | `colorset` subset: `red` (first, so the default), `blue`, `green`, `yellow`, `orange`, `purple`, `teal`, `pink`, each a `<variables>` file | subsets | none by default |
| `<feature supported="video">` in the middle of `carbon.xml` | moved after the views | document-order parsing of format 7 | none (keeps R's "features last" order) |
| `md_hidden`, `md_kidgame`, `md_favorite` (never drawn by ES) | removed | n/a | none in ES; would be drawn in the `batocera` dialect (V16 of the reference) |
| `<default></default>` of `md_video` (empty path, no default in ES) | removed | n/a | none |
| `art/theme.xml`, `misc/theme.xml` (copies of the template) | removed | n/a | only systems literally named `art` or `misc` change (they get the folderless styling); negligible |
| Unused assets (`scroll-old.wav`, `star_*_spacing.svg`, `controller2/3`, `system2/3/4` variants not referenced, `icon_background.png`, `tg16.svg`, `controller-lines.svg`) | kept in phase 1 (smaller diff against upstream); removal optional | n/a | none |
| 10 byte-identical SVG copies (137,520 bytes: mame family controllers, tg16 family...) | optional: one file plus a filtered variable selecting it | variables | none |

Not used, because they would change the rendering: storyboards, bindings,
menu and `screen` views, shaders and effects, custom views, new element
types, `defaultTransition`, `itemTemplate`, any property absent from R's
element map.

## 3. Sketch

### 3.1 Root `theme.xml` (illustrative; exact expression syntax to validate against the MathExpr port)

```xml
<theme>
  <formatVersion>7</formatVersion>

  <variables>
    <carbonColor>8b0000</carbonColor>
    <gamelistLogo>system.svg</gamelistLogo>
  </variables>
  <variables if="${system.theme} == 'moto'"><gamelistLogo>system_dark.svg</gamelistLogo></variables>
  <variables if="${system.theme} == 'x68000'"><gamelistLogo>system2.svg</gamelistLogo></variables>
  <variables if="${system.theme} == 'gameandwatch'"><gamelistLogo>system3.svg</gamelistLogo></variables>

  <include>./carbon.xml</include>

  <view name="system">
    <image name="ControllerOverlay" extra="true">
      <tile>false</tile> <pos>0.5 0.2</pos> <origin>0.5 0.5</origin> <size>0.3 0</size>
      <path>./${system.theme}/art/controller.svg</path>
    </image>
    <image name="logo"><path>./${system.theme}/art/system.svg</path></image>
  </view>

  <view name="basic, detailed">
    <image name="logo">
      <path>./${system.theme}/art/${gamelistLogo}</path>
      <pos>0.266 0.074</pos> <maxSize>0.460 0.126</maxSize> <origin>0.5 0.5</origin>
    </image>
    <image name="logo2" extra="true">
      <path>./${system.theme}/art/controller.svg</path>
      <pos>0.874 0.074</pos> <maxSize>0.460 0.126</maxSize> <origin>0.5 0.5</origin>
      <color>bbbbbb</color>
    </image>
  </view>
  <view name="video" if="${system.theme} != 'astrocade' &amp;&amp; ${system.theme} != 'moto' &amp;&amp; ${system.theme} != 'x68000'">
    <!-- same logo and logo2 as above -->
  </view>

  <!-- folderless systems: RetroPie carbon's root theme.xml styling -->
  <view name="system" if="!exists(${themePath} + '/' + ${system.theme} + '/art/system.svg')">
    <text name="logoText">
      <fontPath>./art/Cabin-Bold.ttf</fontPath> <color>${carbonColor}</color>
      <forceUppercase>true</forceUppercase>
    </text>
  </view>
  <view name="basic, detailed, video" if="!exists(${themePath} + '/' + ${system.theme} + '/art/system.svg')">
    <text name="logoText">
      <pos>0.01 0.02</pos> <size>0.460 0.126</size> <fontSize>0.12</fontSize>
      <fontPath>./art/Cabin-Bold.ttf</fontPath> <color>${carbonColor}</color>
      <forceUppercase>true</forceUppercase>
    </text>
  </view>

  <include if="${system.theme} == 'ports' || ${system.theme} == 'retropie'">./layouts/ports.xml</include>
</theme>
```

### 3.2 Why the `logoText` styling is gated

Applying the root file's `logoText` style to every system would look the
same for 88 of the folder systems (their logo hides the text), but not for
`astrocade`, `moto` and `x68000`: their video view has no logo and shows
ES's **unthemed** header text in carbon, and would show carbon's red Cabin
text instead. The `exists()` gate reproduces "has a folder" exactly; it
costs one `stat` per gated node per system load, about what ES already
spends looking for each system's `theme.xml`. A filtered variable computed
once would reduce it to one `stat` per system.

### 3.3 Order

Format 7 parses root children in document order, so `carbon.xml` is
included before the per-system views (as each per-system file did), and
`<variables>` blocks are parsed before everything (both formats). The
included `carbon.xml` keeps its views in R's order with the `video` feature
moved last, so every view's element order, and therefore the extras' draw
order, matches R's.

## 4. Load cost compared with carbon

| | RetroPie carbon in ES | carbon-extended in MiSTerStation |
|---|---|---|
| XML files read per theme load (93 systems) | 186 (each system: its `theme.xml` and `carbon.xml`) | 3 with the DOM cache (`theme.xml`, `carbon.xml`, `layouts/ports.xml`), 2 to 3 per system without it |
| XML text | 90 KB | about 9 KB |
| Extra work | none | variable and `if` evaluation: about 10 expressions per system (estimate under 1 ms in total), up to 2 `stat` per system for the gate |
| Per frame | | identical (same display lists) |

## 5. Verification

### 5.1 Resolved-theme equivalence (fast, in `cargo test`)

`tests/es_reference_theme.rs` already compares ES's parsed `ThemeData` with
the port's for carbon's 94 files. Add a test that, for each system name of
a fixture list (the 91 carbon folders, the 37 folderless MiSTer systems,
`gc`, `ps2`, `wii`, the 6 deviating systems):

1. loads RetroPie carbon as ES would (per-system file or root fallback) in
   the `retropie` dialect;
2. loads carbon-extended in the `batocera` dialect;
3. compares, per view, the extras in `orderedKeys` order and, for every
   element ES's views read, the type, the `extra` flag and the typed
   properties, with two normalizations: a PATH to a missing file equals no
   PATH; elements ES never reads (`md_hidden`, `md_kidgame`, `md_favorite`)
   are ignored.

A mismatch here is a rendering difference by construction; this test
covers every system without screenshots.

### 5.2 Pixel comparison (`scripts/compare-screens.sh`)

Today the script runs ES d9efd746 and MiSTerStation on the same home
(only `nes` and `snes`, no media, carbon as the only theme) under Xvfb at
1280x720 and reports differing pixels and PSNR; system view, basic gamelist
and main menu match except on SVG edges (PSNR 40.5 to 52 dB). Needed:

* a per-side theme override (for example `ES_THEME_DIR` and
  `MS_THEME_DIR`) and a mode comparing **two MiSTerStation runs** (carbon
  vs carbon-extended);
* a fixture home with all the systems above and a gamelist with images,
  thumbnails, marquees, a short video and metadata, so the detailed and
  video views are exercised;
* key sequences walking the system carousel and opening each view.

Expected results:

| Comparison | Expected |
|---|---|
| MiSTerStation + carbon vs MiSTerStation + carbon-extended | **0 differing pixels** in every scenario (same renderer, same display lists) |
| ES + carbon vs MiSTerStation + carbon-extended | the existing residual only (SVG edge anti-aliasing) |

Scenarios: system view for every system, basic, detailed, video and grid
views for a regular system, the six deviating systems, a folderless system
and `gc`; the main menu; at 1280x720, 640x480 and 640x360.

Not verifiable pixel for pixel: frames in the middle of transitions and
fades (timing), video playback frames (compare the snapshot state), and the
`art`/`misc` corner case of section 2.

## 6. Licensing

* carbon's `readme.txt`[^carbon-readme] states the terms: attribution,
  indicate changes, share alike, **no commercial distribution**. Its
  heading says "Attribution-NonCommercial-ShareAlike 2.0" but the text it
  reproduces is **CC BY-NC-SA 4.0 International**[^cc-by-nc-sa]; three
  Steam SVGs carry 3.0 metadata. `carbon.xml` says "CC-BY-NC-SA". There is
  no `LICENSE` file (GitHub detects none).
* Credit: Eric Hettervik ("Rookervik"), carbon's author; Nils Bonenberger,
  author of "simple", on which carbon is based; the RetroPie contributors.
* An adapted carbon is an adaptation under the license. Sharing it
  requires: keeping the credits, the copyright and license notices and a
  link to the original; **stating that it was modified** (and keeping
  earlier modification notices); licensing it under CC BY-NC-SA 4.0 (or a
  later BY-NC-SA version); non-commercial use only; no added restrictions.
* `Cabin-Bold.ttf` is under the SIL Open Font License 1.1[^ofl] (Pablo
  Impallari, Reserved Font Name "Cabin"). The OFL text must ship with it
  and carbon does not include it; the font may be bundled but not sold on
  its own.
* System logos are trademarks of their owners (carbon's "LOGO NOTICE");
  neither license covers them.
* MiSTerStation is MIT. The theme **cannot be relicensed MIT**, and the MIT
  grant (including the right to sell copies) cannot extend to it: it must
  ship as a separately licensed component, and anyone selling MiSTerStation
  with it (preloaded SD cards, bundles) would breach the NC clause for the
  theme. Strict free-software packagers treat NC content as non-free.

## 7. Where it should live

| Option | For | Against |
|---|---|---|
| **A. Separate repository**, a GitHub fork of `RetroPie/es-theme-carbon` with the adaptation commits on top of `b09973e`, CC BY-NC-SA 4.0, pinned by commit and fetched like the reference carbon (`scripts/build-es-reference.sh`), by the tests and by the MiSTer installer | keeps the MIT repository free of NC content; git history records the changes (attribution and "indicate changes"); upstream diffs stay readable; no 4.7 MiB of SVG in this repository | one more repository to maintain; the installer needs a second download |
| B. In this repository, `themes/carbon-extended/` with `readme.txt` (credits, changes, license), the CC text and `Cabin-OFL.txt`, and a README/`LICENSES/` note that this folder is not MIT | one checkout; tests and theme change together | mixes NC content into an MIT tree; any `.md` placed there must carry OKF frontmatter (use `readme.txt`); release archives contain NC content |
| C. A generator in this repository (MIT script) that transforms pinned upstream carbon at build time | no NC files committed | the XML templates the script writes are themselves derived from `carbon.xml`; more moving parts than A for the same legal result |

Recommendation: **A**, named distinctly (for example
`es-theme-carbon-extended`, installed as theme set `carbon-extended`) so it
neither collides with a RetroPie carbon already installed in
`~/.emulationstation/themes/carbon` (EmulationStation-replacement mode) nor
claims to be upstream carbon.

## 8. Open questions

1. Repository option (section 7), theme set name, and whether MiSTerStation
   should default to it in both modes or only on MiSTer.
2. Phase 2 (`colorset` subset from carbon's own color table, default red):
   wanted, or strictly a structural port?
3. Drop carbon's unused assets and duplicated SVGs (about 0.3 MB), or keep
   the asset tree identical to upstream?
4. Is the `exists()` gate (section 3.2) acceptable, or should the
   folderless systems be listed explicitly in a variable (no `stat`, but a
   list to maintain)?

[^carbon]: RetroPie es-theme-carbon at b09973e
[^carbon-readme]: carbon readme.txt (license and credits)
[^carbon-xml]: carbon.xml
[^batocera-carbon]: es-theme-carbon (Batocera version) at b921e173
[^batocera-es]: batocera-emulationstation at 703116c6a
[^es-theme-data]: RetroPie ThemeData.cpp
[^es-system-view]: RetroPie SystemView.cpp
[^cc-by-nc-sa]: Creative Commons Attribution-NonCommercial-ShareAlike 4.0 International
[^ofl]: SIL Open Font License 1.1
