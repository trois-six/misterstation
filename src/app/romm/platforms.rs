//! RomM's platforms and this installation's systems (Batocera's
//! `RommPlatforms`).
//!
//! RomM names a platform by a slug (`genesis`, `neo-geo-cd`) and by the
//! folder of its library (`fs_slug`). A platform's systems are looked for,
//! in order: the binding set on the server for the folder, the folder's
//! name when it is a system's, the table below for the slug then the
//! folder, and the slug itself. Only the systems this installation has
//! count, so one table serves Batocera and MiSTer: the names of both are
//! in it, in order of preference.
//!
//! The file decides between them: the first system that lists its
//! extension, else a system of the same folder that does. On MiSTer
//! several systems share a folder (`nes` and `fds`, `mastersystem` and
//! `gamegear`) and only one of them lists its zips: a zipped Game Gear
//! game is a game of `mastersystem`, whose core loads both.

/// A system games can be shown in, as `es_systems.cfg` defines it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct System {
    pub name: String,
    /// The folder of its games.
    pub path: String,
    /// Its extensions, as listed.
    pub extensions: Vec<String>,
}

impl System {
    pub fn lists(&self, extension: &str) -> bool {
        self.extensions
            .iter()
            .any(|e| e.eq_ignore_ascii_case(extension))
    }
}

