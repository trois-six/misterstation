//! The automatic load against fakes: Main's command FIFO read by a
//! thread playing Main, `CORENAME` in a temporary folder, and a sparse
//! file standing in for `/dev/mem` with the core's status block.

use super::*;
use crate::app::mister::compositor::{self, abi};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// The FPGA as the probe sees it: the status block in a file standing in
/// for `/dev/mem`, its frame counter moving while a core of ours runs.
struct Fpga {
    mem: tempfile::NamedTempFile,
    running: AtomicBool,
    frame: AtomicU32,
}

impl Fpga {
    fn new() -> Arc<Self> {
        let mem = tempfile::NamedTempFile::new().unwrap();
        mem.as_file()
            .set_len(u64::from(abi::DESC_ADDR) + 4096)
            .unwrap();
        Arc::new(Self {
            mem,
            running: AtomicBool::new(false),
            frame: AtomicU32::new(100),
        })
    }

    fn put(&self, words: &[u32]) {
        let mut f = self.mem.reopen().unwrap();
        f.seek(SeekFrom::Start(u64::from(abi::STAT_ADDR))).unwrap();
        for w in words {
            f.write_all(&w.to_le_bytes()).unwrap();
        }
    }

    /// A core of ABI `version` starts: its status block, a moving counter.
    fn start(&self, version: u32) {
        let frame = self.frame.load(Ordering::SeqCst);
        self.put(&[abi::STAT_MAGIC, version, frame]);
        self.running.store(true, Ordering::SeqCst);
    }

    /// The official menu replaced it: the block stays, the counter stops.
    fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }

    /// [`compositor::probe`] as `FbOwner::acquire` runs it.
    fn probe(&self) -> bool {
        compositor::probe_at(self.mem.path(), |_| {
            if self.running.load(Ordering::SeqCst) {
                let frame = self.frame.fetch_add(1, Ordering::SeqCst) + 1;
                let mut f = self.mem.reopen().unwrap();
                f.seek(SeekFrom::Start(u64::from(abi::STAT_ADDR) + 8))
                    .unwrap();
                f.write_all(&frame.to_le_bytes()).unwrap();
            }
        })
        .is_some()
    }
}

/// What the fake Main does with a `load_core` line.
type OnLoad = Box<dyn Fn(&str) + Send>;

struct Setup {
    dir: tempfile::TempDir,
    core: PathBuf,
    corename: PathBuf,
    writer: CommandWriter,
    fpga: Arc<Fpga>,
    /// The commands Main read.
    seen: Arc<Mutex<Vec<String>>>,
    /// A reader that never reads: a command sent while the fake Main does
    /// not run stays in the FIFO.
    idle: Option<std::os::fd::OwnedFd>,
    main: Option<thread::JoinHandle<()>>,
}

impl Setup {
    /// MiSTerStation on a MiSTer, the official menu running, the core's
    /// file installed.
    fn new() -> Self {
        Self::with_reader(true)
    }

    /// [`Self::new`]; `idle`: with the idle reader (without it, nothing
    /// reads the FIFO until [`Self::main`]).
    fn with_reader(idle: bool) -> Self {
        super::super::framebuffer::set_test_is_mister(Some(true));
        // whatever other tests left in the process-wide flag
        launcher::force_reboot_pending_for_tests(Some(false));
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("MiSTer_cmd");
        rustix::fs::mkfifoat(
            rustix::fs::CWD,
            &fifo,
            rustix::fs::Mode::from_raw_mode(0o666),
        )
        .unwrap();
        let corename = dir.path().join("CORENAME");
        crate::test_support::write_by_child(&corename, "MENU", 0o644);
        let core = dir.path().join(FILE_NAME);
        fs::write(&core, b"bitstream").unwrap();
        let idle = idle.then(|| {
            crate::app::mister::sys::open(&fifo, libc::O_RDONLY | libc::O_NONBLOCK).unwrap()
        });
        Self {
            idle,
            core,
            corename,
            writer: CommandWriter::new(fifo),
            fpga: Fpga::new(),
            seen: Arc::default(),
            main: None,
            dir,
        }
    }

