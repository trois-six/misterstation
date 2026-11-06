//! SYSTEM SETTINGS > SERVICES: SSH, FTP and Samba on or off (Batocera's
//! "Services" list), started or stopped at once and at boot, as MiSTer's
//! `ssh_on.sh`/`ssh_off.sh` and the FTP and Samba scripts do, by running
//! the daemons' own binaries (`services::set`).
//!
//! Each row shows the service's state (running, started at boot) with a
//! switch; A toggles it in the background under the busy popup, then the
//! states are read again. Turning SSH off asks first: it stops the open
//! sessions too and can leave no way in (the owner's decision).
//!
//! Cost: nothing until opened; opening scans `/proc` once (about 100
//! small reads, RAM) on the background worker, as does each toggle.

use std::sync::Arc;

use super::system_screen::{self, Loaded};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::Roots;
use crate::app::mister::system::services::{self, Host, Service, ServiceState};
use crate::core::components::switch_component::SwitchComponent;
use crate::core::gui_component;
use crate::core::locale::{self, tr};

/// What the screen needs from the system (a fake in tests).
pub trait ServicesBackend: Send + Sync {
    /// The state of every service (one `/proc` scan).
    fn states(&self) -> Vec<ServiceState>;
    /// Turns `service` on or off, at boot and now.
    fn set(&self, service: Service, on: bool, confirmed: bool) -> Result<(), String>;
}

/// The real system.
pub struct SystemServices;

impl ServicesBackend for SystemServices {
    fn states(&self) -> Vec<ServiceState> {
        services::states(&Roots::system())
    }

    fn set(&self, service: Service, on: bool, confirmed: bool) -> Result<(), String> {
        services::set(&Host::system(), service, on, confirmed).map_err(|e| e.to_string())
    }
}

/// Opens SERVICES (the menu entry).
pub fn open() {
    open_with(Arc::new(SystemServices));
}

/// Opens SERVICES on `backend`.
pub fn open_with(backend: Arc<dyn ServicesBackend>) {
    let load = backend.clone();
    Loaded::open(
        tr("SERVICES"),
        move || load.states(),
        move |s, states, screen| build(s, &backend, states, screen),
    );
}

/// The label of a service's row.
pub fn label(service: Service) -> &'static str {
    match service {
        Service::Ssh => "SSH",
        Service::Ftp => "FTP",
        Service::Samba => tr("SAMBA (FILE SHARING)"),
    }
}

/// The state line under a service's label.
pub fn state_text(state: &ServiceState) -> String {
    if !state.installed {
        return tr("NOT INSTALLED").to_owned();
    }
    let template = match (state.running(), state.enabled_at_boot) {
        (true, true) => tr("RUNNING, STARTED AT BOOT"),
        (true, false) => tr("RUNNING, NOT STARTED AT BOOT"),
        (false, true) => tr("STOPPED, STARTED AT BOOT"),
        (false, false) => tr("STOPPED, NOT STARTED AT BOOT"),
    };
    template.to_owned()
}

fn build(
    s: &mut GuiSettings,
    backend: &Arc<dyn ServicesBackend>,
    states: Vec<ServiceState>,
    screen: &Loaded<Vec<ServiceState>>,
) {
    s.add_group(tr("NETWORK SERVICES"));
    for state in states {
        let service = state.service;
        let description = state_text(&state);
        if !state.installed {
            system_screen::add_info(s, label(service), &description, "");
            continue;
        }
        let switch = gui_component::make(SwitchComponent::new(false));
        switch.borrow_mut().set_state(state.enabled_at_boot);
        let backend = backend.clone();
        let screen = screen.clone();
        let on = !state.enabled_at_boot;
        s.add_with_description(
            label(service),
            &description,
            Some(switch),
            Some(std::rc::Rc::new(move || {
                toggle(&backend, &screen, service, on);
            })),
            false,
            false,
        );
    }
}

/// Turns `service` on or off, asking first when it can lock the user out.
fn toggle(
    backend: &Arc<dyn ServicesBackend>,
    screen: &Loaded<Vec<ServiceState>>,
    service: Service,
    on: bool,
) {
    if services::needs_confirmation(service, on) {
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::confirm(
            tr(
                "DISABLING SSH STOPS IT NOW AND AT BOOT, AND CLOSES THE OPEN SSH SESSIONS. \
             IT CAN BE TURNED BACK ON FROM THIS MENU ONLY.\nDISABLE SSH?",
            ),
            tr("YES"),
            tr("NO"),
            move || apply(&backend, &screen, service, on, true),
        );
    } else {
        apply(backend, screen, service, on, false);
    }
}

