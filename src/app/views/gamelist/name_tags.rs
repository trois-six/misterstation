//! The tags of the names in the game lists: not an ES file, re-implemented
//! from the behaviour of Degauss's Game Name Display (its README;
//! Degauss's code is not used).
//!
//! A file name carries `(...)` and `[...]` tags (region, revision, dump
//! state). GAME NAME DISPLAY (`GameNameDisplay`, `""`: the full name, ES's)
//! shortens the names the game lists show, or keeps only the tags naming a
//! region or a disc; a folder can have its own choice
//! (`folder_options`). Only what the lists show changes: no file, no
//! metadata, no sort.
//!
//! Cost: one settings read and one configuration lookup when a list is
//! filled; per name, nothing for a full name, one string for a shortened
//! one.

use std::borrow::Cow;

use crate::core::locale::tr;

/// The global setting.
pub const SETTING: &str = "GameNameDisplay";

/// What a list keeps of its names' tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NameTags {
    /// The names as they are.
    #[default]
    Full,
    /// Without the `(...)` tags.
    NoParentheses,
    /// Without the `[...]` tags.
    NoBrackets,
    /// Without any tag.
    None,
    /// The tags naming a region or a disc only.
    Only { region: bool, disc: bool },
}

impl NameTags {
    /// The choice of a setting value (the full names for an unknown one).
    #[must_use]
    pub fn from_setting(value: &str) -> Self {
        match value {
            "noparentheses" => Self::NoParentheses,
            "nobrackets" => Self::NoBrackets,
            "notags" => Self::None,
            "region" => Self::Only {
                region: true,
                disc: false,
            },
            "disc" => Self::Only {
                region: false,
                disc: true,
            },
            "regiondisc" => Self::Only {
                region: true,
                disc: true,
            },
            _ => Self::Full,
        }
    }

    /// The choices of the menus: title and setting value.
    #[must_use]
    pub fn choices() -> [(&'static str, &'static str); 7] {
        [
            (tr("FULL NAME"), "full"),
            (tr("WITHOUT (...) TAGS"), "noparentheses"),
            (tr("WITHOUT [...] TAGS"), "nobrackets"),
            (tr("WITHOUT TAGS"), "notags"),
            (tr("REGION ONLY"), "region"),
            (tr("DISC NUMBER ONLY"), "disc"),
            (tr("REGION AND DISC NUMBER"), "regiondisc"),
        ]
    }

    /// Whether a tag (its text without the marks) stays.
    fn keeps(self, tag: &str, bracket: bool) -> bool {
        match self {
            Self::Full => true,
            Self::NoParentheses => bracket,
            Self::NoBrackets => !bracket,
            Self::None => false,
            Self::Only { region, disc } => (region && is_region(tag)) || (disc && is_disc(tag)),
        }
    }

    /// `name` with the tags kept. A name made of tags only stays whole, as
    /// does an unclosed mark.
    #[must_use]
    pub fn apply(self, name: &str) -> Cow<'_, str> {
        if self == Self::Full || !name.contains(['(', '[']) {
            return Cow::Borrowed(name);
        }
        let mut out = String::with_capacity(name.len());
        let mut rest = name;
        while let Some(start) = rest.find(['(', '[']) {
            let Some(len) = tag_len(&rest[start..]) else {
                break;
            };
            let (before, tail) = rest.split_at(start);
            let (tag, after) = tail.split_at(len);
            out.push_str(before);
            if self.keeps(&tag[1..len - 1], tag.starts_with('[')) {
                out.push_str(tag);
            } else {
                // the space before a tag goes with it
                out.truncate(out.trim_end().len());
                if !out.is_empty() && !after.is_empty() && !after.starts_with(' ') {
                    out.push(' ');
                }
            }
            rest = after;
        }
        out.push_str(rest);
        let shown = out.trim();
        if shown.is_empty() {
            return Cow::Borrowed(name);
        }
        Cow::Owned(shown.to_owned())
    }
}