    fn menu_core(&self) -> MenuCore {
        let mut m = MenuCore::new(Some(self.core.clone()), self.corename.clone());
        // each test's Main restarts: the step ends at its write
        m.restart_timeout = crate::test_support::WAIT;
        m
    }

    /// Main reading `count` commands, `on_load` acting on each.
    fn main(&mut self, count: usize, on_load: OnLoad) {
        let mut fifo = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(self.writer.path())
            .unwrap();
        let seen = self.seen.clone();
        self.main = Some(thread::spawn(move || {
            for _ in 0..count {
                let mut buf = [0u8; 1024];
                let n = fifo.read(&mut buf).unwrap();
                let line = String::from_utf8_lossy(&buf[..n]).into_owned();
                seen.lock().unwrap().push(line.clone());
                on_load(line.trim_end());
            }
        }));
    }

    /// Main restarting with `name` in `CORENAME` (as `user_io_init`).
    fn restart(corename: &Path, name: &str) {
        thread::sleep(Duration::from_millis(20));
        crate::test_support::write_by_child(corename, name, 0o644);
    }

    /// Main loading our core: it comes up with ABI `version`.
    fn main_loads_our_core(&mut self, version: u32) {
        let (fpga, corename) = (self.fpga.clone(), self.corename.clone());
        self.main(
            1,
            Box::new(move |_| {
                fpga.start(version);
                Self::restart(&corename, "MENU");
            }),
        );
    }

    fn join(&mut self) -> Vec<String> {
        if let Some(main) = self.main.take() {
            main.join().unwrap();
        }
        std::mem::take(&mut *self.seen.lock().unwrap())
    }

    fn load_line(&self) -> String {
        format!("load_core {}\n", self.core.display())
    }

    /// Nothing waiting in the FIFO: no command sent since Main's last read.
    fn nothing_sent(&self) -> bool {
        crate::core::sys::ioctl::fionread(self.idle.as_ref().unwrap()).unwrap() == 0
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        super::super::framebuffer::set_test_is_mister(None);
        launcher::force_reboot_pending_for_tests(None);
    }
}

/// `FbOwner::acquire`'s loop: probe, then the load decision, until the
/// screen is kept; how many times the screen was taken, and the core.
fn acquire(m: &mut MenuCore, s: &Setup) -> (u32, bool) {
    acquire_crt(m, s, false)
}

/// [`acquire`], `crt`: Main's console on the analog output.
fn acquire_crt(m: &mut MenuCore, s: &Setup, crt: bool) -> (u32, bool) {
    let mut takes = 0;
    loop {
        takes += 1;
        assert!(takes <= 3, "no load loop");
        let detected = s.fpga.probe();
        if m.after_probe(detected, crt, &s.writer) == Next::Continue {
            return (takes, detected);
        }
    }
}

#[test]
fn the_file_lives_next_to_the_binary() {
    let _lock = crate::core::test_lock::lock();
    let path = install_path();
    assert_eq!(path.file_name().unwrap(), FILE_NAME);
    assert_eq!(
        path.parent().unwrap(),
        Path::new(&crate::core::utils::file_system_util::get_exe_path())
    );
    assert_ne!(FILE_NAME, "menu.rbf");
}

#[test]
fn loaded_at_startup_and_after_each_game() {
    let _lock = crate::core::test_lock::lock();
    let mut s = Setup::new();
    let mut m = s.menu_core();

    // startup on the official menu: loaded, the screen taken again, found
    s.main_loads_our_core(abi::VERSION);
    assert_eq!(acquire(&mut m, &s), (2, true));
    assert_eq!(s.join(), [s.load_line()]);

    // F9 from Main's menu with the core running: nothing loaded
    assert_eq!(acquire(&mut m, &s), (1, true));
    assert!(s.nothing_sent());

    // the return from a game: Main loaded the official menu.rbf, which
    // leaves the status block with a stopped counter
    s.fpga.stop();
    s.main_loads_our_core(abi::VERSION);
    assert_eq!(acquire(&mut m, &s), (2, true));
    assert_eq!(s.join(), [s.load_line()]);
}

