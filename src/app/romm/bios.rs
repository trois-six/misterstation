//! BIOS files from the server (Batocera's `RommBios`), on a Batocera
//! installation: `batocera-systems` says which files are missing, the
//! server's firmware list which of them it has. MiSTer's cores have
//! another way (their boot ROMs come with the updates): nothing there.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::client::{Client, Error, Json};
use super::config::{self, Config};
use super::names;
use crate::app::api_system;
use crate::app::library_index::{Reader, Writer};
use crate::app::scrapers::rapid_json::Value;
use crate::core::http_req::HttpReq;
use crate::core::utils::file_system_util;

const MAGIC: &str = "romm-firmware-1";
/// The largest BIOS downloaded: the PS3 firmware is 200 MB.
const MAX_SIZE: u64 = 512 * 1024 * 1024;

/// A BIOS file of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Firmware {
    pub id: u32,
    pub name: String,
    pub md5: String,
    pub size: u64,
}

fn list_path(url: &str) -> String {
    format!("{}/firmware.lib", config::server_cache_dir(url))
}

/// Keeps the server's list.
pub fn write_list(url: &str, answer: &Value) {
    let mut w = Writer::default();
    w.str(MAGIC);
    let files: Vec<&Value> = answer
        .items()
        .iter()
        .filter(|f| f.id("id") > 0 && !f.boolean("missing_from_fs", false))
        .collect();
    w.num(files.len() as u64);
    for f in files {
        w.num(u64::from(f.id("id")));
        w.str(&f.text("file_name"));
        w.str(&f.text("md5_hash").to_lowercase());
        w.num(f.count("file_size_bytes"));
    }
    let path = list_path(url);
    if let Err(e) = file_system_util::write_file_atomic(&path, &w.buf) {
        log::error!("RomM: {path}: {e}");
    }
}

/// The server's list, as last synchronized.
pub fn read_list(url: &str) -> Vec<Firmware> {
    fn decode(data: &[u8]) -> Option<Vec<Firmware>> {
        let mut r = Reader::new(data);
        if r.str()? != MAGIC {
            return None;
        }
        let mut files = Vec::new();
        for _ in 0..r.num()? {
            files.push(Firmware {
                id: r.u32()?,
                name: r.str()?.to_owned(),
                md5: r.str()?.to_owned(),
                size: r.num()?,
            });
        }
        Some(files)
    }
    std::fs::read(list_path(url))
        .ok()
        .and_then(|data| decode(&data))
        .unwrap_or_default()
}

/// A file `batocera-systems` misses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    /// From the folder holding `bios` (`bios/dc/dc_boot.bin`).
    pub path: String,
    /// The hash it must have, empty for any.
    pub md5: String,
}

/// What [`download`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    pub downloaded: usize,
    pub not_on_server: usize,
    pub failed: usize,
}

/// The missing files of `system` (every system when empty), as
/// `batocera-systems` finds them: a script, for a worker thread. A file
/// with another content is the user's: left alone.
pub fn missing(system: &str) -> Vec<Missing> {
    api_system::get_bios_informations(system)
        .into_iter()
        .flat_map(|s| s.bios)
        .filter(|f| f.status == "MISSING")
        .map(|f| Missing {
            path: f.path,
            md5: f.md5,
        })
        .collect()
}

/// Whether a server that may have BIOS files is paired.
pub fn is_available() -> bool {
    let config = Config::load();
    config.is_usable() && !read_list(&config.url).is_empty()
}

/// The file of the server for `missing`: the same hash, else the same name
/// when no hash is asked for.
fn match_of<'a>(missing: &Missing, files: &'a [Firmware]) -> Option<&'a Firmware> {
    let md5 = missing.md5.to_lowercase();
    if md5.is_empty() || md5 == "-" {
        let name = missing.path.rsplit('/').next()?;
        files.iter().find(|f| f.name.eq_ignore_ascii_case(name))
    } else {
        files.iter().find(|f| f.md5 == md5)
    }
}

