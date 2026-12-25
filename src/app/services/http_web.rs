//! The `/web` routes: what the web page needs besides Batocera's routes.
//! Not an ES file nor Batocera's: the features are those of Degauss's Web
//! Access, re-implemented from its documentation.
//!
//! ```text
//! GET  /web/state                  what the page may show and do
//! GET  /web/games                  a page of a list or of a search
//! GET  /web/random                 one game of the same list
//! GET  /web/facets                 the values to filter it by
//! GET  /web/collections            the custom collections (?system=&id=: holding this game)
//! POST /web/collections            text body: a name, a new collection
//! POST /web/collections/entry      {"collection","system","id","in"}: "favorites" too
//! POST /web/collections/delete     text body: a name (destructive)
//! GET  /web/home, POST /web/home   the personal home (`personal_home`)
//! GET  /web/cores, POST /web/cores the core build of a system or a game
//! POST /web/scraper                {"systems":[..],"missing"} or {"system","id"}
//! POST /web/scraper/stop
//! POST /web/screensaver            starts the screensaver
//! POST /web/logout                 forgets the token's cookie
//! ```
//!
//! `/web/games`, `/web/random` and `/web/facets` take `system`, `folder` (an
//! id of the list), `search`, `genre`, `developer`, `publisher`, `lang`,
//! `region`, `year` (`1991`, or `1990s`), `players` (`2`: two can play,
//! `2+`: two or more), `favorites=1`, `played=yes|no`, `hidden=1`; the
//! list also `sort`, `order=desc`, `offset` and `limit`.
//!
//! Access: the rules of every route, applied before this file is reached
//! ([`super::http_api::handle`]). The UI mode is respected as on the
//! screen: nothing is changed in kiosk and kid modes (but the favorites in
//! kiosk mode), hidden games are left out, kid mode lists the kids' games.
//!
//! A list is found on the UI thread a few milliseconds at a time ([`STEP`]), sorted
//! on the server's thread, then the page asked for is written on the UI
//! thread. Nothing is kept between two requests, nor allocated without one.

use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use super::http_api::{busy, file_id, json_answer, on_ui, text_body, ui_side};
use super::http_server::{Exchange, Request};
use super::json::{Object, push_string};
use crate::app::file_data::{DisplayOptions, FileData, FileDataRef, FileType, FolderViewMode};
use crate::app::meta_data::parse_players_range;
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::system_data::{self, SystemDataRef};
use crate::app::views::ui_mode_controller;
use crate::app::{collection_system_manager, personal_home};
use crate::core::window::{self, UiThread};
use crate::core::{settings, system_conf};

/// How long a list may hold the UI thread at a time.
const STEP: Duration = Duration::from_millis(4);
/// The largest page of a list.
const MAX_LIMIT: usize = 200;
const DEFAULT_LIMIT: usize = 60;
/// The rows written per visit of the UI thread.
const ROWS_PART: usize = 50;
/// The values listed per facet, the most frequent ones.
const MAX_FACET: usize = 300;
/// The largest text bodies: a name, a game...
const MAX_BODY: usize = 16 * 1024;
/// The largest personal home.
const MAX_HOME_BODY: usize = 512 * 1024;
/// The longest name of a collection.
const MAX_NAME: usize = 100;