/// A release installed over the running core: the next MiSTerStation loads
/// the new file, and leaves alone a core it did not load.
#[test]
fn a_new_version_replaces_the_core_that_runs() {
    let _lock = crate::core::test_lock::lock();
    let mut s = Setup::new();
    s.main_loads_our_core(abi::VERSION);
    assert_eq!(acquire(&mut s.menu_core(), &s), (2, true));
    s.join();

    // started again, the same file
    assert_eq!(acquire(&mut s.menu_core(), &s), (1, true));
    assert!(s.nothing_sent());

    // another file: loaded by the next process only, once
    fs::write(&s.core, b"a newer bitstream").unwrap();
    s.main_loads_our_core(abi::VERSION);
    let mut m = s.menu_core();
    assert_eq!(acquire(&mut m, &s), (2, true));
    assert_eq!(s.join(), [s.load_line()]);
    assert_eq!(acquire(&mut m, &s), (1, true));
    assert_eq!(acquire(&mut s.menu_core(), &s), (1, true));
    assert!(s.nothing_sent());

    // no record: a core loaded by hand stays
    fs::write(&s.core, b"yet another bitstream").unwrap();
    fs::remove_file(s.corename.with_file_name(LOADED_NAME)).unwrap();
    assert_eq!(acquire(&mut s.menu_core(), &s), (1, true));
    assert!(s.nothing_sent());
}

#[test]
fn not_loaded_without_reason() {
    let _lock = crate::core::test_lock::lock();
    let s = Setup::new();

    // the core already runs (started by hand, or installed as menu.rbf)
    s.fpga.start(abi::VERSION);
    let mut m = s.menu_core();
    assert_eq!(acquire(&mut m, &s), (1, true));
    s.fpga.stop();

    // no file
    let mut m = MenuCore::new(Some(s.dir.path().join("absent.rbf")), s.corename.clone());
    assert_eq!(acquire(&mut m, &s), (1, false));
    // a folder of that name
    let mut m = MenuCore::new(Some(s.dir.path().to_path_buf()), s.corename.clone());
    assert_eq!(acquire(&mut m, &s), (1, false));
    // no path given
    let mut m = MenuCore::new(None, s.corename.clone());
    assert_eq!(acquire(&mut m, &s), (1, false));

    // a system update waits for the restart: Main would cold-reset
    launcher::force_reboot_pending_for_tests(Some(true));
    let mut m = s.menu_core();
    assert_eq!(acquire(&mut m, &s), (1, false));
    launcher::force_reboot_pending_for_tests(Some(false));

    // not a MiSTer
    super::super::framebuffer::set_test_is_mister(Some(false));
    let mut m = s.menu_core();
    assert_eq!(acquire(&mut m, &s), (1, false));

    assert!(s.nothing_sent());
}

#[test]
fn a_core_of_another_abi_is_not_loaded_again() {
    let _lock = crate::core::test_lock::lock();
    let mut s = Setup::new();
    let mut m = s.menu_core();

    // it loads, but its status block has another major version: the
    // software path on the menu core that runs
    s.main_loads_our_core(0x0003_0000);
    assert_eq!(acquire(&mut m, &s), (2, false));
    assert_eq!(s.join(), [s.load_line()]);

    // after a game: the official menu, not loaded again
    s.fpga.stop();
    assert_eq!(acquire(&mut m, &s), (1, false));
    assert!(s.nothing_sent());

    // the file replaced: one new attempt
    fs::write(&s.core, b"a newer bitstream").unwrap();
    s.main_loads_our_core(abi::VERSION);
    assert_eq!(acquire(&mut m, &s), (2, true));
    assert_eq!(s.join(), [s.load_line()]);
}

#[test]
fn a_load_main_never_finishes_is_not_retried() {
    let _lock = crate::core::test_lock::lock();
    let mut s = Setup::new();
    let mut m = s.menu_core();
    m.restart_timeout = Duration::from_millis(100);

    // Main reads the command and does not restart (file unreadable for
    // it: "Not Found" on its OSD)
    s.main(1, Box::new(|_| {}));
    assert_eq!(acquire(&mut m, &s), (2, false));
    assert_eq!(s.join(), [s.load_line()]);

    assert_eq!(acquire(&mut m, &s), (1, false));
    assert!(s.nothing_sent());
}