fn apply(
    backend: &Arc<dyn ServicesBackend>,
    screen: &Loaded<Vec<ServiceState>>,
    service: Service,
    on: bool,
    confirmed: bool,
) {
    let name = label(service);
    let title = locale::fmt(
        if on {
            tr("STARTING {}...")
        } else {
            tr("STOPPING {}...")
        },
        &[&name],
    );
    let backend = backend.clone();
    screen.act(
        &title,
        move || backend.set(service, on, confirmed),
        move |result| match result {
            Ok(()) => {
                system_screen::toast(&locale::fmt(
                    if on {
                        tr("{} ENABLED")
                    } else {
                        tr("{} DISABLED")
                    },
                    &[&name],
                ));
            }
            Err(e) => system_screen::message(&locale::fmt(
                if on {
                    tr("COULD NOT ENABLE {}:\n{}")
                } else {
                    tr("COULD NOT DISABLE {}:\n{}")
                },
                &[&name, &e],
            )),
        },
    );
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::system_screen::test_util::*;
    use crate::app::mister::system::services::{BootScript, Process};

    /// A fake MiSTer: services kept in memory, calls recorded.
    pub(crate) struct FakeServices {
        pub states: Mutex<Vec<ServiceState>>,
        pub calls: Mutex<Vec<(Service, bool, bool)>>,
        pub fail: Mutex<Option<String>>,
    }

    pub(crate) fn state(
        service: Service,
        installed: bool,
        boot: bool,
        running: bool,
    ) -> ServiceState {
        ServiceState {
            service,
            installed,
            boot_script: if boot {
                BootScript::Enabled
            } else {
                BootScript::Disabled
            },
            enabled_at_boot: boot,
            processes: if running {
                vec![Process {
                    pid: 100,
                    ppid: 1,
                    comm: service.daemons()[0].to_owned(),
                }]
            } else {
                Vec::new()
            },
        }
    }

    impl FakeServices {
        pub(crate) fn new() -> Arc<Self> {
            Arc::new(Self {
                states: Mutex::new(vec![
                    state(Service::Ssh, true, true, true),
                    state(Service::Ftp, true, false, false),
                    state(Service::Samba, false, false, false),
                ]),
                calls: Mutex::new(Vec::new()),
                fail: Mutex::new(None),
            })
        }
    }

    impl ServicesBackend for FakeServices {
        fn states(&self) -> Vec<ServiceState> {
            self.states.lock().unwrap().clone()
        }

        fn set(&self, service: Service, on: bool, confirmed: bool) -> Result<(), String> {
            self.calls.lock().unwrap().push((service, on, confirmed));
            if let Some(e) = self.fail.lock().unwrap().clone() {
                return Err(e);
            }
            let mut states = self.states.lock().unwrap();
            let s = states.iter_mut().find(|s| s.service == service).unwrap();
            *s = state(service, true, on, on);
            Ok(())
        }
    }

    /// One message per state: the English of the joined pieces.
    #[test]
    fn state_texts_keep_their_english() {
        for (running, boot) in [(true, true), (true, false), (false, true), (false, false)] {
            let english = format!(
                "{}, {}",
                if running { "RUNNING" } else { "STOPPED" },
                if boot {
                    "STARTED AT BOOT"
                } else {
                    "NOT STARTED AT BOOT"
                }
            );
            assert_eq!(
                state_text(&state(Service::Ssh, true, boot, running)),
                english
            );
        }
        assert_eq!(
            state_text(&state(Service::Ssh, false, false, false)),
            "NOT INSTALLED"
        );
    }

    #[test]
    fn shows_each_service_with_its_state() {
        let _env = Env::new();
        open_with(FakeServices::new());
        let gui = wait_for_menu("SERVICES");
        // group headers show only when the theme styles them
        assert_eq!(labels(&gui), ["SSH", "FTP", "SAMBA (FILE SHARING)"]);
        assert_eq!(row(&gui, "SSH")[..2], ["SSH", "RUNNING, STARTED AT BOOT"]);
        assert_eq!(
            row(&gui, "FTP")[..2],
            ["FTP", "STOPPED, NOT STARTED AT BOOT"]
        );
        assert_eq!(
            row(&gui, "SAMBA (FILE SHARING)")[..2],
            ["SAMBA (FILE SHARING)", "NOT INSTALLED"]
        );
    }

    #[test]
    fn turning_a_service_on_applies_at_once_and_reloads() {
        let env = Env::new();
        let fake = FakeServices::new();
        open_with(fake.clone());
        let gui = wait_for_menu("SERVICES");
        select(&env, &gui, "FTP");
        pump_until(|| !fake.calls.lock().unwrap().is_empty() && top_menu_title().is_some());
        pump_until(|| row(&gui, "FTP")[1] == "RUNNING, STARTED AT BOOT");
        assert_eq!(*fake.calls.lock().unwrap(), [(Service::Ftp, true, false)]);
        let switch = row_component(&gui, "FTP");
        let on = switch
            .borrow()
            .as_any()
            .downcast_ref::<SwitchComponent>()
            .unwrap()
            .get_state();
        assert!(on);
    }

    #[test]
    fn disabling_ssh_asks_first() {
        let env = Env::new();
        let fake = FakeServices::new();
        open_with(fake.clone());
        let gui = wait_for_menu("SERVICES");

        // NO: nothing happens
        select(&env, &gui, "SSH");
        assert!(top_message().unwrap().contains("DISABLE SSH?"));
        press_button("NO");
        assert!(fake.calls.lock().unwrap().is_empty());

        // YES: stopped with the confirmation
        select(&env, &gui, "SSH");
        press_button("YES");
        pump_until(|| row(&gui, "SSH")[1] == "STOPPED, NOT STARTED AT BOOT");
        assert_eq!(*fake.calls.lock().unwrap(), [(Service::Ssh, false, true)]);
    }

    #[test]
    fn a_failure_is_reported() {
        let env = Env::new();
        let fake = FakeServices::new();
        *fake.fail.lock().unwrap() = Some("/usr/sbin/proftpd failed with status 1".into());
        open_with(fake.clone());
        let gui = wait_for_menu("SERVICES");
        select(&env, &gui, "FTP");
        pump_until(|| top_message().is_some());
        assert_eq!(
            top_message().unwrap(),
            "COULD NOT ENABLE FTP:\n/usr/sbin/proftpd failed with status 1"
        );
    }
}
