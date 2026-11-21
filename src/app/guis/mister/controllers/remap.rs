//! BUTTON/KEY REMAP of a pad (not part of ES): Main_MiSTer's OSD
//! "Button/Key remap" and its "Advanced" list, made from MiSTerStation's
//! menus in the style of Batocera's PAD TO KEYBOARD CONFIGURATION, so the
//! user never opens Main's OSD for it. Main's file and rules:
//! [`advanced`](crate::app::mister::system::input_map::advanced) and
//! `docs/porting/mister-system-input.md` ("Advanced button maps").
//!
//! * The core: MAIN MENU (Main's menu core, `advanced_input_<id>_v1.map`),
//!   a core already named in a mapping file of `config/inputs/` (the names
//!   Main gives cores, which only a running core tells), or OTHER CORE (the
//!   name typed, as `/tmp/CORENAME` shows it).
//! * The remaps: one row per entry, its inputs and what it sends; A edits
//!   it. NEW REMAP (a connected pad, fewer than 32 entries), CLEAR ALL
//!   REMAPS (Main's "Clear": the file is removed when saved).
//! * A remap: INPUTS (up to four of the pad's buttons held together,
//!   captured from the pad), OUTPUTS (keyboard keys picked from a list or
//!   pressed on a keyboard, or buttons of the same pad), CORE BUTTONS (the
//!   core's d-pad and buttons, by their order in the core), AUTOFIRE
//!   (Main's rates, from `autofire_rates`), DELETE. Leaving it stores it
//!   the way Main's "Done" does (`input_advanced_save_entry`).
//! * Leaving the list with changes asks whether to save (Batocera's
//!   editor); yes writes the file Main reads when the core starts.
//!
//! Free when unused: nothing is read until the entry is selected; then
//! Main's root, its INI and one listing of `config/inputs/` and
//! `config/`, and the one map file, on the busy popup's thread; written
//! only when the user saves.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::{Ctx, key_name, main_ini, push};
use crate::app::guis::gui_settings::GuiSettings;
use crate::app::guis::mister::live;
use crate::app::guis::mister::system_screen::{self, Loaded};
use crate::app::mister::system::input_map::advanced::{
    self, AdvancedEntry, AdvancedMap, AdvancedSource, LAST_KEY_CODE, MAX_CODES, SaveOutcome,
};
use crate::app::mister::system::input_map::convert::Device;
use crate::app::mister::system::input_map::{MainCode, MapFiles};
use crate::core::backend::evdev::DeviceCaps;
use crate::core::backend::keycodes::{get_scancode_name, keycode_from_linux, scancode_from_linux};
use crate::core::gui_component::{GuiComponent, GuiComponentBase};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::help_prompt::HelpPrompt;
use crate::core::input_config::{DEVICE_KEYBOARD, Input, InputConfig, InputType};
use crate::core::locale::{self, tr};
use crate::core::math::Transform;
use crate::core::utils::string_util::to_upper;
use crate::core::window;

/// A connected pad: its ES configuration and evdev capabilities (what
/// gives Main's codes of its inputs).
#[derive(Clone)]
pub(crate) struct PadDevice {
    pub config: Rc<InputConfig>,
    pub caps: DeviceCaps,
}

/// What the remap editor works on.
struct Target {
    /// The pad's name.
    pad: String,
    /// Its id in Main's file names.
    id: String,
    /// `None`: Main's menu core.
    core: Option<String>,
    files: MapFiles,
    device: Option<PadDevice>,
    /// Main's autofire rate names (index 0: disabled).
    autofire: Vec<String>,
}

impl Target {
    fn core_label(&self) -> String {
        self.core
            .clone()
            .unwrap_or_else(|| tr("MAIN MENU").to_owned())
    }
}

/// What opening BUTTON/KEY REMAP reads (background thread).
struct Setup {
    files: MapFiles,
    cores: Vec<String>,
    autofire: Vec<String>,
}

