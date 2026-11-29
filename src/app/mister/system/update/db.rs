//! A Downloader database (`db.json` / `db.json.zip`).
//!
//! Format from Downloader's `docs/custom-databases.md` and
//! `docs/custom-databases-archives.md`, checked against Distribution's
//! `db.json` (study, "Updates"):
//!
//! * `v` (format version, only 0 and 1 are understood; v0 marks external
//!   paths with a leading `|` instead of `"path": "pext"`), `db_id` (must
//!   match the INI section), `timestamp`, `files`, `folders`, optional
//!   `base_files_url`, `tag_dictionary`, `default_options` (`filter`,
//!   `store_replica`), `archives`, `linux`.
//! * File entries: `hash` (MD5), `size`, optional `url`, `tags`,
//!   `overwrite`, `path` (`pext` or `system`), `reboot`, `tmp`, `backup`,
//!   `tangle`.
//! * Archives are kept under Downloader's internal names, since that is
//!   what its store records: `archive_file` is `contents_file`,
//!   `summary_inline` is `internal_summary`, `target_folder` is
//!   `target_folder_path`, `extract: all|selective` is `kind:
//!   extract_all_contents|extract_single_files`, and summary entries'
//!   `arc_id`/`arc_at` are `zip_id`/`zip_path`.
//!
//! Paths are validated as Downloader does: relative, no `..`, not into
//! `linux/`, `screenshots/`, `savestates/`, `downloader/`, never
//! `MiSTer.ini` and its alternatives, and `MiSTer`, `menu.rbf`,
//! `Scripts/update.sh` only for Distribution. URLs must be `http(s)` to a
//! public host.

use super::json::{Json, Map};

/// The database format version this implementation understands.
pub const LATEST_SUPPORTED_VERSION: i64 = 1;

/// A validated database.
#[derive(Debug, Clone)]
pub struct Db {
    pub db_id: String,
    pub version: i64,
    pub timestamp: i64,
    pub files: Map,
    pub folders: Map,
    /// Archives (and v0 `zips`), under Downloader's internal field names.
    pub zips: Map,
    pub base_files_url: String,
    pub tag_dictionary: Map,
    pub linux: Option<Json>,
    /// `default_options.filter`, stripped and lowercased.
    pub default_filter: Option<String>,
    /// `default_options.store_replica`.
    pub store_replica: Option<String>,
}

/// Why a database (or one of its entries) was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbError(pub String);

impl std::fmt::Display for DbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DbError {}

fn fix_msg(section: &str, what: &str) -> DbError {
    DbError(format!(
        "Database \"{section}\" needs a {what} field. The database maintainer should fix this."
    ))
}

