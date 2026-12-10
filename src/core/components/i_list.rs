//! Port of `es-core/src/components/IList.h`.
//!
//! `IList<EntryData, UserData>` is a class template deriving from
//! `GuiComponent` in ES, with two virtual hooks (`onCursorChanged`,
//! `onScroll`). Here it is split in two:
//!
//! * [`IList<E, U>`]: IList's data members (entries, cursor, scroll tier
//!   state, title overlay). The concrete list embeds it as a field, next to
//!   its own `GuiComponentBase`. The fields ES declares `protected` are
//!   `pub` so the concrete lists (in other modules) can use them like ES's
//!   derived classes do (`mEntries`, `mCursor`, `mScrollTier`, ...).
//! * [`IListComponent`]: IList's member functions. The concrete list
//!   implements the two accessors ([`IListComponent::ilist`] /
//!   [`IListComponent::ilist_mut`]) and overrides the virtual hooks it
//!   needs; every other method is provided, so `self.list_input(1)` in the
//!   concrete list calls back into its own `on_cursor_changed` exactly like
//!   ES's virtual dispatch.
//!
//! How a concrete list plugs in (`ComponentList`, `TextListComponent`,
//! `ImageGridComponent`):
//!
//! ```ignore
//! pub struct TextListComponent<T> {
//!     base: GuiComponentBase,
//!     list: IList<TextListData, T>,
//!     // ...
//! }
//!
//! impl<T: PartialEq + Clone + 'static> IListComponent for TextListComponent<T> {
//!     type EntryData = TextListData;
//!     type UserData = T;
//!     fn ilist(&self) -> &IList<TextListData, T> { &self.list }
//!     fn ilist_mut(&mut self) -> &mut IList<TextListData, T> { &mut self.list }
//!     fn on_cursor_changed(&mut self, state: CursorState) { /* ... */ }
//!     fn on_scroll(&mut self, _amt: i32) { /* play the scroll sound */ }
//! }
//!
//! // GuiComponent::update: self.list_update(delta_time); ...
//! // GuiComponent::render: ...; self.list_render_title_overlay(&trans);
//! // GuiComponent::input: return self.list_input(-1); ...
//! ```
//!
//! Per-frame cost is O(1) in the number of entries: `list_update` only
//! touches the scroll state, and the title overlay (two letters of the
//! selected name) keeps its text cache until the letters change (ES rebuilds
//! it every frame).

use std::rc::Rc;

use super::image_component::ImageComponent;
use crate::core::gui_component::GuiComponent;
use crate::core::math::Transform;
use crate::core::power_saver;
use crate::core::renderer;
use crate::core::resources::font::{DEFAULT_LINE_SPACING, Font, TextCache, font_size_large};

/// `enum CursorState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorState {
    /// `CURSOR_STOPPED`
    Stopped,
    /// `CURSOR_SCROLLING`
    Scrolling,
}

/// `enum ListLoopType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListLoopType {
    /// `LIST_ALWAYS_LOOP`
    AlwaysLoop,
    /// `LIST_PAUSE_AT_END`
    PauseAtEnd,
    /// `LIST_NEVER_LOOP`
    NeverLoop,
}

/// `struct ScrollTier`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollTier {
    /// how long we stay on this level before going to the next
    pub length: i32,
    /// how long between scrolls
    pub scroll_delay: i32,
}

/// `struct ScrollTierList`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollTierList {
    pub count: i32,
    pub tiers: &'static [ScrollTier],
}

// default scroll tiers
pub const QUICK_SCROLL_TIERS: [ScrollTier; 4] = [
    ScrollTier {
        length: 500,
        scroll_delay: 500,
    },
    ScrollTier {
        length: 2000,
        scroll_delay: 114,
    },
    ScrollTier {
        length: 4000,
        scroll_delay: 32,
    },
    ScrollTier {
        length: 0,
        scroll_delay: 16,
    },
];
/// `LIST_SCROLL_STYLE_QUICK`.
pub static LIST_SCROLL_STYLE_QUICK: ScrollTierList = ScrollTierList {
    count: 4,
    tiers: &QUICK_SCROLL_TIERS,
};

