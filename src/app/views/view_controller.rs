//! Port of `es-app/src/views/ViewController.{h,cpp}`: used to smoothly
//! transition the camera between multiple views (e.g. from system to
//! system, from gamelist to gamelist).
//!
//! # Design
//!
//! ES reaches the controller through `ViewController::get()` from
//! everywhere, including code the controller itself is running (a gamelist
//! view's input calls `ViewController::get()->goToNextGameList()`). Here the
//! controller is shared as `Rc<ViewController>` and every method takes
//! `&self`: its state lives in per-field `Cell` / `RefCell`s whose borrows
//! never span a call into another component, so re-entrant calls are safe.
//!
//! * The window stack holds a thin [`GuiComponent`] ([`get_gui`]) that
//!   forwards to the controller; `mWindow->peekGui() == this` compares its
//!   id.
//! * The controller's own animations (ES's `GuiComponent` slots) are kept
//!   in [`AnimationSlots`]: a controller is taken out of its slot while it
//!   advances, so its finished callback (which calls the controller back,
//!   e.g. `setAnimation` again or `launchGame`) runs with nothing borrowed,
//!   exactly where ES runs it.
//! * The camera and the fade are `Rc<Cell<_>>`s shared with
//!   `MoveCameraAnimation` / `LaunchAnimation`.
//! * `mGameListViews` (a `std::map` keyed by `SystemData*`) is a vector
//!   kept sorted by the systems' addresses, which is the map's order.
//! * The views call the controller from their input handlers, where they
//!   are borrowed: they queue those calls with `window::defer` (see
//!   `gamelist::i_game_list_view`). A view reloading itself goes through
//!   [`ViewController::request_reload_game_list_view`], served right after
//!   `onFileChanged` returns (so `launch` sees the new view like ES) or
//!   after the current event otherwise. Calls into a view that is busy
//!   (borrowed further up the stack) are deferred the same way.
//!
//! # Batocera
//!
//! Batocera's controller behavior is the default (see
//! `docs/porting/batocera-views.md`):
//! * transitions: `TransitionStyle` `auto` (the theme's
//!   `defaultTransition`, else `slide`) and `fade & slide`
//!   ([`view_transition_style`]); the game launch effect follows
//!   `GameTransitionStyle` ([`game_transition_style`]: `fast fade`,
//!   `fast slide`), shows the game's launch splash and warns before
//!   launching a file the emulator cannot read;
//! * start: `StartupSystem` `lastsystem` ([`save_state`]),
//!   `StartupOnGameList`;
//! * the gamelist views are made when first shown unless `PreloadUI`;
//!   their type honors the theme's default and custom views and the
//!   per-system view style;
//! * F5 reloads everything, an unconfigured pad opens the input
//!   configuration, the right stick changes the volume;
//! * UPDATE GAMELISTS ([`reload_all_games`]).

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::{Rc, Weak};

use super::hold_shortcuts::{self, HoldStep, PendingHold, Shortcut};
use crate::app::animations::launch_animation::LaunchAnimation;
use crate::app::animations::move_camera_animation::MoveCameraAnimation;
use crate::app::file_data::netplay::{self, LaunchGameOptions};
use crate::app::file_data::{FileChangeType, FileDataRef, FileType};
use crate::app::gamelist::UpdateGamelists;
use crate::app::guis::gui_game_versions;
use crate::app::guis::gui_menu::GuiMenu;
use crate::app::system_data::{self, SystemData, SystemDataRef};
use crate::app::views::artwork_prefetch::{self, ArtworkPrefetch};
use crate::app::views::gamelist::basic_game_list_view::BasicGameListView;
use crate::app::views::gamelist::carousel_game_list_view::CarouselGameListView;
use crate::app::views::gamelist::detailed_game_list_view::DetailedGameListView;
use crate::app::views::gamelist::grid_game_list_view::GridGameListView;
use crate::app::views::gamelist::hooks;
use crate::app::views::gamelist::i_game_list_view::IGameListViewRef;
use crate::app::views::gamelist::video_game_list_view::VideoGameListView;
use crate::app::views::system_view::SystemView;
use crate::app::views::ui_mode_controller;
use crate::app::{collection_system_manager, mister, personal_home, volume_control};
use crate::core::animations::{Animation, AnimationController, FinishedCallback, LambdaAnimation};
use crate::core::audio_manager;
use crate::core::backend::keycodes::{SDLK_F3, SDLK_F5, SDLK_F9, SDLK_LALT, SDLK_RETURN};
use crate::core::components::image_component;
use crate::core::gui_component::{
    self, ComponentId, ComponentRef, GuiComponent, GuiComponentBase, MAX_ANIMATIONS,
};
use crate::core::guis::gui_detect_device::GuiDetectDevice;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig, InputType};
use crate::core::locale::tr;
use crate::core::math::{self, Transform, Vec2, Vec3};
use crate::core::mouse::{self, HitTest};
use crate::core::resources::{resource_manager, texture_resource};
use crate::core::text_to_speech;
use crate::core::theme_data::{self, ThemeData};
use crate::core::utils::file_system_util;
use crate::core::{power_saver, renderer, scripting, settings, system_conf, window};

/// `ViewController::ViewMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Nothing,
    StartScreen,
    SystemSelect,
    GameList,
}

/// `ViewController::GameListViewType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameListViewType {
    Automatic,
    Basic,
    Detailed,
    Grid,
    Video,
    /// Batocera's `GAMECAROUSEL`.
    GameCarousel,
}

/// `ViewController::State`.
#[derive(Clone)]
pub struct State {
    pub viewing: ViewMode,
    system: Option<SystemDataRef>,
}

impl State {
    /// `getSystem()`: only valid while viewing a gamelist or the system
    /// select (ES asserts).
    pub fn get_system(&self) -> SystemDataRef {
        assert!(matches!(
            self.viewing,
            ViewMode::GameList | ViewMode::SystemSelect
        ));
        self.system.clone().expect("state has a system")
    }

    /// The system of the state, if any (Batocera's `getSystem()` without
    /// ES's assertion: `nullptr` there).
    pub fn system(&self) -> Option<&SystemDataRef> {
        self.system.as_ref()
    }
}

/// The animation slots of the controller (`GuiComponent::mAnimationMap`),
/// usable re-entrantly from the finished callbacks (see the module docs).
#[derive(Default)]
struct AnimationSlots {
    slots: [RefCell<Option<AnimationController>>; MAX_ANIMATIONS],
}

impl AnimationSlots {
    /// `setAnimation`: the old controller (and its finished callback) is
    /// dropped after the new one is installed, like ES.
    fn set(
        &self,
        slot: usize,
        animation: Box<dyn Animation>,
        delay: i32,
        finished_callback: Option<FinishedCallback>,
        reverse: bool,
    ) {
        let old = self.slots[slot].replace(Some(AnimationController::new(
            animation,
            delay,
            finished_callback,
            reverse,
        )));
        drop(old);
    }

    /// `stopAnimation`: the finished callback runs.
    fn stop(&self, slot: usize) -> bool {
        let old = self.slots[slot].take();
        let stopped = old.is_some();
        drop(old);
        stopped
    }

    /// `cancelAnimation`: the finished callback does not run.
    fn cancel(&self, slot: usize) -> bool {
        match self.slots[slot].take() {
            Some(mut a) => {
                a.remove_finished_callback();
                true
            }
            None => false,
        }
    }

    /// `advanceAnimation`.
    fn advance(&self, slot: usize, time: i32) -> bool {
        let Some(mut anim) = self.slots[slot].take() else {
            return false;
        };
        if anim.update(time) {
            // mAnimationMap[slot] = NULL; delete anim;
            drop(anim);
        } else {
            *self.slots[slot].borrow_mut() = Some(anim);
        }
        true
    }

    /// `isAnimationPlaying`.
    fn is_playing(&self, slot: usize) -> bool {
        self.slots[slot].borrow().is_some()
    }

    /// What is left of the animation playing in `slot`, in milliseconds
    /// (0 for none).
    fn time_left(&self, slot: usize) -> u32 {
        self.slots[slot].borrow().as_ref().map_or(0, |a| {
            u32::try_from(a.get_animation().get_duration() - a.get_time()).unwrap_or(0)
        })
    }
}

/// `class ViewController : public GuiComponent`.
pub struct ViewController {
    weak_self: Weak<ViewController>,
    /// The id of the window stack's forwarder (`this` for `peekGui()`).
    gui_id: Cell<Option<ComponentId>>,

    current_view: RefCell<Option<ComponentRef>>,
    /// `std::map<SystemData*, std::shared_ptr<IGameListView>>`, sorted by
    /// the systems' addresses.
    game_list_views: RefCell<Vec<(SystemDataRef, IGameListViewRef)>>,
    system_list_view: RefCell<Option<Rc<RefCell<SystemView>>>>,
    /// `mChildren`: the system view and the gamelist views (`addChild`).
    children: RefCell<Vec<ComponentRef>>,

    camera: Rc<Cell<Transform>>,
    fade_opacity: Rc<Cell<f32>>,
    lock_input: Cell<bool>,
    /// Batocera's `mAltPressed` (upstream 9f961039): the left Alt key is
    /// held.
    alt_pressed: Cell<bool>,
    /// Degauss's hold shortcuts (not in ES): the press of a face button
    /// held back while it may become a one-second hold
    /// ([`hold_shortcuts`]).
    hold: Cell<Option<PendingHold>>,
    /// Degauss's nearby artwork, only while its option is on.
    prefetch: RefCell<Option<ArtworkPrefetch>>,
    /// MiSTer's menu core (not in ES): the `slide` transition playing, from
    /// the camera's place to its target (the views' places): the views
    /// are a camera group (`views_page`).
    slide: Cell<Option<(Vec3, Vec3)>>,

    state: RefCell<State>,

    animations: AnimationSlots,
    /// Views that asked to be reloaded (`reloadGameListView(this, theme)`).
    pending_reloads: RefCell<Vec<(ComponentId, bool)>>,
    /// Not in ES (the views' assets loaded visible first): a view
    /// transition was just started; its first frame draws what it shows
    /// loaded (see `render`).
    transition_fresh: Cell<bool>,
}

thread_local! {
    /// `ViewController::sInstance`, and its forwarder on the window stack.
    static INSTANCE: RefCell<Option<(Rc<ViewController>, ComponentRef)>> =
        const { RefCell::new(None) };
}

/// `ViewController::init(window)`, followed by ES `main`'s
/// `window.pushGui(ViewController::get())`: the controller's forwarder
/// ([`get_gui`]) becomes the bottom of the window stack.
pub fn init() {
    let gui = INSTANCE.with(|i| {
        assert!(i.borrow().is_none());
        let vc = ViewController::new();
        let gui: ComponentRef = gui_component::make(ViewControllerGui {
            base: GuiComponentBase::new(),
            vc: vc.clone(),
        });
        vc.gui_id.set(Some(gui.borrow().id()));
        *i.borrow_mut() = Some((vc, gui.clone()));
        gui
    });
    window::push_gui(gui);
}

/// `ViewController::get()`.
pub fn get() -> Rc<ViewController> {
    INSTANCE.with(|i| {
        i.borrow()
            .as_ref()
            .map(|(vc, _)| vc.clone())
            .expect("ViewController::init not called")
    })
}

/// The controller as a GUI of the window stack (`window.pushGui(
/// ViewController::get())`).
#[cfg(test)]
pub fn get_gui() -> ComponentRef {
    INSTANCE.with(|i| {
        i.borrow()
            .as_ref()
            .map(|(_, gui)| gui.clone())
            .expect("ViewController::init not called")
    })
}

/// `delete ViewController::get()`: takes the controller off the window
/// stack and drops the singleton (its views go with the last references
/// to them).
pub fn deinit() {
    let instance = INSTANCE.with(|i| i.borrow_mut().take());
    if let Some((_, gui)) = &instance {
        window::remove_gui(gui.borrow().id());
    }
    drop(instance);
}

/// `ViewController::get()->ReloadAndGoToStart()`.
pub fn reload_and_go_to_start() {
    get().reload_and_go_to_start();
}

/// Whether the controller exists (`ViewController::get() != nullptr`).
pub fn is_initialized() -> bool {
    INSTANCE.with(|i| i.borrow().is_some())
}

/// Whether the power saver asks for instant transitions.
fn power_saver_instant() -> bool {
    settings::get_string("PowerSaverMode") == "instant"
}

/// Batocera's view transition, between the system view and the
/// gamelists: `TransitionStyle`, where `auto` (or an empty value) is the
/// `<theme defaultTransition>` of `theme` when it has one, else `slide`;
/// `fade & slide` is `slide`; the `instant` power saver forces `instant`.
/// The result is `fade`, `slide` or anything else for `instant`.
pub fn view_transition_style(theme: Option<&ThemeData>) -> String {
    let mut transition_style = settings::get_string("TransitionStyle");

    // check <theme defaultTransition> value
    if (transition_style.is_empty() || transition_style == "auto")
        && let Some(default_transition) = theme.map(ThemeData::default_transition)
        && !default_transition.is_empty()
        && default_transition != "auto"
    {
        transition_style = default_transition.to_owned();
    }

    if power_saver_instant() {
        transition_style = "instant".to_owned();
    }

    if transition_style == "fade & slide" || transition_style == "auto" {
        transition_style = "slide".to_owned();
    }
    transition_style
}

/// Batocera's game launch effect: `GameTransitionStyle`, where `auto`
/// (or empty) follows `TransitionStyle`, whose `auto` is `fast slide`;
/// `fade & slide` is `slide`; the `instant` power saver forces `instant`.
/// The result is `fade`, `fast fade`, `slide`, `fast slide` or anything
/// else for `instant`.
pub fn game_transition_style() -> String {
    let mut transition_style = settings::get_string("GameTransitionStyle");
    if transition_style.is_empty() || transition_style == "auto" {
        transition_style = settings::get_string("TransitionStyle");
    }

    if transition_style == "auto" || transition_style.is_empty() {
        transition_style = "fast slide".to_owned();
    }

    if power_saver_instant() {
        transition_style = "instant".to_owned();
    }

    if transition_style == "fade & slide" {
        transition_style = "slide".to_owned();
    }
    transition_style
}

/// The durations (out, back in) of the launch effect `transition_style`
/// ([`game_transition_style`]) and whether it fades instead of zooming.
/// Batocera's BIOS test of `checkLaunchOptions`, on a Batocera
/// installation only: with CHECK BIOS FILES BEFORE RUNNING A GAME and
/// `batocera-systems`, whether the game's system misses a BIOS file
/// (`batocera-systems --filter <system>`, run on the UI thread as Batocera
/// does).
///
/// Batocera bug fixed: Batocera looked the files up under the name of the
/// system the game was shown in, so a game launched from a collection
/// (favorites, last played...) was never checked; the game's own system
/// is both the filter and the name looked up.
fn missing_bios_at_launch(game: &FileDataRef) -> bool {
    use crate::app::api_system::{self, ScriptId};
    if !crate::core::installation::is_batocera()
        || !settings::get_bool("CheckBiosesAtLaunch")
        || !api_system::is_scripting_supported(ScriptId::BiosInformation)
    {
        return false;
    }
    let system = game.get_source_file_data().get_system();
    api_system::has_missing_bios(system.get_name())
}

/// MiSTer: Batocera's BIOS warning, when the core `game` is launched on
/// misses a file it cannot start without (`mister::bios`), with the files;
/// `None` otherwise, or without CHECK BIOS FILES BEFORE RUNNING A GAME.
fn mister_missing_bios_warning(game: &FileDataRef) -> Option<String> {
    let source = game.get_source_file_data();
    if !source.is_mister_launch() || !settings::get_bool("CheckBiosesAtLaunch") {
        return None;
    }
    let system = source.get_system();
    let spec = system.get_system_env_data().mister.as_ref()?;
    if !mister::bios::knows(&spec.system) {
        return None;
    }
    // what cannot be planned fails at the launch, with its own message
    let mister::spec::LaunchPlan::Mgl(mgl) = source.plan_mister_launch()?.ok()? else {
        return None;
    };
    let rom = Path::new(source.get_path());
    let query = mister::bios::Query::launch(spec, &mgl, rom)?;
    let missing = mister::bios::missing(&mister::game_drives::Layout::current(), &query);
    if missing.is_empty() {
        return None;
    }
    let files: Vec<&str> = missing.iter().map(|m| m.path.as_str()).collect();
    log::warn!(
        "MiSTer: \"{}\" misses {}",
        system.get_name(),
        files.join(", ")
    );
    Some(missing_bios_text(&files))
}

/// Batocera's text of the BIOS warning, with the files it speaks of.
fn missing_bios_text(files: &[&str]) -> String {
    format!(
        "{}\n\n{}",
        tr(
            "WARNING: THE SYSTEM HAS MISSING BIOS FILE(S) AND THE GAME MAY NOT WORK CORRECTLY.\nDO YOU WANT TO LAUNCH IT ANYWAY?"
        ),
        files.join("\n")
    )
}

/// MiSTer: the warning shown before launching `game` when its system sets
/// core options at every launch (`<option>`s of its `<mister>`: the Neo
/// Geo's "System Type") and the installed Main_MiSTer is too old to apply
/// them (`mister::launcher::options_ignored_by_main`); `None` otherwise.
/// Main's version is read only for such a system.
fn mister_ignored_options_warning(game: &FileDataRef) -> Option<String> {
    let source = game.get_source_file_data();
    if !source.is_mister_launch() {
        return None;
    }
    let system = source.get_system();
    let spec = system.get_system_env_data().mister.as_ref()?;
    if !spec.options.iter().any(|o| !o.default) {
        return None;
    }
    let version = mister::launcher::installed_main_version();
    let ignored = mister::launcher::options_ignored_by_main(spec, version.as_deref());
    if ignored.is_empty() {
        return None;
    }
    log::warn!(
        "MiSTer: Main_MiSTer {} ignores the options of \"{}\" (needs {} or newer)",
        version.as_deref().unwrap_or("?"),
        system.get_name(),
        mister::launcher::MAIN_WITH_MGL_OPTIONS
    );
    Some(ignored_options_text(&ignored))
}

/// The text of [`mister_ignored_options_warning`]: the options (`name:
/// value`, one per line) between the warning and the question.
fn ignored_options_text(ignored: &[&mister::mgl::MglOption]) -> String {
    let options: Vec<String> = ignored
        .iter()
        .map(|o| format!("{}: {}", o.name, o.value))
        .collect();
    format!(
        "{}\n{}\n{}\n{}",
        tr(
            "WARNING: MAIN_MISTER IS TOO OLD TO SET THIS SYSTEM'S CORE OPTIONS. THE GAME WILL START WITH THE OPTIONS SAVED IN THE CORE'S MENU INSTEAD OF:"
        ),
        options.join("\n"),
        tr("UPDATE MAIN_MISTER (SYSTEM SETTINGS > UPDATES) TO VERSION 20261203 OR NEWER."),
        tr("DO YOU WANT TO LAUNCH IT ANYWAY?")
    )
}

fn launch_durations(transition_style: &str) -> (i32, i32, bool) {
    match transition_style {
        "fade" => (800, 800, true),
        // Halve the duration for fast fade
        "fast fade" => (400, 800, true),
        "slide" => (1500, 600, false),
        // Halve the duration for fast slide
        "fast slide" => (750, 600, false),
        // instant: the slide in 10 ms each way
        _ => (10, 10, false),
    }
}

/// Batocera's `ViewController::onThemeChanged(theme)`: `theme` becomes the
/// theme of the whole UI (its `menu` view styles the menus, its `screen`
/// view's extras cover every screen, `ThemeData::setDefaultTheme`) and
/// the window drops what it built from the previous one.
pub fn on_theme_changed(theme: &Rc<ThemeData>) {
    // the renderers draw as Batocera's with a `batocera` theme, as ES's
    // with a RetroPie one: decided here, once per theme load, before the
    // views lay out their vertices
    renderer::set_batocera_rendering(theme.is_batocera());
    // and the text with Batocera's fallback fonts, before the window gets
    // its default fonts again
    crate::core::resources::font::set_batocera_theme_fonts(theme.is_batocera());
    theme_data::menu::set_default_theme(Some(theme.clone()));
    window::on_theme_changed(Some(theme));
}

/// The UI theme after the systems (re)loaded their themes: Batocera's
/// first system with a theme, at startup and on every reload. Nothing
/// without systems.
pub fn apply_ui_theme() {
    if let Some(system) = system_data::with_system_vector(|v| v.first().cloned()) {
        on_theme_changed(&system.get_theme());
    }
}

/// MiSTer: the box shown instead of a launch while a system update waits
/// for a restart (`mister::launcher::reboot_pending`): RESTART NOW quits
/// like the quit menu's RESTART SYSTEM (game lists saved, then init
/// restarts the board).
pub fn offer_restart_for_update() {
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        tr("A SYSTEM UPDATE NEEDS A RESTART BEFORE GAMES CAN BE LAUNCHED.\nRESTART NOW?"),
        tr("RESTART NOW"),
        Some(Rc::new(crate::app::guis::gui_menu::reboot_system)),
        tr("CANCEL"),
        None,
        "",
        None,
    )));
}

