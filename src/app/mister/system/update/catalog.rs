//! The optional databases OPTIONAL DATABASES offers (Batocera's content
//! downloader on MiSTer): the well-known databases of MiSTer's community
//! that Downloader installs once `downloader.ini` lists them.
//!
//! The table is Update_All's catalog (`src/update_all/databases.py`,
//! `AllDBs`, at the commit recorded in
//! `docs/porting/mister-system-update.md`): each entry's section name and
//! `db_url` exactly as Update_All writes them into `downloader.ini`
//! (`[<db_id>]` then `db_url = <url>`), its title, and the one-line
//! description of Update_All's settings screen
//! (`settings_screen_model.py`). Left out, because enabling them takes
//! more than a section with a `db_url` (see the porting notes):
//! `distribution_mister` (the main database, never edited here), the
//! names (`names_txt`, `arcade_names_txt`: one id, a URL per language and
//! width), the frontends and the databases Update_All also enables in
//! `MiSTer.ini` (Zaparoo, Degauss, RetroAchievements, Physical CD and the
//! ports with a `MiSTer.ini` entry), the wallpapers filtered by screen
//! shape (Ranny Snice), the manuals and artwork packs, and Update_All's
//! own database.
//!
//! Two entries are MiSTerStation's, not Update_All's, at the end of their
//! categories. The Sinden cores database ([`SINDEN_CORES_DB_ID`],
//! `trois-six/misterstation-sinden-cores`): the official cores rebuilt
//! with the white border a Sinden light gun needs, installed to
//! `_LightGun/<Core>-Sinden_<date>.rbf` and updated with the other
//! databases. It is offered once when a Sinden is first plugged in
//! (`guis::mister::sinden_cores`), and light gun games use its cores when
//! a Sinden is plugged in (`mister::light_gun`). And the kernel modules of a
//! Sinden's camera ([`KERNEL_MODULES_SECTION`],
//! `trois-six/misterstation-kernel-modules`), offered the first time a
//! Sinden's camera is seen (`system::kernel_modules`).
//!
//! A static table: nothing is read or allocated until the menu opens.

use super::config::DISTRIBUTION_MISTER_DB_ID;

/// What an optional database adds, to group the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// Cores (FPGA cores, forks, ports running on the ARM side).
    Cores,
    /// Scripts and tools (`Scripts/`, services, displays).
    Tools,
    /// BIOS and ROM files.
    Roms,
    /// Borders and wallpapers.
    Extras,
}

impl Category {
    /// The categories, in the menu's order.
    pub const ALL: [Self; 4] = [Self::Cores, Self::Tools, Self::Roms, Self::Extras];
}

/// One optional database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogDb {
    /// The section name as Update_All writes it (`[<section>]`).
    pub section: &'static str,
    /// `db_url` as Update_All writes it.
    pub db_url: &'static str,
    /// Update_All's title.
    pub title: &'static str,
    /// What it adds (Update_All's settings screen).
    pub description: &'static str,
    /// What it needs besides its files (Update_All's question before
    /// enabling it), empty when nothing.
    pub requires: &'static str,
    pub category: Category,
}

#[cfg(test)]
impl CatalogDb {
    /// The database id: the lowercased section name (Downloader's id,
    /// `configparser`'s sections being matched without case). The menu
    /// works on the entries themselves and `ini_edit` matches sections
    /// without case, so only the tests need it.
    #[must_use]
    pub fn id(&self) -> String {
        self.section.to_lowercase()
    }
}

const fn db(
    section: &'static str,
    db_url: &'static str,
    title: &'static str,
    description: &'static str,
    requires: &'static str,
    category: Category,
) -> CatalogDb {
    CatalogDb {
        section,
        db_url,
        title,
        description,
        requires,
        category,
    }
}

use Category::{Cores, Extras, Roms, Tools};

/// The id (and `downloader.ini` section) of MiSTerStation's Sinden cores
/// database; it never changes.
pub const SINDEN_CORES_DB_ID: &str = "misterstation_sinden_cores";

