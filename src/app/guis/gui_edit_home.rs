//! PERSONAL HOME, EDIT HOME and ADD TO A PERSONAL FOLDER: the screens of
//! the personal folders (`app::personal_home`); not an ES file,
//! re-implemented from the behaviour of Degauss's Edit Home and Add to Home
//! (its README; Degauss's code is not used).
//!
//! EDIT HOME works on a copy of the organisation: nothing changes until
//! SAVE, and BACK forgets it. It lists the system view's rows, hidden ones
//! included; left and right move the selected row up and down, A opens what
//! can be done with it (move, hide or show, and for a personal folder open,
//! rename, remove). Inside a folder its entries are listed the same way.

use std::cell::RefCell;
use std::rc::Rc;

use crate::app::collection_system_manager;
use crate::app::file_data::{FileDataRef, FileType};
use crate::app::guis::gui_settings::{GuiSettings, delete_guis_above_view_controller};
use crate::app::personal_home::{self, Folder, Home, Item, MAX_DEPTH, Row, Target, TargetKind};
use crate::app::system_data::{self, SystemDataRef};
use crate::app::views::view_controller;
use crate::core::components::component_list::ComponentListRow;
use crate::core::components::menu_component::make_arrow;
use crate::core::components::menu_theme::menu_text;
use crate::core::gui_component::{self, ComponentId, GuiComponent};
use crate::core::guis::gui_msg_box::GuiMsgBox;
use crate::core::guis::gui_text_edit_popup::GuiTextEditPopup;
use crate::core::input_config::{Input, InputConfig, button_ok};
use crate::core::locale::{self, tr};
use crate::core::resources::font::Alignment;
use crate::core::window;

/// The organisation being edited.
type Draft = Rc<RefCell<Home>>;

/// PERSONAL HOME (GAME COLLECTION SETTINGS): the option and EDIT HOME.
pub fn open_settings() {
    let mut s = GuiSettings::new(tr("PERSONAL HOME"));
    s.add_switch(
        tr("PERSONAL HOME"),
        tr("Your own folders and order in the system view."),
        personal_home::SETTING,
        true,
        Some(Rc::new(|| window::defer(apply_changes))),
    );
    if personal_home::is_enabled() {
        s.add_sub_menu(tr("EDIT HOME"), open_editor);
    }
    window::push_gui(gui_component::make(s));
}

/// Shows the saved organisation: the systems listed again, the views made
/// again, from the first screen (the list shown may be gone).
pub(crate) fn apply_changes() {
    delete_guis_above_view_controller();
    collection_system_manager::update_systems_list();
    if view_controller::is_initialized() {
        let controller = view_controller::get();
        controller.go_to_start();
        controller.reload_all(false);
    }
}

/// Saves `home` and shows it.
fn save(home: Home) {
    if personal_home::save(home) {
        window::defer(apply_changes);
    } else {
        message(tr("COULD NOT SAVE THE PERSONAL HOME."));
    }
}

fn message(text: &str) {
    window::push_gui(gui_component::make(GuiMsgBox::new(text)));
}

/// EDIT HOME.
pub fn open_editor() {
    let mut home = personal_home::home();
    home.rows = shown_rows();
    open_list(&Rc::new(RefCell::new(home)), &[], 0);
}

/// The rows of the system view as they are, hidden ones included.
pub(crate) fn shown_rows() -> Vec<Row> {
    let home = personal_home::home();
    system_data::with_system_vector(|systems| {
        systems
            .iter()
            .filter(|s| !s.is_group_child_system())
            .map(|s| Row {
                system: s.get_name().to_owned(),
                hidden: home
                    .rows
                    .iter()
                    .any(|r| r.hidden && r.system == s.get_name()),
            })
            .collect()
    })
}

/// The number of entries of the list at `at` (empty: the system view).
fn count(home: &Home, at: &[usize]) -> usize {
    if at.is_empty() {
        home.rows.len()
    } else {
        home.folder(at).map_or(0, |f| f.items.len())
    }
}