/// MiSTer: the box shown instead of a launch while a system update runs
/// (UPDATES): no core loads while the update writes the cores and
/// Main_MiSTer. The restart flag ([`offer_restart_for_update`]) covers the
/// moment Main_MiSTer is replaced; this tells the user before.
pub fn refuse_launch_during_update() {
    window::push_gui(gui_component::make(GuiMsgBox::new(tr(
        "AN UPDATE IS RUNNING: GAMES CAN BE LAUNCHED ONCE IT HAS ENDED.",
    ))));
}

/// MiSTer: whether a system update runs (always false without the system
/// menus).
fn mister_update_running() -> bool {
    #[cfg(any(feature = "mister-system", test))]
    {
        crate::app::guis::mister::updates::update_running()
    }
    #[cfg(not(any(feature = "mister-system", test)))]
    {
        false
    }
}

/// Batocera's `ViewController::saveState`: with `StartupSystem` set
/// to `lastsystem`, remembers the system shown (`LastSystem`) and saves the
/// settings when it changed. Called at exit and, so that a MiSTer switched
/// off while a core runs still restarts on it, when a game is launched.
pub fn save_state() {
    if settings::get_string("StartupSystem") != "lastsystem" {
        return;
    }
    let Some(vc) = INSTANCE.with(|i| i.borrow().as_ref().map(|(vc, _)| vc.clone())) else {
        return;
    };

    let active_system = match vc.state.borrow().viewing {
        ViewMode::GameList => vc.state.borrow().system.clone(),
        ViewMode::SystemSelect => vc
            .system_list_view
            .borrow()
            .as_ref()
            .and_then(|sv| sv.try_borrow().ok().map(|sv| sv.get_selected_system())),
        _ => None,
    };

    if let Some(active_system) = active_system
        && settings::get_string("LastSystem") != active_system.get_name()
    {
        settings::set_string("LastSystem", active_system.get_name());
        settings::save_file();
    }
}

/// Batocera's `reloadAllGames` (UPDATE GAMELISTS): runs after the
/// current event, as the menus and the views calling it go away: closes
/// every GUI, rebuilds the controller, the collections and the systems
/// from the files (`update_gamelists`: the gamelists are read and their
/// ROMs checked, see [`UpdateGamelists`]), and returns to the same system
/// and view.
pub fn reload_all_games(update_gamelists: bool) {
    window::defer(move || reload_all_games_now(update_gamelists, false));
}

/// [`reload_all_games`] with Batocera's `doCallExternalTriggers`
/// (`reloadAllGames(window, true, true[, updateGameLists])`: UPDATE
/// GAMELISTS, the web API's `/reloadgames`, an ejected drive, the storage
/// requests): on a Batocera installation, `batocera-preupdate-gamelists-hook`
/// runs (when installed) once the views are gone and before the systems
/// are read again.
pub fn reload_all_games_with_triggers(update_gamelists: bool) {
    window::defer(move || reload_all_games_now(update_gamelists, true));
}

/// `callBatoceraPreGameListsHook()` when `isScriptingSupported(
/// BATOCERAPREGAMELISTSHOOK)`, on a Batocera installation: the script
/// runs the `preupdate-gamelists-*` hooks of packages (such as the
/// store's), waited for on the UI thread as Batocera does.
fn call_external_triggers() {
    use crate::app::api_system::{self, ScriptId};
    if crate::core::installation::is_batocera()
        && api_system::is_scripting_supported(ScriptId::BatoceraPreGamelistsHook)
    {
        api_system::execute_script("batocera-preupdate-gamelists-hook");
    }
}

/// [`reload_all_games`], now.
fn reload_all_games_now(update_gamelists: bool, external_triggers: bool) {
    if !is_initialized() {
        return;
    }

    // files added or removed since are seen
    file_system_util::reset_exists_cache();
    file_system_util::reset_directory_cache();
    let _update = update_gamelists.then(UpdateGamelists::begin);

    let vc = get();
    let view_mode = vc.get_state().viewing;
    let system_name = vc.get_selected_system().map(|s| s.get_name().to_owned());
    drop(vc);

    window::close_splash_screen();
    window::render_loading_screen(tr("Loading..."), -1.0, 255);

    crate::app::guis::gui_settings::delete_guis_above_view_controller();
    deinit();
    window::flush_deferred();

    // call external triggers
    if external_triggers {
        call_external_triggers();
    }

    // Batocera's order: the new controller exists when the collection
    // manager is deleted (`CollectionSystemManager::init` deletes the old
    // one, whose destructor takes the custom collections' view out of
    // `ViewController::get()`)
    init();
    collection_system_manager::deinit();
    collection_system_manager::init();
    // ES bug fixed: no system left (the drive or the share is gone)
    // left a controller without a system; the error is shown as at
    // startup, with QUIT
    if !crate::app::es_main::reload_system_config_file() {
        return;
    }
    apply_ui_theme();

    let vc = get();
    let system = system_name.and_then(|name| {
        system_data::system_vector()
            .into_iter()
            .find(|s| s.get_name() == name)
    });
    match (system, view_mode) {
        (Some(system), ViewMode::GameList) => {
            vc.go_to_game_list(&system);
            vc.finish_transition();
        }
        (Some(system), _) => {
            vc.go_to_system_view(&system);
            vc.finish_transition();
        }
        (None, _) => vc.go_to_start(),
    }
    window::close_splash_screen();
}

/// Reloads the game lists once the MiSTer boot tasks are done, when they
/// mounted network shares (the lists are built before the shares' games are
/// there).
#[cfg(any(feature = "mister-system", test))]
pub fn on_boot_report(report: &crate::app::mister::system::persist::BootReport) {
    if report.shares_mounted() {
        log::info!("Network shares mounted: reloading the game lists");
        reload_all_games(false);
    }
}

/// Batocera's `changeVolume`: the system volume by `increment`
/// percent, clamped, remembered as `audio.volume`.
fn change_volume(increment: i32) {
    if cfg!(test) {
        // the tests never touch the machine's mixer
        #[cfg(test)]
        tests::VOLUME_CHANGES.with(|v| v.borrow_mut().push(increment));
        return;
    }
    let new_val = (volume_control::get_volume() + increment).clamp(0, 100);
    volume_control::set_volume(new_val);
    system_conf::set("audio.volume", &volume_control::get_volume().to_string());
}

/// The view a system's gamelist uses: its type, the custom view
/// of a Batocera theme it is made from (empty when none) and the grid size
/// override (zero when none).
#[derive(Debug, Clone, PartialEq)]
pub struct GameListViewChoice {
    pub view_type: GameListViewType,
    pub custom_view: String,
    pub grid_size: Vec2,
}

/// `Vector2f::parseString`: `"4 3"` (or the menu's `"4x3"`), one number
/// for both (zero when unparsable).
fn parse_grid_size(text: &str) -> Vec2 {
    let mut parts = text
        .split(|c: char| c == 'x' || c == 'X' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<f32>().ok());
    match (parts.next().flatten(), parts.next(), parts.next()) {
        (Some(n), None, None) => Vec2::new(n, n),
        (Some(x), Some(Some(y)), None) => Vec2::new(x, y),
        _ => Vec2::ZERO,
    }
}

/// Batocera's `SystemData::getSystemViewMode`: the gamelist view style
/// chosen for the system (`<system>.defaultView`, empty for automatic).
pub fn system_view_mode(system: &SystemData) -> String {
    let mode = settings::get_string_or(&format!("{}.defaultView", system.get_name()), "");
    if mode == "automatic" {
        String::new()
    } else {
        mode
    }
}

/// Batocera's `SystemData::getGridSizeOverride`: `<system>.gridSize`.
pub fn system_grid_size_override(system: &SystemData) -> Vec2 {
    parse_grid_size(&settings::get_string_or(
        &format!("{}.gridSize", system.get_name()),
        "",
    ))
}

/// Batocera's `SystemData::setSystemViewMode`: stores the view style
/// and grid size of the system (`automatic` and a zero size are stored
/// empty); returns whether they changed. The caller saves the settings
/// and reloads the view.
pub fn set_system_view_mode(system: &SystemData, view_mode: &str, grid_size: Vec2) -> bool {
    let view_mode = if view_mode == "automatic" {
        ""
    } else {
        view_mode
    };
    if system_view_mode(system) == view_mode && system_grid_size_override(system) == grid_size {
        return false;
    }
    let grid = if grid_size == Vec2::ZERO {
        String::new()
    } else {
        format!("{} {}", grid_size.x, grid_size.y)
    };
    settings::set_string(&format!("{}.defaultView", system.get_name()), view_mode);
    settings::set_string(&format!("{}.gridSize", system.get_name()), &grid);
    true
}

/// Whether two shared components are the same object.
fn same_component<A: ?Sized, B: ?Sized>(a: &Rc<RefCell<A>>, b: &Rc<RefCell<B>>) -> bool {
    std::ptr::addr_eq(Rc::as_ptr(a), Rc::as_ptr(b))
}

/// The screen size as floats.
fn screen_size() -> (f32, f32) {
    (
        renderer::get_screen_width() as f32,
        renderer::get_screen_height() as f32,
    )
}

/// Whether `file`'s `getVideoPath()` (`video`) or `getThumbnailPath()` is
/// not empty, for the automatic view type. Not in ES (performance):
/// without `LocalArt` (Batocera's local art) they are the `video` and
/// `thumbnail` / `image` metadata, read in place instead of copied (the
/// caller reads the setting once).
fn has_media(file: &FileDataRef, local_art: bool, video: bool) -> bool {
    if local_art {
        return !if video {
            file.get_video_path()
        } else {
            file.get_thumbnail_path()
        }
        .is_empty();
    }
    let md = file.metadata.borrow();
    if video {
        !md.get("video").is_empty()
    } else {
        !md.get("thumbnail").is_empty() || !md.get("image").is_empty()
    }
}

/// `isStartMenuDisabled`: START does not open the main menu in the kid or
/// kiosk mode, as DISABLE START MENU says.
fn is_start_menu_disabled() -> bool {
    (ui_mode_controller::is_ui_mode_kid() && settings::get_bool("DisableKidStartMenu"))
        || (ui_mode_controller::is_ui_mode_kiosk() && settings::get_bool("DisableKioskStartMenu"))
}

impl ViewController {
    /// `ViewController(window)`.
    fn new() -> Rc<Self> {
        Rc::new_cyclic(|weak_self| Self {
            weak_self: weak_self.clone(),
            gui_id: Cell::new(None),
            current_view: RefCell::new(None),
            game_list_views: RefCell::new(Vec::new()),
            system_list_view: RefCell::new(None),
            children: RefCell::new(Vec::new()),
            camera: Rc::new(Cell::new(Transform::IDENTITY)),
            fade_opacity: Rc::new(Cell::new(0.0)),
            lock_input: Cell::new(false),
            alt_pressed: Cell::new(false),
            hold: Cell::new(None),
            prefetch: RefCell::new(None),
            slide: Cell::new(None),
            state: RefCell::new(State {
                viewing: ViewMode::Nothing,
                system: None,
            }),
            animations: AnimationSlots::default(),
            pending_reloads: RefCell::new(Vec::new()),
            transition_fresh: Cell::new(false),
        })
    }

    fn current(&self) -> Option<ComponentRef> {
        self.current_view.borrow().clone()
    }

    fn set_current(&self, view: Option<ComponentRef>) {
        let old = self.current_view.replace(view);
        drop(old);
    }

    /// `addChild`.
    fn add_child(&self, cmp: ComponentRef) {
        self.children.borrow_mut().push(cmp);
    }

    /// What `~GuiComponent` does for a destroyed view: leave `mChildren`.
    fn remove_child<T: ?Sized>(&self, cmp: &Rc<RefCell<T>>) {
        let mut children = self.children.borrow_mut();
        if let Some(i) = children.iter().position(|c| same_component(c, cmp)) {
            children.remove(i);
        }
    }

    /// `updateHelpPrompts()`.
    fn update_help_prompts(&self) {
        window::request_help_prompts_update();
    }

    /// The gamelist view of `system`, if made (Batocera's
    /// `getGameListView(system, false)`: views are made when first shown).
    pub fn find_game_list_view(&self, system: &SystemDataRef) -> Option<IGameListViewRef> {
        self.game_list_views
            .borrow()
            .iter()
            .find(|(s, _)| Rc::ptr_eq(s, system))
            .map(|(_, v)| v.clone())
    }

    /// `goToStart()`: the system of `StartupSystem` (Batocera: `lastsystem`
    /// is the `LastSystem` saved at exit), in the system view or, with
    /// `StartupOnGameList`, its gamelist; else the first visible system.
    pub fn go_to_start(&self) {
        let start_on_gamelist = settings::get_bool("StartupOnGameList");

        // If specific system is requested, go directly to it
        let mut requested_system = settings::get_string("StartupSystem");
        let last_system = requested_system == "lastsystem";
        if last_system {
            requested_system = settings::get_string("LastSystem");
        }

        if !requested_system.is_empty() && "retropie" != requested_system {
            let requested = system_data::system_vector()
                .into_iter()
                .find(|s| s.get_name() == requested_system && !s.is_group_child_system());
            if let Some(it) = requested {
                if start_on_gamelist {
                    self.go_to_game_list(&it);
                    scripting::fire_event("system-select", &[&requested_system, "requestedsystem"]);
                    self.fire_requested_game_event(&it);
                } else {
                    self.go_to_system_view(&it);
                    scripting::fire_event("system-select", &[&requested_system, "requestedsystem"]);
                }
                return;
            }

            // Requested system doesn't exist (the last system is kept: it
            // may come back with its games)
            if !last_system {
                settings::set_string("StartupSystem", "");
            }
        }

        let first = Self::get_first_visible_system();
        if start_on_gamelist {
            self.go_to_game_list(&first);
            scripting::fire_event("system-select", &[first.get_name(), "gotostart"]);
            self.fire_requested_game_event(&first);
        } else {
            self.go_to_system_view(&first);
            scripting::fire_event("system-select", &[first.get_name(), "gotostart"]);
        }
    }

    /// The `game-select` event of a start on a gamelist.
    fn fire_requested_game_event(&self, system: &SystemDataRef) {
        // ES quirk: getCursor() never returns NULL (a view always has an
        // entry, at least a placeholder), so the "NULL" event of ES is dead
        // code.
        let cursor = self.get_game_list_view(system).borrow_mut().get_cursor();
        scripting::fire_event(
            "game-select",
            &[
                system.get_name(),
                cursor.get_path(),
                &cursor.get_name(),
                "requestedgame",
            ],
        );
    }

    /// Batocera's `SystemData::getFirstVisibleSystem()` (ES: the first
    /// system, visible or not).
    fn get_first_visible_system() -> SystemDataRef {
        let systems = system_data::system_vector();
        systems
            .iter()
            .find(|s| s.is_visible())
            .unwrap_or(&systems[0])
            .clone()
    }

    /// Batocera's `getSelectedSystem()`: the system under the system
    /// view's cursor, else the system shown.
    pub fn get_selected_system(&self) -> Option<SystemDataRef> {
        let state = self.state.borrow().clone();
        if state.viewing == ViewMode::SystemSelect
            && let Some(sv) = self.system_list_view.borrow().as_ref()
            && let Ok(sv) = sv.try_borrow()
            && !sv.entries().is_empty()
        {
            return Some(sv.get_selected_system());
        }
        state.system
    }

    /// Ends the transition being played (Batocera's `forceImmediate`).
    fn finish_transition(&self) {
        // a fade chains its halves through its finished callback
        for _ in 0..4 {
            if !self.animations.is_playing(0) {
                break;
            }
            self.animations.advance(0, 1_000_000);
        }
    }

    /// The start view at start-up and after `ReloadAndGoToStart`. On a
    /// Batocera installation Batocera's `goToStart(true)`: its
    /// `goToSystemView` realigns the camera on the system shown, so the
    /// view appears at once, without the theme's transition (ES plays it:
    /// with `fade`, a black frame before the first view). Elsewhere ES's
    /// `goToStart()`.
    pub fn go_to_start_at_startup(&self) {
        self.go_to_start();
        if crate::core::installation::is_batocera() {
            self.finish_transition();
        }
    }

    /// `ReloadAndGoToStart`.
    pub fn reload_and_go_to_start(&self) {
        window::render_loading_screen(tr("Loading..."), -1.0, 255);
        self.reload_all(false);
        self.go_to_start_at_startup();
    }

    /// `getSystemId(system)`: the index of the system in `sSystemVector`
    /// (its size if not found).
    fn get_system_id(&self, system: &SystemDataRef) -> i32 {
        system_data::with_system_vector(|v| {
            v.iter()
                .position(|s| Rc::ptr_eq(s, system))
                .unwrap_or(v.len()) as i32
        })
    }

    pub fn go_to_system_view(&self, system: &SystemDataRef) {
        // Degauss: the system view takes the global screen rotation
        super::folder_rotation::apply_for(None);
        personal_home::forget_origin();
        // Batocera: a system shown inside its group is selected through
        // its group, a collection shown inside the collections bundle
        // through the bundle
        let mut dest = system.clone();
        if dest.is_group_child_system() {
            dest = dest.get_parent_group_system();
        } else if dest.is_collection()
            && self.get_system_id(&dest) == system_data::with_system_vector(|v| v.len()) as i32
            && let Some(bundle) = collection_system_manager::get_custom_collections_bundle()
        {
            dest = bundle;
        }
        let system = &dest;

        // Tell any current view it's about to be hidden
        if let Some(current) = self.current() {
            current.borrow_mut().on_hide();
        }

        {
            let mut state = self.state.borrow_mut();
            state.viewing = ViewMode::SystemSelect;
            state.system = Some(system.clone());
        }

        // Batocera
        crate::core::scripting::fire_system_selected(system.get_name());

        let system_list = self.get_system_list_view();
        {
            let mut sl = system_list.borrow_mut();
            let y = sl.get_position().y;
            sl.set_position(
                self.get_system_id(system) as f32 * renderer::get_screen_width() as f32,
                y,
                0.0,
            );

            sl.go_to_system(system, false);
        }
        self.set_current(Some(system_list.clone()));
        system_list.borrow_mut().on_show();
        power_saver::set_state(true);

        self.play_view_transition();
    }

    pub fn go_to_next_game_list(&self) {
        assert!(self.state.borrow().viewing == ViewMode::GameList);
        let system = self.get_state().get_system();
        self.go_to_game_list(&system.get_next());
    }

    pub fn go_to_prev_game_list(&self) {
        assert!(self.state.borrow().viewing == ViewMode::GameList);
        let system = self.get_state().get_system();
        self.go_to_game_list(&system.get_prev());
    }

    pub fn go_to_game_list(&self, system: &SystemDataRef) {
        if self.state.borrow().viewing == ViewMode::SystemSelect {
            // move system list
            let sys_list = self.get_system_list_view();
            let mut sl = sys_list.borrow_mut();
            let mut off_x = sl.get_position().x;
            let sys_id = self.get_system_id(system);
            let y = sl.get_position().y;
            sl.set_position(sys_id as f32 * renderer::get_screen_width() as f32, y, 0.0);
            off_x = sl.get_position().x - off_x;
            let mut camera = self.camera.get();
            let mut t = camera.translation();
            t.x -= off_x;
            camera.set_translation(t);
            self.camera.set(camera);
        }

        {
            let mut state = self.state.borrow_mut();
            state.viewing = ViewMode::GameList;
            state.system = Some(system.clone());
        }

        // Batocera: its media folders are listed in the background
        system.preload_media_listings();

        // Batocera: the music of the system
        if audio_manager::is_initialized() {
            audio_manager::change_playlist(&system.get_theme(), system.get_theme_folder(), false);
        }

        if let Some(current) = self.current() {
            current.borrow_mut().on_hide();
        }
        let view = self.get_game_list_view(system);
        self.set_current(Some(view.clone()));
        view.borrow_mut().on_show();
        self.play_view_transition();
        // Degauss: the rotation of the folder the list shows
        let open = view.borrow().open_folder();
        super::folder_rotation::apply_for(open.as_ref());
    }

    /// Not in ES (Degauss's folder rotation): the system and the folder
    /// open in the game list shown, if a folder is open.
    pub fn open_folder(&self) -> Option<(SystemDataRef, FileDataRef)> {
        let state = self.state.borrow();
        if state.viewing != ViewMode::GameList {
            return None;
        }
        let system = state.system.clone()?;
        drop(state);
        let folder = self.find_game_list_view(&system)?.borrow().open_folder()?;
        Some((system, folder))
    }