/// The BUTTON/KEY REMAP entry of a pad's menu: reads Main's root, its
/// autofire rates and the cores named in the mapping files, then asks
/// for the core.
pub(super) fn open(ctx: &Rc<Ctx>, pad: &str, id: &str, device: Option<PadDevice>) {
    let main = ctx.backend.files.clone();
    let (pad, id) = (pad.to_owned(), id.to_owned());
    system_screen::busy(
        tr(system_screen::LOADING),
        move || {
            let root = main.main_root();
            let files = MapFiles::new(&root);
            let cores = files.mapped_cores().unwrap_or_else(|e| {
                log::warn!("MiSTer: cannot list the mapping files: {e}");
                Vec::new()
            });
            let rates =
                main_ini(&main.roots).and_then(|c| c.str("AUTOFIRE_RATES").map(str::to_owned));
            Setup {
                files,
                cores,
                autofire: advanced::autofire_rate_names(rates.as_deref()),
            }
        },
        move |setup: Setup| pick_core(pad.clone(), id.clone(), device.clone(), setup),
    );
}

/// The value of OTHER CORE in the core list.
const OTHER_CORE: &str = "\u{1}other";
/// The value of MAIN MENU in the core list.
const MENU: &str = "\u{1}menu";

fn pick_core(pad: String, id: String, device: Option<PadDevice>, setup: Setup) {
    let mut choices = vec![(tr("MAIN MENU").to_owned(), MENU.to_owned())];
    choices.extend(setup.cores.iter().map(|c| (c.clone(), c.clone())));
    choices.push((tr("OTHER CORE...").to_owned(), OTHER_CORE.to_owned()));
    let setup = Rc::new(setup);
    system_screen::pick(tr("CORE"), choices, "", move |choice| {
        let open = {
            let (pad, id, device, setup) = (pad.clone(), id.clone(), device.clone(), setup.clone());
            move |core: Option<String>| {
                open_editor(Rc::new(Target {
                    pad: pad.clone(),
                    id: id.clone(),
                    core,
                    files: setup.files.clone(),
                    device: device.clone(),
                    autofire: setup.autofire.clone(),
                }));
            }
        };
        match choice.as_str() {
            MENU => open(None),
            OTHER_CORE => system_screen::edit_text(tr("CORE NAME"), "", move |name| {
                let name = name.trim();
                if valid_core_name(name) {
                    open(Some(name.to_owned()));
                } else if !name.is_empty() {
                    live::message(tr("A CORE NAME CANNOT CONTAIN '/' OR START WITH '.'"));
                }
            }),
            core => open(Some(core.to_owned())),
        }
    });
}

/// Whether a typed core name can name a file in `config/inputs/` (Main
/// takes it from the core, at most 31 bytes).
pub(crate) fn valid_core_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 31
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && name != advanced::MENU_CORE
}

// ---------------------------------------------------------------------------
// The list
// ---------------------------------------------------------------------------

/// The open list.
struct ListEdit {
    target: Rc<Target>,
    /// What the file holds (or what Main converts from the jk map).
    saved: AdvancedMap,
    map: AdvancedMap,
    source: AdvancedSource,
    /// CLEAR ALL REMAPS was chosen: remove the file rather than write it.
    cleared: bool,
}

type ListScreen = Loaded<AdvancedMap>;

fn open_editor(target: Rc<Target>) {
    let (files, core, id) = (target.files.clone(), target.core.clone(), target.id.clone());
    system_screen::busy(
        tr(system_screen::LOADING),
        move || {
            files
                .load_advanced(core.as_deref(), &id)
                .map_err(|e| e.to_string())
        },
        move |loaded| match loaded {
            Ok((map, source)) => show_list(&target, &map, source),
            // an unreadable file is not edited (saving would replace it)
            Err(e) => live::message_fmt(tr("THE REMAPS COULD NOT BE READ:\n{}"), &e),
        },
    );
}

fn show_list(target: &Rc<Target>, map: &AdvancedMap, source: AdvancedSource) {
    let edit = Rc::new(RefCell::new(ListEdit {
        target: target.clone(),
        saved: *map,
        map: *map,
        source,
        cleared: false,
    }));
    let (files, core, id) = (target.files.clone(), target.core.clone(), target.id.clone());
    Loaded::open_with(
        tr("BUTTON/KEY REMAP"),
        *map,
        move || {
            files
                .load_advanced(core.as_deref(), &id)
                .map(|(m, _)| m)
                .unwrap_or_default()
        },
        move |s, map, screen| build_list(s, &edit, &map, screen),
    );
}

