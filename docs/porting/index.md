# Porting notes

* [Architecture and porting rules](/ARCHITECTURE.md) - The conventions all porting notes refer to.
* [Open porting follow-ups](follow-ups.md) - Known gaps between MiSTerStation and EmulationStation left open by completed porting waves, each with the wave expected to close it.

# Engine core

* [Core dialogs: message box, text edit, input configuration, device detection](core-guis.md) - How ES's GuiMsgBox, GuiTextEditPopup, GuiDetectDevice and GuiInputConfig map to MiSTerStation's Rust modules, with the ownership design, preserved quirks and deliberate differences.
* [Video: VideoComponent, libVLC, omxplayer, FFmpeg](core-video.md) - How ES's VideoComponent and its VLC and omxplayer players map to MiSTerStation, plus the FFmpeg software player used without libVLC and on MiSTer, its static armv7 build and its performance.
* [Lists, grids, menus and editors](core-components-lists.md) - How ES's IList, ComponentList, ComponentGrid, MenuComponent, ScrollableContainer, OptionListComponent, TextEditComponent, DateTimeComponent and DateTimeEditComponent map to MiSTerStation's Rust modules, with the API, the quirks kept and the deviations.
* [HDMI-CEC input](core-cec.md) - How ES's HAVE_LIBCEC build of CECInput maps to the `cec` feature, with the libCEC FFI, the event path into InputManager, preserved quirks, deliberate differences and what still needs real hardware.
* [Base components and Window](core-components-base.md) - How ES's ImageComponent, NinePatchComponent, TextComponent, AnimatedImageComponent, BusyComponent, ButtonComponent, SwitchComponent, SliderComponent, HelpComponent, HelpStyle and the rendering half of Window map to MiSTerStation's Rust modules, with the quirks kept and the deviations.
* [Audio: AudioManager, Sound, VolumeControl](core-audio.md) - How ES's AudioManager, Sound and VolumeControl and the SDL2 audio functions they rely on map to MiSTerStation, including the SDL, ALSA, MiSTer and null output backends.
* [Resources, textures and fonts](core-resources.md) - How ES's ResourceManager, TextureData/TextureDataManager/TextureResource, Font/TextCache, ImageIO and MameNames map to MiSTerStation's Rust modules, with the FreeType, image and SVG choices.
* [Input: InputConfig, InputManager, CECInput](core-input.md) - How ES's InputConfig, InputManager and CECInput map to MiSTerStation's Rust modules, with the event-source design, preserved quirks and deliberate differences.
* [ThemeData](core-theme.md) - How ES's ThemeData (theme XML loading, variables, includes, features, element properties, theme sets and theme extras) maps to MiSTerStation's core::theme_data module.
* [Core utilities, settings, log, platform, scripting, power saver, HTTP](core-utils.md) - How ES's es-core utility layer (StringUtil, FileSystemUtil, TimeUtil, ThreadPool, ProfilingUtil, Log, Settings, platform, Scripting, PowerSaver, HttpReq, AsyncHandle) and pugixml's writer map to MiSTerStation's Rust modules.

# Batocera additions

* [Batocera settings and startup: system configuration, added keys, paths, command line, ready flag](batocera-settings-startup.md) - How MiSTerStation adds Batocera's system-level key/value store, per-system overrides, the setting keys of Batocera's features, the configurable directory layout, the new command-line options and the ready flag file, with what each costs and how it stays free when unused.
* [Batocera notifications, busy popup, UI-thread queue and splash screens](batocera-notifications.md) - How MiSTerStation adds Batocera's stacked toasts, async progress cards, GuiLoading busy popup, post-to-UI-thread queue with its main-loop wake-up, and themable loading and launch splash screens, with their costs and the differences from Batocera.
* [Settings-menu framework and file browser](batocera-menus.md) - How Batocera's settings-menu framework (group headers, description rows, submenu and text rows, setting-bound helpers, tabs, scrollbar, multi-line entries) and its gamepad file browser are re-implemented on top of ES's menus, what each costs on the DE10-Nano and how ES's menus keep their look.
* [Batocera theme dialect: parsing and parsed-data API](batocera-theme.md) - How MiSTerStation parses Batocera's theme format extensions (dialect detection, variables, filters, subsets, includes, custom views, new views, elements and properties, bindings, storyboards, menu theming) in core::theme_data, the data model and API components read, the costs, and the Batocera bugs fixed or quirks kept.
* [Batocera options engine: es_features.cfg catalog and option delivery](batocera-options.md) - How MiSTerStation re-implements Batocera's es_features.cfg catalog of emulator, core and system options, loads it lazily, and delivers the chosen values itself through command placeholders, a generated RetroArch config file and MGL options and core choice on MiSTer, with the costs and the Batocera bugs fixed.
* [Batocera sorting, filters, search and dynamic collections](batocera-sort-filter.md) - How Batocera's sorts, per-system sort, Unicode case-insensitive compare, text filter, relevance search, extra filter dimensions and dynamic-collection filters are re-implemented in file_sorts, file_filter_index and string_util, what Batocera does by default, the lean designs, the costs on the DE10-Nano, the Batocera bugs fixed and the differences from ES.
* [Batocera systems: es_systems.cfg extensions, groups, emulators, scan, statistics and theme variables](batocera-systems.md) - How MiSTerStation adds Batocera's system model to SystemData (system metadata, groups, emulators and cores, configuration overlays, gamelists next to the ROMs, the scan rules, hidden and empty systems, multi-disc content, statistics, per-system overrides, theme variables), Batocera's platform list and the directory listing cache, with their costs and the Batocera bugs fixed.
* [Batocera input helpers and HTTP: long press, on-screen keyboard, HTTP options, web images](batocera-input-http.md) - How MiSTerStation re-implements Batocera's long-press helper, on-screen keyboard, HTTP request options and web image component, with their costs, the Batocera bugs fixed and the deliberate differences.