/// Why a request is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    BadRequest(&'static str),
    Forbidden(&'static str),
    NotFound(&'static str),
    Conflict(&'static str),
    Failed(&'static str),
}

const KIOSK: Refusal = Refusal::Forbidden("Not allowed in this UI mode");
const NO_GAME: Refusal = Refusal::NotFound("Game not found");
const NO_SYSTEM: Refusal = Refusal::NotFound("System not found");
const BAD_JSON: Refusal = Refusal::BadRequest("Invalid request");

type Reply = Result<String, Refusal>;

fn refuse(ex: &mut Exchange<'_>, refusal: Refusal) {
    let (status, text) = match refusal {
        Refusal::BadRequest(t) => (400, t),
        Refusal::Forbidden(t) => (403, t),
        Refusal::NotFound(t) => (404, t),
        Refusal::Conflict(t) => (409, t),
        Refusal::Failed(t) => (500, t),
    };
    let _ = ex.respond_text(status, "text/plain", text);
}

fn reply(ex: &mut Exchange<'_>, answer: Option<Reply>) {
    match answer {
        Some(Ok(json)) => json_answer(ex, 200, &json),
        Some(Err(refusal)) => refuse(ex, refusal),
        None => busy(ex),
    }
}

/// Answers a `/web` request; `path` is what follows `/web`.
pub fn handle(
    ui: &UiThread,
    destructive: bool,
    method: &str,
    path: &[&str],
    ex: &mut Exchange<'_>,
) {
    let stopping = ex.stop_flag();
    match (method, path) {
        ("GET", ["state"]) => {
            let state = on_ui(ui, stopping, move || state_json(destructive));
            match state {
                Some(json) => json_answer(ex, 200, &json),
                None if super::game_running() => json_answer(ex, 200, &playing_json(destructive)),
                None => busy(ex),
            }
        }
        ("GET", ["games"]) => {
            let page = Page::of(&ex.req);
            let answer = list(ui, stopping, Query::of(&ex.req), page);
            reply(ex, answer);
        }
        ("GET", ["random"]) => {
            let answer = random(ui, stopping, Query::of(&ex.req));
            reply(ex, answer);
        }
        ("GET", ["facets"]) => {
            let answer = facets(ui, stopping, Query::of(&ex.req));
            reply(ex, answer);
        }
        ("GET", ["collections"]) => {
            let game = ex.req.query_param("system").zip(ex.req.query_param("id"));
            let answer = on_ui(ui, stopping, move || collections_json(game));
            reply(ex, answer);
        }
        ("POST", ["collections", "delete"]) if !destructive => {
            super::http_api::forbidden_destructive(ex);
        }
        ("GET", ["home"]) => {
            let answer = on_ui(ui, stopping, || Ok(home::json()));
            reply(ex, answer);
        }
        ("GET", ["cores"]) => {
            let system = ex.req.query_param("system").unwrap_or_default();
            let id = ex.req.query_param("id").unwrap_or_default();
            let answer = on_ui(ui, stopping, move || cores_json(&system, &id));
            reply(ex, answer);
        }
        ("POST", ["scraper"]) => {
            let Some(body) = text_body(ex, MAX_BODY) else {
                return;
            };
            let answer = scrape(ui, stopping, body);
            reply(ex, answer);
        }
        ("POST", ["logout"]) => {
            ex.add_header("Set-Cookie", &super::http_api::expired_cookie());
            json_answer(ex, 200, "{}");
        }
        ("POST", ["scraper", "stop"]) => post(ui, ex, None, |_| {
            edit(|| {
                crate::app::scrapers::threaded_scraper::stop();
                Ok("{}".to_owned())
            })
        }),
        ("POST", ["screensaver"]) => post(ui, ex, None, |_| {
            ext::start_screen_saver();
            Ok("{}".to_owned())
        }),
        ("POST", ["collections"]) => {
            post(ui, ex, Some(MAX_BODY), |name| {
                edit(|| create_collection(&name))
            });
        }
        ("POST", ["collections", "entry"]) => {
            post(ui, ex, Some(MAX_BODY), |body| set_in_collection(&body));
        }
        ("POST", ["collections", "delete"]) => {
            post(ui, ex, Some(MAX_BODY), |name| {
                edit(|| delete_collection(&name))
            });
        }
        ("POST", ["home"]) => {
            post(ui, ex, Some(MAX_HOME_BODY), |body| {
                edit(|| home::save(&body))
            });
        }
        ("POST", ["cores"]) => {
            post(ui, ex, Some(MAX_BODY), |body| edit(|| set_core(&body)));
        }
        _ => refuse(ex, Refusal::NotFound("Not found")),
    }
}

/// Runs `f` with the body (of `max` bytes at most, `None`: without one)
/// on the UI thread.
fn post(
    ui: &UiThread,
    ex: &mut Exchange<'_>,
    max: Option<usize>,
    f: impl FnOnce(String) -> Reply + Send + 'static,
) {
    let body = match max {
        Some(max) => match text_body(ex, max) {
            Some(body) => body,
            None => return,
        },
        None => String::new(),
    };
    let answer = on_ui(ui, ex.stop_flag(), move || f(body));
    reply(ex, answer);
}

/// `f`, unless the UI mode forbids changes.
fn edit(f: impl FnOnce() -> Reply) -> Reply {
    if ui_mode_controller::is_ui_mode_full() {
        f()
    } else {
        Err(KIOSK)
    }
}

// The state ----------------------------------------------------------------------

fn state_json(destructive: bool) -> String {
    let full = ui_mode_controller::is_ui_mode_full();
    let mut out = String::new();
    let mut o = Object::begin(&mut out);
    o.string(
        "version",
        crate::app::emulation_station::PROGRAM_VERSION_STRING,
    )
    .bool("playing", false)
    .bool("edit", full)
    .bool("favorites", !ui_mode_controller::is_ui_mode_kid())
    .bool("destructive", destructive)
    .bool("home", personal_home::is_enabled())
    .string("scraperName", &settings::get_string("Scraper"));
    if let Some((done, total)) = ext::scraper_progress() {
        let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        o.int("scraped", count(done)).int("toScrape", count(total));
    }
    o.end();
    out
}

/// The state during a game: the library waits.
fn playing_json(destructive: bool) -> String {
    format!(
        "{{\"playing\":true,\"edit\":false,\"favorites\":false,\"destructive\":{destructive},\"home\":false}}"
    )
}

// Lists --------------------------------------------------------------------------

/// The part of a list asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Page {
    offset: usize,
    limit: usize,
}

impl Page {
    fn of(req: &Request) -> Self {
        let number = |name| req.query_param(name).and_then(|v| v.parse::<usize>().ok());
        Self {
            offset: number("offset").unwrap_or(0),
            limit: number("limit").unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT),
        }
    }
}

/// What a list is ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    /// The collection's own order, else by name.
    Own,
    Name,
    LastPlayed,
    PlayCount,
    Rating,
    ReleaseDate,
}

/// The filters on a text of the metadata: parameter and key.
const TEXT_FILTERS: [(&str, &str); 5] = [
    ("genre", "genre"),
    ("developer", "developer"),
    ("publisher", "publisher"),
    ("lang", "lang"),
    ("region", "region"),
];

