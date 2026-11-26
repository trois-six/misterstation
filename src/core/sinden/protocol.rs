//! The driver's two text interfaces: its control API (JSON lines over a
//! Unix socket, sinden-driver's `docs/service.md` § 4) and its log (one
//! record per standard error line, `LEVEL target: message`).
//!
//! Only what MiSTerStation uses: the requests it sends, the guns' status
//! (`status`, `subscribe`'s result and events) and `get_config`'s values.
//! The JSON is read with the in-tree RapidJSON port and written by hand
//! (strings only).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::services::json::push_string;
use crate::core::input_manager::light_guns::SindenMode;

/// The longest line read from the driver (the API's own request limit is
/// 64 KiB; `get_config` stays well under it).
pub const MAX_LINE: usize = 256 * 1024;

/// One gun as the driver reports it (`status`, events).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GunStatus {
    /// 1 or 2.
    pub player: u8,
    /// `starting`, `aiming`, `aimed_away`, `calibrating`, `stopped`.
    pub state: String,
    /// Why its driver stopped.
    pub error: Option<String>,
    /// The mode set on the gun, once known.
    pub mode: Option<SindenMode>,
    /// The sysfs directory of the gun's USB device, as the driver gives it.
    pub device: Option<PathBuf>,
    pub port: Option<String>,
    pub camera: Option<String>,
    pub firmware: Option<String>,
}

/// A message of the subscription.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// `subscribe`'s result (or `status`'s): every gun.
    Guns(Vec<GunStatus>),
    /// A driver started for a gun, or its status changed.
    Gun(GunStatus),
    /// The gun is gone (its last status).
    Removed(GunStatus),
    /// An error answer.
    Error(String),
    /// Anything else (an unknown event, another answer).
    Other,
}

/// A request line: `{"id":ID,"method":METHOD[,"params":PARAMS]}` and its
/// line feed. `params` is JSON already.
#[must_use]
pub fn request(id: u32, method: &str, params: Option<&str>) -> String {
    let mut out = format!("{{\"id\":{id},\"method\":");
    push_string(&mut out, method);
    if let Some(params) = params {
        out.push_str(",\"params\":");
        out.push_str(params);
    }
    out.push_str("}\n");
    out
}

/// `set_config`'s parameters: `{"values":{KEY:VALUE,...}}`.
#[must_use]
pub fn values_params(values: &[(String, String)]) -> String {
    let mut out = String::from("{\"values\":{");
    for (i, (key, value)) in values.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_string(&mut out, key);
        out.push(':');
        push_string(&mut out, value);
    }
    out.push_str("}}");
    out
}

/// A string member, `None` when missing, `null` or not a string.
fn string(value: &Value, name: &str) -> Option<String> {
    value.string_member(name)
}

/// A gun object of the API.
#[must_use]
pub fn gun(value: &Value) -> Option<GunStatus> {
    let player = match value.get("player") {
        Value::Int(p) => u8::try_from(*p).ok()?,
        _ => return None,
    };
    let mode = match string(value, "mode").as_deref() {
        Some("joystick") => Some(SindenMode::Joystick),
        Some("mouse") => Some(SindenMode::MouseKeyboard),
        _ => None,
    };
    Some(GunStatus {
        player,
        state: string(value, "state").unwrap_or_default(),
        error: string(value, "error"),
        mode,
        device: string(value, "device").map(PathBuf::from),
        port: string(value, "port"),
        camera: string(value, "camera"),
        firmware: string(value, "firmware"),
    })
}

/// The guns of a `status` result (`{"guns":[...]}`).
fn guns(result: &Value) -> Vec<GunStatus> {
    let list = result.get("guns");
    (0..list.size()).filter_map(|i| gun(list.at(i))).collect()
}

/// One line of the subscription connection.
#[must_use]
pub fn message(line: &[u8]) -> Message {
    let doc = Document::parse(line);
    if doc.has_parse_error() {
        return Message::Other;
    }
    let root = doc.root();
    if let Some(error) = root.string_member("error") {
        return Message::Error(error);
    }
    if let Some(result) = root.find_member("result") {
        return if result.has_member("guns") {
            Message::Guns(guns(result))
        } else {
            Message::Other
        };
    }
    let Some(gun) = root.find_member("gun").and_then(gun) else {
        return Message::Other;
    };
    match root.string_member("event").as_deref() {
        Some("gun_added" | "state") => Message::Gun(gun),
        Some("gun_removed") => Message::Removed(gun),
        _ => Message::Other,
    }
}

