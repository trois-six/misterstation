use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::rc::Rc;

use super::*;
use crate::core::utils::pugixml::XmlDocument;
use crate::test_support::TempHome;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn touch(path: &Path) {
    write(path, "");
}

fn spec(xml: &str) -> MisterSpec {
    let mut doc = XmlDocument::new();
    assert!(doc.load_string(xml).ok());
    MisterSpec::from_system_node(doc.document_element().unwrap())
        .unwrap()
        .unwrap()
}

const NES: &str = r#"<system><name>nes</name>
    <mister rbf="_Console/NES" type="f" index="0" delay="1"/></system>"#;
const ARCADE: &str = r#"<system><name>arcade</name><mister mode="direct"/></system>"#;

fn mgl(rbf: &str, files: &str) -> String {
    format!("<mistergamedescription>\n\t<rbf>{rbf}</rbf>\n{files}</mistergamedescription>\n")
}

#[test]
fn paths_are_normalized_and_compared_without_case() {
    assert_eq!(
        normalize("/media/fat/games/NES/x.nes"),
        "/media/fat/games/NES/x.nes"
    );
    assert_eq!(normalize("/media//fat/./games/../x"), "/media/fat/x");
    // MiSTerStation's and mrext's home-relative form
    assert_eq!(
        normalize("/media/fat/games/NES/../../../../../media/fat/games/NES/x.nes"),
        "/media/fat/games/NES/x.nes"
    );
    assert_eq!(normalize("/.."), "/");
    assert_eq!(normalize(""), "/");
    assert!(same_or_inside(
        "/media/fat/games/NES/x.nes",
        "/media/fat/games/nes/X.NES"
    ));
    // a zip's member names the zip
    assert!(same_or_inside("/m/NES/x.zip/x.nes", "/m/NES/x.zip"));
    assert!(same_or_inside("/m/NES/x.zip/x.nes", "/m/NES/x.zip/"));
    assert!(!same_or_inside("/m/NES/x.zip2", "/m/NES/x.zip"));
    assert!(!same_or_inside("/m/NES", "/m/NES/x.zip"));
    assert!(!same_or_inside("/m", ""));
}

