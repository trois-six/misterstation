//! RetroAchievements (Batocera's `RetroAchievements`, `ThreadedHasher`'s
//! RetroAchievements indexing and `NetworkThread`'s token refresh,
//! re-implemented from their behavior; not part of RetroPie ES).
//!
//! * Account: the user's RetroAchievements user name and password
//!   (validated by a login, which gives the token RetroArch uses), and the
//!   user's own web API key for the profile and achievement lists (the
//!   owner's decision: no project credentials; Batocera compiles its own
//!   key in). Stored as system-level keys (`global.retroachievements*`).
//! * Web API ([`get_user_summary`], [`get_game_info_and_user_progress`],
//!   [`get_game_list`], [`login`]): blocking requests through
//!   `core::http_req`, made on the shared background worker under the busy
//!   popup ([`GuiLoading`]); results kept in memory for the session
//!   ([`cache`]), never on disk.
//! * Matching (H5): [`start_indexing`] downloads the hashes of the games
//!   with achievements of each console it needs (`API_GetGameList`),
//!   hashes the ROMs (`hasher::CHEEVOS`, on the hasher's threads) and sets
//!   each game's `cheevosHash` and `cheevosId`.
//! * Unlocking during play: emulator mode as Batocera, through RetroArch's
//!   settings written as `global.retroarch.cheevos_*` options, which the
//!   options engine puts in the generated `--appendconfig` file
//!   ([`sync_retroarch_options`]). On MiSTer, display only unless a
//!   Main_MiSTer with RetroAchievements support is detected
//!   ([`detect_mister_unlock`]); then the account and the hardcore switch
//!   are written to its configuration ([`write_mister_config`]).
//!
//! # Cost
//!
//! Nothing at startup: no request, no thread, no file. The menus read a few
//! keys when they are built. A screen makes one request (a few KB of JSON,
//! the badges fetched by the images as they are drawn); indexing makes one
//! request per console (tens to hundreds of KB) and reads the ROMs.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
#[cfg(test)]
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::app::file_data::{FileData, FileDataRef, FileType};
use crate::app::gamelist;
use crate::app::guis::gui_loading::{GuiLoading, run_in_background};
use crate::app::hasher::{self, HashSpec, HasherRun, cheevos};
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::system_data;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::http_req::{HttpReq, HttpReqOptions, Status};
use crate::core::locale::{n_, tr};
use crate::core::system_conf;
use crate::core::utils::string_util;
use crate::core::{settings, window};

// Settings --------------------------------------------------------------------

/// `global.retroachievements`: RetroAchievements on.
pub const ENABLED: &str = "global.retroachievements";
/// The user name.
pub const USERNAME: &str = "global.retroachievements.username";
/// The password (Batocera keeps it to renew the token).
pub const PASSWORD: &str = "global.retroachievements.password";
/// The login token (RetroArch's `cheevos_token`).
pub const TOKEN: &str = "global.retroachievements.token";
/// MiSTerStation: the user's web API key (retroachievements.org, control
/// panel, "Keys").
pub const API_KEY: &str = "global.retroachievements.apikey";
/// The unlock sound (`none` or a sound name).
pub const SOUND: &str = "global.retroachievements.sound";

/// Batocera's RetroArch switches: system-level key, RetroArch key, label
/// and description.
pub const UNLOCK_OPTIONS: &[(&str, &str, &str, &str)] = &[
    (
        "global.retroachievements.hardcore",
        "cheevos_hardcore_mode_enable",
        n_("HARDCORE MODE"),
        n_("Disable loading states, rewind and cheats for more points."),
    ),
    (
        "global.retroachievements.leaderboards",
        "cheevos_leaderboards_enable",
        n_("LEADERBOARDS"),
        n_("Compete in high-score and best time leaderboards (requires hardcore)."),
    ),
    (
        "global.retroachievements.verbose",
        "cheevos_verbose_enable",
        n_("VERBOSE MODE"),
        n_("Show achievement progression on game launch and other notifications."),
    ),
    (
        "global.retroachievements.richpresence",
        "cheevos_richpresence_enable",
        n_("RICH PRESENCE"),
        "",
    ),
    (
        "global.retroachievements.encore",
        "cheevos_start_active",
        n_("ENCORE MODE"),
        n_("Unlocked achievements can be earned again."),
    ),
    (
        "global.retroachievements.screenshot",
        "cheevos_auto_screenshot",
        n_("AUTOMATIC SCREENSHOT"),
        n_("Automatically take a screenshot when an achievement is earned."),
    ),
    (
        "global.retroachievements.challenge_indicators",
        "cheevos_challenge_indicators",
        n_("CHALLENGE INDICATORS"),
        n_("Shows icons in the bottom right corner when eligible achievements can be earned."),
    ),
    (
        "global.retroachievements.unofficial",
        "cheevos_test_unofficial",
        n_("UNOFFICIAL ACHIEVEMENTS"),
        n_("Enable unlocking of unofficial achievements."),
    ),
];

/// The RetroArch options written for RetroAchievements (prefix of the
/// options engine).
const RETROARCH_PREFIX: &str = "global.retroarch.";

/// Whether RetroAchievements is on.
pub fn is_enabled() -> bool {
    system_conf::get_bool(ENABLED, false)
}

/// The user name (`""` when not set).
pub fn user_name() -> String {
    system_conf::get(USERNAME)
}

/// Batocera's condition of the RETROACHIEVEMENTS entries: on, with a user
/// name.
pub fn is_active() -> bool {
    is_enabled() && !user_name().is_empty()
}

/// Whether the main menu shows RETROACHIEVEMENTS (Batocera: on, with a
/// user name, and `RetroachievementsMenuitem`); otherwise GAME SETTINGS
/// shows it.
pub fn main_menu_entry() -> bool {
    is_active() && settings::get_bool("RetroachievementsMenuitem")
}

/// The account a web request uses (read on the UI thread).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Account {
    pub user: String,
    pub api_key: String,
}

impl Account {
    /// The configured account.
    pub fn current() -> Self {
        Self {
            user: user_name(),
            api_key: system_conf::get(API_KEY),
        }
    }
}

/// The message when the web API key is missing.
pub const API_KEY_REQUIRED: &str = "A WEB API KEY IS REQUIRED. FIND YOURS ON RETROACHIEVEMENTS.ORG, IN THE KEYS SECTION OF YOUR SETTINGS.";

// Transport -------------------------------------------------------------------

/// How requests reach retroachievements.org (replaced by recorded
/// responses in the tests).
pub trait Transport: Send + Sync {
    /// GETs `url`, or POSTs `post` (form data) to it: the body, or an
    /// error message.
    fn fetch(&self, url: &str, post: Option<&str>) -> Result<String, String>;
}

/// `HttpReq` with options: statuses outside 2xx are errors.
struct HttpTransport;

/// The `User-Agent` RetroAchievements asks clients to send.
fn user_agent() -> String {
    format!("MiSTerStation/{}", env!("CARGO_PKG_VERSION"))
}