    fn play_view_transition(&self) {
        let target = self
            .current()
            .map_or(Vec3::ZERO, |v| v.borrow().get_position());

        // no need to animate, we're not going anywhere (probably goToNextGamelist() or goToPrevGamelist() when there's only 1 system)
        if target == -self.camera.get().translation() && !self.animations.is_playing(0) {
            return;
        }

        let theme = self.state.borrow().system.as_ref().map(|s| s.get_theme());
        let transition_style = view_transition_style(theme.as_deref());
        self.slide.set(None);
        self.transition_fresh.set(true);
        if transition_style == "fade" {
            // fade
            // stop whatever's currently playing, leaving mFadeOpacity wherever it is
            self.animations.cancel(0);

            let fade = self.fade_opacity.clone();
            let fade_func = move |t: f32| fade.set(math::lerp(0.0, 1.0, t));

            const FADE_DURATION: i32 = 240; // fade in/out time
            const FADE_WAIT: i32 = 320; // time to wait between in/out
            let weak = self.weak_self.clone();
            let fade_func2 = fade_func.clone();
            self.animations.set(
                0,
                Box::new(LambdaAnimation::new(fade_func, FADE_DURATION)),
                0,
                Some(Box::new(move || {
                    let Some(this) = weak.upgrade() else {
                        return;
                    };
                    let mut camera = this.camera.get();
                    camera.set_translation(-target);
                    this.camera.set(camera);
                    this.update_help_prompts();
                    this.animations.set(
                        0,
                        Box::new(LambdaAnimation::new(fade_func2, FADE_DURATION)),
                        FADE_WAIT,
                        None,
                        true,
                    );
                })),
                false,
            );

            // fast-forward animation if we're partway faded
            if target == -self.camera.get().translation() {
                // not changing screens, so cancel the first half entirely
                self.animations.advance(0, FADE_DURATION);
                self.animations.advance(0, FADE_WAIT);
                self.animations.advance(
                    0,
                    FADE_DURATION - (self.fade_opacity.get() * FADE_DURATION as f32) as i32,
                );
            } else {
                self.animations
                    .advance(0, (self.fade_opacity.get() * FADE_DURATION as f32) as i32);
            }
        } else if transition_style == "slide" {
            // slide or simple slide
            let camera_t = self.camera.get().translation();
            let in_gamelist_nav = -camera_t.y == target.y // not in/out gamelist nav
                && (-camera_t.x - target.x) != 0.0; // left/right movement
            self.animations.cancel(0);
            let mut tgt = target;
            let mut position_orig = Vec3::ZERO;
            if in_gamelist_nav {
                let screen_width = renderer::get_screen_width() as f32;
                if -camera_t.x - tgt.x >= 2.0 * screen_width {
                    // right rollover
                    // (ES: the number of gamelist views, one per system once
                    // preloaded; the views are now made when first shown)
                    self.lock_input.set(true);
                    tgt.x = screen_width * system_data::with_system_vector(|v| v.len()) as f32;
                } else if -camera_t.x - tgt.x <= 2.0 * -screen_width {
                    // left rollover
                    self.lock_input.set(true);
                    tgt.x = -screen_width;
                }
                // deny any further input on rollover as mCurrentView would be
                // different on subsequent animations, resulting in restoring
                // a unrelated mCurrentView/mCamera with the original position
                if self.lock_input.get() {
                    let current = self.current().expect("a current view");
                    let mut c = current.borrow_mut();
                    position_orig = c.get_position();
                    c.set_position(tgt.x, tgt.y, 0.0);
                }
            }

            self.slide.set(Some((-camera_t, tgt)));
            let weak = self.weak_self.clone();
            self.animations.set(
                0,
                Box::new(MoveCameraAnimation::new(&self.camera, tgt)),
                0,
                Some(Box::new(move || {
                    let Some(this) = weak.upgrade() else {
                        return;
                    };
                    this.slide.set(None);
                    if this.lock_input.get() {
                        if let Some(current) = this.current() {
                            current.borrow_mut().set_position_v(position_orig);
                        }
                        let mut camera = this.camera.get();
                        camera.set_translation(-position_orig);
                        this.camera.set(camera);
                    }
                    this.lock_input.set(false);
                })),
                false,
            );
            self.update_help_prompts(); // update help prompts immediately
        } else {
            // instant
            let camera = self.camera.clone();
            self.animations.set(
                0,
                Box::new(LambdaAnimation::new(
                    move |_t| {
                        let mut c = camera.get();
                        c.set_translation(-target);
                        camera.set(c);
                    },
                    1,
                )),
                0,
                None,
                false,
            );
            self.update_help_prompts();
        }
    }

    pub fn on_file_changed(&self, file: &FileDataRef, change: FileChangeType) {
        if let Some(view) = self.find_game_list_view(&file.get_system()) {
            match view.try_borrow_mut() {
                Ok(mut v) => v.on_file_changed(file, change),
                Err(_) => {
                    // the view is running the code that changed the file:
                    // tell it right after the current event
                    let file = file.clone();
                    window::defer(move || get().on_file_changed(&file, change));
                    return;
                }
            }
            self.flush_pending_reloads();
        }
    }

    /// Plays a nice launch effect and launches the game at the end of it.
    /// Once the game terminates, plays a return effect.
    ///
    /// `launch(game, centerCameraOn = screen center)`: ES's default is
    /// `Vec3(screen width / 2, screen height / 2, 0)`.
    ///
    /// Batocera: a file type the emulator or core cannot read asks first;
    /// the effect follows `GameTransitionStyle`; the game's launch splash
    /// fades in instead of black, and closes once back.
    ///
    /// Batocera: the entry of a game with several versions
    /// (`file_data::versions`) launches its default version, or lists them
    /// with ASK WHICH VERSION TO LAUNCH.
    pub fn launch(&self, game: &FileDataRef, center_camera_on: Vec3) {
        if game.has_versions() {
            if game.asks_version_at_launch() {
                gui_game_versions::select_version(game, move |version| {
                    // the version is chosen: its save states are next, as
                    // for a game launched from its list
                    let taken = hooks::save_states()
                        .is_some_and(|s| s.is_enabled(version) && s.launch(version));
                    if !taken {
                        get().launch_version(version, center_camera_on);
                    }
                });
                return;
            }
            self.launch_version(&game.get_default_version(), center_camera_on);
            return;
        }
        self.launch_version(game, center_camera_on);
    }

    /// [`Self::launch`] of this very version of a game.
    pub fn launch_version(&self, game: &FileDataRef, center_camera_on: Vec3) {
        self.launch_ex(game, center_camera_on, true, LaunchGameOptions::default());
    }

    /// Batocera's `onDefaultVersionChanged(newEntry)`: the entry of a game
    /// changed, in its system's list and in the collections'. The lists
    /// are made again; a cursor that was on the game stays on it.
    pub fn on_default_version_changed(&self, version: &FileDataRef) {
        let views: Vec<_> = self
            .game_list_views
            .borrow()
            .iter()
            .map(|(_, v)| v.clone())
            .collect();
        for view in views {
            view.borrow_mut().on_default_version_changed(version);
        }
        self.flush_pending_reloads();
    }

    /// `launch(game, options, center)` (Batocera): a launch with netplay
    /// options (hosting, joining or watching a game), on a Batocera
    /// installation. The game is launched as it is, whatever its versions
    /// (Batocera bug fixed: joining a netplay game launched the default
    /// version instead of the host's).
    pub fn launch_with(
        &self,
        game: &FileDataRef,
        options: LaunchGameOptions,
        center_camera_on: Vec3,
    ) {
        self.launch_ex(game, center_camera_on, true, options);
    }

    /// `launch(game, options, center, targetSize, allowCheckLaunchOptions)`.
    fn launch_ex(
        &self,
        game: &FileDataRef,
        center_camera_on: Vec3,
        check_launch_options: bool,
        options: LaunchGameOptions,
    ) {
        self.launch_checked(game, center_camera_on, check_launch_options, options, true);
    }

    /// [`Self::launch_ex`]; MiSTer mode, with `check_archive`: a zipped
    /// disc game is unpacked first (`gui_mister_unpack`), then the
    /// unpacked game (or the zip, when it is not a disc archive) is
    /// launched without that check.
    fn launch_checked(
        &self,
        game: &FileDataRef,
        center_camera_on: Vec3,
        check_launch_options: bool,
        options: LaunchGameOptions,
        check_archive: bool,
    ) {
        let mut center = center_camera_on;
        if game.get_type() != FileType::Game {
            log::error!("tried to launch something that isn't a game");
            return;
        }

        // Batocera's image viewer system: its items open in the viewers
        if game.get_source_file_data().get_system().is_image_viewer() {
            crate::app::guis::gui_image_viewer::open_item(game);
            return;
        }

        // MiSTer: a system update replaced Main_MiSTer; no core may load
        // until the system restarts
        if mister::launcher::reboot_pending() && game.get_source_file_data().is_mister_launch() {
            offer_restart_for_update();
            return;
        }
        // MiSTer: nor while a system update runs
        if mister_update_running() && game.get_source_file_data().is_mister_launch() {
            refuse_launch_during_update();
            return;
        }
        // a game of the RomM server: downloaded, then launched the same way
        if game.is_remote() {
            crate::app::guis::gui_romm_download::start(game, move |game| {
                get().launch_checked(
                    &game,
                    center_camera_on,
                    check_launch_options,
                    options,
                    check_archive,
                );
            });
            return;
        }

        // MiSTer: a zipped disc game is unpacked in place first
        if check_archive && crate::app::guis::gui_mister_unpack::needs_check(game) {
            crate::app::guis::gui_mister_unpack::start(game, move |game| {
                get().launch_checked(
                    &game,
                    center_camera_on,
                    check_launch_options,
                    options,
                    false,
                );
            });
            return;
        }

        // Batocera's checkLaunchOptions
        if check_launch_options && !game.is_extension_compatible() {
            let game = game.clone();
            window::push_gui(gui_component::make(GuiMsgBox::yes_no(
                tr(
                    "WARNING: THE EMULATOR/CORE CURRENTLY SET DOES NOT SUPPORT THIS GAME'S FILE FORMAT.\nDO YOU WANT TO LAUNCH IT ANYWAY?",
                ),
                move || {
                    let game = game.clone();
                    let options = options.clone();
                    // the message box is handling this input
                    window::defer(move || {
                        get().launch_checked(
                            &game,
                            center_camera_on,
                            false,
                            options,
                            check_archive,
                        );
                    });
                },
            )));
            return;
        }

        // Batocera's checkLaunchOptions on a Batocera installation: the
        // system misses a BIOS file
        if check_launch_options && missing_bios_at_launch(game) {
            // the RomM server may have them
            if crate::app::romm::bios::is_available()
                && !crate::app::guis::gui_romm_download::bios_asked(game)
            {
                crate::app::guis::gui_romm_download::fetch_bios(game, move |game| {
                    get().launch_checked(&game, center_camera_on, true, options, check_archive);
                });
                return;
            }
            let game = game.clone();
            window::push_gui(gui_component::make(GuiMsgBox::yes_no(
                tr(
                    "WARNING: THE SYSTEM HAS MISSING BIOS FILE(S) AND THE GAME MAY NOT WORK CORRECTLY.\nDO YOU WANT TO LAUNCH IT ANYWAY?",
                ),
                move || {
                    let game = game.clone();
                    let options = options.clone();
                    // the message box is handling this input
                    window::defer(move || {
                        get().launch_checked(
                            &game,
                            center_camera_on,
                            false,
                            options,
                            check_archive,
                        );
                    });
                },
            )));
            return;
        }

        // MiSTer, as Batocera's checkLaunchOptions warns: the core misses a
        // BIOS file it cannot start without, or the system sets
        // core options (the Neo Geo's AES or MVS mode) that the installed
        // Main_MiSTer is too old to apply
        if check_launch_options
            && let Some(text) =
                mister_missing_bios_warning(game).or_else(|| mister_ignored_options_warning(game))
        {
            let game = game.clone();
            window::push_gui(gui_component::make(GuiMsgBox::yes_no(&text, move || {
                let game = game.clone();
                let options = options.clone();
                // the message box is handling this input
                window::defer(move || {
                    get().launch_checked(&game, center_camera_on, false, options, check_archive);
                });
            })));
            return;
        }

        // Batocera installation: SYNC SAVES of RomM
        let (again, next_options) = (game.clone(), options.clone());
        if crate::app::guis::gui_romm_saves::before_launch(game, move || {
            let (game, options) = (again.clone(), next_options.clone());
            // a message box may be handling this input
            window::defer(move || {
                get().launch_checked(&game, center_camera_on, false, options, check_archive);
            });
        }) {
            return;
        }

        // Batocera installation: the netplay rules (no netplay, or a
        // lobby hosted automatically); no netplay elsewhere
        let options = netplay::resolve_launch_options(game, options);

        // the system to start on next time
        save_state();

        // Hide the current view
        let current = self.current();
        if let Some(current) = &current {
            current.borrow_mut().on_hide();
        }

        // ES bug fixed: ES dereferences the current view unchecked; with no
        // view the launch is centered on the origin
        let position = current
            .as_ref()
            .map_or(Vec3::ZERO, |current| current.borrow().get_position());
        let mut orig_camera = self.camera.get();
        orig_camera.set_translation(-position);

        center += position;
        self.animations.stop(1); // make sure the fade in isn't still playing
        window::stop_notification_popups();
        self.lock_input.set(true);

        // the launch splash fades in instead of black (see `render`)
        game.show_launch_splash();

        let transition_style = game_transition_style();
        let (out_duration, in_duration, fade) = launch_durations(&transition_style);
        let weak = self.weak_self.clone();
        let game = game.clone();
        if fade {
            // fade out, launch game, fade back in
            let fade = self.fade_opacity.clone();
            let fade_func = move |t: f32| fade.set(math::lerp(0.0, 1.0, t));
            let fade_func2 = fade_func.clone();
            self.animations.set(
                0,
                Box::new(LambdaAnimation::new(fade_func, out_duration)),
                0,
                Some(Box::new(move || {
                    // The controller is borrowed up the stack (its own update),
                    // and `window::deinit` hides it: run the launch right after
                    // this update, before anything is drawn.
                    let Some(this) = weak.upgrade() else {
                        return;
                    };
                    window::defer(move || {
                        netplay::set_pending(&game, options);
                        game.launch_game();
                        netplay::clear_pending();
                        // (the view returned to: its first frame draws
                        // what it shows loaded)
                        this.transition_fresh.set(true);
                        let weak2 = Rc::downgrade(&this);
                        this.animations.set(
                            0,
                            Box::new(LambdaAnimation::new(fade_func2, in_duration)),
                            0,
                            Some(Box::new(move || {
                                if let Some(this) = weak2.upgrade() {
                                    this.launch_returned();
                                }
                            })),
                            true,
                        );
                        this.on_file_changed(&game, FileChangeType::FileMetadataChanged);
                        this.show_launched_game(&game);
                    });
                })),
                false,
            );
        } else {
            // slide: move camera to zoom in on center + fade out, launch game, come back in
            // instant: the same in 10 ms each way
            self.animations.set(
                0,
                Box::new(LaunchAnimation::new(
                    &self.camera,
                    &self.fade_opacity,
                    center,
                    out_duration,
                )),
                0,
                Some(Box::new(move || {
                    // The controller is borrowed up the stack (its own update),
                    // and `window::deinit` hides it: run the launch right after
                    // this update, before anything is drawn.
                    let Some(this) = weak.upgrade() else {
                        return;
                    };
                    window::defer(move || {
                        netplay::set_pending(&game, options);
                        game.launch_game();
                        netplay::clear_pending();
                        // (the view returned to: its first frame draws
                        // what it shows loaded)
                        this.transition_fresh.set(true);
                        this.camera.set(orig_camera);
                        let weak2 = Rc::downgrade(&this);
                        this.animations.set(
                            0,
                            Box::new(LaunchAnimation::new(
                                &this.camera,
                                &this.fade_opacity,
                                center,
                                in_duration,
                            )),
                            0,
                            Some(Box::new(move || {
                                if let Some(this) = weak2.upgrade() {
                                    this.launch_returned();
                                }
                            })),
                            true,
                        );
                        this.on_file_changed(&game, FileChangeType::FileMetadataChanged);
                        this.show_launched_game(&game);
                    });
                })),
                false,
            );
        }
    }

    /// The end of the return effect: input back, the launch splash closed.
    fn launch_returned(&self) {
        self.lock_input.set(false);
        window::close_splash_screen();
    }

    /// The end of `launch`'s callbacks: the cursor back on the game, the
    /// view shown again.
    fn show_launched_game(&self, game: &FileDataRef) {
        if let Some(current) = self.current() {
            self.get_game_list_view(&game.get_system())
                .borrow_mut()
                .set_cursor(game, true);
            current.borrow_mut().on_show();
        }
    }

    pub fn remove_game_list_view(&self, system: &SystemDataRef) {
        //if we already made one, return that one
        let removed = {
            let mut views = self.game_list_views.borrow_mut();
            views
                .iter()
                .position(|(s, _)| Rc::ptr_eq(s, system))
                .map(|i| views.remove(i).1)
        };
        if let Some(view) = removed {
            self.remove_child(&view);
            drop(view);
        }
    }

    #[cfg(test)]
    pub fn get_game_list_view_type(&self) -> GameListViewType {
        //decide type
        let mut selected_view_type = GameListViewType::Automatic;

        let view_preference = settings::get_string("GamelistViewStyle");
        if view_preference == "basic" {
            selected_view_type = GameListViewType::Basic;
        }
        if view_preference == "detailed" {
            selected_view_type = GameListViewType::Detailed;
        }
        if view_preference == "grid" {
            selected_view_type = GameListViewType::Grid;
        }
        if view_preference == "video" {
            selected_view_type = GameListViewType::Video;
        }

        selected_view_type
    }

    /// The view `system`'s gamelist uses (`getGameListView`'s choice).
    ///
    /// ES: the `GamelistViewStyle` setting, `automatic` picking the video
    /// view when a game has a video and the theme a video view, else the
    /// detailed view when a game has a thumbnail, else the basic view.
    ///
    /// Batocera: the system's own view style ([`system_view_mode`]) when its
    /// theme has that view; `automatic` is the theme's `defaultView` when it
    /// has one; a custom view is made from its base view; a Batocera theme's
    /// `defaultView` other than `detailed` lets a `detailed` choice fall
    /// back to the media heuristic, and a view the Batocera theme lacks is
    /// `automatic` (a RetroPie theme gets the view asked for, like ES). The
    /// grid size is `DefaultGridSize`, unless a system view style differs
    /// from the global one, then the system's `gridSize`.
    pub fn choose_game_list_view(&self, system: &SystemDataRef) -> GameListViewChoice {
        let theme = system.get_theme();
        let batocera = theme.is_batocera();
        let theme_has_video_view = theme.has_view("video");
        let theme_has_grid_view = theme.has_view("grid");
        let theme_has_gamecarousel_view = theme.has_view("gamecarousel");

        let mut view_preference = settings::get_string("GamelistViewStyle");
        if batocera && !theme.has_view(&view_preference) {
            view_preference = "automatic".to_owned();
        }

        let mut custom_view = String::new();
        let mut grid_size = parse_grid_size(&settings::get_string_or("DefaultGridSize", ""));
        let system_mode = system_view_mode(system);
        let system_mode_valid = !system_mode.is_empty() && theme.has_view(&system_mode);
        if view_preference != "automatic" && system_mode_valid && system_mode != view_preference {
            grid_size = Vec2::ZERO;
        }

        let by_system_grid = system_grid_size_override(system);
        if by_system_grid != Vec2::ZERO {
            grid_size = by_system_grid;
        }

        let mut force_view = false;
        if system_mode_valid {
            view_preference = system_mode;
            force_view = true;
        }

        let default_view = theme.default_view();
        if view_preference == "automatic"
            && !default_view.is_empty()
            && theme.has_view(default_view)
        {
            view_preference = default_view.to_owned();
        }

        if theme.is_custom_view(&view_preference) {
            let base_class = theme.get_custom_view_base_type(&view_preference);
            if !base_class.is_empty() {
                // this is a customView
                custom_view = std::mem::replace(&mut view_preference, base_class.to_owned());
            }
        }

        let mut allow_detailed_downgrade = false;
        let mut selected_view_type = GameListViewType::Automatic;
        match view_preference.as_str() {
            "basic" => selected_view_type = GameListViewType::Basic,
            "detailed" => {
                allow_detailed_downgrade = !default_view.is_empty()
                    && theme.has_view(default_view)
                    && default_view != "detailed";
                selected_view_type = GameListViewType::Detailed;
            }
            "grid" if theme_has_grid_view || !batocera => {
                selected_view_type = GameListViewType::Grid;
            }
            "video" if theme_has_video_view || !batocera => {
                selected_view_type = GameListViewType::Video;
            }
            // Only a `batocera` theme has this view
            "gamecarousel" if theme_has_gamecarousel_view => {
                selected_view_type = GameListViewType::GameCarousel;
            }
            _ => {}
        }

        if !force_view
            && (selected_view_type == GameListViewType::Automatic || allow_detailed_downgrade)
        {
            selected_view_type = GameListViewType::Automatic;

            if default_view != "basic" {
                let files = system
                    .get_root_folder()
                    .get_files_recursive(FileType::Game.mask() | FileType::Folder.mask(), false);
                let local_art = settings::get_bool("LocalArt");
                for it in &files {
                    if !allow_detailed_downgrade
                        && theme_has_video_view
                        && has_media(it, local_art, true)
                    {
                        selected_view_type = GameListViewType::Video;
                        break;
                    } else if has_media(it, local_art, false) {
                        selected_view_type = GameListViewType::Detailed;
                        // Don't break out in case any subsequent files have video
                        if !theme_has_video_view {
                            break;
                        }
                    }
                }
            }
        }

        GameListViewChoice {
            view_type: selected_view_type,
            custom_view,
            grid_size,
        }
    }

