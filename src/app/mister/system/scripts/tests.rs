use std::cell::Cell;
use std::collections::VecDeque;
use std::os::unix::fs::symlink;

use super::*;

fn labels(entries: &[Entry]) -> Vec<(String, bool)> {
    entries
        .iter()
        .map(|e| (e.label.clone(), e.folder))
        .collect()
}

fn entry(label: &str, folder: bool) -> Entry {
    Entry {
        path: PathBuf::from(label),
        label: label.to_owned(),
        folder,
    }
}

#[test]
fn a_folder_is_listed_as_main_lists_its_scripts() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    for f in [
        "update_all.sh",
        "Wifi.SH",
        "notes.txt",
        ".hidden.sh",
        "misterstation.sh",
        "menu_20241010.sh",
        "archive.zip",
        "x.sh.bak",
        "noext",
        "sh",
        "two.words.sh",
    ] {
        fs::write(d.join(f), "").unwrap();
    }
    for dir in ["mrext", ".config", "System Volume Information", "Alpha"] {
        fs::create_dir(d.join(dir)).unwrap();
    }
    symlink(d.join("mrext"), d.join("linked_dir")).unwrap();
    symlink(d.join("update_all.sh"), d.join("linked.sh")).unwrap();
    symlink(d.join("missing"), d.join("broken.sh")).unwrap();

    let top = list(d, true).unwrap();
    assert_eq!(
        labels(&top),
        [
            ("Alpha".to_owned(), true),
            ("linked_dir".to_owned(), true),
            ("mrext".to_owned(), true),
            ("linked".to_owned(), false),
            ("two.words".to_owned(), false),
            ("update_all".to_owned(), false),
            ("Wifi".to_owned(), false),
        ]
    );
    assert_eq!(top[6].path, d.join("Wifi.SH"));
    // below the top folder, MiSTerStation's launcher is a script like any
    let below = list(d, false).unwrap();
    assert!(below.iter().any(|e| e.label == "misterstation"));
    assert!(list(&d.join("missing"), true).is_err());
}

#[test]
fn main_s_order_compares_labels_as_dirent_comp() {
    let mut v = [
        entry("b", false),
        entry("Zed", true),
        entry("A", false),
        entry("ab", false),
        entry("abc.def", false),
        entry("alpha", true),
    ];
    v.sort_by(main_order);
    let order: Vec<&str> = v.iter().map(|e| e.label.as_str()).collect();
    // folders first; "abc.def" counts as "abc" (Main quirk), shorter first
    assert_eq!(order, ["alpha", "Zed", "A", "ab", "abc.def", "b"]);
    assert_eq!(
        main_order(&entry("ABC", false), &entry("abc", false)),
        Ordering::Equal
    );
    assert_eq!(
        main_order(&entry("x.yz1", false), &entry("x", false)),
        Ordering::Equal
    );
}

#[test]
fn only_the_sh_extension_makes_a_script() {
    assert!(is_script(b"a.sh"));
    assert!(is_script(b"A.Sh"));
    assert!(is_script(b".sh"));
    assert!(!is_script(b"a.shx"));
    assert!(!is_script(b"a.s"));
    assert!(!is_script(b"sh"));
    assert!(!is_script(b"a.sh.txt"));
    assert!(!is_script(b"MENU_2023.sh"));
}

fn roots() -> (tempfile::TempDir, Roots) {
    let t = tempfile::tempdir().unwrap();
    let roots = Roots::under(t.path());
    fs::create_dir_all(&roots.media_fat).unwrap();
    (t, roots)
}

const CARD: &[u8; 33] = b"0123456789abcdef0123456789abcdef\n";

#[test]
fn main_s_warning_is_due_until_the_card_is_remembered() {
    let (_t, roots) = roots();
    // no CID: asked every time, "don't ask again" not offered
    assert_eq!(warning(&roots), Warning::Ask { cid: None });
    let cid_path = roots.sys.join(CID);
    fs::create_dir_all(cid_path.parent().unwrap()).unwrap();
    fs::write(&cid_path, &CARD[..31]).unwrap();
    assert_eq!(warning(&roots), Warning::Ask { cid: None });
    fs::write(&cid_path, CARD).unwrap();
    let cid: [u8; CID_LEN] = CARD[..CID_LEN].try_into().unwrap();
    assert_eq!(card_cid(&roots), Some(cid));
    assert_eq!(warning(&roots), Warning::Ask { cid: Some(cid) });

    // another card's confirmation
    let confirm = roots.media_fat.join(CONFIRM_FILE);
    fs::create_dir_all(confirm.parent().unwrap()).unwrap();
    fs::write(&confirm, b"ffffffffffffffffffffffffffffffff").unwrap();
    assert_eq!(warning(&roots), Warning::Ask { cid: Some(cid) });
    fs::remove_dir_all(confirm.parent().unwrap()).unwrap();

    // written as Main writes it (32 bytes, `config` created)
    remember(&roots, &cid).unwrap();
    assert_eq!(fs::read(&confirm).unwrap(), &CARD[..CID_LEN]);
    assert_eq!(warning(&roots), Warning::Confirmed);
    // Main compares 32 bytes: anything after them does not count
    fs::write(&confirm, CARD).unwrap();
    assert_eq!(warning(&roots), Warning::Confirmed);
}

