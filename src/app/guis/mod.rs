//! Port of `es-app/src/guis`.

pub mod gui_bluetooth_device_options;
pub mod gui_bluetooth_devices;
pub mod gui_bluetooth_pair;
pub mod gui_collection_systems_options;
pub mod gui_controller_tester;
pub mod gui_controllers_settings;
pub mod gui_edit_home;
pub mod gui_emulator_settings;
pub mod gui_favorite_music_selector;
pub mod gui_file_browser;
pub mod gui_game_achievements;
pub mod gui_game_options;
pub mod gui_game_scraper;
pub mod gui_game_versions;
pub mod gui_gamelist_filter;
pub mod gui_gamelist_options;
pub mod gui_general_screensaver_options;
pub mod gui_image_viewer;
pub mod gui_info_popup;
pub mod gui_key_mapping_editor;
pub mod gui_keyboard_layout;
pub mod gui_keyboardtopads;
pub mod gui_loading;
pub mod gui_menu;
pub mod gui_meta_data_ed;
pub mod gui_mister_favorite;
pub mod gui_mister_unpack;
pub mod gui_music_source;
pub mod gui_net_play;
pub mod gui_net_play_settings;
pub mod gui_qr_code;
pub mod gui_random_collection_options;
pub mod gui_retro_achievements;
pub mod gui_retro_achievements_settings;
pub(crate) mod gui_romm_download;
pub(crate) mod gui_romm_pairing;
pub(crate) mod gui_romm_saves;
pub(crate) mod gui_romm_settings;
pub mod gui_rotation_preview;
pub mod gui_save_state;
pub mod gui_scraper_start;
pub mod gui_screensaver_options;
pub mod gui_settings;
pub mod gui_slideshow_screensaver_options;
pub mod gui_startup_game;
pub mod gui_system_options;
pub mod gui_theme_configuration;
pub mod gui_theme_installer;
pub mod gui_video_screensaver_options;
pub mod gui_video_viewer;
pub mod gui_wifi;
pub mod menu_stubs;
#[cfg(any(feature = "mister-system", test))]
pub mod mister;
pub mod storage_requests;

