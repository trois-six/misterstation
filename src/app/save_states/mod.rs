//! Batocera's save states, re-implemented from its behavior; not
//! part of RetroPie ES.
//!
//! * [`config`]: the layouts (`es_savestates.cfg`; Main_MiSTer's own on a
//!   MiSTer).
//! * [`state`]: one state, its copy / delete, and what a launch from it
//!   adds to the command.
//! * [`repository`]: the states of a system, listed from the folders.
//! * This module: the service the game lists use
//!   ([`hooks::SaveStates`](crate::app::views::gamelist::hooks::SaveStates),
//!   registered by [`register`]), the launch from a state, the
//!   `<command>` placeholders ([`LaunchPlaceholders`]), the end of a game
//!   ([`on_game_ended`]) and the SAVESTATES menu rows ([`add_menu_rows`]).
//!   The picker is `guis::gui_save_state`.
//!
//! Two modes, decided per game:
//!
//! * **Emulators** (ES's `<command>`): Batocera's behavior, with the
//!   layouts of `es_savestates.cfg` (no file, no save states; on a
//!   Batocera installation, Batocera's built-in RetroArch layout and its
//!   file copies around the game, [`prepare_launch`]). A launch
//!   from a state reaches the command through placeholders (ES
//!   commands are never changed): `%STATE_SLOT%`, `%STATE_FILE%`,
//!   `%AUTOSAVE%` and `%STATE_ARGS%` (Batocera's `emulatorlauncher`
//!   arguments).
//! * **MiSTer** (games launched as MiSTer cores): the states Main_MiSTer
//!   keeps in `/media/fat/savestates/<core>/` are listed, viewed, deleted
//!   and copied to a free slot (of four). Launching from a slot asks the
//!   launcher to type the core's load-state shortcut once the game runs
//!   (`mister::launcher::set_pending_state_load`, to verify on the device
//!   core by core).
//!
//! Free when unused: [`register`] stores one pointer. Nothing is read
//! until a game list asks whether the selected game has save states (one
//! `stat` of `es_savestates.cfg` per run, or one `stat` of the core's
//! save-state folder per core on a MiSTer); the folders are listed when
//! the picker opens or a Batocera theme shows `md_savestate` /
//! `{game:hasSaveState}`, again after a game. No thread, no timer.

pub mod config;
pub mod repository;
pub mod state;

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use self::config::SaveStateConfig;
use self::repository::SaveStateRepository;
use self::state::{
    LaunchArgs, RetroArchFiles, SLOT_AUTO, SLOT_NEW_GAME, SLOT_NONE, SaveState, SetupContext,
};
use crate::app::file_data::{FileData, FileDataRef, FileType, PlaceholderValue};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::guis::{gui_romm_saves, gui_save_state};
use crate::app::mister;
use crate::app::views::gamelist::hooks;
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::switch_component::SwitchComponent;
use crate::core::gui_component;
use crate::core::locale::{n_, tr};
use crate::core::system_conf;

// ---------------------------------------------------------------------------
// Layouts and repositories
// ---------------------------------------------------------------------------

