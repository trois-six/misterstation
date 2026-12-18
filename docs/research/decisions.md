---
type: Reference
title: "Decisions on Batocera features, theme extensions and MiSTer system integration"
description: "The user's decisions on how MiSTerStation adds Batocera's features, its theme format extensions and a native MiSTer system integration, recorded for the implementation waves."
tags: [decisions, batocera, themes, mister, system]
status: stable
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-18T18:00:00Z }
verified: { by: "human:trois-six", at: 2026-11-02T18:00:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features" }
  - { id: theme-format, resource: /research/batocera/theme-format.md, title: "Batocera theme format specification" }
  - { id: carbon, resource: /research/batocera/carbon-extended.md, title: "Carbon adaptation plan" }
  - { id: mister-system, resource: /research/mister-system.md, title: "Native MiSTer Linux system integration" }
---

# Decisions on Batocera features, theme extensions and MiSTer system integration

Decided by the project owner on 2026-11-01, from the research
reports[^features][^theme-format][^mister-system].

# General

* Every Batocera feature is added, re-implemented from its behavior.
  **Batocera's behavior is the default, with no switch** to return to
  ES's behavior and no "Batocera preset".
* Limits: ES's files stay compatible (`es_systems.cfg`, `es_input.cfg`,
  `gamelist.xml`, collections, `es_settings.cfg`), and RetroPie themes
  render exactly as in ES.
* ES bugs are fixed, not copied.
* Everything is held to the target's budgets and is free when unused
  (CLAUDE.md, "Target constraints").
* Decided 2026-11-26 (an exception to the rule above): NAVIGATE THE MENUS
  WITH A LIGHT GUN (`GunMenuNavigation`), a switch of CONTROLLER SETTINGS
  shown while a gun is plugged, on by default (Batocera's behavior: the
  gun moves the pointer, clicks, its d-pad and buttons are inputs); off,
  the guns neither move the pointer nor send inputs, their crosshair
  still drawn. See the [input notes](../porting/batocera-input.md),
  "Navigating the menus with a light gun".
* Decided 2026-11-08: what the user sees names MiSTerStation where ES
  and Batocera name EmulationStation ("MISTERSTATION" in ES's uppercase
  menus), in every language: window title, menu labels, the main menu
  footer and the MiSTer information screen (MiSTerStation's version),
  `--help`, the log's program name, the CEC name the TV shows, the web
  API's built-in page. The two no-systems popups point to MiSTerStation's
  repository (`GITHUB.COM/TROIS-SIX/MISTERSTATION`) instead of
  `EMULATIONSTATION.ORG`; the `--help` documentation link and the
  RetroPie wiki references stay. Compatibility identifiers keep ES's name (file
  and folder names, setting keys, the binary on a Batocera installation,
  ScreenScraper's software name, ES's version where programs read it,
  theme variables, Batocera's launch arguments).
* Decided 2026-11-08: the logo images are MiSTerStation's, from the
  repository's icon (`assets/brand/`): the window icon and the web API's
  favicon (`resources/window_icon_256.png`), and the loading screen's
  picture, also the default picture of Batocera's splash
  (`resources/splash.svg`: the icon and the "MiSTerStation" title, made
  by `scripts/gen-splash.py`).

# Code structure (2026-11-09)

* The owner relaxed the structure rule: "on peut ne pas suivre la
  structure d'ES tant que fonctionnellement on reste identique". ES is the
  reference for behavior (pixels, inputs, timings, files, commands,
  settings, log messages), not for the code's layout or control flow.
* New ports still start from ES's file, function by function. Afterwards
  the code may be refactored, factorized, split or merged, or use other
  algorithms and data structures, with the reference tests and golden
  screenshots green. Recorded in CLAUDE.md and
  [the architecture](../ARCHITECTURE.md).

# Review decisions (2026-11-09)

The owner's answers to the full code review (security, quality, unsafe,
dead code, performance):

* `rustix` becomes a direct dependency, so the syscall and ioctl code
  needs no hand-written `unsafe`; `unsafe` is denied crate-wide except in
  an explicit list of FFI modules.
