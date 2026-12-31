//! Characterization tests of the data model: `SystemData`, `FileData`,
//! `Gamelist`, `FileSorts` and `FileFilterIndex` on temporary ROM trees.

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::symlink;

use super::*;
use crate::app::file_data::{FileDataRef, get_sort_type_from_string};
use crate::app::file_filter_index::FilterIndexType;
use crate::app::file_sorts::{SORT_TYPES, stable_sort};
use crate::app::gamelist::{update_gamelist, wait_for_gamelist_writes};
use crate::core::utils::file_system_util::{set_home_path, test_home_lock};

struct Env {
    _lock: crate::core::test_lock::TestLock,
    _dir: tempfile::TempDir,
    home: String,
    root: String,
}

impl Env {
    fn path(&self, rel: &str) -> String {
        format!("{}/{rel}", self.root)
    }

    fn touch(&self, rel: &str) {
        let p = self.path(rel);
        fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap();
        fs::write(p, "").unwrap();
    }

    fn mkdir(&self, rel: &str) {
        fs::create_dir_all(self.path(rel)).unwrap();
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.path(rel);
        fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
}

/// Locks the process-wide home path and settings, with a fresh home and
/// ROM folder and ES's defaults for the settings these modules read.
fn setup() -> Env {
    let lock = test_home_lock();
    let dir = tempfile::tempdir().unwrap();
    let home = format!("{}/home", dir.path().to_str().unwrap());
    let root = format!("{}/roms", dir.path().to_str().unwrap());
    fs::create_dir_all(format!("{home}/.emulationstation")).unwrap();
    fs::create_dir_all(&root).unwrap();
    set_home_path(&home);
    crate::test_support::set_gamelist_settings();
    settings::set_bool("CollectionShowSystemInfo", true);
    settings::set_bool("CollectionsShowParenthesisData", false);
    settings::set_string("SaveGamelistsMode", "on exit");
    settings::set_string("UIMode", "Full");
    settings::set_string("LeadingArticles", "a,an,the");
    // Batocera's defaults
    for (k, v) in [
        ("HiddenSystemsShowGames", true),
        ("LoadEmptySystems", false),
        ("RemoveMultiDiskContent", true),
        ("BuildMultiDiskContentCache", false),
        ("HideUniqueGroups", true),
        ("PreloadMedias", false),
        ("UseFileCache", true),
    ] {
        settings::set_bool(k, v);
    }
    settings::set_string("HiddenSystems", "");
    settings::set_int("IndexDirectoryDepth", 0);
    settings::set_string("SortSystems", "manufacturer");
    settings::set_string("ThemeDialect", "auto");
    with_system_vector(Vec::clear);
    Env {
        _lock: lock,
        _dir: dir,
        home,
        root,
    }
}

fn node(name: &str, path: &str, extension: &str) -> SystemNode {
    SystemNode {
        name: name.to_owned(),
        fullname: format!("{name} full"),
        path: path.to_owned(),
        extension: extension.to_owned(),
        command: "emu %ROM%".to_owned(),
        ..SystemNode::default()
    }
}

fn names(files: &[FileDataRef]) -> Vec<String> {
    files.iter().map(|f| f.get_file_name()).collect()
}

fn child_names(folder: &FileData) -> Vec<String> {
    names(&folder.get_children())
}

#[test]
fn read_list_splits_on_whitespace_and_commas() {
    assert_eq!(
        read_list("  .nes .NES,.zip\t\r\n.nes, "),
        [".nes", ".NES", ".zip", ".nes"]
    );
    assert!(read_list("").is_empty());
    assert!(read_list(" ,\t,").is_empty());
    assert_eq!(read_list("genesis, megadrive"), ["genesis", "megadrive"]);
}

#[test]
fn es_systems_cfg_parsing() {
    let env = setup();
    let cfg = format!("{}/es_systems.cfg", env.home);
    fs::write(
        &cfg,
        "<!-- comment -->\n<systemList>\n\
         <system><name>nes</name><fullname>Nintendo</fullname><path>~/nes</path>\
         <extension>.nes .NES</extension><command>emu %ROM%</command>\
         <platform>nes, famicom</platform></system>\n\
         <system><name>snes</name><fullname>Super</fullname><path>/r/snes</path>\
         <extension>.sfc</extension><command>c</command><theme>  </theme>\
         <mister rbf=\"_Console/SNES\" type=\"f\" index=\"0\"/></system>\n\
         <system><name>bad</name><mister/></system>\n\
         </systemList>\n",
    )
    .unwrap();
    let systems = read_config(&cfg).unwrap();
    assert_eq!(systems.len(), 3);
    assert_eq!(systems[0].name, "nes");
    assert_eq!(systems[0].platform, "nes, famicom");
    assert_eq!(systems[0].theme, None);
    assert!(systems[0].mister.is_none());
    // whitespace-only text is dropped like pugixml does: theme = name
    assert_eq!(systems[1].theme, None);
    let spec = systems[1].mister.as_ref().unwrap();
    assert_eq!(spec.rbf.as_deref(), Some("_Console/SNES"));
    // an invalid <mister> is logged and ignored
    assert!(systems[2].mister.is_none());

    // missing tags
    fs::write(&cfg, "<systems/>").unwrap();
    assert!(read_config(&cfg).is_none());
    fs::write(&cfg, "<systemList><system></systemList>").unwrap();
    assert!(read_config(&cfg).is_none());
    assert!(read_config(&format!("{}/none.cfg", env.home)).is_none());
}

#[test]
fn load_system_validation_and_platforms() {
    let env = setup();
    env.touch("nes/a.nes");

    // missing command
    let mut n = node("nes", &env.path("nes"), ".nes");
    n.command.clear();
    assert!(SystemData::load_system(&n).is_none());
    // no extension
    let n = node("nes", &env.path("nes"), " , ");
    assert!(SystemData::load_system(&n).is_none());
    // no games
    let n = node("nes", &env.path("nes"), ".sfc");
    assert!(SystemData::load_system(&n).is_none());

    let mut n = node("nes", &format!("{}/nes//", env.root), ".nes .nes .NES");
    n.platform = "nes, bogus famicom".to_owned();
    n.theme = Some("nes-theme".to_owned());
    let sys = SystemData::load_system(&n).unwrap();
    // generic path, duplicate extensions removed, unknown platforms dropped
    assert_eq!(sys.get_start_path(), env.path("nes"));
    assert_eq!(sys.get_extensions(), [".nes", ".NES"]);
    assert_eq!(
        sys.get_platform_ids(),
        [PlatformId::NintendoEntertainmentSystem]
    );
    assert_eq!(sys.get_theme_folder(), "nes-theme");
    assert_eq!(sys.get_full_name(), "nes full");
    assert!(sys.is_game_system());
    assert!(!sys.is_collection());
    assert_eq!(sys.get_root_folder().get_name(), "nes full");
    assert_eq!(
        sys.get_root_folder().get_sort_description(),
        "name, ascending"
    );

    // "ignore" wins over every other platform
    n.platform = "nes ignore snes".to_owned();
    n.theme = None;
    let sys = SystemData::load_system(&n).unwrap();
    assert_eq!(sys.get_platform_ids(), [PlatformId::PlatformIgnore]);
    assert_eq!(sys.get_theme_folder(), "nes");

    // ~ is expanded
    fs::create_dir_all(format!("{}/roms/x", env.home)).unwrap();
    fs::write(format!("{}/roms/x/g.nes", env.home), "").unwrap();
    let n = node("retropie", "~/roms/x", ".nes");
    let sys = SystemData::load_system(&n).unwrap();
    assert_eq!(sys.get_start_path(), format!("{}/roms/x", env.home));
    assert!(!sys.is_game_system());
}

#[test]
fn populate_folder_rules() {
    let env = setup();
    env.touch("b.nes");
    env.touch("A.NES");
    env.touch("c.txt");
    env.touch(".hidden.nes");
    env.touch("noext");
    env.touch("sub/d.nes");
    env.touch("sub/deeper/e.nes");
    env.touch("nogames/readme.txt");
    env.mkdir("empty");
    env.touch("dir.nes/inner.txt");
    symlink(&env.root, env.path("loop")).unwrap();
    symlink(env.path("sub"), env.path("sublink")).unwrap();
    symlink(env.path("sub"), env.path("zlink")).unwrap();

    let sys = SystemData::load_system(&node("nes", &env.root, ".nes .NES")).unwrap();
    let root = sys.get_root_folder();
    // sorted by name (case-insensitive); folders matching an extension are
    // games; folders without games, hidden files and other extensions are
    // skipped; the symlink to an ancestor is skipped, other links followed.
    // ES bug fixed: ES skips "sublink" -> "sub" too, because its recursion
    // test is a plain string prefix test ("<root>/sublink" starts with
    // "<root>/sub").
    assert_eq!(
        child_names(root),
        ["A.NES", "b.nes", "dir.nes", "sub", "sublink", "zlink"]
    );
    let sub = root.get_children_by_filename()["sub"].clone();
    assert_eq!(sub.get_type(), FileType::Folder);
    assert_eq!(child_names(&sub), ["d.nes", "deeper"]);
    assert_eq!(sub.get_parent().map(|p| Rc::ptr_eq(&p, root)), Some(true));
    assert_eq!(
        root.get_children_by_filename()["dir.nes"].get_type(),
        FileType::Game
    );
    assert_eq!(sys.get_game_count(), 9);
    assert_eq!(
        names(&root.get_files_recursive(FileType::Folder.mask(), false)),
        ["sub", "deeper", "sublink", "deeper", "zlink", "deeper"]
    );

    settings::set_bool("ShowHiddenFiles", true);
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    assert_eq!(
        child_names(sys.get_root_folder()),
        // Batocera: extensions match without case (A.NES)
        [
            ".hidden.nes",
            "A.NES",
            "b.nes",
            "dir.nes",
            "sub",
            "sublink",
            "zlink"
        ]
    );

    // ParseGamelistOnly: no scan at all
    settings::set_bool("ParseGamelistOnly", true);
    assert!(SystemData::load_system(&node("nes", &env.root, ".nes")).is_none());
}

const GAMELIST: &str = "<?xml version=\"1.0\"?>
<gameList>
\t<game id=\"1\">
\t\t<path>./b.nes</path>
\t\t<name>Bravo (USA)</name>
\t\t<image>./images/b.png</image>
\t\t<rating>0.8</rating>
\t\t<genre>Platform/Action</genre>
\t\t<players>2</players>
\t\t<publisher>Nintendo</publisher>
\t\t<developer>Rare</developer>
\t\t<scraperid>42</scraperid>
\t</game>
\t<game>
\t\t<path>./missing.nes</path>
\t\t<name>Gone</name>
\t</game>
\t<game>
\t\t<path>./c.txt</path>
\t\t<name>Wrong extension</name>
\t</game>
\t<game>
\t\t<path>./a.nes</path>
\t\t<name>Alpha</name>
\t\t<kidgame>true</kidgame>
\t\t<favorite>true</favorite>
\t\t<playcount>3</playcount>
\t</game>
\t<game>
\t\t<path>./sub/d.nes</path>
\t\t<name>Delta</name>
\t\t<hidden>true</hidden>
\t</game>
\t<folder>
\t\t<path>./sub</path>
\t\t<name>Sub Folder</name>
\t\t<desc>kept</desc>
\t</folder>
\t<folder>
\t\t<path>./nowhere</path>
\t\t<name>Ghost</name>
\t</folder>
\t<custom>untouched</custom>
</gameList>
";

#[test]
fn gamelist_parse() {
    let env = setup();
    env.touch("a.nes");
    env.touch("b.nes");
    env.touch("c.txt");
    env.touch("sub/d.nes");
    env.write("gamelist.xml", GAMELIST);

    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    assert_eq!(sys.get_gamelist_path(false), env.path("gamelist.xml"));
    assert!(sys.has_gamelist());
    let root = sys.get_root_folder();
    let by_name = root.get_children_by_filename();
    let b = &by_name["b.nes"];
    {
        let md = b.metadata.borrow();
        assert_eq!(md.get("name"), "Bravo (USA)");
        assert_eq!(md.get("image"), env.path("images/b.png"));
        assert_eq!(md.get("developer"), "Rare");
        assert!(!md.was_changed());
    }
    assert_eq!(b.get_name(), "Bravo (USA)");
    assert_eq!(b.get_display_name(), "b");
    assert_eq!(b.get_clean_name(), "b");
    assert_eq!(by_name["sub"].get_name(), "Sub Folder");
    assert_eq!(by_name["sub"].metadata.borrow().get("desc"), "kept");
    // entries of missing files are ignored
    assert!(!by_name.contains_key("missing.nes"));
    assert_eq!(by_name.len(), 3);
    drop(by_name);
    // sorted by name: Alpha, Bravo, Sub Folder
    assert_eq!(child_names(root), ["a.nes", "b.nes", "sub"]);

    // ParseGamelistOnly trusts the gamelist: files and folders are created
    settings::set_bool("ParseGamelistOnly", true);
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    let root = sys.get_root_folder();
    assert_eq!(child_names(root), ["a.nes", "b.nes", "missing.nes", "sub"]);
    let sub = root.get_children_by_filename()["sub"].clone();
    assert_eq!(sub.get_path(), env.path("sub"));
    assert_eq!(child_names(&sub), ["d.nes"]);
    // the <folder> entry applies to the folder created for d.nes
    assert_eq!(sub.get_name(), "Sub Folder");
}

#[test]
fn gamelist_in_home_and_errors() {
    let env = setup();
    env.touch("a.nes");
    let home_list = format!("{}/.emulationstation/gamelists/nes/gamelist.xml", env.home);
    fs::create_dir_all(std::path::Path::new(&home_list).parent().unwrap()).unwrap();
    fs::write(
        &home_list,
        "<gameList><game><path>a.nes</path><name>From Home</name></game></gameList>",
    )
    .unwrap();
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    assert_eq!(sys.get_gamelist_path(false), home_list);
    // a path without "./" is relative to the system path too
    assert_eq!(
        sys.get_root_folder().get_children()[0].get_name(),
        "From Home"
    );

    // broken XML: logged, the scan result stays
    fs::write(&home_list, "<gameList><game></gameList>").unwrap();
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    assert_eq!(sys.get_root_folder().get_children()[0].get_name(), "a");
    // no <gameList>
    fs::write(&home_list, "<games/>").unwrap();
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    assert_eq!(sys.get_root_folder().get_children()[0].get_name(), "a");
}

#[test]
fn gamelist_update_round_trip() {
    let env = setup();
    env.touch("a.nes");
    env.touch("b.nes");
    env.touch("e.nes");
    env.touch("f.nes");
    env.touch("sub/d.nes");
    env.write("gamelist.xml", GAMELIST);

    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    let root = sys.get_root_folder();
    let get = |n: &str| root.get_children_by_filename()[n].clone();

    // nothing changed: the file is not rewritten
    update_gamelist(&sys);
    assert_eq!(
        fs::read_to_string(env.path("gamelist.xml")).unwrap(),
        GAMELIST
    );

    get("b.nes").metadata.borrow_mut().set("rating", "0.4");
    get("e.nes")
        .metadata
        .borrow_mut()
        .set("image", format!("{}/media/e.png", env.home));
    // only the default name: no entry
    get("f.nes").metadata.borrow_mut().set("name", "f");
    get("sub").metadata.borrow_mut().set("desc", "changed");

    // ES bug fixed: b.nes keeps its attribute and its unknown element
    update_gamelist(&sys);
    let out = fs::read_to_string(env.path("gamelist.xml")).unwrap();
    assert_eq!(
        out,
        "<?xml version=\"1.0\"?>
<gameList>
\t<game>
\t\t<path>./missing.nes</path>
\t\t<name>Gone</name>
\t</game>
\t<game>
\t\t<path>./c.txt</path>
\t\t<name>Wrong extension</name>
\t</game>
\t<game>
\t\t<path>./a.nes</path>
\t\t<name>Alpha</name>
\t\t<kidgame>true</kidgame>
\t\t<favorite>true</favorite>
\t\t<playcount>3</playcount>
\t</game>
\t<game>
\t\t<path>./sub/d.nes</path>
\t\t<name>Delta</name>
\t\t<hidden>true</hidden>
\t</game>
\t<folder>
\t\t<path>./nowhere</path>
\t\t<name>Ghost</name>
\t</folder>
\t<custom>untouched</custom>
\t<game id=\"1\">
\t\t<path>./b.nes</path>
\t\t<name>Bravo (USA)</name>
\t\t<image>./images/b.png</image>
\t\t<rating>0.4</rating>
\t\t<developer>Rare</developer>
\t\t<publisher>Nintendo</publisher>
\t\t<genre>Platform/Action</genre>
\t\t<players>2</players>
\t\t<scraperid>42</scraperid>
\t</game>
\t<game>
\t\t<path>./e.nes</path>
\t\t<name>e</name>
\t\t<image>~/media/e.png</image>
\t</game>
\t<folder>
\t\t<path>./sub</path>
\t\t<name>Sub Folder</name>
\t\t<desc>changed</desc>
\t</folder>
</gameList>
"
    );

    // a game removed from the disk keeps its entry; the async writer
    // produces the same file
    settings::set_bool("AsyncFileIO", true);
    get("a.nes").metadata.borrow_mut().set("playcount", "4");
    update_gamelist(&sys);
    wait_for_gamelist_writes();
    let out2 = fs::read_to_string(env.path("gamelist.xml")).unwrap();
    assert!(out2.contains("\t\t<playcount>4</playcount>\n"));
    assert!(out2.contains("<path>./missing.nes</path>"));
    assert_eq!(out2.matches("<path>./a.nes</path>").count(), 1);

    // IgnoreGamelist: never written
    settings::set_bool("IgnoreGamelist", true);
    get("a.nes").metadata.borrow_mut().set("playcount", "5");
    update_gamelist(&sys);
    assert_eq!(fs::read_to_string(env.path("gamelist.xml")).unwrap(), out2);
}

#[test]
fn gamelist_update_keeps_unknown_elements_and_attributes() {
    let env = setup();
    env.touch("a.nes");
    env.touch("b.nes");
    env.touch("sub/c.nes");
    env.write(
        "gamelist.xml",
        "<gameList>\n\
         <game id=\"7\" source=\"ScreenScraper.fr\"><path>./a.nes</path><md5>abc</md5>\
         <name>Alpha</name><region>eu</region><path>./dup.nes</path><name>dup</name>\
         <!-- c --><playcount>1</playcount><fanart><x>1</x></fanart></game>\n\
         <game><path>./b.nes</path><md5>def</md5></game>\n\
         <folder><path>./sub</path><favorite>true</favorite><name>Sub</name></folder>\n\
         <game><path>./b.nes</path><region>second entry: its metadata</region></game>\n\
         </gameList>\n",
    );
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    let root = sys.get_root_folder();
    let get = |n: &str| root.get_children_by_filename()[n].clone();
    get("a.nes").metadata.borrow_mut().set("playcount", "2");
    // only the default name left: kept for its Batocera keys (the
    // duplicate entries merged, as Batocera: md5 of the first, region of
    // the second)
    get("b.nes").metadata.borrow_mut().set("name", "b");
    // `favorite`: a game key folders accept (Batocera), kept
    get("sub").metadata.borrow_mut().set("desc", "d");
    update_gamelist(&sys);
    assert_eq!(
        fs::read_to_string(env.path("gamelist.xml")).unwrap(),
        "<?xml version=\"1.0\"?>
<gameList>
\t<game id=\"7\" source=\"ScreenScraper.fr\">
\t\t<path>./a.nes</path>
\t\t<name>Alpha</name>
\t\t<playcount>2</playcount>
\t\t<md5>abc</md5>
\t\t<region>eu</region>
\t\t<fanart>
\t\t\t<x>1</x>
\t\t</fanart>
\t</game>
\t<game>
\t\t<path>./b.nes</path>
\t\t<name>b</name>
\t\t<md5>def</md5>
\t\t<region>second entry: its metadata</region>
\t</game>
\t<folder>
\t\t<path>./sub</path>
\t\t<name>Sub</name>
\t\t<desc>d</desc>
\t\t<favorite>true</favorite>
\t</folder>
</gameList>
"
    );

    // without anything unknown, an entry with only the default name is
    // still dropped (ES)
    env.write(
        "gamelist.xml",
        "<gameList><game><path>./b.nes</path><name>x</name></game></gameList>",
    );
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    let b = sys.get_root_folder().get_children_by_filename()["b.nes"].clone();
    b.metadata.borrow_mut().set("name", "b");
    update_gamelist(&sys);
    assert_eq!(
        fs::read_to_string(env.path("gamelist.xml")).unwrap(),
        "<?xml version=\"1.0\"?>\n<gameList />\n"
    );
}

#[test]
fn async_gamelist_writes_of_a_path_land_in_order() {
    let env = setup();
    env.touch("a.nes");
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    let a = sys.get_root_folder().get_children()[0].clone();
    settings::set_bool("AsyncFileIO", true);
    // a long entry first, then shorter ones: with writes racing, the
    // longer, older content could land last
    a.metadata.borrow_mut().set("desc", "x".repeat(1 << 20));
    update_gamelist(&sys);
    for i in 0..20 {
        a.metadata.borrow_mut().set("desc", "");
        a.metadata.borrow_mut().set("playcount", i.to_string());
        update_gamelist(&sys);
    }
    // a synchronous write waits for the pending ones too
    settings::set_bool("AsyncFileIO", false);
    a.metadata.borrow_mut().set("playcount", "99");
    update_gamelist(&sys);
    wait_for_gamelist_writes();
    // Batocera: a new gamelist is written next to the ROMs
    let dir = env.root.clone();
    assert_eq!(
        fs::read_to_string(format!("{dir}/gamelist.xml")).unwrap(),
        "<?xml version=\"1.0\"?>\n<gameList>\n\t<game>\n\t\t<path>./a.nes</path>\n\
         \t\t<name>a</name>\n\t\t<playcount>99</playcount>\n\t</game>\n</gameList>\n"
    );
    // no temporary file is left
    let mut files: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(files, ["a.nes", "gamelist.xml"]);
}

#[test]
fn gamelist_created_next_to_the_roms_on_exit() {
    let env = setup();
    env.touch("a.nes");
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    let a = sys.get_root_folder().get_children()[0].clone();
    a.metadata.borrow_mut().set("favorite", "true");

    // Batocera: next to the ROMs (ES: in the home folder)
    let path = env.path("gamelist.xml");
    assert_eq!(
        sys.get_gamelist_path(false),
        "/etc/emulationstation/gamelists/nes/gamelist.xml"
    );

    // "always" saves at every save point
    settings::set_string("SaveGamelistsMode", "always");
    sys.on_meta_data_save_point();
    assert_eq!(sys.get_gamelist_path(false), path);
    assert_eq!(sys.get_gamelist_path(true), path);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "<?xml version=\"1.0\"?>\n<gameList>\n\t<game>\n\t\t<path>./a.nes</path>\n\
         \t\t<name>a</name>\n\t\t<favorite>true</favorite>\n\t</game>\n</gameList>\n"
    );

