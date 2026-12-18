//! A fake `sinden-driver` for the tests: the test binary run again with
//! only [`fake_driver_process`] selected, its command line in
//! [`ARGS_ENV`]. It speaks the control API (`version`, `status`,
//! `get_config`, `set_config`, `subscribe`), logs as the driver does,
//! stops at the end of its standard input or at `SIGTERM`, and reads what
//! to pretend from `fake-scenario` next to its `--config`:
//!
//! * `guns=PLAYER:DEVICE:MODE,...`: the guns it reports (`MODE`
//!   `joystick` or `mouse`; `Joystick` in the configuration changes it);
//! * `exit-at-once`: ends at once, status 3 (a broken driver);
//! * `file=KEY=VALUE`: a key of its file (`get_config` reports it);
//! * `--default KEY=VALUE` applies when the scenario does not set the key,
//!   `--set KEY=VALUE` over it (and `set_config` refuses to change it);
//! * `ignore-term`: ignores `SIGTERM` and its standard input's end (only
//!   `SIGKILL` stops it).
//!
//! Each run appends its pid to `fake-runs` there. Two methods of its own:
//! `fake_state` (`{"player":1,"state":"aimed_away"}`: a `state` event,
//! with an `error` for a gun whose driver stopped)
//! and `fake_exit` (ends, status 1).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};

use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::services::json::push_string;

/// The environment variable holding the fake's command line.
pub const ARGS_ENV: &str = "MISTERSTATION_FAKE_SINDEN_DRIVER_ARGS";

/// The test that becomes the fake driver.
const TEST_NAME: &str = "core::sinden::fake::fake_driver_process";

/// The command running the fake with `args` (a
/// `supervisor::CommandBuilder`): `program` is the test binary.
pub fn command(program: &Path, args: &[OsString]) -> Command {
    let joined = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\u{1f}");
    let mut command = Command::new(program);
    command
        .args([
            TEST_NAME,
            "--exact",
            "--nocapture",
            "--test-threads=1",
            "-q",
        ])
        .env(ARGS_ENV, joined);
    command
}

/// A plan running the fake driver, everything under `dir` (the
/// configuration and the scenario in `dir/sinden`, the socket in
/// `dir/run`, no system service), the joystick mode forced (`--set
/// Joystick=1`), with short delays.
pub fn plan(dir: &Path) -> super::supervisor::Plan {
    use super::supervisor::{Plan, Timing};
    use std::time::Duration;
    std::fs::create_dir_all(dir.join("sinden")).unwrap();
    Plan {
        program: Some(program()),
        config: dir.join("sinden/sinden.config"),
        socket_dirs: vec![dir.join("run")],
        system_socket: dir.join("system.sock"),
        set: super::forced_keys(),
        timing: Timing {
            restart: Duration::from_millis(20),
            max_failures: 2,
            healthy_after: Duration::from_secs(600),
            socket_wait: crate::test_support::WAIT,
            stop_wait: Duration::from_secs(5),
            request: Duration::from_secs(5),
        },
        command,
    }
}

/// Writes the scenario of the fake run with [`plan`]`(dir)`.
pub fn scenario(dir: &Path, text: &str) {
    std::fs::create_dir_all(dir.join("sinden")).unwrap();
    std::fs::write(dir.join("sinden/fake-scenario"), text).unwrap();
}

/// The test binary: what [`command`] runs.
pub fn program() -> PathBuf {
    std::env::current_exe().unwrap()
}

/// Not a test: the fake driver's `main`, run when [`ARGS_ENV`] is set.
#[test]
fn fake_driver_process() {
    let Some(args) = std::env::var_os(ARGS_ENV) else {
        return;
    };
    let args: Vec<String> = args
        .to_string_lossy()
        .split('\u{1f}')
        .map(str::to_owned)
        .collect();
    main(&args);
}

#[derive(Debug, Clone)]
struct Gun {
    player: u8,
    device: String,
    state: String,
    /// Why the gun's driver stopped (`fake_state`'s `error`).
    error: Option<String>,
}

struct Fake {
    config: String,
    values: BTreeMap<String, String>,
    /// `--set` keys: over the file, not changed by `set_config`.
    forced: BTreeMap<String, String>,
    guns: Vec<Gun>,
    subscribers: Vec<UnixStream>,
}

type FakeRef = Arc<Mutex<Fake>>;

fn lock(fake: &FakeRef) -> std::sync::MutexGuard<'_, Fake> {
    fake.lock().unwrap_or_else(PoisonError::into_inner)
}

