//! Characterization of Main_MiSTer's Neo Geo catalogue rules
//! (`neogeo_scan_xml`, `neogeo_get_altname`).

use std::fmt::Write as _;
use std::fs;

use super::*;
use crate::core::utils::file_system_util::get_directory_files;

/// Lines of the core's `releases/romsets.xml` (Darksoft sets) and of its
/// `xml.md` (a MAME set), with an entry of each kind the rules tell apart.
const CATALOGUE: &str = r#"<!-- This file must be placed into NeoGeo dir. -->
<romsets>
	<!-- ROMs working with 32MB SDRAM -->
	<romset name="2020bb" altname="2020 Super Baseball" publisher="SNK / Pallas" year="1991"/>
	<romset name="burningfh,brningfh" altname="Burning Fight (NGH-018, US)" publisher="SNK" year="1991"/>
	<romset name="mslug" altname="Metal Slug: Super Vehicle-001" publisher="Nazca" year="1996"/>
	<romset name="aof"  pcm="1" altname="Art of Fighting">
		<file  name="044-p1.p1" type="P"  index="4"  offset="0"/>
	</romset>
	<romset name="secret" altname="Hidden one" hide="1"/>
	<romset name="noname"/>
	<romset name="later,MSLUG" altname="Not the first"/>
	<group><ROMSET NAME="deep" ALTNAME="Deeper"/></group>
</romsets>
"#;

fn catalogue(xml: &str) -> Catalogue {
    let mut doc = XmlDocument::new();
    doc.load_string(xml);
    Catalogue::from_document(&doc)
}

fn titled(s: &str) -> SetMatch {
    SetMatch::Titled(s.to_owned())
}

#[test]
fn catalogue_names_its_sets() {
    let c = catalogue(CATALOGUE);
    assert_eq!(c.len(), 8);
    assert_eq!(c.lookup("2020bb"), Some(titled("2020 Super Baseball")));
    // case ignored
    assert_eq!(
        c.lookup("MSlug"),
        Some(titled("Metal Slug: Super Vehicle-001"))
    );
    // an entry with files (a MAME set)
    assert_eq!(c.lookup("aof"), Some(titled("Art of Fighting")));
    // the first of several names: the title; a later one: after it, as
    // spelled on the card
    assert_eq!(
        c.lookup("burningfh"),
        Some(titled("Burning Fight (NGH-018, US)"))
    );
    assert_eq!(
        c.lookup("BrningFH"),
        Some(titled("Burning Fight (NGH-018, US) (BrningFH)"))
    );
    // hide: not listed
    assert_eq!(c.lookup("secret"), Some(SetMatch::Hidden));
    // no altname (Main: "No name"): the file's own name
    assert_eq!(c.lookup("noname"), Some(SetMatch::Untitled));
    // the first entry naming a set wins (Main searches in file order)
    assert_eq!(c.lookup("later"), Some(titled("Not the first")));
    // tags and attributes without case, at any depth
    assert_eq!(c.lookup("deep"), Some(titled("Deeper")));
    // not a set: a BIOS, a partial name, a name list
    assert_eq!(c.lookup("neogeo"), None);
    assert_eq!(c.lookup("mslu"), None);
    assert_eq!(c.lookup("burningfh,brningfh"), None);
    assert_eq!(c.lookup(""), None);
}

#[test]
fn catalogue_keeps_at_most_main_s_1000_entries() {
    let mut xml = String::from("<romsets>");
    for i in 0..1005 {
        write!(xml, "<romset name=\"s{i}\" altname=\"Set {i}\"/>").unwrap();
    }
    xml.push_str("</romsets>");
    let c = catalogue(&xml);
    assert_eq!(c.len(), MAX_ENTRIES);
    assert_eq!(c.lookup("s999"), Some(titled("Set 999")));
    assert_eq!(c.lookup("s1000"), None);
}

#[test]
fn broken_or_empty_catalogues() {
    assert_eq!(catalogue("").len(), 0);
    assert_eq!(catalogue("<romsets/>").len(), 0);
    assert!(Catalogue::load("/nonexistent/romsets.xml").is_none());
}

#[test]
fn zip_set_names() {
    assert_eq!(zip_set_name("mslug.zip"), Some("mslug"));
    assert_eq!(zip_set_name("MSLUG.ZIP"), Some("MSLUG"));
    assert_eq!(zip_set_name("a.b.Zip"), Some("a.b"));
    assert_eq!(zip_set_name(".zip"), None);
    assert_eq!(zip_set_name("mslug"), None);
    assert_eq!(zip_set_name("mslug.neo"), None);
    assert_eq!(zip_set_name("é.zip"), Some("é"));
}