    // "on exit": written when the system is deleted
    settings::set_string("SaveGamelistsMode", "on exit");
    a.metadata.borrow_mut().set("hidden", "true");
    sys.on_meta_data_save_point();
    assert!(!fs::read_to_string(&path).unwrap().contains("hidden"));
    with_system_vector(|v| v.push(sys.clone()));
    SystemData::delete_systems();
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("<hidden>true</hidden>")
    );
    assert!(system_vector().is_empty());
    // the root folder was deleted
    assert!(sys.get_root_folder().get_children().is_empty());
}

#[test]
fn sorts_match_es_comparators() {
    let env = setup();
    let games = [
        (
            "a.nes",
            "The Zelda",
            "",
            "0.5",
            "2",
            "Action",
            "19870101T000000",
            "3",
        ),
        (
            "b.nes",
            "alpha",
            "",
            "0.9",
            "1",
            "rpg",
            "19900101T000000",
            "0",
        ),
        ("c.nes", "Beta", "Aaa", "0.5", "4", "Action", "", "10"),
        ("d.nes", "A Game", "", "", "x", "", "19870101T000000", "3"),
        (
            "e.nes",
            "an apple",
            "",
            "nan",
            "2",
            "RPG",
            "20000101T000000",
            "1",
        ),
    ];
    let mut xml = String::from("<gameList>");
    for (file, name, sortname, rating, players, genre, date, playcount) in games {
        env.touch(file);
        xml += &format!(
            "<game><path>./{file}</path><name>{name}</name><sortname>{sortname}</sortname>\
             <rating>{rating}</rating><players>{players}</players><genre>{genre}</genre>\
             <releasedate>{date}</releasedate><lastplayed>{date}</lastplayed>\
             <playcount>{playcount}</playcount><developer>{genre}</developer>\
             <publisher>{name}</publisher></game>"
        );
    }
    env.touch("folder/f.nes");
    env.touch("folder/g.nes");
    xml +=
        "<folder><path>./folder</path><name>Middle</name><rating>0.7</rating></folder></gameList>";
    env.write("gamelist.xml", &xml);

    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    let root = sys.get_root_folder().clone();
    assert_eq!(
        child_names(&root),
        ["d.nes", "c.nes", "b.nes", "e.nes", "folder", "a.nes"]
    );

    for ignore_articles in [false, true] {
        settings::set_bool("IgnoreLeadingArticles", ignore_articles);
        for sort_type in &SORT_TYPES {
            // ES: std::stable_sort with the comparator on each comparison
            let kids: Vec<FileDataRef> = root.get_children().clone();
            let mut order: Vec<usize> = (0..kids.len()).collect();
            let cmp = sort_type.comparison_function;
            if !sort_type.ascending {
                order.reverse();
            }
            stable_sort(&mut order, &mut |a, b| cmp.compare(&kids[*a], &kids[*b]));
            if !sort_type.ascending {
                order.reverse();
            }
            let expected: Vec<FileDataRef> = order.iter().map(|&i| kids[i].clone()).collect();
            root.sort(sort_type);
            assert_eq!(
                child_names(&root),
                names(&expected),
                "{} (articles: {ignore_articles})",
                sort_type.description
            );
            assert_eq!(root.get_sort_description(), sort_type.description);
        }
    }

    settings::set_bool("IgnoreLeadingArticles", true);
    root.sort(&get_sort_type_from_string("name, ascending"));
    // "THE ZELDA" -> "ZELDA", "A GAME" -> "GAME", "AN APPLE" -> "APPLE"
    assert_eq!(
        child_names(&root),
        ["c.nes", "b.nes", "e.nes", "d.nes", "folder", "a.nes"]
    );
    root.sort(&get_sort_type_from_string("name, descending"));
    assert_eq!(
        child_names(&root),
        ["a.nes", "folder", "d.nes", "e.nes", "b.nes", "c.nes"]
    );
    let folder = root.get_children_by_filename()["folder"].clone();
    assert_eq!(child_names(&folder), ["g.nes", "f.nes"]);

    // ES quirk: the folder compares equal to every game, so libstdc++'s
    // merge sort leaves a (3) before c (10)
    root.sort(&get_sort_type_from_string("times played, descending"));
    assert_eq!(
        child_names(&root),
        ["a.nes", "folder", "c.nes", "d.nes", "e.nes", "b.nes"]
    );
    // unknown descriptions fall back to "name, ascending"
    assert_eq!(get_sort_type_from_string("bogus"), SORT_TYPES[0]);
}

#[test]
fn filter_index_and_ui_modes() {
    let env = setup();
    env.touch("a.nes");
    env.touch("b.nes");
    env.touch("sub/d.nes");
    env.touch("x.nes");
    env.write("gamelist.xml", GAMELIST);

    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    {
        let mut idx = sys.get_index().borrow_mut();
        idx.ensure_indexed();
        // Batocera's genres: indexed when a menu asks, not at load
        assert!(idx.all_index_keys(FilterIndexType::GenreFilter).is_empty());
        assert_eq!(idx.all_index_keys(FilterIndexType::PlayerFilter)["1"], 3);
        assert_eq!(idx.all_index_keys(FilterIndexType::PlayerFilter)["2"], 1);
        assert_eq!(
            idx.all_index_keys(FilterIndexType::RatingsFilter)["4 STARS"],
            1
        );
        assert_eq!(
            idx.all_index_keys(FilterIndexType::PubdevFilter)["NINTENDO"],
            1
        );
        assert_eq!(idx.all_index_keys(FilterIndexType::PubdevFilter)["RARE"], 1);
        // "unknown" publisher and developer: not indexed
        assert_eq!(idx.all_index_keys(FilterIndexType::PubdevFilter).len(), 2);
        assert_eq!(
            idx.all_index_keys(FilterIndexType::KidgameFilter)["TRUE"],
            1
        );
        assert_eq!(idx.all_index_keys(FilterIndexType::HiddenFilter)["TRUE"], 1);
        assert_eq!(
            idx.all_index_keys(FilterIndexType::FavoritesFilter)["FALSE"],
            3
        );
        idx.debug_print_indexes();
    }
    // Batocera: the hidden game (sub/d.nes) is displayed, and counted,
    // only with ShowHiddenFiles
    assert_eq!(sys.get_displayed_game_count(), 3);
    settings::set_bool("ShowHiddenFiles", true);
    assert_eq!(sys.get_displayed_game_count(), 4);
    settings::set_bool("ShowHiddenFiles", false);

    let root = sys.get_root_folder();
    let sub = root.get_children_by_filename()["sub"].clone();

    // genre filter: "Platform/Action" is Batocera's genre 10 (Action, the
    // last part naming a genre)
    sys.get_index().borrow_mut().ensure_extended_index(root);
    assert_eq!(
        sys.get_index()
            .borrow_mut()
            .counted()
            .all_index_keys(FilterIndexType::GenreFilter)
            .iter()
            .collect::<Vec<_>>(),
        [(&"10".to_owned(), &1)]
    );
    sys.get_index()
        .borrow_mut()
        .set_filter(FilterIndexType::GenreFilter, &["10".to_owned()]);
    assert_eq!(sys.get_displayed_game_count(), 1);
    assert!(!sys.get_index().borrow().show_file(&sub));
    // removing the game takes both keys out
    let b = root.get_children_by_filename()["b.nes"].clone();
    sys.get_index().borrow_mut().remove_from_index(&b);
    assert!(
        sys.get_index()
            .borrow_mut()
            .counted()
            .all_index_keys(FilterIndexType::GenreFilter)
            .is_empty()
    );
    sys.get_index().borrow_mut().add_to_index(&b);

    // kid mode: kid games only, folders shown when a child is
    assert!(ui_mode_controller::is_ui_mode_full());
    settings::set_string("UIMode", "Kid");
    sys.get_index().borrow_mut().reset_filters();
    // the UI mode controller keeps the mode it read until monitorUIMode()
    assert!(!sys.get_index().borrow().is_filtered());
    settings::set_bool("ForceKid", true);
    sys.get_index().borrow_mut().reset_filters();
    assert_eq!(
        names(&root.get_files_recursive(FileType::Game.mask(), true)),
        ["a.nes"]
    );
    assert!(!sys.get_index().borrow().show_file(&sub));

    // kiosk mode: hidden games are filtered out
    settings::set_bool("ForceKid", false);
    settings::set_bool("ForceKiosk", true);
    sys.get_index().borrow_mut().reset_filters();
    assert_eq!(
        names(&root.get_files_recursive(FileType::Game.mask(), true)),
        ["a.nes", "b.nes", "x.nes"]
    );
    assert!(!sys.get_index().borrow().show_file(&sub));
    // not visible in kiosk mode only because of the count
    assert!(sys.is_visible());

    settings::set_bool("ForceDisableFilters", true);
    sys.get_index().borrow_mut().reset_filters();
    assert!(!sys.get_index().borrow().is_filtered());
    settings::set_bool("ForceKiosk", false);

    // destroying a game removes it from its parent and from the index
    let d = sub.get_children()[0].clone();
    d.destroy();
    assert!(sub.get_children().is_empty());
    assert!(d.get_parent().is_none());
    assert!(
        !sys.get_index()
            .borrow_mut()
            .counted()
            .all_index_keys(FilterIndexType::HiddenFilter)
            .contains_key("TRUE")
    );
}

