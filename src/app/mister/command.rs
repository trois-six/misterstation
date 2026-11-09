//! `mister::command`: not an ES file (platform layer).
//!
//! Typed writer for Main_MiSTer's command FIFO, `/dev/MiSTer_cmd`.
//!
//! How Main reads it (`input.cpp`, `input_poll`):
//! * at start it `unlink`s and `mkfifo`s the FIFO, then opens it
//!   `O_RDWR | O_NONBLOCK`, so while Main runs there is always a reader;
//!   while Main restarts (after every core load) there is none;
//! * each `POLLIN` does **one** `read()` of at most 1023 bytes, strips one
//!   trailing `'\n'` and dispatches on the prefix: `fb_cmd*` → `video_cmd`,
//!   `video_mode ` → `video_mode_cmd`, `load_core ` → `xml_load` (`.mra` /
//!   `.mgl`) or `fpga_load_rbf`, `screenshot`, `volume `.
//!
//! Hence: one command per `write()` (≤ `PIPE_BUF`, so atomic), terminated
//! by `'\n'`, no embedded newline, and never two commands in the pipe at
//! once (one read would glue them together). [`CommandWriter::send`]
//! waits for the pipe to be drained (`FIONREAD`) before and after writing.

use std::fmt;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use super::{MisterError, Result, paths, sys};

/// Longest command Main can read in one go (`char cmd[1024]`, NUL included).
pub const MAX_COMMAND_LEN: usize = 1023;

/// Pixel format of `fb_cmd*` (`video.cpp`, `video_cmd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FbFormat {
    /// 32 bpp, `8888`.
    Rgb8888,
    /// 16 bpp, `1555`.
    Rgb1555,
    /// 16 bpp, `565`.
    Rgb565,
    /// 8 bpp palette, `8` (Main forces `rb = 0`).
    Pal8,
}

impl FbFormat {
    /// The number Main's `sscanf` expects.
    pub fn code(self) -> u32 {
        match self {
            Self::Rgb8888 => 8888,
            Self::Rgb1555 => 1555,
            Self::Rgb565 => 565,
            Self::Pal8 => 8,
        }
    }

    /// Bytes per pixel.
    pub fn bytes_per_pixel(self) -> u32 {
        match self {
            Self::Rgb8888 => 4,
            Self::Rgb1555 | Self::Rgb565 => 2,
            Self::Pal8 => 1,
        }
    }

    /// Inverse of [`Self::code`].
    pub fn from_code(code: u32) -> Option<Self> {
        match code {
            8888 => Some(Self::Rgb8888),
            1555 => Some(Self::Rgb1555),
            565 => Some(Self::Rgb565),
            8 => Some(Self::Pal8),
            _ => None,
        }
    }
}

/// Argument of the `volume` command (`audio.cpp`, `set_volume`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Volume {
    Mute,
    Unmute,
    /// `0` (quietest, attenuation 7) to `7` (loudest, attenuation 0): Main
    /// sets `vol_att = ~(0x40 + level) & 7`.
    Level(u8),
}

/// A command understood by Main's FIFO handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `load_core <path>`: `.rbf`, `.mra` or `.mgl`. A relative path is
    /// resolved against Main's root dir (`/media/fat`, or the USB storage
    /// when selected); the special name `menu.rbf` loads the menu core.
    LoadCore(PathBuf),
    /// `fb_cmd0 <fmt> <rb> <div>`: full-screen framebuffer of
    /// `output / div` (1..=4), also updates the `MiSTer_fb` mode.
    FbCmd0 { format: FbFormat, rb: bool, div: u8 },
    /// `fb_cmd1 <fmt> <rb> <width> <height>`: framebuffer of that size,
    /// integer-scaled and centered; also updates the `MiSTer_fb` mode.
    FbCmd1 {
        format: FbFormat,
        rb: bool,
        width: u32,
        height: u32,
    },
    /// `fb_cmd2 <fmt> <rb> <div>`: like `fb_cmd0` but leaves the
    /// `MiSTer_fb` kernel mode untouched (scaler only).
    FbCmd2 { format: FbFormat, rb: bool, div: u8 },
    /// `video_mode <modeline>`: custom modeline (`parse_custom_video_mode`
    /// must return -2, i.e. a full custom mode).
    VideoMode(String),
    /// `screenshot [scaled] [name]`.
    Screenshot { scaled: bool, name: Option<String> },
    /// `volume mute|unmute|0..7`.
    Volume(Volume),
}

