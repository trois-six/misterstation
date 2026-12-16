//! `mister::mgl`: not an ES file (platform layer).
//!
//! MGL ("MiSTer Game Launcher") documents, written the way Main_MiSTer
//! parses them (`support/arcade/mra_loader.cpp`):
//!
//! * `xml_load` reads the text of `<rbf>` (`xml_scan_rbf`): a path
//!   relative to Main's root dir **without** date suffix and extension,
//!   e.g. `_Console/NES`. `get_rbf` lists that directory and keeps the
//!   greatest (`strcmp`) file whose name starts, case-insensitively, with
//!   the base name followed by `.` or `_` (`NES.rbf`, `NES_20240101.rbf`).
//! * `arcade_pre_parse` reads `<setname [same_dir="1"]>`: the core is
//!   renamed (config files, games folder) unless `same_dir="1"` keeps the
//!   original games folder.
//! * `scan_mgl` reads up to 6 `<file>` / `<reset>` items and 16 `<option>`s
//!   inside `<mistergamedescription>`. A `<file>` is only kept when it has
//!   all of `delay`, `type` (`f` or `s`, any case), `index` and `path`.
//! * the item path: `path[0] == '/'` is used as is, otherwise it is
//!   `HomeDir()/path`, `HomeDir()` being the core's games folder found by
//!   `findPrefixDir` (`menu.cpp`, `MENU_GENERIC_FILE_SELECTED`).
//!
//! * `<option name value [page] [default="1"]>` (`mgl_apply_options`, after
//!   the core's saved config is loaded): sets the OSD option whose label is
//!   `name` (on the page titled `page`) to the choice labelled `value`;
//!   labels compare case-insensitively, outer spaces ignored (`mgl_same`);
//!   each field is cut to 63 bytes (`char[64]`); `default="1"` only applies
//!   when the core has no saved config. Unknown or ambiguous options are
//!   reported in an OSD message once the core runs.
//!
//! The parser (sxmlc) decodes `&lt; &gt; &quot; &apos; &amp;` in attribute
//! values (`html2str`) but **not** in element text, so `<rbf>` and
//! `<setname>` are written raw and attribute values escaped.
//!
//! Per-game choices (Batocera's emulator / core / options, see
//! `app::custom_features`): the chosen core replaces `<rbf>`
//! ([`Mgl::set_core`], pinned with [`pinned_rbf_reference`] when Main's
//! prefix lookup would pick another core), the chosen options are merged
//! into the `<option>`s ([`Mgl::merge_options`]). `MiSTer.ini` is never
//! written for them.

use std::fmt::Write as _;
#[cfg(test)]
use std::path::Component;
use std::path::Path;

use super::{MisterError, Result};

/// Main keeps at most 6 MGL items (`mgl_struct.item[6 + 1]`).
pub const MAX_ITEMS: usize = 6;
/// Main keeps at most 16 options (`MGL_MAX_OPTIONS`).
pub const MAX_OPTIONS: usize = 16;
/// `mgl_item_struct.path` is `char[1024]`.
pub const MAX_PATH_LEN: usize = 1023;
/// `mgl_option_struct.name` / `page` / `value` are `char[64]`.
pub const MAX_OPTION_FIELD_LEN: usize = 63;

/// How a `<file>` is loaded: `type="f"` (file, `F` OSD entries: ROMs,
/// cartridges, tapes) or `type="s"` (mounted image, `S` entries: disks, CDs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadType {
    File,
    Mount,
}

impl LoadType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "f",
            Self::Mount => "s",
        }
    }

    /// Main accepts `f`/`s` in any case.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "f" | "F" => Some(Self::File),
            "s" | "S" => Some(Self::Mount),
            _ => None,
        }
    }
}

/// How the `path` attribute of a `<file>` is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PathStyle {
    /// The absolute path. Current Main uses `path[0] == '/'` verbatim
    /// (works for `/media/fat`, `/media/usbN`, cifs, network).
    #[default]
    Absolute,
    /// `../../../../..` + the absolute path, relative to the core's games
    /// folder, for old Main builds that only knew relative paths (what
    /// Zaparoo/mrext write). Needs the core's games folder to exist, since
    /// the kernel resolves `..` through it.
    HomeRelative,
}