    pub fn get_game_list_view(&self, system: &SystemDataRef) -> IGameListViewRef {
        // bundled custom collections are displayed by the bundle's view, never by one of their own
        let system = &collection_system_manager::get_system_to_view(system);

        //if we already made one, return that one
        if let Some(view) = self.find_game_list_view(system) {
            return view;
        }

        system.get_index().borrow_mut().set_ui_mode_filters();
        system.update_displayed_game_count();
        //if we didn't, make it, remember it, and return it

        //decide type
        let choice = self.choose_game_list_view(system);
        let selected_view_type = choice.view_type;

        // Create the view
        let root = system.get_root_folder().clone();
        let (view, child): (IGameListViewRef, ComponentRef) = match selected_view_type {
            GameListViewType::Video => {
                let v = gui_component::make(VideoGameListView::new(&root));
                (v.clone(), v)
            }
            GameListViewType::Detailed => {
                let v = gui_component::make(DetailedGameListView::new(&root));
                (v.clone(), v)
            }
            GameListViewType::Grid => {
                let mut grid = GridGameListView::new(&root);
                grid.set_grid_size_override(choice.grid_size);
                let v = gui_component::make(grid);
                (v.clone(), v)
            }
            GameListViewType::GameCarousel => {
                let v = gui_component::make(CarouselGameListView::new(&root));
                (v.clone(), v)
            }
            GameListViewType::Basic | GameListViewType::Automatic => {
                let v = gui_component::make(BasicGameListView::new(&root));
                (v.clone(), v)
            }
        };

        let theme: Rc<ThemeData> = system.get_theme();
        // Batocera: a custom view of the theme draws the view
        if !choice.custom_view.is_empty() {
            view.borrow_mut().set_theme_name(&choice.custom_view);
        }
        view.borrow_mut().set_theme(&theme);

        let id = self.get_system_id(system);
        let (sw, sh) = screen_size();
        view.borrow_mut()
            .set_position(id as f32 * sw, sh * 2.0, 0.0);

        self.insert_game_list_view(system, view.clone(), child);
        view
    }

    /// `addChild(view); mGameListViews[system] = view;`.
    fn insert_game_list_view(
        &self,
        system: &SystemDataRef,
        view: IGameListViewRef,
        child: ComponentRef,
    ) {
        self.add_child(child);

        let mut views = self.game_list_views.borrow_mut();
        let key = Rc::as_ptr(system) as usize;
        let i = views.partition_point(|(s, _)| (Rc::as_ptr(s) as usize) < key);
        views.insert(i, (system.clone(), view));
    }

    pub fn get_system_list_view(&self) -> Rc<RefCell<SystemView>> {
        //if we already made one, return that one
        if let Some(view) = self.system_list_view.borrow().as_ref() {
            return view.clone();
        }

        let view = gui_component::make(SystemView::new());
        *self.system_list_view.borrow_mut() = Some(view.clone());
        self.add_child(view.clone());
        view.borrow_mut()
            .set_position(0.0, renderer::get_screen_height() as f32, 0.0);
        view
    }

    /// Upstream Batocera 9f961039 (desktop ES): Alt+Return asks the main
    /// loop to toggle the window between windowed and full screen
    /// (consumed); F9 shows or hides the frame rate (not saved), unless
    /// the keyboard configuration maps F9, like F3 and F5.
    fn desktop_keys(&self, config: &InputConfig, input: Input) -> bool {
        if config.get_device_id() != DEVICE_KEYBOARD {
            return false;
        }
        if input.id == SDLK_LALT {
            self.alt_pressed.set(input.value != 0);
        }
        if input.value != 0 && input.id == SDLK_RETURN && self.alt_pressed.get() {
            crate::app::es_main::request_full_screen_toggle();
            return true;
        }
        if input.value != 0 && input.id == SDLK_F9 && config.get_mapped_to(input).is_empty() {
            settings::set_bool("DrawFramerate", !settings::get_bool("DrawFramerate"));
        }
        false
    }

    /// `input(config, input)`.
    pub fn input(&self, config: &InputConfig, input: Input) -> bool {
        if self.lock_input.get() {
            return true;
        }

        // Batocera: If we receive a button pressure for a non configured
        // joystick, suggest the joystick configuration
        if !config.is_configured()
            && (config.get_device_id() == DEVICE_KEYBOARD
                || input.r#type == InputType::Button
                || input.r#type == InputType::Hat)
        {
            window::push_gui(gui_component::make(GuiDetectDevice::new(false, None)));
            return true;
        }

        if self.desktop_keys(config, input) {
            return true;
        }

        // Batocera: F5 reloads the resources, the themes and the views,
        // unless the keyboard configuration maps F5 to an ES input (it
        // would otherwise steal that input, e.g. START)
        if config.get_device_id() == DEVICE_KEYBOARD
            && input.value != 0
            && input.id == SDLK_F5
            && config.get_mapped_to(input).is_empty()
        {
            // the window is dispatching this input to the controller
            window::defer(|| get().reload_resources());
            return true;
        }

        // Batocera: F3 toggles the screen reader and saves `TTS`.
        // Batocera bug fixed: also when the keyboard configuration maps F3
        // to an ES input, which then toggled the reader at each press; it
        // is left to that input, like F5
        if config.get_device_id() == DEVICE_KEYBOARD
            && input.value != 0
            && input.id == SDLK_F3
            && config.get_mapped_to(input).is_empty()
        {
            text_to_speech::set_from_user(!text_to_speech::is_enabled());
            settings::save_file();
        }

        // open menu
        if !is_start_menu_disabled() && config.is_mapped_to("start", input) && input.value != 0 {
            // open menu
            window::push_gui(gui_component::make(GuiMenu::new()));
            return true;
        }

        // Batocera: L3 (outside the game lists) or R3, the next song
        if ((self.state.borrow().viewing != ViewMode::GameList
            && config.is_mapped_to("leftthumb", input))
            || config.is_mapped_to("rightthumb", input))
            && input.value != 0
        {
            audio_manager::play_random_music(false);
            return true;
        }

        // Batocera: the right stick changes the system volume
        if settings::get_bool("RightStickVolume") && input.value != 0 {
            if config.is_mapped_to("rightanalogup", input) {
                change_volume(5);
                return true;
            }
            if config.is_mapped_to("rightanalogdown", input) {
                change_volume(-5);
                return true;
            }
        }

        if ui_mode_controller::listen(config, input) {
            // check if UI mode has changed due to passphrase completion
            return true;
        }

        // Degauss's hold shortcuts: a press of a face button given one is
        // held back until its release or its hold
        let mut pending = self.hold.get();
        let was_pending = pending.is_some();
        let step = hold_shortcuts::step(&mut pending, config, input, |s| {
            self.hold_shortcut(s, false)
        });
        self.hold.set(pending);
        match step {
            HoldStep::Taken => {
                if !was_pending {
                    // the hold needs one frame after the hold time
                    power_saver::wake_in(hold_shortcuts::HOLD_TIME);
                }
                return true;
            }
            HoldStep::ShortPress(press) => {
                let Some(current) = self.current() else {
                    return false;
                };
                current.borrow_mut().input(config, press);
                return current.borrow_mut().input(config, input);
            }
            HoldStep::Flush(press) => {
                if let Some(current) = self.current() {
                    current.borrow_mut().input(config, press);
                }
            }
            HoldStep::Pass => {}
        }

        if let Some(current) = self.current() {
            return current.borrow_mut().input(config, input);
        }

        false
    }

    /// Degauss's hold shortcut `shortcut` where the user is: whether it can
    /// run (`run` false), or runs it (`run` true; then whether it ran).
    /// The main menu and the screensaver are the controller's, the others
    /// the current view's ([`GuiComponent::hold_shortcut`]).
    fn hold_shortcut(&self, shortcut: Shortcut, run: bool) -> bool {
        match shortcut {
            Shortcut::Menu => {
                if is_start_menu_disabled() {
                    return false;
                }
                if run {
                    window::push_gui(gui_component::make(GuiMenu::new()));
                }
                true
            }
            Shortcut::Screensaver => {
                if run {
                    window::defer(|| window::start_screen_saver(None));
                }
                true
            }
            _ => self
                .current()
                .is_some_and(|c| c.borrow_mut().hold_shortcut(shortcut.value(), run)),
        }
    }

    /// Forgets a press held back for a hold shortcut (the controller is no
    /// longer the top GUI, the screensaver starts): its release goes
    /// elsewhere.
    fn cancel_hold(&self) {
        self.hold.set(None);
    }

    /// Batocera's F5: the resources unloaded and reloaded, then the
    /// themes and the views (`reloadAll`).
    pub fn reload_resources(&self) {
        window::render_loading_screen(tr("Loading..."), -1.0, 255);
        resource_manager::unload_all();
        resource_manager::reload_all();
        self.reload_all(true);
        window::close_splash_screen();
    }

    /// `update(deltaTime)`.
    pub fn update(&self, delta_time: i32) {
        // Degauss's hold shortcuts: the held press's time, its shortcut
        // once held long enough
        let mut pending = self.hold.get();
        if pending.is_some() {
            let shortcut = hold_shortcuts::advance(&mut pending, delta_time);
            self.hold.set(pending);
            if let Some(shortcut) = shortcut {
                self.hold_shortcut(shortcut, true);
            }
        }

        if let Some(current) = self.current() {
            current.borrow_mut().update(delta_time);
        }
        self.advance_prefetch(delta_time);

        // updateSelf
        for i in 0..MAX_ANIMATIONS {
            self.animations.advance(i, delta_time);
        }
    }

    /// Degauss's nearby artwork (`artwork_prefetch`, on by default) for
    /// the game list shown at rest.
    fn advance_prefetch(&self, delta_time: i32) {
        let on = settings::get_bool(artwork_prefetch::SETTING);
        let mut prefetch = self.prefetch.borrow_mut();
        if !on {
            *prefetch = None;
            return;
        }
        let system = {
            let state = self.state.borrow();
            (state.viewing == ViewMode::GameList && !self.animations.is_playing(0))
                .then(|| state.system.clone())
                .flatten()
        };
        let view = system.and_then(|s| self.find_game_list_view(&s));
        let view = view.as_ref().map(|v| v.borrow());
        prefetch
            .get_or_insert_default()
            .advance(view.as_deref(), delta_time);
    }

    /// `render(parentTrans)`.
    pub fn render(&self, parent_trans: &Transform) {
        // Not in ES: while a view transition moves the camera, after its
        // first frame, the views' images still to load are left to the
        // loader thread (they show once loaded); its first frame and the
        // views at rest draw what they show loaded, as ES's
        let fresh = self.transition_fresh.replace(false);
        let wait =
            image_component::set_deferred_loads_wait(self.animations.is_playing(0) && !fresh);
        self.render_views(parent_trans);
        let _ = image_component::set_deferred_loads_wait(wait);

        // Not in ES: the first frame since the return from a game drew (and
        // loaded) what it shows; the textures `reloadAll` left for later
        // now load in the background, the system view's around the selected
        // system first
        if texture_resource::reloads_waiting() {
            texture_resource::queue_reloads();
            if let Some(sv) = self.system_list_view.borrow().as_ref() {
                sv.borrow().hurry_reloads();
            }
        }
    }

    /// The body of [`ViewController::render`].
    fn render_views(&self, parent_trans: &Transform) {
        let trans = self.camera.get() * *parent_trans;
        let trans_inverse = trans.inverse();

        // camera position, position + size
        let view_start = trans_inverse.translation();
        let (sw, sh) = screen_size();
        let view_end = trans_inverse * Vec3::new(sw, sh, 0.0);

        // Keep track of UI mode changes.
        ui_mode_controller::monitor_ui_mode();

        // Batocera: without a transition only the current view is on screen
        // (its neighbors at most touch its edges): it alone is drawn
        let current = self.current();
        if let Some(current) = current.filter(|_| !self.animations.is_playing(0)) {
            current.borrow_mut().render(&trans);
            self.render_overlays(parent_trans);
            return;
        }

        // MiSTer's menu core: the views slide with the camera
        let page = self.views_page();
        if let Some(spec) = page {
            renderer::begin_page_group(spec);
        }

        // draw systemview
        self.get_system_list_view().borrow_mut().render(&trans);

        // draw gamelists
        let mut i = 0;
        loop {
            let Some(view) = self.game_list_views.borrow().get(i).map(|(_, v)| v.clone()) else {
                break;
            };
            i += 1;
            let mut v = view.borrow_mut();
            // clipping
            let gui_start = v.get_position();
            let size = v.get_size();
            let gui_end = v.get_position() + Vec3::new(size.x, size.y, 0.0);

            if gui_end.x >= view_start.x
                && gui_end.y >= view_start.y
                && gui_start.x <= view_end.x
                && gui_start.y <= view_end.y
            {
                v.render(&trans);
            }
        }
        if page.is_some() {
            renderer::end_page_group();
        }

        self.render_overlays(parent_trans);
    }

    /// MiSTer's menu core (not in ES; see `renderer::pages`): while the
    /// `slide` transition plays, the camera group of the views it moves
    /// between: a page of the two screens, stacked (the system view and a
    /// game list, which ES places below it) or side by side (two game
    /// lists), the screen where the camera is. None for a move of more or
    /// less than a screen, or one that is not straight (nothing else in
    /// ES).
    fn views_page(&self) -> Option<renderer::PageSpec> {
        let (from, to) = self.slide.get()?;
        if !renderer::pages_wanted() || !self.animations.is_playing(0) {
            return None;
        }
        let (sw, sh) = screen_size();
        // (the views lie on whole screens: a pixel is far enough)
        let same = |a: f32, b: f32| (a - b).abs() < 0.5;
        let (layout, origin) = if same(from.y, to.y) && same((from.x - to.x).abs(), sw) {
            (
                renderer::PageLayout::Wide,
                Vec2::new(from.x.min(to.x), from.y),
            )
        } else if same(from.x, to.x) && same((from.y - to.y).abs(), sh) {
            (
                renderer::PageLayout::Tall,
                Vec2::new(from.x, from.y.min(to.y)),
            )
        } else {
            return None;
        };
        let cam = -self.camera.get().translation();
        Some(renderer::PageSpec {
            // (the views at these places)
            key: 2 << 56
                ^ u64::from(layout == renderer::PageLayout::Tall) << 48
                ^ u64::from(origin.x.to_bits()) << 16
                ^ u64::from(origin.y.to_bits()),
            layout,
            camera: Vec2::new(cam.x - origin.x, cam.y - origin.y),
            left_ms: self.animations.time_left(0),
            ahead: false,
        })
    }

    /// The end of `render`: the help prompts, the fade.
    fn render_overlays(&self, parent_trans: &Transform) {
        if window::peek_gui_id() == self.gui_id.get() {
            window::render_help_prompts_early();
        }

        // fade out
        let fade_opacity = self.fade_opacity.get();
        if fade_opacity != 0.0 {
            if !settings::get_bool("HideWindow") && self.lock_input.get() {
                // Batocera: we're launching a game, its splash fades in
                window::render_splash_screen(fade_opacity, false);
            } else {
                let (sw, sh) = screen_size();
                let fade_color = (fade_opacity * 255.0) as u8 as u32;
                renderer::set_matrix(parent_trans);
                renderer::draw_rect(0.0, 0.0, sw, sh, fade_color, fade_color);
            }
        }
    }

    /// Try to completely populate the GameListView map.
    /// Caches things so there's no pauses during transitions.
    ///
    /// Batocera: only with `PreloadUI` (off by default), and not for
    /// the systems the system view does not show; otherwise each view is
    /// made when first shown, and only the filters are set here (the system
    /// view's visible systems depend on them).
    pub fn preload(&self) {
        let systems = system_data::system_vector();
        if !settings::get_bool("PreloadUI") {
            for it in &systems {
                it.get_index().borrow_mut().reset_filters();
            }
            return;
        }

        let mut i = 1;
        let max = systems.len() + 1;

        let splash = settings::get_bool("SplashScreen");
        if splash {
            window::render_loading_screen("Preloading UI", i as f32 / max as f32, 255);
        }

        for it in &systems {
            if splash {
                i += 1;
                window::render_loading_screen("Preloading UI", i as f32 / max as f32, 255);
            }

            it.get_index().borrow_mut().reset_filters();
            if it.is_group_child_system() || !it.is_visible() {
                continue;
            }
            self.get_game_list_view(it);
        }
    }

    /// If a basic view detected a metadata change, it can request to
    /// recreate the current gamelist view (as it may change to be detailed).
    ///
    /// `reloadGameListView(IGameListView*, reloadTheme = false)`.
    pub fn reload_game_list_view(&self, view: &IGameListViewRef, reload_theme: bool) {
        let found = {
            let mut views = self.game_list_views.borrow_mut();
            views
                .iter()
                .position(|(_, v)| Rc::ptr_eq(v, view))
                .map(|i| views.remove(i))
        };
        if let Some((system, old)) = found {
            let is_current = self.current().is_some_and(|c| same_component(&c, &old));
            let (cursor, viewport_top) = {
                let mut v = old.borrow_mut();
                (v.get_cursor(), v.get_viewport_top())
            };
            self.remove_child(&old);

            if reload_theme {
                system.load_theme();
            }
            system.get_index().borrow_mut().set_ui_mode_filters();
            let new_view = self.get_game_list_view(&system);

            // to counter having come from a placeholder
            if !cursor.is_place_holder() {
                let mut v = new_view.borrow_mut();
                v.set_cursor(&cursor, false);
                v.set_viewport_top(viewport_top);
            }
            if is_current {
                let child: ComponentRef = new_view.clone();
                self.set_current(Some(child));
            }
            drop(old);
        }
        // Redisplay the current view
        if let Some(current) = self.current() {
            current.borrow_mut().on_show();
        }
    }

    /// `reloadGameListView(SystemData*, reloadTheme = false)`.
    pub fn reload_game_list_view_for(&self, system: &SystemDataRef, reload_theme: bool) {
        let view = self.get_game_list_view(system);
        self.reload_game_list_view(&view, reload_theme);
    }

    /// `reloadGameListView(this, reloadTheme)` from the view `view` itself:
    /// the view is busy, so the reload runs once it returns (right after
    /// `onFileChanged`, or after the current event).
    pub fn request_reload_game_list_view(&self, view: ComponentId, reload_theme: bool) {
        self.pending_reloads.borrow_mut().push((view, reload_theme));
        let weak = self.weak_self.clone();
        window::defer(move || {
            if let Some(this) = weak.upgrade() {
                this.flush_pending_reloads();
            }
        });
    }

    /// Serves the [`request_reload_game_list_view`] requests.
    ///
    /// [`request_reload_game_list_view`]: Self::request_reload_game_list_view
    fn flush_pending_reloads(&self) {
        while let Some((id, reload_theme)) = self.next_pending_reload() {
            let view = self
                .game_list_views
                .borrow()
                .iter()
                .find(|(_, v)| v.try_borrow().is_ok_and(|v| v.id() == id))
                .map(|(_, v)| v.clone());
            if let Some(view) = view {
                self.reload_game_list_view(&view, reload_theme);
            }
        }
    }

    fn next_pending_reload(&self) -> Option<(ComponentId, bool)> {
        let mut p = self.pending_reloads.borrow_mut();
        if p.is_empty() {
            None
        } else {
            Some(p.remove(0))
        }
    }

    /// Reload everything with a theme. When the "ThemeSet" setting changes,
    /// `theme_changed` is true.
    ///
    /// Batocera: the theme environment is installed again (the screen, the
    /// language or the settings may have changed); without `PreloadUI` only
    /// the gamelist shown is made again (with its cursor), the others when
    /// next shown, but every system's theme and filters are reloaded, as
    /// ES does for its preloaded views.
    pub fn reload_all(&self, theme_changed: bool) {
        crate::app::es_main::install_theme_environment();
        // Degauss: the user's logos listed again for the new views
        crate::app::user_logos::reset();

        let selected = (self.state.borrow().viewing == ViewMode::SystemSelect)
            .then(|| self.get_selected_system())
            .flatten();

        // clear all gamelistviews
        let mut cursor_map: Vec<(SystemDataRef, FileDataRef)> = Vec::new();
        let mut viewport_top_map: Vec<(SystemDataRef, i32)> = Vec::new();
        let old_views = std::mem::take(&mut *self.game_list_views.borrow_mut());
        for (system, view) in &old_views {
            // bundled custom collections are displayed by the bundle's view, don't restore their old cursor onto it
            if !Rc::ptr_eq(
                &collection_system_manager::get_system_to_view(system),
                system,
            ) {
                continue;
            }
            let mut v = view.borrow_mut();
            cursor_map.push((system.clone(), v.get_cursor()));
            viewport_top_map.push((system.clone(), v.get_viewport_top()));
        }
        for (_, view) in &old_views {
            self.remove_child(view);
        }
        drop(old_views);

        let preload_ui = settings::get_bool("PreloadUI");
        let shown = {
            let state = self.state.borrow();
            (state.viewing == ViewMode::GameList)
                .then(|| state.system.clone())
                .flatten()
        };
        let remade = |system: &SystemDataRef| {
            preload_ui || shown.as_ref().is_some_and(|s| Rc::ptr_eq(s, system))
        };

        // load themes, create gamelistviews and reset filters
        // (Batocera: the systems share their parsed theme files)
        let _theme_files = theme_data::FileCacheScope::new();
        let systems = system_data::system_vector();
        for system in &systems {
            system.load_theme();
            system.get_index().borrow_mut().reset_filters();
        }
        // Batocera: the first system's theme styles the menus and the screen
        apply_ui_theme();
        for (system, cursor) in &cursor_map {
            if !remade(system) {
                continue;
            }
            // a view of a system no longer listed (a collection removed)
            if !systems.iter().any(|s| Rc::ptr_eq(s, system)) {
                system.load_theme();
                system.get_index().borrow_mut().reset_filters();
            }
            self.get_game_list_view(system)
                .borrow_mut()
                .set_cursor(cursor, false);
        }

        if !theme_changed || !settings::get_bool("UseFullscreenPaging") {
            // restore index of first list item on display
            for (system, top) in &viewport_top_map {
                if remade(system) {
                    self.get_game_list_view(system)
                        .borrow_mut()
                        .set_viewport_top(*top);
                }
            }
        }

        // Rebuild SystemListView
        let old_system_view = self.system_list_view.borrow_mut().take();
        if let Some(old) = &old_system_view {
            self.remove_child(old);
        }
        drop(old_system_view);
        self.get_system_list_view();

        // update mCurrentView since the pointers changed
        let viewing = self.state.borrow().viewing;
        let first = || system_data::system_vector()[0].clone();
        if viewing == ViewMode::GameList {
            let system = self.state.borrow().get_system();
            let view: ComponentRef = self.get_game_list_view(&system);
            self.set_current(Some(view));
        } else if viewing == ViewMode::SystemSelect {
            // ES bugs fixed (as Batocera): the system under the cursor, not
            // the one the system view was opened on, and the camera stays
            // on it (ES moved it to the first system's place)
            let system = selected.unwrap_or_else(|| self.state.borrow().get_system());
            self.go_to_system_view(&system);
            let system_list_view = self.get_system_list_view();
            system_list_view.borrow_mut().go_to_system(&system, false);
            self.set_current(Some(system_list_view));
        } else {
            self.go_to_system_view(&first());
        }

        self.update_help_prompts();
    }

    pub fn get_state(&self) -> State {
        self.state.borrow().clone()
    }

    pub fn get_help_prompts(&self) -> Vec<HelpPrompt> {
        let mut prompts = Vec::new();
        let Some(current) = self.current() else {
            return prompts;
        };

        prompts = current.borrow_mut().get_help_prompts();
        if !is_start_menu_disabled() {
            prompts.push(("start".to_owned(), "menu".to_owned()));
        }

        prompts
    }

    pub fn get_help_style(&self) -> HelpStyle {
        let Some(current) = self.current() else {
            return HelpStyle::new();
        };

        current.borrow_mut().get_help_style()
    }

    /// `mCamera`.
    #[cfg(test)]
    pub fn get_camera(&self) -> Transform {
        self.camera.get()
    }

    /// `mFadeOpacity`.
    #[cfg(test)]
    pub fn get_fade_opacity(&self) -> f32 {
        self.fade_opacity.get()
    }

    /// `mLockInput`.
    #[cfg(test)]
    pub fn is_input_locked(&self) -> bool {
        self.lock_input.get()
    }

    /// `isAnimationPlaying(slot)`.
    pub fn is_animation_playing(&self, slot: usize) -> bool {
        self.animations.is_playing(slot)
    }

    /// `mCurrentView`.
    #[cfg(test)]
    pub fn get_current_view(&self) -> Option<ComponentRef> {
        self.current()
    }

    /// `mChildren`, for the window's broadcasts (`textInput`,
    /// `topWindow`, `onScreenSaverActivate`...).
    fn children_snapshot(&self) -> Vec<ComponentRef> {
        self.children.borrow().clone()
    }
}

/// The controller as a GUI of the window stack: forwards to the
/// [`ViewController`]; the `GuiComponent` defaults ES's controller inherits
/// (`textInput`, `onShow`, `topWindow`...) reach its children.
struct ViewControllerGui {
    base: GuiComponentBase,
    vc: Rc<ViewController>,
}

impl GuiComponent for ViewControllerGui {
    fn base(&self) -> &GuiComponentBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        &mut self.base
    }