impl Transport for HttpTransport {
    fn fetch(&self, url: &str, post: Option<&str>) -> Result<String, String> {
        let options = HttpReqOptions {
            data_to_post: post.unwrap_or("").to_owned(),
            user_agent: user_agent(),
            ..HttpReqOptions::default()
        };
        let mut req = HttpReq::with_options(url, options);
        req.wait();
        match req.status() {
            Status::Success => Ok(req.get_content_string().into_owned()),
            Status::HttpError(401 | 403) => Err("INVALID WEB API KEY OR ACCOUNT".to_owned()),
            _ => Err(req.get_error_msg().to_owned()),
        }
    }
}

#[cfg(test)]
static TEST_TRANSPORT: Mutex<Option<Arc<dyn Transport>>> = Mutex::new(None);

/// Replaces the transport (tests).
#[cfg(test)]
pub fn set_test_transport(t: Option<Arc<dyn Transport>>) {
    *TEST_TRANSPORT
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = t;
}

/// The transport of the requests.
pub fn transport() -> Arc<dyn Transport> {
    #[cfg(test)]
    if let Some(t) = TEST_TRANSPORT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
    {
        return t;
    }
    Arc::new(HttpTransport)
}

/// The site.
const SITE: &str = "https://retroachievements.org";
/// The images' host (Batocera's).
const MEDIA: &str = "https://media.retroachievements.org";

/// `getApiUrl(method, parameters)`: a web API URL with the user's key.
fn api_url(method: &str, parameters: &str, api_key: &str) -> String {
    format!(
        "{SITE}/API/{method}.php?{parameters}&y={}",
        HttpReq::url_encode(api_key)
    )
}

// JSON ------------------------------------------------------------------------

/// Batocera's `jsonInt`: an int, or a string read as an int, 0 otherwise.
fn json_int(val: &Value, name: &str) -> i32 {
    match val.find_member(name) {
        Some(Value::Int(i)) => *i,
        Some(Value::Number(n)) => *n as i32,
        Some(v @ Value::String(_)) => string_util::to_integer(&v.get_string()),
        _ => 0,
    }
}

/// Batocera's `jsonString`: a string, or an int as text, `""` otherwise.
fn json_string(val: &Value, name: &str) -> String {
    match val.find_member(name) {
        Some(Value::Int(i)) => i.to_string(),
        Some(Value::Number(n)) if n.fract() == 0.0 => format!("{n:.0}"),
        Some(Value::Number(n)) => n.to_string(),
        Some(v @ Value::String(_)) => v.get_string().into_owned(),
        _ => String::new(),
    }
}

// Game info and user progress (H4) ---------------------------------------------

/// `Achievement`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Achievement {
    pub id: String,
    pub num_awarded: String,
    pub num_awarded_hardcore: String,
    pub title: String,
    pub description: String,
    pub points: String,
    pub true_ratio: String,
    pub author: String,
    pub date_modified: String,
    pub date_created: String,
    pub badge_name: String,
    pub display_order: i32,
    pub date_earned: String,
    pub date_earned_hardcore: String,
}

impl Achievement {
    /// Earned, in either mode.
    pub fn is_earned(&self) -> bool {
        !self.date_earned.is_empty() || !self.date_earned_hardcore.is_empty()
    }

    /// `getBadgeUrl`: the badge, or its locked version.
    pub fn badge_url(&self) -> String {
        self.badge_url_for(self.is_earned())
    }

    /// The badge when `earned`, else its locked version.
    #[must_use]
    pub fn badge_url_for(&self, earned: bool) -> String {
        if earned {
            format!("{MEDIA}/Badge/{}.png", self.badge_name)
        } else {
            format!("{MEDIA}/Badge/{}_lock.png", self.badge_name)
        }
    }
}

/// `GameInfoAndUserProgress`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameInfoAndUserProgress {
    /// 0 when the request failed (`title` then holds the error).
    pub id: i32,
    pub title: String,
    pub console_id: i32,
    pub image_icon: String,
    pub console_name: String,
    pub num_achievements: i32,
    pub achievements: Vec<Achievement>,
    pub num_awarded_to_user: i32,
    pub num_awarded_to_user_hardcore: i32,
    pub user_completion: String,
    pub user_completion_hardcore: String,
}

impl GameInfoAndUserProgress {
    /// `getImageUrl`: the game's icon.
    pub fn image_url(&self) -> String {
        format!("{MEDIA}{}", self.image_icon)
    }

    /// The points of the earned achievements and of all of them.
    pub fn points(&self) -> (i32, i32) {
        let mut user = 0;
        let mut total = 0;
        for a in &self.achievements {
            let points = string_util::to_integer(&a.points);
            if a.is_earned() {
                user += points;
            }
            total += points;
        }
        (user, total)
    }
}

/// `sortAchievements`: the earned ones first, then the hardcore ones, then
/// the display order.
fn sort_achievements(a: &Achievement, b: &Achievement) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if a.date_earned.is_empty() != b.date_earned.is_empty() {
        return if a.date_earned.is_empty() {
            Ordering::Greater
        } else {
            Ordering::Less
        };
    }
    if a.date_earned_hardcore.is_empty() != b.date_earned_hardcore.is_empty() {
        return if a.date_earned_hardcore.is_empty() {
            Ordering::Greater
        } else {
            Ordering::Less
        };
    }
    a.display_order.cmp(&b.display_order)
}

/// Parses an `API_GetGameInfoAndUserProgress` response.
pub fn parse_game_info_and_user_progress(json: &str) -> GameInfoAndUserProgress {
    let mut ret = GameInfoAndUserProgress::default();
    let doc = Document::parse(json.as_bytes());
    if doc.has_parse_error() {
        return ret;
    }
    let doc = doc.root();
    ret.id = json_int(doc, "ID");
    ret.title = json_string(doc, "Title");
    ret.console_id = json_int(doc, "ConsoleID");
    ret.image_icon = json_string(doc, "ImageIcon");
    ret.console_name = json_string(doc, "ConsoleName");
    ret.num_achievements = json_int(doc, "NumAchievements");
    ret.num_awarded_to_user = json_int(doc, "NumAwardedToUser");
    ret.num_awarded_to_user_hardcore = json_int(doc, "NumAwardedToUserHardcore");
    ret.user_completion = json_string(doc, "UserCompletion");
    ret.user_completion_hardcore = json_string(doc, "UserCompletionHardcore");

    for (_, a) in doc.get("Achievements").members() {
        ret.achievements.push(Achievement {
            id: json_string(a, "ID"),
            num_awarded: json_string(a, "NumAwarded"),
            num_awarded_hardcore: json_string(a, "NumAwardedHardcore"),
            title: json_string(a, "Title"),
            description: json_string(a, "Description"),
            points: json_string(a, "Points"),
            true_ratio: json_string(a, "TrueRatio"),
            author: json_string(a, "Author"),
            date_modified: json_string(a, "DateModified"),
            date_created: json_string(a, "DateCreated"),
            badge_name: json_string(a, "BadgeName"),
            display_order: json_int(a, "DisplayOrder"),
            date_earned: json_string(a, "DateEarned"),
            date_earned_hardcore: json_string(a, "DateEarnedHardcore"),
        });
    }
    ret.achievements.sort_by(sort_achievements);
    ret
}

