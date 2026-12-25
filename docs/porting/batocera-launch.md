---
type: Porting Notes
title: "Batocera file data and launch: languages, game lists, local art, emulators and cores, launch placeholders, startup game"
description: "How a game is launched and what MiSTerStation takes from Batocera around it: emulators and cores, the command's placeholders and their quoting, netplay, the startup game, languages, local art and the displayed list."
tags: [batocera, file-data, launch, emulators, cores, netplay, shell, mister, mgl, startup-game, local-art, languages, themes]
status: draft
sources:
  - { id: theme, resource: /porting/batocera-theme.md, title: "Batocera theme dialect" }
  - { id: batocera-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp" }
  - { id: batocera-langparser, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/LangParser.cpp, title: "Batocera LangParser.cpp" }
  - { id: batocera-systemdata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: "Batocera SystemData.cpp" }
  - { id: batocera-input, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/InputManager.cpp, title: "Batocera InputManager.cpp" }
  - { id: batocera-main, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp, title: "Batocera main.cpp" }
  - { id: b43-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/FileData.cpp, title: "Batocera 43.1 FileData.cpp (getlaunchCommand)" }
  - { id: options, resource: /porting/batocera-options.md, title: "Batocera options engine" }
  - { id: retroarch, resource: https://github.com/libretro/RetroArch/blob/v1.19.1/retroarch.c, title: "RetroArch 1.19.1 retroarch.c (command line options: --host, --connect, --port, --mitm-session, --nick)" }
  - { id: es-filedata, resource: https://github.com/RetroPie/EmulationStation/blob/3ab8be6c59258bb6f58aabe99ff7f8dc3c5721c7/es-app/src/FileData.cpp, title: "EmulationStation FileData.cpp" }
---

# Batocera file data and launch

What MiSTerStation adds to ES's `FileData` and to the launch of a game,
re-implemented from Batocera's behavior[^batocera-filedata] and on by
default. ES's files stay compatible, and an ES configuration that uses none
of it launches as in ES.

| Subject | Rust |
|---|---|
| Languages and regions | `app::lang_parser`, `FileData::detect_language_and_region` |
| Emulator and core of a game | `FileData::{get_emulator, get_core}`, `system_data::{EmulatorData, CoreData}` |
| Launch command | `file_data/command_text.rs` (`expand_command`), `file_data/shell_lexer.rs`, `FileData::launch_command` |
| Netplay | `file_data::netplay` |
| Controllers handed to the emulator | `file_data::controllers` |
| Launch and what follows it | `FileData::launch_game` |
| MiSTer cores | `mister::launcher`, `FileData::mister_choice` |
| Startup game | `FileData::set_startup_game`, `es_main::startup_game` |
| Local art | `FileData::get_thumbnail_path` and the other getters |
| Displayed list | `FileData::get_children_list_to_display`, `file_data::DisplayOptions` |
| Deletion | `FileData::delete_game_files` |

# Languages and regions (`app::lang_parser`)

* Every `(...)`, `[...]` and `_..._` group of the lower-cased file name is
  split into words, each looked up in Batocera's table[^batocera-langparser]:
  `usa` gives `en` / `us`, `europe` the region `eu`, `fr` gives `fr` / `eu`. A
  country's full tag wins over a language's region; between two of them, the
  one of the system's language wins. `T-` clears the languages found before
  (a translation), `T+` is ignored. Arcade and Neo Geo sets use their MAME
  name when it has a `(`.
* Without a tag, Japanese systems (PC-88, PC Engine CD, WonderSwan...) are
  `jp`, arcade is `us` / `en` (`jp` for a `...j.zip` set), Thomson `eu` /
  `fr`, and any other game has the language `en`.
* Deliberate difference: what is found stays in memory and the gamelist is not
  marked changed, where Batocera rewrites every gamelist at load. REDETECT ALL
  GAMES' LANG/REGION does write it.
* Batocera bugs fixed: the order of the languages was unspecified; a system
  named `pc` or `sg` was taken for a Japanese one, because the name was
  searched inside the list's text.
* Cost: a few string scans per name, only when a feature first needs a game's
  languages.

# Emulators and cores

* A game's choice (`<system>["<file>"].emulator` and `.core` in
  `core::system_conf`) comes first, then the system's, then the core marked
  `default="true"` in `<emulators>`[^batocera-systemdata]. A choice the system
  does not offer is ignored.
* The command is the core's `command`, else the emulator's, else the system's
  `<command>`. Without `<emulators>`, as in every ES file, that is ES's.
* The launch warns when the game's extension is in the emulator's or core's
  `incompatible_extensions`.
* Batocera bug fixed: a game with its own emulator and no core took the
  system's core even when that emulator lacks it. It takes the emulator's
  default core.

# The launch command

`launch_command()` expands the command in one pass:

| Placeholder | Value |
|---|---|
| `%ROM%` | the path, with ES's `getEscapedPath`[^es-filedata]: a `\` before each of `\ ' " ! $ ^ & * ( ) { } [ ] ? ; < >` |
| `%BASENAME%`, `%ROM_RAW%` | the stem, the path, raw: outside quotes they split at their blanks (ES quirk) |
| `%SYSTEM%`, `%EMULATOR%`, `%CORE%`, `%HOME%` | the configuration's text, raw |
| `%GAMENAME%`, `%SYSTEMNAME%` | the name, between double quotes when it has a space (Batocera's `formatCommandLineArgument`) |
| `%GAMEINFOXML%` | the path of `/tmp/game.xml`, the game as a one-entry gamelist; nothing when the game has only its default name |
| `%CONTROLLERSCONFIG%` | per player, `-p<n>index`, `guid`, `name`, `devicepath`, `nbbuttons`, `nbhats` and `nbaxes`[^batocera-input], with the mappings in `/tmp/es_input_players.cfg`. Batocera 43's launcher opens each pad by its `devicepath` |
| `%NETPLAY%` | the netplay arguments, nothing without netplay |
| `%STATE_SLOT%`, `%STATE_FILE%`, `%AUTOSAVE%`, `%STATE_ARGS%` | the save state's arguments ([save states notes](batocera-save-states-viewers.md)) |
| `%OPTION:<key>%` | the game's value of an option (game, system, then `global.`), in single quotes unless plain[^options] |
| `%RETROARCHCONFIG%` | the path of a RetroArch config file holding the game's `retroarch.` options[^options] |

An unknown `%NAME%` and a lone `%` are kept. ES bug fixed: ES replaced its
placeholders one after the other, so a ROM called `%BASENAME%.nes` was
expanded again.

A file is written only when its placeholder is in the command. Batocera bug
fixed: the two files in `/tmp` were written through a symbolic link planted
there by another user of the machine; they are now replaced, never followed.

Arguments added at the end of the command, in Batocera's
order[^b43-filedata]:

* `-monitor N` for a Batocera command (` -system `) when `--monitor N` was
  given;
* on a Batocera installation, `-state_slot`, `-state_file` and `-autosave`,
  unless the template places them;
* in plain ES mode with netplay on, the netplay arguments of a RetroArch
  command.

Nothing else is added: elsewhere an ES command changes only through its own
placeholders.

## Names that would break the command

The command goes to a shell, and a file name can hold anything. ES's text
leaves gaps: `;` or `$( )` in a raw `%BASENAME%` runs as code, and `|` is
missing from its escaping. The rule is:

* **The command is ES's text** (Batocera's for its placeholders), byte for
  byte, whenever that text is safe where the template puts it. This is the
  case of every ordinary name with the usual templates of RetroPie, Batocera
  and MiSTer.
* **A value that would run code, or not stay one value, is repaired** with
  ES's own means, a backslash before the character. In double quotes and
  single quotes that backslash stays, and the last reading removes it, so the
  character arrives as text through any nesting of shells.
* **The game is refused when no backslash can carry its value there**, with
  the reason in the log. The template itself is never refused.

The command run is the command logged. A repair and a refusal are logged too.

### How it is checked

`shell_lexer.rs` reads the template alone and finds, for each placeholder,
the quotes the shell is in there, and whether its word is read again as a
script: by a shell the template names (`sh -c`, `su -c`, `busybox sh -c`,
behind `sudo`, `env`, `nice`, `timeout`, `xargs`...), by `eval` or `trap`, by
backquotes. It follows four readings and refuses beyond.
`command_text::check` then reads the value through these levels as dash, bash
and busybox do: every byte must stay text at each level.

Inside the template's quotes, `%ROM%`, `%GAMEINFOXML%` and `%STATE_FILE%` are
also assumed to be read once more by a program that the template does not show
to be a shell (`ssh host "emu %ROM%"`). ES's escaping holds there, which is
why such templates work with ES. Values ES writes raw are not assumed read
again: a program called directly must get exactly ES's argument in
`"%ROM_RAW%"`, as ES's README recommends.

### What is repaired

| Value | What ES or Batocera leaves | Repair |
|---|---|---|
| `%ROM%`, `%GAMEINFOXML%`, `%STATE_FILE%` | `\|`, a tab, a backquote | a backslash before it |
| `%BASENAME%`, `%ROM_RAW%` outside quotes, or in an inner script | everything | a backslash before every special character but the blanks, which still split it |
| the same inside the template's quotes | `$( )`, `$NAME`, a backquote, `"` in double quotes | a backslash before those only: `"%ROM_RAW%"` gives `Sonic & Knuckles` as ES does |
| `%GAMENAME%`, `%SYSTEMNAME%`, pad names, netplay values | `$( )` and backquotes in its quotes; its quotes inside the template's (`"%GAMENAME%"` split the name) | a backslash before those characters |
| `%OPTION:<key>%`, `%RETROARCHCONFIG%` | their quotes inside the template's | the value without them, or a backslash |

### What is refused

* A line break outside quotes, `'` inside single quotes (`'%ROM%'`), and `$`,
  a backquote, `"` or `\` that one reading in double quotes turns raw before
  another (`sh -c "emu %ROM%"` with a game called `Wall$treet`: ES passed
  `Wall` followed by the value of `$treet`).
* A value that is more than letters, digits, spaces and `. _ - + , / @ :`
  where the shell evaluates it: arithmetic, `${X@P}`, `declare -i`, the format
  of `printf`, `alias`, `>&%X%`, the output of a `$( )` read again as a script.
  `$(dirname %ROM%)` is accepted, only the folder's name being held to those
  characters.
* A value other than a path at the place of a command (`%GAMENAME% x`).
* What the reading does not model, or what the shells read differently
  (`$'...'`, nested backquotes, extended globs).

On 114,404 names of No-Intro, Redump, MAME and TOSEC with 51 templates, 85 %
of the commands are ES's byte for byte, 14 % are repaired and 0.4 % refused.
The refused names hold a `'` where the template uses single quotes, or a `$`
that an inner shell expands: ES's own command fails for them. The usual
templates give ES's text for all of these names.

### What stays the template's business

As with ES, nothing protects a value that the template itself gives to
another interpreter: a raw value or one outside quotes sent through `ssh`, a
shell fed on its standard input, `eval "$1"` on a positional parameter, a
variable exported to an inner shell, `awk`, `perl -e` or `python -c`. A raw
value split at its blanks can also add arguments to the program.

Cost: one pass over the template and a few dozen passes over each value,
once per launch.

# Netplay in plain ES mode

Batocera's netplay also works outside Batocera, on RetroPie or any Linux
desktop, for the games whose command starts RetroArch, and never on a MiSTer.
The lobby and the menus are those of the [installation
notes](batocera-installation.md#netplay).

* **Off by default** (ENABLE NETPLAY, `global.netplay`); while it is off
  nothing changes. NETPLAY SETTINGS is in GAME SETTINGS when a system's command
  takes netplay. `7zr` is not required, unlike in Batocera.
* **Which commands** (`netplay::command_takes_netplay`): one that holds
  `%NETPLAY%`, or one that starts RetroArch and is a single command (no `;`,
  `|`, `&` or `$( )`). RetroArch is recognized by a word of the template whose
  file name is `retroarch`, `retroarch.exe`, a `retroarch*.appimage` or
  `org.libretro.retroarch`. RetroPie's `runcommand.sh` does not pass arguments
  on and has a netplay menu of its own, so its commands get none.
* **In `es_systems.cfg`**, a plain `retroarch ... %ROM%` needs nothing. A
  command running RetroArch through a script or a pipe needs the placeholder
  where RetroArch's arguments go: `retroarch -L core.so %NETPLAY% %ROM%`.
* **Arguments** (those of Batocera's Windows
  build[^b43-filedata][^retroarch]): `--host --port <port> --nick <nickname>`,
  or `--connect <ip> --port <port> --nick <nickname>`. RetroArch has no option
  to watch or to give a password: its own settings decide. Another program
  that places `%NETPLAY%` gets the arguments of `emulatorlauncher`
  (`-netplaymode host`...).
* **Nickname**: when empty, it becomes `MISTERSTATION Player` at the first
  netplay launch.
* **The rooms are not trusted**: their address, port and relay session come
  over plain HTTP or from any host of the network, and Batocera puts them into
  the command, where a room could add arguments to RetroArch. A room is listed
  only when its address is an IP address or a host name, its port a valid one
  and its session of RetroArch's form; the launch checks them again.
* **The password is masked in the log** (`***`).
* Batocera bugs fixed: the nickname went unquoted, so RetroArch took its second
  word for the game; an empty port made it read `--nick` as the port; joining
  through a relay lost the relay's session (`--mitm-session`).
* Cost: one scan of the command's bytes for a command that does not name
  RetroArch.

# Launching (`launch_game`)

1. The command is built before the UI is released; an empty one launches
   nothing.
2. Audio, volume, input and window are released as in ES, and the screen too
   on a MiSTer.
3. `game-start`, the run, `game-end`, then the UI comes back.
4. `playcount` and `lastplayed` change only when the game exited with code 0,
   where ES counts every launch. A session of 10 seconds or more is added to
   `gametime`.
5. An exit code from 200 to 300 shows "AN ERROR OCCURRED:" with Batocera's
   message (200 the emulator exited unexpectedly, 201 bad arguments, 202
   invalid configuration, 203 unknown emulator, 204 emulator missing, 205 core
   missing; 250 and 299 the text of `/tmp/launch_error.log`).

The exit code is the program's, or 128 plus the signal that ended it, where ES
logs the raw status of `system()`. On a MiSTer a started core is 0, a missing
one 205, another failure 1, and the play time lasts until the return to the
menu core.

# MiSTer core and options

* A game's core and its `mister.` options go into the MGL
  (`mister::launcher::plan_with`): the core replaces `<rbf>`, the options are
  merged. There is no command and no RetroArch option. Games loaded directly
  (`.mra`, `.mgl`, `.rbf`) are not changed.
* Without such a choice, the build chosen in CORE VERSION is used
  ([MiSTer core builds](mister-core-variants.md)). Each reference is pinned to
  the core's own file, so that Main_MiSTer does not pick a core with a longer
  name.
* `MiSTer.ini` is not touched. Cost: a listing of the core's folder per launch,
  kept while it does not change.

# Startup game

* LAUNCH THIS GAME AT STARTUP stores `global.bootgame.path` and
  `global.bootgame.cmd`: the command with `%CONTROLLERSCONFIG%` left in it, or
  on a MiSTer the game's `.mra` or an MGL kept as
  `~/.emulationstation/bootgame.mgl`. No save state is stored, since the same
  slot would be written over at every boot.
* At boot, before the display is created[^batocera-main], the command runs if
  the game still exists, then MiSTerStation starts. On a MiSTer the core is
  loaded first and the UI starts when the user is back on the menu core.
  `--no-startup-game` skips it. Main_MiSTer's `bootcore=` runs before it when
  both are set.
* No pad is open that early, so `%CONTROLLERSCONFIG%` lists no player.
  Batocera opens its pads first.

# Extended local art

With `LocalArt` (off by default, as in ES), under `images/` and `videos/`:

| Media | Looked up |
|---|---|
| thumbnail | `<name>-thumb.png/.jpg`, the image, `<name>-image.*`, `<name>.*` |
| image | `<name>-image.*`, `<name>.*` |
| video | `images/<name>-video.mp4`, `videos/<name>-video.mp4`, `videos/<name>.mp4` |
| marquee | `<name>-marquee.*` |

* A path found is kept in the metadata, and then in the gamelist: up to 6
  `stat`s, once per game.
* A `.png` game, or a PICO-8 cart that is a PNG, is its own image.
* ES quirk kept: `<name>-image.*` is looked up even without `LocalArt`.

# The displayed list

`get_children_list_to_display()` applies, in this order:

* **Hidden games** are left out unless `ShowHiddenFiles`, and always in kiosk
  mode. Every setting of this list also exists per system (`<system>.<name>`).
* **Hidden extensions** (`<system>.HiddenExt`) are left out.
* **`FolderViewMode`**: `never` (Batocera's default) lists the games of all
  sub-folders, `having multiple games` replaces a folder by its only game,
  `always` is ES's.
* **`FavoritesFirst`**, then **`ShowFoldersFirst`** (on by default), which keep
  the sort inside each group. A text search orders the list by relevance
  instead.

The game counts follow the same rules, where ES counts hidden games its lists
do not show. The tree itself keeps ES's order. Difference: a descending
flattened list is sorted by ES's algorithm, as Batocera's comparison for it is
not a valid order.

Cost: one pointer per entry each time a view is filled, plus with `never` a
listing and a sort of the system's games (a few milliseconds for thousands of
games). With `always` and nothing hidden, the list is ES's own.

`ShowFilenames` shows the file names in place of the games' names.

# Multi-file and directory games

* Deleting a game removes the files its `.cue`, `.gdi`, `.ccd` or `.m3u` names,
  or the whole folder of a directory game. Media shared with another game are
  kept, as in ES; Batocera does not check.
* Batocera bug fixed: a `.m3u` or `.cue` could name a file anywhere on the disk.
  Only regular files whose real folder is inside one of the system's folders are
  removed, and never MiSTer's own.

# Theme environment

`es_main::install_theme_environment` gives the themes[^theme] the architecture
(`mister`, else Batocera's `batocera.arch`, else the Raspberry Pi's model, else
the build's) and the sizes of the render and of the output. On a MiSTer the
output is the video mode, so `tinyScreen` is true for a 15 kHz screen and false
at 720p, whatever the size of the UI's surface.

[^batocera-filedata]: Batocera FileData.cpp
[^batocera-langparser]: Batocera LangParser.cpp
[^batocera-systemdata]: Batocera SystemData.cpp
[^es-filedata]: EmulationStation FileData.cpp
[^batocera-input]: Batocera InputManager.cpp
[^options]: Batocera options engine
[^b43-filedata]: Batocera 43.1 FileData.cpp (getlaunchCommand)
[^retroarch]: RetroArch 1.19.1 retroarch.c (command line options: --host, --connect, --port, --mitm-session, --nick)
[^batocera-main]: Batocera main.cpp
[^theme]: Batocera theme dialect