fn build_list(
    s: &mut GuiSettings,
    edit: &Rc<RefCell<ListEdit>>,
    map: &AdvancedMap,
    screen: &ListScreen,
) {
    let target = edit.borrow().target.clone();
    s.set_subtitle(&format!("{} - {}", target.pad, target.core_label()));
    let names = Names::new(target.device.as_ref());
    if matches!(edit.borrow().source, AdvancedSource::JoyKey(_)) && !edit.borrow().cleared {
        system_screen::add_info(
            s,
            tr("FROM THE OLD JOYSTICK-TO-KEYBOARD MAP"),
            tr("SAVING WRITES THEM AS REMAPS"),
            "",
        );
    }
    s.add_group(tr("REMAPS"));
    if map.is_empty() {
        s.add_entry(tr("NO REMAP"), false, None, false, false);
    }
    for (i, entry) in map.entries().iter().enumerate() {
        let (edit, screen) = (edit.clone(), screen.clone());
        let entry = *entry;
        system_screen::add_action(
            s,
            &names.inputs(&entry),
            &names.sends(&entry, &target.autofire),
            "",
            move || open_entry(&edit, &screen, Some(i), entry),
        );
    }

    s.add_group(tr("ACTIONS"));
    if target.device.is_none() {
        system_screen::add_info(s, tr("CONNECT THE CONTROLLER TO ADD REMAPS"), "", "");
    } else if map.is_full() {
        system_screen::add_info(s, tr("NO MORE REMAPS (32 AT MOST)"), "", "");
    } else {
        let (edit, screen) = (edit.clone(), screen.clone());
        system_screen::add_action(s, tr("NEW REMAP"), "", "", move || {
            open_entry(&edit, &screen, None, AdvancedEntry::default());
        });
    }
    let has_file = matches!(edit.borrow().source, AdvancedSource::File(_));
    if !map.is_empty() || (has_file && !edit.borrow().cleared) {
        let (edit, screen) = (edit.clone(), screen.clone());
        let label = locale::fmt(
            tr("CLEAR EVERY REMAP OF '{}' FOR {}?"),
            &[&target.pad, &target.core_label()],
        );
        system_screen::add_action(s, tr("CLEAR ALL REMAPS"), "", "", move || {
            let (edit, screen) = (edit.clone(), screen.clone());
            live::confirm(&label, move || {
                let mut e = edit.borrow_mut();
                e.map = AdvancedMap::default();
                e.cleared = true;
                drop(e);
                screen.show(AdvancedMap::default());
            });
        });
    }

    // leaving the list with changes asks whether to save them
    let edit = edit.clone();
    s.add_save_func(move || {
        let (changed, map, cleared, target) = {
            let e = edit.borrow();
            let changed =
                e.map != e.saved || (e.cleared && matches!(e.source, AdvancedSource::File(_)));
            (changed, e.map, e.cleared, e.target.clone())
        };
        if !changed {
            return;
        }
        let edit = edit.clone();
        system_screen::confirm(tr("SAVE THE CHANGES?"), tr("YES"), tr("NO"), move || {
            {
                let mut e = edit.borrow_mut();
                e.saved = map;
                e.source = AdvancedSource::None;
            }
            save(&target, &map, cleared);
        });
    });
}

/// Writes the map (Main's leaving of its list), or removes the file when
/// the user cleared everything and added nothing after (Main's "Clear").
fn save(target: &Rc<Target>, map: &AdvancedMap, cleared: bool) {
    let (files, core, id) = (target.files.clone(), target.core.clone(), target.id.clone());
    let map = *map;
    system_screen::busy(
        tr("SAVING..."),
        move || {
            let core = core.as_deref();
            if cleared && map.is_empty() {
                files.delete_advanced(core, &id).map(|_| ())
            } else {
                files.save_advanced(core, &id, &map).map(|path| {
                    log::info!("Saved Main_MiSTer's advanced map {}", path.display());
                })
            }
            .map_err(|e| e.to_string())
        },
        |r| match r {
            Ok(()) => live::toast(tr("REMAPS SAVED")),
            Err(e) => live::message_fmt(tr("THE REMAPS COULD NOT BE SAVED:\n{}"), &e),
        },
    );
}

// ---------------------------------------------------------------------------
// A remap
// ---------------------------------------------------------------------------

