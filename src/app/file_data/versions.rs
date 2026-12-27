//! Batocera's parent / clone groups (`FileData::getParentGame`,
//! `hasVersions`, `getDefaultVersion`..., `FolderData::ParentChildIndex`),
//! re-implemented from their behavior: with `GroupCloneGames` (GROUP GAME
//! CLONES/VERSIONS, off by default) the game lists show one entry per
//! game, its other versions behind it.
//!
//! The game a file is a version of:
//!
//! 1. the one its `<parent>` names (its gamelist, EDIT THIS GAME'S
//!    METADATA), even when it is not there: the file is then on its own;
//! 2. for a MiSTer's MRAs, the one their folder tells
//!    (`mister::arcade_versions`);
//! 3. in an arcade or Neo Geo system, the set `arcaderoms.xml` gives as
//!    its `cloneof`, when the system has it.
//!
//! The entry of a group is its default version (`<defaultversion>`, kept
//! by the parent), else the parent.
//!
//! Batocera bugs fixed:
//!
//! * a version of a version belongs to the group of the first parent
//!   (Batocera makes two groups, and the last version is in no list), and
//!   games naming each other as parent are not grouped (none was listed);
//! * a parent that the list leaves out (hidden, filtered out) no longer
//!   takes its versions with it: a search finds a version by its name.
//!
//! Free when unused: with the setting off nothing is looked up nor kept.
//! On, each system asked keeps one index of its groups, made in one pass
//! over its games on first use, and again after a game was added, removed
//! or given another parent.

