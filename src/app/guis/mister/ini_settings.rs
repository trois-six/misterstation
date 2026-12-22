//! SYSTEM SETTINGS > VIDEO & AUDIO: Main_MiSTer's options in `MiSTer.ini`
//! (Batocera's video and audio settings, mapped onto the INI as the study
//! proposes), edited without reformatting the file (`ini::IniDocument`).
//!
//! * PROFILE IN USE: which of `MiSTer.ini` and Main's alternative INIs Main
//!   and MiSTerStation use, switched as Main's OSD does it
//!   (`ini_profile`): Main restarts on its menu core, the screen is taken
//!   again, and the previous profile comes back unless the new one is kept
//!   within 15 seconds (`gui_rotation_preview`): its video mode may not
//!   show on this screen.
//! * INI FILE: the file edited, `MiSTer.ini` or one of the alternatives.
//! * SETTINGS FOR: every core (`[MiSTer]`) or one core's section (an
//!   existing one, or a new one named after the core): what Main reads
//!   for that core only. Each option says in which other sections it is
//!   also set, or, in a core's section, what every core uses.
//! * The options, by the study's groups (video output, analog output,
//!   picture, audio, menu and OSD, boot, input, HDMI-CEC) and EXPERT for
//!   every other option of Main's table: choices for options with named
//!   or few values (with DEFAULT: the line removed, so the enclosing
//!   section or Main's default applies), file pickers for the filters,
//!   masks and presets, the text editor (validated as Main parses it) for
//!   the others. `fb_terminal` is shown, not editable: MiSTerStation draws
//!   in the Linux framebuffer.
//!
//! Changes are kept in memory and written when the menu closes, with the
//! editor's conflict check: when another program changed the file in the
//! meantime, the user chooses between applying the changes to the new
//! file and discarding them. The previous file is kept as
//! `MiSTer.ini.bak`. Main reads the file when it starts: changes apply at
//! the next core start, boot options at the next restart.
//!
//! Cost: nothing until opened; the INI (about 20 KB) is read once on the
//! background worker and held while the menu is open; file pickers list
//! their directory when their group opens; saving is two atomic writes,
//! only when something changed.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use super::system_screen::{self, Loaded};
use crate::app::guis::gui_rotation_preview::{self, Subject};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::mister::system::ini::{
    self, AltInis, IniDocument, IniError, IniFile, MAIN_SECTION, MenuOption, OptionGroup,
    ParseContext, VarType,
};
use crate::app::mister::system::output::{self, FileKind, file_kind};
use crate::app::mister::system::{Roots, main_root_dir};
use crate::core::components::option_list_component::OptionListComponent;
use crate::core::components::text_component::TextComponent;
use crate::core::locale::{self, n_, tr, tr_ctx};

use crate::core::utils::string_util::to_upper;
use crate::core::window;

/// Where Main's INI files are (Main's root directory; a temporary folder
/// in tests).
pub type RootSource = Arc<dyn Fn() -> PathBuf + Send + Sync>;

/// The value of the DEFAULT choice: the option's line is removed. Not a
/// value Main can read (`<` is a character it drops).
const DEFAULT: &str = "<default>";

/// The separator of list values in the text editor (`|` is a character
/// Main drops, so no value holds it).
const LIST_SEPARATOR: &str = " | ";

/// The groups, in menu order: title and group.
pub const GROUPS: [(&str, OptionGroup); 9] = [
    (n_("VIDEO OUTPUT"), OptionGroup::VideoOutput),
    (n_("ANALOG OUTPUT"), OptionGroup::AnalogOutput),
    (n_("PICTURE"), OptionGroup::Picture),
    (n_("AUDIO"), OptionGroup::Audio),
    (n_("MENU AND OSD"), OptionGroup::MenuOsd),
    (n_("BOOT"), OptionGroup::Boot),
    ("INPUT", OptionGroup::Input),
    ("HDMI-CEC", OptionGroup::HdmiCec),
    (n_("EXPERT"), OptionGroup::Expert),
];

/// A group's title, translated ("INPUT" in a context of its own: the
/// scraper's text entry button has the same English).
fn group_title(title: &str) -> &str {
    if title == "INPUT" {
        tr_ctx("mister.ini", "INPUT")
    } else {
        tr(title)
    }
}

/// A named choice, translated ("FULL", the HDMI range, in a context of
/// its own: the full UI mode has the same English).
fn choice_label(label: &str) -> &str {
    if label == "FULL" {
        tr_ctx("mister.ini", "FULL")
    } else {
        tr(label)
    }
}

/// Options Main uses before MiSTerStation starts: they apply at the next
/// restart, not at the next core start.
pub const BOOT_OPTIONS: [&str; 5] = [
    "bootcore",
    "bootcore_timeout",
    "bootscreen",
    "waitmount",
    "main",
];

/// Options that also change MiSTerStation's own screen, which follows
/// them after a restart.
pub const FRONTEND_OPTIONS: [&str; 2] = ["video_mode", "fb_size"];

/// Named choices of the options that have them: (option, [(label, value)]).
/// The values are Main's (`cfg.cpp`, `video.cpp`); the labels are translated
/// where shown (technical names have no catalog entry).
pub const NAMED_CHOICES: &[(&str, &[(&str, &str)])] = &[
    (
        "vsync_adjust",
        &[
            (n_("OFF"), "0"),
            (n_("AUTO"), "1"),
            (n_("LOW LATENCY"), "2"),
        ],
    ),
    (
        "vscale_mode",
        &[
            (n_("FIT THE SCREEN"), "0"),
            (n_("INTEGER"), "1"),
            (n_("HALF STEPS"), "2"),
            (n_("QUARTER STEPS"), "3"),
            (n_("INTEGER, CORE ASPECT"), "4"),
            (n_("INTEGER, DISPLAY ASPECT"), "5"),
        ],
    ),
    (
        "vrr_mode",
        &[
            (n_("OFF"), "0"),
            (n_("AUTO"), "1"),
            ("FREESYNC", "2"),
            ("VESA", "3"),
            ("MISTER", "4"),
        ],
    ),
    ("hdr", &[(n_("OFF"), "0"), ("HLG", "1"), ("DCI-P3", "2")]),
    (
        "hdmi_limited",
        &[
            ("FULL", "0"),
            (n_("LIMITED 16-235"), "1"),
            (n_("LIMITED 16-255"), "2"),
        ],
    ),
    (
        "ntsc_mode",
        &[("NTSC", "0"), ("PAL60", "1"), ("PAL-M", "2")],
    ),
    (
        "direct_video",
        &[(n_("OFF"), "0"), (n_("ON"), "1"), (n_("AUTO"), "2")],
    ),
    ("dvi_mode", &[("HDMI", "0"), ("DVI", "1")]),
    (
        "vga_mode",
        &[
            ("RGB", "rgb"),
            ("YPBPR", "ypbpr"),
            ("S-VIDEO", "svideo"),
            ("CVBS", "cvbs"),
            (n_("SUBCARRIER"), "subcarrier"),
        ],
    ),
];