thread_local! {
    /// The repositories made so far (`SystemData::getSaveStateRepository`),
    /// by system (and MiSTer core).
    static REPOSITORIES: RefCell<HashMap<String, Rc<RefCell<SaveStateRepository>>>> =
        RefCell::new(HashMap::new());
    /// MiSTer: whether each core's save-state folder exists.
    static MISTER_DIRS: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
    /// MiSTer: the core of each game asked about so far ([`mister_core`]),
    /// by path: its system, its core choice and the answer.
    static MISTER_CORES: RefCell<HashMap<String, MisterCore>> = RefCell::new(HashMap::new());
    /// The state the next launch of a game uses (Batocera's
    /// `LaunchGameOptions::saveStateInfo`): its path, the state.
    static PENDING: RefCell<Option<(String, SaveState)>> = const { RefCell::new(None) };
    /// The files the running game's launch changed (RetroArch layout of a
    /// Batocera installation): the game's path, them.
    static RETROARCH_FILES: RefCell<Option<(String, RetroArchFiles)>> = const { RefCell::new(None) };
    /// Tests: games with a `<mister>` spec are MiSTer games.
    #[cfg(test)]
    static FORCE_MISTER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Tests: Main_MiSTer's save-state folder.
    #[cfg(test)]
    static MISTER_ROOT: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Tests: the games [`launch_from`] launched.
    #[cfg(test)]
    static LAUNCHED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Main_MiSTer's save-state folder.
fn mister_root() -> String {
    #[cfg(test)]
    if let Some(root) = MISTER_ROOT.with(|r| r.borrow().clone()) {
        return root;
    }
    config::MISTER_SAVESTATES_DIR.to_owned()
}

/// Whether `source` is launched as a MiSTer core.
#[must_use]
pub fn is_mister_game(source: &FileData) -> bool {
    #[cfg(test)]
    if FORCE_MISTER.with(std::cell::Cell::get) {
        return source.get_system().get_mister_spec().is_some();
    }
    source.is_mister_launch()
}

/// MiSTer: the core whose save-state folder holds `source`'s states
/// (`CoreName2`: the core's name, the name of its `.rbf` without date);
/// `None` for games loaded directly (`.mra`, `.mgl`, `.rbf`), whose core
/// is not known before it runs.
///
/// Planned once per game and core choice for the session (not in
/// Batocera, whose answer is a lookup in memory): planning lists a 7z or
/// gzip archive and reads a zip's directory, and the list's save-state
/// icon, a Batocera theme's `md_savestate` and the help prompts ask for
/// every game shown or selected. The answer depends on the system's
/// `<mister>` spec, the game's path and archive members, and the core
/// choice, which is part of the key.
fn mister_core(source: &FileData) -> Option<String> {
    let system = source.get_system();
    let spec = system.get_mister_spec()?;
    let core_choice = source.get_core(true);
    let path = source.get_path();
    let cached = MISTER_CORES.with(|c| {
        c.borrow()
            .get(path)
            .filter(|e| e.system == system.get_name() && e.choice == core_choice)
            .map(|e| e.core.clone())
    });
    if let Some(core) = cached {
        return core;
    }
    let choice = mister::launcher::GameChoice {
        core: core_choice,
        ..Default::default()
    };
    // an archive Main cannot read: planned from its member, not extracted
    let rom = mister::unpack::planning_path(spec, Path::new(path));
    let plan =
        mister::launcher::plan_with(spec, &rom, mister::mgl::PathStyle::Absolute, &choice, None);
    let core = match plan {
        Ok(mister::spec::LaunchPlan::Mgl(mgl)) => {
            let file = mgl.rbf.rsplit('/').next().unwrap_or(&mgl.rbf);
            let name = mister::cores::rbf_base_name(file);
            (!name.is_empty()).then(|| name.to_owned())
        }
        _ => None,
    };
    MISTER_CORES.with(|c| {
        c.borrow_mut().insert(
            path.to_owned(),
            MisterCore {
                system: system.get_name().to_owned(),
                choice: choice.core,
                core: core.clone(),
            },
        )
    });
    core
}

/// An answer of [`mister_core`].
struct MisterCore {
    system: String,
    choice: String,
    core: Option<String>,
}

/// The layouts of a game's states and the repository key: the system's
/// (`getSaveStateConfigs`), or on a MiSTer its core's.
fn layouts(source: &FileData) -> (String, Vec<Rc<SaveStateConfig>>) {
    let system = source.get_system();
    if is_mister_game(source) {
        return match mister_core(source) {
            Some(core) => (
                format!("{}\u{1}{core}", system.get_name()),
                vec![Rc::new(SaveStateConfig::mister(&mister_root(), &core))],
            ),
            None => (String::new(), Vec::new()),
        };
    }
    let configs = config::get_save_state_configs(
        system.get_name(),
        system.get_emulators(),
        || system.get_default_emulator(),
        |emulator| system.get_default_core(emulator),
    );
    (system.get_name().to_owned(), configs)
}

/// The layout of the states `source` makes with this emulator and core
/// (RomM's save sync): the core's own, else the emulator's.
pub fn layout_for(source: &FileData, emulator: &str, core: &str) -> Option<SaveStateConfig> {
    let (_, configs) = layouts(source);
    configs
        .iter()
        .find(|c| c.emulator == emulator && c.core == core)
        .or_else(|| configs.iter().find(|c| c.emulator == emulator))
        // Batocera's built-in layout names no emulator: RetroArch's
        .or_else(|| {
            configs
                .iter()
                .find(|c| c.racommands && emulator == "libretro")
        })
        .map(|c| SaveStateConfig::clone(c))
}

/// Whether the next launch of `game` starts from a state the user chose.
pub fn is_state_chosen(game: &FileDataRef) -> bool {
    let source = game.get_source_file_data();
    PENDING.with(|p| {
        p.borrow()
            .as_ref()
            .is_some_and(|(path, _)| path == source.get_path())
    })
}

/// Forgets the folders listed: files changed in them (RomM's save sync).
pub fn forget_files() {
    REPOSITORIES.with(|r| r.borrow_mut().clear());
}

/// `getSaveStateRepository()` of a game's system: made (and its folders
/// listed) on first use.
fn repository(source: &FileData) -> Option<Rc<RefCell<SaveStateRepository>>> {
    // MiSTer: looked up by the core, its layout made only for a new one
    let mister_key = if is_mister_game(source) {
        let core = mister_core(source)?;
        let key = format!("{}\u{1}{core}", source.get_system().get_name());
        if let Some(repo) = REPOSITORIES.with(|r| r.borrow().get(&key).cloned()) {
            return Some(repo);
        }
        Some(key)
    } else {
        None
    };
    let (key, configs) = layouts(source);
    if configs.is_empty() {
        return None;
    }
    if mister_key.is_none()
        && let Some(repo) = REPOSITORIES.with(|r| r.borrow().get(&key).cloned())
    {
        return Some(repo);
    }
    let system = source.get_system();
    let repo = Rc::new(RefCell::new(SaveStateRepository::new(
        system.get_name(),
        configs,
    )));
    REPOSITORIES.with(|r| r.borrow_mut().insert(key, repo.clone()));
    Some(repo)
}

/// `SaveStateRepository::isEnabled(game)`: a game whose emulator keeps
/// save states (never in the image viewer).
pub fn is_enabled(game: &FileDataRef) -> bool {
    let source = game.get_source_file_data();
    let system = source.get_system();
    if system.is_image_viewer() {
        return false;
    }
    if is_mister_game(&source) {
        // a core with a known load-state shortcut, or whose folder exists
        return mister_core(&source).is_some_and(|core| {
            mister::launcher::state_load_keys(&core).is_some()
                || MISTER_DIRS.with(|d| {
                    *d.borrow_mut()
                        .entry(core.clone())
                        .or_insert_with(|| Path::new(&format!("{}/{core}", mister_root())).is_dir())
                })
        });
    }
    !layouts(&source).1.is_empty()
}

/// `hasSaveStates(game)`.
pub fn has_save_states(game: &FileDataRef) -> bool {
    let source = game.get_source_file_data();
    repository(&source).is_some_and(|r| r.borrow().has_save_states(source.get_path()))
}

/// `getSaveStates(game)`.
#[cfg(test)]
pub fn get_save_states(game: &FileDataRef) -> Vec<Rc<SaveState>> {
    let source = game.get_source_file_data();
    repository(&source).map_or_else(Vec::new, |r| {
        r.borrow().get_save_states(source.get_path(), None)
    })
}

/// The picker's view of a game's states.
pub struct GameStates {
    /// The states, as listed.
    pub states: Vec<Rc<SaveState>>,
    /// `supportsAutoSave()`.
    pub supports_auto_save: bool,
    /// `supportsIncrementalSaveStates()`.
    pub supports_incremental: bool,
    /// The game's emulator and core (`isActiveConfig`).
    pub emulator: String,
    pub core: String,
}

/// What [`crate::app::guis::gui_save_state`] shows of `game`.
pub fn game_states(game: &FileDataRef) -> GameStates {
    let source = game.get_source_file_data();
    let repo = repository(&source);
    let (states, auto, incremental) = repo.map_or((Vec::new(), false, false), |r| {
        let r = r.borrow();
        (
            r.get_save_states(source.get_path(), None),
            r.supports_auto_save(),
            r.supports_incremental_save_states(),
        )
    });
    let (emulator, core) = if is_mister_game(&source) {
        (
            "mister".to_owned(),
            mister_core(&source).unwrap_or_default(),
        )
    } else {
        (source.get_emulator(true), source.get_core(true))
    };
    GameStates {
        states,
        supports_auto_save: auto,
        supports_incremental: incremental,
        emulator,
        core,
    }
}

/// What lists a game's states away from the UI thread, while the game runs
/// (the web API): copied when the game starts, nothing listed then.
pub struct RunningStates {
    system: String,
    path: String,
    configs: Vec<SaveStateConfig>,
    emulator: String,
    core: String,
    /// Launching the game from a state loads it: on a MiSTer, only with a
    /// core whose load-state shortcut is known.
    pub can_load: bool,
}

/// [`RunningStates`] of `game`; `None` when it has no save states.
#[must_use]
pub fn running_states(game: &FileDataRef) -> Option<RunningStates> {
    if !is_enabled(game) {
        return None;
    }
    let source = game.get_source_file_data();
    let mister = is_mister_game(&source);
    let (emulator, core) = if mister {
        ("mister".to_owned(), mister_core(&source)?)
    } else {
        (source.get_emulator(true), source.get_core(true))
    };
    let configs = layouts(&source).1;
    Some(RunningStates {
        system: source.get_system().get_name().to_owned(),
        path: source.get_path().to_owned(),
        configs: configs.iter().map(|c| SaveStateConfig::clone(c)).collect(),
        can_load: !mister || mister::launcher::state_load_keys(&core).is_some(),
        emulator,
        core,
    })
}

impl RunningStates {
    /// The game's states, the newest first, without those of another
    /// emulator or core than the one running (upstream 35402df4). Lists
    /// the folders.
    #[must_use]
    pub fn list(&self) -> Vec<Rc<SaveState>> {
        let configs = self.configs.iter().cloned().map(Rc::new).collect();
        let repository = SaveStateRepository::new(&self.system, configs);
        let mut states = repository.get_save_states(&self.path, None);
        states.retain(|s| {
            s.slot >= SLOT_AUTO
                && s.config.as_ref().is_none_or(|c| {
                    c.emulator.is_empty() || c.is_active_config(&self.emulator, &self.core)
                })
        });
        states.sort_by_key(|s| std::cmp::Reverse(s.creation_date));
        states
    }
}

/// Deletes a state, renumbers the slots of its layout and lists the
/// folders again (the picker's Y).
pub fn delete_state(game: &FileDataRef, state: &SaveState) {
    let source = game.get_source_file_data();
    state.remove();
    if let Some(repo) = repository(&source) {
        repo.borrow_mut()
            .renumber_slots(source.get_path(), state.config.as_deref());
        repo.borrow_mut().refresh();
    }
}

/// Copies a state to the next free slot of its layout, then lists the
/// folders again (the picker's X). False when there is no free slot.
pub fn copy_state_to_free_slot(game: &FileDataRef, state: &SaveState) -> bool {
    let source = game.get_source_file_data();
    let Some(repo) = repository(&source) else {
        return false;
    };
    let slot = repo
        .borrow()
        .get_next_free_slot(source.get_path(), state.config.as_deref());
    if slot < 0 || !state.copy_to_slot(slot, false) {
        return false;
    }
    repo.borrow_mut().refresh();
    true
}

/// `getDefaultNewGameSaveState()`.
pub fn new_game_state() -> SaveState {
    SaveState::pseudo(SLOT_NEW_GAME)
}

/// `getDefaultAutoSaveSaveState()`.
pub fn new_auto_save_state() -> SaveState {
    SaveState::pseudo(SLOT_AUTO)
}

/// Forgets every repository and the parsed layouts (the next question
/// lists the folders again).
#[cfg(test)]
pub fn reset() {
    REPOSITORIES.with(|r| r.borrow_mut().clear());
    MISTER_DIRS.with(|d| d.borrow_mut().clear());
    MISTER_CORES.with(|c| c.borrow_mut().clear());
    PENDING.with(|p| p.borrow_mut().take());
    RETROARCH_FILES.with(|f| f.borrow_mut().take());
    config::reset();
}

// ---------------------------------------------------------------------------
// Launching
// ---------------------------------------------------------------------------

/// `SystemConf::getIncrementalSaveStates()`: INCREMENTAL SAVESTATES is
/// INCREMENT PER SAVE (`""`, Batocera's default; `1`, `auto`).
pub fn incremental_setting() -> bool {
    let value = system_conf::get("global.incrementalsavestates");
    value != "0" && value != "2"
}

/// `SystemConf::getIncrementalSaveStatesUseCurrentSlot()`: DO NOT
/// INCREMENT (`2`).
pub fn use_current_slot_setting() -> bool {
    system_conf::get("global.incrementalsavestates") == "2"
}

/// Launches `game` from `state` (the picker's callback, Batocera's
/// `LaunchGameOptions::saveStateInfo`): the state is kept for the launch
/// command and the end of the game; on a MiSTer a slot is loaded once the
/// core runs.
pub fn launch_from(game: &FileDataRef, state: SaveState) {
    let source = game.get_source_file_data();
    if is_mister_game(&source) {
        let load =
            (state.slot >= 1 && !state.file_name.is_empty()).then(|| mister::launcher::StateLoad {
                rom: source.get_path().into(),
                slot: state.slot as u32,
            });
        mister::launcher::set_pending_state_load(load);
    }
    PENDING.with(|p| *p.borrow_mut() = Some((source.get_path().to_owned(), state)));

    #[cfg(test)]
    {
        LAUNCHED.with(|l| l.borrow_mut().push(source.get_path().to_owned()));
    }
    #[cfg(not(test))]
    launch(game);
}

/// Launches `game` after the current event, from the center of the screen.
fn launch(game: &FileDataRef) {
    let game = game.clone();
    crate::core::window::defer(move || {
        let center = crate::core::math::Vec3::new(
            crate::core::renderer::get_screen_width() as f32 / 2.0,
            crate::core::renderer::get_screen_height() as f32 / 2.0,
            0.0,
        );
        // (the version of the game is chosen by now)
        crate::app::views::view_controller::get().launch_version(&game, center);
    });
}

/// The state a launch of `source` uses: the one chosen in the picker, else
/// the game's auto save (AUTO SAVE/LOAD on), else none.
fn launch_state(source: &FileData) -> SaveState {
    let chosen = PENDING.with(|p| {
        p.borrow()
            .as_ref()
            .filter(|(path, _)| path == source.get_path())
            .map(|(_, s)| s.clone())
    });
    if let Some(state) = chosen {
        return state;
    }
    if source.get_current_game_setting("autosave") == "1"
        && let Some(repo) = repository(source)
    {
        return repo.borrow().get_game_auto_save(
            source.get_path(),
            &source.get_emulator(true),
            &source.get_core(true),
        );
    }
    SaveState::pseudo(SLOT_NONE)
}

/// `setupSaveState(game, command)`: what a launch of `source` adds to the
/// command. Nothing for a game without save states.
pub fn launch_args(source: &FileData) -> LaunchArgs {
    // a MiSTer core gets its state through the launcher
    if is_mister_game(source) {
        return LaunchArgs::default();
    }
    let Some(repo) = repository(source) else {
        return LaunchArgs::default();
    };
    let state = launch_state(source);
    let ctx = setup_context(source, &state, &repo.borrow());
    state.setup_save_state(&ctx)
}

/// What `setupSaveState` needs to know of `source` and its states.
fn setup_context(source: &FileData, state: &SaveState, repo: &SaveStateRepository) -> SetupContext {
    SetupContext {
        other_emulator: state.config.as_ref().is_some_and(|c| {
            !c.is_active_config(&source.get_emulator(true), &source.get_core(true))
        }),
        supports_incremental: state.config.as_ref().map_or_else(
            || repo.supports_incremental_save_states(),
            |c| c.incremental,
        ),
        next_slot: repo.get_next_free_slot(source.get_path(), state.config.as_deref()),
        incremental_setting: incremental_setting(),
        use_current_slot: use_current_slot_setting(),
    }
}

/// Right before a command runs (Batocera does it while building the
/// command): the file copies of a launch from a state of Batocera's
/// built-in RetroArch layout (`SaveState::setup_retroarch_files`), undone
/// by [`on_game_ended`]. That layout exists on a Batocera installation
/// only, without `es_savestates.cfg`: elsewhere (plain ES mode, MiSTer)
/// and for every other layout, nothing is read or written.
///
/// Every launch of that layout first puts back the backups a game
/// interrupted left behind (`SaveState::restore_interrupted`),
/// the game's auto state telling where they are when this launch loads
/// no state of its own (the states are already in memory: no folder is
/// listed for that).
pub fn prepare_launch(game: &FileDataRef) {
    if !crate::core::installation::is_batocera() || config::is_enabled() {
        return;
    }
    let source = game.get_source_file_data();
    if is_mister_game(&source) {
        return;
    }
    let Some(repo) = repository(&source) else {
        return;
    };
    let state = launch_state(&source);
    if state.racommands() {
        state.restore_interrupted();
    } else {
        repo.borrow()
            .get_game_auto_save(
                source.get_path(),
                &source.get_emulator(true),
                &source.get_core(true),
            )
            .restore_interrupted();
        return;
    }
    let ctx = setup_context(&source, &state, &repo.borrow());
    let files = state.setup_retroarch_files(&ctx);
    RETROARCH_FILES.with(|f| {
        *f.borrow_mut() = files.map(|files| (source.get_path().to_owned(), files));
    });
}

/// The save-state placeholders of a game's `<command>`, computed on
/// the first one met (the folders are listed then) and kept for the
/// others.
///
/// | Placeholder | Value |
/// |---|---|
/// | `%STATE_SLOT%` | the slot the emulator loads from or saves into (Batocera's `-state_slot`), `""` when none |
/// | `%STATE_FILE%` | the state file to load, escaped for the shell (`-state_file`), `""` when none |
/// | `%AUTOSAVE%` | `1` (load the auto save), `0` (new game without it), `""` |
/// | `%STATE_ARGS%` | Batocera's arguments as its `emulatorlauncher` takes them: `-state_slot 2 -state_file "..."` |
pub struct LaunchPlaceholders<'a> {
    source: &'a FileData,
    args: RefCell<Option<LaunchArgs>>,
}

