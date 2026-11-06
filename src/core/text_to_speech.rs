//! Batocera's `TextToSpeech` (feature T1 of the Batocera inventory): the
//! screen reader. Not part of RetroPie ES; re-implemented from Batocera's
//! behavior (`es-core/src/TextToSpeech.{h,cpp}` and its call sites).
//!
//! # What is spoken, and when
//!
//! The call sites are in the components and views (each a single
//! [`is_enabled`] check while the reader is off):
//!
//! * the menu row the list cursor stops on (its label, then its value:
//!   text, switch state, slider value, option), and the selected row of a
//!   menu when it opens (`ComponentList`, `window::push_gui`);
//! * a button getting the focus (appended to what is being said);
//! * a message box's text, then its focused button;
//! * toasts (appended);
//! * the system the carousel stops on, and the selected system when the
//!   system view shows;
//! * the game the game list stops on, then its description (appended);
//! * nothing while a game runs: a launch silences the reader ([`stop`]).
//!
//! A masked password (a password row's `*********`, a password field's
//! dots) is said as "password" (MiSTerStation; Batocera reads the mask).
//!
//! `say(text, false)` interrupts what is being said; `say(text, true)`
//! (Batocera's `expand`) is said after it. F3 toggles the reader (view
//! controller), OTHER SETTINGS > SCREEN READER (TEXT TO SPEECH) too; both
//! save `TTS`.
//!
//! # Backend
//!
//! Batocera links libespeak (Linux) or SAPI (Windows). Here the reader
//! drives an external `espeak-ng` (else `espeak`) program, looked up next
//! to MiSTerStation's binary first, then in `PATH`; no C library is linked.
//! One process speaks one utterance: `espeak-ng --stdout --stdin -v
//! <voice>` reads the text, writes a WAV stream (22050 Hz mono) and exits.
//! The sound goes through MiSTerStation's own output (a client of the
//! shared output on MiSTer and ALSA, an SDL device of its own with SDL), so
//! it mixes with the music and the navigation sounds; espeak itself needs
//! no audio support (MiSTer Linux has no mixer: two programs writing
//! `/dev/MrAudio` garble each other).
//!
//! * **Interruption**: the speaking process is killed (`SIGKILL`) and its
//!   pipe dropped; the next utterance starts in a new process.
//! * **Latency**: one process is kept started ahead (the *spare*: voice
//!   data loaded, waiting for its text), so an utterance does not wait for
//!   espeak's start-up; a new spare is started with each utterance.
//! * **Batching**: what is said while one event is handled is gathered and
//!   handed to espeak once the event is over (`window::defer`), so "name,
//!   then description" is one process, and a text interrupted in the same
//!   event never starts a process.
//! * **Reaping**: the audio callback sees the end of the stream and posts
//!   it to the UI thread, which collects the process, starts what was
//!   appended meanwhile, or closes the output. Killed processes are
//!   collected at the next utterance or when the reader stops. No thread
//!   and no timer of its own.
//!
//! While the reader is off, nothing is looked up, spawned or allocated:
//! [`is_enabled`] is a thread-local `bool` read.

use std::cell::{Cell, RefCell};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::core::components::text_edit_component::{PASSWORD_DOT, PASSWORD_MASK};
use crate::core::locale::{self, tr};
use crate::core::settings;
use crate::core::window::{self, UiThread};

/// The programs tried, in order.
const PROGRAMS: [&str; 2] = ["espeak-ng", "espeak"];
/// The data folders espeak-ng and espeak look for in `ESPEAK_DATA_PATH`.
const DATA_FOLDERS: [&str; 2] = ["espeak-ng-data", "espeak-data"];
/// Size of the WAV header espeak writes before the samples.
const WAV_HEADER_LEN: usize = 44;
/// espeak's output rate (every espeak and espeak-ng voice).
pub const RATE: i32 = 22050;
/// Device buffer, in frames (46 ms).
const DEVICE_SAMPLES: u16 = 1024;

