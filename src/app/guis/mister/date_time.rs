//! SYSTEM SETTINGS > DATE & TIME: Batocera's time zone and clock entries
//! on MiSTer, and the Ethernet MAC address (both settings live on the SD
//! card: `linux/timezone`, `linux/u-boot.txt`).
//!
//! * Time zone: a region list, then the zones of the region
//!   (`timezone.sh`'s two menus); the zone file is copied to
//!   `linux/timezone`, then MiSTerStation's own clock follows
//!   (`timezone::reload_local_time`, on the GUI thread).
//! * Clock: the date, whether NTP synchronized it, SYNC CLOCK NOW (one SNTP
//!   exchange), NTP SERVERS (the `server` lines of `/etc/ntp.conf`, ntpd
//!   restarted, kept after Linux updates), the RTC board's time and SAVE
//!   TIME TO THE RTC (offered once the clock is synchronized).
//! * MAC address (`open_mac_address`, also reachable from the network
//!   menus): the current and the next boot's address, a random locally
//!   administered one or one typed in; it applies at the next restart.
//!
//! Cost: nothing until opened; opening runs `adjtimex`, reads the RTC,
//! `/etc/ntp.conf` (about 1 KB, RAM) and finds the current zone (about 600
//! `stat`s on the root file system, in RAM) on the background worker. The pickers list directories of the
//! root file system when opened.

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use super::system_screen::{self, Loaded};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::Roots;
use crate::app::mister::system::services::{self, Host};
use crate::app::mister::system::time::{self, ClockStatus};
use crate::app::mister::system::timezone;
use crate::app::mister::system::uboot::{self, Mac, MacStatus};
use crate::core::locale::{self, tr};
use crate::core::utils::string_util::to_upper;
use crate::core::utils::time_util;
use crate::core::window;

/// How long SYNC CLOCK NOW waits for the server's answer.
pub const SYNC_TIMEOUT: Duration = Duration::from_secs(5);

/// The date format of the clock rows.
const DATE_FORMAT: &str = "%Y-%m-%d %H:%M";

/// What the time screen shows.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeState {
    /// `Region/City`; `None` without `linux/timezone` (UTC) or when it
    /// matches no zone.
    pub zone: Option<String>,
    /// `/etc/localtime` points to `linux/timezone`.
    pub linked: bool,
    pub clock: ClockStatus,
    /// The servers of `/etc/ntp.conf`; `None` when it cannot be read.
    pub ntp_servers: Option<Vec<String>>,
}

/// What the screens need from the system (a fake in tests).
pub trait TimeBackend: Send + Sync {
    fn state(&self) -> TimeState;
    fn regions(&self) -> Vec<String>;
    fn zones(&self, region: &str) -> Vec<String>;
    /// Copies the zone's file; returns whether it changed.
    fn apply_zone(&self, zone: &str) -> Result<bool, String>;
    /// Makes MiSTerStation's dates follow the new zone (GUI thread).
    fn reload_local_time(&self);
    /// Steps the clock from NTP; returns the correction in seconds.
    fn sync_now(&self) -> Result<f64, String>;
    fn save_to_rtc(&self) -> Result<(), String>;
    /// Replaces the NTP servers (ntpd restarted, saved for Linux updates).
    fn set_ntp_servers(&self, servers: &[String]) -> Result<(), String>;
    fn mac_status(&self) -> Result<MacStatus, String>;
    fn write_mac(&self, mac: Mac) -> Result<bool, String>;
}

/// The real system.
pub struct SystemTime;

impl TimeBackend for SystemTime {
    fn state(&self) -> TimeState {
        let roots = Roots::system();
        TimeState {
            zone: timezone::current_zone(&roots),
            linked: timezone::localtime_linked(&roots),
            clock: time::clock_status(&roots),
            ntp_servers: services::ntp_servers(&roots).ok(),
        }
    }

    fn regions(&self) -> Vec<String> {
        timezone::regions(&Roots::system())
    }