/// The length of the tag `text` starts with, its marks and the tags inside
/// it included; `None` when it is not closed.
fn tag_len(text: &str) -> Option<usize> {
    let (open, close) = if text.starts_with('(') {
        (b'(', b')')
    } else {
        (b'[', b']')
    };
    let mut depth = 0;
    for (i, c) in text.bytes().enumerate() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// The regions of the No-Intro, Redump, TOSEC and `GoodTools` names.
const REGIONS: &[&str] = &[
    "argentina",
    "asia",
    "australia",
    "austria",
    "belgium",
    "brazil",
    "canada",
    "china",
    "croatia",
    "czech",
    "denmark",
    "europe",
    "finland",
    "france",
    "germany",
    "greece",
    "hong kong",
    "hungary",
    "india",
    "ireland",
    "israel",
    "italy",
    "japan",
    "korea",
    "latin america",
    "mexico",
    "netherlands",
    "new zealand",
    "norway",
    "poland",
    "portugal",
    "russia",
    "scandinavia",
    "singapore",
    "slovakia",
    "south africa",
    "spain",
    "sweden",
    "switzerland",
    "taiwan",
    "turkey",
    "uk",
    "ukraine",
    "united kingdom",
    "usa",
    "world",
];

/// `GoodTools`' and TOSEC's region codes, upper case only (`(e)` is not one).
const REGION_CODES: &[&str] = &[
    "U", "E", "J", "W", "K", "UE", "JU", "JE", "JUE", "US", "EU", "JP", "AU", "BR", "CA", "CN",
    "DE", "ES", "FR", "GB", "IT", "KR", "NL", "SE",
];

/// Whether a tag names one or several regions (`USA`, `Japan, Europe`,
/// `U`, `US-EU`).
fn is_region(tag: &str) -> bool {
    let all = |separator: char, known: &dyn Fn(&str) -> bool| {
        tag.split(separator).all(|part| known(part.trim()))
    };
    all(',', &|part| {
        REGIONS.iter().any(|r| r.eq_ignore_ascii_case(part))
    }) || all('-', &|part| REGION_CODES.contains(&part))
}

/// Whether a tag names a disc, a disk, a tape side... (`Disc 1`,
/// `Disk 2 of 3`, `CD2`, `Side A`).
fn is_disc(tag: &str) -> bool {
    let Some((word, rest)) = ["disc", "disk", "cd", "side", "tape", "part"]
        .iter()
        .find_map(|w| {
            tag.get(..w.len())
                .filter(|head| head.eq_ignore_ascii_case(w))
                .map(|_| (*w, tag[w.len()..].trim_start()))
        })
    else {
        return false;
    };
    let index = rest.split(' ').next().unwrap_or("");
    let numbered = !index.is_empty() && index.bytes().all(|c| c.is_ascii_digit());
    // (a letter needs its space: `Sidebar` is no side)
    let spaced = tag.as_bytes().get(word.len()) == Some(&b' ');
    numbered || (spaced && index.len() == 1 && index.as_bytes()[0].is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(value: &str, name: &str) -> String {
        NameTags::from_setting(value).apply(name).into_owned()
    }

    #[test]
    fn tags_are_removed_or_kept_by_kind() {
        let name = "Final Game (USA, Europe) (Disc 2) (Rev A) [!]";
        assert_eq!(shown("", name), name);
        assert_eq!(shown("full", name), name);
        assert_eq!(shown("noparentheses", name), "Final Game [!]");
        assert_eq!(
            shown("nobrackets", name),
            "Final Game (USA, Europe) (Disc 2) (Rev A)"
        );
        assert_eq!(shown("notags", name), "Final Game");
        assert_eq!(shown("region", name), "Final Game (USA, Europe)");
        assert_eq!(shown("disc", name), "Final Game (Disc 2)");
        assert_eq!(
            shown("regiondisc", name),
            "Final Game (USA, Europe) (Disc 2)"
        );
    }

    #[test]
    fn odd_names_stay_readable() {
        // nothing left: the whole name
        assert_eq!(shown("notags", "[BIOS] (Japan)"), "[BIOS] (Japan)");
        // a mark not closed
        assert_eq!(shown("notags", "Smile :( Game"), "Smile :( Game");
        // nested, glued and leading tags
        assert_eq!(shown("notags", "A (b (c) d) e"), "A e");
        assert_eq!(shown("notags", "A(b)c"), "A c");
        assert_eq!(shown("notags", "[T-En] Pokémon (J)"), "Pokémon");
        assert_eq!(shown("notags", "Plain"), "Plain");
    }

    #[test]
    fn regions_and_discs() {
        for tag in ["USA", "japan", "Japan, USA", "U", "JUE", "US-EU"] {
            assert!(is_region(tag), "{tag}");
        }
        for tag in ["e", "Rev 1", "USA, Rev 1", "", "Beta"] {
            assert!(!is_region(tag), "{tag}");
        }
        for tag in ["Disc 1", "Disk 2 of 3", "CD2", "Side A", "disc 10"] {
            assert!(is_disc(tag), "{tag}");
        }
        for tag in ["Sidebar", "Disc", "CD Version", "Party", "é"] {
            assert!(!is_disc(tag), "{tag}");
        }
    }
}