/// Downloads what the server has of `missing` under `root` (the folder
/// holding `bios`); a file already there is never replaced.
pub fn download(
    config: &Config,
    root: &str,
    missing: &[Missing],
    cancel: &AtomicBool,
    progress: &dyn Fn(&str),
) -> Outcome {
    let client = Client::of(config);
    let files = read_list(&config.url);
    let mut outcome = Outcome::default();
    for m in missing {
        let Some(path) = names::relative_path(&m.path).filter(|p| p.starts_with("bios/")) else {
            continue;
        };
        let Some(file) = match_of(m, &files) else {
            outcome.not_on_server += 1;
            continue;
        };
        progress(&file.name);
        let target = format!("{root}/{path}");
        match download_one(&client, file, m, Path::new(&target), cancel) {
            Ok(()) => outcome.downloaded += 1,
            Err(Error::Cancelled) => return outcome,
            Err(e) => {
                log::warn!("RomM: BIOS {path}: {}", e.message());
                outcome.failed += 1;
            }
        }
    }
    outcome
}

fn download_one(
    client: &Client,
    file: &Firmware,
    missing: &Missing,
    target: &Path,
    cancel: &AtomicBool,
) -> Result<(), Error> {
    if target.symlink_metadata().is_ok() {
        return Err(Error::Storage(format!("{} exists", target.display())));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error::Storage(e.to_string()))?;
    }
    let url = format!(
        "/api/firmware/{}/content/{}",
        file.id,
        HttpReq::url_encode(&file.name)
    );
    super::download::fetch_file(
        client,
        &super::download::Source {
            url: &url,
            size: file.size,
            max: MAX_SIZE,
            md5: if missing.md5.len() == 32 {
                &missing.md5
            } else {
                &file.md5
            },
        },
        target,
        cancel,
        &mut |_| {},
    )
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Answer, FakeServer, Home};
    use super::*;
    use crate::app::scrapers::rapid_json::Document;

    #[test]
    fn missing_files_are_downloaded_and_checked() {
        let home = Home::batocera();
        let server = FakeServer::start(|r| match r.path.as_str() {
            "/api/firmware/1/content/boot.bin" => Answer::ok(b"boot".to_vec()),
            "/api/firmware/2/content/bad.bin" => Answer::ok(b"evil".to_vec()),
            _ => Answer::status(404, ""),
        });
        let config = Config {
            url: server.url.clone(),
            ..Config::default()
        };
        let md5 = format!("{:x}", md5::compute(b"boot"));
        let list = format!(
            r#"[{{"id":1,"file_name":"boot.bin","md5_hash":"{}","file_size_bytes":4}},
            {{"id":2,"file_name":"bad.bin","md5_hash":"{}","file_size_bytes":4}},
            {{"id":3,"file_name":"gone.bin","missing_from_fs":true}}]"#,
            md5.to_uppercase(),
            "0".repeat(32)
        );
        std::fs::create_dir_all(config::server_cache_dir(&server.url)).unwrap();
        write_list(&server.url, Document::parse(list.as_bytes()).root());
        assert_eq!(read_list(&server.url).len(), 2);

        let missing = |path: &str, md5: &str| Missing {
            path: path.into(),
            md5: md5.into(),
        };
        let root = home.path("");
        let outcome = download(
            &config,
            root.trim_end_matches('/'),
            &[
                missing("bios/dc/other-name.bin", &md5),
                missing("bios/bad.bin", ""),
                missing("bios/unknown.bin", ""),
                missing("bios/../../x", &md5),
                missing("etc/passwd", &md5),
            ],
            &AtomicBool::new(false),
            &|_| {},
        );
        assert_eq!(
            outcome,
            Outcome {
                downloaded: 1,
                not_on_server: 1,
                failed: 1
            }
        );
        assert_eq!(
            std::fs::read(home.path("bios/dc/other-name.bin")).unwrap(),
            b"boot"
        );
        assert_eq!(std::fs::read_dir(home.path("bios")).unwrap().count(), 1);
    }
}