/// `get_config`'s (and `set_config`'s) result: the file and its values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DriverConfig {
    pub path: String,
    pub values: Vec<(String, String)>,
}

impl DriverConfig {
    /// The value of `key` (every key the driver reads is there, with its
    /// default when the file does not set it).
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn from_result(result: &Value) -> Self {
        let values = result
            .get("values")
            .members()
            .map(|(k, v)| {
                (
                    String::from_utf8_lossy(k).into_owned(),
                    v.get_string().into_owned(),
                )
            })
            .collect();
        Self {
            path: string(result, "path").unwrap_or_default(),
            values,
        }
    }
}

/// Splits the bytes read from a stream into lines: `buf` keeps the
/// unfinished end. A line longer than [`MAX_LINE`] is dropped (its end is
/// skipped up to the next line feed).
#[derive(Debug, Default)]
pub struct Lines {
    buf: Vec<u8>,
    /// Skipping the rest of a line that was too long.
    skipping: bool,
}

impl Lines {
    /// Adds `bytes` and calls `f` with each whole line (without its line
    /// feed, nor a carriage return before it).
    pub fn push(&mut self, mut bytes: &[u8], mut f: impl FnMut(&[u8])) {
        while let Some(end) = bytes.iter().position(|&b| b == b'\n') {
            if self.skipping {
                self.skipping = false;
            } else {
                self.buf.extend_from_slice(&bytes[..end]);
                let line = self.buf.strip_suffix(b"\r").unwrap_or(&self.buf);
                f(line);
            }
            self.buf.clear();
            bytes = &bytes[end + 1..];
        }
        if self.skipping {
            return;
        }
        self.buf.extend_from_slice(bytes);
        if self.buf.len() > MAX_LINE {
            self.buf = Vec::new();
            self.skipping = true;
        }
    }

    /// The unfinished line at the end of the stream, if any.
    pub fn finish(&mut self, f: impl FnOnce(&[u8])) {
        if !self.skipping && !self.buf.is_empty() {
            f(&self.buf);
        }
        self.buf = Vec::new();
        self.skipping = false;
    }
}

/// How long a request waits for the driver.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);

/// Connects to the control API at `socket`, the reads and writes bounded
/// by `timeout`.
pub fn connect(socket: &Path, timeout: Duration) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    Ok(stream)
}

/// Sends one request on a new connection and reads its answer: the
/// `result`, or the driver's `error` as an error of kind `Other`.
pub fn call(
    socket: &Path,
    method: &str,
    params: Option<&str>,
    timeout: Duration,
) -> io::Result<Value> {
    let mut stream = connect(socket, timeout)?;
    stream.write_all(request(1, method, params).as_bytes())?;
    let mut line = Vec::new();
    BufReader::new((&stream).take(MAX_LINE as u64)).read_until(b'\n', &mut line)?;
    if !line.ends_with(b"\n") {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "no answer from the Sinden driver",
        ));
    }
    let doc = Document::parse(&line);
    if doc.has_parse_error() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the Sinden driver's answer is not JSON",
        ));
    }
    let root = doc.root();
    if let Some(error) = root.string_member("error") {
        return Err(io::Error::other(error));
    }
    root.find_member("result").cloned().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the Sinden driver's answer has no result",
        )
    })
}

/// `get_config` (or `set_config` with `values`) on a new connection.
pub fn config(
    socket: &Path,
    values: Option<&[(String, String)]>,
    timeout: Duration,
) -> io::Result<DriverConfig> {
    let result = match values {
        None => call(socket, "get_config", None, timeout)?,
        Some(values) => call(socket, "set_config", Some(&values_params(values)), timeout)?,
    };
    Ok(DriverConfig::from_result(&result))
}

/// Whether a driver answers `version` at `socket` (the API's version 1).
#[must_use]
pub fn answers_version(socket: &Path, timeout: Duration) -> bool {
    call(socket, "version", None, timeout).is_ok_and(|v| v.get("api").get_int() >= 1)
}