impl<'a> LaunchPlaceholders<'a> {
    /// The placeholders of a launch of `source` (the game itself, not a
    /// collection entry).
    pub fn new(source: &'a FileData) -> Self {
        Self {
            source,
            args: RefCell::new(None),
        }
    }

    fn with_args<R>(&self, f: impl FnOnce(&LaunchArgs) -> R) -> R {
        let mut args = self.args.borrow_mut();
        f(args.get_or_insert_with(|| launch_args(self.source)))
    }

    /// The value of placeholder `key` (without its `%`), `None` when it is
    /// not one of the save-state placeholders.
    pub fn value(&self, key: &str) -> Option<PlaceholderValue> {
        Some(match key {
            "STATE_SLOT" => PlaceholderValue::raw(
                self.with_args(|a| a.state_slot.map(|s| s.to_string()).unwrap_or_default()),
            ),
            "STATE_FILE" => self.with_args(|a| match a.state_file.as_deref() {
                Some(file) => PlaceholderValue::escaped_path(file).path(),
                None => PlaceholderValue::raw(String::new()).path(),
            }),
            "AUTOSAVE" => PlaceholderValue::raw(self.with_args(|a| {
                a.autosave
                    .map(|on| i32::from(on).to_string())
                    .unwrap_or_default()
            })),
            "STATE_ARGS" => self.with_args(|a| PlaceholderValue::pieces(a.to_pieces())),
            _ => return None,
        })
    }