/// How an option is edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Editor {
    /// Shown only (`fb_terminal`).
    ReadOnly,
    /// A list of `(label, value)`, after DEFAULT.
    Choices(Vec<(String, String)>),
    /// A file of a directory, after DEFAULT.
    Files(FileKind),
    /// The text editor; `list` for the options that repeat.
    Text { list: bool },
}

/// Most values a numeric option may have to be offered as a list.
const MAX_LISTED_VALUES: i64 = 32;

/// The editor of `option`.
pub fn editor(option: &MenuOption) -> Editor {
    if option.read_only {
        return Editor::ReadOnly;
    }
    if let Some((_, choices)) = NAMED_CHOICES.iter().find(|(n, _)| *n == option.name) {
        return Editor::Choices(
            choices
                .iter()
                .map(|(l, v)| (choice_label(l).to_owned(), (*v).to_owned()))
                .collect(),
        );
    }
    if let Some(kind) = file_kind(option.name) {
        return Editor::Files(kind);
    }
    let Some(var) = ini::find_var(option.name).map(|i| &ini::INI_VARS[i]) else {
        return Editor::Text { list: false };
    };
    let integer = matches!(
        var.ty,
        VarType::Uint8 | VarType::Uint16 | VarType::Int16 | VarType::Uint32 | VarType::Int32
    );
    if integer && var.min == 0 && var.max == 1 {
        return Editor::Choices(vec![
            (tr("OFF").into(), "0".into()),
            (tr("ON").into(), "1".into()),
        ]);
    }
    if integer && var.max - var.min < MAX_LISTED_VALUES {
        return Editor::Choices(
            (var.min..=var.max)
                .map(|v| (v.to_string(), v.to_string()))
                .collect(),
        );
    }
    Editor::Text {
        list: ini::is_list(var),
    }
}

/// The label of an option's row: its name as Main writes it, upper-case.
pub fn option_label(name: &str) -> String {
    to_upper(name)
}

/// A change to the document, kept to apply it again to a file another
/// program changed meanwhile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Set(String, &'static str, String),
    Unset(String, &'static str),
    SetList(String, &'static str, Vec<String>),
}

impl Op {
    fn apply(&self, doc: &mut IniDocument) -> Result<(), IniError> {
        match self {
            Op::Set(section, name, value) => doc.set(section, name, value).map(drop),
            Op::Unset(section, name) => doc.unset(section, name).map(drop),
            Op::SetList(section, name, values) => {
                let values: Vec<&str> = values.iter().map(String::as_str).collect();
                doc.set_list(section, name, &values).map(drop)
            }
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Op::Set(_, n, _) | Op::Unset(_, n) | Op::SetList(_, n, _) => n,
        }
    }
}

/// An INI file Main can select.
struct Alt {
    /// Main's number for it (`altcfg()`).
    number: u8,
    /// Its path in Main's root directory (`MiSTer_crt.ini`).
    file: String,
    /// The name Main's own list shows (`crt`).
    name: String,
}

/// Switching Main's INI profile (a fake in tests).
pub trait ProfileSwitch {
    /// Why no switch can be made now, as shown.
    fn refused(&self) -> Option<&'static str>;
    /// Selects the profile `alt` and has Main restart with it, the screen
    /// released and taken again (GUI thread). `back`: the profile used
    /// before, whose file may be missing.
    ///
    /// # Errors
    ///
    /// The profile is gone, or Main did not restart: the previous one
    /// stays.
    fn switch(&self, alt: u8, back: bool) -> Result<(), String>;
}

/// The real MiSTer.
struct SystemProfiles;

impl ProfileSwitch for SystemProfiles {
    fn refused(&self) -> Option<&'static str> {
        if crate::app::mister::launcher::reboot_pending() {
            // Main would cold-reset the board
            Some(tr("MISTER MUST RESTART FIRST, TO FINISH ITS UPDATE."))
        } else if super::updates::update_running() {
            Some(tr("AN UPDATE IS RUNNING: TRY AGAIN ONCE IT HAS ENDED."))
        } else {
            None
        }
    }

    fn switch(&self, alt: u8, back: bool) -> Result<(), String> {
        use crate::app::mister::system::ini_profile;
        use crate::app::mister::{command::CommandWriter, menu_core, paths};
        crate::app::file_data::run_core_session(|| {
            let restart = || {
                menu_core::reload_official_menu(
                    std::path::Path::new(paths::CORENAME),
                    &CommandWriter::default(),
                    menu_core::RESTART_TIMEOUT,
                )
            };
            let roots = Roots::system();
            if back {
                ini_profile::select(&roots, alt, restart)
            } else {
                ini_profile::switch(&roots, alt, restart)
            }
        })
        .map(drop)
    }
}

/// What the background load gives.
struct IniLoad {
    root: PathBuf,
    alts: Vec<Alt>,
    alt: u8,
    /// The INI Main reads (`altcfg()`).
    in_effect: u8,
    /// Whether the INI Main reads exists (Main runs on its defaults
    /// otherwise).
    in_effect_exists: bool,
    file: Result<IniFile, String>,
}

/// The menu's state while it is open.
struct Session {
    root: PathBuf,
    /// Switches Main's profile (PROFILE IN USE).
    profiles: Rc<dyn ProfileSwitch>,
    /// The INI files.
    alts: Vec<Alt>,
    alt: u8,
    /// The INI Main reads (`altcfg()`), and whether it exists.
    in_effect: (u8, bool),
    file: IniFile,
    /// `[MiSTer]` or a core's section.
    section: String,
    /// The changes not saved yet.
    ops: Vec<Op>,
    /// File lists of the pickers, listed once per menu.
    files: Vec<(FileKind, Vec<String>)>,
}

type SessionRef = Rc<RefCell<Session>>;
type MainScreen = Loaded<()>;

/// Which INI Main reads (`altcfg()`: 0 for `MiSTer.ini`); a constant in
/// tests.
pub type AltSource = Arc<dyn Fn() -> u8 + Send + Sync>;

/// Opens VIDEO & AUDIO (the menu entry): the INIs of Main's root, on the
/// one Main reads (the selection of its OSD, one page of `/dev/mem`).
pub fn open() {
    open_with(
        Arc::new(|| main_root_dir(&Roots::system())),
        Arc::new(|| {
            let roots = Roots::system();
            ini::read_altcfg(&roots.map("/dev/mem")).unwrap_or(0)
        }),
        Rc::new(SystemProfiles),
    );
}