thread_local! {
    /// Batocera's `m_enabled`: the only state read while the reader is off.
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static READER: RefCell<Option<Reader>> = const { RefCell::new(None) };
    /// Tests: what was said, `(text, expand)`, and `stop` as `("", false)`.
    #[cfg(test)]
    static SPOKEN: RefCell<Vec<(String, bool)>> = const { RefCell::new(Vec::new()) };
    /// Tests: the program used instead of looking espeak up.
    #[cfg(test)]
    static PROGRAM: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Batocera's `isEnabled`: whether the screen reader is on. Every call site
/// checks it before building what it says.
#[inline]
pub fn is_enabled() -> bool {
    ENABLED.with(Cell::get)
}

/// Batocera's `say(text, expand)`: says `text`, interrupting what is being
/// said, or after it with `expand`. Nothing while the reader is off or for
/// an empty text.
///
/// Batocera bug fixed: a text interrupting the same text, still being
/// said, is dropped instead of restarting it (the lists report a stopped
/// cursor on the key press and again on its release, so Batocera says a
/// selected system or game twice, the first one cut).
pub fn say(text: &str, expand: bool) {
    if !is_enabled() || text.is_empty() {
        return;
    }
    let text = clean_text(text);
    if text.is_empty() {
        return;
    }
    let schedule = READER.with(|r| {
        let mut r = r.borrow_mut();
        let Some(reader) = r.as_mut() else {
            return false;
        };
        if !expand {
            // the same text, and what this event appends to it (until the
            // flush at the end of the event)
            reader.repeated = reader.last.as_deref() == Some(text.as_str());
            if !reader.repeated {
                reader.last = Some(text.clone());
                reader.pending.clear();
                reader.interrupt = true;
            }
        }
        if !reader.repeated {
            #[cfg(test)]
            SPOKEN.with(|s| s.borrow_mut().push((text.clone(), expand)));
            reader.pending.push(text);
        }
        !std::mem::replace(&mut reader.flush_scheduled, true)
    });
    if schedule {
        window::defer(flush);
    }
}

/// Silences the reader (Batocera's `say(" ")` before a game launch): the
/// utterance and the spare process are killed and the output closed. The
/// reader stays on.
pub fn stop() {
    if !is_enabled() {
        return;
    }
    #[cfg(test)]
    SPOKEN.with(|s| s.borrow_mut().push((String::new(), false)));
    READER.with(|r| {
        if let Some(reader) = r.borrow_mut().as_mut() {
            reader.pending.clear();
            reader.interrupt = false;
            reader.last = None;
            if let Some(e) = reader.backend.espeak() {
                e.silence();
            }
        }
    });
}

/// Batocera's `enable(v, playSay)`: turns the reader on or off, announcing
/// it with `announce`. Returns whether the reader is on afterwards: turning
/// it on fails when no espeak program is found ([`unavailable_message`]).
pub fn enable(on: bool, announce: bool) -> bool {
    if on == is_enabled() {
        return on;
    }
    if on {
        let reopened = READER.with(|r| {
            let mut r = r.borrow_mut();
            match r.as_mut() {
                // still saying "screen reader disabled"
                Some(reader) => {
                    if let Some(e) = reader.backend.espeak() {
                        e.closing = false;
                    }
                    true
                }
                None => false,
            }
        });
        if !reopened {
            let Some(backend) = Backend::open() else {
                return false;
            };
            READER.with(|r| {
                *r.borrow_mut() = Some(Reader {
                    backend,
                    pending: Vec::new(),
                    interrupt: false,
                    flush_scheduled: false,
                    last: None,
                    repeated: false,
                });
            });
        }
        ENABLED.with(|e| e.set(true));
        if announce {
            say(tr("SCREEN READER ENABLED"), false);
        }
        return true;
    }

    // off: the announcement is said, then everything goes
    if announce {
        #[cfg(test)]
        SPOKEN.with(|s| {
            s.borrow_mut()
                .push((tr("SCREEN READER DISABLED").to_owned(), false))
        });
    }
    ENABLED.with(|e| e.set(false));
    let keep = READER.with(|r| {
        let mut r = r.borrow_mut();
        let Some(reader) = r.as_mut() else {
            return false;
        };
        reader.pending.clear();
        reader.interrupt = false;
        match &mut reader.backend {
            Backend::Espeak(e) => {
                e.closing = true;
                e.kill_spare();
                if announce {
                    e.flush(vec![tr("SCREEN READER DISABLED").to_owned()], true);
                }
                e.current.is_some()
            }
            #[cfg(test)]
            Backend::Record => false,
        }
    });
    if !keep {
        drop(READER.with(|r| r.borrow_mut().take()));
    }
    false
}

/// Batocera's `toogle`: the reader on if it was off and the other way
/// around, announced. Returns whether it is on.
pub fn toggle() -> bool {
    enable(!is_enabled(), true)
}

/// Turns the reader on or off for the user (F3, the menu switch) and keeps
/// `TTS` in step. Turning it on without espeak shows why it cannot be.
pub fn set_from_user(on: bool) -> bool {
    let result = enable(on, true);
    if on && !result {
        window::push_gui(crate::core::gui_component::make(
            crate::core::guis::gui_msg_box::GuiMsgBox::new(&unavailable_message()),
        ));
    }
    settings::set_bool("TTS", result);
    result
}

/// The message shown when turning the reader on finds no espeak program.
pub fn unavailable_message() -> String {
    let exe_dir = crate::core::utils::file_system_util::get_exe_path();
    locale::fmt(
        tr(
            "THE SCREEN READER NEEDS ESPEAK-NG (OR ESPEAK), WHICH WAS NOT FOUND. \
            INSTALL IT, OR COPY THE ESPEAK-NG PROGRAM AND ITS ESPEAK-NG-DATA \
            FOLDER TO {}.",
        ),
        &[&exe_dir],
    )
}

/// Stops everything at exit: the processes are killed and collected, the
/// output closed.
pub fn shutdown() {
    ENABLED.with(|e| e.set(false));
    drop(READER.with(|r| r.borrow_mut().take()));
}

/// `system.language`, `en_US` when it is empty (an unset `batocera.conf`
/// key on a Batocera installation).
fn language_or_english(language: String) -> String {
    if language.is_empty() {
        "en_US".to_owned()
    } else {
        language
    }
}

/// The espeak voice of a UI language (the `Language` setting, `fr_FR`):
/// the language code espeak-ng and espeak both know, English for the
/// languages they have no voice for (Batocera's `default` voice).
pub fn voice_for_language(language: &str) -> &'static str {
    let lower = language.to_ascii_lowercase().replace('-', "_");
    let (lang, region) = lower.split_once('_').unwrap_or((lower.as_str(), ""));
    match (lang, region) {
        ("en", "gb") => "en-gb",
        ("es", "mx") => "es-mx",
        ("pt", "br") => "pt-br",
        ("pt", _) => "pt-pt",
        // Batocera: Mandarin for both
        ("zh", _) => "zh",
        // Batocera: Norwegian for both
        ("nb" | "nn" | "no", _) => "nb",
        ("ar", _) => "ar",
        ("ca", _) => "ca",
        ("cs", _) => "cs",
        ("cy", _) => "cy",
        ("de", _) => "de",
        ("el", _) => "el",
        ("es", _) => "es",
        ("eu", _) => "eu",
        ("fi", _) => "fi",
        ("fr", _) => "fr",
        ("he", _) => "he",
        ("hu", _) => "hu",
        ("id", _) => "id",
        ("it", _) => "it",
        ("ja", _) => "ja",
        ("ko", _) => "ko",
        ("nl", _) => "nl",
        ("pl", _) => "pl",
        ("ro", _) => "ro",
        ("ru", _) => "ru",
        ("sk", _) => "sk",
        ("sv", _) => "sv",
        ("tr", _) => "tr",
        ("uk", _) => "uk",
        ("vi", _) => "vi",
        _ => "en",
    }
}