#[test]
fn a_short_confirmation_compares_with_zeros_as_main_s() {
    let (_t, roots) = roots();
    let cid_path = roots.sys.join(CID);
    fs::create_dir_all(cid_path.parent().unwrap()).unwrap();
    let mut card = [0u8; CID_LEN];
    card[..4].copy_from_slice(b"abcd");
    fs::write(&cid_path, card).unwrap();
    let confirm = roots.media_fat.join(CONFIRM_FILE);
    fs::create_dir_all(confirm.parent().unwrap()).unwrap();
    fs::write(&confirm, b"abcd").unwrap();
    assert_eq!(warning(&roots), Warning::Confirmed);
}

#[test]
fn the_scripts_folder_is_on_main_s_storage() {
    let (_t, roots) = roots();
    assert_eq!(scripts_dir(&roots), roots.media_fat.join("Scripts"));
}

#[test]
fn the_wrapper_is_main_s_with_quoted_paths() {
    let text =
        String::from_utf8(wrapper(Path::new("/media/fat/Scripts/update_all.sh"), true)).unwrap();
    assert_eq!(
        text,
        "#!/bin/bash\n\
         export LC_ALL=en_US.UTF-8\n\
         export HOME=/root\n\
         export LAUNCH_ORIGIN_ID=misterstation\n\
         trap : INT\n\
         cd -- '/media/fat/Scripts'\n\
         '/media/fat/Scripts/update_all.sh'\n\
         status=$?\n\
         [ \"$status\" -ne 0 ] && echo \"Script exited with status $status\"\n\
         echo \"Press any key to continue\"\n\
         read -r -s -n 1\n"
    );
    let text = String::from_utf8(wrapper(Path::new("/m/It's here/a b.sh"), false)).unwrap();
    assert!(text.contains("cd -- '/m/It'\\''s here'\n/bin/bash '/m/It'\\''s here/a b.sh'\n"));
}

#[test]
fn agetty_starts_in_a_session_of_its_own() {
    let w = Path::new("/tmp/misterstation/script");
    let (program, args) = command_line(w, true);
    assert_eq!(program, "/usr/bin/setsid");
    assert_eq!(args[0], "/sbin/agetty");
    assert_eq!(args[1..], agetty_args(w)[..]);
    let (program, args) = command_line(w, false);
    assert_eq!(program, "/sbin/agetty");
    assert_eq!(args, agetty_args(w));
}

#[test]
fn agetty_starts_as_from_main_s_menu() {
    let args = agetty_args(Path::new("/tmp/misterstation/script"));
    let args: Vec<&str> = args.iter().map(|a| a.to_str().unwrap()).collect();
    assert_eq!(
        args,
        [
            "-a",
            "root",
            "-l",
            "/tmp/misterstation/script",
            "--nohostname",
            "-L",
            "tty2",
            "linux"
        ]
    );
}

/// The wrapper run by Bash (stdin at its end: the key read returns at
/// once): the script runs in its folder with the environment, a failure
/// is reported, the prompt shows.
#[test]
fn the_wrapper_runs_the_script_in_its_folder() {
    if !Path::new("/bin/bash").exists() {
        eprintln!("SKIPPED the_wrapper_runs_the_script_in_its_folder: no /bin/bash");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("my scripts");
    fs::create_dir(&dir).unwrap();
    let script = dir.join("it's.sh");
    // not executable: run with Bash
    fs::write(
        &script,
        "echo \"in $(basename \"$PWD\") as $LAUNCH_ORIGIN_ID, $LC_ALL, $HOME\"\nexit 3\n",
    )
    .unwrap();
    let w = t.path().join("wrapper");
    fs::write(&w, wrapper(&script, false)).unwrap();
    let out = Command::new("/bin/bash")
        .arg(&w)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "in my scripts as misterstation, en_US.UTF-8, /root\n\
         Script exited with status 3\n\
         Press any key to continue\n"
    );
}

