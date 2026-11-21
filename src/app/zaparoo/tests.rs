use super::*;

use std::sync::{Arc, Mutex};

use crate::app::guis::test_util::{self, Fixture};
use crate::app::services::http_server::{Exchange, Handler, Server};

/// A fake Zaparoo Core: `/health` answers `health`, `/api/v0.1` answers
/// `write` and records the request body.
fn fake_zaparoo(health: &'static str, write: &'static str) -> (Server, Arc<Mutex<String>>) {
    let posted = Arc::new(Mutex::new(String::new()));
    let seen = posted.clone();
    let handler: Handler = Arc::new(move |ex: &mut Exchange<'_>| {
        match (ex.req.method.as_str(), ex.req.path.as_str()) {
            ("GET", "/health") => {
                let _ = ex.respond_text(200, "application/json", health);
            }
            ("POST", "/api/v0.1") => {
                let body = ex.read_body(65536).unwrap_or_default();
                *seen.lock().unwrap() = String::from_utf8_lossy(&body).into_owned();
                let _ = ex.respond_text(200, "application/json", write);
            }
            _ => {
                let _ = ex.respond_text(404, "text/plain", "404");
            }
        }
    });
    (Server::start("127.0.0.1:0", handler).unwrap(), posted)
}

#[test]
fn health_answers() {
    assert!(is_healthy(200, "OK"));
    assert!(is_healthy(200, "OK\n"));
    assert!(is_healthy(200, r#"{"status":"ok","state":"ready"}"#));
    assert!(!is_healthy(
        200,
        r#"{"status":"starting","state":"starting"}"#
    ));
    assert!(!is_healthy(500, "OK"));
    assert!(!is_healthy(200, "nope"));
}

#[test]
fn probing() {
    let (server, _) = fake_zaparoo(r#"{"status":"ok","state":"ready"}"#, "{}");
    let port = server.local_addr().port();
    assert!(probe(port, crate::test_support::WAIT));
    server.stop();
    // Nothing listens: refused at once. The port is held by a socket bound
    // but not listening (the stopped server's port could be taken by
    // another parallel test), and the probe's timeout is far above the
    // bound, so a refusal and a timeout cannot be confused under load.
    let closed = rustix::net::socket(
        rustix::net::AddressFamily::INET,
        rustix::net::SocketType::STREAM,
        None,
    )
    .unwrap();
    rustix::net::bind(&closed, &SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
    let addr = SocketAddr::try_from(rustix::net::getsockname(&closed).unwrap()).unwrap();
    let start = std::time::Instant::now();
    assert!(!probe(addr.port(), Duration::from_secs(60)));
    assert!(start.elapsed() < crate::test_support::WAIT);
}

#[test]
fn write_requests_are_escaped() {
    let body = write_request("id-1", "/roms/nes/Say \"Hi\" \\ Ca$h.nes");
    let doc = Document::parse(body.as_bytes());
    assert!(!doc.has_parse_error(), "{body}");
    let root = doc.root();
    assert_eq!(root.get("jsonrpc").get_string(), "2.0");
    assert_eq!(root.get("id").get_string(), "id-1");
    assert_eq!(root.get("method").get_string(), "readers.write");
    assert_eq!(
        root.get("params").get("text").get_string(),
        "/roms/nes/Say \"Hi\" \\ Ca$h.nes"
    );
    let id = uuid();
    assert_eq!((id.len(), &id[14..15]), (36, "4"));
}

#[test]
fn writing_a_tag() {
    let (server, posted) = fake_zaparoo("OK", r#"{"jsonrpc":"2.0","id":"x","result":null}"#);
    let port = server.local_addr().port();
    assert_eq!(write_tag(port, "/roms/nes/Zelda.nes"), Ok(()));
    let doc = Document::parse(posted.lock().unwrap().as_bytes());
    assert_eq!(
        doc.root().get("params").get("text").get_string(),
        "/roms/nes/Zelda.nes"
    );
    server.stop();

    let (server, _) = fake_zaparoo(
        "OK",
        r#"{"jsonrpc":"2.0","id":"x","error":{"code":1,"message":"error writing to reader"}}"#,
    );
    let port = server.local_addr().port();
    assert_eq!(
        write_tag(port, "/x.nes"),
        Err(WriteError::Refused("error writing to reader".to_owned()))
    );
    server.stop();
    assert_eq!(write_tag(port, "/x.nes"), Err(WriteError::Unreachable));
}

#[test]
fn game_menu_entries() {
    let fx = Fixture::new();
    let nes = fx.system("nes", &[], &["Zelda.nes", "sub/Metroid.nes"]);
    let zelda = test_util::child(nes.get_root_folder(), "Zelda");
    let sub = test_util::child(nes.get_root_folder(), "sub");
    let labels =
        |menu: &Rc<RefCell<MenuComponent>>| crate::app::guis::gui_settings::test_util::labels(menu);

    // known to answer (the probe of port 7497 is not made)
    AVAILABLE.store(true, Ordering::Release);
    let menu = gui_component::make(MenuComponent::new("Zelda"));
    add_game_menu_entries(&menu, &zelda);
    // (the helper leaves group headers out)
    assert_eq!(labels(&menu), ["WRITE AN NFC TAG FOR THIS GAME"]);

    // no tag for a folder
    let menu = gui_component::make(MenuComponent::new("sub"));
    add_game_menu_entries(&menu, &sub);
    assert!(labels(&menu).is_empty());

    invalidate_cache();
    assert!(!AVAILABLE.load(Ordering::Acquire));

    // Batocera's NFC service: the same entry (under NFC)
    let menu = gui_component::make(MenuComponent::new("Zelda"));
    add_writer_entries(&menu, &zelda, TagWriter::BatoceraNfc);
    assert_eq!(labels(&menu), ["WRITE AN NFC TAG FOR THIS GAME"]);
}

/// The result boxes have Batocera's information and error icons (the
/// automatic choice gives none to the error's CLOSE box).
#[test]
fn write_results() {
    let _fx = Fixture::new();
    assert!(result_box(Ok(())).image().is_some());
    let refused = result_box(Err(WriteError::Refused("batocera-nfc".to_owned())));
    assert!(refused.image().is_some());
    assert_eq!(refused.msg().borrow().text(), "AN ERROR OCCURRED");
}