/// The text handed to espeak: icon glyphs (private use characters of the
/// icon font, in toasts) are left out, with the blanks around the text. A
/// masked password is said as "password" (see [`is_masked_password`]).
fn clean_text(text: &str) -> String {
    let text: String = text
        .chars()
        .filter(|c| !('\u{E000}'..='\u{F8FF}').contains(c))
        .collect();
    let text = text.trim();
    if is_masked_password(text) {
        return tr("PASSWORD").to_owned();
    }
    text.to_owned()
}

/// A masked password: a password row's mask (`*********`, the same for
/// every length) or a password field's dots. MiSTerStation: Batocera
/// reads the mask out, character by character; it is said as "password",
/// and the password itself never reaches the reader (the rows and fields
/// only hold the mask).
fn is_masked_password(text: &str) -> bool {
    text == PASSWORD_MASK || (!text.is_empty() && text.chars().all(|c| c == PASSWORD_DOT))
}

// ---------------------------------------------------------------------------
// The reader
// ---------------------------------------------------------------------------

struct Reader {
    backend: Backend,
    /// What was said while the current event is handled.
    pending: Vec<String>,
    /// A text interrupting what is being said came in the current event.
    interrupt: bool,
    /// [`flush`] is deferred to the end of the current event.
    flush_scheduled: bool,
    /// The last interrupting text, while it is being said.
    last: Option<String>,
    /// The current event repeats `last`: what it appends is dropped too.
    repeated: bool,
}

enum Backend {
    Espeak(Espeak),
    /// Tests: [`say`] only records.
    #[cfg(test)]
    Record,
}

impl Backend {
    fn espeak(&mut self) -> Option<&mut Espeak> {
        match self {
            Self::Espeak(e) => Some(e),
            #[cfg(test)]
            Self::Record => None,
        }
    }

    fn open() -> Option<Self> {
        #[cfg(test)]
        {
            match PROGRAM.with(|p| p.borrow().clone()) {
                // a missing program stands for espeak not installed
                Some(program) if !program.exists() => None,
                Some(program) => Some(Self::Espeak(Espeak::new(program, None))),
                None => Some(Self::Record),
            }
        }
        #[cfg(not(test))]
        {
            let Some((program, data)) = find_program() else {
                log::error!("TTS: no espeak-ng or espeak program found");
                return None;
            };
            log::info!("TTS: using {}", program.display());
            Some(Self::Espeak(Espeak::new(program, data)))
        }
    }
}

/// Hands what was said during the event to espeak.
fn flush() {
    READER.with(|r| {
        let mut r = r.borrow_mut();
        let Some(reader) = r.as_mut() else {
            return;
        };
        reader.flush_scheduled = false;
        reader.repeated = false;
        let pending = std::mem::take(&mut reader.pending);
        let interrupt = std::mem::replace(&mut reader.interrupt, false);
        if pending.is_empty() || !is_enabled() {
            return;
        }
        if let Some(e) = reader.backend.espeak() {
            e.flush(pending, interrupt);
            if e.current.is_none() {
                // espeak did not start
                reader.last = None;
            }
        }
    });
}

/// The end of an utterance's stream, posted by the audio callback.
fn on_finished(generation: u64) {
    let close = READER.with(|r| {
        let mut r = r.borrow_mut();
        let Some(reader) = r.as_mut() else {
            return false;
        };
        let Some(e) = reader.backend.espeak() else {
            return false;
        };
        if e.generation != generation {
            return false;
        }
        e.finished();
        let done = e.current.is_none();
        let closing = e.closing;
        if done {
            reader.last = None;
        }
        closing && done
    });
    if close {
        drop(READER.with(|r| r.borrow_mut().take()));
    }
}

/// The program and the data folder to pass in `ESPEAK_DATA_PATH` (when the
/// data is next to the program): `espeak-ng`, else `espeak`, next to
/// MiSTerStation's binary, else in `PATH`.
#[cfg(not(test))]
fn find_program() -> Option<(PathBuf, Option<PathBuf>)> {
    let exe_dir = crate::core::utils::file_system_util::get_exe_path();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::iter::once(PathBuf::from(exe_dir))
        .chain(std::env::split_paths(&path))
        .collect();
    find_program_in(&dirs)
}

