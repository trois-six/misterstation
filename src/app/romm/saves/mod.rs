//! SYNC SAVES (Batocera's `RommSaves`), on a Batocera installation only
//! (owner's decision): the save and the save states of a game of the
//! server follow the user between devices, through RomM's channels and
//! snapshots.
//!
//! A ledger remembers which snapshot the files here come from. Before a
//! launch the server's current snapshot is compared with it ([`decide`]);
//! after the game the changed files are sent, naming the snapshot they
//! build on, so that the server keeps a late one beside the current one
//! instead of replacing it: the user then chooses.
//!
//! Nothing is lost here: every file is received and checked before one is
//! replaced, after a copy of the previous ones in `save-backups` (the five
//! last by game), without which nothing is replaced.

pub mod layout;
pub mod ledger;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use self::layout::{AUTO, Layout, Local, MAX_SIZE, Part};
pub use self::ledger::Conflict;
use self::ledger::Entry;
use super::client::{Client, Error, Json};
use super::config::{self, Config};
use super::library::Key;
use crate::app::file_data::{FileDataRef, FileType};
use crate::app::scrapers::rapid_json::Value;
use crate::app::services::json::{self, Object};
use crate::core::utils::{file_system_util, time_util};
use crate::core::{installation, system_conf};

/// How long the server may take to answer before a launch; the save here
/// is used then.
const HURRY: Duration = Duration::from_secs(4);
/// The copies kept of the saves of a game.
const BACKUPS: usize = 5;
/// A launch this long after a synchronization does not make another: the
/// choice of a save state comes between them.
const CHECKED: Duration = Duration::from_secs(10);

/// One operation at a time: two of the same game would each undo the
/// other's.
static OPERATION: Mutex<()> = Mutex::new(());
static NEVER: AtomicBool = AtomicBool::new(false);
static SENDING: AtomicBool = AtomicBool::new(false);
static JUST_CHECKED: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// A game to synchronize: made on the UI thread, for any.
#[derive(Debug, Clone)]
pub struct Job {
    key: Key,
    pub name: String,
    layout: Layout,
    /// Played in RetroAchievements' hardcore mode.
    pub hardcore: bool,
}

/// What a launch is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Ready,
    /// The server was not reached: the files here are used.
    Offline,
    /// The user chooses; the date of the files here.
    Conflict(Conflict, String),
    /// The files here are used.
    Failed(String),
}

/// The answer to a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// The server's; the ones here are copied first.
    Server,
    /// The ones here; the server's stay in its history.
    Local,
    /// The ones here go on in a channel of their own.
    Both,
    /// The ones here replace a save made in hardcore mode.
    ReplaceHardcore,
}

/// What to do of the files here and of the server's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Nothing,
    Send,
    Receive,
    /// The same on both sides: only remembered.
    Adopt,
    Conflict,
}

/// The files here come from snapshot `entry.held`, `current` is the
/// server's (0 for none). No file here is not a change: it is received
/// again, never sent.
pub fn decide(entry: &Entry, current: i64, current_print: &str, local: Option<&str>) -> Action {
    let Some(local) = local else {
        return match current {
            0 => Action::Nothing,
            c if entry.by_choice && entry.held != c && entry.held != 0 => Action::Nothing,
            _ => Action::Receive,
        };
    };
    let changed = local != entry.held_print;
    match (entry.held, current) {
        (_, 0) => Action::Send,
        (0, _) if local == current_print => Action::Adopt,
        (0, _) => Action::Conflict,
        (held, current) if held == current || entry.by_choice => {
            if changed {
                Action::Send
            } else {
                Action::Nothing
            }
        }
        // (the same files reached the server another way)
        _ if local == current_print => Action::Adopt,
        _ if changed => Action::Conflict,
        _ => Action::Receive,
    }
}

// The server ------------------------------------------------------------------

/// A file of a snapshot.
#[derive(Debug, Clone, Default)]
struct Remote {
    hash: String,
    path: String,
    name: String,
    shape: String,
    screenshot: String,
}

impl Remote {
    fn parse(v: &Value) -> Self {
        Self {
            hash: v.text("content_hash").to_lowercase(),
            path: v.text("download_path"),
            name: v.text("file_name"),
            shape: v.text("shape"),
            screenshot: v.get("screenshot").text("download_path"),
        }
    }
}