/// An MGL's files, resolved as Main resolves them (`scan_mgl`,
/// `mgl_games_path`, `HomeDir()`).
#[test]
fn mgl_files_as_main_reads_them() {
    let root = Path::new("/media/fat");
    let games = |files: &str| mgl_games(&mgl("_Console/NES", files), root);
    // absolute, as MiSTerStation and the favorites script write it
    assert_eq!(
        games(r#"<file delay="1" type="f" index="0" path="/media/usb0/games/NES/a.nes"/>"#),
        ["/media/usb0/games/NES/a.nes"]
    );
    // relative to the core's games folder, `..` included
    assert_eq!(
        games(
            r#"<file delay="1" type="f" index="0" path="sub/b.nes"/>
               <file delay="1" type="F" index="1" path="../../../../../media/fat/games/NES/c.nes"/>"#
        ),
        [
            "/media/fat/games/NES/sub/b.nes",
            "/media/fat/games/NES/c.nes"
        ]
    );
    // root="games": under Main's games folder; another root is dropped
    assert_eq!(
        games(
            r#"<file delay="1" type="s" index="0" root="games" path="/AO486/doom.vhd"/>
               <file delay="1" type="s" index="0" root="saves" path="x"/>"#
        ),
        ["/media/fat/games/AO486/doom.vhd"]
    );
    // an item missing what Main needs is not loaded
    assert!(
        games(
            r#"<file type="f" index="0" path="/a"/>
               <file delay="1" index="0" path="/b"/>
               <file delay="1" type="x" index="0" path="/c"/>
               <file delay="1" type="f" path="/d"/>
               <file delay="1" type="f" index="0"/>"#
        )
        .is_empty()
    );
    // a setname renames the core's games folder, unless same_dir="1"
    let set = |same_dir: &str| {
        mgl_games(
            &format!(
                "<mistergamedescription><rbf>_Console/NeoGeo</rbf>\
                 <setname{same_dir}>NeoGeo-MVS</setname>\
                 <file delay=\"1\" type=\"f\" index=\"1\" path=\"mslug.zip\"/>\
                 </mistergamedescription>"
            ),
            root,
        )
    };
    assert_eq!(set(""), ["/media/fat/games/NeoGeo-MVS/mslug.zip"]);
    assert_eq!(
        set(" same_dir=\"1\""),
        ["/media/fat/games/NeoGeo/mslug.zip"]
    );
    // names compared without case; no document, no file
    assert_eq!(
        mgl_games(
            r#"<MiSTerGameDescription><RBF>_Console/SNES</RBF><FILE Delay="2" TYPE="f" Index="0" PATH="z.sfc"/></MiSTerGameDescription>"#,
            root
        ),
        ["/media/fat/games/SNES/z.sfc"]
    );
    assert!(mgl_games("<other/>", root).is_empty());
    assert!(mgl_games("not xml <", root).is_empty());
    assert!(
        mgl_games(
            r#"<mistergamedescription><file delay="1" type="f" index="0" path="rel"/></mistergamedescription>"#,
            root
        )
        .is_empty(),
        "a relative path without a core"
    );
}

/// The favorites folder as Main's Cores menu lists it: MGLs and links,
/// in `_` folders, never the `cores` link, a hidden entry, another file.
#[test]
fn the_entries_of_main_s_favorites() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let fav = root.join(FOLDER);
    let r = root.display();
    write(
        &fav.join("Zelda.mgl"),
        &mgl(
            "_Console/SNES",
            "\t<file delay=\"2\" type=\"f\" index=\"0\" path=\"Zelda.sfc\"/>\n",
        ),
    );
    write(
        &fav.join("_RPG/FF.mgl"),
        &mgl(
            "_Console/SNES",
            &format!(
                "<file delay=\"2\" type=\"f\" index=\"0\" path=\"{r}/games/SNES/FF.zip/FF.sfc\"/>"
            ),
        ),
    );
    touch(&root.join("_Arcade/Pac.mra"));
    symlink(root.join("_Arcade/Pac.mra"), fav.join("Pac-Man.mra")).unwrap();
    fs::create_dir_all(fav.join("_Cores")).unwrap();
    symlink(
        "../../_Console/NES_20240101.rbf",
        fav.join("_Cores/NES.rbf"),
    )
    .unwrap();
    symlink(root.join("_Arcade/cores"), fav.join(CORES_LINK)).unwrap();
    touch(&fav.join("Plain/Hidden.mgl"));
    touch(&fav.join(".hidden.mgl"));
    touch(&fav.join("notes.txt"));
    touch(&fav.join("menu.rbf"));
    let entries = scan(&fav, root);
    let files: Vec<String> = entries
        .iter()
        .map(|e| e.file.strip_prefix(&fav).unwrap().display().to_string())
        .collect();
    assert_eq!(
        files,
        ["Pac-Man.mra", "Zelda.mgl", "_Cores/NES.rbf", "_RPG/FF.mgl"]
    );
    assert_eq!(entries[0].games, [format!("{r}/_Arcade/Pac.mra")]);
    assert_eq!(entries[1].games, [format!("{r}/games/SNES/Zelda.sfc")]);
    assert_eq!(entries[2].games, [format!("{r}/_Console/NES_20240101.rbf")]);
    assert!(entries[3].names(&format!("{r}/games/SNES/FF.zip")));
    assert!(!entries[3].names(&format!("{r}/games/SNES/FF")));
    assert!(scan(&root.join("missing"), root).is_empty());
}

