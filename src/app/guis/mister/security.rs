//! SYSTEM SETTINGS > SECURITY: the neutral security page of the owner's
//! decision (Batocera's "Security" entries, adapted to MiSTer): for each
//! item its state, and the fix next to it, never a warning by itself.
//!
//! * Root password (`/etc/shadow`, kept across Linux updates) and Samba
//!   password (`samba.sh`): typed on the on-screen keyboard, shown masked
//!   in the menu.
//! * SSH host keys: shared by every MiSTer install or unique; generating
//!   new ones.
//! * Anonymous FTP: what anonymous users may do; denying uploads (kept
//!   across Linux updates).
//! * The services' state, with SERVICES one entry away.
//!
//! Cost: nothing until opened; opening reads `/etc/shadow`, `samba.sh`,
//! four host public keys and `proftpd.conf`, hashes `1` once (tens of
//! milliseconds) and scans `/proc` once, on the background worker.

use std::sync::Arc;

use super::services as services_screen;
use super::system_screen::{self, Loaded};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::Roots;
use crate::app::mister::system::security::{self, AnonymousFtp, PasswordCheck, SecurityStatus};
use crate::app::mister::system::services::Host;
use crate::core::locale::{self, tr};

/// What the screen needs from the system (a fake in tests).
pub trait SecurityBackend: Send + Sync {
    fn status(&self) -> SecurityStatus;
    fn set_root_password(&self, password: &str) -> Result<(), String>;
    fn set_samba_password(&self, password: &str) -> Result<(), String>;
    fn regenerate_host_keys(&self) -> Result<(), String>;
    fn disable_anonymous_ftp_write(&self) -> Result<(), String>;
}

/// The real system.
pub struct SystemSecurity;

impl SecurityBackend for SystemSecurity {
    fn status(&self) -> SecurityStatus {
        security::status(&Roots::system())
    }

    fn set_root_password(&self, password: &str) -> Result<(), String> {
        security::set_root_password(&Host::system(), password).map_err(|e| e.to_string())
    }

    fn set_samba_password(&self, password: &str) -> Result<(), String> {
        security::set_samba_password(&Host::system(), password).map_err(|e| e.to_string())
    }

    fn regenerate_host_keys(&self) -> Result<(), String> {
        security::regenerate_host_keys(&Host::system()).map_err(|e| e.to_string())
    }

    fn disable_anonymous_ftp_write(&self) -> Result<(), String> {
        security::disable_anonymous_ftp_write(&Host::system()).map_err(|e| e.to_string())
    }
}

/// Opens SECURITY (the menu entry).
pub fn open() {
    open_with(Arc::new(SystemSecurity));
}

/// Opens SECURITY on `backend`.
pub fn open_with(backend: Arc<dyn SecurityBackend>) {
    let load = backend.clone();
    Loaded::open(
        tr("SECURITY"),
        move || load.status(),
        move |s, status, screen| build(s, &backend, status, screen),
    );
}

/// The mask a set password shows (Batocera's).
const MASK: &str = "*********";

/// A password's state.
pub fn password_text(check: PasswordCheck) -> &'static str {
    match check {
        PasswordCheck::Default => tr("THE DEFAULT PASSWORD"),
        PasswordCheck::Changed => tr("CHANGED"),
        PasswordCheck::Empty => tr("NO PASSWORD"),
        PasswordCheck::Unknown => tr("UNKNOWN"),
    }
}

/// What anonymous FTP users may do.
pub fn anonymous_ftp_text(ftp: Option<AnonymousFtp>) -> &'static str {
    match ftp {
        None => tr("FTP NOT INSTALLED"),
        Some(AnonymousFtp::Off) => tr("OFF"),
        Some(AnonymousFtp::ReadOnly) => tr("DOWNLOADS ONLY"),
        Some(AnonymousFtp::Write) => tr("DOWNLOADS AND UPLOADS"),
    }
}

type Screen = Loaded<SecurityStatus>;