    /// Whether the launch has save-state arguments (Batocera appends
    /// nothing otherwise).
    pub fn has_arguments(&self) -> bool {
        self.with_args(|a| a.state_slot.is_some() || a.autosave.is_some())
    }

    /// Batocera's text for [`value`](Self::value).
    #[cfg(test)]
    pub fn expand(&self, key: &str) -> Option<String> {
        self.value(key).map(|v| v.text())
    }

    /// Batocera's `-emulator` / `-core` change: the emulator and core a
    /// chosen state belongs to, when they are not the game's (the launch
    /// then uses their command). Lists the folders only when a state was
    /// chosen in the picker.
    pub fn emulator_core(&self) -> Option<(String, String)> {
        let chosen = PENDING.with(|p| {
            p.borrow()
                .as_ref()
                .is_some_and(|(path, _)| path == self.source.get_path())
        });
        if !chosen {
            return None;
        }
        self.with_args(|a| a.emulator_core.clone())
    }
}

/// The end of a game (`SaveState::onGameEnded`, then the repository's
/// `refresh`): the RetroArch layout's files put back ([`prepare_launch`]),
/// an incremental layout's slots renumbered, the folders listed again
/// when they were listed before. Nothing for a game without save states.
pub fn on_game_ended(game: &FileDataRef) {
    let source = game.get_source_file_data();
    let chosen = PENDING.with(|p| {
        let mut p = p.borrow_mut();
        match p.as_ref() {
            Some((path, _)) if path == source.get_path() => p.take().map(|(_, s)| s),
            _ => None,
        }
    });

    // the RetroArch layout's files put back (`SaveState::onGameEnded`)
    let files = RETROARCH_FILES.with(|f| {
        let mut f = f.borrow_mut();
        match f.as_ref() {
            Some((path, _)) if path == source.get_path() => f.take().map(|(_, files)| files),
            _ => None,
        }
    });
    if let Some(files) = files {
        files.on_game_ended();
    }

    if is_mister_game(&source) {
        // a first state may have created the core's folder
        if let Some(core) = mister_core(&source) {
            MISTER_DIRS.with(|d| d.borrow_mut().remove(&core));
        }
    }

    let (key, configs) = layouts(&source);
    if configs.is_empty() {
        return;
    }
    let Some(repo) = REPOSITORIES.with(|r| r.borrow().get(&key).cloned()) else {
        return;
    };

    let state = chosen.or_else(|| {
        (source.get_current_game_setting("autosave") == "1").then(|| {
            repo.borrow().get_game_auto_save(
                source.get_path(),
                &source.get_emulator(true),
                &source.get_core(true),
            )
        })
    });
    if let Some(config) = state.and_then(|s| s.config).filter(|c| c.incremental) {
        repo.borrow_mut()
            .renumber_slots(source.get_path(), Some(&config));
    }
    repo.borrow_mut().refresh();
}

