//! Zaparoo (NFC tags launching games) support: Batocera's
//! `ZaparooSupport` (feature W6), re-implemented from its behavior. Not
//! an ES file.
//!
//! [Zaparoo Core](https://zaparoo.org) is a service reading NFC tags (and
//! other "tokens") and launching what they name. It runs next to the
//! frontend, with a JSON-RPC API on `127.0.0.1:7497`. Two integrations:
//!
//! * **Writing a tag for a game** (Batocera's game menu entry, the only
//!   thing `ZaparooSupport` does): when Zaparoo Core answers on its
//!   `/health` route, the game menu shows a ZAPAROO group with WRITE AN
//!   NFC TAG FOR THIS GAME; the game's path is sent with
//!   `readers.write`, and Zaparoo writes it to the tag placed on the
//!   reader. [`add_game_menu_entries`] adds the group. Without Zaparoo,
//!   on a Batocera installation whose own NFC service runs
//!   (`batocera-nfc`, its reader ready: `api_system::nfc_is_available`),
//!   the same entry is in an NFC group and writes the path with
//!   `batocera-nfc --write`, as Batocera's `GuiGameOptions` does; the
//!   service's on-connect scripts launch the game when the tag is read.
//! * **Launching from a tag**: Zaparoo Core does it itself. On MiSTer it
//!   uses its MiSTer platform: it writes an MGL and sends `load_core` to
//!   `/dev/MiSTer_cmd`, the path MiSTerStation's own launches take
//!   (`src/app/mister/`), so the game files and MGL slots are the same;
//!   MiSTerStation sees the core start like one loaded from Main's menu.
//!   On a PC or a Raspberry Pi, Zaparoo's EmulationStation platforms
//!   drive the frontend through Batocera's web API on `localhost:1234`:
//!   `POST /launch` (the path), `GET /runningGame`, `GET /emukill`,
//!   `POST /notify`. MiSTerStation's web API (`services`) answers them
//!   the same way and without a token for local clients, so turning the
//!   web API on is all Zaparoo needs there.
//!
//! Free when unused: nothing runs at startup (Batocera probes Zaparoo
//! with a 3 s timeout on a thread at every start). The probe happens when
//! the game menu opens: one connection to 127.0.0.1, refused at once when
//! Zaparoo does not run (tens of microseconds), else one small HTTP
//! exchange, at most [`PROBE_TIMEOUT`]. A positive answer is kept for the
//! session (Batocera keeps either answer), and forgotten when a write
//! cannot reach Zaparoo.
//!
//! Batocera bugs fixed: the path went into the JSON-RPC request without
//! escaping (a `"` in a name broke it); an error answered by Zaparoo was
//! reported as success; the health check only accepted the old plain
//! `OK` (current Zaparoo answers `{"status":"ok",...}`); the entry was
//! also shown for folders, which no tag can launch.

use std::cell::RefCell;
use std::net::{Ipv4Addr, SocketAddr};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::app::api_system;
use crate::app::file_data::{FileDataRef, FileType};
use crate::app::guis::gui_loading::GuiLoading;
use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::services::{http_server, json};
use crate::core::components::menu_component::MenuComponent;
use crate::core::gui_component;
use crate::core::guis::gui_msg_box::{GuiMsgBox, GuiMsgBoxIcon};
use crate::core::locale::{self, tr};
use crate::core::window;

/// Zaparoo Core's API port.
pub const PORT: u16 = 7497;
/// How long the game menu waits for Zaparoo's health answer (Batocera's
/// `isZaparooEnabled` default).
pub const PROBE_TIMEOUT: Duration = Duration::from_millis(100);
/// How long a write may take: Zaparoo answers once a tag was written, or
/// when its reader gives up.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(60);

/// Zaparoo answered (`mChecked && mAvailable`).
static AVAILABLE: AtomicBool = AtomicBool::new(false);