    fn text_input(&mut self, text: &str) {
        for c in self.vc.children_snapshot() {
            c.borrow_mut().text_input(text);
        }
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.vc.input(config, input)
    }

    fn update(&mut self, delta_time: i32) {
        self.vc.update(delta_time);
    }

    fn render(&mut self, parent_trans: &Transform) {
        self.vc.render(parent_trans);
    }

    fn set_opacity(&mut self, opacity: u8) {
        self.base.opacity = opacity;
        for c in self.vc.children_snapshot() {
            c.borrow_mut().set_opacity(opacity);
        }
    }

    fn on_show(&mut self) {
        for c in self.vc.children_snapshot() {
            c.borrow_mut().on_show();
        }
    }

    fn on_hide(&mut self) {
        for c in self.vc.children_snapshot() {
            c.borrow_mut().on_hide();
        }
    }

    fn on_screen_saver_activate(&mut self) {
        self.vc.cancel_hold();
        for c in self.vc.children_snapshot() {
            c.borrow_mut().on_screen_saver_activate();
        }
    }

    fn on_screen_saver_deactivate(&mut self) {
        for c in self.vc.children_snapshot() {
            c.borrow_mut().on_screen_saver_deactivate();
        }
    }

    fn top_window(&mut self, is_top: bool) {
        if !is_top {
            self.vc.cancel_hold();
        }
        for c in self.vc.children_snapshot() {
            c.borrow_mut().top_window(is_top);
        }
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        self.vc.get_help_prompts()
    }

    fn get_help_style(&mut self) -> HelpStyle {
        self.vc.get_help_style()
    }

    /// Batocera's `ViewController::hitTest`: the views with the camera,
    /// the current one last (its own rectangle is not a hit).
    ///
    /// Batocera bug fixed: the mouse ignored `mLockInput`, so a click
    /// during the launch animation could launch the game a second time (a
    /// theme's `onclick="launch"`) and a row click or a carousel drag moved
    /// the cursor during a rollover. While the input is locked nothing is
    /// under the pointer (what was hovered is left), as for the pads and
    /// the keyboard.
    fn hit_test(&mut self, x: i32, y: i32, parent_trans: &Transform, hits: &mut HitTest) -> bool {
        let locked = self.vc.lock_input.get();
        let (x, y) = if locked { (-1, -1) } else { (x, y) };
        let trans = self.vc.camera.get() * *parent_trans;
        let current = self.vc.current();
        let mut hit = false;
        // (by index: no copy of the list while the pointer moves)
        let mut i = 0;
        loop {
            let Some(child) = self.vc.children.borrow().get(i).cloned() else {
                break;
            };
            i += 1;
            if current.as_ref().is_none_or(|c| !Rc::ptr_eq(c, &child)) {
                hit |= mouse::hit_test_child(&child, x, y, &trans, hits);
            }
        }
        if let Some(current) = current {
            mouse::hit_test_child(&current, x, y, &trans, hits);
        }
        hit && !locked
    }

    /// Batocera: START's MENU prompt opens the main menu; the others are
    /// the current view's.
    fn help_prompt_action(&mut self, button: &str) -> bool {
        if button == "start" && !is_start_menu_disabled() {
            window::push_gui(gui_component::make(GuiMenu::new()));
            return true;
        }
        self.vc
            .current()
            .is_some_and(|c| c.borrow_mut().help_prompt_action(button))
    }
}

/// Fixtures shared by the view tests: systems on temporary ROM folders,
/// a keyboard configuration and a stand-in gamelist view.
#[cfg(test)]
pub(crate) mod test_util {
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;

