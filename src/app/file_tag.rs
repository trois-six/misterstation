//! User tags of games (Batocera's `FileTag`, `es-app/src/FileTag.{h,cpp}`,
//! re-implemented from its behavior): the fixed list of tags a game can
//! carry in its `tags` metadata (a comma separated list of tag names) and
//! the icon of each, a glyph of the bundled icon font.
//!
//! Users of the list: the TAGS row of the metadata editor (one entry per
//! tag, `icon + " " + name`), the tag dimension of the gamelist filter
//! and the tag icons decorating game names.
//!
//! Free when unused: a constant table, nothing is loaded or allocated.

/// `class FileTag`: a tag name and its icon (a glyph of the icon font).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileTag {
    /// `Name`: the value stored in the `tags` metadata (and the
    /// translation key of the label).
    pub name: &'static str,
    /// `displayIcon`: the icon glyph (UTF-8).
    pub display_icon: &'static str,
}

/// `defaultTags`, in Batocera's order (progress, then problems, then
/// opinion).
static DEFAULT_TAGS: [FileTag; 9] = [
    FileTag {
        name: "FINISHED",
        display_icon: "\u{F11E}",
    },
    FileTag {
        name: "IN PROGRESS",
        display_icon: "\u{F144}",
    },
    FileTag {
        name: "DROPPED",
        display_icon: "\u{F04C}",
    },
    FileTag {
        name: "ON HOLD",
        display_icon: "\u{F079}",
    },
    FileTag {
        name: "SLOW",
        display_icon: "\u{F071}",
    },
    FileTag {
        name: "NOT WORKING",
        display_icon: "\u{F057}",
    },
    FileTag {
        name: "BUGGY",
        display_icon: "\u{F070}",
    },
    FileTag {
        name: "LIKED",
        display_icon: "\u{F087}",
    },
    FileTag {
        name: "DISLIKED",
        display_icon: "\u{F088}",
    },
];

/// `FileTag::Values()`: every tag, in display order.
pub fn values() -> &'static [FileTag] {
    &DEFAULT_TAGS
}

/// `FileTag::getDisplayIcons(names)`: the icons of the known tags of a
/// `tags` metadata value, in the value's order. Names are trimmed of
/// spaces, tabs and line breaks (Batocera's `trim`); unknown names are
/// skipped, a repeated name gives its icon again.
pub fn get_display_icons(names: &str) -> Vec<&'static str> {
    names
        .split(',')
        .filter(|_| !names.is_empty())
        .filter_map(|name| {
            let test = name.trim_matches([' ', '\t', '\r', '\n']);
            DEFAULT_TAGS
                .iter()
                .find(|tag| tag.name == test)
                .map(|tag| tag.display_icon)
        })
        .collect()
}

/// The label of a tag in the metadata editor's TAGS list
/// (`tag.displayIcon + " " + tag.Name`).
pub fn editor_label(tag: &FileTag) -> String {
    format!("{} {}", tag.display_icon, tag.name)
}

/// The tag names a `tags` metadata value selects in the metadata editor
/// (Batocera's `split(value, ',')`: no trimming, empty entries kept).
pub fn selected_names(value: &str) -> Vec<&str> {
    if value.is_empty() {
        return Vec::new();
    }
    value.split(',').collect()
}

/// The `tags` metadata value of the editor's selection
/// (`join(selected, ",")`, in the selection's order).
pub fn join_names(selected: &[&str]) -> String {
    join(selected.iter().copied(), ",")
}

/// Batocera's `Utils::String::join`: the separator is written only once
/// the output is non-empty, so leading empty items vanish.
pub(crate) fn join<'a>(items: impl IntoIterator<Item = &'a str>, separator: &str) -> String {
    let mut data = String::new();
    for line in items {
        if !data.is_empty() {
            data.push_str(separator);
        }
        data.push_str(line);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_in_batocera_order() {
        let names: Vec<_> = values().iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            [
                "FINISHED",
                "IN PROGRESS",
                "DROPPED",
                "ON HOLD",
                "SLOW",
                "NOT WORKING",
                "BUGGY",
                "LIKED",
                "DISLIKED"
            ]
        );
        assert_eq!(values()[0].display_icon, "\u{F11E}");
        assert_eq!(values()[8].display_icon, "\u{F088}");
        assert_eq!(editor_label(&values()[1]), "\u{F144} IN PROGRESS");
    }

    #[test]
    fn display_icons() {
        assert!(get_display_icons("").is_empty());
        assert_eq!(get_display_icons("LIKED"), ["\u{F087}"]);
        // trimmed, unknown and empty entries skipped, order kept
        assert_eq!(
            get_display_icons(" BUGGY ,nope,,\tFINISHED\r\n"),
            ["\u{F070}", "\u{F11E}"]
        );
        // case-sensitive like Batocera
        assert!(get_display_icons("liked").is_empty());
        // a repeated tag repeats its icon
        assert_eq!(get_display_icons("SLOW,SLOW").len(), 2);
    }

    #[test]
    fn editor_selection_round_trip() {
        assert!(selected_names("").is_empty());
        assert_eq!(selected_names("LIKED,ON HOLD"), ["LIKED", "ON HOLD"]);
        // no trimming: " SLOW" does not select SLOW in the editor
        assert_eq!(selected_names("LIKED, SLOW"), ["LIKED", " SLOW"]);
        assert_eq!(join_names(&["FINISHED", "LIKED"]), "FINISHED,LIKED");
        assert_eq!(join_names(&[]), "");
        assert_eq!(join_names(&["", "LIKED", "", "SLOW"]), "LIKED,,SLOW");
    }
}
