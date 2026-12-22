//! Characterization tests of the collection systems: fixture game systems
//! on temporary ROM folders, a view controller double recording the view
//! calls, ES's settings defaults.

use std::collections::HashMap;
use std::fs;

use rand::SeedableRng;
use rand::rngs::StdRng;

use super::*;
use crate::app::file_filter_index::FilterIndexType;
use crate::app::views::gamelist::i_game_list_view::{IGameListView, IGameListViewRef};
use crate::core::components::test_util;
use crate::core::components::video_component::set_test_ticks;
use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::utils::file_system_util::{set_home_path, test_home_lock};

type Log = Rc<RefCell<Vec<String>>>;

/// A gamelist view that records its calls; `remove` deletes the game like
/// `BasicGameListView::remove`.
struct FakeView {
    base: GuiComponentBase,
    system: SystemDataRef,
    log: Log,
    cursor: Option<FileDataRef>,
    viewport_top: i32,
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
        self.log.borrow_mut().push(format!(
            "view {}: {change:?} {}",
            self.system.get_name(),
            file.get_name()
        ));
    }
    fn on_theme_changed(&mut self, _theme: &Rc<ThemeData>) {}
    fn set_theme(&mut self, _theme: &Rc<ThemeData>) {}
    fn get_theme(&self) -> Rc<ThemeData> {
        Rc::new(ThemeData::new())
    }
    fn get_cursor(&mut self) -> FileDataRef {
        self.cursor
            .clone()
            .unwrap_or_else(|| self.system.get_root_folder().clone())
    }
    fn set_cursor(&mut self, file: &FileDataRef, refresh_list_cursor_pos: bool) {
        self.log.borrow_mut().push(format!(
            "view {}: cursor {} {refresh_list_cursor_pos}",
            self.system.get_name(),
            file.get_name()
        ));
        self.cursor = Some(file.clone());
    }
    fn get_viewport_top(&mut self) -> i32 {
        self.viewport_top
    }
    fn set_viewport_top(&mut self, index: i32) {
        self.log.borrow_mut().push(format!(
            "view {}: viewport top {index}",
            self.system.get_name()
        ));
        self.viewport_top = index;
    }
    fn remove(&mut self, game: &FileDataRef, _delete_file: bool, refresh_view: bool) {
        self.log.borrow_mut().push(format!(
            "view {}: remove {}",
            self.system.get_name(),
            game.get_name()
        ));
        let parent = game.get_parent();
        game.destroy();
        if refresh_view && let Some(parent) = parent {
            self.on_file_changed(&parent, FileChangeType::FileRemoved);
        }
    }
    fn get_name(&self) -> &'static str {
        "fake"
    }
    fn launch(&mut self, _game: &FileDataRef) {}
}

/// The `ViewController` double.
struct FakeViews {
    log: Log,
    views: RefCell<HashMap<String, Rc<RefCell<FakeView>>>>,
}

thread_local! {
    /// Whether every view counts as made (a view is made when first
    /// asked for); false: no view was made (Batocera's lazy views).
    static VIEWS_MADE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

impl views::Double for FakeViews {
    fn find_game_list_view(&self, system: &SystemDataRef) -> Option<IGameListViewRef> {
        if !VIEWS_MADE.with(std::cell::Cell::get) {
            return None;
        }
        let view = self
            .views
            .borrow_mut()
            .entry(system.get_name().to_owned())
            .or_insert_with(|| {
                Rc::new(RefCell::new(FakeView {
                    base: GuiComponentBase::new(),
                    system: system.clone(),
                    log: self.log.clone(),
                    cursor: None,
                    viewport_top: 0,
                }))
            })
            .clone();
        Some(view)
    }
    fn on_file_changed(&self, file: &FileDataRef, change: FileChangeType) {
        self.log
            .borrow_mut()
            .push(format!("vc: {change:?} {}", file.get_name()));
    }
    fn remove_game_list_view(&self, system: &SystemDataRef) {
        self.log
            .borrow_mut()
            .push(format!("vc: remove view {}", system.get_name()));
        self.views.borrow_mut().remove(system.get_name());
    }
}

struct Env {
    _lock: crate::core::test_lock::TestLock,
    _dir: tempfile::TempDir,
    home: String,
    roms: String,
    log: Log,
}

impl Drop for Env {
    fn drop(&mut self) {
        set_test_ticks(None);
        views::DOUBLE.with(|d| *d.borrow_mut() = None);
        deps::TEST.with(|t| *t.borrow_mut() = deps::TestDeps::default());
        INSTANCE.with(|i| *i.borrow_mut() = None);
        with_system_vector(Vec::clear);
    }
}

impl Env {
    /// A game system `name` (full name `"<name> full"`, theme folder
    /// `name`) whose folder holds `games` (`.nes` files), appended to the
    /// system vector.
    fn system(&self, name: &str, games: &[&str]) -> SystemDataRef {
        let dir = format!("{}/{name}", self.roms);
        fs::create_dir_all(&dir).unwrap();
        for game in games {
            fs::write(format!("{dir}/{game}"), "").unwrap();
        }
        let env_data = Rc::new(SystemEnvironmentData {
            start_path: dir,
            search_extensions: vec![".nes".to_owned()],
            launch_command: "emu %ROM%".to_owned(),
            platform_ids: Vec::new(),
            mister: None,
            roots: Vec::new(),
        });
        let sys = SystemData::new(name, &format!("{name} full"), env_data, name, false);
        with_system_vector(|v| v.push(sys.clone()));
        sys
    }

    /// [`system`](Self::system) with a full name and platforms.
    fn system_with(
        &self,
        name: &str,
        full_name: &str,
        games: &[&str],
        platform_ids: Vec<PlatformId>,
    ) -> SystemDataRef {
        let dir = format!("{}/{name}", self.roms);
        fs::create_dir_all(&dir).unwrap();
        for game in games {
            fs::write(format!("{dir}/{game}"), "").unwrap();
        }
        let env_data = Rc::new(SystemEnvironmentData {
            start_path: dir,
            search_extensions: vec![".nes".to_owned(), ".zip".to_owned()],
            launch_command: "emu %ROM%".to_owned(),
            platform_ids,
            mister: None,
            roots: Vec::new(),
        });
        let sys = SystemData::new(name, full_name, env_data, name, false);
        with_system_vector(|v| v.push(sys.clone()));
        sys
    }

    /// Writes `~/.emulationstation/collections/<file>`.
    fn collection_file(&self, file: &str, text: &str) {
        fs::write(format!("{}/{file}", get_collections_folder()), text).unwrap();
    }

    /// Writes `~/.emulationstation/themes/<rel>/theme.xml`.
    fn theme(&self, rel: &str) {
        let dir = format!("{}/.emulationstation/themes/{rel}", self.home);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            format!("{dir}/theme.xml"),
            "<theme>\n<formatVersion>6</formatVersion>\n</theme>\n",
        )
        .unwrap();
    }

    fn take_log(&self) -> Vec<String> {
        std::mem::take(&mut self.log.borrow_mut())
    }
}

/// Locks the process-wide home path and settings, sets a fresh home and
/// ROM folder, ES's defaults for the settings the collections read, a
/// view controller double, then `CollectionSystemManager::init`.
fn setup() -> Env {
    let lock = test_home_lock();
    test_util::screen();
    let dir = tempfile::tempdir().unwrap();
    let home = format!("{}/home", dir.path().to_str().unwrap());
    let roms = format!("{}/roms", dir.path().to_str().unwrap());
    fs::create_dir_all(format!("{home}/.emulationstation")).unwrap();
    fs::create_dir_all(&roms).unwrap();
    set_home_path(&home);
    crate::test_support::set_gamelist_settings();
    for (k, v) in [
        ("IgnoreGamelist", true),
        ("CollectionShowSystemInfo", false),
        ("CollectionsShowParenthesisData", false),
        ("SortAllSystems", false),
        ("UseCustomCollectionsSystem", true),
        ("DoublePressRemovesFromFavs", false),
        ("HiddenSystemsShowGames", true),
        ("PortableCollections", false),
    ] {
        settings::set_bool(k, v);
    }
    for (k, v) in [
        ("SaveGamelistsMode", "never"),
        ("UIMode", "Full"),
        ("ThemeSet", ""),
        ("CollectionSystemsAuto", ""),
        ("CollectionSystemsCustom", ""),
        ("RandomCollectionExclusionCollection", ""),
        // ES's order (SortAllSystems); Batocera's sorts have their tests
        ("SortSystems", ""),
        ("UseCustomCollectionsSystemEx", ""),
        ("HiddenSystems", ""),
    ] {
        settings::set_string(k, v);
    }
    settings::set_int("RandomCollectionMaxGames", 0);
    for k in [
        "RandomCollectionSystems",
        "RandomCollectionSystemsAuto",
        "RandomCollectionSystemsCustom",
    ] {
        settings::set_map(k, &BTreeMap::new());
    }
    with_system_vector(Vec::clear);
    while window::take_posted().is_some() {}
    deps::TEST.with(|t| *t.borrow_mut() = deps::TestDeps::default());

    let log = Log::default();
    views::DOUBLE.with(|d| {
        *d.borrow_mut() = Some(Rc::new(FakeViews {
            log: log.clone(),
            views: RefCell::default(),
        }))
    });
    init();
    Env {
        _lock: lock,
        _dir: dir,
        home,
        roms,
        log,
    }
}

fn game(sys: &SystemDataRef, file: &str) -> FileDataRef {
    sys.get_root_folder().get_children_by_filename()[file].clone()
}

fn names(sys: &SystemDataRef) -> Vec<String> {
    sys.get_root_folder()
        .get_children()
        .iter()
        .map(|f| f.get_name())
        .collect()
}

fn system_names() -> Vec<String> {
    system_data::system_vector()
        .iter()
        .map(|s| s.get_name().to_owned())
        .collect()
}

fn auto(name: &str) -> CollectionSystemData {
    get_auto_collection_systems()[name].clone()
}

fn custom(name: &str) -> CollectionSystemData {
    get_custom_collection_systems()[name].clone()
}

fn set_md(file: &FileDataRef, key: &str, value: &str) {
    file.metadata.borrow_mut().set(key, value);
}

fn md(file: &FileDataRef, key: &str) -> String {
    file.metadata.borrow().get(key).to_owned()
}

/// `toggleGameInCollection` and the deferred toggle, at `ticks`.
fn toggle_at(file: &FileDataRef, ticks: u32) -> bool {
    set_test_ticks(Some(ticks));
    let r = toggle_game_in_collection(file);
    window::flush_deferred();
    r
}

/// The toasts queued since the last call.
fn toasts() -> Vec<String> {
    timed_toasts().into_iter().map(|(m, _)| m).collect()
}

/// The toasts queued since the last call, with their durations.
fn timed_toasts() -> Vec<(String, i32)> {
    let mut out = Vec::new();
    while let Some(posted) = window::take_posted() {
        out.extend(posted.messages);
    }
    out
}