    fn zones(&self, region: &str) -> Vec<String> {
        timezone::zones(&Roots::system(), region)
    }

    fn apply_zone(&self, zone: &str) -> Result<bool, String> {
        timezone::apply(&Roots::system(), zone).map_err(|e| e.to_string())
    }

    fn reload_local_time(&self) {
        timezone::reload_local_time();
    }

    fn sync_now(&self) -> Result<f64, String> {
        time::sync_now(time::NTP_SERVER, SYNC_TIMEOUT).map_err(|e| e.to_string())
    }

    fn save_to_rtc(&self) -> Result<(), String> {
        time::save_to_rtc(&time::rtc_device(&Roots::system())).map_err(|e| e.to_string())
    }

    fn set_ntp_servers(&self, servers: &[String]) -> Result<(), String> {
        services::set_ntp_servers(&Host::system(), servers).map_err(|e| e.to_string())
    }

    fn mac_status(&self) -> Result<MacStatus, String> {
        uboot::mac_status(&Roots::system()).map_err(|e| e.to_string())
    }

    fn write_mac(&self, mac: Mac) -> Result<bool, String> {
        uboot::write_mac(&Roots::system(), mac).map_err(|e| e.to_string())
    }
}

type TimeScreen = Loaded<TimeState>;

/// Opens DATE & TIME (the menu entry).
pub fn open() {
    open_with(Arc::new(SystemTime));
}

/// Opens DATE & TIME on `backend`.
pub fn open_with(backend: Arc<dyn TimeBackend>) {
    let load = backend.clone();
    Loaded::open(
        tr("DATE & TIME"),
        move || load.state(),
        move |s, state, screen| build(s, &backend, state, screen),
    );
}

/// A Unix time in MiSTerStation's local time.
fn local(secs: i64) -> String {
    time_util::time_to_string(secs, DATE_FORMAT)
}

/// The clock's synchronization state.
pub fn sync_text(clock: &ClockStatus) -> String {
    let sync = match clock.sync {
        Some(s) if s.synchronized() => tr("SYNCHRONIZED"),
        Some(_) => tr("NOT SYNCHRONIZED"),
        None => tr("SYNCHRONIZATION UNKNOWN"),
    };
    let ntp = if clock.ntpd_running {
        tr("NTP RUNNING")
    } else {
        tr("NTP STOPPED")
    };
    format!("{sync}, {ntp}")
}

/// The servers typed in the NTP SERVERS editor: names separated by
/// spaces or commas. `Err` names the first invalid one (`ntpd` would not
/// resolve it), or is empty when there is none at all.
pub fn parse_ntp_servers(text: &str) -> Result<Vec<String>, String> {
    let servers: Vec<String> = text
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if servers.is_empty() {
        return Err(String::new());
    }
    match servers.iter().find(|s| !services::valid_server_name(s)) {
        Some(bad) => Err(bad.clone()),
        None => Ok(servers),
    }
}

/// A zone's label: `Buenos Aires` for `Argentina/Buenos_Aires`.
pub fn zone_label(zone: &str) -> String {
    zone.replace('_', " ")
}

