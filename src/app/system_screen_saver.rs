//! Port of `es-app/src/SystemScreenSaver.{h,cpp}`: the screensaver of the
//! main window (dim, black, random video, slideshow).
//!
//! `SystemScreenSaver screensaver(&window)` in `main` is
//! [`SystemScreenSaver::new`], which registers the instance with the
//! window (`mWindow->setScreenSaver(this)`) and returns it shared. The
//! window calls it through [`ScreenSaver`] with the instance borrowed, so
//! everything it does to itself goes through `self`.
//!
//! Batocera's additions (re-implemented from its behavior, see
//! `docs/porting/batocera-screensaver-video.md`): the game info, marquee,
//! decoration and clock drawn over the media ([`game_overlay`]), a custom
//! video folder for "random video", the next video when one ends, and the
//! music hooks of `StopMusicOnScreenSaver`.
//!
//! Background indexing: ES's thread reads the `FileData` graph directly.
//! `FileData` is `Rc`-based here and cannot cross threads, so the strings
//! the four media getters need (metadata, local-art base path) are taken
//! on the main thread, from the first entry not indexed yet, and the
//! thread runs the getters' `exists` calls on them: the same files are
//! stat'ed, in the same order, off the main thread.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;

use rand::seq::SliceRandom;

use crate::app::api_system::{self, ScriptId};
use crate::app::collection_system_manager;
use crate::app::file_data::{FileDataRef, FileType};
use crate::app::system_data::{self, SystemDataRef};
use crate::app::views::{ui_mode_controller, view_controller};
use crate::core::components::image_component::ImageComponent;
use crate::core::components::video_component::{
    VideoComponent, get_title_folder, get_title_path, write_subtitle,
};
use crate::core::gui_component::GuiComponent;
use crate::core::input_config::{Input, InputConfig};
use crate::core::math::Transform;
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::scripting;
use crate::core::settings;
use crate::core::sound::Sound;
use crate::core::utils::file_system_util;
use crate::core::video::{self, VideoUse};
use crate::core::window::{self, ScreenSaver};

mod game_overlay;

pub use game_overlay::has_decoration_folders;
use game_overlay::{DecorationSet, GameOverlay, Viewport, uses_omx_player};

const FADE_TIME: i32 = 300;

/// What the music player does around the screensaver (Batocera's
/// `StopMusicOnScreenSaver`): registered by the audio manager.
#[derive(Debug, Clone, Copy)]
pub struct MusicHooks {
    /// The screensaver starts (`AudioManager::deinit`).
    pub stop: fn(),
    /// The screensaver ends (`AudioManager::init`, then the playlist of
    /// the view shown).
    pub restore: fn(),
}

thread_local! {
    static MUSIC_HOOKS: Cell<Option<MusicHooks>> = const { Cell::new(None) };
}

/// Registers the [`MusicHooks`] (`None`: the screensaver leaves the music
/// alone, as without background music).
pub fn set_music_hooks(hooks: Option<MusicHooks>) {
    MUSIC_HOOKS.with(|h| h.set(hooks));
}

/// Runs a music hook when `StopMusicOnScreenSaver` is on.
fn music_hook(pick: fn(&MusicHooks) -> fn()) {
    if let Some(hooks) = MUSIC_HOOKS.with(Cell::get)
        && settings::get_bool("StopMusicOnScreenSaver")
    {
        pick(&hooks)();
    }
}

/// `static int lastIndex`: how far background indexing got, kept across
/// screensaver sessions.
static LAST_INDEX: AtomicUsize = AtomicUsize::new(0);

/// `enum STATE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Inactive,
    FadeOutWindow,
    FadeInVideo,
    ScreenSaverActive,
}

/// `remove(getTitlePath().c_str())`.
fn remove_title_path() {
    let _ = std::fs::remove_file(get_title_path());
}

/// Batocera's end of `stopScreenSaver`: the game list's cursor
/// (`game-selected`) or the system view's system (`system-selected`) is
/// announced again.
fn announce_selection() {
    if !view_controller::is_initialized() {
        return;
    }
    let vc = view_controller::get();
    let state = vc.get_state();
    match state.viewing {
        view_controller::ViewMode::GameList => {
            let cursor = vc
                .get_game_list_view(&state.get_system())
                .borrow_mut()
                .get_cursor();
            scripting::fire_game_selected(
                cursor.get_source_file_data().get_system().get_name(),
                cursor.get_path(),
                &cursor.get_name(),
            );
        }
        view_controller::ViewMode::SystemSelect => {
            // upstream 50d04b87: the carousel's system (the state's system
            // is the one last entered, not the one on screen), for the
            // backglass
            if let Some(system) = vc.get_selected_system() {
                scripting::fire_system_selected(system.get_name());
            }
        }
        _ => {}
    }
}

