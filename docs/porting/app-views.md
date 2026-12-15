---
type: Porting Notes
title: Views (ViewController, SystemView, gamelist views, camera animations)
description: How ES's ViewController, SystemView, IGameListView, ISimpleGameListView, Basic/Detailed/Video/GridGameListView, LaunchAnimation and MoveCameraAnimation map to MiSTerStation's Rust modules, with the re-entrancy design, the preserved quirks and the deliberate differences.
tags: [porting, es-app, views, viewcontroller, systemview, gamelist, animations, carousel]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-15T11:00:00Z }
sources:
  - { id: es-vc, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/ViewController.cpp, title: ViewController.cpp }
  - { id: es-sv, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/SystemView.cpp, title: SystemView.cpp }
  - { id: es-igl, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/IGameListView.cpp, title: IGameListView.cpp }
  - { id: es-isgl, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/ISimpleGameListView.cpp, title: ISimpleGameListView.cpp }
  - { id: es-basic, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/BasicGameListView.cpp, title: BasicGameListView.cpp }
  - { id: es-detailed, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/DetailedGameListView.cpp, title: DetailedGameListView.cpp }
  - { id: es-video, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/VideoGameListView.cpp, title: VideoGameListView.cpp }
  - { id: es-grid, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/views/gamelist/GridGameListView.cpp, title: GridGameListView.cpp }
  - { id: es-launch, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/animations/LaunchAnimation.h, title: LaunchAnimation.h }
  - { id: es-movecam, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/animations/MoveCameraAnimation.h, title: MoveCameraAnimation.h }
  - { id: es-main, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/main.cpp, title: main.cpp }
---

# Views: porting notes

Part of the line-by-line port described in [the architecture](../ARCHITECTURE.md),
on top of [the gamelist components](app-components.md),
[the data model](app-data.md) and
[the video components](core-video.md). Every function of each ES
file is ported in ES's order with ES's comments; quirks are kept and marked
`// ES quirk:` in the code. Nothing is registered in `ThemeData`.

## Module mapping

| ES | Rust |
|---|---|
| `views/ViewController.{h,cpp}` | `app::views::view_controller` (`init`, `get`, `get_gui`, `deinit`, `ViewController`, `State`, `ViewMode`, `GameListViewType`) |
| `views/SystemView.{h,cpp}` | `app::views::system_view` (`SystemView`, `SystemViewData`, `SystemViewCarousel`, `CarouselType`) |
| `views/gamelist/IGameListView` | `gamelist::i_game_list_view` (`IGameListView`, `IGameListViewRef`, `input`, `render`, `get_help_style`, plus `input_children`, `add_child`, `ComponentAnimations`) |
| `views/gamelist/ISimpleGameListView` | `gamelist::i_simple_game_list_view` (`ISimpleGameListView` data, `SimpleGameListView` trait, `DESCRIPTION_SCROLL_DELAY`) |
| `views/gamelist/BasicGameListView` | `gamelist::basic_game_list_view` (`BasicGameListView`, `BasicGameListViewImpl` trait, `FileList`) |
| `views/gamelist/DetailedGameListView` | `gamelist::detailed_game_list_view` (`DetailedGameListView`, `MetaDataPanel`, `fade_components`) |
| `views/gamelist/VideoGameListView` | `gamelist::video_game_list_view` (`VideoGameListView`) |
| `views/gamelist/GridGameListView` | `gamelist::grid_game_list_view` (`GridGameListView`, `FileGrid`) |
| `animations/LaunchAnimation.h` | `app::animations::launch_animation` (`LaunchAnimation`) |
| `animations/MoveCameraAnimation.h` | `app::animations::move_camera_animation` (`MoveCameraAnimation`) |

## ViewController and re-entrancy

`ViewController::get()` returns an `Rc<ViewController>` whose methods take
`&self`[^es-vc]. Its members are per-field `Cell` / `RefCell`s that are
never borrowed across a call into a view, so a view (or a GUI) can call
the controller while the controller is dispatching to it.

* `init()` creates the controller and, like ES's `main`
  (`ViewController::init(&window)` then `window.pushGui(
  ViewController::get())`)[^es-main], pushes its forwarding GUI on the
  window stack: the bottom GUI `es_main` keeps for its shutdown loop.
  `get_gui()` returns that GUI; `deinit()` (`delete ViewController::get()`)
  removes it and drops the singleton.
* The forwarding GUI (`ViewControllerGui`) sends `input`, `update`,
  `render` and the help prompts / style to the controller; the
  `GuiComponent` defaults ES's controller inherits (`textInput`, `onShow`,
  `onHide`, `topWindow`, `onScreenSaverActivate/Deactivate`,
  `setOpacity`) reach the controller's children (the system view and the
  gamelist views, kept in `addChild` order). `mWindow->peekGui() == this`
  compares the forwarder's id.