type EntryScreen = Loaded<AdvancedEntry>;

/// The remap being edited.
struct EntryEdit {
    entry: AdvancedEntry,
    /// DELETE was chosen: nothing to store.
    deleted: bool,
}

fn open_entry(
    list: &Rc<RefCell<ListEdit>>,
    list_screen: &ListScreen,
    index: Option<usize>,
    entry: AdvancedEntry,
) {
    let edit = Rc::new(RefCell::new(EntryEdit {
        entry,
        deleted: false,
    }));
    let title = if index.is_some() {
        tr("EDIT REMAP")
    } else {
        tr("NEW REMAP")
    };
    let (list, list_screen) = (list.clone(), list_screen.clone());
    Loaded::open_with(
        title,
        entry,
        move || entry,
        move |s, entry, screen| build_entry(s, &list, &list_screen, &edit, index, entry, screen),
    );
}

fn build_entry(
    s: &mut GuiSettings,
    list: &Rc<RefCell<ListEdit>>,
    list_screen: &ListScreen,
    edit: &Rc<RefCell<EntryEdit>>,
    index: Option<usize>,
    entry: AdvancedEntry,
    screen: &EntryScreen,
) {
    let target = list.borrow().target.clone();
    s.set_subtitle(&format!("{} - {}", target.pad, target.core_label()));
    let names = Names::new(target.device.as_ref());
    let none = tr("NONE");
    let or_none = |t: String| if t.is_empty() { none.to_owned() } else { t };

    // INPUTS: captured from the pad
    {
        let (edit, screen, target) = (edit.clone(), screen.clone(), target.clone());
        system_screen::add_action(
            s,
            tr("INPUTS"),
            tr("UP TO 4 BUTTONS HELD TOGETHER ON THE CONTROLLER"),
            &or_none(names.list(entry.input_codes)),
            move || {
                let Some(device) = target.device.clone() else {
                    live::message(tr("CONNECT THE CONTROLLER TO CHANGE ITS INPUTS"));
                    return;
                };
                let (edit, screen) = (edit.clone(), screen.clone());
                capture(&device, false, &target.pad, move |codes| {
                    let entry = {
                        let mut e = edit.borrow_mut();
                        e.entry.set_inputs(&codes);
                        e.entry
                    };
                    screen.show(entry);
                });
            },
        );
    }

    // OUTPUTS: keys, or buttons of the same pad
    {
        let (edit, screen, target) = (edit.clone(), screen.clone(), target.clone());
        system_screen::add_action(
            s,
            tr("SENDS"),
            tr("KEYBOARD KEYS OR BUTTONS OF THE SAME CONTROLLER"),
            &or_none(names.list(entry.output_codes)),
            move || open_outputs(&edit, &screen, &target),
        );
    }

    // CORE BUTTONS: a keyboard's remap sends keys only (Main greys it out
    // without a keyboard-to-joystick emulation, which only the running
    // core has)
    if !entry.is_keyboard_input() {
        let (edit, screen) = (edit.clone(), screen.clone());
        system_screen::add_action(
            s,
            tr("CORE BUTTONS"),
            tr("THE CORE'S D-PAD AND BUTTONS, IN THE CORE'S ORDER"),
            &or_none(core_buttons_text(&entry)),
            move || open_core_buttons(&edit, &screen),
        );
    }

    add_autofire(s, &target, edit, &entry, screen);

    if index.is_some() {
        let (edit, screen) = (edit.clone(), screen.clone());
        system_screen::add_action(s, tr("DELETE"), "", "", move || {
            edit.borrow_mut().deleted = true;
            // the menu handles this event: close it right after
            let screen = screen.clone();
            window::defer(move || {
                if let Some(gui) = screen.gui() {
                    gui.borrow().close();
                }
            });
        });
    }

    store_on_leave(s, list, list_screen, edit, index);
}