/// `class SystemScreenSaver : public Window::ScreenSaver`.
pub struct SystemScreenSaver {
    video_screensaver: Option<Rc<RefCell<VideoComponent>>>,
    image_screensaver: Option<Box<ImageComponent>>,
    system: Option<SystemDataRef>,
    state: State,
    opacity: f32,
    timer: i32,
    current_game: Option<FileDataRef>,
    previous_game: Option<FileDataRef>,
    swap_timeout: i32,
    background_audio: Option<Arc<Sound>>,
    stop_background_audio: bool,
    all_files: Vec<FileDataRef>,
    custom_media_files: Vec<String>,
    all_files_size: usize,
    thread: Option<JoinHandle<()>>,
    exit: Arc<AtomicBool>,
    regular_editing_collection: String,
    // Batocera additions
    /// `GameScreenSaverBase` of the current media item, when it shows
    /// something.
    overlay: Option<Box<GameOverlay>>,
    /// The decoration sets, listed once per screensaver session.
    decoration_sets: Option<Vec<DecorationSet>>,
    /// The custom videos left to show (`SlideshowScreenSaverCustomVideoSource`).
    custom_video_files: Vec<String>,
    /// Set by the video's end callback: the next video is due.
    video_ended: Rc<Cell<bool>>,
    /// The screensaver is changing media, not starting or stopping.
    changing_media: bool,
}

impl SystemScreenSaver {
    /// `SystemScreenSaver(window)`: also registers the screensaver with the
    /// window.
    pub fn new() -> Rc<RefCell<Self>> {
        let this = Rc::new(RefCell::new(Self::create()));
        window::set_screen_saver(this.clone());
        this
    }

    /// The constructor without the window registration.
    fn create() -> Self {
        remove_title_path();
        // mWindow->setScreenSaver(this) is done by `new`
        let path = get_title_folder();
        if !file_system_util::exists(&path) {
            file_system_util::create_directory(&path);
        }
        Self {
            video_screensaver: None,
            image_screensaver: None,
            system: None,
            state: State::Inactive,
            opacity: 0.0,
            timer: 0,
            current_game: None,
            previous_game: None,
            swap_timeout: 30000,
            background_audio: None,
            stop_background_audio: true,
            all_files: Vec::new(),
            custom_media_files: Vec::new(),
            all_files_size: 0,
            thread: None,
            exit: Arc::new(AtomicBool::new(false)),
            regular_editing_collection: String::new(),
            overlay: None,
            decoration_sets: None,
            custom_video_files: Vec::new(),
            video_ended: Rc::new(Cell::new(false)),
            changing_media: false,
        }
    }

    /// Batocera's `GameScreenSaverBase` for the media item about to be
    /// shown (none when nothing would be drawn); returns where the media
    /// goes.
    fn set_overlay(&mut self) -> Viewport {
        self.overlay = None;
        if GameOverlay::wanted(self.current_game.is_some()) {
            let mut overlay = Box::new(GameOverlay::new());
            overlay.set_game(self.current_game.as_ref(), &mut self.decoration_sets);
            self.overlay = Some(overlay);
        }
        self.overlay
            .as_ref()
            .map_or_else(Viewport::screen, |o| o.viewport())
    }

    /// The viewport of the current media item.
    fn viewport(&self) -> Viewport {
        self.overlay
            .as_ref()
            .map_or_else(Viewport::screen, |o| o.viewport())
    }

    /// `mState` (tests and diagnostics).
    #[cfg(test)]
    pub fn state(&self) -> State {
        self.state
    }

    /// `mOpacity`.
    #[cfg(test)]
    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    /// `setVideoScreensaver(path)`.
    fn set_video_screensaver(&mut self, path: &str) {
        let viewport = self.set_overlay();
        // `#ifdef _OMX_` picks the player: done by the factory
        let video = video::create_video_component(VideoUse::ScreenSaver);
        {
            let mut v = video.borrow_mut();
            v.top_window(true);
            v.set_origin(0.5, 0.5);
            let center = viewport.center();
            v.set_position(center.x, center.y, 0.0);

            // Batocera: the stretched video covers the screen, its
            // overflowing sides cropped (`setMinSize`), where ES distorts it
            if settings::get_bool("StretchVideoOnScreenSaver") {
                v.set_min_size(viewport.w, viewport.h);
            } else {
                v.set_max_size(viewport.w, viewport.h);
            }
            v.set_video(path);
            v.set_screensaver_mode(true);
            // Batocera: "random video" goes to the next video when one ends
            if settings::get_string("ScreenSaverBehavior") == "random video" {
                let ended = self.video_ended.clone();
                v.set_on_video_ended(Some(Box::new(move || {
                    ended.set(true);
                    false
                })));
            }
            v.on_show();
        }
        self.video_screensaver = Some(video);

        self.handle_screen_saver_editing_collection();
        power_saver::running_screen_saver(true);
        self.timer = 0;
    }