pub const SLOW_SCROLL_TIERS: [ScrollTier; 2] = [
    ScrollTier {
        length: 500,
        scroll_delay: 500,
    },
    ScrollTier {
        length: 0,
        scroll_delay: 200,
    },
];
/// `LIST_SCROLL_STYLE_SLOW`.
pub static LIST_SCROLL_STYLE_SLOW: ScrollTierList = ScrollTierList {
    count: 2,
    tiers: &SLOW_SCROLL_TIERS,
};

/// `IList::Entry`.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry<E, U> {
    pub name: String,
    pub object: U,
    pub data: E,
}

/// The title overlay text cache kept between frames (see the module docs).
struct TitleOverlayCache {
    /// The (at most two) bytes of the name the cache shows; empty for "??".
    key: Vec<u8>,
    cache: TextCache,
    /// The color last applied to `cache`.
    color: u32,
}

/// The data members of ES's `IList<EntryData, UserData>` (see the module
/// docs). ES's unused `mEntry` member is not kept.
pub struct IList<E, U> {
    pub cursor: i32,
    pub viewport_top: i32,

    pub scroll_tier: i32,
    pub scroll_velocity: i32,

    pub scroll_tier_accumulator: i32,
    pub scroll_cursor_accumulator: i32,

    pub title_overlay_opacity: u8,
    pub gradient: ImageComponent,
    pub title_overlay_font: Option<Rc<Font>>,

    pub tier_list: &'static ScrollTierList,
    pub loop_type: ListLoopType,

    pub entries: Vec<Entry<E, U>>,

    title_overlay_cache: Option<TitleOverlayCache>,
}

impl<E, U> Default for IList<E, U> {
    /// `IList(window)`: quick scroll tiers, pause at the end.
    fn default() -> Self {
        Self::new(&LIST_SCROLL_STYLE_QUICK, ListLoopType::PauseAtEnd)
    }
}

impl<E, U> IList<E, U> {
    /// `IList(window, tierList, loopType)`.
    pub fn new(tier_list: &'static ScrollTierList, loop_type: ListLoopType) -> Self {
        let mut gradient = ImageComponent::new();
        gradient.set_resize(
            renderer::get_screen_width() as f32,
            renderer::get_screen_height() as f32,
        );
        gradient.set_image(":/scroll_gradient.png", false);
        Self {
            cursor: 0,
            viewport_top: 0,
            scroll_tier: 0,
            scroll_velocity: 0,
            scroll_tier_accumulator: 0,
            scroll_cursor_accumulator: 0,
            title_overlay_opacity: 0x00,
            gradient,
            title_overlay_font: Some(Font::get(
                font_size_large() as i32,
                Font::get_default_path(),
            )),
            tier_list,
            loop_type,
            entries: Vec::new(),
            title_overlay_cache: None,
        }
    }

    /// `size()`.
    #[inline]
    pub fn size(&self) -> i32 {
        self.entries.len() as i32
    }
}

/// The member functions of ES's `IList` (see the module docs): two
/// accessors to implement, the virtual hooks `on_cursor_changed` /
/// `on_scroll` to override, and the provided template methods.
///
/// The provided methods must not be overridden.
pub trait IListComponent {
    /// `EntryData`.
    type EntryData;
    /// `UserData`.
    type UserData;

    fn ilist(&self) -> &IList<Self::EntryData, Self::UserData>;
    fn ilist_mut(&mut self) -> &mut IList<Self::EntryData, Self::UserData>;

    // virtual ---------------------------------------------------------------

    /// `onCursorChanged`.
    fn on_cursor_changed(&mut self, _state: CursorState) {}

    /// `onScroll`.
    fn on_scroll(&mut self, _amt: i32) {}

    // public ----------------------------------------------------------------

    /// `isScrolling`.
    fn is_scrolling(&self) -> bool {
        let l = self.ilist();
        l.scroll_velocity != 0 && l.scroll_tier > 0
    }

    /// `getScrollingVelocity`.
    fn get_scrolling_velocity(&self) -> i32 {
        self.ilist().scroll_velocity
    }

