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

/// The compositor variables a game needs and the environment lacks, on a
/// Batocera installation under Wayland (`WAYLAND_DISPLAY` set).
///
/// Batocera's ES inherits its compositor's environment: sway starts
/// Batocera's launcher (`exec emulationstation-standalone` in
/// `/etc/sway/config`) with `SWAYSOCK`, `I3SOCK`, `WAYLAND_DISPLAY`,
/// `DISPLAY` and `XDG_SESSION_TYPE` set, and `emulatorlauncher` asks sway
/// for the outputs with `swaymsg`, which needs `SWAYSOCK` (or `I3SOCK`).
/// Started in place of Batocera's ES by that launcher, MiSTerStation
/// inherits them too and this adds nothing; started another way (a shell,
/// a test script exporting only `WAYLAND_DISPLAY`), the sway socket is the
/// `sway-ipc.*.sock` file in `XDG_RUNTIME_DIR` (`/var/run` on Batocera,
/// its `/etc/profile.d/xdg.sh`; Batocera's sway names it
/// `sway-ipc.0.sock`), and the session type is `wayland`.
///
/// `env` reads a variable, `list_dir` gives the file names of a folder.
pub fn compositor_env(
    env: impl Fn(&str) -> Option<String>,
    list_dir: impl Fn(&str) -> Vec<String>,
) -> Vec<(&'static str, String)> {
    let set = |name: &str| env(name).is_some_and(|v| !v.is_empty());
    let mut vars = Vec::new();
    if !set("WAYLAND_DISPLAY") {
        return vars;
    }
    if !set("SWAYSOCK") || !set("I3SOCK") {
        let runtime = env("XDG_RUNTIME_DIR")
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "/var/run".to_owned());
        let mut sockets: Vec<String> = list_dir(&runtime)
            .into_iter()
            .filter(|f| f.starts_with("sway-ipc.") && f.ends_with(".sock"))
            .collect();
        sockets.sort();
        let socket = env("SWAYSOCK")
            .filter(|v| !v.is_empty())
            .or_else(|| env("I3SOCK").filter(|v| !v.is_empty()))
            .or_else(|| sockets.first().map(|f| format!("{runtime}/{f}")));
        if let Some(socket) = socket {
            if !set("SWAYSOCK") {
                vars.push(("SWAYSOCK", socket.clone()));
            }
            if !set("I3SOCK") {
                vars.push(("I3SOCK", socket));
            }
        }
    }
    if !set("XDG_SESSION_TYPE") {
        vars.push(("XDG_SESSION_TYPE", "wayland".to_owned()));
    }
    vars
}

/// `'value'` for `sh`.
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// The shell command Batocera's ES runs for a game command
/// (`ProcessStartInfo::run`): the command's error output in
/// `<log dir>/es_launch_stderr.log` and the first 300 lines of its output
/// in `<log dir>/es_launch_stdout.log` (`/dev/null` both when the log is
/// disabled, `log_dir` `None`), its exit status kept; preceded by the
/// exports of `env` (see [`compositor_env`]).
pub fn batocera_launch_command(
    command: &str,
    env: &[(&str, String)],
    log_dir: Option<&str>,
) -> String {
    let mut exports = String::new();
    for (name, value) in env {
        exports.push_str("export ");
        exports.push_str(name);
        exports.push('=');
        exports.push_str(&shell_quote(value));
        exports.push_str("; ");
    }
    let (stderr, stdout) = match log_dir {
        Some(dir) => (
            shell_quote(&format!("{dir}/es_launch_stderr.log")),
            shell_quote(&format!("{dir}/es_launch_stdout.log")),
        ),
        None => ("/dev/null".to_owned(), "/dev/null".to_owned()),
    };
    // getting the output when in a pipe is not easy (Batocera's comment):
    // the status goes through file descriptor 3.
    // Batocera bug fixed (SEC-7): Batocera writes `((((<command>`, which
    // bash reads as a possible arithmetic command (`((`), scanning to the
    // matching `)` without knowing comments or quotes: a comment's `))))`
    // made the text arithmetic, where a value's `$( )` ran, and a quote or
    // a trailing comment in the command broke the line. The groups are
    // spaced, and the command stands on lines of its own, in a group of
    // its own (its comment ends at its line).
    format!(
        "( ( ( ( (\n{exports}{command}\n) 2> {stderr} ; echo $? >&3) | head -300 > {stdout}) 3>&1) | (read xs; exit $xs))"
    )
}