impl Db {
    /// Validates the parsed `db.json` of INI section `section`, migrating
    /// a v0 database.
    pub fn from_json(props: Json, section: &str) -> Result<Self, DbError> {
        let Json::Obj(mut props) = props else {
            return Err(DbError(format!(
                "Database \"{section}\" has improper format. The database maintainer should fix this."
            )));
        };
        for field in ["db_id", "files", "folders", "timestamp"] {
            if !props.contains_key(field) {
                return Err(fix_msg(section, &format!("\"{field}\"")));
            }
        }
        let version = match props.get("v") {
            None => 0,
            Some(Json::Int(v)) if *v >= 0 => *v,
            Some(_) => return Err(fix_msg(section, "valid \"v\"")),
        };
        let db_id = match props.get("db_id") {
            Some(Json::Str(s)) => s.to_lowercase(),
            Some(Json::Int(i)) => i.to_string(),
            Some(other) => super::json::to_python_string(other).to_lowercase(),
            None => unreachable!(),
        };
        if db_id != section.to_lowercase() {
            return Err(DbError(format!(
                "Section \"{section}\" does not match database id \"{db_id}\". Fix your INI file."
            )));
        }
        let Some(Json::Int(timestamp)) = props.get("timestamp").cloned() else {
            return Err(fix_msg(section, "valid \"timestamp\""));
        };
        let take_map = |props: &mut Map, field: &str| -> Result<Map, DbError> {
            match props.remove(field) {
                Some(Json::Obj(m)) => Ok(m),
                None => Ok(Map::new()),
                Some(_) => Err(fix_msg(section, &format!("valid \"{field}\""))),
            }
        };
        let files = take_map(&mut props, "files")?;
        let mut folders = take_map(&mut props, "folders")?;
        let mut zips = take_map(&mut props, "zips")?;
        for (_, z) in zips.iter_mut() {
            if let Some(m) = z.as_obj_mut() {
                m.insert("format", Json::from("zip"));
            }
        }
        let archives = take_map(&mut props, "archives")?;
        for (id, desc) in archives.into_entries() {
            zips.insert(id, rename_archive(&desc));
        }
        let base_files_url = match props.get("base_files_url") {
            None => String::new(),
            Some(Json::Str(s)) => s.clone(),
            Some(_) => return Err(fix_msg(section, "valid \"base_files_url\"")),
        };
        let tag_dictionary = take_map(&mut props, "tag_dictionary")?;
        let linux = match props.remove("linux") {
            None | Some(Json::Null) => None,
            Some(l @ Json::Obj(_)) => Some(l),
            Some(_) => return Err(fix_msg(section, "valid \"linux\"")),
        };
        let (default_filter, store_replica) = parse_default_options(props.get("default_options"))
            .map_err(|fields| {
                DbError(format!(
                    "Database \"{section}\" has invalid default options: {fields}. The database maintainer should fix this."
                ))
            })?;
        // folder keys lose a trailing '/'
        let to_fix: Vec<String> = folders
            .keys()
            .filter(|k| k.ends_with('/'))
            .map(str::to_owned)
            .collect();
        for k in to_fix {
            if let Some(v) = folders.remove(&k) {
                folders.insert(k[..k.len() - 1].to_owned(), v);
            }
        }
        let mut db = Self {
            db_id,
            version,
            timestamp,
            files,
            folders,
            zips,
            base_files_url,
            tag_dictionary,
            linux,
            default_filter,
            store_replica,
        };
        db.migrate()?;
        Ok(db)
    }

    /// v0 to v1: `|path` becomes `path` with `"path": "pext"`.
    fn migrate(&mut self) -> Result<(), DbError> {
        if self.version == 0 {
            migrate_v0_entries(&mut self.files);
            migrate_v0_entries(&mut self.folders);
            for (_, z) in self.zips.iter_mut() {
                let Some(z) = z.as_obj_mut() else { continue };
                if let Some(Json::Str(t)) = z.get("target_folder_path")
                    && let Some(rest) = t.strip_prefix('|')
                {
                    let rest = rest.to_owned();
                    z.insert("target_folder_path", Json::Str(rest));
                    z.insert("path", Json::from("pext"));
                }
                if let Some(Json::Obj(summary)) = z.get_mut("internal_summary") {
                    if let Some(Json::Obj(f)) = summary.get_mut("files") {
                        migrate_v0_entries(f);
                    }
                    if let Some(Json::Obj(f)) = summary.get_mut("folders") {
                        migrate_v0_entries(f);
                    }
                }
            }
            self.version = 1;
        }
        if self.version != LATEST_SUPPORTED_VERSION {
            return Err(DbError(format!(
                "Database \"{}\" version {} requires a newer Downloader (current one supports up to v{LATEST_SUPPORTED_VERSION}). Update Downloader or configure \"db_url\" to point to a supported database version.",
                self.db_id, self.version
            )));
        }
        Ok(())
    }

    /// The `linux` entry's version, last 6 characters (Downloader compares
    /// that with `/MiSTer.version`).
    pub fn linux_version(&self) -> Option<String> {
        let v = self.linux.as_ref()?.str_of("version")?;
        let chars: Vec<char> = v.chars().collect();
        Some(chars[chars.len().saturating_sub(6)..].iter().collect())
    }
}