fn log(line: &str) {
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "{line}");
}

fn main(args: &[String]) -> ! {
    let arg = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    assert_eq!(
        args.get(..2),
        Some(&["service".to_owned(), "run".to_owned()][..])
    );
    let config = arg("--config").expect("--config");
    let socket = arg("--socket").expect("--socket");
    let dir = Path::new(&config).parent().unwrap().to_path_buf();
    let scenario = std::fs::read_to_string(dir.join("fake-scenario")).unwrap_or_default();
    let has = |word: &str| scenario.lines().any(|l| l.trim() == word);
    let mut runs = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("fake-runs"))
        .unwrap();
    writeln!(runs, "{}", std::process::id()).unwrap();
    drop(runs);
    log(&format!(
        "INFO sinden_driver::fake: started: {}",
        args.join(" ")
    ));
    log("INFO other_crate: not MiSTerStation's");
    log("a line of another form");
    if has("exit-at-once") {
        std::process::exit(3);
    }
    if has("ignore-term") {
        static FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        crate::core::sys::signal::catch(
            libc::SIGTERM,
            crate::core::sys::signal::Catch {
                flag: &FLAG,
                wake: None,
                thread: None,
            },
        )
        .unwrap();
    }

    let fake: FakeRef = Arc::new(Mutex::new(state(args, &scenario, config)));

    let ignore_eof = has("ignore-term");
    std::thread::spawn(move || {
        let mut sink = Vec::new();
        let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut sink);
        if !ignore_eof {
            log("INFO sinden_driver::fake: standard input closed, stopping");
            std::process::exit(0);
        }
    });

    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600));
    }
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let fake = fake.clone();
        std::thread::spawn(move || serve(&fake, stream));
    }
    std::process::exit(0);
}

/// The fake's state from its command line and its scenario.
fn state(args: &[String], scenario: &str, config: String) -> Fake {
    // the file: each gun's mode as the scenario gives it
    let mut values = BTreeMap::new();
    let guns = scenario
        .lines()
        .find_map(|l| l.strip_prefix("guns="))
        .unwrap_or("")
        .split(',')
        .filter(|g| !g.is_empty())
        .map(|g| {
            let mut parts = g.split(':');
            let player: u8 = parts.next().unwrap().parse().unwrap();
            let device = parts.next().unwrap().to_owned();
            if let Some(mode) = parts.next() {
                let key = if player == 2 {
                    "JoystickP2"
                } else {
                    "Joystick"
                };
                let value = if mode == "joystick" { "1" } else { "0" };
                values.insert(key.to_owned(), value.to_owned());
            }
            Gun {
                player,
                device,
                state: "aiming".to_owned(),
                error: None,
            }
        })
        .collect();
    // `file=KEY=VALUE`: a key of the file (a driver from 0.2.3 reports
    // `AimedAwayDelay` with its default; an older one only from its file)
    for (k, v) in scenario
        .lines()
        .filter_map(|l| l.strip_prefix("file=")?.split_once('='))
    {
        values.insert(k.to_owned(), v.to_owned());
    }
    // `--default KEY=VALUE`: when the file does not set the key;
    // `--set KEY=VALUE`: over the file, for both players
    let mut forced = BTreeMap::new();
    for (i, a) in args.iter().enumerate() {
        let Some((k, v)) = args.get(i + 1).and_then(|kv| kv.split_once('=')) else {
            continue;
        };
        match a.as_str() {
            "--default" => {
                values.entry(k.to_owned()).or_insert_with(|| v.to_owned());
            }
            "--set" => {
                forced.insert(k.to_owned(), v.to_owned());
            }
            _ => {}
        }
    }
    values
        .entry("Joystick".to_owned())
        .or_insert_with(|| "0".to_owned());
    values.insert("CameraContrast".to_owned(), "50".to_owned());
    Fake {
        config,
        values,
        forced,
        guns,
        subscribers: Vec::new(),
    }
}

fn mode(fake: &Fake, player: u8) -> &'static str {
    let value = fake.forced.get("Joystick").or_else(|| {
        (player == 2)
            .then(|| fake.values.get("JoystickP2"))
            .flatten()
            .or_else(|| fake.values.get("Joystick"))
    });
    if value.map(String::as_str) == Some("1") {
        "joystick"
    } else {
        "mouse"
    }
}