/// One `<file>` item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileItem {
    /// Seconds to wait before loading (from the previous item / core start).
    pub delay: u32,
    pub load_type: LoadType,
    /// Index of the `F`/`S` slot in the core's OSD (`CONF_STR`).
    pub index: u32,
    /// Absolute path of the file.
    pub path: String,
}

/// One `<reset>` item (`hold` seconds of reset after `delay` seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResetItem {
    pub delay: u32,
    pub hold: u32,
}

/// One `<option>` (set an OSD option by its label).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MglOption {
    pub name: String,
    pub value: String,
    pub page: Option<String>,
    /// Only applied when the core has no saved config yet.
    pub default: bool,
}

/// An MGL item, in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    File(FileItem),
    Reset(ResetItem),
}

/// An MGL document.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mgl {
    /// `<rbf>`: core path relative to the root dir, no date, no extension.
    pub rbf: String,
    /// `<setname>`.
    pub setname: Option<String>,
    /// `same_dir="1"` on `<setname>`.
    pub setname_same_dir: bool,
    pub items: Vec<Item>,
    pub options: Vec<MglOption>,
    pub path_style: PathStyle,
}

impl Mgl {
    /// A document loading `rbf` only.
    #[cfg(test)]
    pub fn new(rbf: impl Into<String>) -> Self {
        Self {
            rbf: rbf.into(),
            ..Self::default()
        }
    }

    /// Serializes the document, byte-exact:
    ///
    /// ```text
    /// <mistergamedescription>
    /// \t<rbf>_Console/NES</rbf>
    /// \t<file delay="2" type="f" index="1" path="/media/fat/games/NES/A.nes"/>
    /// </mistergamedescription>
    /// ```
    pub fn to_xml(&self) -> Result<String> {
        check_text("rbf", &self.rbf)?;
        if self.rbf.is_empty() {
            return Err(MisterError::InvalidMgl("empty <rbf>".to_string()));
        }
        if self.items.len() > MAX_ITEMS {
            return Err(MisterError::InvalidMgl(format!(
                "{} items, Main reads at most {MAX_ITEMS}",
                self.items.len()
            )));
        }
        if self.options.len() > MAX_OPTIONS {
            return Err(MisterError::InvalidMgl(format!(
                "{} options, Main reads at most {MAX_OPTIONS}",
                self.options.len()
            )));
        }

        let mut out = String::with_capacity(256);
        out.push_str("<mistergamedescription>\n");
        let _ = writeln!(out, "\t<rbf>{}</rbf>", self.rbf);
        if let Some(set) = &self.setname {
            check_text("setname", set)?;
            let same = if self.setname_same_dir {
                " same_dir=\"1\""
            } else {
                ""
            };
            let _ = writeln!(out, "\t<setname{same}>{set}</setname>");
        }
        for item in &self.items {
            match item {
                Item::File(f) => {
                    let path = self.file_path(&f.path)?;
                    let _ = writeln!(
                        out,
                        "\t<file delay=\"{}\" type=\"{}\" index=\"{}\" path=\"{}\"/>",
                        f.delay,
                        f.load_type.as_str(),
                        f.index,
                        escape_attr(&path)
                    );
                }
                Item::Reset(r) => {
                    let _ = writeln!(out, "\t<reset delay=\"{}\" hold=\"{}\"/>", r.delay, r.hold);
                }
            }
        }
        for o in &self.options {
            if o.name.is_empty() || o.value.is_empty() {
                // Main drops options without name or value.
                continue;
            }
            let _ = write!(
                out,
                "\t<option name=\"{}\" value=\"{}\"",
                escape_attr(&o.name),
                escape_attr(&o.value)
            );
            if let Some(page) = &o.page {
                let _ = write!(out, " page=\"{}\"", escape_attr(page));
            }
            if o.default {
                out.push_str(" default=\"1\"");
            }
            out.push_str("/>\n");
        }
        out.push_str("</mistergamedescription>\n");
        Ok(out)
    }

