//! Tests of the groups of versions: what the lists show, the default
//! version, the media, and what does not group.

use super::*;
use crate::app::meta_data::{GameMetadata, MetaDataList, get_extended_mdd};
use crate::app::system_data::{SystemDataRef, SystemEnvironmentData};
use crate::app::views::view_controller::test_util::{Env, add_system, setup};
use crate::core::settings;

fn names(list: &[FileDataRef]) -> Vec<String> {
    list.iter().map(|f| f.get_name()).collect()
}

fn displayed(system: &SystemDataRef) -> Vec<String> {
    names(&system.get_root_folder().get_children_list_to_display())
}

fn game(system: &SystemDataRef, name: &str) -> FileDataRef {
    system
        .get_root_folder()
        .get_files_recursive(FileType::Game.mask(), false)
        .into_iter()
        .find(|g| g.get_path().ends_with(&format!("/{name}")))
        .unwrap()
}

fn set_parent(system: &SystemDataRef, name: &str, parent: &str) {
    let path = format!("{}/{parent}", system.get_start_path());
    game(system, name)
        .metadata
        .borrow_mut()
        .set(PARENT_KEY, path);
}

/// `a.nes`, its versions `b.nes` and `c.nes`, and `d.nes`.
fn group(env: &Env) -> SystemDataRef {
    let s = add_system(env, "nes", &["a.nes", "b.nes", "c.nes", "d.nes"]);
    crate::app::collection_system_manager::ensure_init_for_tests();
    set_parent(&s, "b.nes", "a.nes");
    set_parent(&s, "c.nes", "a.nes");
    s
}

/// A system of `platform`, on the scanned `files`.
fn system_of(
    env: &Env,
    platform: PlatformId,
    mister: bool,
    extension: &str,
    files: &[&str],
) -> SystemDataRef {
    let path = format!("{}/arcade", env.roms);
    for f in files {
        env.write(&format!("arcade/{f}"), "");
    }
    let env_data = SystemEnvironmentData {
        start_path: path,
        search_extensions: vec![extension.to_owned()],
        launch_command: "true".to_owned(),
        platform_ids: vec![platform],
        mister: mister.then(crate::app::mister::spec::MisterSpec::default),
        ..SystemEnvironmentData::default()
    };
    let system = SystemData::new("arcade", "arcade", Rc::new(env_data), "arcade", false);
    crate::app::collection_system_manager::ensure_init_for_tests();
    system
}

#[test]
fn off_by_default_and_nothing_is_kept() {
    let env = setup();
    let s = group(&env);
    assert_eq!(displayed(&s), ["a", "b", "c", "d"]);
    let a = game(&s, "a.nes");
    assert!(!a.has_versions());
    assert!(a.get_versions().is_empty());
    assert!(a.get_default_version() == a);
    let root = s.get_root_folder();
    assert!(root.folder.as_ref().unwrap().versions.borrow().is_none());
}

#[test]
fn one_entry_per_game() {
    let env = setup();
    let s = group(&env);
    settings::set_bool(GROUP, true);
    assert_eq!(displayed(&s), ["a", "d"]);

    let [a, b, d] = ["a.nes", "b.nes", "d.nes"].map(|n| game(&s, n));
    assert!(a.has_versions() && !b.has_versions() && !d.has_versions());
    assert_eq!(names(&b.get_versions()), ["a", "b", "c"]);
    assert!(b.is_version_of(&a) && !d.is_version_of(&a) && !d.is_version_of(&d));

    // the default version stands for the game, and comes first
    b.set_default_version(&b);
    assert_eq!(displayed(&s), ["b", "d"]);
    assert_eq!(names(&a.get_versions()), ["b", "a", "c"]);
    assert!(a.has_versions() && b.has_versions());
    assert!(a.get_default_version() == b && b.get_default_version() == b);
    assert_eq!(a.metadata.borrow().get(DEFAULT_KEY), b.get_path());
    assert_eq!(b.metadata.borrow().get(DEFAULT_KEY), "");

    // the parent again: nothing is written for it
    a.set_default_version(&a);
    assert_eq!(displayed(&s), ["a", "d"]);
    assert_eq!(a.metadata.borrow().get_opt(DEFAULT_KEY), None);

    // a parent taken back, a game deleted: the groups follow
    b.metadata.borrow_mut().set(PARENT_KEY, "");
    assert_eq!(displayed(&s), ["a", "b", "d"]);
    a.destroy();
    assert_eq!(displayed(&s), ["b", "c", "d"]);
}

/// Batocera made two groups of a chain, and listed neither game of a
/// circle.
#[test]
fn chains_and_circles() {
    let env = setup();
    let s = group(&env);
    settings::set_bool(GROUP, true);
    set_parent(&s, "c.nes", "b.nes");
    assert_eq!(displayed(&s), ["a", "d"]);
    assert_eq!(names(&game(&s, "c.nes").get_versions()), ["a", "b", "c"]);

    set_parent(&s, "a.nes", "c.nes");
    assert_eq!(displayed(&s), ["a", "b", "c", "d"]);
    set_parent(&s, "d.nes", "d.nes");
    assert_eq!(displayed(&s), ["a", "b", "c", "d"]);
    // hanging from a circle; a parent that is not there
    set_parent(&s, "d.nes", "a.nes");
    assert_eq!(displayed(&s), ["a", "b", "c", "d"]);
    set_parent(&s, "d.nes", "none.nes");
    assert_eq!(displayed(&s), ["a", "b", "c", "d"]);
}