#[test]
fn collection_file_data() {
    let env = setup();
    env.touch("Mario (USA) [!].nes");
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    let game = sys.get_root_folder().get_children()[0].clone();
    game.metadata.borrow_mut().set("rating", "0.6");

    let coll_env = Rc::new(SystemEnvironmentData::default());
    let coll = SystemData::new("favorites", "Favorites", coll_env, "favorites", true);
    assert!(coll.is_collection());
    assert_eq!(coll.get_root_folder().get_path(), "favorites");
    assert!(coll.get_root_folder().get_children().is_empty());

    let entry = FileData::new_collection(&game, &coll);
    assert!(entry.is_collection_file_data());
    assert_eq!(entry.get_key(), entry.get_path());
    assert_eq!(game.get_key(), "Mario (USA) [!].nes");
    assert_eq!(entry.get_name(), "Mario [NES]");
    assert_eq!(entry.get_system_name(), "nes");
    assert!(Rc::ptr_eq(&entry.get_source_file_data(), &game));
    assert!(Rc::ptr_eq(&entry.get_system(), &coll));
    assert!(Rc::ptr_eq(
        entry.get_system_env_data(),
        sys.get_system_env_data()
    ));
    assert_eq!(entry.metadata.borrow().get("rating"), "0.6");
    // a clone of a clone points to the original
    let entry2 = FileData::new_collection(&entry, &coll);
    assert!(Rc::ptr_eq(&entry2.get_source_file_data(), &game));

    coll.get_root_folder().add_child(&entry);
    // same key: not added twice
    let same_key = FileData::new_collection(&game, &coll);
    coll.get_root_folder().add_child(&same_key);
    assert_eq!(coll.get_root_folder().get_children().len(), 1);
    assert!(same_key.get_parent().is_none());

    // the name is cached until refreshMetadata()
    game.metadata.borrow_mut().set("name", "Luigi (Europe)");
    settings::set_bool("CollectionsShowParenthesisData", true);
    assert_eq!(entry.get_name(), "Mario [NES]");
    entry.refresh_metadata();
    assert_eq!(entry.get_name(), "Luigi (Europe) [NES]");
    settings::set_bool("CollectionShowSystemInfo", false);
    entry.refresh_metadata();
    assert_eq!(entry.get_name(), "Luigi (Europe)");
    // a plain file ignores refreshMetadata()
    game.refresh_metadata();

    entry.destroy();
    assert!(coll.get_root_folder().get_children().is_empty());
    coll.destroy();
}

#[test]
fn media_paths() {
    let env = setup();
    env.touch("game.nes");
    env.touch("images/game-image.jpg");
    env.touch("images/game-marquee.png");
    env.touch("images/game-video.mp4");
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    let game = sys.get_root_folder().get_children()[0].clone();

    // ES quirk: getImagePath ignores LocalArt
    assert_eq!(game.get_image_path(), env.path("images/game-image.jpg"));
    assert_eq!(game.get_thumbnail_path(), "");
    assert_eq!(game.get_marquee_path(), "");
    assert_eq!(game.get_video_path(), "");
    settings::set_bool("LocalArt", true);
    assert_eq!(game.get_thumbnail_path(), env.path("images/game-image.jpg"));
    assert_eq!(game.get_marquee_path(), env.path("images/game-marquee.png"));
    assert_eq!(game.get_video_path(), env.path("images/game-video.mp4"));

    game.metadata.borrow_mut().set("image", "/i.png");
    assert_eq!(game.get_thumbnail_path(), "/i.png");
    game.metadata.borrow_mut().set("thumbnail", "/t.png");
    assert_eq!(game.get_thumbnail_path(), "/t.png");
    assert_eq!(game.get_image_path(), "/i.png");
    assert_eq!(game.get_sort_name(), "game");
    game.metadata.borrow_mut().set("sortname", "zz");
    assert_eq!(game.get_sort_name(), "zz");
}

#[test]
fn arcade_names_and_assets() {
    let env = setup();
    env.touch("sf2.zip");
    env.touch("neogeo.zip");
    let mut n = node("arcade", &env.root, ".zip");
    n.platform = "arcade".to_owned();
    let sys = SystemData::load_system(&n).unwrap();
    // the BIOS set is not added
    let root = sys.get_root_folder();
    assert_eq!(child_names(root), ["sf2.zip"]);
    let sf2 = root.get_children()[0].clone();
    assert_eq!(
        sf2.get_display_name(),
        "Street Fighter II: The World Warrior (World 910522)"
    );
    assert_eq!(sf2.get_clean_name(), "Street Fighter II: The World Warrior");
    assert_eq!(sf2.get_name(), sf2.get_display_name());
    assert!(!sf2.is_arcade_asset());
}

#[test]
fn launch_command_expansion_and_statistics() {
    let env = setup();
    env.touch("My Game (USA) [!].nes");
    let mut n = node("nes", &env.root, ".nes");
    n.command = "emu -L ~/core.so %ROM% --name %BASENAME% --raw \"%ROM_RAW%\" %ROM%".to_owned();
    let sys = SystemData::load_system(&n).unwrap();
    let game = sys.get_root_folder().get_children()[0].clone();
    let lc = game.launch_command();
    let escaped = format!("{}/My\\ Game\\ \\(USA\\)\\ \\[\\!\\].nes", env.root);
    assert_eq!(lc.rom, escaped);
    assert_eq!(lc.basename, "My Game (USA) [!]");
    assert_eq!(lc.name, "My Game (USA) [!]");
    assert_eq!(
        lc.command,
        format!(
            // (a bare %BASENAME%: its shell syntax escaped)
            "emu -L ~/core.so {escaped} --name My Game \\(USA\\) \\[\\!\\] --raw \"{}/My Game (USA) [!].nes\" {escaped}",
            env.root
        )
    );

    game.update_launch_statistics(0);
    game.update_launch_statistics(86400);
    let md = game.metadata.borrow();
    assert_eq!(md.get("playcount"), "2");
    assert_eq!(
        md.get("lastplayed"),
        crate::core::utils::time_util::DateTime::from_time(86400).get_iso_string()
    );
    assert!(md.was_changed());
}

#[test]
fn random_games_and_systems_navigation() {
    let env = setup();
    for f in ["a.nes", "b.nes", "c.nes"] {
        env.touch(&format!("nes/{f}"));
    }
    env.touch("snes/a.sfc");
    let nes = SystemData::load_system(&node("nes", &env.path("nes"), ".nes")).unwrap();
    let snes = SystemData::load_system(&node("snes", &env.path("snes"), ".sfc")).unwrap();
    let coll = SystemData::new(
        "custom",
        "Custom",
        Rc::new(SystemEnvironmentData::default()),
        "custom",
        true,
    );
    let favorites = SystemData::new(
        "favorites",
        "Favorites",
        Rc::new(SystemEnvironmentData::default()),
        "favorites",
        true,
    );

    // every game once per round
    let mut drawn: Vec<String> = (0..3)
        .map(|_| nes.get_random_game().unwrap().get_file_name())
        .collect();
    drawn.sort();
    assert_eq!(drawn, ["a.nes", "b.nes", "c.nes"]);
    assert!(nes.get_random_game().is_some());
    nes.set_shuffled_cache_dirty();

    assert!(SystemData::get_random_system().is_none());
    with_system_vector(|v| {
        v.extend([nes.clone(), coll.clone(), snes.clone(), favorites.clone()]);
    });
    let mut drawn: Vec<String> = (0..4)
        .map(|_| {
            SystemData::get_random_system()
                .unwrap()
                .get_name()
                .to_owned()
        })
        .collect();
    drawn.sort();
    assert_eq!(drawn, ["custom", "favorites", "nes", "snes"]);

    // empty collections are visible in full mode, favorites always
    assert!(coll.is_visible());
    assert!(Rc::ptr_eq(&nes.get_next(), &coll));
    assert!(Rc::ptr_eq(&favorites.get_next(), &nes));
    assert!(Rc::ptr_eq(&nes.get_prev(), &favorites));
    settings::set_bool("ForceKiosk", true);
    assert!(!coll.is_visible());
    assert!(favorites.is_visible());
    assert!(Rc::ptr_eq(&nes.get_next(), &snes));
    assert!(Rc::ptr_eq(&snes.get_prev(), &nes));
    settings::set_bool("ForceKiosk", false);

    // ES bug fixed: no visible system at all, the search stops (ES spins
    // forever) and stays on the system
    with_system_vector(|v| {
        v.clear();
        v.extend([nes.clone(), snes.clone()]);
    });
    nes.hidden.set(true);
    snes.hidden.set(true);
    assert!(Rc::ptr_eq(&nes.get_next(), &nes));
    assert!(Rc::ptr_eq(&snes.get_prev(), &snes));
    assert!(Rc::ptr_eq(&coll.get_next(), &nes));
    assert!(Rc::ptr_eq(&coll.get_prev(), &nes));
    nes.hidden.set(false);
    snes.hidden.set(false);

    // ES bug fixed: deleting the systems forgets the ones still to draw
    assert!(SystemData::get_random_system().is_some());
    SystemData::delete_systems();
    let gba = SystemData::new(
        "gba",
        "GBA",
        Rc::new(SystemEnvironmentData::default()),
        "gba",
        false,
    );
    with_system_vector(|v| v.push(gba.clone()));
    for _ in 0..3 {
        assert!(Rc::ptr_eq(&SystemData::get_random_system().unwrap(), &gba));
    }
    with_system_vector(Vec::clear);
}

#[test]
fn threaded_loading_keeps_file_order() {
    let env = setup();
    let mut systems = Vec::new();
    for i in 0..6 {
        env.touch(&format!("s{i}/game{i}.nes"));
        systems.push(node(&format!("s{i}"), &env.path(&format!("s{i}")), ".nes"));
    }
    systems.push(node("empty", &env.path("none"), ".nes"));
    // ES's one worker on two cores, Batocera's four
    for workers in [1, 4] {
        ThreadedLoader::start(systems.clone(), ThreadPool::with_threads(workers)).finish(false);
        let loaded = system_vector();
        let names: Vec<_> = loaded.iter().map(|s| s.get_name().to_owned()).collect();
        assert_eq!(names, ["s0", "s1", "s2", "s3", "s4", "s5"]);
        for (i, s) in loaded.iter().enumerate() {
            let game = s.get_root_folder().get_children()[0].clone();
            assert_eq!(game.get_file_name(), format!("game{i}.nes"));
            assert!(Rc::ptr_eq(&game.get_system(), s));
        }
        with_system_vector(Vec::clear);
    }
}

/// What a load gave: each system's name and full name, then its tree
/// (every file's type, path and metadata), in order.
fn loaded_state() -> Vec<String> {
    fn walk(folder: &FileData, out: &mut Vec<String>) {
        for child in folder.get_children().iter() {
            let md = child.metadata.borrow();
            let values: Vec<String> = md
                .get_mdd()
                .iter()
                .map(|decl| format!("{}={}", decl.key, md.get(decl.key)))
                .chain(
                    md.sparse_values()
                        .map(|(decl, value)| format!("{}={value}", decl.key)),
                )
                .collect();
            out.push(format!(
                "  {:?} {} [{}]",
                child.get_type(),
                child.get_path(),
                values.join(", ")
            ));
            drop(md);
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    for system in system_vector() {
        out.push(format!(
            "{} ({})",
            system.get_name(),
            system.get_full_name()
        ));
        walk(system.get_root_folder(), &mut out);
    }
    out
}

/// Batocera's pool: however many workers load the systems, the systems come
/// in file order with the same games and metadata, and the log reads the
/// same, system after system (the lines without their time), the arcade
/// databases read once included.
#[test]
fn parallel_loading_matches_one_worker() {
    let env = setup();
    let mut systems = Vec::new();
    for i in 0..10 {
        let name = format!("s{i}");
        let mut entries = String::new();
        for g in 0..40 {
            env.touch(&format!("{name}/game {g}.nes"));
            let _ = write!(
                entries,
                "<game><path>./game {g}.nes</path><name>Game {i}-{g}</name>\
                 <desc>Text {g}</desc><rating>0.{}</rating></game>",
                g % 10
            );
        }
        // a listed game that is not there: a warning in the log
        entries += "<game><path>./missing.nes</path><name>Missing</name></game>";
        env.write(
            &format!("{name}/gamelist.xml"),
            &format!("<?xml version=\"1.0\"?>\n<gameList>{entries}</gameList>\n"),
        );
        systems.push(node(&name, &env.path(&name), ".nes"));
    }
    // a broken gamelist (an error), an empty system (a warning)
    env.touch("broken/a.nes");
    env.write("broken/gamelist.xml", "<gameList><game>");
    systems.insert(3, node("broken", &env.path("broken"), ".nes"));
    systems.insert(6, node("empty", &env.path("none"), ".nes"));
    // two systems asking for the arcade names: the databases are read by
    // whichever worker asks first, and logged with the first system
    for (at, name) in [(2, "mame"), (8, "fbneo")] {
        env.touch(&format!("{name}/sf2.zip"));
        env.touch(&format!("{name}/pacman.zip"));
        let mut arcade = node(name, &env.path(name), ".zip");
        arcade.platform = "arcade".to_owned();
        systems.insert(at, arcade);
    }
    // the gamelists are only read
    settings::set_string("SaveGamelistsMode", "never");

    crate::core::log::open();
    let log_path = crate::core::log::get_log_path();
    let roms = env.path("");
    let read_log = || {
        crate::core::log::flush();
        let text = fs::read_to_string(&log_path).unwrap();
        // the lines without their time ("Mon dd hh:mm:ss "); the loader's
        // only: tests that touch no shared state (HTTP requests) run
        // meanwhile and log to the same file
        text.lines()
            .map(|l| l.get(16..).unwrap_or(l))
            .filter(|l| {
                l.contains(&roms)
                    || l.contains("/resources/mame")
                    || l.contains("System \"")
                    || *l == "mismatch"
            })
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };

    let mut reference: Option<(Vec<String>, Vec<String>)> = None;
    for workers in [1, 4, 8, 4, 8] {
        crate::core::mame_names::deinit();
        let before = read_log().len();
        ThreadedLoader::start(systems.clone(), ThreadPool::with_threads(workers)).finish(false);
        let state = loaded_state();
        let log = read_log()[before..].to_vec();
        SystemData::delete_systems();
        match &reference {
            None => {
                assert!(state.iter().any(|l| l.contains("name=Game 9-39")));
                assert!(log.iter().any(|l| l.contains("missing.nes")), "{log:?}");
                // the arcade names' databases, read once for both systems
                assert!(
                    log.iter()
                        .any(|l| l.contains("Parsing XML file") && l.contains("mame")),
                    "{log:?}"
                );
                reference = Some((state, log));
            }
            Some((state1, log1)) => {
                assert_eq!(&state, state1, "{workers} workers");
                assert_eq!(&log, log1, "{workers} workers");
            }
        }
    }
    crate::core::log::close();
    with_system_vector(Vec::clear);
}

#[test]
fn load_config_errors_and_example() {
    let env = setup();
    let path = format!("{}/.emulationstation/es_systems.cfg", env.home);
    assert_eq!(SystemData::get_config_path(true), path);

    SystemData::write_example_config(&path);
    // exists() caches its answers: only asked once the file is there
    assert_eq!(SystemData::get_config_path(false), path);
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with(
        "<!-- This is the MiSTerStation Systems configuration file.\n\
         All systems must be contained within the <systemList> tag.-->\n\n<systemList>\n"
    ));
    assert!(text.contains(
        "\t\t<!-- A list of extensions to search for, delimited by any of the whitespace \
         characters (\", \\r\\n\\t\").\n"
    ));
    assert!(text.ends_with("\t\t<theme>nes</theme>\n\t</system>\n</systemList>\n"));
    // the example config is valid and declares one system
    let systems = read_config(&path).unwrap();
    assert_eq!(systems.len(), 1);
    assert_eq!(systems[0].fullname, "Nintendo Entertainment System");
    assert_eq!(systems[0].theme.as_deref(), Some("nes"));

    fs::write(&path, "<systemList><system></system>").unwrap();
    assert!(!SystemData::load_config(false));
    fs::write(&path, "<other/>").unwrap();
    assert!(!SystemData::load_config(false));
}

#[test]
fn load_config_writes_the_example_when_missing() {
    let env = setup();
    // the exists() cache only knows paths it was asked about: use a
    // fresh home with no es_systems.cfg
    let path = format!("{}/.emulationstation/es_systems.cfg", env.home);
    if fs::metadata("/etc/emulationstation/es_systems.cfg").is_ok() {
        return;
    }
    assert!(!SystemData::load_config(false));
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("<name>nes</name>")
    );
}