    /// `setImageScreensaver(path)`.
    fn set_image_screensaver(&mut self, path: &str) {
        let viewport = self.set_overlay();
        let image = self
            .image_screensaver
            .get_or_insert_with(|| Box::new(ImageComponent::new_ex(false, false)));

        image.set_image(path, false);
        image.set_origin(0.5, 0.5);
        let center = viewport.center();
        image.set_position(center.x, center.y, 0.0);

        // Batocera: the stretched image covers the screen, its overflowing
        // sides cropped (`setMinSize`), where ES distorts it
        if settings::get_bool("SlideshowScreenSaverStretch") {
            image.set_min_size(viewport.w, viewport.h);
        } else {
            image.set_max_size(viewport.w, viewport.h);
        }

        self.handle_screen_saver_editing_collection();
        power_saver::running_screen_saver(true);
        self.timer = 0;
    }

    /// `isFileVideo(path)`.
    fn is_file_video(path: &str) -> bool {
        if path.is_empty() {
            return false;
        }
        let path_filter = settings::get_string("SlideshowScreenSaverVideoFilter");
        // ES bug fixed: `path.substr(path.find_last_of("."))` throws
        // `std::out_of_range` for a path without a dot; such a path is
        // reported as not a video instead.
        let Some(dot) = path.rfind('.') else {
            return false;
        };
        let path_extension = &path[dot..];
        path_filter.contains(path_extension)
    }

    /// `handleScreenSaverEditingCollection()`.
    fn handle_screen_saver_editing_collection(&mut self) {
        let screensaver_collection = settings::get_string("DefaultScreenSaverCollection");
        // ES also reads `getEditingCollection()` into an unused
        // `currentEditingCollection` here; the call has no effect.

        // check if we need to change the screensaver collection
        if !screensaver_collection.is_empty() {
            // check if we're starting the screensaver
            if self.state != State::Inactive {
                // we're entering the screensaver, backup the currently actively editing collection
                self.regular_editing_collection =
                    collection_system_manager::get_editing_collection();
                collection_system_manager::set_edit_mode(&screensaver_collection, true);
            } else {
                // we're exiting the screensaver, restore the currently actively editing collection
                collection_system_manager::exit_edit_mode(true);
                if self.regular_editing_collection != "Favorites"
                    && !self.regular_editing_collection.is_empty()
                {
                    collection_system_manager::set_edit_mode(
                        &self.regular_editing_collection,
                        true,
                    );
                }
                self.regular_editing_collection.clear();
            }
        }
    }

    /// `backgroundIndexing()`, split: this part runs on the main thread
    /// (see the module documentation), [`index_media`] on the thread.
    fn start_background_indexing(&mut self) -> JoinHandle<()> {
        // get the list of all games
        let files = collection_system_manager::get_all_games_collection()
            .map(|all| {
                all.get_root_folder()
                    .get_files_recursive(FileType::Game as u32, false)
            })
            .unwrap_or_default();
        let first = LAST_INDEX.load(Ordering::SeqCst);
        let probes: Vec<MediaProbe> = files.iter().skip(first).map(MediaProbe::of).collect();
        let total = files.len();
        drop(files);
        let exit = self.exit.clone();
        std::thread::spawn(move || index_media(&probes, first, total, &exit))
    }

    /// `getAllGamelistNodesForSystem(system)`.
    fn get_all_gamelist_nodes_for_system(&mut self, system: &SystemDataRef) {
        let root_file_data = system.get_root_folder();
        let subsys_files = root_file_data.get_files_recursive(FileType::Game as u32, true);
        self.all_files.extend(subsys_files);
    }

    /// `getAllGamelistNodes()`.
    fn get_all_gamelist_nodes(&mut self) {
        for it in system_data::system_vector() {
            // We only want nodes from game systems that are not collections
            if !it.is_game_system() || it.is_collection() {
                continue;
            }

            self.get_all_gamelist_nodes_for_system(&it);
        }
    }

    /// `pickGameListNode(nodeName)`.
    fn pick_game_list_node(&mut self, node_name: &str) {
        let mut miss_ctr = 0usize;
        let itf = loop {
            if self.all_files.is_empty() {
                if let Some(system) = self.system.clone() {
                    self.get_all_gamelist_nodes_for_system(&system);
                } else {
                    self.get_all_gamelist_nodes();
                }

                if self.all_files.is_empty() {
                    return; // no games at all
                }
                self.all_files_size = self.all_files.len();
                system_data::with_urng(|rng| self.all_files.shuffle(rng));
            }

            let itf = self.all_files.pop().expect("refilled above");
            if (node_name == "video" && !itf.get_video_path().is_empty())
                || (node_name == "image" && !itf.get_image_path().is_empty())
            {
                break itf;
            }
            miss_ctr += 1;
            if miss_ctr == self.all_files_size {
                // avoid looping forever when no candidate exist
                // with image/video path set
                return;
            }
        };

        self.current_game = Some(itf);
    }

