# Porting notes

How each part of MiSTerStation works and why: what comes from
EmulationStation (ES), what comes from Batocera's fork and from the Degauss
frontend, and what is specific to the MiSTer.

# Start here

* [Architecture and porting rules](../ARCHITECTURE.md) - How EmulationStation's C++ structure maps to Rust in MiSTerStation, and the rules every port follows.
* [Known limits](follow-ups.md) - What MiSTerStation does not do, or does differently from EmulationStation and Batocera without meaning to, by subject.

# Core

The base of the program, ported from ES's `es-core`.

* [Utilities, settings, log and scripts](core-utils.md) - The base layer of the program: strings, files, dates, numbers, XML, zip archives, settings, log, HTTP, event scripts and system calls.
* [Resources, textures and fonts](core-resources.md) - How MiSTerStation finds resources, decodes images and SVGs, keeps textures within a memory budget, and draws text with its fallback fonts.
* [Input](core-input.md) - How key presses, pads and remote controls become the inputs the screens receive, and how es_input.cfg is read and written.
* [HDMI-CEC remote control](core-cec.md) - How the TV's remote control drives the UI through HDMI-CEC, with libCEC as an optional feature.
* [Sound and music](core-audio.md) - How MiSTerStation plays ES's menu sounds and Batocera's background music, on SDL, ALSA or the MiSTer's own output, and sets the volume.
* [Video](core-video.md) - How MiSTerStation plays videos: ES's component with its libVLC and omxplayer players, and the FFmpeg player used on the MiSTer and the Raspberry Pi.
* [Theme loading](core-theme.md) - How a theme's XML files are read into views, elements and properties, and what is shared between systems to load them fast.
* [Base components and the window](core-components-base.md) - The components every screen is made of (images, texts, buttons, switches, sliders, help bar) and the window that draws them.
* [Lists, grids, menus and editors](core-components-lists.md) - The components that hold others: lists, grids, menus, option lists, scrolling texts, and the text and date editors.
* [Core dialogs](core-guis.md) - The core's four screens: message box, text popup, device detection and button mapping, and how they close and call back.

# Renderers and platforms

How the picture reaches the screen, and input the program.

* [Native backends: framebuffer, evdev, desktop window](backend-native.md) - How the framebuffer, evdev and desktop-window backends replace SDL2 on a machine without a GPU, and how they keep SDL 2.26.5's keycodes, joystick numbering and GUIDs so that es_input.cfg files keep working.
* [Software renderer](software-renderer.md) - How ES's pixels are drawn on a CPU without a GPU: what is repainted, the pixel loops, filtering, the two cores and the caches, with their costs.
* [Software renderer: frames in motion](software-renderer-motion.md) - What is drawn differently while the whole screen moves on MiSTerStation's menu core: half-size frames, the pictures handed to the FPGA, and how far these frames are from ES's pixels.
* [SDL2 and OpenGL](backend-sdl-gl.md) - How the SDL2 window, input and presentation layer and the OpenGL 2.1 / OpenGL ES 2.0 renderer map onto EmulationStation's code, and where they differ and why.
* [OpenGL 1.4 and OpenGL ES 1.0](backend-gl-legacy.md) - How the renderer for old OpenGL 1.4 and OpenGL ES 1.0 drivers maps onto EmulationStation's Renderer_GL14 and Renderer_GLES10, how it is selected and where it differs.
* [Vulkan](backend-vulkan.md) - How the optional Vulkan 1.0 renderer, which EmulationStation does not have, is built, and what keeps its pixels equal to those of the OpenGL and software renderers.

# Application

Systems, games, views and menus, ported from ES's `es-app`.