/// `getGameInfoAndUserProgress(gameId)`: blocking. On an error, `id` is 0
/// and `title` holds the message.
pub fn get_game_info_and_user_progress(
    transport: &dyn Transport,
    account: &Account,
    game_id: i32,
) -> GameInfoAndUserProgress {
    if account.api_key.is_empty() {
        return GameInfoAndUserProgress {
            title: API_KEY_REQUIRED.to_owned(),
            ..GameInfoAndUserProgress::default()
        };
    }
    let url = api_url(
        "API_GetGameInfoAndUserProgress",
        &format!("u={}&g={game_id}", HttpReq::url_encode(&account.user)),
        &account.api_key,
    );
    match transport.fetch(&url, None) {
        Ok(body) => parse_game_info_and_user_progress(&body),
        Err(e) => GameInfoAndUserProgress {
            title: e,
            ..GameInfoAndUserProgress::default()
        },
    }
}

// User summary (H3) -----------------------------------------------------------

/// `Award`: a game's progress.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Award {
    pub num_possible_achievements: i32,
    pub possible_score: i32,
    pub num_achieved: i32,
    pub num_achieved_hardcore: i32,
    pub score_achieved: i32,
    pub score_achieved_hardcore: i32,
}

/// `RecentGame`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecentGame {
    pub game_id: String,
    pub console_id: String,
    pub console_name: String,
    pub title: String,
    pub image_icon: String,
    pub last_played: String,
}

/// `UserSummary` (the parts the screens use).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserSummary {
    pub username: String,
    pub recently_played: Vec<RecentGame>,
    pub member_since: String,
    pub total_points: String,
    pub total_true_points: String,
    pub total_softcore_points: String,
    pub rank: String,
    pub total_ranked: String,
    pub awarded: HashMap<String, Award>,
    pub user_pic: String,
    /// The status, or the error message of a failed request.
    pub status: String,
}

/// Parses an `API_GetUserSummary` response for `user`.
pub fn parse_user_summary(json: &str, user: &str) -> UserSummary {
    let mut ret = UserSummary::default();
    let doc = Document::parse(json.as_bytes());
    if doc.has_parse_error() {
        ret.status = "INVALID CONTENT".to_owned();
        return ret;
    }
    let doc = doc.root();
    user.clone_into(&mut ret.username);
    ret.member_since = json_string(doc, "MemberSince");
    ret.total_true_points = json_string(doc, "TotalTruePoints");
    ret.total_softcore_points = json_string(doc, "TotalSoftcorePoints");
    ret.total_points = json_string(doc, "TotalPoints");
    ret.rank = json_string(doc, "Rank");
    ret.total_ranked = json_string(doc, "TotalRanked");
    ret.user_pic = json_string(doc, "UserPic");
    ret.status = json_string(doc, "Status");

    let played = doc.get("RecentlyPlayed");
    for i in 0..played.size() {
        let recent = played.at(i);
        ret.recently_played.push(RecentGame {
            game_id: json_string(recent, "GameID"),
            console_id: json_string(recent, "ConsoleID"),
            console_name: json_string(recent, "ConsoleName"),
            title: json_string(recent, "Title"),
            image_icon: json_string(recent, "ImageIcon"),
            last_played: json_string(recent, "LastPlayed"),
        });
    }

    for (game_id, award) in doc.get("Awarded").members() {
        ret.awarded.insert(
            String::from_utf8_lossy(game_id).into_owned(),
            Award {
                num_possible_achievements: json_int(award, "NumPossibleAchievements"),
                possible_score: json_int(award, "PossibleScore"),
                num_achieved: json_int(award, "NumAchieved"),
                score_achieved: json_int(award, "ScoreAchieved"),
                num_achieved_hardcore: json_int(award, "NumAchievedHardcore"),
                score_achieved_hardcore: json_int(award, "ScoreAchievedHardcore"),
            },
        );
    }
    ret
}

/// `getUserSummary(userName, gameCount)`: blocking; on an error,
/// `username` is empty and `status` holds the message.
pub fn get_user_summary(
    transport: &dyn Transport,
    account: &Account,
    game_count: i32,
) -> UserSummary {
    if account.api_key.is_empty() {
        return UserSummary {
            status: API_KEY_REQUIRED.to_owned(),
            ..UserSummary::default()
        };
    }
    let url = api_url(
        "API_GetUserSummary",
        &format!(
            "u={}&g={game_count}&a={game_count}",
            HttpReq::url_encode(&account.user)
        ),
        &account.api_key,
    );
    match transport.fetch(&url, None) {
        Ok(body) => parse_user_summary(&body, &account.user),
        Err(e) => UserSummary {
            status: e,
            ..UserSummary::default()
        },
    }
}

/// `RetroAchievementGame`: a played game, as the profile lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RetroAchievementGame {
    pub id: String,
    pub name: String,
    pub console_name: String,
    pub last_played: String,
    pub badge: String,
    pub score_softcore: i32,
    pub score_hardcore: i32,
    pub possible_score: i32,
    pub won_achievements_softcore: i32,
    pub won_achievements_hardcore: i32,
    pub total_achievements: i32,
}

/// `RetroAchievementInfo`: the profile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RetroAchievementInfo {
    pub username: String,
    pub points: String,
    pub total_points: String,
    pub soft_points: String,
    pub rank: String,
    pub userpic: String,
    pub registered: String,
    pub error: String,
    pub games: Vec<RetroAchievementGame>,
}

/// `toRetroAchivementInfo`: the profile of a summary; the played games
/// without any achievement won are left out.
pub fn to_retro_achievement_info(summary: &UserSummary) -> RetroAchievementInfo {
    let mut info = RetroAchievementInfo::default();
    if summary.username.is_empty() && !summary.status.is_empty() {
        info.error.clone_from(&summary.status);
        return info;
    }

    info.userpic = format!("{MEDIA}{}", summary.user_pic);
    info.rank.clone_from(&summary.rank);
    if !summary.total_ranked.is_empty() && !summary.rank.is_empty() {
        info.rank = format!("{} / {}", summary.rank, summary.total_ranked);
    }
    info.points.clone_from(&summary.total_points);
    info.total_points.clone_from(&summary.total_true_points);
    info.soft_points = if summary.total_softcore_points.is_empty() {
        (string_util::to_integer(&info.total_points) - string_util::to_integer(&info.points))
            .to_string()
    } else {
        string_util::to_integer(&summary.total_softcore_points).to_string()
    };
    info.username.clone_from(&summary.username);
    info.registered.clone_from(&summary.member_since);

    for played in &summary.recently_played {
        let mut game = RetroAchievementGame {
            id: played.game_id.clone(),
            name: played.title.clone(),
            console_name: played.console_name.clone(),
            last_played: played.last_played.clone(),
            ..RetroAchievementGame::default()
        };
        if !played.image_icon.is_empty() {
            game.badge = format!("{MEDIA}{}", played.image_icon);
        }
        if let Some(award) = summary.awarded.get(&played.game_id) {
            if award.num_achieved == 0 && award.score_achieved == 0 {
                continue;
            }
            game.won_achievements_softcore = award.num_achieved;
            game.won_achievements_hardcore = award.num_achieved_hardcore;
            game.total_achievements = award.num_possible_achievements;
            game.score_softcore = award.score_achieved;
            game.score_hardcore = award.score_achieved_hardcore;
            game.possible_score = award.possible_score;
        }
        info.games.push(game);
    }
    info
}

