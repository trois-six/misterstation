//! Batocera's system metadata (D23): `SystemMetadata` (`<manufacturer>`,
//! `<release>`, `<hardware>` of `es_systems.cfg`), and the defaults of
//! systems whose `es_systems.cfg` has none (every ES file) from
//! `resources/systems.tsv`, a data file authored for MiSTerStation (MIT,
//! its header gives the conventions).
//!
//! The data file is read on first use only (a Batocera-dialect theme
//! asking for `system.manufacturer`, `releaseYear` or `hardwareType`),
//! once per process: about 8 KB read, about 20 KB kept.

use std::sync::OnceLock;

use crate::core::resources::resource_manager;

/// Batocera's `SystemMetadata` (name, full name and theme folder stay in
/// `SystemData`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemMetadata {
    pub manufacturer: String,
    /// `<release>`; 0 when unknown.
    pub release_year: i32,
    pub hardware_type: String,
}

impl SystemMetadata {
    /// Whether none of the three values is set.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.manufacturer.is_empty() && self.release_year <= 0 && self.hardware_type.is_empty()
    }

    /// Each value of `self` that is not set, taken from `defaults`.
    pub fn or(&self, defaults: &SystemMetadata) -> SystemMetadata {
        SystemMetadata {
            manufacturer: if self.manufacturer.is_empty() {
                defaults.manufacturer.clone()
            } else {
                self.manufacturer.clone()
            },
            release_year: if self.release_year > 0 {
                self.release_year
            } else {
                defaults.release_year
            },
            hardware_type: if self.hardware_type.is_empty() {
                defaults.hardware_type.clone()
            } else {
                self.hardware_type.clone()
            },
        }
    }
}

/// The rows of the data file: `(name, metadata)`, sorted by name.
type Table = Vec<(Box<str>, SystemMetadata)>;

static TABLE: OnceLock<Table> = OnceLock::new();

/// Parses the data file: `name<TAB>manufacturer<TAB>year<TAB>hardware`
/// lines (an empty or invalid year is 0), `#` comments.
pub(super) fn parse_table(text: &str) -> Table {
    let mut table: Table = text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut fields = l.split('\t');
            let name = fields.next()?;
            let manufacturer = fields.next().unwrap_or("");
            let year = fields.next().unwrap_or("");
            let hardware = fields.next().unwrap_or("");
            Some((
                name.into(),
                SystemMetadata {
                    manufacturer: manufacturer.to_owned(),
                    release_year: year.trim().parse().unwrap_or(0),
                    hardware_type: hardware.to_owned(),
                },
            ))
        })
        .collect();
    table.sort_by(|a, b| a.0.cmp(&b.0));
    table
}

/// The data file, read on first use.
fn table() -> &'static Table {
    TABLE.get_or_init(|| {
        let path = resource_manager::get_resource_path(":/systems.tsv");
        match std::fs::read_to_string(&path) {
            Ok(text) => parse_table(&text),
            Err(e) => {
                log::warn!("Could not read system data file \"{path}\": {e}");
                Vec::new()
            }
        }
    })
}

/// The row of `name` in `table`.
pub(super) fn lookup_in<'t>(table: &'t Table, name: &str) -> Option<&'t SystemMetadata> {
    table
        .binary_search_by(|(n, _)| (**n).cmp(name))
        .ok()
        .map(|i| &table[i].1)
}

/// The data file's metadata of a system: by system name, then by theme
/// folder, then by each of its `<platform>` names.
pub fn default_metadata(name: &str, theme_folder: &str, platforms: &[&str]) -> SystemMetadata {
    let table = table();
    std::iter::once(name)
        .chain(std::iter::once(theme_folder))
        .chain(platforms.iter().copied())
        .find_map(|n| lookup_in(table, n))
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_parsing_and_lookup() {
        let table = parse_table(
            "# comment\nsnes\tNintendo\t1990\tconsole\nnes\tNintendo\t1985\tconsole\n\
             ports\tPorts\t0\tport\nbad\tX\tsoon\n",
        );
        assert_eq!(table.len(), 4);
        assert_eq!(
            lookup_in(&table, "nes"),
            Some(&SystemMetadata {
                manufacturer: "Nintendo".into(),
                release_year: 1985,
                hardware_type: "console".into()
            })
        );
        assert_eq!(lookup_in(&table, "ports").unwrap().release_year, 0);
        assert_eq!(lookup_in(&table, "bad").unwrap().release_year, 0);
        assert_eq!(lookup_in(&table, "bad").unwrap().hardware_type, "");
        assert!(lookup_in(&table, "n64").is_none());
    }

    #[test]
    fn bundled_data_file() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/systems.tsv"
        ))
        .unwrap();
        let table = parse_table(&text);
        assert!(table.len() > 250);
        // sorted in the file already (byte order), names unique, four
        // fields per row
        let rows: Vec<_> = text.lines().filter(|l| !l.starts_with('#')).collect();
        assert!(rows.iter().all(|l| l.split('\t').count() == 4), "{rows:?}");
        let names: Vec<_> = rows.iter().map(|l| l.split('\t').next().unwrap()).collect();
        assert!(names.windows(2).all(|w| w[0] < w[1]));
        // the hardware types of the file's header
        let types = [
            "console", "portable", "computer", "arcade", "engine", "port",
        ];
        assert!(
            table
                .iter()
                .all(|(_, m)| types.contains(&m.hardware_type.as_str()))
        );
        let snes = lookup_in(&table, "snes").unwrap();
        assert_eq!(snes.manufacturer, "Nintendo");
        assert_eq!(snes.release_year, 1990);
        assert_eq!(snes.hardware_type, "console");
        // first release anywhere: the Famicom's Japanese launch
        assert_eq!(lookup_in(&table, "nes").unwrap().release_year, 1983);
        assert_eq!(lookup_in(&table, "gb").unwrap().hardware_type, "portable");
        // unknown values stay empty
        let arcade = lookup_in(&table, "arcade").unwrap();
        assert_eq!((arcade.manufacturer.as_str(), arcade.release_year), ("", 0));
        assert_eq!(arcade.hardware_type, "arcade");
        // RetroPie, MiSTer and Batocera names of one machine share a row
        assert_eq!(lookup_in(&table, "genesis"), lookup_in(&table, "megadrive"));
        assert_eq!(lookup_in(&table, "arcade"), lookup_in(&table, "mame"));
        assert_eq!(lookup_in(&table, "segacd"), lookup_in(&table, "megacd"));
        assert_eq!(lookup_in(&table, "lynx"), lookup_in(&table, "atarilynx"));
        // every MiSTer system name has a row
        let mister = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/mister/es_systems.cfg"
        ))
        .unwrap();
        for name in mister.split("<name>").skip(1) {
            let name = &name[..name.find('<').unwrap()];
            assert!(lookup_in(&table, name).is_some(), "{name}");
        }
    }

    #[test]
    fn merge_with_defaults() {
        let set = SystemMetadata {
            manufacturer: "Sega".into(),
            release_year: 0,
            hardware_type: String::new(),
        };
        let defaults = SystemMetadata {
            manufacturer: "Other".into(),
            release_year: 1988,
            hardware_type: "console".into(),
        };
        assert_eq!(
            set.or(&defaults),
            SystemMetadata {
                manufacturer: "Sega".into(),
                release_year: 1988,
                hardware_type: "console".into()
            }
        );
        assert!(SystemMetadata::default().is_empty());
        assert!(!set.is_empty());
    }
}