#[test]
fn a_parent_left_out_does_not_take_its_versions() {
    let env = setup();
    let s = group(&env);
    settings::set_bool(GROUP, true);
    let a = game(&s, "a.nes");
    a.metadata.borrow_mut().set("hidden", "true");
    assert_eq!(displayed(&s), ["b", "d"]);
    a.metadata.borrow_mut().set("hidden", "false");

    // a search on the name of a version finds it
    game(&s, "c.nes")
        .metadata
        .borrow_mut()
        .set("name", "Other Title");
    s.get_index().borrow_mut().set_text_filter("other", false);
    assert_eq!(displayed(&s), ["Other Title"]);
    s.get_index().borrow_mut().set_text_filter("", false);
    assert_eq!(displayed(&s), ["a", "d"]);
}

#[test]
fn versions_borrow_the_media_of_their_game() {
    let env = setup();
    let s = group(&env);
    let [a, b] = ["a.nes", "b.nes"].map(|n| game(&s, n));
    for key in ["image", "thumbnail", "marquee", "video"] {
        a.metadata.borrow_mut().set(key, format!("/m/a-{key}"));
    }
    assert_eq!(b.get_image_path(), "");
    settings::set_bool(GROUP, true);
    assert_eq!(b.get_image_path(), "/m/a-image");
    assert_eq!(b.get_thumbnail_path(), "/m/a-thumbnail");
    assert_eq!(b.get_marquee_path(), "/m/a-marquee");
    assert_eq!(b.get_video_path(), "/m/a-video");
    // deleting the version must not delete them
    assert_eq!(b.own_image_path(), "");
    assert_eq!(b.own_thumbnail_path(), "");
    assert_eq!(b.own_marquee_path(), "");
    assert_eq!(b.own_video_path(), "");
    b.metadata.borrow_mut().set("image", "/m/b");
    assert_eq!(b.get_image_path(), "/m/b");
}

/// Batocera: the clones of an arcade system, from `arcaderoms.xml`.
#[test]
fn arcade_clones() {
    let env = setup();
    let files = ["10yard.zip", "10yardj.zip", "10yard85.zip", "100lionsa.zip"];
    let s = system_of(&env, PlatformId::Arcade, false, ".zip", &files);
    assert_eq!(displayed(&s).len(), 4);
    settings::set_bool(GROUP, true);
    // (100lionsa: its parent is not there)
    assert_eq!(displayed(&s).len(), 2);
    assert_eq!(game(&s, "10yard.zip").get_versions().len(), 3);
    assert!(game(&s, "100lionsa.zip").get_versions().is_empty());
}

/// A MiSTer's alternatives, with the folders shown or not.
#[test]
fn mister_alternatives() {
    let env = setup();
    let files = [
        "Commando X.mra",
        "Star Wars.mra",
        "_alternatives/_Commando X/Commando X (Rev A).mra",
        "_alternatives/_Commando X/Commando X (Rev B).mra",
        "_alternatives/_Osman/Osman.mra",
    ];
    let s = system_of(&env, PlatformId::Arcade, true, ".mra", &files);
    settings::set_bool(GROUP, true);
    assert_eq!(displayed(&s), ["Commando X", "Osman", "Star Wars"]);

    // folders: the one holding only versions of a game is left out
    settings::set_string("FolderViewMode", "always");
    let root = s.get_root_folder();
    assert_eq!(displayed(&s), ["_alternatives", "Commando X", "Star Wars"]);
    let alternatives = root.get_children_list_to_display()[0].clone();
    assert_eq!(
        names(&alternatives.get_children_list_to_display()),
        ["_Osman"]
    );

    // a version in another folder made the default one: the game's folder
    // shows the game, whose entry launches it
    let version = game(&s, "Commando X (Rev B).mra");
    version.set_default_version(&version);
    assert_eq!(displayed(&s), ["_alternatives", "Commando X", "Star Wars"]);
    assert!(game(&s, "Commando X.mra").get_default_version() == version);
    // the parent hidden: the versions are listed where they are
    game(&s, "Commando X.mra")
        .metadata
        .borrow_mut()
        .set("hidden", "true");
    assert_eq!(
        names(&alternatives.get_children_list_to_display()),
        ["_Commando X", "_Osman"]
    );
}

/// The keys go to the gamelist as paths of the system's folder, and are
/// neither media nor scraped.
#[test]
fn the_metadata_of_versions() {
    let _lock = crate::core::test_lock::lock();
    let decl = |key: &str| get_extended_mdd().iter().find(|d| d.key == key).unwrap();
    assert!(!decl(PARENT_KEY).is_media() && !decl(DEFAULT_KEY).is_media());
    assert!(decl("manual").is_media());

    let mut md = MetaDataList::new(GameMetadata);
    md.set(PARENT_KEY, "/roms/a.nes");
    md.import_scraped_metadata(&MetaDataList::new(GameMetadata));
    assert_eq!(md.get(PARENT_KEY), "/roms/a.nes");
    let mut element = crate::core::utils::xml_writer::Element::new("game");
    md.append_to_xml(&mut element, true, "/roms");
    assert_eq!(element.child_text(PARENT_KEY), "./a.nes");
}