#[cfg(test)]
static TEST_BATOCERA: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Makes [`is_batocera`] answer `batocera` (tests; restored by the test
/// lock).
#[cfg(test)]
pub(crate) fn set_batocera_for_test(batocera: bool) {
    test_lock::assert_held("installation::set_batocera_for_test");
    TEST_BATOCERA.store(u8::from(batocera), std::sync::atomic::Ordering::SeqCst);
    // some settings' defaults depend on the installation
    super::settings::installation_changed_for_test();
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
    super::settings::installation_changed_for_test();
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
    fn compositor_variables_are_found_when_missing() {
        let env = |vars: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                vars.iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        let run = |dir: &str| {
            assert_eq!(dir, "/var/run");
            vec![
                "wayland-1".to_owned(),
                "sway-ipc.0.sock".to_owned(),
                "seatd.sock".to_owned(),
            ]
        };
        // not under Wayland: nothing
        assert!(compositor_env(env(&[]), run).is_empty());
        // Batocera's test kit: only WAYLAND_DISPLAY and XDG_RUNTIME_DIR
        assert_eq!(
            compositor_env(
                env(&[
                    ("WAYLAND_DISPLAY", "wayland-1"),
                    ("XDG_RUNTIME_DIR", "/var/run")
                ]),
                run
            ),
            [
                ("SWAYSOCK", "/var/run/sway-ipc.0.sock".to_owned()),
                ("I3SOCK", "/var/run/sway-ipc.0.sock".to_owned()),
                ("XDG_SESSION_TYPE", "wayland".to_owned()),
            ]
        );
        // under Batocera's launcher: everything inherited
        assert!(
            compositor_env(
                env(&[
                    ("WAYLAND_DISPLAY", "wayland-1"),
                    ("SWAYSOCK", "/var/run/sway-ipc.0.sock"),
                    ("I3SOCK", "/var/run/sway-ipc.0.sock"),
                    ("XDG_SESSION_TYPE", "wayland"),
                ]),
                |_: &str| -> Vec<String> { panic!("no listing needed") }
            )
            .is_empty()
        );
        // only I3SOCK: SWAYSOCK takes it; no sway socket: none
        assert_eq!(
            compositor_env(
                env(&[
                    ("WAYLAND_DISPLAY", "wayland-1"),
                    ("I3SOCK", "/run/i3.sock"),
                    ("XDG_SESSION_TYPE", "wayland"),
                ]),
                run
            ),
            [("SWAYSOCK", "/run/i3.sock".to_owned())]
        );
        assert_eq!(
            compositor_env(
                env(&[("WAYLAND_DISPLAY", "wayland-0"), ("XDG_SESSION_TYPE", "x")]),
                |_: &str| vec!["wayland-0".to_owned()]
            ),
            []
        );
    }

    #[test]
    fn launch_commands_are_batocera_s() {
        assert_eq!(
            batocera_launch_command("emulatorlauncher -rom 'a b.zip'", &[], None),
            "( ( ( ( (\nemulatorlauncher -rom 'a b.zip'\n) 2> /dev/null ; echo $? >&3) | head -300 > /dev/null) 3>&1) | (read xs; exit $xs))"
        );
        assert_eq!(
            batocera_launch_command(
                "run",
                &[("SWAYSOCK", "/var/run/sway-ipc.0.sock".to_owned())],
                Some("/userdata/system/logs")
            ),
            "( ( ( ( (\nexport SWAYSOCK='/var/run/sway-ipc.0.sock'; run\n) 2> '/userdata/system/logs/es_launch_stderr.log' ; echo $? >&3) | head -300 > '/userdata/system/logs/es_launch_stdout.log') 3>&1) | (read xs; exit $xs))"
        );
        // a comment's parentheses or quote no longer reach bash's `((`
        // reading, nor end the wrapper (all three shells)
        let dir = tempfile::tempdir().unwrap();
        for command in [
            "true '$(touch ran)' # :-))))\ntrue",
            "true # it's\ntrue '))))\n'",
            "true # a trailing comment",
        ] {
            for shell in ["sh", "bash", "busybox"] {
                if !crate::test_support::on_path(shell) {
                    continue;
                }
                let mut c = std::process::Command::new(shell);
                if shell == "busybox" {
                    c.arg("sh");
                }
                let Ok(out) = c
                    .arg("-c")
                    .arg(batocera_launch_command(command, &[], None))
                    .current_dir(dir.path())
                    .output()
                else {
                    continue;
                };
                assert!(out.status.success(), "{shell} {command:?}");
                assert!(!dir.path().join("ran").exists(), "{shell} {command:?}");
            }
        }
        // the exit status goes through
        let status = crate::core::platform::run_system_command(&batocera_launch_command(
            "echo out; sh -c 'exit 3'",
            &[("MSTEST_VAR", "it's".to_owned())],
            None,
        ));
        assert_eq!(libc::WEXITSTATUS(status), 3);
        let status = crate::core::platform::run_system_command(&batocera_launch_command(
            "test \"$MSTEST_VAR\" = \"it's\"",
            &[("MSTEST_VAR", "it's".to_owned())],
            None,
        ));
        assert_eq!(libc::WEXITSTATUS(status), 0);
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