#[test]
fn set_file_titles() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let p = dir.path().join(name);
        fs::write(&p, text).unwrap();
        p.to_str().unwrap().to_owned()
    };
    // altname, else name; the last <romset> (Main overwrites)
    let p = write(
        "a.xml",
        r#"<romset name="kof98" altname="KOF '98"><file name="p"/></romset>"#,
    );
    assert_eq!(set_file_title(&p).as_deref(), Some("KOF '98"));
    let p = write("b.xml", r#"<romset name="kof98"/>"#);
    assert_eq!(set_file_title(&p).as_deref(), Some("kof98"));
    let p = write(
        "c.xml",
        r#"<x><romset name="one" altname="One"/><romset name="two"/></x>"#,
    );
    assert_eq!(set_file_title(&p).as_deref(), Some("two"));
    // nothing named: not a set
    let p = write("d.xml", r"<romset/>");
    assert_eq!(set_file_title(&p), None);
    assert_eq!(
        set_file_title(&format!("{}/none.xml", dir.path().display())),
        None
    );
}

#[test]
fn folder_rules_pick_the_catalogue() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("NEOGEO");
    fs::create_dir_all(home.join("own")).unwrap();
    fs::create_dir_all(home.join("plain/kof98")).unwrap();
    fs::write(home.join("romsets.xml"), CATALOGUE).unwrap();
    fs::write(
        home.join("own/ROMSETS.XML"),
        r#"<romsets><romset name="mine" altname="Mine"/></romsets>"#,
    )
    .unwrap();
    fs::write(
        home.join("plain/kof98/romset.xml"),
        r#"<romset name="kof98" altname="The King of Fighters '98"/>"#,
    )
    .unwrap();
    let home_s = home.to_str().unwrap();
    let scan = Scan::new(&[home_s.to_owned()]);

    // nothing read before a lookup
    let listing = get_directory_files(home_s);
    let sets = scan.folder(home_s, &listing);
    assert!(scan.home_catalogue.get().is_none());
    assert_eq!(sets.set_title(), None);
    assert_eq!(
        sets.lookup("mslug.zip", false),
        Some(titled("Metal Slug: Super Vehicle-001"))
    );
    assert!(scan.home_catalogue.get().is_some());
    // a folder by its whole name, a zip by its name without .zip
    assert_eq!(
        sets.lookup("mslug", true),
        Some(titled("Metal Slug: Super Vehicle-001"))
    );
    assert_eq!(sets.lookup("mslug.neo", false), None);
    assert_eq!(sets.lookup("mslug.zip", true), None);

    // a folder's own catalogue replaces the home one (not merged)
    let own = home.join("own");
    let own_s = own.to_str().unwrap();
    let sets = scan.folder(own_s, &get_directory_files(own_s));
    assert_eq!(sets.lookup("mine.zip", false), Some(titled("Mine")));
    assert_eq!(sets.lookup("mslug.zip", false), None);

    // a folder without one: the home catalogue, not its parent's
    let plain = home.join("plain");
    let plain_s = plain.to_str().unwrap();
    let sets = scan.folder(plain_s, &get_directory_files(plain_s));
    assert_eq!(sets.lookup("aof", true), Some(titled("Art of Fighting")));

    // a folder holding a romset.xml is a set
    let kof = plain.join("kof98");
    let kof_s = kof.to_str().unwrap();
    let sets = scan.folder(kof_s, &get_directory_files(kof_s));
    assert_eq!(
        sets.set_title().as_deref(),
        Some("The King of Fighters '98")
    );
    assert!(has_set_file(&kof));
    assert!(!has_set_file(&plain));
}

#[test]
fn no_home_catalogue_lists_no_set() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().to_str().unwrap();
    let scan = Scan::new(&[home.to_owned()]);
    let sets = scan.folder(home, &[]);
    assert_eq!(sets.lookup("mslug.zip", false), None);
    assert_eq!(sets.lookup("mslug", true), None);
}

#[test]
fn home_is_the_first_folder_that_exists() {
    let dir = tempfile::tempdir().unwrap();
    let at = |rel: &str| format!("{}/{rel}", dir.path().display());
    fs::create_dir_all(at("fat/games/NEOGEO")).unwrap();
    fs::create_dir_all(at("network/games/NEOGEO")).unwrap();
    fs::write(at("fat/games/NEOGEO/romsets.xml"), CATALOGUE).unwrap();
    let folders = [
        at("usb0/games/NEOGEO"),
        at("network/games/NEOGEO"),
        at("fat/games/NEOGEO"),
    ];
    let scan = Scan::new(&folders);
    // the network share is the home folder (Main's order): no catalogue
    let net = &folders[1];
    let sets = scan.folder(net, &get_directory_files(net));
    assert_eq!(sets.lookup("mslug.zip", false), None);
    // the card's folder uses its own
    let fat = &folders[2];
    let sets = scan.folder(fat, &get_directory_files(fat));
    assert_eq!(
        sets.lookup("aof.zip", false),
        Some(titled("Art of Fighting"))
    );

    // the home folder's own catalogue is the home catalogue, read once
    let scan = Scan::new(&folders[2..]);
    let sets = scan.folder(fat, &get_directory_files(fat));
    assert_eq!(
        sets.lookup("aof.zip", false),
        Some(titled("Art of Fighting"))
    );
    let other = scan.folder(net, &[]);
    assert_eq!(other.lookup("aof", true), Some(titled("Art of Fighting")));
    let home = scan.home_catalogue.get().unwrap().as_ref().unwrap();
    assert_eq!(Rc::strong_count(home), 3);
}