/// A snapshot of the server.
#[derive(Debug, Clone, Default)]
struct Snapshot {
    id: i64,
    device: String,
    date: String,
    /// It has no state then.
    hardcore: bool,
    save: Option<Remote>,
    /// The ones of this core.
    states: BTreeMap<String, Remote>,
    /// The hashes of the states of every core.
    hashes: BTreeSet<String>,
}

impl Snapshot {
    fn parse(v: &Value, layout: &Layout) -> Self {
        let mut s = Self {
            id: v.integer("id", 0),
            device: v.get("device").text("name"),
            date: v.text("created_at"),
            hardcore: v.boolean("is_hardcore", false),
            save: v
                .get("save")
                .is_object()
                .then(|| Remote::parse(v.get("save"))),
            ..Self::default()
        };
        let mut other_name = BTreeMap::new();
        for (core, slots) in v.get("states").members() {
            for (slot, file) in slots.members().filter(|(_, f)| f.is_object()) {
                let file = Remote::parse(file);
                s.hashes.insert(file.hash.clone());
                let slot = String::from_utf8_lossy(slot).into_owned();
                if core == layout.bank.as_bytes() {
                    s.states.insert(slot, file);
                } else if !layout.bank_alias.is_empty() && core == layout.bank_alias.as_bytes() {
                    other_name.insert(slot, file);
                }
            }
        }
        if s.states.is_empty() {
            s.states = other_name;
        }
        // (a layout without states neither compares nor removes them)
        if layout.states.is_none() {
            s.states.clear();
        }
        s
    }

    /// [`Local::print`] of its files.
    fn print(&self, layout: &Layout) -> String {
        let save = self.save.as_ref().filter(|_| layout.save.is_some());
        layout::print_of(
            save.map_or("", |s| &s.hash),
            self.states.iter().map(|(s, f)| (&s[..], &f.hash[..])),
        )
    }
}

/// The channel of a game.
#[derive(Debug, Default)]
struct Channel {
    id: String,
    current: Snapshot,
    /// The names already taken by this user.
    labels: BTreeSet<String>,
}

/// How sending ended.
#[derive(Debug)]
enum Sent {
    Done {
        id: i64,
        save_refused: bool,
    },
    /// Kept beside the current one, which another device sent.
    Beside(Box<Snapshot>),
    Hardcore,
}

struct Request<'a> {
    channel: &'a str,
    label: &'a str,
    /// The current snapshot it replaces, and the one it was made from; 0
    /// for none.
    expected: i64,
    parent: i64,
    hardcore: bool,
    replace_hardcore: bool,
    /// What the server has already.
    current: Option<&'a Snapshot>,
}

/// The parts of a form.
struct Form {
    boundary: String,
    body: Vec<u8>,
}

impl Form {
    fn new() -> Self {
        Self {
            boundary: format!("----misterstation{:032x}", rand::random::<u128>()),
            body: Vec::new(),
        }
    }

    fn head(&mut self, disposition: &str) {
        let head = format!(
            "--{}\r\nContent-Disposition: form-data; {disposition}\r\n",
            self.boundary
        );
        self.body.extend(head.as_bytes());
    }

    fn field(&mut self, name: &str, value: &str) {
        self.head(&format!("name=\"{name}\""));
        self.body.extend(format!("\r\n{value}\r\n").as_bytes());
    }

    fn file(&mut self, name: &str, file_name: &str, data: &[u8]) {
        // (as browsers escape them)
        let file_name = file_name
            .replace('"', "%22")
            .replace('\r', "%0D")
            .replace('\n', "%0A");
        self.head(&format!("name=\"{name}\"; filename=\"{file_name}\""));
        self.body
            .extend(b"Content-Type: application/octet-stream\r\n\r\n");
        self.body.extend(data);
        self.body.extend(b"\r\n");
    }

    fn finish(mut self) -> (String, Vec<u8>) {
        self.body
            .extend(format!("--{}--\r\n", self.boundary).as_bytes());
        (
            format!("multipart/form-data; boundary={}", self.boundary),
            self.body,
        )
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn storage(e: &std::io::Error) -> Error {
    Error::Storage(e.to_string())
}

/// A synchronization of a job.
struct Session<'a> {
    job: &'a Job,
    config: Config,
    client: Client,
    file_id: u32,
}

impl<'a> Session<'a> {
    /// `None` for a game the server does not have.
    fn new(job: &'a Job) -> Option<Self> {
        let known = job.key.find()?;
        (known.record.file_id > 0).then(|| Self {
            job,
            client: Client::of(&known.config),
            config: known.config,
            file_id: known.record.file_id,
        })
    }