/// What `/web/games` is asked.
#[derive(Debug, Clone)]
struct Query {
    system: String,
    folder: String,
    /// Lower-cased words.
    search: Vec<String>,
    /// Key and value.
    texts: Vec<(&'static str, String)>,
    year: String,
    players: String,
    favorites: bool,
    played: Option<bool>,
    hidden: bool,
    sort: Sort,
    descending: bool,
}

impl Query {
    fn of(req: &Request) -> Self {
        let text = |name| req.query_param(name).unwrap_or_default();
        Self {
            system: text("system"),
            folder: text("folder"),
            search: text("search")
                .to_lowercase()
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            texts: TEXT_FILTERS
                .iter()
                .map(|(name, key)| (*key, text(name)))
                .filter(|(_, value)| !value.is_empty())
                .collect(),
            year: text("year"),
            players: text("players"),
            favorites: req.has_param_value("favorites", "1"),
            played: match text("played").as_str() {
                "yes" => Some(true),
                "no" => Some(false),
                _ => None,
            },
            hidden: req.has_param_value("hidden", "1"),
            sort: match text("sort").as_str() {
                "name" => Sort::Name,
                "lastplayed" => Sort::LastPlayed,
                "playcount" => Sort::PlayCount,
                "rating" => Sort::Rating,
                "releasedate" => Sort::ReleaseDate,
                _ => Sort::Own,
            },
            descending: req.has_param_value("order", "desc"),
        }
    }

    /// Whether the games of the sub-folders are listed in place of them:
    /// something is looked for.
    fn looks_for(&self) -> bool {
        self.system.is_empty()
            || !self.search.is_empty()
            || !self.texts.is_empty()
            || !self.year.is_empty()
            || !self.players.is_empty()
            || self.favorites
            || self.played.is_some()
            || self.hidden
    }

    /// Whether `game` is one of those looked for.
    fn matches(&self, game: &FileDataRef) -> bool {
        let source = game.get_source_file_data();
        let md = source.metadata.borrow();
        if self.favorites && md.get("favorite") != "true" {
            return false;
        }
        if self
            .played
            .is_some_and(|played| (md.get_int("playcount") > 0) != played)
        {
            return false;
        }
        if !self.year.is_empty() {
            let year = md.get("releasedate").get(..4).unwrap_or("");
            let found = match self.year.strip_suffix("0s") {
                Some(decade) => year.starts_with(decade) && year.len() == 4,
                None => year == self.year,
            };
            if !found {
                return false;
            }
        }
        if !self.players.is_empty() && !players_match(md.get("players"), &self.players) {
            return false;
        }
        for (key, wanted) in &self.texts {
            let value = md.get(key);
            let found = match *key {
                "lang" | "region" => tokens(value).any(|v| v.eq_ignore_ascii_case(wanted)),
                _ => value.eq_ignore_ascii_case(wanted),
            };
            if !found {
                return false;
            }
        }
        drop(md);
        self.search.is_empty() || {
            let name = game.get_name().to_lowercase();
            self.search.iter().all(|word| name.contains(word))
        }
    }
}

/// The values of a list (`en,fr`).
fn tokens(value: &str) -> impl Iterator<Item = &str> {
    value.split(',').map(str::trim).filter(|v| !v.is_empty())
}

/// `4`: four can play; `4+`: four or more can.
fn players_match(players: &str, wanted: &str) -> bool {
    let Some((min, max)) = parse_players_range(players) else {
        return false;
    };
    match wanted.strip_suffix('+') {
        Some(n) => n.parse().is_ok_and(|n: i32| max >= n),
        None => wanted.parse().is_ok_and(|n| min <= n && n <= max),
    }
}

/// What a found entry is sorted by, off the UI thread.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    /// Folders first.
    game: bool,
    rank: i64,
    name: String,
    index: usize,
}

/// The digits of a date (`19910423T000000`) as a number; 0 without one.
fn date_rank(date: &str) -> i64 {
    let digits: String = date.chars().filter(char::is_ascii_digit).take(14).collect();
    digits.parse().unwrap_or(0)
}

/// What the UI mode lets the page list.
struct Audience {
    show_hidden: bool,
    /// The kids' games only.
    kids: bool,
}

/// A list being found, on the UI thread.
struct Walk {
    id: u64,
    query: Query,
    /// The lists still to visit (the last one first).
    roots: Vec<FileDataRef>,
    /// The folders open: the place in each.
    open: Vec<(FileDataRef, usize)>,
    /// Folders are entries of the list, not entered.
    folders: bool,
    /// The list keeps its own order.
    own_order: bool,
    audience: Audience,
    found: Vec<FileDataRef>,
    facets: Option<Facets>,
    /// The title and the folders leading to the list.
    head: String,
    /// Kept while the games are held: a reload may drop them in between.
    _systems: Vec<SystemDataRef>,
}

