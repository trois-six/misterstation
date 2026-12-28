---
type: Porting Notes
title: "MiSTer system menus (src/app/guis/mister)"
description: "The screens of SYSTEM SETTINGS on a MiSTer (network, Bluetooth, controllers, services, storage, MiSTer.ini, display, clock, updates, scripts), what each row does and how the screens stay responsive."
tags: [porting, mister, system, menus, network, wifi, bluetooth, controllers, services, security, storage, mister-ini, time, updates, scripts, batocera]
status: draft
sources:
  - { id: main-menu, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/menu.cpp", title: "Main_MiSTer menu.cpp (System Settings storage entries)" }
  - { id: main-cfg, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/afb917fce1f3089e3d242331ddae6456ac0da8e4/cfg.cpp", title: "Main_MiSTer cfg.cpp (cfg_parse, ini_parse, cfg_get_name, cfg_error)" }
  - { id: b-menu, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiMenu.cpp", title: "Batocera GuiMenu.cpp (openNetworkSettings, openWifiNetworks, getCountryCodes)" }
  - { id: b-wifi, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiWifi.cpp", title: "Batocera GuiWifi.cpp" }
  - { id: b-bt, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiBluetoothDevices.cpp", title: "Batocera GuiBluetoothDevices.cpp, GuiBluetoothDeviceOptions.cpp, GuiBluetoothPair.cpp" }
  - { id: b-pads, resource: "https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/guis/GuiControllersSettings.cpp", title: "Batocera GuiControllersSettings.cpp" }
  - { id: tzdata, resource: "https://data.iana.org/time-zones/tzdb/iso3166.tab", title: "IANA time zone database iso3166.tab (public domain)" }
  - { id: main-scripts, resource: "https://github.com/MiSTer-devel/Main_MiSTer/blob/ac2e102990fd4e3df83809565873db2d25037ecf/menu.cpp", title: "Main_MiSTer menu.cpp at ac2e102 (MENU_SYSTEM_SUB_SCRIPTS, MENU_SCRIPTS_PRE, MENU_SCRIPTS_FB, MENU_SCRIPTS_FB2), file_io.cpp (ScanDirectory, DirentComp, get_display_name, FileSaveConfig), video.cpp (video_chvt, video_fb_enable, video_cmd), input.cpp (pad keys while the framebuffer is shown)" }
  - { id: degauss, resource: "https://github.com/giancarloerra/Degauss/blob/f1f0d53/README.md", title: "Degauss README, Running MiSTer scripts (PolyForm Noncommercial: behaviour only)" }
  - { id: linux-vt, resource: "https://github.com/torvalds/linux/blob/master/drivers/tty/vt/vt_ioctl.c", title: "Linux vt_ioctl.c (change_console ignores switches in KD_GRAPHICS) and vt.c (redraw_screen notifies tty0/active)" }
---

# Scope

On a MiSTer, SYSTEM SETTINGS holds everything the user would otherwise do
in Main_MiSTer's menu, in its scripts or over SSH. No ES file is ported
here: the structure and the texts follow Batocera's menus[^b-menu], the
look is ES's, and the rows are built with
[the settings framework](batocera-menus.md). The work itself is done by
the backends of `src/app/mister/system/`
([foundations](mister-system.md)).

The screens are compiled with the feature `mister-system` and shown when
`mister::system::enabled()` (MiSTer mode). Showing the entries loads
nothing; each screen loads when it opens.

| File (`src/app/guis/mister/`) | Screens |
|---|---|
| `live.rs` | menus that follow a worker, dialogs, toasts |
| `system_screen.rs` | menus built from a state loaded in the background |
| `network.rs`, `countries.rs` | NETWORK SETTINGS, WI-FI NETWORKS, IP SETTINGS; the countries[^tzdata] |
| `bluetooth.rs` | BLUETOOTH, DEVICE OPTIONS, the pairing dialogs |
| `controllers.rs`, `controllers/remap.rs` | CONTROLLERS, a pad's menu, the remaps |
| `services.rs`, `security.rs` | SERVICES, SECURITY |
| `storage.rs`, `backup.rs` | STORAGE, NETWORK SHARES, BACKUP USER DATA |
| `ini_settings.rs` | VIDEO & AUDIO (`MiSTer.ini`) |
| `display.rs` | DISPLAY |
| `date_time.rs` | DATE & TIME, MAC ADDRESS |
| `updates.rs`, `optional_databases.rs`, `core_updates.rs` | UPDATES, UPDATES & DOWNLOADS, LINUX UPDATE, OPTIONAL DATABASES, CORE UPDATES |
| `scripts.rs` | [SCRIPTS](#scripts-scriptsrs) |
| `info.rs`, `support.rs` | INFORMATION, CREATE A SUPPORT FILE |

# How the screens work

**No system call that can wait runs on the UI thread.** Reading the card,
starting a program or remounting a disk would freeze the picture. There
are two kinds of screens:

* **Loaded screens** (`Loaded`): Batocera's busy popup shows while the
  state is read on the shared background worker, then the menu opens. An
  action and the reading that follows run in one background call, and the
  rows are rebuilt with the cursor kept.
* **Live screens** (`LiveMenu`): network and Bluetooth, whose state
  changes by itself. A worker posts its latest state in a one-value slot
  and wakes the UI thread; several posts before the wake count as one. The
  rows are rebuilt from that state. Each row has a key, so the cursor
  stays on its row while a scan adds others.

A switch or a list acts as soon as its value changes. These screens never
write `es_settings.cfg`, except for the few settings that are
MiSTerStation's.

Results that need no answer are toasts; pairing questions open even over
another menu. Text is typed on Batocera's on-screen keyboard (`UseOSK`).
Passwords show as dots, in the row and while they are typed
([password entry](batocera-input-http.md#password-entry)), and the editor
starts empty.

# NETWORK SETTINGS (`network.rs`)

Batocera's screen, on MiSTer's [network backend](mister-system-network.md).

| Row | Shown | Does |
|---|---|---|
| IP ADDRESS | always | the address Main shows (Wi-Fi first, then Ethernet), or `NOT CONNECTED` |
| NETWORK STATUS | always | `CONNECTED (ETHERNET)`, `CONNECTED (WI-FI)`, `NOT CONNECTED` |
| ETHERNET | always | speed, `NOT CONNECTED` or `NO ADAPTER` |
| WI-FI | once the worker answered | network and quality, state, `OFF`, `NO ADAPTER` |
| HOSTNAME | always | text entry, checked, then written |
| MAC ADDRESS | always | the screen of DATE & TIME |
| ETHERNET SETTINGS, WI-FI IP SETTINGS | always; Wi-Fi running | IP SETTINGS |
| NETWORK SHARES | always | the screen of STORAGE |
| ENABLE WI-FI | a wireless adapter | at once |
| WI-FI NETWORKS | Wi-Fi running | below |
| WI-FI COUNTRY | Wi-Fi running | `N/A` then 249 countries, at once |

**WI-FI NETWORKS** scans when it opens, and again with REFRESH. It shows
the connection, the saved networks (A: CONNECT or DISCONNECT, FORGET THIS
NETWORK) and the networks in range, strongest first. A on a network joins
it, asking for the key when it needs one. WEP, enterprise and OWE networks
are refused with a message. ADD A HIDDEN NETWORK asks for the name and the
key. After a wrong key, the network just added is removed.

**IP SETTINGS**: AUTOMATIC (DHCP), or MANUAL with IP ADDRESS (`/24` when no
length is given) and GATEWAY; up to three DNS SERVERS in both cases. APPLY
checks the values, writes them, then asks KEEP or REVERT. A message says
when the copy that survives Linux updates could not be written.

Leaving the screen does not wait for the Wi-Fi worker, which saves and
stops on its own; the next Wi-Fi menu and a power-off wait for it.

# BLUETOOTH (`bluetooth.rs`)

Batocera's entries, device list and device options[^b-bt], on
[BlueZ](mister-system-bluetooth.md).

| Row | Shown | Does |
|---|---|---|
| STATUS | until BlueZ answers, or without it | `PLEASE WAIT...`, `SERVICE NOT RUNNING`, `UNAVAILABLE` |
| BLUETOOTH ADAPTER, RESET THE USB BLUETOOTH ADAPTER | no adapter | MiSTer's `hcireset` |
| ENABLE BLUETOOTH | an adapter | power |
| PAIR BLUETOOTH PADS AUTOMATICALLY | powered | Main's `btpair`, after a reset of the adapter when `MiSTer.ini` has `bt_reset_before_pair=1` |
| SEARCH FOR DEVICES | powered | starts and stops the search |
| PAIRED DEVICES | always | state and battery; A opens DEVICE OPTIONS |
| DEVICES IN RANGE | searching | named devices not paired, strongest first; A pairs, trusts and connects, A again cancels |
| FORGET ALL DEVICES | a paired device | after a confirmation |
| RESET THE BLUETOOTH ADAPTER | an adapter | `hciconfig hci0 reset` |
| PAIRING AGENT | an adapter | how MiSTerStation presents itself to the devices (below) |

DEVICE OPTIONS has ADDRESS, STATUS, BATTERY, TRUSTED, CONNECT or
DISCONNECT, and FORGET THIS DEVICE. REFRESH reads the batteries again.

**The pairing agent asks the user**: a passkey to compare, a PIN or a
passkey to type here (`0000` is proposed for a PIN), a code to type on the
device, a service to allow. Its dialog closes when BlueZ cancels the
request, and when the user leaves BLUETOOTH.

PAIRING AGENT chooses the capability announced: DISPLAY AND YES/NO (the
default); NO INPUT, NO OUTPUT, which is Batocera's, and with which a
keyboard that needs a passkey fails; KEYBOARD AND DISPLAY, DISPLAY ONLY or
KEYBOARD ONLY. It is saved as `MiSTerBluetoothAgent`, only when it is not
the default.

# CONTROLLERS (`controllers.rs`)

Three groups, from the [controller mapping](mister-system-input.md)
backend, then BLUETOOTH SETTINGS:

* **the connected pads**, with the state of their mapping in Main:
  `DEFINED` (a mapping file exists), `NOT DEFINED` (Main uses its database
  or its default), `UNKNOWN`, `NOT CONFIGURED` (no configuration in
  MiSTerStation);
* **NOT CONNECTED**: the pads of the user's `es_input.cfg` that are not
  plugged in. When Main names a pad's files from more than its USB ids,
  they cannot be told apart, and the pad's menu only asks to connect it;
* **KEYBOARDS**: those plugged in, and those that have a remap file.

A pad's menu:

* **DEFINE BUTTONS** opens ES's input configuration for this pad; its OK
  writes `es_input.cfg` and Main's mapping. The pad must be connected.
* **RESET MISTER MAPPINGS** deletes, after a confirmation, every mapping
  file of the pad; Main goes back to its default.
* **PER-CORE MAPPINGS** lists the cores that have a mapping of their own,
  made in Main's OSD, and deletes one or all. The core then follows the
  pad's mapping again.
* **ARCADE GAME BUTTONS** lists the `.mra` files of `_Arcade` and shows, for
  one, which pad button Main gives to each button of the game, without a
  per-core file. The core's own positional names (`gamepad_defaults=1`)
  exist only while it runs, so they are not followed.
* **BUTTON/KEY REMAP** is Main's "Button/Key remap" and its "Advanced"
  list, laid out like Batocera's PAD TO KEYBOARD CONFIGURATION. For the
  main menu or one core: up to 32 remaps, each with up to 4 inputs pressed
  together, the buttons or keys it sends, the core's buttons, and an
  autofire rate. Leaving with changes asks whether to save them.

**KEYBOARD REMAP** is Main's "Remap keyboard". Main asks to press the
keys; here they are picked from lists, so a pad can do it. The file is
written when the menu closes, or removed when no key is remapped.

# SERVICES and SECURITY

SERVICES has one switch per service (SSH, FTP, SAMBA). It starts or stops
the service at once and at boot, as MiSTer's own scripts do, where
Batocera waits for the menu to close: a failure is then reported on the
row the user just changed. Turning SSH off asks first, since it closes
open sessions.

SECURITY states facts and offers the fix, without warnings:

* ROOT PASSWORD and SAMBA PASSWORD;
* SSH HOST KEYS: the ones every MiSTer install shares, or unique;
  GENERATE NEW HOST KEYS warns that clients will notice;
* ANONYMOUS FTP, and DENY ANONYMOUS UPLOADS, which is applied again after
  a Linux update ([services notes](mister-system-services.md)).

# STORAGE and NETWORK SHARES (`storage.rs`)

* **STORAGE** shows where Main reads its files, SD CARD or USB, with
  Main's own message when it fell back to the card. SWITCH TO USB / SWITCH
  TO SD CARD writes `device.bin`, then offers to restart. The drive must
  be there at start: Main waits 30 s for it.
* **DRIVES**: the card, drives and shares with their file system and free
  space, and EJECT. The list follows drives being plugged and unplugged: a
  worker sleeps on `/proc/self/mounts` while the screen is open.
* **BACKUP USER DATA** copies the saves, settings and gamelists to a drive
  or a share ([notes](mister-user-data.md#backup)).
* **OPTICAL DRIVE > PHYSICAL DISCS**: OFF, ASK or AUTO-LAUNCH
  ([physical discs](mister-physical-discs.md)).
* **NETWORK SHARES** edits `cifs_mount.ini` (server, share, user,
  password, folders, options, mount at boot...), and has MOUNT NOW,
  UNMOUNT, and UNMOUNT ALL for every CIFS mount, whoever made it. Edits
  are written when the screen closes or before a mount, keeping the file's
  other lines. A mount on a server that does not answer cannot be
  interrupted, so it runs on a thread of its own with a progress card, and
  the menus stay usable.

# VIDEO & AUDIO (`ini_settings.rs`)

An editor of `MiSTer.ini`, on the [settings
writers](mister-system-settings.md).

* **INI FILE**: `MiSTer.ini` or one of the alternative files Main lists.
  The screen opens on the one Main uses. When there is no `MiSTer.ini`,
  Main uses its built-in defaults and never reads
  `MiSTer_example.ini`[^main-cfg]; the row says so, and the first change
  creates `MiSTer.ini` from the example.
* **PROFILE IN USE** selects which file Main uses, with 15 seconds to
  confirm ([INI profiles](degauss-system-features.md#ini-profiles)).
* **ERRORS IN THE FILE** lists the values Main cannot read. Options it does
  not know are listed apart, as OPTIONS MAIN_MISTER IGNORES: they may be
  typing errors or belong to another release.
* **SETTINGS FOR**: all cores, a section of the file, or another core.
* **Groups**: VIDEO OUTPUT, ANALOG OUTPUT, PICTURE, AUDIO, MENU AND OSD,
  BOOT, INPUT, HDMI-CEC, and EXPERT with every other option. A row says
  where else the option is set, and when the change applies if not at the
  next core.
* **Editors**: named choices, switches, the files of `Filters/` and the
  like, or text. DEFAULT comments the line out. A value that Main would
  not read back is refused; an unknown value already there stays
  selectable. `fb_terminal` is shown and not editable, because
  MiSTerStation needs it.
* **Saving**: when the screen closes, atomically, with `MiSTer.ini.bak`.
  If another program changed the file meanwhile, the user chooses APPLY
  (the changes are made in the new content) or DISCARD.

# DISPLAY (`display.rs`)

* **SCREEN ROTATION**: AUTO, 0, 90, 180 or 270 degrees clockwise. AUTO, the
  default, follows Main's `osd_rotate`. **SCREEN OFFSET X / Y**: -100 to
  100 pixels. ES has both on its command line only and never saves them;
  here they are kept in `SavedScreenRotate` and `SavedScreenOffsetX/Y`,
  and `--screenrotate` or `--screenoffset` wins.
* They apply when the menu closes: the screen is taken again and the views
  are rebuilt when its size changed, without the restart Batocera needs.
  A quarter turn makes a portrait screen. A new rotation is shown for 15
  seconds and kept only if the user confirms.
* **CRT OUTPUT** (OFF, 15 KHZ, 31 KHZ): MiSTerStation on the analog output
  ([CRT notes](mister-crt.md)).

# DATE & TIME and MAC ADDRESS (`date_time.rs`)

* TIME ZONE: a region, then a city, applied at once to the dates shown.
* DATE AND TIME with the synchronization state, SYNC CLOCK NOW (one
  exchange with `0.pool.ntp.org`, 5 s at most), NTP SERVERS (kept across
  Linux updates), and with a clock board SAVE TIME TO THE RTC.
* MAC ADDRESS: the current one, the next restart's, and whether it is the
  one every MiSTer shares; USE A RANDOM ADDRESS, ENTER AN ADDRESS.

# UPDATES (`updates.rs`)

The [updater](mister-system-update.md) is described on its own page.
UPDATES & DOWNLOADS in the main menu opens the same rows, at Batocera's
place.

* LINUX VERSION, CHECK FOR UPDATES, START UPDATE, and each database with
  the result of its last check. CHECK FOR UPDATES AUTOMATICALLY is on by
  default; it only checks.
* An update has its own thread and progress card and goes on when the menus
  close; coming back shows it, with CANCEL.
* When Main or its menu core was replaced, the user is asked to restart,
  and RESTART MISTER stays in the menu: no game can start before.
* OPTIONAL DATABASES adds and removes the databases of `downloader.ini`,
  in Update_All's groups; ADD A DATABASE takes the user's own.
* CORE UPDATES lists the installed cores and what changed
  ([core updates](degauss-system-features.md#core-updates)).
* **LINUX UPDATE** (feature `mister-linux-update`) appears when another
  release is available. It shows each safeguard and its state (memory, free
  space, boot disk, verified download, previous system kept, bootloader,
  settings carried over); INSTALL LINUX is there only when all are met,
  and asks once more.

# MISSING BIOS CHECK

In GAME SETTINGS, where Batocera has it: [the BIOS check](mister-bios.md).

# INFORMATION (`info.rs`)

Versions (MiSTerStation, Main_MiSTer, Linux, kernel), CPU, load, memory,
uptime and display, free space of each drive, network and Bluetooth, read
once when the screen opens. Also in the main menu in Kid and Kiosk modes.
CREATE A SUPPORT FILE makes the archive to attach to a bug report
([notes](mister-user-data.md#support-file)).

# SCRIPTS (`scripts.rs`)

MiSTer's scripts (`Scripts/*.sh` on Main's storage: update_all,
downloader...) run from MiSTerStation, as from Main's own Scripts
menu[^main-scripts], and the user comes back to the same row. The backend
is `src/app/mister/system/scripts.rs`.

## What the user sees

1. **Main's warning**, once per opening: NO, YES, or YES, AND DON'T ASK
   AGAIN. The last writes the card's identifier to Main's own
   `config/script_confirm`, so the choice holds in both menus.
2. **The list**, in Main's order: folders first, then the scripts without
   `.sh`; hidden entries left out. `misterstation.sh` is not shown at the
   top: from here it would do nothing.
3. **The script runs at once.** Main's warning is enough; Degauss asks for
   each script[^degauss].
4. **Its terminal** is the one Main shows, on tty2, with Main's console
   size. The keyboard types into it, and pads too through the keys Main
   sends for them, so scripts that use `dialog` work with a pad. Ctrl-C
   stops the script. A failure adds "Script exited with status N". Then
   "Press any key to continue".
5. **MiSTerStation comes back** with the cursor on the script. The file
   caches are dropped, as the script may have changed files.

## Lending the screen

`file_data::run_console_session` frees the UI as for a game, then
`FbOwner::release_for_console`:

1. gives tty1 back in text mode first: the kernel ignores a change of
   terminal while the current one is in graphics mode[^linux-vt];
2. sets the framebuffer to the console size Main chose, and keeps it
   shown, so that Main leaves the input devices free.

`scripts::run` then writes a wrapper in `/tmp/misterstation/script`,
switches to tty2 and waits at most 2 s for the switch (without
`VT_WAITACTIVE`, which can wait forever). It starts `agetty` with Main's
command line, through `setsid`, and sleeps in one `poll` until something
happens:

* **the script ends**: the screen is taken again;
* **F9 on a keyboard** makes Main switch to tty1. tty2 is brought back
  300 ms later, once Main has finished its own switch. F12 opens the OSD
  while the script goes on unseen; F9 shows it again;
* **a core is loaded**, by the script or from the OSD: MiSTerStation waits
  for the menu core, as after a game. A script still running then
  continues unseen, a message says so, and no other script can start;
* **`SIGTERM`** (`misterstation.sh --stop`): MiSTerStation quits.

A script session holds the updater's lock, so a script and an update never
run together. An update also refuses to start while update_all or
downloader runs.

## Differences from Main

* Main bug fixed: the wrapper quotes the script's path; Main's breaks on a
  space.
* Main bug fixed: Main starts `agetty` without a session of its own, so
  its scripts have no controlling terminal and Ctrl-C reaches nothing.
  `setsid` gives them one, and keeps their signals away from
  MiSTerStation. `SIGINT` and `SIGQUIT` are also set back to their
  defaults, because MiSTerStation, started in the background, has them
  ignored.
* A script without its `x` bit runs with Bash, and
  `LAUNCH_ORIGIN_ID=misterstation` is set, as Degauss does.
* The list cannot go above the Scripts folder, and archives are not shown
  as folders.
* Without `fb_terminal`, Main runs scripts in its OSD; MiSTerStation needs
  `fb_terminal` to be shown at all, so this has no equivalent.
* With `fb_terminal=2` (640x240 on a CRT), Main stretches the console to
  the whole output; here it is centred at a whole multiple of its size.

# Differences from Batocera

* **NETWORK STATUS** replaces INTERNET STATUS: Batocera pings a server each
  time the menu opens; here the status is read from the addresses and the
  route, and nothing goes on the network.
* **Wi-Fi networks** are `wpa_supplicant`'s own, not three slots in a
  settings file, and the list updates live[^b-wifi].
* **Static IP, DNS** and KEEP / REVERT do not exist in Batocera, nor do NTP
  SERVERS, PER-CORE MAPPINGS, PAIRING AGENT and UNMOUNT ALL.
* **Bluetooth** has one live screen for searching and pairing, and asks the
  user; Batocera's agent accepts everything.
* **DEFINE BUTTONS** configures the pad selected; Batocera's CONTROLLER
  MAPPING detects it[^b-pads].

From Main: its storage switch reloads its menu core at once[^main-menu];
here the menu offers a restart, which also renews what MiSTerStation knows
of Main's folders.

# Cost

| State | Threads | What it reads |
|---|---|---|
| no system screen open | 0 | nothing |
| NETWORK SETTINGS, BLUETOOTH | one worker, asleep in `poll` | the backends' ([network](mister-system-network.md), [Bluetooth](mister-system-bluetooth.md)) |
| STORAGE | one worker, asleep in `poll` | the mount table and each drive's free space when a mount changes |
| the other screens | the shared worker, while it reads | their files, once |
| CONTROLLERS | the shared worker, while it reads | `es_input.cfg`, the input devices, two folder listings, `MiSTer.ini` (20 KB) |
| a mount, a check, an update | one thread until it ends | |
| a script running | none; the UI thread sleeps on three descriptors | |

No screen polls on a timer. A posted state rebuilds the visible rows, 1 to
3 ms on the DE10-Nano for 15 rows (estimated). Nothing stays in memory
after a screen closes, except the result of the last update check.

[^main-menu]: Main_MiSTer menu.cpp (System Settings storage entries)
[^main-cfg]: Main_MiSTer cfg.cpp (cfg_parse, ini_parse, cfg_get_name, cfg_error)
[^b-menu]: Batocera GuiMenu.cpp (openNetworkSettings, openWifiNetworks, getCountryCodes)
[^b-wifi]: Batocera GuiWifi.cpp
[^b-bt]: Batocera GuiBluetoothDevices.cpp, GuiBluetoothDeviceOptions.cpp, GuiBluetoothPair.cpp
[^b-pads]: Batocera GuiControllersSettings.cpp
[^tzdata]: IANA time zone database iso3166.tab (public domain)
[^main-scripts]: Main_MiSTer menu.cpp at ac2e102 (MENU_SYSTEM_SUB_SCRIPTS, MENU_SCRIPTS_PRE, MENU_SCRIPTS_FB, MENU_SCRIPTS_FB2), file_io.cpp (ScanDirectory, DirentComp, get_display_name, FileSaveConfig), video.cpp (video_chvt, video_fb_enable, video_cmd), input.cpp (pad keys while the framebuffer is shown)
[^degauss]: Degauss README, Running MiSTer scripts (PolyForm Noncommercial: behaviour only)
[^linux-vt]: Linux vt_ioctl.c (change_console ignores switches in KD_GRAPHICS) and vt.c (redraw_screen notifies tty0/active)