/// AUTOFIRE: one of Main's rates for the remap.
fn add_autofire(
    s: &mut GuiSettings,
    target: &Target,
    edit: &Rc<RefCell<EntryEdit>>,
    entry: &AdvancedEntry,
    screen: &EntryScreen,
) {
    let (edit, screen) = (edit.clone(), screen.clone());
    let rates = target.autofire.clone();
    system_screen::add_action(
        s,
        tr("AUTOFIRE"),
        "",
        &to_upper(&autofire_name(&rates, entry.autofire_idx)),
        move || {
            let current = edit.borrow().entry.autofire_idx.to_string();
            let choices = rates
                .iter()
                .enumerate()
                .map(|(i, name)| (to_upper(name), i.to_string()))
                .collect();
            let (edit, screen) = (edit.clone(), screen.clone());
            system_screen::pick(tr("AUTOFIRE"), choices, &current, move |v| {
                let Ok(idx) = v.parse::<i32>() else { return };
                let entry = {
                    let mut e = edit.borrow_mut();
                    e.entry.autofire_idx = idx;
                    e.entry
                };
                screen.show(entry);
            });
        },
    );
}

/// Leaving a remap stores it in the list (Main's Done / back).
fn store_on_leave(
    s: &mut GuiSettings,
    list: &Rc<RefCell<ListEdit>>,
    list_screen: &ListScreen,
    edit: &Rc<RefCell<EntryEdit>>,
    index: Option<usize>,
) {
    let (list, list_screen, edit) = (list.clone(), list_screen.clone(), edit.clone());
    s.add_save_func(move || {
        let (entry, deleted) = {
            let e = edit.borrow();
            (e.entry, e.deleted)
        };
        let map = {
            let mut l = list.borrow_mut();
            let outcome = if deleted {
                if let Some(i) = index {
                    l.map.delete(i);
                }
                SaveOutcome::Removed
            } else {
                l.map.save_entry(index, entry)
            };
            match outcome {
                SaveOutcome::Full => live::message(tr("NO MORE REMAPS (32 AT MOST)")),
                SaveOutcome::Removed
                    if !deleted && index.is_none() && entry != AdvancedEntry::default() =>
                {
                    live::toast(tr("INCOMPLETE REMAP NOT ADDED"));
                }
                _ => {}
            }
            l.map
        };
        list_screen.show(map);
    });
}

/// SENDS: what a remap sends.
fn open_outputs(edit: &Rc<RefCell<EntryEdit>>, screen: &EntryScreen, target: &Rc<Target>) {
    let mut s = GuiSettings::new(tr("SENDS"));
    let id = GuiComponent::id(&s);
    let entry = edit.borrow().entry;
    let keyboard_only = entry.is_keyboard_input();
    let count = advanced::codes(&entry.output_codes).count();
    if let Some(device) = target.device.clone() {
        let (edit, screen, pad) = (edit.clone(), screen.clone(), target.pad.clone());
        let label = if keyboard_only {
            tr("PRESS KEYS ON A KEYBOARD")
        } else {
            tr("PRESS BUTTONS OR KEYS")
        };
        system_screen::add_action(&mut s, label, "", "", move || {
            window::remove_gui(id);
            let (edit, screen) = (edit.clone(), screen.clone());
            capture(&device, true, &pad, move |codes| {
                let entry = {
                    let mut e = edit.borrow_mut();
                    e.entry.set_outputs(&codes);
                    e.entry
                };
                screen.show(entry);
            });
        });
    }
    if count < MAX_CODES {
        let (edit, screen) = (edit.clone(), screen.clone());
        system_screen::add_action(&mut s, tr("ADD A KEYBOARD KEY"), "", "", move || {
            window::remove_gui(id);
            let (edit, screen) = (edit.clone(), screen.clone());
            system_screen::pick(tr("KEY"), key_choices(), "", move |key| {
                let Ok(key) = key.parse::<u16>() else { return };
                let entry = {
                    let mut e = edit.borrow_mut();
                    let mut codes: Vec<u16> = advanced::codes(&e.entry.output_codes).collect();
                    codes.push(key);
                    e.entry.set_outputs(&codes);
                    e.entry
                };
                screen.show(entry);
            });
        });
    }
    if count > 0 {
        let (edit, screen) = (edit.clone(), screen.clone());
        system_screen::add_action(&mut s, tr("CLEAR"), "", "", move || {
            window::remove_gui(id);
            let entry = {
                let mut e = edit.borrow_mut();
                e.entry.set_outputs(&[]);
                e.entry
            };
            screen.show(entry);
        });
    }
    push(s);
}