// Login and token (H1, H2) -----------------------------------------------------

/// The message of a login without account.
pub const ACCOUNT_REQUIRED: &str =
    "A valid account is required. Please register an account on https://retroachievements.org";

/// `testAccount(username, password)`: the login token, or the error.
/// Blocking.
pub fn login(transport: &dyn Transport, user: &str, password: &str) -> Result<String, String> {
    if user.is_empty() || password.is_empty() {
        return Err(ACCOUNT_REQUIRED.to_owned());
    }
    let post = format!(
        "r=login2&u={}&p={}",
        HttpReq::url_encode(user),
        HttpReq::url_encode(password)
    );
    let body = transport.fetch(&format!("{SITE}/dorequest.php"), Some(&post))?;
    let doc = Document::parse(body.as_bytes());
    if doc.has_parse_error() || !doc.root().has_member("Success") {
        return Err("Unable to parse response".to_owned());
    }
    let doc = doc.root();
    if *doc.get("Success") == Value::True {
        return Ok(doc.get("Token").get_string().into_owned());
    }
    Err(doc.get("Error").get_string().into_owned())
}

/// How long a token is trusted before it is renewed (Batocera's
/// `NetworkThread` renews it every 120 minutes).
pub const TOKEN_REFRESH: Duration = Duration::from_hours(2);

thread_local! {
    /// When the token was last checked in this session.
    static TOKEN_CHECKED: RefCell<Option<Instant>> = const { RefCell::new(None) };
}

/// H2, lean: Batocera renews the token every 120 minutes on a timer
/// thread; here a screen that makes a request anyway asks for the renewal
/// (no timer): the stored password when the token was not checked in the
/// last 120 minutes of this session. The login runs with the screen's
/// request; [`apply_token`] stores its result on the UI thread.
pub fn token_renewal() -> Option<(String, String)> {
    if !is_active() {
        return None;
    }
    let due = TOKEN_CHECKED.with(|c| c.borrow().is_none_or(|t| t.elapsed() >= TOKEN_REFRESH));
    let password = system_conf::get(PASSWORD);
    if !due || password.is_empty() {
        return None;
    }
    TOKEN_CHECKED.with(|c| *c.borrow_mut() = Some(Instant::now()));
    Some((user_name(), password))
}

/// Stores a renewed token (UI thread); an error keeps the old one (the
/// network may be down).
pub fn apply_token(result: Result<String, String>) {
    match result {
        Ok(token) if !token.is_empty() => {
            if system_conf::set(TOKEN, &token) {
                sync_retroarch_options();
                settings::save_file();
            }
        }
        Ok(_) => {}
        Err(e) => log::warn!("RetroAchievements: token renewal failed: {e}"),
    }
}

// RetroArch (unlocking in emulator mode) --------------------------------------

/// Writes RetroArch's RetroAchievements settings as options of the
/// options engine (`global.retroarch.<key>`), so that `%RETROARCHCONFIG%`
/// gives them to RetroArch (Batocera's configgen does this at launch).
/// When RetroAchievements is off, `cheevos_enable` is `false` and the
/// other keys are removed (nothing is written for a user who never
/// enabled it). The password is not given to RetroArch: the token is.
pub fn sync_retroarch_options() {
    let enabled = is_enabled();
    let set = |key: &str, value: &str| {
        system_conf::set(&format!("{RETROARCH_PREFIX}{key}"), value);
    };
    let had = !system_conf::get(&format!("{RETROARCH_PREFIX}cheevos_enable")).is_empty();
    if !enabled && !had {
        return;
    }
    let bool_text = |b: bool| if b { "true" } else { "false" };
    set("cheevos_enable", bool_text(enabled));
    let on = |value: String| if enabled { value } else { String::new() };
    set("cheevos_username", &on(user_name()));
    set("cheevos_token", &on(system_conf::get(TOKEN)));
    for (key, retroarch, _, _) in UNLOCK_OPTIONS {
        set(
            retroarch,
            &on(bool_text(system_conf::get_bool(key, false)).to_owned()),
        );
    }
    let sound = system_conf::get(SOUND);
    set(
        "cheevos_unlock_sound_enable",
        &on(bool_text(!sound.is_empty() && sound != "none").to_owned()),
    );
}

/// The unlock sounds (Batocera's `getRetroachievementsSoundsList`): the
/// `.ogg` files of the system and user sound folders, by name.
pub fn unlock_sounds() -> Vec<String> {
    let paths = crate::core::paths::get();
    let mut sounds = Vec::new();
    for dir in [
        &paths.retroachievement_sounds,
        &paths.user_retroachievement_sounds,
    ] {
        if dir.is_empty() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(stem) = name.strip_suffix(".ogg")
                && !sounds.iter().any(|s| s == stem)
            {
                sounds.push(stem.to_owned());
            }
        }
    }
    sounds.sort();
    sounds
}

// MiSTer ----------------------------------------------------------------------

/// The RetroAchievements configuration file of a Main_MiSTer that earns
/// achievements (odelot's fork: `username`, `password`, `hardcore`, and
/// its own keys).
pub const MISTER_CONFIG: &str = "/media/fat/retroachievements.cfg";
/// Main_MiSTer's binary when its process is not found.
pub const MISTER_BINARY: &str = "/media/fat/MiSTer";
/// rcheevos' user agent clause (`rcheevos/<version>`), in any binary
/// built with rcheevos' client.
const RCHEEVOS_MARKER: &[u8] = b"rcheevos/";

/// A Main_MiSTer able to unlock achievements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MisterUnlock {
    /// Its configuration file.
    pub config_path: String,
}

/// This session's detection of a Main_MiSTer that unlocks achievements.
#[derive(Clone, Debug, Default)]
pub enum MisterDetection {
    /// Not looked for yet: RETROACHIEVEMENTS SETTINGS not opened in
    /// MiSTer mode, or a change since that may give another answer
    /// ([`reset_mister_unlock`]).
    #[default]
    NotYet,
    /// Looked for: the Main found, if any.
    Done(Option<MisterUnlock>),
}

impl MisterDetection {
    /// The Main found (`None` before the detection or without one).
    fn found(&self) -> Option<MisterUnlock> {
        match self {
            Self::NotYet => None,
            Self::Done(found) => found.clone(),
        }
    }

    /// Whether the detection was made.
    fn is_done(&self) -> bool {
        matches!(self, Self::Done(_))
    }
}

/// This session's detection.
static MISTER_SUPPORT: std::sync::Mutex<MisterDetection> =
    std::sync::Mutex::new(MisterDetection::NotYet);

/// [`MISTER_SUPPORT`], locked.
fn mister_support() -> std::sync::MutexGuard<'static, MisterDetection> {
    MISTER_SUPPORT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Forgets the detection: the next opening of RETROACHIEVEMENTS SETTINGS