// ---------------------------------------------------------------------------
// The game list service
// ---------------------------------------------------------------------------

/// The save-state service registered with the game lists.
struct Service;

impl hooks::SaveStates for Service {
    fn is_enabled(&self, game: &FileDataRef) -> bool {
        game.get_type() == FileType::Game && is_enabled(game)
    }

    fn show(&self, game: &FileDataRef) {
        let shown = game.clone();
        // RomM: the states of the other devices first
        if !gui_romm_saves::sync_then(game, move || gui_save_state::open(&shown)) {
            gui_save_state::open(game);
        }
    }

    /// SHOW SAVESTATE MANAGER (`savestates`): always (`1`), or when
    /// the game has states (`2`).
    fn launch(&self, game: &FileDataRef) -> bool {
        let mode = game.get_current_game_setting("savestates");
        if mode != "1" && mode != "2" {
            return false;
        }
        // RomM: the states of the other devices first
        let synced = game.clone();
        if gui_romm_saves::sync_then(game, move || {
            if !Self.launch(&synced) {
                launch(&synced);
            }
        }) {
            return true;
        }
        if mode == "1" || (mode == "2" && has_save_states(game)) {
            gui_save_state::open(game);
            return true;
        }
        false
    }

    fn has_save_states(&self, game: &FileDataRef) -> bool {
        has_save_states(game)
    }
}

