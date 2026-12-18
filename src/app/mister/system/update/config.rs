//! Downloader's configuration: `downloader.ini` and its drop-in files.
//!
//! Format and semantics from Downloader's README ("Options"),
//! `docs/download-filters.md`, `docs/custom-databases.md` and
//! `docs/drop-in-databases.md`, and from its behavior on the files users
//! have (it reads them with Python's `configparser`):
//!
//! * `[MiSTer]` (any case) holds the global options; every other section
//!   is a database, its id the lowercased section name, with `db_url`,
//!   an optional `description` and an optional `filter`.
//! * Keys are case-insensitive, `key = value` or `key: value`; values are
//!   stripped of surrounding spaces and quotes (`'...'`, `"..."`); lines
//!   starting with `;` or `#` are comments, and so is the rest of a line
//!   after ` ;` or ` #`. An indented line continues the previous value.
//! * A `[DEFAULT]` section gives every section its values; with no
//!   database section at all, the default database is
//!   `[distribution_mister]` with `DEFAULT`'s `db_url` or Distribution's.
//! * A repeated section header is skipped with everything below it until
//!   the next header (only the first one counts); a repeated key in one
//!   section, or a line that is not a header, comment or `key = value`, is
//!   an error (`configparser` refuses the file).
//! * Drop-ins: `downloader/*.ini` then `downloader_*.ini` next to the main
//!   file, each group sorted, hidden files skipped; they hold database
//!   sections only (`[MiSTer]` or `[distribution_mister]` is an error); a
//!   database already defined earlier is skipped.
//!
//! Nothing here writes the files: OPTIONAL DATABASES adds and removes
//! database sections through `ini_edit.rs`, which edits the text in place
//! and checks the result with [`read_text`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Distribution_MiSTer's database (Downloader's pre-selected one).
pub const DISTRIBUTION_MISTER_DB_ID: &str = "distribution_mister";
pub const DISTRIBUTION_MISTER_DB_URL: &str =
    "https://raw.githubusercontent.com/MiSTer-devel/Distribution_MiSTer/main/db.json.zip";

/// `storage_priority`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoragePriority {
    PreferSd,
    PreferExternal,
    Off,
    /// A `/media/...` path: Downloader accepts it in the INI but its target
    /// path calculation then fails ("not valid"), so pext files fail.
    Path(String),
}

/// `allow_delete`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllowDelete {
    None = 0,
    All = 1,
    OldRbf = 2,
}

/// `allow_reboot`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllowReboot {
    Never = 0,
    Always = 1,
    OnlyAfterLinuxUpdate = 2,
}

/// `file_checking`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileChecking {
    Fastest = 0,
    Balanced = 1,
    Exhaustive = 2,
    VerifyIntegrity = 3,
}

/// One database section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbSection {
    /// The lowercased section name.
    pub id: String,
    pub db_url: String,
    pub description: Option<String>,
    /// The section's own `filter` (lowercased, stripped).
    pub filter: Option<String>,
    /// The file that defined it.
    pub source: PathBuf,
}

/// The configuration Downloader would run with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub base_path: String,
    pub base_system_path: String,
    pub storage_priority: StoragePriority,
    pub allow_delete: AllowDelete,
    pub allow_reboot: AllowReboot,
    pub update_linux: bool,
    pub file_checking: FileChecking,
    pub verbose: bool,
    pub downloader_timeout: i64,
    pub downloader_retries: i64,
    /// The global filter (lowercased, stripped).
    pub filter: String,
    pub minimum_system_free_space_mb: i64,
    pub minimum_external_free_space_mb: i64,
    pub http_proxy: String,
    /// The `[MiSTer]` keys present in the file (Downloader's
    /// `user_defined_options`).
    pub user_defined_options: Vec<String>,
    /// Databases in definition order (main file, then drop-ins).
    pub databases: Vec<DbSection>,
    /// `zip_file_count_threshold` / `zip_accumulated_mb_threshold`
    /// (not settable from the INI).
    pub zip_file_count_threshold: usize,
    pub zip_accumulated_mb_threshold: u64,
    /// The INI that was read.
    pub config_path: PathBuf,
    /// Warnings worth showing (ignored duplicates...).
    pub warnings: Vec<String>,
}