/// `default_options`: only `filter` and `store_replica` (plus four
/// options Downloader still tolerates and ignores).
fn parse_default_options(v: Option<&Json>) -> Result<(Option<String>, Option<String>), String> {
    let m = match v {
        None | Some(Json::Null) => return Ok((None, None)),
        Some(Json::Obj(m)) => m,
        Some(_) => return Err("Database-scoped options has improper format.".to_owned()),
    };
    let mut bad = Vec::new();
    let mut filter = None;
    let mut replica = None;
    for (k, v) in m.iter() {
        match k {
            "downloader_threads_limit"
            | "downloader_timeout"
            | "downloader_retries"
            | "base_path" => {}
            "filter" => match v {
                Json::Str(s) => filter = Some(s.trim().to_lowercase()),
                _ => bad.push(k.to_owned()),
            },
            "store_replica" => match v {
                Json::Str(s) if s.trim().starts_with('/') => {
                    replica = Some(s.trim().to_lowercase());
                }
                _ => bad.push(k.to_owned()),
            },
            _ => bad.push(k.to_owned()),
        }
    }
    if bad.is_empty() {
        Ok((filter, replica))
    } else {
        Err(bad.join(", "))
    }
}

fn migrate_v0_entries(entries: &mut Map) {
    let old: Vec<String> = entries
        .keys()
        .filter(|k| k.starts_with('|'))
        .map(str::to_owned)
        .collect();
    if old.is_empty() {
        return;
    }
    // the migrated entries go after the others, as Downloader re-inserts
    // them
    for k in old {
        if let Some(mut d) = entries.remove(&k) {
            if let Some(m) = d.as_obj_mut() {
                m.insert("path", Json::from("pext"));
            }
            entries.insert(k[1..].to_owned(), d);
        }
    }
}

/// An archive description under Downloader's internal field names; the
/// renamed fields go at the end, in Downloader's order.
pub fn rename_archive(desc: &Json) -> Json {
    let Some(m) = desc.as_obj() else {
        return desc.clone();
    };
    let mut out = Map::new();
    for (k, v) in m.iter() {
        if !matches!(
            k,
            "archive_file" | "summary_inline" | "target_folder" | "extract"
        ) {
            out.insert(k, v.clone());
        }
    }
    for (new, old) in [
        ("archive_file", "contents_file"),
        ("summary_inline", "internal_summary"),
        ("target_folder", "target_folder_path"),
    ] {
        if let Some(v) = m.get(new) {
            out.insert(old, v.clone());
        }
    }
    if let Some(v) = m.get("extract") {
        let kind = match v {
            Json::Str(s) if s == "all" => Json::from("extract_all_contents"),
            Json::Str(s) if s == "selective" => Json::from("extract_single_files"),
            other => other.clone(),
        };
        out.insert("kind", kind);
    }
    Json::Obj(out)
}

/// Archive summary entries: `arc_id`/`arc_at` to `zip_id`/`zip_path`.
pub fn rename_summary_fields(summary: &mut Map) {
    if let Some(Json::Obj(files)) = summary.get_mut("files") {
        for (_, e) in files.iter_mut() {
            let Some(e) = e.as_obj_mut() else { continue };
            if let Some(v) = e.remove("arc_id") {
                e.insert("zip_id", v);
            }
            if let Some(v) = e.remove("arc_at") {
                e.insert("zip_path", v);
            }
        }
    }
    if let Some(Json::Obj(folders)) = summary.get_mut("folders") {
        for (_, e) in folders.iter_mut() {
            let Some(e) = e.as_obj_mut() else { continue };
            if let Some(v) = e.remove("arc_id") {
                e.insert("zip_id", v);
            }
        }
    }
}