    /// `prepareScreenSaverMedia(nodeName, path)`.
    fn prepare_screen_saver_media(&self, node_name: &str, path: &mut String) {
        if let Some(game) = &self.current_game {
            *path = if node_name == "video" {
                game.get_video_path()
            } else {
                game.get_image_path()
            };
            let game_info = settings::get_string("ScreenSaverGameInfo");
            // Batocera draws the game info itself (`GameOverlay`); only
            // omxplayer, drawing above the window, still gets subtitles
            if game_info != "never" && uses_omx_player() {
                let source = game.get_source_file_data();
                let system_name = source.get_system().get_full_name().to_owned();
                write_subtitle(&source.get_name(), &system_name, game_info == "always");
            }
        }
    }

    /// `pickRandomVideo(path, keepSame = false)`.
    fn pick_random_video(&mut self, path: &mut String, keep_same: bool) {
        if !keep_same {
            self.pick_game_list_node("video");
        }
        self.prepare_screen_saver_media("video", path);
    }

    /// `pickRandomGameListImage(path, keepSame = false)`.
    fn pick_random_game_list_image(&mut self, path: &mut String, keep_same: bool) {
        if !keep_same {
            self.pick_game_list_node("image");
        }
        self.prepare_screen_saver_media("image", path);
    }

    /// `pickRandomCustomMedia(path)`.
    fn pick_random_custom_media(&mut self, path: &mut String) {
        if self.custom_media_files.is_empty() {
            let media_dir = settings::get_string("SlideshowScreenSaverMediaDir");
            if !media_dir.is_empty() && file_system_util::exists(&media_dir) {
                self.custom_media_files = Self::get_custom_media_files(&media_dir);
                if self.custom_media_files.is_empty() {
                    log::error!("Slideshow Screensaver - No media files found\n");
                    return;
                }
            } else {
                log::error!(
                    "Slideshow Screensaver - Media directory does not exist: {media_dir}\n"
                );
                return;
            }
            system_data::with_urng(|rng| self.custom_media_files.shuffle(rng));
        }
        if let Some(p) = self.custom_media_files.pop() {
            *path = p;
        }
    }

    /// Batocera's `pickRandomCustomImage(true)`: a video of
    /// `SlideshowScreenSaverVideoDir` (the screenshots folder when empty),
    /// recursively with `SlideshowScreenSaverVideoRecurse`, matching
    /// `SlideshowScreenSaverVideoFilter`. The folder is listed once per
    /// screensaver session and its videos shown in a shuffled order.
    fn pick_random_custom_video(&mut self, path: &mut String) {
        if self.custom_video_files.is_empty() {
            let mut video_dir = settings::get_string("SlideshowScreenSaverVideoDir");
            if video_dir.is_empty() {
                video_dir = crate::core::paths::get().screenshots.clone();
            }
            if !file_system_util::is_directory(&video_dir) {
                log::error!(
                    "Slideshow Screensaver - Image directory does not exist: {video_dir}\n"
                );
                return;
            }
            let video_filter = settings::get_string("SlideshowScreenSaverVideoFilter");
            self.custom_video_files = file_system_util::get_dir_content(
                &video_dir,
                settings::get_bool("SlideshowScreenSaverVideoRecurse"),
            )
            .into_iter()
            .filter(|it| {
                file_system_util::is_regular_file(it)
                    && (video_filter.is_empty()
                        || video_filter.contains(&file_system_util::get_extension(it)))
            })
            .collect();
            if self.custom_video_files.is_empty() {
                log::error!("Slideshow Screensaver - No image files found\n");
                return;
            }
            system_data::with_urng(|rng| self.custom_video_files.shuffle(rng));
        }
        if let Some(p) = self.custom_video_files.pop() {
            *path = p;
        }
    }

    /// `getCustomMediaFiles(mediaDir)`.
    ///
    /// ES quirk: a file matching both filters (any file when both are
    /// empty) is listed twice, so it comes up twice as often.
    fn get_custom_media_files(media_dir: &str) -> Vec<String> {
        let image_filter = settings::get_string("SlideshowScreenSaverImageFilter");
        let video_filter = settings::get_string("SlideshowScreenSaverVideoFilter");
        let mut matching_files = Vec::new();
        let dir_content = file_system_util::get_dir_content(
            media_dir,
            settings::get_bool("SlideshowScreenSaverRecurse"),
        );

        for it in dir_content {
            if file_system_util::is_regular_file(&it) {
                let extension = file_system_util::get_extension(&it);
                // If the image filter is empty, or the file extension is in the filter string,
                //  add it to the matching files list
                if image_filter.is_empty() || image_filter.contains(&extension) {
                    matching_files.push(it.clone());
                }
                // Also add video files
                if video_filter.is_empty() || video_filter.contains(&extension) {
                    matching_files.push(it);
                }
            }
        }
        matching_files
    }