#[test]
fn the_machine_ends_with_the_script() {
    let t0 = Instant::now();
    let mut m = Machine::default();
    assert_eq!(m.timeout(t0), None);
    assert_eq!(m.on(Event::Other, t0), None);
    assert_eq!(m.on(Event::CoreName("MENU".into()), t0), None);
    assert_eq!(m.on(Event::ChildExited, t0), Some(Act::Finish(End::Ended)));
}

#[test]
fn the_machine_brings_tty2_back_after_main_s_f9() {
    let t0 = Instant::now();
    let mut m = Machine::default();
    assert_eq!(m.on(Event::Vt(Some(1)), t0), None);
    assert_eq!(m.timeout(t0), Some(SETTLE));
    // a second switch does not move the deadline
    assert_eq!(m.on(Event::Vt(Some(3)), t0 + SETTLE / 2), None);
    assert_eq!(m.timeout(t0 + SETTLE / 2), Some(SETTLE / 2));
    assert_eq!(m.on(Event::Timeout, t0 + SETTLE / 2), None);
    assert_eq!(m.on(Event::Timeout, t0 + SETTLE), Some(Act::ShowScript));
    assert_eq!(m.timeout(t0 + SETTLE), None);
    // back on tty2 by itself: nothing to do
    m.on(Event::Vt(Some(1)), t0);
    m.on(Event::Vt(Some(2)), t0);
    assert_eq!(m.timeout(t0), None);
    assert_eq!(m.on(Event::Timeout, t0 + SETTLE), None);
}

#[test]
fn the_machine_waits_for_the_menu_after_a_core() {
    let t0 = Instant::now();
    // the script loads a core and ends
    let mut m = Machine::default();
    m.on(Event::Vt(Some(1)), t0);
    assert_eq!(m.on(Event::CoreName("SNES".into()), t0), None);
    assert_eq!(m.timeout(t0), None);
    assert_eq!(m.on(Event::Vt(Some(1)), t0), None);
    assert_eq!(m.timeout(t0), None);
    assert_eq!(m.on(Event::ChildExited, t0), None);
    assert_eq!(m.on(Event::CoreName("NES".into()), t0), None);
    assert_eq!(
        m.on(Event::CoreName("MENU".into()), t0),
        Some(Act::Finish(End::Ended))
    );
    // the script still runs when the menu is back
    let mut m = Machine::default();
    m.on(Event::CoreName("SNES".into()), t0);
    assert_eq!(
        m.on(Event::CoreName("MENU".into()), t0),
        Some(Act::Finish(End::Abandoned))
    );
    // a quit request ends any wait
    let mut m = Machine::default();
    m.on(Event::CoreName("SNES".into()), t0);
    assert_eq!(m.on(Event::Signal, t0), Some(Act::Finish(End::Quit)));
}

/// [`SessionOps`] playing a list of events, the clock advanced by each
/// timeout.
struct FakeOps<'a> {
    vt: u32,
    events: VecDeque<Event>,
    calls: Vec<String>,
    spawn_fails: bool,
    clock: &'a Cell<Instant>,
}

impl<'a> FakeOps<'a> {
    fn new(clock: &'a Cell<Instant>, events: Vec<Event>) -> Self {
        Self {
            vt: 1,
            events: events.into(),
            calls: Vec::new(),
            spawn_fails: false,
            clock,
        }
    }
}

impl SessionOps for FakeOps<'_> {
    fn active(&mut self) -> Option<u32> {
        Some(self.vt)
    }

    fn activate(&mut self, vt: u32) -> io::Result<()> {
        self.calls.push(format!("activate {vt}"));
        Ok(())
    }

    fn spawn(&mut self) -> io::Result<()> {
        self.calls.push("spawn".to_owned());
        if self.spawn_fails {
            Err(io::Error::from_raw_os_error(libc::ENOENT))
        } else {
            Ok(())
        }
    }

    fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Event> {
        let event = self
            .events
            .pop_front()
            .expect("the session waited after the last event");
        match &event {
            Event::Vt(Some(vt)) => self.vt = *vt,
            Event::Timeout => {
                let t = timeout.expect("a timeout without a limit");
                self.clock.set(self.clock.get() + t);
            }
            _ => {}
        }
        self.calls.push(format!("wait {timeout:?} -> {event:?}"));
        Ok(event)
    }
}

fn run_fake(ops: &mut FakeOps<'_>, quit: bool) -> End {
    let clock = ops.clock;
    session(ops, &|| quit, &|| clock.get())
}