/// Opens VIDEO & AUDIO on the INIs of `root`, Main reading `in_effect` and
/// changing its profile through `profiles`.
pub fn open_with(root: RootSource, in_effect: AltSource, profiles: Rc<dyn ProfileSwitch>) {
    system_screen::busy(
        tr(system_screen::LOADING),
        move || load(root(), None, in_effect()),
        |loaded| match loaded.file {
            Ok(file) => {
                let session = Rc::new(RefCell::new(Session {
                    root: loaded.root,
                    profiles,
                    alts: loaded.alts,
                    alt: loaded.alt,
                    in_effect: (loaded.in_effect, loaded.in_effect_exists),
                    file,
                    section: MAIN_SECTION.to_owned(),
                    ops: Vec::new(),
                    files: Vec::new(),
                }));
                Loaded::open_with(
                    tr("VIDEO & AUDIO"),
                    (),
                    || (),
                    move |s, (), screen| {
                        build_main(s, &session, screen);
                    },
                );
            }
            Err(e) => system_screen::message_fmt(tr("COULD NOT READ MISTER.INI:\n{}"), &e),
        },
    );
}

/// Reads the INI `alt` of `root` (`None`: the one Main reads,
/// `in_effect`, or `MiSTer.ini` when that alternative is gone) and the
/// list of INIs (background).
fn load(root: PathBuf, alt: Option<u8>, in_effect: u8) -> IniLoad {
    let scanned = AltInis::scan(&root).unwrap_or_default();
    let alts = (0..scanned.count())
        .filter(|&a| !scanned.name(a).is_empty())
        .map(|a| Alt {
            number: a,
            file: scanned.name(a).to_owned(),
            name: scanned.display_name(a).to_owned(),
        })
        .collect();
    let alt = alt.unwrap_or_else(|| {
        if scanned.path(&root, in_effect).is_some() {
            in_effect
        } else {
            0
        }
    });
    let file = match scanned.path(&root, alt) {
        Some(path) => IniFile::open(&path).map_err(|e| e.to_string()),
        None => Err(format!("no alternative INI {alt}")),
    };
    // Main reads the file of `cfg_get_name(altcfg())`, and its defaults
    // when that file is missing (`ini_parse` returns when `FileOpen`
    // fails): it never reads MiSTer_example.ini in place of MiSTer.ini
    let in_effect_exists = match &file {
        Ok(f) if alt == in_effect => f.exists(),
        _ => scanned.path(&root, in_effect).is_some_and(|p| p.is_file()),
    };
    IniLoad {
        root,
        alts,
        alt,
        in_effect,
        in_effect_exists,
        file,
    }
}

/// The INI FILE row: the file edited (value) and what Main reads
/// (description). A missing `MiSTer.ini` is not named as if it were in
/// effect: Main runs on its defaults, and the menu shows the example the
/// first change saves as `MiSTer.ini`.
fn ini_file_row(ses: &Session) -> (String, String) {
    let name_of = |alt: u8| {
        ses.alts
            .iter()
            .find(|a| a.number == alt)
            .map_or_else(|| ini::INI_NAME.to_owned(), |a| a.file.clone())
    };
    let edited = name_of(ses.alt);
    let (in_effect, in_effect_exists) = ses.in_effect;
    let mut notes = Vec::new();
    let value = if !ses.file.exists() && ses.alt == in_effect {
        tr("NONE (MAIN'S DEFAULTS)").to_owned()
    } else {
        edited
    };
    if !ses.file.exists() {
        notes.push(match ses.file.template() {
            Some(t) => locale::fmt(
                tr("SHOWING {}: THE FIRST CHANGE SAVES IT AS {}"),
                &[
                    &to_upper(&t.file_name().unwrap_or_default().to_string_lossy()),
                    &to_upper(&name_of(ses.alt)),
                ],
            ),
            None => locale::fmt(
                tr("THE FIRST CHANGE CREATES {}"),
                &[&to_upper(&name_of(ses.alt))],
            ),
        });
    }
    if in_effect != ses.alt {
        notes.push(if in_effect_exists {
            locale::fmt(
                tr("MAIN_MISTER USES {} (CHOSEN IN ITS MENU)"),
                &[&to_upper(&name_of(in_effect))],
            )
        } else {
            tr("MAIN_MISTER USES ITS DEFAULTS (ITS INI FILE IS GONE)").to_owned()
        });
    }
    (value, notes.join(", "))
}

/// The section's label.
fn section_label(section: &str) -> String {
    if section.eq_ignore_ascii_case(MAIN_SECTION) {
        tr("ALL CORES").to_owned()
    } else {
        to_upper(section)
    }
}

fn build_main(s: &mut GuiSettings, session: &SessionRef, screen: &MainScreen) {
    let ((file_name, file_notes), section, parsed, from_example) = {
        let ses = session.borrow();
        let parsed = ses.file.parsed(&ParseContext::menu(None));
        (
            ini_file_row(&ses),
            ses.section.clone(),
            parsed,
            ses.file.template().is_some(),
        )
    };

    s.add_group(tr("MISTER.INI"));
    {
        let (name, notes) = profile_row(&session.borrow());
        let session = session.clone();
        let screen = screen.clone();
        system_screen::add_action(s, tr("PROFILE IN USE"), &notes, &name, move || {
            pick_profile(&session, &screen);
        });
    }
    {
        let session = session.clone();
        let screen = screen.clone();
        system_screen::add_action(s, tr("INI FILE"), &file_notes, &file_name, move || {
            pick_file(&session, &screen);
        });
    }
    {
        let session = session.clone();
        let screen = screen.clone();
        system_screen::add_action(
            s,
            tr("SETTINGS FOR"),
            tr("A CORE'S SETTINGS REPLACE THOSE OF ALL CORES"),
            &section_label(&section),
            move || pick_section(&session, &screen),
        );
    }
    // values Main cannot read are errors; an unknown option is ignored by
    // Main, and is not the user's doing when it comes from the example
    // (options of another Main release)
    if let Some(errors) = parsed.value_error_message() {
        system_screen::add_info(s, tr("ERRORS IN THE FILE"), &to_upper(&errors), "");
    }
    if !parsed.unknown_options.is_empty() {
        let names = to_upper(&parsed.unknown_options.join(", "));
        let (label, notes) = if from_example {
            (
                tr("OPTIONS OF ANOTHER MAIN_MISTER RELEASE"),
                tr("IN THE EXAMPLE FILE, UNKNOWN TO THIS MAIN_MISTER: IGNORED"),
            )
        } else {
            (
                tr("OPTIONS MAIN_MISTER IGNORES"),
                tr("UNKNOWN TO THIS MAIN_MISTER: A TYPO, OR AN OPTION OF ANOTHER RELEASE"),
            )
        };
        system_screen::add_info(s, label, &format!("{notes}\n{names}"), "");
    }

    s.add_group(tr("OPTIONS"));
    for (title, group) in GROUPS {
        if group == OptionGroup::MenuOsd {
            s.add_group(tr("MORE OPTIONS"));
        }
        let session = session.clone();
        s.add_sub_menu(group_title(title), move || {
            open_group(&session, title, group)
        });
    }
    system_screen::add_info(
        s,
        tr("CHANGES"),
        tr("SAVED WHEN LEAVING THIS MENU, USED WHEN THE NEXT CORE STARTS"),
        "",
    );

    let session = session.clone();
    s.add_save_func(move || save(&session, || {}));
}

