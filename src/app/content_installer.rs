//! Batocera's background content installer (`ContentInstaller`, feature
//! A13 of the Batocera inventory) and the theme catalog it installs from
//! (`ApiSystem`'s theme functions, feature W7), re-implemented from their
//! behavior. Not part of RetroPie ES.
//!
//! [`enqueue`] adds a theme to install, update or remove to a queue. One
//! worker thread takes the queue in order, shows a progress card
//! ("DOWNLOADING 1/2", the step, a bar) and a toast when each item is
//! done, and tells the open screens on the UI thread
//! ([`register_notify`]). An item already queued or in progress is not
//! queued twice.
//!
//! # Themes
//!
//! The catalog is Batocera's public theme list
//! (`https://updates.batocera.org/themes.json`, or the `global.themes.url`
//! / `global.updates.url` system keys): for each theme its name, GitHub
//! repository, author, size, last update and screenshot. Installing
//! downloads the repository's `archive/<default branch>.zip` (the branch
//! and the size asked from GitHub's API when the list has no size),
//! extracts it and moves its folder into the user's theme folder (ES's
//! `~/.emulationstation/themes`; on MiSTer `HOME` is on the SD card, so
//! `/media/fat/misterstation/.emulationstation/themes`), named after the
//! repository: the layout ES reads theme sets from.
//!
//! Work files go to `<themes>/.tmp`, on the same storage as the themes
//! (never `/tmp`, which is RAM on MiSTer): the zip streams there through
//! `HttpReq` (`.tmp` file renamed once complete), then is extracted next
//! to it. An existing theme is replaced only once the new one is
//! complete: renamed away, the new folder renamed in, the old one deleted
//! (Batocera deletes the old theme first, so a failed update loses it).
//! A removal renames the theme into `.tmp` first, so it disappears at
//! once and a crash leaves no half-deleted theme.
//!
//! Free space is checked before the download (twice the announced size:
//! the zip and its files) and before the extraction (the extracted size,
//! read from the zip), with a margin, so a full SD card fails the install
//! instead of filling up.
//!
//! # Cost
//!
//! Nothing exists until the first [`enqueue`]: no thread, no allocation
//! but the empty queue's static. While the queue is not empty: one worker
//! thread (blocked on its transfers, waking 5 times a second during a
//! download to move the bar), the transfer's own thread, a 64 KiB copy
//! buffer and the inflater's window; the zip and the extracted theme on
//! the storage (10-100 MB for most themes). The worker ends as soon as the
//! queue is empty.
//!
//! # Bezels and packages (Batocera installation)
//!
//! On a Batocera installation the queue also installs and removes the
//! bezel project's bezels (`batocera-es-thebezelproject install|remove
//! <system>`) and the content downloader's packages (`batocera-store
//! install|remove <package>`) through Batocera's scripts
//! ([`enqueue_script`]): the script's output lines move the card (a line
//! `<text> >>> <percent>` sets the bar, another line hides it), its exit
//! code decides the toast. The script's pipe is read as it writes: the
//! worker sleeps between two lines.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::core::components::async_notification_component::AsyncNotificationHandle;
use crate::core::http_req::{HttpReq, HttpReqOptions, Status};
use crate::core::locale::{self, tr};
use crate::core::paths;
use crate::core::system_conf;
use crate::core::utils::file_system_util as fs;
use crate::core::utils::string_util;
use crate::core::utils::zip;
use crate::core::window::{self, UiThread};

#[cfg(test)]
mod tests;

/// Batocera's `ICONINDEX`: the download icon of the card and the toasts.
pub const ICONINDEX: &str = "\u{F019} ";

/// Batocera's default update server (`ApiSystem::getUpdateUrl`).
pub const DEFAULT_UPDATE_URL: &str = "https://updates.batocera.org";

/// What the storage keeps free after an install (settings, gamelists and
/// scraped media still have to be written).
pub const FREE_SPACE_MARGIN: u64 = 32 * 1024 * 1024;

/// How often the worker moves the bar of a download.
const DOWNLOAD_POLL: Duration = Duration::from_millis(200);

/// The branch downloaded when GitHub does not say (Batocera's).
const DEFAULT_BRANCH: &str = "master";