/// looks again (after an update, an install or a rollback of the
/// RetroAchievements Main, or a change of `MiSTer.ini`'s `main=` lines).
pub fn reset_mister_unlock() {
    #[cfg(test)]
    TEST_MISTER_SUPPORT.with(|s| *s.borrow_mut() = MisterDetection::NotYet);
    #[cfg(not(test))]
    {
        *mister_support() = MisterDetection::NotYet;
    }
}

#[cfg(test)]
thread_local! {
    static TEST_MISTER_SUPPORT: RefCell<MisterDetection> =
        const { RefCell::new(MisterDetection::NotYet) };
}

/// Tests: what the detection found.
#[cfg(test)]
pub fn set_mister_unlock_for_test(support: MisterDetection) {
    TEST_MISTER_SUPPORT.with(|s| *s.borrow_mut() = support);
}

/// The Main_MiSTer able to unlock achievements, as this session's
/// detection found it (decision: display only unless a Main_MiSTer with
/// RetroAchievements support is detected). `None` before the detection
/// ([`detect_mister_unlock`]) and without one: the screens are then
/// viewers only.
pub fn mister_unlock_support() -> Option<MisterUnlock> {
    #[cfg(test)]
    {
        TEST_MISTER_SUPPORT.with(|s| s.borrow().found())
    }
    #[cfg(not(test))]
    {
        mister_support().found()
    }
}

/// Whether this session's detection was made.
pub fn mister_unlock_detected() -> bool {
    #[cfg(test)]
    {
        TEST_MISTER_SUPPORT.with(|s| s.borrow().is_done())
    }
    #[cfg(not(test))]
    {
        mister_support().is_done()
    }
}

/// Detects, once per session (until [`reset_mister_unlock`]), a
/// Main_MiSTer that earns achievements: one of [`mister_main_candidates`]
/// holds rcheevos' user agent marker. The only one known is odelot's
/// experimental fork (2026), whose cores also need its changes; Update_All
/// and MiSTerStation's installer put it beside the official Main as
/// `MiSTer_RA`, which `MiSTer.ini`'s `[RA_*] main=MiSTer_RA` starts for
/// the cores launched as `RA_<core>`: the menu itself runs the official
/// Main then. Reads the binaries in 64 KB chunks: to be called off the UI
/// thread (RETROACHIEVEMENTS SETTINGS does it behind its busy popup).
#[must_use]
pub fn detect_mister_unlock() -> Option<MisterUnlock> {
    if let MisterDetection::Done(found) = mister_support().clone() {
        return found;
    }
    let started = std::time::Instant::now();
    let candidates = mister_main_candidates(
        std::path::Path::new("/proc"),
        std::path::Path::new(MISTER_ROOT),
    );
    let found = candidates.iter().find(|b| has_rcheevos_marker(b));
    log::info!(
        "RetroAchievements: {} in {} ms ({} checked)",
        found.map_or_else(
            || "no Main_MiSTer with rcheevos".to_owned(),
            |b| format!("{} has rcheevos", b.display())
        ),
        started.elapsed().as_millis(),
        candidates.len()
    );
    let support = found.map(|_| MisterUnlock {
        config_path: MISTER_CONFIG.to_owned(),
    });
    *mister_support() = MisterDetection::Done(support.clone());
    support
}

/// Main_MiSTer's root (`getRootDir()`).
const MISTER_ROOT: &str = "/media/fat";

/// The Main_MiSTer binaries that may run a core, in this order: the
/// running one (`/proc/<pid of MiSTer>/exe`, else `/media/fat/MiSTer`),
/// then each other Main a `main=` line of `MiSTer.ini` names (any section:
/// Main restarts into it when a core of that section loads; a relative
/// name is under Main's root, Main's `getFullPath`), without duplicates
/// or missing files.
#[must_use]
pub fn mister_main_candidates(
    proc: &std::path::Path,
    root: &std::path::Path,
) -> Vec<std::path::PathBuf> {
    let mut out = vec![main_mister_binary(proc)];
    if let Ok(ini) = std::fs::read(root.join("MiSTer.ini")) {
        for value in ini_main_values(&String::from_utf8_lossy(&ini)) {
            let path = if value.starts_with('/') {
                std::path::PathBuf::from(&value)
            } else {
                root.join(&value)
            };
            if !out.contains(&path) && path.is_file() {
                out.push(path);
            }
        }
    }
    out
}

/// The values of the `main=` lines of a `MiSTer.ini` text, as Main reads
/// a line (`;` ends it, the name any case, `=` or blanks after it).
fn ini_main_values(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let line = line.split(';').next().unwrap_or("").trim();
            let rest = line
                .get(..4)
                .filter(|n| n.eq_ignore_ascii_case("main"))
                .map(|_| &line[4..])?;
            let rest = rest.strip_prefix(|c: char| c == '=' || c.is_ascii_whitespace())?;
            let value = rest.trim_start_matches(|c: char| c == '=' || c.is_ascii_whitespace());
            (!value.is_empty()).then(|| value.to_owned())
        })
        .collect()
}

/// The binary of the running `MiSTer` process under `proc`, else
/// [`MISTER_BINARY`].
pub fn main_mister_binary(proc: &std::path::Path) -> std::path::PathBuf {
    let running = std::fs::read_dir(proc).ok().and_then(|dir| {
        dir.flatten().find_map(|entry| {
            let name = entry.file_name();
            let pid = name.to_str()?;
            if !pid.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let comm = std::fs::read_to_string(entry.path().join("comm")).ok()?;
            (comm.trim_end() == "MiSTer").then(|| entry.path().join("exe"))
        })
    });
    running.unwrap_or_else(|| std::path::PathBuf::from(MISTER_BINARY))
}

/// Whether the file at `path` holds rcheevos' marker, read in 64 KB
/// chunks (the end of each chunk kept for a marker across two).
pub fn has_rcheevos_marker(path: &std::path::Path) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let keep = RCHEEVOS_MARKER.len() - 1;
    let mut buf = vec![0u8; 64 * 1024 + keep];
    let mut held = 0;
    loop {
        let n = match file.read(&mut buf[held..]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => n,
        };
        let end = held + n;
        if buf[..end]
            .windows(RCHEEVOS_MARKER.len())
            .any(|w| w == RCHEEVOS_MARKER)
        {
            return true;
        }
        let tail = keep.min(end);
        buf.copy_within(end - tail..end, 0);
        held = tail;
    }
}

/// The key of a configuration line (`key=value`, the key trimmed), `None`
/// for a comment or a line without `=`.
fn mister_config_key(line: &str) -> Option<&str> {
    if line.starts_with('#') {
        return None;
    }
    line.split_once('=').map(|(k, _)| k.trim())
}

/// What a Main_MiSTer configuration holds of the menu's values (`None`:
/// no such line). As Main_MiSTer reads it: the last line of a key wins,
/// the value's leading blanks skipped, `hardcore` a number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MisterConfig {
    pub username: Option<String>,
    pub password: Option<String>,
    pub hardcore: Option<bool>,
}