/// Slug → systems, for the slugs that are not a system's name. Batocera's
/// names, then MiSTer's (`resources/mister/es_systems.cfg`).
const TABLE: &[(&str, &[&str])] = &[
    ("06c", &["vector06c"]),
    ("3b1", &["3b1"]),
    ("acorn-electron", &["electron"]),
    ("acpc", &["amstradcpc"]),
    ("adventure-vision", &["advision"]),
    ("alice-3290", &["mc10"]),
    ("altair-8800", &["altair8800"]),
    ("amiga", &["amiga500", "amiga1200", "amiga"]),
    ("amiga-cd32", &["amigacd32"]),
    ("amstrad-pcw", &["amstradpcw"]),
    ("apple", &["apple1"]),
    ("apple-iigs", &["apple2gs"]),
    ("apple-lisa", &["lisa"]),
    ("apple-pippin", &["pippin"]),
    ("appleii", &["apple2"]),
    ("appleiii", &["apple3"]),
    ("arcade", &["arcade", "mame", "fbneo", "neogeo"]),
    ("arcadia-2001", &["arcadia"]),
    ("atari-jaguar-cd", &["jaguarcd", "atarijaguarcd"]),
    ("atari-st", &["atarist"]),
    ("atari8bit", &["atari800"]),
    ("atari-xegs", &["xegs", "atari800"]),
    ("atarijaguarcd", &["jaguarcd", "atarijaguarcd"]),
    ("bbcmicro", &["bbc", "bbcmicro"]),
    ("bk-01", &["apogee"]),
    ("c-plus-4", &["cplus4", "c16"]),
    ("camputers-lynx", &["camplynx"]),
    ("casio-loopy", &["loopy"]),
    ("casio-pv-1000", &["pv1000"]),
    ("casio-pv-2000", &["pv2000"]),
    ("cave-story", &["cavestory"]),
    ("colecoadam", &["adam"]),
    ("colour-genie", &["cgenie"]),
    ("cpet", &["pet"]),
    ("dc", &["dreamcast"]),
    ("epoch-super-cassette-vision", &["scv"]),
    ("exelvision", &["exl100"]),
    ("fairchild-channel-f", &["channelf"]),
    ("famicom", &["nes"]),
    ("fba", &["fbneo"]),
    ("fm-7", &["fm7"]),
    ("fm-towns", &["fmtowns"]),
    ("g-and-w", &["gameandwatch", "gnw"]),
    ("game-dot-com", &["gamecom"]),
    ("genesis", &["megadrive"]),
    ("hartung", &["gmaster"]),
    ("interton-vc-4000", &["vc4000"]),
    ("jaguar", &["jaguar", "atarijaguar"]),
    ("jupiter-ace", &["jupace"]),
    ("laser200", &["laser310"]),
    ("laserdisc", &["daphne"]),
    ("lynx", &["lynx", "atarilynx"]),
    ("mac", &["macintosh"]),
    ("mame-advmame", &["mame"]),
    ("mega-duck-slash-cougar-boy", &["megaduck"]),
    ("memotech-mtx", &["mtx"]),
    ("mtx512", &["mtx"]),
    ("msx", &["msx1", "msx", "msx2", "msx2plus", "msxturbor"]),
    ("msx-turbo", &["msxturbor", "msx2"]),
    ("msx2plus", &["msx2+", "msx2"]),
    ("naomigd", &["naomi"]),
    ("nec-pc-6000-series", &["pc60", "pc6001"]),
    ("neo-geo-cd", &["neogeocd"]),
    ("neo-geo-pocket", &["ngp"]),
    ("neo-geo-pocket-color", &["ngpc"]),
    ("neogeoaes", &["neogeo"]),
    ("neogeomvs", &["neogeomvs", "neogeo"]),
    ("nintendo-switch", &["switch"]),
    ("odyssey-2", &["o2em", "odyssey2", "videopac"]),
    ("odyssey", &["odyssey2", "videopac"]),
    ("oric", &["oricatmos", "oric"]),
    ("atmos", &["oricatmos", "oric"]),
    ("pc-6001", &["pc60", "pc6001"]),
    ("pc-8000", &["pc88", "pc8001"]),
    ("pc-8800-series", &["pc88"]),
    ("pc-9800-series", &["pc98"]),
    ("pc-booter", &["pc"]),
    ("dos", &["dos", "pc"]),
    ("pc-fx", &["pcfx"]),
    ("pc-jr", &["pcjr"]),
    ("philips-cd-i", &["cdi", "cdimono1"]),
    ("philips-vg-5000", &["vg5000"]),
    ("pico", &["pico8"]),
    ("pico-8", &["pico8"]),
    ("pocket-challenge-v2", &["pcv2", "pocketchallengev2"]),
    ("pokemon-mini", &["pokemini"]),
    ("rca-studio-ii", &["studio2"]),
    ("sam-coupe", &["samcoupe"]),
    ("satellaview", &["satellaview", "snes"]),
    ("sega-pico", &["pico"]),
    ("sega32", &["sega32x"]),
    ("segacd", &["megacd", "segacd"]),
    ("sfam", &["snes"]),
    ("sg1000", &["sg1000", "sg-1000"]),
    ("sharp-mz-80k7008001500", &["sharpmz"]),
    ("sharp-mz-2200", &["sharpmz"]),
    ("sharp-mz-80b20002500", &["mz2500"]),
    ("sharp-x68000", &["x68000"]),
    ("sinclair-ql", &["ql"]),
    ("smc-777", &["smc777"]),
    ("sms", &["mastersystem"]),
    ("sord-m5", &["m5", "sordm5"]),
    ("spectravideo", &["svi318", "sv328"]),
    ("stv", &["mame"]),
    ("sufami-turbo", &["sufami", "snes"]),
    ("super-acan", &["supracan"]),
    ("super-vision-8000", &["sv8000"]),
    ("tatung-einstein", &["einstein"]),
    ("tg16", &["pcengine"]),
    ("thomson-mo5", &["thomson", "moto"]),
    ("thomson-to", &["thomson", "moto"]),
    ("ti-994a", &["ti99"]),
    ("ti-99", &["ti99"]),
    ("tic-80", &["tic80"]),
    ("tomy-tutor", &["tutor"]),
    ("trs-80-color-computer", &["coco"]),
    ("trs-80-mc-10", &["mc10"]),
    ("turbografx-cd", &["pcenginecd"]),
    ("vc-4000", &["vc4000"]),
    ("vic-20", &["c20", "vic20"]),
    ("videopac-g7400", &["videopacplus", "videopac"]),
    ("win3x", &["windows"]),
    ("win9x", &["windows"]),
    ("wonderswan", &["wswan", "wonderswan"]),
    ("wonderswan-color", &["wswanc", "wonderswancolor"]),
    ("zx-spectrum-next", &["zxnext"]),
    ("zxs", &["zxspectrum"]),
];

fn table(slug: &str) -> &'static [&'static str] {
    TABLE
        .iter()
        .find(|(s, _)| s.eq_ignore_ascii_case(slug))
        .map_or(&[], |(_, systems)| systems)
}

/// The systems (positions in `systems`) a platform's games may belong to,
/// in order of preference; `binding` is the slug the server binds its
/// folder to, empty when it does not.
pub fn candidates(slug: &str, fs_slug: &str, binding: &str, systems: &[System]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut add = |name: &str| {
        if !name.is_empty()
            && let Some(i) = systems
                .iter()
                .position(|s| s.name.eq_ignore_ascii_case(name))
            && !found.contains(&i)
        {
            found.push(i);
        }
    };
    table(binding).iter().copied().for_each(&mut add);
    add(binding);
    add(fs_slug);
    table(slug).iter().copied().for_each(&mut add);
    table(fs_slug).iter().copied().for_each(&mut add);
    add(slug);
    found
}