/// Its `db_url`: `db.json.zip` on the `db` branch of the repository.
pub const SINDEN_CORES_DB_URL: &str =
    "https://raw.githubusercontent.com/trois-six/misterstation-sinden-cores/db/db.json.zip";

/// MiSTerStation's Sinden cores database (in [`CATALOG`], with the cores).
pub const SINDEN_CORES: CatalogDb = db(
    SINDEN_CORES_DB_ID,
    SINDEN_CORES_DB_URL,
    "MiSTerStation Sinden Cores",
    "Official cores with a Sinden border",
    "For a Sinden light gun, with MrLightgun's MiSTerSindenDriver; light gun games use these cores while the gun is plugged in.",
    Cores,
);

/// The section of the Sinden camera's kernel modules database
/// (MiSTerStation's).
pub const KERNEL_MODULES_SECTION: &str = "misterstation_kernel_modules";

/// The catalog entry of `section` (exact name).
#[must_use]
pub fn find(section: &str) -> Option<&'static CatalogDb> {
    CATALOG.iter().find(|d| d.section == section)
}

/// The catalog, in Update_All's order within each category.
pub static CATALOG: &[CatalogDb] = &[
    // ---- cores ----
    db(
        "jtcores",
        "https://raw.githubusercontent.com/jotego/jtcores_mister/main/jtbindb.json.zip",
        "JTCORES for MiSTer",
        "Cores by Jotego Team",
        "",
        Cores,
    ),
    db(
        "Coin-OpCollection/Distribution-MiSTerFPGA",
        "https://raw.githubusercontent.com/Coin-OpCollection/Distribution-MiSTerFPGA/db/db.json.zip",
        "Coin-Op Collection",
        "Arcades by CoC (public releases)",
        "",
        Cores,
    ),
    db(
        "theypsilon_unofficial_distribution",
        "https://raw.githubusercontent.com/theypsilon/Distribution_Unofficial_MiSTer/main/unofficialdb.json.zip",
        "theypsilon Unofficial Distribution",
        "Unofficial, early-access cores",
        "",
        Cores,
    ),
    db(
        "llapi_folder",
        "https://raw.githubusercontent.com/MiSTer-LLAPI/LLAPI_folder_MiSTer/main/llapidb.json.zip",
        "LLAPI Folder",
        "Core forks with LLAPI support",
        "",
        Cores,
    ),
    db(
        "arcade_offset_folder",
        "https://raw.githubusercontent.com/Toryalai1/Arcade_Offset/db/arcadeoffsetdb.json.zip",
        "Arcade Offset folder",
        "Hacks for popular arcade games",
        "",
        Cores,
    ),
    db(
        "MikeS11/YC_Builds-MiSTer",
        "https://raw.githubusercontent.com/MikeS11/YC_Builds-MiSTer/db/db.json.zip",
        "Y/C Builds",
        "Core forks with Y/C output",
        "",
        Cores,
    ),
    db(
        "ajgowans/alt-cores",
        "https://raw.githubusercontent.com/ajgowans/alt-cores/db/db.json.zip",
        "Alt Cores",
        "Overclocked and legacy builds",
        "",
        Cores,
    ),
    db(
        "TheJesusFish/Dual-Ram-Console-Cores",
        "https://raw.githubusercontent.com/TheJesusFish/Dual-Ram-Console-Cores/db/db.json.zip",
        "Dual RAM Console Cores (TheJesusFish)",
        "Console cores with dual SDRAM",
        "Only for a MiSTer with two SDRAM modules.",
        Cores,
    ),
    db(
        "MultiDatabases/paprium",
        "https://raw.githubusercontent.com/theypsilon/MultiDatabases_MiSTer/db/paprium/db.json",
        "Paprium MegaDrive",
        "MD fork that runs Paprium",
        "Needs the ROM and WAV files of your own copy of the game in games/PapriumMD/.",
        Cores,
    ),
    db(
        "MultiDatabases/mms2-gb",
        "https://raw.githubusercontent.com/theypsilon/MultiDatabases_MiSTer/db/mms2-gb/db.json",
        "MMS2 GB Core",
        "Physical Game Boy cartridges",
        "Needs a Heber Multisystem 2 with compatible cartridge hardware.",
        Cores,
    ),
    db(
        "MultiDatabases/megavgmdrive",
        "https://raw.githubusercontent.com/theypsilon/MultiDatabases_MiSTer/db/megavgmdrive/db.json",
        "MegaVGMDrive",
        "MD VGM music player core",
        "Plays the VGM files you copy to games/MegaVGMDrive/.",
        Cores,
    ),
    db(
        "MultiDatabases/dreamster",
        "https://raw.githubusercontent.com/theypsilon/MultiDatabases_MiSTer/db/dreamster/db.json",
        "DreamSTer",
        "Experimental Dreamcast emulator",
        "Needs dc_boot.bin and dc_flash.bin in games/Dreamcast/.",
        Cores,
    ),
    db(
        "MultiDatabases/diablo",
        "https://raw.githubusercontent.com/theypsilon/MultiDatabases_MiSTer/db/diablo/db.json.zip",
        "Diablo MiSTer",
        "Diablo and Hellfire engine port",
        "Needs DIABDAT.MPQ from your own Diablo in games/Diablo/.",
        Cores,
    ),
    db(
        "MultiDatabases/solarus",
        "https://raw.githubusercontent.com/theypsilon/MultiDatabases_MiSTer/db/solarus/db.json",
        "Solarus MiSTer",
        "Solarus 2D action-RPG engine",
        "Needs a 128 MB SDRAM board and quests in games/Solarus/quests/; run Scripts/Solarus.sh once after the update.",
        Cores,
    ),
    SINDEN_CORES,
    db(
        "MiSTerOrganize/MiSTer_Frontier",
        "https://raw.githubusercontent.com/MiSTerOrganize/MiSTer_Frontier/db/db.json.zip",
        "MiSTer Frontier",
        "PICO-8 and OpenBOR engine ports",
        "Needs your own games; run Scripts/Install_MiSTer_Frontier.sh once after the update.",
        Cores,
    ),
    // ---- tools and scripts ----
    db(
        "mrext/all",
        "https://raw.githubusercontent.com/wizzomafizzo/mrext/main/releases/all.json",
        "MiSTer Extensions (wizzo)",
        "Search, Random, Remote and more",
        "",
        Tools,
    ),
    db(
        "MiSTer_SAM_files",
        "https://raw.githubusercontent.com/mrchrisster/MiSTer_SAM/db/db.json.zip",
        "MiSTer SAM files",
        "Plays random games while idle",
        "",
        Tools,
    ),
    db(
        "ajgowans/240p",
        "https://raw.githubusercontent.com/ajgowans/240p/db/db.json.zip",
        "240p Test Suites",
        "Test ROMs and core for calibration",
        "",
        Tools,
    ),
    db(
        "anime0t4ku_mister_scripts",
        "https://raw.githubusercontent.com/Anime0t4ku/0t4ku-mister-scripts/db/db/scripts.json.zip",
        "Anime0t4ku MiSTer Scripts",
        "Time, saves, wallpaper and more",
        "",
        Tools,
    ),
    db(
        "MultiDatabases/cifs-scripts",
        "https://raw.githubusercontent.com/theypsilon/MultiDatabases_MiSTer/db/cifs-scripts/db.json",
        "CIFS Scripts",
        "Mount a NAS or PC network share",
        "Needs your own CIFS/SMB share, set in Scripts/cifs_mount.ini.",
        Tools,
    ),
    db(
        "chipster6502/MiSTer_monitor_DB",
        "https://raw.githubusercontent.com/chipster6502/MiSTer_monitor_DB/db/db.json.zip",
        "MiSTer Monitor",
        "Live game art on a separate screen",
        "Needs a separate screen; run Scripts/MiSTer_Monitor once after the update.",
        Tools,
    ),
    db(
        "MultiDatabases/mister-hifi",
        "https://raw.githubusercontent.com/theypsilon/MultiDatabases_MiSTer/db/mister-hifi/db.json",
        "MiSTer Hi-Fi",
        "MP3, FLAC and Audio CD player",
        "Plays your own music files; Audio CDs need an optical drive.",
        Tools,
    ),
    db(
        "MultiDatabases/misterfin",
        "https://raw.githubusercontent.com/theypsilon/MultiDatabases_MiSTer/db/misterfin/db.json.zip",
        "MiSTerFin",
        "Jellyfin media client",
        "Needs your own Jellyfin server, set in misterfin/jellyfin.conf.",
        Tools,
    ),
    db(
        "MultiDatabases/disc-tools",
        "https://raw.githubusercontent.com/theypsilon/MultiDatabases_MiSTer/db/disc-tools/db.json",
        "Disc Tools",
        "Rip and burn CDs on your MiSTer",
        "Needs an optical drive.",
        Tools,
    ),
    db(
        "MultiDatabases/shmup-deck",
        "https://raw.githubusercontent.com/theypsilon/MultiDatabases_MiSTer/db/shmup-deck/db.json",
        "Shmup Deck",
        "Launch shmups from your phone",
        "Keeps a service running that uses about 25 MB of memory; run Scripts/shmup_deck once to start it.",
        Tools,
    ),
    db(
        "tty2oled_files",
        "https://raw.githubusercontent.com/venice1200/MiSTer_tty2oled/main/tty2oleddb.json",
        "tty2oled files",
        "Core art on an Arduino display",
        "",
        Tools,
    ),
    db(
        "i2c2oled_files",
        "https://raw.githubusercontent.com/venice1200/MiSTer_i2c2oled/main/i2c2oleddb.json",
        "i2c2oled files",
        "Core art on a tiny i2c display",
        "",
        Tools,
    ),
    db(
        "retrospy/retrospy-MiSTer",
        "https://raw.githubusercontent.com/retrospy/retrospy-MiSTer/db/db.json.zip",
        "RetroSpy",
        "Live controller input viewer",
        "",
        Tools,
    ),
    db(
        KERNEL_MODULES_SECTION,
        "https://raw.githubusercontent.com/trois-six/misterstation-kernel-modules/db/db.json.zip",
        "Sinden Lightgun Camera Driver (MiSTerStation)",
        "Linux kernel modules for Sinden",
        "For Sinden lightguns: the camera driver of each MiSTer Linux kernel, loaded while a gun is plugged.",
        Tools,
    ),
    // ---- BIOS and ROMs ----
    db(
        "bios_db",
        "https://raw.githubusercontent.com/ajgowans/BiosDB_MiSTer/db/bios_db.json.zip",
        "BIOS Database",
        "BIOS files for your systems",
        "May link to copyrighted files: you are responsible for complying with your local laws.",
        Roms,
    ),
    db(
        "arcade_roms_db",
        "https://raw.githubusercontent.com/zakk4223/ArcadeROMsDB_MiSTer/db/arcade_roms_db.json.zip",
        "Arcade ROMs Database",
        "ROMs for Arcade Cores",
        "May link to copyrighted files: you are responsible for complying with your local laws.",
        Roms,
    ),
    db(
        "uberyoji_mister_boot_roms_mgl",
        "https://raw.githubusercontent.com/uberyoji/mister-boot-roms/main/db/uberyoji_mister_boot_roms_mgl.json",
        "Uberyoji Boot ROMs",
        "Boot ROMs for popular consoles",
        "",
        Roms,
    ),
    // ---- borders and wallpapers ----
    db(
        "Dinierto/MiSTer-GBA-Borders",
        "https://raw.githubusercontent.com/Dinierto/MiSTer-GBA-Borders/db/db.json.zip",
        "Dinierto GBA Borders",
        "Borders for the GBA Core",
        "",
        Extras,
    ),
    db(
        "anime0t4ku_wallpapers",
        "https://raw.githubusercontent.com/Anime0t4ku/MiSTerWallpapers/db/db/0t4kuwallpapers.json.zip",
        "Anime0t4ku Wallpapers",
        "Unrestricted 16:9 menu wallpapers",
        "",
        Extras,
    ),
    db(
        "pcn_challenge_wallpapers",
        "https://raw.githubusercontent.com/Anime0t4ku/MiSTerWallpapers/db/db/pcnchallenge.json.zip",
        "PCN Challenge Wallpapers",
        "16:9 menu wallpapers",
        "",
        Extras,
    ),
];