/// MiSTerStation's own systems borrow the arcade theme of a set that has
/// nothing for them; the others stay without a theme, as in ES.
#[test]
fn own_systems_borrow_a_theme() {
    let env = setup();
    env.touch("a.nes");
    let write = |rel: &str| {
        let path = format!("{}/.emulationstation/themes/{rel}/theme.xml", env.home);
        fs::create_dir_all(std::path::Path::new(&path).parent().unwrap()).unwrap();
        fs::write(
            path,
            "<theme><formatVersion>6</formatVersion><view name=\"system\">\
             <text name=\"t\"><text>${system.fullName}/${system.theme}</text></text>\
             <text name=\"title\" extra=\"true\"><text>ARCADE</text></text>\
             </view></theme>",
        )
        .unwrap();
    };
    // three theme sets
    for theme in ["a/mame", "b/arcade", "b/mame", "c/arcade", "c/mistercores"] {
        write(theme);
    }
    let text = |sys: &SystemData, set: &str, name: &str| {
        settings::set_string("ThemeSet", set);
        sys.load_theme();
        let theme = sys.get_theme();
        let element = theme.get_element("system", name, "text");
        element.map(|e| e.get_string("text").to_owned())
    };
    let cores = SystemData::load_system(&node("mistercores", &env.root, ".nes")).unwrap();
    let nes = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(text(&cores, "a", "t"), some("mistercores full/mame"));
    assert_eq!(text(&cores, "b", "t"), some("mistercores full/arcade"));
    assert!(cores.borrows_theme());
    // the borrowed system's name gives way to the system's own
    assert_eq!(text(&cores, "b", "title"), some("mistercores full"));
    // the set's own theme comes first
    assert_eq!(text(&cores, "c", "t"), some("mistercores full/mistercores"));
    assert_eq!(text(&cores, "c", "title"), some("ARCADE"));
    assert!(!cores.borrows_theme());
    // the other systems borrow nothing
    assert_eq!(text(&nes, "b", "t"), None);
    assert!(!nes.borrows_theme());
}

#[test]
fn local_theme_with_system_variables() {
    let env = setup();
    env.touch("a.nes");
    env.write(
        "theme.xml",
        "<theme><formatVersion>6</formatVersion><view name=\"system\">\
         <text name=\"t\"><text>${system.fullName}/${system.theme}</text></text></view></theme>",
    );
    let mut n = node("nes", &env.root, ".nes");
    n.theme = Some("famicom".to_owned());
    let sys = SystemData::load_system(&n).unwrap();
    assert_eq!(sys.get_theme_path(), env.path("theme.xml"));
    let theme = sys.get_theme();
    assert_eq!(
        theme
            .get_element("system", "t", "text")
            .unwrap()
            .get_string("text"),
        "nes full/famicom"
    );

    // a broken theme leaves an empty theme
    env.write("theme.xml", "<theme></theme>");
    sys.load_theme();
    assert!(!sys.get_theme().has_view("system"));
}

#[test]
fn mister_spec_is_kept_on_the_system() {
    let env = setup();
    env.touch("a.nes");
    let cfg = format!("{}/es_systems.cfg", env.home);
    fs::write(
        &cfg,
        format!(
            "<systemList><system><name>nes</name><path>{}</path><extension>.nes</extension>\
             <command>mister</command><mister rbf=\"_Console/NES\" folder=\"NES\">\
             <slot ext=\".nes\" type=\"f\" index=\"1\" delay=\"2\"/></mister></system></systemList>",
            env.root
        ),
    )
    .unwrap();
    let systems = read_config(&cfg).unwrap();
    let sys = SystemData::load_system(&systems[0]).unwrap();
    let spec = sys.get_mister_spec().unwrap();
    assert_eq!(spec.rbf.as_deref(), Some("_Console/NES"));
    assert_eq!(spec.folders, ["NES"]);
    assert_eq!(spec.slots.len(), 1);
    // the files share the environment, and so the spec
    let game = sys.get_root_folder().get_children()[0].clone();
    assert!(game.get_system_env_data().mister.is_some());
    assert_eq!(game.launch_command().command, "mister");
}

/// The `neogeo` system of the shipped `es_systems.cfg` (`<slot
/// romsets="1">`) on the test's ROM folder.
fn neogeo_romsets_system(env: &Env) -> Vec<SystemNode> {
    let cfg = format!("{}/es_systems.cfg", env.home);
    fs::write(
        &cfg,
        format!(
            "<systemList><system><name>neogeo</name><path>{}</path><extension>.neo .NEO</extension>\
             <command>mister</command><platform>neogeo</platform>\
             <mister rbf=\"_Console/NeoGeo\" folder=\"NEOGEO\">\
             <slot ext=\".neo\" type=\"f\" index=\"1\" delay=\"1\" romsets=\"1\"/></mister></system></systemList>",
            env.root
        ),
    )
    .unwrap();
    read_config(&cfg).unwrap()
}

/// The file names of a folder's children, sorted.
fn sorted_child_names(folder: &FileData) -> Vec<String> {
    let mut v = child_names(folder);
    v.sort();
    v
}

/// MiSTerStation (Neo Geo ROM sets): the scan of a system whose `<slot>`
/// loads ROM sets lists the zips and folders the core's `romsets.xml`
/// names as games titled by it, as Main_MiSTer's file browser does
/// (`ScanDirectory` with `SCANO_NEOGEO`, `neogeo_get_altname`).
#[test]
fn neogeo_rom_sets_are_games() {
    let env = setup();
    env.write(
        "romsets.xml",
        r#"<romsets>
            <romset name="mslug" altname="Metal Slug"/>
            <romset name="burningfh,brningfh" altname="Burning Fight (US)"/>
            <romset name="aof" altname="Art of Fighting"/>
            <romset name="secret" altname="Secret" hide="1"/>
            <romset name="2020bb" altname="2020 Super Baseball"/>
            <romset name="untitled"/>
            <romset name="neogeo" altname="BIOS"/>
           </romsets>"#,
    );
    // zipped sets (MAME), a set folder (Darksoft), a .neo
    env.touch("mslug.zip");
    env.touch("brningfh.ZIP");
    env.touch("untitled.zip");
    env.touch("aof/prom");
    env.touch("aof/crom0");
    env.touch("blazstar.neo");
    // hidden, not named, the BIOS set (an arcade asset, as ES skips it)
    env.touch("secret.zip");
    env.touch("unknown.zip");
    env.touch("neogeo.zip");
    env.touch("000-lo.lo");
    // a folder of sets (the home catalogue), a set folder by its own
    // romset.xml (its files never listed), an empty one
    env.touch("Sports/2020bb.zip");
    env.touch("Sports/kof99/prom");
    env.touch("Sports/kof99/sub/x.neo");
    env.write(
        "Sports/kof99/romset.xml",
        r#"<romset name="kof99" altname="KOF 99"/>"#,
    );
    env.touch("Sports/notaset/readme.txt");
    // a folder with its own catalogue (replacing the home one)
    env.write(
        "Mine/romsets.xml",
        r#"<romsets><romset name="mine" altname="My set"/></romsets>"#,
    );
    env.touch("Mine/mine.zip");
    env.touch("Mine/mslug.zip");
    env.write(
        "gamelist.xml",
        "<gameList>\
         <game><path>./aof</path><name>AOF from the gamelist</name></game>\
         <game><path>./unknown.zip</path><name>Not a set</name></game>\
         <game><path>./secret.zip</path><name>Hidden set</name></game>\
         </gameList>",
    );
    let systems = neogeo_romsets_system(&env);
    let sys = SystemData::load_system(&systems[0]).unwrap();
    let root = sys.get_root_folder();
    assert_eq!(
        sorted_child_names(root),
        [
            "Mine",
            "Sports",
            "aof",
            "blazstar.neo",
            "brningfh.ZIP",
            "mslug.zip",
            "untitled.zip"
        ]
    );
    let by_name = root.get_children_by_filename();
    let name = |f: &FileDataRef| f.metadata.borrow().get("name").to_owned();
    let game = |f: &FileDataRef| f.get_type() == FileType::Game;
    // the catalogue's title (a later name after it); the gamelist's wins
    assert_eq!(name(&by_name["mslug.zip"]), "Metal Slug");
    assert_eq!(
        name(&by_name["brningfh.ZIP"]),
        "Burning Fight (US) (brningfh)"
    );
    assert!(game(&by_name["aof"]));
    assert_eq!(name(&by_name["aof"]), "AOF from the gamelist");
    assert!(by_name["aof"].get_children().is_empty());
    // no altname: ES's name (MAME names), not Main's "No name"
    assert_eq!(name(&by_name["untitled.zip"]), "untitled");
    // the catalogue names are defaults: nothing to save
    assert!(!by_name["mslug.zip"].metadata.borrow().was_changed());

    let sports = by_name["Sports"].clone();
    assert!(!game(&sports));
    assert_eq!(sorted_child_names(&sports), ["2020bb.zip", "kof99"]);
    let kof = sports.get_children_by_filename()["kof99"].clone();
    assert!(game(&kof));
    assert_eq!(name(&kof), "KOF 99");
    assert!(kof.is_listed());

    let mine = by_name["Mine"].clone();
    assert_eq!(child_names(&mine), ["mine.zip"]);
    assert_eq!(name(&mine.get_children()[0]), "My set");

    assert_eq!(sys.get_game_count(), 8);
}

/// Neo Geo ROM sets: a system without `romsets="1"` keeps ES's rules
/// (`.neo` files only); with `ParseGamelistOnly` (no scan), a zip or a
/// name without extension of the gamelist is trusted, no catalogue read.
#[test]
fn neogeo_rom_sets_without_the_slot_or_the_scan() {
    let env = setup();
    env.write(
        "romsets.xml",
        r#"<romsets><romset name="mslug" altname="Metal Slug"/></romsets>"#,
    );
    env.touch("mslug.zip");
    env.touch("aof/prom");
    env.touch("blazstar.neo");
    env.write(
        "gamelist.xml",
        "<gameList>\
         <game><path>./mslug.zip</path><name>MS</name></game>\
         <game><path>./aof</path><name>AOF</name></game>\
         <game><path>./readme.txt</path><name>Not a game</name></game>\
         </gameList>",
    );
    let n = node("neogeo2", &env.root, ".neo");
    let sys = SystemData::load_system(&n).unwrap();
    assert_eq!(sorted_child_names(sys.get_root_folder()), ["blazstar.neo"]);

    settings::set_bool("ParseGamelistOnly", true);
    let systems = neogeo_romsets_system(&env);
    let sys = SystemData::load_system(&systems[0]).unwrap();
    assert_eq!(
        sorted_child_names(sys.get_root_folder()),
        ["aof", "mslug.zip"]
    );
}

/// The Neo Geo MVS system (`neogeomvs`): the folder, catalogue and core of
/// `neogeo`, its own launch option. Both list the same `.neo` files and
/// ROM sets, titled by the catalogue, and read the folder's gamelist.
#[test]
fn neogeo_mvs_shares_the_neogeo_folder() {
    let env = setup();
    env.write(
        "romsets.xml",
        r#"<romsets><romset name="mslug" altname="Metal Slug"/>
           <romset name="garou" altname="Garou - Mark of the Wolves"/></romsets>"#,
    );
    env.touch("mslug.zip");
    env.touch("garou/prom");
    env.touch("blazstar.neo");
    env.touch("unknown.zip");
    env.write(
        "gamelist.xml",
        "<gameList><game><path>./blazstar.neo</path><name>Blazing Star</name></game></gameList>",
    );
    let system = |name: &str, mode: &str| {
        format!(
            "<system><name>{name}</name><path>{}</path><extension>.neo .NEO</extension>\
             <command>mister</command><platform>neogeo</platform><theme>neogeo</theme>\
             <mister rbf=\"_Console/NeoGeo\" folder=\"NEOGEO\">\
             <slot ext=\".neo\" type=\"f\" index=\"1\" delay=\"1\" romsets=\"1\"/>\
             <option name=\"System Type\" value=\"{mode}\"/></mister></system>",
            env.root
        )
    };
    let cfg = format!("{}/es_systems.cfg", env.home);
    fs::write(
        &cfg,
        format!(
            "<systemList>{}{}</systemList>",
            system("neogeo", "Console(AES)"),
            system("neogeomvs", "Arcade(MVS)")
        ),
    )
    .unwrap();
    let nodes = read_config(&cfg).unwrap();
    let titles = |sys: &SystemDataRef| {
        let mut v: Vec<(String, String)> = sys
            .get_root_folder()
            .get_children()
            .iter()
            .map(|f| {
                (
                    f.get_path().rsplit('/').next().unwrap().to_owned(),
                    f.metadata.borrow().get("name").to_owned(),
                )
            })
            .collect();
        v.sort();
        v
    };
    let aes = SystemData::load_system(&nodes[0]).unwrap();
    let mvs = SystemData::load_system(&nodes[1]).unwrap();
    assert_eq!(mvs.get_name(), "neogeomvs");
    assert_eq!(mvs.get_theme_folder(), "neogeo");
    assert_eq!(
        titles(&mvs),
        [
            ("blazstar.neo".to_owned(), "Blazing Star".to_owned()),
            ("garou".to_owned(), "Garou - Mark of the Wolves".to_owned()),
            ("mslug.zip".to_owned(), "Metal Slug".to_owned()),
        ]
    );
    assert_eq!(titles(&aes), titles(&mvs));
    assert_eq!(aes.get_gamelist_path(false), mvs.get_gamelist_path(false));
    let option = |sys: &SystemDataRef| {
        let spec = sys.get_system_env_data().mister.clone().unwrap();
        spec.options[0].value.clone()
    };
    assert_eq!(option(&aes), "Console(AES)");
    assert_eq!(option(&mvs), "Arcade(MVS)");
}

/// MiSTerStation (`browse="main"`): a fake MiSTer card (`env.root` as
/// `/media/fat`) through the shipped `mistercores` and `misterfavorites`
/// systems and `arcade`, as Main_MiSTer's Cores menu lists it: only `_`
/// folders (the top ones of other systems left to them), no menu core,
/// Main's names (`names.txt` at the root), the favorites' links listed and
/// their `cores` link never; gamelists kept in the home folder.
/// The fake card and the three systems, Main's browsers assigned.
fn main_card_systems(env: &Env) -> Vec<SystemNode> {
    for f in [
        "menu.rbf",
        "menu_20240101.rbf",
        "MiSTer",
        "games/NES/stray.rbf",
        "_Console/NES_20240101.rbf",
        "_Console/SNES_20240101.rbf",
        "_Console/Atari 2600.mgl",
        "_Console/readme.txt",
        "_Console/plain/hidden.rbf",
        "_Computer/AtariST_20231201.rbf",
        "_Computer/_Old/AtariST_20200101.rbf",
        "_Arcade/Pac.mra",
        "_Arcade/Gun.mgl",
        "_Arcade/cores/Arcade-Pacman_20240101.rbf",
        "_DOS Games/Doom.mgl",
        "_@Favorites/Zelda.mgl",
        "_@Favorites/_RPG/Final Fantasy.mgl",
        "_@Favorites/Plain/Hidden.mgl",
        "_@Favorites/cores/Arcade-Pacman_20240101.rbf",
    ] {
        env.touch(f);
    }
    env.mkdir("_Empty");
    symlink(
        env.path("_Arcade/Pac.mra"),
        env.path("_@Favorites/Pac-Man.mra"),
    )
    .unwrap();
    env.write(
        "names.txt",
        "SNES: Super Nintendo\nNES:   Nintendo Entertainment System  \r\n",
    );
    let cfg = write_cfg(
        env,
        "es_systems.cfg",
        &format!(
            "<systemList>\
             <system><name>arcade</name><path>{0}/_Arcade</path><extension>.mra .mgl</extension>\
             <command>mister</command><platform>arcade</platform>\
             <mister mode=\"direct\" folder=\"_Arcade\"/></system>\
             <system><name>misterfavorites</name><path>{0}/_@Favorites</path>\
             <extension>.mgl .mra .rbf</extension><command>mister</command><platform>ignore</platform>\
             <mister mode=\"direct\" browse=\"main\"/></system>\
             <system><name>mistercores</name><path>{0}</path>\
             <extension>.rbf .RBF .mra .mgl</extension><command>mister</command><platform>ignore</platform>\
             <mister mode=\"direct\" browse=\"main\"/></system>\
             </systemList>",
            env.root
        ),
    );
    let mut systems = read_config(&cfg).unwrap();
    assign_main_browsers(&mut systems);
    systems
}