#[test]
fn named_toggle_of_the_favorites_needs_one_press() {
    let env = setup();
    let nes = env.system("nes", &["A.nes"]);
    settings::set_string("CollectionSystemsAuto", "favorites");
    settings::set_bool("DoublePressRemovesFromFavs", true);
    load_collection_systems(false);
    let favorites = auto("favorites").system;
    let a = game(&nes, "A.nes");
    // even while a custom collection is edited
    add_new_custom_collection("mine", false);
    set_edit_mode("mine", true);
    toasts();
    env.take_log();
    // the times the source system's view is told the game changed
    let source_told = |log: &[String]| {
        log.iter()
            .filter(|l| *l == "vc: FileMetadataChanged A")
            .count()
    };

    assert!(toggle_game_in_collection_named(&a, "Favorites"));
    window::flush_deferred();
    assert_eq!(md(&a, "favorite"), "true");
    assert_eq!(names(&favorites), ["A"]);
    assert_eq!(toasts(), ["Added 'A' to 'FAVORITES'"]);
    // once (by the favorites' add), not again after the collections
    assert_eq!(source_told(&env.take_log()), 1);

    // no double press
    assert!(toggle_game_in_collection_named(&a, "favorites"));
    window::flush_deferred();
    assert_eq!(md(&a, "favorite"), "false");
    assert!(names(&favorites).is_empty());
    assert_eq!(toasts(), ["Removed 'A' from 'FAVORITES'"]);
    // removed: told after the collections
    assert_eq!(source_told(&env.take_log()), 1);
    assert_eq!(get_editing_collection(), "mine");
    assert!(names(&custom("mine").system).is_empty());
    assert!(toasts().is_empty());

    // not a game, or an unknown collection: nothing
    assert!(!toggle_game_in_collection_named(
        nes.get_root_folder(),
        "favorites"
    ));
    assert!(!toggle_game_in_collection_named(&a, "nosuch"));
    exit_edit_mode(true);
}

#[test]
fn named_toggle_of_a_custom_collection_without_views() {
    let env = setup();
    let nes = env.system("nes", &["A.nes", "B.nes"]);
    let nes_dir = format!("{}/nes", env.roms);
    env.collection_file("custom-mine.cfg", &format!("{nes_dir}/B.nes\n"));
    settings::set_string("CollectionSystemsCustom", "mine");
    load_collection_systems(false);
    let mine = custom("mine").system;
    assert_eq!(names(&mine), ["B"]);
    VIEWS_MADE.with(|v| v.set(false));
    env.take_log();
    toasts();

    let a = game(&nes, "A.nes");
    assert!(toggle_game_in_collection_named(&a, "mine"));
    window::flush_deferred();
    assert_eq!(names(&mine), ["A", "B"]);
    // saved at once
    let saved = || fs::read_to_string(format!("{}/custom-mine.cfg", get_collections_folder()));
    assert_eq!(
        saved().unwrap(),
        format!("{nes_dir}/A.nes\n{nes_dir}/B.nes\n")
    );
    assert_eq!(toasts(), ["Added 'A' to 'MINE'"]);

    // removed without a view: the entry is deleted
    let b = game(&nes, "B.nes");
    assert!(toggle_game_in_collection_named(&b, "mine"));
    window::flush_deferred();
    assert_eq!(names(&mine), ["A"]);
    assert_eq!(saved().unwrap(), format!("{nes_dir}/A.nes\n"));
    assert_eq!(toasts(), ["Removed 'B' from 'MINE'"]);
    // no view made or asked to remove
    assert!(
        !env.take_log().iter().any(|l| l.starts_with("view ")),
        "a view was used"
    );
    VIEWS_MADE.with(|v| v.set(true));
}

#[test]
fn init_declares_the_collections_and_creates_the_folder() {
    let env = setup();
    assert!(file_system_util::is_directory(&format!(
        "{}/.emulationstation/collections",
        env.home
    )));
    assert_eq!(
        get_collections_folder(),
        format!("{}/.emulationstation/collections", env.home)
    );
    assert_eq!(
        get_custom_collection_config_path("my games"),
        format!(
            "{}/.emulationstation/collections/custom-my games.cfg",
            env.home
        )
    );
    // (in the order of the names)
    assert_eq!(
        get_collection_theme_folders(false),
        [
            "auto-at2players",
            "auto-at4players",
            "auto-allgames",
            "arcade",
            "auto-favorites",
            "auto-lightgun",
            "auto-neverplayed",
            "auto-random",
            "auto-lastplayed",
            "auto-retroachievements",
            "auto-spinner",
            "auto-trackball",
            "auto-verticalarcade",
            "auto-wheel",
        ]
    );
    // only ES's automatic collections have a system before being enabled
    load_collection_systems(false);
    assert_eq!(
        with(|s| s
            .auto_collection_systems_data
            .keys()
            .cloned()
            .collect::<Vec<_>>()),
        ["all", "favorites", "random", "recent"]
    );
    assert_eq!(get_collection_theme_folders(true), ["custom-collections"]);
    assert!(!is_editing());
    assert_eq!(get_editing_collection(), "Favorites");
}

#[test]
fn auto_collections_content_and_order() {
    let env = setup();
    let nes = env.system("nes", &["Zelda.nes", "Mario.nes", "kodi.nes"]);
    let snes = env.system("snes", &["Contra.nes", "Metroid.nes"]);
    let rp = env.system("retropie", &["Setup.nes"]);
    set_md(&game(&nes, "Zelda.nes"), "favorite", "true");
    set_md(&game(&nes, "kodi.nes"), "favorite", "true");
    set_md(&game(&rp, "Setup.nes"), "favorite", "true");
    set_md(&game(&nes, "Mario.nes"), "playcount", "3");
    set_md(&game(&nes, "Mario.nes"), "lastplayed", "20200101T000000");
    set_md(&game(&snes, "Metroid.nes"), "playcount", "12");
    set_md(&game(&snes, "Metroid.nes"), "lastplayed", "20210101T000000");
    set_md(&game(&nes, "kodi.nes"), "playcount", "1");
    settings::set_string("CollectionSystemsAuto", "recent,all,favorites");

    load_collection_systems(false);

    assert_eq!(
        system_names(),
        ["nes", "snes", "retropie", "all", "favorites", "recent"]
    );
    // "kodi" and the games of non-game systems are not in auto collections
    assert_eq!(
        names(&auto("all").system),
        ["Contra", "Mario", "Metroid", "Zelda"]
    );
    // ... except favorites
    assert_eq!(names(&auto("favorites").system), ["kodi", "Zelda"]);
    // last played, descending
    assert_eq!(names(&auto("recent").system), ["Metroid", "Mario"]);
    assert_eq!(
        auto("recent")
            .system
            .get_root_folder()
            .get_sort_description(),
        "last played, descending"
    );
    // random is not enabled: never populated
    assert!(!auto(RANDOM_COLL_ID).is_enabled);
    assert!(!auto(RANDOM_COLL_ID).is_populated);
    assert!(auto("all").is_enabled && auto("all").is_populated);
    let random = get_random_collection().unwrap();
    assert!(Rc::ptr_eq(&random, &auto(RANDOM_COLL_ID).system));
    assert!(random.get_root_folder().get_children().is_empty());
    // entries point to their source and belong to the collection
    let entry = auto("all").system.get_root_folder().get_children()[0].clone();
    assert!(Rc::ptr_eq(
        &entry.get_source_file_data(),
        &game(&snes, "Contra.nes")
    ));
    assert_eq!(entry.get_key(), game(&snes, "Contra.nes").get_path());
    // the collection systems
    let all = auto("all").system;
    assert!(all.is_collection());
    assert_eq!(all.get_full_name(), "all games");
    assert_eq!(all.get_theme_folder(), "auto-allgames");
    assert_eq!(
        all.get_system_env_data().platform_ids,
        [PlatformId::PlatformIgnore]
    );
    // the bundle is empty, not displayed
    assert_eq!(
        get_custom_collections_bundle().unwrap().get_name(),
        "collections"
    );
    // views are created for collections
    let log = env.take_log();
    assert!(log.contains(&"vc: remove view collections".to_owned()));
}

#[test]
fn nothing_is_displayed_without_enabled_collections_or_when_async() {
    let env = setup();
    env.system("nes", &["A.nes"]);
    load_collection_systems(false);
    assert_eq!(system_names(), ["nes"]);
    assert!(!auto("all").is_populated);

    INSTANCE.with(|i| *i.borrow_mut() = None);
    init();
    settings::set_string("CollectionSystemsAuto", "all");
    load_collection_systems(true);
    // enabled, but not added until updateSystemsList
    assert!(auto("all").is_enabled);
    assert_eq!(system_names(), ["nes"]);
    update_systems_list();
    assert_eq!(system_names(), ["nes", "all"]);
}

#[test]
fn last_played_is_trimmed_to_fifty_games() {
    let env = setup();
    let files: Vec<String> = (0..52).map(|i| format!("G{i:02}.nes")).collect();
    let refs: Vec<&str> = files.iter().map(String::as_str).collect();
    let nes = env.system("nes", &refs);
    for (i, f) in files.iter().enumerate() {
        let g = game(&nes, f);
        set_md(&g, "playcount", "1");
        set_md(&g, "lastplayed", &format!("20{i:02}0101T000000"));
    }
    settings::set_string("CollectionSystemsAuto", "recent");
    load_collection_systems(false);

    let recent = auto("recent").system;
    let n = names(&recent);
    assert_eq!(n.len(), LAST_PLAYED_MAX as usize);
    assert_eq!(n[0], "G51");
    assert_eq!(n[49], "G02");
    let log = env.take_log();
    assert!(log.contains(&"view recent: remove G00".to_owned()));
    assert!(log.contains(&"view recent: remove G01".to_owned()));

    // launching G00 again: added on top, the oldest one goes
    let g00 = game(&nes, "G00.nes");
    set_md(&g00, "playcount", "2");
    set_md(&g00, "lastplayed", "20990101T000000");
    refresh_collection_systems(&g00);
    let n = names(&recent);
    assert_eq!(n.len(), LAST_PLAYED_MAX as usize);
    assert_eq!(n[0], "G00");
    assert_eq!(n[49], "G03");
    let log = env.take_log();
    assert!(log.contains(&"view recent: remove G02".to_owned()));
    assert!(log.contains(&"vc: FileRemoved recent".to_owned()));
    assert!(log.contains(&format!(
        "view recent: viewport top {REFRESH_LIST_CURSOR_POS}"
    )));
}