/// Whether `id` names a section this feature never adds nor removes:
/// `[MiSTer]` (the options), `[DEFAULT]` and Distribution's database.
#[must_use]
pub fn is_reserved(id: &str) -> bool {
    id.eq_ignore_ascii_case("mister")
        || id.eq_ignore_ascii_case(DISTRIBUTION_MISTER_DB_ID)
        || id == "DEFAULT"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_and_not_reserved() {
        let mut seen = HashSet::new();
        for d in CATALOG {
            assert!(seen.insert(d.id()), "{} twice", d.section);
            assert!(!is_reserved(d.section), "{}", d.section);
            assert_eq!(d.id(), d.id().to_lowercase());
            assert!(!d.section.trim().is_empty() && d.section.trim() == d.section);
            assert!(
                !d.section.contains(['[', ']', ';', '#', '\n', '=']),
                "{}",
                d.section
            );
        }
        assert!(CATALOG.len() >= 30);
        for c in Category::ALL {
            assert!(CATALOG.iter().any(|d| d.category == c), "{c:?} empty");
        }
    }

    #[test]
    fn the_sinden_databases_are_listed() {
        let cores = find(SINDEN_CORES_DB_ID).unwrap();
        assert_eq!(*cores, SINDEN_CORES);
        assert_eq!(cores.category, Category::Cores);
        assert!(cores.db_url.contains("/misterstation-sinden-cores/db/"));
        let modules = find(KERNEL_MODULES_SECTION).unwrap();
        assert_eq!(modules.category, Category::Tools);
        assert_eq!(
            modules.db_url,
            "https://raw.githubusercontent.com/trois-six/misterstation-kernel-modules/db/db.json.zip"
        );
        assert!(find("MiSTerStation_Kernel_Modules").is_none());
    }

    #[test]
    fn urls_are_https_and_texts_set() {
        for d in CATALOG {
            assert!(d.db_url.starts_with("https://"), "{}", d.db_url);
            assert!(!d.db_url.contains(char::is_whitespace), "{}", d.db_url);
            // as Update_All writes them: the case matters in a URL
            assert!(
                [".json", ".json.zip"].iter().any(|e| d.db_url.ends_with(e)),
                "{}",
                d.db_url
            );
            assert!(!d.title.is_empty() && !d.description.is_empty());
        }
    }

    #[test]
    fn ids_and_reserved_sections_ignore_case() {
        let coin = CATALOG
            .iter()
            .find(|d| d.section == "Coin-OpCollection/Distribution-MiSTerFPGA")
            .unwrap();
        assert_eq!(coin.id(), "coin-opcollection/distribution-misterfpga");
        assert!(CATALOG.iter().all(|d| d.id() != DISTRIBUTION_MISTER_DB_ID));
        assert!(is_reserved("MiSTer") && is_reserved("Distribution_MiSTer"));
        assert!(is_reserved("DEFAULT") && !is_reserved("default"));
    }

    #[test]
    fn the_sinden_cores_database_is_listed() {
        let d = CATALOG.iter().find(|d| **d == SINDEN_CORES).unwrap();
        assert_eq!(d.section, "misterstation_sinden_cores");
        assert_eq!(d.id(), d.section);
        assert_eq!(
            d.db_url,
            "https://raw.githubusercontent.com/trois-six/misterstation-sinden-cores/db/db.json.zip"
        );
        assert_eq!(d.category, Category::Cores);
        assert!(!d.requires.is_empty());
    }
}