fn build(
    s: &mut GuiSettings,
    backend: &Arc<dyn TimeBackend>,
    state: TimeState,
    screen: &TimeScreen,
) {
    s.add_group(tr("TIME ZONE"));
    let zone = state
        .zone
        .as_deref()
        .map_or_else(|| "UTC".to_owned(), zone_label);
    let description = if state.linked {
        ""
    } else {
        tr("NOT USED: /ETC/LOCALTIME POINTS ELSEWHERE")
    };
    {
        let backend = backend.clone();
        let screen = screen.clone();
        let current = state.zone.clone().unwrap_or_default();
        system_screen::add_action(s, tr("TIME ZONE"), description, &zone, move || {
            pick_region(&backend, &screen, &current);
        });
    }

    s.add_group(tr("CLOCK"));
    let now = state
        .clock
        .now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let date = if state.clock.plausible {
        local(now)
    } else {
        tr("NOT SET").to_owned()
    };
    system_screen::add_info(s, tr("DATE AND TIME"), &sync_text(&state.clock), &date);
    {
        let backend = backend.clone();
        let screen = screen.clone();
        let description = locale::fmt(tr("FROM {}"), &[&to_upper(time::NTP_SERVER)]);
        system_screen::add_action(s, tr("SYNC CLOCK NOW"), &description, "", move || {
            let backend = backend.clone();
            screen.act(
                tr("SYNCHRONIZING THE CLOCK..."),
                move || backend.sync_now(),
                |r| match r {
                    Ok(offset) => system_screen::toast(&locale::fmt(
                        tr("CLOCK SYNCHRONIZED ({} S)"),
                        &[&format!("{offset:+.3}")],
                    )),
                    Err(e) => {
                        system_screen::message_fmt(tr("COULD NOT SYNCHRONIZE THE CLOCK:\n{}"), &e)
                    }
                },
            );
        });
    }
    add_ntp_servers(s, backend, state.ntp_servers.as_deref(), screen);
    let rtc = match (state.clock.rtc_present, state.clock.rtc_time) {
        (false, _) => tr("NOT FITTED").to_owned(),
        (true, Some(t)) => local(t),
        (true, None) => tr("UNREADABLE").to_owned(),
    };
    system_screen::add_info(s, tr("REAL-TIME CLOCK"), "", &rtc);
    if state.clock.rtc_present {
        if state.clock.can_save_to_rtc() {
            let backend = backend.clone();
            let screen = screen.clone();
            system_screen::add_action(s, tr("SAVE TIME TO THE RTC"), "", "", move || {
                let backend = backend.clone();
                screen.act(
                    tr("SAVING THE TIME..."),
                    move || backend.save_to_rtc(),
                    |r| match r {
                        Ok(()) => system_screen::toast(tr("TIME SAVED TO THE RTC")),
                        Err(e) => system_screen::message_fmt(
                            tr("COULD NOT SAVE THE TIME TO THE RTC:\n{}"),
                            &e,
                        ),
                    },
                );
            });
        } else {
            system_screen::add_info(
                s,
                tr("SAVE TIME TO THE RTC"),
                tr("THE CLOCK MUST BE SYNCHRONIZED FIRST"),
                "",
            );
        }
    }

    s.add_group(tr("ETHERNET"));
    let backend = backend.clone();
    s.add_sub_menu(tr("MAC ADDRESS"), move || {
        open_mac_address_with(backend.clone())
    });
}

/// NTP SERVERS: the servers ntpd uses, edited as one line.
fn add_ntp_servers(
    s: &mut GuiSettings,
    backend: &Arc<dyn TimeBackend>,
    servers: Option<&[String]>,
    screen: &TimeScreen,
) {
    let Some(servers) = servers else {
        system_screen::add_info(s, tr("NTP SERVERS"), tr("/ETC/NTP.CONF IS MISSING"), "");
        return;
    };
    let current = servers.join(" ");
    let backend = backend.clone();
    let screen = screen.clone();
    let description = if servers.is_empty() {
        tr("NONE").to_owned()
    } else {
        servers.join(", ")
    };
    system_screen::add_action(s, tr("NTP SERVERS"), &description, "", move || {
        let backend = backend.clone();
        let screen = screen.clone();
        let unchanged = current.clone();
        system_screen::edit_text(tr("NTP SERVERS"), &current, move |text| {
            let servers = match parse_ntp_servers(text) {
                Ok(servers) => servers,
                Err(bad) if bad.is_empty() => {
                    system_screen::message(tr("ENTER AT LEAST ONE NTP SERVER"));
                    return;
                }
                Err(bad) => {
                    system_screen::message_fmt(tr("INVALID NTP SERVER:\n{}"), &bad);
                    return;
                }
            };
            if servers.join(" ") == unchanged {
                return;
            }
            let backend = backend.clone();
            screen.act(
                tr("SAVING THE NTP SERVERS..."),
                move || backend.set_ntp_servers(&servers),
                |r| match r {
                    Ok(()) => system_screen::toast(tr("NTP SERVERS SAVED")),
                    Err(e) => {
                        system_screen::message_fmt(tr("COULD NOT SAVE THE NTP SERVERS:\n{}"), &e)
                    }
                },
            );
        });
    });
}