* `%BASENAME%` is escaped like a path for the shell (`\`, `$`, backtick
  and `"`), closing the command injection while templates that quote it
  keep working (an ES bug fixed).
* The display list is compared bitwise: `-0.0` and `0.0` differ, which at
  worst costs one redundant repaint, never a different pixel.
* Frames that cannot change are not rendered again, with explicit change
  tracking, tests for every source of change and a switch to disable it.
* Scraped media keep their synced, atomic write, moved to the download
  thread so the UI never waits on the SD card.
* MiSTer: the root password hash stays in `misterstation.conf` on the
  card (the root file system image on the same card holds it anyway); the
  "deny anonymous FTP" choice survives Linux updates instead.
* Every follow-up left by the first fix wave is done at once, and the
  libVLC test fragilities are fixed.

# Batocera features

| Topic | Decision |
|---|---|
| Per-game emulator, core and options | New `<command>` placeholders like `%ROM%`; for RetroArch, a generated `--appendconfig` file written by MiSTerStation itself (no configgen). On MiSTer, the core choice goes through the MGL file; `MiSTer.ini` is not touched for this |
| RetroArch-specific options | None in MiSTer mode; as Batocera in emulator mode |
| Credentials | ES's scraper credentials are kept; users enter their own ScreenScraper and RetroAchievements accounts |
| Manuals | Images and CBZ everywhere; PDF only on PC and Raspberry Pi (feature flag) |
| Web API | Off by default, localhost only; a token is required to open it to the network; destructive routes are a separate opt-in. On a Batocera installation (2026-11-11, see "Running on a Batocera installation"): on by default, localhost only, every route for local clients |
| Batocera data files (MIT) | Reused with attribution (genres, gun and wheel games, arcade lists, flags) |
| System manufacturer / year / hardware type | Authored independently for MiSTerStation (Batocera's only source of it, batocera.linux's `es_systems.yml`, is LGPL-3.0) |
| Translations | Keyed on ES's English strings |
| Save states | Emulator mode: as Batocera. MiSTer: list, view, delete and copy; loading a slot at launch to be tried through the core's load-state shortcut sent by the virtual keyboard, verified core by core |
| RetroAchievements | Profile and achievement lists everywhere; unlocking on MiSTer only with a Main_MiSTer that supports it |
| Basic UI mode | Not added |
| Scripting | Batocera's event names are fired too; scripts of `sleep`, `game-start`, `game-end`, `quit`, `reboot` and `shutdown` are waited for as in ES (Batocera only waits for `quit`), the others run in the background |

# ES bugs and quirks

Decided by the project owner on 2026-11-04, for the candidates listed in
the porting follow-ups ("ES bug or quirk: to decide").

| Candidate | Decision |
|---|---|
| SELECT on the system view (opens Batocera's QUICK ACCESS) | Help bar label "quick access" |
| `Window::setHelpPrompts` sorts against its own comment | Quirk: ES's order kept |
| DateTimeEdit shows 01/01/1970 for an unset date | Bug: an unset date shows empty, the editor does not ask to save it and never writes 1970 |
| Batch scraping replaces sortname, video, marquee and thumbnail | The user's sortname is kept; media paths are replaced as in ES |
| ImageGrid's SIZE-only theme pass, "no imagegrid" fallback, `centerSelection` offset | Quirk: ES kept |
| `rasterizeAt` overwrites the source size of a shared texture | Fixed only if the screen comparisons with ES stay identical, else kept: kept since 2026-11-08 (the theme sweep found pixel-metadata's game list background drawn at its file's size when fixed, full screen in ES; see the [reference playbook](../es-reference.md), "Theme sweep"); a 0x0 raster no longer zeroes the size, and Batocera themes keep the file's size, as Batocera does |
| Detailed and video views keep the previous game's play count and last played on folders | Bug: cleared on folders |
| GuiInputConfig has no auto-scroll while holding | Bug: auto-scroll as everywhere else |
| `ViewController::launch` unchecked dereference, `OptionListComponent::get_selected` panic (select the first entry), `--scrape` SIGINT 50 s sleep, gamelist changed flag never reset, axis jumping from + to - without input, `parseIncludes` accumulated error text | Bugs by the project's rule (crash, hang, extra writes, lost input, wrong message): fixed |

# Remaining Batocera features

Decided by the project owner on 2026-11-05, for the open items of the
porting follow-ups.

| Topic | Decision |
|---|---|
| Mouse and touch input (I8) | Added like the other Batocera features, free while no mouse or touch screen is present, after the performance pass and the hardware tests |
| Password entry on the on-screen keyboard | Each character shown as a dot, the last typed one visible for a moment |
| Region flags (V4) | An MIT-licensed flag set (such as flag-icons), credited under `LICENSES/`, only the flags used embedded |
| RetroAchievements hashes of CHD images | A pure Rust CHD reader (BSD), no C dependency, used only while hashing |
| Genre filter | Batocera's normalized genres by default; gamelists unchanged |
| Collection edit popups (edit mode, added, removed) | Batocera's notifications (toasts) instead of ES's popup |
| Batocera's game name decorations (V4) with RetroPie themes | Only the decorations Batocera leaves off by default (region flags, tags, save state, manual) apply when the user turns them on; nothing changes by default, so RetroPie game lists stay as in ES |

# Running on a Batocera installation

Decided by the project owner on 2026-11-06, after the first test on real
hardware (a Batocera 43 cabinet), for MiSTerStation started in place of
Batocera's EmulationStation.

| Topic | Decision |
|---|---|
| Confirm and cancel buttons | They follow the installation: on a Batocera installation Batocera's convention (confirm `b`, south; cancel `a`, as Batocera's non-`INVERTEDINPUTCONFIG` build), with RetroPie / ES files and on MiSTer ES's (confirm `a`); `InvertButtons` swaps them in both |
| Batocera behaviors kept for `batocera` themes | They follow the installation too: on a Batocera installation they apply with every theme, RetroPie themes included, exactly as Batocera does (menu opening animations and the game menu's side panel, blinking text cursor, RESET in ES's text-edit popup, wider slider on small outputs, `FontScale` on every other font, Batocera's default font, the text list's layout, the game's image as `md_video`'s snapshot); elsewhere RetroPie themes keep ES's exact rendering and menus |
| Files, language, launch | On a Batocera installation, Batocera's file layout, `batocera.conf`, `es_settings.cfg` written in Batocera's form, the language from `system.language` and the game launch environment of Batocera's ES ([installation notes](../porting/batocera-installation.md)) |
| Web API (2026-11-11) | Decided after the cabinet tests: Batocera's own services call its ES on `localhost:1234` (`S31emulationstation suspend`: `/quit`; `batocera-shutdown`: `/runningGame`, `/quit?confirm=menu`; `batocera-switch-screen-checker`: `/isIdle`, `/quit`; the control center: `/runningGame`, `/emukill`; `batocera-storage-manager`: `/isIdle`, `/reloadgames`, `/notify`, `/storage/event`; `batocera-pacman-batoexec`: `/addgames`, `/removegames`; `batocera-es-web-notifier`, `batocera-backglass-window`, the NFC scripts). On a Batocera installation the API is **on by default, bound to 127.0.0.1**, as Batocera's (started at boot, after the systems), and clients of this machine get every route Batocera's ES serves them, the destructive ones (`/quit`, `/restart`, `/removegames`) included, without the separate opt-in. Opening it to the network still needs public access and the token, and network clients still need the destructive opt-in. The user can turn it off (ENABLE WEB API), which is then saved. Elsewhere nothing changes ([web API notes](../porting/batocera-web-api.md)) |
| System order (2026-11-11) | Batocera's default `SortSystems` (`manufacturer`) and `SortAllSystems` (on) apply on a Batocera installation only. Elsewhere (RetroPie / ES files, MiSTer) the defaults are those giving ES's order: `SortSystems` empty (SORT SYSTEMS: NO) and ES's `SortAllSystems` off, so a fresh home lists the systems in `es_systems.cfg`'s order with the collections at ES's places. A value saved in `es_settings.cfg` always wins; a value at the installation's default is not written ([collections notes](../porting/app-collections.md)) |
| Asynchronous image loading (`AsyncImages`) | Decided 2026-11-07, after the cabinet's texture accounting (224 MB of decoded images, about 25 MB of them ever drawn): Batocera's default (on: an image is read when it is first drawn) with `batocera` themes and on a Batocera installation; RetroPie themes elsewhere keep ES's synchronous loading unless the user turns ASYNC IMAGE LOADING on, which is then stored and saved. The switch shows what applies ([resources notes](../porting/core-resources.md)) |

# Theme extensions

| Topic | Decision |
|---|---|
| Dialects | Chosen per root theme: `retropie` (the strict port, zero extra cost) or `batocera` (`formatVersion` 7 or more, a Batocera construct RetroPie would reject, or Batocera filter / subset attributes). Decided 2026-11-14: in MiSTer mode a theme is also `batocera` when it shows any Batocera-only construct ES silently ignores (Batocera views, `<customView>`, `<subset>`, an included file of format version 7, Batocera variables, `$system` paths, theme music), so Batocera themes behave as on Batocera there; elsewhere unchanged ([dialect selection](../porting/batocera-theme.md)) |
| Menus | ES's menu look, with Batocera's new entries and functions inside; a Batocera theme can still restyle menus through its `menu` view |
| Shared properties | ES's rendering in both dialects; Batocera's behavior only where it enables something ES ignores |
| Rendering of `batocera` themes | Decided 2026-11-07, after the NeoGeo theme on a Batocera cabinet: **Batocera themes get Batocera's rendering mode**. When the UI's theme is a `batocera` one, every renderer (GL 2.1 / GLES 2, legacy GL / GLES 1, Vulkan and the software renderer) draws as Batocera's renderers do: no rounding of drawing positions where Batocera doesn't round, and Batocera's texture filtering (`GL_LINEAR` both ways for the textures it creates linear). Decided once per theme load, no per-draw cost for RetroPie themes, which keep ES's exact rendering everywhere ([theme rendering notes](../porting/batocera-theme-rendering.md)) |
| Fallback fonts of `batocera` themes | Decided 2026-11-15: **Batocera-format themes use Batocera's fallback font chain** (Font Awesome 4.3, Droid Sans Fallback, Pyeojin Gothic, Vazirmatn, Rubik, cut to what each serves there), decided with the renderers' mode from the UI's theme; RetroPie themes keep ES's chain exactly; on a Batocera installation Batocera's chain applies with every theme ([resources notes](../porting/core-resources.md), "Batocera's fallback chain") |
| `ifArch` | `mister` on the DE10-Nano |
| `tinyScreen` | Decided on the real output resolution, not the internal one |
| `lang` | From a new language setting |
| Saturation above 1 | Kept (intended over-saturation); `repeatAt` as Batocera |
| Default theme | RetroPie's carbon, unchanged. The adaptation plan (`carbon-extended`) is dropped: it would render identically, and its one gain, loading one root file instead of 93, comes from the theme engine's file cache instead[^carbon] |
| Theme of an offline installation | Decided 2026-11-27 by the owner: **no theme is shipped** (carbon is CC BY-NC-SA 4.0, MiSTerStation MIT; neither in the release archive nor as a separate one). An air-gapped installation shows ES's look without a theme until the user copies one to the SD card or a USB drive; online, the theme downloader installs one |
| FPGA composition of RetroPie themes | Decided 2026-11-27 by the owner: on the MiSTer, what the FPGA compositor draws in hardware (the video layer, a future background layer, their scaling, opacity and blending) may differ from ES's pixels by the FPGA's filtering and rounding, for RetroPie themes as for Batocera ones (Batocera's own GPU rendering is not ES's pixels either). The software and GL renderers keep ES's exact rendering of RetroPie themes, checked by the reference tests |
| Ambient animations at rest | Decided 2026-11-27 by the owner: **no rate limit** for a theme's `repeat="forever"` storyboards when nothing is pressed (it would change the rendering completely); they run at the frame rate as on Batocera, and the work goes into making each frame cheaper ([backend notes](../porting/backend-native.md), "Idle screens and what a Hypermax frame costs") |
| FPGA background layer | Decided 2026-11-27 by the owner, every recommendation of the [background layer study](mister-fpga-background-layer.md): the prototype first (steps 0 and 1: the bottom image through the existing video layer, no RTL), the RTL work after its results; the layer used only while the bottom full-screen image moves (still frames keep the software's exact pixels); XRGB8888 quality with half-size UI frames; a moving hardware background counts as the screen moving for the half-size rule; the layer off while a menu is open; uploads by the `/dev/mem` copies on a helper thread (no third `MiSTer_fb` page for now); a moving full-screen layer that is not at the bottom (class D) left out; the core's bilinear rounding and the prototype's half-resolution chroma, only while the background moves, documented as deviations |
| FPGA layered composition | Decided 2026-11-28 by the owner (target: 30 fps at native 1080p on every screen; a 960x540 UI scaled x2 only as the last resort), with the recommendations of the [layered composition study](mister-fpga-layered-composition.md): views composed by the FPGA as layers (pages moved, scaled and faded at scanout) while they move, still frames keep the software's exact pixels; order: a census on the PC first (counts per theme and screen), then stage A (pages in today's background layer, RGB565 and whole-pixel camera moves accepted while moving), then stage B (a second DDR port shared with the audio's, the 448 MB above `0x24000000` cleared before a game, 32-bit pages, sub-pixel moves); uploads through `/dev/mem` first, measured before any kernel module; stages C (sprites), D (affine) and E (SDRAM add-on) decided later on measurements; the cases the study finds impossible at 1080p (a full-screen image turning forever, turned video previews, whole-frame effects) accepted as they are; after the census (2026-11-28): fades in stage A keep ES's help prompts unfaded (30 fps at best until stage B gives pages an opacity), and the half-size motion frames of today stay as the fallback, only for the screens stage A does not compose |
| Clearing the cores' memory | Decided 2026-11-28 by the owner, after the [memory clearing study](mister-core-memory-clearing.md): the menu core clears what the official menu core clears (the SDRAM add-on's first 32 MiB, the DDR3 from `0x24000000` to `0x3FFFFFFF`, with zeros) but only with a fast clear when it loads, regardless of Main's framebuffer (the slow background clear removed); a game's launch waits for it as the official menu core does (it does not: no wait added before `load_core`); no clearing when MiSTerStation falls back to the official menu core with the framebuffer shown, as stock quick launches already do |
| Video re-encoding | Decided 2026-11-28 by the owner, after the [measurement study](mister-video-reencoding.md): **no conversion on the MiSTer** (it would only cause problems: the UI's frames, the cores' SD reads, the time); videos are converted beforehand on another computer, to a format the DE10-Nano decodes cheaply (the study's MPEG-2), 1080p videos down to 960x540 and smaller ones keeping their size, under the same names and paths so that `gamelist.xml` and themes stay valid. This replaces the first decision of the same day (an opt-in background conversion on the MiSTer). Settings confirmed on the board by the owner (2026-11-28, the NeoGeo theme's 157 videos converted on a PC in 39 s, decoding 71 % to 42 % of a core, "ça rend très bien"): MPEG-2 at constant q5, a key frame every 10 s, no B-frames, the audio copied, the file's own container and name; a conversion tool for a PC ships with MiSTerStation: `tools/convert-videos/convert_videos.py` in the MiSTer release ([guide](../video-conversion.md)) |
| Automatic update check | Decided 2026-11-29 by the owner (feature Y12): the check for updates runs on its own, **on by default**, and **can be turned off**; it only checks and shows an UPDATE AVAILABLE notice (never downloads or installs), runs in the background without blocking anything, and without a network (or with an unusable clock) fails silently and retries only at its next scheduled check; an exception to the air-gap rule's "no network access on its own", written into CLAUDE.md |
| FreeType's security fixes | Decided 2026-11-29 by the owner, after the dependency review: FreeType stays at **2.13.2** (2.14 changes 721 of 1,508 font comparisons against ES) with the fixes of its known CVEs reachable from theme fonts (CVE-2026-23865, CVE-2026-50811, CVE-2026-95512) **backported**, built from sources vendored in the repository instead of the unmaintained `freetype-sys-nopng` crate; glyph metrics stay identical (reference tests). Done 2026-11-29 (`third_party/freetype`, [development guide](../development.md) "Bundled C sources"): the fixes of CVE-2026-23865 and CVE-2026-95512 are backported; CVE-2026-50811 does not affect this FreeType (its bug was introduced in 2.14.0), so it has no patch |
| FPGA composition, next stages | Decided 2026-11-29 by the owner: the **SDRAM add-on is not used** (stage E dropped: not every MiSTer has one); **pages drawn ahead** (decision 9 of the [layered composition study](mister-fpga-layered-composition.md)): at rest after a move, the neighbours' camera pages are drawn in idle frames, in the cores' DDR3 region `0x24000000`-`0x3FFFFFFF` (free while the menu core runs, cleared at every core load; the menu core's ABI 1.4 lets a layer lie there); **stages B and C go ahead** after it (second memory port, XRGB8888 bilinear background, then the sprite layer), D later for the themes still below 30 fps |
| Quality while the screen moves | Decided 2026-11-29 by the owner, from a performance study's Q1 and Q2 (not published): for a motion frame that the FPGA's pages do not take, the renderer steps down only as far as needed to fit two refreshes: native quality, then the nearest texel instead of `GL_LINEAR` while a camera moves (Q2), then half the resolution along the motion's axis only (960x1080 or 1920x540, Q1), then today's 960x540 frames, then (decided 2026-12-05 by the owner, after the board measured carbon and carbon-2021 at 30 fps inside the Sinden border) the 960x540 frames with the nearest texel for the quads that move; still frames stay exact. Extended 2026-12-05 by the owner, generically (never per theme), after a cross-theme sweep found 61 % of the carousel's loop time in art a 960x540 frame reads at 1.8 texels per pixel or more: during motion, an image sampled at about 1.8 texels per pixel or more in a half-size frame (960x540, and Q1's 960x1080 and 1920x540) takes a 2x2-averaged (half-size) copy of its texture instead of the full-size one, made when needed, kept only while the motion lasts (bounded, counted against `MaxVRAM`, freed after); still frames and the frame that ends a motion stay exact, bit for bit. Implemented as a threshold of 1.8 along both axes, the copy sampled with the nearest texel (the texture's mip level 1, or a deeper level from four texels per pixel along both axes), at most 8.3 MB of copies ([backend notes](../porting/backend-native.md), "Half-size copies of minified images"). Refined 2026-12-07 at the owner's request (tapped motions no worse than without copies, decided from the motion itself): the copies are built only by the half-size frames of a motion that has lasted 0.6 s and that repaint most of the screen, so a carousel tapped once builds none (built from the second half-size frame, art-book-next's tapped steps took 13 % more work on the board) and a held one builds them once it goes on |
| Licences in the releases | Decided 2026-11-29 by the owner: the tarballs ship `LICENSE`, `LICENSES/` and the third-party notices generated for each binary, and the MiSTer install and updates also copy them next to MiSTerStation; FFmpeg's LGPL is met by its exact source as a release asset and MiSTerStation's public source with `build-ffmpeg.sh` to relink (no object files shipped); FFmpeg is built without the libc's `iconv` |
| Signing the fetched driver and modules | Decided 2026-11-29 by the owner: **no signature** of sinden-ui's `driver.lock` or of the kernel modules' manifests: MiSTerStation keeps the trust model of the MiSTer ecosystem (Downloader, the cores, Main: a hash served by the same repository), and a manual signature for every new MiSTer kernel costs more than it protects; the account's two-factor authentication is the protection, and the kernel modules database may only write under `linux_modules/` (no other file MiSTerStation runs). The kernel modules were retired on 2026-12-18 (below): the rule now covers the driver alone |
| Going public | Decided 2026-11-29 by the owner: the Sinden driver's specification moves to the driver's private repository; the history is rewritten without the former in-tree driver, its specification and the owner's real name, and published in a recreated repository (the old one renamed, then deleted by the owner); misterstation-menu goes public at the same time, so the release workflow's `MENU_REPO_TOKEN` is not recreated |
| Effects without a GPU | Per-pixel effects folded into the per-dirty-rect copy to the framebuffer; menu blur computed once; saturation and glow baked once; `crt` and custom GLSL not rendered by the software renderer |

# MiSTer system integration

| Topic | Decision |
|---|---|
| Scope | Everything in MiSTerStation's UI, enabled by a configuration option: the user never needs Main_MiSTer's menu or its scripts. Only a running core's own OSD options stay in Main |
| Services | Started and stopped by running their own binaries (`wpa_supplicant`, `sshd`, FTP, Samba), never through a script |
| Updates | Native updater for cores, MRAs, Main_MiSTer, other files **and the Linux image**, keeping Downloader's local store in Downloader's format so Downloader stays usable |
| Linux image update | Checksum verified, space and memory checked, previous image kept, files replaced only once ready, bootloader write read back, clean reboot; tested first on the owner's board with an SD backup |
| Settings lost by Linux updates | Root password, SSH/FTP state and NTP configuration copied under `/media/fat/linux/` and re-applied at boot |
| Network shares | Mounted by MiSTerStation, reading the existing `cifs_mount.ini` |
| Controllers | Configured in MiSTerStation, which also writes Main_MiSTer's mapping files; Bluetooth pairing and player order in MiSTerStation |
| Security | A page showing the state (default password, shared SSH host keys, anonymous FTP) with fixes, without nagging; disabling SSH asks for confirmation |
| Archived games on MiSTer | Decided by the owner from 2026-11-21 to 2026-11-29 ([archived games notes](../porting/mister-unpack.md)). **Extraction applies only to what MiSTer cannot read directly or cannot read at a usable speed**: what Main or a core opens itself is launched untouched (a zip cartridge through Main's `<game>.zip/<member>` path, whatever its size: the "archive untouched" tier at no cost; CHD images; gzipped UEF tapes). For every other archived game, cartridge or disc, in `.zip` (discs only: Main re-inflates a zipped image from its start on every backward seek), `.7z` and `.gz`: **at most 64 MiB** (the largest listed cartridge, N64; a disc set counts all its files) it is extracted at each launch to a per-launch folder of the tmpfs `/tmp`, the archive never changed (the card stays usable by Batocera), the folder removed once the menu core is back, at the next launch or at start; **larger**, or an image the core mounts and writes to, it is unpacked in place on its first launch (journal, space check, read-back, rename, the game's data following it, the progress screen). The extracted file keeps the member's name, so saves and states keep the names of the zip or plain-file launch. Each archive extension is listed where `.zip` is (Neo Geo and arcade excluded, one system per shared folder). RAR is not supported (2026-11-29: no UnRAR dependency; the PC conversion tool could repack such archives as 7z) |

# Game drives on MiSTer (2026-11-10)

Batocera's user-visible behavior with MiSTer's mechanisms, decided by
the owner on 2026-11-10 ([game drives notes](../porting/mister-game-drives.md)):

| Topic | Decision |
|---|---|
| Union of storages | In MiSTer mode a system's games are those of its `<path>` (the SD card) and of its `folder=` names on every merged USB drive and network share, in Main_MiSTer's `findPrefixDir` order; the same game on several storages: the first one in that order (what the core's file browser opens); each game launches by its real path; a system exists if any of its folders does. Network shares need no prompt. Each storage keeps its own `gamelist.xml` for its games (drives stay portable and ES-compatible). Outside MiSTer mode nothing changes |
| Drive prompt | Batocera's GAME DRIVE DETECTED box (texts, buttons, msgids, queue, notifications) for a mounted USB drive with a games folder of MiSTer's layout; YES merges it now and at the next starts and reloads the lists, IGNORE FOREVER remembers it; choices keyed on the file system id (Batocera's two-button YES / NO without one), kept in `~/.emulationstation/game_drives.cfg`; ejecting or unplugging a merged drive reloads the lists. Decided 2026-11-10 at review: EJECT follows Batocera (the ejected drive's merge is forgotten, the next plug asks again), and with Main's storage on USB (`device.bin`) Main's root drive, Main's `/media/fat`, is always merged, never asked about and never offered to format |
| Format & merge | A USB drive without a usable file system gets Batocera's NEW DRIVE DETECTED box: YES, FORMAT & MERGE, then ARE YOU SURE?, formats it as **exFAT** (Main and the cores read it; Batocera uses btrfs) with one partition and `games/<folder>` for the systems, then merges it. Only a USB block device that is neither the SD card nor `/media/fat`'s drive and has nothing mounted, checked twice, written natively (no tool on the image, no script) |
| Cost | Event-driven (`/proc/self/mounts` `POLLPRI`, block uevents in the main loop's wait), no polling and no thread while idle; the storages listed once per load instead of a `stat` per candidate folder |

# Video sound with the music (2026-11-11)

Asked by the owner after a Raspberry Pi demo (Pi OS Lite, HDMI through
ALSA `hdmi:CARD=vc4hdmi0`, no sound server), where a snap's sound was
heard or not depending on which of it and the music opened the device
first ([video notes](../porting/core-video.md), "ES bugs fixed"):

| Topic | Decision |
|---|---|
| Bug or quirk | Bug: `VideoAudio` and `VideoLowersMusic` mean the video's sound and the ducked music are both heard (Batocera relies on PulseAudio / PipeWire for it); a silent video depending on a race contradicts that |
| Fix | The FFmpeg player mixes its sound in the process into the output `AudioManager` uses, never a second device: on SDL builds into `AudioManager`'s device itself (opened for the video when nothing else holds it, released as after a sound), with the native outputs (MiSTer's `/dev/MrAudio`, ALSA) as a client of their one writer thread, as before. One SDL path everywhere, the desktop included: the samples go through the same conversions as the sounds (libswresample to 44.1 kHz, then SDL to the hardware), and the picture follows the sound as it is heard, the output's latency included (see the [video notes](../porting/core-video.md), "Audio and picture sync") |
| Cost | Under 0.1 % of a Cortex-A9 core to mix 48 kHz stereo S16 (estimate); no thread, device or allocation while no video with sound plays |
| Not covered | libVLC's output and the screen reader's speech still open their own SDL device (see the video notes' follow-ups) |

# Batocera 43.1's wording (2026-11-11)

Decided by the project owner after the third cabinet test, where screens
showed 703116c6a's translations next to a Batocera 43.1 using its own
([locale notes](../porting/batocera-locale.md), "Which checkout wins"):

| Topic | Decision |
|---|---|
| Rule | Whenever Batocera 43.1 translates a msgid, its translation wins over 703116c6a's, in every language; 703116c6a's is kept where 43.1 has none or only a different (reworded) msgid. Replaces the per-message `PREFER_43` list of `scripts/gen-locale.py` |
| Scope | Every catalog, regenerated: 1,943 translations changed, 203 in French (129 in wording, 74 in typography); the input configuration's button names too. 43.1's own slips are kept as the cabinet shows them; a translation that does not name MiSTerStation is replaced in the extra files, as before |

# The Sinden light gun driver (2026-11-26)

Decided by the project owner when the driver became a program of its
own with a control API ([Sinden notes](../porting/sinden.md)):

| Topic | Decision |
|---|---|
| Process | MiSTerStation stops embedding the private sinden-driver crate and runs the driver's program as a child process while a Sinden is plugged (the system's service instead when one answers, a desktop with the sinden-ui package): no private access and no build flag for contributors, every build with the Sinden support |
| Socket | The child's control socket in a private folder MiSTerStation makes, mode 0700, on a tmpfs (`$XDG_RUNTIME_DIR`, `/run` when a tmpfs, else `/tmp`), a stale socket removed before the start; the driver makes the socket mode 0600 |
| Mode | The joystick mode only: the driver is started with `--set Joystick=1` (both players, over the user's file; the driver refuses a `set_config` of the mode); the mouse and keyboard mode's maps, warning and mode-dependent choices are removed; SINDEN GUN SETTINGS have no mode choice |
| Buttons | The joystick mode's roles stay Main_MiSTer's menu map's (rear left back, front right Start); custom `JoystickModeButton*` keys are not supported: the driver's table stays Sinden's default, MiSTerStation never writes a `Button*` or `JoystickModeButton*` key, and a layout is set in MiSTerStation's own mapping |
| Navigation off | Nothing more for a keyboard node's arrows (no mouse mode any more) |
| Install | On a MiSTer the updater installs and updates the program from sinden-ui's releases (`driver.lock`), once a Sinden was plugged or the setting asks |
| Camera kernel modules retired | Decided 2026-12-18 by the owner: sinden-driver 0.4.0 captures the gun's camera itself over usbfs (no V4L2, no `uvcvideo`; the official MiSTer kernel has no media support and the pull request enabling it was refused), so MiSTerStation's machinery for the camera's V4L2/UVC kernel modules on the stock kernel is **removed completely, with no migration or compatibility path** (nobody but the project's own boards used it, MiSTerStation not being public): the module loader and its USB watch, the plug-time fetch of the modules, the first-Sinden offer and the OPTIONAL DATABASES entry of `misterstation_kernel_modules`, the `MiSTerStationSindenDatabasesOffered` setting and the `MISTERSTATION_KERNEL_MODULES_DB` variable; a plug fetches the driver's program alone. Driver 0.4.1 (two cameras on one bus) is the version to validate with two guns. The modules' repository and the modules already on cards are left to the owner ([Sinden notes](../porting/sinden.md), "No camera modules any more") |

[^features]: Inventory of Batocera EmulationStation features
[^theme-format]: Batocera theme format specification
[^mister-system]: Native MiSTer Linux system integration
[^carbon]: Carbon adaptation plan