/// The PROFILE IN USE row: the profile's name, and its file.
fn profile_row(ses: &Session) -> (String, String) {
    let used = ses.alts.iter().find(|a| a.number == ses.in_effect.0);
    let name = used.map_or_else(|| tr("NONE").to_owned(), |a| to_upper(&a.name));
    let notes = if ses.alts.len() > 1 {
        used.map(|a| to_upper(&a.file)).unwrap_or_default()
    } else {
        tr("NO OTHER PROFILE: MISTER_NAME.INI FILES NEXT TO MISTER.INI").to_owned()
    };
    (name, notes)
}

/// PROFILE IN USE: saves the changes, asks, then switches.
fn pick_profile(session: &SessionRef, screen: &MainScreen) {
    let (choices, current) = {
        let ses = session.borrow();
        if ses.alts.len() < 2 {
            return;
        }
        let choices: Vec<(String, String)> = ses
            .alts
            .iter()
            .map(|a| {
                (
                    format!("{} ({})", to_upper(&a.name), a.file),
                    a.number.to_string(),
                )
            })
            .collect();
        (choices, ses.in_effect.0)
    };
    let session = session.clone();
    let screen = screen.clone();
    system_screen::pick(
        tr("PROFILE IN USE"),
        choices,
        &current.to_string(),
        move |alt| {
            let Ok(alt) = alt.parse::<u8>() else { return };
            if alt == current {
                return;
            }
            let refused = session.borrow().profiles.refused();
            if let Some(why) = refused {
                system_screen::message(why);
                return;
            }
            let session = session.clone();
            let screen = screen.clone();
            system_screen::confirm(
                tr(
                    "MISTER'S MENU RESTARTS WITH THIS PROFILE, WHICH THE CORES THEN USE TOO, UNTIL \
                     THE POWER IS TURNED OFF. IF THE PICTURE IS LOST, WAIT: THE PREVIOUS PROFILE \
                     COMES BACK AFTER 15 SECONDS.\nCONTINUE?",
                ),
                tr("YES"),
                tr("NO"),
                move || {
                    let ses = session.clone();
                    let screen = screen.clone();
                    // the changes not saved yet are the edited file's
                    save(&session, move || {
                        // after this event: releasing the UI closes the window
                        window::defer(move || switch_profile(&ses, &screen, current, alt));
                    });
                },
            );
        },
    );
}

/// Switches from the profile `from` to `to`, then asks to keep it.
fn switch_profile(session: &SessionRef, screen: &MainScreen, from: u8, to: u8) {
    let profiles = session.borrow().profiles.clone();
    if let Err(e) = profiles.switch(to, false) {
        system_screen::message_fmt(tr("THE INI PROFILE WAS NOT CHANGED:\n{}"), &e);
        return;
    }
    let (kept, shown) = (session.clone(), screen.clone());
    gui_rotation_preview::ask(
        Subject::IniProfile,
        move || show_profile(&kept, &shown, to),
        move || {
            window::defer(move || {
                if let Err(e) = profiles.switch(from, true) {
                    system_screen::message_fmt(tr("THE INI PROFILE WAS NOT CHANGED:\n{}"), &e);
                }
            });
        },
    );
}

/// The menu, if still open (a new screen size closes it), shows the
/// profile now in use.
fn show_profile(session: &SessionRef, screen: &MainScreen, alt: u8) {
    if screen.gui().is_some() {
        session.borrow_mut().in_effect.0 = alt;
        switch_file(session, screen, alt);
    }
}

/// INI FILE: saves the changes, then opens the picked file.
fn pick_file(session: &SessionRef, screen: &MainScreen) {
    let (choices, current) = {
        let ses = session.borrow();
        let choices = ses
            .alts
            .iter()
            .map(|a| (a.file.clone(), a.number.to_string()))
            .collect();
        (choices, ses.alt.to_string())
    };
    let session = session.clone();
    let screen = screen.clone();
    system_screen::pick(tr("INI FILE"), choices, &current, move |alt| {
        let Ok(alt) = alt.parse::<u8>() else { return };
        if alt == session.borrow().alt {
            return;
        }
        let session2 = session.clone();
        let screen = screen.clone();
        save(&session, move || switch_file(&session2, &screen, alt));
    });
}

fn switch_file(session: &SessionRef, screen: &MainScreen, alt: u8) {
    let (root, in_effect) = {
        let ses = session.borrow();
        (ses.root.clone(), ses.in_effect.0)
    };
    let session = session.clone();
    let screen = screen.clone();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || load(root, Some(alt), in_effect),
        move |loaded| match loaded.file {
            Ok(file) => {
                {
                    let mut ses = session.borrow_mut();
                    ses.alts = loaded.alts;
                    ses.alt = loaded.alt;
                    ses.in_effect = (loaded.in_effect, loaded.in_effect_exists);
                    ses.file = file;
                    ses.section = MAIN_SECTION.to_owned();
                    ses.ops.clear();
                }
                screen.show(());
            }
            Err(e) => system_screen::message_fmt(tr("COULD NOT READ THE INI FILE:\n{}"), &e),
        },
    );
}

/// SETTINGS FOR: every core, a section of the file, or a new core's.
fn pick_section(session: &SessionRef, screen: &MainScreen) {
    const NEW: &str = "\u{1}new";
    let (choices, current) = {
        let ses = session.borrow();
        let mut choices = vec![(tr("ALL CORES").to_owned(), MAIN_SECTION.to_owned())];
        for section in ses.file.doc.sections() {
            if !section.eq_ignore_ascii_case(MAIN_SECTION)
                && !choices
                    .iter()
                    .any(|(_, s)| s.eq_ignore_ascii_case(&section))
            {
                choices.push((section.clone(), section));
            }
        }
        choices.push((tr("ANOTHER CORE...").to_owned(), NEW.to_owned()));
        (choices, ses.section.clone())
    };
    let session = session.clone();
    let screen = screen.clone();
    system_screen::pick(tr("SETTINGS FOR"), choices, &current, move |section| {
        if section != NEW {
            session.borrow_mut().section = section;
            screen.show(());
            return;
        }
        let session = session.clone();
        let screen = screen.clone();
        system_screen::edit_text(tr("CORE NAME"), "", move |name| {
            let name = name.trim();
            if name.is_empty() {
                return;
            }
            if let Err(e) = ini::validate_section(name) {
                system_screen::message(&to_upper(&e.to_string()));
                return;
            }
            session.borrow_mut().section = name.to_owned();
            screen.show(());
        });
    });
}

/// Opens a group, after listing the files its pickers offer.
fn open_group(session: &SessionRef, title: &'static str, group: OptionGroup) {
    let kinds: Vec<FileKind> = {
        let ses = session.borrow();
        let mut kinds: Vec<FileKind> = ini::menu_options(group)
            .iter()
            .filter_map(|o| file_kind(o.name))
            .filter(|k| !ses.files.iter().any(|(f, _)| f == k))
            .collect();
        kinds.dedup();
        kinds
    };
    if kinds.is_empty() {
        build_group(session, title, group);
        return;
    }
    let root = session.borrow().root.clone();
    let session = session.clone();
    system_screen::busy(
        tr(system_screen::LOADING),
        move || {
            kinds
                .into_iter()
                .map(|k| (k, output::list_files(&root, k)))
                .collect::<Vec<_>>()
        },
        move |lists| {
            session.borrow_mut().files.extend(lists);
            build_group(&session, title, group);
        },
    );
}