/// `ContentInstaller::ContentType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContentType {
    /// `CONTENT_THEME_INSTALL`: install or update a theme.
    ThemeInstall,
    /// `CONTENT_THEME_UNINSTALL`.
    ThemeUninstall,
    /// `CONTENT_BEZEL_INSTALL`: a system's bezels of the bezel project.
    BezelInstall,
    /// `CONTENT_BEZEL_UNINSTALL`.
    BezelUninstall,
    /// `CONTENT_STORE_INSTALL`: a package of the content downloader.
    StoreInstall,
    /// `CONTENT_STORE_UNINSTALL`.
    StoreUninstall,
    /// A game of the RomM server (`romm::queue`).
    RommGame,
    /// The media of a game of the RomM server.
    RommMedia,
}

impl ContentType {
    /// The toast after a success.
    fn success_message(self) -> &'static str {
        match self {
            Self::ThemeInstall => tr("THEME INSTALLED SUCCESSFULLY"),
            Self::ThemeUninstall => tr("THEME UNINSTALLED SUCCESSFULLY"),
            Self::BezelInstall => tr("BEZELS INSTALLED SUCCESSFULLY"),
            Self::BezelUninstall => tr("BEZELS UNINSTALLED SUCCESSFULLY"),
            Self::StoreInstall => tr("PACKAGE INSTALLED SUCCESSFULLY"),
            Self::StoreUninstall => tr("PACKAGE REMOVED SUCCESSFULLY"),
            Self::RommGame => tr("GAME DOWNLOADED"),
            Self::RommMedia => tr("MEDIA DOWNLOADED"),
        }
    }
}

/// Batocera's `BatoceraTheme`: one entry of the theme list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatoceraTheme {
    /// `theme`: the name shown.
    pub name: String,
    /// `theme_url`: the GitHub repository.
    pub url: String,
    pub author: String,
    /// `last_update`, as written in the list.
    pub last_update: String,
    /// `up_to_date`: stars (how current the theme is).
    pub up_to_date: i32,
    /// `size`, in MB (0: unknown).
    pub size: i32,
    /// The screenshot's URL.
    pub image: String,
    pub is_installed: bool,
}

impl BatoceraTheme {
    /// The folder the theme installs to: the repository's name
    /// (`getFileName(url)`).
    pub fn folder_name(&self) -> String {
        fs::get_file_name(self.url.trim_end_matches('/'))
    }
}

// ---------------------------------------------------------------------------
// The theme catalog (ApiSystem)
// ---------------------------------------------------------------------------

/// `ApiSystem::getUpdateUrl`.
pub fn get_update_url() -> String {
    let url = system_conf::get("global.updates.url");
    if url.is_empty() {
        DEFAULT_UPDATE_URL.to_owned()
    } else {
        url
    }
}

/// `ApiSystem::getThemesUrl`.
pub fn get_themes_url() -> String {
    let url = system_conf::get("global.themes.url");
    if url.is_empty() {
        get_update_url() + "/themes.json"
    } else {
        url
    }
}

/// The folders theme sets are looked for in (Batocera's list: the user's
/// and the system's theme folders of the directory layout, ES's two
/// folders), without duplicates or empty entries.
pub fn theme_folders() -> Vec<String> {
    let p = paths::get();
    let mut folders: Vec<String> = Vec::with_capacity(4);
    for f in [
        p.user_themes.clone(),
        p.themes.clone(),
        format!("{}/themes", p.user_emulation_station),
        "/etc/emulationstation/themes".to_owned(),
    ] {
        if !f.is_empty() && !folders.contains(&f) {
            folders.push(f);
        }
    }
    folders
}

/// Where themes are installed: the user's theme folder, else the
/// system's, else `~/.emulationstation/themes` (Batocera's order).
pub fn install_folder() -> String {
    let p = paths::get();
    if !p.user_themes.is_empty() {
        p.user_themes.clone()
    } else if !p.themes.is_empty() {
        p.themes.clone()
    } else {
        format!("{}/themes", p.user_emulation_station)
    }
}

/// The folders found in the theme folders (`isThemeInstalled`).
///
/// Lean: Batocera tests three paths in each of four folders for every
/// theme of the list (about 1200 `stat`s on an SD card for 100 themes);
/// here each folder is listed once.
#[derive(Debug, Clone, Default)]
pub struct InstalledThemes {
    names: HashSet<String>,
}