impl MisterConfig {
    pub fn parse(text: &str) -> Self {
        let mut config = Self::default();
        for line in text.lines() {
            let Some(key) = mister_config_key(line) else {
                continue;
            };
            let value = line
                .split_once('=')
                .map_or("", |(_, v)| v.trim_start_matches([' ', '\t']));
            if key.eq_ignore_ascii_case("username") {
                config.username = Some(value.to_owned());
            } else if key.eq_ignore_ascii_case("password") {
                config.password = Some(value.to_owned());
            } else if key.eq_ignore_ascii_case("hardcore") {
                config.hardcore = Some(crate::core::utils::c_num::atoi(value) != 0);
            }
        }
        config
    }

    /// RetroAchievements on there: a user name and a password.
    pub fn has_account(&self) -> bool {
        self.username.as_deref().is_some_and(|u| !u.is_empty())
            && self.password.as_deref().is_some_and(|p| !p.is_empty())
    }
}

/// The configuration of the Main_MiSTer `support` detected (empty when it
/// does not exist yet).
pub fn read_mister_config(support: &MisterUnlock) -> MisterConfig {
    MisterConfig::parse(&std::fs::read_to_string(&support.config_path).unwrap_or_default())
}

/// The values RETROACHIEVEMENTS SETTINGS shows of Main_MiSTer's
/// configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MisterMenuValues {
    pub enabled: bool,
    pub username: String,
    pub password: String,
    pub hardcore: bool,
}

impl MisterMenuValues {
    /// The settings' values.
    pub fn current() -> Self {
        Self {
            enabled: is_enabled(),
            username: user_name(),
            password: system_conf::get(PASSWORD),
            hardcore: system_conf::get_bool(UNLOCK_OPTIONS[0].0, false),
        }
    }
}

/// The settings take what Main_MiSTer's configuration `file` holds (the
/// menu then shows what Main_MiSTer uses): its account, when it has one
/// (RetroAchievements then on), and its hardcore switch.
pub fn seed_from_mister_config(file: &MisterConfig) {
    if file.has_account() {
        let set = |key: &str, value: &Option<String>| {
            if let Some(value) = value
                && system_conf::get(key) != *value
            {
                system_conf::set(key, value);
            }
        };
        set(USERNAME, &file.username);
        set(PASSWORD, &file.password);
        if !is_enabled() {
            system_conf::set_bool(ENABLED, true);
        }
    }
    if let Some(hardcore) = file.hardcore
        && system_conf::get_bool(UNLOCK_OPTIONS[0].0, false) != hardcore
    {
        system_conf::set_bool(UNLOCK_OPTIONS[0].0, hardcore);
    }
}

/// The lines of Main_MiSTer's configuration `file` to change for the menu
/// values `after`, shown as `before` (`Some`: set, `None`: removed): only
/// what the user changed in the menu, or what the file lacks. Turned off
/// in the menu, the account lines go (Main_MiSTer then earns nothing);
/// left off, nothing is removed.
pub fn mister_edits(
    file: &MisterConfig,
    before: &MisterMenuValues,
    after: &MisterMenuValues,
) -> Vec<(&'static str, Option<String>)> {
    let mut edits = Vec::new();
    if after.enabled && !after.username.is_empty() {
        if file.username.as_deref() != Some(after.username.as_str()) {
            edits.push(("username", Some(after.username.clone())));
        }
        if file.password.as_deref() != Some(after.password.as_str()) {
            edits.push(("password", Some(after.password.clone())));
        }
    } else if before.enabled && !after.enabled {
        if file.username.is_some() {
            edits.push(("username", None));
        }
        if file.password.is_some() {
            edits.push(("password", None));
        }
    }
    // (the menu shows the file's switch; Main_MiSTer's default is off: an
    // absent line stays absent when off)
    if file.hardcore.unwrap_or(false) != after.hardcore {
        let value = if after.hardcore { "1" } else { "0" };
        edits.push(("hardcore", Some(value.to_owned())));
    }
    edits
}