fn api_address(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

/// Whether a `/health` answer means Zaparoo runs: the old plain `OK`, or
/// the JSON `{"status":"ok"}` of current versions.
pub fn is_healthy(status: u16, body: &str) -> bool {
    if status != 200 {
        return false;
    }
    let body = body.trim();
    if body == "OK" {
        return true;
    }
    let doc = Document::parse(body.as_bytes());
    !doc.has_parse_error()
        && doc
            .root()
            .find_member("status")
            .is_some_and(|s| s.is_string() && s.get_string() == "ok")
}

/// `Zaparoo::isZaparooEnabled`: whether Zaparoo Core answers on `port`.
pub fn probe(port: u16, timeout: Duration) -> bool {
    http_server::request(
        api_address(port),
        "GET",
        "/health",
        &[],
        &[],
        http_server::Limits {
            connect: timeout,
            io: timeout,
            max_body: 4096,
        },
    )
    .is_ok_and(|r| is_healthy(r.status, &r.text()))
}

/// Whether Zaparoo Core runs (the answer kept once positive).
pub fn is_available() -> bool {
    if AVAILABLE.load(Ordering::Acquire) {
        return true;
    }
    let available = probe(PORT, PROBE_TIMEOUT);
    AVAILABLE.store(available, Ordering::Release);
    available
}

/// `Zaparoo::invalidateCache`.
pub fn invalidate_cache() {
    AVAILABLE.store(false, Ordering::Release);
}

/// The JSON-RPC request writing `text` to a tag.
pub fn write_request(id: &str, text: &str) -> String {
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"readers.write\",\"params\":{{\"text\":{}}}}}",
        json::string(id),
        json::string(text)
    )
}

/// Why a write failed.
#[derive(Debug, PartialEq, Eq)]
pub enum WriteError {
    /// Zaparoo could not be reached.
    Unreachable,
    /// Zaparoo answered with an error (no reader, no tag, timeout...).
    Refused(String),
}