impl InstalledThemes {
    /// Lists `folders` (hidden entries, such as the work folder, left
    /// out).
    pub fn scan(folders: &[String]) -> Self {
        let mut names = HashSet::new();
        for folder in folders {
            let Ok(dir) = std::fs::read_dir(folder) else {
                continue;
            };
            for entry in dir.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let is_dir = match entry.file_type() {
                    Ok(t) if t.is_symlink() => entry.path().is_dir(),
                    Ok(t) => t.is_dir(),
                    Err(_) => false,
                };
                if is_dir {
                    names.insert(name);
                }
            }
        }
        Self { names }
    }

    /// `isThemeInstalled(name, url)`: a folder named after the repository
    /// (with or without `-master`) or after the theme.
    pub fn contains(&self, theme: &BatoceraTheme) -> bool {
        let folder = theme.folder_name();
        (!folder.is_empty()
            && (self.names.contains(&folder) || self.names.contains(&format!("{folder}-master"))))
            || (!theme.name.is_empty() && self.names.contains(&theme.name))
    }
}

/// `jsonString`: a string member, an int member as text, `""` otherwise.
fn json_string(value: &crate::app::scrapers::rapid_json::Value, name: &str) -> String {
    match value.find_member(name) {
        Some(v) if v.is_int() => v.get_int().to_string(),
        Some(v) if v.is_string() => v.get_string().into_owned(),
        _ => String::new(),
    }
}

/// `jsonInt`: an int member, a string member read as an integer, 0
/// otherwise.
fn json_int(value: &crate::app::scrapers::rapid_json::Value, name: &str) -> i32 {
    match value.find_member(name) {
        Some(v) if v.is_int() => v.get_int(),
        Some(v) if v.is_string() => string_util::to_integer(&v.get_string()),
        _ => 0,
    }
}

/// The themes of the list `content` downloaded from `url`
/// (`getBatoceraThemesList`), installed when found in `installed`.
pub fn parse_themes_list(
    content: &[u8],
    url: &str,
    installed: &InstalledThemes,
) -> Result<Vec<BatoceraTheme>, String> {
    use crate::app::scrapers::rapid_json::Document;

    let doc = Document::parse(content);
    if doc.has_parse_error() {
        return Err(tr("INVALID THEME LIST").to_owned());
    }
    let data = doc.root().get("data");
    if !data.is_array() {
        return Err(tr("INVALID THEME LIST").to_owned());
    }

    // getParent(url), keeping the scheme's "//"
    let base = url.rfind('/').map_or(url, |slash| &url[..slash]);
    let mut res = Vec::with_capacity(data.size());
    for i in 0..data.size() {
        let item = data.at(i);
        let mut bt = BatoceraTheme {
            name: json_string(item, "theme"),
            url: json_string(item, "theme_url"),
            author: json_string(item, "author"),
            last_update: json_string(item, "last_update"),
            up_to_date: json_int(item, "up_to_date"),
            size: json_int(item, "size"),
            ..BatoceraTheme::default()
        };
        bt.is_installed = installed.contains(&bt);

        let screenshot = json_string(item, "screenshot");
        if !screenshot.is_empty() {
            bt.image = format!("{base}/{screenshot}");
        }
        res.push(bt);
    }
    Ok(res)
}

/// `getBatoceraThemesList`: downloads the list at `url` and checks which
/// themes are in `folders`. Blocks: for a worker thread.
pub fn get_themes_list(url: &str, folders: &[String]) -> Result<Vec<BatoceraTheme>, String> {
    log::debug!("ApiSystem::getBatoceraThemesList");

    let mut req = HttpReq::with_options(url, HttpReqOptions::default());
    if !req.wait() {
        let status = req.status();
        return Err(request_error(&req, status));
    }
    let installed = InstalledThemes::scan(folders);
    parse_themes_list(req.get_content(), url, &installed)
}

/// GitHub's API address of a `https://github.com/<owner>/<repo>`
/// repository, `None` for another host.
pub fn github_api_url(url: &str) -> Option<String> {
    let repo = url.strip_prefix("https://github.com/")?;
    let repo = repo.trim_end_matches('/');
    (!repo.is_empty()).then(|| format!("https://api.github.com/repos/{repo}"))
}

/// The default branch and the size (bytes) in a GitHub repository
/// description (`size` is in KiB there).
pub fn parse_github_repository(content: &[u8]) -> (Option<String>, i64) {
    use crate::app::scrapers::rapid_json::Document;

    let doc = Document::parse(content);
    let root = doc.root();
    let branch = json_string(root, "default_branch");
    let size = i64::from(json_int(root, "size")) * 1024;
    ((!branch.is_empty()).then_some(branch), size)
}

