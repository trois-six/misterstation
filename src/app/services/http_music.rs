//! The web API's `/music` routes (Batocera's control center and web page
//! use them), re-implemented from their behavior. Not an ES file.
//!
//! ```text
//! GET  /music                  what plays, the source and the volumes
//! GET  /music/queue            the next five tracks
//! GET  /music/sources          the sources ("local" and the services)
//! GET  /music/playlists        the selected source's playlists
//! GET  /music/cover            404: a local song has no picture here
//! POST /music/toggle|next|previous
//! POST /music/skipto           text body: an id of /music/queue
//! POST /music/source           text body: an id of /music/sources
//! POST /music/playlist         text body: an id of /music/playlists
//! POST /music/volume|ingamevolume  text body: 0 to 100, or +5 / -5
//! POST /music/ingames          text body: 1 or 0
//! ```
//!
//! What plays belongs to the UI thread, asked as by the other routes. The
//! playlists are asked to the service by the server's thread, which may
//! wait for the network (bounded). During a game the UI thread waits for
//! it: only the music that goes on in it (Batocera's daemons) is shown and
//! controlled, the other requests get `503`.
//!
//! Neither tokens nor the addresses of the streams are ever sent.

use std::sync::atomic::AtomicBool;

use super::http_api::{busy, html, json_answer, on_ui, polled, text_body};
use super::http_server::Exchange;
use super::json::Object;
use crate::core::audio_manager;
use crate::core::locale::tr;
use crate::core::settings;
use crate::core::streaming::daemon::{self, Command};
use crate::core::streaming::net::Client;
use crate::core::streaming::{self, Info, Service};
use crate::core::window::UiThread;

/// The largest text body: an id or a number.
const MAX_BODY: usize = 4096;
/// The tracks of `/music/queue`.
const QUEUE: usize = 5;

fn volume_setting(name: &str) -> i32 {
    settings::get_int(name).min(100)
}

fn seconds(ms: u64) -> i64 {
    i64::try_from(ms / 1000).unwrap_or(0)
}

fn info_json(info: &Info, in_game: bool) -> String {
    let mut out = String::new();
    let mut o = Object::begin(&mut out);
    o.bool("enabled", settings::get_bool("audio.bgmusic"))
        .string("source", info.service.map_or("", Service::id))
        .string(
            "sourceName",
            info.service.map_or(tr("Local files"), Service::name),
        )
        .string("context", &info.context)
        .string("title", &info.title)
        .string("artist", &info.artist)
        .string("album", &info.album)
        .string("cover", &info.cover)
        .bool("playing", info.playing)
        .bool("paused", info.paused)
        .bool("live", info.live)
        .int("position", seconds(info.position_ms))
        .int("duration", seconds(info.duration_ms))
        .bool("inGame", in_game)
        .bool(
            "streamInGames",
            settings::get_bool(streaming::STREAM_IN_GAMES),
        )
        .int("volume", volume_setting("MusicVolume").into())
        .int(
            "ingameVolume",
            volume_setting(streaming::INGAME_VOLUME).into(),
        );
    o.end();
    out
}

/// A JSON array of objects.
fn array<T>(
    items: impl IntoIterator<Item = T>,
    mut write: impl FnMut(&mut Object<'_>, T),
) -> String {
    let mut out = String::from("[");
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let mut o = Object::begin(&mut out);
        write(&mut o, item);
        o.end();
    }
    out.push(']');
    out
}

fn queue_json(tracks: Vec<(String, String, String)>) -> String {
    let mut index = 0;
    array(tracks, |o, (title, artist, cover)| {
        o.string("id", &index.to_string())
            .string("title", &title)
            .string("subtitle", &artist)
            .string("image", &cover);
        index += 1;
    })
}

fn sources_json() -> String {
    let services = streaming::services();
    let named = services.iter().map(|s| (s.id(), s.name()));
    array(
        std::iter::once(("local", tr("Local files"))).chain(named),
        |o, (id, name)| {
            o.string("id", id).string("name", name);
        },
    )
}

/// The volume asked: a value, or a step from `current`.
fn asked_volume(text: &str, current: i32) -> Option<i32> {
    let value: i32 = text.parse().ok()?;
    let relative = text.starts_with(['+', '-']);
    Some(
        if relative {
            current.saturating_add(value)
        } else {
            value
        }
        .clamp(0, 100),
    )
}

