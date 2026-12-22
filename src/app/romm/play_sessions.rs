//! SYNC PLAY TIME (Batocera's `RommPlaySessions`): each session of a game
//! the server has is queued in `play-sessions.txt`, then sent.
//!
//! The queue is sent after a session and at the end of a synchronization;
//! without the server it stays for the next time. A session is not
//! recorded when the clock was not set (no network time on a board without
//! a battery): its dates would be wrong for the server.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use super::client::{Client, Error};
use super::config::{self, Config};
use super::library::Key;
use crate::app::file_data::FileDataRef;
use crate::app::services::json;
use crate::core::utils::file_system_util;

/// The most sessions RomM takes at once.
const BATCH: usize = 100;
/// The most sessions kept for a server that never comes back.
const MAX_QUEUE: usize = 2000;
/// A shorter session is probably a loading problem (ES's rule for the
/// play time).
const MIN_SECONDS: i64 = 10;
/// 2026-01-01: a clock before it was never set.
const MIN_CLOCK: i64 = 1_767_225_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Session {
    rom_id: u32,
    start: i64,
    end: i64,
}

/// The queue's file.
static QUEUE: Mutex<()> = Mutex::new(());
/// The server refused: the device must be paired again.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// Whether the server refused the sessions for want of a permission.
pub fn is_refused() -> bool {
    REFUSED.load(Ordering::Relaxed)
}

fn queue_path() -> String {
    format!("{}/play-sessions.txt", config::config_dir())
}

fn read_queue() -> Vec<Session> {
    std::fs::read_to_string(queue_path())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut n = l.split_whitespace();
            let s = Session {
                rom_id: n.next()?.parse().ok()?,
                start: n.next()?.parse().ok()?,
                end: n.next()?.parse().ok()?,
            };
            (s.rom_id > 0 && s.end > s.start).then_some(s)
        })
        .collect()
}

fn write_queue(sessions: &[Session]) {
    let path = queue_path();
    if sessions.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    let first = sessions.len().saturating_sub(MAX_QUEUE);
    let mut text = String::new();
    for s in &sessions[first..] {
        let _ = writeln!(text, "{} {} {}", s.rom_id, s.start, s.end);
    }
    file_system_util::create_directory(&config::config_dir());
    if let Err(e) = file_system_util::write_file_atomic(&path, text.as_bytes()) {
        log::error!("RomM: {path}: {e}");
    }
}

/// The game `game` ran from `start` to `end`: queued and sent on a worker
/// thread. Two settings read when the option is off.
pub fn record(game: &FileDataRef, start: i64, end: i64) {
    if end - start < MIN_SECONDS
        || start < MIN_CLOCK
        || !config::is_enabled()
        || !crate::core::system_conf::get_bool(config::PLAY_SESSIONS, false)
    {
        return;
    }
    let key = Key::of(game);
    crate::app::guis::gui_loading::run_in_background(move || {
        if let Some(known) = key.find() {
            add(known.record.rom_id, start, end);
            flush(&known.config, &AtomicBool::new(false));
        }
    });
}

fn add(rom_id: u32, start: i64, end: i64) {
    let _queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut sessions = read_queue();
    sessions.push(Session { rom_id, start, end });
    write_queue(&sessions);
}

fn iso(seconds: i64) -> String {
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

/// Sends the queue. Blocks: for a worker thread.
pub fn flush(config: &Config, cancel: &AtomicBool) {
    if !config.follow.play_time || !config.is_usable() {
        return;
    }
    let sessions = {
        let _queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
        read_queue()
    };
    let client = Client::of(config);
    let mut done = 0;
    for batch in sessions.chunks(BATCH) {
        let mut body = String::from("{\"sessions\":[");
        for (i, s) in batch.iter().enumerate() {
            if i > 0 {
                body.push(',');
            }
            let mut o = json::Object::begin(&mut body);
            o.int("rom_id", i64::from(s.rom_id))
                .string("start_time", &iso(s.start))
                .string("end_time", &iso(s.end))
                .int("duration_ms", (s.end - s.start) * 1000);
            o.end();
        }
        body.push_str("]}");
        match client.post("/api/play-sessions", &body, cancel) {
            // (a session of a game that is gone is refused in the answer:
            // it would never pass)
            Ok(_) => {
                REFUSED.store(false, Ordering::Relaxed);
                done += batch.len();
            }
            Err(Error::Http(403, _)) => {
                REFUSED.store(true, Ordering::Relaxed);
                log::warn!("RomM: this device may not send play sessions: pair it again");
                break;
            }
            Err(e) => {
                log::info!("RomM: play sessions kept for later: {}", e.message());
                break;
            }
        }
    }
    if done > 0 {
        log::info!("RomM: {done} play sessions sent");
        let _queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
        let mut left = read_queue();
        // (the ones queued meanwhile stay)
        left.retain(|s| !sessions[..done].contains(s));
        write_queue(&left);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Answer, FakeServer, Home};
    use super::*;

    fn config(server: &FakeServer) -> Config {
        let mut c = Config {
            enabled: true,
            url: server.url.clone(),
            follow: config::Follow {
                play_time: true,
                ..Default::default()
            },
            ..Config::default()
        };
        c.credentials.token = "t".into();
        c.credentials.server.clone_from(&server.url);
        c
    }

    #[test]
    fn sessions_wait_for_the_server() {
        let _home = Home::new();
        let cancel = AtomicBool::new(false);
        add(5, MIN_CLOCK, MIN_CLOCK + 60);
        let away = FakeServer::start(|_| Answer::status(503, ""));
        flush(&config(&away), &cancel);
        assert_eq!(read_queue().len(), 1);

        let refusing = FakeServer::start(|_| Answer::status(403, ""));
        flush(&config(&refusing), &cancel);
        assert!(is_refused());
        assert_eq!(read_queue().len(), 1);

        for i in 0..100 {
            add(6, MIN_CLOCK + i, MIN_CLOCK + i + 20);
        }
        let server = FakeServer::start(|_| Answer::json("{}"));
        flush(&config(&server), &cancel);
        assert!(!is_refused());
        assert!(read_queue().is_empty() && !std::path::Path::new(&queue_path()).exists());
        let sent = server.requests();
        assert_eq!(sent.len(), 2);
        assert!(sent[0].text().starts_with(
            r#"{"sessions":[{"rom_id":5,"start_time":"2026-01-01T00:00:00Z","end_time":"2026-01-01T00:01:00Z","duration_ms":60000}"#
        ));
        flush(&config(&server), &cancel);
        assert_eq!(server.requests().len(), 2);
    }

    #[test]
    fn a_damaged_queue_is_read_as_far_as_it_goes() {
        let home = Home::new();
        std::fs::create_dir_all(config::config_dir()).unwrap();
        std::fs::write(queue_path(), "x\n1 2\n3 20 10\n4 10 20\n").unwrap();
        assert_eq!(read_queue().len(), 1);
        drop(home);
    }
}
