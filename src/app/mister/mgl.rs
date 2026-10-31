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
//! The parser (sxmlc) decodes `&lt; &gt; &quot; &apos; &amp;` in attribute
//! values (`html2str`) but **not** in element text, so `<rbf>` and
//! `<setname>` are written raw and attribute values escaped.

use std::fmt::Write as _;
use std::path::{Component, Path};

use super::{MisterError, Result};

/// Main keeps at most 6 MGL items (`mgl_struct.item[6 + 1]`).
pub const MAX_ITEMS: usize = 6;
/// Main keeps at most 16 options (`MGL_MAX_OPTIONS`).
pub const MAX_OPTIONS: usize = 16;
/// `mgl_item_struct.path` is `char[1024]`.
pub const MAX_PATH_LEN: usize = 1023;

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
