---
type: Porting Notes
title: Views (ViewController, SystemView, gamelist views, camera animations)
description: "The system view and the game lists: how ES's views are ported, how a view may call the controller that is calling it, how images load without making the user wait, and the ES bugs fixed."
tags: [porting, es-app, views, viewcontroller, systemview, gamelist, animations, carousel]
status: draft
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

# Views

The controller, the system view and the game lists, ported function by
function on top of [the game list components](app-components.md),
[the data model](app-data.md) and [the video components](core-video.md).
What Batocera changes in them is in the
[game list notes](batocera-gamelist.md) and the
[Batocera views notes](batocera-views.md).

| ES | Rust, in `src/app/` |
|---|---|
| `views/ViewController` | `views/view_controller.rs` |
| `views/SystemView` | `views/system_view.rs` |
| `views/gamelist/IGameListView`, `ISimpleGameListView` | `views/gamelist/i_game_list_view.rs`, `i_simple_game_list_view.rs` |
| `BasicGameListView`, `DetailedGameListView`, `VideoGameListView`, `GridGameListView` | files of the same names |
| `animations/LaunchAnimation.h`, `MoveCameraAnimation.h`[^es-launch][^es-movecam] | `animations/launch_animation.rs`, `move_camera_animation.rs` |

## The controller and re-entrancy

In ES, a view calls the controller from its input handler, and the
controller calls the view back[^es-vc]. Here the view is borrowed at that
moment, so:

* `ViewController::get()` returns an `Rc` whose methods take `&self`. Its
  members are separate cells, never borrowed across a call into a view.
* A view's calls to the controller (go to a list, launch, reload, open the
  options) go through `window::defer` and run right after the input. In ES
  too, nothing happens in between.
* `on_file_changed` defers itself when its view is busy. A view that
  reloads itself calls `request_reload_game_list_view`, served right after.
* `init()` pushes a forwarding GUI at the bottom of the window's stack,
  where ES's `main` pushes the controller itself[^es-main].
* An animation is taken out of its slot while it advances, so its callback
  may start another one in the same slot, as ES's do.
* The views are kept in the order of their systems' addresses, as in ES's
  `std::map`: that is the drawing order.

## Game list views

ES's class hierarchy[^es-igl][^es-isgl] is made of parts and traits:
`ISimpleGameListView` holds the common members, the `SimpleGameListView`
trait their code, and `BasicGameListViewImpl` what the basic, detailed and
video views share[^es-basic][^es-detailed][^es-video][^es-grid].

* The cursor callback runs while the list is borrowed: it raises a flag,
  and the view updates its information panel right after, before the other
  children update, as in ES.
* `MetaDataPanel` holds the metadata labels, values and theme code that ES
  repeats in three views. Each view keeps its own `updateInfoPanel`,
  because ES loads the pictures in a different order in each.

## Loading images

ES reads every image of a view when it builds it, seen or not. On an SD
card that is most of the wait: with carbon and twelve systems, 265 ms of
the 317 to 387 ms the system view takes on the DE10-Nano. Here images are
built with their file unread (`ImageComponent::set_deferred`,
[resources notes](core-resources.md)). The first frame loads what it
shows; the rest follows in the background on ES's texture loader thread.
At rest, the pixels are ES's.

### System view: assets loaded visible first

* The first frame loads the logos that can show in the carousel and the
  extras ES draws.
* The others are queued so that those nearest to the selected system load
  first. A move puts its target and the logos around it at the front.
* While the carousel moves, an image not loaded yet is not drawn: reading
  it in the frame gave frames of 0.4 s in the first scrolls. At rest, it is
  loaded before the frame is drawn.
* The extras of Batocera's view are not deferred: their sizes are read
  before drawing, and Batocera themes already load on drawing
  (`AsyncImages`).

With Batocera's loader pool, the view is usable 0.6 s sooner on the
DE10-Nano with 12,600 scraped games over ten systems
([performance](../performance.md#starting)).

### Game lists

The same with RetroPie themes. An image that is hidden, or a grid row
outside the screen, reads nothing until a frame has met it. During a
transition, an image not loaded yet is not drawn. After the first drawing,
a new picture (a cursor move) is loaded at once, as in ES. With MiSTer's
menu core, a slide draws the whole list on its first frame, so the whole
list is loaded there.

### After a game

ES loads every texture again before the first frame. Here they are loaded
when drawn, or in the background after that frame, those around the
selected system first: the return from a core takes 1.34 s instead of
1.63 s on the DE10-Nano.

## Other differences from ES

* The automatic view type looks for a video or a picture in the metadata
  directly, without copying two paths per game. The scan runs at each view
  creation: an estimated 20 to 40 ms saved at 20,000 games on the
  DE10-Nano.
* The Y button's toggle runs after the input, and `game-select` after it.

## ES bugs fixed

| Where | In ES | Here |
|---|---|---|
| a list that scrolls when a game starts[^es-vc] | keeps scrolling after the game | stops ([components](app-components.md)), and its information panel is updated |
| `SystemView::onCursorChanged`[^es-sv] | two moves in one frame may leave the carousel on another system than the selected one | the second move replaces the first |
| `SystemView::populate` | a theme's logo without `path` crashes | the default image, else the system's name |
| `mShowing`, `SystemViewCarousel` | read before they are set | `false`, zero |
| `ViewController::launch` without a current view | crash | centered on the origin |
| `updateInfoPanel` on a folder | shows the previous game's last played and play count | cleared, as Batocera |
| DELETE GAME (`BasicGameListView::remove`) | deletes any path the gamelist gives as a video or image: a downloaded gamelist could name the Linux image | only a regular file inside the system's folders or ES's folder of scraped media, never Main, the menu core or `/media/fat/linux`; the others are kept and logged |

## ES quirks kept

* Controller:
  * going back to the same screen during a fade starts again from black;
  * a slide over more than two screens moves the target next to the camera
    and locks the input until its end;
  * a game list whose edge touches the screen is drawn.
* System view:
  * the wheels never set `logoSpacing`;
  * the carousel comes from the first theme that has a `system` view;
  * the fade-out of an information bar already transparent lasts 0 ms.
* Game lists:
  * deleting the second and last entry does not select the first;
  * the video view hides its image twice and leaves the marquee visible;
  * the video and grid views update their video twice per frame, so its
    fade is twice as fast;
  * `GridGameListView::setCursor` ignores `refreshListCursorPos`.

[^es-vc]: ViewController.cpp
[^es-sv]: SystemView.cpp
[^es-igl]: IGameListView.cpp
[^es-isgl]: ISimpleGameListView.cpp
[^es-basic]: BasicGameListView.cpp
[^es-detailed]: DetailedGameListView.cpp
[^es-video]: VideoGameListView.cpp
[^es-grid]: GridGameListView.cpp
[^es-launch]: LaunchAnimation.h
[^es-movecam]: MoveCameraAnimation.h
[^es-main]: main.cpp
