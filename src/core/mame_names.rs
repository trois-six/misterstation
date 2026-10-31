//! Port of `es-core/src/MameNames.{h,cpp}`: MAME short names to real game
//! names (`resources/mamenames.xml`), and the BIOS / device sets hidden from
//! gamelists (`mamebioses.xml`, `mamedevices.xml`).
//!
//! ES's `MameNames*` singleton becomes a process-wide instance behind
//! [`init`], [`deinit`] and the lookup functions.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::core::resources::resource_manager;
use crate::core::utils::{file_system_util, xml_writer};

/// `MameNames::NamePair`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NamePair {
    mame_name: String,
    real_name: String,
}

/// `class MameNames`.
#[derive(Debug, Default)]
pub struct MameNames {
    name_pairs: Vec<NamePair>,
    mame_bioses: Vec<String>,
    mame_devices: Vec<String>,
}

/// `MameNames::sInstance`.
static INSTANCE: Mutex<Option<MameNames>> = Mutex::new(None);

fn instance() -> MutexGuard<'static, Option<MameNames>> {
    INSTANCE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `MameNames::init`.
pub fn init() {
    let mut instance = instance();
    if instance.is_none() {
        *instance = Some(MameNames::new());
    }
} // init

/// `MameNames::deinit`.
pub fn deinit() {
    *instance() = None;
} // deinit

/// `MameNames::getInstance()` for the duration of `f` (created on first
/// use like ES).
fn with<R>(f: impl FnOnce(&MameNames) -> R) -> R {
    let mut instance = instance();
    f(instance.get_or_insert_with(MameNames::new))
} // getInstance

/// `MameNames::getInstance()->getRealName(name)`.
pub fn get_real_name(mame_name: &str) -> String {
    with(|m| m.get_real_name(mame_name))
}

/// `MameNames::getInstance()->isBios(name)`.
pub fn is_bios(bios_name: &str) -> bool {
    with(|m| m.is_bios(bios_name))
}

/// `MameNames::getInstance()->isDevice(name)`.
pub fn is_device(device_name: &str) -> bool {
    with(|m| m.is_device(device_name))
}

/// Parses `xmlpath` and collects the top-level `element` nodes with `f`;
/// `None` (after logging like ES) when the file is unreadable or invalid.
fn parse_file<T>(
    xmlpath: &str,
    f: impl FnOnce(roxmltree::Node<'_, '_>) -> Vec<T>,
) -> Option<Vec<T>> {
    log::info!("Parsing XML file \"{xmlpath}\"...");

    let result = std::fs::read(xmlpath)
        .map_err(|e| e.to_string())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .and_then(|text| xml_writer::parse_with(&text, f));

    match result {
        Ok(items) => Some(items),
        Err(description) => {
            log::error!("Error parsing XML file \"{xmlpath}\"!\n\t{description}");
            None
        }
    }
}

/// pugixml's `node.text().get()`: the first text child, `""` if none.
fn node_text<'a>(node: Option<roxmltree::Node<'a, '_>>) -> &'a str {
    node.and_then(|n| n.text()).unwrap_or("")
}

fn child<'a, 'i>(node: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    node.children().find(|c| c.has_tag_name(name))
}

