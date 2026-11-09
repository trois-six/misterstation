//! Settings a Linux update loses, kept on the SD card and re-applied when
//! MiSTerStation starts after boot (not part of ES).
//!
//! A Linux update replaces `linux/linux.img`, the root file system, so
//! everything MiSTerStation changed under `/etc` is back to the image's
//! defaults: the root password (`/etc/shadow`), SSH and FTP on or off at
//! boot (the init script renames), the NTP servers (`/etc/ntp.conf`) and
//! anonymous FTP uploads denied on the security page (`/etc/proftpd.conf`).
//! What survives is on the exFAT partition: Wi-Fi, time zone, Samba
//! (`samba.sh`), and the six files Downloader copies back into a new
//! image. So when MiSTerStation changes one of them, it also saves it
//! under `/media/fat/linux/`:
//!
//! * [`STATE`] (`misterstation.conf`): the Linux version it was made on
//!   (`/MiSTer.version`), root's password hash, `ssh` and `ftp` (`on` /
//!   `off`), `ntp=yes` when [`NTP_COPY`] holds a copy of `ntp.conf`, and
//!   `anonymous_ftp_write=deny` when anonymous FTP uploads were denied.
//!   Only what MiSTerStation changed is listed: the rest follows the image.
//! * [`NTP_COPY`] (`ntp.conf`).
//!
//! [`reconcile`] runs once per boot ([`start_boot_tasks`]): when the
//! Linux version differs from the saved one, the image was replaced and
//! every saved item that differs is applied again (one read-write window
//! of the root); when it is the same, an item that differs was changed by
//! hand (`passwd`, `ssh_off.sh`...) and the saved copy follows it, so a
//! later update re-applies the user's latest choice. Reinstalling the very
//! same release is not detected as an update.
//!
//! Cost: nothing at all until MiSTerStation changes one of these items.
//! Then, once per boot: one read of `misterstation.conf` (exFAT, under 200
//! bytes) and `/MiSTer.version` (6 bytes), and only for the items saved:
//! `/etc/shadow`, two `stat`s, the two `ntp.conf`, `/etc/proftpd.conf`
//! (and a `/proc` scan when `proftpd` must reload). Writes only when
//! something differs. The boot tasks run on one short-lived thread.

use std::io;

use super::Roots;
use super::atomic::write_atomic;
use super::cifs::{self, MountReport};
use super::info::linux_version;
use super::security;
use super::services::{self, BootScript, Host, Job, RootGuard, Service};
use super::worker::Waker;

/// The saved settings.
pub const STATE: &str = "/media/fat/linux/misterstation.conf";
/// The saved `/etc/ntp.conf`.
pub const NTP_COPY: &str = "/media/fat/linux/ntp.conf";
/// Created on the first start after boot (`/run` is a tmpfs).
const STARTED: &str = "/run/misterstation.started";

/// What [`STATE`] holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Saved {
    /// `/MiSTer.version` when the items were last saved or re-applied.
    pub linux_version: Option<String>,
    pub root_hash: Option<String>,
    pub ssh: Option<bool>,
    pub ftp: Option<bool>,
    /// [`NTP_COPY`] is to be applied.
    pub ntp: bool,
    /// Anonymous FTP users may not write (the security page's fix).
    pub deny_anonymous_ftp_write: bool,
}

impl Saved {
    /// Parses `key=value` lines; `#` comments and unknown keys are skipped.
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        let on_off = |v: &str| match v {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        };
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "linux_version" if !value.is_empty() => s.linux_version = Some(value.into()),
                "root_hash" if !value.is_empty() => s.root_hash = Some(value.into()),
                "ssh" => s.ssh = on_off(value),
                "ftp" => s.ftp = on_off(value),
                "ntp" => s.ntp = value == "yes",
                "anonymous_ftp_write" => s.deny_anonymous_ftp_write = value == "deny",
                _ => {}
            }
        }
        s
    }

    /// The file's text.
    pub fn format(&self) -> String {
        let mut out = String::from(
            "# MiSTerStation: system settings a Linux update resets,\n\
             # applied again when MiSTerStation starts after one.\n",
        );
        let on_off = |b: bool| if b { "on" } else { "off" };
        if let Some(v) = &self.linux_version {
            out.push_str(&format!("linux_version={v}\n"));
        }
        if let Some(h) = &self.root_hash {
            out.push_str(&format!("root_hash={h}\n"));
        }
        if let Some(b) = self.ssh {
            out.push_str(&format!("ssh={}\n", on_off(b)));
        }
        if let Some(b) = self.ftp {
            out.push_str(&format!("ftp={}\n", on_off(b)));
        }
        if self.ntp {
            out.push_str("ntp=yes\n");
        }
        if self.deny_anonymous_ftp_write {
            out.push_str("anonymous_ftp_write=deny\n");
        }
        out
    }
}