/// The system of a file with `extension` (`.zip`) among `candidates`.
pub fn system_for(extension: &str, candidates: &[usize], systems: &[System]) -> Option<usize> {
    candidates
        .iter()
        .copied()
        .find(|i| systems[*i].lists(extension))
        .or_else(|| {
            candidates.iter().find_map(|i| {
                let path = &systems[*i].path;
                systems
                    .iter()
                    .position(|s| !path.is_empty() && s.path == *path && s.lists(extension))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::utils::pugixml::XmlDocument;

    fn mister() -> Vec<System> {
        let mut doc = XmlDocument::new();
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/mister/es_systems.cfg"
        );
        assert!(doc.load_file(file).ok());
        doc.child("systemList")
            .unwrap()
            .children_named("system")
            .map(|s| {
                let text = |n: &str| {
                    s.child(n)
                        .map(|c| c.text().get().to_owned())
                        .unwrap_or_default()
                };
                System {
                    name: text("name"),
                    path: text("path"),
                    extensions: text("extension")
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect(),
                }
            })
            .collect()
    }

    fn find(slug: &str, extension: &str) -> Option<String> {
        let systems = mister();
        system_for(extension, &candidates(slug, "", "", &systems), &systems)
            .map(|i| systems[i].name.clone())
    }

    #[test]
    fn romm_platforms_on_mister() {
        for (slug, extension, system) in [
            ("nes", ".nes", "nes"),
            ("famicom", ".zip", "nes"),
            ("fds", ".fds", "fds"),
            ("snes", ".sfc", "snes"),
            ("genesis", ".md", "megadrive"),
            ("sms", ".sms", "mastersystem"),
            ("gamegear", ".gg", "gamegear"),
            // one system lists the zips of a shared folder
            ("gamegear", ".zip", "mastersystem"),
            ("gbc", ".zip", "gb"),
            ("gbc", ".gbc", "gbc"),
            ("wonderswan-color", ".zip", "wonderswan"),
            ("psx", ".chd", "psx"),
            ("segacd", ".cue", "segacd"),
            ("tg16", ".pce", "pcengine"),
            ("turbografx-cd", ".chd", "pcenginecd"),
            ("neogeoaes", ".neo", "neogeo"),
            ("neogeomvs", ".neo", "neogeomvs"),
            ("jaguar", ".j64", "atarijaguar"),
            ("lynx", ".lnx", "atarilynx"),
            ("amiga", ".adf", "amiga"),
            ("c64", ".d64", "c64"),
            ("dos", ".vhd", "pc"),
            ("philips-cd-i", ".chd", "cdimono1"),
            ("sg1000", ".sg", "sg-1000"),
            ("odyssey-2", ".bin", "videopac"),
            ("msx2", ".rom", "msx2"),
            ("msx", ".dsk", "msx"),
            ("zxs", ".tap", "zxspectrum"),
        ] {
            assert_eq!(find(slug, extension).as_deref(), Some(system), "{slug}");
        }
        // no core, or a file its core does not load
        assert_eq!(find("ps3", ".iso"), None);
        assert_eq!(find("arcade", ".zip"), None);
        assert_eq!(find("n64", ".cue"), None);
    }

    #[test]
    fn every_name_of_the_table_is_plausible() {
        // no duplicated slug: the second would never be read
        for (i, (slug, systems)) in TABLE.iter().enumerate() {
            assert!(!systems.is_empty());
            assert!(!TABLE[i + 1..].iter().any(|(s, _)| s == slug), "{slug}");
        }
    }

    #[test]
    fn the_folder_and_the_binding_come_first() {
        let system = |name: &str| System {
            name: name.into(),
            path: format!("/roms/{name}"),
            extensions: vec![".zip".into()],
        };
        let systems = [system("mame"), system("naomi"), system("fbneo")];
        assert_eq!(candidates("arcade", "naomi", "", &systems), [1, 0, 2]);
        assert_eq!(candidates("arcade", "x", "fba", &systems), [2, 0]);
        assert_eq!(candidates("nothing", "", "", &systems), []);
        assert_eq!(system_for(".cue", &[0, 1], &systems), None);
    }
}