use std::cell::{Cell, Ref, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::{FileData, FileDataRef, FileType, path_stem};
use crate::app::mister::arcade_versions;
use crate::app::platform_id::PlatformId;
use crate::app::system_data::SystemData;
use crate::core::mame_names;
use crate::core::settings;

/// The setting: GROUP GAME CLONES/VERSIONS.
pub const GROUP: &str = "GroupCloneGames";
/// The setting: ASK WHICH VERSION TO LAUNCH (and its per-system override).
pub const ASK: &str = "ShowVersionSelectorOnLaunch";
/// The setting: SHOW MULTIPLE VERSIONS ICON.
pub const ICON: &str = "ShowVersionsIcon";

/// The metadata naming the game a file is a version of.
pub const PARENT_KEY: &str = "parent";
/// The metadata of a parent naming its default version.
pub const DEFAULT_KEY: &str = "defaultversion";

thread_local! {
    /// The changes of the groups so far on this thread ([`changed`]).
    static GENERATION: Cell<u64> = const { Cell::new(1) };
}

/// Notes that the groups may have changed: games added or removed, a
/// `<parent>` set.
pub fn changed() {
    GENERATION.with(|g| g.set(g.get() + 1));
}

/// Whether games are grouped.
#[must_use]
pub fn enabled() -> bool {
    settings::get_bool(GROUP)
}

/// The groups of a system: its root folder keeps them.
#[derive(Default)]
pub(super) struct Index {
    generation: u64,
    /// The versions of each parent, by the parent's address, in the order
    /// of the tree.
    versions: HashMap<*const FileData, Vec<FileDataRef>>,
    /// The parent of each version, by the version's address.
    parents: HashMap<*const FileData, FileDataRef>,
}

/// A group: the parent and its other versions (at least one).
struct Group {
    parent: FileDataRef,
    versions: Vec<FileDataRef>,
}

impl Group {
    /// The version launched, edited and shown for the group.
    fn default_version(&self) -> &FileDataRef {
        let md = self.parent.metadata.borrow();
        let path = md.get_opt(DEFAULT_KEY).unwrap_or_default();
        self.versions
            .iter()
            .find(|v| !path.is_empty() && v.get_path() == path)
            .unwrap_or(&self.parent)
    }
}

/// The parent of each game of `games`, before chains are followed.
fn own_parents(system: &SystemData, games: &[FileDataRef]) -> Vec<Option<usize>> {
    let paths: Vec<&str> = games.iter().map(|g| g.get_path()).collect();
    let mut by_path: HashMap<&str, usize> = HashMap::with_capacity(paths.len());
    for (i, path) in paths.iter().enumerate() {
        by_path.entry(path).or_insert(i);
    }

    let mut out = if system.get_mister_spec().is_some() {
        arcade_versions::parents(&paths)
    } else {
        vec![None; games.len()]
    };

    if system.has_platform_id(PlatformId::Arcade) || system.has_platform_id(PlatformId::Neogeo) {
        // (an MRA's name is not a set's: its folder has told)
        let stems: Vec<Option<_>> = paths
            .iter()
            .map(|p| (!p.to_ascii_lowercase().ends_with(".mra")).then(|| path_stem(p)))
            .collect();
        let names: Vec<&str> = stems.iter().flatten().map(AsRef::as_ref).collect();
        let clones = mame_names::clones_of(&names);
        for (i, stem) in stems.iter().enumerate() {
            let Some(parent) = stem.as_ref().and_then(|s| clones.get(s.as_ref())) else {
                continue;
            };
            let roots = [games[i].storage_root(), system.get_start_path()];
            out[i] = roots.iter().find_map(|root| {
                system
                    .get_extensions()
                    .iter()
                    .find_map(|ext| by_path.get(format!("{root}/{parent}{ext}").as_str()))
                    .copied()
            });
        }
    }

    for (i, game) in games.iter().enumerate() {
        let md = game.metadata.borrow();
        if let Some(parent) = md.get_opt(PARENT_KEY).filter(|p| !p.is_empty()) {
            out[i] = by_path.get(parent).copied();
        }
    }
    out
}

/// The first parent of `i`, following the parents of its parents; `None`
/// for a game without one, or in a circle.
fn first_parent(parents: &[Option<usize>], i: usize) -> Option<usize> {
    let mut at = parents[i]?;
    for _ in 0..parents.len() {
        match parents[at] {
            Some(next) => at = next,
            None => return (at != i).then_some(at),
        }
    }
    None
}

impl Index {
    fn of(root: &FileData) -> Self {
        let mut index = Self {
            generation: GENERATION.with(Cell::get),
            ..Self::default()
        };
        let games = root.get_files_recursive(FileType::Game.mask(), false);
        let system = root.get_system();
        let parents = own_parents(&system, &games);
        for (i, game) in games.iter().enumerate() {
            if let Some(p) = first_parent(&parents, i) {
                index.parents.insert(Rc::as_ptr(game), games[p].clone());
                index
                    .versions
                    .entry(Rc::as_ptr(&games[p]))
                    .or_default()
                    .push(game.clone());
            }
        }
        index
    }
}

impl FileData {
    /// The groups of the system whose root folder this is.
    fn version_index(&self) -> Option<Ref<'_, Index>> {
        let cell = &self.folder.as_ref()?.versions;
        let current = GENERATION.with(Cell::get);
        if cell
            .borrow()
            .as_ref()
            .is_none_or(|i| i.generation != current)
        {
            let index = Index::of(self);
            *cell.borrow_mut() = Some(Box::new(index));
        }
        Ref::filter_map(cell.borrow(), |i| i.as_deref()).ok()
    }

    /// The group this game (or the source of this collection entry) is
    /// in; `None` when it has no other version, or games are not grouped.
    fn version_group(self: &Rc<Self>) -> Option<Group> {
        if self.get_type() != FileType::Game || !enabled() {
            return None;
        }
        let source = self.get_source_file_data();
        let system = source.system.upgrade()?;
        let index = system.root_folder_opt()?.version_index()?;
        let parent = index.parents.get(&Rc::as_ptr(&source)).unwrap_or(&source);
        let versions = index.versions.get(&Rc::as_ptr(parent))?.clone();
        Some(Group {
            parent: parent.clone(),
            versions,
        })
    }

    /// `getParentGame()`: the game this file is a version of, whose media
    /// it shows when it has none.
    pub(super) fn get_parent_game(&self) -> Option<FileDataRef> {
        if self.get_type() != FileType::Game || !enabled() {
            return None;
        }
        let source: *const Self = match &self.collection {
            Some(c) => Rc::as_ptr(&c.source_file_data),
            None => self,
        };
        let system = match &self.collection {
            Some(c) => c.source_file_data.system.upgrade()?,
            None => self.system.upgrade()?,
        };
        let index = system.root_folder_opt()?.version_index()?;
        index.parents.get(&source).cloned()
    }

    /// `hasVersions()`: this is the entry of a group, its parent or its
    /// default version.
    #[must_use]
    pub fn has_versions(self: &Rc<Self>) -> bool {
        self.version_group().is_some_and(|group| {
            let source = self.get_source_file_data();
            source == group.parent || source == *group.default_version()
        })
    }

    /// `getDefaultVersion()`: the version launched and edited for this
    /// entry of a group; this entry for any other game.
    #[must_use]
    pub fn get_default_version(self: &Rc<Self>) -> FileDataRef {
        let Some(group) = self.version_group() else {
            return self.clone();
        };
        let source = self.get_source_file_data();
        let default = group.default_version();
        if *default == source || source != group.parent {
            self.clone()
        } else {
            default.clone()
        }
    }

    /// `setDefaultVersion(version)`, on any game of the group.
    pub fn set_default_version(self: &Rc<Self>, version: &FileDataRef) {
        let Some(group) = self.version_group() else {
            return;
        };
        let version = version.get_source_file_data();
        let value = if version == group.parent {
            ""
        } else {
            version.get_path()
        };
        let current = group.parent.metadata.borrow();
        let same = current.get_opt(DEFAULT_KEY).unwrap_or_default() == value;
        drop(current);
        if !same {
            group.parent.metadata.borrow_mut().set(DEFAULT_KEY, value);
        }
    }

    /// The versions of the group of this game, the default one first, then
    /// the parent and the others; empty for a game without versions.
    #[must_use]
    pub fn get_versions(self: &Rc<Self>) -> Vec<FileDataRef> {
        let Some(group) = self.version_group() else {
            return Vec::new();
        };
        let default = group.default_version().clone();
        let mut out = vec![default.clone()];
        out.extend(
            std::iter::once(group.parent)
                .chain(group.versions)
                .filter(|v| *v != default),
        );
        out
    }

    /// Whether this game and `other` are versions of one game.
    #[must_use]
    pub fn is_version_of(self: &Rc<Self>, other: &FileDataRef) -> bool {
        match (self.version_group(), other.version_group()) {
            (Some(a), Some(b)) => a.parent == b.parent,
            _ => false,
        }
    }

    /// `askVersionAtLaunch()`: the versions are listed at launch.
    #[must_use]
    pub fn asks_version_at_launch(self: &Rc<Self>) -> bool {
        self.get_source_file_data()
            .get_system()
            .get_bool_setting(ASK)
    }
}

