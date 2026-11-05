---
type: Porting Backlog
title: Open porting follow-ups
description: Known gaps between MiSTerStation and EmulationStation or Batocera left open by the porting waves, each with its planned fix.
tags: [porting, backlog, deviations]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-05T16:00:00Z }
sources:
  - id: backend-sdl-gl
    resource: /porting/backend-sdl-gl.md
    title: SDL2 and OpenGL backend porting notes
  - id: backend-native
    resource: /porting/backend-native.md
    title: Native backend porting notes
  - id: core-theme
    resource: /porting/core-theme.md
    title: ThemeData porting notes
  - id: core-input
    resource: /porting/core-input.md
    title: Input porting notes
  - id: core-cec
    resource: /porting/core-cec.md
    title: HDMI-CEC input porting notes
  - id: backend-vulkan
    resource: /porting/backend-vulkan.md
    title: Vulkan backend notes
  - id: es-reference
    resource: /es-reference.md
    title: Reference comparison against the real EmulationStation
  - id: app-collections
    resource: /porting/app-collections.md
    title: Collections (CollectionSystemManager, GuiInfoPopup, collection settings)
  - id: theme-rendering
    resource: /porting/batocera-theme-rendering.md
    title: "Batocera theme dialect: rendering in the core components"
  - id: batocera-theme
    resource: /porting/batocera-theme.md
    title: "Batocera theme dialect: parsing and parsed-data API"
  - id: retroachievements
    resource: /porting/batocera-retroachievements.md
    title: Batocera RetroAchievements
---

# Rendering

| Gap | ES behavior | Fix |
|---|---|---|
| Window icon embedded in the binary (`core/backend/sdl.rs`)[^backend-sdl-gl] | Loaded from `:/window_icon_256.png` through `ResourceManager` | Read it with `resource_manager::get_file_data` (ported), keeping the embedded copy as the fallback |
| Batching and vertex layout duplicated in `gl.rs`, `gl_legacy.rs` and `vulkan.rs`[^backend-vulkan] | n/a | Move them to a shared module compiled with any GPU feature |
| GL font atlas re-uploaded whole once per frame on change[^backend-sdl-gl] | `glTexSubImage2D` per glyph | Track dirty rectangles in `Texture` if profiling shows a cost |

# Screen comparisons with the reference ES

| Gap | ES behavior | Fix |
|---|---|---|
| SVG edges are anti-aliased by resvg, so vector images differ from ES on their edges (system view: 726 pixels of 921,600 beyond 2 %)[^es-reference] | nanosvg's rasterizer | Port nanosvg's rasterizer for pixel-identical SVGs |

# Input

| Gap | ES behavior | Fix |
|---|---|---|
| evdev keycodes always use SDL's default (US) keymap, and evdev text input the kernel's default US map[^backend-native] | SDL under X11 follows the desktop layout; SDL on the console (KMSDRM) types text through the tty's keymap | Keycodes: deliberate (KMSDRM's behavior, see the native backend's deliberate differences). Text: read the console keymap (`KDGKBENT`) once at start-up if non-US keyboards matter; the SDL backend is exact |

# Input (CEC)

| Gap | ES behavior | Fix |
|---|---|---|
| `cec` / `cec-rpi` features only tested without an adapter, against libCEC 8.1.7[^core-cec] | libCEC with a real adapter, libCEC 4 to 7 on older distributions | Test on a USB adapter, `/dev/cec0` and a Raspberry Pi; run the layout test against the target's libCEC |

# ES bugs decided, fixes still to make