thread_local! {
    /// The list being found (the server answers one request at a time).
    static WALK: std::cell::RefCell<Option<Walk>> = const { std::cell::RefCell::new(None) };
    static LAST_WALK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The folder of `root` (itself included) with this id.
fn find_folder(root: &FileDataRef, id: &str) -> Option<FileDataRef> {
    let wanted = super::http_api::parse_id(id)?;
    let mut stack = vec![root.clone()];
    while let Some(folder) = stack.pop() {
        if md5::compute(folder.get_path().as_bytes()).0 == wanted {
            return Some(folder);
        }
        let children = folder.get_children();
        stack.extend(
            children
                .iter()
                .filter(|c| c.get_type() == FileType::Folder)
                .cloned(),
        );
    }
    None
}

/// Whether the games of `system` are searched when no system is named.
///
/// A group that is a system of its own holds its games and the folders of
/// the systems it shows: these are not searched a second time.
fn is_library(system: &SystemDataRef) -> bool {
    if system.is_collection() || !system.is_game_system() {
        return false;
    }
    if system.is_group_child_system() {
        let group = system.get_parent_group_system();
        return std::rc::Rc::ptr_eq(&group, system) || !group.is_game_system();
    }
    system.is_visible()
}

/// Starts finding the list of `query`: its id and whether it is by name.
fn open(query: Query, with_facets: bool, games_only: bool) -> Result<(u64, bool), Refusal> {
    let systems = system_data::system_vector();
    let full = ui_mode_controller::is_ui_mode_full();
    let kids = ui_mode_controller::is_ui_mode_kid();
    let mut show_hidden = full && query.hidden;
    let mut folders = false;
    let mut own_order = false;
    let mut head = String::new();
    let roots: Vec<FileDataRef> = if query.system.is_empty() {
        head.push_str("\"title\":\"\",\"crumbs\":[]");
        systems
            .iter()
            .rev()
            .filter(|s| is_library(s))
            .map(|s| s.get_root_folder().clone())
            .collect()
    } else {
        // (a custom collection shown in the bundle is no system of the list)
        let system = ui_side::find_system(&query.system)
            .or_else(|| collection_system_manager::get_custom_collection(&query.system))
            .ok_or(NO_SYSTEM)?;
        let root = system.get_root_folder().clone();
        let folder = if query.folder.is_empty() {
            root.clone()
        } else {
            find_folder(&root, &query.folder).ok_or(Refusal::NotFound("Folder not found"))?
        };
        let options = DisplayOptions::of(&system);
        show_hidden |= full && options.show_hidden;
        let looks_for = query.looks_for() || games_only;
        folders = !looks_for && options.folder_view_mode != FolderViewMode::Never;
        own_order =
            query.sort == Sort::Own && (system.is_collection() || system.is_personal_home());
        push_head(&mut head, &system, &root, &folder);
        vec![folder]
    };
    let id = LAST_WALK.get() + 1;
    LAST_WALK.set(id);
    WALK.set(Some(Walk {
        id,
        query,
        roots,
        open: Vec::new(),
        folders,
        own_order,
        audience: Audience { show_hidden, kids },
        found: Vec::new(),
        facets: with_facets.then(Facets::default),
        head,
        _systems: systems,
    }));
    Ok((id, !own_order))
}

/// The title of a list and the folders leading to it.
fn push_head(out: &mut String, system: &SystemDataRef, root: &FileDataRef, folder: &FileDataRef) {
    let mut path = Vec::new();
    let mut at = Some(folder.clone());
    while let Some(f) = at {
        if f == *root {
            break;
        }
        at = f.get_parent();
        path.push(f);
    }
    out.push_str("\"title\":");
    match path.first() {
        Some(folder) => push_string(out, &folder.get_name()),
        None => push_string(out, system.get_full_name()),
    }
    out.push_str(",\"crumbs\":[");
    for (i, folder) in std::iter::once(None)
        .chain(path.iter().rev().map(Some))
        .enumerate()
    {
        if i > 0 {
            out.push(',');
        }
        let mut o = Object::begin(out);
        match folder {
            None => o
                .string("name", system.get_full_name())
                .string("folder", ""),
            Some(f) => o
                .string("name", &f.get_name())
                .string("folder", &file_id(f.get_path())),
        };
        o.end();
    }
    out.push(']');
}

fn is_kids_game(game: &FileData) -> bool {
    game.metadata.borrow().get("kidgame") == "true"
}

/// Whether kid mode has something to show in `folder`.
fn holds_kids_game(folder: &FileData) -> bool {
    folder.get_children().iter().any(|entry| {
        let source = entry.get_source_file_data();
        !source.is_hidden()
            && match entry.get_type() {
                FileType::Game => is_kids_game(&source),
                _ => holds_kids_game(entry),
            }
    })
}

impl Walk {
    /// The next entry of the lists.
    fn next(&mut self) -> Option<FileDataRef> {
        loop {
            let Some((folder, at)) = self.open.last_mut() else {
                let root = self.roots.pop()?;
                self.open.push((root, 0));
                continue;
            };
            let entry = folder.get_children().get(*at).cloned();
            *at += 1;
            match entry {
                None => {
                    self.open.pop();
                }
                Some(entry) => {
                    if !self.folders && entry.has_children() {
                        self.open.push((entry.clone(), 0));
                    }
                    return Some(entry);
                }
            }
        }
    }

    /// Whether the UI mode and the query keep `entry`.
    fn keeps(&self, entry: &FileDataRef) -> bool {
        let source = entry.get_source_file_data();
        if source.is_hidden() && !self.audience.show_hidden {
            return false;
        }
        if entry.get_type() != FileType::Game {
            return self.folders
                && entry.get_type() == FileType::Folder
                && (!self.audience.kids || holds_kids_game(entry));
        }
        if self.query.hidden && !source.is_hidden() {
            return false;
        }
        if self.audience.kids && !is_kids_game(&source) {
            return false;
        }
        self.query.matches(entry)
    }

    fn key(&self, entry: &FileDataRef, index: usize) -> Key {
        if self.own_order {
            return Key {
                game: false,
                rank: 0,
                name: String::new(),
                index,
            };
        }
        let source = entry.get_source_file_data();
        let md = source.metadata.borrow();
        let rank = match self.query.sort {
            Sort::Own | Sort::Name => 0,
            Sort::LastPlayed => date_rank(md.get("lastplayed")),
            Sort::PlayCount => md.get_int("playcount").into(),
            #[allow(clippy::cast_possible_truncation)]
            Sort::Rating => (md.get_float("rating") * 1000.0) as i64,
            Sort::ReleaseDate => date_rank(md.get("releasedate")),
        };
        let sort_name = md.get("sortname");
        let name = if sort_name.is_empty() {
            entry.get_name().to_lowercase()
        } else {
            sort_name.to_lowercase()
        };
        Key {
            game: entry.get_type() == FileType::Game,
            rank: if self.query.descending { -rank } else { rank },
            name,
            index,
        }
    }
}

/// Some more of list `id`: the keys of what was found, and whether it was
/// the end.
fn step(id: u64) -> Option<(Vec<Key>, bool)> {
    WALK.with_borrow_mut(|walk| {
        let walk = walk.as_mut().filter(|w| w.id == id)?;
        let end = Instant::now() + STEP;
        let mut keys = Vec::new();
        loop {
            for _ in 0..32 {
                let Some(entry) = walk.next() else {
                    return Some((keys, true));
                };
                if !walk.keeps(&entry) {
                    continue;
                }
                if let Some(facets) = &mut walk.facets {
                    facets.add(&entry);
                } else {
                    keys.push(walk.key(&entry, walk.found.len()));
                    walk.found.push(entry);
                }
            }
            if Instant::now() >= end {
                return Some((keys, false));
            }
        }
    })
}

/// `f` with list `id`.
fn with_walk<R>(id: u64, f: impl FnOnce(&mut Walk) -> R) -> Option<R> {
    WALK.with_borrow_mut(|walk| walk.as_mut().filter(|w| w.id == id).map(f))
}

/// Drops list `id`.
fn close(id: u64) {
    WALK.with_borrow_mut(|walk| {
        if walk.as_ref().is_some_and(|w| w.id == id) {
            *walk = None;
        }
    });
}

/// Finds the list of `query`, then gives it to `f`: its id, the keys
/// sorted, whether it is by name. `None`: a game started, or the server
/// stops.
fn with_list(
    ui: &UiThread,
    stopping: &AtomicBool,
    query: Query,
    with_facets: bool,
    games_only: bool,
    f: impl FnOnce(u64, &[Key], bool) -> Option<Reply>,
) -> Option<Reply> {
    let by_name = matches!(query.sort, Sort::Own | Sort::Name);
    let (id, sorted) = match on_ui(ui, stopping, move || open(query, with_facets, games_only))? {
        Ok(opened) => opened,
        Err(refusal) => return Some(Err(refusal)),
    };
    let find = || {
        let mut keys = Vec::new();
        loop {
            let (mut found, last) = on_ui(ui, stopping, move || step(id))??;
            keys.append(&mut found);
            if last {
                break;
            }
        }
        keys.sort_unstable();
        f(id, &keys, by_name && sorted)
    };
    let answer = find();
    ui.post(move || close(id));
    answer
}

/// The first letter names are jumped to by.
fn letter(name: &str) -> char {
    match name.chars().next() {
        Some(c) if c.is_alphabetic() => c.to_uppercase().next().unwrap_or(c),
        _ => '#',
    }
}

/// `GET /web/games`.
fn list(ui: &UiThread, stopping: &AtomicBool, query: Query, page: Page) -> Option<Reply> {
    with_list(ui, stopping, query, false, false, |id, keys, by_name| {
        let number = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        let mut out = String::from("{");
        out.push_str(&on_ui(ui, stopping, move || {
            with_walk(id, |w| std::mem::take(&mut w.head))
        })??);
        out.push_str(",\"page\":");
        let mut o = Object::begin(&mut out);
        o.int("total", number(keys.len()))
            .int("offset", number(page.offset))
            .int("limit", number(page.limit));
        o.end();

        out.push_str(",\"letters\":[");
        let mut last = None;
        for (offset, key) in keys.iter().enumerate().filter(|_| by_name) {
            // (folders come first: a letter names the first game)
            let c = letter(&key.name);
            if key.game && last != Some(c) {
                if last.is_some() {
                    out.push(',');
                }
                last = Some(c);
                let mut o = Object::begin(&mut out);
                o.string("letter", c.encode_utf8(&mut [0; 4]))
                    .int("offset", number(offset));
                o.end();
            }
        }

        out.push_str("],\"rows\":[");
        let start = page.offset.min(keys.len());
        let end = start.saturating_add(page.limit).min(keys.len());
        for (i, part) in keys[start..end].chunks(ROWS_PART).enumerate() {
            let part: Vec<usize> = part.iter().map(|k| k.index).collect();
            if i > 0 {
                out.push(',');
            }
            out.push_str(&on_ui(ui, stopping, move || rows(id, &part))??);
        }
        out.push_str("]}");
        Some(Ok(out))
    })
}

/// `GET /web/random`: `{"rows":[...]}` with a game, or none.
fn random(ui: &UiThread, stopping: &AtomicBool, query: Query) -> Option<Reply> {
    with_list(ui, stopping, query, false, true, |id, keys, _| {
        let row = if keys.is_empty() {
            String::new()
        } else {
            let index = keys[random_below(keys.len())].index;
            on_ui(ui, stopping, move || rows(id, &[index]))??
        };
        Some(Ok(format!("{{\"rows\":[{row}]}}")))
    })
}

/// A number under `n` (above 0).
fn random_below(n: usize) -> usize {
    use ring::rand::SecureRandom;
    let mut bytes = [0u8; 8];
    if ring::rand::SystemRandom::new().fill(&mut bytes).is_err() {
        return 0;
    }
    let n = u64::try_from(n).unwrap_or(u64::MAX);
    usize::try_from(u64::from_le_bytes(bytes) % n).unwrap_or(0)
}

/// The rows of the entries `indexes` of list `id`.
fn rows(id: u64, indexes: &[usize]) -> Option<String> {
    with_walk(id, |walk| {
        let mut out = String::new();
        for entry in indexes.iter().filter_map(|i| walk.found.get(*i)) {
            if !out.is_empty() {
                out.push(',');
            }
            push_row(&mut out, entry);
        }
        out
    })
}

fn push_row(out: &mut String, entry: &FileDataRef) {
    let mut o = Object::begin(out);
    if entry.get_type() != FileType::Game {
        o.string("name", &entry.get_name()).bool("isFolder", true);
        match personal_home::target_of(entry) {
            None => {
                o.string("id", &file_id(entry.get_path()));
            }
            // a shortcut of the personal home
            Some(Some((system, folder))) => {
                o.string("opens", system.get_name());
                if let Some(folder) = folder {
                    o.string("id", &file_id(folder.get_path()));
                }
            }
            Some(None) => {
                o.bool("missing", true);
            }
        }
        o.end();
        return;
    }
    let id = file_id(entry.get_path());
    let source = entry.get_source_file_data();
    let system = source.get_system_name();
    let md = source.metadata.borrow();
    o.string("name", &entry.get_name())
        .string("id", &id)
        .string("system", &system);
    if let Some(media) = ["thumbnail", "image", "marquee"]
        .into_iter()
        .find(|key| !md.get(key).is_empty())
    {
        o.string(
            "image",
            &format!("/systems/{system}/games/{id}/media/{media}"),
        );
    }
    for (key, value) in [
        ("year", md.get("releasedate").get(..4).unwrap_or("")),
        ("genre", md.get("genre")),
        ("players", md.get("players")),
    ] {
        let known = !value.is_empty() && !value.eq_ignore_ascii_case("unknown") && value != "not-";
        if known {
            o.string(key, value);
        }
    }
    for (key, set) in [
        ("favorite", md.get("favorite") == "true"),
        ("hidden", md.get("hidden") == "true"),
        ("played", md.get_int("playcount") > 0),
    ] {
        if set {
            o.bool(key, true);
        }
    }
    o.end();
}

// Facets --------------------------------------------------------------------------

/// The values games can be filtered by, with their number of games.
#[derive(Default)]
struct Facets {
    values: [std::collections::HashMap<String, usize>; TEXT_FILTERS.len()],
    decades: std::collections::BTreeMap<String, usize>,
}

impl Facets {
    fn add(&mut self, game: &FileDataRef) {
        fn count(map: &mut std::collections::HashMap<String, usize>, value: &str) {
            match map.get_mut(value) {
                Some(n) => *n += 1,
                None => {
                    map.insert(value.to_owned(), 1);
                }
            }
        }
        let source = game.get_source_file_data();
        let md = source.metadata.borrow();
        for (map, (_, key)) in self.values.iter_mut().zip(TEXT_FILTERS) {
            let value = md.get(key);
            if matches!(key, "lang" | "region") {
                tokens(value).for_each(|v| count(map, v));
            } else if !value.is_empty() && value != "unknown" {
                count(map, value);
            }
        }
        if let Some(decade) = md
            .get("releasedate")
            .get(..3)
            .filter(|d| d.bytes().all(|b| b.is_ascii_digit()))
        {
            *self.decades.entry(format!("{decade}0s")).or_default() += 1;
        }
    }

    fn json(self) -> String {
        fn push(out: &mut String, name: &str, values: Vec<(String, usize)>) {
            if out.len() > 1 {
                out.push(',');
            }
            push_string(out, name);
            out.push_str(":[");
            for (i, (value, count)) in values.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let mut o = Object::begin(out);
                o.string("value", &value)
                    .int("games", i64::try_from(count).unwrap_or(i64::MAX));
                o.end();
            }
            out.push(']');
        }
        let mut out = String::from("{");
        for (map, (name, _)) in self.values.into_iter().zip(TEXT_FILTERS) {
            let mut values: Vec<(String, usize)> = map.into_iter().collect();
            // the most frequent ones, then by name
            values.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            values.truncate(MAX_FACET);
            values.sort_unstable();
            push(&mut out, name, values);
        }
        push(&mut out, "year", self.decades.into_iter().collect());
        out.push('}');
        out
    }
}