/// What favoriting writes: the launch's MGL (no per-game choice), or a
/// link to a file Main loads itself, with the arcade cores' link.
#[test]
fn the_entry_a_favorite_writes() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let nes = spec(NES);
    let rom = root.join("games/NES/Super Mario (World).nes");
    touch(&rom);
    match new_entry(&nes, &rom, root).unwrap() {
        NewEntry::Mgl { name, xml } => {
            assert_eq!(name, "Super Mario (World).mgl");
            assert_eq!(
                xml,
                mgl(
                    "_Console/NES",
                    &format!(
                        "\t<file delay=\"1\" type=\"f\" index=\"0\" path=\"{}\"/>\n",
                        rom.display()
                    )
                )
            );
            assert_eq!(mgl_games(&xml, root), [rom.display().to_string()]);
        }
        other @ NewEntry::Link { .. } => panic!("{other:?}"),
    }
    // an MGL of the games folder (Main loads it itself): a link
    let own = root.join("games/NES/Hack.mgl");
    assert_eq!(
        new_entry(&nes, &own, root).unwrap(),
        NewEntry::Link {
            name: "Hack.mgl".into(),
            target: own,
            cores: None
        }
    );
    // an arcade game: a link, and the cores of its arcade folder
    let mra = root.join("_Arcade/_Organized/1942.mra");
    assert_eq!(
        new_entry(&spec(ARCADE), &mra, root).unwrap(),
        NewEntry::Link {
            name: "1942.mra".into(),
            target: mra,
            cores: Some(root.join("_Arcade/cores"))
        }
    );
    // no MGL equivalent: an archive extracted before the launch
    assert!(new_entry(&nes, &root.join("games/NES/x.nes.gz"), root).is_err());
}

/// Favoriting writes one entry (an unused name), un-favoriting removes
/// the entries naming the game and nothing else.
#[test]
fn favorites_are_added_and_removed() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let fav = root.join(FOLDER);
    let nes = spec(NES);
    let rom = root.join("games/NES/Zelda.nes");
    let other = root.join("games/NES/Other/Zelda.nes");
    touch(&rom);
    touch(&other);
    // the folder is made by the first favorite
    let file = add(&fav, None, root, &nes, &rom).unwrap().unwrap();
    assert_eq!(file, fav.join("Zelda.mgl"));
    assert!(
        add(&fav, None, root, &nes, &rom).unwrap().is_none(),
        "already there"
    );
    // another game of the same file name
    let second = add(&fav, None, root, &nes, &other).unwrap().unwrap();
    assert_eq!(second, fav.join("Zelda (2).mgl"));
    // the same game written by Main's favorites script, in a `_` folder,
    // and the user's own entries
    write(
        &fav.join("_Mine/Zelda.mgl"),
        &mgl(
            "_Console/NES",
            "<file delay=\"1\" type=\"f\" index=\"0\" path=\"Zelda.nes\"/>",
        ),
    );
    write(&fav.join("_Mine/Notes.mgl"), &mgl("_Console/NES", ""));
    let rom_text = rom.to_string_lossy().into_owned();
    let mut removed = remove(&fav, root, &rom_text);
    removed.sort();
    assert_eq!(
        removed,
        [fav.join("Zelda.mgl"), fav.join("_Mine/Zelda.mgl")]
    );
    assert!(fav.join("Zelda (2).mgl").exists());
    assert!(fav.join("_Mine/Notes.mgl").exists());
    assert!(remove(&fav, root, &rom_text).is_empty());

    // an arcade favorite: the link and the cores link, made once
    let arcade = spec(ARCADE);
    let mra = root.join("_Arcade/Pac.mra");
    touch(&mra);
    let link = add(&fav, None, root, &arcade, &mra).unwrap().unwrap();
    assert_eq!(fs::read_link(&link).unwrap(), mra);
    assert_eq!(
        fs::read_link(fav.join(CORES_LINK)).unwrap(),
        root.join("_Arcade/cores")
    );
    // a `cores` the user made is kept
    fs::remove_file(fav.join(CORES_LINK)).unwrap();
    fs::create_dir(fav.join(CORES_LINK)).unwrap();
    let mra2 = root.join("_Arcade/Galaga.mra");
    touch(&mra2);
    add(&fav, None, root, &arcade, &mra2).unwrap().unwrap();
    assert!(fav.join(CORES_LINK).is_dir());
    assert_eq!(
        remove(&fav, root, &mra.to_string_lossy()),
        [fav.join("Pac.mra")]
    );
    assert!(mra.exists(), "the game itself is never touched");
    assert!(fav.join(CORES_LINK).is_dir());
}