/// [`find_program`] in `dirs`.
fn find_program_in(dirs: &[PathBuf]) -> Option<(PathBuf, Option<PathBuf>)> {
    for name in PROGRAMS {
        for dir in dirs {
            let candidate = dir.join(name);
            if is_executable(&candidate) {
                let data = DATA_FOLDERS
                    .iter()
                    .any(|d| dir.join(d).is_dir())
                    .then(|| dir.clone());
                return Some((candidate, data));
            }
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Sets `O_NONBLOCK` on a pipe end.
fn set_nonblocking(fd: &impl AsRawFd) {
    let fd = fd.as_raw_fd();
    // SAFETY: fcntl on a file descriptor we own.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

/// A started espeak process waiting for its text.
struct Spare {
    child: Child,
    voice: &'static str,
}

/// The espeak backend (UI thread).
struct Espeak {
    program: PathBuf,
    /// `ESPEAK_DATA_PATH`, when the data is next to the program.
    data: Option<PathBuf>,
    /// The process whose stream is played.
    current: Option<Child>,
    /// Appended while `current` speaks: said once it is over.
    queue: Vec<String>,
    spare: Option<Spare>,
    /// Killed processes not collected yet.
    dying: Vec<Child>,
    output: Option<output::Output>,
    /// The stream generation of `current`.
    generation: u64,
    /// Turned off: everything goes once `current` is over.
    closing: bool,
}

/// Stream generations, process-wide so that an end posted by a previous
/// reader is never taken for the current one's.
static GENERATION: AtomicU64 = AtomicU64::new(0);

impl Espeak {
    fn new(program: PathBuf, data: Option<PathBuf>) -> Self {
        Self {
            program,
            data,
            current: None,
            queue: Vec::new(),
            spare: None,
            dying: Vec::new(),
            output: None,
            generation: 0,
            closing: false,
        }
    }

    /// Starts an espeak process for `voice`, waiting for its text.
    fn spawn(&self, voice: &'static str) -> Option<Child> {
        let mut cmd = Command::new(&self.program);
        cmd.args(["--stdout", "--stdin", "-v", voice])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(data) = &self.data {
            cmd.env("ESPEAK_DATA_PATH", data);
        }
        match cmd.spawn() {
            Ok(child) => Some(child),
            Err(e) => {
                log::error!("TTS: unable to start {}: {e}", self.program.display());
                None
            }
        }
    }

    /// What was said during an event: interrupts, queues or starts.
    fn flush(&mut self, pending: Vec<String>, interrupt: bool) {
        self.reap();
        if interrupt {
            self.kill_current();
            self.queue.clear();
        }
        if self.current.is_some() {
            self.queue.extend(pending);
            return;
        }
        self.start(&pending.join("\n"));
    }

    /// Starts saying `text`: the spare process gets it (a new process when
    /// the voice changed), and a new spare is started.
    fn start(&mut self, text: &str) {
        let voice = voice_for_language(&language_or_english(super::system_conf::get(
            "system.language",
        )));
        let spare = match self.spare.take() {
            Some(spare) if spare.voice == voice => Some(spare.child),
            Some(mut spare) => {
                let _ = spare.child.kill();
                self.dying.push(spare.child);
                None
            }
            None => None,
        };
        let Some(mut child) = spare.or_else(|| self.spawn(voice)) else {
            return;
        };
        if let Some(mut stdin) = child.stdin.take() {
            // never wait for espeak: what does not fit in the pipe is cut
            set_nonblocking(&stdin);
            if let Err(e) = stdin
                .write_all(text.as_bytes())
                .and_then(|()| stdin.write_all(b"\n"))
            {
                log::warn!("TTS: text not fully written: {e}");
            }
            // closing stdin starts the synthesis
        }
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            self.dying.push(child);
            return;
        };
        set_nonblocking(&stdout);
        self.generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        stream_start(stdout, self.generation, window::ui_thread());
        self.current = Some(child);
        self.play();
        if !self.closing {
            self.spare = self.spawn(voice).map(|child| Spare { child, voice });
        }
    }

    /// Opens the output if needed and lets it play.
    fn play(&mut self) {
        if self.output.is_none() {
            match output::Output::open() {
                Ok(out) => self.output = Some(out),
                Err(e) => {
                    log::error!("TTS: unable to open an audio output: {e}");
                    return;
                }
            }
        }
        if let Some(out) = &mut self.output {
            out.resume();
        }
    }

    /// The current utterance is over: collects its process, then says what
    /// was appended meanwhile, or closes the output.
    fn finished(&mut self) {
        if let Some(mut child) = self.current.take() {
            // its stream ended: it is exiting
            let _ = child.wait();
        }
        self.reap();
        if !self.queue.is_empty() && !self.closing {
            let text = std::mem::take(&mut self.queue).join("\n");
            self.start(&text);
            return;
        }
        self.queue.clear();
        self.output = None;
    }

    /// Kills the current utterance.
    fn kill_current(&mut self) {
        stream_stop();
        if let Some(mut child) = self.current.take() {
            let _ = child.kill();
            self.dying.push(child);
        }
    }

    fn kill_spare(&mut self) {
        if let Some(mut spare) = self.spare.take() {
            let _ = spare.child.kill();
            self.dying.push(spare.child);
        }
    }

    /// [`stop`]: nothing said, nothing waiting, no output.
    fn silence(&mut self) {
        self.kill_current();
        self.kill_spare();
        self.queue.clear();
        self.output = None;
        self.reap();
    }

    /// Collects the killed processes that are gone.
    fn reap(&mut self) {
        self.dying.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
    }
}

impl Drop for Espeak {
    fn drop(&mut self) {
        self.kill_current();
        self.kill_spare();
        self.output = None;
        for mut child in self.dying.drain(..) {
            let _ = child.wait();
        }
    }
}

// ---------------------------------------------------------------------------
// The audio side
// ---------------------------------------------------------------------------

/// What the audio callback reads: the current utterance's WAV stream.
struct Stream {
    pipe: Option<ChildStdout>,
    generation: u64,
    /// Header bytes still to skip.
    header_left: usize,
    /// The first byte of a sample split between two reads.
    odd: Option<u8>,
    ui: Option<UiThread>,
}

static STREAM: Mutex<Stream> = Mutex::new(Stream {
    pipe: None,
    generation: 0,
    header_left: 0,
    odd: None,
    ui: None,
});

fn lock_stream() -> MutexGuard<'static, Stream> {
    STREAM.lock().unwrap_or_else(PoisonError::into_inner)
}

fn stream_start(pipe: ChildStdout, generation: u64, ui: UiThread) {
    let mut s = lock_stream();
    s.pipe = Some(pipe);
    s.generation = generation;
    s.header_left = WAV_HEADER_LEN;
    s.odd = None;
    s.ui = Some(ui);
}

fn stream_stop() {
    let mut s = lock_stream();
    s.pipe = None;
    s.odd = None;
}

/// The device callback (interleaved stereo S16 at [`RATE`]): what espeak
/// wrote so far, mono samples doubled, silence for the rest. At the end of
/// the stream it posts [`on_finished`] to the UI thread; with no stream it
/// pauses the device. Never blocks: the pipe is non-blocking and the UI
/// thread holding the lock means a silent chunk.
pub(crate) fn mix(out: &mut [u8]) -> bool {
    out.fill(0);
    let Ok(mut guard) = STREAM.try_lock() else {
        return true;
    };
    let s = &mut *guard;
    let Some(pipe) = s.pipe.as_mut() else {
        return false;
    };
    let mono_len = out.len() / 4 * 2;
    let mut got = 0;
    if let Some(b) = s.odd.take() {
        out[0] = b;
        got = 1;
    }
    let mut ended = false;
    while got < mono_len {
        match pipe.read(&mut out[got..mono_len]) {
            Ok(0) => {
                ended = true;
                break;
            }
            Ok(n) => {
                let skip = n.min(s.header_left);
                s.header_left -= skip;
                if skip > 0 {
                    out.copy_within(got + skip..got + n, got);
                }
                got += n - skip;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            // WouldBlock: espeak has not written more yet
            Err(_) => break,
        }
    }
    if got % 2 == 1 {
        got -= 1;
        s.odd = Some(out[got]);
    }
    out[got..].fill(0);
    // mono to stereo, in place from the end
    for i in (0..got / 2).rev() {
        let (lo, hi) = (out[2 * i], out[2 * i + 1]);
        out[4 * i..4 * i + 4].copy_from_slice(&[lo, hi, lo, hi]);
    }
    if ended {
        s.pipe = None;
        let generation = s.generation;
        if let Some(ui) = &s.ui {
            ui.post(move || on_finished(generation));
        }
    }
    true
}

/// The output the reader plays on.
mod output {
    #[cfg(not(all(feature = "sdl", not(test))))]
    pub use native::Output;
    #[cfg(all(feature = "sdl", not(test)))]
    pub use sdl::Output;

    #[cfg(not(all(feature = "sdl", not(test))))]
    mod native {
        use crate::core::audio::{self, AUDIO_S16, AudioDevice, AudioSpec};

        /// A client of [`audio::open_audio`]'s output (the shared output on
        /// MiSTer and ALSA; the test device in tests).
        pub struct Output(Box<dyn AudioDevice>);

        impl Output {
            pub fn open() -> Result<Self, String> {
                let spec = AudioSpec {
                    freq: super::super::RATE,
                    format: AUDIO_S16,
                    channels: 2,
                    samples: super::super::DEVICE_SAMPLES,
                    ..AudioSpec::default()
                };
                audio::open_audio(&spec, super::super::mix).map(Self)
            }

            pub fn resume(&mut self) {
                self.0.pause(false);
            }
        }
    }

    #[cfg(all(feature = "sdl", not(test)))]
    mod sdl {
        use std::ffi::{CStr, c_int, c_void};

        use sdl2::sys;

        unsafe extern "C" fn callback(_userdata: *mut c_void, stream: *mut u8, len: c_int) {
            if stream.is_null() || len <= 0 {
                return;
            }
            // SAFETY: SDL hands a buffer of `len` writable bytes.
            let buf = unsafe { std::slice::from_raw_parts_mut(stream, len as usize) };
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if !super::super::mix(buf) {
                    buf.fill(0);
                }
            }));
        }

        /// An SDL audio device of its own (not the legacy device 1 that
        /// `AudioManager` uses). SDL keeps calling a paused device's thread,
        /// so the reader closes it after each utterance.
        pub struct Output(sys::SDL_AudioDeviceID);

        impl Output {
            pub fn open() -> Result<Self, String> {
                // SAFETY: plain SDL calls; the subsystem is reference counted.
                unsafe {
                    if sys::SDL_InitSubSystem(sys::SDL_INIT_AUDIO) != 0 {
                        return Err(CStr::from_ptr(sys::SDL_GetError())
                            .to_string_lossy()
                            .into_owned());
                    }
                    let spec = sys::SDL_AudioSpec {
                        freq: super::super::RATE,
                        format: crate::core::audio::AUDIO_S16 as sys::SDL_AudioFormat,
                        channels: 2,
                        silence: 0,
                        samples: super::super::DEVICE_SAMPLES,
                        padding: 0,
                        size: 0,
                        callback: Some(callback),
                        userdata: std::ptr::null_mut(),
                    };
                    let id = sys::SDL_OpenAudioDevice(
                        std::ptr::null(),
                        0,
                        &spec,
                        std::ptr::null_mut(),
                        0,
                    );
                    if id == 0 {
                        let e = CStr::from_ptr(sys::SDL_GetError())
                            .to_string_lossy()
                            .into_owned();
                        sys::SDL_QuitSubSystem(sys::SDL_INIT_AUDIO);
                        return Err(e);
                    }
                    Ok(Self(id))
                }
            }

            pub fn resume(&mut self) {
                // SAFETY: plain SDL call on the device opened above.
                unsafe { sys::SDL_PauseAudioDevice(self.0, 0) };
            }
        }

        impl Drop for Output {
            fn drop(&mut self) {
                // SAFETY: closes the device opened above (waits for its
                // callback).
                unsafe {
                    sys::SDL_CloseAudioDevice(self.0);
                    sys::SDL_QuitSubSystem(sys::SDL_INIT_AUDIO);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Test support
// ---------------------------------------------------------------------------

/// Test helpers: a reader that records what it is asked to say.
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Turns the reader on with the recording backend (or with `program`
    /// standing for espeak), forgetting what was said before.
    pub(crate) fn start(program: Option<PathBuf>) {
        shutdown();
        PROGRAM.with(|p| *p.borrow_mut() = program);
        SPOKEN.with(|s| s.borrow_mut().clear());
        assert!(enable(true, false));
    }

    /// Turns the reader off, as on a system without espeak.
    pub(crate) fn uninstall() {
        shutdown();
        PROGRAM.with(|p| *p.borrow_mut() = Some(PathBuf::from("/nonexistent/espeak-ng")));
        SPOKEN.with(|s| s.borrow_mut().clear());
    }

    /// What was said since the last call: `(text, expand)`, a [`stop`] as
    /// `("", false)`.
    pub(crate) fn take_spoken() -> Vec<(String, bool)> {
        SPOKEN.with(|s| std::mem::take(&mut *s.borrow_mut()))
    }

    /// The texts said since the last call.
    pub(crate) fn take_texts() -> Vec<String> {
        take_spoken().into_iter().map(|(t, _)| t).collect()
    }

    /// Turns the reader off and forgets the test program.
    pub(crate) fn finish() {
        shutdown();
        PROGRAM.with(|p| *p.borrow_mut() = None);
        SPOKEN.with(|s| s.borrow_mut().clear());
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use crate::core::audio::{self, AudioDevice, AudioSpec, AudioStatus, MixCallback};
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    #[test]
    fn off_by_default_and_silent() {
        let _lock = crate::core::test_lock::lock();
        shutdown();
        assert!(!is_enabled());
        say("NOTHING", false);
        stop();
        assert!(take_spoken().is_empty());
        assert!(READER.with(|r| r.borrow().is_none()));
    }

    #[test]
    fn records_interruptions_and_appends() {
        let _lock = crate::core::test_lock::lock();
        start(None);
        say("SUPER MARIO", false);
        say("A plumber saves a princess.", true);
        say("", true);
        say("\u{F028}", true);
        say("\u{F028} SONG", true);
        stop();
        assert_eq!(
            take_spoken(),
            [
                ("SUPER MARIO".to_owned(), false),
                ("A plumber saves a princess.".to_owned(), true),
                ("SONG".to_owned(), true),
                (String::new(), false),
            ]
        );
        finish();
    }

    #[test]
    fn a_masked_password_is_said_as_password() {
        let _lock = crate::core::test_lock::lock();
        start(None);
        say("*********", false);
        say("\u{2022}\u{2022}\u{2022}", true);
        say(" \u{2022} ", true);
        // not masks: said as they are
        say("*", true);
        say("**", true);
        say("A\u{2022}B", true);
        assert_eq!(
            take_texts(),
            ["PASSWORD", "PASSWORD", "PASSWORD", "*", "**", "A\u{2022}B"]
        );
        finish();
    }

    #[test]
    fn a_repeated_text_is_not_restarted() {
        let _lock = crate::core::test_lock::lock();
        start(None);
        // key press, then release: the same game twice
        say("SONIC", false);
        say("A hedgehog.", true);
        window::flush_deferred();
        say("SONIC", false);
        say("A hedgehog.", true);
        window::flush_deferred();
        // the next event's toast is said
        say("TOAST", true);
        window::flush_deferred();
        assert_eq!(
            take_spoken(),
            [
                ("SONIC".to_owned(), false),
                ("A hedgehog.".to_owned(), true),
                ("TOAST".to_owned(), true),
            ]
        );
        // said again once stopped
        stop();
        say("SONIC", false);
        assert_eq!(
            take_spoken(),
            [(String::new(), false), ("SONIC".to_owned(), false)]
        );
        window::flush_deferred();
        finish();
    }

    #[test]
    fn toggle_announces_and_turns_off() {
        let _lock = crate::core::test_lock::lock();
        start(None);
        assert!(!toggle());
        assert!(!is_enabled());
        assert_eq!(take_texts(), ["SCREEN READER DISABLED"]);
        assert!(READER.with(|r| r.borrow().is_none()));
        // turning it on again (recording backend: always available)
        assert!(toggle());
        assert_eq!(take_texts(), ["SCREEN READER ENABLED"]);
        // startup: not announced
        shutdown();
        assert!(enable(true, false));
        assert!(take_texts().is_empty());
        finish();
    }

    #[test]
    fn without_espeak_the_user_is_told_and_tts_stays_off() {
        use crate::core::guis::gui_msg_box::GuiMsgBox;
        let _lock = crate::core::test_lock::lock();
        crate::core::components::test_util::screen();
        uninstall();
        settings::set_bool("TTS", true);
        assert!(!set_from_user(true));
        assert!(!is_enabled());
        assert!(!settings::get_bool("TTS"));
        let top = window::peek_gui().expect("message box");
        let text = top
            .borrow()
            .as_any()
            .downcast_ref::<GuiMsgBox>()
            .expect("message box")
            .msg()
            .borrow()
            .text()
            .to_owned();
        assert!(text.contains("ESPEAK-NG"), "{text}");
        window::remove_gui(top.borrow().id());
        window::flush_deferred();
        // available: on, saved, announced
        start(None);
        shutdown();
        assert!(set_from_user(true));
        assert!(settings::get_bool("TTS"));
        assert_eq!(take_texts(), ["SCREEN READER ENABLED"]);
        assert!(!set_from_user(false));
        assert!(!settings::get_bool("TTS"));
        finish();
    }

    #[test]
    fn voices_follow_the_ui_language() {
        assert_eq!(voice_for_language("en_US"), "en");
        assert_eq!(voice_for_language(""), "en");
        assert_eq!(voice_for_language("en_GB"), "en-gb");
        assert_eq!(voice_for_language("fr_FR"), "fr");
        assert_eq!(voice_for_language("fr"), "fr");
        assert_eq!(voice_for_language("de"), "de");
        assert_eq!(voice_for_language("es_MX"), "es-mx");
        assert_eq!(voice_for_language("es"), "es");
        assert_eq!(voice_for_language("pt_BR"), "pt-br");
        assert_eq!(voice_for_language("pt_PT"), "pt-pt");
        assert_eq!(voice_for_language("zh_TW"), "zh");
        assert_eq!(voice_for_language("zh_CN"), "zh");
        assert_eq!(voice_for_language("nn_NO"), "nb");
        assert_eq!(voice_for_language("nb_NO"), "nb");
        assert_eq!(voice_for_language("ja_JP"), "ja");
        assert_eq!(voice_for_language("uk_UA"), "uk");
        // no espeak voice: English, as Batocera's default voice
        assert_eq!(voice_for_language("gl_ES"), "en");
        assert_eq!(voice_for_language("oc_FR"), "en");
    }

    #[test]
    fn program_lookup_prefers_espeak_ng_then_data_next_to_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(b.join("espeak-ng-data")).unwrap();
        let exe = |p: &Path| {
            std::fs::write(p, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let dirs = [a.clone(), b.clone()];
        assert_eq!(find_program_in(&dirs), None);
        // not executable: ignored
        std::fs::write(a.join("espeak-ng"), "").unwrap();
        assert_eq!(find_program_in(&dirs), None);
        exe(&a.join("espeak"));
        assert_eq!(find_program_in(&dirs), Some((a.join("espeak"), None)));
        // espeak-ng anywhere wins, with its data folder
        exe(&b.join("espeak-ng"));
        assert_eq!(
            find_program_in(&dirs),
            Some((b.join("espeak-ng"), Some(b.clone())))
        );
    }

    // -- the process and audio side, with a fake espeak ----------------------

    static PAUSED: AtomicBool = AtomicBool::new(true);
    static CALLBACK: Mutex<Option<MixCallback>> = Mutex::new(None);

    struct FakeDevice;
    impl AudioDevice for FakeDevice {
        fn pause(&mut self, pause_on: bool) {
            PAUSED.store(pause_on, Ordering::SeqCst);
        }
        fn status(&self) -> AudioStatus {
            AudioStatus::Playing
        }
    }
    impl Drop for FakeDevice {
        fn drop(&mut self) {
            *CALLBACK.lock().unwrap() = None;
        }
    }
    fn open_fake(spec: &AudioSpec, cb: MixCallback) -> Result<Box<dyn AudioDevice>, String> {
        assert_eq!((spec.freq, spec.channels), (RATE, 2));
        *CALLBACK.lock().unwrap() = Some(cb);
        PAUSED.store(true, Ordering::SeqCst);
        Ok(Box::new(FakeDevice))
    }

    /// A fake espeak: logs its voice and its text, then writes a WAV
    /// header and the text's bytes as samples.
    fn fake_espeak(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("espeak-ng");
        std::fs::write(
            &path,
            "#!/bin/sh\n\
             dir=$(dirname \"$0\")\n\
             echo \"start $4\" >> \"$dir/log\"\n\
             text=$(cat)\n\
             echo \"say $text\" >> \"$dir/log\"\n\
             printf 'RIFF0000WAVEfmt 00000000000000000000data0000'\n\
             printf '%s' \"$text\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn log_lines(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Pulls the device until the utterance's end is posted; returns the
    /// left channel's bytes.
    fn play_to_end() -> Vec<u8> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut left = Vec::new();
        loop {
            let cb = CALLBACK.lock().unwrap().expect("output open");
            let mut buf = vec![0x55u8; 64];
            let more = cb(&mut buf);
            for f in buf.as_chunks::<4>().0 {
                assert_eq!(f[..2], f[2..], "both channels");
                left.extend_from_slice(&f[..2]);
            }
            if let Some(mut posted) = window::take_posted() {
                window::process_posted_functions(&mut posted);
                return left;
            }
            assert!(more, "paused before the end");
            assert!(Instant::now() < deadline, "no end of stream");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn samples_text(left: &[u8]) -> String {
        String::from_utf8_lossy(left)
            .trim_end_matches('\0')
            .replace('\0', "")
    }

    /// The fake espeak's log once `done` holds (a generous deadline: the
    /// processes are slow to start under qemu on a loaded machine).
    fn wait_for_log(dir: &Path, done: impl Fn(&[String]) -> bool) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let lines = log_lines(dir);
            if done(&lines) || Instant::now() > deadline {
                return lines;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn espeak_utterances_are_batched_interrupted_queued_and_played() {
        let _lock = crate::core::test_lock::lock();
        audio::set_device_factory(Some(open_fake));
        settings::set_string("Language", "fr_FR");
        let dir = tempfile::tempdir().unwrap();
        start(Some(fake_espeak(dir.path())));

        // an event: the name, then the description; interrupted text never
        // reaches espeak
        say("ZELDA", false);
        say("MARIO", false);
        say("A plumber.", true);
        window::flush_deferred();
        assert!(!PAUSED.load(Ordering::SeqCst), "output playing");
        // the spare was started ahead with the voice
        let spare_started = READER.with(|r| match &r.borrow().as_ref().unwrap().backend {
            Backend::Espeak(e) => e.spare.as_ref().map(|s| s.voice),
            Backend::Record => None,
        });
        assert_eq!(spare_started, Some("fr"));
        let left = play_to_end();
        assert_eq!(samples_text(&left), "MARIO\nA plumber.");
        // the next callback pauses the device, the output is closed
        assert!(CALLBACK.lock().unwrap().is_none());

        // appended while an utterance plays: said after it
        say("SYSTEM", false);
        window::flush_deferred();
        say("TOASTS", true);
        window::flush_deferred();
        assert_eq!(samples_text(&play_to_end()), "SYSTEM");
        assert_eq!(samples_text(&play_to_end()), "TOASTS");

        // interrupted: the stream is cut, the next one plays
        say("LONG TEXT", false);
        window::flush_deferred();
        say("NEXT", false);
        window::flush_deferred();
        assert_eq!(samples_text(&play_to_end()), "NEXT");

        let lines = wait_for_log(dir.path(), |lines| {
            let said = lines.join("|");
            said.contains("say MARIO|A plumber.")
                && said.contains("say SYSTEM")
                && said.contains("say TOAST")
        });
        // every process got the voice (a process killed by an interruption
        // may end before it logs its start)
        let starts: Vec<_> = lines.iter().filter(|l| l.starts_with("start")).collect();
        assert!(
            starts.len() >= 3 && starts.iter().all(|l| *l == "start fr"),
            "{lines:?}"
        );
        let said = lines.join("|");
        assert!(said.contains("say MARIO|A plumber."), "{said}");
        assert!(
            said.contains("say SYSTEM") && said.contains("say TOAST"),
            "{said}"
        );
        assert!(!said.contains("ZELDA"), "{said}");

        // a game launch: everything stops
        stop();
        READER.with(|r| match &r.borrow().as_ref().unwrap().backend {
            Backend::Espeak(e) => {
                assert!(e.current.is_none() && e.spare.is_none() && e.output.is_none());
            }
            Backend::Record => unreachable!(),
        });

        // off: announced, then everything goes once said
        assert!(!enable(false, true));
        assert!(READER.with(|r| r.borrow().is_some()));
        assert_eq!(samples_text(&play_to_end()), "SCREEN READER DISABLED");
        assert!(READER.with(|r| r.borrow().is_none()));

        finish();
        audio::set_device_factory(None);
        settings::set_string("Language", "en_US");
    }

    #[test]
    fn mix_skips_the_header_and_doubles_mono_samples() {
        let _lock = crate::core::test_lock::lock();
        let mut child = Command::new("/bin/sh")
            .args([
                "-c",
                "printf 'RIFF0000WAVEfmt 00000000000000000000data0000'; printf 'abcde'",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        child.wait().unwrap();
        stream_start(stdout, 7, window::ui_thread());
        let mut out = [0x55u8; 8];
        assert!(mix(&mut out));
        // two samples, "ab" and "cd", doubled: the header is skipped
        assert_eq!(out, *b"ababcdcd");
        assert!(window::take_posted().is_none(), "not at the end yet");
        let mut out = [0x55u8; 16];
        assert!(mix(&mut out));
        // the odd "e" is dropped at the end of the stream
        assert_eq!(out, [0; 16]);
        assert!(window::take_posted().is_some(), "end posted");
        // no stream: silence and pause
        let mut out = [0x55u8; 8];
        assert!(!mix(&mut out));
        assert_eq!(out, [0; 8]);
    }
}