/// The saved settings; `None` when MiSTerStation never saved any.
pub fn load(roots: &Roots) -> Option<Saved> {
    std::fs::read(roots.map(STATE))
        .ok()
        .map(|d| Saved::parse(&String::from_utf8_lossy(&d)))
}

fn store(roots: &Roots, saved: &Saved) -> io::Result<()> {
    write_atomic(&roots.map(STATE), saved.format().as_bytes(), None)
}

/// Changes the saved settings, stamped with the running Linux version;
/// written only when something changed.
fn update(roots: &Roots, f: impl FnOnce(&mut Saved)) -> io::Result<()> {
    let old = load(roots);
    let mut saved = old.clone().unwrap_or_default();
    f(&mut saved);
    saved.linux_version = linux_version(roots).or(saved.linux_version);
    if old.as_ref() != Some(&saved) {
        store(roots, &saved)?;
    }
    Ok(())
}

/// Saves SSH or FTP on or off at boot (Samba is on the SD card already).
pub fn record_service(roots: &Roots, service: Service, on: bool) -> io::Result<()> {
    update(roots, |s| match service {
        Service::Ssh => s.ssh = Some(on),
        Service::Ftp => s.ftp = Some(on),
        Service::Samba => {}
    })
}

/// Saves root's password hash.
pub fn record_root_hash(roots: &Roots, hash: &str) -> io::Result<()> {
    update(roots, |s| s.root_hash = Some(hash.to_owned()))
}

/// Saves `/etc/ntp.conf`'s new content.
pub fn record_ntp(roots: &Roots, ntp_conf: &[u8]) -> io::Result<()> {
    let copy = roots.map(NTP_COPY);
    if std::fs::read(&copy).ok().as_deref() != Some(ntp_conf) {
        write_atomic(&copy, ntp_conf, None)?;
    }
    update(roots, |s| s.ntp = true)
}

/// Saves that anonymous FTP users may not write.
pub fn record_anonymous_ftp_write_denied(roots: &Roots) -> io::Result<()> {
    update(roots, |s| s.deny_anonymous_ftp_write = true)
}

/// What [`reconcile`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReconcileReport {
    /// The Linux version differs from the saved one.
    pub image_changed: bool,
    /// Items applied again to the system.
    pub reapplied: Vec<&'static str>,
    /// Items changed outside MiSTerStation, now saved as they are.
    pub adopted: Vec<&'static str>,
    pub errors: Vec<String>,
}