/// `getGitRepositoryDefaultBranch` and the size asked by
/// `downloadGitRepository`: the repository's default branch (Batocera's
/// "master" when unknown) and size (0 when unknown).
///
/// Lean: one request (Batocera asks GitHub twice for the same page).
fn repository_info(url: &str) -> (String, i64, bool) {
    let Some(api) = github_api_url(url) else {
        return (DEFAULT_BRANCH.to_owned(), 0, false);
    };
    let mut req = HttpReq::with_options(&api, HttpReqOptions::default());
    if req.wait() {
        let (branch, size) = parse_github_repository(req.get_content());
        if let Some(branch) = branch {
            return (branch, size, true);
        }
        return (DEFAULT_BRANCH.to_owned(), size, false);
    }
    (DEFAULT_BRANCH.to_owned(), 0, false)
}

/// Bytes free for the user at `path` (`statvfs`), `None` when unknown.
pub fn free_space(path: &str) -> Option<u64> {
    let st = rustix::fs::statvfs(path).ok()?;
    Some(st.f_bavail * st.f_frsize)
}

/// Fails unless `needed` bytes plus the margin are free at `path` (an
/// unknown free space passes).
pub(crate) fn check_free_space(path: &str, needed: u64) -> Result<(), String> {
    let Some(free) = free_space(path) else {
        return Ok(());
    };
    if free >= needed.saturating_add(FREE_SPACE_MARGIN) {
        return Ok(());
    }
    Err(locale::fmt(
        tr("NOT ENOUGH FREE SPACE ({} MB NEEDED, {} MB FREE)"),
        &[
            &(needed + FREE_SPACE_MARGIN).div_ceil(1024 * 1024),
            &(free / (1024 * 1024)),
        ],
    ))
}

/// What a step reports: the card's text and its percent (-1: no bar).
pub type Progress<'a> = &'a dyn Fn(&str, i32);

/// The text of a failed transfer.
fn request_error(req: &HttpReq, status: Status) -> String {
    match status {
        Status::HttpError(code) => format!("HTTP {code}"),
        _ => {
            let msg = req.get_error_msg();
            if msg.is_empty() {
                locale::fmt(tr("download failed ({})"), &[&status])
            } else {
                msg
            }
        }
    }
}

/// `downloadGitRepository`: downloads `<url>/archive/<branch>.zip` to
/// `file_name`, reporting its progress against `download_size` (when the
/// server gives no length).
fn download_git_repository(
    url: &str,
    branch: &str,
    file_name: &str,
    label: &str,
    progress: Progress<'_>,
    download_size: i64,
) -> Result<(), (Status, String)> {
    let text = locale::fmt(tr("Downloading {}"), &[&label]);
    progress(&text, -1);

    let mut req = HttpReq::to_file(&format!("{url}/archive/{branch}.zip"), file_name);
    let mut cur_percent = -1;
    loop {
        let status = req.status();
        if status != Status::InProgress {
            if status == Status::Success {
                return Ok(());
            }
            return Err((status, request_error(&req, status)));
        }

        let mut percent = req.get_percent();
        if percent < 0 && download_size > 0 {
            let pos = req.get_position();
            if pos > 0 {
                percent = i32::try_from((pos * 100 / download_size).min(100)).unwrap_or(100);
            }
        }
        if percent >= 0 && percent != cur_percent {
            progress(&text, percent);
            cur_percent = percent;
        }

        std::thread::sleep(DOWNLOAD_POLL);
    }
}

/// The folder an archive of `folder_name` at `branch` extracted to:
/// `<name>-<branch>` (GitHub's, `/` in a branch name becoming `-`), else
/// `<name>`, else the only folder.
fn extracted_folder(extraction: &str, folder_name: &str, branch: &str) -> Option<String> {
    for candidate in [
        format!("{extraction}/{folder_name}-{}", branch.replace('/', "-")),
        format!("{extraction}/{folder_name}"),
    ] {
        if std::path::Path::new(&candidate).is_dir() {
            return Some(candidate);
        }
    }
    // Batocera bug fixed: another top folder was reported as installed
    // while nothing was; GitHub's archives have exactly one
    let mut dirs = std::fs::read_dir(extraction)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
    let only = dirs.next()?;
    if dirs.next().is_some() {
        return None;
    }
    Some(only.path().to_string_lossy().into_owned())
}