/// The systems of a fake card (`root` as Main's root): NES (an MGL
/// launch), the arcade, two systems sharing the Neo Geo folder, and
/// Main's favorites; loaded as the web API loads one.
fn load_card(home: &TempHome, root: &Path) -> Vec<SystemDataRef> {
    crate::test_support::set_gamelist_settings();
    let r = root.display();
    fs::write(
        home.es_dir().join("es_systems.cfg"),
        format!(
            "<systemList>\
             <system><name>nes</name><path>{r}/games/NES</path><extension>.nes .zip .mgl</extension>\
             <command>mister</command><platform>nes</platform>\
             <mister rbf=\"_Console/NES\" type=\"f\" index=\"0\" delay=\"1\"/></system>\
             <system><name>arcade</name><path>{r}/_Arcade</path><extension>.mra .mgl</extension>\
             <command>mister</command><platform>arcade</platform><mister mode=\"direct\"/></system>\
             <system><name>neogeo</name><path>{r}/games/NEOGEO</path><extension>.neo</extension>\
             <command>mister</command><platform>neogeo</platform>\
             <mister rbf=\"_Console/NeoGeo\" type=\"f\" index=\"1\" delay=\"1\"/></system>\
             <system><name>neogeomvs</name><path>{r}/games/NEOGEO</path><extension>.neo</extension>\
             <command>mister</command><platform>neogeo</platform>\
             <mister rbf=\"_Console/NeoGeo\" type=\"f\" index=\"1\" delay=\"1\"/></system>\
             <system><name>misterfavorites</name><path>{r}/_@Favorites</path>\
             <extension>.mgl .mra .rbf</extension><command>mister</command><platform>ignore</platform>\
             <mister mode=\"direct\" browse=\"main\"/></system>\
             </systemList>"
        ),
    )
    .unwrap();
    ["nes", "arcade", "neogeo", "neogeomvs", "misterfavorites"]
        .into_iter()
        .map(|name| SystemData::load_system_named(name).unwrap())
        .collect()
}

fn game(system: &SystemDataRef, name: &str) -> FileDataRef {
    system.get_root_folder().get_children_by_filename()[name].clone()
}

fn favorite(file: &FileDataRef) -> bool {
    file.metadata.borrow().get("favorite") == "true"
}

