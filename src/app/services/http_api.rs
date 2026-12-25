//! The web API's routes: Batocera's `HttpServerThread::run` (the route
//! table) and `HttpApi` (the JSON of systems and games, metadata and
//! media import), re-implemented from their behavior. Not an ES file.
//!
//! ```text
//! GET  /caps                         capabilities (version)
//! GET  /restart                      reboots the system        (destructive)
//! GET  /quit                         quits                     (destructive)
//! GET  /quit?confirm=menu            opens the QUIT menu
//! GET  /quit?confirm=switchscreen    asks whether to switch the screen, quits on YES
//! GET  /emukill                      ends the running game
//! GET  /reloadgames                  reloads the game lists
//! GET  /romm_sync                    synchronizes the RomM library (?full=1: all of it)
//! POST /messagebox                   text/plain body: a message box
//! POST /notify                       text/plain body: a toast
//! POST /launch                       text/plain body: a game's path
//! POST /input                        text/plain body: an input name (a, b, up...)
//! GET  /runningGame                  the running game (201 when none)
//! GET  /runningGame/savestates       its save states, the newest first
//! POST /runningGame/savestates/load  text/plain body: a state's id (slot); the game starts again from it
//! GET  /runningGame/achievements     its achievements, the earned ones first
//! GET  /runningGame/achievements/summary  "40% (4 of 10)" (text)
//! GET  /music, POST /music/...        the menu music (see `http_music`)
//! GET  /web/..., POST /web/...       what the web page needs besides (see `http_web`)
//! GET  /isIdle                       [ true ] (200) or [ false ] (201)
//! GET  /systems                      every system
//! GET  /systems/{s}                  one system (?localpaths=true)
//! GET  /systems/{s}/logo             the theme's system logo
//! GET  /systems/{s}/games            the system's games
//! GET  /systems/{s}/games/{id}       one game (?localpaths=true)
//! POST /systems/{s}/games/{id}       application/json body: metadata to set
//! GET  /systems/{s}/games/{id}/media/{type}
//! POST /systems/{s}/games/{id}/media/{type}   the file, with its Content-Type
//! POST /addgames/{s}                 a partial gamelist.xml: games added or updated
//! POST /removegames/{s}              a partial gamelist.xml: games deleted (destructive)
//! GET  /resources/{path}             a file of the resources
//! GET  /{path}                       a file of resources/services (the web page)
//! ```
//!
//! Access (owner's decisions): requests from this machine are served;
//! from the network only with public access on, and with the token
//! (`Authorization: Bearer <token>`, a `token=<token>` query parameter,
//! which also sets a cookie for the web page, kept 30 days with
//! `stay=1`, or that cookie), of at
//! least 12 characters; a request without the right one holds the server
//! for [`WRONG_TOKEN_DELAY`] (no fast guessing). Clients on this machine
//! are trusted, as in Batocera (a documented limit). Batocera
//! serves every request from this machine and, with `PublicWebAccess`,
//! from anywhere, without a token. Browser requests from another site
//! (`Origin` not this server) and local requests naming another host
//! (DNS rebinding) are refused. The destructive routes need
//! `WebApiDestructive`, except for clients of this machine on a Batocera
//! installation (owner's decision of 2026-11-11): Batocera's own services
//! (`S31emulationstation suspend`, `batocera-shutdown`,
//! `batocera-switch-screen-checker`, `batocera-pacman-batoexec`...) call
//! them there, as with Batocera's ES.
//!
//! Where the work happens: the library lives on the UI thread, so the
//! routes reading or changing it post a function to the UI thread
//! ([`on_ui`]) and wait for its answer; the game list is built there in
//! parts of about 32 KB, each sent before the next is asked for (no full
//! document in memory). Files are read and written by the server thread.
//! While a game runs those routes answer `503` at once (the UI thread is
//! waiting for the game).
//!
//! Game ids are Batocera's (MD5 of the path, hex), so clients keep them
//! across restarts; looking one up hashes the paths of the system's
//! games until it is found (about 1 µs each on the DE10-Nano).
//!
//! Batocera bugs fixed (see the porting notes): `/resources/../x` read
//! any file; posting unchanged metadata answered `404`; a media
//! `Content-Type` with parameters made a bad extension; `theme` was
//! written twice in a system; names went into JSON unescaped in the web
//! page (HTML injection). `/storage/event` (Batocera's USB storage
//! scripts) is served on a Batocera installation only
//! (`guis::storage_requests`); on MiSTer the drives are watched natively
//! (`guis::mister::game_drives`).

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, atomic::AtomicBool};
use std::time::{Duration, Instant};

use super::ApiConfig;
use super::http_server::{BodyError, Exchange, Handler, Request};
use super::json::Object;
use super::running_game::{self, LoadError};
use crate::app::emulation_station::PROGRAM_VERSION_STRING;
use crate::app::file_data::{FileChangeType, FileData, FileDataRef, FileType};
use crate::app::meta_data::{GameMetadata, MetaDataList, MetaDataType};
use crate::app::system_data::{self, SystemData, SystemDataRef};
use crate::core::installation;
use crate::core::resources::resource_manager;
use crate::core::utils::file_system_util;
use crate::core::window::UiThread;

/// How long a route waits for the UI thread.
const UI_TIMEOUT: Duration = Duration::from_secs(10);
/// The cookie holding the token for the web page.
const TOKEN_COOKIE: &str = "esapitoken";
/// How long the browser keeps the cookie when its user asks to stay signed
/// in (30 days, in seconds): `Max-Age`, counted by the browser, so this
/// machine's clock does not matter.
const STAY_SIGNED_IN: u32 = 30 * 24 * 60 * 60;
/// The largest text bodies (`/notify`, `/launch`, metadata...).
const MAX_TEXT_BODY: usize = 1024 * 1024;
/// The largest partial gamelist.
const MAX_GAMELIST_BODY: usize = 8 * 1024 * 1024;
/// The largest media upload (streamed to disk).
const MAX_MEDIA_BODY: usize = 1024 * 1024 * 1024;
/// About how much of the game list is built per visit of the UI thread.
const GAMES_PART_SIZE: usize = 32 * 1024;