/// `GET /web/facets`.
fn facets(ui: &UiThread, stopping: &AtomicBool, query: Query) -> Option<Reply> {
    with_list(ui, stopping, query, true, true, |id, _, _| {
        let facets = on_ui(ui, stopping, move || with_walk(id, |w| w.facets.take()))???;
        Some(Ok(facets.json()))
    })
}

// Collections ----------------------------------------------------------------------

/// The game a request names.
fn game_of(system: &str, id: &str) -> Result<FileDataRef, Refusal> {
    ui_side::find_game(system, id).ok_or(NO_GAME)
}

/// `GET /web/collections`.
fn collections_json(game: Option<(String, String)>) -> Reply {
    let game = game.map(|(system, id)| game_of(&system, &id)).transpose()?;
    let mut out = String::from("[");
    for (name, data) in collection_system_manager::get_custom_collection_systems() {
        if !data.decl.is_custom {
            continue;
        }
        if out.len() > 1 {
            out.push(',');
        }
        let dynamic = collection_system_manager::is_dynamic_collection(&name);
        let mut o = Object::begin(&mut out);
        o.string("name", &name).bool("dynamic", dynamic);
        if let Some(game) = game.as_ref().filter(|_| !dynamic) {
            o.bool(
                "in",
                collection_system_manager::is_in_custom_collection(game, &name),
            );
        }
        o.end();
    }
    out.push(']');
    Ok(out)
}

