---
type: Porting Backlog
title: Open porting follow-ups
description: Known gaps between MiSTerStation and EmulationStation or Batocera left open by the porting waves, each with its planned fix.
tags: [porting, backlog, deviations]
status: draft
generated: { by: claude-code/claude-sonnet-5-5, at: 2026-11-25T12:56:11Z }
sources:
  - id: core-theme
    resource: /porting/core-theme.md
    title: ThemeData porting notes
  - id: core-cec
    resource: /porting/core-cec.md
    title: HDMI-CEC input porting notes
  - id: es-reference
    resource: /es-reference.md
    title: Reference comparison against the real EmulationStation
  - id: theme-rendering
    resource: /porting/batocera-theme-rendering.md
    title: "Batocera theme dialect: rendering in the core components"
  - id: retroachievements
    resource: /porting/batocera-retroachievements.md
    title: Batocera RetroAchievements
---

# Screen comparisons with the reference ES

| Gap | ES behavior | Fix |
|---|---|---|

# Input (CEC)

| Gap | ES behavior | Fix |
|---|---|---|
| `cec` / `cec-rpi` features only tested without an adapter, against libCEC 8.1.7[^core-cec] | libCEC with a real adapter, libCEC 4 to 7 on older distributions | Test on a USB adapter, `/dev/cec0` and a Raspberry Pi; run the layout test against the target's libCEC |

# Other follow-ups

