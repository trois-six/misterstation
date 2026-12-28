//! The support file: one archive with what a bug report needs, made only
//! when the user asks (SYSTEM SETTINGS > INFORMATION > CREATE A SUPPORT
//! FILE, Batocera's `batocera-support` on MiSTer).
//!
//! `misterstation-support.zip` at the root of Main's storage, where it is
//! found at once from a computer; the next one replaces it. It holds:
//!
//! * `report.txt`: the versions, the machine, the drives (never the
//!   network's names and addresses) and the installed cores;
//! * `logs/`: `es_log.txt`, the previous session's, the kernel's messages;
//! * `settings/`: MiSTerStation's settings and systems, `MiSTer.ini` and
//!   its alternatives, `downloader*.ini`;
//! * `input.txt`: the connected controllers.
//!
//! **Nothing secret goes in**, in two passes: the value of each setting
//! whose name says it is a secret, an account or a server is hidden where
//! it is written ([`hide_values`]), then every such value, the Wi-Fi's
//! names and keys, the share's account and the credentials of the music
//! services and RomM are looked for in all the files and hidden again, as
//! are MAC addresses ([`Scrubber`]). Each file is cut to its last
//! [`MAX_FILE`] bytes.
//!
//! Cost: nothing until asked; then a few files read, one `dmesg` and the
//! listing of the cores' folders.

use std::fmt::Write as _;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::atomic;
use super::cifs::CifsConfig;
use super::info::{self, SystemInfo};
use super::services::Host;
use super::{main_root_dir, wpa};
use crate::core::utils::redact::{self, REDACTED};
use crate::core::utils::zip::writer::Writer;

/// The archive's name, at the root of Main's storage.
pub const FILE_NAME: &str = "misterstation-support.zip";
/// The most kept of each file (its end).
const MAX_FILE: u64 = 1024 * 1024;
/// The shortest value looked for in the files: a shorter one would hide
/// ordinary words.
const MIN_SECRET: usize = 4;

/// What a setting's name holds when its value is not to be shared.
const SECRET_NAMES: [&str; 16] = [
    "pass",
    "token",
    "secret",
    "user",
    "login",
    "account",
    "apikey",
    "api_key",
    "psk",
    "ssid",
    "email",
    "wifi.key",
    "server",
    "identity",
    "client_id",
    "device_id",
];

/// Whether the value of the setting `name` is hidden.
fn is_secret_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SECRET_NAMES.iter().any(|s| name.contains(s))
}

/// An on/off or a number is a choice, not a secret (`UseCustomServer`).
fn is_plain_choice(value: &str) -> bool {
    matches!(value, "" | "true" | "false" | "auto") || value.bytes().all(|b| b.is_ascii_digit())
}

/// The name and the place of the value in a line of `es_settings.cfg`
/// (`<string name="..." value="..."/>`) or of an INI file (`name=value`).
fn setting_of(line: &str) -> Option<(&str, std::ops::Range<usize>)> {
    let attribute = |key: &str| {
        let start = line.find(key)? + key.len();
        let end = start + line[start..].find('"')?;
        Some(start..end)
    };
    if line.trim_start().starts_with('<') {
        let name = attribute("name=\"")?;
        return Some((&line[name], attribute("value=\"")?));
    }
    let (name, value) = line.split_once('=')?;
    let start = line.len() - value.trim_start().len();
    Some((name.trim(), start..start + value.trim().len()))
}

