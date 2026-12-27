//! `mister::arcade_versions`: not an ES file (MiSTer platform layer).
//!
//! The arcade games whose versions are grouped (GROUP GAME
//! CLONES/VERSIONS, see `file_data::versions`), from where the MiSTer
//! distribution puts its MRAs: the games at the top of the arcade folder,
//! the other versions of each in `_alternatives/_<game>/`.
//!
//! Nothing is read: the names of the files and folders are enough, and
//! follow what the distribution's authors consider one game. MAME's
//! `cloneof`, which Batocera reads, does not: *The Empire Strikes Back* is
//! a clone of *Star Wars* there, and *Cosmo* one of *Space Invaders*. It
//! would also need the `<setname>` of every MRA (6 seconds of reads for
//! 2,300 files on a DE10-Nano).
//!
//! A version belongs to the game named as its folder, else as itself,
//! `(...)` and `[...]` left out: `_alternatives/_APB/APB (French).mra`
//! belongs to `APB - All Points Bulletin (rev 7).mra`, one of whose two
//! titles is `APB`. A version no game answers for stays on its own in the
//! list, and a game at the top is never a version of another one.

use std::collections::{HashMap, HashSet};

/// The folder of the other versions, compared without case.
const ALTERNATIVES: &str = "_alternatives";

/// Where an MRA is: a game at the top of an arcade folder, or a version.
enum Place<'a> {
    Game {
        base: &'a str,
        name: &'a str,
    },
    /// `folder`: the first folder in `_alternatives`, without its `_`.
    Version {
        base: &'a str,
        folder: Option<&'a str>,
        name: &'a str,
    },
}

fn place(path: &str) -> Option<Place<'_>> {
    let (dir, file) = path.rsplit_once('/')?;
    let (name, extension) = file.rsplit_once('.')?;
    if !extension.eq_ignore_ascii_case("mra") {
        return None;
    }
    let mut start = 0;
    for part in dir.split('/') {
        let end = start + part.len();
        if part.eq_ignore_ascii_case(ALTERNATIVES) {
            let folder = dir[end..]
                .split('/')
                .find(|p| !p.is_empty())
                .map(|p| p.strip_prefix('_').unwrap_or(p));
            return Some(Place::Version {
                base: dir[..start].trim_end_matches('/'),
                folder,
                name,
            });
        }
        start = end + 1;
    }
    Some(Place::Game { base: dir, name })
}

/// The lower-cased letters and digits of `name`.
fn key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// `name` without its `(...)` and `[...]` parts.
fn title(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut depth = 0_u32;
    for c in name.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// The games at the top of one arcade folder, by name.
#[derive(Default)]
struct Games<'a> {
    /// Every title and every part of a double one (`A - B`), the whole
    /// title first in each list's order of preference.
    by_title: HashMap<String, Vec<usize>>,
    by_part: HashMap<String, Vec<usize>>,
    /// The games by their whole name, `(...)` included.
    by_name: HashMap<String, usize>,
    names: HashMap<usize, &'a str>,
}

impl<'a> Games<'a> {
    fn add(&mut self, index: usize, name: &'a str) {
        let title = title(name);
        self.by_name.entry(key(name)).or_insert(index);
        self.by_title.entry(key(&title)).or_default().push(index);
        if title.contains("- ") {
            for part in title.split("- ") {
                let part = key(part);
                if !part.is_empty() {
                    self.by_part.entry(part).or_default().push(index);
                }
            }
        }
        self.names.insert(index, name);
    }

    /// The game `name` names. Of several with that title, one that has no
    /// folder of its own (`claimed`), then the shortest name: `Tetris`
    /// before `Tetris (Japan, System E)`.
    fn find(&self, name: &str, claimed: &HashSet<usize>) -> Option<usize> {
        if let Some(&game) = self.by_name.get(&key(name)) {
            return Some(game);
        }
        let title = title(name);
        let whole = key(&title);
        if whole.is_empty() {
            return None;
        }
        let pick = |list: Option<&Vec<usize>>| {
            list?
                .iter()
                .copied()
                .min_by_key(|i| (claimed.contains(i), self.names[i].len(), self.names[i]))
        };
        pick(self.by_title.get(&whole))
            .or_else(|| pick(self.by_part.get(&whole)))
            .or_else(|| {
                // `Ninja-Kid II - NinjaKun Ashura No Shou` names `Ninja-Kid II`
                title
                    .contains("- ")
                    .then(|| title.split("- ").map(key))?
                    .find_map(|part| pick(self.by_title.get(&part)))
            })
    }
}