impl Command {
    /// The FIFO line, without the trailing newline.
    pub fn to_line(&self) -> String {
        self.to_string()
    }

    fn validate(&self, line: &str) -> Result<()> {
        if line.len() > MAX_COMMAND_LEN {
            return Err(MisterError::InvalidCommand(format!(
                "{} bytes, Main reads at most {MAX_COMMAND_LEN}",
                line.len()
            )));
        }
        if line.contains(['\n', '\r', '\0']) {
            return Err(MisterError::InvalidCommand(
                "embedded newline or NUL".to_string(),
            ));
        }
        match self {
            Self::FbCmd0 { div, .. } | Self::FbCmd2 { div, .. } if !(1..=4).contains(div) => Err(
                MisterError::InvalidCommand(format!("divisor {div} out of 1..=4")),
            ),
            Self::Volume(Volume::Level(l)) if *l > 7 => Err(MisterError::InvalidCommand(format!(
                "volume level {l} out of 0..=7"
            ))),
            Self::LoadCore(p) if p.as_os_str().is_empty() => {
                Err(MisterError::InvalidCommand("empty core path".to_string()))
            }
            _ => Ok(()),
        }
    }
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let rb = |b: bool| u8::from(b);
        match self {
            Self::LoadCore(p) => write!(f, "load_core {}", p.display()),
            Self::FbCmd0 { format, rb: r, div } => {
                write!(f, "fb_cmd0 {} {} {div}", format.code(), rb(*r))
            }
            Self::FbCmd1 {
                format,
                rb: r,
                width,
                height,
            } => write!(f, "fb_cmd1 {} {} {width} {height}", format.code(), rb(*r)),
            Self::FbCmd2 { format, rb: r, div } => {
                write!(f, "fb_cmd2 {} {} {div}", format.code(), rb(*r))
            }
            Self::VideoMode(m) => write!(f, "video_mode {m}"),
            Self::Screenshot { scaled, name } => {
                f.write_str("screenshot")?;
                if *scaled {
                    f.write_str(" scaled")?;
                }
                if let Some(n) = name {
                    write!(f, " {n}")?;
                }
                Ok(())
            }
            Self::Volume(Volume::Mute) => f.write_str("volume mute"),
            Self::Volume(Volume::Unmute) => f.write_str("volume unmute"),
            Self::Volume(Volume::Level(l)) => write!(f, "volume {l}"),
        }
    }
}

/// Bytes still in the pipe (`FIONREAD`).
fn pending_bytes(fd: &impl AsRawFd) -> Result<libc::c_int> {
    let mut pending: libc::c_int = 0;
    sys::ioctl_ptr(fd, libc::FIONREAD as u32, &mut pending)
        .map_err(|e| MisterError::io("FIONREAD on MiSTer_cmd", e))?;
    Ok(pending)
}

/// A command written to the FIFO ([`CommandWriter::send_unconfirmed`]).
pub struct SentCommand {
    fd: std::os::fd::OwnedFd,
}

impl SentCommand {
    /// Whether Main has read everything written so far.
    pub fn read_by_main(&self) -> Result<bool> {
        Ok(pending_bytes(&self.fd)? == 0)
    }
}

/// Writes commands to the FIFO.
#[derive(Debug, Clone)]
pub struct CommandWriter {
    path: PathBuf,
    /// How long to wait for Main to drain the pipe.
    pub drain_timeout: Duration,
}