/// A random UUID (`Randomizer::generateUUID`), the request id.
fn uuid() -> String {
    use ring::rand::SecureRandom;

    let mut b = [0u8; 16];
    let _ = ring::rand::SystemRandom::new().fill(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// `Zaparoo::writeZaparooCard(name)`: asks Zaparoo Core on `port` to
/// write `text` to the next tag placed on its reader; returns once done.
pub fn write_tag(port: u16, text: &str) -> Result<(), WriteError> {
    let id = uuid();
    log::info!("Zaparoo::writeZaparooCard -> {id}");
    let body = write_request(&id, text);
    let answer = http_server::request(
        api_address(port),
        "POST",
        "/api/v0.1",
        &["Content-Type: application/json"],
        body.as_bytes(),
        http_server::Limits {
            connect: Duration::from_secs(2),
            io: WRITE_TIMEOUT,
            max_body: 64 * 1024,
        },
    )
    .map_err(|e| {
        log::warn!("Zaparoo: {e}");
        WriteError::Unreachable
    })?;
    if answer.status != 200 {
        return Err(WriteError::Refused(format!("HTTP {}", answer.status)));
    }
    let doc = Document::parse(&answer.body);
    if doc.has_parse_error() {
        return Err(WriteError::Refused("invalid answer".to_owned()));
    }
    match doc.root().find_member("error") {
        Some(error) if *error != Value::Null => {
            let message = error
                .find_member("message")
                .filter(|m| m.is_string())
                .map(|m| m.get_string().into_owned())
                .unwrap_or_default();
            log::warn!("Zaparoo: write refused: {message}");
            Err(WriteError::Refused(message))
        }
        _ => Ok(()),
    }
}

/// What writes the game's tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagWriter {
    /// Zaparoo Core (`hasZaparoo`).
    Zaparoo,
    /// Batocera's own NFC service, `batocera-nfc` (on a Batocera
    /// installation, its script installed and its reader ready).
    BatoceraNfc,
}

/// The writer the game menu offers: Zaparoo when it answers, else
/// Batocera's NFC service on a Batocera installation
/// (`isScriptingSupported(NFC) && nfc_is_available()`), else none.
pub fn tag_writer() -> Option<TagWriter> {
    if is_available() {
        Some(TagWriter::Zaparoo)
    } else if crate::core::installation::is_batocera() && api_system::nfc_is_available() {
        Some(TagWriter::BatoceraNfc)
    } else {
        None
    }
}

/// The game menu's ZAPAROO (or, with Batocera's NFC service, NFC) group
/// (`GuiGameOptions`), when a writer is there and `game` is a game: WRITE
/// AN NFC TAG FOR THIS GAME explains, then writes the game's path while
/// PLACE A TAG ON THE WRITER... shows.
pub fn add_game_menu_entries(menu: &Rc<RefCell<MenuComponent>>, game: &FileDataRef) {
    if game.get_type() != FileType::Game {
        return;
    }
    if let Some(writer) = tag_writer() {
        add_writer_entries(menu, game, writer);
    }
}

/// The group and its entry for `writer`.
fn add_writer_entries(menu: &Rc<RefCell<MenuComponent>>, game: &FileDataRef, writer: TagWriter) {
    let game = game.clone();
    let mut menu = menu.borrow_mut();
    // (Batocera's ZAPAROO is not translated, its NFC is)
    let group = match writer {
        TagWriter::Zaparoo => "ZAPAROO",
        TagWriter::BatoceraNfc => tr("NFC"),
    };
    menu.add_group(group, false, true);
    menu.add_entry(
        tr("WRITE AN NFC TAG FOR THIS GAME"),
        false,
        Some(Rc::new(move || confirm_write(&game, writer))),
        false,
        false,
        "",
        true,
    );
}

/// The explanation, then the write.
fn confirm_write(game: &FileDataRef, writer: TagWriter) {
    let path = game.get_full_path();
    let text = locale::fmt(
        tr(
            "IN ORDER TO WRITE THE LAUNCH COMMAND FOR\n'{}'\nPRESS THE WRITE BUTTON AND THEN PLACE AN NFC TAG ON THE WRITER",
        ),
        &[&game.get_name()],
    );
    window::push_gui(gui_component::make(GuiMsgBox::new_ex(
        &text,
        tr("WRITE"),
        Some(Rc::new(move || start_write(path.clone(), writer))),
        tr("CANCEL"),
        None,
        "",
        None,
    )));
}

/// Writes `path` with `writer` (Zaparoo's request, or `batocera-nfc
/// --write`, which waits for the tag) behind the busy popup.
fn start_write(path: String, writer: TagWriter) {
    let write = api_system::runner::carry(move || match writer {
        TagWriter::Zaparoo => write_tag(PORT, &path),
        TagWriter::BatoceraNfc if api_system::nfc_write(&path) => Ok(()),
        TagWriter::BatoceraNfc => Err(WriteError::Refused("batocera-nfc".to_owned())),
    });
    window::push_gui(gui_component::make(GuiLoading::new(
        tr("PLACE A TAG ON THE WRITER..."),
        move |_| write(),
        Some(Box::new(|result: Result<(), WriteError>| {
            window::push_gui(gui_component::make(result_box(result)));
        })),
    )));
}

/// The box saying how the write went (Batocera's information and error
/// icons).
fn result_box(result: Result<(), WriteError>) -> GuiMsgBox {
    let (text, button, icon) = match result {
        Ok(()) => (
            tr("THE TAG WAS WRITTEN SUCCESSFULLY"),
            tr("OK"),
            GuiMsgBoxIcon::Information,
        ),
        Err(error) => {
            if error == WriteError::Unreachable {
                invalidate_cache();
            }
            (tr("AN ERROR OCCURRED"), tr("CLOSE"), GuiMsgBoxIcon::Error)
        }
    };
    GuiMsgBox::new_with_icon(text, button, None, "", None, "", None, icon)
}

#[cfg(test)]
mod tests;