    /// `stopScrolling(focusLost = false)`.
    fn stop_scrolling(&mut self, focus_lost: bool) {
        if focus_lost {
            // force remove overlay (large two letter display in center) when user scrolls
            // at max speed through list and then abruptly leaves the system
            self.ilist_mut().title_overlay_opacity = 0;
        }
        self.list_input(0);
        self.on_cursor_changed(CursorState::Stopped);
    }

    /// `clear`.
    fn clear(&mut self) {
        let l = self.ilist_mut();
        l.entries.clear();
        l.cursor = 0;
        self.list_input(0);
        self.on_cursor_changed(CursorState::Stopped);
    }

    /// `getSelectedName`.
    #[cfg(test)]
    fn get_selected_name(&self) -> &str {
        let l = self.ilist();
        debug_assert!(l.size() > 0);
        &l.entries[l.cursor as usize].name
    }

    /// `getSelected`.
    fn get_selected(&self) -> &Self::UserData {
        let l = self.ilist();
        debug_assert!(l.size() > 0);
        &l.entries[l.cursor as usize].object
    }

    /// `setCursor(const_iterator&)`: the iterator is an index here.
    fn set_cursor_index(&mut self, index: usize) {
        debug_assert!(index < self.ilist().entries.len());
        self.ilist_mut().cursor = index as i32;
        self.on_cursor_changed(CursorState::Stopped);
    }

    /// `setCursor(const UserData&)`: returns true if successful (select is
    /// in our list), false if not.
    fn set_cursor(&mut self, obj: &Self::UserData) -> bool
    where
        Self::UserData: PartialEq,
    {
        let Some(i) = self.ilist().entries.iter().position(|e| e.object == *obj) else {
            return false;
        };
        self.ilist_mut().cursor = i as i32;
        self.on_cursor_changed(CursorState::Stopped);
        true
    }

    /// `setViewportTop`.
    fn set_viewport_top(&mut self, index: i32) {
        self.ilist_mut().viewport_top = index;
    }

    /// `getViewportTop`.
    fn get_viewport_top(&self) -> i32 {
        self.ilist().viewport_top
    }

    // entry management

    /// `add`.
    fn add(&mut self, e: Entry<Self::EntryData, Self::UserData>) {
        self.ilist_mut().entries.push(e);
    }

    /// `remove(const UserData&)`.
    fn remove(&mut self, obj: &Self::UserData) -> bool
    where
        Self::UserData: PartialEq,
    {
        let Some(i) = self.ilist().entries.iter().position(|e| e.object == *obj) else {
            return false;
        };
        self.remove_at(i);
        true
    }

    /// `size()`: the number of entries.
    fn size(&self) -> i32 {
        self.ilist().size()
    }

    // protected -------------------------------------------------------------

    /// `remove(const_iterator&)`.
    ///
    /// ES quirk: `onCursorChanged` runs before the entry is erased, so it
    /// still sees the removed entry.
    fn remove_at(&mut self, index: usize) {
        let l = self.ilist_mut();
        if l.cursor > 0 && index as i32 <= l.cursor {
            l.cursor -= 1;
            self.on_cursor_changed(CursorState::Stopped);
        }

        self.ilist_mut().entries.remove(index);
    }

    /// `listInput`: a velocity of 0 = stop scrolling. Returns true if the
    /// cursor moved.
    fn list_input(&mut self, velocity: i32) -> bool {
        power_saver::set_state(velocity == 0);

        // generate an onCursorChanged event in the stopped state when the user lets go of the key
        if velocity == 0 && self.ilist().scroll_velocity != 0 {
            self.on_cursor_changed(CursorState::Stopped);
        }

        let l = self.ilist_mut();
        l.scroll_velocity = velocity;
        l.scroll_tier = 0;
        l.scroll_tier_accumulator = 0;
        l.scroll_cursor_accumulator = 0;

        let prev_cursor = l.cursor;
        let amt = l.scroll_velocity;
        self.scroll(amt);
        prev_cursor != self.ilist().cursor
    }

