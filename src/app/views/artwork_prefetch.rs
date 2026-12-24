//! The artwork of the entries around the selected one, made ready while
//! the list is at rest: not an ES file, re-implemented from the behaviour
//! of Degauss's image preparation (its README and release notes; Degauss's
//! code is not used).
//!
//! PREPARE NEARBY ARTWORK (`PreloadNeighbourArtwork`, on by default by
//! the owner's decision of 2026-12-24, after it was measured on the
//! DE10-Nano; ES and Batocera read a game's artwork when it is selected):
//! 250 ms after
//! the selection settles, the artwork of the two next entries in the
//! direction of the last move, the previous one, then a third next one, is
//! read and decoded by the texture loader's thread, one image at a time,
//! 250 ms apart. Moving to one of them shows its picture at once.
//!
//! What exists already does not cover this: the start-up loader pool loads
//! the systems, the deferred images only what the page shows.
//!
//! Bounded: the last [`HELD`] textures made ready are kept, and none is
//! asked for once the textures take half of `MaxVRAM`. No thread and no
//! timer of its own (`power_saver::wake_in`), nothing while a list
//! scrolls; off, one settings read per update.

use std::collections::VecDeque;
use std::rc::Rc;

use crate::app::views::gamelist::i_game_list_view::IGameListView;
use crate::core::gui_component::ComponentId;
use crate::core::resources::texture_resource::{self, TextureResource};
use crate::core::{power_saver, settings};

/// The setting turning it on.
pub const SETTING: &str = "PreloadNeighbourArtwork";

/// Degauss's rest before the first image, and between two images.
const STEP_MS: i32 = 250;

/// The entries made ready, in order: their distance to the selected one in
/// the direction of the last move.
const OFFSETS: [i32; 4] = [1, 2, -1, 3];

/// The textures kept: those of the four entries around the selection and
/// of the last ones passed (an image, a thumbnail and a marquee each).
const HELD: usize = 16;

/// The selection of a list: its view, the selected entry and the number of
/// entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    view: ComponentId,
    index: usize,
    count: usize,
}

/// What [`ArtworkPrefetch::advance`] made ready.
#[derive(Default)]
pub struct ArtworkPrefetch {
    place: Option<Place>,
    /// The last move went backwards.
    backwards: bool,
    /// Milliseconds since the selection settled, or the last image.
    rest: i32,
    /// The next one of [`OFFSETS`].
    next: usize,
    /// The textures of the current entry not asked for yet.
    waiting: Vec<Rc<TextureResource>>,
    held: VecDeque<Rc<TextureResource>>,
}

impl ArtworkPrefetch {
    /// One update of the list shown (`None`: another screen). `delta_time`
    /// in milliseconds.
    pub fn advance(&mut self, view: Option<&dyn IGameListView>, delta_time: i32) {
        let Some(view) = view else {
            if self.place.is_some() {
                *self = Self::default();
            }
            return;
        };
        let Some((index, count)) = view.cursor_place() else {
            // the list moves (every press makes it move until the button is
            // released): what is ready is kept for where it stops
            self.rest = 0;
            return;
        };
        let place = Place {
            view: view.id(),
            index,
            count,
        };
        if self.place != Some(place) {
            if let Some(old) = self.place.filter(|o| o.view == place.view) {
                self.backwards = moved_backwards(old.index, place.index, place.count);
            }
            self.place = Some(place);
            self.waiting.clear();
            self.next = 0;
            self.rest = 0;
            power_saver::wake_in(STEP_MS);
            return;
        }
        if self.waiting.is_empty() && self.next == OFFSETS.len() {
            return;
        }
        self.rest += delta_time.max(0);
        if self.rest < STEP_MS {
            power_saver::wake_in(STEP_MS - self.rest);
            return;
        }
        self.rest = 0;
        self.make_ready(view, place);
        if !self.waiting.is_empty() || self.next < OFFSETS.len() {
            power_saver::wake_in(STEP_MS);
        }
    }