* [Main program and screensaver](app-main.md) - The main program and the screen saver: command line, start and shutdown, the main loop with its frame pacing and skipped frames, and how the screen is taken and given back on a MiSTer.
* [Systems, games and gamelists](app-data.md) - How MiSTerStation holds games, systems, gamelists and metadata: ES's data classes in Rust, Batocera's additional metadata, gamelist recovery and tools, and the ES bugs fixed.
* [Library index](library-index.md) - How MiSTerStation starts faster on large libraries by keeping, for each system, what scanning its folders and reading its gamelist gave, and how it knows when to read them again.
* [Collections](app-collections.md) - Automatic, custom and dynamic collections: how ES's collection manager works in Rust, what Batocera adds (collections per genre and arcade board, filters, grouping, system sorts), and the ES bugs fixed.
* [System view and game lists](app-views.md) - The system view and the game lists: how ES's views are ported, how a view may call the controller that is calling it, how images load without making the user wait, and the ES bugs fixed.
* [Components of the game lists](app-components.md) - The components game lists are made of (text list, rating stars, image grid and its tiles): how they are ported, the ES bugs fixed and the quirks kept.
* [Main menu and settings menus](app-guis-menu.md) - The main menu and the settings menus: how ES's menus are ported to Rust, which Batocera entries are added and where, and the differences and fixes.
* [Game menus, filters and metadata editor](app-guis-gamelist.md) - The screens opened from a game list (game menu, list options, filters, metadata editor, scraping): what comes from ES, what Batocera adds, and the bugs fixed.
* [Scrapers](app-scrapers.md) - How scraping works: ES's TheGamesDB and ScreenScraper scrapers in Rust, Batocera's media types, background runs and screens, the platform maps used on a MiSTer, and the ES bugs fixed.

# Themes

The theme features of Batocera, on top of ES's.

* [Theme format reference](batocera-theme-format.md) - Reference of the Batocera theme format as MiSTerStation accepts it: elements, properties, variables, expressions, bindings and storyboards, and what has no effect.
* [Parsing Batocera themes](batocera-theme.md) - How MiSTerStation recognizes a Batocera theme, loads it with Batocera's rules, and hands the result to the components.
* [Drawing Batocera themes](batocera-theme-rendering.md) - How MiSTerStation draws what Batocera themes add to EmulationStation's (animations, bindings, templates, effects, videos, menu styles) without a GPU, and what differs from Batocera.

# Games and game lists

What Batocera and Degauss add around the games.

* [Systems, groups and folder scans](batocera-systems.md) - What Batocera adds to the model of a system: more elements in es_systems.cfg, groups, a choice of emulators, faster and stricter folder scans, hidden systems, multi-disc games, statistics and the variables given to themes.
* [System view and choice of the game view](batocera-views.md) - What the system view and the game lists take from Batocera: transitions, fast moves and search, the choice of a view, the game carousel and the marks on game names.
* [Game lists](batocera-gamelist.md) - What Batocera adds to the game lists: the buttons and their long presses, search, letter jumps, the parent folder, the game panel's extra pictures, folder previews, themes per game and values bound to the selected game.
* [Sorting, filters, search and dynamic collections](batocera-sort-filter.md) - How the game lists are sorted, filtered and searched as in Batocera: the sorts and the one remembered per system, case and accents, the filters, similar games, dynamic collections, and what it costs.
* [Versions of a game as one entry](batocera-versions.md) - How the regional versions and clones of a game are grouped behind one entry of the game lists, as in Batocera: what tells that two files are one game, the default version, the choice at launch, and what it costs.
* [Reference data and ROM hashes](batocera-data.md) - The data files and tables behind genres, user tags, arcade names, light gun and wheel games, and the ROM hasher: what each file holds, when it is read and what it costs.
* [Launching a game](batocera-launch.md) - How a game is launched and what MiSTerStation takes from Batocera around it: emulators and cores, the command's placeholders and their quoting, netplay, the startup game, languages, local art and the displayed list.
* [Emulator options: how they work](batocera-options.md) - How the options of emulators and cores are described in es_features.cfg, where their values are stored, and how they reach the game: command placeholders, a generated RetroArch configuration file, or the MGL file on a MiSTer.
* [Emulator options: the menus](batocera-emulator-menus.md) - The menus that choose an emulator or core and set its options, for all systems, one system or one game: what they show on a MiSTer and elsewhere, where the values are stored and what differs from Batocera.
* [Save states and media viewers](batocera-save-states-viewers.md) - How save states are listed, launched, copied and deleted, in emulators and on a MiSTer, and how pictures, manuals, maps and videos of a game are shown full screen without temporary files.
* [Multi-game zips, arcade games without ROMs](degauss-library-features.md) - How the game lists can show a zip as the games it holds and hide the arcade games whose ROM files are missing, two optional features taken from the Degauss frontend.
* [Personal folders and other browsing features](degauss-navigation-features.md) - How the optional browsing features taken from the Degauss frontend work: personal folders on the home screen, options kept per folder, a controller tester, artwork loaded ahead, a filter for worn buttons and a prompt before the startup game.
* [Shortcuts, artwork aspect and other small features](degauss-small-features.md) - How the small optional features taken from the Degauss frontend work: shortcuts on held buttons, swapped X and Y, artwork shaped for the display, your own logos, a screen rotation per folder and the speed of scrolling texts.