/// The text of the Main_MiSTer configuration `old` with `edits` (key, new
/// value or `None` to remove it): the first line of an edited key takes
/// its value, its later lines go; a key the file lacks is added at the
/// end; every other line, comment and the file's line ends (LF or CRLF)
/// kept. A value holding a line break is refused (it would make another
/// line).
pub fn mister_config_text(
    old: &str,
    edits: &[(&'static str, Option<String>)],
) -> Result<String, String> {
    if let Some((key, _)) = edits
        .iter()
        .find(|(_, v)| v.as_deref().is_some_and(|v| v.contains(['\r', '\n'])))
    {
        return Err(format!("the {key} holds a line break"));
    }
    let eol = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let mut written = vec![false; edits.len()];
    let mut out = String::with_capacity(old.len() + 64);
    let push = |out: &mut String, line: &str| {
        out.push_str(line);
        out.push_str(eol);
    };
    for line in old.lines() {
        let edit = mister_config_key(line).and_then(|k| {
            edits
                .iter()
                .position(|(name, _)| name.eq_ignore_ascii_case(k))
        });
        match edit {
            Some(i) => {
                if let (false, Some(value)) = (written[i], &edits[i].1) {
                    push(&mut out, &format!("{}={value}", edits[i].0));
                }
                written[i] = true;
            }
            None => push(&mut out, line),
        }
    }
    for (i, (name, value)) in edits.iter().enumerate() {
        if let (false, Some(value)) = (written[i], value) {
            push(&mut out, &format!("{name}={value}"));
        }
    }
    Ok(out)
}

/// Writes to the configuration of the Main_MiSTer `support` detected what
/// changed in the menu ([`mister_edits`] of the configuration `file` read
/// when the menu opened, the values `before` it showed and the values
/// `after` it closed with), nothing when nothing did; the file is
/// replaced through a temporary file. Main_MiSTer reads it when a core
/// loads.
pub fn write_mister_config(
    support: &MisterUnlock,
    file: &MisterConfig,
    before: &MisterMenuValues,
    after: &MisterMenuValues,
) {
    let edits = mister_edits(file, before, after);
    if edits.is_empty() {
        return;
    }
    let path = std::path::Path::new(&support.config_path);
    let old = std::fs::read_to_string(path).unwrap_or_default();
    let new = match mister_config_text(&old, &edits) {
        Ok(new) => new,
        Err(e) => {
            log::error!("RetroAchievements: {} not written: {e}", path.display());
            return;
        }
    };
    if new == old {
        return;
    }
    let tmp = path.with_extension("cfg.tmp");
    let written = std::fs::write(&tmp, &new).and_then(|()| std::fs::rename(&tmp, path));
    match written {
        Ok(()) => log::info!("RetroAchievements: {} written", path.display()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            log::error!("RetroAchievements: cannot write {}: {e}", path.display());
        }
    }
}

// Session cache ---------------------------------------------------------------

/// The results of this session's requests (memory only).
pub mod cache {
    use super::*;

    /// How long a result is reused: a game played meanwhile updates the
    /// site.
    pub const LIFETIME: Duration = Duration::from_mins(5);
    /// The most games kept.
    pub const MAX_GAMES: usize = 16;

    #[derive(Default)]
    struct Cache {
        profile: Option<(Instant, RetroAchievementInfo)>,
        games: Vec<(Instant, GameInfoAndUserProgress)>,
    }

    thread_local! {
        static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
    }

    /// The cached profile, if fresh.
    pub fn profile() -> Option<RetroAchievementInfo> {
        CACHE.with(|c| {
            c.borrow()
                .profile
                .as_ref()
                .filter(|(t, _)| t.elapsed() < LIFETIME)
                .map(|(_, p)| p.clone())
        })
    }

    pub fn set_profile(info: &RetroAchievementInfo) {
        CACHE.with(|c| c.borrow_mut().profile = Some((Instant::now(), info.clone())));
    }

    /// The cached progress of a game, if fresh.
    pub fn game(id: i32) -> Option<GameInfoAndUserProgress> {
        CACHE.with(|c| {
            c.borrow()
                .games
                .iter()
                .find(|(t, g)| g.id == id && t.elapsed() < LIFETIME)
                .map(|(_, g)| g.clone())
        })
    }

    pub fn set_game(info: &GameInfoAndUserProgress) {
        CACHE.with(|c| {
            let mut c = c.borrow_mut();
            c.games.retain(|(_, g)| g.id != info.id);
            if c.games.len() >= MAX_GAMES {
                c.games.remove(0);
            }
            c.games.push((Instant::now(), info.clone()));
        });
    }

    /// Forgets everything (a game was launched, the account changed).
    pub fn clear() {
        CACHE.with(|c| *c.borrow_mut() = Cache::default());
    }
}

// Local games -----------------------------------------------------------------

/// `GuiRetroAchievements::getFileData(cheevosGameId)`: the local game with
/// that RetroAchievements id, on a system with achievements.
pub fn find_game(cheevos_id: &str) -> Option<FileDataRef> {
    if cheevos_id.is_empty() {
        return None;
    }
    system_data::system_vector()
        .iter()
        .filter(|sys| sys.is_cheevos_supported())
        .find_map(|sys| {
            sys.get_root_folder()
                .get_files_recursive(FileType::Game as u32, false)
                .into_iter()
                .find(|f| f.metadata.borrow().get("cheevosId") == cheevos_id)
        })
}

/// The local games with a RetroAchievements id, by id (the first one of
/// each id, in system order): one walk for a whole screen, where Batocera
/// walks every game for each row.
pub fn local_games() -> HashMap<String, FileDataRef> {
    let mut games = HashMap::new();
    for sys in system_data::system_vector() {
        if !sys.is_cheevos_supported() {
            continue;
        }
        for file in sys
            .get_root_folder()
            .get_files_recursive(FileType::Game as u32, false)
        {
            let id = file.metadata.borrow().get("cheevosId").to_owned();
            if !id.is_empty() {
                games.entry(id).or_insert(file);
            }
        }
    }
    games
}

// Indexing (H5) ---------------------------------------------------------------

/// The hashes of the games with achievements of a console: upper-case
/// hash → game id.
pub type HashLibrary = HashMap<String, String>;

/// Parses an `API_GetGameList` response (`h=1`) into `library`.
pub fn parse_game_list(json: &str, library: &mut HashLibrary) -> Result<(), String> {
    let doc = Document::parse(json.as_bytes());
    if doc.has_parse_error() || !doc.root().is_array() {
        return Err("Unable to parse response".to_owned());
    }
    let games = doc.root();
    for i in 0..games.size() {
        let game = games.at(i);
        let id = json_string(game, "ID");
        if id.is_empty() || json_int(game, "NumAchievements") == 0 {
            continue;
        }
        let hashes = game.get("Hashes");
        for h in 0..hashes.size() {
            let hash = hashes.at(h).get_string().to_uppercase();
            if !hash.is_empty() {
                library.insert(hash, id.clone());
            }
        }
    }
    Ok(())
}

/// `getCheevosHashes()`, per console: the hash library of `consoles`
/// (`API_GetGameList`, games with achievements only, with their hashes).
/// Batocera downloads RetroAchievements' whole hash library and the list
/// of official games (several MB); this asks only for the consoles of the
/// games to index. Blocking.
pub fn get_game_list(
    transport: &dyn Transport,
    account: &Account,
    consoles: &[u16],
) -> Result<HashLibrary, String> {
    if account.api_key.is_empty() {
        return Err(API_KEY_REQUIRED.to_owned());
    }
    let mut library = HashLibrary::new();
    for console in consoles {
        let url = api_url(
            "API_GetGameList",
            &format!("i={console}&f=1&h=1"),
            &account.api_key,
        );
        let body = transport
            .fetch(&url, None)
            .map_err(|e| format!("Error while accessing retroachievements hashlibrary :\n{e}"))?;
        parse_game_list(&body, &mut library)?;
    }
    Ok(library)
}

/// The hashes an indexing run computes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexType {
    /// `HASH_CHEEVOS_MD5`.
    Cheevos,
    /// `HASH_ALL`: the netplay CRC32 too.
    All,
    /// `HASH_NETPLAY_CRC`: the netplay CRC32 only (NETPLAY SETTINGS of a
    /// Batocera installation).
    Netplay,
}

/// The RetroAchievements hash of the games of systems with achievements.
const CHEEVOS_SPEC: HashSpec = HashSpec {
    key: hasher::CHEEVOS.key,
    param: |game| {
        if game.get_system().is_cheevos_supported() {
            cheevos::game_console(game)
        } else {
            None
        }
    },
    compute: hasher::CHEEVOS.compute,
};

/// The netplay CRC32 of the games of systems with netplay.
const NETPLAY_SPEC: HashSpec = HashSpec {
    key: hasher::CRC32.key,
    param: |game| game.get_system().is_netplay_supported().then_some(0),
    compute: hasher::CRC32.compute,
};

/// The games a run hashes (`ThreadedHasher::start`'s search queue): the
/// games of the visible game systems with achievements (and with netplay
/// for [`IndexType::All`]), not hashed yet unless `force`; and the
/// RetroAchievements consoles of the games to hash for achievements.
pub fn games_to_index(
    kind: IndexType,
    force: bool,
    systems: Option<&HashSet<String>>,
) -> (Vec<FileDataRef>, Vec<u16>) {
    let mut games = Vec::new();
    let mut consoles = Vec::new();
    for sys in system_data::system_vector() {
        if sys.is_group_system() || sys.is_collection() {
            continue;
        }
        let take_netplay = kind != IndexType::Cheevos && sys.is_netplay_supported();
        let take_cheevos = kind != IndexType::Netplay && sys.is_cheevos_supported();
        if !take_netplay && !take_cheevos {
            continue;
        }
        if systems.is_some_and(|s| !s.contains(sys.get_name())) {
            continue;
        }
        if !sys.is_game_system() {
            continue;
        }
        let hidden = if sys.is_group_child_system() {
            sys.is_hidden()
        } else {
            !sys.is_visible()
        };
        if hidden {
            continue;
        }

        let console = cheevos::system_console(&sys);
        for file in sys
            .get_root_folder()
            .get_files_recursive(FileType::Game as u32, false)
        {
            // (nothing to hash yet)
            if file.is_remote() {
                continue;
            }
            let (net_play, cheevos) = {
                let md = file.metadata.borrow();
                (
                    take_netplay && (force || md.get("crc32").is_empty()),
                    take_cheevos
                        && (force || md.get("cheevosHash").is_empty())
                        && cheevos::game_console(&file).is_some(),
                )
            };
            if cheevos && console != 0 && !consoles.contains(&console) {
                consoles.push(console);
            }
            if net_play || cheevos {
                games.push(file);
            }
        }
    }
    (games, consoles)
}

/// Sets a game's `cheevosId` from its `cheevosHash` and the library (the
/// game id, or `""` when the hash is not a game with achievements);
/// nothing without a hash. Saved to the recovery journal when changed.
pub fn apply_library(game: &FileData, library: &HashLibrary) {
    let hash = game.metadata.borrow().get("cheevosHash").to_uppercase();
    if hash.is_empty() {
        return;
    }
    let id = library.get(&hash).cloned().unwrap_or_default();
    let changed = {
        let mut md = game.metadata.borrow_mut();
        if md.get("cheevosId") == id {
            false
        } else {
            md.set("cheevosId", id);
            true
        }
    };
    if changed {
        gamelist::save_to_gamelist_recovery(game);
    }
}

/// A library download's result handler, kept on the UI thread while the
/// download runs.
type LibraryHandler = Box<dyn FnOnce(Result<HashLibrary, String>)>;

thread_local! {
    /// The silent downloads running, by number (their handlers).
    static DOWNLOADS: RefCell<HashMap<u64, LibraryHandler>> = RefCell::new(HashMap::new());
    static NEXT_DOWNLOAD: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// A library download is running (an indexing run is starting).
    static DOWNLOADING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `ThreadedHasher::start(window, type, forceAllGames, silent)`: hashes
/// the games to index in the background and matches them against
/// RetroAchievements' library. With a run going, asks whether to stop it
/// (nothing when `silent`); with nothing to hash, says so (nothing when
/// `silent`). The library is downloaded first, under the busy popup
/// (silently on the background worker when `silent`); a download error
/// is shown (logged when `silent`). `systems`: only the systems of these
/// names (INDEX GAMES). To be called on the UI thread.
pub fn start_indexing(
    kind: IndexType,
    force: bool,
    silent: bool,
    systems: Option<&HashSet<String>>,
) {
    if DOWNLOADING.with(std::cell::Cell::get) {
        return;
    }
    if hasher::is_running() && (silent || !hasher::check_close_if_running()) {
        return;
    }

    let (games, consoles) = games_to_index(kind, force, systems);
    if games.is_empty() {
        if !silent {
            window::push_gui(gui_component::make(GuiMsgBox::new(tr(
                "NO GAMES FIT THAT CRITERIA.",
            ))));
        }
        return;
    }

    let account = Account::current();
    let transport = transport();
    let fetched = consoles.clone();
    let fetch = move || {
        if fetched.is_empty() {
            // netplay only
            return Ok(HashLibrary::new());
        }
        get_game_list(transport.as_ref(), &account, &fetched)
    };
    let done: LibraryHandler = Box::new(move |result| {
        DOWNLOADING.with(|d| d.set(false));
        match result {
            Ok(library) => run_hasher(kind, force, games, &consoles, library),
            Err(e) => {
                log::error!("Game Hash failed : {e}");
                if !silent {
                    window::push_gui(gui_component::make(GuiMsgBox::new(&e)));
                }
            }
        }
    });
    DOWNLOADING.with(|d| d.set(true));

    if silent {
        let id = NEXT_DOWNLOAD.with(|n| {
            n.set(n.get() + 1);
            n.get()
        });
        DOWNLOADS.with(|d| d.borrow_mut().insert(id, done));
        let ui = window::ui_thread();
        run_in_background(move || {
            let result = fetch();
            ui.post(move || {
                if let Some(done) = DOWNLOADS.with(|d| d.borrow_mut().remove(&id)) {
                    done(result);
                }
            });
        });
    } else {
        window::push_gui(gui_component::make(GuiLoading::new(
            tr("PLEASE WAIT"),
            move |_| fetch(),
            Some(done),
        )));
    }
}

/// Starts the hasher once the library of `consoles` is known (UI thread).
fn run_hasher(
    kind: IndexType,
    force: bool,
    games: Vec<FileDataRef>,
    consoles: &[u16],
    library: HashLibrary,
) {
    // Batocera bug fixed: only the games it hashed got their id, so a game
    // indexed before its achievements were published never got one
    // without hashing every game again. The games of the same consoles
    // already hashed now get their id from the new library (no file read).
    if !force {
        for sys in system_data::system_vector() {
            if sys.is_collection()
                || sys.is_group_system()
                || !sys.is_cheevos_supported()
                || !consoles.contains(&cheevos::system_console(&sys))
            {
                continue;
            }
            for file in sys
                .get_root_folder()
                .get_files_recursive(FileType::Game as u32, false)
            {
                apply_library(&file, &library);
            }
        }
    }

    // Batocera: an empty library leaves nothing to hash
    let games = if library.is_empty() && kind == IndexType::Cheevos {
        Vec::new()
    } else {
        games
    };
    if games.is_empty() {
        window::display_notification_message(
            "\u{F002} INDEXING COMPLETED. UPDATE GAMELISTS TO APPLY CHANGES.",
            -1,
        );
        return;
    }

    let specs = match kind {
        IndexType::Cheevos => vec![CHEEVOS_SPEC],
        IndexType::All => vec![NETPLAY_SPEC, CHEEVOS_SPEC],
        IndexType::Netplay => vec![NETPLAY_SPEC],
    };
    let title = match kind {
        IndexType::Cheevos => "SEARCHING RETROACHIEVEMENTS",
        IndexType::All | IndexType::Netplay => "SEARCHING NETPLAY GAMES",
    };
    hasher::start(
        HasherRun {
            title: title.to_owned(),
            games,
            specs,
            force,
            completed_message: Some(
                "INDEXING COMPLETED. UPDATE GAMELISTS TO APPLY CHANGES.".to_owned(),
            ),
            on_game_hashed: Some(Box::new(move |game: &FileDataRef| {
                apply_library(game, &library);
            })),
        },
        true,
    );
}

/// FIND ALL GAMES WITH NETPLAY/ACHIEVEMENTS (OTHER SETTINGS, tools):
/// Batocera's `ThreadedHasher::start(HASH_ALL, forceAllGames = true)`.
pub fn find_all_games() {
    start_indexing(IndexType::All, true, false, None);
}

/// INDEX NEW GAMES AT STARTUP (`CheevosCheckIndexesAtStart`, and on a
/// Batocera installation with netplay on `NetPlayCheckIndexesAtStart`,
/// both off by default): the games not indexed yet, silently. For the
/// integrator to call once the systems are loaded (Batocera:
/// `SystemData::loadConfig`).
pub fn index_at_startup() {
    let cheevos = settings::get_bool("CheevosCheckIndexesAtStart") && is_enabled();
    let netplay = crate::app::file_data::netplay::is_enabled()
        && settings::get_bool("NetPlayCheckIndexesAtStart");
    let kind = match (cheevos, netplay) {
        (true, true) => IndexType::All,
        (true, false) => IndexType::Cheevos,
        (false, true) => IndexType::Netplay,
        (false, false) => return,
    };
    if !hasher::is_running() {
        start_indexing(kind, false, true, None);
    }
}

#[cfg(test)]
pub(crate) mod tests;