/// Validates an archive description; drops a `path` other than `pext`.
pub fn check_zip_description(desc: &mut Json, db_id: &str, zip_id: &str) -> Result<(), DbError> {
    let e = |what: &str| {
        DbError(format!(
            "Invalid zip \"{zip_id}\" for database: {db_id}. {what} The database maintainer should fix this."
        ))
    };
    let Some(m) = desc.as_obj_mut() else {
        return Err(e("It needs to contain a valid \"format\" field."));
    };
    if m.get("format").and_then(Json::as_str) != Some("zip") {
        return Err(e("It needs to contain a valid \"format\" field."));
    }
    if !matches!(
        m.get("kind").and_then(Json::as_str),
        Some("extract_all_contents" | "extract_single_files")
    ) {
        return Err(e("It needs to contain a valid \"kind\" field."));
    }
    if m.get("description").and_then(Json::as_str).is_none() {
        return Err(e("It needs to contain a valid \"description\" field."));
    }
    let Some(contents) = m.get("contents_file").and_then(Json::as_obj) else {
        return Err(e("It needs to contain a valid \"contents_file\" field."));
    };
    let has_internal = matches!(m.get("internal_summary"), Some(Json::Obj(_)));
    let has_file = matches!(m.get("summary_file"), Some(Json::Obj(_)));
    if !has_internal && !has_file {
        return Err(e("It needs to contain a valid summary field."));
    }
    check_file_info(contents, "Contents file", &e)?;
    if has_internal && let Some(Json::Obj(s)) = m.get_mut("internal_summary") {
        check_zip_summary(s, db_id, zip_id)?;
    }
    if let Some(Json::Obj(sf)) = m.get("summary_file") {
        check_file_info(sf, "Summary file", &e)?;
    }
    // Downloader bug fixed: the folder an `extract_all_contents` archive is
    // extracted to was never validated, so a database could extract into
    // `linux/` (`user-startup.sh` runs as root at boot) or any absolute
    // path. It now follows the rules of the database's file paths.
    match m.get("target_folder_path") {
        None => {}
        Some(Json::Str(t)) if check_target_folder(db_id, t).is_some() => {}
        Some(_) => {
            return Err(e(
                "It needs to contain a valid \"target_folder_path\" field.",
            ));
        }
    }
    if m.get("path").is_some_and(|p| p.as_str() != Some("pext")) {
        m.remove("path");
    }
    Ok(())
}

/// An archive's `target_folder_path` as a folder relative to the base
/// (`""` for the base itself: `./`), `None` when the database may not
/// install files in it (absolute, `..`, `linux/`, or anything
/// [`validate_path`] refuses for a file in it).
pub fn check_target_folder(db_id: &str, target: &str) -> Option<String> {
    if target.starts_with(['/', '\\']) {
        return None;
    }
    let folder = target
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect::<Vec<_>>()
        .join("/");
    if folder.is_empty() {
        return Some(folder);
    }
    // a file in it must be valid too: `linux` alone is a valid folder
    validate_path(db_id, &folder).ok()?;
    validate_path(db_id, &format!("{folder}/_")).ok()?;
    Some(folder)
}

fn check_file_info(info: &Map, what: &str, e: &dyn Fn(&str) -> DbError) -> Result<(), DbError> {
    if info.get("hash").and_then(Json::as_str).is_none() {
        return Err(e(&format!("{what} needs a valid hash.")));
    }
    if info.get("size").and_then(Json::as_i64).is_none() {
        return Err(e(&format!("{what} needs a valid size.")));
    }
    if !info
        .get("url")
        .and_then(Json::as_str)
        .is_some_and(is_url_valid)
    {
        return Err(e(&format!("{what} needs a valid url.")));
    }
    Ok(())
}

/// A summary (inline or downloaded): `files` and `folders` objects.
pub fn check_zip_summary(summary: &mut Map, db_id: &str, zip_id: &str) -> Result<(), DbError> {
    rename_summary_fields(summary);
    for field in ["files", "folders"] {
        if !matches!(summary.get(field), Some(Json::Obj(_))) {
            return Err(DbError(format!(
                "Invalid zip summary \"{zip_id}\" for database: {db_id}. Summary needs valid {field} dictionary. The database maintainer should fix this."
            )));
        }
    }
    Ok(())
}

/// Folders where only `overwrite: false` files may go.
const NON_OVERRIDABLE_FOLDERS: [&str; 1] = ["saves"];

/// Validates a file entry before it is fetched (`url` is the computed
/// source, if any).
pub fn check_file(path: &str, desc: &Json, db_id: &str, url: Option<&str>) -> Result<(), DbError> {
    let e = |what: &str| {
        DbError(format!(
            "Invalid file \"{path}\" for database: {db_id}. {what} The database maintainer should fix this."
        ))
    };
    let url = url.or_else(|| desc.str_of("url"));
    if !url.is_some_and(is_url_valid) {
        return Err(e(&format!("Invalid url \"{}\".", url.unwrap_or("None"))));
    }
    check_file_no_url(path, desc, db_id)
}