#[test]
fn favorites_follow_metadata_changes() {
    let env = setup();
    let nes = env.system("nes", &["A.nes", "B.nes"]);
    let rp = env.system("retropie", &["Setup.nes"]);
    settings::set_string("CollectionSystemsAuto", "favorites");
    load_collection_systems(false);
    let favorites = auto("favorites").system;
    assert!(names(&favorites).is_empty());
    env.take_log();

    let a = game(&nes, "A.nes");
    set_md(&a, "favorite", "true");
    refresh_collection_systems(&a);
    assert_eq!(names(&favorites), ["A"]);
    assert_eq!(
        env.take_log(),
        [
            "vc: FileMetadataChanged A",
            "view favorites: FileMetadataChanged A",
            "vc: FileSorted favorites",
        ]
    );

    // metadata refreshed on the entry
    set_md(&a, "rating", "0.8");
    refresh_collection_systems(&a);
    let entry = favorites.get_root_folder().get_children()[0].clone();
    assert_eq!(md(&entry, "rating"), "0.8");

    // no longer a favorite: removed through the view
    set_md(&a, "favorite", "false");
    refresh_collection_systems(&a);
    assert!(names(&favorites).is_empty());
    let log = env.take_log();
    assert!(log.contains(&"view favorites: remove A".to_owned()));

    // files of non-game systems are ignored
    let setup_game = game(&rp, "Setup.nes");
    set_md(&setup_game, "favorite", "true");
    refresh_collection_systems(&setup_game);
    assert!(names(&favorites).is_empty());
    assert!(env.take_log().is_empty());
}

#[test]
fn custom_collections_round_trip() {
    let env = setup();
    let nes = env.system("nes", &["A.nes", "B.nes"]);
    let snes = env.system("snes", &["C.nes"]);
    let nes_dir = format!("{}/nes", env.roms);
    let snes_dir = format!("{}/snes", env.roms);
    env.collection_file(
        "custom-mine.cfg",
        &format!("{nes_dir}/B.nes\n{nes_dir}/Missing.nes\n{snes_dir}/C.nes\n"),
    );
    env.collection_file("custom-.cfg", "");
    env.collection_file("notes.txt", "");
    settings::set_string("CollectionSystemsCustom", "mine");

    load_collection_systems(false);
    assert_eq!(
        get_custom_collection_systems().keys().collect::<Vec<_>>(),
        ["mine"]
    );
    let mine = custom("mine");
    assert!(mine.is_enabled && mine.is_populated && !mine.needs_save);
    assert_eq!(mine.system.get_full_name(), "mine");
    assert_eq!(mine.system.get_theme_folder(), "mine");
    assert_eq!(names(&mine.system), ["B", "C"]);
    // no theme folder for it: bundled in "collections"
    let bundle = get_custom_collections_bundle().unwrap();
    assert_eq!(system_names(), ["nes", "snes", "collections"]);
    assert!(Rc::ptr_eq(&get_system_to_view(&mine.system), &bundle));
    assert!(Rc::ptr_eq(&get_system_to_view(&nes), &nes));
    assert!(Rc::ptr_eq(&get_system_to_view(&bundle), &bundle));
    assert_eq!(bundle.get_root_folder().get_children().len(), 1);
    // the folder metadata describes the content
    assert_eq!(
        md(mine.system.get_root_folder(), "desc"),
        "This collection contains 2 games, including 'B', 'C'"
    );

    set_edit_mode("mine", false);
    assert!(is_editing());
    assert_eq!(get_editing_collection(), "mine");
    // Batocera's notifications (toasts), with ES's texts and durations
    assert_eq!(
        timed_toasts(),
        [(
            "Editing the 'MINE' Collection. Add/remove games with Y.".to_owned(),
            8000
        )]
    );

    assert!(toggle_at(&game(&nes, "A.nes"), 10_000));
    assert_eq!(names(&mine.system), ["A", "B", "C"]);
    assert_eq!(timed_toasts(), [("Added 'A' to 'MINE'".to_owned(), 4000)]);
    assert!(custom("mine").needs_save);
    let log = env.take_log();
    assert!(log.contains(&"vc: FileSorted collections".to_owned()));

    assert!(toggle_at(&game(&nes, "B.nes"), 20_000));
    assert_eq!(names(&mine.system), ["A", "C"]);
    assert_eq!(toasts(), ["Removed 'B' from 'MINE'"]);
    let log = env.take_log();
    assert!(log.contains(&"view collections: remove B".to_owned()));

    exit_edit_mode(false);
    assert!(!is_editing());
    assert_eq!(get_editing_collection(), "Favorites");
    assert_eq!(
        timed_toasts(),
        [("Finished editing the 'MINE' Collection.".to_owned(), 4000)]
    );
    assert_eq!(
        fs::read_to_string(get_custom_collection_config_path("mine")).unwrap(),
        format!("{nes_dir}/A.nes\n{snes_dir}/C.nes\n")
    );

    // a new collection that needs saving is written even when empty
    let new_one = add_new_custom_collection("new one", true);
    assert!(save_custom_collection(&new_one));
    assert_eq!(
        fs::read_to_string(get_custom_collection_config_path("new one")).unwrap(),
        ""
    );
    // ... one that does not is not
    let other = add_new_custom_collection("other", false);
    assert!(save_custom_collection(&other));
    assert!(!std::path::Path::new(&get_custom_collection_config_path("other")).exists());
    // not a custom collection
    assert!(!save_custom_collection(&snes));

    // quiet edit mode: no toast; a non-existing collection is refused
    set_edit_mode("nope", false);
    assert!(!is_editing());
    set_edit_mode("mine", true);
    exit_edit_mode(true);
    assert!(toasts().is_empty());
}

#[test]
fn crlf_custom_collections_keep_their_games() {
    let env = setup();
    let _nes = env.system("nes", &["A.nes", "B.nes"]);
    let dir = format!("{}/nes", env.roms);
    env.collection_file(
        "custom-mine.cfg",
        &format!("{dir}/B.nes\r\n{dir}/A.nes\r\n"),
    );
    settings::set_string("CollectionSystemsCustom", "mine");
    load_collection_systems(false);
    // ES bug fixed: ES finds no game (the keys end with \r) and the next
    // save empties the file
    assert_eq!(names(&custom("mine").system), ["A", "B"]);
}

#[test]
fn removing_a_custom_collection_entry_unindexes_it_once() {
    let env = setup();
    let nes = env.system("nes", &["A.nes", "B.nes"]);
    for g in ["A.nes", "B.nes"] {
        game(&nes, g)
            .metadata
            .borrow_mut()
            .set("developer", "Konami");
    }
    let dir = format!("{}/nes", env.roms);
    env.collection_file("custom-mine.cfg", &format!("{dir}/A.nes\n{dir}/B.nes\n"));
    settings::set_string("CollectionSystemsCustom", "mine");
    load_collection_systems(false);
    let developers = || {
        custom("mine")
            .system
            .get_index()
            .borrow_mut()
            .counted()
            .all_index_keys(FilterIndexType::PubdevFilter)
            .clone()
    };
    assert_eq!(developers()["KONAMI"], 2);
    set_edit_mode("mine", true);
    assert!(toggle_at(&game(&nes, "A.nes"), 10_000));
    assert_eq!(names(&custom("mine").system), ["B"]);
    // ES bug fixed: ES removes A twice, and B's developer disappears
    assert_eq!(developers()["KONAMI"], 1);
}

#[test]
fn bundle_index_is_rebuilt_when_the_collections_change() {
    let env = setup();
    let nes = env.system("nes", &["A.nes"]);
    game(&nes, "A.nes")
        .metadata
        .borrow_mut()
        .set("developer", "Konami");
    let dir = format!("{}/nes", env.roms);
    env.collection_file("custom-mine.cfg", &format!("{dir}/A.nes\n"));
    settings::set_string("CollectionSystemsCustom", "mine");
    load_collection_systems(false);
    let developers = || {
        get_custom_collections_bundle()
            .unwrap()
            .get_index()
            .borrow_mut()
            .counted()
            .all_index_keys(FilterIndexType::PubdevFilter)
            .clone()
    };
    assert_eq!(developers()["KONAMI"], 1);
    update_systems_list();
    // ES bug fixed: resetIndex() cleared nothing, the bundle counted the
    // collection again at each update
    assert_eq!(developers()["KONAMI"], 1);
    settings::set_string("CollectionSystemsCustom", "");
    load_enabled_list_from_settings();
    update_systems_list();
    assert!(developers().is_empty());
}

#[test]
fn custom_collection_with_a_theme_folder_or_unbundled_gets_its_own_system() {
    let env = setup();
    env.system("nes", &["A.nes"]);
    env.collection_file("custom-mine.cfg", "");
    env.collection_file("custom-themed.cfg", "");
    env.theme("set/themed");
    settings::set_string("ThemeSet", "set");
    settings::set_string("CollectionSystemsCustom", "themed,mine");
    load_collection_systems(false);
    assert_eq!(system_names(), ["nes", "themed", "collections"]);

    settings::set_bool("UseCustomCollectionsSystem", false);
    update_systems_list();
    assert_eq!(system_names(), ["nes", "mine", "themed"]);
    let mine = custom("mine").system;
    assert!(Rc::ptr_eq(&get_system_to_view(&mine), &mine));
    assert!(
        get_custom_collections_bundle()
            .unwrap()
            .get_root_folder()
            .get_children()
            .is_empty()
    );

    // disabling the edited collection exits edit mode
    set_edit_mode("mine", true);
    settings::set_string("CollectionSystemsCustom", "themed");
    load_enabled_list_from_settings();
    update_systems_list();
    assert!(!is_editing());
    assert_eq!(toasts(), ["Finished editing the 'MINE' Collection."]);
}

#[test]
fn favorites_double_press_timing() {
    let env = setup();
    let nes = env.system("nes", &["A.nes", "B.nes"]);
    settings::set_string("CollectionSystemsAuto", "favorites");
    settings::set_bool("DoublePressRemovesFromFavs", true);
    load_collection_systems(false);
    let favorites = auto("favorites").system;
    let a = game(&nes, "A.nes");
    let b = game(&nes, "B.nes");
    nes.get_index().borrow_mut().remove_from_index(&a);
    set_md(&a, "favorite", "true");
    nes.get_index().borrow_mut().add_to_index(&a);
    refresh_collection_systems(&a);
    toasts();

    // first press: only a warning
    let favorite_keys = || {
        nes.get_index()
            .borrow_mut()
            .counted()
            .all_index_keys(FilterIndexType::FavoritesFilter)
            .clone()
    };
    assert!(toggle_at(&a, 100_000));
    assert_eq!(md(&a, "favorite"), "true");
    assert_eq!(
        timed_toasts(),
        [("Press again to remove from 'FAVORITES'".to_owned(), 1500)]
    );
    // ES bug fixed: the game stays in its system's filter index
    assert_eq!(favorite_keys().values().sum::<i32>(), 2);
    // second press within 1.5 s: removed
    assert!(toggle_at(&a, 100_500));
    assert_eq!(md(&a, "favorite"), "false");
    assert!(names(&favorites).is_empty());
    assert_eq!(toasts(), ["Removed 'A' from 'FAVORITES'"]);
    // adding needs one press
    assert!(toggle_at(&a, 101_000));
    assert_eq!(md(&a, "favorite"), "true");
    assert_eq!(names(&favorites), ["A"]);
    assert_eq!(toasts(), ["Added 'A' to 'FAVORITES'"]);
    // the window counts from the first press, not the last one
    assert!(toggle_at(&a, 101_400));
    assert_eq!(md(&a, "favorite"), "false");
    // too late: a new first press
    set_md(&b, "favorite", "true");
    assert!(toggle_at(&b, 110_000));
    assert_eq!(md(&b, "favorite"), "true");
    assert_eq!(
        toasts(),
        [
            "Removed 'A' from 'FAVORITES'",
            "Press again to remove from 'FAVORITES'"
        ]
    );
    assert!(toggle_at(&b, 111_499));
    assert_eq!(md(&b, "favorite"), "false");

    // without DoublePressRemovesFromFavs one press removes
    settings::set_bool("DoublePressRemovesFromFavs", false);
    set_md(&b, "favorite", "true");
    assert!(toggle_at(&b, 200_000));
    assert_eq!(md(&b, "favorite"), "false");

    // only games are toggled
    assert!(!toggle_at(nes.get_root_folder(), 300_000));
    assert!(toasts().iter().all(|p| !p.contains("nes")));
}