* The controller's animation slots are its own (`AnimationSlots`): a
  controller is taken out of its slot while it advances, so the finished
  callbacks (fade second half, slide rollover restore, the launch
  sequence) run with nothing borrowed, where ES runs them, and may call
  `setAnimation` on the same slot.
* `mCamera` / `mFadeOpacity` are `Rc<Cell<_>>` shared with
  `MoveCameraAnimation` / `LaunchAnimation`[^es-launch][^es-movecam].
* `mGameListViews` (`std::map<SystemData*, ...>`) is a vector sorted by the
  systems' addresses: the map's iteration order (render, `reloadAll`).
* Calls from a view's input into the controller (`goToSystemView`,
  `goToNextGameList`, `goToPrevGameList`, `launch`, `goToGameList` from
  the system view, `reloadAll` on Ctrl-R, the screensaver start, pushing
  `GuiGamelistOptions`) are queued with `window::defer`: they run right
  after the input, where ES's call returned with nothing else in between.
* A view reloading itself (`reloadGameListView(this)` from
  `BasicGameListView::onFileChanged`, Ctrl-R) calls
  `request_reload_game_list_view(view_id, reload_theme)`: served right
  after `ViewController::on_file_changed` returns (so the launch sequence
  finds the new view, like ES) or after the current event otherwise.
* `on_file_changed` defers itself when the target view is busy (borrowed
  further up the stack, e.g. by the collection manager called from that
  view's input).

Public API beyond the contract: `get_gui`, `deinit`,
`request_reload_game_list_view`, and the read accessors `get_camera`,
`get_fade_opacity`, `is_input_locked`, `is_animation_playing`,
`get_current_view`.

## Gamelist views

ES's hierarchy (`IGameListView` ← `ISimpleGameListView` ← `Basic` ←
`Detailed` / `Video`; `ISimple` ← `Grid`)[^es-igl][^es-isgl] is composition
plus traits, like `IList`: `ISimpleGameListView` holds the data members,
the `SimpleGameListView` trait declares the virtual functions its code calls
(`populate_list`, the quick select buttons) and provides that code
(`simple_on_theme_changed`, `simple_on_file_changed`, `simple_input`), and
`BasicGameListViewImpl` provides `BasicGameListView`'s code to the basic,
detailed and video views. Each concrete view implements `GuiComponent`,
`IGameListView` and these traits by delegation, so virtual calls
(`getName`, `onFileChanged`, `setViewportTop`, `launch`, `onFocusLost`)
dispatch to the concrete view like ES[^es-basic][^es-detailed][^es-video][^es-grid].

* `IGameListView::input` is `i_game_list_view::input` (Ctrl-R) followed by
  the children; `IGameListView::render` clips to the view. The game list
  buttons, help prompts, `. .` entry, breadcrumb, folder preview and
  Batocera theme elements are Batocera's: see
  [the Batocera game list notes](batocera-gamelist.md).
* ES's `addChild` moves an existing child to the end (push, then remove
  from the old parent); `i_game_list_view::add_child` does the same, which
  the header text / image swap of `onThemeChanged` relies on.
* The text list's and the grid's cursor-changed callback runs while the
  list is borrowed: it raises a flag, and the view runs `updateInfoPanel`
  (`SimpleGameListView::cursor_changed_hook`) right after each list
  operation and after each child it updates or sends input to, so the
  panel changes before the later children update in the same frame, as in
  ES.
* The info panel fades (an animation in slot 0 of each metadata component
  calling `comp->setOpacity()`) live in the view's `ComponentAnimations`,
  advanced right before the view updates the child the component belongs
  to (the description through its container): ES's `updateSelf` runs at
  the start of the component's `update`.
* The detailed, video and grid views each declare the same metadata
  members and the same `initMDLabels` / `initMDValues` / theme code in ES;
  that code is shared in `MetaDataPanel` (same order of operations, each
  view adds the children at its own point of its constructor).
  The game an info panel shows (`info_panel_game`), the `applyTheme` of
  `md_thumbnail`, `md_marquee` and `md_image` (`apply_media_themes`) and
  the marquee hidden with Batocera themes are shared the same way. Each
  view keeps its own `updateInfoPanel` body: ES loads the panel's images
  in a different order per view (detailed: thumbnail, image, marquee;
  video: thumbnail, marquee, image), the video and grid views track
  `video_playing`, and the grid and carousel views lack some parts, so
  one shared info panel object would need an option per step.