/// Moves entry `i` of the list at `at` up or down; its new index.
fn shift(home: &mut Home, at: &[usize], i: usize, up: bool) -> usize {
    let to = if up { i.wrapping_sub(1) } else { i + 1 };
    if to >= count(home, at) {
        return i;
    }
    if at.is_empty() {
        home.rows.swap(i, to);
    } else if let Some(folder) = home.folder_mut(at) {
        folder.items.swap(i, to);
    }
    to
}

/// The label of a row of the system view.
fn row_label(row: &Row, home: &Home) -> String {
    let name = system_data::with_system_vector(|systems| {
        systems
            .iter()
            .find(|s| s.get_name() == row.system)
            .map(|s| s.get_full_name().to_owned())
    })
    .unwrap_or_else(|| row.system.clone());
    let mut label = name;
    if personal_index(home, &row.system).is_some() {
        label = format!("[{label}]");
    }
    if row.hidden {
        label = format!("{label} ({})", tr("HIDDEN"));
    }
    label
}

/// The personal folder shown by the system `name`.
fn personal_index(home: &Home, name: &str) -> Option<usize> {
    home.folders.iter().position(|f| f.name == name)
}

/// The list at `at`, entry `cursor` selected.
fn open_list(draft: &Draft, at: &[usize], cursor: usize) {
    let home = draft.borrow();
    let (title, labels): (String, Vec<String>) = match home.folder(at) {
        None => (
            tr("EDIT HOME").to_owned(),
            home.rows.iter().map(|r| row_label(r, &home)).collect(),
        ),
        Some(folder) => (
            folder.name.clone(),
            folder
                .items
                .iter()
                .map(|item| match item {
                    Item::Folder(f) => format!("[{}]", f.name),
                    Item::Target(t) => t.label.clone(),
                })
                .collect(),
        ),
    };
    drop(home);

    // SAVE on the first list only: BACK from a folder returns to it
    let mut s = if at.is_empty() {
        let draft = draft.clone();
        GuiSettings::new_with_button(
            &title,
            tr("SAVE"),
            Some(Rc::new(move || save_draft(&draft))),
        )
    } else {
        GuiSettings::new(&title)
    };
    s.set_subtitle(tr("LEFT AND RIGHT MOVE THE SELECTED ENTRY"));
    let id = s.id();
    let place: Rc<[usize]> = at.into();
    if at.len() < MAX_DEPTH {
        let (draft, at) = (draft.clone(), place.clone());
        s.add_sub_menu(tr("NEW FOLDER"), move || new_folder(&draft, &at, id));
    }
    let first = s.menu().borrow().size();
    for (i, label) in labels.iter().enumerate() {
        let mut row = ComponentListRow::new();
        row.add_element(menu_text(label, Alignment::start()), true, true);
        row.add_element(make_arrow(), false, true);
        let (draft, at) = (draft.clone(), place.clone());
        row.input_handler = Some(Rc::new(move |config: &InputConfig, input: Input| {
            if input.value == 0 {
                return false;
            }
            if config.is_mapped_to(button_ok(), input) {
                open_entry(&draft, &at, i, id);
                return true;
            }
            let up = config.is_mapped_like("left", input);
            if up || config.is_mapped_like("right", input) {
                let to = shift(&mut draft.borrow_mut(), &at, i, up);
                reopen(&draft, &at, to, id);
                return true;
            }
            false
        }));
        s.add_row(&row);
    }
    if !labels.is_empty() {
        let cursor = cursor.min(labels.len() - 1);
        let row = first + i32::try_from(cursor).unwrap_or(0);
        s.menu()
            .borrow()
            .list()
            .borrow_mut()
            .set_cursor_to_row(row, false);
    }
    window::push_gui(gui_component::make(s));
}

/// The list `list` shown again after a change.
fn reopen(draft: &Draft, at: &[usize], cursor: usize, list: ComponentId) {
    let (draft, at) = (draft.clone(), at.to_vec());
    window::defer(move || {
        window::remove_gui(list);
        open_list(&draft, &at, cursor);
    });
}