/// Moves `staged` to `target`, replacing `target` only once `staged` is
/// in place: the old folder goes to `<work>/<name>.old` first, comes back
/// if the move fails, and is deleted afterwards.
fn replace_folder(staged: &str, target: &str, work: &str) -> Result<(), String> {
    let error = |e: std::io::Error| locale::fmt(tr("CANNOT INSTALL THE THEME: {}"), &[&e]);
    if !std::path::Path::new(target).exists() {
        return std::fs::rename(staged, target).map_err(error);
    }

    let old = format!("{work}/{}.old", fs::get_file_name(target));
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(target, &old).map_err(error)?;
    if let Err(e) = std::fs::rename(staged, target) {
        let _ = std::fs::rename(&old, target);
        return Err(error(e));
    }
    if let Err(e) = std::fs::remove_dir_all(&old) {
        log::warn!("ContentInstaller: cannot delete the previous theme {old}: {e}");
    }
    Ok(())
}

/// Whether `name` can be a theme's folder in the themes' folder: not
/// empty, no `/`, not starting with `.` (`.`, `..`, the `.tmp` work
/// folder).
fn is_theme_folder_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains('/')
}

/// `installBatoceraTheme`: downloads and installs `theme` into
/// `install_folder` (see the module docs). Blocks: for the worker.
pub fn install_theme(
    theme: &BatoceraTheme,
    install_folder: &str,
    progress: Progress<'_>,
) -> Result<(), String> {
    let folder_name = theme.folder_name();
    // (as uninstall: `..`, `.` or a dot folder, from a URL ending in
    // `/..`, would place the theme outside the themes' folder or hide it)
    if !is_theme_folder_name(&folder_name) {
        return Err(tr("INVALID THEME URL").to_owned());
    }

    let extraction = format!("{install_folder}/.tmp");
    // a crashed install leaves its work files: start clean
    let _ = std::fs::remove_dir_all(&extraction);
    std::fs::create_dir_all(&extraction).map_err(|e| format!("{extraction}: {e}"))?;

    let result = install_theme_in(theme, install_folder, &extraction, &folder_name, progress);

    let _ = std::fs::remove_dir_all(&extraction);
    result
}

