# Directory Update Log

## 2026-11-06
* **Update**: [Batocera translation notes](/porting/batocera-locale.md): the MiSTer system screens', content installer's and Zaparoo's messages rewritten as whole templates, ES's option values (power saver, SAVE METADATA, transition, UI mode, screensaver choices) shown translated with their stored values unchanged, MiSTer.ini's INPUT and FULL in a context of their own, the extractor fixed (multi-line strings, trailing commas, test modules), the ten languages completed again (1,334 messages, translations under review), costs and verification updated; [follow-ups](/porting/follow-ups.md): the untranslated-messages row narrowed to the review and the feature catalogs.
* **Update**: [Batocera views notes](/porting/batocera-views.md): game name decorations (V4) with RetroPie themes: only the decorations Batocera leaves off by default, and the tags, apply when turned on; the rows that do nothing listed; `fullName` bindings keep Batocera's decorations; [features](/research/batocera/features.md): V4 status; [follow-ups](/porting/follow-ups.md): row removed.
* **Update**: [Batocera translation notes](/porting/batocera-locale.md): MiSTerStation's own messages translated (machine translations under review) in French, German, Spanish, Italian, Portuguese (Brazil, Portugal), Japanese, Korean, Simplified Chinese and Russian from `scripts/locale-extra/` (merged by `gen-locale.py`, Batocera's translation wins, placeholders and plural forms checked), the review procedure, the on-screen keyboard's RESET and CANCEL keys and the Wi-Fi country names translated; [follow-ups](/porting/follow-ups.md): the untranslated-messages row narrowed.
* **Update**: [Decisions](/research/decisions.md): game name decorations with RetroPie themes (opt-in ones only).
* **Update**: Porting notes ([core resources](/porting/core-resources.md), [native backend](/porting/backend-native.md), [base components](/porting/core-components-base.md)): theme textures keyed by their file, texture map pruning, `rasterizeAt` fix, `OptimizeVRAM` for odd sizes, no clear under an opaque layer, the VRAM switch hidden with the GPU renderers (WP1); [decisions](/research/decisions.md): `rasterizeAt` fixed.
* **Update**: GPU backend notes ([SDL2 and OpenGL](/porting/backend-sdl-gl.md), [legacy OpenGL](/porting/backend-gl-legacy.md), [Vulkan](/porting/backend-vulkan.md)): shared `backend::gpu` helpers, partial texture uploads, Batocera screen effects and frame read-back on GL / GLES, Vulkan swapchain format choice (WP2).
* **Update**: [Batocera theme rendering notes](/porting/batocera-theme-rendering.md): text marquees, reflections and `extraTextColor`, the nine-patch `animateColor` pulse, infinite storyboards capped at 30 Hz, video `roundCorners` / `saturation`, `menuShader` deferred with its reason; [screensaver and video notes](/porting/batocera-screensaver-video.md): the video theme properties table (WP13).
* **Update**: [Batocera views notes](/porting/batocera-views.md): the game carousel view (V1) and the game name decorations (V4) with region flags from flag-icons (MIT, `LICENSES/flag-icons.txt`), applied with batocera themes only; [features](/research/batocera/features.md): V1 and V4 done (WP14).
* **Update**: [Performance baseline](/research/performance-baseline.md): WP1 and WP2 results; [follow-ups](/porting/follow-ups.md): closed rows removed, the theme properties row narrowed, two rows added.