    /// `listUpdate`.
    fn list_update(&mut self, delta_time: i32) {
        let l = self.ilist_mut();

        // update the title overlay opacity
        let dir = if l.scroll_tier >= l.tier_list.count - 1 {
            1
        } else {
            -1
        }; // fade in if scroll tier is >= 1, otherwise fade out
        let op = i32::from(l.title_overlay_opacity) + delta_time * dir; // we just do a 1-to-1 time -> opacity, no scaling
        let opacity = if op >= 255 {
            255
        } else if op <= 0 {
            0
        } else {
            op as u8
        };
        // MiSTerStation (frame elision): the overlay fading, the cursor
        // stepping on its own while a direction is held (static frames
        // between the steps)
        if opacity != l.title_overlay_opacity {
            crate::core::frame_elision::request();
        }
        l.title_overlay_opacity = opacity;

        if l.scroll_velocity == 0 || l.size() < 2 {
            return;
        }
        crate::core::frame_elision::request();

        // Cap the delta time used for scrolling to prevent multiple scroll jumps
        // after a long-blocking frame (e.g., slow NAS I/O)
        let max_scroll_delta = l.tier_list.tiers[l.scroll_tier as usize].scroll_delay;
        let scroll_delta = if delta_time > max_scroll_delta {
            max_scroll_delta
        } else {
            delta_time
        };

        l.scroll_cursor_accumulator += scroll_delta;
        l.scroll_tier_accumulator += scroll_delta;

        // we delay scrolling until after scroll tier has updated so isScrolling() returns accurately during onCursorChanged callbacks
        // we don't just do scroll tier first because it would not catch the scrollDelay == tier length case
        let mut scroll_count = 0;
        while l.scroll_cursor_accumulator >= l.tier_list.tiers[l.scroll_tier as usize].scroll_delay
        {
            l.scroll_cursor_accumulator -= l.tier_list.tiers[l.scroll_tier as usize].scroll_delay;
            scroll_count += 1;
        }

        // are we ready to go even FASTER?
        while l.scroll_tier < l.tier_list.count - 1
            && l.scroll_tier_accumulator >= l.tier_list.tiers[l.scroll_tier as usize].length
        {
            l.scroll_tier_accumulator -= l.tier_list.tiers[l.scroll_tier as usize].length;
            l.scroll_tier += 1;
        }

        // MiSTerStation (half-size motion frames, see `renderer::hold_motion`):
        // the next step is still to come, the pause between two steps is part
        // of the motion
        if scroll_count == 0 {
            renderer::hold_motion();
        }

        // actually perform the scrolling
        for _ in 0..scroll_count {
            let amt = self.ilist().scroll_velocity;
            self.scroll(amt);
        }
    }

    /// `listRenderTitleOverlay`.
    fn list_render_title_overlay(&mut self, _trans: &Transform) {
        let l = self.ilist_mut();
        let Some(font) = l.title_overlay_font.clone() else {
            return;
        };
        if l.size() == 0 || l.title_overlay_opacity == 0 {
            return;
        }

        // ES doesn't cache this ("only two letters"); the cache is kept
        // until the letters change and recolored when the opacity does.
        let name = l.entries[l.cursor as usize].name.as_str();
        // ES bug fixed: ES's `substr(0, 2)` cuts bytes, so a name starting
        // with a character of 3 or 4 bytes (CJK, symbols) showed the garbage
        // decoded from half a character. The cut is moved to the end of that
        // character; ASCII and 2-byte starts are cut like ES.
        let key = if name.len() >= 2 {
            let mut end = 2;
            while !name.is_char_boundary(end) {
                end += 1;
            }
            &name[..end]
        } else {
            ""
        };
        let color = 0xFFFFFF00 | u32::from(l.title_overlay_opacity);
        let stale = l
            .title_overlay_cache
            .as_ref()
            .is_none_or(|c| c.key != key.as_bytes());
        if stale {
            let text = if key.is_empty() { "??" } else { key };

            let mut off = font.size_text(text, DEFAULT_LINE_SPACING);
            off.x = (renderer::get_screen_width() as f32 - off.x) * 0.5;
            off.y = (renderer::get_screen_height() as f32 - off.y) * 0.5;

            let cache = font.build_text_cache_at(text, off.x, off.y, color);
            l.title_overlay_cache = Some(TitleOverlayCache {
                key: key.as_bytes().to_vec(),
                cache,
                color,
            });
        }

        let ident_trans = Transform::IDENTITY;

        l.gradient.set_opacity(l.title_overlay_opacity);
        l.gradient.render(&ident_trans);

        if let Some(c) = &mut l.title_overlay_cache {
            if c.color != color {
                c.cache.set_color(color);
                c.color = color;
            }
            font.render_text_cache(Some(&c.cache)); // relies on mGradient's render for Renderer::setMatrix()
        }
    }