    /// `changeMediaItem(next = true)`.
    fn change_media_item(&mut self, next: bool) {
        // the next picture or video shows (frame elision)
        crate::core::frame_elision::request();
        if !next {
            // swap entries
            std::mem::swap(&mut self.current_game, &mut self.previous_game);
        } else {
            self.previous_game = self.current_game.take();
        }
        self.stop_background_audio = false;
        self.changing_media = true;
        self.stop_screen_saver(true);
        let system = self.system.clone();
        self.start_screen_saver(system);
        self.changing_media = false;
        self.state = State::ScreenSaverActive;
    }

    /// `setBackground()`.
    fn set_background() {
        // Render black background
        renderer::set_matrix(&Transform::IDENTITY);
        renderer::draw_rect(
            0.0,
            0.0,
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
            0x000000FF,
            0x000000FF,
        );
    }
}

impl Drop for SystemScreenSaver {
    /// `~SystemScreenSaver()`.
    fn drop(&mut self) {
        // Delete subtitle file, if existing
        remove_title_path();
        self.current_game = None;
        self.video_screensaver = None;
        self.image_screensaver = None;
        self.overlay = None;
    }
}

/// Batocera (SV9): the "suspend" screensaver suspends the system, then
/// ends; "black" where the system cannot suspend. Whether it suspended.
fn suspend_instead() -> bool {
    if !(settings::get_string_with("ScreenSaverBehavior", |b| b == "suspend")
        && api_system::is_scripting_supported(ScriptId::Suspend))
    {
        return false;
    }
    api_system::suspend();
    // Batocera bug fixed: Batocera cancelled the screensaver before the
    // window marked it running, so the cancel did nothing and the first
    // button pressed after the resume only ended an invisible screensaver.
    // The cancel runs once the window has.
    window::defer(window::cancel_screen_saver_after_suspend);
    true
}

/// The state a video or slideshow screensaver starts in: fade out the
/// windows, skip fading in Instant mode.
fn fade_out_state() -> State {
    if power_saver::get_mode() == power_saver::Mode::Instant {
        State::ScreenSaverActive
    } else {
        State::FadeOutWindow
    }
}

impl ScreenSaver for SystemScreenSaver {
    /// `startScreenSaver(system = NULL)`.
    fn start_screen_saver(&mut self, system: Option<SystemDataRef>) {
        self.system = system;

        if suspend_instead() {
            return;
        }
        // if set to index files in background, start thread
        if settings::get_bool("BackgroundIndexing") {
            self.exit.store(false, Ordering::SeqCst);
            self.thread = Some(self.start_background_indexing());
        }

        let screensaver_behavior = settings::get_string("ScreenSaverBehavior");
        if !self.changing_media && self.state == State::Inactive {
            // Batocera's StopMusicOnScreenSaver (every screensaver type)
            music_hook(|h| h.stop);
        }
        if self.video_screensaver.is_none() && screensaver_behavior == "random video" {
            // Configure to fade out the windows, Skip Fading if Instant mode
            self.state = fade_out_state();
            self.swap_timeout = settings::get_int("ScreenSaverSwapVideoTimeout");
            self.opacity = 0.0;

            // Load a random video
            let mut path = String::new();
            if settings::get_bool("SlideshowScreenSaverCustomVideoSource") {
                // Batocera: custom videos are not tied to the game list
                self.pick_random_custom_video(&mut path);
                self.current_game = None;
            } else {
                let keep_same = self.current_game.is_some();
                self.pick_random_video(&mut path, keep_same);

                let mut retry = 200;
                while retry > 0
                    && ((path.is_empty() || !file_system_util::exists(&path))
                        || self.current_game.is_none())
                {
                    retry -= 1;
                    self.pick_random_video(&mut path, false);
                }
            }

            if !path.is_empty() && file_system_util::exists(&path) {
                self.set_video_screensaver(&path);
                if let Some(game) = &self.current_game {
                    let system_name = game.get_system().get_name().to_owned();
                    scripting::fire_event(
                        "screensaver-game-select",
                        &[
                            &system_name,
                            game.get_path(),
                            &game.get_name(),
                            "randomvideo",
                        ],
                    );
                    // Batocera (X2)
                    scripting::fire_game_selected(&system_name, game.get_path(), &game.get_name());
                }
                return;
            }
        } else if screensaver_behavior == "slideshow" {
            // Configure to fade out the windows, Skip Fading if Instant mode
            self.state = fade_out_state();
            self.swap_timeout = settings::get_int("ScreenSaverSwapMediaTimeout");
            self.opacity = 0.0;

            // Load a random media
            let mut path = String::new();
            if settings::get_bool("SlideshowScreenSaverCustomMediaSource") {
                self.pick_random_custom_media(&mut path);
                // Custom media are not tied to the game list
                self.current_game = None;
            } else {
                let keep_same = self.current_game.is_some();
                self.pick_random_game_list_image(&mut path, keep_same);
            }

            if Self::is_file_video(&path) {
                self.set_video_screensaver(&path);
            } else {
                self.set_image_screensaver(&path);
            }

            let bg_audio_file = settings::get_string("SlideshowScreenSaverBackgroundAudioFile");
            if self.background_audio.is_none()
                && !bg_audio_file.is_empty()
                && file_system_util::exists(&bg_audio_file)
            {
                // paused PS so that the background audio keeps playing
                power_saver::pause();
                let audio = Sound::get(&bg_audio_file);
                audio.play();
                self.background_audio = Some(audio);
            }

            if let Some(game) = &self.current_game {
                let system_name = game.get_system().get_name().to_owned();
                scripting::fire_event(
                    "screensaver-game-select",
                    &[
                        &system_name,
                        &game.get_file_name(),
                        &game.get_name(),
                        "slideshow",
                    ],
                );
                // Batocera (X2): the path, where ES gives the file name
                scripting::fire_game_selected(&system_name, game.get_path(), &game.get_name());
            }
            return;
        }
        // No videos. Just use a standard screensaver
        self.state = State::ScreenSaverActive;
        self.current_game = None;
        // ES bug fixed: only setting a video or an image resets the swap
        // timer, so once the swap timeout has passed, "dim", "black" (and a
        // "random video" one without videos) restarted on every frame:
        // a file removal, a PowerSaver reset and, with BackgroundIndexing,
        // a new indexing thread per frame. They restart once per timeout.
        self.timer = 0;
    }