    use crate::app::file_data::{FileChangeType, FileDataRef};
    use crate::app::system_data::{self, SystemData, SystemDataRef, SystemEnvironmentData};
    use crate::app::views::gamelist::i_game_list_view::IGameListView;
    use crate::core::components::test_util::Recorder;
    use crate::core::gui_component::{GuiComponent, GuiComponentBase};
    use crate::core::help_prompt::HelpPrompt;
    use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig, InputType};
    use crate::core::math::{Transform, Vec2};
    use crate::core::settings;
    use crate::core::theme_data::ThemeData;
    use crate::core::utils::file_system_util::{set_home_path, test_home_lock};

    /// A test environment: the settings / home lock, a temporary home and
    /// ROM folder, a 1280x720 recording renderer.
    pub(crate) struct Env {
        _lock: crate::core::test_lock::TestLock,
        _dir: tempfile::TempDir,
        pub roms: String,
        pub rec: Recorder,
    }

    impl Env {
        /// Writes `text` at `rel` under the ROM folder.
        pub(crate) fn write(&self, rel: &str, text: &str) {
            let p = format!("{}/{rel}", self.roms);
            fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
    }

    /// Locks the process-wide settings and home, with ES's defaults for
    /// what the views read, and an empty system vector.
    pub(crate) fn setup() -> Env {
        let lock = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = format!("{}/home", dir.path().to_str().unwrap());
        let roms = format!("{}/roms", dir.path().to_str().unwrap());
        fs::create_dir_all(format!("{home}/.emulationstation")).unwrap();
        fs::create_dir_all(&roms).unwrap();
        set_home_path(&home);
        crate::test_support::set_gamelist_settings();
        for (k, v) in [
            ("MoveCarousel", true),
            ("QuickSystemSelect", true),
            ("ScreenSaverControls", true),
            ("SplashScreen", false),
            ("DisableKidStartMenu", true),
            ("DisableKioskStartMenu", false),
            ("Debug", false),
            ("UseFullscreenPaging", false),
        ] {
            settings::set_bool(k, v);
        }
        settings::set_string("SaveGamelistsMode", "never");
        settings::set_string("UIMode", "Full");
        settings::set_string("TransitionStyle", "slide");
        settings::set_string("GamelistViewStyle", "automatic");
        settings::set_string("StartupSystem", "");
        settings::set_string("PowerSaverMode", "disabled");
        // (and forget whether a previous test loaded system metadata)
        SystemData::delete_systems();
        crate::core::components::register_theme_extras();
        let rec = Recorder::install(1280, 720);
        Env {
            _lock: lock,
            _dir: dir,
            roms,
            rec,
        }
    }

    /// Creates the system `name` on `roms/<name>` holding `files` (paths
    /// relative to its folder, `.nes` games) and adds it to the system
    /// vector. Write the gamelist and the theme first.
    pub(crate) fn add_system(env: &Env, name: &str, files: &[&str]) -> SystemDataRef {
        let path = format!("{}/{name}", env.roms);
        fs::create_dir_all(&path).unwrap();
        for f in files {
            env.write(&format!("{name}/{f}"), "");
        }
        let env_data = SystemEnvironmentData {
            start_path: path,
            search_extensions: vec![".nes".to_owned()],
            launch_command: "true".to_owned(),
            ..SystemEnvironmentData::default()
        };
        let system = SystemData::new(
            name,
            &format!("{name} full"),
            Rc::new(env_data),
            name,
            false,
        );
        system_data::with_system_vector(|v| v.push(system.clone()));
        system
    }

    /// Loads the systems of an `es_systems.cfg` made of `systems` (each
    /// `(name, inner XML)`, ROMs under `roms/<name>`), without collections.
    /// Call [`unload_systems`] at the end.
    pub(crate) fn load_systems(env: &Env, systems: &[(&str, &str)]) -> Vec<SystemDataRef> {
        crate::app::collection_system_manager::ensure_init_for_tests();
        let home = crate::core::utils::file_system_util::get_home_path();
        let mut xml = String::from("<systemList>");
        for (name, inner) in systems {
            xml += &format!(
                "<system><name>{name}</name><fullname>{name} full</fullname>\
                 <path>{}/{name}</path><extension>.nes</extension><command>true</command>\
                 <platform>{name}</platform><theme>{name}</theme>{inner}</system>",
                env.roms
            );
        }
        xml += "</systemList>";
        fs::write(format!("{home}/.emulationstation/es_systems.cfg"), xml).unwrap();
        settings::set_string("CollectionSystemsAuto", "");
        assert!(SystemData::load_config(false));
        system_data::system_vector()
    }

    /// Forgets what [`load_systems`] loaded. The collection manager stays
    /// (its `deinit` needs its own tests' view double); it goes with the
    /// test's thread.
    pub(crate) fn unload_systems() {
        crate::core::window::flush_deferred();
        SystemData::delete_systems();
    }

    const KEYS: [(&str, i32); 12] = [
        ("up", 1),
        ("down", 2),
        ("left", 3),
        ("right", 4),
        ("a", 5),
        ("b", 6),
        ("x", 7),
        ("y", 8),
        ("start", 9),
        ("select", 10),
        ("leftshoulder", 11),
        ("rightshoulder", 12),
    ];

    /// A keyboard with one key per button.
    pub(crate) fn keyboard() -> InputConfig {
        let c = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        for (name, id) in KEYS {
            c.map_input(
                name,
                Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true),
            );
        }
        c
    }

    /// The key of `button`, pressed (`value` 1) or released (0).
    pub(crate) fn key(button: &str, value: i32) -> Input {
        let id = KEYS.iter().find(|(n, _)| *n == button).unwrap().1;
        Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true)
    }

    /// Batocera's background music in the [`Env`]'s home (take the `Env`
    /// first, it holds the lock): the fake audio device, `audio.bgmusic` on,
    /// one song per folder of `songs` (relative to
    /// `~/.emulationstation/music`, `""` for the folder itself). The music
    /// stops on drop.
    pub(crate) struct Music;

    impl Music {
        pub(crate) fn install(songs: &[&str]) -> Self {
            use crate::core::audio::wave::test_util::{s16, wav};
            crate::core::audio::set_device_factory(Some(
                crate::core::audio_manager::tests::open_fake,
            ));
            let home = crate::core::utils::file_system_util::get_home_path();
            for folder in songs {
                let dir = format!("{home}/.emulationstation/music/{folder}");
                fs::create_dir_all(&dir).unwrap();
                let data = wav(1, 2, 44100, 16, 4, &s16(&[0; 2000]));
                fs::write(format!("{dir}/song.wav"), data).unwrap();
            }
            settings::set_bool("audio.bgmusic", true);
            settings::set_bool("audio.persystem", false);
            settings::set_bool("audio.thememusics", true);
            settings::set_bool("audio.useFavoriteMusic", false);
            settings::set_bool("audio.display_titles", false);
            crate::core::audio_manager::stop_music(false);
            crate::core::audio_manager::resume_music();
            Self
        }

        /// The folder of the song playing, relative to the music folder.
        pub(crate) fn playing() -> Option<String> {
            let path = crate::core::audio_manager::get_current_song_path();
            let music = format!(
                "{}/.emulationstation/music/",
                crate::core::utils::file_system_util::get_home_path()
            );
            let rel = path.strip_prefix(&music)?;
            Some(
                rel.strip_suffix("song.wav")?
                    .trim_end_matches('/')
                    .to_owned(),
            )
        }
    }

    impl Drop for Music {
        fn drop(&mut self) {
            crate::core::audio_manager::deinit();
            crate::core::audio_manager::resume_music();
            while crate::core::window::take_posted().is_some() {}
        }
    }

    pub(crate) type Log = Rc<RefCell<Vec<String>>>;

    /// A gamelist view recording what the controller asks of it.
    pub(crate) struct FakeView {
        base: GuiComponentBase,
        root: FileDataRef,
        theme: Rc<ThemeData>,
        log: Log,
    }

    impl FakeView {
        pub(crate) fn new(system: &SystemDataRef, log: &Log) -> Self {
            let mut base = GuiComponentBase::new();
            base.set_size_raw(Vec2::new(1280.0, 720.0));
            Self {
                base,
                root: system.get_root_folder().clone(),
                theme: Rc::new(ThemeData::new()),
                log: log.clone(),
            }
        }

        fn push(&self, what: &str) {
            let name = self.root.get_system().get_name().to_owned();
            self.log.borrow_mut().push(format!("{name} {what}"));
        }
    }

    impl GuiComponent for FakeView {
        fn base(&self) -> &GuiComponentBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut GuiComponentBase {
            &mut self.base
        }
        fn input(&mut self, _config: &InputConfig, input: Input) -> bool {
            self.push(&format!("input {}", input.id));
            true
        }
        fn render(&mut self, _parent_trans: &Transform) {
            self.push("render");
        }
        fn on_show(&mut self) {
            self.push("show");
        }
        fn on_hide(&mut self) {
            self.push("hide");
        }
        fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
            vec![("a".to_owned(), "launch".to_owned())]
        }
    }

    impl IGameListView for FakeView {
        fn on_file_changed(&mut self, file: &FileDataRef, change: FileChangeType) {
            self.push(&format!("changed {} {change:?}", file.get_name()));
        }
        fn on_theme_changed(&mut self, _theme: &Rc<ThemeData>) {}
        fn set_theme(&mut self, theme: &Rc<ThemeData>) {
            self.theme = theme.clone();
        }
        fn get_theme(&self) -> Rc<ThemeData> {
            self.theme.clone()
        }
        fn get_cursor(&mut self) -> FileDataRef {
            self.root.get_children()[0].clone()
        }
        fn set_cursor(&mut self, file: &FileDataRef, refresh: bool) {
            self.push(&format!("cursor {} {refresh}", file.get_name()));
        }
        fn get_viewport_top(&mut self) -> i32 {
            0
        }
        fn set_viewport_top(&mut self, _index: i32) {}
        fn remove(&mut self, _game: &FileDataRef, _delete_file: bool, _refresh_view: bool) {}
        fn get_name(&self) -> &'static str {
            "basic"
        }
        fn launch(&mut self, _game: &FileDataRef) {}
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::*;
    use super::*;
    use crate::core::components::i_list::IListComponent;

    /// Adds stand-in views for `systems`, positioned like
    /// `getGameListView` does.
    fn fake_views(vc: &ViewController, systems: &[SystemDataRef], log: &Log) {
        for s in systems {
            let v = gui_component::make(FakeView::new(s, log));
            let id = vc.get_system_id(s);
            v.borrow_mut().set_position(id as f32 * 1280.0, 1440.0, 0.0);
            vc.insert_game_list_view(s, v.clone(), v);
        }
    }

    fn three_systems(env: &Env) -> Vec<SystemDataRef> {
        ["a", "b", "c"]
            .iter()
            .map(|n| add_system(env, n, &[&format!("{n}1.nes"), &format!("{n}2.nes")]))
            .collect()
    }

    fn cam(vc: &ViewController) -> Vec3 {
        -vc.get_camera().translation()
    }

    /// MiSTer: the warning before a launch whose system options an old
    /// Main_MiSTer ignores names them, then asks.
    #[test]
    fn ignored_mister_options_are_named() {
        let mvs = mister::mgl::MglOption {
            name: "System Type".into(),
            value: "Arcade(MVS)".into(),
            page: None,
            default: false,
        };
        let text = ignored_options_text(&[&mvs]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("WARNING: MAIN_MISTER IS TOO OLD"));
        assert_eq!(lines[1], "System Type: Arcade(MVS)");
        assert!(lines[2].contains("20261203"));
        assert_eq!(lines[3], "DO YOU WANT TO LAUNCH IT ANYWAY?");
    }

    #[test]
    fn game_list_view_type_follows_the_setting() {
        let _env = setup();
        init();
        let vc = get();
        for (pref, ty) in [
            ("automatic", GameListViewType::Automatic),
            ("basic", GameListViewType::Basic),
            ("detailed", GameListViewType::Detailed),
            ("grid", GameListViewType::Grid),
            ("video", GameListViewType::Video),
            ("unknown", GameListViewType::Automatic),
        ] {
            settings::set_string("GamelistViewStyle", pref);
            assert_eq!(vc.get_game_list_view_type(), ty);
        }
        deinit();
    }

    #[test]
    fn system_view_navigation_with_instant_transition() {
        let env = setup();
        let systems = three_systems(&env);
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        assert_eq!(vc.get_state().viewing, ViewMode::Nothing);

        vc.go_to_system_view(&systems[1]);
        let state = vc.get_state();
        assert_eq!(state.viewing, ViewMode::SystemSelect);
        assert!(Rc::ptr_eq(&state.get_system(), &systems[1]));
        let sv = vc.get_system_list_view();
        assert_eq!(sv.borrow().get_position(), Vec3::new(1280.0, 720.0, 0.0));
        assert!(Rc::ptr_eq(&sv.borrow().get_selected_system(), &systems[1]));
        assert!(sv.borrow().is_showing());

        // the instant transition jumps at the next update
        assert_eq!(cam(&vc), Vec3::ZERO);
        vc.update(16);
        assert_eq!(cam(&vc), Vec3::new(1280.0, 720.0, 0.0));

        let prompts = vc.get_help_prompts();
        let buttons: Vec<&str> = prompts.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(buttons, ["left/right", "a", "x", "select", "start"]);
        deinit();
    }

    #[test]
    fn slide_transition_eases_the_camera_into_the_gamelist() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);

        vc.go_to_system_view(&systems[1]);
        vc.update(200);
        // cubic ease out: 1 + (t - 1)^3 at t = 0.5
        assert_eq!(cam(&vc), Vec3::new(1280.0 * 0.875, 720.0 * 0.875, 0.0));
        vc.update(200);
        assert_eq!(cam(&vc), Vec3::new(1280.0, 720.0, 0.0));
        assert!(!vc.is_animation_playing(0));

        vc.go_to_game_list(&systems[1]);
        assert_eq!(vc.get_state().viewing, ViewMode::GameList);
        assert!(!vc.get_system_list_view().borrow().is_showing());
        assert_eq!(log.borrow().as_slice(), ["b show"]);
        vc.update(200);
        assert_eq!(cam(&vc), Vec3::new(1280.0, 720.0 + 720.0 * 0.875, 0.0));
        vc.update(200);
        assert_eq!(cam(&vc), Vec3::new(1280.0, 1440.0, 0.0));

        // the system list follows the gamelist when entering another one
        vc.go_to_system_view(&systems[1]);
        vc.update(400);
        vc.go_to_game_list(&systems[2]);
        assert_eq!(
            vc.get_system_list_view().borrow().get_position(),
            Vec3::new(2560.0, 720.0, 0.0)
        );
        // the camera moved by the same offset: no horizontal slide
        assert_eq!(cam(&vc), Vec3::new(2560.0, 720.0, 0.0));
        deinit();
    }

    #[test]
    fn the_views_of_a_slide_are_a_camera_group() {
        use crate::core::renderer::{PageLayout, pages::spy};
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        let groups = spy::install(1280, 720);
        let frame = || {
            vc.render(&Transform::IDENTITY);
            renderer::swap_buffers();
            groups.borrow_mut().pop().unwrap()
        };
        // from nowhere to the system view: not a straight screen's move
        vc.go_to_system_view(&systems[1]);
        vc.update(200);
        assert!(frame().is_none());
        vc.update(200);
        assert!(frame().is_none());
        // into the game list: the system view over it, the screen 87.5 %
        // of the way down
        vc.go_to_game_list(&systems[1]);
        vc.update(200);
        let (spec, start, _) = frame().unwrap();
        assert_eq!(spec.layout, PageLayout::Tall);
        assert_eq!(spec.camera, Vec2::new(0.0, 720.0 * 0.875));
        assert_eq!(start, 0);
        vc.update(200);
        assert!(frame().is_none());
        // back up: the same page
        vc.go_to_system_view(&systems[1]);
        vc.update(100);
        let (back, _, _) = frame().unwrap();
        assert_eq!(back.key, spec.key);
        assert!(back.camera.y > 0.0 && back.camera.y < 720.0);
        drop(renderer::deinit());
        deinit();
    }

    #[test]
    fn slide_rollover_locks_input_and_restores_the_view() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[2]);
        vc.go_to_game_list(&systems[2]);
        vc.update(400);
        vc.update(400);
        assert_eq!(cam(&vc), Vec3::new(2560.0, 1440.0, 0.0));

        // next from the last system: right rollover
        vc.go_to_next_game_list();
        assert!(vc.is_input_locked());
        let a = vc.find_game_list_view(&systems[0]).unwrap();
        assert_eq!(a.borrow().get_position(), Vec3::new(3840.0, 1440.0, 0.0));
        let config = keyboard();
        log.borrow_mut().clear();
        assert!(vc.input(&config, key("a", 1)));
        assert!(log.borrow().is_empty());

        vc.update(400);
        assert!(!vc.is_input_locked());
        assert_eq!(a.borrow().get_position(), Vec3::new(0.0, 1440.0, 0.0));
        assert_eq!(cam(&vc), Vec3::new(0.0, 1440.0, 0.0));

        // previous from the first system: left rollover
        vc.go_to_prev_game_list();
        assert!(vc.is_input_locked());
        let c = vc.find_game_list_view(&systems[2]).unwrap();
        assert_eq!(c.borrow().get_position(), Vec3::new(-1280.0, 1440.0, 0.0));
        vc.update(400);
        assert_eq!(c.borrow().get_position(), Vec3::new(2560.0, 1440.0, 0.0));
        assert_eq!(cam(&vc), Vec3::new(2560.0, 1440.0, 0.0));
        deinit();
    }

    /// Batocera bug fixed: while the input is locked (a rollover, the
    /// launch animation) the mouse finds nothing under the pointer, as the
    /// pads and the keyboard are ignored.
    #[test]
    fn the_mouse_respects_the_input_lock() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[2]);
        vc.go_to_game_list(&systems[2]);
        vc.update(400);
        vc.update(400);
        let gui = get_gui();
        let hit = || {
            let mut hits = HitTest::new();
            let hit = mouse::hit_test_child(&gui, 640, 360, &Transform::IDENTITY, &mut hits);
            (hit, hits.components().count())
        };
        let (_, count) = hit();
        assert!(count >= 1, "the current view");

        vc.go_to_next_game_list();
        assert!(vc.is_input_locked());
        assert_eq!(hit(), (false, 0), "nothing while locked");

        vc.update(400);
        assert!(!vc.is_input_locked());
        assert!(hit().1 >= 1);
        deinit();
    }

    #[test]
    fn fade_transition_fades_out_moves_then_fades_in() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        vc.update(1);
        assert_eq!(cam(&vc), Vec3::new(0.0, 1440.0, 0.0));

        settings::set_string("TransitionStyle", "fade");
        vc.go_to_game_list(&systems[1]);
        vc.update(120);
        assert_eq!(vc.get_fade_opacity(), 0.5);
        assert_eq!(cam(&vc), Vec3::new(0.0, 1440.0, 0.0));
        vc.update(120);
        assert_eq!(vc.get_fade_opacity(), 1.0);
        assert_eq!(cam(&vc), Vec3::new(1280.0, 1440.0, 0.0));
        // 320 ms wait, then the reversed fade
        vc.update(320);
        assert_eq!(vc.get_fade_opacity(), 1.0);
        vc.update(120);
        assert_eq!(vc.get_fade_opacity(), 0.5);
        vc.update(120);
        assert_eq!(vc.get_fade_opacity(), 0.0);
        assert!(!vc.is_animation_playing(0));

        // back to the same screen while half faded out: the fade out is
        // skipped. ES quirk: the fast-forward reads mFadeOpacity after the
        // skipped half set it to 1, so the fade in restarts from black.
        vc.go_to_game_list(&systems[2]);
        vc.update(120);
        assert_eq!(vc.get_fade_opacity(), 0.5);
        vc.go_to_game_list(&systems[1]);
        assert_eq!(vc.get_fade_opacity(), 1.0);
        vc.update(60);
        assert_eq!(vc.get_fade_opacity(), 0.75);
        assert_eq!(cam(&vc), Vec3::new(1280.0, 1440.0, 0.0));
        deinit();
    }

    #[test]
    fn launch_zooms_on_the_target_and_locks_input() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[1]);
        vc.go_to_game_list(&systems[1]);
        vc.update(1);
        log.borrow_mut().clear();

        // not a game
        let root = systems[1].get_root_folder().clone();
        vc.launch(&root, Vec3::new(640.0, 360.0, 0.0));
        assert!(!vc.is_input_locked());
        assert!(log.borrow().is_empty());

        settings::set_string("TransitionStyle", "slide");
        let game = root.get_children()[0].clone();
        vc.launch(&game, Vec3::new(740.0, 410.0, 0.0));
        assert!(vc.is_input_locked());
        assert_eq!(log.borrow().as_slice(), ["b hide"]);
        assert!(vc.input(&keyboard(), key("start", 1)));

        vc.update(750);
        assert_eq!(vc.get_fade_opacity(), 0.25);
        let c = vc.get_camera();
        assert_eq!(c.m[0], 1.8125);
        // halfway between the screen center and the target
        let center = (Vec3::new(1280.0 + 640.0, 1440.0 + 360.0, 0.0)
            + Vec3::new(1280.0 + 740.0, 1440.0 + 410.0, 0.0))
            / 2.0;
        let p = c * center;
        assert!(
            (p.x - 640.0).abs() < 0.05 && (p.y - 360.0).abs() < 0.05,
            "{p:?}"
        );
        // the launch itself is not run here (it would start the emulator)
        deinit();
    }

    /// Batocera: the entry of a game with several versions launches the
    /// default one, or asks which.
    #[test]
    fn launch_of_a_game_with_versions() {
        use crate::app::file_data::versions;
        use crate::app::guis::gui_settings::GuiSettings;
        let env = setup();
        let systems = three_systems(&env);
        settings::set_string("TransitionStyle", "slide");
        settings::set_bool(versions::GROUP, true);
        init();
        let vc = get();
        let games = systems[0].get_root_folder().get_children().clone();
        games[1]
            .metadata
            .borrow_mut()
            .set(versions::PARENT_KEY, games[0].get_path());
        let center = Vec3::new(640.0, 360.0, 0.0);
        let asking =
            || window::peek_gui().is_some_and(|gui| gui.borrow().as_any().is::<GuiSettings>());

        // asked: nothing starts until a version is chosen
        settings::set_bool(versions::ASK, true);
        vc.launch(&games[0], center);
        assert!(asking() && !vc.is_input_locked());
        window::remove_gui(window::peek_gui().unwrap().borrow().id());
        // the version itself, once chosen, and a game without versions
        vc.launch_version(&games[0], center);
        assert!(!asking() && vc.is_input_locked());
        deinit();

        init();
        settings::set_bool(versions::ASK, false);
        get().launch(&games[0], center);
        assert!(!asking() && get().is_input_locked());
        deinit();
    }

    #[test]
    fn launch_without_a_current_view() {
        let env = setup();
        let systems = three_systems(&env);
        settings::set_string("TransitionStyle", "slide");
        init();
        let vc = get();
        // ES bug fixed: no view shown yet, no crash
        let game = systems[0].get_root_folder().get_children()[0].clone();
        vc.launch(&game, Vec3::new(640.0, 360.0, 0.0));
        assert!(vc.is_input_locked());
        vc.update(750);
        assert_eq!(vc.get_fade_opacity(), 0.25);
        deinit();
    }

    #[test]
    fn fade_launch_fades_to_black() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        vc.update(1);

        settings::set_string("TransitionStyle", "fade");
        let game = systems[0].get_root_folder().get_children()[1].clone();
        vc.launch(&game, Vec3::new(640.0, 360.0, 0.0));
        vc.update(400);
        assert_eq!(vc.get_fade_opacity(), 0.5);
        assert_eq!(cam(&vc), Vec3::new(0.0, 1440.0, 0.0));
        deinit();
    }

    #[test]
    fn launch_runs_from_the_window_update() {
        // the controller's update is up the stack when the launch hides
        // every GUI: the launch must not borrow it again
        let env = setup();
        let systems = three_systems(&env);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        window::update(1);

        for style in ["fade", "slide"] {
            settings::set_string("TransitionStyle", style);
            let game = systems[0].get_root_folder().get_children()[1].clone();
            vc.launch(&game, Vec3::new(640.0, 360.0, 0.0));
            assert!(vc.is_input_locked());
            // out, launch (`true`), back in
            for _ in 0..4 {
                window::update(1000);
            }
            assert!(!vc.is_input_locked(), "{style}");
        }
        deinit();
    }

    #[test]
    fn file_changes_reach_the_system_view_only() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        init();
        let vc = get();
        fake_views(&vc, &systems[..2], &log);
        let game = systems[1].get_root_folder().get_children()[0].clone();
        vc.on_file_changed(&game, FileChangeType::FileMetadataChanged);
        assert_eq!(
            log.borrow().as_slice(),
            ["b changed b1 FileMetadataChanged"]
        );
        let game = systems[2].get_root_folder().get_children()[0].clone();
        vc.on_file_changed(&game, FileChangeType::FileSorted);
        assert_eq!(log.borrow().len(), 1);

        vc.remove_game_list_view(&systems[1]);
        assert!(vc.find_game_list_view(&systems[1]).is_none());
        assert_eq!(vc.children.borrow().len(), 1);
        deinit();
    }

    #[test]
    fn render_draws_the_views_the_camera_touches() {
        let env = setup();
        let mut systems = three_systems(&env);
        systems.push(add_system(&env, "d", &["d1.nes"]));
        let log = Log::default();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[1]);
        vc.go_to_game_list(&systems[1]);
        vc.update(1);
        log.borrow_mut().clear();
        // Batocera: no transition, the current view alone
        vc.render(&Transform::IDENTITY);
        assert_eq!(log.borrow().as_slice(), ["b render"]);

        // during a transition, every view the camera touches
        settings::set_string("TransitionStyle", "slide");
        vc.go_to_game_list(&systems[2]);
        log.borrow_mut().clear();
        vc.render(&Transform::IDENTITY);
        let mut rendered: Vec<String> = log.borrow().clone();
        rendered.sort();
        // ES quirk: the bounds are inclusive, so the neighbours whose edge
        // touches the screen are rendered too
        assert_eq!(rendered, ["a render", "b render", "c render"]);
        env.rec.frame();
        deinit();
    }

    #[test]
    fn kid_mode_without_start_menu_forwards_start() {
        let env = setup();
        settings::set_string("UIMode", "Kid");
        let systems = three_systems(&env);
        let log = Log::default();
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        log.borrow_mut().clear();
        assert!(vc.input(&keyboard(), key("start", 1)));
        assert_eq!(log.borrow().as_slice(), ["a input 9"]);
        let prompts = vc.get_help_prompts();
        assert_eq!(prompts, [("a".to_owned(), "launch".to_owned())]);
        deinit();
        settings::set_string("UIMode", "Full");
    }

    #[test]
    fn kiosk_mode_disables_the_start_menu_when_asked() {
        let _env = setup();
        settings::set_bool("DisableKioskStartMenu", true);
        assert!(!is_start_menu_disabled(), "full mode");
        settings::set_bool("ForceKiosk", true);
        assert!(is_start_menu_disabled());
        settings::set_bool("DisableKioskStartMenu", false);
        assert!(!is_start_menu_disabled(), "kid mode's setting alone");
        settings::set_bool("ForceKiosk", false);
    }

    #[test]
    fn go_to_start_falls_back_to_the_system_view() {
        let env = setup();
        let systems = three_systems(&env);
        settings::set_string("StartupSystem", "missing");
        init();
        let vc = get();
        vc.go_to_start();
        assert_eq!(settings::get_string("StartupSystem"), "");
        assert_eq!(vc.get_state().viewing, ViewMode::SystemSelect);
        assert!(Rc::ptr_eq(&vc.get_state().get_system(), &systems[0]));
        deinit();
    }

    #[test]
    fn the_start_view_appears_at_once_on_a_batocera_installation() {
        for batocera in [false, true] {
            let env = setup();
            let systems = three_systems(&env);
            crate::core::installation::set_batocera_for_test(batocera);
            settings::set_string("TransitionStyle", "fade");
            settings::set_string("StartupSystem", systems[1].get_name());
            init();
            let vc = get();
            vc.go_to_start_at_startup();
            assert!(Rc::ptr_eq(&vc.get_state().get_system(), &systems[1]));
            // ES: the fade to the start system plays, from black;
            // Batocera's goToStart(true): the view at once
            assert_eq!(vc.is_animation_playing(0), !batocera);
            if batocera {
                assert_eq!(vc.get_fade_opacity(), 0.0);
                assert_eq!(cam(&vc).x, 1280.0);
            }
            deinit();
        }
    }

    #[test]
    fn the_window_gui_forwards_to_the_controller() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        let gui = get_gui();
        assert_eq!(window::peek_gui_id(), Some(gui.borrow().id()));
        log.borrow_mut().clear();
        window::input(&keyboard(), key("b", 1));
        assert_eq!(log.borrow().as_slice(), ["a input 6"]);
        gui.borrow_mut().on_hide();
        assert_eq!(log.borrow().len(), 4);
        deinit();
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 0);
    }

    // Batocera ------------------------------------------------------------

    thread_local! {
        /// The volume changes asked by the right stick.
        pub(super) static VOLUME_CHANGES: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
    }

    /// A Batocera theme for `system` (`formatVersion` 7) with `attrs` on
    /// `<theme>` and `body` inside it.
    fn write_batocera_theme(env: &Env, system: &str, attrs: &str, body: &str) {
        env.write(
            &format!("{system}/theme.xml"),
            &format!("<theme {attrs}><formatVersion>7</formatVersion>{body}</theme>"),
        );
    }

    #[test]
    fn view_transitions_follow_batocera() {
        let env = setup();
        write_batocera_theme(
            &env,
            "nes",
            "defaultTransition=\"fade\"",
            "<view name=\"basic\"><text name=\"t\"/></view>",
        );
        let nes = add_system(&env, "nes", &["a.nes"]);
        let theme = nes.get_theme();
        assert!(theme.is_batocera());
        for (style, with_theme, without) in [
            ("auto", "fade", "slide"),
            // empty: the theme's, else instant (Batocera)
            ("", "fade", ""),
            ("fade & slide", "slide", "slide"),
            ("fade", "fade", "fade"),
            ("slide", "slide", "slide"),
            ("instant", "instant", "instant"),
        ] {
            settings::set_string("TransitionStyle", style);
            assert_eq!(view_transition_style(Some(&theme)), with_theme, "{style}");
            assert_eq!(view_transition_style(None), without, "{style}");
            // a RetroPie theme has no default transition
            assert_eq!(view_transition_style(Some(&ThemeData::new())), without);
        }
        settings::set_string("PowerSaverMode", "instant");
        assert_eq!(view_transition_style(Some(&theme)), "instant");
        settings::set_string("PowerSaverMode", "disabled");
    }

    #[test]
    fn game_transition_follows_batocera() {
        let _env = setup();
        for (game, view, expected) in [
            ("auto", "auto", "fast slide"),
            ("", "", "fast slide"),
            ("auto", "fade", "fade"),
            ("auto", "fade & slide", "slide"),
            ("auto", "instant", "instant"),
            ("fast fade", "slide", "fast fade"),
            ("fast slide", "fade", "fast slide"),
            ("fade & slide", "fade", "slide"),
        ] {
            settings::set_string("GameTransitionStyle", game);
            settings::set_string("TransitionStyle", view);
            assert_eq!(game_transition_style(), expected, "{game} / {view}");
        }
        settings::set_string("PowerSaverMode", "instant");
        assert_eq!(game_transition_style(), "instant");
        settings::set_string("PowerSaverMode", "disabled");
        settings::set_string("GameTransitionStyle", "auto");

        assert_eq!(launch_durations("fade"), (800, 800, true));
        assert_eq!(launch_durations("fast fade"), (400, 800, true));
        assert_eq!(launch_durations("slide"), (1500, 600, false));
        assert_eq!(launch_durations("fast slide"), (750, 600, false));
        assert_eq!(launch_durations("instant"), (10, 10, false));
    }

    #[test]
    fn fast_launch_effects_and_the_launch_splash() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        vc.update(1);

        // fast fade: half of the fade's 800 ms
        settings::set_string("GameTransitionStyle", "fast fade");
        let game = systems[0].get_root_folder().get_children()[0].clone();
        vc.launch(&game, Vec3::new(640.0, 360.0, 0.0));
        vc.update(200);
        assert_eq!(vc.get_fade_opacity(), 0.5);
        // the splash is drawn instead of black while launching
        env.rec.frame();
        vc.render(&Transform::IDENTITY);
        assert!(!env.rec.frame().is_empty());
        deinit();

        // auto: TransitionStyle's auto is a fast slide (750 ms)
        settings::set_string("GameTransitionStyle", "auto");
        settings::set_string("TransitionStyle", "auto");
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        vc.update(1000);
        vc.launch(&game, Vec3::new(640.0, 360.0, 0.0));
        vc.update(375);
        assert_eq!(vc.get_fade_opacity(), 0.25);
        deinit();
        window::close_splash_screen();
    }

    #[test]
    fn incompatible_extension_asks_before_launching() {
        let env = setup();
        env.write("nes/a.nes", "");
        let systems = load_systems(
            &env,
            &[(
                "nes",
                "<emulators><emulator name=\"emu\" incompatible_extensions=\".nes\">\
                 <cores><core default=\"true\">c</core></cores></emulator></emulators>",
            )],
        );
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        let log = Log::default();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        vc.update(1);
        let game = systems[0].get_root_folder().get_children()[0].clone();
        assert!(!game.is_extension_compatible());

        // a warning first, nothing launched
        let stack = window::get_gui_stack_size();
        vc.launch(&game, Vec3::new(640.0, 360.0, 0.0));
        assert!(!vc.is_input_locked());
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        let top = window::peek_gui().unwrap();
        assert!(top.borrow().as_any().is::<GuiMsgBox>());
        window::remove_gui(top.borrow().id());

        // YES: launched without the check
        vc.launch_ex(
            &game,
            Vec3::new(640.0, 360.0, 0.0),
            false,
            LaunchGameOptions::default(),
        );
        assert!(vc.is_input_locked());
        deinit();
        window::close_splash_screen();
        unload_systems();
    }

    #[test]
    fn image_viewer_items_open_instead_of_launching() {
        use crate::app::guis::gui_image_viewer::GuiImageViewer;

        let env = setup();
        let pics = format!("{}/pics", env.roms);
        std::fs::create_dir_all(&pics).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 0, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(format!("{pics}/a.png"), png.into_inner()).unwrap();
        env.write("imageviewer/a.nes", "");
        env.write(
            "imageviewer/gamelist.xml",
            &format!(
                "<gameList><game><path>./a.nes</path><image>{pics}/a.png</image></game></gameList>"
            ),
        );
        let systems = load_systems(&env, &[("imageviewer", "")]);
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        let log = Log::default();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        vc.update(1);
        log.borrow_mut().clear();

        // the picture opens in the viewer: no launch, the view stays
        let game = systems[0].get_root_folder().get_children()[0].clone();
        let stack = window::get_gui_stack_size();
        vc.launch(&game, Vec3::new(640.0, 360.0, 0.0));
        assert!(!vc.is_input_locked());
        assert!(log.borrow().is_empty());
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        let top = window::peek_gui().unwrap();
        assert!(top.borrow().as_any().is::<GuiImageViewer>());
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
        deinit();
        unload_systems();
    }

    #[test]
    fn the_first_system_theme_is_the_ui_theme() {
        let env = setup();
        let systems = three_systems(&env);
        theme_data::menu::set_default_theme(None);
        apply_ui_theme();
        let default = theme_data::menu::get_default_theme().unwrap();
        assert!(Rc::ptr_eq(&default, &systems[0].get_theme()));

        // a reload loads the themes again: the new one is the UI's
        init();
        get().reload_all(true);
        let default = theme_data::menu::get_default_theme().unwrap();
        assert!(Rc::ptr_eq(&default, &systems[0].get_theme()));
        deinit();
        theme_data::menu::set_default_theme(None);
        window::on_theme_changed(None);
    }

    #[test]
    fn the_ui_theme_format_picks_the_fallback_fonts() {
        use crate::core::components::test_util;
        use crate::core::resources::font::{FONT_PATH_REGULAR, Font};

        let _env = setup();
        // a RetroPie theme: ES's fallback chain
        on_theme_changed(&test_util::theme(""));
        let es = Font::get(20, FONT_PATH_REGULAR);
        // a Batocera theme: Batocera's, for the fonts got from then on
        on_theme_changed(&test_util::theme_batocera(""));
        assert!(!es.has_current_fallback_fonts());
        let batocera = Font::get(20, FONT_PATH_REGULAR);
        assert!(!Rc::ptr_eq(&es, &batocera));
        // and back
        on_theme_changed(&test_util::theme(""));
        assert!(es.has_current_fallback_fonts());
        assert!(Rc::ptr_eq(&es, &Font::get(20, FONT_PATH_REGULAR)));
        theme_data::menu::set_default_theme(None);
        window::on_theme_changed(None);
    }

    #[test]
    fn pending_restart_offers_to_restart_instead_of_launching() {
        let _env = setup();
        crate::app::guis::gui_menu::tests::take_quit_requests();
        let stack = window::get_gui_stack_size();
        offer_restart_for_update();
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        let top = window::peek_gui().unwrap();
        {
            let top = top.borrow();
            let msg = top.as_any().downcast_ref::<GuiMsgBox>().unwrap();
            assert!(
                msg.msg()
                    .borrow()
                    .text()
                    .starts_with("A SYSTEM UPDATE NEEDS A RESTART")
            );
        }
        // RESTART NOW (the first button) quits for a reboot
        let id = top.borrow().id();
        top.borrow_mut().input(&keyboard(), key("a", 1));
        window::flush_deferred();
        assert_eq!(
            crate::app::guis::gui_menu::tests::take_quit_requests(),
            [crate::core::platform::QuitMode::Reboot]
        );
        window::remove_gui(id);
        window::flush_deferred();
    }

    #[test]
    fn a_running_update_refuses_launches() {
        use crate::app::guis::mister::updates::{self, Running};
        let _env = setup();
        assert!(!mister_update_running());
        // a check only reads: launches stay allowed
        updates::set_running_for_tests(Some(Running::Check));
        assert!(!mister_update_running());
        for running in [Running::Update, Running::Linux] {
            updates::set_running_for_tests(Some(running));
            assert!(mister_update_running());
        }
        updates::set_running_for_tests(None);
        assert!(!mister_update_running());

        let stack = window::get_gui_stack_size();
        refuse_launch_during_update();
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        let top = window::peek_gui().unwrap();
        {
            let top = top.borrow();
            let msg = top.as_any().downcast_ref::<GuiMsgBox>().unwrap();
            assert_eq!(
                msg.msg().borrow().text(),
                "AN UPDATE IS RUNNING: GAMES CAN BE LAUNCHED ONCE IT HAS ENDED."
            );
        }
        let id = top.borrow().id();
        window::remove_gui(id);
        window::flush_deferred();
    }

    #[test]
    fn go_to_start_on_the_last_system() {
        let env = setup();
        let systems = three_systems(&env);
        settings::set_string("StartupSystem", "lastsystem");
        settings::set_string("LastSystem", "b");
        init();
        let vc = get();
        vc.go_to_start();
        // Batocera: the system view of the requested system
        assert_eq!(vc.get_state().viewing, ViewMode::SystemSelect);
        assert!(Rc::ptr_eq(&vc.get_state().get_system(), &systems[1]));
        assert!(Rc::ptr_eq(
            &vc.get_system_list_view().borrow().get_selected_system(),
            &systems[1]
        ));

        // the system view's cursor is the system remembered
        vc.get_system_list_view().borrow_mut().select_index(2);
        save_state();
        assert_eq!(settings::get_string("LastSystem"), "c");
        let saved = std::fs::read_to_string(format!(
            "{}/.emulationstation/es_settings.cfg",
            crate::core::utils::file_system_util::get_home_path()
        ))
        .unwrap();
        assert!(saved.contains("<string name=\"LastSystem\" value=\"c\" />"));

        // a missing last system: the first system, the setting is kept
        settings::set_string("LastSystem", "gone");
        vc.go_to_start();
        assert!(Rc::ptr_eq(&vc.get_state().get_system(), &systems[0]));
        assert_eq!(settings::get_string("StartupSystem"), "lastsystem");

        // StartupOnGameList: its gamelist
        settings::set_string("LastSystem", "c");
        settings::set_bool("StartupOnGameList", true);
        vc.go_to_start();
        assert_eq!(vc.get_state().viewing, ViewMode::GameList);
        assert!(Rc::ptr_eq(&vc.get_state().get_system(), &systems[2]));
        save_state();
        assert_eq!(settings::get_string("LastSystem"), "c");
        settings::set_bool("StartupOnGameList", false);

        // another StartupSystem: nothing remembered
        settings::set_string("StartupSystem", "");
        settings::set_string("LastSystem", "");
        save_state();
        assert_eq!(settings::get_string("LastSystem"), "");
        deinit();
    }

    #[test]
    fn group_children_and_hidden_collections_select_their_parent() {
        let env = setup();
        crate::app::collection_system_manager::ensure_init_for_tests();
        let systems = three_systems(&env);
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        // a collection that is not in the system list, without a bundle
        let coll = system_data::SystemData::new(
            "coll",
            "coll",
            Rc::new(system_data::SystemEnvironmentData::default()),
            "coll",
            true,
        );
        vc.go_to_system_view(&coll);
        assert!(Rc::ptr_eq(&vc.get_state().get_system(), &coll));
        vc.go_to_system_view(&systems[1]);
        assert!(Rc::ptr_eq(&vc.get_state().get_system(), &systems[1]));
        deinit();
    }

    #[test]
    fn grid_sizes_and_system_view_modes() {
        let env = setup();
        assert_eq!(parse_grid_size("4 3"), Vec2::new(4.0, 3.0));
        assert_eq!(parse_grid_size("4x3"), Vec2::new(4.0, 3.0));
        assert_eq!(parse_grid_size("5"), Vec2::new(5.0, 5.0));
        assert_eq!(parse_grid_size(""), Vec2::ZERO);
        assert_eq!(parse_grid_size("a b"), Vec2::ZERO);

        let nes = add_system(&env, "nes", &["a.nes"]);
        assert_eq!(system_view_mode(&nes), "");
        assert_eq!(system_grid_size_override(&nes), Vec2::ZERO);
        assert!(set_system_view_mode(&nes, "grid", Vec2::new(4.0, 3.0)));
        assert!(!set_system_view_mode(&nes, "grid", Vec2::new(4.0, 3.0)));
        assert_eq!(settings::get_string("nes.defaultView"), "grid");
        assert_eq!(settings::get_string("nes.gridSize"), "4 3");
        assert_eq!(system_view_mode(&nes), "grid");
        assert_eq!(system_grid_size_override(&nes), Vec2::new(4.0, 3.0));
        assert!(set_system_view_mode(&nes, "automatic", Vec2::ZERO));
        assert_eq!(settings::get_string("nes.defaultView"), "");
        assert_eq!(settings::get_string("nes.gridSize"), "");
        assert_eq!(system_view_mode(&nes), "");
    }

    #[test]
    fn view_choice_honors_batocera_themes_and_system_styles() {
        let env = setup();
        crate::app::collection_system_manager::ensure_init_for_tests();
        env.write(
            "bato/gamelist.xml",
            "<gameList><game><path>./t.nes</path><thumbnail>./t.png</thumbnail></game></gameList>",
        );
        write_batocera_theme(
            &env,
            "bato",
            "defaultView=\"Boxes\"",
            "<view name=\"basic\"><text name=\"t\"/></view>\
             <view name=\"detailed\"><text name=\"t\"/></view>\
             <view name=\"grid\"><imagegrid name=\"gamegrid\"/></view>\
             <customView name=\"Boxes\" inherits=\"grid\"/>",
        );
        let bato = add_system(&env, "bato", &["t.nes"]);
        // a RetroPie theme (none: ES's default views)
        let plain = add_system(&env, "plain", &["p.nes"]);
        init();
        let vc = get();
        let choice = |s: &SystemDataRef| vc.choose_game_list_view(s);

        // automatic: the theme's default view, a custom one from its base
        let c = choice(&bato);
        assert_eq!(c.view_type, GameListViewType::Grid);
        assert_eq!(c.custom_view, "Boxes");
        // ES's heuristic without a Batocera theme
        assert_eq!(choice(&plain).view_type, GameListViewType::Automatic);

        // a view the Batocera theme lacks is automatic; a RetroPie theme
        // gets it (ES)
        settings::set_string("GamelistViewStyle", "video");
        assert_eq!(choice(&bato).view_type, GameListViewType::Grid);
        assert_eq!(choice(&plain).view_type, GameListViewType::Video);

        // detailed with another default view falls back to the media
        // heuristic (a thumbnail: detailed)
        settings::set_string("GamelistViewStyle", "detailed");
        assert_eq!(choice(&bato).view_type, GameListViewType::Detailed);
        assert_eq!(choice(&plain).view_type, GameListViewType::Detailed);

        // the system's own style wins when the theme has it, with its grid
        // size
        settings::set_string("DefaultGridSize", "3 3");
        settings::set_string("GamelistViewStyle", "automatic");
        assert_eq!(choice(&bato).grid_size, Vec2::new(3.0, 3.0));
        set_system_view_mode(&bato, "basic", Vec2::ZERO);
        set_system_view_mode(&plain, "grid", Vec2::new(5.0, 2.0));
        let c = choice(&bato);
        assert_eq!(c.view_type, GameListViewType::Basic);
        assert_eq!(c.grid_size, Vec2::new(3.0, 3.0));
        let c = choice(&plain);
        assert_eq!(c.view_type, GameListViewType::Automatic);
        assert_eq!(c.grid_size, Vec2::new(5.0, 2.0));
        settings::set_string("GamelistViewStyle", "detailed");
        set_system_view_mode(&bato, "grid", Vec2::ZERO);
        // a system style other than the global one drops DefaultGridSize
        assert_eq!(choice(&bato).grid_size, Vec2::ZERO);
        assert_eq!(view_name(&vc, &bato), "grid");

        set_system_view_mode(&bato, "", Vec2::ZERO);
        set_system_view_mode(&plain, "", Vec2::ZERO);
        settings::set_string("DefaultGridSize", "");
        settings::set_string("GamelistViewStyle", "automatic");

        // the custom view draws the view made from its base
        vc.remove_game_list_view(&bato);
        assert_eq!(view_name(&vc, &bato), "Boxes");
        deinit();
    }

    #[test]
    fn game_carousel_view_needs_a_theme_with_it() {
        let env = setup();
        crate::app::collection_system_manager::ensure_init_for_tests();
        write_batocera_theme(
            &env,
            "bato",
            "defaultView=\"gamecarousel\"",
            "<view name=\"basic\"><text name=\"t\"/></view>\
             <view name=\"gamecarousel\"><gamecarousel name=\"gamecarousel\"/></view>",
        );
        let bato = add_system(&env, "bato", &["t.nes"]);
        let plain = add_system(&env, "plain", &["p.nes"]);
        init();
        let vc = get();

        // automatic: the theme's default view
        let c = vc.choose_game_list_view(&bato);
        assert_eq!(c.view_type, GameListViewType::GameCarousel);
        assert_eq!(view_name(&vc, &bato), "gamecarousel");

        // asked for: only a theme having it gets it
        settings::set_string("GamelistViewStyle", "gamecarousel");
        assert_eq!(
            vc.choose_game_list_view(&plain).view_type,
            GameListViewType::Automatic
        );
        set_system_view_mode(&bato, "basic", Vec2::ZERO);
        assert_eq!(
            vc.choose_game_list_view(&bato).view_type,
            GameListViewType::Basic
        );
        set_system_view_mode(&bato, "", Vec2::ZERO);
        settings::set_string("GamelistViewStyle", "automatic");
        deinit();
    }

    #[test]
    fn unconfigured_pads_open_the_input_configuration() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        log.borrow_mut().clear();

        let pad = InputConfig::new(0, "Pad", "guid");
        let stack = window::get_gui_stack_size();
        // an axis does not open it (the view gets it)
        vc.input(&pad, Input::new(0, InputType::Axis, 0, 1, false));
        assert_eq!(window::get_gui_stack_size(), stack);
        assert_eq!(log.borrow().len(), 1);
        // a button does
        assert!(vc.input(&pad, Input::new(0, InputType::Button, 3, 1, false)));
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        let top = window::peek_gui().unwrap();
        assert!(top.borrow().as_any().is::<GuiDetectDevice>());
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
        deinit();
    }

    #[test]
    fn the_right_stick_changes_the_volume() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        log.borrow_mut().clear();
        let config = keyboard();
        config.map_input(
            "rightanalogup",
            Input::new(DEVICE_KEYBOARD, InputType::Key, 20, 1, true),
        );
        config.map_input(
            "rightanalogdown",
            Input::new(DEVICE_KEYBOARD, InputType::Key, 21, 1, true),
        );
        VOLUME_CHANGES.with(|v| v.borrow_mut().clear());
        let stick = |id| Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true);
        assert!(vc.input(&config, stick(20)));
        assert!(vc.input(&config, stick(21)));
        assert_eq!(VOLUME_CHANGES.with(|v| v.borrow().clone()), [5, -5]);
        assert!(log.borrow().is_empty());

        // off: the view gets the stick
        settings::set_bool("RightStickVolume", false);
        vc.input(&config, stick(20));
        assert_eq!(log.borrow().as_slice(), ["a input 20"]);
        settings::set_bool("RightStickVolume", true);
        deinit();
    }

    #[test]
    fn game_lists_change_the_music_playlist() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        let _music = Music::install(&["b"]);
        settings::set_bool("audio.persystem", true);
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        // no music folder for "a": nothing plays
        vc.go_to_game_list(&systems[0]);
        assert_eq!(Music::playing(), None);
        vc.go_to_game_list(&systems[1]);
        assert_eq!(Music::playing().as_deref(), Some("b"));

        // no music between deinit and resume_music (a game runs)
        audio_manager::deinit();
        vc.go_to_game_list(&systems[0]);
        vc.go_to_game_list(&systems[1]);
        assert_eq!(Music::playing(), None);
        deinit();
    }

    #[test]
    fn l3_and_r3_skip_to_the_next_song() {
        let env = setup();
        let systems = three_systems(&env);
        let log = Log::default();
        let _music = Music::install(&[""]);
        init();
        let vc = get();
        fake_views(&vc, &systems, &log);
        let config = keyboard();
        let thumb = |id, value| Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true);
        config.map_input("leftthumb", thumb(30, 1));
        config.map_input("rightthumb", thumb(31, 1));

        vc.go_to_system_view(&systems[0]);
        audio_manager::stop_music(false);
        vc.input(&config, thumb(30, 0));
        assert_eq!(Music::playing(), None, "released");
        assert!(vc.input(&config, thumb(30, 1)));
        assert_eq!(Music::playing().as_deref(), Some(""));

        // L3 belongs to the game lists
        vc.go_to_game_list(&systems[0]);
        audio_manager::stop_music(false);
        log.borrow_mut().clear();
        vc.input(&config, thumb(30, 1));
        assert_eq!(log.borrow().as_slice(), ["a input 30"]);
        assert_eq!(Music::playing(), None);
        assert!(vc.input(&config, thumb(31, 1)));
        assert_eq!(Music::playing().as_deref(), Some(""));

        // without background music: consumed, nothing plays
        audio_manager::stop_music(false);
        settings::set_bool("audio.bgmusic", false);
        assert!(vc.input(&config, thumb(31, 1)));
        assert_eq!(Music::playing(), None);
        deinit();
    }

    #[test]
    fn f5_reloads_the_views() {
        let env = setup();
        let systems = three_systems(&env);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        vc.go_to_system_view(&systems[0]);
        vc.update(1);
        // the cursor moved after the system view was opened
        let sv = vc.get_system_list_view();
        sv.borrow_mut().select_index(1);
        // F5 mapped to an ES input keeps that input (here START opens the
        // menu instead of reloading)
        let mapped = keyboard();
        mapped.map_input(
            "start",
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_F5, 1, true),
        );
        assert!(vc.input(
            &mapped,
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_F5, 1, true)
        ));
        window::flush_deferred();
        assert!(Rc::ptr_eq(&sv, &vc.get_system_list_view()));

        let config = keyboard();
        assert!(vc.input(
            &config,
            Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_F5, 1, true)
        ));
        // after the current event
        assert!(Rc::ptr_eq(&sv, &vc.get_system_list_view()));
        window::flush_deferred();
        assert!(!Rc::ptr_eq(&sv, &vc.get_system_list_view()));
        // ES bug fixed: the system under the cursor, and the camera on it
        assert!(Rc::ptr_eq(
            &vc.get_system_list_view().borrow().get_selected_system(),
            &systems[1]
        ));
        assert!(Rc::ptr_eq(&vc.get_state().get_system(), &systems[1]));
        vc.update(1);
        assert_eq!(cam(&vc), Vec3::new(1280.0, 720.0, 0.0));
        deinit();
    }

    #[test]
    fn f3_toggles_the_screen_reader() {
        use crate::core::text_to_speech::{self as tts, test_support};
        let env = setup();
        let systems = three_systems(&env);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        vc.go_to_system_view(&systems[0]);
        test_support::finish();
        let f3 = Input::new(DEVICE_KEYBOARD, InputType::Key, SDLK_F3, 1, true);
        let config = keyboard();
        vc.input(&config, f3);
        assert!(tts::is_enabled() && settings::get_bool("TTS"));
        assert_eq!(test_support::take_texts(), ["SCREEN READER ENABLED"]);
        vc.input(&config, f3);
        assert!(!tts::is_enabled() && !settings::get_bool("TTS"));
        assert_eq!(test_support::take_texts(), ["SCREEN READER DISABLED"]);
        // F3 mapped to an ES input is left to it
        let mapped = keyboard();
        mapped.map_input("y", f3);
        vc.input(&mapped, f3);
        assert!(!tts::is_enabled());
        test_support::finish();
        deinit();
    }

    /// Upstream 9f961039: F9 toggles the frame rate; Alt+Return asks the
    /// main loop to toggle the full screen, consumed.
    #[test]
    fn f9_and_alt_return() {
        let env = setup();
        let systems = three_systems(&env);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        vc.go_to_system_view(&systems[0]);
        let config = keyboard();
        let key_of =
            |id: i32, value: i32| Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, true);
        settings::set_bool("DrawFramerate", false);
        vc.input(&config, key_of(SDLK_F9, 1));
        assert!(settings::get_bool("DrawFramerate"));
        vc.input(&config, key_of(SDLK_F9, 0));
        vc.input(&config, key_of(SDLK_F9, 1));
        assert!(!settings::get_bool("DrawFramerate"));

        // Return alone is no toggle; with the left Alt held, consumed
        assert!(!crate::app::es_main::take_full_screen_toggle_for_test());
        vc.input(&config, key_of(SDLK_LALT, 1));
        assert!(vc.input(&config, key_of(SDLK_RETURN, 1)));
        assert!(crate::app::es_main::take_full_screen_toggle_for_test());
        vc.input(&config, key_of(SDLK_LALT, 0));
        vc.input(&config, key_of(SDLK_RETURN, 1));
        assert!(!crate::app::es_main::take_full_screen_toggle_for_test());
        deinit();
    }

    #[test]
    fn start_opens_the_main_menu_from_each_view() {
        use crate::app::guis::gui_menu::GuiMenu;
        let env = setup();
        let systems = three_systems(&env);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        vc.go_to_system_view(&systems[0]);
        let config = keyboard();
        for in_game_list in [false, true] {
            if in_game_list {
                vc.go_to_game_list(&systems[0]);
            }
            let stack = window::get_gui_stack_size();
            assert!(vc.input(&config, key("start", 1)));
            window::flush_deferred();
            assert_eq!(window::get_gui_stack_size(), stack + 1);
            let top = window::peek_gui().unwrap();
            assert!(top.borrow().as_any().is::<GuiMenu>());
            window::remove_gui(top.borrow().id());
            window::flush_deferred();
        }
        deinit();
    }

    /// Degauss's hold shortcuts: a one-second hold of B runs MAIN MENU in
    /// the system view, its release swallowed; a short press keeps B's
    /// action (the press given to the view at the release); NONE leaves
    /// the press immediate.
    #[test]
    fn a_held_face_button_runs_its_shortcut() {
        use crate::app::guis::gui_menu::GuiMenu;
        let env = setup();
        let systems = three_systems(&env);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        vc.go_to_system_view(&systems[0]);
        let config = keyboard();
        let stack = window::get_gui_stack_size();
        settings::set_string("HoldShortcutX", "menu");
        // held back: nothing yet
        assert!(vc.input(&config, key("x", 1)));
        vc.update(500);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack);
        // one second: the main menu, once
        vc.update(500);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        let top = window::peek_gui().unwrap();
        assert!(top.borrow().as_any().is::<GuiMenu>());
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
        // (the controller is the top GUI again)
        assert!(vc.hold.get().is_none());
        // the release is nothing
        vc.input(&config, key("x", 0));
        vc.update(2000);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack);

        // a short press: X's action (a random system), on the release,
        // not the shortcut (the quick access menu)
        settings::set_string("HoldShortcutX", "options");
        vc.input(&config, key("x", 1));
        assert!(vc.hold.get().is_some());
        vc.update(300);
        vc.input(&config, key("x", 0));
        assert!(vc.hold.get().is_none());
        vc.update(2000);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack);

        // an unavailable shortcut (NEXT LETTER in the system view): the
        // press is immediate
        settings::set_string("HoldShortcutX", "letter");
        vc.input(&config, key("x", 1));
        assert!(vc.hold.get().is_none());
        vc.input(&config, key("x", 0));
        // a menu over the controller forgets a held press
        settings::set_string("HoldShortcutX", "menu");
        vc.input(&config, key("x", 1));
        assert!(vc.hold.get().is_some());
        assert!(vc.input(&config, key("start", 1)));
        window::flush_deferred();
        let top = window::peek_gui().unwrap();
        assert!(top.borrow().as_any().is::<GuiMenu>());
        assert!(vc.hold.get().is_none());
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
        settings::set_string("HoldShortcutX", "");
        deinit();
    }

    /// Degauss's hold shortcuts: START SCREENSAVER starts it once the
    /// update is over; a view without hold shortcuts (the default) gets
    /// the press at once.
    #[test]
    fn a_held_button_starts_the_screensaver() {
        let env = setup();
        let systems = three_systems(&env);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        settings::set_string("ScreenSaverBehavior", "dim");
        init();
        let vc = get();
        let _saver = crate::app::system_screen_saver::SystemScreenSaver::new();
        vc.go_to_system_view(&systems[0]);
        let config = keyboard();
        settings::set_string("HoldShortcutY", "screensaver");
        assert!(vc.input(&config, key("y", 1)));
        vc.update(1000);
        assert!(!window::is_screen_saver_shown());
        window::flush_deferred();
        assert!(window::is_screen_saver_shown());
        assert!(window::cancel_screen_saver());
        vc.input(&config, key("y", 0));
        // (the saver goes under the test lock, see its own tests)
        window::with(|w| w.screen_saver = None);

        // the stand-in views have no hold shortcut: the press is theirs
        let log = Log::default();
        fake_views(&vc, &systems, &log);
        vc.go_to_game_list(&systems[0]);
        log.borrow_mut().clear();
        settings::set_string("HoldShortcutY", "random");
        assert!(vc.input(&config, key("y", 1)));
        assert!(vc.hold.get().is_none());
        assert_eq!(*log.borrow(), ["a input 8"]);
        settings::set_string("HoldShortcutY", "");
        deinit();
    }

    /// Degauss's folder rotation: the folder open in the game list shown,
    /// open again once the views are rebuilt for the turned display.
    #[test]
    fn the_open_folder_stays_open_when_the_views_are_rebuilt() {
        use super::super::folder_rotation;
        let env = setup();
        crate::app::file_data::use_es_folder_display_for_tests();
        let nes = add_system(&env, "nes", &["a.nes", "vert/b.nes", "vert/c.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        let child = |folder: &FileDataRef, name: &str| {
            folder
                .get_children()
                .iter()
                .find(|f| f.get_name() == name)
                .cloned()
                .unwrap()
        };
        let root = nes.get_root_folder().clone();
        let vert = child(&root, "vert");
        let c = child(&vert, "c");

        // none in the system view, nor at the system's top
        vc.go_to_system_view(&nes);
        assert!(vc.open_folder().is_none());
        vc.go_to_game_list(&nes);
        assert!(vc.open_folder().is_none());
        folder_rotation::rebuild_views(vc.open_folder());
        assert!(vc.open_folder().is_none());

        // in a folder
        vc.get_game_list_view(&nes)
            .borrow_mut()
            .set_cursor(&c, false);
        let (system, folder) = vc.open_folder().unwrap();
        assert!(Rc::ptr_eq(&system, &nes));
        assert!(folder == vert);
        let before = vc.get_game_list_view(&nes);
        folder_rotation::rebuild_views(Some((system, folder)));
        // new views, the folder open again
        assert!(!Rc::ptr_eq(&before, &vc.get_game_list_view(&nes)));
        assert_eq!(vc.get_state().viewing, ViewMode::GameList);
        let (system, folder) = vc.open_folder().unwrap();
        assert!(Rc::ptr_eq(&system, &nes));
        assert!(folder == vert);
        let cursor = vc.get_game_list_view(&nes).borrow_mut().get_cursor();
        assert!(cursor.get_parent().is_some_and(|p| p == vert));
        deinit();
        window::flush_deferred();
    }

    #[test]
    fn select_opens_the_game_list_options() {
        use crate::app::guis::gui_gamelist_options::GuiGamelistOptions;
        let env = setup();
        let systems = three_systems(&env);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        vc.go_to_system_view(&systems[0]);
        vc.go_to_game_list(&systems[0]);
        // the options' own view of the controller (a stand-in in the tests)
        let cursor = systems[0].get_root_folder().get_children()[0].clone();
        crate::app::guis::test_util::ext::set_view(&systems[0], &cursor);
        let config = keyboard();
        let stack = window::get_gui_stack_size();
        // Batocera: on the release (a long press filters the favorites)
        assert!(vc.input(&config, key("select", 1)));
        assert_eq!(window::get_gui_stack_size(), stack);
        assert!(vc.input(&config, key("select", 0)));
        // pushed after the view's input (its constructor reads the view)
        assert_eq!(window::get_gui_stack_size(), stack);
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), stack + 1);
        let top = window::peek_gui().unwrap();
        assert!(top.borrow().as_any().is::<GuiGamelistOptions>());
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
        deinit();
    }

    #[test]
    fn lazy_views_and_reload_all() {
        let env = setup();
        let systems = three_systems(&env);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        vc.preload();
        vc.go_to_system_view(&systems[0]);
        assert!(vc.game_list_views.borrow().is_empty());
        vc.go_to_game_list(&systems[0]);
        vc.go_to_next_game_list();
        assert_eq!(vc.game_list_views.borrow().len(), 2);
        let b = vc.get_game_list_view(&systems[1]);
        let game = systems[1].get_root_folder().get_children()[1].clone();
        b.borrow_mut().set_cursor(&game, false);

        // only the gamelist shown is made again, with its cursor
        vc.reload_all(false);
        assert_eq!(vc.game_list_views.borrow().len(), 1);
        let b2 = vc.find_game_list_view(&systems[1]).unwrap();
        assert!(!Rc::ptr_eq(&b, &b2));
        assert!(b2.borrow_mut().get_cursor() == game);
        assert!(same_component(&vc.get_current_view().unwrap(), &b2));

        // the slide rollover counts the systems, not the views made
        settings::set_string("TransitionStyle", "slide");
        vc.go_to_game_list(&systems[2]);
        vc.update(1000);
        vc.go_to_next_game_list();
        let a = vc.find_game_list_view(&systems[0]).unwrap();
        assert_eq!(a.borrow().get_position(), Vec3::new(3840.0, 1440.0, 0.0));
        vc.update(1000);
        deinit();
    }

    #[test]
    fn update_gamelists_rebuilds_everything() {
        let env = setup();
        // the systems of es_systems.cfg, loaded without the collection
        // manager (its deinit needs its own tests' view double)
        let home = crate::core::utils::file_system_util::get_home_path();
        let system = |name: &str| {
            format!(
                "<system><name>{name}</name><fullname>{name}</fullname><path>{}/{name}</path>\
                 <extension>.nes</extension><command>true</command><platform>{name}</platform>\
                 <theme>{name}</theme></system>",
                env.roms
            )
        };
        std::fs::write(
            format!("{home}/.emulationstation/es_systems.cfg"),
            format!(
                "<systemList>{}{}</systemList>",
                system("nes"),
                system("snes")
            ),
        )
        .unwrap();
        settings::set_string("CollectionSystemsAuto", "");
        add_system(&env, "nes", &["a.nes"]);
        let snes = add_system(&env, "snes", &["b.nes"]);
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        vc.go_to_system_view(&snes);
        vc.go_to_game_list(&snes);
        drop(vc);

        // a new game
        env.write("snes/c.nes", "");
        settings::set_bool("ParseGamelistOnly", true);
        reload_all_games(true);
        window::flush_deferred();
        let vc = get();
        let state = vc.get_state();
        assert_eq!(state.viewing, ViewMode::GameList);
        let system = state.get_system();
        assert_eq!(system.get_name(), "snes");
        assert!(!Rc::ptr_eq(&system, &snes));
        assert_eq!(system.get_root_folder().get_children().len(), 2);
        // the settings changed for the reload are back
        assert!(settings::get_bool("ParseGamelistOnly"));
        settings::set_bool("ParseGamelistOnly", false);
        deinit();
        unload_systems();
    }

    /// ES bug fixed: a reload finding no system (the drive is gone) shows
    /// startup's error with QUIT instead of leaving a controller without
    /// a system.
    #[test]
    fn update_gamelists_without_systems_shows_the_error() {
        let env = setup();
        let home = crate::core::utils::file_system_util::get_home_path();
        std::fs::write(
            format!("{home}/.emulationstation/es_systems.cfg"),
            format!(
                "<systemList><system><name>gone</name><fullname>gone</fullname>\
                 <path>{}/gone</path><extension>.nes</extension><command>true</command>\
                 <platform>gone</platform><theme>gone</theme></system></systemList>",
                env.roms
            ),
        )
        .unwrap();
        settings::set_string("CollectionSystemsAuto", "");
        let nes = add_system(&env, "nes", &["a.nes"]);
        settings::set_string("TransitionStyle", "instant");
        init();
        get().go_to_game_list(&nes);

        reload_all_games(true);
        window::flush_deferred();
        assert!(system_data::with_system_vector(|v| v.is_empty()));
        let top = window::peek_gui().unwrap();
        let top = top.borrow();
        let msg = top
            .as_any()
            .downcast_ref::<GuiMsgBox>()
            .expect("the error box");
        assert!(
            msg.msg()
                .borrow()
                .text()
                .starts_with("WE CAN'T FIND ANY SYSTEMS!")
        );
        drop(top);
        window::remove_gui(window::peek_gui_id().unwrap());
        window::flush_deferred();
        deinit();
        unload_systems();
    }

    /// The reload of every game (UPDATE GAMELISTS, the web API's
    /// `/reloadgames`, the reload after a storage merge or format: all go
    /// through [`reload_all_games`]) with the collections calling the real
    /// view controller: deleting the collection manager takes the custom
    /// collections' view out of the controller, which must exist then
    /// (else a panic, "ViewController::init not called").
    #[test]
    fn reload_all_games_with_the_collections() {
        let env = setup();
        let home = crate::core::utils::file_system_util::get_home_path();
        std::fs::write(
            format!("{home}/.emulationstation/es_systems.cfg"),
            format!(
                "<systemList><system><name>nes</name><fullname>nes</fullname>\
                 <path>{}/nes</path><extension>.nes</extension><command>true</command>\
                 <platform>nes</platform><theme>nes</theme></system></systemList>",
                env.roms
            ),
        )
        .unwrap();
        settings::set_string("CollectionSystemsAuto", "all");
        settings::set_string("TransitionStyle", "instant");
        env.write("nes/a.nes", "");
        crate::app::collection_system_manager::ensure_init_for_tests();
        crate::app::collection_system_manager::use_real_view_controller(true);
        // (main's order: the controller, then the systems)
        init();
        assert!(crate::app::es_main::reload_system_config_file());
        assert!(crate::app::collection_system_manager::get_custom_collections_bundle().is_some());
        let nes = system_data::system_vector()
            .into_iter()
            .find(|s| s.get_name() == "nes")
            .unwrap();
        get().go_to_game_list(&nes);

        for (update_gamelists, triggers) in [(true, false), (false, false), (false, true)] {
            if triggers {
                reload_all_games_with_triggers(update_gamelists);
            } else {
                reload_all_games(update_gamelists);
            }
            window::flush_deferred();
            let state = get().get_state();
            assert_eq!(state.viewing, ViewMode::GameList);
            assert_eq!(state.get_system().get_name(), "nes");
            assert!(
                system_data::system_vector()
                    .iter()
                    .any(|s| s.get_name() == "all")
            );
        }

        crate::app::collection_system_manager::deinit();
        crate::app::collection_system_manager::use_real_view_controller(false);
        settings::set_string("CollectionSystemsAuto", "");
        deinit();
        unload_systems();
    }

    /// Batocera's `callBatoceraPreGameListsHook`: on a Batocera
    /// installation with the script installed only.
    #[test]
    fn pre_gamelists_hook_runs_on_batocera_when_installed() {
        use crate::app::api_system::runner::fake;
        let _lock = crate::core::test_lock::lock();
        fake::reset();
        fake::set_executables(&["batocera-preupdate-gamelists-hook"]);
        call_external_triggers();
        assert!(fake::take_commands().is_empty());

        crate::core::installation::set_batocera_for_test(true);
        call_external_triggers();
        assert_eq!(fake::take_commands(), ["batocera-preupdate-gamelists-hook"]);
        fake::set_executables(&[]);
        call_external_triggers();
        assert!(fake::take_commands().is_empty());
    }

    // Real gamelist views (need the collection manager) -----------------

    fn view_name(vc: &ViewController, system: &SystemDataRef) -> &'static str {
        vc.get_game_list_view(system).borrow().get_name()
    }

    #[test]
    fn automatic_view_type_depends_on_media() {
        let env = setup();
        env.write(
            "plain/gamelist.xml",
            "<gameList><game><path>./p.nes</path><name>P</name></game></gameList>",
        );
        env.write(
            "thumbs/gamelist.xml",
            "<gameList><game><path>./t.nes</path><thumbnail>./t.png</thumbnail></game></gameList>",
        );
        env.write(
            "videos/gamelist.xml",
            "<gameList><game><path>./t.nes</path><thumbnail>./t.png</thumbnail></game>\
             <game><path>./v.nes</path><video>./v.mp4</video></game></gameList>",
        );
        env.write(
            "videos/theme.xml",
            "<theme><formatVersion>6</formatVersion><view name=\"video\">\
             <video name=\"md_video\"><pos>0.1 0.1</pos></video></view></theme>",
        );
        let plain = add_system(&env, "plain", &["p.nes"]);
        let thumbs = add_system(&env, "thumbs", &["t.nes"]);
        let videos = add_system(&env, "videos", &["t.nes", "v.nes"]);
        crate::app::collection_system_manager::ensure_init_for_tests();
        init();
        let vc = get();
        assert_eq!(view_name(&vc, &plain), "basic");
        assert_eq!(view_name(&vc, &thumbs), "detailed");
        assert_eq!(view_name(&vc, &videos), "video");
        let v = vc.get_game_list_view(&thumbs);
        assert_eq!(v.borrow().get_position(), Vec3::new(1280.0, 1440.0, 0.0));
        deinit();

        settings::set_string("GamelistViewStyle", "grid");
        init();
        assert_eq!(view_name(&get(), &plain), "grid");
        deinit();
    }

    #[test]
    fn real_gamelists_navigation_and_reload() {
        let env = setup();
        let systems = three_systems(&env);
        crate::app::collection_system_manager::ensure_init_for_tests();
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        // Batocera: the views are made when first shown
        vc.preload();
        assert!(vc.game_list_views.borrow().is_empty());
        settings::set_bool("PreloadUI", true);
        vc.preload();
        assert_eq!(vc.game_list_views.borrow().len(), 3);
        settings::set_bool("PreloadUI", false);
        vc.go_to_system_view(&systems[0]);
        // "a" in the system view enters the gamelist right after the input
        let gui = get_gui();
        assert_eq!(window::peek_gui_id(), Some(gui.borrow().id()));
        window::input(&keyboard(), key("a", 1));
        assert_eq!(vc.get_state().viewing, ViewMode::GameList);
        // right: quick system select
        window::input(&keyboard(), key("right", 1));
        assert!(Rc::ptr_eq(&vc.get_state().get_system(), &systems[1]));

        // a metadata change reloads the view (it may become detailed)
        let b = vc.get_game_list_view(&systems[1]);
        let game = systems[1].get_root_folder().get_children()[1].clone();
        b.borrow_mut().set_cursor(&game, false);
        game.metadata.borrow_mut().set("image", "./b2.png");
        vc.on_file_changed(&game, FileChangeType::FileMetadataChanged);
        let b2 = vc.get_game_list_view(&systems[1]);
        assert!(!Rc::ptr_eq(&b, &b2));
        assert!(b2.borrow_mut().get_cursor() == game);
        let current = vc.get_current_view().unwrap();
        assert!(same_component(&current, &b2));

        // b: back to the system view
        window::input(&keyboard(), key("b", 1));
        assert_eq!(vc.get_state().viewing, ViewMode::SystemSelect);
        let sv = vc.get_system_list_view();
        assert!(Rc::ptr_eq(&sv.borrow().get_selected_system(), &systems[1]));

        // reloadAll keeps the cursors and the system selection
        settings::set_bool("PreloadUI", true);
        vc.reload_all(false);
        settings::set_bool("PreloadUI", false);
        let b3 = vc.get_game_list_view(&systems[1]);
        assert!(b3.borrow_mut().get_cursor() == game);
        assert!(!Rc::ptr_eq(&sv, &vc.get_system_list_view()));
        assert!(Rc::ptr_eq(
            vc.get_system_list_view().borrow().get_selected(),
            &systems[1]
        ));
        deinit();
        window::flush_deferred();
        assert_eq!(window::get_gui_stack_size(), 0);
    }
}
