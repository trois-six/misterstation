//! The tables here are synthesized in the format of `PACK_FORMAT.md`
//! (no file of the published databases is copied).

use std::path::Path;

use image::{DynamicImage, ImageFormat};

use super::*;
use crate::app::scrapers::scraper::test_util::{Home, finish, home};
use crate::app::scrapers::scraper::{MDResolveHandle, ScraperQuery, ScraperSearchResult};
use crate::core::async_handle::{AsyncHandle, AsyncHandleStatus};

fn picture(format: ImageFormat) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(8, 6, image::Rgb([9, 8, 7])));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, format).unwrap();
    out.into_inner()
}

fn put(dir: &Path, rel: &str, data: &[u8]) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

const MARIO: &str = "Super Mario World (USA)";

/// A pack folder (`<root>/docs`) with SNES boxes and screenshots, Game
/// Boy Color boxes and arcade boxes; the CRC of `rom` indexed for
/// "Renamed Game (USA)".
fn pack(root: &Path, rom: &[u8]) {
    let jpg = picture(ImageFormat::Jpeg);
    let png = picture(ImageFormat::Png);
    let crc = format!("{:08x}", crc32fast::hash(rom));
    put(root, &format!("docs/SNES/Artwork/{MARIO}.jpg"), &jpg);
    put(root, "docs/SNES/Artwork/F-Zero (USA).jpg", &jpg);
    put(root, "docs/SNES/Artwork/Renamed Game (USA).jpg", &jpg);
    put(
        root,
        "docs/SNES/Artwork/index.tsv",
        format!(
            "#name\tcrc\tsize\tkey\n\
             {MARIO}\tb19ed489\t524288\t{MARIO}\n\
             Super Mario World (Europe) (Rev 1)\t\t\t{MARIO}\n\
             F-Zero (USA)\taa0e31de\t524288\tF-Zero (USA)\n\
             Super Mario Kart (USA)\t\t\tMissing Picture (USA)\n\
             Renamed Game (USA)\t{crc}\t{}\tRenamed Game (USA)\n",
            rom.len()
        )
        .as_bytes(),
    );
    put(
        root,
        "docs/SNES/Artwork/gameinfo.tsv",
        format!(
            "#key\tname\tyear\tgenre\tdeveloper\tplayers\n\
             {MARIO}\tSuper Mario World\t1990\tPlatform\tNintendo EAD\t1-2\n\
             F-Zero (USA)\tF-Zero\t\t\t\t\n"
        )
        .as_bytes(),
    );
    put(
        root,
        "docs/SNES/Artwork/synopsis_en.tsv",
        format!("#key\tsynopsis\n{MARIO}\tMario rescues the princess.\n").as_bytes(),
    );
    put(
        root,
        "docs/SNES/Artwork/synopsis_fr.tsv",
        format!("#key\tsynopsis\n{MARIO}\tMario sauve la princesse.\n").as_bytes(),
    );
    put(root, &format!("docs/SNES/Screenshots/{MARIO}.png"), &png);
    put(
        root,
        "docs/SNES/Screenshots/index.tsv",
        format!("#name\tcrc\tsize\tkey\n{MARIO}\t\t\t{MARIO}\n").as_bytes(),
    );
    put(root, "docs/GBC/Artwork/Shared Game (USA).jpg", &jpg);
    put(root, "docs/Arcade/Artwork/sfa3.jpg", &jpg);
    put(root, "docs/Arcade/Artwork/shocktro.jpg", &jpg);
    put(
        root,
        "docs/Arcade/Artwork/index.tsv",
        b"#name\tcrc\tsize\tkey\nsfa3\t\t\tsfa3\nsfa3u\t\t\tsfa3\nshocktro\t\t\tshocktro\n",
    );
    put(
        root,
        "docs/Arcade/Artwork/gameinfo.tsv",
        b"#key\tname\tyear\tgenre\tdeveloper\tplayers\nsfa3\tStreet Fighter Alpha 3\t1998\tFighting\tCapcom\t2\n",
    );
}

struct Env {
    _home: Home,
    dir: tempfile::TempDir,
}