/// `POST /web/collections`: `{"name"}`, the name it got.
fn create_collection(name: &str) -> Reply {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(Refusal::BadRequest("A collection needs a short name"));
    }
    let name = collection_system_manager::get_valid_new_collection_name(name, 0);
    let system = collection_system_manager::add_new_custom_collection(&name, true);
    if !collection_system_manager::save_custom_collection(&system) {
        return Err(Refusal::Failed("The collection could not be saved"));
    }
    let shown = settings::get_string("CollectionSystemsCustom");
    let shown = if shown.is_empty() {
        name.clone()
    } else {
        format!("{shown},{name}")
    };
    settings::set_string("CollectionSystemsCustom", &shown);
    settings::save_file();
    window::defer(ext::reload_collections);
    let mut out = String::new();
    let mut o = Object::begin(&mut out);
    o.string("name", &name);
    o.end();
    Ok(out)
}

/// `POST /web/collections/delete`: the collection, not its games.
fn delete_collection(name: &str) -> Reply {
    let name = name.trim();
    if !collection_system_manager::is_custom_collection(name)
        || !collection_system_manager::delete_custom_collection(name)
    {
        return Err(Refusal::NotFound("Collection not found"));
    }
    settings::save_file();
    window::defer(ext::reload_collections);
    Ok("{}".to_owned())
}

