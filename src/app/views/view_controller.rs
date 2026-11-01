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

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::app::animations::launch_animation::LaunchAnimation;
use crate::app::animations::move_camera_animation::MoveCameraAnimation;
use crate::app::file_data::{FileChangeType, FileDataRef, FileType};
use crate::app::guis::gui_menu::GuiMenu;
use crate::app::system_data::{self, SystemDataRef};
use crate::app::views::gamelist::basic_game_list_view::BasicGameListView;
use crate::app::views::gamelist::detailed_game_list_view::DetailedGameListView;
use crate::app::views::gamelist::grid_game_list_view::GridGameListView;
use crate::app::views::gamelist::i_game_list_view::IGameListViewRef;
use crate::app::views::gamelist::video_game_list_view::VideoGameListView;
use crate::app::views::system_view::SystemView;
use crate::app::views::ui_mode_controller;
use crate::core::animations::{Animation, AnimationController, FinishedCallback, LambdaAnimation};
use crate::core::gui_component::{
    self, ComponentId, ComponentRef, GuiComponent, GuiComponentBase, MAX_ANIMATIONS,
};
use crate::core::help_prompt::HelpPrompt;
use crate::core::help_style::HelpStyle;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::{self, Transform, Vec3};
use crate::core::theme_data::ThemeData;
use crate::core::{power_saver, renderer, scripting, settings, window};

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

    state: RefCell<State>,

    animations: AnimationSlots,
    /// Views that asked to be reloaded (`reloadGameListView(this, theme)`).
    pending_reloads: RefCell<Vec<(ComponentId, bool)>>,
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
            state: RefCell::new(State {
                viewing: ViewMode::Nothing,
                system: None,
            }),
            animations: AnimationSlots::default(),
            pending_reloads: RefCell::new(Vec::new()),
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

    /// The gamelist view of `system`, if made.
    fn find_game_list_view(&self, system: &SystemDataRef) -> Option<IGameListViewRef> {
        self.game_list_views
            .borrow()
            .iter()
            .find(|(s, _)| Rc::ptr_eq(s, system))
            .map(|(_, v)| v.clone())
    }

    pub fn go_to_start(&self) {
        // If specific system is requested, go directly to the game list
        let requested_system = settings::get_string("StartupSystem");
        if !requested_system.is_empty() && "retropie" != requested_system {
            for it in system_data::system_vector() {
                if it.get_name() == requested_system {
                    self.go_to_game_list(&it);
                    scripting::fire_event("system-select", &[&requested_system, "requestedsystem"]);
                    // ES quirk: getCursor() never returns NULL (a view
                    // always has an entry, at least a placeholder), so the
                    // "NULL" event of ES is dead code.
                    let cursor = self.get_game_list_view(&it).borrow_mut().get_cursor();
                    scripting::fire_event(
                        "game-select",
                        &[
                            &requested_system,
                            cursor.get_path(),
                            &cursor.get_name(),
                            "requestedgame",
                        ],
                    );
                    return;
                }
            }

            // Requested system doesn't exist
            settings::set_string("StartupSystem", "");
        }
        let first = system_data::system_vector()[0].clone();
        self.go_to_system_view(&first);
        scripting::fire_event("system-select", &[first.get_name(), "gotostart"]);
    }

    /// `ReloadAndGoToStart`.
    pub fn reload_and_go_to_start(&self) {
        window::render_loading_screen("Loading...", -1.0, 255);
        self.reload_all(false);
        self.go_to_start();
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
        // Tell any current view it's about to be hidden
        if let Some(current) = self.current() {
            current.borrow_mut().on_hide();
        }

        {
            let mut state = self.state.borrow_mut();
            state.viewing = ViewMode::SystemSelect;
            state.system = Some(system.clone());
        }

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

        if let Some(current) = self.current() {
            current.borrow_mut().on_hide();
        }
        let view = self.get_game_list_view(system);
        self.set_current(Some(view.clone()));
        view.borrow_mut().on_show();
        self.play_view_transition();
    }

    fn play_view_transition(&self) {
        let target = self
            .current()
            .map_or(Vec3::ZERO, |v| v.borrow().get_position());

        // no need to animate, we're not going anywhere (probably goToNextGamelist() or goToPrevGamelist() when there's only 1 system)
        if target == -self.camera.get().translation() && !self.animations.is_playing(0) {
            return;
        }

        let transition_style = settings::get_string("TransitionStyle");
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
                    self.lock_input.set(true);
                    tgt.x = screen_width * self.game_list_views.borrow().len() as f32;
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

            let weak = self.weak_self.clone();
            self.animations.set(
                0,
                Box::new(MoveCameraAnimation::new(&self.camera, tgt)),
                0,
                Some(Box::new(move || {
                    let Some(this) = weak.upgrade() else {
                        return;
                    };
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
    pub fn launch(&self, game: &FileDataRef, center_camera_on: Vec3) {
        let mut center = center_camera_on;
        if game.get_type() != FileType::Game {
            log::error!("tried to launch something that isn't a game");
            return;
        }

        // Hide the current view
        let current = self.current();
        if let Some(current) = &current {
            current.borrow_mut().on_hide();
        }

        let current = current.expect("a current view");
        let mut orig_camera = self.camera.get();
        orig_camera.set_translation(-current.borrow().get_position());

        center += current.borrow().get_position();
        self.animations.stop(1); // make sure the fade in isn't still playing
        window::stop_info_popup(); // make sure we disable any existing info popup
        self.lock_input.set(true);

        let transition_style = settings::get_string("TransitionStyle");
        let weak = self.weak_self.clone();
        let game = game.clone();
        if transition_style == "fade" {
            // fade out, launch game, fade back in
            let fade = self.fade_opacity.clone();
            let fade_func = move |t: f32| fade.set(math::lerp(0.0, 1.0, t));
            let fade_func2 = fade_func.clone();
            self.animations.set(
                0,
                Box::new(LambdaAnimation::new(fade_func, 800)),
                0,
                Some(Box::new(move || {
                    let Some(this) = weak.upgrade() else {
                        return;
                    };
                    game.launch_game();
                    let weak2 = Rc::downgrade(&this);
                    this.animations.set(
                        0,
                        Box::new(LambdaAnimation::new(fade_func2, 800)),
                        0,
                        Some(Box::new(move || {
                            if let Some(this) = weak2.upgrade() {
                                this.lock_input.set(false);
                            }
                        })),
                        true,
                    );
                    this.on_file_changed(&game, FileChangeType::FileMetadataChanged);
                    this.show_launched_game(&game);
                })),
                false,
            );
        } else {
            // slide: move camera to zoom in on center + fade out, launch game, come back in
            // instant: the same in 10 ms each way
            let (out_duration, in_duration) = if transition_style == "slide" {
                (1500, 600)
            } else {
                (10, 10)
            };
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
                    let Some(this) = weak.upgrade() else {
                        return;
                    };
                    game.launch_game();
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
                                this.lock_input.set(false);
                            }
                        })),
                        true,
                    );
                    this.on_file_changed(&game, FileChangeType::FileMetadataChanged);
                    this.show_launched_game(&game);
                })),
                false,
            );
        }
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

    pub fn get_game_list_view(&self, system: &SystemDataRef) -> IGameListViewRef {
        //if we already made one, return that one
        if let Some(view) = self.find_game_list_view(system) {
            return view;
        }

        system.get_index().borrow_mut().set_ui_mode_filters();
        //if we didn't, make it, remember it, and return it

        let theme_has_video_view = system.get_theme().has_view("video");

        //decide type
        let mut selected_view_type = self.get_game_list_view_type();

        if selected_view_type == GameListViewType::Automatic {
            let files = system
                .get_root_folder()
                .get_files_recursive(FileType::Game.mask() | FileType::Folder.mask(), false);
            for it in &files {
                if theme_has_video_view && !it.get_video_path().is_empty() {
                    selected_view_type = GameListViewType::Video;
                    break;
                } else if !it.get_thumbnail_path().is_empty() {
                    selected_view_type = GameListViewType::Detailed;
                    // Don't break out in case any subsequent files have video
                }
            }
        }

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
                let v = gui_component::make(GridGameListView::new(&root));
                (v.clone(), v)
            }
            GameListViewType::Basic | GameListViewType::Automatic => {
                let v = gui_component::make(BasicGameListView::new(&root));
                (v.clone(), v)
            }
        };

        let theme: Rc<ThemeData> = system.get_theme();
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

    /// `input(config, input)`.
    pub fn input(&self, config: &InputConfig, input: Input) -> bool {
        if self.lock_input.get() {
            return true;
        }

        // open menu
        if !(ui_mode_controller::is_ui_mode_kid() && settings::get_bool("DisableKidStartMenu"))
            && config.is_mapped_to("start", input)
            && input.value != 0
        {
            // open menu
            window::push_gui(gui_component::make(GuiMenu::new()));
            return true;
        }

        if ui_mode_controller::listen(config, input) {
            // check if UI mode has changed due to passphrase completion
            return true;
        }

        if let Some(current) = self.current() {
            return current.borrow_mut().input(config, input);
        }

        false
    }

    /// `update(deltaTime)`.
    pub fn update(&self, delta_time: i32) {
        if let Some(current) = self.current() {
            current.borrow_mut().update(delta_time);
        }

        // updateSelf
        for i in 0..MAX_ANIMATIONS {
            self.animations.advance(i, delta_time);
        }
    }

    /// `render(parentTrans)`.
    pub fn render(&self, parent_trans: &Transform) {
        let trans = self.camera.get() * *parent_trans;
        let trans_inverse = trans.inverse();

        // camera position, position + size
        let view_start = trans_inverse.translation();
        let (sw, sh) = screen_size();
        let view_end = trans_inverse * Vec3::new(sw, sh, 0.0);

        // Keep track of UI mode changes.
        ui_mode_controller::monitor_ui_mode();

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

        if window::peek_gui_id() == self.gui_id.get() {
            window::render_help_prompts_early();
        }

        // fade out
        let fade_opacity = self.fade_opacity.get();
        if fade_opacity != 0.0 {
            let fade_color = (fade_opacity * 255.0) as u8 as u32;
            renderer::set_matrix(parent_trans);
            renderer::draw_rect(0.0, 0.0, sw, sh, fade_color, fade_color);
        }
    }

    /// Try to completely populate the GameListView map.
    /// Caches things so there's no pauses during transitions.
    pub fn preload(&self) {
        let systems = system_data::system_vector();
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
    pub fn reload_all(&self, theme_changed: bool) {
        // clear all gamelistviews
        let mut cursor_map: Vec<(SystemDataRef, FileDataRef)> = Vec::new();
        let mut viewport_top_map: Vec<(SystemDataRef, i32)> = Vec::new();
        let old_views = std::mem::take(&mut *self.game_list_views.borrow_mut());
        for (system, view) in &old_views {
            let mut v = view.borrow_mut();
            cursor_map.push((system.clone(), v.get_cursor()));
            viewport_top_map.push((system.clone(), v.get_viewport_top()));
        }
        for (_, view) in &old_views {
            self.remove_child(view);
        }
        drop(old_views);

        // load themes, create gamelistviews and reset filters
        for (system, cursor) in &cursor_map {
            system.load_theme();
            system.get_index().borrow_mut().reset_filters();
            self.get_game_list_view(system)
                .borrow_mut()
                .set_cursor(cursor, false);
        }

        if !theme_changed || !settings::get_bool("UseFullscreenPaging") {
            // restore index of first list item on display
            for (system, top) in &viewport_top_map {
                self.get_game_list_view(system)
                    .borrow_mut()
                    .set_viewport_top(*top);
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
            let system = self.state.borrow().get_system();
            self.go_to_system_view(&first());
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
        if !(ui_mode_controller::is_ui_mode_kid() && settings::get_bool("DisableKidStartMenu")) {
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
    pub fn get_camera(&self) -> Transform {
        self.camera.get()
    }

    /// `mFadeOpacity`.
    pub fn get_fade_opacity(&self) -> f32 {
        self.fade_opacity.get()
    }

    /// `mLockInput`.
    pub fn is_input_locked(&self) -> bool {
        self.lock_input.get()
    }

    /// `isAnimationPlaying(slot)`.
    pub fn is_animation_playing(&self, slot: usize) -> bool {
        self.animations.is_playing(slot)
    }

    /// `mCurrentView`.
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
}

/// Fixtures shared by the view tests: systems on temporary ROM folders,
/// a keyboard configuration and a stand-in gamelist view.
#[cfg(test)]
pub(crate) mod test_util {
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;
    use std::sync::MutexGuard;

    use crate::app::collection_system_manager;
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
        _lock: MutexGuard<'static, ()>,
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
        for (k, v) in [
            ("ParseGamelistOnly", false),
            ("IgnoreGamelist", false),
            ("ShowHiddenFiles", false),
            ("AsyncFileIO", false),
            ("LocalArt", false),
            ("IgnoreLeadingArticles", false),
            ("ThreadedLoading", false),
            ("ForceKid", false),
            ("ForceKiosk", false),
            ("ForceDisableFilters", false),
            ("MoveCarousel", true),
            ("QuickSystemSelect", true),
            ("ScreenSaverControls", true),
            ("SplashScreen", false),
            ("DisableKidStartMenu", true),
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
        system_data::with_system_vector(Vec::clear);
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

    /// Whether `CollectionSystemManager` is still a stub: populating a
    /// gamelist (`getChildrenListToDisplay`) needs `getSystemToView`.
    pub(crate) fn csm_stubbed(system: &SystemDataRef) -> bool {
        let s = system.clone();
        let stubbed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            collection_system_manager::get_system_to_view(&s);
        }))
        .is_err();
        if stubbed {
            eprintln!("CollectionSystemManager is a stub: skipping this gamelist test");
        }
        stubbed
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
        if csm_stubbed(&plain) {
            return;
        }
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
        if csm_stubbed(&systems[0]) {
            return;
        }
        settings::set_string("TransitionStyle", "instant");
        init();
        let vc = get();
        vc.preload();
        assert_eq!(vc.game_list_views.borrow().len(), 3);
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
        vc.reload_all(false);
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