/// The line under an option: where else it is set, and when it applies.
/// `sections`: the file's sections (`doc.sections()`, listed once per
/// group rather than once per option: wave 6, I).
fn option_notes(ses: &Session, sections: &[String], name: &str) -> String {
    let mut notes = Vec::new();
    if ses.section.eq_ignore_ascii_case(MAIN_SECTION) {
        let others: Vec<&str> = sections
            .iter()
            .map(String::as_str)
            .filter(|s| !s.eq_ignore_ascii_case(MAIN_SECTION))
            .filter(|s| {
                ses.file.doc.get(s, name).is_some() || !ses.file.doc.get_list(s, name).is_empty()
            })
            .collect();
        if !others.is_empty() {
            notes.push(locale::fmt(
                tr("ALSO SET FOR {}"),
                &[&to_upper(&others.join(", "))],
            ));
        }
    } else {
        let all = current_value(&ses.file.doc, MAIN_SECTION, name)
            .unwrap_or_else(|| tr("DEFAULT").to_owned());
        notes.push(locale::fmt(tr("ALL CORES: {}"), &[&to_upper(&all)]));
    }
    if BOOT_OPTIONS.contains(&name) {
        notes.push(tr("USED AT THE NEXT RESTART").to_owned());
    }
    if FRONTEND_OPTIONS.contains(&name) {
        notes.push(tr("MISTERSTATION'S SCREEN FOLLOWS AT THE NEXT RESTART").to_owned());
    }
    notes.join(", ")
}

/// The option's value in `section` as the file writes it (lists joined).
fn current_value(doc: &IniDocument, section: &str, name: &str) -> Option<String> {
    let is_list = ini::find_var(name).is_some_and(|i| ini::is_list(&ini::INI_VARS[i]));
    if is_list {
        let list = doc.get_list(section, name);
        (!list.is_empty()).then(|| list.join(LIST_SEPARATOR))
    } else {
        doc.get(section, name)
    }
}

/// A group's options.
fn build_group(session: &SessionRef, title: &str, group: OptionGroup) {
    let mut s = GuiSettings::new(group_title(title));
    let section = session.borrow().section.clone();
    if !section.eq_ignore_ascii_case(MAIN_SECTION) {
        s.set_subtitle(&locale::fmt(tr("SETTINGS FOR {}"), &[&to_upper(&section)]));
    }
    let sections = session.borrow().file.doc.sections();
    for option in ini::menu_options(group) {
        add_option(&mut s, session, &section, &sections, &option);
    }
    window::push_gui(crate::core::gui_component::make(s));
}

fn add_option(
    s: &mut GuiSettings,
    session: &SessionRef,
    section: &str,
    sections: &[String],
    option: &MenuOption,
) {
    let name = option.name;
    let label = option_label(name);
    let (notes, current) = {
        let ses = session.borrow();
        (
            option_notes(&ses, sections, name),
            current_value(&ses.file.doc, section, name),
        )
    };
    let editor = editor(option);
    let choices = match &editor {
        Editor::ReadOnly => {
            let value = current.unwrap_or_else(|| tr("DEFAULT").to_owned());
            let notes = if notes.is_empty() {
                tr("MISTERSTATION NEEDS IT").to_owned()
            } else {
                format!("{}, {notes}", tr("MISTERSTATION NEEDS IT"))
            };
            system_screen::add_info(s, &label, &notes, &value);
            return;
        }
        Editor::Text { list } => {
            add_text_option(s, session, section, name, &label, &notes, current, *list);
            return;
        }
        Editor::Choices(choices) => choices.clone(),
        Editor::Files(kind) => session
            .borrow()
            .files
            .iter()
            .find(|(k, _)| k == kind)
            .map(|(_, f)| f.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|f| (f.clone(), f))
            .collect(),
    };

    let default_label = if section.eq_ignore_ascii_case(MAIN_SECTION) {
        tr("DEFAULT")
    } else {
        tr("AS FOR ALL CORES")
    };
    let initial = current.clone().unwrap_or_else(|| DEFAULT.to_owned());
    let list = OptionListComponent::<String>::new(&label, false);
    {
        let mut l = list.borrow_mut();
        l.add(default_label, DEFAULT.to_owned(), current.is_none());
        let mut found = current.is_none();
        for (choice_label, value) in &choices {
            let selected = current.as_deref() == Some(value.as_str());
            found |= selected;
            l.add(choice_label, value.clone(), selected);
        }
        if !found {
            // a value the menu does not list stays selectable
            l.add(&initial, initial.clone(), true);
        }
    }
    s.add_with_description(&label, &notes, Some(list.clone()), None, false, false);

    let session = session.clone();
    let section = section.to_owned();
    s.add_save_func(move || {
        let selected = list.borrow().get_selected();
        if selected == initial {
            return;
        }
        let op = if selected == DEFAULT {
            Op::Unset(section.clone(), name)
        } else {
            Op::Set(section.clone(), name, selected)
        };
        edit(&session, op);
    });
}

#[allow(clippy::too_many_arguments)]
fn add_text_option(
    s: &mut GuiSettings,
    session: &SessionRef,
    section: &str,
    name: &'static str,
    label: &str,
    notes: &str,
    current: Option<String>,
    list: bool,
) {
    let shown = current.clone().unwrap_or_else(|| tr("DEFAULT").to_owned());
    let value = system_screen::value_text(&shown);
    let comp = value.clone();
    let session = session.clone();
    let section = section.to_owned();
    let title = label.to_owned();
    let current = Rc::new(RefCell::new(current.unwrap_or_default()));
    let func = move || {
        let session = session.clone();
        let section = section.clone();
        let value = value.clone();
        let current = current.clone();
        let initial = current.borrow().clone();
        system_screen::edit_text(&title, &initial, move |text| {
            let text = text.trim();
            let op = if text.is_empty() {
                Op::Unset(section.clone(), name)
            } else if list {
                Op::SetList(
                    section.clone(),
                    name,
                    text.split('|')
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(str::to_owned)
                        .collect(),
                )
            } else {
                Op::Set(section.clone(), name, text.to_owned())
            };
            if edit(&session, op) {
                let shown = if text.is_empty() { tr("DEFAULT") } else { text };
                *current.borrow_mut() = text.to_owned();
                if let Some(t) = value
                    .borrow_mut()
                    .as_any_mut()
                    .downcast_mut::<TextComponent>()
                {
                    t.set_text(shown);
                }
            }
        });
    };
    s.add_with_description(label, notes, Some(comp), Some(Rc::new(func)), false, false);
}