* Videos are created with `video::create_video_component(GameList)`;
  `VideoGameListView` removes the subtitle file first with `omxplayer`.
* Images load with `setImageAsync` exactly where ES does.

### Game list images loaded visible first

Owner's decision of 2026-12-15 (the system view's mechanism of
2026-12-14, "Assets loaded visible first" below, extended; see
[the study](../research/startup-large-library.md), "Owner's decision of
2026-12-15"). ES reads every image of a game list view when it builds
the view: the theme's `background`, `logo` and image extras, the selected
game's `md_image` / `md_thumbnail` / `md_marquee` (the hidden ones too),
the grid's tiles of every row, those off the grid's area included. Here,
with a RetroPie theme (`defers_images`), those images are built with their
files unread (`ImageComponent::set_deferred`, see the
[resources notes](core-resources.md), "Deferred images"), and an image
keeps deferring the files set before its first draw:

* **The first frame of the list** draws what it shows loaded, as ES's:
  a deferred image that can show is loaded in the frame before it is
  drawn (`renderer::may_show`). One off the screen (the list still below
  the screen in the first frame of a `slide`, a grid row off the grid's
  area) or hidden (`md_thumbnail` and `md_marquee`, hidden by default)
  is not drawn and reads nothing. With MiSTer's menu core, the first
  frame of a `slide` records the page of both screens, so the whole list
  shows in it and is loaded there, as before.
* **Background.** An image a frame met without drawing it takes a step of
  its loading on ES's texture loader thread at each of its updates (the
  view's updates, the current view's only), until it is loaded; the loader
  wakes the main loop after each load. Nothing runs once loaded.
* **While the transition moves** (`slide`, `fade` and the launch effect,
  after their first frame: `image_component::set_deferred_loads_wait`,
  set by `ViewController::render`), an image still to load is not drawn:
  it shows once loaded (a move never waits for a file). At rest every
  image shows loaded: the view is ES's.
* **After the first draw**, a file set (a cursor move, the grid's tiles
  changing) is loaded at once, as ES's: what the user moves to is never
  left for later.
* **Batocera themes** are left as they are: their dynamic images load when
  first drawn (`AsyncImages`, on by default with them) and their layout
  reads some sizes before drawing.