impl Config {
    /// Downloader's defaults, with `base` as `/media/fat`.
    pub fn defaults(base: &str, config_path: PathBuf) -> Self {
        Self {
            base_path: base.to_owned(),
            base_system_path: base.to_owned(),
            storage_priority: StoragePriority::PreferSd,
            allow_delete: AllowDelete::All,
            allow_reboot: AllowReboot::Always,
            update_linux: true,
            file_checking: FileChecking::Balanced,
            verbose: false,
            downloader_timeout: 180,
            downloader_retries: 3,
            filter: String::new(),
            minimum_system_free_space_mb: 512,
            minimum_external_free_space_mb: 128,
            http_proxy: String::new(),
            user_defined_options: Vec::new(),
            databases: Vec::new(),
            zip_file_count_threshold: 60,
            zip_accumulated_mb_threshold: 100,
            config_path,
            warnings: Vec::new(),
        }
    }

    /// The databases, the default one (`distribution_mister`) first, the
    /// others in definition order.
    pub fn sorted_databases(&self) -> Vec<&DbSection> {
        let mut out: Vec<&DbSection> = Vec::with_capacity(self.databases.len());
        out.extend(
            self.databases
                .iter()
                .filter(|d| d.id == DISTRIBUTION_MISTER_DB_ID),
        );
        out.extend(
            self.databases
                .iter()
                .filter(|d| d.id != DISTRIBUTION_MISTER_DB_ID),
        );
        out
    }

    pub fn database(&self, id: &str) -> Option<&DbSection> {
        self.databases.iter().find(|d| d.id == id)
    }

    /// The INI's stem (`downloader`), which names Downloader's
    /// `<stem>.last_successful_run` and `<stem>.log`.
    pub fn config_stem(&self) -> String {
        self.config_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "downloader".to_owned())
    }
}

/// A configuration error: Downloader would refuse to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

fn err<T>(msg: impl Into<String>) -> Result<T, ConfigError> {
    Err(ConfigError(msg.into()))
}

/// A parsed INI file: sections in order, keys lowercased, plus the
/// `DEFAULT` values.
#[derive(Debug, Default)]
struct IniFile {
    defaults: Vec<(String, String)>,
    sections: Vec<(String, Vec<(String, String)>)>,
    /// `(section, line, first line)` of skipped repeated headers.
    repeated: Vec<(String, usize, usize)>,
    /// Every header line (`DEFAULT` and repeated ones too): its index
    /// (from 0, the lines of `str::lines`) and its section name as written.
    headers: Vec<(usize, String)>,
}