/// Registers the save-state service with the game lists (once, at
/// startup): the X / L3 action, the picker before a launch, `md_savestate`
/// and `{game:hasSaveState}`.
pub fn register() {
    hooks::set_save_states(Some(Rc::new(Service)));
}

// ---------------------------------------------------------------------------
// Menu rows
// ---------------------------------------------------------------------------

/// Batocera's SAVESTATES group (GAME SETTINGS; OTHER SETTINGS here until
/// that menu is always there): AUTO SAVE/LOAD and INCREMENTAL SAVESTATES
/// with `es_savestates.cfg`, SHOW SAVESTATE MANAGER also on a MiSTer.
/// Nothing without save states.
pub fn add_menu_rows(s: &mut GuiSettings) {
    let emulators = config::is_enabled();
    let on_mister = mister::framebuffer::is_mister();
    if !emulators && !on_mister {
        return;
    }

    s.add_group(tr("SAVESTATES"));

    if emulators {
        // AUTO SAVE/LOAD
        let autosave_enabled = gui_component::make(SwitchComponent::new(false));
        autosave_enabled
            .borrow_mut()
            .set_state(system_conf::get("global.autosave") == "1");
        s.add_with_description(
            tr("AUTO SAVE/LOAD"),
            tr("Load latest savestate on game launch and save state when exiting game."),
            Some(autosave_enabled.clone()),
            None,
            false,
            false,
        );
        s.add_save_func(move || {
            system_conf::set(
                "global.autosave",
                if autosave_enabled.borrow().get_state() {
                    "1"
                } else {
                    ""
                },
            );
        });

        // INCREMENTAL SAVESTATES (Batocera: "Don't use 1 -> 1 is YES,
        // auto too")
        let incremental = OptionListComponent::<String>::new(tr("INCREMENTAL SAVESTATES"), false);
        {
            let current = system_conf::get("global.incrementalsavestates");
            let mut list = incremental.borrow_mut();
            let values = [
                (n_("INCREMENT PER SAVE"), ""),
                (n_("INCREMENT SLOT"), "0"),
                (n_("DO NOT INCREMENT"), "2"),
            ];
            let found = values.iter().any(|(_, v)| *v == current);
            for (i, (name, value)) in values.iter().enumerate() {
                list.add(
                    tr(name),
                    (*value).to_owned(),
                    *value == current || (!found && i == 0),
                );
            }
        }
        s.add_with_label(tr("INCREMENTAL SAVESTATES"), incremental.clone());
        s.add_save_func(move || {
            system_conf::set(
                "global.incrementalsavestates",
                &incremental.borrow().get_selected(),
            );
        });
    }

    // SHOW SAVE STATES
    let show = OptionListComponent::<String>::new(tr("SHOW SAVESTATE MANAGER"), false);
    {
        let current = system_conf::get("global.savestates");
        let mut list = show.borrow_mut();
        let values = [
            (n_("NO"), "auto"),
            (n_("ALWAYS"), "1"),
            (n_("IF NOT EMPTY"), "2"),
        ];
        let found = values.iter().any(|(_, v)| *v == current);
        for (i, (name, value)) in values.iter().enumerate() {
            list.add(
                tr(name),
                (*value).to_owned(),
                *value == current || (!found && i == 0),
            );
        }
    }
    s.add_with_description(
        tr("SHOW SAVESTATE MANAGER"),
        tr("Display savestate manager before launching a game."),
        Some(show.clone()),
        None,
        false,
        false,
    );
    s.add_save_func(move || {
        system_conf::set("global.savestates", &show.borrow().get_selected());
    });
}

/// Tests: makes games with a `<mister>` spec MiSTer games, their states
/// under `root`.
#[cfg(test)]
pub(crate) fn set_mister_for_tests(root: Option<&str>) {
    FORCE_MISTER.with(|f| f.set(root.is_some()));
    MISTER_ROOT.with(|r| *r.borrow_mut() = root.map(str::to_owned));
}

/// Tests: the games launched from a state since the last call.
#[cfg(test)]
pub(crate) fn take_launched_for_tests() -> Vec<String> {
    LAUNCHED.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

/// Tests: the state kept for the next launch.
#[cfg(test)]
pub(crate) fn pending_for_tests() -> Option<(String, SaveState)> {
    PENDING.with(|p| p.borrow().clone())
}