/// For each of `paths` (the games of a system), the index of the game it
/// is a version of; `None` for a game of its own, a file that is not an
/// MRA, and a version whose game is not there.
#[must_use]
pub fn parents(paths: &[&str]) -> Vec<Option<usize>> {
    let mut out = vec![None; paths.len()];
    let mut games: HashMap<&str, Games<'_>> = HashMap::new();
    let mut versions = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        match place(path) {
            Some(Place::Game { base, name }) => games.entry(base).or_default().add(i, name),
            Some(Place::Version { base, folder, name }) => versions.push((i, base, folder, name)),
            None => {}
        }
    }
    if versions.is_empty() {
        return out;
    }

    // the games having a folder of exactly their name
    let claimed: HashSet<usize> = versions
        .iter()
        .filter_map(|(_, base, folder, _)| games.get(base)?.by_name.get(&key((*folder)?)).copied())
        .collect();

    let mut folders: HashMap<(&str, &str), Option<usize>> = HashMap::new();
    for (i, base, folder, name) in versions {
        let Some(games) = games.get(base) else {
            continue;
        };
        let by_folder = folder.and_then(|folder| {
            *folders
                .entry((base, folder))
                .or_insert_with(|| games.find(folder, &claimed))
        });
        out[i] = by_folder.or_else(|| games.find(name, &claimed));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game each path is a version of.
    fn parents_of<'a>(paths: &[&'a str]) -> Vec<Option<&'a str>> {
        parents(paths)
            .into_iter()
            .map(|p| p.map(|i| paths[i]))
            .collect()
    }

    #[test]
    fn versions_belong_to_the_game_of_their_folder() {
        let paths = [
            "/a/APB - All Points Bulletin (rev 7).mra",
            "/a/Rush'n Attack - Green Beret.mra",
            "/a/Ninja-Kid II.mra",
            "/a/Raiden II (US, set 1).mra",
            "/a/_alternatives/_APB/APB - All Points Bulletin (French).mra",
            "/a/_Alternatives/_Green Beret/Green Beret (bootleg).MRA",
            "/a/_alternatives/_Ninja-Kid II - NinjaKun Ashura No Shou/JT 104.mra",
            // the folder names nothing: the file does
            "/a/_alternatives/_Raiden2/Raiden II (Australia).mra",
            // nothing answers: a game of its own
            "/a/_alternatives/_Osman/Cannon Dancer (Japan).mra",
        ];
        let expected = [
            None,
            None,
            None,
            None,
            Some(paths[0]),
            Some(paths[1]),
            Some(paths[2]),
            Some(paths[3]),
            None,
        ];
        assert_eq!(parents_of(&paths), expected);
    }

    /// MAME makes the first a clone of the second: two games here.
    #[test]
    fn games_at_the_top_are_never_versions() {
        let paths = [
            "/a/Empire Strikes Back.mra",
            "/a/Star Wars (Rev 2).mra",
            "/a/Asteroids Deluxe (v3 green).mra",
            "/a/Asteroids Deluxe (v3 orange).mra",
        ];
        assert_eq!(parents_of(&paths), [None; 4]);
    }

    #[test]
    fn a_title_shared_by_several_games() {
        let paths = [
            "/a/Burger Time (DECO).mra",
            "/a/Burger Time (Set 1).mra",
            "/a/Tetris (Japan, System E).mra",
            "/a/Tetris.mra",
            "/a/_alternatives/_Burger Time/Burger Time (Set 2).mra",
            "/a/_alternatives/_Burger Time (DECO)/Burger Time (Midway).mra",
            "/a/_alternatives/_Tetris (Atari)/Tetris (set 2).mra",
        ];
        let found = parents_of(&paths);
        assert_eq!(found[4], Some(paths[1]));
        assert_eq!(found[5], Some(paths[0]));
        assert_eq!(found[6], Some(paths[3]));
    }

    /// Each drive's arcade folder has its own games; other files and
    /// versions without a folder are fine.
    #[test]
    fn folders_and_other_files() {
        let paths = [
            "/usb/_Arcade/1942.mra",
            "/fat/_Arcade/_alternatives/_1942/1942 (Rev A).mra",
            "/fat/_Arcade/1943.mra",
            "/fat/_Arcade/_alternatives/1943 (Japan).mra",
            "/fat/_Arcade/_alternatives/_1943/readme.txt",
            "/fat/_Arcade/_alternatives/_()/().mra",
        ];
        let found = parents_of(&paths);
        assert_eq!(found, [None, None, None, Some(paths[2]), None, None]);
    }
}