# Interface

The menus, messages and helpers Batocera adds.

* [Settings menus and file browser](batocera-menus.md) - The building blocks of the settings menus (group headers, descriptions, submenus, tabs, scrollbar, multi-line rows) and the gamepad file browser: how they follow Batocera while ES's menus keep their look, and what they cost.
* [Pads, light guns, mouse and touch](batocera-input.md) - How MiSTerStation handles pads, players, light guns, the mouse and touch the way Batocera does: configuration lookup, automatic pad setup, the Sinden border and the controller menus.
* [On-screen keyboard, long press, web images](batocera-input-http.md) - The long-press helper, the on-screen keyboard with its layouts and password entry, the HTTP request options and the web image component, taken from Batocera.
* [Translations and right-to-left languages](batocera-locale.md) - Where MiSTerStation's translations come from, how to review or add some, and how it lays out Arabic and Hebrew and changes language without a restart.
* [Screen reader](batocera-accessibility.md) - How the screen reader speaks the menus and the game lists through an external espeak-ng program: what is said and when, what it costs, how it differs from Batocera and how to install espeak-ng.
* [Notifications and splash screens](batocera-notifications.md) - How MiSTerStation tells the user what happens in the background: stacked toasts, progress cards, the busy popup, the splash screens, and the queue through which other threads reach the interface without polling.
* [Clock, status icons and other overlays](batocera-overlays.md) - The clock, controller bar, network and battery icons, volume and brightness boxes, frame-rate box and message box icons, and how they wait for changes instead of polling.
* [Screensaver and video options](batocera-screensaver-video.md) - Batocera's screensaver options (game info, clock, decorations, custom videos, suspend) and what every video gains: pause under menus, end of file, theme properties.

# Online services and content

Everything here runs only when the user asks for it or sets it up.

* [ArcadeDB, HfsDB, IGDB and ScreenScraper](batocera-scraper-engines.md) - How the ArcadeDB, HfsDB and IGDB scrapers and Batocera's additions to ScreenScraper work: the requests, the accounts, regions and languages, the retries, the costs and the differences from Batocera.
* [MiSTer Game Artwork Databases and Libretro](degauss-artwork-scrapers.md) - How games get their pictures and texts from the MiSTer Game Artwork Databases on the card or from libretro's databases, and how a scraping run writes its gamelists safely.
* [Theme and content downloads](batocera-content.md) - How themes and other content are downloaded and installed in the background: the queue with its progress card, the theme list, the safe replacement of an installed theme, the costs and the differences from Batocera.
* [Radio and music servers](batocera-music-sources.md) - How the menu music can come from internet radio, Plex, Jellyfin or Audius: the native player, the codecs, what happens when the network fails, how accounts are kept, the costs and the differences from Batocera.
* [RomM game server](batocera-romm.md) - How MiSTerStation shows and downloads the games of a RomM server: pairing, reading the library, media, downloads, save sync on Batocera, what is asked of the network, the costs and the differences from Batocera.
* [RetroAchievements](batocera-retroachievements.md) - How RetroAchievements work in MiSTerStation: the account, the profile and achievement screens, how a game is recognized from its files, who unlocks achievements during play in an emulator and on a MiSTer, and what it all costs.
* [Web API and Zaparoo](batocera-web-api.md) - The HTTP API on port 1234, MiSTerStation's web page and the Zaparoo NFC tags: who can access them, their routes, their cost and the differences from Batocera.

# Startup and Batocera installations

Settings, scripts, and running in place of Batocera's own frontend.

* [Settings, paths and command line](batocera-settings-startup.md) - Batocera's settings keys, system and game options, folders, command-line options, boot video and ready flag, and how es_settings.cfg stays compatible with ES.
* [Event scripts](batocera-scripting.md) - How user scripts run on ES's and Batocera's events: their folders, order, arguments and logs, which events wait for them, and their cost.
* [How the Batocera features are wired together](batocera-integration.md) - What connects Batocera's features in the application: startup and exit, menu entries, theme bindings in the views, collections, and the launches refused on a MiSTer.
* [Running on a Batocera installation](batocera-installation.md) - How MiSTerStation takes Batocera's conventions, menus and scripts when it replaces Batocera's EmulationStation on a Batocera installation, and what it does differently there.
* [Control center](batocera-control-center.md) - The card that slides over the frontend or a running game on a Batocera installation: who shows it, its window, its description file and its theme.

# MiSTer: games

