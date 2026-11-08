---
type: Porting Notes
title: Gamelist components (TextListComponent, RatingComponent, GridTileComponent, ImageGridComponent)
description: How ES's TextListComponent, RatingComponent, GridTileComponent and ImageGridComponent map to MiSTerStation's Rust modules, with the generic API the views use, the quirks kept and the deliberate differences.
tags: [porting, es-app, es-core, components, textlist, rating, imagegrid, gridtile]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-08T17:00:00Z }
sources:
  - { id: es-textlist, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/components/TextListComponent.h, title: TextListComponent.h }
  - { id: es-rating, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/components/RatingComponent.cpp, title: RatingComponent.cpp }
  - { id: es-gridtile, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/GridTileComponent.cpp, title: GridTileComponent.cpp }
  - { id: es-imagegrid, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-core/src/components/ImageGridComponent.h, title: ImageGridComponent.h }
---

# Gamelist components: porting notes

Part of the line-by-line port described in [the architecture](/ARCHITECTURE.md),
building on [the base components](/porting/core-components-base.md) and
[the lists](/porting/core-components-lists.md) (`IList`). Every function of
each ES file is ported in ES's order with ES's comments; quirks are kept and
marked `// ES quirk:` in the code. None of these components is a
`ThemeData::makeExtras` extra, so nothing is registered there.

## Module mapping

| ES | Rust |
|---|---|
| `es-app/src/components/TextListComponent.h` | `app::components::text_list_component` (`TextListComponent<T>`, `TextListData`, `Alignment`, `FavoriteIndicatorCallback<T>`, `REFRESH_LIST_CURSOR_POS`, `COLOR_ID_COUNT`) |
| `es-app/src/components/RatingComponent` | `app::components::rating_component` (`RatingComponent`, `NUM_RATING_STARS`) |
| `es-core/src/components/GridTileComponent` | `core::components::grid_tile_component` (`GridTileComponent`, `GridTileProperties`, `mix_colors`) |
| `es-core/src/components/ImageGridComponent.h` | `core::components::image_grid_component` (`ImageGridComponent<T>`, `ImageGridData`, `ImageGridObject`, `ScrollDirection`, `ImageSource`, `EXTRAITEMS`) |

## TextListComponent

`TextListComponent<T: 'static>` embeds `IList<TextListData, T>` and
implements `IListComponent` and `GuiComponent`[^es-textlist]. The inherited
IList API comes from `IListComponent`: `set_cursor(&T)` / `remove(&T)`
(need `T: PartialEq`), `set_cursor_index`, `get_selected`,
`get_selected_name`, `clear`, `size`, `is_scrolling`,
`stop_scrolling(focus_lost)`, `set_viewport_top` / `get_viewport_top`
(with `REFRESH_LIST_CURSOR_POS`).

Own API: `new()`, `add(name, obj, color_id)` (shadows the trait's
`add(Entry)`), `set_alignment(Alignment)`,
`set_cursor_changed_callback(Option<CursorChangedCallback>)`,
`set_favorite_indicator_callback(Option<Box<dyn Fn(&T) -> bool>>)`,
`set_font(Rc<Font>)`, `set_uppercase`, `set_selector_height`,
`set_selector_offset_y`, `set_selector_color`, `set_selector_color_end`,
`set_selector_color_gradient_horizontal`, `set_selected_color`,
`set_color(id, color)`, `set_line_spacing`, plus read accessors
`get_font`, `entries`, `cursor`. The scroll sound plays from `on_scroll`.

`CursorChangedCallback` is `component_list::CursorChangedCallback`
(`Rc<dyn Fn(CursorState)>`). It runs while the list is mutably borrowed,
so a view's callback must not borrow the view (ES's
`[&] { updateInfoPanel(); }`): capture shared state or use `window::defer`.

## RatingComponent