    /// Uses `core` (a per-game or per-system core choice) instead of the
    /// spec's core: an `<rbf>` reference when it contains `/`
    /// (`_Console/NES_YC`), else a core name in the same folder as the
    /// current one (`NES_YC` with `_Console/NES` gives `_Console/NES_YC`).
    /// `""` and `auto` keep the current core.
    pub fn set_core(&mut self, core: &str) -> Result<()> {
        let core = core.trim();
        if core.is_empty() || core == "auto" {
            return Ok(());
        }
        let rbf = if core.contains('/') {
            core.trim_matches('/').to_owned()
        } else {
            match self.rbf.rfind('/') {
                Some(i) => format!("{}/{core}", &self.rbf[..i]),
                None => core.to_owned(),
            }
        };
        check_text("rbf", &rbf)?;
        if rbf.is_empty()
            || rbf
                .split('/')
                .any(|c| c.is_empty() || c == "." || c == "..")
        {
            return Err(MisterError::InvalidMgl(format!("invalid core \"{core}\"")));
        }
        self.rbf = rbf;
        Ok(())
    }

    /// Sets an option: replaces the one with the same name and page (as
    /// Main compares labels), else appends it. Returns `false`, leaving
    /// the document unchanged, when the option is empty, has a field Main
    /// would cut (more than [`MAX_OPTION_FIELD_LEN`] bytes) or would be
    /// the 17th.
    pub fn set_option(&mut self, option: MglOption) -> bool {
        let fields = [
            Some(&option.name),
            Some(&option.value),
            option.page.as_ref(),
        ];
        if option.name.trim().is_empty()
            || option.value.trim().is_empty()
            || fields
                .iter()
                .flatten()
                .any(|f| f.len() > MAX_OPTION_FIELD_LEN)
        {
            return false;
        }
        let page = option.page.as_deref().unwrap_or("");
        if let Some(o) = self.options.iter_mut().find(|o| {
            same_label(&o.name, &option.name) && same_label(o.page.as_deref().unwrap_or(""), page)
        }) {
            *o = option;
            return true;
        }
        if self.options.len() >= MAX_OPTIONS {
            return false;
        }
        self.options.push(option);
        true
    }

    /// [`Mgl::set_option`] for each option, in order; the ones dropped are
    /// logged.
    pub fn merge_options(&mut self, options: impl IntoIterator<Item = MglOption>) {
        for option in options {
            let (name, value) = (option.name.clone(), option.value.clone());
            if !self.set_option(option) {
                log::warn!(
                    "MGL option \"{name}\" = \"{value}\" dropped (empty, longer than \
                     {MAX_OPTION_FIELD_LEN} bytes, or more than {MAX_OPTIONS} options)"
                );
            }
        }
    }

    fn file_path(&self, path: &str) -> Result<String> {
        if !path.starts_with('/') {
            return Err(MisterError::InvalidMgl(format!(
                "file path \"{path}\" is not absolute"
            )));
        }
        let p = match self.path_style {
            PathStyle::Absolute => path.to_string(),
            PathStyle::HomeRelative => format!("../../../../..{path}"),
        };
        if p.len() > MAX_PATH_LEN {
            return Err(MisterError::InvalidMgl(format!(
                "path of {} bytes, Main keeps at most {MAX_PATH_LEN}",
                p.len()
            )));
        }
        Ok(p)
    }
}

/// Converts an rbf path (absolute, or relative to `root`) into the `<rbf>`
/// form: relative to `root`, date suffix and extension removed
/// (`/media/fat/_Console/NES_20240101.rbf` → `_Console/NES`).
#[cfg(test)]
pub fn rbf_reference(root: &Path, rbf: &Path) -> Option<String> {
    let rel = if rbf.is_absolute() {
        rbf.strip_prefix(root).ok()?
    } else {
        rbf
    };
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    let parent = rel.parent().unwrap_or(Path::new(""));
    let name = rel.file_name()?.to_str()?;
    let base = super::cores::rbf_base_name(name);
    let dir = parent.to_str()?;
    Some(if dir.is_empty() {
        base.to_string()
    } else {
        format!("{dir}/{base}")
    })
}