/// At load: the games Main's favorites name are favorites (not one two
/// systems list), quietly; the favorites show their games' names and
/// artwork, else their file names.
#[test]
fn main_s_favorites_at_load() {
    let home = TempHome::new();
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let r = root.display();
    touch(&root.join("games/NES/Zelda.nes"));
    touch(&root.join("games/NES/Metroid.zip"));
    touch(&root.join("games/NES/Kid.nes"));
    write(
        &root.join("games/NES/gamelist.xml"),
        &format!(
            "<gameList><game><path>./Zelda.nes</path><name>The Legend of Zelda</name>\
             <image>{r}/games/NES/images/zelda.png</image><desc>Hyrule</desc>\
             <playcount>7</playcount></game></gameList>"
        ),
    );
    touch(&root.join("_Arcade/Pac.mra"));
    touch(&root.join("games/NEOGEO/mslug.neo"));
    let fav = root.join(FOLDER);
    // written by Main's favorites script (a relative path), by
    // MiSTerStation (absolute, a zip's member), a link, an ambiguous one
    write(
        &fav.join("Zelda.mgl"),
        &mgl(
            "_Console/NES",
            "<file delay=\"1\" type=\"f\" index=\"0\" path=\"zelda.NES\"/>",
        ),
    );
    write(
        &fav.join("_Mine/Metroid.mgl"),
        &mgl(
            "_Console/NES",
            &format!(
                "<file delay=\"1\" type=\"f\" index=\"0\" path=\"{r}/games/NES/Metroid.zip/Metroid.nes\"/>"
            ),
        ),
    );
    symlink(root.join("_Arcade/Pac.mra"), fav.join("Pac-Man.mra")).unwrap();
    write(
        &fav.join("Slug.mgl"),
        &mgl(
            "_Console/NeoGeo",
            &format!(
                "<file delay=\"1\" type=\"f\" index=\"1\" path=\"{r}/games/NEOGEO/mslug.neo\"/>"
            ),
        ),
    );
    write(
        &fav.join("Gone.mgl"),
        &mgl(
            "_Console/NES",
            "<file delay=\"1\" type=\"f\" index=\"0\" path=\"Gone.nes\"/>",
        ),
    );
    let systems = load_card(&home, root);
    let [nes, arcade, neogeo, mvs, favorites] = systems.as_slice() else {
        unreachable!()
    };
    apply_from(root, &systems);

    let zelda = game(nes, "Zelda.nes");
    assert!(favorite(&zelda));
    assert!(!zelda.metadata.borrow().was_changed(), "nothing to save");
    assert!(favorite(&game(nes, "Metroid.zip")));
    assert!(!favorite(&game(nes, "Kid.nes")));
    assert!(favorite(&game(arcade, "Pac.mra")));
    // a game two systems list: no heart, as Degauss
    assert!(!favorite(&game(neogeo, "mslug.neo")));
    assert!(!favorite(&game(mvs, "mslug.neo")));

    // the favorites show their games
    let shown = game(favorites, "Zelda.mgl");
    {
        let md = shown.metadata.borrow();
        assert_eq!(md.get("name"), "The Legend of Zelda");
        assert_eq!(md.get("desc"), "Hyrule");
        assert_eq!(md.get("image"), format!("{r}/games/NES/images/zelda.png"));
        // not the game's own state
        assert_eq!(md.get("playcount"), "0");
        assert_eq!(md.get("favorite"), "false");
        assert!(!md.was_changed());
    }
    let folder = game(favorites, "_Mine");
    let metroid = folder.get_children_by_filename()["Metroid.mgl"].clone();
    assert_eq!(metroid.metadata.borrow().get("name"), "Metroid");
    assert_eq!(
        game(favorites, "Pac-Man.mra").metadata.borrow().get("name"),
        "Pac"
    );
    // an ambiguous game still shows (its name is the same in both)
    assert_eq!(
        game(favorites, "Slug.mgl").metadata.borrow().get("name"),
        game(neogeo, "mslug.neo").metadata.borrow().get("name")
    );
    // nothing found: the file's name, as Main
    assert_eq!(
        game(favorites, "Gone.mgl").metadata.borrow().get("name"),
        "Gone"
    );
    assert!(Rc::ptr_eq(&shown.get_system(), favorites));
}