fn build(
    s: &mut GuiSettings,
    backend: &Arc<dyn SecurityBackend>,
    status: SecurityStatus,
    screen: &Screen,
) {
    s.add_group(tr("PASSWORDS"));
    {
        let backend = backend.clone();
        let screen = screen.clone();
        let description = locale::fmt(
            tr("{}, KEPT AFTER LINUX UPDATES"),
            &[&password_text(status.root_password)],
        );
        system_screen::add_action(s, tr("ROOT PASSWORD"), &description, MASK, move || {
            let backend = backend.clone();
            let screen = screen.clone();
            system_screen::edit_text_password(tr("ROOT PASSWORD"), "", true, move |password| {
                set_password(&backend, &screen, Password::Root, password);
            });
        });
    }
    {
        let backend = backend.clone();
        let screen = screen.clone();
        let (description, value) = match status.samba_password {
            Some(check) => (password_text(check), MASK),
            None => (tr("SAMBA IS NOT SET UP"), ""),
        };
        system_screen::add_action(s, tr("SAMBA PASSWORD"), description, value, move || {
            let backend = backend.clone();
            let screen = screen.clone();
            system_screen::edit_text_password(tr("SAMBA PASSWORD"), "", true, move |password| {
                set_password(&backend, &screen, Password::Samba, password);
            });
        });
    }

    s.add_group(tr("SSH"));
    let host_keys = if status.host_keys.is_empty() {
        tr("NOT GENERATED YET")
    } else if status.shared_host_keys() {
        tr("SHARED BY EVERY MISTER INSTALL")
    } else {
        tr("UNIQUE TO THIS MISTER")
    };
    system_screen::add_info(
        s,
        tr("SSH HOST KEYS"),
        host_keys,
        &status.host_keys.len().to_string(),
    );
    {
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::add_action(
            s,
            tr("GENERATE NEW HOST KEYS"),
            tr("SSH CLIENTS THAT CONNECTED BEFORE WILL REPORT A CHANGED HOST KEY"),
            "",
            move || {
                let backend = backend.clone();
                let screen = screen.clone();
                system_screen::confirm(
                    tr(
                        "NEW SSH HOST KEYS WILL REPLACE THE CURRENT ONES. SSH CLIENTS THAT \
                     CONNECTED BEFORE WILL REPORT A CHANGED HOST KEY.\nGENERATE NEW HOST KEYS?",
                    ),
                    tr("YES"),
                    tr("NO"),
                    move || {
                        let backend = backend.clone();
                        screen.act(
                            tr("GENERATING SSH HOST KEYS..."),
                            move || backend.regenerate_host_keys(),
                            |r| {
                                report(
                                    r,
                                    tr("NEW SSH HOST KEYS GENERATED"),
                                    tr("COULD NOT GENERATE THE HOST KEYS:\n{}"),
                                )
                            },
                        );
                    },
                );
            },
        );
    }

    s.add_group(tr("FTP"));
    system_screen::add_info(
        s,
        tr("ANONYMOUS FTP"),
        anonymous_ftp_text(status.anonymous_ftp),
        "",
    );
    if status.anonymous_ftp == Some(AnonymousFtp::Write) {
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::add_action(
            s,
            tr("DENY ANONYMOUS UPLOADS"),
            tr("KEPT AFTER LINUX UPDATES"),
            "",
            move || {
                let backend = backend.clone();
                screen.act(
                    tr("UPDATING THE FTP SETTINGS..."),
                    move || backend.disable_anonymous_ftp_write(),
                    |r| {
                        report(
                            r,
                            tr("ANONYMOUS UPLOADS DENIED"),
                            tr("COULD NOT CHANGE THE FTP SETTINGS:\n{}"),
                        )
                    },
                );
            },
        );
    }

    s.add_group(tr("SERVICES"));
    for state in &status.services {
        system_screen::add_info(
            s,
            services_screen::label(state.service),
            &services_screen::state_text(state),
            "",
        );
    }
    s.add_sub_menu(tr("MANAGE SERVICES"), services_screen::open);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Password {
    Root,
    Samba,
}

/// Checks and sets a password typed in the editor.
fn set_password(
    backend: &Arc<dyn SecurityBackend>,
    screen: &Screen,
    which: Password,
    password: &str,
) {
    if password.is_empty() {
        return;
    }
    if which == Password::Samba && security::check_samba_password(password).is_err() {
        // the backend's error, uppercased (one message to translate)
        system_screen::message(tr(
            "THE SAMBA PASSWORD MUST HAVE 1 TO 128 PRINTABLE CHARACTERS, \
             WITHOUT SPACES, QUOTES OR \\ $ ` * ? [",
        ));
        return;
    }
    let backend = backend.clone();
    let password = password.to_owned();
    let (title, done, failed) = match which {
        Password::Root => (
            tr("CHANGING THE ROOT PASSWORD..."),
            tr("ROOT PASSWORD CHANGED"),
            tr("COULD NOT CHANGE THE ROOT PASSWORD:\n{}"),
        ),
        Password::Samba => (
            tr("CHANGING THE SAMBA PASSWORD..."),
            tr("SAMBA PASSWORD CHANGED"),
            tr("COULD NOT CHANGE THE SAMBA PASSWORD:\n{}"),
        ),
    };
    screen.act(
        title,
        move || match which {
            Password::Root => backend.set_root_password(&password),
            Password::Samba => backend.set_samba_password(&password),
        },
        move |r| report(r, done, failed),
    );
}

/// A toast on success (`done`), a message on failure (`failed`, a
/// template taking the error).
fn report(result: Result<(), String>, done: &str, failed: &str) {
    match result {
        Ok(()) => system_screen::toast(done),
        Err(e) => system_screen::message(&locale::fmt(failed, &[&e])),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::services::tests::state;
    use crate::app::guis::mister::system_screen::test_util::*;
    use crate::app::mister::system::security::HostKey;
    use crate::app::mister::system::services::Service;

    struct FakeSecurity {
        status: Mutex<SecurityStatus>,
        calls: Mutex<Vec<String>>,
    }

    fn fake() -> Arc<FakeSecurity> {
        Arc::new(FakeSecurity {
            status: Mutex::new(SecurityStatus {
                root_password: PasswordCheck::Default,
                samba_password: Some(PasswordCheck::Default),
                host_keys: vec![HostKey {
                    file: "ssh_host_rsa_key.pub".into(),
                    fingerprint: security::SHARED_HOST_KEYS[0].into(),
                    shared: true,
                }],
                anonymous_ftp: Some(AnonymousFtp::Write),
                services: vec![state(Service::Ssh, true, true, true)],
            }),
            calls: Mutex::new(Vec::new()),
        })
    }

    impl SecurityBackend for FakeSecurity {
        fn status(&self) -> SecurityStatus {
            self.status.lock().unwrap().clone()
        }
        fn set_root_password(&self, password: &str) -> Result<(), String> {
            self.calls.lock().unwrap().push(format!("root {password}"));
            self.status.lock().unwrap().root_password = PasswordCheck::Changed;
            Ok(())
        }
        fn set_samba_password(&self, password: &str) -> Result<(), String> {
            self.calls.lock().unwrap().push(format!("samba {password}"));
            self.status.lock().unwrap().samba_password = Some(PasswordCheck::Changed);
            Ok(())
        }
        fn regenerate_host_keys(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("keys".into());
            let mut s = self.status.lock().unwrap();
            s.host_keys[0].shared = false;
            Ok(())
        }
        fn disable_anonymous_ftp_write(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("ftp".into());
            self.status.lock().unwrap().anonymous_ftp = Some(AnonymousFtp::ReadOnly);
            Ok(())
        }
    }

    #[test]
    fn shows_the_state_and_the_fixes() {
        let _env = Env::new();
        open_with(fake());
        let gui = wait_for_menu("SECURITY");
        assert_eq!(
            labels(&gui),
            [
                "ROOT PASSWORD",
                "SAMBA PASSWORD",
                "SSH HOST KEYS",
                "GENERATE NEW HOST KEYS",
                "ANONYMOUS FTP",
                "DENY ANONYMOUS UPLOADS",
                "SSH",
                "MANAGE SERVICES",
            ]
        );
        assert_eq!(
            row(&gui, "ROOT PASSWORD"),
            [
                "ROOT PASSWORD",
                "THE DEFAULT PASSWORD, KEPT AFTER LINUX UPDATES",
                MASK
            ]
        );
        assert_eq!(
            row(&gui, "SSH HOST KEYS")[1],
            "SHARED BY EVERY MISTER INSTALL"
        );
        assert_eq!(row(&gui, "ANONYMOUS FTP")[1], "DOWNLOADS AND UPLOADS");
        assert_eq!(
            row(&gui, "DENY ANONYMOUS UPLOADS")[1],
            "KEPT AFTER LINUX UPDATES"
        );
    }

    #[test]
    fn passwords_are_typed_then_set_in_the_background() {
        let env = Env::new();
        let f = fake();
        open_with(f.clone());
        let gui = wait_for_menu("SECURITY");

        type_next("s3cret!");
        select(&env, &gui, "ROOT PASSWORD");
        // the editor starts empty: the password is never shown
        assert_eq!(
            editors().last().unwrap(),
            &("ROOT PASSWORD".into(), String::new())
        );
        pump_until(|| row(&gui, "ROOT PASSWORD")[1].starts_with("CHANGED"));
        assert_eq!(*f.calls.lock().unwrap(), ["root s3cret!"]);

        // a Samba password samba.sh cannot hold is refused before any call
        type_next("with space");
        select(&env, &gui, "SAMBA PASSWORD");
        // the backend's own error, uppercased, as before its translation
        let e = security::check_samba_password("with space").unwrap_err();
        assert_eq!(
            top_message().unwrap(),
            crate::core::utils::string_util::to_upper(&e.to_string())
        );
        press_button("OK");
        type_next("good");
        select(&env, &gui, "SAMBA PASSWORD");
        pump_until(|| row(&gui, "SAMBA PASSWORD")[1] == "CHANGED");
        assert_eq!(*f.calls.lock().unwrap(), ["root s3cret!", "samba good"]);
    }

    #[test]
    fn fixes_run_after_confirmation_and_the_page_follows() {
        let env = Env::new();
        let f = fake();
        open_with(f.clone());
        let gui = wait_for_menu("SECURITY");

        select(&env, &gui, "GENERATE NEW HOST KEYS");
        press_button("YES");
        pump_until(|| row(&gui, "SSH HOST KEYS")[1] == "UNIQUE TO THIS MISTER");

        select(&env, &gui, "DENY ANONYMOUS UPLOADS");
        pump_until(|| row(&gui, "ANONYMOUS FTP")[1] == "DOWNLOADS ONLY");
        assert!(!labels(&gui).contains(&"DENY ANONYMOUS UPLOADS".to_owned()));
        assert_eq!(*f.calls.lock().unwrap(), ["keys", "ftp"]);
    }
}