    /// `stopScreenSaver(toResume = false)`.
    fn stop_screen_saver(&mut self, to_resume: bool) {
        remove_title_path();
        if self.stop_background_audio
            && let Some(audio) = self.background_audio.take()
        {
            audio.stop();
            // if we were playing audio, we paused PS
            power_saver::resume();
        }

        // so that we stop the background audio next time, unless we're restarting the screensaver
        self.stop_background_audio = true;

        self.video_screensaver = None;
        self.image_screensaver = None;
        self.overlay = None;
        self.video_ended.set(false);

        if !to_resume {
            // if we're not changing videos or images, let's delete the random list
            // and all the scrensaver session-related variables
            self.current_game = None;
            self.previous_game = None;
            self.all_files.clear();
            self.system = None;
            self.custom_video_files.clear();
            self.decoration_sets = None;
            if self.state != State::Inactive {
                // Batocera's StopMusicOnScreenSaver: the music comes back
                music_hook(|h| h.restore);
                // Batocera (X2): the screensaver announced its own games,
                // the selection is announced again (deferred: the views may
                // be borrowed up the stack)
                crate::core::window::defer(announce_selection);
            }
        }

        // Exit the indexing thread in case it's running. Check if thread still exists.
        // ES bug fixed: `mThread` is never initialized by the constructor, so
        // ES joins a garbage pointer when indexing is on and no thread was
        // ever started; `None` here.
        if settings::get_bool("BackgroundIndexing")
            && let Some(thread) = self.thread.take()
        {
            self.exit.store(true, Ordering::SeqCst);
            let _ = thread.join();
        }

        // we need this to loop through different videos
        self.state = State::Inactive;
        self.handle_screen_saver_editing_collection();
        power_saver::running_screen_saver(false);
    }

    /// `renderScreenSaver()`.
    fn render_screen_saver(&mut self) {
        // MiSTerStation: read without the copy ES makes on every frame
        let (random_video, slideshow, dim) =
            settings::get_string_with("ScreenSaverBehavior", |b| {
                (b == "random video", b == "slideshow", b == "dim")
            });
        if self.video_screensaver.is_some() && (random_video || slideshow) {
            Self::set_background();

            // Only render the video if the state requires it
            if self.state >= State::FadeInVideo {
                let clipped = self.viewport().push_clip();
                if let Some(video) = &self.video_screensaver {
                    video.borrow_mut().render(&Transform::IDENTITY);
                }
                if clipped {
                    renderer::pop_clip_rect();
                }

                // Batocera's game info, decoration and clock
                let opacity = 255 - (self.opacity * 255.0) as u8;
                if let Some(overlay) = &mut self.overlay {
                    let show_info =
                        settings::get_string_with("ScreenSaverGameInfo", |v| v != "never")
                            && !uses_omx_player()
                            && overlay.fade() != 0.0;
                    let info = show_info.then(|| (f32::from(opacity) * overlay.fade()) as u8);
                    overlay.render(opacity, info);
                }
            }

            // Check if slideshow then loop background music
            if slideshow
                && let Some(audio) = &self.background_audio
                && !audio.is_playing()
            {
                audio.play();
            }
        } else if self.image_screensaver.is_some() && slideshow {
            Self::set_background();

            // Only render the image if the state requires it
            let opacity = 255 - (self.opacity * 255.0) as u8;
            let viewport = self.viewport();
            if let Some(image) = &mut self.image_screensaver
                && self.state >= State::FadeInVideo
                && image.has_image()
            {
                image.set_opacity(opacity);

                let clipped = viewport.push_clip();
                image.render(&Transform::IDENTITY);
                if clipped {
                    renderer::pop_clip_rect();
                }

                // Batocera's game info, decoration and clock
                if let Some(overlay) = &mut self.overlay {
                    overlay.render(opacity, Some(opacity));
                }
            }

            // Check if we need to restart the background audio
            if let Some(audio) = &self.background_audio
                && !audio.is_playing()
            {
                audio.play();
            }
        } else if self.state != State::Inactive {
            renderer::set_matrix(&Transform::IDENTITY);
            // `unsigned char color`: 0xA0 or 0xFF, black with that alpha
            let color: u32 = if dim { 0x000000A0 } else { 0x000000FF };
            renderer::draw_rect(
                0.0,
                0.0,
                renderer::get_screen_width() as f32,
                renderer::get_screen_height() as f32,
                color,
                color,
            );
        }
    }