/// ES's favorite flag changed: Main's favorites follow, not for one of
/// Main's favorites itself.
#[test]
fn a_favorite_toggle_writes_main_s_favorites() {
    let home = TempHome::new();
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    touch(&root.join("games/NES/Zelda.nes"));
    touch(&root.join("_Arcade/Pac.mra"));
    write(&root.join("_@Favorites/Kept.mgl"), &mgl("_Console/NES", ""));
    let systems = load_card(&home, root);
    let fav = root.join(FOLDER);
    let zelda = game(&systems[0], "Zelda.nes");
    zelda.metadata.borrow_mut().set("favorite", "true");
    sync_favorite(&zelda, root, None);
    let written = fs::read_to_string(fav.join("Zelda.mgl")).unwrap();
    assert!(written.contains("<rbf>_Console/NES</rbf>"), "{written}");
    let pac = game(&systems[1], "Pac.mra");
    pac.metadata.borrow_mut().set("favorite", "true");
    sync_favorite(&pac, root, None);
    assert!(fav.join("Pac.mra").is_symlink());
    assert!(fav.join(CORES_LINK).is_symlink());

    zelda.metadata.borrow_mut().set("favorite", "false");
    sync_favorite(&zelda, root, None);
    assert!(!fav.join("Zelda.mgl").exists());
    // one of Main's favorites: ES's flag only
    let kept = game(&systems[4], "Kept.mgl");
    kept.metadata.borrow_mut().set("favorite", "true");
    sync_favorite(&kept, root, None);
    kept.metadata.borrow_mut().set("favorite", "false");
    sync_favorite(&kept, root, None);
    assert!(fav.join("Kept.mgl").exists());
    let mut left: Vec<String> = fs::read_dir(&fav)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, ["Kept.mgl", "Pac.mra", "cores"]);
}

/// Degauss's choice of a place: the favorites folder's first-level `_`
/// folders; the entry goes to the chosen one, the `cores` link to the
/// favorites folder, never anywhere else.
#[test]
fn a_new_favorite_goes_to_the_chosen_folder() {
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    let fav = root.join(FOLDER);
    assert!(places(&fav).is_empty(), "no folder");
    fs::create_dir_all(fav.join("_Shmups/_Deeper")).unwrap();
    fs::create_dir_all(fav.join("_Platformers")).unwrap();
    fs::create_dir_all(fav.join("Plain")).unwrap();
    fs::create_dir_all(fav.join("._Hidden")).unwrap();
    touch(&fav.join("_NotAFolder.mgl"));
    assert_eq!(places(&fav), ["_Platformers", "_Shmups"]);

    let nes = spec(NES);
    let rom = root.join("games/NES/Zelda.nes");
    touch(&rom);
    let file = add(&fav, Some("_Shmups"), root, &nes, &rom)
        .unwrap()
        .unwrap();
    assert_eq!(file, fav.join("_Shmups/Zelda.mgl"));
    // an entry of any folder names the game: not written twice
    assert!(add(&fav, None, root, &nes, &rom).unwrap().is_none());
    // a place gone in the meantime is made again
    let other = root.join("games/NES/Metroid.nes");
    touch(&other);
    let made = add(&fav, Some("_New"), root, &nes, &other)
        .unwrap()
        .unwrap();
    assert_eq!(made, fav.join("_New/Metroid.mgl"));
    // never outside the favorites folder
    for bad in ["Plain", "_A/../..", "/tmp", "_A/_B"] {
        assert!(add(&fav, Some(bad), root, &nes, &other).is_err(), "{bad}");
    }

    // an arcade link in a `_` folder: `cores` in the favorites folder,
    // where Main looks for it (the link's first `_` folder)
    let arcade = spec(ARCADE);
    let mra = root.join("_Arcade/Pac.mra");
    touch(&mra);
    let link = add(&fav, Some("_Platformers"), root, &arcade, &mra)
        .unwrap()
        .unwrap();
    assert_eq!(link, fav.join("_Platformers/Pac.mra"));
    assert_eq!(fs::read_link(&link).unwrap(), mra);
    assert!(fav.join(CORES_LINK).is_symlink());
    assert!(!fav.join("_Platformers").join(CORES_LINK).exists());
    // un-favoriting removes it from its folder
    assert_eq!(
        remove(&fav, root, &mra.to_string_lossy()),
        [fav.join("_Platformers/Pac.mra")]
    );
}