    fn path(&self) -> &str {
        self.job.key.path()
    }

    fn entry(&self) -> Entry {
        ledger::get(&self.config.url, self.path())
    }

    fn put(&self, entry: &Entry) {
        ledger::put(&self.config.url, self.path(), entry);
    }

    fn channel(&self, client: &Client, label: &str) -> Result<Channel, Error> {
        let answer = client.get(
            &format!("/api/channels?rom_file_id={}", self.file_id),
            &NEVER,
        )?;
        if !answer.is_array() {
            return Err(Error::Invalid);
        }
        let mut channel = Channel::default();
        for c in answer.items().iter().filter(|c| c.boolean("is_own", false)) {
            let name = c.text("label");
            if name == label && channel.id.is_empty() {
                channel.id = c.text("id");
                channel.current = Snapshot::parse(c.get("current"), &self.job.layout);
            }
            channel.labels.insert(name);
        }
        Ok(channel)
    }

    fn manifest(&self, local: &Local, r: &Request<'_>, save: bool, states: bool) -> String {
        let layout = &self.job.layout;
        let id = |n: i64| {
            if n > 0 {
                n.to_string()
            } else {
                "null".to_owned()
            }
        };
        let mut out = String::new();
        let mut o = Object::begin(&mut out);
        o.int("rom_file_id", i64::from(self.file_id));
        if r.channel.is_empty() {
            o.string("label", r.label);
        } else {
            o.string("channel_id", r.channel);
        }
        o.raw("expected_current_id", &id(r.expected))
            .raw("parent_snapshot_id", &id(r.parent));
        // what is left out is the parent's
        if save {
            let mut text = String::new();
            let mut s = Object::begin(&mut text);
            s.string("hash", &local.hash)
                .string("shape", local.shape)
                .string("format", "native");
            s.end();
            o.raw("save", &text);
        }
        if states {
            let mut slots = String::new();
            let mut s = Object::begin(&mut slots);
            for (slot, state) in &local.states {
                s.string(slot, &state.hash);
            }
            s.end();
            o.raw(
                "states",
                &format!("{{{}:{slots}}}", json::string(&layout.bank)),
            );
        }
        o.bool("is_hardcore", r.hardcore)
            .bool("approve_hardcore_downgrade", r.replace_hardcore)
            .string("emulator", &layout.emulator);
        if !layout.core.is_empty() {
            let core = if layout.emulator == "libretro" {
                &layout.bank
            } else {
                &layout.core
            };
            o.string("core", core);
        }
        o.end();
        out
    }

    /// Sends the files here as a new snapshot.
    fn send(&self, local: &Local, r: &Request<'_>) -> Result<Sent, Error> {
        let layout = &self.job.layout;
        let known = |hash: &str, r: &Request<'_>| {
            r.current.is_some_and(|c| {
                c.hashes.contains(hash) || c.save.as_ref().is_some_and(|s| s.hash == hash)
            })
        };
        let mut save = local.has_save();
        // no state here while the server has some: they were deleted
        let states = !r.hardcore
            && layout.states.is_some()
            && (!local.states.is_empty() || r.current.is_some_and(|c| !c.states.is_empty()));
        let packed = if save {
            local.pack().map_err(|e| storage(&e))?
        } else {
            Vec::new()
        };
        let mut everything = r.current.is_none();
        let mut save_refused = false;
        loop {
            let mut form = Form::new();
            form.field("manifest", &self.manifest(local, r, save, states));
            if save && (everything || !known(&local.hash, r)) {
                let name = if local.shape == "SINGLE" {
                    local.files[0].0.clone()
                } else {
                    format!(
                        "{}.zip",
                        super::names::stem(&file_name(Path::new(self.path())))
                    )
                };
                form.file("save", &name, &packed);
            }
            if states {
                for (slot, state) in &local.states {
                    if !everything && known(&state.hash, r) {
                        continue;
                    }
                    let field = format!("state:{}:{slot}", layout.bank);
                    let data = layout::read_file(&state.path).map_err(|e| storage(&e))?;
                    form.file(&field, &file_name(&state.path), &data);
                    if let Some(shot) = &state.screenshot
                        && let Ok(data) = layout::read_file(shot)
                    {
                        form.file(&format!("{field}:screenshot"), &file_name(shot), &data);
                    }
                    if form.body.len() as u64 > MAX_SIZE {
                        return Err(Error::Storage("the save states are too large".to_owned()));
                    }
                }
            }
            let (kind, body) = form.finish();
            let (code, answer) = self
                .client
                .post_any("/api/snapshots", &kind, &body, &NEVER)?;
            match code {
                200 | 201 => {
                    return match answer.integer("id", 0) {
                        id if id > 0 => Ok(Sent::Done { id, save_refused }),
                        _ => Err(Error::Invalid),
                    };
                }
                // it lacks one it was thought to have
                400 if answer.has_member("missing") && !everything => everything = true,
                409 if answer.boolean("hardcore_downgrade", false) => return Ok(Sent::Hardcore),
                409 if answer.is_object() => {
                    let current = Snapshot::parse(answer.get("current"), layout);
                    return Ok(Sent::Beside(Box::new(current)));
                }
                // its hash of the save is another: the states go alone
                422 if save && states && detail(&answer).contains("save does not hash") => {
                    log::error!("RomM: save of {} refused: {}", self.path(), detail(&answer));
                    save = false;
                    save_refused = true;
                }
                _ => return Err(Error::Http(code, detail(&answer))),
            }
        }
    }