fn install_theme_in(
    theme: &BatoceraTheme,
    install_folder: &str,
    extraction: &str,
    folder_name: &str,
    progress: Progress<'_>,
) -> Result<(), String> {
    let (mut branch, api_size, branch_known) = repository_info(&theme.url);

    let mut download_size = i64::from(theme.size) * 1024 * 1024;
    if download_size <= 0 {
        download_size = api_size;
    }
    // the zip and its files
    if download_size > 0 {
        check_free_space(install_folder, download_size as u64 * 2)?;
    }

    let zip_file = format!("{extraction}/{folder_name}.zip");
    let mut downloaded = download_git_repository(
        &theme.url,
        &branch,
        &zip_file,
        &theme.name,
        progress,
        download_size,
    );
    // GitHub's API did not answer (60 requests an hour without an
    // account): newer repositories use "main"
    if !branch_known && matches!(downloaded, Err((Status::HttpError(404), _))) {
        branch = "main".to_owned();
        downloaded = download_git_repository(
            &theme.url,
            &branch,
            &zip_file,
            &theme.name,
            progress,
            download_size,
        );
    }
    downloaded.map_err(|(_, e)| e)?;

    let text = locale::fmt(tr("Extracting {}"), &[&theme.name]);
    progress(&text, -1);
    {
        let mut archive = std::fs::File::open(&zip_file)
            .and_then(|file| zip::Archive::open(file, zip::Options::INSTALLER))
            .map_err(|e| e.to_string())?;
        check_free_space(install_folder, archive.total_size())?;
        let mut last = -1;
        archive
            .extract_all(extraction, &mut |written, total| {
                let percent = (written * 100)
                    .checked_div(total)
                    .map_or(100, |p| i32::try_from(p).unwrap_or(100));
                if percent != last {
                    progress(&text, percent);
                    last = percent;
                }
            })
            .map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(&zip_file);

    let staged = extracted_folder(extraction, folder_name, &branch)
        .ok_or_else(|| tr("NO THEME FOUND IN THE ARCHIVE").to_owned())?;
    replace_folder(
        &staged,
        &format!("{install_folder}/{folder_name}"),
        extraction,
    )
}

/// `uninstallBatoceraTheme`: removes `theme` from `install_folder` (its
/// repository folder, with or without `-master`, or a folder named after
/// it). Blocks: for the worker.
pub fn uninstall_theme(
    theme: &BatoceraTheme,
    install_folder: &str,
    progress: Progress<'_>,
) -> Result<(), String> {
    let folder_name = theme.folder_name();
    let candidates = [
        folder_name.clone(),
        format!("{folder_name}-master"),
        theme.name.clone(),
    ];
    let Some(folder) = candidates
        .iter()
        .filter(|c| is_theme_folder_name(c))
        .map(|c| format!("{install_folder}/{c}"))
        .find(|p| std::path::Path::new(p).is_dir())
    else {
        return Err(tr("THEME NOT FOUND").to_owned());
    };

    progress(&locale::fmt(tr("Removing {}"), &[&theme.name]), -1);

    // gone at once, deleted afterwards
    let work = format!("{install_folder}/.tmp");
    std::fs::create_dir_all(&work).map_err(|e| format!("{work}: {e}"))?;
    let removed = format!("{work}/{}.removed", fs::get_file_name(&folder));
    let _ = std::fs::remove_dir_all(&removed);
    let result = std::fs::rename(&folder, &removed)
        .map_err(|e| locale::fmt(tr("CANNOT REMOVE THE THEME: {}"), &[&e]));
    let _ = std::fs::remove_dir_all(&work);
    result
}

// ---------------------------------------------------------------------------
// The queue (ContentInstaller)
// ---------------------------------------------------------------------------

/// What a job of another module does ([`enqueue_task`]).
pub type Task = Box<dyn FnOnce(Progress<'_>) -> Result<(), String> + Send>;

/// A queued item, with what the worker needs (read on the UI thread).
struct Job {
    kind: ContentType,
    /// The item's name (`contentName`).
    name: String,
    /// The theme of a theme job.
    theme: Option<BatoceraTheme>,
    install_folder: String,
    /// Another module's work and the name shown for it (its `name` tells
    /// it from the others).
    task: Option<(String, Task)>,
}

/// `ContentInstaller`'s statics and instance.
struct Queue {
    /// `mQueue`.
    queue: VecDeque<Job>,
    /// `mProcessingQueue`: the item being installed.
    processing: Option<(ContentType, String)>,
    /// `mInstance != nullptr`: the worker runs.
    running: bool,
    /// `mCurrent`.
    current: usize,
    /// `mQueueSize`.
    queue_size: usize,
    /// `mWndNotification`.
    card: Option<AsyncNotificationHandle>,
    /// `mWindow`.
    ui: Option<UiThread>,
    /// Tests: the worker waits before taking the next item.
    #[cfg(test)]
    paused: bool,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    queue: VecDeque::new(),
    processing: None,
    running: false,
    current: 0,
    queue_size: 0,
    card: None,
    ui: None,
    #[cfg(test)]
    paused: false,
});

/// Signaled when the worker ends (and, in tests, when it may go on).
static IDLE: Condvar = Condvar::new();

fn queue() -> MutexGuard<'static, Queue> {
    QUEUE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Queue {
    fn contains(&self, kind: ContentType, name: &str) -> bool {
        self.processing
            .as_ref()
            .is_some_and(|(k, n)| *k == kind && n == name)
            || self.queue.iter().any(|j| j.kind == kind && j.name == name)
    }

    /// `updateNotificationComponentTitle`.
    fn update_title(&self) {
        if let Some(card) = &self.card {
            card.update_title(&format!(
                "{ICONINDEX}{}",
                locale::fmt(tr("DOWNLOADING {}/{}"), &[&self.current, &self.queue_size])
            ));
        }
    }
}

/// `ContentInstaller::Enqueue`: queues `theme` for `kind` and starts the
/// worker if needed. False when it is already queued or in progress.
/// To be called on the UI thread.
pub fn enqueue(kind: ContentType, theme: &BatoceraTheme) -> bool {
    push(Job {
        kind,
        name: theme.name.clone(),
        theme: Some(theme.clone()),
        install_folder: install_folder(),
        task: None,
    })
}

/// Queues the work `run` of another module, told from the others by `id`
/// and shown as `label`. False when it is already queued or in progress.
/// To be called on the UI thread.
pub(crate) fn enqueue_task(kind: ContentType, id: &str, label: &str, run: Task) -> bool {
    push(Job {
        kind,
        name: id.to_owned(),
        theme: None,
        install_folder: String::new(),
        task: Some((label.to_owned(), run)),
    })
}

/// `ContentInstaller::Enqueue(window, type, name)` for the bezels and the
/// packages (Batocera's scripts, see the module docs). False when it is
/// already queued or in progress. To be called on the UI thread.
pub fn enqueue_script(kind: ContentType, name: &str) -> bool {
    debug_assert!(!matches!(
        kind,
        ContentType::ThemeInstall | ContentType::ThemeUninstall
    ));
    push(Job {
        kind,
        name: name.to_owned(),
        theme: None,
        install_folder: String::new(),
        task: None,
    })
}

/// Queues `job` and starts the worker if needed.
fn push(job: Job) -> bool {
    let mut q = queue();
    if q.contains(job.kind, &job.name) {
        return false;
    }

    q.queue.push_back(job);

    if !q.running {
        let ui = window::ui_thread();
        q.card = Some(ui.create_async_notification(true));
        q.ui = Some(ui);
        q.current = 0;
        q.queue_size = 0;
        q.running = true;
        let spawned = std::thread::Builder::new()
            .name("content-installer".to_owned())
            .spawn(worker);
        if let Err(e) = spawned {
            log::error!("ContentInstaller: cannot start the worker thread: {e}");
            q.queue.clear();
            q.running = false;
            if let Some(card) = q.card.take() {
                card.close();
            }
            q.ui = None;
            return false;
        }
    }

    q.queue_size += 1;
    q.update_title();
    true
}

/// `ContentInstaller::IsInQueue`.
pub fn is_in_queue(kind: ContentType, name: &str) -> bool {
    queue().contains(kind, name)
}

/// `ContentInstaller::isRunning`.
#[cfg(test)]
pub fn is_running() -> bool {
    queue().running
}

/// The queue, once the tests let the worker go on.
#[cfg(test)]
fn unpaused(mut q: MutexGuard<'static, Queue>) -> MutexGuard<'static, Queue> {
    while q.paused {
        q = IDLE.wait(q).unwrap_or_else(PoisonError::into_inner);
    }
    q
}

/// The queue.
#[cfg(not(test))]
fn unpaused(q: MutexGuard<'static, Queue>) -> MutexGuard<'static, Queue> {
    q
}

/// `threadUpdate`: installs the queued items in order, then ends.
fn worker() {
    let mut q = unpaused(queue());
    while let Some(mut job) = q.queue.pop_front() {
        q.current += 1;
        q.update_title();
        q.processing = Some((job.kind, job.name.clone()));
        let card = q.card.clone();
        let ui = q.ui.clone();
        drop(q);

        let progress = |text: &str, percent: i32| {
            if let Some(card) = &card {
                // updateNotificationComponentContent
                card.update_percent(percent);
                card.update_text(text, "");
            }
        };
        let (label, task) = job.task.take().map_or_else(
            || (job.name.clone(), None),
            |(label, task)| (label, Some(task)),
        );
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if let Some(task) = task {
                return task(&progress);
            }
            match (job.kind, &job.theme) {
                (ContentType::ThemeInstall, Some(theme)) => {
                    install_theme(theme, &job.install_folder, &progress)
                }
                (ContentType::ThemeUninstall, Some(theme)) => {
                    uninstall_theme(theme, &job.install_folder, &progress)
                }
                (kind, _) => run_script(kind, &job.name, card.as_ref()),
            }
        }));
        let result = run.unwrap_or_else(|_| Err(tr("INTERNAL ERROR").to_owned()));

        let success = result.is_ok();
        let message = match &result {
            Ok(()) => format!("{ICONINDEX}{label} : {}", job.kind.success_message()),
            Err(e) => {
                log::error!("ContentInstaller: {} failed: {e}", job.name);
                format!("{ICONINDEX}{}: {e}", tr("AN ERROR OCCURRED"))
            }
        };
        if let Some(ui) = &ui {
            ui.display_notification_message(&message, -1);
            let (kind, name) = (job.kind, job.name.clone());
            ui.post(move || on_content_installed(kind, &name, success));
        }

        q = queue();
        q.processing = None;
        q = unpaused(q);
    }

    // delete this; mInstance = nullptr;
    q.running = false;
    if let Some(card) = q.card.take() {
        card.close();
    }
    q.ui = None;
    drop(q);
    IDLE.notify_all();
}