#[test]
fn toggling_from_a_collection_entry_edits_the_source() {
    let env = setup();
    let nes = env.system("nes", &["Mario (USA).nes"]);
    settings::set_string("CollectionSystemsAuto", "all,favorites");
    settings::set_bool("CollectionShowSystemInfo", true);
    load_collection_systems(false);
    let entry = auto("all").system.get_root_folder().get_children()[0].clone();
    assert!(toggle_at(&entry, 1_000));
    assert_eq!(md(&game(&nes, "Mario (USA).nes"), "favorite"), "true");
    assert_eq!(names(&auto("favorites").system), ["Mario [NES]"]);
    // the popup removes the parenthesis and brackets of the name
    assert_eq!(toasts(), ["Added 'Mario' to 'FAVORITES'"]);
}

#[test]
fn random_collection_is_drawn_with_the_urng() {
    let env = setup();
    let nes_games: Vec<String> = (0..6).map(|i| format!("N{i}.nes")).collect();
    let snes_games: Vec<String> = (0..6).map(|i| format!("S{i}.nes")).collect();
    let nes = env.system(
        "nes",
        &nes_games.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    let snes = env.system(
        "snes",
        &snes_games.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    let mut per_system = BTreeMap::new();
    per_system.insert("snes full".to_owned(), 3);
    settings::set_map("RandomCollectionSystems", &per_system);
    settings::set_string("CollectionSystemsAuto", RANDOM_COLL_ID);

    with_urng(|r| *r = StdRng::seed_from_u64(7));
    load_collection_systems(false);
    let random = get_random_collection().unwrap();
    let first = names(&random);
    assert_eq!(first.len(), 4);
    assert_eq!(first.iter().filter(|n| n.starts_with('N')).count(), 1);
    assert_eq!(first.iter().filter(|n| n.starts_with('S')).count(), 3);
    // ES bug fixed: the other collections are populated in the map (ES
    // populates copies)
    assert!(auto("all").is_populated);
    assert_eq!(
        auto("all").system.get_root_folder().get_children().len(),
        12
    );

    // same seed, same draw
    nes.set_shuffled_cache_dirty();
    snes.set_shuffled_cache_dirty();
    with_urng(|r| *r = StdRng::seed_from_u64(7));
    recreate_collection(&random);
    assert_eq!(names(&random), first);
    let log = env.take_log();
    assert!(log.contains(&"vc: FileSorted random".to_owned()));
    assert!(
        log.iter()
            .any(|l| l.starts_with("view random: cursor ") && l.ends_with(" true"))
    );

    // at most RANDOM_SYSTEM_MAX per system, at least 0
    per_system.insert("nes full".to_owned(), 9);
    per_system.insert("snes full".to_owned(), -2);
    settings::set_map("RandomCollectionSystems", &per_system);
    recreate_collection(&random);
    let n = names(&random);
    assert_eq!(n.len(), RANDOM_SYSTEM_MAX as usize);
    assert!(n.iter().all(|n| n.starts_with('N')));

    // RandomCollectionMaxGames trims (shuffled)
    settings::set_int("RandomCollectionMaxGames", 2);
    recreate_collection(&random);
    assert_eq!(names(&random).len(), 2);
}

#[test]
fn random_collection_skips_the_exclusion_collection() {
    let env = setup();
    let nes = env.system("nes", &["N0.nes", "N1.nes", "N2.nes"]);
    let dir = format!("{}/nes", env.roms);
    env.collection_file("custom-excl.cfg", &format!("{dir}/N0.nes\n{dir}/N2.nes\n"));
    let mut per_system = BTreeMap::new();
    per_system.insert("nes full".to_owned(), 3);
    settings::set_map("RandomCollectionSystems", &per_system);
    settings::set_string("RandomCollectionExclusionCollection", "excl");
    settings::set_string("CollectionSystemsAuto", RANDOM_COLL_ID);
    load_collection_systems(false);

    // the exclusion collection was populated in the map
    assert!(custom("excl").is_populated);
    // only N1 is left; the draws then give up after 10 clashes
    assert_eq!(names(&get_random_collection().unwrap()), ["N1"]);
    assert!(Rc::ptr_eq(
        &get_random_collection()
            .unwrap()
            .get_root_folder()
            .get_children()[0]
            .get_source_file_data(),
        &game(&nes, "N1.nes")
    ));
}

#[test]
fn theme_compatibility_and_unused_theme_folders() {
    let env = setup();
    for folder in [
        "auto-allgames",
        "auto-lastplayed",
        "auto-favorites",
        "auto-random",
        "nes",
        "snes",
        "unused",
    ] {
        env.theme(&format!("mytheme/{folder}"));
    }
    fs::create_dir_all(format!(
        "{}/.emulationstation/themes/mytheme/empty",
        env.home
    ))
    .unwrap();
    env.theme("other");
    fs::write(
        format!("{}/.emulationstation/es_systems.cfg", env.home),
        "<systemList><system><name>nes</name><theme>nes</theme></system>\
         <system><name>snes</name></system></systemList>",
    )
    .unwrap();
    settings::set_string("ThemeSet", "mytheme");

    assert!(is_theme_generic_collection_compatible(false));
    assert!(!is_theme_generic_collection_compatible(true));
    assert!(!is_theme_custom_collection_compatible(&["mine".to_owned()]));
    assert!(is_theme_custom_collection_compatible(&["nes".to_owned()]));
    assert!(is_theme_custom_collection_compatible(&[]));
    // a <theme>-less system is not "in use": its folder counts as unused
    assert_eq!(get_unused_systems_from_theme(), ["snes", "unused"]);

    // a theme set with a default theme.xml accepts any custom collection
    settings::set_string("ThemeSet", "other");
    assert!(is_theme_custom_collection_compatible(&["mine".to_owned()]));

    // a missing theme set falls back to the first one
    settings::set_string("ThemeSet", "nope");
    assert_eq!(get_unused_systems_from_theme(), ["snes", "unused"]);
    assert_eq!(settings::get_string("ThemeSet"), "mytheme");
}

#[test]
fn updating_a_custom_collection_pollutes_the_declarations() {
    let env = setup();
    for folder in [
        "auto-allgames",
        "auto-lastplayed",
        "auto-favorites",
        "auto-random",
    ] {
        env.theme(&format!("mytheme/{folder}"));
    }
    settings::set_string("ThemeSet", "mytheme");
    let nes = env.system("nes", &["A.nes"]);
    let dir = format!("{}/nes", env.roms);
    env.collection_file("custom-mine.cfg", &format!("{dir}/A.nes\n"));
    settings::set_string("CollectionSystemsCustom", "mine");
    load_collection_systems(false);
    assert!(is_theme_generic_collection_compatible(false));

    // ES quirk: mCollectionSystemDeclsIndex["mine"] adds an auto
    // declaration with an empty theme folder
    refresh_collection_systems(&game(&nes, "A.nes"));
    assert!(!is_theme_generic_collection_compatible(false));
    assert_eq!(get_valid_new_collection_name("mine", 0), "mine (1)");
}

#[test]
fn valid_new_collection_names() {
    let env = setup();
    fs::write(
        format!("{}/.emulationstation/es_systems.cfg", env.home),
        "<systemList><system><name>nes</name><theme>nes</theme></system></systemList>",
    )
    .unwrap();
    env.collection_file("custom-mine.cfg", "");
    env.collection_file("custom-mine (1).cfg", "");
    env.system("nes", &["A.nes"]);
    load_collection_systems(false);

    assert_eq!(
        get_valid_new_collection_name("My Collection!", 0),
        "My Collection"
    );
    assert_eq!(get_valid_new_collection_name("Jeux vidéo", 0), "Jeux vido");
    assert_eq!(get_valid_new_collection_name("élan", 0), "lan");
    assert_eq!(get_valid_new_collection_name("ééé", 0), "New Collection");
    assert_eq!(get_valid_new_collection_name("nes", 0), "nes (1)");
    assert_eq!(
        get_valid_new_collection_name("auto-allgames", 0),
        "auto-allgames (1)"
    );
    assert_eq!(get_valid_new_collection_name("mine", 0), "mine (2)");
    // reserved names
    assert_eq!(get_valid_new_collection_name("all", 0), "all (1)");
    assert_eq!(
        get_valid_new_collection_name("collections", 0),
        "collections (1)"
    );
}

#[test]
fn system_sort_and_sort_all_systems() {
    let env = setup();
    let snes = env.system("snes", &["A.nes"]);
    env.system("retropie", &["Setup.nes"]);
    let amiga = env.system("Amiga", &["A.nes"]);
    env.system("nes", &["A.nes"]);
    assert!(system_sort(&amiga, &snes));
    assert!(!system_sort(&snes, &amiga));
    assert!(!system_sort(&snes, &snes));

    env.collection_file("custom-mine.cfg", "");
    settings::set_bool("SortAllSystems", true);
    settings::set_bool("UseCustomCollectionsSystem", false);
    settings::set_string("CollectionSystemsCustom", "mine");
    settings::set_string("CollectionSystemsAuto", "all");
    load_collection_systems(false);
    assert_eq!(
        system_names(),
        ["Amiga", "mine", "nes", "snes", "retropie", "all"]
    );
}

#[test]
fn batocera_installation_order_without_sort_systems() {
    // Batocera's updateSystemsList with `SortSystems` empty: no sort (it
    // has no `SortAllSystems`), the custom collections after the systems
    // in name order, the automatic ones, then the bundle
    let env = setup();
    crate::core::installation::set_batocera_for_test(true);
    fs::create_dir_all(get_collections_folder()).unwrap();
    env.system("snes", &["A.nes"]);
    env.system("Amiga", &["A.nes"]);
    env.system("x68000", &["A.nes"]);
    env.collection_file("custom-zelda.cfg", "");
    env.collection_file("custom-tmnt.cfg", "");
    env.collection_file("custom-bundled.cfg", "");
    // ES's switch, on by default: not Batocera's
    settings::set_bool("SortAllSystems", true);
    settings::set_bool("UseCustomCollectionsSystem", false);
    settings::set_string("CollectionSystemsCustom", "zelda,tmnt");
    settings::set_string("CollectionSystemsAuto", "favorites,all");
    settings::set_string("SortSystems", "");
    load_collection_systems(false);
    assert_eq!(
        system_names(),
        [
            "snes",
            "Amiga",
            "x68000",
            "tmnt",
            "zelda",
            "all",
            "favorites"
        ]
    );

    // elsewhere ES's order and `SortAllSystems`
    crate::core::installation::set_batocera_for_test(false);
    update_systems_list();
    assert_eq!(
        system_names(),
        [
            "Amiga",
            "snes",
            "tmnt",
            "x68000",
            "zelda",
            "all",
            "favorites"
        ]
    );
}

#[test]
fn collection_folder_metadata() {
    let env = setup();
    let nes = env.system("nes", &["A.nes", "B.nes", "C.nes", "D.nes", "E.nes"]);
    load_collection_systems(false);
    let sys = add_new_custom_collection("meta", false);
    let root = sys.get_root_folder().clone();

    update_collection_folder_metadata(&sys);
    assert_eq!(md(&root, "desc"), "This collection is empty.");
    assert_eq!(md(&root, "rating"), "0");
    assert_eq!(md(&root, "players"), "1");
    assert_eq!(md(&root, "releasedate"), "N/A");
    assert_eq!(md(&root, "developer"), "None");
    assert_eq!(md(&root, "genre"), "None");
    assert_eq!(md(&root, "image"), "");

    let add = |file: &str| {
        let g = game(&nes, file);
        let entry = FileData::new_collection(&g, &sys);
        root.add_child(&entry);
    };
    let a = game(&nes, "A.nes");
    set_md(&a, "rating", "0.6");
    set_md(&a, "players", "2");
    set_md(&a, "releasedate", "19900101T000000");
    set_md(&a, "developer", "Nintendo");
    set_md(&a, "genre", "Platform");
    set_md(&a, "image", "/img/a.png");
    add("A.nes");
    update_collection_folder_metadata(&sys);
    assert_eq!(
        md(&root, "desc"),
        "This collection contains 1 game, including 'A'"
    );
    assert_eq!(md(&root, "rating"), "0.6");
    assert_eq!(md(&root, "players"), "2");
    assert_eq!(md(&root, "releasedate"), "19900101T000000");
    assert_eq!(md(&root, "developer"), "Nintendo");
    assert_eq!(md(&root, "genre"), "Platform");
    assert_eq!(md(&root, "image"), "/img/a.png");
    assert_eq!(md(&root, "thumbnail"), "/img/a.png");

    let b = game(&nes, "B.nes");
    set_md(&b, "rating", "0.4");
    // compared as strings: "10" < "2"
    set_md(&b, "players", "10");
    set_md(&b, "releasedate", "19850101T000000");
    set_md(&b, "developer", "Nintendo");
    set_md(&b, "genre", "Shooter");
    add("B.nes");
    update_collection_folder_metadata(&sys);
    assert_eq!(
        md(&root, "desc"),
        "This collection contains 2 games, including 'A', 'B'"
    );
    assert_eq!(md(&root, "rating"), "0.6");
    assert_eq!(md(&root, "players"), "2");
    assert_eq!(md(&root, "releasedate"), "19850101T000000");
    assert_eq!(md(&root, "developer"), "Nintendo");
    assert_eq!(md(&root, "genre"), "Various");

    add("C.nes");
    add("D.nes");
    update_collection_folder_metadata(&sys);
    assert_eq!(
        md(&root, "desc"),
        "This collection contains 4 games, including 'A', 'B', 'C' among other titles."
    );
    // C has the default developer "unknown"
    assert_eq!(md(&root, "developer"), "Various");
    add("E.nes");
    update_collection_folder_metadata(&sys);
    assert_eq!(
        md(&root, "desc"),
        "This collection contains 5 games, including 'A', 'B', 'C' among other titles."
    );
}

#[test]
fn deleting_a_game_removes_it_from_the_collections() {
    let env = setup();
    let nes = env.system("nes", &["A.nes", "B.nes"]);
    let dir = format!("{}/nes", env.roms);
    env.collection_file("custom-mine.cfg", &format!("{dir}/A.nes\n{dir}/B.nes\n"));
    settings::set_string("CollectionSystemsCustom", "mine");
    settings::set_string("CollectionSystemsAuto", "all");
    load_collection_systems(false);
    env.take_log();

    delete_collection_files(&game(&nes, "A.nes"));
    assert_eq!(names(&auto("all").system), ["B"]);
    assert_eq!(names(&custom("mine").system), ["B"]);
    let log = env.take_log();
    assert!(log.contains(&"view all: remove A".to_owned()));
    // bundled: removed through the bundle's view
    assert!(log.contains(&"view collections: remove A".to_owned()));
    // ES bug fixed: needsSave is set on the collection (ES: on a copy),
    // so the file loses the deleted game when saved
    assert!(custom("mine").needs_save);
    deinit();
    assert_eq!(
        fs::read_to_string(get_custom_collection_config_path("mine")).unwrap(),
        format!("{dir}/B.nes\n")
    );
}

/// MiSTer: a disc archive unpacked in place (`mister::unpack`): the
/// unpacked game takes the archive's place in every collection, loaded or
/// not.
#[test]
fn an_unpacked_game_takes_the_place_of_its_archive() {
    let env = setup();
    let nes = env.system_with("nes", "nes full", &["A.zip", "B.nes"], Vec::new());
    let dir = format!("{}/nes", env.roms);
    env.collection_file("custom-mine.cfg", &format!("{dir}/A.zip\n{dir}/B.nes\n"));
    env.collection_file(
        "custom-later.cfg",
        &format!("# mine\n{dir}/B.nes\n{dir}/A.zip\n"),
    );
    settings::set_string("CollectionSystemsCustom", "mine");
    settings::set_string("CollectionSystemsAuto", "all,favorites");
    let old = game(&nes, "A.zip");
    set_md(&old, "favorite", "true");
    load_collection_systems(false);
    assert!(!custom("later").is_populated);
    env.take_log();

    fs::create_dir(format!("{dir}/A")).unwrap();
    fs::write(format!("{dir}/A/A.nes"), "").unwrap();
    let new =
        crate::app::gamelist::find_or_create_file(&nes, &format!("{dir}/A/A.nes"), FileType::Game)
            .unwrap();
    *new.metadata.borrow_mut() = old.metadata.borrow().clone();
    replace_game(&old, &new);

    let keys = |c: &CollectionSystemData| {
        let mut k: Vec<String> = c
            .system
            .get_root_folder()
            .get_children()
            .iter()
            .map(|g| g.get_key())
            .collect();
        k.sort();
        k
    };
    let unpacked = format!("{dir}/A/A.nes");
    let b = format!("{dir}/B.nes");
    assert_eq!(keys(&auto("all")), [unpacked.clone(), b.clone()]);
    assert_eq!(keys(&auto("favorites")), std::slice::from_ref(&unpacked));
    assert_eq!(keys(&custom("mine")), [unpacked.clone(), b.clone()]);
    // the loaded custom collection is saved at once, the other rewritten
    assert_eq!(
        fs::read_to_string(get_custom_collection_config_path("mine")).unwrap(),
        format!("{unpacked}\n{b}\n")
    );
    assert_eq!(
        fs::read_to_string(get_custom_collection_config_path("later")).unwrap(),
        format!("# mine\n{b}\n{unpacked}\n")
    );
    let log = env.take_log();
    assert!(
        log.iter().any(|l| l.starts_with("view all: remove")),
        "{log:?}"
    );
}

#[test]
fn deinit_saves_populated_custom_collections() {
    let env = setup();
    let nes = env.system("nes", &["A.nes"]);
    env.collection_file("custom-mine.cfg", "");
    settings::set_string("CollectionSystemsCustom", "mine");
    load_collection_systems(false);
    set_edit_mode("mine", true);
    toggle_at(&game(&nes, "A.nes"), 5_000);
    deinit();
    assert!(INSTANCE.with(|i| i.borrow().is_none()));
    assert_eq!(system_names(), ["nes"]);
    assert_eq!(
        fs::read_to_string(get_custom_collection_config_path("mine")).unwrap(),
        format!("{}/nes/A.nes\n", env.roms)
    );
    // deinit twice is harmless
    deinit();
}

#[test]
fn get_system_to_view_without_collections() {
    let env = setup();
    let nes = env.system("nes", &["A.nes"]);
    // no bundle yet
    assert!(Rc::ptr_eq(&get_system_to_view(&nes), &nes));
    INSTANCE.with(|i| *i.borrow_mut() = None);
    assert!(Rc::ptr_eq(&get_system_to_view(&nes), &nes));
}

#[test]
fn getlines_like_std_getline() {
    assert!(getlines(b"").is_empty());
    assert_eq!(getlines(b"a\nb"), ["a", "b"]);
    assert_eq!(getlines(b"a\n\nb\n"), ["a", "", "b"]);
    // ES bug fixed: one trailing \r is removed (CRLF files), nothing else
    assert_eq!(getlines(b"a\r\n"), ["a"]);
    assert_eq!(getlines(b"a\r\r\n b \r\nc\r"), ["a\r", " b ", "c"]);
    assert_eq!(getlines(b"\n"), [""]);
}

// ---- Batocera's collections (C1-C4, C6, C8, C9, C11) ----------------------

fn set_deps(f: impl FnOnce(&mut deps::TestDeps)) {
    deps::TEST.with(|t| f(&mut t.borrow_mut()));
}

fn genre_loads() -> u32 {
    deps::TEST.with(|t| t.borrow().genre_loads.get())
}

fn auto_entries() -> Vec<String> {
    with(|s| s.auto_collection_systems_data.keys().cloned().collect())
}

fn genre(id: i32, name_en: &str, localized_name: &str) -> deps::GenreInfo {
    deps::GenreInfo {
        id,
        name_en: name_en.to_owned(),
        localized_name: localized_name.to_owned(),
    }
}

fn sorted_names(sys: &SystemDataRef) -> Vec<String> {
    let mut n = names(sys);
    n.sort();
    n
}

#[test]
fn players_ranges_like_batocera() {
    assert_eq!(parse_players_range(""), (-1, -1));
    assert_eq!(parse_players_range("4"), (1, 4));
    assert_eq!(parse_players_range("1-4"), (1, 4));
    assert_eq!(parse_players_range("2+"), (2, 99999));
    assert_eq!(parse_players_range("3-"), (3, 0));
    assert_eq!(parse_players_range("-2"), (0, 2));
}

#[test]
fn batocera_automatic_collections_content() {
    let env = setup();
    let nes = env.system(
        "nes",
        &["Solo.nes", "Duo.nes", "Party.nes", "Range.nes", "Plus.nes"],
    );
    let arcade = env.system_with(
        "mame",
        "Arcade",
        &["tfight1.zip", "tshoot1.zip", "tgun1.zip", "trace1.zip"],
        vec![PlatformId::Arcade],
    );
    for (file, players) in [
        ("Solo.nes", "1"),
        ("Duo.nes", "2"),
        ("Party.nes", "4"),
        ("Range.nes", "3-4"),
        ("Plus.nes", "2+"),
    ] {
        set_md(&game(&nes, file), "players", players);
    }
    set_md(&game(&nes, "Duo.nes"), "playcount", "2");
    set_md(&game(&arcade, "tfight1.zip"), "playcount", "1");
    set_md(&game(&nes, "Party.nes"), "cheevosId", "123");
    set_md(&game(&arcade, "tshoot1.zip"), "cheevosId", "77");
    set_deps(|d| {
        d.game_flags
            .insert("tshoot1".into(), vec!["vertical", "spinner"]);
        d.game_flags
            .insert("tgun1".into(), vec!["lightgun", "trackball"]);
        d.game_flags.insert("trace1".into(), vec!["wheel"]);
        // a flag on a non-arcade game: not vertical
        d.game_flags.insert("Solo".into(), vec!["vertical"]);
        d.cheevos_unsupported.push("mame".into());
    });
    settings::set_string(
        "CollectionSystemsAuto",
        "2players,4players,neverplayed,arcade,vertical,lightgun,wheel,trackball,spinner,retroachievements",
    );

    load_collection_systems(false);

    // "4" is "up to 4": in both; "3-4" is not a 2 players game
    assert_eq!(names(&auto("2players").system), ["Duo", "Party", "Plus"]);
    assert_eq!(names(&auto("4players").system), ["Party", "Plus", "Range"]);
    assert_eq!(
        names(&auto("neverplayed").system),
        [
            "Party", "Plus", "Range", "Solo", "tgun1", "trace1", "tshoot1"
        ]
    );
    assert_eq!(
        names(&auto("arcade").system),
        ["tfight1", "tgun1", "trace1", "tshoot1"]
    );
    assert_eq!(names(&auto("vertical").system), ["tshoot1"]);
    assert_eq!(names(&auto("lightgun").system), ["tgun1"]);
    assert_eq!(names(&auto("wheel").system), ["trace1"]);
    assert_eq!(names(&auto("trackball").system), ["tgun1"]);
    assert_eq!(names(&auto("spinner").system), ["tshoot1"]);
    // a cheevos id on a system supporting them
    assert_eq!(names(&auto("retroachievements").system), ["Party"]);
    assert_eq!(auto("arcade").system.get_theme_folder(), "arcade");
    assert_eq!(auto("2players").system.get_full_name(), "2 players");
    // ES's displayed order: game systems, then the auto collections by name
    assert_eq!(
        system_names(),
        [
            "nes",
            "mame",
            "2players",
            "4players",
            "arcade",
            "lightgun",
            "neverplayed",
            "retroachievements",
            "spinner",
            "trackball",
            "vertical",
            "wheel"
        ]
    );
    // entries are clones of their source, in their collection
    let entry = auto("wheel").system.get_root_folder().get_children()[0].clone();
    assert!(Rc::ptr_eq(
        &entry.get_source_file_data(),
        &game(&arcade, "trace1.zip")
    ));
    // ES's collections that are not enabled are not populated
    assert!(!auto("all").is_populated);
}

#[test]
fn disabled_batocera_collections_cost_nothing() {
    let env = setup();
    env.system("nes", &["A.nes"]);
    set_deps(|d| {
        d.genres = vec![genre(1, "Action", "Action")];
        d.arcade_systems = vec![(6, "cps1", "CPS-1")];
    });
    settings::set_string("CollectionSystemsAuto", "all,favorites");
    load_collection_systems(false);
    // no system for Batocera's collections, no genre table
    assert_eq!(auto_entries(), ["all", "favorites", "random", "recent"]);
    assert_eq!(genre_loads(), 0);
    assert!(with(|s| !s
        .collection_system_decls_index
        .contains_key("_action")));

    // the collection menu lists the fixed ones (systems created, not
    // populated) ...
    let listed = get_auto_collection_systems();
    assert_eq!(listed.len(), 14);
    assert!(!listed["2players"].is_populated && !listed["2players"].is_enabled);
    assert_eq!(genre_loads(), 0);
    // ... and every declaration without creating systems
    let decls = get_auto_collection_decls();
    assert_eq!(genre_loads(), 1);
    let names: Vec<_> = decls.iter().map(|(d, _)| d.name.as_str()).collect();
    assert!(names.contains(&"_action") && names.contains(&"zcps1"));
    assert!(decls.iter().any(|(d, on)| d.name == "all" && *on));
    assert!(decls.iter().all(|(d, _)| !d.is_custom));
    assert!(!auto_entries().contains(&"_action".to_owned()));
    get_auto_collection_decls();
    assert_eq!(genre_loads(), 1);

    // the random collection does not populate them without a count
    settings::set_string("CollectionSystemsAuto", "random");
    load_enabled_list_from_settings();
    update_systems_list();
    assert!(auto(RANDOM_COLL_ID).is_populated);
    assert!(auto("all").is_populated);
    assert!(!auto("2players").is_populated);
    // ... but does with one
    let mut counts = BTreeMap::new();
    counts.insert("never played".to_owned(), 1);
    settings::set_map("RandomCollectionSystemsAuto", &counts);
    recreate_collection(&auto(RANDOM_COLL_ID).system);
    assert!(auto("neverplayed").is_populated);
    assert!(!auto("2players").is_populated);
}

#[test]
fn genre_and_arcade_board_collections() {
    let env = setup();
    let nes = env.system("nes", &["Fight.nes", "Shmup.nes", "Puzzle.nes"]);
    let arcade = env.system_with(
        "mame",
        "Arcade",
        &["tcps1a.zip", "tcps1b.zip", "tcps2.zip"],
        vec![PlatformId::Arcade],
    );
    set_md(&game(&arcade, "tcps1a.zip"), "arcadesystemname", "cps1");
    set_md(&game(&arcade, "tcps1b.zip"), "arcadesystemname", "cps1");
    set_md(&game(&arcade, "tcps2.zip"), "arcadesystemname", "cps2");
    // a non-arcade game with a board name is not in the board collection
    set_md(&game(&nes, "Puzzle.nes"), "arcadesystemname", "cps1");
    set_deps(|d| {
        d.genres = vec![
            genre(1, "Action", "Action"),
            genre(5, "Shoot'em Up, Game - X", "Shoot'em up"),
            genre(32, "Lightgun", "Lightgun"),
            genre(9, "Sports", "Sports"),
        ];
        d.game_genres.insert("Fight".into(), vec![1]);
        d.game_genres.insert("tcps1a".into(), vec![1]);
        d.game_genres.insert("Shmup".into(), vec![5, 1]);
        d.arcade_systems = vec![
            (6, "cps1", "CPS-1"),
            (7, "cps2", "CPS-2"),
            (8, "cps3", "CPS-3"),
        ];
    });
    settings::set_string(
        "CollectionSystemsAuto",
        "_action,_shootemupx,_sports,zcps1,zcps3",
    );

    load_collection_systems(false);
    assert_eq!(genre_loads(), 1);
    let decl = with(|s| s.collection_system_decls_index["_shootemupx"].clone());
    assert_eq!(decl.r#type, CollectionSystemType::Genre(5));
    assert_eq!(decl.long_name, "Shoot'em up");
    assert_eq!(decl.theme_folder, "auto-shootemupx");
    assert!(!decl.display_if_empty());
    // the light gun genre has its own automatic collection
    assert!(with(|s| !s
        .collection_system_decls_index
        .contains_key("_lightgun")));
    let cps1 = with(|s| s.collection_system_decls_index["zcps1"].clone());
    assert_eq!(cps1.r#type, CollectionSystemType::ArcadeSystem(6));
    assert_eq!(
        (cps1.long_name.as_str(), cps1.theme_folder.as_str()),
        ("CPS-1", "cps1")
    );

    assert_eq!(names(&auto("_action").system), ["Fight", "Shmup", "tcps1a"]);
    assert_eq!(names(&auto("_shootemupx").system), ["Shmup"]);
    assert_eq!(names(&auto("zcps1").system), ["tcps1a", "tcps1b"]);
    // empty ones are not displayed; the others, without a theme folder,
    // are folders of the bundle, which describe their content
    assert!(names(&auto("_sports").system).is_empty());
    assert!(names(&auto("zcps3").system).is_empty());
    assert_eq!(system_names(), ["nes", "mame", "collections"]);
    let bundle = get_custom_collections_bundle().unwrap();
    assert_eq!(sorted_names(&bundle), ["_action", "_shootemupx", "zcps1"]);
    assert!(Rc::ptr_eq(
        &get_system_to_view(&auto("zcps1").system),
        &bundle
    ));
    assert_eq!(
        md(auto("zcps1").system.get_root_folder(), "desc"),
        "This collection contains 2 games, including 'tcps1a', 'tcps1b'"
    );

    // never grouped: each its own system
    settings::set_string("UseCustomCollectionsSystemEx", "false");
    update_systems_list();
    assert_eq!(
        system_names(),
        ["nes", "mame", "_action", "_shootemupx", "zcps1"]
    );
}

#[test]
fn a_themed_genre_collection_with_a_logo_gets_its_own_system() {
    let env = setup();
    env.system("nes", &["Fight.nes"]);
    let dir = format!("{}/.emulationstation/themes/set/auto-action", env.home);
    fs::create_dir_all(&dir).unwrap();
    fs::write(format!("{dir}/logo.png"), "").unwrap();
    fs::write(
        format!("{dir}/theme.xml"),
        "<theme>\n<formatVersion>6</formatVersion>\n<view name=\"system\">\
         <image name=\"logo\"><path>./logo.png</path></image></view>\n</theme>\n",
    )
    .unwrap();
    settings::set_string("ThemeSet", "set");
    set_deps(|d| {
        d.genres = vec![genre(1, "Action", "Action")];
        d.game_genres.insert("Fight".into(), vec![1]);
    });
    settings::set_string("CollectionSystemsAuto", "_action");
    load_collection_systems(false);
    assert!(has_system_logo(&auto("_action").system));
    assert_eq!(system_names(), ["nes", "_action"]);
    // even when every collection is grouped
    settings::set_string("UseCustomCollectionsSystemEx", "true");
    update_systems_list();
    assert_eq!(system_names(), ["nes", "_action"]);
}

#[test]
fn custom_collections_grouping_three_states() {
    let env = setup();
    env.system("nes", &["A.nes"]);
    let dir = format!("{}/nes", env.roms);
    env.collection_file("custom-mine.cfg", &format!("{dir}/A.nes\n"));
    env.collection_file("custom-themed.cfg", &format!("{dir}/A.nes\n"));
    env.theme("set/themed");
    settings::set_string("ThemeSet", "set");
    settings::set_string("CollectionSystemsCustom", "themed,mine");
    load_collection_systems(false);
    // "": like ES's UseCustomCollectionsSystem (on): the unthemed ones
    assert_eq!(system_names(), ["nes", "themed", "collections"]);
    // "" with ES's switch off: none
    settings::set_bool("UseCustomCollectionsSystem", false);
    update_systems_list();
    assert_eq!(system_names(), ["nes", "mine", "themed"]);
    // "true": all of them, themed or not, whatever ES's switch
    settings::set_string("UseCustomCollectionsSystemEx", "true");
    update_systems_list();
    assert_eq!(system_names(), ["nes", "collections"]);
    assert_eq!(
        sorted_names(&get_custom_collections_bundle().unwrap()),
        ["mine", "themed"]
    );
    // "false": none, whatever ES's switch
    settings::set_bool("UseCustomCollectionsSystem", true);
    settings::set_string("UseCustomCollectionsSystemEx", "false");
    update_systems_list();
    assert_eq!(system_names(), ["nes", "mine", "themed"]);
    // the theme folders scanned for the update are not kept
    assert!(with(|s| s.systems_from_theme.is_none()));
}

#[test]
fn custom_collection_files_with_comments_and_relative_paths() {
    let env = setup();
    let nes = env.system("nes", &["A.nes", "B.nes", "C.nes", "D.nes"]);
    let dir = format!("{}/nes", env.roms);
    // the storage root is the parent of the home folder: the roms' parent
    assert_eq!(
        crate::core::paths::get().root,
        file_system_util::get_parent(&env.roms)
    );
    env.collection_file(
        "custom-mine.cfg",
        &format!("# my games\n\n./roms/nes/A.nes\nroms/nes/B.nes\n{dir}/C.nes\n#{dir}/D.nes\n"),
    );
    settings::set_string("CollectionSystemsCustom", "mine");
    load_collection_systems(false);
    assert_eq!(names(&custom("mine").system), ["A", "B", "C"]);

    // written back with ES's absolute paths ...
    set_edit_mode("mine", true);
    assert!(toggle_at(&game(&nes, "D.nes"), 10_000));
    exit_edit_mode(true);
    assert_eq!(
        fs::read_to_string(get_custom_collection_config_path("mine")).unwrap(),
        format!("{dir}/A.nes\n{dir}/B.nes\n{dir}/C.nes\n{dir}/D.nes\n")
    );
    // ... or relative ones with PortableCollections
    settings::set_bool("PortableCollections", true);
    set_edit_mode("mine", true);
    assert!(toggle_at(&game(&nes, "D.nes"), 20_000));
    exit_edit_mode(true);
    assert_eq!(
        fs::read_to_string(get_custom_collection_config_path("mine")).unwrap(),
        "./roms/nes/A.nes\n./roms/nes/B.nes\n./roms/nes/C.nes\n"
    );
}

/// MiSTerStation (SHOW MULTI-GAME ZIPS AS FOLDERS): a custom collection
/// naming a zip listed as its one game holds that game, one naming the
/// game of a zip listed whole holds the zip; once each.
#[test]
fn custom_collections_find_zips_as_they_are_listed() {
    let env = setup();
    let nes = env.system_with("nes", "nes full", &["Whole.zip"], Vec::new());
    let dir = format!("{}/nes", env.roms);
    let root = nes.get_root_folder().clone();
    let lone = FileData::new(
        FileType::Game,
        &format!("{dir}/Lone.zip/In/inner.nes"),
        nes.get_system_env_data(),
        &nes,
    );
    root.add_child(&lone);
    assert_eq!(
        lone.lone_zip_archive(),
        Some(format!("{dir}/Lone.zip").as_str())
    );
    env.collection_file(
        "custom-zips.cfg",
        &format!(
            "{dir}/Lone.zip\n{dir}/Lone.zip/In/inner.nes\n{dir}/Whole.zip/x.nes\n{dir}/Whole.zip/y.nes\n{dir}/Other.zip\n"
        ),
    );
    settings::set_string("CollectionSystemsCustom", "zips");
    load_collection_systems(false);
    let paths: Vec<String> = custom("zips")
        .system
        .get_root_folder()
        .get_children()
        .iter()
        .map(|f| f.get_path().to_owned())
        .collect();
    assert_eq!(
        paths,
        [
            format!("{dir}/Lone.zip/In/inner.nes"),
            format!("{dir}/Whole.zip")
        ]
    );
}

#[test]
fn deleting_a_custom_collection() {
    let env = setup();
    let nes = env.system("nes", &["A.nes"]);
    let dir = format!("{}/nes", env.roms);
    env.collection_file("custom-mine.cfg", &format!("{dir}/A.nes\n"));
    env.collection_file("custom-other.cfg", "");
    settings::set_string("CollectionSystemsCustom", "mine,other");
    settings::set_bool("UseCustomCollectionsSystem", false);
    load_collection_systems(false);
    assert_eq!(system_names(), ["nes", "mine", "other"]);
    set_edit_mode("mine", true);
    assert!(is_custom_collection("mine"));
    assert!(is_in_custom_collection(&game(&nes, "A.nes"), "mine"));
    assert!(!is_in_custom_collection(&game(&nes, "A.nes"), "other"));
    assert!(!is_in_custom_collection(&game(&nes, "A.nes"), "nope"));

    assert!(delete_custom_collection("mine"));
    assert!(!std::path::Path::new(&get_custom_collection_config_path("mine")).exists());
    assert_eq!(settings::get_string("CollectionSystemsCustom"), "other");
    assert!(!get_custom_collection_systems().contains_key("mine"));
    assert!(!is_custom_collection("mine"));
    assert_eq!(system_names(), ["nes", "other"]);
    // its edit ends without writing the file again
    assert!(!is_editing());
    assert_eq!(get_editing_collection(), "Favorites");
    load_enabled_list_from_settings();
    update_systems_list();
    assert_eq!(system_names(), ["nes", "other"]);
    assert!(!std::path::Path::new(&get_custom_collection_config_path("mine")).exists());
    // no file: nothing to delete
    assert!(!delete_custom_collection("mine"));
    assert!(!delete_custom_collection("nope"));

    // a bundled collection leaves the bundle; a dynamic collection's file
    settings::set_bool("UseCustomCollectionsSystem", true);
    update_systems_list();
    assert_eq!(names(&get_custom_collections_bundle().unwrap()), ["other"]);
    assert!(delete_custom_collection("other"));
    assert!(names(&get_custom_collections_bundle().unwrap()).is_empty());
    assert_eq!(settings::get_string("CollectionSystemsCustom"), "");
    env.collection_file("dyn.xcc", "<filter/>");
    assert!(delete_custom_collection("dyn"));
    assert!(!std::path::Path::new(&format!("{}/dyn.xcc", get_collections_folder())).exists());
}

/// Systems for the sort tests, with their metadata, a custom collection
/// and two automatic ones.
fn sort_fixture(env: &Env) {
    for (name, full_name, md) in [
        ("snes", "Super Nintendo", ("Nintendo", "console", 1990)),
        ("gb", "Game Boy", ("Nintendo", "portable", 1989)),
        ("megadrive", "Mega Drive", ("Sega", "console", 1988)),
        ("gamegear", "Game Gear", ("Sega", "portable", 1990)),
        ("nes", "Nintendo", ("Nintendo", "console", 1983)),
    ] {
        env.system_with(name, full_name, &["A.nes"], Vec::new());
        set_deps(|d| {
            d.metadata.insert(
                name.to_owned(),
                deps::SystemMetadata {
                    manufacturer: md.0.to_owned(),
                    hardware_type: md.1.to_owned(),
                    release_year: md.2,
                },
            );
        });
    }
    env.system_with("retropie", "RetroPie", &["Setup.nes"], Vec::new());
    env.collection_file("custom-mine.cfg", "");
    settings::set_string("CollectionSystemsCustom", "mine");
    settings::set_string("CollectionSystemsAuto", "all,favorites");
    settings::set_bool("UseCustomCollectionsSystem", false);
}

#[test]
fn sort_systems_alphabetically() {
    let env = setup();
    sort_fixture(&env);
    // SortAllSystems is ES's switch: not used by SORT SYSTEMS
    settings::set_bool("SortAllSystems", true);
    settings::set_string("SortSystems", "alpha");
    load_collection_systems(false);
    // by full name, the custom collections among them, then the automatic
    // ones, the RetroPie system last
    let alphabetical = [
        "gb",
        "gamegear",
        "megadrive",
        "mine",
        "nes",
        "snes",
        "all",
        "favorites",
        "retropie",
    ];
    assert_eq!(system_names(), alphabetical);
    // Batocera's default, "manufacturer", without system metadata
    settings::set_string("SortSystems", "manufacturer");
    update_systems_list();
    assert_eq!(system_names(), alphabetical);
}

#[test]
fn sort_systems_by_metadata() {
    let env = setup();
    sort_fixture(&env);
    set_deps(|d| d.manufacturer_supported = true);
    let sorted = |mode: &str| {
        settings::set_string("SortSystems", mode);
        update_systems_list();
        system_names()
    };
    settings::set_string("SortSystems", "manufacturer");
    load_collection_systems(false);
    // manufacturer (the RetroPie system has none), year, name; the
    // collections last, custom ones first
    assert_eq!(
        system_names(),
        [
            "nes",
            "gb",
            "snes",
            "megadrive",
            "gamegear",
            "mine",
            "all",
            "favorites",
            "retropie"
        ]
    );
    assert_eq!(
        sorted("hardware"),
        [
            "megadrive",
            "nes",
            "snes",
            "gamegear",
            "gb",
            "all",
            "favorites",
            "mine",
            "retropie"
        ]
    );
    assert_eq!(
        sorted("hardware-year"),
        [
            "nes",
            "megadrive",
            "snes",
            "gb",
            "gamegear",
            "all",
            "favorites",
            "mine",
            "retropie"
        ]
    );
    // collections first
    assert_eq!(
        sorted("releaseDate"),
        [
            "all",
            "favorites",
            "mine",
            "nes",
            "megadrive",
            "gb",
            "gamegear",
            "snes",
            "retropie"
        ]
    );
    assert_eq!(
        sorted("subgroup"),
        [
            "nes",
            "snes",
            "gb",
            "megadrive",
            "gamegear",
            "mine",
            "all",
            "favorites",
            "retropie"
        ]
    );
    // ES's order with SORT SYSTEMS empty (the game systems keep their
    // current order)
    assert_eq!(
        sorted(""),
        [
            "nes",
            "snes",
            "gb",
            "megadrive",
            "gamegear",
            "retropie",
            "mine",
            "all",
            "favorites"
        ]
    );
}

#[test]
fn hidden_systems_games_stay_out_of_the_collections_on_request() {
    let env = setup();
    env.system("nes", &["A.nes"]);
    env.system("snes", &["B.nes"]);
    settings::set_string("HiddenSystems", "snes;other");
    settings::set_string("CollectionSystemsAuto", "all");
    load_collection_systems(false);
    assert_eq!(names(&auto("all").system), ["A", "B"]);
    settings::set_bool("HiddenSystemsShowGames", false);
    recreate_collection(&auto("all").system);
    assert_eq!(names(&auto("all").system), ["A"]);
}

#[test]
fn all_games_leaves_out_hidden_extensions_and_counts_shown_games() {
    let env = setup();
    let nes = env.system_with("nes", "Nintendo", &["A.nes", "B.nes", "C.ZIP"], Vec::new());
    env.system_with(
        "imageviewer",
        "Screenshots",
        &["shot.nes"],
        vec![PlatformId::Imageviewer],
    );
    set_md(&game(&nes, "B.nes"), "hidden", "true");
    settings::set_string("nes.HiddenExt", "zip");
    settings::set_string("CollectionSystemsAuto", "all");
    load_collection_systems(false);
    let all = auto("all").system;

    // Batocera: neither the hidden extensions nor the image viewer's files
    // enter the collection; the hidden game does, but is not counted
    assert_eq!(names(&all), ["A", "B"]);
    assert_eq!(all.get_displayed_game_count(), 1);
    assert_eq!(nes.get_displayed_game_count(), 1);
    assert_eq!(nes.get_game_count_info().visible_games, 1);

    // shown with ShowHiddenFiles, or per system
    settings::set_bool("ShowHiddenFiles", true);
    assert_eq!(all.get_displayed_game_count(), 2);
    assert_eq!(nes.get_displayed_game_count(), 2);
    settings::set_string("nes.ShowHiddenFiles", "0");
    assert_eq!(nes.get_displayed_game_count(), 1);
    assert_eq!(all.get_displayed_game_count(), 2);
    settings::set_bool("ShowHiddenFiles", false);
    settings::set_string("nes.ShowHiddenFiles", "1");
    assert_eq!(nes.get_displayed_game_count(), 2);
    assert_eq!(all.get_displayed_game_count(), 1);
    settings::set_string("nes.ShowHiddenFiles", "");

    // without hidden extensions, every file is a game
    settings::set_string("nes.HiddenExt", "");
    assert_eq!(nes.get_displayed_game_count(), 2);
    recreate_collection(&all);
    assert_eq!(names(&all), ["A", "B", "C"]);
}

/// ES bug fixed: a sort saved for a collection is kept at load, after a
/// launch (its refresh), a favorite toggle and a restart.
#[test]
fn a_saved_collection_sort_survives_launches_toggles_and_restarts() {
    let env = setup();
    let nes = env.system("nes", &["A.nes", "B.nes", "C.nes"]);
    settings::set_string("CollectionSystemsAuto", "all,favorites");
    file_sorts::set_system_sort_id("all", file_sorts::sort_id::FILENAME_DESCENDING);
    load_collection_systems(false);
    let all = auto("all").system;
    assert_eq!(names(&all), ["C", "B", "A"]);

    // a launch: the game's play count changes, its collections refresh
    let a = game(&nes, "A.nes");
    set_md(&a, "playcount", "1");
    set_md(&a, "lastplayed", "20990101T000000");
    refresh_collection_systems(&a);
    assert_eq!(names(&all), ["C", "B", "A"]);

    // a favorite toggle
    assert!(toggle_game_in_collection_named(&a, "favorites"));
    window::flush_deferred();
    assert_eq!(md(&a, "favorite"), "true");
    assert_eq!(names(&all), ["C", "B", "A"]);

    // a restart
    INSTANCE.with(|i| *i.borrow_mut() = None);
    init();
    load_collection_systems(false);
    assert_eq!(names(&auto("all").system), ["C", "B", "A"]);

    // without a saved sort: the default, name ascending
    file_sorts::set_system_sort_id("all", 0);
    refresh_collection_systems(&a);
    assert_eq!(names(&auto("all").system), ["A", "B", "C"]);
}

/// "recent" stays on last played, descending, whatever sort was saved for
/// it (Batocera's `sortLastPlayed`).
#[test]
fn recent_keeps_its_last_played_order() {
    let env = setup();
    let nes = env.system("nes", &["A.nes", "B.nes", "C.nes"]);
    for (file, date) in [
        ("A.nes", "20200101"),
        ("B.nes", "20210101"),
        ("C.nes", "20190101"),
    ] {
        let g = game(&nes, file);
        set_md(&g, "playcount", "1");
        set_md(&g, "lastplayed", &format!("{date}T000000"));
    }
    settings::set_string("CollectionSystemsAuto", "recent");
    file_sorts::set_system_sort_id("recent", file_sorts::sort_id::FILENAME_ASCENDING + 1);
    load_collection_systems(false);
    let recent = auto("recent").system;
    assert_eq!(names(&recent), ["B", "A", "C"]);
    let c = game(&nes, "C.nes");
    set_md(&c, "playcount", "2");
    set_md(&c, "lastplayed", "20990101T000000");
    refresh_collection_systems(&c);
    assert_eq!(names(&recent), ["C", "B", "A"]);
}

/// A recreated collection's entries go from its view from the last one,
/// the selected one last (no cursor move per removal), then come back.
#[test]
fn recreated_collections_remove_the_selected_game_last() {
    let env = setup();
    env.system("nes", &["A.nes", "B.nes", "C.nes"]);
    settings::set_string("CollectionSystemsAuto", "all");
    load_collection_systems(false);
    let all = auto("all").system;
    let b = all.get_root_folder().get_children()[1].clone();
    views::find_game_list_view(&all)
        .unwrap()
        .borrow_mut()
        .set_cursor(&b, false);
    env.take_log();
    recreate_collection(&all);
    let removed: Vec<String> = env
        .take_log()
        .into_iter()
        .filter(|l| l.starts_with("view all: remove"))
        .collect();
    assert_eq!(
        removed,
        [
            "view all: remove C",
            "view all: remove A",
            "view all: remove B"
        ]
    );
    assert_eq!(names(&all), ["A", "B", "C"]);
}

#[test]
fn dynamic_collections_from_filters() {
    let env = setup();
    env.system("nes", &["Mario.nes", "Zelda.nes"]);
    env.system("snes", &["Mario World.nes", "Metroid.nes"]);
    let nes_dir = format!("{}/nes", env.roms);
    // a dynamic collection limited to snes, one with a text filter, one
    // with both files (the .xcc wins), and an editable one
    env.collection_file(
        "snes only.xcc",
        "<filter name=\"snes only\"><system>snes</system></filter>",
    );
    env.collection_file("marios.xcc", "<filter><text>mario</text></filter>");
    env.collection_file("both.xcc", "<filter><system>nes</system></filter>");
    env.collection_file("custom-both.cfg", "");
    env.collection_file("custom-mine.cfg", &format!("{nes_dir}/Zelda.nes\n"));
    settings::set_string("CollectionSystemsCustom", "snes only,marios,both,mine");

    load_collection_systems(false);
    assert_eq!(
        get_custom_collection_systems().keys().collect::<Vec<_>>(),
        ["both", "marios", "mine", "snes only"]
    );
    assert!(is_dynamic_collection("snes only"));
    assert!(is_dynamic_collection("both"));
    assert!(!is_dynamic_collection("mine"));
    assert!(!is_dynamic_collection("nope"));
    assert!(get_collection_filter("mine").is_none());

    assert_eq!(
        names(&custom("snes only").system),
        ["Mario World", "Metroid"]
    );
    assert_eq!(names(&custom("marios").system), ["Mario", "Mario World"]);
    assert_eq!(names(&custom("both").system), ["Mario", "Zelda"]);
    assert_eq!(names(&custom("mine").system), ["Zelda"]);
    assert!(custom("marios").is_populated);
    // the filter was read, and indexed the games of its systems
    let filter = get_collection_filter("snes only").unwrap();
    assert_eq!(filter.borrow().get_name(), "snes only");
    assert_eq!(
        filter.borrow().selected_systems().collect::<Vec<_>>(),
        ["snes"]
    );
    assert_eq!(
        md(custom("marios").system.get_root_folder(), "desc"),
        "This collection contains 2 games, including 'Mario', 'Mario World'"
    );

    // a game's change never writes an editable collection file for a
    // dynamic collection (Batocera bug fixed)
    let marios = custom("marios").system;
    with(|s| {
        s.custom_collection_systems_data
            .get_mut("marios")
            .unwrap()
            .needs_save = true
    });
    assert!(save_custom_collection(&marios));
    assert!(!std::path::Path::new(&get_custom_collection_config_path("marios")).exists());

    // the filter edited, saved and the collection recreated
    let filter = get_collection_filter("marios").unwrap();
    filter
        .borrow_mut()
        .index_mut()
        .set_text_filter("metroid", false);
    assert!(filter.borrow().save());
    recreate_collection(&marios);
    assert_eq!(names(&marios), ["Metroid"]);

    // a hidden system's games stay out on request
    settings::set_string("HiddenSystems", "snes");
    settings::set_bool("HiddenSystemsShowGames", false);
    recreate_collection(&custom("snes only").system);
    assert!(names(&custom("snes only").system).is_empty());

    // a broken filter: an empty collection
    env.collection_file("marios.xcc", "<other/>");
    recreate_collection(&marios);
    assert!(names(&marios).is_empty());

    // deleting it forgets its filter
    assert!(delete_custom_collection("marios"));
    assert!(get_collection_filter("marios").is_none());
    assert!(!is_dynamic_collection("marios"));
}

#[test]
fn new_dynamic_collection() {
    let env = setup();
    env.system("nes", &["Mario.nes", "Zelda.nes"]);
    load_collection_systems(false);
    let mut filter = CollectionFilter::new();
    filter.index_mut().set_text_filter("ZELDA", false);
    assert!(filter.create("zeldas"));
    let sys = add_new_dynamic_collection("zeldas");
    assert!(is_dynamic_collection("zeldas"));
    settings::set_string("CollectionSystemsCustom", "zeldas");
    load_enabled_list_from_settings();
    update_systems_list();
    assert_eq!(names(&sys), ["Zelda"]);
    // no list of games is written for it
    assert!(save_custom_collection(&sys));
    assert!(!std::path::Path::new(&get_custom_collection_config_path("zeldas")).exists());
    drop(env);
}

#[test]
fn theme_collections_info() {
    let env = setup();
    env.theme("mytheme/nes");
    env.theme("mytheme/unused");
    fs::write(
        format!(
            "{}/.emulationstation/themes/mytheme/collections.info",
            env.home
        ),
        "# collections of the theme\r\n;comment\n/comment\n\nshooters\r\nnes\nracing\n",
    )
    .unwrap();
    fs::write(
        format!("{}/.emulationstation/es_systems.cfg", env.home),
        "<systemList><system><name>nes</name><theme>nes</theme></system></systemList>",
    )
    .unwrap();
    settings::set_string("ThemeSet", "mytheme");
    // C10: the declared collections can be created from the theme
    assert_eq!(
        get_unused_systems_from_theme(),
        ["racing", "shooters", "unused"]
    );
    // and count as themed folders
    assert!(theme_folder_exists("shooters"));
}