fn env(rom: &[u8]) -> Env {
    let home = home();
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path(), rom);
    settings::set_string(FOLDER_SETTING, dir.path().to_str().unwrap());
    settings::set_string("ScrapperImageSrc", "ss");
    settings::set_string("ScrapperThumbSrc", "box-2D");
    settings::set_bool("ScrapeTitleShot", true);
    release_cache();
    Env { _home: home, dir }
}

fn query(dir: &Path, platform: PlatformId, file: &str, data: &[u8]) -> ScraperQuery {
    let roms = dir.join("roms");
    std::fs::create_dir_all(&roms).unwrap();
    let path = roms.join(file);
    std::fs::write(&path, data).unwrap();
    ScraperQuery {
        platform_ids: vec![platform],
        media_root: roms.to_str().unwrap().to_owned(),
        path: path.to_str().unwrap().to_owned(),
        screen_size: (320, 240),
        unattended: true,
        ..ScraperQuery::default()
    }
}

fn run(query: &ScraperQuery) -> Result<Vec<ScraperSearchResult>, String> {
    let mut handle = SCRAPER.search(query);
    match finish(handle.as_mut()) {
        AsyncHandleStatus::Done => Ok(handle.get_results().clone()),
        _ => Err(handle.get_status_string()),
    }
}

fn names(results: &[ScraperSearchResult]) -> Vec<String> {
    results
        .iter()
        .map(|r| r.mdl.get("name").to_owned())
        .collect()
}

#[test]
fn an_exact_key_gives_the_metadata_and_pictures() {
    let e = env(b"rom");
    let q = query(
        e.dir.path(),
        PlatformId::SuperNintendo,
        &format!("{MARIO}.sfc"),
        b"x",
    );
    let results = run(&q).unwrap();
    assert_eq!(results.len(), 1);
    let r = &results[0];
    assert_eq!(r.scraper, NAME);
    assert_eq!(r.mdl.get("name"), "Super Mario World");
    assert_eq!(r.mdl.get("desc"), "Mario rescues the princess.");
    assert!(r.mdl.get("releasedate").starts_with("19900101"));
    assert_eq!(r.mdl.get("developer"), "Nintendo EAD");
    assert_eq!(r.mdl.get("players"), "1-2");
    assert_eq!(r.mdl.get("genre"), "Platform");
    assert_eq!(r.mdl.get("rating"), "-1");
    let docs = e.dir.path().join("docs/SNES");
    // IMAGE SOURCE screenshot: the screenshot pack; BOX SOURCE: the boxes
    assert_eq!(
        r.image_url,
        file_url(&format!("{}/Screenshots/{MARIO}.png", docs.display()))
    );
    assert_eq!(r.image_type, ".png");
    assert_eq!(
        r.media_url("thumbnail").unwrap().0,
        file_url(&format!("{}/Artwork/{MARIO}.jpg", docs.display()))
    );
    // no title screen pack
    assert!(r.media_url("titleshot").is_none());
    assert_eq!(r.thumbnail_url, r.image_url);
}

#[test]
fn the_index_resolves_names_crcs_tags_and_titles() {
    let e = env(b"renamed rom content");
    let snes = |file: &str, data: &[u8]| {
        run(&query(e.dir.path(), PlatformId::SuperNintendo, file, data)).unwrap()
    };
    // 2. another dump's name
    assert_eq!(
        names(&snes("Super Mario World (Europe) (Rev 1).sfc", b"x")),
        ["Super Mario World"]
    );
    // 4. a renamed file, by its CRC and size
    let r = snes("my file.sfc", b"renamed rom content");
    assert_eq!(names(&r), ["Renamed Game"]);
    // ... behind a copier header too
    let mut headered = vec![0u8; 512];
    headered.extend(b"renamed rom content");
    // (no headerless CRC: the size is not a copier's 512 + n KiB)
    assert!(snes("other.sfc", &headered).is_empty());
    // 5. the title without tags, when it names one game
    assert_eq!(names(&snes("F-Zero (NTSC) [!].sfc", b"x")), ["F-Zero"]);
    // a key whose picture is missing falls through
    assert!(snes("Super Mario Kart (USA).sfc", b"x").is_empty());
    // the background scraper takes nothing it is not sure of
    assert!(snes("Unknown (USA).sfc", b"x").is_empty());

    // 3. a trailing (setname), and an MRA's <setname>
    let arcade = |file: &str, data: &[u8]| {
        run(&query(e.dir.path(), PlatformId::Arcade, file, data)).unwrap()
    };
    assert_eq!(
        names(&arcade("Shock Troopers (set 1) (shocktro).zip", b"x")),
        ["shocktro"]
    );
    let mra = b"<misterromdescription><setname>sfa3u</setname></misterromdescription>";
    let r = arcade("Street Fighter Alpha 3 (USA 980904).mra", mra);
    assert_eq!(names(&r), ["Street Fighter Alpha 3"]);
    assert!(
        r[0].image_url.ends_with("/docs/Arcade/Artwork/sfa3.jpg"),
        "{}",
        r[0].image_url
    );
}