## 2026-11-05
* **Update**: [Input notes](/porting/core-input.md): each joystick present at startup opened once (ES bug fixed), typed text without allocation, the players generation for the controller bar; [native backend notes](/porting/backend-native.md): evdev text from the console keymap (`evdev_kbd`), `joystick_instance_id`, `InputText`; [SDL2 and OpenGL notes](/porting/backend-sdl-gl.md): window icon read through `ResourceManager`; [Batocera overlays notes](/porting/batocera-overlays.md): controller bar following the players' generation, pad battery levels on `power_supply` uevents; [follow-ups](/porting/follow-ups.md): six rows closed.
* **Update**: [Core utilities notes](/porting/core-utils.md): the shared zip reader `core::utils::zip` (one reader for the ROM hasher, the CBZ viewer, the content installer and the MiSTer updater; strictest checks kept; -10 KB on the DE10-Nano build); the [content installer](/porting/batocera-content.md), [MiSTer updater](/porting/mister-system-update.md), [save states and viewers](/porting/batocera-save-states-viewers.md), [RetroAchievements](/porting/batocera-retroachievements.md) and [Batocera data](/porting/batocera-data.md) notes point to it.
* **Update**: [Batocera RetroAchievements notes](/porting/batocera-retroachievements.md): CHD images hashed through a pure Rust reader (chd-rs, `LICENSES/chd-rs.txt`), `.cso` images as their ISO, and the Atari Jaguar CD, FM Towns, GameCube, Wii, Nintendo 3DS, PlayStation 3, MS-DOS `.dosz` and `.arduboy` rules (checked against rcheevos); [follow-ups](/porting/follow-ups.md): the RetroAchievements row narrowed, the zip readers row closed.
* **Update**: [Batocera overlays notes](/porting/batocera-overlays.md): network and battery indicator and volume box driven by netlink, ALSA control events and a `Volume.dat` inotify watch in the main loop's wait (`core::wait_fds`, minute fallback without netlink), web image downloads waking the loop; [audio notes](/porting/core-audio.md): mixer events handled by `getVolume` as Batocera's, the outside volume watch; [main program notes](/porting/app-main.md): the watched descriptors in the main loop's wait; [follow-ups](/porting/follow-ups.md): two rows closed.
* **Update**: [Native backend notes](/porting/backend-native.md): software rasterizer pixel loops (specialized spans, bit-identical to the general loop, measurements and DE10-Nano estimate); results in the [performance baseline](/research/performance-baseline.md); two [follow-ups](/porting/follow-ups.md) added.
* **Update**: [Theme notes](/porting/core-theme.md) and [Batocera theme notes](/porting/batocera-theme.md): theme element data shared across the systems of a loading pass (WP12); results in the [performance baseline](/research/performance-baseline.md).
* **Update**: [Input helpers notes](/porting/batocera-input-http.md): password entry (dots, the last typed character for 1 s) on every password field, the keyboard in test builds; [accessibility notes](/porting/batocera-accessibility.md): masked passwords said as "password"; [scraper engines notes](/porting/batocera-scraper-engines.md): IGDB and HfsDB account rows; [web API notes](/porting/batocera-web-api.md): masked token.
* **Update**: [Collections notes](/porting/app-collections.md): collection messages as Batocera's notifications; [sort and filter notes](/porting/batocera-sort-filter.md), [game list GUIs](/porting/app-guis-gamelist.md), [data notes](/porting/batocera-data.md), [data model notes](/porting/app-data.md): the genre filter on Batocera's normalized genres; [features inventory](/research/batocera/features.md): A5 and F9 point to the decisions.
* **Update**: MiSTer system notes ([menus](/porting/mister-system-menus.md), [input](/porting/mister-system-input.md), [network](/porting/mister-system-network.md), [settings](/porting/mister-system-settings.md)) and [menu notes](/porting/app-guis-menu.md): Main_MiSTer mappings read and written behind the busy popup, the framebuffer detected once, SOUND SETTINGS re-opening the volume control only when its rows changed, NETWORK SETTINGS closed without waiting for the Wi-Fi worker (which a quit now waits for).
* **Update**: [Scripting](/porting/batocera-scripting.md) and [accessibility](/porting/batocera-accessibility.md) notes: the game list views announce the selected game only while shown; [RetroAchievements notes](/porting/batocera-retroachievements.md): system view actions with `cheevos`, "CURRENT CORE IS NOT COMPATIBLE"; [web API notes](/porting/batocera-web-api.md): `/addgames` for unloaded systems, `/quit?confirm=menu`; [views notes](/porting/app-views.md): START / SELECT tests, a system logo without path (ES bug fixed); [Batocera game list notes](/porting/batocera-gamelist.md): the letter overlay; [follow-ups](/porting/follow-ups.md): closed and new rows.
* **Update**: [Data model notes](/porting/app-data.md) (memory per game: copy-on-write metadata, shared paths and keys, value offsets in the shared buffer, borrowed stems and extensions), [collections notes](/porting/app-collections.md) (B10 done), [follow-ups](/porting/follow-ups.md) (two rows closed, two added); results in the [performance baseline](/research/performance-baseline.md).
* **Update**: Porting notes ([core utilities](/porting/core-utils.md), [main program](/porting/app-main.md)): word scans of the XML parser, the settings writer, the MAME names on first use, SIGTERM as a quit event with the native backends; the closed [follow-ups](/porting/follow-ups.md) removed; results in the [performance baseline](/research/performance-baseline.md).
* **Update**: [Core resources notes](/porting/core-resources.md): `OptimizeVRAM` (Batocera B6) implemented for the software renderer, mip levels counted in `MaxVRAM`; [Batocera report](/research/batocera/report.md) and [resources and rendering study](/research/batocera/resources-render.md): B6 marked done; results in the [performance baseline](/research/performance-baseline.md); two [follow-ups](/porting/follow-ups.md) added.
* **Update**: Backend notes ([native](/porting/backend-native.md), [SDL2 and OpenGL](/porting/backend-sdl-gl.md), [legacy OpenGL](/porting/backend-gl-legacy.md), [Vulkan](/porting/backend-vulkan.md)): display list vertex arenas, unchanged GPU frames skipped, swaps without VSync paced (wave 6 group C); results in the [performance baseline](/research/performance-baseline.md).
* **Update**: [Decisions](/research/decisions.md): mouse and touch, password entry, region flags, CHD hashes, genre filter, collection notifications.
* **Update**: [Porting follow-ups](/porting/follow-ups.md) triaged against the code (closed rows removed, open rows reworded, collection metadata sharing B10 added) and the deferred and integration lists of the porting notes brought up to date.
* **Update**: [Input notes](/porting/core-input.md): an axis jumping from + to - without passing through the dead zone is reported as a release then a press; [theme notes](/porting/core-theme.md): a `parseIncludes` error names only its own include chain (both ES bugs fixed, were preserved quirks); [reference comparison](/es-reference.md): the include error text is a documented deviation; [follow-ups](/porting/follow-ups.md): both rows leave the "to decide" table.
* **Update**: Porting notes ([data model](/porting/app-data.md), [game list GUIs](/porting/app-guis-gamelist.md), [menu GUIs](/porting/app-guis-menu.md), [scrapers](/porting/app-scrapers.md), [views](/porting/app-views.md), [list components](/porting/core-components-lists.md), [core GUIs](/porting/core-guis.md)): the ES bug-or-quirk candidates decided as bugs are fixed (unset date shown empty, batch scraping keeps the sort name, folders clear the play count and last played, the input configuration list auto-scrolls, `launch` without a current view, `getSelected` with no selection, `--scrape` SIGINT, gamelist saves reset the changed flag); [follow-ups](/porting/follow-ups.md) keep `rasterizeAt`, `parseIncludes` and the axis jump; [reference comparison](/es-reference.md): re-saved gamelist entries compared regardless of their order.
* **Update**: [Theme notes](/porting/core-theme.md), [core utilities notes](/porting/core-utils.md), [Batocera theme notes](/porting/batocera-theme.md) and [Batocera systems notes](/porting/batocera-systems.md): theme loading pass shared by every thread, theme file `stat`s and listings, borrowed generic paths (wave 6 group F).
* **Update**: [Input notes](/porting/core-input.md) and the MiSTer system notes ([services](/porting/mister-system-services.md), [settings](/porting/mister-system-settings.md), [menus](/porting/mister-system-menus.md), [Bluetooth](/porting/mister-system-bluetooth.md)): `es_input.cfg` parsed once, no allocation per axis event, process scans from `comm` and pid files, remembered password and time zone checks, Bluetooth reset setting read on the worker (wave 6 groups H and I).
* **Update**: [Performance baseline](/research/performance-baseline.md): groups F, H and I results; [follow-ups](/porting/follow-ups.md): their remaining items.
* **Update**: [Decisions](/research/decisions.md): the owner's decisions on the ES bug-or-quirk candidates; [follow-ups](/porting/follow-ups.md) point to them.