/// The region list, then the zones of the picked region.
fn pick_region(backend: &Arc<dyn TimeBackend>, screen: &TimeScreen, current: &str) {
    let b = backend.clone();
    let backend = backend.clone();
    let screen = screen.clone();
    let current = current.to_owned();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || b.regions(),
        move |regions| {
            let selected = current.split('/').next().unwrap_or("").to_owned();
            let choices = regions.into_iter().map(|r| (zone_label(&r), r)).collect();
            system_screen::pick(tr("TIME ZONE"), choices, &selected, move |region| {
                pick_zone(&backend, &screen, &region, &current);
            });
        },
    );
}

fn pick_zone(backend: &Arc<dyn TimeBackend>, screen: &TimeScreen, region: &str, current: &str) {
    let b = backend.clone();
    let backend = backend.clone();
    let screen = screen.clone();
    let r = region.to_owned();
    let title = to_upper(&zone_label(region));
    let current = current.to_owned();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || b.zones(&r),
        move |zones| {
            let choices = zones
                .into_iter()
                .map(|z| {
                    let city = z.split_once('/').map_or(z.as_str(), |(_, c)| c);
                    (zone_label(city), z.clone())
                })
                .collect();
            system_screen::pick(&title, choices, &current, move |zone| {
                set_zone(&backend, &screen, &zone);
            });
        },
    );
}

fn set_zone(backend: &Arc<dyn TimeBackend>, screen: &TimeScreen, zone: &str) {
    let b = backend.clone();
    let backend = backend.clone();
    let z = zone.to_owned();
    let label = zone_label(zone);
    screen.act(
        tr("SETTING THE TIME ZONE..."),
        move || b.apply_zone(&z),
        move |r| match r {
            Ok(_) => {
                // before the rebuild, so the dates shown use the new zone
                backend.reload_local_time();
                system_screen::toast(&locale::fmt(tr("TIME ZONE: {}"), &[&to_upper(&label)]));
            }
            Err(e) => system_screen::message_fmt(tr("COULD NOT SET THE TIME ZONE:\n{}"), &e),
        },
    );
}

// ---------------------------------------------------------------------
// MAC address
// ---------------------------------------------------------------------

type MacScreen = Loaded<Result<MacStatus, String>>;

/// Opens MAC ADDRESS on the real system (for the network menus too).
pub fn open_mac_address() {
    open_mac_address_with(Arc::new(SystemTime));
}

/// Opens MAC ADDRESS on `backend`.
pub fn open_mac_address_with(backend: Arc<dyn TimeBackend>) {
    let load = backend.clone();
    Loaded::open(
        tr("MAC ADDRESS"),
        move || load.mac_status(),
        move |s, state, screen| build_mac(s, &backend, state, screen),
    );
}

fn mac_text(mac: Option<Mac>, none: &str) -> String {
    mac.map_or_else(|| none.to_owned(), |m| m.to_string())
}

