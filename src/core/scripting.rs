//! Port of `es-core/src/Scripting.{h,cpp}`: user scripts run on events.
//!
//! For an event `name`, every executable file of `<exe dir>/scripts/name/`
//! and then of `~/.emulationstation/scripts/name/` (each sorted by name) is
//! run through the shell with the non-empty leading arguments appended as
//! `"arg"`. The first script that fails stops the event.

use std::ffi::CStr;

use super::platform;
use super::utils::file_system_util;

/// `fireEvent(eventName, arg1 = "", arg2 = "", arg3 = "", arg4 = "")`:
/// `args` holds `arg1..arg4` (missing ones are `""`, extra ones ignored).
/// Returns the status of the last script run (0 if none ran or all
/// succeeded).
///
/// ES quirk: an empty argument hides all the following ones.
///
/// ES bug fixed: ES wraps the arguments in double quotes without escaping
/// them and leaves the script path bare, so the shell expanded `$`, `` ` ``
/// and `\` in game names and paths (`Ca$h` reached the script as `Ca`, a
/// name could run commands) and a `"` or a space in the path broke the
/// command. Both are quoted with [`shell_quote`].
pub fn fire_event(event_name: &str, args: &[&str]) -> i32 {
    let arg = |i: usize| args.get(i).copied().unwrap_or("");
    let (arg1, arg2, arg3, arg4) = (arg(0), arg(1), arg(2), arg(3));

    log::debug!("fireEvent: {event_name} {arg1} {arg2}");

    let mut script_dir_list = Vec::new();

    // check in exepath
    let test = file_system_util::get_exe_path() + "/scripts/" + event_name;
    if file_system_util::exists(&test) {
        script_dir_list.push(test);
    }

    // check in homepath
    let test = file_system_util::get_home_path() + "/.emulationstation/scripts/" + event_name;
    if file_system_util::exists(&test) {
        script_dir_list.push(test);
    }
    let mut ret = 0;
    // loop over found script paths per event and over scripts found in eventName folder.
    for dir in &script_dir_list {
        let scripts = file_system_util::get_dir_content(dir, false);
        for it in &scripts {
            if !file_system_util::is_executable(it) {
                log::warn!("{it} is not executable. Review file permissions.");
                continue;
            }
            let mut script = shell_quote(it);
            if !arg1.is_empty() {
                script += &format!(" {}", shell_quote(arg1));
                if !arg2.is_empty() {
                    script += &format!(" {}", shell_quote(arg2));
                    if !arg3.is_empty() {
                        script += &format!(" {}", shell_quote(arg3));
                        if !arg4.is_empty() {
                            script += &format!(" {}", shell_quote(arg4));
                        }
                    }
                }
            }
            log::debug!("executing: {script}");
            ret = platform::run_system_command(&script);
            let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if ret != 0 {
                log::warn!(
                    "{script} failed with exit code != 0. Terminating processing for this event."
                );
                if errno == libc::ENOENT {
                    // SAFETY: strerror returns a valid NUL-terminated string.
                    let message =
                        unsafe { CStr::from_ptr(libc::strerror(errno)) }.to_string_lossy();
                    log::warn!("Exit code: {errno} ({message})");
                    log::warn!(
                        "It is not executable by the current user (usually 'pi'). Review file permissions."
                    );
                }
                return ret;
            }
        }
    }
    ret
}

/// `value` in double quotes, with the characters the shell still
/// interprets there (`\`, `"`, `$`, `` ` ``) escaped: `system()` passes it
/// on verbatim.
fn shell_quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for c in value.chars() {
        if matches!(c, '\\' | '"' | '$' | '`') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::utils::file_system_util::{set_home_path, test_home_lock};
    use std::os::unix::fs::PermissionsExt;

    fn script(path: &str, body: &str) {
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn runs_scripts_in_order_with_arguments() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_str().unwrap().to_owned();
        set_home_path(&home);
        let scripts = format!("{home}/.emulationstation/scripts/game-start");
        std::fs::create_dir_all(&scripts).unwrap();
        let out = format!("{home}/out");
        script(
            &format!("{scripts}/b.sh"),
            &format!("echo \"b:$#:$1:$2:$3\" >> {out}"),
        );
        script(
            &format!("{scripts}/a.sh"),
            &format!("echo \"a:$#:$1:$2:$3\" >> {out}"),
        );
        std::fs::write(format!("{scripts}/c.txt"), "not executable").unwrap();

        assert_eq!(
            fire_event("game-start", &["/roms/x y.sfc", "", "ignored"]),
            0
        );
        assert_eq!(
            std::fs::read_to_string(&out).unwrap(),
            "a:1:/roms/x y.sfc::\nb:1:/roms/x y.sfc::\n"
        );

        script(&format!("{scripts}/a.sh"), "exit 2");
        std::fs::remove_file(&out).unwrap();
        assert_ne!(fire_event("game-start", &[]), 0);
        // the failure stops the event: b.sh did not run
        assert!(!std::path::Path::new(&out).exists());

        assert_eq!(fire_event("no-such-event", &["x"]), 0);
    }

    #[test]
    fn arguments_and_paths_reach_the_script_verbatim() {
        let _home = test_home_lock();
        let dir = tempfile::tempdir().unwrap();
        let home = format!("{}/my \"home\"", dir.path().to_str().unwrap());
        set_home_path(&home);
        let scripts = format!("{home}/.emulationstation/scripts/game-end");
        std::fs::create_dir_all(&scripts).unwrap();
        let out = format!("{}/out", dir.path().to_str().unwrap());
        script(
            &format!("{scripts}/a b.sh"),
            &format!("printf '%s|%s|%s|%s' \"$1\" \"$2\" \"$3\" \"$4\" > {out}"),
        );
        // ES bug fixed: ES ran `.../my "home"/.../a b.sh "Ca$h"...`
        let args = ["Ca$h", "a \"b\" c", "`touch x` $(id) \\n", "it's"];
        assert_eq!(fire_event("game-end", &args), 0);
        assert_eq!(std::fs::read_to_string(&out).unwrap(), args.join("|"));
        assert_eq!(shell_quote("a$b"), "\"a\\$b\"");
    }
}
