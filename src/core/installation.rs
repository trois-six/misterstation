//! The installation MiSTerStation runs on (not in ES): a Batocera
//! installation, where it replaces Batocera's EmulationStation and takes
//! Batocera's conventions, or anything else (RetroPie / ES files, MiSTer),
//! where it is ES.
//!
//! On a Batocera installation (owner's decision, see
//! `docs/research/decisions.md`):
//!
//! * the confirm and cancel buttons follow Batocera's convention
//!   (`core::input_config::button_ok`);
//! * the files are Batocera's layout (`core::paths`): its configuration
//!   folder, `batocera.conf` as the system configuration store
//!   (`core::system_conf`), `es_settings.cfg` written in Batocera's form;
//! * the UI language is Batocera's (`es_main`), games are launched with
//!   its compositor's environment, quitting leaves Batocera's launcher its
//!   flag files (`core::platform`);
//! * Batocera's menu behaviors apply with every theme
//!   (`core::components::menu_theme::batocera_menu_behaviors`).
//!
//! **Marker**: `/usr/share/batocera/batocera.version`, Batocera's own
//! version file (its `Paths::getVersionInfoPath`, read by `batocera-version`
//! and the updater). It is part of the read-only system image (`/usr` is
//! Batocera's squashfs), so it is there from the first boot, whatever the
//! user data holds, and no other distribution ships it; user files such as
//! `/userdata/system/batocera.conf` can be copied or missing, and the
//! `BATOCERA` partition label or `/boot/batocera-boot.conf` depend on the
//! boot medium.
//!
//! Cost: one `stat` the first time it is asked (at startup), then an
//! atomic load.

use super::test_lock;

/// Batocera's version file, the marker of a Batocera installation.
pub const BATOCERA_MARKER: &str = "/usr/share/batocera/batocera.version";

/// Whether MiSTerStation runs on a Batocera installation (see the module
/// documentation). In test builds, false unless a test sets it with
/// [`set_batocera_for_test`]: tests never depend on the machine.
pub fn is_batocera() -> bool {
    test_lock::assert_read("installation::is_batocera");
    #[cfg(test)]
    {
        test_state() == 1
    }
    #[cfg(not(test))]
    {
        static BATOCERA: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *BATOCERA.get_or_init(|| {
            let found = is_batocera_marker(BATOCERA_MARKER);
            if found {
                log::info!("Batocera installation detected ({BATOCERA_MARKER})");
            }
            found
        })
    }
}

/// Whether `marker` marks a Batocera installation (an existing file): the
/// check [`is_batocera`] makes on [`BATOCERA_MARKER`].
pub fn is_batocera_marker(marker: &str) -> bool {
    std::path::Path::new(marker).is_file()
}

#[cfg(test)]
static TEST_BATOCERA: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Makes [`is_batocera`] answer `batocera` (tests; restored by the test
/// lock).
#[cfg(test)]
pub(crate) fn set_batocera_for_test(batocera: bool) {
    test_lock::assert_held("installation::set_batocera_for_test");
    TEST_BATOCERA.store(u8::from(batocera), std::sync::atomic::Ordering::SeqCst);
}

/// The installation kind, saved and restored by the test lock.
#[cfg(test)]
pub(crate) type TestState = u8;

#[cfg(test)]
pub(crate) fn test_state() -> TestState {
    TEST_BATOCERA.load(std::sync::atomic::Ordering::SeqCst)
}

#[cfg(test)]
pub(crate) fn restore_test_state(state: TestState) {
    TEST_BATOCERA.store(state, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_is_batocera_s_version_file() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("batocera.version");
        assert!(!is_batocera_marker(marker.to_str().unwrap()));
        std::fs::write(&marker, "43.1 2026/05/30 04:34\n").unwrap();
        assert!(is_batocera_marker(marker.to_str().unwrap()));
        // a folder is not the marker
        assert!(!is_batocera_marker(dir.path().to_str().unwrap()));
        assert_eq!(BATOCERA_MARKER, "/usr/share/batocera/batocera.version");
    }

    #[test]
    fn batocera_files_are_in_its_configuration_folder() {
        let _lock = test_lock::lock();
        crate::core::utils::file_system_util::set_home_path("/userdata/system");
        let es = "/userdata/system/configs/emulationstation";
        let check = || {
            let user_es = crate::core::paths::user_es();
            assert_eq!(
                crate::core::input_manager::get_config_path(),
                format!("{user_es}/es_input.cfg")
            );
            assert_eq!(
                crate::core::input_manager::get_temporary_config_path(),
                format!("{user_es}/es_temporaryinput.cfg")
            );
            assert_eq!(
                crate::core::log::get_log_path(),
                format!("{user_es}/es_log.txt")
            );
            assert_eq!(
                crate::app::collection_system_manager::get_collections_folder(),
                format!("{user_es}/collections")
            );
            assert_eq!(
                crate::app::system_data::SystemData::get_config_path(true),
                format!("{user_es}/es_systems.cfg")
            );
            assert_eq!(
                crate::core::components::video_component::get_title_folder(),
                format!("{user_es}/tmp/")
            );
            user_es
        };
        // ES elsewhere
        assert_eq!(check(), "/userdata/system/.emulationstation");
        set_batocera_for_test(true);
        assert_eq!(check(), es);
        assert_eq!(
            crate::core::input_manager::get_system_config_path(),
            "/usr/share/emulationstation/es_input.cfg"
        );
        // no es_systems.cfg anywhere: RetroPie's, as Batocera
        assert_eq!(
            crate::app::system_data::SystemData::get_config_path(false),
            if std::path::Path::new("/usr/share/emulationstation/es_systems.cfg").exists() {
                "/usr/share/emulationstation/es_systems.cfg"
            } else {
                "/etc/emulationstation/es_systems.cfg"
            }
        );
    }

    #[test]
    fn tests_choose_the_installation() {
        let _lock = test_lock::lock();
        assert!(!is_batocera());
        set_batocera_for_test(true);
        assert!(is_batocera());
        set_batocera_for_test(false);
        assert!(!is_batocera());
    }
}