/// Applies `op` to the document; a value Main would not read back is
/// refused with a message. Returns whether it was applied.
fn edit(session: &SessionRef, op: Op) -> bool {
    let result = {
        let mut ses = session.borrow_mut();
        let r = op.apply(&mut ses.file.doc);
        if r.is_ok() {
            ses.ops.push(op);
        }
        r
    };
    match result {
        Ok(()) => true,
        Err(e) => {
            system_screen::message(&to_upper(&e.to_string()));
            false
        }
    }
}

/// Writes the changes (the conflict check of `IniFile::save`), then runs
/// `then`.
fn save(session: &SessionRef, then: impl FnOnce() + 'static) {
    let (mut file, ops) = {
        let ses = session.borrow();
        if !ses.file.is_modified() {
            drop(ses);
            then();
            return;
        }
        (ses.file.clone(), ses.ops.clone())
    };
    let session = session.clone();
    system_screen::busy(
        tr("SAVING MISTER.INI..."),
        move || {
            let r = file.save();
            (file, r)
        },
        move |(file, r)| match r {
            Ok(_) => {
                {
                    let mut ses = session.borrow_mut();
                    ses.file = file;
                    ses.ops.clear();
                }
                saved(&ops);
                then();
            }
            Err(IniError::Conflict(_)) => conflict(&session, ops, then),
            Err(e) => system_screen::message_fmt(
                tr("COULD NOT SAVE MISTER.INI:\n{}"),
                &to_upper(&e.to_string()),
            ),
        },
    );
}

/// The notes once saved.
fn saved(ops: &[Op]) {
    system_screen::toast(tr("MISTER.INI SAVED: USED WHEN THE NEXT CORE STARTS"));
    if ops
        .iter()
        .any(|op| BOOT_OPTIONS.contains(&op.name()) || FRONTEND_OPTIONS.contains(&op.name()))
    {
        window::reboot_required(false);
    }
}