/// The keys a remap can send: every evdev key code below 256 with a name.
fn key_choices() -> Vec<(String, String)> {
    (1..=255u8)
        .filter(|&c| !get_scancode_name(scancode_from_linux(u32::from(c))).is_empty())
        .map(|c| (key_name(c), c.to_string()))
        .collect()
}

/// The core buttons a remap can press: the d-pad, then the core's 28
/// buttons (Main's names come from the running core; offline they are
/// numbered in the core's order, as Main's OSD does for unnamed ones).
fn core_button_name(index: usize) -> String {
    match index {
        0 => tr("RIGHT").to_owned(),
        1 => tr("LEFT").to_owned(),
        2 => tr("DOWN").to_owned(),
        3 => tr("UP").to_owned(),
        n => locale::fmt(tr("BUTTON {}"), &[&(n - 3)]),
    }
}

fn core_buttons_text(entry: &AdvancedEntry) -> String {
    entry
        .core_buttons()
        .map(core_button_name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// CORE BUTTONS: A toggles a button (Main's list with `*`).
fn open_core_buttons(edit: &Rc<RefCell<EntryEdit>>, entry_screen: &EntryScreen) {
    let mask = edit.borrow().entry.button_mask;
    let (edit, entry_screen) = (edit.clone(), entry_screen.clone());
    let closing = Rc::new(Cell::new(false));
    Loaded::open_with(
        tr("CORE BUTTONS"),
        mask,
        move || mask,
        move |s, mask, screen| {
            for i in 0..32usize {
                let on = mask & (1 << i) != 0;
                let (edit, screen) = (edit.clone(), screen.clone());
                let value = if on { tr("ON") } else { tr("OFF") };
                system_screen::add_action(s, &core_button_name(i), "", value, move || {
                    let mask = {
                        let mut e = edit.borrow_mut();
                        e.entry.button_mask ^= 1 << i;
                        e.entry.button_mask
                    };
                    screen.show(mask);
                });
            }
            let (edit, entry_screen, closing) =
                (edit.clone(), entry_screen.clone(), closing.clone());
            s.add_save_func(move || {
                if !closing.replace(true) {
                    entry_screen.show(edit.borrow().entry);
                }
            });
        },
    );
}

/// The name of autofire rate `idx` (Main's `get_autofire_rate_hz`: past
/// the rates, "disabled").
fn autofire_name(rates: &[String], idx: i32) -> String {
    usize::try_from(idx)
        .ok()
        .filter(|&i| i > 0)
        .and_then(|i| rates.get(i))
        .cloned()
        .unwrap_or_else(|| "disabled".to_owned())
}

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// Names Main's codes for the rows: keyboard keys by their key name, the
/// pad's inputs by their ES name when the pad is connected and configured,
/// else by their evdev name.
pub(crate) struct Names<'a> {
    device: Option<(Device<'a>, &'a InputConfig)>,
}

impl<'a> Names<'a> {
    pub(crate) fn new(device: Option<&'a PadDevice>) -> Self {
        Self {
            device: device.map(|d| (Device::new(&d.caps), d.config.as_ref())),
        }
    }

    pub(crate) fn code(&self, code: u16) -> String {
        if let Ok(key) = u8::try_from(code) {
            return key_name(key);
        }
        let Some(main) = MainCode::decode(code) else {
            return format!("0x{code:X}");
        };
        if code > LAST_KEY_CODE
            && let Some((device, config)) = &self.device
            && let Some(input) = device.es_input(main, config.get_device_id())
            && let Some(name) = config.get_mapped_to(input).into_iter().next()
        {
            return es_input_name(&name);
        }
        evdev_name(main)
    }

    /// A code list, `" + "`-joined.
    pub(crate) fn list(&self, codes: [u16; MAX_CODES]) -> String {
        advanced::codes(&codes)
            .map(|c| self.code(c))
            .collect::<Vec<_>>()
            .join(" + ")
    }

    /// A remap's row label: its inputs.
    fn inputs(&self, entry: &AdvancedEntry) -> String {
        self.list(entry.input_codes)
    }

    /// A remap's description: what it sends, the core buttons, autofire.
    fn sends(&self, entry: &AdvancedEntry, rates: &[String]) -> String {
        let mut parts = Vec::new();
        let outputs = self.list(entry.output_codes);
        if !outputs.is_empty() {
            parts.push(outputs);
        }
        if entry.button_mask != 0 {
            parts.push(locale::fmt(tr("CORE: {}"), &[&core_buttons_text(entry)]));
        }
        if entry.autofire_idx > 0 {
            parts.push(locale::fmt(
                tr("AUTOFIRE {}"),
                &[&to_upper(&autofire_name(rates, entry.autofire_idx))],
            ));
        }
        format!("-> {}", parts.join(", "))
    }
}

/// An ES input name as the rows show it.
fn es_input_name(name: &str) -> String {
    let shown = match name {
        "up" => "D-PAD UP",
        "down" => "D-PAD DOWN",
        "left" => "D-PAD LEFT",
        "right" => "D-PAD RIGHT",
        "leftshoulder" | "pageup" => "L1",
        "rightshoulder" | "pagedown" => "R1",
        "lefttrigger" => "L2",
        "righttrigger" => "R2",
        "leftthumb" => "L3",
        "rightthumb" => "R3",
        "leftanalogup" => "LEFT STICK UP",
        "leftanalogdown" => "LEFT STICK DOWN",
        "leftanalogleft" => "LEFT STICK LEFT",
        "leftanalogright" => "LEFT STICK RIGHT",
        "rightanalogup" => "RIGHT STICK UP",
        "rightanalogdown" => "RIGHT STICK DOWN",
        "rightanalogleft" => "RIGHT STICK LEFT",
        "rightanalogright" => "RIGHT STICK RIGHT",
        "hotkeyenable" => "HOTKEY",
        other => return to_upper(other),
    };
    shown.to_owned()
}

/// The evdev name of a code (a pad not connected or an input ES does not
/// use).
fn evdev_name(code: MainCode) -> String {
    const BUTTONS: [&str; 16] = [
        "SOUTH", "EAST", "C", "NORTH", "WEST", "Z", "TL", "TR", "TL2", "TR2", "SELECT", "START",
        "MODE", "THUMBL", "THUMBR", "",
    ];
    const HATS: [&str; 4] = ["LEFT", "RIGHT", "UP", "DOWN"];
    match code {
        MainCode::Key(c @ 0x130..=0x13e) => BUTTONS[usize::from(c - 0x130)].to_owned(),
        MainCode::Key(c @ 0x100..=0x109) => locale::fmt(tr("BUTTON {}"), &[&(c - 0x100)]),
        MainCode::Key(0x220) => tr("D-PAD UP").to_owned(),
        MainCode::Key(0x221) => tr("D-PAD DOWN").to_owned(),
        MainCode::Key(0x222) => tr("D-PAD LEFT").to_owned(),
        MainCode::Key(0x223) => tr("D-PAD RIGHT").to_owned(),
        MainCode::Key(c) => format!("BTN 0x{c:X}"),
        MainCode::AxisMin(a) | MainCode::AxisMax(a) => {
            let max = matches!(code, MainCode::AxisMax(_));
            if (0x10..=0x17).contains(&a) {
                let hat = (a - 0x10) / 2;
                let dir = HATS[usize::from((a - 0x10) % 2 * 2) + usize::from(max)];
                format!("HAT{hat} {dir}")
            } else {
                format!("AXIS {a}{}", if max { '+' } else { '-' })
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Capture
// ---------------------------------------------------------------------------

/// How long the capture waits for a first press.
const CAPTURE_TIMEOUT_MS: i32 = 10_000;

/// What a capture popup reports: the codes pressed (empty: cleared with
/// Escape), or nothing when cancelled.
type CaptureDone = Box<dyn FnOnce(Option<Vec<u16>>)>;

/// The capture popup (Main's "Set Hotkey" / "Press button(s)"): the codes
/// of the pad's inputs (and with `keys` of any keyboard's keys) pressed
/// together, in press order, up to four (a fifth replaces the fourth),
/// taken when the first one is released. Escape clears; another device's
/// press, or no press for ten seconds, cancels.
pub(crate) struct GuiCapture {
    msgbox: GuiMsgBox,
    device: i32,
    caps: DeviceCaps,
    keys: bool,
    codes: Vec<u16>,
    idle_ms: i32,
    done: Option<CaptureDone>,
}

impl GuiCapture {
    pub(crate) fn new(device: &PadDevice, keys: bool, pad: &str, done: CaptureDone) -> Self {
        let text = if keys {
            locale::fmt(
                tr(
                    "PRESS UP TO 4 BUTTONS ON '{}' OR KEYS ON A KEYBOARD TOGETHER, THEN RELEASE THEM.\n\
                    ESCAPE CLEARS. ANOTHER CONTROLLER CANCELS.",
                ),
                &[&pad],
            )
        } else {
            locale::fmt(
                tr(
                    "PRESS UP TO 4 BUTTONS ON '{}' TOGETHER, THEN RELEASE THEM.\n\
                    ESCAPE CLEARS. ANOTHER CONTROLLER CANCELS.",
                ),
                &[&pad],
            )
        };
        Self {
            msgbox: GuiMsgBox::new_ex(&text, tr("CANCEL"), None, "", None, "", None),
            device: device.config.get_device_id(),
            caps: device.caps.clone(),
            keys,
            codes: Vec::new(),
            idle_ms: 0,
            done: Some(done),
        }
    }

    fn finish(&mut self, result: Option<Vec<u16>>) {
        window::remove_gui(self.id());
        if let Some(done) = self.done.take() {
            done(result);
        }
    }

    /// Main's code of a press (`None`: not a code a remap holds).
    fn code_of(&self, config: &InputConfig, input: &Input) -> Option<u16> {
        if config.get_device_id() == self.device {
            return Device::new(&self.caps)
                .main_code(input)
                .ok()
                .map(MainCode::encode);
        }
        if self.keys && input.device == DEVICE_KEYBOARD && input.r#type == InputType::Key {
            return evdev_key(input.id);
        }
        None
    }

    /// Handles one event; whether the capture is over.
    pub(crate) fn handle(&mut self, config: &InputConfig, input: Input) {
        if self.done.is_none() {
            return;
        }
        let own =
            config.get_device_id() == self.device || (self.keys && input.device == DEVICE_KEYBOARD);
        if input.device == DEVICE_KEYBOARD
            && input.r#type == InputType::Key
            && evdev_key(input.id) == Some(1)
        {
            // Escape: clears (on its release, Main's rule)
            if input.value == 0 {
                self.finish(Some(Vec::new()));
            }
            return;
        }
        if !own {
            if input.value != 0 {
                self.finish(None);
            }
            return;
        }
        if input.value != 0 {
            if let Some(code) = self.code_of(config, &input)
                && !self.codes.contains(&code)
            {
                if self.codes.len() == MAX_CODES {
                    self.codes.pop();
                }
                self.codes.push(code);
                self.idle_ms = 0;
            }
        } else if !self.codes.is_empty() {
            let codes = std::mem::take(&mut self.codes);
            self.finish(Some(codes));
        }
    }
}

/// The evdev code of an SDL keycode (`None` past 255: Main sends only
/// those as keys).
fn evdev_key(keycode: i32) -> Option<u16> {
    (1..=255u16).find(|&c| keycode_from_linux(u32::from(c)) == keycode)
}

impl GuiComponent for GuiCapture {
    fn base(&self) -> &GuiComponentBase {
        GuiComponent::base(&self.msgbox)
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        GuiComponent::base_mut(&mut self.msgbox)
    }

    fn input(&mut self, config: &InputConfig, input: Input) -> bool {
        self.handle(config, input);
        true
    }

    fn update(&mut self, delta_time: i32) {
        self.msgbox.update(delta_time);
        if self.codes.is_empty() && self.done.is_some() {
            self.idle_ms += delta_time;
            if self.idle_ms >= CAPTURE_TIMEOUT_MS {
                self.finish(None);
            }
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        self.msgbox.render(parent_trans);
    }

    fn get_help_prompts(&mut self) -> Vec<HelpPrompt> {
        Vec::new()
    }
}

/// Opens the capture popup.
fn capture(device: &PadDevice, keys: bool, pad: &str, on_codes: impl Fn(Vec<u16>) + 'static) {
    push(GuiCapture::new(
        device,
        keys,
        pad,
        Box::new(move |codes| {
            if let Some(codes) = codes {
                on_codes(codes);
            }
        }),
    ));
}

#[cfg(test)]
mod tests;