## 2026-11-03
* **Update**: [Data model notes](/porting/app-data.md) and [core utilities notes](/porting/core-utils.md): wave 6 performance sections (compact metadata values, filter index keys, gamelist writes from the parsed document, XML parse buffer as string table, streaming XML writer, compact MAME name lists and flat-list reader); results in the [performance baseline](/research/performance-baseline.md).
* **Update**: [Architecture](/ARCHITECTURE.md): the reference checkouts live in `target/ref/` (no machine-specific paths).
* **Update**: Main loop frame pacing (wave 6 group A) documented in the [main program](/porting/app-main.md), [native backend](/porting/backend-native.md) and [SDL2 and OpenGL backend](/porting/backend-sdl-gl.md) notes; results in the [performance baseline](/research/performance-baseline.md).

## 2026-11-02
* **Update**: Porting notes ([core utilities](/porting/core-utils.md), [base components](/porting/core-components-base.md), [list components](/porting/core-components-lists.md), [main](/porting/app-main.md)): settings lookup cache, screensaver reads without copies, single row walk in ComponentList (wave 6 group D); results in the [performance baseline](/research/performance-baseline.md).
* **Update**: [Core resources notes](/porting/core-resources.md): wave 6 performance (resource SVG raster cache, allocation-free texture recency list, bundled fonts mapped once, reloadable list pruning), `OptimizeVRAM` and font atlas analysis; [performance baseline](/research/performance-baseline.md): phase B results section.
* **Creation**: Added the [performance baseline](/research/performance-baseline.md) (wave 6, phase A): the per-screen measurement harness (`scripts/profile-screens.sh`, feature `perf-stats`), the baseline against the reference ES, ranked hot spots and the split for the optimization agents.
* **Update**: [Development](/development.md): the `perf-stats` feature and the measurement harness. [Roadmap](/roadmap.md): wave 6 in progress.
* **Creation**: Added the [Batocera screen reader notes](/porting/batocera-accessibility.md) (T1): espeak-ng process per utterance played through MiSTerStation's output, F3 and OTHER SETTINGS switch, install instructions for MiSTer and Raspberry Pi OS.
* **Creation**: Added the [Batocera locale notes](/porting/batocera-locale.md): translation catalogs (T2), right-to-left layout (T3), language switching (T5).
* **Update**: [Core resources notes](/porting/core-resources.md): bundled subset fallback fonts (T4), fallback font bytes mapped once and shared (B8), right-to-left text, Hangul reference-test deviation.
* **Update**: [Batocera report](/research/batocera/report.md): B8 done for the fallback fonts; [follow-ups](/porting/follow-ups.md): catalog and font measurements, untranslated messages.
* **Creation**: Added the [Batocera RetroAchievements notes](/porting/batocera-retroachievements.md) (hashes checked against rcheevos); GAME SETTINGS is always shown and holds the account settings.
* **Creation**: Added the [Batocera web API and Zaparoo notes](/porting/batocera-web-api.md); the API runs with the main loop, follows game launches, and the game menu offers Zaparoo tag writing.
* **Creation**: Added the [Batocera content installer and theme downloader notes](/porting/batocera-content.md).
* **Update**: [Save states and viewers notes](/porting/batocera-save-states-viewers.md): wiring recorded (registration, launch placeholders and end of game, image viewer items, GAME MEDIA and SAVESTATES in the game menu, CBZ on the hasher's zip reader).
* **Creation**: Added the [Batocera save states and media viewers notes](/porting/batocera-save-states-viewers.md) (feature `pdf`).
* **Creation**: Added the [Batocera overlays notes](/porting/batocera-overlays.md): clock, controller activity, network and battery indicator, volume box, frame-rate box, FPS limit, message box icons.
* **Update**: [Decisions](/research/decisions.md): event scripts that ES waits for stay waited for.
* **Creation**: Added the [Batocera event scripts notes](/porting/batocera-scripting.md); the [core utilities notes](/porting/core-utils.md) gain a Scripting section; the start, game-selected, system-selected and screensaver-start events are fired by the startup code, the views and the screensaver.
* **Update**: Batocera's background music is wired into the application (startup, game and MiSTer core returns, screensaver, video lowering, system playlists, L3/R3 next song, song title toasts) and the window draws the light gun border and crosshairs ([Audio](/porting/core-audio.md), Integration section).
* **Update**: [Scrapers notes](/porting/app-scrapers.md): Batocera's scraper core, background scraper, scraper screens and the wiring of the [scraper engines](/porting/batocera-scraper-engines.md).
* **Update**: [MiSTer system menus notes](/porting/mister-system-menus.md): services, security, storage and network shares, MiSTer.ini video and audio, date and time, updates and Linux update, system information screens.
* **Creation**: Added the [Batocera input notes](/porting/batocera-input.md) (configuration lookup, automatic pads, players, light guns, controller settings); [input notes](/porting/core-input.md) link them.
* **Update**: [Audio notes](/porting/core-audio.md): Batocera background music, favorite songs, music menus, shared native audio output, ALSA mixer fallback; the DE10-Nano build adds the `music` feature.
* **Creation**: Added the [Batocera screensaver and video notes](/porting/batocera-screensaver-video.md); [video](/porting/core-video.md) and [main program](/porting/app-main.md) notes updated.
* **Creation**: Added the [MiSTer system menus notes](/porting/mister-system-menus.md) (network and Wi-Fi, Bluetooth, controllers).
* **Creation**: Added the [Batocera scraper engines notes](/porting/batocera-scraper-engines.md).
* **Creation**: Added the [Batocera application-layer integration notes](/porting/batocera-integration.md); the app porting notes record what it wired.
* **Update**: [Input notes](/porting/core-input.md), [controller mappings notes](/porting/mister-system-input.md), [native backend notes](/porting/backend-native.md), [base components and window notes](/porting/core-components-base.md) and [theme rendering notes](/porting/batocera-theme-rendering.md): InvertButtons helpers, players' controllers provider, Main_MiSTer mapping save and read-back, joystick device paths, menu background blur and screen view extras.
* **Update**: [Batocera input helpers and HTTP](/porting/batocera-input-http.md): on-screen keyboard layouts added for German, Spanish, Italian, Portuguese (Portugal, Brazil) and Japanese kana.
* **Creation**: Added the [Batocera emulator and option menus notes](/porting/batocera-emulator-menus.md) and the [Batocera theme rendering notes](/porting/batocera-theme-rendering.md); [collections notes](/porting/app-collections.md): dynamic collections, theme `collections.info`, collection settings menu.
* **Creation**: Added the [Batocera system view and view controller notes](/porting/batocera-views.md) (`TransitionStyle` defaults to `auto`, `StartupSystem` to `lastsystem`) and the [Batocera game list views notes](/porting/batocera-gamelist.md).
* **Update**: [Main menu notes](/porting/app-guis-menu.md): Batocera's main menu additions (entries, gamelist tools, theme configuration, hooks of later features), costs and the main menu screen comparison.
* **Update**: [Gamelist and scraper menus notes](/porting/app-guis-gamelist.md): Batocera's game menu, list options, filter dimensions and dynamic collection editor, metadata editor rows and media browsers, per-game and per-system options; the unset release date fix.
* **Creation**: Added the [native MiSTer updater notes](/porting/mister-system-update.md); the DE10-Nano build uses `--features mister-linux-update` ([Development](/development.md), [Quickstart](/quickstart.md), [Architecture](/ARCHITECTURE.md)).
* **Update**: [Batocera systems notes](/porting/batocera-systems.md): `resources/systems.tsv` is now authored for MiSTerStation (MIT); `LICENSES/Batocera-systems.txt` is removed.
* **Update**: [Decisions](/research/decisions.md): ES's menu look; system manufacturer, year and hardware data authored independently.

## 2026-11-01
* **Creation**: Added the [MiSTer Bluetooth notes](/porting/mister-system-bluetooth.md) (D-Bus client, BlueZ backend).
* **Creation**: Added the [MiSTer system settings writers notes](/porting/mister-system-settings.md).
* **Creation**: Added the [MiSTer Wi-Fi and network configuration notes](/porting/mister-system-network.md).
* **Creation**: Added the [controller mappings shared with Main_MiSTer notes](/porting/mister-system-input.md).
* **Creation**: Added the [MiSTer services, security, network shares and persistence notes](/porting/mister-system-services.md).
* **Creation**: Added the [Batocera file data and launch notes](/porting/batocera-launch.md).
* **Creation**: Added the [Batocera reference data and ROM hasher notes](/porting/batocera-data.md).
* **Creation**: Added the [Batocera systems notes](/porting/batocera-systems.md).
* **Creation**: Added the [Batocera sorting, filters, search and dynamic collections notes](/porting/batocera-sort-filter.md).
* **Update**: [Data model notes](/porting/app-data.md): dot-files listed in a gamelist are hidden; Batocera's gamelist tools (pack, update, clean and remove unused media, reset usage data, redetect languages and regions).
* **Creation**: Added the [Batocera options engine notes](/porting/batocera-options.md).
* **Update**: [Collections porting notes](/porting/app-collections.md): Batocera's automatic, per-genre and per-arcade-board collections, grouping, SORT SYSTEMS, relative collection paths and collection deletion.
* **Creation**: Added the [Batocera theme dialect notes](/porting/batocera-theme.md); [ThemeData notes](/porting/core-theme.md) updated.
* **Update**: [Core utilities notes](/porting/core-utils.md): ES keys default to Batocera's values.
* **Creation**: Added the [settings-menu framework and file browser notes](/porting/batocera-menus.md).
* **Creation**: Added the porting notes of Batocera's [settings and startup](/porting/batocera-settings-startup.md), [notifications and splash screens](/porting/batocera-notifications.md), [input helpers and HTTP](/porting/batocera-input-http.md), and the [MiSTer system integration foundations](/porting/mister-system.md).
* **Update**: [Data model notes](/porting/app-data.md): Batocera's extended metadata and the gamelist recovery journal; [MiSTer FPGA](/MISTER.md): system integration section; DE10-Nano build command gains `--features mister-system` ([Development](/development.md), [Quickstart](/quickstart.md), [Architecture](/ARCHITECTURE.md)).
* **Update**: [Porting backlog](/porting/follow-ups.md): follow-ups of Batocera's wave 0.
* **Update**: The default theme stays carbon: the [carbon adaptation plan](/research/batocera/carbon-extended.md) is deprecated ([decisions](/research/decisions.md)).
* **Creation**: Added the [decisions on Batocera features, theme extensions and MiSTer system integration](/research/decisions.md).
* **Creation**: Added the [Batocera theme format specification](/research/batocera/theme-format.md) and the [carbon adaptation plan](/research/batocera/carbon-extended.md).
* **Creation**: Added the [Batocera feature inventory](/research/batocera/features.md).
* **Creation**: Added the [native MiSTer system integration study](/research/mister-system.md).
* **Update**: Porting notes of every area gain an "ES bugs fixed" section (core utilities, resources, input, theme, audio, video, CEC; components, lists, GUIs, app components, views; data model, collections, scrapers, gamelist and main menus, main program); the quirks that were bugs left the preserved quirks.
* **Update**: [Reference notes](/es-reference.md): ES bugs fixed are documented deviations; the settings comparison now really loads each file.
* **Update**: [Porting backlog](/porting/follow-ups.md): bug-or-quirk candidates to decide, and other follow-ups from the bug triage.
* **Update**: [MiSTer FPGA](/MISTER.md) and [MiSTer notes](/porting/mister.md): reboot and power-off through BusyBox init; MGL files written atomically.
* **Update**: [Porting backlog](/porting/follow-ups.md): the development window now keeps every key event.
* **Update**: [Quickstart](/quickstart.md): the "no systems" message and the demo launcher.
* **Update**: [Architecture](/ARCHITECTURE.md) porting rules: ES bugs are fixed, not copied; ES quirks are kept.
* **Update**: Documented the test lock for process-wide state in [Development](/development.md).
* **Update**: Added screen comparisons with the reference ES to the [reference notes](/es-reference.md) and their findings to the [porting backlog](/porting/follow-ups.md).
* **Creation**: Added the [views porting notes](/porting/app-views.md); every ES module is ported (features, roadmap and quickstart updated).
* **Update**: Documented the pugixml port and glibc-compatible time formatting in the [core utilities notes](/porting/core-utils.md); removed the fixed divergences from the [porting backlog](/porting/follow-ups.md).
* **Creation**: Added the [gamelist and scraper menus porting notes](/porting/app-guis-gamelist.md).
* **Creation**: Added the [main menu and settings menus porting notes](/porting/app-guis-menu.md); closed the `_OMX_` settings item of the backlog.
* **Creation**: Added the [main program and screensaver porting notes](/porting/app-main.md); closed the main-loop items of the [porting backlog](/porting/follow-ups.md).
* **Creation**: Added the [collections porting notes](/porting/app-collections.md); updated the data model notes and features.
* **Creation**: Added the [Batocera fork analysis](/research/batocera/report.md).
* **Creation**: Added the [reference EmulationStation and differential tests](/es-reference.md); recorded its divergences in the [porting backlog](/porting/follow-ups.md).
* **Creation**: Added the [gamelist components porting notes](/porting/app-components.md).
* **Update**: Recorded the decision to keep ES's scraper credentials in the [scrapers notes](/porting/app-scrapers.md).
* **Creation**: Added the [scrapers porting notes](/porting/app-scrapers.md); updated features and the backlog.
* **Creation**: Added the [core dialogs porting notes](/porting/core-guis.md).
* **Update**: Added the review and performance wave to the [roadmap](/roadmap.md).
* **Creation**: Added the [Vulkan backend notes](/porting/backend-vulkan.md); updated features, development packages and the backlog.
* **Creation**: Added the [fixed-function OpenGL backend notes](/porting/backend-gl-legacy.md); updated the [architecture](/ARCHITECTURE.md) rendering section, the SDL/GL notes and the backlog.

## 2026-10-31
* **Creation**: Added the [video porting notes](/porting/core-video.md); updated features, development flags and the porting backlog.
* **Creation**: Added the [lists, grids, menus and editors porting notes](/porting/core-components-lists.md); closed their items in the [porting backlog](/porting/follow-ups.md) and added the legacy GL renderers to it.
* **Update**: Added `cargo fmt --check` to the checks in [Development](/development.md).
* **Creation**: Added the [HDMI-CEC input porting notes](/porting/core-cec.md); updated features, development and the porting backlog.
* **Creation**: Added [Features](/features.md), [Quickstart](/quickstart.md), [Development](/development.md) and the [Roadmap](/roadmap.md) for the repository README.
* **Creation**: Added the [data model porting notes](/porting/app-data.md).
* **Creation**: Added the [base components and Window porting notes](/porting/core-components-base.md).
* **Update**: Refreshed the [porting backlog](/porting/follow-ups.md) after the base components merge.
* **Creation**: Added the [audio porting notes](/porting/core-audio.md).
* **Update**: Closed the PowerSaver audio-check item in the [porting backlog](/porting/follow-ups.md).
* **Update**: Recorded the 64-bit `time_t` ARM build and the qemu test run in the [core utilities notes](/porting/core-utils.md).
* **Creation**: Added the [resources, textures and fonts porting notes](/porting/core-resources.md).
* **Update**: Documented the FreeType and ring exceptions to the C-dependency rule in the [architecture](/ARCHITECTURE.md); refreshed the [porting backlog](/porting/follow-ups.md).
* **Creation**: Added the [input porting notes](/porting/core-input.md).
* **Creation**: Added the [ThemeData porting notes](/porting/core-theme.md).
* **Update**: Added ThemeData follow-ups to the [porting backlog](/porting/follow-ups.md).
* **Creation**: Added the [open porting follow-ups](/porting/follow-ups.md) backlog.
* **Creation**: Added the [MiSTer integration guide](/MISTER.md) and its [porting notes](/porting/mister.md).
* **Creation**: Added the [core utilities porting notes](/porting/core-utils.md).
* **Creation**: Added the [native backend porting notes](/porting/backend-native.md).
* **Creation**: Added the [SDL2 and OpenGL backend porting notes](/porting/backend-sdl-gl.md).
* **Update**: Converted the documentation to OKF v0.2 and moved third-party license texts to `LICENSES/`.
* **Creation**: Established the [architecture and porting rules](/ARCHITECTURE.md).
* **Initialization**: Created the documentation bundle.