/// Whether the system view would show something.
pub(crate) fn shows_something(home: &Home) -> bool {
    home.rows.iter().any(|row| {
        !row.hidden
            && (personal_index(home, &row.system).is_some()
                || system_data::with_system_vector(|v| {
                    v.iter()
                        .any(|s| s.get_name() == row.system && s.get_displayed_game_count() > 0)
                }))
    })
}

/// SAVE: refused when nothing would be shown.
fn save_draft(draft: &Draft) {
    let home = draft.borrow().clone();
    if !shows_something(&home) {
        message(tr("AT LEAST ONE SYSTEM MUST STAY SHOWN."));
        return;
    }
    save(home);
}

/// What can be done with entry `i` of the list at `at`.
fn open_entry(draft: &Draft, at: &Rc<[usize]>, i: usize, list: ComponentId) {
    let home = draft.borrow();
    // the entry's name, and its place when it is a folder
    let (label, folder, hidden) = if at.is_empty() {
        let Some(row) = home.rows.get(i) else { return };
        let folder = personal_index(&home, &row.system).map(|f| vec![f]);
        (row_label(row, &home), folder, Some(row.hidden))
    } else {
        let Some(item) = home.folder(at).and_then(|f| f.items.get(i)) else {
            return;
        };
        let folder = matches!(item, Item::Folder(_)).then(|| [at, &[i][..]].concat());
        (item.label().to_owned(), folder, None)
    };
    let destinations = if at.is_empty() {
        Vec::new()
    } else {
        home.destinations(at, i)
    };
    drop(home);

    let mut s = GuiSettings::new(&label);
    let id = s.id();
    // each action changes the draft, then the list is shown again at the
    // index it returns
    let mut add = |label: &str, action: Rc<dyn Fn(&mut Home) -> usize>| {
        let (draft, at) = (draft.clone(), at.clone());
        s.add_entry(
            label,
            false,
            Some(Rc::new(move || {
                let cursor = action(&mut draft.borrow_mut());
                window::remove_gui(id);
                reopen(&draft, &at, cursor, list);
            })),
            false,
            false,
        );
    };
    for (label, up) in [(tr("MOVE UP"), true), (tr("MOVE DOWN"), false)] {
        let at = at.clone();
        add(label, Rc::new(move |home| shift(home, &at, i, up)));
    }
    if let Some(hidden) = hidden {
        let label = if hidden {
            tr("SHOW ON HOME")
        } else {
            tr("HIDE ON HOME")
        };
        add(
            label,
            Rc::new(move |home| {
                home.rows[i].hidden = !hidden;
                i
            }),
        );
    }
    if hidden.is_none() || folder.is_some() {
        let at = at.clone();
        add(
            tr("REMOVE"),
            Rc::new(move |home| {
                remove(home, &at, i);
                i
            }),
        );
    }
    if let Some(folder) = folder {
        let (d, place) = (draft.clone(), folder.clone());
        s.add_sub_menu(tr("OPEN"), move || {
            window::remove_gui(id);
            open_list(&d, &place, 0);
        });
        let (d, at) = (draft.clone(), at.clone());
        s.add_sub_menu(tr("RENAME"), move || {
            rename(&d, &at, i, &folder, [id, list]);
        });
    }
    if !destinations.is_empty() {
        let (d, at) = (draft.clone(), at.clone());
        s.add_sub_menu(tr("MOVE TO FOLDER"), move || {
            let (d, at) = (d.clone(), at.clone());
            open_folders(
                tr("MOVE TO FOLDER"),
                &destinations,
                None,
                move |to, chooser| {
                    d.borrow_mut().move_item(&at, i, to);
                    window::remove_gui(chooser);
                    window::remove_gui(id);
                    reopen(&d, &at, i, list);
                },
            );
        });
    }
    window::push_gui(gui_component::make(s));
}

/// REMOVE: the entry only; what it opens stays.
fn remove(home: &mut Home, at: &[usize], i: usize) {
    if !at.is_empty() {
        if let Some(folder) = home.folder_mut(at).filter(|f| i < f.items.len()) {
            folder.items.remove(i);
        }
        return;
    }
    let Some(f) = home
        .rows
        .get(i)
        .and_then(|row| personal_index(home, &row.system))
    else {
        return;
    };
    home.folders.remove(f);
    home.rows.remove(i);
}