/// Batocera's grouping of a displayed list: leaves in `out` one entry per
/// group. `shown` tells whether the list would show a game (not hidden,
/// not filtered out); `scores`, when not empty, has a value per entry of
/// `out` and stays so.
///
/// The entry is the default version when it is listed, else the parent. In
/// a collection, which may hold any versions, else the first one listed.
/// In a game system the versions listed away from their parent (another
/// folder) stay out: the parent's folder shows the group. When the list
/// leaves the parent out, the first version listed stands for the group.
///
/// Not in Batocera: a sub-folder holding only such versions is left out
/// too (a MiSTer's `_alternatives`, whose folders would open on nothing).
pub(super) fn group_list<T: Copy>(
    system: &SystemData,
    out: &mut Vec<FileDataRef>,
    scores: &mut Vec<T>,
    shown: &dyn Fn(&FileDataRef) -> bool,
) {
    let mut listed: HashMap<*const FileData, (Group, Vec<FileDataRef>)> = HashMap::new();
    for item in out.iter().filter(|i| i.get_type() == FileType::Game) {
        if let Some(group) = item.version_group() {
            listed
                .entry(Rc::as_ptr(&group.parent))
                .or_insert_with(|| (group, Vec::new()))
                .1
                .push(item.get_source_file_data());
        }
    }

    let mut left_out: HashSet<*const FileData> = HashSet::new();
    for (group, listed) in listed.values() {
        let default = group.default_version();
        let parent = &group.parent;
        let away = !system.is_collection() && !listed.contains(parent) && shown(parent);
        let entry = if away {
            None
        } else if listed.contains(default) {
            Some(default)
        } else if listed.contains(parent) {
            Some(parent)
        } else {
            listed.first()
        };
        left_out.extend(listed.iter().filter(|v| Some(*v) != entry).map(Rc::as_ptr));
    }

    let mut kept = out.iter().map(|item| match item.get_type() {
        FileType::Game => !left_out.contains(&Rc::as_ptr(&item.get_source_file_data())),
        FileType::Folder => {
            system.is_collection() || !item.has_children() || folder_shows(item, shown)
        }
        FileType::Placeholder => true,
    });
    if scores.is_empty() {
        let kept: Vec<bool> = kept.collect();
        let mut kept = kept.into_iter();
        out.retain(|_| kept.next().unwrap_or(true));
    } else {
        let kept: Vec<bool> = kept.by_ref().collect();
        let mut of_scores = kept.iter();
        scores.retain(|_| of_scores.next().copied().unwrap_or(true));
        let mut of_items = kept.iter();
        out.retain(|_| of_items.next().copied().unwrap_or(true));
    }
}

/// Whether `folder` holds something else than versions whose parent is
/// shown in another folder.
fn folder_shows(folder: &FileData, shown: &dyn Fn(&FileDataRef) -> bool) -> bool {
    let children = folder.get_children();
    children.iter().any(|child| match child.get_type() {
        FileType::Folder => folder_shows(child, shown),
        FileType::Game => child.version_group().is_none_or(|group| {
            group.parent == *child || children.contains(&group.parent) || !shown(&group.parent)
        }),
        FileType::Placeholder => false,
    })
}

/// The cell of a folder's [`Index`]: a pointer, empty until a list is
/// grouped.
pub(super) type IndexCell = RefCell<Option<Box<Index>>>;

#[cfg(test)]
mod tests;