fn parse(body: &str) -> Result<Document, Refusal> {
    let doc = Document::parse(body.as_bytes());
    if doc.has_parse_error() || !doc.root().is_object() {
        return Err(BAD_JSON);
    }
    Ok(doc)
}

/// The text member `name` (empty when missing).
fn text(value: &Value, name: &str) -> String {
    value.string_member(name).unwrap_or_default()
}

/// `POST /web/collections/entry`: a game put in, or taken out of, a custom
/// collection or the favorites; nothing when it is so already.
fn set_in_collection(body: &str) -> Reply {
    let doc = parse(body)?;
    let root = doc.root();
    let name = text(root, "collection");
    let wanted = match root.get("in") {
        Value::True => true,
        Value::False => false,
        _ => return Err(BAD_JSON),
    };
    let favorites = name == "favorites";
    // as on the screen: kiosk mode marks favorites, kid mode nothing
    if ui_mode_controller::is_ui_mode_kid()
        || (!favorites && !ui_mode_controller::is_ui_mode_full())
    {
        return Err(KIOSK);
    }
    let game = game_of(&text(root, "system"), &text(root, "id"))?;
    let is_in = if favorites {
        game.is_favorite()
    } else {
        if !collection_system_manager::is_custom_collection(&name)
            || collection_system_manager::is_dynamic_collection(&name)
        {
            return Err(Refusal::NotFound("Collection not found"));
        }
        collection_system_manager::is_in_custom_collection(&game, &name)
    };
    if is_in != wanted {
        collection_system_manager::toggle_game_in_collection_named(&game, &name);
    }
    Ok("{}".to_owned())
}

// Core builds ------------------------------------------------------------------------

/// The system, the game (with an id) and the setting of its core build.
fn core_setting(
    system: &str,
    id: &str,
) -> Result<(SystemDataRef, Option<FileDataRef>, String), Refusal> {
    let found = ui_side::find_system(system).ok_or(NO_SYSTEM)?;
    let game = if id.is_empty() {
        None
    } else {
        Some(game_of(system, id)?)
    };
    let owner = match &game {
        Some(game) => game.get_configuration_name(),
        None => found.get_name().to_owned(),
    };
    let key = crate::app::mister::core_variants::CHOICE_KEY;
    Ok((found, game, format!("{owner}.{key}")))
}

/// The builds to choose from, `(label, id)`, and the one chosen; none on
/// anything but a MiSTer.
fn core_choices(
    system: &SystemDataRef,
    game: Option<&FileData>,
) -> (Vec<(String, String)>, String) {
    use crate::app::guis::gui_emulator_settings as cores;
    if !ext::may_have_core_variants(system) {
        return (Vec::new(), String::new());
    }
    let current = match game {
        Some(game) => game.get_core_variant(false),
        None => cores::system_core_variant(system),
    };
    let mut choices = cores::core_variant_choices(system, &current);
    if choices.len() < 2 {
        choices.clear();
    }
    (choices, current)
}

/// `GET /web/cores`.
fn cores_json(system: &str, id: &str) -> Reply {
    let (system, game, _) = core_setting(system, id)?;
    let (choices, current) = core_choices(&system, game.as_deref());
    let mut list = String::from("[");
    for (i, (label, id)) in choices.iter().enumerate() {
        if i > 0 {
            list.push(',');
        }
        let mut o = Object::begin(&mut list);
        o.string("name", label).string("id", id);
        o.end();
    }
    list.push(']');
    let mut out = String::new();
    let mut o = Object::begin(&mut out);
    o.string("current", &current).raw("choices", &list);
    o.end();
    Ok(out)
}