    /// Receives snapshot `id` in the place of the files here.
    fn receive(&self, id: i64, entry: &mut Entry) -> Result<(), Error> {
        let layout = &self.job.layout;
        let url = format!("/api/snapshots/{id}");
        let answer = match self.client.get(&format!("{url}?hold=true"), &NEVER) {
            // a token without a device
            Err(Error::Http(400 | 403, _)) => self.client.get(&url, &NEVER),
            other => other,
        }?;
        let snapshot = Snapshot::parse(&answer, layout);
        if snapshot.id <= 0 {
            return Err(Error::Invalid);
        }
        let before = Local::read(layout).map_err(|e| storage(&e))?;

        // everything is received and checked first
        let mut save = None;
        if let (Some(place), Some(remote)) = (&layout.save, &snapshot.save)
            && remote.hash != before.hash
        {
            save = Some((place, remote, self.fetch(remote, place.dir())?));
        }
        let mut states = Vec::new();
        let mut gone = Vec::new();
        if let Some(place) = layout.states.as_ref().filter(|_| !snapshot.hardcore) {
            for (slot, remote) in &snapshot.states {
                if before
                    .states
                    .get(slot)
                    .is_some_and(|s| s.hash == remote.hash)
                {
                    continue;
                }
                let Some(target) = layout.state_file(slot) else {
                    continue;
                };
                states.push((slot, remote, self.fetch(remote, &place.dir)?, target));
            }
            gone.extend(
                before
                    .states
                    .iter()
                    .filter(|(slot, _)| !snapshot.states.contains_key(*slot))
                    .map(|(_, s)| s),
            );
        }

        if !before.is_empty() && (save.is_some() || !states.is_empty() || !gone.is_empty()) {
            self.back_up(&before).map_err(|e| storage(&e))?;
        }

        if let Some((place, remote, part)) = save {
            layout::place_save(place, &part.0, &remote.shape, &remote.name)
                .map_err(|e| storage(&e))?;
        }
        for (slot, remote, part, target) in states {
            std::fs::rename(&part.0, &target).map_err(|e| storage(&e))?;
            let Some(shot) = layout.screenshot_file(slot) else {
                continue;
            };
            // the previous one shows another state
            let _ = std::fs::remove_file(&shot);
            if !remote.screenshot.is_empty()
                && let Ok(data) =
                    self.client
                        .get_small_file(&remote.screenshot, 16 * 1024 * 1024, &NEVER)
            {
                let _ = std::fs::write(&shot, data);
            }
        }
        for state in gone {
            let _ = std::fs::remove_file(&state.path);
            if let Some(shot) = &state.screenshot {
                let _ = std::fs::remove_file(shot);
            }
        }

        let after = Local::read(layout).map_err(|e| storage(&e))?;
        if after.auto_hash().is_empty() {
            entry.auto_from_cloud = false;
        } else if after.auto_hash() != before.auto_hash() {
            entry.auto_from_cloud = true;
            entry.auto_device.clone_from(&snapshot.device);
        }
        after.auto_hash().clone_into(&mut entry.auto_hash);
        entry.held = snapshot.id;
        entry.held_print = after.print();
        entry.held_hardcore = snapshot.hardcore;
        entry.held_save = snapshot.save.is_some();
        entry.held_device = snapshot.device;
        entry.local_hardcore = false;
        entry.by_choice = false;
        entry.dirty = false;
        entry.conflict = None;
        log::info!("RomM: save of {} received (snapshot {id})", self.path());
        Ok(())
    }

