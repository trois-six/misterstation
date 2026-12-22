---
type: Porting Notes
title: "Batocera options engine: es_features.cfg catalog and option delivery (E4, E6)"
description: "How MiSTerStation re-implements Batocera's es_features.cfg catalog of emulator, core and system options, loads it lazily, and delivers the chosen values itself through command placeholders, a generated RetroArch config file and MGL options and core choice on MiSTer, with the costs and the Batocera bugs fixed."
tags: [batocera, options, es-features, retroarch, mister, mgl, launch]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-21T08:12:37Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (E4, E6)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: settings-notes, resource: /porting/batocera-settings-startup.md, title: "Batocera settings and startup (system_conf)" }
  - { id: b-features, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/CustomFeatures.cpp, title: "Batocera CustomFeatures.cpp" }
  - { id: b-menu, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp, title: "Batocera GuiMenu.cpp (addFeatureItem, addFeatures)" }
  - { id: b-system, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: "Batocera SystemData.cpp (loadFeatures, getCustomFeatures, isFeatureSupported)" }
  - { id: main-mgl, resource: https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/support/arcade/mra_loader.cpp, title: "Main_MiSTer mra_loader.cpp (scan_mgl, mgl_apply_options, get_rbf)" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Batocera options engine

Wave 1g of the Batocera features[^features]: E4 (the `es_features.cfg`
catalog) and E6 (delivering the values to the game), re-implemented from
Batocera's behavior[^b-features], not copied. Batocera only stores the
values and leaves them to its external `configgen`; the project owner
decided that MiSTerStation delivers them itself: new `<command>`
placeholders, a RetroArch `--appendconfig` file written by MiSTerStation,
and on MiSTer the MGL file, never `MiSTer.ini`[^decisions].

| Item | Rust |
|---|---|
| E4 catalog, flags, presets, menu helpers | `app::custom_features` (new) |
| E6 values of a game, placeholders, RetroArch file | `app::custom_features::{game_options, option_value, placeholder_value, retroarch_config}` |
| E6 on MiSTer: core choice, options | `app::mister::mgl::{Mgl::set_core, Mgl::set_option, Mgl::merge_options, pinned_rbf_reference}`, `custom_features::mister_options` |
| RetroArch example | `resources/examples/retroarch/es_features.cfg` |

# E4: the catalog

## Files

* `~/.emulationstation/es_features.cfg`, else
  `/etc/emulationstation/es_features.cfg` (ES's system-wide folder, as for
  `es_systems.cfg`; Batocera uses its binary folder).
* Overlays: every `es_features_*.cfg` of both folders, in name order, only
  when the main file exists. Their shared and global features replace
  those with the same `value` attribute (an element without one is
  skipped), their `<emulator>`s are appended after the main file's.
* No file: no catalog. Batocera then shows built-in RetroArch options
  everywhere; MiSTerStation shows none (gate-file)[^features].
* Errors are logged as Batocera does (`Could not parse es_features.cfg
  file!`, `es_features.cfg is missing the <features> tag!`, the same for
  each overlay) and the file is ignored.

## Format

```xml
<features>
  <sharedFeatures>
    <feature name="SMOOTH GAMES" value="retroarch.video_smooth" group="VIDEO" order="12">
      <choice name="ON" value="true"/>
      <choice name="OFF" value="false"/>
    </feature>
  </sharedFeatures>
  <globalFeatures features="retroarch.video_smooth">
    <feature name="URL" value="retroarch.ai_service_url" preset="input"/>
  </globalFeatures>
  <emulator name="libretro, retroarch" features="netplay, retroarch.video_smooth">
    <cores>
      <core name="snes9x" features="cheevos">
        <sharedFeature value="retroarch.video_smooth" submenu="VIDEO OPTIONS"/>
        <systems><system name="satellaview" features="autosave"/></systems>
      </core>
    </cores>
    <systems>
      <system name="snes"><feature .../></system>
    </systems>
  </emulator>
</features>
```

* `<feature>`: needs `name`, and `<choice>`s or a `preset`, else it is
  dropped. `value` (the configuration key) defaults to `name` with `_` for
  spaces; a choice's `value` likewise. Attributes: `description`,
  `submenu`, `preset`, `preset-parameters`, `group`, `order` (Batocera's
  `toInteger`: digits up to `.`, anything else gives 0), `requires`.
* `<sharedFeature name|value>`: a shared feature (by name first, then by
  value), optionally overriding `submenu`, `preset`, `preset-parameters`,
  `group`, `order`, `requires`.
* `features="a, b"`: the shared features with these values, and the
  capability flags (`autosave`, `netplay`, `cheevos`, `padtokeyboard` /
  `joystick2pad`, and `ratio`, `rewind`, `smooth`, ... unless a shared
  feature has that value) (`custom_features::Flags`).
* Feature lists: the `features` attribute's shared features, then the
  children of the `<features>` child or of the element itself.
* `<emulator>`, `<core>`, `<system>` names are comma lists; `<cores>` and
  `<systems>` wrappers are optional; entries with the same name merge.
  A core's `<system>` with neither flags nor features is skipped.

## Queries

* `features_for(system, emulator, core)` (`getCustomFeatures` after
  `loadFeatures`[^b-system]): the emulator's features, its features on the
  system, the core's, the core's on the system, stable-sorted by `order`.
  `lr-*` emulators use the `libretro` entry. The caller passes the resolved
  emulator and core (E1/E2, not `auto`).
* `global_features()` (sorted), `shared_features()`,
  `has_global_feature(name)` (`name` or `global.<name>`).
* `flags_for`, `is_feature_supported` (the core's flags, else the
  emulator's; the module-level function answers true when there is no
  catalog, as Batocera), `has_features(system, emulator, cores)`.
* `Feature::is_available` / `available_choices` (`requires`: the choices
  listed, space separated, in that configuration key).
* `Feature::is_offered(mister_mode)`: `retroarch.` keys are not offered in
  MiSTer mode, `mister.` keys only there (decision: no RetroArch options
  on MiSTer)[^decisions].

## Helpers for the menus (E5)

What `addFeatureItem` / `getFeatureMenuDescription` compute[^b-menu],
for the menu agent:

* `Preset::parse`: list (any unknown preset), hidden, input, password,
  image / video / folder / document / files browsers, the four switch
  kinds, slider, sliderauto, shaders, videofilters, decorations,
  videomodes, runners. `Preset::switch_state(stored)` and
  `switch_value(on, auto)` give each switch kind's stored values
  (`switch`: `1` / `""`; `switchauto`: `""` / `1` / `0`; `switchon`:
  `""` / `0`; `switchoff`: `""` / `1`).
* `SliderParams::parse` (`from to step default suffix`, or `from to step
  suffix` for `sliderauto`), `value_of(stored)`, `stored(value)`
  (`"%f"`).
* `storage_name(config_name, value)`: `<config>.<value>`, or the value
  itself for a `global.` value in GAME SETTINGS.
* `inherited_value(storage_name, stored)`: the "Current setting" shown
  under a game or system option (system value for a game, else the global
  one, when set and different).
* `Feature::display_value(stored)`: the choice label, `ON` / `OFF` for
  switches (English, to translate), upper case.
* `requires="battery"` (upstream 4048e8dd[^upstream]): the feature is
  offered only on a device with a battery (`system_status::battery()`,
  the cached `/sys/class/power_supply` reading) and keeps all its choices.

## Lean

* Batocera parses the file (about 1 MB) at startup and copies every
  feature list per emulator, core and system. Here nothing is read until
  `custom_features::get()` is first called (an options menu opening, a
  capability asked); the result, including "no file", is cached until
  `invalidate()` (to call when systems are reloaded) or a change of the
  configuration folder.
* Each definition is stored once (`Vec<Feature>`); lists hold `u32`
  indices. A `<sharedFeature>` costs nothing unless it overrides an
  attribute; a core listed under several emulator names shares its
  definitions.
* Cost when used: two `stat`s; with a file, one parse (the XML documents
  are dropped after the build) and one listing of each folder for the
  overlays. Batocera's full file would hold a few hundred KB of
  definitions; the RetroArch example holds 24 definitions (a few KB).
* Off: nothing when no options menu opens; one or two `stat`s once
  otherwise.

# Values

The values are `core::system_conf` keys[^settings-notes]:
`global.<value>` (GAME SETTINGS), `<system>.<value>` (ADVANCED SYSTEM
OPTIONS), `<system>["<rom file>"].<value>` (ADVANCED GAME OPTIONS),
stored in `es_settings.cfg` only when set. A game reads game → system →
global, empty and `auto` falling through.

# E6: delivery

None of the delivery needs the catalog: it reads the stored keys, as
Batocera's `configgen` reads every key of the system. A launch never
parses `es_features.cfg`.

## Placeholders in `<command>`

`placeholder_value(key, system, rom_path)` gives the value of one of them,
called by the launch's single pass over the command
(`file_data::expand_command`, see the [launch notes](batocera-launch.md)),
which writes its text quoted for the shell (as `shell_quote` does), or,
where the template puts it where those quotes would not hold (inside the
template's single quotes, a script read again), with a backslash before
each special character instead, the game being refused where no backslash
carries it (SEC-7); a value is never expanded again:

| Placeholder | Becomes |
|---|---|
| `%OPTION:<key>%` | the game's value of `<key>` (game → system → global), one argument (single quotes unless only `[A-Za-z0-9_./:=,+@%-]`); none when unset |
| `%RETROARCHCONFIG%` | the path of a RetroArch config file written for this launch: each `retroarch.<key>` value as `<key> = "<value>"` |

* A command without them reads and writes nothing: ES's commands
  unchanged.
* `%OPTION:%` with an empty key or a key with spaces is left as text.
* The choice-is-the-argument pattern: `<choice name="ON"
  value="-fullscreen"/>` with `myemu %OPTION:fullscreen% %ROM%`; unset,
  the argument disappears.
* RetroArch file: `$TMPDIR/misterstation-retroarch.cfg` (RAM on MiSTer and
  most Linux systems), rewritten at each launch that uses the
  placeholder; keys that are not `[A-Za-z0-9_]` and values with `"` or a
  line break are skipped with a warning; a write error is logged and the
  launch goes on. RetroArch takes several files:
  `--appendconfig "mine.cfg|%RETROARCHCONFIG%"`.
* Shells: `VAR=%RETROARCHCONFIG% wrapper.sh %ROM%` gets the file written
  for a wrapper (such as RetroPie's `runcommand.sh`) that passes it on.

## The key/value pairs of a game

`game_options(system, rom_path) -> Vec<(String, String)>`: every
`global.<k>`, overridden by `<system>.<k>`, overridden by
`<system>["<rom>"].<k>` (empty and `auto` skipped), sorted by key; for
any other use (a wrapper, environment variables). `option_value` is the
single-key lookup.

## MiSTer

* No RetroArch options in MiSTer mode (decision)[^decisions]: the menus
  hide `retroarch.` features (`Feature::is_offered`).
* Core choice: `Mgl::set_core(core)` replaces `<rbf>`: a core with `/` is
  a full reference (`_Console/NES_YC`), otherwise a name in the folder of
  the spec's core (`NES_YC` with `_Console/NES`); `""` / `auto` keep the
  spec's; `..`, empty components and `<` are rejected.
* Pinning: Main's `get_rbf` loads the greatest file name starting with
  the reference's name followed by `.` or `_`[^main-mgl], so with
  `NES_20240101.rbf` and `NES_YC_20240101.rbf` side by side,
  `<rbf>_Console/NES</rbf>` loads the YC core.
  `pinned_rbf_reference(root, reference)` lists the core's folder once and
  returns the reference itself when Main would load the newest core of
  exactly that name, else that file's full stem (`_Console/NES_20240101`),
  and `None` when that core is not installed.
* Options: `<option name value [page] [default]>`[^main-mgl]. A
  `mister.<label>` value, or `mister.<page>::<label>`, becomes `<option
  name="<label>" value="<value>" [page="<page>"]/>`
  (`custom_features::mister_options`), the value being the OSD choice's
  label. `Mgl::merge_options` replaces the spec's option with the same
  label and page (compared as Main's `mgl_same`: ASCII case and outer
  spaces ignored) or appends; options with an empty name or value, a field
  over 63 bytes (Main's `char[64]`) or beyond Main's 16 are dropped with a
  warning instead of making the MGL invalid. They are not `default="1"`:
  they apply at every launch, after the core's saved config.
* `MiSTer.ini` is not touched.

Example (OSD labels are the core's own; check them in the core's menu):

```xml
<emulator name="mister">
  <systems>
    <system name="nes">
      <feature name="ASPECT RATIO" value="mister.Aspect ratio">
        <choice name="ORIGINAL" value="Original"/>
        <choice name="FULL SCREEN" value="Full Screen"/>
      </feature>
    </system>
  </systems>
</emulator>
```

# Examples

* `resources/examples/retroarch/es_features.cfg`: the RetroArch options of
  Batocera's menus as configuration (decision)[^decisions]: aspect ratio,
  smoothing, integer scaling, shaders, vsync, threaded video, frame rate,
  overlay, run-ahead, frame delay, rewind, auto save / load, AI
  translation, RetroAchievements account; global defaults and the
  `libretro` emulator's per-system and per-game options. Its header shows
  the `<command>` and `<emulators>` to use. A unit test parses it.
* Not covered: libretro core options (`retroarch-core-options.cfg`):
  pointing RetroArch's `core_options_path` at a generated file would
  replace the user's whole core options file. Declared through
  `%OPTION:<key>%` and a wrapper if needed.

# Batocera bugs fixed

* Overlay replacement: Batocera's `importXmlElements` calls
  `node.remove_child(node)`, which removes nothing, so an overlay's shared
  or global feature was added after the original, which kept winning the
  lookups. The original is now replaced.
* Autosave flag: an `<emulator>` / `<core>` with both an `autosave`
  shared feature and a `features` attribute lost the autosave flag (the
  attribute's flags replaced it). Flags are now combined.

# Deviations

* The catalog is loaded on first use, not at startup, and not reloaded
  with every system load (call `invalidate()`).
* The existence checks use a plain `stat`, not ES's cached `exists`, so a
  file added after an `invalidate()` is found.
* Overlays are read in name order (Batocera: directory order).
* An overlay's global features are added to the main list even when the
  main `<globalFeatures>` keeps its features in a `<features>` child
  (Batocera appended them where they were not read).
* Batocera's hard-coded menu rows of the legacy flags
  (`EmulatorFeatures::ratio`, `smooth`, ...) are shown for the flags a
  catalog sets ([option menus](batocera-emulator-menus.md)); its
  name-gated fallbacks without a catalog (L16) are not added (no catalog,
  no options).

# Integration (other agents' files)

All done: `FileData::launch_command` calls
`custom_features::placeholder_value` (with the game's own system for
collection entries); MiSTer launches take the game's core and `mister.`
options (`FileData::mister_choice`, then `mister::launcher` with
`mgl::pinned_rbf_reference` and `merge_options`); the option menus use
the catalog (`gui_system_options.rs`); `SystemData::load_config` calls
`custom_features::invalidate()` where Batocera reloads `es_features.cfg`.

[^features]: Inventory of Batocera EmulationStation features (E4, E6)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^settings-notes]: Batocera settings and startup (system_conf)
[^b-features]: Batocera CustomFeatures.cpp
[^b-menu]: Batocera GuiMenu.cpp (addFeatureItem, addFeatures)
[^b-system]: Batocera SystemData.cpp (loadFeatures, getCustomFeatures, isFeatureSupported)
[^main-mgl]: Main_MiSTer mra_loader.cpp (scan_mgl, mgl_apply_options, get_rbf)
[^upstream]: Batocera upstream review, December 2026
