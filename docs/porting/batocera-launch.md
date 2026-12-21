---
type: Porting Notes
title: "Batocera file data and launch: languages, game lists, local art, emulators and cores, launch placeholders, startup game"
description: "How MiSTerStation adds Batocera's per-game data and launch features to FileData (languages and regions, folder modes, hidden and favorite games on top, file names, extended local art, emulators and cores, command placeholders and RetroArch options, play time, exit codes, multi-file deletion, startup game) and the theme environment wiring, with their costs and how each stays free when unused."
tags: [batocera, file-data, launch, emulators, cores, mister, mgl, startup-game, local-art, languages, themes]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-12-21T08:15:54Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (D8, D9, D10, D12, E1, E6-E13, F4, F5, F13, G-3, V5, V6)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: theme, resource: /porting/batocera-theme.md, title: "Batocera theme dialect" }
  - { id: batocera-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp" }
  - { id: batocera-langparser, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/LangParser.cpp, title: "Batocera LangParser.cpp" }
  - { id: batocera-systemdata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: "Batocera SystemData.cpp" }
  - { id: batocera-input, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/InputManager.cpp, title: "Batocera InputManager.cpp" }
  - { id: batocera-main, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp, title: "Batocera main.cpp" }
  - { id: b43-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/2c29a330e487210a7d51ad2650bb7b280ea44c86/es-app/src/FileData.cpp, title: "Batocera 43.1 FileData.cpp (getlaunchCommand)" }
  - { id: options, resource: /porting/batocera-options.md, title: "Batocera options engine" }
  - { id: retroarch, resource: https://github.com/libretro/RetroArch/blob/v1.19.1/retroarch.c, title: "RetroArch 1.19.1 retroarch.c (command line options: --host, --connect, --port, --mitm-session, --nick)" }
  - { id: es-filedata, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileData.cpp, title: "EmulationStation FileData.cpp" }
  - { id: upstream, resource: /research/batocera/upstream-2026-12.md, title: "Batocera upstream review, December 2026" }
---

# Batocera file data and launch

Wave 1 of the Batocera features[^features], "file data and launch":
re-implemented from Batocera's behavior[^batocera-filedata], with
Batocera's behavior as the default and no switch back to ES's[^decisions].
ES's files (`es_systems.cfg`, `gamelist.xml`, `es_settings.cfg`) stay
compatible.

| Item | Rust |
|---|---|
| D8 languages and regions from file names | `app::lang_parser` (new), `FileData::{detect_language_and_region, redetect_language_and_region}` |
| D9 per-game emulator and core | `FileData::{get_emulator, get_core, set_emulator, set_core, get_configuration_name, get_current_game_setting}` |
| D10 play time | `FileData::add_game_time`, called by `launch_game` |
| D12 extended local art | `FileData::{get_thumbnail_path, get_image_path, get_video_path, get_marquee_path}` |
| E1 several emulators and cores per system | the system model's (`system_data::{EmulatorData, CoreData}`, `SystemData::{get_emulators, get_emulator, get_core, get_default_core, get_launch_command}`), used by `FileData` through the private `SystemEmulators` trait; `file_data::is_extension_compatible_in` |
| E6 option delivery | `custom_features::placeholder_value` called by the launch command; `mister::launcher::GameChoice` on MiSTer |
| E7 launch placeholders | `file_data::{expand_command, PlaceholderValue}` (`file_data/command_text.rs`), `file_data/shell_lexer.rs`, `FileData::launch_command` |
| E8 launch error popup | `FileData::launch_game`, `get_message_from_exit_code` |
| E9 statistics only after a clean exit | `FileData::launch_game` |
| E10 launch a game at startup | `FileData::{set_startup_game, is_startup_game}`, `file_data::clear_startup_game`, `es_main::{startup_game, launch_startup_game}`, `mister::launcher::{prepare_startup, launch_startup_game}` |
| E11 around a launch | `FileData::launch_game` (see below) |
| E12 controllers handed to emulators | `file_data::controllers` |
| E13 launch splash | `FileData::show_launch_splash` |
| F4 favorites on top, F5 folders first, F13 hidden games, V6 folder modes | `FileData::get_children_list_to_display`, `file_data::DisplayOptions` |
| V5 file names instead of names | `FileData::get_name` |
| G-3 multi-file and directory games deleted whole | `FileData::{has_content_files, get_content_files, delete_game_files}` |
| MiSTer core and options | `mister::launcher::{GameChoice, plan_with, Launcher::prepare_with, Launcher::launch_with}`, `FileData::mister_choice` |
| Theme environment | `es_main::{install_theme_environment, theme_arch_of}`, `ScreenOwner::output_size` |

# D8: languages and regions (`app::lang_parser`)

* `LangInfo::parse(rom, system)`: every `(...)`, `[...]` and `_..._` group
  of the lower-cased file name is split on `_`, `,` and spaces, each word
  looked up in Batocera's table (`usa` gives `en` / `us`, `europe` gives
  the region `eu`, `fr` gives `fr` / `eu`, `j` gives `jp` / `jp`...)[^batocera-langparser].
  A hard region (`usa`, `europe`, `japan`, `brazil`, `korea` and their
  short forms) replaces a soft one; between two hard regions the one of
  the system language (`Language`, `fr_FR`) wins. `T-` clears the
  languages found before (a translation replacing the original), `T+` is
  ignored.
* Arcade and Neo Geo sets use their MAME name when it has a `(`.
* Defaults when nothing is tagged: Japanese systems (`pc88`, `pc98`,
  `pcenginecd`, `pcfx`, `satellaview`, `sg1000`, `sufami`, `wswan`,
  `wswanc`, `x68000`) `jp`; arcade `us` / `en` (`jp` for a `...j.zip`
  set); `thomson` `eu` / `fr`; any other game the language `en`.
* `get_flag(lang, region)`: Batocera's flag choice for a game, for the
  flag display of the views.
* `FileData::detect_language_and_region(overwrite)`: sets `lang` and
  `region` of a game (not of a folder or a collection entry) unless one is
  set. **Lean**: the values stay in memory and the gamelist is not marked
  changed (Batocera rewrote every gamelist at load); REDETECT ALL GAMES'
  LANG/REGION (D21) uses `redetect_language_and_region()`, which
  overwrites and marks the metadata changed
  (`gamelist::redetect_languages_and_regions(&system, |g| g.redetect_language_and_region())`).
* Deviations: the languages keep the order they were found in (Batocera's
  `unordered_set` gave an unspecified order); the Japanese defaults
  compare system names exactly (Batocera searched the name inside the
  `|`-joined list, so `pc`, `sg`, `pcengine` or an empty name matched).
* Cost: a few string scans per name, when a feature first needs a game's
  languages (filters, flags, collections). Off: never computed.

# D9 and E1: emulators and cores

* The system model (`system_data.rs`) parses `<emulators>` and resolves
  the system's choice (`<system>.emulator` / `<system>.core`, else the
  `default="true"` core's emulator and core)[^batocera-systemdata];
  `FileData` adds the game's choice on top. Without emulators (every ES
  file) everything resolves to `""` and the system's `<command>` is used:
  ES.
* Game level: `<system>["<file>"].emulator` and `.core` in the system
  configuration store (`core::system_conf`, kept in `es_settings.cfg`),
  `""` or `auto` removing the choice. A choice the system does not offer
  is ignored.
* Batocera bug fixed: a game with its own emulator and no core took the
  system's core even when that emulator lacks it; it now takes the
  emulator's default core.
* The command is `SystemData::get_launch_command(emulator, core)`: the
  core's `command`, else the emulator's, else the system's `<command>`.
* `is_extension_compatible()`: the game's extension is not in its
  emulator's or core's `incompatible_extensions` (for the launch warning,
  E3).
* Cost: a few map lookups per launch or menu. Off: none.

# E7, E6, E12: launch command

`launch_command()` expands the command of the game's emulator and core in
one pass (`expand_command`, `file_data/command_text.rs`), with ES's and
Batocera's own text for each value:

| Placeholder | ES's / Batocera's text | The value |
|---|---|---|
| `%ROM%` | ES's `getEscapedPath`[^es-filedata]: a `\` before each of `\ ' " ! $ ^ & * ( ) { } [ ] ? ; < >` | the path, one argument |
| `%BASENAME%`, `%ROM_RAW%` | raw (ES) | the stem, the path: split at its blanks outside quotes (ES quirk), one argument inside them |
| `%SYSTEM%`, `%EMULATOR%`, `%CORE%`, `%HOME%` | raw: the configuration's text | (written as is) |
| `%GAMENAME%`, `%SYSTEMNAME%` | Batocera's `formatCommandLineArgument`: `"` written `\"`, the whole between double quotes when it has a space[^batocera-filedata] | the name, one argument |
| `%GAMEINFOXML%` | `getEscapedPath` of `/tmp/game.xml` (the game as a one-entry gamelist with absolute paths), nothing when the game has only its default name | the path, one argument |
| `%CONTROLLERSCONFIG%` | Batocera's: `-p<n>index <i> -p<n>guid <g> -p<n>name "<name>" -p<n>devicepath <path> -p<n>nbbuttons <b> -p<n>nbhats <h> -p<n>nbaxes <a> ` per player[^batocera-input], mappings in `/tmp/es_input_players.cfg`; `-p<n>devicepath` (the pad's `/dev/input/eventN`, left out for a pad known only by its `index@guid` key) is Batocera 43's: its launcher opens each pad by it and fails without it (seen on a Batocera 43 cabinet) | the arguments |
| `%NETPLAY%` | Batocera's arguments on a Batocera installation (R3), the lobby's values as is; in plain ES mode with netplay on, RetroArch's for a RetroArch command (Batocera's Windows text, below) and Batocera's for another program; nothing elsewhere (a MiSTer, netplay off) | the arguments |
| `%STATE_SLOT%`, `%STATE_FILE%`, `%AUTOSAVE%`, `%STATE_ARGS%` | Batocera's save-state arguments (K3): `-state_slot <n> -state_file "<path>"`; `%STATE_FILE%` escaped as `%ROM%` | one argument each; the arguments |
| `%OPTION:<key>%` | the options engine's: the game's value of an option (game, system, `global.`) in single quotes unless plain | the value, one argument (none when unset) |
| `%RETROARCHCONFIG%` | the options engine's: a RetroArch config file of the game's `retroarch.` options, its path quoted as above | the path, one argument |

* ES bug fixed: ES replaced its placeholders one after the other, so a
  value holding a placeholder name (a ROM called `%BASENAME%.nes`) was
  expanded again. Unknown `%NAME%` and lone `%` are kept.

## SEC-7: ES's text everywhere

The owner's rule (2026-11-20, after eight reviews): the command is
always ES's text (Batocera's for its placeholders). A value is repaired
only with ES's own escaping, a backslash before a character, and only
where that backslash holds at any depth and through any program that
reads the text again with a shell, whatever the program: its safety
never depends on recognizing it. A game is refused only where no
backslash can carry its value; the template itself is never refused.