/// Helpers shared by the tests of the gamelist and scraper GUIs: a
/// keyboard input config, a ROM tree fixture, and fakes standing for the
/// `ViewController` / `CollectionSystemManager` calls (those singletons
/// are ported and tested on their own; each GUI reaches them through a
/// private `ext` module that the tests swap for [`test_util::ext`]).
#[cfg(test)]
pub(crate) mod test_util {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::app::file_data::{FileChangeType, FileDataRef};
    use crate::app::platform_id::PlatformId;
    use crate::app::system_data::{SystemData, SystemDataRef, SystemEnvironmentData};
    use crate::app::views::gamelist::i_game_list_view::IGameListView;
    use crate::core::backend::keycodes::{
        SDLK_DOWN, SDLK_ESCAPE, SDLK_F1, SDLK_F2, SDLK_LEFT, SDLK_PAGEDOWN, SDLK_PAGEUP,
        SDLK_RETURN, SDLK_RIGHT, SDLK_UP,
    };
    use crate::core::components::test_util as core_test_util;
    use crate::core::gui_component::{GuiComponent, GuiComponentBase};
    use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig, InputType};
    use crate::core::settings;
    use crate::core::theme_data::ThemeData;
    use crate::core::utils::file_system_util::{set_home_path, test_home_lock};
    use crate::core::window;

    pub use crate::core::backend::keycodes::{
        SDLK_DOWN as DOWN, SDLK_ESCAPE as B, SDLK_F1 as START, SDLK_F2 as SELECT,
        SDLK_LEFT as LEFT, SDLK_RETURN as A, SDLK_RIGHT as RIGHT, SDLK_UP as UP,
    };

    /// A keyboard config: A = RETURN, B = ESCAPE, START = F1, SELECT = F2,
    /// shoulders = PAGEUP / PAGEDOWN, and the arrows.
    pub fn keyboard() -> InputConfig {
        let cfg = InputConfig::new(DEVICE_KEYBOARD, "Keyboard", "-1");
        let key = |id| Input::new(DEVICE_KEYBOARD, InputType::Key, id, 1, true);
        cfg.map_input("a", key(SDLK_RETURN));
        cfg.map_input("b", key(SDLK_ESCAPE));
        cfg.map_input("start", key(SDLK_F1));
        cfg.map_input("select", key(SDLK_F2));
        cfg.map_input("up", key(SDLK_UP));
        cfg.map_input("down", key(SDLK_DOWN));
        cfg.map_input("left", key(SDLK_LEFT));
        cfg.map_input("right", key(SDLK_RIGHT));
        cfg.map_input("leftshoulder", key(SDLK_PAGEUP));
        cfg.map_input("rightshoulder", key(SDLK_PAGEDOWN));
        cfg
    }

    /// A key event through `window::input`.
    pub fn key(cfg: &InputConfig, id: i32, value: i32) {
        window::input(
            cfg,
            Input::new(DEVICE_KEYBOARD, InputType::Key, id, value, false),
        );
    }

    /// Press and release.
    pub fn press(cfg: &InputConfig, id: i32) {
        key(cfg, id, 1);
        key(cfg, id, 0);
    }

    /// Removes every GUI (dropping them, destructors included).
    pub fn clear_stack() {
        while let Some(id) = window::peek_gui_id() {
            window::remove_gui(id);
        }
        window::flush_deferred();
    }

    /// The process-wide state locked for a test: home path, settings and
    /// screen size, plus a ROM folder.
    pub struct Fixture {
        _lock: crate::core::test_lock::TestLock,
        _dir: tempfile::TempDir,
        pub home: String,
        pub roms: String,
    }

    impl Fixture {
        pub fn new() -> Self {
            core_test_util::screen();
            let lock = test_home_lock();
            let dir = tempfile::tempdir().unwrap();
            let base = dir.path().to_str().unwrap().to_owned();
            let home = format!("{base}/home");
            let roms = format!("{base}/roms");
            std::fs::create_dir_all(format!("{home}/.emulationstation")).unwrap();
            std::fs::create_dir_all(&roms).unwrap();
            set_home_path(&home);
            crate::test_support::set_gamelist_settings();
            for (k, v) in [
                ("SlideshowScreenSaverCustomMediaSource", false),
                ("ScrapeRatings", true),
                ("ScreenSaverControls", true),
                ("Debug", false),
            ] {
                settings::set_bool(k, v);
            }
            settings::set_string("SaveGamelistsMode", "on exit");
            settings::set_string("UIMode", "Full");
            settings::set_string("ScreenSaverBehavior", "dim");
            settings::set_string("Scraper", "ScreenScraper");
            settings::set_int("ScraperResizeWidth", 0);
            settings::set_int("ScraperResizeHeight", 0);
            crate::app::system_data::with_system_vector(Vec::clear);
            ext::reset();
            clear_stack();
            Self {
                _lock: lock,
                _dir: dir,
                home,
                roms,
            }
        }

        /// A system scanning `<roms>/<name>` where `files` are created
        /// (`a/b.ext` makes a folder).
        pub fn system(
            &self,
            name: &str,
            platforms: &[PlatformId],
            files: &[&str],
        ) -> SystemDataRef {
            let start = format!("{}/{name}", self.roms);
            std::fs::create_dir_all(&start).unwrap();
            for f in files {
                let p = format!("{start}/{f}");
                std::fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap();
                std::fs::write(p, "").unwrap();
            }
            let env = Rc::new(SystemEnvironmentData {
                start_path: start,
                search_extensions: vec![".nes".to_owned(), ".zip".to_owned()],
                launch_command: String::new(),
                platform_ids: platforms.to_vec(),
                ..SystemEnvironmentData::default()
            });
            SystemData::new(name, &name.to_uppercase(), env, name, false)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            clear_stack();
            crate::app::system_data::with_system_vector(Vec::clear);
            ext::reset();
        }
    }

    /// The child of `folder` named `name`.
    pub fn child(folder: &FileDataRef, name: &str) -> FileDataRef {
        folder
            .get_children()
            .iter()
            .find(|f| f.get_name() == name)
            .unwrap_or_else(|| panic!("no child {name}"))
            .clone()
    }

    /// The names of the children of `folder`.
    pub fn names(folder: &FileDataRef) -> Vec<String> {
        folder.get_children().iter().map(|f| f.get_name()).collect()
    }

    /// A gamelist view recording what the GUIs do to it in the [`ext`]
    /// log.
    pub struct FakeView {
        base: GuiComponentBase,
        pub cursor: FileDataRef,
        pub viewport_top: i32,
        theme: Rc<ThemeData>,
        /// The folder open in the list (`IGameListView::open_folder`).
        pub open: Option<FileDataRef>,
    }

    impl FakeView {
        pub fn new(cursor: &FileDataRef) -> Rc<RefCell<Self>> {
            Rc::new(RefCell::new(Self {
                base: GuiComponentBase::new(),
                cursor: cursor.clone(),
                viewport_top: 0,
                theme: Rc::new(ThemeData::new()),
                open: None,
            }))
        }
    }

    impl GuiComponent for FakeView {
        fn base(&self) -> &GuiComponentBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut GuiComponentBase {
            &mut self.base
        }
    }

    impl IGameListView for FakeView {
        fn on_file_changed(&mut self, file: &FileDataRef, change: FileChangeType) {
            ext::log(format!("view changed {} {change:?}", file.get_name()));
        }
        fn on_theme_changed(&mut self, _theme: &Rc<ThemeData>) {}
        fn set_theme(&mut self, theme: &Rc<ThemeData>) {
            self.theme = theme.clone();
        }
        fn get_theme(&self) -> Rc<ThemeData> {
            self.theme.clone()
        }
        fn get_cursor(&mut self) -> FileDataRef {
            self.cursor.clone()
        }
        fn set_cursor(&mut self, file: &FileDataRef, refresh: bool) {
            ext::log(format!("view cursor {} {refresh}", file.get_name()));
            self.cursor = file.clone();
        }
        fn get_viewport_top(&mut self) -> i32 {
            self.viewport_top
        }
        fn set_viewport_top(&mut self, index: i32) {
            ext::log(format!("view viewport {index}"));
            self.viewport_top = index;
        }
        fn remove(&mut self, game: &FileDataRef, delete_file: bool, refresh_view: bool) {
            ext::log(format!(
                "view remove {} {delete_file} {refresh_view}",
                game.get_name()
            ));
        }
        fn get_name(&self) -> &'static str {
            "fake"
        }
        fn launch(&mut self, _game: &FileDataRef) {}
        fn open_folder(&self) -> Option<FileDataRef> {
            self.open.clone()
        }
    }

    /// The fakes of the `ext` modules: what the GUIs call on
    /// `ViewController` and `CollectionSystemManager`, logged.
    pub mod ext {
        use std::cell::RefCell;
        use std::rc::Rc;

        use super::FakeView;
        use crate::app::file_data::{FileData, FileDataRef};
        use crate::app::system_data::SystemDataRef;
        use crate::app::views::gamelist::i_game_list_view::IGameListViewRef;

        #[derive(Default)]
        struct State {
            log: Vec<String>,
            views: Vec<(String, IGameListViewRef)>,
            bundle: Option<SystemDataRef>,
            custom: Vec<String>,
            editing: String,
            random: Option<SystemDataRef>,
        }

        thread_local! {
            static STATE: RefCell<State> = RefCell::new(State::default());
        }

        fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
            STATE.with(|s| f(&mut s.borrow_mut()))
        }

        pub fn reset() {
            let old = with(std::mem::take);
            drop(old);
        }

        pub fn log(line: String) {
            with(|s| s.log.push(line));
        }

        pub fn take_log() -> Vec<String> {
            with(|s| std::mem::take(&mut s.log))
        }

        /// Registers the view of `system`, with its cursor on `cursor`.
        pub fn set_view(system: &SystemDataRef, cursor: &FileDataRef) -> Rc<RefCell<FakeView>> {
            let view = FakeView::new(cursor);
            with(|s| {
                s.views.retain(|(n, _)| n != system.get_name());
                s.views.push((system.get_name().to_owned(), view.clone()));
            });
            view
        }

        pub fn set_collections(
            bundle: Option<SystemDataRef>,
            custom: &[&str],
            editing: &str,
            random: Option<SystemDataRef>,
        ) {
            with(|s| {
                s.bundle = bundle;
                s.custom = custom.iter().map(|c| (*c).to_owned()).collect();
                s.editing = editing.to_owned();
                s.random = random;
            });
        }

        /// `ViewController::get()->getGameListView(system)`.
        pub fn game_list_view(system: &SystemDataRef) -> IGameListViewRef {
            with(|s| {
                s.views
                    .iter()
                    .find(|(n, _)| n == system.get_name())
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(|| panic!("no view for {}", system.get_name()))
            })
        }

        /// `ViewController::get()->reloadGameListView(system, false)`.
        pub fn reload_game_list_view(system: &SystemDataRef) {
            log(format!("reload {}", system.get_name()));
        }

        /// `folder->getChildrenListToDisplay()` with
        /// `getSystemToView(system) == system`.
        pub fn children_list_to_display(folder: &FileData) -> Vec<FileDataRef> {
            let system = folder.get_system();
            let idx = system.get_index().borrow();
            folder
                .get_children()
                .iter()
                .filter(|f| !idx.is_filtered() || idx.show_file(f))
                .cloned()
                .collect()
        }

        pub fn refresh_collection_systems(file: &FileDataRef) {
            log(format!("refresh collections {}", file.get_name()));
        }

        pub fn custom_collections_bundle() -> Option<SystemDataRef> {
            with(|s| s.bundle.clone())
        }

        pub fn is_custom_collection(name: &str) -> bool {
            with(|s| s.custom.iter().any(|c| c == name))
        }

        pub fn get_editing_collection() -> String {
            with(|s| s.editing.clone())
        }

        pub fn is_editing() -> bool {
            with(|s| !s.editing.is_empty())
        }

        pub fn get_random_collection() -> Option<SystemDataRef> {
            with(|s| s.random.clone())
        }

        pub fn recreate_collection(system: &SystemDataRef) {
            log(format!("recreate {}", system.get_name()));
        }

        pub fn set_edit_mode(name: &str) {
            log(format!("edit mode {name}"));
        }

        pub fn exit_edit_mode() {
            log("exit edit mode".to_owned());
        }

        pub fn delete_collection_files(file: &FileDataRef) {
            log(format!("delete collection files {}", file.get_name()));
        }
    }
}