/// The handler of the server: [`handle`] with the UI thread and the
/// configuration.
pub fn handler(ui: UiThread, cfg: ApiConfig) -> Handler {
    Arc::new(move |ex: &mut Exchange<'_>| handle(&ui, &cfg, ex))
}

// Access ---------------------------------------------------------------------

/// The header value giving the token's cookie: for the browser's session,
/// or for 30 days with `stay`.
fn token_cookie(token: &str, stay: bool) -> String {
    let cookie = format!("{TOKEN_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict");
    if stay {
        format!("{cookie}; Max-Age={STAY_SIGNED_IN}")
    } else {
        cookie
    }
}

/// The header value forgetting the token's cookie.
pub(super) fn expired_cookie() -> String {
    format!("{TOKEN_COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")
}

/// How a request may be served.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// From this machine.
    Local,
    /// From the network, with the token.
    Token,
    /// From the network, with the token in the query: the answer sets the
    /// cookie.
    QueryToken,
    /// Refused: status and text.
    Denied(u16, &'static str),
}

/// How long the server waits after answering a network client without
/// the right token, before serving anyone else.
pub const WRONG_TOKEN_DELAY: Duration = Duration::from_secs(1);

/// Waits `delay`, or until the server stops.
pub fn wait_unless_stopping(stopping: &AtomicBool, delay: Duration) {
    let end = Instant::now() + delay;
    while !stopping.load(Ordering::Acquire) {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
}

/// Compares two secrets in a time independent of where they differ.
fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Batocera's `isAllowed`, with the token of public access.
pub fn authorize(req: &Request, cfg: &ApiConfig) -> Access {
    if req.is_loopback() {
        return Access::Local;
    }
    if !cfg.public || cfg.token.is_empty() {
        if let Some(remote) = req.remote {
            log::warn!("HttpServerThread : Access disabled for {}", remote.ip());
        }
        return Access::Denied(403, "403 - Forbidden");
    }
    let token = cfg.token.as_str();
    let bearer = req
        .header("authorization")
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim);
    if bearer.is_some_and(|t| same_secret(t, token)) {
        return Access::Token;
    }
    let cookie = req.header("cookie").and_then(|c| {
        c.split(';')
            .filter_map(|p| p.trim().split_once('='))
            .find(|(n, _)| *n == TOKEN_COOKIE)
            .map(|(_, v)| v.to_owned())
    });
    if cookie.is_some_and(|t| same_secret(&t, token)) {
        return Access::Token;
    }
    if req
        .query_param("token")
        .is_some_and(|t| same_secret(&t, token))
    {
        return Access::QueryToken;
    }
    if let Some(remote) = req.remote {
        log::warn!(
            "HttpServerThread : wrong or missing token from {}",
            remote.ip()
        );
    }
    Access::Denied(401, "401 - Unauthorized")
}

/// The host part of a `Host` header or an origin (`http://` removed, port
/// kept).
fn host_of(value: &str) -> &str {
    value
        .strip_prefix("http://")
        .or_else(|| value.strip_prefix("https://"))
        .unwrap_or(value)
        .trim_end_matches('/')
}

/// Whether a browser sent the request from a page of another site (CSRF):
/// its `Origin` is not this server.
///
/// Security fix (not in Batocera): a request without `Origin` (an
/// `<img src="http://localhost:1234/emukill">` of any web page, which
/// fires the GET routes with side effects) is also refused when the
/// browser says it comes from another site (`Sec-Fetch-Site`
/// `cross-site` or `same-site`), or its `Referer` is a page of another
/// server. Scripts and `curl` send neither; a page of this server, a
/// bookmark or a typed address are `same-origin` or `none`.
pub fn is_cross_origin(req: &Request) -> bool {
    let host = req.header("host").unwrap_or("");
    if let Some(origin) = req.header("origin") {
        return !host_of(origin).eq_ignore_ascii_case(host);
    }
    if req.header("sec-fetch-site").is_some_and(|site| {
        site.eq_ignore_ascii_case("cross-site") || site.eq_ignore_ascii_case("same-site")
    }) {
        return true;
    }
    req.header("referer").is_some_and(|referer| {
        let page = host_of(referer);
        let page_host = page.split(['/', '?', '#']).next().unwrap_or(page);
        !page_host.eq_ignore_ascii_case(host)
    })
}

/// Whether a `Host` header names this machine: `localhost`, a loopback
/// address or its host name (a page served by another name resolving to
/// 127.0.0.1 must not reach the local API).
pub fn is_local_host(host: Option<&str>) -> bool {
    let Some(host) = host else {
        return true;
    };
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.rsplit_once(':').map_or(host, |(n, _)| n)
    };
    name.eq_ignore_ascii_case("localhost")
        || name
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
        // this machine's own name (it may resolve to 127.0.1.1)
        || name.eq_ignore_ascii_case(&super::menu::host_name())
}

// The UI thread -------------------------------------------------------------------

/// The state of a function posted by [`on_ui`].
const PENDING: u8 = 0;
const TAKEN: u8 = 1;
const CANCELLED: u8 = 2;

/// What a function posted by [`on_ui`] returns, type-erased.
type Answer = Box<dyn std::any::Any + Send>;

/// Runs `f` on the UI thread and returns its result; `None` when a game
/// runs, the UI thread did not take it in time, or the server stops. A
/// function given up on before it started never runs (no action after a
/// `503`).
pub fn on_ui<R: Send + 'static>(
    ui: &UiThread,
    stopping: &AtomicBool,
    f: impl FnOnce() -> R + Send + 'static,
) -> Option<R> {
    let answer = on_ui_erased(ui, stopping, Box::new(move || Box::new(f()) as Answer))?;
    answer.downcast::<R>().ok().map(|r| *r)
}

/// [`on_ui`] without its type parameter: one copy of the channel and wait
/// code for every route.
fn on_ui_erased(
    ui: &UiThread,
    stopping: &AtomicBool,
    f: Box<dyn FnOnce() -> Answer + Send>,
) -> Option<Answer> {
    if super::game_running() {
        return None;
    }
    let (tx, rx) = mpsc::sync_channel::<Answer>(1);
    let state = Arc::new(AtomicU8::new(PENDING));
    {
        let state = state.clone();
        ui.post(move || {
            if state
                .compare_exchange(PENDING, TAKEN, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                let _ = tx.send(f());
            }
        });
    }
    let deadline = Instant::now() + UI_TIMEOUT;
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(r) => return Some(r),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => {
                let give_up = stopping.load(Ordering::Acquire)
                    || Instant::now() >= deadline
                    || super::game_running();
                if give_up
                    && state
                        .compare_exchange(PENDING, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                {
                    return None;
                }
                // taken: it is running, its answer comes
            }
        }
    }
}

// Answers -----------------------------------------------------------------------

/// Batocera's `mimeTypes` (plus video and comic types for the media).
pub fn mime_type(path: &str) -> &'static str {
    let ext = file_system_util::get_extension(path).to_ascii_lowercase();
    match ext.trim_start_matches('.') {
        "txt" => "text/plain",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "jpeg" | "jpg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "js" => "application/javascript",
        "wasm" => "application/wasm",
        "xml" => "application/xml",
        "xhtml" => "application/xhtml+xml",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "cbz" => "application/vnd.comicbook+zip",
        _ => "text/plain",
    }
}

pub(super) fn html(ex: &mut Exchange<'_>, status: u16, text: &str) {
    let _ = ex.respond_text(status, "text/html", text);
}

pub(super) fn json_answer(ex: &mut Exchange<'_>, status: u16, text: &str) {
    let _ = ex.respond_text(status, "application/json", text);
}

/// `setPolledContent`: content a client asks for again and again, with its
/// `ETag`; `304` without a body when the client has it already.
pub(super) fn polled(ex: &mut Exchange<'_>, content_type: &str, content: &str) {
    let etag = running_game::etag(content);
    let known = ex
        .req
        .header("if-none-match")
        .is_some_and(|tags| tags.split(',').any(|tag| tag.trim() == etag));
    ex.add_header("ETag", &etag);
    if known {
        let _ = ex.respond_text(304, "", "");
    } else {
        let _ = ex.respond_text(200, content_type, content);
    }
}

/// `POST /runningGame/savestates/load`: ends the game, which starts again
/// from the state of slot `body`.
fn load_state(ex: &mut Exchange<'_>, body: &str) {
    let asked = running_game::slot_of(body)
        .ok_or(LoadError::NoSuchState)
        .and_then(super::restart_at_state);
    let (status, text) = match asked {
        Ok(()) => {
            emu_kill();
            (200, "OK")
        }
        Err(LoadError::NoSuchState) => (404, "NO SUCH STATE"),
        Err(LoadError::CoreCannotLoad) => (409, "THIS CORE CANNOT LOAD A STATE ON LAUNCH"),
    };
    json_answer(ex, status, &running_game::message(text));
}

pub(super) fn busy(ex: &mut Exchange<'_>) {
    ex.add_header("Retry-After", "5");
    html(ex, 503, "503 - busy (a game is running)");
}

fn missing_body(ex: &mut Exchange<'_>) {
    html(ex, 400, "400 bad request - body is missing");
}

/// Reads a text body: `None` (answered) when missing or too large.
pub(super) fn text_body(ex: &mut Exchange<'_>, max: usize) -> Option<String> {
    if ex.req.content_length == 0 {
        missing_body(ex);
        return None;
    }
    match ex.read_body(max) {
        Ok(b) => Some(String::from_utf8_lossy(&b).into_owned()),
        Err(BodyError::TooLarge) => {
            html(ex, 413, "413 - body too large");
            None
        }
        Err(BodyError::Io(_)) => None,
    }
}

pub(super) fn forbidden_destructive(ex: &mut Exchange<'_>) {
    html(ex, 403, forbidden_destructive_text());
}

/// The 403 text of a destructive request, naming the menu that holds
/// ALLOW DESTRUCTIVE WEB API REQUESTS: Batocera's FRONTEND DEVELOPER
/// OPTIONS on a Batocera installation, ES's OTHER SETTINGS elsewhere.
fn forbidden_destructive_text() -> &'static str {
    if crate::core::installation::is_batocera() {
        "403 - Forbidden: destructive requests are disabled \
         (SYSTEM SETTINGS > FRONTEND DEVELOPER OPTIONS)"
    } else {
        "403 - Forbidden: destructive requests are disabled (OTHER SETTINGS)"
    }
}