impl IniFile {
    /// The value of `key` in `section`, falling back to `DEFAULT`.
    fn get<'a>(&'a self, section: &'a [(String, String)], key: &str) -> Option<&'a str> {
        section
            .iter()
            .chain(self.defaults.iter())
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// `configparser` with `inline_comment_prefixes=(';', '#')`.
fn parse_ini(text: &str, file: &Path) -> Result<IniFile, ConfigError> {
    let mut ini = IniFile::default();
    let mut first_lines: HashMap<String, usize> = HashMap::new();
    // where the values of the current section go
    enum Cur {
        None,
        Default,
        Section(usize),
        Skipping,
    }
    let mut cur = Cur::None;
    // the key whose value an indented line continues, and its indent
    let mut cont: Option<(String, usize)> = None;
    for (n, raw) in text.lines().enumerate() {
        let lineno = n + 1;
        let stripped = raw.trim();
        let indent = raw.len() - raw.trim_start().len();
        if stripped.is_empty() || stripped.starts_with(';') || stripped.starts_with('#') {
            continue;
        }
        let value = strip_inline_comment(raw);
        let value_trim = value.trim();
        // continuation of a multi-line value
        if let Some((key, key_indent)) = &cont
            && indent > *key_indent
            && !matches!(cur, Cur::None)
        {
            let key = key.clone();
            if !value_trim.is_empty() {
                let target = match cur {
                    Cur::Default => Some(&mut ini.defaults),
                    Cur::Section(i) => Some(&mut ini.sections[i].1),
                    _ => None,
                };
                if let Some(entries) = target
                    && let Some(e) = entries.iter_mut().find(|(k, _)| *k == key)
                {
                    e.1.push('\n');
                    e.1.push_str(value_trim);
                }
            }
            continue;
        }
        if stripped.starts_with('[')
            && let Some(close) = stripped.rfind(']')
            && close > 1
        {
            let header = &stripped[1..close];
            cont = None;
            ini.headers.push((n, header.to_owned()));
            if header == "DEFAULT" {
                cur = Cur::Default;
                continue;
            }
            if let Some(&first) = first_lines.get(header) {
                ini.repeated.push((header.to_owned(), lineno, first));
                cur = Cur::Skipping;
                continue;
            }
            first_lines.insert(header.to_owned(), lineno);
            ini.sections.push((header.to_owned(), Vec::new()));
            cur = Cur::Section(ini.sections.len() - 1);
            continue;
        }
        if matches!(cur, Cur::Skipping) {
            continue;
        }
        let Some(pos) = value.find(['=', ':']) else {
            return err(format!(
                "Could not read ini file {}: line {lineno} is not 'key = value'",
                file.display()
            ));
        };
        let key = value[..pos].trim().to_lowercase();
        let val = value[pos + 1..].trim().to_owned();
        let entries = match cur {
            Cur::None => {
                return err(format!(
                    "Could not read ini file {}: line {lineno} is before any section header",
                    file.display()
                ));
            }
            Cur::Default => &mut ini.defaults,
            Cur::Section(i) => &mut ini.sections[i].1,
            Cur::Skipping => unreachable!(),
        };
        if entries.iter().any(|(k, _)| *k == key) {
            return err(format!(
                "Could not read ini file {}: option '{key}' repeated at line {lineno}",
                file.display()
            ));
        }
        entries.push((key.clone(), val));
        cont = Some((key, indent));
    }
    Ok(ini)
}

/// Drops an inline comment: `;` or `#` preceded by whitespace.
fn strip_inline_comment(line: &str) -> &str {
    let b = line.as_bytes();
    for i in 1..b.len() {
        if (b[i] == b';' || b[i] == b'#') && b[i - 1].is_ascii_whitespace() {
            return &line[..i];
        }
    }
    line
}

/// Downloader's `IniParser.get_string`: `str.strip('"\' ')`.
fn clean(v: &str) -> String {
    v.trim_matches(|c| c == '"' || c == '\'' || c == ' ')
        .to_owned()
}

/// Python's `strtobool`.
fn to_bool(key: &str, v: &str) -> Result<bool, ConfigError> {
    match v.to_lowercase().as_str() {
        "y" | "yes" | "t" | "true" | "on" | "1" => Ok(true),
        "n" | "no" | "f" | "false" | "off" | "0" => Ok(false),
        _ => err(format!("Invalid truth value for '{key}': {v}")),
    }
}

/// Python's `int(str)`: optional sign, digits with single `_` separators.
fn py_int(v: &str) -> Option<i64> {
    let s = v.trim();
    let (neg, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    if digits.is_empty()
        || digits.starts_with('_')
        || digits.ends_with('_')
        || digits.contains("__")
        || !digits.bytes().all(|c| c.is_ascii_digit() || c == b'_')
    {
        return None;
    }
    let n: i64 = digits.replace('_', "").parse().ok()?;
    Some(if neg { -n } else { n })
}

/// `get_int`: the default when the value is not a number.
fn get_int(v: Option<&str>, default: i64) -> i64 {
    v.map(clean).and_then(|s| py_int(&s)).unwrap_or(default)
}

/// `_valid_base_path`: `/media/<something>`, trailing `/` removed.
fn valid_base_path(path: &str, key: &str) -> Result<String, ConfigError> {
    let invalid = || {
        err(format!(
            "Invalid path '{path}', {key} paths should start with '/media/*/'"
        ))
    };
    if path.is_empty() || path.starts_with('.') || path.starts_with('\\') {
        return invalid();
    }
    let lower = path.to_lowercase();
    let parts: Vec<&str> = lower.split('/').collect();
    if parts.contains(&"..") || parts.len() < 3 || !parts[0].is_empty() || parts[1] != "media" {
        return invalid();
    }
    let mut p = path.to_owned();
    if p.len() > 1 && p.ends_with('/') {
        p.pop();
    }
    Ok(p)
}

/// The section headers of an INI text, as `configparser` finds them (an
/// indented `[x]` continuing a value is not one): `(line index from 0,
/// section name as written)`, `DEFAULT` and repeated headers included.
///
/// # Errors
///
/// `configparser` would refuse the text.
pub fn section_headers(text: &str, file: &Path) -> Result<Vec<(usize, String)>, ConfigError> {
    parse_ini(text, file).map(|ini| ini.headers)
}

/// Reads `ini_path` (and its drop-ins) as Downloader does. `base` is
/// `/media/fat` (Downloader's `base_path` default); a missing main file
/// gives the defaults with Distribution's database.
///
/// # Errors
///
/// What makes Downloader refuse the files.
pub fn read(ini_path: &Path, base: &str) -> Result<Config, ConfigError> {
    let text = match std::fs::read(ini_path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    };
    read_text(ini_path, &text, base)
}

/// [`read`] with `text` as the content of `ini_path` (its drop-ins are
/// read from the disk): what Downloader would run with once `text` is
/// written there.
///
/// # Errors
///
/// What makes Downloader refuse `text` or a drop-in file.
pub fn read_text(ini_path: &Path, text: &str, base: &str) -> Result<Config, ConfigError> {
    read_text_with(ini_path, text, base, None)
}

/// A drop-in file's text in place of the one on the disk (`None`: the
/// file is gone), for [`read_text_with`].
pub type DropInText<'a> = (&'a Path, Option<&'a str>);

/// [`read_text`] with `drop_in`'s text in place of that file's (created
/// or removed): what Downloader would run with once both are written.
///
/// # Errors
///
/// What makes Downloader refuse `text` or a drop-in file.
pub fn read_text_with(
    ini_path: &Path,
    text: &str,
    base: &str,
    drop_in: Option<DropInText<'_>>,
) -> Result<Config, ConfigError> {
    let mut config = Config::defaults(base, ini_path.to_path_buf());
    let ini = parse_ini(text, ini_path)?;

    for (header, _, _) in &ini.repeated {
        if header.eq_ignore_ascii_case("mister") {
            return err(format!(
                "Duplicated [MiSTer] section in ini file '{}'. Global settings must be defined only once.",
                ini_path.display()
            ));
        }
    }
    for (header, line, first) in &ini.repeated {
        config.warnings.push(format!(
            "WARNING: ini file '{}' defines section '{header}' again at line {line} (first defined at line {first}), only the first one is used.",
            ini_path.display()
        ));
    }

    for (header, entries) in &ini.sections {
        let id = header.to_lowercase();
        if id == "mister" {
            apply_mister_section(&mut config, &ini, entries)?;
            continue;
        }
        if config.database(&id).is_some() {
            return err(format!("Can't import db for section '{id}' twice"));
        }
        let section = parse_db_section(&ini, entries, &id, ini_path)?;
        config.databases.push(section);
    }
    let base_has_databases = !config.databases.is_empty();

    read_drop_ins(&mut config, ini_path, drop_in)?;

    if !base_has_databases && config.database(DISTRIBUTION_MISTER_DB_ID).is_none() {
        let db_url = ini
            .defaults
            .iter()
            .find(|(k, _)| k == "db_url")
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| DISTRIBUTION_MISTER_DB_URL.to_owned());
        let description = ini
            .defaults
            .iter()
            .find(|(k, _)| k == "description")
            .map(|(_, v)| v.trim().to_owned())
            .filter(|d| !d.is_empty());
        // Downloader takes DEFAULT's db_url as written (no quote
        // stripping) for this implicit section.
        config.databases.push(DbSection {
            id: DISTRIBUTION_MISTER_DB_ID.to_owned(),
            db_url,
            description,
            filter: None,
            source: ini_path.to_path_buf(),
        });
    }
    Ok(config)
}

/// The databases of the drop-in files of `ini_path` added to `config`
/// (`drop_in`'s text in place of that file's, see [`read_text_with`]).
fn read_drop_ins(
    config: &mut Config,
    ini_path: &Path,
    drop_in: Option<DropInText<'_>>,
) -> Result<(), ConfigError> {
    let mut files = drop_in_files(ini_path);
    if let Some((path, given)) = drop_in {
        files.retain(|f| f != path);
        if given.is_some() {
            files.push(path.to_path_buf());
            sort_drop_ins(ini_path, &mut files);
        }
    }
    let given = drop_in.and_then(|(path, text)| text.map(|t| (path, t)));
    for drop_in in files {
        let text = match given {
            Some((path, t)) if path == drop_in => t.to_owned(),
            _ => std::fs::read(&drop_in)
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default(),
        };
        let dini = parse_ini(&text, &drop_in)?;
        if dini.sections.is_empty() {
            config.warnings.push(format!(
                "WARNING: Drop-in file {} contains no sections, skipping.",
                drop_in.display()
            ));
            continue;
        }
        for (header, entries) in &dini.sections {
            let id = header.to_lowercase();
            if id == "mister" {
                return err(format!(
                    "Drop-in file '{}' contains a [MiSTer] section. Global settings are only allowed in the base downloader.ini.",
                    drop_in.display()
                ));
            }
            if id == DISTRIBUTION_MISTER_DB_ID {
                return err(format!(
                    "Drop-in file '{}' contains a [{DISTRIBUTION_MISTER_DB_ID}] section. The main distribution database is only allowed in the base downloader.ini.",
                    drop_in.display()
                ));
            }
            if let Some(existing) = config.database(&id) {
                let msg = format!(
                    "WARNING: Drop-in file '{}' defines database '{header}' which is already defined in '{}', skipping.",
                    drop_in.display(),
                    existing.source.display()
                );
                config.warnings.push(msg);
                continue;
            }
            let section = parse_db_section(&dini, entries, &id, &drop_in)?;
            config.databases.push(section);
        }
        for (header, line, first) in &dini.repeated {
            config.warnings.push(format!(
                "WARNING: ini file '{}' defines section '{header}' again at line {line} (first defined at line {first}), only the first one is used.",
                drop_in.display()
            ));
        }
    }
    Ok(())
}

fn apply_mister_section(
    config: &mut Config,
    ini: &IniFile,
    entries: &[(String, String)],
) -> Result<(), ConfigError> {
    let get = |k: &str| ini.get(entries, k);
    if let Some(v) = get("base_path") {
        config.base_path = valid_base_path(&clean(v), "base_path")?;
    }
    if let Some(v) = get("base_system_path") {
        config.base_system_path = valid_base_path(&clean(v), "base_system_path")?;
    }
    if let Some(v) = get("storage_priority") {
        let v = clean(v);
        config.storage_priority = match v.to_lowercase().as_str() {
            "off" | "false" | "no" | "base_path" | "0" | "f" | "n" => StoragePriority::Off,
            "prefer_sd" => StoragePriority::PreferSd,
            "prefer_external" => StoragePriority::PreferExternal,
            _ => StoragePriority::Path(valid_base_path(&v, "storage_priority")?),
        };
    }
    if let Some(v) = get("allow_delete") {
        config.allow_delete = match get_int(Some(v), config.allow_delete as i64) {
            0 => AllowDelete::None,
            1 => AllowDelete::All,
            2 => AllowDelete::OldRbf,
            n => return err(format!("{n} is not a valid AllowDelete")),
        };
    }
    if let Some(v) = get("allow_reboot") {
        config.allow_reboot = match get_int(Some(v), config.allow_reboot as i64) {
            0 => AllowReboot::Never,
            1 => AllowReboot::Always,
            2 => AllowReboot::OnlyAfterLinuxUpdate,
            n => return err(format!("{n} is not a valid AllowReboot")),
        };
    }
    if let Some(v) = get("file_checking").map(clean).filter(|v| !v.is_empty()) {
        config.file_checking = match v.to_lowercase().as_str() {
            "fastest" => FileChecking::Fastest,
            "balanced" => FileChecking::Balanced,
            "exhaustive" => FileChecking::Exhaustive,
            "verify_integrity" => FileChecking::VerifyIntegrity,
            _ => {
                config.warnings.push(format!(
                    "WARNING: file_checking value \"{v}\" is not recognized. Defaulting to \"balanced\"."
                ));
                FileChecking::Balanced
            }
        };
    }
    if let Some(v) = get("verbose") {
        config.verbose = to_bool("verbose", &clean(v))?;
    }
    if let Some(v) = get("bench") {
        to_bool("bench", &clean(v))?;
    }
    if let Some(v) = get("update_linux") {
        config.update_linux = to_bool("update_linux", &clean(v))?;
    }
    config.downloader_timeout = get_int(get("downloader_timeout"), config.downloader_timeout);
    config.downloader_retries = get_int(get("downloader_retries"), config.downloader_retries);
    if let Some(v) = get("filter") {
        config.filter = clean(v).trim().to_lowercase();
    }
    config.minimum_system_free_space_mb = get_int(
        get("minimum_system_free_space_mb"),
        config.minimum_system_free_space_mb,
    );
    config.minimum_external_free_space_mb = get_int(
        get("minimum_external_free_space_mb"),
        config.minimum_external_free_space_mb,
    );
    config.http_proxy = get("http_proxy")
        .map(|v| clean(v).trim().to_owned())
        .unwrap_or_default();
    const MISTER_KEYS: [&str; 17] = [
        "base_path",
        "base_system_path",
        "storage_priority",
        "allow_delete",
        "allow_reboot",
        "file_checking",
        "verbose",
        "bench",
        "update_linux",
        "downloader_threads_limit",
        "downloader_timeout",
        "downloader_retries",
        "filter",
        "minimum_system_free_space_mb",
        "minimum_external_free_space_mb",
        "user_defined_options",
        "http_proxy",
    ];
    config.user_defined_options = MISTER_KEYS
        .iter()
        .filter(|k| get(k).is_some())
        .map(|k| (*k).to_owned())
        .collect();
    Ok(())
}

fn parse_db_section(
    ini: &IniFile,
    entries: &[(String, String)],
    id: &str,
    source: &Path,
) -> Result<DbSection, ConfigError> {
    let get = |k: &str| ini.get(entries, k);
    let db_url = match get("db_url") {
        Some(v) => clean(v),
        None if id == DISTRIBUTION_MISTER_DB_ID => DISTRIBUTION_MISTER_DB_URL.to_owned(),
        None => {
            return err(format!(
                "Can't import db for section '{id}' without an url field"
            ));
        }
    };
    let description = get("description")
        .map(clean)
        .map(|d| d.trim().to_owned())
        .filter(|d| !d.is_empty());
    let filter = get("filter").map(|f| clean(f).trim().to_lowercase());
    Ok(DbSection {
        id: id.to_owned(),
        db_url,
        description,
        filter,
        source: source.to_path_buf(),
    })
}

/// Sorts `files` as [`drop_in_files`] lists them: `downloader/*.ini`
/// first, then the files next to `ini_path`, each group by name.
fn sort_drop_ins(ini_path: &Path, files: &mut [PathBuf]) {
    let dir = ini_path.parent().unwrap_or(Path::new("."));
    files.sort_by(|a, b| {
        (a.parent() == Some(dir), a.as_path()).cmp(&(b.parent() == Some(dir), b.as_path()))
    });
}

/// `downloader/*.ini` then `downloader_*.ini` next to `ini_path`, each
/// group sorted, hidden files skipped.
#[must_use]
pub fn drop_in_files(ini_path: &Path) -> Vec<PathBuf> {
    let dir = ini_path.parent().unwrap_or(Path::new("."));
    let list = |d: &Path, pred: &dyn Fn(&str) -> bool| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().map(|t| !t.is_dir()).unwrap_or(false))
            .filter(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                !name.starts_with('.') && name.ends_with(".ini") && pred(&name)
            })
            .map(|e| e.path())
            .collect();
        v.sort();
        v
    };
    let mut out = list(&dir.join("downloader"), &|_| true);
    out.extend(list(dir, &|n| n.starts_with("downloader_")));
    out.dedup();
    out
}