/// Asks for a name; `done` runs with it.
fn ask_name(title: &str, value: &str, done: impl Fn(&str) + 'static) {
    window::push_gui(gui_component::make(GuiTextEditPopup::new(
        title,
        value,
        Rc::new(move |name: &str| done(name)),
        false,
    )));
}

/// RENAME of the folder at `folder`, entry `i` of the list at `at`; `guis`:
/// the entry's menu and the list.
fn rename(draft: &Draft, at: &Rc<[usize]>, i: usize, folder: &[usize], guis: [ComponentId; 2]) {
    let old = draft
        .borrow()
        .folder(folder)
        .map(|f| f.name.clone())
        .unwrap_or_default();
    let (draft, at, folder) = (draft.clone(), at.clone(), folder.to_vec());
    ask_name(tr("RENAME"), &old.clone(), move |wanted| {
        if wanted == old {
            return;
        }
        {
            let mut home = draft.borrow_mut();
            let name = if at.is_empty() {
                personal_home::free_system_name(wanted, &home)
            } else {
                home.folder(&at)
                    .map(|parent| personal_home::free_folder_name(wanted, parent))
                    .unwrap_or_default()
            };
            if name.is_empty() {
                return;
            }
            if at.is_empty() {
                home.rows[i].system.clone_from(&name);
            }
            if let Some(folder) = home.folder_mut(&folder) {
                folder.name = name;
            }
        }
        window::remove_gui(guis[0]);
        reopen(&draft, &at, i, guis[1]);
    });
}

/// NEW FOLDER in the list at `at`.
fn new_folder(draft: &Draft, at: &Rc<[usize]>, list: ComponentId) {
    let (draft, at) = (draft.clone(), at.clone());
    ask_name(tr("NEW FOLDER"), "", move |wanted| {
        let added = add_folder(&mut draft.borrow_mut(), &at, wanted);
        if added.is_some() {
            let end = count(&draft.borrow(), &at) - 1;
            reopen(&draft, &at, end, list);
        }
    });
}

/// Adds an empty folder named `wanted` at the end of the list at `at`; its
/// place, `None` without a usable name.
fn add_folder(home: &mut Home, at: &[usize], wanted: &str) -> Option<Vec<usize>> {
    if at.is_empty() {
        let name = personal_home::free_system_name(wanted, home);
        if name.is_empty() {
            return None;
        }
        home.rows.push(Row {
            system: name.clone(),
            hidden: false,
        });
        home.folders.push(Folder {
            name,
            items: Vec::new(),
        });
        return Some(vec![home.folders.len() - 1]);
    }
    let parent = home.folder_mut(at)?;
    let name = personal_home::free_folder_name(wanted, parent);
    if name.is_empty() {
        return None;
    }
    parent.items.push(Item::Folder(Folder {
        name,
        items: Vec::new(),
    }));
    Some([at, &[parent.items.len() - 1][..]].concat())
}

/// A choice among `folders` (their places and names), after NEW FOLDER
/// running `create` if any; `chosen` gets the place and the chooser's id.
fn open_folders(
    title: &str,
    folders: &[(Vec<usize>, String)],
    create: Option<Rc<dyn Fn()>>,
    chosen: impl Fn(&[usize], ComponentId) + 'static,
) {
    let mut s = GuiSettings::new(title);
    let id = s.id();
    if let Some(create) = create {
        s.add_sub_menu(tr("NEW FOLDER"), move || create());
    }
    let chosen = Rc::new(chosen);
    for (at, name) in folders {
        let (chosen, at) = (chosen.clone(), at.clone());
        s.add_entry(
            name,
            false,
            Some(Rc::new(move || chosen(&at, id))),
            false,
            false,
        );
    }
    window::push_gui(gui_component::make(s));
}