#[test]
fn siblings_and_manual_searches() {
    // (a CRC no game file of this test has)
    let e = env(b"renamed rom content");
    // a Game Boy game the databases file under Game Boy Color
    let r = run(&query(
        e.dir.path(),
        PlatformId::GameBoy,
        "Shared Game (USA).gb",
        b"x",
    ))
    .unwrap();
    assert_eq!(names(&r), ["Shared Game"]);
    assert!(r[0].image_url.contains("/docs/GBC/Artwork/"));

    // a manual search lists the near names; a typed name searches
    let mut q = query(e.dir.path(), PlatformId::SuperNintendo, "Mario.sfc", b"x");
    q.unattended = false;
    assert_eq!(names(&run(&q).unwrap()), ["Super Mario World"]);
    q.name_override = "zero".to_owned();
    assert_eq!(names(&run(&q).unwrap()), ["F-Zero"]);
    q.name_override = MARIO.to_owned();
    assert_eq!(names(&run(&q).unwrap()), ["Super Mario World"]);
}

#[test]
fn a_system_without_database_says_where_it_looked() {
    let e = env(b"x");
    let q = query(e.dir.path(), PlatformId::SegaSaturn, "Game.chd", b"x");
    let error = run(&q).unwrap_err();
    assert!(
        error.starts_with("NO MISTER ARTWORK DATABASE FOR SATURN IN "),
        "{error}"
    );
    // a platform the databases do not have: no result, no error
    let q = query(e.dir.path(), PlatformId::Amiga, "Game.adf", b"x");
    assert!(run(&q).unwrap().is_empty());
    assert!(!knows_platform(PlatformId::Amiga));
    assert!(knows_platform(PlatformId::SuperNintendo));
}

#[test]
fn the_ui_language_picks_the_description() {
    let e = env(b"x");
    crate::core::system_conf::set("system.language", "fr_FR");
    let q = query(
        e.dir.path(),
        PlatformId::SuperNintendo,
        &format!("{MARIO}.sfc"),
        b"x",
    );
    let r = run(&q).unwrap();
    crate::core::system_conf::set("system.language", "");
    assert_eq!(r[0].mdl.get("desc"), "Mario sauve la princesse.");
}

#[test]
fn the_pictures_are_copied_to_the_media_folders() {
    let e = env(b"x");
    let q = query(
        e.dir.path(),
        PlatformId::SuperNintendo,
        &format!("{MARIO}.sfc"),
        b"x",
    );
    let result = run(&q).unwrap().remove(0);
    let mut resolve = MDResolveHandle::from_query(&result, &q, true);
    assert_eq!(finish(&mut resolve), AsyncHandleStatus::Done);
    let md = &resolve.get_result().mdl;
    let image = md.get("image");
    assert!(
        image.ends_with(&format!("/images/{MARIO}-image.png")),
        "{image}"
    );
    assert!(Path::new(image).exists());
    assert!(Path::new(md.get("thumbnail")).exists());

    // a server's file:// URL is never read
    let mut foreign = result.clone();
    foreign.scraper = "ScreenScraper".to_owned();
    std::fs::remove_file(image).unwrap();
    let mut resolve = MDResolveHandle::from_query(&foreign, &q, true);
    finish(&mut resolve);
    assert!(!Path::new(image).exists());
}