The return from a game is drawn first too: the textures `reloadAll`
reloads are left for later and loaded when first bound or in the
background (see the [resources notes](core-resources.md), "Textures
reloaded after a game"); `ViewController::render` queues them after the
first frame since the return, the system view's around the selected
system first (`SystemView::hurry_reloads`).

Tests: `images_load_visible_first` (the detailed view: built unread, a
frame at rest loads what shows, a frame off the screen reads nothing and
the updates load the rest, then the same view), and the image's
`deferred_images_off_the_screen_or_moving_load_in_the_background`.

## SystemView

`SystemView` embeds an `IList<SystemViewData, SystemDataRef>`[^es-sv].
`mCamOffset`, `mExtrasCamOffset`, `mExtrasFadeOpacity` and `mSystemInfo`
are shared with the animation closures. The fade-out's finished callback
records the game count; the text (`N GAMES AVAILABLE` /
`CONFIGURATION`) is set right after the animations advanced in `update`,
where ES's callback runs (the view has no children). `carousel_layout` is
the type-dependent part of `renderCarousel`.

### Assets loaded visible first

Owner's decision of 2026-12-14 (start-up study, see
[the study](../research/startup-large-library.md), "Owner's decisions of
2026-12-14"). ES builds every system's carousel logo and image extras
when the view is populated, each read and an SVG logo parsed twice and
rasterized, before the first frame: with carbon and twelve carousel
entries, 265 ms of the 317-387 ms the view takes on the DE10-Nano. Here
`populate` builds the same components with their images deferred
(`ImageComponent::set_deferred`, see the
[resources notes](core-resources.md), "Deferred images"):

* **First frame.** What the frame draws is loaded at once, as ES loads it,
  before it is drawn: the logos that can show inside the carousel's area
  (`logo_may_show`: within their maximum size around their place, the
  scale at most 1; a rotated logo always), and the extras ES draws. ES's
  buffer logos, outside the carousel's area (no pixel drawn), are not
  drawn while still deferred. The first frame is ES's, pixel for pixel.
* **Background.** At the end of the first frame (`start_assets`), the
  other systems' logos and extras go to ES's `TextureLoader` thread, the
  farthest from the selected system first, so that the nearest come out
  of its queue first (it takes the newest request first). Each update
  advances them (`advance_assets`): an image is laid out once its file
  is read and its raster queued; a loaded one leaves the list. With the
  last one the list is empty and nothing runs any more (the loader thread
  is ES's and waits on its condition variable).
* **Navigation.** A cursor move (`hurry_assets`) puts the assets of the
  target and of the logos around it (half the logos shown plus ES's
  resting buffer) at the front of the loader's queue, the target's own
  first out. While the carousel moves (a held direction, a move's
  animation: `assets_wait`), a logo or extra still deferred is not drawn:
  it shows as soon as the loader has loaded it (a move never waits for a
  file; measured, loading it in the frame made frames of 0.4-0.45 s in
  the first scrolls). At rest, one still deferred is loaded in the frame
  before it is drawn, as ES had loaded it: the view at rest is ES's.
* **Extras of Batocera's view.** Not deferred: its renderer reads their
  sizes before drawing them, and Batocera themes load them on draw
  (`AsyncImages`) anyway. The logos are deferred in both views.
* **MiSTer's menu core.** The pictures of the next steps are named again
  once the last asset is loaded (their sizes are known then).

## Deliberate differences

| Item | ES | Rust | Why |
|---|---|---|---|
| Calls from a view into the controller | synchronous | after the current input (`window::defer`) | the view is borrowed; nothing happens in between |
| `y` (favorite / collection toggle) | `toggleGameInCollection` inline; `game-select` fired when it returns false | toggled after the input, `game-select` fired then if it returns false | the collection manager updates this view through the controller |
| `updateInfoPanel` from the list callback | inside the list operation, once per `onCursorChanged` | once right after the operation | the list is borrowed; the state seen is the final one (differs only for `IList::remove`'s callback-before-erase quirk) |
| Removed views leave `mChildren` | when the last `shared_ptr` goes | when removed from the map | same children once the current view is reassigned |
| `getCursor() == NULL` events in `goToStart` / `ISimpleGameListView::input` | "NULL" branches | not ported | the cursor is never null (a placeholder at least) |
| `std::map` of views | keyed by pointer | vector sorted by address | same order, no allocation per lookup |
| The system view's logos and image extras | read (logos rasterized) when the view is built | read when first drawn or in the background, the target of a move first ("Assets loaded visible first") | owner's decision of 2026-12-14: with Batocera's loader pool, the view usable 0.6 s sooner warm with 12,600 scraped games over ten systems; the same pixels at rest |
| A game list view's images (RetroPie themes) | read when the view is built (hidden ones included), the grid's off-area rows too | read when first drawn or, once a frame met them off the screen or during a view transition, in the background; the files set after the first draw at once ("Game list images loaded visible first") | owner's decision of 2026-12-15: what is never drawn is never read; the same pixels at rest; with MiSTer's menu core the list's opening is unchanged (its slide's page shows the whole list) |
| The textures after a game | every non-dynamic texture reloaded by `Window::init` before the first frame | reloaded when first drawn or in the background after the first frame, the system view's around the selected system first | owner's decision of 2026-12-15: the return from a core 0.3 s sooner on the DE10-Nano (1.63 -> 1.34 s); the same pixels |
| The automatic view type (`getGameListView`) | `getVideoPath()` and `getThumbnailPath()` of every game (two `std::string` copies, Batocera's `LocalArt` read up to four times per game), until a video is found | without `LocalArt`, the `video`, `thumbnail` and `image` metadata tested in place, the setting read once | the same answers (without local art they are those values); the scan runs at each view creation and reload, and with a theme that has a video view and a library without videos (usual on MiSTer) it reads every game: 20-40 ms at 20,000 games on the DE10-Nano (estimated), now a few ms |

## ES bugs fixed

| ES | Symptom | Fix |
|---|---|---|
| Gamelist views hidden while their list scrolls (`ViewController::launch` → `onHide`) | the list kept its velocity after the game (lost release), see [gamelist components](app-components.md)[^es-vc] | the lists stop in `on_hide`; the detailed, video and grid views then run their info panel update for the list's STOPPED event, as ES's synchronous cursor callback would |
| `SystemView::onCursorChanged` (`SystemView.cpp:277-279`) | "we're not going anywhere" returns when the camera is already on the target even while the carousel animation of a previous move, not started yet, heads elsewhere: two moves in the same frame (likely at a low frame rate), or a non-animated `goToSystem` right after a move, leave the carousel on another system than the selected one[^es-sv] | return only when animation 0 is not playing; otherwise the move's animation replaces it as for any other move |
| `SystemView::populate` (`SystemView.cpp:50`) | the logo's `path` is read unchecked (`properties.at`: an exception, so a crash, when the `logo` image has none; Batocera's dialect leaves it out when the file is missing)[^es-sv] | no path is an empty one: the `default` image, else the system name's text, as for a path naming no file (`a_logo_without_path_falls_back_to_the_text`) |
| `mShowing` | uninitialized until `onShow` / `onHide` (undefined behavior) | `false` |
| `SystemViewCarousel` | uninitialized until `getDefaultElements` (undefined behavior) | zeroed |
| `ViewController::launch` | dereferences `mCurrentView` unchecked (crash without a current view) | the launch is centered as for a view at the origin |
| `DetailedGameListView::updateInfoPanel` (and the video and grid views) | on a folder, last played and play count keep the previous game's values | cleared as Batocera does (`setValue("")`: last played "never", play count empty) |
| `BasicGameListView::remove` (`BasicGameListView.cpp`, the four `removeFile` calls)[^es-basic] | DELETE GAME removes whatever video, image, thumbnail and marquee path the gamelist holds: an absolute path or one climbing out with `..` in a downloaded gamelist deletes any file (as root on MiSTer: Main, the menu core or the Linux image), against the intent of deleting the game's "related/scraped files" | `FileData::delete_owned_file`: only a regular file (not a link) whose real folder is inside one of the system's folders or ES's scraped media folder of the system (`~/.emulationstation/downloaded_{images,videos,media}/<system>`), never `/media/fat/{MiSTer,menu.rbf,linux/}`; the others are kept and logged (`DELETE GAME: keeping "...": ...`); the same check covers the multi-disc content files of [G-3](batocera-launch.md) |

## ES quirks kept

* Controller: the fade fast-forward reads `mFadeOpacity` after the skipped
  first half set it to 1, so going back to the same screen restarts the
  fade in from black; a rollover slide (more than two screens) moves the
  target view next to the camera and locks input until the animation ends;
  a pre-existing `mLockInput` makes any slide restore the view position;
  render culling bounds are inclusive, so neighbouring gamelists whose
  edge touches the screen are rendered.
* System view: `render` applies `getTransform() * parentTrans` (component
  first); the wheels never set `logoSpacing`; the carousel comes from the
  first system theme having a `system` view (systems before it apply the
  defaults again); the info bar fade-out of a fully transparent bar has a 0 ms
  duration.
* Gamelists: `remove` never selects the first entry when the second and
  last one is removed (`gamePos > 1`, grid `gamePos - 1 > 0`); the video
  view hides the image twice and leaves the marquee visible; the video and
  grid views update their video twice per frame (child, then again), so
  its fade runs twice as fast; `GridGameListView::setCursor` ignores
  `refreshListCursorPos`.

## Verification

Characterization tests cover: `MoveCameraAnimation` easing and
`LaunchAnimation` zoom / center / fade at t = 0, 0.5, 1; the view type
setting; the system view navigation and camera with the instant, slide and
fade transitions (times, rollovers both ways, input lock, fast-forward
quirk); the launch sequence values (slide zoom at 750 ms, fade at 400 ms,
non-game refusal); `onFileChanged` routing; view removal; render culling;
kid mode without the start menu; START opening `GuiMenu` from the system
view and from a game list, SELECT opening `GuiGamelistOptions` on its
release (pushed after the view's input); `goToStart` fallback; the window
forwarder; the automatic view type (basic / detailed / video, grid
setting); preload, entering a gamelist from the system view input, quick
system select, the reload on a metadata change keeping the cursor, back to
the system view, `reloadAll`; the basic view population (folders, colors,
placeholder, prompts), folder navigation with the cursor stack, cursor
stack rebuild, removal with file deletion and the selection quirk, random
selection and viewport; the detailed metadata values, layout and the
same-frame fade on fast scrolling; the video view setup quirk and video
path; the grid cursor, folder repopulation and theme repopulation; the
system view defaults, text logos, carousel layout and extras order for each
type, cursor animations (shortest path, wrap-around, info text), instant
transition and help prompts. `cargo fmt --check`, `cargo build`, `cargo
build --no-default-features`, `cargo test`, `cargo clippy --all-targets --
-D warnings`, the ARMv7 `cargo zigbuild` and `scripts/test-arm.sh` pass.

[^es-vc]: ViewController.cpp
[^es-sv]: SystemView.cpp
[^es-igl]: IGameListView.cpp
[^es-isgl]: ISimpleGameListView.cpp
[^es-launch]: LaunchAnimation.h
[^es-movecam]: MoveCameraAnimation.h
[^es-main]: main.cpp
[^es-basic]: BasicGameListView.cpp
[^es-detailed]: DetailedGameListView.cpp
[^es-video]: VideoGameListView.cpp
[^es-grid]: GridGameListView.cpp