Starting games as cores, beside Main_MiSTer.

* [Launching cores and returning from them](mister.md) - How MiSTerStation starts games as MiSTer cores and takes the screen back from Main_MiSTer, with the light gun setup, the Neo Geo sets and the updates of the systems catalogue.
* [Systems catalogue](mister-systems.md) - How the systems of the shipped es_systems.cfg are described for a MiSTer: the slot of each file type, folders, core variants, platforms, and the cores left out and why.
* [Cores, MGL files and Main's favorites](mister-mgl.md) - How MiSTerStation shows what Main_MiSTer's Cores menu shows (installed cores, MGL files, ao486 collections), and shares its favorites with Main's.
* [Core builds and RetroAchievements](mister-core-variants.md) - How MiSTerStation offers the builds of a core installed on the card (standard, RetroAchievements, unstable, Dual SDRAM...), per system and per game, and installs what RetroAchievements need on a MiSTer.
* [Archived games](mister-unpack.md) - How games kept in zip, 7z or gzip archives are started on a MiSTer, either through Main_MiSTer's own zip support, from a copy in memory, or unpacked once on the card.
* [Game drives](mister-game-drives.md) - How the games of USB drives and network shares appear with those of the SD card on a MiSTer, where their gamelists live, and how a new drive is detected, merged or formatted.
* [Physical discs](mister-physical-discs.md) - How a game disc in a USB optical drive is recognized, played by its MiSTer core without changing Main_MiSTer, or copied to the library.
* [Sinden light gun](sinden.md) - How MiSTerStation runs the driver program a Sinden light gun needs: when it starts and stops, its configuration, how a missing program is fetched, and what happens without it.

# MiSTer: display

* [FPGA compositor](mister-fpga.md) - How MiSTerStation's own menu core lets the DE10-Nano's FPGA compose the screen (pages, videos, moving backgrounds, half-size motion frames), why it is built this way, and what it costs.
* [Rotation, offsets and CRT output](mister-crt.md) - How SYSTEM SETTINGS > DISPLAY turns and moves MiSTerStation's screen and shows it on an analog CRT with the stock Main_MiSTer, and the limits of that output.

# MiSTer: system

The settings and updates of the MiSTer itself, without scripts.

* [System menus](mister-system-menus.md) - The screens of SYSTEM SETTINGS on a MiSTer (network, Bluetooth, controllers, services, storage, MiSTer.ini, display, clock, updates, scripts), what each row does and how the screens stay responsive.
* [Shared parts](mister-system.md) - What MiSTerStation's system menus on a MiSTer are built on: worker threads, safe file writes, the MiSTer.ini reader, network status, and how MiSTer Linux boots and keeps its settings.
* [Wi-Fi and network](mister-system-network.md) - How MiSTerStation joins Wi-Fi networks and sets a static address, DNS servers and the host name on a MiSTer, without scripts.
* [Bluetooth](mister-system-bluetooth.md) - How MiSTerStation pairs and manages Bluetooth controllers on a MiSTer by talking to BlueZ directly, and how it shares Bluetooth with Main_MiSTer.
* [BIOS check on MiSTer](mister-bios.md) - Which BIOS files the MiSTer's cores cannot start without, where they are looked for, and what the check leaves out.
* [Support file and backup on MiSTer](mister-user-data.md) - What the support file and the backup of the user's data hold on a MiSTer, how secrets stay out of the first, and how to restore the second.
* [Services, security and network shares](mister-system-services.md) - How MiSTerStation turns SSH, FTP and Samba on or off, changes passwords and keys, mounts network shares, and keeps these settings across Linux updates.
* [MiSTer.ini, time zone, storage and clock](mister-system-settings.md) - How MiSTerStation edits MiSTer.ini without disturbing it, and sets the time zone, the MAC address, the storage and the clock of a MiSTer.
* [Controller mappings shared with Main_MiSTer](mister-system-input.md) - How a pad configured once, in MiSTerStation or in Main_MiSTer, works in both: Main's mapping files, how the configurations are converted, and the button and key remaps.
* [Updater](mister-system-update.md) - How MiSTerStation updates a MiSTer (cores, Main_MiSTer, optional databases, the Linux image, the automatic check and updates from a USB drive) while staying compatible with Downloader and Update_All.
* [INI profiles, core updates and diagnostics](degauss-system-features.md) - How MiSTerStation switches between MiSTer.ini profiles with a way back, lists what changed in the cores, prints diagnostics on the command line, and why S-Video colour works with the official menu core.