/// A bezel or package job: Batocera's script, its lines moving the card;
/// the script's last line is the error.
fn run_script(
    kind: ContentType,
    name: &str,
    card: Option<&AsyncNotificationHandle>,
) -> Result<(), String> {
    use crate::app::api_system;
    let progress = |info: &str| {
        if let Some(card) = card {
            update_notification_content(card, info);
        }
    };
    let (last, code) = match kind {
        ContentType::BezelInstall => api_system::install_batocera_bezel(name, &progress),
        ContentType::BezelUninstall => api_system::uninstall_batocera_bezel(name, &progress),
        ContentType::StoreInstall => api_system::install_batocera_store_package(name, &progress),
        ContentType::StoreUninstall => {
            api_system::uninstall_batocera_store_package(name, &progress)
        }
        ContentType::ThemeInstall
        | ContentType::ThemeUninstall
        | ContentType::RommGame
        | ContentType::RommMedia => {
            return Err(tr("INTERNAL ERROR").to_owned());
        }
    };
    if code == 0 { Ok(()) } else { Err(last) }
}

/// `updateNotificationComponentContent(info)`: a `<text> >>> <percent>`
/// line sets the text and the bar, another line the text without a bar.
pub(crate) fn update_notification_content(card: &AsyncNotificationHandle, info: &str) {
    let (text, percent) = parse_progress_line(info);
    card.update_percent(percent);
    card.update_text(&text, "");
}