| Item | Fix |
|---|---|
| Unchecked texel gather in renderer/software.rs (`CheckedCols`: columns checked once per quad, row lengths once per row, one unsafe block); bounds-checked reads cost 13 % more instructions on the grid's `bench_spans` frame (PC and qemu-arm counts only) | measure `row[t]` against `CheckedCols` on the DE10-Nano; drop the unsafe if the cost is under about 1 % |
| `meta_data` `Values::get` reads `str` slices (two boundary checks) since the unchecked UTF-8 read left: a 10,000-game sort by name costs 6.7 % more ARM instructions (58.5 M -> 62.4 M, qemu-arm) | measure `bench_sort_by_name` on the DE10-Nano; bring the unchecked read back only if the A9 shows more than about 1 % |
| `sdl2` 0.38 builds its own `Err` strings with `get_error()`, which unwraps the UTF-8 conversion: an SDL error quoting a non-UTF-8 device name or path in one of its safe calls (`gl_set_swap_interval`, `Window::surface`, `event_pump`, window and context creation...) panics, an abort with `panic = "abort"` (MiSTerStation's own reads of the error are lossy, `backend::sdl::last_error`) | patch the crate (`[patch.crates-io]`, `to_string_lossy`) or call those functions through `sdl2::sys` with `last_error` |
| Fonts over 512 KB (CJK/Hangul fallbacks) and PDFs over 16 MB are still memory-mapped: a truncated or unplugged file faults (unsafe review S12) | read or stream them if the RAM allows |
| core::sys on hardware: fbdev (FBIOGET_*, mapping, vsync), evdev hotplug, MrAudio / ALSA mixer, root remount rw/ro, the updater's loop mount, Bluetooth HCI reset, the timerfd armed at i64::MAX (layouts only checked under qemu-arm) | check on the DE10-Nano |
| omxplayer through `Command` | check on a legacy Raspberry Pi: overlay placement, kill on stop |
| The 10 machine translations of "AN UPDATE IS RUNNING: GAMES CAN BE LAUNCHED ONCE IT HAS ENDED." | human review in scripts/locale-extra/*.po |
| Texts Batocera translates and the port still builds in English (see the [locale notes](batocera-locale.md), "Deferred"): the collection folders' generated description (`This collection is empty.`, `This collection contains %i game:%s`, `None`, `Various`), the splash screen's `Loading system config...` and `Preloading UI`, the file tags' names (`SLOW`, `NOT WORKING`, `BUGGY`, `LIKED`, `DISLIKED`) | route them through `tr` as Batocera's `_()` does (the description on a Batocera installation in Batocera's wording, ES's English kept otherwise; the splash once the catalog is loaded before it) and regenerate the catalogs |
| The ten completed languages but French lack `Config`, `Core provided`, `Square pixel`, the log levels (`warning`, `error`, `debug`), and Italian and Russian `NO DEVICE FOUND (JAMMASD, IPAC, ...)` / `WIFI COUNTRY` | translate them in scripts/locale-extra/<language>.po (`gen-locale.py --missing <language>`) |
| A 429 retry of a UI-thread scrape (HfsDB, IGDB, ArcadeDB) starts up to `UI_POLL_MS` (2 s) after its deadline | ask `power_saver::wake_in` for the retry deadline if it matters |
| The DE10-Nano build's allocator is zig's SmpAllocator (large blocks mmap'ed, unmapped when freed): 2.2x the cycles and 3x the page faults of glibc on the PC's start-up load (ES: glibc's malloc) | measure on the board (perf-stats build: start-up to the first frame with a large library, page faults, RSS, carousel and list frame times) with zig's malloc, Rust's self-contained musl mallocng and a small Rust size-class allocator, then choose |
| Game descriptions kept as plain text: 12.2 MB of metadata values at the heap's peak with 20,010 games (ES: std::map of strings) | store long values compressed behind an API that returns an owned or guarded string, measured on real scraped text (not the fixture's lorem) |
| Collection entries are whole FileData copies of their game (about 4 MB with "all games" on 20,010 games), built on the main thread (ES: CollectionFileData built at start-up on the main thread) | a lighter entry type pointing at its source game, and per-system preparation in the loader threads if the remaining main-thread cost (inserts, sort: ~72 M instructions) matters on the board |
| Static screens and screensavers still wake 60 times per second, frame elision only skips the drawing (ES renders and swaps at 60 Hz) | demand-driven frames: each component reports its next deadline and the loop blocks in wait_input until the earliest one |
| Software renderer, flat runs of translucent layers only (P1080-3; see the [backend notes](backend-native.md), "Flat layers, column gradients and appended commands"): drawn a row at a time for the L1 cache, 4 % more ARM instructions than layer by layer (qemu-arm), the gain unmeasured | final measurement pass: `bench_flat_and_appended` scenes `two` and `four` on the DE10-Nano; with no gain there, limit the runs to stacks that use a fill or a table (draw the others layer by layer) |
| Software renderer, column gradients filtered with `GL_LINEAR` use the byte-wise loop, not P1080-2's NEON one (its last pass takes one tint per quad) | a NEON pass with a tint per column, kept only if measured faster on the DE10-Nano, when a screen shows these bars to matter |
| `scripts/fix-tr-imports.py` one-shot companion of `wrap-tr.py` | fold into `wrap-tr.py` or drop both once the translation migration is final |
| `docs/porting/mister.md` "44 tests" count is stale | recount or drop the number |
| JSON control characters: `multi_disk` writes `\u0008`/`\u000c`, the web API `\b`/`\f`, both lower-case `\u00xx`; RapidJSON (Batocera) writes `\b`, `\f` and upper-case `\u00XX` | align both writers on RapidJSON's escapes, then share `services::json::push_string` (F-X-12) |
| MiSTer FPGA compositor (step 3): board test and theme sweep with the core done on 2026-11-15 (see the [compositor notes](mister-fpga.md), "Results", and the [reference comparison](../es-reference.md), "FPGA core pass"); not yet measured: the plane copies' time alone, a video under a screen shader (no sweep theme plays one), 960x540, the libswscale pre-scaling's cost on the screens shrinking a video more than 2x | measure on the DE10-Nano with `perf-stats`; run a theme with a `screenshader` over a video |
| MiSTer FPGA compositor: a player's first pictures are copied before it was ever placed, so the first start of a video shrunk more than 2x shows the core's black lines for a few frames (the theme sweep: 80 to 520 lines at each video view's start) | give the decoder the drawn size before the first picture (the player knows its quad before it has a picture), or wait for the first placement before copying |
| MiSTer FPGA compositor: MiSTerStation writes the descriptor's version as ABI 1.0 (`0x00010000`) while the core is 1.1; harmless (1.1 changed only the status block's checksum, the core accepts any table of major 1) | port ABI 1.1's constants and checksum (`mst_frame_checksum` as zlib's CRC-32) with the model's fixture regenerated |
| MiSTer FPGA compositor at 1920x1080, screens without a video layer: carbon-batocera's grid took 95 % of a core on the official menu and 42 % with the menu core for the same pixels (its scrolling the reverse, 50 -> 63 %), knulli's and Hypermax-Plus-PixN's fallbacks ran 5 to 15 % fewer frames per second with the core (theme sweep, "FPGA core pass") | measure the CPU's DDR bandwidth (`devmem_bw`) and the frame times on still screens on both cores at 1080p, then decide whether the UI layer's fetch needs a lower priority |
| Hypermax-Plus-PixN's video view shows the game's snapshot, its `md_video` (`<loops>3`, `<delay>0.5`) never starts within the sweep's capture time (official menu and menu core alike) | compare with Batocera's ES on a home with game videos |
| MiSTer FPGA compositor: the background layer is unused (a theme's still full-screen background could be converted once to RGB565 in the free DDR region and scaled by the core) | detect a still, full-screen, bottom image in the display list and move it to the layer, with the same key technique |
| MiSTer FPGA compositor under `direct_video=1`: Main offsets its framebuffer window by the direct-video borders, the video layer's placement does not | check on a direct-video setup; take the offsets from Main's registers if the core reports them |
| Board test of the automatic menu core load (`misterstation-menu.rbf` next to the binary, [compositor notes](mister-fpga.md), "Loading the core" and "Automatic load (to run)"): tested on the PC with fakes only | on the DE10-Nano: **startup** (from the Scripts menu and `--boot`: one load, `menu core running`, `menu core detected`, state `0x07`); **return from a game** (`released`, the core loaded again, the video layer back); **exit state** (`--stop`: `ENABLE` cleared, the core stays loaded and works as the menu, F12 shows the OSD); **a corrupt file** (truncated, a text file: does Main quit as `main.cpp:65` says, the warning, no second attempt after the next game; a file Main cannot read: "Not Found", the official menu); **time added** (official menu's `CORENAME` to the first frame, with and without the file) |
| `c_num::atoi` is glibc's `strtol` behavior; on the musl targets (DE10-Nano) C's `atoi` wraps on overflow instead of saturating | decide whether out-of-range values should follow musl on musl builds, as `c_num`'s strtod does |
| The atomic writers (`write_file_atomic`, `mister::system::atomic`, the scraper's `write_file_replacing`, the updater's `replace_file` / `copy_synced`) still each build their own temporary file | a shared temporary-file helper if a later change touches them; only the folder sync is shared (F-X-2) |
| Status components (battery, network, clock, date/time, web image) forward 8-10 GuiComponent methods each by hand (F-UI-5) | factor only if a delegation that shows the overridden methods stays readable; skipped in R3-B |
| Theme sweep, MiSTer pass[^es-reference]: carbon-batocera and ckau-book not re-run on the DE10-Nano after the fixes of 2026-11-15 (Alekfull-ARTFLIX, Hypermax-Plus-PixN and knulli were, official menu, `runs-recheck`: ARTFLIX's players icon identical to the PC; Hypermax's system view 355 -> 199 ms per frame with its background video, still about 5 frames per second; knulli's screen changes 420-430 -> 85-105 ms, list scrolling 68 -> 10 ms) | `SWEEP_MISTER=mister tools/theme-sweep/theme_sweep.py run carbon-batocera ckau-book`; Hypermax's system view: profile the frame with its video on the board (decode against drawing) |
| Software renderer's rotated quads: textured triangles of one flat color step their texel coordinates since 2026-11-25 (`triangle/affine.rs`: same coverage, samples within three levels of the reference loop's, [backend notes](backend-native.md) "Rotated images: stepped texel coordinates"); gradient-colored and untextured triangles and lines (`line`) are unchanged | measure Hypermax-Plus-PixN on the DE10-Nano (`triangle` was 193 ms per half-size frame over the two threads, 162 ms of work per carousel frame, before; the estimate is 80-90 ms); what is left of its frames is the three full-screen images' filter (`image_linear`, 115 ms) |
| Gradients the spans do not take: four different corners, textured horizontal gradients, other blend factors (`rect_general`) | a per-column color row for textured horizontal gradients if a theme draws large ones |
| `scripts/compare-screens.sh` reads ImageMagick's `compare -metric AE`, which ImageMagick 7.1.2 no longer reports as a pixel count (the theme sweep counts the pixels itself since the MiSTer pass) | count the pixels as `theme_sweep.py`'s `pixel_diff` does |
| Basic/detailed/video views repeat the IGameListView and GuiComponent forwards (F-UI-4) | a macro saved ~18 lines net and hid the overrides; revisit with trait defaults if IGameListView gets a `basic()` accessor |
| The detailed, video, grid and carousel views keep their own updateInfoPanel (F-UI-11) | ES's per-view image load order and video_playing; share more only with a screenshot check of the load order |
| Value rows of GuiSettings, gui_gamelist_filter and gui_gamelist_options use the theme arrow, the screensaver rows ES's :/arrow.svg (F-UI-8) | decide whether the screensaver rows should take the theme arrow (visible with Batocera themes) before sharing |
| Longest functions (open_developer_settings, GuiGameOptions::new, apply_batocera_theme, GuiMetaDataEd::new, GuiGamelistOptions::new, open_ui_settings, GuiInputConfig::new) (F-UI-16) | split by menu section, readability only |
| Batocera menus' remaining mixed option lists (AUTO/NONE first, then dynamic values) still select the first entry by hand (F-UI-6) | an add_range variant with leading fixed entries |
| The OptimizeVRAM gate of the developer menu is checked by unit tests only | capture the GL build's DEVELOPER menu (MS_FEATURES=sdl,gl) in the screenshot harness |
| `cargo clippy --features cec-rpi` fails in `cec_input.rs`'s VideoCore init (implicit borrow as raw pointer, several unsafe operations per block) | pass explicit raw pointers (`&raw mut`) and split the unsafe blocks |
| `mister::system::storage::switch_main_storage` (Main's `setStorage`: write `device.bin`, reload the menu core) has no caller: the STORAGE menu's `set_main_storage` writes `device.bin` and reboots instead | check Main's behavior on the board, then keep one path (the menu on `switch_main_storage`, or delete it with `CommandWriter::path`) |
| MiSTer menu texts added on 2026-11-16 (DATE & TIME's NTP SERVERS, NETWORK SHARES' UNMOUNT ALL, BLUETOOTH's PAIRING AGENT and its choices, CANCEL PAIRING, CONTROLLERS' NOT CONNECTED and KEYBOARDS groups, PER-CORE MAPPINGS, ARCADE GAME BUTTONS, KEYBOARD REMAP) are not in the catalogs yet | run `scripts/gen-locale.py` once merged (the catalogs are generated, so not regenerated per branch) and translate them in `scripts/locale-extra/*.po` |
| ARCADE GAME BUTTONS shows Main's default buttons of an `.mra`; no menu writes a per-core file with other buttons, and the core's own positional names (`jp`, `gamepad_defaults=1`) are not known offline | a per-button picker writing `MapFiles::save_map(core_map_name(..))`, once the core's configuration-string name can be known without running it |
| Game drives: gamelist recovery covers only the SD card's gamelist | journal the other storages' changes too, keyed per storage gamelist |
| Game drives: no UI lists the drives ignored forever (a merge is undone by EJECT) | add a GAME DRIVES list in STORAGE (ignored drives, forget) |
| Game drives: FORMAT & MERGE writes MBR, so disks over 2 TiB get a 2 TiB partition | write GPT for large disks |
| Game drives: start-up and format costs are estimates | measure them on the DE10-Nano and record them in the notes |
| Batocera's pre-gamelists hook and NFC tag writing (2026-11-16) not tried on the cabinet | UPDATE GAMELISTS with a package hook in `/usr/share/emulationstation/hooks`; WRITE AN NFC TAG FOR THIS GAME with a PN532 reader and the `simple_nfc` service on |
| Storage requests on the cabinet: the boxes from real `batocera-storage-manager` events not yet seen | retest with ignore-this-time only, or a scratch USB stick ([installation notes](batocera-installation.md), "Verification") |
| Anonymous FTP uploads are allowed again between a Linux update's reboot and MiSTerStation's first start | none planned (same window as the other saved settings) |
| The 10 new translations of "KEPT AFTER LINUX UPDATES" await review | human review in scripts/locale-extra/*.po |
| Frame elision: the loop still wakes 60 times a second to run the update when nothing animates | block in the input wait until the next deadline (every timed update declares one) |
| Frame elision verify mode: 6 single frames shown up to about 150 ms late (Batocera list and grid first second, slideshow settle, Batocera option popup) | find the unannounced change behind each and request a frame there |
| Vulkan backend allocates its upload buffer per frame | reuse the buffers of a released texture (`Texture::recycle`), as GL now does |
| Glyph spans: still blended pixel by pixel (the plain chunked blend was slower on ARM) | try a chunked blend that skips runs of transparent texels |
| Runtime gains are instruction counts (x86 callgrind, qemu-arm) | measure cycles on a real DE10-Nano |
| Harness: per-loop instruction counts read 0 without perf counters; the frame log merges skipped loops into the next drawn frame | document it or add a per-loop column |
| ArcadeDB over HTTPS checked through CT logs and an external fetch only (TLS intercepted on the dev network) | one real scrape on the cabinet |
| `evdev::tests::empty_source_has_no_events` asserts a 20 ms wait lasts 20 ms, but a process-wide wake-up from another test can end it early | assert the duration only when no wake-up happened |
| ScreenScraper's `.p2k.cfg` pad-to-keyboard files: Batocera imports them when scraping | with the scraper's media downloads, on a Batocera installation |
| Carbon's grid showed empty tiles (frames and favorite stars, no images or names) on the Batocera cabinet, not reproduced on a PC (software and GLES, the cabinet's gamelists, images and videos) | check on the cabinet after the environment, autoLayout and tile-loading fixes; if still there, an es_log at debug level |
| NeoGeo (batocera dialect): the default md_description box is drawn over the theme's controls extra (zIndex 100); Batocera hides it | check the z-order of the info panel against the extras in the video view |
| Batocera grid tiles: the label is drawn over the bottom of the image where Batocera's carbon draws it below | compare GridTileComponent's label layout with Batocera's |
| Text list selected row: the long name scrolls earlier or faster than Batocera's (Neon-Magenta, NeoGeo) | compare the marquee delay and speed of Batocera's TextListComponent |
| Rotated quads (`software::triangle`) still use the general per-pixel loop | specialized spans if a screen draws them (none of the profiled ones does) |
| `GL_LINEAR` minification costs the software renderer about 20 % over the nearest texel on the grid (grid scrolling frame about 24 ms against 20 ms on the DE10-Nano, estimated from PC counts; 34 ms before the vectorized filtering); qemu-arm emulates the NEON loops through helpers and runs them 1.5x slower, so the A9 gain is only estimated from the generated code | measure `bench_spans` and `gamelist-grid` on the board (perf-stats); if the NEON passes underdeliver there, a scalar packed variant for 32-bit ARM |
| The start-up heap peak is the largest gamelist's parsed document (about 2.2 times the file) on top of the systems loaded meanwhile: with threaded loading on several workers, 8 to 10 MB above the sequential peak with 8,050 games (the DE10-Nano's single worker loads in order); see [the data model notes](app-data.md) | a smaller document (pugixml port's node array), or a gamelist byte budget on multi-core boards if their start-up time may pay for it |
| Release builds use `panic = "abort"`: the texture loader's `catch_unwind` only guards debug and test builds; decode and SVG size limits are what protects release builds | kept deliberately: unwinding tables cost binary size and a panic is a bug to fix |
| MiSTer save-state loading at launch uses guessed per-core shortcuts and delays (`mister::launcher::STATE_LOAD_KEYS`) | verify on the device, core by core |
| RetroAchievements: no hash for Atari Jaguar CD CHD images (CHD metadata has no sessions), encrypted 3DS programs (they need the console's keys) and GameCube/Wii compressed containers (RVZ, WIA, GCZ, WBFS)[^retroachievements] | readers for those formats if wanted |
| RetroAchievements unlocking on MiSTer (2026-11-16): the detection of a Main_MiSTer with rcheevos and the `/media/fat/retroachievements.cfg` it reads are written from odelot's fork's sources, not tried on a board[^retroachievements] | on the DE10-Nano with that fork: the marker found in `/proc/<pid>/exe`, the detection time behind the busy popup, the file written on closing the menu, an achievement unlocked after a core load; and the plain Main_MiSTer found without it |
| Translation catalogs: parse time and RAM, and the page residency of the CJK and Hangul fonts, are estimates; Batocera's feature catalogs (es-features.po: 9-11 ms and 630 KB on a PC) | measure on the DE10-Nano |
| The extra translations of ten languages await human review | review scripts/locale-extra/*.po (see [the locale notes](batocera-locale.md)) |
| Screen reader: espeak start-up, synthesis speed and RAM are estimated for the DE10-Nano; MBROLA voices (16 kHz) would play at the wrong pitch (the output is opened at 22050 Hz) | measure on the board; read the rate from the WAV header |
| Batocera theme properties not rendered yet: video `crt` and `blur` shaders and theme GLSL files (costs in the rendering notes' "Deferred"); the `shadow` shader's soft edges and the `border` shader's mitered and rounded corners are drawn square; Batocera's `FontScale` outside a Batocera installation (applied there; elsewhere it would change ES's rendering)[^theme-rendering] | measure the shapes on the DE10-Nano (`picture_shader::bench_picture_shaders`, `gamelist-video-*` scenarios); `crt` / `blur` on the decoder thread if a theme needs them |
| Grid tile video (`showVideoAtDelay`): decode cost and start latency estimated, not measured; untested with a real video file[^theme-rendering] | measure on the DE10-Nano with carbon's Tiles view and video files |
| On that cabinet, the screen once stayed on the loading screen's "Done." until a key was pressed (sway, GLES, vsync on); not reproduced offscreen on NVIDIA, Intel and llvmpipe (GLES, VSync, loading screen, held or noisy gamepad buttons, every PowerSaverMode: see the reference comparison's start-up checks); SDL 2.32 and 3.2 drop a swap only for a hidden or unconfigured window | check under sway's headless backend (Debian `sway grim`), on the cabinet and on a Pi under KMS |
| Batocera themes: SVG rasterization sized by `OptimizeVRAM`'s `mMaxSize` is not ported; the NeoGeo system view's header art still differs (1,265-1,339 px) | port if a theme's SVGs show it; look at the header's draw |
| Batocera themes: the system view's video extras' decode cost and start latency, and the extras cross-fade's cost, are estimated, not measured[^theme-rendering] | measure on the cabinet and the DE10-Nano with NeoGeo (TransitionStyle fade) |
| Text list glow bakes cost about 10 M instructions per row entering at 720p (about 15 ms on the DE10-Nano with carbon's size 2), all pixels times the ring's offsets | composite only the covered pixels (splat) in `effects::glow_alpha`; measure `gamelist-detailed-batocera` on the board |
| Theme `resources/` overrides (theme-format P19), including `resources/fontoverrides/<code>.png` glyph images (carbon, ckau-book, knulli: the favorite star U+F006) | resource lookup in the theme set's `resources/` first, image glyphs in text caches |
| Batocera's system view as an image grid (`<imagegrid>` in the system view: canvas's default layout) | port the grid system view |
| ckau-book's system view: an extra column of logos at the right edge; art-book-next's system view (logo size, background panels), carbon's detailed icon column (offset, dimming, region flag), knulli's selection bar height, iconic's backgrounds | investigate with the theme sweep (`SWEEP_GL_DUMP`) |
| Genre names: Batocera 43.1 shows its genre database's names ("Puzzle" becomes "Puzzle-Game") | map free-text genres to genre IDs as Batocera does |
| RetroPie themes with `PreloadUI` off (Batocera's default): images sharing a file can be sized a pixel differently from ES (view creation order) | preload for RetroPie themes outside a Batocera installation (ES's behavior) |
| CPU: Hypermax-Plus-PixN's system view redraws the whole screen every frame by design (its storyboards repeat forever: the wallpaper's scale, the character's scale and rotation, the logos), as Batocera's ES does on its GPU; about 4.3 M pixels per frame (wallpaper, two overlays, ten translucent carousel logos), 19-22 ms of CPU per frame on the PC since the rotated-quad loop | `Animation off` (the theme's own subset) is the light variant; nothing to skip without changing pixels |
| MiSTer: no setting for 1000 Hz USB polling; MiSTer polls a pad at the rate it declares (DragonRise arcade encoders: 10 ms, so 5 ms of input lag on average) unless `u-boot.txt`'s `v=` line passes `usbhid.jspoll=1` (and `xpad.cpoll=1` for Xbox pads), as `u-boot.txt_example` does | A "USB polling at 1000 Hz" switch in the MiSTer controller settings that edits only the `v=` line of `u-boot.txt` through `mister::system::uboot` (keeping `ethaddr` and every other line), applied at the next boot (the menu says so); check on the DE10-Nano which pads follow a forced 1 ms rate (low-speed USB devices may not) |


[^core-theme]: ThemeData porting notes
[^core-cec]: HDMI-CEC input porting notes
[^es-reference]: Reference comparison against the real EmulationStation
[^theme-rendering]: Batocera theme dialect: rendering in the core components
[^retroachievements]: Batocera RetroAchievements
