---
type: Porting Notes
title: "Batocera file data and launch: languages, game lists, local art, emulators and cores, launch placeholders, startup game"
description: "How MiSTerStation adds Batocera's per-game data and launch features to FileData (languages and regions, folder modes, hidden and favorite games on top, file names, extended local art, emulators and cores, command placeholders and RetroArch options, play time, exit codes, multi-file deletion, startup game) and the theme environment wiring, with their costs and how each stays free when unused."
tags: [batocera, file-data, launch, emulators, cores, mister, mgl, startup-game, local-art, languages, themes]
status: draft
generated: { by: claude-code/claude-opus-5-5, at: 2026-11-18T13:27:00Z }
sources:
  - { id: features, resource: /research/batocera/features.md, title: "Inventory of Batocera EmulationStation features (D8, D9, D10, D12, E1, E6-E13, F4, F5, F13, G-3, V5, V6)" }
  - { id: decisions, resource: /research/decisions.md, title: "Decisions on Batocera features, theme extensions and MiSTer system integration" }
  - { id: theme, resource: /porting/batocera-theme.md, title: "Batocera theme dialect" }
  - { id: batocera-filedata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/FileData.cpp, title: "Batocera FileData.cpp" }
  - { id: batocera-langparser, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/LangParser.cpp, title: "Batocera LangParser.cpp" }
  - { id: batocera-systemdata, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/SystemData.cpp, title: "Batocera SystemData.cpp" }
  - { id: batocera-input, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-core/src/InputManager.cpp, title: "Batocera InputManager.cpp" }
  - { id: batocera-main, resource: https://github.com/batocera-linux/batocera-emulationstation/blob/703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52/es-app/src/main.cpp, title: "Batocera main.cpp" }
  - { id: options, resource: /porting/batocera-options.md, title: "Batocera options engine" }
  - { id: es-filedata, resource: https://github.com/RetroPie/EmulationStation/blob/d9efd746a983a382d9fe031b5336317455dd0d4d/es-app/src/FileData.cpp, title: "EmulationStation FileData.cpp" }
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
| E6 option delivery | `custom_features::expand_command` called by the launch command; `mister::launcher::GameChoice` on MiSTer |
| E7 launch placeholders | `file_data::expand_command`, `FileData::launch_command` |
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
one pass (`expand_command`):

| Placeholder | Value |
|---|---|
| `%ROM%`, `%BASENAME%`, `%ROM_RAW%` | ES's[^es-filedata], escaped for the quotes the shell is in there (below) |
| `%SYSTEM%`, `%SYSTEMNAME%` | system name, full name (quoted when it has a space or shell syntax, see below) |
| `%EMULATOR%`, `%CORE%` | the game's emulator and core |
| `%HOME%` | the home folder |
| `%GAMENAME%` | the game's name (quoted when it has a space or shell syntax, see below) |
| `%GAMEINFOXML%` | `/tmp/game.xml`: the game as a one-entry gamelist with absolute paths; `""` when the game has only its default name |
| `%CONTROLLERSCONFIG%` | `-p<n>index -p<n>guid -p<n>name -p<n>devicepath -p<n>nbbuttons -p<n>nbhats -p<n>nbaxes` per player, mappings in `/tmp/es_input_players.cfg`; `-p<n>devicepath` (the pad's `/dev/input/eventN`, left out for a pad known only by its `index@guid` key) is Batocera 43's: its launcher opens each pad by it and fails without it (seen on a Batocera 43 cabinet), the Batocera source this port follows predates it |
| `%NETPLAY%` | `""` (netplay is not supported) |
| `%OPTION:<key>%` | the options engine's: the game's value of an option (game, system, `global.`), quoted for the shell |
| `%RETROARCHCONFIG%` | the options engine's: a RetroArch config file of the game's `retroarch.` options, for `--appendconfig` |

* ES bug fixed: ES replaced its placeholders one after the other, so a
  value holding a placeholder name (a ROM called `%BASENAME%.nes`) was
  expanded again. Unknown `%NAME%` and lone `%` are kept.
* ES bug fixed: `%BASENAME%` was inserted raw, so a ROM's name could run
  commands; it is escaped for the quotes the template puts around it
  (security reviews S11 and SEC-7), see [the data model notes](app-data.md).
* Bug fixed (SEC-7, the owner's decision of 2026-11-16 to close every
  form): a value never runs as a command. Review rounds found a shell
  construct the escaping did not follow in each; the accepted command
  line is now small enough to be read the same way by dash, bash and
  busybox's `ash` (`file_data/shell_lexer.rs`, rounds 5 and 6).

  **The accepted grammar.** A `<command>` that holds a placeholder is
  read whole, every line, before and after the placeholders, and may only
  hold:
  * unquoted words of plain characters: letters, digits, non-ASCII, and
    `_ - . / : , + = @ % ~ ^ [ ] * ?`, separated by spaces or tabs;
  * `'...'`, holding anything but `'`;
  * `"..."`, holding no backquote, and no `\` but in `\"`, `\\`, `\$`
    and `` \` ``;
  * plain parameter references `$NAME` and `${NAME}` (letters, digits,
    `_`), unquoted or inside `"..."`, not starting a word
    (`--dir="$HOME/x"` is fine, `$HOME/x` and `"$HOME/x"` are not);
  * the operators `;`, `&`, `&&`, `||`, `|` and newlines;
  * the redirections `<`, `>`, `>>`, `<>`, `>&N` and `N>&M`.

  No comment (round 6: Batocera's launch wrapper put the command after
  `((((`, where bash read a comment's `))))` as the end of an arithmetic
  command; the wrapper is fixed too, see below). A placeholder stands as
  (part of) an unquoted word, inside `'...'` or inside `"..."`: never
  right after a `$` or a `$NAME` (`"$%X%"`, `$HOME%X%`; `${HOME}%X%` is
  fine), never after a `\`. Only `%OPTION:<key>%` with a key of at least
  one character, no blank and no `%`, is a placeholder: `%OPTION: ...%`
  is template text.

  **Refused** (the error `Launch command refused: it holds ...` is
  logged, the game is not launched; LAUNCH THIS GAME AT STARTUP stores
  an empty command), anywhere in a template holding a placeholder:
  * command substitutions `$( )` and backquotes (`"$(dirname %ROM%)"`,
    ES's own `steam://rungameid/$(tail %ROM%)` example), subshells
    `( )`, groups `{ }`, process substitutions `<( )`, `>( )`;
  * `$` forms other than `$NAME` and `${NAME}`: `$'...'`, `$"..."`,
    `${X:-default}` and every `${...}` operator, `$$`, `$?`, `$#`,
    arithmetic `$(( ))`, `$[ ]`;
  * a `\` outside double quotes, and a backslash-newline (line
    continuation) anywhere;
  * here-documents and here-strings (`<<`, `<<-`, `<<<`), `&>`, `|&`,
    `>|`, `;;`, `!`, `[[ ]]`;
  * a comment;
  * the commands evaluating their arguments: as a word anywhere `let`,
    `declare`, `typeset`, `readonly`, `unset`, `mapfile`, `readarray`,
    `getopts`, `eval`, `trap`, `compgen`, `complete`, `shopt`; as a
    command's name (after `if`, `then`, `while`, `command -p`,
    `time -p`, assignments... too) `read`, `local`, `alias`, `bind`,
    `fc`, `source`, `.` (plain arguments elsewhere:
    `find . -name %BASENAME%` works);
  * a simple command holding a `test`, `[`, `printf` or `wait` word and
    a placeholder or a `$` expansion, wherever they stand in it (a value
    may reach them through a variable: `n=%X%; if [ -v "$n" ]`);
  * `set` with an option (`set -x`, `set -o xtrace`), an assignment to
    `PS1` to `PS4`, `ENV`, `BASH_ENV` or `PROMPT_COMMAND` (the shells
    expand them as code);
  * an array element `name[...` (bash evaluates its subscript), and a
    word starting with a `$` expansion (`$EMU %ROM%`, `if $L ...`: write
    the path, or use `%EMULATOR%`, `%HOME%`);
  * a placeholder in the places listed above, and an unterminated quote.

  **What to write instead**: anything the grammar does not hold goes in
  a wrapper script, which gets the values as its arguments
  (`/opt/bin/launch.sh %ROM% "%GAMENAME%"`), where the script quotes
  them (`"$1"`) as it needs. A `<command>` without placeholders is not
  read: ES runs it as written, whatever it holds.

  **The template's responsibility** (by design, not refused):
  * a bare `%BASENAME%` or `%ROM_RAW%` is split into words at its spaces
    (ES quirk kept): a ROM name then adds arguments to the program
    (`find ./ -name %BASENAME%.srm -delete` with a ROM named
    `x -o -exec touch ran ; -o -name y` runs `touch`); quote it
    (`"%BASENAME%"`) wherever the program could act on extra arguments;
  * a value given to another interpreter (`awk '...%X%...'`,
    `sed "s/x/%X%/"`, `perl -e`, `python -c`, `xargs sh -c`, `sh -c`,
    `su -c`, `ssh`): that interpreter reads it with its own rules;
  * a placeholder as a command's name (`%GAMENAME% x`): the template
    runs the value.

  Batocera bug fixed (round 6): Batocera's launch wrapper starts with
  `((((<command>`, which bash reads as a possible arithmetic command,
  scanning to the matching `)` without knowing comments or quotes: a
  comment's `))))` made the text arithmetic (a value's `$( )` ran there),
  and a quote or a trailing comment broke every launch. The groups are
  spaced and the command stands on lines of its own
  (`installation::batocera_launch_command`).

  The startup game's stored command was checked when it was stored and
  holds the values' escapes (ES's backslashes in a bare `%ROM%`): at boot
  it is only read for the quotes around `%CONTROLLERSCONFIG%`, not
  checked again (round 5 refused it for a ROM holding a space or a
  parenthesis).

  Each value is escaped for the context it is in:
  * `%GAMENAME%`, `%SYSTEMNAME%`: bare, double-quoted as Batocera's
    (below); inside the template's quotes (`"%GAMENAME%"`,
    `'%GAMENAME%'`, `"--title=%GAMENAME%"`), escaped for them without
    quotes of their own (the added quotes closed the template's, so a
    name `a;reboot` ran `reboot`);
  * `%ROM%`: bare, ES's backslashes; inside the template's single
    quotes, the path with each `'` written `'\''`; inside its double
    quotes, the path with `$`, `` ` `` and `"` escaped (see the
    [utilities notes](core-utils.md)). ES's `\'` inside single quotes
    closed them: with `emu '%ROM%' '%GAMENAME%'`, a ROM `Kirby's.zip` and
    a name `x;touch CANARY #`, the rest of the line was bare and `touch`
    ran (found by the wave 1 review of 2026-11-16);
  * `%BASENAME%` and `%ROM_RAW%` (raw in ES): see
    [the data model notes](app-data.md);
  * the values written for a bare context (`%GAMEINFOXML%`,
    `%CONTROLLERSCONFIG%`, `%NETPLAY%`, the save-state placeholders,
    `%OPTION:<key>%`, `%RETROARCHCONFIG%`): inside the template's quotes,
    the quotes are closed before them and reopened after (`as_bare`), so
    they are read as bare;
  * `%SYSTEM%`, `%EMULATOR%`, `%CORE%`, `%HOME%`: the configuration's
    own values, raw as in ES and Batocera; a quote in them changes the
    shell's state, which the later placeholders follow (a syntax error
    or a wrong argument, never their text run).

  `%STATE_ARGS%` put the state file's path between double quotes as is
  (Batocera's `-state_file "<path>"`): a state named after a ROM
  `x$(reboot)` ran `reboot` at a plain launch with auto-save. The path is
  quoted for the shell (`shell_quote`): the same text for an ordinary
  path. A bare `%BASENAME%` or `%ROM_RAW%` also escapes `#` (a word
  starting with it opened a comment, where `\<newline>` is text and the
  next line ran) and `~ = * ? [ ] { } !`.

  The program receives every name and path as is in each quoting (a bare
  `%BASENAME%` or `%ROM_RAW%` is still split at its spaces, as in ES).
  The LAUNCH THIS GAME AT STARTUP command (Batocera) keeps
  `%CONTROLLERSCONFIG%` for the boot, where it is now expanded the same
  way (`expand_startup_command`; it was replaced as plain text, so a
  pad's name, from its USB or Bluetooth device, ran commands inside the
  template's quotes, and a copy of the placeholder in a game's name was
  replaced too). The command and the game's path are not stored when
  they hold a line break, and `batocera.conf` refuses any key or value holding
  one (`ConfFile::set`): the file has no escape, so a game named
  `x<LF>global.bootgame.cmd=...` wrote the command run at the next start.

  Not covered, the only non-goal: a value given to another interpreter
  (`sh -c "..."`, `su -c`, `ssh`, `awk`, `perl -e`...; `eval`, `trap`
  and `alias` are refused), which reads it with its own rules (see "The
  template's responsibility" above). Tested through dash, bash and
  busybox's `ash`
  (`names_reach_the_command_verbatim`, `placeholders_know_their_quoting`,
  `later_placeholders_follow_the_quoting_values_leave`,
  `quotes_in_paths_and_names_keep_every_placeholder_in_its_quotes`,
  `rom_with_control_characters_launches_in_every_quoting`,
  `the_rereview_exploits_run_nothing`,
  `the_accepted_grammar_and_the_refused_forms`,
  `the_third_review_exploits_are_refused_or_escaped`,
  `the_startup_controllers_are_escaped_for_their_context`,
  `the_startup_command_of_a_rom_with_spaces_launches_at_boot`,
  `shipped_templates_are_not_refused` (RetroPie's, Batocera's, MiSTer's
  and ES's `<command>` examples expand as before, but for ES's steam
  example, refused), `no_template_lets_a_value_run_a_command`
  (26 templates x 26 values) and `the_review_harness_grid_runs_nothing`
  (2 869 cases, `file_data/sec7_grid.txt`: the third to fifth reviews'
  targeted cases, 600 templates of the fourth's grammar fuzzer and 500
  of the fifth's), each through every shell, no command run).
* Batocera bug fixed: `formatCommandLineArgument` (`%GAMENAME%`,
  `%SYSTEMNAME%`) only escaped `"` and only quoted a name with a space,
  so `$( )` and `` ` `` (still expanded inside double quotes) and a
  spaceless `;` or `|` ran commands from a scraped, shared or web-edited
  game name, as root[^batocera-filedata]. A name with any character
  outside letters, digits, non-ASCII and `._/:+,@%=-` is double-quoted
  with `\`, `"`, `$` and `` ` `` escaped; a plain name is inserted as
  before, and the program receives the same argument for every name that
  worked before.
* Batocera bug fixed: `%CONTROLLERSCONFIG%` put each pad's name (the USB
  product string or the Bluetooth device name) in double quotes without
  escaping, so a device named `Pad $(reboot)` or `Pad" ; reboot ; "` ran
  commands at every launch[^batocera-input]. `\`, `"`, `$` and `` ` ``
  are escaped inside the quotes: the launcher gets the same names.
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
* Batocera's implicit additions (`-emulator`/`-core` for netplay clients,
  `-monitor`, save-state arguments, `-lightgun`/`-wheel` flags) are not
  added to commands: an ES command only changes through its own
  placeholders.
* `%OPTION:<key>%` and `%RETROARCHCONFIG%` (the RetroArch decision[^decisions])
  belong to the options engine[^options]: inside the single pass, their
  value is `custom_features::expand_command` of the placeholder alone
  (for the game's own system), so its quoting and file are used and the
  inserted text is never scanned again.
* `%CONTROLLERSCONFIG%` (E12): `controllers::assign_players` is
  Batocera's player assignment (`INPUT P<n>PATH`, then `INPUT P<n>GUID` +
  `INPUT P<n>NAME`, then `INPUT P<n>NAME`, then the free joysticks in path
  order, holes filled from the last players)[^batocera-input]. **Integration
  point**: the input layer registers the configured joysticks with
  `controllers::set_provider`; until it does, there are none and the
  placeholder expands to `""`.
* Lean: Batocera computed the controllers and removed `/tmp/game.xml` on
  every launch; here a file is written only when its placeholder is in the
  command, and nothing is done otherwise.
* MiSTer mode: no command and no RetroArch option; the core choice goes
  into the MGL (below).
* Cost: one pass over the command and a few lookups per launch; one small
  write on `/tmp` per placeholder that needs a file. Off: none.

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
  watchers and save-state repository do not exist yet; the file cache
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
* The launcher itself reads no setting: the choice is built by
  `file_data`. `MiSTer.ini` is not touched[^decisions].
* Cost: one listing of the core's folder when a core is chosen; nothing
  otherwise.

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
  (`%CONTROLLERSCONFIG%` expanded first) and MiSTerStation starts once it
  ends. On a MiSTer the target is `load_core`ed before MiSTerStation takes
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
system. Cost: two settings lookups per call.

# G-3: multi-file and directory games

* `has_content_files()` and `get_content_files()` use the system model's
  multi-disc reading (`system_data::multi_disk`: the tracks of a `.cue` or
  `.gdi`, the files of a `.ccd`, the discs of a `.m3u`); a directory game
  lists its files.
* `delete_game_files()`: removes the game file and its content files, or
  the whole folder of a directory game. The media are left to the game
  list view, which keeps ES's check for media shared with another game
  (Batocera dropped it).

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