#[test]
fn main_cores_menu_systems_skip_other_systems_folders() {
    let env = setup();
    let systems = main_card_systems(&env);
    let skip = |i: usize| {
        systems[i]
            .mister
            .as_ref()
            .unwrap()
            .browse
            .clone()
            .map(|b| b.skip)
    };
    assert_eq!(skip(0), None);
    assert_eq!(skip(1), Some(Vec::new()));
    assert_eq!(
        skip(2),
        Some(vec!["_Arcade".to_owned(), "_@Favorites".to_owned()])
    );
}

#[test]
fn main_cores_menu_system() {
    let env = setup();
    let systems = main_card_systems(&env);
    let name = |f: &FileDataRef| f.metadata.borrow().get("name").to_owned();
    let cores = SystemData::load_system(&systems[2]).unwrap();
    let root = cores.get_root_folder();
    assert_eq!(
        sorted_child_names(root),
        ["_Computer", "_Console", "_DOS Games"]
    );
    let by_name = root.get_children_by_filename();
    let console = by_name["_Console"].clone();
    assert_eq!(name(&console), "Console");
    assert_eq!(
        sorted_child_names(&console),
        ["Atari 2600.mgl", "NES_20240101.rbf", "SNES_20240101.rbf"]
    );
    let in_console = console.get_children_by_filename();
    assert_eq!(
        name(&in_console["NES_20240101.rbf"]),
        "Nintendo Entertainment System"
    );
    assert_eq!(name(&in_console["SNES_20240101.rbf"]), "Super Nintendo");
    assert_eq!(name(&in_console["Atari 2600.mgl"]), "Atari 2600");
    // Main's names are defaults: nothing to save
    assert!(
        !in_console["NES_20240101.rbf"]
            .metadata
            .borrow()
            .was_changed()
    );
    let computer = by_name["_Computer"].clone();
    assert_eq!(
        sorted_child_names(&computer),
        ["AtariST_20231201.rbf", "_Old"]
    );
    assert_eq!(name(&computer.get_children_by_filename()["_Old"]), "Old");
    assert_eq!(name(&by_name["_DOS Games"]), "DOS Games");
    assert_eq!(cores.get_game_count(), 6);
    // the gamelist is written to the home folder, not to the card's root
    assert_eq!(
        cores.get_gamelist_path(true),
        format!(
            "{}/.emulationstation/gamelists/mistercores/gamelist.xml",
            env.home
        )
    );
    assert!(!std::path::Path::new(&env.path("gamelist.xml")).exists());
}

/// Main's favorites: the MGLs and links, `_` folders only; the arcade
/// system keeps ES's rules, `_Arcade`'s MGLs listed, its gamelist next to
/// its games (Batocera).
#[test]
fn main_favorites_and_arcade_systems() {
    let env = setup();
    let systems = main_card_systems(&env);
    let name = |f: &FileDataRef| f.metadata.borrow().get("name").to_owned();
    let favorites = SystemData::load_system(&systems[1]).unwrap();
    let root = favorites.get_root_folder();
    assert_eq!(
        sorted_child_names(root),
        ["Pac-Man.mra", "Zelda.mgl", "_RPG"]
    );
    let by_name = root.get_children_by_filename();
    assert_eq!(name(&by_name["Pac-Man.mra"]), "Pac-Man");
    assert_eq!(name(&by_name["_RPG"]), "RPG");
    assert_eq!(name(&by_name["_RPG"].get_children()[0]), "Final Fantasy");
    assert_eq!(
        favorites.get_gamelist_path(true),
        format!(
            "{}/.emulationstation/gamelists/misterfavorites/gamelist.xml",
            env.home
        )
    );

    let arcade = SystemData::load_system(&systems[0]).unwrap();
    assert_eq!(
        sorted_child_names(arcade.get_root_folder()),
        ["Gun.mgl", "Pac.mra"]
    );
    assert_eq!(
        arcade.get_gamelist_path(true),
        env.path("_Arcade/gamelist.xml")
    );
}

// Batocera's system model ------------------------------------------------------

/// Writes `~/.emulationstation/<file>` and returns its path.
fn write_cfg(env: &Env, file: &str, text: &str) -> String {
    let path = format!("{}/.emulationstation/{file}", env.home);
    fs::write(&path, text).unwrap();
    path
}

#[test]
fn batocera_system_elements() {
    let env = setup();
    let cfg = write_cfg(
        &env,
        "es_systems.cfg",
        "<systemList><system><name>snes</name><fullname>Super</fullname><path>/r/snes</path>\
         <extension>.sfc,.SMC</extension><command>c</command><platform>SNES</platform>\
         <manufacturer>Nintendo</manufacturer><release>1990</release><hardware>console</hardware>\
         <group>nintendo</group>\
         <emulators>\
           <emulator name=\"libretro\" incompatible_extensions=\".Zip .zip\">\
             <cores><core>snes9x</core><core default=\"true\" netplay=\"true\">bsnes</core></cores>\
           </emulator>\
           <emulator name=\"mister\" command=\"mister %ROM%\">\
             <cores><core command=\"other %ROM%\">snes</core></cores>\
           </emulator>\
         </emulators></system>\
         <system><name>nes</name><release>soon</release>\
           <emulator name=\"direct\"><core>fceumm</core></emulator></system></systemList>",
    );
    let systems = read_config(&cfg).unwrap();
    let snes = &systems[0];
    assert_eq!(snes.metadata.manufacturer, "Nintendo");
    assert_eq!(snes.metadata.release_year, 1990);
    assert_eq!(snes.metadata.hardware_type, "console");
    assert_eq!(snes.group, "nintendo");
    assert_eq!(snes.emulators.len(), 2);
    let libretro = &snes.emulators[0];
    assert_eq!(libretro.name, "libretro");
    assert_eq!(libretro.incompatible_extensions, [".zip"]);
    assert_eq!(libretro.cores[1].name, "bsnes");
    assert!(libretro.cores[1].is_default && libretro.cores[1].netplay);
    assert!(!libretro.cores[0].is_default);
    assert_eq!(snes.emulators[1].custom_command_line, "mister %ROM%");
    assert_eq!(
        snes.emulators[1].cores[0].custom_command_line,
        "other %ROM%"
    );
    // <emulator> directly in <system>, <core> directly in <emulator>
    assert_eq!(systems[1].emulators[0].cores[0].name, "fceumm");
    assert_eq!(systems[1].metadata.release_year, 0);
    // an ES system has none of them
    let es = write_cfg(
        &env,
        "es_systems.cfg",
        "<systemList><system><name>x</name></system></systemList>",
    );
    let systems = read_config(&es).unwrap();
    assert!(systems[0].emulators.is_empty());
    assert!(systems[0].metadata.is_empty());
}

#[test]
fn emulator_and_core_resolution() {
    let env = setup();
    env.touch("snes/a.sfc");
    let cfg = write_cfg(
        &env,
        "es_systems.cfg",
        &format!(
            "<systemList><system><name>snes</name><path>{}/snes</path><extension>.sfc</extension>\
             <command>default %ROM%</command><emulators>\
             <emulator name=\"libretro\"><cores><core>snes9x</core>\
             <core default=\"true\">bsnes</core></cores></emulator>\
             <emulator name=\"mister\" command=\"mister %ROM%\"><cores>\
             <core command=\"core %ROM%\">snes</core><core>other</core></cores></emulator>\
             </emulators></system></systemList>",
            env.root
        ),
    );
    let sys = SystemData::load_system(&read_config(&cfg).unwrap()[0]).unwrap();
    assert_eq!(sys.get_default_emulator(), "libretro");
    assert_eq!(sys.get_default_core(""), "bsnes");
    assert_eq!(sys.get_default_core("mister"), "snes");
    assert_eq!(sys.get_emulator(true), "libretro");
    assert_eq!(sys.get_emulator(false), "");
    assert_eq!(sys.get_core(true), "bsnes");
    assert_eq!(sys.get_core(false), "");
    assert!(sys.has_emulator_selection());
    assert_eq!(sys.get_core_names("mister"), ["snes", "other"]);
    assert_eq!(sys.get_launch_command("mister", "snes"), "core %ROM%");
    assert_eq!(sys.get_launch_command("mister", "other"), "mister %ROM%");
    assert_eq!(sys.get_launch_command("libretro", "bsnes"), "default %ROM%");
    assert_eq!(sys.get_launch_command("none", ""), "default %ROM%");

    // the user's choices (system_conf)
    system_conf::set("snes.emulator", "mister");
    assert_eq!(sys.get_emulator(false), "mister");
    assert_eq!(sys.get_core(true), "snes");
    system_conf::set("snes.core", "other");
    assert_eq!(sys.get_core(true), "other");
    // a core of another emulator is not taken
    system_conf::set("snes.core", "bsnes");
    assert_eq!(sys.get_core(true), "snes");
    // an unknown emulator falls back to the default
    system_conf::set("snes.emulator", "bogus");
    assert_eq!(sys.get_emulator(true), "libretro");
    assert_eq!(sys.get_core(true), "bsnes");
    system_conf::set("snes.emulator", "");
    system_conf::set("snes.core", "");

    // without <emulators>: ES's command, no choice
    let plain = SystemData::load_system(&node("snes", &env.path("snes"), ".sfc")).unwrap();
    assert_eq!(plain.get_emulator(true), "");
    assert_eq!(plain.get_core(true), "");
    assert!(!plain.has_emulator_selection());
    assert_eq!(plain.get_launch_command("", ""), "emu %ROM%");
    assert!(plain.is_current_feature_supported(custom_features::Flags::AUTOSAVE));
    assert!(!sys.is_current_feature_supported(custom_features::Flags::AUTOSAVE));
}

#[test]
fn features_from_es_features_cfg() {
    let env = setup();
    env.touch("snes/a.sfc");
    let cfg = write_cfg(
        &env,
        "es_systems.cfg",
        &format!(
            "<systemList><system><name>snes</name><path>{}/snes</path><extension>.sfc</extension>\
             <command>c %NETPLAY%</command><emulators>\
             <emulator name=\"libretro\"><cores><core default=\"true\">bsnes</core>\
             <core netplay=\"true\">snes9x</core></cores></emulator>\
             </emulators></system></systemList>",
            env.root
        ),
    );
    let node = read_config(&cfg).unwrap().remove(0);

    // without es_features.cfg: the attribute, no feature with emulators
    custom_features::invalidate();
    let sys = SystemData::load_system(&node).unwrap();
    assert!(sys.is_netplay_supported());
    assert!(!sys.is_current_feature_supported(custom_features::Flags::AUTOSAVE));

    // with it: the cores' features only
    write_cfg(
        &env,
        "es_features.cfg",
        "<features><emulator name=\"libretro\"><cores>\
         <core name=\"bsnes\" features=\"autosave, cheevos\"/>\
         <core name=\"snes9x\"/></cores></emulator></features>",
    );
    custom_features::invalidate();
    let sys = SystemData::load_system(&node).unwrap();
    assert!(!sys.is_netplay_supported());
    assert!(sys.is_cheevos_supported());
    assert!(sys.is_current_feature_supported(custom_features::Flags::AUTOSAVE));
    system_conf::set("snes.core", "snes9x");
    assert!(!sys.is_current_feature_supported(custom_features::Flags::AUTOSAVE));
    system_conf::set("snes.core", "");
    fs::remove_file(format!("{}/.emulationstation/es_features.cfg", env.home)).unwrap();
    custom_features::invalidate();
}

#[test]
fn config_overlays_and_custom_file() {
    let env = setup();
    let main = write_cfg(
        &env,
        "es_systems.cfg",
        "<systemList><system><name>nes</name><fullname>NES</fullname><path>/a</path>\
         <extension>.nes</extension><command>c</command><theme>nes</theme></system></systemList>",
    );
    write_cfg(
        &env,
        "es_systems_zz.cfg",
        "<systemList><system><name>nes</name><path>/b</path><theme></theme>\
         <manufacturer>Nintendo</manufacturer></system>\
         <system><name>snes</name><path>/s</path></system>\
         <system><fullname>no name</fullname></system></systemList>",
    );
    write_cfg(&env, "es_systems_bad.cfg", "<systemList><system>");
    write_cfg(&env, "es_systems_aa.cfg", "<other/>");
    write_cfg(
        &env,
        "es_systems_x.txt",
        "<systemList><system><name>txt</name></system></systemList>",
    );

    assert_eq!(SystemData::get_config_path(false), main);
    let mut systems = read_config(&main).unwrap();
    load_additional_config(&mut systems, &main);
    assert_eq!(systems.len(), 2);
    let nes = &systems[0];
    // replaced, removed (empty), kept, added
    assert_eq!(nes.path, "/b");
    assert_eq!(nes.theme, None);
    assert_eq!(nes.fullname, "NES");
    assert_eq!(nes.metadata.manufacturer, "Nintendo");
    assert_eq!(systems[1].name, "snes");

    // es_systems_custom.cfg replaces es_systems.cfg for reading, and is
    // not applied to itself
    let custom = write_cfg(
        &env,
        "es_systems_custom.cfg",
        "<systemList><system><name>gb</name></system></systemList>",
    );
    let mut systems = read_config(&custom).unwrap();
    load_additional_config(&mut systems, &custom);
    assert_eq!(
        systems.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["gb", "nes", "snes"]
    );
}

#[test]
fn custom_config_file_comes_first() {
    let env = setup();
    let main = write_cfg(&env, "es_systems.cfg", "<systemList/>");
    let custom = write_cfg(&env, "es_systems_custom.cfg", "<systemList/>");
    assert_eq!(SystemData::get_config_path(false), custom);
    assert_eq!(SystemData::get_config_path(true), main);
}

#[test]
fn scan_skips_media_folders_and_honors_the_depth() {
    let env = setup();
    for f in [
        "a.nes",
        "B.Nes",
        "images/i.nes",
        "Videos/v.nes",
        "media/m.nes",
        "downloaded_images/d.nes",
        "artwork/x.nes",
        "screenshots/s.nes",
        ".git/g.nes",
        "games/g1.nes",
        "games/deep/g2.nes",
        "games/deep/deeper/g3.nes",
    ] {
        env.touch(f);
    }
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    assert_eq!(
        child_names(sys.get_root_folder()),
        ["a.nes", "B.Nes", "games"]
    );
    assert_eq!(sys.get_game_count(), 5);

    // depth limit, global then per system
    settings::set_int("IndexDirectoryDepth", 1);
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    assert_eq!(sys.get_index_directory_depth(), 1);
    assert_eq!(sys.get_game_count(), 3);
    system_conf::set("nes.IndexDirectoryDepth", "2");
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    assert_eq!(sys.get_game_count(), 4);
    system_conf::set("nes.IndexDirectoryDepth", "auto");
    settings::set_int("IndexDirectoryDepth", 0);

    // per-system ShowHiddenFiles; dot folders stay skipped
    env.touch(".h.nes");
    system_conf::set("nes.ShowHiddenFiles", "1");
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    assert!(child_names(sys.get_root_folder()).contains(&".h.nes".to_owned()));
    assert_eq!(sys.get_game_count(), 6);
    system_conf::set("nes.ShowHiddenFiles", "");

    // PreloadMedias lists the media folders instead
    settings::set_bool("PreloadMedias", true);
    file_system_util::reset_directory_cache();
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    assert_eq!(sys.get_game_count(), 5);
    assert!(file_system_util::is_directory_cached(&env.path("images")));
    assert!(file_system_util::is_directory_cached(&env.path("media")));
    settings::set_bool("PreloadMedias", false);
    file_system_util::reset_directory_cache();

    // the focus preloads the media listings
    sys.preload_media_listings();
    assert!(
        crate::test_support::wait_until(crate::test_support::WAIT, || {
            file_system_util::is_directory_cached(&env.path("images"))
        }),
        "media listings not preloaded"
    );
    file_system_util::reset_directory_cache();
}