    /// `scroll`.
    fn scroll(&mut self, amt: i32) {
        let l = self.ilist_mut();
        if l.scroll_velocity == 0 || l.size() < 2 {
            return;
        }

        let mut cursor = l.cursor + amt;
        let abs_amt = if amt < 0 { -amt } else { amt };

        // stop at the end if we've been holding down the button for a long time or
        // we're scrolling faster than one item at a time (e.g. page up/down)
        // otherwise, loop around
        if (l.loop_type == ListLoopType::PauseAtEnd && (l.scroll_tier > 0 || abs_amt > 1))
            || l.loop_type == ListLoopType::NeverLoop
        {
            if cursor < 0 {
                cursor = 0;
                l.scroll_velocity = 0;
                l.scroll_tier = 0;
            } else if cursor >= l.size() {
                cursor = l.size() - 1;
                l.scroll_velocity = 0;
                l.scroll_tier = 0;
            }
        } else {
            while cursor < 0 {
                cursor += l.size();
            }
            while cursor >= l.size() {
                cursor -= l.size();
            }
        }

        if cursor != l.cursor {
            self.on_scroll(abs_amt);
        }

        let l = self.ilist_mut();
        l.cursor = cursor;
        let state = if l.scroll_tier > 0 {
            CursorState::Scrolling
        } else {
            CursorState::Stopped
        };
        self.on_cursor_changed(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util::{self, Recorder};
    use crate::core::gui_component::GuiComponentBase;

    /// A list recording its hook calls.
    struct TestList {
        base: GuiComponentBase,
        list: IList<(), i32>,
        changes: Vec<(i32, CursorState)>,
        scrolls: Vec<i32>,
    }

    impl TestList {
        fn new(n: i32, tiers: &'static ScrollTierList, loop_type: ListLoopType) -> Self {
            let mut l = Self {
                base: GuiComponentBase::new(),
                list: IList::new(tiers, loop_type),
                changes: Vec::new(),
                scrolls: Vec::new(),
            };
            for i in 0..n {
                l.add(Entry {
                    name: format!("entry {i}"),
                    object: i,
                    data: (),
                });
            }
            l
        }
    }

    impl GuiComponent for TestList {
        fn base(&self) -> &GuiComponentBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut GuiComponentBase {
            &mut self.base
        }
    }

    impl IListComponent for TestList {
        type EntryData = ();
        type UserData = i32;
        fn ilist(&self) -> &IList<(), i32> {
            &self.list
        }
        fn ilist_mut(&mut self) -> &mut IList<(), i32> {
            &mut self.list
        }
        fn on_cursor_changed(&mut self, state: CursorState) {
            self.changes.push((self.list.cursor, state));
        }
        fn on_scroll(&mut self, amt: i32) {
            self.scrolls.push(amt);
        }
    }

    fn quick(n: i32) -> TestList {
        TestList::new(n, &LIST_SCROLL_STYLE_QUICK, ListLoopType::PauseAtEnd)
    }

    #[test]
    fn quick_tiers_accelerate_over_time() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut l = quick(1000);
        assert!(l.list_input(1));
        assert_eq!(l.list.cursor, 1);
        assert_eq!(l.changes, vec![(1, CursorState::Stopped)]);
        assert!(!l.is_scrolling());

        // tier 0: one scroll every 500ms, then tier 1
        l.list_update(499);
        assert_eq!(l.list.cursor, 1);
        l.list_update(1);
        assert_eq!(l.list.cursor, 2);
        assert_eq!(l.list.scroll_tier, 1);
        // the tier changes before the scroll: the scroll reports SCROLLING
        assert_eq!(*l.changes.last().unwrap(), (2, CursorState::Scrolling));
        assert!(l.is_scrolling());

        // tier 1: every 114ms for 2000ms
        l.list_update(114);
        assert_eq!(l.list.cursor, 3);
        let mut t = 114;
        while l.list.scroll_tier == 1 {
            l.list_update(16);
            t += 16;
        }
        assert_eq!(l.list.scroll_tier, 2);
        assert!(t >= 2000);
        // tier 2 (32ms), then tier 3 (16ms) after 4000ms more
        // the cursor accumulator carries over between tiers
        let c = l.list.cursor;
        l.list_update(32);
        assert!(l.list.cursor > c);
        while l.list.scroll_tier == 2 {
            l.list_update(16);
        }
        assert_eq!(l.list.scroll_tier, 3);
        let c = l.list.cursor;
        l.list_update(16);
        assert_eq!(l.list.cursor, c + 1);
        // last tier: stays there
        l.list_update(100_000);
        assert_eq!(l.list.scroll_tier, 3);

        // release: STOPPED event, velocity and tier reset
        l.changes.clear();
        assert!(!l.list_input(0));
        assert_eq!(l.changes, vec![(l.list.cursor, CursorState::Stopped)]);
        assert_eq!(l.get_scrolling_velocity(), 0);
        assert_eq!(l.list.scroll_tier, 0);
    }

    #[test]
    fn a_held_direction_asks_for_the_frames_between_its_steps() {
        use crate::core::frame_elision::{clear_request, is_requested};
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut l = quick(100);
        // static: nothing to ask
        clear_request();
        l.list_update(16);
        assert!(!is_requested());
        // held: every frame, the cursor stepping only every 500 ms
        l.list_input(1);
        clear_request();
        l.list_update(16);
        assert!(is_requested());
        l.list_input(0);
        clear_request();
        l.list_update(16);
        assert!(!is_requested());
    }

    #[test]
    fn a_held_direction_holds_the_motion_between_its_steps() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let take = || {
            let held = renderer::take_motion_held();
            // (taken)
            assert!(!renderer::take_motion_held());
            held
        };
        let mut l = quick(100);
        take();
        // static: nothing said
        l.list_update(16);
        assert!(!take());
        // held: said on the updates without a step, not on a step's
        l.list_input(1);
        l.list_update(484);
        assert!(take());
        l.list_update(16);
        assert_eq!(l.list.cursor, 2);
        assert!(!take());
        l.list_update(16);
        assert!(take());
        // released, or a list that cannot move: nothing said
        l.list_input(0);
        l.list_update(16);
        assert!(!take());
        let mut one = quick(1);
        one.list_input(1);
        one.list_update(16);
        assert!(!take());
        // stopped at the end of a list that pauses there
        let mut end = quick(3);
        end.list_input(1);
        end.list_update(500);
        end.list_update(114);
        assert_eq!(end.list.cursor, 2);
        assert_eq!(end.get_scrolling_velocity(), 0);
        take();
        end.list_update(16);
        assert!(!take());
    }