/// Answers a `/music` request; `path` is what follows `/music`.
pub fn handle(
    ui: &UiThread,
    stopping: &AtomicBool,
    method: &str,
    path: &[&str],
    ex: &mut Exchange<'_>,
) {
    let game = streaming::game_music();
    match (method, path) {
        ("GET", []) => {
            let json = match &game {
                Some(game) => Some(info_json(&game.info(), true)),
                None => on_ui(ui, stopping, || {
                    info_json(&audio_manager::music_info(), false)
                }),
            };
            match json {
                Some(json) => polled(ex, "application/json", &json),
                None => busy(ex),
            }
        }
        ("GET", ["queue"]) => {
            // what the UI thread knows, or the daemon to ask
            let known = match &game {
                Some(game) => Some(Err(game.service)),
                None => on_ui(ui, stopping, || {
                    match streaming::info().and_then(|i| i.service) {
                        Some(service) if service.uses_daemon() => Err(service),
                        _ => Ok(streaming::upcoming(QUEUE)),
                    }
                }),
            };
            match known {
                Some(tracks) => {
                    let tracks = tracks.unwrap_or_else(|service| daemon::queue(service, QUEUE));
                    polled(ex, "application/json", &queue_json(tracks));
                }
                None => busy(ex),
            }
        }
        ("GET", ["sources"]) => json_answer(ex, 200, &sources_json()),
        ("GET", ["playlists"]) => {
            let Some(service) = on_ui(ui, stopping, streaming::selected) else {
                return busy(ex);
            };
            // an account not linked, no network: an empty list
            let lists = service
                .and_then(|s| streaming::playlists(s, &Client::new()).ok())
                .unwrap_or_default();
            let json = array(lists, |o, p| {
                o.string("id", &p.uri).string("name", &p.name);
            });
            json_answer(ex, 200, &json);
        }
        ("POST", [action @ ("toggle" | "next" | "previous")]) => {
            if let Some(game) = game {
                game.send(match *action {
                    "toggle" if game.info().playing => Command::Pause,
                    "toggle" => Command::Resume,
                    "next" => Command::Next,
                    _ => Command::Previous,
                });
                return html(ex, 200, "OK");
            }
            let action = match *action {
                "toggle" => audio_manager::toggle_pause,
                "next" => audio_manager::next_song,
                _ => audio_manager::previous_song,
            };
            done(ex, on_ui(ui, stopping, action));
        }
        ("POST", [setting]) => {
            if !matches!(
                *setting,
                "skipto" | "source" | "playlist" | "volume" | "ingamevolume" | "ingames"
            ) {
                return html(ex, 404, "404 not found");
            }
            let Some(body) = text_body(ex, MAX_BODY) else {
                return;
            };
            set(ui, stopping, setting, body.trim().to_owned(), ex);
        }
        _ => html(ex, 404, "404 not found"),
    }
}

fn done(ex: &mut Exchange<'_>, result: Option<()>) {
    match result {
        Some(()) => html(ex, 200, "OK"),
        None => busy(ex),
    }
}

fn set(ui: &UiThread, stopping: &AtomicBool, setting: &str, body: String, ex: &mut Exchange<'_>) {
    let bad = |ex: &mut Exchange<'_>| html(ex, 400, "400 bad request");
    let game = streaming::game_music();
    match setting {
        "skipto" => {
            let Ok(index) = body.parse::<usize>() else {
                return bad(ex);
            };
            if let Some(game) = game {
                game.send(Command::SkipTo(index));
                return html(ex, 200, "OK");
            }
            done(
                ex,
                on_ui(ui, stopping, move || {
                    if streaming::is_active() {
                        streaming::skip_to(index);
                    }
                }),
            );
        }
        "source" => {
            let service = Service::from_id(&body);
            let known =
                body == "local" || service.is_some_and(|s| streaming::services().contains(&s));
            if !known {
                return bad(ex);
            }
            done(
                ex,
                on_ui(ui, stopping, move || streaming::select_source(service)),
            );
        }
        "playlist" => done(
            ex,
            on_ui(ui, stopping, move || {
                if let Some(service) = streaming::selected() {
                    streaming::set_playlist_name(service, "");
                    streaming::select_playlist(service, &body);
                }
            }),
        ),
        "volume" => {
            let Some(volume) = asked_volume(&body, volume_setting("MusicVolume")) else {
                return bad(ex);
            };
            done(
                ex,
                on_ui(ui, stopping, move || {
                    audio_manager::set_music_volume(volume);
                    settings::save_file();
                }),
            );
        }
        "ingamevolume" => {
            let Some(volume) = asked_volume(&body, volume_setting(streaming::INGAME_VOLUME)) else {
                return bad(ex);
            };
            let save = move || {
                settings::set_int(streaming::INGAME_VOLUME, volume);
                settings::save_file();
            };
            if let Some(game) = game {
                game.send(Command::Volume(volume));
                // (saved once the game ends)
                ui.post(save);
                return html(ex, 200, "OK");
            }
            done(ex, on_ui(ui, stopping, save));
        }
        _ => {
            let on = body == "1";
            done(
                ex,
                on_ui(ui, stopping, move || {
                    settings::set_bool(streaming::STREAM_IN_GAMES, on);
                    settings::save_file();
                }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumes() {
        assert_eq!(asked_volume("50", 10), Some(50));
        assert_eq!(asked_volume("+5", 98), Some(100));
        assert_eq!(asked_volume("-5", 3), Some(0));
        assert_eq!(asked_volume("-5", 50), Some(45));
        assert_eq!(asked_volume("400", 0), Some(100));
        assert_eq!(asked_volume("loud", 0), None);
    }

    #[test]
    fn the_queue_and_the_sources() {
        assert_eq!(queue_json(Vec::new()), "[]");
        let track = |t: &str| (t.to_owned(), "A".to_owned(), String::new());
        assert_eq!(
            queue_json(vec![track("x\""), track("y")]),
            r#"[{"id":"0","title":"x\"","subtitle":"A","image":""},{"id":"1","title":"y","subtitle":"A","image":""}]"#
        );
        let _guard = crate::core::test_lock::lock();
        assert!(sources_json().starts_with(r#"[{"id":"local","name":"Local files"}"#));
    }
}