/// A file of the resources (`:/...`), streamed.
fn resource(ex: &mut Exchange<'_>, path: &str) {
    let real = resource_manager::get_resource_path(path);
    if real.starts_with(":/") {
        html(ex, 404, "404 not found");
        return;
    }
    let mime = mime_type(&real);
    let _ = ex.respond_file(&real, mime);
}

/// What the web page may load.
const PAGE_POLICY: &str = "default-src 'self'; object-src 'none'; base-uri 'none'; \
    form-action 'self'; frame-ancestors 'none'";

/// Whether a browser opens the web page (not a script, nor a picture of
/// the page).
fn opens_the_page(req: &Request) -> bool {
    req.method == "GET"
        && matches!(req.path.as_str(), "/" | "/index.html")
        && req
            .header("accept")
            .is_some_and(|types| types.contains("text/html"))
}

/// The page asking for the token, in place of the bare `401`: the same
/// request with `token=` sets the cookie, for 30 days with `stay=1`. (Without scripts the form does
/// it, the token staying in the browser's history.)
const SIGN_IN: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="same-origin">
<title>MiSTerStation</title>
<link rel="icon" href="data:,">
<style>
body { margin: 0; min-height: 100vh; display: grid; place-content: center; padding: 16px; box-sizing: border-box; background: #15181d; color: #eceff3; font: 16px/1.45 system-ui, sans-serif; }
form { display: grid; gap: 12px; max-width: 24rem; }
h1 { margin: 0; font-size: 1.5rem; }
p { margin: 0; color: #a4aebb; }
label { display: grid; gap: 4px; }
.stay { display: flex; align-items: center; gap: 10px; min-height: 44px; }
.stay input { min-height: 0; width: 20px; height: 20px; margin: 0; accent-color: #f2b441; }
input, button { font: inherit; min-height: 44px; padding: 8px 12px; border-radius: 6px; border: 1px solid #3a434f; background: #1f242c; color: inherit; }
button { background: #f2b441; color: #1d1503; font-weight: 600; cursor: pointer; }
#wrong { color: #ff8f7a; }
</style>
</head>
<body>
<form method="get" action="/index.html">
<h1>MiSTerStation</h1>
<label>Web API token <input type="password" name="token" required autofocus autocomplete="current-password"></label>
<label class="stay"><input type="checkbox" name="stay" value="1"> Stay signed in for 30 days</label>
<p id="wrong" role="alert"></p>
<button type="submit">Sign in</button>
<p>The token is in the settings on the TV, under WEB API TOKEN.</p>
</form>
<script>
"use strict";
document.forms[0].addEventListener("submit", async (e) => {
  e.preventDefault();
  const wrong = document.getElementById("wrong");
  wrong.textContent = "";
  try {
    const stay = e.target.stay.checked ? "&stay=1" : "";
    const answer = await fetch("/caps?token=" + encodeURIComponent(e.target.token.value.trim()) + stay);
    if (answer.ok) location.reload();
    else wrong.textContent = "This is not the token.";
  } catch { wrong.textContent = "MiSTerStation does not answer."; }
});
</script>
</body>
</html>
"#;

/// Whether a path relative to the resources stays inside them.
fn is_safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|s| !s.is_empty() && s != "." && s != "..")
}

/// The page served when `resources/services/index.html` is missing.
const FALLBACK_INDEX: &str = "<!DOCTYPE html>\r\n<html lang='en'>\r\n<head>\r\n\
<title>MiSTerStation services</title>\r\n\
<link rel=\"shortcut icon\" href=\"favicon.png\">\r\n</head>\r\n\
<body style='font-family: sans-serif;'>\r\n<p>MiSTerStation services</p>\r\n\
<script type='text/javascript'>\r\n\
function call(u) { var x = new XMLHttpRequest(); x.open('GET', u); x.send(); }\r\n\
</script>\r\n\
<input type='button' value='Reload games' onClick=\"call('/reloadgames')\"/><br/>\r\n\
<input type='button' value='Quit' onClick=\"call('/quit')\"/><br/>\r\n\
<input type='button' value='Kill emulator' onClick=\"call('/emukill')\"/>\r\n\
</body>\r\n</html>";

// Routing -------------------------------------------------------------------------

/// One request (Batocera's routes, in its order of precedence).
pub fn handle(ui: &UiThread, cfg: &ApiConfig, ex: &mut Exchange<'_>) {
    let access = authorize(&ex.req, cfg);
    match access {
        Access::Denied(status, text) => {
            if status == 401 {
                ex.add_header("WWW-Authenticate", "Bearer");
            }
            if status == 401 && opens_the_page(&ex.req) {
                let _ = ex.respond_text(status, "text/html; charset=utf-8", SIGN_IN);
            } else {
                html(ex, status, text);
            }
            if status == 401 {
                // one thread serves one request at a time: the token can
                // only be tried about once a second
                wait_unless_stopping(ex.stop_flag(), WRONG_TOKEN_DELAY);
            }
            return;
        }
        Access::QueryToken => {
            let stay = ex.req.has_param_value("stay", "1");
            let cookie = token_cookie(&cfg.token, stay);
            ex.add_header("Set-Cookie", &cookie);
        }
        Access::Local | Access::Token => {}
    }
    if is_cross_origin(&ex.req)
        || (access == Access::Local && !is_local_host(ex.req.header("host")))
    {
        html(ex, 403, "403 - Forbidden");
        return;
    }

    let destructive = cfg.allows_destructive(access == Access::Local);
    let stopping = ex.stop_flag();
    let method = ex.req.method.clone();
    let path = ex.req.path.clone();
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let localpaths = ex.req.has_param_value("localpaths", "true");

    match (method.as_str(), segments.as_slice()) {
        ("GET", [""]) => {
            let _ = ex.redirect("/index.html");
        }
        ("GET", ["favicon.png"]) => resource(ex, ":/window_icon_256.png"),
        ("GET", ["index.html"]) => {
            let page = resource_manager::get_resource_path(":/services/index.html");
            if page.starts_with(":/") {
                html(ex, 200, FALLBACK_INDEX);
            } else {
                // everything of the page comes from here, and no other
                // site may show it in a frame
                ex.add_header("Content-Security-Policy", PAGE_POLICY);
                ex.add_header("Referrer-Policy", "same-origin");
                let _ = ex.respond_file(&page, "text/html");
            }
        }
        ("GET", ["quit"]) => {
            // http://127.0.0.1/quit?confirm=switchscreen (Batocera's
            // build): asked on screen, so not destructive
            if ex.req.has_param_value("confirm", "switchscreen") {
                ui.post(ext::confirm_switch_screen);
            // http://127.0.0.1/quit?confirm=menu
            } else if ex.req.has_param_value("confirm", "menu") {
                ui.post(ext::open_quit_menu);
            } else if destructive {
                ui.post(|| {
                    crate::core::platform::quit_es(crate::core::platform::QuitMode::Quit);
                });
            } else {
                forbidden_destructive(ex);
            }
        }
        ("GET", ["restart"]) => {
            if destructive {
                ui.post(|| {
                    crate::core::platform::quit_es(crate::core::platform::QuitMode::Reboot);
                });
            } else {
                forbidden_destructive(ex);
            }
        }
        ("GET", ["emukill"]) => emu_kill(),
        ("GET", ["caps"]) => {
            let mut out = String::new();
            let mut o = Object::begin(&mut out);
            o.string("Version", PROGRAM_VERSION_STRING);
            // the sort name is supported (Batocera's own build disables it)
            o.bool("SortName", true);
            // POST /launch fires the game-selected event (upstream c0b74d4c)
            o.bool("GameSelectedOnLaunch", true);
            o.end();
            json_answer(ex, 200, &out);
        }
        ("GET", ["systems"]) => match on_ui(ui, stopping, ui_side::systems_json) {
            Some(out) => json_answer(ex, 200, &out),
            None => busy(ex),
        },
        ("GET", ["runningGame"]) => match super::running_game() {
            Some(game) => polled(ex, "application/json", &game.json),
            None => json_answer(ex, 201, "{\"msg\":\"NO GAME RUNNING\"}"),
        },
        ("GET", ["runningGame", "savestates"]) => {
            let states = super::running_game().map(|game| game.states_json());
            polled(ex, "application/json", states.as_deref().unwrap_or("[]"));
        }
        ("POST", ["runningGame", "savestates", "load"]) => {
            let Some(body) = text_body(ex, MAX_TEXT_BODY) else {
                return;
            };
            load_state(ex, &body);
        }
        ("GET", ["runningGame", "achievements"]) => {
            let list = super::running_game().map(|game| game.achievements_json());
            polled(ex, "application/json", list.as_deref().unwrap_or("[]"));
        }
        ("GET", ["runningGame", "achievements", "summary"]) => {
            let summary = super::running_game().map(|game| game.achievements_summary());
            polled(ex, "text/plain", summary.as_deref().unwrap_or(""));
        }
        (_, ["music", rest @ ..]) => super::http_music::handle(ui, stopping, &method, rest, ex),
        (_, ["web", rest @ ..]) => {
            super::http_web::handle(ui, destructive, &method, rest, ex);
        }
        ("GET", ["isIdle"]) => {
            let idle =
                !super::game_running() && on_ui(ui, stopping, ui_side::is_idle).unwrap_or(false);
            if idle {
                json_answer(ex, 200, "[ true ]");
            } else {
                json_answer(ex, 201, "[ false ]");
            }
        }
        ("GET", ["systems", system, "logo"]) => {
            let system = (*system).to_owned();
            match on_ui(ui, stopping, move || ui_side::system_logo(&system)) {
                Some(Some(logo)) => resource(ex, &logo),
                Some(None) => html(ex, 404, "404 not found"),
                None => busy(ex),
            }
        }
        ("GET", ["systems", system, "games"]) => system_games(ui, ex, system),
        ("GET", ["systems", system, "games", id, "media", media]) => {
            let (system, id, media) = ((*system).to_owned(), (*id).to_owned(), (*media).to_owned());
            match on_ui(ui, stopping, move || {
                ui_side::media_path(&system, &id, &media)
            }) {
                Some(Some(path)) => resource(ex, &path),
                Some(None) => html(ex, 404, "404 media not found"),
                None => busy(ex),
            }
        }
        ("POST", ["systems", system, "games", id, "media", media]) => {
            post_media(ui, ex, system, id, media);
        }
        ("POST", ["systems", system, "games", id]) => {
            let Some(body) = text_body(ex, MAX_TEXT_BODY) else {
                return;
            };
            let (system, id) = ((*system).to_owned(), (*id).to_owned());
            match on_ui(ui, stopping, move || {
                ui_side::import_json(&system, &id, &body)
            }) {
                Some(ui_side::Import::Done) => html(ex, 200, "OK"),
                Some(ui_side::Import::BadJson) => html(ex, 400, "400 bad request - invalid JSON"),
                Some(ui_side::Import::NotFound) => html(ex, 404, "404 game not found"),
                None => busy(ex),
            }
        }
        ("GET", ["systems", system, "games", id]) => {
            let (system, id) = ((*system).to_owned(), (*id).to_owned());
            match on_ui(ui, stopping, move || {
                ui_side::game(&system, &id, localpaths)
            }) {
                Some(Some(out)) => json_answer(ex, 200, &out),
                Some(None) => html(ex, 404, "404 game not found"),
                None => busy(ex),
            }
        }
        ("GET", ["systems", system]) => {
            let system = (*system).to_owned();
            match on_ui(ui, stopping, move || ui_side::system(&system, localpaths)) {
                Some(Some(out)) => json_answer(ex, 200, &out),
                Some(None) => html(ex, 404, "404 not found"),
                None => busy(ex),
            }
        }
        ("GET", ["reloadgames"]) => ui.post(ext::update_game_lists),
        // Batocera's `/romm_sync`: tells nothing of the server
        ("GET", ["romm_sync"]) => {
            use crate::app::romm::service;
            let full = ex.req.has_param_value("full", "1");
            if !crate::app::romm::config::Config::load().is_usable() {
                html(ex, 503, "503 RomM is not configured");
            } else if service::request(full) {
                html(ex, 200, "OK");
            } else {
                html(ex, 409, "409 RomM synchronization already running");
            }
        }
        ("POST", ["messagebox"]) => {
            let Some(msg) = text_body(ex, MAX_TEXT_BODY) else {
                return;
            };
            ui.post(move || ui_side::message_box(&msg));
        }
        ("POST", ["notify"]) => {
            let Some(msg) = text_body(ex, MAX_TEXT_BODY) else {
                return;
            };
            ui.display_notification_message(&msg, -1);
        }
        // Batocera's storage scripts (`batocera-storage-manager`): served
        // on a Batocera installation (on MiSTer the drives are watched
        // natively), answers in plain text as Batocera's
        ("POST", ["storage", "event"]) if installation::is_batocera() => {
            if ex.req.content_length == 0 {
                let _ = ex.respond_text(400, "text/plain", "400 bad request - body is missing");
                return;
            }
            let Some(line) = text_body(ex, MAX_TEXT_BODY) else {
                return;
            };
            ui.post(move || ext::storage_event(&line));
            let _ = ex.respond_text(200, "text/plain", "OK");
        }
        // Batocera's `batocera-controlcenter` asks for the card on this
        // window before starting the program that shows it over a game
        #[cfg(not(feature = "mister-system"))]
        ("GET", ["controlcenter"]) if installation::is_batocera() => {
            use crate::app::control_center;
            if control_center::is_in_front() {
                ui.post(|| {
                    let _ = control_center::toggle_in_process();
                });
                json_answer(ex, 200, r#"{"msg":"OK"}"#);
            } else {
                json_answer(ex, 409, r#"{"msg":"NOT IN FRONT"}"#);
            }
        }
        ("POST", ["launch"]) => {
            let Some(path) = text_body(ex, MAX_TEXT_BODY) else {
                return;
            };
            match on_ui(ui, stopping, move || ui_side::launch(&path)) {
                Some(true) => html(ex, 200, "OK"),
                Some(false) => html(ex, 404, "404 game not found"),
                None => busy(ex),
            }
        }
        ("POST", ["input"]) => {
            let name = text_body(ex, MAX_TEXT_BODY).unwrap_or_default();
            let name = name.trim().to_owned();
            match on_ui(ui, stopping, move || ui_side::input(&name)) {
                Some(true) => {
                    let _ = ex.respond_text(200, "text/plain", "OK");
                }
                Some(false) => {
                    let _ = ex.respond_text(400, "text/plain", "400 bad request - unknown input");
                }
                None => busy(ex),
            }
        }
        ("POST", ["addgames", system]) => {
            let Some(xml) = text_body(ex, MAX_GAMELIST_BODY) else {
                return;
            };
            let system = (*system).to_owned();
            use ui_side::AddGames;
            match on_ui(ui, stopping, move || ui_side::add_games(&system, &xml)) {
                Some(AddGames::NotFound) => html(ex, 404, "404 System not found"),
                Some(AddGames::Loaded(0) | AddGames::Unloaded(0)) => html(ex, 204, ""),
                Some(AddGames::Loaded(_)) => html(ex, 200, "OK"),
                Some(AddGames::Unloaded(_)) => {
                    // Batocera bug fixed: its answer text was replaced by
                    // "OK" (the status stayed 201)
                    html(ex, 201, "201 Game added. System not updated");
                    // the system appears once the game lists are reloaded
                    ui.post(ext::update_game_lists);
                }
                None => busy(ex),
            }
        }
        ("POST", ["removegames", system]) => {
            if !destructive {
                forbidden_destructive(ex);
                return;
            }
            let Some(xml) = text_body(ex, MAX_GAMELIST_BODY) else {
                return;
            };
            let system = (*system).to_owned();
            match on_ui(ui, stopping, move || ui_side::remove_games(&system, &xml)) {
                Some(None) => html(ex, 404, "404 not found"),
                Some(Some(0)) => html(ex, 204, ""),
                Some(Some(_)) => html(ex, 200, "OK"),
                None => busy(ex),
            }
        }
        ("GET", ["resources", rest @ ..]) => {
            let rel = rest.join("/");
            if is_safe_relative(&rel) {
                resource(ex, &format!(":/{rel}"));
            } else {
                html(ex, 404, "404 not found");
            }
        }
        ("GET", rest) => {
            let rel = rest.join("/");
            if is_safe_relative(&rel) {
                resource(ex, &format!(":/services/{rel}"));
            } else {
                html(ex, 404, "404 not found");
            }
        }
        _ => html(ex, 404, "404 not found"),
    }
}

/// `GET /systems/{s}/games`: the list, built on the UI thread in parts.
fn system_games(ui: &UiThread, ex: &mut Exchange<'_>, system: &str) {
    let stopping = ex.stop_flag();
    let system = system.to_owned();
    let stream = match on_ui(ui, stopping, move || ui_side::open_games(&system)) {
        Some(Some(id)) => id,
        Some(None) => return html(ex, 404, "404 system not found"),
        None => return busy(ex),
    };
    let mut done = false;
    let result = ex.respond_chunked(200, "application/json", || {
        if done {
            return None;
        }
        match on_ui(ui, stopping, move || ui_side::next_games(stream)) {
            Some(Some((part, last))) => {
                done = last;
                Some(Ok(part))
            }
            _ => Some(Err(std::io::ErrorKind::Interrupted.into())),
        }
    });
    if result.is_err() || !done {
        ui.post(move || ui_side::close_games(stream));
    }
}

/// `POST /systems/{s}/games/{id}/media/{type}` (`HttpApi::ImportMedia`):
/// the target is chosen on the UI thread, the body streamed to it, then
/// the game's metadata updated on the UI thread.
fn post_media(ui: &UiThread, ex: &mut Exchange<'_>, system: &str, id: &str, media: &str) {
    let stopping = ex.stop_flag();
    if ex.req.content_length == 0 {
        return missing_body(ex);
    }
    let Some(content_type) = ex.req.header("content-type").map(str::to_owned) else {
        return html(ex, 400, "400 missing content-type");
    };
    let (system, id, media) = (system.to_owned(), id.to_owned(), media.to_owned());
    let target = {
        let (system, id, media) = (system.clone(), id.clone(), media.clone());
        on_ui(ui, stopping, move || {
            ui_side::media_target(&system, &id, &media, &content_type)
        })
    };
    let path = match target {
        Some(Some(path)) => path,
        Some(None) => return html(ex, 404, "404 media not found"),
        None => return busy(ex),
    };

    let tmp = format!("{path}.tmp");
    let written = std::fs::File::create(&tmp)
        .map_err(BodyError::Io)
        .and_then(|mut f| ex.copy_body(&mut f, MAX_MEDIA_BODY).map(|_| f))
        .and_then(|f| f.sync_all().map_err(BodyError::Io));
    match written {
        Ok(()) => {
            if let Err(e) = std::fs::rename(&tmp, &path) {
                log::error!("HttpServer : cannot write \"{path}\": {e}");
                let _ = std::fs::remove_file(&tmp);
                return html(ex, 500, "500 cannot write the media");
            }
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return match e {
                BodyError::TooLarge => html(ex, 413, "413 - body too large"),
                BodyError::Io(e) => {
                    log::error!("HttpServer : cannot write \"{path}\": {e}");
                    html(ex, 500, "500 cannot write the media")
                }
            };
        }
    }
    match on_ui(ui, stopping, move || {
        ui_side::set_media(&system, &id, &media, &path)
    }) {
        Some(true) => html(ex, 200, "OK"),
        Some(false) => html(ex, 404, "404 media not found"),
        None => busy(ex),
    }
}

/// `ApiSystem::emuKill`: ends the running game. On MiSTer, loads the menu
/// core (unless it is the one running); elsewhere, terminates the game's
/// processes (Batocera's `batocera-es-swissknife --emukill` ends the
/// emulator).
fn emu_kill() {
    use crate::app::mister;

    if mister::framebuffer::is_mister() {
        let core = std::fs::read_to_string(mister::paths::CORENAME).unwrap_or_default();
        if core.trim() == mister::paths::MENU_CORE_NAME {
            return;
        }
        let cmd = mister::command::Command::LoadCore("menu.rbf".into());
        if let Err(e) = mister::command::CommandWriter::default().send(&cmd) {
            log::error!("HttpServer : emukill: {e}");
        }
        return;
    }
    if crate::core::installation::is_batocera() && batocera_emu_kill() {
        return;
    }
    if let Some(game) = crate::core::platform::game_process() {
        kill_process_tree(game);
    }
}

/// Batocera's `ApiSystem::emuKill` on a Batocera installation:
/// `batocera-es-swissknife --emukill` asks `emulatorlauncher`'s emulator to
/// exit the proper way (`hotkeygen --send exit`, which lets it save), and
/// kills it after 5 s. Answered once the script is done, as Batocera does
/// (a client may launch the next game right after). Returns false when
/// the script found no emulator (exit code 21: a game command not run
/// through `emulatorlauncher`) or could not run: the game's processes are
/// then ended as elsewhere.
fn batocera_emu_kill() -> bool {
    match std::process::Command::new("batocera-es-swissknife")
        .arg("--emukill")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .status()
    {
        Ok(status) => status.code() != Some(21),
        Err(e) => {
            log::error!("HttpServer : emukill: batocera-es-swissknife: {e}");
            false
        }
    }
}

/// Sends `SIGTERM` to `root` (the shell of the game command) and every
/// process descending from it (what the game started).
///
/// Quality review L8: every descendant of the frontend was signalled, the
/// hasher's `7zr`, installer and update scripts included; only the game's
/// processes are now.
fn kill_process_tree(root: i32) {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return;
    };
    // pid -> parent pid
    let parents: Vec<(i32, i32)> = dir
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .filter_map(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // the command name may hold spaces and parentheses: the fields
            // after it start at the last ')'
            let after = &stat[stat.rfind(')')? + 1..];
            let ppid = after.split_whitespace().nth(1)?.parse().ok()?;
            Some((pid, ppid))
        })
        .collect();
    let mut family = vec![root];
    let mut i = 0;
    while i < family.len() {
        let parent = family[i];
        family.extend(
            parents
                .iter()
                .filter(|(pid, ppid)| *ppid == parent && *pid != root)
                .map(|(pid, _)| *pid),
        );
        i += 1;
    }
    for pid in family {
        log::info!("HttpServer : emukill: terminating process {pid}");
        // a gone pid gives ESRCH
        let _ = crate::core::sys::process::kill(pid, libc::SIGTERM);
    }
}

// The JSON (UI thread) -----------------------------------------------------------

/// `HttpApi::getFileDataId`: the MD5 of the game's path, in hex.
pub fn file_id(path: &str) -> String {
    format!("{:x}", md5::compute(path.as_bytes()))
}

/// The id as the 16 bytes of the MD5, `None` when it is not one.
pub(super) fn parse_id(id: &str) -> Option<[u8; 16]> {
    if id.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(id.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// `HttpApi::findFileData`: the game (not folder) of `system` with this
/// id.
pub fn find_file_data(system: &SystemDataRef, id: &str) -> Option<FileDataRef> {
    let wanted = parse_id(id)?;
    let mut stack = vec![system.get_root_folder().clone()];
    while let Some(current) = stack.pop() {
        for it in current.get_children().iter() {
            if it.get_type() == FileType::Folder {
                stack.push(it.clone());
            } else if md5::compute(it.get_path().as_bytes()).0 == wanted {
                return Some(it.clone());
            }
        }
    }
    None
}

/// `HttpApi::getFileDataJson` / `ToJson(game)`: a game's JSON, empty for a
/// folder. Media are given as their API URL unless `localpaths`.
pub fn game_json(game: &FileDataRef, localpaths: bool) -> String {
    let mut out = String::new();
    push_game_json(&mut out, game, localpaths);
    out
}

fn push_game_json(out: &mut String, game: &FileDataRef, localpaths: bool) {
    if game.get_type() != FileType::Game {
        return;
    }

    let id = file_id(game.get_path());
    let source = game.get_source_file_data();
    let mut o = Object::begin(out);
    o.string("id", &id)
        .string("path", game.get_path())
        .string("name", &game.get_name())
        .string("systemName", &game.get_system_name());

    let source_system = source.get_system_name();
    let md = source.metadata.borrow();
    let decls = md
        .get_mdd()
        .iter()
        .chain(md.get_sparse_mdd().iter().copied());
    for decl in decls {
        if decl.key == "name" {
            continue;
        }
        let value = md.get(decl.key);
        if value.is_empty() {
            continue;
        }
        let key = if decl.key == "id" {
            "scraperId"
        } else {
            decl.key
        };
        if decl.r#type == MetaDataType::MdPath && !localpaths {
            let url = format!("/systems/{source_system}/games/{id}/media/{}", decl.key);
            o.string(key, &url);
        } else {
            o.string(key, value);
        }
    }
    o.end();
}

/// `HttpApi::getSystemDataJson`.
fn push_system_json(out: &mut String, sys: &SystemDataRef, localpaths: bool) {
    let mut o = Object::begin(out);
    o.string("name", sys.get_name())
        .string("fullname", sys.get_full_name());

    let metadata = sys.get_system_metadata_or_default();
    o.string("hardwareType", &metadata.hardware_type)
        .string("manufacturer", &metadata.manufacturer);
    if metadata.release_year != 0 {
        o.int("releaseYear", i64::from(metadata.release_year));
    }

    // Batocera bug fixed: "theme" was written twice
    o.string("theme", sys.get_theme_folder());

    let exts = sys.get_extensions();
    if !exts.is_empty() {
        o.strings("extensions", exts.iter().map(String::as_str));
    }

    // Batocera quirk kept: these flags are the strings "true" / "false"
    // (its web page compares them as strings)
    let flag = |b: bool| if b { "true" } else { "false" };
    o.string("visible", flag(sys.is_visible()));

    let group = sys.get_group();
    if !group.is_empty() {
        o.string("group", &group);
    }

    o.string("collection", flag(sys.is_collection()))
        .string("gamesystem", flag(sys.is_game_system()))
        .string("groupsystem", flag(sys.is_group_system()));

    let info = sys.get_game_count_info();
    let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    o.int("totalGames", count(info.total_games))
        .int("visibleGames", count(info.visible_games))
        .int("favoriteGames", count(info.favorite_count))
        .int("playedGames", count(info.games_played))
        .int("hiddenGames", count(info.hidden_count))
        .string("mostPlayedGame", &info.most_played);

    if let Some(logo) = theme_logo(sys) {
        if localpaths {
            o.string("logo", &logo);
        } else {
            o.string("logo", &format!("/systems/{}/logo", sys.get_name()));
        }
    }
    o.end();
}

/// The `system` view's `logo` image of the system's theme.
fn theme_logo(sys: &SystemDataRef) -> Option<String> {
    let theme = sys.get_theme();
    let elem = theme.get_element("system", "logo", "image")?;
    if !elem.has("path") {
        return None;
    }
    let path = elem.get_string("path");
    (!path.is_empty()).then(|| path.to_owned())
}

/// What the routes run on the UI thread.
pub(super) mod ui_side {
    use std::cell::RefCell;

    use super::*;
    use crate::app::scrapers::rapid_json::Document;
    use crate::app::system_data::LoadSystemError;
    use crate::core::gui_component;
    use crate::core::guis::gui_msg_box::GuiMsgBox;
    use crate::core::utils::pugixml::XmlDocument;
    use crate::core::{input_manager, window};

    /// `SystemData::getSystem(name)`.
    pub fn find_system(name: &str) -> Option<SystemDataRef> {
        system_data::with_system_vector(|v| v.iter().find(|s| s.get_name() == name).cloned())
    }

    pub fn find_game(system: &str, id: &str) -> Option<FileDataRef> {
        find_file_data(&find_system(system)?, id)
    }

    /// `HttpApi::getSystemList`.
    pub fn systems_json() -> String {
        let mut out = String::from("[");
        for (i, sys) in system_data::system_vector().iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            push_system_json(&mut out, sys, false);
        }
        out.push(']');
        out
    }

    /// `HttpApi::ToJson(system)`.
    pub fn system(name: &str, localpaths: bool) -> Option<String> {
        let sys = find_system(name)?;
        let mut out = String::new();
        push_system_json(&mut out, &sys, localpaths);
        Some(out)
    }

    pub fn system_logo(name: &str) -> Option<String> {
        theme_logo(&find_system(name)?)
    }

    pub fn game(system: &str, id: &str, localpaths: bool) -> Option<String> {
        Some(game_json(&find_game(system, id)?, localpaths))
    }

    /// The file of a media of a game.
    pub fn media_path(system: &str, id: &str, media: &str) -> Option<String> {
        let game = find_game(system, id)?;
        let md = game.get_source_file_data();
        let md = md.metadata.borrow();
        let decl = md
            .get_mdd()
            .iter()
            .chain(md.get_sparse_mdd().iter().copied())
            .find(|d| d.key == media)?;
        if decl.r#type != MetaDataType::MdPath {
            return None;
        }
        let path = md.get(media);
        // Batocera bug fixed: any file a media path named was served (a
        // gamelist posted to `/addgames` could name `/etc/shadow`); only
        // the files the media's viewers show are
        (!path.is_empty() && media_serves(media, path)).then(|| path.to_owned())
    }

    /// Whether the file of a media of this metadata key is one a viewer of
    /// that media shows (images, videos, manuals), by its extension: what
    /// [`media_path`] serves. Wider than what an upload may create
    /// ([`media_accepts`]): gamelists and scrapers name other formats.
    pub fn media_serves(key: &str, path: &str) -> bool {
        const IMAGES: [&str; 7] = [".jpg", ".jpeg", ".png", ".gif", ".webp", ".svg", ".bmp"];
        const VIDEOS: [&str; 11] = [
            ".mp4", ".m4v", ".avi", ".mkv", ".webm", ".mov", ".mpg", ".mpeg", ".ogv", ".wmv",
            ".flv",
        ];
        const DOCUMENTS: [&str; 2] = [".pdf", ".cbz"];
        let ext = file_system_util::get_extension(path).to_ascii_lowercase();
        let is = |list: &[&str]| list.contains(&ext.as_str());
        match key {
            "video" => is(&VIDEOS),
            "manual" | "magazine" | "map" => is(&DOCUMENTS) || is(&IMAGES),
            _ => is(&IMAGES),
        }
    }

    /// `/isIdle` without the running game: no scraper, hasher or update
    /// at work.
    pub fn is_idle() -> bool {
        let updating = {
            #[cfg(any(feature = "mister-system", test))]
            {
                crate::app::guis::mister::updates::running().is_some()
            }
            #[cfg(not(any(feature = "mister-system", test)))]
            {
                false
            }
        };
        !crate::app::scrapers::threaded_scraper::is_running()
            && !crate::app::hasher::is_running()
            && !updating
    }

    // The game list, in parts ------------------------------------------------------

    struct GameStream {
        id: u64,
        files: Vec<FileDataRef>,
        next: usize,
        wrote: bool,
    }

    thread_local! {
        static STREAMS: RefCell<Vec<GameStream>> = const { RefCell::new(Vec::new()) };
    }

    static NEXT_STREAM: AtomicU64 = AtomicU64::new(1);

    /// Starts `HttpApi::getSystemGames`: the files of the system in
    /// Batocera's order (each folder's children, then the folders met,
    /// last one first).
    pub fn open_games(system: &str) -> Option<u64> {
        let sys = find_system(system)?;
        let mut files = Vec::new();
        let mut stack = vec![sys.get_root_folder().clone()];
        while let Some(current) = stack.pop() {
            for it in current.get_children().iter() {
                files.push(it.clone());
                if it.get_type() == FileType::Folder {
                    stack.push(it.clone());
                }
            }
        }
        let id = NEXT_STREAM.fetch_add(1, Ordering::Relaxed);
        STREAMS.with_borrow_mut(|s| {
            s.push(GameStream {
                id,
                files,
                next: 0,
                wrote: false,
            });
        });
        Some(id)
    }

    /// The next part of the list, and whether it is the last.
    pub fn next_games(id: u64) -> Option<(Vec<u8>, bool)> {
        STREAMS.with_borrow_mut(|streams| {
            let i = streams.iter().position(|s| s.id == id)?;
            let s = &mut streams[i];
            let mut out = String::with_capacity(GAMES_PART_SIZE + 2048);
            if s.next == 0 {
                out.push('[');
            }
            while s.next < s.files.len() && out.len() < GAMES_PART_SIZE {
                let file = &s.files[s.next];
                s.next += 1;
                if file.get_type() != FileType::Game {
                    continue;
                }
                if s.wrote {
                    out.push(',');
                }
                s.wrote = true;
                push_game_json(&mut out, file, false);
            }
            let last = s.next >= s.files.len();
            if last {
                out.push(']');
                streams.remove(i);
            }
            Some((out.into_bytes(), last))
        })
    }

    /// Drops an unfinished list.
    pub fn close_games(id: u64) {
        STREAMS.with_borrow_mut(|s| s.retain(|s| s.id != id));
    }

    // Changes ---------------------------------------------------------------------

    /// What importing metadata gave.
    #[derive(Debug, PartialEq, Eq)]
    pub enum Import {
        Done,
        BadJson,
        NotFound,
    }

    /// `HttpApi::ImportFromJson`: sets the metadata given as strings (not
    /// the media paths); `id` is read from `scraperId`.
    pub fn import_json(system: &str, id: &str, json: &str) -> Import {
        let Some(game) = find_game(system, id) else {
            return Import::NotFound;
        };
        let doc = Document::parse(json.as_bytes());
        if doc.has_parse_error() || !doc.root().is_object() {
            return Import::BadJson;
        }
        let game = game.get_source_file_data();
        let mut changed = false;
        let was_favorite = game.metadata.borrow().get("favorite") == "true";
        {
            let mut md = game.metadata.borrow_mut();
            let keys: Vec<&'static str> = md
                .get_mdd()
                .iter()
                .chain(md.get_sparse_mdd().iter().copied())
                .filter(|d| d.r#type != MetaDataType::MdPath)
                .map(|d| d.key)
                .collect();
            for key in keys {
                let name = if key == "id" { "scraperId" } else { key };
                let Some(value) = doc.root().find_member(name) else {
                    continue;
                };
                if !value.is_string() {
                    continue;
                }
                let new_value = value.get_string();
                if md.get(key) != new_value {
                    md.set(key, new_value.into_owned());
                    changed = true;
                }
            }
        }
        // Batocera bug fixed: unchanged metadata answered "404 game not
        // found"
        if changed {
            saved(&game);
        }
        // MiSTerStation: Main's favorites follow ES's flag
        if (game.metadata.borrow().get("favorite") == "true") != was_favorite {
            crate::app::mister::favorites::favorite_changed(&game);
        }
        Import::Done
    }

    /// What the metadata editor does once a game changed: gamelist save
    /// point, recovery entry, views and collections told.
    fn saved(game: &FileDataRef) {
        let system = game.get_system();
        system.on_meta_data_save_point();
        crate::app::gamelist::save_to_gamelist_recovery(game);
        ext::refresh_collection_systems(game);
        ext::on_file_changed(game, FileChangeType::FileMetadataChanged);
    }

    /// The extension of a media `Content-Type` (Batocera's `ImportMedia`):
    /// `image/jpeg` gives `.jpg`, `video/quicktime` `.mov`...
    pub fn media_extension(content_type: &str) -> Option<String> {
        // Batocera bug fixed: parameters (`; charset=...`) were kept
        let content_type = content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let ext = if let Some(t) = content_type.strip_prefix("image/") {
            match t {
                "jpeg" => ".jpg".to_owned(),
                "svg+xml" => ".svg".to_owned(),
                t => format!(".{t}"),
            }
        } else if let Some(t) = content_type.strip_prefix("video/") {
            match t {
                "quicktime" => ".mov".to_owned(),
                t => format!(".{t}"),
            }
        } else {
            format!(".{}", content_type.strip_prefix("application/")?)
        };
        Some(ext)
    }

    /// Whether a media of this metadata key accepts the extension.
    pub fn media_accepts(key: &str, ext: &str) -> bool {
        match key {
            "video" => matches!(ext, ".mp4" | ".avi" | ".mkv" | ".webm"),
            "manual" | "magazine" => matches!(ext, ".pdf" | ".cbz"),
            "map" => matches!(ext, ".jpg" | ".png" | ".gif" | ".pdf" | ".cbz"),
            _ => matches!(ext, ".jpg" | ".png" | ".gif"),
        }
    }

    /// Where to save a posted media (`Scraper::getSaveAsPath`), `None`
    /// when the game, the media type or the content type does not fit.
    pub fn media_target(system: &str, id: &str, media: &str, content_type: &str) -> Option<String> {
        use crate::app::scrapers::scraper::{ScraperQuery, get_save_as_path, media_kind};

        let game = find_game(system, id)?.get_source_file_data();
        let ext = media_extension(content_type)?;
        {
            let md = game.metadata.borrow();
            let decl = md
                .get_mdd()
                .iter()
                .chain(md.get_sparse_mdd().iter().copied())
                .find(|d| d.key == media)?;
            if decl.r#type != MetaDataType::MdPath || !media_accepts(media, &ext) {
                return None;
            }
        }
        let kind = media_kind(media)?;
        let query = ScraperQuery {
            media_root: game.storage_root().to_owned(),
            path: game.get_full_path(),
            ..ScraperQuery::default()
        };
        Some(get_save_as_path(&query, kind, &ext))
    }

    /// Records a saved media in the game's metadata.
    pub fn set_media(system: &str, id: &str, media: &str, path: &str) -> bool {
        let Some(game) = find_game(system, id) else {
            return false;
        };
        let game = game.get_source_file_data();
        game.metadata.borrow_mut().set(media, path);
        saved(&game);
        true
    }

    /// `POST /launch`: the game of a game system with this path, launched
    /// once the answer is given.
    pub fn launch(path: &str) -> bool {
        let path = path.trim_end_matches(['\r', '\n']);
        let path = file_system_util::get_absolute_path(path, &file_system_util::get_cwd_path());
        for system in system_data::system_vector() {
            // (a group made of systems only is no game system; one that is a
            // system too has its own games, upstream d1483762)
            if system.is_collection() || !system.is_game_system() {
                continue;
            }
            let files = system
                .get_root_folder()
                .get_files_recursive(FileType::Game.mask(), false);
            if let Some(file) = files
                .into_iter()
                .find(|f| f.get_full_path() == path || f.get_path() == path)
            {
                window::defer(move || {
                    window::cancel_screen_saver();
                    // upstream c0b74d4c: the game was not selected in the
                    // UI, so hooks following the selection (marquees,
                    // backglass, DMD) would keep the previous game
                    crate::core::scripting::fire_game_selected(
                        file.get_source_file_data().get_system().get_name(),
                        file.get_path(),
                        &file.get_name(),
                    );
                    ext::launch(&file);
                });
                return true;
            }
        }
        false
    }

    /// `POST /input`: a press and release of the keyboard's input `name`.
    pub fn input(name: &str) -> bool {
        let Some(config) =
            input_manager::get_input_config_by_device(crate::core::input_config::DEVICE_KEYBOARD)
        else {
            return false;
        };
        let Some(input) = config.get_input_by_name(name) else {
            return false;
        };
        window::defer(move || {
            let mut event = input;
            window::input(&config, event);
            event.value = 0;
            window::input(&config, event);
        });
        true
    }

    /// `POST /messagebox`.
    pub fn message_box(msg: &str) {
        window::push_gui(gui_component::make(GuiMsgBox::new(msg)));
    }

    /// The `<game>` entries of a partial gamelist: their absolute paths and
    /// metadata, as `parseGamelist` reads them.
    fn read_entries(system: &SystemDataRef, xml: &str) -> Vec<(String, MetaDataList)> {
        let mut doc = XmlDocument::new();
        if !doc.load_string(xml).ok() {
            log::error!("HttpServer : invalid gamelist for {}", system.get_name());
            return Vec::new();
        }
        let Some(root) = doc.child("gameList") else {
            return Vec::new();
        };
        let relative_to = system.get_start_path();
        root.children_named("game")
            .filter_map(|node| {
                let path = node.child("path").map_or("", |n| n.text().get());
                if path.is_empty() {
                    return None;
                }
                let path = file_system_util::resolve_relative_path(path, relative_to, false, true);
                let md = MetaDataList::create_from_xml(GameMetadata, node, relative_to);
                Some((path, md))
            })
            .collect()
    }

    /// The node of `path` in the system's tree, created (with the folders
    /// leading to it) when the file exists: `findOrCreateFile`'s rules for
    /// a game (`gamelist::find_or_create_file`).
    fn find_or_create_game(system: &SystemDataRef, path: &str) -> Option<FileDataRef> {
        let root = system.get_root_folder();
        let (relative, contains) =
            file_system_util::remove_common_path(path, root.get_path(), true);
        if !contains {
            return None;
        }
        let list = file_system_util::get_path_list(&relative);
        let mut node = root.clone();
        for (i, segment) in list.iter().enumerate() {
            let found = node.get_children_by_filename().get(segment).cloned();
            let last = i + 1 == list.len();
            node = match found {
                Some(found) => found,
                None if last => {
                    if !file_system_util::exists(path)
                        || !system
                            .get_system_env_data()
                            .is_valid_extension(&file_system_util::get_extension(path))
                        || node.get_type() != FileType::Folder
                    {
                        return None;
                    }
                    let file =
                        FileData::new(FileType::Game, path, system.get_system_env_data(), system);
                    node.add_child(&file);
                    file
                }
                None => {
                    if node.get_type() != FileType::Folder {
                        return None;
                    }
                    let folder_path = format!("{}/{segment}", node.get_path());
                    if !file_system_util::is_directory(&folder_path) {
                        return None;
                    }
                    let folder = FileData::new(
                        FileType::Folder,
                        &folder_path,
                        system.get_system_env_data(),
                        system,
                    );
                    node.add_child(&folder);
                    folder
                }
            };
        }
        (node.get_type() == FileType::Game).then_some(node)
    }

    /// What `POST /addgames/{s}` did.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum AddGames {
        /// No such system, loaded or in `es_systems.cfg`.
        NotFound,
        /// The games of a loaded system added or updated.
        Loaded(usize),
        /// The games of a system that is not loaded (no games yet, say)
        /// written to its gamelist; the game lists are to be reloaded.
        Unloaded(usize),
    }

    /// Batocera's `SystemData::loadSystem(name, false)`, see
    /// [`SystemData::load_system_named`]. `None` when no file names it or
    /// it has no path or extension (nothing to scan: Batocera would scan
    /// the working folder).
    fn load_system(name: &str) -> Option<SystemDataRef> {
        match SystemData::load_system_named(name) {
            Ok(system) => Some(system),
            Err(LoadSystemError::NotFound) => None,
            Err(LoadSystemError::NoPathOrExtension(name)) => {
                log::error!("HttpServer : addgames: system \"{name}\" has no path or extension");
                None
            }
        }
    }

    /// `POST /addgames/{s}`: the entries' games added (when their file
    /// exists) or updated, then the gamelist written. A system that is not
    /// loaded is loaded from `es_systems.cfg` for the time of the request,
    /// as Batocera.
    pub fn add_games(name: &str, xml: &str) -> AddGames {
        let (system, loaded) = match find_system(name) {
            Some(system) => (system, true),
            None => match load_system(name) {
                Some(system) => (system, false),
                None => return AddGames::NotFound,
            },
        };
        let count = add_games_to(&system, xml, loaded);
        if loaded {
            AddGames::Loaded(count)
        } else {
            system.destroy();
            AddGames::Unloaded(count)
        }
    }

    /// The games of `xml` added to or updated in `system`, then its
    /// gamelist written and, when `loaded`, its views told.
    fn add_games_to(system: &SystemDataRef, xml: &str, loaded: bool) -> usize {
        let mut count = 0;
        for (path, mut md) in read_entries(system, xml) {
            let Some(file) = find_or_create_game(system, &path) else {
                log::warn!("HttpServer : addgames: \"{path}\" not found");
                continue;
            };
            if md.get("name").is_empty() {
                let name = file.metadata.borrow().get("name").to_owned();
                md.set("name", name);
            }
            md.set_dirty();
            *file.metadata.borrow_mut() = md;
            count += 1;
        }
        if count > 0 {
            crate::app::gamelist::update_gamelist(system);
            if loaded {
                ext::on_file_changed(
                    system.get_root_folder(),
                    FileChangeType::FileMetadataChanged,
                );
            }
        }
        count
    }

    /// `POST /removegames/{s}`: the entries' games deleted as the game
    /// menu deletes one (files, collections, lists). `None` when the system
    /// is not loaded, else the number of games.
    pub fn remove_games(system: &str, xml: &str) -> Option<usize> {
        let system = find_system(system)?;
        let root = system.get_root_folder().clone();
        let mut count = 0;
        for (path, _) in read_entries(&system, xml) {
            let found = root
                .get_files_recursive(FileType::Game.mask(), false)
                .into_iter()
                .find(|f| f.get_path() == path);
            let Some(file) = found else {
                continue;
            };
            crate::app::gamelist::remove_from_gamelist_recovery(&file);
            ext::delete_game(&file);
            count += 1;
        }
        Some(count)
    }

    #[cfg(test)]
    pub(super) fn open_streams() -> usize {
        STREAMS.with_borrow(Vec::len)
    }
}

/// What the routes call on the view controller and the menus; the unit
/// tests swap in fakes.
#[cfg(not(test))]
mod ext {
    use crate::app::file_data::{FileChangeType, FileDataRef};
    use crate::app::views::view_controller;
    use crate::core::math::Vec3;
    use crate::core::renderer;

    /// `ViewController::get()->launch(game)`.
    pub fn launch(game: &FileDataRef) {
        let center = Vec3::new(
            renderer::get_screen_width() as f32 / 2.0,
            renderer::get_screen_height() as f32 / 2.0,
            0.0,
        );
        view_controller::get().launch(game, center);
    }

    /// `ViewController::get()->onFileChanged(file, change)`.
    pub fn on_file_changed(file: &FileDataRef, change: FileChangeType) {
        view_controller::get().on_file_changed(file, change);
    }

    /// `CollectionSystemManager::refreshCollectionSystems(file)`.
    pub fn refresh_collection_systems(file: &FileDataRef) {
        crate::app::collection_system_manager::refresh_collection_systems(file);
    }

    /// `GuiMenu::updateGameLists(window, false)`.
    pub fn update_game_lists() {
        crate::app::guis::gui_menu::update_game_lists(false);
    }

    /// The game menu's DELETE GAME.
    pub fn delete_game(file: &FileDataRef) {
        crate::app::guis::gui_game_options::delete_game(file);
    }

    /// `GuiMenu::openQuitMenu_static(window)`: the main menu's QUIT menu.
    pub fn open_quit_menu() {
        crate::app::guis::gui_menu::open_quit_menu();
    }

    /// Batocera's `/quit?confirm=switchscreen`: "DO YOU WANT TO SWITCH THE
    /// SCREEN ?", YES quits (Batocera's launcher starts it again on the
    /// other screen).
    pub fn confirm_switch_screen() {
        use crate::core::gui_component;
        use crate::core::guis::gui_msg_box::GuiMsgBox;
        use crate::core::locale::tr;
        use std::rc::Rc;

        let msg = GuiMsgBox::new_ex(
            tr("DO YOU WANT TO SWITCH THE SCREEN ?"),
            tr("YES"),
            Some(Rc::new(|| {
                crate::core::platform::quit_es(crate::core::platform::QuitMode::Quit);
            })),
            tr("NO"),
            None,
            "",
            None,
        );
        crate::core::window::push_gui(gui_component::make(msg));
    }

    /// `Window::processStorageRequest(line)`.
    pub fn storage_event(line: &str) {
        crate::app::guis::storage_requests::on_event(line);
    }
}

#[cfg(test)]
use tests::ext;

#[cfg(test)]
pub(super) mod tests;