/// Validates a file entry extracted from an archive.
pub fn check_file_no_url(path: &str, desc: &Json, db_id: &str) -> Result<(), DbError> {
    let e = |what: &str| {
        DbError(format!(
            "Invalid file \"{path}\" for database: {db_id}. {what} The database maintainer should fix this."
        ))
    };
    let parts = validate_path(db_id, path)?;
    let overwrite = desc
        .get("overwrite")
        .map(|o| o != &Json::Bool(false))
        .unwrap_or(true);
    if NON_OVERRIDABLE_FOLDERS.contains(&parts[0].as_str()) && overwrite {
        return Err(e("Can not override in that folder."));
    }
    if desc.str_of("hash").is_none() {
        return Err(e("File needs a valid hash."));
    }
    if desc.get("size").and_then(Json::as_i64).is_none() {
        return Err(e("File needs a valid size."));
    }
    // Downloader bug fixed: see `paths::is_aux_name`
    for field in ["tmp", "backup"] {
        match desc.get(field) {
            None => {}
            Some(Json::Str(name)) if super::paths::is_aux_name(db_id, path, name) => {}
            Some(_) => return Err(e(&format!("File needs a valid {field}."))),
        }
    }
    Ok(())
}

/// Validates a path of database `db_id`; returns its lowercased parts.
pub fn validate_path(db_id: &str, path: &str) -> Result<Vec<String>, DbError> {
    let e = |what: &str| {
        DbError(format!(
            "Invalid file \"{path}\" for database: {db_id}. {what} The database maintainer should fix this."
        ))
    };
    if path.is_empty() || path.starts_with(['/', '.', '\\']) {
        return Err(e("Path should be valid."));
    }
    let lower = path.to_lowercase();
    let parts: Vec<String> = lower.split('/').map(str::to_owned).collect();
    // Not in Downloader (before its exceptions, which any database may
    // write): MiSTerStation installs the kernel modules database
    // with no prompt when a Sinden is plugged (`kernel_modules`,
    // `sinden_provision`); confined to its own folder, a database changed
    // by whoever can push to its repository cannot replace a program run
    // as root (MiSTerStation, the Sinden driver, a script) (security
    // review, SEC3-2; the manifests stay unsigned by the owner's decision).
    if db_id == super::catalog::KERNEL_MODULES_SECTION && parts[0] != KERNEL_MODULES_ROOT {
        return Err(e("Path should be in linux_modules/."));
    }
    const EXCEPTIONAL: [&str; 5] = [
        "linux",
        "linux/gamecontrollerdb",
        "linux/gamecontrollerdb/gamecontrollerdb.txt",
        "linux/gamecontrollerdb/gamecontrollerdb_user.txt",
        "yc.txt",
    ];
    const DISTRIBUTION_EXCEPTIONAL: [&str; 3] = ["linux/pdfviewer", "linux/lesskey", "linux/glow"];
    const INVALID: [&str; 7] = [
        "mister.ini",
        "mister_alt.ini",
        "mister_alt_1.ini",
        "mister_alt_2.ini",
        "mister_alt_3.ini",
        "mister.new",
        "downloader.ini",
    ];
    const DISTRIBUTION_ONLY: [&str; 3] = ["mister", "menu.rbf", "scripts/update.sh"];
    const INVALID_ROOTS: [&str; 4] = ["linux", "screenshots", "savestates", "downloader"];
    let distribution = db_id == super::config::DISTRIBUTION_MISTER_DB_ID;
    if EXCEPTIONAL.contains(&lower.as_str())
        || (distribution && DISTRIBUTION_EXCEPTIONAL.contains(&lower.as_str()))
    {
        return Ok(parts);
    }
    if INVALID.contains(&lower.as_str()) {
        return Err(e("Path should not be illegal."));
    }
    if !distribution && DISTRIBUTION_ONLY.contains(&lower.as_str()) {
        return Err(e("Path should only valid for distribution_mister."));
    }
    if parts.len() == 1 && lower.starts_with("downloader_") && lower.ends_with(".ini") {
        return Err(e("Path should not be illegal."));
    }
    if parts.iter().any(|p| p == "..") || INVALID_ROOTS.contains(&parts[0].as_str()) {
        return Err(e("Path can't contain root folders."));
    }
    Ok(parts)
}

/// The one folder the kernel modules database may install files in.
const KERNEL_MODULES_ROOT: &str = "linux_modules";