    /// Downloads `remote` beside its place, and checks it.
    fn fetch(&self, remote: &Remote, dir: &Path) -> Result<Part, Error> {
        if remote.path.is_empty() {
            return Err(Error::Invalid);
        }
        std::fs::create_dir_all(dir).map_err(|e| storage(&e))?;
        let part = Part::beside(&dir.join("part"));
        self.client
            .download(&remote.path, &part.0, 0, MAX_SIZE, &NEVER, &mut |_| {})?;
        let hash = layout::content_hash(&part.0).map_err(|e| storage(&e))?;
        if !remote.hash.is_empty() && hash != remote.hash {
            log::warn!("RomM: {} is not what the server announced", remote.name);
            return Err(Error::Invalid);
        }
        Ok(part)
    }

    /// Copies the files here to `save-backups`.
    fn back_up(&self, local: &Local) -> std::io::Result<()> {
        let root = PathBuf::from(format!(
            "{}/save-backups/{}/{}",
            config::config_dir(),
            self.job.key.system(),
            super::names::stem(&file_name(Path::new(self.path())))
        ));
        let stamp = time_util::time_to_string(time_util::now(), "%Y%m%d-%H%M%S");
        let mut dir = root.join(&stamp);
        for n in 2.. {
            if !dir.exists() {
                break;
            }
            dir = root.join(format!("{stamp}-{n}"));
        }
        std::fs::create_dir_all(&dir)?;
        local.back_up(&dir)?;

        let mut others: Vec<PathBuf> = std::fs::read_dir(&root)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && *p != dir)
            .collect();
        others.sort();
        // (never the one just made, whatever the clock says)
        for old in others.iter().rev().skip(BACKUPS - 1) {
            let _ = std::fs::remove_dir_all(old);
        }
        Ok(())
    }

    /// The files here are the ones of snapshot `id`.
    fn hold(entry: &mut Entry, id: i64, local: &Local, hardcore: bool, save_refused: bool) {
        entry.held = id;
        // refused: sent again next time
        entry.held_print = if save_refused {
            String::new()
        } else {
            local.print()
        };
        entry.held_hardcore = hardcore;
        entry.held_save = local.has_save();
        entry.held_device.clear();
        local.auto_hash().clone_into(&mut entry.auto_hash);
        entry.auto_from_cloud = false;
        entry.auto_device.clear();
        entry.local_hardcore = false;
        entry.by_choice = false;
        entry.dirty = false;
    }

    /// Whether there is something to send: a hardcore snapshot is a save
    /// alone.
    fn is_sendable(local: &Local, hardcore: bool) -> bool {
        !hardcore || local.has_save()
    }

    fn before_launch(&self) -> Check {
        let mut entry = self.entry();
        let local = match Local::read(&self.job.layout) {
            Ok(local) => local,
            Err(e) => return Check::Failed(e.to_string()),
        };
        if let Some(conflict) = &entry.conflict {
            return Check::Conflict(conflict.clone(), newest(&local));
        }

        let hurried = Client::hurried(&self.config, HURRY);
        let channel = match self.channel(&hurried, &entry.label) {
            Ok(channel) => channel,
            Err(e) if is_too_old(&e) => {
                log::warn!("RomM: this server does not keep saves");
                return Check::Ready;
            }
            Err(e) => {
                log::warn!("RomM: save of {} not checked: {}", self.path(), e.message());
                entry.launched = true;
                self.put(&entry);
                return if e.is_transient() {
                    Check::Offline
                } else {
                    Check::Failed(e.message())
                };
            }
        };
        if !channel.id.is_empty() {
            entry.channel.clone_from(&channel.id);
        }
        let current = &channel.current;
        let print = (!local.is_empty()).then(|| local.print());
        let mut conflict = None;
        let mut failure = None;
        match decide(
            &entry,
            current.id,
            &current.print(&self.job.layout),
            print.as_deref(),
        ) {
            Action::Nothing => {}
            Action::Adopt => {
                // (the server learns that this device has it)
                let url = format!("/api/snapshots/{}?hold=true", current.id);
                let _ = self.client.get(&url, &NEVER);
                Self::hold(&mut entry, current.id, &local, current.hardcore, false);
            }
            Action::Receive => {
                if let Err(e) = self.receive(current.id, &mut entry) {
                    log::warn!(
                        "RomM: save of {} not received: {}",
                        self.path(),
                        e.message()
                    );
                    failure = Some(e.message());
                }
            }
            Action::Send if !Self::is_sendable(&local, entry.local_hardcore) => {}
            Action::Send => {
                let hardcore = entry.local_hardcore;
                match self.send(
                    &local,
                    &Request {
                        channel: &entry.channel,
                        label: &entry.label,
                        expected: current.id,
                        parent: entry.held,
                        hardcore,
                        replace_hardcore: false,
                        current: (current.id > 0).then_some(current),
                    },
                ) {
                    Ok(Sent::Done { id, save_refused }) => {
                        Self::hold(&mut entry, id, &local, hardcore, save_refused);
                    }
                    Ok(Sent::Beside(other)) => conflict = Some(conflict_of(&other, false, false)),
                    Ok(Sent::Hardcore) => conflict = Some(conflict_of(current, false, true)),
                    Err(e) => {
                        log::warn!("RomM: save of {} not sent: {}", self.path(), e.message());
                        entry.dirty = true;
                    }
                }
            }
            Action::Conflict => conflict = Some(conflict_of(current, false, false)),
        }
        if let Some(conflict) = conflict {
            entry.conflict = Some(conflict.clone());
            self.put(&entry);
            return Check::Conflict(conflict, newest(&local));
        }
        entry.launched = true;
        self.put(&entry);
        failure.map_or(Check::Ready, Check::Failed)
    }

    fn after_game(&self) {
        let mut entry = self.entry();
        let local = match Local::read(&self.job.layout) {
            Ok(local) => local,
            Err(e) => {
                log::warn!("RomM: save of {} not read: {e}", self.path());
                return;
            }
        };
        entry.launched = false;
        if local.is_empty()
            || local.print() == entry.held_print
            || !Self::is_sendable(&local, self.job.hardcore)
        {
            entry.dirty = false;
            self.put(&entry);
            return;
        }

        let channel = match self.channel(&self.client, &entry.label) {
            Ok(channel) => channel,
            Err(e) if is_too_old(&e) => {
                self.put(&entry);
                return;
            }
            Err(e) => {
                self.not_sent(&mut entry, &e);
                return;
            }
        };
        if !channel.id.is_empty() {
            entry.channel.clone_from(&channel.id);
        }
        let current = &channel.current;
        let hardcore = self.job.hardcore;
        match self.send(
            &local,
            &Request {
                channel: &entry.channel,
                label: &entry.label,
                // what it was made from: a newer one stays the current one
                expected: entry.held,
                parent: entry.held,
                hardcore,
                replace_hardcore: false,
                current: (current.id > 0).then_some(current),
            },
        ) {
            Ok(Sent::Done { id, save_refused }) => {
                Self::hold(&mut entry, id, &local, hardcore, save_refused);
                log::info!("RomM: save of {} sent (snapshot {id})", self.path());
            }
            Ok(kept) => {
                entry.conflict = Some(match kept {
                    Sent::Beside(other) => conflict_of(&other, true, false),
                    _ => conflict_of(current, true, true),
                });
                entry.local_hardcore = hardcore;
                entry.dirty = false;
                log::warn!(
                    "RomM: save of {} in conflict, asked at its next launch",
                    self.path()
                );
            }
            Err(e) => {
                self.not_sent(&mut entry, &e);
                return;
            }
        }
        self.put(&entry);
    }

    fn not_sent(&self, entry: &mut Entry, e: &Error) {
        log::warn!("RomM: save of {} not sent: {}", self.path(), e.message());
        entry.dirty = true;
        entry.local_hardcore = self.job.hardcore;
        self.put(entry);
    }

    fn resolve(&self, choice: Choice) -> Result<(), Error> {
        let mut entry = self.entry();
        let local = Local::read(&self.job.layout).map_err(|e| storage(&e))?;
        let channel = self.channel(&self.client, &entry.label)?;
        if !channel.id.is_empty() {
            entry.channel.clone_from(&channel.id);
        }
        let current = &channel.current;
        let hardcore = entry.local_hardcore;
        let request = Request {
            channel: &entry.channel.clone(),
            label: &entry.label.clone(),
            expected: current.id,
            parent: entry.held,
            hardcore,
            replace_hardcore: choice == Choice::ReplaceHardcore,
            current: (current.id > 0).then_some(current),
        };
        match choice {
            Choice::Server => {
                if current.id <= 0 {
                    return Err(Error::Invalid);
                }
                let after_play = entry.conflict.as_ref().is_some_and(|c| c.after_play);
                if !after_play && !local.is_empty() && local.print() != entry.held_print {
                    // the ones here go to the server's history first, as
                    // they are kept there after a game
                    let beside = Request {
                        expected: entry.held,
                        ..request
                    };
                    if let Err(e) = self.send(&local, &beside) {
                        log::warn!("RomM: save of {} not kept: {}", self.path(), e.message());
                    }
                }
                self.receive(current.id, &mut entry)?;
            }
            Choice::Local | Choice::ReplaceHardcore => match self.send(&local, &request)? {
                Sent::Done { id, save_refused } => {
                    Self::hold(&mut entry, id, &local, hardcore, save_refused);
                }
                Sent::Hardcore => {
                    let after = entry.conflict.is_some_and(|c| c.after_play);
                    entry.conflict = Some(conflict_of(current, after, true));
                    self.put(&entry);
                    return Err(Error::Http(409, "hardcore".to_owned()));
                }
                Sent::Beside(other) => {
                    entry.conflict = Some(conflict_of(&other, true, false));
                    self.put(&entry);
                    return Err(Error::Http(409, String::new()));
                }
            },
            Choice::Both => {
                let day = time_util::time_to_string(time_util::now(), "%Y-%m-%d");
                let base = format!("{} {day}", config::device_name());
                let mut label = base.clone();
                let mut n = 2;
                while channel.labels.contains(&label) {
                    label = format!("{base} {n}");
                    n += 1;
                }
                let mut body = String::new();
                let mut o = Object::begin(&mut body);
                o.int("rom_file_id", i64::from(self.file_id))
                    .string("label", &label);
                o.end();
                let id = self.client.post("/api/channels", &body, &NEVER)?.text("id");
                if id.is_empty() {
                    return Err(Error::Invalid);
                }
                let own = Request {
                    channel: &id,
                    label: &label,
                    expected: 0,
                    current: None,
                    ..request
                };
                let Sent::Done {
                    id: snapshot,
                    save_refused,
                } = self.send(&local, &own)?
                else {
                    return Err(Error::Invalid);
                };
                Self::hold(&mut entry, snapshot, &local, hardcore, save_refused);
                entry.channel.clone_from(&id);
                entry.label.clone_from(&label);
            }
        }
        entry.conflict = None;
        self.put(&entry);
        Ok(())
    }

    /// Puts the automatic state of the held snapshot back.
    fn restore_auto(&self) -> Result<(), Error> {
        let layout = &self.job.layout;
        let answer = self
            .client
            .get(&format!("/api/snapshots/{}", self.entry().held), &NEVER)?;
        let snapshot = Snapshot::parse(&answer, layout);
        let (Some(remote), Some(place), Some(target)) = (
            snapshot.states.get(AUTO),
            &layout.states,
            layout.state_file(AUTO),
        ) else {
            return Err(Error::Invalid);
        };
        let part = self.fetch(remote, &place.dir)?;
        let local = Local::read(layout).map_err(|e| storage(&e))?;
        self.back_up(&local).map_err(|e| storage(&e))?;
        std::fs::rename(&part.0, target).map_err(|e| storage(&e))
    }
}