impl MameNames {
    /// `MameNames::MameNames`: reads the three resource files in order and
    /// stops at the first one missing or invalid.
    fn new() -> Self {
        let mut names = MameNames::default();

        let xmlpath = resource_manager::get_resource_path(":/mamenames.xml");

        if !file_system_util::exists(&xmlpath) {
            return names;
        }

        let Some(pairs) = parse_file(&xmlpath, |root| {
            root.children()
                .filter(|n| n.has_tag_name("game"))
                .map(|game_node| NamePair {
                    mame_name: node_text(child(game_node, "mamename")).to_owned(),
                    real_name: node_text(child(game_node, "realname")).to_owned(),
                })
                .collect()
        }) else {
            return names;
        };
        names.name_pairs = pairs;

        // Read bios
        let xmlpath = resource_manager::get_resource_path(":/mamebioses.xml");

        if !file_system_util::exists(&xmlpath) {
            return names;
        }

        let Some(bioses) = parse_file(&xmlpath, |root| {
            root.children()
                .filter(|n| n.has_tag_name("bios"))
                .map(|bios_node| node_text(Some(bios_node)).to_owned())
                .collect()
        }) else {
            return names;
        };
        names.mame_bioses = bioses;

        // Read devices
        let xmlpath = resource_manager::get_resource_path(":/mamedevices.xml");

        if !file_system_util::exists(&xmlpath) {
            return names;
        }

        let Some(devices) = parse_file(&xmlpath, |root| {
            root.children()
                .filter(|n| n.has_tag_name("device"))
                .map(|device_node| node_text(Some(device_node)).to_owned())
                .collect()
        }) else {
            return names;
        };
        names.mame_devices = devices;

        names
    } // MameNames

    /// `getRealName`: binary search over the file order.
    ///
    /// ES quirk: the search assumes `mamenames.xml` is sorted by `strcmp`;
    /// an entry out of order may not be found.
    pub fn get_real_name(&self, mame_name: &str) -> String {
        let mut start = 0;
        let mut end = self.name_pairs.len();

        while start < end {
            let index = (start + end) / 2;
            match self.name_pairs[index]
                .mame_name
                .as_bytes()
                .cmp(mame_name.as_bytes())
            {
                std::cmp::Ordering::Less => start = index + 1,
                std::cmp::Ordering::Greater => end = index,
                std::cmp::Ordering::Equal => return self.name_pairs[index].real_name.clone(),
            }
        }

        mame_name.to_owned()
    } // getRealName

    /// `isBios`.
    pub fn is_bios(&self, bios_name: &str) -> bool {
        Self::find(&self.mame_bioses, bios_name)
    } // isBios

    /// `isDevice`.
    pub fn is_device(&self, device_name: &str) -> bool {
        Self::find(&self.mame_devices, device_name)
    } // isDevice

    /// `find`: binary search (same sortedness assumption as
    /// [`MameNames::get_real_name`]).
    fn find(devices: &[String], name: &str) -> bool {
        let mut start = 0;
        let mut end = devices.len();

        while start < end {
            let index = (start + end) / 2;
            match devices[index].as_bytes().cmp(name.as_bytes()) {
                std::cmp::Ordering::Less => start = index + 1,
                std::cmp::Ordering::Greater => end = index,
                std::cmp::Ordering::Equal => return true,
            }
        }

        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(m: &str, r: &str) -> NamePair {
        NamePair {
            mame_name: m.to_owned(),
            real_name: r.to_owned(),
        }
    }

    #[test]
    fn lookups_on_bundled_resources() {
        // `cargo test` runs in the repository root, which has resources/.
        let names = MameNames::new();
        assert!(names.name_pairs.len() > 1000);
        assert_eq!(names.get_real_name("005a"), "005 (earlier version?)");
        assert_eq!(names.get_real_name("not_a_mame_game"), "not_a_mame_game");
        assert!(names.is_bios("neogeo"));
        assert!(!names.is_bios("005"));
        assert!(names.is_device("24c01"));
        assert!(!names.is_device("neogeo"));
    }

    #[test]
    fn global_functions() {
        init();
        assert!(is_bios("3dobios"));
        assert_eq!(get_real_name("005"), "005");
        deinit();
        // getInstance recreates the instance on demand.
        assert!(is_device("22vp931"));
    }

    #[test]
    fn binary_search_requires_sorted_entries() {
        let names = MameNames {
            name_pairs: vec![pair("a", "A"), pair("c", "C"), pair("b", "B")],
            ..MameNames::default()
        };
        assert_eq!(names.get_real_name("a"), "A");
        assert_eq!(names.get_real_name("c"), "C");
        // ES quirk: "b" is out of order and is not found.
        assert_eq!(names.get_real_name("b"), "b");
        assert!(MameNames::find(&["a".into(), "b".into()], "b"));
        assert!(!MameNames::find(&[], "b"));
    }
}