/// Compares the saved settings with the system and re-applies them after a
/// Linux update, or adopts manual changes otherwise (see the module
/// documentation). Blocking; the boot task runs it.
pub fn reconcile(host: &Host<'_>) -> ReconcileReport {
    let mut report = ReconcileReport::default();
    let roots = &host.roots;
    let Some(mut saved) = load(roots) else {
        return report;
    };
    let Some(version) = linux_version(roots) else {
        log::warn!("MiSTer: no /MiSTer.version, saved system settings left alone");
        return report;
    };
    report.image_changed = saved.linux_version.as_deref() != Some(version.as_str());
    let reapply = report.image_changed;
    // one read-write window for everything re-applied
    let mut guard: Option<Box<dyn RootGuard + '_>> = None;
    let mut writable = |report: &mut ReconcileReport| -> bool {
        if guard.is_none() {
            match host.root.writable() {
                Ok(g) => guard = Some(g),
                Err(e) => {
                    report.errors.push(format!("root file system: {e}"));
                    return false;
                }
            }
        }
        true
    };

    if let Some(hash) = saved.root_hash.clone() {
        let live = security::root_hash(roots);
        if live.as_deref() != Some(hash.as_str()) {
            if reapply {
                if writable(&mut report) {
                    match security::set_root_hash(host, &hash) {
                        Ok(()) => report.reapplied.push("root password"),
                        Err(e) => report.errors.push(format!("root password: {e}")),
                    }
                }
            } else if let Some(live) = live {
                saved.root_hash = Some(live);
                report.adopted.push("root password");
            }
        }
    }

    // before FTP is started again below, so a new `proftpd` reads it
    if saved.deny_anonymous_ftp_write
        && security::anonymous_ftp(roots) == Some(security::AnonymousFtp::Write)
    {
        if reapply {
            if writable(&mut report) {
                match security::deny_anonymous_ftp_write(host) {
                    Ok(()) => report.reapplied.push("anonymous FTP upload denial"),
                    Err(e) => report.errors.push(format!("anonymous FTP: {e}")),
                }
            }
        } else {
            // allowed again by hand in `proftpd.conf`
            saved.deny_anonymous_ftp_write = false;
            report.adopted.push("anonymous FTP upload denial");
        }
    }

    for (service, name) in [(Service::Ssh, "SSH"), (Service::Ftp, "FTP")] {
        let wanted = match service {
            Service::Ssh => saved.ssh,
            _ => saved.ftp,
        };
        let Some(on) = wanted else {
            continue;
        };
        let live = match services::boot_script(roots, service) {
            BootScript::Enabled => true,
            BootScript::Disabled => false,
            BootScript::Missing => continue,
        };
        if live == on {
            continue;
        }
        if reapply {
            if !writable(&mut report) {
                continue;
            }
            // the image started it (or not) at boot: follow the saved state
            // now too, as ssh_on.sh / ssh_off.sh do
            let result = services::apply_boot_state(host, service, on).and_then(|()| {
                if on {
                    services::start(host, service)
                } else {
                    services::stop(host, service, true)
                }
            });
            match result {
                Ok(()) => report.reapplied.push(name),
                Err(e) => report.errors.push(format!("{name}: {e}")),
            }
        } else {
            match service {
                Service::Ssh => saved.ssh = Some(live),
                _ => saved.ftp = Some(live),
            }
            report.adopted.push(name);
        }
    }

    if saved.ntp {
        let copy = std::fs::read(roots.map(NTP_COPY));
        let live = std::fs::read(roots.map(services::NTP_CONF));
        if let (Ok(copy), Ok(live)) = (copy, live)
            && copy != live
        {
            if reapply {
                if writable(&mut report) {
                    let result = write_atomic(&host.path(services::NTP_CONF), &copy, None)
                        .map_err(services::ServiceError::from)
                        .and_then(|()| services::restart_ntpd(host, false));
                    match result {
                        Ok(()) => report.reapplied.push("NTP servers"),
                        Err(e) => report.errors.push(format!("NTP servers: {e}")),
                    }
                }
            } else {
                match write_atomic(&roots.map(NTP_COPY), &live, None) {
                    Ok(()) => report.adopted.push("NTP servers"),
                    Err(e) => report.errors.push(format!("NTP servers: {e}")),
                }
            }
        }
    }

    if let Some(g) = guard.take()
        && let Err(e) = g.release()
    {
        log::warn!("MiSTer: root file system left read-write: {e}");
    }
    // after a failed re-application, the next boot tries again
    if (reapply && report.errors.is_empty()) || !report.adopted.is_empty() {
        if report.errors.is_empty() {
            saved.linux_version = Some(version);
        }
        if let Err(e) = store(roots, &saved) {
            report.errors.push(format!("{STATE}: {e}"));
        }
    }
    for item in &report.reapplied {
        log::info!("MiSTer: {item} applied again after a Linux update");
    }
    for e in &report.errors {
        log::error!("MiSTer: {e}");
    }
    report
}

/// Whether this is MiSTerStation's first start since boot: creates
/// `/run/misterstation.started` (tmpfs, gone at reboot) and says whether
/// it did.
pub fn first_start_since_boot(roots: &Roots) -> bool {
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(roots.map(STARTED))
    {
        Ok(_) => true,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => false,
        Err(e) => {
            log::warn!("MiSTer: cannot create {STARTED}: {e}");
            false
        }
    }
}

/// What the boot tasks did.
#[derive(Debug, Default)]
pub struct BootReport {
    pub persist: ReconcileReport,
    /// The network shares mounted at boot (`MOUNT_AT_BOOT`); `None` when
    /// not asked. When some were mounted, game lists built before they
    /// were there should be reloaded.
    pub cifs: Option<Result<MountReport, cifs::CifsError>>,
}

impl BootReport {
    /// Whether a network share was mounted (the game lists need a reload).
    pub fn shares_mounted(&self) -> bool {
        matches!(&self.cifs, Some(Ok(r)) if !r.mounted.is_empty())
    }
}