/// `text` with the values of the secret settings hidden; each is added to
/// `secrets`.
pub fn hide_values(text: &str, secrets: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        match setting_of(line) {
            Some((name, value))
                if is_secret_name(name) && !is_plain_choice(&line[value.clone()]) =>
            {
                let hidden = &line[value.clone()];
                secrets.push(hidden.trim_matches(['"', '\'']).to_owned());
                out.push_str(&line[..value.start]);
                out.push_str(REDACTED);
                out.push_str(&line[value.end..]);
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// The secret values of a credentials file (`name=value` lines, or JSON):
/// such a file is never copied, its values are looked for in the others.
fn values_of(text: &str, secrets: &mut Vec<String>) {
    let quoted: Vec<&str> = text.split('"').collect();
    for pair in quoted.windows(4).skip(1).step_by(2) {
        if pair[1].trim() == ":" && is_secret_name(pair[0]) {
            secrets.push(pair[2].to_owned());
        }
    }
    for line in text.lines() {
        if let Some((name, value)) = line.split_once('=')
            && is_secret_name(name)
        {
            secrets.push(value.trim().trim_matches('"').to_owned());
        }
    }
}

/// Hides the known secrets, the logins inside URLs and the MAC addresses.
pub struct Scrubber {
    /// The longest first: a value holding another is hidden whole.
    secrets: Vec<String>,
}

impl Scrubber {
    pub fn new(mut secrets: Vec<String>) -> Self {
        secrets.retain(|s| s.len() >= MIN_SECRET && !is_plain_choice(s) && s != REDACTED);
        secrets.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        secrets.dedup();
        Self { secrets }
    }

    pub fn scrub(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for secret in &self.secrets {
            if text.contains(secret.as_str()) {
                text = text.replace(secret.as_str(), REDACTED);
            }
        }
        hide_macs(&hide_logins(&text))
    }
}

/// Each `http(s)://` address of `text` as [`redact::url`] shows it.
fn hide_logins(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let (before, tail) = rest.split_at(at);
        out.push_str(before);
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
            .unwrap_or(tail.len());
        // a value hidden already: nothing left to read in this address
        out.push_str(&redact::url(&tail[..end]));
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// `xx:xx:xx:xx:xx:xx` hidden, whatever it is the address of.
fn hide_macs(text: &str) -> String {
    const LEN: usize = 17;
    let bytes = text.as_bytes();
    let is_mac = |at: usize| {
        bytes.get(at..at + LEN).is_some_and(|w| {
            w.iter().enumerate().all(|(i, b)| {
                if i % 3 == 2 {
                    *b == b':'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
        })
    };
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    let mut at = 0;
    while at < bytes.len() {
        if is_mac(at) {
            out.push_str(&text[from..at]);
            out.push_str("xx:xx:xx:xx:xx:xx");
            at += LEN;
            from = at;
        } else {
            at += 1;
        }
    }
    out.push_str(&text[from..]);
    out
}

/// The last [`MAX_FILE`] bytes of a text file.
fn read_tail(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file
        .metadata()
        .ok()
        .filter(std::fs::Metadata::is_file)?
        .len();
    file.seek(SeekFrom::Start(len.saturating_sub(MAX_FILE)))
        .ok()?;
    let mut data = Vec::new();
    file.take(MAX_FILE).read_to_end(&mut data).ok()?;
    Some(String::from_utf8_lossy(&data).into_owned())
}

/// The names in `dir`, sorted, without case.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// The INI files of Main's root worth sharing.
fn ini_files(root: &Path) -> Vec<String> {
    let mut files = names(root);
    files.retain(|n| {
        let n = n.to_ascii_lowercase();
        n.ends_with(".ini")
            && n != "mister_example.ini"
            && (n.starts_with("mister") || n.starts_with("downloader"))
    });
    files
}

/// `report.txt`.
fn report(info: &SystemInfo, root: &Path) -> String {
    let or = |v: &Option<String>| v.clone().unwrap_or_else(|| "?".to_owned());
    let mut s = String::new();
    // writing to a String cannot fail
    let _ = writeln!(
        s,
        "MiSTerStation {}, built {}",
        info.misterstation_version, info.misterstation_built
    );
    let _ = writeln!(s, "Main_MiSTer {}", or(&info.main_version));
    let _ = writeln!(s, "Linux {}", or(&info.linux_version));
    let _ = writeln!(s, "Kernel {}", or(&info.kernel.release));
    if let Some(m) = info.memory {
        let _ = writeln!(
            s,
            "Memory: {} MB available of {} MB",
            m.available_kib / 1024,
            m.total_kib / 1024
        );
    }
    if let Some(l) = info.load {
        let _ = writeln!(s, "Load: {:.2} {:.2} {:.2}", l[0], l[1], l[2]);
    }
    if let Some(t) = info.uptime {
        let _ = writeln!(s, "Up for {} minutes", t.as_secs() / 60);
    }
    if let Some(d) = info.display {
        let _ = writeln!(s, "Framebuffer: {}x{} {:?}", d.width, d.height, d.format);
    }
    let _ = writeln!(s, "Main's storage: {}", info.main_root.display());
    s.push_str("\nDrives:\n");
    for d in &info.storages {
        let _ = writeln!(
            s,
            "  {} {} {} MB free of {} MB",
            d.mount_point,
            d.fs_type.as_deref().unwrap_or("?"),
            d.available_bytes >> 20,
            d.total_bytes >> 20
        );
    }
    s.push_str("\nCores:\n");
    for folder in names(root).iter().filter(|n| n.starts_with('_')) {
        for core in names(&root.join(folder)) {
            if core.to_ascii_lowercase().ends_with(".rbf") {
                let _ = writeln!(s, "  {folder}/{core}");
            }
        }
    }
    s
}

/// Writes the support file; its path. `user_es` is MiSTerStation's folder
/// (`~/.emulationstation`). Blocking: call it on the menu's worker.
///
/// # Errors
///
/// The archive cannot be written.
pub fn create(host: &Host<'_>, user_es: &Path) -> io::Result<PathBuf> {
    let roots = &host.roots;
    let root = main_root_dir(roots);
    let mut secrets = Vec::new();

    // the settings first: they say what to hide everywhere
    let mut files: Vec<(String, String)> = Vec::new();
    let mut settings = |dir: &Path, name: &str| {
        if let Some(text) = read_tail(&dir.join(name)) {
            let text = hide_values(&text, &mut secrets);
            files.push((format!("settings/{name}"), text));
        }
    };
    for name in ["es_settings.cfg", "es_systems.cfg", "es_input.cfg"] {
        settings(user_es, name);
    }
    for name in ini_files(&root) {
        settings(&root, &name);
    }
    if let Some(text) = read_tail(&roots.media_fat.join(wpa::CONFIG)) {
        values_of(&text, &mut secrets);
    }
    let (share, _) = CifsConfig::load(roots);
    secrets.extend(["USERNAME", "PASSWORD", "SERVER"].map(|k| share.get(k).to_owned()));
    if let Some(text) = read_tail(&user_es.join("romm/credentials.json")) {
        values_of(&text, &mut secrets);
    }
    let accounts = user_es.join("music-sources");
    for name in names(&accounts) {
        if let Some(text) = read_tail(&accounts.join(name)) {
            values_of(&text, &mut secrets);
        }
    }

    files.push((
        "report.txt".to_owned(),
        report(&info::collect(roots), &root),
    ));
    for name in ["es_log.txt", "es_log.txt.bak"] {
        if let Some(text) = read_tail(&user_es.join(name)) {
            files.push((format!("logs/{name}"), text));
        }
    }
    match host.run("/bin/dmesg", &[]) {
        Ok(out) => files.push((
            "logs/kernel.txt".to_owned(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )),
        Err(e) => log::warn!("support file: dmesg: {e}"),
    }
    if let Some(text) = read_proc(&roots.proc_dir.join("bus/input/devices")) {
        files.push(("input.txt".to_owned(), text));
    }

    let scrubber = Scrubber::new(secrets);
    let mut zip = Writer::new(Vec::new());
    for (name, text) in &files {
        zip.add(name, scrubber.scrub(text).as_bytes())?;
    }
    let path = root.join(FILE_NAME);
    atomic::write_atomic(&path, &zip.finish()?, None)?;
    Ok(path)
}

/// A file of `/proc` (its size is 0).
fn read_proc(path: &Path) -> Option<String> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_FILE)
        .read_to_end(&mut data)
        .ok()?;
    Some(String::from_utf8_lossy(&data).into_owned())
}

#[cfg(test)]
mod tests;