    /// Not in ES: running (any state but inactive), every behavior but
    /// "dim" draws an opaque black rectangle over the whole screen first
    /// (`setBackground`, or the black screensaver's rectangle) in
    /// [`render_screen_saver`](Self::render_screen_saver).
    fn hides_screen(&mut self) -> bool {
        self.state != State::Inactive
            && !settings::get_string_with("ScreenSaverBehavior", |b| b == "dim")
    }

    /// `allowSleep()`.
    fn allow_sleep(&mut self) -> bool {
        //return false;
        self.video_screensaver.is_none() && self.image_screensaver.is_none()
    }

    /// `update(deltaTime)`.
    fn update(&mut self, delta_time: i32) {
        // Batocera: the video ended, show the next one
        if self.video_ended.replace(false) && self.state != State::Inactive {
            self.change_media_item(true);
        }

        // Use this to update the fade value for the current fade stage
        if self.state == State::FadeOutWindow {
            self.opacity += delta_time as f32 / FADE_TIME as f32;
            if self.opacity >= 1.0 {
                self.opacity = 1.0;

                // Update to the next state
                self.state = State::FadeInVideo;
            }
        } else if self.state == State::FadeInVideo {
            self.opacity -= delta_time as f32 / FADE_TIME as f32;
            if self.opacity <= 0.0 {
                self.opacity = 0.0;
                // Update to the next state
                self.state = State::ScreenSaverActive;
            }
        } else if self.state == State::ScreenSaverActive {
            // Update the timer that swaps the videos/images
            // (ES bug fixed: see the end of start_screen_saver)
            self.timer += delta_time;
            if self.timer > self.swap_timeout {
                self.change_media_item(true);
            }
        }

        // If we have a loaded video/image then update it
        if let Some(video) = &self.video_screensaver {
            video.borrow_mut().update(delta_time);
        } else if let Some(image) = &mut self.image_screensaver {
            image.update(delta_time);
        }

        // Batocera's overlay: the clock, the game info fades of a video
        if let Some(overlay) = &mut self.overlay {
            let next_second = overlay.update(delta_time);
            if self.video_screensaver.is_some() {
                overlay.update_video(delta_time);
            } else if let Some(ms) = next_second {
                // a still slideshow sleeps: wake it when the clock changes
                power_saver::wake_in(ms);
            }
        }
    }

    /// `isScreenSaverActive()`.
    fn is_screen_saver_active(&mut self) -> bool {
        self.state != State::Inactive
    }

    /// `getCurrentGame()`.
    fn get_current_game(&mut self) -> Option<FileDataRef> {
        self.current_game.clone()
    }

    /// `selectGame(launch)`.
    fn select_game(&mut self, launch: bool) {
        if let Some(game_to_select) = self.current_game.clone() {
            //Stop screensaver
            self.stop_background_audio = true;
            self.stop_screen_saver(false);

            let vc = view_controller::get();
            let system = game_to_select.get_system();
            vc.go_to_game_list(&system);
            let view = vc.get_game_list_view(&system);
            if launch {
                view.borrow_mut().launch(&game_to_select);
            } else {
                // Flag true is set to re-calculate the cursor position on the visible gamelist section on screen.
                // This flag is only to be set when there is no previous navigation state,
                // i.e. when jumping to a game from the screensaver or launching a game.
                // The latter case is covered in view->launch() ==> ViewController::launch().
                // The former case must be flagged as below.
                // see also: TextListComponent.REFRESH_LIST_CURSOR_POS and its usage for the 'true' flag
                view.borrow_mut().set_cursor(&game_to_select, true);
            }
        }
    }