#[test]
fn hidden_and_empty_systems() {
    let env = setup();
    env.touch("nes/a.nes");
    env.write(
        "nes/gamelist.xml",
        "<gameList><game><path>./a.nes</path><name>Alpha</name></game></gameList>",
    );
    env.mkdir("empty");

    settings::set_string("HiddenSystems", "gb;nes;nes");
    assert_eq!(hidden_systems(), ["gb", "nes"]);
    let sys = SystemData::load_system(&node("nes", &env.path("nes"), ".nes")).unwrap();
    assert!(sys.is_hidden());
    assert!(!sys.is_visible());
    // the games still feed the collections
    assert_eq!(sys.get_root_folder().get_children()[0].get_name(), "Alpha");

    // HiddenSystemsShowGames off: scanned, but no gamelist and no theme
    settings::set_bool("HiddenSystemsShowGames", false);
    let sys = SystemData::load_system(&node("nes", &env.path("nes"), ".nes")).unwrap();
    assert_eq!(sys.get_root_folder().get_children()[0].get_name(), "a");
    settings::set_bool("HiddenSystemsShowGames", true);
    settings::set_string("HiddenSystems", "");

    // empty systems are dropped, unless LoadEmptySystems (Full mode)
    assert!(SystemData::load_system(&node("e", &env.path("empty"), ".nes")).is_none());
    settings::set_bool("LoadEmptySystems", true);
    let empty = SystemData::load_system(&node("e", &env.path("empty"), ".nes")).unwrap();
    assert!(empty.is_visible());
    assert!(SystemData::load_system(&node("m", &env.path("missing"), ".nes")).is_some());
    settings::set_bool("LoadEmptySystems", false);
}

/// A gamelist Batocera wrote, loaded on a Batocera installation: not
/// written back at exit while nothing changes, and a rewritten entry keeps
/// its values that are ES's defaults but not Batocera's
/// (`<rating>0</rating>`, `<players>1</players>`).
#[test]
fn a_batocera_gamelist_is_written_only_when_changed() {
    let env = setup();
    env.write("g.m3u", "g.dim\n");
    env.touch("g.dim");
    env.touch("h.dim");
    let gamelist = "<?xml version=\"1.0\"?>\n<gameList>\n\
                    \t<game id=\"47120\" source=\"ScreenScraper.fr\">\n\
                    \t\t<path>./g.m3u</path>\n\t\t<name>G</name>\n\
                    \t\t<rating>0</rating>\n\t\t<players>1</players>\n\
                    \t\t<multidisk>[\"./g.dim\"]</multidisk>\n\t</game>\n\
                    \t<game>\n\t\t<path>./h.dim</path>\n\t\t<name>H</name>\n\
                    \t\t<rating>0</rating>\n\t</game>\n</gameList>\n";
    env.write("gamelist.xml", gamelist);

    crate::core::installation::set_batocera_for_test(true);
    let sys = SystemData::load_system(&node("x68000", &env.root, ".dim .m3u")).unwrap();
    crate::core::installation::set_batocera_for_test(false);
    let root = sys.get_root_folder();
    assert_eq!(child_names(root), ["g.m3u", "h.dim"]);

    update_gamelist(&sys);
    wait_for_gamelist_writes();
    assert_eq!(
        fs::read_to_string(env.path("gamelist.xml")).unwrap(),
        gamelist
    );

    let g = root.get_children_by_filename()["g.m3u"].clone();
    g.metadata.borrow_mut().set("playcount", "1");
    update_gamelist(&sys);
    wait_for_gamelist_writes();
    let out = fs::read_to_string(env.path("gamelist.xml")).unwrap();
    assert!(
        out.ends_with(
            "\t<game id=\"47120\" source=\"ScreenScraper.fr\">\n\
             \t\t<path>./g.m3u</path>\n\t\t<name>G</name>\n\
             \t\t<rating>0</rating>\n\t\t<players>1</players>\n\
             \t\t<playcount>1</playcount>\n\
             \t\t<multidisk>[\"./g.dim\"]</multidisk>\n\t</game>\n</gameList>\n"
        ),
        "{out}"
    );
}

/// The disks of a multi-disk game, dropped while the system is populated,
/// leave the filter index alone (it is counted later, as Batocera creates
/// it when first read): no "Couldn't find entry in index!" is logged for
/// them at start-up. The counts are those of the games kept.
#[test]
fn multi_disk_removal_does_not_touch_the_index() {
    let env = setup();
    env.write("g.m3u", "g1.dim\ng2.dim\n");
    env.touch("g1.dim");
    env.touch("g2.dim");
    env.touch("h.dim");
    env.write(
        "gamelist.xml",
        "<gameList><game><path>./g.m3u</path><name>G</name><players>2</players></game>\
         <game><path>./g1.dim</path><players>1</players></game>\
         <game><path>./h.dim</path><players>1</players></game></gameList>",
    );

    crate::core::log::init();
    crate::core::log::open();
    let sys = SystemData::load_system(&node("x68000", &env.root, ".dim .m3u")).unwrap();
    crate::core::log::flush();
    let log = fs::read_to_string(crate::core::log::get_log_path()).unwrap_or_default();
    crate::core::log::close();
    assert!(!log.contains("Couldn't find entry in index!"), "{log}");

    assert_eq!(child_names(sys.get_root_folder()), ["g.m3u", "h.dim"]);
    let mut idx = sys.get_index().borrow_mut();
    assert!(idx.is_indexing_deferred());
    idx.ensure_indexed();
    assert_eq!(idx.all_index_keys(FilterIndexType::PlayerFilter)["1"], 1);
    assert_eq!(idx.all_index_keys(FilterIndexType::PlayerFilter)["2"], 1);
    assert_eq!(
        idx.all_index_keys(FilterIndexType::FavoritesFilter)["FALSE"],
        2
    );
}

