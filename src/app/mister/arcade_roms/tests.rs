use super::*;
use crate::core::utils::pugixml::XmlDocument;

fn spec(xml: &str) -> MisterSpec {
    let mut doc = XmlDocument::new();
    assert!(doc.load_string(xml).ok());
    MisterSpec::from_system_node(doc.document_element().unwrap())
        .unwrap()
        .unwrap()
}

const MRA: &str = r#"<misterromdescription>
  <name>Game</name>
  <setname>game</setname>
  <rbf>game</rbf>
  <!-- <rom index="0" zip="commented.zip"><part name="x"/></rom> -->
  <rom index="0" zip="game.zip|parent.zip" md5="none">
    <part name="a.bin"/>
    <interleave output="16">
      <part name="b.bin" zip="other.zip" map="01"/>
      <part name="c.bin" map="10"/>
    </interleave>
    <part repeat="0x10"> FF </part>
    <part name='d.bin' ZIP='/hbmame/d.zip'/>
  </rom>
  <rom index="1"><part>00 01</part></rom>
  <part name="outside.bin" zip="outside.zip"/>
  <rom index="2" zip="nvram.zip"/>
  <rom index="3"><part name="nozip.bin"/></rom>
</misterromdescription>"#;

#[test]
fn the_zips_of_the_parts_read_from_files() {
    let zips = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        required_zips(MRA),
        [
            zips(&["game.zip", "parent.zip"]),
            zips(&["other.zip"]),
            zips(&["game.zip", "parent.zip"]),
            zips(&["/hbmame/d.zip"]),
        ]
    );
    // the ROMs in the MRA itself
    assert!(
        required_zips(
            "<misterromdescription><rom index=\"0\"><part>00</part></rom></misterromdescription>"
        )
        .is_empty()
    );
    // entities, a quoted '>' and a CDATA section
    assert_eq!(
        required_zips(
            r#"<rom zip="a&amp;b.zip"><part name="x>y"/><![CDATA[<part name="z" zip="c.zip"/>]]></rom>"#
        ),
        [zips(&["a&b.zip"])]
    );
}

#[test]
fn only_mra_systems_outside_main_s_menu() {
    let arcade =
        spec(r#"<system><name>arcade</name><mister mode="direct" folder="_Arcade"/></system>"#);
    assert!(applies_to(&arcade, true));
    assert!(!applies_to(&arcade, false));
    let favorites = spec(r#"<system><name>f</name><mister mode="direct" browse="main"/></system>"#);
    assert!(!applies_to(&favorites, true));
}

struct Card {
    _dir: tempfile::TempDir,
    layout: Layout,
}

impl Card {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::under(dir.path());
        std::fs::create_dir_all(layout.fat.join("_Arcade")).unwrap();
        Self { _dir: dir, layout }
    }

    fn touch(&self, rel: &str) -> String {
        let p = self.layout.map(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"").unwrap();
        p.to_string_lossy().into_owned()
    }

    fn mra(&self, name: &str, zip: &str) -> String {
        let p = self.layout.map(&format!("/media/fat/_Arcade/{name}"));
        std::fs::write(
            &p,
            format!(r#"<misterromdescription><rom index="0" zip="{zip}"><part name="p"/></rom></misterromdescription>"#),
        )
        .unwrap();
        p.to_string_lossy().into_owned()
    }
}

#[test]
fn main_s_mame_root_comes_first_found() {
    let card = Card::new();
    assert_eq!(mame_root(&card.layout), None);
    std::fs::create_dir_all(card.layout.fat.join("games/mame")).unwrap();
    assert_eq!(mame_root(&card.layout), Some(card.layout.fat.join("games")));
    std::fs::create_dir_all(card.layout.fat.join("mame")).unwrap();
    assert_eq!(mame_root(&card.layout), Some(card.layout.fat.clone()));
    std::fs::create_dir_all(card.layout.media.join("usb3/games/mame")).unwrap();
    assert_eq!(
        mame_root(&card.layout),
        Some(card.layout.media.join("usb3/games"))
    );
}

#[test]
fn games_without_their_zips_are_found_from_the_listings() {
    let card = Card::new();
    card.touch("/media/fat/games/mame/Present.zip");
    card.touch("/media/fat/games/mame/parent.zip");
    card.touch("/media/fat/games/hbmame/hack.zip");
    let present = card.mra("present.mra", "present.zip");
    let clone = card.mra("clone.mra", "clone.zip|parent.zip");
    let missing = card.mra("missing.mra", "missing.zip");
    let hack = card.mra("hack.mra", "/hbmame/hack.zip");
    let relative = card.mra("relative.mra", "../hbmame/hack.zip");
    let folder = card.mra("folder.mra", "unzipped");
    let embedded = card.layout.map("/media/fat/_Arcade/embedded.mra");
    std::fs::write(
        &embedded,
        "<misterromdescription><rom index=\"0\"><part>00</part></rom></misterromdescription>",
    )
    .unwrap();
    let check = Check::new(&card.layout);
    assert!(!check.misses_roms(&present));
    assert!(!check.misses_roms(&clone));
    assert!(check.misses_roms(&missing));
    assert!(!check.misses_roms(&hack));
    assert!(!check.misses_roms(&relative));
    assert!(!check.misses_roms(&folder));
    assert!(!check.misses_roms(&embedded.to_string_lossy()));
    // unreadable: visible
    assert!(
        !check.misses_roms(
            &card
                .layout
                .map("/media/fat/_Arcade/none.mra")
                .to_string_lossy()
        )
    );
    // one listing per folder: a zip added after the first look is not seen
    card.touch("/media/fat/games/mame/missing.zip");
    assert!(check.misses_roms(&missing));
    assert!(!Check::new(&card.layout).misses_roms(&missing));
}

#[test]
fn without_a_mame_folder_the_arcade_folder_is_the_root() {
    let card = Card::new();
    card.touch("/media/fat/_Arcade/mame/game.zip");
    let game = card.mra("game.mra", "game.zip");
    let other = card.mra("other.mra", "other.zip");
    let check = Check::new(&card.layout);
    assert!(!check.misses_roms(&game));
    assert!(check.misses_roms(&other));
}