# Platform backends

* [Vulkan backend](backend-vulkan.md) - Design of the Vulkan 1.0 renderer backend (an addition, not part of EmulationStation) and how its output is kept equal to the OpenGL and software backends.
* [Fixed-function OpenGL 1.4 / GLES 1.0 backend](backend-gl-legacy.md) - How the legacy fixed-function renderer backend maps onto EmulationStation's Renderer_GL14 and Renderer_GLES10, how it is selected, its deviations and its verification on real GL contexts.
* [Native backends: fbdev, evdev, desktop window](backend-native.md) - How the framebuffer, evdev and desktop-window backends replace SDL2 while producing SDL 2.26.5's keycodes, joystick numbering and GUIDs so es_input.cfg files keep working.
* [SDL2 and OpenGL backends](backend-sdl-gl.md) - How the SDL2 platform layer and the OpenGL 2.1 / GLES 2.0 renderer backend map onto EmulationStation's Renderer, Renderer_GL21/GLES20 and SDL usage, with deviations and verification.

# Application

* [Data model: systems, games, gamelists](app-data.md) - How ES's FileData, SystemData, Gamelist, MetaData, FileSorts, FileFilterIndex, PlatformId and UIModeController map to MiSTerStation's Rust modules, with the ownership design, the launch hook, preserved quirks and deliberate differences.

* [Gamelist and scraper menus](app-guis-gamelist.md) - How ES's GuiGamelistOptions, GuiGamelistFilter, GuiMetaDataEd, GuiFastSelect, GuiGameScraper, GuiScraperMulti, GuiScraperStart, ScraperSearchComponent and AsyncReqComponent map to MiSTerStation's Rust modules, with the ownership and re-entrancy design, the quirks kept and the deliberate differences.
* [Main menu and settings menus](app-guis-menu.md) - How ES's GuiMenu, GuiSettings, GuiScreensaverOptions and its general, video and slideshow menus, GuiCollectionSystemsOptions and GuiRandomCollectionOptions map to MiSTerStation's Rust modules, with the ownership design, the branches chosen, the quirks kept and the deliberate differences.
* [Views: ViewController, system carousel, gamelist views](app-views.md) - How ES's ViewController, SystemView, IGameListView, ISimpleGameListView, Basic/Detailed/Video/GridGameListView, LaunchAnimation and MoveCameraAnimation map to MiSTerStation's Rust modules, with the re-entrancy design, the preserved quirks and the deliberate differences.
* [Main program and screensaver](app-main.md) - How ES's main.cpp (command line, startup, main loop, shutdown) and SystemScreenSaver map to es_main.rs and system_screen_saver.rs, with the platform relaunch design, the MiSTer screen ownership in the main loop, preserved quirks and deliberate differences.
* [Collections and info popup](app-collections.md) - How ES's CollectionSystemManager and GuiInfoPopup map to MiSTerStation's Rust modules, with the singleton and re-entrancy design, Batocera's added collections, grouping, system sorts and collection files with their costs, the ES bugs fixed, the preserved quirks and the deliberate differences.
* [Gamelist components: TextList, Rating, GridTile, ImageGrid](app-components.md) - How ES's TextListComponent, RatingComponent, GridTileComponent and ImageGridComponent map to MiSTerStation's Rust modules, with the generic API the views use, the quirks kept and the deliberate differences.
* [Scrapers: TheGamesDB, ScreenScraper, command-line scraper](app-scrapers.md) - How ES's scraper layer (search handles, registry, media download and resize, the TheGamesDB JSON and ScreenScraper XML scrapers, the command line scraper) maps to MiSTerStation's Rust modules, with the preserved quirks and deliberate differences.

# MiSTer integration

* [MiSTer system integration foundations](mister-system.md) - API, cost and Main_MiSTer behaviors reproduced by the foundations of the native MiSTer Linux system menus (worker, read-write root, atomic writer, system information, MiSTer.ini parser, network status).
* [MiSTer integration porting notes](mister.md) - API map, differences from EmulationStation's launch path, Main_MiSTer quirks the MiSTer layer reproduces, and how it was verified.
