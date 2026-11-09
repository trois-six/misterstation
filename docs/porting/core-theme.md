---
type: Porting Notes
title: ThemeData (theme loading and lookup)
description: How ES's ThemeData (theme XML loading, variables, includes, features, element properties, theme sets and theme extras) maps to MiSTerStation's core::theme_data module.
tags: [porting, es-core, theme, xml]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-09T12:00:00Z }
sources:
  - { id: es-theme-data, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/ThemeData.cpp, title: ThemeData.cpp }
  - { id: es-theme-data-h, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/ThemeData.h, title: ThemeData.h }
  - { id: es-themes-md, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/THEMES.md, title: THEMES.md }
  - { id: es-resource-manager, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/resources/ResourceManager.cpp, title: ResourceManager.cpp }
  - { id: es-system-data, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/SystemData.cpp, title: SystemData.cpp }
  - { id: pugixml, resource: https://github.com/zeux/pugixml/blob/ee86beb30e4973f5feffe3ce63bfa4fbadf72f38/src/pugixml.cpp, title: pugixml.cpp (v1.15, ES's submodule) }
  - { id: theme-format, resource: /research/batocera/theme-format.md, title: "Batocera theme format extensions: specification against RetroPie ES" }
---

# ThemeData: porting notes

Part of the line-by-line port described in [the architecture](/ARCHITECTURE.md).
`es-core/src/ThemeData.{h,cpp}`[^es-theme-data-h][^es-theme-data] is
ported to `src/core/theme_data.rs`, every function in ES's order. The theme
format itself is documented by ES's THEMES.md[^es-themes-md].

## API mapping

| ES | Rust |
|---|---|
| `namespace ThemeFlags` | `theme_flags::{PATH, POSITION, ..., ALL}` (`u32` consts) |
| `class ThemeException` (`msg`, `what()`, `operator<<`, `setFiles`) | `ThemeException { msg }`: `what()`, `append(&mut self, impl Display)`, `with(self, impl Display)`, `set_files(&[String])`; implements `Display` and `Error` |
| `struct ThemeSet` (`getName`, `getThemePath`) | `ThemeSet { path }`: `get_name() -> String`, `get_theme_path(system) -> String` |
| `ThemeElement::Property` | `Property { r, v, s, i, f, b }` (same slots) |
| `ThemeElement::extra`, `type` | `extra: bool`, `r#type: &'static str` |
| `ThemeElement::get<Vector2f / Vector4f / std::string / unsigned int / float / bool>` | `get_vec2`, `get_vec4`, `get_string -> &str`, `get_uint`, `get_float`, `get_bool` |
| `ThemeElement::has` | `has`; plus `get_property -> Option<&Property>` and `properties()` |
| `ElementPropertyType` | `ElementPropertyType` (`ResolutionRect` ... `Boolean`) |
| `sElementMap`, `sSupportedViews`, `sSupportedFeatures` | `ELEMENT_MAP`, `SUPPORTED_VIEWS`, `SUPPORTED_FEATURES` (`pub const`) |
| `MINIMUM_THEME_FORMAT_VERSION`, `CURRENT_THEME_FORMAT_VERSION` | same names (`pub const i32`) |
| `ThemeData()` | `ThemeData::new()` / `Default` |
| `loadFile(std::map sysDataMap, path)` (throws) | `load_file(&mut self, &BTreeMap<String, String>, &str) -> Result<(), ThemeException>` |
| `hasView` | `has_view(&self, &str) -> bool` |
| `getElement(view, element, expectedType)` | `get_element(&self, &str, &str, &str) -> Option<&ThemeElement>` |
| `getVariable(name)` | `get_variable(&self, &str) -> &str` |
| `makeExtras(theme, view, window)` | `ThemeData::make_extras(&Rc<ThemeData>, &str) -> Vec<ComponentRef>` |
| `getDefault()` | `ThemeData::get_default() -> Rc<ThemeData>` |
| `getThemeSets()` | `ThemeData::get_theme_sets() -> BTreeMap<String, ThemeSet>` |
| `getThemeFromCurrentSet(system)` | `ThemeData::get_theme_from_current_set(&str) -> String` |
| `std::shared_ptr<ThemeData>` | `Rc<ThemeData>` |

`SystemData::loadTheme`[^es-system-data] becomes
`let mut t = ThemeData::new(); t.load_file(&sys_data, &path)?; Rc::new(t)`,
logging `e.what()` and falling back to `Rc::new(ThemeData::new())` on error.

## Dialects

Each root theme file is parsed in one of two dialects[^theme-format]:
`retropie`, the strict port described in this document, unchanged, and
`batocera`, Batocera's theme format, described in
[the Batocera theme dialect notes](/porting/batocera-theme.md).

| ES | Rust |
|---|---|
| `loadFile(sysDataMap, path)` | `load_file(&BTreeMap, &str)`: the dialect of the current `ThemeEnvironment` (`auto` by default); `load_file_with(&BTreeMap, &str, DialectSetting)` forces one (`DialectSetting::RetroPie` is exactly ES's parser) |
| (none) | `dialect()`, `is_batocera()`, `clear_dialect_cache()`, `set_environment(ThemeEnvironment)` |

In `auto`, the strict parse watches for Batocera constructs: a
`formatVersion` of 7 or more, a Batocera-only attribute on a node ES reads,
or an ES error on a construct Batocera accepts (missing include, element
without name, Batocera element type or property, one-number pair, HTML
color). It then re-parses the file in the `batocera` dialect; any other
theme keeps ES's result, errors included. The watch costs one attribute
list scan per node ES visits and no allocation. The views' keys are
`Cow<'static, str>` (borrowed for ES's views, so no allocation either), and
`ThemeElement`, the views and `ThemeData` carry one `Option<Box<...>>`
for the `batocera` data, `None` in the `retropie` dialect.

## makeExtras registry

ES's `makeExtras` does `new ImageComponent(window)` for `"image"` elements
and `new TextComponent(window)` for `"text"` elements[^es-theme-data]. Those
components are ported in a later wave than `ThemeData`, so the Rust version
creates them through a thread-local registry:

* `pub type ExtraFactory = fn() -> ComponentRef;`
* `register_extra_factory(element_type: &'static str, factory: ExtraFactory)`:
  registering a type again replaces its factory;
* the module porting `ImageComponent` registers `"image"`, the one porting
  `TextComponent` registers `"text"`, and application startup calls those
  registration functions before any view is themed.

`make_extras` keeps ES's logic: iterate the view's elements in
`orderedKeys` order, skip elements without `extra`, consult the registry
only for `"image"` and `"text"` (ES's `if`/`else if`), then
`set_default_z_index(10.0)`, `apply_theme(theme, view, key, theme_flags::ALL)`
and push the component. The caller (`ISimpleGameListView`, `SystemView`)
adds the components as children, as in ES.

## Representation

* Property names and element types are `&'static str` keys of
  `ELEMENT_MAP` (ES copies them into `std::string`s); only element and view
  names from the theme are allocated.
* An element's properties, a view's elements and the theme's views are
  insertion-ordered vectors searched linearly (ES: `std::map`s; each holds
  at most a few dozen entries). A view's element vector is ES's
  `orderedKeys` order, which is also the order ES inserts into `elements`.
* `Property` keeps all six slots of ES's struct, so a property re-parsed
  with another type keeps its other slots exactly like ES.
* An element's property vector is built in place while the theme is
  parsed, then frozen at the end of `loadFile` into an exact-size `Arc`
  slice shared with identical elements (see "Shared element data" below);
  a frozen list modified later is copied first.
* Getters return `&str` or `Copy` values; nothing is cloned on lookup.
* XML is walked directly on the pugixml port's DOM
  (`core::utils::pugixml`), without copying it. Each file (main theme,
  every include) is read and parsed once per occurrence, like ES.

## pugixml compatibility

Files are loaded with `XmlDocument::load_file`, the port of pugixml 1.15
ES uses, with its default `parse_default` options[^pugixml]: what pugixml
accepts loads (stray `&` and unknown entities kept as text, control
characters, DOCTYPE, several top-level elements, duplicated attributes,
namespace prefixes as plain names), comments and processing instructions
are not nodes, whitespace-only text is dropped, CDATA is a text node, so
`node.text()` is the first PCDATA or CDATA child and a stray
non-whitespace text inside `<view>` is an element of type `""`. A document
without any element fails with pugixml's `No document element found`, and
every parse error carries pugixml's own `description()` text.

Values use pugixml / C conversions: `as_float` and `atof` / `strtod` go
through libc `strtod` (`pugixml::as_double`), `as_bool` looks at the
first character, the version in messages is printed like
`std::ostream << float` (`%g`).

## Deliberate differences

* `Window*` parameters are gone (see the architecture's ownership model).
* `ResourceManager::fileExists` / `getResourcePath`[^es-resource-manager]
  are reproduced as private helpers because `ResourceManager` is not
  ported yet; they should call the ported `ResourceManager` once it lands.
* `get<T>` on a missing property throws `std::out_of_range` in ES; here it
  panics with the property name. Callers check `has` first, like ES.

## Performance

Theme loading gives ES's results (same resolved paths, errors, warnings
and theme data) with fewer system calls:

| Change | ES | Here |
|---|---|---|
| Path properties and includes (`resolve_theme_relative_path`) | `resolveRelativePath(path, mPaths.back(), true)` asks `isDirectory` of the theme file being parsed: a `stat` per path property and include (58 per carbon system theme, 1,740 `stat`s of `carbon.xml` with 30 systems) | the theme file was just read by `load_xml_file`, which only reads regular files: its parent is used without the `stat` |
| Theme sets (`get_theme_sets`) | listed for each system's theme path (`getThemeFromCurrentSet`): 2 `stat`s, a directory listing and a `stat` per set, per system | listed once per theme loading pass (`FileCacheScope`, below), for every thread holding a scope |
| Shared theme files (`load_xml_file`, `file_cache_key`) | each system parses `carbon.xml` again (its include path is `.../carbon/<system>/../carbon.xml`, a different string per system) | during a pass, parsed files are shared by the threads holding a scope (the main thread and each threaded-loading worker; other threads read the disk as ES does) and keyed by the path without its `folder/..` pairs when `folder` is a real folder (one `lstat` per system folder and pass): `carbon.xml` is read and parsed once. Each file has a slot (`OnceLock`) the first thread asking for it fills while the others asking for the same file wait for that parse: the threaded loading's workers no longer parse a file each when they ask for it together (Batocera's carbon, 32 systems: 178 theme file opens otherwise, 114 with the slots) |
| Existence checks of `.../<system>/../art/...` paths (`theme_file_exists`) | one `stat` per path and system (`exists` caches by string) | during a pass, answered through the `folder/..`-free spelling (`file_system_util::exists_as`): one `stat` per file; the theme's spelling is cached as ES caches it |
| Batocera's canonical paths (`theme_canonical_path`) | Batocera canonicalizes its `./..`, `././` and `~/` paths for every property: an `lstat` per path component, a `readlink` per link | during a pass, each path canonicalized once, each folder's link check asked once (see [the Batocera theme notes](/porting/batocera-theme.md)): 360,621 -> 10,563 `lstat`s with 32 systems |

Measured with the harness (`scripts/profile-screens.sh`, strace up to the
end of the scenario; DE10-Nano estimates at 600 M instructions per
second):

| Scenario | Theme `stat`s | Theme opens / reads | Themes folder listings | Home `stat`s |
|---|---|---|---|---|
| `large-startup` (30 systems, carbon, threaded loading) | 2,805 -> 156 | 265 / 460 -> 229 / 423 | 35 -> 1 (home folder opens 40 -> 6) | 103 -> 35 |
| `startup` (2 systems) | 565 -> 51 | 43 / 72 -> 38 / 67 | 7 -> 1 (home folder opens 12 -> 6) | 43 -> 31 |

Theme loading itself (`ThemeData::load_file`, callgrind, `large-startup`)
went from 71 M to 58 M instructions; together with the path
normalization of [the utilities](/porting/core-utils.md), the
instructions to the first frame went from 3.06 G to 2.80 G
(`large-startup`, -0.44 s estimated on the DE10-Nano) and from 593 M to
581 M (`startup`). The `stat`s and listings saved are about 2,700
system calls on the large home: tens of ms when the SD card is cold.
Rendered frames are identical (the harness's final screenshots).

The pass (`FileCacheScope`) is ES's unit of theme loading:
`SystemData::loadConfig` (and each threaded-loading job inside it), theme
reloads. A theme file or theme set changed during a pass is seen by the
next pass, like Batocera's `ThemeFileCache`; outside a pass every call
reads the disk, like ES. The `exists` cache keeps ES's rules: the theme's
spelling of a path is cached as ES caches it, and `reset_exists_cache`
(UPDATE GAMELISTS, reloads) forgets both spellings. Memory: the parsed
theme files of the pass (for carbon, `carbon.xml` and each system's small
`theme.xml`, a few KB each), the theme set map, the checked folders and
Batocera's canonical paths and link answers (at most 4,096 entries each,
a few hundred for carbon), all freed with the last scope; one extra `exists` cache entry per
`folder/..`-free spelling (10 for carbon). A scope takes the test lock in
tests (the pass is process-wide).

Not done, needs other files: textures of `carbon.xml` are still loaded
once per system (`.../<system>/../art/...` is a different texture key per
system, `core/resources/texture_resource.rs`; fonts are shared through
their canonical path), and `Font::get` canonicalizes its path on each call
(`lstat` per component, `core/resources/font.rs`). Both are listed in the
[follow-ups](/porting/follow-ups.md).

### Shared element data

ES keeps a full copy of the theme per system, although most elements come
out identical from one system to the next (RetroPie carbon's `carbon.xml`
defines the same views for every system; a Batocera theme has one root
file for every system and only differs where `${system.*}` variables,
subsets or system files are substituted). At the end of `loadFile`
(`ThemeData::share_elements`, `theme_data/shared.rs`, both dialects):

* each element's property vector is frozen into an exact-size `Arc`
  slice; during a loading pass (`FileCacheScope`), a list equal **bit for
  bit** to one an earlier theme of the pass froze (same names, same
  values in all six slots, floats compared by their bits) is replaced by
  that one; outside a pass, the identical lists of the theme itself are
  shared. The table (a hash of each list, the lists) lives in the pass and
  is freed with it; only the lists themes use stay. A frozen list modified
  later (a per-game theme file appended to a copy of the theme) is copied
  first;
* the storyboards and bindings (`Arc`s the components keep: immutable,
  a component's running state is in its own animator) are compared by
  content and identical ones share one `Arc`, across the themes of the
  pass like the property lists (the threaded loading's workers load the
  systems of one pass), within the theme outside a pass. The table lives
  in the pass;
* the views' element lists drop their spare capacity; the `batocera`
  extension's lists (storyboards, bindings, children, free-form
  properties, a storyboard's animations) are built without spare capacity
  (`model::push_exact`: they hold a few entries each).

The tables hash with FxHash (rustc's multiply-and-rotate hash), not
SipHash: a first version with SipHash cost 6.5 M instructions per
Batocera system, mostly hashing.

Cost (callgrind, start-up of the harness's large home, 30 systems and 5
collection loads): Batocera's carbon, theme loading 1,731 M -> 1,837 M
instructions (about 3 M per system, a third of it freeing the duplicate
storyboards: about 5 ms per system, 0.18 s in all on the DE10-Nano);
RetroPie carbon, 56.8 M -> 61.3 M (0.15 M per system, 8 ms in all). The
harness's peak heap with Batocera's carbon (`large-startup-batocera`) went from 101.7 MB to 75.7 MB
and the peak RSS from 128.9 MB to 113.0 MB; with RetroPie carbon (`large-startup`) from
52.2 MB to 50.8 MB (RSS 82.2 MB to 81.0 MB).

Every element answers exactly what its own copy answered (`getElement`,
properties, variables and substitutions are per system: only what is
identical after substitution is shared). Heap kept by the themes of 32
systems (the large home's 30 systems and 2 automatic collections, a
counting allocator around `ThemeData::load_file`):

| Theme | Before | After | Per system |
|---|---|---|---|
| Batocera's carbon (`batocera` dialect, 427 elements, 764 storyboards per system) | 23.8 MB | 5.7 MB | 744 KB -> 178 KB |
| RetroPie carbon (`retropie` dialect) | 1.77 MB | 0.61 MB | 55 KB -> 19 KB |

With Batocera's carbon, 416 of a system's 427 elements share their
properties with the other systems' (the others name system files: logo,
background...), and the 764 storyboards of a system are 42 different
ones. What a Batocera system still added (about 170 KB): the elements
themselves and their extension structs (83 KB), the theme's subsets and
settings (29 KB), storyboards (20 KB), variables (15 KB), bindings (14 KB).

The storyboards and bindings are now shared across the systems of the
pass too (`Arc` instead of `Rc`, the deduplication table in the pass, the
bindings bucketed by a hash of their source like the storyboards).
Batocera's carbon at 1280x720, seven systems (`batocera_carbon_sharing`
with `BATOCERA_CARBON_DIR`): 455 storyboards and 500 bindings, of which
217 and 347 are distinct when each theme shares only its own, 31 and 50
in a pass. Harness, `large-startup-batocera` (32 theme loads), before ->
after (with the `exists` cache change of
[core utilities](/porting/core-utils.md), 1.45 MB of it):

| Metric | Before | After |
|---|---|---|
| live heap at the first frame | 59.77 MB | 57.20 MB |
| peak heap (`perf-stats`) | 67.98 MB | 65.40 MB |
| allocations to the first frame | 1,875,804 | 1,874,233 |
| `Ir`, `ThemeData::load_file_with` (all theme loads) | 1,820 M | 1,839 M |
| `Ir` to the first frame | 3,353 M | 3,374 M |

About 1.1 MB (35 KB per system) less with Batocera's carbon, for 19 M
more instructions: the storyboards a theme parses that an earlier system
already has are now dropped too (freeing them is most of the cost), and
an `Arc`'s count is atomic. About 30 ms of start-up on the DE10-Nano (600
M instructions per second, estimated) for 1.1 MB of RAM with 32
systems; nothing per frame (components clone the `Arc`s when a theme is
applied and when an animation starts). RetroPie themes have no
storyboards or bindings: unchanged.

## ES bugs fixed

Marked `// ES bug fixed:` in the code.

| ES | Symptom in ES | Fix |
|---|---|---|
| `parseIncludes` (`ThemeData.cpp:287-313`[^es-theme-data]) | includes are followed without limit: a theme including itself, directly or through other files, recurses until the stack overflows (crash) | past `MAX_INCLUDE_DEPTH` (100) nested includes, loading fails with `Too many nested includes (does the theme include itself?) at "<include>" (resolved to "<path>")` in the usual theme error context; the reference tests run such a fixture (`es-crash-*.xml`) on the port's side only |
| `parseIncludes` (`ThemeData.cpp:287-313`[^es-theme-data]) | every include is followed, however many times: 30 files each including the next one twice make 2^30 visits (the frontend hangs at every start) | past `MAX_INCLUDES` (2000; all the files of Batocera's carbon hold 156 `<include>`s) includes in one load, loading fails with `Too many includes at "<include>" (resolved to "<path>")` |
| `resolvePlaceholders` / `parseVariables` (`ThemeData.cpp:204-227, 340-358`[^es-theme-data]) | a variable defined as `${v}${v}` doubles the previous one: 30 such lines make a 2^34-byte value (out of memory at every start) | a substitution that would make the result longer than `MAX_VARIABLE_SIZE` (64 KiB) is left out, and a longer variable is not defined, both logged; real values are colors, paths and short texts |
| `makeExtras` | `extra="true"` on an element that is neither an image nor a text dereferences a NULL component (crash) | the element is skipped and an error is logged (also when the image / text factory was never registered) |
| RESOLUTION_RECT / NORMALIZED_RECT | a value with neither 2 nor 4 space-separated numbers leaves the `Vector4f` uninitialized (undefined behavior) | zero |
| `parseIncludes` (`ThemeData.cpp:287-313`[^es-theme-data]) | the function's single `error` gets a `    from included file "...":` line for every include processed, so an error about a later include also names the earlier, already loaded sibling includes as if they were its parents (wrong message) | each include's error starts again from the theme's file chain (`setFiles`) and names only its own include; the reference tests classify the text difference as a documented deviation (fixtures `include-after-ok-*.xml`) |

## Preserved ES quirks

* Variables are inserted without overwriting: system variables
  (`system.name`, `system.theme`, `system.fullName`) win over theme
  variables, and the first definition of a theme variable wins.
* `resolvePlaceholders` inserts an empty value for an undefined variable
  (`mVariables[name]`), so a variable referenced before being defined stays
  empty even after its definition.
* A `${` without a closing `}` is kept verbatim; a `}` before `${` is
  ignored.
* `getHexColor` errors carry no `from theme ...` context; colors are read
  with `std::hex` stream extraction (stops at the first non-hex character,
  `0` when nothing is read), 6-digit colors get `FF` alpha.
* RESOLUTION_PAIR errors say `invalid normalized pair`.
* `<formatVersion>` with non-numeric text is version `0` (`strtod`);
  missing or whitespace-only text is `-404` (tag missing).
* `<resolution>` is split at the first space; without a space it is
  ignored. RESOLUTION_FLOAT divides by the height only.
* `loadFile` never pops its own path from `mPaths`; features are parsed
  after views, includes after variables.
* An element redefined with another type keeps its earlier properties and
  its position in `orderedKeys`; `extra` and the type are overwritten.
* View and element names are split on space, tab, CR, LF and comma;
  unsupported view names are ignored, unsupported features skip their
  whole block.
* `getThemeSets` keys sets by `getStem` of the folder (`my.theme` is
  named `my`); `~/.emulationstation/themes` overrides
  `/etc/emulationstation/themes`.

## Verification

These ES characterization tests force the `retropie` dialect
(`load_file_with(..., DialectSetting::RetroPie)`): in `auto`, several of
ES's error cases are Batocera constructs and re-parse in the `batocera`
dialect. The reference test compares the strict dialect with ES and checks
the `auto` detection on the same themes (see
[the Batocera theme dialect notes](/porting/batocera-theme.md)).

`cargo test` runs characterization tests in `src/core/theme_data.rs` with
small theme files in temporary directories: variables and system
variables, unterminated placeholders, includes (relative paths, merged
views and variables, error chains, parse errors in includes, each error
naming only its own include chain), resolution normalization, color
parsing, path resolution (`./`, relative, `~/`, `:/`, absolute, empty), the PATH warning
text, `getElement` type checks, element redefinition, view and element
errors, feature gating, version and XML errors with ES's exact texts,
pugixml tolerance, extras order / filtering / z-index, theme set
precedence and `ThemeException::setFiles`; the performance paths agree
with ES's (`resolve_theme_relative_path_agrees_with_es`,
`file_cache_keys_name_the_same_file`,
`theme_file_exists_agrees_with_stat_in_a_pass`) and the loading pass is
shared between threads and dropped with its last scope
(`a_loading_pass_shares_parsed_files_between_threads`,
`theme_sets_are_listed_once_per_loading_pass`).

[^es-theme-data]: ThemeData.cpp
[^es-theme-data-h]: ThemeData.h
[^es-themes-md]: THEMES.md
[^es-resource-manager]: ResourceManager.cpp
[^es-system-data]: SystemData.cpp
[^pugixml]: pugixml.cpp (v1.15, ES's submodule)
[^theme-format]: Batocera theme format extensions: specification against RetroPie ES