/// Main's `mgl_same`: equal, ignoring ASCII case and outer spaces.
pub fn same_label(a: &str, b: &str) -> bool {
    a.trim_matches(' ')
        .eq_ignore_ascii_case(b.trim_matches(' '))
}

/// The `<rbf>` reference that makes Main load the newest installed core
/// named exactly like `reference` (`dir/Name`, relative to `root`), or
/// `None` when no such core is installed.
///
/// Main's `get_rbf` takes the greatest file name starting with `Name`
/// followed by `.` or `_`: with `NES_20240101.rbf` and
/// `NES_YC_20240101.rbf` in one folder, `<rbf>_Console/NES</rbf>` loads
/// the YC core. The reference is then the chosen file's full stem
/// (`_Console/NES_20240101`), which only matches that file. One listing
/// of the core's folder.
pub fn pinned_rbf_reference(root: &Path, reference: &str) -> Option<String> {
    let dir = reference.rfind('/').map_or("", |i| &reference[..i]);
    let names: Vec<String> = std::fs::read_dir(root.join(dir))
        .ok()?
        .flatten()
        .filter(|e| !e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    pinned_reference_in(reference, &names)
}

/// [`pinned_rbf_reference`] on `names`, the file names of the reference's
/// folder (as listed, any order; names that are not `.rbf` files are
/// skipped).
pub fn pinned_reference_in<S: AsRef<str>>(reference: &str, names: &[S]) -> Option<String> {
    let (dir, base) = match reference.rfind('/') {
        Some(i) => (&reference[..i], &reference[i + 1..]),
        None => ("", reference),
    };
    let mut main_choice: Option<&str> = None;
    let mut wanted: Option<&str> = None;
    for name in names {
        let name = name.as_ref();
        let n = name.as_bytes();
        if n.len() <= 4 || !n[n.len() - 4..].eq_ignore_ascii_case(b".rbf") {
            continue;
        }
        let greater = |best: Option<&str>| best.is_none_or(|b| b < name);
        if n.len() > base.len()
            && n[..base.len()].eq_ignore_ascii_case(base.as_bytes())
            && matches!(n[base.len()], b'.' | b'_')
            && greater(main_choice)
        {
            main_choice = Some(name);
        }
        if super::cores::rbf_base_name(name).eq_ignore_ascii_case(base) && greater(wanted) {
            wanted = Some(name);
        }
    }
    let wanted = wanted?;
    if main_choice == Some(wanted) {
        return Some(reference.to_owned());
    }
    let stem = &wanted[..wanted.len() - 4];
    Some(if dir.is_empty() {
        stem.to_owned()
    } else {
        format!("{dir}/{stem}")
    })
}

fn check_text(what: &str, s: &str) -> Result<()> {
    // Element text is not unescaped by sxmlc: '<' would end it early.
    if s.contains(['<', '\n', '\r', '\0']) {
        return Err(MisterError::InvalidMgl(format!(
            "<{what}> \"{s}\" contains '<' or a line break"
        )));
    }
    Ok(())
}

/// Escapes an attribute value with the entities sxmlc's `html2str`
/// decodes.
pub fn escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nes(path: &str) -> Mgl {
        Mgl {
            items: vec![Item::File(FileItem {
                delay: 2,
                load_type: LoadType::File,
                index: 1,
                path: path.to_string(),
            })],
            ..Mgl::new("_Console/NES")
        }
    }

    #[test]
    fn minimal_file_mgl_is_byte_exact() {
        let xml = nes("/media/fat/games/NES/Super Mario Bros (World).nes")
            .to_xml()
            .unwrap();
        assert_eq!(
            xml,
            "<mistergamedescription>\n\
             \t<rbf>_Console/NES</rbf>\n\
             \t<file delay=\"2\" type=\"f\" index=\"1\" path=\"/media/fat/games/NES/Super Mario Bros (World).nes\"/>\n\
             </mistergamedescription>\n"
        );
    }

    #[test]
    fn setname_reset_and_options() {
        let mgl = Mgl {
            rbf: "_Console/Jaguar".into(),
            setname: Some("JaguarCD".into()),
            setname_same_dir: true,
            items: vec![
                Item::File(FileItem {
                    delay: 1,
                    load_type: LoadType::Mount,
                    index: 1,
                    path: "/media/usb0/games/Jaguar/Game.cdi".into(),
                }),
                Item::Reset(ResetItem { delay: 1, hold: 1 }),
            ],
            options: vec![
                MglOption {
                    name: "Region".into(),
                    value: "NTSC".into(),
                    page: Some("System".into()),
                    default: true,
                },
                MglOption {
                    name: "".into(),
                    value: "dropped".into(),
                    page: None,
                    default: false,
                },
            ],
            path_style: PathStyle::Absolute,
        };
        assert_eq!(
            mgl.to_xml().unwrap(),
            "<mistergamedescription>\n\
             \t<rbf>_Console/Jaguar</rbf>\n\
             \t<setname same_dir=\"1\">JaguarCD</setname>\n\
             \t<file delay=\"1\" type=\"s\" index=\"1\" path=\"/media/usb0/games/Jaguar/Game.cdi\"/>\n\
             \t<reset delay=\"1\" hold=\"1\"/>\n\
             \t<option name=\"Region\" value=\"NTSC\" page=\"System\" default=\"1\"/>\n\
             </mistergamedescription>\n"
        );
    }

    #[test]
    fn attribute_values_are_escaped_text_is_raw() {
        let mut mgl = nes("/media/fat/games/NES/Tom & Jerry \"Fun\" <1>.nes");
        mgl.setname = Some("A&B".into());
        let xml = mgl.to_xml().unwrap();
        assert!(xml.contains(
            "path=\"/media/fat/games/NES/Tom &amp; Jerry &quot;Fun&quot; &lt;1&gt;.nes\""
        ));
        assert!(xml.contains("<setname>A&B</setname>"));
    }

    #[test]
    fn home_relative_style() {
        let mut mgl = nes("/media/usb0/games/NES/A.nes");
        mgl.path_style = PathStyle::HomeRelative;
        assert!(
            mgl.to_xml()
                .unwrap()
                .contains("path=\"../../../../../media/usb0/games/NES/A.nes\"")
        );
    }

    #[test]
    fn invalid_documents() {
        assert!(nes("games/NES/A.nes").to_xml().is_err());
        assert!(Mgl::new("").to_xml().is_err());
        assert!(Mgl::new("_Console/<NES").to_xml().is_err());
        let long = format!("/{}", "a".repeat(1100));
        assert!(nes(&long).to_xml().is_err());
        let mut many = Mgl::new("_Console/NES");
        many.items = vec![Item::Reset(ResetItem { delay: 0, hold: 0 }); 7];
        assert!(many.to_xml().is_err());
    }

    fn option(name: &str, value: &str, page: Option<&str>) -> MglOption {
        MglOption {
            name: name.into(),
            value: value.into(),
            page: page.map(Into::into),
            default: false,
        }
    }

    #[test]
    fn core_choice_replaces_rbf() {
        let mut mgl = nes("/media/fat/games/NES/A.nes");
        mgl.set_core("").unwrap();
        mgl.set_core("auto").unwrap();
        assert_eq!(mgl.rbf, "_Console/NES");
        mgl.set_core("NES_YC").unwrap();
        assert_eq!(mgl.rbf, "_Console/NES_YC");
        mgl.set_core("_Other/Famicom/").unwrap();
        assert_eq!(mgl.rbf, "_Other/Famicom");
        assert!(
            mgl.to_xml()
                .unwrap()
                .contains("\t<rbf>_Other/Famicom</rbf>\n")
        );
        let mut top = Mgl::new("menu");
        top.set_core("Other").unwrap();
        assert_eq!(top.rbf, "Other");
        for bad in ["../x", "_Console/../NES", "a//b", "N<ES"] {
            assert!(mgl.set_core(bad).is_err(), "{bad}");
        }
        assert_eq!(mgl.rbf, "_Other/Famicom");
    }

    #[test]
    fn options_merge_as_main_compares_labels() {
        let mut mgl = nes("/media/fat/games/NES/A.nes");
        mgl.options = vec![MglOption {
            default: true,
            ..option("Region", "NTSC", None)
        }];
        mgl.merge_options([
            option(" region ", "PAL", None),
            option("Region", "Dendy", Some("System")),
            option("", "x", None),
            option("Aspect", &"x".repeat(64), None),
        ]);
        assert_eq!(
            mgl.options,
            [
                option(" region ", "PAL", None),
                option("Region", "Dendy", Some("System"))
            ]
        );
        assert!(mgl.set_option(option("region", "NTSC", Some(" SYSTEM"))));
        assert_eq!(mgl.options[1].value, "NTSC");
        for i in 0..14 {
            assert!(mgl.set_option(option(&format!("O{i}"), "1", None)));
        }
        assert!(!mgl.set_option(option("O16", "1", None)));
        // replacing still works when full
        assert!(mgl.set_option(option("O0", "2", None)));
        assert_eq!(mgl.options.len(), MAX_OPTIONS);
        assert!(mgl.to_xml().is_ok());
        assert!(same_label(" Aspect Ratio", "aspect ratio "));
        assert!(!same_label("Aspect", "Aspect ratio"));
    }

    #[test]
    fn pinned_reference_avoids_prefix_matches() {
        let t = tempfile::tempdir().unwrap();
        let console = t.path().join("_Console");
        std::fs::create_dir_all(console.join("NES_dir.rbf")).unwrap();
        let touch = |n: &str| std::fs::write(console.join(n), b"").unwrap();
        assert_eq!(pinned_rbf_reference(t.path(), "_Console/NES"), None);
        touch("NES_20230101.rbf");
        touch("NES_20240101.rbf");
        assert_eq!(
            pinned_rbf_reference(t.path(), "_Console/NES").as_deref(),
            Some("_Console/NES")
        );
        // Main would pick NES_YC for "NES"
        touch("NES_YC_20240101.rbf");
        assert_eq!(
            pinned_rbf_reference(t.path(), "_Console/NES").as_deref(),
            Some("_Console/NES_20240101")
        );
        assert_eq!(
            pinned_rbf_reference(t.path(), "_Console/NES_YC").as_deref(),
            Some("_Console/NES_YC")
        );
        assert_eq!(pinned_rbf_reference(t.path(), "_Console/SNES"), None);
        std::fs::write(t.path().join("Menu.rbf"), b"").unwrap();
        assert_eq!(
            pinned_rbf_reference(t.path(), "Menu").as_deref(),
            Some("Menu")
        );
    }

    #[test]
    fn load_type_parsing() {
        assert_eq!(LoadType::parse("F"), Some(LoadType::File));
        assert_eq!(LoadType::parse("s"), Some(LoadType::Mount));
        assert_eq!(LoadType::parse("x"), None);
    }

    #[test]
    fn rbf_reference_strips_root_date_and_extension() {
        let root = Path::new("/media/fat");
        assert_eq!(
            rbf_reference(root, Path::new("/media/fat/_Console/NES_20240101.rbf")).as_deref(),
            Some("_Console/NES")
        );
        assert_eq!(
            rbf_reference(root, Path::new("_Computer/Minimig.rbf")).as_deref(),
            Some("_Computer/Minimig")
        );
        assert_eq!(
            rbf_reference(
                root,
                Path::new("/media/fat/_Other/_BennuGD/BennuGD_20230101.rbf")
            )
            .as_deref(),
            Some("_Other/_BennuGD/BennuGD")
        );
        assert_eq!(
            rbf_reference(root, Path::new("/media/usb0/_Console/NES.rbf")),
            None
        );
        assert_eq!(rbf_reference(root, Path::new("../x.rbf")), None);
    }
}