fn build_mac(
    s: &mut GuiSettings,
    backend: &Arc<dyn TimeBackend>,
    state: Result<MacStatus, String>,
    screen: &MacScreen,
) {
    let status = match state {
        Ok(status) => status,
        Err(e) => {
            system_screen::add_info(s, tr("MAC ADDRESS"), &to_upper(&e), "");
            return;
        }
    };
    system_screen::add_info(
        s,
        tr("CURRENT ADDRESS"),
        "",
        &mac_text(status.current, tr("NO ETHERNET")),
    );
    let mut notes = Vec::new();
    if status.is_default() {
        notes.push(tr("THE ADDRESS EVERY MISTER SHARES"));
    }
    if status.pending() {
        notes.push(tr("APPLIES AT THE NEXT RESTART"));
    }
    system_screen::add_info(
        s,
        tr("AT THE NEXT RESTART"),
        &notes.join(", "),
        &mac_text(status.configured, tr("INVALID IN U-BOOT.TXT")),
    );
    {
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::add_action(
            s,
            tr("USE A RANDOM ADDRESS"),
            tr("LOCALLY ADMINISTERED, UNIQUE TO THIS MISTER"),
            "",
            move || write_mac(&backend, &screen, Mac::random()),
        );
    }
    let backend = backend.clone();
    let screen = screen.clone();
    let initial = mac_text(status.configured, "");
    system_screen::add_action(s, tr("ENTER AN ADDRESS"), "", "", move || {
        let backend = backend.clone();
        let screen = screen.clone();
        system_screen::edit_text(tr("MAC ADDRESS"), &initial, move |text| {
            match Mac::parse(text.trim()).and_then(Mac::validate) {
                Ok(mac) => write_mac(&backend, &screen, mac),
                Err(e) => system_screen::message_fmt(
                    tr("INVALID MAC ADDRESS:\n{}"),
                    &to_upper(&e.to_string()),
                ),
            }
        });
    });
}