#[test]
fn multi_disc_content_is_hidden() {
    let env = setup();
    env.write(
        "g.cue",
        "FILE \"g (Track 1).bin\" BINARY\nFILE \"g (Track 2).bin\" BINARY\n",
    );
    env.touch("g (Track 1).bin");
    env.touch("g (Track 2).bin");
    env.touch("lone.bin");
    env.write("multi/m.m3u", "d1/disc 1.cue\nd2/disc 2.cue\n");
    env.write("multi/d1/disc 1.cue", "FILE \"disc 1.bin\" BINARY\n");
    env.touch("multi/d1/disc 1.bin");
    env.write("multi/d2/disc 2.cue", "FILE \"disc 2.bin\" BINARY\n");
    env.touch("multi/d2/disc 2.bin");
    let exts = ".cue .bin .m3u";

    let sys = SystemData::load_system(&node("psx", &env.root, exts)).unwrap();
    let root = sys.get_root_folder();
    assert_eq!(child_names(root), ["g.cue", "lone.bin", "multi"]);
    // the folders left empty are removed too
    let multi = root.get_children_by_filename()["multi"].clone();
    assert_eq!(child_names(&multi), ["m.m3u"]);
    assert_eq!(sys.get_game_count(), 3);

    // the list is cached in the metadata, in Batocera's format (a JSON
    // array of the files)
    let cue = root.get_children_by_filename()["g.cue"].clone();
    assert_eq!(
        cue.metadata.borrow().get("multidisk"),
        r#"["./g (Track 1).bin","./g (Track 2).bin"]"#
    );
    assert!(cue.metadata.borrow().was_changed());

    // a gamelist holding Batocera's cache: the cache is used as is (a
    // forged one hides lone.bin, the sheet is not read) and nothing
    // changes, so the gamelist is not written back at exit (a time stamp
    // added to the cache would rewrite every sheet game of Batocera's
    // gamelists at each exit)
    let gamelist = |multidisk: &str| {
        // (written through the module, so the exists() cache knows it)
        file_system_util::write_file_atomic(
            &env.path("gamelist.xml"),
            format!(
                "<gameList><game><path>./g.cue</path><name>G</name>\
                 <multidisk>{}</multidisk></game></gameList>",
                multidisk.replace('&', "&amp;").replace('<', "&lt;")
            )
            .as_bytes(),
        )
        .unwrap();
    };
    gamelist(r#"["./lone.bin"]"#);
    let sys = SystemData::load_system(&node("psx", &env.root, exts)).unwrap();
    let root = sys.get_root_folder();
    let names = child_names(root);
    assert!(!names.contains(&"lone.bin".to_owned()));
    assert!(names.contains(&"g (Track 1).bin".to_owned()));
    let cue = root.get_children_by_filename()["g.cue"].clone();
    assert_eq!(cue.metadata.borrow().get("multidisk"), r#"["./lone.bin"]"#);
    assert!(!cue.metadata.borrow().was_changed());

    // a time-stamped cache is rebuilt once in Batocera's format
    gamelist(r#"["mtime:1547847204","./lone.bin"]"#);
    let sys = SystemData::load_system(&node("psx", &env.root, exts)).unwrap();
    let cue = sys.get_root_folder().get_children_by_filename()["g.cue"].clone();
    assert_eq!(
        cue.metadata.borrow().get("multidisk"),
        r#"["./g (Track 1).bin","./g (Track 2).bin"]"#
    );
    assert!(cue.metadata.borrow().was_changed());

    // off: nothing is read or hidden
    settings::set_bool("RemoveMultiDiskContent", false);
    let sys = SystemData::load_system(&node("psx", &env.root, exts)).unwrap();
    assert_eq!(sys.get_game_count(), 9);
    settings::set_bool("RemoveMultiDiskContent", true);
    // a system without sheet formats is not looked at
    let sys = SystemData::load_system(&node("psx", &env.root, ".bin")).unwrap();
    assert_eq!(sys.get_game_count(), 5);
}

/// `es_systems.cfg` with a `<group>` per system (`""` for none), each
/// with one game in `<root>/<name>`, and an empty `empty` system.
fn grouped_config(env: &Env, systems: &[(&str, &str)]) {
    let mut cfg = String::from("<systemList>");
    for (name, group) in systems {
        env.touch(&format!("{name}/{name}.nes"));
        cfg += &format!(
            "<system><name>{name}</name><fullname>{name} full</fullname>\
             <path>{}/{name}</path><extension>.nes</extension><command>c</command>\
             <group>{group}</group><manufacturer>M-{name}</manufacturer>\
             <release>1990</release></system>",
            env.root
        );
    }
    cfg += "<system><name>empty</name><fullname>Empty Group</fullname><path>/none</path>\
            <extension>.nes</extension><command>c</command><theme>emptytheme</theme>\
            <hardware>console</hardware></system></systemList>";
    write_cfg(env, "es_systems.cfg", &cfg);
}

fn find_system(name: &str) -> SystemDataRef {
    system_vector()
        .into_iter()
        .find(|s| s.get_name() == name)
        .unwrap_or_else(|| panic!("no system {name}"))
}

fn system_names() -> Vec<String> {
    system_vector()
        .iter()
        .map(|s| s.get_name().to_owned())
        .collect()
}

#[test]
fn group_systems() {
    let env = setup();
    settings::set_string("CollectionSystemsAuto", "");
    settings::set_string("CollectionSystemsCustom", "");
    collection_system_manager::ensure_init_for_tests();
    grouped_config(
        &env,
        &[
            ("a", "g"),
            ("b", "g"),
            ("c", "solo"),
            ("d", "empty"),
            ("e", "empty"),
            ("f", ""),
        ],
    );
    assert!(SystemData::load_config(false));
    let all = system_names();
    assert_eq!(all[..6], ["a", "b", "c", "d", "e", "f"]);
    let g = find_system("g");
    assert!(g.is_group_system());
    assert!(!g.is_game_system());
    assert!(g.is_visible());
    // the metadata of the first child (upstream dcb152c7: its hardware
    // type too, "system" only when it has none)
    assert_eq!(g.get_system_metadata().manufacturer, "M-a");
    assert_eq!(g.get_system_metadata().hardware_type, "");
    assert_eq!(
        g.get_property("hardwareType"),
        Some(BoundValue::Str("system".to_owned()))
    );
    // the child systems' root folders, with a description
    let root = g.get_root_folder();
    let a = find_system("a");
    assert_eq!(root.get_children().len(), 2);
    assert!(Rc::ptr_eq(&root.get_children()[0], a.get_root_folder()));
    assert_eq!(
        a.get_root_folder().metadata.borrow().get("desc"),
        "This collection contains 1 game: \n- a"
    );
    assert!(a.is_group_child_system());
    assert!(!a.is_visible());
    assert!(Rc::ptr_eq(&a.get_parent_group_system(), &g));
    // the games keep their system
    assert_eq!(g.get_game_count(), 2);
    assert_eq!(
        root.get_files_recursive(FileType::Game.mask(), false)[0]
            .get_system()
            .get_name(),
        "a"
    );
    assert_eq!(SystemData::get_group_child_system_names("g"), ["a", "b"]);
    let groups = SystemData::get_all_group_names();
    assert!(groups.contains(&"g".to_owned()) && groups.contains(&"empty".to_owned()));
    // a group described (but empty) in es_systems.cfg gives its metadata
    let empty = find_system("empty");
    assert_eq!(empty.get_full_name(), "Empty Group");
    assert_eq!(empty.get_theme_folder(), "emptytheme");
    assert_eq!(empty.get_system_metadata().hardware_type, "console");
    // a group of one system without a system of its own is dissolved
    assert!(!system_names().contains(&"solo".to_owned()));
    let c = find_system("c");
    assert!(!c.is_group_child_system());
    assert!(c.is_visible());
    // a random system is never a grouped one
    for _ in 0..10 {
        let r = SystemData::get_random_system().unwrap();
        assert!(!r.is_group_child_system(), "{}", r.get_name());
    }

    // ungrouped by a setting (the group, left with one system, goes too)
    settings::set_bool("b.ungroup", true);
    assert!(SystemData::load_config(false));
    assert!(!system_names().contains(&"g".to_owned()));
    assert!(!find_system("a").is_group_child_system());
    assert!(!find_system("b").is_group_child_system());
    assert!(find_system("b").is_visible());
    settings::set_bool("b.ungroup", false);

    // a hidden group shows its systems
    settings::set_string("HiddenSystems", "g");
    assert!(SystemData::load_config(false));
    let a = find_system("a");
    assert!(!a.is_group_child_system());
    assert!(a.is_visible());
    let g = find_system("g");
    assert!(g.is_hidden() && !g.is_visible());
    settings::set_string("HiddenSystems", "");

    // deleting the systems gives the child systems their folders back
    assert!(SystemData::load_config(false));
    let a = find_system("a");
    assert!(a.get_root_folder().get_parent().is_some());
    SystemData::delete_systems();
    assert!(a.get_root_folder().get_parent().is_none());
}

#[test]
fn all_games_lists_the_games_of_a_group_system_once() {
    // a system that is also its group: its root holds its child systems'
    // folders, whose games come with their own systems (Batocera)
    let env = setup();
    settings::set_string("CollectionSystemsAuto", "all");
    settings::set_string("CollectionSystemsCustom", "");
    collection_system_manager::ensure_init_for_tests();
    grouped_config(&env, &[("g", "g"), ("a", "g"), ("b", "g")]);
    assert!(SystemData::load_config(false));
    let g = find_system("g");
    assert!(g.is_group_system() && g.is_game_system());
    assert_eq!(g.get_game_count(), 3);
    let all = collection_system_manager::get_all_games_collection().unwrap();
    let mut games = names(&all.get_root_folder().get_children());
    games.sort();
    assert_eq!(games, ["a.nes", "b.nes", "g.nes"]);
    SystemData::delete_systems();
}

#[test]
fn a_group_deleted_before_its_systems_gives_their_folders_back() {
    // the group deleted first, with its systems' folders still in its own
    let env = setup();
    settings::set_string("CollectionSystemsAuto", "");
    settings::set_string("CollectionSystemsCustom", "");
    collection_system_manager::ensure_init_for_tests();
    grouped_config(&env, &[("y", "a0"), ("z", "a0")]);
    assert!(SystemData::load_config(false));
    let y = find_system("y");
    assert!(y.get_root_folder().get_parent().is_some());
    find_system("a0").destroy();
    assert!(y.get_root_folder().get_parent().is_none());
    SystemData::delete_systems();
}

#[test]
fn the_filter_property_leaves_the_statistics_alone() {
    let env = setup();
    env.touch("a.nes");
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    // Batocera's `filter`: the active filter's label, empty without one;
    // the statistics are not computed (the theme variables read it while
    // a collection is still empty: its statistics would be cached at 0)
    assert_eq!(
        sys.get_property("filter"),
        Some(BoundValue::Str(String::new()))
    );
    assert!(sys.game_count_info.borrow().is_none());
    assert_eq!(sys.get_property("total"), Some(BoundValue::Int(1)));
}

#[test]
fn statistics_and_bindings() {
    let env = setup();
    for f in ["a.nes", "b.nes", "c.nes"] {
        env.touch(f);
    }
    env.write(
        "gamelist.xml",
        "<gameList>\
         <game><path>./a.nes</path><name>A</name><favorite>true</favorite><playcount>5</playcount>\
         <lastplayed>20240102T030405</lastplayed></game>\
         <game><path>./b.nes</path><name>B</name><hidden>true</hidden><playcount>2</playcount>\
         <gametime>4000</gametime><lastplayed>20230102T030405</lastplayed></game>\
         </gameList>",
    );
    let mut n = node("nes", &env.root, ".nes");
    n.metadata = SystemMetadata {
        manufacturer: "Nintendo".to_owned(),
        release_year: 1985,
        hardware_type: "console".to_owned(),
    };
    n.group = "nintendo".to_owned();
    let sys = SystemData::load_system(&n).unwrap();
    // Batocera: the statistics are those of the displayed games, the
    // hidden game left out
    let info = sys.get_game_count_info();
    assert_eq!(info.total_games, 2);
    assert_eq!(info.visible_games, 2);
    assert_eq!(info.hidden_count, 0);
    assert_eq!(info.play_count, 5);
    assert_eq!(info.games_played, 1);
    assert_eq!(info.play_time, 0);
    assert_eq!(info.most_played, "A");
    // with ShowHiddenFiles, every game
    settings::set_bool("ShowHiddenFiles", true);
    sys.update_displayed_game_count();
    let info = sys.get_game_count_info();
    assert_eq!(info.total_games, 3);
    assert_eq!(info.visible_games, 3);
    assert_eq!(info.favorite_count, 1);
    assert_eq!(info.hidden_count, 1);
    assert_eq!(info.play_count, 7);
    assert_eq!(info.games_played, 2);
    assert_eq!(info.play_time, 4000);
    assert_eq!(info.most_played, "B");
    assert_eq!(info.last_played_date, "20240102T030405");
    // cached until invalidated
    assert!(Rc::ptr_eq(&info, &sys.get_game_count_info()));
    sys.update_displayed_game_count();
    assert!(!Rc::ptr_eq(&info, &sys.get_game_count_info()));

    let p = |name| sys.get_property(name);
    assert_eq!(p("total"), Some(BoundValue::Int(3)));
    assert_eq!(p("played"), Some(BoundValue::Int(7)));
    assert_eq!(p("favorites"), Some(BoundValue::Int(1)));
    assert_eq!(p("gameTime"), Some(BoundValue::Str("01:06:40".to_owned())));
    assert_eq!(p("mostPlayed"), Some(BoundValue::Str("B".to_owned())));
    assert_eq!(
        p("lastPlayedDateTime"),
        Some(BoundValue::Str("20240102T030405".to_owned()))
    );
    assert_eq!(
        p("manufacturer"),
        Some(BoundValue::Str("Nintendo".to_owned()))
    );
    assert_eq!(p("releaseYear"), Some(BoundValue::Str("1985".to_owned())));
    assert_eq!(p("group"), Some(BoundValue::Str("nintendo".to_owned())));
    assert_eq!(p("collection"), Some(BoundValue::Bool(false)));
    assert_eq!(p("showFavorites"), Some(BoundValue::Bool(true)));
    assert_eq!(p("subSystems"), Some(BoundValue::Int(1)));
    assert_eq!(p("image"), Some(BoundValue::Path(String::new())));
    assert_eq!(p("bogus"), None);
    assert!(sys.is_cheevos_supported());
    assert!(!sys.is_netplay_supported());
}

#[test]
fn per_system_setting_overrides() {
    let env = setup();
    env.touch("a.nes");
    let sys = SystemData::load_system(&node("nes", &env.root, ".nes")).unwrap();
    settings::set_bool("ShowParentFolder", true);
    assert!(sys.get_show_parent_folder());
    system_conf::set("nes.ShowParentFolder", "0");
    assert!(!sys.get_show_parent_folder());
    system_conf::set("nes.ShowParentFolder", "");
    settings::set_string("FolderViewMode", "never");
    assert_eq!(sys.get_folder_view_mode(), "never");
    system_conf::set("nes.FolderViewMode", "always");
    assert_eq!(sys.get_folder_view_mode(), "always");
    system_conf::set("nes.FolderViewMode", "auto");
    assert_eq!(sys.get_folder_view_mode(), "never");
    system_conf::set("nes.ShowFilenames", "1");
    assert!(sys.get_show_filenames());
    system_conf::set("nes.ShowFilenames", "");
    settings::set_string("ShowFlags", "2");
    assert_eq!(sys.get_show_flags(), 2);
    system_conf::set("nes.ShowFlags", "1");
    assert_eq!(sys.get_show_flags(), 1);
    system_conf::set("nes.ShowFlags", "");
    settings::set_string("ShowFlags", "");

    // Hidden extensions
    assert!(sys.get_hidden_extensions().is_empty());
    settings::set_string("nes.HiddenExt", "ZIP;;7z");
    assert_eq!(sys.get_hidden_extensions(), ["zip", "7z"]);
    settings::set_string("nes.HiddenExt", "");
}

#[test]
fn image_viewer_and_platform_names() {
    let env = setup();
    env.touch("a.png");
    let mut n = node("imageviewer", &env.root, ".png");
    n.platform = "ignore".to_owned();
    let sys = SystemData::load_system(&n).unwrap();
    assert!(sys.is_image_viewer());
    assert_eq!(sys.get_show_flags(), 0);
    let mut n = node("other", &env.root, ".png");
    n.platform = "ignore".to_owned();
    assert!(!SystemData::load_system(&n).unwrap().is_image_viewer());
    // Batocera's names, matched without case
    n.platform = "MegaCD, sg1000".to_owned();
    let sys = SystemData::load_system(&n).unwrap();
    assert_eq!(
        sys.get_platform_ids(),
        [PlatformId::SegaCd, PlatformId::SegaSg1000]
    );
}

#[test]
fn batocera_theme_variables() {
    let env = setup();
    env.touch("a.nes");
    let theme = |version: u32| {
        format!(
            "<theme><formatVersion>{version}</formatVersion><view name=\"system\">\
             <text name=\"t\"><text>${{system.manufacturer}}|${{system.releaseYear}}|\
             ${{system.hardwareType}}|${{system.sortedBy}}|${{global.cheevos}}|\
             ${{system.savestates}}</text></text></view></theme>"
        )
    };
    let text = |sys: &SystemDataRef| {
        sys.get_theme()
            .get_element("system", "t", "text")
            .map(|e| e.get_string("text").to_owned())
            .unwrap_or_default()
    };

    // a RetroPie theme: ES's variables only
    env.write("theme.xml", &theme(6));
    let sys = SystemData::load_system(&node("snes", &env.root, ".nes")).unwrap();
    assert!(!sys.get_theme().is_batocera());
    assert_eq!(text(&sys), "|||||");
    assert_eq!(sys.get_theme().get_variable("system.manufacturer"), "");

    // a Batocera theme: Batocera's, the data file filling in for
    // es_systems.cfg
    env.write("theme.xml", &theme(7));
    sys.load_theme();
    assert!(sys.get_theme().is_batocera());
    assert_eq!(text(&sys), "Nintendo|1990|console|Nintendo|false|true");
    // known to be Batocera's now: the next system parses it once
    let mut n = node("unknown", &env.root, ".nes");
    n.metadata.manufacturer = "Me".to_owned();
    settings::set_string("SortSystems", "hardware");
    let other = SystemData::load_system(&n).unwrap();
    assert_eq!(text(&other), "Me|Unknown|system||false|true");
    settings::set_string("SortSystems", "manufacturer");

    // back to a RetroPie theme (a theme reload installs a new environment,
    // which forgets the detected dialects)
    env.write("theme.xml", &theme(6));
    crate::core::theme_data::clear_dialect_cache();
    sys.load_theme();
    assert!(!sys.get_theme().is_batocera());
    assert_eq!(text(&sys), "|||||");
}

#[test]
fn batocera_collections_have_collection_metadata() {
    // Batocera's createNewCollectionEntry: manufacturer "Collections", so
    // a theme's `manufacturer` feature applies to the collections (carbon's
    // system view header, `${system.sortedBy}`)
    let env = setup();
    let themes = format!("{}/.emulationstation/themes/t", env.home);
    fs::create_dir_all(&themes).unwrap();
    fs::write(
        format!("{themes}/theme.xml"),
        "<theme><formatVersion>7</formatVersion>\
         <feature supported=\"manufacturer\"><view name=\"system\">\
         <text name=\"header\" extra=\"static\"><text>${system.sortedBy}</text></text>\
         </view></feature>\
         <view name=\"system\"><text name=\"t\"><text>${system.manufacturer}|\
         ${system.hardwareType}|${system.releaseYear}</text></text></view></theme>",
    )
    .unwrap();
    settings::set_string("ThemeSet", "t");
    let text = |sys: &SystemDataRef, name: &str| {
        sys.get_theme()
            .get_element("system", name, "text")
            .map(|e| e.get_string("text").to_owned())
    };
    let env_data = Rc::new(SystemEnvironmentData::default());

    let all = SystemData::new_collection("all", "all games", env_data.clone(), "t", false);
    assert!(all.get_theme().is_batocera());
    assert_eq!(all.get_system_metadata().manufacturer, "Collections");
    assert_eq!(text(&all, "header").as_deref(), Some("Collections"));
    assert_eq!(
        text(&all, "t").as_deref(),
        Some("Collections|Collections|Unknown")
    );
    // no bundled defaults for a collection (release year 0)
    assert_eq!(all.get_system_metadata_or_default().release_year, 0);

    let custom = SystemData::new_collection("zelda", "zelda", env_data.clone(), "t", true);
    assert_eq!(
        text(&custom, "t").as_deref(),
        Some("Custom collections|Custom collections|Unknown")
    );
    settings::set_string("SortSystems", "hardware");
    custom.load_theme();
    // Batocera's `proper`: the first letter alone upper-cased
    assert_eq!(
        text(&custom, "header").as_deref(),
        Some("Custom collections")
    );
    settings::set_string("SortSystems", "manufacturer");

    // ES's constructor: no metadata, the feature is skipped
    let plain = SystemData::new("all", "all games", env_data, "t", true);
    assert_eq!(text(&plain, "header"), None);
    settings::set_string("ThemeSet", "");
}

#[test]
fn a_system_loaded_by_name_outside_the_list() {
    let env = setup();
    env.touch("snes/a.sfc");
    env.touch("snes/b.smc");
    env.write(
        "snes/gamelist.xml",
        "<gameList><game><path>./a.sfc</path><name>Alpha</name></game></gameList>",
    );
    write_cfg(
        &env,
        "es_systems.cfg",
        &format!(
            "<systemList><system><name>snes</name><fullname>Super</fullname>\
             <path>{}/snes</path><extension>.sfc</extension><command>c %ROM%</command>\
             <platform>snes</platform><manufacturer>Nintendo</manufacturer>\
             <emulators><emulator name=\"libretro\"><cores><core>snes9x</core></cores>\
             </emulator></emulators></system>\
             <system><name>gba</name><path></path><extension>.gba</extension></system>\
             <system><name>nocmd</name><path>{}/snes</path><extension>.sfc</extension>\
             </system></systemList>",
            env.root, env.root
        ),
    );
    // an overlay adds an extension, as at start-up
    write_cfg(
        &env,
        "es_systems_more.cfg",
        "<systemList><system><name>snes</name><extension>.sfc .smc</extension></system>\
         </systemList>",
    );

    // named without case
    let sys = SystemData::load_system_named("SNES").unwrap();
    assert_eq!(sys.get_name(), "snes");
    assert_eq!(sys.get_full_name(), "Super");
    assert_eq!(sys.get_extensions(), [".sfc", ".smc"]);
    // scanned, gamelist read
    let games = sys
        .get_root_folder()
        .get_files_recursive(FileType::Game.mask(), false);
    let mut names: Vec<String> = games.iter().map(|g| g.get_name()).collect();
    names.sort();
    assert_eq!(names, ["Alpha", "b"]);
    // everything the element says (Batocera's loadSystem)
    assert_eq!(sys.get_emulators()[0].name, "libretro");
    assert!(sys.has_platform_id(PlatformId::SuperNintendo));
    // outside the system list, no theme read
    assert!(system_vector().iter().all(|s| !Rc::ptr_eq(s, &sys)));
    assert!(!sys.get_theme().has_view("system"));
    sys.destroy();

    // no command needed (not validated outside the list)
    let nocmd = SystemData::load_system_named("nocmd").unwrap();
    nocmd.destroy();
    // nothing to scan
    assert_eq!(
        SystemData::load_system_named("gba").err(),
        Some(LoadSystemError::NoPathOrExtension("gba".into()))
    );
    assert_eq!(
        SystemData::load_system_named("psx").err(),
        Some(LoadSystemError::NotFound)
    );
}

/// A MiSTer with a USB drive (`/dev/sda1`, id `1111-2222`) for the game
/// drives tests: returns the SD card's and the drive's games folders of
/// NES.
fn game_drives_mister(env: &Env) -> (String, String) {
    use crate::app::mister::game_drives::{Layout, set_test_layout};
    let base = std::path::Path::new(&env.root)
        .parent()
        .unwrap()
        .join("mister");
    let layout = Layout::under(&base);
    fs::create_dir_all(layout.proc_dir.join("self")).unwrap();
    fs::write(
        layout.proc_dir.join("self/mounts"),
        "/dev/mmcblk0p1 /media/fat exfat rw 0 0\n/dev/sda1 /media/usb0 exfat rw 0 0\n",
    )
    .unwrap();
    fs::create_dir_all(layout.root.join("dev")).unwrap();
    let mut sb = vec![0u8; 4096];
    sb[3..11].copy_from_slice(b"EXFAT   ");
    sb[100..104].copy_from_slice(&0x1111_2222u32.to_le_bytes());
    fs::write(layout.root.join("dev/sda1"), sb).unwrap();
    let sd = format!("{}/games/NES", layout.fat.to_str().unwrap());
    let usb = format!("{}/usb0/games/NES", layout.media.to_str().unwrap());
    fs::create_dir_all(&sd).unwrap();
    fs::create_dir_all(&usb).unwrap();
    fs::write(
        format!("{}/.emulationstation/es_systems.cfg", env.home),
        format!(
            "<systemList><system><name>nes</name><fullname>NES</fullname><path>{sd}</path>\
             <extension>.nes</extension><command>mister</command>\
             <mister rbf=\"_Console/NES\" folder=\"NES\" type=\"f\" index=\"1\"/></system></systemList>"
        ),
    )
    .unwrap();
    crate::app::mister::framebuffer::set_test_is_mister(Some(true));
    set_test_layout(Some(layout));
    (sd, usb)
}

fn end_game_drives() {
    crate::app::mister::framebuffer::set_test_is_mister(None);
    crate::app::mister::game_drives::set_test_layout(None);
}

/// `<mister alias=...>`: the folder of that name beside `<path>` is listed
/// too, without any merged drive, `<path>` existing or not.
#[test]
fn an_alias_folder_is_listed_on_the_card() {
    let env = setup();
    settings::set_string("CollectionSystemsAuto", "");
    settings::set_string("CollectionSystemsCustom", "");
    collection_system_manager::ensure_init_for_tests();
    let (sd, _) = game_drives_mister(&env);
    let games = sd.strip_suffix("/NES").unwrap();
    let (own, alias) = (format!("{games}/Apple-Lisa"), format!("{games}/LISA"));
    fs::write(
        format!("{}/.emulationstation/es_systems.cfg", env.home),
        format!(
            "<systemList><system><name>lisa</name><fullname>Lisa</fullname><path>{own}</path>\
             <extension>.dsk</extension><command>mister</command>\
             <mister rbf=\"_Computer/Apple-Lisa\" folder=\"Apple-Lisa\" alias=\"LISA\" type=\"s\" index=\"1\"/>\
             </system></systemList>"
        ),
    )
    .unwrap();
    write_all(&alias, &["b.dsk"]);
    assert!(SystemData::load_config(false));
    assert_eq!(
        games_by_path(&find_system("lisa")),
        [(format!("{alias}/b.dsk"), "b".to_owned())]
    );
    write_all(&own, &["a.dsk"]);
    assert!(SystemData::load_config(false));
    assert_eq!(
        games_by_path(&find_system("lisa")),
        [
            (format!("{own}/a.dsk"), "a".to_owned()),
            (format!("{alias}/b.dsk"), "b".to_owned())
        ]
    );
    end_game_drives();
}

fn games_by_path(sys: &SystemDataRef) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = sys
        .get_root_folder()
        .get_files_recursive(FileType::Game.mask(), false)
        .iter()
        .map(|g| (g.get_path().to_owned(), g.get_name()))
        .collect();
    v.sort();
    v
}

fn write_all(dir: &str, files: &[&str]) {
    for f in files {
        let p = format!("{dir}/{f}");
        fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap();
        fs::write(p, "").unwrap();
    }
}

#[test]
fn game_drives_union_precedence_and_gamelists() {
    let env = setup();
    settings::set_string("CollectionSystemsAuto", "");
    settings::set_string("CollectionSystemsCustom", "");
    collection_system_manager::ensure_init_for_tests();
    let (sd, usb) = game_drives_mister(&env);
    write_all(&sd, &["a.nes", "b.nes", "sub/c.nes"]);
    write_all(&usb, &["a.nes", "d.nes", "sub/e.nes"]);
    // each gamelist names its own games (a.nes on the SD card is the
    // shadowed copy)
    fs::write(
        format!("{sd}/gamelist.xml"),
        "<gameList><game><path>./a.nes</path><name>A sd</name></game>\
         <game><path>./b.nes</path><name>B sd</name></game></gameList>",
    )
    .unwrap();
    fs::write(
        format!("{usb}/gamelist.xml"),
        "<gameList><game><path>./a.nes</path><name>A usb</name></game>\
         <game><path>./d.nes</path><name>D usb</name></game></gameList>",
    )
    .unwrap();

    // the drive not merged: the SD card alone
    assert!(SystemData::load_config(false));
    let nes = find_system("nes");
    assert!(!nes.get_system_env_data().has_several_roots());
    assert_eq!(games_by_path(&nes).len(), 3);

    // merged (YES on a former start)
    fs::write(
        format!("{}/.emulationstation/game_drives.cfg", env.home),
        "merge 1111-2222\n",
    )
    .unwrap();
    assert!(SystemData::load_config(false));
    let nes = find_system("nes");
    assert_eq!(nes.get_system_env_data().roots, [usb.clone(), sd.clone()]);
    assert_eq!(
        games_by_path(&nes),
        [
            (format!("{sd}/b.nes"), "B sd".to_owned()),
            (format!("{sd}/sub/c.nes"), "c".to_owned()),
            (format!("{usb}/a.nes"), "A usb".to_owned()),
            (format!("{usb}/d.nes"), "D usb".to_owned()),
            (format!("{usb}/sub/e.nes"), "e".to_owned()),
        ]
    );
    // one "sub" folder, from the storage coming first
    let root = nes.get_root_folder().clone();
    let sub = root
        .get_children()
        .iter()
        .find(|c| c.get_type() == FileType::Folder)
        .cloned()
        .unwrap();
    assert_eq!(sub.get_path(), format!("{usb}/sub"));
    assert_eq!(sub.get_children().len(), 2);
    let e = sub
        .get_children()
        .iter()
        .find(|g| g.get_file_name() == "e.nes")
        .cloned()
        .unwrap();
    assert_eq!(e.storage_root(), usb);

    // each change saved in its storage's gamelist, relative to it
    for g in root.get_files_recursive(FileType::Game.mask(), true) {
        let count = match g.get_file_name().as_str() {
            "b.nes" => "3",
            "c.nes" => "4",
            "e.nes" => "5",
            _ => continue,
        };
        g.metadata.borrow_mut().set("playcount", count);
    }
    update_gamelist(&nes);
    wait_for_gamelist_writes();
    let sd_list = fs::read_to_string(format!("{sd}/gamelist.xml")).unwrap();
    let usb_list = fs::read_to_string(format!("{usb}/gamelist.xml")).unwrap();
    assert!(sd_list.contains("<path>./b.nes</path>") && sd_list.contains("<playcount>3"));
    assert!(sd_list.contains("<path>./sub/c.nes</path>"));
    assert!(!sd_list.contains("e.nes"));
    assert!(usb_list.contains("<path>./sub/e.nes</path>") && usb_list.contains("<playcount>5"));
    assert!(!usb_list.contains("b.nes") && !usb_list.contains("c.nes"));
    // the shadowed copy's entry stays in the SD card's gamelist
    assert!(sd_list.contains("A sd"));

    // the drive's folder alone is enough for the system to exist
    fs::remove_dir_all(&sd).unwrap();
    crate::core::utils::file_system_util::reset_exists_cache();
    crate::core::utils::file_system_util::reset_directory_cache();
    assert!(SystemData::load_config(false));
    assert_eq!(games_by_path(&find_system("nes")).len(), 3);

    // outside MiSTer mode: ES's single folder (gone)
    crate::app::mister::framebuffer::set_test_is_mister(Some(false));
    assert!(SystemData::load_config(false));
    assert!(system_vector().iter().all(|s| s.get_name() != "nes"));
    end_game_drives();
    SystemData::delete_systems();
}

/// A fresh RetroPie-style home (no `es_settings.cfg`) lists the systems in
/// `es_systems.cfg`'s order, as ES does on its first start: Batocera's
/// default sort (`SortSystems` `manufacturer`) and `SortAllSystems` apply
/// on a Batocera installation only.
#[test]
fn a_fresh_home_lists_the_systems_in_es_order() {
    let env = setup();
    // the defaults, the home's es_settings.cfg missing
    settings::reset();
    assert!(
        !std::path::Path::new(&format!("{}/.emulationstation/es_settings.cfg", env.home)).exists()
    );
    assert_eq!(settings::get_string("SortSystems"), "");
    assert!(!settings::get_bool("SortAllSystems"));
    collection_system_manager::ensure_init_for_tests();
    // neither by name nor by full name nor by manufacturer, RetroPie's
    // own menu in the middle (ES's `SortAllSystems` moves it last)
    let systems = [
        ("snes", "Super Nintendo", "Nintendo"),
        ("retropie", "RetroPie", ""),
        ("amiga", "Amiga", "Commodore"),
        ("nes", "Nintendo Entertainment System", "Nintendo"),
        ("megadrive", "Mega Drive", "Sega"),
    ];
    let mut cfg = String::from("<systemList>");
    for (name, fullname, manufacturer) in systems {
        env.touch(&format!("{name}/{name}.nes"));
        cfg += &format!(
            "<system><name>{name}</name><fullname>{fullname}</fullname>\
             <path>{}/{name}</path><extension>.nes</extension><command>c</command>\
             <manufacturer>{manufacturer}</manufacturer></system>",
            env.root
        );
    }
    cfg += "</systemList>";
    write_cfg(&env, "es_systems.cfg", &cfg);
    assert!(SystemData::load_config(false));
    let names = system_names();
    // the game systems first, in the file's order (the automatic
    // collections of Batocera's `CollectionSystemsAuto` follow, at ES's
    // place)
    assert_eq!(
        names[..5],
        ["snes", "retropie", "amiga", "nes", "megadrive"]
    );
    assert!(
        names[5..].iter().all(|n| find_system(n).is_collection()),
        "{names:?}"
    );

    // the same systems on a Batocera installation: Batocera's default
    // sort (without the systems' metadata: by full name, RetroPie after
    // the collections)
    crate::core::installation::set_batocera_for_test(true);
    collection_system_manager::update_systems_list();
    let names = system_names();
    assert_eq!(
        names[..4],
        ["amiga", "megadrive", "nes", "snes"][..],
        "{names:?}"
    );
    assert_eq!(names.last().map(String::as_str), Some("retropie"));
    crate::core::installation::set_batocera_for_test(false);
    SystemData::delete_systems();
}

/// The loading screen's steps: ES's ("Favorites", integer division), and
/// on a Batocera installation Batocera's `loadConfig` ("Collections", the
/// systems over `systemCount + 2`), at the reloads too.
#[test]
fn loading_screen_steps_follow_the_installation() {
    let _lock = crate::core::test_lock::lock();
    crate::core::installation::set_batocera_for_test(false);
    assert_eq!(system_step_percent(3, 9), 0.3);
    assert_eq!(collections_step(9, 9), ("Favorites".to_owned(), 1.0));
    assert_eq!(collections_step(9, 0), ("Favorites".to_owned(), 0.0));

    crate::core::installation::set_batocera_for_test(true);
    assert_eq!(system_step_percent(3, 9), 3.0 / 11.0);
    assert_eq!(system_step_percent(0, 0), 0.0);
    assert_eq!(collections_step(9, 9), ("Collections".to_owned(), 0.9));
    assert_eq!(collections_step(0, 0), ("Collections".to_owned(), 0.0));
}

/// MiSTerStation: a folder two systems listing archives both scan (one's
/// `<path>`, the other's merged drive folder): its archives are listed by
/// the system whose `<path>` it is; the other keeps the archives of its
/// own folder and both keep their other files.
#[test]
fn archives_of_a_shared_folder_are_listed_by_one_system() {
    let env = setup();
    env.touch("SMS/Alex Kidd.zip");
    env.touch("SMS/Sonic.sms");
    env.touch("SG1000/Girls Garden.zip");
    env.touch("SG1000/Congo Bongo.sg");
    env.touch("SMS/Zaxxon.sg");
    let sms = node("mastersystem", &env.path("SMS"), ".sms .zip");
    let mut sg = node("sg-1000", &env.path("SG1000"), ".sg .zip");
    // the game drives' roots: SG-1000 also scans the SMS folder
    sg.roots = vec![env.path("SG1000"), env.path("SMS")];
    let mut systems = vec![sms, sg];
    assign_archive_owners(&mut systems);
    assert!(systems[0].archive_skip_roots.is_empty());
    assert_eq!(
        systems[1].archive_skip_roots,
        [(env.path("SMS"), SharedFiles::Archives)]
    );

    let sms = SystemData::load_system(&systems[0]).unwrap();
    assert_eq!(
        child_names(sms.get_root_folder()),
        ["Alex Kidd.zip", "Sonic.sms"]
    );
    let sg = SystemData::load_system(&systems[1]).unwrap();
    let mut games = names(
        &sg.get_root_folder()
            .get_files_recursive(FileType::Game.mask(), false),
    );
    games.sort();
    assert_eq!(games, ["Congo Bongo.sg", "Girls Garden.zip", "Zaxxon.sg"]);

    // systems with the same <path>: the first lists the archives; a
    // folder only one system scans changes nothing
    let mut systems = vec![
        node("gb", &env.path("SMS"), ".gb .zip"),
        node("gbc", &env.path("SMS/"), ".gbc .zip"),
        node("nes", &env.path("SG1000"), ".nes .zip"),
        node("arcade", &env.path("SMS"), ".mra"),
    ];
    assign_archive_owners(&mut systems);
    assert!(systems[0].archive_skip_roots.is_empty());
    assert_eq!(
        systems[1].archive_skip_roots,
        [(env.path("SMS"), SharedFiles::Archives)]
    );
    assert!(systems[2].archive_skip_roots.is_empty());
    assert!(systems[3].archive_skip_roots.is_empty());
}

/// MiSTerStation: the MGL files of a folder several systems scan are
/// listed by one of them, chosen among the systems listing MGLs (the
/// archives' owner is chosen among those listing archives): an MGL names
/// its own core, whatever system the folder is.
#[test]
fn mgls_of_a_shared_folder_are_listed_by_one_system() {
    let env = setup();
    env.touch("GB/Tetris.gb");
    env.touch("GB/Hack.mgl");
    env.touch("GB/Pack.zip");
    env.touch("GB/Color.gbc");
    let mut systems = vec![
        // lists the archives, not the MGLs
        node("gb", &env.path("GB"), ".gb .zip"),
        node("gbc", &env.path("GB"), ".gbc .zip .mgl"),
        node("megaduck", &env.path("GB"), ".bin .mgl"),
    ];
    assign_archive_owners(&mut systems);
    assert!(systems[0].archive_skip_roots.is_empty());
    assert_eq!(
        systems[1].archive_skip_roots,
        [(env.path("GB"), SharedFiles::Archives)]
    );
    assert_eq!(
        systems[2].archive_skip_roots,
        [(env.path("GB"), SharedFiles::Mgls)]
    );
    let listed = |i: usize| {
        let system = SystemData::load_system(&systems[i]).unwrap();
        let mut games = names(
            &system
                .get_root_folder()
                .get_files_recursive(FileType::Game.mask(), false),
        );
        games.sort();
        games
    };
    assert_eq!(listed(0), ["Pack.zip", "Tetris.gb"]);
    assert_eq!(listed(1), ["Color.gbc", "Hack.mgl"]);
    assert!(SystemData::load_system(&systems[2]).is_none(), "no games");
}

/// The library index against the scan.
mod index;

/// MiSTerStation (Degauss parity): multi-game zips, arcade ROMs.
mod degauss;

/// MiSTer: a systems catalogue installed from UPDATES (newer than
/// `es_systems.cfg`) is loaded instead of it; one whose body cannot be
/// parsed falls back to `es_systems.cfg`, and the start goes on.
#[test]
fn an_installed_systems_catalogue_is_loaded_and_never_blocks_the_start() {
    use crate::app::mister::catalogue::{self, Source};
    let env = setup();
    settings::set_string("CollectionSystemsAuto", "");
    settings::set_string("CollectionSystemsCustom", "");
    collection_system_manager::ensure_init_for_tests();
    env.touch("nes/a.nes");
    env.touch("snes/b.sfc");
    let system = |name: &str, ext: &str| {
        format!(
            "<system><name>{name}</name><fullname>{name}</fullname><path>{}</path>\
             <extension>{ext}</extension><command>c</command></system>",
            env.path(name)
        )
    };
    let list = |revision: u32, systems: &str| {
        format!(
            "<systemList catalogue-format=\"1\" catalogue-revision=\"{revision}\" \
             min-misterstation=\"0.1.0\">{systems}</systemList>"
        )
    };
    write_cfg(&env, "es_systems.cfg", &list(1, &system("nes", ".nes")));
    let installed = format!("{}/.emulationstation/mister-catalogue", env.home);
    fs::create_dir_all(&installed).unwrap();
    let installed = format!("{installed}/es_systems.cfg");
    fs::write(
        &installed,
        list(2, &(system("nes", ".nes") + &system("snes", ".sfc"))),
    )
    .unwrap();
    assert!(SystemData::load_config(false));
    assert_eq!(system_names()[..2], ["nes", "snes"]);
    let loaded = catalogue::loaded().unwrap();
    assert_eq!(
        (loaded.source, loaded.revision),
        (Source::Installed, Some(2))
    );
    assert_eq!(loaded.path, installed);
    // a damaged body: es_systems.cfg
    fs::write(&installed, list(3, "<system><name>snes")).unwrap();
    assert!(SystemData::load_config(false));
    assert_eq!(system_names()[..1], ["nes"]);
    assert!(!system_names().contains(&"snes".to_owned()));
    let loaded = catalogue::loaded().unwrap();
    assert_eq!(loaded.source, Source::BuiltIn);
    assert!(loaded.path.ends_with("/.emulationstation/es_systems.cfg"));
    SystemData::delete_systems();
}