fn gun_json(fake: &Fake, gun: &Gun) -> String {
    // the camera's usbfs node (driver 0.4.0 and later): player 1's camera
    // is device 004 of bus 001, as in the driver's own example
    let mut out = format!(
        "{{\"player\":{},\"port\":\"/dev/ttyACM{}\",\"camera\":\"/dev/bus/usb/001/{:03}\",\"firmware\":\"1.9\",\"state\":",
        gun.player,
        gun.player - 1,
        u32::from(gun.player) + 3
    );
    push_string(&mut out, &gun.state);
    out.push_str(",\"error\":");
    match &gun.error {
        Some(error) => push_string(&mut out, error),
        None => out.push_str("null"),
    }
    out.push_str(",\"mode\":");
    push_string(&mut out, mode(fake, gun.player));
    out.push_str(",\"device\":");
    push_string(&mut out, &gun.device);
    out.push_str(",\"vendor\":5824,\"product\":3841}");
    out
}

fn status_json(fake: &Fake) -> String {
    let guns: Vec<String> = fake.guns.iter().map(|g| gun_json(fake, g)).collect();
    format!("{{\"guns\":[{}]}}", guns.join(","))
}

fn config_json(fake: &Fake) -> String {
    let mut out = String::from("{\"path\":");
    push_string(&mut out, &fake.config);
    out.push_str(",\"values\":{");
    let mut values = fake.values.clone();
    values.extend(fake.forced.clone());
    for (i, (k, v)) in values.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_string(&mut out, k);
        out.push(':');
        push_string(&mut out, v);
    }
    out.push_str("}}");
    out
}

fn broadcast(fake: &mut Fake, event: &str, gun: &Gun) {
    let line = format!(
        "{{\"event\":\"{event}\",\"gun\":{}}}\n",
        gun_json(fake, gun)
    );
    fake.subscribers
        .retain_mut(|s| s.write_all(line.as_bytes()).is_ok());
}

fn serve(fake: &FakeRef, stream: UnixStream) {
    let mut out = stream.try_clone().unwrap();
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let doc = Document::parse(line.as_bytes());
        let root = doc.root();
        let id = match root.get("id") {
            Value::Int(i) => i.to_string(),
            _ => "null".to_owned(),
        };
        let method = root.string_member("method").unwrap_or_default();
        let mut f = lock(fake);
        let result = match method.as_str() {
            "version" => Ok("{\"driver\":\"0.0.0-fake\",\"api\":1}".to_owned()),
            "status" => Ok(status_json(&f)),
            "get_config" => Ok(config_json(&f)),
            "set_config"
                if root.get("params").get("values").members().any(|(k, _)| {
                    f.forced
                        .contains_key(String::from_utf8_lossy(k).trim_end_matches("P2"))
                }) =>
            {
                Err("a key set on the command line cannot be changed".to_owned())
            }
            "set_config" => {
                for (k, v) in root.get("params").get("values").members() {
                    f.values.insert(
                        String::from_utf8_lossy(k).into_owned(),
                        v.get_string().into_owned(),
                    );
                }
                // the guns restart with the new file
                for gun in f.guns.clone() {
                    broadcast(&mut f, "gun_removed", &gun);
                    broadcast(&mut f, "gun_added", &gun);
                }
                Ok(config_json(&f))
            }
            "subscribe" => {
                let answer = format!("{{\"id\":{id},\"result\":{}}}\n", status_json(&f));
                let _ = out.write_all(answer.as_bytes());
                f.subscribers.push(out.try_clone().unwrap());
                continue;
            }
            "fake_state" => {
                let params = root.get("params");
                let player = u8::try_from(params.get("player").get_int()).unwrap_or(0);
                let state = params.string_member("state").unwrap_or_default();
                let error = params.string_member("error");
                let gun = f.guns.iter_mut().find(|g| g.player == player).map(|g| {
                    g.state = state;
                    g.error = error;
                    g.clone()
                });
                if let Some(gun) = gun {
                    broadcast(&mut f, "state", &gun);
                }
                Ok("{}".to_owned())
            }
            "fake_exit" => {
                log("ERROR sinden_driver::fake: asked to fail");
                std::process::exit(1);
            }
            other => Err(format!("unknown method {other:?}")),
        };
        drop(f);
        let answer = match result {
            Ok(r) => format!("{{\"id\":{id},\"result\":{r}}}\n"),
            Err(e) => {
                let mut s = format!("{{\"id\":{id},\"error\":");
                push_string(&mut s, &e);
                s.push_str("}\n");
                s
            }
        };
        if out.write_all(answer.as_bytes()).is_err() {
            return;
        }
    }
}