/// `http`/`https` to a named or public host (not `localhost`, not a
/// private or loopback address), no CR/LF.
///
/// This rule only sees the URL's text: a name that resolves to a LAN
/// address, or a redirect to one, gets past it. The addresses are checked
/// again when the transfer connects ([`super::fetch::NetFetcher`]'s
/// resolver, at every redirect too), except behind an HTTP proxy, which
/// resolves the names itself.
pub fn is_url_valid(url: &str) -> bool {
    let (scheme, rest) = match url.split_once("://") {
        Some(x) => x,
        None => return false,
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    if url.contains(['\r', '\n']) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    let host = if let Some(h) = hostport.strip_prefix('[') {
        h.split(']').next().unwrap_or("")
    } else {
        hostport.split(':').next().unwrap_or("")
    };
    if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
        return false;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) => is_public_ip(ip),
        Err(_) => true,
    }
}

/// Whether a database's file may be fetched from `ip`: not a private,
/// loopback, link-local, shared (CGNAT), benchmark, documentation,
/// reserved or broadcast address, an IPv6 unique-local or link-local
/// one, or an IPv4-mapped IPv6 form of any of these.
pub fn is_public_ip(ip: std::net::IpAddr) -> bool {
    let v4_private = |v4: std::net::Ipv4Addr| {
        v4.is_private()
            || v4.is_loopback()
            || v4.is_link_local()
            || v4.is_unspecified()
            || v4.is_broadcast()
            || v4.octets()[0] == 0
            || (v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]))
            || v4.is_documentation()
            || (v4.octets()[0] == 198 && (18..20).contains(&v4.octets()[1]))
            || v4.octets()[0] >= 240
    };
    let private = match ip {
        std::net::IpAddr::V4(v4) => v4_private(v4),
        std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4_private(v4),
            None => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        },
    };
    !private
}

/// `base_files_url + urllib.parse.quote(path)`; `None` without a base.
pub fn calculate_url(base_files_url: &str, path: &str) -> Option<String> {
    if base_files_url.trim().is_empty() {
        return None;
    }
    let mut url = String::with_capacity(base_files_url.len() + path.len());
    url.push_str(base_files_url);
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-' | b'~' | b'/') {
            url.push(b as char);
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    Some(url)
}

#[cfg(test)]
mod tests {
    use super::super::json::parse;
    use super::*;

    fn db(text: &str, section: &str) -> Result<Db, DbError> {
        Db::from_json(parse(text.as_bytes()).unwrap(), section)
    }