`RatingComponent::new()`, `set_color_shift`, `vertices()`; `set_value` /
`get_value` / `set_opacity` / `input` / `apply_theme` /
`get_help_prompts` are the `GuiComponent` overrides[^es-rating]. The value
string is parsed with `strtof` (ES's `stof`) and printed like
`std::ostream << float` (`%g`): `"0.7"`, `"1"`, `"0"`.

## GridTileComponent

`GridTileComponent::new()`, `get_default_tile_size()` (screen × 0.22),
`get_selected_tile_size`, `is_selected`, `reset`, `set_image(path)`,
`set_image_texture(Option<Rc<TextureResource>>)`,
`set_selected(selected, allow_animation, Option<Vec3>, force)`,
`set_visible` (the tile's own flag, see quirks), `force_size`,
`get_background_position`, `get_texture`, read accessors
(`default_properties`, `selected_properties`, `selected_zoom_percent`,
`image`, `background`, `is_tile_visible`)[^es-gridtile].

The image and the nine-patch background are `Rc<RefCell<_>>` children. The
250 ms cubic ease-out zoom animation (slot 3) writes the zoom into an
`Rc<Cell<f32>>` and raises a flag; the tile resizes right after its
animations advanced and before its children update, which is where ES's
`setSelectedZoom` resized.

## ImageGridComponent

`ImageGridComponent<T: ImageGridObject + 'static>` embeds
`IList<ImageGridData, T>`[^es-imagegrid]. ES calls `object->getType() ==
2` to pick the folder image: that is `ImageGridObject::is_folder`,
implemented for `FileDataRef`. API: `new()`, `add(name, image_path, obj)`,
`set_cursor_changed_callback`, `get_image_source`, plus read accessors
(`tiles`, `grid_dimension`, `start_position`, `tile_size`,
`last_row_partial`) and the `IListComponent` API.

Tiles are owned by value (`Vec<GridTileComponent>`), compared by index
where ES compares `shared_ptr`s, created by `buildTiles` (size / theme
changes) and reused while scrolling. `mCamera` is an `Rc<Cell<f32>>`
written by the camera animation (slot 2); its finished callback
(`mCamera = 0; updateTiles(false)`) raises a flag handled right after the
grid's animations advanced in `update` (where ES's callback runs), and
defensively at the start of `render`. Tiles load their images with the
synchronous `setImage` like ES (dynamic textures; the views use
`setImageAsync` for their own images).

## Deliberate differences

| Item | ES | Rust | Why |
|---|---|---|---|
| TextList marquee width | `sizeText(toUpper(name))` every frame | cached until the name, case or font changes | no per-frame allocation |
| TextList marquee speed | `sizeText("A..Z")` every frame | cached per font | no per-frame work |
| TextList row colors | `setColor` on every visible cache every frame | only when the row's color changed | same output |
| TextList favorite icon | `setResize` every frame per favorite row | only when the icon size changed | idempotent, no re-rasterization |
| GridTile `update` | re-applies the background path, corner size, `fitTo` and image max size every frame | skipped when the arguments did not change | idempotent; ES rebuilds the nine-patch and looks up its texture per tile per frame |
| GridTile `mCurrentProperties` | copied (with the background path string) on every update | interpolated values only; the path is read from the selected/default properties | no per-frame allocation |
| ImageGrid `previousTextures` | a new vector per `updateTiles` | a reused buffer | no allocation while scrolling |

## ES bugs fixed

| ES | Symptom | Fix |
|---|---|---|
| GridTile background (`GridTileComponent.cpp:57`, through `NinePatchComponent::updateColors`) | the `backgroundCenterColor` of the `default` / `selected` gridtiles (THEMES.md) is never drawn: the center of the tile background keeps the edge color[^es-gridtile] | fixed in the nine-patch (see [base components](/porting/core-components-base.md)); themes that set only `backgroundColor`, or equal center and edge colors, are unchanged |
| `TextListComponent` and `ImageGridComponent` keep `GuiComponent::onHide` (`TextListComponent.h`, `ImageGridComponent.h`) | a list scrolling when its view is hidden keeps its velocity: holding down then pressing A loses the release (`mLockInput` during the launch animation, the input manager closed during the game), so the gamelist scrolls by itself after the game[^es-textlist][^es-imagegrid] | `on_hide` stops the scrolling (`stopScrolling()`, with its STOPPED cursor event) when the velocity is not 0, then hides the children; any velocity counts, not only tiers above 0 like Batocera's `isScrolling()`, so holds shorter than 500 ms stop too |
| `TextListComponent::viewportTop` (`TextListComponent.h:299-329`) | with `UseFullscreenPaging`, a page from the bottom (top) row moves the top by the page while the cursor is outside the clamped zones: the top goes below 0, and `render`'s signed/unsigned loop then draws **no row** (41 games, 6 rows: end of the list, then 6 page-ups), or above `size - viewportHeight`, leaving blank rows at the end[^es-textlist] | the result is clamped to `[0, size - viewportHeight]`; without paging the top is always in that range already |
| TextList `mViewportHeight` | uninitialized until the first render (undefined behavior) | 0 |
| GridTile `mSelected` | read uninitialized by the constructor's `setSelected(false, false)` (undefined behavior) | starts `false` |
| ImageGrid integer divisions by a zero grid dimension | undefined behavior (after ES logs "dimension below 1") | 0, no panic on a broken theme |
| ImageGrid tiles built after the entries were first drawn (`ImageGridComponent.h`: `applyTheme`'s `buildTiles()` for a theme without default `gridtile`, run again on a theme reload; `render` clearing `mEntriesDirty` with no tiles yet) | tiles never loaded: frames without images, names or flags[^es-imagegrid] | such tiles are loaded at the next frame (`entries_dirty` set again, cleared only once tiles show the entries) |
| Rating `setValue` with no number | `std::stof` throws and ES terminates (crash on a bad gamelist value) | logs an error, value 0 |
| Rating `setValue` out of `float` range | `std::stof` throws (crash) | `strtof`'s result, clamped to [0, 1] |

## ES quirks kept

* TextList: `render` ignores `isVisible()`; a negative viewport top (now only
  set through `setViewportTop`) renders no row (ES compares it as unsigned); `applyTheme` computes the selector
  height with the line spacing in effect *before* the theme's
  `lineSpacing`; `horizontalMargin` and `selectorOffsetY` scale with the
  parent's size, `selectorHeight` with the screen height; with
  `UseFullscreenPaging` every `applyTheme` resets the viewport top to
  `REFRESH_LIST_CURSOR_POS`, and page steps use the viewport height of the
  last render; an unknown `alignment` is logged and ignored; uppercase is
  ASCII only.
* Rating: `setOpacity` does not reach the children; the constructor does
  not rasterize the stars (only `onSizeChanged` does); `a` wraps a value
  above 1 to 0.
* GridTile: `render` uses `getTransform() * parentTrans` and the tile's own
  visibility flag (`setVisible` hides the base one); `applyTheme` ignores
  `element` / `properties` and reads the `default` / `selected` gridtiles
  of the view; the selected size, padding, background image and corner
  size are reset from the default ones before the `selected` element is
  applied; `mAnimPosition` is written and never read.
* ImageGrid: `render` uses `getTransform() * parentTrans`, ignores
  `isVisible()` and draws the selected tile after popping the clip rect;
  `applyTheme`'s SIZE-only second pass resets the z-index to the default
  and the visibility to true; the "no imagegrid element" fallback
  `buildTiles()` actually triggers when the view has no `default`
  gridtile; `scrollLoop` is only read with `centerSelection`; tiles are
  always themed with view `grid`; `centerSelection` offsets the start
  position by half the rows counted in entries; with `scrollLoop` an entry
  shown twice is selected on both tiles; an animated cursor move updates
  the tiles only at the end of the 250 ms camera animation; every tile
  update stats its image path (`fileExists`); at scroll tier 3 (hard-coded)
  all tiles are hidden and get the default game image.

## Follow-ups

None open: the views built on these components are ported
(`src/app/views/gamelist/`, see the [views notes](/porting/app-views.md)).

## Verification

Characterization tests cover: TextList defaults, selector rectangle and
colors, row layout for each alignment and margin (with clamping), clip
rect, viewport centering, `REFRESH_LIST_CURSOR_POS`, fullscreen paging,
single and page steps, cursor callbacks and marquee reset, marquee timing
(delay, scroll, wrap-around copy, loop) and its rendering, the favorite
icon and its theme variable, the negative viewport top, every `textlist`
theme property including the parent-size quirk, and cache invalidation;
Rating defaults, value ↔ vertices, clamping, `%g` output, derived sizes,
color shift and opacity, `a` input, theme and render order; GridTile
defaults, `mix_colors`, immediate and animated (de)selection with the
interpolated sizes and colors, theme parsing with the pixel hack, forced
sizes and visibility; ImageGrid defaults, vertical and horizontal layouts,
grid sizes with partial rows, cursor moves and start positions over a long
list with tile reuse, the camera animation, interrupted animations,
non-animated grids, cursor callbacks, center selection with scroll loop,
the highest scroll tier, default game and folder images with theme
replacements, auto layout and padding, the fallback tile build, and the
clipped rendering with the selected tile on top. `cargo build`, `cargo
build --no-default-features`, `cargo test`, `cargo clippy --all-targets --
-D warnings`, `cargo fmt --check`, the ARMv7 `cargo zigbuild` and
`scripts/test-arm.sh` pass.

[^es-textlist]: TextListComponent.h
[^es-rating]: RatingComponent.cpp
[^es-gridtile]: GridTileComponent.cpp
[^es-imagegrid]: ImageGridComponent.h