fn write_mac(backend: &Arc<dyn TimeBackend>, screen: &MacScreen, mac: Mac) {
    let backend = backend.clone();
    screen.act(
        tr("SAVING THE MAC ADDRESS..."),
        move || backend.write_mac(mac),
        move |r| match r {
            Ok(true) => window::reboot_required(false),
            Ok(false) => {}
            Err(e) => system_screen::message_fmt(tr("COULD NOT SAVE THE MAC ADDRESS:\n{}"), &e),
        },
    );
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::SystemTime as StdTime;

    use super::*;
    use crate::app::guis::gui_settings::test_util::Env;
    use crate::app::guis::mister::system_screen::test_util::*;
    use crate::app::mister::system::time::ClockSync;

    struct FakeTime {
        state: Mutex<TimeState>,
        mac: Mutex<MacStatus>,
        calls: Mutex<Vec<String>>,
    }

    fn clock(sync: bool, rtc: bool) -> ClockStatus {
        ClockStatus {
            now: StdTime::UNIX_EPOCH + Duration::from_secs(1_790_000_000),
            plausible: true,
            sync: Some(ClockSync {
                state: 0,
                status: if sync { 0 } else { libc::STA_UNSYNC },
                max_error_us: 0,
                est_error_us: 0,
            }),
            rtc_present: rtc,
            rtc_time: rtc.then_some(1_790_000_000),
            ntpd_running: true,
        }
    }

    fn fake(sync: bool, rtc: bool) -> Arc<FakeTime> {
        Arc::new(FakeTime {
            state: Mutex::new(TimeState {
                zone: None,
                linked: true,
                clock: clock(sync, rtc),
                ntp_servers: Some(vec!["0.pool.ntp.org".into(), "1.pool.ntp.org".into()]),
            }),
            mac: Mutex::new(MacStatus {
                current: Some(uboot::DEFAULT_MAC),
                configured: Some(uboot::DEFAULT_MAC),
                set_in_file: false,
            }),
            calls: Mutex::new(Vec::new()),
        })
    }

    impl TimeBackend for FakeTime {
        fn state(&self) -> TimeState {
            self.state.lock().unwrap().clone()
        }
        fn regions(&self) -> Vec<String> {
            vec!["America".into(), "Europe".into()]
        }
        fn zones(&self, region: &str) -> Vec<String> {
            match region {
                "America" => vec![
                    "America/Argentina/Buenos_Aires".into(),
                    "America/New_York".into(),
                ],
                _ => vec!["Europe/Paris".into()],
            }
        }
        fn apply_zone(&self, zone: &str) -> Result<bool, String> {
            self.calls.lock().unwrap().push(format!("zone {zone}"));
            self.state.lock().unwrap().zone = Some(zone.to_owned());
            Ok(true)
        }
        fn reload_local_time(&self) {
            self.calls.lock().unwrap().push("reload".into());
        }
        fn sync_now(&self) -> Result<f64, String> {
            self.calls.lock().unwrap().push("sync".into());
            let mut state = self.state.lock().unwrap();
            state.clock = clock(true, state.clock.rtc_present);
            Ok(-1.5)
        }
        fn save_to_rtc(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("rtc".into());
            Ok(())
        }
        fn set_ntp_servers(&self, servers: &[String]) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("ntp {}", servers.join(" ")));
            self.state.lock().unwrap().ntp_servers = Some(servers.to_vec());
            Ok(())
        }
        fn mac_status(&self) -> Result<MacStatus, String> {
            Ok(*self.mac.lock().unwrap())
        }
        fn write_mac(&self, mac: Mac) -> Result<bool, String> {
            self.calls.lock().unwrap().push(format!("mac {mac}"));
            let mut m = self.mac.lock().unwrap();
            m.configured = Some(mac);
            m.set_in_file = true;
            Ok(true)
        }
    }

    #[test]
    fn the_time_zone_is_picked_by_region_then_city() {
        let env = Env::new();
        let f = fake(true, false);
        open_with(f.clone());
        let gui = wait_for_menu("DATE & TIME");
        assert_eq!(value(&gui, "TIME ZONE"), "UTC");
        select(&env, &gui, "TIME ZONE");
        let regions = wait_for_menu("TIME ZONE");
        assert_eq!(labels(&regions), ["America", "Europe"]);
        select(&env, &regions, "America");
        let zones = wait_for_menu("AMERICA");
        assert_eq!(labels(&zones), ["Argentina/Buenos Aires", "New York"]);
        select(&env, &zones, "New York");
        pump_until(|| value(&gui, "TIME ZONE") == "America/New York");
        // the zone is written, then MiSTerStation's clock follows
        assert_eq!(
            *f.calls.lock().unwrap(),
            ["zone America/New_York", "reload"]
        );
        assert_eq!(top_menu_title().as_deref(), Some("DATE & TIME"));
    }

    #[test]
    fn the_rtc_is_offered_once_the_clock_is_synchronized() {
        let env = Env::new();
        let f = fake(false, true);
        open_with(f.clone());
        let gui = wait_for_menu("DATE & TIME");
        assert_eq!(
            row(&gui, "DATE AND TIME")[1],
            "NOT SYNCHRONIZED, NTP RUNNING"
        );
        assert_eq!(
            row(&gui, "SAVE TIME TO THE RTC")[1],
            "THE CLOCK MUST BE SYNCHRONIZED FIRST"
        );
        select(&env, &gui, "SYNC CLOCK NOW");
        pump_until(|| row(&gui, "DATE AND TIME")[1] == "SYNCHRONIZED, NTP RUNNING");
        select(&env, &gui, "SAVE TIME TO THE RTC");
        pump_until(|| f.calls.lock().unwrap().len() == 2);
        assert_eq!(*f.calls.lock().unwrap(), ["sync", "rtc"]);
    }

    #[test]
    fn ntp_servers_are_typed_validated_and_saved() {
        let env = Env::new();
        let f = fake(true, false);
        open_with(f.clone());
        let gui = wait_for_menu("DATE & TIME");
        assert_eq!(
            row(&gui, "NTP SERVERS")[1],
            "0.pool.ntp.org, 1.pool.ntp.org"
        );

        // a name ntpd cannot resolve is refused before anything runs
        type_next("time.example.com bad_name");
        select(&env, &gui, "NTP SERVERS");
        assert_eq!(
            top_message().as_deref(),
            Some("INVALID NTP SERVER:\nbad_name")
        );
        press_button("OK");
        // so is an empty list
        type_next("  , ");
        select(&env, &gui, "NTP SERVERS");
        assert_eq!(
            top_message().as_deref(),
            Some("ENTER AT LEAST ONE NTP SERVER")
        );
        press_button("OK");
        // the same servers change nothing
        type_next("0.pool.ntp.org,1.pool.ntp.org");
        select(&env, &gui, "NTP SERVERS");
        assert!(f.calls.lock().unwrap().is_empty());

        type_next("time.example.com, 192.168.1.1");
        select(&env, &gui, "NTP SERVERS");
        pump_until(|| row(&gui, "NTP SERVERS")[1] == "time.example.com, 192.168.1.1");
        assert_eq!(
            *f.calls.lock().unwrap(),
            ["ntp time.example.com 192.168.1.1"]
        );
        // the editor starts from the servers, one line
        assert_eq!(
            editors().last().unwrap(),
            &(
                "NTP SERVERS".to_owned(),
                "0.pool.ntp.org 1.pool.ntp.org".to_owned()
            )
        );
    }

    #[test]
    fn without_ntp_conf_the_servers_are_not_editable() {
        let env = Env::new();
        let f = fake(true, false);
        f.state.lock().unwrap().ntp_servers = None;
        open_with(f.clone());
        let gui = wait_for_menu("DATE & TIME");
        assert_eq!(row(&gui, "NTP SERVERS")[1], "/ETC/NTP.CONF IS MISSING");
        select(&env, &gui, "NTP SERVERS");
        assert!(editors().is_empty());
    }

    #[test]
    fn typed_ntp_servers() {
        assert_eq!(
            parse_ntp_servers(" a.org,b.org  10.0.0.1 "),
            Ok(vec!["a.org".into(), "b.org".into(), "10.0.0.1".into()])
        );
        assert_eq!(parse_ntp_servers(""), Err(String::new()));
        assert_eq!(parse_ntp_servers("a.org -b.org"), Err("-b.org".into()));
        assert_eq!(parse_ntp_servers("a..org"), Err("a..org".into()));
    }

    #[test]
    fn without_an_rtc_nothing_is_offered() {
        let _env = Env::new();
        open_with(fake(true, false));
        let gui = wait_for_menu("DATE & TIME");
        assert_eq!(value(&gui, "REAL-TIME CLOCK"), "NOT FITTED");
        assert!(!labels(&gui).contains(&"SAVE TIME TO THE RTC".to_owned()));
    }

    #[test]
    fn the_mac_address_is_typed_or_random_and_validated() {
        let env = Env::new();
        let f = fake(true, false);
        open_mac_address_with(f.clone());
        let gui = wait_for_menu("MAC ADDRESS");
        assert_eq!(value(&gui, "CURRENT ADDRESS"), "02:03:04:05:06:07");
        assert_eq!(
            row(&gui, "AT THE NEXT RESTART")[1],
            "THE ADDRESS EVERY MISTER SHARES"
        );

        // multicast addresses are refused
        type_next("01:00:5e:00:00:01");
        select(&env, &gui, "ENTER AN ADDRESS");
        assert!(top_message().unwrap().starts_with("INVALID MAC ADDRESS"));
        press_button("OK");

        type_next("02:11:22:33:44:55");
        select(&env, &gui, "ENTER AN ADDRESS");
        pump_until(|| value(&gui, "AT THE NEXT RESTART") == "02:11:22:33:44:55");
        assert_eq!(
            row(&gui, "AT THE NEXT RESTART")[1],
            "APPLIES AT THE NEXT RESTART"
        );

        select(&env, &gui, "USE A RANDOM ADDRESS");
        pump_until(|| f.calls.lock().unwrap().len() == 2);
        let random = Mac::parse(f.calls.lock().unwrap()[1].trim_start_matches("mac ")).unwrap();
        assert!(random.is_locally_administered() && !random.is_multicast());
    }
}