impl Default for CommandWriter {
    fn default() -> Self {
        Self::new(paths::CMD_FIFO)
    }
}

impl CommandWriter {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            drain_timeout: Duration::from_millis(1000),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the FIFO exists (Main has run at least once).
    pub fn exists(&self) -> bool {
        std::fs::metadata(&self.path).is_ok_and(|m| m.file_type().is_fifo())
    }

    /// Sends one command and waits until Main has read it.
    ///
    /// Never blocks on a missing reader: the FIFO is opened
    /// `O_WRONLY | O_NONBLOCK`, which fails with `ENXIO`
    /// ([`MisterError::NoReader`]) when Main is not running. Returns
    /// [`MisterError::Timeout`] when Main did not consume the command in
    /// [`Self::drain_timeout`] (it may still do so later).
    pub fn send(&self, cmd: &Command) -> Result<()> {
        let sent = self.send_unconfirmed(cmd)?;
        self.wait_drained(&sent.fd)
    }

    /// Writes one command without waiting for Main to read it: from then
    /// on Main will act on it whenever it reads the pipe, so a caller that
    /// times out must not assume nothing happens. [`SentCommand`] tells
    /// whether Main has read it since.
    pub fn send_unconfirmed(&self, cmd: &Command) -> Result<SentCommand> {
        let line = cmd.to_line();
        cmd.validate(&line)?;
        let meta = std::fs::metadata(&self.path)
            .map_err(|e| MisterError::io(format!("stat {}", self.path.display()), e))?;
        if !meta.file_type().is_fifo() {
            return Err(MisterError::NotMister(format!(
                "{} is not a FIFO",
                self.path.display()
            )));
        }
        let fd = match sys::open(&self.path, libc::O_WRONLY | libc::O_NONBLOCK) {
            Ok(fd) => fd,
            Err(e) if e.raw_os_error() == Some(libc::ENXIO) => return Err(MisterError::NoReader),
            Err(e) => return Err(MisterError::io(format!("open {}", self.path.display()), e)),
        };
        // Do not glue our line to a previous one still in the pipe.
        self.wait_drained(&fd)?;
        let mut buf = line.into_bytes();
        buf.push(b'\n');
        log::info!(
            "MiSTer_cmd: {}",
            String::from_utf8_lossy(&buf[..buf.len() - 1])
        );
        sys::write_all_once(&fd, &buf).map_err(|e| {
            if e.raw_os_error() == Some(libc::EPIPE) {
                MisterError::NoReader
            } else {
                MisterError::io(format!("write {}", self.path.display()), e)
            }
        })?;
        Ok(SentCommand { fd })
    }