    #[test]
    fn validates_mandatory_fields_and_id() {
        assert!(db(r#"{"db_id": "a", "files": {}, "folders": {}}"#, "a").is_err());
        assert!(
            db(
                r#"{"db_id": "a", "files": {}, "folders": {}, "timestamp": 1}"#,
                "b"
            )
            .is_err()
        );
        assert!(
            db(
                r#"{"db_id": "a", "files": [], "folders": {}, "timestamp": 1}"#,
                "a"
            )
            .is_err()
        );
        assert!(
            db(
                r#"{"db_id": "A", "files": {}, "folders": {}, "timestamp": 1, "v": 2}"#,
                "a"
            )
            .is_err()
        );
        assert!(db(r#"[1]"#, "a").is_err());
        let d = db(
            r#"{"db_id": "My_DB", "v": 1, "timestamp": 5, "files": {}, "folders": {"a/": {}}, "default_options": {"filter": " Arcade "}}"#,
            "my_db",
        )
        .unwrap();
        assert_eq!(d.db_id, "my_db");
        assert!(d.folders.contains_key("a"));
        assert_eq!(d.default_filter.as_deref(), Some("arcade"));
        assert!(db(r#"{"db_id": "a", "timestamp": 1, "files": {}, "folders": {}, "default_options": {"x": 1}}"#, "a").is_err());
    }

    #[test]
    fn migrates_v0_pext_paths() {
        let d = db(
            r#"{"db_id": "a", "timestamp": 1, "files": {"|games/NES/x.nes": {"hash": "h", "size": 1}, "b": {}}, "folders": {"|games": {}}}"#,
            "a",
        )
        .unwrap();
        assert_eq!(d.version, 1);
        assert_eq!(d.files.keys().collect::<Vec<_>>(), ["b", "games/NES/x.nes"]);
        assert_eq!(
            d.files.get("games/NES/x.nes").unwrap().str_of("path"),
            Some("pext")
        );
        assert!(d.folders.contains_key("games"));
    }

    #[test]
    fn renames_archives() {
        let d = db(
            r#"{"db_id": "a", "v": 1, "timestamp": 1, "files": {}, "folders": {}, "archives": {"z": {"format": "zip", "extract": "all", "description": "d", "target_folder": "t/", "archive_file": {"hash": "h", "size": 1, "url": "https://x/z.zip"}, "summary_inline": {"files": {"t/a": {"arc_id": "z", "arc_at": "a", "hash": "h", "size": 1}}, "folders": {}}}}}"#,
            "a",
        )
        .unwrap();
        let mut z = d.zips.get("z").unwrap().clone();
        assert_eq!(
            z.as_obj().unwrap().keys().collect::<Vec<_>>(),
            [
                "format",
                "description",
                "contents_file",
                "internal_summary",
                "target_folder_path",
                "kind"
            ]
        );
        check_zip_description(&mut z, "a", "z").unwrap();
        let f = z
            .get("internal_summary")
            .unwrap()
            .get("files")
            .unwrap()
            .get("t/a")
            .unwrap();
        assert_eq!(f.str_of("zip_id"), Some("z"));
        assert_eq!(f.str_of("zip_path"), Some("a"));
    }

    #[test]
    fn archive_target_folders_follow_the_path_rules() {
        let zip = |target: &str| {
            parse(
                format!(
                    r#"{{"format": "zip", "kind": "extract_all_contents", "description": "d", "target_folder_path": {target}, "contents_file": {{"hash": "h", "size": 1, "url": "https://x/z.zip"}}, "internal_summary": {{"files": {{}}, "folders": {{}}}}}}"#
                )
                .as_bytes(),
            )
            .unwrap()
        };
        for ok in [r#""games/NES/""#, r#""_Arcade""#, r#""./""#] {
            assert!(
                check_zip_description(&mut zip(ok), "x", "z").is_ok(),
                "{ok}"
            );
        }
        assert_eq!(check_target_folder("x", "./").as_deref(), Some(""));
        assert_eq!(
            check_target_folder("x", "games/NES/").as_deref(),
            Some("games/NES")
        );
        for bad in [
            r#""linux/""#,
            r#""linux/gamecontrollerdb""#,
            r#""./linux""#,
            r#""/media/fat/linux""#,
            r#""games/../linux""#,
            r#""/""#,
            r#""..""#,
            "5",
        ] {
            assert!(
                check_zip_description(&mut zip(bad), "x", "z").is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn path_rules() {
        assert!(validate_path("x", "games/NES/a.nes").is_ok());
        assert!(validate_path("x", "MiSTer").is_err());
        assert!(validate_path("distribution_mister", "MiSTer").is_ok());
        assert!(validate_path("distribution_mister", "linux/glow").is_ok());
        assert!(validate_path("x", "linux/glow").is_err());
        // the kernel modules database: its own folder only
        let modules = super::super::catalog::KERNEL_MODULES_SECTION;
        assert!(validate_path(modules, "linux_modules/6.18.38-MiSTer/0123/mc.ko").is_ok());
        assert!(validate_path(modules, "Linux_Modules/x/manifest.json.minisig").is_ok());
        assert!(validate_path(modules, "misterstation/sinden-driver").is_err());
        assert!(validate_path(modules, "Scripts/x.sh").is_err());
        assert!(validate_path(modules, "yc.txt").is_err());
        assert!(validate_path(modules, "linux/gamecontrollerdb/gamecontrollerdb.txt").is_err());
        assert!(validate_path(modules, "linux_modules").is_ok());
        assert!(validate_path(modules, "linux_modules_x/a").is_err());
        assert!(validate_path("x", "misterstation/sinden-driver").is_ok());
        assert!(validate_path("x", "linux/gamecontrollerdb/gamecontrollerdb.txt").is_ok());
        assert!(validate_path("x", "MiSTer.ini").is_err());
        assert!(validate_path("x", "a/../b").is_err());
        assert!(validate_path("x", "/abs").is_err());
        assert!(validate_path("x", ".hidden").is_err());
        assert!(validate_path("x", "downloader_x.ini").is_err());
        assert!(validate_path("x", "screenshots/a.png").is_err());
        let saves = parse(br#"{"hash": "h", "size": 1}"#).unwrap();
        assert!(check_file_no_url("saves/a.sav", &saves, "x").is_err());
        let saves_ok = parse(br#"{"hash": "h", "size": 1, "overwrite": false}"#).unwrap();
        assert!(check_file_no_url("saves/a.sav", &saves_ok, "x").is_ok());
    }

    #[test]
    fn tmp_and_backup_are_bare_file_names() {
        let entry = |extra: &str| {
            parse(format!(r#"{{"hash": "h", "size": 1{extra}}}"#).as_bytes()).unwrap()
        };
        let ok = entry(r#", "tmp": "MiSTer.new", "backup": ".MiSTer.old""#);
        assert!(check_file_no_url("MiSTer", &ok, "distribution_mister").is_ok());
        let ok = entry(r#", "tmp": "x.sh.new", "backup": ".x.sh.old""#);
        assert!(check_file_no_url("Scripts/x.sh", &ok, "x").is_ok());
        // a top-level entry of another database naming protected files
        // next to it (SEC-1)
        for bad in [
            r#", "backup": "MiSTer""#,
            r#", "tmp": "MiSTer""#,
            r#", "backup": "menu.rbf""#,
            r#", "backup": "MiSTer.ini""#,
            r#", "tmp": "downloader.ini""#,
            r#", "backup": "evil.bin""#,
            r#", "backup": "evil.binx""#,
            r#", "backup": "evil.bin.""#,
        ] {
            assert!(
                check_file_no_url("evil.bin", &entry(bad), "x").is_err(),
                "{bad}"
            );
        }
        // names made from the entry's but refused to the database
        for (path, bad) in [
            ("MiSTer_alt_1", r#", "backup": "MiSTer_alt_1.ini""#),
            ("menu", r#", "backup": "menu.rbf""#),
            ("downloader_x", r#", "tmp": "downloader_x.ini""#),
            ("evil", r#", "backup": ".evil.old""#),
            ("Scripts/update", r#", "backup": "update.sh""#),
            ("MiSTer", r#", "tmp": "MiSTer.new""#),
        ] {
            assert!(check_file_no_url(path, &entry(bad), "x").is_err(), "{bad}");
        }
        // Distribution's exception is for `MiSTer.new` and `.MiSTer.old`
        let ini = entry(r#", "backup": "MiSTer.ini""#);
        assert!(check_file_no_url("MiSTer", &ini, "distribution_mister").is_err());
        for bad in [
            r#", "tmp": "linux/zImage_dtb""#,
            r#", "backup": "linux/user-startup.sh""#,
            r#", "tmp": "../../etc/shadow""#,
            r#", "backup": "..""#,
            r#", "tmp": """#,
            r#", "tmp": 1"#,
            r#", "backup": "a\\b""#,
        ] {
            assert!(
                check_file_no_url("Scripts/x.sh", &entry(bad), "x").is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn url_rules() {
        assert!(is_url_valid("https://raw.githubusercontent.com/a/b"));
        assert!(is_url_valid("http://example.org:8080/x"));
        assert!(!is_url_valid("ftp://example.org/x"));
        assert!(!is_url_valid("https://localhost/x"));
        assert!(!is_url_valid("http://127.0.0.1/x"));
        assert!(!is_url_valid("http://192.168.1.2/x"));
        assert!(!is_url_valid("http://[::1]/x"));
        assert!(!is_url_valid("https:///x"));
        assert!(!is_url_valid("https://a.org/x\n"));
        assert!(is_url_valid("http://8.8.8.8/x"));
        assert!(!is_url_valid("http://[::ffff:192.168.1.2]/x"));
        assert!(!is_url_valid("http://[::ffff:127.0.0.1]/x"));
        assert!(is_url_valid("http://[::ffff:8.8.8.8]/x"));
        assert!(is_url_valid("http://[2001:4860::8888]/x"));
        assert!(!is_url_valid("http://[fd00::1]/x"));
    }

    #[test]
    fn urls_are_quoted_like_python() {
        assert_eq!(
            calculate_url("https://h/b/", "_Arcade/A b&c (é).mra").as_deref(),
            Some("https://h/b/_Arcade/A%20b%26c%20%28%C3%A9%29.mra")
        );
        assert_eq!(calculate_url(" ", "a"), None);
    }
}