fn detail(answer: &Value) -> String {
    let detail = answer.get("detail");
    if detail.is_string() {
        detail.get_string().chars().take(200).collect()
    } else {
        detail.text("message")
    }
}

/// The server has no channels: a RomM older than them. (A game it does
/// not know answers 404 too, with another text.)
fn is_too_old(e: &Error) -> bool {
    matches!(e, Error::Http(404, detail) if detail == "Not Found")
}

fn conflict_of(current: &Snapshot, after_play: bool, hardcore: bool) -> Conflict {
    Conflict {
        after_play,
        hardcore,
        current: current.id,
        device: current.device.clone(),
        date: current.date.clone(),
    }
}

/// The date of the last file written.
fn newest(local: &Local) -> String {
    local
        .paths()
        .filter_map(|p| p.metadata().ok()?.modified().ok())
        .max()
        .map(|t| {
            chrono::DateTime::<chrono::Local>::from(t)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

// What the views use ----------------------------------------------------------

/// Whether the saves are synchronized.
pub fn is_enabled() -> bool {
    if !installation::is_batocera() || !config::is_enabled() {
        return false;
    }
    let config = Config::load();
    config.is_usable() && config.follow.saves
}

/// The job of `game`; `None` when its saves are not synchronized.
pub fn job(game: &FileDataRef) -> Option<Job> {
    if !is_enabled() || game.get_type() != FileType::Game || game.is_remote() {
        return None;
    }
    let source = game.get_source_file_data();
    Some(Job {
        key: Key::of(game),
        name: source.get_name(),
        layout: Layout::of(game)?,
        hardcore: is_hardcore(game),
    })
}

/// Whether RetroAchievements plays `game` in hardcore mode.
fn is_hardcore(game: &FileDataRef) -> bool {
    system_conf::get_bool("global.retroachievements", false)
        && matches!(
            game.get_current_game_setting("retroachievements.hardcore")
                .to_lowercase()
                .as_str(),
            "1" | "true" | "on" | "enabled"
        )
        && game.has_cheevos()
}

fn operation() -> std::sync::MutexGuard<'static, ()> {
    OPERATION.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Before a launch, on a worker thread.
pub fn before_launch(job: &Job) -> Check {
    let _one = operation();
    Session::new(job).map_or(Check::Ready, |s| s.before_launch())
}

/// After the game, on a worker thread.
pub fn after_game(job: &Job) {
    let _one = operation();
    if let Some(s) = Session::new(job) {
        s.after_game();
    }
}

/// The user's answer to a conflict, on a worker thread.
pub fn resolve(job: &Job, choice: Choice) -> Result<(), Error> {
    let _one = operation();
    Session::new(job).ok_or(Error::Invalid)?.resolve(choice)
}

/// [`after_game`] once the automatic state another device made is back.
pub fn restore_auto_then_send(job: &Job) {
    let _one = operation();
    let Some(s) = Session::new(job) else { return };
    if let Err(e) = s.restore_auto() {
        log::warn!("RomM: state of {} not restored: {}", s.path(), e.message());
    }
    s.after_game();
}

/// The device whose automatic state the game just replaced without having
/// started from it (`Some("")`: unknown).
pub fn replaced_auto(job: &Job) -> Option<String> {
    let entry = ledger::get(&Config::load().url, job.key.path());
    if !entry.auto_from_cloud || entry.auto_hash.is_empty() {
        return None;
    }
    let path = job.layout.state_file(AUTO)?;
    let now = layout::content_hash(&path).ok()?;
    (now != entry.auto_hash).then_some(entry.auto_device)
}

/// The device that made, outside hardcore mode, the save a hardcore launch
/// of `job` goes on with (`Some("")`: this one).
pub fn softcore_save(job: &Job) -> Option<String> {
    if !job.hardcore || job.layout.save.is_none() {
        return None;
    }
    let entry = ledger::get(&Config::load().url, job.key.path());
    (entry.held > 0 && !entry.held_hardcore && entry.held_save).then_some(entry.held_device)
}

/// The game at `path` was just synchronized.
pub fn mark_checked(job: &Job) {
    let mut last = JUST_CHECKED.lock().unwrap_or_else(PoisonError::into_inner);
    *last = Some((job.key.path().to_owned(), Instant::now()));
}

pub fn is_checked(job: &Job) -> bool {
    JUST_CHECKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|(path, at)| path == job.key.path() && at.elapsed() < CHECKED)
}

/// Sends the saves of the games played while the server was away; on the
/// UI thread, after a synchronization the server answered.
pub fn send_waiting() {
    if !is_enabled() || SENDING.load(Ordering::Relaxed) {
        return;
    }
    let paths = ledger::waiting(&Config::load().url);
    let jobs: Vec<Job> = paths
        .iter()
        .filter_map(|path| {
            crate::app::system_data::system_vector()
                .iter()
                .filter(|s| s.is_game_system() && !s.is_collection())
                .flat_map(|s| {
                    s.get_root_folder()
                        .get_files_recursive(FileType::Game.mask(), false)
                })
                .find(|g| g.get_path() == path)
        })
        .filter_map(|game| job(&game))
        .collect();
    if jobs.is_empty() {
        return;
    }
    SENDING.store(true, Ordering::Relaxed);
    crate::app::guis::gui_loading::run_in_background(move || {
        for job in &jobs {
            after_game(job);
        }
        SENDING.store(false, Ordering::Relaxed);
    });
}

/// Keeps the file system's cached answers true after files were placed.
pub fn refresh_states() {
    file_system_util::reset_directory_cache();
    file_system_util::reset_exists_cache();
    crate::app::save_states::forget_files();
}

#[cfg(test)]
pub(crate) mod tests;