    fn wait_drained(&self, fd: &impl AsRawFd) -> Result<()> {
        let deadline = Instant::now() + self.drain_timeout;
        loop {
            let pending = pending_bytes(fd)?;
            if pending == 0 {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(MisterError::Timeout(format!(
                    "Main to read {pending} pending bytes from {}",
                    self.path.display()
                )));
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;
    use std::io::Read;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn command_lines_match_main_parser() {
        let cases = [
            (
                Command::LoadCore("/media/fat/_Console/NES_20240101.rbf".into()),
                "load_core /media/fat/_Console/NES_20240101.rbf",
            ),
            (Command::LoadCore("menu.rbf".into()), "load_core menu.rbf"),
            (
                Command::FbCmd0 {
                    format: FbFormat::Rgb8888,
                    rb: true,
                    div: 2,
                },
                "fb_cmd0 8888 1 2",
            ),
            (
                Command::FbCmd1 {
                    format: FbFormat::Rgb8888,
                    rb: true,
                    width: 640,
                    height: 360,
                },
                "fb_cmd1 8888 1 640 360",
            ),
            (
                Command::FbCmd2 {
                    format: FbFormat::Rgb565,
                    rb: false,
                    div: 1,
                },
                "fb_cmd2 565 0 1",
            ),
            (
                Command::VideoMode("1280,110,40,220,720,5,5,20,74250".into()),
                "video_mode 1280,110,40,220,720,5,5,20,74250",
            ),
            (
                Command::Screenshot {
                    scaled: false,
                    name: None,
                },
                "screenshot",
            ),
            (
                Command::Screenshot {
                    scaled: true,
                    name: Some("shot.png".into()),
                },
                "screenshot scaled shot.png",
            ),
            (Command::Volume(Volume::Mute), "volume mute"),
            (Command::Volume(Volume::Unmute), "volume unmute"),
            (Command::Volume(Volume::Level(7)), "volume 7"),
        ];
        for (cmd, line) in cases {
            assert_eq!(cmd.to_line(), line);
            assert!(cmd.validate(line).is_ok(), "{line}");
        }
    }

    #[test]
    fn invalid_commands_are_rejected() {
        let bad = [
            Command::FbCmd0 {
                format: FbFormat::Rgb8888,
                rb: true,
                div: 5,
            },
            Command::Volume(Volume::Level(8)),
            Command::LoadCore("a\nb.rbf".into()),
            Command::LoadCore(PathBuf::from("x".repeat(1100))),
            Command::LoadCore(PathBuf::new()),
        ];
        for cmd in bad {
            assert!(matches!(
                cmd.validate(&cmd.to_line()),
                Err(MisterError::InvalidCommand(_))
            ));
        }
    }

    #[test]
    fn format_codes_round_trip() {
        for f in [
            FbFormat::Rgb8888,
            FbFormat::Rgb1555,
            FbFormat::Rgb565,
            FbFormat::Pal8,
        ] {
            assert_eq!(FbFormat::from_code(f.code()), Some(f));
        }
        assert_eq!(FbFormat::from_code(24), None);
    }

    fn mkfifo(path: &Path) {
        let c = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: valid path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o666) }, 0);
    }

    #[test]
    fn send_without_reader_does_not_block() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("MiSTer_cmd");
        mkfifo(&fifo);
        let w = CommandWriter::new(&fifo);
        assert!(w.exists());
        assert!(matches!(
            w.send(&Command::Volume(Volume::Mute)),
            Err(MisterError::NoReader)
        ));
    }

    #[test]
    fn send_missing_fifo_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let w = CommandWriter::new(dir.path().join("nope"));
        assert!(!w.exists());
        assert!(matches!(
            w.send(&Command::Volume(Volume::Mute)),
            Err(MisterError::Io { .. })
        ));
    }

    #[test]
    fn send_writes_one_line_and_waits_for_the_reader() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("MiSTer_cmd");
        mkfifo(&fifo);
        // Reader opened like Main does (O_RDWR | O_NONBLOCK).
        let reader = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&fifo)
            .unwrap();
        let handle = thread::spawn(move || {
            let mut reader = reader;
            let mut buf = [0u8; 1024];
            let n = reader.read(&mut buf).unwrap();
            String::from_utf8(buf[..n].to_vec()).unwrap()
        });
        let w = CommandWriter::new(&fifo);
        w.send(&Command::LoadCore("/tmp/misterstation/Game.mgl".into()))
            .unwrap();
        assert_eq!(
            handle.join().unwrap(),
            "load_core /tmp/misterstation/Game.mgl\n"
        );
    }

    #[test]
    fn send_times_out_when_nobody_reads() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("MiSTer_cmd");
        mkfifo(&fifo);
        // A reader that never reads.
        let _reader = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&fifo)
            .unwrap();
        let mut w = CommandWriter::new(&fifo);
        w.drain_timeout = Duration::from_millis(30);
        assert!(matches!(
            w.send(&Command::Volume(Volume::Unmute)),
            Err(MisterError::Timeout(_))
        ));
    }
}