/// `POST /web/cores`: `{"system","id","core"}`.
fn set_core(body: &str) -> Reply {
    let doc = parse(body)?;
    let (system, id) = (text(doc.root(), "system"), text(doc.root(), "id"));
    let core = text(doc.root(), "core");
    let (system, game, setting) = core_setting(&system, &id)?;
    let (choices, _) = core_choices(&system, game.as_deref());
    // (only what the menu would offer)
    if !choices.iter().any(|(_, id)| *id == core) {
        return Err(Refusal::NotFound("Core not found"));
    }
    system_conf::set(&setting, &core);
    system_conf::save();
    Ok("{}".to_owned())
}

// The scraper --------------------------------------------------------------------------

/// Tells nobody how far the media filter is.
struct Quiet;

impl crate::app::guis::gui_loading::GuiLoadingHandler for Quiet {
    fn set_text(&self, _text: &str) {}
}

thread_local! {
    /// The games a scrape chooses from, while the server's thread looks
    /// at their media.
    static TO_SCRAPE: std::cell::RefCell<Vec<crate::app::guis::gui_scraper_start::Candidate>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// `POST /web/scraper`: a run of the configured scraper, with the user's
/// settings; the media are looked at here, off the UI thread.
fn scrape(ui: &UiThread, stopping: &AtomicBool, body: String) -> Option<Reply> {
    use crate::app::guis::gui_scraper_start as start;

    let (selection, filter) = match on_ui(ui, stopping, move || open_scrape(&body))? {
        Ok(prepared) => prepared,
        Err(refusal) => return Some(Err(refusal)),
    };
    let selected = selection.run(&Quiet);
    let count = selected.len();
    let started = on_ui(ui, stopping, move || {
        let candidates = TO_SCRAPE.take();
        if selected.is_empty() {
            return true;
        }
        if crate::app::scrapers::threaded_scraper::is_running() {
            return false;
        }
        start::start_selected(&candidates, selected, filter);
        true
    });
    if started.is_none() {
        ui.post(|| drop(TO_SCRAPE.take()));
    }
    Some(if started? {
        Ok(format!("{{\"games\":{count}}}"))
    } else {
        Err(SCRAPING)
    })
}

const SCRAPING: Refusal = Refusal::Conflict("Scraping is already running");

/// The candidates of a scrape put in [`TO_SCRAPE`], and its media filter.
fn open_scrape(
    body: &str,
) -> Result<(crate::app::guis::gui_scraper_start::Selection, i32), Refusal> {
    use crate::app::guis::gui_scraper_start as start;
    use crate::app::scrapers::{scraper::Scraper, threaded_scraper};

    if !ui_mode_controller::is_ui_mode_full() {
        return Err(KIOSK);
    }
    if threaded_scraper::is_running() {
        return Err(SCRAPING);
    }
    let scraper =
        Scraper::get("").ok_or(Refusal::Conflict("The configured scraper is not available"))?;
    let doc = parse(body)?;
    let root = doc.root();
    let (candidates, selection, filter) = if root.has_member("id") {
        let game = game_of(&text(root, "system"), &text(root, "id"))?;
        let (candidates, selection) = start::prepare_game(&game, scraper);
        (candidates, selection, start::FILTER_ALL)
    } else {
        let names = root.get("systems");
        let systems: Vec<SystemDataRef> = (0..names.size())
            .map(|i| ui_side::find_system(&names.at(i).get_string()))
            .map(|s| {
                s.filter(|s| s.is_game_system() && !s.is_collection())
                    .ok_or(NO_SYSTEM)
            })
            .collect::<Result<_, _>>()?;
        if systems.is_empty() {
            return Err(NO_SYSTEM);
        }
        let filter = if *root.get("missing") == Value::False {
            start::FILTER_ALL
        } else {
            start::FILTER_MISSING_ANY_MEDIA
        };
        let (candidates, selection) = start::prepare(&systems, scraper, 0, filter);
        (candidates, selection, filter)
    };
    TO_SCRAPE.set(candidates);
    Ok((selection, filter))
}

// The personal home --------------------------------------------------------------------

mod home;

/// What the routes call on the views; the unit tests swap in fakes.
#[cfg(not(test))]
mod ext {
    use crate::app::collection_system_manager;
    use crate::app::guis::gui_settings::delete_guis_above_view_controller;
    use crate::app::views::view_controller;

    pub(super) use crate::app::guis::gui_edit_home::apply_changes as apply_home;
    pub use crate::app::guis::gui_emulator_settings::may_have_core_variants;
    pub(super) use crate::app::scrapers::threaded_scraper::progress as scraper_progress;

    pub fn start_screen_saver() {
        crate::core::window::defer(|| crate::core::window::start_screen_saver(None));
    }

    /// After a collection was added or deleted, as the gamelist options.
    pub fn reload_collections() {
        delete_guis_above_view_controller();
        collection_system_manager::load_enabled_list_from_settings();
        collection_system_manager::update_systems_list();
        let controller = view_controller::get();
        controller.go_to_start();
        controller.reload_all(false);
    }
}
#[cfg(test)]
use tests::ext;

#[cfg(test)]
mod tests;