/// The places a favorite toggle offers: only when the folder has `_`
/// folders and a new entry is to be written; the chosen one is used.
#[test]
fn the_places_a_favorite_toggle_offers() {
    let home = TempHome::new();
    let t = tempfile::tempdir().unwrap();
    let root = t.path();
    touch(&root.join("games/NES/Zelda.nes"));
    write(&root.join("_@Favorites/Kept.mgl"), &mgl("_Console/NES", ""));
    let systems = load_card(&home, root);
    let fav = root.join(FOLDER);
    let zelda = game(&systems[0], "Zelda.nes");
    // not a favorite: nothing to offer
    assert!(places_for(&zelda, root).is_empty());
    zelda.metadata.borrow_mut().set("favorite", "true");
    // no `_` folder: no question, the folder itself
    assert!(places_for(&zelda, root).is_empty());
    fs::create_dir(fav.join("_Mine")).unwrap();
    assert_eq!(places_for(&zelda, root), ["_Mine"]);
    // an entry of the favorites folder: ES's flag only, no question
    let kept = game(&systems[4], "Kept.mgl");
    kept.metadata.borrow_mut().set("favorite", "true");
    assert!(places_for(&kept, root).is_empty());

    sync_favorite(&zelda, root, Some("_Mine"));
    assert!(fav.join("_Mine/Zelda.mgl").is_file());
    // already named: nothing to ask
    assert!(places_for(&zelda, root).is_empty());
    zelda.metadata.borrow_mut().set("favorite", "false");
    sync_favorite(&zelda, root, None);
    assert!(!fav.join("_Mine/Zelda.mgl").exists());
    assert!(fav.join("_Mine").is_dir(), "the folder is kept");
}

/// The UI's toggle (`guis::gui_mister_favorite`): without `_` folders the
/// entry is written at once; with some, a menu asks, and closing it
/// without a choice writes to the favorites folder itself (the default).
#[test]
fn the_ui_asks_where_a_new_favorite_goes() {
    use crate::app::guis::gui_mister_favorite;
    use crate::core::window;

    let home = TempHome::new();
    let t = tempfile::tempdir().unwrap();
    let layout = Layout::under(t.path());
    let root = layout.fat.clone();
    touch(&root.join("games/NES/Zelda.nes"));
    touch(&root.join("games/NES/Metroid.nes"));
    let systems = load_card(&home, &root);
    let fav = root.join(FOLDER);
    game_drives::set_test_layout(Some(layout));
    super::super::framebuffer::set_test_is_mister(Some(true));
    let stack = window::get_gui_stack_size();

    let zelda = game(&systems[0], "Zelda.nes");
    zelda.metadata.borrow_mut().set("favorite", "true");
    gui_mister_favorite::favorite_changed(&zelda);
    assert!(fav.join("Zelda.mgl").is_file());
    assert_eq!(window::get_gui_stack_size(), stack, "nothing asked");

    fs::create_dir(fav.join("_Mine")).unwrap();
    let metroid = game(&systems[0], "Metroid.nes");
    metroid.metadata.borrow_mut().set("favorite", "true");
    gui_mister_favorite::favorite_changed(&metroid);
    assert_eq!(window::get_gui_stack_size(), stack + 1, "the place asked");
    assert!(!fav.join("Metroid.mgl").exists());
    window::remove_gui(window::peek_gui_id().unwrap());
    window::flush_deferred();
    assert_eq!(window::get_gui_stack_size(), stack);
    assert!(fav.join("Metroid.mgl").is_file(), "the default place");
    assert!(!fav.join("_Mine/Metroid.mgl").exists());

    // un-favoriting never asks
    metroid.metadata.borrow_mut().set("favorite", "false");
    gui_mister_favorite::favorite_changed(&metroid);
    assert_eq!(window::get_gui_stack_size(), stack);
    assert!(!fav.join("Metroid.mgl").exists());

    super::super::framebuffer::set_test_is_mister(None);
    game_drives::set_test_layout(None);
}