#[test]
fn folders_roots_and_databases() {
    let e = env(b"x");
    assert_eq!(
        folders_for(&[PlatformId::GameBoy], ".gb"),
        ["GAMEBOY", "GBC"]
    );
    assert_eq!(
        folders_for(&[PlatformId::NintendoEntertainmentSystem], ".FDS"),
        ["FDS", "NES"]
    );
    assert_eq!(
        folders_for(&[PlatformId::SegaGenesis, PlatformId::SegaMegaDrive], ".md"),
        ["Genesis"]
    );
    // every platform's folder is a published system
    for p in [
        PlatformId::Threedo,
        PlatformId::WonderswanColor,
        PlatformId::Supergrafx,
    ] {
        for f in folders_for(&[p], "") {
            assert!(SYSTEMS.iter().any(|s| s.folder == f), "{f}");
        }
    }

    // the folder holding docs/, docs itself, a file:// URL
    let root = e.dir.path().to_str().unwrap().to_owned();
    assert_eq!(docs_roots(), [format!("{root}/docs")]);
    settings::set_string(FOLDER_SETTING, &format!("{root}/docs/"));
    assert_eq!(docs_roots(), [format!("{root}/docs")]);
    settings::set_string(FOLDER_SETTING, &format!("file://{root}"));
    assert_eq!(docs_roots(), [format!("{root}/docs")]);
    settings::set_string(FOLDER_SETTING, "");
    assert_eq!(docs_roots().len(), 1);
    assert!(docs_roots()[0].ends_with("/.emulationstation/mister-artwork/docs"));

    // Update_All's sections and URLs
    let snes = SYSTEMS.iter().find(|s| s.folder == "SNES").unwrap();
    assert_eq!(
        database(snes, Pack::Boxes, "box3d"),
        (
            "chipster6502/artworkdb-snes".to_owned(),
            "https://raw.githubusercontent.com/chipster6502/artworkdb-nintendo-consoles/db/snes_box3d.json.zip".to_owned()
        )
    );
    assert_eq!(
        database(snes, Pack::Screenshots, "box3d").0,
        "chipster6502/artworkdb-snes-screenshots"
    );
    assert!(
        database(snes, Pack::Titles, "")
            .1
            .ends_with("/snes_title.json.zip")
    );
    assert_eq!(
        style_of("https://x/db/snes_MIXRBV2.json.zip?x=1"),
        "mixrbv2"
    );
    assert_eq!(style_of("https://x/db/snes.json.zip"), "box2d");
    assert_eq!(SYSTEMS.len(), 39);
}

#[test]
fn tables_tolerate_missing_and_short_rows() {
    let dir = tempfile::tempdir().unwrap();
    put(dir.path(), "A/Artwork/Key.jpg", b"jpg");
    put(
        dir.path(),
        "A/Artwork/index.tsv",
        b"#c\nshort\trow\n\nName\tzz\t\tKey\n\t\t\t\n",
    );
    let index =
        PackIndex::load(format!("{}/A/Artwork", dir.path().display()), Pack::Boxes).unwrap();
    assert_eq!(index.by_name.len(), 1);
    assert!(index.by_crc.is_empty());
    assert_eq!(trailing_tag("Game (set 1) (key)").as_deref(), Some("key"));
    assert_eq!(trailing_tag("(key)"), None);
    assert_eq!(trailing_tag("Game"), None);
    // a missing table
    assert_eq!(read_table("/nonexistent/index.tsv"), Ok(None));
    // the image packs by IMAGE SOURCE
    assert_eq!(image_packs("sstitle")[0], Pack::Titles);
    assert_eq!(image_packs("box-3D")[0], Pack::Boxes);
    assert!(image_packs("").is_empty());
    assert_eq!(Pack::Titles.dir(), "Titles");
    assert_eq!(Pack::Screenshots.ext(), ".png");
}