#[test]
fn a_session_shows_tty2_runs_the_script_and_comes_back() {
    let clock = Cell::new(Instant::now());
    let mut ops = FakeOps::new(
        &clock,
        vec![
            Event::Vt(Some(2)),
            Event::Other,
            Event::Signal,
            Event::ChildExited,
            Event::Vt(Some(1)),
        ],
    );
    assert_eq!(run_fake(&mut ops, false), End::Ended);
    assert_eq!(
        ops.calls,
        [
            "activate 2",
            "wait Some(2s) -> Vt(Some(2))",
            "spawn",
            "wait None -> Other",
            "wait None -> Signal",
            "wait None -> ChildExited",
            "activate 1",
            "wait Some(2s) -> Vt(Some(1))",
        ]
    );
}

#[test]
fn a_session_takes_tty2_back_and_follows_a_core() {
    let clock = Cell::new(Instant::now());
    let mut ops = FakeOps::new(
        &clock,
        vec![
            Event::Vt(Some(2)),
            // Main's F9
            Event::Vt(Some(1)),
            Event::Timeout,
            Event::Vt(Some(2)),
            // the script loads a core and ends; the menu comes back
            Event::CoreName("SNES".into()),
            Event::ChildExited,
            Event::CoreName("MENU".into()),
            Event::Vt(Some(1)),
        ],
    );
    assert_eq!(run_fake(&mut ops, false), End::Ended);
    assert_eq!(
        ops.calls,
        [
            "activate 2",
            "wait Some(2s) -> Vt(Some(2))",
            "spawn",
            "wait None -> Vt(Some(1))",
            "wait Some(300ms) -> Timeout",
            "activate 2",
            "wait None -> Vt(Some(2))",
            "wait None -> CoreName(\"SNES\")",
            "wait None -> ChildExited",
            "wait None -> CoreName(\"MENU\")",
            // still on tty2 as far as the fake knows
            "activate 1",
            "wait Some(2s) -> Vt(Some(1))",
        ]
    );
}

#[test]
fn a_session_that_cannot_show_tty2_runs_nothing() {
    let clock = Cell::new(Instant::now());
    let mut ops = FakeOps::new(&clock, vec![Event::Other, Event::Timeout]);
    assert_eq!(run_fake(&mut ops, false), End::NotShown);
    assert!(!ops.calls.iter().any(|c| c == "spawn"));
    // still on tty1: nothing to bring back
    assert_eq!(ops.calls.last().unwrap(), "wait Some(2s) -> Timeout");
}

#[test]
fn a_script_that_cannot_start_gives_tty1_back() {
    let clock = Cell::new(Instant::now());
    let mut ops = FakeOps::new(&clock, vec![Event::Vt(Some(2)), Event::Vt(Some(1))]);
    ops.spawn_fails = true;
    assert!(matches!(run_fake(&mut ops, false), End::Failed(_)));
    assert_eq!(
        &ops.calls[2..],
        ["spawn", "activate 1", "wait Some(2s) -> Vt(Some(1))"]
    );
}

#[test]
fn a_quit_request_ends_the_session() {
    let clock = Cell::new(Instant::now());
    let mut ops = FakeOps::new(
        &clock,
        vec![Event::Vt(Some(2)), Event::Signal, Event::Vt(Some(1))],
    );
    assert_eq!(run_fake(&mut ops, true), End::Quit);
    assert_eq!(ops.calls.last().unwrap(), "wait Some(2s) -> Vt(Some(1))");
}

/// The run lock is shared with the updater: a script does not start while
/// an update of ours runs, and no update starts while a script runs.
#[test]
fn scripts_and_updates_share_the_run_lock() {
    use super::super::update::{Setup, UpdateError, acquire_lock, lock_file};
    let t = tempfile::tempdir().unwrap();
    let setup = Setup::for_roots(Roots::under(t.path()));
    fs::create_dir_all(&setup.roots.proc_dir).unwrap();
    let update = acquire_lock(&setup).unwrap();
    assert!(matches!(lock_file(&setup), Err(UpdateError::Busy(_))));
    drop(update);
    let script = lock_file(&setup).unwrap();
    assert!(matches!(acquire_lock(&setup), Err(UpdateError::Busy(_))));
    drop(script);
    drop(acquire_lock(&setup).unwrap());
}

#[test]
fn the_wrapper_is_written_for_root_alone() {
    let t = tempfile::tempdir().unwrap();
    let script = t.path().join("a.sh");
    fs::write(&script, "").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let w = t.path().join("dir/script");
    write_wrapper(&w, &script).unwrap();
    assert_eq!(
        fs::metadata(&w).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(
        !String::from_utf8(fs::read(&w).unwrap())
            .unwrap()
            .contains("/bin/bash '")
    );
    // written again over the last one
    fs::set_permissions(&script, fs::Permissions::from_mode(0o644)).unwrap();
    write_wrapper(&w, &script).unwrap();
    assert!(
        String::from_utf8(fs::read(&w).unwrap())
            .unwrap()
            .contains("/bin/bash '")
    );
}