/// Another program changed the file: apply the changes to its new
/// content, or discard them.
fn conflict(session: &SessionRef, ops: Vec<Op>, then: impl FnOnce() + 'static) {
    let session = session.clone();
    let then = Rc::new(RefCell::new(Some(Box::new(then) as Box<dyn FnOnce()>)));
    let path = session.borrow().file.path().to_path_buf();
    let discard_then = then.clone();
    let discard_session = session.clone();
    let discard_path = path.clone();
    window::push_gui(crate::core::gui_component::make(
        crate::core::guis::gui_msg_box::GuiMsgBox::new_ex(
            tr(
                "MISTER.INI WAS CHANGED BY ANOTHER PROGRAM WHILE THIS MENU WAS OPEN.\n\
             APPLY YOUR CHANGES TO ITS NEW CONTENT?",
            ),
            tr("APPLY"),
            Some(Rc::new(move || {
                let session = session.clone();
                let ops = ops.clone();
                let path = path.clone();
                let then = then.clone();
                let ops2 = ops.clone();
                system_screen::busy(
                    tr("SAVING MISTER.INI..."),
                    move || -> Result<IniFile, IniError> {
                        let mut file = IniFile::open(&path)?;
                        for op in &ops {
                            op.apply(&mut file.doc)?;
                        }
                        file.save()?;
                        Ok(file)
                    },
                    move |r| match r {
                        Ok(file) => {
                            {
                                let mut ses = session.borrow_mut();
                                ses.file = file;
                                ses.ops.clear();
                            }
                            saved(&ops2);
                            if let Some(then) = then.borrow_mut().take() {
                                then();
                            }
                        }
                        Err(e) => system_screen::message_fmt(
                            tr("COULD NOT SAVE MISTER.INI:\n{}"),
                            &to_upper(&e.to_string()),
                        ),
                    },
                );
            })),
            tr("DISCARD"),
            Some(Rc::new(move || {
                // the menu shows the file as it is now
                let session = discard_session.clone();
                let path = discard_path.clone();
                let then = discard_then.clone();
                system_screen::busy(
                    tr(system_screen::LOADING),
                    move || IniFile::open(&path).map_err(|e| e.to_string()),
                    move |r| {
                        if let Ok(file) = r {
                            let mut ses = session.borrow_mut();
                            ses.file = file;
                            ses.ops.clear();
                        }
                        if let Some(then) = then.borrow_mut().take() {
                            then();
                        }
                    },
                );
            })),
            "",
            None,
        ),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::guis::gui_settings::test_util::{Env, KEY_A, KEY_RIGHT};
    use crate::app::guis::mister::system_screen::test_util::*;

    const INI: &str = "[MiSTer]\nvideo_mode=0         ; comment\nvsync_adjust=1\n;vrr_mode=0\n\n[SNES]\nvsync_adjust=2\n";

    fn root_with(ini: &str) -> (tempfile::TempDir, RootSource) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("MiSTer.ini"), ini).unwrap();
        std::fs::create_dir_all(dir.path().join("Filters/Scanlines")).unwrap();
        std::fs::write(dir.path().join("Filters/Scanlines/Light.txt"), "").unwrap();
        std::fs::write(dir.path().join("Filters/Sharp.txt"), "").unwrap();
        let root = dir.path().to_path_buf();
        (dir, Arc::new(move || root.clone()))
    }

    fn opened(root: RootSource) -> crate::core::gui_component::ComponentRef {
        opened_in(root, 0)
    }

    /// Opens the menu, Main reading the INI `in_effect`.
    fn opened_in(root: RootSource, in_effect: u8) -> crate::core::gui_component::ComponentRef {
        open_with(
            root,
            Arc::new(move || in_effect),
            Rc::new(Profiles::default()),
        );
        wait_for_menu("VIDEO & AUDIO")
    }

    /// The switches asked: the profile, and whether it is a way back.
    #[derive(Default)]
    struct Profiles {
        switches: RefCell<Vec<(u8, bool)>>,
        error: RefCell<Option<String>>,
    }

    impl ProfileSwitch for Profiles {
        fn refused(&self) -> Option<&'static str> {
            None
        }
        fn switch(&self, alt: u8, back: bool) -> Result<(), String> {
            self.switches.borrow_mut().push((alt, back));
            self.error.borrow().clone().map_or(Ok(()), Err)
        }
    }

    #[test]
    fn a_profile_is_switched_then_kept_or_reverted() {
        let env = Env::new();
        let (dir, root) = root_with(INI);
        std::fs::write(dir.path().join("MiSTer_crt.ini"), "[MiSTer]\n").unwrap();
        let profiles = Rc::new(Profiles::default());
        open_with(root, Arc::new(|| 0), profiles.clone());
        let gui = wait_for_menu("VIDEO & AUDIO");
        assert_eq!(row(&gui, "PROFILE IN USE")[1..], ["MISTER.INI", "MAIN"]);
        let choose = |row: &str| {
            select(&env, &gui, "PROFILE IN USE");
            let list = wait_for_menu("PROFILE IN USE");
            select(&env, &list, row);
            // the question before the switch
            env.press(KEY_A);
            window::flush_deferred();
        };
        // not kept: the previous one comes back
        choose("CRT (MiSTer_crt.ini)");
        assert_eq!(*profiles.switches.borrow(), [(1, false)]);
        gui_rotation_preview::show_ready();
        assert!(gui_rotation_preview::answer_shown(false));
        assert_eq!(*profiles.switches.borrow(), [(1, false), (0, true)]);
        assert_eq!(value(&gui, "PROFILE IN USE"), "MAIN");
        // kept: the menu follows, on the profile's file
        choose("CRT (MiSTer_crt.ini)");
        gui_rotation_preview::show_ready();
        assert!(gui_rotation_preview::answer_shown(true));
        pump_until(|| value(&gui, "PROFILE IN USE") == "CRT");
        assert_eq!(row(&gui, "INI FILE")[1..], ["MiSTer_crt.ini"]);
        // Main did not restart: said, nothing to keep
        *profiles.error.borrow_mut() = Some("no answer".into());
        choose("MAIN (MiSTer.ini)");
        assert!(top_message().is_some_and(|m| m.contains("no answer")));
        gui_rotation_preview::show_ready();
        assert!(!gui_rotation_preview::answer_shown(true));
        env.press(KEY_A);
        assert_eq!(value(&gui, "PROFILE IN USE"), "CRT");
        back(&env);
    }

    /// No MiSTer.ini: Main runs on its defaults, the menu says so, shows
    /// the example (its options unknown to this Main not presented as
    /// errors), and the first change saves it as MiSTer.ini.
    #[test]
    fn a_missing_ini_is_named_as_mains_defaults() {
        let env = Env::new();
        let (dir, root) = root_with(INI);
        std::fs::remove_file(dir.path().join("MiSTer.ini")).unwrap();
        let example = "[MiSTer]\nvsync_adjust=1\nvrr_min_framerate=0\nvrr_max_framerate=0\n";
        std::fs::write(dir.path().join(ini::EXAMPLE_INI_NAME), example).unwrap();
        let gui = opened(root);
        assert_eq!(
            row(&gui, "INI FILE")[1..],
            [
                "SHOWING MISTER_EXAMPLE.INI: THE FIRST CHANGE SAVES IT AS MISTER.INI",
                "NONE (MAIN'S DEFAULTS)"
            ]
        );
        assert!(!labels(&gui).iter().any(|l| l == "ERRORS IN THE FILE"));
        assert_eq!(
            row(&gui, "OPTIONS OF ANOTHER MAIN_MISTER RELEASE")[1],
            "IN THE EXAMPLE FILE, UNKNOWN TO THIS MAIN_MISTER: IGNORED\n\
             VRR_MIN_FRAMERATE, VRR_MAX_FRAMERATE"
        );
        // a change creates MiSTer.ini from the example, without a backup
        select(&env, &gui, "VIDEO OUTPUT");
        let group = wait_for_menu("VIDEO OUTPUT");
        assert_eq!(value(&group, "VSYNC_ADJUST"), "AUTO");
        select_row(&group, "VSYNC_ADJUST");
        env.press(KEY_RIGHT);
        back(&env);
        back(&env);
        pump_until(|| window::get_gui_stack_size() == 1);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("MiSTer.ini")).unwrap(),
            example.replace("vsync_adjust=1", "vsync_adjust=2")
        );
        assert!(!dir.path().join("MiSTer.ini.bak").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join(ini::EXAMPLE_INI_NAME)).unwrap(),
            example
        );

        // now it exists: named, the same unknown options are the file's
        let gui = opened(Arc::new({
            let root = dir.path().to_path_buf();
            move || root.clone()
        }));
        assert_eq!(row(&gui, "INI FILE")[1..], ["MiSTer.ini"]);
        assert_eq!(
            row(&gui, "OPTIONS MAIN_MISTER IGNORES")[1],
            "UNKNOWN TO THIS MAIN_MISTER: A TYPO, OR AN OPTION OF ANOTHER RELEASE\n\
             VRR_MIN_FRAMERATE, VRR_MAX_FRAMERATE"
        );
        back(&env);
    }

    /// The menu opens on the INI Main reads, and says when Main reads
    /// another one.
    #[test]
    fn the_ini_in_effect_is_named() {
        let env = Env::new();
        let (dir, root) = root_with(INI);
        std::fs::write(
            dir.path().join("MiSTer_crt.ini"),
            "[MiSTer]\nvideo_info=1\n",
        )
        .unwrap();
        // Main reads MiSTer_crt.ini (alternative 1): opened on it
        let gui = opened_in(root.clone(), 1);
        assert_eq!(row(&gui, "INI FILE")[1..], ["MiSTer_crt.ini"]);
        // switched to MiSTer.ini: Main still reads MiSTer_crt.ini
        select(&env, &gui, "INI FILE");
        let files = wait_for_menu("INI FILE");
        select(&env, &files, "MiSTer.ini");
        pump_until(|| value(&gui, "INI FILE") == "MiSTer.ini");
        assert_eq!(
            row(&gui, "INI FILE")[1],
            "MAIN_MISTER USES MISTER_CRT.INI (CHOSEN IN ITS MENU)"
        );
        back(&env);
        pump_until(|| window::get_gui_stack_size() == 1);
        // Main's alternative 2 is gone: it runs on its defaults
        let gui = opened_in(root, 2);
        assert_eq!(
            row(&gui, "INI FILE")[1..],
            [
                "MAIN_MISTER USES ITS DEFAULTS (ITS INI FILE IS GONE)",
                "MiSTer.ini"
            ]
        );
        back(&env);
    }

    #[test]
    fn named_choices_are_mains_values() {
        // Main's values (cfg.cpp, video.cpp at afb917f), in its order
        let values = |name: &str| -> Vec<&str> {
            let (_, choices) = NAMED_CHOICES.iter().find(|(n, _)| *n == name).unwrap();
            choices.iter().map(|(_, v)| *v).collect()
        };
        assert_eq!(values("vsync_adjust"), ["0", "1", "2"]);
        assert_eq!(values("vscale_mode"), ["0", "1", "2", "3", "4", "5"]);
        assert_eq!(values("vrr_mode"), ["0", "1", "2", "3", "4"]);
        assert_eq!(values("hdr"), ["0", "1", "2"]);
        assert_eq!(values("hdmi_limited"), ["0", "1", "2"]);
        assert_eq!(values("ntsc_mode"), ["0", "1", "2"]);
        assert_eq!(values("direct_video"), ["0", "1", "2"]);
        assert_eq!(values("dvi_mode"), ["0", "1"]);
        assert_eq!(
            values("vga_mode"),
            ["rgb", "ypbpr", "svideo", "cvbs", "subcarrier"]
        );
        // every named value is valid in the INI
        for (name, choices) in NAMED_CHOICES {
            for (_, v) in *choices {
                ini::validate(name, v).unwrap();
            }
        }
    }

    #[test]
    fn editors_follow_the_option_types() {
        let opt = |name: &'static str| MenuOption {
            group: OptionGroup::Expert,
            name,
            read_only: false,
        };
        assert_eq!(
            editor(&opt("hdmi_game_mode")),
            Editor::Choices(vec![("OFF".into(), "0".into()), ("ON".into(), "1".into())])
        );
        assert_eq!(
            editor(&opt("vfilter_default")),
            Editor::Files(FileKind::Filters)
        );
        assert_eq!(editor(&opt("video_mode")), Editor::Text { list: false });
        assert_eq!(
            editor(&opt("video_brightness")),
            Editor::Text { list: false }
        );
        assert!(matches!(editor(&opt("reset_combo")), Editor::Choices(c) if c.len() == 4));
        assert_eq!(
            editor(&opt("player_1_controller")),
            Editor::Text { list: true }
        );
        assert_eq!(
            editor(&MenuOption {
                read_only: true,
                ..opt("fb_terminal")
            }),
            Editor::ReadOnly
        );
    }

    #[test]
    fn groups_show_the_values_and_where_else_they_are_set() {
        let env = Env::new();
        let (_dir, root) = root_with(INI);
        let gui = opened(root);
        assert_eq!(value(&gui, "INI FILE"), "MiSTer.ini");
        assert_eq!(value(&gui, "SETTINGS FOR"), "ALL CORES");
        select(&env, &gui, "VIDEO OUTPUT");
        let group = wait_for_menu("VIDEO OUTPUT");
        assert_eq!(value(&group, "VIDEO_MODE"), "0");
        assert_eq!(value(&group, "VSYNC_ADJUST"), "AUTO");
        assert_eq!(row(&group, "VSYNC_ADJUST")[1], "ALSO SET FOR SNES");
        assert_eq!(value(&group, "VRR_MODE"), "DEFAULT");
        back(&env);
        back(&env);
        // nothing changed: nothing written
        assert!(!_dir.path().join("MiSTer.ini.bak").exists());
    }

    #[test]
    fn edits_are_saved_on_close_without_reformatting() {
        let env = Env::new();
        let (dir, root) = root_with(INI);
        let gui = opened(root);
        select(&env, &gui, "VIDEO OUTPUT");
        let group = wait_for_menu("VIDEO OUTPUT");

        // a choice: RIGHT moves VSYNC_ADJUST from AUTO to LOW LATENCY
        select_row(&group, "VSYNC_ADJUST");
        env.press(KEY_RIGHT);
        // DEFAULT for VRR_MODE stays; VIDEO_MODE through the editor
        type_next("1920,1080,60");
        select(&env, &group, "VIDEO_MODE");
        assert_eq!(value(&group, "VIDEO_MODE"), "1920,1080,60");
        // a value Main would not read back is refused
        type_next("bad;value");
        select(&env, &group, "VIDEO_MODE");
        assert!(top_message().is_some());
        press_button("OK");
        back(&env);
        back(&env);
        // the save ran: only the view controller stand-in is left
        pump_until(|| window::get_gui_stack_size() == 1);
        let text = std::fs::read_to_string(dir.path().join("MiSTer.ini")).unwrap();
        assert_eq!(
            text,
            "[MiSTer]\nvideo_mode=1920,1080,60 ; comment\nvsync_adjust=2\n;vrr_mode=0\n\n[SNES]\nvsync_adjust=2\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("MiSTer.ini.bak")).unwrap(),
            INI
        );
    }

    #[test]
    fn a_core_section_gets_its_own_values() {
        let env = Env::new();
        let (dir, root) = root_with(INI);
        let gui = opened(root);
        select(&env, &gui, "SETTINGS FOR");
        let sections = wait_for_menu("SETTINGS FOR");
        assert_eq!(labels(&sections), ["ALL CORES", "SNES", "ANOTHER CORE..."]);
        type_next("NES");
        select(&env, &sections, "ANOTHER CORE...");
        pump_until(|| value(&gui, "SETTINGS FOR") == "NES");
        select(&env, &gui, "VIDEO OUTPUT");
        let group = wait_for_menu("VIDEO OUTPUT");
        assert_eq!(row(&group, "VSYNC_ADJUST")[1], "ALL CORES: 1");
        assert_eq!(value(&group, "VSYNC_ADJUST"), "AS FOR ALL CORES");
        select_row(&group, "VSYNC_ADJUST");
        env.press(KEY_RIGHT);
        back(&env);
        back(&env);
        // the save ran: only the view controller stand-in is left
        pump_until(|| window::get_gui_stack_size() == 1);
        let text = std::fs::read_to_string(dir.path().join("MiSTer.ini")).unwrap();
        assert!(
            text.ends_with("[SNES]\nvsync_adjust=2\n\n[NES]\nvsync_adjust=0\n"),
            "{text}"
        );
    }

    #[test]
    fn a_conflict_offers_to_apply_the_changes_again() {
        let env = Env::new();
        let (dir, root) = root_with(INI);
        let gui = opened(root);
        select(&env, &gui, "VIDEO OUTPUT");
        let group = wait_for_menu("VIDEO OUTPUT");
        select_row(&group, "VSYNC_ADJUST");
        env.press(KEY_RIGHT);
        back(&env);
        // another program edits the file meanwhile
        std::fs::write(
            dir.path().join("MiSTer.ini"),
            format!("{INI}[NES]\nhdr=1\n"),
        )
        .unwrap();
        back(&env);
        pump_until(|| top_message().is_some_and(|m| m.contains("CHANGED BY ANOTHER PROGRAM")));
        press_button("APPLY");
        // the save ran: only the view controller stand-in is left
        pump_until(|| window::get_gui_stack_size() == 1);
        let text = std::fs::read_to_string(dir.path().join("MiSTer.ini")).unwrap();
        assert!(text.contains("vsync_adjust=2\n;vrr_mode") && text.ends_with("[NES]\nhdr=1\n"));
    }

    #[test]
    fn file_options_list_the_files() {
        let env = Env::new();
        let (_dir, root) = root_with(INI);
        let gui = opened(root);
        select(&env, &gui, "PICTURE");
        let group = wait_for_menu("PICTURE");
        let comp = row_component(&group, "VFILTER_DEFAULT");
        let names: Vec<String> = comp
            .borrow()
            .as_any()
            .downcast_ref::<OptionListComponent<String>>()
            .unwrap()
            .names()
            .map(str::to_owned)
            .collect();
        assert_eq!(names, ["DEFAULT", "Scanlines/Light.txt", "Sharp.txt"]);
        back(&env);
        back(&env);
    }

    /// Moves the cursor to `label` without pressing anything.
    fn select_row(gui: &crate::core::gui_component::ComponentRef, label: &str) {
        let index = labels(gui).iter().position(|l| l == label).unwrap();
        let b = gui.borrow();
        let s = b.as_any().downcast_ref::<GuiSettings>().unwrap();
        let list = s.menu().borrow().list().clone();
        list.borrow_mut().set_cursor_to_row(index as i32, true);
    }
}