/// Downloader's `build_db_config` filter: the database's default filter
/// when the user set none globally (or when it inherits `[mister]`), the
/// section's own filter over both, `[mister]` replaced by the global
/// filter. `None` when no filter applies.
pub fn effective_filter(config: &Config, section: &DbSection, db_default: Option<&str>) -> String {
    let mut filter = config.filter.clone();
    if let Some(d) = db_default
        && (!config.user_defined_options.iter().any(|k| k == "filter") || d.contains("[mister]"))
    {
        filter = d.to_owned();
    }
    if let Some(f) = &section.filter {
        filter = f.clone();
    }
    filter = filter.to_lowercase();
    if filter.contains("[mister]") {
        filter = filter
            .replace("[mister]", &config.filter.to_lowercase())
            .trim()
            .to_owned();
    }
    filter
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn missing_file_gives_distribution_and_defaults() {
        let t = tempfile::tempdir().unwrap();
        let c = read(&t.path().join("downloader.ini"), "/media/fat").unwrap();
        assert_eq!(c.databases.len(), 1);
        assert_eq!(c.databases[0].id, DISTRIBUTION_MISTER_DB_ID);
        assert_eq!(c.databases[0].db_url, DISTRIBUTION_MISTER_DB_URL);
        assert_eq!(c.storage_priority, StoragePriority::PreferSd);
        assert_eq!(c.file_checking, FileChecking::Balanced);
        assert_eq!(c.allow_reboot, AllowReboot::Always);
        assert!(c.update_linux);
        assert_eq!(c.config_stem(), "downloader");
    }

    #[test]
    fn reads_mister_section_and_databases() {
        let t = tempfile::tempdir().unwrap();
        let ini = write(
            t.path(),
            "downloader.ini",
            "; comment\n[MiSTer]\nverbose = true\nfilter = Arcade !Cheats ; inline\nstorage_priority = 'off'\nallow_delete: 2\nupdate_linux = false\nfile_checking = fastest\ndownloader_retries = abc\n\n[distribution_mister]\ndb_url = 'https://example.org/db.json.zip'\nfilter = [mister] console\n\n[JTcores]\ndb_url = \"https://example.org/jt.json.zip\"\ndescription = 'JT'\n",
        );
        let c = read(&ini, "/media/fat").unwrap();
        assert!(c.verbose);
        assert_eq!(c.filter, "arcade !cheats");
        assert_eq!(c.storage_priority, StoragePriority::Off);
        assert_eq!(c.allow_delete, AllowDelete::OldRbf);
        assert!(!c.update_linux);
        assert_eq!(c.file_checking, FileChecking::Fastest);
        assert_eq!(c.downloader_retries, 3);
        assert!(c.user_defined_options.contains(&"filter".to_owned()));
        assert_eq!(c.databases.len(), 2);
        assert_eq!(c.databases[1].id, "jtcores");
        assert_eq!(c.databases[1].description.as_deref(), Some("JT"));
        assert_eq!(
            effective_filter(&c, &c.databases[0], None),
            "arcade !cheats console"
        );
        assert_eq!(
            effective_filter(&c, &c.databases[1], Some("jtbeta")),
            "arcade !cheats"
        );
        assert_eq!(c.sorted_databases()[0].id, DISTRIBUTION_MISTER_DB_ID);
    }

    #[test]
    fn database_default_filter_applies_without_a_user_filter() {
        let t = tempfile::tempdir().unwrap();
        let ini = write(
            t.path(),
            "downloader.ini",
            "[db]\ndb_url = https://x/db.json\n",
        );
        let c = read(&ini, "/media/fat").unwrap();
        assert_eq!(
            effective_filter(&c, &c.databases[0], Some("arcade")),
            "arcade"
        );
        assert_eq!(effective_filter(&c, &c.databases[0], None), "");
        // no distribution added when the base file has databases
        assert_eq!(c.databases.len(), 1);
    }

    #[test]
    fn drop_ins_and_duplicates() {
        let t = tempfile::tempdir().unwrap();
        let ini = write(t.path(), "downloader.ini", "[MiSTer]\nverbose=false\n");
        write(
            t.path(),
            "downloader_b.ini",
            "[b_db]\ndb_url = https://x/b.json\n",
        );
        write(
            t.path(),
            "downloader/a.ini",
            "[a_db]\ndb_url = https://x/a.json\n[b_db]\ndb_url = https://x/other.json\n",
        );
        write(
            t.path(),
            "downloader/.hidden.ini",
            "[h]\ndb_url = https://x/h.json\n",
        );
        let c = read(&ini, "/media/fat").unwrap();
        let ids: Vec<&str> = c.databases.iter().map(|d| d.id.as_str()).collect();
        // distribution is added because the base file has no database
        assert_eq!(ids, ["a_db", "b_db", DISTRIBUTION_MISTER_DB_ID]);
        assert!(c.warnings.iter().any(|w| w.contains("already defined")));
        write(t.path(), "downloader_bad.ini", "[MiSTer]\nverbose=true\n");
        assert!(read(&ini, "/media/fat").is_err());
    }

    #[test]
    fn errors_like_configparser() {
        let t = tempfile::tempdir().unwrap();
        let bad = [
            "[MiSTer]\nverbose = maybe\n",
            "[MiSTer]\nnot a key value\n",
            "[a]\ndb_url=x\ndb_url=y\n",
            "[a]\n",
            "[MiSTer]\nbase_path = /tmp/x\n",
            "[MiSTer]\nallow_reboot = 7\n",
            "key = 1\n",
            "[MiSTer]\nverbose=1\n[MiSTer]\nverbose=0\n",
            "[a]\ndb_url=x\n[A]\ndb_url=y\n",
        ];
        for (i, text) in bad.iter().enumerate() {
            let ini = write(t.path(), &format!("d{i}.ini"), text);
            assert!(read(&ini, "/media/fat").is_err(), "{text}");
        }
    }

    #[test]
    fn repeated_db_section_keeps_the_first_and_defaults_inherit() {
        let t = tempfile::tempdir().unwrap();
        let ini = write(
            t.path(),
            "downloader.ini",
            "[DEFAULT]\nfilter = arcade\n[x]\ndb_url = https://a\n  continued\n[x]\ndb_url = https://b\n",
        );
        let c = read(&ini, "/media/fat").unwrap();
        assert_eq!(c.databases.len(), 1);
        assert_eq!(c.databases[0].db_url, "https://a\ncontinued");
        assert_eq!(c.databases[0].filter.as_deref(), Some("arcade"));
        assert_eq!(c.warnings.len(), 1);
    }

    #[test]
    fn section_headers_are_configparsers() {
        let text =
            "; c\n[MiSTer]\nfilter = a\n  [not a header]\n[DEFAULT]\n\n [x] ; c\ndb_url = u\n[x]\n";
        let h = section_headers(text, Path::new("d.ini")).unwrap();
        assert_eq!(
            h,
            [
                (1, "MiSTer".to_owned()),
                (4, "DEFAULT".to_owned()),
                (6, "x".to_owned()),
                (8, "x".to_owned())
            ]
        );
        assert!(section_headers("[a]\nk=1\nk=2\n", Path::new("d.ini")).is_err());
        // the text is what is read, not the file
        let t = tempfile::tempdir().unwrap();
        let ini = write(t.path(), "downloader.ini", "[a]\ndb_url = https://x/a\n");
        let c = read_text(&ini, "[b]\ndb_url = https://x/b\n", "/media/fat").unwrap();
        assert_eq!(c.databases[0].id, "b");
    }

    #[test]
    fn base_paths_are_validated() {
        assert_eq!(valid_base_path("/media/usb0/", "k").unwrap(), "/media/usb0");
        assert!(valid_base_path("/media", "k").is_err());
        assert!(valid_base_path("/media/../etc", "k").is_err());
        assert!(valid_base_path("./media/x", "k").is_err());
        assert_eq!(py_int("1_000"), Some(1000));
        assert_eq!(py_int("-12"), Some(-12));
        assert_eq!(py_int("1__0"), None);
        assert_eq!(py_int("0x10"), None);
    }
}