/// The boot tasks: the saved settings, then the network shares. Blocking
/// (the share mount waits for the network).
pub fn boot_tasks(host: &Host<'_>) -> BootReport {
    let persist = reconcile(host);
    let cifs = cifs::mount_at_boot(host);
    if let Some(Err(e)) = &cifs {
        log::error!("MiSTer: network shares not mounted at boot: {e}");
    }
    BootReport { persist, cifs }
}

/// Starts the boot tasks on a [`Job`] the first time MiSTerStation starts
/// after boot (the app calls this once at startup when the system menus
/// are [enabled](super::enabled)); `None` on later starts. The app keeps
/// the job and, when its report says shares were mounted, reloads the game
/// lists.
pub fn start_boot_tasks(waker: Option<Waker>) -> io::Result<Option<Job<BootReport>>> {
    if !first_start_since_boot(&Roots::system()) {
        return Ok(None);
    }
    Job::spawn("boot", waker, || boot_tasks(&Host::system())).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::mister::system::services::tests::Fixture;

    #[test]
    fn state_file_round_trips() {
        let s = Saved {
            linux_version: Some("260912".into()),
            root_hash: Some("$5$abc$def".into()),
            ssh: Some(false),
            ftp: Some(true),
            ntp: true,
            deny_anonymous_ftp_write: true,
        };
        assert_eq!(Saved::parse(&s.format()), s);
        assert_eq!(Saved::parse(&Saved::default().format()), Saved::default());
        assert_eq!(
            Saved::parse("# x\nssh=maybe\nfoo=bar\n ftp = off \nroot_hash=\n"),
            Saved {
                ftp: Some(false),
                ..Saved::default()
            }
        );
    }

    #[test]
    fn nothing_saved_nothing_done() {
        let f = Fixture::new();
        assert_eq!(reconcile(&f.host()), ReconcileReport::default());
        assert!(!f.roots.map(STATE).exists());
        assert_eq!(f.remounts(), 0);
    }

    #[test]
    fn records_are_stamped_with_the_linux_version() {
        let f = Fixture::new();
        record_service(&f.roots, Service::Ssh, false).unwrap();
        record_ntp(&f.roots, b"server a iburst\n").unwrap();
        let s = load(&f.roots).unwrap();
        assert_eq!(s.linux_version.as_deref(), Some("260912"));
        assert_eq!(s.ssh, Some(false));
        assert!(s.ntp);
        assert_eq!(f.read(NTP_COPY), "server a iburst\n");
        // same values: no write
        let before = std::fs::metadata(f.roots.map(STATE))
            .unwrap()
            .modified()
            .unwrap();
        record_service(&f.roots, Service::Ssh, false).unwrap();
        record_service(&f.roots, Service::Samba, true).unwrap();
        let after = std::fs::metadata(f.roots.map(STATE))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(before, after);
    }

    /// MiSTerStation changed everything, then a Linux update reset `/etc`.
    fn changed_then_updated(f: &Fixture) {
        let h = f.host();
        security::set_root_password(&h, "s3cret").unwrap();
        services::set(&h, Service::Ssh, false, true).unwrap();
        services::set_enabled_at_boot(&h, Service::Ftp, false, false).unwrap();
        services::set_ntp_servers(&h, &["time.lan".into()]).unwrap();
        security::disable_anonymous_ftp_write(&h).unwrap();
        // the update: a new image with its defaults, sshd started at boot
        std::fs::write(f.roots.map("/MiSTer.version"), "261001").unwrap();
        let fixtures = std::path::Path::new(services::tests::FIXTURES);
        for file in ["shadow", "ntp.conf", "proftpd.conf"] {
            std::fs::copy(
                fixtures.join("etc").join(file),
                f.roots.map("/etc").join(file),
            )
            .unwrap();
        }
        for name in ["S50sshd", "S50proftpd"] {
            std::fs::rename(
                f.roots.map("/etc/init.d").join(format!("_{name}")),
                f.roots.map("/etc/init.d").join(name),
            )
            .unwrap();
        }
        f.exec.add_process("sshd", 1);
        f.exec.runs.lock().unwrap().clear();
    }

    #[test]
    fn a_linux_update_is_undone() {
        let f = Fixture::new();
        changed_then_updated(&f);
        assert_eq!(
            security::root_password_check(&f.roots),
            security::PasswordCheck::Default
        );
        let remounts = f.remounts();
        let r = reconcile(&f.host());
        assert!(r.image_changed);
        assert_eq!(
            r.reapplied,
            [
                "root password",
                "anonymous FTP upload denial",
                "SSH",
                "FTP",
                "NTP servers"
            ]
        );
        assert!(r.errors.is_empty() && r.adopted.is_empty());
        // one read-write window for all of it
        assert_eq!(f.remounts(), remounts + 2);
        assert_eq!(
            security::root_password_check(&f.roots),
            security::PasswordCheck::Changed
        );
        assert_eq!(
            security::verify("s3cret", &security::root_hash(&f.roots).unwrap()),
            Some(true)
        );
        assert_eq!(
            services::boot_script(&f.roots, Service::Ssh),
            BootScript::Disabled
        );
        assert!(!services::state(&f.roots, Service::Ssh).running());
        assert_eq!(
            services::boot_script(&f.roots, Service::Ftp),
            BootScript::Disabled
        );
        assert_eq!(services::ntp_servers(&f.roots).unwrap(), ["time.lan"]);
        assert_eq!(
            security::anonymous_ftp(&f.roots),
            Some(security::AnonymousFtp::ReadOnly)
        );
        assert_eq!(
            load(&f.roots).unwrap().linux_version.as_deref(),
            Some("261001")
        );
        // the next boot has nothing to do
        let r = reconcile(&f.host());
        assert_eq!(r, ReconcileReport::default());
    }

    #[test]
    fn manual_changes_are_adopted() {
        let f = Fixture::new();
        let h = f.host();
        security::set_root_password(&h, "s3cret").unwrap();
        services::set_enabled_at_boot(&h, Service::Ftp, false, false).unwrap();
        security::disable_anonymous_ftp_write(&h).unwrap();
        // by hand: `passwd`, `ftp_on.sh` and `proftpd.conf` put back
        let hash = security::hash_password("other").unwrap();
        security::set_root_hash(&h, &hash).unwrap();
        services::apply_boot_state(&h, Service::Ftp, true).unwrap();
        std::fs::copy(
            std::path::Path::new(services::tests::FIXTURES).join("etc/proftpd.conf"),
            f.roots.map("/etc/proftpd.conf"),
        )
        .unwrap();
        let remounts = f.remounts();
        let r = reconcile(&h);
        assert!(!r.image_changed);
        assert_eq!(
            r.adopted,
            ["root password", "anonymous FTP upload denial", "FTP"]
        );
        assert!(r.reapplied.is_empty());
        assert_eq!(f.remounts(), remounts);
        let s = load(&f.roots).unwrap();
        assert_eq!(s.root_hash, Some(hash));
        assert_eq!(s.ftp, Some(true));
        assert!(!s.deny_anonymous_ftp_write);
        assert_eq!(
            security::anonymous_ftp(&f.roots),
            Some(security::AnonymousFtp::Write)
        );
    }

    #[test]
    fn a_failed_reapplication_is_tried_again() {
        let f = Fixture::new();
        changed_then_updated(&f);
        // a shadow file that cannot be edited: an error, the rest is done
        std::fs::write(f.roots.map("/etc/shadow"), "garbage\n").unwrap();
        let r = reconcile(&f.host());
        assert_eq!(r.errors.len(), 1);
        assert_eq!(
            r.reapplied,
            ["anonymous FTP upload denial", "SSH", "FTP", "NTP servers"]
        );
        assert_eq!(
            load(&f.roots).unwrap().linux_version.as_deref(),
            Some("260912")
        );
    }

    #[test]
    fn first_start_marker() {
        let f = Fixture::new();
        assert!(first_start_since_boot(&f.roots));
        assert!(!first_start_since_boot(&f.roots));
        std::fs::remove_dir_all(f.roots.map("/run")).unwrap();
        assert!(!first_start_since_boot(&f.roots));
    }

    #[test]
    fn boot_tasks_mount_the_shares() {
        let f = Fixture::new();
        std::fs::write(f.roots.proc_dir.join("filesystems"), "nodev\tcifs\n").unwrap();
        std::fs::write(
            f.roots.map(cifs::INI),
            "SERVER=192.168.1.20\nMOUNT_AT_BOOT=true\n",
        )
        .unwrap();
        let r = boot_tasks(&f.host());
        assert!(r.shares_mounted());
        assert_eq!(r.persist, ReconcileReport::default());
        // without MOUNT_AT_BOOT
        std::fs::write(f.roots.map(cifs::INI), "SERVER=192.168.1.20\n").unwrap();
        let r = boot_tasks(&f.host());
        assert!(r.cifs.is_none() && !r.shares_mounted());
    }
}