**The guarantee.** The command run is the command logged (`\t<command>`,
ES's log line) and the command stored for the startup game. It is ES's
(or Batocera's) text byte for byte, but for a value whose text would run
code or not stay one value there: that value gets ES's backslash before
the characters its text leaves as syntax (`Launch of "<path>": %<KEY>%
given ES's backslashes where its text would not hold`, logged), or the
game is refused (`Launch of "<path>" refused: its %<KEY>% value cannot
stand where the command template puts it (<reason>): <template>`). For
the shipped templates and every ordinary name the command is ES's; the
differential test against the reference ES checks that every other
command is an ES failure (below).

**Where a value stands** (`file_data/shell_lexer.rs`, the template read
alone, never a value). Each placeholder occurrence gets its *levels*: the
quotes the shell is in there (none, `"..."`, `'...'`, the first reading
of backquotes, a comment, a here-document's body), then, when its word is
read again as a script, where it stands in that script, and so on (4
readings at most: a value a shell the template names would read a fifth
time, in a `-c` script, `eval`'s arguments or its quotes, refuses the
game: the reading fails closed):

* by a shell the template names: `sh`, `bash`, `dash`, `ash`, `hush`,
  `zsh`, `ksh`, `mksh` with `-c` (option clusters `-lc`; the options and
  their arguments before it, `-o NAME`, `+o NAME`, `-O NAME`, `+O NAME`,
  `-eo NAME`, `--rcfile FILE`, `--init-file FILE`, bash's, dash's and
  busybox's only options taking one; the options, `-o NAME`, `--` and
  redirections after `-c`: `bash -c -- "..."`, `sh -c 2>/dev/null
  "..."`), `--command=`, `su` / `runuser` / `script` (a user name or a
  file before `-c`), `busybox sh -c`, `$SHELL -c` and `$BASH -c`
  (`"$SHELL"`, `${SHELL:-sh}`), a shell run by a chain of runners (`sudo
  nice ionice sh -c`, `exec env sh -c`, busybox's applets `busybox env`,
  `busybox timeout 5`...: `exec`, `env`, `env -S STRING` (also in a
  cluster, `-iS`, `-vS'sh -c'`: the string split into the program and
  its arguments), `nohup`, `sudo`, `doas`, `pkexec`, `nice`, `ionice`,
  `timeout`, `xargs`, `setsid`, `stdbuf`, `chrt`, `taskset`, `chroot`,
  `flock`, `strace`, `time`, `gamemoderun`, `prime-run`, `xvfb-run`,
  `dbus-run-session`, `unshare`, `fakeroot`, `firejail`, each with its own table of the options taking an argument
  (`sudo -u USER`, `nice -n N`, `exec -a NAME`; `exec -c`, `xargs -t`,
  `sudo -n`, `setsid -c` take none) and its operands before the program
  (`timeout DURATION`, `flock FILE`, `chroot DIR`, `chrt PRIORITY`,
  `taskset MASK`)), `flock FILE -c SCRIPT`, `eval`'s arguments and
  `trap`'s action (but after an option: `trap -- ...`), backquotes. The
  shell must be the command (`bash script.sh -c x` and `busybox unzip -c
  x` are not);
* by a program the template does not show, for ES's escaped text only
  (`%ROM%`, `%GAMEINFOXML%`, `%STATE_FILE%`): inside the template's quotes
  it is assumed read once more as a script, its word's text being it
  (`ssh host "emu %ROM%"`, `tmux new "..."`, `script -c "..."`, any
  `sh -c "$1"` wrapper). ES's text holds there for every character ES
  escapes (its backslashes survive the quotes), which is why the
  re-parsing setups worked with ES; a character ES's list misses (`|`, a
  tab) gets ES's backslash there too, as ES's own characters have it.

  Text ES (or Batocera) writes raw (`%BASENAME%`, `%ROM_RAW%`, a name, an
  option's value) is not assumed read again (owner's decision, ninth
  review): inside the template's quotes a program called directly gets
  exactly ES's argument (ES's README recommends `"%ROM_RAW%"`), and
  `ssh host "emu %BASENAME%"` runs a `;` of the name as ES did. Nor is any
  value outside the template's quotes: ES's backslashes protect one
  reading (`ssh host emu %ROM%` runs a `;` of ES's text, as it did with
  ES). Both are the template's choice.

**The check** (`command_text::check`). The value's text is read through
its levels as dash, bash and busybox read it, each byte tagged as a
character of the value, its style's backslash, its style's quote
(Batocera's `"..."`, the options engine's `'...'`) or Batocera's own text
(the controllers' option names). Every byte of the value must stay text
at every level: an escaped character, a character inside the template's
quotes or inside the value's own quotes (closed by the value), a blank
where the value is split as in ES (`%BASENAME%`, `%ROM_RAW%`, Batocera's
arguments). A fault is any other reading: an operator (`; & | < >`, a
line break), a parenthesis, a quote opening or closing the template's, a
backquote, an expansion (`$(`, `${`, `$[`, or `$NAME` whose value the
next level reads again), a comment (`#` starting a word, a line break in
a comment), a pattern or a brace (`* ? [ {`), a tilde, a value's
backslash escaping the template's next character, a NUL, a blank ending
an assignment (`A=%BASENAME% emu`) or before the template's `#`, a `}`
ending a `${...}`, a line in a here-document equal to its delimiter. At
the last reading by a program the template does not show, a parenthesis
(not opening a command), a quote left open with nothing of the template
after it, the value's own quotes, a pattern and a variable are accepted:
a syntax error or another argument, nothing run, as with ES's text.

**Repairs** (ES's or Batocera's text with ES's backslash added before the
character the check stopped at, then checked again; `// ES bug fixed` /
`Batocera bug fixed` in the code). A backslash before a character other
than `$`, `` ` ``, `"`, `\` and a line break stays in double quotes and in
single quotes, and is removed by the reading outside quotes: through any
nesting of quotes, the character reaches the last reading still escaped,
and is text there. So:

| Value (style) | ES's / Batocera's text leaves | Repair |
|---|---|---|
| `%ROM%`, `%GAMEINFOXML%`, `%STATE_FILE%` (ES's `getEscapedPath`[^es-filedata]) | `\|`, a tab and a backquote are not escaped (the other control characters are text) | `\|`, `\<tab>`; a backquote gets `` \` `` where no double-quoted reading comes before the last one (its backslash is removed in double quotes): bare, in single quotes |
| `%BASENAME%`, `%ROM_RAW%` (raw in ES), outside quotes in the template or in a script a shell it names reads | everything (ES ran `;`, `$( )`, globbed `*`, broke on `(`) | every special character (`\ ' " ! $ ^ & * ( ) { } [ ] ? ; < > \| `` ` `` # ~`) but its blanks, which still split it (ES quirk kept) |
| the same inside the template's quotes | the characters the template's own quotes do not hold: `$( )`, `$NAME`, a backquote, `"`, `\` before them inside double quotes; `'` inside single quotes (refused) | a backslash before those only; everything else ES's raw text, byte for byte (`"%ROM_RAW%"` gives `Sonic & Knuckles`, `#Reload`, `STEINS;GATE` as ES does) |
| `%GAMENAME%`, `%SYSTEMNAME%` (Batocera's `formatCommandLineArgument`[^batocera-filedata]) | inside its quotes, `$( )`, a backquote, `\`; without a space (no quotes) and outside the template's quotes, every special character; its quotes inside the template's quotes (`-gamename "%GAMENAME%"`, which split the name in Batocera, or broke on its `(`) | a backslash before those characters; before its own quotes (`"\"Super Mario\""`: one argument, the quotes kept); a name without a space inside the template's quotes (`"###"`) keeps Batocera's text |
| a pad's name, the save state's path (Batocera's `"..."` as is), the netplay lobby's values (raw) | the same | the same |
| `%OPTION:<key>%`, `%RETROARCHCONFIG%` (the options engine's `'...'`) | inside the template's quotes, what the quotes there do not hold (`$( )` inside double quotes, its own quotes inside single quotes) | ES's backslash before those characters only: inside the options engine's quotes when a later reading the template shows takes them away (`sh -c "emu 'x\$(T)y'"`), else the value without those quotes (`emu "x\$(T)y"`, `emu 'x$(T)y'`): the program gets the value; its own `'` (`'\''`) holds one reading outside quotes, a second one refuses the game (`sh -c emu\ %OPTION:k%`) |

The proof: `repairs_hold_at_every_depth` runs each character in `%ROM%`, `%BASENAME%`
and `%GAMENAME%` through bare, `"..."`, `'...'`, `sh -c "..."`,
`sh -c '...'`, `sh -c "sh -c '...'"`, `sh -c 'sh -c "..."'`,
`sh -c "sh -c \"...\""`, `bash -c -- "..."`, `RS "..."` and `RS '...'`
(`RS`: `sh -c "$1"`, an `ssh`-like wrapper), `RJ "..."` (`sh -c "$*"`),
`sh -c "RS '...'"` and depth 3 (the `RS` / `RJ` ones with `%ROM%` only:
raw text there is the template's choice), in dash, bash and busybox, bare
and in Batocera's wrapper: no canary runs, and a program the template
names directly gets exactly the value, or, inside quotes, ES's text of it
(ES's own backslashes in `%ROM%`) or Batocera's (`\"`); never a
backslash a repair added to raw text.

**Refused**, because no backslash carries the character there:

* a line break (or NUL) read outside quotes: `\<newline>` is a line
  continuation (inside Batocera's quotes, a pad's or game's name's line
  break is text);
* a backquote, `"`, `\` or a `$NAME` that a double-quoted reading turns
  raw before a later reading the template shows (`sh -c "sh -c \"emu
  %ROM%\""` holding `$`; `"%ROM%"` holding a backquote, for the reading
  assumed for ES's escaped text), and ES's `\$` read again outside quotes
  by a shell the template names (`sh -c "emu %ROM%"` with `Wall$treet`:
  ES expanded `$treet`);
* `'` inside single quotes, the template's or a script's
  (`'%ROM%'`, `bash -c 'emu %ROM%'`): `\'` closes them;
* a value in an evaluating construct with a character outside the
  harmless set (below), or naming a command.

Measured on the review's corpus (114 404 ROM names from No-Intro, Redump,
MAME and TOSEC DATs, 51 + 10 templates): the 51 templates give 5 834 604 commands: 4 970 050 ES's byte for byte, 839 276 repaired, 25 278 refused; the second set (the eighth review's 10 ordinary templates: `[[ ]]`, `$EMU`, `declare`, `. ~/.profile`, `printf`, a here-document, `ssh`, `bash -c --`, arithmetic) 1 144 040: 1 143 990 ES's, 27 repaired, 23 refused; the ninth review's 7 (Batocera's current `batocera-launch ...`, `ppsspp ... "%ROM_RAW%"`, `mame -rompath "$(dirname %ROM%)" "%BASENAME%"`, `emu "%GAMENAME%"`, `sh -c "emu \"%ROM_RAW%\""`, MiSTer's `mister`, `emu "%BASENAME%" --sav "$HOME/saves/%BASENAME%.srm"`) 800 828: 706 139 ES's, 94 663 repaired, 26 refused. The tenth review's 15 (`eval "emu %ROM%"`, `eval 'emu %ROM%'`, `trap "emu %ROM%" EXIT`, `eval "emu \"%ROM_RAW%\""`, `eval "emu '%BASENAME%'"`, `eval "emu %GAMENAME%"`, `declare -x` / `typeset` / `local` / `export` / `readonly R=%ROM%`, `declare -x R=%GAMENAME%`, `nice -n 5 ionice -c 3 sh -c`, `flock l -c`, `stdbuf -o L sh -c`) 1 716 060: 1 608 227 ES's, 95 070 repaired, 12 763 refused: the same counts as the same value's `sh -c` forms (the `$` names read again, a `'` in single quotes, `%GAMENAME%`'s quotes inside `eval`'s), and every refusal, each one run with ES's own command, an ES failure. The owner's `dirname` forms (`sh -c "argl $(dirname %ROM%) %ROM%"`, `sh -c "argl \"$(dirname %ROM%)\""`, `sh -c "cd $(dirname %ROM%) && argl %ROM%"`, `bash -c "cd \"$(dirname %ROM%)\" && argl"`, `sh -c "argl $(dirname "%ROM_RAW%")"`, `sh -c "argl `dirname %ROM%`"`, `eval "argl $(dirname %ROM%)"`, `$(dirname -- %ROM%)`) 915 232: 915 148 ES's or repaired (ES's own arguments, or the `$` names ES's text expanded), no name refused for its `dirname`; the 84 refusals are the 21 `$` names (`Wall$treet`, `Inve$t`, `Microgame$!`...): a second `%ROM%` read again by `sh -c` (ES failures), or, in the backquote form, where the backquotes' first reading takes ES's `\$` away (no backslash carries it there; ES's `dirname` got a wrong path giving the same directory). The repairs are a bare `%BASENAME%` / `%ROM_RAW%` (every special character escaped: 93 033 names per such template, ES's text broke on their parentheses), `"%GAMENAME%"` with a space (94 580: Batocera's quotes inside the template's, which split the name or broke on its `(`), the names Batocera's bare `-gamename %GAMENAME%` let run (245), and inside the template's quotes only the names whose `$`, backquote or `"` ES's text expanded or ran (26 per `"%ROM_RAW%"` / `"%BASENAME%"` template, out of the ~1 815 the eighth version changed). The shipped RetroPie, Batocera (old and current) and MiSTer templates are ES's text for every name but the 3 synthetic ones (a backquote, `|`, a tab). The refused set is 6 327 distinct names: 6 302 holding a `'`, refused only where the template puts the value in single quotes (where ES's text left the quote open), 25 holding `$` before a name, a digit or `!` (`Inve$t`, `Wall$treet`, `$100,000`, `1$$MESTA`, `Microgame$!`), refused only where a shell the template names reads ES's text again (`sh -c "...%ROM%"`, `sudo ... sh -c`, `su -c`, `bash -c --`, `sh -c "emu \"%ROM_RAW%\""`), where ES's text expanded it, and the synthetic backquote name inside double quotes. The ninth review's check, run on the final code (every template and kind, all synthetic names and 40 random ones, ES's and Batocera's own command in dash, bash and busybox), finds every repaired or refused command an ES or Batocera failure (a canary ran, or the program did not get the intended arguments), but: a bare `%BASENAME%` / `%ROM_RAW%` whose escaped pattern matched nothing (the same arguments as ES), `%ROM%` with a `|`, a tab or a backquote inside the template's quotes (ES's backslash style, for the reading assumed for its escaped text: synthetic names only), and the 3 synthetic names in templates whose program is not the argument logger (`bash %ROM%`, `cd ... && emu`, `[ -f %ROM% ]`), where ES's text ran `b` or piped.

**Evaluating constructs**, per occurrence: only the placeholders standing
inside the construct, or reaching it through a variable the template
assigned from one (`n=%GAMENAME%`, `for n in %X%`, `read n <<< %X%`,
`printf -v n ... %X%`), are restricted; a construct elsewhere in the
template changes nothing (`[[ -f %ROM% ]]`, `"$EMU" %ROM%`,
`declare -x A=1`, `. "$HOME/.profile"`, `printf '%s\n' %ROM%`,
`eval "$(ssh-agent -s)"`, `trap "rm -f $TMP" EXIT`, a here-document, an
arithmetic `$((1+1))` are ordinary). Such a value keeps ES's text when
made of harmless characters (letters, digits, space, `. _ - + , / @ :`,
non-ASCII), else its game is refused:

* arithmetic: `$(( ))`, `(( ))`, `$[ ]`, `let`, the operands of `[[`'s
  `-eq`... operators, `${X:offset}`, array subscripts, and variables read
  there by name, an assignment to `OPTIND`, `RANDOM`, `SECONDS`... (also
  through `read`), `${!n}`, and bash's `${n@P}` (prompt expansion, which
  runs `$( )`) and other `@` operators, also of an array's element
  (`${n[0]@P}`, `${n[@]@P}`);
* the values `declare`, `local`, `typeset` take with `-i`, `-n`, `-a` or
  `-A` (and `readonly` / `export` with `-a`, `-A`): arithmetic, a name, or
  a quoted `(...)` assigned as an array; without those options only the
  name part is restricted (`declare -x R=%ROM%` is an assignment, followed
  as `R=%ROM%` is); `printf`'s format; `wait`'s arguments; a `test` /
  `[` operand that could be an operator;
* the arguments of `alias`, `fc`, `bind`, `complete`, `compgen`, `trap`'s
  signals, `eval` or `trap` after an option, `watch`'s arguments (joined
  and read by `sh -c`, but with `-x`), `env -S`'s command line (env reads
  its own quotes and `${NAME}` there): read again in ways the reading does
  not follow. `eval`'s arguments and `trap`'s action are followed as `sh
  -c`'s script is (tenth review: a template whose `eval "emu %ROM%"` ES
  ran keeps ES's text), a value at a command's position there is refused,
  and so is a variable the template assigned from a placeholder, whose
  place there is not read;
* a `$( )` or backquotes whose output is pasted into a script a shell the
  template names reads again (`sh -c "emu $(basename %ROM%)"`, `eval
  "$(echo emu %ROM%)"`, ``eval `echo %X%` ``): the second reading, of the
  substitution's output, is not followed (fails closed; ES's text broke
  there on any space or parenthesis the output kept). But for `dirname`
  as the substitution's first command, its first operand being the
  placeholder alone, one argument (`sh -c "cd $(dirname %ROM%) && emu"`,
  `$(dirname -- %ROM%)`, `$(dirname "%ROM_RAW%")`, backquotes): its
  output is the value's directory alone, so only the text before the
  value's last `/` is held to harmless characters (owner's compatibility
  point: nearly every ROM name has parentheses, and ES's text worked
  there). Not once the template defines a function or an alias (`dirname()
  { ... }`, `function dirname`, `alias dirname=...`, also through `eval`,
  or around `command`), or changes how a name is found (`hash`,
  `enable`): `dirname` may not be the program then, the generic rule
  holds. A value that is no path pasted as the command of the script
  read again (`sh -c "$(echo %GAMENAME%) x"`) is refused;
* the target of a duplication (`>&%X%`, `2>&1"%X%"`, `<&%X%`): bash 5.2
  expands the word of `>&word` a second time when it is not a descriptor
  (it becomes `&>word`), so even a single-quoted `'$(cmd)'` runs there
  (found by the review harness grid under bash 5.2.21);
* `PS0`-`PS4`, `ENV`, `BASH_ENV`, `PROMPT_COMMAND` assigned, a `for` over
  them; a name position (`export %X%=`, `read %X%`, `unset`, `printf -v`,
  `wait -p`, `test -v`), where the variables the shells evaluate are
  refused too;
* the places the reading does not model, or where the shells disagree:
  after `\`, `$` or `$NAME`, in a `${...}` name, in `$'...'`, nested
  quotes in a double-quoted `${...}` (bash reads them unquoted), nested
  backquotes, and anything after `$'...'`, `<( )`, an extended glob `@(
  )`, a `#` right after `)`, a `'` in a double-quoted `${...}`, a `"` or
  `\"` in backquotes inside double quotes (dash and bash read them
  differently). Backquotes inside double quotes are read as elsewhere,
  their value's text holding no `"`.

A placeholder that is no path (`%GAMENAME%`, `%BASENAME%`, `%OPTION%`...)
never names a command (`%GAMENAME% x`, `exec %GAMENAME%`, `source
%GAMENAME%`, the first word of an `eval` or `sh -c` script, `n=%X%; $n`):
the game is refused. `%ROM%`, `%ROM_RAW%`, `%STATE_FILE%`,
`%GAMEINFOXML%` and `%RETROARCHCONFIG%` may (a path is never a builtin).
A command named by an expansion is the template's own code (`"$EMU"
%ROM%`, as with ES), but `L=let; $L ...` is `let`.

**Here-documents**: a value in a body is held to no line break, and its
line, with the template's text around it, must not be the delimiter
(`<<-`: once its tabs are removed); the body is read again as a script
(`sh <<EOF`), so the check reads it as a double-quoted text read again.

**The startup game**: the stored command is Batocera's text with
`%CONTROLLERSCONFIG%` kept where the template puts it; a game whose
values hold the text `%CONTROLLERSCONFIG%` is not stored (the boot would
fill it in). At boot (`expand_startup_command`), the stored command (also
one stored by Batocera or an earlier version) is read as a template whose
only placeholder is `%CONTROLLERSCONFIG%`, never reading a value again:
the pads' text is Batocera's, repaired, or the startup game is not
launched (logged: a pad's name with `$( )` inside a stored
`sh -c "emu %CONTROLLERSCONFIG%"`, the eighth review's finding 8).

**Not detected (the template's responsibility, as with ES and Batocera)**:

* a value outside the template's quotes, or text ES writes raw inside
  them, read again by a program the template does not show
  (`ssh host emu %ROM%`, `ssh host "emu %BASENAME%"`: a `;` runs, as it
  did with ES; above);
* a shell fed a value on its standard input (`echo %GAMENAME% | sh`,
  `sh <<< %GAMENAME%`, `. /dev/stdin <<< %GAMENAME%`, a here-document
  read by `sh`, `sh -s`, `sh /dev/stdin` or `cat <<EOF | sh`, holding
  `emu %BASENAME%`): the same class as `ssh host "emu %BASENAME%"`, a raw
  value handed to a second shell, run as ES ran it (`%ROM%` inside such a
  here-document is checked as text read again, raw text is not);
* the flows the restrictions do not follow, where the template evaluates
  a value on purpose: ES ran the same. Positional parameters (`set --
  %GAMENAME%; eval "$1"`, a function's arguments `f() { eval "$1"; }; f
  %GAMENAME%`, `sh -c 'eval "$1"' _ %GAMENAME%`), `${X:=%GAMENAME%}` and
  `${X=...}`, a substitution assigned (`X=$(echo %GAMENAME%); eval "$X"`),
  the environment of an inner shell (`export X=%GAMENAME%; sh -c 'eval
  $X'`, `X=%GAMENAME% sh -c '$X'`), a here-document `read` (`read -r X
  <<EOF`, then `"${X@P}"`). The restrictions follow `X=...`, `for`, `read
  <<<`, `printf -v` and `mapfile` (above);
* a bare `%BASENAME%` / `%ROM_RAW%` split into a program's options
  (`find . -name %BASENAME%`: the ES quirk), and the netplay lobby's
  values (Batocera's raw text) split at their blanks into
  `emulatorlauncher`'s arguments (`-netplayip 1.2.3.4 -rom /etc/passwd`:
  arguments, nothing run);
* a `~` value assigned to a variable (`X=%GAMENAME%`: tilde expansion, a
  wrong argument, as with ES);
* a value given to another interpreter (`awk`, `perl -e`, `python -c`, a
  ROM run by `bash %ROM%`); a command named by an expansion the template
  builds (`l${x}et`); a value reaching an evaluator through files the
  template writes.

Batocera bug fixed (round 6): Batocera's launch wrapper starts with
`((((<command>`, which bash reads as a possible arithmetic command: the
groups are spaced and the command stands on lines of its own
(`installation::batocera_launch_command`).

**Tests**: the reading alone (`shell_lexer.rs`'s own tests): the levels
of each placeholder through its scripts, the restrictions only inside
the constructs, shell options taking an argument before `-c`, scripts
deeper than the reading follows refused, `${X@P}` and `${X[0]@P}`,
runner chains (`runner_chains_show_the_inner_shell`: each runner's
options, operands, `env -S`, `flock -c`, `$SHELL -c`, `watch`),
substitutions read again (`substitutions_read_again_take_harmless_values`, `dirname_output_holds_only_the_directory`),
`eval_trap_and_declarations_are_followed`; the options engine's values
inside quotes (`option_values_get_only_the_backslashes_needed`). Through dash, bash and
busybox's `ash`, bare and inside Batocera's wrapper:
`command_placeholders`, `ordinary_names_keep_es_s_text` (21 names x 30
templates, the eighth and tenth reviews' ordinary templates among them: ES's text,
nothing repaired; `eval`, `trap` and `export` forms run: the program gets the path), `quoted_raw_values_keep_es_s_text` (`"%ROM_RAW%"`,
`"%BASENAME%"`, `'%BASENAME%'`, `"%GAMENAME%"`: ES's or Batocera's text,
and exactly ES's argument), `es_s_misses_get_its_backslash`,
`values_no_backslash_can_carry_refuse_the_game`,
`repairs_hold_at_every_depth` (2 320 cases, names with spaces through Batocera's quotes, `eval`, runner chains, run in one shell per thread and shell, each case in a subshell between markers; a program named directly
gets exactly the value, or ES's or Batocera's text of it inside quotes:
no backslash of a repair), `the_rereview_exploits_run_nothing`,
`no_template_lets_a_value_run_a_command`,
`the_review_harness_grid_runs_nothing` (`file_data/sec7_grid.txt`,
4 983 cases: the nine reviews' exploits, their fuzzers' templates and
hits, shell chains to depth 6, re-parsing programs given `%ROM%`,
here-document delimiters, the startup command's controllers inside
scripts; each run in one shell per thread, every case in a subshell of its own, an end marker failing a batch a case killed), the startup tests,
`shipped_templates_are_not_refused`, `rom_with_control_characters`,
`quotes_in_paths_and_names_never_leave_the_template_s_quotes`. Against
the reference ES (`tests/es_reference_launch.rs`, [reference
comparison](../es-reference.md)): 596 generated ROM paths (No-Intro and Redump style, `$` names, a few hostile ones) x 15 templates (RetroPie's `runcommand.sh` forms, ES's examples, Batocera's `emulatorlauncher` forms, inner shells, quoted placeholders, `ssh`), 8 940 commands: 7 922 ES's byte for byte, 747 repaired, 271 refused; every one of the 1 018 run with ES's own command is an ES failure (a canary ran, or the program the template names did not get the intended arguments: only the readings the template shows count, `ssh`'s through an `sh -c "$1"` wrapper), but 31 repairs giving ES's exact arguments (a bare `%BASENAME%` pattern matching no file, `Q*bert`) and 2 `%ROM%` names with `|` or a tab inside quotes, which get ES's backslash style for the reading assumed for its escaped text; where ES's command fails, ours is run too: nothing runs and the program gets the intended arguments (or, for `%ROM%` inside double quotes, ES's backslash style), or the game is refused. The test fails on the eighth version's behavior (143 cases: `"%ROM_RAW%"` with `&`, `"%BASENAME%"`...), as `repairs_hold_at_every_depth` does (177). Run on this version, bare and in Batocera's wrapper, the earlier reviews' drivers and fuzzers (round 6 and 7 targeted cases, the builtins sweep, `vars6`, `vars7b`, `gfuzz6` x 5, `gfuzz6b` x 2, `gfuzz7` x 3, `argv7`, `boot6`, `boot7`, NUL, `panic7` x 3, `compat7`, `h1`-`h5`, `fz8` x 3, `fz8b` x 3) ran no command but the documented ones (a bare `%BASENAME%` split into `find -exec` arguments, the template's own `%OPTION: $(...)%` and `exec {a[$(...)]}>`, `ssh host emu %ROM%` outside quotes). The ninth review's depth fuzzer (`fz9`, 3 x 4 000 templates and 3 x 4 000 in its strict mode: chains of 0 to 6 readers, named shells, `eval`, `ssh`-like programs) ran nothing where ES's text did not run but through programs the template does not show: a raw value or a value outside quotes read again by them, or `%ROM%` read again by two of them in a row (one reading is assumed); its findings (a `-c` script at depth 5, options with an argument before `-c`, `${X@P}`) are refused now, and its cases are in the grid. After the tenth review's fixes: every suite above gives the same documented hits (and `d9b`'s shells fed on their standard input), `fz9` (the same 6 x 4 000) none through a shell the template shows; the review's probes run nothing through a substitution read again, a runner chain, a followed `eval` / `trap` or a declaration, their remaining hits being the flows left to the template (above); the all-ASCII depth proof (every byte 1-127 in 6 payload shapes x 46 patterns, the review's 37 and runner chains, `$SHELL -c`, `flock -c`, `env -S`, `trap`, substitutions read again, x `%ROM%`, `%ROM_RAW%`, `%BASENAME%`, `%GAMENAME%`, `%OPTION:k%`, `%STATE_FILE%`: 209 760 cases) and the same with every pair of the 24 special characters (554 760 cases), each run in dash, bash, busybox and Batocera's wrapper, ran no canary but `RS P\ %ROM%` / `%STATE_FILE%` (a value outside quotes read again by a program the template does not show) and raw or name values read by `RS` / `RJ` (the owner's trade); a program named directly gets the value but where ES's own transforms apply (the generic path, a raw value split at its blanks or globbed), the template's own unquoted `$(echo ...)`, a `~` assigned, a `'` or `<(` in a double-quoted `${...}` (bash's syntax error, nothing run, as with ES), and ES's text inside quotes left as ES wrote it.

* `%OPTION:<key>%` and `%RETROARCHCONFIG%` (the RetroArch decision[^decisions])
  belong to the options engine[^options]: inside the single pass, their
  value is `custom_features::placeholder_value` of the placeholder (for
  the game's own system). Only `%OPTION:<key>%` with a key of at least one
  character, no blank and no `%` is a placeholder: `%OPTION: ...%` is
  template text.
* Batocera bug fixed: `/tmp/game.xml` (`%GAMEINFOXML%`) and
  `/tmp/es_input_players.cfg` were written through whatever was at that
  path, so on a desktop shared with other users a symbolic link planted
  there had a file of ours (`~/.bashrc`) overwritten at the next launch.
  They are written with `write_file_atomic_no_follow`: a temporary file
  created new (`O_EXCL`, never through a link), then renamed over the path,
  which replaces a link instead of following it, and no in-place fallback
  (a link owned by another user in the sticky `/tmp` makes the rename fail:
  the error is logged and `%GAMEINFOXML%` is then empty). The paths stay
  `/tmp`, where Batocera's launcher expects them. Every atomic write now
  creates its temporary file this way.
* Batocera's appended arguments[^b43-filedata], in its order, after the
  command is expanded:
  * ` -monitor N` (L18) when a monitor was given with `--monitor N` (N
    0 or more) and the expanded command holds ` -system ` (Batocera's
    `emulatorlauncher` commands), on every installation and in the stored
    startup command too, as Batocera's `getlaunchCommand` does. Without
    `--monitor` nothing is appended: Batocera's `MonitorID` defaults to
    -1 and is never saved, while ES's own `MonitorID` (default 0, which
    places the window) is kept apart (`file_data::set_launch_monitor`).
  * On a Batocera installation, the save-state arguments (K6,
    `SaveState::setupSaveState`): ` -state_slot <n>`, ` -state_file
    "<path>"`, ` -autosave 0|1`, the same text as `%STATE_ARGS%`
    ([save states notes](batocera-save-states-viewers.md)), unless the
    template already places one of the save-state placeholders. They are
    added as a ` %STATE_ARGS%` at the end of the template and the
    template expanded again (each value computed once, its files written
    once), so the state file gets the placeholder's SEC-7 handling
    (Batocera's double quotes kept, ES's backslashes where its text would
    not hold); the text is Batocera's byte for byte otherwise. Not in the
    stored startup command (a slot fixed there would be written over at
    every boot). With Batocera's built-in RetroArch layout (a Batocera
    installation without `es_savestates.cfg`), the RetroArch copies
    around the launch too (the owner's decision of 2026-11-21: the
    state copied over `state.auto` and put back after the game, the new
    slot's copy removed when its MD5 did not change), see the [save
    states notes](batocera-save-states-viewers.md).
  * In plain ES mode with netplay on, ` %NETPLAY%` at the end of a
    RetroArch command that lacks it (the owner's decision of 2026-11-21,
    "Netplay in plain ES mode" below).
  * The other implicit additions (`-emulator`/`-core` for netplay
    clients outside a Batocera installation, `-lightgun`/`-wheel` flags)
    are not added: elsewhere an ES command only changes through its own
    placeholders.
* `%CONTROLLERSCONFIG%` (E12): `controllers::assign_players` is
  Batocera's player assignment (`INPUT P<n>PATH`, then `INPUT P<n>GUID` +
  `INPUT P<n>NAME`, then `INPUT P<n>NAME`, then the free joysticks in path
  order, holes filled from the last players)[^batocera-input]. **Integration
  point**: the input layer registers the configured joysticks with
  `controllers::set_provider`; until it does, there are none and the
  placeholder gives no argument.
* Lean: Batocera computed the controllers and removed `/tmp/game.xml` on
  every launch; here a file is written only when its placeholder is in the
  command, and nothing is done otherwise.
* MiSTer mode: no command and no RetroArch option; the core choice goes
  into the MGL (below).
* Cost: one pass over the template, each byte also read by the readers
  of the words it is in (4 levels at most), one check per value
  occurrence (its text read once per level, again after each repair: a
  few dozen passes at most), a few small allocations per launch. One
  small write on `/tmp` per placeholder that needs a file. Off: none.

# Netplay in plain ES mode

The owner's decision (2026-11-21): Batocera's netplay (NETPLAY SETTINGS,
the lobby, START A NETPLAY GAME, the automatic lobby, the theme
bindings) works in plain ES mode too, on RetroPie or any Linux desktop
(neither a Batocera installation nor a MiSTer), for the games whose
command starts RetroArch; never on a MiSTer. `file_data::netplay` holds
it; the Batocera installation's netplay is in the [installation
notes](batocera-installation.md) ("Netplay").

* **Off by default, nothing changed while off**: ENABLE NETPLAY
  (`global.netplay`, in `es_settings.cfg`) starts off. While it is off no
  game supports netplay, no system counts as netplay for the CRC index
  (FIND ALL GAMES WITH NETPLAY/ACHIEVEMENTS, INDEX NEW GAMES AT STARTUP),
  `%NETPLAY%` is empty, no argument is appended and no nickname is
  written. NETPLAY SETTINGS is in GAME SETTINGS > ACCOUNTS (after
  RETROACHIEVEMENT SETTINGS, as Batocera's) when a game system's command
  takes netplay (below). Batocera also requires `7zr` there; plain ES
  mode does not (the hasher hashes a `.7z` itself when `7zr` is missing).
* **Which commands** (`netplay::command_takes_netplay`): the command of
  the game's emulator and core holds `%NETPLAY%`, or starts RetroArch and
  is one command. *Starts RetroArch* (`launches_retroarch`) is the test
  of Batocera's Windows build (`retroarch.exe` in the command) for every
  platform, read in the template rather than the expanded command so that
  a ROM's path never counts: a word of the template (as the shell splits
  it, its quotes taken away) whose file name, in lower case, is
  `retroarch`, `retroarch.exe`, a `retroarch*.appimage` or the Flatpak's
  `org.libretro.retroarch`. *One command* (`appends_to_retroarch`): no
  `;`, `&`, `|`, new line, backquote, `$(` or `#` starting a word
  outside single quotes (`>&` and `&>` redirections allowed) and the
  quotes closed; the quoted script
  of an inner shell (`sh -c "retroarch ..."`) is one word and does not
  name RetroArch. RetroPie's `runcommand.sh` commands do not start
  RetroArch themselves and `runcommand.sh` does not pass arguments on, so
  they get no netplay (RetroPie's own netplay is `runcommand`'s menu).
* **RetroArch's arguments** (Batocera's Windows build,
  `FileData::getlaunchCommand`'s `#if WIN32` branch[^b43-filedata];
  RetroArch's options[^retroarch]): hosting `--host --port <port> --nick
  <nickname>` (`global.netplay.port`, `global.netplay.nickname`), joining
  `--connect <ip> --port <port> --nick <nickname>`. RetroArch has no
  option to watch a game nor to give a password: watching joins with
  `--connect` as Batocera's Windows build does (RetroArch's own
  `netplay_start_as_spectator` setting decides), a password stays
  RetroArch's `netplay_password` setting. The address, port and session a
  room announces are checked before they reach a command (SEC-13 below);
  what reaches it goes in as one word, the nickname written as
  `%GAMENAME%` is.
* **Where they go**: at `%NETPLAY%`, else appended to the end of a
  RetroArch command that is one command (`complete_command`), as
  Batocera adds ` %NETPLAY%` to a command lacking it. A command placing
  `%NETPLAY%` itself can be anything (`retroarch %NETPLAY% -L core %ROM%
  > log; sync`); another program than RetroArch named by such a command
  gets Batocera's `emulatorlauncher` arguments (`-netplaymode host`...).
  Joining with the host's core switches the emulator and core (when the
  system lists one with it) through the command's own `%EMULATOR%` /
  `%CORE%`: `-emulator` / `-core` are never appended.
* **Nickname**: empty, it becomes `MISTERSTATION Player` (Batocera writes
  `BATOCERA Player`, its application name; the labels name MiSTerStation
  where Batocera names itself) at the first netplay launch only.
* Batocera bugs fixed (its Windows text): the nickname went unquoted, so
  `BATOCERA Player` gave RetroArch `Player` as the content to load; an
  empty port gave `--port --nick`, RetroArch reading `--nick` as the port
  (`--port` is left out: RetroArch's own port); joining through a relay
  lost the relay's session (Batocera's comment: "Should inject this into
  retroarch -> --mitm-session=ID"): `--mitm-session <id>` is added.
* **The lobby's values are checked** (SEC-13, `netplay::are_options_usable`):
  the address, port and relay session of a room come from the libretro
  lobby, fetched over plain HTTP (`http://lobby.libretro.com/list/`), or
  from a host answering the LAN discovery, so a lobby host, a host on the
  network or anyone between chooses them, and Batocera put them into the
  launch command as arguments: a room announcing the address
  `1.2.3.4 --appendconfig /tmp/x` added arguments to RetroArch (and
  SEC-7's escaping only kept them from running a second command). A room
  is joined or watched only when its address is an IP address or a host
  name (letters, digits, `.` and `-`, labels of 63 bytes at most, 253 in
  all), its port a non-zero `u16` and its relay session RetroArch's
  `mitm_session` shape (base64 characters, 31 bytes at most). A room
  announcing anything else is logged
  (`Netplay - refused: ... is not an address`) and left out of the lobby
  and LAN lists (`gui_net_play::is_room_joinable`, a LAN answer without a
  port is not a room at all); should such options reach a launch anyway,
  the launch drops them and the game starts as a local game
  (`resolve_launch_options`, `launch_template`, `argument_pieces`: no
  argument, not even an added `%NETPLAY%`). `global.netplay.port` is read
  the same way (`--port` left out when the setting holds anything else
  than a port), and each value that does reach the command goes in as one
  word (`Piece::name`, Batocera's `%GAMENAME%` text) on top of SEC-7's
  escaping.
* **Using `%NETPLAY%`** in `es_systems.cfg` (users): put it where the
  arguments go, e.g. `<command>retroarch -L
  ~/.config/retroarch/cores/fceumm_libretro.so %NETPLAY% %ROM%</command>`.
  A plain `retroarch ... %ROM%` command needs nothing; a command running
  RetroArch through a script, a pipe or a list needs the placeholder
  inside the RetroArch command.
* Cost: a command that does not hold `retroarch` (case insensitive) is
  answered by one scan of its bytes, without allocating
  (`may_name_retroarch`), which is what the question costs for most
  systems; a command that may name RetroArch is split into words (one
  pass, a few small strings) when GAME SETTINGS opens or a game menu,
  detail view or theme binding asks (netplay on only), and a few small
  strings go per netplay launch. Off: one setting lookup.
* Tests (`file_data/netplay/tests.rs`): `retroarch_commands` (the
  commands taking netplay or not), `retroarch_arguments_of_each_mode`,
  `plain_es_mode_launches` (off: nothing changes; on: hosting, joining
  with another core, a hostile room refused, the startup game, a MiSTer),
  `plain_es_mode_netplay_placeholder`, `hostile_rooms_are_refused` (the
  addresses, ports and sessions accepted and refused),
  `hostile_values_add_no_argument` (no argument at all, the hosting port
  of the settings); the lobby's own refusals in
  `guis/gui_net_play/tests.rs` (`hostile_rooms_are_left_out`). Each fails
  without its code.
* **The password stays out of the log** (upstream 842be0bf[^upstream]):
  the launch log line writes the shell word after each `-netplaypass `
  as `***` (`netplay::mask_password`). Batocera replaces its plain text
  of the password; here the password reaches the command escaped or
  quoted (SEC-7, SEC-13), so the whole word is masked. A command without
  `-netplaypass ` is logged as is, without allocating (test
  `the_log_masks_the_password`).

# Launching (`launch_game`)

The order follows Batocera's `launchGame`:

1. The command is built before the UI is released (the controllers are
   read); an empty command launches nothing.
2. Audio, volume, input and window are released as in ES (MiSTer: the
   screen too).
3. `game-start`, the run, `game-end`, then the UI comes back as in ES.
4. E9: `playcount` and `lastplayed` change only when the game exited with
   code 0 (ES counted every launch). D10: a session of 10 seconds or more
   is added to `gametime` (two clock reads per launch).
5. E8: an exit code from 200 to 300 shows "AN ERROR OCCURRED:" and
   Batocera's message (200 THE EMULATOR EXITED UNEXPECTEDLY, 201 BAD
   COMMAND LINE ARGUMENTS, 202 INVALID CONFIGURATION, 203 UNKNOWN
   EMULATOR, 204 EMULATOR IS MISSING, 205 CORE IS MISSING; 250 and 299 the
   text of `/tmp/launch_error.log`, removed once read); Batocera bug fixed:
   "UKNOWN ERROR" is spelled UNKNOWN.
6. Returns whether the exit code was 0.

* Exit codes: `system()`'s wait status is decoded (`WEXITSTATUS`, `128 +
  signal`); ES logged the raw status.
* MiSTer: a started core is exit code 0, a missing core 205 (the popup
  says CORE IS MISSING), other failures 1. The play time is the time from
  the `load_core` to the return to the menu core.
* E11: music is stopped and the window released as in ES; Batocera's
  watchers do not exist yet; on a Batocera installation the RetroArch
  layout's state copies run right before the command
  (`save_states::prepare_launch`) and are put back by
  `save_states::on_game_ended`; the file cache
  reset is not done (see "Changes needed elsewhere").
* E13: `show_launch_splash()` installs the game's launch splash (image and
  name, `window::set_custom_splash_screen`); `ViewController::launch`
  calls it before its launch effect (wave 2).

# MiSTer core and options

* `FileData::mister_choice()`: the game's core (`get_core(true)`, E1/D9)
  and its `mister.` options (`custom_features::mister_options`, E6) as a
  `mister::launcher::GameChoice`; no RetroArch option in MiSTer
  mode[^decisions].
* `plan_with(spec, rom, style, choice, fat)`: for an MGL plan, `mgl.rs`'s
  `Mgl::set_core` replaces `<rbf>` (a core with `/` is a full reference,
  else a name in the folder of the system's core), pinned with
  `mgl::pinned_rbf_reference` when the launcher checks installed cores (so
  that Main does not pick a longer-named core), then
  `Mgl::merge_options`. Games loaded directly (`.mra`, `.mgl`, `.rbf`,
  `mode="direct"`) are not changed; the slots stay the system's.
* Without a Batocera core choice, the build of the system's core chosen
  for the game or its system (CORE VERSION, `corevariant`; AUTO follows
  CORE PREFERENCE) replaces it, a RetroAchievements build under the set
  name `RA_<set>`, a compatible `<core>` with its own slots; a slot naming
  its own core keeps it whatever is chosen; every reference is pinned to
  the core's own file (see [MiSTer core builds](mister-core-variants.md)).
* The launcher itself reads no setting: the choice is built by
  `file_data`. `MiSTer.ini` is not touched[^decisions].
* Cost: one listing of the core's folder (kept while unchanged) per
  launch, and of the chosen build's folder; nothing else.

# E10: startup game

* LAUNCH THIS GAME AT STARTUP (`set_startup_game(true)`) stores
  `global.bootgame.path` and `global.bootgame.cmd`: the launch command
  with `%CONTROLLERSCONFIG%` left in it, or on a MiSTer
  `mister:<path>`, the MGL written to `~/.emulationstation/bootgame.mgl`
  (a lasting place: the MGL folder is emptied on every launch) or the
  `.mra` itself. Switching it off on the startup game, or
  `clear_startup_game()` (STOP LAUNCHING THIS GAME AT STARTUP), clears
  both. The menus save the settings.
* At boot, after the log starts and before the display is created
  (Batocera: before the window[^batocera-main]): unless
  `--no-startup-game`, when the game file still exists, the command runs
  (`%CONTROLLERSCONFIG%` filled in first, see "The startup game" above)
  and MiSTerStation starts once it ends. On a MiSTer the target is `load_core`ed before MiSTerStation takes
  the screen, and the UI starts when the user is back on the menu core.
  Main_MiSTer's own `bootcore=` overlaps: both may be set, Main's runs
  first.
* At boot no joystick is open yet, so `%CONTROLLERSCONFIG%` lists no
  player (Batocera initialized its input manager first).
* Cost: one settings lookup at boot. On: one process, or one `load_core`.

# D12: extended local art

With `LocalArt` (ES's setting, default off):

| Getter | Looked up |
|---|---|
| thumbnail | `images/<name>-thumb.png/.jpg` (cached), the image, `images/<name>-image.*`, `images/<name>.*` |
| image | ES's `images/<name>-image.*`, then `images/<name>.*` (cached) |
| video | `images/<name>-video.mp4`, `videos/<name>-video.mp4`, `videos/<name>.mp4` (cached) |
| marquee | `images/<name>-marquee.*` (cached) |

* A found path is kept in the metadata (Batocera), so the next lookup does
  not `stat` again; the gamelist then records it.
* A `.png` game, or a `.p8` cart of `pico8` starting with the PNG
  signature, is its own image (Batocera, whatever `LocalArt`).
* ES quirk kept: `images/<name>-image.*` is looked up even without
  `LocalArt` (not cached then).
* Batocera's image viewer fallbacks are not added (no `IMAGEVIEWER`
  platform).
* Cost: up to 6 `stat`s per media lookup with `LocalArt`, once per game
  (cached); none without it beyond ES's.

# F4, F5, F13, V6: the displayed list

`get_children_list_to_display()` applies, after ES's filter index:

* F13 hidden games: left out unless `ShowHiddenFiles` (or
  `<system>.ShowHiddenFiles`); always in kiosk mode unless
  `ForceDisableFilters`.
* D24 hidden extensions: games whose extension (any case) is one of the
  system's `<system>.HiddenExt` are left out, after the hidden check and
  before the filter index, as in Batocera's
  `getChildrenListToDisplay`[^batocera-filedata] (folders are kept; with
  `having multiple games` a folder's only game is not checked again,
  Batocera's order); none for collections and non-game systems. A list
  with hidden extensions is never ES's plain list. Cost: one settings
  lookup per list build, one extension compare per game when the system
  has hidden extensions; nothing otherwise.
* The counts follow the list: `get_files_recursive(mask, true)` (the
  "displayed" games: the system view's game count, the game count
  statistics, the screensaver's random game...) leaves out, like
  Batocera's `getFilesRecursive` with its `GetFileContext`[^batocera-filedata],
  the hidden games unless `ShowHiddenFiles` (off in kiosk mode,
  `<system>.ShowHiddenFiles` `1` / `0` winning) and, when the mask is
  exactly `GAME`, the system's hidden extensions (`<system>.HiddenExt`,
  D24); a file left out is not entered. ES counted hidden games its lists
  no longer show: on a Batocera 43 cabinet the "all games" collection
  showed 17033 games where Batocera shows 16998, the 35 differing games
  being `<hidden>true</hidden>` entries (17 MAME, 2 each of GBA and GBC,
  3 each of Mega Drive and SNES, 2 X68000, and one each of Atari 2600,
  Atari 5200, FBNeo, Master System, Neo Geo and NES). Batocera's kid-game
  check there is left to ES's filter index, which already applies it in
  kid mode. Cost: two settings lookups per call (a third when the system
  has hidden extensions), one metadata lookup per file.
* V6 `FolderViewMode` (or `<system>.FolderViewMode`, Batocera default
  `never`; always `always` for the custom collections bundle): `never`
  lists the games of every sub-folder, sorted with the system's sort;
  `having multiple games` shows the only game of a folder in its place
  (folders without games left out); `always` is ES.
* F4 `FavoritesFirst` (or `<system>.FavoritesFirst`, never for the
  `favorites` and `recent` collections), then F5 `ShowFoldersFirst`
  (Batocera default on): a stable partition, the sort order kept inside
  each group.
* A relevance search of the filter index (`has_relevancy`) orders the
  list by score, then by the system's sort
  (`file_sorts::sort_by_relevance`), without the favorites and folders
  grouping, as Batocera.
* The sort of a flattened or relevance list is the root's current sort
  (`get_sort_type_from_string` now also knows Batocera's added sorts); the
  per-system sort (`<system>.sort`) applies once the system is sorted with
  it at load (see "Changes needed elsewhere").
* The tree (`get_children`, `sort`) keeps ES's order: the strict reference
  run compares it with ES.
* Deviation: the flattened list is sorted with ES's algorithm (stable
  sort of the reversed range when descending); Batocera's comparator for
  descending sorts (`compare(a, b) == ascending`) is not a strict order.
* Cost: the list is rebuilt per call (when a view is populated, not per
  frame), as ES does when a filter is active: one pointer per entry and a
  few settings lookups; `never` with sub-folders adds a recursive listing
  and a sort of the system's games (a few milliseconds for thousands of
  games on the DE10-Nano). With `always`, hidden games shown and no
  partition, the children are returned as they are (ES).

# V5: file names

`get_name()` of a game or sub-folder is its file name
(`get_display_name`) with `ShowFilenames` (or `<system>.ShowFilenames`);
the root keeps the system's name. A collection entry follows its source's
system. Cost: two settings lookups per call, and for a system of a
`<group>` (Batocera) two more and the search of the group system (in
place: `getParentGroupSystem` no longer copies the system list): about
0.6-0.8 us per call on a plain system and 5-10 us in a group on the
DE10-Nano (estimated), 12-16 ms and 100-200 ms per pass over 20,000
games. A pass over a list (its populate with or without the name
formatter, its letters) reads them once per system instead
(`FileData::get_name_with` and a `ShowFilenamesMemo`, which keeps the
last system's answer; Batocera caches it per system), and the formatter
reads `CollectionsShowParenthesisData` once.

# G-3: multi-file and directory games

* `has_content_files()` and `get_content_files()` use the system model's
  multi-disc reading (`system_data::multi_disk`: the tracks of a `.cue` or
  `.gdi`, the files of a `.ccd`, the discs of a `.m3u`); a directory game
  lists its files.
* `delete_game_files()`: removes the game file and its content files, or
  the whole folder of a directory game. The media are left to the game
  list view, which keeps ES's check for media shared with another game
  (Batocera dropped it).
* Batocera bug fixed (as ES's media, see the [views notes](app-views.md),
  "ES bugs fixed"): the content files a `.m3u`, `.cue` or `.gdi` names are
  removed only when they are regular files whose real folder is inside
  one of the system's folders (`FileData::delete_owned_file`); an
  absolute `.m3u` line, a `../` one or a `.cue` `FILE "../x"` no longer
  deletes a file outside it, and MiSTer's own files are never removed.

# Theme environment

* `install_theme_environment()` installs
  `ThemeEnvironment::from_settings(arch, render_w, render_h, output_w,
  output_h)`[^theme] with `theme_data::set_environment`. `run` calls it
  after the window is created and before the systems (and their themes)
  load.
* Architecture (`theme_arch_of`, computed once): `mister` on a MiSTer;
  elsewhere Batocera's `/usr/share/batocera/batocera.arch` when present
  (one small read, or a failed open); else, on ARM builds,
  `arch_from_device_tree_model` of `/proc/device-tree/model` (the name of
  Batocera's image for that Raspberry Pi); else (or when unknown) the
  build's `default_arch()`. See the [theme dialect notes](batocera-theme.md),
  "Environment".
* Output size: on a MiSTer the screen owner's console mode
  (`ScreenOwner::output_size`, Main's output size divided by `fb_size`:
  Main reports no other), so `tinyScreen` follows the video mode (a 15 kHz
  output is tiny, 720p or 1080p is not), not the 640x360 surface;
  elsewhere the render size.

# Changes needed elsewhere

All done: the root sorted with `file_sorts::get_system_sort_type` at load
(`system_data.rs`); `file_data::controllers::set_provider` registered by
`input_manager.rs`; `file_system_util::reset_exists_cache` after a launch,
`show_launch_splash`, the E3 warning (`is_extension_compatible`) and
`es_main::install_theme_environment` on reloads (`view_controller.rs`);
`delete_game_files` in the game lists; the GAME TIME sort
(`file_sorts.rs`); LAUNCH THIS GAME AT STARTUP
(`gui_menu::add_startup_game_switch`).

The three game list view tests of ES's folder navigation call
`file_data::use_es_folder_display_for_tests()` (`FolderViewMode`
`always`, `ShowFoldersFirst` off), since Batocera's defaults flatten
folders.

# Verification

* `cargo test --lib lang_parser`: tags, hard regions and the system
  region, translations, system defaults, flags.
* `cargo test --lib file_data`: folder modes, hidden games, favorites and
  folders on top, the flattened sort, relevance order, file names, local art and its cache,
  PNG games, emulator and core resolution, placeholders (one pass, unknown
  kept), the launch command with its files and the options engine's
  placeholders, exit
  codes and messages, play time and statistics after real launches,
  languages kept in memory, multi-file and directory deletion, the startup
  game, player assignment.
* `cargo test --lib launcher`: the core choice, pinning and options in
  the MGL, the startup MGL.
* `cargo test --lib es_main`: the startup game decision and run, the
  architecture, the output size deciding `tinyScreen`.
* Strict reference run: the tree order, names and sorts stay ES's.

[^features]: Inventory of Batocera EmulationStation features (D8, D9, D10, D12, E1, E6-E13, F4, F5, F13, G-3, V5, V6)
[^decisions]: Decisions on Batocera features, theme extensions and MiSTer system integration
[^theme]: Batocera theme dialect
[^options]: Batocera options engine
[^batocera-filedata]: Batocera FileData.cpp
[^batocera-langparser]: Batocera LangParser.cpp
[^batocera-systemdata]: Batocera SystemData.cpp
[^batocera-input]: Batocera InputManager.cpp
[^batocera-main]: Batocera main.cpp
[^es-filedata]: EmulationStation FileData.cpp
[^b43-filedata]: Batocera 43.1 FileData.cpp (getlaunchCommand)
[^retroarch]: RetroArch 1.19.1 retroarch.c (command line options: --host, --connect, --port, --mitm-session, --nick)
[^upstream]: Batocera upstream review, December 2026