/// A script's progress line: the text before `>>>` and the number after
/// it (`>`, `%` and spaces removed, `atoi`), or the line and -1.
pub(crate) fn parse_progress_line(info: &str) -> (String, i32) {
    match info.find(">>>") {
        Some(pos) => {
            let percent: String = info[pos..]
                .chars()
                .filter(|c| !matches!(c, '>' | '%' | ' '))
                .collect();
            let value = crate::core::utils::c_num::atoi(&percent);
            (info[..pos].trim().to_owned(), value)
        }
        None => (info.to_owned(), -1),
    }
}

/// Waits until the worker has ended (tests).
#[cfg(test)]
pub(crate) fn wait_idle() {
    let mut q = queue();
    while q.running {
        q = IDLE
            .wait_timeout(q, Duration::from_secs(30))
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

/// Keeps the worker from taking the next item while alive (tests).
#[cfg(test)]
pub(crate) struct QueueHold(());

#[cfg(test)]
pub(crate) fn hold_queue() -> QueueHold {
    queue().paused = true;
    QueueHold(())
}

#[cfg(test)]
impl Drop for QueueHold {
    fn drop(&mut self) {
        queue().paused = false;
        IDLE.notify_all();
    }
}

// ---------------------------------------------------------------------------
// Notifications (IContentInstalledNotify)
// ---------------------------------------------------------------------------

/// `IContentInstalledNotify::OnContentInstalled(type, name, success)`.
pub type ContentInstalledListener = dyn Fn(ContentType, &str, bool);

thread_local! {
    /// `mNotification`, on the UI thread.
    static LISTENERS: RefCell<Vec<Weak<ContentInstalledListener>>> =
        const { RefCell::new(Vec::new()) };
}

/// `RegisterNotify`: `listener` is told on the UI thread when an item is
/// done, as long as it lives (dropping it is `UnregisterNotify`).
pub fn register_notify(listener: &Rc<ContentInstalledListener>) {
    LISTENERS.with(|l| {
        let mut l = l.borrow_mut();
        l.retain(|w| w.strong_count() > 0);
        l.push(Rc::downgrade(listener));
    });
}

/// `OnContentInstalled`, on the UI thread.
fn on_content_installed(kind: ContentType, name: &str, success: bool) {
    let listeners: Vec<Rc<ContentInstalledListener>> = LISTENERS.with(|l| {
        let mut l = l.borrow_mut();
        l.retain(|w| w.strong_count() > 0);
        l.iter().filter_map(Weak::upgrade).collect()
    });
    for listener in listeners {
        listener(kind, name, success);
    }
}
