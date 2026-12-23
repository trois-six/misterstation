//! `/web/home`: the personal home ([`crate::app::personal_home`]) as JSON.
//!
//! ```json
//! {"enabled":true, "revision":"...",
//!  "rows":[{"system":"nes","name":"Nintendo","hidden":false}],
//!  "folders":[{"name":"Weekend","items":[
//!     {"folder":{"name":"Two players","items":[]}},
//!     {"kind":"game","system":"nes","path":"...","label":"Zelda"}]}]}
//! ```
//!
//! The whole organisation is read, changed in the page and sent back with
//! the revision it was read at: refused (`409`) when it changed since, on
//! the screen or in another browser.

use super::{Refusal, Reply, ext, parse, text};
use crate::app::guis::gui_edit_home;
use crate::app::personal_home::{self, Folder, Home, Item, Row, Target, TargetKind};
use crate::app::scrapers::rapid_json::Value;
use crate::app::services::json::Object;
use crate::app::services::running_game::etag;
use crate::app::system_data;
use crate::core::window;

const KINDS: [(&str, TargetKind); 3] = [
    ("game", TargetKind::Game),
    ("system", TargetKind::System),
    ("library", TargetKind::Library),
];

/// A JSON array: `write` appends each item.
fn push_array<T>(out: &mut String, items: &[T], mut write: impl FnMut(&mut String, &T)) {
    out.push('[');
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write(out, item);
    }
    out.push(']');
}

fn push_folder(out: &mut String, folder: &Folder) {
    let mut items = String::new();
    push_array(&mut items, &folder.items, |out, item| match item {
        Item::Folder(folder) => {
            out.push_str("{\"folder\":");
            push_folder(out, folder);
            out.push('}');
        }
        Item::Target(target) => {
            let kind = KINDS
                .iter()
                .find(|(_, kind)| *kind == target.kind)
                .map_or("", |(name, _)| name);
            let mut o = Object::begin(out);
            o.string("kind", kind)
                .string("system", &target.system)
                .string("path", &target.path)
                .string("label", &target.label);
            o.end();
        }
    });
    let mut o = Object::begin(out);
    o.string("name", &folder.name).raw("items", &items);
    o.end();
}

/// The rows and the folders, without the braces.
fn content() -> String {
    let mut out = String::from("\"rows\":");
    let rows = gui_edit_home::shown_rows();
    push_array(&mut out, &rows, |out, row| {
        let name = system_data::with_system_vector(|systems| {
            systems
                .iter()
                .find(|s| s.get_name() == row.system)
                .map(|s| s.get_full_name().to_owned())
        });
        let mut o = Object::begin(out);
        o.string("system", &row.system)
            .string("name", name.as_deref().unwrap_or(&row.system))
            .bool("hidden", row.hidden);
        o.end();
    });
    out.push_str(",\"folders\":");
    push_array(&mut out, &personal_home::home().folders, push_folder);
    out
}

/// `GET /web/home`.
pub(super) fn json() -> String {
    let content = content();
    let revision = etag(&content);
    format!(
        "{{\"enabled\":{},\"revision\":\"{}\",{content}}}",
        personal_home::is_enabled(),
        revision.trim_matches('"')
    )
}

const BAD_HOME: Refusal = Refusal::BadRequest("This organisation cannot be saved");

fn read_folder(value: &Value, depth: usize) -> Result<Folder, Refusal> {
    if depth > personal_home::MAX_DEPTH {
        return Err(Refusal::BadRequest("Too many levels of folders"));
    }
    let items = value.get("items");
    let items = (0..items.size())
        .map(|i| {
            let item = items.at(i);
            if let Some(folder) = item.find_member("folder") {
                return read_folder(folder, depth + 1).map(Item::Folder);
            }
            let kind = text(item, "kind");
            let kind = KINDS
                .iter()
                .find(|(name, _)| *name == kind)
                .ok_or(BAD_HOME)?;
            Ok(Item::Target(Target {
                kind: kind.1,
                system: text(item, "system"),
                path: text(item, "path"),
                label: text(item, "label"),
            }))
        })
        .collect::<Result<_, _>>()?;
    Ok(Folder {
        name: text(value, "name"),
        items,
    })
}

/// `POST /web/home`.
pub(super) fn save(body: &str) -> Reply {
    if !personal_home::is_enabled() {
        return Err(Refusal::Conflict(
            "PERSONAL HOME is off (GAME COLLECTION SETTINGS)",
        ));
    }
    let doc = parse(body)?;
    let root = doc.root();
    if text(root, "revision") != etag(&content()).trim_matches('"') {
        return Err(Refusal::Conflict(
            "The home changed since it was read: read it again",
        ));
    }
    let folders = root.get("folders");
    let folders = (0..folders.size())
        .map(|i| read_folder(folders.at(i), 1))
        .collect::<Result<Vec<_>, _>>()?;
    let known = gui_edit_home::shown_rows();
    let old = personal_home::home().folders;
    let rows = root.get("rows");
    // (the rows of the folders removed go with them)
    let rows: Vec<Row> = (0..rows.size())
        .map(|i| rows.at(i))
        .map(|row| Row {
            system: text(row, "system"),
            hidden: *row.get("hidden") == Value::True,
        })
        .filter(|row| {
            let name = |f: &Folder| f.name == row.system;
            folders.iter().any(name)
                || (known.iter().any(|k| k.system == row.system) && !old.iter().any(name))
        })
        .collect();
    let home = Home { rows, folders };
    if !personal_home::is_valid(&home) {
        return Err(Refusal::BadRequest(
            "A folder needs a name no system or other folder has, without / \\ : ; , \" = #",
        ));
    }
    if !gui_edit_home::shows_something(&home) {
        return Err(Refusal::BadRequest("At least one system must stay shown"));
    }
    if !personal_home::save(home) {
        return Err(Refusal::Failed("The home could not be saved"));
    }
    window::defer(ext::apply_home);
    Ok("{}".to_owned())
}