    /// `inputDuringScreensaver(config, input)`.
    fn input_during_screensaver(&mut self, config: &InputConfig, input: Input) -> bool {
        let mut input_consumed = false;
        let screensaver_type = settings::get_string("ScreenSaverBehavior");
        let is_media_screensaver =
            screensaver_type == "random video" || screensaver_type == "slideshow";

        if !window::is_sleeping() && is_media_screensaver {
            // catch any valid screensaver or invalid inputs here to prevent screensaver from stopping
            input_consumed = input_consumed || config.get_mapped_to(input).is_empty();

            let is_next_input =
                config.is_mapped_like("right", input) || config.is_mapped_to("select", input);
            let is_previous_input = config.is_mapped_like("left", input);
            let is_favorite_input =
                config.is_mapped_like(crate::core::input_config::button_y(), input);
            let is_start_input = config.is_mapped_to("start", input);
            let is_select_game_input =
                config.is_mapped_to(crate::core::input_config::button_ok(), input);
            let use_gamelistmedia = screensaver_type == "random video"
                || !settings::get_bool("SlideshowScreenSaverCustomMediaSource");

            if input.value != 0 {
                if is_next_input {
                    self.change_media_item(true);
                    input_consumed = true;
                } else if use_gamelistmedia {
                    if is_previous_input && self.previous_game.is_some() {
                        self.change_media_item(false);
                        input_consumed = true;
                    } else if is_start_input || is_select_game_input {
                        self.select_game(is_start_input);
                        input_consumed = false;
                    } else if is_favorite_input && !ui_mode_controller::is_ui_mode_kid() {
                        // ES asserts mCurrentGame != NULL (and crashes in
                        // release builds when it is)
                        if let Some(game) = &self.current_game {
                            collection_system_manager::toggle_game_in_collection(game);
                        }
                        input_consumed = true;
                    }
                }
            }
        }
        input_consumed
    }
}

/// What the media getters of one game need, taken on the main thread for
/// the indexing thread.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MediaProbe {
    video: String,
    marquee: String,
    thumbnail: String,
    image: String,
    /// `<start path>/images/<display name>`, when a getter may look for
    /// local art.
    local_art_base: Option<String>,
}

impl MediaProbe {
    fn of(file: &FileDataRef) -> Self {
        let md = file.metadata.borrow();
        let (video, marquee, thumbnail, image) = (
            md.get("video").to_owned(),
            md.get("marquee").to_owned(),
            md.get("thumbnail").to_owned(),
            md.get("image").to_owned(),
        );
        drop(md);
        let local_art_base = (video.is_empty() || marquee.is_empty() || image.is_empty())
            .then(|| format!("{}/images/{}", file.storage_root(), file.get_display_name()));
        Self {
            video,
            marquee,
            thumbnail,
            image,
            local_art_base,
        }
    }

    /// `FileData::localArt`: the first existing `<base><suffix>.png|.jpg`.
    fn local_art(&self, suffix: &str) -> String {
        let Some(base) = &self.local_art_base else {
            return String::new();
        };
        for ext in [".png", ".jpg"] {
            let path = format!("{base}{suffix}{ext}");
            if file_system_util::exists(&path) {
                return path;
            }
        }
        String::new()
    }

    /// `getVideoPath()`.
    fn video_path(&self, local_art: bool) -> String {
        if self.video.is_empty()
            && local_art
            && let Some(base) = &self.local_art_base
        {
            let path = format!("{base}-video.mp4");
            if file_system_util::exists(&path) {
                return path;
            }
        }
        self.video.clone()
    }

    /// `getMarqueePath()`.
    fn marquee_path(&self, local_art: bool) -> String {
        if self.marquee.is_empty() && local_art {
            return self.local_art("-marquee");
        }
        self.marquee.clone()
    }

    /// `getThumbnailPath()`.
    fn thumbnail_path(&self, local_art: bool) -> String {
        if !self.thumbnail.is_empty() {
            return self.thumbnail.clone();
        }
        if self.image.is_empty() && local_art {
            return self.local_art("-image");
        }
        self.image.clone()
    }

    /// `getImagePath()` (ES quirk: local art even without `LocalArt`).
    fn image_path(&self) -> String {
        if self.image.is_empty() {
            return self.local_art("-image");
        }
        self.image.clone()
    }
}

/// The loop of `backgroundIndexing()`: `probes[i]` is entry `first + i`
/// of the `total` games.
fn index_media(probes: &[MediaProbe], first: usize, total: usize, exit: &AtomicBool) {
    log::debug!("Background indexing starting.");

    let local_art = settings::get_bool("LocalArt");
    let start_ts = std::time::Instant::now();
    loop {
        let last_index = LAST_INDEX.load(Ordering::SeqCst);
        if last_index >= total {
            break;
        }
        if exit.load(Ordering::SeqCst) {
            break;
        }
        if let Some(p) = last_index.checked_sub(first).and_then(|i| probes.get(i)) {
            file_system_util::exists(&p.video_path(local_art));
            file_system_util::exists(&p.marquee_path(local_art));
            file_system_util::exists(&p.thumbnail_path(local_art));
            file_system_util::exists(&p.image_path());
        }
        LAST_INDEX.store(last_index + 1, Ordering::SeqCst);
    }
    log::debug!(
        "Indexed a total of {} entries in {} ms. Stopping.",
        LAST_INDEX.load(Ordering::SeqCst),
        start_ts.elapsed().as_millis()
    );
}

#[cfg(test)]
mod tests;