#[test]
fn another_core_in_the_file_gives_the_official_menu_back() {
    let _lock = crate::core::test_lock::lock();
    let mut s = Setup::new();
    let mut m = s.menu_core();

    let corename = s.corename.clone();
    s.main(
        2,
        Box::new(move |line| {
            if line == "load_core menu.rbf" {
                Setup::restart(&corename, "MENU");
            } else {
                // a console core, which writes CORENAME twice
                Setup::restart(&corename, "SNES");
                Setup::restart(&corename, "SNES");
            }
        }),
    );
    assert_eq!(acquire(&mut m, &s), (2, false));
    assert_eq!(
        s.join(),
        [s.load_line(), "load_core menu.rbf\n".to_string()]
    );
    assert_eq!(fs::read_to_string(&s.corename).unwrap(), "MENU");

    // never again while the file is the same
    assert_eq!(acquire(&mut m, &s), (1, false));
    assert!(s.nothing_sent());
}

/// CRT OUTPUT (phase 1): only the official menu shows the console on the
/// analog output.
#[test]
fn with_the_crt_output_the_official_menu_stays() {
    let _lock = crate::core::test_lock::lock();
    let mut s = Setup::new();
    let mut m = s.menu_core();

    // the official menu runs: the core is not loaded
    assert_eq!(acquire_crt(&mut m, &s, true), (1, false));
    assert!(s.nothing_sent());

    // the core runs (loaded before the INI changed): the official menu
    // loaded instead, the screen taken again
    s.fpga.start(abi::VERSION);
    let (fpga, corename) = (s.fpga.clone(), s.corename.clone());
    s.main(
        1,
        Box::new(move |_| {
            fpga.stop();
            Setup::restart(&corename, "MENU");
        }),
    );
    assert_eq!(acquire_crt(&mut m, &s, true), (2, false));
    assert_eq!(s.join(), ["load_core menu.rbf\n".to_string()]);

    // only once per process: the core left as it is if it runs again
    s.fpga.start(abi::VERSION);
    assert_eq!(acquire_crt(&mut m, &s, true), (1, true));
    assert!(s.nothing_sent());
    s.fpga.stop();

    // the CRT output off again: loaded as usual
    s.main_loads_our_core(abi::VERSION);
    assert_eq!(acquire_crt(&mut m, &s, false), (2, true));
    assert_eq!(s.join(), [s.load_line()]);
}

#[test]
fn the_official_menu_is_reloaded_for_the_ini() {
    let _lock = crate::core::test_lock::lock();
    let mut s = Setup::new();
    let corename = s.corename.clone();
    s.main(1, Box::new(move |_| Setup::restart(&corename, "MENU")));
    reload_official_menu(&s.corename, &s.writer, crate::test_support::WAIT).unwrap();
    assert_eq!(s.join(), ["load_core menu.rbf\n".to_string()]);

    // Main never restarts: an error, no endless wait
    s.main(1, Box::new(|_| {}));
    let e = reload_official_menu(&s.corename, &s.writer, Duration::from_millis(100)).unwrap_err();
    assert!(e.contains("did not come back"), "{e}");
    s.join();
}

#[test]
fn nothing_is_lost_when_main_does_not_read_its_fifo() {
    let _lock = crate::core::test_lock::lock();
    // never opened for reading: a reader closed here could live on a while
    // in a child another test's thread forked (until its exec)
    let s = Setup::with_reader(false);
    let mut m = s.menu_core();
    // no reader: Main restarting; nothing sent, nothing marked
    assert_eq!(acquire(&mut m, &s), (1, false));
    assert!(m.pending.is_none() && m.failed.is_none());
}

#[test]
fn the_fake_status_block_is_the_compositor_s() {
    // the fake FPGA above as the compositor's own tests set it up
    let fpga = Fpga::new();
    assert!(!fpga.probe());
    fpga.start(abi::VERSION);
    assert!(fpga.probe());
    fpga.stop();
    assert!(!fpga.probe());
    let mut f = File::open(fpga.mem.path()).unwrap();
    f.seek(SeekFrom::Start(u64::from(abi::STAT_ADDR))).unwrap();
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).unwrap();
    assert_eq!(u32::from_le_bytes(magic), abi::STAT_MAGIC);
}
