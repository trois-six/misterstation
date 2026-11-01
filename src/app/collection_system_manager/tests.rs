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
        if refresh_view {
            if let Some(parent) = parent {
                self.on_file_changed(&parent, FileChangeType::FileRemoved);
            }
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

impl views::Double for FakeViews {
    fn get_game_list_view(&self, system: &SystemDataRef) -> IGameListViewRef {
        self.views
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
            .clone()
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
        });
        let sys = SystemData::new(name, &format!("{name} full"), env_data, name, false);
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
    for (k, v) in [
        ("ParseGamelistOnly", false),
        ("IgnoreGamelist", true),
        ("ShowHiddenFiles", false),
        ("LocalArt", false),
        ("IgnoreLeadingArticles", false),
        ("CollectionShowSystemInfo", false),
        ("CollectionsShowParenthesisData", false),
        ("ForceKid", false),
        ("ForceKiosk", false),
        ("ForceDisableFilters", false),
        ("SortAllSystems", false),
        ("UseCustomCollectionsSystem", true),
        ("DoublePressRemovesFromFavs", false),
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
    POPUPS.with(|p| p.borrow_mut().clear());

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

fn popups() -> Vec<String> {
    POPUPS.with(|p| std::mem::take(&mut *p.borrow_mut()))
}

/// `toggleGameInCollection` and the deferred toggle, at `ticks`.
fn toggle_at(file: &FileDataRef, ticks: u32) -> bool {
    set_test_ticks(Some(ticks));
    let r = toggle_game_in_collection(file);
    window::flush_deferred();
    r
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
    assert_eq!(
        get_collection_theme_folders(false),
        [
            "auto-allgames",
            "auto-favorites",
            "auto-random",
            "auto-lastplayed"
        ]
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
    assert_eq!(
        popups(),
        ["Editing the 'MINE' Collection. Add/remove games with Y."]
    );

    assert!(toggle_at(&game(&nes, "A.nes"), 10_000));
    assert_eq!(names(&mine.system), ["A", "B", "C"]);
    assert_eq!(popups(), ["Added 'A' to 'MINE'"]);
    assert!(custom("mine").needs_save);
    let log = env.take_log();
    assert!(log.contains(&"vc: FileSorted collections".to_owned()));

    assert!(toggle_at(&game(&nes, "B.nes"), 20_000));
    assert_eq!(names(&mine.system), ["A", "C"]);
    assert_eq!(popups(), ["Removed 'B' from 'MINE'"]);
    let log = env.take_log();
    assert!(log.contains(&"view collections: remove B".to_owned()));

    exit_edit_mode(false);
    assert!(!is_editing());
    assert_eq!(get_editing_collection(), "Favorites");
    assert_eq!(popups(), ["Finished editing the 'MINE' Collection."]);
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

    // quiet edit mode: no popup; a non-existing collection is refused
    set_edit_mode("nope", false);
    assert!(!is_editing());
    set_edit_mode("mine", true);
    exit_edit_mode(true);
    assert!(popups().is_empty());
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
        game(&nes, g).metadata.borrow_mut().set("genre", "Shooter");
    }
    let dir = format!("{}/nes", env.roms);
    env.collection_file("custom-mine.cfg", &format!("{dir}/A.nes\n{dir}/B.nes\n"));
    settings::set_string("CollectionSystemsCustom", "mine");
    load_collection_systems(false);
    let genres = || {
        custom("mine")
            .system
            .get_index()
            .borrow()
            .all_index_keys(FilterIndexType::GenreFilter)
            .clone()
    };
    assert_eq!(genres()["SHOOTER"], 2);
    set_edit_mode("mine", true);
    assert!(toggle_at(&game(&nes, "A.nes"), 10_000));
    assert_eq!(names(&custom("mine").system), ["B"]);
    // ES bug fixed: ES removes A twice, and B's genre disappears
    assert_eq!(genres()["SHOOTER"], 1);
}

#[test]
fn bundle_index_is_rebuilt_when_the_collections_change() {
    let env = setup();
    let nes = env.system("nes", &["A.nes"]);
    game(&nes, "A.nes")
        .metadata
        .borrow_mut()
        .set("genre", "Shooter");
    let dir = format!("{}/nes", env.roms);
    env.collection_file("custom-mine.cfg", &format!("{dir}/A.nes\n"));
    settings::set_string("CollectionSystemsCustom", "mine");
    load_collection_systems(false);
    let genres = || {
        get_custom_collections_bundle()
            .unwrap()
            .get_index()
            .borrow()
            .all_index_keys(FilterIndexType::GenreFilter)
            .clone()
    };
    assert_eq!(genres()["SHOOTER"], 1);
    update_systems_list();
    // ES bug fixed: resetIndex() cleared nothing, the bundle counted the
    // collection again at each update
    assert_eq!(genres()["SHOOTER"], 1);
    settings::set_string("CollectionSystemsCustom", "");
    load_enabled_list_from_settings();
    update_systems_list();
    assert!(genres().is_empty());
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
    assert_eq!(popups(), ["Finished editing the 'MINE' Collection."]);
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
    popups();

    // first press: only a warning
    let favorite_keys = || {
        nes.get_index()
            .borrow()
            .all_index_keys(FilterIndexType::FavoritesFilter)
            .clone()
    };
    assert!(toggle_at(&a, 100_000));
    assert_eq!(md(&a, "favorite"), "true");
    assert_eq!(popups(), ["Press again to remove from 'FAVORITES'"]);
    // ES bug fixed: the game stays in its system's filter index
    assert_eq!(favorite_keys().values().sum::<i32>(), 2);
    // second press within 1.5 s: removed
    assert!(toggle_at(&a, 100_500));
    assert_eq!(md(&a, "favorite"), "false");
    assert!(names(&favorites).is_empty());
    assert_eq!(popups(), ["Removed 'A' from 'FAVORITES'"]);
    // adding needs one press
    assert!(toggle_at(&a, 101_000));
    assert_eq!(md(&a, "favorite"), "true");
    assert_eq!(names(&favorites), ["A"]);
    assert_eq!(popups(), ["Added 'A' to 'FAVORITES'"]);
    // the window counts from the first press, not the last one
    assert!(toggle_at(&a, 101_400));
    assert_eq!(md(&a, "favorite"), "false");
    // too late: a new first press
    set_md(&b, "favorite", "true");
    assert!(toggle_at(&b, 110_000));
    assert_eq!(md(&b, "favorite"), "true");
    assert_eq!(
        popups(),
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
    assert!(popups().iter().all(|p| !p.contains("nes")));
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
    assert_eq!(popups(), ["Added 'Mario' to 'FAVORITES'"]);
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