/// A record of the driver's standard error: `LEVEL target: message`.
/// `None` for a line of another form (a panic message...).
#[must_use]
pub fn log_record(line: &str) -> Option<(log::Level, &str, &str)> {
    let (level, rest) = line.split_once(' ')?;
    let level = match level {
        "ERROR" => log::Level::Error,
        "WARN" => log::Level::Warn,
        "INFO" => log::Level::Info,
        "DEBUG" => log::Level::Debug,
        "TRACE" => log::Level::Trace,
        _ => return None,
    };
    let (target, message) = rest.split_once(": ")?;
    if target.is_empty() || target.contains(char::is_whitespace) {
        return None;
    }
    Some((level, target, message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_one_json_line() {
        assert_eq!(
            request(1, "version", None),
            "{\"id\":1,\"method\":\"version\"}\n"
        );
        let params = values_params(&[
            ("CameraContrast".into(), "60".into()),
            ("Odd".into(), "a\"b".into()),
        ]);
        assert_eq!(params, r#"{"values":{"CameraContrast":"60","Odd":"a\"b"}}"#);
        assert_eq!(
            request(4, "set_config", Some(&params)),
            format!("{{\"id\":4,\"method\":\"set_config\",\"params\":{params}}}\n")
        );
    }

    #[test]
    fn status_events_and_answers_are_read() {
        let added = br#"{"event":"gun_added","gun":{"player":1,"port":null,"camera":null,"firmware":null,"state":"starting","error":null,"mode":"joystick","device":"/sys/devices/x/usb1/1-1","vendor":5824,"product":3841}}"#;
        let Message::Gun(gun) = message(added) else {
            panic!("{:?}", message(added));
        };
        assert_eq!(gun.player, 1);
        assert_eq!(gun.state, "starting");
        assert_eq!(gun.mode, Some(SindenMode::Joystick));
        assert_eq!(
            gun.device.as_deref(),
            Some(Path::new("/sys/devices/x/usb1/1-1"))
        );
        assert_eq!((gun.port, gun.error), (None, None));

        let removed = br#"{"event":"gun_removed","gun":{"player":2,"state":"stopped","error":"serial port closed (gun unplugged?)","mode":"mouse"}}"#;
        let Message::Removed(gun) = message(removed) else {
            panic!()
        };
        assert_eq!(gun.player, 2);
        assert_eq!(gun.mode, Some(SindenMode::MouseKeyboard));
        assert_eq!(
            gun.error.as_deref(),
            Some("serial port closed (gun unplugged?)")
        );

        let result = br#"{"id":1,"result":{"guns":[{"player":2,"state":"aiming"},{"state":"x"}]}}"#;
        assert!(matches!(message(result), Message::Guns(g) if g.len() == 1 && g[0].player == 2));
        assert_eq!(
            message(br#"{"id":1,"error":"bad"}"#),
            Message::Error("bad".into())
        );
        assert_eq!(message(b"not json"), Message::Other);
        assert_eq!(
            message(br#"{"event":"future","gun":{"player":1}}"#),
            Message::Other
        );
    }

    #[test]
    fn lines_are_split_and_bounded() {
        let mut lines = Lines::default();
        let mut got: Vec<Vec<u8>> = Vec::new();
        lines.push(b"one\r\ntw", |l| got.push(l.to_vec()));
        lines.push(b"o\nthr", |l| got.push(l.to_vec()));
        assert_eq!(got, [b"one".to_vec(), b"two".to_vec()]);
        lines.finish(|l| got.push(l.to_vec()));
        assert_eq!(got.last().unwrap(), b"thr");
        // a line too long is dropped whole, the next one kept
        let mut got: Vec<Vec<u8>> = Vec::new();
        lines.push(&vec![b'x'; MAX_LINE + 1], |l| got.push(l.to_vec()));
        lines.push(b"xx\nok\n", |l| got.push(l.to_vec()));
        assert_eq!(got, [b"ok".to_vec()]);
    }

    #[test]
    fn log_records_are_parsed() {
        assert_eq!(
            log_record("INFO sinden_driver::driver: gun found"),
            Some((log::Level::Info, "sinden_driver::driver", "gun found"))
        );
        assert_eq!(
            log_record("WARN sinden_driver: a: b"),
            Some((log::Level::Warn, "sinden_driver", "a: b"))
        );
        assert_eq!(log_record("thread 'main' panicked at src/x.rs:1:2:"), None);
        assert_eq!(log_record("INFO no colon"), None);
    }

    #[test]
    fn a_configuration_is_read() {
        let doc = Document::parse(
            br#"{"path":"/x/sinden.config","values":{"Joystick":"1","CameraContrast":"50"}}"#,
        );
        let config = DriverConfig::from_result(doc.root());
        assert_eq!(config.path, "/x/sinden.config");
        assert_eq!(config.get("Joystick"), Some("1"));
        assert_eq!(config.get("Missing"), None);
    }
}