    /// Queues the next image, of the next entry having one to read.
    fn make_ready(&mut self, view: &dyn IGameListView, place: Place) {
        let budget = usize::try_from(settings::get_int("MaxVRAM")).unwrap_or(0) << 20;
        if texture_resource::get_total_mem_usage() > budget / 2 {
            self.waiting.clear();
            self.next = OFFSETS.len();
            return;
        }
        loop {
            while let Some(texture) = self.waiting.pop() {
                let queued = texture.preload();
                if !self.held.iter().any(|t| Rc::ptr_eq(t, &texture)) {
                    self.held.push_back(texture);
                    if self.held.len() > HELD {
                        self.held.pop_front();
                    }
                }
                if queued {
                    return;
                }
            }
            let Some(&offset) = OFFSETS.get(self.next) else {
                return;
            };
            self.next += 1;
            let offset = if self.backwards { -offset } else { offset };
            if let Some(index) = neighbour(place, offset) {
                self.waiting = view.prefetch_artwork(index);
                // (`pop` takes the last)
                self.waiting.reverse();
            }
        }
    }

    /// The textures kept (tests).
    #[cfg(test)]
    fn held(&self) -> usize {
        self.held.len()
    }
}

/// The entry `offset` away from the selected one, a list going round;
/// none in a list shorter than that.
fn neighbour(place: Place, offset: i32) -> Option<usize> {
    let distance = offset.unsigned_abs() as usize;
    if distance >= place.count {
        return None;
    }
    let step = if offset < 0 {
        place.count - distance
    } else {
        distance
    };
    Some((place.index + step) % place.count)
}

/// Whether going from entry `from` to `to` moves up a list that goes
/// round: the shorter way.
fn moved_backwards(from: usize, to: usize, count: usize) -> bool {
    if count == 0 {
        return false;
    }
    let forwards = (to + count - from.min(count)) % count;
    forwards > count / 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::views::view_controller::test_util::*;
    use crate::core::gui_component::GuiComponent;

    #[test]
    fn neighbours_go_round_the_list() {
        let view = crate::core::gui_component::GuiComponentBase::new().id();
        let place = |index, count| Place { view, index, count };
        assert_eq!(neighbour(place(0, 5), 1), Some(1));
        assert_eq!(neighbour(place(4, 5), 2), Some(1));
        assert_eq!(neighbour(place(0, 5), -1), Some(4));
        assert_eq!(neighbour(place(0, 2), 2), None);
        assert_eq!(neighbour(place(0, 1), 1), None);
        assert!(!moved_backwards(1, 2, 9));
        assert!(moved_backwards(2, 1, 9));
        assert!(moved_backwards(0, 8, 9));
        assert!(!moved_backwards(8, 0, 9));
        assert!(!moved_backwards(0, 0, 0));
    }

    /// At rest, one image every 250 ms; nothing while the selection moves.
    #[test]
    fn images_are_made_ready_at_rest() {
        let env = setup();
        settings::set_int("MaxVRAM", 100);
        let names: Vec<String> = (0..6).map(|i| format!("{i}.nes")).collect();
        let files: Vec<&str> = names.iter().map(String::as_str).collect();
        let system = add_system(&env, "nes", &files);
        let root = system.get_root_folder().clone();
        for (i, game) in root.get_children().iter().enumerate() {
            let path = format!("{}/art{i}.png", env.roms);
            let mut png = image::RgbaImage::new(4, 4);
            png.fill(200);
            png.save(&path).unwrap();
            game.metadata.borrow_mut().set("image", &path);
        }
        let mut view =
            crate::app::views::gamelist::detailed_game_list_view::DetailedGameListView::new(&root);
        let mut p = ArtworkPrefetch::default();
        p.advance(Some(&view), 16);
        p.advance(Some(&view), 200);
        assert_eq!(p.held(), 0);
        p.advance(Some(&view), 60);
        assert_eq!(p.held(), 1);
        p.advance(Some(&view), 100);
        assert_eq!(p.held(), 1);
        // the four around it, then nothing more
        for _ in 0..8 {
            p.advance(Some(&view), 250);
        }
        assert_eq!(p.held(), 4);
        // the next entry is one of them: its texture is the one kept
        let game = root.get_children()[1].clone();
        view.set_cursor(&game, false);
        p.advance(Some(&view), 1000);
        assert_eq!(p.held(), 4);
        for _ in 0..8 {
            p.advance(Some(&view), 250);
        }
        // (the entry left and a new third next one)
        assert_eq!(p.held(), 6);
        // a button held: the list moves, what is ready stays
        view.input(&keyboard(), key("down", 1));
        p.advance(Some(&view), 250);
        assert_eq!(p.held(), 6);
        view.input(&keyboard(), key("down", 0));
        // another screen: everything let go
        p.advance(None, 16);
        assert_eq!(p.held(), 0);
        // no room
        settings::set_int("MaxVRAM", 0);
        p.advance(Some(&view), 16);
        p.advance(Some(&view), 250);
        assert!(p.held() <= 1);
    }
}