Candidates found while sorting the `// ES quirk` markers. Decided by the
owner on 2026-11-04, see the [decisions](/research/decisions.md) ("ES
bugs and quirks"): the help bar order and ImageGrid's theme semantics
stay ES's quirks, the other candidates are bugs, fixed and listed in
their porting notes, except this one, still to be made.

| Bug | Where | Decision |
|---|---|---|
| `rasterizeAt` overwrites the source size of a shared texture: an element without a size inherits another's | `core/resources/texture_resource.rs`, test in `core/components/image_component.rs` | fixed only if the screen comparisons with ES stay identical, else kept |

# Other follow-ups

| Item | Fix |
|---|---|
| `OptimizeVRAM` only reduces images whose sides are multiples of the reduction factor (much real box art has an odd height) | keep the original size on `Texture` for `mip_for`, and compute the footprint from it in `software.rs` (`rect`, `triangle`) |
| The "OPTIMIZE IMAGES VRAM USE" switch is shown with the GPU renderers, where it does nothing | hide it in `gui_menu.rs` outside the software renderer |
| Theme textures of a shared theme file are loaded once per system: each system spells `.../<system>/../art/...` differently and `TextureResource::get` keys textures by generic path (fonts are shared through their canonical path)[^core-theme] | key them with `theme_data::file_cache_key` in `core/resources/texture_resource.rs` (about 30 loads with carbon) |
| `Font::get` canonicalizes its path on every call (one `lstat` per component) | cache the canonical path per font path |
| Populating a system builds three throwaway `String`s per game: `get_extension` in `SystemData::populate_folder`, `get_stem` in `FileData::new` (kept as the name) and again in `FileData::is_arcade_asset` | borrow slices of the path |
| Collection entries deep-copy their source's metadata (Batocera B10: about 10 to 50 MB for 20k scraped games in "all games")[^app-collections] | shared `MetaDataList` values (`Rc<str>`, copy on write) in `meta_data.rs`, used by `FileData::new_collection` and `refresh_metadata` |
| MiSTer controller screens: `add_main_mappings` reads the event node, `/proc/bus/input/devices`, `device.bin`, `/dev/mem` and `MiSTer.ini` twice per pad on the GUI thread; `save_main_mapping` / `reset_main_mappings` write on the GUI thread | load through `GuiLoading`, parse `MiSTer.ini` once per pad or per `init` |
| Closing SOUND SETTINGS re-initializes the volume control twice (re-reads `device.bin` and `Volume.dat`), as ES does in its two save functions | re-initialize only when AUDIO CARD or AUDIO DEVICE changed |
| `mister::system::enabled()` stats the `MiSTer_fb` node on every call while the system menus are on (about ten per SYSTEM SETTINGS build) | cache the framebuffer detection once per process |
| `gun_manager::rescan()` runs for the duplicate "device added" event of each pad present at start-up | skip devices already open |
| evdev `Event::TextInput` allocates one `String` per typed character (only while text input is on) | a small inline buffer |
| Closing NETWORK SETTINGS waits for the Wi-Fi worker, up to 2 s per request if `wpa_supplicant` hangs | asynchronous close (changes the worker's lifetime rules) |
| Settings are saved through a DOM copy (about 7 allocations per setting) | write them with `xml_writer::Writer` in `settings::save_file_to` (same bytes) |
| The XML parser's inner scan loop is a straight port of pugixml's (about 138 M instructions at the large start-up) | a faster byte scan, with the parser's equivalence tests |
| MAME names are loaded at start-up even with no arcade or Neo Geo system (73 M instructions) | load them on first use; the "Parsing XML file mamenames.xml" log moves |
| SIGTERM kills the program without ES's clean shutdown with the native backends outside MiSTer mode (the handler is installed only on a MiSTer and in `perf-stats` builds) | turn SIGTERM into a quit event in every build |
| Joysticks present at start-up are opened twice (ES quirk); with evdev, one fd per such pad stays open after unplugging until the next launch[^core-input] | coordinated fix in `input_manager` and both backends |
| Release builds use `panic = "abort"`: the texture loader's `catch_unwind` only guards debug and test builds; decode and SVG size limits are what protects release builds | kept deliberately: unwinding tables cost binary size and a panic is a bug to fix |
| `sTextureMap` keeps the entries of dropped textures, as in ES | remove the entry when the texture drops (as the baked variants do); bounded by the number of files meanwhile |
| MiSTer save-state loading at launch uses guessed per-core shortcuts and delays (`mister::launcher::STATE_LOAD_KEYS`) | verify on the device, core by core |
| RetroAchievements: no hash for CHD images and a few consoles (Jaguar CD, FM Towns, GameCube, Wii, PS3, `.dosz`, 3DS, `.arduboy`, `.cso`); the `cheevos` theme action of the system view; the game menu's "CURRENT CORE IS NOT COMPATIBLE" description; unlocking on MiSTer once a Main_MiSTer release supports it[^retroachievements] | CHD codecs; system view actions; the option catalog's `cheevos` feature in `gui_game_options.rs`; MiSTer detection hook |
| Three zip readers (`app/hasher/zip.rs` and the CBZ viewer, `app/content_installer/zip.rs`, `app/mister/system/update/zip.rs`) | one shared `core::utils::zip` |
| A finished web image download (theme previews, achievement badges) does not wake the main loop | post a wake-up from `web_image_component.rs` when the request ends |
| Web API: `/addgames` for a system that is not loaded answers 404; `/quit?confirm=menu` shows its own box instead of the QUIT menu | load the system from es_systems.cfg; make `gui_menu::open_quit_menu` reachable |
| Volume changes made outside MiSTerStation (other programs, Main_MiSTer's keys) are not shown; battery and network changes appear within a minute | ALSA control events and a `Volume.dat` watch, netlink, in the main loop's wait |
| The controller activity bar reads players and guns through allocating accessors (`last_known_players_device_indexes`, `gun_manager::guns`) | non-allocating accessors in `input_manager` and `gun_manager` |
| Translation catalogs: parse time and RAM, and the page residency of the CJK and Hangul fonts, are estimates | measure on the DE10-Nano |
| MiSTerStation's own messages (MiSTer system screens, web API, Zaparoo), the on-screen keyboard's key labels and country names have no translations; Batocera's `es_features` catalogs are not loaded | translators from `resources/locale/misterstation.pot`; load the feature catalogs |
| Scripting and screen reader: Batocera fires game-selected only while the game list is shown; the game list views have no showing flag (the system view has one), so a list rebuilt while hidden announces its cursor (event and speech) | a showing flag on the game list views |
| Screen reader: espeak start-up, synthesis speed and RAM are estimated for the DE10-Nano; MBROLA voices (16 kHz) would play at the wrong pitch (the output is opened at 22050 Hz) | measure on the board; read the rate from the WAV header |
| The text-entry tests of the callers (metadata editor, scraper search, game scraper, screensaver options...) still drive ES's popup, so test builds default to it instead of the on-screen keyboard | move them to the keyboard, then drop the test-build default in `gui_text_edit_popup.rs` |
| Batocera theme properties not rendered yet: text `reflexion`, `extraTextColor` and marquee scrolling; image `.gif` / `.apng` / `.m3u` playlists and `shared`; video `roundCorners` / `saturation` / `<shader>`; nine-patch `animateColor`; `menuShader`; the 30 Hz cap of infinite storyboards; theme shaders on the GL / GLES backends[^theme-rendering] | see the rendering notes' "Deferred" list |
| Batocera themes: identical elements are not shared across systems (about 0.4 MB per system with Batocera's carbon)[^batocera-theme] | the specification's hash-consing |

[^backend-sdl-gl]: SDL2 and OpenGL backend porting notes
[^backend-native]: Native backend porting notes
[^core-theme]: ThemeData porting notes
[^core-input]: Input porting notes
[^core-cec]: HDMI-CEC input porting notes
[^backend-vulkan]: Vulkan backend notes
[^es-reference]: Reference comparison against the real EmulationStation
[^app-collections]: Collections (CollectionSystemManager, GuiInfoPopup, collection settings)
[^theme-rendering]: Batocera theme dialect: rendering in the core components
[^batocera-theme]: Batocera theme dialect: parsing and parsed-data API
[^retroachievements]: Batocera RetroAchievements