    #[test]
    fn long_frames_are_capped_to_one_scroll_delay() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut l = quick(100);
        l.list_input(1);
        // a 10 s frame counts as 500 ms
        l.list_update(10_000);
        assert_eq!(l.list.cursor, 2);
        assert_eq!(l.list.scroll_tier, 1);
        assert_eq!(l.list.scroll_tier_accumulator, 0);
    }

    /// The moves of a slow list (the system view's carousel, 7 systems
    /// looping) for a key held `hold` ms, the main loop starting a frame
    /// every `frame` ms from the press on, the frame before the press
    /// having started `before` ms before it. ES's loop parses the events
    /// before its update: the press's update counts the `before` ms, and
    /// the frame that parses the release runs no stepping update.
    fn carousel_after_a_hold(before: i32, frame: i32, hold: i32) -> i32 {
        let mut l = TestList::new(7, &LIST_SCROLL_STYLE_SLOW, ListLoopType::AlwaysLoop);
        l.list_input(1);
        l.list_update(before);
        let mut start = frame;
        while start < hold {
            l.list_update(frame);
            start += frame;
        }
        l.list_input(0);
        l.list.cursor
    }

    #[test]
    fn a_hold_of_2500_ms_on_the_carousel_ends_on_a_frame_race() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        // moves at 0, 500 ms, then every 200 ms: the 12th at exactly 2500 ms
        // of updates, which a 2.5 s hold reaches or not depending on where
        // the frames fall (the board's 2026-11-28 campaign: Super Nintendo,
        // the 5th system, after 11 moves; All Games, the 6th, after 12)
        assert_eq!(carousel_after_a_hold(0, 50, 2500), 11 % 7);
        assert_eq!(carousel_after_a_hold(10, 16, 2500), 12 % 7);
        assert_eq!(carousel_after_a_hold(20, 33, 2500), 11 % 7);
        assert_eq!(carousel_after_a_hold(30, 33, 2500), 12 % 7);
        // 2.4 s: 100 ms from the moves on each side, 11 moves for any
        // frame up to 100 ms
        for frame in [16, 17, 20, 25, 33, 40, 50, 67, 84, 100] {
            for before in [0, 1, 8, 16, 17, 33, 50, 99] {
                assert_eq!(
                    carousel_after_a_hold(before, frame, 2400),
                    11 % 7,
                    "{before} ms before, frames of {frame} ms"
                );
            }
        }
    }

    #[test]
    fn pause_at_end_loops_only_single_steps_at_tier_0() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut l = quick(5);
        l.list.cursor = 4;
        // single step at tier 0 loops around
        assert!(l.list_input(1));
        assert_eq!(l.list.cursor, 0);
        assert_eq!(l.scrolls, vec![1]);
        l.list_input(0);
        // page jumps clamp and stop
        assert!(!l.list_input(-6));
        assert_eq!(l.list.cursor, 0);
        // already at 0: clamped, no scroll event, velocity stopped
        assert_eq!(l.get_scrolling_velocity(), 0);
        l.list_input(0);
        l.list.cursor = 3;
        l.list_input(6);
        assert_eq!(l.list.cursor, 4);
        assert_eq!(l.get_scrolling_velocity(), 0);
        // holding at tier > 0 clamps at the end
        l.list.cursor = 2;
        l.list_input(1);
        assert_eq!(l.list.cursor, 3);
        l.list_update(500); // tier 1, scroll to 4
        assert_eq!(l.list.cursor, 4);
        l.list_update(114); // clamps
        assert_eq!(l.list.cursor, 4);
        assert_eq!(l.get_scrolling_velocity(), 0);
        assert_eq!(l.list.scroll_tier, 0);
    }

    #[test]
    fn never_loop_clamps_and_always_loop_wraps() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut l = TestList::new(5, &LIST_SCROLL_STYLE_SLOW, ListLoopType::NeverLoop);
        assert!(!l.list_input(-1));
        assert_eq!(l.list.cursor, 0);
        assert!(l.scrolls.is_empty());
        // the cursor change still fires
        assert_eq!(l.changes, vec![(0, CursorState::Stopped)]);

        let mut l = TestList::new(5, &LIST_SCROLL_STYLE_SLOW, ListLoopType::AlwaysLoop);
        assert!(l.list_input(-6));
        assert_eq!(l.list.cursor, 4);
        assert!(l.list_input(13));
        assert_eq!(l.list.cursor, 2);
        assert_eq!(l.scrolls, vec![6, 13]);
    }

    #[test]
    fn single_entry_lists_never_scroll() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut l = quick(1);
        assert!(!l.list_input(1));
        assert!(l.changes.is_empty());
        l.list_update(1000);
        assert_eq!(l.list.cursor, 0);
    }

    #[test]
    fn title_overlay_fades_in_at_the_last_tier_only() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut l = TestList::new(100, &LIST_SCROLL_STYLE_SLOW, ListLoopType::PauseAtEnd);
        l.list_input(1);
        l.list_update(100);
        assert_eq!(l.list.title_overlay_opacity, 0);
        l.list_update(400); // tier 1 == count - 1 (after the opacity update)
        assert_eq!(l.list.title_overlay_opacity, 0);
        l.list_update(100);
        assert_eq!(l.list.title_overlay_opacity, 100);
        l.list_update(200);
        assert_eq!(l.list.title_overlay_opacity, 255);
        l.list_input(0);
        l.list_update(55);
        assert_eq!(l.list.title_overlay_opacity, 200);
        l.list_update(1000);
        assert_eq!(l.list.title_overlay_opacity, 0);

        l.list.title_overlay_opacity = 80;
        l.stop_scrolling(true);
        assert_eq!(l.list.title_overlay_opacity, 0);
    }

    #[test]
    fn title_overlay_renders_gradient_and_two_letters() {
        let _lock = crate::core::test_lock::lock();
        let rec = Recorder::install(1280, 720);
        let mut l = quick(3);
        l.list_render_title_overlay(&Transform::IDENTITY);
        assert!(rec.frame().is_empty());

        l.list.title_overlay_opacity = 0x80;
        l.list_render_title_overlay(&Transform::IDENTITY);
        let cmds = rec.frame();
        // gradient + "en"
        assert!(cmds.len() >= 2);
        assert_eq!(cmds[0].verts[0].col & 0xFF, 0x80);
        let text = cmds.last().unwrap();
        assert_eq!(text.verts[0].col, 0xFFFFFF80);
        // centered on the screen
        let font = l.list.title_overlay_font.clone().unwrap();
        let size = font.size_text("en", 1.5);
        assert!(l.list.title_overlay_cache.is_some());
        let first_x = text.verts.iter().map(|v| v.pos.x).fold(f32::MAX, f32::min);
        assert!(first_x >= (1280.0 - size.x) * 0.5 - 1.0);

        // opacity change: recolored, same letters
        l.list.title_overlay_opacity = 0xFF;
        l.list_render_title_overlay(&Transform::IDENTITY);
        assert_eq!(rec.frame().last().unwrap().verts[0].col, 0xFFFFFFFF);

        // a one-letter name shows "??"
        l.list.entries[0].name = "x".into();
        l.list_render_title_overlay(&Transform::IDENTITY);
        assert_eq!(l.list.title_overlay_cache.as_ref().unwrap().key, b"");

        // two bytes, like ES, when they end a character
        let key = |l: &mut TestList, name: &str| {
            l.list.entries[0].name = name.into();
            l.list_render_title_overlay(&Transform::IDENTITY);
            String::from_utf8(l.list.title_overlay_cache.as_ref().unwrap().key.clone()).unwrap()
        };
        assert_eq!(key(&mut l, "abc"), "ab");
        assert_eq!(key(&mut l, "\u{e9}t\u{e9}"), "\u{e9}");
        // ES bug fixed: a cut character is completed (ES: 2 bytes of 3)
        assert_eq!(key(&mut l, "\u{30bc}\u{30eb}\u{30c0}"), "\u{30bc}");
        assert_eq!(key(&mut l, "\u{1f3ae}x"), "\u{1f3ae}");
        assert_eq!(key(&mut l, "a\u{30bc}"), "a\u{30bc}");
    }

    #[test]
    fn remove_and_set_cursor() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut l = quick(5);
        assert!(l.set_cursor(&3));
        assert_eq!(l.list.cursor, 3);
        assert_eq!(*l.get_selected(), 3);
        assert_eq!(l.get_selected_name(), "entry 3");
        assert!(!l.set_cursor(&42));

        l.changes.clear();
        // removing before the cursor moves it back (event before erase)
        assert!(l.remove(&1));
        assert_eq!(l.list.cursor, 2);
        assert_eq!(l.changes, vec![(2, CursorState::Stopped)]);
        assert_eq!(*l.get_selected(), 3);
        // removing after the cursor doesn't
        assert!(l.remove(&4));
        assert_eq!(l.list.cursor, 2);
        assert_eq!(l.size(), 3);
        assert!(!l.remove(&4));

        l.set_cursor_index(0);
        // cursor 0 never moves
        assert!(l.remove(&0));
        assert_eq!(l.list.cursor, 0);

        l.set_viewport_top(7);
        assert_eq!(l.get_viewport_top(), 7);

        l.changes.clear();
        l.clear();
        assert_eq!(l.size(), 0);
        assert_eq!(l.list.cursor, 0);
        assert_eq!(l.changes, vec![(0, CursorState::Stopped)]);
    }
}