/// What ADD TO A PERSONAL FOLDER offers for the list of `system` with the
/// folder `open` and the entry `selected`: that entry, the folder, the
/// system.
fn candidates(
    system: &SystemDataRef,
    open: Option<&FileDataRef>,
    selected: Option<&FileDataRef>,
) -> Vec<Target> {
    let mut out: Vec<Target> = Vec::new();
    for file in [selected, open].into_iter().flatten() {
        let source = file.get_source_file_data();
        let owner = source.get_system();
        // (a folder of a collection is no folder of the library)
        let kind = match source.get_type() {
            FileType::Game => TargetKind::Game,
            FileType::Folder if !owner.is_collection() && owner.is_game_system() => {
                TargetKind::Library
            }
            _ => continue,
        };
        let target = Target {
            kind,
            system: owner.get_name().to_owned(),
            path: source.get_path().to_owned(),
            label: source.get_name(),
        };
        if !out.contains(&target) {
            out.push(target);
        }
    }
    if !system.is_personal_home() {
        out.push(Target {
            kind: TargetKind::System,
            system: system.get_name().to_owned(),
            path: String::new(),
            label: system.get_full_name().to_owned(),
        });
    }
    out
}

/// ADD TO A PERSONAL FOLDER (GAMELIST OPTIONS): what to add, then where.
pub fn open_add(
    system: &SystemDataRef,
    open: Option<&FileDataRef>,
    selected: Option<&FileDataRef>,
) {
    let targets = candidates(system, open, selected);
    if let [target] = &targets[..] {
        choose_folder(target.clone());
        return;
    }
    let mut s = GuiSettings::new(tr("ADD TO A PERSONAL FOLDER"));
    for target in targets {
        let label = match target.kind {
            TargetKind::Game => target.label.clone(),
            TargetKind::Library => locale::fmt(tr("FOLDER: {}"), &[&target.label]),
            TargetKind::System => locale::fmt(tr("SYSTEM: {}"), &[&target.label]),
        };
        s.add_sub_menu(&label, move || choose_folder(target.clone()));
    }
    window::push_gui(gui_component::make(s));
}

/// Where to add `target`: a personal folder or a new one.
fn choose_folder(target: Target) {
    let folders = personal_home::home().all_folders();
    let title = target.label.clone();
    let new = target.clone();
    let create: Rc<dyn Fn()> = Rc::new(move || {
        let target = new.clone();
        ask_name(tr("NEW FOLDER"), "", move |wanted| {
            let mut home = personal_home::home();
            // (the new folder's row goes last: the others need theirs)
            home.rows = shown_rows();
            if let Some(at) = add_folder(&mut home, &[], wanted) {
                add_target(home, &at, target.clone());
            }
        });
    });
    open_folders(&title, &folders, Some(create), move |at, _| {
        add_target(personal_home::home(), at, target.clone());
    });
}

/// Adds `target` to the folder at `at`, saves and shows it.
fn add_target(mut home: Home, at: &[usize], target: Target) {
    let Some(folder) = home.folder_mut(at) else {
        return;
    };
    let item = Item::Target(target);
    if folder.items.contains(&item) {
        message(tr("THIS FOLDER ALREADY HAS IT."));
        return;
    }
    folder.items.push(item);
    let text = locale::fmt(tr("ADDED TO {}"), &[&folder.name]);
    if personal_home::save(home) {
        window::display_notification_message(&text, -1);
        window::defer(show_added);
    } else {
        message(tr("COULD NOT SAVE THE PERSONAL HOME."));
    }
}

/// The lists after an addition: the same screen, unless it is a personal
/// folder's (its entries are made again).
fn show_added() {
    delete_guis_above_view_controller();
    let in_home = view_controller::is_initialized()
        && view_controller::get()
            .get_selected_system()
            .is_some_and(|s| s.is_personal_home());
    collection_system_manager::update_systems_list();
    if view_controller::is_initialized() {
        let controller = view_controller::get();
        if in_home {
            controller.go_to_start();
        }
        controller.reload_all(false);
    }
}

#[cfg(test)]
mod tests;
